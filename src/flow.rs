use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Card, Claimed, LaunchArgs, Own, Prelaunch, card_text, chip};
use crate::config::{Config, FlowConfig, Launch, OptIn};
use crate::flow_body::{self, BodyRef, Candidate, ParsedBody, RefRole, ResolveOutcome};
use crate::flow_git::{
    self, ActiveBranchLink, ActivePartLink, CodeDepEdge, FileConflictEdge, IssueFileInput, LiveConflictInput,
    LocalRepoInfo, OpenPr, PrStackEdge, RepoPrs, SourceControlInput, TargetPath,
};
use crate::flow_run::{FlowRun, NoticeReads, RunMembers, RunState, RunTarget, RunViews, plan_active_runs};
use crate::github::{
    FLOW_BRANCH_MERGED, FLOW_ISSUE_CLOSED_BY_PRS_TAIL, FLOW_ISSUE_CROSS_REFS_TAIL, FLOW_ISSUE_OPEN_PRS, FLOW_OPEN_PRS,
    FLOW_OPEN_PRS_TAIL, FLOW_PR_FILES, FLOW_RESERVE_OPEN_PRS, FLOW_RESERVE_OPEN_PRS_TAIL, errors, flow_pr_fields,
    issue_pr_ref_fields,
};
use crate::wf::Wf;

mod cache;
mod pr_files;
mod scope;
pub(crate) use cache::{Fresh, ScanCache};
pub(crate) use pr_files::PrFiles;
pub(crate) use scope::{ReadScope, RepoRead};

pub const EXTERNAL: &str = "blocked: external";
pub const BLOCKED_LABEL: &str = "blocked";
pub const LAUNCH: &str = "launch";
pub const SKIP: &str = "skip";
const PRIORITIES: [&str; 3] = ["high", "medium", "low"];
const SKIPPED: &str = crate::store::FLOW_SKIP;
const HELD: &str = crate::store::FLOW_DONE;
const REPO_READ_CONCURRENCY: usize = 4;
const LOCAL_REPO_CONCURRENCY: usize = 4;

const FLOW_QUEUED: &str = "flow_queued";
pub const FLOW_TICKETS: &str = "query FlowTickets(";

const TICKET_KIND: &str = " kind: issueOrPullRequest(number: $n{i}) { __typename }";

macro_rules! issue_state_fields {
    () => {
        "id number title url body createdAt state"
    };
}

macro_rules! opt_in_fields {
    () => {
        "labels(first: 100) { nodes { name } }
        milestone { title dueOn }"
    };
}

macro_rules! issue_fields {
    () => {
        concat!(
            issue_state_fields!(),
            "
        ",
            opt_in_fields!(),
            "
        parent { id number title url createdAt state repository { nameWithOwner } }
        blockedBy(first: 100) { totalCount nodes { id number title url createdAt state repository { nameWithOwner } } }
        subIssues(first: 100) { totalCount nodes { id number title url createdAt state repository { nameWithOwner } } }
        ",
            issue_pr_ref_fields!()
        )
    };
}

macro_rules! open_issues {
    ($filter:literal) => {
        concat!(
            "issues(states: OPEN, ",
            $filter,
            "first: 100, after: $after, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { ",
            issue_fields!(),
            " }
    }"
        )
    };
}

macro_rules! first_open_issues {
    ($label:literal, $filter:literal) => {
        concat!(
            "query FlowIssues($owner: String!, $name: String!, ",
            $label,
            "$after: String, $withPrs: Boolean!, $withPrFiles: Boolean!) {
  repository(owner: $owner, name: $name) {
    id nameWithOwner
    defaultBranchRef { name }
    ",
            open_issues!($filter),
            "
    pullRequests(states: OPEN, first: 100, orderBy: {field: UPDATED_AT, direction: DESC}) @include(if: $withPrs) {
      pageInfo { hasNextPage endCursor }
      nodes { ",
            flow_pr_fields!(),
            " }
    }
  }
}"
        )
    };
}

macro_rules! closed_issues {
    () => {
        "issues(states: CLOSED, first: 100, after: $after, orderBy: {field: UPDATED_AT, direction: DESC}) {
      pageInfo { hasNextPage endCursor }
      nodes {
        id number title url body createdAt state
        parent { id number title url createdAt state repository { nameWithOwner } }
      }
    }"
    };
}

macro_rules! issue_tail {
    ($label:literal, $issues:expr) => {
        concat!(
            "query FlowIssues($repoId: ID!, ",
            $label,
            "$after: String) {
  repository: node(id: $repoId) {
    ... on Repository { id nameWithOwner ",
            $issues,
            " }
  }
}"
        )
    };
}

pub const FLOW_ISSUES: &str = first_open_issues!("$label: String!, ", "labels: [$label], ");
pub const FLOW_OPEN_ISSUES: &str = first_open_issues!("", "");
pub const FLOW_CLOSED_ISSUES: &str = concat!(
    "query FlowIssues($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    id nameWithOwner
    ",
    closed_issues!(),
    "
  }
}"
);
const FLOW_ISSUES_TAIL: &str = issue_tail!("$label: String!, ", open_issues!("labels: [$label], "));
const FLOW_OPEN_ISSUES_TAIL: &str = issue_tail!("", open_issues!(""));
const FLOW_CLOSED_ISSUES_TAIL: &str = issue_tail!("", closed_issues!());

