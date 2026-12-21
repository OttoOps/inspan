use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};

use crate::release::Version;

pub const PROGRESS_FILE: &str = "update-progress.json";
pub const ALREADY_UPDATING: &str = "already updating";
const LAUNCH_GRACE: Duration = Duration::from_secs(120);
pub const LAUNCH_DEADLINE: Duration = Duration::from_secs(60);
pub const POLL: Duration = Duration::from_secs(1);
const STOPPED: &str = "the update stopped before it reported how it ended";

const PASSED_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "INSPAN_CONFIG",
    "INSPAN_RELEASES_URL",
    "INSPAN_T3_BIN",
    "INSPAN_T3_ORIGIN",
    "INSPAN_GITHUB_APP",
    "INSPAN_TZ",
    "T3CODE_HOME",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GEMINI_HOME",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "GH_CONFIG_DIR",
];

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum UpdateStage {
    Started,
    Downloading,
    Restarting,
    Done,
    Failed,
}

impl UpdateStage {
    pub fn finished(self) -> bool {
        matches!(self, UpdateStage::Done | UpdateStage::Failed)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    #[serde(default)]
    pub id: String,
    pub stage: UpdateStage,
    pub from: String,
    pub to: Option<String>,
    pub error: Option<String>,
    pub note: Option<String>,
    pub at: String,
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateStarted {
    pub progress: UpdateProgress,
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateRefused {
    pub error: String,
    pub progress: Option<UpdateProgress>,
}

impl UpdateProgress {
    pub fn new(stage: UpdateStage, to: Option<String>) -> UpdateProgress {
        UpdateProgress {
            id: crate::platform::random_id(),
            stage,
            from: Version::current().to_string(),
            to,
            error: None,
            note: None,
            at: jiff::Timestamp::now().to_string(),
        }
    }

    fn age(&self) -> Option<Duration> {
        let at: jiff::Timestamp = self.at.parse().ok()?;
        let secs = jiff::Timestamp::now().duration_since(at).as_secs_f64();
        Some(Duration::from_secs_f64(secs.max(0.0)))
    }

    pub fn launching(&self) -> bool {
        self.stage == UpdateStage::Started && self.age().is_some_and(|a| a < LAUNCH_GRACE)
    }

    fn stopped(mut self) -> UpdateProgress {
        self.stage = UpdateStage::Failed;
        self.error = Some(STOPPED.to_string());
        self
    }
}

pub fn progress_path(state_dir: &Path) -> PathBuf {
    state_dir.join(PROGRESS_FILE)
}

pub fn read_progress(state_dir: &Path) -> Option<UpdateProgress> {
    let text = std::fs::read(progress_path(state_dir)).ok()?;
    serde_json::from_slice(&text).ok()
}

fn progress_lock(state_dir: &Path) -> Result<std::fs::File> {
    std::fs::create_dir_all(state_dir).with_context(|| format!("creating {}", state_dir.display()))?;
    let path = state_dir.join(format!("{PROGRESS_FILE}.lock"));
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    f.lock().with_context(|| format!("locking {}", path.display()))?;
    Ok(f)
}

pub fn write_progress(state_dir: &Path, p: &UpdateProgress) -> Result<()> {
    write_progress_if(state_dir, p, |_| true).map(|_| ())
}

pub fn write_progress_if(
    state_dir: &Path,
    p: &UpdateProgress,
    when: impl FnOnce(Option<&UpdateProgress>) -> bool,
) -> Result<bool> {
    let lock = progress_lock(state_dir)?;
    let wrote = when(read_progress(state_dir).as_ref()) && write_locked(state_dir, p).map(|_| true)?;
    let _ = lock.unlock();
    Ok(wrote)
}

fn write_locked(state_dir: &Path, p: &UpdateProgress) -> Result<()> {
    let file = progress_path(state_dir);
    let staged = state_dir.join(format!("{PROGRESS_FILE}.{}", std::process::id()));
    std::fs::write(&staged, serde_json::to_vec(p)?).with_context(|| format!("writing {}", staged.display()))?;
    std::fs::rename(&staged, &file).with_context(|| format!("writing {}", file.display()))
}

pub fn progress(state_dir: &Path) -> Option<UpdateProgress> {
    let p = read_progress(state_dir)?;
    if p.stage.finished() || p.launching() {
        return Some(p);
    }
    match crate::upgrade::try_lock_updates(state_dir) {
        Ok(Some(_free)) => match read_progress(state_dir) {
            Some(now) if now.stage.finished() || now.launching() => Some(now),
            Some(now) => Some(now.stopped()),
            None => Some(p.stopped()),
        },
        Ok(None) | Err(_) => Some(p),
    }
}

fn without_url_secrets(text: &str) -> String {
    let ends_url = |c: char| c.is_whitespace() || matches!(c, '<' | '>');
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let url_end = tail.find(ends_url).unwrap_or(tail.len());
        let (url, after) = tail.split_at(url_end);
        let (url, kept_tail) = match url.find(['?', '#']) {
            Some(q) => {
                let tail = url[q..].trim_end_matches([')', ']', '.', ',', ';', ':', '"', '\'', '`']);
                (&url[..q], &url[q + tail.len()..])
            }
            None => (url, ""),
        };
        let host_end = url.find('/').unwrap_or(url.len());
        let host = &url[..host_end];
        out.push_str(host.rsplit_once('@').map_or(host, |(_, h)| h));
        out.push_str(&url[host_end..]);
        out.push_str(kept_tail);
        rest = after;
    }
    out.push_str(rest);
    out
}

pub fn public_text(text: &str) -> String {
    let out = crate::github_app::redact(&without_url_secrets(text));
    match crate::platform::home_dir().map(|h| h.display().to_string()).filter(|h| h.len() > 1) {
        Some(home) => out.replace(&home, "~"),
        None => out,
    }
}

pub struct Reporter {
    state_dir: PathBuf,
    id: String,
    last: Mutex<UpdateProgress>,
}

impl Reporter {
    pub fn new(state_dir: PathBuf, id: String) -> Reporter {
        let mut last = read_progress(&state_dir)
            .filter(|p| p.id == id)
            .unwrap_or_else(|| UpdateProgress::new(UpdateStage::Started, None));
        last.id = id.clone();
        Reporter { state_dir, id, last: Mutex::new(last) }
    }

    pub fn claim(&self) -> bool {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = last.clone();
        next.stage = UpdateStage::Downloading;
        next.at = jiff::Timestamp::now().to_string();
        let own = |p: Option<&UpdateProgress>| p.is_some_and(|p| p.id == self.id && p.launching());
        match write_progress_if(&self.state_dir, &next, own) {
            Ok(won) => {
                if won {
                    *last = next;
                }
                won
            }
            Err(e) => {
                eprintln!("warn: could not record the update's progress: {e:#}");
                false
            }
        }
    }

    pub fn fail_unclaimed(&self, e: &anyhow::Error) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.stage = UpdateStage::Failed;
        last.error = Some(format!("{e:#}"));
        last.at = jiff::Timestamp::now().to_string();
        let own = |p: Option<&UpdateProgress>| p.is_some_and(|p| p.id == self.id && p.stage == UpdateStage::Started);
        if let Err(e) = write_progress_if(&self.state_dir, &last, own) {
            eprintln!("warn: could not record the update's progress: {e:#}");
        }
    }

    pub fn stage(&self, stage: UpdateStage, to: &Version) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.stage = stage;
        last.to = Some(to.to_string());
        last.at = jiff::Timestamp::now().to_string();
        self.write(&last);
    }

