use inspan::config::Config;
use inspan::decide::{DecisionProvider, DecisionsConfig};
use inspan::typesafe::Client;
use serde_json::{Value, json};

use crate::common::H;
use crate::typesafe::{Logs, Mock, Reply, enabled, start, status};

const QUESTION: &str = "What needs me?";

fn config(dir: &std::path::Path, ask: bool, provider: Option<DecisionProvider>) -> Config {
    Config {
        typesafe: enabled(dir),
        decisions: DecisionsConfig { provider, ask, ..DecisionsConfig::default() },
        ..Config::default()
    }
}

fn choice(choice: &str, p: f64, all: &[&str]) -> Value {
    let probabilities: serde_json::Map<String, Value> =
        all.iter().map(|k| ((*k).to_string(), json!(if *k == choice { p } else { (1.0 - p) / 3.0 }))).collect();
    json!({ "type": "choice", "choice": choice, "confidence": p, "probabilities": probabilities })
}

pub(crate) fn classified(intent: &str, scope: &str, p: f64) -> Reply {
    let intents = ["needs_me", "failing_checks", "capacity", "other"];
    let scopes = ["board", "named", "other"];
    Reply::Json(
        200,
        json!({
            "model": "jev-1.16.0",
            "answers": { "intent": choice(intent, p, &intents), "scope": choice(scope, 0.95, &scopes) },
            "usage": { "input_tokens": 80, "output_tokens": 6 }
        }),
        Vec::new(),
    )
}

async fn board(ask: bool, provider: Option<DecisionProvider>, replies: Vec<Reply>) -> (H, std::sync::Arc<Mock>) {
    let dir = tempfile::tempdir().unwrap();
    let h = H::build(Vec::new(), config(dir.path(), ask, provider));
    std::mem::forget(dir);
    let (mock, base) = start(replies).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    (h, mock)
}

async fn gate(h: &H, thread: &str, label: &str, body: &str) {
    h.wf(thread, "join", json!({"parent": "board", "label": label, "role": "ticket"})).await;
    h.wf(thread, "send", json!({"kind": "gate", "gate": "merge", "body": body})).await;
}

fn launches(h: &H) -> usize {
    h.fake.launched().len()
}

#[tokio::test]
async fn local_answers_are_off_by_default_even_with_typesafe_enabled() {
    let (h, mock) = board(false, None, vec![classified("needs_me", "board", 0.99)]).await;
    assert!(!h.app.wf.config().decisions.ask);
    assert_eq!(h.app.wf.config().decision_provider(), DecisionProvider::Typesafe);
    let a = h.app.wf.ask(QUESTION).await.unwrap();
    assert_eq!(a["status"], "running", "{a}");
    assert!(a.get("local").is_none(), "{a}");
    assert_eq!(launches(&h), 1, "the thread path runs as before");
    assert_eq!(mock.requests(), 0, "nothing goes to TypeSafe");
}

