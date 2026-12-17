use std::time::Duration;

use anyhow::Result;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{Tracker, jira_site, parse_launch_issue};
use crate::jira::{Fetched, Gap, JiraRead, JiraRef, MAX_CACHED, Reason, Target, Verdict, Via, answered_site};
use crate::store::{JiraApplied, JiraAsk, JiraOpened, JiraRequest, OutboxItem};
use crate::wf::{WATCHER, Wf, header};

pub const CONNECTOR: &str = "connector";
pub const ATLASSIAN_GATEWAY: &str = "api.atlassian.com/ex/jira/";
pub const MAX_ANSWER: usize = 1 << 20;
pub const MAX_PENDING: usize = MAX_CACHED;
pub const ANSWER_FRESH: Duration = Duration::from_secs(5 * 60);
const TRUNCATABLE: [(&str, &str); 6] = [
    ("summary", "summary"),
    ("description", "description"),
    ("status", "status"),
    ("parent", "parent"),
    ("subtasks", "subtasks"),
    ("issuelinks", "links"),
];

#[derive(Serialize, Deserialize)]
struct Answer {
    read: JiraRead,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    good: Option<JiraRead>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct AnswerArgs {
    request: String,
    #[serde(rename = "ref")]
    reference: String,
    site: String,
    issue: Option<Value>,
    truncated: Option<Vec<String>>,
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

fn cloud_site(site: &str) -> bool {
    site.ends_with(".atlassian.net") && !site.contains(['/', ':'])
}

fn self_elsewhere(issue: &Value, site: &str) -> Option<String> {
    if issue.get("self").is_none_or(Value::is_null) {
        return None;
    }
    match answered_site(issue) {
        Some(from) if from == site => None,
        Some(from) if from.starts_with(ATLASSIAN_GATEWAY) && cloud_site(site) => None,
        Some(from) if from.starts_with(ATLASSIAN_GATEWAY) => {
            Some(format!("the issue's self link is Atlassian's cloud API gateway, and {site} is not a Jira Cloud site"))
        }
        Some(from) => Some(format!("the issue's self link names {from}, not {site}")),
        None => {
            Some(format!("the issue's self link names no Jira REST issue URL, so it can't show the issue is on {site}"))
        }
    }
}

fn self_other_issue(issue: &Value) -> Option<String> {
    let link = reqwest::Url::parse(issue["self"].as_str()?).ok()?;
    let named = link.path_segments()?.rfind(|p| !p.is_empty())?;
    let key = issue["key"].as_str()?;
    let id = issue["id"].as_str();
    let same = named.eq_ignore_ascii_case(key) || id == Some(named);
    (!same).then(|| match id {
        Some(_) => format!("the issue's self link names issue {named:?}, not {key} or its id"),
        None => {
            format!("the issue's self link names issue {named:?}, not {key}; pass the issue's id with its self link")
        }
    })
}

fn truncated_gaps(names: &[String]) -> Result<Vec<Gap>, String> {
    if names.len() > TRUNCATABLE.len() {
        return Err(format!("truncated names {} fields; name each of at most {} once", names.len(), TRUNCATABLE.len()));
    }
    names
        .iter()
        .map(|name| match TRUNCATABLE.iter().find(|(given, _)| given == name) {
            Some((_, field)) => Ok(Gap::truncated(field)),
            None => Err(format!(
                "truncated names {name:?}; name only summary, description, status, parent, subtasks or issuelinks"
            )),
        })
        .collect()
}

fn mark_truncated(mut read: JiraRead, gaps: Vec<Gap>) -> JiraRead {
    if gaps.is_empty() || !matches!(read.verdict, Verdict::Complete | Verdict::Partial) {
        return read;
    }
    for gap in gaps {
        if !read.gaps.contains(&gap) {
            read.gaps.push(gap);
        }
    }
    read.verdict = Verdict::Partial;
    read
}

fn stale_from(good: JiraRead, reason: Reason, detail: String, now: Timestamp) -> JiraRead {
    let age = good.fetched_at.as_deref().and_then(|t| t.parse::<Timestamp>().ok()).map(|at| age_secs(at, now));
    JiraRead {
        verdict: Verdict::Stale,
        reason: Some(reason),
        detail: Some(detail),
        age_secs: age,
        request: None,
        ..good
    }
}

fn age_secs(at: Timestamp, now: Timestamp) -> u64 {
    now.duration_since(at).as_secs().max(0) as u64
}

fn served(read: JiraRead, now: Timestamp) -> JiraRead {
    match read.verdict {
        Verdict::Stale => {
            let age = read.fetched_at.as_deref().and_then(|t| t.parse::<Timestamp>().ok()).map(|at| age_secs(at, now));
            JiraRead { age_secs: age, ..read }
        }
        _ => read,
    }
}

fn ask_text(req: &JiraRequest, again: bool) -> String {
    let lead = if again { "inspan restarted, and this Jira read request still waits on you. " } else { "" };
    format!(
        "{lead}Jira read request {id}: the service can't read {key} on {site}. Read {url} through your approved \
         Jira connector, then answer in execute:\n\
         async () => wf.jira.answer({{ request: \"{id}\", ref: \"{url}\", site: \"{site}\", issue: <Jira's REST answer for {key}> }})\n\
         Pass id, key, self and the fields summary, description, status, parent, subtasks and issuelinks, at most 1 MiB \
         as JSON, and list in truncated any of those fields the connector cut short or paged. In place of issue, \
         answer httpStatus 401, 403 or 404 when Jira refuses it, error \"noConnector\" when you have no approved Jira \
         connector for {site}, or error \"failed\" when the connector fails. Keep tokens and credentials out of the \
         answer.",
        id = req.id,
        key = req.key,
        site = req.site,
        url = req.url,
    )
}

impl Wf {
    pub(crate) async fn no_jira_access(&self, target: &Target, why: String, asker: Option<&str>) -> Result<JiraRead> {
        self.forget_jira_unless(&target.id, CONNECTOR);
        let now = self.clock.now();
        let fresh_after = now.as_millisecond() - ANSWER_FRESH.as_millis() as i64;
        let stored = self.stored_answer(&target.id)?;
        if let Some((at, answer)) = &stored
            && *at > fresh_after
        {
            return Ok(served(answer.read.clone(), now));
        }
        let Some(thread) = asker else { return Ok(target.inaccessible(Reason::NoAccess, why)) };
        let Some(binding) = self.open_binding(thread)? else {
            let detail = format!("{why}; {thread} has no open link, so no agent was asked to read it");
            return Ok(target.inaccessible(Reason::NoAccess, detail));
        };
        let at = self.now();
        let ask = JiraAsk {
            site: &target.id.site,
            key: &target.id.key,
            url: &target.url,
            thread,
            binding,
            at: at.as_str(),
            sent_at: now.as_millisecond(),
            answered_after: fresh_after,
        };
        let mut opened = self.store.jira_request_open(&ask, MAX_PENDING)?;
        if let JiraOpened::Open(req) = &opened
            && !self.still_asked(req)?
        {
            self.store.jira_request_drop(&req.id)?;
            opened = self.store.jira_request_open(&ask, MAX_PENDING)?;
        }
        let req = match opened {
            JiraOpened::Answered(raw) => return Ok(served(serde_json::from_str::<Answer>(&raw)?.read, now)),
            JiraOpened::Open(req) => req,
            JiraOpened::New(req) => {
                if !self.ask_jira(&req).await? {
                    let detail =
                        format!("{why}; {thread}'s link closed, or its request was dropped, before it was asked");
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
        let read = match stored.and_then(|(_, answer)| answer.good) {
            Some(good) => stale_from(good, Reason::Requested, detail, now),
            None => target.inaccessible(Reason::Requested, detail),
        };
        Ok(JiraRead { request: Some(req.id), ..read })
    }

    fn stored_answer(&self, id: &JiraRef) -> Result<Option<(i64, Answer)>> {
        let Some((at, raw)) = self.store.jira_answer_get(&id.site, &id.key)? else { return Ok(None) };
        Ok(Some((at, serde_json::from_str(&raw)?)))
    }

    fn open_binding(&self, thread: &str) -> Result<Option<i64>> {
        Ok(self.store.link_get(thread)?.filter(|l| !l.closed).map(|l| l.binding))
    }

    fn still_asked(&self, req: &JiraRequest) -> Result<bool> {
        Ok(self.open_binding(&req.thread)? == Some(req.binding))
    }

    fn queue_jira_wake(&self, req: &JiraRequest, again: bool) -> Result<Option<String>> {
        let body = ask_text(req, again);
        let handle = self.store.msg_new(WATCHER, &req.thread, "reply", &body, &self.now())?;
        let text = format!("{}\n{body}", header("reply", WATCHER, &handle, None));
        let wake = OutboxItem {
            id: 0,
            to: req.thread.clone(),
            text,
            handle: handle.clone(),
            queued: self.now(),
            allow_closed: false,
        };
        let at = self.clock.now().as_millisecond();
        let queued = self.store.jira_request_queue(&req.id, req.handle.as_deref(), &wake, at)?;
        Ok(queued.then_some(handle))
    }

    async fn ask_jira(&self, req: &JiraRequest) -> Result<bool> {
        let delivered = async {
            let Some(handle) = self.queue_jira_wake(req, false)? else {
                return anyhow::Ok(self.store.jira_request_get(&req.id)?.is_some());
            };
            anyhow::Ok(self.deliver_queued(&req.thread, &handle).await?["delivery"] != "noted")
        };
        match delivered.await {
            Ok(true) => Ok(true),
            Ok(false) => {
                self.store.jira_request_drop(&req.id)?;
                Ok(false)
            }
            Err(e) => {
                self.store.jira_request_drop(&req.id)?;
                Err(e)
            }
        }
    }

    pub(crate) fn resend_jira_requests(&self, actions: &mut Vec<String>) -> Result<()> {
        let started = self.started.as_millisecond();
        for req in self.store.jira_requests()? {
            if !self.still_asked(&req)? {
                self.store.jira_request_drop(&req.id)?;
                actions.push(format!("dropped Jira read request {}: {}'s link closed or rejoined", req.id, req.thread));
                continue;
            }
            if req.sent_at >= started {
                continue;
            }
            let now = self.clock.now().as_millisecond();
            if let Some(handle) = &req.handle
                && self.store.jira_request_sent(&req.id, handle, now)?
            {
                continue;
            }
            if self.queue_jira_wake(&req, true)?.is_some() {
                actions.push(format!("re-sent Jira read request {} to {}", req.id, req.thread));
            }
        }
        Ok(())
    }

    pub(crate) async fn jira_answer(&self, me: &str, a: AnswerArgs) -> Result<Value> {
        let id = a.request.as_str();
        let given = [a.issue.is_some(), a.http_status.is_some(), a.error.is_some()];
        if given.iter().filter(|g| **g).count() != 1 {
            return Ok(refused(id, "malformed", "give exactly one of issue, httpStatus or error".into()));
        }
        if a.truncated.is_some() && a.issue.is_none() {
            return Ok(refused(id, "malformed", "truncated goes only with issue".into()));
        }
        let cut = match truncated_gaps(a.truncated.as_deref().unwrap_or_default()) {
            Ok(cut) => cut,
            Err(detail) => return Ok(refused(id, "malformed", detail)),
        };
        if let Some(issue) = &a.issue {
            let size = serde_json::to_vec(issue)?.len();
            if size > MAX_ANSWER {
                let detail = format!(
                    "the issue is {size} bytes as JSON, over the {MAX_ANSWER}-byte bound; pass only id, key, self and the fields summary, description, status, parent, subtasks and issuelinks"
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
        if !self.still_asked(&req)? {
            self.store.jira_request_drop(id)?;
            let detail = format!(
                "request {id} was asked before this thread's link closed or rejoined, so it was dropped; the next read asks again"
            );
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
        if let Some(why) = a.issue.as_ref().and_then(|issue| self_elsewhere(issue, &req.site)) {
            return Ok(refused(id, "wrongSite", format!("request {id} is for site {}, and {why}", req.site)));
        }
        if let Some(why) = a.issue.as_ref().and_then(self_other_issue) {
            return Ok(refused(id, "wrongRef", format!("request {id} is for {}, and {why}", req.key)));
        }
        let target = Target { id: JiraRef { site: req.site.clone(), key: req.key.clone() }, url: req.url.clone() };
        let prior = self.stored_answer(&target.id)?.and_then(|(_, answer)| answer.good);
        let fetched = match (a.issue, a.http_status, a.error) {
            (Some(issue), ..) => Some(Fetched::Issue(issue)),
            (_, Some(code), _) => Some(Fetched::Status(code)),
            (.., Some(ConnectorError::Failed)) => Some(Fetched::NotRun("the agent's Jira connector failed".into())),
            _ => None,
        };
        let now = self.clock.now();
        let read = match fetched {
            Some(fetched) => mark_truncated(self.judge_jira(&target, Via::Connector, None, fetched), cut),
            None => {
                let label = self.store.link_get(me)?.map_or_else(|| me.to_string(), |l| l.label);
                let detail = format!("{label} has no approved Jira connector for {}", req.site);
                target.inaccessible(Reason::NoAccess, detail)
            }
        };
        let unreachable = read.reason == Some(Reason::Unreachable);
        let read = match (&prior, unreachable) {
            (Some(good), true) => stale_from(good.clone(), Reason::Unreachable, read.detail.unwrap_or_default(), now),
            _ => read,
        };
        let good = match read.verdict {
            Verdict::Complete | Verdict::Partial => Some(read.clone()),
            _ if unreachable => prior,
            _ => None,
        };
        let stored = serde_json::to_string(&Answer { read: read.clone(), good })?;
        match self.store.jira_answer_apply(id, now.as_millisecond(), &stored, MAX_CACHED)? {
            JiraApplied::Taken => Ok(json!({"status": "accepted", "request": id, "read": read})),
            JiraApplied::Gone => {
                let detail = format!("request {id} was answered or dropped while this answer was checked");
                Ok(refused(id, "unknownRequest", detail))
            }
            JiraApplied::Unbound => {
                let detail = format!(
                    "this thread's link closed or rejoined while the answer to {id} was checked, so it was dropped; the next read asks again"
                );
                Ok(refused(id, "notAsked", detail))
            }
        }
    }
}
