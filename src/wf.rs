use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::board::{
    BOARD, Blocker, CardWatch, CardWorker, LaunchArgs, NO_BUTTONS, NewCard, Remotes, ThreadRead, WatchCause,
    checked_ask, checked_cause, checked_identity, checked_options, has_action_line, identity_args, reply_options,
    with_ask,
};
use crate::clock::{Clock, iso, local_clock, minutes_since};
use crate::codehost::CodeHost;
use crate::config::{CLOSING, Config, LinkParams, UP_KINDS};
use crate::escalate::{CardEscalation, EscalationReason};
use crate::github::GitHub;
use crate::harness::{Delivery, HarnessError, Message, ReadThread, Thread, to_json};
use crate::issues::{FileIssuesArgs, IssueArgs, IssueStatusArgs};
use crate::merge::MergeArgs;
use crate::reach::{Reach, ReachPoint};
use crate::sentinels::{Sentinel, Sentinels};
use crate::store::{Bind, Escalation, Identity, LEGACY_LAUNCH_ID, Link, LinkClose, Pending, PrBrief, Store};
use crate::t3::T3Client;
use crate::tokens::{T3Tokens, TokenSource};
use crate::usage::UsageSource;

pub const ACTIVE: &[&str] = &["preparing", "queued", "starting", "running"];
pub const ENDED_BADLY: &[&str] = &["failed", "interrupted", "cancelled"];
pub const WATCHER: &str = "inspan";
pub const LEGACY_WATCHER: &str = "t3cm";
const OPTION_KINDS: &[&str] = &["gate", "blocker", "report"];
pub const LAST_PASS: &str = "watcher_last_pass";
pub(crate) const NO_CALLER: &str = "wf needs the caller's T3 thread id: connect with the X-T3-Thread header \
(Claude Code: X-T3-Thread: ${T3CODE_THREAD_ID}) or pass `thread` to execute";

