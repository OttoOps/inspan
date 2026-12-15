use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::clock::{Clock, iso, minutes_since, parse_ts, plus_minutes};
use crate::platform::{ProcessIdentity, exe_name, home, process_exe};
use crate::store::{Store, StoredToken, StoredVoiceToken};
use crate::t3::{BoxFut, T3Client, T3Error, T3Status, VoiceSession, truncate_chars, unwrap_tool_result_redacted};
use crate::upstream::is_loopback_host;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
pub const LABEL: &str = "inspan";
pub const VOICE_LABEL: &str = "inspan-voice";
const LEGACY_LABEL: &str = "t3-codemode";
const LEGACY_VOICE_LABEL: &str = "t3-codemode-voice";
const VOICE_SCOPE: &str = "orchestration:operate";
const VOICE_TTL: &str = "30d";
const VOICE_TTL_MINUTES: f64 = 30.0 * 24.0 * 60.0;
const REDIRECT: &str = "http://127.0.0.1/callback";
const SCOPES: &[&str] = &["orchestration:read", "orchestration:operate", "settings:write", "source-control:write"];
const REFRESH_MINUTES: f64 = 3.0 * 24.0 * 60.0;
const QUICK_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const CLI_TIMEOUT: Duration = Duration::from_secs(60);

pub fn t3_home() -> PathBuf {
    std::env::var("T3CODE_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".t3"))
}

struct Runtime {
    origin: String,
    record: Value,
}

impl Runtime {
    fn pid(&self) -> Option<u32> {
        self.record["pid"].as_u64().and_then(|p| u32::try_from(p).ok())
    }
}

fn runtime() -> Result<Runtime, T3Error> {
    runtime_in(&t3_home())
}

fn runtime_in(t3_home: &Path) -> Result<Runtime, T3Error> {
    let path = t3_home.join("userdata").join("server-runtime.json");
    let explicit = std::env::var("INSPAN_T3_ORIGIN").ok().filter(|s| !s.is_empty());
    let parsed = std::fs::read_to_string(&path)
        .map_err(|_| T3Error::Unavailable(format!("T3 Code is not running here: no readable {}", path.display())))
        .and_then(|raw| {
            serde_json::from_str::<Value>(&raw).map_err(|e| T3Error::Unavailable(format!("{}: {e}", path.display())))
        });
    if let Some(origin) = explicit {
        return checked(origin, parsed.unwrap_or_default(), "INSPAN_T3_ORIGIN");
    }
    let v = parsed?;
    let origin = v["origin"]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| format!("http://127.0.0.1:{}", v["port"].as_u64().unwrap_or(3773)));
    checked(origin, v, &path.display().to_string())
}

fn checked(origin: String, record: Value, source: &str) -> Result<Runtime, T3Error> {
    let origin = origin.trim_end_matches('/').to_string();
    if private_origin(&origin) {
        return Ok(Runtime { origin, record });
    }
    let shown = reqwest::Url::parse(&origin).ok().filter(|u| matches!(u.scheme(), "http" | "https")).and_then(|u| {
        Some(format!("{}://{}{}", u.scheme(), u.host_str()?, u.port().map(|p| format!(":{p}")).unwrap_or_default()))
    });
    let what = match shown {
        Some(o) => format!("the T3 Code origin {o}"),
        None => "a T3 Code origin that is not an http:// or https:// URL".into(),
    };
    Err(T3Error::Unavailable(format!(
        "inspan refuses {what} from {source}: it sends its T3 bearer tokens only to a loopback http:// or an https:// origin; point it at a loopback or https:// T3 Code"
    )))
}

pub fn private_origin(origin: &str) -> bool {
    reqwest::Url::parse(origin).is_ok_and(|u| match u.scheme() {
        "https" => u.host_str().is_some(),
        "http" => is_loopback_host(u.host_str().unwrap_or_default()),
        _ => false,
    })
}

pub fn t3_pid() -> Option<u32> {
    let pid = runtime().ok()?.pid()?;
    let name = exe_name("t3");
    process_exe(pid).filter(|real| real.file_name().is_some_and(|n| n.eq_ignore_ascii_case(&name))).map(|_| pid)
}

pub fn server_identity_in(t3_home: &Path) -> Result<ProcessIdentity, String> {
    let runtime = runtime_in(t3_home).map_err(|e| e.to_string())?;
    let file = t3_home.join("userdata").join("server-runtime.json");
    let pid = runtime.pid().ok_or_else(|| format!("{} names no server pid", file.display()))?;
    let names = [exe_name("t3"), exe_name("t3code")];
    let server = ProcessIdentity::capture(pid)
        .filter(|id| id.exe().file_name().is_some_and(|n| names.iter().any(|m| n.eq_ignore_ascii_case(m))))
        .ok_or_else(|| format!("{} names no live t3 or t3code process", file.display()))?;
    if !owns_runtime(&server, t3_home, &runtime.record) {
        return Err(format!("cannot verify that process {pid} owns {}", file.display()));
    }
    Ok(server)
}

