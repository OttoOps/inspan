use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use futures_util::{StreamExt, stream};
use jiff::{SignedDuration, Timestamp};
use reqwest::{Method, StatusCode};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

use crate::clock::{iso, parse_ts};
use crate::config::{AppId, GithubAppConfig};

pub const DEFAULT_API: &str = "https://api.github.com";
pub const CACHE_FILE: &str = "github-app-tokens.json";
pub const REFRESH_MARGIN: SignedDuration = SignedDuration::from_mins(5);
pub const JWT_BACKDATE: SignedDuration = SignedDuration::from_secs(60);
pub const JWT_AHEAD: SignedDuration = SignedDuration::from_secs(540);
pub const GIT_USERNAME: &str = "x-access-token";
pub const CREDENTIAL_QUIT: &str = "quit=true\n";
pub const MISS_TTL: SignedDuration = SignedDuration::from_mins(15);
pub const OPT_OUT_ENV: &str = "INSPAN_GITHUB_APP";
pub const THREAD_ENV: &str = "T3CODE_THREAD_ID";
pub const IGNORED_OPT_OUT: &str =
    "inspan github-app: INSPAN_GITHUB_APP=off has no effect in an agent session; gh and git route as usual";
const READ_PERMISSIONS: &[&str] = &["actions", "checks", "contents", "issues", "metadata", "pull_requests", "statuses"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Full,
    Read,
}

impl Access {
    fn cache_key(self, installation: u64) -> String {
        match self {
            Access::Full => installation.to_string(),
            Access::Read => format!("{installation}:read"),
        }
    }

