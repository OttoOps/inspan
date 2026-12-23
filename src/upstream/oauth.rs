use std::sync::Mutex;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jiff::{SignedDuration, Timestamp};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{StatusCode, Url};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::client_http::{EXPIRED, bearer_param, read_limited, reqwest_error};
use super::client_stdio::initialize_params;
use super::config::is_scope;
use super::grants::{ClientAuth, Grant, GrantClient, form_encoded, secret_forms};
use super::oauth_callback::{Answer, Callback};
use super::{OauthConfig, Secret, is_loopback_host, redact_secrets};
use crate::t3::truncate_chars;

pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);
const PREPARE_BUDGET: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 64 * 1024;
const MAX_ISSUERS: usize = 5;
const MAX_CLIENT_ID: usize = 2048;
const DETAIL_CHARS: usize = 300;
/// A shorter value could be ordinary text, and redacting it would garble every upstream's output.
const MIN_ISSUED_SECRET: usize = 16;
const MAX_LIFETIME: i64 = 10 * 365 * 24 * 3600;
const PKCE_METHOD: &str = "S256";

/// What the person needs to finish the sign-in in a browser.
#[derive(Clone, Debug)]
pub struct Prompt {
    pub url: String,
    pub redirect_uri: String,
    pub expires_in: Duration,
}

/// Why a refresh gave no new access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotRenewed {
    /// The provider ended the grant, so its refresh token is worth nothing now.
    Ended(String),
    /// Only a new sign-in can help, or a change to the config.
    Refused(String),
    /// Nothing says the grant is bad, so a later try can work.
    Failed(String),
}

impl NotRenewed {
    fn map(self, f: impl FnOnce(String) -> String) -> NotRenewed {
        match self {
            NotRenewed::Ended(why) => NotRenewed::Ended(f(why)),
            NotRenewed::Refused(why) => NotRenewed::Refused(f(why)),
            NotRenewed::Failed(why) => NotRenewed::Failed(f(why)),
        }
    }
}

/// One upstream's side of OAuth: `run` gets a grant from the browser, and `refresh` renews one.
pub struct SignIn<'a> {
    pub name: &'a str,
    pub server: Url,
    pub headers: Vec<(String, Secret)>,
    pub config: &'a OauthConfig,
    pub client_secret: Option<Secret>,
    /// Adds a value to the service-wide redactor.
    pub hide: &'a (dyn Fn(Secret) + Send + Sync),
}

struct Http {
    direct: reqwest::Client,
    proxied: reqwest::Client,
}

struct Resource {
    id: String,
    issuers: Vec<String>,
    scope: Option<String>,
}

struct Issuer {
    issuer: String,
    authorize: Url,
    token: Url,
    register: Option<Url>,
    auth_methods: Option<Vec<String>>,
    names_itself: bool,
}

struct Reply {
    asked: Timestamp,
    status: StatusCode,
    body: Result<Value, String>,
}

struct Tokens {
    access: Secret,
    refresh: Option<Secret>,
    expires_at: Option<String>,
    scope: Option<String>,
}

struct Flow<'a> {
    spec: &'a SignIn<'a>,
    http: Http,
    secrets: Mutex<Vec<Secret>>,
}

fn random(bytes: usize) -> Result<Secret, String> {
    let mut raw = vec![0u8; bytes];
    getrandom::fill(&mut raw).map_err(|_| "no system randomness".to_string())?;
    Ok(Secret::new(URL_SAFE_NO_PAD.encode(raw)))
}

fn strings(v: &Value) -> Option<Vec<String>> {
    Some(v.as_array()?.iter().filter_map(|s| s.as_str().map(String::from)).collect())
}

fn is_loopback(url: &Url) -> bool {
    is_loopback_host(url.host_str().unwrap_or_default())
}