    pub fn note(&self, note: impl Into<String>) {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).note = Some(note.into());
    }

    pub fn finish(&self, r: &Result<()>) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        match r {
            Ok(()) => last.stage = UpdateStage::Done,
            Err(e) if last.stage == UpdateStage::Done => last.error = Some(format!("{e:#}")),
            Err(e) => {
                last.stage = UpdateStage::Failed;
                last.error = Some(format!("{e:#}"));
            }
        }
        last.at = jiff::Timestamp::now().to_string();
        self.write(&last);
    }

    fn write(&self, p: &UpdateProgress) {
        if let Err(e) = write_progress(&self.state_dir, p) {
            eprintln!("warn: could not record the update's progress: {e:#}");
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdateJob {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub state_dir: PathBuf,
    pub cwd: Option<PathBuf>,
}

impl UpdateJob {
    pub fn new(exe: PathBuf, state_dir: PathBuf, port: u16, id: &str) -> UpdateJob {
        let args = vec![
            "update".to_string(),
            "--port".to_string(),
            port.to_string(),
            "--state-dir".to_string(),
            state_dir.display().to_string(),
            "--progress".to_string(),
            id.to_string(),
        ];
        let mut args = args;
        if ["GH_TOKEN", "GITHUB_TOKEN"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty())) {
            args.push("--strict-provenance".to_string());
        }
        let env = PASSED_ENV
            .iter()
            .filter_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()).map(|v| (k.to_string(), v)))
            .collect();
        UpdateJob { exe, args, env, state_dir, cwd: std::env::current_dir().ok() }
    }
}

pub trait Launcher: Send + Sync {
    fn launch<'a>(&'a self, job: &'a UpdateJob) -> BoxFuture<'a, Result<()>>;
}

pub struct Detached;

impl Launcher for Detached {
    fn launch<'a>(&'a self, job: &'a UpdateJob) -> BoxFuture<'a, Result<()>> {
        Box::pin(crate::upgrade::launch_detached(job))
    }
}

pub struct Updater {
    pub state_dir: PathBuf,
    pub install_dir: Option<PathBuf>,
    pub port: u16,
    pub exe: PathBuf,
    pub launcher: Arc<dyn Launcher>,
    pub gate: tokio::sync::Mutex<()>,
}

impl Updater {
    pub fn new(state_dir: PathBuf, port: u16, exe: PathBuf, launcher: Arc<dyn Launcher>) -> Updater {
        let state_dir = std::path::absolute(&state_dir).unwrap_or(state_dir);
        Updater { state_dir, install_dir: None, port, exe, launcher, gate: tokio::sync::Mutex::new(()) }
    }

    pub fn also_lock(mut self, install_dir: PathBuf) -> Updater {
        let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        if canonical(&install_dir) != canonical(&self.state_dir) {
            self.install_dir = Some(install_dir);
        }
        self
    }
}

#[derive(Debug)]
pub enum StartRefused {
    Unavailable,
    Busy(Option<UpdateProgress>),
    Failed(String, Option<UpdateProgress>),
}
