use std::sync::Arc;
use std::time::Duration;

use inspan::board::BOARD;
use inspan::config::Config;
use inspan::decide::DecisionsConfig;
use inspan::fake::thread;
use inspan::typesafe::Client;
use serde_json::{Value, json};

use crate::board::{Srv, start};
use crate::common::H;
use crate::typesafe::{Mock, Reply, enabled, status};

const T0: &str = "2026-11-17T12:00:00Z";
const LEGAL: &str = "waiting for the legal team to approve the license";
const CI: &str = "waiting for CI on widgets#81";

fn wait_reply(choice: &str) -> Reply {
    let all = ["external approval", "missing input", "CI", "review", "unclear"];
    let probabilities: serde_json::Map<String, Value> =
        all.iter().map(|&k| (k.to_string(), json!(if k == choice { 0.9 } else { 0.025 }))).collect();
    Reply::Json(
        200,
        json!({
            "model": "jev-1.16.0",
            "answers": { "wait": { "type": "choice", "choice": choice, "confidence": 0.9, "probabilities": probabilities } },
            "usage": { "input_tokens": 40, "output_tokens": 4 }
        }),
        Vec::new(),
    )
}

struct Board {
    s: Srv,
    mock: Arc<Mock>,
    client: Arc<Client>,
    _keys: tempfile::TempDir,
}

impl Board {
    async fn new(decisions: Value, replies: Vec<Reply>) -> Board {
        let keys = tempfile::tempdir().unwrap();
        let typesafe = enabled(keys.path());
        let decisions_config: DecisionsConfig = serde_json::from_value(decisions.clone()).unwrap();
        let config = Config { typesafe: typesafe.clone(), decisions: decisions_config, ..Config::default() };
        let h = H::build(Vec::new(), config);
        let file = json!({ "typesafe": typesafe, "decisions": decisions });
        std::fs::write(h.dir.path().join("inspan-config.json"), file.to_string()).unwrap();
        let (mock, base) = crate::typesafe::start(replies).await;
        let client = h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
        h.app.wf.set_wait_scan_every(Some(Duration::from_secs(3600)));
        Board { s: start(h).await, mock, client, _keys: keys }
    }

    async fn join(&self, who: &str, label: &str) {
        self.s.h.fake.put(thread(who, "idle", T0));
        self.s.h.wf(who, "join", json!({ "parent": BOARD, "label": label, "role": "ticket" })).await;
    }

    async fn gate(&self, who: &str, what: &str) {
        self.s.h.wf(who, "gate", json!({ "open": what })).await;
    }

    async fn state(&self) -> Value {
        self.s.get("/api/state").await
    }

    async fn scan(&self) {
        self.s.h.app.wf.scan_waits();
        tokio::time::timeout(Duration::from_secs(10), self.s.h.app.wf.wait_labels_idle()).await.unwrap();
    }

    async fn settled(&self) -> Value {
        self.scan().await;
        self.state().await
    }

    fn hosted_requests(&self) -> usize {
        self.mock.requests()
    }
}

fn ticket<'a>(state: &'a Value, label: &str) -> &'a Value {
    state["tree"].as_array().unwrap().iter().find(|t| t["label"] == label).unwrap()
}

fn strip_waits(v: &mut Value) {
    match v {
        Value::Object(map) => {
            map.remove("inferredWait");
            map.values_mut().for_each(strip_waits);
        }
        Value::Array(list) => list.iter_mut().for_each(strip_waits),
        _ => {}
    }
}

#[tokio::test]
async fn with_decisions_off_or_the_opt_in_off_nothing_leaves_and_nothing_is_stamped() {
    for decisions in [json!({ "activity": false }), json!({ "provider": "off", "activity": true })] {
        let b = Board::new(decisions.clone(), vec![wait_reply("external approval")]).await;
        b.join("t1", "widgets#12").await;
        b.gate("t1", LEGAL).await;
        let state = b.settled().await;
        assert_eq!(b.hosted_requests(), 0, "{decisions}");
        assert_eq!(b.client.asked(), 0, "{decisions}");
        assert!(ticket(&state, "widgets#12").get("inferredWait").is_none(), "{decisions}: {state}");
        assert_eq!(b.s.h.app.wf.wait_metrics().calls, 0);
    }
}

