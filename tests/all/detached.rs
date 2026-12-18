use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use crate::common::*;
use inspan::board::{BOARD, DispatchArgs, LaunchArgs};
use inspan::config::Config;
use inspan::fake::{Failure, Gate, Rule, github_issue, project};
use inspan::flow_run::RunArgs;
use serde_json::{Value, json};

const REPO: &str = "acme/widgets";
const LANE: &str = "track: alpha";
const FLOW: &str = "flow";

async fn drop_at_gate<F: Future>(fut: F, gate: &Gate) {
    tokio::select! {
        _ = fut => panic!("the caller finished while a fake still held its call"),
        _ = gate.arrived() => {}
    }
}

type Caller<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

enum Fake {
    T3,
    GitHub,
}

struct Boundary {
    fake: Fake,
    op: String,
    nth: usize,
}

fn nth_calls(fake: impl Fn() -> Fake, ops: Vec<String>) -> Vec<Boundary> {
    let mut seen = std::collections::HashMap::new();
    ops.into_iter()
        .map(|op| {
            let nth = seen.entry(op.clone()).and_modify(|n| *n += 1).or_insert(1usize);
            Boundary { fake: fake(), nth: *nth, op }
        })
        .collect()
}

async fn drop_at_every_call(
    what: &str,
    harness: impl Fn() -> H,
    caller: impl for<'a> Fn(&'a H) -> Caller<'a>,
    done: impl Fn(&H) -> bool,
    check: impl Fn(&H),
) {
    let h = harness();
    let (t3, gh) = (h.fake.calls().len(), h.github.operations().len());
    caller(&h).await;
    check(&h);
    let mut boundaries = nth_calls(|| Fake::T3, h.fake.calls().split_off(t3));
    boundaries.extend(nth_calls(|| Fake::GitHub, h.github.operations().split_off(gh)));
    assert!(boundaries.len() > 1, "{what} made no calls to hold");
    for b in boundaries {
        let h = harness();
        let gate = Gate::new();
        let rule = Rule::on(&b.op).call(b.nth).gate(&gate);
        match b.fake {
            Fake::T3 => h.fake.fault(rule),
            Fake::GitHub => h.github.fault(rule),
        }
        drop_at_gate(caller(&h), &gate).await;
        gate.release();
        let at = format!("{what} dropped at {} call {}", b.op, b.nth);
        settle(&at, || done(&h)).await;
        check(&h);
    }
}

async fn settle(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..2_500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    panic!("{what} never settled after its caller was dropped");
}

fn cards(h: &H) -> Vec<Value> {
    h.app.wf.cards().unwrap().into_iter().map(|c| serde_json::to_value(c).unwrap()).collect()
}

fn launch_harness() -> H {
    let h = H::build(Vec::new(), Config::from_value(json!({"board": {"askPollSecs": 1}})).unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "https://github.com/acme/widgets.git");
    h
}

fn launch_args() -> LaunchArgs {
    LaunchArgs {
        node: None,
        issue: "acme/widgets#41".into(),
        parent_issue: None,
        part: None,
        project: None,
        title: Some("Fix the grader".into()),
        model: None,
        effort: None,
        profile: None,
        note: None,
    }
}

fn dispatch_args() -> DispatchArgs {
    DispatchArgs {
        project: "p-widgets".into(),
        request: "Cut a release.".into(),
        title: Some("release".into()),
        profile: None,
    }
}

fn launched_and_tracked(h: &H) -> bool {
    let pending = h.app.store.pending_all().unwrap();
    h.fake.launched().len() == 1 && pending.len() == 1 && pending[0].thread.as_deref() == Some("launch:1")
}

fn assert_tracked(h: &H, label: &str) {
    let pending = h.app.store.pending_all().unwrap();
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!((pending[0].parent.as_str(), pending[0].label.as_str()), (BOARD, label));
    assert_eq!(pending[0].thread.as_deref(), Some("launch:1"));
    assert_eq!(h.fake.launched().len(), 1);
    assert!(cards(h).is_empty(), "{:?}", cards(h));
}

fn flowing() -> H {
    flowing_with("ask")
}

fn flowing_with(launch: &str) -> H {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": launch},
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "https://github.com/acme/widgets.git");
    for n in 1..=2 {
        h.github.set_issue(REPO, github_issue(n, &format!("Issue {n}"), &[LANE], &format!("2026-10-0{n}T09:00:00Z")));
    }
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    h
}