    fn request(granted: &Value) -> Option<Value> {
        let permissions: serde_json::Map<String, Value> = READ_PERMISSIONS
            .iter()
            .filter(|p| granted[**p].is_string())
            .map(|p| (p.to_string(), json!("read")))
            .collect();
        (!permissions.is_empty()).then(|| json!({ "permissions": permissions }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Read,
    Write,
}

impl Level {
    fn granted_by(self, value: &str) -> bool {
        match self {
            Level::Read => matches!(value, "read" | "write" | "admin"),
            Level::Write => matches!(value, "write" | "admin"),
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Level::Read => "read",
            Level::Write => "write",
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Need {
    pub permissions: Vec<(&'static str, Level)>,
    pub organization: bool,
    pub all_repos: bool,
}

impl Need {
    pub fn missing(&self, granted: &BTreeMap<String, String>) -> Option<String> {
        self.permissions
            .iter()
            .find(|(name, level)| !granted.get(*name).is_some_and(|v| level.granted_by(v)))
            .map(|(name, level)| format!("{name}: {level}"))
    }
}

const API_VERSION: &str = "2022-11-28";
const MESSAGE_CAP: usize = 200;
const REDIRECTS: usize = 3;
const REPO_LOOKUPS_IN_FLIGHT: usize = 8;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(token: impl Into<String>) -> Secret {
        Secret(token.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[derive(Debug)]
pub struct InstallationToken {
    pub token: Secret,
    pub expires_at: Timestamp,
    pub installation: u64,
    pub all_repos: bool,
    pub cached: bool,
    pub warning: Option<String>,
    pub permissions: Option<BTreeMap<String, String>>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cache {
    #[serde(default)]
    app: String,
    #[serde(default)]
    installations: BTreeMap<String, u64>,
    #[serde(default)]
    tokens: BTreeMap<String, CachedToken>,
    #[serde(default)]
    missing: BTreeMap<String, String>,
    #[serde(default)]
    repos: BTreeMap<String, RepoCheck>,
    #[serde(default)]
    organizations: BTreeMap<String, bool>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedToken {
    token: Secret,
    expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    permissions: Option<BTreeMap<String, String>>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoCheck {
    installation: u64,
    reachable: bool,
    until: String,
}

impl RepoCheck {
    fn holds(&self, installation: u64, now: Timestamp) -> Option<bool> {
        (self.installation == installation && parse_ts(&self.until).is_some_and(|u| u > now)).then_some(self.reachable)
    }
}

struct Minted {
    token: Secret,
    expires_at: Timestamp,
    selection: Option<String>,
    permissions: BTreeMap<String, String>,
}

const ALL_REPOS: &str = "all";

pub(crate) struct ReadSelection {
    pub token: Secret,
    pub outside: HashSet<String>,
    pub unresolved: HashSet<String>,
}

pub struct GithubApp {
    app_id: AppId,
    key: RsaKeyPair,
    installations: BTreeMap<String, u64>,
    api: String,
    http: reqwest::Client,
    cache: PathBuf,
}

impl GithubApp {
    pub fn new(config: &GithubAppConfig, cache: PathBuf) -> Result<GithubApp> {
        let path = config.key_path();
        let pem = std::fs::read_to_string(&path)
            .with_context(|| format!("reading the GitHub App private key {}", path.display()))?;
        let key = parse_key(&pem).with_context(|| format!("the GitHub App private key {}", path.display()))?;
        let installations = config.installations.iter().map(|(o, id)| (o.to_ascii_lowercase(), *id)).collect();
        let http = reqwest::Client::builder()
            .user_agent(concat!("inspan/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(GithubApp { app_id: config.app_id.clone(), key, installations, api: config.api().to_string(), http, cache })
    }

    pub fn cache_path(state_dir: &Path) -> PathBuf {
        state_dir.join(CACHE_FILE)
    }

    pub fn default_cache_path() -> PathBuf {
        let dir = std::env::var_os("INSPAN_STATE_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
        GithubApp::cache_path(&dir.unwrap_or_else(crate::platform::state_dir))
    }

    pub fn known_missing(&self, owner: &str, now: Timestamp) -> bool {
        let owner = owner.to_ascii_lowercase();
        !self.installations.contains_key(&owner)
            && self.load_cache().missing.get(&owner).and_then(|t| parse_ts(t)).is_some_and(|until| until > now)
    }

    pub fn known_unreachable(&self, owner: &str, names: &[&str], now: Timestamp) -> bool {
        self.known_outside(owner, names, now).is_some()
    }

    fn known_outside<'a>(&self, owner: &str, names: &[&'a str], now: Timestamp) -> Option<&'a str> {
        let owner = owner.to_ascii_lowercase();
        let cache = self.load_cache();
        let installation = self.installations.get(&owner).or_else(|| cache.installations.get(&owner)).copied()?;
        let all_repos = cache.tokens.get(&installation.to_string()).is_some_and(|t| {
            t.selection.as_deref() == Some(ALL_REPOS) && parse_ts(&t.expires_at).is_some_and(|e| e > now)
        });
        if all_repos {
            return None;
        }
        names.iter().copied().find(|name| {
            cache.repos.get(&repo_key(&owner, name)).and_then(|c| c.holds(installation, now)) == Some(false)
        })
    }

    pub fn known_miss(&self, owner: &str, names: &[&str], now: Timestamp) -> Option<String> {
        let found = format!("as a lookup in the last {} minutes found", MISS_TTL.as_mins());
        if self.known_missing(owner, now) {
            return Some(format!("the GitHub App has no installation on {owner}, {found}"));
        }
        let name = self.known_outside(owner, names, now)?;
        Some(format!("{}, {found}; {}", not_included(owner, name), add_hint(owner, name)))
    }

    pub async fn unreachable(
        &self,
        token: &InstallationToken,
        owner: &str,
        names: &[&str],
        fresh: bool,
        now: Timestamp,
    ) -> Result<Option<String>> {
        if token.all_repos {
            return Ok(None);
        }
        self.outside(token, owner, names, fresh, now).await
    }

    pub async fn outside(
        &self,
        token: &InstallationToken,
        owner: &str,
        names: &[&str],
        fresh: bool,
        now: Timestamp,
    ) -> Result<Option<String>> {
        let owner = owner.to_ascii_lowercase();
        let cache = self.load_cache();
        for name in names {
            if !is_repo_name(name) {
                bail!("{name:?} is not a GitHub repository name");
            }
            let key = repo_key(&owner, name);
            let known = if fresh { None } else { cache.repos.get(&key).and_then(|c| c.holds(token.installation, now)) };
            let reachable = match known {
                Some(r) => r,
                None => {
                    let check = self.check_repo(&owner, name, token.installation, now).await?;
                    let reachable = check.reachable;
                    if !token.all_repos {
                        self.save_checks([(key, check)], now).await;
                    }
                    reachable
                }
            };
            if !reachable {
                return Ok(Some(name.to_string()));
            }
        }
        Ok(None)
    }

    async fn check_repo(&self, owner: &str, name: &str, installation: u64, now: Timestamp) -> Result<RepoCheck> {
        if !is_repo_name(name) {
            bail!("{name:?} is not a GitHub repository name");
        }
        let reachable = self.repo_installation(owner, name, now).await? == Some(installation);
        Ok(RepoCheck { installation, reachable, until: now.checked_add(MISS_TTL).map(iso).unwrap_or_default() })
    }

    async fn save_checks(
        &self,
        checks: impl IntoIterator<Item = (String, RepoCheck)> + Send + 'static,
        now: Timestamp,
    ) {
        let _ = self
            .update_cache(move |c| {
                c.repos.retain(|_, r| parse_ts(&r.until).is_some_and(|u| u > now));
                c.repos.extend(checks);
            })
            .await;
    }

    pub(crate) async fn read_selection(
        &self,
        owner: &str,
        names: &[String],
        now: Timestamp,
        route_by: Instant,
    ) -> Result<Option<ReadSelection>> {
        if self.known_missing(owner, now) {
            return Ok(None);
        }
        let Some(token) = timeout_at(route_by, self.token(owner, now)).await?? else {
            warn_once(owner, &format!("the GitHub App has no installation on {owner}"));
            return Ok(None);
        };
        let mut selection = ReadSelection { token: token.token, outside: HashSet::new(), unresolved: HashSet::new() };
        if token.all_repos {
            return Ok(Some(selection));
        }
        let cache = self.load_cache();
        let mut missing = Vec::new();
        for name in names {
            let key = repo_key(owner, name);
            match cache.repos.get(&key).and_then(|c| c.holds(token.installation, now)) {
                Some(true) => {}
                Some(false) => {
                    selection.outside.insert(key);
                }
                None => {
                    selection.unresolved.insert(key);
                    missing.push(name.clone());
                }
            }
        }
        let mut lookups = stream::iter(missing)
            .map(|name| async move {
                let result = self.check_repo(owner, &name, token.installation, now).await;
                (name, result)
            })
            .buffer_unordered(REPO_LOOKUPS_IN_FLIGHT);
        let mut fresh = Vec::new();
        loop {
            let (name, result) = match timeout_at(route_by, lookups.next()).await {
                Ok(Some(pair)) => pair,
                Ok(None) => break,
                Err(_) => {
                    warn_once(owner, "repository access checks timed out");
                    break;
                }
            };
            let key = repo_key(owner, &name);
            match result {
                Ok(check) => {
                    selection.unresolved.remove(&key);
                    if !check.reachable {
                        selection.outside.insert(key.clone());
                        warn_once(owner, &unreachable_reason(owner, &name));
                    }
                    fresh.push((key, check));
                }
                Err(e) => warn_once(owner, &format!("{e:#}")),
            }
        }
        if !fresh.is_empty() {
            self.save_checks(fresh, now).await;
        }
        Ok(Some(selection))
    }

    /// Whether this App's installation routes `owner/name`.
    pub async fn routes_repo(&self, owner: &str, name: &str, now: Timestamp) -> Result<bool> {
        if !is_owner(owner) {
            bail!("{owner:?} is not a GitHub account name");
        }
        if !is_repo_name(name) {
            bail!("{name:?} is not a GitHub repository name");
        }
        let owner = owner.to_ascii_lowercase();
        let cache = self.load_cache();
        if self.known_missing(&owner, now) {
            return Ok(false);
        }
        let configured = self.installations.get(&owner).copied();
        let cached_inst = configured.or_else(|| cache.installations.get(&owner).copied());
        if let Some(inst) = cached_inst {
            let all_repos = cache.tokens.get(&inst.to_string()).is_some_and(|t| {
                t.selection.as_deref() == Some(ALL_REPOS) && parse_ts(&t.expires_at).is_some_and(|e| e > now)
            });
            if all_repos {
                return Ok(true);
            }
            if let Some(reachable) = cache.repos.get(&repo_key(&owner, name)).and_then(|c| c.holds(inst, now)) {
                return Ok(reachable);
            }
        }
        let found = self.repo_installation(&owner, name, now).await?;
        let key = repo_key(&owner, name);
        let until = now.checked_add(MISS_TTL).map(iso).unwrap_or_default();
        match (configured, found) {
            (Some(inst), found) => {
                let reachable = found == Some(inst);
                let _ = self
                    .update_cache(move |c| {
                        c.repos.retain(|_, r| parse_ts(&r.until).is_some_and(|u| u > now));
                        c.repos.insert(key, RepoCheck { installation: inst, reachable, until });
                    })
                    .await;
                Ok(reachable)
            }
            (None, Some(inst)) => {
                let _ = self
                    .update_cache(move |c| {
                        c.installations.insert(owner.clone(), inst);
                        c.missing.retain(|o, u| *o != owner && parse_ts(u).is_some_and(|u| u > now));
                        c.repos.retain(|_, r| parse_ts(&r.until).is_some_and(|u| u > now));
                        c.repos.insert(key, RepoCheck { installation: inst, reachable: true, until });
                    })
                    .await;
                Ok(true)
            }
            (None, None) => {
                if let Some(inst) = cached_inst {
                    let _ = self
                        .update_cache(move |c| {
                            c.repos.retain(|_, r| parse_ts(&r.until).is_some_and(|u| u > now));
                            c.repos.insert(key, RepoCheck { installation: inst, reachable: false, until });
                        })
                        .await;
                }
                Ok(false)
            }
        }
    }

    async fn repo_installation(&self, owner: &str, name: &str, now: Timestamp) -> Result<Option<u64>> {
        let jwt = self.jwt(now)?;
        let mut path = format!("/repos/{owner}/{name}/installation");
        let (mut status, mut body, mut location) = self.send(Method::GET, &path, &jwt, None).await?;
        for _ in 0..REDIRECTS {
            let Some(next) = location.take().filter(|_| status.is_redirection()) else { break };
            let Some(rest) = same_api(&self.api, &path, &next) else {
                bail!("GitHub answered {status} to GET {path} with a redirect to another host");
            };
            path = rest;
            (status, body, location) = self.send(Method::GET, &path, &jwt, None).await?;
        }
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            bail!(github_error(&Method::GET, &path, status, &body));
        }
        let id = body["id"].as_u64().filter(|id| *id > 0);
        Ok(Some(id.ok_or_else(|| anyhow!("GitHub's answer to GET {path} had no installation id"))?))
    }

    pub fn jwt(&self, now: Timestamp) -> Result<String> {
        let iat = now.checked_sub(JWT_BACKDATE)?.as_second();
        let exp = now.checked_add(JWT_AHEAD)?.as_second();
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = json!({"iat": iat, "exp": exp, "iss": self.app_id.key()});
        let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?);
        let input = format!("{header}.{claims}");
        let mut sig = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), input.as_bytes(), &mut sig)
            .map_err(|_| anyhow!("signing the GitHub App JWT failed"))?;
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig)))
    }

    pub async fn token(&self, owner: &str, now: Timestamp) -> Result<Option<InstallationToken>> {
        self.token_with(owner, now, Access::Full).await
    }

    pub async fn token_with(&self, owner: &str, now: Timestamp, access: Access) -> Result<Option<InstallationToken>> {
        self.token_for(owner, now, access, false).await
    }

    async fn token_for(
        &self,
        owner: &str,
        now: Timestamp,
        access: Access,
        with_permissions: bool,
    ) -> Result<Option<InstallationToken>> {
        if !is_owner(owner) {
            bail!("{owner:?} is not a GitHub account name");
        }
        let owner = owner.to_ascii_lowercase();
        let cache = self.load_cache();
        let configured = self.installations.get(&owner).copied();
        let cached = configured.is_none().then(|| cache.installations.get(&owner).copied()).flatten();
        let mut installation = match configured.or(cached) {
            Some(id) => id,
            None => match self.lookup(&owner, now).await? {
                Some(id) => id,
                None => {
                    self.note_missing(&owner, now).await;
                    return Ok(None);
                }
            },
        };
        if let Some(hit) = cache.tokens.get(&access.cache_key(installation))
            && let Some(expires_at) = parse_ts(&hit.expires_at)
            && expires_at.duration_since(now) > REFRESH_MARGIN
            && (!with_permissions || hit.permissions.is_some())
        {
            return Ok(Some(InstallationToken {
                token: hit.token.clone(),
                expires_at,
                installation,
                all_repos: hit.selection.as_deref() == Some(ALL_REPOS),
                cached: true,
                warning: None,
                permissions: hit.permissions.clone(),
            }));
        }
        let mut minted = self.mint(installation, now, access).await?;
        if minted.is_none() && cached.is_some() {
            match self.lookup(&owner, now).await? {
                Some(id) => {
                    installation = id;
                    minted = self.mint(id, now, access).await?;
                }
                None => {
                    self.note_missing(&owner, now).await;
                    return Ok(None);
                }
            }
        }
        let Some(Minted { token, expires_at, selection, permissions }) = minted else {
            bail!("GitHub answered 404 Not Found to POST /app/installations/{installation}/access_tokens");
        };
        let all_repos = selection.as_deref() == Some(ALL_REPOS);
        let saved = CachedToken {
            token: token.clone(),
            expires_at: iso(expires_at),
            selection,
            permissions: Some(permissions.clone()),
        };
        let warning = self
            .update_cache(move |c| {
                if configured.is_none() {
                    c.installations.insert(owner.clone(), installation);
                }
                c.missing.retain(|o, until| *o != owner && parse_ts(until).is_some_and(|u| u > now));
                c.tokens.retain(|_, t| parse_ts(&t.expires_at).is_some_and(|e| e > now));
                c.tokens.insert(access.cache_key(installation), saved);
            })
            .await
            .err()
            .map(|e| format!("{e:#}"));
        Ok(Some(InstallationToken {
            token,
            expires_at,
            installation,
            all_repos,
            cached: false,
            warning,
            permissions: Some(permissions),
        }))
    }

    async fn note_missing(&self, owner: &str, now: Timestamp) {
        let owner = owner.to_string();
        let until = now.checked_add(MISS_TTL).map(iso).unwrap_or_default();
        let _ = self
            .update_cache(move |c| {
                c.installations.remove(&owner);
                c.missing.retain(|_, u| parse_ts(u).is_some_and(|u| u > now));
                c.missing.insert(owner, until);
            })
            .await;
    }

    async fn lookup(&self, owner: &str, now: Timestamp) -> Result<Option<u64>> {
        let jwt = self.jwt(now)?;
        for kind in ["orgs", "users"] {
            let path = format!("/{kind}/{owner}/installation");
            let (status, body) = self.call(Method::GET, &path, &jwt).await?;
            if status == StatusCode::NOT_FOUND {
                continue;
            }
            if !status.is_success() {
                bail!(github_error(&Method::GET, &path, status, &body));
            }
            let id = body["id"]
                .as_u64()
                .filter(|id| *id > 0)
                .ok_or_else(|| anyhow!("GitHub's answer to GET {path} had no installation id"))?;
            self.note_organization(owner, kind == "orgs").await;
            return Ok(Some(id));
        }
        Ok(None)
    }

    async fn note_organization(&self, owner: &str, organization: bool) {
        let owner = owner.to_ascii_lowercase();
        let _ = self
            .update_cache(move |c| {
                c.organizations.insert(owner, organization);
            })
            .await;
    }

    pub async fn is_organization(&self, owner: &str, now: Timestamp) -> Result<bool> {
        let owner = owner.to_ascii_lowercase();
        if let Some(known) = self.load_cache().organizations.get(&owner) {
            return Ok(*known);
        }
        let jwt = self.jwt(now)?;
        let path = format!("/orgs/{owner}/installation");
        let (status, body) = self.call(Method::GET, &path, &jwt).await?;
        let organization = match status {
            StatusCode::NOT_FOUND => false,
            s if s.is_success() => true,
            s => bail!(github_error(&Method::GET, &path, s, &body)),
        };
        self.note_organization(&owner, organization).await;
        Ok(organization)
    }

    /// The App's slug, which GitHub shows as the login of the bot that authors its pull requests.
    pub async fn slug(&self, now: Timestamp) -> Result<String> {
        let jwt = self.jwt(now)?;
        let (status, body) = self.call(Method::GET, "/app", &jwt).await?;
        if !status.is_success() {
            bail!(github_error(&Method::GET, "/app", status, &body));
        }
        let slug = body["slug"].as_str().map(str::trim).filter(|s| is_owner(s));
        slug.map(String::from).ok_or_else(|| anyhow!("GitHub's answer to GET /app had no slug"))
    }

    async fn mint(&self, installation: u64, now: Timestamp, access: Access) -> Result<Option<Minted>> {
        let jwt = self.jwt(now)?;
        let path = format!("/app/installations/{installation}/access_tokens");
        let request = match access {
            Access::Full => None,
            Access::Read => {
                let at = format!("/app/installations/{installation}");
                let (status, body) = self.call(Method::GET, &at, &jwt).await?;
                if status == StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                if !status.is_success() {
                    bail!(github_error(&Method::GET, &at, status, &body));
                }
                match Access::request(&body["permissions"]) {
                    Some(r) => Some(r),
                    None => bail!("the GitHub App's installation {installation} grants none of the read permissions"),
                }
            }
        };
        let (status, body, _) = self.send(Method::POST, &path, &jwt, request.as_ref()).await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            bail!(github_error(&Method::POST, &path, status, &body));
        }
        let token = body["token"].as_str().filter(|t| !t.is_empty());
        let expires_at = body["expires_at"].as_str().and_then(parse_ts);
        let selection = body["repository_selection"].as_str().map(str::to_string);
        let permissions = body["permissions"]
            .as_object()
            .map(|p| p.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        match (token, expires_at) {
            (Some(token), Some(expires_at)) => {
                Ok(Some(Minted { token: Secret(token.to_string()), expires_at, selection, permissions }))
            }
            _ => bail!("GitHub's answer to POST {path} had no token or no expiry"),
        }
    }

    async fn call(&self, method: Method, path: &str, jwt: &str) -> Result<(StatusCode, Value)> {
        let (status, body, _) = self.send(method, path, jwt, None).await?;
        Ok((status, body))
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        jwt: &str,
        body: Option<&Value>,
    ) -> Result<(StatusCode, Value, Option<String>)> {
        let url = format!("{}{path}", self.api);
        let mut request = self
            .http
            .request(method.clone(), &url)
            .bearer_auth(jwt)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|e| anyhow!("{method} {url} failed: {}", e.without_url()))?;
        let status = response.status();
        let location =
            response.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()).map(str::to_string);
        let bytes = response.bytes().await.map_err(|e| anyhow!("reading GitHub's answer to {method} {path}: {e}"))?;
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), location))
    }

