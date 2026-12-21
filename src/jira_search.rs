pub use inspan_core::jira_search::*;

use anyhow::Result;

use crate::jira::JiraKind;
use crate::jira::{Bound, Fetched, JiraRef, NO_TOKEN, Reason, Signing, Via, sign_in};
use crate::jira_connector::Asker;
use crate::wf::Wf;

impl Wf {
    pub async fn search_jira_backlinks(&self, map: &JiraRef, asker: Option<Asker<'_>>) -> Result<JiraSearch> {
        let scope = Scope::of(map)?;
        let mut seen = self.config.subscribe();
        let config = seen.borrow_and_update().clone();
        let jira = self.jira.lock().unwrap().clone();
        let site = &scope.target.id.site;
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
}