#[cfg(target_os = "linux")]
fn owns_runtime(server: &ProcessIdentity, t3_home: &Path, record: &Value) -> bool {
    if !record["startedAt"].as_str().and_then(parse_ts).is_some_and(|at| server.started_by(at)) {
        return false;
    }
    let userdata = t3_home.join("userdata");
    if record.get("ownerId").is_some() {
        return server.holds_write_lock(&userdata.join("server-owner.sqlite"));
    }
    ["statev2.sqlite", "state.sqlite"].iter().any(|db| server.has_open_file(&userdata.join(db)))
}

#[cfg(not(target_os = "linux"))]
fn owns_runtime(_: &ProcessIdentity, _: &Path, _: &Value) -> bool {
    false
}

pub fn server_pid_in(t3_home: &Path) -> Result<u32, String> {
    server_identity_in(t3_home).map(|id| id.pid())
}

pub fn find_t3_binary() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("INSPAN_T3_BIN") {
        return Some(PathBuf::from(p));
    }
    let name = exe_name("t3");
    if let Some(real) = t3_pid().and_then(process_exe) {
        return Some(real);
    }
    let home = t3_home();
    newest_binary(&home.join("wsl-runtime"), Some("sha256-"), &name)
        .or_else(|| newest_binary(&home.join("runtime").join("versions"), None, &name))
}

fn newest_binary(dir: &Path, prefix: Option<&str>, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| prefix.is_none_or(|p| e.file_name().to_string_lossy().starts_with(p)))
        .map(|e| e.path().join(name))
        .filter(|p| p.is_file())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

fn random_b64(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("system randomness");
    URL_SAFE_NO_PAD.encode(b)
}

fn json_from_cli(out: &str) -> Option<Value> {
    let start = out.find(['{', '['])?;
    serde_json::from_str(&out[start..]).ok()
}