#[tokio::test]
async fn local_decisions_never_fall_back_to_the_hosted_model() {
    let b = Board::new(json!({ "provider": "unridden", "activity": true }), vec![wait_reply("CI")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", CI).await;
    let state = b.settled().await;
    assert_eq!(b.hosted_requests(), 0, "Sidepull is not installed, so the wait stays unexplained");
    assert_eq!(b.client.asked(), 0);
    assert!(ticket(&state, "widgets#12").get("inferredWait").is_none(), "{state}");
}

#[tokio::test]
async fn refreshes_never_ask_and_each_gate_revision_is_asked_once() {
    let b = Board::new(json!({ "activity": true }), vec![wait_reply("external approval"), wait_reply("CI")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", LEGAL).await;
    for _ in 0..4 {
        b.state().await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(b.hosted_requests(), 0, "a refresh only reads what is already known");
    for _ in 0..3 {
        b.scan().await;
        b.state().await;
    }
    let state = b.state().await;
    assert_eq!(b.hosted_requests(), 1, "one call for one gate across scans and refreshes");
    assert_eq!(
        ticket(&state, "widgets#12")["inferredWait"],
        json!({ "reason": "external_approval", "provider": "typesafe" }),
        "{state}"
    );
    let (_, sent) = b.mock.first();
    assert_eq!(sent["state"], json!(LEGAL), "only the gate's words leave the board");
    assert_eq!(sent["questions"].as_object().unwrap().keys().collect::<Vec<_>>(), ["wait"]);
    assert!(!sent.to_string().contains("widgets#12"), "no board snapshot: {sent}");

    b.gate("t1", CI).await;
    let state = b.state().await;
    assert!(ticket(&state, "widgets#12").get("inferredWait").is_none(), "the old answer is for the old text: {state}");
    let state = b.settled().await;
    assert_eq!(b.hosted_requests(), 2, "new text is a new revision");
    assert_eq!(ticket(&state, "widgets#12")["inferredWait"]["reason"], "ci", "{state}");
    b.settled().await;
    assert_eq!(b.hosted_requests(), 2);
}

#[tokio::test]
async fn an_unsure_answer_is_remembered_and_keeps_the_row_deterministic() {
    let b = Board::new(json!({ "activity": true }), vec![wait_reply("unclear")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", "holding for a bit").await;
    let state = b.settled().await;
    b.settled().await;
    assert_eq!(b.hosted_requests(), 1);
    assert!(ticket(&state, "widgets#12").get("inferredWait").is_none(), "{state}");
    let metrics = b.s.h.app.wf.wait_metrics();
    assert_eq!((metrics.calls, metrics.abstained, metrics.labeled), (1, 1, 0));
}

#[tokio::test]
async fn a_result_that_arrives_after_the_gate_changed_is_dropped() {
    let release = Arc::new(tokio::sync::Notify::new());
    let late = Reply::After(release.clone(), Box::new(wait_reply("external approval")));
    let b = Board::new(json!({ "activity": true }), vec![late, wait_reply("CI")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", LEGAL).await;
    b.s.h.app.wf.scan_waits();
    for _ in 0..200 {
        if b.hosted_requests() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(b.hosted_requests(), 1);
    b.gate("t1", CI).await;
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(10), b.s.h.app.wf.wait_labels_idle()).await.unwrap();
    assert_eq!(b.s.h.app.wf.wait_metrics().stale_discarded, 1);
    let state = b.settled().await;
    assert_eq!(b.hosted_requests(), 2);
    assert_eq!(ticket(&state, "widgets#12")["inferredWait"]["reason"], "ci", "the late approval never shows: {state}");
}

#[tokio::test]
async fn words_that_come_back_while_their_first_request_runs_are_not_asked_twice() {
    let release = Arc::new(tokio::sync::Notify::new());
    let late = Reply::After(release.clone(), Box::new(wait_reply("external approval")));
    let b =
        Board::new(json!({ "activity": true }), vec![late, wait_reply("CI"), wait_reply("external approval")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", LEGAL).await;
    b.s.h.app.wf.scan_waits();
    for _ in 0..200 {
        if b.hosted_requests() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    b.gate("t1", CI).await;
    b.s.h.app.wf.scan_waits();
    for _ in 0..200 {
        if b.hosted_requests() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(b.hosted_requests(), 2, "the CI words are asked about while the legal request still runs");
    b.gate("t1", LEGAL).await;
    b.s.h.app.wf.scan_waits();
    release.notify_one();
    let state = b.settled().await;
    b.settled().await;
    assert_eq!(b.hosted_requests(), 2, "the legal words come back while their request runs, so nothing new is sent");
    assert_eq!(ticket(&state, "widgets#12")["inferredWait"]["reason"], "external_approval", "{state}");
}

#[tokio::test]
async fn words_that_come_back_while_their_first_request_fails_are_not_asked_again() {
    let release = Arc::new(tokio::sync::Notify::new());
    let refused = Reply::After(release.clone(), Box::new(status(401, json!({}))));
    let b =
        Board::new(json!({ "activity": true }), vec![refused, wait_reply("CI"), wait_reply("external approval")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", LEGAL).await;
    b.s.h.app.wf.scan_waits();
    for _ in 0..200 {
        if b.hosted_requests() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    b.gate("t1", CI).await;
    b.s.h.app.wf.scan_waits();
    for _ in 0..200 {
        if b.hosted_requests() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    b.gate("t1", LEGAL).await;
    b.s.h.app.wf.scan_waits();
    release.notify_one();
    b.settled().await;
    let state = b.settled().await;
    assert_eq!(b.hosted_requests(), 2, "a refused request is not retried when its words come back: {state}");
    assert!(ticket(&state, "widgets#12").get("inferredWait").is_none(), "{state}");
}

#[tokio::test]
async fn protocol_gates_cards_pauses_and_running_work_are_never_asked_about() {
    let b = Board::new(json!({ "activity": true }), vec![wait_reply("review")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", "review").await;
    b.join("t2", "widgets#13").await;
    b.gate("t2", LEGAL).await;
    b.s.h.wf("t2", "pause", json!({})).await;
    b.join("t3", "widgets#14").await;
    b.s.h
        .wf(
            "t3",
            "send",
            json!({ "kind": "gate", "gate": "deploy approval", "body": "**ACTION NEEDED:** approve the deploy" }),
        )
        .await;
    let state = b.settled().await;
    assert_eq!(b.hosted_requests(), 0, "{state}");
    for label in ["widgets#12", "widgets#13", "widgets#14"] {
        assert!(ticket(&state, label).get("inferredWait").is_none(), "{label}: {state}");
    }
}

#[tokio::test]
async fn running_work_and_a_protocol_wait_beside_free_text_are_never_asked_about() {
    let b = Board::new(json!({ "activity": true }), vec![wait_reply("external approval")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", LEGAL).await;
    b.s.h.fake.put(thread("t1", "running", T0));
    b.join("t2", "widgets#13").await;
    b.gate("t2", "merge").await;
    b.s.h.fake.put(thread("w2", "idle", T0));
    b.s.h.wf("w2", "join", json!({ "parent": "t2", "label": "widgets#13 PR 1/1", "role": "worker" })).await;
    b.gate("w2", LEGAL).await;
    b.s.h.app.wf.tick().await.unwrap();
    let state = b.settled().await;
    assert_eq!(ticket(&state, "widgets#12")["status"], "running", "{state}");
    assert_eq!(b.hosted_requests(), 0, "{state}");
}

#[tokio::test]
async fn an_answer_that_arrives_after_a_card_opens_is_dropped() {
    let release = Arc::new(tokio::sync::Notify::new());
    let late = Reply::After(release.clone(), Box::new(wait_reply("external approval")));
    let b = Board::new(json!({ "activity": true }), vec![late, wait_reply("external approval")]).await;
    b.join("t1", "widgets#12").await;
    b.gate("t1", LEGAL).await;
    b.s.h.app.wf.scan_waits();
    for _ in 0..200 {
        if b.hosted_requests() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(b.hosted_requests(), 1);
    b.s.h.wf("t1", "send", json!({ "kind": "blocker", "ask": "Ship it or hold?", "options": ["ship", "hold"], "body": "legal replied" })).await;
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(10), b.s.h.app.wf.wait_labels_idle()).await.unwrap();
    assert_eq!(b.s.h.app.wf.wait_metrics().stale_discarded, 1);
    let state = b.settled().await;
    assert_eq!(b.hosted_requests(), 1, "a ticket with a card is not asked about");
    assert!(ticket(&state, "widgets#12").get("inferredWait").is_none(), "{state}");

    let dismissed = b.s.post("/api/cards/a1/dismiss", json!({}), Some(&b.s.csrf()), Some(&b.s.base)).await;
    assert_eq!(dismissed.status(), 200);
    let state = b.settled().await;
    assert_eq!(b.hosted_requests(), 2, "the dropped answer freed its attempt, so the open wait is asked about again");
    assert_eq!(ticket(&state, "widgets#12")["inferredWait"]["reason"], "external_approval", "{state}");
}

#[tokio::test]
async fn a_label_changes_no_card_count_status_or_capacity() {
    let b = Board::new(json!({ "activity": true }), vec![wait_reply("external approval")]).await;
    b.join("t1", "widgets#12").await;
    b.join("t2", "widgets#13").await;
    b.s.h.wf("t2", "send", json!({ "kind": "blocker", "ask": "Fix main first, or merge past it?", "options": ["fix main first", "merge past it"], "body": "main is red" })).await;
    b.gate("t1", LEGAL).await;
    let mut before = b.s.h.app.wf.snapshot().unwrap();
    let after = b.settled().await;
    assert_eq!(ticket(&after, "widgets#12")["inferredWait"]["reason"], "external_approval");
    let mut after = b.s.h.app.wf.snapshot().unwrap();
    assert!(ticket(&after, "widgets#12").get("inferredWait").is_some());
    strip_waits(&mut after);
    strip_waits(&mut before);
    for key in ["cards", "counts", "capacity", "attention"] {
        assert_eq!(before[key], after[key], "{key}");
    }
    let (b_tree, a_tree) = (before["tree"].as_array().unwrap(), after["tree"].as_array().unwrap());
    assert_eq!(b_tree.len(), a_tree.len());
    for (x, y) in b_tree.iter().zip(a_tree) {
        for key in ["label", "status", "gate", "paused", "activeSlots", "done", "thread"] {
            assert_eq!(x[key], y[key], "{key}");
        }
    }
}
