use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::board::{compact_pr, parse_github_issue_only, pr_list, pr_open, with_verdict};
use crate::issues::issue_key;
use crate::reconcile::change_refs;
use crate::store::{LooseAdmit, LoosePr, LooseSource, NewIssue};
use crate::wf::Wf;
use crate::wf_pr::same_head;

const LOOSE_READS_PER_TICK: usize = 8;
const ENDED_KEPT_MINS: f64 = 24.0 * 60.0;
const RECHECK_ENDED_MINS: f64 = 60.0;
const LOOSE_PER_THREAD: usize = 10;
const LOOSE_TOTAL: usize = 200;
pub(crate) const REPORTED_HEAD_KEPT_MINS: f64 = 30.0;

fn issue_ref(i: &NewIssue) -> String {
    format!("{}#{}", i.repo, i.number)
}

impl Wf {
    /// Every issue a thread reported that you have not dismissed, still on the new issues or since
    /// launched as a ticket, newest report first.
    fn open_reports(&self) -> Result<Vec<NewIssue>> {
        let mut all: Vec<NewIssue> = self.store.new_issues()?.into_iter().rev().map(|(_, i)| i).collect();
        all.extend(self.store.launched_reports()?.into_iter().rev());
        all.retain(|i| i.dismissed_at.is_none());
        all.sort_by(|a, b| b.at.cmp(&a.at));
        Ok(all)
    }

