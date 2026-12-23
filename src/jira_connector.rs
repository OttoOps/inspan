use std::time::Duration;

use anyhow::Result;
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{Tracker, jira_site, parse_launch_issue};
use crate::jira::cloud_id;
use crate::jira::{Fetched, Gap, JiraRead, JiraRef, MAX_CACHED, Reason, Target, Verdict, Via, answered_site, jira_key};
use crate::jira_search::{Backlinks, End, Gather, JiraSearch, MAX_CANDIDATES, MAX_SEARCH_PAGES, Scope};
use crate::store::{JiraApplied, JiraAsk, JiraKind, JiraOpened, JiraRequest, OutboxItem, Stamp};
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

const ANSWER_SHAPE: u32 = 2;
const CLOUD_BOUND_SHAPE: u32 = 2;

fn least_shape(kind: JiraKind, site: &str) -> u32 {
    match (kind, cloud_site(site)) {
        (_, true) => CLOUD_BOUND_SHAPE,
        (JiraKind::Read, false) => 1,
        (JiraKind::Search, false) => 0,
    }
}

#[derive(Serialize, Deserialize)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: DeserializeOwned"))]
struct Answer<T> {
    #[serde(default)]
    shape: u32,
    read: T,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    good: Option<T>,
}

pub(crate) trait Kept: Clone + Serialize + DeserializeOwned {
    const KIND: JiraKind;
    const FIELD: &'static str;
    fn verdict(&self) -> Verdict;
    fn reason(&self) -> Option<Reason>;
    fn detail(&self) -> Option<&str>;
    fn fetched_at(&self) -> Option<&str>;
    fn stale(self, reason: Reason, detail: String, age: Option<u64>) -> Self;
    fn aged(self, age: Option<u64>) -> Self;
    fn asked(self, request: String) -> Self;
}

impl Kept for JiraRead {
    const KIND: JiraKind = JiraKind::Read;
    const FIELD: &'static str = "read";

    fn verdict(&self) -> Verdict {
        self.verdict
    }

    fn reason(&self) -> Option<Reason> {
        self.reason
    }

    fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    fn fetched_at(&self) -> Option<&str> {
        self.fetched_at.as_deref()
    }

    fn stale(self, reason: Reason, detail: String, age: Option<u64>) -> Self {
        let verdict = Verdict::Stale;
        JiraRead { verdict, reason: Some(reason), detail: Some(detail), age_secs: age, request: None, ..self }
    }

    fn aged(self, age: Option<u64>) -> Self {
        JiraRead { age_secs: age, ..self }
    }

    fn asked(self, request: String) -> Self {
        JiraRead { request: Some(request), ..self }
    }
}

impl Kept for JiraSearch {
    const KIND: JiraKind = JiraKind::Search;
    const FIELD: &'static str = "search";

    fn verdict(&self) -> Verdict {
        self.verdict
    }

    fn reason(&self) -> Option<Reason> {
        self.reason
    }

    fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    fn fetched_at(&self) -> Option<&str> {
        self.fetched_at.as_deref()
    }

    fn stale(self, reason: Reason, detail: String, age: Option<u64>) -> Self {
        let verdict = Verdict::Stale;
        JiraSearch { verdict, reason: Some(reason), detail: Some(detail), age_secs: age, request: None, ..self }
    }

    fn aged(self, age: Option<u64>) -> Self {
        JiraSearch { age_secs: age, ..self }
    }