const TRACK: &str = "track:";
const TRACK_SUFFIX: &str = "-track";
const AREA: &str = "area:";
pub const BLOCKED_BY: &str = "blockedBy";
pub const PARENT: &str = "parent";
pub const PR_STACK: &str = "prStack";
pub const FILE_CONFLICT: &str = "fileConflict";
pub const CODE_DEP: &str = "codeDep";
pub const SOURCE_GITHUB: &str = "github";
pub const SOURCE_BODY: &str = "body";
pub const SOURCE_GIT: &str = "git";
pub const SOURCE_CODE: &str = "code";
pub const WARN_CYCLE: &str = "cycle";
pub const WARN_UNRESOLVED: &str = "unresolved";
pub const WARN_BLOCKED_LABEL: &str = "blockedLabel";

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct IssueRef {
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub url: String,
    pub title: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Milestone {
    pub title: String,
    pub due_on: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FlowIssue {
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub url: String,
    pub title: String,
    pub priority: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub milestone: Option<Milestone>,
    pub created_at: String,
    pub parent: Option<IssueRef>,
    pub unblocked_by: Vec<IssueRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<crate::flow_wait::WaitReason>,
    #[serde(skip)]
    pub(crate) key: String,
    #[serde(skip)]
    pub(crate) node: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FlowPick {
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub url: String,
    pub title: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub node: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrStackBlock {
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_pr: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FileConflictBlock {
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub url: String,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OpenPrBlock {
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub draft: bool,
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CandidateOpenPr {
    pub(crate) repo: String,
    pub(crate) number: u64,
    pub(crate) url: String,
    pub(crate) draft: bool,
    pub(crate) author: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) is_cross_repository: bool,
    pub(crate) head_ref_name: String,
}

impl CandidateOpenPr {
    fn into_block(self) -> OpenPrBlock {
        OpenPrBlock {
            repo: self.repo,
            number: self.number,
            url: self.url,
            draft: self.draft,
            author: self.author,
            title: self.title,
        }
    }

    fn to_block(&self) -> OpenPrBlock {
        OpenPrBlock {
            repo: self.repo.clone(),
            number: self.number,
            url: self.url.clone(),
            draft: self.draft,
            author: self.author.clone(),
            title: self.title.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BlockedIssue {
    #[serde(flatten)]
    pub issue: FlowIssue,
    pub blockers: Vec<IssueRef>,
    pub more_blockers: bool,
    pub external: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocked_label: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pr_stack: Vec<PrStackBlock>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_conflicts: Vec<FileConflictBlock>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_prs: Vec<OpenPrBlock>,
    #[serde(skip)]
    #[cfg_attr(test, ts(skip))]
    pub(crate) stacked: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FlowTicket {
    pub label: String,
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub thread: Option<String>,
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub uncounted: Option<Uncounted>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Uncounted {
    PullRequest,
    WatchesRun,
    NotInFlow,
    Paused,
    Idle,
}

/// A sub-issue the flow holds back while its parent's ticket is open: the parent's key, and the
/// sub-issue's own GitHub node id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParentHold {
    pub(crate) parent: String,
    pub(crate) node: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FlowView {
    pub enabled: bool,
    pub launch: Option<Launch>,
    pub max_tickets: usize,
    pub max_tickets_total: usize,
    pub active: usize,
    pub free: usize,
    pub running: Vec<FlowTicket>,
    pub queue: Vec<FlowIssue>,
    pub blocked: Vec<BlockedIssue>,
    pub skipped: Vec<FlowIssue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<crate::flow_run::RunView>,
    #[serde(skip)]
    pub(crate) parent_held: HashMap<String, ParentHold>,
    #[serde(skip)]
    pub(crate) held_blockers: Vec<(String, String)>,
    #[serde(skip)]
    pub(crate) stalled: HashMap<String, Option<String>>,
    #[serde(skip)]
    pub(crate) conflicts: Option<BTreeMap<String, HashSet<String>>>,
    #[serde(skip)]
    pub(crate) planning: Option<Box<FlowView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::flow_wait::FlowCapacity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<Graph>,
    #[serde(flatten)]
    pub rollups: crate::flow_rollup::FlowRollups,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GraphWarning {
    pub kind: &'static str,
    pub message: String,
    pub nodes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NodeWarning {
    pub kind: &'static str,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DismissedEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
    pub at: String,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub warnings: Vec<GraphWarning>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dismissed_edges: Vec<DismissedEdge>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
    pub source: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_pr: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GraphTicket {
    pub thread: Option<String>,
    pub link: Option<String>,
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub url: String,
    pub title: Option<String>,
    pub state: Option<&'static str>,
    pub tracked: bool,
    pub labels: Vec<String>,
    pub priority: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub milestone: Option<Milestone>,
    pub track: String,
    pub track_by: &'static str,
    pub parent: Option<String>,
    pub sub_issues: Vec<String>,
    pub more_sub_issues: bool,
    pub blocked_by: Vec<String>,
    pub more_blockers: bool,
    pub unlocks: Vec<String>,
    pub flow_list: Option<&'static str>,
    pub ready: bool,
    pub external: bool,
    pub ticket: Option<GraphTicket>,
    pub warnings: Vec<NodeWarning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opt_in: Option<NodeOptIn>,
    #[serde(flatten)]
    pub reach: crate::flow_rollup::NodeReach,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NodeOptIn {
    pub on: bool,
    pub in_flow: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<&'static str>,
}

pub const OPT_IN_UNCOVERED: &str = "The flow does not cover this repository";
pub const OPT_IN_CLOSED: &str = "Closed issues stay out of the flow";
pub const OPT_IN_UNREAD: &str = "This issue was not read from GitHub";
pub const OPT_IN_RUNNING: &str = "A ticket is running for this issue";
pub const OPT_IN_EXTERNAL: &str = "External issues wait on work outside the flow";
pub const OPT_IN_NO_LABEL: &str = "flow.optIn sets no label to toggle";

#[derive(Clone, Default)]
struct CoveredRepos {
    all: Vec<String>,
    by_short: BTreeMap<String, Option<String>>,
}

impl CoveredRepos {
    fn insert(&mut self, full: String) {
        if self.all.iter().any(|r| r.eq_ignore_ascii_case(&full)) {
            return;
        }
        let short = full.rsplit_once('/').map_or(full.as_str(), |(_, n)| n).to_ascii_lowercase();
        self.by_short
            .entry(short)
            .and_modify(|slot| {
                if slot.as_deref().is_some_and(|prev| !prev.eq_ignore_ascii_case(&full)) {
                    *slot = None;
                }
            })
            .or_insert_with(|| Some(full.clone()));
        self.all.push(full);
    }

    fn contains(&self, repo: &str) -> bool {
        self.all.iter().any(|c| c.eq_ignore_ascii_case(repo))
    }

    fn resolve_short(&self, short: &str) -> Option<String> {
        self.by_short.get(&short.to_ascii_lowercase()).and_then(Clone::clone)
    }

    fn is_ambiguous_short(&self, short: &str) -> bool {
        matches!(self.by_short.get(&short.to_ascii_lowercase()), Some(None))
    }

    fn tracked_set(&self) -> HashSet<String> {
        self.all.iter().map(|r| r.to_ascii_lowercase()).collect()
    }
}

struct RunInputs<'a> {
    closed: &'a HashSet<String>,
    late: &'a (HashSet<i64>, HashSet<String>),
    most: Option<usize>,
    conflicts: Option<&'a BTreeMap<String, HashSet<String>>>,
}

#[derive(Clone)]
struct Reads {
    reads: Vec<Read>,
    covered: CoveredRepos,
    unreadable: CoveredRepos,
    unreadable_projects: HashSet<String>,
    has_unavailable_discovery: bool,
    aliases: std::collections::HashMap<String, String>,
    open_prs: BTreeMap<String, RepoPrs>,
    workspaces: BTreeMap<String, Vec<PathBuf>>,
    ticketed: Ticketed,
}

#[derive(Clone, Default)]
struct Ticketed {
    issues: Vec<Read>,
    pull_requests: HashSet<String>,
}

struct ResolvedRepo {
    repo: String,
    explicit: bool,
    project_ids: Vec<String>,
}

struct ResolvedRepos {
    repos: Vec<ResolvedRepo>,
    unavailable_projects: Vec<String>,
    workspaces: BTreeMap<String, Vec<PathBuf>>,
}

pub(crate) struct MissingFlowIssue {
    thread: String,
    paths: BTreeSet<TargetPath>,
}

struct TicketReads {
    closed: HashSet<String>,
    missing: HashSet<String>,
    pull_requests: HashSet<String>,
    extra: Vec<Read>,
}

impl TicketReads {
    fn ticketed(&self) -> Ticketed {
        Ticketed { issues: self.extra.clone(), pull_requests: self.pull_requests.clone() }
    }
}

struct LiveChecks {
    missing: HashSet<String>,
    covered: CoveredRepos,
    aliases: std::collections::HashMap<String, String>,
    closed: HashSet<String>,
    sc: SourceControlEdges,
    serialize: bool,
}

enum Retry {
    Pick,
    Card,
}

struct LaunchBlock {
    reason: String,
    retry: Option<Retry>,
}

impl LaunchBlock {
    fn held(reason: String) -> Self {
        Self { reason, retry: None }
    }

    fn failed(error: anyhow::Error, retry: Retry) -> Self {
        Self { reason: format!("live file conflict check failed: {error:#}"), retry: Some(retry) }
    }
}

pub(crate) enum ManualOpenPrCheck {
    Clear,
    OpenPr,
    Closed,
}

pub(crate) enum OpenPrReserveBlock {
    Held(String),
    Retryable(String),
    TargetChanged { why: String, node_moved: bool },
}

pub(crate) struct LiveOpenPrSnapshot {
    cand_repo: String,
    number: u64,
    issue_prs: Vec<CandidateOpenPr>,
    repo_prs: RepoPrs,
}

#[derive(Clone, Debug, Default)]
struct OwnedPrEntry {
    ticket_node: Option<String>,
    prs: HashSet<(String, u64)>,
    branches: HashSet<(String, String)>,
}

#[derive(Clone, Debug, Default)]
struct OwnedTicketPrs {
    by_issue: HashMap<String, Vec<OwnedPrEntry>>,
}

impl OwnedTicketPrs {
    fn owns(
        &self,
        issue_key: &str,
        issue_node: Option<&str>,
        pr: &CandidateOpenPr,
        aliases: &HashMap<String, String>,
    ) -> bool {
        let Some(entries) = self.by_issue.get(issue_key) else {
            return false;
        };
        let pr_repo = canonicalize_repo(aliases, &pr.repo).to_ascii_lowercase();
        entries.iter().any(|e| {
            if e.ticket_node.as_deref().zip(issue_node).is_some_and(|(a, b)| a != b) {
                return false;
            }
            if e.prs.contains(&(pr_repo.clone(), pr.number)) {
                return true;
            }
            !pr.is_cross_repository
                && !pr.head_ref_name.is_empty()
                && e.branches.contains(&(pr_repo.clone(), pr.head_ref_name.clone()))
        })
    }
}

struct IssueLivePrs {
    closed: bool,
    open_prs: Vec<CandidateOpenPr>,
}

enum IssueOpenPrReadError {
    TargetChanged { why: String, node_moved: bool },
    Retryable(anyhow::Error),
}

#[derive(Clone, Default)]
struct SourceControlEdges {
    pr_stacks: Vec<PrStackEdge>,
    file_conflicts: Vec<FileConflictEdge>,
    code_deps: Vec<CodeDepEdge>,
    conflict_index: BTreeMap<String, Vec<(String, usize, bool)>>,
    open_pr_candidates: BTreeMap<String, Vec<CandidateOpenPr>>,
    known_refs: BTreeMap<String, Target>,
    static_issue_paths: BTreeMap<String, BTreeSet<TargetPath>>,
    local_repos: BTreeMap<String, LocalRepoInfo>,
    parent_of: BTreeMap<String, Vec<String>>,
    active_links: String,
}

struct SourceControlEdgesParts {
    pr_stacks: Vec<PrStackEdge>,
    file_conflicts: Vec<FileConflictEdge>,
    code_deps: Vec<CodeDepEdge>,
    open_pr_candidates: BTreeMap<String, Vec<CandidateOpenPr>>,
    known_refs: BTreeMap<String, Target>,
    static_issue_paths: BTreeMap<String, BTreeSet<TargetPath>>,
    local_repos: BTreeMap<String, LocalRepoInfo>,
    parent_of: BTreeMap<String, Vec<String>>,
    active_links: String,
}

struct Built {
    view: FlowView,
    triage: Option<TriageSnapshot>,
    run: Option<RunViews>,
    at: String,
    scan: u64,
    writes: Option<u64>,
}

#[derive(Clone, Copy)]
struct SourceControlOpts {
    with_file_conflicts: bool,
    with_code_deps: bool,
}

impl SourceControlEdges {
    fn new(parts: SourceControlEdgesParts) -> Self {
        let mut conflict_index: BTreeMap<String, Vec<(String, usize, bool)>> = BTreeMap::new();
        for (idx, c) in parts.file_conflicts.iter().enumerate() {
            let ka = node_key(&c.from.0, c.from.1);
            let kb = node_key(&c.to.0, c.to.1);
            conflict_index.entry(ka.clone()).or_default().push((kb.clone(), idx, true));
            conflict_index.entry(kb).or_default().push((ka, idx, false));
        }
        Self {
            pr_stacks: parts.pr_stacks,
            file_conflicts: parts.file_conflicts,
            code_deps: parts.code_deps,
            conflict_index,
            open_pr_candidates: parts.open_pr_candidates,
            known_refs: parts.known_refs,
            static_issue_paths: parts.static_issue_paths,
            local_repos: parts.local_repos,
            parent_of: parts.parent_of,
            active_links: parts.active_links,
        }
    }

    fn conflict_adj(&self) -> BTreeMap<String, HashSet<String>> {
        self.conflict_index
            .iter()
            .map(|(k, peers)| (k.clone(), peers.iter().map(|(pk, _, _)| pk.clone()).collect()))
            .collect()
    }

    fn conflicts_with_running(&self, key: &str, running_open: &HashSet<String>) -> Vec<FileConflictBlock> {
        let Some(peers) = self.conflict_index.get(key) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (peer_key, idx, peer_is_to) in peers {
            if !running_open.contains(peer_key) {
                continue;
            }
            let c = &self.file_conflicts[*idx];
            let (repo, number) = if *peer_is_to { &c.to } else { &c.from };
            let iref = self.known_refs.get(peer_key).map(|t| &t.to);
            out.push(FileConflictBlock {
                repo: iref.map_or_else(|| repo.clone(), |r| r.repo.clone()),
                number: *number,
                label: iref.map_or_else(|| label_of(repo, *number), |r| r.label.clone()),
                url: iref.map_or_else(|| format!("https://github.com/{repo}/issues/{number}"), |r| r.url.clone()),
                files: c.files.clone(),
            });
        }
        out.sort_by(|a, b| a.repo.to_ascii_lowercase().cmp(&b.repo.to_ascii_lowercase()).then(a.number.cmp(&b.number)));
        out
    }
}

impl Reads {
    fn capacity_repos(&self) -> CoveredRepos {
        let mut out = self.covered.clone();
        for repo in &self.unreadable.all {
            out.insert(repo.clone());
        }
        out
    }
}

#[derive(Clone)]
struct Ticket {
    label: String,
    thread: Option<String>,
    link: Option<String>,
    repo: Option<String>,
    project: Option<String>,
    issue: Option<String>,
    node: Option<String>,
    status: String,
    paused: bool,
    binding: Option<crate::store::Stamp>,
}

fn elsewhere(t: &Ticket, at: Option<&str>) -> bool {
    t.node.as_deref().zip(at).is_some_and(|(mine, there)| mine != there)
}

fn placed_by_node<'a>(mut tickets: Vec<Ticket>, issues: impl IntoIterator<Item = &'a FlowIssue>) -> Vec<Ticket> {
    let by_node: std::collections::HashMap<&str, &FlowIssue> =
        issues.into_iter().filter_map(|i| Some((i.node.as_deref()?, i))).collect();
    for t in &mut tickets {
        if let Some(i) = t.node.as_deref().and_then(|id| by_node.get(id)) {
            t.issue = Some(format!("{}#{}", i.repo, i.number));
            t.repo = Some(i.repo.clone());
        }
    }
    tickets
}

#[derive(Clone)]
struct Target {
    to: IssueRef,
    state: Option<&'static str>,
    source: &'static str,
    node: Option<String>,
    created_at: Option<String>,
}

#[derive(Clone)]
struct Read {
    issue: FlowIssue,
    state: Option<&'static str>,
    labels: Vec<String>,
    body_text: String,
    body_track: Option<String>,
    body_touches: Vec<String>,
    body_parsed: ParsedBody,
    open_blockers: Vec<IssueRef>,
    more_blockers: bool,
    blockers: Vec<Target>,
    parent: Option<Target>,
    extra_parents: Vec<Target>,
    subs: Vec<Target>,
    more_subs: bool,
    unresolved_blockers: Vec<String>,
    pr_stack: Vec<PrStackBlock>,
    issue_open_prs: Vec<CandidateOpenPr>,
    warnings: Vec<NodeWarning>,
}

pub(crate) fn label_of(repo: &str, number: u64) -> String {
    let name = repo.rsplit_once('/').map_or(repo, |(_, n)| n);
    format!("{name}#{number}")
}

fn issue_ref(v: &Value) -> Option<IssueRef> {
    Some(issue_ref_at(v["repository"]["nameWithOwner"].as_str()?, v["number"].as_u64()?, v))
}

fn issue_ref_at(repo: &str, number: u64, v: &Value) -> IssueRef {
    IssueRef {
        label: label_of(repo, number),
        url: v["url"].as_str().map_or_else(|| format!("https://github.com/{repo}/issues/{number}"), String::from),
        title: v["title"].as_str().map(String::from),
        repo: repo.to_string(),
        number,
    }
}

fn priority(labels: &[String]) -> Option<&'static str> {
    labels
        .iter()
        .filter_map(|l| {
            let rest = l.to_ascii_lowercase().strip_prefix("priority:")?.trim().to_string();
            PRIORITIES.iter().position(|p| *p == rest)
        })
        .min()
        .map(|i| PRIORITIES[i])
}

pub(crate) fn profile_label(labels: &[String]) -> Option<String> {
    const PREFIX: &str = "profile:";
    labels.iter().find_map(|l| {
        let l = l.trim();
        let head = l.get(..PREFIX.len())?;
        let rest = l[PREFIX.len()..].trim();
        (head.eq_ignore_ascii_case(PREFIX) && !rest.is_empty()).then(|| rest.to_string())
    })
}

fn rank(p: Option<&str>) -> usize {
    p.and_then(|p| PRIORITIES.iter().position(|q| *q == p)).unwrap_or(PRIORITIES.len())
}

fn due(i: &FlowIssue) -> Option<&str> {
    i.milestone.as_ref().and_then(|m| m.due_on.as_deref())
}

pub fn queue_order(a: &FlowIssue, b: &FlowIssue) -> Ordering {
    let by_due = match (due(a), due(b)) {
        (Some(x), Some(y)) => x.cmp(y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    };
    rank(a.priority)
        .cmp(&rank(b.priority))
        .then(by_due)
        .then_with(|| a.created_at.cmp(&b.created_at))
        .then_with(|| a.repo.to_ascii_lowercase().cmp(&b.repo.to_ascii_lowercase()))
        .then(a.number.cmp(&b.number))
}

fn state_of(v: &Value) -> Option<&'static str> {
    match v["state"].as_str() {
        Some("OPEN") => Some("open"),
        Some("CLOSED") => Some("closed"),
        _ => None,
    }
}

fn target(v: &Value) -> Option<Target> {
    Some(referenced_issue(v["repository"]["nameWithOwner"].as_str()?, v["number"].as_u64()?, v))
}

fn referenced_issue(repo: &str, number: u64, v: &Value) -> Target {
    Target {
        to: issue_ref_at(repo, number, v),
        state: state_of(v),
        source: SOURCE_GITHUB,
        node: node_id(v),
        created_at: v["createdAt"].as_str().map(String::from),
    }
}

fn node_id(v: &Value) -> Option<String> {
    v["id"].as_str().filter(|id| !id.is_empty()).map(String::from)
}

fn targets(v: &Value) -> Vec<Target> {
    v["nodes"].as_array().into_iter().flatten().filter_map(target).collect()
}

fn more(v: &Value, listed: usize) -> bool {
    v["totalCount"].as_u64().is_some_and(|t| t > listed as u64)
}

fn has_blocked_label(labels: &[String]) -> bool {
    labels.iter().any(|l| l.trim().eq_ignore_ascii_case(BLOCKED_LABEL))
}

fn source_rank(source: &str) -> u8 {
    match source {
        SOURCE_GITHUB => 0,
        SOURCE_BODY => 1,
        SOURCE_GIT => 2,
        SOURCE_CODE => 3,
        _ => 4,
    }
}

fn compute_skip_key(
    labels: &[String],
    blockers: &[Target],
    more_blockers: bool,
    unresolved_blockers: &[String],
    pr_stack: &[PrStackBlock],
) -> String {
    let mut names: Vec<String> = labels.iter().map(|l| l.trim().to_ascii_lowercase()).collect();
    names.sort();
    let mut held: Vec<String> = blockers
        .iter()
        .map(|b| {
            format!(
                "{}#{}:{}",
                b.to.repo.to_ascii_lowercase(),
                b.to.number,
                if b.state == Some("closed") { "closed" } else { "open" }
            )
        })
        .collect();
    held.sort();
    held.dedup();
    let mut stacks: Vec<String> =
        pr_stack.iter().map(|s| format!("{}#{}", s.repo.to_ascii_lowercase(), s.number)).collect();
    stacks.sort();
    stacks.dedup();
    if unresolved_blockers.is_empty() && stacks.is_empty() {
        json!([names, held, more_blockers]).to_string()
    } else if stacks.is_empty() {
        let mut unres: Vec<String> = unresolved_blockers.iter().map(|u| u.trim().to_ascii_lowercase()).collect();
        unres.sort();
        unres.dedup();
        json!([names, held, more_blockers, unres]).to_string()
    } else {
        let mut unres: Vec<String> = unresolved_blockers.iter().map(|u| u.trim().to_ascii_lowercase()).collect();
        unres.sort();
        unres.dedup();
        json!([names, held, more_blockers, unres, stacks]).to_string()
    }
}

fn parse_issue_open_pr_node(default_repo: &str, p: &Value) -> Option<CandidateOpenPr> {
    if !p["state"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("OPEN")) {
        return None;
    }
    let number = p["number"].as_u64().filter(|&n| n > 0)?;
    let repo = p["repository"]["nameWithOwner"].as_str().filter(|s| !s.is_empty()).unwrap_or(default_repo).to_string();
    let url = p["url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("https://github.com/{repo}/pull/{number}"), String::from);
    let draft = p["isDraft"].as_bool().unwrap_or(false);
    let author = p["author"]["login"].as_str().filter(|s| !s.is_empty()).map(String::from);
    let title = p["title"].as_str().filter(|s| !s.is_empty()).map(String::from);
    let is_cross_repository = p["isCrossRepository"].as_bool().unwrap_or(false);
    let head_ref_name = p["headRefName"].as_str().unwrap_or_default().to_string();
    Some(CandidateOpenPr { repo, number, url, draft, author, title, is_cross_repository, head_ref_name })
}

fn merge_candidate_open_pr(list: &mut Vec<CandidateOpenPr>, incoming: CandidateOpenPr) {
    if let Some(existing) =
        list.iter_mut().find(|e| e.number == incoming.number && e.repo.eq_ignore_ascii_case(&incoming.repo))
    {
        if existing.author.is_none() {
            existing.author = incoming.author;
        }
        if existing.title.is_none() {
            existing.title = incoming.title;
        }
        if existing.head_ref_name.is_empty() {
            existing.head_ref_name = incoming.head_ref_name;
        }
        existing.draft |= incoming.draft;
        existing.is_cross_repository |= incoming.is_cross_repository;
        return;
    }
    list.push(incoming);
}

#[derive(Debug, Default)]
struct IssuePrRefTails {
    closed_by_cursor: Option<String>,
    cross_ref_cursor: Option<String>,
}

impl IssuePrRefTails {
    fn has_more(&self) -> bool {
        self.closed_by_cursor.is_some() || self.cross_ref_cursor.is_some()
    }
}

fn next_page_cursor(conn: &Value, name: &str) -> Result<Option<String>> {
    if !conn.is_object() {
        bail!("wf.flow: GitHub returned missing or null {name} connection");
    }
    let page = &conn["pageInfo"];
    let Some(has_next) = page["hasNextPage"].as_bool() else {
        bail!("wf.flow: GitHub returned missing or invalid pageInfo.hasNextPage for {name}");
    };
    if !has_next {
        return Ok(None);
    }
    page["endCursor"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|s| Some(s.to_string()))
        .ok_or_else(|| anyhow!("wf.flow: GitHub returned truncated {name} without endCursor"))
}

fn parse_issue_open_prs_with_tails(default_repo: &str, n: &Value) -> Result<(Vec<CandidateOpenPr>, IssuePrRefTails)> {
    let mut out = Vec::new();
    let closed_by = &n["closedByPullRequestsReferences"];
    for p in closed_by["nodes"].as_array().into_iter().flatten() {
        if let Some(cand) = parse_issue_open_pr_node(default_repo, p) {
            merge_candidate_open_pr(&mut out, cand);
        }
    }
    let timeline = &n["timelineItems"];
    for item in timeline["nodes"].as_array().into_iter().flatten() {
        if let Some(cand) = parse_issue_open_pr_node(default_repo, &item["source"]) {
            merge_candidate_open_pr(&mut out, cand);
        }
    }
    let tails = IssuePrRefTails {
        closed_by_cursor: next_page_cursor(closed_by, "closedByPullRequestsReferences")?,
        cross_ref_cursor: next_page_cursor(timeline, "timelineItems")?,
    };
    Ok((out, tails))
}

fn parse_issue_open_prs(default_repo: &str, n: &Value) -> Vec<CandidateOpenPr> {
    parse_issue_open_prs_with_tails(default_repo, n).map(|(prs, _)| prs).unwrap_or_default()
}

fn candidate_from_open_pr(pr: &OpenPr, aliases: &HashMap<String, String>) -> CandidateOpenPr {
    let repo = canonicalize_repo(aliases, &pr.repo);
    let url = if pr.url.is_empty() { format!("https://github.com/{repo}/pull/{}", pr.number) } else { pr.url.clone() };
    CandidateOpenPr {
        repo,
        number: pr.number,
        url,
        draft: pr.draft,
        author: pr.author.clone(),
        title: (!pr.title.is_empty()).then(|| pr.title.clone()),
        is_cross_repository: pr.is_cross_repository,
        head_ref_name: pr.head_ref_name.clone(),
    }
}

pub(crate) fn format_open_pr_item(home_repo: &str, pr: &OpenPrBlock, include_url: bool) -> String {
    let id = if pr.repo.eq_ignore_ascii_case(home_repo) {
        format!("#{}", pr.number)
    } else {
        format!("{}#{}", pr.repo, pr.number)
    };
    let mut meta = vec![if pr.draft { "draft".to_string() } else { "ready".to_string() }];
    if let Some(author) = pr.author.as_deref() {
        meta.push(format!("@{author}"));
    }
    if include_url {
        meta.push(pr.url.clone());
    }
    format!("{id} ({})", meta.join(", "))
}

pub(crate) fn format_open_pr_list(home_repo: &str, prs: &[OpenPrBlock], include_url: bool) -> String {
    let items: Vec<String> = prs.iter().map(|p| format_open_pr_item(home_repo, p, include_url)).collect();
    let noun = if items.len() == 1 { "open PR" } else { "open PRs" };
    format!("{noun} {}", items.join(", "))
}

fn collect_live_blocking_open_prs(
    cand_repo: &str,
    number: u64,
    node: Option<&str>,
    issue_open_prs: Vec<CandidateOpenPr>,
    repo_prs: &RepoPrs,
    owned: &OwnedTicketPrs,
    aliases: &HashMap<String, String>,
) -> Vec<OpenPrBlock> {
    let cand_key = node_key(cand_repo, number);
    let mut live_candidates: Vec<CandidateOpenPr> = Vec::new();
    for pr in issue_open_prs {
        let canon = canonicalize_repo(aliases, &pr.repo);
        merge_candidate_open_pr(&mut live_candidates, CandidateOpenPr { repo: canon, ..pr });
    }
    for pr in &repo_prs.prs {
        let targets = flow_git::resolve_pr_hold_issues(pr, aliases);
        if targets.iter().any(|(r, n)| *n == number && r.eq_ignore_ascii_case(cand_repo)) {
            merge_candidate_open_pr(&mut live_candidates, candidate_from_open_pr(pr, aliases));
        }
    }
    live_candidates
        .sort_by(|a, b| a.repo.to_ascii_lowercase().cmp(&b.repo.to_ascii_lowercase()).then(a.number.cmp(&b.number)));
    live_candidates
        .into_iter()
        .filter(|pr| !owned.owns(&cand_key, node, pr, aliases))
        .map(CandidateOpenPr::into_block)
        .collect()
}

fn format_open_pr_launch_block(home_repo: &str, prs: &[OpenPrBlock]) -> String {
    let verb = if prs.len() == 1 { "already targets it" } else { "already target it" };
    format!("{} {verb}", format_open_pr_list(home_repo, prs, true))
}

fn parse_node(repo: &str, n: &Value) -> Result<Read> {
    let number = n["number"].as_u64().ok_or_else(|| anyhow!("GitHub returned an issue in {repo} with no number"))?;
    let labels: Vec<String> = n["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l["name"].as_str())
        .map(String::from)
        .collect();
    let all_blockers = targets(&n["blockedBy"]);
    let subs = targets(&n["subIssues"]);
    let more_subs = more(&n["subIssues"], n["subIssues"]["nodes"].as_array().map_or(0, Vec::len));
    let blockers: Vec<&Value> = n["blockedBy"]["nodes"].as_array().into_iter().flatten().collect();
    let more_blockers = blockers.len() != all_blockers.len() || more(&n["blockedBy"], all_blockers.len());
    let key = compute_skip_key(&labels, &all_blockers, more_blockers, &[], &[]);
    let (open, closed): (Vec<&Value>, Vec<&Value>) = blockers.into_iter().partition(|b| b["state"] != "CLOSED");
    let milestone = n["milestone"]["title"]
        .as_str()
        .map(|t| Milestone { title: t.to_string(), due_on: n["milestone"]["dueOn"].as_str().map(String::from) });
    let body_text = n["body"].as_str().unwrap_or_default().to_string();
    let body_parsed = flow_body::parse_body(repo, &body_text);
    let body_track = body_parsed.track.clone();
    let body_touches = body_parsed.touches.clone();
    let issue = FlowIssue {
        repo: repo.to_string(),
        number,
        label: label_of(repo, number),
        url: n["url"].as_str().map_or_else(|| format!("https://github.com/{repo}/issues/{number}"), String::from),
        title: n["title"].as_str().unwrap_or_default().to_string(),
        priority: priority(&labels),
        profile: profile_label(&labels),
        milestone,
        created_at: n["createdAt"].as_str().unwrap_or_default().to_string(),
        parent: issue_ref(&n["parent"]),
        unblocked_by: closed.into_iter().filter_map(issue_ref).collect(),
        wait: None,
        key,
        node: node_id(n),
    };
    let issue_open_prs = parse_issue_open_prs(repo, n);
    Ok(Read {
        more_blockers,
        open_blockers: open.into_iter().filter_map(issue_ref).collect(),
        state: state_of(n),
        blockers: all_blockers,
        parent: target(&n["parent"]),
        extra_parents: Vec::new(),
        subs,
        more_subs,
        labels,
        body_text,
        body_track,
        body_touches,
        body_parsed,
        unresolved_blockers: Vec::new(),
        pr_stack: Vec::new(),
        issue_open_prs,
        warnings: Vec::new(),
        issue,
    })
}

fn skip_key(repo: &str, number: u64) -> String {
    format!("{SKIPPED}{}#{number}", repo.to_ascii_lowercase())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EndedTicket {
    repo: String,
    number: u64,
    node: Option<String>,
}

pub(crate) fn short_label_issue(label: &str) -> Option<(&str, u64)> {
    let (name, n) = label.trim().rsplit_once('#')?;
    if name.contains('/') || !crate::board::gh_name(name) {
        return None;
    }
    let number: u64 = n.parse().ok().filter(|n| *n > 0)?;
    Some((name, number))
}

pub(crate) fn matching_github_repo(raw: &str, short: &str) -> Option<String> {
    let parsed = crate::board::parse_github_issue_only(&format!("{}#1", raw.trim()))?;
    let (owner, repo, _) = parsed.github_parts()?;
    (!owner.contains('.') && repo.eq_ignore_ascii_case(short)).then(|| format!("{owner}/{repo}"))
}

fn closed_ticket_placement(l: &crate::store::Link, aliases: &HashMap<String, String>) -> Option<EndedTicket> {
    if let Some(issue) = l.identity.issue.as_deref() {
        let parsed = crate::board::parse_github_issue_only(issue)?;
        let (owner, repo, number) = parsed.github_parts()?;
        let canon = canonicalize_repo(aliases, &format!("{owner}/{repo}"));
        return Some(EndedTicket { repo: canon, number, node: l.identity.issue_node.clone() });
    }
    if let Some(parsed) = crate::board::parse_github_issue_only(&l.label) {
        let (owner, repo, number) = parsed.github_parts()?;
        let canon = canonicalize_repo(aliases, &format!("{owner}/{repo}"));
        return Some(EndedTicket { repo: canon, number, node: None });
    }
    let (short, number) = short_label_issue(&l.label)?;
    let repo = l.closed_repo.as_deref().and_then(|r| matching_github_repo(r, short))?;
    let canon = canonicalize_repo(aliases, &repo);
    Some(EndedTicket { repo: canon, number, node: None })
}

fn ticket_issue(covered: &CoveredRepos, label: &str) -> Option<(String, u64)> {
    let (name, n) = label.rsplit_once('#')?;
    let number: u64 = n.parse().ok()?;
    Some((covered.resolve_short(name)?, number))
}

fn ticket_repo(covered: &CoveredRepos, t: &Ticket) -> Option<(String, u64)> {
    if let Some(issue) = t.issue.as_deref() {
        let parsed = crate::board::parse_github_issue_only(issue)?;
        let (owner, repo, number) = parsed.github_parts()?;
        return Some((format!("{owner}/{repo}"), number));
    }
    let (name, n) = t.label.rsplit_once('#')?;
    let known = t.repo.as_deref().filter(|r| r.rsplit_once('/').is_some_and(|(_, s)| s.eq_ignore_ascii_case(name)));
    match known {
        Some(repo) => Some((repo.to_string(), n.parse().ok()?)),
        None => ticket_issue(covered, &t.label),
    }
}

pub(crate) fn canonicalize_repo(aliases: &std::collections::HashMap<String, String>, repo: &str) -> String {
    let mut cur = repo.to_string();
    for _ in 0..4 {
        let Some(next) = aliases.get(&cur.to_ascii_lowercase()) else { break };
        if next.eq_ignore_ascii_case(&cur) {
            break;
        }
        cur = next.clone();
    }
    cur
}

fn ticket_repo_canonical(
    covered: &CoveredRepos,
    aliases: &std::collections::HashMap<String, String>,
    t: &Ticket,
) -> Option<(String, u64)> {
    let (repo, number) = ticket_repo(covered, t)?;
    Some((canonicalize_repo(aliases, &repo), number))
}

pub(crate) fn node_key(repo: &str, number: u64) -> String {
    format!("{}#{number}", repo.to_ascii_lowercase())
}

pub(crate) fn canonical_dismissed_edge_key(
    kind: &str,
    from_repo: &str,
    from_num: u64,
    to_repo: &str,
    to_num: u64,
) -> (String, String) {
    let f = node_key(from_repo, from_num);
    let t = node_key(to_repo, to_num);
    if kind == FILE_CONFLICT {
        let ord = from_repo.to_ascii_lowercase().cmp(&to_repo.to_ascii_lowercase()).then(from_num.cmp(&to_num));
        if ord == Ordering::Greater {
            return (t, f);
        }
    }
    (f, t)
}

fn split_key(key: &str) -> Option<(&str, u64)> {
    let (repo, num) = key.rsplit_once('#')?;
    Some((repo, num.parse().ok()?))
}

fn prefix_label(labels: &[String], prefix: &str) -> Option<String> {
    labels
        .iter()
        .filter_map(|l| {
            let (head, rest) = l.split_at_checked(prefix.len())?;
            let rest = rest.trim();
            (head.eq_ignore_ascii_case(prefix) && !rest.is_empty()).then(|| rest.to_string())
        })
        .min_by_key(|t| t.to_ascii_lowercase())
}

fn suffix_track_label(labels: &[String]) -> Option<String> {
    labels
        .iter()
        .filter_map(|l| {
            let trimmed = l.trim();
            let split = trimmed.len().checked_sub(TRACK_SUFFIX.len())?;
            let (stem, tail) = trimmed.split_at_checked(split)?;
            let stem = stem.trim();
            (tail.eq_ignore_ascii_case(TRACK_SUFFIX) && !stem.is_empty()).then(|| stem.to_string())
        })
        .min_by_key(|t| t.to_ascii_lowercase())
}

fn explicit_track(labels: &[String], body_track: Option<&str>) -> Option<(String, &'static str)> {
    if let Some(t) = prefix_label(labels, TRACK) {
        return Some((t, "label"));
    }
    if let Some(t) = suffix_track_label(labels) {
        return Some((t, "label"));
    }
    if let Some(t) = prefix_label(labels, AREA) {
        return Some((t, "label"));
    }
    if let Some(t) = body_track.map(str::trim).filter(|s| !s.is_empty()) {
        return Some((t.to_string(), "label"));
    }
    None
}

fn resolve_epic(
    start: &str,
    parent_of: &BTreeMap<String, String>,
    explicit: &BTreeMap<String, String>,
    nodes: &BTreeMap<String, GraphNode>,
) -> (Option<String>, String) {
    let mut seen: Vec<String> = vec![start.to_string()];
    let mut cur = start;
    let mut inherited_track: Option<String> = None;
    while let Some(p) = parent_of.get(cur) {
        if let Some(t) = explicit.get(p)
            && inherited_track.is_none()
        {
            inherited_track = Some(t.clone());
        }
        if let Some(pos) = seen.iter().position(|x| x == p) {
            let root = seen[pos..]
                .iter()
                .min_by_key(|k| {
                    let n = &nodes[*k];
                    (n.repo.to_ascii_lowercase(), n.number)
                })
                .expect("non-empty cycle")
                .clone();
            return (inherited_track, root);
        }
        seen.push(p.clone());
        cur = p;
    }
    (inherited_track, cur.to_string())
}

fn warn_kind_rank(kind: &str) -> u8 {
    match kind {
        WARN_CYCLE => 0,
        WARN_UNRESOLVED => 1,
        WARN_BLOCKED_LABEL => 2,
        _ => 3,
    }
}

#[derive(Clone, Default)]
struct EdgeData {
    source: &'static str,
    branch: Option<String>,
    base_branch: Option<String>,
    pr: Option<u64>,
    base_pr: Option<u64>,
    part: Option<String>,
    files: Vec<String>,
    modules: Vec<String>,
    symbols: Vec<String>,
}

#[derive(Default)]
struct GraphBuild {
    nodes: BTreeMap<String, GraphNode>,
    edges: BTreeMap<(String, &'static str, String), EdgeData>,
    primary_parents: BTreeMap<String, String>,
    body_tracks: BTreeMap<String, String>,
    more_blockers: HashSet<String>,
    more_subs: HashSet<String>,
    warnings: Vec<GraphWarning>,
}

impl GraphBuild {
    fn add_edge(&mut self, from: String, kind: &'static str, to: String, source: &'static str) {
        self.add_edge_data(from, kind, to, EdgeData { source, ..EdgeData::default() });
    }

    fn add_edge_data(&mut self, from: String, kind: &'static str, to: String, data: EdgeData) {
        self.edges
            .entry((from, kind, to))
            .and_modify(|cur| {
                if source_rank(data.source) < source_rank(cur.source) {
                    cur.source = data.source;
                }
                if cur.branch.is_none() {
                    cur.branch.clone_from(&data.branch);
                }
                if cur.base_branch.is_none() {
                    cur.base_branch.clone_from(&data.base_branch);
                }
                if cur.pr.is_none() {
                    cur.pr = data.pr;
                }
                if cur.base_pr.is_none() {
                    cur.base_pr = data.base_pr;
                }
                if cur.part.is_none() {
                    cur.part.clone_from(&data.part);
                }
                for f in &data.files {
                    if !cur.files.iter().any(|x| x == f) {
                        cur.files.push(f.clone());
                    }
                }
                cur.files.sort();
                for m in &data.modules {
                    if !cur.modules.iter().any(|x| x == m) {
                        cur.modules.push(m.clone());
                    }
                }
                cur.modules.sort();
                for s in &data.symbols {
                    if !cur.symbols.iter().any(|x| x == s) {
                        cur.symbols.push(s.clone());
                    }
                }
                cur.symbols.sort();
            })
            .or_insert(data);
    }

    fn node(&mut self, r: &IssueRef, state: Option<&'static str>) -> String {
        let key = node_key(&r.repo, r.number);
        let n = self.nodes.entry(key.clone()).or_insert_with(|| GraphNode {
            id: format!("{}#{}", r.repo, r.number),
            repo: r.repo.clone(),
            number: r.number,
            label: r.label.clone(),
            url: r.url.clone(),
            title: None,
            state: None,
            tracked: false,
            labels: Vec::new(),
            priority: None,
            profile: None,
            milestone: None,
            track: String::new(),
            track_by: "",
            parent: None,
            sub_issues: Vec::new(),
            more_sub_issues: false,
            blocked_by: Vec::new(),
            more_blockers: false,
            unlocks: Vec::new(),
            flow_list: None,
            ready: false,
            external: false,
            ticket: None,
            warnings: Vec::new(),
            opt_in: None,
            reach: Default::default(),
            node: None,
            created_at: None,
        });
        n.title = n.title.take().or_else(|| r.title.clone());
        n.state = n.state.or(state);
        key
    }

    fn target(&mut self, t: &Target) -> String {
        let key = self.node(&t.to, t.state);
        let n = self.nodes.get_mut(&key).expect("node just added");
        if !n.tracked && n.node.is_none() {
            n.node.clone_from(&t.node);
            n.created_at.clone_from(&t.created_at);
        }
        key
    }

    fn ref_node(&mut self, repo: &str, number: u64, known: &BTreeMap<String, Target>) -> String {
        let key = node_key(repo, number);
        if self.nodes.contains_key(&key) {
            return key;
        }
        if let Some(t) = known.get(&key) {
            self.target(t)
        } else {
            let iref = IssueRef {
                repo: repo.to_string(),
                number,
                label: label_of(repo, number),
                url: format!("https://github.com/{repo}/issues/{number}"),
                title: None,
            };
            self.node(&iref, None)
        }
    }

    fn add_pr_stack(&mut self, e: &PrStackEdge, known: &BTreeMap<String, Target>) {
        let from = self.ref_node(&e.from.0, e.from.1, known);
        let to = self.ref_node(&e.to.0, e.to.1, known);
        self.add_edge_data(
            from,
            PR_STACK,
            to,
            EdgeData {
                source: SOURCE_GIT,
                branch: e.branch.clone(),
                base_branch: e.base_branch.clone(),
                pr: e.pr,
                base_pr: e.base_pr,
                part: e.part.clone(),
                ..EdgeData::default()
            },
        );
    }

    fn add_file_conflict(&mut self, e: &FileConflictEdge, known: &BTreeMap<String, Target>) {
        let from = self.ref_node(&e.from.0, e.from.1, known);
        let to = self.ref_node(&e.to.0, e.to.1, known);
        self.add_edge_data(
            from,
            FILE_CONFLICT,
            to,
            EdgeData { source: SOURCE_CODE, files: e.files.clone(), ..EdgeData::default() },
        );
    }

    fn add_code_dep(&mut self, e: &CodeDepEdge, known: &BTreeMap<String, Target>) {
        let from = self.ref_node(&e.from.0, e.from.1, known);
        let to = self.ref_node(&e.to.0, e.to.1, known);
        self.add_edge_data(
            from,
            CODE_DEP,
            to,
            EdgeData {
                source: SOURCE_CODE,
                modules: e.modules.clone(),
                symbols: e.symbols.clone(),
                ..EdgeData::default()
            },
        );
    }

    fn read(&mut self, r: Read, list: Option<&'static str>, tracked: &HashSet<String>) {
        let i = &r.issue;
        let me = IssueRef {
            repo: i.repo.clone(),
            number: i.number,
            label: i.label.clone(),
            url: i.url.clone(),
            title: None,
        };
        let key = self.node(&me, r.state);
        for b in &r.blockers {
            let to = self.target(b);
            self.add_edge(key.clone(), BLOCKED_BY, to, b.source);
        }
        if let Some(p) = &i.parent {
            self.primary_parents.insert(key.clone(), node_key(&p.repo, p.number));
        }
        if let Some(p) = &r.parent {
            let to = self.target(p);
            self.add_edge(key.clone(), PARENT, to, p.source);
        }
        for p in &r.extra_parents {
            let to = self.target(p);
            self.add_edge(key.clone(), PARENT, to, p.source);
        }
        for s in &r.subs {
            let from = self.target(s);
            self.add_edge(from, PARENT, key.clone(), s.source);
        }
        if r.more_blockers {
            self.more_blockers.insert(key.clone());
        }
        if r.more_subs {
            self.more_subs.insert(key.clone());
        }
        if let Some(track) = r.body_track {
            self.body_tracks.insert(key.clone(), track);
        }
        let outside = |b: &IssueRef| !tracked.contains(&b.repo.to_ascii_lowercase());
        let has_external = r.labels.iter().any(|l| l.eq_ignore_ascii_case(EXTERNAL));
        let all_hard_outside = (!r.open_blockers.is_empty() || !r.pr_stack.is_empty())
            && r.open_blockers.iter().all(outside)
            && r.pr_stack.iter().all(|s| !tracked.contains(&s.repo.to_ascii_lowercase()));
        let external = has_external || (!r.more_blockers && r.unresolved_blockers.is_empty() && all_hard_outside);
        let mut node_warnings = r.warnings;
        if r.state != Some("closed")
            && has_blocked_label(&r.labels)
            && !has_external
            && r.open_blockers.is_empty()
            && r.pr_stack.is_empty()
            && !r.more_blockers
        {
            node_warnings.push(NodeWarning {
                kind: WARN_BLOCKED_LABEL,
                message: "Labelled \"blocked\" with no open blocker linked".to_string(),
                role: None,
                raw: None,
            });
        }
        let n = self.nodes.get_mut(&key).expect("node just added");
        let node_id = n.id.clone();
        let node_label = n.label.clone();
        for w in &node_warnings {
            if !n.warnings.contains(w) {
                n.warnings.push(w.clone());
                let graph_w = GraphWarning {
                    kind: w.kind,
                    message: format!("{node_label}: {}", w.message),
                    nodes: vec![node_id.clone()],
                    raw: w.raw.clone(),
                };
                if !self.warnings.contains(&graph_w) {
                    self.warnings.push(graph_w);
                }
            }
        }
        n.title = Some(i.title.clone());
        n.node.clone_from(&i.node);
        n.created_at = (!i.created_at.is_empty()).then(|| i.created_at.clone());
        n.state = r.state.or(n.state);
        n.tracked = true;
        n.priority = i.priority;
        n.profile = i.profile.clone();
        n.milestone = i.milestone.clone();
        n.flow_list = list.or(n.flow_list);
        n.ready = n.flow_list == Some("queue");
        n.external = external;
        n.labels = r.labels;
    }

    fn ticket(&mut self, repo: &str, number: u64, t: &Ticket) {
        let r = IssueRef {
            label: label_of(repo, number),
            url: format!("https://github.com/{repo}/issues/{number}"),
            repo: repo.to_string(),
            number,
            title: None,
        };
        let key = self.node(&r, None);
        let n = self.nodes.get_mut(&key).expect("node just added");
        n.tracked = true;
        n.ticket = Some(GraphTicket { thread: t.thread.clone(), link: t.link.clone(), status: t.status.clone() });
    }

    fn finish(mut self) -> Graph {
        let id = |nodes: &BTreeMap<String, GraphNode>, k: &str| nodes[k].id.clone();
        let mut up: BTreeMap<String, String> = self.nodes.keys().map(|k| (k.clone(), k.clone())).collect();
        fn root(up: &mut BTreeMap<String, String>, k: &str) -> String {
            let mut k = k.to_string();
            while up[&k] != k {
                let next = up[&up[&k]].clone();
                up.insert(k.clone(), next.clone());
                k = next;
            }
            k
        }
        let order = |nodes: &BTreeMap<String, GraphNode>, k: &str| {
            let n = &nodes[k];
            (n.repo.to_ascii_lowercase(), n.number)
        };
        for (from, kind, to) in self.edges.keys() {
            if *kind == FILE_CONFLICT || *kind == CODE_DEP {
                continue;
            }
            let (a, b) = (root(&mut up, from), root(&mut up, to));
            if a != b {
                let (lo, hi) = if order(&self.nodes, &a) <= order(&self.nodes, &b) { (a, b) } else { (b, a) };
                up.insert(hi, lo);
            }
        }
        let mut sorted: Vec<(String, &'static str, String, EdgeData)> =
            self.edges.into_iter().map(|((f, k, t), d)| (f, k, t, d)).collect();
        sorted.sort_by(|a, b| {
            order(&self.nodes, &a.0)
                .cmp(&order(&self.nodes, &b.0))
                .then(a.1.cmp(b.1))
                .then_with(|| order(&self.nodes, &a.2).cmp(&order(&self.nodes, &b.2)))
        });
        let mut edges = Vec::new();
        let mut parent_of: BTreeMap<String, ((u8, u8, u8), String)> = BTreeMap::new();
        let mut blocked_pairs: Vec<(String, String)> = Vec::new();
        let mut parent_pairs: Vec<(String, String)> = Vec::new();
        let mut all_pairs: Vec<(String, String)> = Vec::new();
        for (from, kind, to, data) in &sorted {
            let (f, t) = (id(&self.nodes, from), id(&self.nodes, to));
            let open = [from, to].iter().all(|k| self.nodes[k.as_str()].state != Some("closed"));
            match *kind {
                BLOCKED_BY => {
                    if open {
                        all_pairs.push((from.clone(), to.clone()));
                    }
                    blocked_pairs.push((from.clone(), to.clone()));
                    self.nodes.get_mut(from).expect("edge end").blocked_by.push(t.clone());
                    self.nodes.get_mut(to).expect("edge end").unlocks.push(f.clone());
                }
                PR_STACK => {
                    all_pairs.push((from.clone(), to.clone()));
                    blocked_pairs.push((from.clone(), to.clone()));
                }
                FILE_CONFLICT | CODE_DEP => {}
                _ => {
                    if open {
                        all_pairs.push((to.clone(), from.clone()));
                    }
                    parent_pairs.push((from.clone(), to.clone()));
                    let rank = (
                        u8::from(self.primary_parents.get(from).map(String::as_str) != Some(to.as_str())),
                        source_rank(data.source),
                        u8::from(self.nodes[to].state == Some("closed")),
                    );
                    if from != to {
                        parent_of
                            .entry(from.clone())
                            .and_modify(|cur| {
                                if rank < cur.0 {
                                    *cur = (rank, to.clone());
                                }
                            })
                            .or_insert_with(|| (rank, to.clone()));
                    }
                    self.nodes.get_mut(to).expect("edge end").sub_issues.push(f.clone());
                }
            }
            edges.push(GraphEdge {
                from: f,
                to: t,
                kind,
                source: data.source,
                branch: data.branch.clone(),
                base_branch: data.base_branch.clone(),
                pr: data.pr,
                base_pr: data.base_pr,
                part: data.part.clone(),
                files: data.files.clone(),
                modules: data.modules.clone(),
                symbols: data.symbols.clone(),
            });
        }
        let parent_of: BTreeMap<String, String> = parent_of.into_iter().map(|(k, (_, v))| (k, v)).collect();
        for (child, parent) in &parent_of {
            let pid = id(&self.nodes, parent);
            self.nodes.get_mut(child).expect("edge end").parent = Some(pid);
        }
        // Preserve self-parent edge in `node.parent` if it was the only parent edge.
        for (from, kind, to, _) in &sorted {
            if *kind == PARENT && from == to {
                let pid = id(&self.nodes, to);
                let child = self.nodes.get_mut(from).expect("edge end");
                if child.parent.is_none() {
                    child.parent = Some(pid);
                }
            }
        }
        let mut keys: Vec<String> = self.nodes.keys().cloned().collect();
        keys.sort_by_key(|k| order(&self.nodes, k));

        let mut short_repos: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut repo_names: BTreeMap<String, String> = BTreeMap::new();
        for k in &keys {
            let repo = &self.nodes[k].repo;
            repo_names.entry(repo.to_ascii_lowercase()).or_insert_with(|| repo.clone());
            let short = repo.rsplit_once('/').map_or(repo.as_str(), |(_, s)| s).to_ascii_lowercase();
            short_repos
                .entry(short)
                .and_modify(|slot| {
                    if slot.as_deref().is_some_and(|prev| !prev.eq_ignore_ascii_case(repo)) {
                        *slot = None;
                    }
                })
                .or_insert_with(|| Some(repo.clone()));
        }
        let node_lane = |nodes: &BTreeMap<String, GraphNode>, k: &str| -> String {
            let n = &nodes[k];
            let short = n.repo.rsplit_once('/').map_or(n.repo.as_str(), |(_, s)| s).to_ascii_lowercase();
            if short_repos.get(&short).is_some_and(Option::is_none) { n.id.clone() } else { n.label.clone() }
        };

        // Detect cycles (blockedBy, parent, and mixed graph cycles) deterministically.
        let mut covered_cycle_sets: Vec<HashSet<String>> = Vec::new();
        for (prefix, pairs, check_subset) in [
            ("Dependency cycle", &blocked_pairs, false),
            ("Parent cycle", &parent_pairs, false),
            ("Graph cycle", &all_pairs, true),
        ] {
            for comp in flow_body::find_cycles(&keys, pairs) {
                let comp_set: HashSet<String> = comp.all_nodes.iter().cloned().collect();
                if check_subset && covered_cycle_sets.iter().any(|prev| comp_set.is_subset(prev)) {
                    continue;
                }
                let path_labels: Vec<String> = comp.cycle.iter().map(|k| node_lane(&self.nodes, k)).collect();
                let extra_labels: Vec<String> = comp
                    .all_nodes
                    .iter()
                    .filter(|k| !comp.cycle.contains(k))
                    .map(|k| node_lane(&self.nodes, k))
                    .collect();
                let mut message = if path_labels.len() == 1 {
                    format!("{prefix}: {} depends on itself", path_labels[0])
                } else {
                    format!("{prefix}: {} -> {}", path_labels.join(" -> "), path_labels[0])
                };
                if !extra_labels.is_empty() {
                    message.push_str(&format!(" (and {})", extra_labels.join(", ")));
                }
                let node_ids: Vec<String> = comp.all_nodes.iter().map(|k| id(&self.nodes, k)).collect();
                let nw = NodeWarning { kind: WARN_CYCLE, message: message.clone(), role: None, raw: None };
                for k in &comp.all_nodes {
                    let n = self.nodes.get_mut(k).expect("cycle node");
                    if !n.warnings.contains(&nw) {
                        n.warnings.push(nw.clone());
                    }
                }
                let gw = GraphWarning { kind: WARN_CYCLE, message, nodes: node_ids, raw: None };
                if !self.warnings.contains(&gw) {
                    self.warnings.push(gw);
                }
                covered_cycle_sets.push(comp_set);
            }
        }

        // Tier 1: track:<name>, *-track, area:*, or ## Flow Track: hook.
        let mut explicit: BTreeMap<String, String> = BTreeMap::new();
        for k in &keys {
            let body_t = self.body_tracks.get(k).map(String::as_str);
            let n = self.nodes.get_mut(k).expect("listed key");
            n.more_blockers = self.more_blockers.contains(k);
            n.more_sub_issues = self.more_subs.contains(k);
            if let Some((t, by)) = explicit_track(&n.labels, body_t) {
                explicit.insert(k.clone(), t.clone());
                (n.track, n.track_by) = (t, by);
            }
        }

        // Tier 2: parent epic (inheriting nearest ancestor's explicit track, else root epic label).
        let mut claimed_epics: HashSet<String> = HashSet::new();
        for k in &keys {
            if !self.nodes[k].track_by.is_empty() || !parent_of.contains_key(k) {
                continue;
            }
            let (inherited, epic_root) = resolve_epic(k, &parent_of, &explicit, &self.nodes);
            let lane = match inherited {
                Some(t) => t,
                None => {
                    claimed_epics.insert(epic_root.clone());
                    node_lane(&self.nodes, &epic_root)
                }
            };
            let n = self.nodes.get_mut(k).expect("listed key");
            (n.track, n.track_by) = (lane, "epic");
        }
        for k in &keys {
            if self.nodes[k].track_by.is_empty() && claimed_epics.contains(k) {
                let lane = node_lane(&self.nodes, k);
                let n = self.nodes.get_mut(k).expect("listed key");
                (n.track, n.track_by) = (lane, "epic");
            }
        }

        // Tier 3: milestone.
        for k in &keys {
            let n = self.nodes.get_mut(k).expect("listed key");
            if n.track_by.is_empty()
                && let Some(m) = &n.milestone
            {
                let title = m.title.trim();
                if !title.is_empty() {
                    (n.track, n.track_by) = (title.to_string(), "milestone");
                }
            }
        }

        // Tier 4: connected component only when component size >= 2.
        let mut comp_size: BTreeMap<String, usize> = BTreeMap::new();
        for k in &keys {
            let comp = root(&mut up, k);
            *comp_size.entry(comp).or_insert(0) += 1;
        }
        let tier_rank = |by: &str| match by {
            "label" => 0u8,
            "epic" => 1,
            "milestone" => 2,
            _ => 3,
        };
        let mut comp_lanes: BTreeMap<String, (u8, String)> = BTreeMap::new();
        for k in &keys {
            let comp = root(&mut up, k);
            if comp_size[&comp] < 2 {
                continue;
            }
            let n = &self.nodes[k];
            if !n.track_by.is_empty() {
                let r = tier_rank(n.track_by);
                comp_lanes
                    .entry(comp)
                    .and_modify(|cur| {
                        if r < cur.0 {
                            *cur = (r, n.track.clone());
                        }
                    })
                    .or_insert_with(|| (r, n.track.clone()));
            }
        }
        for k in &keys {
            let comp = root(&mut up, k);
            if comp_size[&comp] < 2 || !self.nodes[k].track_by.is_empty() {
                continue;
            }
            let lane = comp_lanes.get(&comp).map(|(_, t)| t.clone()).unwrap_or_else(|| node_lane(&self.nodes, &comp));
            let n = self.nodes.get_mut(k).expect("listed key");
            (n.track, n.track_by) = (lane, "component");
        }

        // Tier 5: shared per-repo Independent lane for singleton unlinked issues.
        for k in &keys {
            let n = self.nodes.get_mut(k).expect("listed key");
            if n.track_by.is_empty() {
                let repo = repo_names.get(&n.repo.to_ascii_lowercase()).map(String::as_str).unwrap_or(&n.repo);
                let lane = if repo.is_empty() { "Independent".to_string() } else { format!("{repo}: Independent") };
                (n.track, n.track_by) = (lane, "independent");
            }
        }

        let mut nodes: Vec<GraphNode> = self.nodes.into_values().collect();
        for n in &mut nodes {
            n.warnings.sort_by(|a, b| {
                warn_kind_rank(a.kind).cmp(&warn_kind_rank(b.kind)).then_with(|| a.message.cmp(&b.message))
            });
        }
        nodes.sort_by(|a, b| {
            a.repo.to_ascii_lowercase().cmp(&b.repo.to_ascii_lowercase()).then(a.number.cmp(&b.number))
        });
        let mut warnings = self.warnings;
        warnings.sort_by(|a, b| {
            warn_kind_rank(a.kind)
                .cmp(&warn_kind_rank(b.kind))
                .then_with(|| a.nodes.cmp(&b.nodes))
                .then_with(|| a.message.cmp(&b.message))
        });
        Graph { nodes, edges, warnings, dismissed_edges: Vec::new() }
    }
}

struct GraphInputs<'a> {
    covered: &'a CoveredRepos,
    aliases: &'a std::collections::HashMap<String, String>,
    tickets: &'a [Ticket],
    lists: &'a BTreeMap<String, &'static str>,
    sc: &'a SourceControlEdges,
    opt_in: Option<&'a OptIn>,
}

fn graph(inputs: GraphInputs<'_>, reads: Vec<Read>) -> Graph {
    let GraphInputs { covered, aliases, tickets, lists, sc, opt_in } = inputs;
    let tracked = covered.tracked_set();
    let mut g = GraphBuild::default();
    let mut opt_in_reads: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    for r in reads {
        let key = node_key(&r.issue.repo, r.issue.number);
        if let Some(opt) = opt_in {
            opt_in_reads.insert(key.clone(), (has_opt_in_label(opt, &r), matches_opt_in(Some(opt), &r, false)));
        }
        let list = lists.get(&key).copied();
        g.read(r, list, &tracked);
    }
    for t in tickets {
        if let Some((repo, number)) = ticket_repo_canonical(covered, aliases, t) {
            let at = g.nodes.get(&node_key(&repo, number)).and_then(|n| n.node.as_deref());
            if !elsewhere(t, at) {
                g.ticket(&repo, number, t);
            }
        }
    }
    for e in &sc.pr_stacks {
        g.add_pr_stack(e, &sc.known_refs);
    }
    for e in &sc.file_conflicts {
        g.add_file_conflict(e, &sc.known_refs);
    }
    for e in &sc.code_deps {
        g.add_code_dep(e, &sc.known_refs);
    }
    let mut out = g.finish();
    if let Some(opt) = opt_in {
        for n in &mut out.nodes {
            let read = opt_in_reads.get(&node_key(&n.repo, n.number)).copied();
            let (on, in_flow) = read.unwrap_or((false, false));
            let locked = if !covered.contains(&n.repo) {
                Some(OPT_IN_UNCOVERED)
            } else if n.state == Some("closed") {
                Some(OPT_IN_CLOSED)
            } else if read.is_none() {
                Some(OPT_IN_UNREAD)
            } else if n.ticket.is_some() {
                Some(OPT_IN_RUNNING)
            } else if n.external {
                Some(OPT_IN_EXTERNAL)
            } else if opt.label.is_none() {
                Some(OPT_IN_NO_LABEL)
            } else {
                None
            };
            n.opt_in = Some(NodeOptIn { on, in_flow, locked });
        }
    }
    out
}

pub fn why(i: &FlowIssue) -> String {
    let mut s = format!("priority: {}", i.priority.unwrap_or("none"));
    if let Some(p) = &i.profile {
        s.push_str(&format!(", profile: {p}"));
    }
    if !i.unblocked_by.is_empty() {
        let by: Vec<String> = i
            .unblocked_by
            .iter()
            .map(|r| if r.repo.eq_ignore_ascii_case(&i.repo) { format!("#{}", r.number) } else { r.label.clone() })
            .collect();
        s.push_str(&format!(", unblocked by {}", by.join(", ")));
    }
    s
}

fn refs_query(asks: &[(String, u64)]) -> (String, Value) {
    let mut params = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (i, (repo, number)) in asks.iter().enumerate() {
        let (owner, name) = repo.split_once('/').unwrap_or_default();
        params.push(format!("$o{i}: String!, $r{i}: String!, $n{i}: Int!"));
        fields.push(format!(
            "t{i}: repository(owner: $o{i}, name: $r{i}) {{ nameWithOwner issue(number: $n{i}) {{ id number title url createdAt state }} }}"
        ));
        vars.insert(format!("o{i}"), json!(owner));
        vars.insert(format!("r{i}"), json!(name));
        vars.insert(format!("n{i}"), json!(number));
    }
    (format!("{FLOW_TICKETS}{}) {{ {} }}", params.join(", "), fields.join(" ")), Value::Object(vars))
}

fn branch_merged_query(asks: &[(String, String)]) -> (String, Value) {
    let mut params = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (i, (repo, branch)) in asks.iter().enumerate() {
        let (owner, name) = repo.split_once('/').unwrap_or_default();
        params.push(format!("$o{i}: String!, $r{i}: String!, $b{i}: String!"));
        fields.push(format!(
            "b{i}: repository(owner: $o{i}, name: $r{i}) {{ pullRequests(headRefName: $b{i}, states: MERGED, first: 10, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{ nodes {{ number isCrossRepository headRefOid }} }} }}"
        ));
        vars.insert(format!("o{i}"), json!(owner));
        vars.insert(format!("r{i}"), json!(name));
        vars.insert(format!("b{i}"), json!(branch));
    }
    (format!("{FLOW_BRANCH_MERGED}{}) {{ {} }}", params.join(", "), fields.join(" ")), Value::Object(vars))
}

fn missing_ticket(resp: &Value, err: &Value, asks: &[(String, u64)]) -> Option<String> {
    let [alias, field] = err["path"].as_array()?.as_slice() else { return None };
    let alias = alias.as_str()?;
    let (repo, number) = asks.get(alias.strip_prefix('t')?.parse::<usize>().ok()?)?;
    let entry = &resp["data"][alias];
    (err["type"] == "NOT_FOUND"
        && field == "issue"
        && entry["nameWithOwner"].as_str()?.eq_ignore_ascii_case(repo)
        && entry.get("issue")?.is_null())
    .then(|| node_key(repo, *number))
}

#[derive(Clone, Copy)]
enum TicketFields {
    State,
    OptIn,
    Full,
}

fn tickets_query(asks: &[(String, u64)], want: TicketFields) -> (String, Value) {
    let mut params = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (i, (repo, number)) in asks.iter().enumerate() {
        let (owner, name) = repo.split_once('/').unwrap_or_default();
        params.push(format!("$o{i}: String!, $r{i}: String!, $n{i}: Int!"));
        let (issue, kind) = match want {
            TicketFields::State => (issue_state_fields!(), ""),
            TicketFields::OptIn => (concat!(issue_state_fields!(), " ", opt_in_fields!()), TICKET_KIND),
            TicketFields::Full => (issue_fields!(), TICKET_KIND),
        };
        let kind = kind.replace("{i}", &i.to_string());
        fields.push(format!(
            "t{i}: repository(owner: $o{i}, name: $r{i}) {{ nameWithOwner issue(number: $n{i}) {{ {issue} }}{kind} }}"
        ));
        vars.insert(format!("o{i}"), json!(owner));
        vars.insert(format!("r{i}"), json!(name));
        vars.insert(format!("n{i}"), json!(number));
    }
    (format!("{FLOW_TICKETS}{}) {{ {} }}", params.join(", "), fields.join(" ")), Value::Object(vars))
}

fn same(p: &FlowPick, i: &FlowIssue) -> bool {
    p.repo.eq_ignore_ascii_case(&i.repo) && p.number == i.number
}

fn picked(i: &FlowIssue) -> Value {
    let mut v = json!({"label": i.label, "url": i.url, "title": i.title, "priority": i.priority, "why": why(i)});
    if let Some(p) = &i.profile {
        v["profile"] = json!(p);
    }
    v
}

enum RepoReadError {
    Fatal(anyhow::Error),
    Graphql(anyhow::Error),
}

enum IssueFilter<'a> {
    Open(Option<&'a str>),
    Closed,
}

impl IssueFilter<'_> {
    fn connection(&self) -> &'static str {
        match self {
            Self::Open(_) => "issues",
            Self::Closed => "closed issues",
        }
    }

    fn add_label(&self, vars: &mut Value) {
        if let Self::Open(Some(label)) = self {
            vars["label"] = json!(label);
        }
    }

    fn tail(&self) -> &'static str {
        match self {
            Self::Open(Some(_)) => FLOW_ISSUES_TAIL,
            Self::Open(None) => FLOW_OPEN_ISSUES_TAIL,
            Self::Closed => FLOW_CLOSED_ISSUES_TAIL,
        }
    }
}

fn repo_vars(repo: &str) -> std::result::Result<Value, RepoReadError> {
    let (owner, name) =
        repo.split_once('/').ok_or_else(|| RepoReadError::Graphql(anyhow!("flow: {repo:?} is not owner/name")))?;
    Ok(json!({"owner": owner, "name": name, "after": null}))
}

fn flow_repo_id<'a>(repo: &str, first: &'a Value) -> std::result::Result<&'a str, RepoReadError> {
    first["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| RepoReadError::Graphql(anyhow!("wf.flow: no repository node ID for {repo}")))
}

fn check_repo_name(expected: &str, node: &Value) -> std::result::Result<(), RepoReadError> {
    if node["nameWithOwner"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(expected)) {
        return Ok(());
    }
    Err(RepoReadError::Fatal(anyhow!("wf.flow: repository {expected} moved during pagination")))
}

enum FlowMetaOp {
    SetSkip(String, String),
    SetHeld(String),
    DelSkip(String),
}

#[derive(Clone, Copy)]
enum Build<'a> {
    Read,
    Write,
    Forced { keys: &'a HashSet<String>, epic: bool },
}

struct FlowPlan {
    view: FlowView,
    meta_ops: Vec<FlowMetaOp>,
}

fn has_opt_in_label(opt: &OptIn, r: &Read) -> bool {
    opt.label.as_deref().is_some_and(|label| r.labels.iter().any(|l| l.eq_ignore_ascii_case(label.trim())))
}

fn matches_opt_in(opt_in: Option<&OptIn>, r: &Read, label_forced: bool) -> bool {
    let Some(opt) = opt_in else {
        return true;
    };
    if opt.label.is_some() && !label_forced && !has_opt_in_label(opt, r) {
        return false;
    }
    if let Some(milestone) = opt.milestone.as_deref() {
        let want = milestone.trim();
        if !r.issue.milestone.as_ref().is_some_and(|m| m.title.eq_ignore_ascii_case(want)) {
            return false;
        }
    }
    true
}

struct PlanInputs<'a> {
    reads: Reads,
    tickets: Vec<Ticket>,
    closed: &'a HashSet<String>,
    done: &'a BTreeMap<String, Vec<String>>,
    ended: &'a [EndedTicket],
    sc: &'a SourceControlEdges,
    owned_prs: &'a OwnedTicketPrs,
    write: bool,
    cap: usize,
    cap_free: usize,
    forced: &'a HashSet<String>,
    unheld: &'a HashSet<String>,
    watchers: &'a HashSet<String>,
    members: &'a RunMembers,
    idle: &'a HashSet<String>,
}

fn plan_flow(
    cfg: &FlowConfig,
    inputs: PlanInputs<'_>,
    mut meta_get: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<FlowPlan> {
    let PlanInputs {
        reads: r,
        tickets,
        closed,
        done,
        ended,
        sc,
        owned_prs,
        write,
        cap,
        cap_free,
        forced,
        unheld,
        watchers,
        members,
        idle,
    } = inputs;
    let tickets = placed_by_node(tickets, r.reads.iter().map(|r| &r.issue));
    let max_tickets = cfg.max_tickets.unwrap_or(0);
    let capacity_repos = r.capacity_repos();
    let aliases = &r.aliases;
    let excluded = |repo: &str| cfg.exclude_repos.iter().any(|ex| ex.eq_ignore_ascii_case(repo));
    let open: HashSet<String> = {
        let read_nodes: std::collections::HashMap<String, &str> = r
            .reads
            .iter()
            .filter_map(|x| Some((node_key(&x.issue.repo, x.issue.number), x.issue.node.as_deref()?)))
            .collect();
        tickets
            .iter()
            .filter_map(|t| {
                let (repo, n) = ticket_repo_canonical(&capacity_repos, aliases, t)?;
                let k = node_key(&repo, n);
                (!elsewhere(t, read_nodes.get(&k).copied())).then_some(k)
            })
            .collect()
    };
    let mut ended_at: HashMap<String, Vec<Option<&str>>> = HashMap::new();
    for t in ended {
        let repo = canonicalize_repo(aliases, &t.repo);
        ended_at.entry(node_key(&repo, t.number)).or_default().push(t.node.as_deref());
    }
    let ended_nodes: HashSet<&str> = ended.iter().filter_map(|t| t.node.as_deref()).collect();
    let mut stalled = HashMap::new();
    let mut running: Vec<FlowTicket> = Vec::new();
    let mut active_running_keys: HashSet<String> = HashSet::new();
    let mut extra_running = 0usize;
    let known: HashMap<String, &Read> =
        r.reads.iter().chain(&r.ticketed.issues).map(|x| (node_key(&x.issue.repo, x.issue.number), x)).collect();
    let watches = |t: &Ticket| t.thread.as_ref().is_some_and(|thread| watchers.contains(thread));
    let is_idle = |t: &Ticket| t.thread.as_ref().is_some_and(|thread| idle.contains(thread));
    let outside = |t: &Ticket, key: &str| {
        known.get(key).is_some_and(|x| {
            !elsewhere(t, x.issue.node.as_deref())
                && !matches_opt_in(cfg.opt_in.as_ref(), x, false)
                && !members.has(key, t.node.as_deref())
        })
    };
    let uncounted = |t: &Ticket, key: &str| {
        if t.issue.is_none() && r.ticketed.pull_requests.contains(key) {
            Some(Uncounted::PullRequest)
        } else if watches(t) {
            Some(Uncounted::WatchesRun)
        } else if outside(t, key) {
            Some(Uncounted::NotInFlow)
        } else if t.paused {
            Some(Uncounted::Paused)
        } else {
            is_idle(t).then_some(Uncounted::Idle)
        }
    };
    for t in tickets {
        let in_unreadable_project = t.project.as_deref().is_some_and(|p| r.unreadable_projects.contains(p));
        let Some((repo, number)) = ticket_repo_canonical(&capacity_repos, aliases, &t) else {
            let ambiguous_legacy = t.repo.is_none()
                && t.label
                    .rsplit_once('#')
                    .is_some_and(|(name, num)| num.parse::<u64>().is_ok() && capacity_repos.is_ambiguous_short(name));
            let unplaced_under_unavailable = r.has_unavailable_discovery && t.project.is_none();
            if !t.paused
                && !is_idle(&t)
                && !watches(&t)
                && t.issue.is_none()
                && (in_unreadable_project || ambiguous_legacy || unplaced_under_unavailable)
            {
                extra_running += 1;
            }
            continue;
        };
        let unmatched_under_unavailable = r.has_unavailable_discovery && t.project.is_none() && !excluded(&repo);
        let rk = node_key(&repo, number);
        if (!capacity_repos.contains(&repo) && !in_unreadable_project && !unmatched_under_unavailable)
            || closed.contains(&rk)
        {
            continue;
        }
        let uncounted = uncounted(&t, &rk);
        active_running_keys.insert(rk);
        running.push(FlowTicket {
            url: format!("https://github.com/{repo}/issues/{number}"),
            label: t.label,
            repo,
            number,
            thread: t.thread,
            link: t.link,
            node: t.node,
            uncounted,
        });
    }
    let (mut queue, mut blocked, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    let mut meta_ops = Vec::new();
    let mut skip_overlay: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut marked_held = HashSet::new();
    let mut parent_held = HashMap::new();
    let mut held_blockers = Vec::new();
    for r in r.reads {
        let has = |want: &str| r.labels.iter().any(|l| l.eq_ignore_ascii_case(want));
        let slug_key = node_key(&r.issue.repo, r.issue.number);
        if !matches_opt_in(cfg.opt_in.as_ref(), &r, forced.contains(&slug_key)) || open.contains(&slug_key) {
            continue;
        }
        let node = r.issue.node.as_deref();
        if node.is_some_and(|n| ended_nodes.contains(n))
            || ended_at.get(&slug_key).is_some_and(|ns| ns.iter().any(|n| n.is_none() || node.is_none() || *n == node))
        {
            stalled.insert(slug_key.clone(), r.issue.node.clone());
        }
        if let Some(parent) = r
            .issue
            .parent
            .as_ref()
            .map(|p| node_key(&p.repo, p.number))
            .filter(|parent| open.contains(parent) && !crate::flow_run::unheld_under(unheld, &slug_key, parent))
        {
            let to = r.open_blockers.iter().map(|b| node_key(&b.repo, b.number));
            let to = to.chain(r.pr_stack.iter().map(|p| node_key(&p.repo, p.number)));
            held_blockers.extend(to.map(|t| (slug_key.clone(), t)));
            parent_held.insert(slug_key, ParentHold { parent, node: r.issue.node.clone() });
            continue;
        }
        let key = skip_key(&r.issue.repo, r.issue.number);
        let mut stored = match skip_overlay.get(&key) {
            Some(v) => v.clone(),
            None => meta_get(&key)?,
        };
        let mut unheld = Vec::new();
        let label_key = r.issue.label.to_ascii_lowercase();
        for t in done.get(&slug_key).into_iter().chain(done.get(&label_key)).flatten() {
            let held = format!("{HELD}{t}");
            if (!write || !marked_held.contains(&held)) && meta_get(&held)?.is_none() {
                unheld.push(held);
            }
        }
        if !unheld.is_empty() {
            if write {
                skip_overlay.insert(key.clone(), Some(r.issue.key.clone()));
                meta_ops.push(FlowMetaOp::SetSkip(key.clone(), r.issue.key.clone()));
                for held in &unheld {
                    marked_held.insert(held.clone());
                    meta_ops.push(FlowMetaOp::SetHeld(held.clone()));
                }
            }
            stored = Some(r.issue.key.clone());
        }
        let external = has(EXTERNAL);
        let blocked_label = has_blocked_label(&r.labels);
        let file_conflicts = if cfg.serialize_file_conflicts {
            sc.conflicts_with_running(&slug_key, &active_running_keys)
        } else {
            Vec::new()
        };
        let open_prs: Vec<OpenPrBlock> = sc
            .open_pr_candidates
            .get(&slug_key)
            .into_iter()
            .flatten()
            .filter(|pr| !owned_prs.owns(&slug_key, r.issue.node.as_deref(), pr, aliases))
            .map(CandidateOpenPr::to_block)
            .collect();
        if external
            || blocked_label
            || !r.open_blockers.is_empty()
            || r.more_blockers
            || !r.unresolved_blockers.is_empty()
            || !r.pr_stack.is_empty()
            || !file_conflicts.is_empty()
            || !open_prs.is_empty()
        {
            if write && stored.as_ref().is_some_and(|k| *k != r.issue.key) {
                skip_overlay.insert(key.clone(), None);
                meta_ops.push(FlowMetaOp::DelSkip(key));
            }
            let mut blockers = r.open_blockers;
            let mut stacked = Vec::new();
            for st in &r.pr_stack {
                let stk = node_key(&st.repo, st.number);
                if !blockers.iter().any(|b| node_key(&b.repo, b.number) == stk) {
                    stacked.push(stk.clone());
                    let title = sc.known_refs.get(&stk).and_then(|t| t.to.title.clone());
                    blockers.push(IssueRef {
                        repo: st.repo.clone(),
                        number: st.number,
                        label: st.label.clone(),
                        url: st.url.clone(),
                        title,
                    });
                }
            }
            blocked.push(BlockedIssue {
                issue: r.issue,
                blockers,
                more_blockers: r.more_blockers,
                external,
                blocked_label,
                unresolved: r.unresolved_blockers,
                pr_stack: r.pr_stack,
                file_conflicts,
                open_prs,
                stacked,
            });
            continue;
        }
        match stored {
            Some(k) if k == r.issue.key => skipped.push(r.issue),
            Some(_) => {
                if write {
                    skip_overlay.insert(key.clone(), None);
                    meta_ops.push(FlowMetaOp::DelSkip(key));
                }
                queue.push(r.issue);
            }
            None => queue.push(r.issue),
        }
    }
    queue.sort_by(queue_order);
    skipped.sort_by(queue_order);
    blocked.sort_by(|a, b| queue_order(&a.issue, &b.issue));
    let active = running.iter().filter(|t| t.uncounted.is_none()).count() + extra_running;
    let view = FlowView {
        enabled: true,
        launch: Some(cfg.launch),
        max_tickets,
        max_tickets_total: cap,
        active,
        free: max_tickets.saturating_sub(active).min(cap_free),
        running,
        queue,
        blocked,
        skipped,
        runs: Vec::new(),
        parent_held,
        held_blockers,
        stalled,
        conflicts: None,
        planning: None,
        capacity: None,
        graph: None,
        rollups: Default::default(),
    };
    Ok(FlowPlan { view, meta_ops })
}

pub(crate) struct PickPlan {
    pub(crate) offered: Vec<(FlowPick, String)>,
    pub(crate) retire: Vec<(usize, &'static str)>,
    pub(crate) picks: Vec<FlowIssue>,
}

pub(crate) fn conflicts_with_any(
    key: &str,
    chosen: &HashSet<String>,
    conflicts: Option<&BTreeMap<String, HashSet<String>>>,
) -> bool {
    let Some(adj) = conflicts else { return false };
    adj.get(key).is_some_and(|peers| peers.iter().any(|p| chosen.contains(p)))
}

pub(crate) fn plan_picks(
    launch: Launch,
    queue: &[FlowIssue],
    cards: &[(String, FlowPick)],
    free: usize,
    most: Option<usize>,
    conflicts: Option<&BTreeMap<String, HashSet<String>>>,
) -> PickPlan {
    let ready = |p: &FlowPick| queue.iter().any(|i| same(p, i));
    let mut offered: Vec<(FlowPick, String)> = Vec::new();
    let mut retire = Vec::new();
    if let Some(adj) = conflicts
        && launch != Launch::Auto
    {
        // Evaluate ready cards in queue priority order so a higher-priority offered card wins over a colliding one.
        let mut ready_cards: Vec<(usize, usize)> = Vec::new();
        for (idx, (_, p)) in cards.iter().enumerate() {
            if let Some(qpos) = queue.iter().position(|i| same(p, i)) {
                ready_cards.push((qpos, idx));
            } else {
                retire.push((idx, "no longer ready"));
            }
        }
        ready_cards.sort_by_key(|&(qpos, idx)| (qpos, idx));
        let mut kept_indices: HashSet<usize> = HashSet::new();
        let mut kept_by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut card_chosen: HashSet<String> = HashSet::new();
        for (_, idx) in ready_cards {
            let (_, p) = &cards[idx];
            let k = node_key(&p.repo, p.number);
            if kept_indices.len() >= free {
                retire.push((idx, "no free slot"));
            } else if conflicts_with_any(&k, &card_chosen, Some(adj)) {
                retire.push((idx, "conflicts with an offered launch"));
            } else {
                kept_indices.insert(idx);
                kept_by_key.entry(k.clone()).or_default().push(idx);
                card_chosen.insert(k);
            }
        }
        // Rank kept offers and new queue candidates together so a higher-priority candidate displaces
        // conflicting lower-priority offers while non-conflicting and higher-priority offers stay untouched.
        let most_limit = most.unwrap_or(usize::MAX);
        let mut higher_chosen: HashSet<String> = HashSet::new();
        let mut picks = Vec::new();
        for i in queue {
            let k = node_key(&i.repo, i.number);
            if kept_by_key.contains_key(&k) {
                higher_chosen.insert(k);
                continue;
            }
            if picks.len() >= most_limit {
                break;
            }
            if conflicts_with_any(&k, &higher_chosen, Some(adj)) {
                continue;
            }
            let lower_conflicting: Vec<String> = adj
                .get(&k)
                .into_iter()
                .flatten()
                .filter(|peer| kept_by_key.contains_key(peer.as_str()))
                .cloned()
                .collect();
            if !lower_conflicting.is_empty() {
                for peer in lower_conflicting {
                    if let Some(idxs) = kept_by_key.remove(&peer) {
                        for idx in idxs {
                            kept_indices.remove(&idx);
                            retire.push((idx, "conflicts with a higher-priority launch"));
                        }
                    }
                }
                higher_chosen.insert(k);
                picks.push(i.clone());
            } else if kept_indices.len() + picks.len() < free {
                higher_chosen.insert(k);
                picks.push(i.clone());
            }
        }
        retire.sort_by_key(|(idx, _)| *idx);
        for (idx, (id, p)) in cards.iter().enumerate() {
            if kept_indices.contains(&idx) {
                offered.push((p.clone(), id.clone()));
            }
        }
        return PickPlan { offered, retire, picks };
    }
    let mut chosen: HashSet<String> = HashSet::new();
    for (idx, (id, p)) in cards.iter().enumerate() {
        let note = if launch == Launch::Auto {
            "flow.launch is auto"
        } else if !ready(p) {
            "no longer ready"
        } else if offered.len() >= free {
            "no free slot"
        } else {
            chosen.insert(node_key(&p.repo, p.number));
            offered.push((p.clone(), id.clone()));
            continue;
        };
        retire.push((idx, note));
    }
    let room = free.saturating_sub(offered.len()).min(most.unwrap_or(usize::MAX));
    let mut picks = Vec::new();
    for i in queue {
        if picks.len() >= room {
            break;
        }
        if offered.iter().any(|(p, _)| same(p, i)) {
            continue;
        }
        let k = node_key(&i.repo, i.number);
        if conflicts_with_any(&k, &chosen, conflicts) {
            continue;
        }
        chosen.insert(k);
        picks.push(i.clone());
    }
    PickPlan { offered, retire, picks }
}

struct ResolvedBodyRefs {
    blockers: Vec<(String, u64)>,
    parents: Vec<(String, u64)>,
    subs: Vec<(String, u64)>,
}

fn disp_issue_ref(home_repo: &str, repo: &str, number: u64) -> String {
    if repo.eq_ignore_ascii_case(home_repo) { format!("#{number}") } else { format!("{repo}#{number}") }
}

fn push_read_warning(warnings: &mut Vec<NodeWarning>, w: NodeWarning) {
    if !warnings.contains(&w) {
        warnings.push(w);
    }
}

fn push_unresolved_blocker(unresolved: &mut Vec<String>, raw: String) {
    if !unresolved.iter().any(|x| x.eq_ignore_ascii_case(&raw)) {
        unresolved.push(raw);
    }
}

fn read_target(r: &Read) -> Target {
    let iref = IssueRef {
        repo: r.issue.repo.clone(),
        number: r.issue.number,
        label: r.issue.label.clone(),
        url: r.issue.url.clone(),
        title: Some(r.issue.title.clone()),
    };
    Target {
        to: iref,
        state: r.state,
        source: SOURCE_GITHUB,
        node: r.issue.node.clone(),
        created_at: (!r.issue.created_at.is_empty()).then(|| r.issue.created_at.clone()),
    }
}

fn seed_known_issue(known: &mut BTreeMap<String, Target>, r: &Read) {
    let key = node_key(&r.issue.repo, r.issue.number);
    known.insert(key, read_target(r));
    for t in r.blockers.iter().chain(r.parent.iter()).chain(r.subs.iter()) {
        let tk = node_key(&t.to.repo, t.to.number);
        known
            .entry(tk)
            .and_modify(|cur| {
                cur.state = cur.state.or(t.state);
                if cur.to.title.is_none() {
                    cur.to.title.clone_from(&t.to.title);
                }
                if cur.node.is_none() {
                    cur.node.clone_from(&t.node);
                    cur.created_at.clone_from(&t.created_at);
                }
            })
            .or_insert_with(|| t.clone());
    }
}

fn read_primary_parent_key(
    r: &Read,
    aliases: &std::collections::HashMap<String, String>,
    own_parents: &BTreeMap<String, String>,
    inferred_parents: &BTreeMap<String, String>,
    dismissed: &HashSet<(String, String, String)>,
) -> Option<String> {
    if let Some(p) = &r.parent {
        return Some(node_key(&canonicalize_repo(aliases, &p.to.repo), p.to.number));
    }
    let me_key = node_key(&r.issue.repo, r.issue.number);
    if let Some(pk) = own_parents.get(&me_key) {
        return Some(pk.clone());
    }
    for pref in &r.body_parsed.parents {
        if let BodyRef::Issue { repo, number } = pref {
            let canon = canonicalize_repo(aliases, repo);
            if !is_dismissed(dismissed, PARENT, &r.issue.repo, r.issue.number, &canon, *number) {
                return Some(node_key(&canon, *number));
            }
        }
    }
    inferred_parents.get(&me_key).cloned()
}

fn is_dismissed(
    dismissed: &HashSet<(String, String, String)>,
    kind: &str,
    from_repo: &str,
    from_num: u64,
    to_repo: &str,
    to_num: u64,
) -> bool {
    let (f, t) = canonical_dismissed_edge_key(kind, from_repo, from_num, to_repo, to_num);
    dismissed.contains(&(f, kind.to_string(), t))
}

fn record_unresolved_ref(
    warnings: &mut Vec<NodeWarning>,
    unresolved_blockers: &mut Vec<String>,
    role: RefRole,
    raw: String,
    reason: Option<String>,
) {
    let role_str = role.label();
    let message = match reason {
        Some(detail) => detail,
        None => format!("Unresolved {role_str} reference \"{raw}\""),
    };
    if role == RefRole::Blocker {
        push_unresolved_blocker(unresolved_blockers, raw.clone());
    }
    push_read_warning(warnings, NodeWarning { kind: WARN_UNRESOLVED, message, role: Some(role_str), raw: Some(raw) });
}

fn build_candidates(
    all_reads: &[&Read],
    aliases: &std::collections::HashMap<String, String>,
    own_parents: &BTreeMap<String, String>,
    inferred_parents: &BTreeMap<String, String>,
    dismissed: &HashSet<(String, String, String)>,
) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in all_reads {
        let k = node_key(&r.issue.repo, r.issue.number);
        if !seen.insert(k) {
            continue;
        }
        out.push(Candidate {
            repo: r.issue.repo.clone(),
            number: r.issue.number,
            label: r.issue.label.clone(),
            title: r.issue.title.clone(),
            parent_key: read_primary_parent_key(r, aliases, own_parents, inferred_parents, dismissed),
            declared_phase: r.body_parsed.declared_phase,
        });
    }
    // Include native GitHub subIssues (which already carry open and closed children with titles).
    for r in all_reads {
        let p_key = node_key(&canonicalize_repo(aliases, &r.issue.repo), r.issue.number);
        for s in &r.subs {
            let repo = canonicalize_repo(aliases, &s.to.repo);
            let k = node_key(&repo, s.to.number);
            if !seen.insert(k) {
                continue;
            }
            let Some(title) = s.to.title.clone() else { continue };
            out.push(Candidate {
                repo,
                number: s.to.number,
                label: s.to.label.clone(),
                title,
                parent_key: Some(p_key.clone()),
                declared_phase: None,
            });
        }
    }
    out
}

pub(crate) struct TriageSnapshot {
    pub(crate) covered_repos: Vec<String>,
    pub(crate) graph: Graph,
    pub(crate) bodies: BTreeMap<String, String>,
    pub(crate) repo_trees: BTreeMap<String, Vec<String>>,
}

fn dismissed_edge_set_from(
    rows: &[crate::store::DismissedEdgeRow],
    aliases: &std::collections::HashMap<String, String>,
) -> HashSet<(String, String, String)> {
    let mut out = HashSet::new();
    for row in rows {
        out.insert((row.from_key.clone(), row.kind.clone(), row.to_key.clone()));
        if let (Some((fr, fn_)), Some((tr, tn))) = (split_key(&row.from_key), split_key(&row.to_key)) {
            let cfr = canonicalize_repo(aliases, fr);
            let ctr = canonicalize_repo(aliases, tr);
            let (cf, ct) = canonical_dismissed_edge_key(&row.kind, &cfr, fn_, &ctr, tn);
            out.insert((cf, row.kind.clone(), ct));
        }
    }
    out
}

fn dismissed_edges_for_graph_from(
    rows: &[crate::store::DismissedEdgeRow],
    graph: &Graph,
    covered: &CoveredRepos,
    aliases: &std::collections::HashMap<String, String>,
) -> Vec<DismissedEdge> {
    let id_by_key: std::collections::HashMap<String, String> =
        graph.nodes.iter().map(|n| (node_key(&n.repo, n.number), n.id.clone())).collect();
    let mut by_key: BTreeMap<(String, String, String), DismissedEdge> = BTreeMap::new();
    for row in rows {
        let (from_key, to_key, from_id, to_id, in_scope) =
            if let (Some((fr, fn_)), Some((tr, tn))) = (split_key(&row.from_key), split_key(&row.to_key)) {
                let cfr = canonicalize_repo(aliases, fr);
                let ctr = canonicalize_repo(aliases, tr);
                let (cf, ct) = canonical_dismissed_edge_key(&row.kind, &cfr, fn_, &ctr, tn);
                let (f_repo, f_num) = split_key(&cf).unwrap_or((cfr.as_str(), fn_));
                let (t_repo, t_num) = split_key(&ct).unwrap_or((ctr.as_str(), tn));
                let f_canon = canonicalize_repo(aliases, f_repo);
                let t_canon = canonicalize_repo(aliases, t_repo);
                let fid = id_by_key.get(&cf).cloned().unwrap_or_else(|| format!("{f_canon}#{f_num}"));
                let tid = id_by_key.get(&ct).cloned().unwrap_or_else(|| format!("{t_canon}#{t_num}"));
                let scope = id_by_key.contains_key(&cf)
                    || id_by_key.contains_key(&ct)
                    || covered.contains(&f_canon)
                    || covered.contains(&t_canon);
                (cf, ct, fid, tid, scope)
            } else {
                continue;
            };
        if !in_scope {
            continue;
        }
        by_key.entry((from_key, row.kind.clone(), to_key)).or_insert(DismissedEdge {
            from: from_id,
            to: to_id,
            kind: row.kind.clone(),
            at: row.at.clone(),
        });
    }
    by_key.into_values().collect()
}

impl Wf {
    async fn resolve_body_dependencies(
        &self,
        reads: &mut Reads,
        extra: &mut [Read],
        all_open: bool,
        dismissed_rows: &[crate::store::DismissedEdgeRow],
    ) -> Result<()> {
        let has_any_body_refs = reads.reads.iter().chain(extra.iter()).any(|r| {
            !r.body_parsed.blockers.is_empty()
                || !r.body_parsed.parents.is_empty()
                || !r.body_parsed.sub_issues.is_empty()
        });
        if !has_any_body_refs {
            return Ok(());
        }

        // For repos with any symbolic sibling reference, fetch unlabelled open siblings (when
        // `all_open` is false) and closed siblings so identity resolution stays stable after a
        // blocker closes instead of dropping to unresolved or rebinding to another issue.
        // Also fetch open siblings when a closed active ticket carries a tasklist pointing at a
        // read in `reads.reads`, so an open unlabelled epic outranks the closed ticket consistently
        // in both `wf.flow()` and `wf.flow({ graph: true })`.
        let mut symbolic_pool: Vec<Read> = Vec::new();
        let mut need_symbolic_repos: Vec<String> = Vec::new();
        for r in reads.reads.iter().chain(extra.iter()) {
            if r.body_parsed.has_symbolic()
                && !need_symbolic_repos.iter().any(|x| x.eq_ignore_ascii_case(&r.issue.repo))
            {
                need_symbolic_repos.push(r.issue.repo.clone());
            }
        }
        let mut need_open_repos: Vec<String> = if all_open { Vec::new() } else { need_symbolic_repos.clone() };
        if !all_open {
            let read_keys: HashSet<String> =
                reads.reads.iter().map(|r| node_key(&r.issue.repo, r.issue.number)).collect();
            let has_closed_ticket_tasklist_for_read = extra.iter().any(|r| {
                r.state == Some("closed")
                    && r.body_parsed.sub_issues.iter().any(|sref| {
                        let BodyRef::Issue { repo, number } = sref else { return false };
                        let canon = canonicalize_repo(&reads.aliases, repo);
                        read_keys.contains(&node_key(&canon, *number))
                    })
            });
            if has_closed_ticket_tasklist_for_read {
                for repo in reads.covered.tracked_set() {
                    if !need_open_repos.iter().any(|x| x.eq_ignore_ascii_case(&repo)) {
                        need_open_repos.push(repo);
                    }
                }
            }
        }
        let mut failed_open_repos: HashSet<String> = HashSet::new();
        for repo in need_open_repos {
            match self.read_siblings(&repo, reads, IssueFilter::Open(None)).await {
                Ok((full, rs)) => {
                    self.record_github_repo_alias(&repo, &full);
                    symbolic_pool.extend(rs);
                }
                Err(RepoReadError::Fatal(e)) => return Err(e),
                Err(RepoReadError::Graphql(e)) => {
                    tracing::warn!("flow: could not read open siblings in {repo} for body resolution: {e:#}");
                    failed_open_repos.insert(repo.to_ascii_lowercase());
                }
            }
        }
        for repo in need_symbolic_repos {
            match self.read_siblings(&repo, reads, IssueFilter::Closed).await {
                Ok((full, rs)) => {
                    self.record_github_repo_alias(&repo, &full);
                    symbolic_pool.extend(rs);
                }
                Err(RepoReadError::Fatal(e)) => return Err(e),
                Err(RepoReadError::Graphql(e)) => {
                    tracing::warn!("flow: could not read closed siblings in {repo} for body resolution: {e:#}");
                }
            }
        }
        reads.aliases = self.repo_aliases_snapshot();
        let aliases = reads.aliases.clone();
        let dismissed = dismissed_edge_set_from(dismissed_rows, &aliases);
        let failed_open_repos: HashSet<String> =
            failed_open_repos.into_iter().map(|r| canonicalize_repo(&aliases, &r).to_ascii_lowercase()).collect();
        let mut known = BTreeMap::new();
        for r in reads.reads.iter().chain(extra.iter()).chain(symbolic_pool.iter()) {
            seed_known_issue(&mut known, r);
        }

        // Collect parent links implied by tasklist sub-issues ("- [ ] #N") so sibling phase resolution
        // knows epic membership even when only the parent epic lists its children.
        // Open epics always outrank closed epics so a closed epic never overrides an open epic,
        // while a closed epic still provides context when it is the sole parent.
        let mut inferred_parents: BTreeMap<String, (u8, String, u64, String)> = BTreeMap::new();
        for r in reads.reads.iter().chain(extra.iter()).chain(symbolic_pool.iter()) {
            let rank = u8::from(r.state == Some("closed"));
            let p_repo = r.issue.repo.clone();
            let p_num = r.issue.number;
            let p_key = node_key(&p_repo, p_num);
            for sref in &r.body_parsed.sub_issues {
                if let BodyRef::Issue { repo, number } = sref {
                    let canon = canonicalize_repo(&aliases, repo);
                    if is_dismissed(&dismissed, PARENT, &canon, *number, &p_repo, p_num) {
                        continue;
                    }
                    let ck = node_key(&canon, *number);
                    inferred_parents
                        .entry(ck)
                        .and_modify(|cur| {
                            if (rank, p_repo.to_ascii_lowercase(), p_num) < (cur.0, cur.1.to_ascii_lowercase(), cur.2) {
                                *cur = (rank, p_repo.clone(), p_num, p_key.clone());
                            }
                        })
                        .or_insert_with(|| (rank, p_repo.clone(), p_num, p_key.clone()));
                }
            }
        }
        let inferred_parent_keys: BTreeMap<String, String> =
            inferred_parents.iter().map(|(k, (_, _, _, pk))| (k.clone(), pk.clone())).collect();

        // Pass 1: resolve parent refs (explicit + symbolic) so Pass 2 knows every node's epic.
        let mut pool_refs: Vec<&Read> = reads.reads.iter().chain(extra.iter()).chain(symbolic_pool.iter()).collect();
        let mut own_parent_keys: BTreeMap<String, String> = BTreeMap::new();
        let initial_candidates =
            build_candidates(&pool_refs, &aliases, &own_parent_keys, &inferred_parent_keys, &dismissed);

        let total = reads.reads.len() + extra.len();
        let mut resolved: Vec<ResolvedBodyRefs> = (0..total)
            .map(|_| ResolvedBodyRefs { blockers: Vec::new(), parents: Vec::new(), subs: Vec::new() })
            .collect();

        for idx in 0..total {
            let r = if idx < reads.reads.len() { &mut reads.reads[idx] } else { &mut extra[idx - reads.reads.len()] };
            let me_key = node_key(&r.issue.repo, r.issue.number);
            let me_repo = r.issue.repo.clone();
            let me_num = r.issue.number;
            let parents_in = r.body_parsed.parents.clone();
            let subs_in = r.body_parsed.sub_issues.clone();
            for pref in parents_in {
                match pref {
                    BodyRef::Issue { repo, number } => {
                        let canon = canonicalize_repo(&aliases, &repo);
                        if !is_dismissed(&dismissed, PARENT, &me_repo, me_num, &canon, number) {
                            own_parent_keys.entry(me_key.clone()).or_insert_with(|| node_key(&canon, number));
                            resolved[idx].parents.push((canon, number));
                        }
                    }
                    BodyRef::Symbolic(raw) | BodyRef::OptionalSymbolic(raw) => {
                        match flow_body::resolve_symbolic(
                            &raw,
                            RefRole::Parent,
                            &me_repo,
                            me_num,
                            None,
                            &initial_candidates,
                        ) {
                            ResolveOutcome::Resolved(repo, number) => {
                                let canon = canonicalize_repo(&aliases, &repo);
                                if !is_dismissed(&dismissed, PARENT, &me_repo, me_num, &canon, number) {
                                    own_parent_keys.entry(me_key.clone()).or_insert_with(|| node_key(&canon, number));
                                    resolved[idx].parents.push((canon, number));
                                }
                            }
                            ResolveOutcome::Ambiguous(matches) => {
                                let msg =
                                    format!("Ambiguous parent reference \"{raw}\" (matches {})", matches.join(", "));
                                record_unresolved_ref(
                                    &mut r.warnings,
                                    &mut r.unresolved_blockers,
                                    RefRole::Parent,
                                    raw,
                                    Some(msg),
                                );
                            }
                            ResolveOutcome::NotFound => {
                                record_unresolved_ref(
                                    &mut r.warnings,
                                    &mut r.unresolved_blockers,
                                    RefRole::Parent,
                                    raw,
                                    None,
                                );
                            }
                        }
                    }
                    BodyRef::Malformed(raw) => {
                        record_unresolved_ref(&mut r.warnings, &mut r.unresolved_blockers, RefRole::Parent, raw, None);
                    }
                }
            }
            for sref in subs_in {
                match sref {
                    BodyRef::Issue { repo, number } => {
                        let canon = canonicalize_repo(&aliases, &repo);
                        if !is_dismissed(&dismissed, PARENT, &canon, number, &me_repo, me_num) {
                            resolved[idx].subs.push((canon, number));
                        }
                    }
                    BodyRef::Symbolic(raw) | BodyRef::OptionalSymbolic(raw) | BodyRef::Malformed(raw) => {
                        record_unresolved_ref(
                            &mut r.warnings,
                            &mut r.unresolved_blockers,
                            RefRole::SubIssue,
                            raw,
                            None,
                        );
                    }
                }
            }
        }
        // Also resolve symbolic parents for pool-only siblings (such as closed siblings) so Pass 2
        // keeps their epic membership intact.
        for r in &symbolic_pool {
            let me_key = node_key(&r.issue.repo, r.issue.number);
            if own_parent_keys.contains_key(&me_key) || r.parent.is_some() {
                continue;
            }
            for pref in &r.body_parsed.parents {
                if let BodyRef::Symbolic(raw) = pref
                    && let ResolveOutcome::Resolved(repo, number) = flow_body::resolve_symbolic(
                        raw,
                        RefRole::Parent,
                        &r.issue.repo,
                        r.issue.number,
                        None,
                        &initial_candidates,
                    )
                {
                    let canon = canonicalize_repo(&aliases, &repo);
                    if !is_dismissed(&dismissed, PARENT, &r.issue.repo, r.issue.number, &canon, number) {
                        own_parent_keys.entry(me_key.clone()).or_insert_with(|| node_key(&canon, number));
                        break;
                    }
                }
            }
        }

        // Pass 2: resolve blocker refs (explicit + symbolic) with full epic membership.
        pool_refs = reads.reads.iter().chain(extra.iter()).chain(symbolic_pool.iter()).collect();
        let candidates = build_candidates(&pool_refs, &aliases, &own_parent_keys, &inferred_parent_keys, &dismissed);
        for idx in 0..total {
            let r = if idx < reads.reads.len() { &mut reads.reads[idx] } else { &mut extra[idx - reads.reads.len()] };
            let me_repo = r.issue.repo.clone();
            let me_num = r.issue.number;
            let me_parent = read_primary_parent_key(r, &aliases, &own_parent_keys, &inferred_parent_keys, &dismissed);
            let blockers_in = r.body_parsed.blockers.clone();
            for bref in blockers_in {
                match bref {
                    BodyRef::Issue { repo, number } => {
                        let canon = canonicalize_repo(&aliases, &repo);
                        if !is_dismissed(&dismissed, BLOCKED_BY, &me_repo, me_num, &canon, number) {
                            resolved[idx].blockers.push((canon, number));
                        }
                    }
                    BodyRef::Symbolic(raw) => {
                        let canon_me = canonicalize_repo(&aliases, &me_repo).to_ascii_lowercase();
                        let open_failed = failed_open_repos.contains(&canon_me);
                        match flow_body::resolve_symbolic(
                            &raw,
                            RefRole::Blocker,
                            &me_repo,
                            me_num,
                            me_parent.as_deref(),
                            &candidates,
                        ) {
                            ResolveOutcome::Resolved(repo, number) => {
                                let canon = canonicalize_repo(&aliases, &repo);
                                let k = node_key(&canon, number);
                                if open_failed && known.get(&k).is_some_and(|t| t.state == Some("closed")) {
                                    let msg = format!(
                                        "Could not verify blocker reference \"{raw}\" (reading open siblings in {me_repo} failed)"
                                    );
                                    record_unresolved_ref(
                                        &mut r.warnings,
                                        &mut r.unresolved_blockers,
                                        RefRole::Blocker,
                                        raw,
                                        Some(msg),
                                    );
                                } else if !is_dismissed(&dismissed, BLOCKED_BY, &me_repo, me_num, &canon, number) {
                                    resolved[idx].blockers.push((canon, number));
                                }
                            }
                            ResolveOutcome::Ambiguous(matches) => {
                                let msg =
                                    format!("Ambiguous blocker reference \"{raw}\" (matches {})", matches.join(", "));
                                record_unresolved_ref(
                                    &mut r.warnings,
                                    &mut r.unresolved_blockers,
                                    RefRole::Blocker,
                                    raw,
                                    Some(msg),
                                );
                            }
                            ResolveOutcome::NotFound => {
                                record_unresolved_ref(
                                    &mut r.warnings,
                                    &mut r.unresolved_blockers,
                                    RefRole::Blocker,
                                    raw,
                                    None,
                                );
                            }
                        }
                    }
                    BodyRef::OptionalSymbolic(raw) => {
                        let canon_me = canonicalize_repo(&aliases, &me_repo).to_ascii_lowercase();
                        let open_failed = failed_open_repos.contains(&canon_me);
                        match flow_body::resolve_symbolic_optional(
                            &raw,
                            &me_repo,
                            me_num,
                            me_parent.as_deref(),
                            &candidates,
                        ) {
                            ResolveOutcome::Resolved(repo, number) => {
                                let canon = canonicalize_repo(&aliases, &repo);
                                let k = node_key(&canon, number);
                                if open_failed && known.get(&k).is_some_and(|t| t.state == Some("closed")) {
                                    let msg = format!(
                                        "Could not verify blocker reference \"{raw}\" (reading open siblings in {me_repo} failed)"
                                    );
                                    record_unresolved_ref(
                                        &mut r.warnings,
                                        &mut r.unresolved_blockers,
                                        RefRole::Blocker,
                                        raw,
                                        Some(msg),
                                    );
                                } else if !is_dismissed(&dismissed, BLOCKED_BY, &me_repo, me_num, &canon, number) {
                                    resolved[idx].blockers.push((canon, number));
                                }
                            }
                            ResolveOutcome::Ambiguous(matches) => {
                                let msg =
                                    format!("Ambiguous blocker reference \"{raw}\" (matches {})", matches.join(", "));
                                record_unresolved_ref(
                                    &mut r.warnings,
                                    &mut r.unresolved_blockers,
                                    RefRole::Blocker,
                                    raw,
                                    Some(msg),
                                );
                            }
                            ResolveOutcome::NotFound => {
                                if open_failed {
                                    let msg = format!(
                                        "Could not verify blocker reference \"{raw}\" (reading open siblings in {me_repo} failed)"
                                    );
                                    record_unresolved_ref(
                                        &mut r.warnings,
                                        &mut r.unresolved_blockers,
                                        RefRole::Blocker,
                                        raw,
                                        Some(msg),
                                    );
                                }
                            }
                        }
                    }
                    BodyRef::Malformed(raw) => {
                        record_unresolved_ref(&mut r.warnings, &mut r.unresolved_blockers, RefRole::Blocker, raw, None);
                    }
                }
            }
        }

        // Pass 3: batch-fetch any referenced numeric issues whose state/title isn't already known.
        let mut asks_map: BTreeMap<String, (String, u64)> = BTreeMap::new();
        let mut missing_refs: HashSet<String> = HashSet::new();
        for (idx, res) in resolved.iter().enumerate() {
            // On queue-only reads (`!all_open`), `extra` holds active parent tickets only for
            // tasklist parent propagation onto `reads.reads`; skip unrelated missing sub-issues.
            if !all_open && idx >= reads.reads.len() {
                continue;
            }
            for (repo, number) in res.blockers.iter().chain(&res.parents).chain(&res.subs) {
                let k = node_key(repo, *number);
                if *number == 0 || *number > i32::MAX as u64 {
                    missing_refs.insert(k);
                    continue;
                }
                if known.get(&k).is_none_or(|t| t.state.is_none()) {
                    asks_map.entry(k).or_insert_with(|| (repo.clone(), *number));
                }
            }
        }
        let asks: Vec<(String, u64)> = asks_map.into_values().collect();
        for chunk in asks.chunks(50) {
            let (query, vars) = refs_query(chunk);
            let resp = self.github.graphql(&query, vars).await?;
            if !resp["data"].is_object() {
                bail!(
                    "wf.flow: reading referenced issues failed: {}",
                    errors(&resp).unwrap_or_else(|| "no data".into())
                );
            }
            for (i, (query_repo, number)) in chunk.iter().enumerate() {
                let t = &resp["data"][format!("t{i}")];
                let actual = t["nameWithOwner"].as_str().filter(|s| s.contains('/'));
                if let Some(actual) = actual {
                    self.record_github_repo_alias(query_repo, actual);
                }
                let final_repo = actual.unwrap_or(query_repo);
                let issue = &t["issue"];
                if issue.is_object() {
                    let target = referenced_issue(final_repo, *number, issue);
                    known.insert(node_key(final_repo, *number), target.clone());
                    if !final_repo.eq_ignore_ascii_case(query_repo) {
                        known.insert(node_key(query_repo, *number), target);
                    }
                } else {
                    missing_refs.insert(node_key(query_repo, *number));
                    missing_refs.insert(node_key(final_repo, *number));
                }
            }
        }
        reads.aliases = self.repo_aliases_snapshot();
        let aliases = reads.aliases.clone();
        let dismissed = dismissed_edge_set_from(dismissed_rows, &aliases);

        // Pass 4: merge resolved body links into each Read, preserving native GitHub precedence.
        let mut sub_parent_fill: BTreeMap<String, (u8, IssueRef)> = BTreeMap::new();
        for (idx, res) in resolved.into_iter().enumerate() {
            let r = if idx < reads.reads.len() { &mut reads.reads[idx] } else { &mut extra[idx - reads.reads.len()] };
            let home = r.issue.repo.clone();
            let me_ref = IssueRef {
                repo: r.issue.repo.clone(),
                number: r.issue.number,
                label: r.issue.label.clone(),
                url: r.issue.url.clone(),
                title: Some(r.issue.title.clone()),
            };

            let lookup_target = |repo: &str, number: u64| -> Target {
                let canon = canonicalize_repo(&aliases, repo);
                let k = node_key(&canon, number);
                if let Some(t) = known.get(&k) {
                    Target { source: SOURCE_BODY, ..t.clone() }
                } else {
                    Target {
                        to: IssueRef {
                            label: label_of(&canon, number),
                            url: format!("https://github.com/{canon}/issues/{number}"),
                            title: None,
                            repo: canon,
                            number,
                        },
                        state: None,
                        source: SOURCE_BODY,
                        node: None,
                        created_at: None,
                    }
                }
            };

            // Merge blockers
            let mut seen_blockers: HashSet<String> =
                r.blockers.iter().map(|b| node_key(&canonicalize_repo(&aliases, &b.to.repo), b.to.number)).collect();
            for (repo, number) in res.blockers {
                let canon = canonicalize_repo(&aliases, &repo);
                if is_dismissed(&dismissed, BLOCKED_BY, &home, r.issue.number, &canon, number) {
                    continue;
                }
                let k = node_key(&canon, number);
                if missing_refs.contains(&k) {
                    let disp = disp_issue_ref(&home, &canon, number);
                    let msg = format!("Unresolved blocker reference {disp} (issue not found)");
                    record_unresolved_ref(
                        &mut r.warnings,
                        &mut r.unresolved_blockers,
                        RefRole::Blocker,
                        disp,
                        Some(msg),
                    );
                    continue;
                }
                if seen_blockers.insert(k) {
                    r.blockers.push(lookup_target(&canon, number));
                }
            }
            // Re-partition open_blockers & unblocked_by from merged blockers
            r.open_blockers.clear();
            r.issue.unblocked_by.clear();
            for b in &r.blockers {
                if b.state == Some("closed") {
                    r.issue.unblocked_by.push(b.to.clone());
                } else {
                    r.open_blockers.push(b.to.clone());
                }
            }

            // Merge parents
            for (repo, number) in res.parents {
                let canon = canonicalize_repo(&aliases, &repo);
                if is_dismissed(&dismissed, PARENT, &home, r.issue.number, &canon, number) {
                    continue;
                }
                let k = node_key(&canon, number);
                if missing_refs.contains(&k) {
                    let disp = disp_issue_ref(&home, &canon, number);
                    let msg = format!("Unresolved parent reference {disp} (issue not found)");
                    record_unresolved_ref(
                        &mut r.warnings,
                        &mut r.unresolved_blockers,
                        RefRole::Parent,
                        disp,
                        Some(msg),
                    );
                    continue;
                }
                let tgt = lookup_target(&canon, number);
                match &r.parent {
                    None => {
                        r.issue.parent = Some(tgt.to.clone());
                        r.parent = Some(tgt);
                    }
                    Some(existing) if node_key(&existing.to.repo, existing.to.number) == k => {}
                    Some(_) => {
                        if !r.extra_parents.iter().any(|p| node_key(&p.to.repo, p.to.number) == k) {
                            r.extra_parents.push(tgt);
                        }
                    }
                }
            }

            // Merge tasklist sub-issues
            let mut seen_subs: HashSet<String> =
                r.subs.iter().map(|s| node_key(&canonicalize_repo(&aliases, &s.to.repo), s.to.number)).collect();
            for (repo, number) in res.subs {
                let canon = canonicalize_repo(&aliases, &repo);
                if is_dismissed(&dismissed, PARENT, &canon, number, &home, r.issue.number) {
                    continue;
                }
                let k = node_key(&canon, number);
                if missing_refs.contains(&k) {
                    let disp = disp_issue_ref(&home, &canon, number);
                    let msg = format!("Unresolved sub-issue reference {disp} (issue not found)");
                    record_unresolved_ref(
                        &mut r.warnings,
                        &mut r.unresolved_blockers,
                        RefRole::SubIssue,
                        disp,
                        Some(msg),
                    );
                    continue;
                }
                if seen_subs.insert(k.clone()) {
                    r.subs.push(lookup_target(&canon, number));
                }
                let parent_rank = u8::from(r.state == Some("closed"));
                sub_parent_fill
                    .entry(k)
                    .and_modify(|cur| {
                        if (parent_rank, me_ref.repo.to_ascii_lowercase(), me_ref.number)
                            < (cur.0, cur.1.repo.to_ascii_lowercase(), cur.1.number)
                        {
                            *cur = (parent_rank, me_ref.clone());
                        }
                    })
                    .or_insert_with(|| (parent_rank, me_ref.clone()));
            }

            r.unresolved_blockers.sort_by_key(|u| u.to_ascii_lowercase());
            r.warnings.sort_by(|a, b| {
                warn_kind_rank(a.kind).cmp(&warn_kind_rank(b.kind)).then_with(|| a.message.cmp(&b.message))
            });
            r.issue.key =
                compute_skip_key(&r.labels, &r.blockers, r.more_blockers, &r.unresolved_blockers, &r.pr_stack);
        }

        // Also seed `sub_parent_fill` from open unlabelled epics in `symbolic_pool` so an open
        // epic always outranks a closed active ticket consistently in both `wf.flow()` and graph.
        for r in &symbolic_pool {
            if r.state == Some("closed") {
                continue;
            }
            let me_ref = IssueRef {
                repo: r.issue.repo.clone(),
                number: r.issue.number,
                label: r.issue.label.clone(),
                url: r.issue.url.clone(),
                title: Some(r.issue.title.clone()),
            };
            for sref in &r.body_parsed.sub_issues {
                if let BodyRef::Issue { repo, number } = sref {
                    let canon = canonicalize_repo(&aliases, repo);
                    if is_dismissed(&dismissed, PARENT, &canon, *number, &r.issue.repo, r.issue.number) {
                        continue;
                    }
                    let k = node_key(&canon, *number);
                    sub_parent_fill
                        .entry(k)
                        .and_modify(|cur| {
                            if (0u8, me_ref.repo.to_ascii_lowercase(), me_ref.number)
                                < (cur.0, cur.1.repo.to_ascii_lowercase(), cur.1.number)
                            {
                                *cur = (0u8, me_ref.clone());
                            }
                        })
                        .or_insert_with(|| (0u8, me_ref.clone()));
                }
            }
        }

        // Propagate parent ref onto child reads that only had a parent via an epic's tasklist.
        for r in reads.reads.iter_mut().chain(extra.iter_mut()) {
            if r.issue.parent.is_none()
                && let Some((_, p)) = sub_parent_fill.get(&node_key(&r.issue.repo, r.issue.number))
            {
                r.issue.parent = Some(p.clone());
            }
        }

        Ok(())
    }

    fn collect_active_source_links_for(
        &self,
        capacity_repos: &CoveredRepos,
        aliases: &std::collections::HashMap<String, String>,
    ) -> Result<(Vec<ActivePartLink>, Vec<ActiveBranchLink>)> {
        let resolve_link_issue = |issue: Option<&str>,
                                  parent: &str,
                                  label: &str,
                                  project: Option<&str>,
                                  live: Option<&Value>|
         -> Option<(String, u64)> {
            if let Some(raw) = issue
                && let Some(parsed) = crate::board::parse_github_issue_only(raw)
                && let Some((owner, repo, number)) = parsed.github_parts()
            {
                return Some((canonicalize_repo(aliases, &format!("{owner}/{repo}")), number));
            }
            if parent == BOARD {
                let repo = live.map(|l| self.place(project, l).0).and_then(|v| v.as_str().map(String::from));
                let t = Ticket {
                    label: label.to_string(),
                    thread: None,
                    link: None,
                    repo,
                    project: project.map(String::from),
                    issue: issue.map(String::from),
                    node: None,
                    status: String::new(),
                    paused: false,
                    binding: None,
                };
                return ticket_repo_canonical(capacity_repos, aliases, &t);
            }
            None
        };
        let part_scope = |parent_issue: Option<&str>, parent: &str| -> Option<String> {
            if let Some(raw) = parent_issue
                && let Some(parsed) = crate::board::parse_github_issue_only(raw)
                && let Some((owner, repo, num)) = parsed.github_parts()
            {
                let canon = canonicalize_repo(aliases, &format!("{owner}/{repo}"));
                return Some(format!("issue:{}", node_key(&canon, num)));
            }
            if parent != BOARD {
                return Some(format!("parent:{parent}"));
            }
            None
        };

        let mut active_parts = Vec::new();
        let mut active_branches = Vec::new();
        let mut seen_threads = HashSet::new();
        let mut push_branch_links =
            |issue: (String, u64), project: Option<&str>, stored_pr: Option<(&str, u64)>, live: Option<&Value>| {
                let branch = live
                    .and_then(|v| v["branch"].as_str().or_else(|| v["pr"]["headBranch"].as_str()))
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let worktree_path =
                    live.and_then(|v| v["worktreePath"].as_str()).filter(|s| !s.is_empty()).map(PathBuf::from);
                let mut pr_pairs: Vec<(Option<String>, Option<u64>)> = Vec::new();
                if let Some((repo, num)) = stored_pr {
                    pr_pairs.push((Some(repo.to_string()), Some(num)));
                }
                if let Some(live_pr) = live.map(|v| &v["pr"])
                    && let Some(num) = live_pr["number"].as_u64()
                {
                    let prepo = live_pr["repository"].as_str().map(String::from);
                    if !pr_pairs.iter().any(|(_, n)| *n == Some(num)) {
                        pr_pairs.push((prepo, Some(num)));
                    }
                }
                if pr_pairs.is_empty() && (branch.is_some() || worktree_path.is_some()) {
                    let repo_hint = live
                        .and_then(|l| self.place(project, l).0.as_str().map(String::from))
                        .or_else(|| Some(issue.0.clone()));
                    active_branches.push(ActiveBranchLink {
                        repo: repo_hint,
                        pr_number: None,
                        branch,
                        worktree_path,
                        issue,
                    });
                } else {
                    for (repo, pr_number) in pr_pairs {
                        active_branches.push(ActiveBranchLink {
                            repo: repo.or_else(|| Some(issue.0.clone())),
                            pr_number,
                            branch: branch.clone(),
                            worktree_path: worktree_path.clone(),
                            issue: issue.clone(),
                        });
                    }
                }
            };

        for ln in self.store.links_open()? {
            seen_threads.insert(ln.child.clone());
            let live = self.live_of(&ln.child);
            let Some(issue) = resolve_link_issue(
                ln.identity.issue.as_deref(),
                &ln.parent,
                &ln.label,
                ln.project.as_deref(),
                live.as_ref(),
            ) else {
                continue;
            };
            if let Some(part_raw) = ln.identity.part.as_deref()
                && let Some((n, total)) = flow_git::parse_part(part_raw)
                && let Some(scope) = part_scope(ln.identity.parent_issue.as_deref(), &ln.parent)
            {
                active_parts.push(ActivePartLink { scope, part_num: n, part_total: total, issue: issue.clone() });
            }
            push_branch_links(
                issue,
                ln.project.as_deref(),
                ln.pr.as_ref().map(|p| (p.repo.as_str(), p.number)),
                live.as_ref(),
            );
        }

        for p in self.store.pending_all()? {
            if let Some(t) = p.thread.as_deref()
                && !seen_threads.insert(t.to_string())
            {
                continue;
            }
            let live = p.thread.as_deref().and_then(|t| self.live_of(t));
            let Some(issue) = resolve_link_issue(
                p.identity.issue.as_deref(),
                &p.parent,
                &p.label,
                p.project.as_deref(),
                live.as_ref(),
            ) else {
                continue;
            };
            if let Some(part_raw) = p.identity.part.as_deref()
                && let Some((n, total)) = flow_git::parse_part(part_raw)
                && let Some(scope) = part_scope(p.identity.parent_issue.as_deref(), &p.parent)
            {
                active_parts.push(ActivePartLink { scope, part_num: n, part_total: total, issue: issue.clone() });
            }
            push_branch_links(issue, p.project.as_deref(), None, live.as_ref());
        }
        Ok((active_parts, active_branches))
    }

    async fn resolve_source_control(
        &self,
        reads: &mut Reads,
        extra: &mut [Read],
        closed: &HashSet<String>,
        opts: SourceControlOpts,
        dismissed_rows: &[crate::store::DismissedEdgeRow],
    ) -> Result<SourceControlEdges> {
        let aliases = reads.aliases.clone();
        let mut parent_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut add_parent = |child: String, parent: String| {
            let entry = parent_of.entry(child).or_default();
            if !entry.contains(&parent) {
                entry.push(parent);
            }
        };
        let mut closed_issues: HashSet<String> = closed.clone();
        let mut known_refs = BTreeMap::new();
        for r in reads.reads.iter().chain(extra.iter()) {
            seed_known_issue(&mut known_refs, r);
            let me_key = node_key(&r.issue.repo, r.issue.number);
            if r.state == Some("closed") {
                closed_issues.insert(me_key.clone());
            }
            if let Some(p) = &r.parent {
                add_parent(me_key.clone(), node_key(&canonicalize_repo(&aliases, &p.to.repo), p.to.number));
            }
            for p in &r.extra_parents {
                add_parent(me_key.clone(), node_key(&canonicalize_repo(&aliases, &p.to.repo), p.to.number));
            }
            for s in &r.subs {
                add_parent(node_key(&canonicalize_repo(&aliases, &s.to.repo), s.to.number), me_key.clone());
            }
        }

        let with_tree = opts.with_file_conflicts || opts.with_code_deps;
        let mut checkouts: Vec<(String, Option<&str>, Vec<&PathBuf>)> = Vec::new();
        for (raw_repo, roots) in &reads.workspaces {
            let canon = canonicalize_repo(&aliases, raw_repo);
            if !reads.covered.contains(&canon) {
                continue;
            }
            let rkey = canon.to_ascii_lowercase();
            match checkouts.iter_mut().find(|(k, _, _)| *k == rkey) {
                Some((_, _, all)) => all.extend(roots),
                None => {
                    let gh_default = reads.open_prs.get(&rkey).and_then(|rp| rp.default_branch.as_deref());
                    checkouts.push((rkey, gh_default, roots.iter().collect()));
                }
            }
        }
        let inspections: Vec<_> = checkouts
            .into_iter()
            .map(|(rkey, gh_default, roots)| async move {
                for root in roots {
                    if let Some(info) = flow_git::inspect_local_repo(root, gh_default, with_tree).await {
                        return Some((rkey, info));
                    }
                }
                None
            })
            .collect();
        let found: Vec<Option<(String, LocalRepoInfo)>> =
            stream::iter(inspections).buffer_unordered(LOCAL_REPO_CONCURRENCY).collect().await;
        let local_repos: BTreeMap<String, LocalRepoInfo> = found.into_iter().flatten().collect();

        let capacity_repos = reads.capacity_repos();
        let (active_parts, active_branches) = self.collect_active_source_links_for(&capacity_repos, &reads.aliases)?;
        let active_links = format!("{:?}", (&active_parts, &active_branches));
        let open_issues: Vec<IssueFileInput<'_>> = reads
            .reads
            .iter()
            .chain(extra.iter())
            .filter(|r| r.state != Some("closed") && !closed_issues.contains(&node_key(&r.issue.repo, r.issue.number)))
            .map(|r| IssueFileInput {
                repo: &r.issue.repo,
                number: r.issue.number,
                touches: &r.body_touches,
                body: &r.body_text,
            })
            .collect();

        let analysis = flow_git::analyze_source_control(SourceControlInput {
            content_diffs: &self.flow_content_diffs,
            aliases: &aliases,
            parent_of: &parent_of,
            closed_issues: &closed_issues,
            open_prs: &reads.open_prs,
            local_repos: &local_repos,
            active_parts: &active_parts,
            active_branches: &active_branches,
            open_issues: &open_issues,
            include_file_conflicts: opts.with_file_conflicts,
            include_code_deps: opts.with_code_deps,
        })
        .await;

        // Batch-verify any prStack endpoints not already known (e.g. unlabelled issues or branch-inferred numbers).
        let mut asks_map: BTreeMap<String, (String, u64)> = BTreeMap::new();
        for e in &analysis.pr_stacks {
            for (repo, number) in [&e.from, &e.to] {
                let k = node_key(repo, *number);
                if !known_refs.contains_key(&k) && *number > 0 && *number <= i32::MAX as u64 {
                    asks_map.entry(k).or_insert_with(|| (repo.clone(), *number));
                }
            }
        }
        let mut missing_refs: HashSet<String> = HashSet::new();
        let asks: Vec<(String, u64)> = asks_map.into_values().collect();
        for chunk in asks.chunks(50) {
            let (query, vars) = refs_query(chunk);
            let resp = self.github.graphql(&query, vars).await?;
            if !resp["data"].is_object() {
                bail!(
                    "wf.flow: reading PR-referenced issues failed: {}",
                    errors(&resp).unwrap_or_else(|| "no data".into())
                );
            }
            for (i, (query_repo, number)) in chunk.iter().enumerate() {
                let t = &resp["data"][format!("t{i}")];
                let actual = t["nameWithOwner"].as_str().filter(|s| s.contains('/'));
                if let Some(actual) = actual {
                    self.record_github_repo_alias(query_repo, actual);
                }
                let final_repo = actual.unwrap_or(query_repo);
                let issue = &t["issue"];
                if issue.is_object() {
                    let target = referenced_issue(final_repo, *number, issue);
                    known_refs.insert(node_key(final_repo, *number), target.clone());
                    if !final_repo.eq_ignore_ascii_case(query_repo) {
                        known_refs.insert(node_key(query_repo, *number), target);
                    }
                } else {
                    missing_refs.insert(node_key(query_repo, *number));
                    missing_refs.insert(node_key(final_repo, *number));
                }
            }
        }
        reads.aliases = self.repo_aliases_snapshot();
        let aliases = &reads.aliases;

        // Check merge state for local-only ancestry base branches (e.g. a squash-merged PR whose local worktree remains).
        let mut branch_asks_map: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
        for e in &analysis.pr_stacks {
            if e.base_pr.is_some() {
                continue;
            }
            let Some(branch) = e.base_branch.as_deref() else { continue };
            let to_repo = canonicalize_repo(aliases, &e.to.0);
            let kt = node_key(&to_repo, e.to.1);
            if missing_refs.contains(&kt)
                || closed_issues.contains(&kt)
                || known_refs.get(&kt).is_some_and(|t| t.state == Some("closed"))
            {
                continue;
            }
            let base_repo = canonicalize_repo(aliases, e.base_repo.as_deref().unwrap_or(&to_repo));
            let key = (base_repo.to_ascii_lowercase(), branch.to_string());
            branch_asks_map.entry(key).or_insert_with(|| (base_repo, branch.to_string()));
        }
        let mut merged_branches: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        let branch_asks: Vec<(String, String)> = branch_asks_map.into_values().collect();
        for chunk in branch_asks.chunks(50) {
            let (query, vars) = branch_merged_query(chunk);
            let resp = self.github.graphql(&query, vars).await?;
            if !resp["data"].is_object() {
                bail!(
                    "wf.flow: checking merged status for stacked branches failed: {}",
                    errors(&resp).unwrap_or_else(|| "no data".into())
                );
            }
            for (i, (repo, branch)) in chunk.iter().enumerate() {
                let mut oids = Vec::new();
                for node in resp["data"][format!("b{i}")]["pullRequests"]["nodes"].as_array().into_iter().flatten() {
                    if node["isCrossRepository"].as_bool().unwrap_or(false) {
                        continue;
                    }
                    if let Some(oid) = node["headRefOid"].as_str().filter(|s| !s.is_empty()) {
                        oids.push(oid.to_string());
                    }
                }
                if !oids.is_empty() {
                    merged_branches.insert((repo.to_ascii_lowercase(), branch.clone()), oids);
                }
            }
        }

        let mut pr_stacks = Vec::new();
        for mut e in analysis.pr_stacks {
            e.from.0 = canonicalize_repo(aliases, &e.from.0);
            e.to.0 = canonicalize_repo(aliases, &e.to.0);
            let kf = node_key(&e.from.0, e.from.1);
            let kt = node_key(&e.to.0, e.to.1);
            if kf == kt || missing_refs.contains(&kf) || missing_refs.contains(&kt) {
                continue;
            }
            // Local-only worktree or part: n/N bases stop holding once the base issue closes or a same-repo merged PR covers the local base commit.
            if e.base_pr.is_none() {
                if closed_issues.contains(&kt) || known_refs.get(&kt).is_some_and(|t| t.state == Some("closed")) {
                    continue;
                }
                if let Some(branch) = e.base_branch.as_deref() {
                    let base_repo = canonicalize_repo(aliases, e.base_repo.as_deref().unwrap_or(&e.to.0));
                    let rkey = base_repo.to_ascii_lowercase();
                    if let (Some(merged_oids), Some(l), Some(local_oid)) = (
                        merged_branches.get(&(rkey.clone(), branch.to_string())),
                        local_repos.get(&rkey),
                        e.base_oid.as_deref(),
                    ) {
                        let mut covered = false;
                        for merged_oid in merged_oids {
                            if flow_git::is_local_branch_covered_by_merged_commit(&l.root, local_oid, merged_oid).await
                            {
                                covered = true;
                                break;
                            }
                        }
                        if covered {
                            continue;
                        }
                    }
                }
            }
            pr_stacks.push(e);
        }
        // Run ancestry transitive reduction only after endpoint verification and merged-base filtering.
        let pr_stacks = flow_git::reduce_ancestry_stacks(pr_stacks);

        // Attach active prStack holds onto each dependent Read.
        let mut by_from: BTreeMap<String, Vec<PrStackBlock>> = BTreeMap::new();
        for e in &pr_stacks {
            let kf = node_key(&e.from.0, e.from.1);
            let kt = node_key(&e.to.0, e.to.1);
            let iref = known_refs.get(&kt).map(|t| &t.to);
            let block = PrStackBlock {
                repo: iref.map_or_else(|| e.to.0.clone(), |r| r.repo.clone()),
                number: e.to.1,
                label: iref.map_or_else(|| label_of(&e.to.0, e.to.1), |r| r.label.clone()),
                url: iref.map_or_else(|| format!("https://github.com/{}/issues/{}", e.to.0, e.to.1), |r| r.url.clone()),
                branch: e.branch.clone(),
                base_branch: e.base_branch.clone(),
                pr: e.pr,
                base_pr: e.base_pr,
                part: e.part.clone(),
            };
            let list = by_from.entry(kf).or_default();
            if !list.iter().any(|b| b.number == block.number && b.repo.eq_ignore_ascii_case(&block.repo)) {
                list.push(block);
            }
        }
        for r in reads.reads.iter_mut().chain(extra.iter_mut()) {
            let k = node_key(&r.issue.repo, r.issue.number);
            if let Some(mut blocks) = by_from.remove(&k) {
                blocks.sort_by(|a, b| {
                    a.repo.to_ascii_lowercase().cmp(&b.repo.to_ascii_lowercase()).then(a.number.cmp(&b.number))
                });
                r.pr_stack = blocks;
                r.issue.key =
                    compute_skip_key(&r.labels, &r.blockers, r.more_blockers, &r.unresolved_blockers, &r.pr_stack);
            }
        }

        let dismissed = dismissed_edge_set_from(dismissed_rows, aliases);
        let file_conflicts: Vec<FileConflictEdge> = analysis
            .file_conflicts
            .into_iter()
            .filter(|e| {
                let fr = canonicalize_repo(aliases, &e.from.0);
                let tr = canonicalize_repo(aliases, &e.to.0);
                !is_dismissed(&dismissed, FILE_CONFLICT, &fr, e.from.1, &tr, e.to.1)
            })
            .collect();
        let code_deps: Vec<CodeDepEdge> = analysis
            .code_deps
            .into_iter()
            .filter(|e| {
                let fr = canonicalize_repo(aliases, &e.from.0);
                let tr = canonicalize_repo(aliases, &e.to.0);
                !is_dismissed(&dismissed, CODE_DEP, &fr, e.from.1, &tr, e.to.1)
            })
            .collect();

        let mut open_pr_candidates: BTreeMap<String, Vec<CandidateOpenPr>> = BTreeMap::new();
        for r in reads.reads.iter().chain(extra.iter()) {
            let ikey = node_key(&r.issue.repo, r.issue.number);
            let list = open_pr_candidates.entry(ikey).or_default();
            for pr in &r.issue_open_prs {
                let canon = canonicalize_repo(aliases, &pr.repo);
                merge_candidate_open_pr(list, CandidateOpenPr { repo: canon, ..pr.clone() });
            }
        }
        for repo_prs in reads.open_prs.values() {
            for pr in &repo_prs.prs {
                let cand = candidate_from_open_pr(pr, aliases);
                for (ir, inum) in flow_git::resolve_pr_hold_issues(pr, aliases) {
                    let ikey = node_key(&ir, inum);
                    merge_candidate_open_pr(open_pr_candidates.entry(ikey).or_default(), cand.clone());
                }
            }
        }
        open_pr_candidates.retain(|_, list| !list.is_empty());
        for list in open_pr_candidates.values_mut() {
            list.sort_by(|a, b| {
                a.repo.to_ascii_lowercase().cmp(&b.repo.to_ascii_lowercase()).then(a.number.cmp(&b.number))
            });
        }

        Ok(SourceControlEdges::new(SourceControlEdgesParts {
            pr_stacks,
            file_conflicts,
            code_deps,
            open_pr_candidates,
            known_refs,
            static_issue_paths: analysis.static_issue_paths,
            local_repos,
            parent_of,
            active_links,
        }))
    }

    fn short_name_unique(&self, repo: &str) -> bool {
        let short = |r: &str| r.rsplit_once('/').map_or(r, |(_, n)| n).to_ascii_lowercase();
        let cfg = self.config();
        let flow = cfg.flow.as_ref();
        let mut known: Vec<String> = flow.and_then(|f| f.repos.clone()).unwrap_or_default();
        known.extend(flow.map(|f| f.include_repos.clone()).unwrap_or_default());
        let projects = self.known_projects.lock().unwrap_or_else(|e| e.into_inner());
        known.extend(projects.values().filter_map(|v| v["repo"].as_str().map(String::from)));
        drop(projects);
        known.extend(self.repo_confirmed.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
        known.extend(self.unchecked_github_repos());
        !known.iter().any(|r| !r.eq_ignore_ascii_case(repo) && short(r) == short(repo))
    }

    pub(crate) fn epic_ticket_threads(
        &self,
        renames: &std::collections::HashMap<String, String>,
        repo: &str,
        number: u64,
    ) -> Result<Vec<(String, Option<crate::store::Stamp>)>> {
        let live = canonicalize_repo(renames, repo);
        let full = format!("{live}#{number}");
        let mut forms = vec![repo.to_string(), live.clone()];
        forms.extend(renames.keys().filter(|old| canonicalize_repo(renames, old).eq_ignore_ascii_case(&live)).cloned());
        let renamed = |i: &str| {
            crate::board::parse_github_issue_only(i)
                .and_then(|p| {
                    p.github_parts().map(|(o, r, n)| format!("{}#{n}", canonicalize_repo(renames, &format!("{o}/{r}"))))
                })
                .is_some_and(|k| k.eq_ignore_ascii_case(&full))
        };
        let ours = |t: &Ticket| match t.issue.as_deref() {
            Some(i) => i.eq_ignore_ascii_case(&full) || renamed(i),
            None => forms.iter().any(|r| self.labels_issue(renames, &t.label, t.repo.as_deref(), r, number)),
        };
        Ok(self.open_tickets()?.into_iter().filter(ours).filter_map(|t| Some((t.thread?, t.binding))).collect())
    }

    pub(crate) fn labels_issue(
        &self,
        aliases: &std::collections::HashMap<String, String>,
        label: &str,
        ticket_repo: Option<&str>,
        repo: &str,
        number: u64,
    ) -> bool {
        let full = format!("{repo}#{number}");
        match ticket_repo {
            Some(r) if canonicalize_repo(aliases, r).eq_ignore_ascii_case(&canonicalize_repo(aliases, repo)) => {
                [full, label_of(repo, number), format!("{r}#{number}"), label_of(r, number)]
                    .iter()
                    .any(|l| label.eq_ignore_ascii_case(l))
            }
            Some(_) => label.eq_ignore_ascii_case(&full),
            None => {
                label.eq_ignore_ascii_case(&full)
                    || (label.eq_ignore_ascii_case(&label_of(repo, number)) && self.short_name_unique(repo))
            }
        }
    }

    fn note_ticket_nodes(
        &self,
        tickets: &[Ticket],
        reads: &[Read],
        aliases: &std::collections::HashMap<String, String>,
    ) {
        let key = |repo: &str, n: u64| node_key(&canonicalize_repo(aliases, repo), n);
        let read_nodes: std::collections::HashMap<String, &str> =
            reads.iter().filter_map(|r| Some((key(&r.issue.repo, r.issue.number), r.issue.node.as_deref()?))).collect();
        let mut saved = false;
        for t in tickets.iter().filter(|t| t.node.is_none()) {
            let (Some(thread), Some(issue)) = (t.thread.as_deref(), t.issue.as_deref()) else { continue };
            let Some((owner, repo, n)) = crate::board::parse_github_issue_only(issue).and_then(|i| {
                let (o, r, n) = i.github_parts()?;
                Some((o.to_string(), r.to_string(), n))
            }) else {
                continue;
            };
            if let Some(node) = read_nodes.get(&key(&format!("{owner}/{repo}"), n)) {
                saved |= self.save_ticket_node(thread, issue, node);
            }
        }
        if saved {
            self.changed();
        }
    }

    fn open_tickets(&self) -> Result<Vec<Ticket>> {
        self.open_tickets_but(&[])
    }

    fn open_tickets_but(&self, except: &[u64]) -> Result<Vec<Ticket>> {
        let mut out = self.stored_tickets()?;
        let held: Vec<(String, Option<String>)> =
            out.iter().filter_map(|t| Some((t.issue.clone()?, t.node.clone()))).collect();
        let holds = |c: &Claimed, (issue, node): &(String, Option<String>)| {
            self.same_issue_slug(issue, &c.issue)
                && !node.as_deref().zip(c.node.as_deref()).is_some_and(|(a, b)| a != b)
        };
        out.extend(self.claimed_launches(except).into_iter().filter(|c| !held.iter().any(|h| holds(c, h))).map(
            |Claimed { label, issue, node, .. }| Ticket {
                label,
                thread: None,
                link: None,
                repo: issue.rsplit_once('#').map(|(r, _)| r.to_string()),
                project: None,
                issue: Some(issue),
                node,
                status: "launching".to_string(),
                paused: false,
                binding: None,
            },
        ));
        Ok(out)
    }

    fn stored_tickets(&self) -> Result<Vec<Ticket>> {
        let links = self.store.children(BOARD, true)?;
        Ok(self.stored_tickets_in(links, self.store.pending_all()?))
    }

    fn stored_tickets_in(&self, links: Vec<crate::store::Link>, pending: Vec<crate::store::Pending>) -> Vec<Ticket> {
        let mut out: Vec<Ticket> = links
            .into_iter()
            .filter(|l| l.parent == BOARD && !l.closed)
            .map(|l| {
                let stamp = l.stamp();
                let live = self.live_of(&l.child);
                let link = l.link.clone().or_else(|| live.as_ref()?["link"].as_str().map(String::from));
                let project =
                    l.project.clone().or_else(|| live.as_ref().and_then(|v| v["project"].as_str().map(String::from)));
                let v = self.node_view_in(&l, &crate::flow_run::RunWatch::default());
                let repo = v["repo"].as_str().map(String::from);
                let status = v["status"].as_str().unwrap_or("unknown").to_string();
                let paused = l.paused_at.is_some();
                Ticket {
                    label: l.label,
                    thread: Some(l.child),
                    link,
                    repo,
                    project,
                    issue: l.identity.issue,
                    node: l.identity.issue_node,
                    status,
                    paused,
                    binding: Some(stamp),
                }
            })
            .collect();
        let seen: HashSet<String> = out.iter().map(|t| t.label.to_ascii_lowercase()).collect();
        out.extend(
            pending.into_iter().filter(|p| p.parent == BOARD && !seen.contains(&p.label.to_ascii_lowercase())).map(
                |p| {
                    let live = p.thread.as_deref().and_then(|t| self.live_of(t));
                    let status = if p.thread.is_none() { "launching" } else { chip(live.as_ref()) };
                    let project = p
                        .project
                        .clone()
                        .or_else(|| live.as_ref().and_then(|v| v["project"].as_str().map(String::from)));
                    let repo =
                        self.place(project.as_deref(), &live.unwrap_or(Value::Null)).0.as_str().map(String::from);
                    Ticket {
                        label: p.label,
                        thread: p.thread,
                        link: p.link,
                        repo,
                        project,
                        issue: p.identity.issue,
                        node: p.identity.issue_node,
                        status: status.to_string(),
                        paused: false,
                        binding: None,
                    }
                },
            ),
        );
        out
    }

    async fn flow_repo_page(
        &self,
        repo: &str,
        connection: &str,
        query: &str,
        variables: Value,
    ) -> std::result::Result<Value, RepoReadError> {
        let bound = variables.get("repoId").is_some();
        let mut resp = self.github.graphql(query, variables).await.map_err(RepoReadError::Fatal)?;
        if bound {
            let node = &resp["data"]["repository"];
            if !node.is_object() {
                let cause = errors(&resp).unwrap_or_else(|| "no repository node".into());
                return Err(RepoReadError::Fatal(anyhow!("wf.flow: cannot verify repository {repo}: {cause}")));
            }
            check_repo_name(repo, node)?;
        }
        if let Some(e) = errors(&resp) {
            return Err(RepoReadError::Graphql(anyhow!("wf.flow: reading {repo}'s {connection} failed: {e}")));
        }
        resp.pointer_mut("/data/repository")
            .filter(|r| r.is_object())
            .map(Value::take)
            .ok_or_else(|| RepoReadError::Graphql(anyhow!("wf.flow: GitHub returned no repository {repo}")))
    }

    async fn read_siblings(
        &self,
        repo: &str,
        reads: &Reads,
        filter: IssueFilter<'_>,
    ) -> std::result::Result<(String, Vec<Read>), RepoReadError> {
        let canonical = if reads.open_prs.contains_key(&repo.to_ascii_lowercase()) {
            repo.to_string()
        } else {
            canonicalize_repo(&reads.aliases, repo)
        };
        let source = reads.open_prs.get(&canonical.to_ascii_lowercase());
        let requested = source.map_or(repo, |r| r.requested.as_str());
        crate::github::paged_repo(requested, async {
            let (query, vars) = if let Some(source) = source {
                (filter.tail(), json!({"repoId": source.repo_id, "after": null}))
            } else {
                let mut vars = repo_vars(repo)?;
                let query = match filter {
                    IssueFilter::Closed => FLOW_CLOSED_ISSUES,
                    IssueFilter::Open(_) => {
                        vars["withPrs"] = json!(false);
                        vars["withPrFiles"] = json!(false);
                        FLOW_OPEN_ISSUES
                    }
                };
                (query, vars)
            };
            let expected = if source.is_some() { canonical.as_str() } else { repo };
            let first = self.flow_repo_page(expected, filter.connection(), query, vars).await?;
            let out = self.issue_pages(repo, &first, filter).await?;
            Ok((first["nameWithOwner"].as_str().unwrap_or(repo).to_string(), out))
        })
        .await
    }

    async fn issue_pages(
        &self,
        repo: &str,
        first: &Value,
        filter: IssueFilter<'_>,
    ) -> std::result::Result<Vec<Read>, RepoReadError> {
        let full = first["nameWithOwner"].as_str().unwrap_or(repo);
        let first_repo_id = first["id"].as_str().filter(|s| !s.is_empty());
        let mut seen_cursors = HashSet::new();
        let mut out = Vec::new();
        let mut r = first;
        let mut next;
        loop {
            for n in r["issues"]["nodes"].as_array().into_iter().flatten() {
                let mut read = parse_node(full, n).map_err(RepoReadError::Graphql)?;
                if !matches!(filter, IssueFilter::Closed) {
                    let (open_prs, tails) = parse_issue_open_prs_with_tails(full, n).map_err(RepoReadError::Graphql)?;
                    read.issue_open_prs = open_prs;
                    if tails.has_more() {
                        self.read_issue_pr_ref_tails(
                            full,
                            read.issue.number,
                            first_repo_id,
                            read.issue.node.as_deref(),
                            false,
                            tails,
                            &mut read.issue_open_prs,
                        )
                        .await
                        .map_err(|e| match e {
                            IssueOpenPrReadError::TargetChanged { why, .. } => RepoReadError::Graphql(anyhow!("{why}")),
                            IssueOpenPrReadError::Retryable(err) => RepoReadError::Graphql(err),
                        })?;
                    }
                }
                out.push(read);
            }
            let page = &r["issues"]["pageInfo"];
            let Some(after) = page["endCursor"].as_str().filter(|_| page["hasNextPage"] == true) else {
                return Ok(out);
            };
            if !seen_cursors.insert(after.to_string()) {
                return Err(RepoReadError::Graphql(anyhow!(
                    "wf.flow: GitHub repeated page cursor {after:?} while reading {repo}'s {}",
                    filter.connection()
                )));
            }
            let mut vars = json!({"repoId": flow_repo_id(repo, first)?, "after": after});
            filter.add_label(&mut vars);
            next = self.flow_repo_page(full, filter.connection(), filter.tail(), vars).await?;
            r = &next;
        }
    }

    async fn open_pr_pages(
        &self,
        repo: &str,
        first: &Value,
        with_pr_files: bool,
        cached: bool,
    ) -> std::result::Result<RepoPrs, RepoReadError> {
        self.open_pr_pages_with_tail(repo, first, with_pr_files, cached, FLOW_OPEN_PRS_TAIL).await
    }

    async fn open_pr_pages_with_tail(
        &self,
        repo: &str,
        first: &Value,
        with_pr_files: bool,
        cached: bool,
        tail_query: &str,
    ) -> std::result::Result<RepoPrs, RepoReadError> {
        let full = first["nameWithOwner"].as_str().unwrap_or(repo);
        let default_branch = first["defaultBranchRef"]["name"].as_str().map(String::from);
        let mut seen_cursors = HashSet::new();
        let mut prs = Vec::new();
        let mut r = first;
        let mut next;
        loop {
            for p in r["pullRequests"]["nodes"].as_array().into_iter().flatten() {
                if let Some(pr) = flow_git::parse_open_pr(full, p) {
                    prs.push(pr);
                }
            }
            let Some(after) = next_page_cursor(&r["pullRequests"], "pullRequests").map_err(RepoReadError::Graphql)?
            else {
                break;
            };
            if !seen_cursors.insert(after.clone()) {
                return Err(RepoReadError::Graphql(anyhow!(
                    "wf.flow: GitHub repeated PR page cursor {after:?} while reading {repo}"
                )));
            }
            let vars = json!({"repoId": flow_repo_id(repo, first)?, "after": after, "withPrFiles": with_pr_files});
            next = self.flow_repo_page(full, "pull requests", tail_query, vars).await?;
            r = &next;
        }
        if with_pr_files {
            self.read_pr_files(full, &mut prs, cached).await?;
        }
        Ok(RepoPrs {
            requested: repo.to_string(),
            repo_id: flow_repo_id(repo, first)?.to_string(),
            default_branch,
            prs,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn read_issue_pr_ref_tails(
        &self,
        repo: &str,
        number: u64,
        expected_repo_id: Option<&str>,
        expected_issue_id: Option<&str>,
        check_open: bool,
        tails: IssuePrRefTails,
        out: &mut Vec<CandidateOpenPr>,
    ) -> std::result::Result<(), IssueOpenPrReadError> {
        let (owner, name) = repo
            .split_once('/')
            .ok_or_else(|| IssueOpenPrReadError::Retryable(anyhow!("flow: {repo:?} is not owner/name")))?;
        let verify_identity =
            |repo_node: &Value, issue: &Value, actual: &str| -> std::result::Result<(), IssueOpenPrReadError> {
                if let Some(want_repo) = expected_repo_id {
                    let got_repo = repo_node["id"].as_str().filter(|s| !s.is_empty());
                    if got_repo != Some(want_repo) {
                        return Err(IssueOpenPrReadError::TargetChanged {
                            why: format!("{repo}#{number}'s repository changed during open-PR read"),
                            node_moved: true,
                        });
                    }
                }
                if let Some(want_issue) = expected_issue_id {
                    let got_issue = issue["id"].as_str().filter(|s| !s.is_empty());
                    if got_issue != Some(want_issue) {
                        return Err(IssueOpenPrReadError::TargetChanged {
                            why: format!("{actual}#{number} now points at another issue"),
                            node_moved: true,
                        });
                    }
                }
                if check_open && issue["state"] == "CLOSED" {
                    return Err(IssueOpenPrReadError::TargetChanged {
                        why: format!("{actual}#{number} was confirmed closed on GitHub"),
                        node_moved: false,
                    });
                }
                Ok(())
            };
        if let Some(mut after) = tails.closed_by_cursor {
            let mut seen = HashSet::new();
            seen.insert(after.clone());
            loop {
                let resp = self
                    .github
                    .graphql(
                        FLOW_ISSUE_CLOSED_BY_PRS_TAIL,
                        json!({"owner": owner, "name": name, "number": number, "after": after}),
                    )
                    .await
                    .map_err(IssueOpenPrReadError::Retryable)?;
                if let Some(e) = errors(&resp) {
                    return Err(IssueOpenPrReadError::Retryable(anyhow!(
                        "wf.flow: reading {repo}#{number}'s closing pull requests failed: {e}"
                    )));
                }
                let repo_node = &resp["data"]["repository"];
                if !repo_node.is_object() {
                    return Err(IssueOpenPrReadError::Retryable(anyhow!(
                        "wf.flow: GitHub returned no repository {repo}"
                    )));
                }
                let actual = repo_node["nameWithOwner"].as_str().filter(|s| s.contains('/')).unwrap_or(repo);
                let issue = &repo_node["issue"];
                if !issue.is_object() {
                    return Err(IssueOpenPrReadError::Retryable(anyhow!(
                        "wf.flow: GitHub returned no issue {actual}#{number}"
                    )));
                }
                verify_identity(repo_node, issue, actual)?;
                let conn = &issue["closedByPullRequestsReferences"];
                let cursor = next_page_cursor(conn, "closedByPullRequestsReferences")
                    .map_err(IssueOpenPrReadError::Retryable)?;
                for p in conn["nodes"].as_array().into_iter().flatten() {
                    if let Some(cand) = parse_issue_open_pr_node(actual, p) {
                        merge_candidate_open_pr(out, cand);
                    }
                }
                match cursor {
                    Some(cursor) => {
                        if !seen.insert(cursor.clone()) {
                            return Err(IssueOpenPrReadError::Retryable(anyhow!(
                                "wf.flow: GitHub repeated closing-PR cursor {cursor:?} on {actual}#{number}"
                            )));
                        }
                        after = cursor;
                    }
                    None => break,
                }
            }
        }
        if let Some(mut after) = tails.cross_ref_cursor {
            let mut seen = HashSet::new();
            seen.insert(after.clone());
            loop {
                let resp = self
                    .github
                    .graphql(
                        FLOW_ISSUE_CROSS_REFS_TAIL,
                        json!({"owner": owner, "name": name, "number": number, "after": after}),
                    )
                    .await
                    .map_err(IssueOpenPrReadError::Retryable)?;
                if let Some(e) = errors(&resp) {
                    return Err(IssueOpenPrReadError::Retryable(anyhow!(
                        "wf.flow: reading {repo}#{number}'s cross-referenced pull requests failed: {e}"
                    )));
                }
                let repo_node = &resp["data"]["repository"];
                if !repo_node.is_object() {
                    return Err(IssueOpenPrReadError::Retryable(anyhow!(
                        "wf.flow: GitHub returned no repository {repo}"
                    )));
                }
                let actual = repo_node["nameWithOwner"].as_str().filter(|s| s.contains('/')).unwrap_or(repo);
                let issue = &repo_node["issue"];
                if !issue.is_object() {
                    return Err(IssueOpenPrReadError::Retryable(anyhow!(
                        "wf.flow: GitHub returned no issue {actual}#{number}"
                    )));
                }
                verify_identity(repo_node, issue, actual)?;
                let conn = &issue["timelineItems"];
                let cursor = next_page_cursor(conn, "timelineItems").map_err(IssueOpenPrReadError::Retryable)?;
                for item in conn["nodes"].as_array().into_iter().flatten() {
                    if let Some(cand) = parse_issue_open_pr_node(actual, &item["source"]) {
                        merge_candidate_open_pr(out, cand);
                    }
                }
                match cursor {
                    Some(cursor) => {
                        if !seen.insert(cursor.clone()) {
                            return Err(IssueOpenPrReadError::Retryable(anyhow!(
                                "wf.flow: GitHub repeated timeline cursor {cursor:?} on {actual}#{number}"
                            )));
                        }
                        after = cursor;
                    }
                    None => break,
                }
            }
        }
        Ok(())
    }

    async fn read_pr_files(
        &self,
        repo: &str,
        prs: &mut [OpenPr],
        cached: bool,
    ) -> std::result::Result<(), RepoReadError> {
        let paged: Vec<u64> = prs.iter().filter(|p| p.files_next_cursor.is_some()).map(|p| p.number).collect();
        for pr in prs.iter_mut().filter(|p| p.files_next_cursor.is_some()) {
            if cached && let Some(files) = self.flow_pr_files.hit(repo, pr, self.clock.now()) {
                pr.files = files;
                pr.files_next_cursor = None;
                continue;
            }
            let first = pr.files.len();
            if self.read_pr_files_tail(repo, pr).await? {
                self.flow_pr_files.keep(repo, pr, first, self.clock.now());
            }
        }
        self.flow_pr_files.retain(repo, &paged, self.clock.now());
        Ok(())
    }

    async fn read_pr_files_tail(&self, repo: &str, pr: &mut OpenPr) -> std::result::Result<bool, RepoReadError> {
        let Some(mut after) = pr.files_next_cursor.take() else {
            return Ok(false);
        };
        if pr.id.is_empty() {
            return Err(RepoReadError::Graphql(anyhow!("wf.flow: no node ID for {repo}#{}", pr.number)));
        }
        let mut seen_cursors: HashSet<String> = HashSet::new();
        seen_cursors.insert(after.clone());
        let mut whole = true;
        loop {
            let resp = self
                .github
                .graphql(FLOW_PR_FILES, json!({"id": pr.id, "after": after}))
                .await
                .map_err(RepoReadError::Fatal)?;
            let node = &resp["data"]["node"];
            if node.is_object() {
                check_repo_name(repo, &node["repository"])?;
            }
            if let Some(e) = errors(&resp) {
                return Err(RepoReadError::Graphql(anyhow!(
                    "wf.flow: reading {repo}#{}'s pull request files failed: {e}",
                    pr.number
                )));
            }
            if node["files"].is_null() {
                return Err(RepoReadError::Graphql(anyhow!(
                    "wf.flow: GitHub returned no files for {repo}#{}",
                    pr.number
                )));
            }
            let files = &node["files"];
            whole &= node["headRefOid"] == pr.head_ref_oid.as_str()
                && node["baseRefOid"] == pr.base_ref_oid.as_str()
                && files["nodes"].as_array().is_some_and(|ns| ns.iter().all(|n| n["path"].is_string()));
            for f in files["nodes"].as_array().into_iter().flatten() {
                if let Some(raw) = f["path"].as_str()
                    && let Some(norm) = flow_git::clean_exact_repo_path(raw)
                    && !pr.files.iter().any(|x| x == &norm)
                {
                    pr.files.push(norm);
                }
            }
            let page = &files["pageInfo"];
            match page["endCursor"].as_str() {
                Some(c) if page["hasNextPage"] == true => {
                    if !seen_cursors.insert(c.to_string()) {
                        return Err(RepoReadError::Graphql(anyhow!(
                            "wf.flow: GitHub repeated PR file cursor {c:?} while reading {repo}#{}",
                            pr.number
                        )));
                    }
                    after = c.to_string();
                }
                _ => return Ok(whole && page["hasNextPage"] == false),
            }
        }
    }

    async fn read_repo_open_prs(&self, repo: &str, with_pr_files: bool) -> Result<RepoPrs> {
        self.read_repo_open_prs_with_query(repo, with_pr_files, FLOW_OPEN_PRS, FLOW_OPEN_PRS_TAIL).await
    }

    async fn read_repo_open_prs_for_reserve(&self, repo: &str) -> Result<RepoPrs> {
        self.read_repo_open_prs_with_query(repo, false, FLOW_RESERVE_OPEN_PRS, FLOW_RESERVE_OPEN_PRS_TAIL).await
    }

    async fn read_repo_open_prs_with_query(
        &self,
        repo: &str,
        with_pr_files: bool,
        query: &str,
        tail_query: &str,
    ) -> Result<RepoPrs> {
        crate::github::paged_repo(repo, async {
            let mut vars = repo_vars(repo)?;
            vars["withPrFiles"] = json!(with_pr_files);
            let first = self.flow_repo_page(repo, "pull requests", query, vars).await?;
            self.open_pr_pages_with_tail(repo, &first, with_pr_files, false, tail_query).await
        })
        .await
        .map_err(|e| match e {
            RepoReadError::Fatal(err) | RepoReadError::Graphql(err) => err,
        })
    }

    async fn read_repo(
        &self,
        repo: &str,
        label: Option<&str>,
        with_pr_files: bool,
    ) -> std::result::Result<(String, Vec<Read>, RepoPrs), RepoReadError> {
        crate::github::paged_repo(repo, async {
            let mut vars = repo_vars(repo)?;
            vars["withPrs"] = json!(true);
            vars["withPrFiles"] = json!(with_pr_files);
            let filter = IssueFilter::Open(label);
            filter.add_label(&mut vars);
            let query = if label.is_some() { FLOW_ISSUES } else { FLOW_OPEN_ISSUES };
            let first = self.flow_repo_page(repo, "issues", query, vars).await?;
            let out = self.issue_pages(repo, &first, filter).await?;
            let prs = self.open_pr_pages(repo, &first, with_pr_files, true).await?;
            Ok((first["nameWithOwner"].as_str().unwrap_or(repo).to_string(), out, prs))
        })
        .await
    }

    /// The repositories the board watches: flow's `repos`, else those of T3's projects, with
    /// `includeRepos` added and `excludeRepos` taken out.
    pub(crate) async fn watched_repos(&self) -> Result<Vec<String>> {
        let cfg = self.config().flow.clone();
        Ok(self.resolve_repos(cfg.as_ref()).await?.repos.into_iter().map(|r| r.repo).collect())
    }

    async fn resolve_repos(&self, cfg: Option<&FlowConfig>) -> Result<ResolvedRepos> {
        let mut resolved = match cfg.and_then(|c| c.repos.as_ref()) {
            Some(explicit) => {
                let workspaces = self.discover_github_repos().await.map(|d| d.workspaces).unwrap_or_default();
                ResolvedRepos {
                    repos: explicit
                        .iter()
                        .map(|r| ResolvedRepo { repo: r.clone(), explicit: true, project_ids: Vec::new() })
                        .collect(),
                    unavailable_projects: Vec::new(),
                    workspaces,
                }
            }
            None => {
                let discovered = self.discover_github_repos().await?;
                ResolvedRepos {
                    repos: discovered
                        .repos
                        .into_iter()
                        .map(|(repo, project_ids)| ResolvedRepo { repo, explicit: false, project_ids })
                        .collect(),
                    unavailable_projects: discovered.unavailable_projects,
                    workspaces: discovered.workspaces,
                }
            }
        };
        if let Some(cfg) = cfg {
            for repo in &cfg.include_repos {
                if let Some(slot) = resolved.repos.iter_mut().find(|r| r.repo.eq_ignore_ascii_case(repo)) {
                    slot.explicit = true;
                } else {
                    resolved.repos.push(ResolvedRepo { repo: repo.clone(), explicit: true, project_ids: Vec::new() });
                }
            }
            if !cfg.exclude_repos.is_empty() {
                resolved.repos.retain(|r| !cfg.exclude_repos.iter().any(|ex| ex.eq_ignore_ascii_case(&r.repo)));
            }
        }
        Ok(resolved)
    }

    async fn flow_reads(&self, cfg: Option<&FlowConfig>, all_open: bool, scope: Option<&ReadScope>) -> Result<Reads> {
        let with_pr_files = all_open || cfg.is_some_and(|c| c.serialize_file_conflicts);
        let label = (!all_open)
            .then(|| {
                cfg.and_then(|c| c.opt_in.as_ref())
                    .and_then(|o| o.label.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .flatten();
        let is_excluded =
            |name: &str| cfg.is_some_and(|c| c.exclude_repos.iter().any(|ex| ex.eq_ignore_ascii_case(name)));
        let ResolvedRepos { repos, unavailable_projects, workspaces } = self.resolve_repos(cfg).await?;
        let has_unavailable_discovery = !unavailable_projects.is_empty();
        let mut reads = Vec::new();
        let mut seen_issues: HashSet<String> = HashSet::new();
        let mut covered = CoveredRepos::default();
        let mut unreadable = CoveredRepos::default();
        let mut unreadable_projects: HashSet<String> = unavailable_projects.into_iter().collect();
        let mut open_prs: BTreeMap<String, RepoPrs> = BTreeMap::new();
        let mut names_by_id = HashMap::new();
        let mut aliases = self.repo_aliases_snapshot();
        let revisions = self.repo_revisions.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut ids_by_name = HashMap::new();
        let mut cache_reads = Vec::new();
        let mut first_discovered_err: Option<anyhow::Error> = None;
        let scope = scope.filter(|s| {
            let found = repos.iter().any(|r| self.same_github_repo(&r.repo, s.epic_repo()));
            if !found {
                tracing::info!("flow: {} is outside flow.repos, so its preview reads every repo", s.epic_repo());
            }
            found
        });
        let (mut todo, mut rest): (Vec<ResolvedRepo>, Vec<ResolvedRepo>) = match scope {
            Some(s) => {
                let seeds = s.seeds();
                repos.into_iter().partition(|r| seeds.iter().any(|w| self.same_github_repo(&r.repo, w)))
            }
            None => (repos, Vec::new()),
        };
        while !todo.is_empty() {
            let batch: Vec<_> = std::mem::take(&mut todo)
                .into_iter()
                .map(|r| {
                    let cached = scope.filter(|_| all_open).and_then(|s| self.repo_read_cached(&r.repo, s));
                    async move {
                        let read = match cached {
                            Some(hit) => Ok((hit, None)),
                            None => self
                                .read_repo(&r.repo, label, with_pr_files)
                                .await
                                .map(|fresh| (fresh, Some(self.clock.now()))),
                        };
                        (r, read)
                    }
                })
                .collect();
            let mut fetched = stream::iter(batch).buffered(REPO_READ_CONCURRENCY);
            while let Some((ResolvedRepo { repo, explicit, project_ids }, read)) = fetched.next().await {
                match read {
                    Ok(((full, rs, repo_prs), read_at)) => {
                        let full_key = full.to_ascii_lowercase();
                        let id = &repo_prs.repo_id;
                        if let Some(name) = names_by_id.insert(id.clone(), full.clone())
                            && !name.eq_ignore_ascii_case(&full)
                        {
                            bail!("wf.flow: GitHub returned conflicting repository names {name} and {full}");
                        }
                        for slug in [&repo, &full] {
                            if let Some(previous) = ids_by_name.insert(slug.to_ascii_lowercase(), id.clone())
                                && previous != *id
                            {
                                bail!("wf.flow: GitHub returned conflicting repository IDs for {slug}");
                            }
                        }
                        aliases.remove(&full_key);
                        if !repo.eq_ignore_ascii_case(&full) {
                            aliases.insert(repo.to_ascii_lowercase(), full.clone());
                        }
                        if is_excluded(&full) || open_prs.contains_key(&full_key) {
                            continue;
                        }
                        if all_open && let Some(at) = read_at {
                            cache_reads.push(RepoRead::new(at, &full, &rs, &repo_prs));
                        }
                        for r in rs {
                            if seen_issues.insert(node_key(&r.issue.repo, r.issue.number)) {
                                reads.push(r);
                            }
                        }
                        covered.insert(full);
                        open_prs.insert(full_key, repo_prs);
                    }
                    Err(RepoReadError::Fatal(e)) => return Err(e),
                    Err(RepoReadError::Graphql(e)) if explicit => return Err(e),
                    Err(RepoReadError::Graphql(e)) => {
                        tracing::warn!("flow: skipping discovered repo {repo}: {e:#}");
                        unreadable.insert(repo.clone());
                        let canonical = canonicalize_repo(&aliases, &repo);
                        if !canonical.eq_ignore_ascii_case(&repo) {
                            unreadable.insert(canonical);
                        }
                        unreadable_projects.extend(project_ids);
                        if first_discovered_err.is_none() {
                            first_discovered_err = Some(e);
                        }
                    }
                }
            }
            if let Some(s) = scope {
                let want = s.wanted(&reads, &aliases);
                (todo, rest) = std::mem::take(&mut rest)
                    .into_iter()
                    .partition(|r| want.contains(&canonicalize_repo(&aliases, &r.repo).to_ascii_lowercase()));
            }
        }
        if !rest.is_empty() {
            let skipped: Vec<&str> = rest.iter().map(|r| r.repo.as_str()).collect();
            tracing::debug!("flow: the epic preview left out {}", skipped.join(", "));
        }
        if open_prs.is_empty()
            && let Some(e) = first_discovered_err
        {
            return Err(e);
        }
        self.publish_repo_reads(&revisions, &ids_by_name, &names_by_id, cache_reads)?;
        Ok(Reads {
            reads,
            covered,
            unreadable,
            unreadable_projects,
            has_unavailable_discovery,
            aliases,
            open_prs,
            workspaces,
            ticketed: Ticketed::default(),
        })
    }

    async fn ticket_reads(&self, r: &Reads, tickets: &[Ticket], full: bool) -> Result<TicketReads> {
        let aliases = self.repo_aliases_snapshot();
        let open: HashSet<String> = r.reads.iter().map(|x| node_key(&x.issue.repo, x.issue.number)).collect();
        let mut asks: Vec<(String, (String, u64))> = Vec::new();
        let mut seen_asks: HashSet<String> = HashSet::new();
        for t in tickets {
            let Some((raw_repo, number)) = ticket_repo(&r.covered, t) else { continue };
            let canon_repo = canonicalize_repo(&aliases, &raw_repo);
            let canon_key = node_key(&canon_repo, number);
            if open.contains(&canon_key) {
                continue;
            }
            let unreadable = r.unreadable.contains(&raw_repo) || r.unreadable.contains(&canon_repo);
            let query_repo = if r.covered.contains(&canon_repo) {
                canon_repo.clone()
            } else if full || (t.issue.is_some() && !unreadable) {
                raw_repo.clone()
            } else {
                continue;
            };
            let ask_key = node_key(&query_repo, number);
            if seen_asks.insert(ask_key) {
                asks.push((raw_repo, (query_repo, number)));
            }
        }
        let mut closed = HashSet::new();
        let mut missing = HashSet::new();
        let mut pull_requests = HashSet::new();
        let mut reads = Vec::new();
        for chunk in asks.chunks(50) {
            let issues: Vec<(String, u64)> = chunk.iter().map(|(_, i)| i.clone()).collect();
            let (query, vars) = tickets_query(&issues, if full { TicketFields::Full } else { TicketFields::OptIn });
            let resp = self.github.graphql(&query, vars).await?;
            if !resp["data"].is_object() {
                bail!(
                    "wf.flow: reading the running tickets' issues failed: {}",
                    errors(&resp).unwrap_or_else(|| "no data".into())
                );
            }
            if let Some(errs) = resp["errors"].as_array() {
                missing.extend(errs.iter().filter_map(|e| missing_ticket(&resp, e, &issues)));
            }
            for (i, (raw_repo, (query_repo, number))) in chunk.iter().enumerate() {
                let t = &resp["data"][format!("t{i}")];
                let actual = t["nameWithOwner"].as_str().filter(|s| s.contains('/'));
                if let Some(actual) = actual {
                    self.record_github_repo_alias(raw_repo, actual);
                    if !query_repo.eq_ignore_ascii_case(raw_repo) {
                        self.record_github_repo_alias(query_repo, actual);
                    }
                }
                let final_repo = actual.unwrap_or(query_repo);
                if t["kind"]["__typename"] == "PullRequest" {
                    pull_requests.insert(node_key(final_repo, *number));
                }
                let issue = &t["issue"];
                if issue["state"] == "CLOSED" {
                    closed.insert(node_key(final_repo, *number));
                }
                if issue.is_object() {
                    if full {
                        reads.push(parse_node(final_repo, issue)?);
                    } else {
                        let mut parsed = parse_node(final_repo, issue)?;
                        parsed.body_parsed.blockers.clear();
                        parsed.body_parsed.parents.clear();
                        reads.push(parsed);
                    }
                }
            }
        }
        Ok(TicketReads { closed, missing, pull_requests, extra: reads })
    }

    pub async fn flow(&self, with_graph: bool) -> Result<Value> {
        let mut view = self.flow_view_inner(with_graph, false, None, None, Fresh::Join, None).await?.view;
        self.explain_flow(&mut view)?;
        Ok(serde_json::to_value(view)?)
    }

    pub(crate) async fn flow_view(&self, with_graph: bool) -> Result<FlowView> {
        Ok(self.flow_view_inner(with_graph, false, None, None, Fresh::New, None).await?.view)
    }

    pub(crate) async fn flow_view_at(&self, fresh: Fresh) -> Result<(FlowView, String, Option<u64>, u64)> {
        let built = self.flow_view_inner(true, false, None, None, fresh, None).await?;
        Ok((built.view, built.at, built.writes, built.scan))
    }

    pub(crate) async fn flow_view_on(
        &self,
        links: &[crate::store::Link],
        pending: &[crate::store::Pending],
    ) -> Result<FlowView> {
        let tickets = self.stored_tickets_in(links.to_vec(), pending.to_vec());
        Ok(self.flow_view_inner(true, false, None, None, Fresh::Cached, Some(tickets)).await?.view)
    }

    pub(crate) async fn flow_triage_snapshot(&self) -> Result<TriageSnapshot> {
        let built = self.flow_view_inner(true, true, None, None, Fresh::Join, None).await?;
        built.triage.ok_or_else(|| anyhow!("flow graph unavailable"))
    }

    pub(crate) async fn flow_run_views(
        &self,
        target: &RunTarget,
        scope: Option<&ReadScope>,
        fresh: Fresh,
    ) -> Result<(FlowView, RunViews)> {
        let built = self.flow_view_inner(true, false, Some(target), scope, fresh, None).await?;
        let run = built.run.ok_or_else(|| anyhow!("the flow is off: the config sets no flow.maxTickets"))?;
        Ok((built.view, run))
    }

    async fn flow_view_inner(
        &self,
        with_graph: bool,
        capture_triage: bool,
        target: Option<&RunTarget>,
        scope: Option<&ReadScope>,
        fresh: Fresh,
        on: Option<Vec<Ticket>>,
    ) -> Result<Built> {
        let mut config = self.config();
        let mut cfg = config.flow.clone();
        let queue_enabled = cfg.as_ref().is_some_and(FlowConfig::queue_enabled);
        if !queue_enabled && !with_graph {
            return Ok(Built {
                view: self.flow_off_view(),
                triage: None,
                run: None,
                at: self.now(),
                scan: 0,
                writes: None,
            });
        }
        let shared = match scope {
            None if with_graph => self.flow_scan_shared(fresh).await?,
            Some(s) if with_graph && !s.is_uncached() => match self.flow_scan_shared(Fresh::Reuse).await {
                Ok(shared) => shared.filter(|(scan, ..)| s.holds_epic_in(&scan.raw)),
                Err(e) => {
                    tracing::debug!("flow: the shared scan failed, so the epic preview reads its own repos: {e:#}");
                    None
                }
            },
            _ => None,
        };
        let (scan, tickets) = match shared {
            Some((scan, tickets, used)) => {
                config = used;
                cfg = config.flow.clone();
                (scan, on.unwrap_or(tickets))
            }
            None => {
                let (tickets, claimed) = match on {
                    Some(tickets) => (tickets, None),
                    None => (self.stored_tickets()?, Some(self.open_tickets()?)),
                };
                let asked = claimed.as_ref().unwrap_or(&tickets);
                (std::sync::Arc::new(self.flow_scan(cfg.as_ref(), with_graph, scope, asked).await?), tickets)
            }
        };
        let aliases = &scan.reads.aliases;
        let covered = &scan.reads.covered;
        let (closed, sc) = (&scan.closed, &scan.sc);
        let tickets = placed_by_node(tickets, scan.all.iter().map(|r| &r.issue));
        let bodies = if capture_triage {
            scan.all
                .iter()
                .filter(|r| r.state != Some("closed") && covered.contains(&r.issue.repo))
                .map(|r| (node_key(&r.issue.repo, r.issue.number), r.body_text.clone()))
                .collect()
        } else {
            BTreeMap::new()
        };
        let reads = scan.reads.clone();
        let again = target.is_some().then(|| reads.clone());
        let planning = match cfg.as_ref().filter(|c| c.queue_enabled()) {
            Some(c) if !self.claimed_launches(&[]).is_empty() => {
                let live = placed_by_node(self.open_tickets()?, scan.all.iter().map(|r| &r.issue));
                Some(Box::new(self.flow_build(&config, c, reads.clone(), live, closed, sc, Build::Read)?))
            }
            _ => None,
        };
        let mut view = match cfg.as_ref().filter(|c| c.queue_enabled()) {
            Some(c) => self.flow_build(&config, c, reads, tickets.clone(), closed, sc, Build::Read)?,
            None => self.flow_off_view(),
        };
        if let Some(plan) = planning.as_deref() {
            crate::map_run::map_rows_from(&mut view, plan);
        }
        view.planning = planning;
        let at = scan.at.clone();
        if !with_graph {
            return Ok(Built { view, triage: None, run: None, at, scan: scan.id, writes: scan.writes });
        }
        let mut lists: BTreeMap<String, &'static str> = BTreeMap::new();
        for (name, list) in [("queue", &view.queue), ("skipped", &view.skipped)] {
            lists.extend(list.iter().map(|i| (node_key(&i.repo, i.number), name)));
        }
        lists.extend(view.blocked.iter().map(|b| (node_key(&b.issue.repo, b.issue.number), "blocked")));
        let mut g = graph(
            GraphInputs {
                covered,
                aliases,
                tickets: &tickets,
                lists: &lists,
                sc,
                opt_in: cfg.as_ref().and_then(|c| c.opt_in.as_ref()),
            },
            scan.all.clone(),
        );
        g.dismissed_edges = dismissed_edges_for_graph_from(&scan.dismissed, &g, covered, aliases);
        let triage = if capture_triage {
            let mut repo_trees: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for repo in &covered.all {
                if let Some(local) = sc.local_repos.get(&repo.to_ascii_lowercase()) {
                    let mut files: Vec<String> = local.tree_files.iter().cloned().collect();
                    files.sort();
                    if !files.is_empty() {
                        repo_trees.insert(repo.clone(), files);
                    }
                }
            }
            Some(TriageSnapshot { covered_repos: covered.all.clone(), graph: g.clone(), bodies, repo_trees })
        } else {
            None
        };
        let run = match (target, again, cfg.as_ref().filter(|c| c.queue_enabled())) {
            (Some(target), Some(reads), Some(c)) => {
                let (members, pre) = crate::flow_run::target_members(&g, target)?;
                let keys: HashSet<String> = members.iter().map(|m| m.key()).collect();
                let epic = matches!(target, RunTarget::Epic { .. });
                let forced =
                    self.flow_build(&config, c, reads, tickets, closed, sc, Build::Forced { keys: &keys, epic })?;
                let conflicts = c.serialize_file_conflicts.then(|| sc.conflict_adj());
                Some(RunViews { members, pre, forced, conflicts })
            }
            _ => None,
        };
        view.graph = Some(g);
        Ok(Built { view, triage, run, at, scan: scan.id, writes: scan.writes })
    }

    fn flow_off_view(&self) -> FlowView {
        FlowView {
            enabled: false,
            launch: None,
            max_tickets: 0,
            max_tickets_total: self.config().max_tickets_total,
            active: 0,
            free: 0,
            running: Vec::new(),
            queue: Vec::new(),
            blocked: Vec::new(),
            skipped: Vec::new(),
            runs: Vec::new(),
            parent_held: HashMap::new(),
            held_blockers: Vec::new(),
            stalled: HashMap::new(),
            conflicts: None,
            planning: None,
            capacity: None,
            graph: None,
            rollups: Default::default(),
        }
    }

    fn collect_owned_ticket_prs(
        &self,
        tickets: &[Ticket],
        capacity_repos: &CoveredRepos,
        aliases: &HashMap<String, String>,
    ) -> Result<OwnedTicketPrs> {
        let mut board_tickets: HashMap<String, (String, String, Option<String>)> = HashMap::new();
        for t in tickets {
            let Some(thread) = t.thread.as_deref() else { continue };
            let Some((tr, tn)) = ticket_repo_canonical(capacity_repos, aliases, t) else { continue };
            board_tickets.insert(thread.to_string(), (node_key(&tr, tn), tr, t.node.clone()));
        }
        if board_tickets.is_empty() {
            return Ok(OwnedTicketPrs::default());
        }
        let open_links = self.store.links_open()?;
        let pending = self.store.pending_all()?;
        let forges = self.config().forges.clone();
        let link_by_child: HashMap<&str, &crate::store::Link> =
            open_links.iter().map(|ln| (ln.child.as_str(), ln)).collect();
        let root_ticket = |start: &str| -> Option<&(String, String, Option<String>)> {
            let mut cur = start;
            for _ in 0..16 {
                if let Some(found) = board_tickets.get(cur) {
                    return Some(found);
                }
                let parent = link_by_child.get(cur)?.parent.as_str();
                if parent == BOARD {
                    return None;
                }
                cur = parent;
            }
            None
        };
        let mut by_ticket: HashMap<(String, Option<String>), OwnedPrEntry> = HashMap::new();
        let record = |by_ticket: &mut HashMap<(String, Option<String>), OwnedPrEntry>,
                      ticket_key: &str,
                      ticket_node: &Option<String>,
                      repo_hint: Option<String>,
                      stored_pr: Option<&crate::store::LinkPr>,
                      live: Option<&Value>| {
            let entry = by_ticket
                .entry((ticket_key.to_string(), ticket_node.clone()))
                .or_insert_with(|| OwnedPrEntry { ticket_node: ticket_node.clone(), ..OwnedPrEntry::default() });
            if let Some(p) = stored_pr {
                entry.prs.insert((canonicalize_repo(aliases, &p.repo).to_ascii_lowercase(), p.number));
                for (fr, fn_) in &p.followups {
                    entry.prs.insert((canonicalize_repo(aliases, fr).to_ascii_lowercase(), *fn_));
                }
            }
            if let Some(live) = live {
                if let Some(num) = live["pr"]["number"].as_u64() {
                    let prepo =
                        live["pr"]["repository"].as_str().filter(|s| !s.is_empty()).map(String::from).or_else(|| {
                            live["pr"]["url"]
                                .as_str()
                                .and_then(|u| crate::reconcile::change_refs(u, &forges).into_iter().next())
                                .map(|r| r.key())
                        });
                    if let Some(prepo) = prepo {
                        entry.prs.insert((canonicalize_repo(aliases, &prepo).to_ascii_lowercase(), num));
                    }
                }
                let urls = live["prs"].as_array().into_iter().flatten().chain([&live["pr"]["url"]]);
                for r in urls.filter_map(Value::as_str).flat_map(|u| crate::reconcile::change_refs(u, &forges)) {
                    entry.prs.insert((canonicalize_repo(aliases, &r.key()).to_ascii_lowercase(), r.number));
                }
                if let Some(branch) =
                    live["branch"].as_str().or_else(|| live["pr"]["headBranch"].as_str()).filter(|s| !s.is_empty())
                    && let Some(repo) = repo_hint
                {
                    entry.branches.insert((canonicalize_repo(aliases, &repo).to_ascii_lowercase(), branch.to_string()));
                }
            }
        };
        let child_matches_ticket = |raw_issue: Option<&str>, ticket_key: &str| -> bool {
            let Some(raw) = raw_issue else {
                return true;
            };
            let Some(parsed) = crate::board::parse_github_issue_only(raw) else {
                return false;
            };
            let Some((owner, repo, number)) = parsed.github_parts() else {
                return false;
            };
            let canon = canonicalize_repo(aliases, &format!("{owner}/{repo}"));
            node_key(&canon, number) == ticket_key
        };
        for ln in &open_links {
            let Some((ticket_key, ticket_repo, ticket_node)) = root_ticket(&ln.child) else {
                continue;
            };
            if ln.parent != BOARD && !child_matches_ticket(ln.identity.issue.as_deref(), ticket_key) {
                continue;
            }
            let live = self.live_of(&ln.child);
            let repo_hint = live
                .as_ref()
                .and_then(|l| self.place(ln.project.as_deref(), l).0.as_str().map(String::from))
                .or_else(|| Some(ticket_repo.clone()));
            record(&mut by_ticket, ticket_key, ticket_node, repo_hint, ln.pr.as_ref(), live.as_ref());
        }
        for p in &pending {
            let owner = if p.parent == BOARD {
                p.thread.as_deref().and_then(|t| board_tickets.get(t))
            } else {
                root_ticket(&p.parent)
            };
            let Some((ticket_key, ticket_repo, ticket_node)) = owner else {
                continue;
            };
            if p.parent != BOARD && !child_matches_ticket(p.identity.issue.as_deref(), ticket_key) {
                continue;
            }
            let live = p.thread.as_deref().and_then(|t| self.live_of(t));
            let repo_hint = live
                .as_ref()
                .and_then(|l| self.place(p.project.as_deref(), l).0.as_str().map(String::from))
                .or_else(|| Some(ticket_repo.clone()));
            record(&mut by_ticket, ticket_key, ticket_node, repo_hint, None, live.as_ref());
        }
        let mut by_issue: HashMap<String, Vec<OwnedPrEntry>> = HashMap::new();
        for ((issue_key, _), entry) in by_ticket {
            if !entry.prs.is_empty() || !entry.branches.is_empty() {
                by_issue.entry(issue_key).or_default().push(entry);
            }
        }
        Ok(OwnedTicketPrs { by_issue })
    }

    async fn read_issue_open_prs(
        &self,
        repo: &str,
        number: u64,
        expected_repo_id: Option<&str>,
        expected_issue_id: Option<&str>,
    ) -> std::result::Result<IssueLivePrs, IssueOpenPrReadError> {
        let (owner, name) = repo
            .split_once('/')
            .ok_or_else(|| IssueOpenPrReadError::Retryable(anyhow!("flow: {repo:?} is not owner/name")))?;
        let resp = self
            .github
            .graphql(FLOW_ISSUE_OPEN_PRS, json!({"owner": owner, "name": name, "number": number}))
            .await
            .map_err(IssueOpenPrReadError::Retryable)?;
        if let Some(e) = errors(&resp) {
            return Err(IssueOpenPrReadError::Retryable(anyhow!(
                "wf.flow: reading {repo}#{number}'s open pull requests failed: {e}"
            )));
        }
        let repo_node = &resp["data"]["repository"];
        if !repo_node.is_object() {
            return Err(IssueOpenPrReadError::Retryable(anyhow!("wf.flow: GitHub returned no repository {repo}")));
        }
        let actual = repo_node["nameWithOwner"].as_str().filter(|s| s.contains('/')).unwrap_or(repo);
        let got_repo_id = repo_node["id"].as_str().filter(|s| !s.is_empty());
        if let Some(want_repo) = expected_repo_id
            && got_repo_id != Some(want_repo)
        {
            return Err(IssueOpenPrReadError::TargetChanged {
                why: format!("{repo}#{number}'s repository changed"),
                node_moved: true,
            });
        }
        if !actual.eq_ignore_ascii_case(repo) {
            self.record_github_repo_alias(repo, actual);
        }
        let issue = &repo_node["issue"];
        if !issue.is_object() {
            return Err(IssueOpenPrReadError::Retryable(anyhow!(
                "wf.flow: GitHub returned no issue {actual}#{number}"
            )));
        }
        let got_issue_id = issue["id"].as_str().filter(|s| !s.is_empty());
        if let Some(want_issue) = expected_issue_id
            && got_issue_id != Some(want_issue)
        {
            return Err(IssueOpenPrReadError::TargetChanged {
                why: format!("{actual}#{number} now points at another issue"),
                node_moved: true,
            });
        }
        let closed = issue["state"] == "CLOSED";
        let (mut open_prs, tails) =
            parse_issue_open_prs_with_tails(actual, issue).map_err(IssueOpenPrReadError::Retryable)?;
        if tails.has_more() {
            self.read_issue_pr_ref_tails(
                actual,
                number,
                expected_repo_id.or(got_repo_id),
                expected_issue_id.or(got_issue_id),
                true,
                tails,
                &mut open_prs,
            )
            .await?;
        }
        Ok(IssueLivePrs { closed, open_prs })
    }

    fn invalidate_flow_cache(&self, repo: &str) {
        self.flow_scans.clear();
        let mut cache = self.flow_repo_reads.lock().unwrap_or_else(|e| e.into_inner());
        cache.remove(&repo.to_ascii_lowercase());
    }

    pub(crate) async fn fetch_live_open_prs_for_reservation(
        &self,
        repo: &str,
        number: u64,
        expected_repo_id: Option<&str>,
        expected_issue_node: Option<&str>,
    ) -> std::result::Result<LiveOpenPrSnapshot, OpenPrReserveBlock> {
        let aliases = self.repo_aliases_snapshot();
        let cand_repo = canonicalize_repo(&aliases, repo);
        let repo_prs = match self.read_repo_open_prs_for_reserve(&cand_repo).await {
            Ok(prs) => prs,
            Err(e) => return Err(OpenPrReserveBlock::Retryable(format!("live open PR check failed: {e:#}"))),
        };
        if let Some(want_repo) = expected_repo_id
            && repo_prs.repo_id != want_repo
        {
            self.invalidate_flow_cache(&cand_repo);
            return Err(OpenPrReserveBlock::TargetChanged {
                why: format!("{repo}#{number}'s repository changed"),
                node_moved: true,
            });
        }
        let pinned_repo_id = expected_repo_id.or((!repo_prs.repo_id.is_empty()).then_some(repo_prs.repo_id.as_str()));
        let issue_live = match self.read_issue_open_prs(&cand_repo, number, pinned_repo_id, expected_issue_node).await {
            Ok(res) => res,
            Err(IssueOpenPrReadError::TargetChanged { why, node_moved }) => {
                self.invalidate_flow_cache(&cand_repo);
                return Err(OpenPrReserveBlock::TargetChanged { why, node_moved });
            }
            Err(IssueOpenPrReadError::Retryable(e)) => {
                return Err(OpenPrReserveBlock::Retryable(format!("live open PR check failed: {e:#}")));
            }
        };
        let aliases = self.repo_aliases_snapshot();
        let cand_repo = canonicalize_repo(&aliases, &cand_repo);
        if issue_live.closed {
            self.invalidate_flow_cache(&cand_repo);
            return Err(OpenPrReserveBlock::TargetChanged {
                why: format!("{cand_repo}#{number} was confirmed closed on GitHub"),
                node_moved: false,
            });
        }
        Ok(LiveOpenPrSnapshot { cand_repo, number, issue_prs: issue_live.open_prs, repo_prs })
    }

    pub(crate) fn evaluate_live_open_prs_locked(
        &self,
        snap: LiveOpenPrSnapshot,
        node: Option<&str>,
        except_claim: Option<u64>,
        allow_open_prs: &[String],
    ) -> Result<Option<String>> {
        let aliases = self.repo_aliases_snapshot();
        let cand_repo = canonicalize_repo(&aliases, &snap.cand_repo);
        let except: Vec<u64> = except_claim.into_iter().collect();
        let open = self.open_tickets_but(&except)?;
        let mut covered = CoveredRepos::default();
        covered.insert(cand_repo.clone());
        let owned = self.collect_owned_ticket_prs(&open, &covered, &aliases)?;
        let allowed: HashSet<(String, u64)> = allow_open_prs
            .iter()
            .filter_map(|raw| {
                let raw = raw.trim();
                let (r, n) = raw.rsplit_once('#')?;
                let num = n.parse::<u64>().ok()?;
                let r = r.trim();
                let repo = if r.is_empty() { cand_repo.clone() } else { canonicalize_repo(&aliases, r) };
                Some((repo.to_ascii_lowercase(), num))
            })
            .collect();
        let blocking_prs: Vec<OpenPrBlock> = collect_live_blocking_open_prs(
            &cand_repo,
            snap.number,
            node,
            snap.issue_prs,
            &snap.repo_prs,
            &owned,
            &aliases,
        )
        .into_iter()
        .filter(|pr| !allowed.contains(&(canonicalize_repo(&aliases, &pr.repo).to_ascii_lowercase(), pr.number)))
        .collect();
        if !blocking_prs.is_empty() {
            self.invalidate_flow_cache(&cand_repo);
            return Ok(Some(format_open_pr_launch_block(&cand_repo, &blocking_prs)));
        }
        Ok(None)
    }

    pub(crate) async fn check_flow_open_prs_at_reservation(
        &self,
        repo: &str,
        number: u64,
        expected_repo_id: Option<&str>,
        node: Option<&str>,
        except_claim: Option<u64>,
        allow_open_prs: &[String],
    ) -> Result<Option<OpenPrReserveBlock>> {
        let snap = match self.fetch_live_open_prs_for_reservation(repo, number, expected_repo_id, node).await {
            Ok(snap) => snap,
            Err(block) => return Ok(Some(block)),
        };
        Ok(self.evaluate_live_open_prs_locked(snap, node, except_claim, allow_open_prs)?.map(OpenPrReserveBlock::Held))
    }

    pub(crate) async fn issue_has_unowned_open_prs_pinned(
        &self,
        issue_slug: &str,
        expected_repo_id: Option<&str>,
        expected_issue_node: Option<&str>,
    ) -> Result<ManualOpenPrCheck> {
        let Some(parsed) = crate::board::parse_github_issue_only(issue_slug) else {
            return Ok(ManualOpenPrCheck::Clear);
        };
        let Some((owner, name, number)) = parsed.github_parts() else {
            return Ok(ManualOpenPrCheck::Clear);
        };
        let aliases = self.repo_aliases_snapshot();
        let cand_repo = canonicalize_repo(&aliases, &format!("{owner}/{name}"));
        let repo_prs = self.read_repo_open_prs_for_reserve(&cand_repo).await?;
        if let Some(want_repo) = expected_repo_id
            && repo_prs.repo_id != want_repo
        {
            bail!("repository {cand_repo} identity mismatch while checking open PRs");
        }
        let pinned_repo_id = expected_repo_id.or((!repo_prs.repo_id.is_empty()).then_some(repo_prs.repo_id.as_str()));
        let issue_live = self
            .read_issue_open_prs(&cand_repo, number, pinned_repo_id, expected_issue_node)
            .await
            .map_err(|e| match e {
                IssueOpenPrReadError::TargetChanged { why, .. } => anyhow!("{why}"),
                IssueOpenPrReadError::Retryable(err) => err,
            })?;
        if issue_live.closed {
            return Ok(ManualOpenPrCheck::Closed);
        }
        let aliases = self.repo_aliases_snapshot();
        let cand_repo = canonicalize_repo(&aliases, &cand_repo);
        let open = self.open_tickets()?;
        let mut covered = CoveredRepos::default();
        covered.insert(cand_repo.clone());
        let owned = self.collect_owned_ticket_prs(&open, &covered, &aliases)?;
        let blocking = collect_live_blocking_open_prs(
            &cand_repo,
            number,
            expected_issue_node,
            issue_live.open_prs,
            &repo_prs,
            &owned,
            &aliases,
        );
        Ok(if blocking.is_empty() { ManualOpenPrCheck::Clear } else { ManualOpenPrCheck::OpenPr })
    }

    async fn launch_blocked(
        &self,
        i: &FlowIssue,
        run: Option<&str>,
        live: &mut LiveChecks,
        except: &[u64],
    ) -> Result<Option<LaunchBlock>> {
        let key = node_key(&i.repo, i.number);
        if run.is_none()
            && let Some(r) = self.flow_runs()?.iter().find(|r| r.held_keys().contains(&key))
        {
            return Ok(Some(LaunchBlock::held(format!(
                "{} belongs to flow run {}, which launches it",
                i.label,
                r.id()
            ))));
        }
        let open = self.open_tickets_but(except)?;
        if let Some(p) = &i.parent {
            let unheld = self.unheld_keys()?;
            let parent = node_key(&p.repo, p.number);
            let has_ticket = open
                .iter()
                .filter_map(|t| ticket_repo_canonical(&live.covered, &live.aliases, t))
                .map(|(r, n)| node_key(&r, n))
                .any(|k| k == parent && !live.closed.contains(&k));
            if has_ticket && !crate::flow_run::unheld_under(&unheld, &key, &parent) {
                return Ok(Some(LaunchBlock::held(format!("its parent {} has a ticket now", p.label))));
            }
        }
        let cand_repo = canonicalize_repo(&live.aliases, &i.repo);
        let has_same_repo_running = live.serialize
            && open.iter().any(|t| {
                ticket_repo_canonical(&live.covered, &live.aliases, t)
                    .is_some_and(|(tr, tn)| tr.eq_ignore_ascii_case(&cand_repo) && tn != i.number)
            });
        if !has_same_repo_running {
            return Ok(None);
        }
        let repo_prs = match self.read_repo_open_prs(&cand_repo, true).await {
            Ok(prs) => prs,
            Err(e) => return Ok(Some(LaunchBlock::failed(e, Retry::Pick))),
        };
        Ok(match self.revalidate_live_file_conflicts(i, &open, live, repo_prs).await {
            Ok(block) => block,
            Err(e) => Some(LaunchBlock::failed(e, Retry::Card)),
        })
    }

    fn check_live_ticket_errors(
        &self,
        resp: &Value,
        chunk: &[(String, u64)],
        running: &HashMap<String, Option<&str>>,
        missing_at_plan: &HashSet<String>,
        paths: &mut BTreeMap<String, BTreeSet<TargetPath>>,
    ) -> Result<HashSet<String>> {
        let mut absent = HashSet::new();
        for err in resp["errors"].as_array().into_iter().flatten() {
            let Some(key) = missing_ticket(resp, err, chunk).filter(|k| running.contains_key(k)) else {
                bail!("wf.flow: revalidating issue paths failed: {}", errors(resp).unwrap_or_default());
            };
            absent.insert(key);
        }
        if !resp["data"].is_object() {
            bail!("wf.flow: revalidating issue paths failed: no data");
        }
        let mut previous = self.missing_flow_issues.lock().unwrap_or_else(|e| e.into_inner());
        previous.retain(|key, old| running.get(key) == Some(&Some(old.thread.as_str())));
        let mut first = None;
        for (repo, number) in chunk {
            let key = node_key(repo, *number);
            if !absent.contains(&key) {
                previous.remove(&key);
                continue;
            }
            if missing_at_plan.contains(&key)
                && let Some(old) = previous.get(&key)
            {
                if !old.paths.is_empty() {
                    paths.insert(key, old.paths.clone());
                }
                continue;
            }
            if let Some(thread) = running[&key] {
                previous.insert(
                    key.clone(),
                    MissingFlowIssue {
                        thread: thread.to_string(),
                        paths: paths.get(&key).cloned().unwrap_or_default(),
                    },
                );
            }
            first.get_or_insert(key);
        }
        if let Some(key) = first {
            bail!("wf.flow: could not read the body of {key}: {}", errors(resp).unwrap_or_default());
        }
        Ok(absent)
    }

    async fn revalidate_live_file_conflicts(
        &self,
        candidate: &FlowIssue,
        open: &[Ticket],
        live: &mut LiveChecks,
        repo_prs: RepoPrs,
    ) -> Result<Option<LaunchBlock>> {
        let LiveChecks { covered, aliases, closed, missing, sc, .. } = live;
        let cand_repo = canonicalize_repo(aliases, &candidate.repo);
        let rkey = cand_repo.to_ascii_lowercase();
        let mut running_nums: Vec<u64> = Vec::new();
        let mut running_threads = HashMap::new();
        for t in open {
            let Some((tr, tn)) = ticket_repo_canonical(covered, aliases, t) else { continue };
            let same_repo = tr.eq_ignore_ascii_case(&cand_repo);
            if same_repo && tn == candidate.number {
                continue;
            }
            if running_threads.insert(node_key(&tr, tn), t.thread.as_deref()).is_none() && same_repo {
                running_nums.push(tn);
            }
        }
        if running_nums.is_empty() {
            return Ok(None);
        }

        let local = sc.local_repos.get(&rkey);
        let live_local = match local {
            Some(prev) => Some(flow_git::refresh_local_repo_worktrees(prev, repo_prs.default_branch.as_deref()).await),
            None => None,
        };
        let asks: Vec<_> = std::iter::once(candidate.number)
            .chain(running_nums.iter().copied())
            .map(|n| (cand_repo.clone(), n))
            .collect();
        for chunk in asks.chunks(50) {
            let (query, vars) = tickets_query(chunk, TicketFields::State);
            let resp = self.github.graphql(&query, vars).await?;
            let absent =
                self.check_live_ticket_errors(&resp, chunk, &running_threads, missing, &mut sc.static_issue_paths)?;
            for (i, (query_repo, number)) in chunk.iter().enumerate() {
                let t = &resp["data"][format!("t{i}")];
                let final_repo = t["nameWithOwner"].as_str().filter(|s| s.contains('/')).unwrap_or(query_repo);
                let issue = &t["issue"];
                let tk = node_key(&cand_repo, *number);
                if issue.is_object() {
                    missing.remove(&tk);
                }
                if issue["state"] == "CLOSED" {
                    closed.insert(tk.clone());
                } else if issue["state"] == "OPEN" {
                    closed.remove(&tk);
                }
                if !issue["body"].is_string() {
                    if absent.contains(&tk) || closed.contains(&tk) || sc.static_issue_paths.contains_key(&tk) {
                        continue;
                    }
                    bail!("wf.flow: could not read the body of {query_repo}#{number}: missing issue body");
                }
                let parsed = parse_node(final_repo, issue)?;
                let paths = flow_git::extract_static_issue_paths(&parsed.body_touches, &parsed.body_text, local);
                if paths.is_empty() {
                    sc.static_issue_paths.remove(&tk);
                } else {
                    sc.static_issue_paths.insert(tk.clone(), paths);
                }
                sc.known_refs.insert(tk, read_target(&parsed));
            }
        }
        if closed.contains(&node_key(&cand_repo, candidate.number)) {
            return Ok(Some(LaunchBlock::held(format!("{} is closed", candidate.label))));
        }
        running_nums.retain(|tn| !closed.contains(&node_key(&cand_repo, *tn)));
        if running_nums.is_empty() {
            return Ok(None);
        }

        let (_, active_branches) = self.collect_active_source_links_for(covered, aliases)?;
        let overlaps = flow_git::live_repo_conflicts_with_running(LiveConflictInput {
            content_diffs: &self.flow_content_diffs,
            repo: &cand_repo,
            candidate: candidate.number,
            running: &running_nums,
            aliases,
            parent_of: &sc.parent_of,
            closed_issues: closed,
            repo_prs: Some(&repo_prs),
            local: live_local.as_ref(),
            active_branches: &active_branches,
            static_paths: &sc.static_issue_paths,
        })
        .await;
        let dismissed_rows = self.store.flow_dismissed_edges()?;
        let dismissed = dismissed_edge_set_from(&dismissed_rows, aliases);
        for (repo, number, files) in overlaps {
            let canon = canonicalize_repo(aliases, &repo);
            if is_dismissed(&dismissed, FILE_CONFLICT, &cand_repo, candidate.number, &canon, number) {
                continue;
            }
            let tk = node_key(&repo, number);
            let label = sc.known_refs.get(&tk).map_or_else(|| label_of(&repo, number), |t| t.to.label.clone());
            return Ok(Some(LaunchBlock::held(format!(
                "conflicts with running ticket {label} on {}",
                files.join(", ")
            ))));
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn flow_build(
        &self,
        top: &Config,
        cfg: &FlowConfig,
        r: Reads,
        tickets: Vec<Ticket>,
        closed: &HashSet<String>,
        sc: &SourceControlEdges,
        build: Build<'_>,
    ) -> Result<FlowView> {
        let none = HashSet::new();
        let (write, forced) = match build {
            Build::Read => (false, &none),
            Build::Write => (true, &none),
            Build::Forced { keys, .. } => (false, keys),
        };
        let mut unheld = self.unheld_keys()?;
        if let Build::Forced { keys, epic: true } = build {
            unheld.extend(keys.iter().cloned());
        }
        let board_links = self.store.children(BOARD, false)?;
        let mut live_slug_by_node: HashMap<&str, String> = HashMap::new();
        for x in &r.reads {
            if let Some(node) = x.issue.node.as_deref() {
                live_slug_by_node.insert(node, node_key(&x.issue.repo, x.issue.number));
            }
        }
        let mut done: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut closed_links: Vec<_> = board_links.iter().filter(|l| l.closed && !l.issue_missing).collect();
        closed_links.sort_by_key(|l| (l.closed_at.as_deref(), l.close_order));
        let mut latest_by_node = HashMap::new();
        let mut latest_unpinned_by_slug = HashMap::new();
        for l in closed_links {
            let Some(placed) = closed_ticket_placement(l, &r.aliases) else {
                if l.identity.issue.is_none() {
                    done.entry(l.label.to_ascii_lowercase()).or_default().push(l.child.clone());
                }
                continue;
            };
            if let Some(node) = placed.node.as_deref() {
                if let Some(slug) = live_slug_by_node.get(node) {
                    done.entry(slug.clone()).or_default().push(l.child.clone());
                    latest_unpinned_by_slug.remove(slug);
                }
                latest_by_node.insert(node.to_owned(), (l, placed));
            } else {
                let slug = node_key(&placed.repo, placed.number);
                done.entry(slug.clone()).or_default().push(l.child.clone());
                latest_unpinned_by_slug.insert(slug, (l, placed));
            }
        }
        let handoff =
            |l: &crate::store::Link| l.closed_how.as_deref().is_some_and(|how| crate::config::CLOSING.contains(&how));
        let mut ended = Vec::new();
        for (node, (l, p)) in latest_by_node {
            if !handoff(l) {
                continue;
            }
            let slug = node_key(&p.repo, p.number);
            if live_slug_by_node.get(node.as_str()) == Some(&slug)
                && let Some((later, _)) = latest_unpinned_by_slug.get(&slug)
                && later.identity.issue.is_some()
                && !handoff(later)
            {
                continue;
            }
            ended.push(p);
        }
        ended.extend(latest_unpinned_by_slug.into_values().filter_map(|(l, p)| handoff(l).then_some(p)));
        let watch = self.run_watch()?;
        let watchers =
            board_links.iter().filter(|l| !l.closed && self.watches_run(l, &watch)).map(|l| l.child.clone()).collect();
        let members = RunMembers::of(&self.flow_runs()?);
        let cap = top.max_tickets_total;
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let idle = self.idle_tickets(top, &open_links, &pending);
        let slots = self.slot_counts_in(Own::default(), &watch, &open_links, &pending, &idle)?;
        let cap_free = Self::room_left(top, &slots);
        let owned_prs = self.collect_owned_ticket_prs(&tickets, &r.capacity_repos(), &r.aliases)?;
        let plan = plan_flow(
            cfg,
            PlanInputs {
                reads: r,
                tickets,
                closed,
                done: &done,
                ended: &ended,
                sc,
                owned_prs: &owned_prs,
                write,
                cap,
                cap_free,
                forced,
                unheld: &unheld,
                watchers: &watchers,
                members: &members,
                idle: &idle,
            },
            |k| self.store.meta_get(k),
        )?;
        if write {
            for op in plan.meta_ops {
                match op {
                    FlowMetaOp::SetSkip(k, v) => self.store.meta_set(&k, &v)?,
                    FlowMetaOp::SetHeld(k) => self.store.meta_set(&k, &self.now())?,
                    FlowMetaOp::DelSkip(k) => {
                        self.store.meta_del(&k)?;
                    }
                }
            }
        }
        let mut view = plan.view;
        view.conflicts = cfg.serialize_file_conflicts.then(|| sc.conflict_adj());
        view.runs = self.run_views(&view)?;
        Ok(view)
    }

    pub(crate) async fn closed_keys(&self, keys: &[String]) -> HashSet<String> {
        let mut closed = HashSet::new();
        let asks: Vec<(String, u64)> = keys
            .iter()
            .filter_map(|k| k.rsplit_once('#').and_then(|(r, n)| Some((r.to_string(), n.parse().ok()?))))
            .collect();
        for chunk in asks.chunks(50) {
            let (query, vars) = tickets_query(chunk, TicketFields::State);
            let resp = match self.github.graphql(&query, vars).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("flow: reading tracked run issues failed: {e:#}");
                    continue;
                }
            };
            for (i, (repo, number)) in chunk.iter().enumerate() {
                if resp["data"][format!("t{i}")]["issue"]["state"] == "CLOSED" {
                    closed.insert(node_key(repo, *number));
                }
            }
        }
        closed
    }

    pub(crate) fn flow_cards(&self) -> Result<Vec<(Card, FlowPick)>> {
        Ok(self.cards()?.into_iter().filter_map(|c| c.flow.clone().map(|p| (c, p))).collect())
    }

    fn retire_flow_card(&self, c: &Card, note: &str) -> Result<bool> {
        self.store.waiting_resolve_seq(BOARD, c.seq, Some(note), &self.now())
    }

    fn flow_card(&self, i: &FlowIssue) -> Result<String> {
        let pick = FlowPick {
            repo: i.repo.clone(),
            number: i.number,
            label: i.label.clone(),
            url: i.url.clone(),
            title: i.title.clone(),
            key: i.key.clone(),
            node: i.node.clone(),
        };
        let body = format!("Launch {} next? ({}), here: {}", i.label, why(i), i.url);
        let data = json!({"kind": "flow", "ticket": null, "handle": null, "options": [LAUNCH, SKIP], "pr": null,
                          "flow": pick});
        let id = self.alloc_waiting(BOARD, &card_text(&body), Some(i.label.clone()), None, Some(&data))?;
        self.changed();
        Ok(id)
    }

    async fn label_profile(&self, i: &FlowIssue, by: &str, v: &mut Value) -> Option<String> {
        let want = i.profile.as_deref()?;
        match self.issue_profile(&i.url, want).await {
            Ok(name) => Some(name),
            Err(why) => {
                let warning = format!("{by} launches {} without its profile:{want} label's profile: {why}", i.label);
                self.flow_event(&warning);
                v["profileWarning"] = json!(warning);
                None
            }
        }
    }

    pub(crate) fn flow_event(&self, body: &str) {
        match self.store.msg_new(BOARD, BOARD, "event", body, &self.now()) {
            Ok(_) => {
                self.changed();
            }
            Err(e) => tracing::warn!("flow: recording {body:?} failed: {e:#}"),
        }
    }

    fn note_issue_nodes<'a>(&self, reads: impl IntoIterator<Item = &'a Read>) {
        let mut seen: std::collections::HashMap<String, (String, String, u64)> = std::collections::HashMap::new();
        for r in reads {
            let i = &r.issue;
            let refs = r.blockers.iter().chain(&r.parent).chain(&r.extra_parents).chain(&r.subs);
            let all =
                std::iter::once((&i.node, &i.repo, i.number)).chain(refs.map(|t| (&t.node, &t.to.repo, t.to.number)));
            for (id, repo, number) in all {
                if let Some(id) = id {
                    seen.insert(node_key(repo, number), (id.clone(), repo.clone(), number));
                }
            }
        }
        if seen.is_empty() {
            return;
        }
        let mut nodes = self.issue_nodes.lock().unwrap_or_else(|e| e.into_inner());
        let mut misses = self.node_misses.lock().unwrap_or_else(|e| e.into_inner());
        nodes.retain(|id, (repo, number)| seen.get(&node_key(repo, *number)).is_none_or(|(owner, _, _)| owner == id));
        for (id, repo, number) in seen.into_values() {
            misses.remove(&id);
            nodes.insert(id, (repo, number));
        }
    }

    fn note_read_titles<'a>(&self, reads: impl IntoIterator<Item = &'a Read>) {
        let mut changed = false;
        for r in reads {
            changed |= self.note_issue_title(&r.issue.repo, r.issue.number, &r.issue.title);
            for i in r.issue.parent.iter().chain(&r.issue.unblocked_by).chain(&r.open_blockers) {
                if let Some(t) = &i.title {
                    changed |= self.note_issue_title(&i.repo, i.number, t);
                }
            }
        }
        if changed {
            self.changed();
        }
    }

    fn note_flow_queue(&self, pass: Option<(&FlowView, &FlowConfig)>) {
        let held: Vec<&FlowIssue> =
            pass.into_iter().flat_map(|(v, _)| v.queue.iter().chain(v.blocked.iter().map(|b| &b.issue))).collect();
        let keys: Vec<String> = held.iter().map(|i| node_key(&i.repo, i.number)).collect();
        let mut nodes: serde_json::Map<String, Value> =
            held.iter().filter_map(|i| Some((node_key(&i.repo, i.number), json!(i.node.as_ref()?)))).collect();
        let held_back: BTreeMap<&String, &ParentHold> = pass.into_iter().flat_map(|(v, _)| &v.parent_held).collect();
        let mut parents = serde_json::Map::new();
        for (key, hold) in held_back {
            parents.insert(key.clone(), json!(hold.parent));
            if let Some(node) = &hold.node {
                nodes.insert(key.clone(), json!(node));
            }
        }
        let was = self.store.meta_get(FLOW_QUEUED).ok().flatten();
        let now = pass
            .filter(|_| !keys.is_empty() || !parents.is_empty())
            .map(|(_, cfg)| json!({"flow": cfg, "keys": keys, "nodes": nodes, "parents": parents}).to_string());
        if was == now {
            return;
        }
        let saved = match &now {
            Some(v) => self.store.meta_set(FLOW_QUEUED, v),
            None => self.store.meta_del(FLOW_QUEUED).map(drop),
        };
        match saved {
            Ok(()) => {
                self.changed();
            }
            Err(e) => tracing::warn!("flow: saving the queue New issues reads failed: {e:#}"),
        }
    }

    fn unqueue_flow(&self, key: &str) {
        let saved = self.store.meta_get(FLOW_QUEUED).ok().flatten();
        let mut saved: Value = saved.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        let mut keys: Vec<String> = serde_json::from_value(saved["keys"].clone()).unwrap_or_default();
        let before = keys.len();
        keys.retain(|k| k != key);
        if keys.len() == before {
            return;
        }
        saved["keys"] = json!(keys);
        if let Some(nodes) = saved["nodes"].as_object_mut() {
            nodes.remove(key);
        }
        let saved = if keys.is_empty() && saved["parents"].as_object().is_none_or(|p| p.is_empty()) {
            self.store.meta_del(FLOW_QUEUED).map(drop)
        } else {
            self.store.meta_set(FLOW_QUEUED, &saved.to_string())
        };
        match saved {
            Ok(()) => {
                self.changed();
            }
            Err(e) => tracing::warn!("flow: taking a skipped issue off the queue New issues reads failed: {e:#}"),
        }
    }

    pub(crate) fn flow_launches(&self) -> bool {
        self.config().flow.as_ref().is_some_and(|f| f.queue_enabled() && f.launch != Launch::Off)
    }

    fn saved_flow_queue(&self) -> Value {
        let saved = self.store.meta_get(FLOW_QUEUED).ok().flatten();
        let saved: Value = saved.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        if saved["flow"] != json!(self.config().flow) {
            return Value::Null;
        }
        saved
    }

    /// The issue keys the last flow pass held in its queue, ready or blocked, each with the
    /// GitHub node id the pass knew for it.
    pub(crate) fn flow_queued(&self) -> Vec<(String, Option<String>)> {
        let saved = self.saved_flow_queue();
        let keys: Vec<String> = serde_json::from_value(saved["keys"].clone()).unwrap_or_default();
        keys.into_iter()
            .map(|k| {
                let node = saved["nodes"][&k].as_str().map(String::from);
                (k, node)
            })
            .collect()
    }

    /// The sub-issues the last flow pass held back for their parent's open ticket, each with its
    /// parent's key and its own GitHub node id.
    pub(crate) fn flow_parent_held(&self) -> Vec<(String, ParentHold)> {
        let saved = self.saved_flow_queue();
        let Some(parents) = saved["parents"].as_object() else { return Vec::new() };
        parents
            .iter()
            .filter_map(|(k, parent)| {
                let parent = parent.as_str()?.to_string();
                Some((k.clone(), ParentHold { parent, node: saved["nodes"][k].as_str().map(String::from) }))
            })
            .collect()
    }

    pub(crate) fn flow_soon(&self) {
        self.flow_due.store(true, std::sync::atomic::Ordering::Release);
    }

    pub(crate) async fn flow_if_due(&self) -> bool {
        if !self.flow_due.swap(false, std::sync::atomic::Ordering::AcqRel) {
            return false;
        }
        let rechecks = self.config().flow.as_ref().is_some_and(|c| c.queue_enabled() && c.launch != Launch::Off);
        match Box::pin(self.flow_pick(None)).await {
            Ok(v) if v["picked"].as_array().is_some_and(|p| !p.is_empty()) => tracing::info!(pick = %v, "flow pick"),
            Ok(_) => {}
            Err(e) => tracing::warn!("flow pick failed: {e:#}"),
        }
        rechecks
    }

    pub async fn flow_next(&self) -> Result<Value> {
        Box::pin(self.flow_pick(Some(1))).await
    }

    fn retire_all_flow_cards(&self, note: &str) -> Result<Vec<String>> {
        let mut retired = Vec::new();
        for (c, _) in self.flow_cards()? {
            if self.retire_flow_card(&c, note)? {
                if let Some(id) = self.flow_card_claim(c.seq) {
                    self.unclaim(id);
                }
                retired.push(c.id);
            }
        }
        if !retired.is_empty() {
            self.changed();
        }
        Ok(retired)
    }

    pub(crate) async fn flow_pick(&self, most: Option<usize>) -> Result<Value> {
        self.detached("flow pick", move |me| async move { me.flow_pick_inline(most).await }).await
    }

    fn notices_due(
        &self,
        cfg: &FlowConfig,
        reads: &Reads,
        closed: &HashSet<String>,
        sc: &SourceControlEdges,
        runs_in: RunInputs<'_>,
    ) -> Result<HashSet<i64>> {
        let runs = self.flow_runs()?;
        if !runs.iter().any(|r| r.state == RunState::Active || r.owes_notices() || r.unheard) {
            return Ok(HashSet::new());
        }
        let view =
            self.flow_build(&self.config(), cfg, reads.clone(), self.open_tickets()?, closed, sc, Build::Read)?;
        let read_ok = |r: &str| reads.covered.contains(r);
        let mut chosen = HashSet::new();
        let most = runs_in.most.unwrap_or(usize::MAX);
        let active = plan_active_runs(&runs, &view, self.flow_room()?, most, runs_in.conflicts, &mut chosen);
        let mut want: HashSet<i64> = self.late_notices_due(&runs, runs_in.late)?.into_iter().collect();
        for (run, plan) in &active.plans {
            if Self::run_finished(run, &plan.entries, runs_in.closed, read_ok)
                || self.nested_due(run, &plan.entries, runs_in.closed, read_ok)?
            {
                want.insert(run.seq);
            }
        }
        for run in runs.iter().filter(|r| r.state == RunState::Done && r.owes_notices()) {
            if self.nested_due(run, &[], runs_in.closed, read_ok)? {
                want.insert(run.seq);
            }
        }
        Ok(want)
    }

    async fn flow_pick_inline(&self, most: Option<usize>) -> Result<Value> {
        self.flow_pass(most, None, None).await
    }

    async fn flow_pass(
        &self,
        most: Option<usize>,
        carried: Option<NoticeReads>,
        maps: Option<crate::map_run::MapReads>,
    ) -> Result<Value> {
        let Some(cfg) = self.config().flow.clone().filter(FlowConfig::queue_enabled) else {
            let _pick = self.flow_lock.lock().await;
            let _g = self.lock.lock().await;
            self.note_flow_queue(None);
            self.retire_all_flow_cards("flow.launch is off")?;
            return Ok(json!({"launch": null, "free": 0, "picked": [], "offered": [],
                             "reason": "the flow is off: the config has no flow launch settings"}));
        };
        let mut map_reads = match (maps, cfg.launch) {
            (Some(reads), _) => reads,
            (None, Launch::Off) => crate::map_run::MapReads::default(),
            (None, _) => self.read_map_offers().await,
        };
        let flow_held = self.flow_lock.lock().await;
        if cfg.launch == Launch::Off {
            let _g = self.lock.lock().await;
            self.note_flow_queue(None);
            self.retire_all_flow_cards("flow.launch is off")?;
            return Ok(json!({"launch": cfg.launch, "free": 0, "picked": [], "offered": [],
                             "reason": "flow.launch is off, so nothing launches"}));
        }
        if let Err(e) = self.reconcile_map_runs_locked().await {
            tracing::warn!("flow: reconciling Jira map runs failed: {e:#}");
        }
        self.recheck_watcher_slugs().await;
        let mut reads = self.flow_reads(Some(&cfg), false, None).await?;
        let ticket_reads = self.ticket_reads(&reads, &self.open_tickets()?, false).await?;
        reads.ticketed = ticket_reads.ticketed();
        let TicketReads { closed, missing, mut extra, .. } = ticket_reads;
        reads.aliases = self.repo_aliases_snapshot();
        let dismissed_rows = self.store.flow_dismissed_edges()?;
        self.resolve_body_dependencies(&mut reads, &mut extra, false, &dismissed_rows).await?;
        let sc = self
            .resolve_source_control(
                &mut reads,
                &mut extra,
                &closed,
                SourceControlOpts { with_file_conflicts: cfg.serialize_file_conflicts, with_code_deps: false },
                &dismissed_rows,
            )
            .await?;
        self.note_read_titles(reads.reads.iter().chain(&extra));
        self.note_issue_nodes(reads.reads.iter().chain(&extra));
        self.refresh_run_nodes().await;
        let spent = self.spent_run_cards(&cfg, &map_reads.offers, &map_reads.projects).await;
        let aliases = reads.aliases.clone();
        let conflict_adj = cfg.serialize_file_conflicts.then(|| sc.conflict_adj());
        let closed_tracked = self.closed_keys(&crate::flow_run::confirm_keys(&self.flow_runs()?)).await;
        let late_reads = self.late_skipped_reads().await?;
        let notices = match carried {
            Some(notices) => notices,
            None => {
                let due = self.notices_due(
                    &cfg,
                    &reads,
                    &closed,
                    &sc,
                    RunInputs { closed: &closed_tracked, late: &late_reads, most, conflicts: conflict_adj.as_ref() },
                )?;
                if !due.is_empty() {
                    drop(flow_held);
                    let notices = self.notice_reads(&due).await?;
                    return Box::pin(self.flow_pass(most, Some(notices), Some(map_reads))).await;
                }
                NoticeReads::new()
            }
        };
        let g = self.lock.lock().await;
        let covered = reads.capacity_repos();
        let read_ok = reads.covered.clone();
        let runs = self.flow_runs()?;
        let held: HashSet<String> = runs.iter().flat_map(FlowRun::held_keys).collect();
        let mut retired = Vec::new();
        let mut previewing = Vec::new();
        let mut flow_cards = Vec::new();
        for (card, pick) in self.flow_cards()? {
            let Some(id) = self.flow_card_claim(card.seq) else {
                flow_cards.push((card, pick));
                continue;
            };
            let note = if cfg.launch == Launch::Auto {
                "flow.launch is auto"
            } else {
                let others = self.open_tickets_but(&[id])?;
                let ready = self.flow_build(&self.config(), &cfg, reads.clone(), others, &closed, &sc, Build::Read)?;
                if ready.active < ready.max_tickets
                    && !held.contains(&node_key(&pick.repo, pick.number))
                    && ready.queue.iter().any(|i| same(&pick, i))
                {
                    previewing.push((pick, card.id));
                    continue;
                }
                "no longer ready"
            };
            if self.retire_flow_card(&card, note)? {
                self.unclaim(id);
                retired.push(card.id);
            }
        }
        let view = self.flow_build(&self.config(), &cfg, reads, self.open_tickets()?, &closed, &sc, Build::Write)?;
        self.note_flow_queue(Some((&view, &cfg)));
        let cap_free = self.flow_room()?;
        let mut chosen: HashSet<String> = HashSet::new();
        let active =
            plan_active_runs(&runs, &view, cap_free, most.unwrap_or(usize::MAX), conflict_adj.as_ref(), &mut chosen);
        let mut run_picks: Vec<(FlowIssue, String)> = Vec::new();
        for (run, plan) in active.plans {
            if Self::run_finished(run, &plan.entries, &closed_tracked, |r| read_ok.contains(r)) {
                self.finish_run(run, &plan.entries, &closed_tracked, |r| read_ok.contains(r), &notices).await?;
                continue;
            }
            Box::pin(self.nested_done(run, &plan.entries, &closed_tracked, |r| read_ok.contains(r), &notices)).await?;
            run_picks.extend(plan.start.into_iter().map(|i| (i, run.id())));
        }
        for run in runs.iter().filter(|r| r.state == RunState::Done && r.owes_notices()) {
            Box::pin(self.nested_done(run, &[], &closed_tracked, |r| read_ok.contains(r), &notices)).await?;
        }
        Box::pin(self.tell_late_watchers(&runs, &late_reads, &notices)).await?;
        Box::pin(self.close_spent_run_cards(&spent)).await?;
        let room = self.flow_room()?;
        run_picks.truncate(room);
        let map_room = active.cap_free.min(room - run_picks.len()).min(active.most);
        map_reads.reads = self.refreshed_maps();
        let (map_picks, mapped) =
            Box::pin(self.plan_map_runs(&map_reads, map_room, cfg.serialize_file_conflicts)).await?;
        let queue: Vec<FlowIssue> = view
            .queue
            .iter()
            .filter(|i| {
                let k = node_key(&i.repo, i.number);
                !held.contains(&k) && !conflicts_with_any(&k, &chosen, conflict_adj.as_ref())
            })
            .cloned()
            .collect();
        let free = view
            .free
            .saturating_sub(run_picks.len() + mapped)
            .min(active.cap_free - mapped)
            .min(room - run_picks.len() - mapped);
        let most_left = active.most - mapped;
        let card_refs: Vec<(String, FlowPick)> = flow_cards.iter().map(|(c, p)| (c.id.clone(), p.clone())).collect();
        let PickPlan { mut offered, retire, picks } =
            plan_picks(cfg.launch, &queue, &card_refs, free, most.map(|_| most_left), conflict_adj.as_ref());
        let has_room = free > offered.len();
        offered.extend(previewing);
        for (idx, note) in retire {
            let (c, _) = &flow_cards[idx];
            if self.retire_flow_card(c, note)? {
                retired.push(c.id.clone());
            }
        }
        if !retired.is_empty() {
            self.changed();
        }
        let mut out = json!({"launch": cfg.launch, "free": free, "retired": retired,
            "offered": offered.iter().map(|(p, id)| json!({"label": p.label, "card": id})).collect::<Vec<_>>()});
        if picks.is_empty() && run_picks.is_empty() && map_picks.is_empty() {
            out["picked"] = json!([]);
            out["reason"] = if has_room {
                json!("no ready issue to launch")
            } else if let Some(full) = self.flow_cap_full()? {
                json!(format!("no free ticket slot: {full}"))
            } else {
                json!("no free ticket slot")
            };
            return Ok(out);
        }
        let mut done = Vec::new();
        let mut moves = Vec::new();
        let mut launches: Vec<(FlowIssue, Option<String>)> = run_picks.into_iter().map(|(i, r)| (i, Some(r))).collect();
        if cfg.launch == Launch::Ask {
            for i in &picks {
                let mut v = picked(i);
                v["card"] = json!(self.flow_card(i)?);
                done.push(v);
            }
        } else {
            launches.extend(picks.into_iter().map(|i| (i, None)));
        }
        drop(g);
        let mut live = LiveChecks { covered, aliases, closed, missing, sc, serialize: cfg.serialize_file_conflicts };
        let mut claims = Vec::with_capacity(launches.len());
        for (i, _) in &launches {
            claims.push(self.claim_launch(&i.url, i.node.as_deref()).await?);
        }
        let batch: Vec<u64> = claims.iter().flatten().map(|c| c.id()).collect();
        let mut flow_held = Some(flow_held);
        let looped: Result<()> = async {
            for ((i, run), claim) in launches.iter().zip(claims) {
                let epic = match &claim {
                    Some(c) => {
                        flow_held = None;
                        let epic = Box::pin(c.preview()).await;
                        flow_held = Some(self.flow_lock.lock().await);
                        epic
                    }
                    None => None,
                };
                let mut v = picked(i);
                if let Some(run) = run {
                    v["run"] = json!(run);
                }
                let by = run.as_ref().map_or_else(|| "Flow".to_string(), |r| format!("Flow run {r}"));
                if claim.is_none()
                    && let Some(why) = self.launch_deferral(&i.url, i.node.as_deref())
                {
                    self.flow_event(&format!("{by} deferred {}: {why}", i.label));
                    v["reason"] = json!(why);
                    done.push(v);
                    continue;
                }
                let runs = self.flow_runs()?;
                let key = node_key(&i.repo, i.number);
                if let Some(run) = run
                    && !runs
                        .iter()
                        .any(|r| r.id() == *run && r.state == RunState::Active && r.held_keys().contains(&key))
                {
                    v["reason"] = json!(format!("flow run {run} is no longer active"));
                    done.push(v);
                    continue;
                }
                if let Some(block) = Box::pin(self.launch_blocked(i, run.as_deref(), &mut live, &batch)).await? {
                    if block.retry.is_some() {
                        self.flow_event(&format!("{by} deferred {} for retry: {}", i.label, block.reason));
                        v["retryable"] = json!(true);
                    }
                    v["reason"] = json!(block.reason);
                    done.push(v);
                    continue;
                }
                let title = Some(i.title.clone()).filter(|t| !t.trim().is_empty());
                let profile = self.label_profile(i, &by, &mut v).await;
                let args = LaunchArgs {
                    node: i.node.clone(),
                    issue: i.url.clone(),
                    parent_issue: i.parent.as_ref().map(|p| p.url.clone()),
                    part: None,
                    project: None,
                    title,
                    model: None,
                    effort: None,
                    profile,
                    note: None,
                };
                match Box::pin(self.launch_unlocked(args, Prelaunch::flow(claim, epic))).await {
                    Ok((r, moved)) if r["ok"] == true => {
                        self.flow_event(&format!("{by} launched {} ({})", i.label, why(i)));
                        v["launched"] = r;
                        moves.push((done.len(), format!("{by} launched {}", i.label), moved));
                    }
                    Ok((r, _)) if r["openPrHold"] == true => {
                        let why = r["error"].as_str().unwrap_or("held by an open pull request");
                        v["reason"] = json!(why);
                    }
                    Ok((r, _)) if r["retryable"] == true || r["atCap"] == true => {
                        let e = r["error"].as_str().unwrap_or("transient launch failure");
                        self.flow_event(&format!("{by} deferred {} for retry: {e}", i.label));
                        if r["retryable"] == true {
                            v["retryable"] = json!(true);
                        }
                        v["launched"] = r;
                    }
                    _ if let Some(why) = self.launch_deferral(&i.url, i.node.as_deref()) => {
                        self.flow_event(&format!("{by} deferred {}: {why}", i.label));
                        v["reason"] = json!(why);
                    }
                    Ok((r, _)) => {
                        self.store.meta_set(&skip_key(&i.repo, i.number), &i.key)?;
                        self.unqueue_flow(&node_key(&i.repo, i.number));
                        let e = r["error"].as_str().unwrap_or("launch failed");
                        self.flow_event(&format!(
                            "{by} could not launch {}, so it skips it until its labels or blockers change: {e}",
                            i.label
                        ));
                        v["launched"] = r;
                    }
                    Err(e) => {
                        self.store.meta_set(&skip_key(&i.repo, i.number), &i.key)?;
                        self.unqueue_flow(&node_key(&i.repo, i.number));
                        self.flow_event(&format!(
                            "{by} could not launch {}, so it skips it until its labels or blockers change: {e:#}",
                            i.label
                        ));
                        v["error"] = json!(format!("{e:#}"));
                    }
                }
                done.push(v);
            }
            Ok(())
        }
        .await;
        let looped = match looped {
            Ok(()) => Box::pin(self.dispatch_maps(&map_picks, &mut done, &mut moves)).await,
            Err(e) => Err(e),
        };
        drop(flow_held);
        for (at, launched, moved) in moves {
            self.move_launched_status(&mut done[at]["launched"], moved).await;
            if done[at]["launched"]["issueStatus"]["set"] == false
                && let Some(m) = done[at]["launched"]["issueStatus"]["message"].as_str()
            {
                self.flow_event(&format!("{launched}, but its Status did not move: {m}"));
            }
        }
        let failed_map_runs = looped?;
        if !failed_map_runs.is_empty() {
            self.tell_map_launch_failures(&failed_map_runs).await?;
        }
        out["picked"] = json!(done);
        Ok(out)
    }

    pub(crate) async fn answer_flow(&self, card: &Card, pick: &FlowPick, text: &str) -> Result<Value> {
        let word = text.trim().to_ascii_lowercase();
        if word != LAUNCH && word != SKIP {
            bail!("card {} takes \"{LAUNCH}\" or \"{SKIP}\"", card.id);
        }
        let mut held = self.flow_lock.lock().await;
        if self.flow_card_claim(card.seq).is_some() {
            bail!("card {} is already being answered", card.id);
        }
        let cfg = self.config().flow.clone().filter(|c| c.queue_enabled() && c.launch != Launch::Off);
        let fresh = match &cfg {
            Some(c) => {
                self.recheck_watcher_slugs().await;
                let mut reads = self.flow_reads(Some(c), false, None).await?;
                let ticket_reads = self.ticket_reads(&reads, &self.open_tickets()?, false).await?;
                reads.ticketed = ticket_reads.ticketed();
                let TicketReads { closed, missing, mut extra, .. } = ticket_reads;
                reads.aliases = self.repo_aliases_snapshot();
                let dismissed_rows = self.store.flow_dismissed_edges()?;
                self.resolve_body_dependencies(&mut reads, &mut extra, false, &dismissed_rows).await?;
                let sc = self
                    .resolve_source_control(
                        &mut reads,
                        &mut extra,
                        &closed,
                        SourceControlOpts { with_file_conflicts: c.serialize_file_conflicts, with_code_deps: false },
                        &dismissed_rows,
                    )
                    .await?;
                Some((reads, closed, missing, sc))
            }
            None => None,
        };
        let seen = fresh.as_ref().and_then(|(r, _, _, _)| {
            r.reads
                .iter()
                .find(|x| x.issue.repo.eq_ignore_ascii_case(&pick.repo) && x.issue.number == pick.number)
                .map(|x| x.issue.key.clone())
        });
        let g = self.lock.lock().await;
        let conflict_adj = cfg
            .as_ref()
            .zip(fresh.as_ref())
            .and_then(|(c, (_, _, _, sc))| c.serialize_file_conflicts.then(|| sc.conflict_adj()));
        let mut capacity_reads = None;
        let (view, mut live) = match (&cfg, fresh) {
            (Some(c), Some((reads, closed, missing, sc))) => {
                if word == LAUNCH {
                    capacity_reads = Some(reads.clone());
                }
                let (covered, aliases) = (reads.capacity_repos(), reads.aliases.clone());
                let view =
                    self.flow_build(&self.config(), c, reads, self.open_tickets()?, &closed, &sc, Build::Write)?;
                (
                    Some(view),
                    Some(LiveChecks { covered, aliases, closed, missing, sc, serialize: c.serialize_file_conflicts }),
                )
            }
            _ => (None, None),
        };
        let current = view.as_ref().and_then(|v| v.queue.iter().find(|i| same(pick, i))).cloned();
        let pick_key = node_key(&pick.repo, pick.number);
        let in_run = self.flow_runs()?.iter().flat_map(FlowRun::held_keys).any(|k| k == pick_key);
        let (holds, conflict_retired) = match (&cfg, &view) {
            (Some(c), Some(v)) => {
                let flow_cards = self.flow_cards()?;
                let card_refs: Vec<(String, FlowPick)> =
                    flow_cards.iter().map(|(fc, p)| (fc.id.clone(), p.clone())).collect();
                let planned = plan_picks(c.launch, &v.queue, &card_refs, v.free, Some(0), conflict_adj.as_ref());
                let holds = planned.offered.iter().any(|(_, id)| id == &card.id);
                let conflict_retired = planned.retire.iter().any(|(idx, note)| {
                    flow_cards[*idx].0.seq == card.seq && *note == "conflicts with an offered launch"
                });
                (holds, conflict_retired)
            }
            _ => (false, false),
        };
        let at_cap = match (&view, &current) {
            (Some(_), Some(_)) if word == LAUNCH && !conflict_retired && !holds => self.flow_cap_full()?,
            _ => None,
        };
        let refused = match (&view, &current) {
            _ if word == SKIP => None,
            (None, _) => Some("the flow is off".to_string()),
            (_, None) => Some(format!("{} is no longer ready", pick.label)),
            _ if in_run => Some(format!("{} belongs to a flow run, which launches it", pick.label)),
            _ if conflict_retired => Some(format!("{} conflicts with a higher-priority offered launch", pick.label)),
            _ if !holds => Some(match &at_cap {
                Some(full) => format!("no ticket slot is free: {full}"),
                None => "no ticket slot is free".to_string(),
            }),
            _ => None,
        };
        let note = match &refused {
            Some(why) => format!("not launched: {why}"),
            None => format!("answered: {word}"),
        };
        let resolve = |resolution: &str| -> Result<()> {
            if !self.retire_flow_card(card, resolution)? {
                bail!("no open board card {:?}; it was already answered", card.id);
            }
            self.changed();
            Ok(())
        };
        let recheck = word == LAUNCH && refused.is_none() && live.is_some();
        if !recheck {
            resolve(&note)?;
        }
        if let Some(why) = refused {
            let text = format!("card {} is resolved and nothing launched: {why}", card.id);
            if let Some(full) = &at_cap {
                self.at_ticket_cap(&pick.label, full)?;
                return Err(crate::detach::Carded(text).into());
            }
            bail!(text);
        }
        if let (true, Some(i)) = (word == LAUNCH, current) {
            drop(g);
            let title = Some(i.title.clone()).filter(|t| !t.trim().is_empty());
            let mut warned = json!({});
            let profile = self.label_profile(&i, "Flow", &mut warned).await;
            let args = LaunchArgs {
                node: i.node.clone(),
                issue: i.url.clone(),
                parent_issue: i.parent.as_ref().map(|p| p.url.clone()),
                part: None,
                project: None,
                title,
                model: None,
                effort: None,
                profile,
                note: None,
            };
            let claim = self.claim_launch(&args.issue, args.node.as_deref()).await?;
            let own: Vec<u64> = claim.iter().map(|c| c.id()).collect();
            let epic = match &claim {
                Some(c) => {
                    if recheck {
                        c.hold_flow_card(card.seq);
                    }
                    drop(held);
                    let epic = Box::pin(c.preview()).await;
                    held = self.flow_lock.lock().await;
                    epic
                }
                None => None,
            };
            if recheck
                && let Some(c) = &claim
                && self.flow_card_claim(card.seq) != Some(c.id())
            {
                let key = node_key(&i.repo, i.number);
                if let Some(r) = self.flow_runs()?.iter().find(|r| r.held_keys().contains(&key)) {
                    bail!(
                        "card {} is resolved and nothing launched: {} belongs to flow run {}, which launches it",
                        card.id,
                        i.label,
                        r.id()
                    );
                }
                bail!("no open board card {:?}; it was already resolved", card.id);
            }
            let check_mode = || -> Result<()> {
                if recheck && !self.config().flow.as_ref().is_some_and(|c| c.queue_enabled() && c.launch == Launch::Ask)
                {
                    if self.retire_flow_card(card, "flow.launch is no longer ask")? {
                        self.changed();
                    }
                    bail!("card {} is resolved and nothing launched: flow.launch is no longer ask", card.id);
                }
                Ok(())
            };
            check_mode()?;
            let mut blocked = match &mut live {
                Some(live) => Box::pin(self.launch_blocked(&i, None, live, &own)).await?,
                None => None,
            };
            if recheck {
                let _g = self.lock.lock().await;
                check_mode()?;
                if let Some(LaunchBlock { reason, retry: Some(Retry::Card) }) = &blocked {
                    bail!("card {} is still open: {reason}", card.id);
                }
                let top = self.config();
                if blocked.is_none()
                    && let (Some(cfg), Some(reads), Some(live)) = (&top.flow, capacity_reads, &live)
                {
                    let others = self.open_tickets_but(&own)?;
                    let ready = self.flow_build(&top, cfg, reads, others, &live.closed, &live.sc, Build::Read)?;
                    if ready.active >= ready.max_tickets {
                        blocked = Some(LaunchBlock::held("no ticket slot is free".to_string()));
                    }
                }
                if let Some(block) = blocked {
                    let final_note = format!("not launched: {}", block.reason);
                    resolve(&final_note)?;
                    let why = block.reason;
                    self.flow_event(&format!("Flow did not launch {} from its card: {why}", i.label));
                    bail!("card {} is resolved and nothing launched: {why}", card.id);
                }
            } else if let Some(block) = blocked {
                let why = block.reason;
                self.flow_event(&format!("Flow did not launch {} from its card: {why}", i.label));
                bail!("card {} is resolved and nothing launched: {why}", card.id);
            }
            let prelaunch = if recheck {
                Prelaunch::flow(claim, epic).for_flow_card(card.seq, note.clone())
            } else {
                Prelaunch::flow(claim, epic)
            };
            let (mut launched, moved) = Box::pin(self.launch_unlocked(args, prelaunch)).await?;
            if recheck {
                if launched["cardGone"] == true {
                    bail!("no open board card {:?}; it was already resolved", card.id);
                }
                if launched["openPrHold"] == true {
                    let why = launched["error"].as_str().unwrap_or("held by an open pull request").to_string();
                    resolve(&format!("not launched: {why}"))?;
                    self.flow_event(&format!("Flow did not launch {} from its card: {why}", i.label));
                    bail!("card {} is resolved and nothing launched: {why}", card.id);
                }
                if launched["openPrRetryable"] == true {
                    let why = launched["error"]
                        .as_str()
                        .unwrap_or("open pull request check failed; retry once GitHub responds")
                        .to_string();
                    bail!("card {} is still open: {why}", card.id);
                }
                if launched["ok"] != true {
                    resolve(&note)?;
                }
            }
            drop(held);
            self.move_launched_status(&mut launched, moved).await;
            let mut out = json!({"card": card.id, "launched": launched});
            if let Some(w) = warned.get("profileWarning") {
                out["profileWarning"] = w.clone();
            }
            return Ok(out);
        }
        let key = seen.as_deref().unwrap_or(&pick.key);
        self.store.meta_set(&skip_key(&pick.repo, pick.number), key)?;
        self.unqueue_flow(&node_key(&pick.repo, pick.number));
        drop(g);
        drop(held);
        let next = match Box::pin(self.flow_pick(None)).await {
            Ok(v) => v,
            Err(e) => json!({"error": format!("{e:#}")}),
        };
        Ok(json!({"card": card.id, "skipped": pick.label, "next": next}))
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use crate::config::OptIn;
    use arbitrary::Unstructured;
    use arbtest::arbtest;

    const REPOS: &[&str] = &["acme/widgets", "acme/tools", "acme/gadgets"];
    const MIXED_CASE_REPOS: &[&str] = &["acme/widgets", "Acme/Widgets", "acme/tools", "ACME/TOOLS", "acme/gadgets"];
    const DUE_DATES: &[Option<&str>] =
        &[None, None, Some("2026-11-01T00:00:00Z"), Some("2026-11-15T00:00:00Z"), Some("2026-12-01T00:00:00Z")];
    const CREATED_AT: &[&str] =
        &["2026-10-01T09:00:00Z", "2026-10-02T09:00:00Z", "2026-10-03T09:00:00Z", "2026-10-04T09:00:00Z"];
    const PRIORITY_OPTS: &[Option<&'static str>] = &[Some("high"), Some("medium"), Some("low"), None, Some("urgent")];

    #[test]
    fn a_redacted_blocker_leaves_the_dependency_list_incomplete() {
        let visible = json!({"repository": {"nameWithOwner": "acme/widgets"}, "number": 2, "state": "OPEN"});
        for (total, missing) in [(2, Value::Null), (1, json!({"number": 3}))] {
            let node = json!({"number": 1, "blockedBy": {"totalCount": total, "nodes": [visible, missing]}});
            let read = parse_node("acme/widgets", &node).unwrap();
            assert_eq!(read.blockers.len(), 1);
            assert!(read.more_blockers);
        }
    }

    fn prop<P>(budget_ms: u64, property: P)
    where
        P: FnMut(&mut Unstructured<'_>) -> arbitrary::Result<()>,
    {
        let mut test = arbtest(property).size_min(32).size_max(4096);
        if std::env::var_os("ARBTEST_BUDGET_MS").is_none() {
            test = test.budget_ms(budget_ms);
        }
        test.run();
    }

    fn shuffle<T>(u: &mut Unstructured<'_>, items: &mut [T]) -> arbitrary::Result<()> {
        for i in (1..items.len()).rev() {
            let j = u.int_in_range(0..=i)?;
            items.swap(i, j);
        }
        Ok(())
    }

    fn issue_ref_for(repo: &str, number: u64) -> IssueRef {
        IssueRef {
            repo: repo.to_string(),
            number,
            label: label_of(repo, number),
            url: format!("https://github.com/{repo}/issues/{number}"),
            title: Some(format!("Issue {number}")),
        }
    }

    fn gen_issue(u: &mut Unstructured<'_>, repo: &str, number: u64) -> arbitrary::Result<FlowIssue> {
        let prio = *u.choose(PRIORITY_OPTS)?;
        let milestone = match u.int_in_range(0..=3u8)? {
            0 => None,
            _ => Some(Milestone {
                title: format!("m{}", u.int_in_range(0..=3u8)?),
                due_on: (*u.choose(DUE_DATES)?).map(String::from),
            }),
        };
        let created_at = (*u.choose(CREATED_AT)?).to_string();
        let parent =
            if u.int_in_range(0..=3u8)? == 0 { Some(issue_ref_for(repo, u.int_in_range(1..=20u64)?)) } else { None };
        Ok(FlowIssue {
            repo: repo.to_string(),
            number,
            label: label_of(repo, number),
            url: format!("https://github.com/{repo}/issues/{number}"),
            title: format!("T{}", u.int_in_range(0..=99u8)?),
            priority: prio,
            profile: None,
            milestone,
            created_at,
            parent,
            unblocked_by: Vec::new(),
            wait: None,
            key: format!("k-{repo}-{number}-{}", u.int_in_range(0..=9u8)?),
            node: None,
        })
    }

    fn gen_distinct_issues(u: &mut Unstructured<'_>, max_n: usize) -> arbitrary::Result<Vec<FlowIssue>> {
        let n = u.int_in_range(0..=max_n)?;
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let repo = *u.choose(MIXED_CASE_REPOS)?;
            let number = u.int_in_range(1..=40u64)?;
            if seen.insert(node_key(repo, number)) {
                out.push(gen_issue(u, repo, number)?);
            }
        }
        Ok(out)
    }

    fn issue_ids(list: &[FlowIssue]) -> Vec<(String, u64)> {
        list.iter().map(|i| (i.repo.clone(), i.number)).collect()
    }

    fn blocked_ids(list: &[BlockedIssue]) -> Vec<(String, u64, bool, bool, bool)> {
        list.iter()
            .map(|b| (b.issue.repo.clone(), b.issue.number, b.external, b.more_blockers, b.blocked_label))
            .collect()
    }

    fn assert_sorted_by_queue_order(list: &[FlowIssue]) {
        for pair in list.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert_ne!(queue_order(a, b), Ordering::Greater, "out of order: {a:?} > {b:?}");
            let (ra, rb) = (rank(a.priority), rank(b.priority));
            assert!(ra <= rb);
            if ra == rb {
                match (due(a), due(b)) {
                    (None, Some(_)) => panic!("missing due_on preceded dated milestone: {a:?} before {b:?}"),
                    (Some(da), Some(db)) => assert!(da <= db),
                    _ => {}
                }
                if due(a) == due(b) {
                    assert!(a.created_at <= b.created_at);
                    if a.created_at == b.created_at {
                        let (la, lb) = (a.repo.to_ascii_lowercase(), b.repo.to_ascii_lowercase());
                        assert!(la <= lb);
                        if la == lb {
                            assert!(a.number <= b.number);
                        }
                    }
                }
            }
        }
    }

    fn gen_any_issue(u: &mut Unstructured<'_>, max_num: u64) -> arbitrary::Result<FlowIssue> {
        let repo = *u.choose(MIXED_CASE_REPOS)?;
        let number = u.int_in_range(1..=max_num)?;
        gen_issue(u, repo, number)
    }

    #[test]
    fn queue_order_is_a_strict_weak_order_invariant_to_permutations() {
        prop(40, |u| {
            // Strict weak ordering axioms on arbitrary triples.
            let a = gen_any_issue(u, 10)?;
            let b = gen_any_issue(u, 10)?;
            let c = gen_any_issue(u, 10)?;

            assert_eq!(queue_order(&a, &a), Ordering::Equal);
            assert_eq!(queue_order(&a, &b), queue_order(&b, &a).reverse());
            let (ab, bc, ac) = (queue_order(&a, &b), queue_order(&b, &c), queue_order(&a, &c));
            if ab != Ordering::Greater && bc != Ordering::Greater {
                assert_ne!(ac, Ordering::Greater, "transitivity of <= failed");
                if ab == Ordering::Less || bc == Ordering::Less {
                    assert_eq!(ac, Ordering::Less, "strict transitivity failed");
                } else {
                    assert_eq!(ac, Ordering::Equal, "equivalence transitivity failed");
                }
            }
            if node_key(&a.repo, a.number) != node_key(&b.repo, b.number) {
                assert_ne!(ab, Ordering::Equal, "distinct issues must not tie");
            }

            // Non-key fields never affect ordering.
            let mut a_mut = a.clone();
            a_mut.title = "completely-different-title".into();
            a_mut.label = "other#999".into();
            a_mut.url = "https://example.invalid/x".into();
            a_mut.parent = Some(issue_ref_for("acme/other", 77));
            a_mut.unblocked_by = vec![issue_ref_for("acme/other", 88)];
            a_mut.key = "different-key".into();
            if let Some(ref mut m) = a_mut.milestone {
                m.title = "renamed-milestone".into();
            }
            assert_eq!(queue_order(&a, &a_mut), Ordering::Equal);
            assert_eq!(queue_order(&a_mut, &b), ab);

            // Permutation invariance on unordered distinct issue inputs.
            let issues = gen_distinct_issues(u, 16)?;
            let mut sorted_a = issues.clone();
            sorted_a.sort_by(queue_order);
            for _ in 0..2 {
                let mut permuted = issues.clone();
                shuffle(u, &mut permuted)?;
                permuted.sort_by(queue_order);
                assert_eq!(issue_ids(&permuted), issue_ids(&sorted_a));
            }

            // Label-permutation invariance of `priority(&labels)`.
            let label_pool = [
                "flow",
                "Priority: HIGH",
                "priority:  medium ",
                "priority:low",
                "priority: unknown",
                "blocked: external",
                "bug",
            ];
            let label_n = u.int_in_range(0..=7usize)?;
            let mut labels: Vec<String> = (0..label_n)
                .map(|_| u.choose(&label_pool).map(|s| (*s).to_string()))
                .collect::<arbitrary::Result<_>>()?;
            let p_orig = priority(&labels);
            shuffle(u, &mut labels)?;
            assert_eq!(priority(&labels), p_orig);

            // Stability on equal comparison keys preserves original relative order.
            let dup_n = u.int_in_range(2..=5usize)?;
            let mut dups: Vec<FlowIssue> = (0..dup_n)
                .map(|idx| {
                    let mut x = a.clone();
                    x.title = format!("tag-{idx}");
                    x
                })
                .collect();
            dups.push(b);
            dups.sort_by(queue_order);
            let tags: Vec<&str> = dups.iter().filter_map(|x| x.title.strip_prefix("tag-")).collect();
            let expected_tags: Vec<String> = (0..dup_n).map(|idx| idx.to_string()).collect();
            let expected_refs: Vec<&str> = expected_tags.iter().map(String::as_str).collect();
            assert_eq!(tags, expected_refs);
            Ok(())
        });
    }

    #[test]
    fn queue_order_enforces_stable_priority_due_age_and_tie_hierarchy() {
        prop(40, |u| {
            let mut issues = gen_distinct_issues(u, 18)?;
            issues.sort_by(queue_order);
            assert_sorted_by_queue_order(&issues);
            for pair in issues.windows(2) {
                assert_eq!(queue_order(&pair[0], &pair[1]), Ordering::Less);
            }

            // Explicit pairwise dominance across hierarchy levels.
            let mut hi = gen_any_issue(u, 50)?;
            let mut lo = gen_any_issue(u, 50)?;
            let p_pair = *u.choose(&[
                (Some("high"), Some("medium")),
                (Some("high"), Some("low")),
                (Some("high"), None),
                (Some("medium"), Some("low")),
                (Some("medium"), None),
                (Some("low"), None),
            ])?;
            hi.priority = p_pair.0;
            lo.priority = p_pair.1;
            assert_eq!(queue_order(&hi, &lo), Ordering::Less);

            // Equal priority: dated milestone strictly beats undated/missing milestone regardless of age.
            lo.priority = hi.priority;
            hi.milestone = Some(Milestone { title: "m1".into(), due_on: Some("2026-11-10T00:00:00Z".into()) });
            lo.milestone =
                if u.arbitrary::<bool>()? { None } else { Some(Milestone { title: "m2".into(), due_on: None }) };
            assert_eq!(queue_order(&hi, &lo), Ordering::Less);

            // Equal priority and due_on: earlier created_at wins regardless of repo and number.
            lo.milestone = hi.milestone.clone();
            hi.created_at = "2026-10-01T00:00:00Z".into();
            lo.created_at = "2026-10-02T00:00:00Z".into();
            assert_eq!(queue_order(&hi, &lo), Ordering::Less);
            Ok(())
        });
    }

    #[derive(Clone)]
    struct FlowScenario {
        cfg: FlowConfig,
        covered: CoveredRepos,
        reads: Vec<Read>,
        tickets: Vec<Ticket>,
        closed: HashSet<String>,
        stored_skips: BTreeMap<String, String>,
        unheld_done: BTreeMap<String, Vec<String>>,
        idle: HashSet<String>,
    }

    fn gen_flow_scenario(u: &mut Unstructured<'_>, allow_zero_cap: bool) -> arbitrary::Result<FlowScenario> {
        let repo_count = u.int_in_range(1..=REPOS.len())?;
        let repos: Vec<String> = REPOS[..repo_count].iter().map(|s| (*s).to_string()).collect();
        let mut covered = CoveredRepos::default();
        for r in &repos {
            covered.insert(r.clone());
        }
        let max_tickets = if allow_zero_cap { u.int_in_range(0..=6usize)? } else { u.int_in_range(1..=6usize)? };
        let launch = *u.choose(&[Launch::Ask, Launch::Auto, Launch::Off])?;
        let opt_in = match u.int_in_range(0..=3u8)? {
            0 => None,
            1 => Some(OptIn { label: Some("flow".into()), milestone: None }),
            2 => Some(OptIn { label: None, milestone: Some("v0.1".into()) }),
            _ => Some(OptIn { label: Some("flow".into()), milestone: Some("v0.1".into()) }),
        };
        let cfg = FlowConfig {
            repos: Some(repos.clone()),
            include_repos: Vec::new(),
            exclude_repos: Vec::new(),
            opt_in,
            max_tickets: Some(max_tickets),
            idle_release_minutes: None,
            launch,
            serialize_file_conflicts: false,
        };

        let n = u.int_in_range(0..=16usize)?;
        let mut seen = HashSet::new();
        let mut reads = Vec::with_capacity(n);
        let mut issue_keys = Vec::new();
        for _ in 0..n {
            let repo = u.choose(&repos)?.clone();
            let number = u.int_in_range(1..=30u64)?;
            let nk = node_key(&repo, number);
            if !seen.insert(nk.clone()) {
                continue;
            }
            issue_keys.push((repo.clone(), number));
        }

        let mut stored_skips = BTreeMap::new();
        let mut unheld_done: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut closed_thread_seq = 0usize;

        for (repo, number) in &issue_keys {
            let mut labels = Vec::new();
            if u.int_in_range(0..=4u8)? != 0 {
                labels.push((*u.choose(&["flow", "Flow", "FLOW"])?).to_string());
            }
            match u.int_in_range(0..=4u8)? {
                0 => labels.push((*u.choose(&["priority: high", "Priority: High"])?).to_string()),
                1 => labels.push("priority: medium".into()),
                2 => labels.push("priority: low".into()),
                _ => {}
            }
            if u.int_in_range(0..=5u8)? == 0 {
                labels.push((*u.choose(&[EXTERNAL, "Blocked: External"])?).to_string());
            }
            if u.int_in_range(0..=7u8)? == 0 {
                labels.push((*u.choose(&[BLOCKED_LABEL, "Blocked"])?).to_string());
            }

            let open_blocker_n = if u.int_in_range(0..=3u8)? == 0 { u.int_in_range(1..=2usize)? } else { 0 };
            let mut open_blockers = Vec::new();
            let mut blockers = Vec::new();
            for _ in 0..open_blocker_n {
                let brepo = *u.choose(&["acme/widgets", "acme/tools", "acme/outside"])?;
                let bnum = u.int_in_range(100..=120u64)?;
                let br = issue_ref_for(brepo, bnum);
                open_blockers.push(br.clone());
                blockers.push(Target {
                    to: br,
                    state: Some("open"),
                    source: SOURCE_GITHUB,
                    node: None,
                    created_at: None,
                });
            }
            let mut unblocked_by = Vec::new();
            if u.int_in_range(0..=3u8)? == 0 {
                let cr = issue_ref_for(repo, u.int_in_range(200..=210u64)?);
                unblocked_by.push(cr.clone());
                blockers.push(Target {
                    to: cr,
                    state: Some("closed"),
                    source: SOURCE_GITHUB,
                    node: None,
                    created_at: None,
                });
            }
            let more_blockers = u.int_in_range(0..=9u8)? == 0;
            let unresolved_blockers = if u.int_in_range(0..=9u8)? == 0 { vec!["Phase 9".into()] } else { Vec::new() };

            let parent_ref = if !issue_keys.is_empty() && u.int_in_range(0..=4u8)? == 0 {
                let (pr, pn) = u.choose(&issue_keys)?;
                if pr != repo || pn != number { Some(issue_ref_for(pr, *pn)) } else { None }
            } else {
                None
            };

            let milestone = if u.arbitrary::<bool>()? {
                Some(Milestone {
                    title: format!("v0.{}", u.int_in_range(1..=5u8)?),
                    due_on: (*u.choose(DUE_DATES)?).map(String::from),
                })
            } else {
                None
            };
            let key = format!("key-{repo}-{number}");
            let issue = FlowIssue {
                repo: repo.clone(),
                number: *number,
                label: label_of(repo, *number),
                url: format!("https://github.com/{repo}/issues/{number}"),
                title: format!("Issue {number}"),
                priority: priority(&labels),
                profile: None,
                milestone,
                created_at: (*u.choose(CREATED_AT)?).to_string(),
                parent: parent_ref.clone(),
                unblocked_by,
                wait: None,
                key: key.clone(),
                node: None,
            };

            match u.int_in_range(0..=7u8)? {
                0 => {
                    stored_skips.insert(skip_key(repo, *number), key.clone());
                }
                1 => {
                    stored_skips.insert(skip_key(repo, *number), "stale-key".into());
                }
                _ => {}
            }
            if u.int_in_range(0..=7u8)? == 0 {
                closed_thread_seq += 1;
                let child = format!("mcp:closed-{closed_thread_seq}");
                let map_key =
                    if u.arbitrary::<bool>()? { node_key(repo, *number) } else { issue.label.to_ascii_lowercase() };
                unheld_done.entry(map_key).or_default().push(child);
            }

            reads.push(Read {
                issue,
                state: Some("open"),
                labels,
                body_text: String::new(),
                body_track: None,
                body_touches: Vec::new(),
                body_parsed: ParsedBody::default(),
                open_blockers,
                more_blockers,
                blockers,
                parent: parent_ref.map(|to| Target {
                    to,
                    state: Some("open"),
                    source: SOURCE_GITHUB,
                    node: None,
                    created_at: None,
                }),
                extra_parents: Vec::new(),
                subs: Vec::new(),
                more_subs: false,
                unresolved_blockers,
                pr_stack: Vec::new(),
                issue_open_prs: Vec::new(),
                warnings: Vec::new(),
            });
        }

        let ticket_n = u.int_in_range(0..=7usize)?;
        let mut tickets = Vec::with_capacity(ticket_n);
        let mut closed = HashSet::new();
        for t_idx in 0..ticket_n {
            let (trepo, tnum) = if !issue_keys.is_empty() && u.int_in_range(0..=2u8)? != 0 {
                let (r, num) = u.choose(&issue_keys)?;
                (r.clone(), *num)
            } else {
                let r = *u.choose(&["acme/widgets", "acme/tools", "acme/uncovered"])?;
                (r.to_string(), u.int_in_range(1..=40u64)?)
            };
            let label = label_of(&trepo, tnum);
            let (repo_field, issue_field) = match u.int_in_range(0..=2u8)? {
                0 => (None, Some(format!("{trepo}#{tnum}"))),
                1 => (Some(trepo.clone()), None),
                _ => (None, None),
            };
            let t = Ticket {
                label,
                thread: if u.arbitrary::<bool>()? { Some(format!("mcp:t{t_idx}")) } else { None },
                link: None,
                repo: repo_field,
                project: None,
                issue: issue_field,
                node: None,
                status: "running".into(),
                paused: false,
                binding: None,
            };
            if u.int_in_range(0..=4u8)? == 0
                && let Some((resolved_repo, resolved_num)) = ticket_repo(&covered, &t)
            {
                closed.insert(node_key(&resolved_repo, resolved_num));
            }
            tickets.push(t);
        }

        let mut idle = HashSet::new();
        for thread in tickets.iter().filter_map(|t| t.thread.as_ref()) {
            if u.arbitrary::<bool>()? {
                idle.insert(thread.clone());
            }
        }

        Ok(FlowScenario { cfg, covered, reads, tickets, closed, stored_skips, unheld_done, idle })
    }

    #[test]
    fn plan_flow_is_permutation_invariant_and_enforces_exclusion_invariants() {
        prop(50, |u| {
            let sc = gen_flow_scenario(u, false)?;
            let write = u.arbitrary::<bool>()?;

            let sc_empty = SourceControlEdges::default();
            let owned_empty = OwnedTicketPrs::default();
            let plan = plan_flow(
                &sc.cfg,
                PlanInputs {
                    reads: Reads {
                        reads: sc.reads.clone(),
                        covered: sc.covered.clone(),
                        unreadable: CoveredRepos::default(),
                        unreadable_projects: HashSet::new(),
                        has_unavailable_discovery: false,
                        aliases: std::collections::HashMap::new(),
                        open_prs: BTreeMap::new(),
                        workspaces: BTreeMap::new(),
                        ticketed: Ticketed::default(),
                    },
                    tickets: sc.tickets.clone(),
                    closed: &sc.closed,
                    done: &sc.unheld_done,
                    ended: &[],
                    sc: &sc_empty,
                    owned_prs: &owned_empty,
                    write,
                    cap: usize::MAX,
                    cap_free: usize::MAX,
                    forced: &HashSet::new(),
                    unheld: &HashSet::new(),
                    watchers: &HashSet::new(),
                    members: &RunMembers::default(),
                    idle: &sc.idle,
                },
                |k| Ok(sc.stored_skips.get(k).cloned()),
            )
            .unwrap();
            if !write {
                assert!(plan.meta_ops.is_empty());
            }

            // Permutation invariance over unordered reads AND unordered tickets.
            let mut perm_reads = sc.reads.clone();
            shuffle(u, &mut perm_reads)?;
            let mut perm_tickets = sc.tickets.clone();
            shuffle(u, &mut perm_tickets)?;
            let perm_plan = plan_flow(
                &sc.cfg,
                PlanInputs {
                    reads: Reads {
                        reads: perm_reads,
                        covered: sc.covered.clone(),
                        unreadable: CoveredRepos::default(),
                        unreadable_projects: HashSet::new(),
                        has_unavailable_discovery: false,
                        aliases: std::collections::HashMap::new(),
                        open_prs: BTreeMap::new(),
                        workspaces: BTreeMap::new(),
                        ticketed: Ticketed::default(),
                    },
                    tickets: perm_tickets,
                    closed: &sc.closed,
                    done: &sc.unheld_done,
                    ended: &[],
                    sc: &sc_empty,
                    owned_prs: &owned_empty,
                    write,
                    cap: usize::MAX,
                    cap_free: usize::MAX,
                    forced: &HashSet::new(),
                    unheld: &HashSet::new(),
                    watchers: &HashSet::new(),
                    members: &RunMembers::default(),
                    idle: &sc.idle,
                },
                |k| Ok(sc.stored_skips.get(k).cloned()),
            )
            .unwrap();
            assert_eq!(issue_ids(&plan.view.queue), issue_ids(&perm_plan.view.queue));
            assert_eq!(issue_ids(&plan.view.skipped), issue_ids(&perm_plan.view.skipped));
            assert_eq!(blocked_ids(&plan.view.blocked), blocked_ids(&perm_plan.view.blocked));
            assert_eq!(plan.view.free, perm_plan.view.free);
            let mut run_a: Vec<(String, u64)> = plan.view.running.iter().map(|t| (t.repo.clone(), t.number)).collect();
            let mut run_b: Vec<(String, u64)> =
                perm_plan.view.running.iter().map(|t| (t.repo.clone(), t.number)).collect();
            run_a.sort();
            run_b.sort();
            assert_eq!(run_a, run_b);

            // Sortedness of all three output lists.
            assert_sorted_by_queue_order(&plan.view.queue);
            assert_sorted_by_queue_order(&plan.view.skipped);
            let blocked_issues: Vec<FlowIssue> = plan.view.blocked.iter().map(|b| b.issue.clone()).collect();
            assert_sorted_by_queue_order(&blocked_issues);

            // Exclusion & exact disjoint partition invariants.
            let open_set: HashSet<String> =
                sc.tickets.iter().filter_map(|t| ticket_repo(&sc.covered, t)).map(|(r, n)| node_key(&r, n)).collect();
            let q_set: HashSet<String> = plan.view.queue.iter().map(|i| node_key(&i.repo, i.number)).collect();
            let b_set: HashSet<String> =
                plan.view.blocked.iter().map(|b| node_key(&b.issue.repo, b.issue.number)).collect();
            let s_set: HashSet<String> = plan.view.skipped.iter().map(|i| node_key(&i.repo, i.number)).collect();

            assert_eq!(q_set.len(), plan.view.queue.len());
            assert_eq!(b_set.len(), plan.view.blocked.len());
            assert_eq!(s_set.len(), plan.view.skipped.len());
            assert!(q_set.is_disjoint(&b_set));
            assert!(q_set.is_disjoint(&s_set));
            assert!(b_set.is_disjoint(&s_set));

            let del_ops: HashSet<String> = plan
                .meta_ops
                .iter()
                .filter_map(|op| match op {
                    FlowMetaOp::DelSkip(k) => Some(k.clone()),
                    _ => None,
                })
                .collect();

            for r in &sc.reads {
                let nk = node_key(&r.issue.repo, r.issue.number);
                let has_opt_in = matches_opt_in(sc.cfg.opt_in.as_ref(), r, false);
                let in_progress = open_set.contains(&nk);
                let parent_in_progress =
                    r.issue.parent.as_ref().is_some_and(|p| open_set.contains(&node_key(&p.repo, p.number)));

                if !has_opt_in || in_progress || parent_in_progress {
                    assert!(!q_set.contains(&nk), "{nk} must be excluded from queue");
                    assert!(!b_set.contains(&nk), "{nk} must be excluded from blocked");
                    assert!(!s_set.contains(&nk), "{nk} must be excluded from skipped");
                    continue;
                }

                let external = r.labels.iter().any(|l| l.eq_ignore_ascii_case(EXTERNAL));
                let blocked_label = has_blocked_label(&r.labels);
                let is_blocked = external
                    || blocked_label
                    || !r.open_blockers.is_empty()
                    || r.more_blockers
                    || !r.unresolved_blockers.is_empty();
                if is_blocked {
                    assert!(b_set.contains(&nk), "blocked issue {nk} missing from blocked");
                    assert!(!q_set.contains(&nk) && !s_set.contains(&nk));
                    continue;
                }

                let sk = skip_key(&r.issue.repo, r.issue.number);
                let has_unheld = sc.unheld_done.contains_key(&nk)
                    || sc.unheld_done.contains_key(&r.issue.label.to_ascii_lowercase());
                let exact_skip = sc.stored_skips.get(&sk).is_some_and(|k| *k == r.issue.key);
                let stale_skip = sc.stored_skips.get(&sk).is_some_and(|k| *k != r.issue.key);

                if has_unheld || exact_skip {
                    assert!(s_set.contains(&nk), "skipped issue {nk} missing from skipped");
                    assert!(!q_set.contains(&nk) && !b_set.contains(&nk));
                } else {
                    assert!(q_set.contains(&nk), "ready issue {nk} missing from queue");
                    assert!(!b_set.contains(&nk) && !s_set.contains(&nk));
                    if write && stale_skip {
                        assert!(del_ops.contains(&sk), "stale skip {sk} should be cleaned up on write");
                    }
                }
            }
            Ok(())
        });
    }

    #[test]
    fn plan_flow_and_plan_picks_enforce_capacity_caps() {
        prop(50, |u| {
            let mut sc = gen_flow_scenario(u, true)?;
            sc.cfg.launch = *u.choose(&[Launch::Ask, Launch::Auto])?;

            let cap = u.int_in_range(1..=8usize)?;
            let sc_empty = SourceControlEdges::default();
            let owned_empty = OwnedTicketPrs::default();
            let plan = plan_flow(
                &sc.cfg,
                PlanInputs {
                    reads: Reads {
                        reads: sc.reads.clone(),
                        covered: sc.covered.clone(),
                        unreadable: CoveredRepos::default(),
                        unreadable_projects: HashSet::new(),
                        has_unavailable_discovery: false,
                        aliases: std::collections::HashMap::new(),
                        open_prs: BTreeMap::new(),
                        workspaces: BTreeMap::new(),
                        ticketed: Ticketed::default(),
                    },
                    tickets: sc.tickets.clone(),
                    closed: &sc.closed,
                    done: &sc.unheld_done,
                    ended: &[],
                    sc: &sc_empty,
                    owned_prs: &owned_empty,
                    write: false,
                    cap,
                    cap_free: cap.saturating_sub(sc.tickets.len()),
                    forced: &HashSet::new(),
                    unheld: &HashSet::new(),
                    watchers: &HashSet::new(),
                    members: &RunMembers::default(),
                    idle: &sc.idle,
                },
                |k| Ok(sc.stored_skips.get(k).cloned()),
            )
            .unwrap();
            let view = &plan.view;

            // Independently derive expected running tickets from inputs (covered and not closed).
            let is_idle = |t: &Ticket| t.thread.as_ref().is_some_and(|thread| sc.idle.contains(thread));
            let (expected_running, expected_idle): (Vec<(String, u64)>, Vec<bool>) = sc
                .tickets
                .iter()
                .filter_map(|t| {
                    let (repo, number) = ticket_repo(&sc.covered, t)?;
                    if !sc.covered.contains(&repo) || sc.closed.contains(&node_key(&repo, number)) {
                        return None;
                    }
                    Some(((repo, number), is_idle(t)))
                })
                .unzip();
            let expected_ambiguous = sc
                .tickets
                .iter()
                .filter(|t| {
                    ticket_repo(&sc.covered, t).is_none()
                        && !is_idle(t)
                        && t.issue.is_none()
                        && t.repo.is_none()
                        && t.label.rsplit_once('#').is_some_and(|(name, num)| {
                            num.parse::<u64>().is_ok() && sc.covered.is_ambiguous_short(name)
                        })
                })
                .count();
            let actual_running: Vec<(String, u64)> =
                view.running.iter().map(|rt| (rt.repo.clone(), rt.number)).collect();
            assert_eq!(actual_running, expected_running);

            // Running count and free-slot capacity bounds derived from input tickets.
            let max_tickets = sc.cfg.max_tickets.unwrap_or(0);
            let in_flow = |repo: &str, number: u64| {
                let read = sc.reads.iter().find(|r| r.issue.repo == repo && r.issue.number == number);
                read.is_none_or(|r| {
                    let opt = sc.cfg.opt_in.as_ref();
                    let label = opt.and_then(|o| o.label.as_ref());
                    let milestone = opt.and_then(|o| o.milestone.as_ref());
                    label.is_none_or(|want| r.labels.iter().any(|l| l.eq_ignore_ascii_case(want)))
                        && milestone.is_none_or(|want| r.issue.milestone.as_ref().is_some_and(|m| m.title == *want))
                })
            };
            let expected_uncounted: Vec<Option<Uncounted>> = expected_running
                .iter()
                .zip(&expected_idle)
                .map(|((repo, number), idle)| match (in_flow(repo, *number), idle) {
                    (false, _) => Some(Uncounted::NotInFlow),
                    (true, idle) => idle.then_some(Uncounted::Idle),
                })
                .collect();
            let actual_uncounted: Vec<Option<Uncounted>> = view.running.iter().map(|rt| rt.uncounted).collect();
            assert_eq!(actual_uncounted, expected_uncounted);
            let occupied = expected_uncounted.iter().filter(|u| u.is_none()).count() + expected_ambiguous;
            let cap_free = cap.saturating_sub(sc.tickets.len());
            let expected_free = max_tickets.saturating_sub(occupied).min(cap_free);
            assert_eq!(view.max_tickets, max_tickets);
            assert_eq!(view.max_tickets_total, cap);
            assert_eq!(view.free, expected_free);
            assert!(view.free <= max_tickets);
            assert!(view.free <= cap_free);
            if occupied >= max_tickets || sc.tickets.len() >= cap {
                assert_eq!(view.free, 0);
            } else if max_tickets - occupied <= cap_free {
                assert_eq!(occupied + view.free, max_tickets);
            } else {
                assert_eq!(sc.tickets.len() + view.free, cap);
            }

            // Generate existing flow cards (ready, stale, duplicates, or non-existent).
            let card_n = u.int_in_range(0..=8usize)?;
            let mut cards = Vec::with_capacity(card_n);
            for idx in 0..card_n {
                let pick = if !view.queue.is_empty() && u.int_in_range(0..=2u8)? != 0 {
                    let q = u.choose(&view.queue)?;
                    FlowPick {
                        repo: q.repo.clone(),
                        number: q.number,
                        label: q.label.clone(),
                        url: q.url.clone(),
                        title: q.title.clone(),
                        key: q.key.clone(),
                        node: q.node.clone(),
                    }
                } else {
                    let repo = (*u.choose(REPOS)?).to_string();
                    let number = u.int_in_range(50..=70u64)?;
                    FlowPick {
                        label: label_of(&repo, number),
                        url: format!("https://github.com/{repo}/issues/{number}"),
                        title: format!("Stale {number}"),
                        key: "stale".into(),
                        node: None,
                        repo,
                        number,
                    }
                };
                cards.push((format!("a{idx}"), pick));
            }
            let most = *u.choose(&[None, Some(0), Some(1), Some(2), Some(5)])?;
            let pp = plan_picks(sc.cfg.launch, &view.queue, &cards, view.free, most, None);

            // Every card is either kept or retired exactly once.
            assert_eq!(pp.offered.len() + pp.retire.len(), cards.len());
            let retired_idxs: HashSet<usize> = pp.retire.iter().map(|(i, _)| *i).collect();
            assert_eq!(retired_idxs.len(), pp.retire.len());

            // Strict capacity caps anchored to the input-derived free budget.
            assert!(pp.offered.len() <= expected_free);
            assert!(pp.offered.len() + pp.picks.len() <= expected_free);
            assert!(pp.offered.len() + pp.picks.len() <= max_tickets);
            assert!(pp.offered.len() + pp.picks.len() <= cap_free);
            assert!(pp.picks.len() <= most.unwrap_or(usize::MAX));
            assert!(pp.picks.len() <= view.queue.len());
            if occupied <= max_tickets {
                assert!(occupied + pp.offered.len() + pp.picks.len() <= max_tickets);
            }
            if expected_free == 0 {
                assert!(pp.offered.is_empty() && pp.picks.is_empty());
            }

            if sc.cfg.launch == Launch::Auto {
                assert!(pp.offered.is_empty());
                assert_eq!(pp.retire.len(), cards.len());
                assert!(pp.retire.iter().all(|(_, note)| *note == "flow.launch is auto"));
                let want = view.free.min(most.unwrap_or(usize::MAX)).min(view.queue.len());
                assert_eq!(issue_ids(&pp.picks), issue_ids(&view.queue[..want]));
            } else {
                for (p, _) in &pp.offered {
                    assert!(view.queue.iter().any(|i| same(p, i)), "kept non-ready card {p:?}");
                }
                for (idx, note) in &pp.retire {
                    let (_, p) = &cards[*idx];
                    if *note == "no longer ready" {
                        assert!(!view.queue.iter().any(|i| same(p, i)));
                    }
                }
                // Picks are disjoint from kept offered cards and are the exact highest-priority prefix.
                for pick in &pp.picks {
                    assert!(!pp.offered.iter().any(|(p, _)| same(p, pick)));
                }
                let room = view.free.saturating_sub(pp.offered.len()).min(most.unwrap_or(usize::MAX));
                let expected: Vec<FlowIssue> = view
                    .queue
                    .iter()
                    .filter(|i| !pp.offered.iter().any(|(p, _)| same(p, i)))
                    .take(room)
                    .cloned()
                    .collect();
                assert_eq!(issue_ids(&pp.picks), issue_ids(&expected));
            }
            Ok(())
        });
    }

    #[test]
    fn body_track_hook_and_parent_cycles_resolve_deterministically() {
        let mut g = GraphBuild::default();
        let tracked: HashSet<String> = ["acme/widgets".into()].into_iter().collect();
        let make = |n: u64, labels: &[&str], body_track: Option<&str>, parent: Option<u64>| Read {
            issue: FlowIssue {
                repo: "acme/widgets".into(),
                number: n,
                label: label_of("acme/widgets", n),
                url: format!("https://github.com/acme/widgets/issues/{n}"),
                title: format!("Issue {n}"),
                priority: None,
                profile: None,
                milestone: None,
                created_at: "2026-10-01T00:00:00Z".into(),
                parent: parent.map(|p| issue_ref_for("acme/widgets", p)),
                unblocked_by: Vec::new(),
                wait: None,
                key: format!("k-{n}"),
                node: None,
            },
            state: Some("open"),
            labels: labels.iter().map(|s| (*s).to_string()).collect(),
            body_text: String::new(),
            body_track: body_track.map(String::from),
            body_touches: Vec::new(),
            body_parsed: ParsedBody::default(),
            open_blockers: Vec::new(),
            more_blockers: false,
            blockers: Vec::new(),
            parent: parent.map(|p| Target {
                to: issue_ref_for("acme/widgets", p),
                state: Some("open"),
                source: SOURCE_GITHUB,
                node: None,
                created_at: None,
            }),
            extra_parents: Vec::new(),
            subs: Vec::new(),
            more_subs: false,
            unresolved_blockers: Vec::new(),
            pr_stack: Vec::new(),
            issue_open_prs: Vec::new(),
            warnings: Vec::new(),
        };
        g.read(make(1, &[], Some("flow-dag"), None), None, &tracked);
        g.read(make(2, &["track: explicit"], Some("ignored-body"), None), None, &tracked);
        // Parent cycle 3 <-> 4 terminates deterministically at lowest issue number.
        g.read(make(3, &[], None, Some(4)), None, &tracked);
        g.read(make(4, &[], None, Some(3)), None, &tracked);
        let built = g.finish();
        let by_id = |id: &str| built.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!((by_id("acme/widgets#1").track.as_str(), by_id("acme/widgets#1").track_by), ("flow-dag", "label"));
        assert_eq!((by_id("acme/widgets#2").track.as_str(), by_id("acme/widgets#2").track_by), ("explicit", "label"));
        assert_eq!((by_id("acme/widgets#3").track.as_str(), by_id("acme/widgets#3").track_by), ("widgets#3", "epic"));
        assert_eq!((by_id("acme/widgets#4").track.as_str(), by_id("acme/widgets#4").track_by), ("widgets#3", "epic"));
    }

    fn dag_read(n: u64, parent: Option<u64>, blocked_by: &[u64]) -> Read {
        let target = |to: u64| Target {
            to: issue_ref_for("acme/widgets", to),
            state: Some("open"),
            source: SOURCE_GITHUB,
            node: None,
            created_at: None,
        };
        Read {
            issue: FlowIssue {
                repo: "acme/widgets".into(),
                number: n,
                label: label_of("acme/widgets", n),
                url: format!("https://github.com/acme/widgets/issues/{n}"),
                title: format!("Issue {n}"),
                priority: None,
                profile: None,
                milestone: None,
                created_at: "2026-10-01T00:00:00Z".into(),
                parent: parent.map(|p| issue_ref_for("acme/widgets", p)),
                unblocked_by: Vec::new(),
                wait: None,
                key: format!("k-{n}"),
                node: None,
            },
            state: Some("open"),
            labels: Vec::new(),
            body_text: String::new(),
            body_track: None,
            body_touches: Vec::new(),
            body_parsed: ParsedBody::default(),
            open_blockers: blocked_by.iter().map(|&b| issue_ref_for("acme/widgets", b)).collect(),
            more_blockers: false,
            blockers: blocked_by.iter().map(|&b| target(b)).collect(),
            parent: parent.map(target),
            extra_parents: Vec::new(),
            subs: Vec::new(),
            more_subs: false,
            unresolved_blockers: Vec::new(),
            pr_stack: Vec::new(),
            issue_open_prs: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn dag_warnings(reads: Vec<Read>) -> (Vec<String>, Vec<(String, usize)>) {
        let mut g = GraphBuild::default();
        let tracked: HashSet<String> = ["acme/widgets".into()].into_iter().collect();
        for r in reads {
            g.read(r, None, &tracked);
        }
        let built = g.finish();
        let graph = built.warnings.iter().filter(|w| w.kind == WARN_CYCLE).map(|w| w.message.clone()).collect();
        let nodes = built
            .nodes
            .iter()
            .map(|n| (n.id.clone(), n.warnings.iter().filter(|w| w.kind == WARN_CYCLE).count()))
            .filter(|(_, c)| *c > 0)
            .collect();
        (graph, nodes)
    }

    #[test]
    fn an_epic_blocked_by_its_own_sub_issues_is_no_cycle() {
        let (graph, nodes) = dag_warnings(vec![
            dag_read(1, None, &[2, 3]),
            dag_read(2, Some(1), &[]),
            dag_read(3, Some(1), &[2]),
            dag_read(4, Some(2), &[]),
        ]);
        assert!(graph.is_empty(), "{graph:?}");
        assert!(nodes.is_empty(), "{nodes:?}");
    }

    #[test]
    fn a_sub_issue_blocked_by_its_epic_or_ancestor_is_a_graph_cycle() {
        let (graph, nodes) = dag_warnings(vec![dag_read(1, None, &[]), dag_read(2, Some(1), &[1])]);
        assert_eq!(graph, ["Graph cycle: widgets#1 -> widgets#2 -> widgets#1"]);
        assert_eq!(nodes, [("acme/widgets#1".to_string(), 1), ("acme/widgets#2".to_string(), 1)]);

        let (graph, nodes) =
            dag_warnings(vec![dag_read(1, None, &[]), dag_read(2, Some(1), &[]), dag_read(3, Some(2), &[1])]);
        assert_eq!(graph, ["Graph cycle: widgets#1 -> widgets#2 -> widgets#3 -> widgets#1"]);
        assert_eq!(nodes.len(), 3, "{nodes:?}");
    }

    #[test]
    fn a_closed_epic_listed_as_its_sub_issues_blocker_is_no_cycle() {
        let mut epic = dag_read(1, None, &[]);
        epic.state = Some("closed");
        let (graph, nodes) = dag_warnings(vec![epic, dag_read(2, Some(1), &[1, 3]), dag_read(3, None, &[])]);
        assert!(graph.is_empty(), "{graph:?}");
        assert!(nodes.is_empty(), "{nodes:?}");
    }

    #[test]
    fn a_pr_stack_through_a_closed_issue_still_closes_a_graph_cycle() {
        let mut g = GraphBuild::default();
        let tracked: HashSet<String> = ["acme/widgets".into()].into_iter().collect();
        let mut closed = dag_read(20, None, &[]);
        closed.state = Some("closed");
        for r in [dag_read(10, None, &[]), dag_read(11, Some(10), &[]), closed] {
            g.read(r, None, &tracked);
        }
        let key = |n: u64| node_key("acme/widgets", n);
        g.add_edge(key(11), PR_STACK, key(20), SOURCE_GIT);
        g.add_edge(key(20), PR_STACK, key(10), SOURCE_GIT);
        let built = g.finish();
        let cycles: Vec<&str> =
            built.warnings.iter().filter(|w| w.kind == WARN_CYCLE).map(|w| w.message.as_str()).collect();
        assert_eq!(cycles, ["Graph cycle: widgets#10 -> widgets#11 -> widgets#20 -> widgets#10"]);
    }

    #[test]
    fn dependency_and_parent_cycles_are_still_named_on_their_own() {
        let (graph, _) = dag_warnings(vec![dag_read(1, None, &[2]), dag_read(2, None, &[1])]);
        assert_eq!(graph, ["Dependency cycle: widgets#1 -> widgets#2 -> widgets#1"]);
        let (graph, _) = dag_warnings(vec![dag_read(1, Some(2), &[]), dag_read(2, Some(1), &[])]);
        assert_eq!(graph.len(), 1, "{graph:?}");
        assert!(graph[0].starts_with("Parent cycle: "), "{graph:?}");
    }

    #[test]
    fn owned_ticket_prs_exempts_only_the_matching_active_ticket_issue_and_repo() {
        let mut entry = OwnedPrEntry { ticket_node: Some("I_w42".into()), ..OwnedPrEntry::default() };
        entry.prs.insert(("acme/widgets".into(), 100));
        entry.branches.insert(("acme/widgets".into(), "feat/42".into()));
        let mut by_issue = HashMap::new();
        by_issue.insert(node_key("acme/widgets", 42), vec![entry]);
        let owned = OwnedTicketPrs { by_issue };
        let aliases = HashMap::new();

        let make_pr = |repo: &str, number: u64, fork: bool, branch: &str| CandidateOpenPr {
            repo: repo.into(),
            number,
            url: format!("https://github.com/{repo}/pull/{number}"),
            draft: false,
            author: Some("bot".into()),
            title: None,
            is_cross_repository: fork,
            head_ref_name: branch.into(),
        };

        // Positive case: active ticket for acme/widgets#42 owns acme/widgets#100 (and same-repo branch).
        assert!(owned.owns(
            &node_key("acme/widgets", 42),
            Some("I_w42"),
            &make_pr("acme/widgets", 100, false, "other"),
            &aliases
        ));
        assert!(owned.owns(
            &node_key("acme/widgets", 42),
            Some("I_w42"),
            &make_pr("acme/widgets", 101, false, "feat/42"),
            &aliases
        ));

        // Negative cases:
        // 1. Fork PR with matching branch name is NOT exempted.
        assert!(!owned.owns(
            &node_key("acme/widgets", 42),
            Some("I_w42"),
            &make_pr("acme/widgets", 101, true, "feat/42"),
            &aliases
        ));
        // 2. Different issue in same repo is NOT exempted.
        assert!(!owned.owns(
            &node_key("acme/widgets", 43),
            Some("I_w43"),
            &make_pr("acme/widgets", 100, false, "feat/42"),
            &aliases
        ));
        // 3. Same issue number in a different repo is NOT exempted.
        assert!(!owned.owns(
            &node_key("acme/tools", 42),
            Some("I_t42"),
            &make_pr("acme/widgets", 100, false, "feat/42"),
            &aliases
        ));
        // 4. Same PR number in a different repo is NOT exempted for acme/widgets#42.
        assert!(!owned.owns(
            &node_key("acme/widgets", 42),
            Some("I_w42"),
            &make_pr("acme/tools", 100, false, "feat/42"),
            &aliases
        ));
        // 5. Mismatched node ID on the same slug is NOT exempted.
        assert!(!owned.owns(
            &node_key("acme/widgets", 42),
            Some("I_moved"),
            &make_pr("acme/widgets", 100, false, "feat/42"),
            &aliases
        ));
    }

    #[test]
    fn next_page_cursor_rejects_null_connection_and_missing_has_next_page() {
        assert!(next_page_cursor(&Value::Null, "closedByPullRequestsReferences").is_err());
        assert!(next_page_cursor(&json!({}), "closedByPullRequestsReferences").is_err());
        assert!(next_page_cursor(&json!({"pageInfo": {}}), "timelineItems").is_err());
        assert!(next_page_cursor(&json!({"pageInfo": {"hasNextPage": "true"}}), "timelineItems").is_err());
        assert!(next_page_cursor(&json!({"pageInfo": {"hasNextPage": true}}), "timelineItems").is_err());
        assert_eq!(next_page_cursor(&json!({"pageInfo": {"hasNextPage": false}}), "timelineItems").unwrap(), None);
        assert_eq!(
            next_page_cursor(&json!({"pageInfo": {"hasNextPage": true, "endCursor": "c2"}}), "timelineItems").unwrap(),
            Some("c2".to_string())
        );
    }
}
