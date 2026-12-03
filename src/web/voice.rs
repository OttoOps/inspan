use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::Response;
use futures_util::{Sink, SinkExt, StreamExt};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use super::{AuthSession, SESSION_CHECK, Web, auth_still_valid, body, error, json_ok};
use crate::clock::iso;
use crate::pairing;
use crate::server::RequestKind;
use crate::t3::{T3Error, VoiceSession, truncate_chars};
use crate::t3_http::private_origin;

pub(super) const TRANSCRIBE_BODY_LIMIT: usize = 20 * 1024 * 1024;
const TICKET_TTL: SignedDuration = SignedDuration::from_secs(30);
const MAX_TICKETS: usize = 32;
const MAX_CLIENT_MESSAGE: usize = 192 * 1024;
const QUICK: Duration = Duration::from_secs(10);
const SLOW: Duration = Duration::from_secs(300);
#[derive(Debug, Default, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct VoiceStatus {
    #[serde(skip_deserializing)]
    pub available: bool,
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub state: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub model_id: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub model: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub supports_streaming: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub supports_buffered_streaming: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub supports_translation: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub supports_language_detection: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub languages: Option<Value>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

type Upstream = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(super) struct VoiceProxy {
    http: reqwest::Client,
    tickets: Mutex<HashMap<String, StreamTicket>>,
}

impl VoiceProxy {
    pub(super) fn new() -> VoiceProxy {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");
        VoiceProxy { http, tickets: Mutex::new(HashMap::new()) }
    }
}

struct StreamTicket {
    expires: Timestamp,
    kind: RequestKind,
    seq: Option<i64>,
    login: Option<String>,
}

impl StreamTicket {
    fn admits(&self, now: Timestamp, kind: RequestKind, auth: Option<&AuthSession>) -> bool {
        self.expires > now
            && self.kind == kind
            && self.seq == auth.and_then(|a| a.seq)
            && self.login.as_deref() == auth.and_then(|a| a.tailscale_login.as_deref())
    }
}

enum Failure {
    Session(T3Error),
    Cleartext,
    Unreachable(String),
}

impl Failure {
    fn message(&self) -> String {
        match self {
            Failure::Session(e) => format!("inspan has no T3 Code voice session: {e}"),
            Failure::Cleartext => "inspan sends voice only to a loopback or https:// T3 Code".into(),
            Failure::Unreachable(e) => format!("T3 Code is unreachable: {e}"),
        }
    }

    fn into_response(self, web: &Web) -> Response {
        error(StatusCode::SERVICE_UNAVAILABLE, web.app.redact(self.message()))
    }
}

async fn send<F>(web: &Web, build: F) -> Result<(reqwest::Response, VoiceSession), Failure>
where
    F: Fn(&reqwest::Client, &str) -> reqwest::RequestBuilder,
{
    let session = web.app.t3.voice_session().await.map_err(Failure::Session)?;
    let resp = attempt(web, &build, &session).await?;
    if resp.status() != StatusCode::UNAUTHORIZED {
        return Ok((resp, session));
    }
    let session = web.app.t3.voice_session_rejected(&session.token).await.map_err(Failure::Session)?;
    let resp = attempt(web, &build, &session).await?;
    Ok((resp, session))
}

async fn attempt<F>(web: &Web, build: &F, session: &VoiceSession) -> Result<reqwest::Response, Failure>
where
    F: Fn(&reqwest::Client, &str) -> reqwest::RequestBuilder,
{
    if !private_origin(&session.origin) {
        return Err(Failure::Cleartext);
    }
    build(&web.voice.http, &session.origin)
        .bearer_auth(&session.token)
        .send()
        .await
        .map_err(|e| Failure::Unreachable(e.without_url().to_string()))
}

async fn relay(web: &Web, resp: reqwest::Response) -> Response {
    let status = resp.status();
    let raw = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => return Failure::Unreachable(e.without_url().to_string()).into_response(web),
    };
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return error(StatusCode::BAD_GATEWAY, format!("T3 Code refused inspan's voice session ({status})"));
    }
    match serde_json::from_slice::<Value>(&raw) {
        Ok(v) => json_ok(status, web.app.redact_value(v)),
        Err(_) if status.is_success() => error(StatusCode::BAD_GATEWAY, "T3 Code sent a voice reply that is not JSON"),
        Err(_) => {
            let text = truncate_chars(String::from_utf8_lossy(&raw).trim(), 500);
            error(status, web.app.redact(format!("T3 Code answered {status}: {text}")))
        }
    }
}

fn unavailable(web: &Web, reason: String) -> Response {
    let status = VoiceStatus { available: false, reason: Some(web.app.redact(reason)), ..VoiceStatus::default() };
    json_ok(StatusCode::OK, json!(status))
}

