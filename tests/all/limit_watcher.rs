use crate::common::*;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::{provider, thread, usage_limit_item};
use inspan::store::Limit;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const OPUS: &str = "claude-opus-5-5";
const LIMITED: &str = "claude-2";
const READY: &str = "claude-1";

struct Pair {
    ticket: String,
    ticket_label: String,
    worker: String,
    worker_label: String,
}

fn replay() -> Value {
    let raw =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/limit-stop-replay.json")).unwrap();
    serde_json::from_str(&raw).unwrap()
}

fn closes(body: &str) -> String {
    let from = body.find("wf.close({child: \"").expect("an escalation names its child") + 18;
    body[from..].split('"').next().unwrap().to_string()
}

fn label_of(replay: &Value, ticket: &str) -> String {
    let cards = replay["cards"].as_array().unwrap();
    cards
        .iter()
        .filter(|c| c["data"]["ticket"] == ticket)
        .filter_map(|c| c["from_label"].as_str())
        .find(|l| !l.starts_with('#'))
        .expect("a ticket card")
        .to_string()
}

fn pairs(replay: &Value) -> Vec<Pair> {
    replay["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] == "escalate" && m["to_id"] != BOARD)
        .map(|m| {
            let body = m["body"].as_str().unwrap();
            let ticket = m["to_id"].as_str().unwrap().to_string();
            Pair {
                ticket_label: label_of(replay, &ticket),
                worker: closes(body),
                worker_label: body.split(" has sat").next().unwrap().to_string(),
                ticket,
            }
        })
        .collect()
}

fn limited_pool() -> H {
    let c = Config::from_value(json!({"pools": {"claude": {"driver": "claudeAgent", "model": OPUS,
        "strategy": "priority", "members": [{"instanceId": LIMITED}, {"instanceId": READY}]}}}))
    .unwrap();
    let h = H::build(Vec::new(), c);
    h.fake.set_providers(vec![provider(LIMITED, "claudeAgent", &[OPUS]), provider(READY, "claudeAgent", &[OPUS])]);
    h
}

fn on(h: &H, id: &str, instance: &str) {
    let mut t = thread(id, "idle", T0);
    t["providerInstanceId"] = json!(instance);
    t["itemCount"] = json!(10);
    h.fake.put(t);
}

async fn picked(h: &H, id: &str) {
    let p = h.wf(id, "pick", json!({"pool": "claude"})).await;
    assert_eq!(p["instanceId"], LIMITED, "{p}");
    h.wf(id, "picked", json!({"pick": p["pick"], "thread": id})).await;
}

fn fail(h: &H, id: &str, run: u32, limit: bool, minute: i64) {
    let run_id = format!("run:{id}:{run}");
    h.fake.update(id, json!({"status": "failed", "latestRunId": run_id, "updatedAt": at(minute)}));
    if limit {
        let text = "You've hit your usage limit. Try again later.";
        h.fake.set_items(id, vec![usage_limit_item(&run_id, text)]);
    }
}

fn sends(h: &H) -> BTreeMap<String, usize> {
    let mut n = BTreeMap::new();
    for s in h.sent() {
        *n.entry(s["threadId"].as_str().unwrap().to_string()).or_default() += 1;
    }
    n
}

fn protocol(h: &H, kind: &str) -> Vec<String> {
    let head = format!("[inspan {kind}");
    h.sent()
        .into_iter()
        .filter_map(|s| s["message"].as_str().map(String::from))
        .filter(|m| m.starts_with(&head) || m.contains(&format!("\n{head}")))
        .collect()
}

async fn pass(h: &H, minute: i64, runs: &mut BTreeMap<String, u32>, limit: bool) {
    let before = sends(h);
    h.clock.set(&at(minute));
    h.app.wf.mark_limits().await.unwrap();
    h.app.wf.tick().await.unwrap();
    for (id, n) in sends(h) {
        if before.get(&id).is_none_or(|b| *b < n)
            && let Some(run) = runs.get_mut(&id)
        {
            *run += 1;
            fail(h, &id, *run, limit, minute);
        }
    }
}

#[tokio::test]
async fn a_limited_pool_gets_move_cards_and_no_nudges_or_escalations() {
    let replay = replay();
    let pairs = pairs(&replay);
    assert_eq!(pairs.len(), 8);
    let as_of = replay["openAsOf"].as_str().unwrap();
    let open: Vec<&str> = replay["cards"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["data"]["kind"] == "escalate")
        .filter(|c| c["resolved_at"].as_str().is_none_or(|r| r > as_of))
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(open, ["b3", "b4", "b6", "b7", "c1", "c2"]);

    let h = limited_pool();
    let reset = at(73);
    let mut runs = BTreeMap::new();
    for p in &pairs {
        if !runs.contains_key(&p.ticket) {
            on(&h, &p.ticket, LIMITED);
            picked(&h, &p.ticket).await;
            h.wf(&p.ticket, "join", json!({"parent": BOARD, "label": p.ticket_label, "role": "ticket"})).await;
            runs.insert(p.ticket.clone(), 1);
        }
        on(&h, &p.worker, LIMITED);
        picked(&h, &p.worker).await;
        h.wf(&p.ticket, "openChild", json!({"role": "worker", "label": p.worker_label})).await;
        h.wf(&p.worker, "join", json!({"parent": p.ticket, "label": p.worker_label, "role": "worker"})).await;
        runs.insert(p.worker.clone(), 1);
    }
    for id in runs.keys() {
        fail(&h, id, 1, true, 1);
        h.fake.update(id, json!({"snoozed": true, "snoozedUntil": reset}));
    }

    for minute in 2..=12 {
        pass(&h, minute, &mut runs, true).await;
    }

    assert!(protocol(&h, "nudge").is_empty(), "{:?}", protocol(&h, "nudge"));
    assert!(protocol(&h, "escalate").is_empty(), "{:?}", protocol(&h, "escalate"));
    let cards = h.app.wf.cards().unwrap();
    assert!(cards.iter().all(|c| c.kind != "escalate"), "{cards:?}");
    let moves: Vec<&str> = cards.iter().filter(|c| c.offer.is_some()).filter_map(|c| c.ticket.as_deref()).collect();
    assert_eq!(moves.len(), runs.len(), "{cards:?}");
    assert!(runs.keys().all(|id| moves.contains(&id.as_str())), "{moves:?}");
    assert_eq!(cards.len(), moves.len(), "{cards:?}");
    for ln in h.app.store.links_open().unwrap() {
        assert_eq!((ln.nudges, ln.escalated), (0, false), "{}", ln.label);
    }

    pass(&h, 74, &mut runs, false).await;
    let nudges = protocol(&h, "nudge");
    assert_eq!(nudges.len(), runs.len(), "{nudges:?}");
    assert!(nudges.iter().all(|n| n.contains("stopped on a usage limit, which has now reset")), "{nudges:?}");
    assert!(protocol(&h, "escalate").is_empty());
    for ln in h.app.store.links_open().unwrap() {
        assert_eq!(ln.nudges, 0, "{}", ln.label);
    }
}

#[tokio::test]
async fn a_worker_escalation_waits_while_its_tickets_pool_is_limited() {
    let h = limited_pool();
    on(&h, TICKET, LIMITED);
    on(&h, WORKER, READY);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 1/1"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    h.app
        .store
        .limit_set(LIMITED, &Limit { until: at(30), reason: Some("usage limit".into()), at: T0.into(), thread: None })
        .unwrap();
    let mut runs = BTreeMap::from([(WORKER.to_string(), 1)]);
    fail(&h, WORKER, 1, false, 1);

    for minute in 2..=10 {
        pass(&h, minute, &mut runs, false).await;
    }
    assert_eq!(protocol(&h, "nudge").len(), 2, "{:?}", protocol(&h, "nudge"));
    assert!(protocol(&h, "escalate").is_empty(), "{:?}", protocol(&h, "escalate"));
    assert!(!h.app.store.link_get(WORKER).unwrap().unwrap().escalated);

    pass(&h, 31, &mut runs, false).await;
    let up = protocol(&h, "escalate");
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(up[0].contains("#41 PR 1/1 failed 3 runs in a row through 2 nudges"), "{}", up[0]);
    assert_eq!(sends(&h).get(TICKET), Some(&1));
}

#[tokio::test]
async fn an_idle_escalation_still_says_how_long_it_sat_idle() {
    let h = H::new();
    h.wf(TICKET, "init", json!({"role": "ticket", "root": true})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 1/2"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/2", "role": "worker"})).await;
    for minute in [46, 92, 138] {
        h.tick(minute).await;
    }
    let up = protocol(&h, "escalate");
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(up[0].contains("#41 PR 1/2 has sat idle for 138 min through 2 nudges"), "{}", up[0]);
}

