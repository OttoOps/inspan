use std::collections::BTreeMap;

use inspan::board::BOARD;
use inspan::config::{Config, LinkParams};
use inspan::doctor;
use inspan::fake::{Gate, Rule, project};
use inspan::store::{
    AskLaunch, Bind, Identity, LEGACY_LAUNCH_ID, LaunchStage, Pending, PendingLaunch, PickHold, PickRecord, Store,
};
use serde_json::{Value, json};

use crate::board::start;
use crate::common::*;
use crate::wf::bare_link;

fn one_ticket_board() -> H {
    let h = H::build(Vec::new(), Config::from_value(json!({"maxTicketsTotal": 1})).unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h
}

async fn launch(h: &H, args: Value) -> Value {
    h.app.wf.launch_ticket(serde_json::from_value(args).unwrap()).await.unwrap()
}

fn cards(h: &H) -> Vec<Value> {
    h.app.wf.cards().unwrap().into_iter().map(|c| serde_json::to_value(c).unwrap()).collect()
}

fn row(parent: &str, label: &str, at: &str, thread: Option<&str>) -> Pending {
    Pending {
        parent: parent.into(),
        label: label.into(),
        role: if parent == BOARD { "ticket" } else { "worker" }.into(),
        params: LinkParams { down: if parent == BOARD { 75 } else { 45 }, miss: 2, stall: 240 },
        at: at.into(),
        reported: false,
        thread: thread.map(String::from),
        link: None,
        project: None,
        identity: Identity::default(),
        brief: None,
        nudged: None,
        unlinked: false,
        launch: Default::default(),
        launch_id: Some(format!("{label}@{at}")),
        profile: None,
    }
}

fn dispatching(label: &str, at: &str, pick: Option<i64>) -> Pending {
    let launch = PendingLaunch { stage: Some(LaunchStage::Dispatching), pick: pick.map(hold), ..Default::default() };
    Pending { launch, ..row(BOARD, label, at, None) }
}

fn record(at: &str) -> PickRecord {
    PickRecord {
        pool: "opus".into(),
        instance_id: "claude-a".into(),
        model: "claude-opus-5-5".into(),
        strategy: "weighted".into(),
        reason: "weighted".into(),
        skipped: json!([]),
        at: at.into(),
        handle: None,
        thread: None,
        moved_from: None,
        reviewer: false,
    }
}

fn debit() -> BTreeMap<String, i64> {
    BTreeMap::from([("claude-a".to_string(), -3), ("claude-b".to_string(), 3)])
}

fn pick(h: &H, at: &str) -> i64 {
    h.app.store.pick_add(&record(at), &debit()).unwrap()
}

fn hold(seq: i64) -> PickHold {
    PickHold { seq, pool: "opus".into(), instance_id: "claude-a".into(), debit: debit() }
}

fn credits(h: &H) -> Vec<i64> {
    h.app.store.pool_credits("opus").unwrap().into_values().collect()
}

fn launch_id(h: &H, label: &str) -> String {
    h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == label).and_then(|p| p.launch_id).unwrap()
}

fn join_call(h: &H, n: usize) -> String {
    let brief = h.fake.launched()[n]["message"].as_str().unwrap().to_string();
    brief.lines().find(|l| l.starts_with("async () =>")).expect("join call in brief").to_string()
}

fn labels(h: &H) -> Vec<String> {
    h.app.store.pending_all().unwrap().into_iter().map(|p| p.label).collect()
}

#[tokio::test]
async fn dropping_a_stuck_launch_frees_its_slot_and_resolves_its_card() {
    let h = one_ticket_board();
    assert_eq!(launch(&h, json!({"issue": "o/widgets#9"})).await["thread"], "launch:1");
    assert_eq!(h.tick(76).await, vec!["report never-joined widgets#9"]);
    let card = cards(&h)[0]["id"].clone();
    assert_eq!(launch(&h, json!({"issue": "o/widgets#8"})).await["atCap"], true);
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/drop", id, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!((v["label"].clone(), v["thread"].clone()), (json!("widgets#9"), json!("launch:1")), "{v}");
    assert_eq!(v["cards"], json!([card]), "{v}");
    let left: Vec<Value> = cards(&s.h).into_iter().map(|c| c["label"].clone()).collect();
    assert_eq!(left, vec![json!("widgets#8")], "only the at-cap error for widgets#8 stays");
    assert!(labels(&s.h).is_empty());
    assert_eq!(launch(&s.h, json!({"issue": "o/widgets#9"})).await["thread"], "launch:2");
}