fn picking() -> H {
    let h = flowing_with("auto");
    h.github.set_issue(REPO, github_issue(1, "Issue 1", &[LANE, FLOW], "2026-10-01T09:00:00Z"));
    h
}

fn run_args() -> RunArgs {
    RunArgs {
        lane: Some("alpha".into()),
        epic: None,
        slots: None,
        membership: None,
        project: None,
        allow_open_prs: Vec::new(),
    }
}

fn run_settled(h: &H) -> bool {
    let runs = h.app.store.flow_runs().unwrap();
    runs.len() == 1 && runs[0].1.contains(r#""state":"active""#) && launched_and_tracked(h)
}

fn assert_run_finished(h: &H) {
    let runs = h.app.store.flow_runs().unwrap();
    assert_eq!(runs.len(), 1);
    let run: Value = serde_json::from_str(&runs[0].1).unwrap();
    assert_eq!(run["state"], "active", "{run}");
    assert_eq!(run["optedIn"].as_array().map(Vec::len), Some(2), "{run}");
    for n in 1..=2 {
        let labels = h.github.issue(REPO, n).unwrap()["labels"].to_string();
        assert!(labels.contains(FLOW), "widgets#{n} was not opted in: {labels}");
    }
    assert_eq!(h.fake.launched()[0]["title"], "widgets#1: Issue 1");
    assert_tracked(h, "widgets#1");
}

#[tokio::test]
async fn a_dropped_launch_caller_still_launches_and_tracks_the_thread() {
    let h = launch_harness();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    drop_at_gate(h.app.wf.launch_ticket(launch_args()), &gate).await;
    assert_eq!(h.app.store.pending_all().unwrap().len(), 1);
    gate.release();
    settle("launchTicket", || launched_and_tracked(&h)).await;
    assert_tracked(&h, "widgets#41");
}

#[tokio::test]
async fn a_launch_whose_execute_times_out_still_launches() {
    let h = launch_harness();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    let out = h.run(None, "async () => wf.launchTicket({ issue: 'acme/widgets#41' })", Some(200)).await;
    assert!(out.is_error, "{}", out.text);
    gate.release();
    settle("wf.launchTicket", || launched_and_tracked(&h)).await;
    assert_tracked(&h, "widgets#41");
}

#[tokio::test]
async fn a_dropped_dispatch_caller_still_launches_and_tracks_the_thread() {
    let h = launch_harness();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    drop_at_gate(h.app.wf.dispatch_request(Some(BOSS), dispatch_args()), &gate).await;
    gate.release();
    settle("dispatch", || launched_and_tracked(&h)).await;
    assert_tracked(&h, "p-widgets: release");
}

#[tokio::test]
async fn a_dispatch_whose_execute_times_out_still_launches() {
    let h = launch_harness();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    let out = h
        .run(
            None,
            "async () => wf.dispatch({ project: 'p-widgets', request: 'Cut a release.', title: 'release' })",
            Some(200),
        )
        .await;
    assert!(out.is_error, "{}", out.text);
    gate.release();
    settle("wf.dispatch", || launched_and_tracked(&h)).await;
    assert_tracked(&h, "p-widgets: release");
}

fn asked(h: &H) -> bool {
    h.fake.launched().len() == 1 && h.app.wf.asks().unwrap().len() == 1
}

fn assert_asked(h: &H) {
    let asks = h.app.wf.asks().unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0]["thread"], "launch:1");
    assert_eq!(h.fake.launched().len(), 1);
    assert_eq!(h.fake.launched()[0]["scratch"], true);
    assert!(cards(h).is_empty(), "{:?}", cards(h));
}

#[tokio::test]
async fn a_dropped_ask_caller_still_records_its_scratch_thread() {
    let h = launch_harness();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    drop_at_gate(h.app.ask("What is running?"), &gate).await;
    gate.release();
    settle("ask", || asked(&h)).await;
    assert_asked(&h);
    settle("ask poll", || h.fake.calls().iter().any(|c| c == "t3_thread_read")).await;
}