#[tokio::test]
async fn an_opted_in_ask_answers_what_needs_me_with_no_thread() {
    let (h, mock) = board(true, None, vec![classified("needs_me", "board", 0.97)]).await;
    gate(&h, "t1", "widgets#12", "**ACTION NEEDED:** reply \"merge\" to merge #81 at head d4db97c, here: https://github.com/acme/widgets/pull/81").await;
    let card = h.app.wf.cards().unwrap()[0].id.clone();
    let before = h.fake.calls();
    let sent = h.sent().len();

    let a = h.app.ask(QUESTION).await.unwrap();

    assert_eq!(a["id"], "q1", "{a}");
    assert_eq!(a["status"], "answered");
    assert_eq!(a["thread"], "");
    assert_eq!(a["link"], Value::Null);
    assert_eq!(a["local"], json!({ "intent": "needsMe", "provider": "typesafe" }));
    let want = format!(
        "1 decision waits on you:\n1. [[card:{card}]] widgets#12: reply \"merge\" to merge #81 at head d4db97c"
    );
    assert_eq!(a["answer"], want);
    assert_eq!(launches(&h), 0, "no T3 launch");
    assert_eq!(h.fake.calls(), before, "no T3 call of any kind");
    assert_eq!(h.sent().len(), sent, "no message to any thread");
    assert!(h.app.store.asks_open().unwrap().is_empty(), "nothing waits to be polled");
    let asks = h.app.wf.asks().unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!((&asks[0]["id"], &asks[0]["answer"]), (&json!("q1"), &json!(want)));

    let (_, body) = mock.first();
    assert_eq!(body["state"], QUESTION, "only the question goes as state");
    let questions = body["questions"].as_object().unwrap();
    assert_eq!(questions.keys().collect::<Vec<_>>(), ["intent", "scope"]);
    let sent_text = body.to_string();
    for private in ["widgets#12", card.as_str(), "d4db97c", "acme"] {
        assert!(!sent_text.contains(private), "the request carries board data {private}: {sent_text}");
    }

    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
    assert_eq!(h.fake.calls(), before, "no poll follows a local answer");
    assert_eq!(h.app.wf.settle_ask("q1").unwrap()["settled"], true, "it settles as usual");
    assert!(h.app.wf.asks().unwrap().is_empty());
}

#[tokio::test]
async fn capacity_answers_report_ticket_and_active_work_slots() {
    let (h, _mock) = board(true, None, vec![classified("capacity", "board", 0.95)]).await;
    gate(&h, "t1", "widgets#12", "decide it").await;
    let caps = h.app.wf.snapshot().unwrap()["capacity"].clone();
    let a = h.app.wf.ask("How much room do I have?").await.unwrap();
    let want =
        format!("Tickets: {} of {} slots free ({} open).", caps["slotsFree"], caps["slotsCap"], caps["slotsUsed"]);
    let answer = a["answer"].as_str().unwrap();
    assert!(answer.starts_with(&want), "{answer}");
    assert!(
        answer.contains(&format!("Active work: {} of {} slots free", caps["activeWorkFree"], caps["activeWorkCap"])),
        "{answer}"
    );
    assert_eq!(launches(&h), 0);
}

#[tokio::test]
async fn a_scoped_question_answers_only_its_repository() {
    let (h, _mock) = board(true, None, vec![classified("needs_me", "named", 0.95)]).await;
    h.fake.set_projects(vec![
        inspan::fake::project("p-widgets", "/src/widgets"),
        inspan::fake::project("p-gizmo", "/src/gizmo"),
    ]);
    h.remotes.set("/src/widgets", "https://github.com/acme/widgets.git");
    h.remotes.set("/src/gizmo", "https://github.com/acme/gizmo.git");
    for (thread, project) in [("t1", "p-widgets"), ("t2", "p-gizmo")] {
        h.fake.put(inspan::fake::thread(thread, "idle", &crate::common::at(0)));
        h.fake.update(thread, json!({"projectId": project}));
    }
    gate(&h, "t1", "widgets#12", "merge the widgets fix").await;
    gate(&h, "t2", "gizmo#3", "merge the gizmo fix").await;
    h.app.wf.board_tick().await.unwrap();
    let a = h.app.wf.ask("What needs me in gizmo?").await.unwrap();
    let answer = a["answer"].as_str().unwrap_or_default();
    assert!(answer.starts_with("1 decision waits on you in acme/gizmo:"), "{a}");
    assert!(answer.contains("gizmo#3: merge the gizmo fix") && !answer.contains("widgets"), "{answer}");
    assert_eq!(launches(&h), 0);
}

#[tokio::test]
async fn a_request_to_act_takes_the_thread_path_even_when_classified_as_a_read() {
    let (h, mock) = board(true, None, vec![classified("failing_checks", "board", 0.99)]).await;
    let a = h.app.wf.ask("show failing PRs and retry them").await.unwrap();
    assert_eq!(a["status"], "running", "{a}");
    assert!(a.get("local").is_none());
    assert_eq!(launches(&h), 1, "exactly one thread");
    assert_eq!(mock.requests(), 0, "an action word skips classification");
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    assert!(msg.contains("show failing PRs and retry them"), "{msg}");
}

