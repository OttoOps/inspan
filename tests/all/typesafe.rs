use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, post};
use inspan::config::Config;
use inspan::config_edit::{Document, Edit};
use inspan::field;
use inspan::typesafe::{
    Answer, Ask, Asset, Client, ImageFormat, NoulCriteria, Question, TypesafeConfig, TypesafeError,
};
use serde_json::{Value, json};

use crate::common::H;

pub(crate) async fn recorded_calls(h: &H, n: u64) -> inspan::usage::ApiTotals {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let usage = h.app.wf.api_usage("typesafe", None).unwrap();
            if usage.calls >= n {
                return usage;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("expected {n} TypeSafe usage records, got {:?}", h.app.wf.api_usage("typesafe", None)))
}

pub(crate) const MARKER: &str = "tsk-SYNTHETIC-MARKER-1216";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAARgAAAEYCAAAAACi5bZQAAABXElEQVR42u3QAQ0AAAwCIKMb3QJP8EEEUk5RIEaMGDFixIgRI0aMGMSIESNGjBgxYsSIEYMYMWLEiBEjRowYMWIQI0aMGDFixIgRI0YMYsSIESNGjBgxYsSIEYMYMWLEiBEjRowYMWIQI0aMGDFixIgRI0YMYsSIESNGjBgxYsSIQYwYMWLEiBEjRowYMYgRI0aMGDFixIgRI0YMYsSIESNGjBgxYsSIQYwYMWLEiBEjRowYMYgRI0aMGDFixIgRIwYxYsSIESNGjBgxYsSIQYwYMWLEiBEjRowYMYgRI0aMGDFixIgRIwYxYsSIESNGjBgxYsQgRowYMWLEiBEjRowYxIgRI0aMGDFixIgRIwYxYsSIESNGjBgxYsQgRowYMWLEiBEjRowYxIgRI0aMGDFixIgRgxgxYsSIESNGjBgxYsQoECNGjBgxYsSIESNGDGLEiBEjRowYMWK+G8lDKPi79DqxAAAAAElFTkSuQmCC";