#[tokio::test]
async fn the_board_state_gives_a_stuck_launch_the_id_its_drop_and_retry_need() {
    let h = one_ticket_board();
    launch(&h, json!({"issue": "o/widgets#9"})).await;
    h.tick(76).await;
    let report = cards(&h)[0]["text"].as_str().unwrap().to_string();
    assert!(
        report.ends_with(
            "Retry on its board row launches it again, and Drop frees its slot. Archiving or deleting that thread frees the slot too."
        ),
        "{report}"
    );
    let s = start(h).await;
    let st = s.get("/api/state").await;
    let row = st["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#9").unwrap().clone();
    assert_eq!((&row["launch"], &row["joined"]), (&json!("stuck"), &json!(false)), "{row}");
    assert_eq!(row["launchId"], json!(launch_id(&s.h, "widgets#9")), "{row}");
    let r = s.post("/api/pending/widgets%239/retry", json!({"launchId": row["launchId"]}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let st = s.get("/api/state").await;
    let again = st["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#9").unwrap().clone();
    assert_eq!((&again["thread"], &again["launch"]), (&json!("launch:2"), &json!("joining")), "{again}");
    assert_ne!(again["launchId"], row["launchId"], "the relaunch gets a fresh launch id");
    let r =
        s.post("/api/pending/widgets%239/drop", json!({"launchId": again["launchId"]}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let st = s.get("/api/state").await;
    assert!(st["tree"].as_array().unwrap().iter().all(|t| t["label"] != "widgets#9"), "{st}");
}

#[tokio::test]
async fn a_never_joined_dispatch_points_only_at_drop() {
    let h = one_ticket_board();
    h.app.store.pending_put(&row(BOARD, "widgets: release", T0, None)).unwrap();
    h.tick(76).await;
    let report = cards(&h)[0]["text"].as_str().unwrap().to_string();
    assert!(report.ends_with("Its launch never returned a thread. Drop on its board row frees its slot."), "{report}");
}

#[tokio::test]
async fn dropping_a_launch_that_never_returned_a_thread_gives_back_its_pool_pick() {
    let h = one_ticket_board();
    let mine = pick(&h, T0);
    let other = pick(&h, T0);
    let mut crashed = dispatching("widgets#9", T0, Some(mine));
    crashed.identity.issue = Some("o/widgets#9".into());
    h.app.store.pending_put(&crashed).unwrap();
    assert_eq!(credits(&h), vec![-6, 6]);
    assert_eq!(launch(&h, json!({"issue": "o/widgets#8"})).await["atCap"], true);
    let id = json!({"launchId": crashed.launch_id});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/drop", id, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!((v["thread"].clone(), v["picks"].clone()), (Value::Null, json!([mine])), "{v}");
    assert!(s.h.app.store.pick_get(mine).unwrap().is_none());
    assert!(s.h.app.store.pick_get(other).unwrap().is_some());
    assert_eq!(credits(&s.h), vec![-3, 3]);
    assert_eq!(launch(&s.h, json!({"issue": "o/widgets#8"})).await["thread"], "launch:1");
}

#[tokio::test]
async fn a_launch_that_joined_before_t3_confirmed_it_cannot_be_dropped() {
    let h = one_ticket_board();
    let held = pick(&h, T0);
    let mut row = dispatching("widgets#9", T0, Some(held));
    row.identity.issue = Some("o/widgets#9".into());
    h.app.store.pending_put(&row).unwrap();
    let id = row.launch_id.clone().unwrap();
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#9", "role": "ticket", "launchId": id})).await;
    assert_eq!(labels(&h), vec!["widgets#9"]);
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/retry", json!({"launchId": id}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 400);
    let v: Value = r.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("widgets#9 already joined board as launch:1"), "{v}");
    assert_eq!(labels(&s.h), vec!["widgets#9"]);
    assert!(s.h.app.store.pick_get(held).unwrap().is_some());
    assert_eq!(credits(&s.h), vec![-3, 3]);
}

#[tokio::test]
async fn a_launch_t3_has_not_answered_cannot_be_dropped_until_the_call_ends() {
    let h = one_ticket_board();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").gate(&gate));
    let wf = h.app.wf.clone();
    let task = tokio::spawn(async move {
        wf.launch_ticket(serde_json::from_value(json!({"issue": "o/widgets#9"})).unwrap()).await.unwrap()
    });
    gate.arrived().await;
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/drop", id.clone(), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 400);
    let v: Value = r.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("widgets#9 is still launching"), "{v}");
    assert_eq!(labels(&s.h), vec!["widgets#9"]);
    gate.release();
    assert_eq!(task.await.unwrap()["thread"], "launch:1");
    let r = s.post("/api/pending/widgets%239/drop", id, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    assert!(labels(&s.h).is_empty());
}

#[test]
fn a_drop_leaves_a_launch_reserved_again_under_the_same_label_alone() {
    let h = H::new();
    let seen = row(BOARD, "widgets#9", T0, None);
    h.app.store.pending_put(&Pending { at: at(20), ..seen.clone() }).unwrap();
    assert_eq!(h.app.store.pending_drop(BOARD, &seen, "x", &at(90)).unwrap(), None);
    h.app.store.pending_put(&Pending { launch_id: Some("relaunched".into()), ..seen.clone() }).unwrap();
    assert_eq!(h.app.store.pending_drop(BOARD, &seen, "x", &at(90)).unwrap(), None, "same second, newer launch");
    assert_eq!(labels(&h), vec!["widgets#9"]);
}

#[test]
fn a_pending_row_saved_before_launch_ids_gets_one_when_the_store_opens() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store.pending_put(&Pending { launch_id: None, ..row(BOARD, "widgets#9", T0, None) }).unwrap();
    drop(store);
    let p = Store::open(dir.path()).unwrap().pending_all().unwrap();
    let id = p[0].launch_id.as_deref().unwrap();
    assert!(id.starts_with(LEGACY_LAUNCH_ID) && id.len() == LEGACY_LAUNCH_ID.len() + 24, "{p:?}");
}

#[tokio::test]
async fn retrying_a_stuck_launch_launches_its_issue_again() {
    let h = one_ticket_board();
    let first = launch(&h, json!({"issue": "o/widgets#9", "parentIssue": "o/widgets#1", "part": "2/3"})).await;
    assert_eq!(first["thread"], "launch:1");
    assert_eq!(h.tick(76).await, vec!["report never-joined widgets#9"]);
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/retry", id.clone(), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["dropped"]["thread"], "launch:1", "{v}");
    assert_eq!(v["launch"]["thread"], "launch:2", "{v}");
    assert!(cards(&s.h).is_empty(), "{:?}", cards(&s.h));
    let p = s.h.app.store.pending_all().unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].label.as_str(), p[0].thread.as_deref()), ("widgets#9", Some("launch:2")));
    assert_eq!(p[0].identity.parent_issue.as_deref(), Some("o/widgets#1"));
    assert_eq!(p[0].identity.part.as_deref(), Some("2/3"));
    let again = s.post("/api/pending/widgets%239/retry", id, Some(&s.csrf()), None).await;
    assert_eq!(again.status(), 404, "a repeated retry must not drop the launch that replaced it");
    let p = s.h.app.store.pending_all().unwrap();
    assert_eq!(p[0].thread.as_deref(), Some("launch:2"));
    let bare = s.post("/api/pending/widgets%239/drop", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(bare.status(), 400);
    let brief = s.h.fake.launched().last().unwrap()["message"].as_str().unwrap().to_string();
    assert!(brief.contains(r#"parentIssue: "o/widgets#1", part: "2/3""#), "{brief}");
}

#[tokio::test]
async fn a_retry_launches_again_when_its_board_note_cannot_be_written() {
    let h = one_ticket_board();
    launch(&h, json!({"issue": "o/widgets#9"})).await;
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_drop_note BEFORE INSERT ON messages WHEN NEW.body LIKE '%dropped by hand%'
         BEGIN SELECT RAISE(FAIL, 'note refused'); END;",
    )
    .unwrap();
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/retry", id, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!((v["dropped"]["thread"].clone(), v["launch"]["thread"].clone()), (json!("launch:1"), json!("launch:2")));
}

#[tokio::test]
async fn a_repeated_retry_in_the_same_second_leaves_the_replacement_alone() {
    let h = one_ticket_board();
    assert_eq!(launch(&h, json!({"issue": "o/widgets#9"})).await["thread"], "launch:1");
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/retry", id.clone(), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let p = s.h.app.store.pending_all().unwrap();
    assert_eq!((p[0].at.as_str(), p[0].thread.as_deref()), (T0, Some("launch:2")), "relaunched in the same second");
    let again = s.post("/api/pending/widgets%239/retry", id, Some(&s.csrf()), None).await;
    assert_eq!(again.status(), 404);
    let p = s.h.app.store.pending_all().unwrap();
    assert_eq!((p.len(), p[0].thread.as_deref()), (1, Some("launch:2")));
}

#[tokio::test]
async fn a_dropped_launch_that_joins_late_leaves_its_replacement_alone() {
    let h = one_ticket_board();
    launch(&h, json!({"issue": "o/widgets#9"})).await;
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/retry", id, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let stale = s.h.exec_as("launch:1", &join_call(&s.h, 0)).await;
    assert!(err_text(&stale).contains("this thread's launch of widgets#9 was dropped from board"), "{}", stale.text);
    assert!(s.h.app.store.link_get("launch:1").unwrap().is_none());
    let p = s.h.app.store.pending_all().unwrap();
    assert_eq!((p.len(), p[0].thread.as_deref()), (1, Some("launch:2")));
    result(&s.h.exec_as("launch:2", &join_call(&s.h, 1)).await);
    assert!(labels(&s.h).is_empty());
    assert_eq!(s.h.app.store.link_get("launch:2").unwrap().unwrap().label, "widgets#9");
    let late = s.h.exec_as("launch:1", &join_call(&s.h, 0)).await;
    assert!(err_text(&late).contains("this thread's launch of widgets#9 was dropped from board"), "{}", late.text);
    assert!(s.h.app.store.link_get("launch:1").unwrap().is_none());
}

#[test]
fn a_launch_dropped_while_its_thread_joins_leaves_no_link() {
    let h = H::new();
    let seen = row(BOARD, "widgets#9", T0, Some("launch:1"));
    let id = seen.launch_id.clone();
    let bind = |store: &Store| {
        store.link_bind_launched("launch:1", true, id.as_deref(), None, |_, _| {
            Bind::Saved(bare_link("launch:1", BOARD, "widgets#9"))
        })
    };
    h.app.store.pending_put(&seen).unwrap();
    h.app.store.pending_drop(BOARD, &seen, "x", &at(90)).unwrap().unwrap();
    let err = bind(&h.app.store).unwrap_err().to_string();
    assert!(err.contains("this thread's launch of widgets#9 was dropped from board"), "{err}");
    assert!(h.app.store.link_get("launch:1").unwrap().is_none());
    h.app.store.pending_put(&seen).unwrap();
    assert!(matches!(bind(&h.app.store).unwrap(), Bind::Saved(_)));
    assert!(labels(&h).is_empty());
}

#[tokio::test]
async fn a_dropped_launch_with_no_replacement_cannot_join_late() {
    let h = one_ticket_board();
    launch(&h, json!({"issue": "o/widgets#9"})).await;
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/drop", id, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let late = s.h.exec_as("launch:1", &join_call(&s.h, 0)).await;
    assert!(err_text(&late).contains("this thread's launch of widgets#9 was dropped from board"), "{}", late.text);
    assert!(s.h.app.store.link_get("launch:1").unwrap().is_none());
}

#[tokio::test]
async fn a_dropped_launch_with_a_brief_from_before_launch_ids_leaves_its_replacement_alone() {
    let h = one_ticket_board();
    launch(&h, json!({"issue": "o/widgets#9"})).await;
    let id = json!({"launchId": launch_id(&h, "widgets#9")});
    let s = start(h).await;
    let r = s.post("/api/pending/widgets%239/retry", id, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let old = r#"async () => { await wf.join({ parent: "board", label: "widgets#9", role: "ticket", issue: "o/widgets#9" }); return "joined"; }"#;
    let stale = s.h.exec_as("launch:1", old).await;
    assert!(err_text(&stale).contains("widgets#9 under board is held by another launch"), "{}", stale.text);
    assert!(s.h.app.store.link_get("launch:1").unwrap().is_none());
    let p = s.h.app.store.pending_all().unwrap();
    assert_eq!((p.len(), p[0].thread.as_deref()), (1, Some("launch:2")));
    result(&s.h.exec_as("launch:2", &join_call(&s.h, 1)).await);
    assert!(labels(&s.h).is_empty());
}

#[tokio::test]
async fn a_join_without_a_launch_id_takes_only_its_own_launch() {
    let h = H::new();
    h.app.store.pending_put(&row(BOARD, "widgets#9", T0, Some("launch:1"))).unwrap();
    let legacy = Some(format!("{LEGACY_LAUNCH_ID}widgets#8"));
    h.app.store.pending_put(&Pending { launch_id: legacy, ..row(BOARD, "widgets#8", T0, None) }).unwrap();
    h.app.store.pending_put(&row(BOARD, "widgets#7", T0, Some("launch:7"))).unwrap();
    h.app.store.pending_put(&dispatching("widgets#6", T0, None)).unwrap();
    h.app.store.pending_put(&row(TICKET, "w1", T0, None)).unwrap();
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#9", "role": "ticket"})).await;
    h.wf("launch:2", "join", json!({"parent": BOARD, "label": "widgets#8", "role": "ticket"})).await;
    h.wf("launch:w1", "join", json!({"parent": TICKET, "label": "w1", "role": "worker"})).await;
    let stranger = h.wf_err("launch:3", "join", json!({"parent": BOARD, "label": "widgets#7", "role": "ticket"})).await;
    assert!(stranger.contains("widgets#7 under board is held by another launch"), "{stranger}");
    let early = h.wf_err("launch:4", "join", json!({"parent": BOARD, "label": "widgets#6", "role": "ticket"})).await;
    assert!(early.contains("widgets#6 under board is held by another launch"), "{early}");
    assert_eq!(labels(&h), vec!["widgets#7", "widgets#6"]);
}

#[tokio::test]
async fn a_worker_brief_from_a_replaced_child_launch_cannot_join() {
    let h = H::new();
    h.wf(TICKET, "init", json!({"role": "ticket", "root": true})).await;
    let old = h.wf(TICKET, "openChild", json!({"role": "worker", "label": "w1"})).await;
    let new = h.wf(TICKET, "openChild", json!({"role": "worker", "label": "w1"})).await;
    let call = |b: &Value| {
        b["brief"].as_str().unwrap().lines().find(|l| l.starts_with("async () => wf.join(")).unwrap().to_string()
    };
    let stale = h.exec_as("mcp:old", &call(&old)).await;
    assert!(err_text(&stale).contains("this thread's launch of w1 was dropped"), "{}", stale.text);
    assert_eq!(labels(&h), vec!["w1"]);
    result(&h.exec_as("mcp:new", &call(&new)).await);
    assert!(labels(&h).is_empty());
    assert_eq!(h.app.store.link_get("mcp:new").unwrap().unwrap().parent, TICKET);
}

#[tokio::test]
async fn drop_and_retry_refuse_what_they_cannot_recover() {
    let h = H::new();
    h.app.store.pending_put(&row(BOARD, "inspan: release", T0, Some("launch:1"))).unwrap();
    let id = json!({"launchId": launch_id(&h, "inspan: release")});
    let s = start(h).await;
    for action in ["drop", "retry"] {
        let r = s.post(&format!("/api/pending/widgets%2399/{action}"), id.clone(), Some(&s.csrf()), None).await;
        assert_eq!(r.status(), 404, "{action}");
    }
    let r = s.post("/api/pending/inspan%3A%20release/retry", id.clone(), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 400);
    let v: Value = r.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("has no issue to launch again; drop it instead"), "{v}");
    assert_eq!(labels(&s.h), vec!["inspan: release"]);
    let r = s
        .post("/api/pending/inspan%3A%20release/drop", json!({"launchId": "inspan: release@x"}), Some(&s.csrf()), None)
        .await;
    assert_eq!(r.status(), 404, "a launch id that is not the row's");
    let r = s.post("/api/pending/inspan%3A%20release/drop", id.clone(), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    assert!(labels(&s.h).is_empty());
    let r = s.post("/api/pending/x/drop", id, None, None).await;
    assert_eq!(r.status(), 403);
}

#[tokio::test]
async fn doctor_finds_stuck_and_orphaned_launches_and_repairs_them() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    launch(&h, json!({"issue": "o/widgets#9"})).await;
    assert_eq!(h.tick(76).await, vec!["report never-joined widgets#9"]);
    h.clock.set(&at(80));
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    assert!(h.app.store.link_get(TICKET).unwrap().unwrap().closed);
    h.app.store.pending_put(&row(TICKET, "w1", &at(80), Some("launch:w1"))).unwrap();
    h.app.store.pending_put(&Pending { unlinked: true, ..row(TICKET, "w2", &at(80), None) }).unwrap();
    h.app.store.pending_put(&row("mcp:gone", "w3", &at(80), None)).unwrap();
    launch(&h, json!({"issue": "o/widgets#8"})).await;
    let orphan = pick(&h, T0);
    let legacy = h.app.store.pick_add(&record(T0), &BTreeMap::new()).unwrap();
    let asked = pick(&h, T0);
    let ask = AskLaunch {
        client_request_id: "inspan-ask-1".into(),
        question: "why?".into(),
        request: json!({}),
        pick: Some(hold(asked)),
        scratch: None,
    };
    h.app.store.ask_launch_put(&ask).unwrap();
    pick(&h, &at(85));
    h.clock.set(&at(90));

    let found = doctor::pending(&h.app.store, &*h.clock, false);
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    assert_eq!(
        found.problems,
        vec![
            "pending launch widgets#9: opened 90 min ago and never joined, past its 75 min deadline; fix: inspan doctor --repair".to_string(),
            "pending launch w1 under mcp:ticket: its parent's link is closed; fix: inspan doctor --repair".to_string(),
            "pending launch w3 under mcp:gone: its parent is not on any inspan link; fix: inspan doctor --repair".to_string(),
            format!("pool pick {orphan} of opus on claude-a launched no thread 90 min ago; fix: inspan doctor --repair"),
            format!("pool pick {legacy} of opus on claude-a launched no thread 90 min ago; fix: inspan doctor --repair"),
        ]
    );
    assert_eq!(credits(&h), vec![-9, 9]);

    let fixed = doctor::pending(&h.app.store, &*h.clock, true);
    assert!(fixed.problems.is_empty(), "{:?}", fixed.problems);
    assert_eq!(fixed.warnings.len(), 5, "{:?}", fixed.warnings);
    assert!(fixed.warnings[0].starts_with("repaired: dropped pending launch widgets#9"), "{:?}", fixed.warnings);
    assert!(fixed.warnings[0].contains("resolved board card(s)"), "{:?}", fixed.warnings);
    assert_eq!(
        fixed.warnings[3],
        format!("repaired: released pool pick {orphan} of opus on claude-a launched no thread 90 min ago")
    );
    assert!(fixed.warnings[4].ends_with("so the pool's credits stay as they are"), "{:?}", fixed.warnings);
    assert_eq!(labels(&h), vec!["w2", "widgets#8"]);
    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    assert_eq!(credits(&h), vec![-6, 6]);
    assert_eq!(h.app.store.picks_unbound().unwrap().len(), 2);

    let clean = doctor::pending(&h.app.store, &*h.clock, false);
    assert!(clean.problems.is_empty() && clean.warnings.is_empty(), "{clean:?}");
    assert_eq!(launch(&h, json!({"issue": "o/widgets#9"})).await["ok"], true);
}

#[test]
fn doctor_keeps_what_it_found_when_a_later_store_read_fails() {
    let h = H::new();
    h.app.store.pending_put(&row(BOARD, "widgets#9", T0, Some("launch:1"))).unwrap();
    h.clock.set(&at(90));
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch("DROP TABLE ask_launches").unwrap();
    let f = doctor::pending(&h.app.store, &*h.clock, false);
    assert_eq!(f.problems.len(), 1, "{f:?}");
    assert!(f.problems[0].starts_with("pending launch widgets#9: opened 90 min ago"), "{f:?}");
    assert_eq!(f.warnings.len(), 1, "{f:?}");
    assert!(f.warnings[0].starts_with("pending launches: cannot check inspan's store"), "{f:?}");
}

#[test]
fn releasing_a_pick_leaves_one_a_launch_or_question_holds() {
    let h = H::new();
    let launching = pick(&h, T0);
    let asked = pick(&h, T0);
    let loose = pick(&h, T0);
    h.app.store.pending_put(&dispatching("widgets#9", T0, Some(launching))).unwrap();
    let ask = AskLaunch {
        client_request_id: "inspan-ask-1".into(),
        question: "why?".into(),
        request: json!({}),
        pick: Some(hold(asked)),
        scratch: None,
    };
    h.app.store.ask_launch_put(&ask).unwrap();
    assert_eq!(credits(&h), vec![-9, 9]);
    assert!(!h.app.store.pick_release(launching).unwrap());
    assert!(!h.app.store.pick_release(asked).unwrap());
    assert!(h.app.store.pick_release(loose).unwrap());
    assert_eq!(credits(&h), vec![-6, 6]);
}

#[test]
fn doctor_leaves_a_launch_t3_has_not_confirmed_to_the_resend_loop() {
    let h = H::new();
    let short = LinkParams { down: 30, miss: 2, stall: 240 };
    h.app.store.pending_put(&Pending { params: short, ..dispatching("widgets#9", T0, None) }).unwrap();
    let preparing = PendingLaunch { stage: Some(LaunchStage::Preparing), ..Default::default() };
    h.app
        .store
        .pending_put(&Pending { params: short, launch: preparing, ..row(BOARD, "widgets#8", T0, None) })
        .unwrap();
    h.app.store.pending_put(&Pending { params: short, ..row(BOARD, "widgets#7", T0, None) }).unwrap();
    h.clock.set(&at(20));
    let f = doctor::pending(&h.app.store, &*h.clock, true);
    assert!(f.problems.is_empty() && f.warnings.is_empty(), "{f:?}");
    h.clock.set(&at(45));
    let f = doctor::pending(&h.app.store, &*h.clock, false);
    assert_eq!(f.problems.len(), 1, "{f:?}");
    assert!(f.problems[0].starts_with("pending launch widgets#7: opened 45 min ago"), "{f:?}");
    assert_eq!(f.warnings.len(), 1, "{f:?}");
    assert!(f.warnings[0].contains("widgets#9: T3 has not confirmed its launch in 45 min"), "{f:?}");
    doctor::pending(&h.app.store, &*h.clock, true);
    assert_eq!(labels(&h), vec!["widgets#9", "widgets#8"]);
}

#[tokio::test]
async fn a_joined_ticket_row_keeps_the_launch_id_it_joined_with() {
    let h = one_ticket_board();
    launch(&h, json!({"issue": "o/widgets#9"})).await;
    let id = launch_id(&h, "widgets#9");
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#9", "role": "ticket", "launchId": id})).await;
    h.wf("manual:1", "join", json!({"parent": BOARD, "label": "widgets#7", "role": "ticket"})).await;
    let s = start(h).await;
    let st = s.get("/api/state").await;
    let row = |label: &str| st["tree"].as_array().unwrap().iter().find(|t| t["label"] == label).unwrap().clone();
    let joined = row("widgets#9");
    assert_eq!((joined["thread"].clone(), joined["launchId"].clone()), (json!("launch:1"), json!(id)), "{joined}");
    let manual = row("widgets#7");
    assert!(manual.get("launchId").is_none(), "{manual}");
}
