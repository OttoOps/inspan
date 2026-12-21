use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};

use crate::board::{BOARD, compact_pr, parse_github_issue_only, pr_list, pr_open, with_verdict};
use crate::codehost::{Author, ChangeRef, ClosingPr, Named, OpenChange, OpenRead, Read, State};
use crate::issues::issue_key;
use crate::reconcile::change_refs;
use crate::report_state::{IssueAsk, matches_filing};
use crate::store::{ClosingClaim, Link, LooseAdmit, LoosePr, LooseSource, NewIssue};
use crate::wf::Wf;
use crate::wf_pr::same_head;

const LOOSE_READS_PER_TICK: usize = 8;
const ENDED_KEPT_MINS: f64 = 24.0 * 60.0;
const RECHECK_ENDED_MINS: f64 = 60.0;
pub(crate) const LOOSE_PER_THREAD: usize = 10;
pub(crate) const LOOSE_TOTAL: usize = 200;
pub(crate) const REPORTED_HEAD_KEPT_MINS: f64 = 30.0;
const CLOSING_ISSUES_PER_PASS: usize = 100;
pub(crate) const LOOSE_STANDALONE: usize = 50;
const STANDALONE_REPOS_PER_PASS: usize = 50;
const REPO_NAMES_PER_BATCH: usize = 50;
const NAME_BATCHES_IN_FLIGHT: usize = 4;

/// The logins whose pull requests count as the board's own: the user `gh` runs as, and the bot of
/// the GitHub App inspan routes agent traffic through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoardAuthors {
    pub viewer: String,
    pub app: Option<String>,
    pub bot: Option<String>,
}

impl BoardAuthors {
    pub(crate) fn wrote(&self, author: Option<&Author>) -> bool {
        match author {
            Some(a) if a.bot => self.bot.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(&a.login)),
            Some(a) => a.login.eq_ignore_ascii_case(&self.viewer),
            None => false,
        }
    }
}

/// The open-row cap a loose row's thread is held to: standalone rows share one cap of their own.
pub(crate) fn thread_cap(row: Option<&LoosePr>) -> usize {
    match row {
        Some(r) if r.source == LooseSource::Standalone => LOOSE_STANDALONE,
        _ => LOOSE_PER_THREAD,
    }
}

#[derive(Debug, PartialEq)]
enum ClaimState {
    Shown(String, BTreeSet<String>),
    Free(String),
    Unknown,
}

fn closing_claim(id: &str, links: Option<&HashSet<String>>, names: &[(String, Named)]) -> ClaimState {
    let Some(current) = names.iter().find_map(|(_, result)| match result {
        Named::Is { name, id: other } if other == id => Some(name),
        _ => None,
    }) else {
        return ClaimState::Unknown;
    };
    let mut aliases = BTreeSet::from([current.clone()]);
    for (asked, result) in names {
        if let Named::Is { id: other, name } = result
            && other == id
        {
            if name != current {
                return ClaimState::Unknown;
            }
            aliases.insert(asked.clone());
        } else if asked == current || matches!(result, Named::Is { name, .. } if name == current) {
            return ClaimState::Unknown;
        }
    }
    let Some(links) = links else { return ClaimState::Free(current.clone()) };
    if links.iter().any(|r| aliases.contains(r)) {
        ClaimState::Shown(current.clone(), aliases)
    } else if links.iter().all(|r| names.iter().any(|(asked, _)| asked == r)) {
        ClaimState::Free(current.clone())
    } else {
        ClaimState::Unknown
    }
}

fn issue_ref(i: &NewIssue) -> String {
    format!("{}#{}", i.repo, i.number)
}

pub(crate) fn issue_tickets<'a>(tickets: &'a [Link], slug: &str, node: Option<&str>) -> Vec<&'a Link> {
    let mut fallback = Vec::new();
    let mut exact = Vec::new();
    for ticket in tickets {
        let Some(issue) = ticket.identity.issue.as_deref().and_then(parse_github_issue_only) else { continue };
        match ticket.identity.issue_node.as_deref().zip(node) {
            Some((a, b)) if a == b => exact.push(ticket),
            None if issue.slug().eq_ignore_ascii_case(slug) => fallback.push(ticket),
            _ => {}
        }
    }
    if exact.is_empty() { fallback } else { exact }
}

pub(crate) struct LooseRoute {
    pub row: LoosePr,
    pub ambiguous_filing: bool,
}

enum ClosingSource {
    Ticket,
    Report(Option<i64>),
}

struct KnownIssue {
    ask: IssueAsk,
    thread: String,
    issue: NewIssue,
    source: ClosingSource,
}

impl KnownIssue {
    fn matches(&self, closing: &ClosingPr, number: u64) -> bool {
        if let Some(node) = &self.ask.node {
            return closing.target.node.as_ref() == Some(node);
        }
        self.ask == closing.issue
            && (matches!(self.source, ClosingSource::Ticket)
                || matches_filing(&self.issue, &closing.issue.repo, number, closing.issue_created_at.as_deref()))
    }
}