#[derive(Clone)]
pub(crate) enum Reply {
    Json(u16, Value, Vec<(&'static str, String)>),
    Stall,
    StalledBody(u16, Vec<(&'static str, String)>),
    Redirect,
    After(Arc<tokio::sync::Notify>, Box<Reply>),
    To(fn(&Value) -> Reply),
}

#[derive(Default)]
pub(crate) struct Mock {
    replies: Mutex<VecDeque<Reply>>,
    seen: Mutex<Vec<(HeaderMap, Value)>>,
    elsewhere: AtomicUsize,
}

impl Mock {
    pub(crate) fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub(crate) fn first(&self) -> (HeaderMap, Value) {
        self.seen.lock().unwrap()[0].clone()
    }

    pub(crate) fn bodies(&self) -> Vec<Value> {
        self.seen.lock().unwrap().iter().map(|(_, body)| body.clone()).collect()
    }

    pub(crate) fn seen_model(&self, at: usize) -> Value {
        self.seen.lock().unwrap()[at].1["model"].clone()
    }

    pub(crate) fn seen_headers(&self, at: usize) -> HeaderMap {
        self.seen.lock().unwrap()[at].0.clone()
    }
}

async fn answer(State(mock): State<Arc<Mock>>, headers: HeaderMap, body: Bytes) -> Response {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    mock.seen.lock().unwrap().push((headers, body.clone()));
    let reply = {
        let mut replies = mock.replies.lock().unwrap();
        if replies.len() > 1 { replies.pop_front() } else { replies.front().cloned() }
    };
    let mut next = reply.expect("the mock has a reply");
    let reply = loop {
        next = match next {
            Reply::After(release, then) => {
                release.notified().await;
                *then
            }
            Reply::To(answer) => answer(&body),
            ready => break ready,
        };
    };
    match reply {
        Reply::After(..) | Reply::To(_) => unreachable!("unwrapped above"),
        Reply::Json(status, body, headers) => {
            let mut response = (StatusCode::from_u16(status).unwrap(), body.to_string()).into_response();
            response.headers_mut().insert("content-type", "application/json".parse().unwrap());
            for (name, value) in headers {
                response.headers_mut().insert(name, value.parse().unwrap());
            }
            response
        }
        Reply::Stall => std::future::pending().await,
        Reply::StalledBody(status, headers) => {
            let body = axum::body::Body::from_stream(futures_util::stream::pending::<Result<Bytes, std::io::Error>>());
            let mut response = (StatusCode::from_u16(status).unwrap(), body).into_response();
            for (name, value) in headers {
                response.headers_mut().insert(name, value.parse().unwrap());
            }
            response
        }
        Reply::Redirect => (StatusCode::FOUND, [("location", "/elsewhere/v1/systemone")], "moved").into_response(),
    }
}

async fn elsewhere(State(mock): State<Arc<Mock>>) -> Response {
    mock.elsewhere.fetch_add(1, Ordering::SeqCst);
    (StatusCode::OK, "{}").into_response()
}

pub(crate) async fn start(replies: Vec<Reply>) -> (Arc<Mock>, String) {
    let mock = Arc::new(Mock { replies: Mutex::new(replies.into()), ..Mock::default() });
    let app = Router::new()
        .route("/v1/systemone", post(answer))
        .route("/elsewhere/{*rest}", any(elsewhere))
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (mock, base)
}

pub(crate) fn ok(answers: Value) -> Reply {
    Reply::Json(
        200,
        json!({ "model": "jev-1.16.0", "answers": answers, "usage": { "input_tokens": 120, "output_tokens": 12 } }),
        Vec::new(),
    )
}

pub(crate) fn status(code: u16, body: Value) -> Reply {
    Reply::Json(code, body, Vec::new())
}

pub(crate) fn key_file(dir: &Path) -> String {
    let path = dir.join("typesafe-api-key");
    std::fs::write(&path, format!("{MARKER}\n")).unwrap();
    format!("${{file:{}}}", path.display())
}

pub(crate) fn enabled(dir: &Path) -> TypesafeConfig {
    TypesafeConfig { enabled: true, api_key: Some(key_file(dir)), ..TypesafeConfig::default() }
}

fn noul() -> Ask {
    let mut questions = BTreeMap::new();
    questions.insert(
        "private_question".to_string(),
        Question::Noul { instructions: Some(json!("Is it billing?")), criteria: None },
    );
    Ask { state: json!("private state text"), questions, ..Ask::default() }
}

pub(crate) fn noul_answer() -> Value {
    json!({ "private_question": { "type": "noul", "noul": 0.98 } })
}

fn every_kind() -> Ask {
    let choices = json!({ "calm": "A neutral message", "angry": null });
    let questions: BTreeMap<String, Question> = [
        (
            "billing",
            Question::Noul {
                instructions: Some(json!("Is this about billing?")),
                criteria: Some(NoulCriteria { yes: Some(json!("money")), no: None }),
            },
        ),
        ("tone", Question::Choice { instructions: None, criteria: choices.as_object().unwrap().clone() }),
        (
            "urgency",
            Question::Score {
                instructions: Some(json!("How urgent?")),
                criteria: vec![json!("later"), json!({ "level": "today" })],
            },
        ),
        ("spot", Question::Box { instructions: Some(json!("img-1")) }),
    ]
    .into_iter()
    .map(|(name, q)| (name.to_string(), q))
    .collect();
    let assets = [("img-1".to_string(), Asset { format: ImageFormat::Png, data_base64: PNG.into() })].into();
    Ask {
        state: json!({ "message": "Charged twice", "screenshot": "img-1" }),
        questions,
        assets,
        images: true,
        ..Ask::default()
    }
}

fn every_answer() -> Value {
    json!({
        "billing": { "type": "noul", "noul": 0.98 },
        "tone": { "type": "choice", "choice": "calm", "confidence": 0.7, "probabilities": { "calm": 0.7, "angry": 0.3 } },
        "urgency": { "type": "score", "score": 0.4, "confidence": 0.6,
                     "legend": { "0": "later", "1": { "level": "today" } }, "probabilities": { "0": 0.6, "1": 0.4 } },
        "spot": { "type": "box", "box": { "top": 0.2, "bottom": 0.66, "left": 0.19, "right": 0.68 }, "confidence": 0.9 }
    })
}

async fn ask_mock(
    replies: Vec<Reply>,
    config: &TypesafeConfig,
    ask: &Ask,
) -> (Arc<Mock>, Result<inspan::typesafe::SystemOneResponse, TypesafeError>) {
    let (mock, base) = start(replies).await;
    let call = Client::with_endpoint(&base).ask(config, ask).await;
    (mock, call.result)
}

fn no_marker(what: &str, text: &str) {
    assert!(!text.contains(MARKER), "{what} shows the key");
}

#[tokio::test]
async fn every_question_kind_round_trips_with_the_pinned_model_and_bearer_key() {
    let dir = tempfile::tempdir().unwrap();
    let (mock, answered) = ask_mock(vec![ok(every_answer())], &enabled(dir.path()), &every_kind()).await;
    let answered = answered.unwrap();
    assert_eq!(answered.model, "jev-1.16.0");
    assert_eq!(answered.usage.input_tokens, 120);
    assert_eq!(answered.answers["billing"], Answer::Noul { noul: 0.98 });
    assert!(matches!(&answered.answers["tone"], Answer::Choice { choice, .. } if choice == "calm"));
    assert!(matches!(&answered.answers["urgency"], Answer::Score { score, .. } if *score == 0.4));
    assert!(matches!(&answered.answers["spot"], Answer::Box { confidence: Some(c), .. } if *c == 0.9));

    let (headers, body) = mock.first();
    assert!(headers["authorization"] == format!("Bearer {MARKER}").as_str(), "the key is not sent as a Bearer token");
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(headers["typesafe-danger-zone-images"], "true");
    assert!(headers.get("typesafe-danger-zone-long-context").is_none());
    assert_eq!(body["model"], "jev-1.16.0");
    assert_eq!(body["state"]["screenshot"], "img-1");
    assert_eq!(body["assets"]["img-1"], json!({ "format": "png", "data_base64": PNG }));
    assert_eq!(
        body["questions"]["billing"],
        json!({ "type": "noul", "instructions": "Is this about billing?", "criteria": { "true": "money" } })
    );
    assert_eq!(
        body["questions"]["tone"],
        json!({ "type": "choice", "criteria": { "calm": "A neutral message", "angry": null } })
    );
    assert_eq!(body["questions"]["urgency"]["criteria"], json!(["later", { "level": "today" }]));
    assert_eq!(body["questions"]["spot"], json!({ "type": "box", "instructions": "img-1" }));
}

#[tokio::test]
async fn danger_zone_headers_go_out_only_on_the_callers_flag() {
    let dir = tempfile::tempdir().unwrap();
    let (mock, answered) = ask_mock(vec![ok(noul_answer())], &enabled(dir.path()), &noul()).await;
    answered.unwrap();
    let (headers, body) = mock.first();
    assert!(headers.get("typesafe-danger-zone-images").is_none());
    assert!(headers.get("typesafe-danger-zone-long-context").is_none());
    assert!(body.get("assets").is_none());

    let long = Ask { long_context: true, ..noul() };
    let (mock, answered) = ask_mock(vec![ok(noul_answer())], &enabled(dir.path()), &long).await;
    answered.unwrap();
    assert_eq!(mock.first().0["typesafe-danger-zone-long-context"], "true");
    assert!(mock.first().0.get("typesafe-danger-zone-images").is_none());

    let boxed = Ask { images: false, ..every_kind() };
    let (mock, answered) = ask_mock(vec![ok(every_answer())], &enabled(dir.path()), &boxed).await;
    assert!(matches!(answered, Err(TypesafeError::Invalid { .. })), "{answered:?}");
    assert_eq!(mock.requests(), 0);
}

#[tokio::test]
async fn a_disabled_client_resolves_no_key_and_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let missing = format!("${{file:{}}}", dir.path().join("no-such-key").display());
    for config in [
        TypesafeConfig::default(),
        Config::default().typesafe,
        TypesafeConfig { enabled: false, api_key: Some(missing.clone()), ..TypesafeConfig::default() },
    ] {
        let (mock, answered) = ask_mock(vec![ok(noul_answer())], &config, &noul()).await;
        assert_eq!(answered, Err(TypesafeError::Disabled));
        assert_eq!(mock.requests(), 0);
    }
    let on = TypesafeConfig { enabled: true, api_key: Some(missing), ..TypesafeConfig::default() };
    let (mock, answered) = ask_mock(vec![ok(noul_answer())], &on, &noul()).await;
    assert!(
        matches!(&answered, Err(TypesafeError::NoKey { reason }) if reason.contains("cannot read file")),
        "{answered:?}"
    );
    assert_eq!(mock.requests(), 0);
    let unset = TypesafeConfig { enabled: true, ..TypesafeConfig::default() };
    let (_, answered) = ask_mock(vec![ok(noul_answer())], &unset, &noul()).await;
    assert_eq!(answered, Err(TypesafeError::NoKey { reason: "typesafe.apiKey is not set".into() }));
}

#[tokio::test]
async fn a_changed_or_removed_key_is_read_fresh_on_each_call() {
    let dir = tempfile::tempdir().unwrap();
    let config = enabled(dir.path());
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    let client = Client::with_endpoint(&base);
    client.ask(&config, &noul()).await.result.unwrap();
    std::fs::write(dir.path().join("typesafe-api-key"), "tsk-rotated").unwrap();
    client.ask(&config, &noul()).await.result.unwrap();
    assert_eq!(mock.seen.lock().unwrap()[1].0["authorization"], "Bearer tsk-rotated");
    std::fs::remove_file(dir.path().join("typesafe-api-key")).unwrap();
    let removed = client.ask(&config, &noul()).await.result;
    assert!(matches!(removed, Err(TypesafeError::NoKey { .. })), "{removed:?}");
    assert_eq!(mock.requests(), 2);
}

#[tokio::test]
async fn every_listed_status_maps_to_its_typed_error() {
    let dir = tempfile::tempdir().unwrap();
    let config = enabled(dir.path());
    let short = Ask { deadline: Some(Duration::from_millis(300)), ..noul() };
    let validation = json!({ "detail": [{ "loc": ["body", "questions", "private_question", "criteria"],
                                         "msg": "Field required", "type": "missing", "input": "private state text" }] });
    let cases: Vec<(Reply, &str)> = vec![
        (status(400, json!({ "detail": format!("echoing {MARKER}") })), "invalid"),
        (status(401, json!({ "detail": format!("Bearer {MARKER} is not valid") })), "unauthorized"),
        (status(402, json!({ "detail": "out of credits" })), "insufficient_credits"),
        (status(413, json!({ "detail": "too big" })), "too_large"),
        (status(415, json!({ "detail": "zstd window" })), "invalid"),
        (status(422, validation), "invalid"),
        (Reply::Json(429, json!({}), vec![("retry-after", "30".into())]), "rate_limited"),
        (status(529, json!({})), "overloaded"),
        (status(503, json!({})), "status"),
    ];
    for (reply, code) in cases {
        let started = Instant::now();
        let (mock, answered) = ask_mock(vec![reply], &config, &short).await;
        let error = answered.expect_err(code);
        let shown = format!("{error} {error:?}");
        no_marker(code, &shown);
        assert!(!shown.contains("private_question") && !shown.contains("private state text"), "{code} shows content");
        assert_eq!(error.code(), code, "{error:?}");
        assert_eq!(mock.requests(), 1, "{code} made one request");
        assert!(started.elapsed() < Duration::from_millis(250), "{code} waited {:?}", started.elapsed());
    }
    let (_, answered) =
        ask_mock(vec![Reply::Json(429, json!({}), vec![("retry-after", "30".into())])], &config, &short).await;
    assert_eq!(answered, Err(TypesafeError::RateLimited { retry_after: Some(Duration::from_secs(30)) }));
    let (_, answered) = ask_mock(
        vec![status(
            422,
            json!({ "detail": [{ "loc": ["body", "questions", "private_question"], "msg": "bad", "type": "x" }] }),
        )],
        &config,
        &short,
    )
    .await;
    assert_eq!(answered, Err(TypesafeError::Invalid { detail: "body.questions.#1: invalid (HTTP 422)".into() }));
}

#[tokio::test]
async fn retries_on_429_and_529_until_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    let replies =
        vec![Reply::Json(429, json!({}), vec![("retry-after", "0".into())]), status(529, json!({})), ok(noul_answer())];
    let started = Instant::now();
    let (mock, answered) = ask_mock(replies, &enabled(dir.path()), &noul()).await;
    answered.unwrap();
    assert_eq!(mock.requests(), 3);
    assert!(started.elapsed() >= Duration::from_millis(250), "529 backs off before retrying");
}

#[tokio::test]
async fn retries_stop_after_a_bounded_number_of_attempts() {
    let dir = tempfile::tempdir().unwrap();
    let always = Reply::Json(429, json!({}), vec![("retry-after", "0".into())]);
    let (mock, answered) = ask_mock(vec![always], &enabled(dir.path()), &noul()).await;
    assert_eq!(answered, Err(TypesafeError::RateLimited { retry_after: Some(Duration::ZERO) }));
    assert_eq!(mock.requests(), inspan::typesafe::MAX_ATTEMPTS as usize);
}

#[tokio::test]
async fn a_shorter_caller_deadline_bounds_every_retry_and_wait() {
    let dir = tempfile::tempdir().unwrap();
    let deadline = Duration::from_millis(700);
    let started = Instant::now();
    let ask = Ask { deadline: Some(deadline), ..noul() };
    let (mock, answered) = ask_mock(vec![status(529, json!({}))], &enabled(dir.path()), &ask).await;
    assert_eq!(answered, Err(TypesafeError::Overloaded));
    assert!(started.elapsed() < deadline, "{:?}", started.elapsed());
    assert_eq!(mock.requests(), 2, "one 250 ms backoff fits, the next 500 ms one does not");

    let started = Instant::now();
    let replies = vec![Reply::Json(429, json!({}), vec![("retry-after", "1".into())]), ok(noul_answer())];
    let ask = Ask { deadline: Some(Duration::from_millis(500)), ..noul() };
    let (mock, answered) = ask_mock(replies, &enabled(dir.path()), &ask).await;
    assert_eq!(answered, Err(TypesafeError::RateLimited { retry_after: Some(Duration::from_secs(1)) }));
    assert!(started.elapsed() < Duration::from_millis(250), "a wait past the deadline fails at once");
    assert_eq!(mock.requests(), 1);
}

#[tokio::test]
async fn retry_after_is_honored_inside_the_budget() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let replies = vec![Reply::Json(429, json!({}), vec![("retry-after", "1".into())]), ok(noul_answer())];
    let (mock, answered) = ask_mock(replies, &enabled(dir.path()), &noul()).await;
    answered.unwrap();
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(mock.requests(), 2);
}

#[tokio::test]
async fn a_stalled_answer_times_out_at_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let ask = Ask { deadline: Some(Duration::from_millis(200)), ..noul() };
    let (_, answered) = ask_mock(vec![Reply::Stall], &enabled(dir.path()), &ask).await;
    assert_eq!(answered, Err(TypesafeError::Timeout));
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(200) && took < Duration::from_millis(600), "{took:?}");

    let started = Instant::now();
    let config = TypesafeConfig { timeout_secs: 1, ..enabled(dir.path()) };
    let (_, answered) = ask_mock(vec![Reply::Stall], &config, &noul()).await;
    assert_eq!(answered, Err(TypesafeError::Timeout));
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(1) && took < Duration::from_millis(1500), "timeoutSecs bounds it: {took:?}");
}

