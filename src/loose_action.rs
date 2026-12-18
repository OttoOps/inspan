use std::collections::HashSet;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Card, Issue, Launching, ProjectMatch, Tracker, parse_github_issue_only, random_id};
use crate::codehost::{Change, ChangeRef, Forge, State, Viewed};
use crate::harness::{Launch, ListThreads, ModelSelection, Place, ReadThread, WorkspaceStrategy};
use crate::merge::checks;
use crate::store::{Identity, LaunchModel, Link, LinkPr};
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingLooseFix {
    thread_id: String,
    link: Option<String>,
    project_id: String,
    pr_url: String,
    branch: String,
    head: String,
    cause: String,
    title: String,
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

fn pick_local_branch(head_branch: &str, number: u64, cause: LooseCause, occupied: &HashSet<String>) -> String {
    if !occupied.contains(head_branch) {
        return head_branch.to_string();
    }
    let base = format!("fix/pr-{number}-{}", cause.as_str());
    if !occupied.contains(&base) {
        return base;
    }
    for n in 2..=999 {
        let candidate = format!("{base}-{n}");
        if !occupied.contains(&candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", random_id())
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
            "This worktree uses local branch `{local_branch}` starting from `origin/{head_branch}` because `{head_branch}` is already checked out in another worktree. Push updates to the PR branch with `git push origin HEAD:refs/heads/{head_branch}` (or `git push --force-with-lease=refs/heads/{head_branch}:{} origin HEAD:refs/heads/{head_branch}` after rebasing).",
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

    pub(crate) fn loose_target_ticket(
        &self,
        repo: &str,
        number: u64,
        closing_issue: Option<&str>,
    ) -> Result<Option<Link>> {
        let tickets = self.store.children(BOARD, true)?;
        if let Some(row) = self.store.loose_pr_get(repo, number)?.filter(|l| l.ended_at.is_none()) {
            let key = row.issue_ref.to_ascii_lowercase();
            if !key.is_empty()
                && let Some(hit) = tickets.iter().find(|t| {
                    t.identity
                        .issue
                        .as_deref()
                        .and_then(parse_github_issue_only)
                        .is_some_and(|gh| gh.slug().eq_ignore_ascii_case(&key))
                })
            {
                return Ok(Some(hit.clone()));
            }
            if !row.thread.is_empty()
                && let Some(hit) = tickets.iter().find(|t| t.identity.issue.is_none() && t.child == row.thread)
            {
                return Ok(Some(hit.clone()));
            }
        }
        if let Some(closing) = closing_issue
            && let Some(hit) = tickets.iter().find(|t| {
                t.identity
                    .issue
                    .as_deref()
                    .and_then(parse_github_issue_only)
                    .is_some_and(|gh| gh.slug().eq_ignore_ascii_case(closing))
            })
        {
            return Ok(Some(hit.clone()));
        }
        Ok(None)
    }

    pub(crate) async fn loose_fix_eligibility(&self, repo: &str, number: u64, o: &Change) -> LooseEligibility {
        let cr = ChangeRef::of_key(repo, number);
        let forge = cr.forge.name();
        let noun = pr_noun(&cr.forge);
        if o.is_fork == Some(true) {
            return LooseEligibility::Ineligible(format!("Fork {noun}: act on {forge} or dismiss."));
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
        if self.loose_target_ticket(repo, number, o.closing_issue.as_deref()).ok().flatten().is_some() {
            return LooseEligibility::Eligible;
        }
        if o.head_branch.as_deref().is_none_or(|b| b.trim().is_empty()) {
            return LooseEligibility::Ineligible(format!("{noun} branch unavailable; act on {forge} or dismiss."));
        }
        let url = self.host.url(&cr);
        let issue = repo_issue(&cr, &url);
        match self.find_project(&issue, None).await {
            Ok(ProjectMatch::Found(_)) => {}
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
        let app = match crate::github_app::GithubApp::new(&cfg, self.github_app_cache_path()) {
            Ok(app) => app,
            Err(_) => return Some("Could not verify GitHub App coverage; act on GitHub or dismiss.".into()),
        };
        match app.routes_repo(owner, name, self.clock.now()).await {
            Ok(true) => None,
            Ok(false) => Some("GitHub App does not cover this repo; act on GitHub or dismiss.".into()),
            Err(_) => Some("Could not verify GitHub App coverage; act on GitHub or dismiss.".into()),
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

    pub(crate) async fn answer_loose_card(&self, card: &Card, loose: &CardLoose, text: &str) -> Result<Value> {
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

        // Re-check card state and claim status before touching external systems.
        {
            let _g = self.lock.lock().await;
            if !self.cards()?.iter().any(|c| c.seq == card.seq) {
                bail!("card {} is already resolved", card.id);
            }
            if self.loose_pr_claimed(&loose.repo, loose.number)? {
                bail!(
                    "a ticket or worker tracks {}#{} now, so card {} is stale; dismiss it instead",
                    loose.repo,
                    loose.number,
                    card.id
                );
            }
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
        if loose.cause.active_on(&live) == Some(false) {
            let _g = self.lock.lock().await;
            self.resolve_cards(|c| c.seq == card.seq, &format!("cleared at {}", short_sha(&live.head)))?;
            bail!("{}#{} no longer needs {:?} at {}", loose.repo, loose.number, want_action, short_sha(&live.head));
        }
        if live.is_fork == Some(true) {
            bail!(
                "{}#{} is a fork {}; act on {} or dismiss",
                loose.repo,
                loose.number,
                pr_noun(&cr.forge),
                cr.forge.name()
            );
        }
        if cr.forge == Forge::Github {
            let authors = self.board_authors().await?;
            if !authors.wrote(live.author.as_ref()) {
                bail!("{}#{} is from an external author; act on GitHub or dismiss", loose.repo, loose.number);
            }
        }

        // Route to an existing open board ticket when present instead of spawning a duplicate.
        let target_ticket = {
            let _g = self.lock.lock().await;
            if self.loose_pr_claimed(&loose.repo, loose.number)? {
                bail!(
                    "a ticket or worker tracks {}#{} now, so card {} is stale; dismiss it instead",
                    loose.repo,
                    loose.number,
                    card.id
                );
            }
            self.loose_target_ticket(&loose.repo, loose.number, live.closing_issue.as_deref())?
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

        // Recover an already-launched thread if a previous attempt failed during PR linking.
        let pending_key = self.pending_loose_key(&loose.repo, loose.number);
        let mut pending = self
            .store
            .meta_get(&pending_key)?
            .and_then(|raw| serde_json::from_str::<PendingLooseFix>(&raw).ok())
            .filter(|p| p.pr_url == pr_url && crate::wf_pr::same_head(&p.head, &live.head));
        if let Some(saved) = &pending {
            match self.harness().read_thread(&ReadThread::latest(&saved.thread_id)).await {
                Ok(read) if read.thread.archived != Some(true) => {}
                Ok(_) => {
                    let _ = self.store.meta_del(&pending_key);
                    pending = None;
                }
                Err(e) if e.is_not_found() => {
                    let _ = self.store.meta_del(&pending_key);
                    pending = None;
                }
                Err(e) => {
                    bail!(
                        "could not verify previously launched fix thread {} before retrying PR link: {e}",
                        saved.thread_id
                    );
                }
            }
        }

        let (thread_id, thread_link, project_id, local_branch, title) = match pending {
            Some(saved) => (saved.thread_id, saved.link, saved.project_id, saved.branch, saved.title),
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
                if let Some(reason) = self.loose_app_coverage_error(&cr).await {
                    bail!("{reason}");
                }
                let project_id = project["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow!("matched T3 project has no id"))?
                    .to_string();
                let workspace_root = project["workspaceRoot"].as_str();
                let occupied = self.project_occupied_branches(&project_id, workspace_root).await?;
                let local_branch = pick_local_branch(&head_branch, loose.number, loose.cause, &occupied);
                let resolved = self
                    .resolve_ticket_model(workspace_root, Some(&project_id), None, None, None, &LaunchModel::Inherit)
                    .await?;
                let failing_summary = live.checks.as_ref().and_then(|c| {
                    (!c.failing.is_empty()).then(|| c.failing.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
                });
                let title = format!("PR #{}: {}", loose.number, want_action);
                let prompt =
                    build_fix_prompt(loose, &live, &pr_url, &head_branch, &local_branch, failing_summary.as_deref());
                let launch = Launch {
                    place: Place::Project(project_id.clone()),
                    title: title.clone(),
                    model: ModelSelection::from_json(&resolved.selection)?,
                    message: Some(prompt),
                    runtime_mode: self.config().board.runtime_mode.clone(),
                    interaction_mode: None,
                    workspace_strategy: Some(WorkspaceStrategy::Worktree {
                        branch: Some(local_branch.clone()),
                        base_ref: Some(format!("origin/{head_branch}")),
                        start_from_origin: Some(true),
                    }),
                    client_request_id: Some(format!("inspan-loose-{}", random_id())),
                };
                let launched = self.harness().launch_thread(&launch).await?;
                resolved.keep_pick();
                let record = PendingLooseFix {
                    thread_id: launched.thread_id.clone(),
                    link: launched.link.clone(),
                    project_id: project_id.clone(),
                    pr_url: pr_url.clone(),
                    branch: local_branch.clone(),
                    head: live.head.clone(),
                    cause: loose.cause.as_str().to_string(),
                    title: title.clone(),
                };
                self.store.meta_set(&pending_key, &serde_json::to_string(&record)?)?;
                (launched.thread_id, launched.link, project_id, local_branch, title)
            }
        };

        // Link the PR to the launched thread; keep PendingLooseFix and leave the card open on failure.
        if let Err(e) = self.harness().link_pull_request(&thread_id, &pr_url).await {
            bail!(
                "launched fix thread {thread_id}, but linking {pr_url} failed ({e}); retry to link it without launching a duplicate"
            );
        }

        // Only once launched AND linked: track the thread + PR on the board and resolve the loose card(s).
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
            let mut th = json!({
                "threadId": thread_id,
                "status": "running",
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
