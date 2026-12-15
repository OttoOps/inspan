use std::collections::BTreeMap;
use std::time::Duration;

use crate::common::*;
use inspan::board::{BOARD, LaunchArgs};
use inspan::config::Config;
use inspan::fake::{Failure, Gate, Rule, github_issue, project, provider};
use inspan::store::{LaunchStage, Pending, PendingLaunch};
use serde_json::json;

const OPUS: &str = "claude-opus-5-5";

fn pooled() -> H {
    let c = json!({
        "pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "effort": "high", "strategy": "weighted",
                           "members": [{"instanceId": "claude-a", "weight": 1}, {"instanceId": "claude-b", "weight": 3}]}},
        "board": {"pool": "opus", "askPool": "opus"},
    });
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS]),
        provider("claude-b", "claudeAgent", &[OPUS]),
    ]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h
}

fn args(n: u64) -> LaunchArgs {
    LaunchArgs {
        node: None,
        issue: format!("acme/widgets#{n}"),
        parent_issue: None,
        part: None,
        project: None,
        title: None,
        model: None,
        effort: None,
        profile: None,
        note: None,
    }
}

fn credits(h: &H) -> BTreeMap<String, i64> {
    h.app.store.pool_credits("opus").unwrap().into_iter().filter(|(_, c)| *c != 0).collect()
}

fn unbound_picks(h: &H) -> usize {
    h.app.store.picks("opus", 100).unwrap().iter().filter(|p| p.thread.is_none()).count()
}

fn sends(h: &H) -> usize {
    h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count()
}

fn request_ids(h: &H) -> Vec<String> {
    h.fake.launched().iter().map(|l| l["clientRequestId"].as_str().unwrap_or_default().to_string()).collect()
}

fn reservation(h: &H) -> Pending {
    let pending = h.app.store.pending_all().unwrap();
    assert_eq!(pending.len(), 1, "{pending:?}");
    pending.into_iter().next().unwrap()
}

fn error_cards(h: &H) -> Vec<String> {
    h.app.wf.cards().unwrap().into_iter().filter(|c| c.kind == "error").map(|c| c.text).collect()
}

fn lose_reply(h: &H, call: usize) {
    h.fake.fault(Rule::on("t3_thread_launch").call(call).fail_after_effect(Failure::down("the reply was lost")));
}

fn fail_to_reach(h: &H, call: usize) {
    h.fake.fault(Rule::on("t3_thread_launch").call(call).fail(Failure::down("T3 is restarting")));
}

fn refuse(h: &H, call: usize) {
    h.fake.fault(Rule::on("t3_thread_launch").call(call).fail(Failure::refused("t3_thread_launch: launch refused")));
}

async fn steady_credits() -> BTreeMap<String, i64> {
    let steady = pooled();
    assert_eq!(steady.app.wf.launch_ticket(args(1)).await.unwrap()["ok"], true);
    credits(&steady)
}

async fn settle(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..2_500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    panic!("{what} never settled");
}

#[tokio::test]
async fn a_board_launch_stores_its_request_id_and_stage_before_t3_is_called() {
    let h = pooled();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    let launch = h.app.wf.launch_ticket(args(1));
    let held = async {
        gate.arrived().await;
        let p = reservation(&h);
        gate.release();
        p
    };
    let (out, held) = tokio::join!(launch, held);
    assert_eq!(out.unwrap()["ok"], true);
    assert_eq!(held.thread, None);
    assert_eq!(held.launch.stage, Some(LaunchStage::Dispatching));
    let id = held.launch.client_request_id.clone().expect("a stored clientRequestId");
    assert!(id.starts_with("inspan-board-"), "{id}");
    assert_eq!(held.launch.request.as_ref().unwrap()["clientRequestId"], json!(id));
    assert!(held.launch.pick.is_some(), "{held:?}");
    assert_eq!(request_ids(&h), std::slice::from_ref(&id));
    let after = reservation(&h);
    assert_eq!((after.thread.as_deref(), after.launch.stage), (Some("launch:1"), Some(LaunchStage::AwaitingJoin)));
    assert_eq!(after.launch.client_request_id, Some(id));
    assert_eq!((after.launch.request, after.launch.pick), (None, None));
}

#[tokio::test]
async fn a_launch_whose_reply_was_lost_keeps_its_reservation_and_pick_until_a_resend_confirms_it() {
    let h = pooled();
    lose_reply(&h, 1);
    let out = h.app.wf.launch_ticket(args(1)).await.unwrap();
    assert_eq!((out["ok"].clone(), out["pending"].clone()), (json!(false), json!(true)), "{out}");
    assert!(out["error"].as_str().unwrap().contains("did not confirm"), "{out}");
    assert_eq!(h.fake.launched().len(), 1);
    let held = reservation(&h);
    assert_eq!((held.thread.as_deref(), held.launch.stage), (None, Some(LaunchStage::Dispatching)));
    assert_eq!(held.launch.client_request_id.as_deref(), Some(request_ids(&h)[0].as_str()));
    assert_eq!(unbound_picks(&h), 1);
    let debited = credits(&h);
    assert!(!debited.is_empty());
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 2);
    assert_eq!(h.fake.launched().len(), 1, "the resend found the thread T3 already made");
    let bound = reservation(&h);
    assert_eq!((bound.thread.as_deref(), bound.launch.stage), (Some("launch:1"), Some(LaunchStage::AwaitingJoin)));
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert_eq!(credits(&h), debited);
    assert_eq!(credits(&h), steady_credits().await);

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 2, "a confirmed launch is never resent");
}

#[tokio::test]
async fn a_launch_that_never_reached_t3_launches_once_when_resent() {
    let h = pooled();
    fail_to_reach(&h, 1);
    fail_to_reach(&h, 2);
    let out = h.app.wf.launch_ticket(args(1)).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let id = reservation(&h).launch.client_request_id.unwrap();
    h.app.wf.resume_launches().await.unwrap();
    assert!(h.fake.launched().is_empty());
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(request_ids(&h), [id]);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(unbound_picks(&h), 0);
}

#[tokio::test]
async fn a_restarted_service_resends_a_dispatching_launch_with_its_stored_request_id() {
    let mut h = pooled();
    lose_reply(&h, 1);
    h.app.wf.launch_ticket(args(1)).await.unwrap();
    let id = reservation(&h).launch.client_request_id.unwrap();
    h.reopen();
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(request_ids(&h), std::slice::from_ref(&id));
    assert_eq!(sends(&h), 2);
    let bound = reservation(&h);
    assert_eq!((bound.thread.as_deref(), bound.launch.client_request_id), (Some("launch:1"), Some(id)));
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(credits(&h), steady_credits().await);
}

