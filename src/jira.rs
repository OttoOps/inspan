pub use inspan_core::jira::*;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use jiff::Timestamp;

use crate::jira_connector::Asker;
use crate::wf::Wf;

static READS: AtomicU64 = AtomicU64::new(0);

impl Wf {
    pub fn set_jira(&self, jira: Arc<dyn Jira>) {
        *self.jira.lock().unwrap() = jira;
    }

    pub async fn read_jira(&self, raw: &str) -> Result<JiraRead> {
        self.read_jira_for(raw, None).await
    }

    pub async fn read_jira_for(&self, raw: &str, asker: Option<Asker<'_>>) -> Result<JiraRead> {
        let seq = READS.fetch_add(1, Ordering::Relaxed);
        let mut seen = self.config.subscribe();
        let config = seen.borrow_and_update().clone();
        let target = match resolve(raw, &config.trackers)? {
            Resolved::Found(target) => target,
            Resolved::Unmapped { key, detail } => return Ok(JiraRead::unmapped(key, detail)),
        };
        let jira = self.jira.lock().unwrap().clone();
        let site = &target.id.site;
        let signed = match sign_in(&*jira, &config.trackers, site).await {
            Signing::Signed(signed) => signed,
            Signing::NoAccess(detail) => return self.no_jira_access(&target, detail, asker).await,
            Signing::Elsewhere(detail) => {
                self.forget_jira(&target.id)?;
                return Ok(target.inaccessible(Reason::WrongSite, detail));
            }
        };
        let (config_path, snapshot) = (&signed.config, &signed.snapshot);
        let to = signed.access(site);
        let bound = Bound::To(snapshot.clone());
        let via = format!("{}\0{}\0{:x}", to.cli, config_path.display(), fingerprint(&snapshot.text));
        let fetched = jira.view(to, &target.id.key, snapshot).await;
        if fetched == Fetched::Failed(NO_TOKEN) {
            let detail = format!("the Jira CLI for {site} failed: {NO_TOKEN}");
            return self.no_jira_access(&target, detail, asker).await;
        }
        self.forget_jira_unless(&target.id, &via);
        let rebound = jira.bind(to).await;
        let reloads = self.config_lock.lock().await;
        let settled = rebound == bound && !seen.has_changed().unwrap_or(true);
        if settled {
            self.forget_connector(JiraKind::Read, &target.id)?;
        }
        drop(reloads);
        let read = self.judge_jira(&target, Via::Cli, settled.then_some((via.as_str(), seq)), fetched);
        if !settled {
            self.forget_jira_before(&target.id, seq);
        }
        Ok(read)
    }

    pub(crate) fn judge_jira(&self, target: &Target, by: Via, via: Option<(&str, u64)>, fetched: Fetched) -> JiraRead {
        let now = self.clock.now();
        let (site, key) = (&target.id.site, &target.id.key);
        match fetched {
            Fetched::Issue(issue) => match issue["key"].as_str() {
                None => self.jira_unreachable(
                    target,
                    via.map(|(via, _)| via),
                    format!("the answer for {key} named no issue key"),
                    now,
                ),
                Some(answered) if !answered.eq_ignore_ascii_case(key) => {
                    self.drop_cached(&target.id);
                    let detail = format!("{site} answered {key} as {answered}; read {answered} by its own key");
                    target.inaccessible(Reason::Moved, detail)
                }
                Some(_) => match answered_site(&issue) {
                    from if by == Via::Connector || from.as_deref() == Some(site.as_str()) => {
                        let (ticket, gaps) = shape(&issue, target.base());
                        if let Some((via, seq)) = via {
                            self.remember_jira(&target.id, via, seq, &ticket, &gaps, now);
                        }
                        target.fresh(ticket, gaps, now)
                    }
                    from => {
                        self.drop_cached(&target.id);
                        let from = from.unwrap_or_else(|| "an answer that names no site".into());
                        let detail = format!(
                            "the CLI for {site} answered from {from}; point trackers.sites.{site} at a CLI config for {site}"
                        );
                        target.inaccessible(Reason::WrongSite, detail)
                    }
                },
            },
            Fetched::Status(code @ (401 | 403)) => {
                self.drop_cached(&target.id);
                let detail = format!("{} may not read {key} on {site} (HTTP {code})", by.account());
                target.inaccessible(Reason::Denied, detail)
            }
            Fetched::Status(404) => {
                self.drop_cached(&target.id);
                let detail = format!("{site} has no {key}, or {} cannot see it (HTTP 404)", by.account());
                target.inaccessible(Reason::Missing, detail)
            }
            Fetched::Cut => target.cut(),
            Fetched::Status(code) => {
                self.jira_unreachable(target, via.map(|(via, _)| via), format!("Jira answered HTTP {code}"), now)
            }
            Fetched::Failed(why) => {
                self.jira_unreachable(target, via.map(|(via, _)| via), format!("{}: {why}", by.failed()), now)
            }
            Fetched::Page(_) => self.jira_unreachable(
                target,
                via.map(|(via, _)| via),
                format!("{}: it answered a list of issues, not {key}", by.failed()),
                now,
            ),
            Fetched::NotRun(why) => self.jira_unreachable(target, via.map(|(via, _)| via), why, now),
        }
    }

    fn jira_unreachable(&self, target: &Target, via: Option<&str>, detail: String, now: Timestamp) -> JiraRead {
        let cached = self.jira_reads.lock().unwrap().get(&target.id).filter(|c| Some(c.via.as_str()) == via).cloned();
        match cached {
            Some(cached) => target.stale(cached, detail, now),
            None => target.inaccessible(Reason::Unreachable, detail),
        }
    }

    fn remember_jira(&self, id: &JiraRef, via: &str, seq: u64, ticket: &Ticket, gaps: &[Gap], at: Timestamp) {
        let mut reads = self.jira_reads.lock().unwrap();
        let cached = Cached { via: via.to_string(), seq, ticket: ticket.clone(), gaps: gaps.to_vec(), at };
        reads.insert(id.clone(), cached);
        while reads.len() > MAX_CACHED {
            let Some(oldest) = reads.iter().min_by_key(|(_, c)| c.at).map(|(k, _)| k.clone()) else { break };
            reads.remove(&oldest);
        }
    }

    pub(crate) fn drop_cached(&self, id: &JiraRef) {
        self.jira_reads.lock().unwrap().remove(id);
    }

    pub(crate) fn forget_jira(&self, id: &JiraRef) -> Result<()> {
        self.drop_cached(id);
        self.forget_connector(JiraKind::Read, id)
    }

    pub(crate) fn forget_connector(&self, kind: JiraKind, id: &JiraRef) -> Result<()> {
        self.store.jira_request_drop_for(kind, &id.site, &id.key)?;
        self.store.jira_answer_drop(kind, &id.site, &id.key)
    }

    pub(crate) fn forget_jira_unless(&self, id: &JiraRef, via: &str) {
        let mut reads = self.jira_reads.lock().unwrap();
        if reads.get(id).is_some_and(|c| c.via != via) {
            reads.remove(id);
        }
    }

    fn forget_jira_before(&self, id: &JiraRef, seq: u64) {
        let mut reads = self.jira_reads.lock().unwrap();
        if reads.get(id).is_some_and(|c| c.seq < seq) {
            reads.remove(id);
        }
    }
}
