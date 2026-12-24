use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use inspan::board_update::{Launcher, UpdateJob, UpdateProgress, UpdateStage, Updater, read_progress, write_progress};
use inspan::config::Config;
use serde_json::{Value, json};

use crate::board::{Srv, next_state, start};
use crate::common::*;

const PORT: u16 = 47999;

#[derive(Default)]
pub(crate) struct FakeLauncher {
    jobs: Mutex<Vec<UpdateJob>>,
    refuse: Option<String>,
    gh: Option<String>,
}

impl FakeLauncher {
    pub(crate) fn jobs(&self) -> Vec<UpdateJob> {
        self.jobs.lock().unwrap().clone()
    }
}

impl Launcher for FakeLauncher {
    fn launch<'a>(&'a self, job: &'a UpdateJob) -> BoxFuture<'a, anyhow::Result<()>> {
        self.jobs.lock().unwrap().push(job.clone());
        let refuse = self.refuse.clone();
        Box::pin(async move {
            match refuse {
                Some(why) => Err(anyhow::anyhow!(why)),
                None => Ok(()),
            }
        })
    }

    fn cannot_verify(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async { self.gh.clone() })
    }
}

fn state_dir(h: &H) -> PathBuf {
    h.dir.path().join("state")
}

pub(crate) fn with_updater(h: &H, dir: PathBuf, launcher: Arc<FakeLauncher>) {
    h.app.wf.set_updater(Updater::new(dir, PORT, PathBuf::from("/opt/inspan/bin/inspan"), launcher));
}

async fn board(launcher: Arc<FakeLauncher>) -> Srv {
    let s = start(H::new()).await;
    with_updater(&s.h, state_dir(&s.h), launcher);
    s
}

async fn offering(launcher: FakeLauncher) -> Srv {
    let s = board(Arc::new(launcher)).await;
    let wf = s.h.app.wf.clone();
    tokio::spawn(async move { wf.offer_auto_updates().await });
    for _ in 0..500 {
        if !offer(&s).await.is_null() {
            return s;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("automatic updates were not offered: {}", s.get("/api/state").await["service"]);
}

async fn offer(s: &Srv) -> Value {
    s.get("/api/state").await["service"]["autoUpdateOffer"].clone()
}

fn answer(s: &Srv) -> Option<String> {
    s.h.app.store.meta_get("auto_update_offer").unwrap()
}

async fn dismiss(s: &Srv, csrf: Option<&str>) -> (u16, Value) {
    let r = s.post("/api/update/offer/dismiss", json!({}), csrf, None).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn save_auto_update(s: &Srv, file: Value) -> (u16, Value) {
    let revision = s.get("/api/settings").await["revision"].clone();
    let r = s.put("/api/settings", json!({"revision": revision, "file": file}), Some(&s.csrf())).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn update(s: &Srv) -> (u16, Value) {
    let r = s.post("/api/update", json!({}), Some(&s.csrf()), None).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn shown(s: &Srv) -> Value {
    s.get("/api/state").await["service"]["update"]["progress"].clone()
}

struct Held(std::fs::File);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.unlock().unwrap();
    }
}

fn hold_lock(dir: &Path) -> Held {
    std::fs::create_dir_all(dir).unwrap();
    let f = std::fs::File::create(dir.join("update.lock")).unwrap();
    f.lock().unwrap();
    Held(f)
}

fn child_wrote(dir: &Path, stage: UpdateStage, error: Option<&str>) {
    let mut p = read_progress(dir).expect("the service recorded the start");
    p.stage = stage;
    p.to = Some("9.9.9".into());
    p.error = error.map(String::from);
    p.at = jiff::Timestamp::now().to_string();
    write_progress(dir, &p).unwrap();
}

pub(crate) fn progress_at(stage: UpdateStage, at: jiff::Timestamp, error: Option<&str>) -> UpdateProgress {
    UpdateProgress {
        id: "earlier".into(),
        stage,
        from: env!("CARGO_PKG_VERSION").into(),
        to: Some("9.9.9".into()),
        error: error.map(String::from),
        note: None,
        at: at.to_string(),
        automatic: false,
        notes: None,
        window_start: None,
        next_step: None,
    }
}

#[tokio::test]
async fn an_owner_request_starts_exactly_one_detached_update() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher.clone()).await;
    let (status, body) = update(&s).await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body["progress"]["stage"], "started");
    assert_eq!(body["progress"]["from"], env!("CARGO_PKG_VERSION"));
    let jobs = launcher.jobs();
    assert_eq!(jobs.len(), 1);
    let dir = state_dir(&s.h).display().to_string();
    assert_eq!(jobs[0].exe, PathBuf::from("/opt/inspan/bin/inspan"));
    let id = body["progress"]["id"].as_str().unwrap();
    let mut want: Vec<String> =
        ["update", "--port", &PORT.to_string(), "--state-dir", &dir, "--progress", id].map(String::from).to_vec();
    if ["GH_TOKEN", "GITHUB_TOKEN"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty())) {
        want.push("--strict-provenance".into());
        if !cfg!(windows) {
            want.push("--token-withheld".into());
        }
    }
    assert_eq!(jobs[0].args, want);
    assert_eq!(shown(&s).await["stage"], "started");

    let (status, body) = update(&s).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "already updating");
    assert_eq!(body["progress"]["stage"], "started");
    assert_eq!(launcher.jobs().len(), 1, "a second request starts nothing");
}