#[tokio::test]
async fn a_resend_t3_refuses_drops_the_reservation_and_refunds_the_pick_once() {
    let h = pooled();
    fail_to_reach(&h, 1);
    refuse(&h, 2);
    h.app.wf.launch_ticket(args(1)).await.unwrap();
    assert_eq!(unbound_picks(&h), 1);
    h.app.wf.resume_launches().await.unwrap();
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
    let errors = error_cards(&h);
    assert!(errors.len() == 1 && errors[0].contains("launch refused"), "{errors:?}");
    h.app.wf.resume_launches().await.unwrap();
    assert!(credits(&h).is_empty(), "a second pass refunds nothing more: {:?}", credits(&h));
    assert_eq!(error_cards(&h).len(), 1);
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn an_in_flight_launch_is_not_resent_by_a_concurrent_pass() {
    let h = pooled();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let launch = h.app.wf.launch_ticket(args(1));
    let pass = async {
        gate.arrived().await;
        h.app.wf.resume_launches().await.unwrap();
        let resent = sends(&h);
        gate.release();
        resent
    };
    let (out, resent) = tokio::join!(launch, pass);
    assert_eq!(out.unwrap()["ok"], true);
    assert_eq!(resent, 1);
    assert_eq!(sends(&h), 1);
}

#[tokio::test]
async fn a_reservation_t3_was_never_asked_to_launch_is_dropped_after_a_restart() {
    let h = pooled();
    let params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    let row = |label: &str, stage: Option<LaunchStage>| Pending {
        parent: BOARD.into(),
        label: label.into(),
        role: "ticket".into(),
        params,
        at: T0.into(),
        reported: false,
        thread: None,
        link: None,
        project: Some("p-widgets".into()),
        identity: Default::default(),
        brief: None,
        nudged: None,
        unlinked: false,
        launch: PendingLaunch { stage, client_request_id: Some(format!("inspan-board-{label}")), ..Default::default() },
        launch_id: None,
        profile: None,
    };
    h.app.store.pending_put(&row("widgets#7", Some(LaunchStage::Preparing))).unwrap();
    h.app.store.pending_put(&row("widgets#8", None)).unwrap();
    h.app.wf.resume_launches().await.unwrap();
    let left: Vec<String> = h.app.store.pending_all().unwrap().into_iter().map(|p| p.label).collect();
    assert_eq!(left, ["widgets#8"]);
    assert_eq!(sends(&h), 0);
}

#[test]
fn a_pending_row_stored_before_launch_stages_still_loads() {
    let legacy = json!({"parent": BOARD, "label": "widgets#1", "role": "ticket",
                        "params": {"down": 45, "miss": 2, "stall": 240}, "at": T0, "reported": false});
    let p: Pending = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(p.launch, PendingLaunch::default());
    assert_eq!(serde_json::to_value(&p).unwrap(), legacy);
}

#[tokio::test]
async fn a_board_ask_stores_its_request_id_before_t3_is_called() {
    let h = pooled();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    let ask = h.app.wf.ask("What is running?");
    let held = async {
        gate.arrived().await;
        let stored = h.app.store.ask_launches().unwrap();
        gate.release();
        stored
    };
    let (out, held) = tokio::join!(ask, held);
    let out = out.unwrap();
    assert_eq!(held.len(), 1, "{held:?}");
    assert!(held[0].client_request_id.starts_with("inspan-ask-"));
    assert!(held[0].pick.is_some());
    assert_eq!(request_ids(&h), [held[0].client_request_id.clone()]);
    assert_eq!(out["thread"], "launch:1", "{out}");
    assert!(h.app.store.ask_launches().unwrap().is_empty());
}

#[tokio::test]
async fn a_board_ask_whose_reply_was_lost_is_recorded_once_when_resent() {
    let h = pooled();
    lose_reply(&h, 1);
    let e = h.app.wf.ask("What is running?").await.unwrap_err();
    assert!(format!("{e:#}").contains("did not confirm"), "{e:#}");
    assert!(h.app.wf.asks().unwrap().is_empty());
    let stored = h.app.store.ask_launches().unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(request_ids(&h), [stored[0].client_request_id.clone()]);
    assert_eq!(unbound_picks(&h), 1);
    let debited = credits(&h);

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 2);
    assert_eq!(h.fake.launched().len(), 1);
    let asks = h.app.wf.asks().unwrap();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["thread"], "launch:1");
    assert!(h.app.store.ask_launches().unwrap().is_empty());
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(credits(&h), debited);
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!((sends(&h), h.app.wf.asks().unwrap().len()), (2, 1));
}

#[tokio::test]
async fn a_peer_refund_during_an_ordinary_ask_resend_archives_the_thread() {
    let h = pooled();
    lose_reply(&h, 1);
    h.app.wf.ask("What is running?").await.unwrap_err();
    let request = &h.app.store.ask_launches().unwrap()[0].client_request_id;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate_after_effect(&gate));
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(h.app.wf.resume_launches(), async {
            gate.arrived().await;
            assert!(h.peer().store.ask_launch_refund(request).unwrap());
            gate.release();
        })
    })
    .await
    .unwrap();
    result.unwrap();
    assert!(h.app.wf.asks().unwrap().is_empty());
    assert!(credits(&h).is_empty());
    assert_eq!(h.fake.organized(), vec![json!({"threadId":"launch:1", "action":"archive"})]);
}

#[tokio::test]
async fn a_board_ask_t3_refuses_on_resend_refunds_its_pick_once() {
    let h = pooled();
    fail_to_reach(&h, 1);
    refuse(&h, 2);
    assert!(h.app.wf.ask("What is running?").await.is_err());
    assert_eq!(unbound_picks(&h), 1);
    h.app.wf.resume_launches().await.unwrap();
    assert!(h.app.store.ask_launches().unwrap().is_empty());
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
    let errors = error_cards(&h);
    assert!(errors.len() == 1 && errors[0].contains("launch refused"), "{errors:?}");
    h.app.wf.resume_launches().await.unwrap();
    assert!(credits(&h).is_empty());
    assert!(h.app.wf.asks().unwrap().is_empty());
}

fn pooled_triage() -> H {
    let h = pooled();
    h.github.set_issue("acme/widgets", github_issue(1, "Login bug", &[], T0));
    h
}

#[tokio::test]
async fn a_dropped_triage_caller_keeps_the_pick_for_the_resend() {
    let h = pooled_triage();
    drop_scratch_and_resend(&h, h.app.wf.start_flow_triage()).await;

    let h = pooled_triage();
    drop_scratch_and_resend(&h, h.app.start_flow_triage()).await;
}

#[tokio::test]
async fn a_dropped_triage_with_a_model_error_leaves_one_redacted_card() {
    let h = pooled_triage();
    let gate = Gate::new();
    h.fake.set_voice("https://example.test", &["private detail"]);
    h.fake.fault(Rule::on("orchestrator_capabilities").gate(&gate));
    h.fake.fault(Rule::on("orchestrator_capabilities").fail(Failure::down("private detail")));
    drop_at_gate(h.app.start_flow_triage(), &gate).await;
    gate.release();
    settle("triage failure", || !error_cards(&h).is_empty()).await;
    let cards = error_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].contains("Cannot start DAG triage") && !cards[0].contains("private detail"), "{cards:?}");
}

#[tokio::test]
async fn a_dropped_resolver_caller_keeps_the_pick_for_the_resend() {
    let lines = vec![("the login bug".to_string(), None)];
    let h = pooled();
    drop_scratch_and_resend(&h, h.app.wf.start_launch_resolve(lines.clone())).await;

    let h = pooled();
    drop_scratch_and_resend(&h, h.app.resolve_launch_lines(lines)).await;
}

async fn drop_at_gate<T: std::fmt::Debug>(start: impl Future<Output = T>, gate: &Gate) {
    tokio::select! {
        result = start => panic!("the start finished while T3 held its call: {result:?}"),
        _ = gate.arrived() => {}
    }
}

async fn release_unconfirmed(h: &H, gate: &Gate) {
    let mut changed = h.app.wf.subscribe();
    gate.release();
    tokio::time::timeout(Duration::from_secs(5), changed.recv()).await.unwrap().unwrap();
    assert!(error_cards(h).is_empty());
}

