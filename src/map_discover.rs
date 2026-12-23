use std::collections::BTreeSet;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::jira::{JiraRead, JiraRef, Reason, Resolved, Target, Verdict, resolve};
use crate::jira_connector::Asker;
use crate::jira_map::{JiraMapGraph, MAX_MAP_CANDIDATES, Reading};
use crate::jira_search::JiraSearch;
use crate::map_preview::{MapTarget, map_read_in_full, ticket_ref};
use crate::wf::Wf;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DiscoverArgs {
    epic: String,
    #[serde(default)]
    retry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Part {
    Map,
    Backlinks,
    Candidate,
}

struct Step<'a> {
    part: Part,
    id: &'a JiraRef,
    url: &'a str,
    read: &'a Reading,
}

impl Step<'_> {
    fn failed(&self) -> bool {
        !self.read.whole() && self.read.request.is_none()
    }

    fn name(&self) -> String {
        match self.part {
            Part::Backlinks => format!("the backlink search for {}", self.id.key),
            Part::Map | Part::Candidate => self.id.key.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadPart {
    part: Part,
    key: String,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fetched_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AskedPart {
    part: Part,
    key: String,
    url: String,
    request: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    handle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    waits_on: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FailedPart {
    part: Part,
    key: String,
    url: String,
    verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<Reason>,
    why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Progress {
    Waiting,
    Incomplete,
    Complete,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Discovery {
    status: Progress,
    membership_confirmed: bool,
    next: String,
    target: MapTarget,
    asked: Vec<AskedPart>,
    failed: Vec<FailedPart>,
    read: Vec<ReadPart>,
}

fn steps<'a>(target: &'a Target, graph: &'a JiraMapGraph) -> Vec<Step<'a>> {
    let on_map = |part, read| Step { part, id: &target.id, url: &target.url, read };
    let candidates = graph.reads.iter().map(|c| Step { part: Part::Candidate, id: &c.id, url: &c.url, read: &c.read });
    std::iter::once(on_map(Part::Map, &graph.read))
        .chain(graph.search.as_ref().map(|search| on_map(Part::Backlinks, search)))
        .chain(candidates)
        .collect()
}

fn failed_why(read: &Reading) -> String {
    let gaps: Vec<String> = read.gaps.iter().map(|g| format!("{} {}", g.field, g.why.word())).collect();
    match (read.detail.as_deref(), gaps.is_empty()) {
        (Some(detail), true) => detail.to_string(),
        (Some(detail), false) => format!("{detail} ({})", gaps.join(", ")),
        (None, _) => format!("Jira's answer left {}", gaps.join(", ")),
    }
}

fn next_step(status: Progress, confirmed: bool, d: &Discovery, graph: &JiraMapGraph, upstream: Option<&str>) -> String {
    let epic = json!(d.target.url);
    let again = format!("wf.flow.discover({{ epic: {epic} }})");
    let retry = format!("wf.flow.discover({{ epic: {epic}, retry: true }})");
    let preview = format!("wf.flow.preview({{ epic: {epic} }})");
    match status {
        Progress::Waiting => {
            let mut lines = Vec::new();
            if d.asked.iter().any(|a| a.waits_on.is_none()) {
                lines.push(format!(
                    "Answer each request in asked that has no waitsOn with wf.jira.answer as its wake says, then call \
                     {again}; a map's children are asked for only once the map and its backlink search are answered."
                ));
            }
            let others: Vec<String> = d
                .asked
                .iter()
                .filter_map(|a| a.waits_on.as_ref().map(|label| format!("{} on {label}", a.request)))
                .collect();
            if !others.is_empty() {
                lines.push(format!(
                    "Other threads were asked first ({}); their answers send no wake here, so call {again} later.",
                    others.join(", ")
                ));
            }
            if !d.failed.is_empty() {
                lines.push(format!("Once nothing waits, {retry} asks again for what failed."));
            }
            lines.join(" ")
        }
        Progress::Incomplete => {
            let mut lines = Vec::new();
            match upstream {
                _ if d.failed.is_empty() => {}
                Some(name) => lines.push(format!(
                    "Fix what failed names, then {again} reads the whole map again through upstream {name}."
                )),
                None => lines.push(format!(
                    "Fix what failed names, then {retry} asks for it again; without retry a failed connector answer \
                     is served for 5 minutes."
                )),
            }
            if !graph.gaps.is_empty() {
                let why = graph.detail.as_deref().unwrap_or("it found more candidate children than it reads");
                lines.push(format!(
                    "The map can't be read in full: {why}. A retry can't lift that limit of {MAX_MAP_CANDIDATES}."
                ));
            }
            if lines.is_empty() {
                lines.push(format!("Some reads did not finish; {again} reads the map again."));
            }
            lines.push(match confirmed {
                true => format!(
                    "{preview} works now. A start approves the children in failed too, and holds each one until Jira \
                     answers for it in full."
                ),
                false => "Until then wf.flow.start refuses the map.".to_string(),
            });
            lines.join(" ")
        }
        Progress::Complete if let Some(name) = upstream => format!(
            "Every read is complete: call {preview} now. It and wf.flow.start each read the map again through \
             upstream {name}."
        ),
        Progress::Complete => format!(
            "Every read is complete: call {preview} now. The connector's answers are served for 5 minutes, so call \
             {again} again before a start that comes later."
        ),
    }
}

impl Wf {
    pub(crate) async fn map_discover(&self, me: &str, args: DiscoverArgs) -> Result<Value> {
        self.run_config()?;
        let target = match resolve(args.epic.trim(), &self.config().trackers)? {
            Resolved::Found(target) => target,
            Resolved::Unmapped { detail, .. } => bail!("wf.flow.discover can't tell which map to read: {detail}"),
        };
        let binding = self.map_ticket_binding(me, &target)?;
        let me = me.to_string();
        let wf = self.me.upgrade().ok_or_else(|| anyhow!("Jira map discovery: the service is shutting down"))?;
        let found = tokio::spawn(async move {
            wf.discover_map(&target, Asker { thread: &me, binding: Some(binding) }, args.retry).await
        });
        Ok(serde_json::to_value(found.await??)?)
    }

    fn map_ticket_binding(&self, me: &str, target: &Target) -> Result<i64> {
        let link = self.store.link_get(me)?.filter(|l| !l.closed);
        if let Some(l) = link.as_ref().filter(|l| self.watches_map(l, &ticket_ref(&target.id))) {
            return Ok(l.binding);
        }
        let mine = match &link {
            Some(l) => format!("this thread is {}, for {}", l.label, l.identity.issue.as_deref().unwrap_or("no issue")),
            None => "this thread has no open link".to_string(),
        };
        bail!("only the open board ticket whose issue is {} can discover it, and {mine}", target.url)
    }

    async fn read_map_asking(&self, target: &Target, asker: Asker<'_>) -> Result<JiraMapGraph> {
        let mut graph = self.jira_map_graph(&target.url, Some(asker)).await?;
        if graph.read.verdict != Verdict::Inaccessible {
            let map = ticket_ref(&target.id);
            let approved = self.approved_jira(&map)?;
            self.recheck_missing(&mut graph, &map, &approved, Some(asker), None).await;
        }
        Ok(graph)
    }

    fn expire_failed(&self, target: &Target, graph: &JiraMapGraph) -> Result<bool> {
        let mut expired = false;
        for step in steps(target, graph).iter().filter(|s| s.failed()) {
            expired |= match step.part {
                Part::Backlinks => self.expire_failed_answer::<JiraSearch>(step.id)?,
                Part::Map | Part::Candidate => self.expire_failed_answer::<JiraRead>(step.id)?,
            };
        }
        Ok(expired)
    }

    fn request_ended(&self, target: &Target, graph: &JiraMapGraph) -> Result<bool> {
        for request in steps(target, graph).iter().filter_map(|s| s.read.request.as_deref()) {
            if self.store.jira_request_get(request)?.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn discover_map(&self, target: &Target, asker: Asker<'_>, retry: bool) -> Result<Discovery> {
        let mut graph = self.read_map_asking(target, asker).await?;
        if (retry && self.expire_failed(target, &graph)?) || self.request_ended(target, &graph)? {
            graph = self.read_map_asking(target, asker).await?;
        }
        let mut found = Discovery {
            status: Progress::Complete,
            membership_confirmed: map_read_in_full(&graph),
            next: String::new(),
            target: MapTarget { site: target.id.site.clone(), key: target.id.key.clone(), url: target.url.clone() },
            asked: Vec::new(),
            failed: Vec::new(),
            read: Vec::new(),
        };
        for step in steps(target, &graph) {
            let (part, key, url) = (step.part, step.id.key.clone(), step.url.to_string());
            if let Some(request) = step.read.request.clone() {
                let open = self.store.jira_request_get(&request)?;
                let other = open.as_ref().filter(|r| r.thread != asker.thread);
                let waits_on = match other {
                    Some(r) => Some(self.store.link_get(&r.thread)?.map_or_else(|| r.thread.clone(), |l| l.label)),
                    None => None,
                };
                let handle = open.filter(|_| waits_on.is_none()).and_then(|r| r.handle);
                found.asked.push(AskedPart { part, key, url, request, handle, waits_on });
            } else if step.read.whole() {
                found.read.push(ReadPart { part, key, url, fetched_at: step.read.fetched_at.clone() });
            } else {
                let (verdict, reason) = (step.read.verdict, step.read.reason);
                let why = format!("{} was not read in full: {}", step.name(), failed_why(step.read));
                found.failed.push(FailedPart { part, key, url, verdict, reason, why });
            }
        }
        found.status = match (found.asked.is_empty(), found.failed.is_empty() && found.membership_confirmed) {
            (false, _) => Progress::Waiting,
            (true, false) => Progress::Incomplete,
            (true, true) => Progress::Complete,
        };
        let config = self.config();
        let reads = steps(target, &graph);
        let to_read = reads.iter().filter(|s| found.status == Progress::Complete || s.failed());
        let upstreams: Option<BTreeSet<&str>> =
            to_read.map(|s| config.trackers.bound(&s.id.site).map(|(name, _)| name)).collect();
        let upstreams = upstreams.map(|names| names.into_iter().collect::<Vec<_>>().join(" and "));
        found.next = next_step(found.status, found.membership_confirmed, &found, &graph, upstreams.as_deref());
        Ok(found)
    }
}
