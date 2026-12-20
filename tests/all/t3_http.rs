use std::collections::HashMap;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use inspan::clock::SystemClock;
use inspan::store::Store;
use inspan::t3::{T3Client, T3Error};
use inspan::t3_http::HttpT3;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Default)]
struct Fake {
    challenge: String,
    issued: Vec<String>,
    rejected: Vec<String>,
    mcp_headers: Vec<(String, Option<String>, Option<String>)>,
    sent: Vec<String>,
    stall: Option<&'static str>,
    slow_initialize: Option<std::time::Duration>,
    err_arrived: Option<Arc<tokio::sync::Notify>>,
    err_release: Option<Arc<tokio::sync::Notify>>,
    fail_init_echo_auth: bool,
    reject_once_on_tool: Option<&'static str>,
}

type S = Arc<Mutex<Fake>>;

async fn register(Json(body): Json<Value>) -> Json<Value> {
    assert!(body["client_name"].as_str().unwrap().starts_with("inspan@"));
    Json(json!({"client_id": "client-1"}))
}

async fn decision(State(s): State<S>, Json(body): Json<Value>) -> Json<Value> {
    assert_eq!(body["decision"]["code"], "PAIR-CODE");
    assert_eq!(body["decision"]["access"], "full-access");
    let a = &body["authorization"];
    assert_eq!(a["code_challenge_method"], "S256");
    s.lock().unwrap().challenge = a["code_challenge"].as_str().unwrap().into();
    Json(json!({"redirectTo": format!("http://127.0.0.1/callback?code=AUTH&state={}", a["state"].as_str().unwrap())}))
}

async fn token(State(s): State<S>, Form(f): Form<HashMap<String, String>>) -> Response {
    let mut st = s.lock().unwrap();
    let want = URL_SAFE_NO_PAD.encode(Sha256::digest(f["code_verifier"].as_bytes()));
    if want != st.challenge || f["code"] != "AUTH" || f["grant_type"] != "authorization_code" {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
    }
    let tok = format!("tok-{}", st.issued.len() + 1);
    st.issued.push(tok.clone());
    Json(json!({"access_token": tok, "token_type": "Bearer", "expires_in": 2592000})).into_response()
}

async fn mcp(State(s): State<S>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let tok = auth.strip_prefix("Bearer ").unwrap_or("").to_string();
    {
        let mut st = s.lock().unwrap();
        if !st.issued.contains(&tok) || st.rejected.contains(&tok) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if body["method"] == "tools/call" && st.reject_once_on_tool.is_some_and(|t| body["params"]["name"] == t) {
            st.reject_once_on_tool = None;
            st.rejected.push(tok.clone());
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let sid = headers.get("mcp-session-id").and_then(|v| v.to_str().ok()).map(String::from);
        let ver = headers.get("mcp-protocol-version").and_then(|v| v.to_str().ok()).map(String::from);
        st.mcp_headers.push((body["method"].as_str().unwrap_or("").into(), sid, ver));
    }
    let stalled = {
        let mut st = s.lock().unwrap();
        let hit = st.stall.is_some_and(|m| body["method"] == m);
        if hit {
            st.stall = None;
        }
        hit
    };
    if stalled {
        std::future::pending::<()>().await;
    }
    let slow = if body["method"] == "initialize" { s.lock().unwrap().slow_initialize.take() } else { None };
    if let Some(d) = slow {
        tokio::time::sleep(d).await;
    }
    let Some(id) = body.get("id").cloned() else { return StatusCode::ACCEPTED.into_response() };
    match body["method"].as_str().unwrap() {
        "initialize" => {
            let fail_init = {
                let mut st = s.lock().unwrap();
                let fail = st.fail_init_echo_auth;
                st.fail_init_echo_auth = false;
                fail
            };
            if fail_init {
                return Json(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {"code": -32000, "message": format!("{}{auth}", "x".repeat(232))}
                }))
                .into_response();
            }
            (
                [("mcp-session-id", "sess-1"), ("content-type", "application/json")],
                json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": "2025-06-18"}}).to_string(),
            )
                .into_response()
        }
        "tools/list" => {
            Json(json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [{"name": "t3_thread_list"}]}})).into_response()
        }
        "tools/call" => {
            let name = body["params"]["name"].as_str().unwrap();
            if name == "t3_thread_send" {
                let to = body["params"]["arguments"]["threadId"].as_str().unwrap_or("").to_string();
                s.lock().unwrap().sent.push(to);
            }
            if name == "http_err_after_rotate" {
                let (arrived, release) = {
                    let st = s.lock().unwrap();
                    (st.err_arrived.clone(), st.err_release.clone())
                };
                if let (Some(a), Some(r)) = (arrived, release) {
                    a.notify_one();
                    r.notified().await;
                }
                return (StatusCode::INTERNAL_SERVER_ERROR, format!("boom {auth}")).into_response();
            }
            let result = match name {
                "boom" => json!({"isError": true, "content": [{"type": "text", "text": format!("bad header {auth}")}]}),
                "boom_long" => {
                    json!({"isError": true, "content": [{"type": "text", "text": format!("{}{auth}", "x".repeat(990))}]})
                }
                "t3_thread_launch_status" => json!({
                    "structuredContent": {"status": "rejected", "error": "rejected Bearer tok-2"},
                    "content": []
                }),
                "t3_thread_launch" => json!({
                    "structuredContent": {
                        "threadId": "mcp:launch:after-401",
                        "link": "t3-thread://after-401",
                        "status": "running",
                    },
                    "content": []
                }),
                "t3_project_list" => json!({
                    "structuredContent": {
                        "projects": [{"id": "p1", "title": "widgets", "workspaceRoot": "/tmp"}],
                        "nextCursor": null,
                    },
                    "content": []
                }),
                "t3_thread_list" => json!({
                    "structuredContent": {
                        "threads": [],
                        "nextCursor": null,
                        "total": 0,
                    },
                    "content": []
                }),
                "orchestrator_capabilities" => json!({
                    "structuredContent": {
                        "providers": [
                            inspan::fake::provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
                        ],
                    },
                    "content": []
                }),
                "text" => json!({"content": [{"type": "text", "text": "{\"n\": 2}"}]}),
                _ => json!({"structuredContent": {"echo": body["params"]}, "content": []}),
            };
            let payload = json!({"jsonrpc": "2.0", "id": id, "result": result});
            ([("content-type", "text/event-stream")], format!("event: message\ndata: {payload}\n\n")).into_response()
        }
        _ => Json(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "nope"}})).into_response(),
    }
}

