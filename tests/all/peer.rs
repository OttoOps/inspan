use crate::common::*;
use inspan::board::BOARD;
use inspan::fake::{Gate, Rule};
use inspan::reach::ReachPoint;
use inspan::wf::LAST_PASS;
use serde_json::{Value, json};

async fn link_ticket_worker(h: &H) {
    h.wf(TICKET, "init", json!({"role": "ticket", "root": true})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 1/2"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/2", "role": "worker"})).await;
}

#[tokio::test(start_paused = true)]
async fn a_tick_keeps_a_gate_a_peer_process_opened_while_it_read_the_thread() {
    let h = H::new();
    link_ticket_worker(&h).await;
    let peer = h.peer();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(WORKER).call(1).gate(&gate));
    h.clock.set(&at(10));

    let (ticked, ()) = tokio::join!(h.app.wf.tick(), async {
        gate.arrived().await;
        let body = "**ACTION NEEDED:** decide each open review finding";
        peer.wf.dispatch("send", Some(WORKER), json!({"kind": "gate", "gate": "review", "body": body})).await.unwrap();
        gate.release();
    });
    ticked.unwrap();

    let ln = h.app.store.link_get(WORKER).unwrap().unwrap();
    assert_eq!(ln.gate.as_deref(), Some("review"), "the tick's save erased the peer's gate");
    assert!(ln.last_seen.is_some(), "the tick's own fields still land: {ln:?}");
    assert_eq!(h.app.wf.reach().count(ReachPoint::LinkSaveMerged), 1);
}

async fn handoff_during_adoption(h: &H, heir: &'static str) -> Value {
    let peer = h.peer();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(WORKER).call(1).gate(&gate));
    let (handoff, ()) = tokio::join!(h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"})), async {
        gate.arrived().await;
        let adopted = call(&peer, heir, "adopt", json!({"from": TICKET})).await;
        assert_eq!(adopted["adopted"], json!(["#41 PR 1/2"]));
        gate.release();
    });
    let link = h.app.store.link_get(WORKER).unwrap().unwrap();
    assert!(link.closed);
    assert_eq!(link.parent, heir);
    assert!(h.app.store.outbox_all().unwrap().is_empty());
    handoff
}

fn assert_handoff_to_heir(h: &H, handoff: &Value) {
    let sent = h.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["threadId"], BOSS);
    let text = sent[0]["message"].as_str().unwrap();
    assert!(text.contains(&format!("msg={}]", handoff["handle"].as_str().unwrap())), "{text}");
    assert_eq!(text.lines().nth(1), Some("PR merged"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_handoff_wakes_the_ticket_that_adopted_the_worker_before_close() {
    let h = H::new();
    for thread in [TICKET, BOSS] {
        h.wf(thread, "join", json!({"parent": BOARD, "label": thread, "role": "ticket"})).await;
    }
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/2", "role": "worker"})).await;
    let gate = h.wf(WORKER, "send", json!({"kind": "gate", "gate": "review", "body": "review PR"})).await;
    assert_eq!(gate["delivery"], "board");
    let handoff = handoff_during_adoption(&h, BOSS).await;
    assert!(h.app.store.link_get(BOSS).unwrap().unwrap().gate.is_none());
    assert_eq!(handoff["delivery"], "sent");
    assert_handoff_to_heir(&h, &handoff);
    assert_eq!(h.wf(BOSS, "show", json!({"handle": handoff["handle"]})).await["to"], BOSS);
}

#[tokio::test(start_paused = true)]
async fn an_outbox_failure_rolls_back_adoption_of_links_and_cards() {
    let h = H::new();
    for thread in [TICKET, BOSS] {
        h.wf(thread, "join", json!({"parent": BOARD, "label": thread, "role": "ticket"})).await;
    }
    for thread in [WORKER, W2] {
        h.wf(thread, "join", json!({"parent": TICKET, "label": thread, "role": "worker"})).await;
    }
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "review", "body": "review PR"})).await;
    h.fake.fail_tool("t3_thread_send");
    let handoff = h.wf(W2, "send", json!({"kind": "handoff", "body": "PR merged"})).await;
    assert_eq!(handoff["delivery"], "queued");
    h.fake.clear_faults_on("t3_thread_send");
    h.app.store.meta_set(LAST_PASS, T0).unwrap();
    let peer = h.peer();
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER refuse_transfer BEFORE UPDATE OF to_id ON outbox
         BEGIN SELECT RAISE(ABORT, 'outbox transfer failed'); END;",
    )
    .unwrap();
    let err = peer.wf.dispatch("adopt", Some(BOSS), json!({"from": TICKET})).await.unwrap_err();
    assert!(err.to_string().contains("outbox transfer failed"), "{err}");
    let check_owner = |owner: &str| {
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().parent, owner);
        assert_eq!(h.app.wf.cards().unwrap()[0].ticket.as_deref(), Some(owner));
        assert_eq!(h.app.store.outbox_all().unwrap()[0].to, owner);
        assert_eq!(h.app.store.msg_get(handoff["handle"].as_str().unwrap()).unwrap().unwrap().to, owner);
    };
    check_owner(TICKET);
    db.execute_batch("DROP TRIGGER refuse_transfer").unwrap();
    call(&peer, BOSS, "adopt", json!({"from": TICKET})).await;
    check_owner(BOSS);
}

