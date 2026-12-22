use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Issue, LaunchArgs, gh_name, parse_github_issue_only};
use crate::clock::local_clock;
use crate::codehost::{ChangeRef, State};
use crate::flow::{BLOCKED_BY, CODE_DEP, FILE_CONFLICT, PARENT, SOURCE_BODY, canonical_dismissed_edge_key};
use crate::flow_body;
use crate::github::{
    self, EnsureLabelOutcome, GraphQlError, IssueNode, IssueNodeRef, IssueStatusOutcome, LabelNode, LabelSpec,
    LinkOutcome, RepoNode, UnlinkOutcome,
};
use crate::harness::ReadThread;
use crate::open_issue::{IssueAt, Settled};
use crate::report_state::{self, ReportGithub, ReportRead, ReportState};
use crate::store::{Identity, LinkPr, LoosePr, NewIssue, ReportTargets};
use crate::triage::{self, Disposition, Ended, Evidence, Lead, RouteKind, Triage, TriageReason, TriageRoute};
use crate::wf::{NO_CALLER, WATCHER, Wf};

const MAX_TITLE: usize = 300;
const MAX_NOTE: usize = 2000;
const MAX_LABEL: usize = 50;
pub(crate) const MAX_GRAPHQL_ISSUE_NUMBER: u64 = i32::MAX as u64;

