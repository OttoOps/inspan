use std::collections::BTreeMap;
use std::future::IntoFuture;
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{MatchedPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::Instant;

use crate::app::App;
use crate::config::parse_host_header;
use crate::config_edit::Document;
use crate::wf_slots::Reported;
use crate::{mcp, web};

pub const THREAD_HEADER: &str = "x-t3-thread";
/// Only the inspan CLI sends this header. A web page can't add it to a request without a preflight, which fails here.
pub const CLI_HEADER: &str = "x-inspan-cli";

pub const PROXY_HEADERS: &[&str] = &[
    "tailscale-user-login",
    "x-forwarded-host",
    "x-forwarded-for",
    "x-forwarded-proto",
    "x-forwarded-port",
    "forwarded",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    Local,
    Remote,
}

fn session_id() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SingleHeader<'a> {
    Missing,
    Present(&'a str),
    Invalid,
}

pub fn single_header<'a>(headers: &'a HeaderMap, name: &str) -> SingleHeader<'a> {
    let mut all = headers.get_all(name).iter();
    let Some(first) = all.next() else {
        return SingleHeader::Missing;
    };
    if all.next().is_some() {
        return SingleHeader::Invalid;
    }
    match first.to_str() {
        Ok(s) => SingleHeader::Present(s),
        Err(_) => SingleHeader::Invalid,
    }
}

pub fn has_proxy_headers(headers: &HeaderMap) -> bool {
    PROXY_HEADERS.iter().any(|name| headers.contains_key(*name))
}

fn is_loopback_name(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

pub fn is_own_loopback_host_str(raw: &str, port: u16) -> bool {
    let Some((host, parsed_port)) = parse_host_header(raw) else {
        return false;
    };
    is_loopback_name(&host) && parsed_port == Some(port)
}

pub fn is_own_loopback_host(headers: &HeaderMap, port: u16) -> bool {
    matches!(single_header(headers, header::HOST.as_str()), SingleHeader::Present(host) if is_own_loopback_host_str(host, port))
}

pub fn classify_request(headers: &HeaderMap, port: u16) -> RequestKind {
    if !has_proxy_headers(headers) && is_own_loopback_host(headers, port) {
        RequestKind::Local
    } else {
        RequestKind::Remote
    }
}

fn local_origin(headers: &HeaderMap) -> bool {
    let origin = match single_header(headers, header::ORIGIN.as_str()) {
        SingleHeader::Present(o) => o,
        SingleHeader::Missing => return true,
        SingleHeader::Invalid => return false,
    };
    let Some(rest) = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")) else {
        return false;
    };
    parse_host_header(rest).is_some_and(|(host, _)| is_loopback_name(&host))
}

pub fn local_host(headers: &HeaderMap) -> bool {
    let SingleHeader::Present(host) = single_header(headers, header::HOST.as_str()) else {
        return false;
    };
    parse_host_header(host).is_some_and(|(name, _)| is_loopback_name(&name))
}

async fn check_loopback(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let headers = req.headers();
    if has_proxy_headers(headers) {
        return json_response(StatusCode::FORBIDDEN, json!({"error": "proxied requests are refused on this endpoint"}));
    }
    if !local_host(headers) {
        return json_response(StatusCode::FORBIDDEN, json!({"error": "requests must address a loopback host"}));
    }
    if !local_origin(headers) {
        return json_response(StatusCode::FORBIDDEN, json!({"error": "cross-origin requests are refused"}));
    }
    next.run(req).await
}

fn json_response(status: StatusCode, body: Value) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body.to_string()).into_response()
}

async fn post_mcp(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let caller = mcp::caller_from_header(headers.get(THREAD_HEADER).and_then(|v| v.to_str().ok()));
    let reported = Reported::from_header_map(&headers);
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}}),
            );
        }
    };
    let is_init = msg.get("method").and_then(Value::as_str) == Some("initialize");
    let reply = match msg {
        Value::Array(batch) => {
            let mut out = Vec::new();
            for m in batch {
                if let Some(r) = answer(&app, m, caller.as_deref(), &reported).await {
                    out.push(r);
                }
            }
            if out.is_empty() { None } else { Some(Value::Array(out)) }
        }
        m => answer(&app, m, caller.as_deref(), &reported).await,
    };
    let Some(reply) = reply else {
        return StatusCode::ACCEPTED.into_response();
    };
    let mut resp = json_response(StatusCode::OK, reply);
    if is_init && let Ok(v) = HeaderValue::from_str(&session_id()) {
        resp.headers_mut().insert("mcp-session-id", v);
    }
    resp
}