#[tokio::test(start_paused = true)]
async fn a_handoff_adopted_by_the_board_before_close_never_wakes_a_thread() {
    let h = H::new();
    link_ticket_worker(&h).await;
    let handoff = handoff_during_adoption(&h, BOARD).await;
    assert!(h.app.store.link_get(WORKER).unwrap().unwrap().close_order > 0);
    assert_eq!(handoff["delivery"], "board");
    assert!(h.sent().is_empty());
    assert_eq!(h.wf(BOARD, "show", json!({"handle": handoff["handle"]})).await["to"], BOARD);
}

async fn retired_ticket_with_worker(h: &H) {
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/2", "role": "worker"})).await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "ticket done"})).await;
    assert!(h.app.store.link_get(TICKET).unwrap().unwrap().closed);
}

#[tokio::test(start_paused = true)]
async fn a_handoff_follows_adoption_from_a_closed_ticket_before_worker_close() {
    let h = H::new();
    retired_ticket_with_worker(&h).await;
    let handoff = handoff_during_adoption(&h, BOSS).await;
    assert_handoff_to_heir(&h, &handoff);
}

async fn adopt_queued_handoff(h: &H, heir: &'static str) -> Value {
    retired_ticket_with_worker(h).await;
    let peer = h.peer();
    h.app.store.meta_set(LAST_PASS, T0).unwrap();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(TICKET).call(1).gate(&gate));
    let (handoff, ()) = tokio::join!(h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"})), async {
        gate.arrived().await;
        assert!(peer.store.link_get(WORKER).unwrap().unwrap().closed);
        assert_eq!(peer.store.outbox_all().unwrap()[0].to, TICKET);
        call(&peer, heir, "adopt", json!({"from": TICKET})).await;
        gate.release();
    });
    assert!(h.sent().is_empty());
    assert_eq!(h.wf(heir, "show", json!({"handle": handoff["handle"]})).await["to"], heir);
    handoff
}

