use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};

use crate::board::jira_origin;
use crate::flow_body::{RefRole, find_cycles};
use crate::jira::{
    Direction, Gap, IssueLink, JiraRead, JiraRef, MAX_RELATED, Reason, Resolved, Status, Ticket, Verdict, browse_url,
    resolve,
};
use crate::jira_connector::Asker;
use crate::jira_flow_body::{JiraFlowBody, parse_jira_body};
use crate::jira_search::JiraSearch;
use crate::wf::Wf;

pub const MAX_MAP_CANDIDATES: usize = MAX_RELATED;
const READS_AT_ONCE: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<Gap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub fetched_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub age_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub request: Option<String>,
}

impl Reading {
    pub(crate) fn whole(&self) -> bool {
        self.verdict == Verdict::Complete && self.gaps.is_empty()
    }

    pub(crate) fn of_read(r: &JiraRead) -> Reading {
        Reading {
            verdict: r.verdict,
            reason: r.reason,
            detail: r.detail.clone(),
            gaps: r.gaps.clone(),
            fetched_at: r.fetched_at.clone(),
            age_secs: r.age_secs,
            request: r.request.clone(),
        }
    }

    fn of_search(s: &JiraSearch) -> Reading {
        Reading {
            verdict: s.verdict,
            reason: s.reason,
            detail: s.detail.clone(),
            gaps: s.gaps.clone(),
            fetched_at: s.fetched_at.clone(),
            age_secs: s.age_secs,
            request: s.request.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    Listed,
    Subtask,
    Link,
    Backlink,
}

impl Evidence {
    fn claimed_by_map(self) -> bool {
        self != Evidence::Backlink
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Claim {
    Named,
    Parent,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeVia {
    Description,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapChild {
    pub site: String,
    pub key: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    pub found: Vec<Evidence>,
    pub confirmed: Vec<Claim>,
    pub read: Reading,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touches: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateRead {
    pub id: JiraRef,
    pub url: String,
    pub read: Reading,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapEdge {
    pub child: JiraRef,
    pub blocker: JiraRef,
    pub via: Vec<EdgeVia>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalBlocker {
    pub site: String,
    pub key: String,
    pub url: String,
    pub blocks: Vec<Blocked>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocked {
    pub child: JiraRef,
    pub via: Vec<EdgeVia>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "MapProblem", export_to = "MapProblem.ts"))]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    ContradictoryParents,
    Unconfirmed,
    Unreadable,
    Ambiguous,
    SelfLink,
    Cycle,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub kind: Problem,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub issue: Option<JiraRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<JiraRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub text: Option<String>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraMapGraph {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<Gap>,
    pub read: Reading,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<Reading>,
    pub children: Vec<MapChild>,
    pub edges: Vec<MapEdge>,
    pub external: Vec<ExternalBlocker>,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(skip)]
    pub unsure: Vec<JiraRef>,
    #[serde(skip)]
    pub blind: Vec<JiraRef>,
    #[serde(skip)]
    pub reads: Vec<CandidateRead>,
}

impl JiraMapGraph {
    pub fn complete(&self) -> bool {
        self.verdict == Verdict::Complete
    }

    fn unread(read: &JiraRead) -> JiraMapGraph {
        JiraMapGraph {
            site: read.site.clone(),
            key: read.key.clone(),
            url: read.url.clone(),
            summary: None,
            verdict: Verdict::Inaccessible,
            detail: None,
            gaps: Vec::new(),
            read: Reading::of_read(read),
            search: None,
            children: Vec::new(),
            edges: Vec::new(),
            external: Vec::new(),
            diagnostics: Vec::new(),
            unsure: Vec::new(),
            blind: Vec::new(),
            reads: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkRole {
    ParentOf,
    ChildOf,
    Blocks,
    BlockedBy,
}

pub(crate) fn blocks_on_links(read: &JiraRead) -> Vec<String> {
    let Some(ticket) = read.ticket.as_ref() else { return Vec::new() };
    ticket.links.iter().filter(|l| link_role(l) == Some(LinkRole::Blocks)).map(|l| l.issue.key.clone()).collect()
}

fn link_role(link: &IssueLink) -> Option<LinkRole> {
    let label = link.label.as_deref().map(|l| l.trim().to_ascii_lowercase()).unwrap_or_default();
    let phrase = label.strip_prefix("is ").unwrap_or(&label);
    let phrase = phrase.strip_prefix("a ").or_else(|| phrase.strip_prefix("the ")).unwrap_or(phrase);
    if phrase == "blocked by" || phrase == "depends on" {
        return Some(LinkRole::BlockedBy);
    }
    if label == "blocks" || phrase == "depended on by" {
        return Some(LinkRole::Blocks);
    }
    if ["parent of", "parent to", "has child"].iter().any(|p| phrase.starts_with(p)) {
        return Some(LinkRole::ParentOf);
    }
    if ["child of", "child to"].iter().any(|p| phrase.starts_with(p)) {
        return Some(LinkRole::ChildOf);
    }
    if !link.kind.trim().eq_ignore_ascii_case("blocks") {
        return None;
    }
    Some(match link.direction {
        Direction::Inward => LinkRole::BlockedBy,
        Direction::Outward => LinkRole::Blocks,
    })
}

pub(crate) fn names_only_parent(read: &JiraRead, map: &JiraRef, subtask: bool) -> bool {
    let (Some(site), Some(ticket)) = (read.site.as_deref(), read.ticket.as_ref()) else { return false };
    let on_site = |key: &str| JiraRef { site: site.to_string(), key: key.to_ascii_uppercase() };
    let body = parse_jira_body(site, description(read, ticket));
    if body.unresolved.iter().any(|u| u.role == RefRole::Parent) {
        return false;
    }
    let named = body.parents.iter().map(|p| JiraRef { site: p.site.clone(), key: p.key.to_ascii_uppercase() });
    let native = ticket.parent.as_ref().map(|p| on_site(&p.key)).filter(|p| subtask || p == map);
    let linked = ticket.links.iter().filter(|l| link_role(l) == Some(LinkRole::ChildOf)).map(|l| on_site(&l.issue.key));
    let itself = on_site(&read.key);
    let parents: Vec<JiraRef> = named.chain(native).chain(linked).filter(|p| *p != itself).collect();
    !parents.is_empty() && parents.iter().all(|p| p == map)
}

pub(crate) fn named_blockers(read: &JiraRead) -> Option<Vec<JiraRef>> {
    let (Some(site), Some(ticket)) = (read.site.as_deref(), read.ticket.as_ref()) else { return None };
    let on_site = |key: &str| JiraRef { site: site.to_string(), key: key.to_ascii_uppercase() };
    let body = parse_jira_body(site, description(read, ticket));
    if body.unresolved.iter().any(|u| u.role == RefRole::Blocker) {
        return None;
    }
    let named = body.blockers.iter().map(|b| JiraRef { site: b.site.clone(), key: b.key.to_ascii_uppercase() });
    let linked =
        ticket.links.iter().filter(|l| link_role(l) == Some(LinkRole::BlockedBy)).map(|l| on_site(&l.issue.key));
    let itself = on_site(&read.key);
    let mut out = Vec::new();
    for b in named.chain(linked).filter(|b| *b != itself) {
        push(&mut out, b);
    }
    Some(out)
}

fn rank(v: Verdict) -> u8 {
    match v {
        Verdict::Complete => 0,
        Verdict::Stale => 1,
        Verdict::Partial => 2,
        Verdict::Inaccessible => 3,
    }
}

fn soundness(v: Verdict, gaps: &[Gap]) -> Verdict {
    if v == Verdict::Inaccessible || !gaps.is_empty() { Verdict::Partial } else { v }
}

fn worse(a: Verdict, b: Verdict) -> Verdict {
    if rank(b) > rank(a) { b } else { a }
}

fn browse(id: &JiraRef) -> Option<String> {
    jira_origin(&id.site).map(|origin| browse_url(&origin, &id.key))
}

fn push<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn role_word(role: RefRole) -> &'static str {
    match role {
        RefRole::Blocker => "blocker",
        RefRole::Parent => "parent",
        RefRole::SubIssue => "child",
    }
}

fn description<'t>(read: &JiraRead, ticket: &'t Ticket) -> &'t str {
    let text = ticket.description.as_deref().unwrap_or_default();
    if read.gaps.contains(&Gap::truncated("description")) {
        return whole_lines(text);
    }
    text
}

fn whole_lines(text: &str) -> &str {
    if text.ends_with('\n') {
        return text;
    }
    let mut rest = text;
    while !rest.is_empty() {
        let (head, last) = rest.rsplit_once('\n').unwrap_or(("", rest));
        rest = head;
        let last = last.trim();
        if !(last.chars().all(|c| c == '`') || last.eq_ignore_ascii_case("{noformat}")) {
            break;
        }
    }
    rest
}

fn keys(refs: &[JiraRef]) -> String {
    refs.iter().map(|r| r.key.as_str()).collect::<Vec<_>>().join(", ")
}

struct Candidate {
    id: JiraRef,
    url: String,
    found: Vec<Evidence>,
}

impl Candidate {
    fn claimed_by_map(&self) -> bool {
        self.found.iter().any(|e| e.claimed_by_map())
    }
}

struct Member {
    id: JiraRef,
    body: JiraFlowBody,
    links: Vec<IssueLink>,
}

#[derive(Default)]
struct Wiring {
    edges: Vec<MapEdge>,
    at_edge: BTreeMap<(JiraRef, JiraRef), usize>,
    external: Vec<ExternalBlocker>,
    at_external: BTreeMap<JiraRef, usize>,
    at_blocked: BTreeMap<(JiraRef, JiraRef), usize>,
}

struct Builder<'a> {
    map: &'a JiraRef,
    verdict: Verdict,
    candidates: Vec<Candidate>,
    index: BTreeMap<JiraRef, usize>,
    diagnostics: Vec<Diagnostic>,
    unsure: Vec<JiraRef>,
    blind: Vec<JiraRef>,
    outside: Vec<(JiraRef, Vec<IssueLink>)>,
}

pub(crate) fn hides_links(read: &JiraRead) -> bool {
    read.ticket.is_none() || read.gaps.iter().any(|g| g.field == "links" || g.field == "response")
}

impl<'a> Builder<'a> {
    fn new(map: &'a JiraRef, verdict: Verdict) -> Self {
        Builder {
            map,
            verdict,
            candidates: Vec::new(),
            index: BTreeMap::new(),
            diagnostics: Vec::new(),
            unsure: Vec::new(),
            blind: Vec::new(),
            outside: Vec::new(),
        }
    }

    fn note(&mut self, kind: Problem, issue: &JiraRef, refs: Vec<JiraRef>, text: Option<String>, detail: String) {
        let d = Diagnostic { kind, issue: Some(issue.clone()), refs, text, detail };
        push(&mut self.diagnostics, d);
    }

    fn self_link(&mut self, issue: &JiraRef, role: &str) {
        let detail = format!("{} names itself as its own {role}", issue.key);
        self.note(Problem::SelfLink, issue, Vec::new(), None, detail);
    }

    fn self_refs(&mut self, issue: &JiraRef, body: &JiraFlowBody) {
        for (refs, role) in [(&body.parents, "parent"), (&body.blockers, "blocker"), (&body.children, "child")] {
            if refs.contains(issue) {
                self.self_link(issue, role);
            }
        }
    }

    fn native_self(&mut self, issue: &JiraRef, ticket: &Ticket, parent_only: bool) {
        if ticket.parent.as_ref().is_some_and(|p| p.key == issue.key) {
            self.self_link(issue, "parent");
        }
        if !parent_only && ticket.subtasks.iter().any(|s| s.key == issue.key) {
            self.self_link(issue, "child");
        }
        for link in ticket.links.iter().filter(|l| l.issue.key == issue.key) {
            let role = match link_role(link) {
                Some(LinkRole::ChildOf) => "parent",
                Some(LinkRole::ParentOf) => "child",
                Some(LinkRole::Blocks | LinkRole::BlockedBy) => "blocker",
                None => continue,
            };
            if !parent_only || role == "parent" {
                self.self_link(issue, role);
            }
        }
    }

    fn ambiguous(&mut self, issue: &JiraRef, body: &JiraFlowBody, only: Option<RefRole>) {
        for u in body.unresolved.iter().filter(|u| only.is_none_or(|role| u.role == role)) {
            let detail =
                format!("{} names a {} it can't resolve to one Jira issue: {}", issue.key, role_word(u.role), u.text);
            self.note(Problem::Ambiguous, issue, Vec::new(), Some(u.text.clone()), detail);
        }
    }

    fn found(&mut self, id: JiraRef, how: Evidence) {
        if id == *self.map {
            let map = self.map.clone();
            self.self_link(&map, "child");
            return;
        }
        if let Some(&at) = self.index.get(&id) {
            push(&mut self.candidates[at].found, how);
            return;
        }
        let Some(url) = browse(&id) else { return };
        self.index.insert(id.clone(), self.candidates.len());
        self.candidates.push(Candidate { id, url, found: vec![how] });
    }

    fn judge(&mut self, cand: &Candidate, read: &JiraRead, bound: bool) -> Option<(MapChild, Member)> {
        self.verdict = worse(self.verdict, soundness(read.verdict, &read.gaps));
        if hides_links(read) {
            push(&mut self.blind, cand.id.clone());
        }
        let unreadable = || {
            let gaps = read.gaps.iter().map(|g| format!("{} {}", g.field, g.why.word())).collect::<Vec<_>>();
            let why = match &read.detail {
                Some(detail) if bound || read.verdict != Verdict::Stale => detail.clone(),
                _ => format!("Jira's answer left {}", gaps.join(", ")),
            };
            format!("{} could not be read in full: {why}", cand.id.key)
        };
        let (Some(site), Some(ticket)) = (read.site.as_deref(), read.ticket.as_ref()) else {
            self.note(Problem::Unreadable, &cand.id, Vec::new(), None, unreadable());
            self.unsure.push(cand.id.clone());
            return None;
        };
        if read.verdict == Verdict::Partial || !read.gaps.is_empty() {
            self.note(Problem::Unreadable, &cand.id, Vec::new(), None, unreadable());
        }
        let body = parse_jira_body(site, description(read, ticket));
        let (confirmed, mut parents) = self.claims(cand, site, ticket, &body);
        let member = !confirmed.is_empty();
        if member || cand.claimed_by_map() {
            self.self_refs(&cand.id, &body);
            self.native_self(&cand.id, ticket, false);
            self.ambiguous(&cand.id, &body, None);
        } else {
            if body.parents.contains(&cand.id) {
                self.self_link(&cand.id, "parent");
            }
            self.native_self(&cand.id, ticket, true);
            self.ambiguous(&cand.id, &body, Some(RefRole::Parent));
        }
        parents.retain(|p| *p != cand.id);
        let others: Vec<JiraRef> = parents.iter().filter(|p| *p != self.map).cloned().collect();
        match (member, others.is_empty()) {
            (true, false) => {
                let detail =
                    format!("{} names {} as its parents, not {} alone", cand.id.key, keys(&parents), self.map.key);
                self.note(Problem::ContradictoryParents, &cand.id, parents, None, detail);
            }
            (false, false) if cand.claimed_by_map() => {
                let detail =
                    format!("{} names {} as its parent, but {} claims it", cand.id.key, keys(&parents), self.map.key);
                self.note(Problem::ContradictoryParents, &cand.id, parents, None, detail);
            }
            (false, true) if cand.claimed_by_map() => {
                let detail =
                    format!("{} claims {} as a child, but {} names no parent", self.map.key, cand.id.key, cand.id.key);
                self.note(Problem::Unconfirmed, &cand.id, Vec::new(), None, detail);
            }
            _ => {}
        }
        if !member {
            if read.verdict != Verdict::Complete || !read.gaps.is_empty() {
                self.unsure.push(cand.id.clone());
            }
            self.outside.push((cand.id.clone(), ticket.links.clone()));
            return None;
        }
        let child = MapChild {
            site: cand.id.site.clone(),
            key: cand.id.key.clone(),
            url: cand.url.clone(),
            summary: ticket.summary.clone(),
            status: ticket.status.clone(),
            found: cand.found.clone(),
            confirmed,
            read: Reading::of_read(read),
            track: body.track.clone(),
            priority: body.priority.clone(),
            touches: body.touches.clone(),
        };
        Some((child, Member { id: cand.id.clone(), body, links: ticket.links.clone() }))
    }

    fn claims(&self, cand: &Candidate, site: &str, ticket: &Ticket, body: &JiraFlowBody) -> (Vec<Claim>, Vec<JiraRef>) {
        let on_site = |key: &str| JiraRef { site: site.to_string(), key: key.to_string() };
        let mut parents = Vec::new();
        let mut confirmed = Vec::new();
        for p in &body.parents {
            if p == self.map {
                push(&mut confirmed, Claim::Named);
            }
            push(&mut parents, p.clone());
        }
        if let Some(native) = ticket.parent.as_ref().map(|p| on_site(&p.key)) {
            if native == *self.map {
                push(&mut confirmed, Claim::Parent);
            }
            if native == *self.map || cand.found.contains(&Evidence::Subtask) {
                push(&mut parents, native);
            }
        }
        for link in ticket.links.iter().filter(|l| link_role(l) == Some(LinkRole::ChildOf)) {
            let to = on_site(&link.issue.key);
            if to == *self.map {
                push(&mut confirmed, Claim::Link);
            }
            push(&mut parents, to);
        }
        (confirmed, parents)
    }

    fn wire(&mut self, members: &[Member]) -> Wiring {
        let ids: BTreeSet<JiraRef> = members.iter().map(|m| m.id.clone()).collect();
        let mut w = Wiring::default();
        for m in members {
            for b in &m.body.blockers {
                self.depend(&ids, &mut w, &m.id, b, EdgeVia::Description);
            }
            for link in &m.links {
                let other = JiraRef { site: m.id.site.clone(), key: link.issue.key.clone() };
                match link_role(link) {
                    Some(LinkRole::BlockedBy) => self.depend(&ids, &mut w, &m.id, &other, EdgeVia::Link),
                    Some(LinkRole::Blocks) if ids.contains(&other) => {
                        self.depend(&ids, &mut w, &other, &m.id, EdgeVia::Link)
                    }
                    _ => {}
                }
            }
        }
        for (id, links) in std::mem::take(&mut self.outside) {
            for link in links.iter().filter(|l| link_role(l) == Some(LinkRole::Blocks)) {
                let other = JiraRef { site: id.site.clone(), key: link.issue.key.clone() };
                if ids.contains(&other) {
                    self.depend(&ids, &mut w, &other, &id, EdgeVia::Link);
                }
            }
        }
        w
    }

    fn depend(&mut self, ids: &BTreeSet<JiraRef>, w: &mut Wiring, child: &JiraRef, blocker: &JiraRef, via: EdgeVia) {
        if child == blocker {
            self.self_link(child, "blocker");
            return;
        }
        if ids.contains(blocker) {
            let pair = (child.clone(), blocker.clone());
            let at = *w.at_edge.entry(pair).or_insert_with(|| {
                w.edges.push(MapEdge { child: child.clone(), blocker: blocker.clone(), via: Vec::new() });
                w.edges.len() - 1
            });
            push(&mut w.edges[at].via, via);
            return;
        }
        let at = match w.at_external.get(blocker) {
            Some(&at) => at,
            None => {
                let Some(url) = browse(blocker) else { return };
                let (site, key) = (blocker.site.clone(), blocker.key.clone());
                w.external.push(ExternalBlocker { site, key, url, blocks: Vec::new() });
                w.at_external.insert(blocker.clone(), w.external.len() - 1);
                w.external.len() - 1
            }
        };
        let blocks = &mut w.external[at].blocks;
        let pair = (blocker.clone(), child.clone());
        let at = *w.at_blocked.entry(pair).or_insert_with(|| {
            blocks.push(Blocked { child: child.clone(), via: Vec::new() });
            blocks.len() - 1
        });
        push(&mut blocks[at].via, via);
    }

    fn cycles(&mut self, members: &[Member], edges: &[MapEdge]) {
        let id = |r: &JiraRef| format!("{}\u{0}{}", r.site, r.key);
        let named: BTreeMap<String, JiraRef> = members.iter().map(|m| (id(&m.id), m.id.clone())).collect();
        let nodes: Vec<String> = named.keys().cloned().collect();
        let pairs: Vec<(String, String)> = edges.iter().map(|e| (id(&e.child), id(&e.blocker))).collect();
        for comp in find_cycles(&nodes, &pairs) {
            let path: Vec<JiraRef> = comp.cycle.iter().filter_map(|n| named.get(n).cloned()).collect();
            let all: Vec<JiraRef> = comp.all_nodes.iter().filter_map(|n| named.get(n).cloned()).collect();
            let Some(first) = path.first().cloned() else { continue };
            let mut detail = format!(
                "dependency cycle: {} -> {}",
                path.iter().map(|r| r.key.as_str()).collect::<Vec<_>>().join(" -> "),
                first.key
            );
            let extra: Vec<&str> = all.iter().filter(|r| !path.contains(r)).map(|r| r.key.as_str()).collect();
            if !extra.is_empty() {
                detail.push_str(&format!(" (and {})", extra.join(", ")));
            }
            push(
                &mut self.diagnostics,
                Diagnostic { kind: Problem::Cycle, issue: None, refs: all, text: None, detail },
            );
        }
    }
}

impl Wf {
    pub async fn jira_map_graph(&self, raw: &str, asker: Option<Asker<'_>>) -> Result<JiraMapGraph> {
        self.jira_map_graph_until(raw, asker, None).await
    }

    pub async fn jira_map_graph_until(
        &self,
        raw: &str,
        asker: Option<Asker<'_>>,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<JiraMapGraph> {
        let read = match deadline {
            Some(at) => match tokio::time::timeout_at(at, self.read_jira_for(raw, asker)).await {
                Ok(res) => res?,
                Err(_) => match resolve(raw, &self.config().trackers)? {
                    Resolved::Found(t) if let Some(wait) = self.upstream_wait(&t.id.site) => {
                        t.inaccessible(Reason::Unreachable, format!("it timed out{wait}"))
                    }
                    _ => anyhow::bail!("reading {raw} from Jira timed out"),
                },
            },
            None => self.read_jira_for(raw, asker).await?,
        };
        let (Some(site), Some(ticket)) = (read.site.clone(), read.ticket.as_ref()) else {
            return Ok(JiraMapGraph::unread(&read));
        };
        let map = JiraRef { site, key: read.key.clone() };
        let mut b = Builder::new(&map, soundness(read.verdict, &read.gaps));
        let body = parse_jira_body(&map.site, description(&read, ticket));
        b.self_refs(&map, &body);
        b.native_self(&map, ticket, false);
        b.ambiguous(&map, &body, None);
        for child in &body.children {
            b.found(child.clone(), Evidence::Listed);
        }
        let on_map = |key: &str| JiraRef { site: map.site.clone(), key: key.to_string() };
        for sub in &ticket.subtasks {
            b.found(on_map(&sub.key), Evidence::Subtask);
        }
        for link in ticket.links.iter().filter(|l| link_role(l) == Some(LinkRole::ParentOf)) {
            b.found(on_map(&link.issue.key), Evidence::Link);
        }
        let search = match deadline {
            Some(at) => match tokio::time::timeout_at(at, self.search_jira_backlinks(&map, asker)).await {
                Ok(res) => res?,
                Err(_) => {
                    let wait = self.upstream_wait(&map.site).unwrap_or_default();
                    return Ok(JiraMapGraph {
                        site: Some(map.site.clone()),
                        key: map.key.clone(),
                        url: read.url.clone(),
                        summary: ticket.summary.clone(),
                        verdict: Verdict::Partial,
                        detail: None,
                        gaps: Vec::new(),
                        read: Reading::of_read(&read),
                        search: Some(Reading {
                            verdict: Verdict::Inaccessible,
                            reason: None,
                            detail: Some(format!("backlink search timed out{wait}; preview and retry")),
                            gaps: Vec::new(),
                            fetched_at: None,
                            age_secs: None,
                            request: None,
                        }),
                        children: Vec::new(),
                        edges: Vec::new(),
                        external: Vec::new(),
                        diagnostics: b.diagnostics,
                        unsure: b.unsure,
                        blind: b.blind,
                        reads: Vec::new(),
                    });
                }
            },
            None => self.search_jira_backlinks(&map, asker).await?,
        };
        b.verdict = worse(b.verdict, soundness(search.verdict, &search.gaps));
        for c in &search.candidates {
            b.found(on_map(&c.key), Evidence::Backlink);
        }

        let (mut gaps, mut detail) = (Vec::new(), None);
        let mut candidates = std::mem::take(&mut b.candidates);
        if candidates.len() > MAX_MAP_CANDIDATES {
            detail = Some(format!(
                "it found {} candidate children and read the first {MAX_MAP_CANDIDATES}",
                candidates.len()
            ));
            candidates.truncate(MAX_MAP_CANDIDATES);
            gaps.push(Gap::truncated("candidates"));
            b.verdict = worse(b.verdict, Verdict::Partial);
        }
        let urls: Vec<(usize, String)> = candidates.iter().enumerate().map(|(i, c)| (i, c.url.clone())).collect();
        let mut s = stream::iter(urls)
            .map(|(i, url)| async move { (i, self.read_jira_for(&url, asker).await) })
            .buffer_unordered(READS_AT_ONCE);
        let mut slots: Vec<Option<JiraRead>> = (0..candidates.len()).map(|_| None).collect();
        let mut received = 0usize;
        let mut timed_out = false;
        while received < candidates.len() {
            let next = match deadline {
                Some(at) => match tokio::time::timeout_at(at, s.next()).await {
                    Ok(item) => item,
                    Err(_) => {
                        timed_out = true;
                        break;
                    }
                },
                None => s.next().await,
            };
            match next {
                Some((i, Ok(r))) => {
                    slots[i] = Some(r);
                    received += 1;
                }
                Some((_, Err(e))) => return Err(e),
                None => break,
            }
        }

        let wait = self.upstream_wait(&map.site).filter(|_| timed_out).unwrap_or_default();
        let mut children = Vec::new();
        let mut members = Vec::new();
        let mut reads = Vec::new();
        let mut missing_count = 0usize;
        let config = self.config();
        for (cand, slot) in candidates.iter().zip(slots) {
            if let Some(child_read) = slot {
                let read = Reading::of_read(&child_read);
                reads.push(CandidateRead { id: cand.id.clone(), url: cand.url.clone(), read });
                let bound = config.trackers.bound(&cand.id.site).is_some();
                if let Some((child, member)) = b.judge(cand, &child_read, bound) {
                    children.push(child);
                    members.push(member);
                }
            } else if timed_out {
                missing_count += 1;
                b.unsure.push(cand.id.clone());
                b.blind.push(cand.id.clone());
                b.note(
                    Problem::Unreadable,
                    &cand.id,
                    Vec::new(),
                    None,
                    format!("reading {} from Jira timed out{wait}", cand.id.key),
                );
            }
        }
        if missing_count > 0 {
            gaps.push(Gap::truncated("candidates"));
            b.verdict = worse(b.verdict, Verdict::Partial);
            if detail.is_none() {
                detail = Some(format!(
                    "reading {} candidate {} timed out{wait}; preview and retry",
                    missing_count,
                    if missing_count == 1 { "child" } else { "children" }
                ));
            }
        }
        let Wiring { edges, external, .. } = b.wire(&members);
        b.cycles(&members, &edges);
        Ok(JiraMapGraph {
            site: Some(map.site.clone()),
            key: map.key.clone(),
            url: read.url.clone(),
            summary: ticket.summary.clone(),
            verdict: b.verdict,
            detail,
            gaps,
            read: Reading::of_read(&read),
            search: Some(Reading::of_search(&search)),
            children,
            edges,
            external,
            diagnostics: b.diagnostics,
            unsure: b.unsure,
            blind: b.blind,
            reads,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jira::Related;

    fn role(kind: &str, direction: Direction, label: Option<&str>) -> Option<LinkRole> {
        let issue = Related { key: "PROJ-2".into(), url: String::new(), summary: None, status: None };
        link_role(&IssueLink { kind: kind.into(), direction, label: label.map(String::from), issue })
    }

    #[test]
    fn a_cut_description_keeps_only_lines_before_the_cut() {
        assert_eq!(whole_lines("Part of PROJ-1\nBlocked by: PROJ-12"), "Part of PROJ-1");
        assert_eq!(whole_lines("a\n{noformat}\n## Flow\n- Parent: PROJ-1\n{noformat}"), "a\n{noformat}\n## Flow");
        assert_eq!(whole_lines("a\n- ```\n  Blocked by: PROJ-1\n  ```"), "a\n- ```");
        assert_eq!(whole_lines("a\nPart of PROJ-1\n"), "a\nPart of PROJ-1\n");
        assert_eq!(
            whole_lines("a\n{noformat}\n- Parent: PROJ-1\n{noformat}\n"),
            "a\n{noformat}\n- Parent: PROJ-1\n{noformat}\n"
        );
        assert_eq!(whole_lines("a\nsee `PROJ-1`"), "a");
        assert_eq!(whole_lines("PROJ-1"), "");
        assert_eq!(whole_lines("PROJ-1\n```"), "");
    }

    #[test]
    fn reads_link_roles_from_labels_then_the_blocks_type() {
        use Direction::{Inward, Outward};
        assert_eq!(role("Blocks", Inward, Some("is blocked by")), Some(LinkRole::BlockedBy));
        assert_eq!(role("Blocks", Outward, Some("Blocks")), Some(LinkRole::Blocks));
        assert_eq!(role("Blocks", Inward, Some("waits for")), Some(LinkRole::BlockedBy));
        assert_eq!(role("blocks", Outward, None), Some(LinkRole::Blocks));
        assert_eq!(role("Dependency", Outward, Some("depends on")), Some(LinkRole::BlockedBy));
        assert_eq!(role("Dependency", Inward, Some("is depended on by")), Some(LinkRole::Blocks));
        assert_eq!(role("Hierarchy", Outward, Some("is the parent of")), Some(LinkRole::ParentOf));
        assert_eq!(role("Parent-Child", Outward, Some("has child")), Some(LinkRole::ParentOf));
        assert_eq!(role("Hierarchy", Inward, Some("is a child of")), Some(LinkRole::ChildOf));
        assert_eq!(role("Relates", Outward, Some("relates to")), None);
        assert_eq!(role("Cloners", Inward, Some("is cloned by")), None);
    }
}