async fn run_t3(bin: &PathBuf, args: &[&str]) -> Result<String, T3Error> {
    let run =
        tokio::process::Command::new(bin).args(args).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
    let out = tokio::time::timeout(CLI_TIMEOUT, run)
        .await
        .map_err(|_| T3Error::Unavailable(format!("`t3 {}` did not finish in {CLI_TIMEOUT:?}", args[..2].join(" "))))?
        .map_err(|e| T3Error::Unavailable(format!("could not run {}: {e}", bin.display())))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(T3Error::Unavailable(format!(
            "`t3 {}` failed: {}",
            args[..2].join(" "),
            truncate_chars(err.trim(), 300)
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

enum PostError {
    CallCancelled,
    Status(u16, String),
    Transport(String),
    Runtime(String),
}

struct Session {
    origin: String,
    token: String,
    id: Option<String>,
}

pub struct HttpT3 {
    http: reqwest::Client,
    store: Arc<Store>,
    clock: Arc<dyn Clock>,
    acquiring: tokio::sync::Mutex<()>,
    token: RwLock<Option<StoredToken>>,
    recent_tokens: Mutex<Vec<String>>,
    session: tokio::sync::Mutex<Option<Session>>,
    next_id: AtomicU64,
    status: Mutex<T3Status>,
    label: String,
    legacy_labels: Vec<String>,
    voice_acquiring: tokio::sync::Mutex<()>,
    voice: RwLock<Option<StoredVoiceToken>>,
    voice_label: String,
    legacy_voice_labels: Vec<String>,
}

fn parse_body(content_type: &str, raw: &str) -> Result<Value, String> {
    if content_type.contains("text/event-stream") {
        let last = raw.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim).rfind(|l| !l.is_empty());
        return match last {
            Some(d) => serde_json::from_str(d).map_err(|e| e.to_string()),
            None => Err("empty event stream from /mcp".into()),
        };
    }
    if raw.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(raw).map_err(|e| e.to_string())
}

impl HttpT3 {
    pub fn new(store: Arc<Store>, clock: Arc<dyn Clock>) -> HttpT3 {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");
        let token = store.token_get().ok().flatten();
        let voice = store.voice_token_get().ok().flatten();
        let label = instance_label(store.path());
        let voice_label = voice_label(store.path());
        let (legacy, legacy_voice) =
            (legacy_labels(LEGACY_LABEL, store.path()), legacy_labels(LEGACY_VOICE_LABEL, store.path()));
        HttpT3 {
            http,
            store,
            clock,
            acquiring: tokio::sync::Mutex::new(()),
            token: RwLock::new(token),
            recent_tokens: Mutex::new(Vec::new()),
            session: tokio::sync::Mutex::new(None),
            next_id: AtomicU64::new(1),
            status: Mutex::new(T3Status::default()),
            label,
            legacy_labels: legacy,
            voice_acquiring: tokio::sync::Mutex::new(()),
            voice: RwLock::new(voice),
            voice_label,
            legacy_voice_labels: legacy_voice,
        }
    }

    fn token_fresh(&self, t: &StoredToken) -> bool {
        self.fresh(&t.expires_at)
    }

    fn fresh(&self, expires_at: &str) -> bool {
        minutes_since(&*self.clock, Some(expires_at)).is_some_and(|m| -m > REFRESH_MINUTES)
    }

    pub async fn ensure_token(&self, force: bool) -> Result<StoredToken, T3Error> {
        let seen = self.token.read().unwrap().clone();
        if let Some(t) = &seen
            && !force
            && self.token_fresh(t)
        {
            return Ok(t.clone());
        }
        let _g = self.acquiring.lock().await;
        let now = self.token.read().unwrap().clone();
        if let Some(t) = &now
            && (now != seen || (!force && self.token_fresh(t)))
        {
            return Ok(t.clone());
        }
        self.acquire().await
    }

    async fn acquire(&self) -> Result<StoredToken, T3Error> {
        let rt = runtime()?;
        let bin =
            find_t3_binary().ok_or_else(|| T3Error::Unavailable("no t3 binary found; set INSPAN_T3_BIN".into()))?;
        let origin = rt.origin;
        let reg = self
            .post_json(
                &format!("{origin}/oauth/mcp/register"),
                &json!({"client_name": self.label, "redirect_uris": [REDIRECT]}),
            )
            .await?;
        let client_id =
            reg["client_id"].as_str().ok_or_else(|| T3Error::Unavailable("register: no client_id".into()))?.to_string();
        let mut args = vec!["auth", "pairing", "create", "--ttl", "5m", "--label", self.label.as_str(), "--json"];
        for s in SCOPES {
            args.extend(["--scope", s]);
        }
        let out = run_t3(&bin, &args).await?;
        let pairing =
            json_from_cli(&out).ok_or_else(|| T3Error::Unavailable("pairing create: no JSON output".into()))?;
        let code = ["credential", "token", "code"]
            .iter()
            .find_map(|k| pairing[*k].as_str())
            .ok_or_else(|| T3Error::Unavailable("pairing create: no pairing code in its output".into()))?
            .to_string();
        let verifier = random_b64(32);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random_b64(12);
        let resource = format!("{origin}/mcp");
        let decision = self
            .post_json(
                &format!("{origin}/oauth/mcp/decision"),
                &json!({
                    "authorization": {"response_type": "code", "client_id": client_id, "redirect_uri": REDIRECT,
                        "code_challenge": challenge, "code_challenge_method": "S256", "state": state, "resource": resource},
                    "decision": {"_tag": "pairing-code", "access": "full-access", "code": code}
                }),
            )
            .await?;
        let redirect =
            decision["redirectTo"].as_str().ok_or_else(|| T3Error::Unavailable("decision: no redirectTo".into()))?;
        let url = reqwest::Url::parse(redirect)
            .or_else(|_| reqwest::Url::parse(&origin).and_then(|o| o.join(redirect)))
            .map_err(|e| T3Error::Unavailable(format!("decision: bad redirectTo: {e}")))?;
        let q = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
        if q("state").as_deref() != Some(state.as_str()) {
            return Err(T3Error::Unavailable("decision: state mismatch".into()));
        }
        let auth_code = q("code").ok_or_else(|| T3Error::Unavailable("decision: no authorization code".into()))?;
        let resp = self
            .http
            .post(format!("{origin}/oauth/mcp/token"))
            .timeout(QUICK_TIMEOUT)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", auth_code.as_str()),
                ("redirect_uri", REDIRECT),
                ("client_id", client_id.as_str()),
                ("code_verifier", verifier.as_str()),
                ("resource", resource.as_str()),
            ])
            .send()
            .await
            .map_err(|e| T3Error::Unavailable(format!("token: {e}")))?;
        let status = resp.status();
        let body: Value = resp.json().await.map_err(|e| T3Error::Unavailable(format!("token: {e}")))?;
        if !status.is_success() {
            return Err(T3Error::Unavailable(format!("token: HTTP {status}: {}", body["error"])));
        }
        let access =
            body["access_token"].as_str().ok_or_else(|| T3Error::Unavailable("token: no access_token".into()))?;
        let ttl = body["expires_in"].as_f64().unwrap_or(3600.0);
        let now = self.clock.now();
        let token = StoredToken {
            access_token: access.to_string(),
            client_id,
            expires_at: iso(crate::clock::plus_minutes(now, ttl / 60.0)),
            obtained_at: iso(now),
        };
        self.store.token_set(&token).map_err(|e| T3Error::Unavailable(format!("store: {e}")))?;
        self.replace_token(Some(token.clone()));
        *self.session.lock().await = None;
        match revoke_sessions(&bin, &self.label, &self.legacy_labels, None).await {
            Ok(ids) if !ids.is_empty() => tracing::info!(revoked = ?ids, "revoked older inspan sessions"),
            Ok(_) => {}
            Err(e) => tracing::warn!("could not revoke older inspan sessions: {e}"),
        }
        tracing::info!(expires_at = %token.expires_at, "acquired a T3 OAuth session");
        Ok(token)
    }

    async fn post_json(&self, url: &str, body: &Value) -> Result<Value, T3Error> {
        let resp = self
            .http
            .post(url)
            .timeout(QUICK_TIMEOUT)
            .json(body)
            .send()
            .await
            .map_err(|e| T3Error::Unavailable(format!("{url}: {e}")))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(T3Error::Unavailable(format!(
                "{url}: HTTP {status}: {}",
                truncate_chars(&self.redact(text), 300)
            )));
        }
        serde_json::from_str(&text).map_err(|e| T3Error::Unavailable(format!("{url}: {e}")))
    }

    async fn post_mcp(
        &self,
        origin: &str,
        token: &str,
        sid: Option<&str>,
        body: &Value,
        timeout: Duration,
    ) -> Result<(Option<String>, Value), PostError> {
        let mut req = self
            .http
            .post(format!("{origin}/mcp"))
            .timeout(timeout)
            .bearer_auth(token)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", PROTOCOL_VERSION)
            .json(body);
        if let Some(s) = sid {
            req = req.header("Mcp-Session-Id", s);
        }
        let resp = req.send().await.map_err(|e| PostError::Transport(e.to_string()))?;
        let status = resp.status();
        let new_sid = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(String::from);
        let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let raw = resp.text().await.map_err(|e| PostError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(PostError::Status(status.as_u16(), truncate_chars(&self.redact_with(raw, Some(token)), 300)));
        }
        let v = parse_body(&ct, &raw).map_err(PostError::Transport)?;
        Ok((new_sid, v))
    }

    async fn session(&self, token: &StoredToken) -> Result<(String, Option<String>), PostError> {
        let origin = runtime().map_err(|e| PostError::Runtime(e.message().to_string()))?.origin;
        let mut guard = self.session.lock().await;
        if let Some(s) = guard.as_ref().filter(|s| s.token == token.access_token && s.origin == origin) {
            return Ok((s.origin.clone(), s.id.clone()));
        }
        let deadline = tokio::time::Instant::now() + QUICK_TIMEOUT;
        let left = || deadline.saturating_duration_since(tokio::time::Instant::now());
        let init = json!({"jsonrpc": "2.0", "id": self.next_id.fetch_add(1, Ordering::Relaxed), "method": "initialize",
            "params": {"protocolVersion": PROTOCOL_VERSION, "capabilities": {},
                       "clientInfo": {"name": LABEL, "version": env!("CARGO_PKG_VERSION")}}});
        let (sid, res) = self.post_mcp(&origin, &token.access_token, None, &init, left()).await?;
        if res.get("result").is_none() {
            let redacted = self.redact_with(res.to_string(), Some(&token.access_token));
            return Err(PostError::Transport(format!("MCP initialize failed: {}", truncate_chars(&redacted, 300))));
        }
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        self.post_mcp(&origin, &token.access_token, sid.as_deref(), &note, left()).await?;
        *guard = Some(Session { origin: origin.clone(), token: token.access_token.clone(), id: sid.clone() });
        Ok((origin, sid))
    }

    fn note_status(&self, err: Option<&str>) {
        let mut st = self.status.lock().unwrap();
        if err.is_none() && !st.connected {
            st.reconnects += 1;
        }
        st.connected = err.is_none();
        st.last_error = err.map(|e| self.redact(e.to_string()));
    }

    fn remember_rotated_token(&self, old: Option<StoredToken>) {
        let Some(old) = old.map(|t| t.access_token).filter(|s| !s.is_empty()) else { return };
        let mut recent = self.recent_tokens.lock().unwrap();
        recent.retain(|s| s != &old);
        recent.push(old);
        if recent.len() > 8 {
            let excess = recent.len() - 8;
            recent.drain(0..excess);
        }
    }

    fn replace_token(&self, next: Option<StoredToken>) {
        let prev = std::mem::replace(&mut *self.token.write().unwrap(), next);
        self.remember_rotated_token(prev);
    }

    fn redact_with(&self, text: String, extra: Option<&str>) -> String {
        let mcp = self.token.read().unwrap().as_ref().map(|t| t.access_token.clone());
        let voice = self.voice.read().unwrap().as_ref().map(|t| t.access_token.clone());
        let recent = self.recent_tokens.lock().unwrap().clone();
        let mut secrets: Vec<String> = [mcp, voice, extra.map(String::from)]
            .into_iter()
            .flatten()
            .chain(recent)
            .filter(|s| !s.is_empty())
            .collect();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        secrets.into_iter().fold(
            text,
            |text, secret| {
                if text.contains(&secret) { text.replace(&secret, "[redacted]") } else { text }
            },
        )
    }

    async fn call_tool(
        &self,
        tool: &str,
        args: Value,
        before: Option<&mut crate::t3::BeforePost<'_>>,
    ) -> Result<(Value, Option<String>), T3Error> {
        let (res, used_token) = self
            .rpc_with_token("tools/call", json!({"name": tool, "arguments": args}), before)
            .await
            .map_err(|e| match e {
                T3Error::Tool(m) => T3Error::Tool(self.redact(format!("{tool}: {m}"))),
                other => other,
            })?;
        let val = unwrap_tool_result_redacted(tool, &res, |m| self.redact_with(m, Some(&used_token.access_token)))?;
        Ok((val, Some(token_namespace(&used_token))))
    }

    async fn rpc(&self, method: &str, params: Value) -> Result<Value, T3Error> {
        self.rpc_with_token(method, params, None).await.map(|(v, _)| v)
    }

    async fn rpc_with_token(
        &self,
        method: &str,
        params: Value,
        mut before: Option<&mut crate::t3::BeforePost<'_>>,
    ) -> Result<(Value, StoredToken), T3Error> {
        let mut reauthed = false;
        let mut reinit = false;
        let timeout = if method == "tools/call" { CALL_TIMEOUT } else { QUICK_TIMEOUT };
        loop {
            let token = match self.ensure_token(false).await {
                Ok(t) => t,
                Err(e) => {
                    self.note_status(Some(e.message()));
                    return Err(e);
                }
            };
            let attempt = async {
                let (origin, sid) = self.session(&token).await?;
                if let Some(check) = before.as_mut()
                    && !check(
                        Some(token_namespace(&token)),
                        params["arguments"]["clientRequestId"]
                            .as_str()
                            .and_then(|id| mcp_launch_id(&token.access_token, id)),
                    )
                {
                    return Err(PostError::CallCancelled);
                }
                let body = json!({"jsonrpc": "2.0", "id": self.next_id.fetch_add(1, Ordering::Relaxed), "method": method, "params": params.clone()});
                self.post_mcp(&origin, &token.access_token, sid.as_deref(), &body, timeout).await.map(|(_, v)| v)
            };
            match attempt.await {
                Ok(v) => {
                    self.note_status(None);
                    if let Some(e) = v.get("error") {
                        let msg = e["message"].as_str().map(String::from).unwrap_or_else(|| e.to_string());
                        return Err(T3Error::Tool(self.redact_with(msg, Some(&token.access_token))));
                    }
                    return Ok((v["result"].clone(), token));
                }
                Err(PostError::Status(401, _)) if !reauthed => {
                    reauthed = true;
                    *self.session.lock().await = None;
                    let mut guard = self.token.write().unwrap();
                    if guard.as_ref().is_some_and(|t| t.access_token == token.access_token) {
                        let stored = self.store.token_get().ok().flatten();
                        let prev = if stored.as_ref().is_some_and(|t| t.access_token != token.access_token) {
                            std::mem::replace(&mut *guard, stored)
                        } else {
                            let _ = self.store.token_clear();
                            guard.take()
                        };
                        drop(guard);
                        self.remember_rotated_token(prev);
                    }
                }
                Err(PostError::Status(400 | 404, _)) if !reinit => {
                    reinit = true;
                    *self.session.lock().await = None;
                }
                Err(e) => {
                    let msg = match e {
                        PostError::CallCancelled => {
                            return Err(T3Error::Unavailable("request reservation changed".into()));
                        }
                        PostError::Status(code, body) => format!("T3 /mcp HTTP {code}: {body}"),
                        PostError::Transport(m) => format!("T3 is unreachable: {m}"),
                        PostError::Runtime(m) => m,
                    };
                    let msg = self.redact_with(msg, Some(&token.access_token));
                    self.note_status(Some(&msg));
                    *self.session.lock().await = None;
                    return Err(T3Error::Unavailable(msg));
                }
            }
        }
    }

    pub async fn ensure_voice_token(&self, rejected: Option<&str>) -> Result<StoredVoiceToken, T3Error> {
        let usable = |t: &StoredVoiceToken| Some(t.access_token.as_str()) != rejected && self.fresh(&t.expires_at);
        if let Some(t) = self.voice.read().unwrap().clone().filter(usable) {
            return Ok(t);
        }
        let _g = self.voice_acquiring.lock().await;
        if let Some(t) = self.voice.read().unwrap().clone().filter(usable) {
            return Ok(t);
        }
        if let Some(t) = self.store.voice_token_get().ok().flatten().filter(usable) {
            *self.voice.write().unwrap() = Some(t.clone());
            return Ok(t);
        }
        if let Some(r) = rejected {
            let mut held = self.voice.write().unwrap();
            if held.as_ref().is_some_and(|t| t.access_token == r) {
                *held = None;
            }
            drop(held);
            let _ = self.store.voice_token_drop(r);
        }
        self.acquire_voice().await
    }

    async fn acquire_voice(&self) -> Result<StoredVoiceToken, T3Error> {
        let bin =
            find_t3_binary().ok_or_else(|| T3Error::Unavailable("no t3 binary found; set INSPAN_T3_BIN".into()))?;
        let args = [
            "auth",
            "session",
            "issue",
            "--scope",
            VOICE_SCOPE,
            "--label",
            self.voice_label.as_str(),
            "--ttl",
            VOICE_TTL,
            "--json",
        ];
        let out = run_t3(&bin, &args).await?;
        let issued = json_from_cli(&out).ok_or_else(|| T3Error::Unavailable("session issue: no JSON output".into()))?;
        let access = issued["token"]
            .as_str()
            .filter(|t| !t.is_empty())
            .ok_or_else(|| T3Error::Unavailable("session issue: no token in its output".into()))?;
        let session_id = issued["sessionId"]
            .as_str()
            .ok_or_else(|| T3Error::Unavailable("session issue: no sessionId in its output".into()))?;
        let now = self.clock.now();
        let expires_at =
            issued["expiresAt"].as_str().and_then(parse_ts).unwrap_or_else(|| plus_minutes(now, VOICE_TTL_MINUTES));
        let token = StoredVoiceToken {
            access_token: access.to_string(),
            session_id: session_id.to_string(),
            expires_at: iso(expires_at),
            obtained_at: iso(now),
        };
        self.store.voice_token_set(&token).map_err(|e| T3Error::Unavailable(format!("store: {e}")))?;
        *self.voice.write().unwrap() = Some(token.clone());
        match revoke_sessions(&bin, &self.voice_label, &self.legacy_voice_labels, Some(&token.session_id)).await {
            Ok(ids) if !ids.is_empty() => tracing::info!(revoked = ?ids, "revoked older inspan voice sessions"),
            Ok(_) => {}
            Err(e) => tracing::warn!("could not revoke older inspan voice sessions: {e}"),
        }
        tracing::info!(expires_at = %token.expires_at, "acquired a T3 voice session");
        Ok(token)
    }

    async fn voice_session_for(&self, rejected: Option<&str>) -> Result<VoiceSession, T3Error> {
        let origin = runtime()?.origin;
        let token = self
            .ensure_voice_token(rejected)
            .await
            .map_err(|e| T3Error::Unavailable(self.redact(e.message().to_string())))?;
        Ok(VoiceSession { origin, token: token.access_token })
    }

    pub fn token_expiry(&self) -> Option<String> {
        self.token.read().unwrap().as_ref().map(|t| t.expires_at.clone())
    }

    pub async fn force_acquire(&self) -> Result<StoredToken, T3Error> {
        self.ensure_token(true).await
    }
}