#[tokio::test(start_paused = true)]
async fn a_handoff_queued_before_adoption_follows_the_retiring_ticket() {
    let h = H::new();
    h.wf(BOSS, "init", json!({"role": "ticket", "root": true})).await;
    let handoff = adopt_queued_handoff(&h, BOSS).await;
    assert_eq!(handoff["delivery"], "queued");
    assert_eq!(h.app.store.outbox_all().unwrap()[0].to, BOSS);
    h.tick(1).await;
    assert_handoff_to_heir(&h, &handoff);
    assert!(h.app.store.outbox_all().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_handoff_queued_before_board_adoption_reaches_the_feed() {
    let h = H::new();
    let handoff = adopt_queued_handoff(&h, BOARD).await;
    assert_eq!(handoff["delivery"], "board");
    let feed = h.wf(BOARD, "feed", json!({})).await;
    assert_eq!(feed[0]["head"], "PR merged");
    assert_eq!(feed[0]["label"], "#41 PR 1/2");
    let event = h.wf(BOARD, "show", json!({"handle": feed[0]["handle"]})).await;
    assert_eq!(event["from"], WORKER);
    assert_eq!(event["body"], "PR merged");
    assert!(h.app.store.outbox_all().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_reinitialized_root_receives_an_adopted_handoff_until_it_rejoins() {
    let h = H::new();
    link_ticket_worker(&h).await;
    h.wf(BOSS, "join", json!({"parent": BOARD, "label": "old", "role": "ticket"})).await;
    h.wf(BOSS, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.wf(BOSS, "init", json!({"role": "ticket", "root": true})).await;
    h.fake.fail_tool("t3_thread_send");
    let handoff = h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"})).await;
    h.fake.clear_faults_on("t3_thread_send");
    let peer = h.peer();
    call(&peer, BOSS, "adopt", json!({"from": TICKET})).await;
    assert_handoff_to_heir(&h, &handoff);
    call(&peer, BOSS, "join", json!({"parent": BOARD, "label": "new", "role": "ticket"})).await;
    call(&peer, BOSS, "send", json!({"kind": "handoff", "body": "done again"})).await;
    h.wf(W2, "join", json!({"parent": BOSS, "label": "other", "role": "worker"})).await;
    let late = h.wf(W2, "send", json!({"kind": "handoff", "body": "late"})).await;
    assert_eq!(late["delivery"], "noted");
    assert_handoff_to_heir(&h, &handoff);
}

#[tokio::test(start_paused = true)]
async fn board_adoption_while_handoff_waits_for_the_workflow_lock_is_not_a_rejoin() {
    let h = H::new();
    link_ticket_worker(&h).await;
    h.wf(W2, "join", json!({"parent": BOSS, "role": "worker", "label": "other"})).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").target(BOSS).call(1).gate(&gate));
    let peer = h.peer();
    let busy = h.wf(W2, "send", json!({"kind": "event", "body": "busy"}));
    let (_, handoff) = tokio::join!(busy, async {
        gate.arrived().await;
        let closing = h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"}));
        tokio::pin!(closing);
        assert!(futures_util::FutureExt::now_or_never(closing.as_mut()).is_none());
        call(&peer, BOARD, "adopt", json!({"from": TICKET})).await;
        gate.release();
        closing.await
    });
    assert_eq!(handoff["delivery"], "board");
    assert_eq!(h.sent().len(), 1);
    assert!(h.app.store.link_get(WORKER).unwrap().unwrap().close_order > 0);
}

#[tokio::test(start_paused = true)]
async fn a_peer_reopening_an_upgraded_root_cannot_purge_its_adopted_handoff() {
    let h = H::new();
    h.wf(BOSS, "join", json!({"parent": BOARD, "label": "old", "role": "ticket"})).await;
    h.wf(BOSS, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.app.store.node_set(BOSS, "ticket", &at(1)).unwrap();
    rusqlite::Connection::open(h.app.store.path())
        .unwrap()
        .execute_batch("ALTER TABLE outbox DROP COLUMN adopted_from")
        .unwrap();
    assert!(h.app.store.meta_get(&format!("root_binding:{BOSS}")).unwrap().is_none());
    let handoff = adopt_queued_handoff(&h, BOSS).await;
    let peer = h.peer();
    let reply = call(&peer, BOARD, "reply", json!({"to": BOSS, "reopen": true, "body": "resume"})).await;
    assert_eq!(reply["delivery"], "sent");
    let sent = h.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["threadId"], BOSS);
    let text = sent[0]["message"].as_str().unwrap();
    assert!(text.contains(handoff["handle"].as_str().unwrap()) && text.contains("PR merged"), "{text}");
    assert!(text.contains("resume"));
    assert!(peer.store.outbox_all().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn adoption_retries_only_handoffs_transferred_from_the_requested_source() {
    let h = H::new();
    link_ticket_worker(&h).await;
    h.wf(W2, "join", json!({"parent": BOSS, "label": "other", "role": "worker"})).await;
    h.fake.fail_tool("t3_thread_send");
    let other = h.wf(W2, "send", json!({"kind": "handoff", "body": "other completion"})).await;
    let peer = h.peer();
    call(&peer, BOSS, "adopt", json!({"from": "mcp:unrelated"})).await;
    let handoff = h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"})).await;
    let err = peer.wf.dispatch("adopt", Some(BOSS), json!({"from": TICKET})).await.unwrap_err();
    assert!(err.to_string().contains("retry wf.adopt"));
    h.fake.clear_faults_on("t3_thread_send");
    call(&peer, BOSS, "adopt", json!({"from": "mcp:unrelated"})).await;
    assert!(h.sent().is_empty());
    call(&peer, BOSS, "adopt", json!({"from": TICKET})).await;
    assert_handoff_to_heir(&h, &handoff);
    assert!(!h.last_message().contains("other completion"));
    let pending = peer.store.outbox_all().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].handle, other["handle"]);
}

#[tokio::test(start_paused = true)]
async fn repeating_close_on_a_historical_link_preserves_the_roots_adopted_handoff() {
    let h = H::new();
    link_ticket_worker(&h).await;
    h.wf(BOSS, "join", json!({"parent": BOARD, "label": "old", "role": "ticket"})).await;
    h.wf(BOSS, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.wf(BOSS, "init", json!({"role": "ticket", "root": true})).await;
    h.fake.fail_tool("t3_thread_send");
    let handoff = h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"})).await;
    let peer = h.peer();
    let err = peer.wf.dispatch("adopt", Some(BOSS), json!({"from": TICKET})).await.unwrap_err();
    assert!(err.to_string().contains("retry wf.adopt"));
    let before = peer.store.link_get(BOSS).unwrap().unwrap();
    let close = h.wf(BOARD, "close", json!({"child": BOSS})).await;
    assert_eq!(close["closed"], "old");
    assert_eq!(peer.store.link_get(BOSS).unwrap().unwrap(), before);
    assert_eq!(peer.store.outbox_all().unwrap().len(), 1);
    h.fake.clear_faults_on("t3_thread_send");
    call(&peer, BOSS, "adopt", json!({"from": TICKET})).await;
    assert_handoff_to_heir(&h, &handoff);
    assert!(peer.store.outbox_all().unwrap().is_empty());
}

async fn during_parent_limit_check(method: &'static str, args: Value) -> (H, Value) {
    let h = H::new();
    link_ticket_worker(&h).await;
    let peer = h.peer();
    call(&peer, BOSS, "adopt", json!({"from": TICKET})).await;
    let mut worker = peer.store.link_get(WORKER).unwrap().unwrap();
    worker.nudges = worker.params.miss;
    peer.store.link_save(&worker).unwrap();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(BOSS).call(1).gate(&gate));
    let (actions, result) = tokio::join!(h.tick(135), async {
        tokio::time::timeout(std::time::Duration::from_secs(1), gate.arrived()).await.unwrap();
        let result = call(&peer, WORKER, method, args).await;
        gate.release();
        result
    });
    assert!(actions.is_empty(), "{actions:?}");
    let worker = peer.store.link_get(WORKER).unwrap().unwrap();
    assert!(!worker.escalated && worker.escalation.is_none());
    assert!(peer.store.outbox_all().unwrap().is_empty());
    (h, result)
}

#[tokio::test(start_paused = true)]
async fn a_watcher_cannot_escalate_a_worker_closed_during_the_parent_limit_check() {
    let (h, handoff) = during_parent_limit_check("send", json!({"kind": "handoff", "body": "PR merged"})).await;
    assert!(h.app.store.link_get(WORKER).unwrap().unwrap().closed);
    assert_handoff_to_heir(&h, &handoff);
}

#[tokio::test(start_paused = true)]
async fn a_watcher_rechecks_progress_gates_and_pauses_after_the_parent_limit_check() {
    for (method, args) in [
        ("send", json!({"kind": "note", "body": "checks passed"})),
        ("gate", json!({"open": "review"})),
        ("pause", json!({})),
    ] {
        let (h, _) = during_parent_limit_check(method, args).await;
        let worker = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(worker.nudges, 0);
        assert_eq!(worker.gate.is_some(), method == "gate");
        assert_eq!(worker.paused_at.is_some(), method == "pause");
        assert!(h.sent().is_empty(), "{method}");
    }
}

#[tokio::test(start_paused = true)]
async fn adoption_retries_a_queued_handoff_without_a_watcher() {
    let h = H::new();
    link_ticket_worker(&h).await;
    h.fake.fail_tool("t3_thread_send");
    let handoff = h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"})).await;
    assert_eq!(handoff["delivery"], "queued");
    let peer = h.peer();
    let err = peer.wf.dispatch("adopt", Some(BOSS), json!({"from": TICKET})).await.unwrap_err();
    assert!(err.to_string().contains("retry wf.adopt"), "{err}");
    assert_eq!(peer.store.outbox_all().unwrap()[0].to, BOSS);
    h.fake.clear_faults_on("t3_thread_send");
    call(&peer, BOSS, "adopt", json!({"from": TICKET})).await;
    assert_handoff_to_heir(&h, &handoff);
    assert!(h.app.store.outbox_all().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn adoption_waits_for_a_handoff_already_in_the_transport() {
    let h = H::new();
    link_ticket_worker(&h).await;
    let peer = h.peer();
    h.fake.put(inspan::fake::thread(W2, "idle", T0));
    call(&peer, W2, "join", json!({"parent": BOSS, "role": "worker", "label": "other"})).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").target(TICKET).call(1).gate(&gate));
    let (handoff, ()) = tokio::join!(h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"})), async {
        gate.arrived().await;
        let adopt = call(&peer, BOSS, "adopt", json!({"from": TICKET}));
        tokio::pin!(adopt);
        assert!(futures_util::FutureExt::now_or_never(adopt.as_mut()).is_none());
        assert_eq!(peer.store.outbox_all().unwrap()[0].to, TICKET);
        let unrelated = call(&peer, W2, "send", json!({"kind": "handoff", "body": "unrelated"}));
        let delivered = tokio::time::timeout(std::time::Duration::from_secs(1), unrelated).await.unwrap();
        assert_eq!(delivered["delivery"], "sent");
        gate.release();
        adopt.await;
    });
    assert_eq!(handoff["delivery"], "sent");
    assert_eq!(h.sent().len(), 2);
    assert_eq!(h.sent()[0]["threadId"], BOSS);
    assert_eq!(h.sent()[1]["threadId"], TICKET);
    assert!(h.app.store.outbox_all().unwrap().is_empty());
}

fn queue_escalation(h: &H) {
    let store = &h.app.store;
    let mut worker = store.link_get(WORKER).unwrap().unwrap();
    let handle = store.msg_new("watcher", TICKET, "escalate", "idle worker", T0).unwrap();
    store.outbox_push(TICKET, "[inspan escalate from=watcher] idle worker", &handle, T0).unwrap();
    worker.escalated = true;
    worker.escalation = Some(inspan::store::Escalation { handle: Some(handle), run: Some(format!("run:{WORKER}:1")) });
    store.link_save(&worker).unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_handoff_waits_for_an_adopted_escalation_already_in_dispatch() {
    let h = H::new();
    link_ticket_worker(&h).await;
    queue_escalation(&h);
    let peer = h.peer();
    call(&peer, BOSS, "adopt", json!({"from": TICKET})).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").target(BOSS).call(1).gate(&gate));
    let (tick, handoff) = tokio::join!(peer.wf.tick(), async {
        tokio::time::timeout(std::time::Duration::from_secs(1), gate.arrived()).await.unwrap();
        let closing = h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR merged"}));
        tokio::pin!(closing);
        assert!(futures_util::FutureExt::now_or_never(closing.as_mut()).is_none());
        assert!(!peer.store.link_get(WORKER).unwrap().unwrap().closed);
        gate.release();
        closing.await
    });
    tick.unwrap();
    assert_eq!(handoff["delivery"], "sent");
    assert_eq!(h.sent().len(), 2);
    assert!(h.sent()[0]["message"].as_str().unwrap().contains("idle worker"));
    assert!(h.last_message().contains("PR merged"));
}

#[tokio::test(start_paused = true)]
async fn a_handoff_retires_an_escalation_moved_by_adoption() {
    let h = H::new();
    link_ticket_worker(&h).await;
    queue_escalation(&h);
    let handoff = handoff_during_adoption(&h, BOSS).await;
    assert_handoff_to_heir(&h, &handoff);
    assert!(!h.last_message().contains("idle worker"));
}

const PEER_SEEDS: u64 = 64;
const PEER_PAIRS: usize = 8;
const W2: &str = "mcp:worker2";

struct Mix(u64);

impl Mix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn pick(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[derive(Clone, Copy, Debug)]
enum Serve {
    Tick,
    Reconcile,
}

#[derive(Clone, Copy, Debug)]
enum Stdio {
    Open(&'static str, &'static str),
    Clear(&'static str),
    Note(&'static str),
    Event(&'static str),
    Reply(&'static str),
}

async fn two_workers(h: &H) {
    let mut th = inspan::fake::thread(W2, "idle", T0);
    th["link"] = json!("https://t3/mcp:worker2");
    h.fake.put(th);
    link_ticket_worker(h).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 2/2"})).await;
    h.wf(W2, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;
}

async fn serve(h: &H, op: Serve) {
    match op {
        Serve::Tick => drop(h.app.wf.tick().await.unwrap()),
        Serve::Reconcile => drop(h.app.wf.reconcile_ran().await.unwrap()),
    }
}

async fn call(peer: &inspan::app::App, me: &'static str, method: &'static str, args: Value) -> Value {
    peer.wf.dispatch(method, Some(me), args).await.unwrap_or_else(|e| panic!("{method} as {me}: {e:#}"))
}

async fn stdio(peer: &inspan::app::App, op: Stdio) -> Option<String> {
    let call = |me, method, args| call(peer, me, method, args);
    match op {
        Stdio::Open(w, gate) => drop(call(w, "gate", json!({"open": gate})).await),
        Stdio::Clear(w) => drop(call(w, "gate", json!({"clear": true})).await),
        Stdio::Note(w) => {
            return call(w, "send", json!({"kind": "note", "body": format!("note from {w}")})).await["handle"]
                .as_str()
                .map(String::from);
        }
        Stdio::Event(w) => {
            return call(w, "send", json!({"kind": "event", "body": format!("event from {w}")})).await["handle"]
                .as_str()
                .map(String::from);
        }
        Stdio::Reply(w) => drop(call(TICKET, "reply", json!({"to": w, "body": "carry on"})).await),
    }
    None
}

#[tokio::test(start_paused = true)]
async fn serve_and_stdio_sharing_a_store_lose_no_gate_note_or_wake() {
    let workers = [WORKER, W2];
    let mut merged = 0;
    for seed in 0..PEER_SEEDS {
        let h = H::new();
        two_workers(&h).await;
        let peer = h.peer();
        h.fake.set_jitter(Some(seed));
        let mut rng = Mix(seed);
        let mut gates: std::collections::BTreeMap<&str, Option<&str>> = workers.iter().map(|w| (*w, None)).collect();
        let mut notes = Vec::new();
        let mut events = Vec::new();
        let mut trace = Vec::new();
        for pair in 0..PEER_PAIRS {
            h.clock.set(&at(pair as i64 + 1));
            let a = if rng.pick(2) == 0 { Serve::Tick } else { Serve::Reconcile };
            let w = workers[rng.pick(2)];
            let b = match rng.pick(5) {
                0 => Stdio::Open(w, ["review", "deploy"][rng.pick(2)]),
                1 => Stdio::Clear(w),
                2 => Stdio::Note(w),
                3 => Stdio::Event(w),
                _ => Stdio::Reply(w),
            };
            trace.push(format!("{a:?} | {b:?}"));
            let ((), handle) = tokio::join!(serve(&h, a), stdio(&peer, b));
            match b {
                Stdio::Open(w, g) => drop(gates.insert(w, Some(g))),
                Stdio::Clear(w) => drop(gates.insert(w, None)),
                Stdio::Note(w) => notes.extend(handle.map(|h| (w, h))),
                Stdio::Event(_) => events.extend(handle),
                Stdio::Reply(_) => {}
            }
        }
        h.fake.set_jitter(None);
        h.clock.set(&at(60));
        h.wf(WORKER, "send", json!({"kind": "event", "body": "flush the digest"})).await;
        h.app.wf.tick().await.unwrap();
        let what = format!("seed {seed}: {trace:#?}");
        for w in workers {
            let ln = h.app.store.link_get(w).unwrap().unwrap();
            assert_eq!(ln.gate.as_deref(), gates[w], "{w}'s gate under {what}");
            assert!(!ln.closed, "{w} closed under {what}");
        }
        let sent = h.sent();
        let to_ticket: Vec<&str> =
            sent.iter().filter(|s| s["threadId"] == TICKET).filter_map(|s| s["message"].as_str()).collect();
        let shown = |handle: &str| {
            to_ticket.iter().any(|m| {
                ["]", " "].iter().any(|end| m.contains(&format!("msg={handle}{end}")))
                    || m.contains(&format!("[{handle}]"))
            })
        };
        for handle in &events {
            assert!(shown(handle), "event {handle} never reached the ticket under {what}\nsent: {to_ticket:#?}");
        }
        for (i, (w, handle)) in notes.iter().enumerate() {
            let folded = notes[i..].iter().filter(|(x, _)| x == w).any(|(_, later)| shown(later));
            assert!(folded, "note {handle} from {w} never reached the ticket's digest under {what}");
        }
        for w in workers {
            let unread = h.app.store.link_get(w).unwrap().unwrap().unread;
            assert!(unread.is_empty(), "{w} kept unread notes {unread:?} under {what}");
        }
        assert!(h.app.store.outbox_all().unwrap().is_empty(), "wakes left queued under {what}");
        merged += h.app.wf.reach().count(inspan::reach::ReachPoint::LinkSaveMerged)
            + peer.wf.reach().count(inspan::reach::ReachPoint::LinkSaveMerged);
    }
    assert!(merged > 0, "no seed raced a link save across the two processes");
}

#[tokio::test(start_paused = true)]
async fn a_peer_close_prevents_a_stale_board_escalation() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let peer = h.peer();
    let mut ticket = peer.store.link_get(TICKET).unwrap().unwrap();
    ticket.nudges = ticket.params.miss;
    peer.store.link_save(&ticket).unwrap();
    h.fake.update(TICKET, json!({"status": "failed", "latestRunId": "run:failed", "updatedAt": T0}));
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(TICKET).call(2).gate(&gate));
    let (actions, ()) = tokio::join!(h.tick(1), async {
        tokio::time::timeout(std::time::Duration::from_secs(1), gate.arrived()).await.unwrap();
        call(&peer, TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
        gate.release();
    });
    assert!(actions.is_empty(), "{actions:?}");
    assert!(h.app.wf.cards().unwrap().is_empty());
    let ticket = peer.store.link_get(TICKET).unwrap().unwrap();
    assert!(ticket.closed && !ticket.escalated && ticket.escalation.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_peer_snooze_during_the_limit_check_prevents_a_board_escalation() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(TICKET, "send", json!({"kind": "report", "body": "Waiting for telemetry"})).await;
    let card = h.app.wf.cards().unwrap().remove(0);
    let peer = h.peer();
    let mut ticket = peer.store.link_get(TICKET).unwrap().unwrap();
    ticket.nudges = ticket.params.miss;
    peer.store.link_save(&ticket).unwrap();
    h.fake.update(TICKET, json!({"status": "failed", "latestRunId": "run:failed", "updatedAt": T0}));
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(TICKET).call(2).gate(&gate));
    let (actions, ()) = tokio::join!(h.tick(1), async {
        tokio::time::timeout(std::time::Duration::from_secs(1), gate.arrived()).await.unwrap();
        peer.wf.snooze_at(&card.id, &at(10), None, &Default::default()).await.unwrap();
        gate.release();
    });
    assert!(actions.is_empty(), "{actions:?}");
    assert_eq!(h.app.wf.cards().unwrap().len(), 1);
    assert!(peer.store.msgs_recent(&["escalate"], &[BOARD.into()], 1).unwrap().is_empty());
    let ticket = peer.store.link_get(TICKET).unwrap().unwrap();
    assert!(!ticket.escalated && ticket.escalation.is_none());
    assert!(h.tick(9).await.is_empty());
    assert!(h.tick(10).await.contains(&"escalate widgets#41 to board".to_string()));
    assert_eq!(h.app.wf.cards().unwrap().iter().filter(|c| c.kind == "escalate").count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_peer_flush_holds_the_next_wake_when_dispatch_starts_a_turn() {
    let h = H::new();
    link_ticket_worker(&h).await;
    h.app.store.meta_set(LAST_PASS, T0).unwrap();
    h.fake.run_on_send(TICKET, 5);
    let peer = h.peer();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").target(TICKET).call(1).gate(&gate));
    let (first, second) = tokio::join!(h.wf(WORKER, "send", json!({"kind":"event","body":"one"})), async {
        tokio::time::timeout(std::time::Duration::from_secs(1), gate.arrived()).await.unwrap();
        let second = call(&peer, WORKER, "send", json!({"kind":"event","body":"two"}));
        tokio::pin!(second);
        assert!(futures_util::FutureExt::now_or_never(second.as_mut()).is_none());
        assert_eq!(peer.store.outbox_all().unwrap().len(), 2);
        gate.release();
        second.await
    });
    assert_eq!(first["delivery"], "sent");
    assert_eq!(second["delivery"], "queued");
    assert_eq!(h.sent().len(), 1);
    assert_eq!(peer.store.outbox_all().unwrap()[0].handle, second["handle"]);
    h.tick(6).await;
    assert_eq!(h.sent().len(), 2);
    assert!(h.last_message().contains("two"));
    assert!(peer.store.outbox_all().unwrap().is_empty());
}