#[tokio::test]
async fn the_progress_is_served_across_the_restart() {
    let launcher = Arc::new(FakeLauncher::default());
    let shared = tempfile::tempdir().unwrap();
    let dir = shared.path().join("state");
    let s = start(H::new()).await;
    with_updater(&s.h, dir.clone(), launcher.clone());
    assert_eq!(update(&s).await.0, 202);
    let lock = hold_lock(&dir);
    child_wrote(&dir, UpdateStage::Downloading, None);
    assert_eq!(shown(&s).await["stage"], "downloading");
    child_wrote(&dir, UpdateStage::Restarting, None);
    drop(s);

    let restarted = start(H::new()).await;
    with_updater(&restarted.h, dir.clone(), launcher.clone());
    let p = shown(&restarted).await;
    assert_eq!((p["stage"].as_str(), p["to"].as_str()), (Some("restarting"), Some("9.9.9")), "{p}");
    assert_eq!(update(&restarted).await.0, 409, "the update still holds the lock");
    child_wrote(&dir, UpdateStage::Done, None);
    drop(lock);
    let p = shown(&restarted).await;
    assert_eq!((p["stage"].as_str(), p["to"].as_str()), (Some("done"), Some("9.9.9")), "{p}");
    assert_eq!(launcher.jobs().len(), 1);
}

