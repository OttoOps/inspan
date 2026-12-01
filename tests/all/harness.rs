use serde_json::json;
use t3_codemode::config::{Config, HarnessKind};
use t3_codemode::config_edit::effective;
use t3_codemode::field;
use t3_codemode::harness::{Features, ReadThread};

use crate::common::*;

#[test]
fn the_harness_key_defaults_to_t3_code_and_stays_out_of_the_shown_config() {
    let config = Config::default();

    assert_eq!(config.harness, HarnessKind::T3code);
    assert!(effective(&config).get("harness").is_none());
    assert_eq!(Config::from_value(json!({"harness": "t3code"})).unwrap().harness, HarnessKind::T3code);
}

#[test]
fn an_unknown_harness_is_rejected_with_its_field() {
    for bad in [json!("codex"), json!(""), json!(3)] {
        let err = Config::from_value(json!({"harness": bad})).unwrap_err();
        assert_eq!(field::of(&err), "harness", "{bad}: {err:#}");
    }
}

#[tokio::test]
async fn the_service_runs_the_configured_harness_against_t3() {
    let h = H::new();

    let harness = h.app.wf.harness();
    let read = harness.read_thread(&ReadThread::latest(WORKER)).await.unwrap();

    assert_eq!(harness.name(), "t3code");
    assert_eq!(harness.features(), Features { interrupt: true, pool_moves: true });
    assert_eq!(read.thread.id, WORKER);
    assert_eq!(read.thread.status, "idle");
    assert!(h.fake.calls().iter().any(|c| c == "t3_thread_read"));
}

#[tokio::test]
async fn saving_the_running_harness_needs_no_restart() {
    let h = H::new();
    std::fs::write(h.dir.path().join("t3cm-config.json"), json!({"harness": "t3code"}).to_string()).unwrap();

    let reloaded = h.app.wf.reload_config().await.unwrap();

    assert!(reloaded.restart.is_empty(), "{:?}", reloaded.restart);
    assert_eq!(h.app.config().harness, HarnessKind::T3code);
}