    fn load_cache(&self) -> Cache {
        Cache::load(&self.cache, self.app_id.key())
    }

    async fn update_cache(&self, change: impl FnOnce(&mut Cache) + Send + 'static) -> Result<()> {
        let path = self.cache.clone();
        let app = self.app_id.key();
        let deadline = crate::github::read_deadline();
        let save = tokio::task::spawn_blocking(move || {
            Cache::update(&path, app, deadline.is_some(), change)
                .with_context(|| format!("saving the GitHub App token cache {}", path.display()))
        });
        match deadline {
            Some(at) => timeout_at(at.min(Instant::now() + std::time::Duration::from_secs(1)), save).await??,
            None => save.await?,
        }
    }
}

impl Cache {
    fn load(path: &Path, app: String) -> Cache {
        let read = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Cache>(&b).ok());
        match read {
            Some(cache) if cache.app == app => cache,
            _ => Cache { app, ..Cache::default() },
        }
    }

    fn update(path: &Path, app: String, bounded: bool, change: impl FnOnce(&mut Cache)) -> std::io::Result<()> {
        private_parent(path)?;
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(lock_path)?;
        if bounded {
            lock.try_lock()?;
        } else {
            lock.lock()?;
        }
        let mut cache = Cache::load(path, app);
        change(&mut cache);
        write_private(path, &serde_json::to_vec_pretty(&cache)?)
    }
}

