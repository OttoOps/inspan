use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::board_update::{StartRefused, UpdateStage, public_text};
use crate::release::Version;
use crate::wf::Wf;

pub mod offer;

pub const TRIED_FILE: &str = "auto-update.json";
const RETRY: Duration = Duration::from_secs(1);
const RECHECK: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(300) };

#[derive(Serialize, Deserialize, Default)]
struct Attempts {
    tried: Vec<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum AutoUpdate {
    Ready,
    Waiting,
    Tried,
    Unavailable { reason: String },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MayRestart {
    Go,
    Wait,
    Cancel,
}

enum Next {
    Look,
    WaitForLookup,
    Follow(Version),
}

#[derive(Default)]
pub(crate) struct State {
    found: watch::Sender<Option<Version>>,
    shown: Mutex<Option<(Version, AutoUpdate)>>,
    stop_waiting: Mutex<Option<String>>,
    offer: offer::State,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    pub(crate) fn stop_waiting(&self, id: &str) {
        *locked(&self.stop_waiting) = Some(id.to_string());
    }
}

pub fn tried_path(state_dir: &Path) -> PathBuf {
    state_dir.join(TRIED_FILE)
}

fn read(state_dir: &Path) -> Result<Vec<String>> {
    let path = tried_path(state_dir);
    match std::fs::read(&path) {
        Ok(text) => {
            let attempts: Attempts =
                serde_json::from_slice(&text).with_context(|| format!("reading {}", path.display()))?;
            Ok(attempts.tried)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn write(state_dir: &Path, tried: Vec<String>) -> Result<()> {
    std::fs::create_dir_all(state_dir).with_context(|| format!("creating {}", state_dir.display()))?;
    let path = tried_path(state_dir);
    let staged = state_dir.join(format!("{TRIED_FILE}.{}", std::process::id()));
    let save = || {
        let mut f = std::fs::File::create(&staged)?;
        f.write_all(&serde_json::to_vec(&Attempts { tried })?)?;
        f.sync_all()?;
        std::fs::rename(&staged, &path)
    };
    save().with_context(|| format!("writing {}", path.display()))
}

pub fn was_tried(state_dir: &Path, v: &Version) -> Result<bool> {
    Ok(read(state_dir)?.contains(&v.to_string()))
}

pub(crate) fn mark_tried(state_dir: &Path, v: &Version) -> Result<()> {
    let mut tried = read(state_dir)?;
    if !tried.contains(&v.to_string()) {
        tried.push(v.to_string());
        write(state_dir, tried)?;
    }
    Ok(())
}

pub(crate) fn record_attempt(state_dir: &Path, v: &Version) -> Result<()> {
    ensure!(!was_tried(state_dir, v)?, "inspan {v} was already tried automatically");
    mark_tried(state_dir, v)
}

pub(crate) fn forget(state_dir: &Path, v: &Version) -> Result<()> {
    let mut tried = read(state_dir)?;
    let before = tried.len();
    tried.retain(|t| *t != v.to_string());
    if tried.len() < before { write(state_dir, tried) } else { Ok(()) }
}

/// Moves the attempt the service recorded for `seen` to `want`, the release the update found.
/// False when `want` already had its automatic attempt.
pub(crate) fn settle_attempt(
    state_dir: &Path,
    seen: Option<&Version>,
    want: &Version,
    current: &Version,
) -> Result<bool> {
    if seen == Some(want) {
        return Ok(true);
    }
    let fresh = want <= current || !was_tried(state_dir, want)?;
    if want > current && fresh {
        mark_tried(state_dir, want)?;
    }
    if let Some(seen) = seen.filter(|s| *s > current) {
        forget(state_dir, seen)?;
    }
    Ok(fresh)
}

async fn next_lookup(found: &mut watch::Receiver<Option<Version>>) {
    if found.changed().await.is_err() {
        std::future::pending().await
    }
}

impl Wf {
    pub(crate) fn release_found(&self, v: Version) {
        self.set_release(v.clone());
        self.auto.found.send_replace(Some(v));
    }

    fn show_automatic(&self, next: Option<(Version, AutoUpdate)>) -> bool {
        let mut shown = locked(&self.auto.shown);
        if *shown == next {
            return false;
        }
        *shown = next;
        drop(shown);
        self.changed();
        true
    }

    pub(crate) fn automatic_view(&self, latest: &Version) -> Option<AutoUpdate> {
        if !self.config().installs_releases() || *latest <= Version::current() {
            return None;
        }
        let (_, shown) = locked(&self.auto.shown).clone().filter(|(v, _)| v == latest)?;
        let tried = || self.updater().is_some_and(|u| was_tried(&u.state_dir, latest).unwrap_or(false));
        Some(match shown {
            AutoUpdate::Unavailable { reason } => {
                AutoUpdate::Unavailable { reason: public_text(&self.t3.redact(reason)) }
            }
            _ if tried() => AutoUpdate::Tried,
            shown => shown,
        })
    }

    pub(crate) fn automatic_update_called_off(&self) -> bool {
        let running = self.update_progress().filter(|p| p.automatic && !p.stage.finished());
        running.is_some_and(|p| locked(&self.auto.stop_waiting).as_ref() != Some(&p.id))
            && !self.config().installs_releases()
    }

    pub fn may_restart(&self, id: &str) -> Option<MayRestart> {
        let p = self.update_progress().filter(|p| p.id == id && !p.stage.finished())?;
        if p.automatic {
            if locked(&self.auto.stop_waiting).as_deref() == Some(id) {
                return Some(MayRestart::Go);
            }
            if !self.config().installs_releases() {
                return Some(MayRestart::Cancel);
            }
        } else {
            let start = p.window_start?.parse::<jiff::Timestamp>().ok()?;
            let now = jiff::Timestamp::now();
            if now < start || now.duration_since(start).as_secs() >= 3600 || !self.update_running() {
                return Some(MayRestart::Cancel);
            }
        }
        if !self.drain.hold_if_quiet() {
            return Some(MayRestart::Wait);
        }
        self.watch_update();
        Some(MayRestart::Go)
    }

    pub(crate) async fn install_releases(&self) {
        let mut config = self.config_changes();
        let mut found = self.auto.found.subscribe();
        let mut next = Next::Look;
        loop {
            if config.wait_for(|c| c.installs_releases()).await.is_err() {
                return;
            }
            let install = tokio::select! {
                biased;
                off = config.wait_for(|c| !c.installs_releases()) => match off {
                    Ok(_) => None,
                    Err(_) => return,
                },
                v = self.next_install(&mut found, next) => Some(v),
            };
            next = match install {
                Some(v) => self.install(v).await,
                None => {
                    if matches!(*locked(&self.auto.shown), Some((_, AutoUpdate::Waiting))) {
                        tracing::info!("the waiting automatic update was cancelled: automatic updates are off");
                    }
                    self.show_automatic(None);
                    Next::Look
                }
            };
        }
    }

    async fn next_install(&self, found: &mut watch::Receiver<Option<Version>>, next: Next) -> Version {
        let mut started = None;
        match next {
            Next::Look => {}
            Next::WaitForLookup => next_lookup(found).await,
            Next::Follow(v) => started = Some(v),
        }
        loop {
            let latest = found.borrow_and_update().clone().filter(|v| *v > Version::current());
            let Some(v) = latest else {
                self.show_automatic(None);
                next_lookup(found).await;
                continue;
            };
            let follow = started.take().filter(|s| *s == v).map(|_| AutoUpdate::Tried);
            if let Some(why) = self.no_automatic_install(&v).await.or(follow) {
                let tried = why == AutoUpdate::Tried;
                self.show_automatic(Some((v.clone(), why)));
                let recheck = async {
                    if tried {
                        let reason = self.called_off(&v).await;
                        self.show_automatic(Some((v.clone(), AutoUpdate::Unavailable { reason })));
                    }
                    tokio::time::sleep(RECHECK).await;
                };
                tokio::select! {
                    () = next_lookup(found) => {}
                    () = recheck => {}
                }
                continue;
            }
            let calls = self.drain.in_flight();
            if calls > 0 || self.update_busy() {
                if self.show_automatic(Some((v.clone(), AutoUpdate::Waiting))) {
                    tracing::info!(version = %v, calls, "an automatic update waits for running tool calls or another update");
                }
            } else {
                self.show_automatic(Some((v.clone(), AutoUpdate::Ready)));
            }
            tokio::select! {
                biased;
                () = next_lookup(found) => {}
                () = self.quiet() => return v,
            }
        }
    }

    async fn no_automatic_install(&self, v: &Version) -> Option<AutoUpdate> {
        if self.unridden().is_some_and(|m| m.testing_pair()) {
            return Some(AutoUpdate::Unavailable {
                reason: "Local is checking its new worker. The update installs after the check finishes.".into(),
            });
        }
        let Some(u) = self.updater() else {
            let reason = "this service has no fixed port, so it cannot check an update".to_string();
            return Some(AutoUpdate::Unavailable { reason });
        };
        match was_tried(&u.state_dir, v) {
            Ok(true) => return Some(AutoUpdate::Tried),
            Ok(false) => {}
            Err(e) => return Some(AutoUpdate::Unavailable { reason: format!("{e:#}") }),
        }
        let reason = match u.launcher.unavailable(&u.exe, u.port).await {
            Some(reason) => reason,
            None => u.launcher.cannot_verify().await?,
        };
        Some(AutoUpdate::Unavailable { reason })
    }

    /// Why the running update to `v` ended without an attempt. Never returns when it ends another way.
    async fn called_off(&self, v: &Version) -> String {
        while self.update_busy() {
            tokio::time::sleep(RETRY).await;
        }
        let untried = |v: &Version| self.updater().is_some_and(|u| matches!(was_tried(&u.state_dir, v), Ok(false)));
        let ended = self.update_progress().filter(|p| p.stage == UpdateStage::Cancelled);
        let reached = ended.as_ref().and_then(|p| Version::parse(p.to.as_deref()?));
        match ended {
            Some(p) if untried(v) && reached.is_some_and(|to| to >= *v && untried(&to)) => p.note.unwrap_or_default(),
            _ => std::future::pending().await,
        }
    }

    async fn quiet(&self) {
        loop {
            self.drain.quiet().await;
            if !self.update_busy() {
                return;
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn install(&self, v: Version) -> Next {
        match self.start(Some(&v)).await.map_err(|e| *e) {
            Ok(_) => {
                tracing::info!(version = %v, "started an automatic update (autoUpdate)");
                Next::Follow(v)
            }
            Err(StartRefused::Busy(_)) => {
                tokio::time::sleep(RETRY).await;
                Next::Look
            }
            Err(StartRefused::Unavailable) => Next::WaitForLookup,
            Err(StartRefused::Failed(why, _)) => {
                tracing::warn!(version = %v, "the automatic update did not start: {why}");
                Next::WaitForLookup
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::{Router, response::Redirect, routing::get};
    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};

    use crate::board_update::{Launcher, UpdateJob, Updater, read_progress, write_progress};
    use crate::config::Config;
    use crate::store::Store;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[derive(Default)]
    struct Fakes {
        jobs: Mutex<Vec<UpdateJob>>,
        unavailable: Option<&'static str>,
        cannot_verify: Mutex<Option<&'static str>>,
        calls_off: Option<&'static str>,
        asked: AtomicUsize,
    }

    impl Launcher for Fakes {
        fn launch<'a>(&'a self, job: &'a UpdateJob) -> BoxFuture<'a, Result<()>> {
            locked(&self.jobs).push(job.clone());
            if let Some(why) = self.calls_off {
                called_off(&job.state_dir, "99.0.0", why);
            }
            Box::pin(async { Ok(()) })
        }

        fn unavailable<'a>(&'a self, _exe: &'a Path, _port: u16) -> BoxFuture<'a, Option<String>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { self.unavailable.map(String::from) })
        }

        fn cannot_verify(&self) -> BoxFuture<'_, Option<String>> {
            Box::pin(async { locked(&self.cannot_verify).map(String::from) })
        }
    }

    fn called_off(dir: &Path, found: &str, why: &str) {
        forget(dir, &v(found)).unwrap();
        let mut p = read_progress(dir).unwrap();
        (p.to, p.note, p.stage) = (Some(found.into()), Some(why.into()), UpdateStage::Cancelled);
        write_progress(dir, &p).unwrap();
    }

    struct Source {
        latest: Arc<Mutex<String>>,
        releases: String,
    }

    impl Source {
        async fn publishing(version: &str) -> Source {
            let latest = Arc::new(Mutex::new(version.to_string()));
            let now = latest.clone();
            let app = Router::new().route(
                "/latest",
                get(move || {
                    let to = format!("/tag/v{}", locked(&now));
                    async move { Redirect::temporary(&to) }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let releases = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            Source { latest, releases }
        }

        fn publish(&self, version: &str) {
            *locked(&self.latest) = version.to_string();
        }
    }

    struct Service {
        wf: Arc<Wf>,
        launcher: Arc<Fakes>,
        dir: PathBuf,
        running: tokio::task::JoinHandle<()>,
    }

    impl Drop for Service {
        fn drop(&mut self) {
            self.running.abort();
        }
    }

    fn settings(update_check: bool, auto_update: bool) -> Arc<Config> {
        Arc::new(Config { update_check, auto_update, ..Config::default() })
    }

    impl Service {
        fn start(source: &Source, dir: &Path, config: Arc<Config>, launcher: Fakes) -> Service {
            Service::over(Arc::new(Store::open_memory().unwrap()), source, dir, config, launcher)
        }

        fn over(store: Arc<Store>, source: &Source, dir: &Path, config: Arc<Config>, launcher: Fakes) -> Service {
            let wf = Wf::new(
                store,
                Arc::new(crate::fake::FakeT3::default()),
                Arc::new(crate::clock::FakeClock::at("2026-12-22T10:00:00Z")),
                config,
                Arc::new(crate::fake::FakeRemotes::default()),
                Arc::new(crate::fake::FakeGitHub::default()),
                Arc::new(crate::fake::FakeGitLab::default()),
                Arc::new(crate::upstream::UpstreamManager::empty()),
            );
            let launcher = Arc::new(launcher);
            wf.set_updater(Updater::new(dir.to_path_buf(), 47999, "/opt/inspan/bin/inspan".into(), launcher.clone()));
            let (follower, state, releases) = (wf.clone(), dir.to_path_buf(), source.releases.clone());
            let running = tokio::spawn(async move {
                crate::release::watch::follow(&follower, &state, &releases, None).await;
            });
            wf.release_refresh.notify_one();
            Service { wf, launcher, dir: dir.to_path_buf(), running }
        }

        fn jobs(&self) -> usize {
            locked(&self.launcher.jobs).len()
        }

        fn set(&self, config: Arc<Config>) {
            self.wf.config.send_replace(config);
        }

        async fn publish(&self, config: Arc<Config>) {
            let lock = self.wf.config_publish_lock.lock().await;
            self.wf.publish_config_locked(&lock, config);
        }

        fn offer(&self) -> Value {
            serde_json::to_value(self.wf.service_state()).unwrap()["autoUpdateOffer"].clone()
        }

        fn answer(&self) -> Option<String> {
            self.wf.store.meta_get("auto_update_offer").unwrap()
        }

        fn asked(&self) -> usize {
            self.launcher.asked.load(Ordering::SeqCst)
        }

        async fn never_offered(&self) {
            tokio::time::sleep(RECHECK * 4).await;
            assert_eq!(self.offer(), Value::Null);
        }

        fn automatic(&self) -> Value {
            self.wf.update_view()["automatic"].clone()
        }

        fn child_wrote(&self, stage: UpdateStage) {
            let mut p = read_progress(&self.dir).unwrap();
            p.stage = stage;
            p.at = jiff::Timestamp::now().to_string();
            write_progress(&self.dir, &p).unwrap();
        }

        async fn until(&self, what: &str, done: impl Fn(&Service) -> bool) {
            let wait = async {
                while !done(self) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            };
            let waited = tokio::time::timeout(Duration::from_secs(20), wait).await;
            assert!(waited.is_ok(), "{what}: {}", self.wf.update_view());
        }

        async fn until_offered(&self, version: &str) {
            self.until("offered", |s| s.wf.update_view()["latest"] == version).await;
        }

        async fn stays_at(&self, jobs: usize) {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            assert_eq!(self.jobs(), jobs, "{}", self.wf.update_view());
        }
    }

    #[tokio::test]
    async fn a_new_release_is_installed_by_itself_and_recorded_before_the_update_starts() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        s.until("installed", |s| s.jobs() == 1).await;
        assert!(locked(&s.launcher.jobs)[0].automatic);
        assert!(locked(&s.launcher.jobs)[0].args.contains(&"--strict-provenance".to_string()));
        for token in crate::github_app::TOKENS {
            assert!(locked(&s.launcher.jobs)[0].env.contains(&(token.to_string(), String::new())));
        }
        let p = read_progress(dir.path()).unwrap();
        assert_eq!((p.stage, p.to.as_deref(), p.automatic), (UpdateStage::Started, Some("99.0.0"), true));
        assert!(was_tried(dir.path(), &v("99.0.0")).unwrap());
        s.stays_at(1).await;
    }

    #[tokio::test]
    async fn without_the_setting_a_release_is_only_offered_until_the_setting_goes_on() {
        assert!(!Config::default().auto_update);
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), Arc::new(Config::default()), Fakes::default());
        s.until_offered("99.0.0").await;
        s.stays_at(0).await;
        let view = s.wf.update_view();
        assert_eq!((&view["available"], &view["automatic"]), (&Value::Bool(true), &Value::Null), "{view}");
        s.set(settings(true, true));
        s.until("installed without a restart", |s| s.jobs() == 1).await;
    }

    #[tokio::test]
    async fn a_local_check_holds_an_update_back_only_while_it_runs() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        crate::unridden::pair::tests::leave_check(dir.path(), true);
        let s = Service::start(&source, dir.path(), settings(true, false), Fakes::default());
        let exe = dir.path().join("inspan");
        crate::fake::write_executable(&exe, &format!("#!/bin/sh\necho 'inspan {}'\n", env!("CARGO_PKG_VERSION")));
        s.wf.set_updater(Updater::new(s.dir.clone(), 47999, exe, s.launcher.clone()));
        s.wf.set_unridden(crate::unridden::Manager::new(dir.path().join("unridden")));
        s.set(settings(true, true));
        s.until("unavailable", |s| s.automatic()["state"] == "unavailable").await;
        let reason = s.automatic()["reason"].clone();
        assert!(reason.as_str().unwrap().contains("Local is checking its new worker"), "{reason}");
        let host = async || serde_json::to_value(s.wf.components().await).unwrap()["components"][0].clone();
        assert!(!s.wf.component_offered(&v("99.0.0")));
        assert_eq!(host().await["action"], "blocked");
        s.stays_at(0).await;

        crate::unridden::pair::tests::leave_check(dir.path(), false);
        assert!(s.wf.component_offered(&v("99.0.0")));
        assert_eq!(host().await["action"], "update");
        s.until("installed while the check waits", |s| s.jobs() == 1).await;
    }

    #[tokio::test]
    async fn an_older_release_is_never_installed() {
        let (source, dir) = (Source::publishing("0.0.1").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        s.until("looked up", |s| !s.wf.update_view().is_null()).await;
        s.stays_at(0).await;
        assert_eq!(s.automatic(), Value::Null);
    }

    #[tokio::test]
    async fn a_tool_call_in_flight_delays_the_update_and_the_board_shows_it_waiting() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        let calls = [s.wf.drain.admit().unwrap(), s.wf.drain.admit().unwrap()];
        s.until("waiting", |s| s.automatic()["state"] == "waiting").await;
        let [first, second] = calls;
        drop(first);
        s.stays_at(0).await;
        assert_eq!(s.automatic()["state"], "waiting");
        assert!(!was_tried(dir.path(), &v("99.0.0")).unwrap(), "a wait is not an attempt");
        drop(second);
        s.until("installed", |s| s.jobs() == 1).await;
    }

    #[tokio::test]
    async fn turning_either_setting_off_cancels_a_waiting_update() {
        for off in [settings(true, false), settings(false, true)] {
            let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
            let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
            let call = s.wf.drain.admit().unwrap();
            s.until("waiting", |s| s.automatic()["state"] == "waiting").await;
            s.set(off);
            s.until("cancelled", |s| locked(&s.wf.auto.shown).is_none()).await;
            drop(call);
            s.stays_at(0).await;
            assert!(s.automatic().is_null());
            assert!(!was_tried(dir.path(), &v("99.0.0")).unwrap());
        }
    }

    #[tokio::test]
    async fn a_failed_release_gets_one_automatic_attempt_across_a_restart_and_a_later_one_is_installed() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        s.until("installed", |s| s.jobs() == 1).await;
        s.child_wrote(UpdateStage::Failed);
        s.wf.release_refresh.notify_one();
        s.until("tried", |s| s.automatic()["state"] == "tried").await;
        s.stays_at(1).await;
        drop(s);

        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        s.until("tried after a restart", |s| s.automatic()["state"] == "tried").await;
        s.stays_at(0).await;
        assert!(s.wf.start_update().await.is_ok(), "the person can still retry it");
        s.child_wrote(UpdateStage::Failed);
        source.publish("99.0.1");
        s.wf.release_refresh.notify_one();
        s.until("the next release", |s| s.jobs() == 2).await;
        assert_eq!(read_progress(dir.path()).unwrap().to.as_deref(), Some("99.0.1"));
    }

    #[tokio::test]
    async fn an_update_already_running_is_waited_out_and_never_doubled() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let lock = crate::upgrade::try_lock_updates(dir.path()).unwrap().unwrap();
        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        s.until("waiting", |s| s.automatic()["state"] == "waiting").await;
        s.stays_at(0).await;
        drop(lock);
        s.until("installed", |s| s.jobs() == 1).await;
    }

    #[tokio::test]
    async fn an_install_that_cannot_update_itself_keeps_the_offer_and_says_why() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let launcher = Fakes { unavailable: Some("built from a checkout"), ..Fakes::default() };
        let s = Service::start(&source, dir.path(), settings(true, true), launcher);
        s.until("unavailable", |s| s.automatic()["state"] == "unavailable").await;
        s.stays_at(0).await;
        assert_eq!(s.automatic()["reason"], "built from a checkout");
        assert_eq!(s.wf.update_view()["available"], true);
        s.wf.set_release(v("99.0.1"));
        assert_eq!(s.wf.update_view()["latest"], "99.0.1");
        assert!(s.automatic().is_null(), "says nothing about a release it has not judged yet");
    }

    #[tokio::test]
    async fn a_machine_that_cannot_verify_releases_starts_once_it_can() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let launcher = Fakes { cannot_verify: Mutex::new(Some("gh has no login")), ..Fakes::default() };
        let s = Service::start(&source, dir.path(), settings(true, true), launcher);
        s.until("unavailable", |s| s.automatic()["state"] == "unavailable").await;
        s.stays_at(0).await;
        assert_eq!(s.automatic()["reason"], "gh has no login");
        assert_eq!(s.wf.update_view()["available"], true);
        assert!(!was_tried(dir.path(), &v("99.0.0")).unwrap(), "not a failed attempt");
        *locked(&s.launcher.cannot_verify) = None;
        s.until("installed without another lookup", |s| s.jobs() == 1).await;
    }

    #[tokio::test]
    async fn an_update_that_could_not_verify_its_release_says_why_and_is_started_again() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        for found in ["99.0.0", "99.0.1"] {
            let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
            s.until("installed", |s| s.jobs() == 1).await;
            settle_attempt(dir.path(), Some(&v("99.0.0")), &v(found), &Version::current()).unwrap();
            called_off(dir.path(), found, "gh lost its login");
            s.until("unavailable", |s| s.automatic()["state"] == "unavailable").await;
            assert_eq!(s.automatic()["reason"], "gh lost its login");
            s.until("started again without another lookup", |s| s.jobs() == 2).await;
            s.child_wrote(UpdateStage::Failed);
            s.stays_at(2).await;
            forget(dir.path(), &v("99.0.0")).unwrap();
        }
    }

    #[tokio::test]
    async fn an_update_called_off_before_the_service_looks_at_it_is_not_started_again_at_once() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let launcher = Fakes { calls_off: Some("gh lost its login"), ..Fakes::default() };
        let s = Service::start(&source, dir.path(), settings(true, true), launcher);
        s.until("unavailable", |s| s.automatic()["state"] == "unavailable").await;
        assert_eq!(s.automatic()["reason"], "gh lost its login");
    }