pub(super) async fn status(State(web): State<Web>) -> Response {
    let resp = match send(&web, |c, o| c.get(format!("{o}/api/voice/status")).timeout(QUICK)).await {
        Ok((r, _)) => r,
        Err(f) => return unavailable(&web, f.message()),
    };
    let code = resp.status();
    if code == StatusCode::NOT_FOUND {
        return unavailable(&web, "this T3 Code has no voice API; update T3 Code".into());
    }
    if !code.is_success() {
        return unavailable(&web, format!("T3 Code answered {code} for its voice status"));
    }
    let v: Value = match resp.json().await {
        Ok(v) => v,
        Err(_) => return unavailable(&web, "T3 Code sent an unreadable voice status".into()),
    };
    match v["supported"].as_bool() {
        Some(true) => {}
        Some(false) => {
            let reason = v["reason"].as_str().unwrap_or("speech is not supported on this T3 Code host");
            return unavailable(&web, reason.to_string());
        }
        None => return unavailable(&web, "T3 Code sent an unreadable voice status".into()),
    }
    let status = VoiceStatus { available: true, reason: None, ..serde_json::from_value(v).unwrap_or_default() };
    json_ok(StatusCode::OK, web.app.redact_value(json!(status)))
}

pub(super) async fn stream_ticket(
    State(web): State<Web>,
    Extension(kind): Extension<RequestKind>,
    session: Option<Extension<AuthSession>>,
) -> Response {
    let now = web.app.clock.now();
    let expires = now + TICKET_TTL;
    let ticket = pairing::generate_token();
    {
        let mut tickets = web.voice.tickets.lock().unwrap();
        tickets.retain(|_, t| t.expires > now);
        if tickets.len() >= MAX_TICKETS {
            return error(
                StatusCode::TOO_MANY_REQUESTS,
                "too many voice stream tickets are waiting; try again shortly",
            );
        }
        let auth = session.map(|Extension(s)| s);
        tickets.insert(
            ticket.clone(),
            StreamTicket {
                expires,
                kind,
                seq: auth.as_ref().and_then(|a| a.seq),
                login: auth.and_then(|a| a.tailscale_login),
            },
        );
    }
    json_ok(StatusCode::OK, json!({"ticket": ticket, "expiresAt": iso(expires)}))
}

fn ticket_query(query: Option<&str>) -> Option<&str> {
    let mut pairs = query?.split('&').filter(|p| !p.is_empty());
    let ticket = pairs.next()?.strip_prefix("ticket=")?;
    let valid = !ticket.is_empty() && ticket.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (valid && pairs.next().is_none()).then_some(ticket)
}