async fn drop_scratch_and_resend<T: std::fmt::Debug>(h: &H, start: impl Future<Output = T>) {
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&gate));
    lose_reply(h, 1);
    drop_at_gate(start, &gate).await;
    let requests = h.app.store.ask_launches().unwrap();
    assert_eq!(requests.len(), 1);
    let pick = requests[0].pick.as_ref().unwrap();
    assert_eq!(unbound_picks(h), 1);
    assert!(!pick.debit.is_empty());
    assert_eq!(credits(h), pick.debit);
    release_unconfirmed(h, &gate).await;
    assert_eq!(credits(h), pick.debit);
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(h), 2);
    assert_eq!(request_ids(h), [requests[0].client_request_id.clone()]);
    assert!(h.app.store.ask_launches().unwrap().is_empty());
    assert_eq!(h.app.store.pick_get(pick.seq).unwrap().unwrap().thread.as_deref(), Some("launch:1"));
    assert_eq!(credits(h), pick.debit);
    assert!(error_cards(h).is_empty());
}

#[tokio::test]
async fn a_dropped_triage_refused_on_resend_reports_only_the_refusal() {
    let h = pooled_triage();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    fail_to_reach(&h, 1);
    refuse(&h, 2);
    drop_at_gate(h.app.start_flow_triage(), &gate).await;
    release_unconfirmed(&h, &gate).await;
    h.app.wf.resume_launches().await.unwrap();
    let cards = error_cards(&h);
    assert!(cards.len() == 1 && cards[0].contains("launch refused"), "{cards:?}");
    assert!(credits(&h).is_empty());
}

#[tokio::test]
async fn a_dropped_duplicate_triage_leaves_no_failure_card() {
    let h = pooled_triage();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    let first = h.app.start_flow_triage();
    let duplicate = async {
        gate.arrived().await;
        tokio::select! {
            biased;
            result = h.app.start_flow_triage() => panic!("duplicate finished before the first launch: {result:?}"),
            _ = tokio::task::yield_now() => {}
        }
        gate.release();
    };
    let (first, ()) = tokio::join!(first, duplicate);
    first.unwrap();
    let conflict = h.app.start_flow_triage().await.unwrap_err();
    assert!(conflict.is::<inspan::flow_triage::TriageRunning>());
    assert!(error_cards(&h).is_empty());
}

#[tokio::test]
async fn a_failed_scratch_pick_binding_keeps_the_request_for_recovery() {
    let mut h = pooled_triage();
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER refuse_binding BEFORE UPDATE ON pool_picks
         BEGIN SELECT RAISE(FAIL, 'binding refused'); END;",
    )
    .unwrap();
    let err = h.app.wf.start_flow_triage().await.unwrap_err();
    assert!(format!("{err:#}").contains("binding refused"), "{err:#}");
    let pending = h.app.store.ask_launches().unwrap();
    assert_eq!(pending.len(), 1);
    let pick = pending[0].pick.as_ref().unwrap();
    assert!(!h.app.store.pick_release(pick.seq).unwrap());
    assert!(h.app.store.asks_unbriefed().unwrap().is_empty());
    assert!(h.fake.sent().is_empty());

    db.execute_batch("DROP TRIGGER refuse_binding").unwrap();
    h.reopen();
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(request_ids(&h), [pending[0].client_request_id.clone()]);
    assert_eq!(h.app.store.pick_get(pick.seq).unwrap().unwrap().thread.as_deref(), Some("launch:1"));
    assert_eq!(credits(&h), pick.debit);
    assert_eq!(h.fake.sent().len(), 1);
}

#[tokio::test]
async fn a_resolver_pick_stays_bound_when_the_launch_note_fails() {
    for resend in [false, true] {
        let h = pooled();
        let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
        db.execute_batch(
            "CREATE TRIGGER refuse_note BEFORE INSERT ON messages WHEN NEW.body LIKE 'Launch resolver launched %'
             BEGIN SELECT RAISE(FAIL, 'note refused'); END;",
        )
        .unwrap();
        let start = h.app.wf.start_launch_resolve(vec![("the login bug".into(), None)]);
        if resend {
            drop_scratch_and_resend(&h, start).await;
        } else {
            start.await.unwrap();
        }
        let pick = h.app.store.pick_by_thread("launch:1").unwrap().unwrap();
        assert!(pick.handle.is_none());
        assert!(h.app.store.ask_launches().unwrap().is_empty());
        assert_eq!(h.fake.sent().len(), 1);
    }
}

#[tokio::test]
async fn a_refused_brief_keeps_the_confirmed_scratch_threads_pick() {
    let h = pooled_triage();
    refuse_brief(&h, h.app.start_flow_triage()).await;

    let h = pooled();
    refuse_brief(&h, h.app.resolve_launch_lines(vec![("the login bug".into(), None)])).await;
}

async fn refuse_brief<T: std::fmt::Debug>(h: &H, start: impl Future<Output = T>) {
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").gate(&gate));
    h.fake.fault(Rule::on("t3_thread_send").fail(Failure::refused("brief refused")));
    drop_at_gate(start, &gate).await;
    let debited = credits(h);
    assert!(!debited.is_empty());
    assert!(h.app.store.pick_by_thread("launch:1").unwrap().is_some());
    gate.release();
    settle("brief refusal", || !error_cards(h).is_empty()).await;
    assert_eq!(error_cards(h).len(), 1);
    assert_eq!(credits(h), debited);
    assert!(h.app.store.pick_by_thread("launch:1").unwrap().is_some());
}

#[tokio::test]
async fn a_dropped_caller_of_an_unconfirmed_launch_leaves_it_to_the_resend() {
    let h = pooled();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&gate));
    lose_reply(&h, 1);
    tokio::select! {
        _ = h.app.wf.launch_ticket(args(1)) => panic!("the caller finished while T3 held the launch"),
        _ = gate.arrived() => {}
    }
    gate.release();
    settle("unconfirmed launch", || {
        h.app.wf.cards().unwrap().iter().any(|c| c.kind == "error" && c.text.contains("did not confirm"))
    })
    .await;
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test]
async fn a_ticket_that_joins_before_its_lost_reply_keeps_its_request_until_t3_names_it() {
    let h = pooled();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&gate));
    lose_reply(&h, 1);
    let launch = h.app.wf.launch_ticket(args(1));
    let join = async {
        gate.arrived().await;
        h.exec_as("launch:1", &join_call(&h)).await;
        gate.release();
    };
    let (out, ()) = tokio::join!(launch, join);
    assert_eq!(out.unwrap()["pending"], true);
    let held = reservation(&h);
    assert_eq!((held.thread, held.launch.stage), (None, Some(LaunchStage::Dispatching)));
    assert_eq!(h.app.store.children(BOARD, true).unwrap().len(), 1);
    assert_eq!(unbound_picks(&h), 1);

    h.app.wf.resume_launches().await.unwrap();

    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert_eq!(h.app.store.children(BOARD, true).unwrap().len(), 1);
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert_eq!(sends(&h), 2);
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 2);
}

#[tokio::test]
async fn another_thread_joining_under_an_unconfirmed_launchs_label_does_not_take_its_pick() {
    let h = pooled();
    lose_reply(&h, 1);
    assert_eq!(h.app.wf.launch_ticket(args(1)).await.unwrap()["pending"], true);

    h.exec_as("stranger", &join_call(&h)).await;

    let held = reservation(&h);
    assert_eq!((held.thread, held.launch.stage), (None, Some(LaunchStage::Dispatching)));
    assert!(held.launch.request.is_some());
    assert_eq!(unbound_picks(&h), 1);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
}

async fn resend_after_replacement(h: &H) -> Pending {
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let replace = async {
        gate.arrived().await;
        let mut replacement = reservation(h);
        replacement.launch.client_request_id = Some("inspan-board-replacement".into());
        h.app.store.pending_put(&replacement).unwrap();
        gate.release();
        replacement
    };
    let (resumed, replacement) = tokio::join!(h.app.wf.resume_launches(), replace);
    resumed.unwrap();
    replacement
}

