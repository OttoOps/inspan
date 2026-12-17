use std::time::Duration;

use anyhow::Result;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::board::{Tracker, jira_site, parse_launch_issue};
use crate::jira::{Fetched, JiraRead, JiraRef, MAX_CACHED, Reason, Target, Verdict, Via, next_read};
use crate::store::{JiraAsk, JiraOpened, JiraRequest};
use crate::wf::{WATCHER, Wf, header};

pub const CONNECTOR: &str = "connector";
pub const ATLASSIAN_GATEWAY: &str = "api.atlassian.com/ex/jira/";
pub const MAX_ANSWER: usize = 1 << 20;
pub const MAX_PENDING: usize = MAX_CACHED;
pub const ANSWER_FRESH: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug)]
pub(crate) struct Answered {
    read: JiraRead,
    at: Timestamp,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct AnswerArgs {
    request: String,
    #[serde(rename = "ref")]
    reference: String,
    site: String,
    issue: Option<Value>,
    http_status: Option<u16>,
    error: Option<ConnectorError>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ConnectorError {
    NoConnector,
    Failed,
}

fn refused(request: &str, reason: &str, detail: String) -> Value {
    json!({"status": "refused", "request": request, "reason": reason, "detail": detail})
}

fn names_ticket(reference: &str, req: &JiraRequest) -> bool {
    let Some(issue) = parse_launch_issue(reference).filter(|i| i.tracker == Tracker::Jira) else { return false };
    let same_key = issue.key.eq_ignore_ascii_case(&req.key);
    match issue.url {
        Some(_) => same_key && issue.site().as_deref() == Some(req.site.as_str()),
        None => same_key,
    }
}

fn ask_text(req: &JiraRequest, again: bool) -> String {
    let lead = if again { "inspan restarted, and this Jira read request still waits on you. " } else { "" };
    format!(
        "{lead}Jira read request {id}: the service can't read {key} on {site}. Read {url} through your approved \
         Jira connector, then answer in execute:\n\
         async () => wf.jira.answer({{ request: \"{id}\", ref: \"{url}\", site: \"{site}\", issue: <Jira's REST answer for {key}> }})\n\
         Pass key, self and the fields summary, description, status, parent, subtasks and issuelinks, at most 1 MiB \
         as JSON. In place of issue, answer httpStatus 401, 403 or 404 when Jira refuses it, error \"noConnector\" \
         when you have no approved Jira connector for {site}, or error \"failed\" when the connector fails. Keep \
         tokens and credentials out of the answer.",
        id = req.id,
        key = req.key,
        site = req.site,
        url = req.url,
    )
}

impl Answered {
    fn served(&self, now: Timestamp) -> JiraRead {
        let mut read = self.read.clone();
        if read.verdict == Verdict::Stale
            && let Some(at) = read.fetched_at.as_deref().and_then(|t| t.parse::<Timestamp>().ok())
        {
            read.age_secs = Some(now.duration_since(at).as_secs().max(0) as u64);
        }
        read
    }
}

impl Wf {
    pub(crate) async fn no_jira_access(&self, target: &Target, why: String, asker: Option<&str>) -> Result<JiraRead> {
        self.forget_jira_unless(&target.id, CONNECTOR);
        let now = self.clock.now();
        if let Some(fresh) = self.fresh_answer(&target.id, now) {
            return Ok(fresh);
        }
        let Some(thread) = asker else { return Ok(target.inaccessible(Reason::NoAccess, why)) };
        if !self.link_open(thread)? {
            let detail = format!("{why}; {thread} has no open link, so no agent was asked to read it");
            return Ok(target.inaccessible(Reason::NoAccess, detail));
        }
        let at = self.now();
        let ask = JiraAsk { site: &target.id.site, key: &target.id.key, url: &target.url, thread, at: at.as_str() };
        let mut opened = self.store.jira_request_open(&ask, MAX_PENDING)?;
        if let JiraOpened::Open(req) = &opened
            && !self.link_open(&req.thread)?
        {
            self.drop_jira_request(&req.id)?;
            opened = self.store.jira_request_open(&ask, MAX_PENDING)?;
        }
        let req = match opened {
            JiraOpened::Open(req) => req,
            JiraOpened::New(req) => {
                if !self.ask_jira(&req).await? {
                    let detail = format!("{why}; {thread}'s link closed before it was asked to read it");
                    return Ok(target.inaccessible(Reason::NoAccess, detail));
                }
                req
            }
            JiraOpened::Full => {
                let detail =
                    format!("{why}; {MAX_PENDING} Jira read requests already wait on agents, so none was asked");
                return Ok(target.inaccessible(Reason::NoAccess, detail));
            }
        };
        let label = self.store.link_get(&req.thread)?.map_or_else(|| req.thread.clone(), |l| l.label);
        let detail =
            format!("{why}; asked {label} to read it through its approved Jira connector (request {})", req.id);
        let read = match self.kept_jira(&target.id, CONNECTOR) {
            Some(kept) => target.stale(kept, Reason::Requested, detail, now),
            None => target.inaccessible(Reason::Requested, detail),
        };
        Ok(JiraRead { request: Some(req.id), ..read })
    }

    fn fresh_answer(&self, id: &JiraRef, now: Timestamp) -> Option<JiraRead> {
        let mut answers = self.jira_answers.lock().unwrap();
        let answered = answers.get(id)?;
        if now.duration_since(answered.at).as_secs() >= ANSWER_FRESH.as_secs() as i64 {
            answers.remove(id);
            return None;
        }
        Some(answered.served(now))
    }

    fn link_open(&self, thread: &str) -> Result<bool> {
        Ok(self.store.link_get(thread)?.is_some_and(|l| !l.closed))
    }

    fn drop_jira_request(&self, id: &str) -> Result<()> {
        self.store.jira_request_take(id)?;
        self.jira_asked.lock().unwrap().remove(id);
        Ok(())
    }

    fn queue_jira_ask(&self, req: &JiraRequest, again: bool) -> Result<(String, String)> {
        let body = ask_text(req, again);
        let handle = self.store.msg_new(WATCHER, &req.thread, "reply", &body, &self.now())?;
        let text = format!("{}\n{body}", header("reply", WATCHER, &handle, None));
        Ok((text, handle))
    }

    async fn ask_jira(&self, req: &JiraRequest) -> Result<bool> {
        let (text, handle) = self.queue_jira_ask(req, false)?;
        let out = self.send_wake(&req.thread, &text, &handle).await?;
        self.jira_asked.lock().unwrap().insert(req.id.clone());
        if out["delivery"] == "noted" {
            self.drop_jira_request(&req.id)?;
            return Ok(false);
        }
        Ok(true)
    }

    pub(crate) fn resend_jira_requests(&self, actions: &mut Vec<String>) -> Result<()> {
        for req in self.store.jira_requests()? {
            if !self.link_open(&req.thread)? {
                self.drop_jira_request(&req.id)?;
                actions.push(format!("dropped Jira read request {}: {}'s link is closed", req.id, req.thread));
                continue;
            }
            if self.jira_asked.lock().unwrap().contains(&req.id) {
                continue;
            }
            let (text, handle) = self.queue_jira_ask(&req, true)?;
            self.store.outbox_push(&req.thread, &text, &handle, &self.now())?;
            self.jira_asked.lock().unwrap().insert(req.id.clone());
            actions.push(format!("re-sent Jira read request {} to {}", req.id, req.thread));
        }
        Ok(())
    }

    pub(crate) async fn jira_answer(&self, me: &str, a: AnswerArgs) -> Result<Value> {
        let id = a.request.as_str();
        let given = [a.issue.is_some(), a.http_status.is_some(), a.error.is_some()];
        if given.iter().filter(|g| **g).count() != 1 {
            return Ok(refused(id, "malformed", "give exactly one of issue, httpStatus or error".into()));
        }
        if let Some(issue) = &a.issue {
            let size = serde_json::to_vec(issue)?.len();
            if size > MAX_ANSWER {
                let detail = format!(
                    "the issue is {size} bytes as JSON, over the {MAX_ANSWER}-byte bound; pass only key, self and the fields summary, description, status, parent, subtasks and issuelinks"
                );
                return Ok(refused(id, "tooLarge", detail));
            }
            if issue["key"].as_str().is_none() {
                return Ok(refused(id, "malformed", "issue must be Jira's REST answer, an object with its key".into()));
            }
        }
        if let Some(code) = a.http_status
            && !(100..600).contains(&code)
        {
            return Ok(refused(id, "malformed", format!("httpStatus {code} is not an HTTP status")));
        }
        let Some(req) = self.store.jira_request_get(id)? else {
            let detail =
                format!("no Jira read request {id} waits on an answer; it was answered or dropped, or never made");
            return Ok(refused(id, "unknownRequest", detail));
        };
        if req.thread != me {
            let detail =
                format!("request {id} asked {}, not this thread, so only {} can answer it", req.thread, req.thread);
            return Ok(refused(id, "notAsked", detail));
        }
        if jira_site(&a.site).as_deref() != Some(req.site.as_str()) {
            let detail = format!("request {id} is for site {}, not {:?}", req.site, a.site);
            return Ok(refused(id, "wrongSite", detail));
        }
        if !names_ticket(&a.reference, &req) {
            let detail = format!("request {id} is for {} ({}), not {:?}", req.key, req.url, a.reference);
            return Ok(refused(id, "wrongRef", detail));
        }
        if self.store.jira_request_take(id)?.is_none() {
            let detail = format!("request {id} was answered while this answer was checked");
            return Ok(refused(id, "unknownRequest", detail));
        }
        self.jira_asked.lock().unwrap().remove(id);
        let target = Target { id: JiraRef { site: req.site.clone(), key: req.key.clone() }, url: req.url.clone() };
        let fetched = match (a.issue, a.http_status, a.error) {
            (Some(issue), ..) => Some(Fetched::Issue(issue)),
            (_, Some(code), _) => Some(Fetched::Status(code)),
            (.., Some(ConnectorError::Failed)) => Some(Fetched::NotRun("the agent's Jira connector failed".into())),
            _ => None,
        };
        let read = match fetched {
            Some(fetched) => self.judge_jira(&target, Via::Connector, Some((CONNECTOR, next_read())), fetched),
            None => {
                self.forget_jira(&target.id);
                let label = self.store.link_get(me)?.map_or_else(|| me.to_string(), |l| l.label);
                let detail = format!("{label} has no approved Jira connector for {}", req.site);
                target.inaccessible(Reason::NoAccess, detail)
            }
        };
        self.keep_answer(&target.id, &read);
        Ok(json!({"status": "accepted", "request": id, "read": read}))
    }

    fn keep_answer(&self, id: &JiraRef, read: &JiraRead) {
        let at = self.clock.now();
        let mut answers = self.jira_answers.lock().unwrap();
        answers.insert(id.clone(), Answered { read: read.clone(), at });
        while answers.len() > MAX_CACHED {
            let Some(oldest) = answers.iter().min_by_key(|(_, a)| a.at).map(|(k, _)| k.clone()) else { break };
            answers.remove(&oldest);
        }
    }
}