/// Wider than loopback: other spellings of it, and the unspecified address, reach this machine too.
fn on_this_machine(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    let ip = host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>();
    is_loopback_host(host) || ip.map(|ip| ip.to_canonical()).is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

fn same_url(a: &str, b: &str) -> bool {
    matches!((Url::parse(a), Url::parse(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether `resource` is the server's own URL or a parent path of it on the same origin.
fn covers(resource: &Url, server: &Url) -> bool {
    if resource == server {
        return true;
    }
    let parent = resource.path().trim_end_matches('/');
    resource.origin() == server.origin()
        && resource.username().is_empty()
        && resource.password().is_none()
        && resource.query().is_none()
        && resource.fragment().is_none()
        && server.path().strip_prefix(parent).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn with_path(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    url.set_query(None);
    url.set_fragment(None);
    url.set_path(path);
    url
}

fn resource_metadata_urls(server: &Url) -> Vec<Url> {
    const WELL_KNOWN: &str = "/.well-known/oauth-protected-resource";
    let path = server.path().trim_end_matches('/');
    let mut out = Vec::new();
    if !path.is_empty() {
        out.push(with_path(server, &format!("{WELL_KNOWN}{path}")));
    }
    out.push(with_path(server, WELL_KNOWN));
    out
}

fn issuer_metadata_urls(issuer: &Url) -> Vec<Url> {
    const OAUTH: &str = "/.well-known/oauth-authorization-server";
    const OPENID: &str = "/.well-known/openid-configuration";
    let path = issuer.path().trim_end_matches('/');
    let mut out = vec![with_path(issuer, &format!("{OAUTH}{path}")), with_path(issuer, &format!("{OPENID}{path}"))];
    if !path.is_empty() {
        out.push(with_path(issuer, &format!("{path}{OPENID}")));
    }
    out
}

impl Http {
    fn new() -> Result<Http, String> {
        let build = |direct: bool| {
            let mut builder = reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(REQUEST_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("inspan/", env!("CARGO_PKG_VERSION")));
            if direct {
                builder = builder.no_proxy();
            }
            builder.build().map_err(|e| format!("cannot build the http client: {}", reqwest_error(e)))
        };
        Ok(Http { direct: build(true)?, proxied: build(false)? })
    }

    fn request(&self, method: reqwest::Method, url: &Url) -> reqwest::RequestBuilder {
        let client = if is_loopback(url) { &self.direct } else { &self.proxied };
        client.request(method, url.clone())
    }
}

impl SignIn<'_> {
    /// Runs one sign-in to its end. Every message it returns is redacted and free of control characters.
    pub async fn run(&self, announce: impl FnOnce(Prompt) + Send) -> Result<Grant, String> {
        let flow = self.flow()?;
        flow.run(announce).await.map_err(|e| flow.clean(&e))
    }

    /// Asks the recorded token endpoint for new access to the same resource. The new grant keeps the id of the
    /// sign-in, and the refresh token and scope when the answer names no others. Messages are redacted as in `run`.
    pub async fn refresh(&self, grant: &Grant) -> Result<Grant, NotRenewed> {
        let flow = self.flow().map_err(NotRenewed::Failed)?;
        grant.secrets().iter().for_each(|s| flow.keep(s));
        flow.refresh(grant).await.map_err(|e| e.map(|why| flow.clean(&why)))
    }

    fn flow(&self) -> Result<Flow<'_>, String> {
        let flow = Flow { spec: self, http: Http::new()?, secrets: Mutex::new(Vec::new()) };
        for (_, value) in &self.headers {
            flow.keep(value);
        }
        if let Some(secret) = &self.client_secret {
            flow.keep(secret);
        }
        Ok(flow)
    }
}

impl Flow<'_> {
    /// Redacts a value from this sign-in's messages.
    fn keep(&self, secret: &Secret) {
        self.secrets.lock().unwrap_or_else(|e| e.into_inner()).extend(secret_forms(secret));
    }

    /// Redacts a value everywhere in the service, unless it is too short to be told from ordinary text.
    fn hide(&self, secret: &Secret) {
        self.keep(secret);
        if secret.expose().len() >= MIN_ISSUED_SECRET {
            secret_forms(secret).into_iter().for_each(|s| (self.spec.hide)(s));
        }
    }

    fn clean(&self, text: &str) -> String {
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.expose().len()));
        let text = redact_secrets(text.to_string(), &secrets);
        let shown: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        shown.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn detail(&self, text: &str) -> String {
        truncate_chars(&self.clean(text), DETAIL_CHARS)
    }

    async fn run(&self, announce: impl FnOnce(Prompt) + Send) -> Result<Grant, String> {
        let state = random(32)?;
        let verifier = random(32)?;
        self.hide(&state);
        self.hide(&verifier);
        let prepare = async {
            let resource = self.resource().await?;
            let issuer = self.issuer(&resource).await?;
            let callback = Callback::bind(self.spec.config.callback_port, state.clone()).await?;
            let scope = self.scope(&resource);
            let client = self.client(&issuer, &callback.redirect_uri, scope.as_deref()).await?;
            Ok::<_, String>((resource, issuer, callback, scope, client))
        };
        let (resource, issuer, mut callback, scope, client) = tokio::time::timeout(PREPARE_BUDGET, prepare)
            .await
            .map_err(|_| format!("preparing the sign-in took over {} s", PREPARE_BUDGET.as_secs()))??;

        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose().as_bytes()));
        let mut url = issuer.authorize.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", &callback.redirect_uri)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", PKCE_METHOD)
            .append_pair("state", state.expose())
            .append_pair("resource", &resource.id);
        if let Some(scope) = &scope {
            url.query_pairs_mut().append_pair("scope", scope);
        }
        let redirect_uri = callback.redirect_uri.clone();
        announce(Prompt { url: url.into(), redirect_uri: redirect_uri.clone(), expires_in: SIGN_IN_TIMEOUT });
        let answer = tokio::time::timeout(SIGN_IN_TIMEOUT, callback.answer())
            .await
            .map_err(|_| format!("nobody finished the sign-in within {} minutes", SIGN_IN_TIMEOUT.as_secs() / 60))??;
        drop(callback);
        let code = self.code(&issuer, answer)?;
        self.exchange(&resource, &issuer, client, &redirect_uri, &code, &verifier).await
    }

    fn code(&self, issuer: &Issuer, answer: Answer) -> Result<Secret, String> {
        let (Answer::Code { issuer: from, .. } | Answer::Refused { issuer: from, .. }) = &answer;
        match from {
            Some(from) if !same_url(from, &issuer.issuer) => {
                return Err("the answer came from another authorization server than the one asked".into());
            }
            None if issuer.names_itself => {
                return Err("the answer does not name its authorization server, which promised to do so".into());
            }
            _ => {}
        }
        match answer {
            Answer::Code { code, .. } => {
                self.hide(&code);
                Ok(code)
            }
            Answer::Refused { error, .. } if error == "access_denied" => {
                Err("the sign-in was declined in the browser".into())
            }
            Answer::Refused { error, description, .. } => Err(format!(
                "the authorization server answered {}",
                self.detail(&[Some(error), description].into_iter().flatten().collect::<Vec<_>>().join(": "))
            )),
        }
    }

    /// A URL that server metadata names: https, or http on loopback when the upstream itself is on loopback.
    fn endpoint(&self, raw: &str, what: &str) -> Result<Url, String> {
        let shown = self.detail(raw);
        let url = Url::parse(raw).map_err(|_| format!("the {what} {shown:?} is not a URL"))?;
        if on_this_machine(&url) && !is_loopback(&self.spec.server) {
            return Err(format!("the {what} {shown:?} is on this machine, but the upstream is not"));
        }
        if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback(&url)) {
            return Err(format!("the {what} {shown:?} must use https://"));
        }
        if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
            return Err(format!("the {what} {shown:?} holds a user name, password or fragment"));
        }
        Ok(url)
    }

    async fn body(&self, resp: reqwest::Response, what: &str) -> Result<Value, String> {
        let raw = read_limited(resp, MAX_BODY, true).await.map_err(|_| {
            format!("reading {what} failed: it is over {} KiB or the connection broke", MAX_BODY / 1024)
        })?;
        match serde_json::from_slice(&raw) {
            Ok(v @ Value::Object(_)) => Ok(v),
            _ => Err(format!("{what} is not a JSON object")),
        }
    }

    /// The first of `urls` that answers 200, or `None` when each one answers 4xx.
    async fn metadata(&self, urls: &[Url], what: &str) -> Result<Option<Value>, String> {
        for url in urls {
            let resp = self
                .http
                .request(reqwest::Method::GET, url)
                .header(ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| format!("cannot read {what} at {url}: {}", reqwest_error(e)))?;
            let status = resp.status();
            if status == StatusCode::OK {
                return self.body(resp, &format!("{what} at {url}")).await.map(Some);
            }
            if !status.is_client_error() {
                return Err(format!("cannot read {what} at {url}: HTTP {}", status.as_u16()));
            }
        }
        Ok(None)
    }

    /// The server's own 401 challenge. Only this request carries the configured headers.
    async fn challenge(&self) -> Result<HeaderMap, String> {
        let mut headers = HeaderMap::new();
        for (key, value) in &self.spec.headers {
            let name = HeaderName::from_bytes(key.as_bytes()).map_err(|_| format!("invalid header name {key:?}"))?;
            let mut value =
                HeaderValue::from_str(value.expose()).map_err(|_| format!("header {key} has an invalid value"))?;
            value.set_sensitive(true);
            headers.append(name, value);
        }
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": initialize_params()});
        let resp = self
            .http
            .request(reqwest::Method::POST, &self.spec.server)
            .headers(headers)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .body(hello.to_string())
            .send()
            .await
            .map_err(|e| format!("cannot reach the server: {}", reqwest_error(e)))?;
        let refused = resp.status() == StatusCode::UNAUTHORIZED;
        Ok(if refused { resp.headers().clone() } else { HeaderMap::new() })
    }

    async fn resource(&self) -> Result<Resource, String> {
        const WHAT: &str = "the server's protected-resource metadata";
        let challenge = self.challenge().await?;
        let urls = match bearer_param(&challenge, "resource_metadata") {
            Some(raw) => vec![self.endpoint(&raw, "protected-resource metadata URL")?],
            None => resource_metadata_urls(&self.spec.server),
        };
        let meta = self.metadata(&urls, WHAT).await?.ok_or(
            "the server publishes no protected-resource metadata (RFC 9728), so inspan cannot find its authorization server",
        )?;
        let id = meta["resource"].as_str().unwrap_or_default();
        if !Url::parse(id).is_ok_and(|url| covers(&url, &self.spec.server)) {
            return Err(format!("{WHAT} is for another resource, {:?}", self.detail(id)));
        }
        let issuers = strings(&meta["authorization_servers"]).unwrap_or_default();
        if issuers.is_empty() {
            return Err(format!("{WHAT} names no authorization server"));
        }
        let valid = |s: &String| s.split(' ').all(is_scope);
        let scope = bearer_param(&challenge, "scope")
            .filter(valid)
            .or_else(|| strings(&meta["scopes_supported"]).map(|s| s.join(" ")).filter(valid));
        Ok(Resource { id: id.to_string(), issuers, scope })
    }

    fn scope(&self, resource: &Resource) -> Option<String> {
        let wanted = &self.spec.config.scopes;
        if wanted.is_empty() { resource.scope.clone() } else { Some(wanted.join(" ")) }
    }

    async fn issuer(&self, resource: &Resource) -> Result<Issuer, String> {
        let mut first = None;
        for raw in resource.issuers.iter().take(MAX_ISSUERS) {
            match self.issuer_at(raw).await {
                Ok(found) => return Ok(found),
                Err(e) => {
                    first.get_or_insert(e);
                }
            }
        }
        Err(first.unwrap_or_default())
    }

    async fn issuer_at(&self, raw: &str) -> Result<Issuer, String> {
        const WHAT: &str = "the authorization server's metadata";
        let url = self.endpoint(raw, "authorization server")?;
        if url.query().is_some() {
            return Err(format!("the authorization server {:?} holds a query", self.detail(raw)));
        }
        let meta = self
            .metadata(&issuer_metadata_urls(&url), WHAT)
            .await?
            .ok_or_else(|| format!("the authorization server {url} publishes no metadata (RFC 8414)"))?;
        let issuer = meta["issuer"].as_str().unwrap_or_default();
        if !same_url(issuer, raw) {
            return Err(format!("{WHAT} at {url} is for another issuer, {:?}", self.detail(issuer)));
        }
        let endpoint = |key: &str, what: &str| match meta[key].as_str() {
            Some(raw) => self.endpoint(raw, what).map(Some),
            None => Ok(None),
        };
        let authorize = endpoint("authorization_endpoint", "authorization endpoint")?;
        let token = endpoint("token_endpoint", "token endpoint")?;
        let (Some(authorize), Some(token)) = (authorize, token) else {
            return Err(format!("{WHAT} names no authorization or token endpoint"));
        };
        let pkce = strings(&meta["code_challenge_methods_supported"]).unwrap_or_default();
        if !pkce.iter().any(|m| m == PKCE_METHOD) {
            return Err(format!("the authorization server {url} does not offer PKCE with {PKCE_METHOD}"));
        }
        Ok(Issuer {
            issuer: issuer.to_string(),
            authorize,
            token,
            register: endpoint("registration_endpoint", "registration endpoint")?,
            auth_methods: strings(&meta["token_endpoint_auth_methods_supported"]),
            names_itself: meta["authorization_response_iss_parameter_supported"] == true,
        })
    }

    async fn client(&self, issuer: &Issuer, redirect_uri: &str, scope: Option<&str>) -> Result<GrantClient, String> {
        let offers =
            |m: ClientAuth| issuer.auth_methods.as_ref().is_some_and(|all| all.iter().any(|a| a == m.as_str()));
        if let Some(id) = &self.spec.config.client_id {
            let auth = match self.spec.client_secret {
                None => ClientAuth::None,
                Some(_) if issuer.auth_methods.is_none() || offers(ClientAuth::Basic) => ClientAuth::Basic,
                Some(_) if offers(ClientAuth::Post) => ClientAuth::Post,
                Some(_) => {
                    return Err("the authorization server takes no client secret in a way inspan supports".into());
                }
            };
            return Ok(GrantClient { id: id.clone(), secret: None, auth, registered: false });
        }
        let Some(url) = &issuer.register else {
            return Err(format!(
                "the authorization server registers no clients itself; register one there with the redirect URI {redirect_uri} (fix its port with http.oauth.callback_port), then set http.oauth.client_id"
            ));
        };
        let wanted = if issuer.auth_methods.is_none() || offers(ClientAuth::None) {
            ClientAuth::None
        } else if offers(ClientAuth::Basic) {
            ClientAuth::Basic
        } else if offers(ClientAuth::Post) {
            ClientAuth::Post
        } else {
            ClientAuth::None
        };
        self.register(url, wanted, redirect_uri, scope).await
    }

    async fn register(
        &self,
        url: &Url,
        wanted: ClientAuth,
        redirect_uri: &str,
        scope: Option<&str>,
    ) -> Result<GrantClient, String> {
        let mut request = json!({
            "client_name": "Inspan",
            "application_type": "native",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": wanted.as_str(),
        });
        if let Some(scope) = scope {
            request["scope"] = json!(scope);
        }
        let resp = self
            .http
            .request(reqwest::Method::POST, url)
            .header(ACCEPT, "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| format!("cannot register a client: {}", reqwest_error(e)))?;
        let status = resp.status();
        let answer = self.body(resp, "the answer to the client registration").await;
        if !matches!(status, StatusCode::OK | StatusCode::CREATED) {
            return Err(self.oauth_error("the client registration failed", status, answer.ok()));
        }
        let answer = answer?;
        let secret = answer["client_secret"].as_str().filter(|s| !s.is_empty()).map(|s| Secret::new(s.to_string()));
        for issued in [secret.clone(), answer["registration_access_token"].as_str().map(|s| Secret::new(s.to_string()))]
            .iter()
            .flatten()
        {
            self.hide(issued);
        }
        let id = answer["client_id"].as_str().unwrap_or_default().to_string();
        if id.is_empty() || id.len() > MAX_CLIENT_ID || id.chars().any(char::is_control) {
            return Err("the client registration returned no usable client_id".into());
        }
        let auth = match answer["token_endpoint_auth_method"].as_str() {
            Some(raw) => ClientAuth::parse(raw).ok_or_else(|| {
                format!("the client registration asks for {:?}, which inspan lacks", self.detail(raw))
            })?,
            None => wanted,
        };
        let secret = secret.filter(|_| auth != ClientAuth::None);
        match &secret {
            None if auth != ClientAuth::None => {
                return Err("the client registration returned no client_secret".into());
            }
            Some(s) if s.expose().len() < MIN_ISSUED_SECRET => {
                return Err("the client registration returned a client_secret too short to keep out of output".into());
            }
            _ => {}
        }
        Ok(GrantClient { id, secret, auth, registered: true })
    }

    /// Shows the standard error fields only, so an unknown body can't put anything else in a message.
    fn oauth_error(&self, what: &str, status: StatusCode, body: Option<Value>) -> String {
        let body = body.unwrap_or_default();
        let fields: Vec<&str> = ["error", "error_description"].iter().filter_map(|k| body[*k].as_str()).collect();
        let detail = if fields.is_empty() { String::new() } else { format!(": {}", self.detail(&fields.join(": "))) };
        format!("{what} (HTTP {}){detail}", status.as_u16())
    }

    /// One token request, with the client's own authentication.
    async fn ask_tokens(
        &self,
        endpoint: &Url,
        client: &GrantClient,
        secret: Option<&Secret>,
        mut form: Vec<(&str, &str)>,
    ) -> Result<Reply, String> {
        let mut request = self.http.request(reqwest::Method::POST, endpoint);
        match (client.auth, secret) {
            (ClientAuth::Basic, Some(secret)) => {
                let pair = format!("{}:{}", form_encoded(&client.id), form_encoded(secret.expose()));
                let basic = Secret::new(STANDARD.encode(pair));
                self.keep(&basic);
                let mut value = HeaderValue::from_str(&format!("Basic {}", basic.expose()))
                    .map_err(|_| "the client secret cannot go in a header".to_string())?;
                value.set_sensitive(true);
                request = request.header(AUTHORIZATION, value);
            }
            (ClientAuth::Post, Some(secret)) => {
                form.extend([("client_id", client.id.as_str()), ("client_secret", secret.expose())]);
            }
            _ => form.push(("client_id", client.id.as_str())),
        }
        let asked = Timestamp::now();
        let resp = request
            .header(ACCEPT, "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|e| format!("cannot reach the token endpoint: {}", reqwest_error(e)))?;
        let status = resp.status();
        Ok(Reply { asked, status, body: self.body(resp, "the token endpoint's answer").await })
    }

    /// Reads a successful token answer. Its tokens are in the redactor before anything else sees them.
    fn tokens(&self, answer: &Value, asked: Timestamp) -> Result<Tokens, String> {
        let token = |key: &str| answer[key].as_str().filter(|s| !s.is_empty()).map(|s| Secret::new(s.to_string()));
        let (access, refresh) = (token("access_token"), token("refresh_token"));
        for issued in [&access, &refresh].into_iter().flatten() {
            self.hide(issued);
        }
        for issued in [&access, &refresh].into_iter().flatten() {
            let raw = issued.expose();
            if raw.len() < MIN_ISSUED_SECRET || !raw.bytes().all(|b| b.is_ascii_graphic()) {
                return Err("the token endpoint issued a token inspan cannot send or keep out of output".into());
            }
        }
        let access = access.ok_or("the token endpoint's answer has no access_token")?;
        if !answer["token_type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("bearer")) {
            return Err("the token endpoint did not issue a bearer token".into());
        }
        let lifetime = answer["expires_in"]
            .as_f64()
            .or_else(|| answer["expires_in"].as_str().and_then(|s| s.trim().parse::<f64>().ok()))
            .filter(|s| s.is_finite())
            .map(|s| (s as i64).clamp(0, MAX_LIFETIME));
        let expires_at = lifetime
            .map(|s| asked.checked_add(SignedDuration::from_secs(s)).map(|t| t.to_string()))
            .transpose()
            .map_err(|_| "the token endpoint's expiry is out of range".to_string())?;
        let scope = answer["scope"].as_str().filter(|s| s.split(' ').all(is_scope)).map(String::from);
        Ok(Tokens { access, refresh, expires_at, scope })
    }

    async fn exchange(
        &self,
        resource: &Resource,
        issuer: &Issuer,
        client: GrantClient,
        redirect_uri: &str,
        code: &Secret,
        verifier: &Secret,
    ) -> Result<Grant, String> {
        let secret = client.secret.as_ref().or(self.spec.client_secret.as_ref());
        let form = vec![
            ("grant_type", "authorization_code"),
            ("code", code.expose()),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier.expose()),
            ("resource", resource.id.as_str()),
        ];
        let Reply { asked, status, body } = self.ask_tokens(&issuer.token, &client, secret, form).await?;
        if status != StatusCode::OK {
            return Err(self.oauth_error("the token endpoint refused the sign-in", status, body.ok()));
        }
        let tokens = self.tokens(&body?, asked)?;
        Ok(Grant {
            version: Grant::VERSION,
            id: random(12)?.expose().to_string(),
            upstream: self.spec.name.to_string(),
            server: self.spec.server.to_string(),
            resource: resource.id.clone(),
            issuer: issuer.issuer.clone(),
            token_endpoint: issuer.token.to_string(),
            client,
            scope: tokens.scope,
            access_token: tokens.access,
            refresh_token: tokens.refresh,
            expires_at: tokens.expires_at,
            obtained_at: asked.to_string(),
        })
    }

    async fn refresh(&self, grant: &Grant) -> Result<Grant, NotRenewed> {
        const FAILED: &str = "the token endpoint did not renew the sign-in";
        let refresh = grant.refresh_token.as_ref().ok_or_else(|| NotRenewed::Refused(EXPIRED.into()))?;
        let endpoint = self.endpoint(&grant.token_endpoint, "saved token endpoint").map_err(NotRenewed::Refused)?;
        let client = &grant.client;
        if self.spec.config.client_id.as_ref() != (!client.registered).then_some(&client.id) {
            return Err(NotRenewed::Refused("http.oauth.client_id changed since the sign-in".into()));
        }
        let secret = if client.registered { client.secret.as_ref() } else { self.spec.client_secret.as_ref() };
        if client.auth != ClientAuth::None && secret.is_none() {
            return Err(NotRenewed::Refused("the client secret this sign-in used is gone".into()));
        }
        let form = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.expose()),
            ("resource", grant.resource.as_str()),
        ];
        let Reply { asked, status, body } =
            self.ask_tokens(&endpoint, client, secret, form).await.map_err(NotRenewed::Failed)?;
        let code = body.as_ref().ok().and_then(|b| b["error"].as_str()).unwrap_or_default().to_string();
        if status != StatusCode::OK || !code.is_empty() {
            let why = self.oauth_error(FAILED, status, body.ok());
            return Err(match verdict(status, &code) {
                Verdict::Ended => NotRenewed::Ended(why),
                Verdict::Refused => NotRenewed::Refused(why),
                Verdict::Unclear => NotRenewed::Failed(why),
            });
        }
        let tokens = self.tokens(&body.map_err(NotRenewed::Failed)?, asked).map_err(NotRenewed::Refused)?;
        Ok(Grant {
            scope: tokens.scope.or_else(|| grant.scope.clone()),
            access_token: tokens.access,
            refresh_token: tokens.refresh.or_else(|| grant.refresh_token.clone()),
            expires_at: tokens.expires_at,
            obtained_at: asked.to_string(),
            ..grant.clone()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Ended,
    Refused,
    Unclear,
}

/// What a failed refresh says about the grant. Only an OAuth error code is an answer about it: a proxy, a rate limit
/// or an outage can produce any status. Some providers send their code with HTTP 200.
fn verdict(status: StatusCode, code: &str) -> Verdict {
    let busy = matches!(status, StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS);
    let answered = status == StatusCode::OK || (status.is_client_error() && !busy);
    match code {
        _ if !answered => Verdict::Unclear,
        "" | "server_error" | "temporarily_unavailable" | "slow_down" => Verdict::Unclear,
        "invalid_grant" => Verdict::Ended,
        _ => Verdict::Refused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).unwrap()
    }

    #[test]
    fn a_resource_covers_only_its_own_origin_and_path() {
        let server = url("https://mcp.example.com/a/mcp");
        for ok in [
            "https://mcp.example.com/a/mcp",
            "https://mcp.example.com/a/mcp/",
            "https://mcp.example.com/a",
            "https://mcp.example.com/",
            "https://mcp.example.com",
            "https://MCP.example.com:443/a/",
        ] {
            assert!(covers(&url(ok), &server), "{ok}");
        }
        for bad in [
            "https://mcp.example.com/a/mc",
            "https://mcp.example.com/b",
            "https://mcp.example.com/a/mcp/deeper",
            "https://example.com/a/mcp",
            "https://mcp.example.com.evil.example/a/mcp",
            "https://mcp.example.com:8443/a/mcp",
            "http://mcp.example.com/a/mcp",
            "https://mcp.example.com/a?x=1",
            "https://me:pw@mcp.example.com/a",
            "https://me@mcp.example.com/a/mcp",
        ] {
            assert!(!covers(&url(bad), &server), "{bad}");
        }
    }

    #[test]
    fn metadata_urls_follow_the_path_of_the_server_and_the_issuer() {
        let shown = |urls: Vec<Url>| urls.into_iter().map(String::from).collect::<Vec<_>>();
        assert_eq!(
            shown(resource_metadata_urls(&url("https://a.example/x/mcp?k=1"))),
            [
                "https://a.example/.well-known/oauth-protected-resource/x/mcp",
                "https://a.example/.well-known/oauth-protected-resource"
            ]
        );
        assert_eq!(
            shown(resource_metadata_urls(&url("https://a.example"))),
            ["https://a.example/.well-known/oauth-protected-resource"]
        );
        assert_eq!(
            shown(issuer_metadata_urls(&url("https://id.example/t1/"))),
            [
                "https://id.example/.well-known/oauth-authorization-server/t1",
                "https://id.example/.well-known/openid-configuration/t1",
                "https://id.example/t1/.well-known/openid-configuration"
            ]
        );
        assert_eq!(
            shown(issuer_metadata_urls(&url("https://id.example"))),
            [
                "https://id.example/.well-known/oauth-authorization-server",
                "https://id.example/.well-known/openid-configuration"
            ]
        );
    }

    #[test]
    fn endpoints_are_https_unless_the_upstream_is_local() {
        let config = OauthConfig::default();
        let check = |server: &str, raw: &str| {
            let hide = |_: Secret| {};
            let spec = SignIn {
                name: "acme",
                server: url(server),
                headers: Vec::new(),
                config: &config,
                client_secret: None,
                hide: &hide,
            };
            let flow = Flow { spec: &spec, http: Http::new().unwrap(), secrets: Mutex::default() };
            flow.endpoint(raw, "token endpoint").is_ok()
        };
        let (remote, local) = ("https://mcp.example.com/mcp", "http://127.0.0.1:9/mcp");
        for (server, raw, ok) in [
            (remote, "https://id.example/token", true),
            (remote, "http://id.example/token", false),
            (remote, "http://127.0.0.1:47731/reload", false),
            (remote, "https://localhost/token", false),
            (remote, "https://[::1]/token", false),
            (remote, "https://[::ffff:127.0.0.1]/token", false),
            (remote, "https://localhost./token", false),
            (remote, "https://0.0.0.0/token", false),
            (remote, "https://[::]/token", false),
            (local, "http://127.0.0.1:47731/token", true),
            (local, "http://id.example/token", false),
            (local, "https://id.example/token", true),
            (local, "https://me@id.example/token", false),
            (local, "https://id.example/token#x", false),
            (local, "/token", false),
        ] {
            assert_eq!(check(server, raw), ok, "{raw} for {server}");
        }
    }

    #[test]
    fn only_an_oauth_error_code_ends_a_grant() {
        for (status, code, expected) in [
            (400, "invalid_grant", Verdict::Ended),
            (401, "invalid_grant", Verdict::Ended),
            (200, "invalid_grant", Verdict::Ended),
            (200, "bad_refresh_token", Verdict::Refused),
            (401, "invalid_client", Verdict::Refused),
            (400, "unauthorized_client", Verdict::Refused),
            (400, "", Verdict::Unclear),
            (403, "", Verdict::Unclear),
            (404, "", Verdict::Unclear),
            (302, "", Verdict::Unclear),
            (408, "invalid_grant", Verdict::Unclear),
            (429, "invalid_grant", Verdict::Unclear),
            (500, "invalid_grant", Verdict::Unclear),
            (503, "", Verdict::Unclear),
            (400, "temporarily_unavailable", Verdict::Unclear),
            (400, "server_error", Verdict::Unclear),
        ] {
            assert_eq!(verdict(StatusCode::from_u16(status).unwrap(), code), expected, "{status} {code:?}");
        }
    }

    #[test]
    fn issuers_match_as_urls() {
        assert!(same_url("https://id.example", "https://id.example/"));
        assert!(!same_url("https://id.example/a", "https://id.example/a/"));
        assert!(!same_url("https://id.example", "https://id.example.evil.example"));
        assert!(!same_url("", ""));
    }
}
