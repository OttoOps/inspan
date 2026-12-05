use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::board::{BOARD, compact_pr, parse_github_issue_only, pr_list, pr_open, with_verdict};
use crate::codehost::ChangeRef;
use crate::issues::issue_key;
use crate::reconcile::change_refs;
use crate::store::{LooseAdmit, LoosePr, LooseSource, NewIssue};
use crate::wf::Wf;
use crate::wf_pr::same_head;

const LOOSE_READS_PER_TICK: usize = 8;
const ENDED_KEPT_MINS: f64 = 24.0 * 60.0;
const RECHECK_ENDED_MINS: f64 = 60.0;
pub(crate) const LOOSE_PER_THREAD: usize = 10;
pub(crate) const LOOSE_TOTAL: usize = 200;
pub(crate) const REPORTED_HEAD_KEPT_MINS: f64 = 30.0;
const CLOSING_ISSUES_PER_PASS: usize = 100;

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
                    if !checking
                        && self.store.loose_pr_get(&r.key(), r.number)?.is_some_and(|l| l.thread == *thread)
                        && self.store.loose_pr_end(&r.key(), r.number, &read_at, &read_at)?
                    {
                        added = true;
                        self.resolve_loose_cards(&r.key(), r.number, "T3 lists it merged or closed")?;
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

    /// The issue a board ticket, or a launch still joining the board, works, shown under `thread`.
    fn ticket_issue(&self, issue: &str, label: &str, thread: &str, link: Option<&str>, at: &str) -> Option<NewIssue> {
        let gh = parse_github_issue_only(issue)?;
        let (owner, name, number) = gh.github_parts()?;
        let repo = format!("{owner}/{name}");
        Some(NewIssue {
            url: gh.url().map_or_else(|| format!("https://github.com/{repo}/issues/{number}"), String::from),
            title: self.issue_title(&format!("{repo}#{number}")),
            repo,
            number,
            label: label.to_string(),
            note: None,
            thread: thread.to_string(),
            thread_link: link.map(String::from),
            thread_title: None,
            at: at.to_string(),
            dismissed_at: None,
            restored_at: None,
        })
    }

    /// The GitHub issues the board knows, each with the thread a pull request closing it is shown
    /// under: an open ticket's issue, or a board launch's while it joins, goes to that ticket, and
    /// an issue New issues shows to the thread that reported it. A report an open ticket with no
    /// issue of its own covers by label goes to that ticket.
    fn known_issues(&self) -> Result<Vec<(ChangeRef, String, NewIssue)>> {
        let mut out: Vec<(ChangeRef, String, NewIssue)> = Vec::new();
        let mut put = |thread: String, issue: NewIssue| {
            let r = ChangeRef::github(&issue.repo.to_ascii_lowercase(), issue.number);
            match out.iter_mut().find(|(k, ..)| *k == r) {
                Some(slot) => *slot = (r, thread, issue),
                None => out.push((r, thread, issue)),
            }
        };
        let tickets = self.ticket_keys()?;
        let open = self.store.children(BOARD, true)?;
        for (_, i) in self.store.new_issues()?.into_iter().filter(|(_, i)| i.dismissed_at.is_none()) {
            if tickets.contains(&issue_ref(&i).to_ascii_lowercase()) {
                continue;
            }
            if tickets.contains(&i.label.to_ascii_lowercase()) {
                let unnamed =
                    open.iter().find(|t| t.identity.issue.is_none() && t.label.eq_ignore_ascii_case(&i.label));
                if let Some(t) = unnamed {
                    put(t.child.clone(), i);
                }
                continue;
            }
            put(i.thread.clone(), i);
        }
        let launched = self.store.launched_reports()?;
        for p in self.store.pending_all()?.into_iter().filter(|p| p.parent == BOARD) {
            let Some(raw) = p.identity.issue.as_deref() else { continue };
            let Some(mut issue) = self.ticket_issue(raw, &p.label, "", p.link.as_deref(), &p.at) else { continue };
            let report = launched.iter().find(|i| {
                i.dismissed_at.is_none() && i.number == issue.number && i.repo.eq_ignore_ascii_case(&issue.repo)
            });
            if let Some(r) = report {
                issue = r.clone();
            }
            let Some(thread) = p.thread.clone().or_else(|| report.map(|r| r.thread.clone())) else { continue };
            put(thread, issue);
        }
        for t in open {
            let Some(raw) = t.identity.issue.as_deref() else { continue };
            let Some(issue) = self.ticket_issue(raw, &t.label, &t.child, t.link.as_deref(), &t.opened) else {
                continue;
            };
            put(t.child, issue);
        }
        Ok(out)
    }

    /// Every pull request the board's tree shows for an open ticket or any of its workers: the
    /// ones T3 lists for the thread, which is what PRs in progress draws.
    fn linked_prs(&self) -> Result<Vec<(String, u64)>> {
        let forges = self.config().forges.clone();
        let mut out: Vec<(String, u64)> = Vec::new();
        let mut links = Vec::new();
        for t in self.store.children(BOARD, true)? {
            links.extend(self.store.children(&t.child, false)?);
            links.push(t);
        }
        for ln in links {
            let Some(live) = self.live_of(&ln.child) else { continue };
            let prs = live["prs"].as_array().into_iter().flatten();
            let urls = prs.chain([&live["pr"]["url"]]).filter_map(Value::as_str);
            out.extend(urls.flat_map(|u| change_refs(u, &forges)).map(|r| (r.key(), r.number)));
        }
        Ok(out)
    }

    /// Take onto the board the open pull requests that say they close an issue the board knows,
    /// when the board does not already show them. Reads nothing when the board knows no issue, and
    /// one owner's issues a pass, at most 100, in turn, so one query keeps that owner's credentials.
    pub(crate) async fn learn_closing_prs(&self) -> Result<bool> {
        let known = self.known_issues()?;
        if known.is_empty() {
            return Ok(false);
        }
        let mut owners: Vec<(String, Vec<ChangeRef>)> = Vec::new();
        for (r, ..) in &known {
            let owner = r.repo.split('/').next().unwrap_or_default().to_string();
            match owners.iter_mut().find(|(o, _)| *o == owner) {
                Some((_, rs)) => rs.push(r.clone()),
                None => owners.push((owner, vec![r.clone()])),
            }
        }
        let slices: Vec<&[ChangeRef]> = owners.iter().flat_map(|(_, rs)| rs.chunks(CLOSING_ISSUES_PER_PASS)).collect();
        let refs = slices[self.closing_cursor.fetch_add(1, Ordering::Relaxed) % slices.len()];
        let found = self.host.closing_prs(refs).await?;
        let _g = self.lock.lock().await;
        let known = self.known_issues()?;
        let linked = self.linked_prs()?;
        let mut added = false;
        for c in found {
            let (repo, number) = (c.pr.key(), c.pr.number);
            if linked.contains(&(repo.clone(), number)) {
                continue;
            }
            let Some((_, thread, issue)) = known.iter().find(|(r, ..)| *r == c.issue) else { continue };
            let mut row = self.loose_row(thread, issue, &c.url, &repo, number);
            row.source = LooseSource::Closes;
            let owned = |o: &LoosePr| {
                known.iter().any(|(_, t, i)| *t == o.thread && issue_ref(i).eq_ignore_ascii_case(&o.issue_ref))
            };
            let moved = self
                .store
                .loose_pr_get(&repo, number)?
                .filter(|o| o.source == LooseSource::Closes && o.thread != *thread && !owned(o));
            if let Some(o) = &moved {
                row.at = o.at.clone();
            }
            let admit = self.store.loose_pr_admit(&row, moved.is_some(), LOOSE_PER_THREAD, LOOSE_TOTAL)?;
            added |= admit == LooseAdmit::Saved;
            added |= self.store.loose_pr_reopen(&repo, number, LOOSE_PER_THREAD, LOOSE_TOTAL)?;
        }
        Ok(added)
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