async fn ready(s: &Srv, body: Value) -> (u16, Value) {
    let r = s.http.post(format!("{}/update/ready", s.base)).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

#[tokio::test]
async fn an_automatic_update_asks_the_service_before_it_restarts_it() {
    let s = start(H::build(Vec::new(), Config::from_value(json!({"autoUpdate": true})).unwrap())).await;
    let dir = state_dir(&s.h);
    with_updater(&s.h, dir.clone(), Arc::new(FakeLauncher::default()));
    let _lock = hold_lock(&dir);
    let mut p = progress_at(UpdateStage::Waiting, jiff::Timestamp::now(), None);
    write_progress(&dir, &p).unwrap();
    assert_eq!(ready(&s, json!({})).await.0, 400);
    assert_eq!(ready(&s, json!({"id": "earlier"})).await.0, 409, "an update the user started never asks");
    p.automatic = true;
    write_progress(&dir, &p).unwrap();
    assert_eq!(ready(&s, json!({"id": "another"})).await.0, 409);
    let proxied = s
        .http
        .post(format!("{}/update/ready", s.base))
        .header("X-Forwarded-For", "203.0.113.7")
        .json(&json!({"id": "earlier"}))
        .send()
        .await
        .unwrap();
    assert_eq!(proxied.status(), 403);

    let call = s.h.app.drain.admit().unwrap();
    assert_eq!(ready(&s, json!({"id": "earlier"})).await, (200, json!({"answer": "wait"})));
    assert!(!s.h.app.drain.draining(), "a wait keeps accepting calls");
    drop(call);
    assert_eq!(ready(&s, json!({"id": "earlier"})).await, (200, json!({"answer": "go"})));
    assert!(s.h.app.drain.admit().is_none(), "no call starts between the answer and the restart");
}

#[tokio::test]
async fn the_record_of_an_automatic_update_says_so_and_links_its_release_notes() {
    let s = board(Arc::new(FakeLauncher::default())).await;
    let mut p = progress_at(UpdateStage::Done, jiff::Timestamp::now(), None);
    p.automatic = true;
    std::fs::create_dir_all(state_dir(&s.h)).unwrap();
    write_progress(&state_dir(&s.h), &p).unwrap();
    let shown = shown(&s).await;
    assert_eq!(shown["automatic"], true, "{shown}");
    assert!(shown["notes"].as_str().is_some_and(|n| n.ends_with("/releases/tag/v9.9.9")), "{shown}");
}

#[tokio::test]
async fn a_terminal_update_holding_the_lock_gets_already_updating() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher.clone()).await;
    let lock = hold_lock(&state_dir(&s.h));
    let (status, body) = update(&s).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "already updating");
    assert!(launcher.jobs().is_empty());
    assert!(read_progress(&state_dir(&s.h)).is_none(), "a refused request records nothing");
    drop(lock);
    assert_eq!(update(&s).await.0, 202, "the board can update once the terminal update ends");
}

#[tokio::test]
async fn a_terminal_update_of_the_default_install_gets_already_updating() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = start(H::new()).await;
    let install = s.h.dir.path().join("default-state");
    let updater = Updater::new(state_dir(&s.h), PORT, PathBuf::from("/opt/inspan/bin/inspan"), launcher.clone());
    s.h.app.wf.set_updater(updater.also_lock(install.clone()));
    let lock = hold_lock(&install);
    let (status, body) = update(&s).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "already updating");
    assert!(launcher.jobs().is_empty());
    drop(lock);
    assert_eq!(update(&s).await.0, 202);
}

struct ClaimedThenLost;

impl Launcher for ClaimedThenLost {
    fn launch<'a>(&'a self, job: &'a UpdateJob) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut p = read_progress(&job.state_dir).expect("the service recorded the start");
            p.stage = UpdateStage::Downloading;
            p.note = Some("fetched https://u:hunter2@cdn.acme.example/a?sig=s3cr3t".into());
            write_progress(&job.state_dir, &p).unwrap();
            Err(anyhow::anyhow!("the service manager lost track of the job"))
        })
    }
}

#[tokio::test]
async fn a_launch_error_after_the_update_claimed_its_record_reports_the_running_update() {
    let s = start(H::new()).await;
    let dir = state_dir(&s.h);
    s.h.app.wf.set_updater(Updater::new(
        dir.clone(),
        PORT,
        PathBuf::from("/opt/inspan/bin/inspan"),
        Arc::new(ClaimedThenLost),
    ));
    let (status, body) = update(&s).await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body["progress"]["stage"], "downloading", "{body}");
    assert_eq!(body["progress"]["note"], "fetched https://cdn.acme.example/a", "{body}");
    let p = read_progress(&dir).unwrap();
    assert_eq!((p.stage, p.error), (UpdateStage::Downloading, None));
}

#[tokio::test]
async fn a_failed_update_shows_its_error_and_can_be_tried_again() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher.clone()).await;
    assert_eq!(update(&s).await.0, 202);
    let dir = state_dir(&s.h);
    let why = "the service stopped before it reported 9.9.9. Rolled back to 0.62.0, which is serving again.";
    child_wrote(&dir, UpdateStage::Failed, Some(why));
    let p = shown(&s).await;
    assert_eq!((p["stage"].as_str(), p["error"].as_str()), (Some("failed"), Some(why)), "{p}");
    assert_eq!(update(&s).await.0, 202, "a failed update does not block the next one");
    assert_eq!(launcher.jobs().len(), 2);
}