#[tokio::test]
async fn oauth_session_calls_reauth_and_revoke() {
    if std::env::var_os("INSPAN_T3_HTTP_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(&home.path().join("state")).unwrap();
        let label = inspan::t3_http::instance_label(store.path());
        let legacy = label.replacen("inspan@", "t3-codemode@", 1);
        drop(store);
        let log = home.path().join("t3.log");
        let bin = std::path::PathBuf::from(env!("CARGO_BIN_EXE_inspan-fake-mcp"));
        let list = json!([
            {"sessionId": "old", "client": {"label": "t3-codemode"}, "issuedAt": "2026-11-01T00:00:00.000Z"},
            {"sessionId": "mine-old", "client": {"label": label}, "issuedAt": "2026-11-10T00:00:00.000Z"},
            {"sessionId": "legacy-mine", "client": {"label": legacy}, "issuedAt": "2026-11-18T00:00:00.000Z"},
            {"sessionId": "sibling", "client": {"label": "inspan@deadbeef"}, "issuedAt": "2026-11-17T00:00:00.000Z"},
            {"sessionId": "new", "client": {"label": label}, "issuedAt": "2026-11-17T00:00:00.000Z"},
            {"sessionId": "other", "client": {"label": "T3 Code Desktop"}, "issuedAt": "2026-11-16T00:00:00.000Z"}
        ]);
        let out = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "t3_http::oauth_session_calls_reauth_and_revoke", "--nocapture"])
            .env("INSPAN_T3_HTTP_CHILD", "1")
            .env("FAKE_T3_LOG", &log)
            .env("FAKE_T3_SESSIONS", list.to_string())
            .env("T3CODE_HOME", home.path())
            .env("INSPAN_T3_BIN", &bin)
            .env_remove("INSPAN_T3_ORIGIN")
            .output()
            .await
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}{stderr}");
        return;
    }

    let state: S = Arc::new(Mutex::new(Fake::default()));
    let app = Router::new()
        .route("/oauth/mcp/register", post(register))
        .route("/oauth/mcp/decision", post(decision))
        .route("/oauth/mcp/token", post(token))
        .route("/mcp", post(mcp))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let home = std::path::PathBuf::from(std::env::var_os("T3CODE_HOME").unwrap());
    let log = std::path::PathBuf::from(std::env::var_os("FAKE_T3_LOG").unwrap());
    std::fs::create_dir_all(home.join("userdata")).unwrap();
    std::fs::write(
        home.join("userdata/server-runtime.json"),
        json!({"origin": format!("http://127.0.0.1:{port}"), "pid": 999999999u64}).to_string(),
    )
    .unwrap();
    let store = Arc::new(Store::open(&home.join("state")).unwrap());
    let label = inspan::t3_http::instance_label(store.path());

    let t3 = HttpT3::new(store.clone(), Arc::new(SystemClock));
    let r = t3.call("t3_thread_read", json!({"threadId": "x"})).await.unwrap();
    assert_eq!(r["echo"]["name"], "t3_thread_read");
    assert_eq!(r["echo"]["arguments"], json!({"threadId": "x"}));
    assert_eq!(t3.call("text", json!({})).await.unwrap(), json!({"n": 2}));
    assert_eq!(t3.list_tools().await.unwrap().len(), 1);

    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains(&format!("auth pairing create --ttl 5m --label {label} --json --scope orchestration:read")),
        "{calls}"
    );
    assert!(calls.contains("auth session revoke mine-old"), "{calls}");
    assert!(calls.contains("auth session revoke legacy-mine"), "{calls}");
    assert!(
        !calls.contains("revoke new")
            && !calls.contains("revoke other")
            && !calls.contains("revoke sibling")
            && !calls.lines().any(|l| l.contains("revoke old") && !l.contains("mine-old")),
        "{calls}"
    );

    {
        let st = state.lock().unwrap();
        assert_eq!(st.mcp_headers[0], ("initialize".into(), None, Some("2025-06-18".into())));
        assert!(st.mcp_headers[1..].iter().all(|(_, sid, _)| sid.as_deref() == Some("sess-1")), "{:?}", st.mcp_headers);
    }
    assert_eq!(store.token_get().unwrap().unwrap().access_token, "tok-1");
    assert!(t3.status().connected);
    assert!(t3.status().token_expires_at.is_some());

    let again = HttpT3::new(store.clone(), Arc::new(SystemClock));
    again.call("echo", json!({})).await.unwrap();
    assert_eq!(state.lock().unwrap().issued.len(), 1, "a fresh stored token is reused");
    let ns1 = again.session_id().expect("active session namespace before renewal");
    assert!(!ns1.contains("tok-1"), "session_id must not expose the bearer token: {ns1}");

    state.lock().unwrap().rejected.push("tok-1".into());
    let mut dispatches = Vec::new();
    again
        .call_checked("echo", json!({"clientRequestId":"req-1"}), &mut |namespace, thread| {
            assert!(thread.is_none(), "an opaque session cannot predict a thread ID");
            dispatches.push(namespace.unwrap());
            true
        })
        .await
        .unwrap();
    assert_eq!(state.lock().unwrap().issued, ["tok-1", "tok-2"]);
    assert_eq!(store.token_get().unwrap().unwrap().access_token, "tok-2");
    assert_eq!(store.token_get().unwrap().unwrap().client_id, "client-1", "registration client_id stayed fixed");
    let ns2 = again.session_id().expect("active session namespace after renewal");
    assert_ne!(ns1, ns2, "renewing the OAuth session must change session_id even with the same client_id");
    assert_eq!(dispatches, [ns1.clone(), ns2.clone()]);
    assert!(!ns2.contains("tok-2"), "session_id must not expose the renewed bearer token: {ns2}");
    let reloaded = HttpT3::new(store.clone(), Arc::new(SystemClock));
    assert_eq!(reloaded.session_id().as_deref(), Some(ns2.as_str()));

    match again.call("boom", json!({})).await {
        Err(T3Error::Tool(m)) => {
            assert!(m.starts_with("boom: bad header Bearer [redacted]"), "{m}");
            assert!(!m.contains("tok-2"));
        }
        other => panic!("{other:?}"),
    }
    match again.call("boom_long", json!({})).await {
        Err(T3Error::Tool(m)) => {
            assert!(m.contains("Bearer [re"), "expected redacted prefix at 1000-char cutoff: {m}");
            assert!(
                !m.contains("Bearer to") && !m.contains("tok-2"),
                "token straddling truncation boundary leaked: {m}"
            );
        }
        other => panic!("{other:?}"),
    }

    // Concurrent token rotation while an HTTP error echoing the old bearer is in flight.
    let arrived = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    {
        let mut st = state.lock().unwrap();
        st.err_arrived = Some(arrived.clone());
        st.err_release = Some(release.clone());
    }
    let old_req = again.call("http_err_after_rotate", json!({}));
    let rotate = async {
        arrived.notified().await;
        let renewed = again.force_acquire().await.unwrap();
        assert_eq!(renewed.access_token, "tok-3");
        release.notify_one();
    };
    let (err_res, ()) = tokio::join!(old_req, rotate);
    let err_msg = err_res.unwrap_err().to_string();
    assert!(err_msg.contains("Bearer [redacted]"), "old bearer must be redacted in error: {err_msg}");
    assert!(!err_msg.contains("tok-2"), "old bearer leaked in error: {err_msg}");
    let last_err = again.status().last_error.unwrap_or_default();
    assert!(!last_err.contains("tok-2"), "old bearer leaked into T3Status.last_error: {last_err}");

    // MCP initialize error echoing the active bearer across the 300-char cutoff must redact before truncating.
    state.lock().unwrap().fail_init_echo_auth = true;
    let init_err = again.call("echo", json!({})).await.unwrap_err().to_string();
    assert!(init_err.contains("Bearer [re"), "expected redacted prefix at 300-char init cutoff: {init_err}");
    assert!(!init_err.contains("Bearer to") && !init_err.contains("tok-3"), "bearer leaked in init error: {init_err}");
    let init_last = again.status().last_error.unwrap_or_default();
    assert!(
        !init_last.contains("Bearer to") && !init_last.contains("tok-3"),
        "bearer leaked in last_error: {init_last}"
    );

    // Rotated previous bearer (tok-2) is also redacted in structured launch_status Rejected reasons.
    let harness = inspan::harness::T3CodeHarness::new(Arc::new(again));
    assert_eq!(
        inspan::harness::Harness::launch_status(&harness, "req-rot").await.unwrap(),
        inspan::harness::LaunchStatus::Rejected(Some("rejected Bearer [redacted]".into()))
    );

    let claims = json!({"v":1,"kind":"session","sub":"mcp-client","sid":"12345678-1111-4444-8888-123456789abc"});
    let mut session = store.token_get().unwrap().unwrap();
    session.access_token = format!("{}.fixture", URL_SAFE_NO_PAD.encode(claims.to_string()));
    state.lock().unwrap().issued.push(session.access_token.clone());
    store.token_set(&session).unwrap();
    let client = HttpT3::new(store, Arc::new(SystemClock));
    let mut expected = None;
    client
        .call_checked("echo", json!({"clientRequestId":"req-1"}), &mut |_, thread| {
            expected = thread;
            true
        })
        .await
        .unwrap();
    assert_eq!(client.expected_launch_id("req-1"), expected);
    assert_eq!(
        expected.as_deref(),
        Some("mcp:launch:06dc9801c6f6f374d21837c9058290ce98f9abf65a48b719a9e97ffd8b33b7ff")
    );
}