const TOKEN_PREFIXES: &[&str] = &["ghs_", "ghp_", "gho_", "ghu_", "ghr_", "github_pat_"];

pub fn redact(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = TOKEN_PREFIXES.iter().filter_map(|p| rest.find(p)).min() {
        out.push_str(&rest[..at]);
        out.push_str("<redacted>");
        let tail = &rest[at..];
        let end =
            tail.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))).unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn github_error(method: &Method, path: &str, status: StatusCode, body: &Value) -> String {
    match body["message"].as_str() {
        Some(m) => {
            let m: String = redact(m).chars().take(MESSAGE_CAP).collect();
            format!("GitHub answered {status} to {method} {path}: {m}")
        }
        None => format!("GitHub answered {status} to {method} {path}"),
    }
}

pub(crate) fn private_parent(path: &Path) -> std::io::Result<&Path> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !dir.exists() {
        std::fs::create_dir_all(dir)?;
        crate::platform::private_dir(dir)?;
    }
    Ok(dir)
}

fn same_api(api: &str, path: &str, location: &str) -> Option<String> {
    let base = reqwest::Url::parse(api).ok()?;
    let target = reqwest::Url::parse(&format!("{api}{path}")).ok()?.join(location).ok()?;
    if target.origin() != base.origin() {
        return None;
    }
    let rest = target.path().strip_prefix(base.path().trim_end_matches('/'))?;
    if !rest.starts_with('/') {
        return None;
    }
    Some(match target.query() {
        Some(q) => format!("{rest}?{q}"),
        None => rest.to_string(),
    })
}

pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = private_parent(path)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(CACHE_FILE);
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(std::io::Error::other)?;
    let tmp = dir.join(format!(".{name}.{}.{}", std::process::id(), u64::from_le_bytes(nonce)));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

pub fn parse_key(pem: &str) -> Result<RsaKeyPair> {
    let (label, der) = pem_block(pem)?;
    let key = match label {
        "RSA PRIVATE KEY" => RsaKeyPair::from_der(&der),
        "PRIVATE KEY" => RsaKeyPair::from_pkcs8(&der),
        _ => bail!("expected an RSA private key in PEM form, found a {label} block"),
    };
    key.map_err(|e| anyhow!("not a usable RSA private key ({e})"))
}

fn pem_block(pem: &str) -> Result<(&str, Vec<u8>)> {
    let mut lines = pem.lines().map(str::trim);
    let label = lines
        .find_map(|l| l.strip_prefix("-----BEGIN ").and_then(|r| r.strip_suffix("-----")))
        .ok_or_else(|| anyhow!("no PEM block found"))?;
    let end = format!("-----END {label}-----");
    let mut body = String::new();
    for line in lines {
        if line == end {
            let der = STANDARD.decode(body.as_bytes()).map_err(|_| anyhow!("the PEM block is not valid base64"))?;
            return Ok((label, der));
        }
        body.push_str(line);
    }
    bail!("the PEM block has no END line")
}