#[tokio::test]
async fn an_update_that_died_without_an_outcome_is_shown_failed() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher.clone()).await;
    let dir = state_dir(&s.h);
    std::fs::create_dir_all(&dir).unwrap();
    write_progress(&dir, &progress_at(UpdateStage::Downloading, jiff::Timestamp::now(), None)).unwrap();
    let p = shown(&s).await;
    assert_eq!(p["stage"], "failed", "{p}");
    assert!(p["error"].as_str().unwrap().contains("stopped before it reported"), "{p}");
    assert_eq!(update(&s).await.0, 202);

    let long_ago = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    write_progress(&dir, &progress_at(UpdateStage::Started, long_ago, None)).unwrap();
    assert_eq!(shown(&s).await["stage"], "failed", "a launch that never took the lock is over");
    assert_eq!(update(&s).await.0, 202);
    assert_eq!(launcher.jobs().len(), 2);
}

#[tokio::test]
async fn a_launch_that_fails_leaves_its_error_and_starts_nothing() {
    let launcher =
        Arc::new(FakeLauncher { refuse: Some("systemd-run failed: no user bus".into()), ..Default::default() });
    let s = board(launcher.clone()).await;
    let (status, body) = update(&s).await;
    assert_eq!(status, 500, "{body}");
    assert!(body["error"].as_str().unwrap().contains("no user bus"), "{body}");
    let p = shown(&s).await;
    assert_eq!(p["stage"], "failed", "{p}");
    assert!(p["error"].as_str().unwrap().contains("could not start the update: systemd-run failed"), "{p}");
    assert_eq!(update(&s).await.0, 500, "a failed launch does not wedge the route");
}

#[tokio::test]
async fn checking_for_a_newer_offer_requires_csrf_and_never_installs() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher.clone()).await;
    let route = "/api/update/check";
    assert_eq!(s.post(route, json!({}), None, None).await.status(), 403);
    assert_eq!(s.post(route, json!({}), Some(&s.csrf()), None).await.status(), 202);
    assert!(launcher.jobs().is_empty());
}

#[tokio::test]
async fn the_board_counts_the_calls_in_flight_and_says_what_a_restart_does_to_them() {
    let s = start(H::new()).await;
    let drain = inspan::server::Grace::default().drain.as_secs();
    let secs = if cfg!(target_os = "linux") { json!(drain) } else { Value::Null };
    let calls = [s.h.app.drain.admit().unwrap(), s.h.app.drain.admit().unwrap()];
    let want = json!({"calls": 2, "drainSecs": secs});
    assert_eq!(s.get("/api/state").await["service"]["restart"], want);
    assert_eq!(s.get("/api/update/restart").await, want);
    drop(calls);
    assert_eq!(s.get("/api/update/restart").await, json!({"calls": 0, "drainSecs": secs}));
}

#[tokio::test]
async fn a_changing_call_count_pushes_no_board_state() {
    let s = start(H::new()).await;
    let mut r = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    let mut buf = Vec::new();
    let first = next_state(&mut r, &mut buf).await;
    assert_eq!(first["service"]["restart"]["calls"], 0, "{first}");
    let call = s.h.app.drain.admit().unwrap();
    let pushed = tokio::time::timeout(std::time::Duration::from_millis(600), next_state(&mut r, &mut buf)).await;
    assert!(pushed.is_err(), "a call started and the board state was pushed: {pushed:?}");
    s.h.app.wf.changed();
    assert_eq!(next_state(&mut r, &mut buf).await["service"]["restart"]["calls"], 1);
    drop(call);
}

#[tokio::test]
async fn an_update_request_needs_the_csrf_token() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher.clone()).await;
    assert_eq!(s.post("/api/update", json!({}), None, None).await.status(), 403);
    assert_eq!(s.post("/api/update", json!({}), Some("nope"), None).await.status(), 403);
    assert!(launcher.jobs().is_empty());
}

#[tokio::test]
async fn a_service_without_an_updater_refuses() {
    let s = start(H::new()).await;
    let (status, body) = update(&s).await;
    assert_eq!(status, 503, "{body}");
    assert!(body["error"].as_str().unwrap().contains("inspan update"), "{body}");
}