#[tokio::test]
async fn a_late_confirmation_leaves_a_replacement_reservation_alone() {
    let h = pooled();
    lose_reply(&h, 1);
    assert_eq!(h.app.wf.launch_ticket(args(1)).await.unwrap()["pending"], true);

    let replacement = resend_after_replacement(&h).await;

    assert_eq!(reservation(&h), replacement);
}

#[tokio::test]
async fn a_late_refusal_leaves_a_replacement_reservation_and_its_pick_alone() {
    let h = pooled();
    lose_reply(&h, 1);
    assert_eq!(h.app.wf.launch_ticket(args(1)).await.unwrap()["pending"], true);
    refuse(&h, 1);

    let replacement = resend_after_replacement(&h).await;

    assert_eq!(reservation(&h), replacement);
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());
}

fn join_call(h: &H) -> String {
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    msg.lines().find(|l| l.starts_with("async () =>")).expect("join call in brief").to_string()
}

#[tokio::test]
async fn an_old_ticket_rejoining_leaves_a_relaunchs_unconfirmed_reservation_alone() {
    let h = pooled();
    assert_eq!(h.app.wf.launch_ticket(args(1)).await.unwrap()["ok"], true);
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let call = msg.lines().find(|l| l.starts_with("async () =>")).expect("join call in brief").to_string();
    h.exec_as("launch:1", &call).await;
    h.fake.put(inspan::fake::thread("launch:1", "idle", T0));
    assert_eq!(h.app.wf.close_ticket("launch:1", false).await.unwrap()["closed"], true);
    lose_reply(&h, 1);
    let relaunch = h.app.wf.launch_ticket(args(1)).await.unwrap();
    assert_eq!(relaunch["pending"], true, "{relaunch}");
    h.exec_as("launch:1", &call).await;
    let held = reservation(&h);
    assert_eq!((held.thread, held.launch.stage), (None, Some(LaunchStage::Dispatching)));
    assert_eq!(unbound_picks(&h), 1);
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:2"));
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:2"));
    h.exec_as("launch:1", &call).await;
    let confirmed = reservation(&h);
    assert_eq!(
        (confirmed.thread.as_deref(), confirmed.launch.stage),
        (Some("launch:2"), Some(LaunchStage::AwaitingJoin))
    );
}

#[tokio::test]
async fn a_resent_board_ask_times_its_answer_from_when_t3_confirms_it() {
    let h = pooled();
    fail_to_reach(&h, 1);
    assert!(h.app.wf.ask("What is running?").await.is_err());
    h.clock.advance_minutes(24 * 60);
    h.app.wf.board_tick().await.unwrap();
    let asks = h.app.wf.asks().unwrap();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["status"], "running", "{}", asks[0]);
    assert_eq!(asks[0]["at"], "2026-11-18T12:00:00Z");
}

#[tokio::test]
async fn a_resend_refuses_to_dispatch_and_rolls_back_when_the_issue_node_moved() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    assert_eq!(unbound_picks(&h), 1);
    let held = reservation(&h);
    assert_eq!(held.identity.issue_node.as_deref(), Some("I_orig_1"));
    assert_eq!(held.launch.after.as_ref().and_then(|a| a.status_node.as_deref()), Some("I_orig_1"));

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1, "resend must not call T3 once the slug moved");
    assert!(h.fake.launched().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
    let errors = error_cards(&h);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("now points at another issue"), "{errors:?}");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write");

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(error_cards(&h).len(), 1);
}

#[tokio::test]
async fn a_resend_defers_while_github_cannot_confirm_the_issue_node_then_resumes() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    assert_eq!(unbound_picks(&h), 1);

    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("GitHub is down")));
    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1, "resend must not dispatch without confirming the node");
    assert!(h.fake.launched().is_empty());
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1, "pick stays held while GitHub is unreachable");
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 2);
    assert_eq!(h.fake.launched().len(), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.github.issue_status("acme/widgets", 1).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_lost_reply_launch_whose_node_moved_reconciles_the_created_thread_without_resending() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    assert_eq!(h.fake.launched().len(), 1);
    assert_eq!(unbound_picks(&h), 1);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1, "must reconcile read-only without calling t3_thread_launch");
    let bound = reservation(&h);
    assert_eq!((bound.thread.as_deref(), bound.launch.stage), (Some("launch:1"), Some(LaunchStage::AwaitingJoin)));
    assert_eq!(unbound_picks(&h), 0, "the pick stays bound to the created thread");
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write on another issue");

    let joined = h.exec_as("launch:1", &join_call(&h)).await;
    assert!(!joined.is_error, "{}", joined.text);
    assert_eq!(h.app.store.children(BOARD, true).unwrap().len(), 1);
}

#[tokio::test]
async fn an_early_joined_launch_whose_node_moved_binds_its_pick_and_retires_pending() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let joined = h.exec_as("launch:1", &join_call(&h)).await;
    assert!(!joined.is_error, "{}", joined.text);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1, "must not resend launch after node moved");
    assert!(h.app.store.pending_all().unwrap().is_empty(), "pending row retires cleanly");
    assert_eq!(h.app.store.children(BOARD, true).unwrap().len(), 1, "joined ticket stays live");
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
}

#[tokio::test]
async fn a_moved_node_resend_defers_rollback_while_t3_cannot_check_launch_status() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);
    h.fake.fault(Rule::on("t3_thread_launch_status").call(1).fail(Failure::down("T3 is down")));

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1, "pick stays held until T3 confirms no thread was created");
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert_eq!(error_cards(&h).len(), 1);
}

#[tokio::test]
async fn a_resend_dispatches_and_moves_status_when_the_issue_node_still_matches() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 2);
    assert_eq!(h.fake.launched().len(), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(h.github.issue_status("acme/widgets", 1).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_fork_inheriting_the_launch_prompt_is_not_bound_as_the_original_launch() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let launched = h.fake.launched()[0].clone();
    let msg = launched["message"].as_str().unwrap().to_string();
    let title = launched["title"].as_str().unwrap().to_string();

    // Put a fork and a later-message bystander with the same title so they would sort before "launch:1" in BTreeMap.
    let mut fork = inspan::fake::thread("a-fork", "running", T0);
    fork["title"] = json!(title);
    fork["projectId"] = json!("p-widgets");
    h.fake.put(fork);
    h.fake.set_items(
        "a-fork",
        vec![json!({
            "position": 0,
            "type": "user_message",
            "visibility": "inherited",
            "sourceThreadId": "launch:1",
            "text": msg,
        })],
    );
    let mut bystander = inspan::fake::thread("a-bystander", "running", T0);
    bystander["title"] = json!(title);
    bystander["projectId"] = json!("p-widgets");
    h.fake.put(bystander);
    h.fake.set_items(
        "a-bystander",
        vec![
            json!({"position": 2, "type": "user_message", "visibility": "local", "sourceThreadId": "a-bystander", "textTruncated": false, "text": msg}),
            json!({"position": 0, "type": "user_message", "visibility": "local", "sourceThreadId": "a-bystander", "textTruncated": false, "text": "unrelated"}),
        ],
    );

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
}

#[tokio::test]
async fn an_early_joined_launch_reconciles_by_launch_id_without_listing_threads() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let joined = h.exec_as("launch:1", &join_call(&h)).await;
    assert!(!joined.is_error, "{}", joined.text);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);
    let list_calls_before = h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count();
    let status_calls_before = h.fake.calls().iter().filter(|c| *c == "t3_thread_launch_status").count();
    h.fake.fault(Rule::on("t3_thread_list").fail(Failure::down("list should not be needed")));
    h.fake.fault(Rule::on("t3_thread_launch_status").fail(Failure::down("launch status should not be needed")));

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count(), list_calls_before);
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_launch_status").count(), status_calls_before);
}

