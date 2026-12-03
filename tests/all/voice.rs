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
    let (code, body) = s.voice_post("/api/voice/transcribe", audio.clone(), false).await;
    assert_eq!(code, 403, "{body}");
    let (code, body) = s.voice_post("/api/voice/transcribe", audio.clone(), true).await;
    assert_eq!((code, body), (200, json!({"text": "3000000 audio bytes"})));
    assert_eq!(v.lock().unwrap().transcribed, vec![audio.len()]);

    let (code, _) = s.voice_post("/api/voice/transcribe", vec![0u8; 21 * 1024 * 1024], true).await;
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

#[tokio::test]
async fn the_pcm_worklet_loads_same_origin_under_a_strict_csp() {
    let s = start(H::new()).await;
    let page = s.http.get(format!("{}/", s.base)).send().await.unwrap();
    let csp = page.headers()["content-security-policy"].to_str().unwrap().to_string();
    let script = csp.split(';').map(str::trim).find(|d| d.starts_with("script-src")).unwrap();
    assert_eq!(script, "script-src 'self' 'unsafe-inline'", "{csp}");
    assert!(!csp.contains("blob:") && !csp.contains("http") && !csp.contains('*'), "{csp}");
    assert!(csp.contains("connect-src 'self'"), "{csp}");

    let r = s.http.get(format!("{}/pcm-worklet.js", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/javascript"));
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert_eq!(r.headers()["cache-control"], "no-store");
    let js = r.text().await.unwrap();
    assert!(js.contains(r#"registerProcessor("t3-pcm", PcmProcessor)"#), "{js}");
    assert!(
        js.contains("const OUT_RATE = 16000;") && js.contains("const CHUNK = 8000;") && js.contains("const TAPS = 63;")
    );
    assert!(
        !js.contains("import ") && !js.contains("fetch(") && !js.contains("http"),
        "the worklet must stay self-contained"
    );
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

const DICTATION: &str = r#"
globalThis.__storage = globalThis.__storage || {};
globalThis.__mic = { asked: 0, stopped: 0, closed: 0, nodes: [], module: "" };
globalThis.__sockets = [];
globalThis.navigator = { mediaDevices: { getUserMedia: async () => { __mic.asked++; return { getTracks: () => [{ stop() { __mic.stopped++; } }] }; } } };
globalThis.AudioContext = class {
  constructor() { this.state = "running"; this.destination = {}; this.audioWorklet = { addModule: async (u) => { __mic.module = u; } }; }
  createMediaStreamSource() { return { connect() {}, disconnect() {} }; }
  close() { __mic.closed++; return Promise.resolve(); }
};
globalThis.AudioWorkletNode = class {
  constructor(_ctx, name, opts) { this.name = name; this.opts = opts; this.port = { sent: [], onmessage: null, postMessage(m) { this.sent.push(m); } }; __mic.nodes.push(this); }
  connect() {}
  disconnect() {}
};
globalThis.TextEncoder = class { encode(s) { return Uint8Array.from(Array.from(s, (c) => c.charCodeAt(0))); } };
globalThis.WebSocket = class {
  constructor(url) { this.url = url; this.readyState = 1; this.sent = []; this.closed = false; __sockets.push(this); }
  send(d) { this.sent.push(typeof d === "string" ? JSON.parse(d) : { bytes: d.byteLength }); }
  close() { this.closed = true; }
};
globalThis.__voice = { status: { available: true, state: "ready", supportsStreaming: true, supportsBufferedStreaming: false }, routes: {} };
globalThis.__fetchReply = (url, opts) => {
  const route = url === "/api/voice/status" ? { status: 200, body: __voice.status } : __voice.routes[url] && __voice.routes[url].shift();
  if (!route) return new Promise(() => {});
  return Promise.resolve({ ok: route.status < 300, status: route.status, json: () => Promise.resolve(route.body) });
};
const settle = async () => { for (let i = 0; i < 80; i++) await Promise.resolve(); };
const chunk = (node) => node.port.onmessage({ data: { type: "chunk", pcm: new Float32Array(8000) } });
const frame = (ws, m) => ws.onmessage({ data: JSON.stringify(m) });
const keydown = (key, target) => {
  const ev = { key, target, shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, defaultPrevented: false, stopped: false,
    preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; } };
  for (const f of document.listeners.keydown || []) { if (ev.stopped) break; f(ev); }
  return ev;
};
"#;

#[tokio::test]
async fn dictating_a_card_reply_streams_live_text_and_survives_state_events() {
    let (html, st) = crate::board::two_gate_page().await;
    let scenario = format!(
        r#"async () => {{
  const base = {st};
  __voice.routes["/api/voice/stream-ticket"] = [{{ status: 200, body: {{ ticket: "tk1" }} }}];
  __voice.routes["/api/voice/post-process"] = [{{ status: 200, body: {{ text: "Looks good to me." }} }}];
  emitState(base);
  const c = () => document.querySelector('#cards [data-key="a1"]');
  openReply(c());
  const input = c().querySelector('[data-part="input"]');
  input.value = "Merge  please";
  input.setSelectionRange(6, 6);
  input.dispatch("input");
  c().querySelector('[data-part="mic"]').click();
  await settle();
  const ws = __sockets[0];
  const node = __mic.nodes[0];
  ws.onopen();
  frame(ws, {{ type: "ready" }});
  for (let i = 0; i < 3; i++) chunk(node);
  const windowed = ws.sent.filter((m) => m.bytes).length;
  frame(ws, {{ type: "update", revision: 1, text: {{ committed: "looks good", tentative: " to me" }} }});
  const acked = ws.sent.filter((m) => m.bytes).length;
  const prev = c().querySelector(".dict-prev");
  const live = {{ all: prev.textContent, tentative: prev.querySelector(".tent").textContent, pressed: c().querySelector('[data-part="mic"]').getAttribute("aria-pressed") }};
  const t = theme.pref;
  keydown("t", document.body);
  const themeKept = theme.pref === t;
  emitState({{ ...base, cards: base.cards.map((x) => x.id === "a1" ? {{ ...x, at: "2030-01-01T00:00:00Z" }} : x) }});
  const midOpen = !c().querySelector('[data-part="reply"]').hidden && c().querySelector('[data-part="input"]') === input && input.value === "Merge  please";
  emitState({{ ...base, cards: base.cards.filter((x) => x.id !== "a1") }});
  const held = !!c() && c().classList.contains("stale-item");
  frame(ws, {{ type: "update", revision: 2, text: {{ committed: "looks good to me", tentative: "" }} }});
  frame(ws, {{ type: "update", revision: 3, text: {{ committed: "looks good to me", tentative: "" }} }});
  c().querySelector(".dict-acts .btn").click();
  const flushed = node.port.sent.slice();
  node.port.onmessage({{ data: {{ type: "flushed" }} }});
  const finish = ws.sent[ws.sent.length - 1];
  frame(ws, {{ type: "finished", text: "looks good to me" }});
  await settle();
  const pp = fetches.find((f) => f.url === "/api/voice/post-process");
  return {{
    url: ws.url, start: ws.sent[0], module: __mic.module, node: node.name, max: node.opts.processorOptions.maxSeconds,
    windowed, acked, live, themeKept, midOpen, held, flushed, finish,
    value: input.value, cursor: input.selectionStart, draft: drafts.get("a1") && drafts.get("a1").value,
    pp: JSON.parse(pp.body), note: c().querySelector(".dict-msg").textContent,
    pressed: c().querySelector('[data-part="mic"]').getAttribute("aria-pressed"),
    released: [__mic.stopped, __mic.closed, ws.closed],
  }};
}}"#
    );
    let r = crate::board::run_page_async_with(&html, DICTATION, &scenario);
    assert_eq!(r["url"], "ws://127.0.0.1:47731/api/voice/stream?ticket=tk1", "{r}");
    assert_eq!(r["start"]["type"], "start", "{r}");
    assert_eq!(r["start"]["options"]["speechLanguage"], "auto", "{r}");
    assert_eq!(
        (r["module"].as_str(), r["node"].as_str(), r["max"].as_i64()),
        (Some("/pcm-worklet.js"), Some("t3-pcm"), Some(300))
    );
    assert_eq!((r["windowed"].as_i64(), r["acked"].as_i64()), (Some(2), Some(3)), "two chunks in flight: {r}");
    assert_eq!(r["live"], json!({"all": "looks good to me", "tentative": " to me", "pressed": "true"}), "{r}");
    assert_eq!(r["themeKept"], true, "single-key shortcuts stay off while recording: {r}");
    assert_eq!(r["midOpen"], true, "a state event must not reset the reply being dictated: {r}");
    assert_eq!(r["held"], true, "a resolved card stays while its reply is dictated: {r}");
    assert_eq!(r["flushed"], json!(["flush"]), "{r}");
    assert_eq!(r["finish"], json!({"type": "finish"}), "{r}");
    assert_eq!(r["value"], "Merge Looks good to me. please", "{r}");
    assert_eq!(r["cursor"], 23, "{r}");
    assert_eq!(r["draft"], "Merge Looks good to me. please", "{r}");
    assert_eq!(r["pp"]["transcript"], "looks good to me", "{r}");
    assert_eq!(r["pp"]["draft"], json!({"text": "Merge  please", "selection": {"start": 6, "end": 6}}), "{r}");
    assert_eq!(r["pp"]["options"]["speechPostProcessingPrompt"], json!({"mode": "default", "customInstructions": ""}));
    assert!(r["note"].as_str().unwrap().contains("changed while you dictated"), "{r}");
    assert_eq!(r["pressed"], "false", "{r}");
    assert_eq!(r["released"], json!([1, 1, true]), "{r}");
}

#[tokio::test]
async fn dictating_a_question_falls_back_to_one_shot_and_retries_a_busy_engine() {
    let (html, _) = crate::board::two_gate_page().await;
    let prelude = format!(
        "{DICTATION}\nglobalThis.__storage = {{ \"t3board.dictation.cleanup\": \"off\" }};\n__voice.status = {{ available: true, state: \"ready\", supportsStreaming: false, supportsBufferedStreaming: false }};"
    );
    let scenario = r#"async () => {
  __voice.routes["/api/voice/transcribe"] = [
    { status: 400, body: { code: "invalid_request", reason: "speech_busy", traceId: "t1" } },
    { status: 200, body: { text: "world" } },
    { status: 200, body: { text: "again" } },
  ];
  __voice.routes["/api/ask"] = [{ status: 200, body: { ok: true } }];
  openComposer("ask");
  const q = document.getElementById("question");
  q.value = "Hello";
  const mic = document.getElementById("ask-mic");
  const box = document.getElementById("ask-dict");
  mic.click();
  await settle();
  chunk(__mic.nodes[0]);
  const hint = box.querySelector(".dict-msg").textContent;
  mic.click();
  __mic.nodes[0].port.onmessage({ data: { type: "flushed" } });
  await settle();
  const busy = { note: box.querySelector(".dict-msg").textContent, value: q.value, retry: [...box.querySelectorAll(".dict-acts .btn")].some((b) => b.textContent === "Retry" && !b.hidden) };
  const body = fetches.filter((f) => f.url === "/api/voice/transcribe")[0].body;
  const len = new DataView(body.buffer).getUint32(0, true);
  const opts = JSON.parse(String.fromCharCode(...body.slice(4, 4 + len)));
  [...box.querySelectorAll(".dict-acts .btn")].find((b) => b.textContent === "Retry").click();
  await settle();
  const retried = q.value;

  mic.click();
  await settle();
  chunk(__mic.nodes[1]);
  const esc = keydown("Escape", q);
  const cancelled = { value: q.value, session: dict.session === null, prevented: esc.defaultPrevented, composer: composerFrom.open, stopped: __mic.stopped };

  mic.click();
  await settle();
  chunk(__mic.nodes[2]);
  q.dispatch("keydown", { key: "Enter", shiftKey: false, isComposing: false });
  const waiting = { asks: fetches.filter((f) => f.url === "/api/ask").length, flush: __mic.nodes[2].port.sent.slice(), hint: box.querySelector(".dict-msg").textContent };
  __mic.nodes[2].port.onmessage({ data: { type: "flushed" } });
  await settle();
  const asks = fetches.filter((f) => f.url === "/api/ask");
  return {
    hint, busy, len: body.length, optsLen: len, opts, retried, cancelled, waiting,
    asks: asks.map((f) => JSON.parse(f.body).question),
    posts: fetches.filter((f) => f.url === "/api/voice/post-process").length,
    sockets: __sockets.length,
  };
}"#;
    let r = crate::board::run_page_async_with(&html, &prelude, scenario);
    assert_eq!(r["hint"], "Transcribes when you stop.", "{r}");
    assert!(r["busy"]["note"].as_str().unwrap().starts_with("T3 Code is busy"), "{r}");
    assert_eq!(r["busy"]["value"], "Hello", "{r}");
    assert_eq!(r["busy"]["retry"], true, "{r}");
    let opts_len = r["optsLen"].as_u64().unwrap();
    assert_eq!(r["len"].as_u64().unwrap(), 4 + opts_len + 8000 * 4, "{r}");
    assert_eq!(r["opts"]["speechSilenceFiltering"], true, "{r}");
    assert_eq!(r["retried"], "Hello world", "{r}");
    assert_eq!(
        r["cancelled"],
        json!({"value": "Hello world", "session": true, "prevented": true, "composer": true, "stopped": 2}),
        "{r}"
    );
    assert_eq!(r["waiting"]["asks"], 0, "{r}");
    assert_eq!(r["waiting"]["flush"], json!(["flush"]), "{r}");
    assert_eq!(r["waiting"]["hint"], "Asks once the text is in.", "{r}");
    assert_eq!(r["asks"], json!(["Hello world again"]), "{r}");
    assert_eq!(r["posts"], 0, "cleanup is off: {r}");
    assert_eq!(r["sockets"], 0, "no stream without streaming support: {r}");
}

#[tokio::test]
async fn a_stream_that_cannot_open_falls_back_to_one_shot() {
    let (html, _) = crate::board::two_gate_page().await;
    let prelude = format!("{DICTATION}\nglobalThis.__storage = {{ \"t3board.dictation.cleanup\": \"off\" }};");
    let scenario = r#"async () => {
  __voice.routes["/api/voice/stream-ticket"] = [{ status: 502, body: { error: "inspan streams voice only from a local http:// T3 Code" } }];
  __voice.routes["/api/voice/transcribe"] = [{ status: 200, body: { text: "over https" } }];
  openComposer("ask");
  const q = document.getElementById("question");
  q.value = "Works";
  const box = document.getElementById("ask-dict");
  document.getElementById("ask-mic").click();
  await settle();
  chunk(__mic.nodes[0]);
  const hint = box.querySelector(".dict-msg").textContent;
  const mode = dict.session && dict.session.mode;
  document.getElementById("ask-mic").click();
  __mic.nodes[0].port.onmessage({ data: { type: "flushed" } });
  await settle();
  return { hint, mode, value: q.value, sockets: __sockets.length, once: fetches.filter((f) => f.url === "/api/voice/transcribe").length };
}"#;
    let r = crate::board::run_page_async_with(&html, &prelude, scenario);
    assert_eq!(r["mode"], "once", "{r}");
    assert_eq!(r["hint"], "Live text is unavailable, so this transcribes when you stop.", "{r}");
    assert_eq!(r["value"], "Works over https", "{r}");
    assert_eq!((r["sockets"].as_i64(), r["once"].as_i64()), (Some(0), Some(1)), "{r}");
}

