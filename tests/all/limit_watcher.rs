use crate::common::*;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::{Failure, Rule, provider, thread, usage_limit_item};
use inspan::store::{Limit, Link, WaitingItem};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const OPUS: &str = "claude-opus-5-5";
const LIMITED: &str = "claude-2";
const READY: &str = "claude-1";
const PEER: &str = "mcp:peer";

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
async fn a_failed_dispatch_read_keeps_limited_watcher_wakes_queued() {
    let h = limited_pool();
    on(&h, TICKET, LIMITED);
    let store = &h.app.store;
    store.limit_set(LIMITED, &Limit { until: at(30), reason: None, at: T0.into(), thread: None }).unwrap();
    store.outbox_push(TICKET, "[inspan nudge from=watcher msg=m1] idle", "m1", T0).unwrap();
    store.outbox_push(TICKET, "[inspan escalate from=worker msg=m2] stuck", "m2", T0).unwrap();
    store.outbox_push(TICKET, "[inspan event from=worker msg=m3] progress", "m3", T0).unwrap();
    h.fake.fault(Rule::on("t3_thread_read").target(TICKET).call(2).fail(Failure::down("status unavailable")));

    h.tick(1).await;
    assert_eq!(h.last_message(), "[inspan event from=worker msg=m3] progress");
    assert_eq!(store.outbox_all().unwrap().len(), 2);
    h.tick(29).await;
    assert_eq!(h.sent().len(), 1);
    h.tick(30).await;
    assert_eq!(protocol(&h, "nudge").len(), 1);
    assert_eq!(protocol(&h, "escalate").len(), 1);
    assert!(store.outbox_all().unwrap().is_empty());
}