#[tokio::test]
async fn a_transport_failure_is_typed() {
    let dir = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let answered = Client::with_endpoint(&base).ask(&enabled(dir.path()), &noul()).await.result;
    assert_eq!(answered, Err(TypesafeError::Transport { detail: "the connection failed".into() }));
}

#[tokio::test]
async fn a_redirect_is_refused_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let (mock, answered) = ask_mock(vec![Reply::Redirect], &enabled(dir.path()), &noul()).await;
    assert_eq!(answered, Err(TypesafeError::Status { status: 302 }));
    assert_eq!(mock.elsewhere.load(Ordering::SeqCst), 0);
    assert_eq!(mock.requests(), 1);
}

#[tokio::test]
async fn the_production_client_sends_only_to_the_typesafe_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    for host in [base.as_str(), "https://evil.example", "https://api.typesafe.ai.evil.example"] {
        let config = TypesafeConfig { base_url: host.to_string(), ..enabled(dir.path()) };
        let answered = Client::new().ask(&config, &noul()).await.result;
        assert!(
            matches!(&answered, Err(TypesafeError::Invalid { detail }) if detail.contains("baseUrl")),
            "{answered:?}"
        );
    }
    assert_eq!(mock.requests(), 0);
}

#[tokio::test]
async fn a_known_status_is_acted_on_before_its_body_arrives() {
    let dir = tempfile::tempdir().unwrap();
    let ask = Ask { deadline: Some(Duration::from_secs(2)), ..noul() };
    let started = Instant::now();
    let limited = Reply::StalledBody(429, vec![("retry-after", "60".into())]);
    let (mock, answered) = ask_mock(vec![limited], &enabled(dir.path()), &ask).await;
    assert_eq!(answered, Err(TypesafeError::RateLimited { retry_after: Some(Duration::from_secs(60)) }));
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    assert_eq!(mock.requests(), 1);
    let (_, answered) = ask_mock(vec![Reply::StalledBody(401, Vec::new())], &enabled(dir.path()), &ask).await;
    assert_eq!(answered, Err(TypesafeError::Unauthorized));
    let started = Instant::now();
    let (_, answered) = ask_mock(vec![Reply::StalledBody(400, Vec::new())], &enabled(dir.path()), &ask).await;
    assert_eq!(answered, Err(TypesafeError::Invalid { detail: "TypeSafe refused the request (HTTP 400)".into() }));
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());

    let started = Instant::now();
    let short = Ask { deadline: Some(Duration::from_millis(400)), ..noul() };
    let (_, answered) = ask_mock(vec![Reply::StalledBody(422, Vec::new())], &enabled(dir.path()), &short).await;
    assert_eq!(answered, Err(TypesafeError::Invalid { detail: "HTTP 422".into() }), "a stalled detail stays invalid");
    assert!(started.elapsed() < Duration::from_millis(700), "{:?}", started.elapsed());
}

