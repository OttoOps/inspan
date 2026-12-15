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
async fn a_moved_node_resend_defers_rollback_while_t3_cannot_list_threads() {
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
    h.fake.fault(Rule::on("t3_thread_list").call(1).fail(Failure::down("T3 is down")));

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
    h.fake.fault(Rule::on("t3_thread_list").fail(Failure::down("list should not be needed")));

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(sends(&h), 1);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert_eq!(h.app.store.picks("opus", 100).unwrap()[0].thread.as_deref(), Some("launch:1"));
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count(), list_calls_before);
}

#[tokio::test]
async fn a_large_project_resumes_its_moved_node_scan_across_passes() {
    let h = pooled();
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
    assert!(h.app.store.pending_all().unwrap().is_empty(), "second pass finishes page 21 and rolls back");
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert_eq!(error_cards(&h).len(), 1);
    assert_eq!(sends(&h), 1);
}

#[tokio::test]
async fn a_partial_transcript_missing_provenance_defers_instead_of_binding_or_refunding() {
    let h = pooled();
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