pub(super) async fn stream(
    State(web): State<Web>,
    Extension(kind): Extension<RequestKind>,
    session: Option<Extension<AuthSession>>,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> Response {
    let auth = session.map(|Extension(s)| s);
    let now = web.app.clock.now();
    let admitted = ticket_query(uri.query()).is_some_and(|t| {
        let mut tickets = web.voice.tickets.lock().unwrap();
        let ok = tickets.get(t).is_some_and(|ticket| ticket.admits(now, kind, auth.as_ref()));
        ok && tickets.remove(t).is_some()
    });
    if !admitted {
        return error(StatusCode::FORBIDDEN, "voice stream ticket is missing, expired, or already used");
    }
    ws.max_message_size(MAX_CLIENT_MESSAGE)
        .max_frame_size(MAX_CLIENT_MESSAGE)
        .on_upgrade(move |socket| bridge(web, socket, auth))
}

async fn deliver<S, M>(sink: &mut S, msg: M) -> bool
where
    S: Sink<M> + Unpin,
{
    matches!(tokio::time::timeout(QUICK, sink.send(msg)).await, Ok(Ok(())))
}

fn error_frame(message: &str) -> Message {
    Message::Text(json!({"type": "error", "message": message}).to_string().into())
}

async fn open_upstream(web: &Web) -> Result<Upstream, String> {
    let (resp, session) = send(web, |c, o| c.post(format!("{o}/api/auth/websocket-ticket/media")).timeout(QUICK))
        .await
        .map_err(|f| f.message())?;
    let code = resp.status();
    if !code.is_success() {
        return Err(format!("T3 Code refused a voice stream ticket ({code})"));
    }
    let v: Value = resp.json().await.map_err(|_| "T3 Code sent an unreadable voice stream ticket".to_string())?;
    let Some(ticket) = v["ticket"].as_str().filter(|t| !t.is_empty()) else {
        return Err("T3 Code sent an unreadable voice stream ticket".into());
    };
    let mut url = reqwest::Url::parse(&session.origin).map_err(|e| format!("bad T3 Code origin: {e}"))?;
    if url.scheme() != "http" || url.set_scheme("ws").is_err() {
        return Err("inspan streams voice only from a local http:// T3 Code".into());
    }
    url.set_path("/ws/voice");
    url.query_pairs_mut().clear().append_pair("wsTicket", ticket);
    match tokio::time::timeout(QUICK, tokio_tungstenite::connect_async(url.as_str())).await {
        Ok(Ok((upstream, _))) => Ok(upstream),
        Ok(Err(e)) => {
            Err(format!("could not open T3 Code's voice stream: {}", e.to_string().replace(ticket, "[redacted]")))
        }
        Err(_) => Err("T3 Code's voice stream did not open in time".into()),
    }
}

struct End {
    tell: Option<&'static str>,
    client: bool,
    upstream: bool,
}

impl End {
    const CLIENT_GONE: End = End { tell: None, client: false, upstream: true };
    const UPSTREAM_CLOSED: End = End { tell: None, client: true, upstream: false };

    fn upstream_failed(why: &'static str) -> End {
        End { tell: Some(why), client: true, upstream: false }
    }

    fn both(why: &'static str) -> End {
        End { tell: Some(why), client: true, upstream: true }
    }
}

async fn bridge(web: Web, mut client: WebSocket, auth: Option<AuthSession>) {
    let upstream = match open_upstream(&web).await {
        Ok(u) => u,
        Err(e) => {
            tracing::warn!("voice stream: {}", web.app.redact(e.clone()));
            deliver(&mut client, error_frame(&web.app.redact(e))).await;
            deliver(&mut client, Message::Close(None)).await;
            return;
        }
    };
    let (mut up_tx, mut up_rx) = upstream.split();
    let (mut cl_tx, mut cl_rx) = client.split();
    let mut stop = web.app.stopping.subscribe();
    let mut check = tokio::time::interval(SESSION_CHECK);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let ending = loop {
        tokio::select! {
            m = cl_rx.next() => match m {
                Some(Ok(Message::Text(t))) => {
                    if !deliver(&mut up_tx, tungstenite::Message::Text(t.as_str().into())).await {
                        break End::upstream_failed("T3 Code closed the voice stream");
                    }
                }
                Some(Ok(Message::Binary(b))) => {
                    if !deliver(&mut up_tx, tungstenite::Message::Binary(b)).await {
                        break End::upstream_failed("T3 Code closed the voice stream");
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_)) | Err(_)) | None => break End::CLIENT_GONE,
            },
            m = up_rx.next() => match m {
                Some(Ok(tungstenite::Message::Text(t))) => {
                    if !deliver(&mut cl_tx, Message::Text(web.app.redact(t.as_str().to_string()).into())).await {
                        break End::CLIENT_GONE;
                    }
                }
                Some(Ok(
                    tungstenite::Message::Binary(_)
                    | tungstenite::Message::Ping(_)
                    | tungstenite::Message::Pong(_)
                    | tungstenite::Message::Frame(_),
                )) => {}
                Some(Ok(tungstenite::Message::Close(_))) | None => break End::UPSTREAM_CLOSED,
                Some(Err(_)) => break End::upstream_failed("T3 Code's voice stream dropped"),
            },
            () = async { drop(stop.wait_for(|s| *s).await) } => break End::both("inspan is shutting down"),
            _ = check.tick(), if auth.is_some() => {
                if !auth_still_valid(&web, auth.as_ref()).await {
                    break End::both("this board session has ended");
                }
            }
        }
    };
    if ending.client {
        let told = match ending.tell {
            Some(why) => deliver(&mut cl_tx, error_frame(why)).await,
            None => true,
        };
        if told {
            deliver(&mut cl_tx, Message::Close(None)).await;
        }
    }
    if ending.upstream {
        deliver(&mut up_tx, tungstenite::Message::Close(None)).await;
    }
}

pub(super) async fn transcribe(State(web): State<Web>, raw: Bytes) -> Response {
    if raw.len() < 4 {
        return error(StatusCode::BAD_REQUEST, "voice audio must start with its 4-byte options length");
    }
    let sent = send(&web, |c, o| {
        c.post(format!("{o}/api/voice/transcribe"))
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(raw.clone())
            .timeout(SLOW)
    })
    .await;
    match sent {
        Ok((resp, _)) => relay(&web, resp).await,
        Err(f) => f.into_response(&web),
    }
}

pub(super) async fn post_process(State(web): State<Web>, raw: Bytes) -> Response {
    let v: Value = match body(&raw) {
        Ok(v @ Value::Object(_)) => v,
        Ok(_) => return error(StatusCode::BAD_REQUEST, "bad request body: expected an object"),
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match send(&web, |c, o| c.post(format!("{o}/api/voice/post-process")).json(&v).timeout(SLOW)).await {
        Ok((resp, _)) => relay(&web, resp).await,
        Err(f) => f.into_response(&web),
    }
}