#[tokio::test]
async fn a_large_project_resumes_its_moved_node_scan_across_passes() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    for i in 0..2_050 {
        let mut th = inspan::fake::thread(&format!("old-{i:04}"), "idle", "2026-11-16T00:00:00Z");
        th["title"] = json!(format!("Old thread {i}"));
        th["projectId"] = json!("p-widgets");
        h.fake.put(th);
    }

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching), "first pass pauses at 20 pages");
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(
        reservation(&h).launch.stage,
        Some(LaunchStage::Dispatching),
        "unsupported launch status defers rollback even after completing page 21"
    );
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());
    assert_eq!(sends(&h), 1);
}

#[tokio::test]
async fn a_partial_transcript_missing_provenance_defers_instead_of_binding_or_refunding() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    // Drop visibility and sourceThreadId from the transcript item.
    h.fake.set_items("launch:1", vec![json!({"position": 0, "type": "user_message", "text": msg})]);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1, "missing provenance must stay inconclusive");
    assert!(error_cards(&h).is_empty());
}

#[tokio::test]
async fn an_archived_thread_shifting_a_resumed_scan_restarts_and_finds_the_created_launch() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    // Seed 2,000 threads that sort BEFORE "launch:1" in FakeT3's BTreeMap so "launch:1" sits past page 20.
    for i in 0..2_000 {
        let mut th = inspan::fake::thread(&format!("a-{i:04}"), "idle", "2026-11-16T00:00:00Z");
        th["title"] = json!(format!("Old thread {i}"));
        th["projectId"] = json!("p-widgets");
        h.fake.put(th);
    }

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    // Pass 1 scans pages 1..=20 (1,981 threads) and pauses before reaching "launch:1".
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));

    // Remove an earlier thread (simulating archive on page 1) so "launch:1" shifts left in offset pagination!
    h.fake.remove("a-0000");

    // Pass 2 detects the total/boundary shift and restarts instead of skipping "launch:1" and refunding.
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());

    // Pass 3 (fresh pages 1..=20) + Pass 4 (page 21) reach "launch:1" and reconcile it cleanly.
    h.app.wf.resume_launches().await.unwrap();
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(unbound_picks(&h), 0);
    assert!(error_cards(&h).is_empty());
}

#[tokio::test]
async fn an_early_joined_deep_thread_reconciles_from_after_position_minus_one() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let mut items = vec![json!({
        "position": 0,
        "type": "user_message",
        "visibility": "local",
        "sourceThreadId": "launch:1",
        "textTruncated": false,
        "text": msg,
    })];
    for pos in 1..=1_200 {
        items.push(json!({
            "position": pos,
            "type": "assistant_message",
            "visibility": "local",
            "sourceThreadId": "launch:1",
            "textTruncated": false,
            "text": "work",
        }));
    }
    h.fake.set_items("launch:1", items);
    let joined = h.exec_as("launch:1", &join_call(&h)).await;
    assert!(!joined.is_error, "{}", joined.text);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
}

#[tokio::test]
async fn an_inconclusive_candidate_does_not_block_reconciling_a_later_matching_launch() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let title = h.fake.launched()[0]["title"].as_str().unwrap().to_string();
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();

    // Put an inconclusive candidate sorting BEFORE "launch:1" (truncated prefix of the prompt with no itemId).
    let mut blocker = inspan::fake::thread("a-truncated", "running", T0);
    blocker["title"] = json!(title);
    blocker["projectId"] = json!("p-widgets");
    h.fake.put(blocker);
    h.fake.set_items(
        "a-truncated",
        vec![json!({
            "position": 0,
            "type": "user_message",
            "visibility": "local",
            "sourceThreadId": "a-truncated",
            "textTruncated": true,
            "text": msg.chars().take(40).collect::<String>(),
        })],
    );

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert!(
        h.fake.calls().iter().filter(|c| *c == "t3_thread_read").count() >= 2,
        "must follow nextTextOffset continuation chunk"
    );
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
}

#[tokio::test]
async fn a_truncated_opening_message_follows_next_text_offset_to_match_launch_id() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h
        .app
        .wf
        .launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), note: Some("x".repeat(25_000)), ..args(1) })
        .await
        .unwrap();
    assert_eq!(out["pending"], true, "{out}");

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert!(
        h.fake.calls().iter().filter(|c| *c == "t3_thread_read").count() >= 2,
        "must follow nextTextOffset continuation chunk"
    );
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
}

#[tokio::test]
async fn a_quoted_launch_id_or_already_linked_thread_is_not_reconciled() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let title = h.fake.launched()[0]["title"].as_str().unwrap().to_string();
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let launch_id = reservation(&h).launch_id.unwrap();

    // 1) A diagnostic thread in the same project quoting the launch ID in its opening local message.
    let mut quoted = inspan::fake::thread("a-quoted", "running", T0);
    quoted["title"] = json!(title);
    quoted["projectId"] = json!("p-widgets");
    h.fake.put(quoted);
    h.fake.set_items(
        "a-quoted",
        vec![json!({
            "position": 0,
            "type": "user_message",
            "visibility": "local",
            "sourceThreadId": "a-quoted",
            "textTruncated": false,
            "text": format!("Investigating launch failure for launchId: {launch_id:?}\n\n{msg}"),
        })],
    );

    // 2) A thread already linked to another launch in the store with the same title and message text.
    let mut other_linked = inspan::fake::thread("a-linked-other", "running", T0);
    other_linked["title"] = json!(title);
    other_linked["projectId"] = json!("p-widgets");
    h.fake.put(other_linked);
    h.fake.set_items(
        "a-linked-other",
        vec![json!({
            "position": 0,
            "type": "user_message",
            "visibility": "local",
            "sourceThreadId": "a-linked-other",
            "textTruncated": false,
            "text": msg,
        })],
    );
    let joined = h
        .exec_as(
            "a-linked-other",
            &format!("async () => wf.join({{ parent: {BOARD:?}, label: \"other-ticket\", role: \"ticket\" }})"),
        )
        .await;
    assert!(!joined.is_error, "{}", joined.text);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert_eq!(h.app.store.link_get("a-linked-other").unwrap().unwrap().label, "other-ticket");
}

#[tokio::test]
async fn a_missing_item_type_or_text_truncated_flag_defers_instead_of_refunding() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    // Missing `type` (null) on the opening item must be treated as inconclusive, never absent.
    h.fake.set_items("launch:1", vec![json!({"position": 0, "type": null, "text": "partial"})]);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());

    // Now test missing `textTruncated` on a non-matching local opener.
    h.fake.set_items(
        "launch:1",
        vec![json!({
            "position": 0,
            "type": "user_message",
            "visibility": "local",
            "sourceThreadId": "launch:1",
            "text": "prefix without needle",
        })],
    );
    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());
}

