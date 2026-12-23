//! Updates from a release before v1.10.0, whose updater replaces the binary and restarts the service without staging
//! the worker the new release needs.

use super::*;
use crate::unridden::Mode;

const BUNDLE: &str = "/rust-worker-cpu.tar.gz";

type Weights = Vec<(PathBuf, u64, std::time::SystemTime, String)>;

fn weights(f: &Fixture) -> Weights {
    use std::os::unix::fs::MetadataExt;
    let mut files: Weights = std::fs::read_dir(f.root().join("models"))
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let meta = std::fs::metadata(&path).unwrap();
            let sum = digest(&path);
            (path, meta.ino(), meta.modified().unwrap(), sum)
        })
        .collect();
    files.sort();
    files
}

/// What the old service and its updater leave: the binary at `exe` replaced while the old service still ran, then
/// that service gone, and nothing staged. The new one hasn't started.
struct Skipped {
    l: Local,
    exe: PathBuf,
    original: Value,
    old: String,
    weights: Weights,
    first: usize,
}

impl Skipped {
    async fn with(running: bool) -> Skipped {
        let mut l = checked_local().await;
        ready(&l).await;
        if !running {
            l.f.manager.stop_worker().await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        let exe = l.f.h.dir.path().join("inspan-new");
        std::fs::write(&exe, "new").unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        l.f.manager.shutdown_worker().await;
        let native = std::fs::read(env!("CARGO_BIN_EXE_inspan-fake-unridden")).unwrap();
        let release = l.f.rust_only_with(&native, &native_build(&native, false).to_string());
        l.f.adopt(release);
        let (original, weights, first) = (l.f.record(), weights(&l.f), l.f.downloads());
        let old = runtime_of(&original["runtime"]);
        assert_eq!(l.f.runtimes(), std::slice::from_ref(&old));
        Skipped { l, exe, original, old, weights, first }
    }

    async fn serve(&self) {
        self.l.f.manager.resume_pair().await.unwrap();
        self.l.f.manager.catch_up(&self.exe);
    }

    async fn restart(&mut self) {
        self.l.f.manager.shutdown_worker().await;
        self.l.f.adopt(self.l.f.manifest.clone());
        self.serve().await;
    }

    async fn start(&self) -> UnriddenWorker {
        self.l.f.manager.start_worker(&self.l.f.h.app.wf.unridden_run_config()).await
    }

    fn fetched(&self) -> Vec<String> {
        self.l.f.fetched()[self.first..].to_vec()
    }

    fn unchanged(&self) {
        assert_eq!(self.l.f.record(), self.original);
        assert!(self.l.f.runtimes().contains(&self.old), "the old runtime is kept: {:?}", self.l.f.runtimes());
        assert_eq!(weights(&self.l.f), self.weights);
    }

    fn control_staged(&self, v: Value) {
        let dir = self.l.f.root().join("runtime").join(runtime_of(&pair(&self.l.f)["replacement"]));
        std::fs::write(dir.join("worker/control.json"), v.to_string()).unwrap();
    }

    /// The staged runtime's folder, once its check began and the service stopped.
    async fn until_testing(&self, control: Value) -> PathBuf {
        let f = &self.l.f;
        let lease = hold_worker_lock(f);
        self.serve().await;
        until_pair(f, "prepared").await;
        self.control_staged(control);
        lease.unlock().unwrap();
        pair_phase(f, "testing").await;
        f.manager.shutdown_worker().await;
        assert_eq!(pair(f)["phase"], "testing");
        f.root().join("runtime").join(runtime_of(&pair(f)["replacement"]))
    }

    async fn until_reason(&self, part: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let reason = self.l.f.manager.worker().reason.unwrap_or_default();
            if reason.contains(part) {
                return reason;
            }
            assert!(Instant::now() < deadline, "never {part:?}: {reason:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn caught_up(&self) {
        let f = &self.l.f;
        until(f, WorkerState::Ready).await;
        assert_eq!(f.manager.installed().unwrap().version, RUST_ONLY);
        assert!(f.manager.test_worker(&f.h.app.wf.unridden_run_config()).await.ok);
        let now = f.record();
        assert_eq!((&now["models"], &now["active"]), (&self.original["models"], &self.original["active"]));
        assert_eq!(weights(f), self.weights);
        until_runtimes(f, &[&runtime_of(&now["runtime"])]).await;
        assert!(!f.root().join("paired-update.json").exists());
        assert!(std::fs::read_dir(f.root().join("downloads")).unwrap().next().is_none());
        assert!(self.fetched().iter().all(|path| path == BUNDLE), "{:?}", self.fetched());
        self.l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }
}

async fn until_pair(f: &Fixture, phase: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f.root().join("paired-update.json").exists() {
        assert!(Instant::now() < deadline, "nothing was staged: {:?}", f.manager.worker());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pair_phase(f, phase).await;
}

async fn until_fetching(s: &Skipped, n: usize) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while s.fetched().len() < n {
        assert!(Instant::now() < deadline, "the worker was fetched {} times", s.fetched().len());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_running_local_moves_to_the_new_runtime_once_it_answers() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    f.manager.resume_pair().await.unwrap();
    let stranded = s.start().await;
    assert_eq!(stranded.reason.as_deref(), Some("Sidepull is not installed"), "the skipped update leaves Local behind");
    let lease = hold_worker_lock(f);
    s.serve().await;
    until_pair(f, "prepared").await;
    s.until_reason("another inspan service").await;
    s.unchanged();
    assert_eq!(f.runtimes().len(), 2);
    lease.unlock().unwrap();
    s.caught_up().await;
    assert_eq!(s.fetched(), [BUNDLE]);
}

#[tokio::test]
async fn a_stopped_local_stays_stopped_until_someone_starts_it() {
    let mut s = Skipped::with(false).await;
    s.serve().await;
    for _ in 0..2 {
        until_pair(&s.l.f, "deferred").await;
        until(&s.l.f, WorkerState::Stopped).await;
        let refused = s.l.f.h.app.wf.decide(ask()).await.unwrap_err().to_string();
        assert!(refused.contains("the local model is stopped"), "{refused}");
        assert!(s.l.f.manager.worker().pid.is_none());
        assert!(s.l.f.runtimes().contains(&s.old), "the old runtime waits for the first decision");
        assert_eq!(weights(&s.l.f), s.weights);
        s.restart().await;
    }
    until(&s.l.f, WorkerState::Stopped).await;
    s.start().await;
    s.caught_up().await;
    assert_eq!(s.fetched(), [BUNDLE]);
}

#[tokio::test]
async fn a_host_without_a_runtime_to_replace_does_nothing() {
    let mut never = checked_local().await;
    never.f.manager.remove_all().await.unwrap();
    let mut no_model = checked_local().await;
    no_model.f.manager.remove_model("small").await.unwrap();
    let mut current = checked_local().await;
    for (l, moves) in [(&mut never, true), (&mut no_model, true), (&mut current, false)] {
        if moves {
            let release = l.f.rust_only();
            l.f.adopt(release);
        }
        let (first, runtimes, before) = (l.f.downloads(), l.f.runtimes(), l.f.manager.worker());
        l.f.manager.resume_pair().await.unwrap();
        l.f.manager.catch_up(&std::env::current_exe().unwrap());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!((l.f.downloads(), l.f.runtimes()), (first, runtimes));
        assert_eq!(l.f.manager.worker(), before);
        assert!(l.f.manager.status().await.job.is_none_or(|job| job.stage == JobStage::Done));
        assert!(!l.f.root().join("paired-update.json").exists());
    }
}

#[tokio::test]
async fn a_python_server_keeps_its_own_runtime_and_its_worker() {
    let mut l = Local::new(UnriddenRunConfig::default()).await;
    ready(&l).await;
    l.f.manager.shutdown_worker().await;
    l.f.adopt(l.f.rust_only());
    let (original, runtimes, first) = (l.f.record(), l.f.runtimes(), l.f.downloads());
    l.f.manager.resume_pair().await.unwrap();
    l.f.manager.catch_up(&std::env::current_exe().unwrap());
    ready(&l).await;
    assert_eq!((l.f.record(), l.f.runtimes(), l.f.downloads()), (original, runtimes, first));
    l.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn a_worker_that_fails_its_check_leaves_the_old_runtime_and_is_tried_again_on_start() {
    let mut s = Skipped::with(true).await;
    for restarted in [false, true] {
        let lease = hold_worker_lock(&s.l.f);
        if restarted {
            s.restart().await;
        } else {
            s.serve().await;
        }
        until_pair(&s.l.f, "prepared").await;
        s.control_staged(json!({ "modelId": "another-model" }));
        lease.unlock().unwrap();
        pair_phase(&s.l.f, "failed").await;
        let reason = s.until_reason("failed its first decision check: ").await;
        assert!(reason.contains("The 0.4.0 runtime is kept."), "{reason}");
        until_runtimes(&s.l.f, &[&s.old]).await;
        s.unchanged();
        assert!(s.l.f.manager.worker().pid.is_none());
    }
    s.start().await;
    s.caught_up().await;
    assert_eq!(s.fetched(), [BUNDLE], "a retry reuses the verified download");
}

#[tokio::test]
async fn repair_replaces_a_runtime_whose_check_failed() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    let lease = hold_worker_lock(f);
    s.serve().await;
    until_pair(f, "prepared").await;
    s.control_staged(json!({ "modelId": "another-model" }));
    lease.unlock().unwrap();
    pair_phase(f, "failed").await;
    s.until_reason("failed its first decision check").await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let deadline = Instant::now() + Duration::from_secs(20);
    while f.root().join("paired-update.json").exists() {
        assert!(Instant::now() < deadline, "the finished update left its record");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    until(f, WorkerState::Installed).await;
    s.start().await;
    s.caught_up().await;
}

#[tokio::test]
async fn a_failed_download_keeps_local_repairable_and_a_start_resumes_it() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    f.release.mode(BUNDLE, Mode::CutAt(1_000));
    s.serve().await;
    let reason = s.until_reason("could not prepare Sidepull").await;
    assert!(reason.contains("retry resumes it") && reason.contains("tries again in a minute"), "{reason}");
    s.unchanged();
    assert_eq!(f.runtimes(), std::slice::from_ref(&s.old));
    assert!(f.manager.status().await.job.is_none(), "Retry would install the runtime without a check");
    f.release.mode(BUNDLE, Mode::Normal);
    s.start().await;
    s.caught_up().await;
    assert_eq!(s.fetched(), [BUNDLE, BUNDLE]);
}

#[tokio::test]
async fn a_cancelled_preparation_waits_for_a_start() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    f.release.mode(BUNDLE, Mode::Hold);
    s.serve().await;
    until_fetching(&s, 1).await;
    let job = f.manager.status().await.job.unwrap();
    assert_eq!((job.model.as_str(), job.stage), ("small", JobStage::Downloading));
    f.manager.cancel(Some(&job.id)).await.unwrap();
    s.until_reason("was cancelled. Start Local to continue").await;
    s.unchanged();
    f.release.mode(BUNDLE, Mode::Normal);
    s.start().await;
    s.caught_up().await;
}

#[tokio::test]
async fn stopping_local_while_its_runtime_is_prepared_keeps_it_stopped() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    let lease = hold_worker_lock(f);
    s.serve().await;
    until_pair(f, "prepared").await;
    f.manager.stop_worker().await;
    lease.unlock().unwrap();
    pair_phase(f, "deferred").await;
    until(f, WorkerState::Stopped).await;
    s.start().await;
    s.caught_up().await;
}

#[tokio::test]
async fn an_update_goes_before_the_preparation_and_carries_a_running_local_over() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    f.release.mode(BUNDLE, Mode::Hold);
    s.serve().await;
    until_fetching(&s, 1).await;
    let state = f.h.dir.path().to_path_buf();
    crate::board_update::with_updater(&f.h, state, Default::default());
    let updating = lock_updates(f);
    s.until_reason("waits for the running Inspan update").await;
    s.unchanged();
    assert!(f.manager.status().await.job.is_none());