fn fake_t3(state: S) -> Router {
    Router::new()
        .route("/oauth/mcp/register", post(register))
        .route("/oauth/mcp/decision", post(decision))
        .route("/oauth/mcp/token", post(token))
        .route("/mcp", post(mcp))
        .with_state(state)
}

fn t3_listener(socket: &TcpListener) -> tokio::net::TcpListener {
    tokio::net::TcpListener::from_std(socket.try_clone().unwrap()).unwrap()
}

async fn while_t3_is_down<T>(socket: &TcpListener, check: impl Future<Output = T>) -> T {
    let listener = t3_listener(socket);
    tokio::pin!(check);
    loop {
        tokio::select! {
            result = &mut check => return result,
            connection = listener.accept() => drop(connection.unwrap()),
        }
    }
}

fn t3_up(socket: &TcpListener, state: S) -> tokio::runtime::Runtime {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let listener = {
        let _enter = rt.enter();
        t3_listener(socket)
    };
    rt.spawn(async move {
        axum::serve(listener, fake_t3(state)).await.unwrap();
    });
    rt
}

async fn until(what: &str, deadline: std::time::Duration, mut ok: impl FnMut() -> bool) -> std::time::Duration {
    let start = std::time::Instant::now();
    while !ok() {
        assert!(start.elapsed() < deadline, "{what} not reached in {deadline:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    start.elapsed()
}

async fn in_child(test: &str) -> bool {
    if std::env::var_os("INSPAN_T3_HTTP_CHILD").is_some() {
        return true;
    }
    let home = tempfile::tempdir().unwrap();
    let out = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("INSPAN_T3_HTTP_CHILD", "1")
        .env("T3CODE_HOME", home.path())
        .env("HOME", home.path())
        .env_remove("INSPAN_T3_ORIGIN")
        .env_remove("INSPAN_T3_BIN")
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}{stderr}");
    false
}

fn t3_runtime_socket() -> TcpListener {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let port = socket.local_addr().unwrap().port();
    let home = std::path::PathBuf::from(std::env::var_os("T3CODE_HOME").unwrap());
    std::fs::create_dir_all(home.join("userdata")).unwrap();
    std::fs::write(
        home.join("userdata/server-runtime.json"),
        json!({"origin": format!("http://127.0.0.1:{port}"), "pid": 999999999u64}).to_string(),
    )
    .unwrap();
    socket
}

fn signed_in_app() -> (TcpListener, Arc<Store>, Arc<inspan::app::App>) {
    use inspan::fake::{FakeDesktop, FakeGitHub, FakeGitLab, FakeRemotes, FakeTailscale};
    use inspan::store::StoredToken;

    let socket = t3_runtime_socket();
    let home = std::path::PathBuf::from(std::env::var_os("T3CODE_HOME").unwrap());
    let store = Arc::new(Store::open(&home.join("state")).unwrap());
    store
        .token_set(&StoredToken {
            access_token: "tok-1".into(),
            client_id: "client-1".into(),
            expires_at: "2099-01-01T00:00:00.000Z".into(),
            obtained_at: "2026-11-28T00:00:00.000Z".into(),
        })
        .unwrap();
    let app = inspan::app::App::with_forges(
        inspan::config::Config::default(),
        store.clone(),
        Arc::new(HttpT3::new(store.clone(), Arc::new(SystemClock))),
        Arc::new(SystemClock),
        Arc::new(FakeRemotes::default()),
        Arc::new(FakeGitHub::default()),
        Arc::new(FakeGitLab::default()),
        Arc::new(FakeDesktop::default()),
        Arc::new(FakeTailscale::default()),
    );
    (socket, store, app)
}

#[tokio::test]
async fn reconnects_when_t3_starts_after_inspan_and_restarts() {
    use inspan::connect::{self, Retry};
    use std::time::Duration;

    if !in_child("t3_http::reconnects_when_t3_starts_after_inspan_and_restarts").await {
        return;
    }
    let (socket, store, app) = signed_in_app();
    store.outbox_push("mcp:launch:1", "hello", "m1", "2026-11-28T00:00:00.000Z").unwrap();
    let state: S = Arc::new(Mutex::new(Fake { issued: vec!["tok-1".into()], ..Fake::default() }));

    let retry = Retry { first: Duration::from_millis(50), max: Duration::from_millis(250) };
    inspan::watcher::spawn(app.clone());
    connect::spawn(app.clone(), retry);
    let banner = || app.wf.service_view()["t3"].clone();

    while_t3_is_down(&socket, async {
        until("a failed first attempt", Duration::from_secs(5), || {
            banner()["lastError"].as_str().is_some_and(|e| e.contains("T3 is unreachable"))
        })
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    })
    .await;
    assert_eq!(banner()["connected"], false);
    assert_eq!(store.outbox_all().unwrap().len(), 1, "the failed delivery stays queued");

    let first = t3_up(&socket, state.clone());
    let took = until("reconnect", Duration::from_secs(5), || banner()["connected"] == true).await;
    assert!(took < retry.max + Duration::from_millis(500), "reconnected after {took:?}");
    assert_eq!(banner()["lastError"], Value::Null);
    assert!(app.catalog().t3_names.iter().any(|n| n == "t3_thread_list"));
    until("the queued delivery", Duration::from_secs(5), || store.outbox_all().unwrap().is_empty()).await;
    assert!(state.lock().unwrap().sent.contains(&"mcp:launch:1".to_string()));

    tokio::task::spawn_blocking(move || drop(first)).await.unwrap();
    let read = || app.t3.call("t3_thread_read", json!({"threadId": "x"}));
    let err = while_t3_is_down(&socket, read()).await.unwrap_err();
    assert!(err.message().contains("T3 is unreachable"), "{}", err.message());
    assert_eq!(banner()["connected"], false);
    store.outbox_push("mcp:launch:2", "again", "m2", "2026-11-28T00:00:00.000Z").unwrap();

    let second = t3_up(&socket, state.clone());
    let took = until("reconnect after a T3 restart", Duration::from_secs(5), || banner()["connected"] == true).await;
    assert!(took < retry.max * 2 + Duration::from_millis(500), "reconnected after {took:?}");
    until("the delivery queued while T3 restarted", Duration::from_secs(5), || store.outbox_all().unwrap().is_empty())
        .await;
    assert!(state.lock().unwrap().sent.contains(&"mcp:launch:2".to_string()));

    let next = t3_runtime_socket();
    tokio::task::spawn_blocking(move || drop(second)).await.unwrap();
    let moved = t3_up(&next, state.clone());
    while_t3_is_down(&socket, read()).await.expect("the first call after T3 moves ports");
    moved.shutdown_background();
}

async fn recovers_from_a_stalled(method: &'static str, slow_initialize: Option<std::time::Duration>) {
    use inspan::connect::{self, Retry};
    use std::time::Duration;

    let (socket, store, app) = signed_in_app();
    store.outbox_push("mcp:launch:1", "hello", "m1", "2026-11-28T00:00:00.000Z").unwrap();
    let state: S = Arc::new(Mutex::new(Fake {
        issued: vec!["tok-1".into()],
        stall: Some(method),
        slow_initialize,
        ..Fake::default()
    }));
    let server = t3_up(&socket, state.clone());
    let retry = Retry { first: Duration::from_millis(50), max: Duration::from_millis(250) };
    inspan::watcher::spawn(app.clone());
    connect::spawn(app.clone(), retry);

    let took = until("recovery from a stalled handshake", Duration::from_secs(20), || app.t3.status().connected).await;
    assert!(took < Duration::from_secs(10) + retry.max + Duration::from_secs(2), "recovered after {took:?}");
    until("the queued delivery", Duration::from_secs(5), || store.outbox_all().unwrap().is_empty()).await;
    assert!(state.lock().unwrap().sent.contains(&"mcp:launch:1".to_string()));
    server.shutdown_background();
}

#[tokio::test]
async fn recovers_when_t3_never_answers_initialize() {
    if in_child("t3_http::recovers_when_t3_never_answers_initialize").await {
        recovers_from_a_stalled("initialize", None).await;
    }
}

#[tokio::test]
async fn recovers_when_t3_never_answers_initialized() {
    if in_child("t3_http::recovers_when_t3_never_answers_initialized").await {
        recovers_from_a_stalled("notifications/initialized", Some(std::time::Duration::from_secs(6))).await;
    }
}

#[tokio::test]
async fn voice_session_is_lazy_stored_refreshed_rotated_and_redacted() {
    use inspan::clock::FakeClock;

    if std::env::var_os("INSPAN_T3_HTTP_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(&home.path().join("state")).unwrap();
        let mcp_label = inspan::t3_http::instance_label(store.path());
        let voice_label = inspan::t3_http::voice_label(store.path());
        let legacy_voice = voice_label.replacen("inspan-voice@", "t3-codemode-voice@", 1);
        drop(store);
        let list = json!([
            {"sessionId": "voice-stale", "client": {"label": voice_label}, "issuedAt": "2026-11-01T00:00:00.000Z"},
            {"sessionId": "voice-legacy", "client": {"label": legacy_voice}, "issuedAt": "2026-11-04T00:00:00.000Z"},
            {"sessionId": "mcp-mine", "client": {"label": mcp_label}, "issuedAt": "2026-11-02T00:00:00.000Z"},
            {"sessionId": "voice-sibling", "client": {"label": "inspan-voice@deadbeef"}, "issuedAt": "2026-11-03T00:00:00.000Z"}
        ]);
        let out = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "t3_http::voice_session_is_lazy_stored_refreshed_rotated_and_redacted", "--nocapture"])
            .env("INSPAN_T3_HTTP_CHILD", "1")
            .env("FAKE_T3_LOG", home.path().join("t3.log"))
            .env("FAKE_T3_SESSIONS", list.to_string())
            .env("T3CODE_HOME", home.path())
            .env("INSPAN_T3_BIN", env!("CARGO_BIN_EXE_inspan-fake-mcp"))
            .env_remove("INSPAN_T3_ORIGIN")
            .output()
            .await
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}{stderr}");
        return;
    }

    let state: S = Arc::new(Mutex::new(Fake::default()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = fake_t3(state.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let origin = format!("http://127.0.0.1:{port}");
    let home = std::path::PathBuf::from(std::env::var_os("T3CODE_HOME").unwrap());
    let log = std::path::PathBuf::from(std::env::var_os("FAKE_T3_LOG").unwrap());
    std::fs::create_dir_all(home.join("userdata")).unwrap();
    std::fs::write(
        home.join("userdata/server-runtime.json"),
        json!({"origin": origin, "pid": 999999999u64}).to_string(),
    )
    .unwrap();
    let store = Arc::new(Store::open(&home.join("state")).unwrap());
    let voice_label = inspan::t3_http::voice_label(store.path());
    let clock = Arc::new(FakeClock::at("2026-12-01T00:00:00.000Z"));
    let calls = || std::fs::read_to_string(&log).unwrap_or_default();
    let issues = || calls().lines().filter(|l| l.starts_with("auth session issue")).count();

    let t3 = HttpT3::new(store.clone(), clock.clone());
    t3.call("echo", json!({})).await.unwrap();
    assert_eq!(issues(), 0, "MCP use mints no voice session: {}", calls());
    assert_eq!(store.voice_token_get().unwrap(), None);

    let v = t3.voice_session().await.unwrap();
    assert_eq!((v.origin.as_str(), v.token.as_str()), (origin.as_str(), "vtok-1"));
    assert!(!format!("{v:?}").contains("vtok-1"));
    assert!(
        calls().contains(&format!(
            "auth session issue --scope orchestration:operate --label {voice_label} --ttl 30d --json"
        )),
        "{}",
        calls()
    );
    let stored = store.voice_token_get().unwrap().unwrap();
    assert_eq!((stored.access_token.as_str(), stored.session_id.as_str()), ("vtok-1", "voice-1"));
    assert!(stored.expires_at.starts_with("2026-12-31T00:00:00"), "{}", stored.expires_at);
    let revoked = |id: &str| calls().lines().any(|l| l == format!("auth session revoke {id}"));
    assert!(revoked("voice-stale") && revoked("voice-legacy"), "{}", calls());
    assert!(!revoked("voice-1") && !revoked("mcp-mine") && !revoked("voice-sibling"), "{}", calls());

    assert_eq!(t3.voice_session().await.unwrap().token, "vtok-1");
    let again = HttpT3::new(store.clone(), clock.clone());
    assert_eq!(again.voice_session().await.unwrap().token, "vtok-1");
    assert_eq!(issues(), 1, "a fresh stored voice session is reused");

    let app = inspan::app::App::new(
        inspan::config::Config::default(),
        store.clone(),
        Arc::new(HttpT3::new(store.clone(), clock.clone())),
        clock.clone(),
    );
    assert_eq!(app.redact("voice vtok-1 mcp tok-1".into()), "voice [redacted] mcp [redacted]");

    let refreshed = t3.voice_session_rejected("vtok-1").await.unwrap();
    assert_eq!(refreshed.token, "vtok-2");
    assert!(revoked("voice-1"), "{}", calls());
    assert_eq!(store.voice_token_get().unwrap().unwrap().access_token, "vtok-2");
    assert_eq!(t3.voice_session_rejected("vtok-1").await.unwrap().token, "vtok-2");
    assert_eq!(again.voice_session_rejected("vtok-1").await.unwrap().token, "vtok-2");
    assert_eq!(issues(), 2, "a stale 401 reuses the session another caller refreshed");
    assert_eq!(t3.redact("vtok-2".into()), "[redacted]");

    clock.set("2026-12-29T00:00:00.000Z");
    assert_eq!(t3.voice_session().await.unwrap().token, "vtok-3");
    assert!(store.voice_token_get().unwrap().unwrap().expires_at.starts_with("2026-12-31"));
    assert!(revoked("voice-2"), "{}", calls());
    assert!(!revoked("voice-3") && !revoked("mcp-mine"), "{}", calls());

    let fail = std::path::PathBuf::from(format!("{}.fail", log.display()));
    std::fs::write(&fail, "").unwrap();
    assert!(t3.voice_session_rejected("vtok-3").await.is_err());
    assert_eq!(store.voice_token_get().unwrap(), None, "a rejected token is dropped even when the mint fails");
    assert!(t3.voice_session().await.is_err(), "a rejected token is never handed out again");
    std::fs::remove_file(&fail).unwrap();
    assert_eq!(t3.voice_session().await.unwrap().token, format!("vtok-{}", issues()));

    assert_eq!(store.token_get().unwrap().unwrap().access_token, "tok-1");
    assert_eq!(state.lock().unwrap().issued, ["tok-1"], "the MCP token is never re-minted for voice");
    t3.call("echo", json!({})).await.unwrap();
}

#[tokio::test]
async fn t3_origin_must_be_loopback_http_or_https() {
    use inspan::store::StoredToken;

    const TEST: &str = "t3_http::t3_origin_must_be_loopback_http_or_https";
    if std::env::var_os("INSPAN_T3_HTTP_CHILD").is_none() {
        for explicit in [None, Some("http://t3.acme.example:3773/")] {
            let home = tempfile::tempdir().unwrap();
            let mut cmd = tokio::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", TEST, "--nocapture"])
                .env("INSPAN_T3_HTTP_CHILD", "1")
                .env("T3CODE_HOME", home.path())
                .env("HOME", home.path())
                .env("INSPAN_T3_BIN", env!("CARGO_BIN_EXE_inspan-fake-mcp"))
                .env("FAKE_T3_LOG", home.path().join("t3.log"))
                .env_remove("INSPAN_T3_ORIGIN");
            if let Some(origin) = explicit {
                cmd.env("INSPAN_T3_ORIGIN", origin);
            }
            let out = cmd.output().await.unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}{stderr}");
        }
        return;
    }

    let home = std::path::PathBuf::from(std::env::var_os("T3CODE_HOME").unwrap());
    std::fs::create_dir_all(home.join("userdata")).unwrap();
    let file = home.join("userdata").join("server-runtime.json");
    let runtime = |origin: &str| std::fs::write(&file, json!({"origin": origin}).to_string()).unwrap();
    let signed_in = Arc::new(Store::open(&home.join("signed-in")).unwrap());
    signed_in
        .token_set(&StoredToken {
            access_token: "tok-1".into(),
            client_id: "client-1".into(),
            expires_at: "2099-01-01T00:00:00.000Z".into(),
            obtained_at: "2026-11-28T00:00:00.000Z".into(),
        })
        .unwrap();
    let signed_out = Arc::new(Store::open(&home.join("signed-out")).unwrap());
    let refusal = |origin: &str, source: &str| {
        format!(
            "inspan refuses {origin} from {source}: it sends its T3 bearer tokens only to a loopback http:// or an https:// origin; point it at a loopback or https:// T3 Code"
        )
    };
    let refuses = async |want: &str| {
        for store in [&signed_in, &signed_out] {
            let t3 = HttpT3::new(store.clone(), Arc::new(SystemClock));
            let st = t3.status();
            assert_eq!((st.connected, st.origin, st.last_error.as_deref()), (false, None, Some(want)));
            let err = t3.call("echo", json!({})).await.unwrap_err();
            assert_eq!(err.message(), want);
            let err = t3.voice_session().await.unwrap_err();
            assert_eq!(err.message(), want);
            let st = t3.status();
            assert_eq!((st.connected, st.origin, st.last_error.as_deref()), (false, None, Some(want)));
        }
        assert_eq!(inspan::t3_http::t3_pid(), None);
        let log = std::fs::read_to_string(home.join("t3.log")).unwrap_or_default();
        assert!(log.is_empty(), "no pairing code was minted for a refused origin: {log}");
    };

    if std::env::var_os("INSPAN_T3_ORIGIN").is_some() {
        runtime("http://127.0.0.1:3773");
        refuses(&refusal("the T3 Code origin http://t3.acme.example:3773", "INSPAN_T3_ORIGIN")).await;
        return;
    }

    for (origin, want) in [
        ("http://127.0.0.1:3773", "http://127.0.0.1:3773"),
        ("http://localhost:3773/", "http://localhost:3773"),
        ("http://[::1]:3773", "http://[::1]:3773"),
        ("https://t3.acme.example", "https://t3.acme.example"),
        ("https://t3.acme.example:8443/", "https://t3.acme.example:8443"),
    ] {
        runtime(origin);
        let t3 = HttpT3::new(signed_in.clone(), Arc::new(SystemClock));
        assert_eq!(t3.status().origin.as_deref(), Some(want), "{origin}");
    }
    for (origin, shown) in [
        ("http://t3.acme.example:3773", "the T3 Code origin http://t3.acme.example:3773"),
        ("http://admin:hunter2@10.0.0.5:3773/", "the T3 Code origin http://10.0.0.5:3773"),
        ("http://0.0.0.0:3773", "the T3 Code origin http://0.0.0.0:3773"),
        ("ftp://t3.acme.example", "a T3 Code origin that is not an http:// or https:// URL"),
    ] {
        runtime(origin);
        refuses(&refusal(shown, &file.display().to_string())).await;
    }
}

#[tokio::test]
async fn t3_redirects_are_not_followed() {
    if !in_child("t3_http::t3_redirects_are_not_followed").await {
        return;
    }
    let hits = Arc::new(Mutex::new(0usize));
    let counted = hits.clone();
    let elsewhere = Router::new().route(
        "/mcp",
        post(move || {
            *counted.lock().unwrap() += 1;
            async { StatusCode::OK }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, elsewhere).await.unwrap() });

    let (socket, store, _) = signed_in_app();
    let redirect = Router::new()
        .route("/mcp", post(move || async move { (StatusCode::TEMPORARY_REDIRECT, [("location", target)]) }));
    let listener = t3_listener(&socket);
    tokio::spawn(async move { axum::serve(listener, redirect).await.unwrap() });

    let t3 = HttpT3::new(store, Arc::new(SystemClock));
    let err = t3.call("echo", json!({})).await.unwrap_err();
    assert!(err.message().contains("HTTP 307"), "{}", err.message());
    assert_eq!(*hits.lock().unwrap(), 0, "inspan followed T3's redirect with its bearer");
}

#[tokio::test]
async fn checked_map_launch_succeeds_across_http_401_reauth() {
    use inspan::config::Config;
    use inspan::fake::{FakeDesktop, FakeGitHub, FakeGitLab, FakeJira, FakeRemotes, FakeTailscale, jira_issue};
    use inspan::store::LaunchStage;

    if std::env::var_os("INSPAN_T3_HTTP_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let log = home.path().join("t3.log");
        let bin = std::path::PathBuf::from(env!("CARGO_BIN_EXE_inspan-fake-mcp"));
        let out = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "t3_http::checked_map_launch_succeeds_across_http_401_reauth", "--nocapture"])
            .env("INSPAN_T3_HTTP_CHILD", "1")
            .env("FAKE_T3_LOG", &log)
            .env("FAKE_T3_SESSIONS", "[]")
            .env("T3CODE_HOME", home.path())
            .env("HOME", home.path())
            .env("INSPAN_T3_BIN", &bin)
            .env_remove("INSPAN_T3_ORIGIN")
            .output()
            .await
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}{stderr}");
        return;
    }
    let socket = t3_runtime_socket();
    let home = std::path::PathBuf::from(std::env::var_os("T3CODE_HOME").unwrap());
    let store = Arc::new(Store::open(&home.join("state")).unwrap());
    let t3 = Arc::new(HttpT3::new(store.clone(), Arc::new(SystemClock)));
    let site = "jira.acme.example";
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": {
            "jira": { "PROJ": { "project": "p1", "site": site } },
            "sites": { site: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
        }
    }))
    .unwrap();
    let app = inspan::app::App::with_forges(
        cfg,
        store.clone(),
        t3.clone(),
        Arc::new(SystemClock),
        Arc::new(FakeRemotes::default()),
        Arc::new(FakeGitHub::default()),
        Arc::new(FakeGitLab::default()),
        Arc::new(FakeDesktop::default()),
        Arc::new(FakeTailscale::default()),
    );
    let jira = Arc::new(FakeJira::default());
    let base = format!("https://{site}");
    let mut parent = jira_issue(&base, "PROJ-1", "Map", "To Do", "new");
    parent["fields"]["description"] = json!("h2. Children\n* PROJ-2\n");
    let mut child = jira_issue(&base, "PROJ-2", "Child", "To Do", "new");
    child["fields"]["description"] = json!("Part of PROJ-1");
    jira.put(site, parent);
    jira.put(site, child);
    jira.put_backlinks(site, "PROJ-1", Vec::new());
    app.wf.set_jira(jira);

    let state: S = Arc::new(Mutex::new(Fake { reject_once_on_tool: Some("t3_thread_launch"), ..Fake::default() }));
    let router = Router::new()
        .route("/oauth/mcp/register", post(register))
        .route("/oauth/mcp/decision", post(decision))
        .route("/oauth/mcp/token", post(token))
        .route("/mcp", post(mcp))
        .with_state(state.clone());
    let listener = t3_listener(&socket);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let preview = app.wf.dispatch("flow.preview", None, json!({"epic": "PROJ-1"})).await.unwrap();
    let ns1 = t3.session_id().expect("tok-1 session namespace");
    assert_eq!(state.lock().unwrap().issued, ["tok-1"]);

    let started = app
        .wf
        .dispatch("flow.start", None, json!({"epic": "PROJ-1", "membership": preview["membership"]}))
        .await
        .unwrap();
    assert_eq!(
        state.lock().unwrap().issued,
        ["tok-1", "tok-2"],
        "first t3_thread_launch POST must trigger HTTP 401 reauth: {started:#}"
    );
    let ns2 = t3.session_id().expect("tok-2 session namespace");
    assert_ne!(ns1, ns2);
    let after = store.pending_all().unwrap().into_iter().find(|p| p.label == "PROJ-2").unwrap();
    assert_eq!(after.thread.as_deref(), Some("mcp:launch:after-401"), "{started:#}");
    assert_eq!(after.launch.stage, Some(LaunchStage::AwaitingJoin));
    assert!(!after.launch.awaiting_post);
    let seq = store.flow_runs().unwrap()[0].0;
    let run: Value = serde_json::from_str(&store.flow_run_get(seq).unwrap().unwrap()).unwrap();
    assert_eq!(run["jira"][0]["launched"], true, "{run:#}");
    assert_eq!(run["jira"][0]["thread"], "mcp:launch:after-401", "{run:#}");
    assert!(run["jira"][0].get("intent").is_none(), "{run:#}");
}