#[tokio::test]
async fn an_in_flight_launch_status_defers_rollback_until_t3_commits() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let req_id = reservation(&h).launch.client_request_id.unwrap();

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);
    let list_calls_before = h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count();
    h.fake.fault(Rule::on("t3_thread_list").fail(Failure::down("list should not be needed")));

    // Gap 1: client timed out while T3 still has the launch in flight.
    h.fake.set_launch_in_flight(&req_id);
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));

    // Also verify "pending" is treated as InFlight.
    h.fake.set_launch_status(&req_id, json!({"status": "pending"}));
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());

    // Once T3 commits the thread, launch_status returns Found and reconciles it.
    let mut late = inspan::fake::thread("launch:late", "running", T0);
    late["projectId"] = json!("p-widgets");
    h.fake.put(late);
    h.fake.set_launch_status(
        &req_id,
        json!({
            "status": "found",
            "threadId": "launch:late",
            "link": "https://t3/launch:late",
            "threadStatus": "running",
            "runId": "run:launch:late:1",
        }),
    );
    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1, "must reconcile without resending");
    let bound = reservation(&h);
    assert_eq!((bound.thread.as_deref(), bound.launch.stage), (Some("launch:late"), Some(LaunchStage::AwaitingJoin)));
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:late"));
    assert!(error_cards(&h).is_empty());
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count(), list_calls_before);
}

#[tokio::test]
async fn an_archived_lost_reply_thread_reconciles_via_launch_status() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    // Gap 3: thread is archived before wf.join, so t3_thread_list excludes it.
    h.fake.archive("launch:1");
    let listed = h.app.wf.harness().list_threads(&inspan::harness::ListThreads::default()).await.unwrap();
    assert!(!listed.items.iter().any(|t| t.id == "launch:1"), "archived thread must be excluded from active listings");

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    let bound = reservation(&h);
    assert_eq!((bound.thread.as_deref(), bound.launch.stage), (Some("launch:1"), Some(LaunchStage::AwaitingJoin)));
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
}

#[tokio::test]
async fn a_large_project_reconciles_via_launch_status_without_scanning_thread_lists() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    // Gap 2: thousands of threads + multi-page churn cannot interfere because launch_status avoids t3_thread_list.
    for i in 0..2_050 {
        let mut th = inspan::fake::thread(&format!("a-{i:04}"), "idle", "2026-11-16T00:00:00Z");
        th["title"] = json!(format!("Old thread {i}"));
        th["projectId"] = json!("p-widgets");
        h.fake.put(th);
    }
    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);
    let list_calls_before = h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count();
    h.fake.fault(Rule::on("t3_thread_list").fail(Failure::down("list should not be needed")));

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"));
    assert_eq!(unbound_picks(&h), 0);
    assert!(error_cards(&h).is_empty());
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count(), list_calls_before);
}

#[tokio::test]
async fn a_rejected_launch_status_rolls_back_the_reservation_and_refunds_the_pick() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let req_id = reservation(&h).launch.client_request_id.unwrap();
    h.fake.set_launch_rejected(&req_id, Some("provider unavailable"));
    let list_calls_before = h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count();
    h.fake.fault(Rule::on("t3_thread_list").fail(Failure::down("list should not be needed")));

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
    let errors = error_cards(&h);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("now points at another issue"), "{errors:?}");
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count(), list_calls_before);
}

#[tokio::test]
async fn an_unsupported_launch_status_reconciles_found_threads_but_defers_rollback_on_miss() {
    // Part 1: negative scan defers rollback when t3_thread_launch_status is unsupported.
    let miss = pooled();
    miss.fake.set_launch_status_unsupported(true);
    miss.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    miss.github.set_issue("acme/widgets", first.clone());
    fail_to_reach(&miss, 1);

    let out = miss.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    miss.github.set_issue("acme/widgets", other.clone());

    miss.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&miss), 1);
    assert_eq!(reservation(&miss).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&miss), 1, "negative list scan must not roll back without authoritative launch_status");
    assert!(error_cards(&miss).is_empty(), "{:?}", error_cards(&miss));
    assert!(miss.fake.calls().iter().any(|c| c == "t3_thread_list"));

    // Part 2: positive discovery still reconciles via list_threads when launch_status is unsupported.
    let found = pooled();
    found.fake.set_launch_status_unsupported(true);
    found.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    found.github.set_issue("acme/widgets", first);
    lose_reply(&found, 1);

    let out = found.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    found.github.set_issue("acme/widgets", other);

    found.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&found), 1);
    assert_eq!(reservation(&found).thread.as_deref(), Some("launch:1"));
    assert_eq!(unbound_picks(&found), 0);
    assert!(error_cards(&found).is_empty(), "{:?}", error_cards(&found));
}

#[tokio::test]
async fn a_legacy_pending_row_without_client_request_id_defers_rollback_but_allows_positive_discovery() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    // Strip clientRequestId to emulate a legacy pending row stored before clientRequestId existed.
    let mut legacy = reservation(&h);
    let msg = legacy.launch.request.as_ref().unwrap()["message"].as_str().unwrap().to_string();
    let title = legacy.launch.request.as_ref().unwrap()["title"].as_str().unwrap().to_string();
    legacy.launch.client_request_id = None;
    h.app.store.pending_put(&legacy).unwrap();

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);
    h.fake.fault(Rule::on("t3_thread_launch_status").fail(Failure::down("should not call launch_status without id")));

    // Negative scan defers rollback.
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1);
    assert!(error_cards(&h).is_empty());
    assert!(!h.fake.calls().iter().any(|c| c == "t3_thread_launch_status"));

    // Positive discovery still reconciles if the thread appears.
    let mut created = inspan::fake::thread("launch:legacy", "running", T0);
    created["title"] = json!(title);
    created["projectId"] = json!("p-widgets");
    h.fake.put(created);
    h.fake.set_items(
        "launch:legacy",
        vec![json!({
            "position": 0,
            "type": "user_message",
            "visibility": "local",
            "sourceThreadId": "launch:legacy",
            "textTruncated": false,
            "text": msg,
        })],
    );

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:legacy"));
    assert_eq!(unbound_picks(&h), 0);
    assert!(error_cards(&h).is_empty());
}

#[tokio::test]
async fn a_malformed_launch_status_response_defers_rollback_without_falling_back() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let req_id = reservation(&h).launch.client_request_id.unwrap();

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);
    let list_calls_before = h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count();
    h.fake.fault(Rule::on("t3_thread_list").fail(Failure::down("must not fall back on malformed status")));

    for bad in [
        json!({"status": "found", "threadId": ""}),
        json!({"status": "unexpected"}),
        json!({"status": "not_found", "link": "https://t3/launch:1"}),
        json!({"status": "rejected", "runId": "run:launch:1:1"}),
    ] {
        h.fake.set_launch_status(&req_id, bad);
        h.app.wf.resume_launches().await.unwrap();
        assert_eq!(sends(&h), 1);
        assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
        assert_eq!(unbound_picks(&h), 1);
        assert!(error_cards(&h).is_empty());
        assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count(), list_calls_before);
    }
}

#[tokio::test]
async fn a_session_renewal_between_launch_and_status_lookup_prevents_not_found_rollback() {
    // Part 1: lost-reply thread archived + session renewed -> new session gets NotFound, must defer (never roll back).
    let archived = pooled();
    archived.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    archived.github.set_issue("acme/widgets", first.clone());
    lose_reply(&archived, 1);

    let out = archived.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    archived.fake.archive("launch:1");
    archived.fake.renew_session();

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    archived.github.set_issue("acme/widgets", other.clone());

    archived.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&archived), 1);
    assert_eq!(reservation(&archived).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&archived), 1, "NotFound in a replacement session must not refund the pick");
    assert!(error_cards(&archived).is_empty(), "{:?}", error_cards(&archived));

    // Part 2: lost-reply thread still active + session renewed -> falls back to positive discovery and reconciles.
    let active = pooled();
    active.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    active.github.set_issue("acme/widgets", first);
    lose_reply(&active, 1);

    let out = active.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    active.fake.renew_session();
    active.github.set_issue("acme/widgets", other);

    active.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&active), 1);
    assert_eq!(reservation(&active).thread.as_deref(), Some("launch:1"));
    assert_eq!(unbound_picks(&active), 0);
    assert!(error_cards(&active).is_empty(), "{:?}", error_cards(&active));
}