async fn answer(app: &Arc<App>, msg: Value, caller: Option<&str>, reported: &Reported) -> Option<Value> {
    if msg.get("method").and_then(Value::as_str) != Some("tools/call") {
        return mcp::handle_with(app, msg, caller, reported).await;
    }
    let Some(_call) = app.drain.admit() else {
        return msg.get("id").cloned().map(mcp::refused_while_stopping);
    };
    mcp::handle_with(app, msg, caller, reported).await
}

async fn not_allowed() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")], "").into_response()
}

async fn healthz(State(app): State<Arc<App>>) -> Response {
    json_response(StatusCode::OK, app.health_async().await)
}

fn search_param(raw: Option<&str>) -> Option<String> {
    let url = reqwest::Url::parse(&format!("http://localhost/?{}", raw?)).ok()?;
    url.query_pairs().find(|(k, _)| k == "search").map(|(_, v)| v.into_owned()).filter(|v| !v.is_empty())
}

async fn get_capabilities(
    State(app): State<Arc<App>>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let search = search_param(raw.as_deref());
    match app.wf.harness().capabilities(search.as_deref()).await {
        Ok(caps) => json_response(StatusCode::OK, crate::harness::to_json(&caps)),
        Err(e) => json_response(StatusCode::BAD_GATEWAY, json!({"error": app.redact(e.to_string())})),
    }
}

async fn post_slots(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let Some(call) = app.drain.admit() else {
        return json_response(StatusCode::SERVICE_UNAVAILABLE, json!({"error": mcp::STOPPING_ERROR}));
    };
    let caller = mcp::caller_from_header(headers.get(THREAD_HEADER).and_then(|v| v.to_str().ok()));
    if let Some(c) = caller.as_deref() {
        match app.store.read_only_thread(c) {
            Ok(true) => {
                return json_response(
                    StatusCode::FORBIDDEN,
                    json!({"error": "triage and launch resolver scratch threads are read-only; no inspan tool or wf operations are allowed"}),
                );
            }
            Ok(false) => {}
            Err(e) => {
                return json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({"error": app.redact(format!("store: {e}"))}),
                );
            }
        }
    }
    let reported = Reported::from_header_map(&headers);
    let mut args = if body.is_empty() {
        serde_json::Map::new()
    } else {
        match serde_json::from_slice::<Value>(&body) {
            Ok(Value::Object(m)) => m,
            Ok(_) => return json_response(StatusCode::BAD_REQUEST, json!({"error": "expected a JSON object"})),
            Err(e) => return json_response(StatusCode::BAD_REQUEST, json!({"error": format!("parse error: {e}")})),
        }
    };
    let timeout_ms = match args.remove("timeout_ms") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64() {
            Some(ms) => Some(ms),
            None => {
                return json_response(
                    StatusCode::BAD_REQUEST,
                    json!({"error": "timeout_ms must be a non-negative integer"}),
                );
            }
        },
    };
    let slot = match app.acquire_slots_permit().await {
        Ok(p) => p,
        Err(e) => return json_response(StatusCode::SERVICE_UNAVAILABLE, json!({"error": app.redact(e)})),
    };
    let wall = app.wall_limit(timeout_ms);
    let hold: Arc<dyn std::any::Any + Send + Sync> = Arc::new((call, slot));
    let fut = crate::wf_slots::with_blocking_hold(
        Arc::clone(&hold),
        app.wf.slot_call("slots", caller.as_deref(), &reported, Value::Object(args)),
    );
    let resp = match tokio::time::timeout(wall, fut).await {
        Ok(Ok(v)) => json_response(StatusCode::OK, app.redact_value(v)),
        Ok(Err(e)) => json_response(StatusCode::BAD_REQUEST, json!({"error": app.redact(format!("{e:#}"))})),
        Err(_) => json_response(
            StatusCode::GATEWAY_TIMEOUT,
            json!({"error": format!("slot resolution timed out after {} ms", wall.as_millis())}),
        ),
    };
    drop(hold);
    resp
}

