use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use inspan::board::BOARD;
use inspan::board_sense::SenseMetrics;
use inspan::config::Config;
use inspan::fake::{github_issue, project, thread};
use inspan::typesafe::Client;
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::board::{Srv, start};
use crate::common::{H, T0, WORKER, result};
use crate::typesafe::{Mock, Reply, enabled, ok, status};

const REPO: &str = "acme/widgets";
const CRASH: &str = "Import fails on empty files";
const ASK: &str = "Send me the export file from the billing page";
const TITLE: &str = "Show van positions on the parcel map";
const LONG: &str = "Epic: Track carrier outages and reroute parcels before the holiday rush";

fn sure(body: &Value) -> Reply {
    let (question, asked) = body["questions"].as_object().unwrap().iter().next().unwrap();
    let choice = match question.as_str() {
        "report" => "broken",
        "ask" => "provide",
        _ => "c1",
    };
    picked(body, question, asked, choice)
}

fn unsure(body: &Value) -> Reply {
    let (question, asked) = body["questions"].as_object().unwrap().iter().next().unwrap();
    picked(body, question, asked, "unclear")
}

fn picked(body: &Value, question: &str, asked: &Value, choice: &str) -> Reply {
    let keys: Vec<&String> = asked["criteria"].as_object().unwrap().keys().collect();
    let rest = 0.1 / (keys.len() - 1) as f64;
    let probabilities: BTreeMap<&String, f64> =
        keys.into_iter().map(|k| (k, if k == choice { 0.9 } else { rest })).collect();
    let answer = json!({ "type": "choice", "choice": choice, "confidence": 0.9, "probabilities": probabilities });
    let usage = json!({ "input_tokens": 40, "output_tokens": 4 });
    Reply::Json(200, json!({ "model": body["model"], "answers": { question: answer }, "usage": usage }), Vec::new())
}

fn glance() -> Value {
    json!({ "decisions": { "glance": true } })
}

struct Board {
    s: Srv,
    mock: Arc<Mock>,
    client: Arc<Client>,
    typesafe: Value,
    _keys: tempfile::TempDir,
}

impl Board {
    async fn new(config: Value, replies: Vec<Reply>) -> Board {
        Board::scanning(config, replies, Duration::from_secs(3600)).await
    }

    async fn scanning(config: Value, replies: Vec<Reply>, every: Duration) -> Board {
        let keys = tempfile::tempdir().unwrap();
        let typesafe = json!(enabled(keys.path()));
        let file = with_typesafe(&typesafe, config);
        let h = H::build(Vec::new(), Config::from_value(file.clone()).unwrap());
        h.github.add_repo(REPO);
        std::fs::write(h.dir.path().join("inspan-config.json"), file.to_string()).unwrap();
        let (mock, base) = crate::typesafe::start(replies).await;
        let client = h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
        h.app.wf.set_sense_scan_every(Some(every));
        let s = start(h).await;
        s.get("/api/state").await;
        Board { s, mock, client, typesafe, _keys: keys }
    }

    fn h(&self) -> &H {
        &self.s.h
    }

    fn write(&self, config: Value) {
        let file = with_typesafe(&self.typesafe, config);
        std::fs::write(self.h().dir.path().join("inspan-config.json"), file.to_string()).unwrap();
    }

    async fn reload(&self, config: Value) {
        self.write(config);
        self.h().app.wf.reload_config().await.unwrap();
    }

    async fn report(&self, number: u64, title: &str) {
        let args = json!({ "url": format!("https://github.com/{REPO}/issues/{number}"), "title": title });
        result(&self.h().exec_as(WORKER, &format!("async () => wf.issue({args})")).await);
    }

    async fn ticket(&self, who: &str, label: &str, title: &str) {
        let mut live = thread(who, "idle", T0);
        live["title"] = json!(title);
        self.h().fake.put(live);
        self.h().wf(who, "join", json!({ "parent": BOARD, "label": label, "role": "ticket" })).await;
    }

    async fn ask(&self, who: &str, args: Value) {
        self.h().wf(who, "send", args).await;
    }

    async fn dismiss_report(&self, id: &str) {
        self.h().app.wf.dismiss_new_issue(id).await.unwrap();
    }

    async fn state(&self) -> Value {
        self.s.get("/api/state").await
    }

    async fn idle(&self) {
        tokio::time::timeout(Duration::from_secs(20), self.h().app.wf.sense_idle()).await.unwrap();
    }

    async fn settled(&self) -> Value {
        self.h().app.wf.scan_sense();
        self.idle().await;
        self.state().await
    }