pub fn instance_label(store_path: &Path) -> String {
    format!("{LABEL}@{}", store_hash(store_path))
}

pub fn voice_label(store_path: &Path) -> String {
    format!("{VOICE_LABEL}@{}", store_hash(store_path))
}

fn legacy_labels(prefix: &str, store_path: &Path) -> Vec<String> {
    legacy_labels_in(prefix, store_path, &crate::platform::new_state_dir(), &crate::platform::legacy_state_dir())
}

fn legacy_labels_in(prefix: &str, store_path: &Path, new: &Path, legacy: &Path) -> Vec<String> {
    let mut paths = vec![store_path.to_path_buf()];
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    for (path, dir) in [(store_path.to_path_buf(), new.to_path_buf()), (canon(store_path), canon(new))] {
        if let Ok(rest) = path.strip_prefix(&dir) {
            paths.push(canon_existing(&legacy.join(rest)));
        }
    }
    let mut labels: Vec<String> = paths.iter().map(|p| format!("{prefix}@{}", store_hash(p))).collect();
    labels.dedup();
    labels
}

fn canon_existing(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    match (p.parent(), p.file_name()) {
        (Some(dir), Some(name)) if !dir.as_os_str().is_empty() => canon_existing(dir).join(name),
        _ => p.to_path_buf(),
    }
}