#[tokio::test]
async fn malformed_answers_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let config = enabled(dir.path());
    let cases = [
        json!({}),
        json!({ "private_question": { "type": "noul", "noul": 0.5 }, "unasked": { "type": "noul", "noul": 0.5 } }),
        json!({ "private_question": { "type": "noul", "noul": 1.5 } }),
        json!({ "private_question": { "type": "choice", "choice": "a", "confidence": 1, "probabilities": { "a": 1 } } }),
    ];
    for answers in cases {
        let (_, answered) = ask_mock(vec![ok(answers.clone())], &config, &noul()).await;
        assert!(matches!(&answered, Err(TypesafeError::BadResponse { .. })), "{answers}: {answered:?}");
        let shown = format!("{answered:?}");
        assert!(!shown.contains("private_question") && !shown.contains("unasked"), "{shown}");
    }
    let other = Reply::Json(
        200,
        json!({ "model": "jev-1.14.0", "answers": noul_answer(), "usage": { "input_tokens": 1, "output_tokens": 0 } }),
        Vec::new(),
    );
    let (_, answered) = ask_mock(vec![other], &config, &noul()).await;
    assert!(
        matches!(&answered, Err(TypesafeError::BadResponse { detail }) if detail.contains("pinned")),
        "{answered:?}"
    );
    let (_, answered) = ask_mock(vec![status(200, json!("not an answer"))], &config, &noul()).await;
    assert!(matches!(answered, Err(TypesafeError::BadResponse { .. })));
}