    async fn until_requests(&self, n: usize) {
        for _ in 0..500 {
            if self.mock.requests() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the model saw {} requests, not {n}", self.mock.requests());
    }

    fn metrics(&self) -> SenseMetrics {
        self.h().app.wf.sense_metrics()
    }

    fn sent(&self) -> BTreeSet<(String, String)> {
        let bodies = self.mock.bodies();
        let sent: BTreeSet<_> = bodies
            .iter()
            .map(|b| {
                let questions = b["questions"].as_object().unwrap();
                assert_eq!(questions.len(), 1, "{b}");
                (questions.keys().next().unwrap().clone(), b["state"].as_str().unwrap().to_string())
            })
            .collect();
        assert_eq!(sent.len(), bodies.len(), "no item is sent twice: {bodies:?}");
        sent
    }

    async fn seed(&self) {
        self.report(41, CRASH).await;
        self.ticket("t1", "widgets#12", TITLE).await;
        self.ask("t1", json!({ "kind": "blocker", "ask": ASK, "body": "the run needs it" })).await;
    }
}

fn with_typesafe(typesafe: &Value, mut config: Value) -> Value {
    let mut merged = typesafe.clone();
    if let Some(over) = config["typesafe"].as_object() {
        merged.as_object_mut().unwrap().extend(over.clone());
    }
    config["typesafe"] = merged;
    config
}

fn pairs(list: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    list.iter().map(|(q, t)| (q.to_string(), t.to_string())).collect()
}

fn card_id(state: &Value) -> String {
    state["cards"][0]["id"].as_str().unwrap_or_else(|| panic!("{state}")).to_string()
}

#[tokio::test]
async fn off_in_any_way_sends_nothing_and_leaves_no_field() {
    for config in [
        json!({}),
        json!({ "decisions": { "activity": false, "glance": false } }),
        json!({ "decisions": { "provider": "off", "glance": true } }),
        json!({ "decisions": { "provider": "typesafe", "glance": true }, "typesafe": { "enabled": false } }),
        json!({ "decisions": { "provider": "unridden", "glance": true } }),
        json!({ "decisions": { "provider": "unridden", "glance": true }, "typesafe": { "enabled": false } }),
    ] {
        let b = Board::new(config.clone(), vec![Reply::To(sure)]).await;
        b.seed().await;
        let state = b.settled().await;
        assert_eq!((b.mock.requests(), b.client.asked()), (0, 0), "{config}");
        assert_eq!(b.metrics(), SenseMetrics::default(), "{config}");
        assert!(state.get("sense").is_none(), "{config}: {state}");
    }
}

#[tokio::test]
async fn activity_labels_and_glance_judgments_are_separate_opt_ins() {
    let b = Board::new(json!({ "decisions": { "activity": true } }), vec![Reply::Stall]).await;
    b.report(41, CRASH).await;
    let state = b.settled().await;
    assert_eq!(b.mock.requests(), 0, "activity alone judges nothing");
    assert!(state.get("sense").is_none());

    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.ticket("t1", "widgets#12", "Van map").await;
    b.ask("t1", json!({ "kind": "note", "body": "Reviewing the new parser" })).await;
    b.h().wf("t1", "gate", json!({ "open": "waiting for the legal team to approve the license" })).await;
    b.h().app.wf.scan_waits();
    b.settled().await;
    assert_eq!(b.mock.requests(), 0, "glance alone labels no note or wait: {:?}", b.mock.bodies());
}

#[tokio::test]
async fn only_a_scan_asks_and_each_item_is_asked_once() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.seed().await;
    for _ in 0..4 {
        assert!(b.state().await.get("sense").is_none());
        b.h().app.wf.snapshot().unwrap();
    }
    b.h().app.wf.tick().await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(b.mock.requests(), 0, "building the board state sends nothing");

    let state = b.settled().await;
    assert_eq!(
        state["sense"],
        json!({
            "provider": "typesafe",
            "reports": { "n1": "broken" },
            "asks": { card_id(&state): "provide" },
            "names": { TITLE: "Show van positions" },
        }),
        "{state}"
    );
    for _ in 0..3 {
        b.settled().await;
    }
    assert_eq!(b.mock.requests(), 3, "one request per item across scans and refreshes");
    let metrics = b.metrics();
    assert_eq!((metrics.calls, metrics.answered), (3, 3));
}

#[tokio::test]
async fn the_board_server_scans_on_its_own() {
    let b = Board::scanning(glance(), vec![Reply::To(sure)], Duration::from_millis(50)).await;
    b.report(41, CRASH).await;
    b.until_requests(1).await;
    b.idle().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(b.state().await["sense"]["reports"], json!({ "n1": "broken" }));
    assert_eq!(b.mock.requests(), 1);
}