async fn linked(h: &H, ticket_on: &str, worker_on: &str) {
    on(h, TICKET, ticket_on);
    on(h, WORKER, worker_on);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 1/1"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
}

#[tokio::test]
async fn an_idle_thread_on_a_member_that_just_hit_its_limit_is_not_nudged() {
    let h = limited_pool();
    on(&h, "mcp:stopped", LIMITED);
    on(&h, TICKET, LIMITED);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "down": 45})).await;
    fail(&h, "mcp:stopped", 1, true, 45);

    pass(&h, 46, &mut BTreeMap::new(), false).await;

    assert!(protocol(&h, "nudge").is_empty(), "{:?}", protocol(&h, "nudge"));
}

#[tokio::test]
async fn a_limit_stop_after_the_nudges_ran_out_resumes_at_the_reset_without_escalating() {
    let h = limited_pool();
    linked(&h, READY, LIMITED).await;
    let mut runs = BTreeMap::from([(WORKER.to_string(), 1)]);
    fail(&h, WORKER, 1, false, 1);
    pass(&h, 2, &mut runs, false).await;
    pass(&h, 3, &mut runs, true).await;
    h.fake.update(WORKER, json!({"snoozed": true, "snoozedUntil": at(20)}));
    for minute in 4..=19 {
        pass(&h, minute, &mut runs, true).await;
    }
    assert_eq!(protocol(&h, "nudge").len(), 2);

    pass(&h, 21, &mut runs, false).await;
    let nudges = protocol(&h, "nudge");
    assert_eq!(nudges.len(), 3, "{nudges:?}");
    assert!(nudges[2].contains("stopped on a usage limit, which has now reset"), "{}", nudges[2]);
    assert!(protocol(&h, "escalate").is_empty(), "{:?}", protocol(&h, "escalate"));
    assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().nudges, 2);
}