fn store_hash(store_path: &Path) -> String {
    let canon = std::fs::canonicalize(store_path).unwrap_or_else(|_| store_path.to_path_buf());
    hex8(&Sha256::digest(canon.to_string_lossy().as_bytes()))
}

fn hex8(bytes: &[u8]) -> String {
    bytes.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

async fn revoke_sessions(
    bin: &PathBuf,
    label: &str,
    legacy: &[String],
    keep: Option<&str>,
) -> Result<Vec<String>, T3Error> {
    let out = run_t3(bin, &["auth", "session", "list", "--json"]).await?;
    let list = json_from_cli(&out).ok_or_else(|| T3Error::Unavailable("session list: no JSON output".into()))?;
    let items = match &list {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o.values().find_map(|v| v.as_array().cloned()).unwrap_or_default(),
        _ => Vec::new(),
    };
    let label_of = |s: &Value| s["client"]["label"].as_str().or_else(|| s["label"].as_str()).unwrap_or("").to_string();
    let mut ours: Vec<(String, String)> = items
        .iter()
        .filter(|s| label_of(s) == label)
        .filter_map(|s| Some((s["issuedAt"].as_str().unwrap_or("").to_string(), s["sessionId"].as_str()?.to_string())))
        .collect();
    ours.sort_by_key(|(at, _)| parse_ts(at).map(|t| t.as_second()).unwrap_or(0));
    match keep {
        Some(k) => ours.retain(|(_, id)| id != k),
        None => {
            ours.pop();
        }
    }
    let stale = items.iter().filter(|s| legacy.contains(&label_of(s))).filter_map(|s| s["sessionId"].as_str());
    let mut ids: Vec<String> = ours.into_iter().map(|(_, id)| id).collect();
    ids.extend(stale.filter(|id| keep != Some(*id)).map(str::to_string));
    let mut revoked = Vec::new();
    for id in ids {
        if run_t3(bin, &["auth", "session", "revoke", &id]).await.is_ok() {
            revoked.push(id);
        }
    }
    Ok(revoked)
}

// T3's launchCommandId hashes the JSON pair [MCP caller namespace, clientRequestId].
// Only persist the resulting thread ID. Unknown session formats have no fallback.
fn mcp_launch_id(token: &str, request: &str) -> Option<String> {
    let (payload, signature) = token.split_once('.')?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    if signature.is_empty()
        || signature.contains('.')
        || claims["v"] != 1
        || claims["kind"] != "session"
        || claims["sub"] != "mcp-client"
    {
        return None;
    }
    let sid = claims["sid"].as_str().filter(|id| !id.is_empty())?;
    let pair = serde_json::to_vec(&(format!("client:{sid}"), request)).ok()?;
    let digest: String = Sha256::digest(pair).iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("mcp:launch:{digest}"))
}