struct SlowLauncher {
    jobs: Mutex<usize>,
    go: tokio::sync::Notify,
}

impl Launcher for SlowLauncher {
    fn launch<'a>(&'a self, _job: &'a UpdateJob) -> BoxFuture<'a, anyhow::Result<()>> {
        *self.jobs.lock().unwrap() += 1;
        Box::pin(async move {
            self.go.notified().await;
            Ok(())
        })
    }
}

#[tokio::test]
async fn a_request_during_a_launch_is_refused_at_once() {
    let slow = Arc::new(SlowLauncher { jobs: Mutex::new(0), go: tokio::sync::Notify::new() });
    let s = start(H::new()).await;
    s.h.app.wf.set_updater(Updater::new(state_dir(&s.h), PORT, PathBuf::from("/opt/inspan/bin/inspan"), slow.clone()));
    let first = tokio::spawn({
        let (http, base, csrf) = (s.http.clone(), s.base.clone(), s.csrf());
        async move {
            let r = http.post(format!("{base}/api/update")).header("X-Inspan-CSRF", csrf).json(&json!({})).send();
            r.await.unwrap().status().as_u16()
        }
    });
    while *slow.jobs.lock().unwrap() == 0 {
        tokio::task::yield_now().await;
    }
    let (status, body) = update(&s).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "already updating");
    slow.go.notify_one();
    assert_eq!(first.await.unwrap(), 202);
    assert_eq!(*slow.jobs.lock().unwrap(), 1);
}

#[tokio::test]
async fn the_board_shows_an_update_error_without_credentials_or_the_home_folder() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher).await;
    let dir = state_dir(&s.h);
    let home = std::env::var("HOME").unwrap_or_default();
    let raw = format!(
        "fetching https://alice:hunter2@releases.acme.example/x?X-Amz-Signature=s3cr3t&sig=abc failed; \
         error sending request for url (https://cdn.acme.example/y?a=(b)&token=ghp_zzz&sig=after1); \
         redirected to 'https://cdn.acme.example/z?name=o'brien&sig=after2'; \
         gh said ghp_abc123; see {home}/.local/state/inspan/log"
    );
    let mut failed = progress_at(UpdateStage::Failed, jiff::Timestamp::now(), Some(&raw));
    failed.next_step = Some(raw.clone());
    write_progress(&dir, &failed).unwrap();
    let progress = shown(&s).await;
    let error = progress["error"].as_str().unwrap().to_string();
    assert_eq!(progress["nextStep"], error, "the step is cleaned the same way");
    assert!(error.contains("https://releases.acme.example/x"), "{error}");
    assert!(error.contains("https://releases.acme.example/x failed"), "{error}");
    assert!(error.contains("for url (https://cdn.acme.example/y)"), "{error}");
    assert!(error.contains("redirected to 'https://cdn.acme.example/z';"), "{error}");
    for secret in ["hunter2", "ghp_abc123", "s3cr3t", "sig=abc", "ghp_zzz", "after1", "a=(b)", "brien", "after2"] {
        assert!(!error.contains(secret), "{error}");
    }
    if home.len() > 1 {
        assert!(error.contains("~/.local/state/inspan/log") && !error.contains(&home), "{error}");
    }
    assert_eq!(read_progress(&dir).unwrap().error.as_deref(), Some(raw.as_str()), "the file keeps the full error");
}

#[tokio::test]
async fn dismissing_the_automatic_updates_offer_needs_the_csrf_token_and_changes_nothing_else() {
    let s = offering(FakeLauncher { gh: Some("gh is missing or not signed in".into()), ..Default::default() }).await;
    assert_eq!(offer(&s).await, json!({"ghProblem": "gh is missing or not signed in"}));
    let before = (s.get("/api/settings").await, s.get("/api/state").await["service"]["update"].clone());
    for csrf in [None, Some("guess")] {
        assert_eq!(dismiss(&s, csrf).await.0, 403);
    }
    assert_eq!((offer(&s).await.is_null(), answer(&s)), (false, None));
    for _ in 0..2 {
        assert_eq!(dismiss(&s, Some(&s.csrf())).await, (200, json!({})));
        assert_eq!((offer(&s).await, answer(&s).as_deref()), (Value::Null, Some("dismissed")));
    }
    let after = (s.get("/api/settings").await, s.get("/api/state").await["service"]["update"].clone());
    assert_eq!(after, before);
}