const COLOR_TRACK: &str = "1d76db";
const COLOR_PRIORITY_HIGH: &str = "b60205";
const COLOR_PRIORITY_MEDIUM: &str = "fbca04";
const COLOR_PRIORITY_LOW: &str = "0e8a16";
const COLOR_QUEUE: &str = "0e8a16";
const COLOR_DEFAULT: &str = "ededed";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssueArgs {
    pub url: String,
    pub title: Option<String>,
    pub note: Option<String>,
    #[serde(default, rename = "blockedBy")]
    pub blocked_by: Option<Vec<String>>,
    pub parent: Option<String>,
    pub track: Option<String>,
    pub priority: Option<String>,
    pub sync: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssueStatusArgs {
    pub url: String,
    pub status: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileIssuesArgs {
    pub repo: Option<String>,
    pub parent: Option<String>,
    pub track: Option<String>,
    pub priority: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    pub queue: Option<bool>,
    pub report: Option<bool>,
    pub sync: Option<bool>,
    pub issues: Vec<FileIssueItem>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileIssueItem {
    pub id: Option<String>,
    pub repo: Option<String>,
    pub title: String,
    pub body: Option<String>,
    #[serde(default, rename = "blockedBy")]
    pub blocked_by: Vec<String>,
    pub parent: Option<String>,
    pub track: Option<String>,
    pub priority: Option<String>,
    #[serde(default)]
    pub touches: Vec<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    pub queue: Option<bool>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkReport {
    #[serde(rename = "ref")]
    pub reference: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip)]
    pub(crate) op: Option<&'static str>,
    #[serde(skip)]
    pub(crate) permission: bool,
}

impl LinkReport {
    fn ok(reference: String, status: &'static str) -> Self {
        Self { reference, status, error: None, op: None, permission: false }
    }

    fn err(reference: String, op: &'static str, err: &GraphQlError) -> Self {
        Self { reference, status: "error", error: Some(err.message.clone()), op: Some(op), permission: err.permission }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLinkResult {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub permission: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conflict: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_parent: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLinkError {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
    pub op: &'static str,
    pub message: String,
    pub permission: bool,
    pub conflict: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_parent: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLinksResponse {
    pub ok: bool,
    pub total: usize,
    pub synced: usize,
    pub already_linked: usize,
    pub failed: usize,
    pub results: Vec<SyncLinkResult>,
    pub errors: Vec<SyncLinkError>,
    pub flow: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelReport {
    pub name: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WiringError {
    pub op: &'static str,
    pub target: String,
    pub message: String,
    pub permission: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WiringReport {
    pub ok: bool,
    pub blocked_by: Vec<LinkReport>,
    pub parent: Option<LinkReport>,
    pub labels: Vec<LabelReport>,
    pub errors: Vec<WiringError>,
}

#[derive(Clone, Debug)]
pub(crate) struct DesiredLabel {
    pub(crate) name: String,
    pub(crate) alt_name: Option<String>,
    pub(crate) color: &'static str,
    pub(crate) description: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub(crate) struct WiringPlan {
    pub(crate) blocked_by: Vec<(String, u64)>,
    pub(crate) parent: Option<(String, u64)>,
    pub(crate) replace_parent: bool,
    pub(crate) labels: Vec<DesiredLabel>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlowEdgeArgs {
    pub action: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    #[serde(default)]
    pub replace_parent: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowEdgeResponse {
    pub ok: bool,
    pub action: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub permission: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conflict: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_parent: Option<String>,
    pub flow: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_error: Option<String>,
}

fn deserialize_patch_string<'de, D>(de: D) -> std::result::Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(de).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlowIssueUpdateArgs {
    pub issue: String,
    #[serde(default, deserialize_with = "deserialize_patch_string")]
    pub track: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_patch_string")]
    pub priority: Option<Option<String>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowIssueUpdateResponse {
    pub ok: bool,
    pub issue: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Option<String>>,
    pub labels: Vec<LabelReport>,
    pub errors: Vec<WiringError>,
    pub flow: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlowOptInArgs {
    pub issue: String,
    pub on: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowOptInResponse {
    pub ok: bool,
    pub issue: String,
    pub on: bool,
    pub label: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub permission: bool,
    pub labels: Vec<LabelReport>,
    pub errors: Vec<WiringError>,
    pub flow: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_error: Option<String>,
}

pub(crate) const OPT_IN_MOVED: &str = "readMovedIssue";

pub(crate) struct OptInOutcome {
    pub(crate) issue: String,
    pub(crate) status: &'static str,
    pub(crate) refused: Option<&'static str>,
    pub(crate) labels: Vec<LabelReport>,
    pub(crate) errors: Vec<WiringError>,
}

impl OptInOutcome {
    fn refused(issue: String, why: &'static str) -> Self {
        Self { issue, status: "refused", refused: Some(why), labels: Vec::new(), errors: Vec::new() }
    }

    fn failed(issue: String, error: WiringError) -> Self {
        Self { issue, status: "error", refused: None, labels: Vec::new(), errors: vec![error] }
    }

    pub(crate) fn ok(&self) -> bool {
        self.errors.is_empty() && self.refused.is_none()
    }

    pub(crate) fn error(&self) -> Option<String> {
        self.errors.first().map(|e| e.message.clone()).or(self.refused.map(String::from))
    }

    pub(crate) fn permission(&self) -> bool {
        self.errors.iter().any(|e| e.permission)
    }
}

pub(crate) struct FlowLabelEdit {
    pub(crate) track: Option<Option<String>>,
    pub(crate) priority: Option<Option<&'static str>>,
}

impl FlowLabelEdit {
    pub(crate) fn new(track: Option<Option<String>>, priority: Option<Option<String>>, ctx: &str) -> Result<Self> {
        Ok(Self {
            track: track.map(|t| normalize_track(t, ctx)).transpose()?,
            priority: priority.map(|p| normalize_priority(p, ctx)).transpose()?,
        })
    }
}

pub(crate) fn flow_issue_target(raw: &str, ctx: &str) -> Result<(String, u64)> {
    let parsed = parse_github_issue_only(raw.trim()).ok_or_else(|| {
        anyhow!("{ctx}: issue {raw:?} is not a GitHub issue; use <owner>/<repo>#<n> or a GitHub issue URL")
    })?;
    let (owner, repo, number) = parsed.github_parts().expect("GitHub issue has parts");
    if number == 0 || number > MAX_GRAPHQL_ISSUE_NUMBER {
        bail!("{ctx}: issue {raw:?} has an out-of-range issue number");
    }
    Ok((format!("{owner}/{repo}"), number))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FlowMeta {
    pub(crate) parent: Option<String>,
    pub(crate) blocked_by: Vec<String>,
    pub(crate) track: Option<String>,
    pub(crate) priority: Option<&'static str>,
    pub(crate) touches: Vec<String>,
}

impl FlowMeta {
    fn is_empty(&self) -> bool {
        self.parent.is_none()
            && self.blocked_by.is_empty()
            && self.track.is_none()
            && self.priority.is_none()
            && self.touches.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BatchRef {
    Local(usize),
    External(String, u64),
}

struct PlannedIssue {
    input_index: usize,
    id: Option<String>,
    repo: String,
    title: String,
    body: Option<String>,
    blocked_by: Vec<BatchRef>,
    parent: Option<BatchRef>,
    track: Option<String>,
    priority: Option<&'static str>,
    touches: Vec<String>,
    labels: Vec<String>,
    queue: bool,
    note: Option<String>,
}

pub(crate) struct WireCaches {
    pub(crate) nodes: HashMap<(String, u64), IssueNode>,
    pub(crate) labels: HashMap<(String, String), LabelNode>,
}

impl WireCaches {
    pub(crate) fn new() -> Self {
        Self { nodes: HashMap::new(), labels: HashMap::new() }
    }
}

pub fn issue_key(i: &Issue) -> String {
    i.slug().to_ascii_lowercase()
}

pub(crate) fn node_cache_key(repo: &str, number: u64) -> (String, u64) {
    (repo.to_ascii_lowercase(), number)
}

pub(crate) fn ref_slug(repo: &str, number: u64) -> String {
    format!("{repo}#{number}")
}

fn format_flow_ref(item_repo: &str, target_repo: &str, number: u64) -> String {
    if item_repo.eq_ignore_ascii_case(target_repo) { format!("#{number}") } else { format!("{target_repo}#{number}") }
}

fn is_track_prefix_label(name: &str) -> bool {
    name.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("track:")) && !name[6..].trim().is_empty()
}

fn is_priority_prefix_label(name: &str) -> bool {
    let Some(head) = name.get(..9) else { return false };
    if !head.eq_ignore_ascii_case("priority:") {
        return false;
    }
    matches!(name[9..].trim().to_ascii_lowercase().as_str(), "high" | "medium" | "low")
}

fn priority_color(priority: &str) -> &'static str {
    match priority {
        "high" => COLOR_PRIORITY_HIGH,
        "medium" => COLOR_PRIORITY_MEDIUM,
        _ => COLOR_PRIORITY_LOW,
    }
}

fn text_for(method: &str, s: Option<String>, what: &str, max: usize) -> Result<Option<String>> {
    let Some(s) = s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else { return Ok(None) };
    if s.chars().count() > max {
        bail!("{method}: {what} is over {max} chars");
    }
    Ok(Some(s))
}

fn parse_repo_name(raw: &str, method: &str, field: &str) -> Result<String> {
    let trimmed = raw.trim();
    let Some((owner, name)) = trimmed.split_once('/').filter(|(o, n)| gh_name(o) && gh_name(n)) else {
        bail!("{method}: {field} {raw:?} is not an owner/name repository");
    };
    Ok(format!("{owner}/{name}"))
}

pub(crate) fn parse_github_ref(raw: &str, default_repo: &str, method: &str, field: &str) -> Result<(String, u64)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("{method}: {field} must not be empty");
    }
    if let Some(num_str) = trimmed
        .strip_prefix('#')
        .or_else(|| (!trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit())).then_some(trimmed))
    {
        let number = num_str
            .parse::<u64>()
            .ok()
            .filter(|&n| n > 0 && n <= MAX_GRAPHQL_ISSUE_NUMBER)
            .ok_or_else(|| anyhow!("{method}: {field} {raw:?} is not a valid GitHub issue number"))?;
        return Ok((default_repo.to_string(), number));
    }
    let issue = parse_github_issue_only(trimmed).ok_or_else(|| {
        anyhow!(
            "{method}: {field} {raw:?} is not a GitHub issue; use #N, <owner>/<repo>#<n>, or https://github.com/<owner>/<repo>/issues/<n>"
        )
    })?;
    let (owner, repo, number) = issue.github_parts().expect("GitHub issue has owner, repo and number");
    if number == 0 || number > MAX_GRAPHQL_ISSUE_NUMBER {
        bail!("{method}: {field} {raw:?} has an out-of-range GitHub issue number");
    }
    Ok((format!("{owner}/{repo}"), number))
}

pub(crate) fn normalize_priority(raw: Option<String>, method: &str) -> Result<Option<&'static str>> {
    let Some(raw) = raw else { return Ok(None) };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let lower = trimmed.to_ascii_lowercase();
    let val = lower.strip_prefix("priority:").map_or(lower.as_str(), str::trim);
    match val {
        "high" => Ok(Some("high")),
        "medium" => Ok(Some("medium")),
        "low" => Ok(Some("low")),
        _ => bail!("{method}: priority must be \"high\", \"medium\", or \"low\", got {raw:?}"),
    }
}

pub(crate) fn normalize_track(raw: Option<String>, method: &str) -> Result<Option<String>> {
    let Some(raw) = raw else { return Ok(None) };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        bail!("{method}: track must be a single line");
    }
    let slug =
        if trimmed.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("track:")) { trimmed[6..].trim() } else { trimmed };
    if slug.is_empty() {
        bail!("{method}: track must not be empty");
    }
    let label = format!("track: {slug}");
    if label.chars().count() > MAX_LABEL {
        bail!("{method}: track label {label:?} is over {MAX_LABEL} chars");
    }
    Ok(Some(slug.to_string()))
}

fn normalize_label(raw: &str, method: &str) -> Result<Option<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        bail!("{method}: label {raw:?} must be a single line");
    }
    if trimmed.chars().count() > MAX_LABEL {
        bail!("{method}: label {trimmed:?} is over {MAX_LABEL} chars");
    }
    Ok(Some(trimmed.to_string()))
}

fn normalize_touches(raw: Vec<String>, method: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains(',') || trimmed.contains(';') {
            bail!("{method}: touches path {entry:?} must be a single path without newlines, commas, or semicolons");
        }
        if !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    Ok(out)
}

pub(crate) fn desired_labels(
    track: Option<&str>,
    priority: Option<&str>,
    opt_in_label: Option<&str>,
    extra: &[String],
) -> Vec<DesiredLabel> {
    let mut out: Vec<DesiredLabel> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |item: DesiredLabel| {
        let key = item.name.to_ascii_lowercase();
        let alt_key = item.alt_name.as_deref().map(str::to_ascii_lowercase);
        if seen.contains(&key) || alt_key.as_ref().is_some_and(|a| seen.contains(a)) {
            return;
        }
        seen.insert(key);
        if let Some(a) = alt_key {
            seen.insert(a);
        }
        out.push(item);
    };
    if let Some(slug) = track {
        push(DesiredLabel {
            name: format!("track: {slug}"),
            alt_name: Some(format!("track:{slug}")),
            color: COLOR_TRACK,
            description: Some("Flow track"),
        });
    }
    if let Some(p) = priority {
        push(DesiredLabel {
            name: format!("priority: {p}"),
            alt_name: Some(format!("priority:{p}")),
            color: priority_color(p),
            description: Some("Flow priority"),
        });
    }
    if let Some(opt) = opt_in_label {
        push(DesiredLabel {
            name: opt.to_string(),
            alt_name: None,
            color: COLOR_QUEUE,
            description: Some("Flow queue opt-in"),
        });
    }
    for l in extra {
        push(DesiredLabel { name: l.clone(), alt_name: None, color: COLOR_DEFAULT, description: None });
    }
    out
}

pub(crate) fn render_flow_block(meta: &FlowMeta) -> String {
    if meta.is_empty() {
        return String::new();
    }
    let mut lines = vec!["## Flow".to_string()];
    if let Some(parent) = &meta.parent {
        lines.push(format!("- Parent: {parent}"));
    }
    if !meta.blocked_by.is_empty() {
        lines.push(format!("- Blocked by: {}", meta.blocked_by.join(", ")));
    }
    if let Some(track) = &meta.track {
        lines.push(format!("- Track: {track}"));
    }
    if let Some(priority) = meta.priority {
        lines.push(format!("- Priority: {priority}"));
    }
    if !meta.touches.is_empty() {
        let formatted: Vec<String> =
            meta.touches.iter().map(|p| if p.contains('`') { p.clone() } else { format!("`{p}`") }).collect();
        lines.push(format!("- Touches: {}", formatted.join(", ")));
    }
    lines.join("\n")
}

fn remaining_body_outside_replaced_flow(raw: &str, will_write_flow: bool) -> String {
    if !will_write_flow {
        return raw.to_string();
    }
    let trimmed = raw.trim_end();
    if let Some((start, end)) = flow_body::inspect_flow_body(trimmed).section {
        let lines: Vec<&str> = trimmed.lines().collect();
        let prefix = lines[..start].join("\n");
        let suffix = lines[end..].join("\n");
        let mut out = String::new();
        if !prefix.trim().is_empty() {
            out.push_str(prefix.trim_end());
        }
        if !suffix.trim().is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(suffix.trim_start_matches(['\n', '\r']));
        }
        return out;
    }
    trimmed.to_string()
}

pub(crate) fn merge_flow_body(body: Option<&str>, meta: &FlowMeta) -> String {
    let raw = body.unwrap_or_default();
    if meta.is_empty() {
        return raw.to_string();
    }
    let block = render_flow_block(meta);
    if raw.trim().is_empty() {
        return block;
    }
    let trimmed = raw.trim_end();
    let layout = flow_body::inspect_flow_body(trimmed);
    if let Some((start, end)) = layout.section {
        let lines: Vec<&str> = trimmed.lines().collect();
        let prefix = lines[..start].join("\n");
        let suffix = lines[end..].join("\n");
        let prefix_trimmed = prefix.trim_end();
        let suffix_trimmed = suffix.trim_start_matches(['\n', '\r']);
        let mut out = String::new();
        if !prefix_trimmed.is_empty() {
            out.push_str(prefix_trimmed);
            out.push_str("\n\n");
        }
        out.push_str(&block);
        if !suffix_trimmed.is_empty() {
            out.push_str("\n\n");
            out.push_str(suffix_trimmed.trim_end());
        }
        return out;
    }
    let mut out = trimmed.to_string();
    if let Some((ch, len)) = layout.unclosed_fence {
        out.push('\n');
        for _ in 0..len {
            out.push(ch as char);
        }
    }
    if layout.unclosed_comment {
        out.push_str("\n-->");
    }
    out.push_str("\n\n");
    out.push_str(&block);
    out
}

fn seq_of(id: &str) -> Result<i64> {
    id.strip_prefix('n')
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| anyhow!("no new issue {id:?}; new issue ids look like n3"))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchNewIssueConfirm {
    pub target: Option<String>,
    pub node_id: Option<String>,
    pub relaunch: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ReportLaunchCheck {
    pub(crate) id: String,
    pub(crate) seq: i64,
    pub(crate) confirm: LaunchNewIssueConfirm,
    pub(crate) expected_target: String,
    pub(crate) expected_node: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CoverKind {
    Merged,
    Pr,
    Worker,
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct IssueCover {
    pub kind: CoverKind,
    pub ticket: String,
    pub ticket_thread: String,
    pub worker: String,
    pub thread: String,
    pub link: Option<String>,
    pub status: Option<String>,
    pub pr: Value,
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NewIssueView {
    #[serde(flatten)]
    pub issue: NewIssue,
    pub id: String,
    pub at_local: String,
    pub dismissed: bool,
    pub dismissed_at_local: Option<String>,
    pub checked_at_local: Option<String>,
    pub covered_by: Vec<IssueCover>,
    #[serde(flatten)]
    pub triage: Triage,
}

impl NewIssueView {
    fn new(seq: i64, issue: NewIssue, covered_by: Vec<IssueCover>, triage: Triage) -> Self {
        Self {
            id: format!("n{seq}"),
            at_local: local_clock(&issue.at),
            dismissed: issue.dismissed_at.is_some(),
            dismissed_at_local: issue.dismissed_at.as_deref().map(local_clock),
            checked_at_local: issue.github.checked_at.as_deref().map(local_clock),
            covered_by,
            triage,
            issue,
        }
    }
}

#[derive(Default)]
struct Work {
    covers: Vec<(At, u8, IssueCover)>,
    leads: Vec<(At, Lead)>,
    ended: Vec<(At, Ended)>,
}

#[derive(Clone, Debug)]
struct At {
    key: String,
    node: Option<String>,
}

impl At {
    fn new(key: String, node: Option<String>) -> At {
        At { key, node }
    }

    fn about(&self, keys: &[String], node: Option<&str>) -> bool {
        self.node.as_deref().zip(node).map_or_else(|| keys.contains(&self.key), |(a, b)| a == b)
    }
}

impl Work {
    fn covered_by(&self, keys: &[String], node: Option<&str>) -> Vec<IssueCover> {
        self.covers.iter().filter(|(at, ..)| at.about(keys, node)).map(|(.., c)| c.clone()).collect()
    }

    fn evidence(&self, keys: &[String], node: Option<&str>) -> Evidence {
        Evidence {
            leads: self.leads.iter().filter(|(at, _)| at.about(keys, node)).map(|(_, l)| l.clone()).collect(),
            ended: self.ended.iter().filter(|(at, _)| at.about(keys, node)).map(|(_, e)| e.clone()).collect(),
        }
    }
}

pub fn issue_view(seq: i64, i: &NewIssue) -> Value {
    let mut v = json!(i);
    v["id"] = json!(format!("n{seq}"));
    v["atLocal"] = json!(local_clock(&i.at));
    v["dismissed"] = json!(i.dismissed_at.is_some());
    v["dismissedAtLocal"] = json!(i.dismissed_at.as_deref().map(local_clock));
    v["checkedAtLocal"] = json!(i.github.checked_at.as_deref().map(local_clock));
    v
}

fn matches_github_ticket(identity: &Identity, ticket_label: &str, issue: &Issue, node: Option<&str>) -> bool {
    if let Some((a, b)) = identity.issue_node.as_deref().zip(node) {
        return a == b;
    }
    match identity.issue.as_deref() {
        Some(raw) => parse_github_issue_only(raw).is_some_and(|gh| gh.slug().eq_ignore_ascii_case(&issue.slug())),
        None => ticket_label.eq_ignore_ascii_case(&issue.label()),
    }
}

fn github_ticket_key(ticket_issue: Option<&str>, ticket_label: &str) -> Option<String> {
    match ticket_issue {
        Some(raw) => parse_github_issue_only(raw).map(|gh| gh.slug().to_ascii_lowercase()),
        None => Some(ticket_label.to_ascii_lowercase()),
    }
}

fn topo_sort_plan(items: &[PlannedIssue]) -> Result<Vec<usize>> {
    let n = items.len();
    // Creation order: every local parent and local blocker must be created strictly before the item
    // that references it. Use a min-heap over input index to keep ties in caller order.
    let mut in_degree = vec![0usize; n];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut dep_edges: Vec<(String, String)> = Vec::new();
    let mut node_names: Vec<String> = Vec::with_capacity(n);

    for (idx, item) in items.iter().enumerate() {
        let name = item.id.clone().unwrap_or_else(|| format!("#{}", idx + 1));
        node_names.push(name);
    }

    for (idx, item) in items.iter().enumerate() {
        let mut deps: Vec<usize> = Vec::new();
        if let Some(BatchRef::Local(p)) = item.parent {
            deps.push(p);
        }
        for b in &item.blocked_by {
            if let BatchRef::Local(b_idx) = b {
                deps.push(*b_idx);
            }
        }
        deps.sort_unstable();
        deps.dedup();
        for dep in deps {
            dep_edges.push((node_names[idx].clone(), node_names[dep].clone()));
            dependents[dep].push(idx);
            in_degree[idx] += 1;
        }
    }

    let mut ready: BinaryHeap<Reverse<usize>> = BinaryHeap::new();
    for (idx, &deg) in in_degree.iter().enumerate() {
        if deg == 0 {
            ready.push(Reverse(idx));
        }
    }
    let mut order = Vec::with_capacity(n);
    while let Some(Reverse(u)) = ready.pop() {
        order.push(u);
        for &v in &dependents[u] {
            in_degree[v] -= 1;
            if in_degree[v] == 0 {
                ready.push(Reverse(v));
            }
        }
    }
    if order.len() < n {
        let cycles = flow_body::find_cycles(&node_names, &dep_edges);
        let detail = if let Some(first) = cycles.first() {
            let mut path = first.cycle.clone();
            if let Some(head) = first.cycle.first().cloned() {
                path.push(head);
            }
            path.join(" -> ")
        } else {
            "cycle in local parent/blockedBy references".to_string()
        };
        bail!("wf.fileIssues: dependency cycle detected ({detail}); no issues were created");
    }
    Ok(order)
}

fn validate_batch(args: FileIssuesArgs) -> Result<(Vec<PlannedIssue>, bool, Option<bool>)> {
    if args.issues.is_empty() {
        bail!("wf.fileIssues: issues must not be empty");
    }
    let default_repo = args.repo.as_deref().map(|r| parse_repo_name(r, "wf.fileIssues", "repo")).transpose()?;
    let default_track = normalize_track(args.track, "wf.fileIssues")?;
    let default_priority = normalize_priority(args.priority, "wf.fileIssues")?;
    let default_parent = args.parent.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let default_queue = args.queue.unwrap_or(false);
    let sync = args.sync.unwrap_or(true);
    let mut default_labels = Vec::new();
    for raw in &args.labels {
        if let Some(l) = normalize_label(raw, "wf.fileIssues")? {
            default_labels.push(l);
        }
    }

    // Pass 1: validate local IDs and build case-insensitive lookup map.
    let mut id_map: HashMap<String, usize> = HashMap::new();
    let mut clean_ids: Vec<Option<String>> = Vec::with_capacity(args.issues.len());
    for (idx, item) in args.issues.iter().enumerate() {
        let id = match &item.id {
            Some(raw) => {
                let t = raw.trim();
                if t.is_empty() {
                    bail!("wf.fileIssues: issues[{idx}].id must not be empty");
                }
                let key = t.to_ascii_lowercase();
                if let Some(&prev) = id_map.get(&key) {
                    bail!("wf.fileIssues: duplicate local id {t:?} (issues[{prev}] and issues[{idx}])");
                }
                id_map.insert(key, idx);
                Some(t.to_string())
            }
            None => None,
        };
        clean_ids.push(id);
    }

    let resolve_batch_ref = |raw: &str, item_repo: &str, item_label: &str, field: &str| -> Result<BatchRef> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            bail!("wf.fileIssues: {item_label} has an empty {field} reference");
        }
        if let Some(&local_idx) = id_map.get(&trimmed.to_ascii_lowercase()) {
            return Ok(BatchRef::Local(local_idx));
        }
        match parse_github_ref(trimmed, item_repo, "wf.fileIssues", field) {
            Ok((repo, num)) => Ok(BatchRef::External(repo, num)),
            Err(_) => bail!(
                "wf.fileIssues: {item_label} references unknown {field} {raw:?} (not a local id in this batch and not a GitHub issue ref)"
            ),
        }
    };

    // Pass 2: validate every field and resolve local/external refs.
    let mut planned = Vec::with_capacity(args.issues.len());
    for (idx, item) in args.issues.into_iter().enumerate() {
        let id = clean_ids[idx].clone();
        let item_label = id.as_ref().map_or_else(|| format!("issues[{idx}]"), |s| format!("item {s:?}"));
        let repo = match item.repo.as_deref() {
            Some(r) => parse_repo_name(r, "wf.fileIssues", &format!("{item_label}.repo"))?,
            None => default_repo.clone().ok_or_else(|| {
                anyhow!("wf.fileIssues: {item_label} needs a repo (set repo on the item or top level)")
            })?,
        };
        let title = text_for("wf.fileIssues", Some(item.title), &format!("{item_label}.title"), MAX_TITLE)?
            .ok_or_else(|| anyhow!("wf.fileIssues: {item_label} must have a non-empty title"))?;
        let note = text_for("wf.fileIssues", item.note, &format!("{item_label}.note"), MAX_NOTE)?;
        let track = match item.track {
            Some(t) => normalize_track(Some(t), "wf.fileIssues")?,
            None => default_track.clone(),
        };
        let priority = match item.priority {
            Some(p) => normalize_priority(Some(p), "wf.fileIssues")?,
            None => default_priority,
        };
        let touches = normalize_touches(item.touches, "wf.fileIssues")?;
        let queue = item.queue.unwrap_or(default_queue);

        let mut labels = default_labels.clone();
        for raw in &item.labels {
            if let Some(l) = normalize_label(raw, "wf.fileIssues")?
                && !labels.iter().any(|existing| existing.eq_ignore_ascii_case(&l))
            {
                labels.push(l);
            }
        }

        let parent = match item.parent.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            Some(raw) => Some(resolve_batch_ref(&raw, &repo, &item_label, "parent")?),
            None => match &default_parent {
                Some(raw) => {
                    let resolved = resolve_batch_ref(raw, &repo, &item_label, "parent")?;
                    // Top-level parent pointing to this item's own local id means this item IS the parent.
                    if resolved == BatchRef::Local(idx) { None } else { Some(resolved) }
                }
                None => None,
            },
        };

        let mut blocked_by: Vec<BatchRef> = Vec::new();
        for raw in &item.blocked_by {
            let resolved = resolve_batch_ref(raw, &repo, &item_label, "blockedBy")?;
            let dup = blocked_by.iter().any(|existing| match (existing, &resolved) {
                (BatchRef::Local(a), BatchRef::Local(b)) => a == b,
                (BatchRef::External(r1, n1), BatchRef::External(r2, n2)) => n1 == n2 && r1.eq_ignore_ascii_case(r2),
                _ => false,
            });
            if !dup {
                blocked_by.push(resolved);
            }
        }

        planned.push(PlannedIssue {
            input_index: idx,
            id,
            repo,
            title,
            body: item.body,
            blocked_by,
            parent,
            track,
            priority,
            touches,
            labels,
            queue,
            note,
        });
    }

    Ok((planned, sync, args.report))
}

type IssueLock = std::sync::Arc<tokio::sync::Mutex<()>>;

fn shared_lock(locks: &mut HashMap<String, IssueLock>, key: String) -> IssueLock {
    locks.retain(|k, l| *k == key || std::sync::Arc::strong_count(l) > 1);
    locks.entry(key).or_default().clone()
}

impl Wf {
    fn ticket_for(&self, issue: &Issue, node: Option<&str>) -> Result<Option<Value>> {
        if let Some(l) = self
            .store
            .children(BOARD, false)?
            .into_iter()
            .find(|l| matches_github_ticket(&l.identity, &l.label, issue, node))
        {
            let link = l.link.clone().or_else(|| self.live_of(&l.child)?["link"].as_str().map(String::from));
            return Ok(Some(json!({"label": l.label, "thread": l.child, "link": link, "done": l.closed})));
        }
        Ok(self
            .store
            .pending_all()?
            .into_iter()
            .find(|p| p.parent == BOARD && matches_github_ticket(&p.identity, &p.label, issue, node))
            .map(|p| json!({"label": p.label, "thread": p.thread, "link": p.link, "done": false})))
    }

    fn already_known(&self, issue: &Issue, node: Option<&str>) -> Result<Option<Value>> {
        let url = issue.reference();
        if let Some(t) = self.ticket_for(issue, node)? {
            let message = format!("{url} already has a ticket on the board ({}); nothing added", t["label"]);
            return Ok(Some(json!({"added": false, "reason": "ticket", "ticket": t, "message": message})));
        }
        if let Some((seq, i)) = self.store.new_issue_for(&issue_key(issue), node)? {
            let message = match i.dismissed_at {
                Some(_) => format!("{url} was already reported as n{seq} and is dismissed; nothing added"),
                None => format!("{url} is already on the board's new issues as n{seq}; nothing added"),
            };
            return Ok(Some(
                json!({"added": false, "reason": "reported", "issue": issue_view(seq, &i), "message": message}),
            ));
        }
        Ok(None)
    }

    async fn thread_meta(&self, thread: &str) -> (Option<String>, Option<String>) {
        let budget = crate::wf::issue_verify_budget();
        if budget.is_zero() {
            return (None, None);
        }
        match tokio::time::timeout(budget, self.harness().read_thread(&ReadThread::latest(thread))).await {
            Ok(Ok(r)) => (r.thread.link, r.thread.title),
            _ => (None, None),
        }
    }

    async fn backfill_thread(&self, key: &str, node: Option<&str>) -> Result<()> {
        let Some((asked, i)) = self.store.new_issue_for(key, node)? else { return Ok(()) };
        if i.thread_link.is_some() && i.thread_title.is_some() {
            return Ok(());
        }
        let (link, title) = self.thread_meta(&i.thread).await;
        let _g = self.lock.lock().await;
        let Some((seq, mut i)) = self.store.new_issue_for(key, node)?.filter(|(seq, _)| *seq == asked) else {
            return Ok(());
        };
        let before = (i.thread_link.clone(), i.thread_title.clone());
        i.thread_link = i.thread_link.or(link);
        i.thread_title = i.thread_title.or(title);
        if (i.thread_link.clone(), i.thread_title.clone()) != before {
            self.store.new_issue_update(seq, &i)?;
            self.changed();
        }
        Ok(())
    }

    async fn record_board_issue(
        &self,
        me: &str,
        issue: &Issue,
        title: Option<String>,
        note: Option<String>,
        cached_thread_meta: Option<&(Option<String>, Option<String>)>,
        filed: Option<&IssueNode>,
    ) -> Result<Value> {
        let (owner, repo, number) = issue.github_parts().expect("GitHub issue has owner, repo and number");
        let node = filed.map(|n| n.id.as_str());
        self.backfill_thread(&issue_key(issue), node).await?;
        if let Some(v) = self.already_known(issue, node)? {
            return Ok(v);
        }
        let (thread_link, thread_title) = match cached_thread_meta {
            Some(meta) => meta.clone(),
            None => self.thread_meta(me).await,
        };
        let entry = NewIssue {
            url: issue.reference().to_string(),
            repo: format!("{owner}/{repo}"),
            number,
            label: issue.label(),
            title,
            note,
            thread: me.to_string(),
            thread_link,
            thread_title,
            at: self.now(),
            dismissed_at: None,
            restored_at: None,
            github: ReportGithub {
                node_id: filed.map(|n| n.id.clone()),
                repo_id: filed.map(|n| n.repo_id.clone()),
                repo: filed.map(|n| n.repo.clone()),
                number: filed.map(|n| n.number),
                ..Default::default()
            },
        };
        let _g = self.lock.lock().await;
        if let Some(v) = self.already_known(issue, node)? {
            return Ok(v);
        }
        if let Some((seq, back)) = self.store.new_issue_restore_launched(&issue_key(issue), node)? {
            if back.dismissed_at.is_some() {
                let message =
                    format!("{url} was already reported as n{seq} and is dismissed; nothing added", url = back.url);
                return Ok(
                    json!({"added": false, "reason": "reported", "issue": issue_view(seq, &back), "message": message}),
                );
            }
            let message = format!("{} is back on the board's new issues as n{seq}", back.url);
            return Ok(json!({"added": true, "restored": true, "issue": issue_view(seq, &back), "message": message}));
        }
        if let Some(verified) = filed
            && let Some((seq, mut original)) = self.store.new_issue_for(&issue_key(issue), None)?
            && original.github.node_id.is_none()
            && report_state::matches_filing(&original, &entry.repo, verified.number, verified.created_at.as_deref())
        {
            original.github.node_id.clone_from(&entry.github.node_id);
            original.github.repo_id.clone_from(&entry.github.repo_id);
            original.github.repo.clone_from(&entry.github.repo);
            original.github.number = entry.github.number;
            self.store.new_issue_update(seq, &original)?;
            self.changed();
            if let Some(known) = self.already_known(issue, node)? {
                return Ok(known);
            }
        }
        let seq = self
            .store
            .new_issue_add(&issue_key(issue), &entry)?
            .ok_or_else(|| anyhow!("wf.issue: {} was reported at the same moment; nothing added", entry.url))?;
        let message = format!("{} is on the board's new issues as n{seq}", entry.url);
        Ok(json!({"added": true, "issue": issue_view(seq, &entry), "message": message}))
    }

    pub(crate) async fn resolve_issue_cached(
        &self,
        caches: &mut WireCaches,
        repo: &str,
        number: u64,
    ) -> std::result::Result<IssueNode, GraphQlError> {
        let key = node_cache_key(repo, number);
        if let Some(found) = caches.nodes.get(&key) {
            return Ok(found.clone());
        }
        let (owner, name) = repo
            .split_once('/')
            .ok_or_else(|| GraphQlError::new(format!("{repo:?} is not an owner/name repository"), false))?;
        let node = github::read_issue_node(&*self.github, owner, name, number).await?;
        caches.nodes.insert(node_cache_key(&node.repo, node.number), node.clone());
        caches.nodes.insert(key, node.clone());
        Ok(node)
    }

    pub(crate) async fn wire_issue_node(
        &self,
        issue_node: &IssueNode,
        plan: &WiringPlan,
        caches: &mut WireCaches,
    ) -> WiringReport {
        let mut errors = Vec::new();
        let mut parent_report = None;
        let mut blocked_reports = Vec::with_capacity(plan.blocked_by.len());
        let mut label_reports = Vec::with_capacity(plan.labels.len());

        // 1. Parent (sub-issue relationship: parent.addSubIssue(child))
        if let Some((p_repo, p_num)) = &plan.parent {
            let target = ref_slug(p_repo, *p_num);
            let already =
                issue_node.parent.as_ref().is_some_and(|p| p.number == *p_num && p.repo.eq_ignore_ascii_case(p_repo));
            if already {
                let canon = issue_node.parent.as_ref().map_or_else(|| target.clone(), |p| ref_slug(&p.repo, p.number));
                parent_report = Some(LinkReport::ok(canon, "alreadyLinked"));
            } else {
                match self.resolve_issue_cached(caches, p_repo, *p_num).await {
                    Err(e) => {
                        errors.push(WiringError {
                            op: "readIssue",
                            target: target.clone(),
                            message: e.message.clone(),
                            permission: e.permission,
                        });
                        parent_report = Some(LinkReport::err(target, "readIssue", &e));
                    }
                    Ok(parent_node) => {
                        let canon = ref_slug(&parent_node.repo, parent_node.number);
                        match github::as_repos(
                            &[&parent_node.repo, &issue_node.repo],
                            github::add_sub_issue(&*self.github, &parent_node.id, &issue_node.id, plan.replace_parent),
                        )
                        .await
                        {
                            Ok(LinkOutcome::Linked) => {
                                parent_report = Some(LinkReport::ok(canon, "linked"));
                            }
                            Ok(LinkOutcome::AlreadyLinked) => {
                                parent_report = Some(LinkReport::ok(canon, "alreadyLinked"));
                            }
                            Err(e) => {
                                errors.push(WiringError {
                                    op: "addSubIssue",
                                    target: canon.clone(),
                                    message: e.message.clone(),
                                    permission: e.permission,
                                });
                                parent_report = Some(LinkReport::err(canon, "addSubIssue", &e));
                            }
                        }
                    }
                }
            }
        }

        // 2. Blockers (addBlockedBy)
        for (b_repo, b_num) in &plan.blocked_by {
            let target = ref_slug(b_repo, *b_num);
            if let Some(existing) =
                issue_node.blocked_by.iter().find(|b| b.number == *b_num && b.repo.eq_ignore_ascii_case(b_repo))
            {
                blocked_reports.push(LinkReport::ok(ref_slug(&existing.repo, existing.number), "alreadyLinked"));
                continue;
            }
            match self.resolve_issue_cached(caches, b_repo, *b_num).await {
                Err(e) => {
                    errors.push(WiringError {
                        op: "readIssue",
                        target: target.clone(),
                        message: e.message.clone(),
                        permission: e.permission,
                    });
                    blocked_reports.push(LinkReport::err(target, "readIssue", &e));
                }
                Ok(blocker_node) => {
                    let canon = ref_slug(&blocker_node.repo, blocker_node.number);
                    match github::as_repos(
                        &[&issue_node.repo, &blocker_node.repo],
                        github::add_blocked_by(&*self.github, &issue_node.id, &blocker_node.id),
                    )
                    .await
                    {
                        Ok(LinkOutcome::Linked) => {
                            blocked_reports.push(LinkReport::ok(canon, "linked"));
                        }
                        Ok(LinkOutcome::AlreadyLinked) => {
                            blocked_reports.push(LinkReport::ok(canon, "alreadyLinked"));
                        }
                        Err(e) => {
                            errors.push(WiringError {
                                op: "addBlockedBy",
                                target: canon.clone(),
                                message: e.message.clone(),
                                permission: e.permission,
                            });
                            blocked_reports.push(LinkReport::err(canon, "addBlockedBy", &e));
                        }
                    }
                }
            }
        }

        // 3. Labels (ensure_label + batched addLabelsToLabelable)
        if !plan.labels.is_empty() {
            let (owner, name) = issue_node.repo.split_once('/').unwrap_or(("", issue_node.repo.as_str()));
            let repo_node = RepoNode {
                id: issue_node.repo_id.clone(),
                owner: owner.to_string(),
                name: name.to_string(),
                name_with_owner: issue_node.repo.clone(),
            };
            let mut to_add: Vec<(LabelNode, bool)> = Vec::new();
            let repo_key = issue_node.repo.to_ascii_lowercase();
            for desired in &plan.labels {
                let already = issue_node.labels.iter().find(|l| {
                    l.name.eq_ignore_ascii_case(&desired.name)
                        || desired.alt_name.as_deref().is_some_and(|alt| l.name.eq_ignore_ascii_case(alt))
                });
                if let Some(existing) = already {
                    label_reports.push(LabelReport {
                        name: existing.name.clone(),
                        status: "alreadyApplied",
                        error: None,
                    });
                    continue;
                }
                let cache_key = (repo_key.clone(), desired.name.to_ascii_lowercase());
                if let Some(cached) = caches.labels.get(&cache_key) {
                    to_add.push((cached.clone(), false));
                    continue;
                }
                let spec = LabelSpec {
                    name: &desired.name,
                    alt_name: desired.alt_name.as_deref(),
                    color: desired.color,
                    description: desired.description,
                };
                match github::ensure_label(&*self.github, &repo_node, &spec).await {
                    Ok(EnsureLabelOutcome::Existing(lbl)) => {
                        caches.labels.insert(cache_key, lbl.clone());
                        to_add.push((lbl, false));
                    }
                    Ok(EnsureLabelOutcome::Created(lbl)) => {
                        caches.labels.insert(cache_key, lbl.clone());
                        to_add.push((lbl, true));
                    }
                    Err(e) => {
                        errors.push(WiringError {
                            op: "ensureLabel",
                            target: desired.name.clone(),
                            message: e.message.clone(),
                            permission: e.permission,
                        });
                        label_reports.push(LabelReport {
                            name: desired.name.clone(),
                            status: "error",
                            error: Some(e.message),
                        });
                    }
                }
            }
            if !to_add.is_empty() {
                let ids: Vec<String> = to_add.iter().map(|(l, _)| l.id.clone()).collect();
                match github::as_repos(&[&issue_node.repo], github::add_labels(&*self.github, &issue_node.id, &ids))
                    .await
                {
                    Ok(()) => {
                        for (lbl, created) in to_add {
                            label_reports.push(LabelReport {
                                name: lbl.name,
                                status: if created { "createdAndAdded" } else { "added" },
                                error: None,
                            });
                        }
                    }
                    Err(e) => {
                        errors.push(WiringError {
                            op: "addLabels",
                            target: ref_slug(&issue_node.repo, issue_node.number),
                            message: e.message.clone(),
                            permission: e.permission,
                        });
                        for (lbl, _) in to_add {
                            label_reports.push(LabelReport {
                                name: lbl.name,
                                status: "error",
                                error: Some(e.message.clone()),
                            });
                        }
                    }
                }
            }
        }

        WiringReport {
            ok: errors.is_empty(),
            blocked_by: blocked_reports,
            parent: parent_report,
            labels: label_reports,
            errors,
        }
    }

    fn wiring_read_error(repo: &str, number: u64, plan: &WiringPlan, e: GraphQlError) -> WiringReport {
        let target = ref_slug(repo, number);
        let blocked_by =
            plan.blocked_by.iter().map(|(r, n)| LinkReport::err(ref_slug(r, *n), "readIssue", &e)).collect();
        let parent = plan.parent.as_ref().map(|(r, n)| LinkReport::err(ref_slug(r, *n), "readIssue", &e));
        let labels = plan
            .labels
            .iter()
            .map(|l| LabelReport { name: l.name.clone(), status: "error", error: Some(e.message.clone()) })
            .collect();
        WiringReport {
            ok: false,
            blocked_by,
            parent,
            labels,
            errors: vec![WiringError { op: "readIssue", target, message: e.message, permission: e.permission }],
        }
    }

    pub async fn sync_flow_links(&self) -> Result<SyncLinksResponse> {
        let initial = self.flow_view(true).await?;
        let body_edges: Vec<(String, String, &'static str)> = initial
            .graph
            .as_ref()
            .map(|g| {
                g.edges
                    .iter()
                    .filter(|e| e.source == SOURCE_BODY && (e.kind == BLOCKED_BY || e.kind == PARENT))
                    .map(|e| (e.from.clone(), e.to.clone(), e.kind))
                    .collect()
            })
            .unwrap_or_default();

        if body_edges.is_empty() {
            return Ok(SyncLinksResponse {
                ok: true,
                total: 0,
                synced: 0,
                already_linked: 0,
                failed: 0,
                results: Vec::new(),
                errors: Vec::new(),
                flow: Some(serde_json::to_value(initial)?),
                refresh_error: None,
            });
        }

        struct FromGroup {
            from_id: String,
            repo: String,
            number: u64,
            parents: Vec<(usize, String, u64, String)>,
            blockers: Vec<(usize, String, u64, String)>,
        }

        let mut slots: Vec<Option<SyncLinkResult>> = vec![None; body_edges.len()];
        let mut error_slots: Vec<Option<SyncLinkError>> = vec![None; body_edges.len()];
        let mut groups: Vec<FromGroup> = Vec::new();
        let mut group_idx: HashMap<(String, u64), usize> = HashMap::new();

        let parse_edge_endpoint = |raw: &str| -> Option<(String, u64)> {
            let issue = parse_github_issue_only(raw)?;
            let (owner, repo, number) = issue.github_parts()?;
            (number > 0 && number <= MAX_GRAPHQL_ISSUE_NUMBER).then(|| (format!("{owner}/{repo}"), number))
        };

        let record_err = |slots: &mut [Option<SyncLinkResult>],
                          error_slots: &mut [Option<SyncLinkError>],
                          idx: usize,
                          from: String,
                          to: String,
                          kind: &'static str,
                          op: &'static str,
                          message: String,
                          permission: bool,
                          conflict: bool,
                          existing_parent: Option<String>| {
            slots[idx] = Some(SyncLinkResult {
                from: from.clone(),
                to: to.clone(),
                kind,
                status: "error",
                error: Some(message.clone()),
                permission,
                conflict,
                existing_parent: existing_parent.clone(),
            });
            error_slots[idx] =
                Some(SyncLinkError { from, to, kind, op, message, permission, conflict, existing_parent });
        };

        for (idx, (from_id, to_id, kind)) in body_edges.iter().enumerate() {
            let default_op = if *kind == PARENT { "addSubIssue" } else { "addBlockedBy" };
            let Some((from_repo, from_num)) = parse_edge_endpoint(from_id) else {
                record_err(
                    &mut slots,
                    &mut error_slots,
                    idx,
                    from_id.clone(),
                    to_id.clone(),
                    kind,
                    default_op,
                    format!("invalid source issue {from_id:?}"),
                    false,
                    false,
                    None,
                );
                continue;
            };
            let Some((to_repo, to_num)) = parse_edge_endpoint(to_id) else {
                record_err(
                    &mut slots,
                    &mut error_slots,
                    idx,
                    from_id.clone(),
                    to_id.clone(),
                    kind,
                    default_op,
                    format!("invalid target issue {to_id:?}"),
                    false,
                    false,
                    None,
                );
                continue;
            };
            if from_num == to_num && from_repo.eq_ignore_ascii_case(&to_repo) {
                let msg = if *kind == PARENT {
                    "issue cannot be its own parent".to_string()
                } else {
                    "issue cannot be blocked by itself".to_string()
                };
                record_err(
                    &mut slots,
                    &mut error_slots,
                    idx,
                    from_id.clone(),
                    to_id.clone(),
                    kind,
                    default_op,
                    msg,
                    false,
                    false,
                    None,
                );
                continue;
            }
            let key = node_cache_key(&from_repo, from_num);
            let gi = match group_idx.get(&key) {
                Some(&gi) => gi,
                None => {
                    let gi = groups.len();
                    group_idx.insert(key, gi);
                    groups.push(FromGroup {
                        from_id: from_id.clone(),
                        repo: from_repo,
                        number: from_num,
                        parents: Vec::new(),
                        blockers: Vec::new(),
                    });
                    gi
                }
            };
            if *kind == PARENT {
                groups[gi].parents.push((idx, to_repo, to_num, to_id.clone()));
            } else {
                groups[gi].blockers.push((idx, to_repo, to_num, to_id.clone()));
            }
        }

        let primary_parent_of: HashMap<String, String> = initial
            .graph
            .as_ref()
            .map(|g| {
                g.nodes
                    .iter()
                    .filter_map(|n| n.parent.as_ref().map(|p| (n.id.to_ascii_lowercase(), p.clone())))
                    .collect()
            })
            .unwrap_or_default();

        let mut caches = WireCaches::new();
        for mut group in groups {
            let graph_primary = primary_parent_of.get(&group.from_id.to_ascii_lowercase()).cloned();
            let has_primary_write = match &graph_primary {
                Some(primary) => {
                    if let Some(pos) = group.parents.iter().position(|(_, r, n, to_id)| {
                        to_id.eq_ignore_ascii_case(primary) || ref_slug(r, *n).eq_ignore_ascii_case(primary)
                    }) {
                        if pos > 0 {
                            let primary_edge = group.parents.remove(pos);
                            group.parents.insert(0, primary_edge);
                        }
                        true
                    } else {
                        // The graph's primary parent is already native on GitHub (or not among the body edges);
                        // never promote a conflicting body candidate into a write.
                        false
                    }
                }
                None => !group.parents.is_empty(),
            };

            let mut from_node = match self.resolve_issue_cached(&mut caches, &group.repo, group.number).await {
                Ok(n) => n,
                Err(e) => {
                    for (idx, _, _, to_id) in group.parents {
                        record_err(
                            &mut slots,
                            &mut error_slots,
                            idx,
                            group.from_id.clone(),
                            to_id,
                            PARENT,
                            "readIssue",
                            e.message.clone(),
                            e.permission,
                            false,
                            None,
                        );
                    }
                    for (idx, _, _, to_id) in group.blockers {
                        record_err(
                            &mut slots,
                            &mut error_slots,
                            idx,
                            group.from_id.clone(),
                            to_id,
                            BLOCKED_BY,
                            "readIssue",
                            e.message.clone(),
                            e.permission,
                            false,
                            None,
                        );
                    }
                    continue;
                }
            };

            let from_canon = ref_slug(&from_node.repo, from_node.number);
            let (primary_parents, secondary_parents) =
                if has_primary_write { group.parents.split_at(1) } else { (&[][..], &group.parents[..]) };
            let plan = WiringPlan {
                blocked_by: group.blockers.iter().map(|(_, r, n, _)| (r.clone(), *n)).collect(),
                parent: primary_parents.first().map(|(_, r, n, _)| (r.clone(), *n)),
                replace_parent: false,
                labels: Vec::new(),
            };
            let report = self.wire_issue_node(&from_node, &plan, &mut caches).await;

            let mut primary_target = graph_primary;
            if let (Some((idx, p_repo, p_num, _)), Some(lr)) = (primary_parents.first(), report.parent) {
                primary_target = Some(lr.reference.clone());
                if lr.status == "error" {
                    let msg = lr.error.unwrap_or_else(|| "GitHub returned an error".to_string());
                    let existing = from_node.parent.as_ref().map(|p| ref_slug(&p.repo, p.number));
                    let conflict = !lr.permission && (github::is_parent_conflict_message(&msg) || existing.is_some());
                    record_err(
                        &mut slots,
                        &mut error_slots,
                        *idx,
                        from_canon.clone(),
                        lr.reference,
                        PARENT,
                        lr.op.unwrap_or("addSubIssue"),
                        msg,
                        lr.permission,
                        conflict,
                        conflict.then_some(existing).flatten(),
                    );
                } else {
                    if lr.status == "linked"
                        && let Some(p_node) = caches.nodes.get(&node_cache_key(p_repo, *p_num)).cloned()
                    {
                        from_node.parent =
                            Some(IssueNodeRef { id: p_node.id, repo: p_node.repo, number: p_node.number });
                    }
                    slots[*idx] = Some(SyncLinkResult {
                        from: from_canon.clone(),
                        to: lr.reference,
                        kind: PARENT,
                        status: lr.status,
                        error: None,
                        permission: false,
                        conflict: false,
                        existing_parent: None,
                    });
                }
            }

            // Secondary parent candidates conflict with the node's existing or primary parent and are never written,
            // unless GitHub already acquired that candidate as the native parent before we read the issue.
            for (idx, p_repo, p_num, _) in secondary_parents {
                if let Some(p) =
                    from_node.parent.as_ref().filter(|p| p.number == *p_num && p.repo.eq_ignore_ascii_case(p_repo))
                {
                    slots[*idx] = Some(SyncLinkResult {
                        from: from_canon.clone(),
                        to: ref_slug(&p.repo, p.number),
                        kind: PARENT,
                        status: "alreadyLinked",
                        error: None,
                        permission: false,
                        conflict: false,
                        existing_parent: None,
                    });
                    continue;
                }
                let target = ref_slug(p_repo, *p_num);
                let existing = from_node.parent.as_ref().map(|p| ref_slug(&p.repo, p.number));
                let msg = match (&existing, &primary_target) {
                    (Some(ex), _) => format!("issue already has parent {ex}; skipped conflicting parent {target}"),
                    (None, Some(pri)) => {
                        format!("skipped conflicting parent {target}; primary parent {pri} takes precedence")
                    }
                    (None, None) => format!("skipped conflicting parent {target}"),
                };
                record_err(
                    &mut slots,
                    &mut error_slots,
                    *idx,
                    from_canon.clone(),
                    target,
                    PARENT,
                    "addSubIssue",
                    msg,
                    false,
                    true,
                    existing,
                );
            }

            for ((idx, b_repo, b_num, _), lr) in group.blockers.iter().zip(report.blocked_by) {
                if lr.status == "error" {
                    let msg = lr.error.unwrap_or_else(|| "GitHub returned an error".to_string());
                    record_err(
                        &mut slots,
                        &mut error_slots,
                        *idx,
                        from_canon.clone(),
                        lr.reference,
                        BLOCKED_BY,
                        lr.op.unwrap_or("addBlockedBy"),
                        msg,
                        lr.permission,
                        false,
                        None,
                    );
                } else {
                    if lr.status == "linked"
                        && let Some(b_node) = caches.nodes.get(&node_cache_key(b_repo, *b_num)).cloned()
                    {
                        from_node.blocked_by.push(IssueNodeRef {
                            id: b_node.id,
                            repo: b_node.repo,
                            number: b_node.number,
                        });
                    }
                    slots[*idx] = Some(SyncLinkResult {
                        from: from_canon.clone(),
                        to: lr.reference,
                        kind: BLOCKED_BY,
                        status: lr.status,
                        error: None,
                        permission: false,
                        conflict: false,
                        existing_parent: None,
                    });
                }
            }

            caches.nodes.insert(node_cache_key(&from_node.repo, from_node.number), from_node.clone());
            caches.nodes.insert(node_cache_key(&group.repo, group.number), from_node);
        }

        let results: Vec<SyncLinkResult> = slots.into_iter().flatten().collect();
        let errors: Vec<SyncLinkError> = error_slots.into_iter().flatten().collect();
        let synced = results.iter().filter(|r| r.status == "linked").count();
        let already_linked = results.iter().filter(|r| r.status == "alreadyLinked").count();
        let failed = results.iter().filter(|r| r.status == "error").count();
        let (flow, refresh_error) = match self.fresh_flow_view().await {
            Ok(fresh) => (Some(serde_json::to_value(fresh)?), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };

        Ok(SyncLinksResponse {
            ok: errors.is_empty(),
            total: results.len(),
            synced,
            already_linked,
            failed,
            results,
            errors,
            flow,
            refresh_error,
        })
    }

    pub(crate) fn clear_dismissed_edge(
        &self,
        kind: &str,
        from_repo: &str,
        from_num: u64,
        to_repo: &str,
        to_num: u64,
    ) -> Result<bool> {
        let from_canon = self.canonical_github_repo(from_repo);
        let to_canon = self.canonical_github_repo(to_repo);
        let (cf, ct) = canonical_dismissed_edge_key(kind, &from_canon, from_num, &to_canon, to_num);
        let mut removed = self.store.flow_dismissed_edge_remove(&cf, kind, &ct)?;
        let (rf, rt) = canonical_dismissed_edge_key(kind, from_repo, from_num, to_repo, to_num);
        if (rf != cf || rt != ct) && self.store.flow_dismissed_edge_remove(&rf, kind, &rt)? {
            removed = true;
        }
        Ok(removed)
    }

    pub(crate) fn issue_edit_lock(&self, repo: &str, number: u64) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        let canon = self.canonical_github_repo(repo);
        let key = format!("{}#{number}", canon.to_ascii_lowercase());
        shared_lock(&mut self.issue_edit_locks.lock().unwrap_or_else(|e| e.into_inner()), key)
    }

    pub(crate) async fn apply_track_and_priority(
        &self,
        issue_node: &IssueNode,
        track_edit: Option<Option<&str>>,
        priority_edit: Option<Option<&str>>,
        caches: &mut WireCaches,
    ) -> (Vec<LabelReport>, Vec<WiringError>) {
        let mut label_reports = Vec::new();
        let mut errors = Vec::new();

        // Attach replacements before removing old labels so an add/ensure failure never drops the prior value.
        let desired = desired_labels(track_edit.flatten(), priority_edit.flatten(), None, &[]);
        let mut track_add_ok = true;
        let mut prio_add_ok = true;
        if !desired.is_empty() {
            let plan = WiringPlan { blocked_by: Vec::new(), parent: None, replace_parent: false, labels: desired };
            let report = self.wire_issue_node(issue_node, &plan, caches).await;
            for lr in &report.labels {
                if lr.status == "error" {
                    if is_track_prefix_label(&lr.name) {
                        track_add_ok = false;
                    }
                    if is_priority_prefix_label(&lr.name) {
                        prio_add_ok = false;
                    }
                }
            }
            label_reports.extend(report.labels);
            errors.extend(report.errors);
        }

        let mut to_remove: Vec<&LabelNode> = Vec::new();
        for lbl in &issue_node.labels {
            if let Some(want_track) = track_edit
                && track_add_ok
                && is_track_prefix_label(&lbl.name)
            {
                let cur = lbl.name[6..].trim();
                if want_track.is_none_or(|w| !cur.eq_ignore_ascii_case(w)) {
                    to_remove.push(lbl);
                    continue;
                }
            }
            if let Some(want_prio) = priority_edit
                && prio_add_ok
                && is_priority_prefix_label(&lbl.name)
            {
                let cur = lbl.name[9..].trim();
                if want_prio.is_none_or(|w| !cur.eq_ignore_ascii_case(w)) {
                    to_remove.push(lbl);
                }
            }
        }
        if !to_remove.is_empty() {
            let ids: Vec<String> = to_remove.iter().map(|l| l.id.clone()).collect();
            match github::as_repos(&[&issue_node.repo], github::remove_labels(&*self.github, &issue_node.id, &ids))
                .await
            {
                Ok(()) => {
                    for lbl in to_remove {
                        label_reports.push(LabelReport { name: lbl.name.clone(), status: "removed", error: None });
                    }
                }
                Err(e) => {
                    errors.push(WiringError {
                        op: "removeLabels",
                        target: ref_slug(&issue_node.repo, issue_node.number),
                        message: e.message.clone(),
                        permission: e.permission,
                    });
                    for lbl in to_remove {
                        label_reports.push(LabelReport {
                            name: lbl.name.clone(),
                            status: "error",
                            error: Some(e.message.clone()),
                        });
                    }
                }
            }
        }
        (label_reports, errors)
    }

    pub async fn edit_flow_edge(&self, args: FlowEdgeArgs) -> Result<FlowEdgeResponse> {
        let action = args.action.trim().to_string();
        let kind = args.kind.trim().to_string();
        if !matches!(action.as_str(), "add" | "remove" | "confirm" | "dismiss" | "restore") {
            bail!(
                "edit_flow_edge: unknown action {action:?}; use \"add\", \"remove\", \"confirm\", \"dismiss\", or \"restore\""
            );
        }
        if !matches!(kind.as_str(), BLOCKED_BY | PARENT | FILE_CONFLICT | CODE_DEP) {
            bail!(
                "edit_flow_edge: unknown kind {kind:?}; use \"blockedBy\", \"parent\", \"fileConflict\", or \"codeDep\""
            );
        }
        if matches!(action.as_str(), "add" | "remove") && !matches!(kind.as_str(), BLOCKED_BY | PARENT) {
            bail!("edit_flow_edge: action {action:?} only applies to \"blockedBy\" or \"parent\"");
        }

        let from_issue = parse_github_issue_only(args.from.trim()).ok_or_else(|| {
            anyhow!(
                "edit_flow_edge: from {:?} is not a GitHub issue; use <owner>/<repo>#<n> or a GitHub issue URL",
                args.from
            )
        })?;
        let (f_owner, f_repo, from_num) = from_issue.github_parts().expect("GitHub issue has parts");
        if from_num == 0 || from_num > MAX_GRAPHQL_ISSUE_NUMBER {
            bail!("edit_flow_edge: from {:?} has an out-of-range issue number", args.from);
        }
        let from_repo = format!("{f_owner}/{f_repo}");
        let (to_repo, to_num) = parse_github_ref(&args.to, &from_repo, "edit_flow_edge", "to")?;
        if from_num == to_num && from_repo.eq_ignore_ascii_case(&to_repo) {
            bail!("edit_flow_edge: issue cannot link to itself");
        }

        let mut from_canon = ref_slug(&from_repo, from_num);
        let mut to_canon = ref_slug(&to_repo, to_num);
        let mut ok = true;
        let status: &'static str;
        let mut error_msg: Option<String> = None;
        let mut permission = false;
        let mut conflict = false;
        let mut existing_parent: Option<String> = None;

        match action.as_str() {
            "dismiss" => {
                let fc = self.canonical_github_repo(&from_repo);
                let tc = self.canonical_github_repo(&to_repo);
                let (fk, tk) = canonical_dismissed_edge_key(&kind, &fc, from_num, &tc, to_num);
                let inserted = self.store.flow_dismissed_edge_add(&fk, &kind, &tk, &self.now())?;
                from_canon = ref_slug(&fc, from_num);
                to_canon = ref_slug(&tc, to_num);
                status = if inserted { "dismissed" } else { "alreadyDismissed" };
            }
            "restore" => {
                let fc = self.canonical_github_repo(&from_repo);
                let tc = self.canonical_github_repo(&to_repo);
                let removed = self.clear_dismissed_edge(&kind, &from_repo, from_num, &to_repo, to_num)?;
                from_canon = ref_slug(&fc, from_num);
                to_canon = ref_slug(&tc, to_num);
                status = if removed { "restored" } else { "notDismissed" };
            }
            "add" | "confirm" => {
                let mut caches = WireCaches::new();
                match self.resolve_issue_cached(&mut caches, &from_repo, from_num).await {
                    Err(e) => {
                        ok = false;
                        status = "error";
                        error_msg = Some(e.message);
                        permission = e.permission;
                    }
                    Ok(from_node) => {
                        from_canon = ref_slug(&from_node.repo, from_node.number);
                        if kind == PARENT {
                            let plan = WiringPlan {
                                blocked_by: Vec::new(),
                                parent: Some((to_repo.clone(), to_num)),
                                replace_parent: args.replace_parent,
                                labels: Vec::new(),
                            };
                            let report = self.wire_issue_node(&from_node, &plan, &mut caches).await;
                            let lr = report.parent.expect("parent plan produces parent report");
                            to_canon = lr.reference;
                            if lr.status == "error" {
                                ok = false;
                                status = "error";
                                let msg = lr.error.unwrap_or_else(|| "GitHub returned an error".to_string());
                                let existing = from_node.parent.as_ref().map(|p| ref_slug(&p.repo, p.number));
                                conflict =
                                    !lr.permission && (github::is_parent_conflict_message(&msg) || existing.is_some());
                                existing_parent = conflict.then_some(existing).flatten();
                                permission = lr.permission;
                                error_msg = Some(msg);
                            } else {
                                status = lr.status;
                                let (canon_to_repo, canon_to_num) = caches
                                    .nodes
                                    .get(&node_cache_key(&to_repo, to_num))
                                    .map(|n| (n.repo.clone(), n.number))
                                    .unwrap_or((to_repo.clone(), to_num));
                                let _ = self.clear_dismissed_edge(
                                    PARENT,
                                    &from_node.repo,
                                    from_node.number,
                                    &canon_to_repo,
                                    canon_to_num,
                                );
                                let _ = self.clear_dismissed_edge(PARENT, &from_repo, from_num, &to_repo, to_num);
                            }
                        } else {
                            // blockedBy (native or body) OR confirming advisory fileConflict/codeDep -> native blockedBy
                            let plan = WiringPlan {
                                blocked_by: vec![(to_repo.clone(), to_num)],
                                parent: None,
                                replace_parent: false,
                                labels: Vec::new(),
                            };
                            let report = self.wire_issue_node(&from_node, &plan, &mut caches).await;
                            let lr = report.blocked_by.into_iter().next().expect("blockedBy plan produces report");
                            to_canon = lr.reference;
                            if lr.status == "error" {
                                ok = false;
                                status = "error";
                                permission = lr.permission;
                                error_msg = lr.error;
                            } else {
                                status = lr.status;
                                let (canon_to_repo, canon_to_num) = caches
                                    .nodes
                                    .get(&node_cache_key(&to_repo, to_num))
                                    .map(|n| (n.repo.clone(), n.number))
                                    .unwrap_or((to_repo.clone(), to_num));
                                let _ = self.clear_dismissed_edge(
                                    BLOCKED_BY,
                                    &from_node.repo,
                                    from_node.number,
                                    &canon_to_repo,
                                    canon_to_num,
                                );
                                let _ = self.clear_dismissed_edge(BLOCKED_BY, &from_repo, from_num, &to_repo, to_num);
                                if matches!(kind.as_str(), FILE_CONFLICT | CODE_DEP) {
                                    let (fk, tk) = canonical_dismissed_edge_key(
                                        &kind,
                                        &from_node.repo,
                                        from_node.number,
                                        &canon_to_repo,
                                        canon_to_num,
                                    );
                                    let _ = self.store.flow_dismissed_edge_add(&fk, &kind, &tk, &self.now());
                                }
                            }
                        }
                    }
                }
            }
            "remove" => {
                let mut caches = WireCaches::new();
                match (
                    self.resolve_issue_cached(&mut caches, &from_repo, from_num).await,
                    self.resolve_issue_cached(&mut caches, &to_repo, to_num).await,
                ) {
                    (Err(e), _) | (_, Err(e)) => {
                        ok = false;
                        status = "error";
                        error_msg = Some(e.message);
                        permission = e.permission;
                    }
                    (Ok(from_node), Ok(to_node)) => {
                        from_canon = ref_slug(&from_node.repo, from_node.number);
                        to_canon = ref_slug(&to_node.repo, to_node.number);
                        let res = if kind == PARENT {
                            github::as_repos(
                                &[&to_node.repo, &from_node.repo],
                                github::remove_sub_issue(&*self.github, &to_node.id, &from_node.id),
                            )
                            .await
                        } else {
                            github::as_repos(
                                &[&from_node.repo, &to_node.repo],
                                github::remove_blocked_by(&*self.github, &from_node.id, &to_node.id),
                            )
                            .await
                        };
                        match res {
                            Ok(UnlinkOutcome::Removed) => status = "removed",
                            Ok(UnlinkOutcome::NotLinked) => status = "notLinked",
                            Err(e) => {
                                ok = false;
                                status = "error";
                                permission = e.permission;
                                error_msg = Some(e.message);
                            }
                        }
                    }
                }
            }
            _ => unreachable!("validated action"),
        }

        let (flow, refresh_error) = match self.fresh_flow_view().await {
            Ok(fresh) => (Some(serde_json::to_value(fresh)?), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        Ok(FlowEdgeResponse {
            ok,
            action,
            from: from_canon,
            to: to_canon,
            kind,
            status,
            error: error_msg,
            permission,
            conflict,
            existing_parent,
            flow,
            refresh_error,
        })
    }

    pub async fn update_flow_issue(&self, args: FlowIssueUpdateArgs) -> Result<FlowIssueUpdateResponse> {
        const CTX: &str = "update_flow_issue";
        if args.track.is_none() && args.priority.is_none() {
            bail!("update_flow_issue: specify track and/or priority");
        }
        let (repo, number) = flow_issue_target(&args.issue, CTX)?;
        let edit = FlowLabelEdit::new(args.track, args.priority, CTX)?;
        let (issue, labels, errors) = self.edit_flow_labels(&repo, number, &edit, None).await;
        let (flow, refresh_error) = self.refreshed_flow().await?;
        Ok(FlowIssueUpdateResponse {
            ok: errors.is_empty(),
            issue,
            track: edit.track,
            priority: edit.priority.map(|o| o.map(String::from)),
            labels,
            errors,
            flow,
            refresh_error,
        })
    }

    pub(crate) async fn edit_flow_labels(
        &self,
        repo: &str,
        number: u64,
        edit: &FlowLabelEdit,
        expect: Option<&str>,
    ) -> (String, Vec<LabelReport>, Vec<WiringError>) {
        let _issue_guard = self.issue_edit_lock(repo, number).lock_owned().await;
        let mut caches = WireCaches::new();
        match self.resolve_issue_cached(&mut caches, repo, number).await {
            Err(e) => {
                let target = ref_slug(repo, number);
                (
                    target.clone(),
                    Vec::new(),
                    vec![WiringError { op: "readIssue", target, message: e.message, permission: e.permission }],
                )
            }
            Ok(node) => {
                let canon = ref_slug(&node.repo, node.number);
                if expect.is_some_and(|id| id != node.id) {
                    let error = WiringError {
                        op: "readIssue",
                        target: canon.clone(),
                        message: format!("{canon} now points at another issue"),
                        permission: false,
                    };
                    return (canon, Vec::new(), vec![error]);
                }
                let (lbls, errs) = self
                    .apply_track_and_priority(
                        &node,
                        edit.track.as_ref().map(|o| o.as_deref()),
                        edit.priority,
                        &mut caches,
                    )
                    .await;
                (canon, lbls, errs)
            }
        }
    }

    pub(crate) async fn refreshed_flow(&self) -> Result<(Option<Value>, Option<String>)> {
        Ok(match self.fresh_flow_view().await {
            Ok(fresh) => (Some(serde_json::to_value(fresh)?), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        })
    }

    pub(crate) fn flow_opt_in_label(&self, ctx: &str) -> Result<String> {
        self.config()
            .flow
            .as_ref()
            .and_then(|f| f.opt_in.as_ref())
            .and_then(|o| o.label.as_deref())
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .ok_or_else(|| anyhow!("{ctx}: flow.optIn.label is not set, so there is no label to toggle"))
    }

    pub async fn set_flow_opt_in(&self, args: FlowOptInArgs) -> Result<FlowOptInResponse> {
        const CTX: &str = "set_flow_opt_in";
        let label = self.flow_opt_in_label(CTX)?;
        let (repo, number) = flow_issue_target(&args.issue, CTX)?;
        let outcome = {
            let _pick = self.flow_lock.lock().await;
            self.opt_in_issue(&repo, number, &label, args.on, None, None).await?
        };
        let (flow, refresh_error) = self.refreshed_flow().await?;
        Ok(FlowOptInResponse {
            ok: outcome.ok(),
            on: args.on,
            label,
            status: outcome.status,
            error: outcome.error(),
            permission: outcome.permission(),
            issue: outcome.issue,
            labels: outcome.labels,
            errors: outcome.errors,
            flow,
            refresh_error,
        })
    }

    pub(crate) async fn opt_in_issue(
        &self,
        repo: &str,
        number: u64,
        label: &str,
        on: bool,
        seen: Option<&crate::flow::FlowView>,
        expect: Option<&str>,
    ) -> Result<OptInOutcome> {
        let _issue_guard = self.issue_edit_lock(repo, number).lock_owned().await;
        self.toggle_opt_in_label(repo, number, label, on, seen, expect, seen.is_some()).await
    }

    pub(crate) async fn issue_has_label(&self, repo: &str, number: u64, label: &str) -> Result<bool> {
        let node =
            self.resolve_issue_cached(&mut WireCaches::new(), repo, number).await.map_err(|e| anyhow!(e.message))?;
        Ok(node.labels.iter().any(|l| l.name.eq_ignore_ascii_case(label)))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn toggle_opt_in_label(
        &self,
        repo: &str,
        number: u64,
        label: &str,
        on: bool,
        seen: Option<&crate::flow::FlowView>,
        expect: Option<&str>,
        recheck_board: bool,
    ) -> Result<OptInOutcome> {
        let mut caches = WireCaches::new();
        let node = match self.resolve_issue_cached(&mut caches, repo, number).await {
            Ok(node) => node,
            Err(e) => {
                let target = ref_slug(repo, number);
                return Ok(OptInOutcome::failed(
                    target.clone(),
                    WiringError { op: "readIssue", target, message: e.message, permission: e.permission },
                ));
            }
        };
        let canon = ref_slug(&node.repo, node.number);
        if expect.is_some_and(|id| id != node.id) {
            let message = format!("{canon} now points at another issue");
            let target = canon.clone();
            return Ok(OptInOutcome::failed(
                canon,
                WiringError { op: OPT_IN_MOVED, target, message, permission: false },
            ));
        }
        if node.closed {
            return Ok(OptInOutcome::refused(canon, crate::flow::OPT_IN_CLOSED));
        }
        if recheck_board && self.board_holds_issue(&canon).unwrap_or(true) {
            return Ok(OptInOutcome::refused(canon, crate::flow::OPT_IN_RUNNING));
        }
        let read;
        let view = match seen {
            Some(view) => view,
            None => match self.flow_view(true).await {
                Ok(view) => {
                    read = view;
                    &read
                }
                Err(e) => {
                    let target = canon.clone();
                    return Ok(OptInOutcome::failed(
                        canon,
                        WiringError { op: "readFlow", target, message: format!("{e:#}"), permission: false },
                    ));
                }
            },
        };
        let locked = view
            .graph
            .as_ref()
            .and_then(|g| g.nodes.iter().find(|n| n.repo.eq_ignore_ascii_case(&node.repo) && n.number == node.number))
            .map_or(Some(crate::flow::OPT_IN_UNCOVERED), |n| n.opt_in.as_ref().and_then(|o| o.locked))
            .filter(|why| *why != crate::flow::OPT_IN_NO_LABEL);
        if let Some(why) = locked {
            return Ok(OptInOutcome::refused(canon, why));
        }
        let present: Vec<&LabelNode> = node.labels.iter().filter(|l| l.name.eq_ignore_ascii_case(label)).collect();
        if on != present.is_empty() {
            let name = present.first().map_or_else(|| label.to_string(), |l| l.name.clone());
            let labels =
                vec![LabelReport { name, status: if on { "alreadyApplied" } else { "notApplied" }, error: None }];
            return Ok(OptInOutcome { issue: canon, status: "unchanged", refused: None, labels, errors: Vec::new() });
        }
        if on {
            let plan = WiringPlan {
                blocked_by: Vec::new(),
                parent: None,
                replace_parent: false,
                labels: desired_labels(None, None, Some(label), &[]),
            };
            let report = self.wire_issue_node(&node, &plan, &mut caches).await;
            let status = if report.errors.is_empty() { "added" } else { "error" };
            return Ok(OptInOutcome {
                issue: canon,
                status,
                refused: None,
                labels: report.labels,
                errors: report.errors,
            });
        }
        let ids: Vec<String> = present.iter().map(|l| l.id.clone()).collect();
        Ok(match github::as_repos(&[&node.repo], github::remove_labels(&*self.github, &node.id, &ids)).await {
            Ok(()) => OptInOutcome {
                issue: canon,
                status: "removed",
                refused: None,
                labels: present
                    .iter()
                    .map(|l| LabelReport { name: l.name.clone(), status: "removed", error: None })
                    .collect(),
                errors: Vec::new(),
            },
            Err(e) => {
                let mut out = OptInOutcome::failed(
                    canon.clone(),
                    WiringError {
                        op: "removeLabels",
                        target: canon,
                        message: e.message.clone(),
                        permission: e.permission,
                    },
                );
                out.labels = present
                    .iter()
                    .map(|l| LabelReport { name: l.name.clone(), status: "error", error: Some(e.message.clone()) })
                    .collect();
                out
            }
        })
    }

    pub async fn report_issue(&self, me: &str, a: IssueArgs) -> Result<Value> {
        let issue = parse_github_issue_only(&a.url).ok_or_else(|| {
            anyhow!(
                "wf.issue: {:?} is not a GitHub issue; use https://github.com/<owner>/<repo>/issues/<n> or <owner>/<repo>#<n>",
                a.url
            )
        })?;
        let (owner, repo, number) = issue.github_parts().expect("GitHub issue has owner, repo and number");
        let full_repo = format!("{owner}/{repo}");
        let title = text_for("wf.issue", a.title, "title", MAX_TITLE)?;
        let note = text_for("wf.issue", a.note, "note", MAX_NOTE)?;
        let track = normalize_track(a.track, "wf.issue")?;
        let priority = normalize_priority(a.priority, "wf.issue")?;

        let parent = match a.parent.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            Some(raw) => {
                let parsed = parse_github_ref(&raw, &full_repo, "wf.issue", "parent")?;
                if parsed.1 == number && parsed.0.eq_ignore_ascii_case(&full_repo) {
                    bail!("wf.issue: issue cannot be its own parent");
                }
                Some(parsed)
            }
            None => None,
        };

        let mut blocked_by: Vec<(String, u64)> = Vec::new();
        for raw in a.blocked_by.unwrap_or_default() {
            let parsed = parse_github_ref(&raw, &full_repo, "wf.issue", "blockedBy")?;
            if parsed.1 == number && parsed.0.eq_ignore_ascii_case(&full_repo) {
                bail!("wf.issue: issue cannot be blocked by itself");
            }
            if !blocked_by.iter().any(|(r, n)| *n == parsed.1 && r.eq_ignore_ascii_case(&parsed.0)) {
                blocked_by.push(parsed);
            }
        }

        let labels = desired_labels(track.as_deref(), priority, None, &[]);
        let has_wiring = !blocked_by.is_empty() || parent.is_some() || !labels.is_empty();
        let should_sync = a.sync != Some(false) && has_wiring;
        if should_sync && (number == 0 || number > MAX_GRAPHQL_ISSUE_NUMBER) {
            bail!("wf.issue: issue number #{number} is out of range for GitHub GraphQL");
        }

        if let Some(t) = &title {
            self.note_issue_title(&full_repo, number, t);
        }
        if a.sync == Some(false) {
            return self.record_board_issue(me, &issue, title, note, None, None).await;
        }
        let mut caches = WireCaches::new();
        let budget = crate::wf::issue_verify_budget();
        let read = tokio::time::timeout(budget, self.resolve_issue_cached(&mut caches, &full_repo, number))
            .await
            .unwrap_or_else(|_| Err(GraphQlError::new("GitHub issue lookup timed out", false)));
        let filed = read.as_ref().ok();
        let node = filed.map(|n| n.id.clone());
        let mut out = self.record_board_issue(me, &issue, title, note, None, filed).await?;
        if has_wiring {
            let plan = WiringPlan { blocked_by, parent, replace_parent: false, labels };
            let report = match read {
                Ok(issue) => self.wire_issue_node(&issue, &plan, &mut caches).await,
                Err(e) => Self::wiring_read_error(&full_repo, number, &plan, e),
            };
            if !report.ok {
                let summary: Vec<String> = report
                    .errors
                    .iter()
                    .map(|e| {
                        if e.permission {
                            format!("{} ({}) [permission]: {}", e.op, e.target, e.message)
                        } else {
                            format!("{} ({}): {}", e.op, e.target, e.message)
                        }
                    })
                    .collect();
                if let Some(msg) = out["message"].as_str() {
                    out["message"] = json!(format!("{msg}; GitHub wiring failed: {}", summary.join("; ")));
                }
            }
            out["wiring"] = serde_json::to_value(&report)?;
        }
        if out["added"] == true
            && node.is_some()
            && let Some(v) = self
                .move_issue_status(
                    &format!("{full_repo}#{number}"),
                    STATUS_BACKLOG,
                    Some(&[STATUS_BACKLOG]),
                    node.as_deref(),
                )
                .await
        {
            out["issueStatus"] = v;
        }
        Ok(out)
    }

    pub async fn issue_status(&self, a: IssueStatusArgs) -> Result<Value> {
        let issue = parse_github_issue_only(&a.url).ok_or_else(|| {
            anyhow!(
                "wf.issueStatus: {:?} is not a GitHub issue; use https://github.com/<owner>/<repo>/issues/<n> or <owner>/<repo>#<n>",
                a.url
            )
        })?;
        let status = a.status.trim();
        if status.is_empty() {
            bail!("wf.issueStatus: status must not be empty");
        }
        let (owner, repo, number) = issue.github_parts().expect("GitHub issue has owner, repo and number");
        let _status = self.issue_status_guard(&format!("{owner}/{repo}"), number).await;
        let outcome = github::set_issue_status(&*self.github, owner, repo, number, status).await;
        Ok(status_view(owner, repo, number, status, outcome))
    }

    pub(crate) async fn move_issue_status(
        &self,
        issue: &str,
        status: &str,
        only_from: Option<&[&str]>,
        node: Option<&str>,
    ) -> Option<Value> {
        let parsed = parse_github_issue_only(issue)?;
        let (owner, repo, number) = parsed.github_parts()?;
        let _status = self.issue_status_guard(&format!("{owner}/{repo}"), number).await;
        self.move_issue_status_held(issue, status, only_from, node).await
    }

    pub(crate) async fn binding_guard(&self, child: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = shared_lock(&mut self.binding_locks.lock().unwrap_or_else(|e| e.into_inner()), child.into());
        lock.lock_owned().await
    }

    pub(crate) async fn issue_status_guard(&self, repo: &str, number: u64) -> tokio::sync::OwnedMutexGuard<()> {
        let key = format!("{}#{number}", self.canonical_github_repo(repo).to_ascii_lowercase());
        let lock = { shared_lock(&mut self.issue_status_locks.lock().unwrap_or_else(|e| e.into_inner()), key) };
        match lock.clone().try_lock_owned() {
            Ok(guard) => guard,
            Err(_) => {
                self.reach.hit(crate::reach::ReachPoint::StatusWriteWaited);
                lock.lock_owned().await
            }
        }
    }

    pub(crate) async fn move_issue_status_held(
        &self,
        issue: &str,
        status: &str,
        only_from: Option<&[&str]>,
        node: Option<&str>,
    ) -> Option<Value> {
        let issue = parse_github_issue_only(issue)?;
        let (owner, repo, number) = issue.github_parts()?;
        let mv = github::StatusMove::WhileOpen { status, only_from, node };
        let outcome = github::move_issue_status(&*self.github, owner, repo, number, mv).await;
        if let Err(e) = &outcome {
            tracing::warn!("setting {owner}/{repo}#{number} to {status:?} failed: {}", e.message);
        }
        (!matches!(outcome, Ok(IssueStatusOutcome::NoStatuses)))
            .then(|| status_view(owner, repo, number, status, outcome))
    }

    pub(crate) async fn move_issue_status_manual_launch(
        &self,
        issue: &str,
        status: &str,
        node: Option<&str>,
    ) -> Option<Value> {
        let parsed = parse_github_issue_only(issue)?;
        let (owner, repo, number) = parsed.github_parts()?;
        let _status = self.issue_status_guard(&format!("{owner}/{repo}"), number).await;
        let mv = github::StatusMove::WhileOpen { status, only_from: None, node };
        let slug = format!("{owner}/{repo}#{number}");
        let deferred = std::sync::Mutex::new(None::<Value>);
        let deferred_ref = &deferred;
        let slug_ref = &slug;
        let outcome = github::move_issue_status_before_write(
            &*self.github,
            owner,
            repo,
            number,
            mv,
            |repo_id, issue_id| async move {
                match self.issue_has_unowned_open_prs_pinned(slug_ref, repo_id.as_deref(), Some(&issue_id)).await {
                    Ok(crate::flow::ManualOpenPrCheck::Clear) => true,
                    Ok(crate::flow::ManualOpenPrCheck::OpenPr) => {
                        *deferred_ref.lock().unwrap_or_else(|e| e.into_inner()) = Some(json!({
                            "set": false,
                            "reason": "openPr",
                            "issue": slug_ref,
                            "status": status,
                            "message": format!("deferred Status move to {status:?}: an unowned open PR targets {slug_ref}"),
                        }));
                        false
                    }
                    Ok(crate::flow::ManualOpenPrCheck::Closed) => {
                        *deferred_ref.lock().unwrap_or_else(|e| e.into_inner()) = Some(json!({
                            "set": false,
                            "reason": "closed",
                            "issue": slug_ref,
                            "status": status,
                            "message": format!("{slug_ref} was confirmed closed on GitHub"),
                        }));
                        false
                    }
                    Err(e) => {
                        let msg = format!("could not verify open PRs before moving Status: {e:#}");
                        tracing::warn!("manual launch of {slug_ref}: {msg}; deferring Status write");
                        *deferred_ref.lock().unwrap_or_else(|e| e.into_inner()) = Some(json!({
                            "set": false,
                            "reason": "deferred",
                            "issue": slug_ref,
                            "status": status,
                            "message": msg,
                        }));
                        false
                    }
                }
            },
        )
        .await;
        match outcome {
            Ok(None) => deferred.into_inner().unwrap_or_else(|e| e.into_inner()),
            Ok(Some(IssueStatusOutcome::NoStatuses)) => None,
            Ok(Some(o)) => Some(status_view(owner, repo, number, status, Ok(o))),
            Err(e) => {
                tracing::warn!("setting {owner}/{repo}#{number} to {status:?} failed: {}", e.message);
                Some(status_view(owner, repo, number, status, Err(e)))
            }
        }
    }

    pub(crate) async fn settle_ticket_status(&self, close: crate::wf::TicketClose) -> Settled {
        let Some(ln) =
            self.store.link_get(&close.child).ok().flatten().filter(|l| l.closed && l.binding == close.binding)
        else {
            return Settled::default();
        };
        let issue = close.issue;
        let node = ln.identity.issue.as_ref().and(ln.identity.issue_node.clone());
        let (status, at) = self.settle_closed_status(&issue, node.as_deref(), Some(&ln)).await;
        let mut out = Settled { status, open_issue: None };
        match at {
            IssueAt::Open => match self.open_issue_card(&ln, &issue, node.as_deref()).await {
                Ok(v) => out.open_issue = v,
                Err(e) => tracing::warn!("carding {issue}, still open after {} closed, failed: {e:#}", ln.label),
            },
            IssueAt::Closed => {
                if let Err(e) = self.resolve_open_issue_cards(&issue, node.as_deref(), Some(&ln)).await {
                    tracing::warn!("clearing the open-issue card for {issue} failed: {e:#}");
                }
            }
            IssueAt::Other | IssueAt::Unknown => {}
        }
        out
    }

    pub(crate) async fn settle_closed_status(
        &self,
        issue: &str,
        node: Option<&str>,
        close: Option<&crate::store::Link>,
    ) -> (Option<Value>, IssueAt) {
        let Some(parsed) = parse_github_issue_only(issue) else { return (None, IssueAt::Unknown) };
        let Some((owner, repo, number)) = parsed.github_parts() else { return (None, IssueAt::Unknown) };
        let _status = self.issue_status_guard(&format!("{owner}/{repo}"), number).await;
        let mv = github::StatusMove::Closed { node };
        let guard = async {
            let Some(ln) = close else { return Some(None) };
            let guard = self.binding_guard(&ln.child).await;
            self.same_ticket_close(ln).unwrap_or(false).then_some(Some(guard))
        };
        let Some(outcome) =
            github::move_issue_status_guarded(&*self.github, owner, repo, number, mv, guard).await.transpose()
        else {
            return (None, IssueAt::Unknown);
        };
        if let Err(e) = &outcome {
            tracing::warn!("settling the Status of closed {owner}/{repo}#{number} failed: {}", e.message);
        }
        let at = match &outcome {
            Ok(IssueStatusOutcome::StillOpen) => IssueAt::Open,
            Ok(IssueStatusOutcome::OtherIssue) => IssueAt::Other,
            Ok(_) => IssueAt::Closed,
            Err(_) => match github::issue_state(&*self.github, owner, repo, number).await {
                Ok(s) if node.zip(s.node.as_deref()).is_some_and(|(want, got)| want != got) => IssueAt::Other,
                Ok(s) if s.open => IssueAt::Open,
                Ok(_) => IssueAt::Closed,
                Err(_) => IssueAt::Unknown,
            },
        };
        let outcome = if matches!(at, IssueAt::Other) { Ok(IssueStatusOutcome::OtherIssue) } else { outcome };
        let view = (!matches!(outcome, Ok(IssueStatusOutcome::NoStatuses | IssueStatusOutcome::StillOpen)))
            .then(|| status_view(owner, repo, number, CLOSED_STATUSES, outcome));
        (view, at)
    }

    pub async fn file_issues(&self, caller: Option<&str>, a: FileIssuesArgs) -> Result<Value> {
        let (planned, sync, report_opt) = validate_batch(a)?;
        let should_report = match (report_opt, caller) {
            (Some(true), None) => bail!("{NO_CALLER}"),
            (Some(flag), _) => flag,
            (None, Some(_)) => true,
            (None, None) => false,
        };
        let order = topo_sort_plan(&planned)?;

        // Pre-flight: resolve every target repository id and every external issue reference before
        // creating any issue so bad repos, nonexistent/guessed #N refs (which could collide with
        // newly allocated numbers and create self-cycles), or an unreachable gh fail with zero
        // partial writes.
        let mut repos: HashMap<String, RepoNode> = HashMap::new();
        for &idx in &order {
            let repo_name = &planned[idx].repo;
            let key = repo_name.to_ascii_lowercase();
            if repos.contains_key(&key) {
                continue;
            }
            let (owner, name) = repo_name.split_once('/').expect("validated owner/name");
            let node = github::read_repo(&*self.github, owner, name)
                .await
                .map_err(|e| anyhow!("wf.fileIssues: cannot read repository {repo_name}: {}", e.message))?;
            repos.insert(key, node);
        }

        let mut caches = WireCaches::new();
        for &idx in &order {
            let item = &planned[idx];
            let item_label =
                item.id.as_ref().map_or_else(|| format!("issues[{}]", item.input_index), |s| format!("item {s:?}"));
            let ext_refs = item.parent.iter().chain(&item.blocked_by).filter_map(|r| match r {
                BatchRef::External(repo, num) => Some((repo.as_str(), *num)),
                BatchRef::Local(_) => None,
            });
            for (ext_repo, ext_num) in ext_refs {
                if let Err(e) = self.resolve_issue_cached(&mut caches, ext_repo, ext_num).await {
                    bail!(
                        "wf.fileIssues: external issue reference {ext_repo}#{ext_num} does not exist or cannot be read ({}); use a local id for issues created in this batch; no issues were created",
                        e.message
                    );
                }
            }
            if let Some(raw_body) = item.body.as_deref()
                && !raw_body.trim().is_empty()
            {
                let will_write_flow = item.parent.is_some()
                    || !item.blocked_by.is_empty()
                    || item.track.is_some()
                    || item.priority.is_some()
                    || !item.touches.is_empty();
                let remaining = remaining_body_outside_replaced_flow(raw_body, will_write_flow);
                let repo_name = &repos[&item.repo.to_ascii_lowercase()].name_with_owner;
                let parsed = flow_body::parse_body(repo_name, &remaining);
                for body_ref in parsed.parents.iter().chain(&parsed.blockers).chain(&parsed.sub_issues) {
                    match body_ref {
                        flow_body::BodyRef::Issue { repo, number } => {
                            if let Err(e) = self.resolve_issue_cached(&mut caches, repo, *number).await {
                                bail!(
                                    "wf.fileIssues: {item_label} body references nonexistent or unreadable issue {repo}#{number} ({}); declare batch dependencies in parent and blockedBy; no issues were created",
                                    e.message
                                );
                            }
                        }
                        flow_body::BodyRef::Symbolic(raw) => {
                            bail!(
                                "wf.fileIssues: {item_label} body contains symbolic dependency {raw:?}; declare dependencies in parent and blockedBy instead; no issues were created"
                            );
                        }
                        flow_body::BodyRef::Malformed(raw) => {
                            bail!(
                                "wf.fileIssues: {item_label} body contains malformed dependency {raw:?}; declare dependencies in parent and blockedBy instead; no issues were created"
                            );
                        }
                        flow_body::BodyRef::OptionalSymbolic(_) => {}
                    }
                }
            }
        }

        let opt_in_label = self
            .config()
            .flow
            .as_ref()
            .and_then(|f| f.opt_in.as_ref())
            .and_then(|o| o.label.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        let cached_thread_meta = match (should_report, caller) {
            (true, Some(me)) => Some(self.thread_meta(me).await),
            _ => None,
        };

        let mut created_by_idx: HashMap<usize, github::CreatedIssue> = HashMap::new();
        let mut out_order: Vec<String> = Vec::with_capacity(order.len());
        let mut out_issues: Vec<Value> = Vec::with_capacity(order.len());
        let mut by_id: BTreeMap<String, Value> = BTreeMap::new();
        let mut all_errors: Vec<Value> = Vec::new();

        for &idx in &order {
            let item = &planned[idx];
            let repo_node = &repos[&item.repo.to_ascii_lowercase()];

            let resolved_parent = item.parent.as_ref().map(|r| match r {
                BatchRef::Local(p_idx) => {
                    let c = &created_by_idx[p_idx];
                    (c.repo.clone(), c.number)
                }
                BatchRef::External(r, n) => (r.clone(), *n),
            });
            let mut resolved_blockers: Vec<(String, u64)> = Vec::with_capacity(item.blocked_by.len());
            for r in &item.blocked_by {
                let target = match r {
                    BatchRef::Local(b_idx) => {
                        let c = &created_by_idx[b_idx];
                        (c.repo.clone(), c.number)
                    }
                    BatchRef::External(repo, n) => (repo.clone(), *n),
                };
                if !resolved_blockers.iter().any(|(er, en)| *en == target.1 && er.eq_ignore_ascii_case(&target.0)) {
                    resolved_blockers.push(target);
                }
            }

            let flow_meta = FlowMeta {
                parent: resolved_parent.as_ref().map(|(r, n)| format_flow_ref(&repo_node.name_with_owner, r, *n)),
                blocked_by: resolved_blockers
                    .iter()
                    .map(|(r, n)| format_flow_ref(&repo_node.name_with_owner, r, *n))
                    .collect(),
                track: item.track.clone(),
                priority: item.priority,
                touches: item.touches.clone(),
            };
            let final_body = merge_flow_body(item.body.as_deref(), &flow_meta);

            let created = match github::create_issue(&*self.github, repo_node, &item.title, &final_body, &[]).await {
                Ok(c) => c,
                Err(e) => {
                    let item_name = item.id.as_deref().unwrap_or(item.title.as_str());
                    if out_issues.is_empty() {
                        bail!(
                            "wf.fileIssues: creating {item_name:?} in {} failed: {}",
                            repo_node.name_with_owner,
                            e.message
                        );
                    }
                    all_errors.push(json!({
                        "issue": item_name,
                        "op": "createIssue",
                        "target": repo_node.name_with_owner,
                        "message": e.message,
                        "permission": e.permission,
                    }));
                    break;
                }
            };

            let created_node = IssueNode {
                id: created.id.clone(),
                repo_id: repo_node.id.clone(),
                repo: created.repo.clone(),
                number: created.number,
                url: created.url.clone(),
                title: created.title.clone(),
                closed: false,
                created_at: None,
                parent: None,
                blocked_by: Vec::new(),
                labels: Vec::new(),
            };
            caches.nodes.insert(node_cache_key(&created.repo, created.number), created_node.clone());

            let item_opt_in = item.queue.then_some(opt_in_label.as_deref()).flatten();
            let labels = desired_labels(item.track.as_deref(), item.priority, item_opt_in, &item.labels);

            let wiring = if sync {
                let plan = WiringPlan {
                    blocked_by: resolved_blockers.clone(),
                    parent: resolved_parent.clone(),
                    replace_parent: false,
                    labels,
                };
                if plan.blocked_by.is_empty() && plan.parent.is_none() && plan.labels.is_empty() {
                    None
                } else {
                    let report = self.wire_issue_node(&created_node, &plan, &mut caches).await;
                    let issue_slug = ref_slug(&created.repo, created.number);
                    for err in &report.errors {
                        all_errors.push(json!({
                            "issue": issue_slug,
                            "op": err.op,
                            "target": err.target,
                            "message": err.message,
                            "permission": err.permission,
                        }));
                    }
                    Some(report)
                }
            } else {
                None
            };

            let issue_status = if sync {
                let status = if item.queue { STATUS_TODO } else { STATUS_BACKLOG };
                self.move_issue_status(&created.url, status, Some(&[STATUS_BACKLOG]), None).await
            } else {
                None
            };

            let short_label = {
                let name = created.repo.rsplit_once('/').map_or(created.repo.as_str(), |(_, n)| n);
                format!("{name}#{}", created.number)
            };

            let reported = if should_report
                && let Some(me) = caller
                && let Some(parsed_issue) = parse_github_issue_only(&created.url)
            {
                match self
                    .record_board_issue(
                        me,
                        &parsed_issue,
                        Some(created.title.clone()),
                        item.note.clone(),
                        cached_thread_meta.as_ref(),
                        Some(&created_node),
                    )
                    .await
                {
                    Ok(v) => Some(v),
                    Err(e) => {
                        let msg = e.to_string();
                        all_errors.push(json!({
                            "issue": ref_slug(&created.repo, created.number),
                            "op": "reportBoard",
                            "target": created.url,
                            "message": msg,
                            "permission": false,
                        }));
                        Some(json!({"added": false, "error": msg}))
                    }
                }
            } else {
                None
            };

            let applied_labels: Vec<String> = wiring
                .as_ref()
                .map(|w| w.labels.iter().filter(|l| l.status != "error").map(|l| l.name.clone()).collect())
                .unwrap_or_default();

            if let Some(id) = &item.id {
                by_id.insert(
                    id.clone(),
                    json!({
                        "repo": created.repo,
                        "number": created.number,
                        "label": short_label,
                        "url": created.url,
                    }),
                );
                out_order.push(id.clone());
            } else {
                out_order.push(short_label.clone());
            }

            let mut view = json!({
                "id": item.id,
                "inputIndex": item.input_index,
                "repo": created.repo,
                "number": created.number,
                "label": short_label,
                "url": created.url,
                "title": created.title,
                "body": final_body,
                "parent": resolved_parent.as_ref().map(|(r, n)| ref_slug(r, *n)),
                "blockedBy": resolved_blockers.iter().map(|(r, n)| ref_slug(r, *n)).collect::<Vec<_>>(),
                "labels": applied_labels,
                "reported": reported,
                "wiring": wiring,
            });
            if let Some(v) = issue_status {
                view["issueStatus"] = v;
            }
            out_issues.push(view);

            created_by_idx.insert(idx, created);
        }

        Ok(json!({
            "ok": all_errors.is_empty(),
            "order": out_order,
            "issues": out_issues,
            "byId": by_id,
            "errors": all_errors,
        }))
    }

    fn canon_key(&self, repo: &str, number: u64) -> String {
        format!("{}#{number}", self.canonical_github_repo(repo).to_ascii_lowercase())
    }

    fn canon_ref(&self, raw: &str) -> Option<String> {
        let issue = parse_github_issue_only(raw)?;
        let (owner, repo, number) = issue.github_parts()?;
        Some(self.canon_key(&format!("{owner}/{repo}"), number))
    }

    fn ticket_marks(&self) -> Result<Vec<At>> {
        let open = self.store.children(BOARD, true)?.into_iter().map(|l| (l.identity, l.label));
        let pending =
            self.store.pending_all()?.into_iter().filter(|p| p.parent == BOARD).map(|p| (p.identity, p.label));
        let mut out = Vec::new();
        for (identity, label) in open.chain(pending) {
            let Some(raw) = github_ticket_key(identity.issue.as_deref(), &label) else { continue };
            if let Some(canon) = self.canon_ref(&raw) {
                out.push(At::new(canon, identity.issue_node.clone()));
            }
            out.push(At::new(raw, identity.issue_node));
        }
        Ok(out)
    }

    fn ticketed(&self, tickets: &[At], i: &NewIssue) -> bool {
        let mut names = self.report_keys(i);
        names.extend([format!("{}#{}", i.repo, i.number).to_ascii_lowercase(), i.label.to_ascii_lowercase()]);
        tickets.iter().any(|t| t.about(&names, i.github.node_id.as_deref()))
    }

    fn report_keys(&self, i: &NewIssue) -> Vec<String> {
        let mut keys = vec![self.canon_key(&i.repo, i.number)];
        if let (Some(repo), Some(number)) = (&i.github.repo, i.github.number) {
            let moved = self.canon_key(repo, number);
            if !keys.contains(&moved) {
                keys.push(moved);
            }
        }
        keys
    }

    fn worker_work(&self, work: &mut Work) -> Result<()> {
        let tickets = self.store.children(BOARD, false)?;
        for t in &tickets {
            if t.closed
                && let Some(key) = t.identity.issue.as_deref().and_then(|i| self.canon_ref(i))
            {
                work.ended.push((At::new(key, t.identity.issue_node.clone()), Ended::Ticket(t.label.clone())));
            }
            for w in self.store.children(&t.child, false)? {
                let Some(key) = w.identity.issue.as_deref().and_then(|i| self.canon_ref(i)) else { continue };
                let key = At::new(key, w.identity.issue_node.clone());
                let v = self.node_view(&w);
                let read = self.live_of(&w.child).is_some();
                let saved = match (&w.pr, read) {
                    (Some(p), false) => self.last_seen_pr(p)?,
                    _ => None,
                };
                let pr = saved.as_ref().unwrap_or(&v["pr"]);
                let state = pr["state"].as_str();
                let number = pr["number"].as_u64();
                let has_pr = pr["url"].is_string();
                let open_pr = has_pr && !matches!(state, Some("merged" | "closed"));
                let text = |k: &str| v[k].as_str().map(String::from);
                let cover = |kind: CoverKind| IssueCover {
                    kind,
                    ticket: t.label.clone(),
                    ticket_thread: t.child.clone(),
                    worker: w.label.clone(),
                    thread: w.child.clone(),
                    link: text("link"),
                    status: text("status"),
                    pr: if kind == CoverKind::Worker { Value::Null } else { pr.clone() },
                };
                let route = |kind: RouteKind, label: String| TriageRoute {
                    kind,
                    label,
                    url: if kind == RouteKind::Pr { pr["url"].as_str().map(String::from) } else { None },
                    thread: Some(w.child.clone()),
                    link: text("link"),
                    id: None,
                };
                if state == Some("merged") {
                    work.covers.push((key.clone(), 0, cover(CoverKind::Merged)));
                } else if open_pr {
                    work.covers.push((key.clone(), 1, cover(CoverKind::Pr)));
                } else if !w.closed {
                    work.covers.push((key.clone(), 2, cover(CoverKind::Worker)));
                }
                let pr_label = number.map_or_else(|| "its pull request".to_string(), |n| format!("PR #{n}"));
                if open_pr {
                    let why = if saved.is_some() {
                        format!(
                            "{pr_label} from worker {} under {} was open when inspan last read it.",
                            w.label, t.label
                        )
                    } else {
                        format!("{pr_label} is open in worker {} under {}.", w.label, t.label)
                    };
                    work.leads.push((key.clone(), Lead { route: route(RouteKind::Pr, pr_label), why }));
                } else if !w.closed {
                    let why = format!("Worker {} under {} is on it.", w.label, t.label);
                    work.leads.push((key.clone(), Lead { route: route(RouteKind::Worker, w.label.clone()), why }));
                }
                match (state, number) {
                    (Some("merged"), Some(n)) => work.ended.push((key, Ended::Merged(n))),
                    (Some("closed"), Some(n)) if w.closed => work.ended.push((key, Ended::Closed(n))),
                    _ if w.closed && !has_pr && read => work.ended.push((key, Ended::Worker(w.label.clone()))),
                    _ => {}
                }
            }
        }
        for p in self.store.pending_all()?.into_iter().filter(|p| p.parent != BOARD) {
            let Some(key) = p.identity.issue.as_deref().and_then(|i| self.canon_ref(i)) else { continue };
            let Some(t) = tickets.iter().find(|t| t.child == p.parent && !t.closed) else { continue };
            let (thread, link) = match &p.thread {
                Some(thread) => (thread.clone(), p.link.clone()),
                None => (t.child.clone(), t.link.clone()),
            };
            let route = TriageRoute {
                kind: RouteKind::Worker,
                label: p.label.clone(),
                url: None,
                thread: Some(thread),
                link,
                id: None,
            };
            let why = format!("Worker {} is starting under {}.", p.label, t.label);
            work.leads.push((At::new(key, p.identity.issue_node.clone()), Lead { route, why }));
        }
        Ok(())
    }

    /// Closed workers under settled tickets whose issue New issues still lists, which the watcher
    /// reads again while their pull request can still change, as it does under unsettled tickets.
    pub(crate) fn settled_workers_on_the_list(&self) -> Result<Vec<String>> {
        let reports: Vec<(Vec<String>, Option<String>)> = self
            .store
            .new_issues()?
            .into_iter()
            .filter(|(_, i)| i.dismissed_at.is_none())
            .map(|(_, i)| (self.report_keys(&i), i.github.node_id))
            .collect();
        let mut out = Vec::new();
        if reports.is_empty() {
            return Ok(out);
        }
        for t in self.store.children(BOARD, false)?.into_iter().filter(|t| t.settled_at.is_some()) {
            for w in self.store.children(&t.child, false)? {
                if !w.closed {
                    continue;
                }
                let Some(key) = w.identity.issue.as_deref().and_then(|i| self.canon_ref(i)) else { continue };
                let at = At::new(key, w.identity.issue_node.clone());
                if reports.iter().any(|(keys, node)| at.about(keys, node.as_deref())) {
                    out.push(w.child);
                }
            }
        }
        Ok(out)
    }

    /// The pull request a worker reported, as the reconcile last saw it, for a worker whose thread
    /// no read has reached since the start: its first one while open, else its newest open
    /// follow-up, as the live view prefers open work.
    fn last_seen_pr(&self, p: &LinkPr) -> Result<Option<Value>> {
        let primary = self.seen_pr(&p.repo, p.number)?;
        if primary.as_ref().is_some_and(|v| v["state"] == "open") {
            return Ok(primary);
        }
        let mut followups = Vec::new();
        for (repo, number) in &p.followups {
            followups.extend(self.seen_pr(repo, *number)?);
        }
        let open = followups.iter().rev().find(|v| v["state"] == "open").cloned();
        Ok(open.or(primary).or_else(|| followups.pop()))
    }

    fn seen_pr(&self, repo: &str, number: u64) -> Result<Option<Value>> {
        let r = ChangeRef::of_key(repo, number);
        let seen = match self.store.pr_seen_get(&r.key(), number)? {
            Some(seen) => seen,
            None => match self.store.pr_seen_get(repo, number)? {
                Some(seen) => seen,
                None => return Ok(None),
            },
        };
        let state = match seen.state.as_str() {
            "OPEN" => "open",
            "MERGED" => "merged",
            "CLOSED" => "closed",
            _ => return Ok(None),
        };
        let pr = json!({"number": number, "url": self.host.url(&r), "state": state, "repository": r.key()});
        Ok(Some(self.pr_view(&pr)))
    }

    fn loose_work(&self, work: &mut Work) -> Result<()> {
        let reports = self.store.reports_with_seq()?;
        let reported_link =
            |thread: &str| reports.iter().find(|(_, i)| i.thread == thread).and_then(|(_, i)| i.thread_link.clone());
        let loose_link = |row: &LoosePr| {
            self.live_of(&row.thread)
                .and_then(|l| l["link"].as_str().map(String::from))
                .or_else(|| reported_link(&row.thread))
        };
        let loose_cover = |row: &LoosePr, kind: CoverKind, pr_state: &str| IssueCover {
            kind,
            ticket: String::new(),
            ticket_thread: String::new(),
            worker: String::new(),
            thread: row.thread.clone(),
            link: loose_link(row),
            status: None,
            pr: json!({"number": row.number, "url": row.url, "state": pr_state, "repository": row.repo}),
        };
        for (row, state) in self.loose_issue_prs()? {
            let row = row.route(&reports).row;
            let Some(key) = self.canon_ref(&row.issue_ref) else { continue };
            let key = At::new(key, row.issue_node.clone());
            match state {
                None => {
                    work.covers.push((key.clone(), 4, loose_cover(&row, CoverKind::Pr, "ended")));
                    work.ended.push((key, Ended::Gone(row.number)));
                }
                Some(State::Open) => {
                    let label = format!("PR #{}", row.number);
                    let why = format!("{label} is open from a thread inspan did not launch.");
                    let route = TriageRoute {
                        kind: RouteKind::Pr,
                        label,
                        url: Some(row.url.clone()),
                        thread: Some(row.thread.clone()).filter(|t| !t.is_empty()),
                        link: loose_link(&row),
                        id: None,
                    };
                    work.covers.push((key.clone(), 1, loose_cover(&row, CoverKind::Pr, "open")));
                    work.leads.push((key, Lead { route, why }));
                }
                Some(State::Merged) => {
                    work.covers.push((key.clone(), 0, loose_cover(&row, CoverKind::Merged, "merged")));
                    work.ended.push((key, Ended::Merged(row.number)));
                }
                Some(State::Closed) => {
                    work.covers.push((key.clone(), 3, loose_cover(&row, CoverKind::Pr, "closed")));
                    work.ended.push((key, Ended::Closed(row.number)));
                }
            }
        }
        Ok(())
    }

    fn card_work(&self, work: &mut Work) -> Result<()> {
        let launches = self.flow_launches();
        for c in self.cards()? {
            if c.open_issue.is_none() && c.flow.is_some() && !launches {
                continue;
            }
            let about = c
                .open_issue
                .as_ref()
                .map(|o| o.issue.clone())
                .or_else(|| c.flow.as_ref().map(|p| format!("{}#{}", p.repo, p.number)));
            let Some(key) = about.as_deref().and_then(|a| self.canon_ref(a)) else { continue };
            let node =
                c.open_issue.as_ref().map_or_else(|| c.flow.as_ref().and_then(|p| p.node.clone()), |o| o.node.clone());
            let key = At::new(key, node);
            let route = TriageRoute {
                kind: RouteKind::Card,
                label: c.label.clone().unwrap_or_else(|| c.id.clone()),
                url: None,
                thread: c.ticket.clone().or_else(|| c.open_issue.as_ref().map(|o| o.ticket.clone())),
                link: c.link.clone(),
                id: Some(c.id.clone()),
            };
            let why = format!("Card {} in Needs you asks about it.", c.id);
            work.leads.push((key, Lead { route, why }));
        }
        Ok(())
    }

    fn flow_work(&self, work: &mut Work) -> Result<()> {
        if !self.flow_launches() {
            return Ok(());
        }
        for run in self.flow_runs()? {
            let why = if run.holds() {
                format!("Flow run {} for {} holds it.", run.id(), run.target)
            } else {
                format!(
                    "Flow run {} for {} was cancelled and holds it until its opt-in label comes off.",
                    run.id(),
                    run.target
                )
            };
            for held in run.held() {
                let Some(key) = self.canon_ref(&held.key()) else { continue };
                let key = At::new(key, held.node.clone());
                let route = TriageRoute {
                    kind: RouteKind::Run,
                    label: run.target.to_string(),
                    url: None,
                    thread: None,
                    link: None,
                    id: Some(run.id()),
                };
                work.leads.push((key, Lead { route, why: why.clone() }));
            }
        }
        for (held, node) in self.flow_queued() {
            let Some(key) = self.canon_ref(&held) else { continue };
            let key = At::new(key, node);
            let route = TriageRoute {
                kind: RouteKind::Queue,
                label: "Flow queue".to_string(),
                url: None,
                thread: None,
                link: None,
                id: None,
            };
            work.leads.push((key, Lead { route, why: "The flow has it queued to launch.".to_string() }));
        }
        let held_back = self.flow_parent_held();
        if held_back.is_empty() {
            return Ok(());
        }
        let open = self.store.children(BOARD, true)?.into_iter().map(|t| (t.identity, t.label, Some(t.child), t.link));
        let pending = self.store.pending_all()?.into_iter().filter(|p| p.parent == BOARD);
        let tickets: Vec<_> = open.chain(pending.map(|p| (p.identity, p.label, p.thread, p.link))).collect();
        let ticket_of = |parent: &str| {
            tickets.iter().find(|(identity, label, ..)| {
                github_ticket_key(identity.issue.as_deref(), label)
                    .is_some_and(|k| self.canon_ref(&k).unwrap_or(k) == parent)
            })
        };
        for (held, hold) in held_back {
            let (Some(key), Some(parent)) = (self.canon_ref(&held), self.canon_ref(&hold.parent)) else { continue };
            let Some((_, label, thread, link)) = ticket_of(&parent) else { continue };
            let route = TriageRoute {
                kind: RouteKind::Ticket,
                label: label.clone(),
                url: None,
                thread: thread.clone(),
                link: link.clone(),
                id: None,
            };
            let why = format!("The flow holds it for ticket {label}, which is open for its parent {}.", hold.parent);
            work.leads.push((At::new(key, hold.node), Lead { route, why }));
        }
        Ok(())
    }

    fn report_work(&self) -> Result<Work> {
        let mut work = Work::default();
        self.worker_work(&mut work)?;
        self.loose_work(&mut work)?;
        work.covers.sort_by_key(|(_, rank, _)| *rank);
        self.card_work(&mut work)?;
        self.flow_work(&mut work)?;
        Ok(work)
    }

    /// The reports New issues lists, newest first, each with its disposition, split into those
    /// not dismissed and those dismissed. A report whose issue has an open or launching board
    /// ticket stays off both lists.
    pub fn new_issues(&self) -> Result<(Vec<NewIssueView>, Vec<NewIssueView>)> {
        let tickets = self.ticket_marks()?;
        let work = self.report_work()?;
        let (mut open, mut dismissed) = (Vec::new(), Vec::new());
        for (seq, i) in self.store.new_issues()?.into_iter().rev() {
            if self.ticketed(&tickets, &i) {
                continue;
            }
            let keys = self.report_keys(&i);
            let node = i.github.node_id.clone();
            let triage = triage::decide(&i, &work.evidence(&keys, node.as_deref()));
            let v = NewIssueView::new(seq, i, work.covered_by(&keys, node.as_deref()), triage);
            if v.dismissed { dismissed.push(v) } else { open.push(v) }
        }
        Ok((open, dismissed))
    }

    /// The id and title of every report the open list shows that GitHub has not said is closed.
    pub(crate) fn open_report_titles(&self) -> Result<Vec<(String, String)>> {
        let tickets = self.ticket_marks()?;
        let rows = self.store.new_issues()?.into_iter().rev();
        Ok(rows
            .filter(|(_, i)| i.dismissed_at.is_none() && i.github.state != ReportState::Closed)
            .filter(|(_, i)| !self.ticketed(&tickets, i))
            .filter_map(|(seq, i)| Some((format!("n{seq}"), i.title?)))
            .collect())
    }

    fn new_issue_row(&self, id: &str) -> Result<(i64, NewIssue)> {
        let seq = seq_of(id)?;
        let i = self.store.new_issue_get(seq)?.ok_or_else(|| anyhow!("no new issue {id:?}"))?;
        Ok((seq, i))
    }

    pub async fn launch_new_issue(&self, id: &str) -> Result<Value> {
        self.launch_new_issue_with(id, LaunchNewIssueConfirm::default()).await
    }

    fn validate_report_launch_row(
        &self,
        i: &NewIssue,
        confirm: &LaunchNewIssueConfirm,
    ) -> Result<std::result::Result<(String, bool), String>> {
        if i.dismissed_at.is_some() {
            return Ok(Err(format!("Cannot launch {}: report is dismissed.", i.label)));
        }
        if i.github.state == ReportState::Closed {
            return Ok(Err(format!("Cannot launch {}: GitHub confirmed the issue closed.", i.label)));
        }
        let current_target = match (&i.github.repo, i.github.number) {
            (Some(repo), Some(number)) => format!("{repo}#{number}"),
            _ => format!("{}#{}", i.repo, i.number),
        };
        if let Some(expected) = confirm.target.as_deref().map(str::trim).filter(|s| !s.is_empty())
            && !expected.eq_ignore_ascii_case(&current_target)
        {
            return Ok(Err(format!(
                "Cannot launch {}: confirmed target {expected} no longer matches {current_target}.",
                i.label
            )));
        }
        if confirm.node_id.is_some() && confirm.node_id != i.github.node_id {
            return Ok(Err(format!("Cannot launch {}: verified GitHub issue identity changed.", i.label)));
        }
        if confirm.relaunch && confirm.node_id.is_none() && i.github.node_id.is_some() {
            return Ok(Err(format!("Cannot launch {}: verified GitHub issue identity changed.", i.label)));
        }
        let keys = self.report_keys(i);
        let work = self.report_work()?;
        let node = i.github.node_id.as_deref();
        let triage = triage::decide(i, &work.evidence(&keys, node));
        if triage.disposition == Disposition::Routed {
            return Ok(Err(format!("Cannot launch {}: {}", i.label, triage.why)));
        }
        let needs_current_open = confirm.relaunch
            || triage.reason == TriageReason::CoverageEnded
            || i.github.stale.is_some()
            || !work.covered_by(&keys, node).is_empty();
        if needs_current_open {
            if i.github.state != ReportState::Open || i.github.stale.is_some() {
                return Ok(Err(format!("Cannot relaunch {}: GitHub has not confirmed a current open state.", i.label)));
            }
            let confirmed_target = confirm.target.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if !confirm.relaunch || confirmed_target.is_none() {
                return Ok(Err(format!(
                    "Cannot relaunch {}: explicit confirmation of {current_target} is required.",
                    i.label
                )));
            }
            if confirm.node_id != i.github.node_id {
                return Ok(Err(format!("Cannot relaunch {}: verified GitHub issue identity changed.", i.label)));
            }
        }
        let require_open = needs_current_open || i.github.state == ReportState::Open;
        Ok(Ok((current_target, require_open)))
    }

    pub(crate) fn revalidate_report_launch_locked(&self, check: &ReportLaunchCheck) -> Result<Option<String>> {
        let Some(i) = self.store.new_issue_get(check.seq)? else {
            return Ok(Some(format!("Cannot launch {}: report is no longer in Triage.", check.id)));
        };
        let (current_target, _) = match self.validate_report_launch_row(&i, &check.confirm)? {
            Ok(ok) => ok,
            Err(why) => return Ok(Some(why)),
        };
        if !current_target.eq_ignore_ascii_case(&check.expected_target) {
            return Ok(Some(format!(
                "Cannot launch {}: target changed from {} to {current_target}.",
                i.label, check.expected_target
            )));
        }
        if i.github.node_id != check.expected_node {
            return Ok(Some(format!("Cannot launch {}: verified GitHub issue identity changed.", i.label)));
        }
        Ok(None)
    }

    pub async fn launch_new_issue_with(&self, id: &str, confirm: LaunchNewIssueConfirm) -> Result<Value> {
        let (seq, i) = self.new_issue_row(id)?;
        let (current_target, require_open) = match self.validate_report_launch_row(&i, &confirm)? {
            Ok(ok) => ok,
            Err(error) => return Ok(json!({ "ok": false, "id": id, "error": error })),
        };
        let issue = match (&i.github.repo, i.github.number) {
            (Some(repo), Some(number)) if !repo.eq_ignore_ascii_case(&i.repo) || number != i.number => {
                format!("{repo}#{number}")
            }
            _ => i.url,
        };
        let check = ReportLaunchCheck {
            id: id.to_string(),
            seq,
            confirm,
            expected_target: current_target,
            expected_node: i.github.node_id.clone(),
        };
        let args = LaunchArgs {
            node: i.github.node_id,
            issue,
            parent_issue: None,
            part: None,
            project: None,
            title: i.title,
            model: None,
            effort: None,
            profile: None,
            note: None,
        };
        let mut r = self.launch_ticket_for_report(args, check, require_open).await?;
        r["id"] = json!(id);
        Ok(r)
    }

    pub async fn dismiss_new_issue(&self, id: &str) -> Result<Value> {
        let _g = self.lock.lock().await;
        let (seq, mut i) = self.new_issue_row(id)?;
        if i.dismissed_at.is_some() {
            bail!("new issue {id} is already dismissed");
        }
        i.dismissed_at = Some(self.now());
        self.store.new_issue_update(seq, &i)?;
        self.changed();
        Ok(json!({"id": id, "dismissed": true}))
    }

    /// Apply GitHub reads of reported issues, each to the report under its key. Takes the board
    /// lock that dismissing and restoring take, so neither is lost to a read. Returns how many
    /// reads changed at least one report.
    pub async fn apply_report_reads(&self, reads: &[ReportRead]) -> Result<usize> {
        self.apply_reads(reads, &HashSet::new(), None).await
    }

    /// [`Wf::apply_report_reads`], putting a launched report under one of the `returning` keys
    /// back on New issues when its read finds the issue reopened after a verified close.
    async fn apply_reads(
        &self,
        reads: &[ReportRead],
        returning: &HashSet<String>,
        targets: Option<&ReportTargets>,
    ) -> Result<usize> {
        let _g = self.lock.lock().await;
        let mut changed = 0;
        let mut failed = None;
        for read in reads {
            match self.store.apply_report_read(read, returning, targets) {
                Ok((c, back)) => {
                    changed += usize::from(c);
                    if let Some(seq) = back {
                        let body = format!(
                            "{}#{} reopened on GitHub after its ticket finished, so its report is back on New issues as n{seq}.",
                            read.asked.to_ascii_lowercase(),
                            read.number
                        );
                        if let Err(e) = self.store.msg_new(WATCHER, BOARD, "note", &body, &self.now()) {
                            tracing::warn!("{body} Noting it on the board failed: {e:#}");
                        }
                    }
                }
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        if changed > 0 {
            self.changed();
        }
        failed.map_or(Ok(changed), Err)
    }

    /// Read on GitHub the state of the reports New issues lists as open, and of the launched reports
    /// whose ticket finished, one owner's due reports a pass, and apply what came back. A launched
    /// report the read finds reopened comes back to New issues. A read that fails still marks each
    /// report it asked about stale, which also moves it to the back of the line. Returns how many
    /// reads changed a report.
    pub(crate) async fn read_report_states(&self) -> Result<usize> {
        let tickets = self.ticket_marks()?;
        let now = self.clock.now();
        let mut reports = Vec::new();
        let mut targets = ReportTargets::default();
        let mut loose_nodes = HashSet::new();
        if tickets.iter().any(|t| t.node.is_none()) {
            let filings = self.store.reports_with_seq()?;
            for row in self.store.loose_prs()?.into_iter().filter(|r| !r.source.yields() && r.ended_at.is_none()) {
                if let Some(node) = row.route(&filings).row.issue_node
                    && !tickets.iter().any(|t| t.node.as_ref() == Some(&node))
                {
                    loose_nodes.insert(node);
                }
            }
        }
        let needs_address = |i: &NewIssue| i.github.node_id.as_ref().is_some_and(|id| loose_nodes.contains(id));
        for (seq, key, i) in self.store.active_report_reads()? {
            if i.dismissed_at.is_none() && i.github.due(now) && (!self.ticketed(&tickets, &i) || needs_address(&i)) {
                targets.active.insert(seq);
                reports.push((key, i));
            }
        }
        let mut returning = HashSet::new();
        for (key, stored, i) in self.store.launched_reports_by_key()? {
            if i.dismissed_at.is_some() || !i.github.launched_due(now) {
                continue;
            }
            if self.ticketed(&tickets, &i) {
                if !needs_address(&i) {
                    continue;
                }
                targets.covered.insert(stored);
            } else {
                returning.insert(stored);
            }
            if !reports.iter().any(|(k, _)| *k == key) {
                reports.push((key, i));
            }
        }
        let due = report_state::due_by_owner(&reports, now);
        let last = self.report_owner.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some((owner, due)) = report_state::next_owner(&due, last.as_deref()) else { return Ok(0) };
        *self.report_owner.lock().unwrap_or_else(|e| e.into_inner()) = Some(owner.clone());
        let plan = report_state::plan(due);
        let at = self.now();
        let (outcomes, failed) = match github::owner_read(self.host.issue_states(&plan.asks)).await {
            Ok(outcomes) if outcomes.len() == plan.asks.len() => (outcomes, None),
            Ok(outcomes) if outcomes.is_empty() => return Ok(0),
            Ok(outcomes) => {
                let why = anyhow!("GitHub returned {} reads for {} reported issues", outcomes.len(), plan.asks.len());
                (Vec::new(), Some(why))
            }
            Err(e) => (Vec::new(), Some(e)),
        };
        let changed = self.apply_reads(&plan.reads(&outcomes, &at), &returning, Some(&targets)).await?;
        failed.map_or(Ok(changed), Err)
    }

    pub async fn restore_new_issue(&self, id: &str) -> Result<Value> {
        let _g = self.lock.lock().await;
        let (seq, mut i) = self.new_issue_row(id)?;
        if i.dismissed_at.is_none() {
            bail!("new issue {id} is not dismissed");
        }
        i.dismissed_at = None;
        i.restored_at = Some(self.now());
        self.store.new_issue_update(seq, &i)?;
        self.changed();
        Ok(json!({"id": id, "dismissed": false}))
    }
}

pub(crate) const STATUS_BACKLOG: &str = "Backlog";
pub(crate) const STATUS_TODO: &str = "Todo";
pub(crate) const STATUS_IN_PROGRESS: &str = "In progress";
pub(crate) const STATUS_IN_REVIEW: &str = "In review";
const CLOSED_STATUSES: &str = "Done or Not planned";

fn status_view(
    owner: &str,
    repo: &str,
    number: u64,
    status: &str,
    outcome: std::result::Result<IssueStatusOutcome, GraphQlError>,
) -> Value {
    let slug = format!("{owner}/{repo}#{number}");
    match outcome {
        Ok(IssueStatusOutcome::Set { status, previous }) => {
            json!({"set": true, "changed": true, "issue": slug, "status": status, "previous": previous})
        }
        Ok(IssueStatusOutcome::Unchanged { status }) => {
            json!({"set": true, "changed": false, "issue": slug, "status": status, "previous": status})
        }
        Ok(IssueStatusOutcome::Kept { status: current }) => json!({
            "set": false, "issue": slug, "reason": "kept", "status": current,
            "message": format!("{slug} is already at {current:?}, so it was not moved to {status:?}"),
        }),
        Ok(IssueStatusOutcome::NoStatuses) => json!({
            "set": false, "issue": slug, "reason": "noStatuses",
            "message": format!("{owner}/{repo} has no planning statuses; {slug} was left as is"),
        }),
        Ok(IssueStatusOutcome::UnknownStatus { wanted, available }) => json!({
            "set": false, "issue": slug, "reason": "unknownStatus", "available": available,
            "message": format!("{owner}/{repo} has no planning status named {wanted:?}; {slug} was left as is"),
        }),
        Ok(IssueStatusOutcome::IssueClosed { status: current }) => json!({
            "set": false, "issue": slug, "reason": "closed", "status": current,
            "message": format!("{slug} is closed, so it was not moved to {status:?}"),
        }),
        Ok(IssueStatusOutcome::OtherIssue) => json!({
            "set": false, "issue": slug, "reason": "otherIssue",
            "message": format!("{slug} now names a different issue than its ticket worked, so it was left as is"),
        }),
        Ok(IssueStatusOutcome::StillOpen) => json!({
            "set": false, "issue": slug, "reason": "open",
            "message": format!("{slug} is still open, so it was not moved to {status}"),
        }),
        Err(e) => json!({
            "set": false, "issue": slug, "reason": "failed", "permission": e.permission,
            "message": format!("setting {slug} to {status:?} failed: {}", e.message),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow_body::{BodyRef, parse_body};

    #[test]
    fn evidence_about_another_node_at_the_same_address_is_left_out() {
        let lead = |label: &str| Lead {
            route: TriageRoute {
                kind: RouteKind::Worker,
                label: label.into(),
                url: None,
                thread: None,
                link: None,
                id: None,
            },
            why: format!("{label} has it."),
        };
        let old = "acme/old#4".to_string();
        let work = Work {
            covers: Vec::new(),
            leads: vec![
                (At::new(old.clone(), Some("I_other".into())), lead("other")),
                (At::new(old.clone(), None), lead("unnamed")),
                (At::new(old.clone(), Some("I_4".into())), lead("same")),
            ],
            ended: vec![(At::new(old.clone(), Some("I_other".into())), Ended::Merged(9))],
        };
        let keys = [old, "acme/new#4".to_string()];
        let labels = |e: Evidence| e.leads.into_iter().map(|l| l.route.label).collect::<Vec<_>>();
        assert_eq!(labels(work.evidence(&keys, Some("I_4"))), ["unnamed", "same"]);
        assert!(work.evidence(&keys, Some("I_4")).ended.is_empty());
        assert_eq!(labels(work.evidence(&keys, None)), ["other", "unnamed", "same"]);
    }

    #[test]
    fn flow_block_round_trips_through_flow_body_parser() {
        let meta = FlowMeta {
            parent: Some("#254".into()),
            blocked_by: vec!["#255".into(), "Other/lib#12".into()],
            track: Some("flow-dag".into()),
            priority: Some("high"),
            touches: vec!["src/issues.rs".into(), "src/github.rs".into()],
        };
        let body = merge_flow_body(Some("## Goal\n\nWire native links."), &meta);
        assert!(body.contains("## Flow\n- Parent: #254\n- Blocked by: #255, Other/lib#12\n- Track: flow-dag\n- Priority: high\n- Touches: `src/issues.rs`, `src/github.rs`"), "{body}");

        let parsed = parse_body("Acme/widgets", &body);
        assert_eq!(parsed.parents, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 254 }]);
        assert_eq!(
            parsed.blockers,
            vec![
                BodyRef::Issue { repo: "Acme/widgets".into(), number: 255 },
                BodyRef::Issue { repo: "Other/lib".into(), number: 12 },
            ]
        );
        assert_eq!(parsed.track.as_deref(), Some("flow-dag"));
        assert_eq!(parsed.touches, vec!["src/issues.rs", "src/github.rs"]);
    }

    #[test]
    fn merge_flow_body_replaces_existing_flow_section_and_ignores_fenced_examples() {
        let meta = FlowMeta {
            parent: Some("#10".into()),
            blocked_by: vec!["#11".into()],
            track: Some("auth".into()),
            priority: Some("medium"),
            touches: vec!["src/auth.rs".into()],
        };

        // Existing ## Flow section between two sections is replaced in place.
        let with_old = "## Goal\nDo work.\n\n## Flow\n- Parent: P0\n- Blocked by: P1\n\n## Notes\nKeep this.";
        let replaced = merge_flow_body(Some(with_old), &meta);
        assert!(!replaced.contains("Parent: P0"), "{replaced}");
        assert!(replaced.contains("## Notes\nKeep this."), "{replaced}");
        let parsed = parse_body("Acme/widgets", &replaced);
        assert_eq!(parsed.parents, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 10 }]);
        assert_eq!(parsed.blockers, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 11 }]);
        assert_eq!(parsed.track.as_deref(), Some("auth"));
        assert_eq!(parsed.touches, vec!["src/auth.rs"]);

        // A ## Flow inside a fenced code block is NOT replaced; real block is appended.
        let with_fence = "## Example\n```markdown\n## Flow\n- Parent: #999\n```\n";
        let appended = merge_flow_body(Some(with_fence), &meta);
        assert!(appended.contains("- Parent: #999"), "fenced example must stay intact:\n{appended}");
        let parsed = parse_body("Acme/widgets", &appended);
        assert_eq!(parsed.parents, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 10 }]);
        assert_eq!(parsed.blockers, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 11 }]);

        // Unclosed top-level code fence or HTML comment is closed before appending ## Flow.
        let unclosed_fence = "## Notes\n```rust\nfn main() {}";
        let fixed_fence = merge_flow_body(Some(unclosed_fence), &meta);
        let parsed_fence = parse_body("Acme/widgets", &fixed_fence);
        assert_eq!(parsed_fence.parents, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 10 }]);
        assert_eq!(parsed_fence.blockers, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 11 }]);

        let unclosed_comment = "## Notes\n<!-- unfinished draft comment";
        let fixed_comment = merge_flow_body(Some(unclosed_comment), &meta);
        let parsed_comment = parse_body("Acme/widgets", &fixed_comment);
        assert_eq!(parsed_comment.parents, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 10 }]);
        assert_eq!(parsed_comment.blockers, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 11 }]);

        // Trailing non-breaking space on a closing fence trims away before inspection so no spurious fence is added.
        let nbsp_fence = "```\nexample\n```\u{00A0}";
        let fixed_nbsp = merge_flow_body(Some(nbsp_fence), &meta);
        let parsed_nbsp = parse_body("Acme/widgets", &fixed_nbsp);
        assert_eq!(parsed_nbsp.parents, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 10 }]);
        assert_eq!(parsed_nbsp.blockers, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 11 }]);

        // A ## Flow heading inside a list item is NOT treated as a top-level Flow section, so
        // trailing prose outside the list is preserved instead of overwritten.
        let list_heading = "- Example\n  ## Flow\n  example metadata\n\nOutside description";
        let merged_list = merge_flow_body(Some(list_heading), &meta);
        assert!(merged_list.contains("Outside description"), "prose after list heading must stay:\n{merged_list}");
        let parsed_list = parse_body("Acme/widgets", &merged_list);
        assert_eq!(parsed_list.parents, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 10 }]);
        assert_eq!(parsed_list.blockers, vec![BodyRef::Issue { repo: "Acme/widgets".into(), number: 11 }]);
    }

    #[test]
    fn normalize_track_handles_multibyte_unicode_without_panicking() {
        assert_eq!(normalize_track(Some("café-é".into()), "wf.issue").unwrap().as_deref(), Some("café-é"));
        assert_eq!(normalize_track(Some("caféé".into()), "wf.issue").unwrap().as_deref(), Some("caféé"));
        assert_eq!(normalize_track(Some("Track: café-é".into()), "wf.issue").unwrap().as_deref(), Some("café-é"));
    }

    #[test]
    fn topo_sort_orders_parents_and_blockers_and_rejects_cycles() {
        let args: FileIssuesArgs = serde_json::from_value(json!({
            "repo": "Acme/widgets",
            "issues": [
                {"id": "P2", "title": "Phase 2", "parent": "E", "blockedBy": ["P1"]},
                {"id": "P1", "title": "Phase 1", "parent": "E", "blockedBy": ["P0"]},
                {"id": "P0", "title": "Phase 0", "parent": "E"},
                {"id": "E", "title": "Epic"}
            ]
        }))
        .unwrap();
        let (planned, _, _) = validate_batch(args).unwrap();
        let order = topo_sort_plan(&planned).unwrap();
        let ids: Vec<&str> = order.iter().map(|&i| planned[i].id.as_deref().unwrap()).collect();
        assert_eq!(ids, vec!["E", "P0", "P1", "P2"]);

        // Mixed parent + blocker cycle is rejected.
        let cyclic: FileIssuesArgs = serde_json::from_value(json!({
            "repo": "Acme/widgets",
            "issues": [
                {"id": "A", "title": "A", "parent": "B"},
                {"id": "B", "title": "B", "blockedBy": ["A"]}
            ]
        }))
        .unwrap();
        let (planned, _, _) = validate_batch(cyclic).unwrap();
        let err = topo_sort_plan(&planned).unwrap_err().to_string();
        assert!(err.contains("cycle"), "{err}");
    }

    #[tokio::test]
    async fn an_issue_lock_nobody_holds_is_dropped() {
        let mut locks = HashMap::new();
        let held = shared_lock(&mut locks, "acme/widgets#1".into());
        let guard = held.lock().await;
        let waiter = shared_lock(&mut locks, "acme/widgets#1".into());
        drop(shared_lock(&mut locks, "acme/widgets#2".into()));
        drop(shared_lock(&mut locks, "acme/widgets#3".into()));
        let mut keys: Vec<&str> = locks.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["acme/widgets#1", "acme/widgets#3"]);
        assert!(std::sync::Arc::ptr_eq(&held, &waiter));
        drop(guard);
        drop((held, waiter));
        drop(shared_lock(&mut locks, "acme/widgets#4".into()));
        assert_eq!(locks.keys().map(String::as_str).collect::<Vec<_>>(), ["acme/widgets#4"]);
    }
}