fn token_namespace(t: &StoredToken) -> String {
    let mut hasher = Sha256::new();
    hasher.update(t.client_id.as_bytes());
    hasher.update([0]);
    hasher.update(t.access_token.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

impl T3Client for HttpT3 {
    fn call<'a>(&'a self, tool: &'a str, args: Value) -> BoxFut<'a, Result<Value, T3Error>> {
        Box::pin(async move { self.call_with_session(tool, args).await.map(|(v, _)| v) })
    }

    fn call_checked<'a>(
        &'a self,
        tool: &'a str,
        args: Value,
        before: &'a mut crate::t3::BeforePost<'_>,
    ) -> BoxFut<'a, Result<Value, T3Error>> {
        Box::pin(async move { self.call_tool(tool, args, Some(before)).await.map(|(v, _)| v) })
    }

    fn call_with_session<'a>(
        &'a self,
        tool: &'a str,
        args: Value,
    ) -> BoxFut<'a, Result<(Value, Option<String>), T3Error>> {
        Box::pin(self.call_tool(tool, args, None))
    }

    fn list_tools(&self) -> BoxFut<'_, Result<Vec<Value>, T3Error>> {
        Box::pin(async move {
            let mut tools = Vec::new();
            let mut cursor: Option<String> = None;
            for _ in 0..20 {
                let params = match &cursor {
                    Some(c) => json!({"cursor": c}),
                    None => json!({}),
                };
                let res = self.rpc("tools/list", params).await?;
                tools.extend(res["tools"].as_array().cloned().unwrap_or_default());
                match res["nextCursor"].as_str() {
                    Some(c) if !c.is_empty() => cursor = Some(c.to_string()),
                    _ => break,
                }
            }
            Ok(tools)
        })
    }

    fn status(&self) -> T3Status {
        let mut st = self.status.lock().unwrap().clone();
        match runtime() {
            Ok(r) => st.origin = Some(r.origin),
            Err(e) => {
                st.connected = false;
                st.last_error = Some(self.redact(e.message().to_string()));
            }
        }
        st.token_expires_at = self.token_expiry();
        st
    }

    fn redact(&self, text: String) -> String {
        self.redact_with(text, None)
    }

    fn expected_launch_id(&self, request: &str) -> Option<String> {
        mcp_launch_id(&self.token.read().unwrap().as_ref()?.access_token, request)
    }

    fn session_id(&self) -> Option<String> {
        self.token.read().unwrap().as_ref().map(token_namespace)
    }

    fn secret_values(&self) -> Vec<String> {
        let mcp = self.token.read().unwrap().as_ref().map(|t| t.access_token.clone());
        let voice = self.voice.read().unwrap().as_ref().map(|t| t.access_token.clone());
        let recent = self.recent_tokens.lock().unwrap().clone();
        [mcp, voice].into_iter().flatten().chain(recent).filter(|s| !s.is_empty()).collect()
    }

    fn voice_session(&self) -> BoxFut<'_, Result<VoiceSession, T3Error>> {
        Box::pin(self.voice_session_for(None))
    }

    fn voice_session_rejected<'a>(&'a self, token: &'a str) -> BoxFut<'a, Result<VoiceSession, T3Error>> {
        Box::pin(self.voice_session_for(Some(token)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_runtime_requires_proof_of_ownership() {
        let server = ProcessIdentity::capture(std::process::id()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let now = jiff::Timestamp::now();
        assert!(!server.started_by(jiff::Timestamp::UNIX_EPOCH));
        for record in [
            json!({}),
            json!({"startedAt": "invalid"}),
            json!({"startedAt": "2100-01-01T00:00:00Z"}),
            json!({"ownerId": "owner", "startedAt": now.to_string()}),
        ] {
            assert!(!owns_runtime(&server, home, &record), "{record}");
        }
    }

    #[test]
    fn legacy_labels_cover_the_store_and_its_pre_rename_path() {
        let root = tempfile::tempdir().unwrap();
        let (new, legacy) = (root.path().join("inspan"), root.path().join("t3-codemode"));
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("store.db"), "").unwrap();
        let before = format!("t3-codemode@{}", store_hash(&legacy.join("store.db")));
        std::fs::remove_dir_all(&legacy).unwrap();
        let moved = new.join("store.db");
        let labels = legacy_labels_in("t3-codemode", &moved, &new, &legacy);
        let want = |p: &Path| format!("t3-codemode@{}", store_hash(p));
        assert_eq!(labels, vec![want(&moved), before]);
        let custom = root.path().join("custom").join("store.db");
        assert_eq!(legacy_labels_in("t3-codemode", &custom, &new, &legacy), vec![want(&custom)]);
    }

    #[cfg(unix)]
    #[test]
    fn a_moved_store_is_hashed_as_its_canonical_old_path() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real");
        std::fs::create_dir_all(real.join("t3-codemode")).unwrap();
        std::os::unix::fs::symlink(&real, root.path().join("link")).unwrap();
        let old = root.path().join("link").join("t3-codemode").join("store.db");
        std::fs::write(&old, "").unwrap();
        let before = format!("t3-codemode@{}", store_hash(&old));
        std::fs::remove_dir_all(real.join("t3-codemode")).unwrap();
        let new = root.path().join("link").join("inspan");
        let labels =
            legacy_labels_in("t3-codemode", &new.join("store.db"), &new, &root.path().join("link").join("t3-codemode"));
        assert!(labels.contains(&before), "{labels:?} lacks {before}");
    }
}
