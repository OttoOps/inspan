use inspan::config::Config;
use inspan::fake::{project, thread};
use serde_json::{Value, json};

use crate::board::{Srv, join_board, start};
use crate::common::*;

async fn ticket_with_worker(h: &H) {
    h.fake.put(thread(TICKET, "idle", T0));
    h.fake.put(thread(WORKER, "idle", T0));
    join_board(h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
}

async fn ticket_entry(s: &Srv) -> Value {
    let st = s.get("/api/state").await;
    let tree = st["tree"].as_array().unwrap();
    tree.iter().find(|t| t["ticket"] == TICKET).cloned().unwrap_or_else(|| panic!("no ticket: {st}"))
}

async fn pending_row(s: &Srv) -> Value {
    let st = s.get("/api/state").await;
    st["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#9").cloned().unwrap_or_else(|| panic!("{st}"))
}

async fn report_cards(s: &Srv) -> Vec<Value> {
    let st = s.get("/api/state").await;
    st["cards"].as_array().unwrap().iter().filter(|c| c["kind"] == "report").cloned().collect()
}

#[tokio::test]
async fn a_failed_read_marks_the_cached_status_stale_until_a_read_succeeds() {
    let s = start(H::new()).await;
    ticket_with_worker(&s.h).await;
    s.h.tick(1).await;
    let t = ticket_entry(&s).await;
    assert_eq!(t["statusAt"], at(1), "{t}");
    assert_eq!(t["workers"][0]["statusAt"], at(1), "{t}");
    assert!(t.get("statusStale").is_none() && t["workers"][0].get("statusStale").is_none(), "{t}");

    s.h.fake.fail_tool("t3_thread_read");
    s.h.tick(5).await;
    s.h.tick(6).await;
    let t = ticket_entry(&s).await;
    for e in [&t, &t["workers"][0]] {
        assert_eq!(e["statusAt"], at(1), "{e}");
        assert_eq!(e["t3Status"], "idle", "{e}");
        assert_eq!(e["statusStale"]["since"], at(5), "{e}");
        assert_eq!(e["statusStale"]["error"], "unavailable", "{e}");
    }

    s.h.fake.clear_faults();
    s.h.tick(7).await;
    let t = ticket_entry(&s).await;
    for e in [&t, &t["workers"][0]] {
        assert_eq!(e["statusAt"], at(7), "{e}");
        assert!(e.get("statusStale").is_none(), "{e}");
    }
}

#[tokio::test]
async fn a_pending_launch_carries_its_threads_read_time() {
    let h = H::build(Vec::new(), Config::from_value(json!({"maxTicketsTotal": 1})).unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h.app.wf.launch_ticket(serde_json::from_value(json!({"issue": "o/widgets#9"})).unwrap()).await.unwrap();
    let s = start(h).await;
    let row = pending_row(&s).await;
    assert!(row["statusAt"].is_null(), "{row}");
    assert!(row.get("statusStale").is_none() && row.get("readyWait").is_none(), "{row}");
    s.h.tick(1).await;
    let row = pending_row(&s).await;
    assert_eq!(row["statusAt"], at(1), "{row}");
}

#[tokio::test]
async fn a_watcher_stall_report_carries_its_cause_busy_start_and_ticket_context() {
    let s = start(H::new()).await;
    s.h.fake.put(thread(TICKET, "idle", T0));
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.fake.update(TICKET, json!({"status": "running", "updatedAt": at(1)}));
    s.h.tick(1).await;
    s.h.tick(482).await;
    let cards = report_cards(&s).await;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["watch"], json!({"cause": "busyStall", "since": at(1)}));

    let id = cards[0]["id"].as_str().unwrap();
    let message = "Running the board tests.";
    s.h.fake.set_items(TICKET, vec![json!({"type": "assistant_message", "position": 1, "text": message})]);
    let context = s.get(&format!("/api/cards/{id}/context")).await;
    assert_eq!(context, json!({"id": id, "handle": cards[0]["handle"], "thread": TICKET, "message": message}));
}

#[tokio::test]
async fn a_watcher_report_of_an_unanswered_question_carries_the_threads_last_update() {
    let s = start(H::new()).await;
    s.h.fake.put(thread(TICKET, "idle", T0));
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.fake.update(TICKET, json!({"status": "waiting", "pendingRequestCount": 1, "updatedAt": at(2)}));
    s.h.tick(80).await;
    let cards = report_cards(&s).await;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["watch"], json!({"cause": "awaitingAnswer", "since": at(2)}));
}

#[tokio::test]
async fn an_agents_own_report_carries_no_watch() {
    let s = start(H::new()).await;
    s.h.fake.put(thread(TICKET, "idle", T0));
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "report", "body": "Built the board change."})).await;
    let cards = report_cards(&s).await;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].get("watch").is_none(), "{:?}", cards[0]);
}

#[tokio::test]
async fn a_new_run_starts_a_new_busy_spell_and_leaves_the_old_stall_behind() {
    let s = start(H::new()).await;
    s.h.fake.put(thread(TICKET, "idle", T0));
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.fake.update(TICKET, json!({"status": "running", "latestRunId": "run-a", "updatedAt": at(1)}));
    s.h.tick(1).await;
    s.h.tick(482).await;
    let t = ticket_entry(&s).await;
    assert_eq!(t["busySince"], at(1), "{t}");
    let cards = report_cards(&s).await;
    assert_eq!(cards.len(), 1, "{cards:?}");
    let stall = cards[0]["watch"]["since"].as_str().unwrap().to_string();
    assert_eq!(stall, at(1));

    s.h.fake.update(TICKET, json!({"latestRunId": "run-b", "updatedAt": at(483)}));
    s.h.tick(483).await;
    s.h.tick(484).await;
    let t = ticket_entry(&s).await;
    assert_eq!(t["busySince"], at(483), "{t}");
    let spell = std::cmp::max(t["busySince"].as_str().unwrap(), t["upAt"].as_str().unwrap());
    assert!(stall.as_str() < spell, "the old stall card still matches the spell from {spell}: {t}");
}

#[tokio::test]
async fn a_queued_run_behind_the_active_one_keeps_the_busy_spell() {
    let s = start(H::new()).await;
    s.h.fake.put(thread(TICKET, "idle", T0));
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.fake.update(
        TICKET,
        json!({"status": "running", "activeRunId": "run-a", "latestRunId": "run-a", "updatedAt": at(1)}),
    );
    s.h.tick(1).await;
    s.h.fake.update(TICKET, json!({"latestRunId": "run-b", "updatedAt": at(2)}));
    s.h.tick(2).await;
    let t = ticket_entry(&s).await;
    assert_eq!(t["busySince"], at(1), "{t}");
}