    /// Unlinked threads that reported an open board issue, newest report first.
    fn loose_threads(&self) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for i in self.open_reports()? {
            if !out.contains(&i.thread) && self.store.link_get(&i.thread)?.is_none() {
                out.push(i.thread);
            }
        }
        Ok(out)
    }

    /// The open board issue a thread with no inspan link reported that its PR in `repo` belongs to:
    /// the one it names, else its newest report in the same repository, else its newest report.
    pub(crate) fn loose_issue(&self, thread: &str, repo: &str, named: Option<&str>) -> Result<Option<NewIssue>> {
        if self.store.link_get(thread)?.is_some() {
            return Ok(None);
        }
        let open: Vec<NewIssue> = self.open_reports()?.into_iter().filter(|i| i.thread == thread).collect();
        if let Some(named) = named {
            let Some(key) = parse_github_issue_only(named).map(|i| issue_key(&i)) else {
                bail!("wf.pr: issue must be a GitHub issue this thread reported with wf.issue, got {named:?}");
            };
            return match open.into_iter().find(|i| issue_ref(i).eq_ignore_ascii_case(&key)) {
                Some(i) => Ok(Some(i)),
                None => bail!("wf.pr: {named} is not an open board issue this thread reported with wf.issue"),
            };
        }
        let same_repo = open.iter().position(|i| i.repo.eq_ignore_ascii_case(repo));
        Ok(same_repo.map_or_else(|| open.first().cloned(), |n| open.get(n).cloned()))
    }

    /// Save a reported loose pull request, refusing one another thread has open on the board and a
    /// new one past the per-thread or total cap, so a looping caller cannot fill the reconcile batch.
    pub(crate) fn loose_save(&self, row: &LoosePr) -> Result<()> {
        match self.store.loose_pr_admit(row, true, LOOSE_PER_THREAD, LOOSE_TOTAL)? {
            LooseAdmit::Saved | LooseAdmit::Kept => Ok(()),
            LooseAdmit::Taken => {
                bail!(
                    "wf.pr: {} is on the board for another thread's report; tell the user about the PR directly",
                    row.url
                )
            }
            LooseAdmit::ThreadFull => {
                bail!("wf.pr: this thread already has {LOOSE_PER_THREAD} pull requests on the board")
            }
            LooseAdmit::BoardFull => {
                bail!("wf.pr: the board already shows {LOOSE_TOTAL} pull requests from unlinked threads")
            }
        }
    }

    fn checking(&self) -> bool {
        self.config().board.reconcile_idle_minutes != 0
    }

    pub(crate) fn loose_row(&self, thread: &str, issue: &NewIssue, url: &str, repo: &str, number: u64) -> LoosePr {
        LoosePr {
            repo: repo.to_string(),
            number,
            url: url.to_string(),
            thread: thread.to_string(),
            issue: issue.url.clone(),
            issue_ref: issue_ref(issue),
            issue_title: issue.title.clone(),
            source: LooseSource::T3,
            head: None,
            head_at: None,
            at: self.now(),
            ended_at: None,
            recheck: false,
            checked_at: None,
        }
    }

    /// Take the open PRs T3 links to unlinked issue-reporting threads onto the board, a few threads
    /// per tick in turn.
    pub(crate) async fn learn_loose_prs(&self) -> Result<()> {
        for row in self.store.loose_prs()? {
            let old = |at: Option<&str>, mins: f64| at.is_none_or(|a| self.mins(Some(a)).is_some_and(|m| m > mins));
            if let Some(e) = row.ended_at.as_deref().filter(|e| {
                old(Some(e), ENDED_KEPT_MINS) && old(row.checked_at.as_deref(), RECHECK_ENDED_MINS) && !row.recheck
            }) {
                self.store.loose_pr_prune(&row.repo, row.number, e)?;
            }
        }
        let threads = self.loose_threads()?;
        let forges = self.config().forges.clone();
        let checking = self.checking();
        let mut added = false;
        for _ in 0..threads.len().min(LOOSE_READS_PER_TICK) {
            let thread = &threads[self.loose_cursor.fetch_add(1, Ordering::Relaxed) % threads.len()];
            let Ok(th) = self.read_thread(thread).await else { continue };
            let mut prs = pr_list(&th);
            if !prs.iter().any(pr_open) {
                prs.push(compact_pr(&th["linkedPullRequest"]));
            }
            let _g = self.lock.lock().await;
            let read_at = self.now();
            for pr in prs.iter().filter(|p| p.is_object()) {
                let Some(url) = pr["url"].as_str() else { continue };
                let Some(r) = change_refs(url, &forges).into_iter().next() else { continue };
                if !pr_open(pr) {
                    if !checking && self.store.loose_pr_get(&r.key(), r.number)?.is_some_and(|l| l.thread == *thread) {
                        added |= self.store.loose_pr_end(&r.key(), r.number, &read_at, &read_at)?;
                    }
                    continue;
                }
                let Some(issue) = self.loose_issue(thread, &r.key(), None)? else { continue };
                let row = self.loose_row(thread, &issue, url, &r.key(), r.number);
                added |= self.store.loose_pr_admit(&row, false, LOOSE_PER_THREAD, LOOSE_TOTAL)? == LooseAdmit::Saved;
                let Some(l) = self.store.loose_pr_get(&r.key(), r.number)?.filter(|_| checking) else { continue };
                let stale =
                    |at: Option<&str>| at.is_none_or(|a| self.mins(Some(a)).is_some_and(|m| m > RECHECK_ENDED_MINS));
                if let Some(e) = l.ended_at.as_deref().filter(|e| stale(Some(e)) && stale(l.checked_at.as_deref())) {
                    self.store.loose_pr_recheck(&r.key(), r.number, e, &self.now())?;
                }
            }
        }
        if added {
            self.changed();
        }
        Ok(())
    }

    pub(crate) fn loose_prs_view(&self) -> Result<Vec<Value>> {
        let forges = self.config().forges.clone();
        let mut issues: Vec<NewIssue> = self.store.new_issues()?.into_iter().map(|(_, i)| i).collect();
        issues.extend(self.store.launched_reports()?);
        let checking = self.checking();
        let mut out = Vec::new();
        for row in self.store.loose_prs()?.into_iter().filter(|r| r.ended_at.is_none()) {
            let Some(r) = change_refs(&row.url, &forges).into_iter().next() else { continue };
            let seen = match checking.then(|| self.store.pr_seen_get(&row.repo, row.number)).transpose()?.flatten() {
                Some(s) if s.state == "OPEN" => Some(s),
                None if !checking => None,
                _ => continue,
            };
            let pr = json!({"number": row.number, "url": row.url, "state": "open", "repository": r.repo});
            let mut v = match (row.head.as_deref(), seen) {
                (_, Some(seen)) if row.head.as_deref().is_none_or(|h| same_head(h, &seen.head)) => self.pr_view(&pr),
                (head, _) => {
                    let mut p = pr;
                    if let Some(h) = head {
                        p["head"] = json!(h);
                    }
                    with_verdict(p)
                }
            };
            let reported = issues.iter().find(|i| i.thread == row.thread);
            let live = self.live_of(&row.thread).unwrap_or(Value::Null);
            let link = live["link"].as_str().map(String::from).or_else(|| reported.and_then(|i| i.thread_link.clone()));
            let title =
                live["title"].as_str().map(String::from).or_else(|| reported.and_then(|i| i.thread_title.clone()));
            v["thread"] = json!(row.thread);
            v["threadLink"] = json!(link);
            v["threadTitle"] = json!(title);
            v["issue"] = json!(row.issue);
            v["issueRef"] = json!(row.issue_ref);
            v["issueTitle"] = json!(row.issue_title);
            v["source"] = json!(row.source);
            v["at"] = json!(row.at);
            out.push(v);
        }
        Ok(out)
    }
}