#[tokio::test]
async fn a_queued_escalation_waits_for_its_ticket_to_come_off_a_limit() {
    let h = limited_pool();
    linked(&h, LIMITED, READY).await;
    h.fake.update(TICKET, json!({"status": "running"}));
    let mut runs = BTreeMap::from([(WORKER.to_string(), 1)]);
    fail(&h, WORKER, 1, false, 1);
    for minute in 2..=4 {
        pass(&h, minute, &mut runs, false).await;
    }
    assert!(h.app.store.link_get(WORKER).unwrap().unwrap().escalated);
    assert!(protocol(&h, "escalate").is_empty());

    fail(&h, TICKET, 1, true, 5);
    h.fake.update(TICKET, json!({"snoozed": true, "snoozedUntil": at(30)}));
    for minute in 6..=20 {
        pass(&h, minute, &mut runs, false).await;
    }
    h.clock.set(&at(25));
    assert!(!h.app.wf.watcher_alive());
    h.wf(WORKER, "send", json!({"kind": "event", "body": "still on it"})).await;
    let woke: Vec<String> = h
        .sent()
        .into_iter()
        .filter(|s| s["threadId"] == TICKET)
        .filter_map(|s| s["message"].as_str().map(String::from))
        .collect();
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("still on it"), "{}", woke[0]);
    assert!(protocol(&h, "escalate").is_empty(), "{:?}", protocol(&h, "escalate"));
    for minute in 26..=29 {
        pass(&h, minute, &mut runs, false).await;
    }

    pass(&h, 31, &mut runs, false).await;
    let up = protocol(&h, "escalate");
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(up[0].contains("#41 PR 1/1 failed 3 runs in a row through 2 nudges"), "{}", up[0]);
}