#[derive(serde::Deserialize)]
struct ReloadRequest {
    path: String,
}

async fn post_reload(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let Ok(ReloadRequest { path }) = serde_json::from_slice(&body) else {
        return json_response(StatusCode::BAD_REQUEST, json!({"error": "expected {\"path\": \"<config file>\"}"}));
    };
    let asked = Document::location(Path::new(&path));
    let own = Document::location(&app.wf.config_path());
    let workflow =
        app.wf.base_folders().ok().map(|f| (Document::location(&f.config), Document::location(&f.user_config())));
    if own != asked && workflow.as_ref().is_some_and(|(new, read)| *new == asked || *read == asked) {
        return json_response(StatusCode::OK, json!(app.wf.reload_workflow().await));
    }
    if own != asked {
        return json_response(
            StatusCode::CONFLICT,
            json!({
                "error": "this service reads another config file",
                "configPath": own.to_string_lossy(),
                "workflowPath": workflow.map(|(new, _)| new.to_string_lossy().into_owned()),
            }),
        );
    }
    match app.wf.reload_config().await {
        Ok(reloaded) => json_response(StatusCode::OK, json!(reloaded)),
        Err(e) => json_response(StatusCode::UNPROCESSABLE_ENTITY, json!({"error": app.redact(format!("{e:#}"))})),
    }
}

#[derive(serde::Deserialize)]
struct RestartRequest {
    id: String,
}

async fn post_pair_ready(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let Ok(RestartRequest { id }) = serde_json::from_slice(&body) else {
        return json_response(StatusCode::BAD_REQUEST, json!({"error":"missing handoff id"}));
    };
    match app.wf.arm_pair(&id).await {
        Ok(answer) => json_response(StatusCode::OK, json!({"answer": answer})),
        Err(_) => json_response(StatusCode::CONFLICT, json!({"error":"Local changed. Check again before updating."})),
    }
}

async fn post_update_ready(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let Ok(RestartRequest { id }) = serde_json::from_slice(&body) else {
        return json_response(StatusCode::BAD_REQUEST, json!({"error": "expected {\"id\": \"<update id>\"}"}));
    };
    match app.wf.may_restart(&id) {
        Some(answer) => json_response(StatusCode::OK, json!({"answer": answer})),
        None => json_response(StatusCode::CONFLICT, json!({"error": "no automatic update with that id is running"})),
    }
}

/// Refuses anything a browser sent, whatever page it came from, a local one included.
async fn check_cli(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let headers = req.headers();
    let from_browser =
        headers.contains_key(header::ORIGIN) || headers.keys().any(|name| name.as_str().starts_with("sec-fetch-"));
    if from_browser || !matches!(single_header(headers, CLI_HEADER), SingleHeader::Present("1")) {
        return json_response(StatusCode::FORBIDDEN, json!({"error": "only the inspan command line may ask for this"}));
    }
    next.run(req).await
}

#[derive(serde::Deserialize)]
struct UpstreamRequest {
    name: String,
}

