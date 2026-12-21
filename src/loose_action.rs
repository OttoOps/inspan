use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{
    BOARD, Card, CardRef, Issue, Launching, Origin, Own, ProjectMatch, PushOrigins, Tracker, bind_card_token,
    parse_remote, random_id, same_card, web_port,
};
use crate::codehost::{Change, ChangeRef, ClosingIssue, Forge, State, Viewed};
use crate::github_app::{Level, Need, Route, route_needing};
use crate::harness::{
    Delivery, HarnessError, Launch, LaunchStatus, ListThreads, Message, ModelSelection, Place, ReadThread,
    WorkspaceStrategy,
};
use crate::merge::checks;
use crate::report_state::{IssueAsk, ReadOutcome};
use crate::store::{Identity, LaunchModel, Link, LinkPr, LooseSource, WaitingItem};
use crate::wf::{Wf, capped, header};

const RECEIVED: &str = "Already received";
const RESEND: &str = "Send again";
const PENDING_LOOSE_PREFIX: &str = "loose_fix:";
const LOOSE_ERROR_PREFIX: &str = "loose_fix_error:";
const FAILED_LOOSE_BRANCHES_PREFIX: &str = "loose_fix_failed:";
const READY_WAITS_MS: [u64; 6] = [250, 500, 750, 1000, 1250, 1500];
const READY_BUDGET: Duration = Duration::from_secs(6);
const CLAIM_WAIT: Duration = Duration::from_secs(10);
const FOLLOW_UP_WAITS_SECS: [u64; 7] = [2, 3, 5, 5, 10, 15, 20];
const FOLLOW_UP_BUDGET: Duration = Duration::from_secs(90);
const READ_ROOM: Duration = Duration::from_millis(250);
const BACKGROUND_BUDGET: Duration = Duration::from_secs(30);
const FOLLOW_UP_ROOM: Duration = Duration::from_secs(5);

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

    fn cleared_on(self, o: &Change) -> bool {
        match self {
            LooseCause::Checks => checks(o) == Some("passing"),
            _ => self.active_on(o) == Some(false),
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

#[derive(Default)]
pub(crate) struct LooseReconcileCache {
    projects: Option<Vec<Value>>,
    origins: HashMap<String, Origin>,
    push_urls: HashMap<String, PushOrigins>,
    branches: HashMap<String, Option<Vec<String>>>,
}

enum TargetTicket {
    None,
    One(Box<Link>),
    Ambiguous,
    AmbiguousFiling,
    VerifyIssue(IssueAsk),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FailedLooseBranches {
    head: String,
    branches: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    causes: Vec<CarriedCause>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CarriedCause {
    cause: String,
    head: String,
}

impl CarriedCause {
    fn of(rec: &PendingLooseFix, with_launched: bool) -> Vec<CarriedCause> {
        let launched = with_launched.then(|| CarriedCause { cause: rec.cause.clone(), head: rec.head.clone() });
        let queued = rec.pending_extra_sends.iter().map(|e| CarriedCause {
            cause: e.cause.clone(),
            head: if e.head.is_empty() { rec.head.clone() } else { e.head.clone() },
        });
        launched.into_iter().chain(queued).collect()
    }
}

fn merge_failed_loose(
    cur: Option<&str>,
    head: &str,
    branch: Option<&str>,
    causes: &[CarriedCause],
) -> Option<Option<String>> {
    let branch = branch.filter(|b| !b.is_empty());
    if branch.is_none() && causes.is_empty() {
        return None;
    }
    let mut rec = cur
        .and_then(|raw| serde_json::from_str::<FailedLooseBranches>(raw).ok())
        .unwrap_or_else(|| FailedLooseBranches { head: head.to_string(), branches: Vec::new(), causes: Vec::new() });
    if !crate::wf_pr::same_head(&rec.head, head) {
        rec.head = head.to_string();
        rec.branches.clear();
    }
    if let Some(b) = branch
        && !rec.branches.iter().any(|x| x == b)
    {
        rec.branches.push(b.to_string());
    }
    for c in causes {
        if !rec.causes.iter().any(|x| x.cause == c.cause && crate::wf_pr::same_head(&x.head, &c.head)) {
            rec.causes.push(c.clone());
        }
    }
    serde_json::to_string(&rec).ok().map(Some)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingExtraSend {
    cause: String,
    #[serde(default)]
    head: String,
    prompt: String,
    client_request_id: String,
    #[serde(default)]
    delivered: bool,
    #[serde(default)]
    attempt: SendAttempt,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SendAttempt {
    #[default]
    Unknown,
    Fresh,
    Session(String),
    Verify(i64),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingLooseFix {
    client_request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
    project_id: String,
    repo: String,
    number: u64,
    pr_url: String,
    branch: String,
    #[serde(default)]
    base_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runtime_mode: Option<String>,
    head: String,
    cause: String,
    title: String,
    #[serde(default)]
    prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(default = "default_true")]
    slot_held: bool,
    #[serde(default)]
    background_paused: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending_extra_sends: Vec<PendingExtraSend>,
}

pub(crate) fn count_held_loose_rows(
    rows: &[(String, String)],
    open_threads: &HashSet<String>,
    exclude_key: Option<&str>,
) -> usize {
    let mut count = 0;
    for (key, raw) in rows {
        if exclude_key == Some(key.as_str()) {
            continue;
        }
        if let Ok(p) = serde_json::from_str::<PendingLooseFix>(raw)
            && p.slot_held
            && !p.thread_id.as_ref().is_some_and(|t| open_threads.contains(t))
        {
            count += 1;
        }
    }
    count
}

fn default_true() -> bool {
    true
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
    let bases = [
        format!("fix/pr-{number}-{}", cause.as_str()),
        format!("inspan-pr-{number}-{}", cause.as_str()),
        format!("pr-{number}-{}", cause.as_str()),
    ];
    for base in &bases {
        if !branch_collides(base, occupied) {
            return base.clone();
        }
        for n in 2..=99 {
            let candidate = format!("{base}-{n}");
            if !branch_collides(&candidate, occupied) {
                return candidate;
            }
        }
    }
    // Flat random name without `/` cannot collide with any namespace ref prefix such as `fix`.
    format!("inspan-fix-{number}-{}", random_id())
}

fn is_branch_collision_error(err: &HarnessError) -> bool {
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("already exists")
        || msg.contains("cannot lock ref")
        || msg.contains("branch collision")
        || (msg.contains("worktree") && msg.contains("branch"))
}

fn is_terminal_launch_failure(status: Option<&str>) -> bool {
    matches!(status, Some("failed" | "rolled_back" | "rejected" | "error" | "cancelled" | "interrupted"))
}

fn is_preparing_status(status: Option<&str>) -> bool {
    matches!(status, Some("preparing" | "starting" | "queued" | "pending"))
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

pub(crate) struct LooseReceipt {
    refusal: Option<String>,
    _guard: Option<std::fs::File>,
}

struct DrainedFix {
    raw: String,
    status: Option<String>,
    link: Option<String>,
}

enum ThreadState {
    Ready { status: String, link: Option<String> },
    Preparing,
    Failed(String),
}

struct FixThread<'a> {
    req_id: &'a str,
    thread_id: &'a str,
    link: Option<&'a str>,
    branch: &'a str,
    cause: &'a str,
    head: &'a str,
}

impl<'a> FixThread<'a> {
    fn of(rec: &'a PendingLooseFix) -> FixThread<'a> {
        FixThread {
            req_id: &rec.client_request_id,
            thread_id: rec.thread_id.as_deref().unwrap_or_default(),
            link: rec.link.as_deref(),
            branch: &rec.branch,
            cause: &rec.cause,
            head: &rec.head,
        }
    }
}

impl Wf {
    fn pending_loose_key(&self, repo: &str, number: u64) -> String {
        let canon = self.canonical_github_repo(repo).to_ascii_lowercase();
        format!("{PENDING_LOOSE_PREFIX}{canon}#{number}")
    }

    fn failed_loose_branches_key(&self, repo: &str, number: u64) -> String {
        let canon = self.canonical_github_repo(repo).to_ascii_lowercase();
        format!("{FAILED_LOOSE_BRANCHES_PREFIX}{canon}#{number}")
    }

    fn remember_failed_loose_branch(&self, repo: &str, number: u64, head: &str, branch: &str) {
        let key = self.failed_loose_branches_key(repo, number);
        let _ = self.store.meta_update(&key, |cur| merge_failed_loose(cur, head, Some(branch), &[]));
    }

    #[allow(clippy::too_many_arguments)]
    fn fail_pending_loose(
        &self,
        key: &str,
        req_id: &str,
        repo: &str,
        number: u64,
        head: &str,
        branch: Option<&str>,
        launch_accepted: bool,
    ) {
        let failed_key = self.failed_loose_branches_key(repo, number);
        let moved = self.store.meta_update_pair(key, &failed_key, |pending, failed| {
            let owned = pending
                .and_then(|raw| serde_json::from_str::<PendingLooseFix>(raw).ok())
                .filter(|r| r.client_request_id == req_id);
            let causes = owned.as_ref().map(|r| CarriedCause::of(r, launch_accepted)).unwrap_or_default();
            (owned.map(|_| None), merge_failed_loose(failed, head, branch, &causes))
        });
        if let Err(e) = moved {
            tracing::warn!("recording a failed loose PR fix failed: {e:#}");
        }
    }

    fn loose_stop_message(&self, rec: &PendingLooseFix, reason: &str) -> (String, String) {
        let short = rec.repo.rsplit('/').next().unwrap_or(&rec.repo);
        let action = LooseCause::parse(&rec.cause).map(|c| c.action_label()).unwrap_or("fix");
        let text = self.redact(format!(
            "The {action:?} fix thread for {}#{} did not finish: {reason}. Use the card's fix button again to retry.",
            rec.repo, rec.number
        ));
        (format!("{short}#{}", rec.number), text)
    }

    fn loose_fix_stopped(&self, rec: &PendingLooseFix, reason: &str) {
        let (label, text) = self.loose_stop_message(rec, reason);
        if let Err(e) = self.launch_failed(&label, &text) {
            tracing::warn!("recording a stopped loose PR fix on the board failed: {e:#}");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn carried_sends(
        &self,
        loose: &CardLoose,
        live: &Change,
        pr_url: &str,
        head_branch: &str,
        local_branch: &str,
        launched_cause: &str,
        failing_summary: Option<&str>,
    ) -> Vec<PendingExtraSend> {
        let key = self.failed_loose_branches_key(&loose.repo, loose.number);
        let carried = self
            .store
            .meta_get(&key)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<FailedLooseBranches>(&raw).ok())
            .map(|r| r.causes)
            .unwrap_or_default();
        let mut causes: Vec<LooseCause> = Vec::new();
        for c in carried.iter().filter(|c| crate::wf_pr::same_head(&c.head, &live.head)) {
            if let Some(cause) = LooseCause::parse(&c.cause)
                && cause.as_str() != launched_cause
                && !cause.cleared_on(live)
                && !causes.contains(&cause)
            {
                causes.push(cause);
            }
        }
        causes
            .into_iter()
            .map(|cause| {
                let other = CardLoose { cause, ..loose.clone() };
                PendingExtraSend {
                    cause: cause.as_str().to_string(),
                    head: live.head.clone(),
                    prompt: build_fix_prompt(&other, live, pr_url, head_branch, local_branch, failing_summary),
                    client_request_id: format!("inspan-loose-add-{}", random_id()),
                    delivered: false,
                    attempt: SendAttempt::Fresh,
                }
            })
            .collect()
    }

    fn failed_loose_branches(&self, repo: &str, number: u64, head: &str) -> Vec<String> {
        let key = self.failed_loose_branches_key(repo, number);
        self.store
            .meta_get(&key)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<FailedLooseBranches>(&raw).ok())
            .filter(|r| crate::wf_pr::same_head(&r.head, head))
            .map(|r| r.branches)
            .unwrap_or_default()
    }

    fn clear_failed_loose_branches(&self, repo: &str, number: u64) {
        let key = self.failed_loose_branches_key(repo, number);
        let _ = self.store.meta_del(&key);
    }

    pub(crate) fn pending_loose_fix_count(
        &self,
        open_threads: &HashSet<String>,
        exclude_key: Option<&str>,
    ) -> Result<usize> {
        let rows = self.store.meta_prefixed(PENDING_LOOSE_PREFIX)?;
        Ok(count_held_loose_rows(&rows, open_threads, exclude_key))
    }

    /// Atomically release the board ticket slot held by a loose-PR fix reservation while keeping
    /// its `thread_id` / `client_request_id` intact so any later recovery still reuses the same thread.
    pub(crate) fn release_loose_fix_slot(&self, repo: &str, number: u64) -> Result<()> {
        let key = self.pending_loose_key(repo, number);
        let _ = self.store.meta_update(&key, |cur| {
            let mut rec = serde_json::from_str::<PendingLooseFix>(cur?).ok()?;
            if !rec.slot_held {
                return None;
            }
            rec.slot_held = false;
            serde_json::to_string(&rec).ok().map(Some)
        })?;
        Ok(())
    }

    /// Atomically release the ticket slot AND pause background recovery after a permanent refusal
    /// (`link_pull_request` or harness `send`), so board ticks do not spin reacquiring the slot.
    fn release_loose_fix_slot_and_pause(&self, repo: &str, number: u64) -> Result<()> {
        let key = self.pending_loose_key(repo, number);
        let _ = self.store.meta_update(&key, |cur| {
            let mut rec = serde_json::from_str::<PendingLooseFix>(cur?).ok()?;
            if !rec.slot_held && rec.background_paused {
                return None;
            }
            rec.slot_held = false;
            rec.background_paused = true;
            serde_json::to_string(&rec).ok().map(Some)
        })?;
        Ok(())
    }

    /// Atomically mutate a `PendingLooseFix` in place only if its stored `client_request_id`
    /// still matches `expected_req_id`. Preserves fields mutated concurrently (e.g. `slot_held`
    /// released by card dismissal).
    fn mutate_pending_loose<F>(&self, key: &str, expected_req_id: &str, mutate: F) -> Result<bool>
    where
        F: FnOnce(&mut PendingLooseFix),
    {
        self.store.meta_update(key, |cur| {
            let mut rec = serde_json::from_str::<PendingLooseFix>(cur?).ok()?;
            if rec.client_request_id != expected_req_id {
                return None;
            }
            mutate(&mut rec);
            serde_json::to_string(&rec).ok().map(Some)
        })
    }

    /// Atomically delete a `PendingLooseFix` only if its stored `client_request_id` still matches.
    fn delete_pending_loose(&self, key: &str, expected_req_id: &str) -> Result<bool> {
        self.store.meta_update(key, |cur| {
            let rec = serde_json::from_str::<PendingLooseFix>(cur?).ok()?;
            (rec.client_request_id == expected_req_id).then_some(None)
        })
    }

    /// Ensure capacity is available for a recovered fix thread before linking or tracking it.
    /// Runs inside one `BEGIN IMMEDIATE` SQLite transaction so concurrent HTTP + stdio callers
    /// sharing the same state database serialize and never overshoot `maxTicketsTotal`.
    async fn reacquire_loose_slot_for_link(
        &self,
        pending_key: &str,
        req_id: &str,
        thread_id: &str,
        clear_pause: bool,
    ) -> Result<()> {
        let _g = self.lock.lock().await;
        let watch = self.run_watch()?;
        self.store.reserve_loose_meta(pending_key, PENDING_LOOSE_PREFIX, |links, pending, loose_rows, cur| {
            if links.iter().any(|l| l.child == thread_id && !l.closed) {
                return Ok(None);
            }
            if let Some(full) =
                self.ticket_cap_full_snapshot(Own::default(), &watch, links, pending, loose_rows, Some(pending_key))?
            {
                bail!("cannot track recovered fix thread: {full}");
            }
            let Some(raw) = cur else {
                bail!("fix thread reservation disappeared concurrently; retry");
            };
            let Ok(mut rec) = serde_json::from_str::<PendingLooseFix>(raw) else {
                bail!("fix thread reservation is unreadable; retry");
            };
            if rec.client_request_id != req_id {
                bail!("another fix thread launch owns this PR now; retry");
            }
            if rec.background_paused && !clear_pause {
                bail!("background delivery of fix instructions is paused; retry");
            }
            rec.slot_held = true;
            if clear_pause {
                rec.background_paused = false;
            }
            Ok(Some(serde_json::to_string(&rec)?))
        })?;
        Ok(())
    }

    fn pending_for_send(&self, key: &str, req_id: &str, thread_id: &str) -> Result<(String, PendingLooseFix)> {
        let raw = self.store.meta_get(key)?.ok_or_else(|| anyhow!("fix thread reservation disappeared; retry"))?;
        let rec: PendingLooseFix = serde_json::from_str(&raw)?;
        if rec.client_request_id != req_id || rec.thread_id.as_deref().is_some_and(|id| id != thread_id) {
            bail!("another fix thread launch owns this PR now; retry");
        }
        if rec.background_paused {
            bail!("background delivery of fix instructions is paused; retry");
        }
        Ok((raw, rec))
    }

    async fn drain_pending_extra_sends(&self, key: &str, req_id: &str, thread_id: &str) -> Result<DrainedFix> {
        loop {
            let (raw, rec) = self.pending_for_send(key, req_id, thread_id)?;
            let Some(extra) = rec.pending_extra_sends.iter().find(|e| !e.delivered) else {
                if rec.pending_extra_sends.is_empty() {
                    return Ok(DrainedFix { raw, status: None, link: None });
                }
                match tokio::time::timeout(BACKGROUND_BUDGET, self.verify_thread_ready(thread_id)).await?? {
                    ThreadState::Ready { status, link } => return Ok(DrainedFix { raw, status: Some(status), link }),
                    ThreadState::Preparing => bail!("fix thread is still preparing; retry"),
                    ThreadState::Failed(why) => {
                        self.stop_loose_delivery(
                            key,
                            &rec,
                            None,
                            &format!("its thread stopped during delivery ({why})"),
                        )?;
                        bail!("fix thread stopped during delivery ({why})");
                    }
                }
            };
            let wf = self.me.upgrade().ok_or_else(|| anyhow!("fix instruction delivery stopped"))?;
            let key = key.to_owned();
            let req_id = req_id.to_owned();
            let thread_id = thread_id.to_owned();
            let send_id = extra.client_request_id.clone();
            tokio::spawn(async move { wf.send_loose_instruction(&key, &req_id, &thread_id, &send_id).await }).await??;
        }
    }

    async fn send_loose_instruction(&self, key: &str, req_id: &str, thread_id: &str, send_id: &str) -> Result<()> {
        let Some(_sending) = Launching::claim(self, format!("loose-send:{send_id}")) else {
            bail!("an earlier delivery of this instruction has not answered yet");
        };
        if self.retry_loose_receipt(key, req_id, send_id)? {
            return Ok(());
        }
        let guard = self.store.try_lock_loose_send(send_id)?;
        let (_, rec) = self.pending_for_send(key, req_id, thread_id)?;
        let Some(extra) = rec.pending_extra_sends.into_iter().find(|e| e.client_request_id == send_id && !e.delivered)
        else {
            return Ok(());
        };
        if matches!(extra.attempt, SendAttempt::Unknown | SendAttempt::Verify(_)) {
            return self.ask_loose_delivery(key, req_id, send_id);
        }
        let send = Message {
            thread_id: thread_id.to_owned(),
            message: extra.prompt,
            delivery: Delivery::Queue,
            client_request_id: Some(extra.client_request_id),
        };
        let mut session_changed = false;
        let mut before = |ns: Option<String>, _| {
            if let SendAttempt::Session(original) = &extra.attempt
                && ns.as_ref() != Some(original)
            {
                session_changed = true;
                return false;
            }
            self.store
                .meta_update(key, |raw| {
                    let mut current: PendingLooseFix = serde_json::from_str(raw?).ok()?;
                    if current.client_request_id != req_id
                        || current.background_paused
                        || current.thread_id.as_deref().is_some_and(|id| id != thread_id)
                    {
                        return None;
                    }
                    let queued = current
                        .pending_extra_sends
                        .iter_mut()
                        .find(|e| e.client_request_id == send_id && !e.delivered)?;
                    queued.attempt = ns.map(SendAttempt::Session).unwrap_or_default();
                    serde_json::to_string(&current).ok().map(Some)
                })
                .unwrap_or(false)
        };
        let result = self.harness().send_checked(&send, &mut before).await;
        let refusal = match result {
            Ok(_) => None,
            Err(_) if session_changed => return self.ask_loose_delivery(key, req_id, send_id),
            Err(e) if e.is_uncertain_send() => return Err(e.into()),
            Err(e @ (HarnessError::Tool(_) | HarnessError::Unsupported(_))) => {
                Some(self.redact(format!("sending it the next instruction failed ({e})")))
            }
            Err(e) => return Err(e.into()),
        };
        if let Err(e) = self.record_loose_receipt(key, req_id, send_id, refusal.as_deref()) {
            self.store.unrecorded_loose_sends().insert(send_id.to_owned(), LooseReceipt { refusal, _guard: guard });
            self.retry_loose_write_later(key.to_owned(), req_id.to_owned(), send_id.to_owned());
            return Err(e);
        }
        if let Some(reason) = refusal {
            bail!("{reason}");
        }
        Ok(())
    }

    fn ask_loose_delivery(&self, key: &str, req_id: &str, send_id: &str) -> Result<()> {
        let raw = self.store.meta_get(key)?.ok_or_else(|| anyhow!("fix reservation disappeared"))?;
        let mut rec: PendingLooseFix = serde_json::from_str(&raw)?;
        let Some(index) = rec
            .pending_extra_sends
            .iter()
            .position(|e| e.client_request_id == send_id && !e.delivered && rec.client_request_id == req_id)
        else {
            bail!("fix instruction changed; retry")
        };
        let extra = &rec.pending_extra_sends[index];
        let cause = LooseCause::parse(&extra.cause).ok_or_else(|| anyhow!("unknown fix instruction"))?;
        let prior = match extra.attempt {
            SendAttempt::Verify(seq) => Some(seq),
            SendAttempt::Fresh => bail!("fix instruction changed; retry"),
            _ => None,
        };
        let why = if matches!(extra.attempt, SendAttempt::Session(_)) {
            "The T3 session changed"
        } else {
            "Delivery history is unavailable"
        };
        let head = if extra.head.is_empty() { &rec.head } else { &extra.head };
        let text = self.redact(format!(
            "{why}. Check the fix thread for {}#{} at {}. Did it receive the {:?} instruction?",
            rec.repo,
            rec.number,
            short_sha(head),
            cause.action_label()
        ));
        let loose = CardLoose {
            cause,
            repo: rec.repo.clone(),
            number: rec.number,
            head: head.clone(),
            branch: None,
            base_branch: None,
            action: Some("Verify delivery".into()),
            reason: Some(text.clone()),
        };
        let data = json!({"kind": "error", "options": [RECEIVED, RESEND], "loosePr": loose, "pr": {"url": rec.pr_url}});
        let item = WaitingItem {
            id: String::new(),
            from: Some(format!("{}#{}", rec.repo, rec.number)),
            text: crate::board::card_text(&text),
            link: rec.link.clone(),
            at: self.now(),
        };
        rec.slot_held = false;
        rec.background_paused = true;
        self.store.ask_loose_delivery(key, &raw, prior, item, &data, |seq| {
            rec.pending_extra_sends[index].attempt = SendAttempt::Verify(seq);
            Ok(serde_json::to_string(&rec)?)
        })?;
        self.changed();
        bail!("{text} Choose {RECEIVED:?} or {RESEND:?} on the board.")
    }

    fn answer_loose_delivery(&self, card: &Card, loose: &CardLoose, text: &str) -> Result<Value> {
        let received = text.eq_ignore_ascii_case(RECEIVED);
        if !received && !text.eq_ignore_ascii_case(RESEND) {
            bail!("choose {RECEIVED:?} or {RESEND:?}");
        }
        let key = self.pending_loose_key(&loose.repo, loose.number);
        let raw = self.store.meta_get(&key)?.ok_or_else(|| anyhow!("this fix is no longer pending"))?;
        let mut rec: PendingLooseFix = serde_json::from_str(&raw)?;
        let Some(extra) = rec
            .pending_extra_sends
            .iter_mut()
            .find(|e| matches!(e.attempt, SendAttempt::Verify(seq) if seq == card.seq))
        else {
            bail!("this delivery question is no longer current")
        };
        extra.delivered = received;
        extra.attempt = SendAttempt::Fresh;
        rec.background_paused = false;
        self.store.answer_loose_delivery(&key, &raw, &serde_json::to_string(&rec)?, card.seq, text, &self.now())?;
        self.changed();
        self.follow_up_loose_fix(&key, &rec.client_request_id);
        Ok(json!({"card":card.id, "received":received}))
    }

    fn retry_loose_write_later(&self, key: String, req_id: String, send_id: String) {
        let weak = self.me.clone();
        tokio::spawn(async move {
            let mut delay = Duration::from_secs(1);
            loop {
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(BACKGROUND_BUDGET);
                let Some(wf) = weak.upgrade() else { return };
                let Some(_sending) = Launching::claim(&wf, format!("loose-send:{send_id}")) else { continue };
                if wf.retry_loose_receipt(&key, &req_id, &send_id).is_ok() {
                    return;
                }
            }
        });
    }

    fn retry_loose_receipt(&self, key: &str, req_id: &str, send_id: &str) -> Result<bool> {
        let Some(receipt) = self.store.unrecorded_loose_sends().remove(send_id) else { return Ok(false) };
        if let Err(e) = self.record_loose_receipt(key, req_id, send_id, receipt.refusal.as_deref()) {
            self.store.unrecorded_loose_sends().insert(send_id.to_owned(), receipt);
            return Err(e);
        }
        Ok(true)
    }

    fn record_loose_receipt(&self, key: &str, req_id: &str, send_id: &str, refusal: Option<&str>) -> Result<()> {
        if let Some(reason) = refusal {
            let Some(raw) = self.store.meta_get(key)? else { return Ok(()) };
            let rec: PendingLooseFix = serde_json::from_str(&raw)?;
            if rec.client_request_id == req_id {
                self.stop_loose_delivery(key, &rec, Some(send_id), reason)?;
            }
        } else {
            self.mutate_pending_loose(key, req_id, |rec| {
                if let Some(extra) = rec.pending_extra_sends.iter_mut().find(|e| e.client_request_id == send_id) {
                    extra.delivered = true;
                }
            })?;
        }
        Ok(())
    }

    fn stop_loose_delivery(
        &self,
        key: &str,
        rec: &PendingLooseFix,
        refused_send: Option<&str>,
        reason: &str,
    ) -> Result<()> {
        let failed_key = self.failed_loose_branches_key(&rec.repo, rec.number);
        let notice_key = format!("{LOOSE_ERROR_PREFIX}{}", random_id());
        let notice = serde_json::to_string(&self.loose_stop_message(rec, reason))?;
        let (changed, _) = self.store.meta_update_pair_notifying(
            key,
            &failed_key,
            Some((&notice_key, &notice, &self.now())),
            |pending, failed, close| {
                let Some(mut current) = pending
                    .and_then(|raw| serde_json::from_str::<PendingLooseFix>(raw).ok())
                    .filter(|r| r.client_request_id == rec.client_request_id)
                else {
                    return (None, None);
                };
                if let Some(id) = refused_send {
                    let Some(extra) =
                        current.pending_extra_sends.iter_mut().find(|e| e.client_request_id == id && !e.delivered)
                    else {
                        return (None, None);
                    };
                    extra.attempt = SendAttempt::Fresh;
                    current.slot_held = false;
                    current.background_paused = true;
                    (serde_json::to_string(&current).ok().map(Some), None)
                } else {
                    *close = current.pending_extra_sends.iter().find_map(|e| match e.attempt {
                        SendAttempt::Verify(seq) => Some(seq),
                        _ => None,
                    });
                    let causes = CarriedCause::of(&current, true);
                    (Some(None), merge_failed_loose(failed, &current.head, Some(&current.branch), &causes))
                }
            },
        )?;
        if changed {
            self.post_pending_loose_error(&notice_key, &notice);
        }
        Ok(())
    }

    fn post_pending_loose_error(&self, key: &str, notice: &str) {
        let post = || -> Result<()> {
            let (label, text): (String, String) = serde_json::from_str(notice)?;
            if self.store.post_loose_error(key, notice, &label, &text, &self.now())? {
                self.changed();
            }
            Ok(())
        };
        if let Err(e) = post() {
            tracing::warn!("posting a stopped loose PR fix failed: {e:#}");
        }
    }

    fn link_tracks_pr(&self, ln: &Link, canon_repo: &str, number: u64) -> bool {
        if let Some(p) = &ln.pr {
            if p.number == number && self.canonical_github_repo(&p.repo).eq_ignore_ascii_case(canon_repo) {
                return true;
            }
            if p.followups
                .iter()
                .any(|(r, n)| *n == number && self.canonical_github_repo(r).eq_ignore_ascii_case(canon_repo))
            {
                return true;
            }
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
    /// Returns `Ambiguous` when multiple distinct open tickets match or when the closing-issue list is truncated.
    fn loose_target_ticket(
        &self,
        repo: &str,
        number: u64,
        closing_issues: &[ClosingIssue],
        closing_truncated: bool,
        verified: Option<&ClosingIssue>,
    ) -> Result<TargetTicket> {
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

        // 2. If GitHub truncated closingIssuesReferences, we cannot safely route without risking ambiguity.
        if closing_truncated {
            return Ok(TargetTicket::Ambiguous);
        }

        // 3. Match ALL live closing issue references against open board tickets.
        let mut matched: Vec<Link> = Vec::new();
        for issue in closing_issues {
            for t in crate::loose::issue_tickets(&tickets, &issue.slug, issue.node.as_deref()) {
                if !matched.iter().any(|m| m.child == t.child) {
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

        // 4. Fall back to the loose row only for non-Closes sources (never trust a stale Closes row).
        if let Some(route) = self.loose_pr_for_routing(repo, number)?
            && route.row.source != LooseSource::Closes
        {
            if route.ambiguous_filing {
                return Ok(TargetTicket::AmbiguousFiling);
            }
            let row = route.row;
            if !row.issue_ref.is_empty() && closing_issues.is_empty() {
                let mut by_issue = crate::loose::issue_tickets(&tickets, &row.issue_ref, row.issue_node.as_deref());
                if let Some(node) = &row.issue_node
                    && !by_issue.iter().any(|t| t.identity.issue_node.is_some())
                    && tickets.iter().any(|t| {
                        t.identity.issue_node.is_none()
                            && t.identity.issue.as_deref().and_then(crate::board::parse_github_issue_only).is_some()
                    })
                {
                    let Some(current) = verified.filter(|v| v.node.as_ref() == Some(node)) else {
                        let issue = crate::board::parse_github_issue_only(&row.issue_ref)
                            .ok_or_else(|| anyhow!("invalid reported issue address"))?;
                        let (owner, repo, number) = issue.github_parts().expect("GitHub issue");
                        return Ok(TargetTicket::VerifyIssue(IssueAsk {
                            repo: format!("{owner}/{repo}"),
                            number,
                            node: Some(node.clone()),
                        }));
                    };
                    by_issue = crate::loose::issue_tickets(&tickets, &current.slug, Some(node));
                }
                if by_issue.len() > 1 {
                    return Ok(TargetTicket::Ambiguous);
                }
                if let Some(hit) = by_issue.into_iter().next() {
                    return Ok(TargetTicket::One(Box::new(hit.clone())));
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

    async fn verify_loose_issue(&self, ask: IssueAsk) -> Result<ClosingIssue> {
        let reads = crate::github::owner_read_for(
            crate::wf::issue_verify_budget(),
            self.host.issue_states(std::slice::from_ref(&ask)),
        )
        .await?;
        let [ReadOutcome::Found(facts)] = reads.as_slice() else {
            bail!("could not verify the reported issue on GitHub. Retry before routing this fix");
        };
        if Some(&facts.node_id) != ask.node.as_ref() {
            bail!("GitHub returned a different issue. Retry before routing this fix");
        }
        Ok(ClosingIssue { slug: format!("{}#{}", facts.repo, facts.number), node: ask.node })
    }

    async fn verify_project_push_target(
        &self,
        project: &Value,
        cr: &ChangeRef,
        pr_url: &str,
        cache: Option<&mut LooseReconcileCache>,
    ) -> Result<(), String> {
        let forge = cr.forge.name();
        let Some(root) = project["workspaceRoot"].as_str().filter(|s| !s.trim().is_empty()) else {
            return Err(format!("Matched T3 project has no workspace root; act on {forge} or dismiss."));
        };
        let expected_host = match &cr.forge {
            Forge::Github => "github.com",
            Forge::Gitlab { host } => host.as_str(),
        };
        let expected_port = web_port(pr_url);
        let push_origins = match cache {
            Some(c) => {
                if let Some(cached) = c.push_urls.get(root) {
                    cached.clone()
                } else {
                    let fresh = self.remotes.origin_push_urls(root).await;
                    c.push_urls.insert(root.to_string(), fresh.clone());
                    fresh
                }
            }
            None => self.remotes.origin_push_urls(root).await,
        };
        match push_origins {
            PushOrigins::Urls(urls) if !urls.is_empty() => {
                for url in urls {
                    let Some(remote) = parse_remote(&url) else {
                        return Err(format!("Project push URL could not be verified; act on {forge} or dismiss."));
                    };
                    let port_ok = match (expected_port, web_port(&url)) {
                        (Some(a), Some(b)) => a == b,
                        _ => true,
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
                    if !(port_ok && host_ok && path_ok) {
                        return Err(format!(
                            "Project push URL points to a different repository; act on {forge} or dismiss."
                        ));
                    }
                }
                Ok(())
            }
            PushOrigins::Urls(_) | PushOrigins::Absent | PushOrigins::Unavailable => {
                Err(format!("Could not verify project push URL; act on {forge} or dismiss."))
            }
        }
    }

    async fn verify_origin_base_ref_unshadowed(
        &self,
        project: &Value,
        head_branch: &str,
        forge: &str,
        cache: Option<&mut LooseReconcileCache>,
    ) -> Result<(), String> {
        let Some(root) = project["workspaceRoot"].as_str().filter(|s| !s.trim().is_empty()) else {
            return Err(format!("Matched T3 project has no workspace root; act on {forge} or dismiss."));
        };
        let shadow = format!("origin/{head_branch}");
        let local_refs = match cache {
            Some(c) => {
                if let Some(cached) = c.branches.get(root) {
                    cached.clone()
                } else {
                    let fresh = self.remotes.worktree_branches(root).await;
                    c.branches.insert(root.to_string(), fresh.clone());
                    fresh
                }
            }
            None => self.remotes.worktree_branches(root).await,
        };
        let Some(local_refs) = local_refs else {
            return Err(format!("Could not inspect local git branches; act on {forge} or dismiss."));
        };
        if local_refs.iter().any(|b| b == &shadow) {
            return Err(format!("Local branch {shadow} shadows remote branch; act on {forge} or dismiss."));
        }
        Ok(())
    }

    pub(crate) async fn loose_fix_eligibility_cached(
        &self,
        repo: &str,
        number: u64,
        o: &Change,
        cache: &mut LooseReconcileCache,
    ) -> LooseEligibility {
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
        } else {
            return LooseEligibility::Ineligible(format!("Could not verify {noun} author; act on {forge} or dismiss."));
        }
        match self.loose_target_ticket(repo, number, &o.closing_issues, o.closing_issues_truncated, None) {
            Ok(TargetTicket::One(_)) => return LooseEligibility::Eligible,
            Ok(TargetTicket::Ambiguous) => {
                return LooseEligibility::Ineligible(format!(
                    "Multiple open tickets match this {noun}; act on {forge} or dismiss."
                ));
            }
            Ok(TargetTicket::AmbiguousFiling) => {
                return LooseEligibility::Ineligible(format!(
                    "Multiple issue reports match this {noun}. Name the issue in wf.pr or act on {forge}."
                ));
            }
            Ok(TargetTicket::None | TargetTicket::VerifyIssue(_)) | Err(_) => {}
        }
        let Some(head_branch) = o.head_branch.as_deref().filter(|b| !b.trim().is_empty()) else {
            return LooseEligibility::Ineligible(format!("{noun} branch unavailable; act on {forge} or dismiss."));
        };
        let url = self.host.url(&cr);
        let issue = repo_issue(&cr, &url);
        if cache.projects.is_none() {
            match self.projects().await {
                Ok(list) => cache.projects = Some(list),
                Err(_) => {
                    return LooseEligibility::Ineligible(format!(
                        "Could not match a T3 project; act on {forge} or dismiss."
                    ));
                }
            }
        }
        let projects = cache.projects.as_deref().unwrap_or(&[]);
        let project = match self.find_unique_project_cached(&issue, projects, &mut cache.origins).await {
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
        if let Err(reason) = self.verify_project_push_target(&project, &cr, &url, Some(cache)).await {
            return LooseEligibility::Ineligible(reason);
        }
        if let Err(reason) = self.verify_origin_base_ref_unshadowed(&project, head_branch, forge, Some(cache)).await {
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
        let Some(root) = workspace_root.filter(|s| !s.trim().is_empty()) else {
            bail!("matched T3 project has no workspace root");
        };
        let Some(local_refs) = self.remotes.worktree_branches(root).await else {
            bail!("could not inspect local git branches in {root}");
        };
        for b in local_refs {
            if !b.is_empty() {
                occupied.insert(b);
            }
        }
        Ok(occupied)
    }

    async fn verify_expected_thread(&self, saved: &PendingLooseFix) -> Option<(String, Option<String>)> {
        let exp = saved.expected_thread_id.as_deref().filter(|s| !s.is_empty())?;
        let read = self.harness().read_thread(&ReadThread::latest(exp)).await.ok()?;
        if read.thread.id != exp {
            return None;
        }
        if read.thread.archived == Some(true) {
            return None;
        }
        if read.thread.project_id.as_deref() != Some(saved.project_id.as_str()) {
            return None;
        }
        Some((read.thread.id, read.thread.link))
    }

    async fn verify_thread_ready(&self, thread_id: &str) -> Result<ThreadState> {
        match self.harness().read_thread(&ReadThread::latest(thread_id)).await {
            Ok(read) => {
                if read.thread.id != thread_id {
                    bail!("T3 returned mismatched thread id {} for requested thread {}", read.thread.id, thread_id);
                }
                if read.thread.archived == Some(true) {
                    return Ok(ThreadState::Failed("archived".into()));
                }
                let st = read.thread.status.as_str();
                if is_terminal_launch_failure(Some(st)) {
                    return Ok(ThreadState::Failed(st.to_string()));
                }
                if is_preparing_status(Some(st)) || st.is_empty() {
                    return Ok(ThreadState::Preparing);
                }
                // Any non-preparing, non-terminal status (running, idle, completed, waiting, awaiting_approval)
                // with an attached worktree is ready to link and track.
                if read.thread.worktree_path.as_deref().is_none_or(|w| w.trim().is_empty()) {
                    return Ok(ThreadState::Failed("worktree missing".into()));
                }
                Ok(ThreadState::Ready { status: st.to_string(), link: read.thread.link })
            }
            Err(e) if e.is_not_found() => Ok(ThreadState::Failed("not_found".into())),
            Err(e) => Err(e.into()),
        }
    }

    async fn await_thread_ready(&self, thread_id: &str) -> Result<ThreadState> {
        let deadline = tokio::time::Instant::now() + READY_BUDGET;
        let last_probe = deadline - READ_ROOM;
        let mut waits = READY_WAITS_MS.into_iter();
        let longest = READY_WAITS_MS[READY_WAITS_MS.len() - 1];
        loop {
            let started = tokio::time::Instant::now();
            let Ok(read) = tokio::time::timeout_at(deadline, self.verify_thread_ready(thread_id)).await else {
                return Ok(ThreadState::Preparing);
            };
            let state = read?;
            if !matches!(state, ThreadState::Preparing) || started >= last_probe {
                return Ok(state);
            }
            let wait = Duration::from_millis(waits.next().unwrap_or(longest));
            tokio::time::sleep_until(last_probe.min(tokio::time::Instant::now() + wait)).await;
        }
    }

    async fn claim_loose_pr(&self, key: String) -> Option<Launching<'_>> {
        let until = tokio::time::Instant::now() + CLAIM_WAIT;
        loop {
            if let Some(claim) = Launching::claim(self, key.clone()) {
                return Some(claim);
            }
            if tokio::time::Instant::now() >= until {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn pending_loose_waits(&self, pending_key: &str, req_id: &str) -> bool {
        self.store
            .meta_get(pending_key)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<PendingLooseFix>(&raw).ok())
            .is_some_and(|r| r.client_request_id == req_id && !r.background_paused)
    }

    fn follow_up_loose_fix(&self, pending_key: &str, req_id: &str) {
        let Some(wf) = self.me.upgrade() else { return };
        let key = pending_key.to_string();
        let rid = req_id.to_string();
        tokio::spawn(async move {
            let Some(_once) = Launching::claim(&wf, format!("loose-follow-up:{rid}")) else { return };
            let deadline = tokio::time::Instant::now() + FOLLOW_UP_BUDGET;
            let last_probe = deadline - FOLLOW_UP_ROOM;
            let longest = FOLLOW_UP_WAITS_SECS[FOLLOW_UP_WAITS_SECS.len() - 1];
            let mut waits = FOLLOW_UP_WAITS_SECS.into_iter();
            loop {
                let wait = Duration::from_secs(waits.next().unwrap_or(longest));
                tokio::time::sleep_until(last_probe.min(tokio::time::Instant::now() + wait)).await;
                if !wf.pending_loose_waits(&key, &rid) {
                    return;
                }
                let started = tokio::time::Instant::now();
                match tokio::time::timeout_at(deadline, Box::pin(wf.reconcile_pending_loose_fix(&key))).await {
                    Ok(Err(e)) => tracing::warn!("reconciling a preparing loose PR fix failed: {e:#}"),
                    Ok(Ok(())) => {}
                    Err(_) => return,
                }
                if started >= last_probe {
                    return;
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_extra_cause(
        &self,
        pending_key: &str,
        req_id: &str,
        loose: &CardLoose,
        live: &Change,
        pr_url: &str,
        local_branch: &str,
        launched_cause: Option<&str>,
        launched_head: Option<&str>,
    ) -> Result<()> {
        let needs_extra = launched_cause.is_some_and(|c| c != loose.cause.as_str())
            || launched_head.is_some_and(|h| !crate::wf_pr::same_head(h, &live.head));
        if !needs_extra {
            return Ok(());
        }
        let head_branch = live.head_branch.as_deref().or(loose.branch.as_deref()).unwrap_or(local_branch);
        let failing_summary = live.checks.as_ref().and_then(|c| {
            (!c.failing.is_empty()).then(|| c.failing.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
        });
        let extra_prompt = build_fix_prompt(loose, live, pr_url, head_branch, local_branch, failing_summary.as_deref());
        let cause_str = loose.cause.as_str().to_string();
        let head_str = live.head.clone();
        let queued = self.mutate_pending_loose(pending_key, req_id, |rec| {
            if !rec
                .pending_extra_sends
                .iter()
                .any(|e| e.cause == cause_str && (e.head.is_empty() || crate::wf_pr::same_head(&e.head, &head_str)))
            {
                rec.pending_extra_sends.push(PendingExtraSend {
                    cause: cause_str,
                    head: head_str,
                    prompt: extra_prompt,
                    client_request_id: format!("inspan-loose-add-{}", random_id()),
                    delivered: false,
                    attempt: SendAttempt::Fresh,
                });
            }
        })?;
        if !queued {
            bail!(
                "the fix thread for {}#{} stopped before your {:?} instruction was queued; retry",
                loose.repo,
                loose.number,
                loose.cause.action_label()
            );
        }
        Ok(())
    }

    fn accept_preparing(
        &self,
        card: &Card,
        loose: &CardLoose,
        live: &Change,
        pr_url: &str,
        pending_key: &str,
        fix: &FixThread<'_>,
    ) -> Result<Value> {
        self.queue_extra_cause(
            pending_key,
            fix.req_id,
            loose,
            live,
            pr_url,
            fix.branch,
            Some(fix.cause),
            Some(fix.head),
        )?;
        self.follow_up_loose_fix(pending_key, fix.req_id);
        Ok(json!({
            "card": card.id,
            "launched": true,
            "preparing": true,
            "threadId": fix.thread_id,
            "link": fix.link,
            "branch": fix.branch,
            "prUrl": pr_url,
        }))
    }

    async fn recheck_pending(&self, pending_key: &str, rec: &mut PendingLooseFix) -> Result<ThreadState> {
        let tid = rec.thread_id.clone().unwrap_or_default();
        let state = self.await_thread_ready(&tid).await;
        if !matches!(state, Ok(ThreadState::Failed(_)))
            && let Some(extra) = rec.pending_extra_sends.iter().find(|e| matches!(e.attempt, SendAttempt::Verify(_)))
        {
            self.ask_loose_delivery(pending_key, &rec.client_request_id, &extra.client_request_id)?;
        }
        if !matches!(state, Ok(ThreadState::Ready { .. } | ThreadState::Failed(_))) && rec.background_paused {
            let _ = self.mutate_pending_loose(pending_key, &rec.client_request_id, |r| r.background_paused = false);
            rec.background_paused = false;
        }
        let state = match state {
            Ok(state) => state,
            Err(e) => {
                self.follow_up_loose_fix(pending_key, &rec.client_request_id);
                return Err(e);
            }
        };
        if let ThreadState::Ready { status, link } = &state {
            let st_c = status.clone();
            let lk_c = link.clone();
            let _ = self.mutate_pending_loose(pending_key, &rec.client_request_id, |r| {
                r.status = Some(st_c);
                if r.link.is_none() {
                    r.link = lk_c;
                }
            });
            rec.status = Some(status.clone());
            if rec.link.is_none() {
                rec.link = link.clone();
            }
        }
        Ok(state)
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

    async fn dispatch_loose_checked(
        &self,
        pending_key: &str,
        req_id: &str,
        require_ns: Option<&str>,
        launch: &Launch,
    ) -> Result<crate::harness::Launched, HarnessError> {
        let key = pending_key.to_string();
        let rid = req_id.to_string();
        let want_ns = require_ns.map(str::to_string);
        let mut before = |ns: Option<String>, expected: Option<String>| -> bool {
            if let Some(ref req_ns) = want_ns
                && ns.as_deref() != Some(req_ns.as_str())
            {
                return false;
            }
            self.mutate_pending_loose(&key, &rid, |rec| {
                if ns.is_some() {
                    rec.namespace = ns;
                }
                if expected.is_some() {
                    rec.expected_thread_id = expected;
                }
            })
            .unwrap_or(false)
        };
        self.harness().launch_checked(launch, &mut before).await
    }

    async fn refresh_for_collision_retry(
        &self,
        cr: &ChangeRef,
        loose: &CardLoose,
        pending_key: &str,
    ) -> Result<Change> {
        match self.host.view(cr).await? {
            Viewed::Found(d)
                if d.change.state == State::Open
                    && crate::wf_pr::same_head(&d.change.head, &loose.head)
                    && loose.cause.active_on(&d.change) == Some(true) =>
            {
                Ok(d.change)
            }
            Viewed::Found(_) => {
                let _ = self.store.meta_del(pending_key);
                bail!("{}#{} changed while retrying branch collision; wait for refresh", loose.repo, loose.number);
            }
            Viewed::NotFound => {
                let _ = self.store.meta_del(pending_key);
                bail!("{}#{} is no longer accessible; dismiss the card", loose.repo, loose.number);
            }
            Viewed::Refused(why) => {
                let _ = self.store.meta_del(pending_key);
                bail!("could not verify {}#{} on {}: {why}", loose.repo, loose.number, cr.forge.name());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize_loose_fix_locked(
        &self,
        pending_key: &str,
        drained: &DrainedFix,
        thread_id: &str,
        thread_link: Option<&str>,
        project_id: &str,
        repo: &str,
        number: u64,
        head: &str,
        pr_url: &str,
        local_branch: &str,
        title: &str,
        status_str: &str,
        action_label: &str,
    ) -> Result<String> {
        let label = if let Some(existing) = self.store.link_get(thread_id)?.filter(|l| !l.closed) {
            self.store.finish_loose_fix(pending_key, &drained.raw, &existing)?;
            existing.label
        } else {
            let status_str = drained.status.as_deref().unwrap_or(status_str);
            let thread_link = drained.link.as_deref().or(thread_link);
            if let Some(full) = self.ticket_cap_full_excluding(Own::default(), Some(pending_key))? {
                bail!("cannot track fix thread: {full}");
            }
            let short_repo = repo.rsplit('/').next().unwrap_or(repo);
            let label = self.unique_board_label(&format!("{short_repo}#{number}"))?;
            let now = self.now();
            let config = self.config();
            let params = config.link_params("overseer", "ticket")?;
            let link = Link {
                model_overrides: Default::default(),
                child: thread_id.to_string(),
                parent: BOARD.to_string(),
                label: label.clone(),
                role: "ticket".to_string(),
                parent_role: Some("overseer".to_string()),
                params,
                link: thread_link.map(String::from),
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
                epoch: 0,
                parent_binding: None,
                unread: Vec::new(),
                bad_run: None,
                failed_runs: 0,
                settled_at: None,
                restored_at: None,
                project: Some(project_id.to_string()),
                paused_at: None,
                busy_since: None,
                busy_run: None,
                identity: Identity::default(),
                brief: None,
                pr: Some(LinkPr {
                    repo: repo.to_string(),
                    number,
                    head: head.to_string(),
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
            self.store.finish_loose_fix(pending_key, &drained.raw, &link)?;
            let mut th = json!({
                "threadId": thread_id,
                "status": status_str,
                "title": title,
                "projectId": project_id,
                "branch": local_branch,
                "link": thread_link,
                "pullRequests": [{"url": pr_url, "number": number, "repository": repo, "state": "open"}],
                "linkedPullRequest": {"url": pr_url, "number": number, "repository": repo, "state": "open"},
            });
            if th["link"].is_null() {
                th.as_object_mut().map(|m| m.remove("link"));
            }
            self.note_launched(thread_id, &th);
            let feed = format!("Launched {label} on branch `{local_branch}` to {action_label} on {repo}#{number}.");
            let _ = self.store.msg_new(BOARD, BOARD, "event", &feed, &now);
            label
        };
        self.clear_failed_loose_branches(repo, number);
        let _ = self.store.loose_pr_drop_standalone(repo, number);
        self.resolve_loose_cards(repo, number, &format!("fix thread launched: {label}"))?;
        self.changed();
        Ok(label)
    }

    /// Reconcile persisted loose PR fix launches independently of card lifetime.
    /// Rereads each record after acquiring its per-PR claim and uses atomic store updates keyed by
    /// `client_request_id` so concurrent dismissal or newer clicks can never be clobbered.
    pub(crate) async fn reconcile_pending_loose_fixes(&self) -> Result<()> {
        for (key, notice) in self.store.meta_prefixed(LOOSE_ERROR_PREFIX)? {
            self.post_pending_loose_error(&key, &notice);
        }
        let keys: Vec<String> = self.store.meta_prefixed(PENDING_LOOSE_PREFIX)?.into_iter().map(|(k, _)| k).collect();
        for key in keys {
            self.reconcile_pending_loose_fix(&key).await?;
        }
        Ok(())
    }

    async fn reconcile_pending_loose_fix(&self, key: &str) -> Result<()> {
        let Some(peek_raw) = self.store.meta_get(key)? else { return Ok(()) };
        let Ok(peek) = serde_json::from_str::<PendingLooseFix>(&peek_raw) else {
            let _ = self.store.meta_del(key);
            return Ok(());
        };
        let canon = self.canonical_github_repo(&peek.repo).to_ascii_lowercase();
        let Some(_busy) = Launching::claim(self, format!("loose:{canon}#{}", peek.number)) else {
            return Ok(());
        };
        // Re-read fresh record AFTER holding the per-PR claim.
        let Some(raw) = self.store.meta_get(key)? else { return Ok(()) };
        let Ok(mut saved) = serde_json::from_str::<PendingLooseFix>(&raw) else {
            let _ = self.store.meta_del(key);
            return Ok(());
        };
        let req_id = saved.client_request_id.clone();
        if saved.background_paused {
            return Ok(());
        }
        let launch_accepted = saved.thread_id.is_some();

        if saved.thread_id.is_none() {
            let Ok(status) =
                tokio::time::timeout(BACKGROUND_BUDGET, self.harness().launch_status_with_namespace(&req_id)).await
            else {
                return Ok(());
            };
            match status {
                Ok((LaunchStatus::Found(launched), _)) => {
                    if is_terminal_launch_failure(launched.status.as_deref()) {
                        let why = launched.status.as_deref().unwrap_or("failed");
                        self.fail_pending_loose(
                            key,
                            &req_id,
                            &saved.repo,
                            saved.number,
                            &saved.head,
                            Some(&saved.branch),
                            false,
                        );
                        self.loose_fix_stopped(&saved, &format!("T3 could not start it ({why})"));
                        return Ok(());
                    }
                    let tid = launched.thread_id.clone();
                    let link = launched.link.clone();
                    let status = launched.status.clone();
                    let _ = self.mutate_pending_loose(key, &req_id, |r| {
                        r.thread_id = Some(tid);
                        r.link = link;
                        r.status = status;
                    });
                    saved.thread_id = Some(launched.thread_id);
                    saved.link = launched.link;
                    saved.status = launched.status;
                }
                Ok((LaunchStatus::Rejected(why), _)) => {
                    self.fail_pending_loose(
                        key,
                        &req_id,
                        &saved.repo,
                        saved.number,
                        &saved.head,
                        Some(&saved.branch),
                        false,
                    );
                    let why = why.as_deref().unwrap_or("rejected");
                    self.loose_fix_stopped(&saved, &format!("T3 rejected the launch ({why})"));
                    return Ok(());
                }
                Ok((LaunchStatus::NotFound, ns)) if saved.namespace.is_some() && saved.namespace == ns => {
                    let _ = self.delete_pending_loose(key, &req_id);
                    return Ok(());
                }
                Ok((LaunchStatus::NotFound, _)) | Err(HarnessError::Unsupported(_)) => {
                    let Ok(Some((tid, link))) =
                        tokio::time::timeout(BACKGROUND_BUDGET, self.verify_expected_thread(&saved)).await
                    else {
                        return Ok(());
                    };
                    let tid_c = tid.clone();
                    let link_c = link.clone();
                    let _ = self.mutate_pending_loose(key, &req_id, |r| {
                        r.thread_id = Some(tid_c);
                        r.link = link_c;
                    });
                    saved.thread_id = Some(tid);
                    saved.link = link;
                }
                Ok((LaunchStatus::InFlight, _)) | Err(_) => return Ok(()),
            }
        }
        let Some(tid) = saved.thread_id.clone() else { return Ok(()) };
        let Ok(state) = tokio::time::timeout(BACKGROUND_BUDGET, self.verify_thread_ready(&tid)).await else {
            return Ok(());
        };
        match state {
            Ok(ThreadState::Ready { status, link }) => {
                if self.reacquire_loose_slot_for_link(key, &req_id, &tid, false).await.is_err() {
                    return Ok(());
                }
                let Ok(linked) =
                    tokio::time::timeout(BACKGROUND_BUDGET, self.harness().link_pull_request(&tid, &saved.pr_url))
                        .await
                else {
                    return Ok(());
                };
                if let Err(e) = linked {
                    if matches!(e, HarnessError::Tool(_) | HarnessError::Unsupported(_)) {
                        let _ = self.release_loose_fix_slot_and_pause(&saved.repo, saved.number);
                        self.loose_fix_stopped(&saved, &format!("linking the pull request failed ({e})"));
                    }
                    return Ok(());
                }
                let drain = self.drain_pending_extra_sends(key, &req_id, &tid);
                let Ok(Ok(drained)) = tokio::time::timeout(BACKGROUND_BUDGET, drain).await else {
                    return Ok(());
                };
                let action_label = LooseCause::parse(&saved.cause).map(|c| c.action_label()).unwrap_or("fix");
                let _g = self.lock.lock().await;
                if self
                    .finalize_loose_fix_locked(
                        key,
                        &drained,
                        &tid,
                        link.as_deref().or(saved.link.as_deref()),
                        &saved.project_id,
                        &saved.repo,
                        saved.number,
                        &saved.head,
                        &saved.pr_url,
                        &saved.branch,
                        &saved.title,
                        &status,
                        action_label,
                    )
                    .is_err()
                {
                    let _ = self.store.meta_update(key, |raw| {
                        let raw = raw.filter(|raw| *raw == drained.raw)?;
                        let mut rec = serde_json::from_str::<PendingLooseFix>(raw).ok()?;
                        rec.slot_held = false;
                        serde_json::to_string(&rec).ok().map(Some)
                    });
                }
            }
            Ok(ThreadState::Failed(why)) => {
                let reason = format!("its thread stopped before it was linked ({why})");
                if launch_accepted {
                    self.stop_loose_delivery(key, &saved, None, &reason)?;
                } else {
                    self.fail_pending_loose(
                        key,
                        &req_id,
                        &saved.repo,
                        saved.number,
                        &saved.head,
                        Some(&saved.branch),
                        false,
                    );
                    self.loose_fix_stopped(&saved, &reason);
                }
            }
            Ok(ThreadState::Preparing) | Err(_) => {}
        }
        Ok(())
    }

    pub(crate) async fn answer_loose_card(
        &self,
        card: &Card,
        loose: &CardLoose,
        text: &str,
        want: &CardRef<'_>,
    ) -> Result<Value> {
        if card.kind == "error" {
            return self.answer_loose_delivery(card, loose, text);
        }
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
        let Some(_busy) = self.claim_loose_pr(claim_key).await else {
            bail!("a fix thread for {}#{} is already launching", loose.repo, loose.number);
        };

        {
            let _g = self.lock.lock().await;
            self.check_card_still_open(card, want)?;
        }

        let cr = ChangeRef::of_key(&loose.repo, loose.number);
        let pr_url = card.pr_url.clone().unwrap_or_else(|| self.host.url(&cr));
        let pending_key = self.pending_loose_key(&loose.repo, loose.number);

        let live = match self.host.view(&cr).await? {
            Viewed::Found(d) => d.change,
            Viewed::NotFound => {
                let _g = self.lock.lock().await;
                self.resolve_loose_cards(&loose.repo, loose.number, &format!("no longer on {}", cr.forge.name()))?;
                let _ = self.store.meta_del(&pending_key);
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
            let _ = self.store.meta_del(&pending_key);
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
        } else {
            bail!("could not verify {}#{} author; act on {} or dismiss", loose.repo, loose.number, cr.forge.name());
        }

        // Route to an existing open board ticket when present (including one that directly owns the PR),
        // refuse ambiguous multi-ticket matches, and refuse PRs owned by a child worker.
        let mut verified = None;
        let target_ticket = loop {
            let guard = self.lock.lock().await;
            self.check_card_still_open(card, want)?;
            match self.loose_target_ticket(
                &loose.repo,
                loose.number,
                &live.closing_issues,
                live.closing_issues_truncated,
                verified.as_ref(),
            )? {
                TargetTicket::One(ln) => break Some(*ln),
                TargetTicket::VerifyIssue(ask) => {
                    drop(guard);
                    if verified.is_some() {
                        bail!("the reported issue changed during verification. Retry this fix");
                    }
                    verified = Some(self.verify_loose_issue(ask).await?);
                }
                TargetTicket::AmbiguousFiling => {
                    bail!(
                        "multiple issue reports match {}#{}. Name the issue in wf.pr before retrying",
                        loose.repo,
                        loose.number
                    );
                }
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
                    break None;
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
            let out = self.send_wake_to(&ln, &msg, &handle).await?;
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

        // Recover any in-flight or already-launched fix thread for this PR (even if the PR head
        // moved after the thread pushed before linking succeeded) without launching a duplicate.
        let mut pending = self
            .store
            .meta_get(&pending_key)?
            .and_then(|raw| serde_json::from_str::<PendingLooseFix>(&raw).ok())
            .filter(|p| p.pr_url == pr_url);

        let mut replay_saved: Option<PendingLooseFix> = None;
        if let Some(saved) = pending.clone() {
            let saved_req_id = saved.client_request_id.clone();
            match saved.thread_id.clone() {
                Some(tid) => {
                    let mut updated = saved;
                    match self.recheck_pending(&pending_key, &mut updated).await {
                        Ok(ThreadState::Ready { .. }) => pending = Some(updated),
                        Ok(ThreadState::Preparing) => {
                            return self.accept_preparing(
                                card,
                                loose,
                                &live,
                                &pr_url,
                                &pending_key,
                                &FixThread::of(&updated),
                            );
                        }
                        Ok(ThreadState::Failed(why)) => {
                            self.stop_loose_delivery(
                                &pending_key,
                                &updated,
                                None,
                                &format!("its thread stopped before it was linked ({why})"),
                            )?;
                            pending = None;
                        }
                        Err(e) => {
                            bail!("could not verify previously launched fix thread {tid} before retrying PR link: {e}");
                        }
                    }
                }
                None => match self.harness().launch_status_with_namespace(&saved_req_id).await {
                    Ok((LaunchStatus::Found(launched), _)) => {
                        if is_terminal_launch_failure(launched.status.as_deref()) {
                            self.fail_pending_loose(
                                &pending_key,
                                &saved_req_id,
                                &loose.repo,
                                loose.number,
                                &live.head,
                                Some(&saved.branch),
                                false,
                            );
                            bail!(
                                "previous fix thread launch {} failed (status: {}); retry to launch again",
                                launched.thread_id,
                                launched.status.as_deref().unwrap_or("failed")
                            );
                        }
                        let mut updated = saved;
                        let tid_c = launched.thread_id.clone();
                        let lk_c = launched.link.clone();
                        let st_c = launched.status.clone();
                        let _ = self.mutate_pending_loose(&pending_key, &saved_req_id, |r| {
                            r.thread_id = Some(tid_c);
                            r.link = lk_c;
                            r.status = st_c;
                        });
                        updated.thread_id = Some(launched.thread_id.clone());
                        updated.link = launched.link;
                        updated.status = launched.status;
                        match self.recheck_pending(&pending_key, &mut updated).await {
                            Ok(ThreadState::Ready { .. }) => pending = Some(updated),
                            Ok(ThreadState::Preparing) => {
                                return self.accept_preparing(
                                    card,
                                    loose,
                                    &live,
                                    &pr_url,
                                    &pending_key,
                                    &FixThread::of(&updated),
                                );
                            }
                            Ok(ThreadState::Failed(why)) => {
                                self.fail_pending_loose(
                                    &pending_key,
                                    &saved_req_id,
                                    &loose.repo,
                                    loose.number,
                                    &live.head,
                                    Some(&updated.branch),
                                    false,
                                );
                                bail!(
                                    "previous fix thread launch {} failed ({why}); retry to launch again",
                                    launched.thread_id
                                );
                            }
                            Err(e) => {
                                bail!("could not verify recovered fix thread {}: {e}", launched.thread_id);
                            }
                        }
                    }
                    Ok((LaunchStatus::InFlight, _)) => {
                        bail!(
                            "fix thread launch for {}#{} is still in progress; retry shortly",
                            loose.repo,
                            loose.number
                        );
                    }
                    Ok((LaunchStatus::Rejected(why), _)) => {
                        self.fail_pending_loose(
                            &pending_key,
                            &saved_req_id,
                            &loose.repo,
                            loose.number,
                            &live.head,
                            Some(&saved.branch),
                            false,
                        );
                        bail!(
                            "previous fix thread launch was rejected ({}); retry to launch again",
                            why.as_deref().unwrap_or("rejected")
                        );
                    }
                    Ok((LaunchStatus::NotFound, current_ns))
                        if saved.namespace.is_some() && saved.namespace == current_ns =>
                    {
                        let _ = self.delete_pending_loose(&pending_key, &saved_req_id);
                        pending = None;
                    }
                    found @ (Ok((LaunchStatus::NotFound, _)) | Err(HarnessError::Unsupported(_))) => {
                        if let Some((tid, link)) = self.verify_expected_thread(&saved).await {
                            let mut updated = saved;
                            let tid_c = tid.clone();
                            let lk_c = link.clone();
                            let _ = self.mutate_pending_loose(&pending_key, &saved_req_id, |r| {
                                r.thread_id = Some(tid_c);
                                r.link = lk_c;
                            });
                            updated.thread_id = Some(tid.clone());
                            updated.link = link;
                            match self.recheck_pending(&pending_key, &mut updated).await {
                                Ok(ThreadState::Ready { .. }) => pending = Some(updated),
                                Ok(ThreadState::Preparing) => {
                                    return self.accept_preparing(
                                        card,
                                        loose,
                                        &live,
                                        &pr_url,
                                        &pending_key,
                                        &FixThread::of(&updated),
                                    );
                                }
                                Ok(ThreadState::Failed(why)) => {
                                    self.fail_pending_loose(
                                        &pending_key,
                                        &saved_req_id,
                                        &loose.repo,
                                        loose.number,
                                        &live.head,
                                        Some(&updated.branch),
                                        false,
                                    );
                                    bail!("previous fix thread {tid} failed ({why}); retry to launch again");
                                }
                                Err(e) => bail!("could not verify fix thread {tid}: {e}"),
                            }
                        } else if found.is_ok() {
                            bail!(
                                "T3 session changed before previous launch for {}#{} could be confirmed; check T3 threads or dismiss",
                                loose.repo,
                                loose.number
                            );
                        } else {
                            // Only replay the exact saved payload when we positively know we are in the same session
                            // and have the full original launch parameters persisted.
                            let current_ns = self.harness().launch_namespace();
                            if saved.namespace.is_none()
                                || saved.namespace != current_ns
                                || saved.prompt.is_empty()
                                || saved.base_ref.is_empty()
                                || saved.model.is_none()
                            {
                                bail!(
                                    "T3 session cannot confirm previous launch for {}#{}; check T3 threads or dismiss",
                                    loose.repo,
                                    loose.number
                                );
                            }
                            replay_saved = Some(saved);
                            pending = None;
                        }
                    }
                    Err(e) => {
                        bail!("could not check previous fix thread launch status: {e}");
                    }
                },
            }
        }

        let (
            req_id,
            thread_id,
            thread_link,
            project_id,
            local_branch,
            title,
            live_status,
            recovered_cause,
            recovered_head,
        ) = match pending {
            Some(saved) => (
                saved.client_request_id,
                saved.thread_id.expect("verified thread_id"),
                saved.link,
                saved.project_id,
                saved.branch,
                saved.title,
                saved.status.unwrap_or_else(|| "running".into()),
                Some(saved.cause),
                Some(saved.head),
            ),
            None => {
                let head_branch = live
                    .head_branch
                    .clone()
                    .or_else(|| loose.branch.clone())
                    .filter(|b| !b.trim().is_empty())
                    .ok_or_else(|| anyhow!("{}#{} has no head branch to check out", loose.repo, loose.number))?;
                let issue = repo_issue(&cr, &pr_url);
                let project = match self.find_unique_project(&issue).await? {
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
                if let Err(reason) = self.verify_project_push_target(&project, &cr, &pr_url, None).await {
                    bail!("{reason}");
                }
                if let Err(reason) =
                    self.verify_origin_base_ref_unshadowed(&project, &head_branch, cr.forge.name(), None).await
                {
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
                for b in self.failed_loose_branches(&loose.repo, loose.number, &live.head) {
                    occupied.insert(b);
                }
                if let Some(prev) = &replay_saved
                    && prev.project_id != project_id
                {
                    bail!(
                        "matched T3 project changed before previous launch for {}#{} could be confirmed; check T3 threads or dismiss",
                        loose.repo,
                        loose.number
                    );
                }
                let mut resolved = if replay_saved.is_none() {
                    Some(
                        self.resolve_ticket_model(
                            workspace_root,
                            Some(&project_id),
                            None,
                            None,
                            None,
                            &LaunchModel::Inherit,
                        )
                        .await?,
                    )
                } else {
                    None
                };
                let failing_summary = live.checks.as_ref().and_then(|c| {
                    (!c.failing.is_empty()).then(|| c.failing.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
                });
                let mut req_id = replay_saved
                    .as_ref()
                    .map(|p| p.client_request_id.clone())
                    .unwrap_or_else(|| format!("inspan-loose-{}", random_id()));
                let mut local_branch = replay_saved
                    .as_ref()
                    .map(|p| p.branch.clone())
                    .unwrap_or_else(|| pick_local_branch(&head_branch, loose.number, loose.cause, &occupied));
                let fresh_runtime_mode = self.config().board.runtime_mode.clone();
                let fresh_base_ref = format!("origin/{head_branch}");
                let fresh_title = format!("PR #{}: {}", loose.number, want_action);

                let mut attempt = 0u8;
                let mut cur_live = live.clone();
                let (
                    final_req,
                    launched_tid,
                    final_link,
                    final_project_id,
                    final_title,
                    final_status,
                    final_orig_cause,
                    final_orig_head,
                ) = loop {
                    let replay = replay_saved.as_ref().filter(|_| attempt == 0);
                    let (
                        use_project_id,
                        use_title,
                        use_model_json,
                        use_model,
                        use_runtime_mode,
                        use_base_ref,
                        use_cause,
                        prompt,
                    ) = if let Some(prev) = replay {
                        let prev_model_json =
                            prev.model.clone().ok_or_else(|| anyhow!("saved launch model missing for replay"))?;
                        let prev_model = ModelSelection::from_json(&prev_model_json)?;
                        (
                            prev.project_id.clone(),
                            prev.title.clone(),
                            prev_model_json,
                            prev_model,
                            prev.runtime_mode.clone(),
                            prev.base_ref.clone(),
                            prev.cause.clone(),
                            prev.prompt.clone(),
                        )
                    } else {
                        if resolved.is_none() {
                            resolved = Some(
                                self.resolve_ticket_model(
                                    workspace_root,
                                    Some(&project_id),
                                    None,
                                    None,
                                    None,
                                    &LaunchModel::Inherit,
                                )
                                .await?,
                            );
                        }
                        let fresh_model_json = resolved.as_ref().unwrap().selection.clone();
                        let fresh_model = ModelSelection::from_json(&fresh_model_json)?;
                        (
                            project_id.clone(),
                            fresh_title.clone(),
                            fresh_model_json,
                            fresh_model,
                            fresh_runtime_mode.clone(),
                            fresh_base_ref.clone(),
                            loose.cause.as_str().to_string(),
                            build_fix_prompt(
                                loose,
                                &cur_live,
                                &pr_url,
                                &head_branch,
                                &local_branch,
                                failing_summary.as_deref(),
                            ),
                        )
                    };
                    {
                        let _g = self.lock.lock().await;
                        self.check_card_still_open(card, want)?;
                        match self.loose_target_ticket(
                            &loose.repo,
                            loose.number,
                            &cur_live.closing_issues,
                            cur_live.closing_issues_truncated,
                            verified.as_ref(),
                        )? {
                            TargetTicket::VerifyIssue(_) => bail!("the issue needs verification. Retry this fix"),
                            TargetTicket::One(ln) => {
                                bail!(
                                    "an open ticket ({}) now covers {}#{}; retry to route to it",
                                    ln.label,
                                    loose.repo,
                                    loose.number
                                );
                            }
                            TargetTicket::AmbiguousFiling => {
                                bail!(
                                    "multiple issue reports match {}#{}. Name the issue in wf.pr before retrying",
                                    loose.repo,
                                    loose.number
                                );
                            }
                            TargetTicket::Ambiguous => {
                                bail!(
                                    "multiple open tickets match {}#{}; act on {} or dismiss",
                                    loose.repo,
                                    loose.number,
                                    cr.forge.name()
                                );
                            }
                            TargetTicket::None => {}
                        }
                        if self.loose_pr_claimed(&loose.repo, loose.number)? {
                            bail!(
                                "a ticket or worker tracks {}#{} now, so card {} is stale; dismiss it instead",
                                loose.repo,
                                loose.number,
                                card.id
                            );
                        }
                        let watch = self.run_watch()?;
                        let pre_record = if replay.is_none() {
                            Some(PendingLooseFix {
                                client_request_id: req_id.clone(),
                                namespace: self.harness().launch_namespace(),
                                expected_thread_id: self.harness().expected_launch_id(&req_id),
                                thread_id: None,
                                link: None,
                                project_id: use_project_id.clone(),
                                repo: loose.repo.clone(),
                                number: loose.number,
                                pr_url: pr_url.clone(),
                                branch: local_branch.clone(),
                                base_ref: use_base_ref.clone(),
                                model: Some(use_model_json),
                                runtime_mode: use_runtime_mode.clone(),
                                head: cur_live.head.clone(),
                                cause: use_cause.clone(),
                                title: use_title.clone(),
                                prompt: prompt.clone(),
                                status: None,
                                slot_held: true,
                                background_paused: false,
                                pending_extra_sends: self.carried_sends(
                                    loose,
                                    &cur_live,
                                    &pr_url,
                                    &head_branch,
                                    &local_branch,
                                    &use_cause,
                                    failing_summary.as_deref(),
                                ),
                            })
                        } else {
                            None
                        };
                        self.store.reserve_loose_meta(
                            &pending_key,
                            PENDING_LOOSE_PREFIX,
                            |links, pending, loose_rows, cur| {
                                if let Some(full) = self.ticket_cap_full_snapshot(
                                    Own::default(),
                                    &watch,
                                    links,
                                    pending,
                                    loose_rows,
                                    Some(&pending_key),
                                )? {
                                    bail!("cannot launch fix thread: {full}");
                                }
                                if let Some(rec) = &pre_record {
                                    if cur.is_some() {
                                        bail!(
                                            "a fix thread launch for {}#{} is already in progress; retry shortly",
                                            loose.repo,
                                            loose.number
                                        );
                                    }
                                    return Ok(Some(serde_json::to_string(rec)?));
                                }
                                let Some(raw) = cur else {
                                    bail!("fix thread reservation disappeared concurrently; retry");
                                };
                                let Ok(mut rec) = serde_json::from_str::<PendingLooseFix>(raw) else {
                                    bail!("fix thread reservation is unreadable; retry");
                                };
                                if rec.client_request_id != req_id {
                                    bail!("another fix thread launch owns this PR now; retry");
                                }
                                rec.slot_held = true;
                                rec.background_paused = false;
                                Ok(Some(serde_json::to_string(&rec)?))
                            },
                        )?;
                    }

                    let launch = Launch {
                        place: Place::Project(use_project_id.clone()),
                        title: use_title.clone(),
                        model: use_model,
                        message: Some(prompt.clone()),
                        runtime_mode: use_runtime_mode,
                        interaction_mode: None,
                        workspace_strategy: Some(WorkspaceStrategy::Worktree {
                            branch: Some(local_branch.clone()),
                            base_ref: Some(use_base_ref),
                            start_from_origin: Some(true),
                        }),
                        client_request_id: Some(req_id.clone()),
                    };

                    let require_ns = replay.and_then(|p| p.namespace.as_deref());
                    let launched = match self.dispatch_loose_checked(&pending_key, &req_id, require_ns, &launch).await {
                        Ok(l) => l,
                        Err(e) if attempt == 0 && is_branch_collision_error(&e) => {
                            self.fail_pending_loose(
                                &pending_key,
                                &req_id,
                                &loose.repo,
                                loose.number,
                                &cur_live.head,
                                Some(&local_branch),
                                false,
                            );
                            attempt += 1;
                            occupied.insert(local_branch.clone());
                            local_branch = pick_local_branch(&head_branch, loose.number, loose.cause, &occupied);
                            req_id = format!("inspan-loose-{}", random_id());
                            cur_live = self.refresh_for_collision_retry(&cr, loose, &pending_key).await?;
                            continue;
                        }
                        Err(e) => {
                            if is_branch_collision_error(&e) {
                                self.remember_failed_loose_branch(
                                    &loose.repo,
                                    loose.number,
                                    &cur_live.head,
                                    &local_branch,
                                );
                            }
                            if matches!(e, HarnessError::Tool(_) | HarnessError::Unsupported(_)) {
                                self.fail_pending_loose(
                                    &pending_key,
                                    &req_id,
                                    &loose.repo,
                                    loose.number,
                                    &cur_live.head,
                                    None,
                                    false,
                                );
                            }
                            return Err(e.into());
                        }
                    };

                    if is_terminal_launch_failure(launched.status.as_deref()) {
                        self.fail_pending_loose(
                            &pending_key,
                            &req_id,
                            &loose.repo,
                            loose.number,
                            &cur_live.head,
                            Some(&local_branch),
                            false,
                        );
                        if attempt == 0 {
                            attempt += 1;
                            occupied.insert(local_branch.clone());
                            local_branch = pick_local_branch(&head_branch, loose.number, loose.cause, &occupied);
                            req_id = format!("inspan-loose-{}", random_id());
                            cur_live = self.refresh_for_collision_retry(&cr, loose, &pending_key).await?;
                            continue;
                        }
                        bail!(
                            "T3 failed to prepare fix thread {} (status: {}); retry to launch again",
                            launched.thread_id,
                            launched.status.as_deref().unwrap_or("failed")
                        );
                    }

                    if replay.is_none()
                        && let Some(ref res) = resolved
                    {
                        res.keep_pick();
                    }
                    let mut final_link = launched.link.clone();
                    let tid_c = launched.thread_id.clone();
                    let lk_c = final_link.clone();
                    let st_c = launched.status.clone();
                    let _ = self.mutate_pending_loose(&pending_key, &req_id, |r| {
                        r.thread_id = Some(tid_c);
                        r.link = lk_c;
                        r.status = st_c;
                    });

                    match self.await_thread_ready(&launched.thread_id).await {
                        Ok(ThreadState::Ready { status, link }) => {
                            if final_link.is_none() {
                                final_link = link;
                            }
                            let st_c = status.clone();
                            let lk_c = final_link.clone();
                            let _ = self.mutate_pending_loose(&pending_key, &req_id, |r| {
                                r.status = Some(st_c);
                                if r.link.is_none() {
                                    r.link = lk_c;
                                }
                            });
                            let orig = replay.map(|p| p.cause.clone());
                            let orig_head = replay.map(|p| p.head.clone());
                            break (
                                req_id,
                                launched.thread_id,
                                final_link,
                                use_project_id,
                                use_title,
                                status,
                                orig,
                                orig_head,
                            );
                        }
                        Ok(ThreadState::Preparing) => {
                            let fix = FixThread {
                                req_id: &req_id,
                                thread_id: &launched.thread_id,
                                link: final_link.as_deref(),
                                branch: &local_branch,
                                cause: &use_cause,
                                head: replay.map_or(cur_live.head.as_str(), |p| p.head.as_str()),
                            };
                            return self.accept_preparing(card, loose, &live, &pr_url, &pending_key, &fix);
                        }
                        Ok(ThreadState::Failed(why)) => {
                            self.fail_pending_loose(
                                &pending_key,
                                &req_id,
                                &loose.repo,
                                loose.number,
                                &cur_live.head,
                                Some(&local_branch),
                                false,
                            );
                            if attempt == 0 {
                                attempt += 1;
                                occupied.insert(local_branch.clone());
                                local_branch = pick_local_branch(&head_branch, loose.number, loose.cause, &occupied);
                                req_id = format!("inspan-loose-{}", random_id());
                                cur_live = self.refresh_for_collision_retry(&cr, loose, &pending_key).await?;
                                continue;
                            }
                            bail!("T3 failed to prepare worktree for fix thread {} ({why})", launched.thread_id);
                        }
                        Err(e) => {
                            self.follow_up_loose_fix(&pending_key, &req_id);
                            bail!(
                                "launched a fix thread for {}#{}, but could not read it back from T3 ({e}); retry to link it without launching a duplicate",
                                loose.repo,
                                loose.number
                            );
                        }
                    }
                };

                (
                    final_req,
                    launched_tid,
                    final_link,
                    final_project_id,
                    local_branch,
                    final_title,
                    final_status,
                    final_orig_cause,
                    final_orig_head,
                )
            }
        };

        // Ensure capacity is available (and re-reserve slot_held = true atomically in SQLite)
        // before linking a recovered thread so recovery can never exceed maxTicketsTotal.
        self.reacquire_loose_slot_for_link(&pending_key, &req_id, &thread_id, true).await?;

        // Link the PR to the launched thread; on permanent refusal release the ticket slot and pause
        // background retries while preserving thread_id so unrelated launches are never wedged.
        if let Err(e) = self.harness().link_pull_request(&thread_id, &pr_url).await {
            if matches!(e, HarnessError::Tool(_) | HarnessError::Unsupported(_)) {
                let _ = self.release_loose_fix_slot_and_pause(&loose.repo, loose.number);
            }
            bail!(
                "launched fix thread {thread_id}, but linking {pr_url} failed ({e}); retry to link it without launching a duplicate"
            );
        }

        // If recovery/replay resumed a thread launched for a different cause OR an older head on
        // this PR, enqueue the updated instruction without overwriting other pending entries.
        // Always drain EVERY pending extra send (even on an original-cause click) before finalizing.
        self.queue_extra_cause(
            &pending_key,
            &req_id,
            loose,
            &live,
            &pr_url,
            &local_branch,
            recovered_cause.as_deref(),
            recovered_head.as_deref(),
        )?;
        let drained = self.drain_pending_extra_sends(&pending_key, &req_id, &thread_id).await
            .map_err(|e| {
                anyhow!(
                    "linked {pr_url} to fix thread {thread_id}, but could not deliver {want_action:?} instructions ({e}); retry"
                )
            })?;

        // Only once launched, ready, AND linked: track the thread + PR on the board and resolve the loose card(s).
        let label = {
            let _g = self.lock.lock().await;
            self.finalize_loose_fix_locked(
                &pending_key,
                &drained,
                &thread_id,
                thread_link.as_deref(),
                &project_id,
                &loose.repo,
                loose.number,
                &live.head,
                &pr_url,
                &local_branch,
                &title,
                &live_status,
                want_action,
            )?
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