#[tokio::test]
async fn a_request_holds_one_items_words_and_nothing_else_from_the_board() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.seed().await;
    b.report(42, LONG).await;
    b.settled().await;
    assert_eq!(
        b.sent(),
        pairs(&[("report", CRASH), ("report", LONG), ("ask", ASK), ("name", TITLE), ("name", LONG)]),
        "a title of {} characters is short enough to show whole",
        CRASH.len()
    );
    let known = [CRASH, LONG, ASK, TITLE, "the run needs it", "widgets", "acme", "n1", "n2", "t1", WORKER];
    for body in b.mock.bodies() {
        let own = body["state"].as_str().unwrap();
        for other in known.iter().filter(|k| !own.contains(**k)) {
            let quoted = format!("\"{other}\"");
            assert!(!body.to_string().contains(&quoted), "{other}: {body}");
            assert!(other.len() < 5 || !body.to_string().contains(other), "{other}: {body}");
        }
        if let Some(name) = body["questions"].get("name") {
            for (key, phrase) in name["criteria"].as_object().unwrap().iter().filter(|(k, _)| *k != "unclear") {
                assert!(key.starts_with('c') && own.contains(phrase.as_str().unwrap()), "{key}: {phrase}");
            }
        }
    }
}

#[tokio::test]
async fn cards_whose_structure_says_what_they_want_are_not_asked_about() {
    let flow = json!({ "repos": [REPO], "optIn": { "label": "flow" }, "maxTickets": 5, "launch": "ask" });
    let b = Board::new(json!({ "decisions": { "glance": true }, "flow": flow }), vec![Reply::To(sure)]).await;
    b.h().fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    b.h().remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    b.h().github.set_issue(REPO, github_issue(1, "Van map", &["flow"], "2026-10-01T09:00:00Z"));
    result(&b.h().exec("async () => wf.flow.next()").await);
    b.ticket("t1", "widgets#12", "Van list").await;
    b.ask(
        "t1",
        json!({ "kind": "blocker", "ask": "Ship it or hold?", "options": ["ship", "hold"], "body": "legal replied" }),
    )
    .await;
    b.ticket("t2", "widgets#13", "Van types").await;
    let body = "**ACTION NEEDED:** look at https://github.com/acme/widgets/pull/81 and merge it when you like";
    b.ask("t2", json!({ "kind": "gate", "gate": "merge", "options": [], "body": body })).await;
    let approval = json!({ "kind": "process", "action": "Run the smoke test early", "target": "staging", "reason": "The window ends first." });
    result(&b.h().exec_as(WORKER, &format!("async () => wf.exception({approval})")).await);

    let state = b.settled().await;
    let cards = state["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 4, "{cards:?}");
    assert!(cards.iter().any(|c| c["flow"].is_object()), "{cards:?}");
    assert!(cards.iter().any(|c| c["exception"].is_object()), "{cards:?}");
    assert!(cards.iter().any(|c| c["kind"] == "gate" && c["options"] == json!([])), "{cards:?}");
    assert_eq!(b.mock.requests(), 0, "{:?}", b.mock.bodies());
    assert!(state.get("sense").is_none());
}

#[tokio::test]
async fn an_unsure_answer_is_kept_as_no_answer() {
    let b = Board::new(glance(), vec![Reply::To(unsure)]).await;
    b.seed().await;
    let state = b.settled().await;
    b.settled().await;
    assert_eq!(b.mock.requests(), 3);
    assert!(state.get("sense").is_none(), "{state}");
    let metrics = b.metrics();
    assert_eq!((metrics.calls, metrics.unsure, metrics.answered), (3, 3, 0));
}

#[tokio::test]
async fn a_failed_request_is_not_retried_until_the_settings_change() {
    for (reply, timeouts, errors) in [
        (Reply::Stall, 1, 0),
        (status(500, json!({})), 0, 1),
        (status(401, json!({})), 0, 1),
        (Reply::Json(429, json!({}), vec![("retry-after", "0".into())]), 0, 1),
        (Reply::Json(529, json!({}), vec![("retry-after", "0".into())]), 0, 1),
        (ok(json!({ "report": { "type": "noul", "noul": 0.9 } })), 0, 1),
    ] {
        let b = Board::new(glance(), vec![reply]).await;
        b.h().app.wf.set_activity_deadline(Some(Duration::from_millis(400)));
        b.report(41, "Import crashes").await;
        for _ in 0..3 {
            assert!(b.settled().await.get("sense").is_none());
        }
        let metrics = b.metrics();
        assert_eq!((metrics.calls, metrics.timeouts, metrics.errors), (1, timeouts, errors));
        b.dismiss_report("n1").await;
        b.settled().await;
        b.h().app.wf.restore_new_issue("n1").await.unwrap();
        b.settled().await;
        assert_eq!(b.mock.requests(), 1, "its words coming back is no reason to ask again");

        b.reload(json!({ "decisions": { "glance": true }, "typesafe": { "model": "jev-1.17.0" } })).await;
        b.settled().await;
        assert_eq!(b.mock.requests(), 2, "new settings ask again");
    }
}

#[tokio::test]
async fn new_settings_drop_the_answers_and_ask_again() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.report(41, "Import crashes").await;
    assert_eq!(b.settled().await["sense"]["reports"], json!({ "n1": "broken" }));

    b.reload(json!({ "decisions": { "glance": true, "activity": true } })).await;
    assert_eq!(b.settled().await["sense"]["reports"], json!({ "n1": "broken" }));
    assert_eq!(b.mock.requests(), 1, "a setting of another feature asks nothing again");

    b.reload(json!({ "decisions": { "glance": true }, "typesafe": { "model": "jev-1.17.0" } })).await;
    assert!(b.state().await.get("sense").is_none(), "an answer from the old model is gone at once");
    assert_eq!(b.settled().await["sense"]["reports"], json!({ "n1": "broken" }));
    assert_eq!(b.mock.requests(), 2);
    assert_eq!(b.mock.seen_model(1), "jev-1.17.0");

    b.reload(json!({ "decisions": { "glance": false } })).await;
    assert!(b.settled().await.get("sense").is_none());
    assert_eq!(b.mock.requests(), 2);
}