    f.release.mode(BUNDLE, Mode::Normal);
    host_with(f, f.manifest.clone()).prepare_pair(false, None, None).await.unwrap();
    let id = edit_pair(f, json!({ "previous": env!("CARGO_PKG_VERSION"), "target": "999.0.0" }))["id"].clone();
    let b = Board::on(s.l.f).await;
    let (_, answer) = b.send("POST", "/update/pair", Some(json!({ "id": id }))).await;
    assert_eq!(answer["answer"], "go");
    assert_eq!(pair(&b.f)["active"], true, "the update starts Local again");
    drop(updating);
}

#[tokio::test]
async fn an_old_updater_that_still_runs_can_roll_back_before_anything_changes() {
    let s = Skipped::with(true).await;
    let updating = lock_updates(&s.l.f);
    s.serve().await;
    s.until_reason("waits for the running Inspan update").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.unchanged();
    assert!(s.fetched().is_empty());
    updating.unlock().unwrap();
    s.caught_up().await;
}

#[tokio::test]
async fn a_restart_part_way_continues_where_it_was() {
    let mut s = Skipped::with(true).await;
    s.l.f.release.mode(BUNDLE, Mode::Hold);
    s.serve().await;
    until_fetching(&s, 1).await;
    let id = s.l.f.manager.status().await.job.unwrap().id;
    let killed = format!("{RUST_ONLY}-cpu-0123456789abcdef01234567");
    std::fs::create_dir(s.l.f.root().join("runtime").join(&killed)).unwrap();
    s.l.f.manager.cancel(Some(&id)).await.unwrap();
    s.until_reason("was cancelled").await;

    s.l.f.release.mode(BUNDLE, Mode::Normal);
    let lease = hold_worker_lock(&s.l.f);
    s.restart().await;
    until_pair(&s.l.f, "prepared").await;
    let staged = pair(&s.l.f);
    s.unchanged();

    s.restart().await;
    s.until_reason("another inspan service").await;
    assert_eq!(pair(&s.l.f)["id"], staged["id"]);
    lease.unlock().unwrap();
    s.caught_up().await;
}

