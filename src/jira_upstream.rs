use serde_json::{Map, Value, json};
use tokio::time::{Instant, timeout_at};

use crate::board::jira_origin;
use crate::config::JiraAdapter;
use crate::jira::{CLI_DEADLINE, Reason, answered_site, cloud_id, jira_key};
use crate::jira_connector::{ATLASSIAN_GATEWAY, cloud_site};
use crate::jira_html::{carries, html_text};
use crate::jira_search::Backlinks;
use crate::upstream::{SIGN_IN_FORBIDS, UpstreamError};
use crate::wf::Wf;

const GET_ISSUE: &str = "jira_get_issue";
const SEARCH: &str = "jira_search";
const READ_FIELDS: &str = "summary,description,status,parent,subtasks,issuelinks,updated,url";
const CHECK_FIELDS: &str = "description,updated,url";
const FOUND_FIELDS: &str = "summary,status,url";
pub const UPSTREAM_PAGE: usize = 50;
pub(crate) const CALLS_PER_READ: u32 = 2;

#[derive(Debug)]
pub(crate) enum Held {
    Cut,
    No(Reason, String),
}

impl Held {
    pub(crate) fn why(self) -> Option<(Reason, String)> {
        match self {
            Held::Cut => None,
            Held::No(reason, detail) => Some((reason, detail)),
        }
    }
}

pub(crate) struct Seen {
    pub(crate) issue: Value,
    pub(crate) notes: Vec<String>,
}

pub(crate) struct Page {
    pub(crate) issues: Vec<Value>,
    pub(crate) last: bool,
}

struct Answered {
    issues: Vec<Value>,
    last: bool,
    cloud: bool,
}

struct Proof {
    description: Option<String>,
    cloud: bool,
    alone: bool,
}

enum Checked {
    Proven(Proof),
    Raced,
    Unproven(String),
}

pub(crate) struct Bridge<'a> {
    wf: &'a Wf,
    name: &'a str,
    adapter: JiraAdapter,
    site: &'a str,
}