impl LoosePr {
    fn follow_report(&mut self, report: &NewIssue) {
        let Some(node) = &report.github.node_id else { return };
        if report.thread != self.thread || self.issue_node.as_ref().is_some_and(|id| id != node) {
            return;
        }
        self.issue_node = Some(node.clone());
        let (repo, number) = report.github.ask(report);
        let slug = format!("{repo}#{number}");
        if !self.issue_ref.eq_ignore_ascii_case(&slug)
            && let Some(issue) = parse_github_issue_only(&slug)
        {
            self.issue = issue.reference().to_owned();
            self.issue_ref = slug;
        }
    }

    pub(crate) fn ticket<'a>(&self, tickets: &'a [Link]) -> Option<&'a str> {
        if self.source == LooseSource::Standalone {
            return None;
        }
        issue_tickets(tickets, &self.issue_ref, self.issue_node.as_deref())
            .into_iter()
            .min_by_key(|t| t.child != self.thread)
            .or_else(|| tickets.iter().find(|t| t.identity.issue.is_none() && t.child == self.thread))
            .map(|t| t.child.as_str())
    }

    pub(crate) fn matches_issue(&self, slug: &str, node: Option<&str>) -> bool {
        match self.issue_node.as_deref().zip(node) {
            Some((a, b)) => a == b,
            None => self.issue_ref.eq_ignore_ascii_case(slug),
        }
    }

    pub(crate) fn follow_filing<'a>(&mut self, reports: &'a [(Option<i64>, NewIssue)]) -> Result<Option<&'a NewIssue>> {
        let mut matches = reports.iter().filter(|(seq, i)| {
            i.thread == self.thread
                && match (self.issue_seq, &self.issue_node) {
                    (Some(id), _) => *seq == Some(id),
                    (_, Some(node)) => i.github.node_id.as_ref() == Some(node),
                    _ => i.url.eq_ignore_ascii_case(&self.issue) || issue_ref(i).eq_ignore_ascii_case(&self.issue_ref),
                }
        });
        let report = matches.next();
        if matches.next().is_some() {
            bail!("wf.pr: more than one report matches {}; name the issue with the issue argument", self.issue_ref);
        }
        let Some((seq, report)) = report else { return Ok(None) };
        self.issue_seq = *seq;
        self.follow_report(report);
        Ok(Some(report))
    }

    pub(crate) fn route(mut self, reports: &[(Option<i64>, NewIssue)]) -> LooseRoute {
        let ambiguous_filing = if self.source.yields() {
            false
        } else if self.issue_seq.is_none() && self.issue_node.is_some() {
            if let Some((_, report)) = reports
                .iter()
                .filter(|(_, i)| i.thread == self.thread && i.github.node_id == self.issue_node)
                .max_by_key(|(_, i)| i.github.checked_at.as_deref().and_then(crate::clock::parse_ts))
            {
                self.follow_report(report);
            }
            false
        } else {
            self.follow_filing(reports).is_err()
        };
        if ambiguous_filing {
            self.issue_ref.clear();
            self.issue.clear();
            self.issue_title = None;
        }
        LooseRoute { row: self, ambiguous_filing }
    }
}

impl Wf {
    pub(crate) fn loose_pr_for_routing(&self, repo: &str, number: u64) -> Result<Option<LooseRoute>> {
        let Some(mut row) = self.store.loose_pr_get(repo, number)?.filter(|r| r.ended_at.is_none()) else {
            return Ok(None);
        };
        if !row.source.yields() {
            let Some(seq) = row.issue_seq else {
                return Ok(Some(row.route(&self.store.reports_with_seq()?)));
            };
            if let Some(report) = self.store.report_by_seq(seq)? {
                row.follow_report(&report);
            }
        }
        Ok(Some(LooseRoute { row, ambiguous_filing: false }))
    }

    fn open_reports(&self) -> Result<Vec<(Option<i64>, NewIssue)>> {
        let mut all = self.store.reports_with_seq()?;
        all.retain(|(_, i)| i.dismissed_at.is_none());
        all.sort_by(|(_, a), (_, b)| b.at.cmp(&a.at));
        Ok(all)
    }