#[tokio::test]
async fn an_oversized_request_is_refused_before_sending() {
    let dir = tempfile::tempdir().unwrap();
    let huge = Ask { state: json!("x".repeat(inspan::typesafe::MAX_BODY_BYTES)), ..noul() };
    let (mock, answered) = ask_mock(vec![ok(noul_answer())], &enabled(dir.path()), &huge).await;
    assert_eq!(answered, Err(TypesafeError::TooLarge));
    assert_eq!(mock.requests(), 0);
}

#[derive(Clone, Default)]
pub(crate) struct Logs(pub(crate) Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn logs_hold_only_model_kinds_size_status_and_latency() {
    let dir = tempfile::tempdir().unwrap();
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    // With one live dispatcher, tracing sets a callsite's interest from whichever test thread hits it first.
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    let config = enabled(dir.path());
    let (_, answered) = ask_mock(vec![ok(noul_answer())], &config, &noul()).await;
    answered.unwrap();
    let echo = status(400, json!({ "detail": format!("{MARKER} private state text") }));
    let (_, answered) = ask_mock(vec![echo], &config, &noul()).await;
    answered.unwrap_err();
    let misused = Ask { model: Some(MARKER.into()), ..noul() };
    let (mock, answered) = ask_mock(vec![ok(noul_answer())], &config, &misused).await;
    assert!(matches!(answered, Err(TypesafeError::Invalid { .. })) && mock.requests() == 0);
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    no_marker("the log", &text);
    assert!(text.contains("typesafe call"), "{text}");
    assert!(text.contains("model=jev-1.16.0") && text.contains("kinds=noul") && text.contains("status=200"), "{text}");
    assert!(text.contains("outcome=\"invalid\"") || text.contains("outcome=invalid"), "{text}");
    for private in ["private_question", "private state text", "Is it billing?", "0.98"] {
        assert!(!text.contains(private), "the log shows {private}: {text}");
    }
}

#[tokio::test]
async fn the_in_process_call_makes_no_t3_call_and_counts_usage() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config { typesafe: enabled(dir.path()), ..Config::default() };
    let h = H::build(Vec::new(), config);
    let unanswered = Reply::Json(
        200,
        json!({ "model": "jev-1.16.0", "answers": {}, "usage": { "input_tokens": 120, "output_tokens": 12 } }),
        Vec::new(),
    );
    let (mock, base) = start(vec![ok(noul_answer()), status(401, json!({})), unanswered]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    let before = h.fake.calls();

    let answered = h.app.wf.typesafe_ask(noul()).await.unwrap();
    assert_eq!(answered.answers["private_question"], Answer::Noul { noul: 0.98 });
    assert_eq!(h.app.wf.typesafe_ask(noul()).await, Err(TypesafeError::Unauthorized));
    assert!(matches!(h.app.wf.typesafe_ask(noul()).await, Err(TypesafeError::BadResponse { .. })));
    let invalid = Ask { questions: BTreeMap::new(), ..noul() };
    assert!(matches!(h.app.wf.typesafe_ask(invalid).await, Err(TypesafeError::Invalid { .. })));
    assert_eq!(h.fake.calls(), before, "no T3 call");
    assert_eq!(mock.requests(), 3);

    let usage = h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!(usage.calls, 3, "a request refused before sending costs nothing and is not counted");
    assert_eq!((usage.input_tokens, usage.output_tokens), (240, 24), "a rejected answer still bills");
    let outcomes = [("ok", 1), ("unauthorized", 1), ("bad_response", 1)].map(|(o, n)| (o.to_string(), n));
    assert_eq!(usage.outcomes, outcomes.into());
    assert_eq!(usage.models, [("jev-1.16.0".to_string(), 3)].into());
    let calls = h.app.store.api_calls("typesafe", None).unwrap();
    assert!(calls.iter().all(|c| c.at == crate::common::T0), "{calls:?}");
    no_marker("the usage record", &format!("{calls:?}"));
}

#[tokio::test]
async fn a_disabled_service_counts_nothing() {
    let h = H::new();
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    assert_eq!(h.app.wf.typesafe_ask(noul()).await, Err(TypesafeError::Disabled));
    assert_eq!(mock.requests(), 0);
    assert_eq!(h.app.wf.api_usage("typesafe", None).unwrap().calls, 0);
}

#[tokio::test]
async fn a_reload_switches_the_client_on_in_place() {
    let h = H::new();
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    assert_eq!(h.app.wf.typesafe_ask(noul()).await, Err(TypesafeError::Disabled));
    let path = h.dir.path().join("inspan-config.json");
    let file = json!({ "typesafe": { "enabled": true, "apiKey": key_file(h.dir.path()) } });
    std::fs::write(&path, file.to_string()).unwrap();
    let reloaded = h.app.wf.reload_config().await.unwrap();
    assert!(reloaded.restart.is_empty(), "{:?}", reloaded.restart);
    h.app.wf.typesafe_ask(noul()).await.unwrap();
    assert_eq!(mock.requests(), 1);
}

#[test]
fn config_set_refuses_a_literal_key_without_echoing_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let doc = Document::read(&path).unwrap();
    for value in [json!(MARKER), json!(format!("Bearer ${{env:K}} {MARKER}"))] {
        let edit = Edit::Set { path: field::parse("typesafe.apiKey").unwrap(), value };
        let rejected = doc.edit(&[edit]).unwrap_err();
        assert_eq!(rejected.errors[0].field, "typesafe.apiKey");
        no_marker("config set", &format!("{rejected} {rejected:?}"));
    }
    let edit = Edit::Set { path: field::parse("typesafe.apiKey").unwrap(), value: json!("${env:TYPESAFE_API_KEY}") };
    doc.edit(&[edit]).unwrap().save().unwrap();
    assert_eq!(Config::load(&path).unwrap().typesafe.api_key.as_deref(), Some("${env:TYPESAFE_API_KEY}"));
}