#[tokio::test]
async fn a_clean_run_between_failures_restarts_the_count() {
    let h = limited_pool();
    linked(&h, READY, READY).await;
    fail(&h, WORKER, 1, false, 1);
    h.tick(2).await;
    h.fake.update(
        WORKER,
        json!({"status": "idle", "latestRunId": format!("run:{WORKER}:2"), "pendingBackgroundTasks": [{"id": "b1"}]}),
    );
    h.tick(3).await;
    h.fake.update(WORKER, json!({"pendingBackgroundTasks": []}));
    fail(&h, WORKER, 3, false, 3);
    h.tick(4).await;
    fail(&h, WORKER, 4, false, 4);
    h.tick(5).await;
    let up = protocol(&h, "escalate");
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(up[0].contains("#41 PR 1/1 failed 2 runs in a row through 2 nudges"), "{}", up[0]);
}

#[tokio::test]
async fn an_interrupted_run_is_named_as_such_in_the_escalation() {
    let h = limited_pool();
    linked(&h, READY, READY).await;
    for (run, minute) in [(1, 1), (2, 2), (3, 3)] {
        h.fake.update(WORKER, json!({"status": "interrupted", "latestRunId": format!("run:{WORKER}:{run}")}));
        h.tick(minute + 1).await;
    }
    let up = protocol(&h, "escalate");
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(up[0].contains("#41 PR 1/1 had its last run end interrupted through 2 nudges"), "{}", up[0]);
}

#[tokio::test]
async fn a_limit_stop_older_than_the_lookback_is_nudged_as_a_plain_failure() {
    let h = limited_pool();
    linked(&h, READY, LIMITED).await;
    fail(&h, WORKER, 1, true, 0);
    h.clock.set("2026-11-18T13:00:00Z");
    h.app.wf.tick().await.unwrap();
    let nudges: Vec<String> = h
        .sent()
        .into_iter()
        .filter(|s| s["threadId"] == WORKER)
        .filter_map(|s| s["message"].as_str().map(String::from))
        .collect();
    assert_eq!(nudges.len(), 1, "{nudges:?}");
    assert!(nudges[0].contains("Your last run ended failed."), "{}", nudges[0]);
    assert!(h.app.store.limit_stop(WORKER, &format!("run:{WORKER}:1")).unwrap().is_none());
}

#[tokio::test]
async fn a_run_that_waits_for_approval_then_fails_still_counts() {
    let h = limited_pool();
    linked(&h, READY, READY).await;
    fail(&h, WORKER, 1, false, 1);
    h.tick(2).await;
    h.fake.update(
        WORKER,
        json!({"status": "waiting", "latestRunId": format!("run:{WORKER}:2"), "pendingRequestCount": 1}),
    );
    h.tick(3).await;
    h.fake.update(WORKER, json!({"pendingRequestCount": 0}));
    fail(&h, WORKER, 2, false, 3);
    h.tick(4).await;
    fail(&h, WORKER, 3, false, 4);
    h.tick(5).await;
    let up = protocol(&h, "escalate");
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(up[0].contains("#41 PR 1/1 failed 3 runs in a row through 2 nudges"), "{}", up[0]);
}