#[tokio::test]
async fn a_failed_ask_launch_leaves_an_error_card() {
    let h = launch_harness();
    h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::refused("t3_thread_launch: launch refused")));
    let e = h.app.ask("What is running?").await.unwrap_err();
    assert!(format!("{e:#}").contains("Launching the board question failed"), "{e:#}");
    let c = cards(&h);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!((c[0]["kind"].as_str(), c[0]["label"].as_str()), (Some("error"), Some("ask")));
    assert!(h.app.wf.asks().unwrap().is_empty());
}

#[tokio::test]
async fn a_dropped_run_start_caller_still_opts_in_and_activates_the_run() {
    let h = flowing();
    let gate = Gate::new();
    h.github.fault(Rule::on("addLabelsToLabelable").gate(&gate));
    drop_at_gate(h.app.wf.run_start(run_args()), &gate).await;
    let runs = h.app.store.flow_runs().unwrap();
    assert!(runs[0].1.contains(r#""state":"paused""#), "{runs:?}");
    gate.release();
    settle("flow run start", || run_settled(&h)).await;
    assert_run_finished(&h);
}

#[tokio::test]
async fn a_launch_finishes_whichever_call_its_caller_is_dropped_at() {
    drop_at_every_call(
        "launchTicket",
        launch_harness,
        |h| {
            Box::pin(async {
                h.app.wf.launch_ticket(launch_args()).await.unwrap();
            })
        },
        launched_and_tracked,
        |h| assert_tracked(h, "widgets#41"),
    )
    .await;
}

#[tokio::test]
async fn a_dispatch_finishes_whichever_call_its_caller_is_dropped_at() {
    drop_at_every_call(
        "dispatch",
        launch_harness,
        |h| {
            Box::pin(async {
                h.app.wf.dispatch_request(None, dispatch_args()).await.unwrap();
            })
        },
        launched_and_tracked,
        |h| assert_tracked(h, "p-widgets: release"),
    )
    .await;
}

#[tokio::test]
async fn an_ask_finishes_whichever_call_its_caller_is_dropped_at() {
    drop_at_every_call(
        "ask",
        launch_harness,
        |h| {
            Box::pin(async {
                h.app.ask("What is running?").await.unwrap();
            })
        },
        asked,
        assert_asked,
    )
    .await;
}

#[tokio::test]
async fn a_run_start_finishes_whichever_call_its_caller_is_dropped_at() {
    drop_at_every_call(
        "flow run start",
        flowing,
        |h| {
            Box::pin(async {
                h.app.wf.run_start(run_args()).await.unwrap();
            })
        },
        run_settled,
        assert_run_finished,
    )
    .await;
}

#[tokio::test]
async fn a_dropped_flow_pick_keeps_the_flow_lock_until_its_launch_is_tracked() {
    let h = picking();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    drop_at_gate(h.app.wf.flow_next(), &gate).await;
    let preview = h.app.wf.run_preview(run_args());
    let mut preview = std::pin::pin!(preview);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), preview.as_mut()).await.is_err(),
        "a flow preview ran while a dropped pick was still launching"
    );
    gate.release();
    preview.await.unwrap();
    settle("flow pick", || launched_and_tracked(&h)).await;
    assert_tracked(&h, "widgets#1");
}

#[tokio::test]
async fn a_flow_pick_finishes_whichever_call_its_caller_is_dropped_at() {
    drop_at_every_call(
        "flow pick",
        picking,
        |h| {
            Box::pin(async {
                h.app.wf.flow_next().await.unwrap();
            })
        },
        launched_and_tracked,
        |h| assert_tracked(h, "widgets#1"),
    )
    .await;
}

