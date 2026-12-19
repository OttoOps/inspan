use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use inspan::board::{BOARD, CardRef};
use inspan::config::Config;
use inspan::decide::DecisionsConfig;
use serde_json::{Map, Value, json};
use tokio::sync::Notify;

use crate::board::{Srv, join_board, start};
use crate::common::*;

pub(crate) const BOOTLOG: &str = "**ACTION NEEDED:** decide the bootlog check: reply \"a\" to keep it or \"b\" to \
drop it, here: https://github.com/acme/widgets/pull/7";
pub(crate) const GUARDS: &str = "Tell me what the bootlog check guards first";
const MERGE_GATE: &str = "PR #81 is green and reviewed.\n\
**ACTION NEEDED:** reply \"merge\" to merge #81, or reply \"hold\" to wait, here: https://github.com/o/widgets/pull/81";

#[derive(Clone)]
pub(crate) enum Step {
    Say(&'static str, Option<usize>),
    Weak(&'static str),
    Hold(&'static str),
    HoldFail(u16),
    Stall,
    Fail(u16),
}

pub(crate) struct Jev {
    script: Mutex<VecDeque<Step>>,
    oracle: Mutex<HashMap<String, &'static str>>,
    seen: Mutex<Vec<Value>>,
    pub(crate) started: Notify,
    pub(crate) release: Notify,
}

impl Jev {
    pub(crate) fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub(crate) fn state(&self, at: usize) -> Value {
        self.seen.lock().unwrap()[at]["state"].clone()
    }

    pub(crate) fn label(&self, reply: &str, kind: &'static str) {
        self.oracle.lock().unwrap().insert(reply.to_string(), kind);
    }
}

fn choice(criteria: &[String], pick: &str, confidence: f64) -> Value {
    let rest = (1.0 - confidence) / (criteria.len().saturating_sub(1).max(1)) as f64;
    let probabilities: Map<String, Value> =
        criteria.iter().map(|k| (k.clone(), json!(if k == pick { confidence } else { rest }))).collect();
    json!({ "type": "choice", "choice": pick, "confidence": confidence, "probabilities": probabilities })
}

fn verdict(request: &Value, kind: &str, option: Option<usize>, confidence: f64) -> Value {
    let mut answers = Map::new();
    for (name, q) in request["questions"].as_object().unwrap() {
        let criteria: Vec<String> = q["criteria"].as_object().unwrap().keys().cloned().collect();
        let pick = match name.as_str() {
            "reply" => kind.to_string(),
            _ => option.map_or("none".to_string(), |n| n.to_string()),
        };
        answers.insert(name.clone(), choice(&criteria, &pick, confidence));
    }
    json!({ "model": "jev-1.16.0", "answers": answers, "usage": { "input_tokens": 60, "output_tokens": 4 } })
}

async fn answer(State(jev): State<Arc<Jev>>, body: axum::body::Bytes) -> Response {
    let request: Value = serde_json::from_slice(&body).unwrap();
    jev.seen.lock().unwrap().push(request.clone());
    let labelled = request["state"]["reply"].as_str().and_then(|r| jev.oracle.lock().unwrap().get(r).copied());
    let step = match labelled {
        Some(kind) => Step::Say(kind, None),
        None => {
            let mut script = jev.script.lock().unwrap();
            if script.len() > 1 { script.pop_front() } else { script.front().cloned() }.unwrap_or(Step::Fail(500))
        }
    };
    let ok = |v: Value| (StatusCode::OK, [("content-type", "application/json")], v.to_string()).into_response();
    match step {
        Step::Say(kind, option) => ok(verdict(&request, kind, option, 0.9)),
        Step::Weak(kind) => ok(verdict(&request, kind, None, 0.4)),
        Step::Hold(kind) => {
            jev.started.notify_one();
            jev.release.notified().await;
            ok(verdict(&request, kind, None, 0.9))
        }
        Step::HoldFail(code) => {
            jev.started.notify_one();
            jev.release.notified().await;
            (StatusCode::from_u16(code).unwrap(), [("content-type", "application/json")], "{}").into_response()
        }
        Step::Stall => std::future::pending().await,
        Step::Fail(code) => {
            (StatusCode::from_u16(code).unwrap(), [("content-type", "application/json")], "{}").into_response()
        }
    }
}

pub(crate) async fn jev(script: Vec<Step>) -> (Arc<Jev>, String) {
    let jev = Arc::new(Jev {
        script: Mutex::new(script.into()),
        oracle: Mutex::default(),
        seen: Mutex::default(),
        started: Notify::new(),
        release: Notify::new(),
    });
    let app = Router::new().route("/v1/systemone", post(answer)).with_state(jev.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (jev, base)
}

pub(crate) fn replies_config(dir: &std::path::Path, replies: bool) -> Config {
    Config {
        typesafe: crate::typesafe::enabled(dir),
        decisions: DecisionsConfig { replies, ..DecisionsConfig::default() },
        ..Config::default()
    }
}

pub(crate) fn with_jev(h: &H, base: &str) {
    h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(base));
}

struct Board {
    s: Srv,
    jev: Arc<Jev>,
    _dir: tempfile::TempDir,
}

async fn board(replies: bool, script: Vec<Step>) -> Board {
    let dir = tempfile::tempdir().unwrap();
    let s = start(H::build(Vec::new(), replies_config(dir.path(), replies))).await;
    let (jev, base) = jev(script).await;
    with_jev(&s.h, &base);
    Board { s, jev, _dir: dir }
}

fn open_cards(h: &H) -> Vec<Value> {
    h.app.wf.cards().unwrap().into_iter().map(|c| serde_json::to_value(c).unwrap()).collect()
}

fn sent_to(h: &H, id: &str) -> Vec<String> {
    h.sent()
        .into_iter()
        .filter(|s| s["threadId"] == id)
        .map(|s| s["message"].as_str().unwrap_or_default().to_string())
        .collect()
}

async fn ticket_gate(h: &H, label: &str, body: &str) -> String {
    ticket_gate_named(h, label, "bootlog", body).await
}

async fn ticket_gate_named(h: &H, label: &str, gate: &str, body: &str) -> String {
    join_board(h, TICKET, label).await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": gate, "body": body})).await["card"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn worker_gate(h: &H) -> String {
    join_board(h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await["card"]
        .as_str()
        .unwrap()
        .to_string()
}

impl Board {
    async fn reply(&self, id: &str, body: Value) -> (u16, Value) {
        let r = self.s.post(&format!("/api/cards/{id}/answer"), body, Some(&self.s.csrf()), Some(&self.s.base)).await;
        let status = r.status().as_u16();
        (status, r.json().await.unwrap_or(Value::Null))
    }

    fn card(&self, id: &str) -> Option<Value> {
        open_cards(&self.s.h).into_iter().find(|c| c["id"] == id)
    }
}

#[tokio::test]
async fn off_by_default_the_board_keeps_its_own_rules_and_asks_no_model() {
    assert!(!Config::default().decisions.replies);
    let b = board(false, vec![Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;

    let (status, out) = b.reply(&id, json!({"text": GUARDS})).await;

    assert_eq!(status, 200, "{out}");
    assert_eq!(b.jev.requests(), 0, "a disabled check sends nothing");
    assert!(out.get("asked").is_none(), "{out}");
    assert!(b.card(&id).is_none(), "today an unpunctuated question closes the card");
    assert!(sent_to(&b.s.h, TICKET)[0].contains(&format!("The user says {}", json!(GUARDS))));
    assert_eq!(b.s.h.app.wf.reply_check_metrics().checks, 0);
}

#[tokio::test]
async fn a_typed_question_with_no_question_mark_leaves_the_gate_open_for_discussion() {
    let b = board(true, vec![Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;

    let (status, out) = b.reply(&id, json!({"text": GUARDS})).await;

    assert_eq!(status, 200, "{out}");
    assert_eq!(out["asked"], true, "{out}");
    let card = b.card(&id).expect("the card stays on Needs you");
    assert_eq!(card["asked"][0]["text"], GUARDS);
    assert_eq!(b.s.h.app.store.link_get(TICKET).unwrap().unwrap().gate.as_deref(), Some("bootlog"));
    let told = sent_to(&b.s.h, TICKET);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("in a typed reply that reads as a question"), "{}", told[0]);
    assert!(told[0].contains("wf.cardReply"), "{}", told[0]);
    assert!(!told[0].contains("The user says"), "{}", told[0]);
    assert_eq!(
        b.jev.state(0),
        json!({
            "ask": "decide the bootlog check: reply \"a\" to keep it or \"b\" to drop it, here: https://github.com/acme/widgets/pull/7",
            "options": ["a", "b"],
            "reply": GUARDS,
        }),
        "only the short ask, the shown options and the reply leave inspan"
    );
}

#[tokio::test]
async fn a_dictated_question_is_checked_like_a_typed_one() {
    let b = board(true, vec![Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let dictated = "um so tell me what the bootlog check guards first";

    let (_, out) = b.reply(&id, json!({"text": dictated})).await;

    assert_eq!(out["asked"], true, "{out}");
    assert!(b.card(&id).is_some());
    assert_eq!(b.jev.state(0)["reply"], dictated);
}

#[tokio::test]
async fn a_comment_is_discussed_without_settling_the_decision() {
    let b = board(true, vec![Step::Say("comment", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let comment = "I am not convinced the bootlog check earns its keep";

    let (_, out) = b.reply(&id, json!({"text": comment})).await;

    assert_eq!(out["asked"], true, "{out}");
    assert!(b.card(&id).is_some(), "a comment decides nothing");
    let told = sent_to(&b.s.h, TICKET);
    assert!(told[0].contains("comments without deciding"), "{}", told[0]);
    assert!(told[0].contains(&json!(comment).to_string()), "{}", told[0]);
}

#[tokio::test]
async fn a_conditional_decision_reaches_the_ticket_whole_and_presses_no_button() {
    let b = board(true, vec![Step::Say("decision", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let conditional = "keep it if the nightly passes, otherwise drop it and file a follow-up";

    let (status, out) = b.reply(&id, json!({"text": conditional})).await;

    assert_eq!(status, 200, "{out}");
    assert!(out.get("clarify").is_none(), "{out}");
    assert!(b.card(&id).is_none(), "a decision answers the card");
    let told = sent_to(&b.s.h, TICKET);
    assert!(told[0].contains(&format!("The user says {} about {id}", json!(conditional))), "{}", told[0]);
    assert!(!told[0].contains("The user says \"a\""), "the suggested button is never pressed: {}", told[0]);
}

#[tokio::test]
async fn a_decision_that_maps_to_a_button_waits_for_the_user_to_confirm() {
    let b = board(true, vec![Step::Say("decision", Some(1))]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;

    let (status, out) = b.reply(&id, json!({"text": "the first one then"})).await;

    assert_eq!(status, 200, "{out}");
    assert_eq!(out["clarify"]["kind"], "decision", "{out}");
    assert_eq!(out["clarify"]["suggest"], "a", "{out}");
    assert!(b.card(&id).is_some(), "a choice inspan inferred is never made for the user");
    assert!(sent_to(&b.s.h, TICKET).is_empty());

    let pin = json!({"text": "the first one then", "decision": true, "at": out["at"], "token": out["token"], "check": out["clarify"]["check"]});
    let (_, out) = b.reply(&id, pin).await;

    assert!(b.card(&id).is_none(), "{out}");
    assert!(
        sent_to(&b.s.h, TICKET)[0].contains("The user says \"the first one then\""),
        "the user's words go as typed"
    );
}

#[tokio::test]
async fn an_unclear_reply_asks_the_user_and_a_confirmed_answer_skips_the_check() {
    let b = board(true, vec![Step::Weak("decision")]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;

    let (status, out) = b.reply(&id, json!({"text": "the bootlog thing"})).await;

    assert_eq!(status, 200, "{out}");
    assert_eq!(out["clarify"]["kind"], "unclear", "{out}");
    assert_eq!(out["clarify"]["discuss"], true, "{out}");
    assert!(out["clarify"]["suggest"].is_null(), "a weak suggestion is not offered: {out}");
    assert!(b.card(&id).is_some(), "nothing settles before the user confirms");
    assert!(sent_to(&b.s.h, TICKET).is_empty());

    let (status, refused) = b.reply(&id, json!({"text": "the bootlog thing", "decision": true})).await;
    assert_ne!(status, 200, "a confirmation without the card's at and token is refused: {refused}");
    assert!(b.card(&id).is_some());
    let pin = json!({"text": "the bootlog thing", "decision": true, "at": out["at"], "token": out["token"], "check": out["clarify"]["check"]});

    let (_, out) = b.reply(&id, pin).await;

    assert!(out.get("clarify").is_none(), "{out}");
    assert_eq!(b.jev.requests(), 1, "a confirmed answer is not checked again");
    assert!(b.card(&id).is_none());
    assert!(sent_to(&b.s.h, TICKET)[0].contains("The user says \"the bootlog thing\""));
}

#[tokio::test]
async fn exact_options_hold_discuss_and_merge_words_never_reach_the_model() {
    let b = board(true, vec![Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (_, out) = b.reply(&id, json!({"text": "B"})).await;
    assert!(out.get("asked").is_none(), "{out}");
    assert!(sent_to(&b.s.h, TICKET)[0].contains("The user says \"b\""));

    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let path = format!("/api/cards/{id}/discuss");
    let r = b.s.post(&path, json!({"text": "keep it"}), Some(&b.s.csrf()), Some(&b.s.base)).await;
    assert_eq!(r.status(), 200);
    let (_, out) = b.reply(&id, json!({"text": "hold"})).await;
    assert!(out.get("clarify").is_none(), "{out}");

    let id = ticket_gate_named(&b.s.h, "widgets#13", "merge", MERGE_GATE).await;
    let (_, out) = b.reply(&id, json!({"text": "fix"})).await;
    assert!(out.get("clarify").is_none() && out.get("asked").is_none(), "{out}");
    let id = ticket_gate(&b.s.h, "widgets#13", MERGE_GATE).await;
    let (_, out) = b.reply(&id, json!({"text": "Merge it once the nightly is green"})).await;
    assert!(out.get("clarify").is_none() && out.get("asked").is_none(), "{out}");
    assert_eq!(b.jev.requests(), 0, "explicit controls are settled by the board's own rules");
}

#[tokio::test]
async fn ok_on_a_gate_that_holds_no_approval_is_still_checked() {
    let b = board(true, vec![Step::Say("comment", None), Step::Say("comment", None)]).await;
    for gate in ["bootlog", "merge"] {
        let id = ticket_gate_named(&b.s.h, "widgets#13", gate, MERGE_GATE).await;

        let (_, out) = b.reply(&id, json!({"text": "ok"})).await;

        assert_eq!(out["asked"], true, "only the merge handler's own commands skip the check: {gate} {out}");
    }
    assert_eq!(b.jev.requests(), 2);
}

#[tokio::test]
async fn navigation_is_never_offered_to_the_provider_as_an_answer() {
    let b = board(true, vec![Step::Say("unclear", None)]).await;
    let h = &b.s.h;
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "o/widgets#41"}))
        .await;
    for minute in [75, 150, 225] {
        h.tick(minute).await;
    }
    let card = open_cards(h).into_iter().find(|c| c["kind"] == "escalate").expect("an escalation card");
    assert!(card["options"].as_array().unwrap().iter().any(|o| o == "Open thread"), "{card}");

    let (status, out) = b.reply(card["id"].as_str().unwrap(), json!({"text": "give it a little longer"})).await;

    assert_eq!(status, 200, "{out}");
    assert_eq!(b.jev.requests(), 1);
    let sent = b.jev.state(0)["options"].clone();
    assert!(!sent.as_array().unwrap().iter().any(|o| o == "Open thread"), "{sent}");
    assert!(sent.as_array().unwrap().iter().any(|o| o == "Nudge again"), "{sent}");
}

#[tokio::test]
async fn credential_shaped_text_is_never_sent_and_keeps_the_board_rules() {
    let b = board(true, vec![Step::Say("comment", None)]).await;
    for reply in [
        "set AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY on the runner",
        "use this config\ndb:\n  password: |\n    hunter2-hunter2\n",
        "the runner has API key: 7f3a9c0e5b2d4f61 now",
        "session id: 0123456789abcdef worked for me",
        "**API key:** 7f3a9c0e5b2d4f61 is set",
        "| session id | 0123456789abcdef01 |",
        "my session id is 123e4567-e89b-12d3-a456-426614174000",
        "| refresh_token | 123e4567-e89b-12d3-a456-426614174000 |",
        "| client_secret | 7f3a9c0e5b2d4f61a9 |",
    ] {
        let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
        let (status, out) = b.reply(&id, json!({"text": reply})).await;
        assert_eq!(status, 200, "{out}");
        assert!(b.card(&id).is_none(), "the board's own rule answers: {out}");
    }
    let asks = ticket_gate(
        &b.s.h,
        "widgets#12",
        "The deploy key rotated.\n**ACTION NEEDED:** set DEPLOY_TOKEN=gx_live_0123456789abcdef or reply \"skip\".",
    )
    .await;
    let (status, out) = b.reply(&asks, json!({"text": "do it the usual way"})).await;
    assert_eq!(status, 200, "{out}");
    assert_eq!(b.jev.requests(), 0, "nothing that looks like a credential leaves inspan");
}

#[tokio::test]
async fn a_repository_named_for_a_secret_is_still_checked() {
    let b = board(true, vec![Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let question = "Tell me why secret-rotation fails at \
                    https://github.com/acme/secret-rotation/commit/0123456789abcdef0123456789abcdef01234567";

    let (status, out) = b.reply(&id, json!({"text": question})).await;

    assert_eq!(status, 200, "{out}");
    assert_eq!(b.jev.requests(), 1, "a slug and a commit link are not a credential");
    assert_eq!(out["asked"], true, "{out}");
    assert!(b.card(&id).is_some());
}

#[tokio::test]
async fn a_decision_verdict_never_authorizes_a_merge() {
    let b = board(true, vec![Step::Say("decision", Some(1))]).await;
    let id = ticket_gate(&b.s.h, "widgets#13", MERGE_GATE).await;

    let (status, out) = b.reply(&id, json!({"text": "looks good to me, go ahead"})).await;

    assert_eq!(status, 200, "{out}");
    assert_eq!(b.jev.requests(), 1);
    assert!(out.get("merged").is_none() && out.get("merge").is_none(), "{out}");
    assert_eq!(out["clarify"]["suggest"], "merge", "a decision that maps to a button waits for the user: {out}");
    assert!(b.card(&id).is_some());
    assert!(!b.s.h.github.operations().iter().any(|o| o.to_ascii_lowercase().contains("merge")));
}

#[tokio::test]
async fn a_relayed_worker_gate_keeps_waiting_when_the_reply_is_a_question() {
    let b = board(true, vec![Step::Say("question", None)]).await;
    let id = worker_gate(&b.s.h).await;

    let (_, out) = b.reply(&id, json!({"text": GUARDS})).await;

    assert_eq!(out["asked"], true, "{out}");
    assert!(sent_to(&b.s.h, WORKER).is_empty(), "a question never reaches the waiting worker");
    let told = sent_to(&b.s.h, TICKET);
    assert!(told[0].contains("which #41 PR 1/1 sent past you"), "{}", told[0]);
    assert_eq!(b.s.h.app.store.link_get(WORKER).unwrap().unwrap().gate.as_deref(), Some("bootlog"));
    assert!(b.card(&id).is_some());
}

#[tokio::test]
async fn a_timeout_falls_back_to_the_board_rules_within_about_a_second() {
    let b = board(true, vec![Step::Stall]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;

    let started = Instant::now();
    let (status, out) = b.reply(&id, json!({"text": GUARDS})).await;
    let waited = started.elapsed();

    assert_eq!(status, 200, "{out}");
    assert!(waited < Duration::from_millis(1800), "the check is bounded: {waited:?}");
    assert!(b.card(&id).is_none(), "the board's own rule still answers");
    let m = b.s.h.app.wf.reply_check_metrics();
    assert_eq!((m.checks, m.fallbacks), (1, 1), "{m:?}");
    assert!(m.max_wait_ms <= 1300, "{m:?}");
    let usage = b.s.h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!(usage.rubrics, [("card-reply-v1".to_string(), 1)].into(), "a timed-out check is still accounted");
}

#[tokio::test]
async fn a_failed_check_falls_back_and_a_retried_one_still_lands_in_budget() {
    let b = board(true, vec![Step::Fail(401)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (status, out) = b.reply(&id, json!({"text": GUARDS})).await;
    assert_eq!(status, 200, "{out}");
    assert!(b.card(&id).is_none(), "a refused check leaves the existing rule");

    let b = board(true, vec![Step::Fail(529), Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (_, out) = b.reply(&id, json!({"text": GUARDS})).await;
    assert_eq!(out["asked"], true, "{out}");
    assert_eq!(b.jev.requests(), 2, "the client retried once inside the budget");
}

#[tokio::test]
async fn a_card_replaced_during_the_check_drops_the_late_verdict() {
    let b = board(true, vec![Step::Hold("decision")]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let wf = b.s.h.app.wf.clone();
    let pending = {
        let id = id.clone();
        tokio::spawn(async move {
            wf.answer_reply(&id, "keep it, it caught a panic last week", &CardRef::default(), false, None).await
        })
    };
    b.jev.started.notified().await;

    let replaced = tokio::time::timeout(
        Duration::from_secs(2),
        b.s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG.replace("\"b\"", "\"c\"")})),
    )
    .await
    .expect("the check holds no workflow lock");
    b.jev.release.notify_one();
    let err = pending.await.unwrap().unwrap_err().to_string();

    assert!(err.contains("changed while inspan read your reply"), "{err}");
    let now = replaced["card"].as_str().unwrap();
    let card = b.card(now).expect("the replacement card is untouched");
    assert_eq!(card["options"], json!(["a", "c"]));
    assert!(!sent_to(&b.s.h, TICKET).iter().any(|m| m.contains("The user says")), "nothing was answered");
    assert_eq!(b.s.h.app.wf.reply_check_metrics().stale, 1);
}

#[tokio::test]
async fn a_card_dismissed_and_recycled_during_the_check_is_left_alone() {
    let b = board(true, vec![Step::Hold("question")]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let wf = b.s.h.app.wf.clone();
    let pending = {
        let id = id.clone();
        tokio::spawn(async move { wf.answer_reply(&id, GUARDS, &CardRef::default(), false, None).await })
    };
    b.jev.started.notified().await;
    b.s.h.app.wf.dismiss(&id).await.unwrap();
    let mut reused = false;
    for _ in 0..40 {
        h_blocker(&b.s.h).await;
        let card = open_cards(&b.s.h).last().unwrap()["id"].as_str().unwrap().to_string();
        if card == id {
            reused = true;
            break;
        }
        b.s.h.app.wf.dismiss(&card).await.unwrap();
    }
    assert!(reused, "the board hands the id to a newer card");
    b.jev.release.notify_one();

    let err = pending.await.unwrap().unwrap_err().to_string();

    assert!(err.contains("changed while inspan read your reply"), "{err}");
    let next = b.card(&id).expect("the recycled card is still open");
    assert!(next.get("asked").is_none(), "the recycled card holds no question: {next}");
    assert!(!sent_to(&b.s.h, TICKET).iter().any(|m| m.contains("The user asks") || m.contains("The user says")));
    assert_eq!(b.s.h.app.wf.reply_check_metrics().stale, 1);
}

#[tokio::test]
async fn a_confirmation_never_answers_a_card_that_reused_the_id() {
    let b = board(true, vec![Step::Weak("comment")]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (_, out) = b.reply(&id, json!({"text": "the bootlog thing"})).await;
    assert_eq!(out["clarify"]["kind"], "unclear", "{out}");
    b.s.h.app.wf.dismiss(&id).await.unwrap();
    let mut reused = false;
    for _ in 0..40 {
        h_blocker(&b.s.h).await;
        let card = open_cards(&b.s.h).last().unwrap()["id"].as_str().unwrap().to_string();
        if card == id {
            reused = true;
            break;
        }
        b.s.h.app.wf.dismiss(&card).await.unwrap();
    }
    assert!(reused, "the board hands the id to a newer card");

    let pin = json!({"text": "the bootlog thing", "decision": true, "at": out["at"], "token": out["token"], "check": out["clarify"]["check"]});
    let (status, refused) = b.reply(&id, pin).await;

    assert_ne!(status, 200, "{refused}");
    assert!(b.card(&id).is_some(), "the newer card stays open");
    assert!(!sent_to(&b.s.h, TICKET).iter().any(|m| m.contains("The user says")));
}

#[tokio::test]
async fn a_prompted_question_never_reaches_a_card_that_reused_the_id() {
    let b = board(true, vec![Step::Weak("comment")]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (_, out) = b.reply(&id, json!({"text": "the bootlog thing"})).await;
    assert_eq!(out["clarify"]["discuss"], true, "{out}");
    b.s.h.app.wf.dismiss(&id).await.unwrap();
    let mut reused = false;
    for _ in 0..40 {
        h_blocker(&b.s.h).await;
        let card = open_cards(&b.s.h).last().unwrap()["id"].as_str().unwrap().to_string();
        if card == id {
            reused = true;
            break;
        }
        b.s.h.app.wf.dismiss(&card).await.unwrap();
    }
    assert!(reused, "the board hands the id to a newer card");

    let path = format!("/api/cards/{id}/discuss");
    let bare = json!({"text": "the bootlog thing", "check": out["clarify"]["check"]});
    let r = b.s.post(&path, bare, Some(&b.s.csrf()), Some(&b.s.base)).await;
    assert_ne!(r.status(), 200);
    let pinned =
        json!({"text": "the bootlog thing", "at": out["at"], "token": out["token"], "check": out["clarify"]["check"]});
    let r = b.s.post(&path, pinned, Some(&b.s.csrf()), Some(&b.s.base)).await;
    assert_ne!(r.status(), 200);

    assert!(b.card(&id).unwrap().get("asked").is_none(), "nothing was asked on the newer card");
    assert!(!sent_to(&b.s.h, TICKET).iter().any(|m| m.contains("the bootlog thing")));
}

#[tokio::test]
async fn a_confirmation_never_lands_after_the_card_moves_to_another_thread() {
    let b = board(true, vec![Step::Weak("comment")]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (_, out) = b.reply(&id, json!({"text": "the bootlog thing"})).await;
    assert_eq!(out["clarify"]["kind"], "unclear", "{out}");
    crate::relay::rebind(&b.s.h, TICKET, "mcp:ticket-moved", None);
    let moved = b.card(&id).expect("the card moves with its ticket");
    assert_eq!((&moved["at"], &moved["token"]), (&out["at"], &out["token"]), "a move keeps the card's time and token");

    let pin = json!({"text": "the bootlog thing", "decision": true, "at": out["at"], "token": out["token"],
                     "check": out["clarify"]["check"]});
    let (status, refused) = b.reply(&id, pin).await;

    assert_ne!(status, 200, "{refused}");
    assert!(b.card(&id).is_some(), "the moved card stays open");
    assert!(!b.s.h.sent().iter().any(|m| m["message"].as_str().unwrap_or_default().contains("The user says")));
}

#[tokio::test]
async fn asking_a_prompted_reply_as_a_question_never_reaches_a_moved_card() {
    let b = board(true, vec![Step::Weak("comment")]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (_, out) = b.reply(&id, json!({"text": "the bootlog thing"})).await;
    assert_eq!(out["clarify"]["discuss"], true, "{out}");
    crate::relay::rebind(&b.s.h, TICKET, "mcp:ticket-moved", None);

    let path = format!("/api/cards/{id}/discuss");
    let ask =
        json!({"text": "the bootlog thing", "at": out["at"], "token": out["token"], "check": out["clarify"]["check"]});
    let r = b.s.post(&path, ask, Some(&b.s.csrf()), Some(&b.s.base)).await;

    assert_ne!(r.status(), 200);
    assert!(b.card(&id).unwrap().get("asked").is_none(), "nothing was asked on the moved card");
    let plain = json!({"text": "Why keep it?", "at": out["at"], "token": out["token"]});
    let r = b.s.post(&path, plain, Some(&b.s.csrf()), Some(&b.s.base)).await;
    assert_eq!(r.status(), 200, "an ordinary Discuss follows the card as before");
}

async fn h_blocker(h: &H) {
    h.wf(TICKET, "send", json!({"kind": "blocker", "body": "**ACTION NEEDED:** sign in, then reply \"retry\""})).await;
}

#[tokio::test]
async fn a_failed_check_rechecks_the_card_before_its_fallback_answers() {
    let b = board(true, vec![Step::HoldFail(500)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let wf = b.s.h.app.wf.clone();
    let pending = {
        let id = id.clone();
        tokio::spawn(async move { wf.answer_reply(&id, GUARDS, &CardRef::default(), false, None).await })
    };
    b.jev.started.notified().await;
    let body = BOOTLOG.replace("\"b\"", "\"c\"");
    b.s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": body})).await;
    b.jev.release.notify_one();

    let err = pending.await.unwrap().unwrap_err().to_string();

    assert!(err.contains("changed while inspan read your reply"), "{err}");
    assert!(!sent_to(&b.s.h, TICKET).iter().any(|m| m.contains("The user says")), "the fallback answered nothing");
    let m = b.s.h.app.wf.reply_check_metrics();
    assert_eq!((m.fallbacks, m.stale), (1, 1), "{m:?}");
}

#[tokio::test]
async fn a_credential_typed_into_a_reply_never_reaches_the_provider() {
    let b = board(true, vec![Step::Say("comment", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

    let (_, out) = b.reply(&id, json!({"text": format!("I pasted {secret} into the canary settings")})).await;

    assert_eq!(out["asked"], true, "{out}");
    let sent = b.jev.state(0).to_string();
    assert!(!sent.contains(secret) && !sent.contains("ghp_abc"), "{sent}");
    assert!(sent_to(&b.s.h, TICKET)[0].contains(secret), "the ticket still gets the reply as typed");
}

#[tokio::test]
async fn a_stale_reply_is_refused_before_any_check() {
    let b = board(true, vec![Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let (status, out) = b.reply(&id, json!({"text": GUARDS, "token": "999"})).await;
    assert_ne!(status, 200, "{out}");
    assert_eq!(b.jev.requests(), 0);
    assert!(b.card(&id).is_some());
}

const CORPUS: &[(&str, &str)] = &[
    ("Tell me what the bootlog check guards first", "question"),
    ("walk me through the risk before I pick", "question"),
    ("remind me which test covers this", "question"),
    ("um so what happens if we drop it", "question"),
    ("I am not convinced the bootlog check earns its keep", "comment"),
    ("interesting, the panic was in the driver last time", "comment"),
    ("not sure yet, thinking about it", "comment"),
    ("keep it", "decision"),
    ("drop it and file a follow-up for the flaky boot", "decision"),
    ("keep it if the nightly passes, otherwise drop it", "decision"),
    ("go with keeping it", "decision"),
    ("ship without it for now", "decision"),
];

async fn closures(replies: bool, delay: Option<Duration>) -> (usize, usize, inspan::reply_check::ReplyCheckMetrics) {
    let b = board(replies, vec![Step::Fail(500)]).await;
    for (reply, kind) in CORPUS {
        b.jev.label(reply, kind);
    }
    let (mut false_closures, mut kept) = (0, 0);
    for (reply, kind) in CORPUS {
        let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        let (status, out) = b.reply(&id, json!({"text": reply})).await;
        assert_eq!(status, 200, "{reply}: {out}");
        let closed = b.card(&id).is_none();
        if closed && *kind != "decision" {
            false_closures += 1;
        }
        if !closed && *kind == "decision" {
            kept += 1;
        }
        b.s.h.app.wf.dismiss(&id).await.ok();
    }
    (false_closures, kept, b.s.h.app.wf.reply_check_metrics())
}

#[tokio::test]
async fn measured_false_closures_and_added_wait_on_a_labelled_corpus() {
    let (before, before_kept, off) = closures(false, None).await;
    let (after, after_kept, on) = closures(true, None).await;
    let asked = CORPUS.iter().filter(|(_, k)| *k != "decision").count();
    println!(
        "reply check corpus: {} replies, {asked} not decisions; false closures off={before} on={after}; \
         decisions kept open off={before_kept} on={after_kept}; checks={} mean wait={}ms max wait={}ms",
        CORPUS.len(),
        on.checks,
        on.waited_ms / on.checks.max(1),
        on.max_wait_ms,
    );
    assert_eq!(off.checks, 0);
    assert!(before >= 5, "the regex alone misses unpunctuated questions and comments: {before}");
    assert_eq!(after, 0, "with the check on no question or comment closes its card");
    assert_eq!(after_kept, 0, "a clear decision still answers its card");
    assert!(on.max_wait_ms < 1000, "{on:?}");
    assert_eq!(on.checks as usize, CORPUS.len(), "none of the corpus is settled by the board's own rules: {on:?}");
}

#[tokio::test]
async fn the_check_reads_the_running_config() {
    let b = board(true, vec![Step::Say("question", None)]).await;
    let id = ticket_gate(&b.s.h, "widgets#12", BOOTLOG).await;
    let path = b.s.h.dir.path().join("inspan-config.json");
    let off = json!({ "typesafe": b.s.h.config.typesafe, "decisions": { "replies": false } });
    std::fs::write(&path, off.to_string()).unwrap();
    b.s.h.app.wf.reload_config().await.unwrap();

    let (_, out) = b.reply(&id, json!({"text": GUARDS})).await;

    assert!(out.get("asked").is_none(), "{out}");
    assert_eq!(b.jev.requests(), 0);
}
