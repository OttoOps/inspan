use std::collections::HashSet;
use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::board::{BOARD, compact_pr, parse_github_issue_only, pr_list, pr_open, with_verdict};
use crate::codehost::{Author, ChangeRef, Named, OpenChange, OpenRead};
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
pub(crate) const LOOSE_STANDALONE: usize = 50;
const STANDALONE_REPOS_PER_PASS: usize = 50;
const STANDALONE_NAMES_PER_PASS: usize = 50;

/// The logins whose pull requests count as the board's own: the user `gh` runs as, and the bot of
/// the GitHub App inspan routes agent traffic through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoardAuthors {
    pub viewer: String,
    pub app: Option<String>,
    pub bot: Option<String>,
}

impl BoardAuthors {
    fn wrote(&self, author: Option<&Author>) -> bool {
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
            title: None,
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

    /// The logins the board's own pull requests carry, read once and kept: the viewer of the
    /// service's own `gh` login, and the bot login of the configured GitHub App, read again only
    /// when the App's config changes or an earlier read failed.
    async fn board_authors(&self) -> Result<BoardAuthors> {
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
            (Some(cfg), None) => {
                let read =
                    match crate::github_app::GithubApp::new(cfg, crate::github_app::GithubApp::default_cache_path()) {
                        Ok(gh) => gh.slug(jiff::Timestamp::now()).await,
                        Err(e) => Err(e),
                    };
                match read {
                    Ok(slug) => Some(slug),
                    Err(e) => {
                        tracing::warn!("standalone pull requests: the GitHub App's bot login not read: {e:#}");
                        None
                    }
                }
            }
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
            issue_title: None,
            title: Some(c.title.clone()).filter(|t| !t.is_empty()),
            source: LooseSource::Standalone,
            head: None,
            head_at: None,
            at: self.now(),
            ended_at: None,
            recheck: false,
            checked_at: None,
        }
    }

    /// Take onto the board, under Standalone, the open pull requests the board's user or its App
    /// bot opened in a watched repository that no ticket, worker, link or loose row shows. Reads
    /// one owner's repositories a pass, at most 50, in turn, so one query keeps that owner's
    /// credentials, and drops a standalone row once something else shows its pull request. The same
    /// query reads the current name of each of that owner's repositories a claim or loose row names,
    /// so a pull request held under a renamed repository's other name is not taken twice, and a
    /// found pull request whose number such a name holds is left for a later pass while that name
    /// stays unread.
    pub(crate) async fn learn_standalone_prs(&self) -> Result<bool> {
        let found = self.standalone_found().await;
        if let Ok(read) = &found {
            for c in &read.changes {
                self.record_github_repo_alias(&c.asked, &c.pr.key());
            }
            for (asked, named) in &read.names {
                match named {
                    Named::Is(full) => self.record_github_repo_alias(asked, full),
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
            if named && !out.contains(&repo) && out.len() < STANDALONE_NAMES_PER_PASS {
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
            let named = |s: &str| Some(s.to_string()).filter(|s| !s.is_empty());
            v["thread"] = json!(named(&row.thread));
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