#[tokio::test]
async fn the_saved_settings_are_checked_again_before_each_send() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.report(41, "Import crashes").await;
    b.write(json!({ "decisions": { "glance": false } }));
    let state = b.settled().await;
    assert_eq!(b.mock.requests(), 0, "the file already says off, though this server has not read it yet");
    assert!(state.get("sense").is_none());

    b.write(glance());
    assert_eq!(b.settled().await["sense"]["reports"], json!({ "n1": "broken" }), "nothing was spent");
}

#[tokio::test]
async fn an_answer_that_arrives_after_the_switch_went_off_is_dropped() {
    let release = Arc::new(Notify::new());
    let b = Board::new(glance(), vec![Reply::After(release.clone(), Box::new(Reply::To(sure)))]).await;
    b.report(41, "Import crashes").await;
    b.h().app.wf.scan_sense();
    b.until_requests(1).await;
    b.reload(json!({ "decisions": { "glance": false } })).await;
    release.notify_one();
    b.idle().await;
    assert!(b.state().await.get("sense").is_none());
    let metrics = b.metrics();
    assert_eq!((metrics.answered, metrics.dropped), (0, 1));
}

#[tokio::test]
async fn changed_or_vanished_words_drop_their_answer() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.report(41, "Import crashes").await;
    b.ticket("t1", "widgets#12", TITLE).await;
    let sense = b.settled().await["sense"].clone();
    assert_eq!((sense["reports"].as_object().unwrap().len(), sense["names"].as_object().unwrap().len()), (1, 1));

    b.dismiss_report("n1").await;
    let mut live = thread("t1", "idle", T0);
    live["title"] = json!(LONG);
    b.h().fake.put(live);
    b.h().app.wf.tick().await.unwrap();
    let state = b.settled().await;
    assert_eq!(state["sense"]["reports"], json!({}), "{state}");
    assert_eq!(state["sense"]["names"], json!({ LONG: "Track carrier outages" }), "{state}");
}

#[tokio::test]
async fn a_late_answer_for_words_no_longer_on_the_board_is_dropped() {
    let release = Arc::new(Notify::new());
    let late = Reply::After(release.clone(), Box::new(Reply::To(sure)));
    let b = Board::new(glance(), vec![late, Reply::To(sure)]).await;
    b.report(41, "Import crashes").await;
    b.h().app.wf.scan_sense();
    b.until_requests(1).await;
    b.dismiss_report("n1").await;
    release.notify_one();
    b.idle().await;
    assert_eq!((b.metrics().answered, b.metrics().dropped), (0, 1));
    assert!(b.state().await.get("sense").is_none());
}

