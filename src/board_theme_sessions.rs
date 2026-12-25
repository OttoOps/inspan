use std::fmt;

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};

use crate::harness::{Delivery, HarnessError, Message, Organize, ReadThread, Thread, View};
use crate::markdown;
use crate::store::LayoutRow;
use crate::theme::schema::ThemeFile;
use crate::wf::{ENDED_BADLY, Wf};

pub const SESSION: &str = "session";
pub const PENDING_ARCHIVE: &str = "archive";
pub const MAX_SESSIONS: usize = 8;
pub const MAX_TURNS: usize = 20;
pub const MAX_REVISIONS: usize = 12;
const REPLY_CAP: usize = 1500;
const READ_CHARS: u32 = 6000;
const SILENT_MINUTES: f64 = 2.0;
const ID_PREFIX: &str = "ts";
pub(crate) const ARCHIVE_RETRY_BUDGET: usize = 4;
pub(crate) const ARCHIVE_RETRY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    Pending,
    Running,
    Waiting,
    Answered,
    NoAnswer,
    Failed,
    TimedOut,
    Gone,
}

impl TurnStatus {
    pub fn open(self) -> bool {
        matches!(self, TurnStatus::Pending | TurnStatus::Running | TurnStatus::Waiting)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TurnRow {
    n: u32,
    text: String,
    at: String,
    status: TurnStatus,
    #[serde(default)]
    reply: Option<String>,
    #[serde(default)]
    replied_at: Option<String>,
    #[serde(default)]
    floor: Option<u64>,
    #[serde(default)]
    send: Option<String>,
    #[serde(default)]
    unsent: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RevisionRow {
    n: u32,
    turn: u32,
    theme: String,
    name: String,
    at: String,
    file: ThemeFile,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionRow {
    based_on: Option<String>,
    launch: Option<String>,
    thread: Option<String>,
    link: Option<String>,
    at: String,
    turns: Vec<TurnRow>,
    revisions: Vec<RevisionRow>,
}

impl SessionRow {
    fn last_turn(&self) -> Option<&TurnRow> {
        self.turns.last()
    }

    fn open(&self) -> bool {
        self.last_turn().is_some_and(|t| t.status.open())
    }

    pub(crate) fn latest_draft(&self) -> Option<&str> {
        self.revisions.last().map(|r| r.theme.as_str())
    }

    pub(crate) fn add_revision(&mut self, theme: &str, file: &ThemeFile, at: &str) -> u32 {
        let n = self.revisions.last().map_or(1, |r| r.n + 1);
        let turn = self.last_turn().map_or(1, |t| t.n);
        self.revisions.push(RevisionRow {
            n,
            turn,
            theme: theme.to_string(),
            name: file.name.clone(),
            at: at.to_string(),
            file: file.clone(),
        });
        let over = self.revisions.len().saturating_sub(MAX_REVISIONS);
        self.revisions.drain(..over);
        n
    }

    pub(crate) fn data(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }
}

pub(crate) fn read_session(row: &LayoutRow) -> Option<SessionRow> {
    (row.kind == SESSION).then(|| serde_json::from_str(&row.data).ok()).flatten()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct PendingArchiveRow {
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    token: String,
    #[serde(default)]
    retry_at: String,
}

fn read_pending_archive(row: &LayoutRow) -> Option<PendingArchiveRow> {
    (row.kind == PENDING_ARCHIVE).then(|| serde_json::from_str(&row.data).unwrap_or_default())
}

fn next_archive_seq(rows: &[LayoutRow]) -> u64 {
    rows.iter().filter_map(read_pending_archive).map(|a| a.seq).max().unwrap_or(0).saturating_add(1)
}

pub(crate) fn session_of_thread(rows: &[LayoutRow], thread: &str) -> Option<(String, SessionRow)> {
    rows.iter()
        .filter_map(|r| read_session(r).map(|s| (r.id.clone(), s)))
        .find(|(_, s)| s.thread.as_deref() == Some(thread))
}

pub(crate) fn bind_session_write(
    rows: &[LayoutRow],
    launch: &str,
    thread: &str,
    link: Option<&str>,
    at: &str,
) -> Result<Option<(String, String, String)>> {
    let Some((id, mut s)) = rows
        .iter()
        .filter_map(|r| read_session(r).map(|s| (r.id.clone(), s)))
        .find(|(_, s)| s.launch.as_deref() == Some(launch))
    else {
        return Ok(None);
    };
    let unbound = s.thread.is_none();
    s.thread = Some(thread.to_string());
    s.link = link.map(str::to_string);
    if let Some(t) = s.turns.first_mut()
        && (t.status == TurnStatus::Pending || (unbound && t.status == TurnStatus::Failed))
    {
        t.status = TurnStatus::Running;
        t.at = at.to_string();
    }
    if s.revisions.is_empty() {
        for (draft, file, draft_at) in crate::board_themes::thread_drafts(rows, thread) {
            s.add_revision(&draft, &file, &draft_at);
        }
    }
    Ok(Some((SESSION.to_string(), id, s.data()?)))
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ThemeTurn {
    pub n: u32,
    pub text: String,
    pub at: String,
    pub status: TurnStatus,
    pub reply: Option<String>,
    pub replied_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ThemeRevision {
    pub n: u32,
    pub turn: u32,
    pub theme: String,
    pub name: String,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub file: Option<ThemeFile>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ThemeSession {
    pub id: String,
    pub based_on: Option<String>,
    pub thread: Option<String>,
    pub link: Option<String>,
    pub at: String,
    pub updated_at: String,
    pub status: TurnStatus,
    pub turns: Vec<ThemeTurn>,
    pub revisions: Vec<ThemeRevision>,
}

fn clip_js_len(s: String, max: usize) -> String {
    let mut units = 0;
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        let w = ch.len_utf16();
        if units + w > max {
            return s[..end].to_string();
        }
        units += w;
        end = idx + ch.len_utf8();
    }
    s
}

pub(crate) fn redact_theme_file(mut file: ThemeFile, redact: &dyn Fn(String) -> String) -> ThemeFile {
    file.name = clip_js_len(redact(file.name), crate::theme::schema::NAME_MAX);
    if let Some(src) = file.source.as_mut() {
        if let Some(label) = src.label.take() {
            src.label = Some(clip_js_len(redact(label), crate::theme::schema::LABEL_MAX));
        }
        if let Some(pack) = src.pack.as_mut() {
            if redact(pack.extension.clone()) != pack.extension || redact(pack.version.clone()) != pack.version {
                src.pack = None;
            } else {
                pack.palette = clip_js_len(redact(std::mem::take(&mut pack.palette)), crate::theme::schema::LABEL_MAX);
            }
        }
    }
    file
}

fn shown_reply(reply: &str, redact: &dyn Fn(String) -> String, redact_clipped: &dyn Fn(String) -> String) -> String {
    if reply.ends_with("...") && reply.chars().count() == REPLY_CAP + 3 {
        redact_clipped(reply.to_string()).trim().to_string()
    } else {
        markdown::cut(redact(reply.to_string()).trim(), REPLY_CAP)
    }
}

fn view(
    id: &str,
    updated_at: &str,
    s: &SessionRow,
    files: bool,
    ids: &crate::board_themes::ThemeIdMap,
    redact: &dyn Fn(String) -> String,
    redact_clipped: &dyn Fn(String) -> String,
) -> ThemeSession {
    ThemeSession {
        id: id.to_string(),
        based_on: s.based_on.as_deref().map(|b| ids.to_public(b, redact)),
        thread: s.thread.clone(),
        link: s.link.clone(),
        at: s.at.clone(),
        updated_at: updated_at.to_string(),
        status: s.last_turn().map_or(TurnStatus::Pending, |t| t.status),
        turns: s
            .turns
            .iter()
            .map(|t| ThemeTurn {
                n: t.n,
                text: redact(t.text.clone()),
                at: t.at.clone(),
                status: t.status,
                reply: t.reply.as_ref().map(|r| shown_reply(r, redact, redact_clipped)),
                replied_at: t.replied_at.clone(),
            })
            .collect(),
        revisions: s
            .revisions
            .iter()
            .map(|r| ThemeRevision {
                n: r.n,
                turn: r.turn,
                theme: ids.to_public(&r.theme, redact),
                name: redact(r.name.clone()),
                at: r.at.clone(),
                file: files.then(|| redact_theme_file(r.file.clone(), redact)),
            })
            .collect(),
    }
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeTurnBody {
    pub request: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub revision: Option<u32>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ThemeSessionDeleted {
    pub deleted: String,
}

#[derive(Debug)]
pub enum SessionError {
    Invalid(String),
    Missing(String),
    Busy(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::Invalid(m) | SessionError::Missing(m) | SessionError::Busy(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SessionError {}

pub(crate) fn missing(id: &str) -> anyhow::Error {
    SessionError::Missing(format!("no theme session {id:?}")).into()
}

fn id_shape(id: &str) -> bool {
    id.len() <= 40 && id.starts_with(ID_PREFIX) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

pub(crate) fn new_session_id() -> String {
    format!("{ID_PREFIX}{}", &crate::board::random_id()[..12])
}

pub(crate) fn first_session(based_on: Option<&str>, launch: &str, text: &str, at: &str) -> SessionRow {
    SessionRow {
        based_on: based_on.map(str::to_string),
        launch: Some(launch.to_string()),
        thread: None,
        link: None,
        at: at.to_string(),
        turns: vec![TurnRow {
            n: 1,
            text: text.to_string(),
            at: at.to_string(),
            status: TurnStatus::Pending,
            reply: None,
            replied_at: None,
            floor: None,
            send: None,
            unsent: None,
        }],
        revisions: Vec::new(),
    }
}

enum TurnStart<'a> {
    Revision(&'a RevisionRow),
    Latest,
}

pub fn theme_turn_brief(request: &str, start: &str, propose: &str) -> String {
    format!(
        "The user asked for another change to the board's color theme, in this same thread:\n\n\
         {request}\n\n\
         {start}\n\n\
         Use only the mcp__inspan__execute tool, as before: write a whole theme file that makes the change, propose \
         it with async () => {propose}, and fix and propose again on a refusal, at most 5 times. Then answer in one \
         line, with no URLs, naming the theme you proposed, or why you could not propose one.\n\n\
         The user applies the draft on the board. Do not pick, save or delete a theme, and do not message, answer, \
         change or launch anything else."
    )
}

fn turn_brief(request: &str, start: TurnStart<'_>, based_on: Option<&str>) -> Result<String> {
    let start = match start {
        TurnStart::Revision(r) => format!(
            "Start from draft revision {}, {:?}, whose theme file is:\n\n{}",
            r.n,
            r.name,
            serde_json::to_string_pretty(&r.file)?
        ),
        TurnStart::Latest => "Start from the latest theme file you proposed in this thread, or from the theme file \
                              in the first message if you have not proposed one."
            .to_string(),
    };
    let propose = match based_on {
        Some(id) => format!("wf.theme.propose({{ theme: <the file>, basedOn: {id:?} }})"),
        None => "wf.theme.propose({ theme: <the file> })".to_string(),
    };
    Ok(theme_turn_brief(request, &start, &propose))
}

struct Reading {
    thread: Thread,
    reply: Option<String>,
    heard: bool,
}

fn reading(thread: Thread, items: &[crate::harness::Item], floor: Option<u64>) -> Reading {
    let after = |i: &&crate::harness::Item| floor.is_none_or(|f| i.position.is_some_and(|p| p > f));
    let heard = floor.is_none() || items.iter().filter(after).any(|i| i.kind == "user_message");
    let reply = items
        .iter()
        .filter(after)
        .filter(|i| i.kind == "assistant_message" && i.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
        .max_by_key(|i| i.position)
        .and_then(|i| i.text.as_deref())
        .map(String::from);
    Reading { thread, reply, heard }
}

impl Wf {
    fn session_rows(&self) -> Result<Vec<(String, String, SessionRow)>> {
        let mut out: Vec<(String, String, SessionRow)> = self
            .store
            .board_themes_all()?
            .iter()
            .filter_map(|r| read_session(r).map(|s| (r.id.clone(), r.updated_at.clone(), s)))
            .collect();
        out.sort_by(|a, b| b.2.at.cmp(&a.2.at).then_with(|| b.0.cmp(&a.0)));
        Ok(out)
    }

    pub fn theme_sessions(&self) -> Result<Vec<ThemeSession>> {
        let rows = self.store.board_themes_all()?;
        let redact = self.redactor();
        let clipped = self.clipped_tail_redactor();
        let ids = crate::board_themes::ThemeIdMap::from_rows(&rows, &redact);
        let mut sessions: Vec<(String, String, SessionRow)> =
            rows.iter().filter_map(|r| read_session(r).map(|s| (r.id.clone(), r.updated_at.clone(), s))).collect();
        sessions.sort_by(|a, b| b.2.at.cmp(&a.2.at).then_with(|| b.0.cmp(&a.0)));
        Ok(sessions.iter().map(|(id, up, s)| view(id, up, s, false, &ids, &redact, &clipped)).collect())
    }

    pub fn theme_session(&self, id: &str) -> Result<ThemeSession> {
        if !id_shape(id) {
            return Err(missing(id));
        }
        let rows = self.store.board_themes_all()?;
        let row = rows.iter().find(|r| r.kind == SESSION && r.id == id).ok_or_else(|| missing(id))?;
        let s = read_session(row).ok_or_else(|| missing(id))?;
        let redact = self.redactor();
        let clipped = self.clipped_tail_redactor();
        let ids = crate::board_themes::ThemeIdMap::from_rows(&rows, &redact);
        Ok(view(id, &row.updated_at, &s, true, &ids, &redact, &clipped))
    }

    pub(crate) fn theme_session_thread(&self, thread: &str) -> bool {
        self.store.board_themes_all().is_ok_and(|rows| session_of_thread(&rows, thread).is_some())
    }

    pub(crate) fn theme_session_exists(&self, id: &str) -> Result<bool> {
        Ok(self.store.board_themes_all()?.iter().any(|r| r.kind == SESSION && r.id == id && read_session(r).is_some()))
    }

    pub(crate) fn reserve_theme_session_launch(&self, id: &str, launch: &crate::store::AskLaunch) -> Result<bool> {
        self.store.ask_launch_put_if_theme(SESSION, id, launch, |row| {
            read_session(row)
                .is_some_and(|s| s.launch.as_deref() == Some(launch.client_request_id.as_str()) && s.thread.is_none())
        })
    }

    fn update_session<T>(
        &self,
        id: &str,
        change: impl FnOnce(&mut SessionRow, &[LayoutRow]) -> std::result::Result<T, anyhow::Error>,
    ) -> Result<(T, ThemeSession)> {
        let at = self.now();
        let mut out = None;
        let mut fresh = None;
        let rows = self.store.board_theme_batch(&at, |rows| {
            let row = rows.iter().find(|r| r.kind == SESSION && r.id == id).ok_or_else(|| missing(id))?;
            let mut s = read_session(row).ok_or_else(|| missing(id))?;
            out = Some(change(&mut s, rows)?);
            let data = s.data()?;
            fresh = Some(s);
            Ok::<_, anyhow::Error>(vec![(SESSION.to_string(), id.to_string(), Some(data))])
        })??;
        let s = fresh.expect("a written session");
        let redact = self.redactor();
        let clipped = self.clipped_tail_redactor();
        let ids = crate::board_themes::ThemeIdMap::from_rows(&rows, &redact);
        Ok((out.expect("a changed session"), view(id, &at, &s, true, &ids, &redact, &clipped)))
    }

    pub(crate) fn create_theme_session(&self, id: &str, row: &SessionRow) -> Result<()> {
        let at = self.now();
        let data = row.data()?;
        self.store.board_theme_batch(&at, |rows| {
            let working = rows.iter().filter_map(read_session).filter(SessionRow::open).count();
            if working >= MAX_SESSIONS {
                return Err(anyhow::Error::from(SessionError::Busy(format!(
                    "the board keeps at most {MAX_SESSIONS} theme sessions and each is still working; end one first"
                ))));
            }
            Ok(vec![(SESSION.to_string(), id.to_string(), Some(data.clone()))])
        })??;
        Ok(())
    }

    pub(crate) async fn prune_theme_sessions(&self) -> Result<()> {
        let at = self.now();
        let mut pruned = Vec::new();
        self.store.board_theme_batch_cancelling(&at, |rows| {
            let mut held: Vec<(&LayoutRow, SessionRow)> = rows
                .iter()
                .filter_map(|r| read_session(r).map(|s| (r, s)))
                .filter(|(_, s)| s.thread.is_some() || !s.open())
                .collect();
            held.sort_by(|a, b| (a.1.thread.is_some(), &a.1.at).cmp(&(b.1.thread.is_some(), &b.1.at)));
            let mut count = held.len();
            let mut writes = Vec::new();
            for (r, s) in &held {
                if count <= MAX_SESSIONS {
                    break;
                }
                if !s.open() {
                    writes.push((SESSION.to_string(), r.id.clone(), None));
                    pruned.push(s.clone());
                    count -= 1;
                }
            }
            let cancels = pruned.iter().filter(|s| s.thread.is_none()).filter_map(|s| s.launch.clone()).collect();
            Ok::<_, anyhow::Error>((writes, cancels))
        })??;
        if pruned.is_empty() {
            return Ok(());
        }
        self.changed();
        for thread in pruned.iter().filter_map(|s| s.thread.as_deref()) {
            self.archive_theme_thread(thread, None).await;
        }
        Ok(())
    }

    fn drop_theme_session_if_archived(&self, id: &str, archived: Option<&str>) -> Result<bool> {
        let at = self.now();
        let mut dropped = false;
        self.store.board_theme_batch_cancelling(&at, |rows| {
            let existing = rows.iter().find(|r| r.kind == SESSION && r.id == id).and_then(read_session);
            if let Some(s) = &existing
                && let Some(t) = s.thread.as_deref()
                && archived != Some(t)
            {
                return Ok::<_, anyhow::Error>((Vec::new(), Vec::new()));
            }
            dropped = true;
            let cancels = existing.filter(|s| s.thread.is_none()).and_then(|s| s.launch).into_iter().collect();
            Ok((vec![(SESSION.to_string(), id.to_string(), None)], cancels))
        })??;
        if dropped {
            self.changed();
        }
        Ok(dropped)
    }

    fn persist_pending_archive(&self, thread: &str) -> Result<String> {
        self.queue_theme_archive(thread, None)?.ok_or_else(|| anyhow!("missing archive token"))
    }

    pub(crate) fn queue_theme_archive(
        &self,
        thread: &str,
        consume: Option<(&str, Option<i64>)>,
    ) -> Result<Option<String>> {
        let mut token = None;
        self.store.theme_batch(&self.now(), consume, |rows| {
            if let Some(existing) =
                rows.iter().find(|r| r.kind == PENDING_ARCHIVE && r.id == thread).and_then(read_pending_archive)
                && !existing.token.is_empty()
            {
                token = Some(existing.token);
                return Ok::<_, anyhow::Error>((Vec::new(), Vec::new()));
            }
            let row = PendingArchiveRow {
                seq: next_archive_seq(rows),
                token: crate::board::random_id(),
                retry_at: String::new(),
            };
            token = Some(row.token.clone());
            Ok((
                vec![(PENDING_ARCHIVE.to_string(), thread.to_string(), Some(serde_json::to_string(&row)?))],
                Vec::new(),
            ))
        })??;
        Ok(token)
    }

    fn clear_pending_archive(&self, thread: &str, expected_token: &str) {
        self.pending_theme_archives.lock().unwrap_or_else(|e| e.into_inner()).remove(thread);
        let at = self.now();
        let cleared = self.store.board_theme_batch(&at, |rows| {
            let Some(existing) =
                rows.iter().find(|r| r.kind == PENDING_ARCHIVE && r.id == thread).and_then(read_pending_archive)
            else {
                return Ok::<_, std::convert::Infallible>(Vec::new());
            };
            if existing.token != expected_token {
                return Ok(Vec::new());
            }
            Ok(vec![(PENDING_ARCHIVE.to_string(), thread.to_string(), None)])
        });
        if let Err(e) = cleared {
            tracing::warn!(thread = %thread, "theme session: clearing archived thread {thread} failed: {e:#}");
        }
    }

    fn rotate_pending_archive(&self, thread: &str, expected_token: &str) {
        let at = self.now();
        let rotated = self.store.board_theme_batch(&at, |rows| {
            let Some(existing) =
                rows.iter().find(|r| r.kind == PENDING_ARCHIVE && r.id == thread).and_then(read_pending_archive)
            else {
                return Ok::<_, anyhow::Error>(Vec::new());
            };
            if existing.token != expected_token {
                return Ok(Vec::new());
            }
            let next =
                PendingArchiveRow { seq: next_archive_seq(rows), token: existing.token, retry_at: String::new() };
            Ok(vec![(PENDING_ARCHIVE.to_string(), thread.to_string(), Some(serde_json::to_string(&next)?))])
        });
        match rotated {
            Ok(Ok(_)) => {}
            Ok(Err(e)) | Err(e) => {
                tracing::warn!(thread = %thread, "theme session: rotating pending archive {thread} failed: {e:#}");
            }
        }
    }

    fn claim_archive(&self, thread: &str, token: &str) -> Result<Option<PendingArchiveRow>> {
        let Some(_guard) = self.store.try_archive_dispatch()? else { return Ok(None) };
        let at = self.now();
        let mut claimed = None;
        self.store.board_theme_batch(&at, |rows| {
            let Some(mut row) =
                rows.iter().find(|r| r.kind == PENDING_ARCHIVE && r.id == thread).and_then(read_pending_archive)
            else {
                return Ok::<_, anyhow::Error>(Vec::new());
            };
            if row.token != token || row.retry_at > at {
                return Ok(Vec::new());
            }
            row.token = crate::board::random_id();
            claimed = Some(row.clone());
            row.retry_at = crate::clock::iso(crate::clock::plus_minutes(self.clock.now(), 1.0));
            Ok(vec![(PENDING_ARCHIVE.to_string(), thread.to_string(), Some(serde_json::to_string(&row)?))])
        })??;
        Ok(claimed)
    }

    pub(crate) async fn archive_theme_thread(&self, thread: &str, cancelled: Option<&str>) {
        match self.queue_theme_archive(thread, cancelled.map(|id| (id, None))) {
            Ok(Some(token)) => self.try_theme_archive(thread, &token).await,
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(thread, "theme session: recording pending archive failed: {e:#}");
                if cancelled.is_none() {
                    self.pending_theme_archives.lock().unwrap_or_else(|e| e.into_inner()).insert(thread.to_string());
                }
            }
        }
    }

    async fn try_theme_archive(&self, thread: &str, token: &str) {
        let claim = match self.claim_archive(thread, token) {
            Ok(Some(claim)) => claim,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(thread, "theme session: claiming pending archive failed: {e:#}");
                return;
            }
        };
        let mut dispatch = None;
        let archive = async {
            if !claim.retry_at.is_empty() {
                let read = self.harness().read_thread(&ReadThread::latest(thread)).await?;
                if read.thread.id != thread {
                    return Err(HarnessError::Malformed("unexpected thread in archive check".into()));
                }
                if read.thread.archived == Some(true) {
                    return Ok(());
                }
            }
            dispatch = self.store.try_archive_dispatch().map_err(|e| HarnessError::Unavailable(e.to_string()))?;
            if dispatch.is_none() {
                return Err(HarnessError::Unavailable("another archive is in progress".into()));
            }
            self.harness()
                .archive_checked(thread, &mut |_, _| {
                    self.store.board_themes_all().is_ok_and(|rows| {
                        rows.iter()
                            .find(|r| r.kind == PENDING_ARCHIVE && r.id == thread)
                            .and_then(read_pending_archive)
                            .is_some_and(|row| row.token == claim.token && row.retry_at > self.now())
                    })
                })
                .await
        };
        match tokio::time::timeout(ARCHIVE_RETRY_TIMEOUT, archive).await {
            Ok(Ok(())) => self.clear_pending_archive(thread, &claim.token),
            Ok(Err(e)) if e.is_thread_not_found(thread) => self.clear_pending_archive(thread, &claim.token),
            Ok(Err(HarnessError::Tool(e))) if dispatch.is_some() => {
                tracing::debug!(thread, "theme session: archive refused: {e}");
                self.rotate_pending_archive(thread, &claim.token);
            }
            _ => tracing::warn!(thread, "theme session: archive unconfirmed, will check after the claim expires"),
        }
    }

    pub(crate) async fn retry_pending_theme_archives(&self) {
        let mem: Vec<String> =
            self.pending_theme_archives.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect();
        for thread in mem {
            if self.persist_pending_archive(&thread).is_ok() {
                self.pending_theme_archives.lock().unwrap_or_else(|e| e.into_inner()).remove(&thread);
            }
        }
        let now = self.now();
        let mut pending: Vec<_> = match self.store.board_themes_all() {
            Ok(rows) => rows
                .into_iter()
                .filter_map(|r| read_pending_archive(&r).filter(|a| a.retry_at <= now).map(|a| (a.seq, r.id, a.token)))
                .collect(),
            Err(e) => {
                tracing::warn!("theme session: reading pending archive retries failed: {e:#}");
                return;
            }
        };
        pending.sort();
        for (_, thread, token) in pending.into_iter().take(ARCHIVE_RETRY_BUDGET) {
            self.try_theme_archive(&thread, &token).await;
        }
    }

    pub(crate) fn bind_theme_session(&self, launch: &str, thread: &str, link: Option<&str>, at: &str) {
        let now = self.now();
        let bound = self.store.board_theme_batch(&now, |rows| {
            let writes = bind_session_write(rows, launch, thread, link, at)?
                .map(|(kind, id, data)| vec![(kind, id, Some(data))])
                .unwrap_or_default();
            Ok::<_, anyhow::Error>(writes)
        });
        match bound {
            Ok(Ok(_)) => {}
            Ok(Err(e)) | Err(e) => {
                tracing::warn!(thread, launch, "theme session: recording thread {thread} failed: {e:#}");
            }
        }
        self.changed();
    }

    pub(crate) fn fail_theme_session_launch(&self, launch: &str) {
        let found = self.store.board_themes_all().ok().and_then(|rows| {
            rows.iter()
                .filter_map(|r| read_session(r).map(|s| (r.id.clone(), s)))
                .find(|(_, s)| s.launch.as_deref() == Some(launch) && s.thread.is_none())
        });
        let Some((id, _)) = found else { return };
        let failed = self.update_session(&id, |s, _| {
            if let Some(t) = s.turns.first_mut() {
                t.status = TurnStatus::Failed;
            }
            Ok(())
        });
        if let Err(e) = failed {
            tracing::warn!("theme session {id}: recording its failed launch failed: {e:#}");
        }
        self.changed();
    }

    pub async fn theme_session_turn(&self, id: &str, body: &ThemeTurnBody) -> Result<ThemeSession> {
        let text = body.request.trim();
        if text.is_empty() {
            return Err(SessionError::Invalid("empty request".into()).into());
        }
        if text.chars().count() > crate::board::MAX_TEXT {
            return Err(SessionError::Invalid(format!("the request is over {} chars", crate::board::MAX_TEXT)).into());
        }
        let before = self.theme_session(id)?;
        let thread = before.thread.clone().ok_or_else(|| {
            SessionError::Busy("the session's thread has not started yet; send the change once it has".into())
        })?;
        if before.status.open() {
            return Err(
                SessionError::Busy("the agent is still working on the last change; wait for its reply".into()).into()
            );
        }
        let floor = match self
            .harness()
            .read_thread(&ReadThread {
                thread_id: thread.clone(),
                view: Some(View::Messages),
                limit: Some(1),
                max_chars_per_item: Some(1),
                ..ReadThread::default()
            })
            .await
        {
            Ok(r) => r.items.iter().filter_map(|i| i.position).max(),
            Err(e) if e.is_not_found() => {
                return Err(SessionError::Busy("the session's thread is gone; start a new session".into()).into());
            }
            Err(e) => return Err(anyhow!("reading the session's thread failed: {e}")),
        };
        let send_id = format!("inspan-theme-{}", crate::board::random_id());
        let at = self.now();
        let (message, _) = self
            .update_session(id, |s, rows| {
                if s.thread.as_deref() != Some(thread.as_str()) {
                    return Err(missing(id));
                }
                if s.open() {
                    return Err(SessionError::Busy(
                        "the agent is still working on the last change; wait for its reply".into(),
                    )
                    .into());
                }
                if s.turns.len() >= MAX_TURNS {
                    return Err(SessionError::Busy(format!(
                        "a theme session takes at most {MAX_TURNS} changes; start a new session"
                    ))
                    .into());
                }
                let start = match body.revision {
                    Some(n) => TurnStart::Revision(s.revisions.iter().find(|r| r.n == n).ok_or_else(|| {
                        anyhow::Error::from(SessionError::Invalid(format!("the session has no revision {n}")))
                    })?),
                    None => TurnStart::Latest,
                };
                let redact = self.redactor();
                let ids = crate::board_themes::ThemeIdMap::from_rows(rows, &redact);
                let base = s.based_on.as_deref().and_then(|b| {
                    let raw = ids.to_raw(b)?;
                    crate::board_themes::theme_exists(rows, raw).then(|| ids.to_public(raw, &redact))
                });
                let message = turn_brief(text, start, base.as_deref())?;
                let n = s.turns.last().map_or(1, |t| t.n + 1);
                s.turns.push(TurnRow {
                    n,
                    text: text.to_string(),
                    at: at.clone(),
                    status: TurnStatus::Running,
                    reply: None,
                    replied_at: None,
                    floor,
                    send: Some(send_id.clone()),
                    unsent: Some(message.clone()),
                });
                Ok((message, n))
            })?
            .0;
        self.changed();
        self.send_turn(id, &thread, &send_id, message).await?;
        self.theme_session(id)
    }

    async fn send_turn(&self, id: &str, thread: &str, send_id: &str, message: String) -> Result<()> {
        let send = Message {
            thread_id: thread.into(),
            message,
            delivery: Delivery::Queue,
            client_request_id: Some(send_id.into()),
        };
        let status = match self.harness().send(&send).await {
            Ok(()) => None,
            Err(HarnessError::Unavailable(why)) => {
                tracing::warn!(thread, "theme session {id}: T3 did not confirm the turn, keeping it to resend: {why}");
                return Ok(());
            }
            Err(e) if e.is_not_found() => Some(TurnStatus::Gone),
            Err(e) => {
                tracing::warn!(thread, "theme session {id}: sending the turn failed: {e}");
                Some(TurnStatus::Failed)
            }
        };
        self.update_session(id, |s, _| {
            if let Some(t) = s.turns.iter_mut().find(|t| t.send.as_deref() == Some(send_id)) {
                t.unsent = None;
                if let Some(st) = status {
                    t.status = st;
                }
            }
            Ok(())
        })?;
        self.changed();
        Ok(())
    }

    fn session_thread_for_delete(&self, id: &str) -> Result<Option<String>> {
        if !id_shape(id) {
            return Err(missing(id));
        }
        let rows = self.store.board_themes_all()?;
        let row = rows.iter().find(|r| r.kind == SESSION && r.id == id).ok_or_else(|| missing(id))?;
        let s = read_session(row).ok_or_else(|| missing(id))?;
        if let Some(t) = s.thread {
            return Ok(Some(t));
        }
        if let Some(launch) = s.launch.as_deref()
            && let Some((_, data)) = self.store.ask_of_request(launch)?
            && let Some(thread) = data["thread"].as_str().filter(|t| !t.is_empty())
        {
            return Ok(Some(thread.to_string()));
        }
        Ok(None)
    }

    pub async fn end_theme_session(&self, id: &str) -> Result<ThemeSessionDeleted> {
        let mut archived = None;
        loop {
            let thread = self.session_thread_for_delete(id)?;
            if let Some(t) = &thread
                && archived.as_deref() != Some(t.as_str())
            {
                match self.harness().organize(t, Organize::Archive).await {
                    Ok(()) => {}
                    Err(e) if e.is_not_found() => {}
                    Err(e) => return Err(anyhow!("archiving the session's thread failed, so the session stays: {e}")),
                }
                archived = Some(t.clone());
            }
            if self.drop_theme_session_if_archived(id, archived.as_deref())? {
                return Ok(ThemeSessionDeleted { deleted: id.to_string() });
            }
        }
    }

    async fn recover_launch(&self, id: &str, s: &SessionRow, timeout: bool) -> Result<bool> {
        let Some(launch) = s.launch.as_deref() else { return Ok(false) };
        if let Some((_, data)) = self.store.ask_of_request(launch)?
            && let Some(thread) = data["thread"].as_str().filter(|t| !t.is_empty())
        {
            let at = data["at"].as_str().map(str::to_string).unwrap_or_else(|| self.now());
            self.bind_theme_session(launch, thread, data["link"].as_str(), &at);
            return Ok(true);
        }
        if timeout {
            self.update_session(id, |s, _| {
                if let Some(t) = s.turns.first_mut().filter(|t| t.status == TurnStatus::Pending) {
                    t.status = TurnStatus::Failed;
                }
                Ok(())
            })?;
            self.changed();
            return Ok(false);
        }
        Ok(true)
    }

    pub async fn check_theme_sessions(&self, only: Option<&str>) -> Result<bool> {
        let _g = self.asks_lock.lock().await;
        let mut still_open = false;
        for (id, _, s) in self.session_rows()? {
            if only.is_some_and(|o| o != id) || !s.open() {
                continue;
            }
            let turn = s.last_turn().expect("an open session has a turn").clone();
            let age = self.mins(Some(&turn.at)).unwrap_or(0.0);
            let timeout = age >= self.config().board.ask_timeout_minutes as f64;
            let Some(thread) = s.thread.clone() else {
                still_open |= self.recover_launch(&id, &s, timeout).await?;
                continue;
            };
            if let (Some(send_id), Some(message)) = (&turn.send, &turn.unsent) {
                if !timeout {
                    self.send_turn(&id, &thread, send_id, message.clone()).await?;
                    still_open = true;
                    continue;
                }
                self.update_session(&id, |s, _| {
                    if let Some(t) = s.turns.iter_mut().find(|t| t.send.as_deref() == Some(send_id.as_str())) {
                        t.unsent = None;
                    }
                    Ok(())
                })?;
            }
            let read = ReadThread {
                thread_id: thread.clone(),
                view: Some(View::Messages),
                limit: Some(20),
                max_chars_per_item: Some(READ_CHARS),
                ..ReadThread::default()
            };
            let next = match self.harness().read_thread(&read).await {
                Ok(r) => {
                    let r = reading(r.thread, &r.items, turn.floor);
                    let busy = crate::wf::thread_is_busy(&r.thread);
                    let status = r.thread.status.as_str();
                    match (&r.reply, busy) {
                        (Some(text), false) if r.heard => Some((TurnStatus::Answered, Some(text.clone()))),
                        (None, false) if r.heard && ENDED_BADLY.contains(&status) => Some((TurnStatus::Failed, None)),
                        (None, false) if r.heard && age >= SILENT_MINUTES => Some((TurnStatus::NoAnswer, None)),
                        _ if timeout => Some((TurnStatus::TimedOut, None)),
                        _ => {
                            let waiting = crate::wf::thread_awaits_input(&r.thread);
                            let st = if waiting { TurnStatus::Waiting } else { TurnStatus::Running };
                            (st != turn.status).then_some((st, None))
                        }
                    }
                }
                Err(e) if e.is_not_found() => Some((TurnStatus::Gone, None)),
                Err(_) if timeout => Some((TurnStatus::TimedOut, None)),
                Err(e) => {
                    tracing::debug!(thread = %thread, "theme session {id}: reading its thread failed: {e}");
                    None
                }
            };
            let mut open = true;
            if let Some((status, reply)) = next {
                open = status.open();
                let now = self.now();
                let n = turn.n;
                self.update_session(&id, |s, _| {
                    if let Some(t) = s.turns.iter_mut().find(|t| t.n == n && t.status.open()) {
                        t.status = status;
                        if let Some(text) = &reply {
                            t.reply = Some(self.redact(text.clone()));
                            t.replied_at = Some(now.clone());
                        }
                    }
                    Ok(())
                })?;
                self.changed();
            }
            still_open |= open;
        }
        if only.is_none() {
            self.prune_theme_sessions().await?;
        }
        Ok(still_open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_never_splits_markdown() {
        crate::markdown::check::every_cut(REPLY_CAP, 3, |s| shown_reply(s, &|t| t, &|t| t));
    }
}