#[tokio::test]
async fn a_run_start_that_fails_after_its_caller_left_leaves_an_error_card() {
    let h = flowing();
    let gate = Gate::new();
    h.github.fault(Rule::on("addLabelsToLabelable").gate(&gate));
    h.github.fault(Rule::on("addLabelsToLabelable").fail(Failure::refused("labels are locked")));
    drop_at_gate(h.app.wf.run_start(run_args()), &gate).await;
    gate.release();
    settle("failed flow run start", || !cards(&h).is_empty()).await;
    let runs = h.app.store.flow_runs().unwrap();
    assert!(runs[0].1.contains(r#""state":"cancelled""#), "{runs:?}");
    let c = cards(&h);
    assert_eq!((c[0]["kind"].as_str(), c[0]["label"].as_str()), (Some("error"), Some("flow run start")));
    assert!(c[0]["text"].as_str().unwrap_or_default().contains("failed after its caller left"), "{c:?}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn an_ask_that_fails_after_its_caller_left_leaves_one_error_card() {
    let h = launch_harness();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::refused("t3_thread_launch: launch refused")));
    drop_at_gate(h.app.ask("What is running?"), &gate).await;
    gate.release();
    settle("failed ask", || !cards(&h).is_empty()).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let c = cards(&h);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!((c[0]["kind"].as_str(), c[0]["label"].as_str()), (Some("error"), Some("ask")));
    assert!(h.app.wf.asks().unwrap().is_empty());
}

#[tokio::test]
async fn a_retry_that_fails_after_its_caller_left_reports_the_store_error() {
    let h = launch_harness();
    h.app.wf.launch_ticket(launch_args()).await.unwrap();
    let stuck = h.app.store.pending_all().unwrap().pop().unwrap();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    drop_at_gate(h.app.wf.retry_launch(&stuck.label, stuck.launch_id.as_deref().unwrap()), &gate).await;
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_bind BEFORE UPDATE ON pending
         BEGIN SELECT RAISE(FAIL, 'binding refused'); END;",
    )
    .unwrap();
    gate.release();
    settle("failed retry", || !cards(&h).is_empty()).await;
    let c = cards(&h);
    assert_eq!(c[0]["kind"], "error", "{c:?}");
    assert!(c[0]["text"].as_str().unwrap().contains("binding refused"), "{c:?}");
}

#[tokio::test]
async fn a_retryable_launch_whose_caller_left_leaves_an_error_card() {
    let h = launch_harness();
    h.remotes.set_unavailable("/src/widgets");
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_project_list").gate(&gate));
    drop_at_gate(h.app.wf.launch_ticket(launch_args()), &gate).await;
    gate.release();
    settle("retryable launch", || !cards(&h).is_empty()).await;
    let c = cards(&h);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!(c[0]["kind"], "error");
    assert!(c[0]["text"].as_str().unwrap_or_default().contains("retry once it responds"), "{c:?}");
    assert!(h.fake.launched().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_flow_card_launch_that_cannot_verify_its_project_after_its_caller_left_leaves_an_error_card() {
    let h = flowing();
    h.github.set_issue(REPO, github_issue(1, "Issue 1", &[LANE, FLOW], "2026-10-01T09:00:00Z"));
    h.app.wf.flow_next().await.unwrap();
    let offered: Vec<Value> = cards(&h).into_iter().filter(|c| c["kind"] == "flow").collect();
    assert_eq!(offered.len(), 1, "{offered:?}");
    let id = offered[0]["id"].as_str().unwrap().to_string();
    h.remotes.set_unavailable("/src/widgets");
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_project_list").gate(&gate));
    drop_at_gate(h.app.wf.answer(&id, "launch"), &gate).await;
    gate.release();
    settle("flow card launch", || cards(&h).iter().any(|c| c["kind"] == "error")).await;
    let errors: Vec<Value> = cards(&h).into_iter().filter(|c| c["kind"] == "error").collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0]["text"].as_str().unwrap_or_default().contains("retry once it responds"), "{errors:?}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn a_run_start_with_a_failed_opt_in_after_its_caller_left_leaves_an_error_card() {
    let h = flowing();
    let gate = Gate::new();
    h.github.fault(Rule::on("addLabelsToLabelable").call(1).gate(&gate));
    h.github.fault(Rule::on("addLabelsToLabelable").call(2).fail(Failure::refused("labels are locked")));
    drop_at_gate(h.app.wf.run_start(run_args()), &gate).await;
    gate.release();
    settle("partly opted-in flow run start", || !cards(&h).is_empty()).await;
    let runs = h.app.store.flow_runs().unwrap();
    let run: Value = serde_json::from_str(&runs[0].1).unwrap();
    assert_eq!(run["state"], "active", "{run}");
    assert_eq!(run["members"].as_array().map(Vec::len), Some(1), "{run}");
    let c = cards(&h);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!((c[0]["kind"].as_str(), c[0]["label"].as_str()), (Some("error"), Some("flow run start")));
    let text = c[0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("could not be opted in") && text.contains("widgets#2"), "{c:?}");
}
