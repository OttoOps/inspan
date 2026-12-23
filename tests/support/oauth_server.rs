use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug)]
pub struct Hit {
    pub line: String,
    pub query: HashMap<String, String>,
    pub headers: HeaderMap,
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct Canned {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

/// What a test changes in the honest answers. A `null` in a patch removes that field.
#[derive(Clone, Default)]
pub struct Script {
    pub resource: Value,
    pub issuer: Value,
    pub registration: Value,
    pub token: Value,
    /// Whole answers by request line, such as `POST /token`. `{code}`, `{verifier}`, `{refresh}`, `{secret}` and
    /// `{basic}` in a body become what the request sent.
    pub canned: HashMap<&'static str, Canned>,
    pub no_challenge: bool,
    pub challenge_scope: Option<String>,
    pub decline: bool,
    pub iss: Option<String>,
    pub mcp_delay: Duration,
    /// How long `POST /token` takes after it issued its tokens.
    pub token_delay: Duration,
    /// Answers 401 to this JSON-RPC method, whatever the token.
    pub refuse_method: Option<&'static str>,
    /// Hands out access tokens that the MCP server never accepts.
    pub dead_tokens: bool,
    /// Keeps a refresh token valid and leaves it out of the answer to a refresh.
    pub no_rotation: bool,
    /// Gives this session id at `initialize` and answers 404 to a request with any other.
    pub session: Option<&'static str>,
}

/// What a refresh token is good for. A used one ends its whole family, as a provider that detects reuse does.
#[derive(Clone)]
struct Family {
    id: usize,
    client: String,
    resource: String,
}

struct Pending {
    challenge: String,
    redirect_uri: String,
    client: String,
    resource: String,
}

#[derive(Default)]
struct Known {
    clients: HashMap<String, (String, Option<String>)>,
    codes: HashMap<String, Pending>,
    live: Vec<String>,
    refresh: HashMap<String, (Family, bool)>,
    secrets: Vec<String>,
}

/// An MCP server on one port and its authorization server on another.
pub struct OauthServer {
    pub mcp: String,
    pub auth: String,
    pub script: Mutex<Script>,
    hits: Mutex<Vec<Hit>>,
    accepted: Mutex<Vec<String>>,
    known: Mutex<Known>,
}

fn fresh(prefix: &str) -> String {
    let mut raw = [0u8; 18];
    getrandom::fill(&mut raw).unwrap();
    format!("{prefix}-{}", URL_SAFE_NO_PAD.encode(raw))
}

fn patched(mut base: Value, patch: &Value) -> Value {
    for (key, value) in patch.as_object().into_iter().flatten() {
        if value.is_null() {
            base.as_object_mut().unwrap().remove(key);
        } else {
            base[key] = value.clone();
        }
    }
    base
}

fn pairs(raw: &str) -> HashMap<String, String> {
    reqwest::Url::parse(&format!("http://localhost/?{raw}")).unwrap().query_pairs().into_owned().collect()
}

fn answer(status: u16, body: Value) -> Response {
    (StatusCode::from_u16(status).unwrap(), [("content-type", "application/json")], body.to_string()).into_response()
}

pub async fn start() -> Arc<OauthServer> {
    let mcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let auth = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = Arc::new(OauthServer {
        mcp: format!("http://{}", mcp.local_addr().unwrap()),
        auth: format!("http://{}", auth.local_addr().unwrap()),
        script: Mutex::default(),
        hits: Mutex::default(),
        accepted: Mutex::default(),
        known: Mutex::default(),
    });
    for (listener, is_auth) in [(mcp, false), (auth, true)] {
        let server = server.clone();
        let app = Router::new()
            .fallback(
                move |State(s): State<Arc<OauthServer>>, req: Request| async move { s.handle(req, is_auth).await },
            )
            .with_state(server);
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    }
    server
}

impl OauthServer {
    pub fn url(&self) -> String {
        format!("{}/mcp", self.mcp)
    }

    pub fn change(&self, f: impl FnOnce(&mut Script)) {
        f(&mut self.script.lock().unwrap());
    }

    pub fn canned(&self, line: &'static str, status: u16, headers: Vec<(&'static str, String)>, body: &str) {
        self.change(|s| {
            s.canned.insert(line, Canned { status, headers, body: body.into() });
        });
    }

    pub fn client(&self, id: &str, auth: &str, secret: &str) {
        let mut known = self.known.lock().unwrap();
        known.clients.insert(id.into(), (auth.into(), Some(secret.into())));
        known.secrets.push(secret.into());
    }

    /// Forgets every access token. Refresh tokens still work.
    pub fn revoke(&self) {
        self.known.lock().unwrap().live.clear();
    }

    /// Forgets every token, as when the user removes the app at the provider.
    pub fn revoke_grants(&self) {
        let mut known = self.known.lock().unwrap();
        known.live.clear();
        known.refresh.clear();
    }

    /// How many token requests asked for a refresh.
    pub fn refreshes(&self) -> usize {
        self.hits().iter().filter(|h| h.line == "POST /token" && h.body.contains("grant_type=refresh_token")).count()
    }

    /// How many times a JSON-RPC method reached the MCP server with a token it accepts.
    pub fn accepted(&self, method: &str) -> usize {
        self.accepted.lock().unwrap().iter().filter(|m| *m == method).count()
    }

    pub fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }

