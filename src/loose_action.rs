use std::collections::HashSet;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{
    BOARD, Card, CardRef, Issue, Launching, Origin, Own, ProjectMatch, Tracker, bind_card_token,
    parse_github_issue_only, parse_remote, random_id, same_card,
};
use crate::codehost::{Change, ChangeRef, Forge, State, Viewed};
use crate::github_app::{Level, Need, Route, route_needing};
use crate::harness::{
    Delivery, HarnessError, Launch, LaunchStatus, ListThreads, Message, ModelSelection, Place, ReadThread,
    WorkspaceStrategy,
};
use crate::merge::checks;
use crate::store::{Identity, LaunchModel, Link, LinkPr, LooseSource};
use crate::wf::{Wf, capped, header};

const PENDING_LOOSE_PREFIX: &str = "loose_fix:";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum LooseCause {
    Conflict,
    Checks,
    Threads,
}

impl LooseCause {
    pub fn parse(s: &str) -> Option<LooseCause> {
        match s {
            "conflict" => Some(LooseCause::Conflict),
            "checks" => Some(LooseCause::Checks),
            "threads" => Some(LooseCause::Threads),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LooseCause::Conflict => "conflict",
            LooseCause::Checks => "checks",
            LooseCause::Threads => "threads",
        }
    }

