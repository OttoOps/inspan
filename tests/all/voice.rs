use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use inspan::clock::Clock;
use inspan::config::{Config, RemoteOrigin};
use inspan::pairing;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message as WsMessage};

use crate::board::{Srv, start};
use crate::common::H;

const OLD: &str = "vtok-old-0b1d";
const TOKEN: &str = "vtok-live-7f3a";

#[derive(Default)]
struct Voice {
    valid: Vec<String>,
    bearers: Vec<String>,
    status: Option<Value>,
    media: Vec<String>,
    received: Vec<String>,
    transcribed: Vec<usize>,
    post: Vec<Value>,
}

type V = Arc<Mutex<Voice>>;

fn authorized(v: &V, headers: &HeaderMap) -> bool {
    let bearer = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_string();
    let mut st = v.lock().unwrap();
    st.bearers.push(bearer.clone());
    st.valid.contains(&bearer)
}

fn denied() -> Response {
    (StatusCode::UNAUTHORIZED, axum::Json(json!({"code": "auth_invalid"}))).into_response()
}

async fn status(State(v): State<V>, headers: HeaderMap) -> Response {
    if !authorized(&v, &headers) {
        return denied();
    }
    match v.lock().unwrap().status.clone() {
        Some(s) => axum::Json(s).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn media_ticket(State(v): State<V>, headers: HeaderMap) -> Response {
    if !authorized(&v, &headers) {
        return denied();
    }
    let mut st = v.lock().unwrap();
    let ticket = format!("media-{}", st.media.len() + 1);
    st.media.push(ticket.clone());
    axum::Json(json!({"ticket": ticket, "expiresAt": "2026-11-17T12:01:00Z"})).into_response()
}

async fn ws_voice(State(v): State<V>, uri: Uri, ws: WebSocketUpgrade) -> Response {
    let ticket = uri.query().and_then(|q| q.strip_prefix("wsTicket=")).unwrap_or("").to_string();
    let known = {
        let mut st = v.lock().unwrap();
        let at = st.media.iter().position(|t| *t == ticket);
        at.map(|i| st.media.remove(i)).is_some()
    };
    if !known {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.on_upgrade(move |socket| speak(v, socket))
}

async fn speak(v: V, mut socket: WebSocket) {
    let mut revision = 0;
    while let Some(Ok(msg)) = socket.recv().await {
        let reply = match msg {
            Message::Text(t) => {
                let cmd: Value = serde_json::from_str(t.as_str()).unwrap();
                v.lock().unwrap().received.push(format!("text:{cmd}"));
                match cmd["type"].as_str() {
                    Some("start") => json!({"type": "ready"}),
                    Some("finish") => json!({"type": "finished", "text": format!("hello world, said {TOKEN}")}),
                    _ => json!({"type": "error", "message": "unknown command"}),
                }
            }
            Message::Binary(b) => {
                v.lock().unwrap().received.push(format!("binary:{}", b.len()));
                revision += 1;
                json!({"type": "update", "revision": revision, "text": {"committed": "hello", "tentative": " wor"}})
            }
            Message::Close(_) => break,
            _ => continue,
        };
        if socket.send(Message::Text(reply.to_string().into())).await.is_err() {
            break;
        }
    }
}

async fn transcribe(State(v): State<V>, headers: HeaderMap, raw: Bytes) -> Response {
    if !authorized(&v, &headers) {
        return denied();
    }
    assert_eq!(headers.get("content-type").unwrap(), "application/octet-stream");
    v.lock().unwrap().transcribed.push(raw.len());
    let len = u32::from_le_bytes(raw[..4].try_into().unwrap()) as usize;
    let options: Value = serde_json::from_slice(&raw[4..4 + len]).unwrap();
    if options["busy"] == true {
        let message = format!("speech_busy for Bearer {TOKEN}");
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            axum::Json(json!({"code": "invalid_request", "reason": "speech_busy", "message": message})),
        )
            .into_response();
    }
    axum::Json(json!({"text": format!("{} audio bytes", raw.len() - 4 - len)})).into_response()
}

async fn post_process(State(v): State<V>, headers: HeaderMap, axum::Json(body): axum::Json<Value>) -> Response {
    if !authorized(&v, &headers) {
        return denied();
    }
    v.lock().unwrap().post.push(body.clone());
    axum::Json(json!({"text": body["transcript"].as_str().unwrap().to_uppercase()})).into_response()
}

async fn fake_voice(voice: Voice) -> (V, String) {
    let v = Arc::new(Mutex::new(voice));
    let app = Router::new()
        .route("/api/voice/status", get(status))
        .route("/api/auth/websocket-ticket/media", post(media_ticket))
        .route("/ws/voice", get(ws_voice))
        .route("/api/voice/transcribe", post(transcribe).layer(DefaultBodyLimit::max(64 * 1024 * 1024)))
        .route("/api/voice/post-process", post(post_process))
        .with_state(v.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (v, format!("http://{addr}"))
}

fn ready() -> Value {
    json!({
        "supported": true,
        "state": "ready",
        "modelId": "parakeet-unified",
        "model": "Parakeet Unified",
        "size": 640,
        "supportsStreaming": true,
        "supportsBufferedStreaming": false,
        "supportsTranslation": false,
        "languages": ["en"],
        "acceleration": "auto",
        "benchmarkTier": "accelerated",
        "modelUnloadTimeout": "min_5",
        "gpuDevices": [{"id": "gpu:0", "name": "Acme GPU"}],
    })
}

async fn board_with_voice(status: Option<Value>, tokens: &[&str]) -> (Srv, V) {
    let (v, origin) = fake_voice(Voice { valid: vec![TOKEN.into()], status, ..Voice::default() }).await;
    let h = H::new();
    h.fake.set_voice(&origin, tokens);
    (start(h).await, v)
}

fn no_bearer(text: &str) {
    assert!(!text.contains(TOKEN) && !text.contains(OLD), "a T3 bearer reached the browser: {text}");
}

async fn text_of(resp: reqwest::Response) -> (u16, String) {
    let code = resp.status().as_u16();
    let headers = format!("{:?}", resp.headers());
    no_bearer(&headers);
    let text = resp.text().await.unwrap();
    no_bearer(&text);
    (code, text)
}

impl Srv {
    async fn voice_get(&self, path: &str) -> (u16, Value) {
        let (code, text) = text_of(self.http.get(format!("{}{path}", self.base)).send().await.unwrap()).await;
        (code, serde_json::from_str(&text).unwrap())
    }

    async fn voice_post(&self, path: &str, body: Vec<u8>, csrf: bool) -> (u16, Value) {
        let mut req = self.http.post(format!("{}{path}", self.base)).body(body);
        if csrf {
            req = req.header("X-Inspan-CSRF", self.csrf());
        }
        let (code, text) = text_of(req.send().await.unwrap()).await;
        (code, serde_json::from_str(&text).unwrap_or(json!({"raw": text})))
    }

    async fn voice_post_expect_reject(&self, path: &str, body_len: usize, sent: usize, csrf: bool) -> (u16, Value) {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let host = self.base.strip_prefix("http://").unwrap();
        let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
        let csrf_hdr = if csrf { format!("X-Inspan-CSRF: {}\r\n", self.csrf()) } else { String::new() };
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\n{csrf_hdr}Content-Length: {body_len}\r\n\
             Expect: 100-continue\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let (read_half, mut write_half) = s.into_split();
        let mut reader = BufReader::new(read_half);
        let mut status_line = String::new();
        reader.read_line(&mut status_line).await.unwrap();
        let writer = if status_line.contains(" 100 ") {
            let mut blank = String::new();
            reader.read_line(&mut blank).await.unwrap();
            let handle = tokio::spawn(async move {
                let chunk = vec![0u8; 64 * 1024];
                let mut left = sent;
                while left > 0 {
                    let n = left.min(chunk.len());
                    if write_half.write_all(&chunk[..n]).await.is_err() {
                        break;
                    }
                    left -= n;
                }
            });
            status_line.clear();
            reader.read_line(&mut status_line).await.unwrap();
            Some(handle)
        } else {
            None
        };
        let mut rest = String::new();
        let _ = reader.read_to_string(&mut rest).await;
        if let Some(handle) = writer {
            handle.abort();
        }
        let raw = format!("{status_line}{rest}");
        no_bearer(&raw);
        let Some((_, body)) = raw.split_once("\r\n\r\n") else { panic!("no HTTP response headers in {raw:?}") };
        let code: u16 = status_line.split_whitespace().nth(1).unwrap().parse().unwrap();
        (code, serde_json::from_str(body).unwrap_or(json!({"raw": body})))
    }

    async fn stream_ticket(&self) -> String {
        let (code, v) = self.voice_post("/api/voice/stream-ticket", Vec::new(), true).await;
        assert_eq!(code, 200, "{v}");
        v["ticket"].as_str().unwrap().to_string()
    }

    fn stream_url(&self, ticket: Option<&str>) -> String {
        let ws = self.base.replacen("http://", "ws://", 1);
        match ticket {
            Some(t) => format!("{ws}/api/voice/stream?ticket={t}"),
            None => format!("{ws}/api/voice/stream"),
        }
    }
}

type Client = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(url: &str, headers: &[(&str, String)]) -> Result<Client, u16> {
    let mut req = url.into_client_request().unwrap();
    for (name, value) in headers {
        let name = tungstenite::http::HeaderName::from_bytes(name.as_bytes()).unwrap();
        req.headers_mut().insert(name, value.parse().unwrap());
    }
    match tokio_tungstenite::connect_async(req).await {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::Error::Http(resp)) => {
            if let Some(body) = resp.body() {
                no_bearer(&String::from_utf8_lossy(body));
            }
            Err(resp.status().as_u16())
        }
        Err(e) => panic!("websocket connect failed: {e}"),
    }
}

async fn next_json(ws: &mut Client) -> Value {
    loop {
        match ws.next().await.expect("stream ended").expect("stream failed") {
            WsMessage::Text(t) => {
                no_bearer(t.as_str());
                return serde_json::from_str(t.as_str()).unwrap();
            }
            WsMessage::Ping(_) | WsMessage::Pong(_) => continue,
            other => panic!("unexpected frame {other:?}"),
        }
    }
}

fn pcm(options: Value, samples: usize) -> Vec<u8> {
    let options = options.to_string().into_bytes();
    let mut out = (options.len() as u32).to_le_bytes().to_vec();
    out.extend(options);
    out.extend(std::iter::repeat_n(0u8, samples * 4));
    out
}

#[tokio::test]
async fn voice_status_proxies_t3_with_the_bearer_kept_server_side() {
    let (s, v) = board_with_voice(Some(ready()), &[TOKEN]).await;
    let (code, body) = s.voice_get("/api/voice/status").await;
    assert_eq!(code, 200);
    assert_eq!(
        body,
        json!({
            "available": true,
            "state": "ready",
            "modelId": "parakeet-unified",
            "model": "Parakeet Unified",
            "supportsStreaming": true,
            "supportsBufferedStreaming": false,
            "supportsTranslation": false,
            "languages": ["en"],
        })
    );
    assert_eq!(v.lock().unwrap().bearers, vec![TOKEN.to_string()]);
}

#[tokio::test]
async fn voice_status_ignores_t3s_own_reason_and_availability_when_supported() {
    let mut upstream = ready();
    upstream["reason"] = json!({"detail": "not a string"});
    upstream["available"] = json!("yes");
    let (s, _) = board_with_voice(Some(upstream), &[TOKEN]).await;
    let (code, body) = s.voice_get("/api/voice/status").await;
    assert_eq!(code, 200);
    assert_eq!(
        (&body["available"], &body["state"], body.get("reason")),
        (&json!(true), &json!("ready"), None),
        "{body}"
    );
}

#[tokio::test]
async fn voice_status_is_cleanly_unavailable_when_t3_cannot_serve_it() {
    let s = start(H::new()).await;
    let (code, body) = s.voice_get("/api/voice/status").await;
    assert_eq!((code, &body["available"]), (200, &json!(false)), "{body}");
    assert!(body["reason"].as_str().unwrap().contains("no T3 Code voice session"), "{body}");

    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    s.h.fake.set_voice(&dead, &[TOKEN]);
    let (code, body) = s.voice_get("/api/voice/status").await;
    assert_eq!((code, &body["available"]), (200, &json!(false)), "{body}");
    assert!(body["reason"].as_str().unwrap().starts_with("T3 Code is unreachable"), "{body}");

    let (s, _) = board_with_voice(None, &[TOKEN]).await;
    let (_, body) = s.voice_get("/api/voice/status").await;
    assert_eq!(body, json!({"available": false, "reason": "this T3 Code has no voice API; update T3 Code"}));

    let unsupported = json!({"supported": false, "reason": "Speech is not available on this platform."});
    let (s, _) = board_with_voice(Some(unsupported), &[TOKEN]).await;
    let (_, body) = s.voice_get("/api/voice/status").await;
    assert_eq!(body, json!({"available": false, "reason": "Speech is not available on this platform."}));
}

#[tokio::test]
async fn voice_goes_only_to_a_loopback_or_https_t3() {
    let s = start(H::new()).await;
    s.h.fake.set_voice("http://t3.acme.example:3773", &[TOKEN]);
    let refused = "inspan sends voice only to a loopback or https:// T3 Code";
    let (code, body) = s.voice_get("/api/voice/status").await;
    assert_eq!((code, body), (200, json!({"available": false, "reason": refused})));
    let (code, body) = s.voice_post("/api/voice/post-process", b"{}".to_vec(), true).await;
    assert_eq!((code, &body["error"]), (503, &json!(refused)), "{body}");
    let ticket = s.stream_ticket().await;
    let mut ws = open(&s.stream_url(Some(&ticket)), &[]).await.unwrap();
    assert_eq!(next_json(&mut ws).await, json!({"type": "error", "message": refused}));
}

#[tokio::test]
async fn a_rejected_voice_bearer_is_replaced_once_and_retried() {
    let (s, v) = board_with_voice(Some(ready()), &[OLD, TOKEN]).await;
    let (code, body) = s.voice_get("/api/voice/status").await;
    assert_eq!((code, &body["available"]), (200, &json!(true)), "{body}");
    assert_eq!(v.lock().unwrap().bearers, vec![OLD.to_string(), TOKEN.to_string()]);
    assert_eq!(s.h.fake.voice_rejected(), vec![OLD.to_string()]);
}

#[tokio::test]
async fn the_stream_bridges_start_pcm_and_finish_both_ways() {
    let (s, v) = board_with_voice(Some(ready()), &[TOKEN]).await;
    let ticket = s.stream_ticket().await;
    let mut ws = open(&s.stream_url(Some(&ticket)), &[("origin", s.base.clone())]).await.unwrap();
    ws.send(WsMessage::Text(json!({"type": "start", "options": {"language": "en"}}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut ws).await, json!({"type": "ready"}));
    ws.send(WsMessage::Binary(vec![0u8; 64_000].into())).await.unwrap();
    assert_eq!(
        next_json(&mut ws).await,
        json!({"type": "update", "revision": 1, "text": {"committed": "hello", "tentative": " wor"}})
    );
    ws.send(WsMessage::Text(json!({"type": "finish"}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut ws).await, json!({"type": "finished", "text": "hello world, said [redacted]"}));
    ws.close(None).await.unwrap();
    let st = v.lock().unwrap();
    assert_eq!(
        st.received,
        vec![
            r#"text:{"type":"start","options":{"language":"en"}}"#.to_string(),
            "binary:64000".into(),
            r#"text:{"type":"finish"}"#.into(),
        ]
    );
    assert!(st.media.is_empty(), "the media ticket was not used: {:?}", st.media);
}

#[tokio::test]
async fn a_stream_needs_a_fresh_one_time_ticket_minted_with_csrf() {
    let (s, _) = board_with_voice(Some(ready()), &[TOKEN]).await;
    let (code, body) = s.voice_post("/api/voice/stream-ticket", Vec::new(), false).await;
    assert_eq!(code, 403, "{body}");
    let resp = s
        .http
        .post(format!("{}/api/voice/stream-ticket", s.base))
        .header("X-Inspan-CSRF", s.csrf())
        .header("Origin", "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);

    assert_eq!(open(&s.stream_url(None), &[]).await.err(), Some(403));
    assert_eq!(open(&s.stream_url(Some("made-up")), &[]).await.err(), Some(403));

    let ticket = s.stream_ticket().await;
    let evil = [("origin", "http://evil.example".to_string())];
    assert_eq!(open(&s.stream_url(Some(&ticket)), &evil).await.err(), Some(403));
    let ws = open(&s.stream_url(Some(&ticket)), &[]).await;
    assert!(ws.is_ok(), "a ticket refused at the board guard stays usable");
    assert_eq!(open(&s.stream_url(Some(&ticket)), &[]).await.err(), Some(403), "a ticket opens one stream");

    let stale = s.stream_ticket().await;
    for _ in 1..32 {
        s.stream_ticket().await;
    }
    let (code, body) = s.voice_post("/api/voice/stream-ticket", Vec::new(), true).await;
    assert_eq!(code, 429, "{body}");
    let later = s.h.clock.now() + jiff::SignedDuration::from_secs(31);
    s.h.clock.set(&inspan::clock::iso(later));
    assert_eq!(open(&s.stream_url(Some(&stale)), &[]).await.err(), Some(403));
}

#[tokio::test]
async fn a_remote_ticket_opens_a_stream_only_for_the_session_that_minted_it() {
    let origin = "https://board.acme.example:47732";
    let (_, t3) = fake_voice(Voice { valid: vec![TOKEN.into()], status: Some(ready()), ..Voice::default() }).await;
    let config = Config::from_value(json!({"board": {"remote": {"mode": "pairing", "origin": origin}}})).unwrap();
    let h = H::build(Vec::new(), config);
    h.fake.set_voice(&t3, &[TOKEN]);
    let cookie = |h: &H| {
        let now = h.clock.now();
        let minted =
            pairing::mint_pairing_token(&h.app.store, &RemoteOrigin::parse(origin).unwrap(), None, now).unwrap();
        let (raw, _) = pairing::redeem_pairing_token(&h.app.store, &minted.token, None, now).unwrap().unwrap();
        format!("{}={raw}", pairing::SESSION_COOKIE)
    };
    let (alice, bob) = (cookie(&h), cookie(&h));
    let s = start(h).await;
    let remote = |c: &str| {
        vec![
            ("host", "board.acme.example:47732".to_string()),
            ("x-forwarded-proto", "https".to_string()),
            ("origin", origin.to_string()),
            ("cookie", c.to_string()),
        ]
    };
    let mint = |c: &str| {
        let mut req = s.http.post(format!("{}/api/voice/stream-ticket", s.base)).header("X-Inspan-CSRF", s.csrf());
        for (k, v) in remote(c) {
            req = req.header(k, v);
        }
        req
    };
    let (code, body) = text_of(mint(&alice).send().await.unwrap()).await;
    assert_eq!(code, 200, "{body}");
    let ticket = serde_json::from_str::<Value>(&body).unwrap()["ticket"].as_str().unwrap().to_string();

    let unpaired: Vec<_> = remote("").into_iter().filter(|(k, _)| *k != "cookie").collect();
    assert_eq!(open(&s.stream_url(Some(&ticket)), &unpaired).await.err(), Some(401));
    assert_eq!(open(&s.stream_url(Some(&ticket)), &remote(&bob)).await.err(), Some(403));

    let mut ws = open(&s.stream_url(Some(&ticket)), &remote(&alice)).await.unwrap();
    ws.send(WsMessage::Text(json!({"type": "start", "options": {}}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut ws).await, json!({"type": "ready"}));

    s.h.app.store.board_session_revoke_all(&inspan::clock::iso(s.h.clock.now())).unwrap();
    let ended = tokio::time::timeout(std::time::Duration::from_secs(5), next_json(&mut ws)).await.unwrap();
    assert_eq!(ended, json!({"type": "error", "message": "this board session has ended"}));
    let close = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next()).await.unwrap();
    assert!(matches!(close, Some(Ok(WsMessage::Close(_)))), "{close:?}");
}

#[tokio::test]
async fn a_stream_t3_cannot_open_ends_with_an_error_frame() {
    let s = start(H::new()).await;
    let ticket = s.stream_ticket().await;
    let mut ws = open(&s.stream_url(Some(&ticket)), &[]).await.unwrap();
    let frame = next_json(&mut ws).await;
    assert_eq!(frame["type"], "error", "{frame}");
    assert!(frame["message"].as_str().unwrap().contains("no T3 Code voice session"), "{frame}");
}

#[tokio::test]
async fn one_shot_transcribe_takes_a_body_over_two_mib() {
    let (s, v) = board_with_voice(Some(ready()), &[TOKEN]).await;
    let audio = pcm(json!({"language": "en"}), 750_000);
    assert!(audio.len() > 2 * 1024 * 1024);
    let (code, body) = s.voice_post_expect_reject("/api/voice/transcribe", audio.len(), audio.len(), false).await;
    assert_eq!(code, 403, "{body}");
    let (code, body) = s.voice_post("/api/voice/transcribe", audio.clone(), true).await;
    assert_eq!((code, body), (200, json!({"text": "3000000 audio bytes"})));
    assert_eq!(v.lock().unwrap().transcribed, vec![audio.len()]);

    let (code, _) =
        s.voice_post_expect_reject("/api/voice/transcribe", 21 * 1024 * 1024, 20 * 1024 * 1024 + 1, true).await;
    assert_eq!(code, 413);
    let (code, body) = s.voice_post("/api/voice/transcribe", pcm(json!({"busy": true}), 10), true).await;
    assert_eq!(code, 422, "{body}");
    assert_eq!(body["reason"], "speech_busy");
    assert_eq!(body["message"], "speech_busy for Bearer [redacted]");
}

#[tokio::test]
async fn post_process_is_proxied_to_t3() {
    let (s, v) = board_with_voice(Some(ready()), &[TOKEN]).await;
    let req = json!({"options": {}, "transcript": "ship it", "draft": {"text": "then ", "selection": {"start": 5, "end": 5}}});
    let (code, body) = s.voice_post("/api/voice/post-process", req.to_string().into_bytes(), true).await;
    assert_eq!((code, body), (200, json!({"text": "SHIP IT"})));
    assert_eq!(v.lock().unwrap().post, vec![req.clone()]);
    let (code, _) = s.voice_post("/api/voice/post-process", b"[1]".to_vec(), true).await;
    assert_eq!(code, 400);

    let (s, _) = board_with_voice(Some(ready()), &[OLD, OLD]).await;
    let (code, body) = s.voice_post("/api/voice/post-process", req.to_string().into_bytes(), true).await;
    assert_eq!(code, 502, "{body}");
    assert_eq!(s.h.fake.voice_rejected(), vec![OLD.to_string()]);
}

#[test]
fn the_pcm_worklet_keeps_clipped_audio_within_range() {
    let src = format!(
        r#"let Proc;
globalThis.sampleRate = 48000;
globalThis.AudioWorkletProcessor = class {{ constructor() {{ this.port = {{ postMessage: (m) => {{ if (m.type === "chunk") out.push(...m.pcm); }} }}; }} }};
globalThis.registerProcessor = (_, c) => {{ Proc = c; }};
const out = [];
{}
const p = new Proc({{}});
const x = new Float32Array(48000);
for (let i = 0; i < x.length; i++) x[i] = Math.floor(i / 200) % 2 ? 1 : -1;
for (let i = 0; i < x.length; i += 128) p.process([[x.subarray(i, i + 128)]]);
p.port.onmessage({{ data: "flush" }});
JSON.stringify({{ n: out.length, peak: out.reduce((m, v) => Math.max(m, Math.abs(v)), 0) }})"#,
        include_str!("../../src/pcm-worklet.js")
    );
    let rt = rquickjs::Runtime::new().unwrap();
    let ctx = rquickjs::Context::full(&rt).unwrap();
    let r: Value = ctx.with(|ctx| {
        use rquickjs::CatchResultExt;
        let out: String = ctx.eval(src).catch(&ctx).unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_str(&out).unwrap()
    });
    assert!(r["n"].as_u64().unwrap() > 15900, "{r}");
    assert_eq!(r["peak"], json!(1), "a clipped square wave overshoots the low-pass without a clamp: {r}");
}
