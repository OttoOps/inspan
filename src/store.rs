use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::codehost::RequestedChanges;
use crate::config::LinkParams;
use crate::merge_answer::Answered;
use crate::report_state::{ReportGithub, ReportRead, ReportState};
use crate::tokens::RunTokens;
use crate::usage::ApiCall;

mod exceptions;

const KEEP_SPLIT_PLANS: i64 = 2000;
const MAX_PLAN_MESSAGES: usize = 32;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS kv (
  ns TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, updated_at TEXT NOT NULL,
  PRIMARY KEY (ns, key));
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS token (
  id INTEGER PRIMARY KEY CHECK (id = 1), access_token TEXT NOT NULL, client_id TEXT NOT NULL,
  expires_at TEXT NOT NULL, obtained_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS voice_token (
  id INTEGER PRIMARY KEY CHECK (id = 1), access_token TEXT NOT NULL, session_id TEXT NOT NULL,
  expires_at TEXT NOT NULL, obtained_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS nodes (thread TEXT PRIMARY KEY, role TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS links (
  child TEXT PRIMARY KEY, parent TEXT NOT NULL, closed INTEGER NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS links_parent ON links (parent);
CREATE TRIGGER IF NOT EXISTS preserve_ticket_models AFTER UPDATE OF data ON links
WHEN OLD.parent = 'board' AND NEW.parent = OLD.parent AND OLD.closed = 0
 AND json_type(OLD.data, '$.modelOverrides') = 'object' AND json_type(NEW.data, '$.modelOverrides') IS NULL
 AND json_extract(OLD.data, '$.launchId') = json_extract(NEW.data, '$.launchId')
 AND json_extract(OLD.data, '$.role') = json_extract(NEW.data, '$.role')
 AND json_extract(OLD.data, '$.part') IS json_extract(NEW.data, '$.part')
 AND json_extract(OLD.data, '$.parentIssue') IS json_extract(NEW.data, '$.parentIssue') COLLATE NOCASE
 AND CASE WHEN json_extract(OLD.data, '$.issueNode') IS NOT NULL AND json_extract(NEW.data, '$.issueNode') IS NOT NULL
          THEN json_extract(OLD.data, '$.issueNode') = json_extract(NEW.data, '$.issueNode')
          ELSE json_extract(OLD.data, '$.issue') IS json_extract(NEW.data, '$.issue') COLLATE NOCASE END
BEGIN
  UPDATE links SET data = json_set(NEW.data, '$.modelOverrides', json_extract(OLD.data, '$.modelOverrides'))
   WHERE child = NEW.child;
END;
CREATE TABLE IF NOT EXISTS pending (
  parent TEXT NOT NULL, label TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY (parent, label));
CREATE TABLE IF NOT EXISTS messages (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, from_id TEXT NOT NULL, to_id TEXT NOT NULL,
  kind TEXT NOT NULL, body TEXT NOT NULL, at TEXT NOT NULL, project_id TEXT, repo TEXT);
CREATE INDEX IF NOT EXISTS messages_from ON messages (from_id, seq);
CREATE TABLE IF NOT EXISTS outbox (
  id INTEGER PRIMARY KEY AUTOINCREMENT, to_id TEXT NOT NULL, text TEXT NOT NULL,
  handle TEXT NOT NULL, queued TEXT NOT NULL, allow_closed INTEGER NOT NULL DEFAULT 0, adopted_from TEXT,
  target_binding INTEGER, target_map TEXT, client_request_id TEXT, map_terminal_seq INTEGER,
  map_decision_meta TEXT, to_binding INTEGER, to_epoch INTEGER, pinned INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS outbox_dropped (handle TEXT PRIMARY KEY, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS waiting (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, owner TEXT NOT NULL, id TEXT NOT NULL, text TEXT NOT NULL,
  from_label TEXT, link TEXT, opened_at TEXT NOT NULL, resolved_at TEXT, note TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS waiting_open ON waiting (owner, id) WHERE resolved_at IS NULL;
CREATE TABLE IF NOT EXISTS asks (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, thread TEXT NOT NULL, open INTEGER NOT NULL, data TEXT NOT NULL,
  brief TEXT, brief_request TEXT);
CREATE TABLE IF NOT EXISTS merge_waits (
  repo TEXT NOT NULL, pr INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (repo, pr));
CREATE TABLE IF NOT EXISTS contexts (id TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pool_members (
  pool TEXT NOT NULL, instance TEXT NOT NULL, credit INTEGER NOT NULL, PRIMARY KEY (pool, instance));
CREATE TABLE IF NOT EXISTS instance_limits (instance TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pool_picks (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, pool TEXT NOT NULL, instance TEXT NOT NULL, at TEXT NOT NULL,
  handle TEXT, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS pool_picks_pool ON pool_picks (pool, seq);
CREATE INDEX IF NOT EXISTS pool_picks_handle ON pool_picks (handle) WHERE handle IS NOT NULL;
CREATE TABLE IF NOT EXISTS limit_stops (
  thread TEXT NOT NULL, run TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY (thread, run));
CREATE TABLE IF NOT EXISTS run_tokens (
  thread TEXT NOT NULL, run TEXT NOT NULL, instance TEXT NOT NULL, driver TEXT, at TEXT NOT NULL,
  input INTEGER, output INTEGER, PRIMARY KEY (thread, run));
CREATE INDEX IF NOT EXISTS run_tokens_at ON run_tokens (at);
CREATE TABLE IF NOT EXISTS api_calls (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, service TEXT NOT NULL, at TEXT NOT NULL, model TEXT NOT NULL,
  input INTEGER NOT NULL, output INTEGER NOT NULL, latency_ms INTEGER NOT NULL, outcome TEXT NOT NULL,
  weights TEXT, rubric TEXT);
CREATE INDEX IF NOT EXISTS api_calls_at ON api_calls (at);
CREATE TABLE IF NOT EXISTS activity_labels (
  handle TEXT NOT NULL, cache_key TEXT NOT NULL, label TEXT, outcome TEXT NOT NULL,
  resolved_model TEXT, at TEXT NOT NULL,
  PRIMARY KEY (handle, cache_key));
CREATE INDEX IF NOT EXISTS activity_labels_at ON activity_labels (at);
CREATE TABLE IF NOT EXISTS new_issues (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT NOT NULL UNIQUE, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pr_seen (
  repo TEXT NOT NULL, pr INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (repo, pr));
CREATE TABLE IF NOT EXISTS loose_prs (
  repo TEXT NOT NULL, pr INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (repo, pr));
CREATE TABLE IF NOT EXISTS closing_claims (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, repo_id TEXT NOT NULL, pr INTEGER NOT NULL,
  data TEXT NOT NULL, aliases TEXT NOT NULL, UNIQUE(repo_id, pr));
CREATE TABLE IF NOT EXISTS launched_reports (key TEXT PRIMARY KEY, data TEXT NOT NULL, seq INTEGER);
CREATE TABLE IF NOT EXISTS instance_folders (
  instance TEXT PRIMARY KEY, driver TEXT NOT NULL, folder TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS slot_resolutions (
  key TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, data TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pr_events (
  repo TEXT NOT NULL, pr INTEGER NOT NULL, event TEXT NOT NULL, ticket TEXT NOT NULL, at TEXT NOT NULL,
  PRIMARY KEY (repo, pr, event, ticket));
CREATE TABLE IF NOT EXISTS merges_seen (
  repo TEXT NOT NULL, pr INTEGER NOT NULL, observed_at TEXT NOT NULL, merged_at TEXT,
  tickets TEXT NOT NULL DEFAULT '[]', legacy INTEGER NOT NULL DEFAULT 0, title TEXT, PRIMARY KEY (repo, pr));
CREATE INDEX IF NOT EXISTS merges_seen_at ON merges_seen (observed_at);
CREATE INDEX IF NOT EXISTS links_opened ON links (parent, json_extract(data, '$.opened'));
CREATE TABLE IF NOT EXISTS pairing_tokens (
  token_hash TEXT PRIMARY KEY, label TEXT, created_at TEXT NOT NULL, expires_at TEXT NOT NULL, used_at TEXT);
CREATE INDEX IF NOT EXISTS pairing_tokens_expires ON pairing_tokens (expires_at);
CREATE TABLE IF NOT EXISTS board_sessions (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, token_hash TEXT NOT NULL UNIQUE, label TEXT,
  created_at TEXT NOT NULL, last_seen_at TEXT NOT NULL, expires_at TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS board_sessions_expires ON board_sessions (expires_at);
CREATE TABLE IF NOT EXISTS flow_dismissed_edges (
  from_key TEXT NOT NULL, kind TEXT NOT NULL, to_key TEXT NOT NULL, at TEXT NOT NULL,
  PRIMARY KEY (from_key, kind, to_key));
CREATE TABLE IF NOT EXISTS flow_runs (seq INTEGER PRIMARY KEY AUTOINCREMENT, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS ask_launches (request TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS theme_launches (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, request TEXT NOT NULL UNIQUE, namespace TEXT,
  sends INTEGER NOT NULL DEFAULT 0, cancelled INTEGER NOT NULL DEFAULT 0, legacy_digest BLOB,
  expected_thread TEXT, retry_at TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS launch_after (thread TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS self_settles (thread TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS board_layouts (
  kind TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (kind, id));
CREATE TABLE IF NOT EXISTS board_themes (
  kind TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (kind, id));
CREATE TABLE IF NOT EXISTS jira_requests (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, site TEXT NOT NULL, key TEXT NOT NULL, data TEXT NOT NULL,
  UNIQUE (site, key));
CREATE TABLE IF NOT EXISTS jira_answers (
  site TEXT NOT NULL, key TEXT NOT NULL, at INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (site, key));
CREATE TABLE IF NOT EXISTS jira_searches (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, site TEXT NOT NULL, key TEXT NOT NULL, data TEXT NOT NULL,
  UNIQUE (site, key));
CREATE TABLE IF NOT EXISTS jira_search_answers (
  site TEXT NOT NULL, key TEXT NOT NULL, at INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY (site, key));
CREATE TABLE IF NOT EXISTS jira_cloud_ids (site TEXT PRIMARY KEY, cloud_id TEXT NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS map_refresh (run_seq INTEGER PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS split_plans (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, ticket TEXT NOT NULL, at TEXT NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS split_plans_ticket ON split_plans (ticket, seq);
CREATE TABLE IF NOT EXISTS ticket_launches (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, launch TEXT NOT NULL UNIQUE, data TEXT NOT NULL);
"#;

fn ensure_not_joined(c: &Connection, parent: &str, label: &str) -> Result<()> {
    let joined: Option<String> = c
        .query_row(
            "SELECT child FROM links WHERE parent = ?1 AND closed = 0 AND json_extract(data, '$.label') = ?2 LIMIT 1",
            params![parent, label],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(child) = joined {
        bail!(
            "{label} already joined {parent} as {child}, so it is not stuck; inspan keeps resending its launch \
             until T3 confirms it"
        );
    }
    Ok(())
}

fn retire_report_archive(tx: &Connection, p: &Pending) -> Result<()> {
    if p.parent == crate::board::BOARD
        && let Some(thread) = &p.thread
    {
        tx.execute(
            "UPDATE launch_after SET data = json_remove(data, '$.after.newIssueSeq', '$.after.newIssue', '$.after.reportLaunchId')
             WHERE thread = ?1 AND (json_extract(data, '$.after.reportLaunchId') IS NULL
                 OR json_extract(data, '$.after.reportLaunchId') = ?2)",
            params![thread, p.launch_id],
        )?;
    }
    Ok(())
}

fn drop_pending_in(
    tx: &rusqlite::Transaction,
    board: &str,
    seen: &Pending,
    note: &str,
    at: &str,
) -> Result<Option<DroppedLaunch>> {
    let (parent, label) = (seen.parent.as_str(), seen.label.as_str());
    let raw: Option<String> = tx
        .query_row("SELECT data FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label], |r| r.get(0))
        .optional()?;
    let Some(raw) = raw else { return Ok(None) };
    let pending: Pending = serde_json::from_str(&raw)?;
    if pending.at != seen.at
        || pending.launch_id != seen.launch_id
        || pending.thread != seen.thread
        || pending.launch.stage != seen.launch.stage
        || pending.launch.awaiting_post != seen.launch.awaiting_post
        || pending.launch.launch_namespace != seen.launch.launch_namespace
        || pending.launch.expected_thread != seen.launch.expected_thread
    {
        return Ok(None);
    }
    ensure_not_joined(tx, parent, label)?;
    tx.execute("DELETE FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label])?;
    retire_report_archive(tx, &pending)?;
    let mut picks = Vec::new();
    if let Some(h) = &pending.launch.pick
        && rollback_pick(tx, h.seq, &h.pool, &h.debit)?
    {
        picks.push(h.seq);
    }
    let mut cards = Vec::new();
    if parent == board {
        let ids: Vec<String> = {
            let mut st = tx.prepare(
                "SELECT id FROM waiting
                 WHERE owner = ?1 AND resolved_at IS NULL AND from_label = ?2
                   AND json_extract(data, '$.kind') = 'report'
                   AND (json_extract(data, '$.ticket') IS NULL OR json_extract(data, '$.ticket') = ?3)",
            )?;
            st.query_map(params![board, label, pending.thread], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for id in ids {
            tx.execute(
                "UPDATE waiting SET resolved_at = ?3, note = ?4 WHERE owner = ?1 AND id = ?2 AND resolved_at IS NULL",
                params![board, id, at, note],
            )?;
            cards.push(id);
        }
    }
    Ok(Some(DroppedLaunch { pending, picks, cards }))
}

fn task_binding_key(thread: &str) -> String {
    format!("task_binding:{thread}")
}

const STAMP_OUTBOX_BINDING: &str = "CREATE TRIGGER IF NOT EXISTS stamp_outbox_binding AFTER INSERT ON outbox
WHEN NEW.to_binding IS NULL
BEGIN
  UPDATE outbox SET
    to_binding = (SELECT coalesce(json_extract(data, '$.binding'), 0) FROM links WHERE child = NEW.to_id),
    to_epoch = (SELECT coalesce(json_extract(data, '$.epoch'), 0) FROM links WHERE child = NEW.to_id)
   WHERE id = NEW.id;
END;";

const STALE_FOR: &str = "to_id = ?1 AND (to_binding < (SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?2)
    OR (to_epoch <> 0 AND (SELECT coalesce(json_extract(data, '$.epoch'), 0) FROM links WHERE child = ?1) NOT IN (0, to_epoch))
    OR (pinned AND (
        to_binding IS NOT (SELECT coalesce(json_extract(data, '$.binding'), 0) FROM links WHERE child = ?1)
        OR to_epoch IS NOT (SELECT coalesce(json_extract(data, '$.epoch'), 0) FROM links WHERE child = ?1))))";

fn next_epoch(tx: &rusqlite::Transaction) -> Result<i64> {
    Ok(tx.query_row(
        "INSERT INTO meta (key, value) VALUES ('link_epoch', '1')
         ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1 RETURNING CAST(value AS INTEGER)",
        [],
        |r| r.get(0),
    )?)
}

fn retarget_jira_requests(tx: &rusqlite::Transaction, from: &str, to: Option<&str>) -> Result<()> {
    for kind in [JiraKind::Read, JiraKind::Search] {
        let requests = kind.requests();
        match to {
            Some(to) => {
                tx.execute(
                    &format!(
                        "UPDATE {requests} SET data = json_set(data, '$.thread', ?2) WHERE json_extract(data, '$.thread') = ?1"
                    ),
                    params![from, to],
                )?;
            }
            None => {
                tx.execute(
                    &format!(
                        "DELETE FROM outbox WHERE handle IN
                         (SELECT json_extract(data, '$.handle') FROM {requests} WHERE json_extract(data, '$.thread') = ?1)"
                    ),
                    [from],
                )?;
                tx.execute(&format!("DELETE FROM {requests} WHERE json_extract(data, '$.thread') = ?1"), [from])?;
            }
        }
    }
    Ok(())
}

fn drop_before_move(tx: &rusqlite::Transaction, thread: &str, at: &str) -> Result<()> {
    let handles: Vec<String> = {
        let mut st =
            tx.prepare(&format!("DELETE FROM outbox WHERE {STALE_FOR} OR (to_id = ?1 AND pinned) RETURNING handle"))?;
        st.query_map(params![thread, task_binding_key(thread)], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    Store::note_dropped_in(tx, &handles, millis(at))?;
    Ok(())
}

fn millis(at: &str) -> i64 {
    at.parse::<jiff::Timestamp>().unwrap_or_else(|_| jiff::Timestamp::now()).as_millisecond()
}

fn retire_pending(
    tx: &rusqlite::Transaction,
    parent: &str,
    label: &str,
    link: &Link,
    launch_id: Option<&str>,
) -> Result<()> {
    let child = link.child.as_str();
    let raw: Option<String> = tx
        .query_row("SELECT data FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label], |r| r.get(0))
        .optional()?;
    let row = raw.map(|s| serde_json::from_str::<Pending>(&s)).transpose()?;
    if launch_id.is_some() && row.as_ref().and_then(|p| p.launch_id.as_deref()) != launch_id {
        bail!(
            "wf.join: this thread's launch of {label} was dropped from {parent}, so this thread has no inspan link; \
             tell the user and stop"
        );
    }
    if let Some(p) = row.as_ref().filter(|p| !p.launch.model_overrides.is_empty())
        && (p.parent != link.parent
            || p.label != link.label
            || p.role != link.role
            || p.thread.as_deref().is_some_and(|t| t != child)
            || !crate::board::identities_compatible(&p.identity, &link.identity))
    {
        bail!("wf.join: the label, role, thread or issue does not match the pending launch of {label}");
    }
    if let Some(p) = row.as_ref().filter(|p| p.launch.worker_parent_binding.is_some())
        && (link.parent_binding != p.launch.worker_parent_binding || p.thread.as_deref().is_some_and(|id| id != child))
    {
        bail!("wf.join: the ticket changed after reserving worker {label}; request a fresh brief");
    }
    let unconfirmed =
        row.as_ref().is_some_and(|p| p.thread.is_none() && p.launch.stage == Some(LaunchStage::Dispatching));
    let elsewhere = row.as_ref().and_then(|p| p.thread.as_deref()).is_some_and(|t| t != child);
    if elsewhere || unconfirmed {
        return Ok(());
    }
    if let Some(h) = row.and_then(|p| p.launch.pick) {
        tx.execute(
            "UPDATE pool_picks SET data = json_set(data, '$.thread', ?2)
             WHERE seq = ?1 AND json_extract(data, '$.thread') IS NULL",
            params![h.seq, child],
        )?;
    }
    tx.execute("DELETE FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label])?;
    Ok(())
}

fn rollback_pick(tx: &rusqlite::Transaction, seq: i64, pool: &str, debit: &BTreeMap<String, i64>) -> Result<bool> {
    let removed = tx.execute(
        "DELETE FROM pool_picks WHERE seq = ?1 AND pool = ?2 AND json_extract(data, '$.thread') IS NULL",
        params![seq, pool],
    )?;
    if removed == 1 {
        add_credits(tx, pool, debit, -1)?;
    }
    Ok(removed == 1)
}

const KEEP_MESSAGES: i64 = 5000;
const PRUNE_INTERVAL: i64 = 100;
pub(crate) const MAX_RETAINED_MESSAGES: usize = (KEEP_MESSAGES + PRUNE_INTERVAL - 1) as usize;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ActivityWrite {
    Stale,
    Saved,
    AliasChanged,
}

pub const KEEP_PICKS: i64 = 2000;
const UNSETTLED: &str = "json_extract(data, '$.settledAt') IS NULL";
const REGULAR_ASK: &str = "COALESCE(json_extract(data, '$.kind'), '') NOT IN ('triageDag', 'launchResolve')";
const READ_ONLY_ASK: &str = "json_extract(data, '$.kind') IN ('triageDag', 'launchResolve')";
const LAUNCH_ASK: &str = "json_extract(data, '$.kind') = 'launchResolve'";
const LAUNCH_UNSTOPPED: &str = "json_extract(data, '$.kind') = 'launchResolve' AND \
                                (open = 1 OR json_extract(data, '$.threadStopped') = 0)";
const TRIAGE_ASK: &str = "json_extract(data, '$.kind') = 'triageDag'";

pub type WaitingRow = (WaitingItem, Option<Value>, Option<(String, Option<String>)>, i64);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    #[serde(default, skip_serializing_if = "ModelOverrides::is_empty")]
    pub model_overrides: ModelOverrides,
    pub child: String,
    pub parent: String,
    pub label: String,
    pub role: String,
    pub parent_role: Option<String>,
    pub params: LinkParams,
    pub link: Option<String>,
    pub opened: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_seq: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_checked: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adopted_from: Vec<String>,
    pub last_up: String,
    pub last_seen: Option<String>,
    pub last_nudge: Option<String>,
    pub nudges: i64,
    pub escalated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation: Option<Escalation>,
    pub reported: Vec<String>,
    pub gate: Option<String>,
    pub gate_since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_pr: Option<(String, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_gate_pr: Option<(String, u64)>,
    pub closed: bool,
    pub closed_at: Option<String>,
    pub closed_how: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_repo: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub issue_missing: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub close_order: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub binding: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub epoch: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_binding: Option<i64>,
    pub unread: Vec<String>,
    pub bad_run: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed_runs: i64,
    #[serde(default)]
    pub settled_at: Option<String>,
    #[serde(default)]
    pub restored_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy_since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy_run: Option<String>,
    #[serde(flatten)]
    pub identity: Identity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<PrBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<LinkPr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_init: Option<bool>,
    #[serde(skip)]
    pub base: LinkBase,
}

struct SavedLink {
    ours: String,
    merged: bool,
    parent: String,
    binding: i64,
}

#[derive(Default)]
pub(crate) struct AdoptionState<'a> {
    pub cards: &'a [crate::board::Card],
    pub answers: &'a [Answered],
    pub seen_prs: &'a [(String, u64)],
    pub heir: Option<&'a Link>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum LinkClose {
    Moved,
    Queued { parent: String, handle: String, dropped: usize },
}

pub fn close_call(child: &str) -> String {
    format!("wf.close({{child: {}}})", Value::from(child))
}

const CLOSE_TAIL: &str = " or wf.close({child: ";

pub(crate) fn escalation_about(text: &str, child: &str) -> bool {
    text.rfind(CLOSE_TAIL).is_some_and(|at| text[at + 4..].starts_with(&format!("{}. Its thread: ", close_call(child))))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Escalation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

/// The stored row a [`Link`] was read from or last saved as.
///
/// [`Store::link_save`] compares it with the row it finds, so a save keeps the fields another
/// process (`inspan stdio` beside `inspan serve`) changed since, and writes only the fields this copy
/// changed. It never takes part in equality.
#[derive(Default)]
pub struct LinkBase(Mutex<Option<String>>);

impl LinkBase {
    fn of(raw: &str) -> LinkBase {
        LinkBase(Mutex::new(Some(raw.to_string())))
    }

    fn get(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, raw: String) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(raw);
    }
}

impl Clone for LinkBase {
    fn clone(&self) -> LinkBase {
        LinkBase(Mutex::new(self.get()))
    }
}

impl std::fmt::Debug for LinkBase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LinkBase")
    }
}

impl PartialEq for LinkBase {
    fn eq(&self, _: &LinkBase) -> bool {
        true
    }
}

fn merge_fields(base: &str, ours: &str, theirs: &str) -> Result<String> {
    let (Value::Object(base), Value::Object(ours), Value::Object(theirs)) =
        (serde_json::from_str(base)?, serde_json::from_str(ours)?, serde_json::from_str(theirs)?)
    else {
        return Ok(ours.to_string());
    };
    let mut out = theirs.clone();
    let keys: std::collections::BTreeSet<&String> = base.keys().chain(ours.keys()).collect();
    let set = |row: &serde_json::Map<String, Value>, key: &str| row.get(key).filter(|v| !v.is_null()).cloned();
    for key in keys {
        if set(&base, key) == set(&ours, key) {
            continue;
        }
        let merged = match (base.get(key), ours.get(key), out.get(key)) {
            (Some(Value::Array(b)), Some(Value::Array(o)), Some(Value::Array(t)))
                if SET_FIELDS.contains(&key.as_str()) =>
            {
                let mut items: Vec<Value> = t.iter().filter(|v| o.contains(v) || !b.contains(v)).cloned().collect();
                items.extend(o.iter().filter(|v| !b.contains(v) && !t.contains(v)).cloned());
                Some(Value::Array(items))
            }
            (_, ours, _) => ours.cloned(),
        };
        match merged {
            Some(v) => out.insert(key.clone(), v),
            None => out.remove(key),
        };
    }
    let closes = |row: &serde_json::Map<String, Value>| row.get("closed") == Some(&Value::Bool(true));
    let closer = match (closes(&base), closes(&ours), closes(&theirs)) {
        (false, true, _) => Some(&ours),
        (false, false, true) => Some(&theirs),
        _ => None,
    };
    if let Some(closer) = closer {
        for key in CLOSE_FIELDS {
            match closer.get(*key) {
                Some(v) => out.insert(key.to_string(), v.clone()),
                None => out.remove(*key),
            };
        }
    }
    Ok(Value::Object(out).to_string())
}

const SET_FIELDS: &[&str] = &["unread", "reported"];
const CLOSE_FIELDS: &[&str] = &["gate", "gateSince", "gatePr"];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrBrief {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub format: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sections: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub merge_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkPr {
    pub repo: String,
    pub number: u64,
    pub head: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_since: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_ci: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub followups: Vec<(String, u64)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub primary_refused: bool,
}

impl LinkPr {
    pub fn stop_waiting(&mut self) {
        self.waiting = false;
        self.waiting_since = None;
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_node: Option<String>,
}

impl Identity {
    pub fn or(self, other: Identity) -> Identity {
        let same = match (&self.issue, &other.issue) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => true,
        };
        Identity {
            issue_node: if same { self.issue_node.or(other.issue_node) } else { self.issue_node },
            issue: self.issue.or(other.issue),
            parent_issue: self.parent_issue.or(other.parent_issue),
            part: self.part.or(other.part),
        }
    }
}

impl Link {
    pub fn closed_since(&self) -> Option<&str> {
        match (self.closed_at.as_deref(), self.restored_at.as_deref()) {
            (Some(c), Some(r)) if r > c => Some(r),
            (c, _) => c,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunTokenRecord {
    pub thread: String,
    pub run: String,
    pub instance: String,
    pub driver: Option<String>,
    pub at: String,
    pub tokens: Option<RunTokens>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bind {
    Kept(Link),
    Saved(Link),
    NewTask(Link),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ModelOverrides {
    #[serde(skip_serializing_if = "LaunchModel::inherits")]
    pub ticket: LaunchModel,
    #[serde(skip_serializing_if = "LaunchModel::inherits")]
    pub worker: LaunchModel,
}

impl ModelOverrides {
    pub fn is_empty(&self) -> bool {
        self.ticket.inherits() && self.worker.inherits()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub enum LaunchModel {
    #[default]
    Inherit,
    Pool {
        pool: String,
    },
    Model {
        provider: String,
        model: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
}

impl LaunchModel {
    pub fn inherits(&self) -> bool {
        matches!(self, Self::Inherit)
    }
}

pub const LEGACY_LAUNCH_ID: &str = "legacy-";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub parent: String,
    pub label: String,
    pub role: String,
    pub params: LinkParams,
    pub at: String,
    pub reported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(flatten)]
    pub identity: Identity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<PrBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudged: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlinked: bool,
    #[serde(flatten)]
    pub launch: PendingLaunch,
    #[serde(default, rename = "launchId", skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MapLaunchGuard {
    pub run_seq: i64,
    pub control_epoch: u64,
    pub child_site: String,
    pub child_key: String,
    pub intent_launch_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_generation: Option<u64>,
    #[serde(default)]
    pub cloud_checked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MapReserve {
    Reserved,
    Stale(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LaunchTargetCommit {
    Ready,
    Gone,
    Refused(String),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PendingExpect<'a> {
    pub launch_id: Option<&'a str>,
    pub stage: Option<LaunchStage>,
    pub thread: Option<Option<&'a str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MapStartSave {
    Saved { seq: i64, queued: Vec<(String, String)>, cards_resolved: bool },
    Stale,
    CardAnswered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MapEditDecision {
    Reject,
    Keep,
    Update(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MapEditSave {
    Updated { queued: Vec<(String, String)>, cards_resolved: bool },
    Kept { queued: Vec<(String, String)>, cards_resolved: bool },
    Rejected,
    CardAnswered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MarkDispatching {
    Updated,
    Gone,
    MapMoved(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingLaunch {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub awaiting_post: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_parent_binding: Option<i64>,
    #[serde(default, skip_serializing_if = "ModelOverrides::is_empty")]
    pub model_overrides: ModelOverrides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<LaunchStage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<PickHold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<AfterLaunch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_issue_seq: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_open: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_closed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_run: Option<MapLaunchGuard>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AfterLaunch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epic_offer: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_issue_seq: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_launch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_node: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_open_prs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
}

impl AfterLaunch {
    pub fn is_empty(&self) -> bool {
        *self == AfterLaunch::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JiraKind {
    Read,
    Search,
}

impl JiraKind {
    pub fn prefix(self) -> &'static str {
        match self {
            JiraKind::Read => "jr-",
            JiraKind::Search => "js-",
        }
    }

    pub fn noun(self) -> &'static str {
        match self {
            JiraKind::Read => "read",
            JiraKind::Search => "search",
        }
    }

    fn requests(self) -> &'static str {
        match self {
            JiraKind::Read => "jira_requests",
            JiraKind::Search => "jira_searches",
        }
    }

    fn answers(self) -> &'static str {
        match self {
            JiraKind::Read => "jira_answers",
            JiraKind::Search => "jira_search_answers",
        }
    }

    pub fn of(id: &str) -> Option<JiraKind> {
        jira_request_seq(id).map(|(kind, _)| kind)
    }
}

fn jira_request_seq(id: &str) -> Option<(JiraKind, i64)> {
    [JiraKind::Read, JiraKind::Search].into_iter().find_map(|kind| {
        let seq: i64 = id.strip_prefix(kind.prefix())?.parse().ok()?;
        (seq > 0 && id == format!("{}{seq}", kind.prefix())).then_some((kind, seq))
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct JiraRequest {
    pub id: String,
    pub site: String,
    pub key: String,
    pub url: String,
    pub thread: String,
    pub binding: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub epoch: i64,
    pub asked_at: String,
    pub sent_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
}

impl JiraRequest {
    pub fn kind(&self) -> JiraKind {
        JiraKind::of(&self.id).unwrap_or(JiraKind::Read)
    }
}

pub struct JiraAsk<'a> {
    pub kind: JiraKind,
    pub site: &'a str,
    pub key: &'a str,
    pub url: &'a str,
    pub thread: &'a str,
    pub binding: i64,
    pub epoch: i64,
    pub at: &'a str,
    pub sent_at: i64,
    pub answered_after: i64,
    pub shape: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum JiraApplied {
    Taken,
    Gone,
    Unbound,
}

#[derive(Debug)]
pub enum JiraOpened {
    Answered(String),
    New(JiraRequest),
    Open(JiraRequest),
    Full,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAfter {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub after: AfterLaunch,
    #[serde(default)]
    pub attempts: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelfSettle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    pub at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UnfinishedMove {
    pub fork: String,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub resumed: bool,
    #[serde(default)]
    pub report: Option<String>,
}

const UNFINISHED_MOVE: &str = "move_unfinished:";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LaunchStage {
    Preparing,
    Dispatching,
    AwaitingJoin,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PickHold {
    pub seq: i64,
    pub pool: String,
    pub instance_id: String,
    pub debit: BTreeMap<String, i64>,
}

#[derive(Clone, Debug)]
pub enum AskLaunchState {
    Pending,
    AlreadyRecorded(i64, Value),
    Cancelled,
}

#[derive(Clone, Debug)]
pub enum AskLaunchFinish {
    Recorded(i64),
    AlreadyRecorded(i64, Value),
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AskLaunch {
    pub client_request_id: String,
    pub question: String,
    pub request: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<PickHold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scratch: Option<ScratchLaunch>,
}

pub(crate) struct CancelledThemeLaunch {
    pub seq: i64,
    pub request: String,
    pub namespace: Option<String>,
    pub legacy_digest: Option<Vec<u8>>,
    pub expected_thread: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnsentBrief {
    pub brief: String,
    pub send_request_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnbriefedAsk {
    pub seq: i64,
    pub thread: String,
    pub data: Value,
    pub brief: UnsentBrief,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScratchLaunch {
    pub kind: String,
    pub data: Value,
    pub brief: String,
    pub send_request_id: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Message {
    pub handle: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub at: String,
    pub body: String,
}

impl Message {
    pub fn head(&self, max: usize) -> String {
        let flat = self.body.split_whitespace().collect::<Vec<_>>().join(" ");
        crate::markdown::head(&flat, max)
    }
}

pub(crate) struct FeedRow {
    pub message: Message,
    pub project: Option<String>,
    pub repo: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MergeWait {
    pub repo: String,
    pub pr: u64,
    pub head: String,
    pub pull_request_id: String,
    pub method: Option<String>,
    pub thread: Option<String>,
    pub label: Option<String>,
    pub merge_state: String,
    pub at: String,
    #[serde(default)]
    pub status: WaitStatus,
    #[serde(default)]
    pub approval: String,
    #[serde(default)]
    pub failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advancing: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WaitStatus {
    #[default]
    Waiting,
    Sent,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrSeen {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    #[serde(default)]
    pub observed_rev: i64,
    pub repo: String,
    pub pr: u64,
    pub state: String,
    pub head: String,
    pub queued: bool,
    pub since: String,
    pub tickets: Vec<(String, String)>,
    pub at: String,
    #[serde(default)]
    pub left: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_at: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_decision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_changes: Option<RequestedChanges>,
    #[serde(default)]
    pub rev: u64,
}

const MERGES_BACKFILLED: &str = "merges_seen_backfilled";
const BUILTIN_PRESETS_SEEN: &str = "board_layouts_builtins";
const BUILTIN_PRESETS_BEFORE_GLANCE: &str = "stacked-dispatch,classic-3-column,split-triage";
pub const HISTORY_SINCE: &str = "history_since";
const HISTORY_CHECKED: &str = "history_checked";
const HISTORY_LOST: &str = "history_lost";
const MERGE_TICKETS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeSeen {
    pub repo: String,
    pub pr: u64,
    pub observed_at: String,
    pub merged_at: Option<String>,
    pub title: Option<String>,
    pub tickets: Vec<String>,
}

#[derive(Debug, Default)]
pub struct HistoryRead {
    pub merges: Vec<MergeSeen>,
    pub merge_total: usize,
    pub starts: Vec<Link>,
    pub start_total: usize,
    pub tickets: BTreeMap<String, Link>,
    pub recorded_since: Option<String>,
    pub checked: Option<String>,
    pub lost: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub binding: i64,
    pub epoch: i64,
}

impl Stamp {
    pub fn same_link(self, other: Stamp) -> bool {
        self.binding == other.binding && (self.epoch == 0 || other.epoch == 0 || self.epoch == other.epoch)
    }
}

impl Link {
    pub fn stamp(&self) -> Stamp {
        Stamp { binding: self.binding, epoch: self.epoch }
    }
}

pub struct Tell<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub stamp: Option<Stamp>,
    pub kind: &'a str,
    pub body: &'a str,
}

pub struct Wake<'a> {
    pub repo: &'a str,
    pub pr: u64,
    pub event: Option<&'a str>,
    pub ticket: &'a str,
    pub from: &'a str,
    pub kind: &'a str,
    pub body: &'a str,
    pub at: &'a str,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub until: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LimitStop {
    pub limit: bool,
    pub seen_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnboundPick {
    pub seq: i64,
    pub pool: String,
    pub instance_id: String,
    pub at: String,
    pub credited: bool,
}

fn node_key(node: &str) -> String {
    format!("node:{node}")
}

fn base_key(key: &str) -> &str {
    key.split_once(" n").map_or(key, |(base, _)| base)
}

fn key_verified_report(tx: &Connection, table: &str, row: i64, node: &str) -> Result<()> {
    let key = node_key(node);
    tx.execute(
        &format!(
            "UPDATE {table} SET key = CASE WHEN EXISTS (SELECT 1 FROM {table} WHERE key = ?1)
                THEN ?1 || ' n' || coalesce(seq, '@' || rowid) ELSE ?1 END
             WHERE rowid = ?2 AND key != ?1 AND substr(key, 1, length(?1) + 2) != ?1 || ' n'"
        ),
        params![key, row],
    )?;
    Ok(())
}

fn migrate_report_keys(conn: &Connection) -> Result<()> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    for table in ["new_issues", "launched_reports"] {
        let mut st = tx.prepare(&format!(
            "SELECT rowid, json_extract(data, '$.github.nodeId') FROM {table}
             WHERE key NOT GLOB 'node:*' AND json_extract(data, '$.github.nodeId') IS NOT NULL ORDER BY rowid"
        ))?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (row, node) in rows {
            key_verified_report(&tx, table, row, &node)?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[derive(Clone, Copy)]
enum ReportMatch {
    Rereport,
    Launch,
}

fn report_nodes_at(tx: &Connection, slug: &str, include_filing: bool) -> Result<Vec<Option<String>>> {
    let mut st = tx.prepare(
        "SELECT DISTINCT json_extract(data, '$.github.nodeId')
         FROM (SELECT data FROM new_issues UNION ALL SELECT data FROM launched_reports)
         WHERE lower(coalesce(json_extract(data, '$.github.repo'), json_extract(data, '$.repo')))
            || '#' || coalesce(json_extract(data, '$.github.number'), json_extract(data, '$.number')) = ?1
            OR (?2 AND lower(json_extract(data, '$.repo')) || '#' || json_extract(data, '$.number') = ?1)
         LIMIT 2",
    )?;
    Ok(st.query_map(params![slug, include_filing], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

fn matching_report(
    tx: &Connection,
    table: &str,
    slug: &str,
    node: Option<&str>,
    which: ReportMatch,
) -> Result<Option<(i64, String)>> {
    let order = match which {
        ReportMatch::Rereport => "ASC",
        ReportMatch::Launch => "DESC",
    };
    let by_key = |key: &str| {
        tx.query_row(
            &format!(
                "SELECT rowid, data FROM {table}
                 WHERE key = ?1 OR substr(key, 1, length(?1) + 2) = ?1 || ' n'
                 ORDER BY rowid {order} LIMIT 1"
            ),
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    };
    if let Some(node) = node {
        let verified = by_key(&node_key(node))?;
        if verified.is_some() || matches!(which, ReportMatch::Rereport) {
            return Ok(verified);
        }
    }
    match report_nodes_at(tx, slug, false)?.as_slice() {
        [Some(id)] if matches!(which, ReportMatch::Rereport) => Ok(by_key(&node_key(id))?),
        [None] => Ok(by_key(slug)?),
        _ if matches!(which, ReportMatch::Rereport) => Ok(by_key(slug)?),
        _ => Ok(None),
    }
}

fn restore_launched_in(tx: &Connection, key: &str, node: Option<&str>, which: ReportMatch) -> Result<Option<i64>> {
    let row = matching_report(tx, "launched_reports", key, node, which)?;
    row.map_or(Ok(None), |(row, _)| restore_launched_row(tx, row, RestoreReport::Rereport))
}

fn return_launched_seq_in(tx: &Connection, seq: i64) -> Result<Option<(i64, NewIssue)>> {
    let row: Option<i64> = tx
        .query_row("SELECT rowid FROM launched_reports WHERE seq = ?1 ORDER BY rowid DESC LIMIT 1", [seq], |r| r.get(0))
        .optional()?;
    let Some(rowid) = row else { return Ok(None) };
    let Some(restored_seq) = restore_launched_row(tx, rowid, RestoreReport::Drop)? else { return Ok(None) };
    let data: String = tx.query_row("SELECT data FROM new_issues WHERE seq = ?1", [restored_seq], |r| r.get(0))?;
    Ok(Some((restored_seq, serde_json::from_str(&data)?)))
}

enum RestoreReport {
    Rereport,
    Drop,
    Reopen,
}

fn restore_launched_row(tx: &Connection, row: i64, reason: RestoreReport) -> Result<Option<i64>> {
    let stored: String = tx.query_row("SELECT key FROM launched_reports WHERE rowid = ?1", [row], |r| r.get(0))?;
    let key = base_key(&stored);
    let n = tx.execute(
        "INSERT INTO new_issues (seq, key, data)
         SELECT CASE WHEN l.seq IS NULL OR EXISTS (SELECT 1 FROM new_issues n WHERE n.seq = l.seq) THEN NULL
                     ELSE l.seq END,
                CASE WHEN EXISTS (SELECT 1 FROM new_issues WHERE key = ?1)
                     THEN ?1 || ' n' || coalesce(l.seq, '@' || l.rowid) ELSE ?1 END, l.data
         FROM launched_reports l
         WHERE l.rowid = ?2 AND (?3 OR NOT EXISTS (
             SELECT 1 FROM new_issues n WHERE (n.key = ?1 OR substr(n.key, 1, length(?1) + 2) = ?1 || ' n')
                AND (NOT ?4 OR json_extract(n.data, '$.dismissedAt') IS NULL)
         ))",
        params![
            key,
            row,
            matches!(reason, RestoreReport::Drop) && key.starts_with("node:"),
            matches!(reason, RestoreReport::Reopen) && key.starts_with("node:")
        ],
    )?;
    if n == 0 {
        return Ok(None);
    }
    let seq = tx.last_insert_rowid();
    tx.execute("DELETE FROM launched_reports WHERE rowid = ?1", [row])?;
    Ok(Some(seq))
}

#[derive(Clone, Debug, PartialEq)]
pub struct DroppedLaunch {
    pub pending: Pending,
    pub picks: Vec<i64>,
    pub cards: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PickRecord {
    pub pool: String,
    pub instance_id: String,
    pub model: String,
    pub strategy: String,
    pub reason: String,
    pub skipped: Value,
    pub at: String,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "recorded")]
    pub effort: Option<Option<String>>,
}

fn recorded<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NewIssue {
    pub url: String,
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub title: Option<String>,
    pub note: Option<String>,
    pub thread: String,
    pub thread_link: Option<String>,
    pub thread_title: Option<String>,
    pub at: String,
    #[serde(default)]
    pub dismissed_at: Option<String>,
    #[serde(default)]
    pub restored_at: Option<String>,
    #[serde(default)]
    pub github: ReportGithub,
}

/// The reports on the new issues, by id, and the launched ones.
pub type Reports = (Vec<(i64, NewIssue)>, Vec<NewIssue>);

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LooseSource {
    Report,
    T3,
    Closes,
    Standalone,
}

impl LooseSource {
    /// A row the board placed by a guess, which a report or a T3 sighting from a thread takes over.
    pub fn yields(self) -> bool {
        matches!(self, LooseSource::Closes | LooseSource::Standalone)
    }
}

const LOOSE_OPEN_COUNT: &str = "SELECT COUNT(*) FROM loose_prs WHERE json_extract(data, '$.endedAt') IS NULL
                                AND (?1 IS NULL OR json_extract(data, '$.thread') = ?1)";

fn loose_open_count(tx: &rusqlite::Transaction<'_>, thread: Option<&str>) -> rusqlite::Result<usize> {
    tx.query_row(LOOSE_OPEN_COUNT, [thread], |r| r.get::<_, i64>(0)).map(|n| n.max(0) as usize)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LooseAdmit {
    Saved,
    Kept,
    Taken,
    ThreadFull,
    BoardFull,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LoosePr {
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub thread: String,
    pub issue: String,
    pub issue_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_seq: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub source: LooseSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_at: Option<String>,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recheck: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
}

#[derive(Default)]
pub(crate) struct ReportTargets {
    pub active: HashSet<i64>,
    pub covered: HashSet<String>,
}

pub(crate) struct ClosingClaim {
    pub seq: i64,
    pub row: LoosePr,
    pub aliases: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutboxItem {
    pub id: i64,
    pub to: String,
    pub text: String,
    pub handle: String,
    pub queued: String,
    pub allow_closed: bool,
    pub target_binding: Option<i64>,
    pub target_map: Option<String>,
    pub client_request_id: Option<String>,
    pub map_terminal_seq: Option<i64>,
    pub map_decision_meta: Option<String>,
}

pub(crate) fn map_target_id(map: &crate::jira::JiraRef) -> String {
    let site = crate::board::jira_site(&map.site).unwrap_or_else(|| map.site.to_ascii_lowercase());
    format!("{site}|{}", map.key.to_ascii_uppercase())
}

pub(crate) struct MapTellContext<'a> {
    pub run_raw: &'a str,
    pub open_links: &'a [Link],
    pub refresh_gen: Option<u64>,
    pub pending_terminal: &'a [(String, Option<i64>)],
    pub later_runs: &'a [(i64, String)],
}

pub(crate) struct MapTell {
    pub to: String,
    pub binding: i64,
    pub target_map: String,
    pub body: String,
    pub map_terminal_seq: Option<i64>,
    pub map_report_replacement: Option<crate::map_run::MapReplacement>,
    pub decision_meta: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MapOfferConsume {
    Missing,
    Stale,
    Queued(String),
    CardRaised,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct WaitingItem {
    pub id: String,
    pub text: String,
    pub from: Option<String>,
    pub link: Option<String>,
    pub at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ContextSpec {
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub projects: Vec<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub statuses: Vec<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardContext {
    pub id: String,
    pub name: String,
    pub spec: ContextSpec,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Copy, Debug)]
enum BoardTable {
    Layouts,
    Themes,
}

impl BoardTable {
    fn name(self) -> &'static str {
        match self {
            BoardTable::Layouts => "board_layouts",
            BoardTable::Themes => "board_themes",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutRow {
    pub kind: String,
    pub id: String,
    pub data: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContextPut {
    Created(BoardContext),
    Updated(BoardContext),
    NameTaken(String),
    Full,
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredToken {
    pub access_token: String,
    pub client_id: String,
    pub expires_at: String,
    pub obtained_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredVoiceToken {
    pub access_token: String,
    pub session_id: String,
    pub expires_at: String,
    pub obtained_at: String,
}

pub struct Rebind<'a> {
    pub old: &'a str,
    pub new: &'a str,
    pub link: Option<&'a str>,
    pub board: &'a str,
    pub card: Option<(i64, &'a str)>,
    pub pick: i64,
    pub summary: &'a str,
    pub at: &'a str,
}

pub(crate) struct DispatchGuard {
    _recipient: std::fs::File,
    _outbox: std::fs::File,
}

pub(crate) struct ArchiveDispatch<'a> {
    _local: tokio::sync::MutexGuard<'a, ()>,
    file: Option<std::fs::File>,
}

impl Drop for ArchiveDispatch<'_> {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = file.unlock();
        }
    }
}

pub struct Store {
    conn: Mutex<Connection>,
    theme_archive: tokio::sync::Mutex<()>,
    theme_archive_lock: Option<PathBuf>,
    path: PathBuf,
    reach: std::sync::OnceLock<std::sync::Arc<crate::reach::Reach>>,
    flow_rev_lost: std::sync::atomic::AtomicBool,
    flow_rev_retry: Mutex<FlowRevRetry>,
    unrecorded_loose_sends: Mutex<BTreeMap<String, crate::loose_action::LooseReceipt>>,
    #[cfg(feature = "test-faults")]
    writes: std::sync::Arc<Writes>,
}

/// Panic payload a store unwinds with when [`Store::set_fault`] crashes it.
#[cfg(feature = "test-faults")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreCrash {
    pub write: usize,
}

#[cfg(feature = "test-faults")]
#[derive(Default)]
struct Writes {
    seen: std::sync::atomic::AtomicUsize,
    crash_at: std::sync::atomic::AtomicUsize,
    crashed: std::sync::atomic::AtomicUsize,
}

#[cfg(feature = "test-faults")]
impl Writes {
    fn hook(conn: &mut Connection) -> Result<std::sync::Arc<Writes>> {
        use std::sync::atomic::Ordering::SeqCst;
        let writes = std::sync::Arc::new(Writes::default());
        let w = writes.clone();
        conn.commit_hook(Some(move || {
            let n = w.seen.fetch_add(1, SeqCst) + 1;
            let crash = w.crashed.load(SeqCst) != 0 || n == w.crash_at.load(SeqCst);
            if crash {
                let _ = w.crashed.compare_exchange(0, n, SeqCst, SeqCst);
            }
            crash
        }))?;
        Ok(writes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceFolder {
    pub instance: String,
    pub driver: String,
    pub folder: String,
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSession {
    #[serde(skip)]
    pub seq: i64,
    pub id: String,
    pub label: Option<String>,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DismissedEdgeRow {
    pub from_key: String,
    pub kind: String,
    pub to_key: String,
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RedeemResult {
    Redeemed(BoardSession),
    NotFound,
    AlreadyUsed,
    Expired,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn is_unexpired(now_iso: &str, expires_at: &str) -> bool {
    matches!(
        (crate::clock::parse_ts(now_iso), crate::clock::parse_ts(expires_at)),
        (Some(now), Some(exp)) if now < exp
    )
}

pub(crate) fn handle_seq(handle: &str) -> Option<i64> {
    handle.strip_prefix('m')?.parse().ok()
}

const FLOW_REV: &str = "flow_rev";
pub(crate) const FLOW_SKIP: &str = "flow_skip:";
pub(crate) const FLOW_DONE: &str = "flow_done:";
#[derive(Default)]
struct FlowRevRetry {
    running: bool,
    pending: bool,
}

const KEEP_BRIEF_OPEN: &str =
    "brief = CASE WHEN ?2 THEN brief END, brief_request = CASE WHEN ?2 THEN brief_request END";

const BUMP_FLOW_REV: &str = "INSERT INTO meta (key, value) VALUES (?1, '1')
     ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1";

fn is_flow_meta(key: &str) -> bool {
    [FLOW_SKIP, FLOW_DONE].iter().any(|p| key.starts_with(p))
}

impl Store {
    fn init_schema(conn: &Connection) -> Result<()> {
        conn.execute_batch(SCHEMA)?;
        if !conn.column_exists(None, "messages", "project_id")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "messages", "project_id")? {
                tx.execute_batch(
                    "ALTER TABLE messages ADD COLUMN project_id TEXT; ALTER TABLE messages ADD COLUMN repo TEXT",
                )?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "messages", "board_note")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "messages", "board_note")? {
                tx.execute_batch(
                    "ALTER TABLE messages ADD COLUMN board_note INTEGER NOT NULL DEFAULT 0;
                     CREATE TRIGGER record_board_note AFTER INSERT ON messages
                     WHEN NEW.kind = 'note' AND NEW.from_id NOT IN ('board', 'inspan', 't3cm', 'github', 'gitlab')
                       AND EXISTS (SELECT 1 FROM links WHERE child = NEW.from_id AND parent = NEW.to_id)
                       AND (NEW.to_id = 'board' OR EXISTS (
                           SELECT 1 FROM links WHERE child = NEW.to_id AND parent = 'board'
                       ))
                     BEGIN
                         UPDATE messages SET board_note = 1 WHERE seq = NEW.seq;
                     END;",
                )?;
                tx.execute(
                    "WITH RECURSIVE moves(source, fork, seq) AS MATERIALIZED (
                         SELECT json_extract(p.data, '$.movedFrom'), json_extract(p.data, '$.thread'), moved.seq
                         FROM pool_picks p JOIN messages moved ON p.handle = 'm' || moved.seq
                         WHERE json_extract(p.data, '$.movedFrom') IS NOT NULL
                           AND moved.from_id = ?1 AND moved.to_id = ?1
                           AND NOT EXISTS (
                               SELECT 1 FROM links WHERE child = json_extract(p.data, '$.movedFrom')
                           )
                     ), tickets(id, binding, start_seq, end_seq) AS (
                         SELECT child, json_extract(data, '$.binding'), json_extract(data, '$.openedSeq'), NULL
                         FROM links WHERE parent = ?1
                         UNION
                         SELECT moves.source, t.binding, t.start_seq, moves.seq
                         FROM tickets t JOIN moves ON moves.fork = t.id
                         WHERE t.binding = 1 AND (t.end_seq IS NULL OR moves.seq < t.end_seq)
                     )
                     UPDATE messages AS m SET board_note = 1
                     WHERE m.kind = 'note' AND m.from_id NOT IN (?1, ?2, ?3, 'github', 'gitlab')
                     AND (m.to_id = ?1 OR EXISTS (
                         SELECT 1 FROM tickets t
                         WHERE t.id = m.to_id AND (t.end_seq IS NULL OR m.seq < t.end_seq)
                           AND ((
                               SELECT prior.to_id FROM messages prior WHERE prior.from_id = t.id
                                 AND prior.kind <> 'reply' AND prior.seq > t.start_seq AND prior.seq < m.seq
                               ORDER BY prior.seq DESC LIMIT 1
                           ) = ?1 OR EXISTS (
                               SELECT 1 FROM links sender
                               WHERE t.end_seq IS NULL AND sender.child = m.from_id AND sender.parent = t.id
                                 AND json_extract(sender.data, '$.adoptedFrom') IS NULL
                                 AND json_extract(sender.data, '$.binding') = 1
                                 AND json_extract(sender.data, '$.parentBinding') = t.binding
                                 AND m.seq > json_extract(sender.data, '$.openedSeq')
                           ))
                     ))",
                    params![crate::board::BOARD, crate::wf::WATCHER, crate::wf::LEGACY_WATCHER],
                )?;
            }
            tx.commit()?;
        }
        let has_data: i64 =
            conn.query_row("SELECT COUNT(*) FROM pragma_table_info('waiting') WHERE name = 'data'", [], |r| r.get(0))?;
        if has_data == 0 {
            conn.execute_batch("ALTER TABLE waiting ADD COLUMN data TEXT")?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS waiting_exceptions ON waiting(owner, json_extract(data, '$.exception.request'))
             WHERE json_valid(data) AND json_extract(data, '$.kind') = 'exception'",
        )?;
        let has_allow_closed: i64 =
            conn.query_row("SELECT COUNT(*) FROM pragma_table_info('outbox') WHERE name = 'allow_closed'", [], |r| {
                r.get(0)
            })?;
        if has_allow_closed == 0 {
            conn.execute_batch("ALTER TABLE outbox ADD COLUMN allow_closed INTEGER NOT NULL DEFAULT 0")?;
        }
        if !conn.column_exists(None, "outbox", "adopted_from")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "adopted_from")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN adopted_from TEXT")?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "client_request_id")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "client_request_id")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN client_request_id TEXT")?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "map_terminal_seq")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "map_terminal_seq")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN map_terminal_seq INTEGER")?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "target_map")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "target_map")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN target_map TEXT")?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "map_decision_meta")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "map_decision_meta")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN map_decision_meta TEXT")?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "target_binding")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "target_binding")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN target_binding INTEGER")?;
                Self::migrate_legacy_map_outbox(&tx)?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "to_binding")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "to_binding")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN to_binding INTEGER")?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "to_epoch")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "to_epoch")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN to_epoch INTEGER")?;
            }
            tx.commit()?;
        }
        if !conn.column_exists(None, "outbox", "pinned")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "outbox", "pinned")? {
                tx.execute_batch("ALTER TABLE outbox ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0")?;
            }
            tx.commit()?;
        }
        conn.execute_batch(STAMP_OUTBOX_BINDING)?;
        if !conn.column_exists(None, "launched_reports", "seq")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "launched_reports", "seq")? {
                tx.execute_batch("ALTER TABLE launched_reports ADD COLUMN seq INTEGER")?;
            }
            tx.commit()?;
        }
        migrate_report_keys(conn)?;
        for column in ["weights", "rubric"] {
            if !conn.column_exists(None, "api_calls", column)? {
                let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
                if !tx.column_exists(None, "api_calls", column)? {
                    tx.execute_batch(&format!("ALTER TABLE api_calls ADD COLUMN {column} TEXT"))?;
                }
                tx.commit()?;
            }
        }
        for column in ["brief", "brief_request"] {
            let has: i64 =
                conn.query_row("SELECT COUNT(*) FROM pragma_table_info('asks') WHERE name = ?1", [column], |r| {
                    r.get(0)
                })?;
            if has == 0 {
                conn.execute_batch(&format!("ALTER TABLE asks ADD COLUMN {column} TEXT"))?;
            }
        }
        if !conn.column_exists(None, "merges_seen", "title")? {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            if !tx.column_exists(None, "merges_seen", "title")? {
                tx.execute_batch("ALTER TABLE merges_seen ADD COLUMN title TEXT")?;
            }
            tx.commit()?;
        }
        Self::backfill_merges_seen(conn)?;
        conn.execute(
            "UPDATE pending SET data = json_set(data, '$.launchId', ?1 || lower(hex(randomblob(12))))
             WHERE json_extract(data, '$.launchId') IS NULL",
            [LEGACY_LAUNCH_ID],
        )?;
        Self::upgrade_builtin_preset_ids(conn)?;
        Self::upgrade_escalate_cards(conn)
    }

    fn upgrade_builtin_preset_ids(conn: &Connection) -> Result<()> {
        use crate::board_layouts::{BUILTIN_PRESETS, FALLBACK_PRESET};
        let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let seen: String = tx
            .query_row("SELECT value FROM meta WHERE key = ?1", [BUILTIN_PRESETS_SEEN], |r| r.get(0))
            .optional()?
            .unwrap_or_else(|| BUILTIN_PRESETS_BEFORE_GLANCE.into());
        let seen: Vec<&str> = seen.split(',').collect();
        let used = |id: &str| -> rusqlite::Result<bool> {
            tx.query_row(
                "SELECT 1 FROM board_layouts WHERE (kind = 'preset' AND id = ?1)
                   OR (kind = 'bucket' AND json_valid(data) AND json_extract(data, '$.preset') = ?1)",
                [id],
                |_| Ok(()),
            )
            .optional()
            .map(|r| r.is_some())
        };
        let follow = |id: &str, to: &str, only: Option<&str>| {
            tx.execute(
                "UPDATE board_layouts SET data = json_set(data, '$.preset', ?2)
                 WHERE kind = 'bucket' AND json_valid(data) AND json_extract(data, '$.preset') = ?1
                   AND (?3 IS NULL OR id = ?3)",
                params![id, to, only],
            )
        };
        for (id, _) in BUILTIN_PRESETS {
            let custom: Option<Option<String>> = tx
                .query_row(
                    "SELECT CASE WHEN json_valid(data) AND json_type(data, '$.bucket') = 'text'
                                 THEN json_extract(data, '$.bucket') END
                     FROM board_layouts WHERE kind = 'preset' AND id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(only) = custom {
                let mut to = format!("preset-{id}");
                let mut n = 1;
                while used(&to)? {
                    n += 1;
                    to = format!("preset-{id}-{n}");
                }
                tx.execute("UPDATE board_layouts SET id = ?2 WHERE kind = 'preset' AND id = ?1", params![id, to])?;
                follow(id, &to, only.as_deref())?;
            }
            if !seen.contains(id) {
                follow(id, FALLBACK_PRESET, None)?;
            }
        }
        let all: Vec<&str> = BUILTIN_PRESETS.iter().map(|(id, _)| *id).collect();
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![BUILTIN_PRESETS_SEEN, all.join(",")],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn backfill_merges_seen(conn: &Connection) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let done: Option<String> =
            tx.query_row("SELECT value FROM meta WHERE key = ?1", [MERGES_BACKFILLED], |r| r.get(0)).optional()?;
        if done.is_none() {
            tx.execute(
                "INSERT INTO merges_seen (repo, pr, observed_at, merged_at, tickets, legacy)
                 SELECT lower(repo), pr, MIN(at), NULL,
                        json_group_array(DISTINCT ticket) FILTER (WHERE ticket <> ?1), 1
                 FROM pr_events WHERE event LIKE 'merged:%'
                 GROUP BY lower(repo), pr
                 ON CONFLICT (repo, pr) DO NOTHING",
                [crate::board::BOARD],
            )?;
            tx.execute(
                "UPDATE merges_seen SET tickets =
                   (SELECT json_group_array(value) FROM (SELECT value FROM json_each(merges_seen.tickets) LIMIT ?1))
                 WHERE json_array_length(tickets) > ?1",
                [MERGE_TICKETS as i64],
            )?;
            tx.execute("INSERT INTO meta (key, value) VALUES (?1, '1')", [MERGES_BACKFILLED])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn upgrade_escalate_cards(conn: &Connection) -> Result<()> {
        type Row = (i64, String, Option<String>, String, String);
        let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let rows: Vec<Row> = tx
            .prepare(
                "SELECT seq, text, from_label, opened_at, data FROM waiting
                 WHERE json_valid(data) AND json_extract(data, '$.kind') = 'escalate'
                   AND json_extract(data, '$.escalation') IS NULL",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (seq, text, label, at, data) in rows {
            let Ok(mut d) = serde_json::from_str::<Value>(&data) else { continue };
            let ln: Option<Link> = match d["ticket"].as_str() {
                Some(t) => tx
                    .query_row("SELECT data FROM links WHERE child = ?1", [t], |r| r.get::<_, String>(0))
                    .optional()?
                    .and_then(|s| serde_json::from_str(&s).ok()),
                None => None,
            };
            let msg = d["handle"].as_str().and_then(|h| h.strip_prefix('m')?.parse::<i64>().ok());
            let old: Option<String> = match msg {
                Some(m) => tx.query_row("SELECT body FROM messages WHERE seq = ?1", [m], |r| r.get(0)).optional()?,
                None => None,
            };
            let label = label.or_else(|| ln.as_ref().map(|l| l.label.clone())).unwrap_or_else(|| "This ticket".into());
            let old = old.as_deref().unwrap_or(&text);
            let esc = crate::escalate::CardEscalation::from_legacy(old, &label, ln.as_ref(), &at);
            let body = esc.body(&label);
            let has_issue = ln.as_ref().is_some_and(|l| l.identity.issue.is_some());
            d["escalation"] = serde_json::to_value(&esc)?;
            d["options"] = serde_json::to_value(crate::escalate::escalation_options_for(has_issue))?;
            tx.execute(
                "UPDATE waiting SET text = ?2, data = ?3 WHERE seq = ?1",
                params![seq, crate::board::card_text(&body), d.to_string()],
            )?;
            if let Some(m) = msg {
                tx.execute("UPDATE messages SET body = ?2 WHERE seq = ?1 AND kind = 'escalate'", params![m, body])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn open(dir: &Path) -> Result<Store> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        crate::platform::private_dir(dir)?;
        let path = dir.join(crate::platform::STORE_FILE);
        let conn = Connection::open(&path).with_context(|| format!("opening {}", path.display()))?;
        crate::platform::private_file(&path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init_schema(&conn)?;
        let archive_lock = path.canonicalize()?.with_extension("theme-archive.lock");
        Self::build(conn, path, Some(archive_lock))
    }

    #[cfg_attr(not(feature = "test-faults"), allow(unused_mut))]
    fn build(mut conn: Connection, path: PathBuf, theme_archive_lock: Option<PathBuf>) -> Result<Store> {
        #[cfg(feature = "test-faults")]
        let writes = Writes::hook(&mut conn)?;
        Ok(Store {
            conn: Mutex::new(conn),
            theme_archive: Default::default(),
            theme_archive_lock,
            path,
            reach: std::sync::OnceLock::new(),
            flow_rev_lost: Default::default(),
            flow_rev_retry: Default::default(),
            unrecorded_loose_sends: Default::default(),
            #[cfg(feature = "test-faults")]
            writes,
        })
    }

    /// Open a private in-memory SQLite store with the same schema and migrations as [`Store::open`].
    ///
    /// For single-process use only: SQLite `:memory:` databases belong to a single connection, do
    /// not persist across reopen, and cannot be shared with a peer handle or second process. Use
    /// [`Store::open`] for crash recovery, reopen, and multi-process contention tests.
    pub fn open_memory() -> Result<Store> {
        let conn = Connection::open_in_memory().context("opening in-memory store")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::init_schema(&conn)?;
        Self::build(conn, PathBuf::from(":memory:"), None)
    }

    /// Count this store's field-merged link saves in `reach`, once; later calls keep the first.
    pub fn report_to(&self, reach: std::sync::Arc<crate::reach::Reach>) {
        let _ = self.reach.set(reach);
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) async fn lock_dispatch(&self, to: &str) -> Result<Option<DispatchGuard>> {
        let key: String = Sha256::digest(to.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let Some(recipient) = self.routing_lock(&format!("dispatch.{key}.lock")).await? else {
            return Ok(None);
        };
        // v0.94.0 takes this lock exclusively for the whole flush.
        let outbox = crate::steps::open_lock_beside(&self.path.with_extension("outbox"))?;
        Self::wait_for_lock(|| outbox.try_lock_shared()).await?;
        Ok(Some(DispatchGuard { _recipient: recipient, _outbox: outbox }))
    }

    pub(crate) async fn lock_activity_settings(&self) -> Result<Option<std::fs::File>> {
        self.routing_lock("activity-settings.lock").await
    }

    pub(crate) async fn lock_routing(&self) -> Result<Option<std::fs::File>> {
        self.routing_lock("routing.lock").await
    }

    async fn routing_lock(&self, suffix: &str) -> Result<Option<std::fs::File>> {
        if self.path == Path::new(":memory:") {
            return Ok(None);
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension(suffix))?;
        Self::wait_for_lock(|| file.try_lock()).await?;
        Ok(Some(file))
    }

    pub(crate) async fn wait_for_lock(attempt: impl Fn() -> Result<(), std::fs::TryLockError>) -> Result<()> {
        loop {
            match attempt() {
                Ok(()) => return Ok(()),
                Err(std::fs::TryLockError::WouldBlock) => {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let conn = self.lock();
        let out = f(&conn);
        self.crashed();
        Ok(out?)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        self.crashed();
        conn
    }

    fn commit(&self, tx: rusqlite::Transaction) -> Result<()> {
        let out = tx.commit();
        self.crashed();
        Ok(out?)
    }

    #[inline]
    fn crashed(&self) {
        #[cfg(feature = "test-faults")]
        {
            let write = self.writes.crashed.load(std::sync::atomic::Ordering::SeqCst);
            if write != 0 {
                std::panic::panic_any(StoreCrash { write });
            }
        }
    }

    /// Crash this store at its `write`-th committed write since it opened (1-based), or never.
    ///
    /// The crashing write rolls back, and that call and every later one on this store panic with
    /// a [`StoreCrash`] payload, the way a process that dies mid-write loses the write and stops.
    /// Reopen the same directory to recover.
    #[cfg(feature = "test-faults")]
    pub fn set_fault(&self, write: Option<usize>) {
        self.writes.crash_at.store(write.unwrap_or(0), std::sync::atomic::Ordering::SeqCst);
    }

    /// Committed writes since this store opened, the index [`Store::set_fault`] counts in.
    #[cfg(feature = "test-faults")]
    pub fn writes(&self) -> usize {
        self.writes.seen.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn kv_get(&self, ns: &str, key: &str) -> Result<Option<Value>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT value FROM kv WHERE ns = ?1 AND key = ?2", params![ns, key], |r| r.get(0)).optional()
        })?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub fn kv_set(&self, ns: &str, key: &str, value: &Value, at: &str) -> Result<()> {
        let s = value.to_string();
        self.with(|c| {
            c.execute(
                "INSERT INTO kv (ns, key, value, updated_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (ns, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![ns, key, s, at],
            )
        })?;
        Ok(())
    }

    pub fn kv_del(&self, ns: &str, key: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM kv WHERE ns = ?1 AND key = ?2", params![ns, key]))? > 0)
    }

    pub fn kv_list(&self, ns: &str, prefix: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st =
                c.prepare("SELECT key FROM kv WHERE ns = ?1 AND substr(key, 1, length(?2)) = ?2 ORDER BY key")?;
            st.query_map(params![ns, prefix], |r| r.get(0))?.collect()
        })
    }

    pub fn meta_prefixed(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT key, value FROM meta WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key")?;
            st.query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })
    }

    pub fn meta_get(&self, key: &str) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional())
    }

    pub fn meta_del(&self, key: &str) -> Result<bool> {
        let del = |c: &Connection| c.execute("DELETE FROM meta WHERE key = ?1", [key]);
        Ok(if is_flow_meta(key) { self.flow_change(del)? } else { self.with(del)? } > 0)
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<()> {
        let set = |c: &Connection| {
            c.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value WHERE value IS NOT excluded.value",
                params![key, value],
            )
        };
        if is_flow_meta(key) {
            self.flow_change(set)?
        } else {
            self.with(set)?
        };
        Ok(())
    }

    /// Atomically read, inspect, and update or delete a non-flow `meta` row inside a `BEGIN IMMEDIATE`
    /// SQLite transaction so concurrent connections (HTTP watcher + stdio CLI) serialize cleanly.
    /// `f` returns `None` to leave the row untouched, `Some(Some(next))` to upsert, or `Some(None)` to delete.
    pub fn meta_update<F>(&self, key: &str, f: F) -> Result<bool>
    where
        F: FnOnce(Option<&str>) -> Option<Option<String>>,
    {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = Self::meta_row(&tx, key)?;
        let changed = Self::write_meta_row(&tx, key, f(current.as_deref()))?;
        self.commit(tx)?;
        Ok(changed)
    }

    /// Like [`Store::meta_update`] over two non-flow rows in one transaction: `f` sees both current
    /// values and returns the change for each, so a value can move from one row to the other atomically.
    pub fn meta_update_pair<F>(&self, first: &str, second: &str, f: F) -> Result<(bool, bool)>
    where
        F: FnOnce(Option<&str>, Option<&str>) -> (Option<Option<String>>, Option<Option<String>>),
    {
        self.meta_update_pair_notifying(first, second, None, |a, b, _| f(a, b))
    }

    pub(crate) fn meta_update_pair_notifying<F>(
        &self,
        first: &str,
        second: &str,
        notice: Option<(&str, &str, &str)>,
        f: F,
    ) -> Result<(bool, bool)>
    where
        F: FnOnce(Option<&str>, Option<&str>, &mut Option<i64>) -> (Option<Option<String>>, Option<Option<String>>),
    {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let a = Self::meta_row(&tx, first)?;
        let b = Self::meta_row(&tx, second)?;
        let mut close = None;
        let (next_a, next_b) = f(a.as_deref(), b.as_deref(), &mut close);
        let changed = (Self::write_meta_row(&tx, first, next_a)?, Self::write_meta_row(&tx, second, next_b)?);
        if changed.0
            && let Some((key, value, now)) = notice
        {
            if let Some(seq) = close {
                Self::resolve_seq(&tx, crate::board::BOARD, seq, Some("fix thread stopped"), now)?;
            }
            tx.execute("INSERT INTO meta (key, value) VALUES (?1, ?2)", params![key, value])?;
        }
        self.commit(tx)?;
        Ok(changed)
    }

    fn meta_row(tx: &rusqlite::Transaction<'_>, key: &str) -> Result<Option<String>> {
        Ok(tx.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    fn write_meta_row(tx: &rusqlite::Transaction<'_>, key: &str, next: Option<Option<String>>) -> Result<bool> {
        Ok(match next {
            None => false,
            Some(Some(next)) => {
                tx.execute(
                    "INSERT INTO meta (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value WHERE value IS NOT excluded.value",
                    params![key, next],
                )?;
                true
            }
            Some(None) => {
                tx.execute("DELETE FROM meta WHERE key = ?1", [key])?;
                true
            }
        })
    }

    pub(crate) fn try_lock_loose_send(&self, send_id: &str) -> Result<Option<std::fs::File>> {
        if self.path == Path::new(":memory:") {
            return Ok(None);
        }
        let path = self.path.canonicalize()?;
        let hash: String = Sha256::digest(send_id.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let file = crate::steps::open_lock_beside(&path.with_extension(format!("loose-send.{hash}")))?;
        file.try_lock().context("another process is delivering this fix instruction")?;
        Ok(Some(file))
    }

    pub(crate) fn finish_loose_fix(&self, key: &str, expected: &str, link: &Link) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.execute("DELETE FROM meta WHERE key = ?1 AND value = ?2", params![key, expected])? != 1 {
            bail!("fix thread reservation or instructions changed concurrently; retry");
        }
        let current = Self::link_rows(&tx, "WHERE child = ?1 AND closed = 0", [&link.child])?.pop();
        if current != link.base.get() {
            bail!("fix thread link changed concurrently; retry");
        }
        let saved = if current.is_none() { Self::save_link(&tx, link)? } else { None };
        self.commit(tx)?;
        if let Some(saved) = saved {
            self.saved(link, saved);
        }
        Ok(())
    }

    pub(crate) fn ask_loose_delivery(
        &self,
        key: &str,
        expected: &str,
        prior: Option<i64>,
        mut item: WaitingItem,
        data: &Value,
        next: impl FnOnce(i64) -> Result<String>,
    ) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let owner = crate::board::BOARD;
        let open = tx
            .query_row(
                "SELECT seq FROM waiting WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![owner, prior],
                |row| row.get(0),
            )
            .optional()?;
        let seq = match open {
            Some(seq) => seq,
            None => {
                let (idx, id) = Self::waiting_slot(&tx, owner)?;
                item.id = id;
                Self::insert_waiting(&tx, owner, &item, Some(data))?;
                let seq = tx.last_insert_rowid();
                Self::write_meta_row(&tx, &format!("waiting_cursor:{owner}"), Some(Some(idx.to_string())))?;
                seq
            }
        };
        if tx.execute("UPDATE meta SET value = ?3 WHERE key = ?1 AND value = ?2", params![key, expected, next(seq)?])?
            != 1
        {
            bail!("fix instruction changed; retry");
        }
        self.commit(tx)
    }

    pub(crate) fn answer_loose_delivery(
        &self,
        key: &str,
        expected: &str,
        next: &str,
        seq: i64,
        answer: &str,
        now: &str,
    ) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if Self::resolve_seq(&tx, crate::board::BOARD, seq, Some(answer), now)? != 1
            || tx.execute("UPDATE meta SET value = ?3 WHERE key = ?1 AND value = ?2", params![key, expected, next])?
                != 1
        {
            bail!("delivery question changed; refresh the board");
        }
        self.commit(tx)
    }

    pub(crate) fn post_loose_error(
        &self,
        key: &str,
        expected: &str,
        label: &str,
        text: &str,
        now: &str,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.execute("DELETE FROM meta WHERE key = ?1 AND value = ?2", params![key, expected])? == 0 {
            return Ok(false);
        }
        let owner = crate::board::BOARD;
        let (idx, id) = Self::waiting_slot(&tx, owner)?;
        let item = WaitingItem {
            id,
            text: crate::board::card_text(text),
            from: Some(label.into()),
            link: None,
            at: now.into(),
        };
        let data = serde_json::json!({"kind": "error", "options": crate::board::reply_options(text)});
        Self::insert_waiting(&tx, owner, &item, Some(&data))?;
        Self::write_meta_row(&tx, &format!("waiting_cursor:{owner}"), Some(Some(idx.to_string())))?;
        self.commit(tx)?;
        Ok(true)
    }

    pub(crate) fn unrecorded_loose_sends(
        &self,
    ) -> std::sync::MutexGuard<'_, BTreeMap<String, crate::loose_action::LooseReceipt>> {
        self.unrecorded_loose_sends.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Atomically check board open links, pending launches, and `loose_fix:` meta rows inside one
    /// `BEGIN IMMEDIATE` transaction and upsert `key` if `decide` returns `Ok(Some(next))`.
    pub fn reserve_loose_meta<F>(&self, key: &str, loose_prefix: &str, decide: F) -> Result<bool>
    where
        F: FnOnce(&[Link], &[Pending], &[(String, String)], Option<&str>) -> Result<Option<String>>,
    {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw_links = Self::link_rows(&tx, "WHERE closed = 0", [])?;
        let raw_pending: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM pending ORDER BY rowid")?;
            let rows: rusqlite::Result<Vec<String>> = st.query_map([], |r| r.get(0))?.collect();
            rows?
        };
        let like = format!("{loose_prefix}%");
        let loose_rows: Vec<(String, String)> = {
            let mut st = tx.prepare("SELECT key, value FROM meta WHERE key LIKE ?1 ORDER BY key")?;
            let rows: rusqlite::Result<Vec<(String, String)>> =
                st.query_map([&like], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
            rows?
        };
        let current: Option<String> =
            tx.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        let links = Self::decode_links(raw_links)?;
        let pending: Vec<Pending> = raw_pending.iter().map(|s| Ok(serde_json::from_str(s)?)).collect::<Result<_>>()?;
        let next = decide(&links, &pending, &loose_rows, current.as_deref())?;
        let wrote = match next {
            Some(val) => {
                tx.execute(
                    "INSERT INTO meta (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value WHERE value IS NOT excluded.value",
                    params![key, val],
                )?;
                true
            }
            None => false,
        };
        self.commit(tx)?;
        Ok(wrote)
    }

    pub fn instance_folder(&self, instance: &str) -> Result<Option<InstanceFolder>> {
        self.with(|c| {
            c.query_row(
                "SELECT instance, driver, folder, at FROM instance_folders WHERE instance = ?1",
                [instance],
                |r| Ok(InstanceFolder { instance: r.get(0)?, driver: r.get(1)?, folder: r.get(2)?, at: r.get(3)? }),
            )
            .optional()
        })
    }

    pub fn instance_folders(&self) -> Result<Vec<InstanceFolder>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT instance, driver, folder, at FROM instance_folders ORDER BY instance")?;
            st.query_map([], |r| {
                Ok(InstanceFolder { instance: r.get(0)?, driver: r.get(1)?, folder: r.get(2)?, at: r.get(3)? })
            })?
            .collect()
        })
    }

    pub fn instance_folder_set(&self, f: &InstanceFolder) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO instance_folders (instance, driver, folder, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (instance) DO UPDATE SET driver = excluded.driver, folder = excluded.folder, at = excluded.at",
                params![f.instance, f.driver, f.folder, f.at],
            )
        })?;
        Ok(())
    }

    pub fn slot_resolution(&self, key: &str) -> Result<Option<(String, Value)>> {
        let row: Option<(String, String)> = self.with(|c| {
            c.query_row("SELECT fingerprint, data FROM slot_resolutions WHERE key = ?1", [key], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
        })?;
        Ok(match row {
            Some((fp, data)) => Some((fp, serde_json::from_str(&data)?)),
            None => None,
        })
    }

    pub fn slot_resolution_set(&self, key: &str, fingerprint: &str, data: &Value, at: &str) -> Result<()> {
        let s = data.to_string();
        self.with(|c| {
            c.execute(
                "INSERT INTO slot_resolutions (key, fingerprint, data, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (key) DO UPDATE SET fingerprint = excluded.fingerprint, data = excluded.data, at = excluded.at",
                params![key, fingerprint, s, at],
            )
        })?;
        Ok(())
    }

    pub fn token_get(&self) -> Result<Option<StoredToken>> {
        self.with(|c| {
            c.query_row("SELECT access_token, client_id, expires_at, obtained_at FROM token WHERE id = 1", [], |r| {
                Ok(StoredToken {
                    access_token: r.get(0)?,
                    client_id: r.get(1)?,
                    expires_at: r.get(2)?,
                    obtained_at: r.get(3)?,
                })
            })
            .optional()
        })
    }

    pub fn token_set(&self, t: &StoredToken) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO token (id, access_token, client_id, expires_at, obtained_at) VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET access_token = excluded.access_token, client_id = excluded.client_id,
                 expires_at = excluded.expires_at, obtained_at = excluded.obtained_at",
                params![t.access_token, t.client_id, t.expires_at, t.obtained_at],
            )
        })?;
        Ok(())
    }

    pub fn token_clear(&self) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM token", []))?;
        Ok(())
    }

    pub fn voice_token_get(&self) -> Result<Option<StoredVoiceToken>> {
        self.with(|c| {
            c.query_row(
                "SELECT access_token, session_id, expires_at, obtained_at FROM voice_token WHERE id = 1",
                [],
                |r| {
                    Ok(StoredVoiceToken {
                        access_token: r.get(0)?,
                        session_id: r.get(1)?,
                        expires_at: r.get(2)?,
                        obtained_at: r.get(3)?,
                    })
                },
            )
            .optional()
        })
    }

    pub fn voice_token_set(&self, t: &StoredVoiceToken) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO voice_token (id, access_token, session_id, expires_at, obtained_at) VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET access_token = excluded.access_token, session_id = excluded.session_id,
                 expires_at = excluded.expires_at, obtained_at = excluded.obtained_at",
                params![t.access_token, t.session_id, t.expires_at, t.obtained_at],
            )
        })?;
        Ok(())
    }

    pub fn voice_token_drop(&self, access_token: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM voice_token WHERE access_token = ?1", [access_token]))?;
        Ok(())
    }

    pub fn node_role(&self, thread: &str) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT role FROM nodes WHERE thread = ?1", [thread], |r| r.get(0)).optional())
    }

    pub fn node_set(&self, thread: &str, role: &str, at: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO nodes (thread, role, at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (thread) DO UPDATE SET role = excluded.role, at = excluded.at",
                params![thread, role, at],
            )
        })?;
        Ok(())
    }

    fn links_where(&self, sql: &str, p: impl rusqlite::Params) -> Result<Vec<Link>> {
        let raws = self.with(|c| Self::link_rows(c, sql, p))?;
        Self::decode_links(raws)
    }

    fn link_rows(c: &Connection, sql: &str, p: impl rusqlite::Params) -> rusqlite::Result<Vec<String>> {
        let mut st = c.prepare(&format!("SELECT data FROM links {sql} ORDER BY rowid"))?;
        st.query_map(p, |r| r.get(0))?.collect()
    }

    fn decode_links(raws: Vec<String>) -> Result<Vec<Link>> {
        raws.iter()
            .map(|s| {
                let ln: Link = serde_json::from_str(s)?;
                Ok(Link { base: LinkBase::of(s), ..ln })
            })
            .collect()
    }

    pub fn link_get(&self, child: &str) -> Result<Option<Link>> {
        Ok(self.links_where("WHERE child = ?1", [child])?.pop())
    }

    pub fn links_open(&self) -> Result<Vec<Link>> {
        self.links_where("WHERE closed = 0", [])
    }

    pub fn links_all(&self) -> Result<Vec<Link>> {
        self.links_where("", [])
    }

    pub fn children(&self, parent: &str, open_only: bool) -> Result<Vec<Link>> {
        if open_only {
            self.links_where("WHERE parent = ?1 AND closed = 0", [parent])
        } else {
            self.links_where("WHERE parent = ?1", [parent])
        }
    }

    /// Save a link, merged field by field with any change another process made since `ln` was read.
    pub fn link_save(&self, ln: &Link) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let saved = Self::save_link(&tx, ln)?;
        self.commit(tx)?;
        if let Some(saved) = saved {
            self.saved(ln, saved);
        }
        Ok(())
    }

    pub(crate) fn close_by_parent(&self, ln: &Link, purge: bool) -> Result<Option<usize>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = Self::decode_links(Self::link_rows(&tx, "WHERE child = ?1", [&ln.child])?)?
            .pop()
            .filter(|l| l.parent == ln.parent && l.binding == ln.binding)
            .context("the child changed while it was closing; check wf.board()")?;
        if current.closed {
            return Ok(None);
        }
        let saved = Self::save_link(&tx, ln)?.expect("child exists in this transaction");
        let dropped = if purge { tx.execute("DELETE FROM outbox WHERE to_id = ?1", [&ln.child])? } else { 0 };
        self.commit(tx)?;
        self.saved(ln, saved);
        Ok(Some(dropped))
    }

    pub(crate) fn save_ticket_close_jira<T>(
        &self,
        ln: &mut Link,
        purge: bool,
        jira: Option<(&crate::jira::JiraRef, &str)>,
        apply: impl FnOnce(&mut Link, &Link, Vec<Link>) -> T,
    ) -> Result<(T, usize)> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = Self::decode_links(Self::link_rows(&tx, "WHERE child = ?1", [&ln.child])?)?
            .pop()
            .filter(|l| !l.closed && l.parent == ln.parent && l.binding == ln.binding)
            .ok_or_else(|| anyhow::anyhow!("the ticket changed while it was closing; try again"))?;
        let children = if ln.identity.issue.is_none() {
            Self::decode_links(Self::link_rows(&tx, "WHERE parent = ?1", [&ln.child])?)?
        } else {
            Vec::new()
        };
        let result = apply(ln, &current, children);
        ln.close_order = tx.query_row(
            "INSERT INTO meta (key, value) VALUES ('ticket_close_order', 1)
             ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1
             RETURNING CAST(value AS INTEGER)",
            [],
            |r| r.get(0),
        )?;
        let saved = Self::save_link(&tx, ln)?.expect("ticket exists in this transaction");
        let dropped = if purge { tx.execute("DELETE FROM outbox WHERE to_id = ?1", [&ln.child])? } else { 0 };
        let mut flow_changed = false;
        if let Some((id, now)) = jira {
            Self::forget_jira_read_in_tx(&tx, &id.site, &id.key)?;
            flow_changed =
                Self::bump_jira_map_runs_in_tx(&tx, id, now, Some(&ln.child), ln.launch_id.as_deref(), false)? > 0;
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        self.saved(ln, saved);
        Ok((result, dropped))
    }

    /// Commit a thread close, message and wake together. Board closes use save_ticket_close.
    pub(crate) fn link_close(
        &self,
        ln: &Link,
        purge: bool,
        escalation: Option<&str>,
        body: &str,
        at: &str,
        text: impl FnOnce(&str) -> String,
    ) -> Result<LinkClose> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(saved) = Self::save_link(&tx, ln)? else { return Ok(LinkClose::Moved) };
        if saved.binding != ln.binding || saved.parent == crate::board::BOARD {
            return Ok(LinkClose::Moved);
        }
        let dropped = if purge { tx.execute("DELETE FROM outbox WHERE to_id = ?1", [&ln.child])? } else { 0 };
        Self::drop_escalation(&tx, &saved.parent, &ln.child, escalation)?;
        let kind = ln.closed_how.as_deref().context("missing close kind")?;
        let handle = Self::msg_insert(&tx, &ln.child, &saved.parent, kind, body, at)?;
        tx.execute(
            "INSERT INTO outbox (to_id, text, handle, queued) VALUES (?1, ?2, ?3, ?4)",
            params![saved.parent, text(&handle), handle, at],
        )?;
        self.commit(tx)?;
        let parent = self.saved(ln, saved);
        Ok(LinkClose::Queued { parent, handle, dropped })
    }

    pub fn link_set_issue_node(&self, child: &str, parent: &str, issue: &str, node: &str) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> =
            tx.query_row("SELECT data FROM links WHERE child = ?1", [child], |r| r.get(0)).optional()?;
        let Some(mut ln) = raw.map(|s| serde_json::from_str::<Link>(&s)).transpose()? else { return Ok(false) };
        let same = ln.identity.issue.as_deref().is_some_and(|i| i.eq_ignore_ascii_case(issue));
        if ln.closed || ln.parent != parent || ln.identity.issue_node.is_some() || !same {
            return Ok(false);
        }
        ln.identity.issue_node = Some(node.to_string());
        tx.execute("UPDATE links SET data = ?2 WHERE child = ?1", params![child, serde_json::to_string(&ln)?])?;
        self.commit(tx)?;
        Ok(true)
    }

    fn save_link(tx: &rusqlite::Transaction, ln: &Link) -> Result<Option<SavedLink>> {
        let ours = serde_json::to_string(ln)?;
        let theirs: Option<String> =
            tx.query_row("SELECT data FROM links WHERE child = ?1", [&ln.child], |r| r.get(0)).optional()?;
        let (data, merged) = match (ln.base.get(), theirs) {
            (Some(_), None) => return Ok(None),
            (Some(base), Some(theirs)) if base != theirs => (merge_fields(&base, &ours, &theirs)?, true),
            _ => (ours.clone(), false),
        };
        let row: Link = serde_json::from_str(&data)?;
        tx.execute(
            "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (child) DO UPDATE SET parent = excluded.parent, closed = excluded.closed, data = excluded.data",
            params![row.child, row.parent, row.closed as i64, data],
        )?;
        Ok(Some(SavedLink { ours, merged, parent: row.parent, binding: row.binding }))
    }

    fn saved(&self, ln: &Link, saved: SavedLink) -> String {
        ln.base.set(saved.ours);
        if saved.merged
            && let Some(reach) = self.reach.get()
        {
            reach.hit(crate::reach::ReachPoint::LinkSaveMerged);
        }
        saved.parent
    }

    pub fn link_stop_waiting(&self, child: &str, waits: impl FnOnce(&LinkPr) -> bool) -> Result<bool> {
        self.link_edit(child, |ln| {
            let Some(p) = ln.pr.as_mut().filter(|p| p.waiting && waits(p)) else { return false };
            p.stop_waiting();
            true
        })
    }

    pub fn link_edit(&self, child: &str, edit: impl FnOnce(&mut Link) -> bool) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> =
            tx.query_row("SELECT data FROM links WHERE child = ?1", [child], |r| r.get(0)).optional()?;
        let Some(mut ln) = raw.map(|s| serde_json::from_str::<Link>(&s)).transpose()? else { return Ok(false) };
        if !edit(&mut ln) {
            return Ok(false);
        }
        tx.execute("UPDATE links SET data = ?2 WHERE child = ?1", params![child, serde_json::to_string(&ln)?])?;
        self.commit(tx)?;
        Ok(true)
    }

    pub fn link_bind(
        &self,
        child: &str,
        clear_pending: bool,
        build: impl FnOnce(Option<Link>) -> Bind,
    ) -> Result<Bind> {
        self.link_bind_launched(child, clear_pending, None, None, |current, _| build(current))
    }

    pub fn link_bind_launched(
        &self,
        child: &str,
        clear_pending: bool,
        launch_id: Option<&str>,
        launched_by: Option<&str>,
        build: impl FnOnce(Option<Link>, Option<&Pending>) -> Bind,
    ) -> Result<Bind> {
        self.link_bind_launched_jira(child, clear_pending, None, launch_id, launched_by, |_| None, build)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn link_bind_launched_jira(
        &self,
        child: &str,
        clear_pending: bool,
        pending_label: Option<&str>,
        launch_id: Option<&str>,
        launched_by: Option<&str>,
        jira_of: impl FnOnce(&Link) -> Option<(crate::jira::JiraRef, String)>,
        build: impl FnOnce(Option<Link>, Option<&Pending>) -> Bind,
    ) -> Result<Bind> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> =
            tx.query_row("SELECT data FROM links WHERE child = ?1", [child], |r| r.get(0)).optional()?;
        let current: Option<Link> = raw.map(|s| serde_json::from_str(&s)).transpose()?;
        let mut st = tx.prepare(
            "SELECT data FROM pending WHERE
                (parent = ?1 AND json_extract(data, '$.thread') = ?2)
                OR ((json_extract(data, '$.modelOverrides') IS NOT NULL
                     OR (?1 IS NULL AND json_extract(data, '$.workerParentBinding') IS NOT NULL))
                    AND (json_extract(data, '$.thread') = ?2 OR json_extract(data, '$.launchId') = ?3))
             ORDER BY rowid LIMIT 2",
        )?;
        let mut rows = st.query_map(params![launched_by, child, launch_id], |r| r.get::<_, String>(0))?;
        let launch = rows.next().transpose()?.map(|s| serde_json::from_str::<Pending>(&s)).transpose()?;
        if rows.next().transpose()?.is_some() {
            bail!("wf.join: the launch ID and thread identify different pending launches");
        }
        drop(rows);
        drop(st);
        if let Some(p) = launch.as_ref().filter(|_| launched_by.is_none())
            && (!clear_pending || p.launch_id.as_deref() != launch_id)
        {
            bail!("wf.join: the label or launch ID does not match the pending launch of {}", p.label);
        }
        let prior = current.as_ref().map(|c| (c.parent.clone(), c.opened_seq));
        let old_binding = current.as_ref().map(|c| c.binding);
        let old_epoch = current.as_ref().map(|c| c.epoch);
        let mut bind = build(current, launch.as_ref());
        let new_task = matches!(bind, Bind::NewTask(_));
        let mut flow_changed = false;
        if let Bind::Saved(ln) | Bind::NewTask(ln) = &mut bind {
            if clear_pending && let Some(id) = launch_id {
                let retire_lbl = pending_label.unwrap_or(&ln.label);
                let row: Option<Pending> = tx
                    .query_row(
                        "SELECT data FROM pending WHERE parent = ?1 AND label = ?2",
                        params![ln.parent, retire_lbl],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                    .map(|s| serde_json::from_str(&s))
                    .transpose()?;
                if let Some(p) = row.as_ref() {
                    if p.launch_id.as_deref() != Some(id) {
                        bail!("wf.join: the launch ID does not match the pending launch of {}", p.label);
                    }
                    if p.thread.as_deref().is_some_and(|t| t != child) {
                        bail!("wf.join: the launch ID belongs to another thread, not {child}");
                    }
                }
            }
            ln.opened_seq = match prior {
                Some((parent, kept)) if parent == ln.parent => kept,
                _ => Some(tx.query_row(
                    "SELECT coalesce(max(seq), 0) FROM messages WHERE from_id = ?1",
                    [&ln.child],
                    |r| r.get(0),
                )?),
            };
            if ln.role == "worker" {
                ln.parent_binding = tx
                    .query_row(
                        "SELECT coalesce(json_extract(data, '$.binding'), 0) FROM links WHERE child = ?1 AND closed = 0",
                        [&ln.parent],
                        |r| r.get(0),
                    )
                    .optional()?;
            }
            ln.epoch = match old_epoch {
                Some(e) if e != 0 => e,
                _ => next_epoch(&tx)?,
            };
            if old_epoch == Some(0) {
                tx.execute(
                    "UPDATE outbox SET to_epoch = ?2 WHERE to_id = ?1 AND to_epoch IS NOT NULL",
                    params![ln.child, ln.epoch],
                )?;
            }
            tx.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (child) DO UPDATE SET parent = excluded.parent, closed = excluded.closed, data = excluded.data",
                params![ln.child, ln.parent, ln.closed as i64, serde_json::to_string(ln)?],
            )?;
            if new_task && let Some(old) = old_binding {
                tx.execute(
                    "UPDATE outbox SET to_binding = ?2
                     WHERE to_id = ?1 AND to_binding IS NULL AND target_binding IS NULL AND target_map IS NULL",
                    params![ln.child, old],
                )?;
                tx.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                    params![task_binding_key(&ln.child), ln.binding.to_string()],
                )?;
            }
            tx.execute(
                "INSERT INTO nodes (thread, role, at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (thread) DO UPDATE SET role = excluded.role, at = excluded.at",
                params![ln.child, ln.role, ln.last_up],
            )?;
            if let Some(p) = &launch {
                retire_pending(&tx, &p.parent, &p.label, ln, launch_id)?;
            } else if clear_pending {
                retire_pending(&tx, &ln.parent, pending_label.unwrap_or(&ln.label), ln, launch_id)?;
            }
            if ln.parent == crate::board::BOARD
                && !ln.closed
                && let Some((id, now)) = jira_of(ln)
            {
                flow_changed =
                    Self::bump_jira_map_runs_in_tx(&tx, &id, &now, Some(&ln.child), ln.launch_id.as_deref(), true)? > 0;
            }
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(bind)
    }

    pub(crate) fn pending_put_map_guard(
        &self,
        row: &Pending,
        guard: &MapLaunchGuard,
        now: &str,
        matches_child: impl Fn(&str) -> bool,
    ) -> Result<MapReserve> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let pending_rows: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM pending WHERE parent = ?1")?;
            st.query_map([&row.parent], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for raw in pending_rows {
            let existing: Pending = serde_json::from_str(&raw)?;
            if existing.label == row.label {
                return Ok(MapReserve::Stale(format!("{} is already launching on the board", row.label)));
            }
            if matches_child(existing.identity.issue.as_deref().unwrap_or(&existing.label)) {
                return Ok(MapReserve::Stale(format!(
                    "{} already has a launching ticket on the board",
                    guard.child_key
                )));
            }
        }
        let open_links: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM links WHERE parent = ?1 AND closed = 0")?;
            st.query_map([&row.parent], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for raw in open_links {
            let existing: Link = serde_json::from_str(&raw)?;
            if matches_child(existing.identity.issue.as_deref().unwrap_or(&existing.label)) {
                return Ok(MapReserve::Stale(format!("{} already has an open ticket on the board", guard.child_key)));
            }
        }
        let wanted = crate::jira::JiraRef { site: guard.child_site.clone(), key: guard.child_key.clone() };
        let other_runs: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs WHERE seq != ?1")?;
            st.query_map([guard.run_seq], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (other_seq, other_raw) in other_runs {
            if let Ok(mut other) = serde_json::from_str::<crate::flow_run::FlowRun>(&other_raw) {
                other.seq = other_seq;
                if other.jira.iter().any(|m| m.id() == wanted && (other.holds() || m.intent.is_some())) {
                    return Ok(MapReserve::Stale(format!(
                        "{} is already held or has an unresolved launch intent in {}",
                        guard.child_key,
                        other.id()
                    )));
                }
            }
        }
        let run_raw: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [guard.run_seq], |r| r.get(0)).optional()?;
        let Some(run_raw) = run_raw else {
            return Ok(MapReserve::Stale(format!("flow run run-{} is gone", guard.run_seq)));
        };
        let mut run: crate::flow_run::FlowRun = serde_json::from_str(&run_raw)?;
        run.seq = guard.run_seq;
        if run.state != crate::flow_run::RunState::Active || run.control_epoch != guard.control_epoch {
            return Ok(MapReserve::Stale(format!("flow run {} changed before launch", run.id())));
        }
        if let Some(why) = Self::check_map_refresh_usable_in_tx(&tx, guard, true, true)? {
            return Ok(MapReserve::Stale(why));
        }
        let Some(member) = run.jira.iter_mut().find(|m| m.id() == wanted) else {
            return Ok(MapReserve::Stale(format!("{} is no longer in flow run {}", guard.child_key, run.id())));
        };
        if member.intent.is_some() || member.launched || member.dropped || member.failed.is_some() {
            return Ok(MapReserve::Stale(format!(
                "{} is already held or failed in flow run {}",
                guard.child_key,
                run.id()
            )));
        }
        member.intent = Some(crate::map_run::MapIntent {
            launch_id: guard.intent_launch_id.clone(),
            client_request_id: row.launch.client_request_id.clone().unwrap_or_default(),
            at: row.at.clone(),
            project: row.project.clone(),
            label: Some(row.label.clone()),
            control_epoch: Some(guard.control_epoch),
            dispatched: false,
            launch_namespace: None,
            expected_thread: None,
        });
        member.failed = None;
        run.touch(now.to_string());
        tx.execute(
            "INSERT INTO pending (parent, label, data) VALUES (?1, ?2, ?3)",
            params![row.parent, row.label, serde_json::to_string(row)?],
        )?;
        tx.execute(
            "UPDATE flow_runs SET data = ?2 WHERE seq = ?1",
            params![guard.run_seq, serde_json::to_string(&run)?],
        )?;
        tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
        self.commit(tx)?;
        self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(MapReserve::Reserved)
    }

    pub(crate) fn check_map_refresh_usable_in_tx(
        tx: &rusqlite::Transaction,
        guard: &MapLaunchGuard,
        require_exact_gen: bool,
        refuse_held: bool,
    ) -> Result<Option<String>> {
        let Some(gen_id) = guard.refresh_generation else {
            return Ok(None);
        };
        let raw: Option<String> = tx
            .query_row("SELECT data FROM map_refresh WHERE run_seq = ?1", [guard.run_seq], |r| r.get(0))
            .optional()?;
        let Some(raw) = raw else {
            return Ok(Some(format!("flow run run-{}'s map refresh was cleared before launch", guard.run_seq)));
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            return Ok(Some(format!("flow run run-{}'s map refresh is unreadable", guard.run_seq)));
        };
        if v["controlEpoch"].as_u64() != Some(guard.control_epoch) {
            return Ok(Some(format!("flow run run-{}'s map refresh epoch changed before launch", guard.run_seq)));
        }
        if !saved_graph_plannable(&v) {
            return Ok(Some(format!(
                "flow run run-{}'s map refresh failed and cleared its graph before launch",
                guard.run_seq
            )));
        }
        if require_exact_gen && v["generation"].as_u64() != Some(gen_id) {
            return Ok(Some(format!("flow run run-{}'s map refresh was superseded before launch", guard.run_seq)));
        }
        let holding = |field: &Value| field.as_array().is_some_and(|b| !b.is_empty());
        if refuse_held && (holding(&v["held"]) || holding(&v["graph"]["blind"])) {
            return Ok(Some(format!(
                "flow run run-{}'s map holds new launches until Jira reads every issue in full",
                guard.run_seq
            )));
        }
        Ok(None)
    }

    pub(crate) fn pending_bind_thread(&self, p: &Pending, jira: Option<(&crate::jira::JiraRef, &str)>) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(thread) = p.thread.as_deref() else {
            return Ok(false);
        };
        let existing_raw: Option<String> = tx
            .query_row("SELECT data FROM pending WHERE parent = ?1 AND label = ?2", params![p.parent, p.label], |r| {
                r.get(0)
            })
            .optional()?;
        let link_raw: Option<String> =
            tx.query_row("SELECT data FROM links WHERE child = ?1", [thread], |r| r.get(0)).optional()?;
        let existing_link: Option<Link> = link_raw.map(|s| serde_json::from_str(&s)).transpose()?;
        let Some(existing) = existing_raw.map(|s| serde_json::from_str::<Pending>(&s)).transpose()? else {
            // Pending row was retired; succeed without resurrecting it only if the same launch already joined.
            let same_joined = existing_link.as_ref().is_some_and(|l| {
                l.parent == p.parent && p.launch_id.is_some() && l.launch_id.as_deref() == p.launch_id.as_deref()
            });
            if !same_joined {
                return Ok(false);
            }
            let mut flow_changed = false;
            if let Some((id, now)) = jira {
                flow_changed =
                    Self::bump_jira_map_runs_in_tx(&tx, id, now, Some(thread), p.launch_id.as_deref(), true)? > 0;
            }
            self.commit(tx)?;
            if flow_changed {
                self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            return Ok(true);
        };
        if existing.launch_id != p.launch_id
            || existing.launch.client_request_id != p.launch.client_request_id
            || (existing.thread.is_some() && existing.thread.as_deref() != Some(thread))
        {
            return Ok(false);
        }
        let other_bound: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM pending WHERE parent = ?1 AND label != ?2")?;
            st.query_map(params![p.parent, p.label], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for raw in other_bound {
            if let Ok(other) = serde_json::from_str::<Pending>(&raw)
                && other.thread.as_deref() == Some(thread)
            {
                return Ok(false);
            }
        }
        if let Some(ln) = existing_link.as_ref() {
            let same =
                ln.parent == p.parent && (p.launch_id.is_some() && ln.launch_id == p.launch_id || ln.label == p.label);
            if !same {
                return Ok(false);
            }
            // Thread already joined between bind precheck and commit; retire pending instead of resurrecting it.
            tx.execute("DELETE FROM pending WHERE parent = ?1 AND label = ?2", params![p.parent, p.label])?;
        } else {
            tx.execute(
                "UPDATE pending SET data = ?3 WHERE parent = ?1 AND label = ?2",
                params![p.parent, p.label, serde_json::to_string(p)?],
            )?;
        }
        let mut flow_changed = false;
        if let Some((id, now)) = jira {
            flow_changed =
                Self::bump_jira_map_runs_in_tx(&tx, id, now, Some(thread), p.launch_id.as_deref(), true)? > 0;
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(true)
    }

    pub fn pending_put(&self, p: &Pending) -> Result<()> {
        let data = serde_json::to_string(p)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO pending (parent, label, data) VALUES (?1, ?2, ?3)
                 ON CONFLICT (parent, label) DO UPDATE SET data = excluded.data",
                params![p.parent, p.label, data],
            )
        })?;
        Ok(())
    }

    pub(crate) fn pending_restore_orphan(
        &self,
        run_seq: i64,
        child: &crate::jira::JiraRef,
        intent_launch_id: &str,
        mut row: Pending,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let run_raw: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [run_seq], |r| r.get(0)).optional()?;
        let Some(run_raw) = run_raw else {
            return Ok(false);
        };
        let run: crate::flow_run::FlowRun = serde_json::from_str(&run_raw)?;
        let still_held = run
            .jira
            .iter()
            .any(|m| m.id() == *child && m.intent.as_ref().is_some_and(|i| i.launch_id == intent_launch_id));
        if !still_held {
            return Ok(false);
        }
        if let Some(thread) = row.thread.as_deref() {
            let linked: Option<i64> =
                tx.query_row("SELECT 1 FROM links WHERE child = ?1", [thread], |r| r.get(0)).optional()?;
            if linked.is_some() {
                return Ok(false);
            }
        }
        let all_raw: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM pending WHERE parent = ?1")?;
            st.query_map([crate::board::BOARD], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let mut taken = std::collections::HashSet::new();
        for raw in all_raw {
            let existing: Pending = serde_json::from_str(&raw)?;
            if (row.thread.is_some() && existing.thread == row.thread)
                || (row.launch_id.is_some() && existing.launch_id == row.launch_id)
            {
                return Ok(false);
            }
            taken.insert(existing.label);
        }
        let open_labels: Vec<Option<String>> = {
            let mut st =
                tx.prepare("SELECT json_extract(data, '$.label') FROM links WHERE parent = ?1 AND closed = 0")?;
            st.query_map([crate::board::BOARD], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        taken.extend(open_labels.into_iter().flatten());
        let wanted = row.label.clone();
        if taken.contains(&wanted) {
            row.label = (2..).map(|n| format!("{wanted} ({n})")).find(|l| !taken.contains(l)).unwrap_or(wanted);
        }
        tx.execute(
            "INSERT INTO pending (parent, label, data) VALUES (?1, ?2, ?3)",
            params![crate::board::BOARD, row.label, serde_json::to_string(&row)?],
        )?;
        self.commit(tx)?;
        Ok(true)
    }

    pub(crate) fn pending_mark_dispatching(
        &self,
        label: &str,
        expected_launch_id: &str,
        build: impl FnOnce(&mut Pending) -> Result<bool>,
    ) -> Result<MarkDispatching> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> = tx
            .query_row(
                "SELECT data FROM pending WHERE parent = ?1 AND label = ?2",
                params![crate::board::BOARD, label],
                |r| r.get(0),
            )
            .optional()?;
        let Some(mut p) = raw.map(|s| serde_json::from_str::<Pending>(&s)).transpose()? else {
            return Ok(MarkDispatching::Gone);
        };
        if p.launch_id.as_deref() != Some(expected_launch_id)
            || p.launch.stage != Some(LaunchStage::Preparing)
            || p.thread.is_some()
        {
            return Ok(MarkDispatching::Gone);
        }
        if let Some(guard) = p.launch.map_run.as_ref() {
            let run_raw: Option<String> =
                tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [guard.run_seq], |r| r.get(0)).optional()?;
            let Some(run_raw) = run_raw else {
                return Ok(MarkDispatching::MapMoved(format!("flow run run-{} is gone", guard.run_seq)));
            };
            let mut run: crate::flow_run::FlowRun = serde_json::from_str(&run_raw)?;
            run.seq = guard.run_seq;
            if run.state != crate::flow_run::RunState::Active || run.control_epoch != guard.control_epoch {
                return Ok(MarkDispatching::MapMoved(format!(
                    "flow run {} was paused, cancelled, or changed before launch",
                    run.id()
                )));
            }
            if let Some(why) = Self::check_map_refresh_usable_in_tx(&tx, guard, true, true)? {
                return Ok(MarkDispatching::MapMoved(why));
            }
            let wanted = crate::jira::JiraRef { site: guard.child_site.clone(), key: guard.child_key.clone() };
            let Some(member) = run.jira.iter().find(|m| m.id() == wanted) else {
                return Ok(MarkDispatching::MapMoved(format!(
                    "{} is no longer in flow run {}",
                    guard.child_key,
                    run.id()
                )));
            };
            if !member.intent.as_ref().is_some_and(|i| i.launch_id == guard.intent_launch_id) {
                return Ok(MarkDispatching::MapMoved(format!(
                    "{}'s launch intent changed before launch",
                    guard.child_key
                )));
            }
        }
        if !build(&mut p)? {
            return Ok(MarkDispatching::Updated);
        }
        tx.execute(
            "UPDATE pending SET data = ?3 WHERE parent = ?1 AND label = ?2",
            params![crate::board::BOARD, label, serde_json::to_string(&p)?],
        )?;
        self.commit(tx)?;
        Ok(MarkDispatching::Updated)
    }

    pub(crate) fn pending_launch_target(
        &self,
        label: &str,
        request: &str,
        namespace: Option<&str>,
        expected: Option<&str>,
        prev_target: Option<(Option<&str>, Option<&str>)>,
        now: &str,
    ) -> Result<LaunchTargetCommit> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> = tx
            .query_row(
                "SELECT data FROM pending WHERE parent = ?1 AND label = ?2",
                params![crate::board::BOARD, label],
                |r| r.get(0),
            )
            .optional()?;
        let Some(mut p) = raw.map(|s| serde_json::from_str::<Pending>(&s)).transpose()? else {
            return Ok(LaunchTargetCommit::Gone);
        };
        if p.launch.client_request_id.as_deref() != Some(request)
            || p.launch.stage != Some(LaunchStage::Dispatching)
            || p.thread.is_some()
        {
            return Ok(LaunchTargetCommit::Gone);
        }
        let reauth_retry = match prev_target {
            None => {
                if !p.launch.awaiting_post {
                    return Ok(LaunchTargetCommit::Gone);
                }
                false
            }
            Some((prev_ns, prev_exp)) => {
                if p.launch.awaiting_post
                    || p.launch.launch_namespace.as_deref() != prev_ns
                    || p.launch.expected_thread.as_deref() != prev_exp
                {
                    return Ok(LaunchTargetCommit::Gone);
                }
                namespace.is_some() && prev_ns.is_some() && namespace != prev_ns
            }
        };
        let mut flow_changed = false;
        if let Some(guard) = p.launch.map_run.as_ref() {
            let run_raw: Option<String> =
                tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [guard.run_seq], |r| r.get(0)).optional()?;
            let mut refusal: Option<String> = None;
            let mut parsed_run: Option<crate::flow_run::FlowRun> = None;
            match run_raw {
                None => refusal = Some(format!("flow run run-{} is gone", guard.run_seq)),
                Some(run_raw) => {
                    let mut run: crate::flow_run::FlowRun = serde_json::from_str(&run_raw)?;
                    run.seq = guard.run_seq;
                    let wanted = crate::jira::JiraRef { site: guard.child_site.clone(), key: guard.child_key.clone() };
                    if run.state != crate::flow_run::RunState::Active || run.control_epoch != guard.control_epoch {
                        refusal =
                            Some(format!("flow run {} was paused, cancelled, or changed before launch", run.id()));
                    } else if let Some(why) =
                        Self::check_map_refresh_usable_in_tx(&tx, guard, prev_target.is_none(), false)?
                    {
                        refusal = Some(why);
                    } else if let Some(m) = run.jira.iter().find(|m| m.id() == wanted) {
                        if !m.intent.as_ref().is_some_and(|i| i.launch_id == guard.intent_launch_id) {
                            refusal = Some(format!("{}'s launch intent changed before launch", guard.child_key));
                        }
                    } else {
                        refusal = Some(format!("{} is no longer in flow run {}", guard.child_key, run.id()));
                    }
                    if refusal.is_some() {
                        if reauth_retry
                            && let Some(m) = run.jira.iter_mut().find(|m| m.id() == wanted)
                            && let Some(intent) = m.intent.as_mut().filter(|i| i.launch_id == guard.intent_launch_id)
                        {
                            // Previous POST got HTTP 401 before T3 executed it, so roll back awaiting_post
                            // to let the caller refund this unsent reservation cleanly.
                            intent.dispatched = false;
                            intent.launch_namespace = None;
                            intent.expected_thread = None;
                            run.touch(now.to_string());
                            tx.execute(
                                "UPDATE flow_runs SET data = ?2 WHERE seq = ?1",
                                params![guard.run_seq, serde_json::to_string(&run)?],
                            )?;
                            tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
                            flow_changed = true;
                        }
                    } else {
                        parsed_run = Some(run);
                    }
                }
            }
            if let Some(why) = refusal {
                if reauth_retry {
                    p.launch.awaiting_post = true;
                    p.launch.launch_namespace = None;
                    p.launch.expected_thread = None;
                    tx.execute(
                        "UPDATE pending SET data = ?3 WHERE parent = ?1 AND label = ?2",
                        params![crate::board::BOARD, label, serde_json::to_string(&p)?],
                    )?;
                    self.commit(tx)?;
                    if flow_changed {
                        self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                return Ok(LaunchTargetCommit::Refused(why));
            }
            if let Some(mut run) = parsed_run {
                let wanted = crate::jira::JiraRef { site: guard.child_site.clone(), key: guard.child_key.clone() };
                if let Some(member) = run.jira.iter_mut().find(|m| m.id() == wanted)
                    && let Some(intent) = member.intent.as_mut().filter(|i| i.launch_id == guard.intent_launch_id)
                {
                    intent.dispatched = true;
                    intent.launch_namespace = namespace.map(String::from);
                    intent.expected_thread = expected.map(String::from);
                    run.touch(now.to_string());
                    tx.execute(
                        "UPDATE flow_runs SET data = ?2 WHERE seq = ?1",
                        params![guard.run_seq, serde_json::to_string(&run)?],
                    )?;
                    tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
                    flow_changed = true;
                }
            }
        }
        p.launch.launch_namespace = namespace.map(String::from);
        p.launch.expected_thread = expected.map(String::from);
        p.launch.awaiting_post = false;
        tx.execute(
            "UPDATE pending SET data = ?3 WHERE parent = ?1 AND label = ?2",
            params![crate::board::BOARD, label, serde_json::to_string(&p)?],
        )?;
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(LaunchTargetCommit::Ready)
    }

    pub fn pending_mark_nudged(&self, parent: &str, label: &str, at: &str) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute(
                "UPDATE pending SET data = json_set(data, '$.nudged', ?3) WHERE parent = ?1 AND label = ?2",
                params![parent, label, at],
            )
        })? > 0)
    }

    pub fn pending_mark_reported(&self, parent: &str, label: &str) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute(
                "UPDATE pending SET data = json_set(data, '$.reported', json('true')) WHERE parent = ?1 AND label = ?2",
                params![parent, label],
            )
        })? > 0)
    }

    pub fn pending_exists(&self, parent: &str, label: &str) -> Result<bool> {
        Ok(self
            .with(|c| {
                c.query_row(
                    "SELECT 1 FROM pending WHERE parent = ?1 AND label = ?2",
                    params![parent, label],
                    |_| Ok(()),
                )
                .optional()
            })?
            .is_some())
    }

    pub fn pending_remove(&self, parent: &str, label: &str) -> Result<bool> {
        self.pending_remove_with_report(parent, label, None)
    }

    pub fn pending_remove_with_report(&self, parent: &str, label: &str, restore_seq: Option<i64>) -> Result<bool> {
        self.pending_remove_matched(parent, label, restore_seq, PendingExpect::default(), |_| None, None)
    }

    pub(crate) fn pending_remove_matched(
        &self,
        parent: &str,
        label: &str,
        restore_seq: Option<i64>,
        expect: PendingExpect<'_>,
        jira_of: impl FnOnce(&Pending) -> Option<(crate::jira::JiraRef, String)>,
        now: Option<&str>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let existing: Option<Pending> = tx
            .query_row("SELECT data FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .map(|s| serde_json::from_str(&s))
            .transpose()?;
        let Some(p) = existing else {
            return Ok(false);
        };
        if let Some(lid) = expect.launch_id
            && p.launch_id.as_deref() != Some(lid)
        {
            return Ok(false);
        }
        if let Some(stage) = expect.stage
            && p.launch.stage != Some(stage)
        {
            return Ok(false);
        }
        if let Some(thread) = expect.thread
            && p.thread.as_deref() != thread
        {
            return Ok(false);
        }
        let deleted = tx.execute("DELETE FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label])? > 0;
        let mut flow_changed = false;
        if deleted {
            retire_report_archive(&tx, &p)?;
            if let Some(seq) = restore_seq {
                let _ = return_launched_seq_in(&tx, seq)?;
            }
            let jira = jira_of(&p);
            if let Some((id, ts)) = jira.as_ref() {
                Self::forget_jira_read_in_tx(&tx, &id.site, &id.key)?;
                flow_changed |=
                    Self::bump_jira_map_runs_in_tx(&tx, id, ts, p.thread.as_deref(), p.launch_id.as_deref(), false)?
                        > 0;
            }
            if p.thread.is_none()
                && let Some(guard) = p.launch.map_run.as_ref()
            {
                let ts = now.or_else(|| jira.as_ref().map(|(_, t)| t.as_str())).unwrap_or(&p.at);
                flow_changed |= Self::clear_map_intent_in_tx(&tx, guard, None, ts)?;
            }
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(deleted)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pending_fail_board(
        &self,
        label: &str,
        launch_id: Option<&str>,
        thread: &str,
        resolve_note: &str,
        now: &str,
        github_restore: Option<(&str, Option<&str>)>,
        jira_of: impl FnOnce(&Pending) -> Option<(crate::jira::JiraRef, String)>,
        build_report: impl FnOnce(&Pending, Option<&str>) -> (String, String, Value),
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let existing: Option<Pending> = tx
            .query_row(
                "SELECT data FROM pending WHERE parent = ?1 AND label = ?2",
                params![crate::board::BOARD, label],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|s| serde_json::from_str(&s))
            .transpose()?;
        let Some(p) = existing else {
            return Ok(false);
        };
        if let Some(lid) = launch_id
            && p.launch_id.as_deref() != Some(lid)
        {
            return Ok(false);
        }
        if p.thread.as_deref() != Some(thread) {
            return Ok(false);
        }
        tx.execute("DELETE FROM pending WHERE parent = ?1 AND label = ?2", params![crate::board::BOARD, label])?;
        retire_report_archive(&tx, &p)?;
        tx.execute(
            "UPDATE waiting SET resolved_at = ?3, note = ?4
             WHERE owner = ?1 AND resolved_at IS NULL AND json_extract(data, '$.ticket') = ?2",
            params![crate::board::BOARD, thread, now, resolve_note],
        )?;
        let (idx, card_id) = Self::waiting_slot(&tx, crate::board::BOARD)?;
        let restored = if let Some((gh_key, node)) = github_restore {
            let same_github = |other_issue: Option<&str>, other_node: Option<&str>| -> bool {
                let same_slug = other_issue.is_some_and(|s| s.eq_ignore_ascii_case(gh_key));
                let same_node = node.is_some() && other_node == node;
                let different_node = node.zip(other_node).is_some_and(|(a, b)| a != b);
                (same_slug || same_node) && !different_node
            };
            let held_link: bool = {
                let rows = Self::link_rows(&tx, "WHERE parent = ?1 AND closed = 0", [crate::board::BOARD])?;
                Self::decode_links(rows)?
                    .iter()
                    .any(|l| same_github(l.identity.issue.as_deref(), l.identity.issue_node.as_deref()))
            };
            let held_pending: bool = if held_link {
                true
            } else {
                let mut st = tx.prepare("SELECT data FROM pending WHERE parent = ?1")?;
                let raws: Vec<String> =
                    st.query_map([crate::board::BOARD], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                raws.into_iter()
                    .filter_map(|s| serde_json::from_str::<Pending>(&s).ok())
                    .any(|other| same_github(other.identity.issue.as_deref(), other.identity.issue_node.as_deref()))
            };
            if held_pending {
                None
            } else {
                let seq = match p.launch.new_issue_seq {
                    Some(seq) => return_launched_seq_in(&tx, seq)?.map(|(s, _)| s),
                    None => restore_launched_in(&tx, gh_key, node, ReportMatch::Launch)?,
                };
                seq.map(|s| format!("n{s}"))
            }
        } else {
            None
        };
        let (text, card_text, mut card_data) = build_report(&p, restored.as_deref());
        let handle = Self::msg_insert(&tx, crate::wf::WATCHER, crate::board::BOARD, "report", &text, now)?;
        card_data["handle"] = Value::String(handle);
        let item = WaitingItem {
            id: card_id,
            text: card_text,
            from: Some(p.label.clone()),
            link: p.link.clone(),
            at: now.to_string(),
        };
        Self::insert_waiting(&tx, crate::board::BOARD, &item, Some(&card_data))?;
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![format!("waiting_cursor:{}", crate::board::BOARD), idx.to_string()],
        )?;
        let mut flow_changed = false;
        let jira = jira_of(&p);
        if let Some((id, ts)) = jira.as_ref() {
            Self::forget_jira_read_in_tx(&tx, &id.site, &id.key)?;
            flow_changed |=
                Self::bump_jira_map_runs_in_tx(&tx, id, ts, p.thread.as_deref(), p.launch_id.as_deref(), false)? > 0;
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(true)
    }

    pub(crate) fn adopt_launch_jira(
        &self,
        ln: &Link,
        request_id: Option<&str>,
        jira: Option<(&crate::jira::JiraRef, &str)>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.execute(
            "DELETE FROM pending WHERE parent = ?1 AND label = ?2 AND json_extract(data, '$.clientRequestId') IS ?3",
            params![ln.parent, ln.label, request_id],
        )? == 0
        {
            return Ok(false);
        }
        let Some(saved) = Self::save_link(&tx, ln)? else { return Ok(false) };
        if saved.parent != ln.parent || saved.binding != ln.binding {
            return Ok(false);
        }
        let mut flow_changed = false;
        if let Some((id, now)) = jira
            && ln.parent == crate::board::BOARD
            && !ln.closed
        {
            flow_changed =
                Self::bump_jira_map_runs_in_tx(&tx, id, now, Some(&ln.child), ln.launch_id.as_deref(), true)? > 0;
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        self.saved(ln, saved);
        Ok(true)
    }

    pub fn pending_refund(&self, parent: &str, label: &str, request_id: Option<&str>) -> Result<bool> {
        self.pending_refund_with_report(parent, label, request_id, None)
    }

    pub fn pending_refund_with_report(
        &self,
        parent: &str,
        label: &str,
        request_id: Option<&str>,
        restore_seq: Option<i64>,
    ) -> Result<bool> {
        self.pending_refund_with_map(parent, label, request_id, restore_seq, None, false, None, "")
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pending_refund_with_map(
        &self,
        parent: &str,
        label: &str,
        request_id: Option<&str>,
        restore_seq: Option<i64>,
        map_failed: Option<&str>,
        require_unsent: bool,
        expected_target: Option<(Option<&str>, Option<&str>)>,
        now: &str,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> = tx
            .query_row("SELECT data FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(row) = raw.map(|s| serde_json::from_str::<Pending>(&s)).transpose()? else { return Ok(false) };
        if row.launch.client_request_id.as_deref() != request_id {
            return Ok(false);
        }
        if row.thread.is_some()
            || (require_unsent && row.launch.stage == Some(LaunchStage::Dispatching) && !row.launch.awaiting_post)
        {
            return Ok(false);
        }
        if let Some((exp_ns, exp_thread)) = expected_target
            && (row.launch.awaiting_post
                || row.launch.launch_namespace.as_deref() != exp_ns
                || row.launch.expected_thread.as_deref() != exp_thread)
        {
            return Ok(false);
        }
        if let Some(h) = &row.launch.pick {
            rollback_pick(&tx, h.seq, &h.pool, &h.debit)?;
        }
        tx.execute("DELETE FROM pending WHERE parent = ?1 AND label = ?2", params![parent, label])?;
        if let Some(seq) = restore_seq {
            let _ = return_launched_seq_in(&tx, seq)?;
        }
        let mut flow_changed = false;
        if let Some(guard) = row.launch.map_run.as_ref() {
            let ts = if now.is_empty() { &row.at } else { now };
            flow_changed = Self::clear_map_intent_in_tx(&tx, guard, map_failed, ts)?;
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(true)
    }

    pub fn pending_drop(&self, board: &str, seen: &Pending, note: &str, at: &str) -> Result<Option<DroppedLaunch>> {
        self.pending_drop_jira(board, seen, note, at, None)
    }

    pub(crate) fn pending_drop_jira(
        &self,
        board: &str,
        seen: &Pending,
        note: &str,
        at: &str,
        jira: Option<&crate::jira::JiraRef>,
    ) -> Result<Option<DroppedLaunch>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let dropped = drop_pending_in(&tx, board, seen, note, at)?;
        let mut flow_changed = false;
        if let Some(d) = dropped.as_ref() {
            if let Some(id) = jira {
                Self::forget_jira_read_in_tx(&tx, &id.site, &id.key)?;
                flow_changed |= Self::bump_jira_map_runs_in_tx(
                    &tx,
                    id,
                    at,
                    d.pending.thread.as_deref(),
                    d.pending.launch_id.as_deref(),
                    false,
                )? > 0;
            }
            if d.pending.thread.is_none()
                && let Some(guard) = d.pending.launch.map_run.as_ref()
            {
                flow_changed |= Self::clear_map_intent_in_tx(&tx, guard, None, at)?;
            }
            self.commit(tx)?;
            if flow_changed {
                self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
        Ok(dropped)
    }

    pub fn pending_swap(
        &self,
        board: &str,
        seen: &Pending,
        new: &Pending,
        note: &str,
        at: &str,
    ) -> Result<Option<DroppedLaunch>> {
        self.pending_swap_jira(board, seen, new, note, at, None)
    }

    pub(crate) fn pending_swap_jira(
        &self,
        board: &str,
        seen: &Pending,
        new: &Pending,
        note: &str,
        at: &str,
        jira: Option<&crate::jira::JiraRef>,
    ) -> Result<Option<DroppedLaunch>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(dropped) = drop_pending_in(&tx, board, seen, note, at)? else { return Ok(None) };
        tx.execute(
            "INSERT INTO pending (parent, label, data) VALUES (?1, ?2, ?3)",
            params![new.parent, new.label, serde_json::to_string(new)?],
        )?;
        let mut flow_changed = false;
        if let Some(id) = jira {
            Self::forget_jira_read_in_tx(&tx, &id.site, &id.key)?;
            flow_changed |= Self::bump_jira_map_runs_in_tx(
                &tx,
                id,
                at,
                dropped.pending.thread.as_deref(),
                dropped.pending.launch_id.as_deref(),
                false,
            )? > 0;
        }
        if dropped.pending.thread.is_none()
            && let Some(guard) = dropped.pending.launch.map_run.as_ref()
        {
            flow_changed |= Self::clear_map_intent_in_tx(&tx, guard, None, at)?;
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(Some(dropped))
    }

    pub fn pending_joined(&self, parent: &str, label: &str) -> Result<()> {
        let conn = self.lock();
        let out = ensure_not_joined(&conn, parent, label);
        self.crashed();
        out
    }

    pub fn pending_all(&self) -> Result<Vec<Pending>> {
        let raws: Vec<String> = self.with(|c| {
            let mut st = c.prepare("SELECT data FROM pending ORDER BY rowid")?;
            st.query_map([], |r| r.get(0))?.collect()
        })?;
        raws.iter().map(|s| Ok(serde_json::from_str(s)?)).collect()
    }

    /// Every open link and every pending launch, read in one snapshot.
    pub fn open_links_and_pending(&self) -> Result<(Vec<Link>, Vec<Pending>)> {
        let (links, pending) = {
            let mut conn = self.lock();
            let tx = conn.transaction()?;
            let links = Self::link_rows(&tx, "WHERE closed = 0", []);
            let pending = links.and_then(|links| {
                let mut st = tx.prepare("SELECT data FROM pending ORDER BY rowid")?;
                let rows: rusqlite::Result<Vec<String>> = st.query_map([], |r| r.get(0))?.collect();
                Ok((links, rows?))
            });
            self.crashed();
            pending?
        };
        let pending = pending.iter().map(|s| Ok(serde_json::from_str(s)?)).collect::<Result<_>>()?;
        Ok((Self::decode_links(links)?, pending))
    }

    fn put_merge_wait(c: &Connection, w: &MergeWait, data: &str) -> rusqlite::Result<usize> {
        c.execute(
            "INSERT INTO merge_waits (repo, pr, data) VALUES (?1, ?2, ?3)
             ON CONFLICT (repo, pr) DO UPDATE SET data = excluded.data",
            params![w.repo, w.pr as i64, data],
        )
    }

    pub fn merge_wait_put(&self, w: &MergeWait) -> Result<()> {
        let data = serde_json::to_string(w)?;
        self.with(|c| Self::put_merge_wait(c, w, &data))?;
        Ok(())
    }

    pub(crate) fn put_standalone_wait(&self, w: &MergeWait) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.prepare("SELECT 1 FROM meta WHERE key = ?1")?.exists([crate::merge_answer::key(&w.repo, w.pr)])? {
            return Ok(false);
        }
        Self::put_merge_wait(&tx, w, &serde_json::to_string(w)?)?;
        self.commit(tx)?;
        Ok(true)
    }

    pub(crate) fn resolve_merge_answer(
        &self,
        seq: i64,
        note: &str,
        at: &str,
        rec: &Answered,
        wait: Option<&MergeWait>,
    ) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.execute(
            "UPDATE waiting SET resolved_at = ?3, note = ?4 WHERE owner = ?1 AND seq = ?2
             AND resolved_at IS NULL AND json_extract(data, '$.ticket') = ?5",
            params![crate::board::BOARD, seq, at, note, rec.ticket],
        )? == 0
        {
            bail!("merge card {} was resolved or changed owners", rec.card);
        }
        Self::put_answer(&tx, rec)?;
        if let Some(w) = wait {
            Self::put_merge_wait(&tx, w, &serde_json::to_string(w)?)?;
        } else {
            tx.execute("DELETE FROM merge_waits WHERE repo = ?1 AND pr = ?2", params![rec.repo, rec.pr as i64])?;
        }
        Self::clear_answer_gate(&tx, rec)?;
        self.commit(tx)
    }

    fn put_answer(tx: &Connection, rec: &Answered) -> Result<()> {
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![rec.key(), serde_json::to_string(rec)?],
        )?;
        Ok(())
    }

    fn clear_answer_gate(tx: &Connection, rec: &Answered) -> Result<()> {
        tx.execute(
            "UPDATE links SET data = json_remove(data, '$.gatePr')
             WHERE child = ?1 AND closed = 0 AND json_extract(data, '$.gate') = 'merge'
             AND json_extract(data, '$.gatePr[0]') = ?2 AND json_extract(data, '$.gatePr[1]') = ?3",
            params![rec.ticket, rec.repo, rec.pr as i64],
        )?;
        Ok(())
    }

    pub(crate) fn bind_merge_wait(&self, rec: &Answered, wait: &MergeWait) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut bound = rec.clone();
        bound.approval = Some(wait.approval.clone());
        let encoded = serde_json::to_string(&bound)?;
        if tx.execute(
            "UPDATE meta SET value = ?2 WHERE key = ?1 AND json_extract(value, '$.card') = ?3",
            params![bound.key(), encoded, bound.card],
        )? == 0
        {
            return Ok(false);
        }
        Self::put_merge_wait(&tx, wait, &serde_json::to_string(wait)?)?;
        self.commit(tx)?;
        Ok(true)
    }

    pub(crate) fn return_merge_answer(
        &self,
        rec: &Answered,
        card: Option<(i64, &str)>,
        body: &str,
        at: &str,
        text: impl FnOnce(&str) -> String,
    ) -> Result<(String, String)> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.execute(
            "DELETE FROM meta WHERE key = ?1 AND json_extract(value, '$.card') = ?2",
            params![rec.key(), rec.card],
        )? == 0
        {
            bail!("the merge answer for {} was superseded", rec.card);
        }
        tx.execute(
            "DELETE FROM merge_waits WHERE repo = ?1 AND pr = ?2 AND
             (?3 IS NULL OR json_extract(data, '$.approval') = ?3)",
            params![rec.repo, rec.pr as i64, rec.approval],
        )?;
        let ticket = tx
            .query_row(
                "SELECT parent FROM links WHERE child = ?1 AND parent != ?2",
                params![rec.worker, crate::board::BOARD],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .unwrap_or_else(|| rec.ticket.clone());
        let handle = Self::msg_insert(&tx, crate::board::BOARD, &ticket, "reply", body, at)?;
        tx.execute(
            "INSERT INTO outbox (to_id, text, handle, queued) VALUES (?1, ?2, ?3, ?4)",
            params![ticket, text(&handle), handle, at],
        )?;
        if let Some((seq, note)) = card {
            if Self::resolve_seq(&tx, crate::board::BOARD, seq, Some(note), at)? == 0 {
                bail!("merge card was already resolved");
            }
            tx.execute("UPDATE waiting SET data = json_set(data, '$.reply', ?1) WHERE seq = ?2", params![handle, seq])?;
            Self::clear_answer_gate(&tx, rec)?;
        }
        self.commit(tx)?;
        Ok((ticket, handle))
    }

    pub fn merge_wait_remove(&self, repo: &str, pr: u64) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM merge_waits WHERE repo = ?1 AND pr = ?2", params![repo, pr as i64]))?
            > 0)
    }

    pub fn merge_waits(&self) -> Result<Vec<MergeWait>> {
        let raws: Vec<String> = self.with(|c| {
            let mut st = c.prepare("SELECT data FROM merge_waits ORDER BY rowid")?;
            st.query_map([], |r| r.get(0))?.collect()
        })?;
        raws.iter().map(|s| Ok(serde_json::from_str(s)?)).collect()
    }

    pub fn merge_wait_rows(&self) -> Result<Vec<(String, u64, MergeWait)>> {
        let rows: Vec<(String, i64, String)> = self.with(|c| {
            let mut st = c.prepare("SELECT repo, pr, data FROM merge_waits ORDER BY rowid")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
        })?;
        rows.into_iter().map(|(repo, pr, s)| Ok((repo, pr as u64, serde_json::from_str(&s)?))).collect()
    }

    pub fn merge_wait_get(&self, repo: &str, pr: u64) -> Result<Option<MergeWait>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT data FROM merge_waits WHERE repo = ?1 AND pr = ?2", params![repo, pr as i64], |r| {
                r.get(0)
            })
            .optional()
        })?;
        raw.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
    }

    pub fn merge_wait_swap(&self, w: &MergeWait) -> Result<bool> {
        let data = serde_json::to_string(w)?;
        let sql = "UPDATE merge_waits SET data = ?3 WHERE repo = ?1 AND pr = ?2 \
                   AND COALESCE(json_extract(data, '$.approval'), '') = ?4";
        Ok(self.with(|c| c.execute(sql, params![w.repo, w.pr as i64, data, w.approval]))? > 0)
    }

    pub fn merge_wait_retire(&self, w: &MergeWait) -> Result<bool> {
        let sql = "DELETE FROM merge_waits WHERE repo = ?1 AND pr = ?2 \
                   AND COALESCE(json_extract(data, '$.approval'), '') = ?3 \
                   AND json_extract(data, '$.pullRequestId') = ?4 AND json_extract(data, '$.head') = ?5";
        Ok(self.with(|c| c.execute(sql, params![w.repo, w.pr as i64, w.approval, w.pull_request_id, w.head]))? > 0)
    }

    /// Save a pull request's last-seen state under a revision no earlier save in this store has used,
    /// so a row deleted and tracked again never repeats one.
    pub fn pr_seen_put(&self, p: &PrSeen) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        Self::put_seen(&tx, p)?;
        self.commit(tx)
    }

    fn put_seen(tx: &Connection, p: &PrSeen) -> Result<()> {
        let data = serde_json::to_string(p)?;
        let rev: i64 = tx.query_row(
            "INSERT INTO meta (key, value) VALUES ('pr_seen_rev',
                 (SELECT COALESCE(MAX(CAST(json_extract(data, '$.rev') AS INTEGER)), 0) + 1 FROM pr_seen))
             ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1
             RETURNING CAST(value AS INTEGER)",
            [],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO pr_seen (repo, pr, data) VALUES (?1, ?2, json_set(?3, '$.rev', ?4, '$.observedRev', ?5))
             ON CONFLICT (repo, pr) DO UPDATE SET data = excluded.data",
            params![p.repo, p.pr as i64, data, rev, if p.rev == 0 { rev } else { p.observed_rev }],
        )?;
        Ok(())
    }

    pub fn pr_seen_all(&self) -> Result<Vec<PrSeen>> {
        let raws: Vec<String> = self.with(|c| {
            let mut st = c.prepare("SELECT data FROM pr_seen ORDER BY rowid")?;
            st.query_map([], |r| r.get(0))?.collect()
        })?;
        raws.iter().map(|s| Ok(serde_json::from_str(s)?)).collect()
    }

    pub fn pr_seen_get(&self, repo: &str, pr: u64) -> Result<Option<PrSeen>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT data FROM pr_seen WHERE repo = ?1 AND pr = ?2", params![repo, pr as i64], |r| r.get(0))
                .optional()
        })?;
        raw.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
    }

    pub(crate) fn displayed_pr_seen(&self, repo: &str, pr: u64) -> Result<Option<PrSeen>> {
        let sql = "SELECT s.data FROM pr_seen s WHERE s.pr = ?2 AND (s.repo = ?1 OR EXISTS (
                   SELECT 1 FROM closing_claims l WHERE l.pr = ?2
                   AND l.repo_id = json_extract(s.data, '$.repoId')
                   AND NOT EXISTS (SELECT 1 FROM pr_seen e WHERE e.repo = ?1 AND e.pr = ?2
                       AND json_extract(e.data, '$.repoId') <> l.repo_id)
                   AND ?1 IN (SELECT value FROM json_each(l.aliases))
                   AND s.repo IN (SELECT value FROM json_each(l.aliases))))
                   ORDER BY json_extract(s.data, '$.at') DESC, json_extract(s.data, '$.observedRev') DESC LIMIT 1";
        let raw: Option<String> = self.with(|c| c.query_row(sql, params![repo, pr as i64], |r| r.get(0)).optional())?;
        raw.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
    }

    pub fn pr_seen_any_queued(&self) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM pr_seen WHERE json_extract(data, '$.queued') = 1 \
                   AND json_extract(data, '$.state') = 'OPEN')";
        self.with(|c| c.query_row(sql, [], |r| r.get(0)))
    }

    pub fn pr_seen_remove(&self, repo: &str, pr: u64) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM pr_seen WHERE repo = ?1 AND pr = ?2", params![repo, pr as i64]))?;
        Ok(())
    }

    /// Let the forge's head stand in for a reported one, only while the row still carries the report
    /// the caller read, so a newer report from another process is never lost.
    pub fn loose_pr_clear_head(&self, repo: &str, pr: u64, head: &str, head_at: &str) -> Result<bool> {
        let sql = "UPDATE loose_prs SET data = json_remove(data, '$.head')
                   WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.head') = ?3
                   AND json_extract(data, '$.headAt') = ?4";
        Ok(self.with(|c| c.execute(sql, params![repo.to_ascii_lowercase(), pr as i64, head, head_at]))? > 0)
    }

    /// Save a loose pull request in one transaction with the checks that admit it, so separate
    /// processes cannot pass the caps together: another thread's open row is never replaced unless
    /// GitHub's closing references or the standalone read put it there, an existing row is left
    /// alone unless `replace` or it is a standalone row a thread's row takes over (an ended one
    /// only by a closing reference, which GitHub read open), and a new or ended row needs room
    /// under both caps.
    pub fn loose_pr_admit(&self, p: &LoosePr, replace: bool, per_thread: usize, total: usize) -> Result<LooseAdmit> {
        let data = serde_json::to_string(p)?;
        let repo = p.repo.to_ascii_lowercase();
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let old: Option<String> = tx
            .query_row("SELECT data FROM loose_prs WHERE repo = ?1 AND pr = ?2", params![repo, p.number as i64], |r| {
                r.get(0)
            })
            .optional()?;
        let old: Option<LoosePr> = old.map(|s| serde_json::from_str(&s)).transpose()?;
        let outranks = |o: &LoosePr| {
            o.source == LooseSource::Standalone
                && p.source != LooseSource::Standalone
                && (o.ended_at.is_none() || p.source == LooseSource::Closes)
        };
        if p.source == LooseSource::Closes
            && tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM closing_claims WHERE repo_id = ?1 AND pr = ?2)",
                params![p.repo_id, p.number as i64],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Ok(LooseAdmit::Kept);
        }
        let admit = match &old {
            Some(o) if !replace && !outranks(o) => LooseAdmit::Kept,
            Some(o) if o.ended_at.is_none() && o.thread != p.thread && !o.source.yields() => LooseAdmit::Taken,
            Some(o)
                if o.ended_at.is_none()
                    && o.thread != p.thread
                    && loose_open_count(&tx, Some(&p.thread))? >= per_thread =>
            {
                LooseAdmit::ThreadFull
            }
            Some(o) if o.ended_at.is_none() => LooseAdmit::Saved,
            _ if loose_open_count(&tx, None)? >= total => LooseAdmit::BoardFull,
            _ if loose_open_count(&tx, Some(&p.thread))? >= per_thread => LooseAdmit::ThreadFull,
            _ => LooseAdmit::Saved,
        };
        if admit == LooseAdmit::Saved {
            tx.execute(
                "INSERT INTO loose_prs (repo, pr, data) VALUES (?1, ?2, ?3)
                 ON CONFLICT (repo, pr) DO UPDATE SET data = excluded.data",
                params![repo, p.number as i64, data],
            )?;
        }
        self.commit(tx)?;
        Ok(admit)
    }

    pub fn loose_pr_get(&self, repo: &str, pr: u64) -> Result<Option<LoosePr>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row(
                "SELECT data FROM loose_prs WHERE repo = ?1 AND pr = ?2",
                params![repo.to_ascii_lowercase(), pr as i64],
                |r| r.get(0),
            )
            .optional()
        })?;
        raw.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
    }

    pub fn loose_prs(&self) -> Result<Vec<LoosePr>> {
        let raws: Vec<String> = self.with(|c| {
            let mut st = c.prepare("SELECT data FROM loose_prs ORDER BY rowid")?;
            st.query_map([], |r| r.get(0))?.collect()
        })?;
        raws.iter().map(|s| Ok(serde_json::from_str(s)?)).collect()
    }

    /// Mark a loose pull request merged or closed, from a forge read that started at `read_at`. A
    /// row created or reported since then is newer than the read and stays. The row stays as a
    /// marker, so a T3 sighting that still lists it open does not bring it back.
    pub fn loose_pr_end(&self, repo: &str, pr: u64, at: &str, read_at: &str) -> Result<bool> {
        self.loose_pr_end_read(repo, pr, at, read_at, None)
    }

    pub(crate) fn loose_pr_end_read(
        &self,
        repo: &str,
        pr: u64,
        at: &str,
        read_at: &str,
        id: Option<&str>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let ended = tx.execute(
            "UPDATE loose_prs SET data = json_set(data, '$.endedAt', ?3)
             WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.endedAt') IS NULL
             AND (?5 IS NULL OR json_extract(data, '$.repoId') IS NULL OR json_extract(data, '$.repoId') = ?5)
             AND json_extract(data, '$.at') < ?4 AND COALESCE(json_extract(data, '$.headAt'), '') < ?4",
            params![repo.to_ascii_lowercase(), pr as i64, at, read_at, id],
        )?;
        let cleared = tx.execute(
            "DELETE FROM closing_claims WHERE repo_id = ?1 AND pr = ?2 AND json_extract(data, '$.at') < ?3",
            params![id, pr as i64, read_at],
        )?;
        self.commit(tx)?;
        Ok(ended + cleared > 0)
    }

    pub(crate) fn closing_claims(&self) -> Result<Vec<ClosingClaim>> {
        let rows = self.with(|c| {
            let mut st = c.prepare("SELECT seq, data, aliases FROM closing_claims ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        rows.into_iter()
            .map(|(seq, data, aliases)| {
                Ok(ClosingClaim { seq, row: serde_json::from_str(&data)?, aliases: serde_json::from_str(&aliases)? })
            })
            .collect()
    }

    pub(crate) fn loose_pr_retire_closing(
        &self,
        row: &LoosePr,
        id: &str,
        current: &str,
        aliases: &BTreeSet<String>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let removed = tx.execute(
            "DELETE FROM loose_prs WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.source') = 'closes'
             AND json_extract(data, '$.endedAt') IS NULL AND json_extract(data, '$.repoId') IS ?3
             AND json_extract(data, '$.at') = ?4 AND json_extract(data, '$.issueRef') = ?5
             AND json_extract(data, '$.thread') = ?6",
            params![row.repo, row.number as i64, row.repo_id, row.at, row.issue_ref, row.thread],
        )?;
        if removed > 0 {
            let mut stored = row.clone();
            stored.repo_id = Some(id.into());
            stored.repo = current.into();
            tx.execute(
                "INSERT OR IGNORE INTO closing_claims (repo_id, pr, data, aliases) VALUES (?1, ?2, ?3, ?4)",
                params![id, row.number as i64, serde_json::to_string(&stored)?, serde_json::to_string(aliases)?],
            )?;
        }
        self.commit(tx)?;
        Ok(removed > 0)
    }

    pub(crate) fn closing_claim_refresh(
        &self,
        claim: &ClosingClaim,
        repo: &str,
        aliases: &BTreeSet<String>,
    ) -> Result<bool> {
        if claim.row.repo == repo && claim.aliases == *aliases {
            return Ok(false);
        }
        let sql = "INSERT OR REPLACE INTO closing_claims (repo_id, pr, data, aliases)
                   SELECT repo_id, pr, json_set(data, '$.repo', ?2), ?3 FROM closing_claims WHERE seq = ?1";
        let args = params![claim.seq, repo, serde_json::to_string(aliases)?];
        Ok(self.with(|c| c.execute(sql, args))? > 0)
    }

    pub(crate) fn closing_claim_release(
        &self,
        claim: &ClosingClaim,
        repo: &str,
        url: &str,
        open: bool,
        per_thread: usize,
        total: usize,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.execute("DELETE FROM closing_claims WHERE seq = ?1", [claim.seq])? == 0 {
            return Ok(false);
        }
        let mut row = claim.row.clone();
        row.repo = repo.into();
        row.url = url.into();
        let occupied: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM loose_prs WHERE repo = ?1 AND pr = ?2)",
            params![repo, row.number as i64],
            |r| r.get(0),
        )?;
        if open && !occupied {
            let data = serde_json::to_string(&row)?;
            if loose_open_count(&tx, None)? < total && loose_open_count(&tx, Some(&row.thread))? < per_thread {
                tx.execute(
                    "INSERT INTO loose_prs (repo, pr, data) VALUES (?1, ?2, ?3)",
                    params![repo, row.number as i64, data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO closing_claims (repo_id, pr, data, aliases) VALUES (?1, ?2, ?3, '[]')",
                    params![row.repo_id, row.number as i64, data],
                )?;
            }
        }
        self.commit(tx)?;
        Ok(true)
    }

    /// Remove an open standalone row that a ticket, worker or thread now shows.
    pub fn loose_pr_drop_standalone(&self, repo: &str, pr: u64) -> Result<bool> {
        let sql = "DELETE FROM loose_prs WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.source') = 'standalone'
                   AND json_extract(data, '$.endedAt') IS NULL";
        Ok(self.with(|c| c.execute(sql, params![repo.to_ascii_lowercase(), pr as i64]))? > 0)
    }

    /// Remove an ended marker, only while it still carries the end time the caller read.
    pub fn loose_pr_prune(&self, repo: &str, pr: u64, ended_at: &str) -> Result<bool> {
        let sql = "DELETE FROM loose_prs WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.endedAt') = ?3";
        Ok(self.with(|c| c.execute(sql, params![repo.to_ascii_lowercase(), pr as i64, ended_at]))? > 0)
    }

    /// Ask the next reconcile to read an ended pull request once more, only while it still carries
    /// the end time the caller read.
    pub fn loose_pr_recheck(&self, repo: &str, pr: u64, ended_at: &str, now: &str) -> Result<bool> {
        let sql = "UPDATE loose_prs SET data = json_set(data, '$.recheck', json('true'), '$.checkedAt', ?4)
                   WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.endedAt') = ?3";
        Ok(self.with(|c| c.execute(sql, params![repo.to_ascii_lowercase(), pr as i64, ended_at, now]))? > 0)
    }

    /// A forge read of an ended pull request's recheck came back, whatever it said: the hourly
    /// cooldown starts at that read. Only the request asked at `asked` is answered; a newer one stays.
    pub fn loose_pr_rechecked(&self, repo: &str, pr: u64, asked: &str, at: &str) -> Result<()> {
        let sql = "UPDATE loose_prs SET data = json_set(json_remove(data, '$.recheck'), '$.checkedAt', ?4)
                   WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.recheck') = 1
                   AND json_extract(data, '$.checkedAt') = ?3";
        self.with(|c| c.execute(sql, params![repo.to_ascii_lowercase(), pr as i64, asked, at]))?;
        Ok(())
    }

    /// The forge reads an ended pull request open again: track and show it as before, while both
    /// caps still have room for it.
    pub fn loose_pr_reopen(&self, repo: &str, pr: u64, per_thread: usize, total: usize) -> Result<bool> {
        let sql = "UPDATE loose_prs SET data = json_remove(data, '$.endedAt', '$.recheck')
                   WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.endedAt') IS NOT NULL
                   AND (SELECT COUNT(*) FROM loose_prs o WHERE json_extract(o.data, '$.endedAt') IS NULL) < ?4
                   AND (SELECT COUNT(*) FROM loose_prs o WHERE json_extract(o.data, '$.endedAt') IS NULL
                        AND json_extract(o.data, '$.thread') = json_extract(loose_prs.data, '$.thread')) < ?3";
        let args = params![repo.to_ascii_lowercase(), pr as i64, per_thread as i64, total as i64];
        Ok(self.with(|c| c.execute(sql, args))? > 0)
    }

    pub fn pr_event_seen(&self, repo: &str, pr: u64, event: &str, ticket: &str) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM pr_events WHERE repo = ?1 AND pr = ?2 AND event = ?3 AND ticket = ?4)";
        self.with(|c| c.query_row(sql, params![repo, pr as i64, event, ticket], |r| r.get(0)))
    }

    pub fn pr_events_all(&self) -> Result<Vec<(String, u64, String, String)>> {
        let rows: Vec<(String, i64, String, String)> = self.with(|c| {
            let mut st = c.prepare("SELECT repo, pr, event, ticket FROM pr_events ORDER BY rowid")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect()
        })?;
        Ok(rows.into_iter().map(|(repo, pr, event, ticket)| (repo, pr as u64, event, ticket)).collect())
    }

    pub fn pr_merge_commits(&self, repo: &str, pr: u64) -> Result<Vec<String>> {
        let sql = "SELECT substr(event, 8) FROM pr_events WHERE repo = ?1 AND pr = ?2 AND event LIKE 'merged:%' ORDER BY rowid";
        self.with(|c| c.prepare(sql)?.query_map(params![repo, pr as i64], |r| r.get(0))?.collect())
    }

    pub fn merge_seen(
        &self,
        repo: &str,
        pr: u64,
        observed_at: &str,
        merged_at: Option<&str>,
        tickets: &[&str],
    ) -> Result<bool> {
        self.merge_seen_with_title(repo, pr, observed_at, merged_at, tickets, None)
    }

    pub(crate) fn merge_seen_with_title(
        &self,
        repo: &str,
        pr: u64,
        observed_at: &str,
        merged_at: Option<&str>,
        tickets: &[&str],
        title: Option<&str>,
    ) -> Result<bool> {
        let repo = repo.to_ascii_lowercase();
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let old: Option<(String, Option<String>, String, Option<String>)> = tx
            .query_row(
                "SELECT observed_at, merged_at, tickets, title FROM merges_seen WHERE repo = ?1 AND pr = ?2",
                params![repo, pr as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let mut held: Vec<String> = old.as_ref().map_or(Ok(Vec::new()), |o| serde_json::from_str(&o.2))?;
        for t in tickets.iter().filter(|t| **t != crate::board::BOARD && !t.is_empty()) {
            if held.len() < MERGE_TICKETS && !held.iter().any(|h| h == t) {
                held.push((*t).to_string());
            }
        }
        let observed = match &old {
            Some((was, ..)) if was.as_str() <= observed_at => was.clone(),
            _ => observed_at.to_string(),
        };
        let merged = old.as_ref().and_then(|o| o.1.clone()).or_else(|| merged_at.map(String::from));
        let held = serde_json::to_string(&held)?;
        let title = old.as_ref().and_then(|o| o.3.as_deref()).or(title);
        if old
            .as_ref()
            .is_some_and(|(o, m, t, name)| *o == observed && *m == merged && *t == held && name.as_deref() == title)
        {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO merges_seen (repo, pr, observed_at, merged_at, tickets, title) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (repo, pr) DO UPDATE SET observed_at = excluded.observed_at,
               merged_at = excluded.merged_at, tickets = excluded.tickets, title = excluded.title",
            params![repo, pr as i64, observed, merged, held, title],
        )?;
        self.commit(tx)?;
        Ok(true)
    }

    pub fn history_checked(&self, at: &str) -> Result<()> {
        self.with(|c| {
            c.execute("INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)", params![HISTORY_SINCE, at])?;
            c.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![HISTORY_CHECKED, at],
            )
        })?;
        Ok(())
    }

    pub fn history_lost(&self, at: &str) -> Result<()> {
        self.meta_set(HISTORY_LOST, at)
    }

    pub fn dispatch_history(&self, from: &str, to: &str, cap: usize) -> Result<HistoryRead> {
        let board = crate::board::BOARD;
        let meta = |c: &Connection, key: &str| -> rusqlite::Result<Option<String>> {
            c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()
        };
        let (merges, merge_total, start_raws, start_total, metas, refs) = self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let mut st = tx.prepare(
                "SELECT repo, pr, observed_at, merged_at, title, tickets FROM merges_seen
                 WHERE observed_at >= ?1 AND observed_at <= ?2 AND legacy = 0
                 ORDER BY observed_at DESC, repo, pr LIMIT ?3",
            )?;
            type MergeRow = (String, i64, String, Option<String>, Option<String>, String);
            let merges: Vec<MergeRow> = st
                .query_map(params![from, to, cap as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let merge_total: i64 = tx.query_row(
                "SELECT COUNT(*) FROM merges_seen WHERE observed_at >= ?1 AND observed_at <= ?2 AND legacy = 0",
                params![from, to],
                |r| r.get(0),
            )?;
            let mut st = tx.prepare(
                "SELECT data FROM links WHERE parent = ?1
                   AND json_extract(data, '$.opened') >= ?2 AND json_extract(data, '$.opened') <= ?3
                 ORDER BY json_extract(data, '$.opened') DESC, child LIMIT ?4",
            )?;
            let starts: Vec<String> =
                st.query_map(params![board, from, to, cap as i64], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let start_total: i64 = tx.query_row(
                "SELECT COUNT(*) FROM links WHERE parent = ?1
                   AND json_extract(data, '$.opened') >= ?2 AND json_extract(data, '$.opened') <= ?3",
                params![board, from, to],
                |r| r.get(0),
            )?;
            let metas = (meta(&tx, HISTORY_SINCE)?, meta(&tx, HISTORY_CHECKED)?, meta(&tx, HISTORY_LOST)?);
            let mut refs = Vec::new();
            let mut st = tx.prepare("SELECT data FROM links WHERE child = ?1")?;
            for (.., tickets) in &merges {
                for t in serde_json::from_str::<Vec<String>>(tickets).unwrap_or_default().iter().take(MERGE_TICKETS) {
                    if let Some(raw) = st.query_row([t], |r| r.get::<_, String>(0)).optional()? {
                        refs.push(raw);
                    }
                }
            }
            Ok((merges, merge_total, starts, start_total, metas, refs))
        })?;
        let merges = merges
            .into_iter()
            .map(|(repo, pr, observed_at, merged_at, title, tickets)| {
                let mut tickets: Vec<String> = serde_json::from_str(&tickets)
                    .with_context(|| format!("merges_seen tickets for #{pr} are not a JSON list"))?;
                tickets.truncate(MERGE_TICKETS);
                Ok(MergeSeen { repo, pr: pr as u64, observed_at, merged_at, title, tickets })
            })
            .collect::<Result<_>>()?;
        let tickets = Self::decode_links(refs)?.into_iter().map(|l| (l.child.clone(), l)).collect();
        let (recorded_since, checked, lost) = metas;
        Ok(HistoryRead {
            merges,
            merge_total: merge_total as usize,
            starts: Self::decode_links(start_raws)?,
            start_total: start_total as usize,
            tickets,
            recorded_since,
            checked,
            lost,
        })
    }

    pub fn pr_event_mark(&self, repo: &str, pr: u64, event: &str, ticket: &str, at: &str) -> Result<bool> {
        let sql = "INSERT OR IGNORE INTO pr_events (repo, pr, event, ticket, at) VALUES (?1, ?2, ?3, ?4, ?5)";
        Ok(self.with(|c| c.execute(sql, params![repo, pr as i64, event, ticket, at]))? > 0)
    }

    pub fn waiting_resolve_unmarking(
        &self,
        owner: &str,
        seq: i64,
        note: &str,
        at: &str,
        (repo, pr, event, ticket): (&str, u64, &str, &str),
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let resolved = tx.execute(
            "UPDATE waiting SET resolved_at = ?3, note = ?4 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
            params![owner, seq, at, note],
        )? > 0;
        if resolved {
            tx.execute(
                "DELETE FROM pr_events WHERE repo = ?1 AND pr = ?2 AND event = ?3 AND ticket = ?4",
                params![repo, pr as i64, event, ticket],
            )?;
        }
        tx.commit()?;
        Ok(resolved)
    }

    pub fn waiting_resolve_telling(
        &self,
        owner: &str,
        seq: i64,
        note: &str,
        at: &str,
        tell: Option<Tell<'_>>,
        text: impl FnOnce(&str) -> String,
    ) -> Result<Option<Option<String>>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if Self::resolve_seq(&tx, owner, seq, Some(note), at)? == 0 {
            return Ok(None);
        }
        let handle = tell.map(|t| Self::queue_tell(&tx, t, at, text)).transpose()?;
        self.commit(tx)?;
        Ok(Some(handle))
    }

    fn queue_tell(
        tx: &rusqlite::Transaction<'_>,
        t: Tell<'_>,
        at: &str,
        text: impl FnOnce(&str) -> String,
    ) -> Result<String> {
        let handle = Self::msg_insert(tx, t.from, t.to, t.kind, t.body, at)?;
        tx.execute(
            "INSERT INTO outbox (to_id, text, handle, queued, to_binding, to_epoch) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![t.to, text(&handle), handle, at, t.stamp.map(|s| s.binding), t.stamp.map(|s| s.epoch)],
        )?;
        Ok(handle)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn waiting_resolve_telling_bound(
        &self,
        owner: &str,
        seq: i64,
        expected_at: Option<&str>,
        map: &crate::jira::JiraRef,
        note: &str,
        at: &str,
        from: &str,
        body: &str,
        matches_link: impl FnOnce(&Link) -> bool,
        text: impl FnOnce(&str) -> String,
    ) -> Result<Option<Option<(String, String)>>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let card: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT opened_at, data FROM waiting WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![owner, seq],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((opened_at, data_raw)) = card else {
            return Ok(None);
        };
        if expected_at.is_some_and(|want| opened_at != want) {
            return Ok(None);
        }
        let runs: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        if runs.into_iter().any(|(rseq, raw)| {
            serde_json::from_str::<crate::flow_run::FlowRun>(&raw)
                .ok()
                .map(|mut r| {
                    r.seq = rseq;
                    r
                })
                .is_some_and(|r| r.holds() && r.map().as_ref() == Some(map))
        }) {
            return Ok(None);
        }
        if Self::resolve_seq(&tx, owner, seq, Some(note), at)? == 0 {
            return Ok(None);
        }
        let ticket = data_raw
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .and_then(|v| v["ticket"].as_str().map(String::from));
        let queued = match ticket {
            Some(to) => {
                let live = Self::decode_links(Self::link_rows(
                    &tx,
                    "WHERE child = ?1 AND parent = ?2 AND closed = 0",
                    params![to, crate::board::BOARD],
                )?)?
                .pop();
                match live.filter(|l| matches_link(l)) {
                    Some(ln) => {
                        let handle = Self::msg_insert(&tx, from, &to, "reply", body, at)?;
                        let crid = format!("inspan-outbox-{handle}-{}", crate::board::random_id());
                        let target_map = map_target_id(map);
                        tx.execute(
                            "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, target_binding, \
                             target_map, client_request_id) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
                            params![to, text(&handle), handle, at, ln.binding, target_map, crid],
                        )?;
                        Some((to, handle))
                    }
                    None => None,
                }
            }
            None => None,
        };
        self.commit(tx)?;
        Ok(Some(queued))
    }

    pub fn pr_event_wake(&self, w: &Wake, text: impl FnOnce(&str) -> String) -> Result<Option<String>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(event) = w.event {
            let fresh = tx.execute(
                "INSERT OR IGNORE INTO pr_events (repo, pr, event, ticket, at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![w.repo, w.pr as i64, event, w.ticket, w.at],
            )? > 0;
            if !fresh {
                return Ok(None);
            }
        }
        let handle = Self::msg_insert(&tx, w.from, w.ticket, w.kind, w.body, w.at)?;
        tx.execute(
            "INSERT INTO outbox (to_id, text, handle, queued) VALUES (?1, ?2, ?3, ?4)",
            params![w.ticket, text(&handle), handle, w.at],
        )?;
        self.commit(tx)?;
        Ok(Some(handle))
    }

    pub fn msg_new(&self, from: &str, to: &str, kind: &str, body: &str, at: &str) -> Result<String> {
        self.with(|c| Self::msg_insert(c, from, to, kind, body, at))
    }

    fn msg_insert(c: &Connection, from: &str, to: &str, kind: &str, body: &str, at: &str) -> rusqlite::Result<String> {
        c.execute(
            "INSERT INTO messages (from_id, to_id, kind, body, at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![from, to, kind, body, at],
        )?;
        let seq = c.last_insert_rowid();
        if seq % PRUNE_INTERVAL == 0 {
            c.execute(
                "DELETE FROM messages WHERE seq <= ?1 \
                 AND 'm' || seq NOT IN (SELECT handle FROM outbox WHERE handle != '')",
                [seq - KEEP_MESSAGES],
            )?;
            if let Err(e) =
                c.execute("DELETE FROM activity_labels WHERE handle NOT IN (SELECT 'm' || seq FROM messages)", [])
            {
                tracing::warn!("could not prune orphan activity labels: {e:#}");
            }
        }
        Ok(format!("m{seq}"))
    }

    fn msg_row(r: &rusqlite::Row) -> rusqlite::Result<Message> {
        Ok(Message {
            handle: format!("m{}", r.get::<_, i64>(0)?),
            from: r.get(1)?,
            to: r.get(2)?,
            kind: r.get(3)?,
            body: r.get(4)?,
            at: r.get(5)?,
        })
    }

    pub fn msg_get(&self, handle: &str) -> Result<Option<Message>> {
        let Some(seq) = handle_seq(handle) else { return Ok(None) };
        self.with(|c| {
            c.query_row("SELECT seq, from_id, to_id, kind, body, at FROM messages WHERE seq = ?1", [seq], Self::msg_row)
                .optional()
        })
    }

    pub fn msg_last_from(&self, from: &str) -> Result<Option<Message>> {
        self.with(|c| {
            c.query_row(
                "SELECT seq, from_id, to_id, kind, body, at FROM messages WHERE from_id = ?1 ORDER BY seq DESC LIMIT 1",
                [from],
                Self::msg_row,
            )
            .optional()
        })
    }

    pub fn msg_last_from_where(
        &self,
        from: &str,
        since: Option<i64>,
        keep: impl Fn(&Message) -> bool,
    ) -> Result<Option<Message>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT seq, from_id, to_id, kind, body, at FROM messages WHERE from_id = ?1 AND seq > ?2 \
                 ORDER BY seq DESC",
            )?;
            let mut rows = st.query_map(params![from, since.unwrap_or(0)], Self::msg_row)?;
            rows.find(|r| r.as_ref().map_or(true, &keep)).transpose()
        })
    }

    pub fn msg_once(
        &self,
        from: &str,
        to: &str,
        kind: &str,
        body: &str,
        at: &str,
        counts: impl Fn(&Message) -> bool,
    ) -> Result<String> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let earlier = {
            let mut st = tx.prepare(
                "SELECT seq, from_id, to_id, kind, body, at FROM messages \
                 WHERE from_id = ?1 AND kind = ?2 AND body = ?3 ORDER BY seq DESC",
            )?;
            let mut rows = st.query_map([from, kind, body], Self::msg_row)?;
            rows.find(|r| r.as_ref().map_or(true, &counts)).transpose()?
        };
        let handle = match earlier {
            Some(m) => m.handle,
            None => Self::msg_insert(&tx, from, to, kind, body, at)?,
        };
        self.commit(tx)?;
        Ok(handle)
    }

    pub fn msgs_recent(&self, kinds: &[&str], to: &[String], limit: usize) -> Result<Vec<Message>> {
        Ok(self.feed_rows(kinds, to, limit)?.into_iter().map(|row| row.message).collect())
    }

    pub(crate) fn feed_rows(&self, kinds: &[&str], to: &[String], limit: usize) -> Result<Vec<FeedRow>> {
        if kinds.is_empty() || to.is_empty() {
            return Ok(Vec::new());
        }
        let marks = |n: usize, from: usize| (from..from + n).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
        let sql = format!(
            "SELECT seq, from_id, to_id, kind, body, at, project_id, repo FROM messages WHERE kind IN ({}) AND to_id IN ({}) \
             ORDER BY seq DESC LIMIT {limit}",
            marks(kinds.len(), 1),
            marks(to.len(), kinds.len() + 1)
        );
        let args: Vec<&str> = kinds.iter().copied().chain(to.iter().map(String::as_str)).collect();
        self.with(|c| {
            let mut st = c.prepare(&sql)?;
            st.query_map(rusqlite::params_from_iter(args), |row| {
                Ok(FeedRow { message: Self::msg_row(row)?, project: row.get(6)?, repo: row.get(7)? })
            })?
            .collect()
        })
    }

    fn link_snoozed(tx: &Connection, child: &str, at: &str) -> rusqlite::Result<bool> {
        tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM waiting
             WHERE owner = ?1 AND resolved_at IS NULL AND json_valid(data)
               AND COALESCE(json_extract(data, '$.worker.thread'), json_extract(data, '$.ticket')) = ?2
               AND json_extract(data, '$.snoozedUntil') > ?3)",
            params![crate::board::BOARD, child, at],
            |r| r.get(0),
        )
    }

    pub(crate) fn queue_escalation(
        &self,
        ln: &mut Link,
        body: &str,
        run: Option<String>,
        at: &str,
        board_card: Option<(String, Value)>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(current) = Self::decode_links(Self::link_rows(&tx, "WHERE child = ?1", [&ln.child])?)?.pop() else {
            return Ok(false);
        };
        if current.closed
            || current.binding != ln.binding
            || current.parent != ln.parent
            || current.escalated
            || current.gate.is_some()
            || current.paused_at.is_some()
            || current.nudges != ln.nudges
            || current.nudges < current.params.miss
            || current.last_nudge != ln.last_nudge
            || current.last_up != ln.last_up
            || (board_card.is_some() && Self::link_snoozed(&tx, &current.child, at)?)
        {
            *ln = current;
            return Ok(false);
        }
        let handle = Self::msg_insert(&tx, crate::wf::WATCHER, &ln.parent, "escalate", body, at)?;
        if let Some((text, mut data)) = board_card {
            let (idx, id) = Self::waiting_slot(&tx, &ln.parent)?;
            data["handle"] = Value::String(handle.clone());
            let item = WaitingItem { id, text, from: Some(ln.label.clone()), link: ln.link.clone(), at: at.into() };
            Self::insert_waiting(&tx, &ln.parent, &item, Some(&data))?;
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                params![format!("waiting_cursor:{}", ln.parent), idx.to_string()],
            )?;
        } else {
            let text = format!("{}\n{body}", crate::wf::header("escalate", &ln.label, &handle, None));
            tx.execute(
                "INSERT INTO outbox (to_id, text, handle, queued) VALUES (?1, ?2, ?3, ?4)",
                params![ln.parent, text, handle, at],
            )?;
        }
        ln.escalated = true;
        ln.escalation = Some(Escalation { handle: Some(handle), run });
        let saved = Self::save_link(&tx, ln)?.expect("worker exists in this transaction");
        self.commit(tx)?;
        self.saved(ln, saved);
        Ok(true)
    }

    pub fn outbox_push(&self, to: &str, text: &str, handle: &str, queued: &str) -> Result<()> {
        self.outbox_push_with(to, text, handle, queued, false)
    }

    pub fn outbox_push_bound(&self, to: &str, binding: i64, text: &str, handle: &str, queued: &str) -> Result<()> {
        let crid = format!("inspan-outbox-{handle}-{}", crate::board::random_id());
        self.with(|c| {
            c.execute(
                "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, target_binding, client_request_id) \
                 VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
                params![to, text, handle, queued, binding, crid],
            )
        })?;
        Ok(())
    }

    pub fn outbox_push_with(&self, to: &str, text: &str, handle: &str, queued: &str, allow_closed: bool) -> Result<()> {
        self.outbox_push_routed(to, None, text, handle, queued, allow_closed)
    }

    pub fn outbox_push_routed(
        &self,
        to: &str,
        stamp: Option<Stamp>,
        text: &str,
        handle: &str,
        queued: &str,
        allow_closed: bool,
    ) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, to_binding, to_epoch)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    to,
                    text,
                    handle,
                    queued,
                    allow_closed as i64,
                    stamp.map(|s| s.binding),
                    stamp.map(|s| s.epoch)
                ],
            )
        })?;
        Ok(())
    }

    pub(crate) fn outbox_note_dropped(&self, handles: &[String], at: i64, keep_ms: i64) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM outbox_dropped WHERE at < ?1", [at - keep_ms])?;
        let unasked = Self::note_dropped_in(&tx, handles, at)?;
        self.commit(tx)?;
        Ok(unasked)
    }

    fn note_dropped_in(tx: &Connection, handles: &[String], at: i64) -> Result<bool> {
        let mut unasked = false;
        for handle in handles {
            tx.execute("INSERT OR REPLACE INTO outbox_dropped (handle, at) VALUES (?1, ?2)", params![handle, at])?;
            let cards: Vec<(String, i64)> = {
                let mut st = tx.prepare(
                    "SELECT owner, seq FROM waiting WHERE resolved_at IS NULL
                     AND EXISTS (SELECT 1 FROM json_each(waiting.data, '$.asked') WHERE json_extract(value, '$.handle') = ?1)",
                )?;
                st.query_map([handle], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
            };
            for (owner, seq) in cards {
                Self::edit_asked(tx, &owner, seq, |asked| {
                    asked.retain(|a| a["handle"].as_str() != Some(handle.as_str()));
                    Ok(())
                })?;
                unasked = true;
            }
        }
        Ok(unasked)
    }

    pub fn outbox_was_dropped(&self, handle: &str) -> Result<bool> {
        self.with(|c| c.query_row("SELECT 1 FROM outbox_dropped WHERE handle = ?1", [handle], |_| Ok(())).optional())
            .map(|r| r.is_some())
    }

    pub(crate) fn outbox_stale_ids_to(&self, to: &str) -> Result<std::collections::HashSet<i64>> {
        self.with(|c| {
            let mut st = c.prepare(&format!("SELECT id FROM outbox WHERE {STALE_FOR}"))?;
            st.query_map(params![to, task_binding_key(to)], |r| r.get(0))?.collect()
        })
    }

    pub fn outbox_all(&self) -> Result<Vec<OutboxItem>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT id, to_id, text, handle, queued, allow_closed, target_binding, target_map, \
                 client_request_id, map_terminal_seq, map_decision_meta FROM outbox ORDER BY id",
            )?;
            st.query_map([], |r| {
                Ok(OutboxItem {
                    id: r.get(0)?,
                    to: r.get(1)?,
                    text: r.get(2)?,
                    handle: r.get(3)?,
                    queued: r.get(4)?,
                    allow_closed: r.get::<_, i64>(5)? != 0,
                    target_binding: r.get(6)?,
                    target_map: r.get(7)?,
                    client_request_id: r.get(8)?,
                    map_terminal_seq: r.get(9)?,
                    map_decision_meta: r.get(10)?,
                })
            })?
            .collect()
        })
    }

    pub(crate) fn outbox_ids_to(&self, to: &str) -> Result<std::collections::HashSet<i64>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT id FROM outbox WHERE to_id = ?1")?;
            st.query_map([to], |r| r.get(0))?.collect()
        })
    }

    pub fn outbox_drop_escalation(&self, to: &str, child: &str, handle: Option<&str>) -> Result<usize> {
        self.with(|c| Self::drop_escalation(c, to, child, handle))
    }

    fn drop_escalation(c: &Connection, to: &str, child: &str, handle: Option<&str>) -> rusqlite::Result<usize> {
        let mut dropped = match handle {
            Some(h) => c.execute("DELETE FROM outbox WHERE to_id = ?1 AND handle = ?2", [to, h])?,
            None => 0,
        };
        let mut st =
            c.prepare("SELECT id, text FROM outbox WHERE to_id = ?1 AND text LIKE '[inspan escalate from=%'")?;
        let held: Vec<(i64, String)> =
            st.query_map([to], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, _) in held.into_iter().filter(|(_, t)| escalation_about(t, child)) {
            dropped += c.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        }
        Ok(dropped)
    }

    pub fn outbox_drop_to(&self, to: &str) -> Result<usize> {
        self.with(|c| c.execute("DELETE FROM outbox WHERE to_id = ?1", [to]))
    }

    pub(crate) fn outbox_ack(&self, to: &str, items: &[OutboxItem]) -> Result<Vec<String>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut removed = Vec::new();
        let mut dropped_decisions: Vec<String> = Vec::new();
        {
            let mut st =
                tx.prepare("DELETE FROM outbox WHERE id = ?1 AND to_id = ?2 RETURNING handle, map_decision_meta")?;
            for item in items {
                if let Some((handle, meta)) = st
                    .query_row(params![item.id, to], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
                    .optional()?
                {
                    removed.push(handle);
                    if let Some(m) = meta {
                        dropped_decisions.push(m);
                    }
                }
            }
        }
        let mut flow_changed = false;
        for raw_meta in dropped_decisions {
            let Ok(v) = serde_json::from_str::<Value>(&raw_meta) else { continue };
            let Some(seq) = v["seq"].as_i64() else { continue };
            let Some(watcher) = v["watcher"].as_str() else { continue };
            let Some(sigs) = v["sigs"].as_array() else { continue };
            let current: Option<String> =
                tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
            let Some(current) = current else { continue };
            let Ok(mut run) = serde_json::from_str::<crate::flow_run::FlowRun>(&current) else { continue };
            let mut mutated = false;
            if let Some(by_child) = run.map_notices.get_mut(watcher) {
                for pair in sigs {
                    let Some(pair) = pair.as_array() else { continue };
                    let (Some(nk), Some(sig)) =
                        (pair.first().and_then(Value::as_str), pair.get(1).and_then(Value::as_str))
                    else {
                        continue;
                    };
                    if let Some(list) = by_child.get_mut(nk) {
                        let before = list.len();
                        list.retain(|s| s != sig);
                        if list.len() != before {
                            mutated = true;
                        }
                    }
                }
                by_child.retain(|_, list| !list.is_empty());
            }
            run.map_notices.retain(|_, by_child| !by_child.is_empty());
            if mutated {
                tx.execute(
                    "UPDATE flow_runs SET data = ?2 WHERE seq = ?1",
                    params![seq, serde_json::to_string(&run)?],
                )?;
                tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
                flow_changed = true;
            }
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(removed)
    }

    pub(crate) fn outbox_ack_delivered(&self, to: &str, items: &[OutboxItem]) -> Result<Vec<String>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut removed = Vec::new();
        let mut terminal_rows: std::collections::BTreeMap<i64, Vec<(String, String)>> =
            std::collections::BTreeMap::new();
        {
            let mut st = tx.prepare(
                "DELETE FROM outbox WHERE id = ?1 AND to_id = ?2 RETURNING handle, queued, map_terminal_seq",
            )?;
            for item in items {
                if let Some((handle, queued, term_seq)) = st
                    .query_row(params![item.id, to], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?))
                    })
                    .optional()?
                {
                    if let Some(seq) = term_seq {
                        terminal_rows.entry(seq).or_default().push((handle.clone(), queued));
                    }
                    removed.push(handle);
                }
            }
        }
        let mut flow_changed = false;
        for (seq, handles) in terminal_rows {
            let current: Option<String> =
                tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
            let Some(current) = current else { continue };
            let mut run: crate::flow_run::FlowRun = serde_json::from_str(&current)?;
            let mut mutated = false;
            if run.unheard {
                run.unheard = false;
                mutated = true;
            }
            for (handle, queued) in handles {
                if !run.map_report_handles.iter().any(|existing| existing.handle == handle) {
                    let orig: Option<(String, String)> = match handle_seq(&handle) {
                        Some(mseq) => tx
                            .query_row("SELECT body, at FROM messages WHERE seq = ?1", [mseq], |r| {
                                Ok((r.get(0)?, r.get(1)?))
                            })
                            .optional()?,
                        None => None,
                    };
                    let (body, at) = match orig {
                        Some((b, a)) => (Some(b), a),
                        None => (None, queued),
                    };
                    run.map_report_handles.push(crate::map_run::MapReportHandle {
                        handle,
                        to: to.to_string(),
                        at,
                        replacement: None,
                        body,
                    });
                    mutated = true;
                }
            }
            if mutated {
                let next = serde_json::to_string(&run)?;
                tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, next])?;
                tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
                flow_changed = true;
            }
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(removed)
    }

    fn migrate_legacy_map_outbox(tx: &rusqlite::Transaction) -> Result<()> {
        let rows: Vec<(i64, String, String, String)> = {
            let mut st = tx.prepare("SELECT id, to_id, text, handle FROM outbox WHERE target_binding IS NULL")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (id, to_id, text, handle) in rows {
            if !text.starts_with("[inspan reply from=board ") {
                continue;
            }
            let full_body: Option<String> = handle_seq(&handle).and_then(|seq| {
                tx.query_row("SELECT body FROM messages WHERE seq = ?1", [seq], |r| r.get(0)).optional().ok().flatten()
            });
            let body_owned: String;
            let body: &str = match full_body {
                Some(b) => {
                    body_owned = b;
                    &body_owned
                }
                None => {
                    let Some((_, outbox_body)) = text.split_once('\n') else {
                        continue;
                    };
                    if outbox_body.contains(" more chars; full: wf.show(") {
                        let prefix = outbox_body.split("\n... (").next().unwrap_or(outbox_body);
                        let could_be_map = "Flow run run-".starts_with(prefix)
                            || prefix.starts_with("Flow run run-")
                            || "No flow run for Jira map ".starts_with(prefix)
                            || prefix.starts_with("No flow run");
                        if could_be_map {
                            tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
                            continue;
                        }
                    }
                    outbox_body
                }
            };
            if body.starts_with("No flow run for Jira map ") {
                // Legacy spent-card wakes carry only the bare Jira key without its site, so
                // their original site cannot be established safely during migration.
                tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
                continue;
            }
            let legacy_started = body.starts_with("Flow run run-") && body.contains(" started for Jira map ");
            if !legacy_started {
                continue;
            }
            let Some(after) = body.split_once("for Jira map ").map(|(_, rest)| rest) else {
                continue;
            };
            let key: String =
                after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            if key.is_empty() {
                tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
                continue;
            }
            let expected_site: Option<String> = body
                .strip_prefix("Flow run run-")
                .and_then(|rest| {
                    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                    digits.parse::<i64>().ok()
                })
                .and_then(|seq| {
                    tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get::<_, String>(0))
                        .optional()
                        .ok()
                        .flatten()
                })
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .and_then(|v| {
                    let target = v.get("target")?;
                    if target.get("kind").and_then(Value::as_str) != Some("map") {
                        return None;
                    }
                    let rk = target.get("key").and_then(Value::as_str)?;
                    if !rk.eq_ignore_ascii_case(&key) {
                        return None;
                    }
                    let site = target.get("site").and_then(Value::as_str)?;
                    crate::board::jira_site(site)
                });
            let Some(want_site) = expected_site else {
                tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
                continue;
            };
            let live = Self::decode_links(Self::link_rows(
                tx,
                "WHERE child = ?1 AND parent = ?2 AND closed = 0",
                params![to_id, crate::board::BOARD],
            )?)?
            .pop();
            let matched = live.as_ref().is_some_and(|ln| {
                let raw = ln.identity.issue.as_deref().unwrap_or(&ln.label).trim();
                crate::board::parse_issue(raw).is_some_and(|issue| {
                    issue.tracker == crate::board::Tracker::Jira
                        && issue.key.eq_ignore_ascii_case(&key)
                        && issue.site().as_deref() == Some(want_site.as_str())
                })
            });
            if let (true, Some(ln)) = (matched, live) {
                let target_map = format!("{want_site}|{}", key.to_ascii_uppercase());
                let crid = format!("inspan-outbox-{handle}-{}", crate::board::random_id());
                tx.execute(
                    "UPDATE outbox SET target_binding = ?2, target_map = ?3, \
                     client_request_id = coalesce(client_request_id, ?4) WHERE id = ?1",
                    params![id, ln.binding, target_map, crid],
                )?;
            } else {
                tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
            }
        }
        Ok(())
    }

    pub fn rebind(&self, m: &Rebind) -> Result<bool> {
        self.rebind_checked(m, None)
    }

    pub fn rebind_checked(&self, m: &Rebind, expected_binding: Option<Option<i64>>) -> Result<bool> {
        let Rebind { old, new, link, board, at, .. } = *m;
        fn read<T: serde::de::DeserializeOwned>(
            tx: &rusqlite::Transaction,
            sql: &str,
            p: impl rusqlite::Params,
        ) -> Result<Vec<(i64, T)>> {
            let mut st = tx.prepare(sql)?;
            let rows: Vec<(i64, String)> =
                st.query_map(p, |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            rows.into_iter().map(|(k, d)| Ok((k, serde_json::from_str(&d)?))).collect()
        }
        fn save(tx: &rusqlite::Transaction, ln: &Link) -> Result<()> {
            tx.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (child) DO UPDATE SET parent = excluded.parent, closed = excluded.closed, data = excluded.data",
                params![ln.child, ln.parent, ln.closed as i64, serde_json::to_string(ln)?],
            )?;
            Ok(())
        }
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut rebound = false;
        let mut old_url = None;
        let own: Vec<(i64, Link)> = read(&tx, "SELECT rowid, data FROM links WHERE child = ?1 AND closed = 0", [old])?;
        let current_binding = own.first().map(|(_, ln)| ln.binding);
        if let Some(want_binding) = expected_binding
            && current_binding != want_binding
        {
            anyhow::bail!("the workflow link on {old} changed while moving; retry");
        }
        let mut moved_binding = None;
        if let Some((_, ln)) = own.into_iter().next() {
            if new != old {
                let dest_open: Option<i64> = tx
                    .query_row("SELECT 1 FROM links WHERE child = ?1 AND closed = 0", [new], |r| r.get(0))
                    .optional()?;
                if dest_open.is_some() {
                    anyhow::bail!("destination thread {new} already has an open workflow link");
                }
            }
            moved_binding = Some(ln.binding);
            old_url = ln.link.clone();
            let held = ln.escalation.as_ref().and_then(|e| e.handle.clone());
            Self::drop_escalation(&tx, &ln.parent, old, held.as_deref())?;
            let moved = Link {
                child: new.into(),
                link: link.map(String::from),
                last_nudge: None,
                nudges: 0,
                escalated: false,
                escalation: None,
                bad_run: None,
                failed_runs: 0,
                busy_since: None,
                busy_run: None,
                settled_at: None,
                ..ln
            };
            tx.execute("DELETE FROM links WHERE child = ?1", [old])?;
            save(&tx, &moved)?;
            tx.execute(
                "UPDATE merges_seen SET tickets =
                   (SELECT json_group_array(DISTINCT CASE WHEN value = ?1 THEN ?2 ELSE value END) FROM json_each(merges_seen.tickets))
                 WHERE observed_at >= strftime('%Y-%m-%dT%H:%M:%SZ', ?3, ?4)
                   AND EXISTS (SELECT 1 FROM json_each(merges_seen.tickets) WHERE value = ?1)",
                params![old, new, at, format!("-{} minutes", crate::dispatch_history::HISTORY_WINDOW_MINS)],
            )?;
            rebound = true;
        }
        let children: Vec<(i64, Link)> =
            read(&tx, "SELECT rowid, data FROM links WHERE parent = ?1 AND closed = 0", [old])?;
        for (_, mut ln) in children {
            ln.adopted_from.retain(|t| t != old);
            ln.adopted_from.push(old.into());
            ln.parent = new.into();
            save(&tx, &ln)?;
            rebound = true;
        }
        tx.execute(
            "INSERT INTO nodes (thread, role, at) SELECT ?2, role, ?3 FROM nodes WHERE thread = ?1
             ON CONFLICT (thread) DO UPDATE SET role = excluded.role, at = excluded.at",
            params![old, new, at],
        )?;
        let pending: Vec<(i64, Pending)> = read(&tx, "SELECT rowid, data FROM pending", [])?;
        for (_, p) in pending {
            let mut q = p.clone();
            if q.parent == old {
                q.parent = new.into();
            }
            if q.thread.as_deref() == Some(old) {
                q.thread = Some(new.into());
                q.link = link.map(String::from);
                rebound = true;
            }
            if q != p {
                tx.execute("DELETE FROM pending WHERE parent = ?1 AND label = ?2", params![p.parent, p.label])?;
                tx.execute(
                    "INSERT INTO pending (parent, label, data) VALUES (?1, ?2, ?3)
                     ON CONFLICT (parent, label) DO UPDATE SET data = excluded.data",
                    params![q.parent, q.label, serde_json::to_string(&q)?],
                )?;
            }
        }
        let cards: Vec<(i64, Value)> = read(
            &tx,
            "SELECT seq, data FROM waiting WHERE owner = ?1 AND resolved_at IS NULL AND data IS NOT NULL",
            [board],
        )?;
        for (seq, mut d) in cards {
            let ticket = d["ticket"] == old && d["move"].is_null();
            let worker = d["worker"]["thread"] == old;
            if !ticket && !worker {
                continue;
            }
            if ticket {
                d["ticket"] = Value::from(new);
            }
            if worker {
                d["worker"]["thread"] = Value::from(new);
                d["worker"]["link"] = Value::from(link);
            }
            let relink = worker || d["worker"].is_null();
            let was_ticket = old_url.as_deref().filter(|_| ticket);
            tx.execute(
                "UPDATE waiting SET data = ?2,
                 link = CASE WHEN ?4 THEN ?3 WHEN ?5 IS NOT NULL AND link = ?5 THEN ?6 ELSE link END WHERE seq = ?1",
                params![seq, d.to_string(), link, relink, was_ticket, d["worker"]["link"].as_str()],
            )?;
        }
        drop_before_move(&tx, old, at)?;
        retarget_jira_requests(&tx, old, moved_binding.map(|_| new))?;
        if moved_binding.is_some() {
            drop_before_move(&tx, new, at)?;
            tx.execute("DELETE FROM meta WHERE key = ?1", [task_binding_key(new)])?;
            tx.execute(
                "UPDATE meta SET key = ?2 WHERE key = ?1",
                params![task_binding_key(old), task_binding_key(new)],
            )?;
        }
        let plans: Vec<(i64, Value)> = read(
            &tx,
            "SELECT seq, data FROM split_plans WHERE ticket = ?1 OR EXISTS \
             (SELECT 1 FROM json_each(data, '$.launches') WHERE json_extract(value, '$.thread') = ?1)",
            [old],
        )?;
        for (seq, mut d) in plans {
            if d["ticket"] == old {
                d["ticket"] = Value::from(new);
            }
            for l in d["launches"].as_array_mut().into_iter().flatten().filter(|l| l["thread"] == old) {
                l["thread"] = Value::from(new);
                l["link"] = serde_json::json!(link.and_then(crate::split_plan::web_link));
            }
            tx.execute(
                "UPDATE split_plans SET data = ?2, ticket = CASE WHEN ticket = ?3 THEN ?4 ELSE ticket END WHERE seq = ?1",
                params![seq, d.to_string(), old, new],
            )?;
        }
        tx.execute(
            "UPDATE outbox SET to_id = ?2, to_binding = CASE WHEN ?3 THEN to_binding END, to_epoch = CASE WHEN ?3 THEN to_epoch END
             WHERE to_id = ?1 AND (?3 OR target_binding IS NULL)",
            params![old, new, moved_binding.is_some()],
        )?;
        let mut flow_changed = false;
        if let Some(b) = moved_binding {
            let old_wk = format!("{old}#{b}");
            let new_wk = format!("{new}#{b}");
            let meta_rows: Vec<(i64, String)> = {
                let mut st = tx.prepare(
                    "SELECT id, map_decision_meta FROM outbox WHERE to_id = ?1 AND map_decision_meta IS NOT NULL",
                )?;
                st.query_map([new], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
            };
            for (oid, raw_meta) in meta_rows {
                if let Ok(mut v) = serde_json::from_str::<Value>(&raw_meta)
                    && v["watcher"].as_str() == Some(old_wk.as_str())
                {
                    v["watcher"] = Value::String(new_wk.clone());
                    tx.execute("UPDATE outbox SET map_decision_meta = ?2 WHERE id = ?1", params![oid, v.to_string()])?;
                }
            }
            let run_rows: Vec<(i64, String)> = {
                let mut st = tx.prepare("SELECT seq, data FROM flow_runs ORDER BY seq")?;
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
            };
            for (seq, raw) in run_rows {
                let Ok(mut run) = serde_json::from_str::<crate::flow_run::FlowRun>(&raw) else { continue };
                if let Some(moved_notices) = run.map_notices.remove(&old_wk) {
                    let dest = run.map_notices.entry(new_wk.clone()).or_default();
                    for (child_key, sigs) in moved_notices {
                        let entry = dest.entry(child_key).or_default();
                        for sig in sigs {
                            if !entry.contains(&sig) {
                                entry.push(sig);
                            }
                        }
                    }
                    tx.execute(
                        "UPDATE flow_runs SET data = ?2 WHERE seq = ?1",
                        params![seq, serde_json::to_string(&run)?],
                    )?;
                    flow_changed = true;
                }
            }
            if flow_changed {
                tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
            }
        }
        let waits: Vec<(i64, MergeWait)> = read(&tx, "SELECT rowid, data FROM merge_waits", [])?;
        for (row, mut w) in waits.into_iter().filter(|(_, w)| w.thread.as_deref() == Some(old)) {
            w.thread = Some(new.into());
            tx.execute("UPDATE merge_waits SET data = ?2 WHERE rowid = ?1", params![row, serde_json::to_string(&w)?])?;
        }
        let seen: Vec<(i64, PrSeen)> = read(&tx, "SELECT rowid, data FROM pr_seen", [])?;
        for (row, mut p) in seen.into_iter().filter(|(_, p)| p.tickets.iter().any(|(t, _)| t == old)) {
            for (t, _) in p.tickets.iter_mut().filter(|(t, _)| t == old) {
                *t = new.into();
            }
            tx.execute("UPDATE pr_seen SET data = ?2 WHERE rowid = ?1", params![row, serde_json::to_string(&p)?])?;
        }
        if let Some((card, resolution)) = m.card {
            let resolved = tx.execute(
                "UPDATE waiting SET resolved_at = ?3, note = ?4 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![board, card, at, resolution],
            )?;
            if resolved == 0 {
                anyhow::bail!("its card was already answered");
            }
        }
        let handle = Self::msg_insert(&tx, board, board, "note", m.summary, at)?;
        let pick: Option<String> =
            tx.query_row("SELECT data FROM pool_picks WHERE seq = ?1", [m.pick], |r| r.get(0)).optional()?;
        if let Some(raw) = pick {
            let p = PickRecord {
                handle: Some(handle.clone()),
                thread: Some(new.into()),
                moved_from: Some(old.into()),
                ..serde_json::from_str(&raw)?
            };
            tx.execute(
                "UPDATE pool_picks SET handle = ?2, data = ?3 WHERE seq = ?1",
                params![m.pick, handle, serde_json::to_string(&p)?],
            )?;
            if new != old {
                let left =
                    UnfinishedMove { fork: new.into(), link: link.map(String::from), resumed: false, report: None };
                Self::write_meta_row(
                    &tx,
                    &format!("{UNFINISHED_MOVE}{old}"),
                    Some(Some(serde_json::to_string(&left)?)),
                )?;
            }
        }
        self.commit(tx)?;
        if flow_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(rebound)
    }

    pub(crate) fn adopt_links(
        &self,
        from: &str,
        to: &str,
        children: Vec<Link>,
        at: &str,
        state: AdoptionState<'_>,
    ) -> Result<Vec<String>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if from == to {
            return Ok(Vec::new());
        }
        let adopting_children = !children.is_empty();
        Self::adopt_cards_and_prs(&tx, &children, to, state)?;
        for mut ln in children {
            ln.adopted_from.retain(|t| t != from);
            ln.adopted_from.push(from.into());
            ln.parent = to.into();
            if let Some(saved) = Self::save_link(&tx, &ln)? {
                self.saved(&ln, saved);
            }
        }
        let closing = {
            let mut st = tx.prepare(
                "SELECT to_id, handle, text FROM outbox WHERE (to_id = ?1 OR (to_id = ?2 AND adopted_from = ?1)) AND
                 (text LIKE '[inspan handoff %' OR text LIKE '[inspan closed %')",
            )?;
            st.query_map([from, to], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (_, handle, text) in closing.iter().filter(|(recipient, _, _)| recipient == from) {
            let original = tx
                .query_row(
                    "UPDATE messages SET to_id = ?2 WHERE seq = ?1 RETURNING from_id, body",
                    params![handle_seq(handle), to],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?;
            if to == crate::board::BOARD {
                let (sender, body) = original
                    .as_ref()
                    .map_or((crate::wf::WATCHER, text.as_str()), |(sender, body)| (sender.as_str(), body.as_str()));
                Self::msg_insert(&tx, sender, to, "event", body, at)?;
            }
        }
        retarget_jira_requests(&tx, from, None)?;
        drop_before_move(&tx, from, at)?;
        if to == crate::board::BOARD {
            let gone: Vec<String> = {
                let mut st = tx.prepare("DELETE FROM outbox WHERE to_id = ?1 RETURNING handle")?;
                st.query_map([from], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            let unsent: Vec<String> = gone
                .into_iter()
                .filter(|h| !closing.iter().any(|(recipient, handle, _)| recipient == from && handle == h))
                .collect();
            Self::note_dropped_in(&tx, &unsent, millis(at))?;
        } else {
            if adopting_children || closing.iter().any(|(recipient, _, _)| recipient == from) {
                // An unlinked caller taking over work is a root, including on stores from before root markers.
                tx.execute(
                    "INSERT OR REPLACE INTO meta (key, value)
                     SELECT 'root_binding:' || child, coalesce(json_extract(data, '$.binding'), 0)
                     FROM links WHERE child = ?1 AND closed = 1",
                    [to],
                )?;
            }
            tx.execute(
                "UPDATE outbox SET to_id = ?2, adopted_from = ?1, to_binding = NULL, to_epoch = NULL
                 WHERE to_id = ?1 AND target_binding IS NULL",
                params![from, to],
            )?;
        }
        self.commit(tx)?;
        Ok(closing.into_iter().map(|(_, handle, _)| handle).collect())
    }

    pub fn pending_retarget(&self, from: &str, to: &str, unlinked: bool) -> Result<Vec<String>> {
        let moved: Vec<Pending> = self.pending_all()?.into_iter().filter(|p| p.parent == from).collect();
        for p in &moved {
            self.pending_remove(&p.parent, &p.label)?;
            self.pending_put(&Pending { parent: to.to_string(), unlinked, ..p.clone() })?;
        }
        Ok(moved.into_iter().map(|p| p.label).collect())
    }

    pub fn pending_mark_linked(&self, parent: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE pending SET data = json_remove(data, '$.unlinked') WHERE parent = ?1", params![parent])
        })?;
        Ok(())
    }

    pub fn waiting_open(&self, owner: &str) -> Result<Vec<WaitingItem>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT id, text, from_label, link, opened_at FROM waiting
                 WHERE owner = ?1 AND resolved_at IS NULL ORDER BY seq",
            )?;
            st.query_map([owner], |r| {
                Ok(WaitingItem { id: r.get(0)?, text: r.get(1)?, from: r.get(2)?, link: r.get(3)?, at: r.get(4)? })
            })?
            .collect()
        })
    }

    pub fn waiting_open_data(&self, owner: &str) -> Result<Vec<(WaitingItem, Option<Value>)>> {
        Ok(self.waiting_data(owner, false)?.into_iter().map(|(w, d, _, _)| (w, d)).collect())
    }

    pub fn waiting_data(&self, owner: &str, all: bool) -> Result<Vec<WaitingRow>> {
        type Row = (WaitingItem, Option<String>, Option<String>, Option<String>, i64);
        let rows: Vec<Row> = self.with(|c| {
            let mut st = c.prepare(
                "SELECT id, text, from_label, link, opened_at, data, resolved_at, note, seq FROM waiting
                 WHERE owner = ?1 AND (?2 OR resolved_at IS NULL) ORDER BY seq",
            )?;
            st.query_map(params![owner, all], |r| {
                Ok((
                    WaitingItem { id: r.get(0)?, text: r.get(1)?, from: r.get(2)?, link: r.get(3)?, at: r.get(4)? },
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })?
            .collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(w, d, at, note, seq)| (w, d.and_then(|s| serde_json::from_str(&s).ok()), at.map(|a| (a, note)), seq))
            .collect())
    }

    pub(crate) fn next_waiting_id(&self, owner: &str) -> Result<(usize, String)> {
        Self::waiting_slot(&self.lock(), owner)
    }

    fn waiting_slot(c: &Connection, owner: &str) -> Result<(usize, String)> {
        let ids = crate::wf::waiting_ids();
        let mut st = c.prepare("SELECT id FROM waiting WHERE owner = ?1 AND resolved_at IS NULL")?;
        let open = st.query_map([owner], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor: Option<String> = c
            .query_row("SELECT value FROM meta WHERE key = ?1", [format!("waiting_cursor:{owner}")], |r| r.get(0))
            .optional()?;
        let start = cursor.and_then(|s| s.parse::<usize>().ok()).map(|c| c + 1).unwrap_or(0);
        let idx = (0..ids.len()).map(|step| (start + step) % ids.len()).find(|i| !open.contains(&ids[*i])).ok_or_else(
            || anyhow::anyhow!("the waiting list is full ({} open items); resolve some first", ids.len()),
        )?;
        Ok((idx, ids[idx].clone()))
    }

    pub fn waiting_insert(&self, owner: &str, item: &WaitingItem, data: Option<&Value>) -> Result<()> {
        self.with(|c| Self::insert_waiting(c, owner, item, data))
    }

    fn insert_waiting(c: &Connection, owner: &str, item: &WaitingItem, data: Option<&Value>) -> rusqlite::Result<()> {
        c.execute(
            "INSERT INTO waiting (owner, id, text, from_label, link, opened_at, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![owner, item.id, item.text, item.from, item.link, item.at, data.map(Value::to_string)],
        )?;
        Ok(())
    }

    pub fn waiting_set_pr(&self, owner: &str, seq: i64, pr: &Value, fill: bool) -> Result<()> {
        let only = if fill { " AND json_type(data, '$.pr') IS NULL" } else { "" };
        self.with(|c| {
            c.execute(
                &format!(
                    "UPDATE waiting SET data = json_set(data, '$.pr', json(?3)) WHERE owner = ?1 AND seq = ?2{only}"
                ),
                params![owner, seq, pr.to_string()],
            )
        })?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn waiting_update_loose_pr(
        &self,
        owner: &str,
        seq: i64,
        loose_pr: &Value,
        options: &[String],
        context: Option<&str>,
        text: Option<&str>,
        handle: Option<&str>,
        body: Option<&str>,
    ) -> Result<bool> {
        let opts = serde_json::to_string(options)?;
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let n = if let Some(t) = text {
            tx.execute(
                "UPDATE waiting
                 SET text = ?6,
                     data = json_set(
                         data,
                         '$.loosePr', json(?3),
                         '$.options', json(?4),
                         '$.context', ?5,
                         '$.moves', COALESCE(json_extract(data, '$.moves'), 0) + 1
                     )
                 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![owner, seq, loose_pr.to_string(), opts, context, t],
            )?
        } else {
            tx.execute(
                "UPDATE waiting
                 SET data = json_set(
                     data,
                     '$.loosePr', json(?3),
                     '$.options', json(?4),
                     '$.context', ?5,
                     '$.moves', COALESCE(json_extract(data, '$.moves'), 0) + 1
                 )
                 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![owner, seq, loose_pr.to_string(), opts, context],
            )?
        };
        if n > 0
            && let (Some(h), Some(b)) = (handle, body)
            && let Some(msg_seq) = handle_seq(h)
        {
            tx.execute("UPDATE messages SET body = ?2 WHERE seq = ?1", params![msg_seq, b])?;
        }
        self.commit(tx)?;
        Ok(n > 0)
    }

    pub fn waiting_snooze(&self, owner: &str, seq: i64, snooze: Option<(&str, Option<&str>)>) -> Result<bool> {
        let (until, ready_when) = snooze.map_or((None, None), |(u, r)| (Some(u), r));
        let patch = serde_json::json!({"snoozedUntil": until, "readyWhen": ready_when});
        let n = self.with(|c| {
            c.execute(
                "UPDATE waiting SET data = json_patch(COALESCE(data, '{}'), ?3)
                 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![owner, seq, patch.to_string()],
            )
        })?;
        Ok(n > 0)
    }

    pub fn waiting_wake_due(&self, owner: &str, now: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare(
                "UPDATE waiting SET data = json_remove(data, '$.snoozedUntil', '$.readyWhen')
                 WHERE owner = ?1 AND resolved_at IS NULL AND json_valid(data) AND json_extract(data, '$.snoozedUntil') <= ?2
                 RETURNING id",
            )?;
            st.query_map(params![owner, now], |r| r.get(0))?.collect()
        })
    }

    fn edit_asked<R>(
        tx: &Connection,
        owner: &str,
        seq: i64,
        f: impl FnOnce(&mut Vec<Value>) -> Result<R>,
    ) -> Result<Option<R>> {
        let cur: Option<Option<String>> = tx
            .query_row(
                "SELECT json_extract(data, '$.asked') FROM waiting WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![owner, seq],
                |r| r.get(0),
            )
            .optional()?;
        let Some(cur) = cur else { return Ok(None) };
        let mut asked: Vec<Value> = cur.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let out = f(&mut asked)?;
        tx.execute(
            "UPDATE waiting SET data = json_set(COALESCE(data, '{}'), '$.asked', json(?3)) WHERE owner = ?1 AND seq = ?2",
            params![owner, seq, Value::Array(asked).to_string()],
        )?;
        Ok(Some(out))
    }

    pub fn waiting_asked_edit<R>(
        &self,
        owner: &str,
        seq: i64,
        f: impl FnOnce(&mut Vec<Value>) -> Result<R>,
    ) -> Result<Option<R>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let out = Self::edit_asked(&tx, owner, seq, f)?;
        if out.is_some() {
            self.commit(tx)?;
        }
        Ok(out)
    }

    pub fn waiting_ask_telling(
        &self,
        owner: &str,
        seq: i64,
        f: impl FnOnce(&mut Vec<Value>) -> Result<()>,
        tell: Tell<'_>,
        at: &str,
        text: impl FnOnce(&str) -> String,
    ) -> Result<Option<String>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if Self::edit_asked(&tx, owner, seq, f)?.is_none() {
            return Ok(None);
        }
        let handle = Self::msg_insert(&tx, tell.from, tell.to, tell.kind, tell.body, at)?;
        tx.execute(
            "INSERT INTO outbox (to_id, text, handle, queued, to_binding, to_epoch) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![tell.to, text(&handle), handle, at, tell.stamp.map(|s| s.binding), tell.stamp.map(|s| s.epoch)],
        )?;
        tx.execute(
            "UPDATE waiting SET data = json_set(data, '$.asked[#-1].handle', ?3) WHERE owner = ?1 AND seq = ?2",
            params![owner, seq, handle],
        )?;
        self.commit(tx)?;
        Ok(Some(handle))
    }

    pub(crate) fn merge_answers(&self) -> Result<Vec<Answered>> {
        self.with(Self::read_merge_answers)
    }

    fn read_merge_answers(c: &Connection) -> rusqlite::Result<Vec<Answered>> {
        let mut st = c.prepare("SELECT value FROM meta WHERE key GLOB ?1 ORDER BY key")?;
        let rows = st.query_map([format!("{}*", crate::merge_answer::ANSWERED)], |r| r.get::<_, String>(0))?;
        let mut answers = Vec::new();
        for row in rows {
            if let Ok(answer) = serde_json::from_str(&row?) {
                answers.push(answer);
            }
        }
        Ok(answers)
    }

    fn adopt_cards_and_prs(tx: &Connection, children: &[Link], ticket: &str, state: AdoptionState<'_>) -> Result<()> {
        let AdoptionState { cards, answers, seen_prs, heir } = state;
        for child in children {
            let raw = Self::link_rows(
                tx,
                "WHERE child = ?1 AND parent = ?2 AND closed = 0",
                params![child.child, child.parent],
            )?
            .pop();
            let Some(raw) = raw else {
                bail!("a worker changed owners during adoption; try again");
            };
            let current: Link = serde_json::from_str(&raw)?;
            if current.pr != child.pr {
                bail!("a worker changed pull requests during adoption; try again");
            }
        }
        let mut current = Self::read_merge_answers(tx)?;
        current.retain(|a| children.iter().any(|w| w.child == a.worker));
        if current != answers {
            bail!("the merge answers changed during adoption; try again");
        }
        let label = heir.map(|t| t.label.as_str());
        for card in cards {
            let link = match &card.worker {
                Some(w) => w.link.as_deref(),
                None => heir.and_then(|t| t.link.as_deref()),
            };
            Self::retarget_card(tx, crate::board::BOARD, card.seq, label.or(card.label.as_deref()), link, ticket)?;
        }
        for rec in answers {
            if tx.execute(
                "UPDATE meta SET value = json_set(value, '$.ticket', ?2)
                 WHERE key = ?1 AND json_extract(value, '$.approval') IS ?3 AND json_extract(value, '$.worker') = ?4",
                params![rec.key(), ticket, rec.approval, rec.worker],
            )? == 0
            {
                bail!("the merge answer changed during adoption; try again");
            }
            tx.execute(
                "UPDATE merge_waits SET data = json_set(data, '$.thread', ?3, '$.label', ?4)
                 WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.approval') = ?5",
                params![rec.repo, rec.pr as i64, ticket, label, rec.approval],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO pr_events (repo, pr, event, ticket, at)
                 SELECT repo, pr, event, ?3, at FROM pr_events
                 WHERE repo = ?1 AND pr = ?2 AND ticket = ?4 AND event = 'checks:' || ?5",
                params![rec.repo, rec.pr as i64, ticket, rec.ticket, rec.approval],
            )?;
        }
        if let Some(first) = children.first().filter(|w| w.parent != ticket) {
            for (repo, number) in seen_prs {
                Self::adopt_seen(tx, repo, *number, &first.parent, ticket)?;
            }
        }
        Ok(())
    }

    fn adopt_seen(tx: &Connection, repo: &str, number: u64, from: &str, to: &str) -> Result<()> {
        let raw: Option<String> = tx.query_row(
            "SELECT data FROM pr_seen WHERE repo = ?1 AND pr = ?2
             AND NOT EXISTS (SELECT 1 FROM merge_waits WHERE repo = ?1 AND pr = ?2 AND json_extract(data, '$.thread') = ?3)
             AND NOT EXISTS (SELECT 1 FROM waiting WHERE owner = ?4 AND resolved_at IS NULL
               AND json_extract(data, '$.ticket') = ?3 AND json_extract(data, '$.worker') IS NULL
               AND json_extract(data, '$.pr.repo') = ?1 AND json_extract(data, '$.pr.number') = ?2)",
            params![repo, number as i64, from, crate::board::BOARD],
            |r| r.get(0),
        ).optional()?;
        let Some(raw) = raw else { return Ok(()) };
        let mut seen: PrSeen = serde_json::from_str(&raw)?;
        let Some(pos) = seen.tickets.iter().position(|(x, _)| x == from) else { return Ok(()) };
        let (_, since) = seen.tickets.remove(pos);
        if to != crate::board::BOARD {
            match seen.tickets.iter_mut().find(|(x, _)| x == to) {
                Some((_, s)) if since.as_str() < s.as_str() => *s = since,
                Some(_) => {}
                None => seen.tickets.push((to.into(), since)),
            }
        }
        Self::put_seen(tx, &seen)
    }

    pub fn waiting_retarget(
        &self,
        owner: &str,
        seq: i64,
        from_label: Option<&str>,
        link: Option<&str>,
        ticket: &str,
    ) -> Result<()> {
        self.with(|c| Self::retarget_card(c, owner, seq, from_label, link, ticket))?;
        Ok(())
    }

    fn retarget_card(
        c: &Connection,
        owner: &str,
        seq: i64,
        from_label: Option<&str>,
        link: Option<&str>,
        ticket: &str,
    ) -> rusqlite::Result<usize> {
        c.execute(
            "UPDATE waiting SET from_label = ?3, link = ?4, \
                 data = json_set(COALESCE(data, '{}'), '$.ticket', ?5, '$.moves', \
                 COALESCE(json_extract(data, '$.moves'), 0) + (json_extract(data, '$.ticket') IS NOT ?5)) \
                 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
            params![owner, seq, from_label, link, ticket],
        )
    }

    pub fn waiting_resolve_seq(&self, owner: &str, seq: i64, note: Option<&str>, at: &str) -> Result<bool> {
        self.with(|c| Self::resolve_seq(c, owner, seq, note, at)).map(|n| n > 0)
    }

    pub fn waiting_resolve_replied(&self, owner: &str, seq: i64, note: &str, at: &str, reply: &str) -> Result<bool> {
        let n = self.with(|c| {
            c.execute(
                "UPDATE waiting SET resolved_at = ?3, note = ?4, data = json_set(COALESCE(data, '{}'), '$.reply', ?5) \
                 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                params![owner, seq, at, note, reply],
            )
        })?;
        Ok(n > 0)
    }

    pub fn waiting_resolved_by_id(&self, owner: &str, id: &str) -> Result<Vec<WaitingRow>> {
        type Row = (WaitingItem, Option<String>, String, Option<String>, i64);
        let rows: Vec<Row> = self.with(|c| {
            let mut st = c.prepare(
                "SELECT id, text, from_label, link, opened_at, data, resolved_at, note, seq FROM waiting
                 WHERE owner = ?1 AND id = ?2 AND resolved_at IS NOT NULL ORDER BY seq DESC LIMIT 50",
            )?;
            st.query_map(params![owner, id], |r| {
                Ok((
                    WaitingItem { id: r.get(0)?, text: r.get(1)?, from: r.get(2)?, link: r.get(3)?, at: r.get(4)? },
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })?
            .collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(w, d, at, note, seq)| (w, d.and_then(|s| serde_json::from_str(&s).ok()), Some((at, note)), seq))
            .collect())
    }

    const UNREVIVE: &str = "UPDATE waiting SET data = json_set(data, '$.gateMoved', json('true')) \
         WHERE owner = ?1 AND resolved_at >= ?2 AND json_extract(data, '$.reply') IS NOT NULL \
         AND json_extract(data, '$.kind') = 'gate' AND json_extract(data, '$.gateMoved') IS NOT 1 AND ";

    pub fn waiting_unrevive(&self, owner: &str, thread: &str, since: &str) -> Result<usize> {
        let sql = format!(
            "{}(json_extract(data, '$.worker.thread') = ?3 \
             OR (json_extract(data, '$.ticket') = ?3 AND json_extract(data, '$.worker.thread') IS NULL))",
            Self::UNREVIVE
        );
        self.with(|c| c.execute(&sql, params![owner, since, thread]))
    }

    pub fn waiting_insert_replacing(
        &self,
        owner: &str,
        item: &WaitingItem,
        data: Option<&Value>,
        pr: (&str, u64),
        since: &str,
    ) -> Result<usize> {
        let sql = format!(
            "{}json_extract(data, '$.worker') IS NULL AND json_extract(data, '$.pr.ready') = 1 \
             AND json_extract(data, '$.pr.repo') = ?3 AND json_extract(data, '$.pr.number') = ?4",
            Self::UNREVIVE
        );
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO waiting (owner, id, text, from_label, link, opened_at, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![owner, item.id, item.text, item.from, item.link, item.at, data.map(Value::to_string)],
        )?;
        let marked = tx.execute(&sql, params![owner, since, pr.0, pr.1 as i64])?;
        self.commit(tx)?;
        Ok(marked)
    }

    pub fn waiting_revive(
        &self,
        owner: &str,
        seq: i64,
        (was, note): (&str, &str),
        item: &WaitingItem,
        data: &Value,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let marked = tx.execute(
            "UPDATE waiting SET note = ?4 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NOT NULL AND note = ?3",
            params![owner, seq, was, note],
        )?;
        let open: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM waiting WHERE owner = ?1 AND id = ?2 AND resolved_at IS NULL)",
            params![owner, item.id],
            |r| r.get(0),
        )?;
        if marked == 0 || open {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO waiting (owner, id, text, from_label, link, opened_at, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![owner, item.id, item.text, item.from, item.link, item.at, data.to_string()],
        )?;
        self.commit(tx)?;
        Ok(true)
    }

    fn resolve_seq(c: &Connection, owner: &str, seq: i64, note: Option<&str>, at: &str) -> rusqlite::Result<usize> {
        c.execute(
            "UPDATE waiting SET resolved_at = ?3, note = ?4 WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
            params![owner, seq, at, note],
        )
    }

    pub fn waiting_resolve_releasing(
        &self,
        owner: &str,
        seqs: &[i64],
        tickets: &[&str],
        note: &str,
        at: &str,
    ) -> Result<usize> {
        let release = "UPDATE links SET data = json_set(data, '$.gate', NULL, '$.gateSince', NULL, '$.gatePr', NULL) \
                       WHERE child = ?1 AND closed = 0 AND json_extract(data, '$.gate') = 'merge' \
                       AND NOT EXISTS (SELECT 1 FROM waiting w WHERE w.owner = ?2 AND w.resolved_at IS NULL \
                       AND json_extract(w.data, '$.kind') = 'gate' AND json_extract(w.data, '$.ticket') = ?1 \
                       AND json_extract(w.data, '$.worker') IS NULL)";
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut resolved = 0;
        for seq in seqs {
            resolved += Self::resolve_seq(&tx, owner, *seq, Some(note), at)?;
        }
        for ticket in tickets {
            tx.execute(release, params![ticket, owner])?;
        }
        self.commit(tx)?;
        Ok(resolved)
    }

    pub fn waiting_resolve(&self, owner: &str, id: &str, note: Option<&str>, at: &str) -> Result<Option<String>> {
        self.with(|c| {
            let text: Option<String> = c
                .query_row(
                    "SELECT text FROM waiting WHERE owner = ?1 AND id = ?2 AND resolved_at IS NULL",
                    params![owner, id],
                    |r| r.get(0),
                )
                .optional()?;
            if text.is_some() {
                c.execute(
                    "UPDATE waiting SET resolved_at = ?3, note = ?4 WHERE owner = ?1 AND id = ?2 AND resolved_at IS NULL",
                    params![owner, id, at, note],
                )?;
            }
            Ok(text)
        })
    }

    pub fn ask_launch_put(&self, a: &AskLaunch) -> Result<()> {
        let data = serde_json::to_string(a)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO ask_launches (request, data) VALUES (?1, ?2)
                 ON CONFLICT (request) DO UPDATE SET data = excluded.data",
                params![a.client_request_id, data],
            )
        })?;
        Ok(())
    }

    /// Reserve an Ask launch only while a matching `board_themes` row still exists, in one
    /// immediate transaction, so a concurrent `board_theme_batch_cancelling` cannot drop the
    /// session before the launch row lands.
    pub fn ask_launch_put_if_theme(
        &self,
        kind: &str,
        id: &str,
        a: &AskLaunch,
        check: impl FnOnce(&LayoutRow) -> bool,
    ) -> Result<bool> {
        let data = serde_json::to_string(a)?;
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let row: Option<LayoutRow> = tx
            .query_row(
                "SELECT kind, id, data, updated_at FROM board_themes WHERE kind = ?1 AND id = ?2",
                params![kind, id],
                |r| Ok(LayoutRow { kind: r.get(0)?, id: r.get(1)?, data: r.get(2)?, updated_at: r.get(3)? }),
            )
            .optional()?;
        if !row.as_ref().is_some_and(check) {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO ask_launches (request, data) VALUES (?1, ?2)
             ON CONFLICT (request) DO UPDATE SET data = excluded.data",
            params![a.client_request_id, data],
        )?;
        tx.execute("INSERT OR IGNORE INTO theme_launches (request) VALUES (?1)", [&a.client_request_id])?;
        self.commit(tx)?;
        Ok(true)
    }

    pub fn scratch_launch_waiting(&self, kind: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS (SELECT 1 FROM ask_launches WHERE json_extract(data, '$.scratch.kind') = ?1)",
                [kind],
                |r| r.get(0),
            )
        })
    }

    pub fn ask_launch_remove(&self, request: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM ask_launches WHERE request = ?1", [request]))? > 0)
    }

    pub fn ask_launch_refund(&self, request: &str) -> Result<bool> {
        self.ask_launch_refund_settling(request, None)
    }

    fn ask_launch_refund_in(tx: &rusqlite::Transaction, request: &str) -> Result<Option<AskLaunch>> {
        let raw: Option<String> =
            tx.query_row("SELECT data FROM ask_launches WHERE request = ?1", [request], |r| r.get(0)).optional()?;
        let Some(a) = raw.map(|s| serde_json::from_str::<AskLaunch>(&s)).transpose()? else { return Ok(None) };
        if let Some(h) = &a.pick {
            rollback_pick(tx, h.seq, &h.pool, &h.debit)?;
        }
        tx.execute("DELETE FROM ask_launches WHERE request = ?1", [request])?;
        Ok(Some(a))
    }

    fn cancel_theme_launch_in(tx: &rusqlite::Transaction, request: &str) -> Result<()> {
        use sha2::{Digest, Sha256};
        let refunded = Self::ask_launch_refund_in(tx, request)?;
        if tx.execute("DELETE FROM theme_launches WHERE request = ?1 AND sends = 0", [request])? > 0 {
            return Ok(());
        }
        if tx.execute("UPDATE theme_launches SET cancelled = 1 WHERE request = ?1", [request])? == 0
            && let Some(launch) = refunded
        {
            let digest = Sha256::digest(launch.request["message"].as_str().unwrap_or_default().trim());
            tx.execute(
                "INSERT INTO theme_launches (request, cancelled, legacy_digest) VALUES (?1, 1, ?2)",
                params![request, digest.as_slice()],
            )?;
        }
        Ok(())
    }

    pub(crate) fn begin_theme_dispatch(
        &self,
        request: &str,
        namespace: Option<&str>,
        expected_thread: Option<&str>,
        retry: bool,
        initial: bool,
    ) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute(
                "UPDATE theme_launches SET namespace = ?2, expected_thread = ?3, sends = sends + ?4
                 WHERE request = ?1 AND cancelled = 0
                 AND EXISTS(SELECT 1 FROM ask_launches WHERE request = ?1)
                 AND (sends = 0 OR namespace IS ?2 OR (?5 AND sends = 1))",
                params![request, namespace, expected_thread, !retry, retry && initial],
            )
        })? == 1)
    }

    pub(crate) fn theme_launch_target(&self, request: &str) -> Result<Option<(Option<String>, Option<String>)>> {
        self.with(|c| {
            c.query_row(
                "SELECT namespace, expected_thread FROM theme_launches WHERE request = ?1 AND cancelled = 0",
                [request],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })
    }

    pub(crate) fn ask_for_resend(&self, request: &str) -> Result<Option<(AskLaunch, bool)>> {
        let raw: Option<(String, bool)> = self.with(|c| {
            c.query_row(
                "SELECT data, EXISTS(SELECT 1 FROM board_themes
                 WHERE kind = 'session' AND json_extract(data, '$.launch') = ?1)
                 FROM ask_launches WHERE request = ?1",
                [request],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?;
        raw.map(|(data, theme)| Ok((serde_json::from_str(&data)?, theme))).transpose()
    }

    pub(crate) fn cancelled_theme_launches(&self, at: &str, limit: usize) -> Result<Vec<CancelledThemeLaunch>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT seq, request, namespace, legacy_digest, expected_thread FROM theme_launches
                 WHERE cancelled = 1 AND retry_at <= ?1 ORDER BY seq LIMIT ?2",
            )?;
            st.query_map(params![at, limit as i64], |r| {
                Ok(CancelledThemeLaunch {
                    seq: r.get(0)?,
                    request: r.get(1)?,
                    namespace: r.get(2)?,
                    legacy_digest: r.get(3)?,
                    expected_thread: r.get(4)?,
                })
            })?
            .collect()
        })
    }

    pub(crate) fn retry_theme_launch(&self, seq: i64, at: &str) -> Result<()> {
        self.with(|c| c.execute(
            "INSERT OR REPLACE INTO theme_launches (request, namespace, sends, cancelled, legacy_digest, expected_thread, retry_at)
             SELECT request, namespace, sends, cancelled, legacy_digest, expected_thread, ?2 FROM theme_launches WHERE seq = ?1",
            params![seq, at],
        ))?;
        Ok(())
    }

    pub(crate) fn clear_rejected_theme_launch(&self, seq: i64) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM theme_launches WHERE seq = ?1 AND cancelled = 1", [seq]))?;
        Ok(())
    }

    pub fn ask_launch_refund_settling(&self, request: &str, settled: Option<&Value>) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if Self::ask_launch_refund_in(&tx, request)?.is_none() {
            return Ok(false);
        }
        // A refusal of a resend says nothing about the earlier dispatch.
        tx.execute("DELETE FROM theme_launches WHERE request = ?1 AND cancelled = 0 AND sends <= 1", [request])?;
        if let Some(data) = settled {
            tx.execute("INSERT INTO asks (thread, open, data) VALUES ('', 0, ?1)", [data.to_string()])?;
        }
        self.commit(tx)?;
        Ok(true)
    }

    pub fn ask_launch_get(&self, request: &str) -> Result<Option<AskLaunch>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT data FROM ask_launches WHERE request = ?1", [request], |r| r.get(0)).optional()
        })?;
        raw.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
    }

    pub fn ask_launch_state(&self, request: &str) -> Result<AskLaunchState> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let pending: Option<i64> =
            tx.query_row("SELECT 1 FROM ask_launches WHERE request = ?1", [request], |r| r.get(0)).optional()?;
        if pending.is_some() {
            return Ok(AskLaunchState::Pending);
        }
        if let Some((seq, data)) = Self::ask_of_request_in(&tx, request)? {
            return Ok(AskLaunchState::AlreadyRecorded(seq, data));
        }
        Ok(AskLaunchState::Cancelled)
    }

    /// Delete an unbound theme session row only when its launch is neither still pending in
    /// `ask_launches` nor already recorded in `asks`, in one immediate transaction.
    pub fn drop_theme_session_if_unlaunched(&self, kind: &str, id: &str, request: &str) -> Result<AskLaunchState> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let pending: Option<i64> =
            tx.query_row("SELECT 1 FROM ask_launches WHERE request = ?1", [request], |r| r.get(0)).optional()?;
        if pending.is_some() {
            return Ok(AskLaunchState::Pending);
        }
        if let Some((seq, data)) = Self::ask_of_request_in(&tx, request)? {
            return Ok(AskLaunchState::AlreadyRecorded(seq, data));
        }
        if tx.execute(
            "DELETE FROM board_themes WHERE kind = ?1 AND id = ?2 AND json_extract(data, '$.thread') IS NULL",
            params![kind, id],
        )? > 0
        {
            Self::cancel_theme_launch_in(&tx, request)?;
        }
        self.commit(tx)?;
        Ok(AskLaunchState::Cancelled)
    }

    pub fn ask_launches(&self) -> Result<Vec<AskLaunch>> {
        let raws: Vec<String> = self.with(|c| {
            let mut st = c.prepare("SELECT data FROM ask_launches ORDER BY rowid")?;
            st.query_map([], |r| r.get(0))?.collect()
        })?;
        raws.iter().map(|s| Ok(serde_json::from_str(s)?)).collect()
    }

    pub fn jira_request_open(&self, ask: &JiraAsk<'_>, cap: usize) -> Result<JiraOpened> {
        let (requests, answers) = (ask.kind.requests(), ask.kind.answers());
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let answered: Option<String> = tx
            .query_row(
                &format!(
                    "SELECT data FROM {answers} WHERE site = ?1 AND key = ?2 AND at > ?3 \
                     AND coalesce(json_extract(data, '$.shape'), 0) >= ?4"
                ),
                params![ask.site, ask.key, ask.answered_after, ask.shape],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(raw) = answered {
            return Ok(JiraOpened::Answered(raw));
        }
        let open: Option<String> = tx
            .query_row(
                &format!("SELECT data FROM {requests} WHERE site = ?1 AND key = ?2"),
                params![ask.site, ask.key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(raw) = open {
            return Ok(JiraOpened::Open(serde_json::from_str(&raw)?));
        }
        let held: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {requests}"), [], |r| r.get(0))?;
        if held as usize >= cap {
            return Ok(JiraOpened::Full);
        }
        tx.execute(
            &format!("INSERT INTO {requests} (site, key, data) VALUES (?1, ?2, '')"),
            params![ask.site, ask.key],
        )?;
        let seq = tx.last_insert_rowid();
        let req = JiraRequest {
            id: format!("{}{seq}", ask.kind.prefix()),
            site: ask.site.into(),
            key: ask.key.into(),
            url: ask.url.into(),
            thread: ask.thread.into(),
            binding: ask.binding,
            epoch: ask.epoch,
            asked_at: ask.at.into(),
            sent_at: ask.sent_at,
            handle: None,
        };
        tx.execute(
            &format!("UPDATE {requests} SET data = ?2 WHERE seq = ?1"),
            params![seq, serde_json::to_string(&req)?],
        )?;
        self.commit(tx)?;
        Ok(JiraOpened::New(req))
    }

    pub fn jira_request_sent(&self, id: &str, handle: &str, at: i64) -> Result<bool> {
        let Some((kind, seq)) = jira_request_seq(id) else { return Ok(false) };
        let requests = kind.requests();
        let marked = self.with(|c| {
            c.execute(
                &format!(
                    "UPDATE {requests} SET data = json_set(data, '$.sentAt', ?2)
                     WHERE seq = ?1 AND json_extract(data, '$.handle') = ?3
                     AND EXISTS (SELECT 1 FROM outbox
                                 WHERE outbox.handle = ?3 AND outbox.to_id = json_extract({requests}.data, '$.thread'))"
                ),
                params![seq, at, handle],
            )
        })?;
        Ok(marked > 0)
    }

    pub fn jira_request_get(&self, id: &str) -> Result<Option<JiraRequest>> {
        let Some((kind, seq)) = jira_request_seq(id) else { return Ok(None) };
        let raw: Option<String> = self.with(|c| {
            c.query_row(&format!("SELECT data FROM {} WHERE seq = ?1", kind.requests()), [seq], |r| r.get(0)).optional()
        })?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub fn jira_request_queue(&self, id: &str, after: Option<&str>, wake: &OutboxItem, at: i64) -> Result<bool> {
        let Some((kind, seq)) = jira_request_seq(id) else { return Ok(false) };
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let marked = tx.execute(
            &format!(
                "UPDATE {} SET data = json_set(data, '$.sentAt', ?2, '$.handle', ?3)
                 WHERE seq = ?1 AND json_extract(data, '$.handle') IS ?4",
                kind.requests()
            ),
            params![seq, at, wake.handle, after],
        )?;
        if marked == 0 {
            return Ok(false);
        }
        tx.execute(
            &format!(
                "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, to_binding, to_epoch)
                 SELECT ?1, ?2, ?3, ?4, 0, json_extract(data, '$.binding'), json_extract(data, '$.epoch') FROM {} WHERE seq = ?5",
                kind.requests()
            ),
            params![wake.to, wake.text, wake.handle, wake.queued, seq],
        )?;
        self.commit(tx)?;
        Ok(true)
    }

    pub fn jira_request_drop(&self, id: &str) -> Result<bool> {
        let Some((kind, seq)) = jira_request_seq(id) else { return Ok(false) };
        self.drop_jira_request(kind, seq)
    }

    pub fn jira_request_drop_for(&self, kind: JiraKind, site: &str, key: &str) -> Result<bool> {
        let seq: Option<i64> = self.with(|c| {
            c.query_row(
                &format!("SELECT seq FROM {} WHERE site = ?1 AND key = ?2", kind.requests()),
                [site, key],
                |r| r.get(0),
            )
            .optional()
        })?;
        seq.map_or(Ok(false), |seq| self.drop_jira_request(kind, seq))
    }

    fn drop_jira_request(&self, kind: JiraKind, seq: i64) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> = tx
            .query_row(&format!("DELETE FROM {} WHERE seq = ?1 RETURNING data", kind.requests()), [seq], |r| r.get(0))
            .optional()?;
        let Some(raw) = raw else { return Ok(false) };
        if let Some(handle) = serde_json::from_str::<JiraRequest>(&raw)?.handle {
            tx.execute("DELETE FROM outbox WHERE handle = ?1", [handle])?;
        }
        self.commit(tx)?;
        Ok(true)
    }

    pub fn jira_requests(&self) -> Result<Vec<JiraRequest>> {
        let mut all = Vec::new();
        for kind in [JiraKind::Read, JiraKind::Search] {
            let rows: Vec<String> = self.with(|c| {
                let mut st = c.prepare(&format!("SELECT data FROM {} ORDER BY seq", kind.requests()))?;
                st.query_map([], |r| r.get(0))?.collect()
            })?;
            for row in rows {
                all.push(serde_json::from_str(&row)?);
            }
        }
        Ok(all)
    }

    pub fn jira_answer_get(&self, kind: JiraKind, site: &str, key: &str) -> Result<Option<(i64, String)>> {
        self.with(|c| {
            c.query_row(
                &format!("SELECT at, data FROM {} WHERE site = ?1 AND key = ?2", kind.answers()),
                [site, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })
    }

    pub fn jira_cloud_id(&self, site: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row("SELECT cloud_id FROM jira_cloud_ids WHERE site = ?1", [site], |r| r.get(0)).optional()
        })
    }

    pub fn jira_cloud_id_bind(&self, site: &str, cloud_id: &str, at: i64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO jira_cloud_ids (site, cloud_id, at) VALUES (?1, ?2, ?3) ON CONFLICT (site) DO NOTHING",
                params![site, cloud_id, at],
            )
        })?;
        Ok(())
    }

    pub fn jira_answer_drop(&self, kind: JiraKind, site: &str, key: &str) -> Result<()> {
        self.with(|c| c.execute(&format!("DELETE FROM {} WHERE site = ?1 AND key = ?2", kind.answers()), [site, key]))?;
        Ok(())
    }

    pub fn jira_answer_drop_if(&self, kind: JiraKind, site: &str, key: &str, data: &str) -> Result<()> {
        let sql = format!("DELETE FROM {} WHERE site = ?1 AND key = ?2 AND data = ?3", kind.answers());
        self.with(|c| c.execute(&sql, [site, key, data]))?;
        Ok(())
    }

    pub fn jira_answer_expire_if(&self, kind: JiraKind, site: &str, key: &str, data: &str) -> Result<bool> {
        let sql = format!("UPDATE {} SET at = 0 WHERE site = ?1 AND key = ?2 AND data = ?3", kind.answers());
        Ok(self.with(|c| c.execute(&sql, [site, key, data]))? > 0)
    }

    pub fn jira_answer_apply(&self, id: &str, at: i64, data: &str, cap: usize) -> Result<JiraApplied> {
        let Some((kind, seq)) = jira_request_seq(id) else { return Ok(JiraApplied::Gone) };
        let answers = kind.answers();
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let taken: Option<String> = tx
            .query_row(&format!("DELETE FROM {} WHERE seq = ?1 RETURNING data", kind.requests()), [seq], |r| r.get(0))
            .optional()?;
        let Some(taken) = taken else { return Ok(JiraApplied::Gone) };
        let req: JiraRequest = serde_json::from_str(&taken)?;
        if let Some(handle) = &req.handle {
            tx.execute("DELETE FROM outbox WHERE handle = ?1", [handle])?;
        }
        let bound: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM links WHERE child = ?1 AND closed = 0
             AND coalesce(json_extract(data, '$.binding'), 0) = ?2)",
            params![req.thread, req.binding],
            |r| r.get(0),
        )?;
        if !bound {
            self.commit(tx)?;
            return Ok(JiraApplied::Unbound);
        }
        tx.execute(
            &format!(
                "INSERT INTO {answers} (site, key, at, data) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (site, key) DO UPDATE SET at = excluded.at, data = excluded.data"
            ),
            params![req.site, req.key, at, data],
        )?;
        tx.execute(
            &format!(
                "DELETE FROM {answers} WHERE rowid NOT IN (SELECT rowid FROM {answers} ORDER BY at DESC LIMIT ?1)"
            ),
            [cap as i64],
        )?;
        self.commit(tx)?;
        Ok(JiraApplied::Taken)
    }

    pub fn split_plan_add(&self, ticket: &str, at: &str, data: &Value) -> Result<i64> {
        let data = serde_json::to_string(data)?;
        self.with(|c| {
            c.execute("INSERT INTO split_plans (ticket, at, data) VALUES (?1, ?2, ?3)", params![ticket, at, data])?;
            let seq = c.last_insert_rowid();
            c.execute(
                "DELETE FROM split_plans WHERE seq <= ?1 \
                 AND ticket NOT IN (SELECT child FROM links WHERE closed = 0)",
                [seq - KEEP_SPLIT_PLANS],
            )?;
            Ok(seq)
        })
    }

    pub fn ticket_launch_put(&self, launch: &str, data: &Value) -> Result<()> {
        let data = serde_json::to_string(data)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO ticket_launches (launch, data) VALUES (?1, ?2) \
                 ON CONFLICT (launch) DO UPDATE SET data = excluded.data",
                params![launch, data],
            )?;
            c.execute(
                "DELETE FROM ticket_launches WHERE seq <= (SELECT MAX(seq) FROM ticket_launches) - ?1 \
                 AND launch NOT IN (SELECT json_extract(data, '$.launchId') FROM links \
                 WHERE closed = 0 AND json_extract(data, '$.launchId') IS NOT NULL)",
                [KEEP_SPLIT_PLANS],
            )?;
            Ok(())
        })
    }

    pub fn ticket_launch_get(&self, launch: &str) -> Result<Option<Value>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT data FROM ticket_launches WHERE launch = ?1", [launch], |r| r.get(0)).optional()
        })?;
        raw.map(|d| Ok(serde_json::from_str(&d)?)).transpose()
    }

    pub fn split_plan_get(&self, seq: i64) -> Result<Option<(String, Value)>> {
        let row: Option<(String, String)> = self.with(|c| {
            c.query_row("SELECT ticket, data FROM split_plans WHERE seq = ?1", [seq], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })?;
        row.map(|(t, d)| Ok((t, serde_json::from_str(&d)?))).transpose()
    }

    pub fn split_plan_latest(&self, ticket: &str) -> Result<Option<(i64, Value)>> {
        let row: Option<(i64, String)> = self.with(|c| {
            c.query_row(
                "SELECT seq, data FROM split_plans WHERE ticket = ?1 ORDER BY seq DESC LIMIT 1",
                [ticket],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?;
        row.map(|(s, d)| Ok((s, serde_json::from_str(&d)?))).transpose()
    }

    pub fn split_plan_update(&self, seq: i64, change: impl FnOnce(&mut Value) -> Result<()>) -> Result<Value> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> =
            tx.query_row("SELECT data FROM split_plans WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(raw) = raw else { bail!("no split plan p{seq}") };
        let mut data: Value = serde_json::from_str(&raw)?;
        change(&mut data)?;
        tx.execute("UPDATE split_plans SET data = ?2 WHERE seq = ?1", params![seq, serde_json::to_string(&data)?])?;
        self.commit(tx)?;
        Ok(data)
    }

    pub fn split_plan_note_message(&self, seq: i64, handle: &str) -> Result<()> {
        self.split_plan_update(seq, |d| {
            let Some(o) = d.as_object_mut() else { bail!("split plan p{seq} is not an object") };
            let list = o.entry("messages").or_insert_with(|| Value::Array(Vec::new()));
            if let Some(a) = list.as_array_mut() {
                a.push(Value::String(handle.to_string()));
                let extra = a.len().saturating_sub(MAX_PLAN_MESSAGES);
                a.drain(..extra);
            }
            Ok(())
        })?;
        Ok(())
    }

    pub fn split_plan_of_message(&self, handle: &str) -> Result<Option<i64>> {
        self.with(|c| {
            c.query_row(
                "SELECT seq FROM split_plans WHERE EXISTS \
                 (SELECT 1 FROM json_each(data, '$.messages') WHERE value = ?1) ORDER BY seq DESC LIMIT 1",
                [handle],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub fn split_plan_note_run(&self, ticket: &str, launch: &str, run: &str) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let rows: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM split_plans WHERE ticket = ?1 ORDER BY seq DESC")?;
            st.query_map([ticket], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (seq, raw) in rows {
            let mut data: Value = serde_json::from_str(&raw)?;
            let Some(held) = data["reserved"]
                .as_array_mut()
                .and_then(|r| r.iter_mut().find(|x| x["launchId"] == launch && x["runId"].is_null()))
            else {
                continue;
            };
            held["runId"] = Value::String(run.to_string());
            tx.execute("UPDATE split_plans SET data = ?2 WHERE seq = ?1", params![seq, serde_json::to_string(&data)?])?;
            self.commit(tx)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn launch_after_remove(&self, thread: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM launch_after WHERE thread = ?1", [thread]))? > 0)
    }

    pub fn launch_after_put(&self, thread: &str, queued: &LaunchAfter) -> Result<()> {
        let data = serde_json::to_string(queued)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO launch_after (thread, data) VALUES (?1, ?2)
                 ON CONFLICT (thread) DO UPDATE SET data = excluded.data",
                params![thread, data],
            )
        })?;
        Ok(())
    }

    pub fn launch_after_get(&self, thread: &str) -> Result<Option<LaunchAfter>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT data FROM launch_after WHERE thread = ?1", [thread], |r| r.get(0)).optional()
        })?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub fn launch_after_retry(&self, thread: &str, tries: u32, left: &AfterLaunch) -> Result<Option<u32>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> =
            tx.query_row("SELECT data FROM launch_after WHERE thread = ?1", [thread], |r| r.get(0)).optional()?;
        let Some(mut q) = raw.map(|s| serde_json::from_str::<LaunchAfter>(&s)).transpose()? else { return Ok(None) };
        q.attempts += 1;
        q.after = left.clone();
        if q.attempts >= tries {
            tx.execute("DELETE FROM launch_after WHERE thread = ?1", [thread])?;
        } else {
            tx.execute(
                "UPDATE launch_after SET data = ?2 WHERE thread = ?1",
                params![thread, serde_json::to_string(&q)?],
            )?;
        }
        self.commit(tx)?;
        Ok(Some(q.attempts))
    }

    pub fn launch_after_all(&self) -> Result<Vec<(String, LaunchAfter)>> {
        let rows: Vec<(String, String)> = self.with(|c| {
            let mut st = c.prepare("SELECT thread, data FROM launch_after ORDER BY rowid")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        rows.into_iter().map(|(t, d)| Ok((t, serde_json::from_str(&d)?))).collect()
    }

    pub fn thread_launch_context(&self, thread: &str) -> Result<(Option<String>, Option<Identity>)> {
        let (link_raw, pending_raws): (Option<String>, Vec<String>) = self.with(|c| {
            let link_raw: Option<String> =
                c.query_row("SELECT data FROM links WHERE child = ?1", [thread], |r| r.get(0)).optional()?;
            if link_raw.is_some() {
                return Ok((link_raw, Vec::new()));
            }
            let mut st = c.prepare("SELECT data FROM pending ORDER BY rowid")?;
            let rows = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
            Ok((None, rows))
        })?;
        if let Some(raw) = link_raw {
            let ln: Link = serde_json::from_str(&raw)?;
            return Ok((ln.link, Some(ln.identity)));
        }
        for raw in pending_raws {
            let p: Pending = serde_json::from_str(&raw)?;
            if p.thread.as_deref() == Some(thread) {
                return Ok((p.link, Some(p.identity)));
            }
        }
        Ok((None, None))
    }

    pub fn self_settle_put(&self, thread: &str, pending: &SelfSettle) -> Result<()> {
        let data = serde_json::to_string(pending)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO self_settles (thread, data) VALUES (?1, ?2)
                 ON CONFLICT (thread) DO UPDATE SET data = excluded.data",
                params![thread, data],
            )
        })?;
        Ok(())
    }

    pub fn self_settle_remove(&self, thread: &str, pending: &SelfSettle) -> Result<bool> {
        let data = serde_json::to_string(pending)?;
        Ok(self
            .with(|c| c.execute("DELETE FROM self_settles WHERE thread = ?1 AND data = ?2", params![thread, data]))?
            > 0)
    }

    pub fn self_settle_drop(&self, thread: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM self_settles WHERE thread = ?1", [thread]))? > 0)
    }

    pub fn self_settles(&self) -> Result<Vec<(String, SelfSettle)>> {
        let rows: Vec<(String, String)> = self.with(|c| {
            let mut st = c.prepare("SELECT thread, data FROM self_settles ORDER BY rowid")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        rows.into_iter().map(|(t, d)| Ok((t, serde_json::from_str(&d)?))).collect()
    }

    fn ask_launch_finish_in(
        tx: &rusqlite::Transaction,
        request: &str,
        thread: &str,
        data: &Value,
        brief: Option<&UnsentBrief>,
    ) -> Result<Option<i64>> {
        if brief.is_some() {
            tx.execute(
                "UPDATE pool_picks SET data = json_set(data, '$.thread', ?2)
                 WHERE seq = (SELECT json_extract(data, '$.pick.seq') FROM ask_launches WHERE request = ?1)
                   AND json_extract(data, '$.thread') IS NULL",
                params![request, thread],
            )?;
        }
        let removed = tx.execute("DELETE FROM ask_launches WHERE request = ?1", [request])?;
        if removed != 1 {
            return Ok(None);
        }
        tx.execute("DELETE FROM theme_launches WHERE request = ?1 AND cancelled = 0", [request])?;
        tx.execute(
            "INSERT INTO asks (thread, open, data, brief, brief_request) VALUES (?1, 1, ?2, ?3, ?4)",
            params![thread, data.to_string(), brief.map(|b| &b.brief), brief.map(|b| &b.send_request_id)],
        )?;
        Ok(Some(tx.last_insert_rowid()))
    }

    pub fn ask_launch_finish(
        &self,
        request: &str,
        thread: &str,
        data: &Value,
        brief: Option<&UnsentBrief>,
    ) -> Result<Option<i64>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let seq = Self::ask_launch_finish_in(&tx, request, thread, data, brief)?;
        self.commit(tx)?;
        Ok(seq)
    }

    pub fn ask_launch_finish_with_theme(
        &self,
        request: &str,
        thread: &str,
        data: &Value,
        brief: Option<&UnsentBrief>,
        at: &str,
        theme_write: impl FnOnce(&[LayoutRow]) -> Result<Option<(String, String, String)>>,
    ) -> Result<AskLaunchFinish> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(seq) = Self::ask_launch_finish_in(&tx, request, thread, data, brief)? else {
            return Ok(match Self::ask_of_request_in(&tx, request)? {
                Some((seq, existing)) => AskLaunchFinish::AlreadyRecorded(seq, existing),
                None => AskLaunchFinish::Cancelled,
            });
        };
        let rows = Self::board_rows_in(&tx, BoardTable::Themes)?;
        if let Some((kind, id, row_data)) = theme_write(&rows)? {
            tx.execute(
                "INSERT INTO board_themes (kind, id, data, updated_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (kind, id) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at",
                params![kind, id, row_data, at],
            )?;
        }
        self.commit(tx)?;
        Ok(AskLaunchFinish::Recorded(seq))
    }

    pub fn ask_insert_closed(&self, data: &Value) -> Result<i64> {
        self.with(|c| {
            c.execute("INSERT INTO asks (thread, open, data) VALUES ('', 0, ?1)", [data.to_string()])?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn ask_insert(&self, thread: &str, data: &Value) -> Result<i64> {
        self.with(|c| {
            c.execute("INSERT INTO asks (thread, open, data) VALUES (?1, 1, ?2)", params![thread, data.to_string()])?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn launch_resolve_of_request(&self, request: &str) -> Result<Option<(i64, Value)>> {
        let row: Option<(i64, String)> = self.with(|c| {
            c.query_row(
                &format!(
                    "SELECT seq, data FROM asks WHERE {LAUNCH_ASK} AND json_extract(data, '$.clientRequestId') = ?1 \
                     ORDER BY seq DESC LIMIT 1"
                ),
                [request],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?;
        row.map(|(seq, d)| Ok((seq, serde_json::from_str(&d)?))).transpose()
    }

    pub fn ask_update(&self, seq: i64, open: bool, data: &Value) -> Result<()> {
        self.with(|c| {
            c.execute(
                &format!("UPDATE asks SET open = ?2, data = ?3, {KEEP_BRIEF_OPEN} WHERE seq = ?1"),
                params![seq, open as i64, data.to_string()],
            )
        })?;
        Ok(())
    }

    pub fn ask_update_if_open_unsettled(&self, seq: i64, open: bool, data: &Value, unbriefed: bool) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute(
                &format!(
                    "UPDATE asks SET open = ?2, data = ?3, {KEEP_BRIEF_OPEN} \
                     WHERE seq = ?1 AND open = 1 AND {UNSETTLED} AND (brief_request IS NOT NULL) = ?4"
                ),
                params![seq, open as i64, data.to_string(), unbriefed],
            )
        })? > 0)
    }

    pub fn ask_fail_brief(&self, seq: i64, send_request_id: &str, data: &Value) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute(
                "UPDATE asks SET open = 0, data = ?3, brief = NULL, brief_request = NULL \
                 WHERE seq = ?1 AND open = 1 AND brief_request = ?2",
                params![seq, send_request_id, data.to_string()],
            )
        })? > 0)
    }

    pub fn asks_unbriefed(&self) -> Result<Vec<UnbriefedAsk>> {
        self.unbriefed("open = 1 ORDER BY seq", [])
    }

    pub fn ask_unbriefed(&self, seq: i64) -> Result<Option<UnbriefedAsk>> {
        Ok(self.unbriefed("open = 1 AND seq = ?1", [seq])?.pop())
    }

    fn unbriefed<P: rusqlite::Params>(&self, filter: &str, params: P) -> Result<Vec<UnbriefedAsk>> {
        let rows: Vec<(i64, String, String, String, String)> = self.with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT seq, thread, data, brief, brief_request FROM asks \
                 WHERE brief IS NOT NULL AND brief_request IS NOT NULL AND {filter}"
            ))?;
            st.query_map(params, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect()
        })?;
        rows.into_iter()
            .map(|(seq, thread, data, brief, send_request_id)| {
                Ok(UnbriefedAsk {
                    seq,
                    thread,
                    data: serde_json::from_str(&data)?,
                    brief: UnsentBrief { brief, send_request_id },
                })
            })
            .collect()
    }

    pub fn ask_open_state(&self, seq: i64) -> Result<Option<(Value, bool)>> {
        let row: Option<(String, bool)> = self.with(|c| {
            c.query_row("SELECT data, brief_request IS NOT NULL FROM asks WHERE seq = ?1 AND open = 1", [seq], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
        })?;
        row.map(|(d, pending)| Ok((serde_json::from_str(&d)?, pending))).transpose()
    }

    pub fn ask_mark_archived(&self, seq: i64) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute("UPDATE asks SET data = json_set(data, '$.archived', json('true')) WHERE seq = ?1", [seq])
        })? > 0)
    }

    pub fn ask_note_stop_error(&self, seq: i64, why: &str) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute(
                "UPDATE asks SET data = json_set(data, '$.stopError', ?2) \
                 WHERE seq = ?1 AND COALESCE(json_extract(data, '$.threadStopped'), 0) = 0",
                params![seq, why],
            )
        })? > 0)
    }

    pub fn ask_briefed(&self, seq: i64, send_request_id: &str, at: &str) -> Result<bool> {
        Ok(self.with(|c| {
            c.execute(
                "UPDATE asks SET brief = NULL, brief_request = NULL, data = json_set(data, '$.at', ?3) \
                 WHERE seq = ?1 AND brief_request = ?2",
                params![seq, send_request_id, at],
            )
        })? > 0)
    }

    pub fn ask_is_open_unsettled(&self, seq: i64) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                &format!("SELECT EXISTS (SELECT 1 FROM asks WHERE seq = ?1 AND open = 1 AND {UNSETTLED})"),
                [seq],
                |r| r.get(0),
            )
        })
    }

    pub fn launch_resolves_unsettled(&self) -> Result<Vec<(i64, Value)>> {
        self.asks_where(&format!("WHERE {LAUNCH_ASK} AND {UNSETTLED} ORDER BY seq"))
    }

    pub fn read_only_thread(&self, thread: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                &format!("SELECT EXISTS (SELECT 1 FROM asks WHERE thread = ?1 AND {READ_ONLY_ASK})"),
                params![thread],
                |r| r.get(0),
            )
        })
    }

    pub fn triage_live(&self) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM asks WHERE ({TRIAGE_ASK} AND \
                     (open = 1 OR COALESCE(json_extract(data, '$.threadStopped'), 0) = 0)) OR ({LAUNCH_UNSTOPPED}))"
                ),
                [],
                |r| r.get(0),
            )
        })
    }

    pub fn triage_unstopped_closed(&self) -> Result<Vec<(i64, Value)>> {
        self.asks_where(&format!(
            "WHERE open = 0 AND (({TRIAGE_ASK} AND COALESCE(json_extract(data, '$.threadStopped'), 0) = 0) OR ({LAUNCH_UNSTOPPED})) ORDER BY seq"
        ))
    }

    pub fn triage_mark_stopped(&self, seq: i64, archived: bool) -> Result<bool> {
        Ok(self.with(|c| {
            let sql = if archived {
                format!(
                    "UPDATE asks SET data = json_remove(json_set(data, '$.threadStopped', json('true'), '$.archived', json('true')), '$.stopError') \
                     WHERE seq = ?1 AND {READ_ONLY_ASK} AND COALESCE(json_extract(data, '$.threadStopped'), 0) = 0"
                )
            } else {
                format!(
                    "UPDATE asks SET data = json_remove(json_set(data, '$.threadStopped', json('true')), '$.stopError') \
                     WHERE seq = ?1 AND {READ_ONLY_ASK} AND COALESCE(json_extract(data, '$.threadStopped'), 0) = 0"
                )
            };
            c.execute(&sql, [seq])
        })? > 0)
    }

    fn asks_where(&self, sql: &str) -> Result<Vec<(i64, Value)>> {
        let rows: Vec<(i64, String)> = self.with(|c| {
            let mut st = c.prepare(&format!("SELECT seq, data FROM asks {sql}"))?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        rows.into_iter().map(|(seq, d)| Ok((seq, serde_json::from_str(&d)?))).collect()
    }

    pub fn ask_get(&self, seq: i64) -> Result<Option<(bool, Value)>> {
        let row: Option<(bool, String)> = self.with(|c| {
            c.query_row("SELECT open, data FROM asks WHERE seq = ?1", [seq], |r| Ok((r.get(0)?, r.get(1)?))).optional()
        })?;
        row.map(|(open, d)| Ok((open, serde_json::from_str(&d)?))).transpose()
    }

    pub fn ask_of_thread(&self, thread: &str) -> Result<Option<(i64, bool, Value)>> {
        let row: Option<(i64, bool, String)> = self.with(|c| {
            c.query_row(
                "SELECT seq, open, data FROM asks WHERE thread = ?1 ORDER BY seq DESC LIMIT 1",
                params![thread],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })?;
        row.map(|(seq, open, d)| Ok((seq, open, serde_json::from_str(&d)?))).transpose()
    }

    fn ask_of_request_in(c: &Connection, request: &str) -> Result<Option<(i64, Value)>> {
        let row: Option<(i64, String)> = c
            .query_row(
                "SELECT seq, data FROM asks WHERE json_extract(data, '$.request') = ?1 ORDER BY seq DESC LIMIT 1",
                params![request],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(seq, d)| Ok((seq, serde_json::from_str(&d)?))).transpose()
    }

    pub fn ask_of_request(&self, request: &str) -> Result<Option<(i64, Value)>> {
        let conn = self.lock();
        Self::ask_of_request_in(&conn, request)
    }

    pub fn ask_thread(&self, thread: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row("SELECT EXISTS (SELECT 1 FROM asks WHERE thread = ?1)", params![thread], |r| r.get(0))
        })
    }

    pub fn asks_open(&self) -> Result<Vec<(i64, Value)>> {
        self.asks_where("WHERE open = 1 ORDER BY seq")
    }

    pub fn asks_closed_unsettled(&self) -> Result<Vec<(i64, Value)>> {
        self.asks_where(&format!("WHERE open = 0 AND {UNSETTLED} AND {REGULAR_ASK} ORDER BY seq"))
    }

    pub fn asks_unsettled(&self, limit: usize) -> Result<Vec<(i64, Value)>> {
        self.asks_where(&format!(
            "WHERE {UNSETTLED} AND {REGULAR_ASK} ORDER BY COALESCE(json_extract(data, '$.restoredAt'), json_extract(data, '$.at')) DESC, \
             seq DESC LIMIT {limit}"
        ))
    }

    pub fn asks_settled(&self, limit: usize) -> Result<Vec<(i64, Value)>> {
        self.asks_where(&format!(
            "WHERE NOT {UNSETTLED} AND {REGULAR_ASK} ORDER BY json_extract(data, '$.settledAt') DESC, seq DESC LIMIT {limit}"
        ))
    }

    pub fn asks_closed_unsettled_count(&self) -> Result<usize> {
        let n: i64 = self.with(|c| {
            c.query_row(
                &format!("SELECT COUNT(*) FROM asks WHERE open = 0 AND {UNSETTLED} AND {REGULAR_ASK}"),
                [],
                |r| r.get(0),
            )
        })?;
        Ok(n as usize)
    }

    pub fn asks_settled_count(&self) -> Result<usize> {
        let n: i64 = self.with(|c| {
            c.query_row(&format!("SELECT COUNT(*) FROM asks WHERE NOT {UNSETTLED} AND {REGULAR_ASK}"), [], |r| r.get(0))
        })?;
        Ok(n as usize)
    }

    pub fn triage_open(&self) -> Result<Option<(i64, Value)>> {
        Ok(self.asks_where(&format!("WHERE open = 1 AND {TRIAGE_ASK} ORDER BY seq DESC LIMIT 1"))?.pop())
    }

    pub fn triage_latest_active(&self) -> Result<Option<(i64, bool, Value)>> {
        let row: Option<(i64, bool, String)> = self.with(|c| {
            c.query_row(
                &format!(
                    "SELECT seq, open, data FROM asks WHERE {UNSETTLED} AND {TRIAGE_ASK} ORDER BY seq DESC LIMIT 1"
                ),
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })?;
        row.map(|(seq, open, d)| Ok((seq, open, serde_json::from_str(&d)?))).transpose()
    }

    pub fn triage_get(&self, seq: i64) -> Result<Option<(bool, Value)>> {
        let row: Option<(bool, String)> = self.with(|c| {
            c.query_row(&format!("SELECT open, data FROM asks WHERE seq = ?1 AND {TRIAGE_ASK}"), [seq], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
        })?;
        row.map(|(open, d)| Ok((open, serde_json::from_str(&d)?))).transpose()
    }

    pub fn triage_unsettled_closed(&self) -> Result<Vec<(i64, Value)>> {
        self.asks_where(&format!("WHERE open = 0 AND {UNSETTLED} AND {TRIAGE_ASK} ORDER BY seq"))
    }

    pub fn flow_writes(&self) -> Result<u64> {
        let (lost, rev) = self.with(|c| {
            let rev: Option<String> =
                c.query_row("SELECT value FROM meta WHERE key = ?1", [FLOW_REV], |r| r.get(0)).optional()?;
            Ok((self.flow_rev_lost.load(std::sync::atomic::Ordering::SeqCst), rev))
        })?;
        if lost {
            bail!("a flow write was not recorded");
        }
        Ok(rev.and_then(|v| v.parse().ok()).unwrap_or(0))
    }

    pub(crate) fn flow_written(&self) -> Result<()> {
        self.with(|c| {
            let out = c.execute(BUMP_FLOW_REV, [FLOW_REV]);
            self.flow_rev_lost.store(out.is_err(), std::sync::atomic::Ordering::SeqCst);
            out.map(drop)
        })
    }

    pub(crate) fn flow_written_or_retry(self: &std::sync::Arc<Self>) {
        let Err(e) = self.flow_written() else { return };
        tracing::warn!("flow: recording a flow write failed, retrying: {e:#}");
        let mut retry = self.flow_rev_retry.lock().unwrap_or_else(|e| e.into_inner());
        retry.pending = true;
        if retry.running {
            return;
        }
        retry.running = true;
        let store = self.clone();
        std::thread::spawn(move || {
            loop {
                {
                    let mut retry = store.flow_rev_retry.lock().unwrap_or_else(|e| e.into_inner());
                    if !retry.pending {
                        retry.running = false;
                        return;
                    }
                    retry.pending = false;
                }
                let mut wait = std::time::Duration::from_millis(250);
                while store.flow_written().is_err() {
                    std::thread::sleep(wait);
                    wait = (wait * 2).min(std::time::Duration::from_secs(30));
                }
            }
        });
    }

    fn flow_change(&self, write: impl FnOnce(&Connection) -> rusqlite::Result<usize>) -> Result<usize> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let changed = write(&tx)?;
            if changed > 0 {
                tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
            }
            tx.commit()?;
            if changed > 0 {
                self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            Ok(changed)
        })
    }

    pub fn flow_dismissed_edge_add(&self, from_key: &str, kind: &str, to_key: &str, at: &str) -> Result<bool> {
        Ok(self.flow_change(|c| {
            c.execute(
                "INSERT OR IGNORE INTO flow_dismissed_edges (from_key, kind, to_key, at) VALUES (?1, ?2, ?3, ?4)",
                params![from_key, kind, to_key, at],
            )
        })? > 0)
    }

    pub fn flow_dismissed_edge_remove(&self, from_key: &str, kind: &str, to_key: &str) -> Result<bool> {
        Ok(self.flow_change(|c| {
            c.execute(
                "DELETE FROM flow_dismissed_edges WHERE from_key = ?1 AND kind = ?2 AND to_key = ?3",
                params![from_key, kind, to_key],
            )
        })? > 0)
    }

    pub fn flow_dismissed_edges(&self) -> Result<Vec<DismissedEdgeRow>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT from_key, kind, to_key, at FROM flow_dismissed_edges ORDER BY from_key, kind, to_key",
            )?;
            st.query_map([], |r| {
                Ok(DismissedEdgeRow { from_key: r.get(0)?, kind: r.get(1)?, to_key: r.get(2)?, at: r.get(3)? })
            })?
            .collect()
        })
    }

    pub fn flow_run_add(&self, data: &str) -> Result<i64> {
        let mut seq = 0;
        self.flow_change(|c| {
            let n = c.execute("INSERT INTO flow_runs (data) VALUES (?1)", [data])?;
            seq = c.last_insert_rowid();
            Ok(n)
        })?;
        Ok(seq)
    }

    fn resolve_map_offer_cards_in_tx(
        tx: &rusqlite::Transaction,
        note: &str,
        at: &str,
        matches_run_card: &impl Fn(&crate::flow_run::RunCard) -> bool,
    ) -> Result<Vec<String>> {
        let rows: Vec<(i64, String)> = {
            let mut st = tx.prepare(
                "SELECT seq, data FROM waiting WHERE owner = ?1 AND resolved_at IS NULL AND data IS NOT NULL \
                 ORDER BY seq",
            )?;
            st.query_map([crate::board::BOARD], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut tickets = Vec::new();
        for (cseq, raw) in rows {
            let Ok(v) = serde_json::from_str::<Value>(&raw) else { continue };
            let Some(rc) =
                v.get("run").and_then(|r| serde_json::from_value::<crate::flow_run::RunCard>(r.clone()).ok())
            else {
                continue;
            };
            if !matches_run_card(&rc) {
                continue;
            }
            if Self::resolve_seq(tx, crate::board::BOARD, cseq, Some(note), at)? > 0
                && let Some(t) = v["ticket"].as_str()
            {
                tickets.push(t.to_string());
            }
        }
        Ok(tickets)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn flow_run_add_map(
        &self,
        data: &str,
        map: &crate::jira::JiraRef,
        max_seq_before: i64,
        card_seq: Option<i64>,
        card_note_prefix: &str,
        at: &str,
        matches_run_card: impl Fn(&crate::flow_run::RunCard) -> bool,
        matches_link: impl Fn(&Link) -> bool,
        format_body: impl Fn(i64) -> String,
        format_wake: impl Fn(&str, &str) -> String,
    ) -> Result<MapStartSave> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let rows: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (seq, raw) in rows {
            if let Ok(mut r) = serde_json::from_str::<crate::flow_run::FlowRun>(&raw) {
                r.seq = seq;
                if r.map().as_ref() == Some(map) && (r.holds() || seq > max_seq_before) {
                    return Ok(MapStartSave::Stale);
                }
            }
        }
        if let Some(cseq) = card_seq {
            let open: Option<i64> = tx
                .query_row(
                    "SELECT seq FROM waiting WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                    params![crate::board::BOARD, cseq],
                    |r| r.get(0),
                )
                .optional()?;
            if open.is_none() {
                return Ok(MapStartSave::CardAnswered);
            }
        }
        tx.execute("INSERT INTO flow_runs (data) VALUES (?1)", [data])?;
        let seq = tx.last_insert_rowid();
        let target_map = map_target_id(map);
        tx.execute(
            "DELETE FROM outbox WHERE target_map = ?1 AND (
                 handle IN (SELECT 'm' || seq FROM messages WHERE body LIKE 'No flow run for Jira map %')
                 OR text LIKE '%\nNo flow run for Jira map %'
             )",
            [&target_map],
        )?;
        let note = format!("{card_note_prefix} (run-{seq})");
        let mut cards_resolved = false;
        if let Some(cseq) = card_seq
            && Self::resolve_seq(&tx, crate::board::BOARD, cseq, Some(&note), at)? > 0
        {
            cards_resolved = true;
        }
        if !Self::resolve_map_offer_cards_in_tx(&tx, &note, at, &matches_run_card)?.is_empty() {
            cards_resolved = true;
        }
        let open_links =
            Self::decode_links(Self::link_rows(&tx, "WHERE parent = ?1 AND closed = 0", [crate::board::BOARD])?)?;
        let mut watchers: Vec<&Link> = open_links.iter().filter(|l| matches_link(l)).collect();
        watchers.sort_by(|a, b| a.child.cmp(&b.child));
        let mut queued = Vec::new();
        if !watchers.is_empty() {
            let body = format_body(seq);
            for l in watchers {
                let handle = Self::msg_insert(&tx, crate::board::BOARD, &l.child, "reply", &body, at)?;
                let crid = format!("inspan-outbox-{handle}-{}", crate::board::random_id());
                let text = format_wake(&body, &handle);
                tx.execute(
                    "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, target_binding, target_map, \
                     client_request_id) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
                    params![l.child, text, handle, at, l.binding, target_map, crid],
                )?;
                queued.push((l.child.clone(), handle));
            }
        }
        tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
        self.commit(tx)?;
        self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(MapStartSave::Saved { seq, queued, cards_resolved })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn flow_run_edit_map_with_card(
        &self,
        seq: i64,
        map: &crate::jira::JiraRef,
        card_seq: Option<i64>,
        card_note: &str,
        at: &str,
        matches_run_card: impl Fn(&crate::flow_run::RunCard) -> bool,
        matches_link: impl Fn(&Link) -> bool,
        format_body: impl Fn(&str) -> Result<String>,
        format_wake: impl Fn(&str, &str) -> String,
        edit: impl FnOnce(&str) -> Result<MapEditDecision>,
    ) -> Result<MapEditSave> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(current) = current else {
            return Ok(MapEditSave::Rejected);
        };
        let decision = edit(&current)?;
        if decision == MapEditDecision::Reject {
            return Ok(MapEditSave::Rejected);
        }
        let mut cards_resolved = false;
        let mut card_tickets: HashSet<String> = HashSet::new();
        if let Some(cseq) = card_seq {
            let card_data: Option<Option<String>> = tx
                .query_row(
                    "SELECT data FROM waiting WHERE owner = ?1 AND seq = ?2 AND resolved_at IS NULL",
                    params![crate::board::BOARD, cseq],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(data_raw) = card_data else {
                return Ok(MapEditSave::CardAnswered);
            };
            if Self::resolve_seq(&tx, crate::board::BOARD, cseq, Some(card_note), at)? == 0 {
                return Ok(MapEditSave::CardAnswered);
            }
            cards_resolved = true;
            if let Some(t) = data_raw
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .and_then(|v| v["ticket"].as_str().map(String::from))
            {
                card_tickets.insert(t);
            }
        }
        for t in Self::resolve_map_offer_cards_in_tx(&tx, card_note, at, &matches_run_card)? {
            cards_resolved = true;
            card_tickets.insert(t);
        }
        let mut changed = false;
        let latest_raw = match decision {
            MapEditDecision::Update(data) if data != current => {
                tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, data])?;
                tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
                changed = true;
                data
            }
            MapEditDecision::Update(_) | MapEditDecision::Keep => current,
            MapEditDecision::Reject => unreachable!(),
        };
        let mut queued = Vec::new();
        if !card_tickets.is_empty() {
            let open_links =
                Self::decode_links(Self::link_rows(&tx, "WHERE parent = ?1 AND closed = 0", [crate::board::BOARD])?)?;
            let mut watchers: Vec<&Link> =
                open_links.iter().filter(|l| card_tickets.contains(&l.child) && matches_link(l)).collect();
            watchers.sort_by(|a, b| a.child.cmp(&b.child));
            if !watchers.is_empty() {
                let body = format_body(&latest_raw)?;
                let target_map = map_target_id(map);
                for l in watchers {
                    let handle = Self::msg_insert(&tx, crate::board::BOARD, &l.child, "reply", &body, at)?;
                    let crid = format!("inspan-outbox-{handle}-{}", crate::board::random_id());
                    let text = format_wake(&body, &handle);
                    tx.execute(
                        "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, target_binding, target_map, \
                         client_request_id) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
                        params![l.child, text, handle, at, l.binding, target_map, crid],
                    )?;
                    queued.push((l.child.clone(), handle));
                }
            }
        }
        self.commit(tx)?;
        if changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(if changed {
            MapEditSave::Updated { queued, cards_resolved }
        } else {
            MapEditSave::Kept { queued, cards_resolved }
        })
    }

    pub fn flow_run_update(&self, seq: i64, data: &str) -> Result<bool> {
        Ok(self.flow_change(|c| {
            c.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1 AND data IS NOT ?2", params![seq, data])
        })? > 0)
    }

    pub fn flow_runs(&self) -> Result<Vec<(i64, String)>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT seq, data FROM flow_runs ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })
    }

    pub fn flow_run_edit(
        &self,
        seq: i64,
        clear_refresh: bool,
        edit: impl FnOnce(&str) -> Result<Option<String>>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(current) = current else {
            return Ok(false);
        };
        let next = edit(&current)?;
        let mut changed = false;
        if let Some(data) = next
            && data != current
        {
            tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, data])?;
            changed = true;
            if clear_refresh {
                tx.execute("DELETE FROM map_refresh WHERE run_seq = ?1", [seq])?;
            }
            tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
        }
        tx.commit()?;
        if changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(changed)
    }

    pub(crate) fn flow_run_finish_map(
        &self,
        seq: i64,
        read_control_epoch: u64,
        read_generation: u64,
        at: &str,
        matches_run_card: impl Fn(&crate::flow_run::RunCard) -> bool,
        edit: impl FnOnce(&str) -> Result<Option<String>>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(current) = current else {
            return Ok(false);
        };
        let refresh_raw: Option<String> =
            tx.query_row("SELECT data FROM map_refresh WHERE run_seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(raw) = refresh_raw else {
            return Ok(false);
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            return Ok(false);
        };
        if read_generation == 0
            || v["controlEpoch"].as_u64() != Some(read_control_epoch)
            || v["generation"].as_u64() != Some(read_generation)
            || v.get("graph").is_none()
            || v["graph"].is_null()
        {
            return Ok(false);
        }
        let next = edit(&current)?;
        let mut changed = false;
        if let Some(data) = next
            && data != current
        {
            tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, data])?;
            tx.execute("DELETE FROM map_refresh WHERE run_seq = ?1", [seq])?;
            tx.execute(
                "DELETE FROM outbox WHERE map_decision_meta IS NOT NULL \
                 AND CAST(json_extract(map_decision_meta, '$.seq') AS INTEGER) = ?1",
                [seq],
            )?;
            Self::resolve_map_offer_cards_in_tx(&tx, "the run finished", at, &matches_run_card)?;
            tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
            changed = true;
        }
        self.commit(tx)?;
        if changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(changed)
    }

    pub(crate) fn flow_run_edit_with_board(
        &self,
        seq: i64,
        forget_jira: Option<&crate::jira::JiraRef>,
        edit: impl FnOnce(&str, &[Link], &[Pending]) -> Result<Option<String>>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(current) = current else {
            return Ok(false);
        };
        let open_links =
            Self::decode_links(Self::link_rows(&tx, "WHERE parent = ?1 AND closed = 0", [crate::board::BOARD])?)?;
        let pending_raw: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM pending WHERE parent = ?1")?;
            st.query_map([crate::board::BOARD], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let pending: Vec<Pending> = pending_raw.iter().map(|s| Ok(serde_json::from_str(s)?)).collect::<Result<_>>()?;
        let next = edit(&current, &open_links, &pending)?;
        let mut changed = false;
        if let Some(data) = next
            && data != current
        {
            tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, data])?;
            if let Some(id) = forget_jira {
                Self::forget_jira_read_in_tx(&tx, &id.site, &id.key)?;
            }
            tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
            changed = true;
        }
        tx.commit()?;
        if changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(changed)
    }

    pub(crate) fn flow_run_cancel_map(
        &self,
        seq: i64,
        at: &str,
        matches_run_card: impl Fn(&crate::flow_run::RunCard) -> bool,
        edit: impl FnOnce(&str, Option<&str>, &[Link], &[Pending]) -> Result<Option<String>>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(current) = current else {
            return Ok(false);
        };
        let refresh_raw: Option<String> =
            tx.query_row("SELECT data FROM map_refresh WHERE run_seq = ?1", [seq], |r| r.get(0)).optional()?;
        let open_links =
            Self::decode_links(Self::link_rows(&tx, "WHERE parent = ?1 AND closed = 0", [crate::board::BOARD])?)?;
        let pending_raw: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM pending WHERE parent = ?1")?;
            st.query_map([crate::board::BOARD], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let pending: Vec<Pending> = pending_raw.iter().map(|s| Ok(serde_json::from_str(s)?)).collect::<Result<_>>()?;
        let next = edit(&current, refresh_raw.as_deref(), &open_links, &pending)?;
        let mut changed = false;
        if let Some(data) = next
            && data != current
        {
            tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, data])?;
            tx.execute("DELETE FROM map_refresh WHERE run_seq = ?1", [seq])?;
            tx.execute(
                "DELETE FROM outbox WHERE map_decision_meta IS NOT NULL \
                 AND CAST(json_extract(map_decision_meta, '$.seq') AS INTEGER) = ?1",
                [seq],
            )?;
            Self::resolve_map_offer_cards_in_tx(&tx, "the run was cancelled", at, &matches_run_card)?;
            tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
            changed = true;
        }
        self.commit(tx)?;
        if changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(changed)
    }

    pub(crate) fn flow_run_tell_map<F>(
        &self,
        seq: i64,
        at: &str,
        format_wake: impl Fn(&str, &str) -> String,
        plan_tells: F,
    ) -> Result<(Vec<(String, String)>, bool)>
    where
        F: FnOnce(&MapTellContext<'_>) -> Result<Option<(Option<String>, Vec<MapTell>)>>,
    {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(current) = current else {
            return Ok((Vec::new(), false));
        };
        let open_links =
            Self::decode_links(Self::link_rows(&tx, "WHERE parent = ?1 AND closed = 0", [crate::board::BOARD])?)?;
        let refresh_gen: Option<u64> = tx
            .query_row(
                "SELECT CAST(json_extract(data, '$.generation') AS INTEGER) FROM map_refresh WHERE run_seq = ?1",
                [seq],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten()
            .and_then(|g| u64::try_from(g).ok());
        let pending_terminal: Vec<(String, Option<i64>)> = {
            let mut st = tx.prepare("SELECT to_id, target_binding FROM outbox WHERE map_terminal_seq = ?1")?;
            st.query_map([seq], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let later_runs: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs WHERE seq > ?1 ORDER BY seq DESC")?;
            st.query_map([seq], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let ctx = MapTellContext {
            run_raw: &current,
            open_links: &open_links,
            refresh_gen,
            pending_terminal: &pending_terminal,
            later_runs: &later_runs,
        };
        let planned = plan_tells(&ctx)?;
        let mut queued = Vec::new();
        let mut run_changed = false;
        if let Some((mut next_data, tells)) = planned {
            let mut terminal_handles: Vec<crate::map_run::MapReportHandle> = Vec::new();
            for tell in tells {
                let handle = Self::msg_insert(&tx, crate::board::BOARD, &tell.to, "reply", &tell.body, at)?;
                let crid = format!("inspan-outbox-{handle}-{}", crate::board::random_id());
                let text = format_wake(&tell.body, &handle);
                tx.execute(
                    "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, target_binding, target_map, \
                     client_request_id, map_terminal_seq, map_decision_meta) \
                     VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        tell.to,
                        text,
                        handle,
                        at,
                        tell.binding,
                        tell.target_map,
                        crid,
                        tell.map_terminal_seq,
                        tell.decision_meta
                    ],
                )?;
                if tell.map_terminal_seq.is_some() {
                    terminal_handles.push(crate::map_run::MapReportHandle {
                        handle: handle.clone(),
                        to: tell.to.clone(),
                        at: at.to_string(),
                        replacement: tell.map_report_replacement,
                        body: None,
                    });
                }
                queued.push((tell.to, handle));
            }
            if !terminal_handles.is_empty() {
                let base = next_data.as_deref().unwrap_or(&current);
                let mut run: crate::flow_run::FlowRun = serde_json::from_str(base)?;
                run.seq = seq;
                for rec in terminal_handles {
                    if !run.map_report_handles.iter().any(|existing| existing.handle == rec.handle) {
                        run.map_report_handles.push(rec);
                    }
                }
                next_data = Some(serde_json::to_string(&run)?);
            }
            if let Some(data) = next_data
                && data != current
            {
                tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, data])?;
                tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
                run_changed = true;
            }
        }
        self.commit(tx)?;
        if run_changed {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        let changed = run_changed || !queued.is_empty();
        Ok((queued, changed))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn consume_map_offer_and_tell(
        &self,
        child: &str,
        expected_binding: i64,
        meta_key: &str,
        map: &crate::jira::JiraRef,
        at: &str,
        card_text: &str,
        card_data: &Value,
        epic_gate: &str,
        matches_link: impl FnOnce(&Link) -> bool,
        format_body: impl FnOnce(&crate::flow_run::FlowRun) -> String,
        format_wake: impl FnOnce(&str, &str) -> String,
    ) -> Result<MapOfferConsume> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exists: Option<String> =
            tx.query_row("SELECT value FROM meta WHERE key = ?1", [meta_key], |r| r.get(0)).optional()?;
        if exists.is_none() {
            return Ok(MapOfferConsume::Missing);
        }
        let live = Self::decode_links(Self::link_rows(
            &tx,
            "WHERE child = ?1 AND parent = ?2 AND closed = 0",
            params![child, crate::board::BOARD],
        )?)?
        .pop();
        let Some(mut live) = live.filter(|l| l.binding == expected_binding && matches_link(l)) else {
            tx.execute("DELETE FROM meta WHERE key = ?1", [meta_key])?;
            self.commit(tx)?;
            return Ok(MapOfferConsume::Stale);
        };
        let runs: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let open_run = runs.into_iter().find_map(|(seq, raw)| {
            let mut r: crate::flow_run::FlowRun = serde_json::from_str(&raw).ok()?;
            r.seq = seq;
            (r.holds() && r.map().as_ref() == Some(map)).then_some(r)
        });
        if let Some(run) = open_run {
            let body = format_body(&run);
            let handle = Self::msg_insert(&tx, crate::board::BOARD, child, "reply", &body, at)?;
            let crid = format!("inspan-outbox-{handle}-{}", crate::board::random_id());
            let target_map = map_target_id(map);
            let text = format_wake(&body, &handle);
            tx.execute(
                "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, target_binding, target_map, \
                 client_request_id) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)",
                params![child, text, handle, at, live.binding, target_map, crid],
            )?;
            tx.execute("DELETE FROM meta WHERE key = ?1", [meta_key])?;
            self.commit(tx)?;
            return Ok(MapOfferConsume::Queued(handle));
        }
        let open_card: Option<i64> = tx
            .query_row(
                "SELECT seq FROM waiting WHERE owner = ?1 AND resolved_at IS NULL \
                 AND json_extract(data, '$.run') IS NOT NULL AND json_extract(data, '$.ticket') = ?2 LIMIT 1",
                params![crate::board::BOARD, child],
                |r| r.get(0),
            )
            .optional()?;
        let mut saved_link = false;
        if open_card.is_none() {
            let (idx, id) = Self::waiting_slot(&tx, crate::board::BOARD)?;
            let item = WaitingItem {
                id,
                text: card_text.to_string(),
                from: Some(live.label.clone()),
                link: live.link.clone(),
                at: at.to_string(),
            };
            Self::insert_waiting(&tx, crate::board::BOARD, &item, Some(card_data))?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![format!("waiting_cursor:{}", crate::board::BOARD), idx.to_string()],
            )?;
            live.gate = Some(epic_gate.to_string());
            live.gate_since = Some(at.to_string());
            saved_link = true;
        } else if live.gate.is_none() {
            live.gate = Some(epic_gate.to_string());
            live.gate_since = Some(at.to_string());
            saved_link = true;
        }
        let saved = if saved_link { Self::save_link(&tx, &live)? } else { None };
        tx.execute("DELETE FROM meta WHERE key = ?1", [meta_key])?;
        self.commit(tx)?;
        if let Some(s) = saved {
            self.saved(&live, s);
        }
        Ok(MapOfferConsume::CardRaised)
    }

    pub fn flow_runs_edit(&self, mut edit: impl FnMut(i64, &str) -> Result<Option<String>>) -> Result<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let rows: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut changed = 0usize;
        for (seq, current) in rows {
            if let Some(data) = edit(seq, &current)?
                && data != current
            {
                tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, data])?;
                changed += 1;
            }
        }
        if changed > 0 {
            tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
        }
        tx.commit()?;
        if changed > 0 {
            self.flow_rev_lost.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(changed)
    }

    fn forget_jira_read_in_tx(tx: &rusqlite::Transaction, site: &str, key: &str) -> Result<()> {
        let raw: Option<String> = tx
            .query_row("DELETE FROM jira_requests WHERE site = ?1 AND key = ?2 RETURNING data", [site, key], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(raw) = raw
            && let Some(handle) = serde_json::from_str::<JiraRequest>(&raw)?.handle
        {
            tx.execute("DELETE FROM outbox WHERE handle = ?1", [handle])?;
        }
        tx.execute("DELETE FROM jira_answers WHERE site = ?1 AND key = ?2", [site, key])?;
        Ok(())
    }

    fn bump_jira_map_runs_in_tx(
        tx: &rusqlite::Transaction,
        id: &crate::jira::JiraRef,
        now: &str,
        thread: Option<&str>,
        match_intent: Option<&str>,
        force_adopt: bool,
    ) -> Result<usize> {
        let rows: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut changed = 0usize;
        for (seq, raw) in rows {
            let Ok(mut run) = serde_json::from_str::<crate::flow_run::FlowRun>(&raw) else { continue };
            run.seq = seq;
            if !run.holds() || run.map().is_none() {
                continue;
            }
            let Some(m) = run.jira.iter_mut().find(|m| m.id() == *id) else { continue };
            if force_adopt {
                if let Some(t) = thread {
                    m.launched = true;
                    m.thread = Some(t.to_string());
                    m.failed = None;
                    m.dropped = false;
                    m.closed_at = None;
                    if match_intent.is_none()
                        || m.intent
                            .as_ref()
                            .is_some_and(|i| !i.dispatched || match_intent == Some(i.launch_id.as_str()))
                    {
                        m.intent = None;
                    }
                }
            } else if let Some(t) = thread {
                if m.intent.as_ref().is_some_and(|i| match_intent == Some(i.launch_id.as_str())) {
                    m.launched = true;
                    m.intent = None;
                    m.failed = None;
                    m.dropped = false;
                    m.thread = Some(t.to_string());
                } else if !m.launched && m.intent.is_none() {
                    m.launched = true;
                    m.failed = None;
                    m.dropped = false;
                    m.thread = Some(t.to_string());
                }
                m.closed_at = Some(now.to_string());
            } else if m.intent.as_ref().is_some_and(|i| match_intent == Some(i.launch_id.as_str())) {
                m.intent = None;
                if m.thread.is_none() {
                    m.launched = false;
                }
            }
            run.ticket_epoch = run.ticket_epoch.saturating_add(1);
            run.touch(now.to_string());
            tx.execute("UPDATE flow_runs SET data = ?2 WHERE seq = ?1", params![seq, serde_json::to_string(&run)?])?;
            changed += 1;
        }
        if changed > 0 {
            tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
        }
        Ok(changed)
    }

    fn clear_map_intent_in_tx(
        tx: &rusqlite::Transaction,
        guard: &MapLaunchGuard,
        failed: Option<&str>,
        now: &str,
    ) -> Result<bool> {
        let raw: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [guard.run_seq], |r| r.get(0)).optional()?;
        let Some(raw) = raw else { return Ok(false) };
        let Ok(mut run) = serde_json::from_str::<crate::flow_run::FlowRun>(&raw) else { return Ok(false) };
        run.seq = guard.run_seq;
        let wanted = crate::jira::JiraRef { site: guard.child_site.clone(), key: guard.child_key.clone() };
        let Some(m) = run.jira.iter_mut().find(|m| m.id() == wanted) else { return Ok(false) };
        let matches = m.intent.as_ref().is_some_and(|i| i.launch_id == guard.intent_launch_id);
        if !matches {
            return Ok(false);
        }
        m.intent = None;
        if m.thread.is_none() {
            m.launched = false;
        }
        if let Some(why) = failed
            && run.state == crate::flow_run::RunState::Active
            && run.control_epoch == guard.control_epoch
            && !m.launched
        {
            m.failed = Some(why.to_string());
        }
        run.touch(now.to_string());
        tx.execute(
            "UPDATE flow_runs SET data = ?2 WHERE seq = ?1",
            params![guard.run_seq, serde_json::to_string(&run)?],
        )?;
        tx.execute(BUMP_FLOW_REV, [FLOW_REV])?;
        Ok(true)
    }

    pub fn flow_run_get(&self, seq: i64) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional())
    }

    pub fn next_map_refresh_gen(&self) -> Result<u64> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let next_gen: i64 = tx.query_row(
            "INSERT INTO meta (key, value) VALUES ('map_refresh_gen', 1)
             ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1
             RETURNING CAST(value AS INTEGER)",
            [],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(next_gen.max(0) as u64)
    }

    pub fn map_refresh_get(&self, seq: i64) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT data FROM map_refresh WHERE run_seq = ?1", [seq], |r| r.get(0)).optional())
    }

    pub fn map_refresh_all(&self) -> Result<Vec<(i64, String)>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT run_seq, data FROM map_refresh ORDER BY run_seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })
    }

    pub fn map_refresh_edit_checked(
        &self,
        seq: i64,
        check_and_next: impl FnOnce(&str, Option<&str>) -> Result<Option<Option<String>>>,
    ) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let run: Option<String> =
            tx.query_row("SELECT data FROM flow_runs WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(run) = run else {
            tx.execute("DELETE FROM map_refresh WHERE run_seq = ?1", [seq])?;
            tx.commit()?;
            return Ok(false);
        };
        let existing: Option<String> =
            tx.query_row("SELECT data FROM map_refresh WHERE run_seq = ?1", [seq], |r| r.get(0)).optional()?;
        let Some(next) = check_and_next(&run, existing.as_deref())? else {
            return Ok(false);
        };
        match next {
            Some(data) => {
                tx.execute(
                    "INSERT INTO map_refresh (run_seq, data) VALUES (?1, ?2)
                     ON CONFLICT(run_seq) DO UPDATE SET data = excluded.data",
                    params![seq, data],
                )?;
            }
            None => {
                tx.execute("DELETE FROM map_refresh WHERE run_seq = ?1", [seq])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn map_refresh_delete(&self, seq: i64) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM map_refresh WHERE run_seq = ?1", [seq])?;
            Ok(())
        })
    }

    pub fn map_refresh_prune_inactive(&self) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let runs: Vec<(i64, String)> = {
            let mut st = tx.prepare("SELECT seq, data FROM flow_runs")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let active: std::collections::HashSet<i64> = runs
            .into_iter()
            .filter_map(|(seq, raw)| {
                let r: crate::flow_run::FlowRun = serde_json::from_str(&raw).ok()?;
                (r.state == crate::flow_run::RunState::Active && r.map().is_some()).then_some(seq)
            })
            .collect();
        let existing: Vec<i64> = {
            let mut st = tx.prepare("SELECT run_seq FROM map_refresh")?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for seq in existing {
            if !active.contains(&seq) {
                tx.execute("DELETE FROM map_refresh WHERE run_seq = ?1", [seq])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn contexts_in(c: &Connection) -> rusqlite::Result<Vec<BoardContext>> {
        let mut st = c.prepare("SELECT data FROM contexts")?;
        let raws: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut all: Vec<BoardContext> = raws.iter().filter_map(|s| serde_json::from_str(s).ok()).collect();
        all.sort_by(|a, b| crate::contexts::name_order(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)));
        Ok(all)
    }

    pub fn contexts_all(&self) -> Result<Vec<BoardContext>> {
        self.with(Self::contexts_in)
    }

    pub fn context_put(
        &self,
        id: &str,
        name: Option<&str>,
        spec: Option<&ContextSpec>,
        at: &str,
        max: usize,
    ) -> Result<ContextPut> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let all = Self::contexts_in(&tx)?;
        let old = all.iter().find(|c| c.id == id);
        let (name, spec) = match (old, name, spec) {
            (_, Some(n), Some(s)) => (n.to_string(), s.clone()),
            (Some(o), n, s) => (n.unwrap_or(&o.name).to_string(), s.unwrap_or(&o.spec).clone()),
            (None, _, _) => return Ok(ContextPut::Missing),
        };
        if let Some(other) = all.iter().find(|c| c.id != id && crate::contexts::same_name(&c.name, &name)) {
            return Ok(ContextPut::NameTaken(other.name.clone()));
        }
        if old.is_none() && all.len() >= max {
            return Ok(ContextPut::Full);
        }
        let saved = BoardContext {
            id: id.to_string(),
            name,
            spec,
            created_at: old.map_or(at, |o| &o.created_at).to_string(),
            updated_at: at.to_string(),
        };
        tx.execute(
            "INSERT INTO contexts (id, data) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET data = excluded.data",
            params![saved.id, serde_json::to_string(&saved)?],
        )?;
        self.commit(tx)?;
        Ok(if old.is_some() { ContextPut::Updated(saved) } else { ContextPut::Created(saved) })
    }

    fn board_rows_in(c: &Connection, table: BoardTable) -> rusqlite::Result<Vec<LayoutRow>> {
        let mut st =
            c.prepare(&format!("SELECT kind, id, data, updated_at FROM {} ORDER BY kind, id", table.name()))?;
        st.query_map([], |r| Ok(LayoutRow { kind: r.get(0)?, id: r.get(1)?, data: r.get(2)?, updated_at: r.get(3)? }))?
            .collect()
    }

    pub fn board_layouts_all(&self) -> Result<Vec<LayoutRow>> {
        self.with(|c| Self::board_rows_in(c, BoardTable::Layouts))
    }

    pub fn board_themes_all(&self) -> Result<Vec<LayoutRow>> {
        self.with(|c| Self::board_rows_in(c, BoardTable::Themes))
    }

    /// Upsert one layout row after `check` accepts the rows already stored, in one immediate
    /// transaction, so two services sharing `store.db` cannot both pass a name or count check.
    pub fn board_layout_put<E>(
        &self,
        kind: &str,
        id: &str,
        data: &str,
        at: &str,
        check: impl FnOnce(&[LayoutRow]) -> std::result::Result<(), E>,
    ) -> Result<std::result::Result<bool, E>> {
        Ok(self.board_row_put(BoardTable::Layouts, kind, id, data, at, check)?.map(|(created, _)| created))
    }

    pub fn board_theme_put<E>(
        &self,
        kind: &str,
        id: &str,
        data: &str,
        at: &str,
        check: impl FnOnce(&[LayoutRow]) -> std::result::Result<(), E>,
    ) -> Result<std::result::Result<(bool, Vec<LayoutRow>), E>> {
        self.board_row_put(BoardTable::Themes, kind, id, data, at, check)
    }

    fn board_row_put<E>(
        &self,
        table: BoardTable,
        kind: &str,
        id: &str,
        data: &str,
        at: &str,
        check: impl FnOnce(&[LayoutRow]) -> std::result::Result<(), E>,
    ) -> Result<std::result::Result<(bool, Vec<LayoutRow>), E>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let rows = Self::board_rows_in(&tx, table)?;
        if let Err(e) = check(&rows) {
            return Ok(Err(e));
        }
        let existed = rows.iter().any(|r| r.kind == kind && r.id == id);
        tx.execute(
            &format!(
                "INSERT INTO {} (kind, id, data, updated_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (kind, id) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at",
                table.name()
            ),
            params![kind, id, data, at],
        )?;
        let after = Self::board_rows_in(&tx, table)?;
        self.commit(tx)?;
        Ok(Ok((!existed, after)))
    }

    pub fn board_layout_delete(&self, kind: &str, id: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM board_layouts WHERE kind = ?1 AND id = ?2", params![kind, id]))? > 0)
    }

    // A wall-clock lease can expire while the HTTP client is still able to write.
    // Serialize takeover and dispatch without holding a SQLite transaction across I/O.
    pub(crate) fn try_archive_dispatch(&self) -> Result<Option<ArchiveDispatch<'_>>> {
        let Ok(local) = self.theme_archive.try_lock() else { return Ok(None) };
        let mut lock = None;
        if let Some(path) = &self.theme_archive_lock {
            let file = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
            match file.try_lock() {
                Ok(()) => lock = Some(file),
                Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
        Ok(Some(ArchiveDispatch { _local: local, file: lock }))
    }

    pub fn board_theme_batch<E>(
        &self,
        at: &str,
        make: impl FnOnce(&[LayoutRow]) -> std::result::Result<Vec<(String, String, Option<String>)>, E>,
    ) -> Result<std::result::Result<Vec<LayoutRow>, E>> {
        self.board_theme_batch_cancelling(at, |rows| make(rows).map(|w| (w, Vec::new())))
    }

    pub fn board_theme_batch_cancelling<E>(
        &self,
        at: &str,
        make: impl FnOnce(&[LayoutRow]) -> std::result::Result<(Vec<(String, String, Option<String>)>, Vec<String>), E>,
    ) -> Result<std::result::Result<Vec<LayoutRow>, E>> {
        self.theme_batch(at, None, make)
    }

    pub(crate) fn theme_batch<E>(
        &self,
        at: &str,
        consume: Option<(&str, Option<i64>)>,
        make: impl FnOnce(&[LayoutRow]) -> std::result::Result<(Vec<(String, String, Option<String>)>, Vec<String>), E>,
    ) -> Result<std::result::Result<Vec<LayoutRow>, E>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some((request, seq)) = consume
            && tx.execute(
                "DELETE FROM theme_launches WHERE request = ?1 AND cancelled = 1 AND (?2 IS NULL OR seq = ?2)",
                params![request, seq],
            )? == 0
        {
            return Ok(Ok(Vec::new()));
        }
        let rows = Self::board_rows_in(&tx, BoardTable::Themes)?;
        let (writes, cancels) = match make(&rows) {
            Ok(made) => made,
            Err(e) => return Ok(Err(e)),
        };
        for request in &cancels {
            Self::cancel_theme_launch_in(&tx, request)?;
        }
        for (kind, id, data) in writes {
            match data {
                Some(data) => tx.execute(
                    "INSERT INTO board_themes (kind, id, data, updated_at) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (kind, id) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at",
                    params![kind, id, data, at],
                )?,
                None => tx.execute("DELETE FROM board_themes WHERE kind = ?1 AND id = ?2", params![kind, id])?,
            };
        }
        let after = Self::board_rows_in(&tx, BoardTable::Themes)?;
        self.commit(tx)?;
        Ok(Ok(after))
    }

    pub fn context_delete(&self, id: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM contexts WHERE id = ?1", [id]))? > 0)
    }

    pub fn limit_set(&self, instance: &str, limit: &Limit) -> Result<()> {
        let s = serde_json::to_string(limit)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO instance_limits (instance, data) VALUES (?1, ?2)
                 ON CONFLICT (instance) DO UPDATE SET data = excluded.data",
                params![instance, s],
            )
        })?;
        Ok(())
    }

    pub fn limit_clear(&self, instance: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM instance_limits WHERE instance = ?1", [instance]))? > 0)
    }

    pub fn limits(&self) -> Result<BTreeMap<String, Limit>> {
        let rows: Vec<(String, String)> = self.with(|c| {
            let mut st = c.prepare("SELECT instance, data FROM instance_limits ORDER BY instance")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        rows.into_iter().map(|(k, v)| Ok((k, serde_json::from_str(&v)?))).collect()
    }

    pub fn limit_stop(&self, thread: &str, run: &str) -> Result<Option<LimitStop>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT data FROM limit_stops WHERE thread = ?1 AND run = ?2", [thread, run], |r| r.get(0))
                .optional()
        })?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub fn limit_stop_put(&self, thread: &str, run: &str, stop: &LimitStop) -> Result<()> {
        let s = serde_json::to_string(stop)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO limit_stops (thread, run, data) VALUES (?1, ?2, ?3)
                 ON CONFLICT (thread, run) DO UPDATE SET data = excluded.data",
                params![thread, run, s],
            )
        })?;
        Ok(())
    }

    pub fn run_tokens_seen(&self, thread: &str, run: &str) -> Result<bool> {
        let n: i64 = self.with(|c| {
            c.query_row("SELECT COUNT(*) FROM run_tokens WHERE thread = ?1 AND run = ?2", [thread, run], |r| r.get(0))
        })?;
        Ok(n > 0)
    }

    pub fn run_tokens_prune(&self, before: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM run_tokens WHERE at < ?1", [before]))?;
        Ok(())
    }

    pub fn run_tokens_first_at(&self) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT MIN(at) FROM run_tokens WHERE input IS NOT NULL", [], |r| r.get(0)))
    }

    pub fn run_tokens_put(&self, r: &RunTokenRecord) -> Result<()> {
        let (input, output) = r.tokens.map_or((None, None), |t| (Some(t.input as i64), Some(t.output as i64)));
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO run_tokens (thread, run, instance, driver, at, input, output)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![r.thread, r.run, r.instance, r.driver, r.at, input, output],
            )
        })?;
        Ok(())
    }

    pub fn run_tokens(&self, since: Option<&str>) -> Result<Vec<RunTokenRecord>> {
        type Row = (String, String, String, Option<String>, String, Option<i64>, Option<i64>);
        let rows: Vec<Row> = self.with(|c| {
            let mut st = c.prepare(
                "SELECT thread, run, instance, driver, at, input, output FROM run_tokens
                 WHERE ?1 IS NULL OR at >= ?1 ORDER BY at",
            )?;
            st.query_map([since], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
            })?
            .collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(thread, run, instance, driver, at, input, output)| RunTokenRecord {
                thread,
                run,
                instance,
                driver,
                at,
                tokens: input.zip(output).map(|(i, o)| RunTokens { input: i.max(0) as u64, output: o.max(0) as u64 }),
            })
            .collect())
    }

    pub fn api_call_put(&self, call: &ApiCall, prune_before: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM api_calls WHERE at < ?1", [prune_before])?;
            c.execute(
                "INSERT INTO api_calls (service, at, model, input, output, latency_ms, outcome, weights, rubric)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    call.service,
                    call.at,
                    call.model,
                    call.input_tokens as i64,
                    call.output_tokens as i64,
                    call.latency_ms as i64,
                    call.outcome,
                    call.weights,
                    call.rubric
                ],
            )
        })?;
        Ok(())
    }

    pub fn api_calls(&self, service: &str, since: Option<&str>) -> Result<Vec<ApiCall>> {
        type Row = (String, String, String, i64, i64, i64, String, Option<String>, Option<String>);
        let rows: Vec<Row> = self.with(|c| {
            let mut st = c.prepare(
                "SELECT service, at, model, input, output, latency_ms, outcome, weights, rubric FROM api_calls
                 WHERE service = ?1 AND (?2 IS NULL OR at >= ?2) ORDER BY at, seq",
            )?;
            st.query_map(params![service, since], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))
            })?
            .collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(service, at, model, input, output, latency, outcome, weights, rubric)| ApiCall {
                service,
                at,
                model,
                input_tokens: input.max(0) as u64,
                output_tokens: output.max(0) as u64,
                latency_ms: latency.max(0) as u64,
                outcome,
                weights,
                rubric,
            })
            .collect())
    }

    pub fn activity_label_has(&self, handle: &str, cache_key: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT 1 FROM activity_labels WHERE handle = ?1 AND cache_key = ?2 LIMIT 1",
                params![handle, cache_key],
                |_| Ok(()),
            )
            .optional()
            .map(|r| r.is_some())
        })
    }

    pub(crate) fn latest_message_seq(&self) -> Result<i64> {
        self.with(|c| c.query_row("SELECT coalesce(max(seq), 0) FROM messages", [], |r| r.get(0)))
    }

    pub(crate) fn activity_since(&self, after: i64) -> Result<Vec<i64>> {
        self.with(|c| {
            let mut st =
                c.prepare_cached("SELECT seq FROM messages WHERE seq > ?1 AND board_note = 1 ORDER BY seq DESC")?;
            st.query_map([after], |r| r.get(0))?.collect()
        })
    }

    pub(crate) fn missing_activity(&self, cache_key: Option<&str>) -> Result<Vec<i64>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT seq FROM messages m WHERE board_note = 1 AND NOT EXISTS (
                    SELECT 1 FROM activity_labels WHERE handle = 'm' || m.seq AND cache_key = ?1
                 ) ORDER BY seq DESC LIMIT ?2",
            )?;
            st.query_map(params![cache_key, MAX_RETAINED_MESSAGES as i64], |r| r.get(0))?.collect()
        })
    }

    pub(crate) async fn lock_activity(&self, seq: i64) -> Result<Option<std::fs::File>> {
        self.routing_lock(&format!("activity.{}.lock", seq % 64)).await
    }

    pub(crate) fn activity_note(&self, seq: i64) -> Result<Option<String>> {
        self.with(|c| {
            c.prepare_cached("SELECT body FROM messages WHERE seq = ?1 AND board_note = 1")?
                .query_row([seq], |r| r.get(0))
                .optional()
        })
    }

    pub(crate) fn next_activity_attempt(&self) -> Result<i64> {
        self.with(|c| {
            c.query_row(
                "INSERT INTO meta (key, value) VALUES ('activity_attempt', 1)
             ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1
             RETURNING CAST(value AS INTEGER)",
                [],
                |r| r.get(0),
            )
        })
    }

    pub(crate) fn activity_alias(&self, key: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row("SELECT json_extract(value, '$.model') FROM meta WHERE key = ?1", [key], |r| r.get(0))
                .optional()
        })
    }

    pub(crate) fn activity_label_put(
        &self,
        handle: &str,
        cache_key: &str,
        label: Option<&str>,
        resolved_model: &str,
        alias: Option<(&str, i64)>,
        at: &str,
    ) -> Result<ActivityWrite> {
        let Some(seq) = handle_seq(handle) else { return Ok(ActivityWrite::Stale) };
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if !tx.prepare_cached("SELECT 1 FROM messages WHERE seq = ?1 AND board_note = 1")?.exists([seq])? {
            return Ok(ActivityWrite::Stale);
        }
        if cache_key.starts_with("daily:")
            && let Some((scope, _)) = cache_key.rsplit_once(':')
        {
            tx.execute(
                "DELETE FROM activity_labels WHERE handle = ?1 AND cache_key >= ?2 AND cache_key < ?3",
                params![handle, format!("{scope}:"), cache_key],
            )?;
        }
        let outcome = if label.is_some() { "labeled" } else { "abstained" };
        let stored = tx.execute(
            "INSERT INTO activity_labels (handle, cache_key, label, outcome, resolved_model, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (handle, cache_key) DO NOTHING",
            params![handle, cache_key, label, outcome, resolved_model, at],
        )?;
        let mut result = if stored == 1 { ActivityWrite::Saved } else { ActivityWrite::Stale };
        if let Some((key, attempt)) = alias {
            let last: Option<(i64, String)> = tx
                .query_row(
                    "SELECT json_extract(value, '$.attempt'), json_extract(value, '$.model') FROM meta WHERE key = ?1",
                    [key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let moved = last.as_ref().is_some_and(|(_, model)| model != resolved_model);
            if last.is_none_or(|(seen, _)| attempt > seen) {
                tx.execute(
                    "INSERT INTO meta (key, value) VALUES (?1, json_object('attempt', ?2, 'model', ?3))
                            ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    params![key, attempt, resolved_model],
                )?;
            }
            if moved {
                result = ActivityWrite::AliasChanged;
            }
        }
        self.commit(tx)?;
        Ok(result)
    }

    pub fn activity_labels_for(
        &self,
        handles: &[String],
        cache_key: &str,
    ) -> Result<std::collections::HashMap<String, String>> {
        if handles.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let mut out = std::collections::HashMap::new();
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT label FROM activity_labels WHERE handle = ?1 AND cache_key = ?2 AND label IS NOT NULL",
            )?;
            for handle in handles {
                if let Some(label) = st.query_row(params![handle, cache_key], |r| r.get::<_, String>(0)).optional()? {
                    out.insert(handle.clone(), label);
                }
            }
            Ok(())
        })?;
        Ok(out)
    }

    pub fn pool_credits(&self, pool: &str) -> Result<BTreeMap<String, i64>> {
        let rows: Vec<(String, i64)> = self.with(|c| {
            let mut st = c.prepare("SELECT instance, credit FROM pool_members WHERE pool = ?1")?;
            st.query_map([pool], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        Ok(rows.into_iter().collect())
    }

    pub fn pick_rollback(&self, seq: i64, pool: &str, debit: &BTreeMap<String, i64>) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let rolled = rollback_pick(&tx, seq, pool, debit)?;
        self.commit(tx)?;
        Ok(rolled)
    }

    pub fn pick_add(&self, p: &PickRecord, debit: &BTreeMap<String, i64>) -> Result<i64> {
        let seqs = self.pick_add_all(&[(p.clone(), debit.clone())])?;
        Ok(seqs[0])
    }

    pub fn pick_add_all(&self, picks: &[(PickRecord, BTreeMap<String, i64>)]) -> Result<Vec<i64>> {
        let mut rows = Vec::with_capacity(picks.len());
        for (p, debit) in picks {
            let mut v = serde_json::to_value(p)?;
            if !debit.is_empty() {
                v["debit"] = serde_json::to_value(debit)?;
            }
            rows.push(v.to_string());
        }
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let mut seqs = Vec::with_capacity(picks.len());
        for ((p, debit), s) in picks.iter().zip(rows) {
            add_credits(&tx, &p.pool, debit, 1)?;
            tx.execute(
                "INSERT INTO pool_picks (pool, instance, at, handle, data) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![p.pool, p.instance_id, p.at, p.handle, s],
            )?;
            let seq = tx.last_insert_rowid();
            if seq % 100 == 0 {
                tx.execute("DELETE FROM pool_picks WHERE seq <= ?1", [seq - KEEP_PICKS])?;
            }
            seqs.push(seq);
        }
        self.commit(tx)?;
        Ok(seqs)
    }

    pub fn picks_unbound(&self) -> Result<Vec<UnboundPick>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT seq, pool, instance, at, json_extract(data, '$.debit') IS NOT NULL
                 FROM pool_picks
                 WHERE json_extract(data, '$.thread') IS NULL ORDER BY seq",
            )?;
            st.query_map([], |r| {
                Ok(UnboundPick {
                    seq: r.get(0)?,
                    pool: r.get(1)?,
                    instance_id: r.get(2)?,
                    at: r.get(3)?,
                    credited: r.get(4)?,
                })
            })?
            .collect()
        })
    }

    pub fn pick_release(&self, seq: i64) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let released = release_pick(&tx, seq)?;
        self.commit(tx)?;
        Ok(released)
    }

    pub fn pick_launched(&self, seq: i64, handle: Option<&str>, thread: &str) -> Result<()> {
        self.pick_bind(seq, handle, thread, None)
    }

    pub fn pick_bind(&self, seq: i64, handle: Option<&str>, thread: &str, moved_from: Option<&str>) -> Result<()> {
        let Some(mut p) = self.pick_get(seq)? else { return Ok(()) };
        p.handle = handle.map(String::from);
        p.thread = Some(thread.to_string());
        p.moved_from = moved_from.map(String::from);
        let s = serde_json::to_string(&p)?;
        self.with(|c| {
            c.execute("UPDATE pool_picks SET handle = ?2, data = ?3 WHERE seq = ?1", params![seq, handle, s])
        })?;
        Ok(())
    }

    pub fn pick_get(&self, seq: i64) -> Result<Option<PickRecord>> {
        let raw: Option<String> =
            self.with(|c| c.query_row("SELECT data FROM pool_picks WHERE seq = ?1", [seq], |r| r.get(0)).optional())?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub fn pick_by_thread(&self, thread: &str) -> Result<Option<PickRecord>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row(
                "SELECT data FROM pool_picks WHERE json_extract(data, '$.thread') = ?1 ORDER BY seq DESC LIMIT 1",
                [thread],
                |r| r.get(0),
            )
            .optional()
        })?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub(crate) fn moved_to(&self, thread: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT json_extract(data, '$.thread') FROM pool_picks
                 WHERE json_extract(data, '$.movedFrom') = ?1 AND json_extract(data, '$.thread') <> ?1
                 ORDER BY seq DESC LIMIT 1",
                [thread],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub(crate) fn unfinished_moves(&self) -> Result<Vec<(String, UnfinishedMove)>> {
        self.meta_prefixed(UNFINISHED_MOVE)?
            .into_iter()
            .map(|(k, v)| Ok((k[UNFINISHED_MOVE.len()..].to_string(), serde_json::from_str(&v)?)))
            .collect()
    }

    pub(crate) fn unfinished_move_put(&self, old: &str, left: &UnfinishedMove) -> Result<()> {
        self.meta_set(&format!("{UNFINISHED_MOVE}{old}"), &serde_json::to_string(left)?)
    }

    pub(crate) fn unfinished_move_drop(&self, old: &str) -> Result<()> {
        self.meta_del(&format!("{UNFINISHED_MOVE}{old}")).map(drop)
    }

    pub fn picks(&self, pool: &str, limit: usize) -> Result<Vec<PickRecord>> {
        let raws: Vec<String> = self.with(|c| {
            let mut st = c.prepare("SELECT data FROM pool_picks WHERE pool = ?1 ORDER BY seq DESC LIMIT ?2")?;
            st.query_map(params![pool, limit as i64], |r| r.get(0))?.collect()
        })?;
        raws.iter().map(|s| Ok(serde_json::from_str(s)?)).collect()
    }

    pub fn pick_by_handle(&self, handle: &str) -> Result<Option<PickRecord>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row("SELECT data FROM pool_picks WHERE handle = ?1", [handle], |r| r.get(0)).optional()
        })?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub fn pick_stats(&self, pool: &str) -> Result<BTreeMap<String, (u64, Option<String>)>> {
        let rows: Vec<(String, i64, Option<String>)> = self.with(|c| {
            let mut st =
                c.prepare("SELECT instance, COUNT(*), MAX(at) FROM pool_picks WHERE pool = ?1 GROUP BY instance")?;
            st.query_map([pool], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
        })?;
        Ok(rows.into_iter().map(|(i, n, at)| (i, (n.max(0) as u64, at))).collect())
    }

    pub(crate) fn has_verified_report_at(&self, slug: &str) -> Result<bool> {
        Ok(report_nodes_at(&self.lock(), slug, true)?.iter().any(Option::is_some))
    }

    pub fn new_issue_add(&self, key: &str, issue: &NewIssue) -> Result<Option<i64>> {
        let key = issue.github.node_id.as_deref().map_or_else(|| key.to_owned(), node_key);
        let s = serde_json::to_string(issue)?;
        self.with(|c| {
            let n = c.execute(
                "INSERT OR IGNORE INTO new_issues (key, data)
                SELECT ?1, ?2 WHERE NOT EXISTS (
                    SELECT 1 FROM new_issues WHERE substr(key, 1, length(?1) + 2) = ?1 || ' n'
                )",
                params![key, s],
            )?;
            Ok((n > 0).then(|| c.last_insert_rowid()))
        })
    }

    fn new_issue_where<P: rusqlite::Params>(&self, sql: &str, p: P) -> Result<Vec<(i64, NewIssue)>> {
        let rows: Vec<(i64, String)> = self.with(|c| {
            let mut st = c.prepare(&format!("SELECT seq, data FROM new_issues {sql}"))?;
            st.query_map(p, |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        rows.into_iter().map(|(seq, d)| Ok((seq, serde_json::from_str(&d)?))).collect()
    }

    pub fn new_issue_by_key(&self, key: &str) -> Result<Option<(i64, NewIssue)>> {
        self.new_issue_for(key, key.strip_prefix("node:"))
    }

    pub(crate) fn new_issue_for(&self, slug: &str, node: Option<&str>) -> Result<Option<(i64, NewIssue)>> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        matching_report(&tx, "new_issues", slug, node, ReportMatch::Rereport)?
            .map(|(seq, data)| Ok((seq, serde_json::from_str(&data)?)))
            .transpose()
    }

    pub fn new_issue_get(&self, seq: i64) -> Result<Option<NewIssue>> {
        Ok(self.new_issue_where("WHERE seq = ?1", [seq])?.into_iter().next().map(|(_, i)| i))
    }

    pub fn new_issues(&self) -> Result<Vec<(i64, NewIssue)>> {
        self.new_issue_where("ORDER BY seq", [])
    }

    /// The new issues by the key a [`ReportRead`] names them by.
    pub fn new_issues_by_key(&self) -> Result<Vec<(String, NewIssue)>> {
        Ok(self.active_report_reads()?.into_iter().map(|(_, key, i)| (key, i)).collect())
    }

    pub(crate) fn active_report_reads(&self) -> Result<Vec<(i64, String, NewIssue)>> {
        let rows: Vec<(i64, String, String)> = self.with(|c| {
            let mut st = c.prepare("SELECT seq, key, data FROM new_issues ORDER BY seq")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
        })?;
        rows.into_iter().map(|(seq, key, d)| Ok((seq, base_key(&key).to_owned(), serde_json::from_str(&d)?))).collect()
    }

    pub fn new_issue_update(&self, seq: i64, issue: &NewIssue) -> Result<()> {
        let s = serde_json::to_string(issue)?;
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute("UPDATE new_issues SET data = ?2 WHERE seq = ?1", params![seq, s])?;
        if let Some(node) = &issue.github.node_id {
            key_verified_report(&tx, "new_issues", seq, node)?;
        }
        self.commit(tx)
    }

    pub fn new_issue_remove(&self, key: &str) -> Result<bool> {
        Ok(self.with(|c| c.execute("DELETE FROM new_issues WHERE key = ?1", [key]))? > 0)
    }

    /// Take a launched issue off the new issues, keeping which thread reported it so that thread's
    /// pull request for it still reaches the board. A report an older release launched and then
    /// took again keeps both: the first stays under the key, the later one beside it under its id.
    pub fn new_issue_launch(&self, key: &str) -> Result<bool> {
        let Some((seq, _)) = self.new_issue_by_key(key)? else { return Ok(false) };
        self.new_issue_launch_seq(seq)
    }

    pub(crate) fn launch_report_seq(&self, slug: &str, node: Option<&str>) -> Result<Option<i64>> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction()?;
        Ok(matching_report(&tx, "new_issues", slug, node, ReportMatch::Launch)?.map(|(seq, _)| seq))
    }

    pub(crate) fn archive_after_launch(&self, thread: &str, after: &AfterLaunch) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let owned: bool = tx.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM pending WHERE parent = ?1 AND json_extract(data, '$.thread') = ?2
                    AND (?3 IS NULL OR json_extract(data, '$.launchId') = ?3)
                UNION ALL
                SELECT 1 FROM links WHERE parent = ?1 AND child = ?2 AND closed = 0
                    AND (?3 IS NULL OR json_extract(data, '$.launchId') = ?3)
             )",
            params![crate::board::BOARD, thread, after.report_launch_id],
            |r| r.get(0),
        )?;
        if !owned {
            return Ok(());
        }
        let node = after.status_node.as_deref();
        let seq = match (after.new_issue_seq, &after.new_issue) {
            (Some(seq), _) => seq,
            (None, Some(slug)) => {
                let Some((seq, _)) = matching_report(&tx, "new_issues", slug, node, ReportMatch::Launch)? else {
                    return Ok(());
                };
                seq
            }
            _ => return Ok(()),
        };
        Self::archive_report(&tx, seq, Some(after))?;
        self.commit(tx)
    }

    pub fn new_issue_launch_seq(&self, seq: i64) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let archived = Self::archive_report(&tx, seq, None)?;
        self.commit(tx)?;
        Ok(archived)
    }

    fn archive_report(tx: &Connection, seq: i64, launch: Option<&AfterLaunch>) -> Result<bool> {
        let inserted = tx.execute(
            "INSERT INTO launched_reports (key, data, seq)
             SELECT CASE WHEN EXISTS (SELECT 1 FROM launched_reports l WHERE l.key = n.key)
                         THEN n.key || ' n' || n.seq ELSE n.key END, n.data, n.seq
             FROM new_issues n WHERE n.seq = ?1
               AND (?2 OR json_extract(n.data, '$.github.nodeId') IS NULL OR json_extract(n.data, '$.github.nodeId') = ?3)",
            params![seq, launch.is_none(), launch.and_then(|a| a.status_node.as_deref())],
        )?;
        if inserted > 0 {
            tx.execute("DELETE FROM new_issues WHERE seq = ?1", [seq])?;
        }
        Ok(inserted > 0)
    }

    /// Put a launched report back on the new issues under its first id, when the issue has no
    /// ticket any more; `None` when there is no launched report to put back, or when `node`, the
    /// new report's GitHub node id, shows the launched one was another issue.
    pub fn new_issue_restore_launched(&self, key: &str, node: Option<&str>) -> Result<Option<(i64, NewIssue)>> {
        self.restore_launched(key, node, ReportMatch::Rereport)
    }

    /// Put back the report a launch of `key` took off the new issues, when the launch ended before
    /// its ticket joined: the last one launched there, unless a read showed it was another issue
    /// than `node`, the launch's.
    pub fn new_issue_return_launched(&self, key: &str, node: Option<&str>) -> Result<Option<(i64, NewIssue)>> {
        self.restore_launched(key, node, ReportMatch::Launch)
    }

    /// Return the exact archived filing, keeping any other filing verified as the same node.
    pub fn new_issue_return_launched_seq(&self, seq: i64) -> Result<Option<(i64, NewIssue)>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(restored) = return_launched_seq_in(&tx, seq)? else { return Ok(None) };
        self.commit(tx)?;
        Ok(Some(restored))
    }

    fn restore_launched(&self, key: &str, node: Option<&str>, which: ReportMatch) -> Result<Option<(i64, NewIssue)>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(seq) = restore_launched_in(&tx, key, node, which)? else { return Ok(None) };
        let data: String = tx.query_row("SELECT data FROM new_issues WHERE seq = ?1", [seq], |r| r.get(0))?;
        self.commit(tx)?;
        Ok(Some((seq, serde_json::from_str(&data)?)))
    }

    /// Apply one GitHub read to every report stored under its key, or kept beside it among the
    /// launched reports. A newly verified alias inherits the original filing's dismissal.
    pub fn new_issue_apply_read(&self, read: &ReportRead) -> Result<bool> {
        Ok(self.new_issue_apply_read_returning(read, &HashSet::new())?.0)
    }

    /// [`Store::new_issue_apply_read`], and put a launched report stored under a key in
    /// `returning` back on the new issues under its first id when the read finds its issue open
    /// again after it last read closed, in the same transaction. Returns whether a report changed,
    /// and the id of the one put back.
    pub fn new_issue_apply_read_returning(
        &self,
        read: &ReportRead,
        returning: &HashSet<String>,
    ) -> Result<(bool, Option<i64>)> {
        self.apply_report_read(read, returning, None)
    }

    pub(crate) fn apply_report_read(
        &self,
        read: &ReportRead,
        returning: &HashSet<String>,
        targets: Option<&ReportTargets>,
    ) -> Result<(bool, Option<i64>)> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut changed = false;
        let mut reopened = None;
        for table in ["new_issues", "launched_reports"] {
            let rows = {
                let mut st = tx.prepare(&format!(
                    "SELECT rowid, key, data, seq FROM {table}
                     WHERE key = ?1 OR substr(key, 1, length(?1) + 2) = ?1 || ' n' ORDER BY rowid"
                ))?;
                st.query_map([&read.key], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
            };
            for (row, key, raw, seq) in rows {
                if let Some(targets) = targets
                    && !seq.is_some_and(|id| targets.active.contains(&id))
                    && !(table == "launched_reports" && (returning.contains(&key) || targets.covered.contains(&key)))
                {
                    continue;
                }
                let report: NewIssue = serde_json::from_str(&raw)?;
                let Some(github) = crate::report_state::apply(&report, read) else { continue };
                tx.execute(
                    &format!("UPDATE {table} SET data = json_set(data, '$.github', json(?2)) WHERE key = ?1"),
                    params![key, serde_json::to_string(&github)?],
                )?;
                if let Some(node) = &github.node_id
                    && report.github.node_id.is_none()
                {
                    if report.dismissed_at.is_none() {
                        tx.execute(
                            &format!(
                                "UPDATE {table} AS alias SET data = json_set(alias.data, '$.dismissedAt', original.dismissed)
                                 FROM (SELECT min(json_extract(data, '$.dismissedAt')) AS dismissed
                                       FROM (SELECT key, data FROM new_issues UNION ALL SELECT key, data FROM launched_reports)
                                       WHERE key = ?1 OR substr(key, 1, length(?1) + 2) = ?1 || ' n') AS original
                                 WHERE alias.rowid = ?2 AND original.dismissed IS NOT NULL"
                            ),
                            params![node_key(node), row],
                        )?;
                    }
                    key_verified_report(&tx, table, row, node)?;
                }
                changed = true;
                if table == "launched_reports"
                    && returning.contains(&key)
                    && report.dismissed_at.is_none()
                    && report.github.state == ReportState::Closed
                    && github.state == ReportState::Open
                {
                    reopened.get_or_insert(row);
                }
            }
        }
        let back = match reopened {
            Some(row) => restore_launched_row(&tx, row, RestoreReport::Reopen)?,
            None => None,
        };
        self.commit(tx)?;
        Ok((changed, back))
    }

    pub(crate) fn report_by_seq(&self, seq: i64) -> Result<Option<NewIssue>> {
        let raw: Option<String> = self.with(|c| {
            c.query_row(
                "SELECT data FROM new_issues WHERE seq = ?1
                 UNION ALL SELECT data FROM launched_reports WHERE seq = ?1 LIMIT 1",
                [seq],
                |row| row.get(0),
            )
            .optional()
        })?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub(crate) fn reports_with_seq(&self) -> Result<Vec<(Option<i64>, NewIssue)>> {
        let rows: Vec<(Option<i64>, String)> = self.with(|c| {
            let mut st = c.prepare(
                "SELECT seq, data FROM (
                    SELECT seq, data, 0 AS launched, rowid AS position FROM new_issues
                    UNION ALL SELECT seq, data, 1, rowid FROM launched_reports
                 ) ORDER BY launched, position DESC",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        rows.into_iter().map(|(seq, raw)| Ok((seq, serde_json::from_str(&raw)?))).collect()
    }

    pub fn launched_reports(&self) -> Result<Vec<NewIssue>> {
        Ok(self.reports()?.1)
    }

    /// The launched reports, each with the key a [`ReportRead`] names it by and the key it is
    /// stored under, which differ for a report launched beside an earlier one.
    pub fn launched_reports_by_key(&self) -> Result<Vec<(String, String, NewIssue)>> {
        let rows: Vec<(String, String)> = self.with(|c| {
            let mut st = c.prepare("SELECT key, data FROM launched_reports ORDER BY rowid")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        rows.into_iter()
            .map(|(stored, d)| {
                let key = base_key(&stored).to_owned();
                Ok((key, stored, serde_json::from_str(&d)?))
            })
            .collect()
    }

    /// The reports on the new issues, by id, and the launched ones, read together so a report
    /// moving between the two is in exactly one.
    pub fn reports(&self) -> Result<Reports> {
        let (fresh, launched): (Vec<(i64, String)>, Vec<String>) = self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let mut st = tx.prepare("SELECT seq, data FROM new_issues ORDER BY seq")?;
            let fresh = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            let mut st = tx.prepare("SELECT data FROM launched_reports ORDER BY rowid")?;
            let launched = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok((fresh, launched))
        })?;
        let fresh = fresh.into_iter().map(|(seq, d)| Ok((seq, serde_json::from_str(&d)?))).collect::<Result<_>>()?;
        let launched = launched.iter().map(|d| Ok(serde_json::from_str(d)?)).collect::<Result<_>>()?;
        Ok((fresh, launched))
    }

    pub fn pairing_token_insert(
        &self,
        token_hash: &str,
        label: Option<&str>,
        created_at: &str,
        expires_at: &str,
        prune_before: &str,
    ) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM pairing_tokens WHERE expires_at <= ?1", [prune_before])?;
        tx.execute(
            "INSERT INTO pairing_tokens (token_hash, label, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
            params![token_hash, label, created_at, expires_at],
        )?;
        self.commit(tx)?;
        Ok(())
    }

    pub fn pairing_token_redeem(
        &self,
        token_hash: &str,
        session_hash: &str,
        fallback_label: Option<&str>,
        now_iso: &str,
        session_expires_at: &str,
    ) -> Result<RedeemResult> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let row: Option<(Option<String>, String, Option<String>)> = tx
            .query_row(
                "SELECT label, expires_at, used_at FROM pairing_tokens WHERE token_hash = ?1",
                [token_hash],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((token_label, expires_at, used_at)) = row else {
            return Ok(RedeemResult::NotFound);
        };
        if used_at.is_some() {
            return Ok(RedeemResult::AlreadyUsed);
        }
        if !is_unexpired(now_iso, &expires_at) {
            return Ok(RedeemResult::Expired);
        }
        let updated = tx.execute(
            "UPDATE pairing_tokens SET used_at = ?2 WHERE token_hash = ?1 AND used_at IS NULL",
            params![token_hash, now_iso],
        )?;
        if updated != 1 {
            return Ok(RedeemResult::AlreadyUsed);
        }
        let label = token_label.or_else(|| fallback_label.map(str::to_string));
        tx.execute(
            "INSERT INTO board_sessions (token_hash, label, created_at, last_seen_at, expires_at)
             VALUES (?1, ?2, ?3, ?3, ?4)",
            params![session_hash, label, now_iso, session_expires_at],
        )?;
        let seq = tx.last_insert_rowid();
        self.commit(tx)?;
        Ok(RedeemResult::Redeemed(BoardSession {
            seq,
            id: crate::pairing::format_session_id(seq),
            label,
            created_at: now_iso.to_string(),
            last_seen_at: now_iso.to_string(),
            expires_at: session_expires_at.to_string(),
        }))
    }

    pub fn board_session_verify(&self, token_hash: &str, now_iso: &str) -> Result<Option<BoardSession>> {
        self.with(|c| {
            let row: Option<BoardSession> = c
                .query_row(
                    "SELECT seq, label, created_at, last_seen_at, expires_at FROM board_sessions WHERE token_hash = ?1",
                    [token_hash],
                    |r| {
                        let seq: i64 = r.get(0)?;
                        Ok(BoardSession {
                            seq,
                            id: crate::pairing::format_session_id(seq),
                            label: r.get(1)?,
                            created_at: r.get(2)?,
                            last_seen_at: r.get(3)?,
                            expires_at: r.get(4)?,
                        })
                    },
                )
                .optional()?;
            let Some(mut session) = row else {
                return Ok(None);
            };
            if !is_unexpired(now_iso, &session.expires_at) {
                return Ok(None);
            }
            if session.last_seen_at != now_iso {
                c.execute("UPDATE board_sessions SET last_seen_at = ?2 WHERE seq = ?1", params![session.seq, now_iso])?;
                session.last_seen_at = now_iso.to_string();
            }
            Ok(Some(session))
        })
    }

    pub fn board_session_is_active(&self, seq: i64, now_iso: &str) -> Result<bool> {
        let exp: Option<String> = self.with(|c| {
            c.query_row("SELECT expires_at FROM board_sessions WHERE seq = ?1", [seq], |r| r.get(0)).optional()
        })?;
        Ok(exp.is_some_and(|e| is_unexpired(now_iso, &e)))
    }

    pub fn board_sessions_active(&self, now_iso: &str) -> Result<Vec<BoardSession>> {
        let rows: Vec<BoardSession> = self.with(|c| {
            let mut st =
                c.prepare("SELECT seq, CASE WHEN token_hash LIKE 'approval:%' THEN '[approvals] ' || COALESCE(label, '') ELSE label END,
                           created_at, last_seen_at, expires_at FROM board_sessions ORDER BY seq")?;
            st.query_map([], |r| {
                let seq: i64 = r.get(0)?;
                Ok(BoardSession {
                    seq,
                    id: crate::pairing::format_session_id(seq),
                    label: r.get(1)?,
                    created_at: r.get(2)?,
                    last_seen_at: r.get(3)?,
                    expires_at: r.get(4)?,
                })
            })?
            .collect()
        })?;
        Ok(rows.into_iter().filter(|s| is_unexpired(now_iso, &s.expires_at)).collect())
    }

    pub fn board_session_revoke(&self, seq: i64, now_iso: &str) -> Result<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exp: Option<String> =
            tx.query_row("SELECT expires_at FROM board_sessions WHERE seq = ?1", [seq], |r| r.get(0)).optional()?;
        tx.execute("DELETE FROM board_sessions WHERE seq = ?1", [seq])?;
        self.commit(tx)?;
        Ok(exp.is_some_and(|e| is_unexpired(now_iso, &e)))
    }

    pub fn board_session_revoke_all(&self, now_iso: &str) -> Result<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exps: Vec<String> = {
            let mut st = tx.prepare("SELECT expires_at FROM board_sessions")?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let active = exps.iter().filter(|e| is_unexpired(now_iso, e)).count();
        tx.execute("DELETE FROM board_sessions", [])?;
        self.commit(tx)?;
        Ok(active)
    }
}

fn release_pick(tx: &rusqlite::Transaction, seq: i64) -> Result<bool> {
    let row: Option<(String, String)> = tx
        .query_row(
            "SELECT pool, data FROM pool_picks WHERE seq = ?1 AND json_extract(data, '$.thread') IS NULL",
            [seq],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((pool, data)) = row else { return Ok(false) };
    let held: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM pending WHERE json_extract(data, '$.pick.seq') = ?1
             UNION ALL SELECT 1 FROM ask_launches WHERE json_extract(data, '$.pick.seq') = ?1 LIMIT 1",
            [seq],
            |r| r.get(0),
        )
        .optional()?;
    if held.is_some() {
        return Ok(false);
    }
    let v: Value = serde_json::from_str(&data)?;
    let debit: BTreeMap<String, i64> = serde_json::from_value(v["debit"].clone()).unwrap_or_default();
    tx.execute("DELETE FROM pool_picks WHERE seq = ?1", [seq])?;
    add_credits(tx, &pool, &debit, -1)?;
    Ok(true)
}

fn add_credits(
    tx: &rusqlite::Transaction,
    pool: &str,
    delta: &BTreeMap<String, i64>,
    sign: i64,
) -> rusqlite::Result<()> {
    for (instance, d) in delta {
        tx.execute(
            "INSERT INTO pool_members (pool, instance, credit) VALUES (?1, ?2, ?3)
             ON CONFLICT (pool, instance) DO UPDATE SET credit = credit + excluded.credit",
            params![pool, instance, sign * d],
        )?;
    }
    Ok(())
}

pub(crate) fn saved_graph_plannable(refresh: &Value) -> bool {
    let graph = &refresh["graph"];
    !graph.is_null() && graph["graph"]["read"]["verdict"] != "stale"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_keeps_an_issue_node_only_beside_its_own_issue() {
        let old =
            Identity { issue: Some("acme/widgets#1".into()), issue_node: Some("I_1".into()), ..Default::default() };
        let same = Identity { issue: Some("Acme/Widgets#1".into()), ..Default::default() };
        let other = Identity { issue: Some("acme/widgets#2".into()), ..Default::default() };

        assert_eq!(same.or(old.clone()).issue_node.as_deref(), Some("I_1"));
        assert_eq!(Identity::default().or(old.clone()).issue_node.as_deref(), Some("I_1"));
        assert_eq!(other.or(old).issue_node, None);
    }

    fn schema_objects(store: &Store) -> Vec<(String, String, String, String)> {
        store
            .with(|c| {
                let mut st = c.prepare(
                    "SELECT type, name, tbl_name, sql FROM sqlite_master \
                     WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY type, name",
                )?;
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect()
            })
            .unwrap()
    }

    fn table_columns(store: &Store, table: &str) -> Vec<String> {
        store
            .with(|c| {
                let mut st = c.prepare(&format!("SELECT name FROM pragma_table_info('{table}') ORDER BY cid"))?;
                st.query_map([], |r| r.get(0))?.collect()
            })
            .unwrap()
    }

    fn legacy_report(n: u64) -> String {
        format!(
            r#"{{"url":"https://github.com/acme/widgets/issues/{n}","repo":"acme/widgets","number":{n},
                "label":"widgets#{n}","title":null,"note":null,"thread":"th-a","threadLink":null,
                "threadTitle":null,"at":"2026-11-17T12:00:00Z","dismissedAt":null}}"#
        )
    }

    #[test]
    fn an_older_usage_table_gains_weights_and_rubric_and_keeps_its_calls() {
        let dir = tempfile::tempdir().unwrap();
        {
            let c = Connection::open(dir.path().join(crate::platform::STORE_FILE)).unwrap();
            c.execute_batch(
                "CREATE TABLE api_calls (
                   seq INTEGER PRIMARY KEY AUTOINCREMENT, service TEXT NOT NULL, at TEXT NOT NULL, model TEXT NOT NULL,
                   input INTEGER NOT NULL, output INTEGER NOT NULL, latency_ms INTEGER NOT NULL, outcome TEXT NOT NULL);
                 INSERT INTO api_calls (service, at, model, input, output, latency_ms, outcome)
                   VALUES ('typesafe', '2026-12-01T00:00:00Z', 'jev-1.16.0', 10, 2, 50, 'ok');",
            )
            .unwrap();
        }
        let store = Store::open(dir.path()).unwrap();
        let columns = table_columns(&store, "api_calls");
        assert!(columns.contains(&"weights".to_string()) && columns.contains(&"rubric".to_string()), "{columns:?}");
        let call = ApiCall {
            service: "typesafe".into(),
            at: "2026-12-02T00:00:00Z".into(),
            model: "jev-1.16.0".into(),
            input_tokens: 1,
            output_tokens: 1,
            latency_ms: 1,
            outcome: "ok".into(),
            weights: Some("sha256:abc".into()),
            rubric: Some("activity-1".into()),
        };
        store.api_call_put(&call, "2026-11-01T00:00:00Z").unwrap();
        let calls = store.api_calls("typesafe", None).unwrap();
        assert_eq!((calls[0].weights.as_deref(), calls[0].rubric.as_deref()), (None, None));
        assert_eq!(calls[1], call);
        drop(store);
        Store::open(dir.path()).expect("a second open finds the columns in place");
    }

    #[test]
    fn legacy_reports_migrate_as_unknown_and_keep_their_id_through_a_launch() {
        use crate::report_state::ReportState;
        let dir = tempfile::tempdir().unwrap();
        {
            let c = Connection::open(dir.path().join(crate::platform::STORE_FILE)).unwrap();
            c.execute_batch(
                "CREATE TABLE new_issues (seq INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT NOT NULL UNIQUE, data TEXT NOT NULL);
                 CREATE TABLE launched_reports (key TEXT PRIMARY KEY, data TEXT NOT NULL);",
            )
            .unwrap();
            c.execute("INSERT INTO new_issues (seq, key, data) VALUES (3, 'acme/widgets#4', ?1)", [legacy_report(4)])
                .unwrap();
            c.execute("INSERT INTO launched_reports (key, data) VALUES ('acme/widgets#5', ?1)", [legacy_report(5)])
                .unwrap();
        }
        let store = Store::open(dir.path()).unwrap();
        assert!(table_columns(&store, "launched_reports").contains(&"seq".to_string()));
        let (seq, report) = store.new_issue_by_key("acme/widgets#4").unwrap().unwrap();
        assert_eq!(seq, 3);
        assert_eq!(report.github.state, ReportState::Unknown);
        assert_eq!(store.launched_reports().unwrap()[0].github.state, ReportState::Unknown);

        assert!(store.new_issue_launch("acme/widgets#4").unwrap());
        assert_eq!(store.new_issue_restore_launched("acme/widgets#4", None).unwrap(), Some((3, report)));
        assert_eq!(store.new_issue_restore_launched("acme/widgets#4", None).unwrap(), None, "already back");
        let (fresh, _) = store.new_issue_restore_launched("acme/widgets#5", None).unwrap().unwrap();
        assert!(fresh > 3, "a report launched before ids were kept comes back under a new one: {fresh}");
        assert!(store.launched_reports().unwrap().is_empty());
        assert_eq!(store.new_issue_restore_launched("acme/widgets#6", None).unwrap(), None);
    }

    #[test]
    fn relaunching_a_report_an_older_release_launched_twice_keeps_the_first() {
        let store = Store::open_memory().unwrap();
        let first = legacy_report(4).replace("th-a", "th-first");
        let later = legacy_report(4).replace("th-a", "th-later");
        store
            .with(|c| {
                c.execute("INSERT INTO launched_reports (key, data, seq) VALUES ('acme/widgets#4', ?1, 2)", [&first])?;
                c.execute("INSERT INTO new_issues (seq, key, data) VALUES (7, 'acme/widgets#4', ?1)", [&later])
            })
            .unwrap();
        assert!(store.new_issue_launch("acme/widgets#4").unwrap());
        let threads: Vec<String> = store.launched_reports().unwrap().into_iter().map(|i| i.thread).collect();
        assert_eq!(threads, ["th-first", "th-later"]);
        let failed = ReportRead {
            key: "acme/widgets#4".into(),
            asked: "acme/widgets".into(),
            number: 4,
            at: "2026-11-17T13:00:00Z".into(),
            outcome: crate::report_state::ReadOutcome::Failed,
        };
        assert!(store.new_issue_apply_read(&failed).unwrap());
        assert!(store.launched_reports().unwrap().iter().all(|i| i.github.stale.is_some()), "a read reaches both");
        let (seq, back) = store.new_issue_restore_launched("acme/widgets#4", None).unwrap().unwrap();
        assert_eq!((seq, back.thread.as_str()), (2, "th-first"));
        assert_eq!(store.launched_reports().unwrap().len(), 1, "the later report stays launched");
    }

    #[test]
    fn a_launched_report_of_another_node_is_not_brought_back() {
        let store = Store::open_memory().unwrap();
        let verified =
            legacy_report(4).replace(r#""dismissedAt":null"#, r#""dismissedAt":null,"github":{"nodeId":"I_old"}"#);
        store
            .with(|c| {
                c.execute("INSERT INTO launched_reports (key, data, seq) VALUES ('acme/widgets#4', ?1, 2)", [&verified])
            })
            .unwrap();
        migrate_report_keys(&store.lock()).unwrap();
        assert_eq!(store.new_issue_restore_launched("acme/widgets#4", Some("I_new")).unwrap(), None);
        assert!(store.new_issue_restore_launched("acme/widgets#4", Some("I_old")).unwrap().is_some());
        store
            .with(|c| {
                c.execute(
                    "INSERT INTO launched_reports (key, data, seq) VALUES ('acme/widgets#5', ?1, 3)",
                    [&legacy_report(5)],
                )
            })
            .unwrap();
        assert_eq!(store.new_issue_restore_launched("acme/widgets#5", Some("I_new")).unwrap(), None);
        assert!(store.new_issue_restore_launched("acme/widgets#5", None).unwrap().is_some());
    }

    #[test]
    fn a_launch_that_ends_takes_back_its_own_report_even_unverified() {
        let store = Store::open_memory().unwrap();
        store
            .with(|c| {
                c.execute(
                    "INSERT INTO launched_reports (key, data, seq) VALUES ('acme/widgets#4', ?1, 2)",
                    [legacy_report(4)],
                )
            })
            .unwrap();
        assert_eq!(store.new_issue_restore_launched("acme/widgets#4", Some("I_4")).unwrap(), None);
        let (seq, _) = store.new_issue_return_launched("acme/widgets#4", Some("I_4")).unwrap().unwrap();
        assert_eq!(seq, 2);
    }

    #[test]
    fn two_reports_launched_at_one_address_each_come_back_as_their_own() {
        use crate::report_state::{IssueFacts, ReadOutcome};
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let closed = |node: &str| {
            legacy_report(4).replace(
                r#""dismissedAt":null"#,
                &format!(r#""dismissedAt":null,"github":{{"state":"closed","nodeId":"{node}"}}"#),
            )
        };
        store
            .with(|c| {
                c.execute(
                    "INSERT INTO launched_reports (key, data, seq) VALUES ('acme/widgets#4', ?1, 2)",
                    [closed("I_old")],
                )?;
                c.execute("INSERT INTO new_issues (seq, key, data) VALUES (7, 'acme/widgets#4', ?1)", [closed("I_new")])
            })
            .unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.new_issues_by_key().unwrap()[0].0, "node:I_new");
        assert_eq!(store.launch_report_seq("acme/widgets#4", Some("I_new")).unwrap(), Some(7));
        assert!(store.new_issue_launch_seq(7).unwrap());
        let keys: Vec<(String, String)> =
            store.launched_reports_by_key().unwrap().into_iter().map(|(k, stored, _)| (k, stored)).collect();
        let k = "acme/widgets#4".to_string();
        assert_eq!(keys, [("node:I_old".into(), "node:I_old".into()), ("node:I_new".into(), "node:I_new".into())]);

        let (seq, back) = store.new_issue_restore_launched("acme/renamed#9", Some("I_new")).unwrap().unwrap();
        assert_eq!((seq, back.github.node_id.as_deref()), (7, Some("I_new")));
        assert_eq!(store.launch_report_seq(&k, Some("I_new")).unwrap(), Some(7));
        assert!(store.new_issue_launch_seq(7).unwrap());
        assert_eq!(store.new_issue_return_launched(&k, None).unwrap(), None, "two nodes share the address");

        let (seq, _) = store.new_issue_restore_launched(&k, Some("I_old")).unwrap().unwrap();
        assert_eq!(seq, 2);
        let reopened = ReportRead {
            key: "node:I_new".into(),
            asked: "acme/widgets".into(),
            number: 4,
            at: "2026-11-17T13:00:00Z".into(),
            outcome: ReadOutcome::Found(IssueFacts {
                node_id: "I_new".into(),
                repo_id: "R_1".into(),
                repo: "acme/widgets".into(),
                number: 4,
                closed: false,
                closed_at: None,
                created_at: "2026-11-17T11:30:00Z".into(),
            }),
        };
        let returning = HashSet::from(["node:I_new".into()]);
        assert_eq!(store.new_issue_apply_read_returning(&reopened, &returning).unwrap(), (true, Some(7)));
        assert!(store.launched_reports().unwrap().is_empty());
        let old = store.new_issue_get(2).unwrap().unwrap();
        assert_eq!(old.github.state, ReportState::Closed);
        assert_eq!(old.github.stale, None);
        assert_eq!(store.new_issue_get(7).unwrap().unwrap().github.state, ReportState::Open);
    }

    #[test]
    fn a_read_reaches_only_the_reports_it_asked_about() {
        use crate::report_state::{IssueFacts, ReadOutcome, ReportState};
        let store = Store::open_memory().unwrap();
        let moved = legacy_report(4).replace(
            r#""dismissedAt":null"#,
            r#""dismissedAt":null,"github":{"nodeId":"I_A","repo":"acme/gadgets","number":9}"#,
        );
        store
            .with(|c| {
                c.execute("INSERT INTO launched_reports (key, data, seq) VALUES ('acme/widgets#4', ?1, 2)", [&moved])?;
                c.execute(
                    "INSERT INTO new_issues (seq, key, data) VALUES (3, 'acme/widgets#4', ?1)",
                    [legacy_report(4)],
                )
            })
            .unwrap();
        let read = |repo: &str, number: u64, node: &str| ReportRead {
            key: "acme/widgets#4".into(),
            asked: repo.into(),
            number,
            at: "2026-11-17T13:00:00Z".into(),
            outcome: ReadOutcome::Found(IssueFacts {
                node_id: node.into(),
                repo_id: "R_1".into(),
                repo: repo.into(),
                number,
                closed: true,
                closed_at: None,
                created_at: "2026-11-17T11:30:00Z".into(),
            }),
        };
        assert!(store.new_issue_apply_read(&read("acme/gadgets", 9, "I_A")).unwrap());
        assert_eq!(store.launched_reports().unwrap()[0].github.state, ReportState::Closed);
        let fresh = store.new_issue_by_key("acme/widgets#4").unwrap().unwrap().1;
        assert_eq!(fresh.github, ReportGithub::default(), "a read of where A moved says nothing about B");
        assert!(store.new_issue_apply_read(&read("acme/widgets", 4, "I_B")).unwrap());
        let fresh = store.new_issue_by_key("acme/widgets#4").unwrap().unwrap().1;
        assert_eq!(fresh.github.node_id.as_deref(), Some("I_B"));
        assert_eq!(store.launched_reports().unwrap()[0].github.stale, None, "a read of B's slug says nothing about A");
    }

    #[test]
    fn a_read_touches_only_the_reports_github_record_in_either_table() {
        use crate::report_state::{IssueFacts, ReadOutcome, ReportState};
        let store = Store::open_memory().unwrap();
        for (seq, n) in [(1, 4), (2, 5)] {
            store
                .with(|c| {
                    c.execute(
                        "INSERT INTO new_issues (seq, key, data) VALUES (?1, ?2, ?3)",
                        params![seq, format!("acme/widgets#{n}"), legacy_report(n)],
                    )
                })
                .unwrap();
        }
        let (seq, mut dismissed) = store.new_issue_by_key("acme/widgets#4").unwrap().unwrap();
        dismissed.dismissed_at = Some("2026-11-17T12:30:00Z".into());
        store.new_issue_update(seq, &dismissed).unwrap();
        store.new_issue_launch("acme/widgets#5").unwrap();
        let read = |n: u64| ReportRead {
            key: format!("acme/widgets#{n}"),
            asked: "acme/widgets".into(),
            number: n,
            at: "2026-11-17T13:00:00Z".into(),
            outcome: ReadOutcome::Found(IssueFacts {
                node_id: format!("I_{n}"),
                repo_id: "R_1".into(),
                repo: "acme/widgets".into(),
                number: n,
                closed: true,
                closed_at: Some("2026-11-17T12:45:00Z".into()),
                created_at: "2026-11-17T11:00:00Z".into(),
            }),
        };
        assert!(store.new_issue_apply_read(&read(4)).unwrap());
        assert!(!store.new_issue_apply_read(&read(4)).unwrap(), "applying it again changes nothing");
        let (_, after) = store.new_issue_by_key("acme/widgets#4").unwrap().unwrap();
        assert_eq!(after.github.state, ReportState::Closed);
        assert_eq!(after.dismissed_at, dismissed.dismissed_at);
        assert_eq!(NewIssue { github: Default::default(), ..after }, dismissed);
        assert!(store.new_issue_apply_read(&read(5)).unwrap());
        assert_eq!(store.launched_reports().unwrap()[0].github.state, ReportState::Closed);
        assert!(!store.new_issue_apply_read(&read(6)).unwrap(), "no report, nothing to change");
    }

    #[test]
    fn a_card_move_counts_only_a_new_ticket_and_a_pr_fill_keeps_it() {
        use serde_json::json;
        let store = Store::open_memory().unwrap();
        let item = WaitingItem { id: "b1".into(), text: "t".into(), from: None, link: None, at: "T".into() };
        store.waiting_insert("board", &item, Some(&json!({"ticket": "old"}))).unwrap();
        let row = || store.waiting_data("board", false).unwrap().remove(0);
        let seq = row().3;
        let stale = row().1.unwrap();
        store.waiting_retarget("board", seq, None, None, "heir").unwrap();
        store
            .waiting_asked_edit("board", seq, |a| {
                a.push(json!({"id": "q1"}));
                Ok(())
            })
            .unwrap();
        store.waiting_retarget("board", seq, None, None, "heir").unwrap();
        assert_eq!(row().1.unwrap(), json!({"ticket": "heir", "moves": 1, "asked": [{"id": "q1"}]}));
        store
            .waiting_asked_edit("board", seq, |a| {
                a.clear();
                Ok(())
            })
            .unwrap();
        assert!(stale.get("pr").is_none());
        store.waiting_set_pr("board", seq, &json!({"repo": "acme/widgets"}), true).unwrap();
        store.waiting_set_pr("board", seq, &Value::Null, true).unwrap();
        assert_eq!(
            row().1.unwrap(),
            json!({"ticket": "heir", "moves": 1, "asked": [], "pr": {"repo": "acme/widgets"}})
        );
        store.waiting_resolve_seq("board", seq, Some("dismissed"), "T").unwrap();
        store.waiting_retarget("board", seq, Some("late"), None, "later").unwrap();
        let done = store.waiting_data("board", true).unwrap().remove(0);
        assert_eq!(done.1.unwrap()["ticket"], "heir", "a finished card keeps its ticket");
        assert_eq!(done.0.from, None);
    }

    #[test]
    fn voice_token_is_kept_apart_from_the_mcp_token() {
        let store = Store::open_memory().unwrap();
        let mcp = StoredToken {
            access_token: "mcp".into(),
            client_id: "client-1".into(),
            expires_at: "2026-12-31T00:00:00.000Z".into(),
            obtained_at: "2026-12-01T00:00:00.000Z".into(),
        };
        store.token_set(&mcp).unwrap();
        assert_eq!(store.voice_token_get().unwrap(), None);
        let mut voice = StoredVoiceToken {
            access_token: "voice-1".into(),
            session_id: "s1".into(),
            expires_at: "2026-12-31T00:00:00.000Z".into(),
            obtained_at: "2026-12-01T00:00:00.000Z".into(),
        };
        store.voice_token_set(&voice).unwrap();
        voice.access_token = "voice-2".into();
        voice.session_id = "s2".into();
        store.voice_token_set(&voice).unwrap();
        assert_eq!(store.voice_token_get().unwrap(), Some(voice));
        assert_eq!(store.token_get().unwrap(), Some(mcp));
    }

    #[cfg(unix)]
    #[test]
    fn a_descriptor_inherited_during_claim_cannot_hold_off_archive_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let guard = store.try_archive_dispatch().unwrap().unwrap();
        let _inherited = guard.file.as_ref().unwrap().try_clone().unwrap();
        drop(guard);
        assert!(store.try_archive_dispatch().unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_peer_opening_the_database_through_a_file_symlink_shares_the_archive_lock() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let alias = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(store.path(), alias.path().join(crate::platform::STORE_FILE)).unwrap();
        let peer = Store::open(alias.path()).unwrap();
        let guard = store.try_archive_dispatch().unwrap().unwrap();
        assert!(peer.try_archive_dispatch().unwrap().is_none());
        drop(guard);
        assert!(peer.try_archive_dispatch().unwrap().is_some());
    }

    #[test]
    fn open_memory_matches_open_schema_and_migrations() {
        let dir = tempfile::tempdir().unwrap();
        let wal = Store::open(dir.path()).unwrap();
        let mem = Store::open_memory().unwrap();

        assert_eq!(mem.path(), Path::new(":memory:"));
        assert_eq!(schema_objects(&mem), schema_objects(&wal));
        assert_eq!(table_columns(&mem, "waiting"), table_columns(&wal, "waiting"));
        assert_eq!(table_columns(&mem, "outbox"), table_columns(&wal, "outbox"));
        assert!(table_columns(&mem, "waiting").iter().any(|c| c == "data"));
        assert!(table_columns(&mem, "outbox").iter().any(|c| c == "allow_closed"));
    }

    fn worker_link() -> Link {
        Link {
            child: "mcp:w1".into(),
            parent: "mcp:t1".into(),
            label: "#41 PR 1/1".into(),
            role: "worker".into(),
            parent_role: Some("ticket".into()),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            link: None,
            opened: "2026-11-17T12:00:00Z".into(),
            opened_seq: None,
            pr_checked: None,
            adopted_from: Vec::new(),
            last_up: "2026-11-17T12:00:00Z".into(),
            last_seen: None,
            last_nudge: None,
            nudges: 0,
            escalated: false,
            escalation: None,
            reported: Vec::new(),
            gate: None,
            gate_since: None,
            gate_pr: None,
            worker_gate_pr: None,
            closed: false,
            closed_at: None,
            closed_how: None,
            closed_repo: None,
            issue_missing: false,
            close_order: 0,
            binding: 0,
            epoch: 0,
            parent_binding: None,
            unread: Vec::new(),
            bad_run: None,
            failed_runs: 0,
            settled_at: None,
            restored_at: None,
            base: Default::default(),
            project: None,
            paused_at: None,
            busy_since: None,
            busy_run: None,
            identity: Identity::default(),
            brief: None,
            pr: None,
            profile: None,
            launch_id: None,
            model_overrides: Default::default(),
            auto_init: None,
        }
    }

    #[test]
    fn pruning_split_plans_keeps_those_of_open_tickets() {
        let store = Store::open_memory().unwrap();
        let mut open = worker_link();
        open.child = "t:open".into();
        store.link_save(&open).unwrap();
        let kept = store.split_plan_add("t:open", "2026-12-01T00:00:00Z", &serde_json::json!({"n": 0})).unwrap();
        let gone = store.split_plan_add("t:gone", "2026-12-01T00:00:00Z", &serde_json::json!({"n": 1})).unwrap();
        for i in 0..KEEP_SPLIT_PLANS {
            store.split_plan_add("t:other", "2026-12-01T00:00:00Z", &serde_json::json!({"n": i + 2})).unwrap();
        }
        assert!(store.split_plan_get(kept).unwrap().is_some(), "an open ticket's plan stays");
        assert!(store.split_plan_get(gone).unwrap().is_none(), "a closed ticket's old plan goes");
        store.ticket_launch_put("launch-1", &serde_json::json!({"source": "board"})).unwrap();
        store.ticket_launch_put("launch-1", &serde_json::json!({"source": "launch"})).unwrap();
        assert_eq!(store.ticket_launch_get("launch-1").unwrap(), Some(serde_json::json!({"source": "launch"})));
        assert_eq!(store.ticket_launch_get("launch-2").unwrap(), None);
    }

    #[test]
    fn older_link_writers_preserve_models_only_for_the_same_ticket() {
        let store = Store::open_memory().unwrap();
        let mut ticket = worker_link();
        ticket.parent = "board".into();
        ticket.role = "ticket".into();
        ticket.launch_id = Some("one".into());
        ticket.identity.issue = Some("acme/widgets#1".into());
        ticket.model_overrides.worker = LaunchModel::Pool { pool: "team".into() };
        store.link_save(&ticket).unwrap();
        let mut legacy = serde_json::to_value(&ticket).unwrap();
        legacy.as_object_mut().unwrap().remove("modelOverrides");
        legacy["issueNode"] = "node-one".into();
        legacy["binding"] = 2.into();
        let rewrite = |legacy: &Value| {
            store
                .with(|c| {
                    c.execute("UPDATE links SET data = ?1 WHERE child = ?2", params![legacy.to_string(), ticket.child])
                })
                .unwrap();
            store.link_get(&ticket.child).unwrap().unwrap()
        };
        let retained = rewrite(&legacy);
        assert_eq!(retained.model_overrides, ticket.model_overrides);
        assert_eq!(retained.binding, 2);
        legacy["issue"] = "acme/widgets#2".into();
        legacy["issueNode"] = "node-two".into();
        assert!(rewrite(&legacy).model_overrides.is_empty());
    }

    #[test]
    fn a_second_adopter_cannot_move_a_worker_from_a_stale_snapshot() {
        let store = Store::open_memory().unwrap();
        store.link_save(&worker_link()).unwrap();
        let first = store.children("mcp:t1", true).unwrap();
        let second = first.clone();
        store.adopt_links("mcp:t1", "mcp:t2", first, "t", Default::default()).unwrap();
        assert!(store.adopt_links("mcp:t1", "mcp:t3", second, "t", Default::default()).is_err());
        assert_eq!(store.link_get("mcp:w1").unwrap().unwrap().parent, "mcp:t2");
    }

    #[test]
    fn adoption_rejects_a_new_pr_or_answer_under_the_same_parent() {
        use serde_json::json;
        let store = Store::open_memory().unwrap();
        let mut worker = worker_link();
        store.link_save(&worker).unwrap();
        let old = store.children("mcp:t1", true).unwrap();
        worker.pr = Some(serde_json::from_value(json!({"repo":"acme/widgets","number":7,"head":"abc"})).unwrap());
        store.link_save(&worker).unwrap();
        assert!(store.adopt_links("mcp:t1", "mcp:t2", old, "t", Default::default()).is_err());

        let current = store.children("mcp:t1", true).unwrap();
        let answer = json!({"repo":"acme/widgets","pr":7,"head":"abc","ticket":"mcp:t1","worker":"mcp:w1",
            "workerLabel":"widgets","answer":"merge","card":"b1","approved":[],"after":[]});
        store.meta_set("merge_answer:acme/widgets#7", &answer.to_string()).unwrap();
        assert!(store.adopt_links("mcp:t1", "mcp:t2", current, "t", Default::default()).is_err());
        assert_eq!(store.link_get("mcp:w1").unwrap().unwrap().parent, "mcp:t1");
    }

    #[test]
    fn open_memory_is_isolated_and_supports_core_and_transactional_ops() {
        let a = Store::open_memory().unwrap();
        let b = Store::open_memory().unwrap();

        a.meta_set("k", "v").unwrap();
        assert_eq!(a.meta_get("k").unwrap().as_deref(), Some("v"));
        assert_eq!(b.meta_get("k").unwrap(), None);

        let link = worker_link();
        assert!(matches!(a.link_bind("mcp:w1", false, |_| Bind::Saved(link.clone())).unwrap(), Bind::Saved(_)));
        assert_eq!(a.links_all().unwrap().len(), 1);
        assert!(b.links_all().unwrap().is_empty());

        let wait = MergeWait {
            repo: "acme/widgets".into(),
            pr: 7,
            head: "1111111".into(),
            pull_request_id: "PR_acme/widgets_7".into(),
            method: None,
            thread: Some("mcp:t1".into()),
            label: Some("widgets#7".into()),
            merge_state: "CLEAN".into(),
            at: "2026-11-17T12:00:00Z".into(),
            status: WaitStatus::Waiting,
            approval: "appr-1".into(),
            failures: 0,
            last_error: None,
            advancing: None,
        };
        a.merge_wait_put(&wait).unwrap();
        for stale in [
            MergeWait { pull_request_id: "prior".into(), ..wait.clone() },
            MergeWait { head: "2222222".into(), ..wait.clone() },
            MergeWait { approval: "prior".into(), ..wait.clone() },
        ] {
            assert!(!a.merge_wait_retire(&stale).unwrap());
        }
        assert_eq!(a.merge_wait_rows().unwrap(), vec![("acme/widgets".into(), 7, wait)]);

        let wake = Wake {
            repo: "acme/widgets",
            pr: 7,
            event: Some("merged"),
            ticket: "mcp:t1",
            from: "github",
            kind: "event",
            body: "acme/widgets#7 merged",
            at: "2026-11-17T12:01:00Z",
        };
        let handle =
            a.pr_event_wake(&wake, |h| format!("[inspan event from=github msg={h}]\nmerged")).unwrap().unwrap();
        assert_eq!(a.msg_get(&handle).unwrap().unwrap().body, "acme/widgets#7 merged");
        assert_eq!(a.pr_events_all().unwrap(), vec![("acme/widgets".into(), 7, "merged".into(), "mcp:t1".into())]);
        assert!(b.pr_events_all().unwrap().is_empty());
    }

    #[cfg(feature = "test-faults")]
    fn crash_of(f: impl FnOnce()) -> Option<StoreCrash> {
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).err()?;
        payload.downcast_ref::<StoreCrash>().copied()
    }

    #[test]
    fn a_message_sent_once_from_two_processes_is_stored_once() {
        let dir = tempfile::tempdir().unwrap();
        let service = Store::open(dir.path()).unwrap();
        let stdio = Store::open(dir.path()).unwrap();
        let to = |ticket: &'static str| move |m: &Message| m.to == ticket;
        let first = service.msg_once("mcp:w1", "mcp:t1", "event", "PR opened", "T1", to("mcp:t1")).unwrap();
        assert_eq!(stdio.msg_once("mcp:w1", "mcp:t1", "event", "PR opened", "T2", to("mcp:t1")).unwrap(), first);
        assert_eq!(service.msg_get(&first).unwrap().unwrap().at, "T1");
        let other = stdio.msg_once("mcp:w1", "mcp:t1", "event", "PR updated", "T3", to("mcp:t1")).unwrap();
        assert_ne!(other, first);
        assert_ne!(stdio.msg_once("mcp:w1", "mcp:t2", "event", "PR opened", "T4", to("mcp:t2")).unwrap(), first);
    }

    #[test]
    fn a_message_sent_once_reuses_only_a_row_its_caller_counts() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let first = store.msg_once("mcp:w1", "mcp:t1", "event", "PR opened", "T1", |_| true).unwrap();
        let second = store.msg_once("mcp:w1", "mcp:t2", "event", "PR opened", "T2", |_| false).unwrap();
        assert_ne!(second, first);
        assert_eq!(
            store.msg_once("mcp:w1", "mcp:t2", "event", "PR opened", "T3", |m| m.handle == first).unwrap(),
            first
        );
    }

    static RACER_WAITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn racer_waits(_: i32) -> bool {
        RACER_WAITED.store(true, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(5));
        true
    }

    #[test]
    fn a_message_sent_once_waits_for_a_write_in_flight_and_keeps_its_row() {
        let dir = tempfile::tempdir().unwrap();
        let holder = Store::open(dir.path()).unwrap();
        let stdio = Store::open(dir.path()).unwrap();
        stdio.lock().busy_handler(Some(racer_waits)).unwrap();
        let mut conn = holder.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
        let racer = std::thread::spawn(move || {
            stdio.msg_once("mcp:w1", "mcp:t1", "event", "PR opened", "T2", |m| m.to == "mcp:t1").unwrap()
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !RACER_WAITED.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(std::time::Instant::now() < deadline, "the racer never waited on the held write");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let held = Store::msg_insert(&tx, "mcp:w1", "mcp:t1", "event", "PR opened", "T1").unwrap();
        tx.commit().unwrap();
        drop(conn);
        assert_eq!(racer.join().unwrap(), held);
        let rows: i64 = holder.lock().query_row("SELECT count(*) FROM messages", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn merge_titles_survive_upgrade_and_enrichment_without_recounting() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let first = "2026-11-17T12:01:00Z";
        let later = "2026-11-17T12:05:00Z";
        store.merge_seen("acme/tools", 1, first, None, &["ticket-one"]).unwrap();
        store.lock().execute_batch("ALTER TABLE merges_seen DROP COLUMN title").unwrap();
        drop(store);

        let store = Store::open(dir.path()).unwrap();
        let read = || store.dispatch_history("2026-11-17T11:30:00Z", "2026-11-17T13:00:00Z", 10).unwrap();
        assert_eq!(read().merges[0].title, None);
        let name = Some("Restore exports");
        assert!(store.merge_seen_with_title("Acme/Tools", 1, later, None, &[], name).unwrap());
        assert!(!store.merge_seen_with_title("acme/tools", 1, later, None, &[], Some("renamed")).unwrap());
        assert!(!store.merge_seen("acme/tools", 1, later, None, &[]).unwrap());
        let now = read();
        assert_eq!(now.merge_total, 1);
        let row = &now.merges[0];
        assert_eq!(row.title.as_deref(), name);
        assert_eq!(row.observed_at, first);
        assert_eq!(row.tickets, ["ticket-one"]);
    }

    #[test]
    fn an_upgrade_backfills_merge_observations_from_pr_events_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let mark = |repo: &str, pr: u64, event: &str, ticket: &str, at: &str| {
            store.pr_event_mark(repo, pr, event, ticket, at).unwrap();
        };
        mark("Acme/Widgets", 7, "merged:abc", "mcp:t1", "2026-11-17T12:05:00Z");
        mark("acme/widgets", 7, "merged:abc", crate::board::BOARD, "2026-11-17T12:01:00Z");
        mark("acme/widgets", 8, "merged:2026-11-17T11:59:00Z", "mcp:t2", "2026-11-17T12:02:00Z");
        mark("acme/widgets", 9, "closed:2026-11-17T12:00:00Z", "mcp:t3", "2026-11-17T12:03:00Z");
        mark("acme/widgets", 10, "merged-in-code", "mcp:t4", "2026-11-17T12:04:00Z");
        store
            .lock()
            .execute_batch("DELETE FROM merges_seen; DELETE FROM meta WHERE key = 'merges_seen_backfilled';")
            .unwrap();
        drop(store);

        let reopened = Store::open(dir.path()).unwrap();
        reopened.lock().execute("UPDATE pr_events SET at = '2026-11-17T11:00:00Z'", []).unwrap();
        drop(reopened);
        let again = Store::open(dir.path()).unwrap();
        let read = again.dispatch_history("2026-11-17T11:30:00Z", "2026-11-17T13:00:00Z", 10).unwrap();

        assert_eq!((read.merge_total, read.merges.len()), (0, 0), "imported rows only stop replays");
        let rows: Vec<(String, i64, String, Option<String>, String, i64)> = again
            .lock()
            .prepare("SELECT repo, pr, observed_at, merged_at, tickets, legacy FROM merges_seen ORDER BY pr")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let row = |pr: i64, observed: &str, ticket: &str| {
            ("acme/widgets".to_string(), pr, observed.to_string(), None, format!("[\"{ticket}\"]"), 1)
        };
        assert_eq!(rows, vec![row(7, "2026-11-17T12:01:00Z", "mcp:t1"), row(8, "2026-11-17T12:02:00Z", "mcp:t2")]);
        assert!(!again.merge_seen("Acme/Widgets", 7, "2026-11-17T12:40:00Z", None, &["mcp:t1"]).unwrap());
        let read = again.dispatch_history("2026-11-17T11:30:00Z", "2026-11-17T13:00:00Z", 10).unwrap();
        assert_eq!(read.merge_total, 0, "a replay of an imported merge is not recent movement");
    }

    #[test]
    fn a_second_process_answer_survives_a_question_added_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let service = Store::open(dir.path()).unwrap();
        let stdio = Store::open(dir.path()).unwrap();
        let item = WaitingItem { id: "a1".into(), text: "gate".into(), from: None, link: None, at: "t".into() };
        service.waiting_insert("board", &item, Some(&serde_json::json!({"kind": "gate"}))).unwrap();
        let seq = service.waiting_data("board", false).unwrap()[0].3;
        let tell = || Tell { from: "board", to: "mcp:t1", stamp: None, kind: "reply", body: "asks" };
        let push = |id: &'static str| {
            move |asked: &mut Vec<Value>| {
                asked.push(serde_json::json!({"id": id, "text": id, "at": "t"}));
                Ok(())
            }
        };
        service.waiting_ask_telling("board", seq, push("q1"), tell(), "t", |h| h.to_string()).unwrap().unwrap();
        stdio
            .waiting_asked_edit("board", seq, |asked| {
                asked[0]["answer"] = serde_json::json!({"text": "because", "by": "t1", "at": "t"});
                Ok(())
            })
            .unwrap()
            .unwrap();
        service.waiting_ask_telling("board", seq, push("q2"), tell(), "t", |h| h.to_string()).unwrap().unwrap();
        let data = service.waiting_data("board", false).unwrap()[0].1.clone().unwrap();
        assert_eq!(data["asked"][0]["answer"]["text"], "because");
        assert_eq!(data["asked"][1]["id"], "q2");
        assert_eq!(service.outbox_all().unwrap().len(), 2);
        let refused = service.waiting_ask_telling("board", seq, |_| bail!("full"), tell(), "t", |h| h.to_string());
        assert!(refused.is_err());
        assert_eq!(service.outbox_all().unwrap().len(), 2, "a refused question queues no wake");
    }

    #[cfg(feature = "test-faults")]
    #[test]
    fn set_fault_counts_only_commits_and_crashes_at_the_nth_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let base = store.writes();
        store.kv_set("ns", "a", &serde_json::json!(1), "t").unwrap();
        assert_eq!(store.kv_get("ns", "a").unwrap(), Some(serde_json::json!(1)));
        assert_eq!(store.writes(), base + 1, "a read is not a write");
        let wake = Wake {
            repo: "acme/widgets",
            pr: 7,
            event: Some("merged"),
            ticket: "mcp:t1",
            from: "github",
            kind: "event",
            body: "merged",
            at: "t",
        };
        store.pr_event_wake(&wake, |h| h.to_string()).unwrap();
        assert_eq!(store.writes(), base + 2, "a transaction is one write");

        store.set_fault(Some(base + 4));
        store.kv_set("ns", "b", &serde_json::json!(2), "t").unwrap();
        assert_eq!(
            crash_of(|| drop(store.kv_set("ns", "c", &serde_json::json!(3), "t"))),
            Some(StoreCrash { write: base + 4 })
        );
        assert_eq!(crash_of(|| drop(store.kv_get("ns", "a"))), Some(StoreCrash { write: base + 4 }));
        drop(store);

        let reopened = Store::open(dir.path()).unwrap();
        assert_eq!(reopened.kv_list("ns", "").unwrap(), ["a", "b"], "the crashing write rolled back");
        assert_eq!(reopened.pr_events_all().unwrap().len(), 1);
        assert_eq!(reopened.writes(), 0);
    }

    #[cfg(feature = "test-faults")]
    #[test]
    fn a_crash_inside_a_transaction_rolls_back_every_statement() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.set_fault(Some(store.writes() + 1));
        let wake = Wake {
            repo: "acme/widgets",
            pr: 7,
            event: Some("merged"),
            ticket: "mcp:t1",
            from: "github",
            kind: "event",
            body: "merged",
            at: "t",
        };
        assert!(crash_of(|| drop(store.pr_event_wake(&wake, |h| h.to_string()))).is_some());
        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        assert!(reopened.pr_events_all().unwrap().is_empty());
        assert!(reopened.outbox_all().unwrap().is_empty());
    }

    #[cfg(feature = "test-faults")]
    #[test]
    fn a_card_closed_with_a_message_keeps_both_or_neither() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let item = WaitingItem { id: "b1".into(), text: "t".into(), from: None, link: None, at: "T".into() };
        store.waiting_insert("board", &item, None).unwrap();
        let seq = store.waiting_data("board", false).unwrap()[0].3;
        let tell = || Some(Tell { from: "board", to: "mcp:t1", stamp: None, kind: "reply", body: "no run" });
        store.set_fault(Some(store.writes() + 1));
        let close = || drop(store.waiting_resolve_telling("board", seq, "closed", "t", tell(), |h| h.to_string()));
        assert!(crash_of(close).is_some());
        drop(store);

        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.waiting_open("board").unwrap().len(), 1, "the card stays open");
        assert!(store.outbox_all().unwrap().is_empty());
        let handle = store.waiting_resolve_telling("board", seq, "closed", "t", tell(), |h| h.to_string()).unwrap();
        let handle = handle.flatten().unwrap();
        assert!(store.waiting_open("board").unwrap().is_empty());
        assert_eq!(store.outbox_all().unwrap()[0].handle, handle);
        assert_eq!(
            store.waiting_resolve_telling("board", seq, "closed", "t", tell(), |h| h.to_string()).unwrap(),
            None
        );
        assert_eq!(store.outbox_all().unwrap().len(), 1, "a closed card sends nothing again");
    }

    #[test]
    fn a_loose_pr_is_admitted_only_with_room_and_never_over_another_threads() {
        let store = Store::open_memory().unwrap();
        let loose = |thread: &str, number: u64| LoosePr {
            repo: "acme/widgets".into(),
            number,
            url: format!("https://github.com/acme/widgets/pull/{number}"),
            thread: thread.into(),
            issue: "https://github.com/acme/widgets/issues/6".into(),
            issue_ref: "acme/widgets#6".into(),
            issue_node: None,
            issue_seq: None,
            issue_title: None,
            title: None,
            source: LooseSource::Report,
            head: None,
            head_at: None,
            at: "2026-01-01T00:00:00Z".into(),
            ended_at: None,
            repo_id: None,
            recheck: false,
            checked_at: None,
        };
        assert_eq!(store.loose_pr_admit(&loose("a", 1), true, 1, 2).unwrap(), LooseAdmit::Saved);
        assert_eq!(
            store.loose_pr_admit(&loose("a", 1), true, 1, 2).unwrap(),
            LooseAdmit::Saved,
            "an update needs no room"
        );
        assert_eq!(store.loose_pr_admit(&loose("a", 2), true, 1, 2).unwrap(), LooseAdmit::ThreadFull);
        assert_eq!(store.loose_pr_admit(&loose("b", 1), true, 1, 2).unwrap(), LooseAdmit::Taken);
        assert_eq!(store.loose_pr_admit(&loose("b", 2), true, 1, 2).unwrap(), LooseAdmit::Saved);
        assert_eq!(store.loose_pr_admit(&loose("c", 3), true, 1, 2).unwrap(), LooseAdmit::BoardFull);
        assert_eq!(store.loose_pr_get("acme/widgets", 1).unwrap().unwrap().thread, "a");
        assert!(store.loose_pr_get("acme/widgets", 3).unwrap().is_none());
    }

    #[test]
    fn clearing_a_reported_head_leaves_a_newer_report_alone() {
        let store = Store::open_memory().unwrap();
        let mut row = LoosePr {
            repo: "acme/widgets".into(),
            number: 7,
            url: "https://github.com/acme/widgets/pull/7".into(),
            thread: "t".into(),
            issue: "https://github.com/acme/widgets/issues/6".into(),
            issue_ref: "acme/widgets#6".into(),
            issue_node: None,
            issue_seq: None,
            issue_title: None,
            title: None,
            source: LooseSource::Report,
            head: Some("aaa".into()),
            head_at: Some("2026-01-01T00:00:01Z".into()),
            at: "2026-01-01T00:00:00Z".into(),
            ended_at: None,
            repo_id: None,
            recheck: false,
            checked_at: None,
        };
        store.loose_pr_admit(&row, true, 10, 200).unwrap();
        row.head = Some("bbb".into());
        store.loose_pr_admit(&row, true, 10, 200).unwrap();

        assert!(!store.loose_pr_clear_head("acme/widgets", 7, "aaa", "2026-01-01T00:00:01Z").unwrap());
        assert_eq!(store.loose_pr_get("acme/widgets", 7).unwrap().unwrap().head.as_deref(), Some("bbb"));
        row.head_at = Some("2026-01-01T00:00:02Z".into());
        store.loose_pr_admit(&row, true, 10, 200).unwrap();
        assert!(!store.loose_pr_clear_head("acme/widgets", 7, "bbb", "2026-01-01T00:00:01Z").unwrap());
        assert!(store.loose_pr_clear_head("acme/widgets", 7, "bbb", "2026-01-01T00:00:02Z").unwrap());
        assert_eq!(store.loose_pr_get("acme/widgets", 7).unwrap().unwrap().head, None);
    }

    #[test]
    fn a_reported_loose_pr_outranks_a_later_t3_sighting() {
        let store = Store::open_memory().unwrap();
        let loose = |source, head: Option<&str>| LoosePr {
            repo: "Acme/Widgets".into(),
            number: 7,
            url: "https://github.com/Acme/Widgets/pull/7".into(),
            thread: "t".into(),
            issue: "https://github.com/Acme/Widgets/issues/6".into(),
            issue_ref: "Acme/Widgets#6".into(),
            issue_node: None,
            issue_seq: None,
            issue_title: None,
            title: None,
            source,
            head: head.map(String::from),
            head_at: None,
            at: "2026-01-01T00:00:00Z".into(),
            ended_at: None,
            repo_id: None,
            recheck: false,
            checked_at: None,
        };
        let add = |p: &LoosePr| store.loose_pr_admit(p, false, 10, 200).unwrap();
        assert_eq!(add(&loose(LooseSource::Report, Some("abc1234"))), LooseAdmit::Saved);
        assert_eq!(add(&loose(LooseSource::T3, None)), LooseAdmit::Kept);
        let got = store.loose_pr_get("acme/widgets", 7).unwrap().unwrap();
        assert_eq!((got.source, got.head.as_deref()), (LooseSource::Report, Some("abc1234")));
        let read = "2026-01-01T00:00:00Z";
        assert!(
            !store.loose_pr_end("acme/widgets", 7, "2026-01-02T00:00:00Z", read).unwrap(),
            "a read no later than the row"
        );
        let read = "2026-01-01T00:00:01Z";
        assert!(store.loose_pr_end("acme/widgets", 7, "2026-01-02T00:00:00Z", read).unwrap());
        assert!(!store.loose_pr_end("acme/widgets", 7, "2026-01-03T00:00:00Z", read).unwrap());
        assert_eq!(add(&loose(LooseSource::T3, None)), LooseAdmit::Kept, "an ended row blocks a T3 re-add");
        let ended = store.loose_pr_get("acme/widgets", 7).unwrap().unwrap().ended_at;
        assert_eq!(ended.as_deref(), Some("2026-01-02T00:00:00Z"));
        assert!(!store.loose_pr_prune("acme/widgets", 7, "2026-01-03T00:00:00Z").unwrap(), "a newer end stays");
        assert!(store.loose_pr_recheck("acme/widgets", 7, "2026-01-02T00:00:00Z", "2026-01-02T02:00:00Z").unwrap());
        assert!(store.loose_pr_get("acme/widgets", 7).unwrap().unwrap().recheck);
        store.loose_pr_rechecked("acme/widgets", 7, "2026-01-02T01:00:00Z", "2026-01-02T02:05:00Z").unwrap();
        assert!(store.loose_pr_get("acme/widgets", 7).unwrap().unwrap().recheck, "a newer request stays");
        store.loose_pr_rechecked("acme/widgets", 7, "2026-01-02T02:00:00Z", "2026-01-02T02:05:00Z").unwrap();
        let row = store.loose_pr_get("acme/widgets", 7).unwrap().unwrap();
        assert_eq!((row.recheck, row.checked_at.as_deref()), (false, Some("2026-01-02T02:05:00Z")));
        assert!(store.loose_pr_reopen("acme/widgets", 7, 10, 200).unwrap());
        assert_eq!(store.loose_pr_get("acme/widgets", 7).unwrap().unwrap().ended_at, None);
        assert!(store.loose_pr_end("acme/widgets", 7, "2026-01-04T00:00:00Z", read).unwrap());
        assert!(store.loose_pr_prune("acme/widgets", 7, "2026-01-04T00:00:00Z").unwrap());
        assert!(store.loose_prs().unwrap().is_empty());
    }

    #[test]
    fn a_reopened_loose_pr_needs_room_under_both_caps() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let row = |n: u64, thread: &str| LoosePr {
            repo: "acme/widgets".into(),
            number: n,
            url: format!("https://github.com/acme/widgets/pull/{n}"),
            thread: thread.into(),
            issue: "https://github.com/acme/widgets/issues/6".into(),
            issue_ref: "acme/widgets#6".into(),
            issue_node: None,
            issue_seq: None,
            issue_title: None,
            title: None,
            source: LooseSource::Closes,
            head: None,
            head_at: None,
            at: "2026-01-01T00:00:00Z".into(),
            ended_at: None,
            repo_id: None,
            recheck: false,
            checked_at: None,
        };
        assert_eq!(store.loose_pr_admit(&row(1, "t"), false, 2, 3).unwrap(), LooseAdmit::Saved);
        assert!(store.loose_pr_end("acme/widgets", 1, "2026-01-02T00:00:00Z", "2026-01-01T00:00:01Z").unwrap());
        assert_eq!(store.loose_pr_admit(&row(2, "t"), false, 2, 3).unwrap(), LooseAdmit::Saved);
        assert_eq!(store.loose_pr_admit(&row(3, "t"), false, 2, 3).unwrap(), LooseAdmit::Saved);

        assert!(!store.loose_pr_reopen("acme/widgets", 1, 2, 3).unwrap(), "the thread is full");
        assert!(!store.loose_pr_reopen("acme/widgets", 1, 3, 2).unwrap(), "the board is full");
        assert!(store.loose_pr_reopen("acme/widgets", 1, 3, 3).unwrap());

        let mut original = row(4, "t");
        original.repo_id = Some("original".into());
        assert_eq!(store.loose_pr_admit(&original, false, 4, 4).unwrap(), LooseAdmit::Saved);
        let aliases = ["acme/widgets".to_owned(), "acme/new".to_owned()].into();
        let at = "2026-01-03T00:00:00Z";
        let url = "https://github.com/acme/new/pull/4";
        assert!(store.loose_pr_retire_closing(&original, "original", "acme/new", &aliases).unwrap());
        let parked = store.closing_claims().unwrap().remove(0);
        assert!(!store.loose_pr_end_read("acme/widgets", 4, at, at, Some("replacement")).unwrap());
        assert!(store.closing_claim_release(&parked, "acme/new", url, true, 3, 3).unwrap());
        assert!(store.loose_pr_get("acme/new", 4).unwrap().is_none());
        let waiting = store.closing_claims().unwrap().remove(0);
        assert!(waiting.aliases.is_empty());
        assert!(store.closing_claim_release(&waiting, "acme/new", url, true, 4, 4).unwrap());
        let restored = store.loose_pr_get("acme/new", 4).unwrap().unwrap();
        assert_eq!(restored.url, url);

        assert!(store.loose_pr_retire_closing(&restored, "original", "acme/new", &aliases).unwrap());
        let stale = store.closing_claims().unwrap().remove(0);
        let watcher = Store::open(dir.path()).unwrap();
        assert!(watcher.loose_pr_end_read("acme/new", 4, at, at, Some("original")).unwrap());
        assert!(!store.closing_claim_release(&stale, "acme/new", url, true, 4, 4).unwrap());
        assert!(store.loose_pr_get("acme/new", 4).unwrap().is_none());

        assert_eq!(store.loose_pr_admit(&original, false, 4, 4).unwrap(), LooseAdmit::Saved);
        assert!(store.loose_pr_retire_closing(&original, "original", "acme/new", &aliases).unwrap());
        let claim = store.closing_claims().unwrap().remove(0);
        let mut report = restored;
        report.source = LooseSource::Report;
        report.repo_id = None;
        assert_eq!(watcher.loose_pr_admit(&report, true, 4, 4).unwrap(), LooseAdmit::Saved);
        store
            .pr_seen_put(&PrSeen {
                repo: "acme/new".into(),
                repo_id: Some("original".into()),
                pr: 4,
                ..PrSeen::default()
            })
            .unwrap();
        assert!(store.displayed_pr_seen("acme/widgets", 4).unwrap().is_some());
        assert!(store.closing_claim_release(&claim, "acme/new", url, true, 4, 4).unwrap());
        assert!(store.displayed_pr_seen("acme/widgets", 4).unwrap().is_none());
        assert_eq!(store.loose_pr_get("acme/new", 4).unwrap(), Some(report));
    }

    #[test]
    fn a_pr_seen_row_tracked_again_never_repeats_a_revision() {
        let store = Store::open_memory().unwrap();
        let seen = |state: &str| PrSeen {
            repo: "acme/widgets".into(),
            pr: 7,
            state: state.into(),
            head: "a".repeat(40),
            ..PrSeen::default()
        };
        let rev = |store: &Store| store.pr_seen_get("acme/widgets", 7).unwrap().unwrap().rev;
        store.pr_seen_put(&seen("OPEN")).unwrap();
        store.pr_seen_put(&seen("MERGED")).unwrap();
        let merged = rev(&store);
        store.pr_seen_remove("acme/widgets", 7).unwrap();
        store.pr_seen_put(&seen("OPEN")).unwrap();
        store.pr_seen_put(&seen("MERGED")).unwrap();
        assert!(rev(&store) > merged, "a MERGED row tracked again reused revision {merged}");
    }

    #[test]
    fn pr_seen_revisions_continue_past_rows_saved_before_the_sequence() {
        let store = Store::open_memory().unwrap();
        let old = serde_json::json!({"repo": "acme/widgets", "pr": 7, "state": "OPEN", "head": "a", "queued": false,
                                     "since": "t", "tickets": [], "at": "t", "rev": 41});
        store
            .with(|c| {
                c.execute("INSERT INTO pr_seen (repo, pr, data) VALUES ('acme/widgets', 7, ?1)", [old.to_string()])
            })
            .unwrap();
        let mut next = store.pr_seen_get("acme/widgets", 8).unwrap().unwrap_or_default();
        next.repo = "acme/widgets".into();
        next.pr = 8;
        store.pr_seen_put(&next).unwrap();
        assert_eq!(store.pr_seen_get("acme/widgets", 8).unwrap().unwrap().rev, 42);
    }

    #[test]
    fn merge_fields_keeps_both_sides_changes_and_merges_set_fields() {
        let base = serde_json::json!({"gate": null, "nudges": 0, "unread": ["m1", "m2"], "reported": []});
        let ours = serde_json::json!({"gate": null, "nudges": 1, "unread": ["m2"], "reported": ["stall"]});
        let theirs = serde_json::json!({"gate": "review", "nudges": 0, "unread": ["m1", "m2", "m3"], "reported": []});
        let merged: Value =
            serde_json::from_str(&merge_fields(&base.to_string(), &ours.to_string(), &theirs.to_string()).unwrap())
                .unwrap();
        assert_eq!(
            merged,
            serde_json::json!({"gate": "review", "nudges": 1, "unread": ["m2", "m3"], "reported": ["stall"]})
        );
    }

    #[test]
    fn a_null_field_left_out_on_save_keeps_a_peers_value() {
        let base = serde_json::json!({"closed": false, "gatePr": null, "nudges": 0});
        let ours = serde_json::json!({"closed": false, "nudges": 1});
        let theirs = serde_json::json!({"closed": false, "gatePr": {"repo": "acme/widgets", "number": 7}, "nudges": 0});
        let merged: Value =
            serde_json::from_str(&merge_fields(&base.to_string(), &ours.to_string(), &theirs.to_string()).unwrap())
                .unwrap();
        assert_eq!(
            merged,
            serde_json::json!({"closed": false, "gatePr": {"repo": "acme/widgets", "number": 7}, "nudges": 1})
        );
    }

    #[test]
    fn a_close_merged_with_a_peers_gate_clears_the_gate() {
        let base = serde_json::json!({"closed": false, "gate": null});
        let ours = serde_json::json!({"closed": true, "gate": null, "closedHow": "handoff"});
        let theirs = serde_json::json!({"closed": false, "gate": "review", "gateSince": "t"});
        let merged: Value =
            serde_json::from_str(&merge_fields(&base.to_string(), &ours.to_string(), &theirs.to_string()).unwrap())
                .unwrap();
        assert_eq!(merged, serde_json::json!({"closed": true, "gate": null, "closedHow": "handoff"}));
    }

    #[test]
    fn a_stale_gate_save_after_a_peer_closed_keeps_the_close_clean() {
        let base = serde_json::json!({"closed": false, "gate": null});
        let ours = serde_json::json!({"closed": false, "gate": "review", "gateSince": "t"});
        let theirs = serde_json::json!({"closed": true, "gate": null, "closedHow": "handoff"});
        let merged: Value =
            serde_json::from_str(&merge_fields(&base.to_string(), &ours.to_string(), &theirs.to_string()).unwrap())
                .unwrap();
        assert_eq!(merged, serde_json::json!({"closed": true, "gate": null, "closedHow": "handoff"}));
    }

    #[tokio::test(start_paused = true)]
    async fn recipient_dispatch_respects_an_older_peers_exclusive_outbox_lock() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let target = store.path().with_extension("outbox");
        let older = crate::steps::lock_beside(&target).unwrap();
        let pending = store.lock_dispatch("first");
        tokio::pin!(pending);
        assert!(futures_util::FutureExt::now_or_never(pending.as_mut()).is_none());
        drop(older);
        let first = pending.await.unwrap();
        let second = tokio::time::timeout(std::time::Duration::from_secs(1), store.lock_dispatch("second"))
            .await
            .unwrap()
            .unwrap();
        let older = crate::steps::open_lock_beside(&target).unwrap();
        assert!(matches!(older.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        drop((first, second));
        older.try_lock().unwrap();
    }

    #[test]
    fn a_stale_outbox_ack_leaves_a_retargeted_wake_queued() {
        let store = Store::open_memory().unwrap();
        store.outbox_push("old", "done", "m1", "t").unwrap();
        let stale = store.outbox_all().unwrap();
        store.adopt_links("old", "new", vec![], "t", Default::default()).unwrap();
        assert!(store.outbox_ack("old", &stale).unwrap().is_empty());
        assert_eq!(store.outbox_all().unwrap()[0].to, "new");
    }

    fn stored_worker(store: &Store) -> Link {
        let raw = serde_json::json!({"child": "mcp:old", "parent": "mcp:t", "label": "w", "role": "worker",
            "parentRole": null, "params": {"down": 45, "miss": 2, "stall": 240}, "link": null, "opened": "t",
            "lastUp": "t", "lastSeen": null, "lastNudge": null, "nudges": 0, "escalated": false, "reported": [],
            "gate": null, "gateSince": null, "closed": false, "closedAt": null, "closedHow": null, "unread": [],
            "badRun": null});
        store
            .with(|c| {
                c.execute(
                    "INSERT INTO links (child, parent, closed, data) VALUES ('mcp:old', 'mcp:t', 0, ?1)",
                    [raw.to_string()],
                )
            })
            .unwrap();
        store.link_get("mcp:old").unwrap().unwrap()
    }

    #[test]
    fn a_stale_parent_close_cannot_purge_wakes_queued_after_a_peer_closed() {
        let store = Store::open_memory().unwrap();
        let mut stale = stored_worker(&store);
        let mut peer = store.link_get(&stale.child).unwrap().unwrap();
        peer.closed = true;
        peer.closed_how = Some("handoff".into());
        store.link_save(&peer).unwrap();
        store.outbox_push(&stale.child, "new work", "m1", "t").unwrap();
        stale.closed = true;
        stale.closed_how = Some("closed-by-parent".into());
        assert_eq!(store.close_by_parent(&stale, true).unwrap(), None);
        assert_eq!(store.link_get(&stale.child).unwrap().unwrap(), peer);
        assert_eq!(store.outbox_all().unwrap()[0].handle, "m1");
    }

    #[test]
    fn link_close_queues_the_handoff_for_the_parent_in_the_merged_row() {
        let store = Store::open_memory().unwrap();
        let mut ln = stored_worker(&store);
        let peer = store.link_get(&ln.child).unwrap().unwrap();
        store.adopt_links("mcp:t", "heir", vec![peer], "t", Default::default()).unwrap();
        ln.closed = true;
        ln.closed_how = Some("handoff".into());
        let result = store.link_close(&ln, true, None, "done", "t", |h| h.into()).unwrap();
        let LinkClose::Queued { parent, handle, .. } = result else { panic!("{result:?}") };
        assert_eq!(parent, "heir");
        assert_eq!(store.msg_get(&handle).unwrap().unwrap().to, parent);
        assert_eq!(store.outbox_all().unwrap()[0].to, parent);
    }

    #[test]
    fn a_save_after_the_row_moved_away_does_not_bring_it_back() {
        let store = Store::open_memory().unwrap();
        let mut ln = stored_worker(&store);
        store.with(|c| c.execute("DELETE FROM links WHERE child = 'mcp:old'", [])).unwrap();
        ln.nudges = 1;
        store.link_save(&ln).unwrap();
        assert!(store.link_get("mcp:old").unwrap().is_none());
        ln.closed = true;
        assert_eq!(store.link_close(&ln, true, None, "bye", "t", |_| unreachable!()).unwrap(), LinkClose::Moved);
        assert!(store.outbox_all().unwrap().is_empty(), "a close of a moved link queued its wake");
    }

    #[test]
    fn a_theme_launch_cannot_change_namespace_after_a_peer_dispatch() {
        let store = Store::open_memory().unwrap();
        store.with(|c| c.execute("INSERT INTO theme_launches (request) VALUES ('r'), ('solo')", [])).unwrap();
        store
            .with(|c| c.execute("INSERT INTO ask_launches (request, data) VALUES ('r', '{}'), ('solo', '{}')", []))
            .unwrap();
        assert!(store.begin_theme_dispatch("r", Some("a"), Some("original"), false, true).unwrap());
        assert!(store.begin_theme_dispatch("r", Some("a"), Some("original"), false, false).unwrap());
        assert!(!store.begin_theme_dispatch("r", Some("b"), Some("other"), true, true).unwrap());
        assert_eq!(store.theme_launch_target("r").unwrap(), Some((Some("a".into()), Some("original".into()))));
        assert!(store.begin_theme_dispatch("solo", Some("a"), None, false, true).unwrap());
        assert!(store.begin_theme_dispatch("solo", Some("b"), None, true, true).unwrap());
    }

    #[test]
    fn drop_theme_session_if_unlaunched_keeps_pending_and_recorded_sessions() {
        let store = Store::open_memory().unwrap();
        let row = serde_json::json!({"launch": "req-1", "thread": null, "at": "t", "turns": [], "revisions": []});
        store
            .board_theme_batch("t", |_| {
                Ok::<_, anyhow::Error>(vec![("session".into(), "ts1".into(), Some(row.to_string()))])
            })
            .unwrap()
            .unwrap();
        let launch = AskLaunch {
            client_request_id: "req-1".into(),
            question: "Theme: warmer".into(),
            request: serde_json::json!({}),
            pick: None,
            scratch: None,
        };
        assert!(store.ask_launch_put_if_theme("session", "ts1", &launch, |_| true).unwrap());

        assert!(matches!(
            store.drop_theme_session_if_unlaunched("session", "ts1", "req-1").unwrap(),
            AskLaunchState::Pending
        ));
        assert_eq!(store.board_themes_all().unwrap().len(), 1);

        let ask = serde_json::json!({"question": "Theme: warmer", "thread": "launch:1", "request": "req-1", "at": "t"});
        assert!(store.ask_launch_finish("req-1", "launch:1", &ask, None).unwrap().is_some());
        assert!(matches!(
            store.drop_theme_session_if_unlaunched("session", "ts1", "req-1").unwrap(),
            AskLaunchState::AlreadyRecorded(_, _)
        ));
        assert_eq!(store.board_themes_all().unwrap().len(), 1);

        let row2 = serde_json::json!({"launch": "req-2", "thread": null, "at": "t", "turns": [], "revisions": []});
        store
            .board_theme_batch("t", |_| {
                Ok::<_, anyhow::Error>(vec![("session".into(), "ts2".into(), Some(row2.to_string()))])
            })
            .unwrap()
            .unwrap();
        assert!(matches!(
            store.drop_theme_session_if_unlaunched("session", "ts2", "req-2").unwrap(),
            AskLaunchState::Cancelled
        ));
        assert!(store.board_themes_all().unwrap().iter().all(|r| r.id != "ts2"));
    }

    #[test]
    fn closed_repo_is_optional_for_legacy_links_and_round_trips_on_save() {
        let store = Store::open_memory().unwrap();
        let legacy = serde_json::json!({"child": "mcp:t1", "parent": "board", "label": "widgets#1", "role": "ticket",
            "parentRole": null, "params": {"down": 45, "miss": 2, "stall": 240}, "link": null, "opened": "t0",
            "lastUp": "t1", "lastSeen": null, "lastNudge": null, "nudges": 0, "escalated": false, "reported": [],
            "gate": null, "gateSince": null, "closed": true, "closedAt": "t1", "closedHow": "handoff", "unread": [],
            "badRun": null});
        store
            .with(|c| {
                c.execute(
                    "INSERT INTO links (child, parent, closed, data) VALUES ('mcp:t1', 'board', 1, ?1)",
                    [legacy.to_string()],
                )
            })
            .unwrap();
        let mut ln = store.link_get("mcp:t1").unwrap().unwrap();
        assert_eq!(ln.closed_repo, None);

        ln.closed_repo = Some("fork/widgets".into());
        store.link_save(&ln).unwrap();
        let reloaded = store.link_get("mcp:t1").unwrap().unwrap();
        assert_eq!(reloaded.closed_repo.as_deref(), Some("fork/widgets"));
    }

    #[test]
    fn an_existing_activity_feed_gains_optional_project_and_repo_placement() {
        let store = Store::open_memory().unwrap();
        let handle = store.msg_new("board", "board", "event", "Earlier event", "2026-11-17T12:00:00Z").unwrap();
        {
            let c = store.lock();
            c.execute_batch("ALTER TABLE messages DROP COLUMN project_id; ALTER TABLE messages DROP COLUMN repo")
                .unwrap();
            Store::init_schema(&c).unwrap();
            Store::init_schema(&c).unwrap();
        }
        let rows = store.feed_rows(&["event"], &["board".into()], 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].message.handle, handle);
        assert_eq!(rows[0].message.body, "Earlier event");
        assert!(rows[0].project.is_none() && rows[0].repo.is_none());
    }

    #[test]
    fn activity_migration_requires_evidence_of_past_board_membership() {
        let store = Store::open_memory().unwrap();
        let worker = worker_link();
        let mut ticket = worker_link();
        ticket.child = worker.parent.clone();
        ticket.parent = crate::board::BOARD.into();
        ticket.opened_seq = Some(0);
        store.link_save(&ticket).unwrap();
        store.link_save(&worker).unwrap();
        let add = |from: &str, to: &str, at: &str| store.msg_new(from, to, "note", "Testing", at).unwrap();
        add(&worker.child, &worker.parent, &ticket.opened);
        add(&worker.child, &worker.parent, "2026-11-17T12:00:01Z");
        add(&ticket.child, crate::board::BOARD, "2026-11-17T12:00:02Z");
        add(&worker.child, &worker.parent, "2026-11-17T12:00:03Z");
        add("old-ticket", crate::board::BOARD, &ticket.opened);
        add(crate::wf::WATCHER, crate::board::BOARD, &ticket.opened);
        {
            let c = store.lock();
            c.execute_batch("DROP TRIGGER record_board_note; ALTER TABLE messages DROP COLUMN board_note").unwrap();
            Store::init_schema(&c).unwrap();
            Store::init_schema(&c).unwrap();
        }
        assert_eq!(store.missing_activity(None).unwrap(), [5, 4, 3]);
    }

    fn layout_rows(store: &Store) -> Vec<(String, String, String)> {
        store.board_layouts_all().unwrap().into_iter().map(|r| (r.kind, r.id, r.data)).collect()
    }

    fn put_layout(store: &Store, kind: &str, id: &str, data: &str) {
        store.board_layout_put(kind, id, data, "2026-12-18T00:00:00Z", |_| Ok::<(), ()>(())).unwrap().unwrap();
    }

    fn reopen_before_glance(store: &Store) {
        let c = store.lock();
        c.execute("DELETE FROM meta WHERE key = ?1", [BUILTIN_PRESETS_SEEN]).unwrap();
        Store::init_schema(&c).unwrap();
        Store::init_schema(&c).unwrap();
    }

    #[test]
    fn a_custom_preset_saved_under_a_built_in_id_moves_with_the_buckets_that_follow_it() {
        let store = Store::open_memory().unwrap();
        put_layout(&store, "preset", "glance", r#"{"version":1,"name":"Mine","layout":{}}"#);
        put_layout(&store, "bucket", "phone", r#"{"version":1,"preset":"preset-glance"}"#);
        put_layout(&store, "bucket", "desktop", r#"{"version":1,"preset":"glance"}"#);
        put_layout(&store, "bucket", "tablet", r#"{"version":1,"preset":"split-triage"}"#);
        reopen_before_glance(&store);
        let rows = layout_rows(&store);
        let row = |kind: &str, id: &str| rows.iter().find(|r| r.0 == kind && r.1 == id).map(|r| r.2.clone());
        assert_eq!(row("preset", "glance"), None);
        assert!(row("preset", "preset-glance-2").unwrap().contains("Mine"));
        assert!(row("bucket", "desktop").unwrap().contains(r#""preset":"preset-glance-2""#));
        assert!(row("bucket", "phone").unwrap().contains(r#""preset":"preset-glance""#));
        assert!(row("bucket", "tablet").unwrap().contains(r#""preset":"split-triage""#));
    }

    #[test]
    fn a_bucket_left_on_a_deleted_preset_with_a_new_built_in_id_keeps_stacked_dispatch_and_later_picks_stay() {
        let store = Store::open_memory().unwrap();
        put_layout(&store, "bucket", "desktop", r#"{"version":1,"preset":"glance","layout":{"grid":1}}"#);
        reopen_before_glance(&store);
        let desktop = || layout_rows(&store).into_iter().find(|r| r.1 == "desktop").unwrap().2;
        assert!(desktop().contains(r#""preset":"stacked-dispatch""#));
        assert!(desktop().contains(r#""grid":1"#));
        put_layout(&store, "bucket", "desktop", r#"{"version":1,"preset":"glance"}"#);
        Store::init_schema(&store.lock()).unwrap();
        assert!(desktop().contains(r#""preset":"glance""#));
    }

    #[test]
    fn a_custom_preset_an_older_build_saved_under_a_built_in_id_is_moved_on_every_open() {
        let store = Store::open_memory().unwrap();
        put_layout(&store, "preset", "glance", r#"{"version":1,"name":"Mine","layout":{}}"#);
        put_layout(&store, "bucket", "desktop", r#"{"version":1,"preset":"glance"}"#);
        Store::init_schema(&store.lock()).unwrap();
        let rows = layout_rows(&store);
        assert!(rows.iter().any(|r| r.0 == "preset" && r.1 == "preset-glance" && r.2.contains("Mine")));
        assert!(rows.iter().any(|r| r.1 == "desktop" && r.2.contains(r#""preset":"preset-glance""#)));
        assert!(!rows.iter().any(|r| r.0 == "preset" && r.1 == "glance"));
    }

    #[test]
    fn a_bucket_a_moved_preset_does_not_fit_keeps_the_built_in_it_picked() {
        let store = Store::open_memory().unwrap();
        put_layout(&store, "bucket", "desktop", r#"{"version":1,"preset":"glance"}"#);
        put_layout(&store, "preset", "glance", r#"{"version":1,"name":"Mine","bucket":"tablet","layout":{}}"#);
        put_layout(&store, "bucket", "tablet", r#"{"version":1,"preset":"glance"}"#);
        Store::init_schema(&store.lock()).unwrap();
        let rows = layout_rows(&store);
        let row = |kind: &str, id: &str| rows.iter().find(|r| r.0 == kind && r.1 == id).map(|r| r.2.clone());
        assert!(row("preset", "preset-glance").unwrap().contains("Mine"));
        assert!(row("bucket", "tablet").unwrap().contains(r#""preset":"preset-glance""#));
        assert!(row("bucket", "desktop").unwrap().contains(r#""preset":"glance""#));

        put_layout(&store, "preset", "glance", r#"{"version":1,"name":"Again","bucket":"tablet","layout":{}}"#);
        put_layout(&store, "bucket", "tablet", r#"{"version":1,"preset":"glance"}"#);
        reopen_before_glance(&store);
        let rows = layout_rows(&store);
        let row = |kind: &str, id: &str| rows.iter().find(|r| r.0 == kind && r.1 == id).map(|r| r.2.clone());
        assert!(row("preset", "preset-glance-2").unwrap().contains("Again"));
        assert!(row("bucket", "tablet").unwrap().contains(r#""preset":"preset-glance-2""#));
        assert!(row("bucket", "desktop").unwrap().contains(r#""preset":"stacked-dispatch""#));
    }

    #[test]
    fn activity_migration_checks_the_original_parent_before_adoption() {
        let store = Store::open_memory().unwrap();
        let worker = worker_link();
        let mut ticket = worker_link();
        ticket.child = worker.parent.clone();
        ticket.parent = crate::board::BOARD.into();
        ticket.opened_seq = Some(0);
        store.link_save(&ticket).unwrap();
        store.link_save(&worker).unwrap();
        let note = |to, at| store.msg_new(&worker.child, to, "note", "Testing", at).unwrap();
        store.msg_new(&ticket.child, &ticket.parent, "gate", "Preparing", &ticket.opened).unwrap();
        note(&worker.parent, "2026-11-17T12:00:01Z");
        let mut adopter = worker_link();
        adopter.parent = crate::board::BOARD.into();
        adopter.child = "next".into();
        adopter.opened_seq = Some(0);
        adopter.opened = "2026-11-17T12:00:02Z".into();
        store.link_save(&adopter).unwrap();
        store.msg_new(&adopter.child, &adopter.parent, "gate", "Waiting", &adopter.opened).unwrap();
        let adopt = |from: &str, to: &str| {
            let link = store.link_get(&worker.child).unwrap().unwrap();
            store.adopt_links(from, to, vec![link], &adopter.opened, Default::default()).unwrap();
        };
        adopt(&worker.parent, "standalone");
        note("standalone", "2026-11-17T12:00:03Z");
        adopt("standalone", &adopter.child);
        note(&adopter.child, "2026-11-17T12:00:04Z");
        assert_eq!(store.missing_activity(None).unwrap(), [5, 2]);
        assert_eq!(migrate_activity(&store), [5, 2]);
    }

    fn move_activity_ticket(store: &Store, old: &str, new: &str, at: &str) {
        let pick = PickRecord {
            pool: "test".into(),
            instance_id: "other".into(),
            model: "test".into(),
            strategy: "test".into(),
            reason: "transfer".into(),
            skipped: Value::Null,
            at: at.into(),
            handle: None,
            thread: None,
            moved_from: None,
            tags: None,
            effort: None,
        };
        let seq = store.pick_add(&pick, &BTreeMap::new()).unwrap();
        store
            .rebind(&Rebind {
                old,
                new,
                link: None,
                board: crate::board::BOARD,
                card: None,
                pick: seq,
                summary: "moved ticket",
                at,
            })
            .unwrap();
    }

    #[test]
    fn a_moved_link_replaces_the_destinations_task_threshold_and_leaves_none_behind() {
        let store = Store::open_memory().unwrap();
        let mut source = worker_link();
        source.child = "source".into();
        source.binding = 1;
        store.link_save(&source).unwrap();
        store.meta_set(&task_binding_key("fork"), "3").unwrap();
        store.outbox_push_routed("source", Some(Stamp { binding: 1, epoch: 0 }), "held", "m1", "t", false).unwrap();
        move_activity_ticket(&store, "source", "fork", "2026-11-17T12:00:05Z");
        store.outbox_push_routed("fork", Some(Stamp { binding: 1, epoch: 0 }), "fresh", "m2", "t", false).unwrap();
        assert!(store.outbox_stale_ids_to("fork").unwrap().is_empty());
        assert_eq!(store.outbox_all().unwrap().len(), 2);
        store.outbox_push_routed("source", Some(Stamp { binding: 1, epoch: 0 }), "rejoined", "m3", "t", false).unwrap();
        assert!(store.outbox_stale_ids_to("source").unwrap().is_empty());
    }

    #[test]
    fn a_late_wake_for_the_destinations_closed_link_is_stale_after_a_move() {
        let store = Store::open_memory().unwrap();
        let mut gone = worker_link();
        gone.child = "fork".into();
        gone.binding = 2;
        gone.epoch = 7;
        gone.closed = true;
        store.link_save(&gone).unwrap();
        let mut source = worker_link();
        source.child = "source".into();
        source.binding = 2;
        source.epoch = 9;
        store.link_save(&source).unwrap();
        move_activity_ticket(&store, "source", "fork", "2026-11-17T12:00:05Z");
        store.outbox_push_routed("fork", Some(gone.stamp()), "late", "m1", "t", false).unwrap();
        store.outbox_push_routed("fork", Some(source.stamp()), "fresh", "m2", "t", false).unwrap();
        let stale = store.outbox_stale_ids_to("fork").unwrap();
        let handles: Vec<String> =
            store.outbox_all().unwrap().into_iter().filter(|i| stale.contains(&i.id)).map(|i| i.handle).collect();
        assert_eq!(handles, ["m1"]);
    }

    #[test]
    fn a_link_that_lost_its_epoch_to_an_older_build_keeps_its_queued_wakes_when_it_gets_a_new_one() {
        let store = Store::open_memory().unwrap();
        let worker = worker_link();
        store.link_save(&worker).unwrap();
        store
            .outbox_push_routed(&worker.child, Some(Stamp { binding: 0, epoch: 5 }), "held", "m1", "t", false)
            .unwrap();
        let Bind::Saved(rejoined) =
            store.link_bind(&worker.child, false, |_| Bind::Saved(Link { binding: 1, ..worker.clone() })).unwrap()
        else {
            panic!("not saved")
        };
        assert_ne!(rejoined.epoch, 0);
        assert!(store.outbox_stale_ids_to(&worker.child).unwrap().is_empty());
    }

    fn card_with_a_stale_and_a_fresh_question(store: &Store) -> (i64, String, String) {
        let mut source = worker_link();
        source.child = "source".into();
        source.binding = 2;
        store.link_save(&source).unwrap();
        store.meta_set(&task_binding_key("source"), "2").unwrap();
        let item = WaitingItem { id: "a1".into(), text: "gate".into(), from: None, link: None, at: "t".into() };
        store.waiting_insert("board", &item, Some(&serde_json::json!({"kind": "gate"}))).unwrap();
        let seq = store.waiting_data("board", false).unwrap()[0].3;
        let ask = |id: &str, binding: i64| {
            let tell =
                Tell { from: "board", to: "source", stamp: Some(Stamp { binding, epoch: 0 }), kind: "reply", body: id };
            let push = |asked: &mut Vec<Value>| {
                asked.push(serde_json::json!({"id": id, "text": id}));
                Ok(())
            };
            store.waiting_ask_telling("board", seq, push, tell, "t", |h| h.to_string()).unwrap().unwrap()
        };
        (seq, ask("stale", 1), ask("fresh", 2))
    }

    fn asked_ids(store: &Store, seq: i64) -> Vec<String> {
        let raw: String = store
            .with(|c| {
                c.query_row("SELECT json_extract(data, '$.asked') FROM waiting WHERE seq = ?1", [seq], |r| r.get(0))
            })
            .unwrap();
        let asked: Vec<Value> = serde_json::from_str(&raw).unwrap();
        asked.iter().map(|a| a["id"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn a_move_that_drops_a_stale_discuss_wake_remembers_it_and_takes_its_question_off_the_card() {
        let store = Store::open_memory().unwrap();
        let (seq, stale, fresh) = card_with_a_stale_and_a_fresh_question(&store);
        move_activity_ticket(&store, "source", "fork", "2026-11-17T12:00:05Z");
        assert!(store.outbox_was_dropped(&stale).unwrap());
        assert!(!store.outbox_was_dropped(&fresh).unwrap());
        let left: Vec<(String, String)> = store.outbox_all().unwrap().into_iter().map(|i| (i.to, i.handle)).collect();
        assert_eq!(left, [("fork".to_string(), fresh)]);
        assert_eq!(asked_ids(&store, seq), ["fresh"]);
    }

    #[test]
    fn adoption_that_drops_a_stale_discuss_wake_remembers_it_and_takes_its_question_off_the_card() {
        let store = Store::open_memory().unwrap();
        let (seq, stale, fresh) = card_with_a_stale_and_a_fresh_question(&store);
        store.adopt_links("source", "heir", Vec::new(), "2026-11-17T12:00:05Z", Default::default()).unwrap();
        assert!(store.outbox_was_dropped(&stale).unwrap());
        assert!(!store.outbox_was_dropped(&fresh).unwrap());
        let left: Vec<(String, String)> = store.outbox_all().unwrap().into_iter().map(|i| (i.to, i.handle)).collect();
        assert_eq!(left, [("heir".to_string(), fresh)]);
        assert_eq!(asked_ids(&store, seq), ["fresh"]);
    }

    #[test]
    fn board_adoption_records_the_wakes_it_deletes_and_still_posts_the_handoff() {
        let store = Store::open_memory().unwrap();
        let (seq, stale, fresh) = card_with_a_stale_and_a_fresh_question(&store);
        let handoff = store.msg_new("worker", "source", "handoff", "done", "t").unwrap();
        store
            .outbox_push("source", &format!("[inspan handoff from=worker msg={handoff}]\ndone"), &handoff, "t")
            .unwrap();
        let closing = store
            .adopt_links("source", crate::board::BOARD, Vec::new(), "2026-11-17T12:00:05Z", Default::default())
            .unwrap();
        assert_eq!(closing, std::slice::from_ref(&handoff));
        assert!(store.outbox_all().unwrap().is_empty());
        assert!(store.outbox_was_dropped(&stale).unwrap());
        assert!(store.outbox_was_dropped(&fresh).unwrap());
        assert!(!store.outbox_was_dropped(&handoff).unwrap());
        assert!(asked_ids(&store, seq).is_empty());
        let posted: i64 = store
            .with(|c| {
                c.query_row(
                    "SELECT count(*) FROM messages WHERE to_id = 'board' AND kind = 'event' AND body = 'done'",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(posted, 1);
    }

    fn ask_jira(store: &Store, ln: &Link) -> JiraRequest {
        let ask = JiraAsk {
            kind: JiraKind::Read,
            site: "https://jira.example.test",
            key: "PROJ-7",
            url: "https://jira.example.test/browse/PROJ-7",
            thread: &ln.child,
            binding: ln.binding,
            epoch: ln.epoch,
            at: "t",
            sent_at: 0,
            answered_after: 0,
            shape: 0,
        };
        let JiraOpened::New(req) = store.jira_request_open(&ask, 16).unwrap() else { panic!("no new request") };
        let wake = OutboxItem {
            id: 0,
            to: ln.child.clone(),
            text: "read PROJ-7".into(),
            handle: "m9".into(),
            queued: "t".into(),
            allow_closed: false,
            target_binding: None,
            target_map: None,
            client_request_id: None,
            map_terminal_seq: None,
            map_decision_meta: None,
        };
        assert!(store.jira_request_queue(&req.id, None, &wake, 1).unwrap());
        req
    }

    #[test]
    fn a_moved_link_takes_its_jira_request_along_with_the_wake() {
        let store = Store::open_memory().unwrap();
        let mut source = worker_link();
        source.child = "source".into();
        source.epoch = 9;
        store.link_save(&source).unwrap();
        let req = ask_jira(&store, &source);
        move_activity_ticket(&store, "source", "fork", "2026-11-17T12:00:05Z");
        assert_eq!(store.jira_request_get(&req.id).unwrap().unwrap().thread, "fork");
        let wakes: Vec<(String, String)> = store.outbox_all().unwrap().into_iter().map(|i| (i.to, i.handle)).collect();
        assert_eq!(wakes, [("fork".to_string(), "m9".to_string())]);
    }

    #[test]
    fn adoption_cancels_a_jira_request_and_its_wake_instead_of_handing_the_wake_to_the_heir() {
        let store = Store::open_memory().unwrap();
        let mut source = worker_link();
        source.child = "source".into();
        store.link_save(&source).unwrap();
        let req = ask_jira(&store, &source);
        store.adopt_links("source", "heir", Vec::new(), "t", Default::default()).unwrap();
        assert!(store.jira_request_get(&req.id).unwrap().is_none());
        assert!(store.outbox_all().unwrap().is_empty());
    }

    #[test]
    fn a_dropped_wake_is_remembered_and_takes_its_question_off_the_card() {
        let store = Store::open_memory().unwrap();
        let item = WaitingItem { id: "a1".into(), text: "gate".into(), from: None, link: None, at: "t".into() };
        store.waiting_insert("board", &item, Some(&serde_json::json!({"kind": "gate"}))).unwrap();
        let seq = store.waiting_data("board", false).unwrap()[0].3;
        let tell = Tell { from: "board", to: "mcp:t1", stamp: None, kind: "reply", body: "why?" };
        let push = |asked: &mut Vec<Value>| {
            asked.push(serde_json::json!({"id": "a1", "text": "why?"}));
            Ok(())
        };
        let handle = store.waiting_ask_telling("board", seq, push, tell, "t", |h| h.to_string()).unwrap().unwrap();
        assert!(!store.outbox_was_dropped(&handle).unwrap());
        assert!(store.outbox_note_dropped(std::slice::from_ref(&handle), 1_000, 60_000).unwrap());
        assert!(store.outbox_was_dropped(&handle).unwrap());
        let asked: Option<String> = store
            .with(|c| {
                c.query_row("SELECT json_extract(data, '$.asked') FROM waiting WHERE seq = ?1", [seq], |r| r.get(0))
            })
            .unwrap();
        assert_eq!(asked.as_deref(), Some("[]"));
        store.outbox_note_dropped(&[], 1_000 + 60_001, 60_000).unwrap();
        assert!(!store.outbox_was_dropped(&handle).unwrap());
    }

    fn migrate_activity(store: &Store) -> Vec<i64> {
        {
            let c = store.lock();
            c.execute_batch("DROP TRIGGER record_board_note; ALTER TABLE messages DROP COLUMN board_note").unwrap();
            Store::init_schema(&c).unwrap();
        }
        store.missing_activity(None).unwrap()
    }

    #[test]
    fn activity_migration_does_not_copy_a_forks_board_membership_to_its_source() {
        let store = Store::open_memory().unwrap();
        let worker = worker_link();
        let at = &worker.opened;
        let mut source = worker_link();
        source.child = worker.parent.clone();
        source.parent = "standalone".into();
        source.binding = 1;
        store.link_save(&source).unwrap();
        store.link_bind(&worker.child, false, |_| Bind::Saved(Link { binding: 1, ..worker.clone() })).unwrap();
        store.msg_new(&worker.child, &source.child, "note", "Private work", at).unwrap();
        source.closed = true;
        store.link_save(&source).unwrap();
        move_activity_ticket(&store, &source.child, "new-ticket", "2026-11-17T12:00:05Z");
        let mut new = worker_link();
        new.child = "new-ticket".into();
        new.parent = crate::board::BOARD.into();
        new.binding = 1;
        store.link_bind("new-ticket", false, |_| Bind::Saved(new)).unwrap();
        let moved = store.link_get(&worker.child).unwrap().unwrap();
        assert_eq!(moved.parent_binding, Some(1));
        assert_eq!(moved.parent, "new-ticket");
        assert!(migrate_activity(&store).is_empty());
    }

    #[test]
    fn activity_migration_rejects_a_report_from_before_the_parent_left_the_board() {
        for fork_joins in [false, true] {
            let store = Store::open_memory().unwrap();
            let worker = worker_link();
            let mut ticket = worker_link();
            ticket.child = worker.parent.clone();
            ticket.parent = crate::board::BOARD.into();
            ticket.binding = 1;
            store.link_bind(&ticket.child, false, |_| Bind::Saved(ticket.clone())).unwrap();
            let at = "2026-11-17T12:00:01Z";
            store.msg_new(&ticket.child, &ticket.parent, "report", "On board", at).unwrap();
            ticket.parent = "standalone".into();
            ticket.last_up = "2026-11-17T11:59:59Z".into();
            ticket.binding += 1;
            store.link_bind(&ticket.child, false, |_| Bind::Saved(ticket.clone())).unwrap();
            store.link_bind(&worker.child, false, |_| Bind::Saved(Link { binding: 1, ..worker.clone() })).unwrap();
            store.msg_new(&worker.child, &ticket.child, "note", "Private work", at).unwrap();
            move_activity_ticket(&store, &ticket.child, "fork", "2026-11-17T12:00:05Z");
            if fork_joins {
                store
                    .link_bind("fork", false, |current| {
                        let mut fork = current.unwrap();
                        fork.parent = crate::board::BOARD.into();
                        fork.binding += 1;
                        Bind::Saved(fork)
                    })
                    .unwrap();
            }
            assert!(migrate_activity(&store).is_empty(), "fork joins board: {fork_joins}");
        }
    }

    #[test]
    fn activity_migration_respects_the_join_sequence_carried_by_a_move() {
        let store = Store::open_memory().unwrap();
        let worker = worker_link();
        let board = crate::board::BOARD;
        let at = &worker.opened;
        let ticket = Link { child: worker.parent.clone(), parent: board.into(), ..worker_link() };
        store.link_save(&ticket).unwrap();
        store.link_save(&worker).unwrap();
        store.msg_new(&ticket.child, board, "report", "Before adoption", at).unwrap();
        store.adopt_links(board, "standalone", vec![ticket.clone()], at, Default::default()).unwrap();
        store.msg_new(&worker.child, &ticket.child, "note", "Outside the board", at).unwrap();
        store
            .link_bind(&ticket.child, false, |old| {
                assert_eq!(old.unwrap().binding, 0);
                Bind::Saved(Link { binding: 1, ..ticket.clone() })
            })
            .unwrap();
        store.msg_new(&ticket.child, board, "report", "Back on board", at).unwrap();
        store.msg_new(&worker.child, &ticket.child, "note", "Board work", at).unwrap();
        move_activity_ticket(&store, &ticket.child, "fork", at);
        assert_eq!(store.link_get("fork").unwrap().unwrap().opened_seq, Some(1));
        assert_eq!(migrate_activity(&store), [4]);
    }

    #[test]
    fn activity_migration_follows_an_independently_moved_worker() {
        for move_parent in [false, true] {
            let store = Store::open_memory().unwrap();
            let worker = worker_link();
            let at = &worker.opened;
            let ticket =
                Link { child: worker.parent.clone(), parent: crate::board::BOARD.into(), binding: 1, ..worker_link() };
            store.link_bind(&ticket.child, false, |_| Bind::Saved(ticket.clone())).unwrap();
            store.link_bind(&worker.child, false, |_| Bind::Saved(Link { binding: 1, ..worker.clone() })).unwrap();
            store.msg_new(&ticket.child, &ticket.parent, "report", "On board", at).unwrap();
            store.msg_new(&worker.child, &ticket.child, "note", "Running tests", at).unwrap();
            move_activity_ticket(&store, &worker.child, "worker-2", at);
            store.msg_new("worker-2", &ticket.child, "note", "Reviewing results", at).unwrap();
            move_activity_ticket(&store, "worker-2", "worker-3", at);
            if move_parent {
                move_activity_ticket(&store, &ticket.child, "next-ticket", at);
            }
            assert_eq!(migrate_activity(&store), [4, 2]);
            store
                .link_bind("worker-3", false, |_| {
                    Bind::Saved(Link {
                        child: "worker-3".into(),
                        parent: "unrelated".into(),
                        binding: 2,
                        ..worker_link()
                    })
                })
                .unwrap();
            store.msg_new("worker-3", "unrelated", "note", "Private work", at).unwrap();
            let mut last = store.link_get("worker-3").unwrap().unwrap();
            last.closed = true;
            store.link_save(&last).unwrap();
            assert_eq!(migrate_activity(&store), [4, 2]);
        }
    }

    #[test]
    fn activity_migration_captures_old_peer_writes_at_insert_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let peer = Connection::open(store.path()).unwrap();
        let worker = worker_link();
        store.link_save(&worker).unwrap();
        let send = |from: &str, to: &str| {
            peer.execute(
                "INSERT INTO messages (from_id, to_id, kind, body, at) VALUES (?1, ?2, 'note', 'Testing', ?3)",
                params![from, to, worker.opened],
            )
            .unwrap();
        };
        send(&worker.child, &worker.parent);
        let ticket = Link { child: worker.parent.clone(), parent: crate::board::BOARD.into(), ..worker_link() };
        store.link_save(&ticket).unwrap();
        send(&worker.child, &worker.parent);
        send(&ticket.child, &ticket.parent);
        send(crate::wf::WATCHER, &ticket.parent);
        assert_eq!(store.activity_since(0).unwrap(), [3, 2]);
        move_activity_ticket(&store, &ticket.child, "next", &worker.opened);
        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        assert_eq!(reopened.missing_activity(None).unwrap(), [3, 2]);
    }

    #[test]
    fn activity_migration_uses_each_original_ticket_across_moves_and_rejoins() {
        let store = Store::open_memory().unwrap();
        let worker = worker_link();
        let at = "2026-11-17T12:00:01Z";
        let board = crate::board::BOARD;
        let mut ticket = worker_link();
        ticket.child = worker.parent.clone();
        ticket.parent = board.into();
        ticket.binding = 1;
        store.link_bind(&ticket.child, false, |_| Bind::Saved(ticket.clone())).unwrap();
        store.msg_new(&ticket.child, board, "report", "On board", at).unwrap();
        for closed in [false, true] {
            let child = Link { child: format!("worker-{closed}"), binding: 1, closed, ..worker.clone() };
            store.link_bind(&child.child, false, |_| Bind::Saved(child.clone())).unwrap();
            store.msg_new(&child.child, &ticket.child, "note", "Running tests", at).unwrap();
        }
        move_activity_ticket(&store, &ticket.child, "second", "2026-11-17T12:00:05Z");
        let at = "2026-11-17T12:00:06Z";
        store.msg_new("second", board, "report", "Still on board", at).unwrap();
        store.msg_new("worker-false", "second", "note", "Reviewing tests", at).unwrap();
        move_activity_ticket(&store, "second", "third", "2026-11-17T12:00:07Z");
        assert!(store.link_get(&ticket.child).unwrap().is_none());
        assert!(store.link_get("second").unwrap().is_none());
        assert_eq!(migrate_activity(&store), [6, 3, 2]);
        let rejoin = |parent: &str| {
            store
                .link_bind("third", false, |link| {
                    let mut link = link.unwrap();
                    link.binding += 1;
                    link.parent = parent.into();
                    Bind::Saved(link)
                })
                .unwrap();
        };
        rejoin("other");
        store.msg_new("third", "other", "note", "Off board", at).unwrap();
        rejoin(board);
        assert_eq!(store.link_get("third").unwrap().unwrap().opened_seq, Some(8));
        assert_eq!(store.missing_activity(None).unwrap(), [6, 3, 2]);
        assert!(migrate_activity(&store).is_empty(), "a pre-upgrade rejoin erased the old membership interval");
    }

    #[test]
    fn activity_alias_rollbacks_advance_order_even_when_the_answer_is_cached() {
        let store = Store::open_memory().unwrap();
        let mut ticket = worker_link();
        ticket.parent = crate::board::BOARD.into();
        store.link_save(&ticket).unwrap();
        let note = |body| store.msg_new(&ticket.child, &ticket.parent, "note", body, &ticket.opened).unwrap();
        let (a, b, c) = (note("Testing"), note("Reviewing"), note("Building"));
        let put = |handle, model, seq| {
            store.activity_label_put(handle, model, None, model, Some(("alias", seq)), &ticket.opened).unwrap()
        };
        assert_eq!(put(&a, "v1", 1), ActivityWrite::Saved);
        assert_eq!(put(&b, "v2", 2), ActivityWrite::AliasChanged);
        assert_eq!(put(&a, "v1", 4), ActivityWrite::AliasChanged);
        assert_eq!(put(&c, "v2", 3), ActivityWrite::AliasChanged);
        assert_eq!(store.activity_alias("alias").unwrap().as_deref(), Some("v1"));
    }

    #[test]
    fn activity_labels_follow_each_note_and_reject_pruned_handles() {
        let store = Store::open_memory().unwrap();
        let mut link = worker_link();
        link.child = "t1".into();
        link.parent = crate::board::BOARD.into();
        link.role = "ticket".into();
        link.label = "widgets#1".into();
        link.opened_seq = Some(0);
        link.opened = "2026-12-17T00:00:00Z".into();
        store.link_save(&link).unwrap();

        let h1 =
            store.msg_new("t1", crate::board::BOARD, "note", "Implementing parser", "2026-12-17T00:01:00Z").unwrap();
        assert!(
            store
                .activity_label_put(
                    &h1,
                    "typesafe|jev-1.16.0||activity-v1",
                    Some("implementation"),
                    "jev-1.16.0",
                    None,
                    "2026-12-17T00:01:01Z",
                )
                .unwrap()
                == ActivityWrite::Saved
        );
        assert!(store.activity_label_has(&h1, "typesafe|jev-1.16.0||activity-v1").unwrap());

        let h2 = store.msg_new("t1", crate::board::BOARD, "note", "Running tests", "2026-12-17T00:02:00Z").unwrap();
        assert!(
            store
                .activity_label_put(
                    &h1,
                    "typesafe|jev-1.17.0||activity-v1",
                    Some("implementation"),
                    "jev-1.17.0",
                    None,
                    "2026-12-17T00:02:01Z",
                )
                .unwrap()
                == ActivityWrite::Saved
        );
        assert!(
            store
                .activity_label_put(
                    &h2,
                    "typesafe|jev-1.16.0||activity-v1",
                    Some("testing"),
                    "jev-1.16.0",
                    None,
                    "2026-12-17T00:02:02Z",
                )
                .unwrap()
                == ActivityWrite::Saved
        );

        // Insert unclassified events past KEEP_MESSAGES so seq % 100 prunes h1 and h2 along with their labels.
        store
            .with(|c| {
                for i in 0..(KEEP_MESSAGES + 100) {
                    Store::msg_insert(
                        c,
                        "other",
                        crate::board::BOARD,
                        "event",
                        "tick",
                        &format!("2026-12-17T01:00:{:02}Z", i % 60),
                    )?;
                }
                Ok(())
            })
            .unwrap();

        assert!(!store.activity_label_has(&h1, "typesafe|jev-1.16.0||activity-v1").unwrap());
        assert!(!store.activity_label_has(&h2, "typesafe|jev-1.16.0||activity-v1").unwrap());
        // Late insert for a pruned handle must be rejected.
        assert!(
            store
                .activity_label_put(
                    &h2,
                    "typesafe|jev-1.16.0||activity-v1",
                    Some("testing"),
                    "jev-1.16.0",
                    None,
                    "2026-12-17T02:00:00Z",
                )
                .unwrap()
                == ActivityWrite::Stale
        );

        // If activity_labels cleanup fails on a seq % 100 boundary, msg_new must still succeed.
        store.with(|c| c.execute("DROP TABLE activity_labels", [])).unwrap();
        for i in 0..100 {
            store
                .msg_new(
                    "t1",
                    crate::board::BOARD,
                    "note",
                    "ordinary send",
                    &format!("2026-12-17T03:00:{:02}Z", i % 60),
                )
                .unwrap();
        }
    }

    #[test]
    fn message_pruning_retains_full_body_for_queued_outbox_handle() {
        let store = Store::open_memory().unwrap();
        let full_body = "Flow run run-1 finished for Jira map PROJ-1: every approved child has an outcome.\n\
                         - PROJ-2: delivered in Jira (Done) - https://jira.acme.example/jira/browse/PROJ-2";
        let queued_handle =
            store.msg_new(crate::board::BOARD, "t-watcher", "reply", full_body, "2026-12-18T00:00:00Z").unwrap();
        let unqueued_handle =
            store.msg_new(crate::board::BOARD, "t-watcher", "note", "ephemeral", "2026-12-18T00:00:01Z").unwrap();
        store.outbox_push("t-watcher", "capped wake text", &queued_handle, "2026-12-18T00:00:00Z").unwrap();

        store
            .with(|c| {
                for i in 0..(KEEP_MESSAGES + PRUNE_INTERVAL) {
                    Store::msg_insert(
                        c,
                        "other",
                        crate::board::BOARD,
                        "event",
                        "tick",
                        &format!("2026-12-18T01:00:{:02}Z", i % 60),
                    )?;
                }
                Ok(())
            })
            .unwrap();

        assert_eq!(
            store.msg_get(&queued_handle).unwrap().map(|m| m.body),
            Some(full_body.to_string()),
            "queued outbox wake must keep its full message body across pruning"
        );
        assert!(store.msg_get(&unqueued_handle).unwrap().is_none(), "unrelated old message should prune normally");

        // Once the outbox entry is delivered/acknowledged, a subsequent prune reclaims the old message.
        let items = store.outbox_all().unwrap();
        store.outbox_ack("t-watcher", &items).unwrap();
        store
            .with(|c| {
                for i in 0..PRUNE_INTERVAL {
                    Store::msg_insert(
                        c,
                        "other",
                        crate::board::BOARD,
                        "event",
                        "tick",
                        &format!("2026-12-18T02:00:{:02}Z", i % 60),
                    )?;
                }
                Ok(())
            })
            .unwrap();
        assert!(store.msg_get(&queued_handle).unwrap().is_none(), "delivered message should prune once outbox clears");
    }

    #[test]
    fn a_saved_graph_whose_map_root_read_was_stale_guards_no_launch() {
        use serde_json::json;
        let store = Store::open_memory().unwrap();
        let run = json!({
            "target": {"kind": "map", "site": "acme.atlassian.net", "key": "PROJ-1"},
            "members": [],
            "jira": [],
            "slots": 1,
            "state": "active",
            "startedAt": "2026-12-17T00:00:00Z",
            "updatedAt": "2026-12-17T00:00:00Z"
        });
        let seq = store.flow_run_add(&run.to_string()).unwrap();
        let guard = MapLaunchGuard {
            run_seq: seq,
            control_epoch: 0,
            child_site: "acme.atlassian.net".into(),
            child_key: "PROJ-2".into(),
            intent_launch_id: "lid-1".into(),
            refresh_generation: Some(5),
            cloud_checked: true,
        };
        let usable = |root: &str| {
            let saved = json!({"controlEpoch": 0, "generation": 5, "graph": {"graph": {"read": {"verdict": root}}}});
            store.map_refresh_edit_checked(seq, |_, _| Ok(Some(Some(saved.to_string())))).unwrap();
            let mut conn = store.lock();
            let tx = conn.transaction().unwrap();
            Store::check_map_refresh_usable_in_tx(&tx, &guard, true, true).unwrap()
        };
        assert_eq!(usable("complete"), None);
        assert!(usable("stale").is_some(), "a stale read of the map root must not guard a launch");
    }

    #[test]
    fn map_run_store_guards_enforce_canonical_match_target_freeze_stage_and_generation() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store.db")).unwrap();
        let site = "jira.acme.example/jira";
        let url = format!("https://{site}/browse/PROJ-2");
        let run = json!({
            "target": {"kind": "map", "site": site, "key": "PROJ-1"},
            "members": [],
            "jira": [{"site": site, "key": "PROJ-2", "url": url}],
            "slots": 1,
            "state": "active",
            "controlEpoch": 0,
            "ticketEpoch": 0,
            "startedAt": "2026-12-17T00:00:00Z",
            "updatedAt": "2026-12-17T00:00:00Z",
        });
        let seq = store.flow_run_add(&run.to_string()).unwrap();

        // S13: An existing board pending row with flattened $.issue under a different label blocks reservation.
        let other = Pending {
            parent: crate::board::BOARD.into(),
            label: "PROJ-2 (external)".into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:00:00Z".into(),
            reported: false,
            thread: None,
            link: None,
            project: None,
            identity: Identity { issue: Some(url.clone()), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch::default(),
            launch_id: Some("ext-1".into()),
            profile: None,
        };
        store.pending_put(&other).unwrap();
        let guard = MapLaunchGuard {
            run_seq: seq,
            control_epoch: 0,
            child_site: site.into(),
            child_key: "PROJ-2".into(),
            intent_launch_id: "lid-1".into(),
            refresh_generation: None,
            cloud_checked: true,
        };
        let row = Pending {
            parent: crate::board::BOARD.into(),
            label: "PROJ-2".into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:00:01Z".into(),
            reported: false,
            thread: None,
            link: None,
            project: None,
            identity: Identity { issue: Some(url.clone()), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch {
                stage: Some(LaunchStage::Preparing),
                client_request_id: Some("req-1".into()),
                map_run: Some(guard.clone()),
                ..Default::default()
            },
            launch_id: Some("lid-1".into()),
            profile: None,
        };
        let res = store.pending_put_map_guard(&row, &guard, "2026-12-17T00:00:01Z", |raw| raw == url).unwrap();
        assert!(matches!(res, MapReserve::Stale(_)), "flattened $.issue under another label must block reservation");

        // Remove external row -> reservation succeeds.
        store.pending_remove(crate::board::BOARD, &other.label).unwrap();
        assert_eq!(
            store.pending_put_map_guard(&row, &guard, "2026-12-17T00:00:02Z", |raw| raw == url).unwrap(),
            MapReserve::Reserved
        );

        // Advance to Dispatching(awaiting_post: true).
        let mut dispatching = row.clone();
        dispatching.launch.stage = Some(LaunchStage::Dispatching);
        dispatching.launch.awaiting_post = true;
        store.pending_put(&dispatching).unwrap();

        // S14: Stale Preparing cleanup must refuse to delete a row that advanced to Dispatching.
        assert!(
            !store
                .pending_remove_matched(
                    crate::board::BOARD,
                    "PROJ-2",
                    None,
                    PendingExpect { launch_id: Some("lid-1"), stage: Some(LaunchStage::Preparing), thread: Some(None) },
                    |_| None,
                    Some("2026-12-17T00:00:03Z"),
                )
                .unwrap()
        );
        assert!(store.pending_exists(crate::board::BOARD, "PROJ-2").unwrap());

        // S1: First pending_launch_target succeeds and freezes target; a concurrent caller (prev=None) returns Gone.
        let unsent_snapshot = store.pending_all().unwrap().into_iter().find(|p| p.label == "PROJ-2").unwrap();
        assert_eq!(
            store
                .pending_launch_target(
                    "PROJ-2",
                    "req-1",
                    Some("ns-1"),
                    Some("mcp:launch:1"),
                    None,
                    "2026-12-17T00:00:04Z",
                )
                .unwrap(),
            LaunchTargetCommit::Ready
        );
        assert_eq!(
            store
                .pending_launch_target(
                    "PROJ-2",
                    "req-1",
                    Some("ns-2"),
                    Some("mcp:launch:2"),
                    None,
                    "2026-12-17T00:00:05Z",
                )
                .unwrap(),
            LaunchTargetCommit::Gone,
            "second independent pre-POST commit must not overwrite frozen target"
        );

        // S21: Board Retry snapshot taken before target commit must be rejected by pending_swap_jira.
        let mut replacement = unsent_snapshot.clone();
        replacement.launch_id = Some("lid-retry-swap".into());
        assert!(
            store
                .pending_swap_jira(
                    crate::board::BOARD,
                    &unsent_snapshot,
                    &replacement,
                    "retry",
                    "2026-12-17T00:00:05Z",
                    None,
                )
                .unwrap()
                .is_none(),
            "stale unsent snapshot must not swap a row that committed its target"
        );

        // S22: Reauthentication retry inside the same invocation updates the target when prev_target matches.
        assert_eq!(
            store
                .pending_launch_target(
                    "PROJ-2",
                    "req-1",
                    Some("ns-2"),
                    Some("mcp:launch:2"),
                    Some((Some("ns-1"), Some("mcp:launch:1"))),
                    "2026-12-17T00:00:05Z",
                )
                .unwrap(),
            LaunchTargetCommit::Ready,
            "same-invocation 401 reauth retry must update the target"
        );
        let after_reauth = store.pending_all().unwrap().into_iter().find(|p| p.label == "PROJ-2").unwrap();
        assert_eq!(after_reauth.launch.launch_namespace.as_deref(), Some("ns-2"));
        assert_eq!(after_reauth.launch.expected_thread.as_deref(), Some("mcp:launch:2"));

        // S2: require_unsent refund must refuse to delete a row whose awaiting_post is already false.
        assert!(
            !store
                .pending_refund_with_map(
                    crate::board::BOARD,
                    "PROJ-2",
                    Some("req-1"),
                    None,
                    None,
                    true,
                    None,
                    "2026-12-17T00:00:06Z",
                )
                .unwrap()
        );
        // S25: expected_target mismatch must refuse to refund a row whose target changed.
        assert!(
            !store
                .pending_refund_with_map(
                    crate::board::BOARD,
                    "PROJ-2",
                    Some("req-1"),
                    None,
                    None,
                    false,
                    Some((Some("ns-1"), Some("mcp:launch:1"))),
                    "2026-12-17T00:00:06Z",
                )
                .unwrap()
        );
        assert!(store.pending_exists(crate::board::BOARD, "PROJ-2").unwrap());

        // S17: flow_run_finish_map rejects completion when refresh row is missing or superseded by a newer generation.
        let finished_missing = store
            .flow_run_finish_map(
                seq,
                0,
                1,
                "2026-12-17T00:00:07Z",
                |_| false,
                |raw| {
                    let mut v: Value = serde_json::from_str(raw)?;
                    v["state"] = json!("done");
                    Ok(Some(v.to_string()))
                },
            )
            .unwrap();
        assert!(!finished_missing, "missing map_refresh row must not allow completion");
        store
            .map_refresh_edit_checked(seq, |_, _| {
                Ok(Some(Some(json!({"controlEpoch": 0, "generation": 2}).to_string())))
            })
            .unwrap();
        store.map_refresh_prune_inactive().unwrap();
        assert_eq!(store.map_refresh_all().unwrap().len(), 1, "prune must keep active map run's refresh row");
        let finished = store
            .flow_run_finish_map(
                seq,
                0,
                1,
                "2026-12-17T00:00:07Z",
                |_| false,
                |raw| {
                    let mut v: Value = serde_json::from_str(raw)?;
                    v["state"] = json!("done");
                    Ok(Some(v.to_string()))
                },
            )
            .unwrap();
        assert!(!finished, "older refresh generation must not finish a run superseded by a newer refresh");

        // S28: pending_mark_dispatching rejects mismatched launch_id or non-Preparing stage.
        assert_eq!(
            store.pending_mark_dispatching("PROJ-2", "lid-1", |_| Ok(true)).unwrap(),
            MarkDispatching::Gone,
            "Dispatching row must not match Preparing transition"
        );
        let prep_other = Pending {
            parent: crate::board::BOARD.into(),
            label: "PREP-1".into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:00:07Z".into(),
            reported: false,
            thread: None,
            link: None,
            project: None,
            identity: Identity::default(),
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch { stage: Some(LaunchStage::Preparing), ..Default::default() },
            launch_id: Some("lid-replacement".into()),
            profile: None,
        };
        store.pending_put(&prep_other).unwrap();
        assert_eq!(
            store.pending_mark_dispatching("PREP-1", "lid-stale", |_| Ok(true)).unwrap(),
            MarkDispatching::Gone,
            "stale launch_id must not advance a replacement Preparing row"
        );

        // S27: pending_restore_orphan picks a free suffixed label atomically without overwriting an existing pending row.
        let orphan = Pending {
            parent: crate::board::BOARD.into(),
            label: "PREP-1".into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:00:08Z".into(),
            reported: false,
            thread: Some("launch:orphan-1".into()),
            link: None,
            project: None,
            identity: Identity { issue: Some(url.clone()), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch { stage: Some(LaunchStage::AwaitingJoin), ..Default::default() },
            launch_id: Some("lid-orphan-1".into()),
            profile: None,
        };
        // Deleting PROJ-2 via pending_remove atomically clears its intent, so restore_orphan declines until intent is present.
        let mut orphan_for_lid1 = orphan.clone();
        orphan_for_lid1.launch_id = Some("lid-1".into());
        store.pending_remove(crate::board::BOARD, "PROJ-2").unwrap();
        let child_ref = crate::jira::JiraRef { site: site.into(), key: "PROJ-2".into() };
        assert!(!store.pending_restore_orphan(seq, &child_ref, "lid-1", orphan_for_lid1.clone()).unwrap());
        store
            .flow_run_edit(seq, false, |raw| {
                let mut v: Value = serde_json::from_str(raw)?;
                v["jira"][0]["intent"] = json!({
                    "launchId": "lid-1",
                    "clientRequestId": "req-1",
                    "at": "2026-12-17T00:00:00Z",
                    "dispatched": true,
                });
                Ok(Some(v.to_string()))
            })
            .unwrap();
        assert!(store.pending_restore_orphan(seq, &child_ref, "lid-1", orphan_for_lid1).unwrap());
        let all_after_restore = store.pending_all().unwrap();
        assert!(
            all_after_restore.iter().any(|p| p.label == "PREP-1" && p.launch_id.as_deref() == Some("lid-replacement")),
            "unrelated pending row at PREP-1 must not be overwritten"
        );
        assert!(
            all_after_restore.iter().any(|p| p.label == "PREP-1 (2)" && p.launch_id.as_deref() == Some("lid-1")),
            "orphan must land under suffixed label PREP-1 (2): {all_after_restore:?}"
        );

        // S26: pending_put_map_guard blocks a replacement run from reserving a child with an unresolved intent in a cancelled run.
        store
            .flow_run_edit(seq, false, |raw| {
                let mut v: Value = serde_json::from_str(raw)?;
                v["state"] = json!("cancelled");
                Ok(Some(v.to_string()))
            })
            .unwrap();
        store.pending_remove(crate::board::BOARD, "PREP-1 (2)").unwrap();
        let seq2 = store
            .flow_run_add(
                &json!({
                    "target": {"kind": "map", "site": site, "key": "PROJ-1"},
                    "members": [],
                    "jira": [{"site": site, "key": "PROJ-2", "url": url}],
                    "slots": 2,
                    "state": "active",
                    "startedAt": "2026-12-17T00:01:00Z",
                    "updatedAt": "2026-12-17T00:01:00Z"
                })
                .to_string(),
            )
            .unwrap();
        let guard2 = MapLaunchGuard { run_seq: seq2, intent_launch_id: "lid-2".into(), ..guard.clone() };
        let row2 = Pending { launch_id: Some("lid-2".into()), ..row.clone() };
        assert!(
            matches!(
                store.pending_put_map_guard(&row2, &guard2, "2026-12-17T00:01:01Z", |raw| raw == url).unwrap(),
                MapReserve::Stale(_)
            ),
            "replacement run must not reserve a child whose intent is unresolved in a cancelled run"
        );

        // S29: flow_run_add_map returning Stale must leave the offer card unresolved in waiting.
        let card_item = WaitingItem {
            id: "a1".into(),
            text: "offer".into(),
            from: Some("PROJ-1".into()),
            link: None,
            at: "2026-12-17T00:01:00Z".into(),
        };
        store.waiting_insert(crate::board::BOARD, &card_item, Some(&json!({"kind": "offer"}))).unwrap();
        let card_seq = store.waiting_data(crate::board::BOARD, false).unwrap()[0].3;
        let map_ref = crate::jira::JiraRef { site: site.into(), key: "PROJ-1".into() };
        let add_res = store
            .flow_run_add_map(
                &json!({
                    "target": {"kind": "map", "site": site, "key": "PROJ-1"},
                    "members": [],
                    "jira": [],
                    "slots": 2,
                    "state": "active",
                    "startedAt": "2026-12-17T00:01:02Z",
                    "updatedAt": "2026-12-17T00:01:02Z"
                })
                .to_string(),
                &map_ref,
                0,
                Some(card_seq),
                "answered: Start run",
                "2026-12-17T00:01:02Z",
                |_| false,
                |_| false,
                |_| String::new(),
                |body, _| body.to_string(),
            )
            .unwrap();
        assert_eq!(add_res, MapStartSave::Stale);
        assert_eq!(
            store.waiting_data(crate::board::BOARD, false).unwrap().len(),
            1,
            "stale flow_run_add_map must not consume the offer card"
        );

        // S30: pending_fail_board atomically inserts the failure card when removing pending,
        // and rolls back both if waiting slots are full.
        let fail_row = Pending {
            parent: crate::board::BOARD.into(),
            label: "FAIL-1".into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:01:05Z".into(),
            reported: false,
            thread: Some("launch:fail-1".into()),
            link: None,
            project: None,
            identity: Identity::default(),
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch { stage: Some(LaunchStage::AwaitingJoin), ..Default::default() },
            launch_id: Some("lid-fail-1".into()),
            profile: None,
        };
        store.pending_put(&fail_row).unwrap();
        for id in crate::wf::waiting_ids() {
            if id != "a1" {
                let fill =
                    WaitingItem { id, text: "busy".into(), from: None, link: None, at: "2026-12-17T00:01:05Z".into() };
                store.waiting_insert(crate::board::BOARD, &fill, None).unwrap();
            }
        }
        assert!(
            store
                .pending_fail_board(
                    "FAIL-1",
                    Some("lid-fail-1"),
                    "launch:fail-1",
                    "dropped",
                    "2026-12-17T00:01:06Z",
                    None,
                    |_| None,
                    |_, _| ("fail".into(), "fail".into(), json!({"kind": "report"})),
                )
                .is_err(),
            "full waiting list must fail pending_fail_board and roll back"
        );
        assert!(store.pending_exists(crate::board::BOARD, "FAIL-1").unwrap(), "rolled-back fail must keep pending row");

        // S32: pending_restore_orphan avoids labels held by open board links.
        let mut open_link = worker_link();
        open_link.child = "th-open-proj2".into();
        open_link.parent = crate::board::BOARD.into();
        open_link.label = "JOINED-LABEL".into();
        open_link.launch_id = Some("lid-open-unrelated".into());
        store.link_save(&open_link).unwrap();
        let mut orphan_joined_collision = orphan.clone();
        orphan_joined_collision.label = "JOINED-LABEL".into();
        orphan_joined_collision.launch_id = Some("lid-1".into());
        orphan_joined_collision.thread = Some("launch:orphan-s32".into());
        assert!(store.pending_restore_orphan(seq, &child_ref, "lid-1", orphan_joined_collision).unwrap());
        assert!(
            store
                .pending_all()
                .unwrap()
                .iter()
                .any(|p| p.label == "JOINED-LABEL (2)" && p.thread.as_deref() == Some("launch:orphan-s32")),
            "orphan restore must suffix past open board link labels"
        );

        // S34: pending_bind_thread refuses to overwrite a replacement reservation at the same label.
        let mut stale_bind = fail_row.clone();
        stale_bind.launch_id = Some("lid-old-replaced".into());
        stale_bind.thread = Some("launch:stale-confirm".into());
        assert!(
            !store.pending_bind_thread(&stale_bind, None).unwrap(),
            "late T3 confirmation must not overwrite a replacement pending row"
        );
        let kept_fail = store.pending_all().unwrap().into_iter().find(|p| p.label == "FAIL-1").unwrap();
        assert_eq!(kept_fail.launch_id.as_deref(), Some("lid-fail-1"));

        // S35 & S36: pending_put_map_guard rejects cleared/superseded refresh generation and failed members.
        let seq3 = store
            .flow_run_add(
                &json!({
                    "target": {"kind": "map", "site": site, "key": "PROJ-9"},
                    "members": [],
                    "jira": [
                        {"site": site, "key": "PROJ-10", "url": format!("https://{site}/browse/PROJ-10")},
                        {"site": site, "key": "PROJ-11", "url": format!("https://{site}/browse/PROJ-11"), "failed": "launch failed"}
                    ],
                    "slots": 2,
                    "state": "active",
                    "startedAt": "2026-12-17T00:02:00Z",
                    "updatedAt": "2026-12-17T00:02:00Z"
                })
                .to_string(),
            )
            .unwrap();
        store
            .map_refresh_edit_checked(seq3, |_, _| {
                Ok(Some(Some(json!({"controlEpoch": 0, "generation": 5}).to_string())))
            })
            .unwrap();
        let g_stale_graph = MapLaunchGuard {
            run_seq: seq3,
            control_epoch: 0,
            child_site: site.into(),
            child_key: "PROJ-10".into(),
            intent_launch_id: "lid-s35".into(),
            refresh_generation: Some(4),
            cloud_checked: true,
        };
        let row_s35 = Pending {
            label: "PROJ-10".into(),
            identity: Identity { issue: Some(format!("https://{site}/browse/PROJ-10")), ..Default::default() },
            launch_id: Some("lid-s35".into()),
            launch: PendingLaunch {
                stage: Some(LaunchStage::Preparing),
                client_request_id: Some("req-s35".into()),
                map_run: Some(g_stale_graph.clone()),
                ..Default::default()
            },
            ..row.clone()
        };
        assert!(
            matches!(
                store.pending_put_map_guard(&row_s35, &g_stale_graph, "2026-12-17T00:02:01Z", |_| false).unwrap(),
                MapReserve::Stale(_)
            ),
            "cleared/superseded map refresh must block reservation (S35)"
        );
        let g_failed = MapLaunchGuard {
            run_seq: seq3,
            control_epoch: 0,
            child_site: site.into(),
            child_key: "PROJ-11".into(),
            intent_launch_id: "lid-s36".into(),
            refresh_generation: None,
            cloud_checked: true,
        };
        let row_s36 = Pending {
            label: "PROJ-11".into(),
            identity: Identity { issue: Some(format!("https://{site}/browse/PROJ-11")), ..Default::default() },
            launch_id: Some("lid-s36".into()),
            launch: PendingLaunch {
                stage: Some(LaunchStage::Preparing),
                client_request_id: Some("req-s36".into()),
                map_run: Some(g_failed.clone()),
                ..Default::default()
            },
            ..row.clone()
        };
        assert!(
            matches!(
                store.pending_put_map_guard(&row_s36, &g_failed, "2026-12-17T00:02:02Z", |_| false).unwrap(),
                MapReserve::Stale(_)
            ),
            "member with launchFailed must block automatic reservation (S36)"
        );

        // HeyDeer #4: pending_fail_board restores the failed launch's GitHub report when another ticket
        // holds the same slug for a DIFFERENT GitHub node ID.
        let store_gh = Store::open_memory().unwrap();
        let ni = NewIssue {
            url: "https://github.com/acme/widgets/issues/9".into(),
            repo: "acme/widgets".into(),
            number: 9,
            label: "widgets#9".into(),
            title: Some("Replacement issue".into()),
            note: None,
            thread: "th-reporter".into(),
            thread_link: None,
            thread_title: None,
            at: "2026-12-17T00:03:00Z".into(),
            dismissed_at: None,
            restored_at: None,
            github: ReportGithub { node_id: Some("I_NEW_NODE".into()), ..Default::default() },
        };
        let ni_seq = store_gh.new_issue_add("acme/widgets#9", &ni).unwrap().unwrap();
        assert!(store_gh.new_issue_launch_seq(ni_seq).unwrap());
        let mut old_node_link = worker_link();
        old_node_link.child = "th-old-node".into();
        old_node_link.parent = crate::board::BOARD.into();
        old_node_link.label = "widgets#9".into();
        old_node_link.identity = Identity {
            issue: Some("acme/widgets#9".into()),
            issue_node: Some("I_OLD_NODE".into()),
            ..Default::default()
        };
        store_gh.link_save(&old_node_link).unwrap();
        let fail_new = Pending {
            parent: crate::board::BOARD.into(),
            label: "widgets#9 (2)".into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:03:01Z".into(),
            reported: false,
            thread: Some("th-new-node".into()),
            link: None,
            project: None,
            identity: Identity {
                issue: Some("acme/widgets#9".into()),
                issue_node: Some("I_NEW_NODE".into()),
                ..Default::default()
            },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch {
                stage: Some(LaunchStage::AwaitingJoin),
                new_issue_seq: Some(ni_seq),
                ..Default::default()
            },
            launch_id: Some("lid-new-node".into()),
            profile: None,
        };
        store_gh.pending_put(&fail_new).unwrap();
        let mut saw_restored = None;
        assert!(
            store_gh
                .pending_fail_board(
                    "widgets#9 (2)",
                    Some("lid-new-node"),
                    "th-new-node",
                    "dropped",
                    "2026-12-17T00:03:02Z",
                    Some(("acme/widgets#9", Some("I_NEW_NODE"))),
                    |_| None,
                    |_, restored| {
                        saw_restored = restored.map(String::from);
                        ("failed".into(), "failed".into(), json!({"kind": "report"}))
                    },
                )
                .unwrap()
        );
        assert_eq!(
            saw_restored.as_deref(),
            Some(format!("n{ni_seq}").as_str()),
            "different GitHub node on the same slug must not block restoring the failed launch's report"
        );
    }

    #[test]
    fn the_start_of_a_message_never_splits_markdown() {
        for max in [90, 120, 160, 200] {
            crate::markdown::check::every_cut(max, 0, |s| {
                let [handle, from, to, kind, at] = ["m1", "a", "b", "note", ""].map(String::from);
                Message { handle, from, to, kind, at, body: s.into() }.head(max)
            });
        }
    }
}