#[tokio::test]
async fn an_unreadable_limit_stop_defers_a_queued_nudge_until_the_next_check() {
    let h = limited_pool();
    on(&h, TICKET, READY);
    fail(&h, TICKET, 1, false, 1);
    h.app.store.outbox_push(TICKET, "[inspan nudge from=watcher msg=m1] idle", "m1", T0).unwrap();
    h.fake.fault(Rule::on("t3_thread_read").target(TICKET).call(3).fail(Failure::down("activity unavailable")));
    h.tick(2).await;
    assert!(h.sent().is_empty());
    assert_eq!(h.app.store.outbox_all().unwrap().len(), 1);
    h.tick(3).await;
    assert_eq!(protocol(&h, "nudge").len(), 1);
    assert!(h.app.store.outbox_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_snoozed_worker_card_does_not_suppress_its_tickets_escalation() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let mut ticket = h.app.store.link_get(TICKET).unwrap().unwrap();
    ticket.nudges = ticket.params.miss;
    h.app.store.link_save(&ticket).unwrap();
    let item = WaitingItem { id: "a1".into(), text: "Review".into(), from: None, link: None, at: T0.into() };
    let card = json!({"kind": "gate", "ticket": TICKET, "snoozedUntil": at(180),
        "worker": {"thread": WORKER, "label": "worker", "gate": "review"}});
    h.app.store.waiting_insert(BOARD, &item, Some(&card)).unwrap();
    assert_eq!(h.tick(135).await, ["escalate widgets#41 to board"]);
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
    on(&h, PEER, READY);
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 2/2"})).await;
    h.wf(PEER, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;
    h.wf(PEER, "send", json!({"kind": "event", "body": "still on it"})).await;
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

fn escalate_cards(h: &H, ticket: &str) -> Vec<inspan::board::Card> {
    let all = h.app.wf.cards_with(true).unwrap();
    all.into_iter().filter(|c| c.kind == "escalate" && c.ticket.as_deref() == Some(ticket)).collect()
}

fn held_escalations(h: &H, to: &str) -> usize {
    let held = h.app.store.outbox_all().unwrap();
    held.iter().filter(|i| i.to == to && i.text.starts_with("[inspan escalate")).count()
}

async fn escalated_ticket(h: &H) {
    on(h, TICKET, READY);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let mut runs = BTreeMap::from([(TICKET.to_string(), 1)]);
    fail(h, TICKET, 1, false, 1);
    for minute in 2..=5 {
        pass(h, minute, &mut runs, false).await;
    }
    let open = escalate_cards(h, TICKET);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].resolved.is_none());
}

#[tokio::test]
async fn the_replay_escalate_cards_retire_once_their_tickets_recovered() {
    let replay = replay();
    let as_of = replay["openAsOf"].as_str().unwrap();
    let h = limited_pool();
    h.clock.set(as_of);
    for row in replay["links"].as_array().unwrap() {
        let ln: Link = serde_json::from_value(row["data"].clone()).unwrap();
        let mut t = thread(&ln.child, "idle", ln.last_seen.as_deref().unwrap());
        t["providerInstanceId"] = json!(READY);
        h.fake.put(t);
        h.app.store.link_save(&ln).unwrap();
    }
    let open =
        replay["cards"].as_array().unwrap().iter().filter(|c| c["resolved_at"].as_str().is_none_or(|r| r > as_of));
    for c in open {
        let s = |k: &str| c[k].as_str().map(String::from);
        let item = WaitingItem {
            id: s("id").unwrap(),
            text: s("text").unwrap(),
            from: s("from_label"),
            link: s("link"),
            at: s("opened_at").unwrap(),
        };
        h.app.store.waiting_insert(BOARD, &item, Some(&c["data"])).unwrap();
    }
    let escalations = |cards: &[inspan::board::Card]| -> Vec<String> {
        cards.iter().filter(|c| c.kind == "escalate").map(|c| c.id.clone()).collect()
    };
    assert_eq!(escalations(&h.app.wf.cards().unwrap()), ["b3", "b4", "b6", "b7", "c1", "c2"]);

    h.app.wf.tick().await.unwrap();

    let cards = h.app.wf.cards().unwrap();
    assert!(escalations(&cards).is_empty(), "{cards:?}");
    let left: Vec<&str> = cards.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(left, ["d3", "d4", "d5"]);
    let all = h.app.wf.cards_with(true).unwrap();
    for c in all.iter().filter(|c| c.kind == "escalate") {
        assert_eq!(c.resolution.as_deref(), Some("the ticket reported again"), "{}", c.id);
    }
    assert!(protocol(&h, "nudge").is_empty(), "{:?}", protocol(&h, "nudge"));
}

#[tokio::test]
async fn an_escalated_ticket_that_sends_up_retires_its_escalate_card() {
    let h = limited_pool();
    escalated_ticket(&h).await;

    h.wf(TICKET, "send", json!({"kind": "note", "body": "back on it"})).await;

    let cards = escalate_cards(&h, TICKET);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].resolution.as_deref(), Some("the ticket reported again"));
    assert!(!h.app.store.link_get(TICKET).unwrap().unwrap().escalated);
}

#[tokio::test]
async fn an_escalated_ticket_that_runs_cleanly_again_retires_its_escalate_card() {
    let h = limited_pool();
    escalated_ticket(&h).await;
    h.tick(6).await;
    assert!(escalate_cards(&h, TICKET)[0].resolved.is_none(), "the same failed run is no recovery");

    h.fake.update(TICKET, json!({"status": "idle", "latestRunId": format!("run:{TICKET}:9"), "updatedAt": at(7)}));
    h.tick(8).await;

    let cards = escalate_cards(&h, TICKET);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].resolution.as_deref(), Some("the thread ran again"));
    let ln = h.app.store.link_get(TICKET).unwrap().unwrap();
    assert_eq!((ln.escalated, ln.nudges, ln.escalation), (false, 0, None));
}

async fn held_worker_escalation(h: &H) -> BTreeMap<String, u32> {
    linked(h, LIMITED, READY).await;
    h.fake.update(TICKET, json!({"status": "running"}));
    let mut runs = BTreeMap::from([(WORKER.to_string(), 1)]);
    fail(h, WORKER, 1, false, 1);
    for minute in 2..=4 {
        pass(h, minute, &mut runs, false).await;
    }
    fail(h, TICKET, 1, true, 5);
    h.fake.update(TICKET, json!({"snoozed": true, "snoozedUntil": at(30)}));
    pass(h, 6, &mut runs, false).await;
    assert!(h.app.store.link_get(WORKER).unwrap().unwrap().escalated);
    assert_eq!(held_escalations(h, TICKET), 1);
    runs
}