#[tokio::test]
async fn failing_checks_come_from_the_forge_read_and_keep_their_own_age_when_a_read_fails() {
    use inspan::fake::{Failure, Rule, check_run, github_pr};
    const HEAD: &str = "1111111111111111111111111111111111111111";
    let replies = vec![classified("failing_checks", "board", 0.97), classified("failing_checks", "board", 0.97)];
    let (h, _mock) = board(true, None, replies).await;
    h.fake.put(inspan::fake::thread("mcp:solo", "idle", &crate::common::at(0)));
    let code = "async () => wf.issue({ url: 'https://github.com/acme/widgets/issues/41', title: 'Fix the grader' })";
    h.exec_as("mcp:solo", code).await;
    h.github.set_pr("acme/widgets", 7, github_pr(HEAD, "UNSTABLE", false));
    h.github.set_checks("acme/widgets", 7, json!([check_run("test", "FAILURE")]));
    h.wf("mcp:solo", "pr", json!({"event": "opened", "repo": "acme/widgets", "pr": 7, "head": HEAD})).await;
    h.clock.set(&crate::common::at(1));
    h.app.wf.board_tick().await.unwrap();
    h.app.wf.reconcile().await.unwrap();

    let fresh = h.app.wf.ask("Which PRs have failing checks?").await.unwrap();
    assert_eq!(
        fresh["answer"],
        "1 pull request has failing checks:\n1. [[pr:acme/widgets#7]]\n\
         This follows the board's check state, which can leave out optional checks.\n\
         Checks were last read less than a minute ago."
    );

    h.github.set_checks("acme/widgets", 7, json!([check_run("test", "SUCCESS")]));
    h.github.fault(Rule::on("reconcile.pr").pr("acme/widgets", 7).fail(Failure::refused("Resource not accessible")));
    h.clock.set(&crate::common::at(90));
    assert!(h.app.wf.reconcile().await.is_err(), "the forge read fails");

    let stale = h.app.wf.ask("Which PRs have failing checks?").await.unwrap();
    assert_eq!(
        stale["answer"],
        "1 pull request has failing checks:\n1. [[pr:acme/widgets#7]]\n\
         This follows the board's check state, which can leave out optional checks.\n\
         Checks were last read 1h 29m ago, so this may be out of date."
    );
    assert_eq!(launches(&h), 0);
}