    /// Unlinked threads that reported an open board issue, newest report first.
    fn loose_threads(&self) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for (_, i) in self.open_reports()? {
            if !out.contains(&i.thread) && self.store.link_get(&i.thread)?.is_none() {
                out.push(i.thread);
            }
        }
        Ok(out)
    }

    /// The open board issue a thread with no inspan link reported that its PR in `repo` belongs to:
    /// the one it names, else its newest report in the same repository, else its newest report.
    pub(crate) fn loose_issue(
        &self,
        thread: &str,
        repo: &str,
        named: Option<&str>,
    ) -> Result<Option<(Option<i64>, NewIssue)>> {
        if self.store.link_get(thread)?.is_some() {
            return Ok(None);
        }
        if let Some(named) = named {
            let Some(key) = parse_github_issue_only(named).map(|i| issue_key(&i)) else {
                bail!("wf.pr: issue must be a GitHub issue this thread reported with wf.issue, got {named:?}");
            };
            let current = |i: &NewIssue| {
                let (repo, number) = i.github.ask(i);
                i.github.node_id.is_some() && format!("{repo}#{number}").eq_ignore_ascii_case(&key)
            };
            let reports = self.store.reports_with_seq()?;
            let verified = reports.iter().any(|(_, i)| current(i));
            let mut matches = reports.into_iter().filter(|(_, i)| {
                i.thread == thread
                    && i.dismissed_at.is_none()
                    && if verified { current(i) } else { issue_ref(i).eq_ignore_ascii_case(&key) }
            });
            let Some(mut selected) = matches.next() else {
                bail!("wf.pr: {named} is not an open board issue this thread reported with wf.issue");
            };
            for candidate in matches {
                if selected.1.github.node_id.is_none() || selected.1.github.node_id != candidate.1.github.node_id {
                    bail!("wf.pr: more than one open report matches {named}");
                }
                if issue_ref(&candidate.1).eq_ignore_ascii_case(&key) {
                    selected = candidate;
                }
            }
            return Ok(Some(selected));
        }
        let open: Vec<_> = self.open_reports()?.into_iter().filter(|(_, i)| i.thread == thread).collect();
        let same_repo = open.iter().position(|(_, i)| i.repo.eq_ignore_ascii_case(repo));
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

    pub(crate) fn loose_row(
        &self,
        thread: &str,
        issue: &NewIssue,
        issue_seq: Option<i64>,
        url: &str,
        repo: &str,
        number: u64,
    ) -> LoosePr {
        LoosePr {
            repo: repo.to_string(),
            number,
            url: url.to_string(),
            thread: thread.to_string(),
            issue: issue.url.clone(),
            issue_ref: issue_ref(issue),
            issue_node: issue.github.node_id.clone(),
            issue_seq,
            issue_title: issue.title.clone(),
            title: None,
            source: LooseSource::T3,
            head: None,
            head_at: None,
            at: self.now(),
            ended_at: None,
            repo_id: None,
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
                let Some((seq, issue)) = self.loose_issue(thread, &r.key(), None)? else { continue };
                let row = self.loose_row(thread, &issue, seq, url, &r.key(), r.number);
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
            github: Default::default(),
        })
    }

    /// The GitHub issues the board knows, each with the thread a pull request closing it is shown
    /// under: an open ticket's issue, or a board launch's while it joins, goes to that ticket, and
    /// an issue New issues shows to the thread that reported it. A report an open ticket with no
    /// issue of its own covers by label goes to that ticket.
    fn known_issues(&self) -> Result<Vec<KnownIssue>> {
        let mut out = Vec::new();
        let mut put = |thread: String, issue: NewIssue, source: ClosingSource| {
            let Some(mut ask) = IssueAsk::of(&issue) else { return };
            ask.repo.make_ascii_lowercase();
            out.push(KnownIssue { ask, thread, issue, source });
        };
        let open = self.store.children(BOARD, true)?;
        let pending = self.store.pending_all()?.into_iter().filter(|p| p.parent == BOARD).collect::<Vec<_>>();
        let (fresh, launched) = self.store.reports()?;
        for (seq, i) in fresh.into_iter().filter(|(_, i)| i.dismissed_at.is_none()) {
            if let Some(t) = open.iter().find(|t| t.identity.issue.is_none() && t.label.eq_ignore_ascii_case(&i.label))
            {
                put(t.child.clone(), i, ClosingSource::Report(Some(seq)));
            } else if !pending.iter().any(|p| p.identity.issue.is_none() && p.label.eq_ignore_ascii_case(&i.label)) {
                put(i.thread.clone(), i, ClosingSource::Report(Some(seq)));
            }
        }
        for p in pending {
            let Some(raw) = p.identity.issue.as_deref() else { continue };
            let Some(mut issue) = self.ticket_issue(raw, &p.label, "", p.link.as_deref(), &p.at) else { continue };
            issue.github.node_id = p.identity.issue_node;
            let mut matching = launched.iter().filter(|i| {
                let (repo, number) = i.github.ask(i);
                i.dismissed_at.is_none()
                    && match &issue.github.node_id {
                        Some(node) => i.github.node_id.as_ref() == Some(node),
                        None => number == issue.number && repo.eq_ignore_ascii_case(&issue.repo),
                    }
            });
            let report = matching.next().filter(|first| matching.all(|i| i.github.node_id == first.github.node_id));
            let Some(thread) = p.thread.or_else(|| report.map(|r| r.thread.clone())) else { continue };
            match report {
                Some(r) => put(thread, r.clone(), ClosingSource::Report(None)),
                None => put(thread, issue, ClosingSource::Ticket),
            }
        }
        for t in open {
            let Some(raw) = t.identity.issue.as_deref() else { continue };
            let Some(mut issue) = self.ticket_issue(raw, &t.label, &t.child, t.link.as_deref(), &t.opened) else {
                continue;
            };
            issue.github.node_id = t.identity.issue_node;
            put(t.child, issue, ClosingSource::Ticket);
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

    /// Read one owner's issues a pass, at most 100, in turn.
    async fn closing_found(&self) -> Result<Vec<ClosingPr>> {
        let known = self.known_issues()?;
        if known.is_empty() {
            return Ok(Vec::new());
        }
        let mut slots = HashMap::new();
        let mut asks = Vec::new();
        for KnownIssue { ask, .. } in known {
            let slot = *slots.entry(ask.identity()).or_insert(asks.len());
            if slot < asks.len() {
                asks[slot] = ask;
            } else {
                asks.push(ask);
            }
        }
        let mut owners: Vec<(String, Vec<IssueAsk>)> = Vec::new();
        for r in asks {
            let owner = r.repo.split('/').next().unwrap_or_default().to_string();
            match owners.iter_mut().find(|(o, _)| *o == owner) {
                Some((_, rs)) => rs.push(r),
                None => owners.push((owner, vec![r])),
            }
        }
        let slices: Vec<&[IssueAsk]> = owners.iter().flat_map(|(_, rs)| rs.chunks(CLOSING_ISSUES_PER_PASS)).collect();
        let refs = slices[self.closing_cursor.fetch_add(1, Ordering::Relaxed) % slices.len()];
        self.host.closing_prs(refs).await
    }

    fn linked_github_prs(&self) -> Result<HashMap<u64, HashSet<String>>> {
        let mut links = HashMap::<u64, HashSet<String>>::new();
        for (repo, number) in self.linked_prs()? {
            if repo.matches('/').count() == 1 {
                links.entry(number).or_default().insert(repo);
            }
        }
        Ok(links)
    }

    fn closing_claim_names(&self, claims: &[ClosingClaim]) -> Result<HashSet<String>> {
        let links = self.linked_github_prs()?;
        let mut needed = HashSet::new();
        for claim in claims {
            needed.insert(claim.row.repo.clone());
            needed.extend(claim.aliases.iter().cloned());
            needed.extend(links.get(&claim.row.number).into_iter().flatten().cloned());
        }
        for row in
            self.store.loose_prs()?.into_iter().filter(|r| r.source == LooseSource::Closes && r.ended_at.is_none())
        {
            if let Some(others) = links.get(&row.number) {
                needed.insert(row.repo);
                needed.extend(others.iter().cloned());
            }
        }
        Ok(needed)
    }

    async fn closing_names(&self, found: &[ClosingPr], mut needed: HashSet<String>) -> Result<Vec<(String, Named)>> {
        let links = self.linked_github_prs()?;
        for c in found {
            if let Some(others) = links.get(&c.pr.number).filter(|rs| !rs.contains(&c.pr.key())) {
                needed.extend(others.iter().cloned());
            }
        }
        let mut owners = BTreeMap::<String, Vec<String>>::new();
        for repo in needed {
            owners.entry(owner_of(&repo).to_owned()).or_default().push(repo);
        }
        let discovered: HashSet<_> = found.iter().map(|c| (c.pr.key(), c.repo_id.clone())).collect();
        let mut names: Vec<_> =
            discovered.into_iter().map(|(name, id)| (name.clone(), Named::Is { name, id })).collect();
        let reads: Vec<_> = owners
            .values()
            .flat_map(|repos| repos.chunks(REPO_NAMES_PER_BATCH))
            .map(|chunk| crate::github::owner_read(self.host.open_changes(&[], chunk)))
            .collect();
        let mut reads = stream::iter(reads).buffer_unordered(NAME_BATCHES_IN_FLIGHT);
        while let Some(result) = reads.next().await {
            match result {
                Ok(read) => names.extend(read.names),
                Err(e) => tracing::warn!("closing pull requests: repository names unavailable: {e:#}"),
            }
        }
        Ok(names)
    }

    async fn released_states(
        &self,
        claims: &[ClosingClaim],
        found: &[ClosingPr],
        names: &[(String, Named)],
    ) -> Result<HashMap<i64, bool>> {
        let links = self.linked_github_prs()?;
        let mut states = HashMap::new();
        let mut pending = Vec::new();
        for claim in claims {
            let row = &claim.row;
            let Some(id) = row.repo_id.as_deref() else { continue };
            let ClaimState::Free(repo) = closing_claim(id, links.get(&row.number), names) else { continue };
            if found.iter().any(|c| c.repo_id == id && c.pr.number == row.number) {
                states.insert(claim.seq, true);
            } else {
                pending.push((claim, ChangeRef::github(&repo, row.number)));
            }
        }
        if !pending.is_empty() {
            let refs: Vec<_> = pending.iter().map(|(_, r)| r.clone()).collect();
            match crate::github::owner_read(self.host.read(&refs)).await {
                Ok(reads) if reads.len() == refs.len() => {
                    for ((claim, _), read) in pending.into_iter().zip(reads) {
                        if let Read::Found(pr) = read
                            && pr.repo_id == claim.row.repo_id
                        {
                            states.insert(claim.seq, pr.state == State::Open);
                        }
                    }
                }
                Ok(_) => tracing::warn!("incomplete closing claim release read"),
                Err(e) => tracing::warn!("closing claim release read failed: {e:#}"),
            }
        }
        Ok(states)
    }

    pub(crate) async fn learn_closing_prs(&self) -> Result<bool> {
        let claims = self.store.closing_claims()?;
        let (found, names, states) = crate::github::owner_read(async {
            let needed = self.closing_claim_names(&claims)?;
            let found = if needed.is_empty() {
                self.closing_found().await
            } else {
                crate::github::owner_read_for(crate::github::OWNER_READ_LIMIT / 2, self.closing_found()).await
            };
            let discovered = found.as_deref().unwrap_or_default();
            let names = self.closing_names(discovered, needed).await?;
            let states = self.released_states(&claims, discovered, &names).await?;
            Ok((found, names, states))
        })
        .await?;
        let discovered = found.as_deref().unwrap_or_default();
        let _g = self.lock.lock().await;
        let linked = self.linked_github_prs()?;
        let mut changed = false;
        for row in
            self.store.loose_prs()?.into_iter().filter(|r| r.source == LooseSource::Closes && r.ended_at.is_none())
        {
            let Some(links) = linked.get(&row.number) else { continue };
            let id = row.repo_id.as_deref().or_else(|| {
                discovered
                    .iter()
                    .find(|c| {
                        c.pr.number == row.number
                            && c.pr.key() == row.repo
                            && row.matches_issue(&c.target.slug, c.target.node.as_deref())
                    })
                    .map(|c| c.repo_id.as_str())
            });
            let Some(id) = id else { continue };
            let ClaimState::Shown(current, mut aliases) = closing_claim(id, Some(links), &names) else { continue };
            if row.repo_id.is_some()
                && !names.iter().any(|(asked, result)| {
                    asked == &row.repo || matches!(result, Named::Is { name, .. } if name == &row.repo)
                })
            {
                aliases.insert(row.repo.clone());
            }
            if self.store.loose_pr_retire_closing(&row, id, &current, &aliases)? {
                changed = true;
                self.resolve_loose_cards(&row.repo, row.number, "a ticket or worker tracks it now")?;
            }
        }
        for claim in &claims {
            let row = &claim.row;
            let Some(id) = row.repo_id.as_deref() else { continue };
            let mut retained = claim.aliases.clone();
            for (asked, result) in &names {
                match result {
                    Named::Is { id: other, .. } if other == id => {}
                    Named::Is { name, .. } => {
                        retained.remove(asked);
                        retained.remove(name);
                    }
                    Named::Gone => {
                        retained.remove(asked);
                    }
                }
            }
            changed |= match closing_claim(id, linked.get(&row.number), &names) {
                ClaimState::Shown(repo, aliases) => {
                    retained.extend(aliases);
                    self.store.closing_claim_refresh(claim, &repo, &retained)?
                }
                ClaimState::Free(repo) if states.contains_key(&claim.seq) => {
                    let url = self.host.url(&ChangeRef::github(&repo, row.number));
                    self.store.closing_claim_release(
                        claim,
                        &repo,
                        &url,
                        states[&claim.seq],
                        LOOSE_PER_THREAD,
                        LOOSE_TOTAL,
                    )?
                }
                _ => self.store.closing_claim_refresh(claim, &row.repo, &retained)?,
            };
        }
        if changed && found.is_err() {
            self.changed();
        }
        let found = found?;
        if found.is_empty() {
            return Ok(changed);
        }
        let known = self.known_issues()?;
        let tickets = self.store.children(BOARD, true)?;
        for c in found {
            let (repo, number) = (c.pr.key(), c.pr.number);
            if claims.iter().any(|claim| claim.row.number == number && claim.row.repo_id.as_ref() == Some(&c.repo_id))
                || !matches!(closing_claim(&c.repo_id, linked.get(&number), &names), ClaimState::Free(current) if current == repo)
            {
                continue;
            }
            let Some(current) = parse_github_issue_only(&c.target.slug) else { continue };
            let Some((_, _, issue_number)) = current.github_parts() else { continue };
            let mut matches = known.iter().rev().filter(|k| k.matches(&c, issue_number));
            let Some(KnownIssue { thread, issue, ask, .. }) = matches.clone().min_by_key(|k| k.ask.node.is_none())
            else {
                continue;
            };
            let seq = matches.find_map(|k| match k.source {
                ClosingSource::Report(seq) if ask.node.is_none() => seq,
                _ => None,
            });
            let mut row = self.loose_row(thread, issue, seq, &c.url, &repo, number);
            row.source = LooseSource::Closes;
            row.repo_id = Some(c.repo_id);
            row.issue_node = c.target.node;
            if !row.issue_ref.eq_ignore_ascii_case(&c.target.slug) {
                row.issue = current.reference().to_owned();
                row.issue_ref = c.target.slug;
            }
            if let Some(ticket) = row.ticket(&tickets) {
                row.thread = ticket.to_owned();
            }
            let owned = |o: &LoosePr| {
                known
                    .iter()
                    .any(|k| k.thread == o.thread && o.matches_issue(&issue_ref(&k.issue), k.ask.node.as_deref()))
            };
            let existing = self.store.loose_pr_get(&repo, number)?;
            if existing.as_ref().is_some_and(|o| o.repo_id.is_some() && o.repo_id != row.repo_id) {
                continue;
            }
            let moved = existing.filter(|o| {
                o.source == LooseSource::Closes
                    && (o.repo_id.is_none()
                        || (o.issue_node.is_none() && o.issue_ref.eq_ignore_ascii_case(&issue_ref(issue)))
                        || (o.issue_node == row.issue_node
                            && (o.thread != row.thread
                                || o.issue_seq != row.issue_seq
                                || !o.issue_ref.eq_ignore_ascii_case(&row.issue_ref)))
                        || o.issue_node != row.issue_node && !owned(o))
            });
            if let Some(o) = &moved {
                row.at = o.at.clone();
            }
            let admit = self.store.loose_pr_admit(&row, moved.is_some(), LOOSE_PER_THREAD, LOOSE_TOTAL)?;
            changed |= admit == LooseAdmit::Saved;
            changed |= self.store.loose_pr_reopen(&repo, number, LOOSE_PER_THREAD, LOOSE_TOTAL)?;
        }
        Ok(changed)
    }

    /// The logins the board's own pull requests carry, read once and kept: the viewer of the
    /// service's own `gh` login, and the bot login of the configured GitHub App, read again only
    /// when the App's config changes or an earlier read failed.
    pub(crate) async fn board_authors(&self) -> Result<BoardAuthors> {
        let app = self.config().github_app.clone();
        let app_key = app.as_ref().map(|a| format!("{}@{}", a.app_id.key(), a.api()));
        let cached = self.board_authors.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let viewer = match &cached {
            Some(c) => c.viewer.clone(),
            None => {
                let resp = self.github.graphql("query Viewer { viewer { login } }", json!({})).await?;
                let login = resp["data"]["viewer"]["login"].as_str().map(str::trim).filter(|l| !l.is_empty());
                match login {
                    Some(l) => l.to_string(),
                    None => bail!(
                        "GitHub did not name the viewer: {}",
                        crate::github::errors(&resp).unwrap_or_else(|| "no login".into())
                    ),
                }
            }
        };
        let kept = cached.filter(|c| c.app == app_key && c.bot.is_some()).and_then(|c| c.bot);
        let bot = match (&app, kept) {
            (None, _) => None,
            (Some(_), Some(bot)) => Some(bot),
            (Some(cfg), None) => match self.github_app_slug(cfg).await {
                Ok(slug) => Some(slug),
                Err(e) => {
                    tracing::warn!("standalone pull requests: the GitHub App's bot login not read: {e:#}");
                    None
                }
            },
        };
        let authors = BoardAuthors { viewer, app: app_key, bot };
        *self.board_authors.lock().unwrap_or_else(|e| e.into_inner()) = Some(authors.clone());
        Ok(authors)
    }

    /// Every pull request a ticket, a worker or any other open link shows, which no standalone row
    /// may stand in for.
    pub(crate) fn claimed_prs(&self) -> Result<HashSet<(String, u64)>> {
        let forges = self.config().forges.clone();
        let mut out: HashSet<(String, u64)> = self.linked_prs()?.into_iter().collect();
        for ln in self.store.links_open()? {
            if let Some(live) = self.live_of(&ln.child) {
                let prs = live["prs"].as_array().into_iter().flatten();
                let urls = prs.chain([&live["pr"]["url"]]).filter_map(Value::as_str);
                out.extend(urls.flat_map(|u| change_refs(u, &forges)).map(|r| (r.key(), r.number)));
            }
            if let Some(p) = &ln.pr {
                out.insert((p.repo.to_ascii_lowercase(), p.number));
                out.extend(p.followups.iter().map(|(r, n)| (r.to_ascii_lowercase(), *n)));
            }
        }
        Ok(out)
    }

    fn standalone_row(&self, c: &OpenChange) -> LoosePr {
        LoosePr {
            repo: c.pr.key(),
            number: c.pr.number,
            url: c.url.clone(),
            thread: String::new(),
            issue: String::new(),
            issue_ref: String::new(),
            issue_node: None,
            issue_seq: None,
            issue_title: None,
            title: Some(c.title.clone()).filter(|t| !t.is_empty()),
            source: LooseSource::Standalone,
            head: None,
            head_at: None,
            at: self.now(),
            ended_at: None,
            repo_id: None,
            recheck: false,
            checked_at: None,
        }
    }

    /// Take onto the board, under Standalone, the open pull requests the board's user or its App
    /// bot opened in a watched repository that no ticket, worker, link or loose row shows. Reads
    /// one owner's repositories a pass, at most 50, in turn, and drops a standalone row once
    /// something else shows its pull request. The read also checks the current name of each
    /// repository a claim or loose row names for that owner,
    /// so a pull request held under a renamed repository's other name is not taken twice, and a
    /// found pull request whose number such a name holds is left for a later pass while that name
    /// stays unread.
    pub(crate) async fn learn_standalone_prs(&self) -> Result<bool> {
        let found = crate::github::owner_read(self.standalone_found()).await;
        if let Ok(read) = &found {
            for c in &read.changes {
                self.record_github_repo_alias(&c.asked, &c.pr.key());
            }
            for (asked, named) in &read.names {
                match named {
                    Named::Is { name: full, .. } => self.record_github_repo_alias(asked, full),
                    Named::Gone => self.forget_github_repo_alias(asked),
                }
            }
        }
        let _g = self.lock.lock().await;
        let held = self.claimed_prs()?;
        let mut added = false;
        let claimed: HashSet<(String, u64)> =
            held.iter().map(|(r, n)| (self.canonical_github_repo(r).to_ascii_lowercase(), *n)).collect();
        let is_claimed =
            |repo: &str, n: u64| claimed.contains(&(self.canonical_github_repo(repo).to_ascii_lowercase(), n));
        let rows = self.store.loose_prs()?;
        let canonical = |repo: &str| self.canonical_github_repo(repo).to_ascii_lowercase();
        let reported: HashSet<(String, u64)> = rows
            .iter()
            .filter(|r| r.source != LooseSource::Standalone && r.ended_at.is_none())
            .map(|r| (canonical(&r.repo), r.number))
            .collect();
        for row in rows.iter().filter(|r| r.source == LooseSource::Standalone) {
            let shown = is_claimed(&row.repo, row.number) || reported.contains(&(canonical(&row.repo), row.number));
            if shown && self.store.loose_pr_drop_standalone(&row.repo, row.number)? {
                added = true;
                self.resolve_loose_cards(&row.repo, row.number, "a ticket or thread shows it now")?;
            }
        }
        let read = match found {
            Ok(read) => read,
            Err(e) if added => {
                self.changed();
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        let open_rows = rows.iter().filter(|r| r.ended_at.is_none()).map(|r| (r.repo.to_ascii_lowercase(), r.number));
        let rivals: Vec<(String, u64)> =
            held.into_iter().chain(open_rows).filter(|(r, _)| r.matches('/').count() == 1).collect();
        let elsewhere = |repo: &str, n: u64| {
            rivals.iter().any(|(r, rn)| {
                *rn == n
                    && *r != repo
                    && (self.canonical_github_repo(r).eq_ignore_ascii_case(repo)
                        || (owner_of(r) == owner_of(repo) && !read.names.contains_key(r)))
            })
        };
        for c in read.changes {
            let (repo, number) = (c.pr.key(), c.pr.number);
            if is_claimed(&repo, number) || elsewhere(&repo, number) {
                continue;
            }
            let mut row = self.standalone_row(&c);
            match self.store.loose_pr_get(&repo, number)? {
                None => {
                    added |=
                        self.store.loose_pr_admit(&row, false, LOOSE_STANDALONE, LOOSE_TOTAL)? == LooseAdmit::Saved;
                }
                Some(o) if o.source != LooseSource::Standalone => {}
                Some(o) if o.ended_at.is_some() => {
                    added |= self.store.loose_pr_reopen(&repo, number, LOOSE_STANDALONE, LOOSE_TOTAL)?;
                }
                Some(o) if o.title != row.title => {
                    row.at = o.at;
                    added |= self.store.loose_pr_admit(&row, true, LOOSE_STANDALONE, LOOSE_TOTAL)? == LooseAdmit::Saved;
                }
                Some(_) => {}
            }
        }
        Ok(added)
    }

    /// The names of `owner`'s repositories that a claim or an open loose row holds a pull request
    /// under, at most 50, whose current names the open pull request read also asks.
    fn standalone_names(&self, owner: &str) -> Result<Vec<String>> {
        let claims = self.claimed_prs()?.into_iter().map(|(r, _)| r);
        let rows = self.store.loose_prs()?.into_iter().filter(|r| r.ended_at.is_none()).map(|r| r.repo);
        let mut out: Vec<String> = Vec::new();
        for repo in claims.chain(rows).map(|r| r.to_ascii_lowercase()) {
            let named = repo.split_once('/').is_some_and(|(o, n)| o == owner && !n.contains('/'));
            if named && !out.contains(&repo) && out.len() < REPO_NAMES_PER_BATCH {
                out.push(repo);
            }
        }
        Ok(out)
    }

    /// The open pull requests the board's own authors opened in one owner's watched repositories,
    /// leaving out any whose canonical name `flow.excludeRepos` names, with the current names of
    /// that owner's held repositories.
    async fn standalone_found(&self) -> Result<OpenRead> {
        let repos = self.watched_repos().await?;
        let mut owners: Vec<(String, Vec<String>)> = Vec::new();
        for repo in repos {
            let Some((owner, _)) = repo.split_once('/') else { continue };
            let owner = owner.to_ascii_lowercase();
            match owners.iter_mut().find(|(o, _)| *o == owner) {
                Some((_, rs)) if !rs.iter().any(|r| r.eq_ignore_ascii_case(&repo)) => rs.push(repo),
                Some(_) => {}
                None => owners.push((owner, vec![repo])),
            }
        }
        let slices: Vec<(&str, &[String])> = owners
            .iter()
            .flat_map(|(o, rs)| rs.chunks(STANDALONE_REPOS_PER_PASS).map(move |c| (o.as_str(), c)))
            .collect();
        if slices.is_empty() {
            return Ok(OpenRead::default());
        }
        let authors = self.board_authors().await?;
        let (owner, repos) = slices[self.standalone_cursor.fetch_add(1, Ordering::Relaxed) % slices.len()];
        let names = self.standalone_names(owner)?;
        let read = self.host.open_changes(repos, &names).await?;
        let excluded = self.config().flow.as_ref().map(|f| f.exclude_repos.clone()).unwrap_or_default();
        let kept = |c: &OpenChange| !excluded.iter().any(|x| x.eq_ignore_ascii_case(&c.pr.key()));
        let changes = read.changes.into_iter().filter(|c| authors.wrote(c.author.as_ref()) && kept(c)).collect();
        Ok(OpenRead { changes, names: read.names })
    }

    pub(crate) fn loose_issue_prs(&self) -> Result<Vec<(LoosePr, Option<State>)>> {
        let checking = self.checking();
        let mut out = Vec::new();
        for row in self.store.loose_prs()?.into_iter().filter(|r| !r.issue_ref.is_empty()) {
            let seen = match checking {
                true => self.store.pr_seen_get(&row.repo, row.number)?.map(|s| s.state),
                false => None,
            };
            let state = match (row.ended_at.is_some(), seen.as_deref()) {
                (false, _) if !checking => Some(State::Open),
                (false, Some("OPEN")) => Some(State::Open),
                (true, Some("MERGED")) => Some(State::Merged),
                (true, Some("CLOSED")) => Some(State::Closed),
                (true, _) => None,
                _ => continue,
            };
            out.push((row, state));
        }
        Ok(out)
    }

    pub(crate) fn loose_prs_view(&self) -> Result<Vec<Value>> {
        let forges = self.config().forges.clone();
        let reports = self.store.reports_with_seq()?;
        let checking = self.checking();
        let tickets = self.store.children(BOARD, true)?;
        let mut out = Vec::new();
        for row in self.store.loose_prs()?.into_iter().filter(|r| r.ended_at.is_none()) {
            let row = row.route(&reports).row;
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
            let reported = reports.iter().map(|(_, i)| i).find(|i| i.thread == row.thread);
            let live = self.live_of(&row.thread).unwrap_or(Value::Null);
            let link = live["link"].as_str().map(String::from).or_else(|| reported.and_then(|i| i.thread_link.clone()));
            let title =
                live["title"].as_str().map(String::from).or_else(|| reported.and_then(|i| i.thread_title.clone()));
            let named = |s: &str| Some(s.to_string()).filter(|s| !s.is_empty());
            v["thread"] = json!(named(&row.thread));
            v["ticketThread"] = json!(row.ticket(&tickets));
            v["threadLink"] = json!(link);
            v["threadTitle"] = json!(title);
            v["issue"] = json!(named(&row.issue));
            v["issueRef"] = json!(named(&row.issue_ref));
            v["issueTitle"] = json!(row.issue_title);
            v["title"] = json!(row.title);
            v["source"] = json!(row.source);
            v["at"] = json!(row.at);
            out.push(v);
        }
        Ok(out)
    }
}

fn owner_of(repo: &str) -> &str {
    repo.split_once('/').map_or(repo, |(o, _)| o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn author(login: &str, bot: bool) -> Option<Author> {
        Some(Author { login: login.into(), bot })
    }

    #[test]
    fn conflicting_repository_ids_defer_both_claim_and_release() {
        let named = |id: &str| Named::Is { name: "new/widgets".into(), id: id.into() };
        let names = [("old/widgets".into(), named("original")), ("new/widgets".into(), named("replacement"))];
        let links = HashSet::from(["new/widgets".into()]);
        for shown in [Some(&links), None] {
            assert_eq!(closing_claim("original", shown, &names), ClaimState::Unknown);
        }
        assert_eq!(closing_claim("original", Some(&links), &[]), ClaimState::Unknown);
        let partial = [("elsewhere/widgets".into(), named("replacement"))];
        assert_eq!(closing_claim("original", Some(&links), &partial), ClaimState::Unknown);
    }

    #[test]
    fn the_board_wrote_its_users_and_its_app_bots_prs_and_no_others() {
        let authors =
            BoardAuthors { viewer: "Paul".into(), app: Some("1@api".into()), bot: Some("acme-agents".into()) };
        assert!(authors.wrote(author("paul", false).as_ref()));
        assert!(authors.wrote(author("Acme-Agents", true).as_ref()));
        assert!(!authors.wrote(author("acme-agents", false).as_ref()), "a user named like the bot is not the bot");
        assert!(!authors.wrote(author("paul", true).as_ref()), "a bot named like the user is not the user");
        assert!(!authors.wrote(author("someone", false).as_ref()));
        assert!(!authors.wrote(None), "a deleted author is nobody's");
        let no_app = BoardAuthors { bot: None, app: None, ..authors };
        assert!(!no_app.wrote(author("acme-agents", true).as_ref()));
    }
}