#[tokio::test]
async fn the_settings_save_refuses_a_literal_key_and_the_view_masks_one() {
    let h = H::new();
    let path = h.dir.path().join("inspan-config.json");
    let revision = h.app.wf.settings().await.unwrap().revision;
    let body = json!({ "revision": revision, "file": { "typesafe": { "enabled": true, "apiKey": MARKER } } });
    let error = h.app.wf.save_settings(serde_json::from_value(body).unwrap()).await.unwrap_err();
    no_marker("the settings save", &format!("{error:#} {error:?}"));
    assert!(!path.exists(), "nothing was written");

    std::fs::write(&path, json!({ "typesafe": { "apiKey": MARKER } }).to_string()).unwrap();
    let view = h.app.wf.settings().await.unwrap();
    let shown = serde_json::to_string(&view).unwrap();
    no_marker("the settings view", &shown);
    assert_eq!(view.errors[0].field, "typesafe.apiKey");
    assert_eq!(view.file.unwrap()["typesafe"]["apiKey"], "[redacted]");

    let hidden = format!(r#"{{"typesafe": {{"apiKey": "{MARKER}", "apiKey": "${{env:TYPESAFE_API_KEY}}"}}}}"#);
    std::fs::write(&path, &hidden).unwrap();
    let view = h.app.wf.settings().await.unwrap();
    no_marker("the settings view", &serde_json::to_string(&view).unwrap());
    assert_eq!(view.errors[0].field, "typesafe.apiKey");
    let error = Config::load(&path).unwrap_err();
    no_marker("the config load", &format!("{error:#} {error:?}"));
    assert_eq!(field::of(&error), "typesafe.apiKey");
    let rejected = Document::read(&path).unwrap().replace(hidden).unwrap_err();
    no_marker("the config editor", &format!("{rejected} {rejected:?}"));
    assert_eq!(rejected.errors[0].field, "typesafe.apiKey");
}

#[test]
fn config_debug_shows_the_reference_never_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config { typesafe: enabled(dir.path()), ..Config::default() };
    let shown = format!("{config:?} {}", serde_json::to_string(&config).unwrap());
    no_marker("the config", &shown);
    assert!(shown.contains("${file:"));
}