    pub fn action_label(self) -> &'static str {
        match self {
            LooseCause::Conflict => "Rebase & resolve",
            LooseCause::Checks => "Fix checks",
            LooseCause::Threads => "Address review",
        }
    }

    pub fn instruction(self) -> &'static str {
        match self {
            LooseCause::Conflict => "rebase it on its base branch",
            LooseCause::Checks => "fix the failing check",
            LooseCause::Threads => "resolve the review threads",
        }
    }

    fn active_on(self, o: &Change) -> Option<bool> {
        match self {
            LooseCause::Conflict => match o.merge_state.as_str() {
                "DIRTY" => Some(true),
                "" | "UNKNOWN" => None,
                _ => Some(false),
            },
            LooseCause::Checks => match checks(o) {
                Some("failing") => Some(true),
                Some(_) => Some(false),
                None => None,
            },
            LooseCause::Threads => o.blocking_threads.map(|n| n > 0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CardLoose {
    pub cause: LooseCause,
    pub repo: String,
    pub number: u64,
    pub head: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub base_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LooseEligibility {
    Eligible,
    Ineligible(String),
}

enum TargetTicket {
    None,
    One(Box<Link>),
    Ambiguous,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingLooseFix {
    client_request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
    project_id: String,
    pr_url: String,
    branch: String,
    head: String,
    cause: String,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
}

fn short_sha(head: &str) -> &str {
    head.get(..7).unwrap_or(head)
}

fn pr_noun(forge: &Forge) -> &'static str {
    match forge {
        Forge::Github => "PR",
        Forge::Gitlab { .. } => "MR",
    }
}

fn repo_issue(cr: &ChangeRef, url: &str) -> Issue {
    match &cr.forge {
        Forge::Github => Issue {
            tracker: Tracker::Github,
            host: Some("github.com".into()),
            scope: cr.repo.clone(),
            key: cr.number.to_string(),
            url: Some(url.to_string()),
        },
        Forge::Gitlab { host } => Issue {
            tracker: Tracker::Gitlab,
            host: Some(host.clone()),
            scope: cr.repo.clone(),
            key: cr.number.to_string(),
            url: Some(url.to_string()),
        },
    }
}

fn branch_collides(candidate: &str, occupied: &HashSet<String>) -> bool {
    occupied.iter().any(|b| {
        b == candidate
            || b.strip_prefix(candidate).is_some_and(|rest| rest.starts_with('/'))
            || candidate.strip_prefix(b.as_str()).is_some_and(|rest| rest.starts_with('/'))
    })
}

fn pick_local_branch(head_branch: &str, number: u64, cause: LooseCause, occupied: &HashSet<String>) -> String {
    if !branch_collides(head_branch, occupied) {
        return head_branch.to_string();
    }
    let base = format!("fix/pr-{number}-{}", cause.as_str());
    if !branch_collides(&base, occupied) {
        return base;
    }
    for n in 2..=999 {
        let candidate = format!("{base}-{n}");
        if !branch_collides(&candidate, occupied) {
            return candidate;
        }
    }
    format!("{base}-{}", random_id())
}

fn is_branch_collision_error(err: &HarnessError) -> bool {
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("already exists")
        || msg.contains("cannot lock ref")
        || msg.contains("branch collision")
        || (msg.contains("worktree") && msg.contains("branch"))
}

fn is_terminal_launch_failure(status: Option<&str>) -> bool {
    matches!(status, Some("failed" | "rolled_back" | "rejected" | "error"))
}

fn is_preparing_status(status: Option<&str>) -> bool {
    matches!(status, Some("preparing" | "queued" | "pending"))
}

fn build_fix_prompt(
    loose: &CardLoose,
    live: &Change,
    pr_url: &str,
    head_branch: &str,
    local_branch: &str,
    failing_summary: Option<&str>,
) -> String {
    let base = live.base_branch.as_deref().or(loose.base_branch.as_deref()).unwrap_or("main");
    let head = short_sha(&live.head);
    let task = match loose.cause {
        LooseCause::Conflict => format!(
            "Rebase PR #{} onto `{base}` and resolve all merge conflicts cleanly, then run the repository checks and push the updated branch.",
            loose.number
        ),
        LooseCause::Checks => match failing_summary.filter(|s| !s.is_empty()) {
            Some(names) => format!(
                "Investigate and fix the failing required checks on PR #{} ({names}), verify locally, and push the fix to the PR branch.",
                loose.number
            ),
            None => format!(
                "Investigate and fix the failing required checks on PR #{}, verify locally, and push the fix to the PR branch.",
                loose.number
            ),
        },
        LooseCause::Threads => format!(
            "Read the unresolved review threads on PR #{}, address the feedback in code or reply where appropriate, resolve the threads once addressed, verify locally, and push to the PR branch.",
            loose.number
        ),
    };
    let branch_note = if local_branch == head_branch {
        format!("Work in this worktree on branch `{head_branch}` and push updates to `origin/{head_branch}`.")
    } else {
        format!(
            "This worktree uses local branch `{local_branch}` starting from `origin/{head_branch}` because `{head_branch}` is already present in another branch or worktree. Push updates to the PR branch with `git push origin HEAD:refs/heads/{head_branch}` (or `git push --force-with-lease=refs/heads/{head_branch}:{} origin HEAD:refs/heads/{head_branch}` after rebasing).",
            live.head
        )
    };
    format!(
        "Fix loose PR {}#{} ({pr_url}).\n\n\
         - Cause: {} at `{head}`\n\
         - PR branch: `{head_branch}` -> `{base}`\n\n\
         {task}\n\n\
         {branch_note}\n\
         This thread is linked to the PR and tracked on the Inspan board; do not open a duplicate pull request.",
        loose.repo,
        loose.number,
        loose.cause.instruction(),
    )
}

pub(crate) fn has_loose_cause(o: &Change) -> bool {
    o.merge_state == "DIRTY" || checks(o) == Some("failing") || o.blocking_threads.is_some_and(|n| n > 0)
}

impl Wf {
    fn pending_loose_key(&self, repo: &str, number: u64) -> String {
        let canon = self.canonical_github_repo(repo).to_ascii_lowercase();
        format!("{PENDING_LOOSE_PREFIX}{canon}#{number}")
    }

    fn link_tracks_pr(&self, ln: &Link, canon_repo: &str, number: u64) -> bool {
        if let Some(p) = &ln.pr
            && p.number == number
            && self.canonical_github_repo(&p.repo).eq_ignore_ascii_case(canon_repo)
        {
            return true;
        }
        let forges = self.config().forges.clone();
        if let Some(live) = self.live_of(&ln.child) {
            let prs = live["prs"].as_array().into_iter().flatten();
            let urls = prs.chain([&live["pr"]["url"]]).filter_map(Value::as_str);
            for url in urls {
                for r in crate::reconcile::change_refs(url, &forges) {
                    if r.number == number && self.canonical_github_repo(&r.key()).eq_ignore_ascii_case(canon_repo) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Check whether an open board ticket already owns this PR directly or covers its issue.
    /// Returns `Ambiguous` when multiple distinct open tickets match, so we never route to the wrong one.
    fn loose_target_ticket(&self, repo: &str, number: u64, closing_issues: &[String]) -> Result<TargetTicket> {
        let tickets = self.store.children(BOARD, true)?;
        let canon_repo = self.canonical_github_repo(repo).to_ascii_lowercase();

        // 1. If a top-level board ticket directly owns this PR (and no child worker/other link claims it), route there.
        let mut direct_tickets: Vec<Link> = Vec::new();
        let mut other_claim = false;
        for ln in self.store.links_open()? {
            if self.link_tracks_pr(&ln, &canon_repo, number) {
                if ln.parent == BOARD {
                    if !direct_tickets.iter().any(|t| t.child == ln.child) {
                        direct_tickets.push(ln);
                    }
                } else {
                    other_claim = true;
                }
            }
        }
        if !direct_tickets.is_empty() && !other_claim {
            return Ok(if direct_tickets.len() == 1 {
                TargetTicket::One(Box::new(direct_tickets.remove(0)))
            } else {
                TargetTicket::Ambiguous
            });
        }
        if other_claim {
            return Ok(TargetTicket::None);
        }

        // 2. Match ALL live closing issue references against open board tickets.
        let mut matched: Vec<Link> = Vec::new();
        for slug in closing_issues {
            for t in &tickets {
                let hit = t
                    .identity
                    .issue
                    .as_deref()
                    .and_then(parse_github_issue_only)
                    .is_some_and(|gh| gh.slug().eq_ignore_ascii_case(slug));
                if hit && !matched.iter().any(|m| m.child == t.child) {
                    matched.push(t.clone());
                }
            }
        }
        if matched.len() > 1 {
            return Ok(TargetTicket::Ambiguous);
        }
        if matched.len() == 1 {
            return Ok(TargetTicket::One(Box::new(matched.remove(0))));
        }

        // 3. Fall back to the loose row only for non-Closes sources (never trust a stale Closes row).
        if let Some(row) = self.store.loose_pr_get(repo, number)?.filter(|l| l.ended_at.is_none())
            && row.source != LooseSource::Closes
        {
            let key = row.issue_ref.to_ascii_lowercase();
            if !key.is_empty() && closing_issues.is_empty() {
                let by_issue: Vec<Link> = tickets
                    .iter()
                    .filter(|t| {
                        t.identity
                            .issue
                            .as_deref()
                            .and_then(parse_github_issue_only)
                            .is_some_and(|gh| gh.slug().eq_ignore_ascii_case(&key))
                    })
                    .cloned()
                    .collect();
                if by_issue.len() > 1 {
                    return Ok(TargetTicket::Ambiguous);
                }
                if let Some(hit) = by_issue.into_iter().next() {
                    return Ok(TargetTicket::One(Box::new(hit)));
                }
            }
            if !row.thread.is_empty()
                && let Some(hit) = tickets.iter().find(|t| t.identity.issue.is_none() && t.child == row.thread)
            {
                return Ok(TargetTicket::One(Box::new(hit.clone())));
            }
        }
        Ok(TargetTicket::None)
    }

    async fn verify_project_push_target(&self, project: &Value, cr: &ChangeRef) -> Result<(), String> {
        let Some(root) = project["workspaceRoot"].as_str().filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        let forge = cr.forge.name();
        let expected_host = match &cr.forge {
            Forge::Github => "github.com",
            Forge::Gitlab { host } => host.as_str(),
        };
        match self.remotes.origin_push(root).await {
            Origin::Url(url) => {
                let Some(remote) = parse_remote(&url) else {
                    return Err(format!("Project push URL could not be verified; act on {forge} or dismiss."));
                };
                let host_ok = remote.host.eq_ignore_ascii_case(expected_host);
                let path_ok = match cr.forge {
                    Forge::Github => {
                        remote.path.eq_ignore_ascii_case(&cr.repo)
                            || self
                                .canonical_github_repo(&remote.path)
                                .eq_ignore_ascii_case(&self.canonical_github_repo(&cr.repo))
                    }
                    Forge::Gitlab { .. } => remote.path.eq_ignore_ascii_case(&cr.repo),
                };
                if host_ok && path_ok {
                    Ok(())
                } else {
                    Err(format!("Project push URL points to a different repository; act on {forge} or dismiss."))
                }
            }
            Origin::Absent | Origin::Unavailable => {
                Err(format!("Could not verify project push URL; act on {forge} or dismiss."))
            }
        }
    }

    pub(crate) async fn loose_fix_eligibility(&self, repo: &str, number: u64, o: &Change) -> LooseEligibility {
        let cr = ChangeRef::of_key(repo, number);
        let forge = cr.forge.name();
        let noun = pr_noun(&cr.forge);
        match o.is_fork {
            Some(true) => return LooseEligibility::Ineligible(format!("Fork {noun}: act on {forge} or dismiss.")),
            None => {
                return LooseEligibility::Ineligible(format!(
                    "Could not verify whether this {noun} is from a fork; act on {forge} or dismiss."
                ));
            }
            Some(false) => {}
        }
        if cr.forge == Forge::Github {
            match self.board_authors().await {
                Ok(authors) => {
                    if !authors.wrote(o.author.as_ref()) {
                        return LooseEligibility::Ineligible(format!(
                            "External author {noun}: act on {forge} or dismiss."
                        ));
                    }
                }
                Err(_) => {
                    return LooseEligibility::Ineligible(format!(
                        "Could not verify {noun} author; act on {forge} or dismiss."
                    ));
                }
            }
        }
        match self.loose_target_ticket(repo, number, &o.closing_issues) {
            Ok(TargetTicket::One(_)) => return LooseEligibility::Eligible,
            Ok(TargetTicket::Ambiguous) => {
                return LooseEligibility::Ineligible(format!(
                    "Multiple open tickets match this {noun}; act on {forge} or dismiss."
                ));
            }
            Ok(TargetTicket::None) | Err(_) => {}
        }
        if o.head_branch.as_deref().is_none_or(|b| b.trim().is_empty()) {
            return LooseEligibility::Ineligible(format!("{noun} branch unavailable; act on {forge} or dismiss."));
        }
        let url = self.host.url(&cr);
        let issue = repo_issue(&cr, &url);
        let project = match self.find_project(&issue, None).await {
            Ok(ProjectMatch::Found(p)) => p,
            Ok(ProjectMatch::Ambiguous { .. }) => {
                return LooseEligibility::Ineligible(format!(
                    "Multiple T3 projects match this repo; act on {forge} or dismiss."
                ));
            }
            Ok(ProjectMatch::Missing | ProjectMatch::MappedMissing { .. }) => {
                return LooseEligibility::Ineligible(format!("No matching T3 project; act on {forge} or dismiss."));
            }
            Ok(ProjectMatch::OriginUnavailable) | Err(_) => {
                return LooseEligibility::Ineligible(format!(
                    "Could not match a T3 project; act on {forge} or dismiss."
                ));
            }
        };
        if let Err(reason) = self.verify_project_push_target(&project, &cr).await {
            return LooseEligibility::Ineligible(reason);
        }
        if let Some(reason) = self.loose_app_coverage_error(&cr).await {
            return LooseEligibility::Ineligible(reason);
        }
        LooseEligibility::Eligible
    }

    async fn loose_app_coverage_error(&self, cr: &ChangeRef) -> Option<String> {
        if cr.forge != Forge::Github {
            return None;
        }
        let cfg = self.config().github_app.clone()?;
        let canon = self.canonical_github_repo(&cr.repo);
        let (owner, name) =
            crate::github_app::split_repo(&canon).or_else(|| crate::github_app::split_repo(&cr.repo))?;
        let need = Need { permissions: vec![("contents", Level::Write)], organization: false, all_repos: false };
        match route_needing(Some(&cfg), self.github_app_cache_path(), owner, &[name], self.clock.now(), Some(&need))
            .await
        {
            Route::App(_) => None,
            Route::User(why) | Route::Known(why) => {
                let lower = why.to_ascii_lowercase();
                if lower.contains("no installation") || lower.contains("does not include") || lower.contains("not in") {
                    Some("GitHub App does not cover this repo; act on GitHub or dismiss.".into())
                } else {
                    Some("GitHub App cannot push to this repo; act on GitHub or dismiss.".into())
                }
            }
        }
    }

    pub(crate) fn build_card_loose(
        &self,
        cause: LooseCause,
        repo: &str,
        number: u64,
        o: &Change,
        eligibility: &LooseEligibility,
    ) -> CardLoose {
        let (action, reason) = match eligibility {
            LooseEligibility::Eligible => (Some(cause.action_label().to_string()), None),
            LooseEligibility::Ineligible(why) => (None, Some(why.clone())),
        };
        CardLoose {
            cause,
            repo: repo.to_string(),
            number,
            head: o.head.clone(),
            branch: o.head_branch.clone(),
            base_branch: o.base_branch.clone(),
            action,
            reason,
        }
    }

    async fn project_occupied_branches(
        &self,
        project_id: &str,
        workspace_root: Option<&str>,
    ) -> Result<HashSet<String>> {
        let mut occupied = HashSet::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let page = self
                .harness()
                .list_threads(&ListThreads {
                    project_id: Some(project_id.to_string()),
                    statuses: Vec::new(),
                    limit: Some(100),
                    cursor: cursor.clone(),
                    include_subagents: true,
                })
                .await
                .map_err(|e| anyhow!("could not inspect T3 worktrees for project {project_id}: {e}"))?;
            for t in page.items {
                if t.archived != Some(true)
                    && let Some(branch) = t.branch.filter(|b| !b.is_empty())
                {
                    occupied.insert(branch);
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        if let Some(root) = workspace_root {
            for b in self.remotes.worktree_branches(root).await {
                if !b.is_empty() {
                    occupied.insert(b);
                }
            }
        }
        Ok(occupied)
    }

    fn unique_board_label(&self, base: &str) -> Result<String> {
        let open = self.store.children(BOARD, true)?;
        if !open.iter().any(|l| l.label.eq_ignore_ascii_case(base)) {
            return Ok(base.to_string());
        }
        for n in 2..=999 {
            let cand = format!("{base} ({n})");
            if !open.iter().any(|l| l.label.eq_ignore_ascii_case(&cand)) {
                return Ok(cand);
            }
        }
        Ok(format!("{base}-{}", random_id()))
    }

    fn check_card_still_open(&self, card: &Card, want: &CardRef<'_>) -> Result<()> {
        let redact = self.redactor();
        let mut cur = self
            .cards()?
            .into_iter()
            .find(|c| c.seq == card.seq)
            .ok_or_else(|| anyhow!("card {} is already resolved", card.id))?;
        bind_card_token(&mut cur, &redact);
        same_card(&cur, &card.id, want)?;
        Ok(())
    }

    pub(crate) async fn answer_loose_card(
        &self,
        card: &Card,
        loose: &CardLoose,
        text: &str,
        want: &CardRef<'_>,
    ) -> Result<Value> {
        let want_action = loose.cause.action_label();
        if loose.action.is_none() {
            let why = loose.reason.as_deref().unwrap_or("this pull request cannot launch a fix thread");
            bail!("card {} cannot launch a fix thread: {why}", card.id);
        }
        if !text.eq_ignore_ascii_case(want_action) {
            bail!("card {} expects {:?}; dismiss it instead", card.id, want_action);
        }

        let canon = self.canonical_github_repo(&loose.repo).to_ascii_lowercase();
        let claim_key = format!("loose:{canon}#{}", loose.number);
        let Some(_busy) = Launching::claim(self, claim_key) else {
            bail!("a fix thread for {}#{} is already launching", loose.repo, loose.number);
        };

        // Re-check card state right away.
        {
            let _g = self.lock.lock().await;
            self.check_card_still_open(card, want)?;
        }

        let cr = ChangeRef::of_key(&loose.repo, loose.number);
        let pr_url = card.pr_url.clone().unwrap_or_else(|| self.host.url(&cr));
        let live = match self.host.view(&cr).await? {
            Viewed::Found(d) => d.change,
            Viewed::NotFound => {
                let _g = self.lock.lock().await;
                self.resolve_loose_cards(&loose.repo, loose.number, &format!("no longer on {}", cr.forge.name()))?;
                let _ = self.store.meta_del(&self.pending_loose_key(&loose.repo, loose.number));
                bail!("{}#{} is no longer on {}", loose.repo, loose.number, cr.forge.name());
            }
            Viewed::Refused(why) => bail!("could not read {}#{}: {why}", loose.repo, loose.number),
        };
        if live.state != State::Open {
            let note = match live.state {
                State::Merged => format!("merged on {}", cr.forge.name()),
                State::Closed => format!("closed on {}", cr.forge.name()),
                State::Open => unreachable!(),
            };
            let _g = self.lock.lock().await;
            self.resolve_loose_cards(&loose.repo, loose.number, &note)?;
            let _ = self.store.meta_del(&self.pending_loose_key(&loose.repo, loose.number));
            bail!("{}#{} is already {}", loose.repo, loose.number, note);
        }
        if !crate::wf_pr::same_head(&live.head, &loose.head) {
            bail!(
                "{}#{} moved to a newer commit ({}); wait for the board to refresh",
                loose.repo,
                loose.number,
                short_sha(&live.head)
            );
        }
        match loose.cause.active_on(&live) {
            Some(true) => {}
            Some(false) => {
                let _g = self.lock.lock().await;
                self.resolve_cards(|c| c.seq == card.seq, &format!("cleared at {}", short_sha(&live.head)))?;
                bail!("{}#{} no longer needs {:?} at {}", loose.repo, loose.number, want_action, short_sha(&live.head));
            }
            None => {
                bail!(
                    "could not confirm {} on {}#{} from {}; try again",
                    want_action,
                    loose.repo,
                    loose.number,
                    cr.forge.name()
                );
            }
        }
        match live.is_fork {
            Some(false) => {}
            Some(true) => bail!(
                "{}#{} is a fork {}; act on {} or dismiss",
                loose.repo,
                loose.number,
                pr_noun(&cr.forge),
                cr.forge.name()
            ),
            None => bail!(
                "could not verify whether {}#{} is from a fork; act on {} or dismiss",
                loose.repo,
                loose.number,
                cr.forge.name()
            ),
        }
        if cr.forge == Forge::Github {
            let authors = self.board_authors().await?;
            if !authors.wrote(live.author.as_ref()) {
                bail!("{}#{} is from an external author; act on GitHub or dismiss", loose.repo, loose.number);
            }
        }

        // Route to an existing open board ticket when present (including one that directly owns the PR),
        // refuse ambiguous multi-ticket matches, and refuse PRs owned by a child worker.
        let target_ticket = {
            let _g = self.lock.lock().await;
            self.check_card_still_open(card, want)?;
            match self.loose_target_ticket(&loose.repo, loose.number, &live.closing_issues)? {
                TargetTicket::One(ln) => Some(*ln),
                TargetTicket::Ambiguous => {
                    bail!(
                        "multiple open tickets match {}#{}; act on {} or dismiss",
                        loose.repo,
                        loose.number,
                        cr.forge.name()
                    );
                }
                TargetTicket::None => {
                    if self.loose_pr_claimed(&loose.repo, loose.number)? {
                        bail!(
                            "a ticket or worker tracks {}#{} now, so card {} is stale; dismiss it instead",
                            loose.repo,
                            loose.number,
                            card.id
                        );
                    }
                    None
                }
            }
        };
        if let Some(ln) = target_ticket {
            let body = format!(
                "The user asked to {} on {}#{} ({pr_url}, branch {}, commit {}): {}",
                want_action,
                loose.repo,
                loose.number,
                live.head_branch.as_deref().or(loose.branch.as_deref()).unwrap_or("unknown"),
                short_sha(&live.head),
                loose.cause.instruction()
            );
            let handle = self.store.msg_new(BOARD, &ln.child, "reply", &body, &self.now())?;
            let msg = format!(
                "{}\n{}",
                header("reply", BOARD, &handle, None),
                capped(&body, &handle, self.config().reply_cap)
            );
            let out = self.send_wake(&ln.child, &msg, &handle).await?;
            if out["delivery"] != "noted" {
                let _g = self.lock.lock().await;
                self.store.waiting_resolve_replied(
                    BOARD,
                    card.seq,
                    &format!("routed to {}", ln.label),
                    &self.now(),
                    &handle,
                )?;
                self.changed();
                return Ok(json!({
                    "card": card.id,
                    "routed": true,
                    "ticket": ln.child,
                    "label": ln.label,
                    "link": ln.link,
                    "prUrl": pr_url,
                }));
            }
        }

        // Recover an in-flight or already-launched fix thread (including after a dropped launch response
        // or a failed link_pull_request) without launching a duplicate.
        let pending_key = self.pending_loose_key(&loose.repo, loose.number);
        let mut pending = self
            .store
            .meta_get(&pending_key)?
            .and_then(|raw| serde_json::from_str::<PendingLooseFix>(&raw).ok())
            .filter(|p| p.pr_url == pr_url && crate::wf_pr::same_head(&p.head, &live.head));

        let mut replay_request_id: Option<String> = None;
        if let Some(saved) = pending.clone() {
            match saved.thread_id {
                Some(ref tid) => match self.harness().read_thread(&ReadThread::latest(tid)).await {
                    Ok(read) => {
                        if read.thread.archived == Some(true)
                            || is_terminal_launch_failure(Some(read.thread.status.as_str()))
                        {
                            let _ = self.store.meta_del(&pending_key);
                            pending = None;
                        } else if is_preparing_status(Some(read.thread.status.as_str())) {
                            bail!("fix thread {tid} is still preparing its worktree; retry once ready");
                        } else {
                            let mut updated = saved;
                            updated.status = (!read.thread.status.is_empty()).then_some(read.thread.status);
                            if updated.link.is_none() {
                                updated.link = read.thread.link;
                            }
                            let _ = self.store.meta_set(&pending_key, &serde_json::to_string(&updated)?);
                            pending = Some(updated);
                        }
                    }
                    Err(e) if e.is_not_found() => {
                        let _ = self.store.meta_del(&pending_key);
                        pending = None;
                    }
                    Err(e) => {
                        bail!("could not verify previously launched fix thread {tid} before retrying PR link: {e}");
                    }
                },
                None => match self.harness().launch_status(&saved.client_request_id).await {
                    Ok(LaunchStatus::Found(launched)) => {
                        if is_terminal_launch_failure(launched.status.as_deref()) {
                            let _ = self.store.meta_del(&pending_key);
                            bail!(
                                "previous fix thread launch {} failed (status: {}); retry to launch again",
                                launched.thread_id,
                                launched.status.as_deref().unwrap_or("failed")
                            );
                        }
                        let mut updated = saved;
                        updated.thread_id = Some(launched.thread_id.clone());
                        updated.link = launched.link;
                        updated.status = launched.status;
                        self.store.meta_set(&pending_key, &serde_json::to_string(&updated)?)?;
                        if is_preparing_status(updated.status.as_deref()) {
                            bail!(
                                "fix thread {} is still preparing its worktree; retry once ready",
                                launched.thread_id
                            );
                        }
                        pending = Some(updated);
                    }
                    Ok(LaunchStatus::InFlight) => {
                        bail!(
                            "fix thread launch for {}#{} is still in progress; retry shortly",
                            loose.repo,
                            loose.number
                        );
                    }
                    Ok(LaunchStatus::Rejected(why)) => {
                        let _ = self.store.meta_del(&pending_key);
                        bail!(
                            "previous fix thread launch was rejected ({}); retry to launch again",
                            why.as_deref().unwrap_or("rejected")
                        );
                    }
                    Ok(LaunchStatus::NotFound) => {
                        let _ = self.store.meta_del(&pending_key);
                        pending = None;
                    }
                    Err(HarnessError::Unsupported(_)) => {
                        // Harness cannot query launch_status: replay with the exact same clientRequestId.
                        replay_request_id = Some(saved.client_request_id);
                        pending = None;
                    }
                    Err(e) => {
                        bail!("could not check previous fix thread launch status: {e}");
                    }
                },
            }
        }

        let (thread_id, thread_link, project_id, local_branch, title, live_status, recovered_cause) = match pending {
            Some(saved) => (
                saved.thread_id.expect("verified thread_id"),
                saved.link,
                saved.project_id,
                saved.branch,
                saved.title,
                saved.status,
                Some(saved.cause),
            ),
            None => {
                let head_branch = live
                    .head_branch
                    .clone()
                    .or_else(|| loose.branch.clone())
                    .filter(|b| !b.trim().is_empty())
                    .ok_or_else(|| anyhow!("{}#{} has no head branch to check out", loose.repo, loose.number))?;
                let issue = repo_issue(&cr, &pr_url);
                let project = match self.find_project(&issue, None).await? {
                    ProjectMatch::Found(p) => p,
                    ProjectMatch::Ambiguous { .. } => {
                        bail!("multiple T3 projects match {}; act on {} or dismiss", loose.repo, cr.forge.name())
                    }
                    ProjectMatch::Missing | ProjectMatch::MappedMissing { .. } => {
                        bail!("no T3 project matches {}; act on {} or dismiss", loose.repo, cr.forge.name())
                    }
                    ProjectMatch::OriginUnavailable => {
                        bail!("could not match a T3 project for {}; act on {} or dismiss", loose.repo, cr.forge.name())
                    }
                };
                if let Err(reason) = self.verify_project_push_target(&project, &cr).await {
                    bail!("{reason}");
                }
                if let Some(reason) = self.loose_app_coverage_error(&cr).await {
                    bail!("{reason}");
                }
                let project_id = project["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow!("matched T3 project has no id"))?
                    .to_string();
                let workspace_root = project["workspaceRoot"].as_str();
                let mut occupied = self.project_occupied_branches(&project_id, workspace_root).await?;
                let mut local_branch = pick_local_branch(&head_branch, loose.number, loose.cause, &occupied);
                let resolved = self
                    .resolve_ticket_model(workspace_root, Some(&project_id), None, None, None, &LaunchModel::Inherit)
                    .await?;
                let failing_summary = live.checks.as_ref().and_then(|c| {
                    (!c.failing.is_empty()).then(|| c.failing.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
                });
                let title = format!("PR #{}: {}", loose.number, want_action);
                let mut req_id = replay_request_id.unwrap_or_else(|| format!("inspan-loose-{}", random_id()));

                // Revalidate card token, PR claim, and board ticket cap under lock, and persist launch intent
                // BEFORE calling T3 so a dropped response never causes a duplicate thread.
                {
                    let _g = self.lock.lock().await;
                    self.check_card_still_open(card, want)?;
                    if self.loose_pr_claimed(&loose.repo, loose.number)? {
                        bail!(
                            "a ticket or worker tracks {}#{} now, so card {} is stale; dismiss it instead",
                            loose.repo,
                            loose.number,
                            card.id
                        );
                    }
                    if let Some(full) = self.ticket_cap_full(Own::default())? {
                        bail!("cannot launch fix thread: {full}");
                    }
                    let pre_record = PendingLooseFix {
                        client_request_id: req_id.clone(),
                        thread_id: None,
                        link: None,
                        project_id: project_id.clone(),
                        pr_url: pr_url.clone(),
                        branch: local_branch.clone(),
                        head: live.head.clone(),
                        cause: loose.cause.as_str().to_string(),
                        title: title.clone(),
                        status: None,
                    };
                    self.store.meta_set(&pending_key, &serde_json::to_string(&pre_record)?)?;
                }

                let model = ModelSelection::from_json(&resolved.selection)?;
                let make_launch = |branch: &str, client_request_id: &str| {
                    let prompt =
                        build_fix_prompt(loose, &live, &pr_url, &head_branch, branch, failing_summary.as_deref());
                    Launch {
                        place: Place::Project(project_id.clone()),
                        title: title.clone(),
                        model: model.clone(),
                        message: Some(prompt),
                        runtime_mode: self.config().board.runtime_mode.clone(),
                        interaction_mode: None,
                        workspace_strategy: Some(WorkspaceStrategy::Worktree {
                            branch: Some(branch.to_string()),
                            base_ref: Some(format!("origin/{head_branch}")),
                            start_from_origin: Some(true),
                        }),
                        client_request_id: Some(client_request_id.to_string()),
                    }
                };

                let launched = match self.harness().launch_thread(&make_launch(&local_branch, &req_id)).await {
                    Ok(l) => l,
                    Err(e) if is_branch_collision_error(&e) => {
                        occupied.insert(local_branch.clone());
                        local_branch = pick_local_branch(&head_branch, loose.number, loose.cause, &occupied);
                        req_id = format!("inspan-loose-{}", random_id());
                        let retry_record = PendingLooseFix {
                            client_request_id: req_id.clone(),
                            thread_id: None,
                            link: None,
                            project_id: project_id.clone(),
                            pr_url: pr_url.clone(),
                            branch: local_branch.clone(),
                            head: live.head.clone(),
                            cause: loose.cause.as_str().to_string(),
                            title: title.clone(),
                            status: None,
                        };
                        self.store.meta_set(&pending_key, &serde_json::to_string(&retry_record)?)?;
                        match self.harness().launch_thread(&make_launch(&local_branch, &req_id)).await {
                            Ok(l) => l,
                            Err(e2) => {
                                if matches!(e2, HarnessError::Tool(_) | HarnessError::Unsupported(_)) {
                                    let _ = self.store.meta_del(&pending_key);
                                }
                                return Err(e2.into());
                            }
                        }
                    }
                    Err(e) => {
                        if matches!(e, HarnessError::Tool(_) | HarnessError::Unsupported(_)) {
                            let _ = self.store.meta_del(&pending_key);
                        }
                        return Err(e.into());
                    }
                };
                resolved.keep_pick();

                if is_terminal_launch_failure(launched.status.as_deref()) {
                    let _ = self.store.meta_del(&pending_key);
                    bail!(
                        "T3 failed to prepare fix thread {} (status: {}); retry to launch again",
                        launched.thread_id,
                        launched.status.as_deref().unwrap_or("failed")
                    );
                }

                let mut final_status = launched.status.clone();
                let mut final_link = launched.link.clone();
                let record = PendingLooseFix {
                    client_request_id: req_id,
                    thread_id: Some(launched.thread_id.clone()),
                    link: final_link.clone(),
                    project_id: project_id.clone(),
                    pr_url: pr_url.clone(),
                    branch: local_branch.clone(),
                    head: live.head.clone(),
                    cause: loose.cause.as_str().to_string(),
                    title: title.clone(),
                    status: final_status.clone(),
                };
                self.store.meta_set(&pending_key, &serde_json::to_string(&record)?)?;

                if is_preparing_status(final_status.as_deref()) {
                    match self.harness().read_thread(&ReadThread::latest(&launched.thread_id)).await {
                        Ok(read)
                            if read.thread.archived == Some(true)
                                || is_terminal_launch_failure(Some(read.thread.status.as_str())) =>
                        {
                            let _ = self.store.meta_del(&pending_key);
                            bail!(
                                "T3 failed to prepare worktree for fix thread {} (status: {})",
                                launched.thread_id,
                                read.thread.status
                            );
                        }
                        Ok(read) if is_preparing_status(Some(read.thread.status.as_str())) => {
                            bail!(
                                "fix thread {} is still preparing its worktree; retry once ready",
                                launched.thread_id
                            );
                        }
                        Ok(read) => {
                            if !read.thread.status.is_empty() {
                                final_status = Some(read.thread.status);
                            }
                            if final_link.is_none() {
                                final_link = read.thread.link;
                            }
                        }
                        Err(_) => {
                            bail!(
                                "fix thread {} is still preparing its worktree; retry once ready",
                                launched.thread_id
                            );
                        }
                    }
                }

                (launched.thread_id, final_link, project_id, local_branch, title, final_status, None)
            }
        };

        // Link the PR to the launched thread; keep PendingLooseFix and leave the card open on failure.
        if let Err(e) = self.harness().link_pull_request(&thread_id, &pr_url).await {
            bail!(
                "launched fix thread {thread_id}, but linking {pr_url} failed ({e}); retry to link it without launching a duplicate"
            );
        }

        // If recovery resumed a thread launched for a different cause at the same head, send this cause's
        // task to that thread before tracking & resolving the cards so no user request is silently dropped.
        if let Some(prev_cause) = recovered_cause.as_deref()
            && prev_cause != loose.cause.as_str()
        {
            let head_branch = live.head_branch.as_deref().or(loose.branch.as_deref()).unwrap_or(&local_branch);
            let failing_summary = live.checks.as_ref().and_then(|c| {
                (!c.failing.is_empty()).then(|| c.failing.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
            });
            let extra_msg =
                build_fix_prompt(loose, &live, &pr_url, head_branch, &local_branch, failing_summary.as_deref());
            let send = Message {
                thread_id: thread_id.clone(),
                message: extra_msg,
                delivery: Delivery::Queue,
                client_request_id: Some(format!("inspan-loose-add-{}", random_id())),
            };
            self.harness().send(&send).await.map_err(|e| {
                anyhow!(
                    "linked {pr_url} to fix thread {thread_id}, but could not deliver {want_action:?} instructions ({e}); retry"
                )
            })?;
        }

        // Only once launched, ready, AND linked: track the thread + PR on the board and resolve the loose card(s).
        let label = {
            let _g = self.lock.lock().await;
            let short_repo = loose.repo.rsplit('/').next().unwrap_or(&loose.repo);
            let label = self.unique_board_label(&format!("{short_repo}#{}", loose.number))?;
            let now = self.now();
            let config = self.config();
            let params = config.link_params("board", "ticket").unwrap_or(config.link);
            let link = Link {
                model_overrides: Default::default(),
                child: thread_id.clone(),
                parent: BOARD.to_string(),
                label: label.clone(),
                role: "ticket".to_string(),
                parent_role: Some("board".to_string()),
                params,
                link: thread_link.clone(),
                opened: now.clone(),
                opened_seq: None,
                pr_checked: None,
                adopted_from: Vec::new(),
                last_up: now.clone(),
                last_seen: None,
                last_nudge: None,
                nudges: 0,
                escalated: false,
                escalation: None,
                reported: Vec::new(),
                gate: None,
                gate_since: None,
                gate_pr: None,
                worker_gate_pr: None,
                closed: false,
                closed_at: None,
                closed_how: None,
                closed_repo: None,
                issue_missing: false,
                close_order: 0,
                binding: 0,
                parent_binding: None,
                unread: Vec::new(),
                bad_run: None,
                failed_runs: 0,
                settled_at: None,
                restored_at: None,
                project: Some(project_id.clone()),
                paused_at: None,
                busy_since: None,
                busy_run: None,
                identity: Identity::default(),
                brief: None,
                pr: Some(LinkPr {
                    repo: loose.repo.clone(),
                    number: loose.number,
                    head: live.head.clone(),
                    waiting: false,
                    waiting_since: None,
                    no_ci: false,
                    followups: Vec::new(),
                    primary_refused: false,
                }),
                profile: None,
                launch_id: None,
                auto_init: None,
                base: Default::default(),
            };
            self.store.link_save(&link)?;
            let status_str = live_status.as_deref().unwrap_or("running");
            let mut th = json!({
                "threadId": thread_id,
                "status": status_str,
                "title": title,
                "projectId": project_id,
                "branch": local_branch,
                "link": thread_link,
                "pullRequests": [{"url": pr_url, "number": loose.number, "repository": loose.repo, "state": "open"}],
                "linkedPullRequest": {"url": pr_url, "number": loose.number, "repository": loose.repo, "state": "open"},
            });
            if th["link"].is_null() {
                th.as_object_mut().map(|m| m.remove("link"));
            }
            self.note_launched(&thread_id, &th);
            let _ = self.store.meta_del(&pending_key);
            let _ = self.store.loose_pr_drop_standalone(&loose.repo, loose.number);
            self.resolve_loose_cards(&loose.repo, loose.number, &format!("fix thread launched: {label}"))?;
            let feed = format!(
                "Launched {label} on branch `{local_branch}` to {want_action} on {}#{}.",
                loose.repo, loose.number
            );
            let _ = self.store.msg_new(BOARD, BOARD, "event", &feed, &now);
            self.changed();
            label
        };

        Ok(json!({
            "card": card.id,
            "launched": true,
            "threadId": thread_id,
            "label": label,
            "link": thread_link,
            "branch": local_branch,
            "prUrl": pr_url,
        }))
    }
}
