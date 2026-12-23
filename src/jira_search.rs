use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::board::{Tracker, jira_origin, jira_site, parse_launch_issue};
use crate::clock::iso;
use crate::config::Config;
use crate::jira::{
    Bound, Fetched, Gap, JiraRef, MAX_RELATED, NO_TOKEN, Reason, Related, Signing, Target, Verdict, Via, answered_site,
    browse_url, jira_key, related, sign_in,
};
use crate::jira_connector::Asker;
use crate::jira_upstream::{Bridge, UPSTREAM_PAGE};
use crate::store::JiraKind;
use crate::wf::Wf;

pub const SEARCH_PAGE: usize = 100;
pub const MAX_SEARCH_PAGES: usize = 5;
pub const MAX_CANDIDATES: usize = MAX_RELATED;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlinks {
    pub project: String,
    pub key: String,
}

impl Backlinks {
    pub fn of(key: &str) -> Option<Backlinks> {
        let issue = parse_launch_issue(key).filter(|i| i.tracker == Tracker::Jira && i.host.is_none())?;
        (issue.key == key).then_some(Backlinks { project: issue.scope, key: issue.key })
    }

    pub fn filter(&self) -> String {
        format!(r#"project = "{}" AND description ~ "\"{}\"""#, self.project, self.key)
    }

    pub fn jql(&self) -> String {
        format!("{} ORDER BY key ASC", self.filter())
    }

    pub fn filter_after(&self, after: Option<&str>) -> Option<String> {
        let Some(after) = after else { return Some(self.filter()) };
        let bound = Backlinks::of(after).filter(|b| b.project == self.project)?;
        Some(format!(r#"{} AND key > "{}""#, self.filter(), bound.key))
    }

    fn last_of(&self, issues: &[Value]) -> Option<String> {
        issues
            .iter()
            .rev()
            .filter_map(|i| i.get("key").and_then(Value::as_str).and_then(jira_key))
            .find(|k| Backlinks::of(k).is_some_and(|b| b.project == self.project))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraSearch {
    pub site: String,
    pub key: String,
    pub url: String,
    pub project: String,
    pub jql: String,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<Gap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age_secs: Option<u64>,
    #[serde(default)]
    pub candidates: Vec<Related>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
}

impl JiraSearch {
    pub fn complete(&self) -> bool {
        self.verdict == Verdict::Complete
    }
}

pub(crate) struct Scope {
    pub(crate) target: Target,
    pub(crate) query: Backlinks,
}

impl Scope {
    pub(crate) fn of(map: &JiraRef) -> Result<Scope> {
        let origin = jira_site(&map.site)
            .filter(|site| *site == map.site)
            .and_then(|site| jira_origin(&site))
            .ok_or_else(|| anyhow!("{:?} is not a Jira site as resolve gives it", map.site))?;
        let query = Backlinks::of(&map.key).ok_or_else(|| anyhow!("{:?} is not a Jira issue key", map.key))?;
        Ok(Scope { target: Target { id: map.clone(), url: browse_url(&origin, &map.key) }, query })
    }

    fn search(&self, verdict: Verdict) -> JiraSearch {
        JiraSearch {
            site: self.target.id.site.clone(),
            key: self.target.id.key.clone(),
            url: self.target.url.clone(),
            project: self.query.project.clone(),
            jql: self.query.jql(),
            verdict,
            reason: None,
            detail: None,
            gaps: Vec::new(),
            fetched_at: None,
            age_secs: None,
            candidates: Vec::new(),
            request: None,
        }
    }

    pub(crate) fn inaccessible(&self, reason: Reason, detail: String) -> JiraSearch {
        JiraSearch { reason: Some(reason), detail: Some(detail), ..self.search(Verdict::Inaccessible) }
    }

    pub(crate) fn refused(&self, by: Via, fetched: Fetched) -> (Reason, String) {
        let (site, project) = (&self.target.id.site, &self.query.project);
        match fetched {
            Fetched::Status(code @ (401 | 403)) => {
                (Reason::Denied, format!("{} may not search {project} on {site} (HTTP {code})", by.account()))
            }
            Fetched::Status(code @ (400 | 404)) => (
                Reason::Missing,
                format!("{site} has no project {project}, or {} cannot browse it (HTTP {code})", by.account()),
            ),
            Fetched::Status(code) => (Reason::Unreachable, format!("Jira answered HTTP {code}")),
            Fetched::Failed(why) => (Reason::Unreachable, format!("{}: {why}", by.failed())),
            Fetched::NotRun(why) => (Reason::Unreachable, why),
            Fetched::Issue(_) | Fetched::Page(_) | Fetched::Cut => {
                (Reason::Unreachable, format!("{}: it answered something other than a search", by.failed()))
            }
        }
    }
}

pub(crate) enum End {
    Last,
    Capped,
    Stopped(String),
    Broke(Reason, String),
    Cut,
}

pub(crate) struct Gather<'a> {
    scope: &'a Scope,
    by: Via,
    seen: BTreeSet<String>,
    candidates: Vec<Related>,
    stray: usize,
    pages: usize,
}

impl<'a> Gather<'a> {
    pub(crate) fn new(scope: &'a Scope, by: Via) -> Self {
        Gather { scope, by, seen: BTreeSet::new(), candidates: Vec::new(), stray: 0, pages: 0 }
    }

    pub(crate) fn take(&mut self, issues: &[Value]) -> Result<usize, String> {
        let (site, map) = (&self.scope.target.id.site, &self.scope.target.id.key);
        self.pages += 1;
        let mut fresh = 0;
        for issue in issues {
            let named = issue.get("self").is_some_and(|s| !s.is_null());
            if self.by == Via::Upstream || (self.by == Via::Cli && named) {
                let from = answered_site(issue);
                if from.as_deref() != Some(site.as_str()) {
                    let from = from.unwrap_or_else(|| "a self link that names no Jira REST issue".into());
                    let (reader, other) = self.by.reader();
                    return Err(format!(
                        "{reader} for {site} answered the search from {from}; point trackers.sites.{site} at {other} for {site}"
                    ));
                }
            }
            let key = issue.get("key").and_then(Value::as_str).and_then(jira_key);
            if key.is_some_and(|key| !self.seen.insert(key)) {
                continue;
            }
            fresh += 1;
            let found = related(issue, self.scope.target.base())
                .filter(|r| Backlinks::of(&r.key).is_some_and(|b| b.project == self.scope.query.project));
            let Some(found) = found else {
                self.stray += 1;
                continue;
            };
            if found.key != *map {
                self.candidates.push(found);
            }
        }
        Ok(fresh)
    }

    pub(crate) fn found(&self) -> usize {
        self.candidates.len()
    }

    pub(crate) fn over(&self) -> bool {
        self.candidates.len() > MAX_CANDIDATES
    }

    pub(crate) fn finish(mut self, end: End, now: Timestamp) -> JiraSearch {
        let scope = self.scope;
        let (mut gaps, mut details, mut reason) = (Vec::new(), Vec::new(), None);
        match end {
            End::Last | End::Capped => {}
            End::Stopped(why) => {
                gaps.push(Gap::truncated("candidates"));
                details.push(why);
            }
            End::Broke(why, detail) if self.pages == 0 || why == Reason::Denied => {
                return scope.inaccessible(why, detail);
            }
            End::Broke(why, detail) => {
                reason = Some(why);
                gaps.push(Gap::truncated("candidates"));
                let at = match self.by {
                    Via::Cli | Via::Upstream => format!("on page {}", self.pages + 1),
                    Via::Connector => "on a later page".into(),
                };
                details.push(format!("{detail} {at}"));
            }
            End::Cut => {
                gaps.extend([Gap::truncated("response"), Gap::truncated("candidates")]);
                details.push(format!(
                    "an answer to the search was cut short before it ended; search for {} again",
                    scope.target.id.key
                ));
            }
        }
        if self.over() {
            self.candidates.truncate(MAX_CANDIDATES);
            if !gaps.contains(&Gap::truncated("candidates")) {
                gaps.push(Gap::truncated("candidates"));
            }
            details.push(format!("it found more than {MAX_CANDIDATES} candidates and kept the first {MAX_CANDIDATES}"));
        }
        if self.stray > 0 {
            gaps.push(Gap::absent("candidates"));
            details.push(format!(
                "it left out {} issues it found with no key in project {}",
                self.stray, scope.query.project
            ));
        }
        let verdict = if gaps.is_empty() { Verdict::Complete } else { Verdict::Partial };
        JiraSearch {
            reason,
            detail: (!details.is_empty()).then(|| details.join("; ")),
            gaps,
            fetched_at: Some(iso(now)),
            candidates: self.candidates,
            ..scope.search(verdict)
        }
    }
}

impl Wf {
    pub async fn search_jira_backlinks(&self, map: &JiraRef, asker: Option<Asker<'_>>) -> Result<JiraSearch> {
        let scope = Scope::of(map)?;
        let mut seen = self.config.subscribe();
        let config = seen.borrow_and_update().clone();
        let site = &scope.target.id.site;
        if let Some(bound) = config.trackers.bound(site) {
            return self.search_jira_upstream(&scope, &Bridge::new(self, bound, site), &seen).await;
        }
        let jira = self.jira.lock().unwrap().clone();
        let signed = match sign_in(&*jira, &config.trackers, site).await {
            Signing::Signed(signed) => signed,
            Signing::NoAccess(detail) => return self.no_jira_search_access(&scope, detail, asker).await,
            Signing::Elsewhere(detail) => return Ok(scope.inaccessible(Reason::WrongSite, detail)),
        };
        let to = signed.access(site);
        let mut gather = Gather::new(&scope, Via::Cli);
        let (mut end, mut after) = (None, None);
        for page in 0..MAX_SEARCH_PAGES {
            let fetched = jira.search(to, &scope.query, after.as_deref(), &signed.snapshot).await;
            if page == 0 && fetched == Fetched::Failed(NO_TOKEN) {
                let detail = format!("the Jira CLI for {site} failed: {NO_TOKEN}");
                return self.no_jira_search_access(&scope, detail, asker).await;
            }
            let rebound = jira.bind(to).await;
            let reloads = self.config_lock.lock().await;
            let held = rebound == Bound::To(signed.snapshot.clone()) && !seen.has_changed().unwrap_or(true);
            if page == 0 && held {
                self.forget_connector(JiraKind::Search, &scope.target.id)?;
            }
            drop(reloads);
            let issues = match fetched {
                Fetched::Page(issues) => issues,
                Fetched::Cut => {
                    end = Some(End::Cut);
                    break;
                }
                other => {
                    let (reason, detail) = scope.refused(Via::Cli, other);
                    end = Some(End::Broke(reason, detail));
                    break;
                }
            };
            let fresh = match gather.take(&issues) {
                Ok(fresh) => fresh,
                Err(detail) => return Ok(scope.inaccessible(Reason::WrongSite, detail)),
            };
            if !held {
                end = Some(End::Stopped(format!(
                    "the tracker or Jira CLI config changed during page {}, so it stopped there",
                    page + 1
                )));
                break;
            }
            if issues.is_empty() {
                end = Some(End::Last);
                break;
            }
            if gather.over() {
                end = Some(End::Capped);
                break;
            }
            if fresh == 0 {
                end = Some(End::Stopped(format!(
                    "the CLI answered page {} with only issues it had already sent, so it can't page past them",
                    page + 1
                )));
                break;
            }
            after = scope.query.last_of(&issues);
            if after.is_none() {
                end = Some(End::Stopped(format!(
                    "page {} named no issue in project {}, so it can't page past it",
                    page + 1,
                    scope.query.project
                )));
                break;
            }
        }
        let end = end.unwrap_or_else(|| {
            End::Stopped(format!("it stopped after {MAX_SEARCH_PAGES} pages of up to {SEARCH_PAGE} issues"))
        });
        Ok(gather.finish(end, self.clock.now()))
    }

    async fn search_jira_upstream(
        &self,
        scope: &Scope,
        bridge: &Bridge<'_>,
        seen: &tokio::sync::watch::Receiver<Arc<Config>>,
    ) -> Result<JiraSearch> {
        let map = scope.target.id.key.as_str();
        let mut gather = Gather::new(scope, Via::Upstream);
        let (mut end, mut after, mut found_map) = (None, None, false);
        for page in 0..MAX_SEARCH_PAGES {
            let fetched = bridge.search(&scope.query, after.as_deref()).await;
            let reloads = self.config_lock.lock().await;
            let held = !seen.has_changed().unwrap_or(true);
            if page == 0 && held {
                self.forget_connector(JiraKind::Search, &scope.target.id)?;
            }
            drop(reloads);
            let found = match fetched {
                Ok(found) => found,
                Err(why) => {
                    end = Some(why.why().map_or(End::Cut, |(reason, detail)| End::Broke(reason, detail)));
                    break;
                }
            };
            let fresh = match gather.take(&found.issues) {
                Ok(fresh) => fresh,
                Err(detail) => return Ok(scope.inaccessible(Reason::WrongSite, detail)),
            };
            found_map |= found.issues.iter().any(|issue| issue["key"] == map);
            if !held {
                let why = format!("the tracker config changed during page {}, so it stopped there", page + 1);
                end = Some(End::Stopped(why));
                break;
            }
            if found.last {
                end = Some(if found_map {
                    End::Last
                } else {
                    End::Stopped(format!(
                        "it did not find {map} itself, which it asks for to check that the upstream searches all of project {}",
                        scope.query.project
                    ))
                });
                break;
            }
            if gather.over() {
                end = Some(End::Capped);
                break;
            }
            after = scope.query.last_of(&found.issues).filter(|_| fresh > 0);
            if after.is_none() {
                end = Some(End::Stopped(format!(
                    "the upstream answered page {} with no new issue in project {}, so it can't page past it",
                    page + 1,
                    scope.query.project
                )));
                break;
            }
        }
        let end = end.unwrap_or_else(|| {
            End::Stopped(format!("it stopped after {MAX_SEARCH_PAGES} pages of up to {UPSTREAM_PAGE} issues"))
        });
        Ok(gather.finish(end, self.clock.now()))
    }
}