pub fn waiting_ids() -> Vec<String> {
    ['a', 'b', 'c', 'd'].iter().flat_map(|c| (1..=9).map(move |n| format!("{c}{n}"))).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InitArgs {
    role: String,
    label: Option<String>,
    #[serde(default)]
    root: bool,
    issue: Option<String>,
    #[serde(rename = "parentIssue")]
    parent_issue: Option<String>,
    part: Option<String>,
    profile: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenChildArgs {
    role: String,
    label: String,
    issue: Option<String>,
    #[serde(rename = "parentIssue")]
    parent_issue: Option<String>,
    part: Option<String>,
    pr: Option<PrBrief>,
    profile: Option<String>,
    plan: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JoinArgs {
    parent: String,
    label: String,
    role: String,
    down: Option<i64>,
    miss: Option<i64>,
    stall: Option<i64>,
    issue: Option<String>,
    #[serde(rename = "parentIssue")]
    parent_issue: Option<String>,
    part: Option<String>,
    #[serde(rename = "launchId")]
    launch_id: Option<String>,
    profile: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct RememberOpened {
    pub prev_pr: Option<crate::store::LinkPr>,
    pub repo: String,
    pub number: u64,
    pub head: String,
    pub no_ci: bool,
}

pub(crate) struct ExpectedBinding {
    pub parent: String,
    pub opened_seq: Option<i64>,
    pub binding: i64,
    pub ticket: Option<(String, Option<i64>, i64)>,
    pub allow_adopted: bool,
    pub github_app: Option<Option<crate::config::GithubAppConfig>>,
    pub expect_refused: Option<(String, Option<String>)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SendArgs {
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) body: String,
    #[serde(default)]
    pub(crate) ask: Option<String>,
    #[serde(default)]
    pub(crate) cause: Option<String>,
    pub(crate) gate: Option<String>,
    pub(crate) wake: Option<bool>,
    pub(crate) options: Option<Vec<String>>,
    #[serde(default, rename = "readyAt")]
    pub(crate) ready_at: Option<String>,
    #[serde(default, rename = "readyWhen")]
    pub(crate) ready_when: Option<String>,
    #[serde(default)]
    pub(crate) plan: Option<String>,
    #[serde(skip)]
    pub(crate) expect_pr: Option<Option<crate::store::LinkPr>>,
    #[serde(skip)]
    pub(crate) expect_binding: Option<ExpectedBinding>,
    #[serde(skip)]
    pub(crate) worker_gate_pr: Option<(String, u64)>,
    #[serde(skip)]
    pub(crate) remember_opened: Option<RememberOpened>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardReplyArgs {
    card: String,
    ask: String,
    body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviveCardArgs {
    card: String,
    answer: String,
    #[serde(default)]
    msg: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyArgs {
    #[serde(default)]
    to: Option<String>,
    body: String,
    #[serde(default)]
    reopen: bool,
    #[serde(default)]
    ask: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GateArgs {
    open: Option<String>,
    #[serde(default)]
    clear: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct PauseArgs {
    child: Option<String>,
    paused: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChildArgs {
    child: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandleArgs {
    handle: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct BoardArgs {
    #[serde(default)]
    all: bool,
    parent: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerArgs {
    id: String,
    text: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct CardsArgs {
    #[serde(default)]
    all: bool,
    context: Option<String>,
    projects: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct UsageStatsArgs {
    window: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FlowArgs {
    #[serde(default)]
    graph: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FeedArgs {
    limit: Option<usize>,
    context: Option<String>,
    projects: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PickArgs {
    pool: String,
    #[serde(rename = "avoidDriver")]
    avoid_driver: Option<String>,
    #[serde(rename = "avoidFamily")]
    avoid_family: Option<String>,
    #[serde(rename = "avoidDrivers")]
    avoid_drivers: Option<Vec<String>>,
    #[serde(rename = "avoidFamilies")]
    avoid_families: Option<Vec<String>>,
    needs: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PickedArgs {
    pick: i64,
    thread: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdoptArgs {
    from: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitAddArgs {
    text: String,
    from: Option<String>,
    link: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitResolveArgs {
    id: String,
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ThemeProposeArgs {
    theme: Value,
    #[serde(default)]
    based_on: Option<String>,
}

fn parse<T: DeserializeOwned>(method: &str, args: Value) -> Result<T> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| anyhow!("wf.{method}: {e}"))
}

pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

pub(crate) fn thread_is_busy(th: &Thread) -> bool {
    let status = th.status.as_str();
    ACTIVE.contains(&status)
        || status == "waiting"
        || th.blocked_on_thread_wait == Some(true)
        || th.pending_background_tasks.as_ref().is_some_and(|t| !t.is_empty())
        || th.pending_request_count.is_some_and(|n| n > 0)
}

pub(crate) fn thread_awaits_input(th: &Thread) -> bool {
    let own_wait =
        th.blocked_on_thread_wait == Some(true) || th.pending_background_tasks.as_ref().is_some_and(|t| !t.is_empty());
    th.pending_request_count.is_some_and(|n| n > 0) || (th.status == "waiting" && !own_wait)
}

pub(crate) fn thread_is_stopped(th: &Thread) -> bool {
    const TERMINAL: &[&str] = &["idle", "completed", "interrupted", "failed", "cancelled", "rolled_back"];
    let no_wait = th.blocked_on_thread_wait == Some(false);
    let no_bg = th.pending_background_tasks.as_ref().is_some_and(Vec::is_empty);
    let no_req = th.pending_request_count == Some(0);
    TERMINAL.contains(&th.status.as_str()) && no_wait && no_bg && no_req
}

pub(crate) fn count(v: &Value) -> i64 {
    match v {
        Value::Array(a) => a.len() as i64,
        Value::Number(n) => n.as_i64().unwrap_or(0),
        other => truthy(other) as i64,
    }
}

fn quote_label(label: &str) -> String {
    if label.is_empty() || label.chars().any(|c| c.is_whitespace() || c == '"' || c == ']') {
        Value::String(label.into()).to_string()
    } else {
        label.into()
    }
}

pub(crate) fn child_join_call(
    parent: &str,
    label: &str,
    role: &str,
    params: LinkParams,
    id: &Identity,
    profile: Option<&str>,
    launch_id: Option<&str>,
) -> String {
    format!(
        "async () => wf.join({{ parent: {}, label: {}, role: {}, down: {}, miss: {}, stall: {}{}{}{} }})",
        json!(parent),
        json!(label),
        json!(role),
        params.down,
        params.miss,
        params.stall,
        identity_args(id),
        crate::board::profile_arg(profile),
        crate::board::launch_id_arg(launch_id)
    )
}

fn launch_failure(r: &Value, fallback: &str) -> String {
    let error = r["error"].as_str().unwrap_or(fallback);
    match &r["card"] {
        Value::Null => error.to_string(),
        card => format!("{error} (recorded as board card {card})"),
    }
}

fn watcher_wake(item: &crate::store::OutboxItem) -> bool {
    ["nudge", "escalate"].iter().any(|k| item.text.starts_with(&format!("[inspan {k} from=")))
}

fn snoozed_wake(item: &crate::store::OutboxItem, snoozed: &HashSet<String>) -> bool {
    let is = |k: &str| item.text.starts_with(&format!("[inspan {k} from="));
    (is("nudge") && snoozed.contains(&item.to))
        || (is("escalate") && snoozed.iter().any(|c| crate::store::escalation_about(&item.text, c)))
}

pub fn header(kind: &str, from: &str, handle: &str, gate: Option<&str>) -> String {
    let gate = gate.map(|g| format!(" gate={g}")).unwrap_or_default();
    format!("[inspan {kind} from={} msg={handle}{gate}]", quote_label(from))
}

pub const LINK_HEADING: &str = "## inspan link";
const LINK_HEADINGS: [&str; 3] = [LINK_HEADING, "## t3-codemode link", "## t3-workflow link"];

pub(crate) struct JoinTarget {
    pub parent: String,
    pub label: String,
    pub launch_id: Option<String>,
    pub worker: bool,
}

pub fn join_target(message: &str) -> Option<(String, String)> {
    child_target(message).map(|target| (target.parent, target.label))
}

pub(crate) fn child_target(message: &str) -> Option<JoinTarget> {
    let json_string = |s: &str| {
        let mut it = serde_json::Deserializer::from_str(s).into_iter::<String>();
        let v = it.next()?.ok()?;
        Some((v, s[it.byte_offset()..].to_string()))
    };
    let block = LINK_HEADINGS
        .iter()
        .filter_map(|h| message.rfind(&format!("{h}\n")).map(|at| &message[at + h.len() + 1..]))
        .min_by_key(|block| block.len())?;
    let (_, rest) = block.split_once("async () => wf.join({ parent: ")?;
    let (parent, rest) = json_string(rest)?;
    let (label, rest) = json_string(rest.strip_prefix(", label: ")?)?;
    let launch_id =
        rest.lines().next()?.rsplit_once(", launchId: ").and_then(|(_, id)| json_string(id).map(|(id, _)| id));
    let worker = rest.starts_with(", role: \"worker\",");
    Some(JoinTarget { parent, label, launch_id, worker })
}

pub fn capped(body: &str, handle: &str, cap: usize) -> String {
    let n = body.chars().count();
    if n <= cap {
        return body.to_string();
    }
    let head: String = body.chars().take(cap).collect();
    format!("{}\n... ({} more chars; full: wf.show(\"{handle}\"))", head.trim_end(), n - cap)
}

pub const HANDLED: &str = "handled";
const RELAY_GATE: &str = "relay:";
const BLOCKER_GATE: &str = "relay:blocker";
pub(crate) const REPORTED_AGAIN: &str = "the ticket reported again";

fn is_delivery_gate(g: &str) -> bool {
    g == "merge" || g.starts_with("delivery:")
}

fn ask_line(body: &str, asked: bool) -> usize {
    if asked { body.lines().next().map_or(0, |l| l.chars().count()) } else { 0 }
}

fn relays(kind: &str, gate: Option<&str>) -> bool {
    kind == "blocker" || (kind == "gate" && !gate.is_some_and(is_delivery_gate))
}

fn is_stage_answer(answer: &str) -> bool {
    let is_id = |id: &str| !id.is_empty() && !id.contains(char::is_whitespace);
    match answer.strip_prefix("skip ") {
        Some(id) => is_id(id),
        None => answer.replace(" and ", ", ").split(", ").all(is_id),
    }
}

struct Asked {
    kind: String,
    gate: Option<String>,
    body: String,
    options: Option<Vec<String>>,
}

fn warn_long_options(out: &mut Value, a: Asked) {
    let shown = out.get("options").and_then(|o| serde_json::from_value::<Vec<String>>(o.clone()).ok());
    let given = || a.options.as_ref().map(|g| g.iter().map(|o| o.trim().to_string()).collect());
    let parsed = || OPTION_KINDS.contains(&a.kind.as_str()).then(|| crate::board::reply_options(&a.body));
    let mut opts = shown.or_else(given).or_else(parsed).unwrap_or_default();
    if a.kind == "gate" && a.gate.as_deref().is_some_and(|g| is_delivery_gate(&gate_name(g))) {
        opts.retain(|o| !is_stage_answer(o));
    }
    if let (Some(long), Some(o)) = (crate::board::long_options_warning(&opts), out.as_object_mut()) {
        o.insert("warning".into(), json!(long));
    }
}

fn release_hold(ln: &mut Link) {
    if ln.gate.as_deref() == Some(BLOCKER_GATE) {
        ln.gate = None;
        ln.gate_since = None;
        ln.worker_gate_pr = None;
    }
}

fn gate_name(s: &str) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join("_");
    if joined.is_empty() { "user".into() } else { joined }
}

pub struct Wf {
    pub(crate) store: Arc<Store>,
    pub(crate) t3: Arc<dyn T3Client>,
    pub(crate) upstreams: Arc<crate::upstream::UpstreamManager>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) config: tokio::sync::watch::Sender<Arc<Config>>,
    pub(crate) lock: tokio::sync::Mutex<()>,
    pub(crate) remotes: Arc<dyn Remotes>,
    pub(crate) github: Arc<dyn GitHub>,
    pub(crate) host: Arc<dyn CodeHost>,
    pub(crate) jira: Mutex<Arc<dyn crate::jira::Jira>>,
    pub(crate) jira_reads: Mutex<HashMap<crate::jira::JiraRef, crate::jira::Cached>>,
    pub(crate) map_refresh: crate::map_refresh::MapRefresh,
    pub(crate) started: jiff::Timestamp,
    harness: std::sync::RwLock<Arc<dyn crate::harness::Harness>>,
    pub(crate) live: Mutex<HashMap<String, (u64, Value)>>,
    pub(crate) live_seq: AtomicU64,
    pub(crate) reads: Mutex<HashMap<String, ThreadRead>>,
    pub(crate) closed_prs: Mutex<HashMap<String, ClosedPrs>>,
    pub(crate) known_projects: Mutex<HashMap<String, Value>>,
    pub(crate) repo_aliases: Mutex<HashMap<String, String>>,
    pub(crate) repo_confirmed: Mutex<std::collections::HashSet<String>>,
    pub(crate) issue_nodes: Mutex<HashMap<String, (String, u64)>>,
    pub(crate) node_misses: Mutex<std::collections::HashSet<String>>,
    pub(crate) map_reads: Mutex<HashMap<i64, (std::time::Instant, crate::jira_map::JiraMapGraph)>>,
    pub(crate) map_failures: Mutex<HashMap<i64, (std::time::Instant, Option<String>)>>,
    pub(crate) ticket_node_tries: Mutex<HashMap<String, (jiff::Timestamp, bool)>>,
    pub(crate) nodes_checked: Mutex<Option<jiff::Timestamp>>,
    pub(crate) repo_unchecked: Mutex<std::collections::HashSet<String>>,
    pub(crate) repo_lost_redirects: Mutex<HashMap<String, String>>,
    pub(crate) repo_revisions: Mutex<HashMap<String, u64>>,
    pub(crate) issue_titles: Mutex<HashMap<String, String>>,
    pub(crate) title_misses: Mutex<std::collections::HashSet<String>>,
    pub(crate) loose_cursor: std::sync::atomic::AtomicUsize,
    pub(crate) closed_queue: Mutex<Vec<String>>,
    pub(crate) closed_reads: Mutex<std::collections::HashSet<String>>,
    pub(crate) closing_cursor: std::sync::atomic::AtomicUsize,
    pub(crate) standalone_cursor: std::sync::atomic::AtomicUsize,
    pub(crate) report_owner: Mutex<Option<String>>,
    pub(crate) board_authors: Mutex<Option<crate::loose::BoardAuthors>>,
    pub(crate) github_app_slug: Mutex<Option<(String, String)>>,
    pub(crate) changes: tokio::sync::broadcast::Sender<()>,
    pub(crate) asks_lock: tokio::sync::Mutex<()>,
    pub(crate) pool_lock: tokio::sync::Mutex<()>,
    pub(crate) merging: Mutex<HashMap<(String, u64), crate::merge_answer::MergeClaim>>,
    pub(crate) reconcile_lock: tokio::sync::Mutex<()>,
    pub(crate) flow_lock: tokio::sync::Mutex<()>,
    pub(crate) missing_flow_issues: Mutex<HashMap<String, crate::flow::MissingFlowIssue>>,
    pub(crate) launch_claims: Mutex<Vec<crate::board::Claimed>>,
    pub(crate) launching: Mutex<std::collections::HashSet<String>>,
    pub(crate) pending_theme_archives: Mutex<std::collections::HashSet<String>>,
    pub(crate) resend_scans: Mutex<HashMap<String, crate::board::ResendScan>>,
    pub(crate) intent_scans: Mutex<HashMap<String, crate::map_run::IntentScan>>,
    pub(crate) claim_seq: AtomicU64,
    pub(crate) epic_preview_ms: AtomicU64,
    pub(crate) triage_lock: tokio::sync::Mutex<()>,
    pub(crate) launch_resolve_locks: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<String>>>>>,
    pub(crate) models_seen: std::sync::Mutex<HashMap<String, crate::split_plan::ModelsSeen>>,
    pub(crate) issue_edit_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) issue_status_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) binding_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) flow_due: std::sync::atomic::AtomicBool,
    pub(crate) flow_last: Mutex<Option<crate::flow_rollup::FlowLast>>,
    pub(crate) flow_scans: Arc<crate::flow::ScanCache>,
    pub(crate) flow_repo_reads: Mutex<HashMap<String, crate::flow::RepoRead>>,
    pub(crate) flow_pr_files: crate::flow::PrFiles,
    pub(crate) flow_content_diffs: crate::flow_git::ContentDiffs,
    pub(crate) watcher_kick: tokio::sync::Notify,
    pub(crate) usage: Mutex<Option<Arc<dyn UsageSource>>>,
    pub(crate) unread_noted: Mutex<std::collections::BTreeMap<String, (u64, Option<String>)>>,
    pub(crate) tokens: Mutex<Arc<dyn TokenSource>>,
    pub(crate) typesafe: Mutex<Option<Arc<crate::typesafe::Client>>>,
    pub(crate) typesafe_asks: Arc<tokio::sync::Semaphore>,
    pub(crate) review_dups: crate::review_duplicates::Cache,
    pub(crate) activity: crate::activity::ActivityRunner,
    pub(crate) waits: crate::wait_label::WaitRunner,
    pub(crate) sense: crate::board_sense::SenseRunner,
    pub(crate) reply_checks: Mutex<crate::reply_check::ReplyCheckMetrics>,
    pub(crate) launch_suggest: crate::launch_suggest::LaunchSuggestState,
    pub(crate) ids: Mutex<Arc<dyn crate::board::IdSource>>,
    pub(crate) token_retry: Mutex<std::collections::HashSet<String>>,
    pub(crate) drain: Arc<crate::drain::Drain>,
    pub(crate) drawbar_plan: tokio::sync::Mutex<Option<crate::components::drawbar::Plan>>,
    pub(crate) checking_components: tokio::sync::Mutex<()>,
    pub(crate) release: Mutex<Option<crate::release::Version>>,
    pub(crate) release_refresh: tokio::sync::Notify,
    pub(crate) auto: crate::auto_update::State,
    pub(crate) skills: crate::drift::Cache,
    pub(crate) slot_folders: Mutex<Option<crate::slots::Folders>>,
    pub(crate) drivers: Mutex<HashMap<String, String>>,
    pub(crate) config_path: Mutex<Option<PathBuf>>,
    pub(crate) config_lock: tokio::sync::Mutex<()>,
    pub(crate) config_publish_lock: tokio::sync::Mutex<()>,
    pub(crate) models_rev: AtomicU64,
    pub(crate) models_session: String,
    pub(crate) workflow_seen: Mutex<Option<Vec<u8>>>,
    pub(crate) state_rev: AtomicU64,
    pub(crate) context_writes: Mutex<()>,
    pub(crate) routing: Mutex<Option<Value>>,
    pub(crate) reach: Arc<Reach>,
    pub(crate) sentinels: Sentinels,
    pub(crate) updater: Mutex<Option<Arc<crate::board_update::Updater>>>,
    pub(crate) update_watch: std::sync::atomic::AtomicBool,
    pub(crate) unridden: Mutex<Option<Arc<crate::unridden::Manager>>>,
    pub(crate) me: std::sync::Weak<Wf>,
}

const BOARD_STRUCTURAL_KEYS: &[&str] = &[
    "id",
    "seq",
    "rev",
    "status",
    "kind",
    "state",
    "role",
    "thread",
    "parent",
    "handle",
    "ticket",
    "token",
    "at",
    "atLocal",
    "iso",
    "answeredAt",
    "finishedAt",
    "finishedAtLocal",
    "repliedAt",
    "updatedAt",
    "settledAt",
    "createdAt",
    "upAt",
    "lastProgressAt",
    "reviewDecision",
    "mergeStateStatus",
    "checks",
    "verdict",
    "resolution",
    "phase",
    "mode",
    "provider",
    "driver",
    "driverKind",
    "instanceId",
    "pool",
    "theme",
    "basedOn",
    "appearance",
    "defaultTheme",
    "project",
    "issue",
    "repo",
    "target",
    "launch",
    "launchId",
    "ticketStatus",
    "t3Status",
    "closedHow",
    "activity",
];

pub(crate) fn redact_board_json(value: Value, redact: &dyn Fn(String) -> String) -> Value {
    match value {
        Value::String(s) => Value::String(redact(s)),
        Value::Array(a) => Value::Array(a.into_iter().map(|v| redact_board_json(v, redact)).collect()),
        Value::Object(o) => {
            let is_pending = o.get("launchId").is_some_and(|v| v.is_string());
            Value::Object(
                o.into_iter()
                    .map(|(k, v)| {
                        let keep = BOARD_STRUCTURAL_KEYS.contains(&k.as_str()) || (is_pending && k == "label");
                        let v = match v {
                            Value::String(s) if keep => Value::String(s),
                            other => redact_board_json(other, redact),
                        };
                        (k, v)
                    })
                    .collect(),
            )
        }
        v => v,
    }
}

const MAX_PR_PAGES: usize = 20;
const PR_LIST_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

type ClosedPrs = ((u64, Option<u64>), Value);

type Consumed = Vec<(String, Vec<String>)>;

struct Flush {
    sent: Vec<(String, Vec<String>)>,
    dropped: Vec<(String, Vec<String>)>,
    errors: Vec<String>,
}

impl Wf {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        config: Arc<Config>,
        remotes: Arc<dyn Remotes>,
        github: Arc<dyn GitHub>,
        gitlab: Arc<dyn crate::gitlab::GitLab>,
        upstreams: Arc<crate::upstream::UpstreamManager>,
    ) -> Arc<Wf> {
        let reach = Arc::new(Reach::new());
        store.report_to(reach.clone());
        if store.node_role(BOARD).ok().flatten().as_deref() != Some("overseer") {
            let _ = store.node_set(BOARD, "overseer", &iso(clock.now()));
        }
        if store.meta_get(crate::reconcile::SINCE).ok().flatten().is_none() {
            let _ = store.meta_set(crate::reconcile::SINCE, &iso(clock.now()));
        }
        let wrote = store.clone();
        let github = crate::github::CountingWrites::wrap(github, Arc::new(move || wrote.flow_written_or_retry()));
        let rev = crate::board::clock_rev(&*clock);
        let harness = crate::harness::build(config.harness, t3.clone());
        let config = tokio::sync::watch::Sender::new(config);
        let running = config.subscribe();
        let cli: crate::gitlab_host::CliFor =
            Arc::new(move |h: &str| crate::config::gitlab_cli(&running.borrow().forges, h).map(String::from));
        let host = crate::codehost::Router::new(
            crate::github_host::github_host(github.clone()),
            Arc::new(crate::gitlab_host::GitlabHost::new(gitlab, cli)),
        );
        let started = clock.now();
        Arc::new_cyclic(|me| Wf {
            me: me.clone(),
            store,
            t3,
            upstreams,
            clock,
            config,
            lock: tokio::sync::Mutex::new(()),
            remotes,
            host: Arc::new(host),
            jira: Mutex::new(Arc::new(crate::jira::JiraCli)),
            jira_reads: Mutex::new(HashMap::new()),
            map_refresh: Default::default(),
            started,
            harness: std::sync::RwLock::new(harness),
            github,
            live: Mutex::new(HashMap::new()),
            live_seq: AtomicU64::new(0),
            reads: Mutex::new(HashMap::new()),
            closed_prs: Mutex::new(HashMap::new()),
            known_projects: Mutex::new(HashMap::new()),
            repo_aliases: Mutex::new(HashMap::new()),
            repo_confirmed: Mutex::new(std::collections::HashSet::new()),
            issue_nodes: Mutex::new(HashMap::new()),
            node_misses: Mutex::new(std::collections::HashSet::new()),
            map_reads: Mutex::new(HashMap::new()),
            map_failures: Mutex::new(HashMap::new()),
            ticket_node_tries: Mutex::new(HashMap::new()),
            nodes_checked: Mutex::new(None),
            repo_unchecked: Mutex::new(std::collections::HashSet::new()),
            repo_lost_redirects: Mutex::new(HashMap::new()),
            repo_revisions: Mutex::new(HashMap::new()),
            issue_titles: Mutex::new(HashMap::new()),
            title_misses: Mutex::new(std::collections::HashSet::new()),
            loose_cursor: std::sync::atomic::AtomicUsize::new(0),
            closed_queue: Mutex::new(Vec::new()),
            closed_reads: Mutex::new(std::collections::HashSet::new()),
            closing_cursor: std::sync::atomic::AtomicUsize::new(0),
            standalone_cursor: std::sync::atomic::AtomicUsize::new(0),
            report_owner: Mutex::new(None),
            board_authors: Mutex::new(None),
            github_app_slug: Mutex::new(None),
            changes: tokio::sync::broadcast::channel(64).0,
            asks_lock: tokio::sync::Mutex::new(()),
            pool_lock: tokio::sync::Mutex::new(()),
            merging: Mutex::default(),
            reconcile_lock: tokio::sync::Mutex::new(()),
            flow_lock: tokio::sync::Mutex::new(()),
            missing_flow_issues: Mutex::new(HashMap::new()),
            launch_claims: Mutex::new(Vec::new()),
            launching: Mutex::new(std::collections::HashSet::new()),
            pending_theme_archives: Mutex::new(std::collections::HashSet::new()),
            resend_scans: Mutex::new(HashMap::new()),
            intent_scans: Mutex::new(HashMap::new()),
            claim_seq: AtomicU64::new(0),
            epic_preview_ms: AtomicU64::new(crate::board::EPIC_PREVIEW.as_millis() as u64),
            triage_lock: tokio::sync::Mutex::new(()),
            launch_resolve_locks: std::sync::Mutex::default(),
            models_seen: std::sync::Mutex::default(),
            issue_edit_locks: Mutex::new(HashMap::new()),
            issue_status_locks: Mutex::new(HashMap::new()),
            binding_locks: Mutex::new(HashMap::new()),
            flow_due: std::sync::atomic::AtomicBool::new(false),
            flow_last: Mutex::new(None),
            flow_scans: Arc::default(),
            flow_repo_reads: Mutex::new(HashMap::new()),
            flow_pr_files: crate::flow::PrFiles::default(),
            flow_content_diffs: crate::flow_git::ContentDiffs::default(),
            watcher_kick: tokio::sync::Notify::new(),
            usage: Mutex::new(None),
            unread_noted: Mutex::default(),
            tokens: Mutex::new(Arc::new(T3Tokens)),
            typesafe: Mutex::new(None),
            typesafe_asks: Arc::new(tokio::sync::Semaphore::new(crate::typesafe_sandbox::IN_FLIGHT)),
            review_dups: Default::default(),
            activity: crate::activity::ActivityRunner::default(),
            waits: crate::wait_label::WaitRunner::default(),
            sense: crate::board_sense::SenseRunner::default(),
            reply_checks: Mutex::default(),
            launch_suggest: crate::launch_suggest::LaunchSuggestState::default(),
            ids: Mutex::new(Arc::new(crate::board::RandomIds)),
            token_retry: Mutex::new(std::collections::HashSet::new()),
            drain: Default::default(),
            drawbar_plan: tokio::sync::Mutex::new(None),
            checking_components: tokio::sync::Mutex::new(()),
            release: Mutex::new(None),
            release_refresh: tokio::sync::Notify::new(),
            auto: crate::auto_update::State::default(),
            skills: crate::drift::Cache::default(),
            slot_folders: Mutex::new(None),
            drivers: Mutex::new(HashMap::new()),
            config_path: Mutex::new(None),
            config_lock: tokio::sync::Mutex::new(()),
            config_publish_lock: tokio::sync::Mutex::new(()),
            models_rev: AtomicU64::new(0),
            models_session: crate::board::random_id(),
            workflow_seen: Mutex::new(None),
            state_rev: AtomicU64::new(rev),
            context_writes: Mutex::new(()),
            routing: Mutex::new(None),
            reach,
            sentinels: Sentinels::new(),
            updater: Mutex::new(None),
            update_watch: std::sync::atomic::AtomicBool::new(false),
            unridden: Mutex::new(None),
        })
    }

    pub fn reach(&self) -> &Reach {
        &self.reach
    }

    pub fn redact(&self, text: String) -> String {
        self.upstreams.redact(self.t3.redact(text))
    }

    pub(crate) fn redactor(&self) -> impl Fn(String) -> String + '_ {
        let r = self.upstreams.redactor();
        move |s| r.apply(self.t3.redact(s))
    }

    pub(crate) fn clipped_tail_redactor(&self) -> impl Fn(String) -> String + '_ {
        let r = self.upstreams.redactor();
        let mut all = self.t3.secret_values();
        all.extend(r.secret_values());
        move |s| {
            let refs: Vec<&str> = all.iter().map(String::as_str).collect();
            let tailed = crate::upstream::redact_clipped_tail_strings(s, &refs);
            r.apply(self.t3.redact(tailed))
        }
    }

    pub(crate) fn redact_value(&self, value: Value) -> Value {
        crate::upstream::redact_json(value, &self.redactor())
    }

    pub(crate) fn redact_board_value(&self, value: Value) -> Value {
        redact_board_json(value, &self.redactor())
    }

    #[cfg(feature = "test-sentinels")]
    pub fn sentinels(&self) -> &Sentinels {
        &self.sentinels
    }

    #[inline(always)]
    pub(crate) fn sentinel(&self, s: Sentinel) -> bool {
        self.sentinels.is_set(s)
    }

    pub(crate) fn retire_merge_wait(&self, w: &crate::store::MergeWait) -> Result<bool> {
        if self.sentinel(Sentinel::MergeWaitRemoveNotCas) {
            self.store.merge_wait_remove(&w.repo, w.pr)
        } else {
            self.store.merge_wait_retire(w)
        }
    }

    pub fn harness(&self) -> Arc<dyn crate::harness::Harness> {
        self.harness.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_harness(&self, harness: Arc<dyn crate::harness::Harness>) {
        *self.harness.write().unwrap_or_else(|e| e.into_inner()) = harness;
    }

    pub fn config(&self) -> Arc<Config> {
        self.config.borrow().clone()
    }

    pub(crate) fn publish_config_locked(&self, _pub: &tokio::sync::MutexGuard<'_, ()>, next: Arc<Config>) {
        let prev = self.config();
        if self.activity.apply_config_change(&prev, &next, || {
            self.config.send_replace(next.clone());
            self.sense.apply_config_change(&prev, &next);
        }) {
            self.backfill_activity();
        }
        self.auto_update_seen(prev.auto_update || next.auto_update);
    }

    pub fn config_changes(&self) -> tokio::sync::watch::Receiver<Arc<Config>> {
        self.config.subscribe()
    }

    pub fn set_config_path(&self, path: PathBuf) {
        *self.config_path.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
    }

    pub(crate) fn config_path(&self) -> PathBuf {
        self.config_path.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(crate::config::default_path)
    }

    pub(crate) fn now(&self) -> String {
        iso(self.clock.now())
    }

    pub(crate) fn mins(&self, s: Option<&str>) -> Option<f64> {
        minutes_since(&*self.clock, s)
    }

    pub fn kick_watcher(&self) {
        self.watcher_kick.notify_one();
    }

    pub async fn watcher_kicked(&self) {
        self.watcher_kick.notified().await;
    }

    pub fn watcher_alive(&self) -> bool {
        let last = self.store.meta_get(LAST_PASS).ok().flatten();
        self.mins(last.as_deref()).is_some_and(|m| m <= self.pass_grace_mins())
    }

    pub(crate) fn pass_grace_mins(&self) -> f64 {
        3.0 * self.config().watcher_interval_secs.max(60) as f64 / 60.0
    }

    fn watcher_line(&self) -> String {
        let last = self.store.meta_get(LAST_PASS).ok().flatten();
        match self.mins(last.as_deref()) {
            Some(m) if self.watcher_alive() => format!("running (last pass {m:.0} min ago)"),
            Some(m) => format!("stale (last pass {m:.0} min ago); check `{}`", crate::platform::SERVICE.status),
            None => "no pass recorded yet".into(),
        }
    }

    fn mark_pass(&self) -> Result<()> {
        self.store.meta_set(LAST_PASS, &self.now())
    }

    pub(crate) async fn read_thread(&self, id: &str) -> Result<Value, HarnessError> {
        match self.harness().read_thread(&ReadThread::latest(id)).await {
            Ok(r) => {
                let mut th = to_json(&r.thread);
                if let Some(ended) = crate::idle::run_ended(&r) {
                    th[crate::idle::RUN_ENDED] = json!(ended);
                }
                let enriching = pr_list_key(&th).is_some();
                let (seq, at) = self.answer_read(id, Ok((&th, enriching)));
                let th = self.with_closed_prs(id, th).await;
                if enriching {
                    self.publish_read(id, &th, (seq, &at));
                }
                Ok(th)
            }
            Err(e) if e.is_not_found() => {
                self.answer_read(id, Ok((&json!({"status": "gone"}), false)));
                Err(e)
            }
            Err(e) => {
                self.answer_read(id, Err(crate::board::read_error_code(&e)));
                Err(e)
            }
        }
    }

    async fn with_closed_prs(&self, id: &str, mut th: Value) -> Value {
        let Some(counts) = pr_list_key(&th) else {
            self.closed_prs.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
            return th;
        };
        let cached = self.closed_prs.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned();
        let prs = match cached {
            Some((at, prs))
                if at == counts
                    && prs.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|p| p["state"] == "merged")) =>
            {
                prs
            }
            _ => match tokio::time::timeout(PR_LIST_DEADLINE, self.list_prs(id)).await.ok().flatten() {
                Some(prs) if prs.as_array().is_some_and(|a| (a.len() as u64) < counts.0) => {
                    let mut merged = prs.as_array().cloned().unwrap_or_default();
                    let mut at = 0;
                    for p in th["pullRequests"].as_array().into_iter().flatten() {
                        match merged.iter().position(|q| q["url"] == p["url"]) {
                            Some(i) => at = i + 1,
                            None => {
                                merged.insert(at, p.clone());
                                at += 1;
                            }
                        }
                    }
                    th["pullRequestsStale"] = json!(true);
                    json!(merged)
                }
                Some(prs) => {
                    self.closed_prs.lock().unwrap_or_else(|e| e.into_inner()).insert(id.into(), (counts, prs.clone()));
                    prs
                }
                None => {
                    th["pullRequestsStale"] = json!(true);
                    return th;
                }
            },
        };
        th["pullRequests"] = prs;
        th
    }

    async fn list_prs(&self, id: &str) -> Option<Value> {
        let mut prs = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PR_PAGES {
            let mut args = json!({"threadId": id});
            if let Some(c) = &cursor {
                args["cursor"] = json!(c);
            }
            let r = self.t3.call("list_thread_pull_requests", args).await.ok()?;
            prs.extend(r["pullRequests"].as_array()?.iter().cloned());
            cursor = r["nextCursor"].as_str().filter(|c| !c.is_empty()).map(String::from);
            if cursor.is_none() {
                return Some(json!(prs));
            }
        }
        None
    }

    pub async fn dispatch(&self, method: &str, caller: Option<&str>, args: Value) -> Result<Value> {
        Box::pin(self.dispatch_from(method, caller, &crate::wf_slots::Reported::default(), args)).await
    }

    pub async fn dispatch_from(
        &self,
        method: &str,
        caller: Option<&str>,
        reported: &crate::wf_slots::Reported,
        args: Value,
    ) -> Result<Value> {
        if matches!(method, "slot" | "slots" | "renewal" | "skill") {
            let caller = caller.filter(|c| !c.is_empty());
            let models = method == "slot" && args["name"] == "models";
            let out = self.slot_call(method, caller, reported, args).await;
            if let (true, Some(me), Ok(v)) = (models, caller, &out) {
                self.note_models_lookup(me, v);
            }
            return out;
        }
        let out = match method {
            "pr" => Box::pin(self.pr_call(caller, reported, args)).await,
            "pickPanel" => Box::pin(self.pick_panel(caller.filter(|c| !c.is_empty()), reported, args)).await,
            "split" => Box::pin(self.split_call(caller, reported, args)).await,
            "split.launched" => Box::pin(self.split_launched(caller, args)).await,
            _ => self.dispatch_inner(method, caller, reported, args).await,
        };
        if matches!(method, "send" | "close" | "pause") {
            if let Some(deadline) = crate::sandbox::call_deadline()
                && let Some(wf) = self.me.upgrade()
            {
                let budget =
                    deadline.saturating_duration_since(std::time::Instant::now()).saturating_sub(PERSIST_RESERVE);
                let mut handle = tokio::spawn(async move {
                    wf.flow_if_due().await;
                });
                if !budget.is_zero() {
                    let _ = tokio::time::timeout(budget, &mut handle).await;
                }
            } else {
                self.flow_if_due().await;
            }
        }
        if out.is_ok()
            && !matches!(
                method,
                "show"
                    | "inbox"
                    | "board"
                    | "cards"
                    | "feed"
                    | "waiting.list"
                    | "pools"
                    | "usageStats"
                    | "reviewDuplicates"
                    | "status"
                    | "flow"
                    | "flow.preview"
                    | "flow.runs"
                    | "theme.read"
            )
        {
            self.changed();
        }
        out
    }

    async fn dispatch_inner(
        &self,
        method: &str,
        caller: Option<&str>,
        reported: &crate::wf_slots::Reported,
        args: Value,
    ) -> Result<Value> {
        match method {
            "show" => return self.show(&parse::<HandleArgs>(method, args)?.handle),
            "cards" => {
                let a: CardsArgs = parse(method, args)?;
                let filter = self.project_filter(a.context.as_deref(), a.projects)?;
                return Ok(json!(self.cards_in(a.all, filter.as_ref())?));
            }
            "feed" => {
                let a: FeedArgs = parse(method, args)?;
                let filter = self.project_filter(a.context.as_deref(), a.projects)?;
                return Ok(json!(self.feed_in(a.limit.unwrap_or(self.config().board.feed), filter.as_ref())?));
            }
            "answer" => {
                let a: AnswerArgs = parse(method, args)?;
                return self.answer(&a.id, &a.text).await;
            }
            "pick" => {
                let a: PickArgs = parse(method, args)?;
                let drivers: Vec<String> =
                    a.avoid_driver.into_iter().chain(a.avoid_drivers.into_iter().flatten()).collect();
                let families: Vec<String> =
                    a.avoid_family.into_iter().chain(a.avoid_families.into_iter().flatten()).collect();
                let needs = a.needs.unwrap_or_default();
                if let Some(why) = crate::capabilities::tags_problem(&needs) {
                    bail!("wf.pick: needs {why}");
                }
                return Ok(serde_json::to_value(self.pick_with(&a.pool, &drivers, &families, &needs).await?)?);
            }
            "reviewDuplicates" => return Ok(serde_json::to_value(self.review_duplicates(caller, args).await?)?),
            "picked" => {
                let a: PickedArgs = parse(method, args)?;
                return self.picked(a.pick, &a.thread);
            }
            "pools" => {
                parse::<Empty>(method, args)?;
                return self.pools().await;
            }
            "usageStats" => {
                let a: UsageStatsArgs = parse(method, args)?;
                return self.usage_stats(a.window.as_deref()).await;
            }
            "flow" => {
                let a: FlowArgs = parse(method, args)?;
                return self.flow(a.graph).await;
            }
            "flow.next" => {
                parse::<Empty>(method, args)?;
                return self.flow_next().await;
            }
            "flow.preview" => {
                return Ok(serde_json::to_value(self.run_preview(parse(method, args)?).await?)?);
            }
            "flow.start" => return self.run_start(parse(method, args)?).await,
            "flow.runs" => {
                parse::<Empty>(method, args)?;
                return Ok(serde_json::to_value(self.run_list().await?)?);
            }
            "flow.pause" | "flow.resume" | "flow.cancel" => {
                let a: crate::flow_run::RunIdArgs = parse(method, args)?;
                let action = crate::flow_run::RunAction::parse(&method["flow.".len()..]).expect("listed run action");
                return self.run_set(&a.run, action).await;
            }
            "flow.retry" | "flow.drop" => {
                let a: crate::flow_run::RunChildArgs = parse(method, args)?;
                let action =
                    crate::flow_run::RunChildAction::parse(&method["flow.".len()..]).expect("listed child action");
                return self.run_child_action(&a.run, &a.child, action).await;
            }
            "theme.read" => {
                parse::<Empty>(method, args)?;
                return Ok(serde_json::to_value(self.read_board_theme()?)?);
            }
            "theme.propose" => {
                let a: ThemeProposeArgs = parse(method, args)?;
                let thread = caller.filter(|c| !c.is_empty());
                return match self.propose_board_theme(thread, a.theme, a.based_on.as_deref()) {
                    Ok(out) => Ok(serde_json::to_value(out)?),
                    Err(e) => Err(anyhow!("wf.theme.propose: {e}")),
                };
            }
            "status" => {
                parse::<Empty>(method, args)?;
                self.refresh_skills();
                return Ok(self.service_view());
            }
            "merge" => {
                return Box::pin(self.merge(caller.filter(|c| !c.is_empty()), parse::<MergeArgs>(method, args)?, None))
                    .await;
            }
            "fileIssues" => {
                return self
                    .file_issues(caller.filter(|c| !c.is_empty()), parse::<FileIssuesArgs>(method, args)?)
                    .await;
            }
            "issueStatus" => {
                return self.issue_status(parse::<IssueStatusArgs>(method, args)?).await;
            }
            "launchTicket" => {
                let r = self.launch_ticket(parse::<LaunchArgs>(method, args)?).await?;
                if r["ok"] == false {
                    bail!(launch_failure(&r, "launch failed"));
                }
                return Ok(r);
            }
            "dispatch" => {
                let a: crate::board::DispatchArgs = parse(method, args)?;
                let r = self.dispatch_request(caller, a).await?;
                if r["ok"] == false {
                    bail!(launch_failure(&r, "dispatch failed"));
                }
                return Ok(r);
            }
            _ => {}
        }
        let board_args = if method == "board" { Some(parse::<BoardArgs>(method, args.clone())?) } else { None };
        if let Some(BoardArgs { all, parent: Some(root) }) = board_args {
            return self.board_view(&root, all).await;
        }
        let me = caller.filter(|c| !c.is_empty()).ok_or_else(|| anyhow!(NO_CALLER))?;
        match method {
            "init" => self.init(me, parse(method, args)?).await,
            "openChild" => {
                let a: OpenChildArgs = parse(method, args)?;
                let id =
                    checked_identity("openChild", a.issue.as_deref(), a.parent_issue.as_deref(), a.part.as_deref())?;
                let brief = a.pr.map(crate::wf_pr::checked_brief).transpose()?;
                let profile = crate::slots::checked_profile("openChild", a.profile.as_deref())?;
                let reserve = match a.plan.as_deref() {
                    Some(plan) => Some(self.split_reserve_check(me, &a.role, plan, a.part.as_deref())?),
                    None => None,
                };
                let list = match reserve {
                    Some((seq, n)) => self.split_list_now(me, reported, seq, n).await,
                    None => None,
                };
                let mut out = self.open_child(me, &a.role, &a.label, id, brief, profile).await?;
                let launch = out.as_object_mut().and_then(|o| o.remove("launchId"));
                if let (Some((seq, n)), Some(launch)) = (reserve, launch.as_ref().and_then(Value::as_str))
                    && let Err(e) = self.split_reserve(seq, launch, n, list.as_deref())
                {
                    let _g = self.lock.lock().await;
                    let mine = crate::store::PendingExpect { launch_id: Some(launch), stage: None, thread: Some(None) };
                    self.store.pending_remove_matched(me, &a.label, None, mine, |_| None, None)?;
                    return Err(e);
                }
                Ok(out)
            }
            "join" => self.join(me, parse(method, args)?).await,
            "exception" => self.request_exception(me, parse(method, args)?).await,
            "exception.take" => self.take_exception(me, parse(method, args)?).await,
            "exception.cancel" => self.cancel_exception(me, parse(method, args)?).await,
            "flow.discover" => self.map_discover(me, parse(method, args)?).await,
            "jira.answer" => self.jira_answer(me, parse(method, args)?).await,
            "issue" => self.report_issue(me, parse::<IssueArgs>(method, args)?).await,
            "send" => {
                let a: SendArgs = parse(method, args)?;
                let asked = Asked {
                    kind: a.kind.clone(),
                    gate: a.gate.clone(),
                    body: a.body.clone(),
                    options: a.options.clone(),
                };
                let (mut out, close) = Box::pin(self.send(me, a)).await?;
                warn_long_options(&mut out, asked);
                if let Some(close) = close {
                    let settled = if let Some(deadline) = crate::sandbox::call_deadline()
                        && let Some(wf) = self.me.upgrade()
                    {
                        let budget = deadline
                            .saturating_duration_since(std::time::Instant::now())
                            .saturating_sub(PERSIST_RESERVE);
                        let mut handle = tokio::spawn(async move {
                            let s = wf.settle_ticket_status(close).await;
                            wf.changed();
                            s
                        });
                        if budget.is_zero() {
                            None
                        } else {
                            match tokio::time::timeout(budget, &mut handle).await {
                                Ok(Ok(s)) => Some(s),
                                Ok(Err(_)) | Err(_) => None,
                            }
                        }
                    } else {
                        Some(self.settle_ticket_status(close).await)
                    };
                    if let Some(settled) = settled {
                        if let Some(v) = settled.status {
                            out["issueStatus"] = v;
                        }
                        if let Some(v) = settled.open_issue {
                            out["openIssue"] = v;
                        }
                    }
                }
                Ok(out)
            }
            "reply" => self.reply(me, parse(method, args)?).await,
            "cardReply" => {
                let a: CardReplyArgs = parse(method, args)?;
                self.card_reply(me, &a.card, &a.ask, &a.body).await
            }
            "reviveCard" => {
                let a: ReviveCardArgs = parse(method, args)?;
                self.revive_card(me, &a.card, a.msg.as_deref(), &a.answer).await
            }
            "gate" => self.gate(me, parse(method, args)?).await,
            "pause" => self.pause(me, parse(method, args)?).await,
            "close" => self.close(me, &parse::<ChildArgs>(method, args)?.child).await,
            "inbox" => {
                parse::<Empty>(method, args)?;
                self.inbox(me).await
            }
            "board" => self.board_of(me, board_args.unwrap_or_default().all).await,
            "adopt" => self.adopt(me, &parse::<AdoptArgs>(method, args)?.from).await,
            "sweep" => {
                parse::<Empty>(method, args)?;
                self.sweep(me).await
            }
            "waiting.add" => {
                let a: WaitAddArgs = parse(method, args)?;
                self.waiting_add(me, &a.text, a.from, a.link)
            }
            "waiting.resolve" => {
                let a: WaitResolveArgs = parse(method, args)?;
                self.waiting_resolve(me, &a.id, a.note.as_deref())
            }
            "waiting.list" => {
                parse::<Empty>(method, args)?;
                Ok(json!(self.store.waiting_open(me)?))
            }
            other => bail!("wf has no method {other}; search the catalog with kind \"wf\""),
        }
    }

    async fn init(&self, me: &str, a: InitArgs) -> Result<Value> {
        let config = self.config();
        config.check_role(&a.role)?;
        let id = checked_identity("init", a.issue.as_deref(), a.parent_issue.as_deref(), a.part.as_deref())?;
        let profile = crate::slots::checked_profile("init", a.profile.as_deref())?;
        let guard = self.lock.lock().await;
        let link = self.store.link_get(me)?;
        let old_binding = link.as_ref().filter(|l| l.closed).map(|l| l.binding);
        let open = link.filter(|l| !l.closed);
        if !a.root && open.is_none() && config.board_oversees(&a.role) {
            drop(guard);
            let thread = self.read_thread(me).await.ok();
            let usable = |l: &str| Some(l.trim().to_string()).filter(|l| !l.is_empty());
            let label = a
                .label
                .as_deref()
                .and_then(usable)
                .or_else(|| thread.as_ref().and_then(|t| t["title"].as_str()).and_then(usable))
                .unwrap_or_else(|| me.to_string());
            let args = JoinArgs {
                parent: BOARD.into(),
                label: label.clone(),
                role: a.role.clone(),
                down: None,
                miss: None,
                stall: None,
                issue: id.issue,
                parent_issue: id.parent_issue,
                part: id.part,
                launch_id: None,
                profile,
            };
            self.recheck_board_issue(me, &args, thread.as_ref()).await;
            let joined = self.bind(me, args, thread.as_ref(), true).await?;
            return Ok(json!({"thread": me, "role": a.role, "root": false, "parent": joined["parent"],
                "label": joined["label"], "watcher": self.watcher_line()}));
        }
        if profile.is_some() && open.is_none() {
            bail!(
                "wf.init: profile needs a link, and this thread has none; pass profile on wf.openChild for each child instead"
            );
        }
        self.store.node_set(me, &a.role, &self.now())?;
        if let Some(binding) = old_binding {
            self.store.meta_set(&format!("root_binding:{me}"), &binding.to_string())?;
        }
        let mut out = json!({"thread": me, "role": a.role, "root": open.is_none(), "watcher": self.watcher_line()});
        if let Some(mut l) = open {
            self.store.pending_mark_linked(me)?;
            out["parent"] = json!(l.parent);
            out["label"] = json!(l.label);
            if profile.is_some() && l.profile != profile {
                l.profile = profile;
                self.store.link_save(&l)?;
            }
            out["profile"] = json!(l.profile);
        }
        Ok(out)
    }

    async fn open_child(
        &self,
        me: &str,
        role: &str,
        label: &str,
        identity: Identity,
        brief: Option<PrBrief>,
        profile: Option<String>,
    ) -> Result<Value> {
        if label.trim().is_empty() {
            bail!("wf.openChild: label must not be empty");
        }
        let _g = self.lock.lock().await;
        let my_role = self
            .store
            .node_role(me)?
            .ok_or_else(|| anyhow!("call wf.init({{role}}) (no parent) or your brief's wf.join(...) first"))?;
        let params = self.config().link_params(&my_role, role)?;
        let parent = self.store.link_get(me)?.filter(|l| !l.closed);
        let unlinked = parent.is_none();
        let worker_parent_binding = parent.filter(|l| role == "worker" && l.parent == BOARD).map(|l| l.binding);
        let launch_id = crate::board::random_id();
        self.store.pending_put(&Pending {
            parent: me.into(),
            label: label.into(),
            role: role.into(),
            params,
            at: self.now(),
            reported: false,
            thread: None,
            link: None,
            project: None,
            identity: identity.clone(),
            brief,
            nudged: None,
            unlinked,
            launch: crate::store::PendingLaunch { worker_parent_binding, ..Default::default() },
            launch_id: Some(launch_id.clone()),
            profile: profile.clone(),
        })?;
        let call = child_join_call(me, label, role, params, &identity, profile.as_deref(), Some(&launch_id));
        let brief = format!(
            "{LINK_HEADING}\n\
             This thread is a child on an inspan link. Before anything else, call the inspan `execute` tool with:\n\
             {call}\n\
             Report routine progress with wf.send({{ kind: \"note\", body }}) (it never wakes the parent); \
             event, gate, blocker and handoff wake it. Finish with wf.send({{ kind: \"handoff\", body }})."
        );
        Ok(json!({"brief": brief, "params": params, "launchId": launch_id}))
    }

    pub async fn note_launch(&self, parent: &str, label: &str, launched: &Value) -> Result<()> {
        self.note_child_launch(parent, label, None, launched).await
    }

    pub(crate) async fn note_child_launch(
        &self,
        parent: &str,
        label: &str,
        launch_id: Option<&str>,
        launched: &Value,
    ) -> Result<()> {
        let Some(thread) = launched["threadId"].as_str() else {
            return Ok(());
        };
        let _g = self.lock.lock().await;
        let row = self.store.pending_all()?.into_iter().find(|p| {
            p.parent == parent && p.label == label && (launch_id.is_none() || launch_id == p.launch_id.as_deref())
        });
        let launch = launch_id.map(String::from).or_else(|| row.as_ref().and_then(|p| p.launch_id.clone()));
        if let Some(mut p) = row.filter(|p| p.thread.is_none()) {
            p.thread = Some(thread.into());
            p.link = launched["link"].as_str().map(String::from);
            self.store.pending_put(&p)?;
        }
        if let (Some(launch), Some(run)) = (launch.as_deref(), launched["runId"].as_str()) {
            self.store.split_plan_note_run(parent, launch, run)?;
        }
        Ok(())
    }

    async fn join(&self, me: &str, a: JoinArgs) -> Result<Value> {
        self.config().check_role(&a.role)?;
        checked_identity("join", a.issue.as_deref(), a.parent_issue.as_deref(), a.part.as_deref())?;
        crate::slots::checked_profile("join", a.profile.as_deref())?;
        let thread = self.read_thread(me).await.ok();
        self.recheck_board_issue(me, &a, thread.as_ref()).await;
        if a.parent == BOARD
            && a.launch_id.is_some()
            && let Some(p) =
                self.store.pending_all()?.into_iter().find(|p| p.parent == BOARD && p.launch_id == a.launch_id)
            && p.thread.is_none()
            && !p.launch.model_overrides.is_empty()
            && !self.matches_pending_ticket(me, &p).await?
        {
            bail!("wf.join: this thread does not match the pending launch of {}", p.label);
        }
        self.bind(me, a, thread.as_ref(), false).await
    }

    async fn recheck_board_issue(&self, me: &str, a: &JoinArgs, thread: Option<&Value>) {
        if a.parent != BOARD {
            return;
        }
        let slugs = match a.issue.as_deref().map(str::trim).filter(|issue| !issue.is_empty()) {
            Some(issue) => crate::board::parse_github_issue_only(issue).map(|i| i.scope).into_iter().collect(),
            None if self.epic_preview_on() => {
                self.label_slugs(me, &a.label, thread.and_then(|t| t["projectId"].as_str()))
            }
            None => Vec::new(),
        };
        if !slugs.is_empty() {
            self.recheck_run_slugs(&slugs).await;
        }
    }

    async fn bind(&self, me: &str, a: JoinArgs, thread: Option<&Value>, auto: bool) -> Result<Value> {
        let field = |k: &str| thread.and_then(|t| t[k].as_str()).map(String::from);
        let (link_url, project) = (field("link"), field("projectId"));
        let given = checked_identity("join", a.issue.as_deref(), a.parent_issue.as_deref(), a.part.as_deref())?;
        let given_profile = crate::slots::checked_profile("join", a.profile.as_deref())?;
        let binding_guard = self.binding_guard(me).await;
        let (_g, _dispatch) = self.lock_recipient(me).await?;
        let parent_role = self.store.node_role(&a.parent)?;
        let config = self.config();
        let base = parent_role.as_deref().and_then(|r| config.link_params(r, &a.role).ok()).unwrap_or(config.link);
        let params = LinkParams {
            down: a.down.unwrap_or(base.down),
            miss: a.miss.unwrap_or(base.miss),
            stall: a.stall.unwrap_or(base.stall),
        };
        params.validate().map_err(|e| anyhow!("the brief's link numbers are invalid: {e}"))?;
        let now = self.now();
        let rows = if auto { Vec::new() } else { self.store.pending_all()? };
        let row = rows.iter().find(|p| p.parent == a.parent && p.label == a.label).cloned();
        let by_id = a
            .launch_id
            .as_deref()
            .and_then(|id| rows.iter().find(|p| p.parent == a.parent && p.launch_id.as_deref() == Some(id)).cloned());
        let prior = self.store.link_get(me)?;
        let ours = |p: &Pending| match &a.launch_id {
            Some(id) => p.launch_id.as_ref() == Some(id) && p.thread.as_deref().is_none_or(|t| t == me),
            None => match p.thread.as_deref() {
                Some(t) => t == me,
                None if p.launch.worker_parent_binding.is_some() => prior.as_ref().is_none_or(|l| {
                    l.closed || l.parent != a.parent || crate::board::identities_compatible(&l.identity, &p.identity)
                }),
                None => p.parent != BOARD || p.launch_id.as_deref().is_none_or(|i| i.starts_with(LEGACY_LAUNCH_ID)),
            },
        };
        let mine = match &by_id {
            Some(p) if ours(p) => Some(p.clone()),
            _ => row.clone().filter(|p| ours(p)),
        };
        let gone = a.launch_id.is_some() && by_id.is_none();
        let taken = match &by_id {
            Some(p) => !ours(p),
            None => row.as_ref().is_some_and(|p| !ours(p)),
        };
        if (gone || taken) && self.store.link_get(me)?.is_none_or(|l| l.parent != a.parent) {
            match a.launch_id {
                Some(_) => bail!(
                    "wf.join: this thread's launch of {} was dropped from {}, so this thread has no inspan link; \
                     tell the user and stop",
                    a.label,
                    a.parent
                ),
                None => bail!(
                    "wf.join: {} under {} is held by another launch, so this thread can't join under that label; \
                     if this thread's own launch was dropped, tell the user and stop",
                    a.label,
                    a.parent
                ),
            }
        }
        let pending_label = mine.as_ref().map(|p| p.label.clone());
        let (clear, launch_id) = (mine.is_some(), mine.as_ref().and_then(|p| p.launch_id.clone()));
        let reserved_models = mine.as_ref().map(|p| p.launch.model_overrides.clone());
        let pending_link = mine.as_ref().and_then(|p| p.link.clone());
        let (reserved, reserved_brief, reserved_profile) =
            mine.map(|p| (p.identity, p.brief, p.profile)).unwrap_or_default();
        let launched_by = auto.then_some(BOARD);
        let launch_id = launch_id.as_deref();
        let live_project = self.live_of(me).and_then(|v| v["project"].as_str().map(String::from));
        let requested_id = launch_id.or(a.launch_id.as_deref());
        let bound = self.store.link_bind_launched_jira(
            me,
            clear,
            pending_label.as_deref(),
            requested_id,
            launched_by,
            |ln| self.jira_ticket(ln.identity.issue.as_deref().unwrap_or(&ln.label)).map(|id| (id, now.clone())),
            |current, launch| {
                if auto && let Some(l) = current.as_ref().filter(|l| !l.closed) {
                    return Bind::Kept(l.clone());
                }
                let binding = current.as_ref().map_or(1, |l| l.binding.wrapping_add(1));
                let rebinding = current.is_some();
                let old = current.filter(|l| l.parent == a.parent);
                let identity =
                    given.clone().or(launch.map(|p| p.identity.clone()).unwrap_or_default()).or(match &old {
                        Some(o) => o.identity.clone(),
                        None => reserved.clone(),
                    });
                let brief = launch
                    .and_then(|p| p.brief.clone())
                    .or_else(|| reserved_brief.clone())
                    .or_else(|| old.as_ref().and_then(|o| o.brief.clone()));
                let profile =
                    given_profile.clone().or_else(|| launch.and_then(|p| p.profile.clone())).or_else(|| match &old {
                        Some(o) => o.profile.clone(),
                        None => reserved_profile.clone(),
                    });
                let continuing = old.as_ref().filter(|o| {
                    !auto
                        && o.role == a.role
                        && a.launch_id.as_ref().is_none_or(|id| Some(id) == o.launch_id.as_ref())
                        && crate::board::identities_compatible(&o.identity, &identity)
                });
                let provisional = !clear && continuing.is_some_and(|o| o.auto_init == Some(true));
                let model_overrides = launch
                    .map(|p| p.launch.model_overrides.clone())
                    .or(reserved_models)
                    .or_else(|| continuing.map(|o| o.model_overrides.clone()))
                    .unwrap_or_default();
                let mut link = Link {
                    child: me.into(),
                    parent: a.parent.clone(),
                    label: launch
                        .filter(|_| auto)
                        .map(|p| p.label.clone())
                        .or_else(|| pending_label.clone())
                        .or_else(|| {
                            continuing
                                .filter(|o| {
                                    o.auto_init != Some(true) && a.launch_id.is_some() && o.launch_id == a.launch_id
                                })
                                .map(|o| o.label.clone())
                        })
                        .unwrap_or_else(|| a.label.clone()),
                    role: a.role.clone(),
                    parent_role,
                    params,
                    link: link_url
                        .or_else(|| pending_link.clone())
                        .or_else(|| old.as_ref().and_then(|o| o.link.clone())),
                    opened: old.as_ref().map(|o| o.opened.clone()).unwrap_or_else(|| now.clone()),
                    opened_seq: None,
                    pr_checked: old.as_ref().and_then(|o| o.pr_checked.clone()),
                    adopted_from: old.as_ref().map(|o| o.adopted_from.clone()).unwrap_or_default(),
                    last_up: now.clone(),
                    last_seen: None,
                    last_nudge: None,
                    nudges: 0,
                    escalated: false,
                    escalation: None,
                    reported: old.as_ref().filter(|_| !auto).map(|o| o.reported.clone()).unwrap_or_default(),
                    gate: old.as_ref().filter(|_| !auto).and_then(|o| o.gate.clone()),
                    gate_since: old.as_ref().filter(|_| !auto).and_then(|o| o.gate_since.clone()),
                    gate_pr: old.as_ref().filter(|_| !auto).and_then(|o| o.gate_pr.clone()),
                    worker_gate_pr: old.as_ref().filter(|_| !auto).and_then(|o| o.worker_gate_pr.clone()),
                    closed: false,
                    closed_at: None,
                    closed_how: None,
                    closed_repo: None,
                    issue_missing: false,
                    close_order: 0,
                    binding,
                    epoch: 0,
                    parent_binding: None,
                    unread: old.as_ref().map(|o| o.unread.clone()).unwrap_or_default(),
                    bad_run: None,
                    failed_runs: 0,
                    busy_since: None,
                    busy_run: None,
                    settled_at: None,
                    restored_at: None,
                    base: Default::default(),
                    project: project
                        .or_else(|| launch.and_then(|p| p.project.clone()))
                        .or_else(|| old.as_ref().and_then(|o| o.project.clone()))
                        .or(live_project),
                    paused_at: old.as_ref().filter(|_| !auto).and_then(|o| o.paused_at.clone()),
                    identity,
                    brief,
                    pr: old.as_ref().and_then(|o| o.pr.clone()),
                    profile,
                    launch_id: launch_id
                        .map(String::from)
                        .or_else(|| launch.and_then(|p| p.launch_id.clone()))
                        .or_else(|| old.as_ref().and_then(|o| o.launch_id.clone())),
                    model_overrides,
                    auto_init: Some(auto || provisional),
                };
                if provisional && !rows.iter().any(|p| crate::board::provisional_models(&link, p)) {
                    link.auto_init = Some(false);
                }
                let task_of = |l: &Link| {
                    l.identity
                        .issue
                        .clone()
                        .or_else(|| crate::board::parse_issue_only(&l.label).is_some().then(|| l.label.clone()))
                };
                let same_issue = |x: String, y: String| {
                    if let (Some(p), Some(q)) = (self.jira_ticket(&x), self.jira_ticket(&y)) {
                        return crate::store::map_target_id(&p) == crate::store::map_target_id(&q);
                    }
                    let (Some(x), Some(y)) = (crate::board::parse_issue_only(&x), crate::board::parse_issue_only(&y))
                    else {
                        return x.eq_ignore_ascii_case(&y);
                    };
                    let ci = |p: &str, q: &str| p.eq_ignore_ascii_case(q);
                    let site = |i: &crate::board::Issue| {
                        i.url.clone().map(|u| u.rsplit_once("/browse/").map_or(u.clone(), |(site, _)| site.to_string()))
                    };
                    x.tracker == y.tracker
                        && ci(&x.scope, &y.scope)
                        && ci(&x.key, &y.key)
                        && x.host.as_deref().zip(y.host.as_deref()).is_none_or(|(p, q)| ci(p, q))
                        && site(&x).zip(site(&y)).is_none_or(|(p, q)| ci(&p, &q))
                };
                let same_task = old.as_ref().is_some_and(|o| {
                    !auto
                        && o.role == link.role
                        && (o.launch_id == link.launch_id
                            || match a.launch_id.as_ref() {
                                Some(id) => Some(id) == o.launch_id.as_ref(),
                                None => o.label.eq_ignore_ascii_case(&link.label),
                            })
                        && crate::board::identities_compatible(
                            &Identity { issue: None, ..o.identity.clone() },
                            &Identity { issue: None, ..link.identity.clone() },
                        )
                        && match (task_of(o), task_of(&link)) {
                            (Some(was), Some(now)) => same_issue(was, now),
                            _ => o.label == link.label,
                        }
                });
                if rebinding && !same_task { Bind::NewTask(link) } else { Bind::Saved(link) }
            },
        )?;
        drop(binding_guard);
        self.store.pending_mark_linked(me)?;
        let ln = match bound {
            Bind::Kept(l) => return Ok(json!({"parent": l.parent, "label": l.label})),
            Bind::Saved(l) | Bind::NewTask(l) => l,
        };
        if let Some(p) = prior {
            let handle = p.escalation.as_ref().and_then(|e| e.handle.as_deref());
            self.store.outbox_drop_escalation(&p.parent, me, handle)?;
        }
        let queued_run_notice = match self.epic_offer_on_join(&ln) {
            Ok(handle) => handle,
            Err(e) => {
                tracing::warn!("{} joined, but raising its run preview card failed: {e:#}", ln.label);
                None
            }
        };
        drop(_g);
        drop(_dispatch);
        if let Some(handle) = queued_run_notice
            && let Err(e) = self.deliver_queued(&ln.child, &handle).await
        {
            tracing::warn!(
                "{} joined, but delivering its running Jira map notice failed, so the watcher retries: {e:#}",
                ln.label
            );
        }
        self.note_run_watcher(&ln).await;
        if let Err(e) = self.late_notice_on_join(&ln) {
            tracing::warn!("{} joined, but checking for a finished run's notice failed: {e:#}", ln.label);
        }
        Ok(json!({
            "parent": ln.parent, "label": ln.label, "params": params,
            "message": format!("Joined. The watcher nudges this thread after {} idle minutes with no gate open; \
                there are no timers or check-ins to keep. Routine progress: wf.send({{kind: \"note\"}}).", params.down)
        }))
    }

    pub(crate) async fn send(&self, me: &str, a: SendArgs) -> Result<(Value, Option<TicketClose>)> {
        if !UP_KINDS.contains(&a.kind.as_str()) {
            bail!("wf.send: kind must be one of {}", UP_KINDS.join(", "));
        }
        let ask = match &a.ask {
            Some(_) if a.kind != "blocker" => bail!("wf.send: ask applies only to kind blocker"),
            Some(q) => Some(checked_ask(q)?),
            None => None,
        };
        let cause = match &a.cause {
            Some(_) if a.kind != "blocker" => bail!("wf.send: cause applies only to kind blocker"),
            Some(c) => Some(checked_cause(c)?),
            None => None,
        };
        let ready = match (&a.ready_at, &a.ready_when) {
            (None, None) => None,
            _ if !matches!(a.kind.as_str(), "gate" | "blocker") => {
                bail!("wf.send: readyAt and readyWhen apply only to kinds gate and blocker")
            }
            (None, Some(_)) => bail!(
                "wf.send: readyWhen needs readyAt, the time the card comes back on its own if this thread has not \
                 asked again by then"
            ),
            (Some(t), w) => Some(crate::board::ready("wf.send: ", "readyAt", t, w.as_deref())?),
        };
        let plan = match &a.plan {
            Some(id) => Some(self.split_plan_checked(me, &a.kind, id)?),
            None => None,
        };
        let blocker = Blocker {
            ask: ask.as_deref(),
            cause: cause.as_deref(),
            ready: ready.as_ref(),
            plan: plan.as_ref().map(|p| p.id.as_str()),
        };
        if a.kind == "blocker" && ask.is_none() && !has_action_line(&a.body) {
            bail!(
                "wf.send: a blocker needs an ask: pass ask, the decision as one short question with the choices named \
                 (such as \"Fix main's red test first, or merge #946 past it?\"), with options for the answers and \
                 the evidence in body; or open body with an **ACTION NEEDED:** line"
            );
        }
        if ask.is_none() && a.body.trim().is_empty() {
            bail!("wf.send: empty body");
        }
        let body = match &ask {
            Some(q) => with_ask(q, &a.body),
            None => a.body.clone(),
        };
        let options = match &a.options {
            Some(_) if !OPTION_KINDS.contains(&a.kind.as_str()) => {
                bail!("wf.send: options apply only to kinds {}", OPTION_KINDS.join(", "))
            }
            Some(o) => Some(checked_options(o)?),
            None => None,
        };
        let closing = CLOSING.contains(&a.kind.as_str());
        let link = || {
            self.store
                .link_get(me)?
                .ok_or_else(|| anyhow!("this thread has no parent link; it reports to the user directly"))
        };
        let (_g, dispatch, routing, mut ln, resolved_close) = if closing {
            let mut pre = link()?;
            let refreshed = if pre.closed {
                false
            } else {
                match self.read_thread(me).await {
                    Ok(_) => true,
                    Err(e) => {
                        if !e.is_not_found() {
                            self.forget_live(me);
                        }
                        false
                    }
                }
            };
            loop {
                let resolved = if !pre.closed && pre.parent == BOARD {
                    Some(self.resolve_closing_board_issue(&pre, refreshed).await?)
                } else {
                    None
                };
                let lock_target = if pre.parent == BOARD { me } else { &pre.parent };
                let (guard, dispatch) = self.lock_recipient(lock_target).await?;
                let routing = self.store.lock_routing().await?;
                let current = link()?;
                if current.binding != pre.binding {
                    bail!("the ticket rejoined while it was closing; try again");
                }
                if current.parent == pre.parent || current.closed {
                    break (guard, dispatch, routing, current, resolved);
                }
                pre = current;
            }
        } else {
            (self.lock.lock().await, None, None, link()?, None)
        };
        let _cfg = if !closing && a.expect_binding.as_ref().is_some_and(|e| e.github_app.is_some()) {
            Some(self.config_publish_lock.lock().await)
        } else {
            None
        };
        if ln.closed {
            if a.expect_pr.is_some() || a.expect_binding.is_some() {
                return Ok((
                    json!({"status": "superseded", "detail": "the link closed while inspan checked the PR"}),
                    None,
                ));
            }
            bail!("the link to your parent is closed; nothing to send on it");
        }
        if let Some(exp) = &a.expect_binding {
            let parent_ok =
                ln.parent == exp.parent || (exp.allow_adopted && ln.adopted_from.iter().any(|p| p == &exp.parent));
            let worker_changed = ln.opened_seq != exp.opened_seq || ln.binding != exp.binding || !parent_ok;
            let ticket_changed = if ln.parent == exp.parent {
                match &exp.ticket {
                    Some((tid, t_seq, t_bind)) => self
                        .store
                        .link_get(tid)?
                        .is_none_or(|t| t.closed || t.opened_seq != *t_seq || t.binding != *t_bind),
                    None => false,
                }
            } else {
                self.store.link_get(&ln.parent)?.is_none_or(|t| t.closed)
            };
            let app_changed = exp.github_app.as_ref().is_some_and(|before| self.config().github_app != *before);
            let refused_changed = match &exp.expect_refused {
                Some((key, before)) => self.store.meta_get(key)? != *before,
                None => false,
            };
            if worker_changed || ticket_changed {
                return Ok((
                    json!({"status": "superseded", "detail": "this thread's link changed while inspan checked the PR"}),
                    None,
                ));
            }
            if app_changed {
                return Ok((
                    json!({"status": "superseded", "detail": "the GitHub App configuration changed while inspan checked the PR"}),
                    None,
                ));
            }
            if refused_changed {
                return Ok((
                    json!({"status": "superseded", "detail": "this pull request was refused while inspan checked it"}),
                    None,
                ));
            }
        }
        if a.expect_pr.as_ref().is_some_and(|seen| ln.pr != *seen) {
            return Ok((json!({"status": "superseded", "detail": "a newer head of this PR was recorded first"}), None));
        }
        if let Some(rem) = &a.remember_opened {
            let pr_ok = ln.pr == rem.prev_pr
                || (rem.prev_pr.as_ref().is_none_or(|p| p.primary_refused)
                    && ln.pr.as_ref().is_some_and(|p| {
                        !p.primary_refused
                            && p.repo == rem.repo
                            && p.number == rem.number
                            && crate::wf_pr::same_head(&p.head, &rem.head)
                    }));
            if !pr_ok {
                return Ok((
                    json!({"status": "superseded", "detail": "a newer head of this PR was recorded first"}),
                    None,
                ));
            }
            match ln.pr.as_mut() {
                Some(p) if p.primary_refused => {
                    p.repo = rem.repo.clone();
                    p.number = rem.number;
                    p.head = rem.head.clone();
                    p.waiting = false;
                    p.waiting_since = None;
                    p.no_ci = rem.no_ci;
                    p.primary_refused = false;
                    p.followups.retain(|(r, n)| !(r.eq_ignore_ascii_case(&rem.repo) && *n == rem.number));
                }
                Some(p) if p.repo == rem.repo && p.number == rem.number => {
                    if !crate::wf_pr::same_head(&p.head, &rem.head) {
                        p.head = rem.head.clone();
                        p.waiting = false;
                        p.waiting_since = None;
                    } else if rem.head.len() > p.head.len() {
                        p.head = rem.head.clone();
                    }
                    p.no_ci = rem.no_ci;
                }
                Some(p) => {
                    self.reach.hit(crate::reach::ReachPoint::PrFollowupRecorded);
                    let other = (rem.repo.clone(), rem.number);
                    if !p.followups.contains(&other) {
                        p.followups.push(other);
                    }
                }
                None => {
                    ln.pr = Some(crate::store::LinkPr {
                        repo: rem.repo.clone(),
                        number: rem.number,
                        head: rem.head.clone(),
                        waiting: false,
                        waiting_since: None,
                        no_ci: rem.no_ci,
                        followups: Vec::new(),
                        primary_refused: false,
                    });
                }
            }
        }
        if let Some(r) = &ready {
            r.still_ahead("wf.send: ", "readyAt", self.clock.now())?;
        }
        if a.expect_pr.is_some()
            && let Some(p) = ln.pr.as_mut()
        {
            p.stop_waiting();
        }
        let now = self.now();
        if a.kind == "gate" {
            let name = gate_name(a.gate.as_deref().unwrap_or("user"));
            let parsed_pr =
                (name == "merge").then(|| crate::reconcile::card_pr(&body, &self.config().forges)).flatten();
            ln.gate_pr = if ln.parent == BOARD { parsed_pr.as_ref().map(|p| (p.repo.clone(), p.number)) } else { None };
            ln.worker_gate_pr = if ln.parent != BOARD && name == "merge" {
                a.worker_gate_pr.clone().or_else(|| parsed_pr.map(|p| (p.repo, p.number)))
            } else {
                None
            };
            ln.gate = Some(name);
            ln.gate_since = Some(now.clone());
            self.store.waiting_unrevive(BOARD, me, &self.revive_since())?;
        }
        let ready_lines = ready.as_ref().filter(|_| ln.parent != BOARD).map(|r| r.lines()).unwrap_or_default();
        let plan_text = plan
            .as_ref()
            .filter(|_| ln.parent != BOARD)
            .map(|p| format!("\n\n{}", crate::split_plan::render(p)))
            .unwrap_or_default();
        let stored = match &cause {
            Some(c) if ln.parent != BOARD => format!("{body}{plan_text}{ready_lines}\n\nCause: {c}"),
            _ if ln.parent != BOARD => format!("{body}{plan_text}{ready_lines}"),
            _ => body.clone(),
        };
        ln.last_up = now.clone();
        ln.nudges = 0;
        ln.escalated = false;
        if !closing || ln.parent == BOARD {
            self.retire_escalation(&mut ln, REPORTED_AGAIN)?;
        }
        let policy = self.config().link_policy(ln.parent_role.as_deref(), &ln.role);
        if closing {
            ln.closed = true;
            ln.closed_at = Some(now.clone());
            ln.closed_how = Some(a.kind.clone());
            ln.gate = None;
            ln.gate_since = None;
            ln.gate_pr = None;
            ln.worker_gate_pr = None;
        }
        if closing && ln.parent != BOARD {
            let escalation = ln.escalation.take().and_then(|e| e.handle);
            self.drop_relayed(&ln.child, &ln.parent, "the worker finished")?;
            let worker_issue = if ln.role == "ticket" && ln.identity.issue.is_none() {
                let children = self.store.children(&ln.child, false)?;
                match CloseEvidence::new(&ln, &Value::Null, &children).worker_issue {
                    WorkerIssue::Match(repo, number) => Some(format!("{repo}#{number}")),
                    _ => None,
                }
            } else {
                None
            };
            let purge = !self.sentinel(Sentinel::OutboxNoPurge);
            let result = self.store.link_close(&ln, purge, escalation.as_deref(), &body, &now, |handle| {
                format!("{}\n{}", header(&a.kind, &ln.label, handle, None), capped(&body, handle, policy.body_cap))
            })?;
            match result {
                LinkClose::Moved => bail!("this thread's link moved while it closed; send it again"),
                LinkClose::Queued { parent, handle, dropped } => {
                    self.flow_soon();
                    if dropped > 0 {
                        self.reach.hit(ReachPoint::OutboxHeldThenClosed);
                    }
                    if parent != ln.parent {
                        self.sync_relay_gate(&parent)?;
                    }
                    drop(routing);
                    drop(dispatch);
                    drop(_cfg);
                    let mut out = self.deliver_queued(&parent, &handle).await?;
                    out["closed"] = json!(true);
                    return Ok((out, TicketClose::new(&ln, worker_issue)));
                }
            }
        }
        let handle = self.store.msg_new(me, &ln.parent, &a.kind, &stored, &now)?;
        if let Some(seq) =
            plan.as_ref().filter(|_| !plan_text.is_empty()).and_then(|p| crate::split_plan::plan_seq(&p.id))
        {
            self.store.split_plan_note_message(seq, &handle)?;
        }
        if a.kind == "note" {
            self.maybe_classify_activity(&handle);
        }
        let wake = a.wake.unwrap_or_else(|| policy.wake.contains(&a.kind));
        if a.kind == "gate" && ln.parent != BOARD && !relays(&a.kind, ln.gate.as_deref()) {
            let worker = ln.child.as_str();
            let older =
                |c: &crate::board::Card| c.kind == "gate" && c.worker.as_ref().is_some_and(|w| w.thread == worker);
            if !self.resolve_cards(older, "superseded by a newer gate")?.is_empty() {
                self.sync_relay_gate(&ln.parent)?;
            }
        }
        if wake
            && !policy.relay
            && relays(&a.kind, ln.gate.as_deref())
            && self.store.link_get(&ln.parent).ok().flatten().is_some_and(|t| !t.closed && t.parent == BOARD)
        {
            self.reach.hit(ReachPoint::RelayOffFallback);
        }
        if wake
            && policy.relay
            && relays(&a.kind, ln.gate.as_deref())
            && let Some(ticket) = self.store.link_get(&ln.parent)?.filter(|t| !t.closed && t.parent == BOARD)
        {
            return self.relay_up(ln, ticket, &a.kind, &handle, &body, options, blocker).map(|v| (v, None));
        }
        if ln.parent == BOARD {
            let close = if let Some(resolved) = resolved_close {
                let close = self.save_board_close(&mut ln, resolved)?;
                self.reach.hit(ReachPoint::TicketClosed);
                self.flow_soon();
                close
            } else {
                self.store.link_save(&ln)?;
                None
            };
            return Ok((self.board_receive(&ln, &a.kind, &handle, &body, options, blocker)?, close));
        }
        if !wake {
            ln.unread.push(handle.clone());
            self.store.link_save(&ln)?;
            return Ok((
                json!({"handle": handle, "delivery": "noted",
                "detail": "no wake; your parent sees it in the digest of its next wake"}),
                None,
            ));
        }
        let mut text = format!(
            "{}\n{}",
            header(&a.kind, &ln.label, &handle, ln.gate.as_deref()),
            capped(&body, &handle, policy.body_cap.max(ask_line(&body, ask.is_some())))
        );
        text.push_str(&plan_text);
        text.push_str(&ready_lines);
        if let Some(c) = &cause {
            text.push_str(&format!("\nCause: {c}"));
        }
        self.store.link_save(&ln)?;
        self.store.outbox_push_with(&ln.parent, &text, &handle, &self.now(), false)?;
        drop(_cfg);
        self.deliver_queued(&ln.parent, &handle).await.map(|v| (v, None))
    }

    pub(crate) fn save_board_close(&self, ln: &mut Link, resolved: ClosedIdentity) -> Result<Option<TicketClose>> {
        if ln.binding != resolved.binding {
            bail!("the ticket rejoined while it was closing; try again");
        }
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let view = live.get(&ln.child).map_or(&Value::Null, |(_, v)| v);
        if ln.closed_how.as_deref() == Some("closed-by-board") {
            let status = crate::board::chip(Some(view));
            if matches!(status, "running" | "waiting") {
                bail!("{} is {status}; only idle, paused or failed tickets can be closed", ln.label);
            }
        }
        let purge = !self.sentinel(Sentinel::OutboxNoPurge);
        let jira_id =
            (ln.parent == BOARD).then(|| self.jira_ticket(ln.identity.issue.as_deref().unwrap_or(&ln.label))).flatten();
        let close_now = self.now();
        let (close, dropped) = self.store.save_ticket_close_jira(
            ln,
            purge,
            jira_id.as_ref().map(|id| (id, close_now.as_str())),
            |ln, current, children| {
                if current.identity.issue != resolved.original_issue || ln.identity.issue != current.identity.issue {
                    return None;
                }
                if current.identity.issue.is_none() {
                    if Some(CloseEvidence::new(current, view, &children)) != resolved.evidence {
                        return None;
                    }
                    ln.identity.issue = resolved.issue;
                    ln.closed_repo = resolved.closed_repo;
                    ln.issue_missing = resolved.issue_missing;
                }
                if ln.identity.issue.is_some() {
                    ln.identity.issue_node = current.identity.issue_node.clone().or(resolved.node);
                }
                TicketClose::new(ln, resolved.worker_issue)
            },
        )?;
        if let Some(id) = &jira_id {
            self.drop_cached(id);
        }
        if dropped > 0 {
            self.reach.hit(ReachPoint::OutboxHeldThenClosed);
        }
        Ok(close)
    }

    pub(crate) async fn resolve_closing_board_issue(&self, ln: &Link, refreshed: bool) -> Result<ClosedIdentity> {
        let mut out =
            ClosedIdentity { binding: ln.binding, original_issue: ln.identity.issue.clone(), ..Default::default() };
        let (repo, number) = if let Some(existing) = ln.identity.issue.as_deref() {
            if ln.identity.issue_node.is_some() {
                return Ok(out);
            }
            let Some(parsed) = crate::board::parse_github_issue_only(existing) else { return Ok(out) };
            let Some((o, r, n)) = parsed.github_parts() else { return Ok(out) };
            (format!("{o}/{r}"), n)
        } else {
            let children = self.store.children(&ln.child, false)?;
            let live = self.live_of(&ln.child).unwrap_or(Value::Null);
            let evidence = CloseEvidence::new(ln, &live, &children);
            let candidate = if let Some(parsed) = crate::board::parse_github_issue_only(&ln.label) {
                let Some((o, r, n)) = parsed.github_parts() else { return Ok(out) };
                (format!("{o}/{r}"), n)
            } else {
                match &evidence.worker_issue {
                    WorkerIssue::Conflict => return Ok(out),
                    WorkerIssue::Match(repo, number) => {
                        out.worker_issue = Some(format!("{repo}#{number}"));
                        (repo.clone(), *number)
                    }
                    WorkerIssue::None if !refreshed => return Ok(out),
                    WorkerIssue::None => {
                        let Some((short, number)) = crate::flow::short_label_issue(&ln.label) else { return Ok(out) };
                        let Some(pid) = evidence.project.as_deref() else { return Ok(out) };
                        let budget = issue_verify_budget();
                        if budget.is_zero() {
                            return Ok(out);
                        }
                        let Some(repo) = tokio::time::timeout(budget, self.project_github_repo_by_id(pid))
                            .await
                            .ok()
                            .flatten()
                            .and_then(|r| crate::flow::matching_github_repo(&r, short))
                        else {
                            return Ok(out);
                        };
                        if evidence.pr_repos.iter().any(|r| !r.eq_ignore_ascii_case(&repo)) {
                            return Ok(out);
                        }
                        (repo, number)
                    }
                }
            };
            out.evidence = Some(evidence);
            if crate::flow::short_label_issue(&ln.label).is_some() {
                out.closed_repo = Some(candidate.0.clone());
            }
            candidate
        };
        let Some((owner, name)) = repo.split_once('/') else { return Ok(out) };
        let budget = issue_verify_budget();
        if budget.is_zero() {
            return Ok(out);
        }
        match tokio::time::timeout(budget, crate::github::read_issue_node(&*self.github, owner, name, number)).await {
            Ok(Ok(node)) => {
                if ln.identity.issue.is_none() {
                    let verified = crate::board::parse_github_issue_only(&node.url)
                        .and_then(|p| p.github_parts().map(|(o, r, n)| format!("{o}/{r}#{n}")))
                        .unwrap_or_else(|| format!("{}#{}", node.repo, node.number));
                    out.issue = Some(verified);
                    out.closed_repo = None;
                }
                out.node = Some(node.id);
            }
            Ok(Err(e)) => {
                if !e.permission && crate::board::not_found(&e) {
                    out.issue_missing = true;
                    out.closed_repo = None;
                    out.worker_issue = None;
                }
                tracing::debug!("verifying {}'s issue {repo}#{number} failed: {}", ln.label, e.message);
            }
            Err(_) => tracing::debug!("verifying {}'s issue {repo}#{number} timed out", ln.label),
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn relay_up(
        &self,
        mut ln: Link,
        ticket: Link,
        kind: &str,
        handle: &str,
        body: &str,
        options: Option<Vec<String>>,
        blocker: Blocker<'_>,
    ) -> Result<Value> {
        let now = self.now();
        let gate = ln.gate.clone().filter(|_| kind == "gate").unwrap_or_else(|| kind.to_string());
        let worker = CardWorker { thread: ln.child.clone(), label: ln.label.clone(), link: ln.link.clone(), gate };
        let options = options.unwrap_or_else(|| reply_options(body));
        let card = self.board_card(NewCard {
            kind,
            label: Some(&ticket.label),
            ticket: Some(&ticket.child),
            link: ln.link.as_deref(),
            body,
            handle: Some(handle),
            options: Some(options.clone()),
            pr: None,
            approval: None,
            offer: None,
            worker: Some(&worker),
            blocker,
            escalation: None,
            watch: None,
        })?;
        let what = if kind == "gate" { format!("{} gate", worker.gate) } else { kind.to_string() };
        let note = format!(
            "{what} from {} ({handle}) went straight to the board as card {card}: {}",
            ln.label,
            crate::board::flat_head(body, 120)
        );
        let h = self.store.msg_new(WATCHER, &ticket.child, HANDLED, &note, &now)?;
        ln.unread.push(h);
        if kind == "blocker" && ln.gate.is_none() {
            ln.gate = Some(BLOCKER_GATE.into());
            ln.gate_since = Some(now);
        }
        self.store.link_save(&ln)?;
        self.sync_relay_gate(&ticket.child)?;
        let mut out = json!({"handle": handle, "delivery": "board", "card": card, "options": options,
            "detail": format!("on the user's board as {card}, past your parent; the answer arrives here as an [inspan reply]")});
        if kind == "gate" && options.is_empty() {
            out["warning"] = json!(NO_BUTTONS);
        }
        blocker.snoozed(&mut out);
        Ok(out)
    }

    pub(crate) fn sync_merge_gate_pr(&self, ticket: &str) -> Result<()> {
        let Some(mut t) = self.store.link_get(ticket)?.filter(|t| !t.closed && t.gate.as_deref() == Some("merge"))
        else {
            return Ok(());
        };
        let Some((repo, number)) = &t.gate_pr else { return Ok(()) };
        let cards = self.cards()?;
        let own =
            |c: &crate::board::Card| c.kind == "gate" && c.worker.is_none() && c.ticket.as_deref() == Some(ticket);
        if cards.iter().any(|c| own(c) && c.pr.as_ref().is_some_and(|p| p.repo == *repo && p.number == *number)) {
            return Ok(());
        }
        t.gate_pr = cards
            .iter()
            .filter(|c| own(c))
            .find_map(|c| c.pr.as_ref().filter(|p| p.ready).map(|p| (p.repo.clone(), p.number)));
        self.store.link_save(&t)
    }

    pub(crate) fn sync_relay_gate(&self, ticket: &str) -> Result<()> {
        let Some(mut t) = self.store.link_get(ticket)?.filter(|t| !t.closed) else { return Ok(()) };
        if t.gate.as_deref().is_some_and(|g| !g.starts_with(RELAY_GATE)) {
            return Ok(());
        }
        let cards = self.cards()?;
        let held = cards.iter().rev().filter(|c| c.ticket.as_deref() == Some(ticket)).find_map(|c| c.worker.as_ref());
        let want = held.map(|w| format!("{RELAY_GATE}{}", w.gate));
        if t.gate != want {
            t.gate_since = want.as_ref().map(|_| self.now());
            t.gate = want;
            t.nudges = 0;
            t.escalated = false;
            self.store.link_save(&t)?;
        }
        Ok(())
    }

    pub(crate) fn release_relayed(&self, card: &crate::board::Card) -> Result<()> {
        let (Some(w), Some(ticket)) = (&card.worker, &card.ticket) else { return Ok(()) };
        if card.kind == "blocker"
            && let Some(mut wl) = self.store.link_get(&w.thread)?
            && wl.gate.as_deref() == Some(BLOCKER_GATE)
            && !self
                .cards()?
                .iter()
                .any(|c| c.kind == "blocker" && c.worker.as_ref().is_some_and(|o| o.thread == w.thread))
        {
            wl.gate = None;
            wl.gate_since = None;
            wl.worker_gate_pr = None;
            self.store.link_save(&wl)?;
        }
        self.sync_relay_gate(ticket)
    }

    pub(crate) fn rearm_revived(&self, card: &crate::board::Card) -> Result<()> {
        let Some(ticket) = card.ticket.as_deref() else { return Ok(()) };
        match &card.worker {
            Some(w) => {
                if card.kind == "blocker"
                    && let Some(mut wl) = self.store.link_get(&w.thread)?.filter(|l| !l.closed && l.gate.is_none())
                {
                    wl.gate = Some(BLOCKER_GATE.into());
                    wl.gate_since = Some(self.now());
                    self.store.link_save(&wl)?;
                }
                self.sync_relay_gate(ticket)
            }
            None => {
                let Some(p) = card.pr.as_ref().filter(|p| p.ready && card.kind == "gate") else { return Ok(()) };
                if let Some(mut t) = self
                    .store
                    .link_get(ticket)?
                    .filter(|t| !t.closed && t.gate.as_deref() == Some("merge") && t.gate_pr.is_none())
                {
                    t.gate_pr = Some((p.repo.clone(), p.number));
                    self.store.link_save(&t)?;
                }
                Ok(())
            }
        }
    }

    pub(crate) fn release_worker_holds(&self, ticket: &str) -> Result<()> {
        for mut w in self.store.children(ticket, true)? {
            if w.gate.as_deref() == Some(BLOCKER_GATE) {
                release_hold(&mut w);
                self.store.link_save(&w)?;
            }
        }
        Ok(())
    }

    fn drop_relayed(&self, worker: &str, ticket: &str, note: &str) -> Result<()> {
        let mine = |c: &crate::board::Card| c.worker.as_ref().is_some_and(|w| w.thread == worker);
        self.resolve_cards(mine, note)?;
        self.sync_relay_gate(ticket)
    }

    async fn reply(&self, me: &str, a: ReplyArgs) -> Result<Value> {
        if a.body.trim().is_empty() {
            bail!("wf.reply: empty body");
        }
        let _g = self.lock.lock().await;
        let ln = match (a.to.as_deref(), a.ask.as_deref()) {
            (Some(to), _) => self.find_child(me, to)?,
            (None, Some(ask)) => self.child_by_thread(me, &self.asked_worker(me, ask)?)?,
            (None, None) => bail!("wf.reply needs to (a child's label or thread id), or ask"),
        };
        if ln.closed && !a.reopen {
            bail!("the link to {} is closed; pass reopen: true to send anyway (it starts a new turn there)", ln.label);
        }
        let settles = a.ask.as_deref().map(|ask| self.asked_relayed_card(me, &ln.child, ask)).transpose()?;
        let handle = self.store.msg_new(me, &ln.child, "reply", &a.body, &self.now())?;
        let text = format!(
            "{}\n{}",
            header("reply", "parent", &handle, None),
            capped(&a.body, &handle, self.config().reply_cap)
        );
        let allow_closed = ln.closed && a.reopen;
        if allow_closed {
            self.reach.hit(ReachPoint::ReplyReopenedClosed);
        }
        let mut out = self.send_wake_inner(&ln.child, Some(ln.stamp()), &text, &handle, allow_closed).await?;
        if let Some(card) = settles.filter(|_| out["delivery"] != "noted") {
            let label = self.store.link_get(me)?.map(|l| l.label).unwrap_or_else(|| me.to_string());
            if self.settle_relayed(&card, &label)? {
                out["settled"] = json!(card.id);
            }
        }
        Ok(out)
    }

    async fn gate(&self, me: &str, a: GateArgs) -> Result<Value> {
        if a.clear == a.open.is_some() {
            bail!("wf.gate takes {{open: \"<what>\"}} or {{clear: true}}");
        }
        let _g = self.lock.lock().await;
        let mut ln = self
            .store
            .link_get(me)?
            .filter(|l| !l.closed)
            .ok_or_else(|| anyhow!("this thread has no open parent link to hold a gate on"))?;
        let was_merge = ln.gate.as_deref() == Some("merge");
        let prev_pr = ln.gate_pr.clone();
        self.store.waiting_unrevive(BOARD, me, &self.revive_since())?;
        ln.gate = a.open.as_deref().map(gate_name);
        ln.gate_since = ln.gate.as_ref().map(|_| self.now());
        ln.gate_pr = None;
        ln.worker_gate_pr = None;
        ln.nudges = 0;
        ln.escalated = false;
        self.retire_escalation(&mut ln, REPORTED_AGAIN)?;
        self.store.link_save(&ln)?;
        if a.clear && ln.parent == BOARD {
            self.resolve_cards(
                |c| {
                    let is_ready = c.pr.as_ref().is_some_and(|p| p.ready);
                    let matches_gate_pr = was_merge
                        && prev_pr
                            .as_ref()
                            .is_some_and(|(r, n)| c.pr.as_ref().is_some_and(|p| p.repo == *r && p.number == *n));
                    c.kind == "gate"
                        && c.worker.is_none()
                        && c.ticket.as_deref() == Some(ln.child.as_str())
                        && (self.sentinel(Sentinel::GateClearWipesOtherReady) || !is_ready || matches_gate_pr)
                },
                "gate cleared in the ticket",
            )?;
            let next_ready = self.cards()?.into_iter().find_map(|c| {
                (c.kind == "gate" && c.worker.is_none() && c.ticket.as_deref() == Some(ln.child.as_str()))
                    .then(|| c.pr.filter(|p| p.ready).map(|p| (p.repo, p.number)))
                    .flatten()
            });
            if let Some(next_pr) = next_ready {
                self.reach.hit(ReachPoint::GateClearPreservedReadyCard);
                ln.gate = Some("merge".into());
                ln.gate_since = Some(self.now());
                ln.gate_pr = Some(next_pr);
                self.store.link_save(&ln)?;
            } else {
                self.sync_relay_gate(&ln.child)?;
            }
        } else if a.clear {
            self.drop_relayed(&ln.child, &ln.parent, "gate cleared by the worker")?;
        }
        let gate = self.store.link_get(me)?.and_then(|l| l.gate);
        Ok(json!({"gate": gate}))
    }

    async fn pause(&self, me: &str, a: PauseArgs) -> Result<Value> {
        let _g = self.lock.lock().await;
        let mut ln = match a.child.as_deref() {
            Some(child) => self.find_child(me, child)?,
            None => self
                .store
                .link_get(me)?
                .ok_or_else(|| anyhow!("this thread has no parent link to pause; pass {{child}} to pause a child"))?,
        };
        if ln.closed {
            bail!("{}'s link is closed; there is nothing to pause", ln.label);
        }
        self.set_paused(&mut ln, a.paused.unwrap_or(true));
        self.store.link_save(&ln)?;
        Ok(json!({"label": ln.label, "paused": ln.paused_at.is_some()}))
    }

    pub(crate) fn set_paused(&self, ln: &mut Link, paused: bool) {
        if paused == ln.paused_at.is_some() {
            return;
        }
        ln.paused_at = paused.then(|| self.now());
        self.flow_soon();
        ln.nudges = 0;
        ln.escalated = false;
        ln.last_nudge = None;
    }

    fn find_child(&self, me: &str, reference: &str) -> Result<Link> {
        self.store
            .children(me, false)?
            .into_iter()
            .rev()
            .find(|l| l.child == reference || l.label == reference)
            .ok_or_else(|| anyhow!("{reference:?} is not a child link of this thread; wf.board() lists them"))
    }

    fn child_by_thread(&self, me: &str, thread: &str) -> Result<Link> {
        self.store
            .children(me, false)?
            .into_iter()
            .rev()
            .find(|l| l.child == thread)
            .ok_or_else(|| anyhow!("{thread:?} is not a child link of this thread; wf.board() lists them"))
    }

    async fn close(&self, me: &str, child: &str) -> Result<Value> {
        let _g = self.lock.lock().await;
        let _routing = self.store.lock_routing().await?;
        let mut ln = self.find_child(me, child)?;
        ln.closed = true;
        ln.closed_at = Some(self.now());
        ln.closed_how = Some("closed-by-parent".into());
        if !self.sentinel(Sentinel::CloseKeepsGate) {
            ln.gate = None;
            ln.gate_since = None;
            ln.gate_pr = None;
            ln.worker_gate_pr = None;
        }
        if let Some(dropped) = self.store.close_by_parent(&ln, !self.sentinel(Sentinel::OutboxNoPurge))? {
            if dropped > 0 {
                self.reach.hit(ReachPoint::OutboxHeldThenClosed);
            }
            self.flow_soon();
        }
        if ln.parent != BOARD {
            self.drop_relayed(&ln.child, &ln.parent, "the worker's link closed")?;
        }
        Ok(json!({"closed": ln.label}))
    }

    async fn inbox(&self, me: &str) -> Result<Value> {
        let _g = self.lock.lock().await;
        let mut out = Vec::new();
        for mut ln in self.store.children(me, false)? {
            if ln.unread.is_empty() {
                continue;
            }
            for h in &ln.unread {
                if let Some(m) = self.store.msg_get(h)? {
                    out.push(json!({"handle": h, "at": local_clock(&m.at), "label": ln.label, "kind": m.kind, "head": m.head(160)}));
                }
            }
            ln.unread.clear();
            self.store.link_save(&ln)?;
        }
        Ok(Value::Array(out))
    }

    fn show(&self, handle: &str) -> Result<Value> {
        if let Some(m) = self.store.msg_get(handle)? {
            return Ok(json!(m));
        }
        if let Some(m) = self.map_report_by_handle(handle)? {
            return Ok(json!(m));
        }
        bail!("no message {handle:?} (only the most recent 5000 are kept)")
    }

    pub(crate) async fn board_of(&self, me: &str, all: bool) -> Result<Value> {
        let (parent, kids) = {
            let _g = self.lock.lock().await;
            (self.store.link_get(me)?, self.store.children(me, !all)?)
        };
        let mut children = Vec::new();
        for k in kids {
            let live = if k.closed { None } else { self.read_thread(&k.child).await.ok() };
            let status = match (&live, k.closed) {
                (_, true) => k.closed_how.clone().unwrap_or_else(|| "closed".into()),
                (Some(th), _) => th["status"].as_str().unwrap_or("?").to_string(),
                (None, _) => "unreachable".into(),
            };
            let live = live.unwrap_or(Value::Null);
            let last = self.store.msg_last_from(&k.child)?;
            children.push(json!({
                "label": k.label, "role": k.role, "thread": k.child, "link": k.link.clone().or_else(|| live["link"].as_str().map(String::from)),
                "status": status, "asks": count(&live["pendingRequestCount"]), "background": count(&live["pendingBackgroundTasks"]),
                "gate": k.gate, "paused": k.paused_at.is_some(),
                "issue": k.identity.issue, "parentIssue": k.identity.parent_issue, "part": k.identity.part,
                "profile": k.profile,
                "lastUp": local_clock(&k.last_up), "nudges": k.nudges, "unread": k.unread.len(),
                "settled": k.settled_at.is_some(),
                "last": last.map(|m| json!({"handle": m.handle, "kind": m.kind, "head": m.head(90)})),
            }));
        }
        let parent = parent.map(
            |p| json!({"thread": p.parent, "label": p.label, "closed": p.closed, "gate": p.gate, "profile": p.profile}),
        );
        Ok(json!({"parent": parent, "children": children}))
    }

    pub(crate) async fn lock_recipient(
        &self,
        to: &str,
    ) -> Result<(tokio::sync::MutexGuard<'_, ()>, Option<crate::store::DispatchGuard>)> {
        loop {
            let dispatch = self.store.lock_dispatch(to).await?;
            if let Ok(guard) = self.lock.try_lock() {
                return Ok((guard, dispatch));
            }
            // A local flush may be waiting for this recipient while it holds the workflow lock.
            drop(dispatch);
            drop(self.lock.lock().await);
        }
    }

    async fn adopt(&self, me: &str, from: &str) -> Result<Value> {
        let (_g, dispatch) = self.lock_recipient(from).await?;
        let routing = self.store.lock_routing().await?;
        let children = self.store.children(from, true)?;
        let workers: Vec<String> = children.iter().map(|l| l.child.clone()).collect();
        let adopted: Vec<String> = children.iter().map(|l| l.label.clone()).collect();
        let prs: Vec<(String, u64)> =
            children.iter().filter_map(|l| l.pr.as_ref().map(|p| (p.repo.clone(), p.number))).collect();
        let mut leases = HashMap::new();
        let mut claim = |repo: &str, pr: u64| -> Result<()> {
            if let std::collections::hash_map::Entry::Vacant(entry) = leases.entry((repo.to_owned(), pr)) {
                let Some(lease) = self.try_lease_merge(repo, pr)? else {
                    bail!("a merge is running for {repo}#{pr}; retry adoption when it finishes");
                };
                entry.insert(lease);
            }
            Ok(())
        };
        for (repo, number) in &prs {
            claim(repo, *number)?;
        }
        let answers: Vec<_> = self.answered_all()?.into_iter().filter(|a| workers.contains(&a.worker)).collect();
        for a in &answers {
            claim(&a.repo, a.pr)?;
        }
        let relayed = |c: &crate::board::Card| {
            c.ticket.as_deref() == Some(from)
                && (c.worker.as_ref().is_some_and(|w| workers.contains(&w.thread))
                    || c.pr.as_ref().is_some_and(|p| {
                        (p.ready && prs.contains(&(p.repo.clone(), p.number)))
                            || answers.iter().any(|a| {
                                a.approval.is_some() && a.repo == p.repo && a.pr == p.number && a.approval == c.approval
                            })
                    }))
        };
        let moved: Vec<crate::board::Card> = self.cards()?.into_iter().filter(relayed).collect();
        let heir = self.store.link_get(me)?;
        let mut seen_prs: Vec<(String, u64)> = prs.clone();
        for ln in &children {
            if let Some(p) = &ln.pr {
                for (r, n) in &p.followups {
                    if !seen_prs.iter().any(|(er, en)| er == r && en == n) {
                        seen_prs.push((r.clone(), *n));
                    }
                }
            }
            if let Some(live) = self.live_of(&ln.child) {
                let urls = live["prs"].as_array().into_iter().flatten().chain([&live["pr"]["url"]]);
                let forges = self.config().forges.clone();
                for r in urls.filter_map(Value::as_str).flat_map(|u| crate::reconcile::change_refs(u, &forges)) {
                    let repo = r.key();
                    if !seen_prs.iter().any(|(er, en)| er == &repo && *en == r.number) {
                        seen_prs.push((repo, r.number));
                    }
                }
            }
        }
        for c in &moved {
            if let Some(p) = &c.pr
                && !seen_prs.iter().any(|(er, en)| er == &p.repo && *en == p.number)
            {
                seen_prs.push((p.repo.clone(), p.number));
            }
        }
        for a in &answers {
            if !seen_prs.iter().any(|(repo, pr)| repo == &a.repo && *pr == a.pr) {
                seen_prs.push((a.repo.clone(), a.pr));
            }
        }
        for (repo, number) in &seen_prs {
            claim(repo, *number)?;
        }
        let state =
            crate::store::AdoptionState { cards: &moved, answers: &answers, seen_prs: &seen_prs, heir: heir.as_ref() };
        let closing = self.store.adopt_links(from, me, children, &self.now(), state)?;
        let open_cards = self.cards()?;
        for (repo, number) in &seen_prs {
            if me != BOARD && me != from {
                self.reach.note_adopted(repo, *number, me);
            }
        }
        let moved_merge_pr = moved
            .iter()
            .filter(|c| c.worker.is_none() && c.kind == "gate")
            .find_map(|c| c.pr.as_ref().map(|p| (p.repo.clone(), p.number)))
            .or_else(|| {
                open_cards.iter().find_map(|c| {
                    (c.ticket.as_deref() == Some(me) && c.worker.is_none())
                        .then(|| {
                            c.pr.as_ref()
                                .filter(|p| p.ready && prs.contains(&(p.repo.clone(), p.number)))
                                .map(|p| (p.repo.clone(), p.number))
                        })
                        .flatten()
                })
            });
        let has_ready_merge = moved_merge_pr.is_some();
        if has_ready_merge {
            let me_ready = open_cards
                .iter()
                .filter(|c| {
                    c.kind == "gate"
                        && c.worker.is_none()
                        && c.ticket.as_deref() == Some(me)
                        && c.pr.as_ref().is_some_and(|p| p.ready)
                })
                .count();
            if me_ready >= 2 {
                self.reach.hit(ReachPoint::TwoReadyCardsOneTicket);
            }
            self.store.waiting_resolve_releasing(BOARD, &[], &[from], "moved to the adopting ticket", &self.now())?;
            self.sync_merge_gate_pr(from)?;
            if let Some(mut t) = heir.filter(|t| !t.closed)
                && t.gate.as_deref().is_none_or(|g| g == "merge" || g.starts_with(RELAY_GATE))
            {
                let already_merge = t.gate.as_deref() == Some("merge");
                t.gate = Some("merge".into());
                t.gate_since = Some(self.now());
                if !already_merge {
                    t.gate_pr = moved_merge_pr;
                }
                t.nudges = 0;
                t.escalated = false;
                self.store.link_save(&t)?;
            }
        }
        if !moved.is_empty() || has_ready_merge {
            self.sync_relay_gate(from)?;
            self.sync_relay_gate(me)?;
            self.changed();
        }
        let unlinked = self.store.link_get(me)?.is_none_or(|l| l.closed);
        let pending = self.store.pending_retarget(from, me, unlinked)?;
        drop(leases);
        drop(routing);
        drop(dispatch);
        if !closing.is_empty() && from != me {
            if me == BOARD {
                self.changed();
            } else if !self.watcher_alive() {
                let flush = self.flush_outbox(Some(me), true, Some(&closing)).await?;
                if let Some(handle) = flush.dropped.iter().flat_map(|(_, hs)| hs).find(|h| closing.contains(h)) {
                    bail!("adoption saved, but the recipient's link is closed; handoff {handle} was dropped");
                }
                if let Some(error) = flush.errors.first() {
                    bail!("adoption saved, but handoff delivery failed ({error}); retry wf.adopt");
                }
            }
        }
        Ok(json!({"adopted": adopted, "pending": pending}))
    }

    async fn sweep(&self, me: &str) -> Result<Value> {
        let _g = self.lock.lock().await;
        self.reach.hit(ReachPoint::SweepExecuted);
        let open: Vec<String> = self.store.children(me, true)?.into_iter().map(|l| l.label).collect();
        let mut dropped = Vec::new();
        for p in self.store.pending_all()?.into_iter().filter(|p| p.parent == me) {
            self.store.pending_remove(&p.parent, &p.label)?;
            dropped.push(p.label);
        }
        let parent_open = self.store.link_get(me)?.is_some_and(|l| !l.closed);
        Ok(json!({"open": open, "dropped": dropped, "parentOpen": parent_open}))
    }

    fn waiting_add(&self, me: &str, text: &str, from: Option<String>, link: Option<String>) -> Result<Value> {
        if text.trim().is_empty() {
            bail!("wf.waiting.add: empty text");
        }
        Ok(json!({"id": self.alloc_waiting(me, text, from, link, None)?}))
    }

    fn waiting_resolve(&self, me: &str, id: &str, note: Option<&str>) -> Result<Value> {
        match self.store.waiting_resolve(me, id, note, &self.now())? {
            Some(text) => Ok(json!({"id": id, "text": text, "resolved": true})),
            None => bail!("no open waiting-list item {id:?}; wf.waiting.list() shows the open ones"),
        }
    }

    pub(crate) async fn flush_to(&self, to: &str) -> Result<()> {
        let _g = self.lock.lock().await;
        self.flush_outbox(Some(to), !self.watcher_alive(), None).await.map(|_| ())
    }

    fn note_dropped(&self, handles: &[String]) -> Result<()> {
        const KEEP_MS: i64 = 24 * 60 * 60 * 1000;
        if self.store.outbox_note_dropped(handles, self.clock.now().as_millisecond(), KEEP_MS)? {
            self.changed();
        }
        Ok(())
    }

    pub(crate) async fn send_wake_to(&self, ln: &Link, text: &str, handle: &str) -> Result<Value> {
        self.send_wake_bound(&ln.child, Some(ln.stamp()), text, handle).await
    }

    pub(crate) async fn send_wake_bound(
        &self,
        to: &str,
        stamp: Option<crate::store::Stamp>,
        text: &str,
        handle: &str,
    ) -> Result<Value> {
        self.send_wake_inner(to, stamp, text, handle, false).await
    }

    async fn send_wake_inner(
        &self,
        to: &str,
        stamp: Option<crate::store::Stamp>,
        text: &str,
        handle: &str,
        allow_closed: bool,
    ) -> Result<Value> {
        self.store.outbox_push_routed(to, stamp, text, handle, &self.now(), allow_closed)?;
        self.deliver_queued(to, handle).await
    }

    pub(crate) async fn deliver_queued(&self, to: &str, handle: &str) -> Result<Value> {
        let force = !self.watcher_alive();
        let f = self.flush_outbox(Some(to), force, None).await?;
        if f.dropped.iter().any(|(_, hs)| hs.iter().any(|h| h == handle)) {
            return Ok(json!({"handle": handle, "delivery": "noted",
                "detail": "the recipient's link closed or it rejoined for another task; wake dropped"}));
        }
        if f.sent.iter().any(|(_, hs)| hs.iter().any(|h| h == handle)) {
            return Ok(json!({"handle": handle, "delivery": "sent"}));
        }
        if self.store.outbox_was_dropped(handle)? {
            return Ok(json!({"handle": handle, "delivery": "noted",
                "detail": "the recipient's link closed or it rejoined for another task; wake dropped"}));
        }
        if self.store.msg_get(handle)?.is_some_and(|m| m.to == BOARD && CLOSING.contains(&m.kind.as_str())) {
            return Ok(json!({"handle": handle, "delivery": "board", "detail": "on the board's activity feed"}));
        }
        let detail = match f.errors.first() {
            Some(e) => format!("delivery failed ({e}); the watcher retries"),
            None => "the recipient is mid-turn; the watcher delivers it, merged with anything else queued, when the turn ends".into(),
        };
        Ok(json!({"handle": handle, "delivery": "queued", "detail": detail}))
    }

    fn digest_for(&self, parent: &str, exclude: &[String]) -> Result<(String, Consumed)> {
        let cap = self.config().digest_lines;
        let mut lines = Vec::new();
        let mut consumed = Vec::new();
        let mut overflow = 0;
        for ln in self.store.children(parent, false)? {
            let mut notes = Vec::new();
            let mut entries = Vec::new();
            for h in ln.unread.iter().filter(|h| !exclude.contains(h)) {
                match self.store.msg_get(h)? {
                    Some(m) if m.kind == HANDLED => entries.push((
                        format!("- handled for you {}: {} [{}]", local_clock(&m.at), m.head(200), m.handle),
                        vec![m.handle],
                    )),
                    Some(m) => notes.push(m),
                    None => {}
                }
            }
            if let Some(last) = notes.last() {
                let more = if notes.len() > 1 { format!(" (+{} earlier)", notes.len() - 1) } else { String::new() };
                let line =
                    format!("- {} {} {} [{}]{more}", ln.label, local_clock(&last.at), last.head(120), last.handle);
                entries.push((line, notes.iter().map(|m| m.handle.clone()).collect()));
            }
            let mut done = Vec::new();
            for (line, handles) in entries {
                if lines.len() >= cap {
                    overflow += 1;
                    continue;
                }
                lines.push(line);
                done.extend(handles);
            }
            if !done.is_empty() {
                consumed.push((ln.child.clone(), done));
            }
        }
        if overflow > 0 {
            lines.push(format!("- ... {overflow} more lines: wf.inbox()"));
        }
        if lines.is_empty() {
            return Ok((String::new(), consumed));
        }
        Ok((
            format!("\n\nNotes since your last wake (wf.show(\"<msg>\") for one in full):\n{}", lines.join("\n")),
            consumed,
        ))
    }

    async fn flush_outbox(&self, only_to: Option<&str>, force: bool, only_handles: Option<&[String]>) -> Result<Flush> {
        self.store.outbox_drop_to(BOARD)?;
        let mut groups: Vec<(String, Vec<crate::store::OutboxItem>)> = Vec::new();
        for item in self.store.outbox_all()? {
            if only_handles.is_some_and(|handles| !handles.contains(&item.handle)) {
                continue;
            }
            match groups.iter_mut().find(|(to, _)| *to == item.to) {
                Some((_, g)) => g.push(item),
                None => groups.push((item.to.clone(), vec![item])),
            }
        }
        let mut f = Flush { sent: Vec::new(), dropped: Vec::new(), errors: Vec::new() };
        let all_held = |items: &mut Vec<crate::store::OutboxItem>| -> Result<bool> {
            if items.iter().any(watcher_wake) {
                let snoozed = self.links_awaiting_input()?;
                items.retain(|i| !snoozed_wake(i, &snoozed));
            }
            Ok(items.is_empty())
        };
        for (to, mut items) in groups {
            if only_to.is_some_and(|o| o != to) {
                continue;
            }
            if all_held(&mut items)? {
                continue;
            }
            let hold = |th: &Value, first: &crate::store::OutboxItem| {
                ACTIVE.contains(&th["status"].as_str().unwrap_or(""))
                    && self.mins(Some(&first.queued)).unwrap_or(0.0) < self.config().max_hold_minutes
            };
            let held = !force && self.read_thread(&to).await.is_ok_and(|th| hold(&th, &items[0]));
            let _dispatch = self.store.lock_dispatch(&to).await?;
            if !self.sentinel(Sentinel::OutboxNoPurge) {
                let stale = self.store.outbox_stale_ids_to(&to)?;
                let (drop, keep): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| stale.contains(&i.id));
                if !drop.is_empty() {
                    let had_decision = drop.iter().any(|i| i.map_decision_meta.is_some());
                    let removed = self.store.outbox_ack(&to, &drop)?;
                    if !removed.is_empty() {
                        self.note_dropped(&removed)?;
                        f.dropped.push((to.clone(), removed));
                        if had_decision {
                            self.flow_soon();
                            self.kick_watcher();
                        }
                    }
                }
                if keep.is_empty() {
                    continue;
                }
                items = keep;
            }
            if !self.sentinel(Sentinel::OutboxNoPurge)
                && let Some(retired) = self.store.link_get(&to)?.filter(|l| l.closed)
            {
                let root = self.store.meta_get(&format!("root_binding:{to}"))? == Some(retired.binding.to_string());
                let (keep, drop): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| {
                    i.allow_closed
                        || (root && CLOSING.iter().any(|kind| i.text.starts_with(&format!("[inspan {kind} from="))))
                });
                if !drop.is_empty() {
                    let removed = self.store.outbox_ack(&to, &drop)?;
                    if !removed.is_empty() {
                        self.reach.hit(ReachPoint::OutboxHeldThenClosed);
                        f.dropped.push((to.clone(), removed));
                    }
                }
                if keep.is_empty() {
                    continue;
                }
                items = keep;
            }
            let bound_matches = |i: &crate::store::OutboxItem, live: Option<&crate::store::Link>| -> bool {
                if i.target_binding.is_none() && i.target_map.is_none() {
                    return true;
                }
                let Some(ln) = live else {
                    return false;
                };
                if let Some(want_b) = i.target_binding
                    && ln.binding != want_b
                {
                    return false;
                }
                if let Some(want_map) = i.target_map.as_deref() {
                    if ln.parent != crate::board::BOARD {
                        return false;
                    }
                    let raw = ln.identity.issue.as_deref().unwrap_or(&ln.label);
                    let got = self.jira_ticket(raw).map(|m| crate::store::map_target_id(&m));
                    if got.as_deref() != Some(want_map) {
                        return false;
                    }
                }
                if let Some(raw_meta) = i.map_decision_meta.as_deref() {
                    let Ok(v) = serde_json::from_str::<Value>(raw_meta) else { return false };
                    let (Some(seq), Some(watcher), Some(sigs), Some(true)) =
                        (v["seq"].as_i64(), v["watcher"].as_str(), v["sigs"].as_array(), v["cloudChecked"].as_bool())
                    else {
                        return false;
                    };
                    let Ok(Some(run_raw)) = self.store.flow_run_get(seq) else { return false };
                    let Ok(run) = serde_json::from_str::<crate::flow_run::FlowRun>(&run_raw) else { return false };
                    if !run.holds() {
                        return false;
                    }
                    let Some(by_child) = run.map_notices.get(watcher) else { return false };
                    let all_live = sigs.iter().all(|pair| {
                        let Some(pair) = pair.as_array() else { return false };
                        let (Some(nk), Some(sig)) =
                            (pair.first().and_then(Value::as_str), pair.get(1).and_then(Value::as_str))
                        else {
                            return false;
                        };
                        by_child.get(nk).is_some_and(|list| list.iter().any(|s| s == sig))
                    });
                    if !all_live {
                        return false;
                    }
                }
                true
            };
            if !self.sentinel(Sentinel::OutboxNoPurge)
                && items.iter().any(|i| i.target_binding.is_some() || i.target_map.is_some())
            {
                let live = self.store.link_get(&to)?.filter(|l| !l.closed);
                let (keep, drop): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| bound_matches(i, live.as_ref()));
                if !drop.is_empty() {
                    let had_decision = drop.iter().any(|i| i.map_decision_meta.is_some());
                    let removed = self.store.outbox_ack(&to, &drop)?;
                    if !removed.is_empty() {
                        self.note_dropped(&removed)?;
                        f.dropped.push((to.clone(), removed));
                        if had_decision {
                            self.flow_soon();
                            self.kick_watcher();
                        }
                    }
                }
                if keep.is_empty() {
                    continue;
                }
                items = keep;
            }
            if held {
                self.reach.hit(ReachPoint::OutboxHeld);
                continue;
            }
            let th = if force && !items.iter().any(watcher_wake) { None } else { self.read_thread(&to).await.ok() };
            if items.iter().any(watcher_wake) {
                let limited = match &th {
                    Some(th) => self.limit_status(&to, Some(th)).await,
                    None => None,
                };
                if limited != Some(false) {
                    items.retain(|i| !watcher_wake(i));
                }
            }
            self.drop_unasked_jira_requests(&to)?;
            let pending = self.store.outbox_ids_to(&to)?;
            items.retain(|item| pending.contains(&item.id));
            if all_held(&mut items)? {
                continue;
            }
            if !force && th.as_ref().is_some_and(|th| hold(th, &items[0])) {
                self.reach.hit(ReachPoint::OutboxHeld);
                continue;
            }
            if !self.sentinel(Sentinel::OutboxNoPurge)
                && items.iter().any(|i| i.target_binding.is_some() || i.target_map.is_some())
            {
                let live = self.store.link_get(&to)?.filter(|l| !l.closed);
                let (keep, drop): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| bound_matches(i, live.as_ref()));
                if !drop.is_empty() {
                    let had_decision = drop.iter().any(|i| i.map_decision_meta.is_some());
                    let removed = self.store.outbox_ack(&to, &drop)?;
                    if !removed.is_empty() {
                        self.note_dropped(&removed)?;
                        f.dropped.push((to.clone(), removed));
                        if had_decision {
                            self.flow_soon();
                            self.kick_watcher();
                        }
                    }
                }
                if keep.is_empty() {
                    continue;
                }
                items = keep;
            }
            // Send idempotent bound wakes (those carrying client_request_id) individually so retries
            // reuse the exact persisted clientRequestId even if later wakes enqueue for the same thread.
            let mut batches: Vec<Vec<crate::store::OutboxItem>> = Vec::new();
            for item in items {
                if item.client_request_id.is_some() {
                    batches.push(vec![item]);
                } else if let Some(last) = batches.last_mut().filter(|b| b[0].client_request_id.is_none()) {
                    last.push(item);
                } else {
                    batches.push(vec![item]);
                }
            }
            let mut delivered_all: Vec<String> = Vec::new();
            for mut batch in batches {
                let is_bound = batch.iter().any(|i| i.target_binding.is_some() || i.target_map.is_some());
                let cfg_pub = if is_bound { Some(self.config_publish_lock.lock().await) } else { None };
                if is_bound {
                    let pending_now = self.store.outbox_ids_to(&to)?;
                    batch.retain(|item| pending_now.contains(&item.id));
                    if batch.is_empty() {
                        drop(cfg_pub);
                        continue;
                    }
                    if !self.sentinel(Sentinel::OutboxNoPurge) {
                        let live = self.store.link_get(&to)?.filter(|l| !l.closed);
                        let (keep, drop_items): (Vec<_>, Vec<_>) =
                            batch.into_iter().partition(|i| bound_matches(i, live.as_ref()));
                        if !drop_items.is_empty() {
                            let had_decision = drop_items.iter().any(|i| i.map_decision_meta.is_some());
                            let removed = self.store.outbox_ack(&to, &drop_items)?;
                            if !removed.is_empty() {
                                self.note_dropped(&removed)?;
                                f.dropped.push((to.clone(), removed));
                                if had_decision {
                                    self.flow_soon();
                                    self.kick_watcher();
                                }
                            }
                        }
                        if keep.is_empty() {
                            drop(cfg_pub);
                            continue;
                        }
                        batch = keep;
                    }
                }
                let crid = batch.first().and_then(|i| i.client_request_id.clone());
                let handles: Vec<String> = batch.iter().map(|i| i.handle.clone()).collect();
                let mut text = batch.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n\n");
                let (digest, consumed) =
                    if crid.is_none() { self.digest_for(&to, &handles)? } else { (String::new(), Vec::new()) };
                text.push_str(&digest);
                let send = Message {
                    thread_id: to.clone(),
                    message: text,
                    delivery: Delivery::Queue,
                    client_request_id: crid,
                };
                let sent_res = self.harness().send(&send).await;
                drop(cfg_pub);
                match sent_res {
                    Err(e) => {
                        self.reach.hit(ReachPoint::OutboxSendFailed);
                        f.errors.push(format!("{to}: {e}"));
                        break;
                    }
                    Ok(_) => {
                        for (child, done) in consumed {
                            if let Some(mut l) = self.store.link_get(&child)? {
                                l.unread.retain(|h| !done.contains(h));
                                self.store.link_save(&l)?;
                            }
                        }
                        let sent = self.store.outbox_ack_delivered(&to, &batch)?;
                        delivered_all.extend(sent);
                    }
                }
            }
            if !delivered_all.is_empty() {
                f.sent.push((to, delivered_all));
            }
        }
        Ok(f)
    }

    fn report_once(
        &self,
        ln: &mut Link,
        key: String,
        watch: CardWatch,
        text: &str,
        actions: &mut Vec<String>,
    ) -> Result<()> {
        if ln.reported.contains(&key) {
            return Ok(());
        }
        let kind = "report";
        ln.reported.push(key.clone());
        let handle = self.store.msg_new(WATCHER, &ln.parent, kind, text, &self.now())?;
        self.deliver_up(ln, kind, &handle, text, Some(&watch))?;
        actions.push(format!("{kind} to {} about {}: {key}", ln.parent, ln.label));
        Ok(())
    }

    fn deliver_up(&self, ln: &Link, kind: &str, handle: &str, body: &str, watch: Option<&CardWatch>) -> Result<()> {
        if ln.parent == BOARD {
            self.board_card(NewCard {
                kind,
                label: Some(&ln.label),
                ticket: Some(&ln.child),
                link: ln.link.as_deref(),
                body,
                handle: Some(handle),
                options: None,
                pr: None,
                approval: None,
                offer: None,
                worker: None,
                blocker: crate::board::Blocker::default(),
                escalation: None,
                watch,
            })?;
            return Ok(());
        }
        let msg = format!("{}\n{body}", header(kind, &ln.label, handle, None));
        self.store.outbox_push(&ln.parent, &msg, handle, &self.now())
    }

    pub(crate) fn retire_escalation(&self, ln: &mut Link, note: &str) -> Result<usize> {
        if ln.escalated {
            return Ok(0);
        }
        let handle = ln.escalation.take().and_then(|e| e.handle);
        if ln.parent == BOARD {
            let ticket = ln.child.as_str();
            let mine = |c: &crate::board::Card| {
                c.kind == "escalate" && c.worker.is_none() && c.ticket.as_deref() == Some(ticket)
            };
            return Ok(self.resolve_cards(mine, note)?.len());
        }
        self.store.outbox_drop_escalation(&ln.parent, &ln.child, handle.as_deref())
    }

    fn ran_again(&self, ln: &mut Link, run: Option<&str>, status: &str, actions: &mut Vec<String>) -> Result<()> {
        if !ln.escalated {
            return Ok(());
        }
        let ended_badly = ENDED_BADLY.contains(&status);
        let handle = match &ln.escalation {
            None if ended_badly || (!ACTIVE.contains(&status) && status != "waiting") => {
                ln.escalation = Some(Escalation { handle: None, run: run.map(String::from) });
                return Ok(());
            }
            None => None,
            Some(e) if ended_badly || run.is_none() || run == e.run.as_deref() => return Ok(()),
            Some(e) => e.handle.clone(),
        };
        ln.escalated = false;
        ln.nudges = 0;
        let retired = self.retire_escalation(ln, "the thread ran again")?;
        if ln.parent != BOARD && retired == 0 {
            let which = handle.map(|h| format!(" ({h})")).unwrap_or_default();
            let body =
                format!("{} ran again after its escalation{which}; that escalation needs nothing now.", ln.label);
            ln.unread.push(self.store.msg_new(WATCHER, &ln.parent, "note", &body, &self.now())?);
        }
        actions.push(format!("{} ran again after its escalation", ln.label));
        Ok(())
    }

    fn retire_stale_escalations(&self) -> Result<()> {
        let recovered = |c: &crate::board::Card| {
            c.kind == "escalate"
                && c.worker.is_none()
                && c.ticket.as_deref().is_some_and(|t| {
                    self.store
                        .link_get(t)
                        .ok()
                        .flatten()
                        .is_some_and(|l| !l.closed && l.parent == BOARD && !l.escalated)
                })
        };
        self.resolve_cards(recovered, REPORTED_AGAIN)?;
        Ok(())
    }

    fn where_is(ln: &Link) -> String {
        ln.link.clone().unwrap_or_else(|| ln.child.clone())
    }

    pub(crate) async fn limited(&self, id: &str, read: Option<&Value>) -> bool {
        self.limit_status(id, read).await.unwrap_or(false)
    }

    async fn limit_status(&self, id: &str, read: Option<&Value>) -> Option<bool> {
        let thread = match read {
            Some(th) => serde_json::from_value::<Thread>(th.clone()).map_err(anyhow::Error::from),
            None => self.harness().read_thread(&ReadThread::latest(id)).await.map(|r| r.thread).map_err(Into::into),
        };
        let until = match thread {
            Ok(t) => self.limited_until(&t).await,
            Err(e) => Err(e),
        };
        match until {
            Ok(until) => Some(until.is_some()),
            Err(e) => {
                tracing::warn!("usage limit check skipped thread {id}: {}", self.t3.redact(format!("{e:#}")));
                None
            }
        }
    }

    async fn tick_link(
        &self,
        ln: &mut Link,
        snoozed: &HashSet<String>,
        actions: &mut Vec<String>,
        read: std::result::Result<Value, HarnessError>,
    ) -> Result<()> {
        let p = ln.params;
        let now = self.now();
        let th = match read {
            Ok(th) => th,
            Err(e) if e.is_not_found() => {
                ln.closed = true;
                ln.closed_at = Some(now.clone());
                ln.closed_how = Some("thread-gone".into());
                ln.gate = None;
                ln.gate_since = None;
                ln.gate_pr = None;
                ln.worker_gate_pr = None;
                if ln.parent != BOARD
                    && !self.sentinel(Sentinel::OutboxNoPurge)
                    && self.store.outbox_drop_to(&ln.child)? > 0
                {
                    self.reach.hit(ReachPoint::OutboxHeldThenClosed);
                }
                let body = format!("{}'s thread is gone; its link is closed.", ln.label);
                let h = self.store.msg_new(WATCHER, &ln.parent, "note", &body, &now)?;
                if ln.parent == BOARD {
                    self.reach.hit(ReachPoint::TicketThreadGone);
                } else {
                    self.reach.hit(ReachPoint::WorkerThreadGone);
                    ln.unread.push(h);
                    self.drop_relayed(&ln.child, &ln.parent, "worker thread gone")?;
                }
                actions.push(format!("closed {}: thread gone", ln.label));
                return Ok(());
            }
            Err(_) => return Ok(()),
        };
        if th["archived"] == true {
            ln.closed = true;
            ln.closed_at = Some(now);
            ln.closed_how = Some("archived".into());
            ln.gate = None;
            ln.gate_since = None;
            ln.gate_pr = None;
            ln.worker_gate_pr = None;
            if ln.parent != BOARD
                && !self.sentinel(Sentinel::OutboxNoPurge)
                && self.store.outbox_drop_to(&ln.child)? > 0
            {
                self.reach.hit(ReachPoint::OutboxHeldThenClosed);
            }
            if ln.parent == BOARD {
                self.reach.hit(ReachPoint::TicketArchived);
            } else {
                self.reach.hit(ReachPoint::WorkerArchived);
                self.drop_relayed(&ln.child, &ln.parent, "worker archived")?;
            }
            actions.push(format!("closed {}: archived", ln.label));
            return Ok(());
        }
        if let Some(url) = th["link"].as_str() {
            ln.link = Some(url.into());
        }
        let updated = th["updatedAt"].as_str();
        ln.last_seen = updated.map(String::from);
        let status = th["status"].as_str().unwrap_or("");
        let latest_run = th["latestRunId"].as_str().map(String::from);
        self.ran_again(ln, latest_run.as_deref(), status, actions)?;
        let own_wait = truthy(&th["blockedOnThreadWait"]) || truthy(&th["pendingBackgroundTasks"]);
        let busy = ACTIVE.contains(&status) || own_wait;
        let asks = truthy(&th["pendingRequestCount"]) || (status == "waiting" && !own_wait);
        if !ENDED_BADLY.contains(&status) && !ACTIVE.contains(&status) && status != "waiting" {
            ln.failed_runs = 0;
        }
        if !busy {
            ln.busy_since = None;
            ln.busy_run = None;
        } else {
            let run = th["activeRunId"].as_str().or(latest_run.as_deref()).map(String::from);
            let new_run = matches!((&ln.busy_run, &run), (Some(was), Some(is)) if was != is);
            if ln.busy_since.is_none() || new_run {
                ln.busy_since = Some(now.clone());
            }
            ln.busy_run = run.or(ln.busy_run.take());
        }
        if ln.paused_at.is_some() {
            self.reach.hit(ReachPoint::PausedLinkSkipped);
            return Ok(());
        }
        if snoozed.contains(&ln.child) {
            return Ok(());
        }
        let idle = self.mins(updated).unwrap_or(0.0);
        if asks {
            if idle >= p.down as f64 {
                let text = format!(
                    "{} is waiting on an answer to a question or approval in its own thread for {idle:.0} min: {}",
                    ln.label,
                    Self::where_is(ln)
                );
                let key = format!("asks@{}", latest_run.as_deref().unwrap_or("-"));
                let since = updated.map(String::from).unwrap_or_else(|| now.clone());
                let watch = CardWatch { cause: WatchCause::AwaitingAnswer, since };
                self.report_once(ln, key, watch, &text, actions)?;
            }
            return Ok(());
        }
        if busy {
            let since =
                ln.busy_since.as_deref().filter(|b| *b > ln.last_up.as_str()).unwrap_or(&ln.last_up).to_string();
            let quiet = self.mins(Some(&since)).unwrap_or(0.0);
            if ln.gate.is_none() && quiet >= p.stall as f64 {
                let text = format!(
                    "{} has been busy but sent nothing for {quiet:.0} min. t3.t3_thread_read shows where it is: {}",
                    ln.label,
                    Self::where_is(ln)
                );
                let key = format!("stall@{since}");
                if !ln.reported.contains(&key) {
                    self.reach.hit(ReachPoint::StallReported);
                }
                let watch = CardWatch { cause: WatchCause::BusyStall, since };
                self.report_once(ln, key, watch, &text, actions)?;
            }
            return Ok(());
        }
        if ln.gate.is_some() {
            return Ok(());
        }
        let bad_end = ENDED_BADLY.contains(&status) && ln.bad_run != latest_run;
        if !bad_end
            && ln.parent == BOARD
            && self.cards()?.iter().any(|c| c.ticket.as_deref() == Some(&ln.child) && !c.asked.is_empty())
        {
            return Ok(());
        }
        if !bad_end && self.config().board.reconcile_idle_minutes > 0 && ln.pr.as_ref().is_some_and(|p| p.waiting) {
            return Ok(());
        }
        let since_nudge = ln.last_nudge.as_deref().and_then(|t| self.mins(Some(t)));
        let due = bad_end || (idle >= p.down as f64 && since_nudge.is_none_or(|s| s >= p.down as f64));
        if !due || self.limited(&ln.child, Some(&th)).await {
            return Ok(());
        }
        let stop = match latest_run.as_deref() {
            Some(run) if bad_end && status == "failed" => self.store.limit_stop(&ln.child, run)?,
            _ => None,
        };
        if stop.is_some_and(|s| s.limit) {
            ln.bad_run = latest_run;
            ln.last_nudge = Some(now.clone());
            let why = "Your last run stopped on a usage limit, which has now reset.";
            self.nudge(ln, why, "", format!("nudge {} after its usage limit reset", ln.label), actions).await?;
            return Ok(());
        }
        if ln.nudges >= p.miss {
            if !ln.escalated {
                if ln.parent != BOARD && self.limited(&ln.parent, None).await {
                    return Ok(());
                }
                let in_a_row = ln.failed_runs.clamp(0, ln.nudges) + 1;
                if ln.parent == BOARD {
                    if bad_end {
                        ln.bad_run = latest_run.clone();
                        ln.failed_runs = if status == "failed" { in_a_row } else { 0 };
                    }
                    let esc = CardEscalation {
                        reason: if bad_end { EscalationReason::Failed } else { EscalationReason::Idle },
                        idle_since: updated.unwrap_or(&ln.last_up).to_string(),
                        nudges: ln.nudges,
                        failed_runs: bad_end.then_some(if status == "failed" { in_a_row } else { 1 }),
                        ended: bad_end.then(|| status.to_string()),
                        thread: None,
                        recovered: false,
                    };
                    if !self.escalate_to_board(ln, &esc, latest_run, &now)? {
                        return Ok(());
                    }
                } else {
                    let how = match status {
                        "failed" if bad_end => format!("failed {in_a_row} runs in a row"),
                        _ if bad_end => format!("had its last run end {status}"),
                        _ => format!("has sat idle for {idle:.0} min"),
                    };
                    let body = format!(
                        "{} {how} through {} nudges, with no gate open. Look at it \
                     (t3.t3_thread_read), then wf.reply, relaunch it, or {}. Its thread: {}",
                        ln.label,
                        ln.nudges,
                        crate::store::close_call(&ln.child),
                        Self::where_is(ln)
                    );
                    let _routing = self.store.lock_routing().await?;
                    if !self.store.queue_escalation(ln, &body, latest_run, &now, None)? {
                        return Ok(());
                    }
                }
                self.reach.hit(ReachPoint::IdleEscalated);
                actions.push(format!("escalate {} to {}", ln.label, ln.parent));
            }
            return Ok(());
        }
        ln.failed_runs = if bad_end && status == "failed" { ln.failed_runs.clamp(0, ln.nudges) + 1 } else { 0 };
        ln.nudges += 1;
        ln.last_nudge = Some(now.clone());
        if bad_end {
            self.reach.hit(ReachPoint::BadEndNudged);
            ln.bad_run = latest_run;
        }
        let why = if bad_end {
            format!("Your last run ended {status}.")
        } else {
            format!("This thread has been idle {idle:.0} min with its link to its parent open and no gate.")
        };
        let count = format!(" Nudge {} of {}.", ln.nudges, p.miss);
        let action = format!("nudge {} ({}/{})", ln.label, ln.nudges, p.miss);
        self.nudge(ln, &why, &count, action, actions).await
    }

    pub(crate) async fn nudge(
        &self,
        ln: &Link,
        why: &str,
        count: &str,
        action: String,
        actions: &mut Vec<String>,
    ) -> Result<()> {
        let now = self.now();
        let handle = self.store.msg_new(WATCHER, &ln.child, "nudge", why, &now)?;
        let text = format!(
            "{}\n{why} Run your role's resume step, then tell your parent what changed with wf.send \
             (kind \"note\" for routine progress). Waiting on a person: wf.gate({{open: \"<what>\"}}). \
             Done: wf.send({{kind: \"handoff\", body}}). Stopped for good: wf.send({{kind: \"closed\", body}}).{count}",
            header("nudge", "watcher", &handle, None),
        );
        actions.push(action);
        let send = Message {
            thread_id: ln.child.clone(),
            message: text.clone(),
            delivery: Delivery::Queue,
            client_request_id: None,
        };
        if self.harness().send(&send).await.is_err() {
            self.store.outbox_push_routed(&ln.child, Some(ln.stamp()), &text, &handle, &now, false)?;
        }
        Ok(())
    }

    pub async fn tick(&self) -> Result<Vec<String>> {
        let mut preflight = HashMap::new();
        for ln in self.store.children(BOARD, true)? {
            let read = self.read_thread(&ln.child).await;
            let closing = match &read {
                Ok(th) => th["archived"] == true,
                Err(e) => e.is_not_found(),
            };
            let resolved =
                if closing { Some(Box::pin(self.resolve_closing_board_issue(&ln, read.is_ok())).await?) } else { None };
            preflight.insert(ln.child, (ln.binding, read, resolved));
        }
        let _g = self.lock.lock().await;
        let mut actions = Vec::new();
        self.wake_due_cards(&mut actions)?;
        actions.extend(self.expire_exceptions()?);
        self.resend_jira_requests(&mut actions)?;
        let links = self.store.links_open()?;
        let pending = self.store.pending_all()?;
        self.apply_self_settles(&mut actions).await?;
        if links.is_empty() && pending.is_empty() && self.store.outbox_all()?.is_empty() {
            self.mark_pass()?;
            self.changed();
            return Ok(actions);
        }
        let snoozed = self.links_awaiting_input()?;
        for ln in links {
            let Some(mut ln) = self.store.link_get(&ln.child)?.filter(|l| !l.closed) else { continue };
            let (read, resolved) = if ln.parent == BOARD {
                let Some((binding, read, resolved)) = preflight.remove(&ln.child) else { continue };
                if binding != ln.binding {
                    continue;
                }
                if resolved.is_some() {
                    let still_closed = match self.read_thread(&ln.child).await {
                        Ok(th) => read.is_ok() && th["archived"] == true,
                        Err(e) => read.is_err() && e.is_not_found(),
                    };
                    if !still_closed {
                        continue;
                    }
                }
                (read, resolved)
            } else {
                (self.read_thread(&ln.child).await, None)
            };
            self.tick_link(&mut ln, &snoozed, &mut actions, read).await?;
            if let Some(resolved) = resolved {
                self.save_board_close(&mut ln, resolved)?;
                self.flow_soon();
                let why =
                    if ln.closed_how.as_deref() == Some("archived") { "ticket archived" } else { "ticket thread gone" };
                self.resolve_ticket_cards(&ln.child, why)?;
            } else {
                self.store.link_save(&ln)?;
            }
        }
        self.retire_stale_escalations()?;
        self.reconcile_pending(&mut actions).await?;
        let f = self.flush_outbox(None, false, None).await?;
        actions.extend(f.sent.iter().map(|(to, h)| format!("delivered {} to {to}", h.join("+"))));
        actions.extend(f.errors.iter().map(|e| format!("delivery failed: {e}")));
        self.mark_pass()?;
        self.changed();
        Ok(actions)
    }
}

fn pr_list_key(th: &Value) -> Option<(u64, Option<u64>)> {
    let all = th["pullRequestCount"].as_u64().filter(|&n| n > 0)?;
    let open = th["openPullRequestCount"].as_u64();
    let listed = th["pullRequests"].as_array().map(|a| a.len() as u64);
    (open != Some(all) || listed != Some(all)).then_some((all, open))
}

pub(crate) struct TicketClose {
    pub child: String,
    pub binding: i64,
    pub issue: String,
}

impl TicketClose {
    fn new(ln: &Link, worker_issue: Option<String>) -> Option<Self> {
        if ln.role != "ticket" {
            return None;
        }
        let issue = ln.identity.issue.clone().or(worker_issue)?;
        Some(Self { child: ln.child.clone(), binding: ln.binding, issue })
    }
}

#[derive(PartialEq)]
enum WorkerIssue {
    None,
    Match(String, u64),
    Conflict,
}

#[derive(PartialEq)]
struct CloseEvidence {
    label: String,
    project: Option<String>,
    live_project: Option<String>,
    pr_repos: Vec<String>,
    worker_issue: WorkerIssue,
}

impl CloseEvidence {
    fn new(ln: &Link, live: &Value, children: &[Link]) -> Self {
        let short = crate::flow::short_label_issue(&ln.label);
        let workers = children.iter().filter(|w| w.role == "worker" && w.parent_binding == Some(ln.binding));
        let mut pr_repos = Vec::new();
        if let Some((name, _)) = short {
            pr_repos = live_github_pr_repos(live, name);
            for pr in ln.pr.iter().chain(workers.clone().filter_map(|w| w.pr.as_ref())) {
                pr_repos.extend(
                    std::iter::once(pr.repo.as_str())
                        .chain(pr.followups.iter().map(|(r, _)| r.as_str()))
                        .filter_map(|r| crate::flow::matching_github_repo(r, name)),
                );
            }
        }
        let mut worker_issue = WorkerIssue::None;
        for w in workers {
            let Some(raw) = w.identity.parent_issue.as_deref().or(w.identity.issue.as_deref()) else { continue };
            let Some(parsed) = crate::board::parse_github_issue_only(raw) else { continue };
            let Some((owner, repo, number)) = parsed.github_parts() else { continue };
            let repo = format!("{owner}/{repo}");
            match &worker_issue {
                WorkerIssue::None => worker_issue = WorkerIssue::Match(repo, number),
                WorkerIssue::Match(r, n) if r.eq_ignore_ascii_case(&repo) && *n == number => {}
                _ => {
                    worker_issue = WorkerIssue::Conflict;
                    break;
                }
            }
        }
        if let (WorkerIssue::Match(repo, number), Some((name, n))) = (&worker_issue, short)
            && (*number != n || crate::flow::matching_github_repo(repo, name).is_none())
        {
            worker_issue = WorkerIssue::Conflict;
        }
        let live_project = live["project"].as_str().map(String::from);
        Self {
            label: ln.label.clone(),
            project: ln.project.clone().or_else(|| live_project.clone()),
            live_project,
            pr_repos,
            worker_issue,
        }
    }
}

#[derive(Default)]
pub(crate) struct ClosedIdentity {
    binding: i64,
    original_issue: Option<String>,
    evidence: Option<CloseEvidence>,
    issue: Option<String>,
    node: Option<String>,
    closed_repo: Option<String>,
    issue_missing: bool,
    worker_issue: Option<String>,
}

const ISSUE_VERIFY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const PERSIST_RESERVE: std::time::Duration = std::time::Duration::from_millis(250);

pub(crate) fn issue_verify_budget() -> std::time::Duration {
    match crate::sandbox::call_deadline() {
        Some(deadline) => {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            remaining.saturating_sub(PERSIST_RESERVE).min(ISSUE_VERIFY_TIMEOUT)
        }
        None => ISSUE_VERIFY_TIMEOUT,
    }
}

fn github_pr_repo(pr: &Value, short: &str) -> Option<String> {
    let url = pr["url"].as_str()?;
    let host = url.split_once("://")?.1.split('/').next()?;
    if !host.eq_ignore_ascii_case("github.com") {
        return None;
    }
    pr["repository"].as_str().and_then(|r| crate::flow::matching_github_repo(r, short))
}

fn live_github_pr_repos(live: &Value, short: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(r) = github_pr_repo(&live["pr"], short) {
        out.push(r);
    }
    if let Some(list) = live["prList"].as_array() {
        for pr in list {
            if let Some(r) = github_pr_repo(pr, short) {
                out.push(r);
            }
        }
    }
    out
}