#[tokio::test]
async fn at_most_four_hosted_requests_run_at_once() {
    let release = Arc::new(Notify::new());
    let held = Reply::After(release.clone(), Box::new(Reply::To(sure)));
    let b = Board::new(glance(), vec![held]).await;
    for n in 1..=9 {
        b.report(40 + n, &format!("Import {n} crashes")).await;
    }
    b.h().app.wf.scan_sense();
    b.until_requests(4).await;
    for done in 0..5 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(b.mock.requests(), 4 + done, "a request starts only when one of the four ends");
        release.notify_one();
        b.until_requests(5 + done).await;
    }
    for _ in 0..4 {
        release.notify_one();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    b.idle().await;
    assert_eq!(b.state().await["sense"]["reports"].as_object().unwrap().len(), 9);
}

#[tokio::test]
async fn words_that_redaction_would_change_are_never_sent() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    for (n, title) in [
        "Rotate ghp_abcdefghijklmnopqrstuvwxyz0123456789 on the release runner",
        "Log in with password: hunter2 on the parcel board",
        "Open https://parcels.example.com/reset?token=abc123 and confirm the reset",
    ]
    .into_iter()
    .enumerate()
    {
        b.report(50 + n as u64, title).await;
    }
    let state = b.settled().await;
    b.settled().await;
    assert_eq!(b.mock.requests(), 0, "{:?}", b.mock.bodies());
    assert!(state.get("sense").is_none());
}

#[tokio::test]
async fn judgments_change_nothing_else_on_the_board() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.seed().await;
    b.ticket("t2", "widgets#13", LONG).await;
    b.h().wf("t2", "gate", json!({ "open": "review" })).await;
    b.h().app.wf.tick().await.unwrap();
    let mut before = b.h().app.wf.snapshot().unwrap();
    let (delivered, wakes) = (b.h().sent().len(), b.h().fake.calls().len());
    b.settled().await;
    let mut after = b.h().app.wf.snapshot().unwrap();
    assert!(before.as_object_mut().unwrap().remove("sense").is_none());
    assert_eq!(after.as_object_mut().unwrap().remove("sense").unwrap()["names"].as_object().unwrap().len(), 2);
    for (key, value) in before.as_object().unwrap() {
        if key != "rev" {
            assert_eq!(value, &after[key], "{key}");
        }
    }
    assert_eq!(before.as_object().unwrap().len(), after.as_object().unwrap().len());
    assert_eq!((b.h().sent().len(), b.h().fake.calls().len()), (delivered, wakes), "nothing is sent to any thread");
}

#[tokio::test]
async fn an_answer_pushes_the_board_to_open_pages() {
    let b = Board::new(glance(), vec![Reply::To(sure)]).await;
    b.report(41, "Import crashes").await;
    let mut pushes = b.h().app.wf.subscribe();
    let before = b.h().app.wf.revision();
    b.h().app.wf.scan_sense();
    tokio::time::timeout(Duration::from_secs(10), pushes.recv()).await.unwrap().unwrap();
    assert!(b.h().app.wf.revision() > before);
    assert_eq!(b.state().await["sense"]["reports"], json!({ "n1": "broken" }));

    b.idle().await;
    while pushes.try_recv().is_ok() {}
    b.settled().await;
    assert!(pushes.try_recv().is_err(), "a scan that learns nothing pushes nothing");
}

#[tokio::test]
async fn flow_titles_are_named_once_a_page_has_read_the_flow_view() {
    let flow = json!({ "repos": [REPO], "optIn": { "label": "flow" }, "maxTickets": 1, "launch": "ask" });
    let b = Board::new(json!({ "decisions": { "glance": true }, "flow": flow }), vec![Reply::To(sure)]).await;
    let add = |n: u64, title: &str| {
        b.h().github.set_issue(REPO, github_issue(n, title, &["flow"], "2026-10-01T09:00:00Z"));
    };
    add(1, LONG);
    add(2, "Read carrier status pages, then store each outage");
    add(3, "Reroute parcels around an outage, by depot");
    b.h().github.set_parent(REPO, 2, (REPO, 1));
    b.h().github.set_parent(REPO, 3, (REPO, 1));
    b.h().github.set_blockers(REPO, 3, &[(REPO, 2)]);
    b.settled().await;
    assert_eq!(b.mock.requests(), 0, "a scan reads nothing from GitHub");

    let view = b.s.get("/api/flow").await;
    assert_eq!(b.mock.requests(), 0, "reading the flow view sends nothing");
    assert_eq!(view["initiatives"][0]["name"], LONG, "{view}");
    let state = b.settled().await;
    assert_eq!(
        b.sent(),
        pairs(&[("name", LONG), ("name", "Read carrier status pages, then store each outage")]),
        "the initiative and the blocker, not the blocked issue"
    );
    assert_eq!(state["sense"]["names"][LONG], "Track carrier outages", "{state}");
}
