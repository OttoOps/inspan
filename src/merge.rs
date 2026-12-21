use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::codehost::{Change, ChangeRef, Forge, Landed, Landing, State, Viewed};
use crate::merge_answer::Answered;
use crate::store::{MergeWait, WaitStatus};
use crate::wf::Wf;
use crate::wf_pr::change_of;

const METHODS: &[&str] = &["MERGE", "SQUASH", "REBASE"];
const REFUSED: &[&str] = &["BEHIND", "DIRTY"];
const UNKNOWN_READS: usize = 3;
const UNKNOWN_WAIT: Duration = Duration::from_secs(1);
const CAS_TRIES: usize = 3;

#[derive(Debug, PartialEq)]
pub enum Ready {
    Yes,
    Not(String),
    Failing(String),
}

pub fn ready(c: &Change) -> Ready {
    let state = c.merge_state.as_str();
    match state {
        "CLEAN" | "HAS_HOOKS" => {
            return match &c.checks {
                Some(t) if !t.failing.is_empty() => Ready::Failing(t.failing.join(", ")),
                Some(t) if !t.pending.is_empty() => {
                    Ready::Not(format!("merge state {state}, checks still running: {}", t.pending.join(", ")))
                }
                _ => Ready::Yes,
            };
        }
        "UNSTABLE" => {}
        s => return Ready::Not(format!("merge state {s}")),
    }
    let unread = || Ready::Not("merge state UNSTABLE, and its checks could not be read".into());
    let Some(t) = &c.checks else { return unread() };
    if !t.failing.is_empty() {
        Ready::Failing(t.failing.join(", "))
    } else if !t.complete {
        unread()
    } else if !t.pending.is_empty() {
        Ready::Not(format!("merge state UNSTABLE, checks still running: {}", t.pending.join(", ")))
    } else {
        Ready::Yes
    }
}

#[derive(Debug, PartialEq)]
pub enum CheckState {
    Passed(Vec<String>),
    Pending(String),
    Failing(String),
    Unread,
}

pub fn check_state(c: &Change) -> CheckState {
    let Some(t) = &c.checks else { return CheckState::Unread };
    if !t.failing.is_empty() {
        CheckState::Failing(t.failing.join(", "))
    } else if !t.complete {
        CheckState::Unread
    } else if !t.pending.is_empty() {
        CheckState::Pending(t.pending.join(", "))
    } else {
        CheckState::Passed(t.settled.clone())
    }
}

pub fn checks(c: &Change) -> Option<&'static str> {
    let t = c.checks.as_ref()?;
    if !t.failing.is_empty() {
        Some("failing")
    } else if !t.complete {
        None
    } else if !t.pending.is_empty() {
        Some("pending")
    } else {
        Some("passing")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MergeArgs {
    pub(crate) repo: String,
    #[serde(default)]
    pub(crate) pr: u64,
    pub(crate) head: String,
    pub(crate) method: Option<String>,
}

fn can_wait(pr: &Change) -> bool {
    !REFUSED.contains(&pr.merge_state.as_str()) && check_state(pr) != CheckState::Unread
}

pub(crate) fn initial_refusal(pr: &Change, ready: &Ready, kind: &str) -> Option<String> {
    if pr.draft {
        return Some(format!("the {kind} is a draft"));
    }
    if pr.queue && pr.queued {
        return None;
    }
    match ready {
        Ready::Failing(f) => Some(format!("a check failed at head {}: {f}", pr.head.get(..7).unwrap_or(&pr.head))),
        Ready::Not(why) if !pr.queue && !can_wait(pr) => Some(format!("not mergeable yet ({why})")),
        _ => None,
    }
}

struct Outcome {
    repo: String,
    pr: u64,
    head: String,
}

impl Outcome {
    fn with(&self, status: &str, extra: Value) -> Value {
        let mut v = json!({"status": status, "repo": self.repo, "pr": self.pr, "head": self.head});
        if let (Some(v), Value::Object(extra)) = (v.as_object_mut(), extra) {
            v.extend(extra);
        }
        v
    }

    fn refused(&self, reason: impl Into<String>) -> Value {
        self.with("refused", json!({"reason": reason.into()}))
    }
}

struct Seen {
    wait: Option<MergeWait>,
    ended: Option<(String, u64)>,
}

struct Attempt<'a> {
    r: &'a ChangeRef,
    out: &'a Outcome,
    caller: Option<&'a str>,
    method: &'a Option<String>,
    kind: &'a str,
    answer: Option<&'a Answered>,
}