struct StopOnDrop(tokio::task::JoinHandle<()>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Answers with JSON lines: `authorize` with the URL to open, then `result`. Closing the connection cancels the sign-in.
async fn post_upstream_login(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let Ok(UpstreamRequest { name }) = serde_json::from_slice(&body) else {
        return json_response(StatusCode::BAD_REQUEST, json!({"error": "expected {\"name\": \"<upstream>\"}"}));
    };
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let task = tokio::spawn(async move {
        let mut stop = app.stopping.subscribe();
        let prompts = tx.clone();
        let announce = move |p: crate::upstream::oauth::Prompt| {
            let _ = prompts.send(json!({
                "event": "authorize", "url": p.url, "redirectUri": p.redirect_uri,
                "expiresInSeconds": p.expires_in.as_secs(),
            }));
        };
        let result = tokio::select! {
            r = app.upstreams.login(&name, announce) => r,
            _ = stop.wait_for(|stopping| *stopping) => Err("the service is stopping; try again once it is back".into()),
        };
        let _ = tx.send(match result {
            Ok(done) => json!({
                "event": "result", "ok": true, "state": done.state, "tools": done.tools,
                "error": done.error.map(|e| app.redact(e)),
            }),
            Err(why) => json!({"event": "result", "ok": false, "error": app.redact(why)}),
        });
    });
    let lines = futures_util::stream::unfold((rx, StopOnDrop(task)), |(mut rx, task)| async move {
        let line = format!("{}\n", rx.recv().await?);
        Some((Ok::<_, std::convert::Infallible>(Bytes::from(line)), (rx, task)))
    });
    let headers = [(header::CONTENT_TYPE, "application/x-ndjson"), (header::CACHE_CONTROL, "no-store")];
    (StatusCode::OK, headers, Body::from_stream(lines)).into_response()
}

async fn post_upstream_logout(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let Ok(UpstreamRequest { name }) = serde_json::from_slice(&body) else {
        return json_response(StatusCode::BAD_REQUEST, json!({"error": "expected {\"name\": \"<upstream>\"}"}));
    };
    match app.upstreams.logout(&name).await {
        Ok(had) => json_response(StatusCode::OK, json!({"signedOut": had})),
        Err(why) => json_response(StatusCode::UNPROCESSABLE_ENTITY, json!({"error": app.redact(why)})),
    }
}

pub fn router(app: Arc<App>, port: u16) -> Router {
    let cli = Router::new()
        .route("/upstream/login", post(post_upstream_login))
        .route("/upstream/logout", post(post_upstream_logout))
        .route_layer(axum::middleware::from_fn(check_cli));
    let loopback = Router::new()
        .route("/mcp", post(post_mcp).get(not_allowed).delete(not_allowed))
        .route("/healthz", get(healthz))
        .route("/reload", post(post_reload))
        .route("/update/ready", post(post_update_ready))
        .route("/update/pair", post(post_pair_ready))
        .route("/capabilities", get(get_capabilities))
        .route("/slots", post(post_slots))
        .merge(cli)
        .route_layer(axum::middleware::from_fn(check_loopback))
        .with_state(app.clone());
    loopback.merge(web::routes(app, port))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grace {
    pub drain: Duration,
    pub close: Duration,
    pub upstreams: Duration,
}

impl Default for Grace {
    fn default() -> Self {
        Grace { drain: Duration::from_secs(40), close: Duration::from_secs(20), upstreams: Duration::from_secs(5) }
    }
}

#[derive(Clone, Default)]
struct Open(Arc<OpenRequests>);

#[derive(Default)]
struct OpenRequests {
    next: AtomicU64,
    held: Mutex<BTreeMap<u64, String>>,
}

impl Open {
    fn held(&self) -> MutexGuard<'_, BTreeMap<u64, String>> {
        self.0.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn enter(&self, what: String) -> Held {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        self.held().insert(id, what);
        Held { open: self.clone(), id }
    }

    fn list(&self) -> Vec<String> {
        self.held().values().cloned().collect()
    }
}

struct Held {
    open: Open,
    id: u64,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.open.held().remove(&self.id);
    }
}

struct HeldBody {
    inner: Body,
    _held: Held,
}

impl HttpBody for HeldBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

async fn hold(State(open): State<Open>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let route = req.extensions().get::<MatchedPath>().map_or("unmatched", MatchedPath::as_str);
    let held = open.enter(format!("{} {route}", req.method()));
    next.run(req).await.map(|inner| Body::new(HeldBody { inner, _held: held }))
}

/// Returns once every connection closes or the default close deadline passes; connection tasks still open then may outlive it.
pub async fn serve(
    app: Arc<App>,
    listener: TcpListener,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    serve_within(app, listener, shutdown, Grace::default()).await.map(drop)
}

pub async fn run(
    app: Arc<App>,
    listener: TcpListener,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
    grace: Grace,
) -> std::io::Result<()> {
    let deadline = serve_within(app.clone(), listener, shutdown, grace).await?;
    let deadline = deadline.unwrap_or_else(|| Instant::now() + grace.close).max(Instant::now() + grace.upstreams);
    app.upstreams.shutdown_by(deadline).await;
    if let Some(unridden) = app.wf.unridden() {
        unridden.shutdown_worker().await;
    }
    Ok(())
}

async fn serve_within(
    app: Arc<App>,
    listener: TcpListener,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
    grace: Grace,
) -> std::io::Result<Option<Instant>> {
    let port = listener.local_addr()?.port();
    let activity = start_activity(Some(app.clone()));
    let waits = app.wf.clone().follow_waits();
    let sense = app.wf.clone().follow_sense();
    let activity = async move {
        tokio::join!(activity, waits, sense);
    };
    let open = Open::default();
    let (closing, mut close_by) = tokio::sync::oneshot::channel::<Instant>();
    let draining = app.clone();
    let shutdown = async move {
        shutdown.await;
        tracing::info!("shutting down");
        let calls = draining.drain.in_flight();
        if calls > 0 {
            tracing::info!(calls, "still serving the board until the tool calls in flight finish");
        }
        match tokio::time::timeout(grace.drain, draining.drain.finish()).await {
            Ok(()) => tracing::info!("shutdown: tool calls drained"),
            Err(_) => tracing::warn!(
                calls = draining.drain.in_flight(),
                secs = grace.drain.as_secs(),
                "shutdown: tool calls still running at the drain deadline; closing connections anyway"
            ),
        }
        draining.stopping.send_replace(true);
        let _ = closing.send(Instant::now() + grace.close);
        tracing::info!(secs = grace.close.as_secs(), "shutdown: closing HTTP connections");
    };
    let routes = router(app, port).route_layer(axum::middleware::from_fn_with_state(open.clone(), hold));
    let server = axum::serve(listener, routes).with_graceful_shutdown(shutdown).into_future();
    tokio::pin!(server);
    let deadline = tokio::select! {
        _ = activity => unreachable!(),
        served = &mut server => {
            served?;
            tracing::info!("shutdown: HTTP server closed");
            return Ok(close_by.try_recv().ok());
        }
        by = &mut close_by => match by {
            Ok(by) => by,
            Err(_) => return server.await.map(|()| None),
        },
    };
    match tokio::time::timeout_at(deadline, &mut server).await {
        Ok(served) => {
            served?;
            tracing::info!("shutdown: HTTP server closed");
        }
        Err(_) => tracing::warn!(
            requests = ?open.list(),
            "shutdown: HTTP connections still open at the close deadline; leaving them"
        ),
    }
    Ok(Some(deadline))
}

pub async fn bind(port: u16) -> std::io::Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    Ok((listener, addr))
}