#[tokio::test]
async fn a_restart_during_the_check_checks_the_new_worker_again() {
    let mut s = Skipped::with(true).await;
    s.until_testing(json!({ "delay": 1500 })).await;
    assert!(s.l.f.runtimes().contains(&s.old));
    s.control_staged(json!({}));
    let lease = hold_worker_lock(&s.l.f);
    s.restart().await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(pair(&s.l.f)["phase"], "testing", "the check waits for the other service");
    lease.unlock().unwrap();
    s.caught_up().await;
}

#[tokio::test]
async fn stopping_local_before_a_check_resumes_keeps_it_stopped() {
    let mut s = Skipped::with(true).await;
    s.until_testing(json!({ "delay": 1500 })).await;
    let lease = hold_worker_lock(&s.l.f);
    s.restart().await;
    s.l.f.manager.stop_worker().await;
    lease.unlock().unwrap();
    pair_phase(&s.l.f, "deferred").await;
    until(&s.l.f, WorkerState::Stopped).await;
    s.control_staged(json!({}));
    s.start().await;
    s.caught_up().await;
}

#[tokio::test]
async fn a_worker_that_is_refused_waits_for_a_start() {
    let mut s = Skipped::with(true).await;
    let runtime = s.until_testing(json!({ "delay": 1500 })).await;
    std::fs::write(runtime.join("worker/build/unridden-worker"), "changed").unwrap();
    s.restart().await;
    pair_phase(&s.l.f, "failed").await;
    let failed = pair(&s.l.f)["id"].clone();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!([&pair(&s.l.f)["id"], &pair(&s.l.f)["phase"]], [&failed, &json!("failed")]);
    s.unchanged();
    s.start().await;
    s.caught_up().await;
}