#[tokio::test]
async fn cancelling_or_failing_after_the_decision_changed_keeps_a_warning() {
    let (html, st) = crate::board::two_gate_page().await;
    let prelude = format!(
        "{DICTATION}\nglobalThis.__storage = {{ \"t3board.dictation.cleanup\": \"off\" }};\n__voice.status = {{ available: true, state: \"ready\", supportsStreaming: false, supportsBufferedStreaming: false }};"
    );
    let scenario = format!(
        r#"async () => {{
  const base = {st};
  __voice.routes["/api/voice/transcribe"] = [
    {{ status: 500, body: {{ error: "engine down" }} }},
    {{ status: 500, body: {{ error: "still down" }} }},
    {{ status: 200, body: {{ text: "more" }} }},
    {{ status: 200, body: {{ text: "done" }} }},
  ];
  const at = (when) => emitState({{ ...base, cards: base.cards.map((x) => x.id === "a1" ? {{ ...x, at: when }} : x) }});
  emitState(base);
  const c = () => document.querySelector('#cards [data-key="a1"]');
  openReply(c());
  const input = c().querySelector('[data-part="input"]');
  input.value = "Old reply";
  input.dispatch("input");
  const mic = c().querySelector('[data-part="mic"]');
  const msg = () => c().querySelector(".dict-msg").textContent;
  mic.click();
  await settle();
  chunk(__mic.nodes[0]);
  at("2030-01-01T00:00:00Z");
  keydown("Escape", input);
  const cancelled = {{ note: msg(), value: input.value, open: !c().querySelector('[data-part="reply"]').hidden }};
  mic.click();
  await settle();
  chunk(__mic.nodes[1]);
  at("2030-01-02T00:00:00Z");
  mic.click();
  __mic.nodes[1].port.onmessage({{ data: {{ type: "flushed" }} }});
  await settle();
  const failed = msg();
  [...c().querySelectorAll(".dict-acts .btn")].find((b) => b.textContent === "Retry").click();
  await settle();
  const retried = msg();
  c().querySelector('.dict-acts .btn.quiet').click();
  mic.click();
  const starting = dict.session && dict.session.phase;
  at("2030-01-03T00:00:00Z");
  input.closest("form").requestSubmit();
  await settle();
  const startup = {{ starting, note: msg(), sending: pending.has("a1"), session: dict.session === null }};
  const record = async () => {{
    mic.click();
    await settle();
    const node = __mic.nodes[__mic.nodes.length - 1];
    chunk(node);
    input.closest("form").requestSubmit();
    node.port.onmessage({{ data: {{ type: "flushed" }} }});
    await settle();
  }};
  await record();
  const rerecorded = {{ note: msg(), sending: pending.has("a1"), value: input.value }};
  input.value += ".";
  input.dispatch("input");
  await record();
  return {{ cancelled, failed, retried, startup, rerecorded, edited: {{ sending: pending.has("a1"), value: input.value }} }};
}}"#
    );
    let r = crate::board::run_page_async_with(&html, &prelude, &scenario);
    let moved = "This decision changed while you dictated.";
    assert!(r["cancelled"]["note"].as_str().unwrap().contains(moved), "{r}");
    assert_eq!((&r["cancelled"]["value"], &r["cancelled"]["open"]), (&json!("Old reply"), &json!(true)), "{r}");
    assert!(r["failed"].as_str().unwrap().starts_with("Transcription failed: engine down."), "{r}");
    assert!(r["failed"].as_str().unwrap().contains(moved), "{r}");
    assert!(r["retried"].as_str().unwrap().starts_with("Transcription failed: still down."), "{r}");
    assert!(r["retried"].as_str().unwrap().contains(moved), "{r}");
    assert_eq!(r["startup"]["starting"], "starting", "{r}");
    assert!(r["startup"]["note"].as_str().unwrap().contains(moved), "{r}");
    assert_eq!((&r["startup"]["sending"], &r["startup"]["session"]), (&json!(false), &json!(true)), "{r}");
    assert!(r["rerecorded"]["note"].as_str().unwrap().contains(moved), "{r}");
    assert_eq!(
        (&r["rerecorded"]["sending"], &r["rerecorded"]["value"]),
        (&json!(false), &json!("Old reply more")),
        "{r}"
    );
    assert_eq!((&r["edited"]["sending"], &r["edited"]["value"]), (&json!(true), &json!("Old reply more. done")), "{r}");
}