fn start_activity(app: Option<Arc<App>>) -> impl Future<Output = ()> {
    let owner = app.map(|app| {
        let after = app.store.latest_message_seq().unwrap_or_default();
        app.wf.backfill_activity();
        (app.wf.clone(), after)
    });
    async move {
        match owner {
            Some((wf, after)) => wf.follow_local_activity(after).await,
            None => std::future::pending().await,
        }
    }
}

pub async fn stdio(app: Option<Arc<App>>, caller: Option<String>) -> std::io::Result<()> {
    stdio_from(app, caller, tokio::io::stdin()).await
}

pub async fn stdio_from(
    app: Option<Arc<App>>,
    caller: Option<String>,
    input: impl tokio::io::AsyncRead + Unpin,
) -> std::io::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some(v) = rx.recv().await {
            let mut line = v.to_string();
            line.push('\n');
            if out.write_all(line.as_bytes()).await.is_err() || out.flush().await.is_err() {
                break;
            }
        }
    });
    let reported = Reported::from_env();
    let mut lines = BufReader::new(input).lines();
    let activity = start_activity(app.clone());
    tokio::pin!(activity);
    loop {
        let line = tokio::select! {
            line = lines.next_line() => line?,
            _ = &mut activity => unreachable!(),
        };
        let Some(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = tx.send(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}}));
                continue;
            }
        };
        let (app, tx, caller, reported) = (app.clone(), tx.clone(), caller.clone(), reported.clone());
        tokio::spawn(async move {
            if let Some(r) = mcp::handle_connection(app.as_ref(), msg, caller.as_deref(), &reported).await {
                let _ = tx.send(r);
            }
        });
    }
    drop(tx);
    let _ = writer.await;
    Ok(())
}