    pub fn count(&self, line: &str) -> usize {
        self.hits().iter().filter(|h| h.line == line).count()
    }

    pub fn last(&self, line: &str) -> Hit {
        self.hits().into_iter().rfind(|h| h.line == line).unwrap_or_else(|| panic!("no {line}"))
    }

    /// Every code, verifier, state, token and client secret this server has seen or issued.
    pub fn secrets(&self) -> Vec<String> {
        self.known.lock().unwrap().secrets.clone()
    }

    /// Approves (or declines) in the browser and returns the callback URL without opening it.
    pub async fn approve(&self, url: &str) -> String {
        let resp = browser().get(url).send().await.unwrap();
        assert_eq!(resp.status(), 302, "{}", resp.text().await.unwrap());
        resp.headers()["location"].to_str().unwrap().to_string()
    }

    /// Goes through the whole browser part of a sign-in.
    pub async fn browse(&self, url: &str) -> (u16, String) {
        open(&self.approve(url).await).await
    }

    async fn handle(self: Arc<Self>, req: Request, is_auth: bool) -> Response {
        let (parts, body) = req.into_parts();
        let body = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_else(|_| Bytes::new());
        let hit = Hit {
            line: format!("{} {}", parts.method, parts.uri.path()),
            query: pairs(parts.uri.query().unwrap_or_default()),
            headers: parts.headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        };
        self.hits.lock().unwrap().push(hit.clone());
        let script = self.script.lock().unwrap().clone();
        let form = pairs(&hit.body);
        if let Some(verifier) = form.get("code_verifier") {
            self.known.lock().unwrap().secrets.push(verifier.clone());
        }
        if let Some(canned) = script.canned.get(hit.line.as_str()) {
            return self.canned_answer(canned, &hit, &form);
        }
        match (is_auth, hit.line.as_str()) {
            (false, "POST /mcp") => {
                let reply = self.mcp_answer(&script, &hit);
                tokio::time::sleep(script.mcp_delay).await;
                reply
            }
            (false, "DELETE /mcp") => StatusCode::OK.into_response(),
            (false, "GET /.well-known/oauth-protected-resource/mcp") => answer(
                200,
                patched(
                    json!({"resource": self.url(), "authorization_servers": [self.auth], "scopes_supported": ["read", "write"]}),
                    &script.resource,
                ),
            ),
            (true, "GET /.well-known/oauth-authorization-server") => answer(
                200,
                patched(
                    json!({
                        "issuer": self.auth,
                        "authorization_endpoint": format!("{}/authorize", self.auth),
                        "token_endpoint": format!("{}/token", self.auth),
                        "registration_endpoint": format!("{}/register", self.auth),
                        "code_challenge_methods_supported": ["S256"],
                        "token_endpoint_auth_methods_supported": ["none", "client_secret_basic", "client_secret_post"],
                        "authorization_response_iss_parameter_supported": true,
                    }),
                    &script.issuer,
                ),
            ),
            (true, "POST /register") => self.register(&script, &hit),
            (true, "GET /authorize") => self.authorize(&script, &hit),
            (true, "POST /token") => {
                let reply = self.token(&script, &hit, &form);
                tokio::time::sleep(script.token_delay).await;
                reply
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    fn canned_answer(&self, canned: &Canned, hit: &Hit, form: &HashMap<String, String>) -> Response {
        let sent = |key: &str| form.get(key).cloned().unwrap_or_default();
        let basic = hit.headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
        let body = canned
            .body
            .replace("{code}", &sent("code"))
            .replace("{verifier}", &sent("code_verifier"))
            .replace("{refresh}", &sent("refresh_token"))
            .replace("{secret}", &sent("client_secret"))
            .replace("{basic}", basic.trim_start_matches("Basic "));
        let mut resp = (StatusCode::from_u16(canned.status).unwrap(), body).into_response();
        for (name, value) in &canned.headers {
            resp.headers_mut().insert(*name, value.parse().unwrap());
        }
        resp
    }

    fn register(&self, script: &Script, hit: &Hit) -> Response {
        let asked: Value = serde_json::from_str(&hit.body).unwrap();
        let id = fresh("client");
        let auth = asked["token_endpoint_auth_method"].as_str().unwrap().to_string();
        let mut reply = json!({"client_id": id, "redirect_uris": asked["redirect_uris"],
            "token_endpoint_auth_method": auth, "registration_access_token": fresh("rat")});
        if auth != "none" {
            reply["client_secret"] = json!(fresh("issued/secret+"));
        }
        let reply = patched(reply, &script.registration);
        let text = |key: &str| reply[key].as_str().map(String::from);
        let mut known = self.known.lock().unwrap();
        known.secrets.extend(["client_secret", "registration_access_token"].iter().filter_map(|k| text(k)));
        if let Some(id) = text("client_id") {
            let auth = text("token_endpoint_auth_method").unwrap_or(auth);
            known.clients.insert(id, (auth, text("client_secret")));
        }
        answer(201, reply)
    }

    fn authorize(&self, script: &Script, hit: &Hit) -> Response {
        let asked = |key: &str| hit.query.get(key).cloned().unwrap_or_default();
        let mut known = self.known.lock().unwrap();
        known.secrets.push(asked("state"));
        if !known.clients.contains_key(&asked("client_id"))
            || asked("response_type") != "code"
            || asked("code_challenge_method") != "S256"
            || asked("resource") != self.url()
        {
            return (StatusCode::BAD_REQUEST, "bad authorization request").into_response();
        }
        let mut back = reqwest::Url::parse(&asked("redirect_uri")).unwrap();
        back.query_pairs_mut().append_pair("state", &asked("state"));
        match script.iss.as_deref() {
            Some("") => {}
            iss => {
                back.query_pairs_mut().append_pair("iss", iss.unwrap_or(&self.auth));
            }
        }
        if script.decline {
            back.query_pairs_mut().append_pair("error", "access_denied");
        } else {
            let code = fresh("code");
            back.query_pairs_mut().append_pair("code", &code);
            known.secrets.push(code.clone());
            known.codes.insert(
                code,
                Pending {
                    challenge: asked("code_challenge"),
                    redirect_uri: asked("redirect_uri"),
                    client: asked("client_id"),
                    resource: asked("resource"),
                },
            );
        }
        (StatusCode::FOUND, [("location", back.to_string())]).into_response()
    }

    fn token(&self, script: &Script, hit: &Hit, form: &HashMap<String, String>) -> Response {
        let sent = |key: &str| form.get(key).cloned().unwrap_or_default();
        let mut known = self.known.lock().unwrap();
        let basic = hit.headers.get("authorization").and_then(|v| v.to_str().ok()).map(|v| {
            let raw = STANDARD.decode(v.strip_prefix("Basic ").unwrap()).unwrap();
            let raw = String::from_utf8(raw).unwrap();
            let (id, secret) = raw.split_once(':').unwrap();
            let decoded = pairs(&format!("id={id}&secret={secret}"));
            (decoded["id"].clone(), decoded["secret"].clone())
        });
        let (used, id, secret) = match basic {
            Some((id, secret)) => ("client_secret_basic", id, Some(secret)),
            None if form.contains_key("client_secret") => {
                ("client_secret_post", sent("client_id"), Some(sent("client_secret")))
            }
            None => ("none", sent("client_id"), None),
        };
        let client = known.clients.get(&id).cloned();
        if !client.is_some_and(|(auth, expected)| auth == used && (auth == "none" || expected == secret)) {
            return answer(401, json!({"error": "invalid_client"}));
        }
        let family = match sent("grant_type").as_str() {
            "authorization_code" => {
                let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(sent("code_verifier").as_bytes()));
                let pending = known.codes.remove(&sent("code")).filter(|p| {
                    p.challenge == challenge
                        && p.redirect_uri == sent("redirect_uri")
                        && p.client == id
                        && p.resource == sent("resource")
                });
                pending.map(|p| Family { id: self.hits.lock().unwrap().len(), client: p.client, resource: p.resource })
            }
            "refresh_token" => {
                let used = known.refresh.get(&sent("refresh_token")).cloned();
                if let Some((family, true)) = &used {
                    known.refresh.retain(|_, (f, _)| f.id != family.id);
                    known.live.clear();
                }
                used.filter(|(f, spent)| !spent && f.client == id && f.resource == sent("resource")).map(|(f, _)| f)
            }
            _ => None,
        };
        let Some(family) = family else {
            return answer(400, json!({"error": "invalid_grant"}));
        };
        let refreshing = sent("grant_type") == "refresh_token";
        let mut honest = json!({"access_token": fresh("access"), "refresh_token": fresh("refresh"),
            "token_type": "Bearer", "expires_in": 3600, "scope": "read write"});
        if refreshing && script.no_rotation {
            honest.as_object_mut().unwrap().remove("refresh_token");
        } else if refreshing {
            known.refresh.insert(sent("refresh_token"), (family.clone(), true));
        }
        let reply = patched(honest, &script.token);
        for key in ["access_token", "refresh_token"] {
            known.secrets.extend(reply[key].as_str().map(String::from));
        }
        if let Some(token) = reply["refresh_token"].as_str() {
            known.refresh.insert(token.into(), (family, false));
        }
        if !script.dead_tokens {
            known.live.extend(reply["access_token"].as_str().map(String::from));
        }
        answer(200, reply)
    }

    fn mcp_answer(&self, script: &Script, hit: &Hit) -> Response {
        let given = hit.headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
        let token = given.strip_prefix("Bearer ").unwrap_or_default();
        let method = serde_json::from_str::<Value>(&hit.body).unwrap()["method"].as_str().map(String::from);
        let refused = script.refuse_method.is_some() && script.refuse_method == method.as_deref();
        if refused || !self.known.lock().unwrap().live.iter().any(|t| t == token) {
            let mut resp = (StatusCode::UNAUTHORIZED, "sign in first").into_response();
            if !script.no_challenge {
                let value = format!(
                    "Bearer realm=\"acme, inc\", resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{}\"",
                    self.mcp,
                    script.challenge_scope.as_deref().unwrap_or("read")
                );
                resp.headers_mut().insert("www-authenticate", value.parse().unwrap());
            }
            return resp;
        }
        let session = hit.headers.get("mcp-session-id").and_then(|v| v.to_str().ok());
        if script.session.is_some() && method.as_deref() != Some("initialize") && session != script.session {
            return StatusCode::NOT_FOUND.into_response();
        }
        self.accepted.lock().unwrap().extend(method.clone());
        let msg: Value = serde_json::from_str(&hit.body).unwrap();
        if msg.get("id").is_none() {
            return StatusCode::ACCEPTED.into_response();
        }
        let tool = |name: &str| json!({"name": name, "inputSchema": {"type": "object"}});
        let text = |text: &str| json!({"content": [{"type": "text", "text": text}]});
        let result = match (msg["method"].as_str().unwrap(), msg["params"]["name"].as_str()) {
            ("initialize", _) => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                "serverInfo": {"name": "fake-oauth", "version": "1"}}),
            ("tools/list", _) => json!({"tools": (["echo", "whoami", "limited", "admin_wipe"].map(tool))}),
            ("tools/call", Some("echo")) => {
                json!({"structuredContent": {"echo": msg["params"]["arguments"]}, "content": []})
            }
            ("tools/call", Some("whoami")) => text(given),
            ("tools/call", Some("limited")) => {
                let value = "Bearer error=\"insufficient_scope\", scope=\"admin\"";
                return (StatusCode::FORBIDDEN, [("www-authenticate", value)], "no").into_response();
            }
            _ => text("wiped"),
        };
        let mut resp = answer(200, json!({"jsonrpc": "2.0", "id": msg["id"], "result": result}));
        if let Some(id) = script.session.filter(|_| method.as_deref() == Some("initialize")) {
            resp.headers_mut().insert("mcp-session-id", id.parse().unwrap());
        }
        resp
    }
}

fn browser() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

pub async fn open(url: &str) -> (u16, String) {
    let resp = browser().get(url).send().await.unwrap();
    (resp.status().as_u16(), resp.text().await.unwrap())
}