#[tokio::test]
async fn checks_read_for_an_older_head_count_as_unknown_once_a_new_head_is_reported() {
    use inspan::fake::{check_run, github_pr};
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const NEXT: &str = "2222222222222222222222222222222222222222";
    let replies = vec![classified("failing_checks", "board", 0.97), classified("failing_checks", "board", 0.97)];
    let (h, _mock) = board(true, None, replies).await;
    h.fake.put(inspan::fake::thread("mcp:solo", "idle", &crate::common::at(0)));
    let code = "async () => wf.issue({ url: 'https://github.com/acme/widgets/issues/41', title: 'Fix the grader' })";
    h.exec_as("mcp:solo", code).await;
    h.github.set_pr("acme/widgets", 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_checks("acme/widgets", 7, json!([check_run("test", "SUCCESS")]));
    h.wf("mcp:solo", "pr", json!({"event": "opened", "repo": "acme/widgets", "pr": 7, "head": HEAD})).await;
    h.clock.set(&crate::common::at(1));
    h.app.wf.board_tick().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    let read = h.app.wf.ask("Which PRs have failing checks?").await.unwrap();
    assert!(read["answer"].as_str().unwrap().starts_with("No open pull request has failing checks."), "{read}");

    h.wf("mcp:solo", "pr", json!({"event": "updated", "repo": "acme/widgets", "pr": 7, "head": NEXT})).await;
    let moved = h.app.wf.ask("Which PRs have failing checks?").await.unwrap();

    assert_eq!(
        moved["answer"],
        "No failing checks were seen.\n\
         Check results are unknown for [[pr:acme/widgets#7]]: Inspan can't say whether it has failing checks.\n\
         This follows the board's check state, which can leave out optional checks."
    );
}

#[tokio::test]
async fn unsupported_uncertain_failed_or_unresolved_asks_fall_back_once() {
    let cases: Vec<(&str, Reply, usize)> = vec![
        ("Who opened the most PRs this week?", classified("other", "board", 0.99), 1),
        ("What needs me and what failed?", classified("other", "board", 0.9), 1),
        (QUESTION, classified("needs_me", "board", 0.55), 1),
        (QUESTION, classified("needs_me", "other", 0.95), 1),
        ("What needs me in sprockets?", classified("needs_me", "named", 0.95), 1),
        ("What needs me in sprockets?", classified("needs_me", "board", 0.95), 1),
        ("How much room is left in widgets?", classified("capacity", "named", 0.95), 1),
        (QUESTION, status(401, json!({ "detail": "bad key" })), 1),
        (QUESTION, status(400, json!({ "detail": "nope" })), 1),
        (
            "Which PRs have failing checks? Please start a fresh CI run on them.",
            classified("failing_checks", "board", 0.99),
            0,
        ),
        ("Show failing PRs and run them again", classified("failing_checks", "board", 0.99), 0),
        ("What needs me outside widgets?", classified("needs_me", "named", 0.95), 1),
        ("What needs me in widgets or sprockets?", classified("needs_me", "named", 0.95), 1),
        ("Which PRs have failing checks? Can you run them again?", classified("failing_checks", "board", 0.99), 0),
        ("Which PRs have failing checks? Open an issue.", classified("failing_checks", "board", 0.99), 0),
    ];
    for (question, reply, requests) in cases {
        let (h, mock) = board(true, None, vec![reply]).await;
        h.fake.set_projects(vec![inspan::fake::project("p-widgets", "/src/widgets")]);
        h.remotes.set("/src/widgets", "https://github.com/acme/widgets.git");
        let a = h.app.wf.ask(question).await.unwrap();
        assert_eq!(a["status"], "running", "{question}: {a}");
        assert!(a.get("local").is_none(), "{question}: {a}");
        assert_eq!(launches(&h), 1, "{question}: one thread");
        assert_eq!(mock.requests(), requests, "{question}: classified once, never retried");
    }
}

#[tokio::test]
async fn provider_off_or_typesafe_disabled_keeps_the_thread_path() {
    let (h, mock) = board(true, Some(DecisionProvider::Off), vec![classified("needs_me", "board", 0.99)]).await;
    h.app.wf.ask(QUESTION).await.unwrap();
    assert_eq!((launches(&h), mock.requests()), (1, 0));

    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path(), true, Some(DecisionProvider::Typesafe));
    cfg.typesafe.enabled = false;
    let h = H::build(Vec::new(), cfg);
    let (mock, base) = start(vec![classified("needs_me", "board", 0.99)]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    h.app.wf.ask(QUESTION).await.unwrap();
    assert_eq!((launches(&h), mock.requests()), (1, 0), "a disabled TypeSafe sends nothing");
}

#[tokio::test]
async fn the_log_never_holds_the_question() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    const SECRET: &str = "zebra-violet-quartz";
    let (h, _) =
        board(true, None, vec![classified("needs_me", "board", 0.97), classified("other", "board", 0.97)]).await;
    h.app.wf.ask(&format!("What needs me {SECRET}?")).await.unwrap();
    h.app.wf.ask(&format!("Tell me about {SECRET}")).await.unwrap();
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("answered from the board") && text.contains("taking the thread path"), "{text}");
    assert!(!text.contains(SECRET), "the log shows the question: {text}");
}
