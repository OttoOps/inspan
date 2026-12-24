use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::RestartView;
use crate::release::Version;
use crate::wf::Wf;

pub const PROGRESS_FILE: &str = "update-progress.json";
pub const ALREADY_UPDATING: &str = "already updating";
const LAUNCH_GRACE: Duration = Duration::from_secs(120);
const LAUNCH_DEADLINE: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_secs(1);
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
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum UpdateStage {
    Started,
    Downloading,
    Waiting,
    Restarting,
    Done,
    Failed,
    Cancelled,
}

impl UpdateStage {
    pub fn finished(self) -> bool {
        matches!(self, UpdateStage::Done | UpdateStage::Failed | UpdateStage::Cancelled)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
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
    #[serde(default)]
    pub automatic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub window_start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub next_step: Option<String>,
}

/// Why an update installed nothing, when `inspan update` in a terminal would stop for the same reason.
#[derive(Debug)]
pub(crate) struct Refusal {
    why: String,
    next_step: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. {}", self.why, self.next_step)
    }
}

impl std::error::Error for Refusal {}

pub(crate) fn refusal(why: impl Into<String>, next_step: impl Into<String>) -> anyhow::Error {
    Refusal { why: why.into(), next_step: next_step.into() }.into()
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateStarted {
    pub progress: UpdateProgress,
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateRefused {
    pub error: String,
    pub progress: Option<UpdateProgress>,
}

impl UpdateProgress {
    pub(crate) fn new(stage: UpdateStage, to: Option<String>) -> UpdateProgress {
        UpdateProgress {
            id: crate::board::random_id(),
            stage,
            from: Version::current().to_string(),
            to,
            error: None,
            note: None,
            at: jiff::Timestamp::now().to_string(),
            automatic: false,
            notes: None,
            window_start: None,
            next_step: None,
        }
    }

    fn fail(&mut self, e: &anyhow::Error) {
        self.stage = UpdateStage::Failed;
        let refusal = e.downcast_ref::<Refusal>();
        self.error = Some(refusal.map_or_else(|| format!("{e:#}"), |r| r.why.clone()));
        self.next_step = refusal.map(|r| r.next_step.clone());
    }

    fn cancellable(&self) -> bool {
        self.window_start.is_some()
            && matches!(self.stage, UpdateStage::Started | UpdateStage::Downloading | UpdateStage::Waiting)
    }

    fn age(&self) -> Option<Duration> {
        let at: jiff::Timestamp = self.at.parse().ok()?;
        let secs = jiff::Timestamp::now().duration_since(at).as_secs_f64();
        Some(Duration::from_secs_f64(secs.max(0.0)))
    }

    fn launching(&self) -> bool {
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
        last.fail(e);
        last.at = jiff::Timestamp::now().to_string();
        let own = |p: Option<&UpdateProgress>| p.is_some_and(|p| p.id == self.id && p.stage == UpdateStage::Started);
        if let Err(e) = write_progress_if(&self.state_dir, &last, own) {
            eprintln!("warn: could not record the update's progress: {e:#}");
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn automatic(&self) -> bool {
        self.last().automatic
    }

    pub fn target(&self) -> Option<Version> {
        self.last().to.as_deref().and_then(Version::parse)
    }

    pub fn cancel(&self, why: &str) {
        let mut last = self.last();
        if last.stage == UpdateStage::Cancelled {
            return;
        }
        last.stage = UpdateStage::Cancelled;
        last.note = Some(why.to_string());
        last.at = jiff::Timestamp::now().to_string();
        self.write(&last);
    }

    fn last(&self) -> std::sync::MutexGuard<'_, UpdateProgress> {
        self.last.lock().unwrap_or_else(|e| e.into_inner())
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
            Ok(()) if last.stage == UpdateStage::Cancelled => return,
            Ok(()) => last.stage = UpdateStage::Done,
            Err(e) if last.stage == UpdateStage::Done => last.error = Some(format!("{e:#}")),
            Err(e) => last.fail(e),
        }
        last.at = jiff::Timestamp::now().to_string();
        self.write(&last);
    }

    pub(crate) fn window(&self) -> Result<Option<jiff::Timestamp>> {
        self.last().window_start.as_deref().map(str::parse).transpose().context("invalid update window")
    }

    pub(crate) fn still_selected(&self) -> Result<bool> {
        let Some(start) = self.window()? else { return Ok(true) };
        let p = read_progress(&self.state_dir).context("the update selection is missing")?;
        if p.id != self.id || !p.cancellable() {
            return Ok(false);
        }
        if jiff::Timestamp::now().duration_since(start).as_secs() >= 3600 {
            self.cancel("The one-hour restart window ended. Choose another time to update.");
            return Ok(false);
        }
        Ok(true)
    }

    pub(crate) fn begin_switch(&self, want: &Version) -> Result<bool> {
        let mut last = self.last();
        let Some(start) = last.window_start.as_deref() else { return Ok(true) };
        if !last.cancellable() {
            return Ok(false);
        }
        let start = start.parse::<jiff::Timestamp>()?;
        let mut next = last.clone();
        next.stage = UpdateStage::Restarting;
        next.at = jiff::Timestamp::now().to_string();
        next.note = None;
        let committed = write_progress_if(&self.state_dir, &next, |current| {
            let now = jiff::Timestamp::now();
            now >= start
                && now.duration_since(start).as_secs() < 3600
                && current.is_some_and(|p| {
                    p.id == self.id
                        && p.cancellable()
                        && p.window_start == last.window_start
                        && p.to.as_deref() == Some(&want.to_string())
                })
        })?;
        if committed {
            *last = next;
        } else {
            drop(last);
            self.cancel("The selection or restart window changed. Check again before updating.");
        }
        Ok(committed)
    }

    fn write(&self, p: &UpdateProgress) {
        let allowed = |now: Option<&UpdateProgress>| {
            p.window_start.is_none()
                || now.is_some_and(|active| active.id == p.id && active.stage != UpdateStage::Cancelled)
        };
        if let Err(e) = write_progress_if(&self.state_dir, p, allowed) {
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
    pub automatic: bool,
}

impl UpdateJob {
    pub fn new(exe: PathBuf, state_dir: PathBuf, port: u16, id: &str, automatic: bool) -> UpdateJob {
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
        if automatic || crate::github_app::token_in_env() {
            args.push("--strict-provenance".to_string());
        }
        if crate::upgrade::update_loses_token() {
            args.push("--token-withheld".to_string());
        }
        let mut env: Vec<(String, String)> = PASSED_ENV
            .iter()
            .filter_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()).map(|v| (k.to_string(), v)))
            .collect();
        if automatic {
            // Empty values hide a token that systemd or launchd itself would hand to the job.
            env.extend(crate::github_app::TOKENS.map(|k| (k.to_string(), String::new())));
        }
        UpdateJob { exe, args, env, state_dir, cwd: std::env::current_dir().ok(), automatic }
    }

    pub fn started_by(&self) -> &'static str {
        if self.automatic { "by the service (autoUpdate)" } else { "from the board" }
    }
}

pub trait Launcher: Send + Sync {
    fn launch<'a>(&'a self, job: &'a UpdateJob) -> BoxFuture<'a, Result<()>>;

    fn unavailable<'a>(&'a self, _exe: &'a Path, _port: u16) -> BoxFuture<'a, Option<String>> {
        Box::pin(std::future::ready(None))
    }

    fn cannot_verify(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(std::future::ready(None))
    }
}

pub struct Detached;

impl Launcher for Detached {
    fn launch<'a>(&'a self, job: &'a UpdateJob) -> BoxFuture<'a, Result<()>> {
        Box::pin(crate::upgrade::launch_detached(job))
    }

    fn unavailable<'a>(&'a self, exe: &'a Path, port: u16) -> BoxFuture<'a, Option<String>> {
        Box::pin(crate::upgrade::cannot_update(exe, port))
    }

    fn cannot_verify(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(crate::upgrade::cannot_verify())
    }
}

pub struct Updater {
    pub(crate) state_dir: PathBuf,
    install_dir: Option<PathBuf>,
    pub(crate) port: u16,
    pub(crate) exe: PathBuf,
    pub(crate) launcher: Arc<dyn Launcher>,
    gate: tokio::sync::Mutex<()>,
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

fn log_end(before: Option<&UpdateProgress>, now: Option<&UpdateProgress>) {
    let Some(p) = now.filter(|p| p.automatic && p.stage.finished()) else { return };
    if before.is_none_or(|b| b.id != p.id || b.stage.finished()) {
        return;
    }
    let (from, to) = (p.from.as_str(), p.to.as_deref().unwrap_or("the latest release"));
    let told = [p.error.as_deref().or(p.note.as_deref()), p.next_step.as_deref()];
    let why = public_text(&told.into_iter().flatten().collect::<Vec<_>>().join(". "));
    match p.stage {
        UpdateStage::Failed => tracing::warn!(from, to, "the automatic update failed: {why}"),
        UpdateStage::Cancelled => tracing::info!(from, to, "the automatic update was cancelled: {why}"),
        _ => tracing::info!(from, to, "the automatic update finished {why}"),
    }
}

#[derive(Debug)]
pub enum StartRefused {
    Unavailable,
    Busy(Option<UpdateProgress>),
    Failed(String, Option<UpdateProgress>),
}

impl Wf {
    pub fn set_updater(&self, u: Updater) {
        *self.updater.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(u));
        self.watch_update();
    }

    pub(crate) fn updater(&self) -> Option<Arc<Updater>> {
        self.updater.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn update_progress(&self) -> Option<UpdateProgress> {
        progress(&self.updater()?.state_dir)
    }

    pub fn restart_view(&self) -> RestartView {
        let drain = crate::server::Grace::default().drain;
        RestartView {
            calls: self.drain.in_flight(),
            drain_secs: crate::upgrade::restart_drains().then_some(drain.as_secs()),
        }
    }

    pub(crate) fn update_running(&self) -> bool {
        self.updater().is_some_and(|u| crate::upgrade::update_lock_held(&u.state_dir).unwrap_or(false))
    }

    pub(crate) fn update_busy(&self) -> bool {
        let install = self.updater().and_then(|u| u.install_dir.clone());
        self.update_progress().is_some_and(|p| !p.stage.finished())
            || self.update_running()
            || install.is_some_and(|dir| crate::upgrade::update_lock_held(&dir).unwrap_or(false))
    }

    pub fn public_update_progress(&self) -> Option<UpdateProgress> {
        self.update_progress().map(|p| self.public(p))
    }

    fn public(&self, mut p: UpdateProgress) -> UpdateProgress {
        let clean = |t: String| public_text(&self.t3.redact(t));
        p.error = p.error.map(clean);
        p.note = p.note.map(clean);
        p.next_step = p.next_step.map(clean);
        let to = p.to.as_deref().and_then(Version::parse);
        p.notes = to.zip(crate::release::releases_url().ok()).map(|(v, from)| crate::release::notes_url(&from, &v));
        p
    }

    pub(crate) fn with_update_progress(&self, mut view: Value) -> Value {
        let Some(p) = self.public_update_progress() else { return view };
        match &mut view {
            Value::Object(m) => {
                m.insert("progress".into(), json!(p));
                view
            }
            _ => json!({ "progress": p }),
        }
    }

    pub async fn start_update(&self) -> Result<UpdateProgress, Box<StartRefused>> {
        self.start(None).await
    }

    pub(crate) async fn start(&self, automatic: Option<&Version>) -> Result<UpdateProgress, Box<StartRefused>> {
        self.launch_update(automatic, None).await
    }

    pub(crate) async fn start_selected(
        &self,
        selected: &Version,
        window: jiff::Timestamp,
    ) -> Result<UpdateProgress, Box<StartRefused>> {
        self.launch_update(None, Some((selected, window))).await
    }

    pub(crate) fn cancel_selected(&self, id: &str) -> Result<bool> {
        let Some(u) = self.updater() else { return Ok(false) };
        let _lock = progress_lock(&u.state_dir)?;
        let Some(mut selected) = read_progress(&u.state_dir).filter(|p| p.id == id && p.cancellable()) else {
            return Ok(false);
        };
        selected.stage = UpdateStage::Cancelled;
        selected.note = Some("Cancelled from Settings before installation.".into());
        selected.at = jiff::Timestamp::now().to_string();
        write_locked(&u.state_dir, &selected)?;
        drop(_lock);
        self.changed();
        Ok(true)
    }

    async fn launch_update(
        &self,
        automatic: Option<&Version>,
        selection: Option<(&Version, jiff::Timestamp)>,
    ) -> Result<UpdateProgress, Box<StartRefused>> {
        let selected = selection.map(|(version, _)| version);
        let u = self.updater().ok_or_else(|| Box::new(StartRefused::Unavailable))?;
        let shown = |p: Option<UpdateProgress>| p.map(|p| self.public(p));
        let Ok(_gate) = u.gate.try_lock() else {
            return Err(Box::new(StartRefused::Busy(shown(progress(&u.state_dir)))));
        };
        let dir = &u.state_dir;
        if let Some(version) = selected
            && !self.component_offered(version)
        {
            return Err(Box::new(StartRefused::Failed("Check again and review the current release.".into(), None)));
        }
        if automatic.is_none()
            && let Some(p) = progress(dir).filter(|p| p.automatic && p.stage == UpdateStage::Waiting)
        {
            if selected.is_some() {
                return Err(Box::new(StartRefused::Busy(shown(Some(p)))));
            }
            self.auto.stop_waiting(&p.id);
            return Ok(self.public(p));
        }
        let failed = |e: anyhow::Error| {
            Box::new(StartRefused::Failed(public_text(&self.t3.redact(format!("{e:#}"))), shown(progress(dir))))
        };
        let lock = crate::upgrade::try_lock_updates(dir).map_err(failed)?;
        let Some(lock) = lock else {
            return Err(Box::new(StartRefused::Busy(shown(progress(dir)))));
        };
        if let Some(install) = &u.install_dir
            && crate::upgrade::update_lock_held(install).map_err(failed)?
        {
            return Err(Box::new(StartRefused::Busy(shown(progress(dir)))));
        }
        if let Some(p) = read_progress(dir).filter(UpdateProgress::launching) {
            return Err(Box::new(StartRefused::Busy(shown(Some(p)))));
        }
        crate::release::releases_url().map_err(failed)?;
        let to = match automatic {
            Some(v) => {
                crate::auto_update::record_attempt(dir, v).map_err(failed)?;
                Some(v.clone())
            }
            None => selected.cloned().or_else(|| self.release.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        };
        let to = to.filter(|v| *v > Version::current()).map(|v| v.to_string());
        let mut started = UpdateProgress::new(UpdateStage::Started, to);
        started.automatic = automatic.is_some();
        started.window_start = selection.map(|(_, start)| start.to_string());
        write_progress(dir, &started).map_err(failed)?;
        drop(lock);
        self.changed();
        self.watch_update();
        let mut job = UpdateJob::new(u.exe.clone(), dir.clone(), u.port, &started.id, started.automatic);
        if let Some(version) = selected {
            job.args.extend(["--version".into(), version.tag()]);
            if !job.args.iter().any(|a| a == "--strict-provenance") {
                job.args.push("--strict-provenance".into());
            }
        }
        let launched = match tokio::time::timeout(LAUNCH_DEADLINE, u.launcher.launch(&job)).await {
            Ok(r) => r,
            Err(_) => Err(anyhow::anyhow!("the service manager did not answer in {}s", LAUNCH_DEADLINE.as_secs())),
        };
        if let Err(e) = launched {
            let mut why = started.clone();
            why.stage = UpdateStage::Failed;
            why.error = Some(format!("could not start the update: {e:#}"));
            why.at = jiff::Timestamp::now().to_string();
            let still_started =
                |p: Option<&UpdateProgress>| p.is_some_and(|p| p.id == started.id && p.stage == UpdateStage::Started);
            if let Ok(false) = write_progress_if(dir, &why, still_started) {
                self.changed();
                return Ok(self.public(read_progress(dir).filter(|p| p.id == started.id).unwrap_or(started)));
            }
            self.changed();
            let why = self.public(why);
            return Err(Box::new(StartRefused::Failed(why.error.clone().unwrap_or_default(), Some(why))));
        }
        Ok(started)
    }

    pub(crate) fn watch_update(&self) {
        if tokio::runtime::Handle::try_current().is_err() || self.update_watch.swap(true, Ordering::AcqRel) {
            return;
        }
        let me = self.me.clone();
        tokio::spawn(async move {
            let mut last = None;
            loop {
                let Some(wf) = me.upgrade() else { return };
                let now = wf.update_progress();
                if now != last {
                    log_end(last.as_ref(), now.as_ref());
                    wf.changed();
                    last = now.clone();
                }
                let settled =
                    |p: &Option<UpdateProgress>| p.as_ref().is_none_or(|p| p.stage.finished()) && !wf.update_running();
                if settled(&now) {
                    if let Some(u) = wf.updater()
                        && let Err(error) = crate::unridden::pair::settle(&u.state_dir, &u.exe).await
                    {
                        tracing::error!("could not settle the Local update: {error:#}");
                    }
                    wf.drain.release();
                    if let Some(local) = wf.unridden() {
                        local.clear_unused_runtimes().await;
                        local.resume_check();
                    }
                    wf.update_watch.store(false, Ordering::Release);
                    let again = wf.update_progress();
                    if again != last {
                        log_end(last.as_ref(), again.as_ref());
                        wf.changed();
                        last = again.clone();
                    }
                    if settled(&again) || wf.update_watch.swap(true, Ordering::AcqRel) {
                        return;
                    }
                }
                drop(wf);
                tokio::time::sleep(POLL).await;
            }
        });
    }
}

#[cfg(test)]
mod selected_release_tests {
    use super::*;

    fn selected(dir: &Path, start: jiff::Timestamp) -> (Reporter, Version) {
        let version = Version::parse("9.9.9").unwrap();
        let mut p = UpdateProgress::new(UpdateStage::Started, Some(version.to_string()));
        p.window_start = Some(start.to_string());
        write_progress(dir, &p).unwrap();
        let reporter = Reporter::new(dir.to_path_buf(), p.id);
        assert!(reporter.claim());
        (reporter, version)
    }

    #[test]
    fn a_restart_window_has_two_bounds_and_a_single_commit() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let now = jiff::Timestamp::now();
        let hour = jiff::SignedDuration::from_hours(1);
        let (early, v) = selected(dir, now + hour);
        assert!(!early.begin_switch(&v).unwrap());
        let (expired, _) = selected(dir, now - hour);
        assert!(!expired.still_selected().unwrap());
        assert!(!expired.begin_switch(&v).unwrap());
        assert_eq!(read_progress(dir).unwrap().stage, UpdateStage::Cancelled);
        let (active, _) = selected(dir, now);
        assert!(active.still_selected().unwrap());
        assert!(active.begin_switch(&v).unwrap());
        assert!(!active.begin_switch(&v).unwrap());
        assert_eq!(read_progress(dir).unwrap().stage, UpdateStage::Restarting);
    }

    #[test]
    fn a_changed_approval_cannot_be_used_or_overwritten_by_the_old_job() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let now = jiff::Timestamp::now();
        let (old, v) = selected(dir, now);
        let (new, _) = selected(dir, now);
        assert!(!old.still_selected().unwrap());
        assert!(!old.begin_switch(&v).unwrap());
        old.finish(&Ok(()));
        assert_eq!(read_progress(dir).unwrap().id, new.id());
        assert!(new.still_selected().unwrap());
        assert!(!new.begin_switch(&Version::parse("10.0.0").unwrap()).unwrap());
    }
}