#[tokio::test]
async fn a_dismissal_that_cannot_be_stored_says_so_and_keeps_the_offer() {
    let s = offering(FakeLauncher::default()).await;
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    db.execute_batch("CREATE TRIGGER no_meta BEFORE INSERT ON meta BEGIN SELECT RAISE(ABORT, 'disk is full'); END;")
        .unwrap();
    let (status, body) = dismiss(&s, Some(&s.csrf())).await;
    assert_eq!(status, 500, "{body}");
    assert!(body["error"].as_str().unwrap().contains("disk is full"), "{body}");
    assert_eq!(offer(&s).await, json!({"ghProblem": null}));
    db.execute_batch("DROP TRIGGER no_meta;").unwrap();
    assert_eq!(dismiss(&s, Some(&s.csrf())).await.0, 200);
    assert_eq!(offer(&s).await, Value::Null);
}

#[tokio::test]
async fn saving_automatic_updates_answers_the_offer_and_a_failed_save_does_not() {
    let s = offering(FakeLauncher::default()).await;
    let (status, body) = save_auto_update(&s, json!({"autoUpdate": true, "board": {"feed": "many"}})).await;
    assert_eq!(status, 422, "{body}");
    let stale = json!({"revision": "earlier", "file": {"autoUpdate": true}});
    assert_eq!(s.put("/api/settings", stale, Some(&s.csrf())).await.status(), 409);
    assert_eq!((offer(&s).await, answer(&s)), (json!({"ghProblem": null}), None));

    let (status, body) = save_auto_update(&s, json!({"autoUpdate": true, "board": {"feed": 33}})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!((offer(&s).await, answer(&s).as_deref()), (Value::Null, Some("enabled")));
    assert_eq!(s.h.app.config().board.feed, 33);
    assert_eq!(save_auto_update(&s, json!({"board": {"feed": 33}})).await.0, 200);
    assert!(!s.h.app.config().auto_update);
    assert_eq!(offer(&s).await, Value::Null);
}

#[tokio::test]
async fn component_checks_obey_consent_and_do_not_start_updates() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = start(H::build(vec![], Config { update_check: false, ..Config::default() })).await;
    s.h.app.wf.set_updater(Updater::new(
        state_dir(&s.h),
        PORT,
        PathBuf::from(env!("CARGO_BIN_EXE_inspan")),
        launcher.clone(),
    ));
    let route = "/api/settings/components";
    let view = s.get(route).await;
    assert_eq!(view["checksEnabled"], false);
    assert_eq!(view["components"].as_array().unwrap().len(), 3);
    assert_eq!(view["components"][0]["installed"], env!("CARGO_PKG_VERSION"));
    let pins = inspan::unridden_pins::Manifest::pinned();
    let server = inspan::unridden_run::UnriddenRunConfig::default().effective_server();
    assert_eq!(view["components"][1]["required"], pins.runtime(server).version);
    for item in view["components"].as_array().unwrap() {
        assert!(item["latest"].is_null());
        assert_eq!(item["action"], "unavailable");
    }
    let check = "/api/settings/components/check";
    assert_eq!(s.post(check, json!({}), None, None).await.status(), 403);
    let checked = s.post(check, json!({}), Some(&s.csrf()), None).await;
    assert_eq!(checked.status(), 200);
    assert_eq!(checked.json::<Value>().await.unwrap(), view);
    assert!(launcher.jobs().is_empty());
}