#[tokio::test]
async fn a_worker_that_sends_up_drops_its_held_escalation() {
    let h = limited_pool();
    let mut runs = held_worker_escalation(&h).await;

    h.clock.set(&at(7));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "back on it"})).await;
    assert_eq!(held_escalations(&h, TICKET), 0);

    h.fake.update(WORKER, json!({"status": "completed", "latestRunId": format!("run:{WORKER}:9"), "updatedAt": at(7)}));
    runs.clear();
    pass(&h, 31, &mut runs, false).await;
    assert!(protocol(&h, "escalate").is_empty(), "{:?}", protocol(&h, "escalate"));
}

#[tokio::test]
async fn a_worker_that_runs_cleanly_again_drops_its_held_escalation() {
    let h = limited_pool();
    let mut runs = held_worker_escalation(&h).await;

    h.fake.update(WORKER, json!({"status": "completed", "latestRunId": format!("run:{WORKER}:9"), "updatedAt": at(7)}));
    runs.clear();
    pass(&h, 8, &mut runs, false).await;
    assert_eq!(held_escalations(&h, TICKET), 0);
    let ln = h.app.store.link_get(WORKER).unwrap().unwrap();
    assert_eq!((ln.escalated, ln.nudges), (false, 0));
    assert!(ln.unread.is_empty(), "{:?}", ln.unread);

    pass(&h, 31, &mut runs, false).await;
    assert!(protocol(&h, "escalate").is_empty(), "{:?}", protocol(&h, "escalate"));
}

#[tokio::test]
async fn a_worker_that_runs_again_after_its_escalation_was_delivered_tells_its_ticket() {
    let h = limited_pool();
    linked(&h, READY, READY).await;
    let mut runs = BTreeMap::from([(WORKER.to_string(), 1)]);
    fail(&h, WORKER, 1, false, 1);
    for minute in 2..=5 {
        pass(&h, minute, &mut runs, false).await;
    }
    assert_eq!(protocol(&h, "escalate").len(), 1);

    h.fake.update(WORKER, json!({"status": "running", "latestRunId": format!("run:{WORKER}:9"), "updatedAt": at(6)}));
    runs.clear();
    pass(&h, 6, &mut runs, false).await;

    let ln = h.app.store.link_get(WORKER).unwrap().unwrap();
    assert_eq!((ln.escalated, ln.nudges), (false, 0));
    assert_eq!(ln.unread.len(), 1, "{:?}", ln.unread);
    let note = h.app.store.msg_get(&ln.unread[0]).unwrap().unwrap();
    assert!(note.body.contains("#41 PR 1/1 ran again after its escalation"), "{}", note.body);
}

fn forget_escalation(h: &H, id: &str) {
    let mut ln = h.app.store.link_get(id).unwrap().unwrap();
    assert!(ln.escalated && ln.escalation.is_some());
    ln.escalation = None;
    h.app.store.link_save(&ln).unwrap();
}

#[tokio::test]
async fn an_escalation_stored_before_the_upgrade_retires_on_the_next_clean_run() {
    let h = limited_pool();
    escalated_ticket(&h).await;
    forget_escalation(&h, TICKET);

    h.tick(6).await;
    assert!(escalate_cards(&h, TICKET)[0].resolved.is_none(), "the same failed run is no recovery");
    let ln = h.app.store.link_get(TICKET).unwrap().unwrap();
    assert!(ln.escalated);
    assert_eq!(ln.escalation.and_then(|e| e.run), Some(format!("run:{TICKET}:3")));

    h.fake.update(TICKET, json!({"status": "idle", "latestRunId": format!("run:{TICKET}:9"), "updatedAt": at(7)}));
    h.tick(8).await;
    assert_eq!(escalate_cards(&h, TICKET)[0].resolution.as_deref(), Some("the thread ran again"));
    assert!(!h.app.store.link_get(TICKET).unwrap().unwrap().escalated);
}