#[tokio::test]
async fn a_found_launch_status_for_a_thread_linked_to_another_label_does_not_overwrite_it() {
    // Case 1: thread already joined another label before find_existing_launch_thread runs.
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first.clone());
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    let joined = h
        .exec_as(
            "launch:1",
            &format!("async () => wf.join({{ parent: {BOARD:?}, label: \"other-ticket\", role: \"ticket\" }})"),
        )
        .await;
    assert!(!joined.is_error, "{}", joined.text);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other.clone());

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1, "must not bind pick when thread belongs to another board link");
    assert_eq!(h.app.store.link_get("launch:1").unwrap().unwrap().label, "other-ticket");
    assert!(error_cards(&h).is_empty());

    // Case 2: thread joins another label mid-reconciliation (after launch_status reads store, before bind_launched).
    let race = pooled();
    race.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    race.github.set_issue("acme/widgets", first);
    lose_reply(&race, 1);

    let out = race.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    race.github.set_issue("acme/widgets", other);

    let gate = Gate::new();
    race.fake.fault(Rule::on("t3_thread_launch_status").call(1).gate(&gate));
    let resume = race.app.wf.resume_launches();
    let hijack = async {
        gate.arrived().await;
        let joined = race
            .exec_as(
                "launch:1",
                &format!("async () => wf.join({{ parent: {BOARD:?}, label: \"other-ticket\", role: \"ticket\" }})"),
            )
            .await;
        assert!(!joined.is_error, "{}", joined.text);
        gate.release();
    };
    let (res, ()) = tokio::join!(resume, hijack);
    res.unwrap();

    assert_eq!(sends(&race), 1);
    assert_eq!(reservation(&race).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&race), 1, "bind_launched must refuse to bind pick under lock on ownership conflict");
    assert_eq!(race.app.store.link_get("launch:1").unwrap().unwrap().label, "other-ticket");
    assert!(race.app.store.launch_after_all().unwrap().is_empty(), "must not queue post-launch steps on conflict");
}

#[tokio::test]
async fn a_thread_rejoining_another_ticket_with_carried_launch_id_is_not_overwritten() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    // Thread joins its own launch first (recording launch_id), then rejoins a different ticket (carrying launch_id).
    let joined = h.exec_as("launch:1", &join_call(&h)).await;
    assert!(!joined.is_error, "{}", joined.text);
    let rejoined = h
        .exec_as(
            "launch:1",
            &format!(
                "async () => wf.join({{ parent: {BOARD:?}, label: \"widgets#99\", role: \"ticket\", issue: \"acme/widgets#99\" }})"
            ),
        )
        .await;
    assert!(!rejoined.is_error, "{}", rejoined.text);
    let ln = h.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(ln.label, "widgets#99");
    assert_eq!(ln.identity.issue.as_deref(), Some("acme/widgets#99"));

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1, "must not bind pick after thread rejoined another ticket");
    let after = h.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(after.label, "widgets#99");
    assert_eq!(after.identity.issue.as_deref(), Some("acme/widgets#99"));
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn an_initial_launch_reply_does_not_record_pick_when_thread_joined_another_ticket() {
    let h = pooled();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&gate));

    let launch = h.app.wf.launch_ticket(args(1));
    let hijack = async {
        gate.arrived().await;
        let joined = h
            .exec_as(
                "launch:1",
                &format!("async () => wf.join({{ parent: {BOARD:?}, label: \"other-ticket\", role: \"ticket\" }})"),
            )
            .await;
        assert!(!joined.is_error, "{}", joined.text);
        gate.release();
    };
    let (res, ()) = tokio::join!(launch, hijack);
    assert!(res.is_err(), "initial launch must refuse to bind over another ticket's link: {res:?}");
    assert_eq!(unbound_picks(&h), 1, "must not record pool pick when bind_launched rejects ownership conflict");
    assert_eq!(h.app.store.link_get("launch:1").unwrap().unwrap().label, "other-ticket");
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn an_early_wf_init_with_github_thread_title_reconciles_on_initial_and_moved_node_paths() {
    // Part 1: wf.init({ role: "ticket" }) runs while initial t3_thread_launch reply is in flight.
    let initial = pooled();
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    initial.github.set_issue("acme/widgets", first.clone());
    let gate = Gate::new();
    initial.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&gate));

    let launch = initial.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) });
    let auto_init = async {
        gate.arrived().await;
        let r = initial.exec_as("launch:1", "async () => wf.init({ role: 'ticket' })").await;
        assert!(!r.is_error, "{}", r.text);
        gate.release();
    };
    let (res, ()) = tokio::join!(launch, auto_init);
    assert_eq!(res.unwrap()["ok"], true);
    assert!(initial.app.store.pending_all().unwrap().is_empty(), "early wf.init link must adopt and retire pending");
    let ln = initial.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(ln.label, "widgets#1");
    assert_eq!(ln.identity.issue.as_deref(), Some("acme/widgets#1"));
    assert_eq!(unbound_picks(&initial), 0);

    // Part 2: lost reply + wf.init({ role: "ticket" }) + moved issue node reconciles cleanly.
    let moved = pooled();
    moved.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    moved.github.set_issue("acme/widgets", first);
    lose_reply(&moved, 1);

    let out = moved.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let r = moved.exec_as("launch:1", "async () => wf.init({ role: 'ticket' })").await;
    assert!(!r.is_error, "{}", r.text);

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    moved.github.set_issue("acme/widgets", other);

    moved.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&moved), 1);
    assert!(moved.app.store.pending_all().unwrap().is_empty(), "moved-node reconciliation must adopt early wf.init");
    let ln = moved.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(ln.label, "widgets#1");
    assert_eq!(ln.identity.issue.as_deref(), Some("acme/widgets#1"));
    assert_eq!(unbound_picks(&moved), 0);
    assert!(!moved.github.operations().contains(&"setIssueStatus".to_string()));
}

#[tokio::test]
async fn an_explicit_wf_join_with_matching_title_is_not_mistaken_for_early_auto_init() {
    let h = pooled();
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&gate));

    let launch = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) });
    let explicit_join = async {
        gate.arrived().await;
        let title = h.fake.launched()[0]["title"].as_str().unwrap().to_string();
        let joined = h
            .exec_as(
                "launch:1",
                &format!("async () => wf.join({{ parent: {BOARD:?}, label: {title:?}, role: \"ticket\" }})"),
            )
            .await;
        assert!(!joined.is_error, "{}", joined.text);
        gate.release();
    };
    let (res, ()) = tokio::join!(launch, explicit_join);
    assert!(res.is_err(), "explicit wf.join must not be overwritten as early auto-init: {res:?}");
    let title = h.fake.launched()[0]["title"].as_str().unwrap().to_string();
    assert_eq!(h.app.store.link_get("launch:1").unwrap().unwrap().label, title);
    assert_eq!(unbound_picks(&h), 1);
}

#[tokio::test]
async fn a_rejected_status_in_a_replacement_session_does_not_roll_back_original_launch() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let req_id = reservation(&h).launch.client_request_id.unwrap();
    h.fake.archive("launch:1");
    h.fake.renew_session();
    h.fake.set_launch_rejected(&req_id, Some("rejected in replacement session"));

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(unbound_picks(&h), 1, "Rejected in a replacement session must not refund the original pick");
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));
}