    #[tokio::test]
    async fn an_update_that_found_a_release_tried_before_is_not_started_again() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        mark_tried(dir.path(), &v("99.0.1")).unwrap();
        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        s.until("installed", |s| s.jobs() == 1).await;
        assert!(!settle_attempt(dir.path(), Some(&v("99.0.0")), &v("99.0.1"), &Version::current()).unwrap());
        let mut p = read_progress(dir.path()).unwrap();
        (p.to, p.stage) = (Some("99.0.1".into()), UpdateStage::Cancelled);
        write_progress(dir.path(), &p).unwrap();
        s.stays_at(1).await;
    }

    #[tokio::test]
    async fn update_now_starts_on_a_machine_that_cannot_verify_releases() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let launcher = Fakes { cannot_verify: Mutex::new(Some("gh has no login")), ..Fakes::default() };
        let s = Service::start(&source, dir.path(), settings(true, true), launcher);
        s.until("unavailable", |s| s.automatic()["state"] == "unavailable").await;
        assert!(!s.wf.start_update().await.unwrap().automatic);
        assert_eq!(s.jobs(), 1);
        assert!(!locked(&s.launcher.jobs)[0].env.iter().any(|(k, _)| crate::github_app::TOKENS.contains(&k.as_str())));
    }

    #[tokio::test]
    async fn an_update_of_the_default_install_is_waited_out() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let install = tempfile::tempdir().unwrap();
        let lock = crate::upgrade::try_lock_updates(install.path()).unwrap().unwrap();
        let s = Service::start(&source, dir.path(), settings(true, false), Fakes::default());
        let updater = Updater::new(s.dir.clone(), 47999, "/opt/inspan/bin/inspan".into(), s.launcher.clone());
        s.wf.set_updater(updater.also_lock(install.path().to_path_buf()));
        s.set(settings(true, true));
        s.until("waiting", |s| s.automatic()["state"] == "waiting").await;
        s.stays_at(0).await;
        assert_eq!(s.automatic()["state"], "waiting");
        drop(lock);
        s.until("installed", |s| s.jobs() == 1).await;
    }

    #[tokio::test]
    async fn an_unreadable_record_of_attempts_starts_nothing() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        std::fs::write(tried_path(dir.path()), "{").unwrap();
        let s = Service::start(&source, dir.path(), settings(true, true), Fakes::default());
        s.until("unavailable", |s| s.automatic()["state"] == "unavailable").await;
        s.stays_at(0).await;
    }

    async fn downloading(source: &Source, dir: &Path) -> (Service, String) {
        let s = Service::start(source, dir, settings(true, true), Fakes::default());
        s.until("installed", |s| s.jobs() == 1).await;
        s.child_wrote(UpdateStage::Downloading);
        let id = read_progress(dir).unwrap().id;
        (s, id)
    }

    #[tokio::test]
    async fn a_downloaded_update_waits_for_new_calls_and_then_holds_later_ones_back() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let (s, id) = downloading(&source, dir.path()).await;
        let lock = crate::upgrade::try_lock_updates(dir.path()).unwrap().unwrap();
        assert_eq!(s.wf.may_restart("another"), None);
        let call = s.wf.drain.admit().unwrap();
        assert_eq!(s.wf.may_restart(&id), Some(MayRestart::Wait));
        assert!(s.wf.drain.admit().is_some(), "calls still run while it waits");
        drop(call);
        assert_eq!(s.wf.may_restart(&id), Some(MayRestart::Go));
        assert!(s.wf.drain.admit().is_none(), "no call starts between the quiet moment and the restart");
        assert_eq!(s.wf.may_restart(&id), Some(MayRestart::Go), "a lost answer can be asked again");
        s.child_wrote(UpdateStage::Failed);
        drop(lock);
        s.until("calls run again", |s| s.wf.drain.admit().is_some()).await;
        assert_eq!(s.wf.may_restart(&id), None, "a finished update holds nothing");
    }

    #[tokio::test]
    async fn a_downloaded_update_stops_when_the_setting_goes_off() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let (s, id) = downloading(&source, dir.path()).await;
        let _lock = crate::upgrade::try_lock_updates(dir.path()).unwrap().unwrap();
        s.set(settings(true, false));
        assert_eq!(s.wf.may_restart(&id), Some(MayRestart::Cancel));
        assert!(s.wf.drain.admit().is_some());
    }

    #[tokio::test]
    async fn update_now_ends_the_wait_of_a_downloaded_update() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let (s, id) = downloading(&source, dir.path()).await;
        let _lock = crate::upgrade::try_lock_updates(dir.path()).unwrap().unwrap();
        let _call = s.wf.drain.admit().unwrap();
        assert_eq!(s.wf.may_restart(&id), Some(MayRestart::Wait));
        s.child_wrote(UpdateStage::Waiting);
        assert_eq!(s.wf.start_update().await.unwrap().id, id);
        assert_eq!(s.jobs(), 1, "the waiting update goes on; no second one starts");
        assert_eq!(s.wf.may_restart(&id), Some(MayRestart::Go));
    }

    #[test]
    fn the_record_names_the_release_the_update_tried() {
        let dir = tempfile::tempdir().unwrap();
        let (dir, current) = (dir.path(), v("1.0.0"));
        record_attempt(dir, &v("1.1.0")).unwrap();
        assert!(record_attempt(dir, &v("1.1.0")).is_err());
        assert!(settle_attempt(dir, Some(&v("1.1.0")), &v("1.1.0"), &current).unwrap());
        assert_eq!(read(dir).unwrap(), ["1.1.0"]);
        assert!(settle_attempt(dir, Some(&v("1.1.0")), &v("1.2.0"), &current).unwrap());
        assert_eq!(read(dir).unwrap(), ["1.2.0"], "a newer release took the attempt");
        record_attempt(dir, &v("1.3.0")).unwrap();
        assert!(!settle_attempt(dir, Some(&v("1.3.0")), &v("1.2.0"), &current).unwrap());
        assert_eq!(read(dir).unwrap(), ["1.2.0"], "a withdrawn release keeps its attempt");
        record_attempt(dir, &v("1.3.0")).unwrap();
        assert!(settle_attempt(dir, Some(&v("1.3.0")), &current, &current).unwrap());
        assert_eq!(read(dir).unwrap(), ["1.2.0"], "nothing newer was there to try");
    }

    #[tokio::test]
    async fn automatic_updates_are_offered_without_a_newer_release_until_dismissed_for_good() {
        let (source, dir) = (Source::publishing("0.0.1").await, tempfile::tempdir().unwrap());
        let store = Arc::new(Store::open_memory().unwrap());
        let s = Service::over(store.clone(), &source, dir.path(), settings(true, false), Fakes::default());
        s.until("offered", |s| s.offer() == json!({"ghProblem": null})).await;
        s.wf.dismiss_auto_update_offer().unwrap();
        assert_eq!((s.offer(), s.answer().as_deref()), (Value::Null, Some("dismissed")));
        assert!(!s.wf.config().auto_update);
        source.publish("99.0.0");
        s.wf.release_refresh.notify_one();
        s.until_offered("99.0.0").await;
        s.never_offered().await;
        drop(s);

        let s = Service::over(store, &source, dir.path(), settings(true, false), Fakes::default());
        s.never_offered().await;
        assert_eq!(s.asked(), 0, "an answered offer needs no checks");
    }

    #[tokio::test]
    async fn an_install_that_cannot_update_itself_is_never_offered_automatic_updates() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let checkout = Fakes { unavailable: Some("this inspan runs from a checkout"), ..Fakes::default() };
        let s = Service::start(&source, dir.path(), settings(true, false), checkout);
        s.until("checked twice", |s| s.asked() > 1).await;
        s.never_offered().await;
        assert_eq!(s.answer(), None);
    }

    #[tokio::test]
    async fn automatic_updates_are_not_offered_while_update_checks_are_off() {
        let (source, dir) = (Source::publishing("99.0.0").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), settings(false, false), Fakes::default());
        s.never_offered().await;
        assert_eq!(s.asked(), 0);
        s.publish(settings(true, false)).await;
        s.until("offered", |s| !s.offer().is_null()).await;
        s.publish(settings(false, false)).await;
        assert_eq!((s.offer(), s.answer()), (Value::Null, None));
    }

    #[tokio::test]
    async fn the_offer_says_what_gh_needs_and_drops_it_once_gh_is_ready() {
        let (source, dir) = (Source::publishing("0.0.1").await, tempfile::tempdir().unwrap());
        let no_gh = Fakes { cannot_verify: Mutex::new(Some("gh is missing or not signed in")), ..Fakes::default() };
        let s = Service::start(&source, dir.path(), settings(true, false), no_gh);
        s.until("offered", |s| s.offer() == json!({"ghProblem": "gh is missing or not signed in"})).await;
        *locked(&s.launcher.cannot_verify) = None;
        s.until("gh is ready", |s| s.offer() == json!({"ghProblem": null})).await;
    }

    #[tokio::test]
    async fn seeing_automatic_updates_on_answers_the_offer_even_if_they_go_off_again() {
        let (source, dir) = (Source::publishing("0.0.1").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), settings(true, false), Fakes::default());
        s.until("offered", |s| !s.offer().is_null()).await;
        s.publish(settings(false, true)).await;
        assert_eq!(s.answer().as_deref(), Some("enabled"));
        s.publish(settings(true, false)).await;
        s.never_offered().await;
        s.wf.dismiss_auto_update_offer().unwrap();
        assert_eq!(s.answer().as_deref(), Some("enabled"), "the first answer stays");
    }

    #[tokio::test]
    async fn a_service_that_starts_with_automatic_updates_on_has_its_answer() {
        let (source, dir) = (Source::publishing("0.0.1").await, tempfile::tempdir().unwrap());
        let store = Arc::new(Store::open_memory().unwrap());
        let s = Service::over(store.clone(), &source, dir.path(), settings(false, true), Fakes::default());
        assert_eq!(s.answer(), None);
        crate::release::watch::spawn(s.wf.clone(), dir.path().to_path_buf());
        assert_eq!(s.answer().as_deref(), Some("enabled"));
        drop(s);
        let s = Service::over(store, &source, dir.path(), settings(true, false), Fakes::default());
        s.never_offered().await;
    }

    #[tokio::test]
    async fn reading_the_state_runs_no_checks() {
        let (source, dir) = (Source::publishing("0.0.1").await, tempfile::tempdir().unwrap());
        let s = Service::start(&source, dir.path(), settings(true, false), Fakes::default());
        s.until("offered", |s| !s.offer().is_null()).await;
        let asked = s.asked();
        for _ in 0..100 {
            assert!(!s.offer().is_null());
        }
        assert_eq!(s.asked(), asked);
    }
}