#[tokio::test]
async fn an_escalation_stored_before_the_upgrade_retires_when_the_thread_is_running() {
    let h = limited_pool();
    escalated_ticket(&h).await;
    forget_escalation(&h, TICKET);

    h.fake.update(TICKET, json!({"status": "running", "latestRunId": format!("run:{TICKET}:9"), "updatedAt": at(6)}));
    h.tick(6).await;
    assert_eq!(escalate_cards(&h, TICKET)[0].resolution.as_deref(), Some("the thread ran again"));
}

#[tokio::test]
async fn a_held_escalation_stored_before_the_upgrade_drops_when_the_worker_sends_up() {
    let h = limited_pool();
    held_worker_escalation(&h).await;
    forget_escalation(&h, WORKER);

    h.clock.set(&at(7));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "back on it"})).await;
    assert_eq!(held_escalations(&h, TICKET), 0);
}

#[tokio::test]
async fn a_worker_that_rejoins_drops_its_held_escalation() {
    let h = limited_pool();
    held_worker_escalation(&h).await;

    h.clock.set(&at(7));
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    assert_eq!(held_escalations(&h, TICKET), 0);
}

#[tokio::test]
async fn a_moved_worker_drops_its_held_escalation() {
    let h = limited_pool();
    held_worker_escalation(&h).await;
    decoy(&h);

    let fork = "mcp:worker-fork";
    h.app
        .store
        .rebind(&inspan::store::Rebind {
            old: WORKER,
            new: fork,
            link: None,
            board: BOARD,
            card: None,
            pick: 0,
            summary: "moved the worker",
            at: T0,
        })
        .unwrap();
    assert_eq!(held_escalations(&h, TICKET), 1, "only the moved worker's escalation drops");
}

fn decoy(h: &H) {
    let body = format!(
        "[inspan escalate from=\"x\" msg=m1]\nchase {} failed 3 runs in a row through 2 nudges, with no gate open. \
         Look at it (t3.t3_thread_read), then wf.reply, relaunch it, or wf.close({{child: \"mcp:other\"}}). Its thread: mcp:other",
        inspan::store::close_call(WORKER)
    );
    h.app.store.outbox_push(TICKET, &body, "m1", T0).unwrap();
}

#[tokio::test]
async fn a_recovery_leaves_a_siblings_held_escalation_that_quotes_its_close_call() {
    let h = limited_pool();
    held_worker_escalation(&h).await;
    decoy(&h);
    forget_escalation(&h, WORKER);

    h.clock.set(&at(7));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "back on it"})).await;
    assert_eq!(held_escalations(&h, TICKET), 1, "only the sibling's escalation stays");
}

#[tokio::test]
async fn a_recovery_drops_every_held_escalation_about_the_worker() {
    let h = limited_pool();
    held_worker_escalation(&h).await;
    let older = format!(
        "[inspan escalate from=\"#41 PR 1/1\" msg=m2]\n#41 PR 1/1 failed 3 runs in a row through 2 nudges, with no gate open. \
         Look at it (t3.t3_thread_read), then wf.reply, relaunch it, or {}. Its thread: {WORKER}",
        inspan::store::close_call(WORKER)
    );
    h.app.store.outbox_push(TICKET, &older, "m2", T0).unwrap();
    decoy(&h);
    assert_eq!(held_escalations(&h, TICKET), 3);

    h.clock.set(&at(7));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "back on it"})).await;
    assert_eq!(held_escalations(&h, TICKET), 1, "only the sibling's escalation stays");
}

#[tokio::test]
async fn a_closed_worker_that_rejoins_drops_its_held_escalation() {
    let h = limited_pool();
    held_worker_escalation(&h).await;
    h.clock.set(&at(7));
    h.wf(TICKET, "close", json!({"child": WORKER})).await;
    assert_eq!(held_escalations(&h, TICKET), 1);

    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    assert_eq!(held_escalations(&h, TICKET), 0);
}