    fn asked(self, request: String) -> Self {
        JiraSearch { request: Some(request), ..self }
    }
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
    issues: Option<Vec<Value>>,
    is_last: Option<bool>,
    http_status: Option<u16>,
    error: Option<ConnectorError>,
    cloud_id: Option<String>,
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

pub(crate) fn cloud_site(site: &str) -> bool {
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

fn gateway_id(issue: &Value) -> Option<String> {
    answered_site(issue)?.strip_prefix(ATLASSIAN_GATEWAY).map(String::from)
}

fn related(issue: &Value) -> impl Iterator<Item = &Value> {
    let fields = &issue["fields"];
    let links = fields["issuelinks"].as_array().into_iter().flatten();
    std::iter::once(&fields["parent"])
        .chain(fields["subtasks"].as_array().into_iter().flatten())
        .chain(links.flat_map(|l| [&l["inwardIssue"], &l["outwardIssue"]]))
        .filter(|rel| rel.is_object())
}

fn related_elsewhere(issue: &Value, site: &str) -> Option<String> {
    related(issue).find_map(|rel| {
        let why = self_elsewhere(rel, site)?;
        Some(format!("for {}, {why}", rel["key"].as_str().unwrap_or("a related issue")))
    })
}

fn gateway_ids(issue: &Value, whose: &str) -> Vec<(String, String)> {
    let mut named: Vec<(String, String)> =
        gateway_id(issue).map(|c| (c, format!("{whose} self link"))).into_iter().collect();
    for rel in related(issue) {
        if let Some(c) = gateway_id(rel) {
            let key = rel["key"].as_str().unwrap_or("a related issue");
            named.push((c, format!("{key}'s self link in {whose} fields")));
        }
    }
    named
}

fn cloud_arg_ok(raw: &str) -> bool {
    raw.len() <= 256 && (cloud_id(raw).is_some() || jira_site(raw).is_some())
}

fn cloud_text(req: &JiraRequest, more: &str) -> String {
    match cloud_site(&req.site) {
        true => format!(
            " {site} is a Jira Cloud site: add cloudId, the cloudId your connector call used for it (the site's \
             Atlassian cloud id, or the site URL if you passed that), so the service can check the answer came from \
             {site}.{more}",
            site = req.site
        ),
        false => String::new(),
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

fn age_of<T: Kept>(read: &T, now: Timestamp) -> Option<u64> {
    let at = read.fetched_at()?.parse::<Timestamp>().ok()?;
    Some(now.duration_since(at).as_secs().max(0) as u64)
}

fn stale_from<T: Kept>(good: T, reason: Reason, detail: String, now: Timestamp) -> T {
    let age = age_of(&good, now);
    good.stale(reason, detail, age)
}

fn served<T: Kept>(read: T, now: Timestamp) -> T {
    match read.verdict() {
        Verdict::Stale => {
            let age = age_of(&read, now);
            read.aged(age)
        }
        _ => read,
    }
}

fn ask_text(req: &JiraRequest, again: bool) -> String {
    let kind = req.kind();
    let lead = match again {
        true => format!("inspan restarted, and this Jira {} request still waits on you. ", kind.noun()),
        false => String::new(),
    };
    match kind {
        JiraKind::Read => read_text(req, &lead),
        JiraKind::Search => search_text(req, &lead),
    }
}

fn search_text(req: &JiraRequest, lead: &str) -> String {
    let jql = Backlinks::of(&req.key).map(|b| b.jql()).unwrap_or_default();
    format!(
        "{lead}Jira search request {id}: the service can't search {site} for the issues that name {key}. Through \
         your approved Jira connector, search {site} with this JQL, following its pages, for at most {pages} pages \
         and {max} issues:\n\
         {jql}\n\
         then answer in execute:\n\
         async () => wf.jira.answer({{ request: \"{id}\", ref: \"{url}\", site: \"{site}\", issues: <the issues Jira found>, isLast: <true only when Jira said it had no more> }})\n\
         Pass each issue's id, key, self and the fields summary and status, at most 1 MiB as JSON. Set isLast to \
         true only when Jira's last page said no more issues remain, and false when you stopped at a limit, left an \
         issue out, or the connector doesn't say whether more remain.{cloud} When a page fails after earlier pages came back, \
         pass the issues you have with isLast false, plus that page's httpStatus or error \"failed\". In place of issues \
         and isLast, answer httpStatus 400, 401, 403 or 404 when Jira refuses the first page, error \"noConnector\" when \
         you have no approved Jira connector for {site}, or error \"failed\" when the connector fails on the first \
         page. Keep tokens and credentials out of the answer.",
        id = req.id,
        key = req.key,
        site = req.site,
        url = req.url,
        max = MAX_CANDIDATES,
        pages = MAX_SEARCH_PAGES,
        cloud = cloud_text(req, " An empty search counts as complete only with that cloudId."),
    )
}

fn read_text(req: &JiraRequest, lead: &str) -> String {
    format!(
        "{lead}Jira read request {id}: the service can't read {key} on {site}. Read {url} through your approved \
         Jira connector, then answer in execute:\n\
         async () => wf.jira.answer({{ request: \"{id}\", ref: \"{url}\", site: \"{site}\", issue: <Jira's REST answer for {key}> }})\n\
         Pass id, key, self and the fields summary, description, status, parent, subtasks and issuelinks, at most 1 MiB \
         as JSON, and list in truncated any of those fields the connector cut short or paged.{cloud} In place of issue, \
         answer httpStatus 401, 403 or 404 when Jira refuses it, error \"noConnector\" when you have no approved Jira \
         connector for {site}, or error \"failed\" when the connector fails. Keep tokens and credentials out of the \
         answer.",
        id = req.id,
        key = req.key,
        site = req.site,
        url = req.url,
        cloud = cloud_text(req, ""),
    )
}

#[derive(Clone, Copy, Debug)]
pub struct Asker<'a> {
    pub thread: &'a str,
    pub binding: Option<i64>,
}

impl<'a> From<&'a str> for Asker<'a> {
    fn from(thread: &'a str) -> Self {
        Asker { thread, binding: None }
    }
}

impl Wf {
    pub(crate) async fn no_jira_access(
        &self,
        target: &Target,
        why: String,
        asker: Option<Asker<'_>>,
    ) -> Result<JiraRead> {
        self.forget_jira_unless(&target.id, CONNECTOR);
        self.ask_connector(&target.id, &target.url, why, asker, |reason, detail| target.inaccessible(reason, detail))
            .await
    }

    pub(crate) async fn no_jira_search_access(
        &self,
        scope: &Scope,
        why: String,
        asker: Option<Asker<'_>>,
    ) -> Result<JiraSearch> {
        let (id, url) = (&scope.target.id, &scope.target.url);
        self.ask_connector(id, url, why, asker, |reason, detail| scope.inaccessible(reason, detail)).await
    }

    async fn ask_connector<T: Kept>(
        &self,
        id: &JiraRef,
        url: &str,
        why: String,
        asker: Option<Asker<'_>>,
        inaccessible: impl Fn(Reason, String) -> T,
    ) -> Result<T> {
        let now = self.clock.now();
        let fresh_after = now.as_millisecond() - ANSWER_FRESH.as_millis() as i64;
        let stored = self.stored_answer::<T>(id)?;
        if let Some((at, answer)) = &stored
            && *at > fresh_after
        {
            return Ok(served(answer.read.clone(), now));
        }
        let noun = T::KIND.noun();
        let Some(Asker { thread, binding: wanted }) = asker else { return Ok(inaccessible(Reason::NoAccess, why)) };
        let Some(Stamp { binding, epoch }) = self.open_stamp(thread)? else {
            let detail = format!("{why}; {thread} has no open link, so no agent was asked to {noun} it");
            return Ok(inaccessible(Reason::NoAccess, detail));
        };
        if wanted.is_some_and(|wanted| wanted != binding) {
            let detail = format!("{why}; {thread} rejoined as other work, so no agent was asked to {noun} it");
            return Ok(inaccessible(Reason::NoAccess, detail));
        }
        let at = self.now();
        let ask = JiraAsk {
            kind: T::KIND,
            site: &id.site,
            key: &id.key,
            url,
            thread,
            binding,
            epoch,
            at: at.as_str(),
            sent_at: now.as_millisecond(),
            answered_after: fresh_after,
            shape: least_shape(T::KIND, &id.site),
        };
        let mut opened = self.store.jira_request_open(&ask, MAX_PENDING)?;
        if let JiraOpened::Open(req) = &opened
            && !self.still_asked(req)?
        {
            self.store.jira_request_drop(&req.id)?;
            opened = self.store.jira_request_open(&ask, MAX_PENDING)?;
        }
        let req = match opened {
            JiraOpened::Answered(raw) => return Ok(served(serde_json::from_str::<Answer<T>>(&raw)?.read, now)),
            JiraOpened::Open(req) => req,
            JiraOpened::New(req) => {
                if !self.ask_jira(&req).await? {
                    let detail =
                        format!("{why}; {thread}'s link closed, or its request was dropped, before it was asked");
                    return Ok(inaccessible(Reason::NoAccess, detail));
                }
                req
            }
            JiraOpened::Full => {
                let detail =
                    format!("{why}; {MAX_PENDING} Jira {noun} requests already wait on agents, so none was asked");
                return Ok(inaccessible(Reason::NoAccess, detail));
            }
        };
        let label = self.store.link_get(&req.thread)?.map_or_else(|| req.thread.clone(), |l| l.label);
        let detail =
            format!("{why}; asked {label} to {noun} it through its approved Jira connector (request {})", req.id);
        let read = match stored.and_then(|(_, answer)| answer.good) {
            Some(good) => stale_from(good, Reason::Requested, detail, now),
            None => inaccessible(Reason::Requested, detail),
        };
        Ok(read.asked(req.id))
    }

    fn stored_answer<T: Kept>(&self, id: &JiraRef) -> Result<Option<(i64, Answer<T>)>> {
        for _ in 0..2 {
            let Some((at, raw)) = self.store.jira_answer_get(T::KIND, &id.site, &id.key)? else { return Ok(None) };
            let answer: Answer<T> = serde_json::from_str(&raw)?;
            if answer.shape >= least_shape(T::KIND, &id.site) {
                return Ok(Some((at, answer)));
            }
            self.store.jira_answer_drop_if(T::KIND, &id.site, &id.key, &raw)?;
        }
        Ok(None)
    }

    pub(crate) fn expire_failed_answer<T: Kept>(&self, id: &JiraRef) -> Result<bool> {
        let Some((_, raw)) = self.store.jira_answer_get(T::KIND, &id.site, &id.key)? else { return Ok(false) };
        if serde_json::from_str::<Answer<T>>(&raw)?.read.verdict() == Verdict::Complete {
            return Ok(false);
        }
        self.store.jira_answer_expire_if(T::KIND, &id.site, &id.key, &raw)
    }

    fn open_stamp(&self, thread: &str) -> Result<Option<Stamp>> {
        Ok(self.store.link_get(thread)?.filter(|l| !l.closed).map(|l| l.stamp()))
    }

    fn bound_upstream(&self, req: &JiraRequest) -> Option<String> {
        self.config().trackers.bound(&req.site).map(|(upstream, _)| upstream.to_string())
    }

    fn still_asked(&self, req: &JiraRequest) -> Result<bool> {
        if self.bound_upstream(req).is_some() {
            return Ok(false);
        }
        let asked = Stamp { binding: req.binding, epoch: req.epoch };
        Ok(self.open_stamp(&req.thread)?.is_some_and(|now| now.same_link(asked)))
    }

    pub(crate) fn drop_unasked_jira_requests(&self, thread: &str) -> Result<()> {
        for req in self.store.jira_requests()?.into_iter().filter(|r| r.thread == thread) {
            if !self.still_asked(&req)? {
                self.store.jira_request_drop(&req.id)?;
            }
        }
        Ok(())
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
            target_binding: None,
            target_map: None,
            client_request_id: None,
            map_terminal_seq: None,
            map_decision_meta: None,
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
            let noun = req.kind().noun();
            if !self.still_asked(&req)? {
                self.store.jira_request_drop(&req.id)?;
                let why = match self.bound_upstream(&req) {
                    Some(upstream) => format!("{} now reads through upstream {upstream}", req.site),
                    None => format!("{}'s link closed or rejoined", req.thread),
                };
                actions.push(format!("dropped Jira {noun} request {}: {why}", req.id));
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
                actions.push(format!("re-sent Jira {noun} request {} to {}", req.id, req.thread));
            }
        }
        Ok(())
    }

    pub(crate) async fn jira_answer(&self, me: &str, a: AnswerArgs) -> Result<Value> {
        match JiraKind::of(&a.request) {
            Some(JiraKind::Search) => self.answer_jira_search(me, a).await,
            _ => self.answer_jira_read(me, a).await,
        }
    }

    async fn answer_jira_read(&self, me: &str, a: AnswerArgs) -> Result<Value> {
        let id = a.request.as_str();
        if a.issues.is_some() || a.is_last.is_some() {
            let detail = "issues and isLast answer a Jira search request (js-<n>); a read request takes issue".into();
            return Ok(refused(id, "malformed", detail));
        }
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
        if a.cloud_id.as_deref().is_some_and(|c| !cloud_arg_ok(c)) {
            let detail =
                "cloudId is neither an Atlassian cloud id (at most 64 letters, digits and dashes) nor a site URL"
                    .into();
            return Ok(refused(id, "malformed", detail));
        }
        let req = match self.asked_request(me, id, JiraKind::Read, &a.site, &a.reference)? {
            Ok(req) => req,
            Err(refusal) => return Ok(refusal),
        };
        if let Some(why) = a.issue.as_ref().and_then(|issue| self_elsewhere(issue, &req.site)) {
            return Ok(refused(id, "wrongSite", format!("request {id} is for site {}, and {why}", req.site)));
        }
        if let Some(why) = a.issue.as_ref().and_then(|issue| related_elsewhere(issue, &req.site)) {
            return Ok(refused(id, "wrongSite", format!("request {id} is for site {}, and {why}", req.site)));
        }
        if let Some(why) = a.issue.as_ref().and_then(self_other_issue) {
            return Ok(refused(id, "wrongRef", format!("request {id} is for {}, and {why}", req.key)));
        }
        let gateways = a.issue.as_ref().map(|issue| gateway_ids(issue, "the issue's")).unwrap_or_default();
        if let Some(refusal) = self.cloud_refusal(&req, a.cloud_id.as_deref(), gateways).await? {
            return Ok(refusal);
        }
        let target = Target { id: JiraRef { site: req.site.clone(), key: req.key.clone() }, url: req.url.clone() };
        let prior = self.stored_answer::<JiraRead>(&target.id)?.and_then(|(_, answer)| answer.good);
        let fetched = match (a.issue, a.http_status, a.error) {
            (Some(issue), ..) => Some(Fetched::Issue(issue)),
            (_, Some(code), _) => Some(Fetched::Status(code)),
            (.., Some(ConnectorError::Failed)) => Some(Fetched::NotRun("the agent's Jira connector failed".into())),
            _ => None,
        };
        let read = match fetched {
            Some(fetched) => mark_truncated(self.judge_jira(&target, Via::Connector, None, fetched), cut),
            None => target.inaccessible(Reason::NoAccess, self.no_connector(me, &req.site)?),
        };
        self.keep_answer(id, read, prior)
    }

    async fn answer_jira_search(&self, me: &str, a: AnswerArgs) -> Result<Value> {
        let id = a.request.as_str();
        if a.issue.is_some() || a.truncated.is_some() {
            let detail =
                "issue and truncated answer a Jira read request (jr-<n>); a search request takes issues and isLast"
                    .into();
            return Ok(refused(id, "malformed", detail));
        }
        if a.http_status.is_some() && a.error.is_some() {
            return Ok(refused(
                id,
                "malformed",
                "give httpStatus or error for the page that failed, never both".into(),
            ));
        }
        let broke = a.http_status.is_some() || a.error.is_some();
        if a.issues.is_none() && !broke {
            return Ok(refused(id, "malformed", "give issues, httpStatus or error".into()));
        }
        if a.issues.is_some() != a.is_last.is_some() {
            return Ok(refused(id, "malformed", "isLast goes with issues, and only with issues".into()));
        }
        if a.issues.is_some() && broke && a.is_last == Some(true) {
            let detail = "with issues, httpStatus or error names a later page that failed, so isLast is false".into();
            return Ok(refused(id, "malformed", detail));
        }
        if a.issues.is_some() && matches!(a.error, Some(ConnectorError::NoConnector)) {
            let detail =
                "noConnector answers alone; a later page that failed after these issues is error \"failed\"".into();
            return Ok(refused(id, "malformed", detail));
        }
        if let Some(issues) = &a.issues {
            let size = serde_json::to_vec(issues)?.len();
            if size > MAX_ANSWER {
                let detail = format!(
                    "the issues are {size} bytes as JSON, over the {MAX_ANSWER}-byte bound; pass only each issue's id, key, self and the fields summary and status, and at most {MAX_CANDIDATES} issues"
                );
                return Ok(refused(id, "tooLarge", detail));
            }
            if let Some(n) = issues.iter().position(|issue| issue["key"].as_str().is_none()) {
                let detail = format!("issues[{n}] must be an issue from Jira's REST answer, an object with its key");
                return Ok(refused(id, "malformed", detail));
            }
        }
        if let Some(code) = a.http_status
            && !(100..600).contains(&code)
        {
            return Ok(refused(id, "malformed", format!("httpStatus {code} is not an HTTP status")));
        }
        if a.cloud_id.as_deref().is_some_and(|c| !cloud_arg_ok(c)) {
            let detail =
                "cloudId is neither an Atlassian cloud id (at most 64 letters, digits and dashes) nor a site URL"
                    .into();
            return Ok(refused(id, "malformed", detail));
        }
        let req = match self.asked_request(me, id, JiraKind::Search, &a.site, &a.reference)? {
            Ok(req) => req,
            Err(refusal) => return Ok(refusal),
        };
        let map = JiraRef { site: req.site.clone(), key: req.key.clone() };
        let scope = Scope::of(&map)?;
        for issue in a.issues.iter().flatten() {
            let key = issue["key"].as_str().unwrap_or_default();
            if let Some(why) = self_elsewhere(issue, &req.site) {
                let detail = format!("request {id} is for site {}, and for {key} {why}", req.site);
                return Ok(refused(id, "wrongSite", detail));
            }
            if let Some(why) = self_other_issue(issue) {
                return Ok(refused(id, "wrongRef", format!("request {id} searched for {}, and {why}", req.key)));
            }
            if jira_key(key).and_then(|key| Backlinks::of(&key)).is_none_or(|b| b.project != scope.query.project) {
                let detail = format!(
                    "request {id} searches only project {}, and {key:?} is not an issue key in it; run the JQL the request gave",
                    scope.query.project
                );
                return Ok(refused(id, "wrongProject", detail));
            }
        }
        let mut gateways = Vec::new();
        for issue in a.issues.iter().flatten() {
            let key = issue["key"].as_str().unwrap_or_default();
            gateways.extend(gateway_ids(issue, &format!("{key}'s")));
        }
        if let Some(refusal) = self.cloud_refusal(&req, a.cloud_id.as_deref(), gateways).await? {
            return Ok(refusal);
        }
        let selfless = a.issues.iter().flatten().all(|issue| issue.get("self").is_none_or(Value::is_null));
        let unshown = cloud_site(&req.site) && a.cloud_id.is_none() && selfless;
        let prior = self.stored_answer::<JiraSearch>(&map)?.and_then(|(_, answer)| answer.good);
        let now = self.clock.now();
        let failure = match (a.http_status, a.error) {
            (Some(code), _) => Some(scope.refused(Via::Connector, Fetched::Status(code))),
            (_, Some(ConnectorError::Failed)) => {
                Some((Reason::Unreachable, "the agent's Jira connector failed".to_string()))
            }
            _ => None,
        };
        let search = match (a.issues, failure) {
            (Some(issues), failure) => {
                let mut gather = Gather::new(&scope, Via::Connector);
                if !issues.is_empty()
                    && let Err(detail) = gather.take(&issues)
                {
                    return Ok(refused(id, "wrongSite", detail));
                }
                let end = match (failure, a.is_last) {
                    (Some((why, detail)), _) => End::Broke(why, detail),
                    (None, Some(true)) if gather.found() == 0 && unshown => End::Stopped(format!(
                        "the agent's Jira connector found no candidates and gave no cloudId or self link, so nothing shows it searched {}",
                        req.site
                    )),
                    (None, Some(true)) => End::Last,
                    (None, _) => End::Stopped("the agent's Jira connector stopped before Jira's last page".into()),
                };
                gather.finish(end, now)
            }
            (None, Some((reason, detail))) => scope.inaccessible(reason, detail),
            (None, None) => scope.inaccessible(Reason::NoAccess, self.no_connector(me, &req.site)?),
        };
        self.keep_answer(id, search, prior)
    }

    fn asked_request(
        &self,
        me: &str,
        id: &str,
        kind: JiraKind,
        site: &str,
        reference: &str,
    ) -> Result<Result<JiraRequest, Value>> {
        let Some(req) = self.store.jira_request_get(id)?.filter(|req| req.kind() == kind) else {
            let detail = format!(
                "no Jira {} request {id} waits on an answer; it was answered or dropped, or never made",
                kind.noun()
            );
            return Ok(Err(refused(id, "unknownRequest", detail)));
        };
        if req.thread != me {
            let detail =
                format!("request {id} asked {}, not this thread, so only {} can answer it", req.thread, req.thread);
            return Ok(Err(refused(id, "notAsked", detail)));
        }
        if !self.still_asked(&req)? {
            self.store.jira_request_drop(id)?;
            let detail = match self.bound_upstream(&req) {
                Some(upstream) => {
                    format!("{} now reads through upstream {upstream}, so request {id} was dropped", req.site)
                }
                None => format!(
                    "request {id} was asked before this thread's link closed or rejoined, so it was dropped; the next {} asks again",
                    kind.noun()
                ),
            };
            return Ok(Err(refused(id, "notAsked", detail)));
        }
        if jira_site(site).as_deref() != Some(req.site.as_str()) {
            let detail = format!("request {id} is for site {}, not {site:?}", req.site);
            return Ok(Err(refused(id, "wrongSite", detail)));
        }
        if !names_ticket(reference, &req) {
            let detail = format!("request {id} is for {} ({}), not {reference:?}", req.key, req.url);
            return Ok(Err(refused(id, "wrongRef", detail)));
        }
        Ok(Ok(req))
    }

    async fn cloud_refusal(
        &self,
        req: &JiraRequest,
        given: Option<&str>,
        gateways: Vec<(String, String)>,
    ) -> Result<Option<Value>> {
        let (id, site) = (req.id.as_str(), req.site.as_str());
        let given_site = given.filter(|g| cloud_id(g).is_none());
        let given_id = given.filter(|g| cloud_id(g).is_some()).map(|g| (g.to_string(), "cloudId".to_string()));
        let named: Vec<(String, String)> = given_id.into_iter().chain(gateways).collect();
        if let Some(raw) = given.filter(|_| !cloud_site(site)) {
            let detail = format!("request {id} is for {site}, which is not a Jira Cloud site, and cloudId names {raw}");
            return Ok(Some(refused(id, "wrongSite", detail)));
        }
        if let Some(raw) = given_site
            && jira_site(raw).as_deref() != Some(site)
        {
            let detail = format!("request {id} is for {site}, and cloudId names {raw:?}, which is not {site}");
            return Ok(Some(refused(id, "wrongSite", detail)));
        }
        let Some((first, by)) = named.first() else { return Ok(None) };
        if !cloud_site(site) {
            let detail =
                format!("request {id} is for {site}, which is not a Jira Cloud site, and {by} names cloud id {first}");
            return Ok(Some(refused(id, "wrongSite", detail)));
        }
        let Some(cloud) = self.site_cloud_id(site).await? else {
            let detail = format!(
                "request {id} is for {site}, and the service couldn't learn {site}'s cloud id from {}, so it can't \
                 tell whether cloud id {first} is {site}'s; answer again later, or answer with self links on {site} \
                 and no gateway self links, leaving out cloudId (or setting it to the site's URL if your connector \
                 call used that) since a cloud id can't be checked either",
                crate::jira::tenant_url(site)
            );
            return Ok(Some(refused(id, "unverifiedSite", detail)));
        };
        if let Some((other, by)) = named.iter().find(|(c, _)| cloud_id(c).as_deref() != Some(cloud.as_str())) {
            let detail = format!(
                "request {id} is for {site}, whose cloud id is {cloud}, and {by} names cloud id {other}; answer from {site}"
            );
            return Ok(Some(refused(id, "wrongSite", detail)));
        }
        Ok(None)
    }

    fn no_connector(&self, me: &str, site: &str) -> Result<String> {
        let label = self.store.link_get(me)?.map_or_else(|| me.to_string(), |l| l.label);
        Ok(format!("{label} has no approved Jira connector for {site}"))
    }

    fn keep_answer<T: Kept>(&self, id: &str, read: T, prior: Option<T>) -> Result<Value> {
        let now = self.clock.now();
        let unreachable = read.verdict() == Verdict::Inaccessible && read.reason() == Some(Reason::Unreachable);
        let read = match (&prior, unreachable) {
            (Some(good), true) => {
                let detail = read.detail().unwrap_or_default().to_string();
                stale_from(good.clone(), Reason::Unreachable, detail, now)
            }
            _ => read,
        };
        let good = match read.verdict() {
            Verdict::Complete | Verdict::Partial => Some(read.clone()),
            _ if unreachable => prior,
            _ => None,
        };
        let stored = serde_json::to_string(&Answer { shape: ANSWER_SHAPE, read: read.clone(), good })?;
        match self.store.jira_answer_apply(id, now.as_millisecond(), &stored, MAX_CACHED)? {
            JiraApplied::Taken => {
                let mut out = json!({"status": "accepted", "request": id});
                out[T::FIELD] = serde_json::to_value(&read)?;
                Ok(out)
            }
            JiraApplied::Gone => {
                let detail = format!("request {id} was answered or dropped while this answer was checked");
                Ok(refused(id, "unknownRequest", detail))
            }
            JiraApplied::Unbound => {
                let detail = format!(
                    "this thread's link closed or rejoined while the answer to {id} was checked, so it was dropped; the next {} asks again",
                    T::KIND.noun()
                );
                Ok(refused(id, "notAsked", detail))
            }
        }
    }
}