impl Wf {
    pub(crate) async fn merge(&self, caller: Option<&str>, a: MergeArgs, answer: Option<&Answered>) -> Result<Value> {
        let r = change_of("wf.merge", &a.repo, a.pr, &self.config().forges)?;
        let head = a.head.trim().to_ascii_lowercase();
        if head.len() != 40 || !head.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("wf.merge: head must be the full 40-character head commit SHA, got {:?}", a.head);
        }
        let method = match a.method.map(|m| m.trim().to_ascii_uppercase()) {
            Some(m) if !METHODS.contains(&m.as_str()) => bail!("wf.merge: method must be merge, squash or rebase"),
            m => m,
        };
        let out = Outcome { repo: r.key(), pr: r.number, head };
        let kind = match r.forge {
            Forge::Github => "pull request",
            Forge::Gitlab { .. } => "merge request",
        };
        let at = Attempt { r: &r, out: &out, caller, method: &method, kind, answer };
        for _ in 0..CAS_TRIES {
            let prior = self.seen(&out)?;
            if let Some(v) = self.merge_once(&at, &prior).await? {
                return Ok(v);
            }
        }
        Ok(out.refused(format!(
            "the merge approval for {}#{} kept changing while inspan read the {kind}; send wf.merge again",
            out.repo, out.pr
        )))
    }

    pub(crate) async fn view_settled(&self, r: &ChangeRef, answer: Option<&Answered>) -> Result<Viewed> {
        let mut viewed = Viewed::NotFound;
        for attempt in 0..UNKNOWN_READS {
            if attempt > 0 {
                tokio::time::sleep(UNKNOWN_WAIT).await;
            }
            viewed = self.host.view(r).await?;
            let Viewed::Found(d) = &viewed else { break };
            if d.change.state != State::Open
                || d.change.merge_state != "UNKNOWN"
                || answer.is_some_and(|a| !a.matches_head(&d.change))
            {
                break;
            }
        }
        Ok(viewed)
    }

    fn seen(&self, out: &Outcome) -> Result<Seen> {
        let wait = self.store.merge_wait_get(&out.repo, out.pr)?;
        let seen = self.store.pr_seen_get(&out.repo, out.pr)?;
        let ended = seen.filter(|s| s.state != State::Open.as_str()).map(|s| (s.state, s.rev));
        Ok(Seen { wait, ended })
    }

    fn merged_at(&self, at: &Attempt<'_>, commit: &str) -> Result<()> {
        if let Some(c) = at.caller {
            self.store.pr_event_mark(&at.out.repo, at.out.pr, &format!("merged:{commit}"), c, &self.now())?;
        }
        Ok(())
    }

    fn record(
        &self,
        at: &Attempt<'_>,
        prior: &Seen,
        id: &str,
        state: &str,
        status: WaitStatus,
    ) -> Result<Option<String>> {
        let out = at.out;
        let now = self.seen(out)?;
        if now.wait != prior.wait || (now.ended.is_some() && now.ended != prior.ended) {
            return Ok(None);
        }
        let approval = self.new_id();
        let label = match at.caller {
            Some(c) => self.store.link_get(c)?.map(|l| l.label),
            None => None,
        };
        let wait = MergeWait {
            repo: out.repo.clone(),
            pr: out.pr,
            head: out.head.clone(),
            pull_request_id: id.into(),
            method: at.method.clone(),
            thread: at.caller.map(String::from),
            label,
            merge_state: state.into(),
            at: self.now(),
            status,
            approval: approval.clone(),
            failures: 0,
            last_error: None,
            advancing: None,
        };
        if let Some(rec) = at.answer {
            if !self.store.bind_merge_wait(rec, &wait)? {
                return Ok(None);
            }
        } else if !self.store.put_standalone_wait(&wait)? {
            return Ok(None);
        }
        Ok(Some(approval))
    }

    async fn landed(&self, at: &Attempt<'_>, landed: Landed) -> Result<Landed> {
        let Landed::Refused(e) = landed else { return Ok(landed) };
        let viewed = match self.host.view(at.r).await {
            Ok(v) => v,
            Err(err) => return Ok(Landed::Refused(format!("{e} (rereading the {} failed: {err:#})", at.kind))),
        };
        let Viewed::Found(d) = viewed else { return Ok(Landed::Refused(e)) };
        let pr = d.change;
        if at.answer.is_some_and(|rec| !rec.matches(&pr)) {
            return Ok(Landed::Refused(e));
        }
        let landed = match pr.state {
            State::Merged if pr.head == at.out.head => Landed::Merged { commit: Some(pr.commit().to_string()) },
            State::Open if pr.queued && pr.head == at.out.head => Landed::Queued { position: pr.position },
            _ => return Ok(Landed::Refused(e)),
        };
        self.reach.hit(crate::reach::ReachPoint::LandedAfterError);
        Ok(landed)
    }

    async fn merge_once(&self, at: &Attempt<'_>, prior: &Seen) -> Result<Option<Value>> {
        let (out, kind) = (at.out, at.kind);
        let app_before = self.config().github_app.clone();
        let refused_before = self.store.meta_get(&crate::wf_pr::refused_author_key(&out.repo, out.pr))?;
        let detail = match self.view_settled(at.r, at.answer).await? {
            Viewed::Refused(e) => return Ok(Some(out.refused(e))),
            Viewed::NotFound => return Ok(Some(out.refused(format!("{}#{} is not a {kind}", out.repo, out.pr)))),
            Viewed::Found(d) => d,
        };
        let checked_author = detail.change.state == State::Open
            && at.r.forge == Forge::Github
            && app_before.is_some()
            && (at.answer.is_some() || self.is_tracked_worker_pr(&out.repo, out.pr)?);
        if checked_author && let Err(why) = self.verify_pr_author_for(at.r, detail.author.as_ref()).await {
            return Ok(Some(out.refused(why)));
        }
        let pr = detail.change;
        let advisory = match pr.head == out.head {
            true => pr.checks.as_ref().map(|c| c.advisory.clone()).unwrap_or_default(),
            false => Vec::new(),
        };
        let mut v = self.merge_read(at, prior, pr, app_before, refused_before, checked_author).await?;
        if let Some(v) = v.as_mut().filter(|_| !advisory.is_empty()) {
            v["advisory"] = json!(advisory);
        }
        Ok(v)
    }

    async fn merge_read(
        &self,
        at: &Attempt<'_>,
        prior: &Seen,
        pr: Change,
        app_before: Option<crate::config::GithubAppConfig>,
        refused_before: Option<String>,
        checked_author: bool,
    ) -> Result<Option<Value>> {
        let (r, out, kind) = (at.r, at.out, at.kind);
        let forge = r.forge.name();
        let head = out.head.as_str();
        if at.answer.is_some_and(|rec| !rec.matches(&pr)) {
            return Ok(Some(
                out.refused(format!("cannot verify the approved {kind} identity; ask for fresh approval")),
            ));
        }
        let _lease = if at.answer.is_none() {
            let Some(lease) = self.try_claim_merge(&out.repo, out.pr, true)? else {
                return Ok(Some(out.refused("a merge is already running for this change")));
            };
            if self.answered_get(&out.repo, out.pr)?.is_some() {
                return Ok(Some(out.refused("the board already holds a merge answer for this change")));
            }
            Some(lease)
        } else {
            None
        };
        let now = pr.head.clone();
        match pr.state {
            State::Merged => {
                let _g = self.lock.lock().await;
                if let Some(wait) = &prior.wait {
                    let same = |w: &crate::store::MergeWait| pr.id.as_deref() == Some(w.pull_request_id.as_str());
                    let current = self.store.merge_wait_get(&wait.repo, wait.pr)?.filter(|w| same(w));
                    self.retire_merge_wait(wait)?;
                    if same(wait) {
                        let thread = current.as_ref().unwrap_or(wait).thread.as_deref();
                        let ticket = thread.and_then(|x| self.board_ticket_of(x));
                        let named: Vec<&str> = ticket.iter().map(String::as_str).collect();
                        self.record_merge(&out.repo, out.pr, pr.ended.as_deref(), &named, pr.title.as_deref());
                    }
                }
                if now != head {
                    return Ok(Some(out.refused(format!("already merged, at head {now}"))));
                }
                self.merged_at(at, pr.commit())?;
                return Ok(Some(out.with("merged", json!({"commit": pr.commit}))));
            }
            State::Open => {}
            State::Closed => return Ok(Some(out.refused(format!("the {kind} is closed")))),
        }
        if now != head {
            return Ok(Some(out.refused(format!("head moved: the {kind} is at {now}"))));
        }
        let id = pr.id.as_deref().ok_or_else(|| anyhow!("{forge} returned no id for {}#{}", out.repo, out.pr))?;
        let state = pr.merge_state.as_str();
        let ready = ready(&pr);
        if let Some(reason) = initial_refusal(&pr, &ready, kind) {
            return Ok(Some(out.refused(reason)));
        }
        let check_live = |check_app: bool| -> Result<Result<(), Option<&'static str>>> {
            if let Some(rec) = at.answer
                && !self
                    .answered_get(&out.repo, out.pr)?
                    .is_some_and(|cur| cur.card == rec.card && cur.head == rec.head)
            {
                return Ok(Err(Some("the merge approval was withdrawn before merge")));
            }
            if r.forge == Forge::Github {
                if self.store.meta_get(&crate::wf_pr::refused_author_key(&out.repo, out.pr))? != refused_before {
                    return Ok(Err(Some("the pull request author was refused before merge")));
                }
                if check_app {
                    let app_now = self.config().github_app.clone();
                    let tracked_now = at.answer.is_some() || self.is_tracked_worker_pr(&out.repo, out.pr)?;
                    let app_changed = app_now != app_before && (checked_author || tracked_now);
                    let newly_tracked = !checked_author && app_now.is_some() && tracked_now;
                    if app_changed || newly_tracked {
                        return Ok(Err(None));
                    }
                }
            }
            Ok(Ok(()))
        };
        {
            let _g = self.lock.lock().await;
            match check_live(true)? {
                Ok(()) => {}
                Err(Some(why)) => return Ok(Some(out.refused(why))),
                Err(None) => return Ok(None),
            }
        }
        let hold = async |status: WaitStatus, after_submit: bool, done: &(dyn Fn(String) -> Value + Sync)| {
            let _g = self.lock.lock().await;
            // Once a queue/merge request has been submitted (`WaitStatus::Sent`), keep observing it even
            // if `githubApp` config reloaded mid-flight; only an explicit withdrawal/refusal stops tracking.
            let check_app = !(after_submit && status == WaitStatus::Sent);
            match check_live(check_app)? {
                Ok(()) => {}
                Err(Some(why)) => return Ok::<_, anyhow::Error>(Some(out.refused(why))),
                Err(None) if after_submit => {
                    return Ok(Some(out.refused(
                        "the GitHub App configuration changed while submitting the merge; check authorship and retry",
                    )));
                }
                Err(None) => return Ok(None),
            }
            Ok::<_, anyhow::Error>(self.record(at, prior, id, state, status)?.map(done))
        };
        let sent = async |position: &Option<u64>| {
            let _g = self.lock.lock().await;
            match check_live(false)? {
                Ok(()) => {}
                Err(Some(why)) => return Ok::<_, anyhow::Error>(Some(out.refused(why))),
                Err(None) => {}
            }
            let approval = match self.record(at, prior, id, state, WaitStatus::Sent)? {
                Some(a) => Some(a),
                None => self
                    .store
                    .merge_wait_get(&out.repo, out.pr)?
                    .filter(|w| w.head == out.head && w.status == WaitStatus::Sent)
                    .map(|w| w.approval),
            };
            Ok::<_, anyhow::Error>(Some(out.with("queued", json!({"position": position, "approval": approval}))))
        };

        if pr.queue && pr.queued {
            return hold(WaitStatus::Sent, false, &|a| {
                out.with("queued", json!({"position": pr.position, "approval": a}))
            })
            .await;
        }
        if ready != Ready::Yes {
            return hold(WaitStatus::Waiting, false, &|a| {
                out.with("waiting", json!({"mergeState": state, "approval": a}))
            })
            .await;
        }
        let may_schedule = pr.queue || matches!(r.forge, Forge::Gitlab { .. });
        if may_schedule && let Some(rec) = at.answer {
            let _g = self.lock.lock().await;
            match check_live(true)? {
                Ok(()) => {}
                Err(Some(why)) => return Ok(Some(out.refused(why))),
                Err(None) => return Ok(None),
            }
            self.answered_put(&Answered { enqueuing: true, ..rec.clone() })?;
        }
        let method = at.method.clone().or_else(|| pr.method.clone()).unwrap_or_else(|| "MERGE".into());
        let how = if pr.queue { Landing::Queue { method: &method } } else { Landing::Merge { method: &method } };
        let landed = match self.host.merge(r, id, head, how).await {
            Ok(landed) => landed,
            Err(e) if may_schedule && at.answer.is_some() => Landed::Unconfirmed(format!("{e:#}")),
            Err(e) => return Err(e),
        };
        let ours = !pr.queue && matches!(landed, Landed::Merged { .. });
        match self.landed(at, landed).await? {
            Landed::Changed(e) | Landed::Refused(e) => Ok(Some(out.refused(e))),
            Landed::Unconfirmed(e) => {
                hold(WaitStatus::Sent, true, &|a| {
                    out.with("waiting", json!({"mergeState": state, "approval": a, "unconfirmed": true, "reason": e}))
                })
                .await
            }
            Landed::Waiting(e) if pr.queue || can_wait(&pr) => {
                hold(WaitStatus::Waiting, true, &|a| {
                    out.with("waiting", json!({"mergeState": state, "approval": a, "reason": e}))
                })
                .await
            }
            Landed::Waiting(e) => Ok(Some(out.refused(e))),
            Landed::Merged { commit } => {
                let _g = self.lock.lock().await;
                if let Some(wait) = &prior.wait {
                    self.retire_merge_wait(wait)?;
                }
                self.merged_at(at, commit.as_deref().unwrap_or_default())?;
                let ticket = at.caller.and_then(|c| self.board_ticket_of(c));
                let named: Vec<&str> = ticket.iter().map(String::as_str).collect();
                self.record_merge(&out.repo, out.pr, None, &named, pr.title.as_deref());
                let extra = match ours {
                    true => json!({"commit": commit, "method": method.to_lowercase()}),
                    false => json!({"commit": commit}),
                };
                Ok(Some(out.with("merged", extra)))
            }
            Landed::Queued { position } => sent(&position).await,
        }
    }
}