pub fn is_owner(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !s.starts_with('-')
}

pub fn is_repo_name(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && s != "."
        && s != ".."
}

fn repo_key(owner: &str, name: &str) -> String {
    format!("{}/{}", owner.to_ascii_lowercase(), name.to_ascii_lowercase())
}

pub fn is_api_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.username().is_empty() && u.password().is_none() && (u.scheme() == "https" || crate::release::is_loopback(url))
    })
}

pub fn split_repo(repo: &str) -> Option<(&str, &str)> {
    let (owner, name) = repo.split_once('/')?;
    (is_owner(owner) && is_repo_name(name)).then_some((owner, name))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CredentialRequest {
    pub protocol: Option<String>,
    pub host: Option<String>,
    pub path: Option<String>,
}

impl CredentialRequest {
    pub fn parse(input: &str) -> CredentialRequest {
        let mut req = CredentialRequest::default();
        for line in input.lines() {
            if line.is_empty() {
                break;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let slot = match key {
                "protocol" => &mut req.protocol,
                "host" => &mut req.host,
                "path" => &mut req.path,
                _ => continue,
            };
            *slot = Some(value.to_string());
        }
        req
    }

    pub fn is_gist(&self) -> bool {
        self.protocol.as_deref() == Some("https")
            && self.host.as_deref().is_some_and(|h| h.eq_ignore_ascii_case("gist.github.com"))
    }

    pub fn is_github(&self) -> bool {
        self.protocol.as_deref() == Some("https")
            && self.host.as_deref().is_some_and(|h| h.eq_ignore_ascii_case("github.com"))
    }

    pub fn github_owner(&self) -> Option<&str> {
        if !self.is_github() {
            return None;
        }
        let owner = self.path.as_deref()?.trim_start_matches('/').split('/').next()?;
        is_owner(owner).then_some(owner)
    }

    pub fn github_repo(&self) -> Option<&str> {
        self.github_owner()?;
        let name = self.path.as_deref()?.trim_start_matches('/').split('/').nth(1)?;
        let name = name.strip_suffix(".git").unwrap_or(name);
        is_repo_name(name).then_some(name)
    }
}

pub fn credential_answer(token: &InstallationToken) -> String {
    format!(
        "username={GIT_USERNAME}\npassword={}\npassword_expiry_utc={}\n",
        token.token.expose(),
        token.expires_at.as_second()
    )
}

pub fn agent_session() -> bool {
    std::env::var(THREAD_ENV).is_ok_and(|t| !t.trim().is_empty())
}

pub fn ignored_opt_out() -> Option<&'static str> {
    let off = std::env::var(OPT_OUT_ENV)
        .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no"));
    (off && agent_session()).then_some(IGNORED_OPT_OUT)
}

pub(crate) const TOKENS: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

pub fn token_in_env() -> bool {
    TOKENS.iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

#[derive(Debug)]
pub enum Route {
    App(InstallationToken),
    User(String),
    Known(String),
}

pub async fn route(
    config: Option<&GithubAppConfig>,
    cache: PathBuf,
    owner: &str,
    names: &[&str],
    now: Timestamp,
) -> Route {
    route_needing(config, cache, owner, names, now, None).await
}

pub async fn route_needing(
    config: Option<&GithubAppConfig>,
    cache: PathBuf,
    owner: &str,
    names: &[&str],
    now: Timestamp,
    need: Option<&Need>,
) -> Route {
    let Some(config) = config else {
        return Route::User("githubApp is not set in the config".into());
    };
    let app = match GithubApp::new(config, cache) {
        Ok(app) => app,
        Err(e) => return Route::User(format!("{e:#}")),
    };
    let cached_names = if need.is_some_and(|n| n.all_repos) { &[][..] } else { names };
    if let Some(miss) = app.known_miss(owner, cached_names, now) {
        return Route::Known(miss);
    }
    let token = match app.token_for(owner, now, Access::Full, need.is_some()).await {
        Ok(Some(token)) => token,
        Ok(None) => return Route::User(format!("the GitHub App has no installation on {owner}")),
        Err(e) => return Route::User(format!("{e:#}")),
    };
    if let Some(need) = need
        && let Err(why) = needs_met(&app, &token, owner, need, now).await
    {
        return Route::User(why);
    }
    let missing = match need {
        Some(need) if need.all_repos => app.outside(&token, owner, names, true, now).await,
        _ => app.unreachable(&token, owner, names, false, now).await,
    };
    match missing {
        Ok(None) => Route::App(token),
        Ok(Some(name)) if token.all_repos => Route::User(not_included(owner, &name)),
        Ok(Some(name)) => Route::User(unreachable_reason(owner, &name)),
        Err(e) => Route::User(format!("{e:#}")),
    }
}

async fn needs_met(
    app: &GithubApp,
    token: &InstallationToken,
    owner: &str,
    need: &Need,
    now: Timestamp,
) -> Result<(), String> {
    let granted = token.permissions.clone().unwrap_or_default();
    if let Some(missing) = need.missing(&granted) {
        return Err(format!("the GitHub App's installation on {owner} does not grant {missing}"));
    }
    if need.all_repos && !token.all_repos {
        return Err(format!("the GitHub App's installation on {owner} covers selected repositories only"));
    }
    if need.organization && !app.is_organization(owner, now).await.map_err(|e| format!("{e:#}"))? {
        return Err(format!("{owner} is not an organization"));
    }
    Ok(())
}

pub fn unreachable_reason(owner: &str, name: &str) -> String {
    format!("{}; {}", not_included(owner, name), add_hint(owner, name))
}

fn not_included(owner: &str, name: &str) -> String {
    format!("the GitHub App's installation on {owner} does not include {owner}/{name}")
}

fn add_hint(owner: &str, name: &str) -> String {
    format!("add {owner}/{name} to the installation's repositories")
}

pub fn fallback_line(reason: &str, then: &str) -> String {
    let reason = redact(reason);
    let lines: Vec<&str> = reason.split(['\n', '\r']).filter(|l| !l.is_empty()).collect();
    format!("inspan github-app: {}; {then}", lines.join(" "))
}

pub(crate) fn warn_once(owner: &str, reason: &str) {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    let key = format!("{owner}\n{reason}");
    let fresh = SEEN.get_or_init(Default::default).lock().is_ok_and(|mut seen| seen.insert(key));
    if fresh {
        tracing::warn!("{}", fallback_line(reason, "the service's gh uses your own GitHub login"));
    }
}

pub(crate) fn own_config() -> Result<Option<GithubAppConfig>> {
    if token_in_env() {
        return Ok(None);
    }
    saved_config()
}

fn saved_config() -> Result<Option<GithubAppConfig>> {
    Ok(crate::config::Config::load(&crate::config::default_path())?.github_app)
}

pub async fn own_call_token(owner: &str, names: &[&str]) -> Result<Option<Secret>, String> {
    call_token(own_config(), owner, names).await
}

/// The App token that a process started without this one's GitHub tokens would get.
pub(crate) async fn call_token_without_env(owner: &str, names: &[&str]) -> Result<Option<Secret>, String> {
    call_token(saved_config(), owner, names).await
}

async fn call_token(
    config: Result<Option<GithubAppConfig>>,
    owner: &str,
    names: &[&str],
) -> Result<Option<Secret>, String> {
    let Some(config) = config.map_err(|e| format!("{e:#}"))? else {
        return Ok(None);
    };
    match route(Some(&config), GithubApp::default_cache_path(), owner, names, Timestamp::now()).await {
        Route::App(token) => Ok(Some(token.token)),
        Route::Known(_) => Ok(None),
        Route::User(reason) => Err(reason),
    }
}