impl<'a> Bridge<'a> {
    pub(crate) fn new(wf: &'a Wf, (name, adapter): (&'a str, JiraAdapter), site: &'a str) -> Self {
        Bridge { wf, name, adapter, site }
    }

    pub(crate) fn via(&self) -> String {
        format!("upstream\0{}\0{}", self.name, self.adapter.name())
    }

    pub(crate) async fn view(&self, key: &str) -> Result<Seen, Held> {
        let (seen, raced) = self.view_once(key).await?;
        if raced { self.view_once(key).await.map(|(seen, _)| seen) } else { Ok(seen) }
    }

    async fn view_once(&self, key: &str) -> Result<(Seen, bool), Held> {
        let got = self.call(GET_ISSUE, issue_args(key), key).await?;
        let (Some(answered), Some(id)) = (got["key"].as_str(), got["id"].as_str().filter(|id| is_id(id))) else {
            return Err(self.unknown_answer(GET_ISSUE));
        };
        let link = self.self_link(&got).await?;
        let found = Seen { issue: json!({"id": id, "key": answered, "self": link}), notes: Vec::new() };
        if !answered.eq_ignore_ascii_case(key) || answered_site(&found.issue).as_deref() != Some(self.site) {
            return Ok((found, false));
        }
        let checked = self.check(&got, id, answered).await?;
        let raced = matches!(checked, Checked::Raced);
        let (fields, notes) = self.fields(&got, answered, checked);
        let mut issue = found.issue;
        issue["fields"] = fields;
        Ok((Seen { issue, notes }, raced))
    }

    async fn check(&self, got: &Value, id: &str, key: &str) -> Result<Checked, Held> {
        let mut jql = match described(got) {
            true => format!("id = {id}"),
            false => format!("(id = {id} AND description is EMPTY)"),
        };
        if !filled(&got["issuelinks"]) {
            jql.push_str(&format!(r#" OR issue in linkedIssues("{key}")"#));
        }
        if !filled(&got["subtasks"]) {
            jql.push_str(&format!(r#" OR (parent = "{key}" AND issuetype in subTaskIssueTypes())"#));
        }
        let answer = match self.find(&jql, CHECK_FIELDS, key).await {
            Err(Held::No(Reason::Missing, detail)) => {
                return Ok(Checked::Unproven(format!(
                    "the search that checks {key} for fields left out failed: {detail}"
                )));
            }
            answer => answer?,
        };
        let site = self.site;
        for issue in &answer.issues {
            let from = answered_site(&json!({"self": self.self_link(issue).await?}));
            if from.as_deref() != Some(site) {
                let from = from.unwrap_or_else(|| "an answer that names no site".into());
                return Err(Held::No(
                    Reason::WrongSite,
                    format!(
                        "the upstream for {site} answered the check of {key} from {from}; point trackers.sites.{site} at an upstream for {site}"
                    ),
                ));
            }
        }
        let Some(own) = answer.issues.iter().find(|i| i["id"] == id && i["key"] == got["key"]) else {
            return Ok(Checked::Unproven(format!(
                "the search that checks {key} for fields left out did not find it as the read showed it"
            )));
        };
        let (Some(before), Some(after)) = (got["updated"].as_str(), own["updated"].as_str()) else {
            return Ok(Checked::Unproven(format!(
                "the upstream {} left out when {key} last changed, so its two answers can't be compared",
                self.name
            )));
        };
        if before != after {
            return Ok(Checked::Raced);
        }
        Ok(Checked::Proven(Proof {
            description: own["description"].as_str().map(String::from),
            cloud: answer.cloud,
            alone: answer.last && answer.issues.len() == 1,
        }))
    }

    fn fields(&self, got: &Value, key: &str, checked: Checked) -> (Value, Vec<String>) {
        let mut fields = Map::new();
        let mut notes = Vec::new();
        for name in ["summary", "status"] {
            if let Some(value) = got.get(name) {
                fields.insert(name.into(), if name == "status" { status(value) } else { value.clone() });
            }
        }
        let proof = match checked {
            Checked::Proven(proof) => proof,
            Checked::Raced => {
                fields.insert("parent".into(), json!({}));
                notes.push(format!("{key} changed while the service read it; read it again"));
                return (Value::Object(fields), notes);
            }
            Checked::Unproven(why) => {
                fields.insert("parent".into(), json!({}));
                notes.push(why);
                return (Value::Object(fields), notes);
            }
        };
        match self.description(got, key, &proof) {
            Ok(description) => {
                fields.insert("description".into(), description);
            }
            Err(why) => notes.push(why),
        }
        if let Some(parent) = got.get("parent").filter(|p| !p.is_null()) {
            fields.insert("parent".into(), related(parent));
        }
        let mut left_out = Vec::new();
        for (name, shown, each) in [
            ("subtasks", "subtasks", related as fn(&Value) -> Value),
            ("issuelinks", "links", link as fn(&Value) -> Value),
        ] {
            if filled(&got[name]) {
                let items = got[name].as_array().into_iter().flatten().map(each).collect();
                fields.insert(name.into(), Value::Array(items));
            } else if proof.alone && got.get(name).is_none_or(|v| v.is_null() || v.is_array()) {
                fields.insert(name.into(), json!([]));
            } else {
                left_out.push(shown);
            }
        }
        if !left_out.is_empty() {
            notes.push(format!(
                "the upstream {} left out {} that Jira holds for {key}",
                self.name,
                left_out.join(" or ")
            ));
        }
        (Value::Object(fields), notes)
    }

    fn description(&self, got: &Value, key: &str, proof: &Proof) -> Result<Value, String> {
        if !described(got) {
            return Ok(Value::Null);
        }
        if !proof.cloud {
            let raw = proof.description.clone().map(Value::String);
            return raw.ok_or_else(|| format!("the upstream {} left the wiki description out of {key}", self.name));
        }
        let html = got["rendered_fields"]["description"].as_str();
        let html =
            html.ok_or_else(|| format!("the upstream {} left the rendered description out of {key}", self.name))?;
        let text = html_text(html)
            .ok_or_else(|| format!("the rendered description of {key} holds HTML the service can't read in full"))?;
        let plain = match proof.description.as_deref() {
            None if text.is_empty() => got["description"].as_str().unwrap_or_default(),
            None => return Err(format!("the upstream {} left the plain description out of {key}", self.name)),
            Some(plain) => plain,
        };
        if !carries(&text, plain) {
            return Err(format!("the rendered description of {key} lost an issue key or a dependency word"));
        }
        Ok(json!({"type": "doc", "content": [{"type": "text", "text": text}]}))
    }

    pub(crate) async fn search(&self, query: &Backlinks, after: Option<&str>) -> Result<Page, Held> {
        let bound = match after {
            None => String::new(),
            Some(after) => format!(r#" AND key > "{after}""#),
        };
        let (project, key) = (&query.project, &query.key);
        let jql = format!(
            r#"project = "{project}" AND (description ~ "\"{key}\"" OR key = "{key}"){bound} ORDER BY key ASC"#
        );
        let answer = self.find(&jql, FOUND_FIELDS, key).await?;
        let mut issues = Vec::new();
        for issue in &answer.issues {
            let link = self.self_link(issue).await?;
            let fields = json!({"summary": issue["summary"], "status": status(&issue["status"])});
            issues.push(json!({"id": issue["id"], "key": issue["key"], "self": link, "fields": fields}));
        }
        Ok(Page { issues, last: answer.last })
    }

    async fn find(&self, jql: &str, fields: &str, key: &str) -> Result<Answered, Held> {
        let mut got = self.call(SEARCH, search_args(jql, fields), key).await?;
        let Value::Array(issues) = got["issues"].take() else { return Err(self.unknown_answer(SEARCH)) };
        let (total, start, shown) = (got["total"].as_i64(), got["start_at"].as_i64(), issues.len());
        let more = got.get("next_page_token").is_some_and(|t| !t.is_null());
        let whole = |total: i64| usize::try_from(total).ok().filter(|total| *total >= shown);
        let (last, cloud) = match (total, start) {
            (Some(-1), Some(0)) if got["max_results"].as_u64() == Some(UPSTREAM_PAGE as u64) => (!more, true),
            (Some(total), Some(0)) if !more => match whole(total) {
                Some(total) => (total == shown, false),
                None => return Err(self.unknown_answer(SEARCH)),
            },
            _ => return Err(self.unknown_answer(SEARCH)),
        };
        if shown > UPSTREAM_PAGE || !issues.iter().all(|i| i["id"].as_str().is_some_and(is_id) && i["key"].is_string())
        {
            return Err(self.unknown_answer(SEARCH));
        }
        Ok(Answered { issues, last, cloud })
    }

    async fn self_link(&self, issue: &Value) -> Result<Value, Held> {
        let Some(url) = issue["url"].as_str() else { return Ok(Value::Null) };
        let named = json!({"self": url});
        let id = url.rsplit('/').next().unwrap_or_default();
        if issue["id"] != id && issue["key"] != id {
            return Ok(Value::Null);
        }
        let from = answered_site(&named);
        let gateway = from.as_deref().and_then(|from| from.strip_prefix(ATLASSIAN_GATEWAY)).and_then(cloud_id);
        let Some(gateway) = gateway.filter(|_| cloud_site(self.site)) else { return Ok(Value::String(url.into())) };
        let bound = self.wf.site_cloud_id(self.site).await.map_err(|_| {
            Held::No(
                Reason::Unreachable,
                format!("the service couldn't look up the cloud id it keeps for {}", self.site),
            )
        })?;
        match bound {
            Some(bound) if bound == gateway => {
                let origin = jira_origin(self.site).unwrap_or_default();
                Ok(Value::String(format!("{origin}/rest/api/3/issue/{id}")))
            }
            Some(_) => Ok(Value::String(url.into())),
            None => Err(Held::No(
                Reason::Unreachable,
                format!(
                    "the upstream {} answered through Atlassian's cloud API gateway, and the service couldn't learn the cloud id of {} from {} to check it",
                    self.name,
                    self.site,
                    crate::jira::tenant_url(self.site)
                ),
            )),
        }
    }

    async fn call(&self, tool: &str, args: Value, key: &str) -> Result<Value, Held> {
        let upstreams = &self.wf.upstreams;
        let until = Instant::now() + CLI_DEADLINE;
        let found = timeout_at(until, upstreams.tool(self.name, tool)).await.map_err(|_| self.late(tool))?;
        let def = found.map_err(|e| self.failed(tool, key, &e))?;
        if !takes(&def.input_schema, &args) {
            return Err(self.unsupported(tool));
        }
        // The call outlives this wait, so only the upstream's own timeout_ms counts toward restarting it.
        let sent = {
            let (upstreams, name, tool) = (upstreams.clone(), self.name.to_string(), tool.to_string());
            tokio::spawn(async move { upstreams.call(&name, &tool, args).await })
        };
        let answer = timeout_at(until, sent).await.map_err(|_| self.late(tool))?;
        let answer = answer.unwrap_or_else(|e| Err(UpstreamError::Unavailable(e.to_string())));
        let answer = answer.map_err(|e| self.failed(tool, key, &e))?;
        let text = match &answer {
            Value::String(text) => text,
            Value::Object(fields) => match fields.get("result") {
                Some(Value::String(text)) if fields.len() == 1 => text,
                _ => return Ok(answer),
            },
            _ => return Err(self.unknown_answer(tool)),
        };
        match serde_json::from_str::<Value>(text) {
            Ok(answer @ Value::Object(_)) => Ok(answer),
            Err(e) if e.is_eof() && !text.trim().is_empty() => Err(Held::Cut),
            _ => Err(self.unknown_answer(tool)),
        }
    }

    fn late(&self, tool: &str) -> Held {
        let (name, secs) = (self.name, CLI_DEADLINE.as_secs());
        let what = match self.wf.upstreams.connecting(name) {
            true => "connect".to_string(),
            false => format!("answer {tool}"),
        };
        Held::No(Reason::Unreachable, format!("upstream {name} did not {what} in {secs} seconds"))
    }

    fn problem(&self) -> Option<(Reason, String)> {
        let tools = [(GET_ISSUE, issue_args("")), (SEARCH, search_args("", ""))];
        let problems = tools.into_iter().filter_map(|(tool, args)| {
            let held = match self.wf.upstreams.peek(self.name, tool) {
                Ok(def) if takes(&def.input_schema, &args) => return None,
                Ok(_) => self.unsupported(tool),
                Err(e) => self.failed(tool, "", &e),
            };
            held.why()
        });
        problems.min_by_key(|(reason, _)| *reason != Reason::NoAccess)
    }

    fn unsupported(&self, tool: &str) -> Held {
        Held::No(
            Reason::NoAccess,
            format!(
                "the {tool} tool of upstream {} does not take the arguments the {} adapter sends, so it is not a supported version",
                self.name,
                self.adapter.name()
            ),
        )
    }

    fn unknown_answer(&self, tool: &str) -> Held {
        Held::No(
            Reason::Unreachable,
            format!(
                "the {tool} tool of upstream {} answered in a format the {} adapter does not know",
                self.name,
                self.adapter.name()
            ),
        )
    }

    fn failed(&self, tool: &str, key: &str, error: &UpstreamError) -> Held {
        let (name, site) = (self.name, self.site);
        let barred = |why: String| Held::No(Reason::NoAccess, why);
        match error {
            UpstreamError::Denied(_) => barred(format!(
                "the allow and deny lists of upstream {name} leave out {tool}, which reading {site} needs"
            )),
            UpstreamError::UnknownTool(_) => barred(format!(
                "upstream {name} offers no {tool} tool, which the {} adapter needs",
                self.adapter.name()
            )),
            UpstreamError::UnknownNamespace(_) => barred(format!(
                "upstream {name}, which trackers.sites names for {site}, is not running; enable it and restart inspan"
            )),
            UpstreamError::Config(_) => barred(format!("upstream {name} can't start from its config")),
            UpstreamError::NeedsAuth(_) | UpstreamError::Refused { .. } => {
                barred(format!("upstream {name} needs a login"))
            }
            UpstreamError::Unavailable(_) => Held::No(Reason::Unreachable, format!("upstream {name} is unavailable")),
            UpstreamError::Timeout(_) => {
                Held::No(Reason::Unreachable, format!("upstream {name} did not answer {tool} in time"))
            }
            UpstreamError::Tool(text) => self.refused(tool, key, text),
        }
    }

    fn refused(&self, tool: &str, key: &str, text: &str) -> Held {
        let (name, site) = (self.name, self.site);
        if text.contains(SIGN_IN_FORBIDS) {
            let detail = format!("the sign-in of upstream {name} does not allow {tool}, which reading {site} needs");
            return Held::No(Reason::NoAccess, detail);
        }
        if text.contains("JIRA_PROJECTS_FILTER") {
            return Held::No(
                Reason::NoAccess,
                format!(
                    "upstream {name} runs with JIRA_PROJECTS_FILTER, which hides references to other projects; unset it"
                ),
            );
        }
        for code in [401, 403] {
            if text.contains(&format!("({code})")) {
                let detail = format!("the Jira account of upstream {name} may not read {key} on {site} (HTTP {code})");
                return Held::No(Reason::Denied, detail);
            }
        }
        let gone = ["does not exist", "Does Not Exist", "(404)"];
        if gone.iter().any(|g| text.contains(g)) || text.contains(&format!("{key} not found")) {
            let detail = format!("{site} has no {key}, or the Jira account of upstream {name} cannot see it");
            return Held::No(Reason::Missing, detail);
        }
        Held::No(Reason::Unreachable, format!("the {tool} tool of upstream {name} answered with an error"))
    }
}

impl Wf {
    pub(crate) fn bound_sites(&self) -> Vec<Value> {
        let config = self.config();
        let bound = config.trackers.sites.iter().filter_map(|(site, access)| Some((site, access.bound()?)));
        bound
            .map(|(site, (name, adapter))| {
                let (reason, problem) = Bridge::new(self, (name, adapter), site).problem().unzip();
                json!({"site": site, "upstream": name, "adapter": adapter.name(), "reason": reason, "problem": problem})
            })
            .collect()
    }

    pub(crate) fn upstream_wait(&self, site: &str) -> Option<String> {
        let config = self.config();
        let (name, _) = config.trackers.bound(site)?;
        Some(match self.upstreams.connecting(name) {
            true => format!(" while upstream {name} was still connecting"),
            false => format!(" waiting for upstream {name}"),
        })
    }
}

fn issue_args(key: &str) -> Value {
    json!({
        "issue_key": key,
        "fields": READ_FIELDS,
        "expand": "renderedFields",
        "comment_limit": 0,
        "update_history": false,
    })
}

fn search_args(jql: &str, fields: &str) -> Value {
    json!({"jql": jql, "fields": fields, "limit": UPSTREAM_PAGE})
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}

fn filled(value: &Value) -> bool {
    value.as_array().is_some_and(|items| !items.is_empty())
}

fn described(got: &Value) -> bool {
    let some = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
    some(&got["description"]) || some(&got["rendered_fields"]["description"])
}

fn takes(schema: &Value, args: &Value) -> bool {
    let (Some(known), Some(args)) = (schema["properties"].as_object(), args.as_object()) else { return false };
    let mut required = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str);
    args.iter().all(|(name, value)| known.get(name).is_some_and(|schema| allows(schema, value)))
        && required.all(|name| args.contains_key(name))
}

fn allows(schema: &Value, value: &Value) -> bool {
    let is = |kind: &Value| match kind.as_str() {
        Some("string") => value.is_string(),
        Some("boolean") => value.is_boolean(),
        Some("integer") => value.is_i64() || value.is_u64(),
        Some("number") => value.is_number(),
        kind => kind.is_none(),
    };
    let typed = match &schema["type"] {
        Value::Array(kinds) => kinds.iter().any(is),
        kind => is(kind),
    };
    let one_of = |name: &str| schema[name].as_array().is_none_or(|each| each.iter().any(|s| allows(s, value)));
    let least = schema["minimum"].as_f64().unwrap_or(f64::NEG_INFINITY);
    let most = schema["maximum"].as_f64().unwrap_or(f64::INFINITY);
    typed && one_of("anyOf") && one_of("oneOf") && value.as_f64().is_none_or(|n| (least..=most).contains(&n))
}

fn status(raw: &Value) -> Value {
    if raw["statusCategory"].is_object() {
        return raw.clone();
    }
    let by_name = match raw["category"].as_str().unwrap_or_default() {
        "To Do" => Some("new"),
        "In Progress" => Some("indeterminate"),
        "Done" => Some("done"),
        "No Category" => Some("undefined"),
        _ => None,
    };
    let by_color = match raw["color"].as_str().unwrap_or_default() {
        "blue-gray" => Some("new"),
        "yellow" | "inprogress" => Some("indeterminate"),
        "green" | "success" => Some("done"),
        _ => None,
    };
    let category = match (by_name, by_color) {
        (Some(name), Some(color)) if name != color => None,
        (name, color) => name.or(color),
    };
    json!({"name": raw["name"], "statusCategory": {"key": category}})
}

fn related(raw: &Value) -> Value {
    let key = raw["key"].as_str().and_then(jira_key);
    json!({"key": key, "fields": {"summary": raw["fields"]["summary"], "status": status(&raw["fields"]["status"])}})
}

fn link(raw: &Value) -> Value {
    let mut link = Map::from_iter([("type".to_string(), raw["type"].clone())]);
    for (from, to) in [("inward_issue", "inwardIssue"), ("outward_issue", "outwardIssue")] {
        if raw[from].is_object() {
            link.insert(to.into(), related(&raw[from]));
        }
    }
    Value::Object(link)
}
