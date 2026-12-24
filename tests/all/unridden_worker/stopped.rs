//! Updates that find Local stopped. The new worker's check waits for Local's next start, only Local depends on it, and
//! newer updates go ahead meanwhile.

use super::*;

const HERE: &str = env!("CARGO_PKG_VERSION");

/// A service that an update started while Local was stopped, and the record whose runtime last answered.
async fn waiting(fail_decision: bool) -> (Local, Value) {
    let mut l = Local::new(UnriddenRunConfig::default()).await;
    let answered = l.f.record();
    paired_target(&l, false, fail_decision).await;
    edit_pair(&l.f, json!({ "previous": "0.0.1", "previousHash": "gone" }));
    let release = paired_manifest(&l.f, "0.5.0");
    l.f.adopt(release);
    serve(&l.f, &std::env::current_exe().unwrap()).await;
    pair_phase(&l.f, "deferred").await;
    until_gone(&handoff_file(&l.f)).await;
    assert_ne!(l.f.record(), answered);
    (l, answered)
}

async fn until_gone(file: &std::path::Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while file.exists() {
        assert!(Instant::now() < deadline, "{} stays", file.display());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn serve(f: &Fixture, exe: &std::path::Path) {
    f.manager.resume_pair().await.unwrap();
    f.manager.catch_up(exe);
}

async fn start_local(f: &Fixture) -> UnriddenWorker {
    f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await
}

/// What the updater of this release stages for the next one.
fn stage_newer(f: &Fixture, fields: Value) -> Value {
    let mut newer = pair(f);
    let staged = json!({
        "id": "newer", "previous": HERE, "target": "999.0.0", "binary": "0".repeat(64), "previousHash": "gone",
        "original": f.record(), "phase": "prepared", "active": false, "armed": false, "hostStays": false,
    });
    for part in [staged, fields] {
        newer.as_object_mut().unwrap().extend(part.as_object().unwrap().clone());
    }
    std::fs::write(handoff_file(f), newer.to_string()).unwrap();
    newer
}

fn write_record(f: &Fixture, record: &Value) {
    std::fs::write(f.root().join("install.json"), record.to_string()).unwrap();
}

async fn until_record(f: &Fixture, want: &Value) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while f.record() != *want {
        assert!(Instant::now() < deadline, "expected {want}, got {}: {:?}", f.record(), f.manager.worker());
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test]
async fn a_worker_that_fails_its_first_start_takes_only_local_back() {
    let (l, answered) = waiting(true).await;
    let f = &l.f;
    let old = runtime_of(&answered["runtime"]);
    start_local(f).await;
    let why = until_reason(&f.manager, "failed its first decision check").await;
    assert!(why.contains("The 0.4.0 runtime is kept"), "{why}");
    assert_eq!(f.record(), answered);
    until_runtimes(f, &[&old]).await;
    assert!(!handoff_file(f).exists(), "no update is left to put the previous Inspan back");
    assert!(f.manager.worker().pid.is_none());
    l.no_hosted_request();
}

#[tokio::test]
async fn the_runtime_that_last_answered_stays_through_two_updates() {
    for answers in [true, false] {
        let (mut l, answered) = waiting(false).await;
        let old = runtime_of(&answered["runtime"]);
        l.f.manager.shutdown_worker().await;
        let earlier = edit_pair(&l.f, json!({ "target": "0.0.1" }));
        std::fs::rename(check_file(&l.f), l.f.root().join("local-check-0.0.1.json")).unwrap();
        write_record(&l.f, &earlier["original"]);

        let updating = lock_updates(&l.f);
        let release = paired_manifest(&l.f, "0.6.0");
        stage_on(&l.f, &host_with(&l.f, release.clone()), false, !answers).await;
        l.f.adopt(release);
        let exe = serve_updates(&l.f);
        serve(&l.f, &exe).await;
        pair_phase(&l.f, "deferred").await;
        let staged = runtime_of(&pair(&l.f)["replacement"]);
        assert_eq!(pair(&l.f)["original"], answered);
        assert_eq!(l.f.runtimes().len(), 3, "the updater can still roll back");
        updating.unlock().unwrap();
        until_runtimes(&l.f, &[&old, &staged]).await;

        start_local(&l.f).await;
        if answers {
            until_answered(&l.f).await;
            until_runtimes(&l.f, &[&staged]).await;
        } else {
            until_reason(&l.f.manager, "failed its first decision check").await;
            assert_eq!(l.f.record(), answered);
            until_runtimes(&l.f, &[&old]).await;
        }
        l.f.manager.shutdown_worker().await;
    }
}

#[tokio::test]
async fn a_waiting_check_comes_back_after_a_newer_update_rolls_back() {
    for phase in ["prepared", "failed"] {
        let (mut l, answered) = waiting(false).await;
        l.f.manager.shutdown_worker().await;
        let (unchecked, both) = (l.f.record(), l.f.runtimes());
        let exe = l.f.h.dir.path().join("inspan-rolled-back");
        std::fs::write(&exe, "previous").unwrap();
        let previous = digest(&exe);
        stage_newer(&l.f, json!({ "phase": phase, "armed": true, "original": answered, "previousHash": previous }));
        write_record(&l.f, &answered);

        l.f.adopt(l.f.manifest.clone());
        serve(&l.f, &exe).await;
        until_record(&l.f, &unchecked).await;
        assert_eq!(pair(&l.f)["phase"], "deferred", "{phase}");
        assert!(!handoff_file(&l.f).exists(), "{phase}");
        assert_eq!(l.f.runtimes(), both, "{phase}");
        assert_eq!(std::fs::read(&exe).unwrap(), b"previous");
        start_local(&l.f).await;
        until_answered(&l.f).await;
        assert_eq!(l.f.record(), unchecked);
        l.f.manager.shutdown_worker().await;
    }
}

#[tokio::test]
async fn local_does_not_start_during_the_switch_and_its_check_comes_back_when_that_ends_early() {
    for handed_over in [true, false] {
        let (l, answered) = waiting(false).await;
        let f = &l.f;
        let unchecked = f.record();
        let updating = lock_updates(f);
        let exe = serve_updates(f);
        let start = if handed_over { &answered } else { &unchecked };
        stage_newer(f, json!({ "armed": true, "original": start, "previousHash": digest(&exe) }));
        write_record(f, start);
        let refused = start_local(f).await;
        assert_eq!(refused.state, WorkerState::Unavailable, "{refused:?}");
        assert!(refused.reason.unwrap().contains("Inspan is switching to another release"));
        assert_eq!((&f.record(), &pair(f)["phase"]), (start, &json!("deferred")));

        updating.unlock().unwrap();
        until_record(f, &unchecked).await;
        until_gone(&handoff_file(f)).await;
        until(f, WorkerState::Stopped).await;
        assert_eq!(f.manager.worker().pid, None, "Local was stopped before the update");
        assert_eq!(pair(f)["phase"], "deferred");
        start_local(f).await;
        until_answered(f).await;
        f.manager.shutdown_worker().await;
    }
}

#[tokio::test]
async fn an_update_waits_for_a_check_whose_worker_is_not_up_yet() {
    let (l, _) = waiting(false).await;
    let _updating = lock_updates(&l.f);
    serve_updates(&l.f);
    let newer = stage_newer(&l.f, json!({}));
    let b = Board::on(l.f).await;
    for (phase, answer) in [("testing", "wait"), ("deferred", "go")] {
        edit_pair(&b.f, json!({ "phase": phase }));
        let asked = b.send("POST", "/update/pair", Some(json!({ "id": newer["id"] }))).await;
        assert_eq!(asked.1["answer"], answer, "{phase}");
    }
}

#[tokio::test]
async fn the_updater_gets_its_receipt_after_the_record() {
    for stopped_halfway in [false, true] {
        let l = Local::new(UnriddenRunConfig::default()).await;
        let f = &l.f;
        let answered = f.record();
        let next = paired_target(&l, false, false).await;
        if stopped_halfway {
            next.resume_pair().await.unwrap();
            edit_json(&handoff_file(f), json!({ "phase": "testing", "hostStays": false }));
        }
        next.resume_pair().await.unwrap();
        let receipt = read_json(&handoff_file(f));
        assert_eq!([&receipt["hostStays"], &receipt["phase"]], [&json!(true), &json!("deferred")]);
        assert_eq!((&pair(f)["original"], &pair(f)["phase"]), (&answered, &json!("deferred")));
        assert_ne!(f.record(), answered);
        let written = |file: PathBuf| std::fs::metadata(file).unwrap().modified().unwrap();
        assert!(written(handoff_file(f)) >= written(f.root().join("install.json")));
        starts_healthy(&l, &next).await;
    }
}

#[tokio::test]
async fn local_can_be_checked_while_a_newer_update_is_staged() {
    for answers in [true, false] {
        let (l, answered) = waiting(false).await;
        let updating = lock_updates(&l.f);
        serve_updates(&l.f);
        let unchecked = l.f.record();
        let newer = stage_newer(&l.f, json!({}));
        let control = json!({ "delayMs": 1500 });
        let refuses = json!({ "delayMs": 1500, "status": 529, "code": "unavailable" });
        staged_control(&l.f, if answers { control } else { refuses });
        start_local(&l.f).await;
        if answers {
            until_probed(&l.f).await;
        }
        let b = Board::on(l.f).await;
        let ask = async || b.send("POST", "/update/pair", Some(json!({ "id": newer["id"] }))).await.1["answer"].clone();
        assert_eq!(ask().await, "wait", "the check decides first");

        let kept = if answers {
            until_gone(&check_file(&b.f)).await;
            &unchecked
        } else {
            until_reason(&b.f.manager, "failed its first decision check").await;
            &answered
        };
        assert_eq!(b.f.record(), *kept);
        assert_eq!(read_json(&handoff_file(&b.f))["original"], *kept, "the update starts from what answered");
        assert_eq!(ask().await, "go");
        assert_eq!(read_json(&handoff_file(&b.f))["active"], answers);
        updating.unlock().unwrap();
        b.f.manager.shutdown_worker().await;
    }
}

#[tokio::test]
async fn a_receipt_clears_the_previous_inspan_only_after_a_switch_the_updater_made() {
    for armed in [true, false] {
        let l = Local::new(UnriddenRunConfig::default()).await;
        let f = &l.f;
        let next = paired_target(&l, false, false).await;
        let exe = f.h.dir.path().join("inspan-updated");
        let old = f.h.dir.path().join("inspan-updated.old");
        std::fs::write(&exe, "new").unwrap();
        std::fs::write(&old, "old").unwrap();
        edit_pair(f, json!({ "previous": "0.0.1", "previousHash": digest(&old), "armed": armed }));
        next.resume_pair().await.unwrap();
        let receipt = edit_json(&handoff_file(f), json!({ "binary": digest(&exe) }));
        assert_eq!([&receipt["hostStays"], &receipt["phase"]], [&json!(true), &json!("deferred")]);
        next.catch_up(&exe);
        until_gone(&handoff_file(f)).await;
        assert_eq!(old.exists(), !armed, "an update with --no-restart keeps its copy");
        assert_eq!(pair(f)["phase"], "deferred");
        starts_healthy(&l, &next).await;
    }
}

#[tokio::test]
async fn components_say_that_a_waiting_check_needs_a_start() {
    let (l, _) = waiting(false).await;
    let b = Board::on(l.f).await;
    let worker = b.send("GET", "/api/settings/components", None).await.1["components"][1].clone();
    assert_eq!(
        worker["reason"],
        "Start Local in Decisions & provider to check the new worker. The previous runtime is kept until it answers."
    );
}