#[tokio::test]
async fn an_unrelated_auto_init_read_failure_does_not_block_confirmed_terminal_miss() {
    let h = pooled();
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    fail_to_reach(&h, 1);

    // Seed an unrelated thread whose wf.init fell back to its thread ID as label, and fail reads on it.
    h.fake.put(inspan::fake::thread("bystander-init", "idle", T0));
    let init = h.exec_as("bystander-init", "async () => wf.init({ role: 'ticket' })").await;
    assert!(!init.is_error, "{}", init.text);
    h.fake.fault(Rule::on("t3_thread_read").target("bystander-init").fail(Failure::down("transient read error")));

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();
    assert!(
        h.app.store.pending_all().unwrap().is_empty(),
        "confirmed NotFound must roll back despite unrelated read failure"
    );
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert_eq!(error_cards(&h).len(), 1);
}

#[tokio::test]
async fn an_early_wf_init_with_matching_issue_adopts_on_initial_and_moved_node_paths() {
    // Part 1: initial launch reply path.
    let h = pooled();
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first.clone());
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&gate));

    let launch = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) });
    let auto_init = async {
        gate.arrived().await;
        let r = h.exec_as("launch:1", "async () => wf.init({ role: 'ticket', issue: 'acme/widgets#1' })").await;
        assert!(!r.is_error, "{}", r.text);
        gate.release();
    };
    let (res, ()) = tokio::join!(launch, auto_init);
    assert_eq!(res.unwrap()["ok"], true);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    let ln = h.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(ln.label, "widgets#1");
    assert_eq!(ln.identity.issue.as_deref(), Some("acme/widgets#1"));
    assert_eq!(ln.identity.issue_node.as_deref(), Some("I_orig_1"));
    assert_eq!(unbound_picks(&h), 0);

    // Part 2: lost-reply moved-node path (both with launch_status supported and unsupported fallback).
    for unsupported in [false, true] {
        let moved = pooled();
        moved.fake.set_launch_status_unsupported(unsupported);
        moved.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
        moved.github.set_issue("acme/widgets", first.clone());
        lose_reply(&moved, 1);

        let out = moved.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
        assert_eq!(out["pending"], true, "{out}");
        let r = moved.exec_as("launch:1", "async () => wf.init({ role: 'ticket', issue: 'acme/widgets#1' })").await;
        assert!(!r.is_error, "{}", r.text);

        let mut other = github_issue(1, "Another repository's issue", &[], T0);
        other["id"] = json!("I_other_1");
        moved.github.set_issue("acme/widgets", other);

        moved.app.wf.resume_launches().await.unwrap();
        assert_eq!(sends(&moved), 1);
        assert!(moved.app.store.pending_all().unwrap().is_empty(), "unsupported={unsupported}");
        let ln = moved.app.store.link_get("launch:1").unwrap().unwrap();
        assert_eq!(ln.label, "widgets#1");
        assert_eq!(ln.identity.issue.as_deref(), Some("acme/widgets#1"));
        assert_eq!(ln.identity.issue_node.as_deref(), Some("I_orig_1"));
        assert_eq!(unbound_picks(&moved), 0);
        assert!(!moved.github.operations().contains(&"setIssueStatus".to_string()));
    }
}

#[tokio::test]
async fn a_pre_upgrade_legacy_link_adopts_only_when_label_matches_and_never_relabels_ambiguous_rows() {
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");

    // Part 1: moved-node retry adopts a pre-upgrade legacy link (auto_init: None) carrying the reservation's exact label.
    let moved = pooled();
    moved.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    moved.github.set_issue("acme/widgets", first.clone());
    lose_reply(&moved, 1);

    let out = moved.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let r = moved.exec_as("launch:1", "async () => wf.init({ role: 'ticket', label: 'widgets#1' })").await;
    assert!(!r.is_error, "{}", r.text);
    let mut legacy_link = moved.app.store.link_get("launch:1").unwrap().unwrap();
    legacy_link.auto_init = None;
    moved.app.store.link_save(&legacy_link).unwrap();
    moved.github.set_issue("acme/widgets", other.clone());

    moved.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&moved), 1);
    assert!(
        moved.app.store.pending_all().unwrap().is_empty(),
        "same-label legacy link must adopt after provenance check"
    );
    let adopted = moved.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(adopted.label, "widgets#1");
    assert_eq!(adopted.auto_init, Some(false));
    assert_eq!(unbound_picks(&moved), 0);

    // Part 2: same-node retry also adopts a same-label pre-upgrade legacy link after verifying provenance.
    let same = pooled();
    same.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    same.github.set_issue("acme/widgets", first.clone());
    lose_reply(&same, 1);

    let out = same.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let r = same.exec_as("launch:1", "async () => wf.init({ role: 'ticket', label: 'widgets#1' })").await;
    assert!(!r.is_error, "{}", r.text);
    let mut legacy_link = same.app.store.link_get("launch:1").unwrap().unwrap();
    legacy_link.auto_init = None;
    same.app.store.link_save(&legacy_link).unwrap();

    same.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&same), 2);
    assert!(same.app.store.pending_all().unwrap().is_empty(), "same-node retry must adopt same-label legacy link");
    let adopted = same.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(adopted.label, "widgets#1");
    assert_eq!(adopted.auto_init, Some(false));
    assert_eq!(unbound_picks(&same), 0);

    // Part 3: an ambiguous pre-upgrade legacy link with a different label (e.g. T3 title) is NOT relabeled.
    let ambiguous = pooled();
    ambiguous.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    ambiguous.github.set_issue("acme/widgets", first);
    lose_reply(&ambiguous, 1);

    let out = ambiguous.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");
    let r = ambiguous.exec_as("launch:1", "async () => wf.init({ role: 'ticket' })").await;
    assert!(!r.is_error, "{}", r.text);
    let mut legacy_link = ambiguous.app.store.link_get("launch:1").unwrap().unwrap();
    let orig_label = legacy_link.label.clone();
    assert_ne!(orig_label, "widgets#1");
    legacy_link.auto_init = None;
    ambiguous.app.store.link_save(&legacy_link).unwrap();
    ambiguous.github.set_issue("acme/widgets", other);

    ambiguous.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&ambiguous), 1);
    assert_eq!(reservation(&ambiguous).launch.stage, Some(LaunchStage::Dispatching));
    assert_eq!(ambiguous.app.store.link_get("launch:1").unwrap().unwrap().label, orig_label);
    assert_eq!(unbound_picks(&ambiguous), 1);
}

#[tokio::test]
async fn unreadable_auto_init_candidates_do_not_starve_fallback_list_discovery() {
    let h = pooled();
    h.fake.set_launch_status_unsupported(true);
    h.github.set_planning_statuses("acme/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(1, "Original issue", &[], T0);
    first["id"] = json!("I_orig_1");
    h.github.set_issue("acme/widgets", first);
    lose_reply(&h, 1);

    let out = h.app.wf.launch_ticket(LaunchArgs { node: Some("I_orig_1".into()), ..args(1) }).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    // Seed 55 open auto-init links whose reads fail transiently so they exceed RESEND_READ_CANDIDATES (50).
    for i in 0..55 {
        let id = format!("bad-init-{i:02}");
        h.fake.put(inspan::fake::thread(&id, "idle", T0));
        let r = h.exec_as(&id, "async () => wf.init({ role: 'ticket' })").await;
        assert!(!r.is_error, "{}", r.text);
        h.fake.fault(Rule::on("t3_thread_read").target(&id).fail(Failure::down("transient read failure")));
    }

    let mut other = github_issue(1, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_1");
    h.github.set_issue("acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(sends(&h), 1);
    assert_eq!(reservation(&h).thread.as_deref(), Some("launch:1"), "list discovery must not be starved");
    assert_eq!(unbound_picks(&h), 0);
    assert!(error_cards(&h).is_empty(), "{:?}", error_cards(&h));
}