#[tokio::test]
async fn drawbar_settings_reject_unreviewed_or_stale_requests_even_on_loopback() {
    let s = start(H::build(vec![], Config { update_check: false, auto_update: true, ..Config::default() })).await;
    let path = "/api/settings/components/drawbar";
    for (request, status) in [
        (json!({"operation": "apply", "id": "guess"}), 409),
        (json!({"operation": "preview", "version": "99.1.0"}), 409),
        (json!({"operation": "apply", "id": "guess", "approved": true}), 400),
        (json!({"operation": "automatic", "enabled": true, "force": true}), 400),
        (json!({"operation": "install", "url": "https://example.invalid"}), 400),
    ] {
        assert_eq!(s.post(path, request.clone(), None, None).await.status(), 403);
        assert_eq!(s.post(path, request, Some(&s.csrf()), None).await.status(), status);
    }
    let view = s.get("/api/settings/components").await;
    assert!(view["components"][0]["automatic"].as_bool().unwrap());
    assert_eq!(view["components"][2]["automatic"], false);
    assert!(s.h.app.store.meta_get("components.drawbar.authorization").unwrap().is_none());
    assert!(s.h.app.store.meta_get("components.drawbar.result").unwrap().is_none());
}

#[tokio::test]
async fn cancelling_in_settings_only_stops_the_current_choice_before_the_switch() {
    let s = board(Arc::new(FakeLauncher::default())).await;
    let dir = state_dir(&s.h);
    let _held = hold_lock(&dir);
    let path = "/api/settings/components/inspan/cancel";
    let now = jiff::Timestamp::now();
    let mut p = progress_at(UpdateStage::Waiting, now, None);
    let cancel = |id: &str| json!({"id": id});
    let csrf = s.csrf();
    write_progress(&dir, &p).unwrap();
    assert_eq!(s.post(path, cancel(&p.id), Some(&csrf), None).await.status(), 409);
    p.window_start = Some(now.to_string());
    write_progress(&dir, &p).unwrap();
    assert_eq!(s.post(path, cancel(&p.id), None, None).await.status(), 403);
    assert_eq!(s.post(path, cancel("stale"), Some(&csrf), None).await.status(), 409);
    assert_eq!(read_progress(&dir), Some(p.clone()));
    let reporter = inspan::board_update::Reporter::new(dir.clone(), p.id.clone());
    assert_eq!(s.post(path, cancel(&p.id), Some(&csrf), None).await.status(), 200);
    reporter.stage(UpdateStage::Downloading, &inspan::release::Version::parse("9.9.9").unwrap());
    reporter.finish(&Ok(()));
    assert_eq!(read_progress(&dir).unwrap().stage, UpdateStage::Cancelled);
    p.stage = UpdateStage::Restarting;
    write_progress(&dir, &p).unwrap();
    assert_eq!(s.post(path, cancel(&p.id), Some(&csrf), None).await.status(), 409);
    assert_eq!(read_progress(&dir), Some(p));
}

#[tokio::test]
async fn an_invalid_or_stale_restart_window_cannot_launch_an_update() {
    let launcher = Arc::new(FakeLauncher::default());
    let s = board(launcher.clone()).await;
    let path = "/api/settings/components/inspan";
    for t in ["garbage", "2000-09-10T01:00:00Z", "2999-05-01T12:00:00Z"] {
        let body = json!({"version": "9.9.9", "windowStart": t});
        assert_eq!(s.post(path, body, Some(&s.csrf()), None).await.status(), 400);
    }
    assert!(launcher.jobs().is_empty());
}

#[tokio::test]
async fn a_missing_installed_host_is_distinct_from_the_running_version() {
    let s = start(H::build(vec![], Config { update_check: false, ..Config::default() })).await;
    let dir = state_dir(&s.h);
    s.h.app.wf.set_updater(Updater::new(
        dir.clone(),
        PORT,
        dir.join("missing-inspan"),
        Arc::new(FakeLauncher::default()),
    ));
    let view = s.get("/api/settings/components").await;
    let host = &view["components"][0];
    assert!(host["installed"].is_null());
    assert_eq!(host["running"], env!("CARGO_PKG_VERSION"));
    assert_eq!(host["action"], "blocked");
    assert!(host["reason"].as_str().unwrap().contains("missing"));
}