#[tokio::test]
async fn an_abandoned_inspan_update_does_not_block_the_preparation() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    let here = env!("CARGO_PKG_VERSION");
    host_with(f, f.manifest.clone()).prepare_pair(true, Some(here.into()), Some(digest(&s.exe))).await.unwrap();
    edit_pair(f, json!({ "target": "999.0.0", "binary": "0".repeat(64) }));
    s.serve().await;
    s.caught_up().await;
}

#[tokio::test]
async fn moving_from_the_python_server_to_a_newer_linked_release_prepares_its_runtime() {
    let mut l = Local::new(UnriddenRunConfig { device: "cpu".into(), ..Default::default() }).await;
    l.f.manager.shutdown_worker().await;
    let old = l.f.runtimes()[0].clone();
    crate::unridden::set_server(&l.f, UnriddenServer::Linked).await;
    let native = std::fs::read(env!("CARGO_BIN_EXE_inspan-fake-unridden")).unwrap();
    l.f.adopt(l.f.rust_only_with(&native, &native_build(&native, false).to_string()));
    l.f.manager.resume_pair().await.unwrap();
    l.f.manager.catch_up(&std::env::current_exe().unwrap());
    until_pair(&l.f, "deferred").await;
    assert_eq!(l.f.manager.installed().unwrap().version, RUST_ONLY);
    assert!(l.f.runtimes().contains(&old));
}

#[tokio::test]
async fn removing_local_after_a_failed_check_leaves_nothing_to_prepare() {
    let s = Skipped::with(true).await;
    let f = &s.l.f;
    let lease = hold_worker_lock(f);
    s.serve().await;
    until_pair(f, "prepared").await;
    s.control_staged(json!({ "modelId": "another-model" }));
    lease.unlock().unwrap();
    s.until_reason("failed its first decision check").await;
    f.manager.remove_all().await.unwrap();
    assert!(!f.root().join("paired-update.json").exists());
    assert!(f.manager.installed().is_none());
    assert_eq!(f.manager.worker().reason.as_deref(), Some("Sidepull is not installed"));
}

#[tokio::test]
async fn components_say_what_local_waits_for() {
    let s = Skipped::with(false).await;
    let updating = lock_updates(&s.l.f);
    s.serve().await;
    s.until_reason("waits for the running Inspan update").await;
    let b = Board::on(s.l.f).await;
    let row = async || b.send("GET", "/api/settings/components", None).await.1["components"][1].clone();
    let worker = row().await;
    assert_eq!([&worker["installed"], &worker["required"]], ["0.4.0", RUST_ONLY]);
    let reason = worker["reason"].as_str().unwrap();
    assert!(reason.starts_with(&format!("Inspan is preparing Sidepull {RUST_ONLY} for Local.")), "{reason}");
    drop(updating);
    until_pair(&b.f, "deferred").await;
    let reason = row().await["reason"].clone();
    assert!(reason.as_str().unwrap().ends_with("The previous runtime is kept until it answers."), "{reason}");
}
