use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use axum::Json;
use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use inspan::clock::{iso, parse_ts};
use inspan::config::{AppId, Config, GithubAppConfig};
use inspan::github_app::{self, CredentialRequest, GithubApp};
use jiff::{SignedDuration, Timestamp};
use ring::signature::{KeyPair, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

const NOW: &str = "2026-12-02T12:00:00Z";

fn now() -> Timestamp {
    parse_ts(NOW).unwrap()
}

fn openssl(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("openssl").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).unwrap())
}

fn pkcs8_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        openssl(&["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"]).expect("openssl genpkey")
    })
}

fn pkcs1_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k.pem");
        std::fs::write(&path, pkcs8_key()).unwrap();
        let path = path.to_str().unwrap();
        let pem = openssl(&["rsa", "-in", path, "-traditional"]).or_else(|| openssl(&["rsa", "-in", path])).unwrap();
        assert!(pem.contains("BEGIN RSA PRIVATE KEY"), "openssl rsa gave no PKCS#1 key");
        pem
    })
}

#[derive(Default)]
struct Fake {
    orgs: Mutex<BTreeMap<String, u64>>,
    users: BTreeMap<String, u64>,
    lifetime_minutes: Mutex<i64>,
    issued_at: Mutex<Option<Timestamp>>,
    lookups: AtomicUsize,
    mints: AtomicUsize,
    auth: Mutex<Vec<String>>,
    fail_mint: Mutex<Option<(u16, Value)>>,
    selected: Mutex<BTreeMap<u64, Vec<String>>>,
    repo_lookups: AtomicUsize,
    omit_selection: Mutex<bool>,
    renamed: Mutex<BTreeMap<String, String>>,
    relative_redirect: Mutex<bool>,
    mint_bodies: Mutex<Vec<Value>>,
    granted: Mutex<Option<Value>>,
    repo_answer: Mutex<Option<(u16, Value)>>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            orgs: Mutex::new(BTreeMap::from([("acme".into(), 11)])),
            users: BTreeMap::from([("solo".into(), 22)]),
            lifetime_minutes: Mutex::new(60),
            ..Fake::default()
        }
    }

    fn token(n: usize) -> String {
        format!("ghs_FakeInstallToken{n:04}")
    }

    fn select(&self, installation: u64, repos: &[&str]) {
        self.selected.lock().unwrap().insert(installation, repos.iter().map(|r| r.to_string()).collect());
    }

    fn granted(&self) -> Value {
        self.granted.lock().unwrap().clone().unwrap_or_else(|| {
            json!({"actions": "read", "checks": "read", "contents": "write", "issues": "write", "metadata": "read",
                   "pull_requests": "write", "statuses": "read"})
        })
    }

    fn grant(&self, extra: Value) {
        let mut granted = self.granted();
        granted.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        *self.granted.lock().unwrap() = Some(granted);
    }

    fn owner_installation(&self, owner: &str) -> Option<u64> {
        self.orgs.lock().unwrap().get(owner).copied().or_else(|| self.users.get(owner).copied())
    }
}

async fn repo_installation(
    State(fake): State<Arc<Fake>>,
    UrlPath((owner, name)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    fake.repo_lookups.fetch_add(1, Ordering::SeqCst);
    fake.auth.lock().unwrap().push(headers["authorization"].to_str().unwrap().to_string());
    if let Some((status, body)) = fake.repo_answer.lock().unwrap().take() {
        return (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
    }
    if let Some(new) = fake.renamed.lock().unwrap().get(&name).filter(|n| **n != format!("{owner}/{name}")).cloned() {
        let host = headers["host"].to_str().unwrap();
        let relative = *fake.relative_redirect.lock().unwrap();
        let to = format!(
            "{}/repos/{}/installation",
            if relative { String::new() } else { format!("http://{host}") },
            if new.contains('/') { new } else { format!("{owner}/{new}") }
        );
        return (StatusCode::MOVED_PERMANENTLY, [("location", to)], Json(json!({"message": "Moved Permanently"})))
            .into_response();
    }
    let reaches = fake.owner_installation(&owner).filter(|id| {
        fake.selected.lock().unwrap().get(id).is_none_or(|repos| repos.iter().any(|r| r.eq_ignore_ascii_case(&name)))
    });
    match reaches {
        Some(id) => Json(json!({"id": id, "account": {"login": owner}})).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))).into_response(),
    }
}

async fn installation(
    State(fake): State<Arc<Fake>>,
    UrlPath((kind, owner)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    fake.lookups.fetch_add(1, Ordering::SeqCst);
    fake.auth.lock().unwrap().push(headers["authorization"].to_str().unwrap().to_string());
    let found =
        if kind == "orgs" { fake.orgs.lock().unwrap().get(&owner).copied() } else { fake.users.get(&owner).copied() };
    match found {
        Some(id) => Json(json!({"id": id, "account": {"login": owner}})).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))).into_response(),
    }
}

async fn access_token(
    State(fake): State<Arc<Fake>>,
    UrlPath(id): UrlPath<u64>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    fake.auth.lock().unwrap().push(headers["authorization"].to_str().unwrap().to_string());
    fake.mint_bodies.lock().unwrap().push(serde_json::from_slice(&body).unwrap_or(Value::Null));
    if let Some((status, body)) = fake.fail_mint.lock().unwrap().clone() {
        return (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
    }
    let known =
        id == 77 || fake.users.values().any(|v| *v == id) || fake.orgs.lock().unwrap().values().any(|v| *v == id);
    if !known {
        return (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))).into_response();
    }
    let n = fake.mints.fetch_add(1, Ordering::SeqCst) + 1;
    let issued = fake.issued_at.lock().unwrap().unwrap_or_else(now);
    let minutes = *fake.lifetime_minutes.lock().unwrap();
    let expires = issued.checked_add(SignedDuration::from_mins(minutes)).unwrap();
    let asked: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let permissions = match asked.get("permissions") {
        Some(p) => p.clone(),
        None => fake.granted(),
    };
    let mut body =
        json!({"token": Fake::token(n), "expires_at": iso(expires), "permissions": permissions, "installation": id});
    if !*fake.omit_selection.lock().unwrap() {
        let selected = fake.selected.lock().unwrap().contains_key(&id);
        body["repository_selection"] = json!(if selected { "selected" } else { "all" });
    }
    (StatusCode::CREATED, Json(body)).into_response()
}

async fn installation_info(State(fake): State<Arc<Fake>>, UrlPath(id): UrlPath<u64>) -> Response {
    Json(json!({"id": id, "permissions": fake.granted()})).into_response()
}

async fn app_info(State(fake): State<Arc<Fake>>, headers: HeaderMap) -> Response {
    fake.auth.lock().unwrap().push(headers["authorization"].to_str().unwrap().to_string());
    Json(json!({"id": 12345, "slug": "acme-agents", "name": "Acme agents"})).into_response()
}

async fn start(fake: Fake) -> (Arc<Fake>, String) {
    let fake = Arc::new(fake);
    let app = Router::new()
        .route("/repos/{owner}/{name}/installation", get(repo_installation))
        .route("/{kind}/{owner}/installation", get(installation))
        .route("/app/installations/{id}/access_tokens", post(access_token))
        .route("/app/installations/{id}", get(installation_info))
        .route("/app", get(app_info))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fake, format!("http://{addr}"))
}

struct Setup {
    dir: tempfile::TempDir,
    api: String,
    fake: Arc<Fake>,
}

impl Setup {
    async fn new() -> Setup {
        Setup::with(Fake::new()).await
    }

    async fn with(fake: Fake) -> Setup {
        let (fake, api) = start(fake).await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app.pem"), pkcs1_key()).unwrap();
        Setup { dir, api, fake }
    }

    fn config(&self) -> GithubAppConfig {
        GithubAppConfig {
            app_id: AppId::Number(12345),
            private_key_path: self.dir.path().join("app.pem"),
            installations: BTreeMap::new(),
            api_url: Some(self.api.clone()),
        }
    }

    fn cache(&self) -> PathBuf {
        GithubApp::cache_path(&self.dir.path().join("state"))
    }

    fn app(&self) -> GithubApp {
        GithubApp::new(&self.config(), self.cache()).unwrap()
    }
}

fn decode(part: &str) -> Value {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
}

#[tokio::test]
async fn the_jwt_is_rs256_with_backdated_iat_and_a_short_exp() {
    let s = Setup::new().await;
    let jwt = s.app().jwt(now()).unwrap();
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(decode(parts[0]), json!({"alg": "RS256", "typ": "JWT"}));
    let claims = decode(parts[1]);
    let t = now().as_second();
    assert_eq!(claims["iat"], json!(t - 60));
    assert_eq!(claims["exp"], json!(t + 540));
    assert!(claims["exp"].as_i64().unwrap() - t <= 600, "exp must be at most 10 minutes ahead");
    assert_eq!(claims["iss"], json!("12345"));
    let key = github_app::parse_key(pkcs1_key()).unwrap();
    let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key.public_key().as_ref())
        .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
        .expect("the signature verifies with the App's public key");
}

#[tokio::test]
async fn a_client_id_goes_into_iss_as_given() {
    let s = Setup::new().await;
    let mut config = s.config();
    config.app_id = AppId::Text("Iv23liFakeClient".into());
    let jwt = GithubApp::new(&config, s.cache()).unwrap().jwt(now()).unwrap();
    assert_eq!(decode(jwt.split('.').nth(1).unwrap())["iss"], json!("Iv23liFakeClient"));
}

#[test]
fn pkcs1_and_pkcs8_keys_both_load_and_other_pem_does_not() {
    assert!(github_app::parse_key(pkcs1_key()).is_ok());
    assert!(github_app::parse_key(pkcs8_key()).is_ok());
    let cert = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
    assert!(github_app::parse_key(cert).is_err());
    assert!(github_app::parse_key("not a key").is_err());
}

#[tokio::test]
async fn a_bad_key_file_fails_without_echoing_the_file() {
    let s = Setup::new().await;
    std::fs::write(
        s.dir.path().join("app.pem"),
        "-----BEGIN RSA PRIVATE KEY-----\nc2VjcmV0LWJ5dGVz\n-----END RSA PRIVATE KEY-----\n",
    )
    .unwrap();
    let err = format!("{:#}", GithubApp::new(&s.config(), s.cache()).err().unwrap());
    assert!(err.contains("app.pem"), "{err}");
    assert!(!err.contains("c2VjcmV0LWJ5dGVz"), "{err}");
}

fn hours(h: i64) -> Timestamp {
    now().checked_add(SignedDuration::from_hours(h)).unwrap()
}

#[tokio::test]
async fn an_org_owner_finds_its_installation_and_caches_the_lookup() {
    let s = Setup::new().await;
    assert_eq!(s.app().token("Acme", now()).await.unwrap().unwrap().installation, 11);
    assert_eq!(s.fake.lookups.load(Ordering::SeqCst), 1);
    *s.fake.issued_at.lock().unwrap() = Some(hours(2));
    let later = s.app().token("acme", hours(2)).await.unwrap().unwrap();
    assert!(!later.cached);
    assert_eq!(later.installation, 11);
    assert_eq!(s.fake.lookups.load(Ordering::SeqCst), 1, "a second process reads the cached lookup");
    assert!(s.fake.auth.lock().unwrap().iter().all(|a| a.starts_with("Bearer ey")), "calls carry the App JWT");
}

#[tokio::test]
async fn the_apps_slug_comes_from_get_app_under_its_jwt() {
    let s = Setup::new().await;
    assert_eq!(s.app().slug(now()).await.unwrap(), "acme-agents");
    assert!(s.fake.auth.lock().unwrap().iter().all(|a| a.starts_with("Bearer ey")), "the call carries the App JWT");
}

#[tokio::test]
async fn a_user_owner_falls_through_to_the_users_endpoint() {
    let s = Setup::new().await;
    assert_eq!(s.app().token("solo", now()).await.unwrap().unwrap().installation, 22);
    assert_eq!(s.fake.lookups.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_owner_without_an_installation_gets_none() {
    let s = Setup::new().await;
    assert!(s.app().token("stranger", now()).await.unwrap().is_none());
    assert_eq!(s.fake.lookups.load(Ordering::SeqCst), 2);
    assert_eq!(s.fake.mints.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_reinstalled_app_replaces_the_cached_installation() {
    let s = Setup::new().await;
    s.app().token("acme", now()).await.unwrap().unwrap();
    s.fake.orgs.lock().unwrap().insert("acme".into(), 33);
    *s.fake.issued_at.lock().unwrap() = Some(hours(2));
    let token = s.app().token("acme", hours(2)).await.unwrap().unwrap();
    assert_eq!(token.installation, 33);
    let raw: Value = serde_json::from_slice(&std::fs::read(s.cache()).unwrap()).unwrap();
    assert_eq!(raw["installations"]["acme"], json!(33));
    s.fake.orgs.lock().unwrap().remove("acme");
    *s.fake.issued_at.lock().unwrap() = Some(hours(4));
    assert!(s.app().token("acme", hours(4)).await.unwrap().is_none());
    let raw: Value = serde_json::from_slice(&std::fs::read(s.cache()).unwrap()).unwrap();
    assert!(raw["installations"].get("acme").is_none(), "{raw}");
}

#[tokio::test]
async fn a_configured_installation_skips_the_lookup() {
    let s = Setup::new().await;
    let mut config = s.config();
    config.installations.insert("Widgets-Co".into(), 77);
    let app = GithubApp::new(&config, s.cache()).unwrap();
    let token = app.token("widgets-co", now()).await.unwrap().unwrap();
    assert_eq!(token.installation, 77);
    assert_eq!(s.fake.lookups.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_invalid_owner_is_refused_before_any_request() {
    let s = Setup::new().await;
    assert!(s.app().token("../app", now()).await.is_err());
    assert_eq!(s.fake.lookups.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_token_is_reused_from_the_cache_within_its_lifetime() {
    let s = Setup::new().await;
    let first = s.app().token("acme", now()).await.unwrap().unwrap();
    assert!(!first.cached);
    assert_eq!(first.token.expose(), Fake::token(1));
    let later = now().checked_add(SignedDuration::from_mins(54)).unwrap();
    let second = s.app().token("acme", later).await.unwrap().unwrap();
    assert!(second.cached);
    assert_eq!(second.token, first.token);
    assert_eq!(second.expires_at, first.expires_at);
    assert_eq!(s.fake.mints.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_token_within_five_minutes_of_expiry_is_refreshed() {
    let s = Setup::new().await;
    s.app().token("acme", now()).await.unwrap().unwrap();
    let late = now().checked_add(SignedDuration::from_mins(56)).unwrap();
    *s.fake.issued_at.lock().unwrap() = Some(late);
    let fresh = s.app().token("acme", late).await.unwrap().unwrap();
    assert!(!fresh.cached);
    assert_eq!(fresh.token.expose(), Fake::token(2));
    assert_eq!(s.fake.mints.load(Ordering::SeqCst), 2);
    let again = s.app().token("acme", late).await.unwrap().unwrap();
    assert!(again.cached);
    assert_eq!(again.token.expose(), Fake::token(2));
}

#[tokio::test]
async fn an_expired_token_is_dropped_from_the_cache() {
    let s = Setup::new().await;
    s.app().token("acme", now()).await.unwrap().unwrap();
    let next_day = now().checked_add(SignedDuration::from_hours(24)).unwrap();
    *s.fake.issued_at.lock().unwrap() = Some(next_day);
    s.app().token("solo", next_day).await.unwrap().unwrap();
    let raw = std::fs::read_to_string(s.cache()).unwrap();
    assert!(!raw.contains(&Fake::token(1)), "the expired acme token is gone");
    assert!(raw.contains(&Fake::token(2)));
}

#[tokio::test]
async fn a_cache_from_another_app_is_ignored() {
    let s = Setup::new().await;
    s.app().token("acme", now()).await.unwrap().unwrap();
    let mut config = s.config();
    config.app_id = AppId::Number(999);
    let other = GithubApp::new(&config, s.cache()).unwrap().token("acme", now()).await.unwrap().unwrap();
    assert!(!other.cached);
    assert_eq!(s.fake.lookups.load(Ordering::SeqCst), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn the_cache_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let s = Setup::new().await;
    s.app().token("acme", now()).await.unwrap().unwrap();
    let mode = std::fs::metadata(s.cache()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let dir = std::fs::metadata(s.cache().parent().unwrap()).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir, 0o700);
    let leftovers: Vec<_> = std::fs::read_dir(s.cache().parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != github_app::CACHE_FILE && *n != format!("{}.lock", github_app::CACHE_FILE))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn an_unwritable_cache_still_returns_the_token_with_a_warning_that_omits_it() {
    let s = Setup::new().await;
    std::fs::create_dir_all(s.cache()).unwrap();
    let token = s.app().token("acme", now()).await.unwrap().unwrap();
    assert_eq!(token.token.expose(), Fake::token(1));
    let warning = token.warning.expect("a cache write warning");
    assert!(!warning.contains(&Fake::token(1)), "{warning}");
}

#[tokio::test]
async fn errors_and_debug_output_never_carry_the_token() {
    let leak = "ghs_ShouldNeverBeShown";
    let s = Setup::new().await;
    *s.fake.fail_mint.lock().unwrap() = Some((500, json!({"message": "boom", "token": leak})));
    let err = format!("{:#}", s.app().token("acme", now()).await.unwrap_err());
    assert!(err.contains("500") && err.contains("boom"), "{err}");
    assert!(!err.contains(leak), "{err}");
    *s.fake.fail_mint.lock().unwrap() = Some((401, json!({"message": format!("Bad credentials {leak}.")})));
    let err = format!("{:#}", s.app().token("acme", now()).await.unwrap_err());
    assert!(err.ends_with("Bad credentials <redacted>"), "{err}");
    assert!(!err.contains(leak), "{err}");
    *s.fake.fail_mint.lock().unwrap() = Some((201, json!({"token": leak})));
    let err = format!("{:#}", s.app().token("acme", now()).await.unwrap_err());
    assert!(!err.contains(leak), "{err}");
    *s.fake.fail_mint.lock().unwrap() = None;
    let token = s.app().token("acme", now()).await.unwrap().unwrap();
    let shown = format!("{token:?}");
    assert!(!shown.contains(token.token.expose()), "{shown}");
}

#[test]
fn redact_hides_every_github_token_shape() {
    assert_eq!(
        github_app::redact("a ghs_abc123 b \"ghp_X\" github_pat_11A_b-c ghs_42_eyJh.eyJi.c2ln end"),
        "a <redacted> b \"<redacted>\" <redacted> <redacted> end"
    );
    assert_eq!(github_app::redact("Bad credentials"), "Bad credentials");
}

#[tokio::test]
async fn concurrent_mints_keep_each_others_cache_entries() {
    let s = Setup::new().await;
    let (a, b) = (s.app(), s.app());
    let (x, y) = tokio::join!(a.token("acme", now()), b.token("solo", now()));
    let (x, y) = (x.unwrap().unwrap(), y.unwrap().unwrap());
    assert!(x.warning.is_none() && y.warning.is_none());
    let raw: Value = serde_json::from_slice(&std::fs::read(s.cache()).unwrap()).unwrap();
    assert_eq!(raw["installations"], json!({"acme": 11, "solo": 22}));
    assert_eq!(raw["tokens"].as_object().unwrap().len(), 2, "{raw}");
}

#[test]
fn the_credential_request_names_a_github_owner_only_for_https_github_com_with_a_path() {
    let req = CredentialRequest::parse("protocol=https\nhost=github.com\npath=Acme/widgets.git\n\n");
    assert_eq!(req.github_owner(), Some("Acme"));
    let no_path = CredentialRequest::parse("protocol=https\nhost=github.com\n");
    assert_eq!(no_path.github_owner(), None);
    let other = CredentialRequest::parse("protocol=https\nhost=gitlab.example.com\npath=acme/w.git\n");
    assert_eq!(other.github_owner(), None);
    let plain = CredentialRequest::parse("protocol=http\nhost=github.com\npath=acme/w.git\n");
    assert_eq!(plain.github_owner(), None);
    let after_blank = CredentialRequest::parse("protocol=https\nhost=github.com\n\npath=acme/w.git\n");
    assert_eq!(after_blank.github_owner(), None);
}

#[test]
fn github_app_config_validates() {
    let ok = Config::from_value(json!({"githubApp": {
        "appId": 12345, "privateKeyPath": "~/.config/inspan/agent-app.pem", "installations": {"acme": 11}
    }}))
    .unwrap();
    let app = ok.github_app.unwrap();
    assert_eq!(app.api(), github_app::DEFAULT_API);
    assert!(app.key_path().ends_with(".config/inspan/agent-app.pem"));
    assert!(!app.key_path().starts_with("~"));
    assert!(Config::from_value(json!({"githubApp": {"appId": "Iv23liX", "privateKeyPath": "k.pem"}})).is_ok());
    for bad in [
        json!({"appId": 0, "privateKeyPath": "k.pem"}),
        json!({"appId": " ", "privateKeyPath": "k.pem"}),
        json!({"appId": 1, "privateKeyPath": ""}),
        json!({"appId": 1, "privateKeyPath": "k.pem", "installations": {"a/b": 1}}),
        json!({"appId": 1, "privateKeyPath": "k.pem", "installations": {"acme": 0}}),
        json!({"appId": 1, "privateKeyPath": "k.pem", "apiUrl": "http://api.example.com"}),
        json!({"appId": 1, "privateKeyPath": "k.pem", "apiUrl": "https://user:pw@api.example.com"}),
        json!({"appId": 1, "privateKeyPath": "k.pem", "webhook": true}),
        json!({"privateKeyPath": "k.pem"}),
    ] {
        assert!(Config::from_value(json!({"githubApp": bad.clone()})).is_err(), "{bad}");
    }
    assert!(Config::default().github_app.is_none());
    let shown = serde_json::to_value(Config::default()).unwrap();
    assert!(shown.get("githubApp").is_none(), "an unset githubApp stays out of the shown config");
}

struct Cli {
    s: Setup,
    config: PathBuf,
}

impl Cli {
    async fn new() -> Cli {
        Cli::with(Setup::new().await)
    }

    fn with(s: Setup) -> Cli {
        s.fake.issued_at.lock().unwrap().get_or_insert_with(Timestamp::now);
        let config = s.dir.path().join("config.json");
        let app = serde_json::to_value(s.config()).unwrap();
        std::fs::write(&config, json!({"githubApp": app}).to_string()).unwrap();
        Cli { s, config }
    }

    async fn run(&self, args: &[&str], stdin: &str) -> (bool, String, String) {
        self.run_env(args, stdin, &[(THREAD, "thread-1")]).await
    }

    async fn run_env(&self, args: &[&str], stdin: &str, env: &[(&str, &str)]) -> (bool, String, String) {
        let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &self.config, self.s.dir.path());
        cmd.args(args).envs(env.iter().copied());
        finish(cmd, stdin).await
    }
}

const THREAD: &str = "T3CODE_THREAD_ID";
const QUIT: &str = "quit=true\n";
const STOPS: &str = "git stops here instead of using your own GitHub login";
const NO_OWNER: &str = "remotes name no one github.com owner";
const REFUSES: &str = "the gh link refuses";
const GH_STOPS: &str = "gh stops here instead of using your own GitHub login";

fn command(program: &Path, config: &Path, home: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    for k in [
        THREAD,
        "INSPAN_GITHUB_APP",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_REPO",
        "GH_HOST",
        "GH_CONFIG_DIR",
        "XDG_CONFIG_HOME",
        "INSPAN_STATE_DIR",
        "T3CM_STATE_DIR",
    ] {
        cmd.env_remove(k);
    }
    cmd.env("HOME", home)
        .env("INSPAN_CONFIG", config)
        .env("INSPAN_STATE_DIR", home.join("state"))
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("RUST_LOG", "trace")
        .current_dir(home);
    cmd
}

async fn run_with(config: &Path, home: &Path, args: &[&str], stdin: &str) -> (bool, String, String) {
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), config, home);
    cmd.args(args).env(THREAD, "thread-1");
    finish(cmd, stdin).await
}

async fn finish(mut cmd: tokio::process::Command, stdin: &str) -> (bool, String, String) {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(stdin.as_bytes()).await.unwrap();
    drop(input);
    let out = child.wait_with_output().await.unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[tokio::test]
async fn the_token_command_prints_a_token_and_reuses_it() {
    let cli = Cli::new().await;
    let (ok, out, err) = cli.run(&["github-app", "token", "--owner", "acme"], "").await;
    assert!(ok, "{err}");
    assert_eq!(out, format!("{}\n", Fake::token(1)));
    assert!(!err.contains("ghs_"), "{err}");
    let (ok, again, err) = cli.run(&["github-app", "token", "--repo", "acme/widgets"], "").await;
    assert!(ok, "{err}");
    assert_eq!(again, out);
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_token_command_fails_for_an_owner_without_an_installation() {
    let cli = Cli::new().await;
    let (ok, out, err) = cli.run(&["github-app", "token", "--owner", "stranger"], "").await;
    assert!(!ok);
    assert!(out.is_empty());
    assert!(err.contains("no installation on stranger"), "{err}");
}

#[tokio::test]
async fn the_token_command_needs_the_config() {
    let s = Setup::new().await;
    let missing = s.dir.path().join("none.json");
    let (ok, out, err) = run_with(&missing, s.dir.path(), &["github-app", "token", "--owner", "acme"], "").await;
    assert!(!ok);
    assert!(out.is_empty());
    assert!(err.contains("githubApp is not set"), "{err}");
}

fn issued_at(cli: &Cli) -> Timestamp {
    cli.s.fake.issued_at.lock().unwrap().unwrap()
}

#[tokio::test]
async fn the_credential_helper_answers_get_with_the_cached_token() {
    let cli = Cli::new().await;
    let (_, printed, _) = cli.run(&["github-app", "token", "--owner", "acme"], "").await;
    let (ok, out, err) = cli
        .run(&["github-app", "credential", "get"], "protocol=https\nhost=github.com\npath=acme/widgets.git\n\n")
        .await;
    assert!(ok, "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "username=x-access-token");
    assert_eq!(lines[1], format!("password={}", printed.trim()));
    let expiry: i64 = lines[2].strip_prefix("password_expiry_utc=").unwrap().parse().unwrap();
    let issued = issued_at(&cli);
    assert_eq!(expiry, issued.checked_add(SignedDuration::from_hours(1)).unwrap().as_second());
    assert!(err.is_empty(), "{err}");
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_credential_helper_stays_silent_where_it_does_not_apply() {
    let cli = Cli::new().await;
    for (op, input) in [
        ("get", "protocol=https\nhost=gitlab.example.com\npath=acme/w.git\n"),
        ("store", "protocol=https\nhost=github.com\npath=acme/w.git\nusername=x\npassword=y\n"),
        ("erase", "protocol=https\nhost=github.com\npath=acme/w.git\n"),
    ] {
        let (ok, out, err) = cli.run(&["github-app", "credential", op], input).await;
        assert!(ok, "{op} {input}: {err}");
        assert!(out.is_empty(), "{op} {input}: {out}");
        assert!(err.is_empty(), "{op} {input}: {err}");
    }
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_failed_mint_stops_git_without_leaking() {
    let leak = "ghs_ShouldNeverBeShown";
    let fake = Fake::new();
    *fake.fail_mint.lock().unwrap() = Some((403, json!({"message": "Resource not accessible", "token": leak})));
    let cli = Cli::with(Setup::with(fake).await);
    let (ok, out, err) =
        cli.run(&["github-app", "credential", "get"], "protocol=https\nhost=github.com\npath=acme/w.git\n").await;
    assert!(ok);
    assert_eq!(out, QUIT);
    assert!(err.contains("403") && err.contains(STOPS), "{err}");
    assert!(!err.contains(leak), "{err}");
    let (ok, out, err) = cli.run(&["github-app", "token", "--owner", "acme"], "").await;
    assert!(!ok);
    assert!(out.is_empty());
    assert!(!err.contains(leak), "{err}");
}

#[tokio::test]
async fn the_credential_helper_answers_only_in_agent_sessions() {
    let cli = Cli::new().await;
    let input = "protocol=https\nhost=github.com\npath=acme/widgets.git\n\n";
    for env in [vec![], vec![(THREAD, "")], vec![("INSPAN_GITHUB_APP", "off")]] {
        let (ok, out, err) = cli.run_env(&["github-app", "credential", "get"], input, &env).await;
        assert!(ok, "{env:?}: {err}");
        assert!(out.is_empty() && err.is_empty(), "{env:?}: {out} {err}");
    }
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 0);
    let (ok, out, _) = cli.run(&["github-app", "credential", "get"], input).await;
    assert!(ok && out.starts_with("username=x-access-token\n"), "{out}");
}

#[tokio::test]
async fn the_credential_helper_ignores_the_opt_out_in_an_agent_session() {
    let cli = Cli::new().await;
    let input = "protocol=https\nhost=github.com\npath=acme/widgets.git\n\n";
    let env = [(THREAD, "thread-1"), ("INSPAN_GITHUB_APP", "off")];
    let (ok, out, err) = cli.run_env(&["github-app", "credential", "get"], input, &env).await;
    assert!(ok, "{err}");
    assert!(out.starts_with("username=x-access-token\n"), "{out}");
    assert!(out.contains(&format!("password={}", Fake::token(1))), "{out}");
    assert_eq!(err.trim_end(), github_app::IGNORED_OPT_OUT);
}

#[tokio::test]
async fn an_owner_without_an_installation_stops_git_from_a_cached_miss() {
    let cli = Cli::new().await;
    let input = "protocol=https\nhost=github.com\npath=stranger/w.git\n\n";
    let (ok, out, err) = cli.run(&["github-app", "credential", "get"], input).await;
    assert!(ok && out == QUIT, "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("no installation on stranger") && err.contains(STOPS), "{err}");
    assert!(err.contains("wf.exception") && err.contains("githubPush"), "{err}");
    let (ok, out, err) = cli.run(&["github-app", "credential", "get"], input).await;
    assert!(ok && out == QUIT, "{out}");
    assert!(err.contains("no installation on stranger, as a lookup") && err.contains(STOPS), "{err}");
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 2, "the miss is cached");
    cli.s.fake.orgs.lock().unwrap().insert("stranger".into(), 44);
    let (ok, printed, err) = cli.run(&["github-app", "token", "--owner", "stranger"], "").await;
    assert!(ok, "the token command looks again: {err}");
    let (_, out, _) = cli.run(&["github-app", "credential", "get"], input).await;
    assert!(out.contains(&format!("password={}", printed.trim())), "{out}");
}

#[test]
fn a_miss_expires_after_its_ttl() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let s = Setup::new().await;
        assert!(s.app().token("stranger", now()).await.unwrap().is_none());
        assert!(s.app().known_missing("Stranger", now()));
        let later = now().checked_add(github_app::MISS_TTL).unwrap();
        assert!(!s.app().known_missing("stranger", later));
        assert!(!s.app().known_missing("acme", now()));
    });
}

#[tokio::test]
async fn an_unset_github_app_warns_in_an_agent_session() {
    let s = Setup::new().await;
    let missing = s.dir.path().join("none.json");
    let (ok, out, err) = run_with(
        &missing,
        s.dir.path(),
        &["github-app", "credential", "get"],
        "protocol=https\nhost=github.com\npath=acme/w.git\n\n",
    )
    .await;
    assert!(ok && out == QUIT, "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("githubApp is not set"), "{err}");
}

struct GhLink {
    _dir: tempfile::TempDir,
    link: PathBuf,
    path: std::ffi::OsString,
    repo: PathBuf,
}

impl GhLink {
    fn new() -> GhLink {
        let dir = tempfile::tempdir().unwrap();
        let links = dir.path().join("links");
        let real = dir.path().join("real");
        std::fs::create_dir_all(&links).unwrap();
        std::fs::create_dir_all(&real).unwrap();
        let link = links.join("gh");
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_inspan"), &link).unwrap();
        let fake = real.join("gh");
        let script = format!(
            concat!(
                "#!/bin/sh\n",
                "dir=\"${{GH_CONFIG_DIR:-/nonexistent}}\"\n",
                "case \"$1 $2\" in\n",
                "\"reference \") [ -n \"$GH_FAKE_BROKEN\" ] && exit 1; cat '{}' \"$dir/reference.md\" 2>/dev/null; exit 0;;\n",
                "\"alias list\") [ -n \"$GH_FAKE_NO_ALIASES\" ] && exit 1; cat \"$dir/aliases.yml\" 2>/dev/null; exit 0;;\n",
                "\"--version \") echo \"gh version ${{GH_FAKE_VERSION:-2.106.1}} (2026-12-04)\"; exit 0;;\n",
                "esac\n",
                "echo \"token=${{GH_TOKEN:-none}} args=$*\"\n",
            ),
            GH_REFERENCE
        );
        std::fs::write(&fake, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut paths = vec![links, real];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let path = std::env::join_paths(paths).unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| {
            assert!(std::process::Command::new("git").args(args).current_dir(&repo).status().unwrap().success())
        };
        git(&["init", "-q"]);
        git(&["remote", "add", "origin", "https://github.com/acme/widgets.git"]);
        GhLink { _dir: dir, link, path, repo }
    }

    async fn run(&self, cli: &Cli, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
        let mut cmd = command(&self.link, &cli.config, cli.s.dir.path());
        cmd.args(args).env("PATH", &self.path).current_dir(&self.repo).envs(env.iter().copied());
        finish(cmd, "").await
    }
}

#[tokio::test]
async fn the_gh_link_hands_agent_sessions_the_app_token() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let (ok, out, err) = gh.run(&cli, &["api", "rate_limit"], &[(THREAD, "thread-1")]).await;
    assert!(ok, "{err}");
    assert_eq!(out, format!("token={} args=api rate_limit\n", Fake::token(1)));
    assert!(err.is_empty(), "{err}");
    let (_, out, _) = gh.run(&cli, &["pr", "list", "-R", "solo/tool"], &[(THREAD, "thread-1")]).await;
    assert_eq!(out, format!("token={} args=pr list -R solo/tool\n", Fake::token(2)));
    let (_, out, _) = gh.run(&cli, &["api", "repos/acme/gadgets"], &[(THREAD, "thread-1")]).await;
    assert_eq!(out, format!("token={} args=api repos/acme/gadgets\n", Fake::token(1)));
    assert_eq!(cli.s.fake.repo_lookups.load(Ordering::SeqCst), 0, "an all-repositories installation needs no lookup");
}

#[tokio::test]
async fn the_gh_link_ignores_the_opt_out_in_an_agent_session() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1"), ("INSPAN_GITHUB_APP", "off")];
    let (ok, out, err) = gh.run(&cli, &["pr", "create", "--title", "t", "--body", "b"], &env).await;
    assert!(ok, "{err}");
    assert_eq!(out, format!("token={} args=pr create --title t --body b\n", Fake::token(1)));
    assert_eq!(err.trim_end(), github_app::IGNORED_OPT_OUT);
    let (ok, out, err) = gh.run(&cli, &["auth", "token"], &env).await;
    assert!(!ok && out.is_empty() && err.contains(REFUSES), "the opt-out lifts no refusal: {out} {err}");
}

#[tokio::test]
async fn a_read_only_token_keeps_its_own_cache_entry() {
    let cli = Cli::new().await;
    let read = json!({"permissions": {"actions": "read", "checks": "read", "contents": "read", "issues": "read",
        "metadata": "read", "pull_requests": "read", "statuses": "read"}});
    for _ in 0..2 {
        let (ok, out, err) = cli.run(&["github-app", "token", "--owner", "acme", "--read-only"], "").await;
        assert!(ok, "{err}");
        assert_eq!(out, format!("{}\n", Fake::token(1)), "the read-only token is reused from the cache");
    }
    let (ok, out, _) = cli.run(&["github-app", "token", "--owner", "acme"], "").await;
    assert!(ok);
    assert_eq!(out, format!("{}\n", Fake::token(2)), "a full token never comes from the read-only entry");
    assert_eq!(cli.s.fake.mint_bodies.lock().unwrap().clone(), vec![read, Value::Null]);

    let fake = Fake::new();
    *fake.granted.lock().unwrap() = Some(json!({"contents": "write", "metadata": "read", "pull_requests": "read"}));
    let narrow = Cli::with(Setup::with(fake).await);
    let (ok, _, err) = narrow.run(&["github-app", "token", "--owner", "acme", "--read-only"], "").await;
    assert!(ok, "{err}");
    let asked = json!({"permissions": {"contents": "read", "metadata": "read", "pull_requests": "read"}});
    assert_eq!(narrow.s.fake.mint_bodies.lock().unwrap().clone(), vec![asked], "only what the installation grants");
}

#[tokio::test]
async fn the_gh_link_passes_through_outside_agent_sessions() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    for env in [vec![], vec![("INSPAN_GITHUB_APP", "off")], vec![(THREAD, "thread-1"), ("GH_HOST", "ghe.example.com")]]
    {
        let (ok, out, err) = gh.run(&cli, &["issue", "view", "1"], &env).await;
        assert!(ok, "{env:?}: {err}");
        assert_eq!(out, "token=none args=issue view 1\n", "{env:?}");
        assert!(err.is_empty(), "{env:?}: {err}");
    }
    let (_, out, _) = gh.run(&cli, &["api", "user"], &[(THREAD, "thread-1"), ("GH_TOKEN", "mine")]).await;
    assert_eq!(out, "token=mine args=api user\n");
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_failed_mint_stops_the_gh_link_without_leaking() {
    let leak = "ghs_ShouldNeverBeShown";
    let fake = Fake::new();
    *fake.fail_mint.lock().unwrap() = Some((500, json!({"message": format!("boom {leak}\nsecond\rthird")})));
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    for command in [&["pr", "create", "--title", "t", "--body", "b"][..], &["api", "rate_limit"]] {
        let (ok, out, err) = gh.run(&cli, command, &env).await;
        assert!(!ok && out.is_empty(), "{command:?} never runs on the user's login: {out}");
        assert_eq!(err.lines().count(), 1, "a message with a line break still prints one line: {err}");
        assert!(!err.contains('\r'), "nor a carriage return: {err:?}");
        assert!(err.contains("500") && err.contains(GH_STOPS) && !err.contains(leak), "{err}");
    }
}

#[tokio::test]
async fn the_gh_link_stops_when_the_config_or_the_key_cannot_be_read() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let command = ["pr", "create", "--title", "t", "--body", "b"];
    std::fs::remove_file(cli.s.dir.path().join("app.pem")).unwrap();
    let (ok, out, err) = gh.run(&cli, &command, &env).await;
    assert!(!ok && out.is_empty(), "an unreadable key: {out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("app.pem") && err.contains(GH_STOPS), "{err}");
    std::fs::write(&cli.config, "not json").unwrap();
    let (ok, out, err) = gh.run(&cli, &command, &env).await;
    assert!(!ok && out.is_empty(), "an unreadable config: {out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("is not valid JSON") && err.contains(GH_STOPS), "{err}");
}

#[tokio::test]
async fn the_gh_link_stops_when_github_cannot_say_whether_the_installation_reaches_the_repository() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    *fake.repo_answer.lock().unwrap() = Some((502, json!({"message": "Bad Gateway"})));
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let (ok, out, err) = gh.run(&cli, &["pr", "create", "--title", "t", "--body", "b"], &env).await;
    assert!(!ok && out.is_empty(), "a failed lookup: {out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("502") && err.contains(GH_STOPS), "{err}");
    *cli.s.fake.repo_answer.lock().unwrap() = Some((200, json!({})));
    let (ok, out, err) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(!ok && out.is_empty(), "an answer with no installation id: {out}");
    assert!(err.contains("had no installation id") && err.contains(GH_STOPS), "{err}");
    let (ok, out, err) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(ok, "neither answer was cached as a miss: {err}");
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)));
}

#[tokio::test]
async fn an_owner_without_an_installation_stops_the_gh_link_from_a_cached_miss() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let command = ["pr", "create", "-R", "stranger/x", "--title", "t", "--body", "b"];
    let (ok, out, err) = gh.run(&cli, &command, &env).await;
    assert!(!ok && out.is_empty(), "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("no installation on stranger") && err.contains(GH_STOPS), "{err}");
    let (ok, out, err) = gh.run(&cli, &["api", "repos/stranger/x"], &env).await;
    assert!(!ok && out.is_empty(), "{out}");
    assert_eq!(err.lines().count(), 1, "the cached miss says why too: {err}");
    assert!(err.contains("no installation on stranger, as a lookup") && err.contains(GH_STOPS), "{err}");
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 2, "the miss is cached");
}

#[tokio::test]
async fn the_gh_link_stops_when_github_app_is_unset() {
    let cli = Cli::new().await;
    std::fs::write(&cli.config, "{}").unwrap();
    let gh = GhLink::new();
    let (ok, out, err) = gh.run(&cli, &["pr", "create", "--title", "t", "--body", "b"], &[(THREAD, "thread-1")]).await;
    assert!(!ok && out.is_empty(), "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("githubApp is not set") && err.contains(GH_STOPS), "{err}");
    let (ok, out, _) = gh.run(&cli, &["pr", "create", "--title", "t", "--body", "b"], &[]).await;
    assert!(ok && out == "token=none args=pr create --title t --body b\n", "your own shell is unchanged: {out}");
}

#[test]
fn gh_arguments_name_the_owner() {
    use inspan::agent_github::{Target, args_owner};
    let repo = |o: &str, n: &str| Target::repo(o, Some(n));
    let args = |a: &[&str]| gh_view(a).unwrap_or_else(|| panic!("the link reads {a:?}"));
    let raw = |a: &[&str]| words(a);
    assert_eq!(args_owner(&args(&["pr", "view", "-R", "acme/w"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["pr", "view", "--repo=acme/w"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["pr", "view", "-Racme/w"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["pr", "view", "--repo", "github.com/acme/w"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["pr", "view", "-R", "ghe.example.com/acme/w"]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["issue", "list"]), Some("solo/tool")), repo("solo", "tool"));
    assert_eq!(args_owner(&args(&["api", "-X", "GET", "/repos/acme/w/pulls"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["api", "repos/{owner}/{repo}/pulls"]), None), Target::Unknown);
    assert_eq!(args_owner(&args(&["api", "rate_limit"]), None), Target::Unknown);
    assert_eq!(args_owner(&args(&["pr", "view", "https://github.com/solo/tool/pull/3"]), None), repo("solo", "tool"));
    assert_eq!(
        args_owner(&args(&["issue", "view", "https://github.com/solo/tool/issues/3"]), None),
        repo("solo", "tool")
    );
    assert_eq!(
        args_owner(&args(&["pr", "create", "--body", "see https://github.com/solo/tool"]), None),
        Target::Unknown
    );
    let none = Target::Unknown;
    assert_eq!(args_owner(&args(&["pr", "create", "--body", "https://github.com/solo/tool/issues/1"]), None), none);
    let fragment = "https://github.com/solo/tool/pull/3#issuecomment-9";
    assert_eq!(args_owner(&args(&["pr", "view", fragment]), None), repo("solo", "tool"));
    assert_eq!(
        args_owner(&args(&["issue", "view", "https://github.com/solo/tool/issues/3?x=1"]), None),
        repo("solo", "tool")
    );
    use inspan::agent_github::url_conflict;
    assert!(url_conflict(&args(&["pr", "view", "--comments", "https://github.com/solo/tool/pull/3"]), "acme"));
    assert!(url_conflict(&args(&["pr", "view", "--comments", fragment]), "acme"));
    assert!(!url_conflict(&args(&["pr", "view", "--comments", "https://github.com/ACME/w/pull/3"]), "acme"));
    assert!(!url_conflict(&args(&["pr", "list"]), "acme"));
    use inspan::agent_github::repo_spec_owner;
    assert_eq!(repo_spec_owner("git@github.com:acme/w.git"), repo("acme", "w"));
    assert_eq!(repo_spec_owner("https://x-access-token@github.com/acme/w.git"), repo("acme", "w"));
    assert_eq!(repo_spec_owner("ssh://git@github.com/acme/w.git"), repo("acme", "w"));
    assert_eq!(repo_spec_owner("https://gitlab.example.com/acme/w.git"), Target::Elsewhere);
    for url in [
        "ssh://git@github.com:22/acme/w.git",
        "https://github.com:443/acme/w",
        "https://WWW.GitHub.com/acme/w",
        "git://github.com/acme/w.git",
        "ssh://git@ssh.github.com:443/acme/w.git",
    ] {
        assert_eq!(repo_spec_owner(url), repo("acme", "w"), "{url}");
    }
    assert_eq!(repo_spec_owner("https://github.com.example.com/acme/w"), Target::Elsewhere);
    for url in ["https://api.github.com/acme/w", "https://ssh.github.com/acme/w", "git://gist.github.com/acme/w"] {
        assert_eq!(repo_spec_owner(url), Target::Elsewhere, "{url}");
    }
    assert_eq!(args_owner(&args(&["pr", "view", "https://api.github.com/acme/x/pull/3"]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["pr", "view", "https://user@github.com/acme/x/pull/3"]), None), repo("acme", "x"));
    assert_eq!(repo_spec_owner("deploy@github.com:acme/w.git"), repo("acme", "w"));
    assert_eq!(repo_spec_owner("github.com:acme/w"), repo("acme", "w"));
    for spec in ["https://gitserver/widgets", "ssh://git@gitserver/widgets.git", "gitserver:widgets"] {
        assert_eq!(repo_spec_owner(spec), Target::Elsewhere, "{spec}");
    }
    assert_eq!(repo_spec_owner("https://github.com/widgets"), Target::Unknown);
    assert_eq!(
        args_owner(&args(&["issue", "list", "--author", "-R=acme/widgets"]), Some("solo/tool")),
        repo("solo", "tool"),
        "gh's table sizes --author, so its value is no -R"
    );
    for unread in [
        &["pr", "view", "--unknown", "https://github.com/acme/x/pull/3"][..],
        &["repo", "view", "--unknown", "acme/x"],
        &["repo", "view", "acme/x", "--weird", "feat/y"],
        &["pr", "list", "--watch"],
        &["pr", "list", "-L"],
        &["pr", "view", "---x"],
        &["pr", "view", "--=x"],
        &["pr", "view", "-é"],
    ] {
        assert_eq!(gh_view(unread), None, "an option gh's table does not hold keeps your login: {unread:?}");
    }
    assert_eq!(
        args_owner(&args(&["pr", "view", "--web", "https://github.com/acme/x/pull/3"]), None),
        repo("acme", "x")
    );
    assert_eq!(args_owner(&args(&["pr", "list", "--author", "x", "-R", "acme/w"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["api", "repos/acme"]), None), Target::repo("acme", None));
    assert_eq!(args_owner(&args(&["api", "repos/acme/w?per_page=1"]), None), repo("acme", "w"));
    assert_eq!(repo_spec_owner("acme/w.git"), Target::Repo { owner: "acme".into(), name: Some("w".into()) });
    assert_eq!(args_owner(&args(&["repo", "view", "acme/x", "--json", "name"]), Some("solo/tool")), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["repo", "clone", "https://github.com/acme/x.git"]), None), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["repo", "view", "--json", "name"]), Some("solo/tool")), Target::Unknown);
    assert_eq!(args_owner(&args(&["api", "repos/{owner}/{repo}"]), Some("solo/tool")), repo("solo", "tool"));
    assert_eq!(args_owner(&args(&["pr", "list", "--repo="]), Some("solo/tool")), repo("solo", "tool"));
    assert_eq!(args_owner(&args(&["pr", "list", "--repo="]), None), Target::Unknown);
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "https://github.com/acme/w%69dgets"]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["pr", "list"]), Some("acme")), Target::Elsewhere);
    assert_eq!(
        args_owner(&args(&["pr", "unlock", "https://github.com/acme/w/issues/3", "-R", "solo/tool"]), None),
        repo("acme", "w")
    );
    assert_eq!(gh_view(&["repo", "view", "-R", "acme/w"]), None, "gh repo view has no -R");
    assert_eq!(gh_view(&["api", "-R", "acme/w", "rate_limit"]), None, "gh api has no -R");
    let legacy = std::fs::read_to_string(GH_REFERENCE).unwrap().replace("[=true|false]", "");
    let legacy = inspan::agent_github::gh_reference(&legacy).expect("the older format parses");
    let older = |a: &[&str]| inspan::agent_github::gh_args(&words(a), &legacy, &[]).map(|g| g.view);
    assert_eq!(
        older(&["pr", "view", "3", "-R", "acme/w", "--comments"]),
        Some(words(&["pr", "view", "--repo=acme/w", "--comments=true", "3"])),
        "gh before [=true|false] prints a bool as a bare line"
    );
    assert!(older(&["api", "repos/acme/w", "--paginate"]).is_some());
    let bare = gh_commands("## gh zz [flags]\n\nTest\n\n      --plain   A bare line\n\n");
    assert_eq!(
        inspan::agent_github::gh_args(&words(&["zz", "--plain", "x"]), &bare, &[]),
        None,
        "a bare line stays unsized"
    );
    assert_eq!(
        args_owner(&args(&["pr", "view", "https://github.com/acme/w.git/pull/3", "-R", "acme/w"]), None),
        Target::Elsewhere
    );
    let conflict = |a: &[&str]| inspan::agent_github::url_conflict(&args(a), "acme");
    let named = |a: &[&str]| inspan::agent_github::named_repos(&args(a), "acme", Some("w"));
    assert!(conflict(&["issue", "develop", "3", "--branch-repo", "solo/tool", "-R", "acme/w"]));
    assert!(conflict(&["issue", "develop", "3", "--branch-repo", "w", "-R", "acme/w"]));
    assert_eq!(named(&["issue", "develop", "3", "--branch-repo", "acme/x", "-R", "acme/w"]), ["w", "x"]);
    assert!(conflict(&["issue", "edit", "3", "--parent", "https://github.com/solo/tool/issues/4"]));
    assert!(conflict(&["issue", "create", "--blocked-by", "1,https://github.com/solo/tool/issues/4"]));
    assert!(conflict(&["issue", "edit", "3", "--add-sub-issue", "\"https://github.com/acme/w/issues/4\""]));
    assert_eq!(named(&["issue", "edit", "3", "--remove-blocking", "2,https://github.com/acme/x/issues/4"]), ["w", "x"]);
    assert!(!conflict(&["issue", "edit", "3", "--add-blocked-by", "1,#2"]));
    assert!(conflict(&["issue", "edit", "3", "--add-blocked-by", "1,https://github.com/acme/x/issues/4\n"]));
    assert!(!conflict(&["issue", "develop", "3", "--branch-repo", "solo/tool", "--branch-repo", ""]));
    assert!(conflict(&["issue", "develop", "3", "--branch-repo", "https://ssh.github.com/acme/x"]));
    assert!(conflict(&["issue", "develop", "3", "--branch-repo", "git@ssh.github.com:acme/x"]));
    let scp = "git@github.com:solo/x?q=https://github.com/acme/y";
    assert_eq!(args_owner(&args(&["pr", "list", "-R", scp]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "github.com/acme/w"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "HTTPS://github.com/acme/w/"]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "https://github.com/acme/w/"]), None), repo("acme", "w"));
    for rejected in ["github.com/acme/w/", "https://github.com/acme//w", "acme/w/", "/acme/w", "a/b/c/d"] {
        assert_eq!(args_owner(&args(&["pr", "list", "-R", rejected]), None), Target::Elsewhere, "{rejected}");
    }
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "ssh://git@github.com/acme/w"]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["pr", "list"]), Some("acme/ssh.github.com")), repo("acme", "ssh.github.com"));
    assert!(conflict(&["issue", "develop", "3", "--branch-repo", "acme/x.git"]));
    assert_eq!(named(&["issue", "develop", "3", "--branch-repo", "https://github.com/acme/x.git"]), ["w", "x"]);
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "acme/w.git"]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "https://github.com/acme/w.git"]), None), repo("acme", "w"));
    assert_eq!(args_owner(&args(&["repo", "list", "acme/x"]), None), Target::Unknown);
    assert_eq!(args_owner(&args(&["api", "repos/acme/gadgets"]), Some("acme/widgets")), repo("acme", "gadgets"));
    assert_eq!(args_owner(&args(&["api", "repos/{owner}/{repo}"]), Some("acme/widgets")), repo("acme", "widgets"));
    assert_eq!(args_owner(&args(&["repo", "view", "--json=name", "acme/x"]), None), repo("acme", "x"));
    for (command, url) in [
        ("pr", "HTTPS://GITHUB.COM/acme/x/pull/3"),
        ("pr", "http://github.com/acme/x/pull/3"),
        ("issue", "https://www.github.com/acme/x/issues/3"),
        ("issue", "https://github.com/acme/x/pull/3"),
    ] {
        assert_eq!(args_owner(&args(&[command, "view", url]), Some("solo/tool")), repo("acme", "x"), "{url}");
        assert_eq!(args_owner(&args(&[command, "view", url, "-R", "solo/tool"]), None), repo("acme", "x"), "{url}");
        assert_eq!(args_owner(&args(&[command, "view", url]), None), repo("acme", "x"), "{url}");
    }
    assert_eq!(args_owner(&args(&["pr", "view", "http://github.com/acme/x/issues/3"]), None), Target::Unknown);
    assert_eq!(args_owner(&args(&["run", "view", "https://github.com/acme/x/pull/3"]), None), Target::Unknown);
    assert!(url_conflict(&args(&["pr", "view", "https://github.com/solo/tool/issues/3"]), "acme"));
    assert_eq!(args_owner(&args(&["pr", "list", "--search", "-R=acme/x"]), None), Target::Unknown);
    assert_eq!(args_owner(&args(&["pr", "list", "-S", "-Racme/x", "-R", "acme/w"]), None), repo("acme", "w"));
    let beside = args(&["pr", "view", "-R", "acme/w", "HTTPS://GitHub.com/solo/tool/pull/3"]);
    assert_eq!(args_owner(&beside, None), repo("solo", "tool"), "the URL beats -R, as in gh");
    assert!(!url_conflict(&beside, "solo"));
    assert_eq!(args_owner(&args(&["pr", "list", "-R=acme/x"]), Some("solo/tool")), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "acme/w", "-R", "acme/x"]), None), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["pr", "list", "--repo=acme/w", "-Racme/x"]), None), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["pr", "list", "-R", "not a repo"]), None), Target::Elsewhere);
    assert_eq!(args_owner(&args(&["repo", "view", "-b", "feat/x"]), None), Target::Unknown);
    assert_eq!(args_owner(&args(&["repo", "view", "--web=false", "acme/x"]), None), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["repo", "view", "--web", "acme/x"]), None), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["repo", "view", "--", "acme/x"]), None), repo("acme", "x"));
    assert_eq!(args_owner(&args(&["repo", "clone", "acme/x", "--", "--depth", "a/b"]), None), repo("acme", "x"));
    use inspan::agent_github::with_api_name;
    let resolve = |a: &[&str], gh_repo: &str| {
        let a = args(a);
        with_api_name(args_owner(&a, Some(gh_repo)), &a)
    };
    assert_eq!(resolve(&["api", "repos/{owner}/gadgets/pulls"], "acme/widgets"), repo("acme", "gadgets"));
    assert_eq!(resolve(&["api", "repos/acme/{repo}/issues"], "acme/gadgets"), repo("acme", "gadgets"));
    assert_eq!(resolve(&["api", "repos/acme/{repo}/issues"], "solo/tool"), repo("acme", "tool"));
    assert_eq!(resolve(&["api", "repos/{owner}/{repo}"], "acme/widgets"), repo("acme", "widgets"));
    assert_eq!(resolve(&["api", "repos/acme/{repo}-docs"], "acme/widgets"), repo("acme", "widgets-docs"));
    assert_eq!(resolve(&["api", "{owner}/acme/gadgets"], "repos/widgets"), repo("acme", "gadgets"));
    assert_eq!(resolve(&["api", "orgs/{owner}/teams"], "acme/widgets"), repo("acme", "widgets"));
    let absolute = ["api", "https://api.github.com/repos/{owner}/gadgets/issues"];
    assert_eq!(resolve(&absolute, "acme/widgets"), repo("acme", "gadgets"));
    assert_eq!(resolve(&["api", "HTTPS://API.GitHub.com/repos/acme/gadgets"], "acme/widgets"), repo("acme", "gadgets"));
    assert_eq!(resolve(&["api", "https://example.invalid/repos/acme/widgets"], "acme/widgets"), Target::Elsewhere);
    let extra = args(&["api", "repos/acme/widgets", "--input", "https://api.github.com/repos/acme/gadgets"]);
    assert_eq!(named_repos(&extra, "acme", Some("widgets")), vec!["widgets".to_string(), "gadgets".to_string()]);
    assert_eq!(resolve(&["api", "repos/{owner}/{nope}"], "acme/widgets"), Target::Elsewhere);
    let bare = args(&["api", "repos/{owner}/x"]);
    assert_eq!(with_api_name(args_owner(&bare, None), &bare), Target::Elsewhere, "no base to fill it from");
    assert_eq!(resolve(&["api", "-H", "Accept: x", "repos/acme/gadgets"], "acme/widgets"), repo("acme", "gadgets"));
    assert_eq!(
        resolve(&["api", "--header", "Accept: x", "repos/acme/gadgets"], "acme/widgets"),
        repo("acme", "gadgets")
    );
    use inspan::agent_github::host_elsewhere;
    assert!(host_elsewhere(&args(&["api", "--hostname", "ghe.example.com", "repos/acme/w"])));
    assert!(host_elsewhere(&args(&["api", "--hostname=ghe.example.com", "user"])));
    assert!(!host_elsewhere(&args(&["api", "--hostname", "GitHub.com", "user"])));
    assert!(!host_elsewhere(&args(&["api", "user"])));
    assert!(
        host_elsewhere(&raw(&["pr", "create", "--body", "--hostname=example.invalid"])),
        "before it reads the command, the link keeps your login for any --hostname"
    );
    assert!(host_elsewhere(&raw(&["api", "--hostname"])));
    use inspan::agent_github::own_login_command;
    assert!(own_login_command(&args(&["auth", "token", "-h", "sample.ghe.com"])));
    assert!(own_login_command(&raw(&["pv", "https://github.com/acme/x/pull/3"])));
    assert!(own_login_command(&raw(&["co", "12"])));
    assert!(!own_login_command(&args(&["pr", "checkout", "12"])));
    assert!(!own_login_command(&raw(&["--version"])));
    assert!(own_login_command(&raw(&["extension", "exec", "dash"])));
    assert!(own_login_command(&raw(&["copilot", "explain", "ls"])));
    for command in [
        &["browse"][..],
        &["ssh-key", "list"],
        &["gpg-key", "list"],
        &["gist", "create", "f"],
        &["skill", "install", "acme/x", "s"],
        &["search", "repos", "x"],
        &["status"],
        &["repo", "create", "x"],
        &["repo", "fork", "acme/x"],
        &["repo", "list"],
    ] {
        assert!(own_login_command(&args(command)), "{command:?}");
    }
    for command in [&["repo", "view", "acme/x"][..], &["pr", "merge", "3"], &["issue", "list"], &["api", "graphql"]] {
        assert!(!own_login_command(&args(command)), "{command:?}");
    }
    for command in [
        &["discussion", "view", "https://github.com/solo/tool/discussions/3"][..],
        &["label", "clone", "solo/tool"],
        &["label", "clone", "solo/tool", "-R", "acme/w"],
        &["pr", "view", "--web", "3"],
        &["pr", "view", "--web=true", "3"],
        &["issue", "list", "-w"],
        &["repo", "view", "-w", "acme/x"],
        &["run", "view", "-w", "1"],
        &["pr", "view", "-cw", "3"],
        &["pr", "create", "-f", "--web"],
        &["pr", "create", "-t", "--", "-w"],
        &["pr", "create", "--title", "--", "-w"],
        &["pr", "view", "--web=false", "3"],
    ] {
        assert!(own_login_command(&args(command)), "{command:?}");
    }
    for command in [
        &["label", "list"][..],
        &["label", "create", "bug"],
        &["pr", "create", "--title", "-w"],
        &["pr", "create", "-t", "-w"],
        &["pr", "checks", "--watch"],
        &["pr", "list", "-Racme/widgets"],
        &["run", "list", "-w", "ci.yml"],
        &["pr", "view", "3", "--", "--web"],
        &["repo", "clone", "acme/widgets", "--", "--template", "-w"],
    ] {
        assert!(!own_login_command(&args(command)), "{command:?}");
    }
    assert!(own_login_command(&args(&["auth", "status", "-t", "--hostname", "sample.ghe.com"])));
    assert!(own_login_command(&raw(&["config", "get", "-h", "sample.ghe.com", "git_protocol"])));
    assert!(!own_login_command(&args(&["pr", "list"])));
    assert!(host_elsewhere(&args(&["auth", "status", "--hostname", "acme.ghe.com"])));
    let duplicate = args(&["issue", "close", "3", "--duplicate-of", "https://github.com/solo/tool/issues/1"]);
    assert!(url_conflict(&duplicate, "acme"), "gh reads the issue --duplicate-of names");
    let artifact = args(&["issue", "artifact", "create", "3", "https://github.com/solo/tool/issues/9"]);
    assert_eq!(
        args_owner(&artifact, Some("acme/widgets")),
        repo("acme", "widgets"),
        "only the selector names the repo"
    );
    assert!(url_conflict(&artifact, "acme"), "another issue URL still has to share the owner");
    let edits = args(&["issue", "edit", "3", "https://github.com/solo/tool/issues/4", "-R", "acme/w"]);
    assert_eq!(args_owner(&edits, None), repo("solo", "tool"), "gh issue edit takes the first URL's repository");
    use inspan::agent_github::named_repos;
    let both = args(&["pr", "diff", "-R", "acme/w", "https://github.com/ACME/x/pull/3"]);
    assert_eq!(named_repos(&both, "acme", Some("w")), vec!["w".to_string(), "x".to_string()]);
    assert_eq!(named_repos(&args(&["pr", "list"]), "acme", None), Vec::<String>::new());
    let transfer = args(&["issue", "transfer", "1", "acme/gadgets", "-R", "acme/widgets"]);
    assert_eq!(named_repos(&transfer, "acme", Some("widgets")), vec!["widgets".to_string(), "gadgets".to_string()]);
    assert!(url_conflict(&args(&["issue", "transfer", "1", "solo/tool"]), "acme"));
    let body = args(&["issue", "create", "--body", "https://github.com/acme/gadgets/issues/1"]);
    assert_eq!(named_repos(&body, "acme", Some("widgets")), vec!["widgets".to_string()]);
    assert!(!url_conflict(&args(&["issue", "create", "-b", "https://github.com/solo/tool/issues/1"]), "acme"));
    for edit in [
        args(&["repo", "edit", "--default-branch", "acme/widgets", "acme/gadgets"]),
        args(&["repo", "edit", "acme/gadgets", "--default-branch", "acme/widgets"]),
        args(&["repo", "edit", "--template", "acme/gadgets"]),
    ] {
        let target = args_owner(&edit, Some("acme/widgets"));
        let Target::Repo { owner, name } = target else { panic!("{edit:?}") };
        let mut names = named_repos(&edit, &owner, name.as_deref());
        names.sort();
        assert!(names.contains(&"gadgets".to_string()), "{edit:?}: {names:?}");
    }
    assert!(!url_conflict(&args(&["repo", "view", "acme/x", "-b", "feat/y"]), "acme"));
    for sync in [
        args(&["repo", "sync", "acme/widgets", "--source", "acme/gadgets"]),
        args(&["repo", "sync", "acme/widgets", "--source=acme/gadgets"]),
        args(&["repo", "sync", "acme/widgets", "-s", "acme/gadgets"]),
        args(&["repo", "sync", "acme/widgets", "-sacme/gadgets"]),
        args(&["repo", "sync", "acme/widgets", "-s=acme/gadgets"]),
    ] {
        let mut names = named_repos(&sync, "acme", Some("widgets"));
        names.sort();
        assert_eq!(names, vec!["gadgets".to_string(), "widgets".to_string()], "{sync:?}");
    }
    let homepage =
        args(&["repo", "edit", "acme/widgets", "--homepage", "https://docs.example.invalid/products/widgets"]);
    assert!(!url_conflict(&homepage, "acme"));
    assert_eq!(named_repos(&homepage, "acme", Some("widgets")), vec!["widgets".to_string()]);
    let input = args(&["api", "--input", "repos/acme/widgets", "--method", "GET", "repos/{owner}/gadgets"]);
    let target = with_api_name(args_owner(&input, Some("acme/widgets")), &input);
    assert_eq!(target, repo("acme", "gadgets"));
    let mut names = named_repos(&input, "acme", Some("gadgets"));
    names.sort();
    assert_eq!(names, vec!["gadgets".to_string(), "widgets".to_string()]);
    let two = args(&["api", "repos/acme/widgets", "-f", "x=1", "repos/acme/gadgets"]);
    assert_eq!(named_repos(&two, "acme", Some("widgets")), vec!["widgets".to_string(), "gadgets".to_string()]);
}

#[test]
fn the_helper_goes_first_after_the_last_reset() {
    use inspan::agent_github::{helper_value, wired_helpers};
    let ours = helper_value(Path::new("/opt/bin/inspan"));
    assert_eq!(ours, "!/opt/bin/inspan github-app credential");
    assert_eq!(helper_value(Path::new("/a b/inspan")), "!'/a b/inspan' github-app credential");
    let gh = "!/usr/bin/gh auth git-credential".to_string();
    let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(wired_helpers(&list(&["", &gh]), &ours).unwrap(), list(&["", &ours, &gh]));
    assert_eq!(wired_helpers(&list(&["store", "", &gh]), &ours).unwrap(), list(&["store", "", &ours, &gh]));
    assert_eq!(
        wired_helpers(&list(&["", "!/old/inspan github-app credential", &gh]), &ours).unwrap(),
        list(&["", &ours, &gh])
    );
    let no_reset = wired_helpers(&list(&[&gh]), &ours).unwrap_err();
    assert!(no_reset.contains("gh auth setup-git"), "{no_reset}");
    assert!(wired_helpers(&[], &ours).is_err());
    let storing = wired_helpers(&list(&["", &gh, "osxkeychain"]), &ours).unwrap_err();
    assert!(storing.contains("osxkeychain"), "{storing}");
}

#[test]
fn batched_graphql_variables_name_their_repositories() {
    use inspan::github::{Scope, request_scope};
    let scope = |o: &str, n: &[&str]| Some(Scope { owner: o.into(), names: n.iter().map(|n| n.to_string()).collect() });
    assert_eq!(request_scope(&json!({"owner": "acme", "name": "w"})), scope("acme", &["w"]));
    assert_eq!(request_scope(&json!({"owner": "acme"})), scope("acme", &[]));
    let batch = json!({"o0": "acme", "r0": "w", "o1": "ACME", "r1": "x", "o2": "acme", "r2": "W"});
    assert_eq!(request_scope(&batch), scope("acme", &["w", "x"]));
    assert_eq!(request_scope(&json!({"o0": "acme", "r0": "w", "o1": "acme"})), scope("acme", &[]));
    assert_eq!(request_scope(&json!({"o0": "acme", "o1": "solo"})), None);
    assert_eq!(request_scope(&json!({"labelableId": "I_1", "labelIds": []})), None);
    assert_eq!(request_scope(&json!({"other": "acme"})), None);
}

fn git_global(home: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["config", "--global"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

#[tokio::test]
async fn setup_wires_gh_and_git_and_remove_undoes_it() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gh = "!/usr/bin/gh auth git-credential";
    std::fs::write(
        home.join("gitconfig"),
        format!("[credential \"https://github.com\"]\n\thelper =\n\thelper = {gh}\n"),
    )
    .unwrap();
    let before = std::fs::read_to_string(home.join("gitconfig")).unwrap();
    let bin_arg = bin.to_str().unwrap();
    for _ in 0..2 {
        let (ok, _, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin_arg], "", &[]).await;
        assert!(ok, "{err}");
        let helpers = git_global(home, &["--get-all", "credential.https://github.com.helper"]);
        let ours = inspan::agent_github::helper_value(Path::new(env!("CARGO_BIN_EXE_inspan")));
        assert_eq!(helpers, format!("\n{ours}\n{gh}\n"));
        assert!(std::fs::read_link(bin.join("gh")).is_ok());
        assert_eq!(git_global(home, &["--get", "credential.https://github.com.useHttpPath"]), "true\n");
    }
    let (ok, _, err) = cli.run_env(&["github-app", "setup", "--remove", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok, "{err}");
    assert_eq!(git_global(home, &["--get-all", "credential.https://github.com.helper"]), format!("\n{gh}\n"));
    assert!(std::fs::symlink_metadata(bin.join("gh")).is_err());
    assert_eq!(git_global(home, &["--get-all", "credential.https://github.com.useHttpPath"]), "");
    let after = std::fs::read_to_string(home.join("gitconfig")).unwrap();
    assert_eq!(after.replace(char::is_whitespace, ""), before.replace(char::is_whitespace, ""));
}

#[tokio::test]
async fn setup_leaves_another_gh_alone_and_needs_the_config() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("gh"), "not ours").unwrap();
    let bin_arg = bin.to_str().unwrap();
    let (ok, out, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok, "{err}");
    assert!(out.contains("another program"), "{out}");
    assert!(out.contains("Left git alone"), "{out}");
    assert_eq!(git_global(home, &["--get-all", "credential.https://github.com.helper"]), "");
    assert_eq!(std::fs::read_to_string(bin.join("gh")).unwrap(), "not ours");
    let (ok, _, _) = cli.run_env(&["github-app", "setup", "--remove", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok);
    assert_eq!(std::fs::read_to_string(bin.join("gh")).unwrap(), "not ours");

    let missing = home.join("none.json");
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &missing, home);
    cmd.args(["github-app", "setup", "--if-configured", "--bin-dir", bin_arg]);
    let (ok, out, err) = finish(cmd, "").await;
    assert!(ok && out.is_empty() && err.is_empty(), "{out} {err}");
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &missing, home);
    cmd.args(["github-app", "setup", "--bin-dir", bin_arg]);
    let (ok, _, err) = finish(cmd, "").await;
    assert!(!ok && err.contains("githubApp is not set"), "{err}");
}

#[tokio::test]
async fn setup_warns_when_gh_keeps_a_token_in_hosts_yml() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let bin_arg = bin.to_str().unwrap();
    let default_dir = home.join(".config").join("gh");
    let other_dir = home.join("gh-elsewhere");
    let token = "gho_0123456789plaintextsecret";
    let warns = "holds your gh token in plain text for github.com";
    let keyring = "github.com:\n    git_protocol: https\n    users:\n        me:\n    user: me\n";
    for (dir, env) in [(&default_dir, None), (&other_dir, Some(("GH_CONFIG_DIR", other_dir.to_str().unwrap())))] {
        std::fs::create_dir_all(dir).unwrap();
        let env: Vec<(&str, &str)> = env.into_iter().collect();
        for hosts in [
            format!("github.com:\n    users:\n        me:\n            oauth_token: {token}\n    user: me\n"),
            format!("github.com:\n    oauth_token: {token}\n    user: me\n"),
            format!(
                "github.com:\n    users:\n        me:\n            refreshable_oauth_token:\n                access_token: {token}\n                refresh_token: ghr_x\n    user: me\n"
            ),
        ] {
            std::fs::write(dir.join("hosts.yml"), hosts).unwrap();
            let (ok, out, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin_arg], "", &env).await;
            assert!(ok, "{err}");
            assert!(err.contains(warns) && err.contains(&dir.join("hosts.yml").display().to_string()), "{err}");
            assert!(!err.contains(token) && !out.contains(token), "the warning never prints the token");
            let (ok, _, err) = cli.run_env(&["github-app", "setup", "--remove", "--bin-dir", bin_arg], "", &env).await;
            assert!(ok && !err.contains("plain text"), "{err}");
        }
        std::fs::write(dir.join("hosts.yml"), keyring).unwrap();
        let (ok, _, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin_arg], "", &env).await;
        assert!(ok && !err.contains("plain text"), "a login in the keyring needs no warning: {err}");
    }
    std::fs::remove_file(default_dir.join("hosts.yml")).unwrap();
    let (ok, _, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok && !err.contains("plain text"), "{err}");
}

#[test]
fn gh_names_the_hosts_whose_token_sits_in_hosts_yml() {
    use inspan::agent_github::plaintext_token_hosts;
    let tenant = "acme.ghe.com:\n    users:\n        me:\n    user: me\n";
    assert_eq!(plaintext_token_hosts(""), Some(vec![]));
    assert_eq!(plaintext_token_hosts(tenant), Some(vec![]), "the keyring form names no token");
    assert_eq!(
        plaintext_token_hosts(&format!("github.com:\n    users:\n        me:\n            oauth_token: x\n{tenant}")),
        Some(vec!["github.com".to_string()])
    );
    assert_eq!(
        plaintext_token_hosts("github.com:\n    oauth_token: x\nacme.ghe.com:\n    oauth_token: y\n"),
        Some(vec!["github.com".to_string(), "acme.ghe.com".to_string()])
    );
    assert_eq!(
        plaintext_token_hosts(
            "acme.ghe.com:\n    refreshable_oauth_token:\n        access_token: x\n        refresh_token: y\n"
        ),
        Some(vec!["acme.ghe.com".to_string()]),
        "gh keeps a refreshable credential beside the plain one"
    );
    assert_eq!(plaintext_token_hosts("github.com:\n    oauth_token: \"\"\n"), Some(vec![]), "empty is unset");
    assert_eq!(plaintext_token_hosts("github.com:\n    oauth_token: x\n    oauth_token: y\n"), None);
}

#[tokio::test]
async fn the_credential_helper_reads_the_owner_from_the_checkout_without_a_path() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1").current_dir(&gh.repo);
    let (ok, out, err) = finish(cmd, "protocol=https\nhost=github.com\n\n").await;
    assert!(ok, "{err}");
    assert!(out.starts_with("username=x-access-token\npassword=ghs_"), "{out}");
}

#[test]
fn the_effective_helper_chain_honors_resets_and_scopes() {
    use inspan::agent_github::{effective_helpers, foreign_helper};
    let e = |v: &[(&str, &str)]| v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
    let ours = "!/opt/bin/inspan github-app credential";
    let gh = "!/usr/bin/gh auth git-credential";
    let chain = effective_helpers(&e(&[
        ("credential.helper", "osxkeychain"),
        ("credential.https://github.com.helper", ""),
        ("credential.https://github.com.helper", ours),
        ("credential.https://github.com.helper", gh),
        ("credential.https://gitlab.example.com.helper", "store"),
    ]));
    assert_eq!(chain, vec![ours.to_string(), gh.to_string()]);
    assert_eq!(foreign_helper(&chain), None);
    let local = effective_helpers(&e(&[
        ("credential.https://github.com.helper", ""),
        ("credential.https://github.com.helper", ours),
        ("credential.helper", "store"),
    ]));
    assert_eq!(foreign_helper(&local), Some("store"));
    let scoped = effective_helpers(&e(&[
        ("credential.https://github.com.helper", ""),
        ("credential.https://github.com.helper", ours),
        ("credential.https://github.com/acme/w.helper", "store"),
        ("credential.https://github.com/acme/w.helper", ""),
    ]));
    assert_eq!(foreign_helper(&scoped), Some("store"), "a path-scoped reset does not clear the chain");
    let other = effective_helpers(&e(&[
        ("credential.https://gitlab.example.com/acme/w.helper", "store"),
        ("credential.http://github.com.helper", "store"),
    ]));
    assert!(other.is_empty());
    let user = effective_helpers(&e(&[
        ("credential.https://github.com.helper", "store"),
        ("credential.https://bot@github.com.helper", ""),
        ("credential.https://github.com:443.helper", "cache"),
        ("credential.https://github.com:8443.helper", "other"),
        ("credential.https://github.com:0443.helper", "padded"),
    ]));
    let want: Vec<String> = ["store", "cache", "padded"].iter().map(|s| s.to_string()).collect();
    assert_eq!(user, want, "a user-scoped reset clears nothing, and port 443 in any spelling is github.com");
}

fn local_git(repo: &Path, args: &[&str]) {
    assert!(std::process::Command::new("git").args(args).current_dir(repo).status().unwrap().success());
}

#[tokio::test]
async fn the_credential_helper_refuses_when_another_helper_would_store_the_token() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    local_git(&gh.repo, &["config", "credential.helper", "store"]);
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1").current_dir(&gh.repo);
    let (ok, out, err) = finish(cmd, "protocol=https\nhost=github.com\npath=acme/widgets.git\n\n").await;
    assert!(ok && out == QUIT, "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("\"store\"") && err.contains(STOPS), "{err}");
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_credential_helper_stops_git_in_a_checkout_with_two_owners() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    local_git(&gh.repo, &["remote", "add", "upstream", "https://github.com/solo/tool.git"]);
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1").current_dir(&gh.repo);
    let (ok, out, err) = finish(cmd, "protocol=https\nhost=github.com\n\n").await;
    assert!(ok && out == QUIT && err.contains(NO_OWNER), "{out} {err}");
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 0);
    for local in ["solo/tool", "C:/work/tool", " "] {
        local_git(&gh.repo, &["remote", "set-url", "upstream", local]);
        let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
        cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1").current_dir(&gh.repo);
        let (ok, out, err) = finish(cmd, "protocol=https\nhost=github.com\n\n").await;
        assert!(ok && out == QUIT && err.contains(NO_OWNER), "a local remote {local:?} stops git: {out} {err}");
    }
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 0);
}

const GH_REFERENCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/gh-2.106.1-help-reference.md");

fn alias_node(path: &str, expansion: &str) -> String {
    alias_node_at(path.split(' ').count(), path, expansion)
}

fn alias_node_at(depth: usize, path: &str, expansion: &str) -> String {
    let depth = "#".repeat(depth + 1);
    let kind = if expansion.starts_with('!') { "Shell alias" } else { "Alias" };
    format!("{depth} gh {path}\n\n{kind} for {expansion:?}\n\n")
}

fn gh_commands(nodes: &str) -> Vec<inspan::agent_github::GhCommand> {
    let base = std::fs::read_to_string(GH_REFERENCE).unwrap();
    inspan::agent_github::gh_reference(&format!("{base}{nodes}")).expect("the reference parses")
}

fn gh_config(aliases: &str, nodes: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("aliases.yml"), aliases).unwrap();
    std::fs::write(dir.path().join("reference.md"), nodes).unwrap();
    dir
}

fn words(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn gh_view(a: &[&str]) -> Option<Vec<String>> {
    static COMMANDS: std::sync::OnceLock<Vec<inspan::agent_github::GhCommand>> = std::sync::OnceLock::new();
    let commands = COMMANDS.get_or_init(|| gh_commands(""));
    inspan::agent_github::gh_args(&words(a), commands, &[]).map(|g| g.view)
}

#[test]
fn built_in_aliases_resolve_to_their_commands() {
    use inspan::agent_github::{gh_args, own_login_command};
    let commands = gh_commands("");
    let resolve = |a: &[&str]| gh_args(&words(a), &commands, &[]).map(|g| g.run);
    for (alias, canonical) in [
        (&["agent", "list"][..], &["agent-task", "list"][..]),
        (&["agents", "view", "1"], &["agent-task", "view", "1"]),
        (&["ext", "ls"], &["extension", "list"]),
        (&["extensions", "uninstall", "x"], &["extension", "remove", "x"]),
        (&["cs", "ls"], &["codespace", "list"]),
        (&["pr", "co", "3"], &["pr", "checkout", "3"]),
        (&["pr", "new", "-t", "x"], &["pr", "create", "-t", "x"]),
        (&["pr", "-R", "acme/widgets", "list"], &["pr", "-R", "acme/widgets", "list"]),
        (&["-R", "acme/widgets", "pr", "view", "3"], &["-R", "acme/widgets", "pr", "view", "3"]),
        (&["issue", "ls", "--", "co"], &["issue", "list", "--", "co"]),
        (&["repo", "new", "acme/x"], &["repo", "create", "acme/x"]),
        (&["repo", "autolink", "ls"], &["repo", "autolink", "list"]),
        (&["secret", "remove", "X"], &["secret", "delete", "X"]),
        (&["label", "ls"], &["label", "list"]),
        (&["api", "repos/acme/ls"], &["api", "repos/acme/ls"]),
        (&["-R", "acme/widgets", "pr", "co", "3"], &["-R", "acme/widgets", "pr", "checkout", "3"]),
        (&["pr", "-R", "acme/widgets", "ls"], &["pr", "-R", "acme/widgets", "list"]),
        (&["pr", "--add-assignee", "co", "edit", "3"], &["pr", "--add-assignee", "co", "edit", "3"]),
        (&["issue", "", "view", "1"], &["issue", "", "view", "1"]),
        (&["pr", "-", "co", "1"], &["pr", "-", "checkout", "1"]),
        (&["--help", "pr", "ls"], &["--help", "pr", "list"]),
    ] {
        assert_eq!(resolve(alias), Some(words(canonical)), "{alias:?}");
        assert_eq!(own_login_command(&resolve(alias).unwrap()), own_login_command(&words(canonical)), "{alias:?}");
    }
    assert_eq!(resolve(&["pr", "ls", "co"]), Some(words(&["pr", "list", "co"])), "only the command path resolves");
    for unplaced in [
        &[][..],
        &["nope", "ls"],
        &["pr"],
        &["repo", "autolink"],
        &["pr", "--comments", "view", "3"],
        &["--version", "pr"],
        &["pr", "--", "view"],
        &["-R"],
    ] {
        assert_eq!(resolve(unplaced), None, "a command the link cannot place: {unplaced:?}");
    }
}

#[test]
fn the_reference_parser_refuses_forms_it_cannot_read() {
    use inspan::agent_github::{GhKind, gh_reference};
    let base = std::fs::read_to_string(GH_REFERENCE).unwrap();
    let commands = gh_reference(&base).unwrap();
    let find = |path: &[&str]| commands.iter().find(|c| c.path == words(path)).cloned().unwrap();
    assert_eq!(find(&["agent-task"]).aliases, ["agent-tasks", "agent", "agents"]);
    assert_eq!(find(&["codespace", "list"]).aliases, ["ls"]);
    assert_eq!(find(&["codespace", "ports", "forward"]).kind, GhKind::Command);
    let with = gh_commands(&format!("{}{}", alias_node("pv", "pr view"), alias_node("issue sh", "!echo")));
    assert!(with.iter().any(|c| c.path == words(&["pv"]) && c.kind == GhKind::Alias));
    assert!(with.iter().any(|c| c.path == words(&["issue", "sh"]) && c.kind == GhKind::ShellAlias));
    assert_eq!(gh_reference(""), None);
    assert_eq!(gh_reference("# gh reference\n\n## gh issue <command>\n\nManage issues\n"), None, "no gh pr");
    assert_eq!(gh_reference(&format!("{base}### gh nowhere sub\n\nx\n")), None, "a heading with no parent");
    assert_eq!(gh_reference(&format!("{base}## hub pr\n\nx\n")), None, "a heading that is not gh's");
    assert_eq!(gh_reference(&format!("{base}#### gh pr view\n\nx\n")), None, "a heading too deep for its words");
    let no_short = gh_reference(&format!("{base}## gh zz\n\n## gh zy\n\nAlias for \"pr view\"\n")).unwrap();
    assert!(no_short.iter().any(|c| c.path == words(&["zz"]) && c.kind == GhKind::Command));
    assert!(no_short.iter().any(|c| c.path == words(&["zy"]) && c.kind == GhKind::Alias));
    let aliases_only = gh_reference(&format!("{base}## gh zx\n\nAliases\n\ngh zw, gh zv\n\n")).unwrap();
    assert!(aliases_only.iter().any(|c| c.path == words(&["zx"]) && c.aliases == ["zw", "zv"]));
}

#[test]
fn gh_alias_list_reads_every_form_gh_prints() {
    use inspan::agent_github::gh_alias_list;
    let printed = concat!(
        "bang: '!echo'\n",
        "crlf: \"pr view\\r\\n--json x\"\n",
        "ctl: \"pr view \\x01\"\n",
        "? |\n",
        "    folded key\n",
        ": pr view\n",
        "hash: 'pr view #x'\n",
        "'issue a: b': issue view\n",
        "issue foo\\:bar: '!gh issue list'\n",
        "lead: '  pr view'\n",
        "leadnl: |4-\n",
        "\n",
        "     pr view\n",
        "? |-\n",
        "    multi\n",
        "    key\n",
        ": pr view\n",
        "quoteish: '''pr'' view'\n",
        "tab: \"pr\\tview\"\n",
        "trail: |\n",
        "    pr view\n",
        "trail2: |+\n",
        "    pr view\n",
        "\n",
        "tru: \"true\"\n",
        "uni: pr view \u{2713}\n",
    );
    let pairs = gh_alias_list(printed).unwrap();
    let expected: Vec<(String, String)> = [
        ("bang", "!echo"),
        ("crlf", "pr view\r\n--json x"),
        ("ctl", "pr view \x01"),
        ("folded key\n", "pr view"),
        ("hash", "pr view #x"),
        ("issue a: b", "issue view"),
        ("issue foo\\:bar", "!gh issue list"),
        ("lead", "  pr view"),
        ("leadnl", "\n pr view"),
        ("multi\nkey", "pr view"),
        ("quoteish", "'pr' view"),
        ("tab", "pr\tview"),
        ("trail", "pr view\n"),
        ("trail2", "pr view\n\n"),
        ("tru", "true"),
        ("uni", "pr view \u{2713}"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    assert_eq!(pairs, expected);
    assert_eq!(gh_alias_list(""), Some(Vec::new()));
    assert_eq!(gh_alias_list("{}\n"), Some(Vec::new()));
    for unreadable in [
        "- pv\n",
        "pv: [pr, view]\n",
        "pv: !!binary cHIgdmlldw==\n",
        "pv: &a pr view\nx: *a\n",
        "pv: pr view\n---\nco: pr checkout\n",
        "pv: 'pr view\n",
    ] {
        assert_eq!(gh_alias_list(unreadable), None, "{unreadable:?}");
    }
}

#[test]
fn user_aliases_expand_to_the_commands_they_stand_for() {
    use inspan::agent_github::gh_args;
    let resolve_aliases =
        |a: &[String], c: &[inspan::agent_github::GhCommand], d: &[(String, String)]| gh_args(a, c, d).map(|g| g.run);
    let defined = [
        ("pv", "pr view"),
        ("issue mine", "issue list --mention @me"),
        ("sh", "!echo hi"),
        ("issue foo\\:bar", "!gh issue list"),
        ("multi", "pr view\n--json title"),
        ("d", "pr diff $1 -R acme/widgets"),
        ("chain", "pv"),
        ("ping", "pong"),
        ("pong", "ping"),
        ("'q r'", "issue view"),
        ("cut", "pr view 'unclosed"),
        ("issue sh", "!echo"),
        ("e", "issue '' sh"),
        ("dash", "pr - view"),
        ("assign", "pr --add-assignee co edit"),
    ];
    let nodes: String = defined
        .iter()
        .map(|(k, v)| match *k {
            "issue foo\\:bar" => alias_node("issue foo:bar", v),
            "'q r'" => alias_node_at(1, "q r", v),
            k => alias_node(k, v),
        })
        .collect();
    let commands = gh_commands(&nodes);
    let mut aliases: Vec<(String, String)> = defined.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    aliases.push(("issue hidden".into(), "issue view".into()));
    aliases.push(("agent foo".into(), "pr view".into()));
    let resolve = |a: &[&str]| resolve_aliases(&words(a), &commands, &aliases);
    assert_eq!(resolve(&["pv", "3"]), Some(words(&["pr", "view", "3"])));
    assert_eq!(resolve(&["pv", "3", "-R", "acme/w"]), Some(words(&["pr", "view", "3", "-R", "acme/w"])));
    assert_eq!(resolve(&["issue", "mine", "-L", "5"]), Some(words(&["issue", "list", "--mention", "@me", "-L", "5"])));
    assert_eq!(resolve(&["multi", "3"]), Some(words(&["pr", "view", "--json", "title", "3"])));
    assert_eq!(
        resolve(&["d", "7", "x"]),
        Some(words(&["pr", "diff", "7", "-R", "acme/widgets", "x"])),
        "gh stops substituting once no $ is left, and appends the rest"
    );
    assert_eq!(resolve(&["d"]), None, "gh refuses an alias missing its $1");
    assert_eq!(resolve(&["q", "1"]), Some(words(&["issue", "view", "1"])), "gh names the alias by its first word");
    for (given, run) in [
        (&["-R", "acme/w", "pv", "3"][..], &["pr", "view", "-R", "acme/w", "3"][..]),
        (&["issue", "-R", "acme/w", "mine"], &["issue", "list", "--mention", "@me", "-R", "acme/w"]),
        (&["assign", "3"], &["pr", "--add-assignee", "co", "edit", "3"]),
        (&["dash"], &["pr", "-", "view"]),
    ] {
        assert_eq!(resolve(given), Some(words(run)), "gh hands an alias every argument but its name: {given:?}");
    }
    for stays in [
        &["sh"][..],
        &["sh", "x"],
        &["issue", "foo:bar"],
        &["ping"],
        &["cut"],
        &["issue", "hidden"],
        &["agent", "foo"],
        &["--", "pv"],
        &["chain", "3"],
        &["e"],
        &["issue", "", "sh"],
    ] {
        assert_eq!(resolve(stays), None, "{stays:?}");
    }
    for key in ["pr", "'pr x'"] {
        let shadow = [(key.to_string(), "!echo".to_string())];
        assert_eq!(
            resolve_aliases(&words(&["pr", "view", "3"]), &commands, &shadow),
            None,
            "a key whose name is a command's keeps the user login: {key}"
        );
    }
    use inspan::agent_github::takes_a_probe;
    for key in ["'reference x'", "'alias x'", "reference", "\\alias"] {
        assert!(takes_a_probe(key), "{key}");
    }
    for key in ["alias x", "reference x", "pv", "references"] {
        assert!(!takes_a_probe(key), "{key}");
    }
    let twice = [("pv".to_string(), "pr view".to_string()), ("'pv'".to_string(), "pr diff".to_string())];
    assert_eq!(resolve_aliases(&words(&["pv"]), &commands, &twice), None, "two keys for one alias that disagree");
    let unknown = gh_commands("## gh pv\n\nExtension pv\n\n### gh issue sh\n\nRuns a shell\n\n");
    for command in [&["pv", "3"][..], &["issue", "sh"]] {
        assert_eq!(
            resolve_aliases(&words(command), &unknown, &aliases),
            None,
            "an alias key that matches a command the reference does not call an alias: {command:?}"
        );
    }
    let extension = gh_commands("## gh zork\n\nExtension zork\n\n## gh zz\n\nAlias for \"zork\"\n\n");
    let to_extension = [("zz".to_string(), "zork".to_string())];
    for command in [&["zork", "list"][..], &["zz", "list"]] {
        assert_eq!(
            resolve_aliases(&words(command), &extension, &to_extension),
            None,
            "an extension, or an alias of one, keeps the user login: {command:?}"
        );
    }
}

#[tokio::test]
async fn the_gh_link_keeps_your_login_for_forms_the_app_may_not_serve() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let (_, out, _) = gh.run(&cli, &["pr", "view", "3"], &env).await;
    assert_eq!(out, format!("token={} args=pr view 3\n", Fake::token(1)));
    for command in [
        &["discussion", "view", "https://github.com/solo/tool/discussions/3"][..],
        &["pr", "view", "--web", "3"],
        &["pr", "view", "-cw", "3"],
        &["pr", "create", "-t", "--", "-w"],
        &["issue", "list", "-w"],
        &["label", "clone", "solo/tool"],
    ] {
        let (ok, out, err) = gh.run(&cli, command, &env).await;
        assert!(ok, "{err}");
        assert_eq!(out, format!("token=none args={}\n", command.join(" ")), "{command:?}");
        assert!(err.is_empty(), "{command:?}: {err}");
    }
    let gh_config = gh_config(
        "issue foo\\:bar: '!gh issue list'\nissue sp\\ ace: '!echo'\n'issue how\\:to # c': '!echo'\n",
        &[
            alias_node("issue foo:bar", "!gh issue list"),
            alias_node_at(2, "issue sp ace", "!echo"),
            alias_node("issue how:to", "!echo"),
        ]
        .concat(),
    );
    let with_config = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", gh_config.path().to_str().unwrap())];
    let (_, out, _) = gh.run(&cli, &["issue", "foo:bar"], &with_config).await;
    assert_eq!(out, "token=none args=issue foo:bar\n", "an escaped alias key still matches");
    let (_, out, _) = gh.run(&cli, &["issue", "sp"], &with_config).await;
    assert_eq!(out, "token=none args=issue sp\n", "gh names the alias by the first word of its last token");
    let (_, out, _) = gh.run(&cli, &["issue", "how:to"], &with_config).await;
    assert_eq!(out, "token=none args=issue how:to\n", "a comment ends the alias key");
    for command in [&["agent", "list"][..], &["agent-task", "list"]] {
        let (ok, out, err) = gh.run(&cli, command, &env).await;
        assert!(
            !ok && out.is_empty() && err.contains("refuses"),
            "Copilot tasks act as your account: {command:?} {err}"
        );
    }
    let (_, out, err) = gh.run(&cli, &["pr", "list"], &[(THREAD, "thread-1"), ("GH_FAKE_BROKEN", "1")]).await;
    assert_eq!(out, "token=none args=pr list\n", "a gh the link cannot ask keeps the user login");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("gh reference failed") && err.contains("your own GitHub login"), "{err}");
    let probe_alias = self::gh_config("\"'reference x'\": '!echo taken'\n", "");
    let probe_env = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", probe_alias.path().to_str().unwrap())];
    let (_, out, err) = gh.run(&cli, &["pr", "list"], &probe_env).await;
    assert_eq!(out, "token=none args=pr list\n", "an alias that can take a probe's name keeps the user login");
    assert!(err.contains("can take the place of gh alias or gh reference"), "{err}");
    for local in ["stranger/x", "../stranger/x", "./stranger/x", "file:///srv/stranger/x"] {
        local_git(&gh.repo, &["remote", "add", "upstream", local]);
        let (_, out, err) = gh.run(&cli, &["pr", "list"], &env).await;
        assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)), "gh skips a local remote: {local}");
        assert!(err.is_empty(), "{local}: {err}");
        local_git(&gh.repo, &["remote", "remove", "upstream"]);
    }
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 1, "only the first command looked up an installation");
}

#[tokio::test]
async fn the_credential_helper_refuses_a_path_scoped_storing_helper() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    local_git(&gh.repo, &["config", "credential.https://github.com/acme/widgets.helper", "store"]);
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1").current_dir(&gh.repo);
    let (ok, out, err) = finish(cmd, "protocol=https\nhost=github.com\n\n").await;
    assert!(ok && out == QUIT, "{out}");
    assert!(err.contains("\"store\""), "{err}");
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_credential_helper_follows_push_url_rewrites() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    local_git(&gh.repo, &["config", "url.https://github.com/solo/.pushInsteadOf", "https://github.com/acme/"]);
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1").current_dir(&gh.repo);
    let (ok, out, err) = finish(cmd, "protocol=https\nhost=github.com\n\n").await;
    assert!(ok && out == QUIT && err.contains(NO_OWNER), "{out} {err}");
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_gh_link_keeps_your_login_when_a_url_names_another_owner() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let attach = ["issue", "artifact", "create", "3", "https://github.com/solo/tool/issues/9", "-R", "acme/widgets"];
    let (ok, out, err) = gh.run(&cli, &attach, &env).await;
    assert!(ok, "{err}");
    assert_eq!(out, format!("token=none args={}\n", attach.join(" ")), "a URL that is not the selector");
    assert_eq!(cli.s.fake.lookups.load(Ordering::SeqCst), 0);
    let view = ["pr", "view", "-R", "acme/widgets", "--comments", "https://github.com/solo/tool/pull/3"];
    let (_, out, err) = gh.run(&cli, &view, &env).await;
    assert_eq!(out, format!("token={} args={}\n", Fake::token(1), view.join(" ")), "the selector URL wins: {err}");
}

#[tokio::test]
async fn remove_keeps_a_use_http_path_that_was_already_set() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let gh = "!/usr/bin/gh auth git-credential";
    std::fs::write(
        home.join("gitconfig"),
        format!("[credential \"https://github.com\"]\n\thelper =\n\thelper = {gh}\n\tuseHttpPath = true\n"),
    )
    .unwrap();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let bin_arg = bin.to_str().unwrap();
    for args in
        [&["github-app", "setup", "--bin-dir", bin_arg][..], &["github-app", "setup", "--remove", "--bin-dir", bin_arg]]
    {
        let (ok, _, err) = cli.run_env(args, "", &[]).await;
        assert!(ok, "{err}");
    }
    assert_eq!(git_global(home, &["--get", "credential.https://github.com.useHttpPath"]), "true\n");
}

#[test]
fn node_writes_route_by_the_callers_repositories() {
    use inspan::github::{Scope, repos_scope};
    let scope = |o: &str, n: &[&str]| Some(Scope { owner: o.into(), names: n.iter().map(|n| n.to_string()).collect() });
    assert_eq!(repos_scope(&["acme/a", "ACME/b"]), scope("acme", &["a", "b"]));
    assert_eq!(repos_scope(&["acme/a", "acme/A"]), scope("acme", &["a"]));
    assert_eq!(repos_scope(&["acme/a", "solo/b"]), None);
    assert_eq!(repos_scope(&["acme/a"]), scope("acme", &["a"]));
    assert_eq!(repos_scope(&["nope"]), None);
    assert_eq!(repos_scope(&["acme/a", "nope"]), None);
    assert_eq!(repos_scope(&[]), None);
}

#[tokio::test]
async fn a_scoped_repository_reaches_calls_that_name_only_node_ids() {
    use inspan::github::{as_repos, call_scope};
    let labels = json!({"labelableId": "I_1", "labelIds": []});
    let owner = |s: Option<inspan::github::Scope>| s.map(|s| (s.owner, s.names));
    assert_eq!(call_scope(&labels), None);
    let scoped = as_repos(&["acme/w"], async { call_scope(&labels) }).await;
    assert_eq!(owner(scoped), Some(("acme".into(), vec!["w".into()])));
    let named = json!({"owner": "solo", "name": "tool"});
    let scoped = as_repos(&["acme/w"], async { call_scope(&named) }).await;
    assert_eq!(owner(scoped), Some(("solo".into(), vec!["tool".into()])));
    assert_eq!(as_repos(&["acme/w", "solo/tool"], async { call_scope(&labels) }).await, None);
}

#[tokio::test]
async fn a_selected_installation_reaches_only_its_repositories() {
    let s = Setup::new().await;
    s.fake.select(11, &["widgets"]);
    let app = s.app();
    let token = app.token("acme", now()).await.unwrap().unwrap();
    assert!(!token.all_repos);
    assert_eq!(app.unreachable(&token, "acme", &["widgets"], false, now()).await.unwrap(), None);
    assert_eq!(
        app.unreachable(&token, "ACME", &["Widgets", "gadgets"], false, now()).await.unwrap().as_deref(),
        Some("gadgets")
    );
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 2);
    assert_eq!(app.unreachable(&token, "acme", &["gadgets"], false, now()).await.unwrap().as_deref(), Some("gadgets"));
    assert_eq!(app.unreachable(&token, "acme", &["widgets"], false, now()).await.unwrap(), None);
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 2, "both answers are cached");
    assert!(app.known_unreachable("acme", &["gadgets"], now()));
    assert!(!app.known_unreachable("acme", &["widgets"], now()));
    let later = now().checked_add(github_app::MISS_TTL).unwrap();
    assert!(!app.known_unreachable("acme", &["gadgets"], later), "a miss is looked up again after its TTL");
    s.fake.select(11, &["widgets", "gadgets"]);
    assert_eq!(app.unreachable(&token, "acme", &["gadgets"], true, now()).await.unwrap(), None, "fresh looks again");
    let cached = app.token("acme", now()).await.unwrap().unwrap();
    assert!(cached.cached && !cached.all_repos, "the selection is kept with the cached token");
    assert!(app.unreachable(&token, "acme", &["../x"], false, now()).await.is_err());
}

#[tokio::test]
async fn an_all_repositories_installation_needs_no_repository_lookup() {
    let s = Setup::new().await;
    let app = s.app();
    for _ in 0..2 {
        let token = app.token("acme", now()).await.unwrap().unwrap();
        assert!(token.all_repos);
        assert_eq!(app.unreachable(&token, "acme", &["anything"], false, now()).await.unwrap(), None);
    }
    assert_eq!(s.fake.mints.load(Ordering::SeqCst), 1);
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_token_without_a_selection_checks_each_repository() {
    let fake = Fake::new();
    *fake.omit_selection.lock().unwrap() = true;
    let s = Setup::with(fake).await;
    let app = s.app();
    let token = app.token("acme", now()).await.unwrap().unwrap();
    assert!(!token.all_repos);
    assert_eq!(app.unreachable(&token, "acme", &["widgets"], false, now()).await.unwrap(), None);
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_service_route_falls_back_for_a_repository_outside_the_selection() {
    use inspan::github_app::Route;
    let s = Setup::new().await;
    s.fake.select(11, &["widgets"]);
    let config = s.config();
    let route = |names: &'static [&'static str]| github_app::route(Some(&config), s.cache(), "acme", names, now());
    match route(&["gadgets"]).await {
        Route::User(reason) => assert!(reason.contains("does not include acme/gadgets"), "{reason}"),
        other => panic!("{other:?}"),
    }
    match route(&["gadgets"]).await {
        Route::Known(reason) => assert!(reason.contains("does not include acme/gadgets"), "{reason}"),
        other => panic!("a known miss is told apart from a fresh one: {other:?}"),
    }
    assert!(matches!(route(&["widgets"]).await, Route::App(_)));
    assert!(
        matches!(route(&["widgets", "gadgets"]).await, Route::Known(_)),
        "every named repository must be reachable"
    );
    assert!(matches!(route(&[]).await, Route::App(_)), "an unnamed repository routes by owner");
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_credential_helper_stops_git_for_a_repository_outside_the_selection() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    let cli = Cli::with(Setup::with(fake).await);
    let outside = "protocol=https\nhost=github.com\npath=acme/gadgets.git\n\n";
    let (ok, out, err) = cli.run(&["github-app", "credential", "get"], outside).await;
    assert!(ok && out == QUIT, "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("does not include acme/gadgets") && err.contains(STOPS), "{err}");
    let (ok, out, err) = cli.run(&["github-app", "credential", "get"], outside).await;
    assert!(ok && out == QUIT && err.contains("does not include acme/gadgets, as a lookup"), "{out} {err}");
    let inside = "protocol=https\nhost=github.com\npath=acme/widgets.git\n\n";
    let (ok, out, err) = cli.run(&["github-app", "credential", "get"], inside).await;
    assert!(ok && out.starts_with("username=x-access-token\npassword=ghs_"), "{out} {err}");
    assert!(err.is_empty(), "{err}");
    assert_eq!(cli.s.fake.repo_lookups.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_gh_link_stops_for_a_repository_outside_the_selection() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let (ok, out, err) =
        gh.run(&cli, &["pr", "create", "-R", "acme/gadgets", "--title", "t", "--body", "b"], &env).await;
    assert!(!ok && out.is_empty(), "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    let hint = "add acme/gadgets to the installation's repositories";
    assert!(err.contains("does not include acme/gadgets") && err.contains(hint) && err.contains(GH_STOPS), "{err}");
    let (ok, out, err) = gh.run(&cli, &["api", "repos/acme/gadgets"], &env).await;
    assert!(!ok && out.is_empty(), "{out}");
    assert!(err.contains("does not include acme/gadgets, as a lookup") && err.contains(hint), "{err}");
    let (_, out, err) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)), "the checkout's acme/widgets: {err}");
    let url = "https://github.com/acme/gadgets/pull/3";
    let (ok, out, _) = gh.run(&cli, &["pr", "view", url], &env).await;
    assert!(!ok && out.is_empty(), "{out}");
    let (ok, out, _) = gh.run(&cli, &["pr", "diff", "-R", "acme/widgets", url], &env).await;
    assert!(!ok && out.is_empty(), "a second named repository counts: {out}");
}

#[tokio::test]
async fn the_token_command_refuses_a_repository_outside_the_selection_and_looks_again() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    let cli = Cli::with(Setup::with(fake).await);
    let (ok, out, err) = cli.run(&["github-app", "token", "--repo", "acme/gadgets"], "").await;
    assert!(!ok && out.is_empty(), "{out}");
    assert!(err.contains("does not include acme/gadgets"), "{err}");
    cli.s.fake.select(11, &["widgets", "gadgets"]);
    let (ok, out, err) = cli.run(&["github-app", "token", "--repo", "acme/gadgets"], "").await;
    assert!(ok && out.starts_with("ghs_"), "{err}");
    let input = "protocol=https\nhost=github.com\npath=acme/gadgets.git\n\n";
    let (_, out, _) = cli.run(&["github-app", "credential", "get"], input).await;
    assert!(out.starts_with("username=x-access-token"), "the fresh lookup replaced the cached miss: {out}");
}

#[tokio::test]
async fn the_gh_link_checks_the_repository_gh_will_use() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let (ok, out, err) = gh.run(&cli, &["repo", "view", "acme/gadgets"], &env).await;
    assert!(!ok && out.is_empty(), "{out}");
    assert!(err.contains("does not include acme/gadgets") && err.contains(GH_STOPS), "{err}");
    let (ok, out, err) = gh.run(&cli, &["auth", "git-credential", "get"], &env).await;
    assert!(!ok && out.is_empty() && err.contains(REFUSES), "gh's git helper never answers an agent: {out} {err}");
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)));
    let status = std::process::Command::new("git")
        .args(["remote", "add", "upstream", "https://github.com/acme/gadgets.git"])
        .current_dir(&gh.repo)
        .status()
        .unwrap();
    assert!(status.success());
    let (ok, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(!ok && out.is_empty(), "gh ranks upstream ahead of origin: {out}");
    let git = |a: &[&str]| {
        assert!(std::process::Command::new("git").args(a).current_dir(&gh.repo).status().unwrap().success())
    };
    git(&["remote", "remove", "upstream"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)));
    git(&["config", "remote.origin.gh-resolved", "acme/gadgets"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(out.is_empty(), "a default set to a repository with no remote");
    git(&["config", "remote.origin.gh-resolved", "base"]);
    git(&["remote", "add", "upstream", "https://github.com/acme/gadgets.git"]);
    git(&["config", "remote.upstream.gh-resolved", "base"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(out.is_empty(), "gh ranks marked remotes too, upstream first");
    git(&["config", "--unset", "remote.upstream.gh-resolved"]);
    git(&["remote", "remove", "upstream"]);
    git(&["config", "--unset", "remote.origin.gh-resolved"]);
    git(&["remote", "add", "zeta", "https://github.com/acme/widgets.git"]);
    git(&["config", "remote.zeta.gh-resolved", "base"]);
    git(&["remote", "add", "alpha", "https://github.com/acme/gadgets.git"]);
    git(&["config", "remote.alpha.gh-resolved", "base"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(out.is_empty(), "gh breaks a tie between other marked remotes by name");
    git(&["remote", "remove", "alpha"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)));
    git(&["remote", "remove", "zeta"]);
    git(&["config", "remote.origin.gh-resolved", "base"]);
    git(&["config", "remote.upstream.gh-resolved", "acme/gadgets"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)), "gh skips a mark on a remote with no URL");
    git(&["config", "--remove-section", "remote.upstream"]);
    let (_, out, _) = gh.run(&cli, &["pv", "https://github.com/acme/widgets/pull/3"], &env).await;
    assert_eq!(
        out, "token=none args=pv https://github.com/acme/widgets/pull/3\n",
        "an unknown command keeps the user login"
    );
    let gh_config = gh_config(
        "issue mine: issue list --mention @me\npv: pr view\n",
        &[alias_node("issue mine", "issue list --mention @me"), alias_node("pv", "pr view")].concat(),
    );
    let with_config = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", gh_config.path().to_str().unwrap())];
    let (_, out, _) = gh.run(&cli, &["issue", "mine"], &with_config).await;
    assert_eq!(
        out,
        format!("token={} args=issue list --mention @me\n", Fake::token(1)),
        "a nested alias routes, and runs, as its command"
    );
    let (_, out, _) = gh.run(&cli, &["pv", "3"], &with_config).await;
    assert_eq!(out, format!("token={} args=pr view 3\n", Fake::token(1)), "an alias routes as its command");
    let (_, out, _) = gh.run(&cli, &["pr", "co", "3"], &with_config).await;
    assert_eq!(out, format!("token={} args=pr checkout 3\n", Fake::token(1)), "a built-in alias too");
    let (_, out, _) = gh.run(&cli, &["pv", "https://github.com/acme/widgets/pull/3"], &with_config).await;
    assert_eq!(out, format!("token={} args=pr view https://github.com/acme/widgets/pull/3\n", Fake::token(1)));
    let (_, out, _) = gh.run(&cli, &["pv", "https://github.com/acme/gadgets/pull/3"], &with_config).await;
    assert!(out.is_empty(), "the alias checks the repository its URL names: {out}");
    let (_, out, _) = gh.run(&cli, &["issue", "list"], &with_config).await;
    assert_eq!(out, format!("token={} args=issue list\n", Fake::token(1)));
    if cfg!(target_os = "linux") {
        let doubles = self::gh_config("big: pr view $1$1\n", &alias_node("big", "pr view $1$1"));
        let doubles_env = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", doubles.path().to_str().unwrap())];
        let branch = "a".repeat(100_000);
        let (_, out, err) = gh.run(&cli, &["big", &branch], &doubles_env).await;
        assert!(out.is_empty(), "an expansion the system cannot launch never runs as given: {out}");
        assert!(err.contains("could not start with the expanded command") && err.contains(GH_STOPS), "{err}");
    }
    git(&["remote", "add", "upstream", "ssh://git@github.com:22/acme/gadgets.git"]);
    git(&["config", "remote.upstream.gh-resolved", "base"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(out.is_empty(), "a remote URL with a port still ranks");
    git(&["remote", "remove", "upstream"]);
    git(&["remote", "add", "upstream", "deploy@github.com:acme/gadgets.git"]);
    git(&["config", "remote.upstream.gh-resolved", "base"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(out.is_empty(), "an SCP remote with any user still ranks");
    git(&["remote", "remove", "upstream"]);
    git(&["config", "--add", "remote.origin.gh-resolved", "acme/gadgets"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert!(out.is_empty(), "the last gh-resolved value wins");
    git(&["config", "--unset-all", "remote.origin.gh-resolved"]);
    git(&["config", "remote.origin.gh-resolved", "base"]);
    git(&["config", "--unset-all", "remote.origin.gh-resolved"]);
    for (name, url) in [
        ("upstream", "../elsewhere"),
        ("upstream", "https://api.github.com/acme/gadgets"),
        ("upstream", "https://ssh.github.com/acme/gadgets"),
        ("upstream", "https://github.com/acme/gadgets/tree/main"),
        ("github", "https://gist.github.com/acme/gadgets"),
    ] {
        git(&["remote", "add", name, url]);
        let (_, out, err) = gh.run(&cli, &["pr", "list"], &env).await;
        assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)), "gh skips {url}: {err}");
        git(&["remote", "remove", name]);
    }
    let (_, out, _) =
        gh.run(&cli, &["api", "repos/acme/gadgets"], &[(THREAD, "thread-1"), ("GH_REPO", "acme/widgets")]).await;
    assert!(out.is_empty(), "gh api's endpoint beats GH_REPO: {out}");
    let lookups = cli.s.fake.repo_lookups.load(Ordering::SeqCst);
    let (_, out, err) = gh.run(&cli, &["api", "--hostname", "ghe.example.com", "repos/acme/widgets"], &env).await;
    assert_eq!(out, "token=none args=api --hostname ghe.example.com repos/acme/widgets\n", "{err}");
    assert_eq!(cli.s.fake.repo_lookups.load(Ordering::SeqCst), lookups, "another host costs no lookup");
}

#[tokio::test]
async fn the_credential_helper_needs_a_path_for_a_selected_installation() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1").current_dir(&gh.repo);
    let (ok, out, err) = finish(cmd, "protocol=https\nhost=github.com\n\n").await;
    assert!(ok && out == QUIT, "{out}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("useHttpPath") && err.contains(STOPS), "{err}");
}

#[tokio::test]
async fn an_all_repositories_token_outranks_a_cached_miss() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    *fake.lifetime_minutes.lock().unwrap() = 10;
    let s = Setup::with(fake).await;
    let app = s.app();
    let token = app.token("acme", now()).await.unwrap().unwrap();
    assert_eq!(app.unreachable(&token, "acme", &["gadgets"], false, now()).await.unwrap().as_deref(), Some("gadgets"));
    assert!(app.known_unreachable("acme", &["gadgets"], now()));
    s.fake.selected.lock().unwrap().clear();
    let later = now().checked_add(SignedDuration::from_mins(6)).unwrap();
    *s.fake.issued_at.lock().unwrap() = Some(later);
    let fresh = app.token("acme", later).await.unwrap().unwrap();
    assert!(!fresh.cached && fresh.all_repos);
    assert!(!app.known_unreachable("acme", &["gadgets"], later), "the widened installation is used at once");
}

#[tokio::test]
async fn a_renamed_repository_follows_github_s_redirect() {
    let s = Setup::new().await;
    s.fake.select(11, &["widgets"]);
    s.fake.renamed.lock().unwrap().insert("old-widgets".into(), "widgets".into());
    let app = s.app();
    let token = app.token("acme", now()).await.unwrap().unwrap();
    assert_eq!(app.unreachable(&token, "acme", &["old-widgets"], false, now()).await.unwrap(), None);
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 2);
    *s.fake.relative_redirect.lock().unwrap() = true;
    s.fake.renamed.lock().unwrap().insert("older-widgets".into(), "widgets".into());
    assert_eq!(app.unreachable(&token, "acme", &["older-widgets"], false, now()).await.unwrap(), None);
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 4);
    let mut shouting = s.config();
    shouting.api_url = Some(s.api.replace("http://", "HTTP://"));
    let app = GithubApp::new(&shouting, s.cache()).unwrap();
    assert_eq!(app.unreachable(&token, "acme", &["old-widgets"], true, now()).await.unwrap(), None);
}

#[tokio::test]
async fn owner_reads_split_by_app_reachability() {
    use inspan::codehost::{ChangeRef, CodeHost, Named};
    use inspan::report_state::{IssueAsk, ReadOutcome};
    use std::os::unix::fs::PermissionsExt;

    if std::env::var_os("INSPAN_TEST_OWNER_READS").is_none() {
        let fake = Fake::new();
        fake.select(11, &["a"]);
        let cli = Cli::with(Setup::with(fake).await);
        let dir = cli.s.dir.path();
        let gh = dir.join("gh");
        std::fs::write(
            &gh,
            r#"#!/bin/sh
input=$(cat)
case "$GH_TOKEN" in
    "$EXPECTED_APP") repo=a ;;
    "") repo=b ;;
    *) exit 1 ;;
esac
printf '%s\n' "$input" >> "$repo.calls"
[ ! -f "$repo.fail" ] || exit 1
case "$input" in
    *ReportStates*) cat "$repo.issue" ;;
    *ClosingPrs*) cat "$repo.closing" ;;
    *OpenPrs*) cat "$repo.open" ;;
    *Viewer*) echo '{"data":{"viewer":{"login":"board-user"}}}' ;;
    *Reconcile*) cat "$repo.ready" ;;
    *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        for (repo, number) in [("a", 1), ("b", 2)] {
            let name = format!("acme/{repo}");
            let repository = json!({"id": repo, "nameWithOwner": name});
            let issue = json!({"id": repo, "number": number, "repository": repository, "state": "OPEN",
                "closedAt": null, "createdAt": NOW});
            let answer = if repo == "a" { issue } else { json!({"issue":issue}) };
            let pr = json!({"number": number, "url": format!("https://github.com/{name}/pull/{number}"),
                "repository": repository, "state": "OPEN", "author": {"login": "board-user"}});
            let write =
                |op, data| std::fs::write(dir.join(format!("{repo}.{op}")), json!({"data":data}).to_string()).unwrap();
            write("issue", json!({"q0":answer, "q1":{"issue":null}}));
            let closing = json!({"id":repo, "number":number, "repository":repository, "closedByPullRequestsReferences":{"nodes":[pr]}});
            write("closing", if repo == "a" { json!({"i0":closing}) } else { json!({"r0":{"i0":closing}}) });
            write("open", json!({"r0":{"nameWithOwner":name,"pullRequests":{"nodes":[pr]}}, "n0":repository}));
            let ready = inspan::fake::github_pr(&repo.repeat(40), "CLEAN", false);
            write("ready", json!({"p0":{"id":repo, "pullRequest": ready}}));
        }
        let run = |mode: &str| {
            let mut cmd = command(&std::env::current_exe().unwrap(), &cli.config, dir);
            cmd.args(["--exact", "github_app::owner_reads_split_by_app_reachability", "--nocapture"])
                .env("INSPAN_TEST_OWNER_READS", mode)
                .env("EXPECTED_APP", Fake::token(1))
                .env("PATH", format!("{}:/usr/bin:/bin", dir.display()));
            finish(cmd, "")
        };
        let (ok, out, err) = run("mixed").await;
        assert!(ok, "{out}\n{err}");
        assert_eq!(cli.s.fake.repo_lookups.load(Ordering::SeqCst), 2);
        assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 1);

        *cli.s.fake.repo_answer.lock().unwrap() = Some((502, json!({"message":"Bad Gateway"})));
        let (ok, out, err) = run("unresolved").await;
        assert!(ok, "{out}\n{err}");
        assert_eq!(cli.s.fake.repo_lookups.load(Ordering::SeqCst), 3);
        return;
    }

    let host = inspan::github_host::GithubHost::new(Arc::new(inspan::github::GhCli::default()));
    if std::env::var("INSPAN_TEST_OWNER_READS").unwrap() == "unresolved" {
        use inspan::codehost::Read;
        std::fs::remove_file("b.fail").unwrap();
        let ready = inspan::fake::github_pr(&"c".repeat(40), "CLEAN", false);
        let response = json!({
            "data":{"p0":{"id":"c","pullRequest":ready},"p1":null,"p2":null},
            "errors":[{"path":["p1"],"type":"NOT_FOUND"},{"path":["p2"],"type":"NOT_FOUND"}]
        });
        std::fs::write("b.ready", response.to_string()).unwrap();
        let refs = [ChangeRef::github("acme/c", 1), ChangeRef::github("acme/c", 2), ChangeRef::github("acme/b", 3)];
        let reads = host.read(&refs).await.unwrap();
        assert!(matches!(&reads[..], [Read::Found(_), Read::Failed(_), Read::NotFound(_)]), "{reads:?}");
        return;
    }
    let repos = ["acme/b".to_owned(), "acme/a".to_owned()];
    let asks = [
        IssueAsk { repo: repos[0].clone(), number: 2, node: None },
        IssueAsk { repo: repos[1].clone(), number: 1, node: Some("a".into()) },
        IssueAsk { repo: "Acme/B".into(), number: 3, node: None },
    ];
    let issues = [ChangeRef::github(&repos[0], 2), ChangeRef::github(&repos[1], 1)];
    let reads = host.issue_states(&asks).await.unwrap();
    assert!(
        matches!(&reads[..], [ReadOutcome::Found(b), ReadOutcome::Found(a), ReadOutcome::Failed]
        if b.repo == repos[0] && a.repo == repos[1]),
        "{reads:?}"
    );
    let closing = host.closing_prs(&asks[..2]).await.unwrap();
    assert_eq!(
        closing.iter().map(|c| (&c.issue, &c.pr)).collect::<Vec<_>>(),
        [(&asks[0], &issues[0]), (&asks[1], &issues[1])]
    );
    let names = host.open_changes(&[], &repos).await.unwrap();
    assert!(names.changes.is_empty());
    let open = host.open_changes(&repos, &repos).await.unwrap();
    assert_eq!(open.changes.iter().map(|c| &c.asked).collect::<Vec<_>>(), [&repos[0], &repos[1]]);
    assert_eq!(open.names, names.names);
    for repo in ["a", "b"] {
        let name = format!("acme/{repo}");
        assert_eq!(names.names[&name], Named::Is { name: name.clone(), id: repo.into() });
        let calls = std::fs::read_to_string(format!("{repo}.calls")).unwrap();
        let vars: Vec<Value> =
            calls.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["variables"].take()).collect();
        assert_eq!(vars.len(), 4);
        assert_eq!(
            vars[0],
            if repo == "a" {
                json!({"id0":"a"})
            } else {
                json!({"ro0":"acme","rn0":"b","in0":2,"ro1":"Acme","rn1":"B","in1":3})
            }
        );
        assert_eq!(vars[1]["r0"], repo);
        assert!(vars[1].get("r1").is_none());
        assert_eq!(vars[2], json!({"p0":"acme","q0":repo}));
        assert_eq!(vars[3], json!({"p0":"acme","q0":repo,"o0":"acme","r0":repo}));
    }

    let held = host.open_changes(&repos[1..], &repos[..1]).await.unwrap();
    assert_eq!(held.changes, open.changes[1..]);
    assert_eq!(held.names.len(), 1);
    assert_eq!(held.names["acme/b"], names.names["acme/b"]);

    let h = crate::common::H::new_memory();
    let board = inspan::app::App::with_host(
        Config::from_value(json!({"flow":{"repos":repos}})).unwrap(),
        h.app.store.clone(),
        h.fake.clone(),
        h.clock.clone(),
        h.remotes.clone(),
        Arc::new(inspan::github::GhCli::default()),
        h.desktop.clone(),
    );
    board.wf.reconcile().await.unwrap();
    let snapshot = board.wf.snapshot().unwrap();
    let rows = snapshot["loosePrs"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    for (repo, number) in [("a", 1), ("b", 2)] {
        let url = format!("https://github.com/acme/{repo}/pull/{number}");
        let row = rows.iter().find(|r| r["url"] == url).unwrap();
        assert_eq!(row["readiness"]["mergeStateStatus"], "CLEAN");
        let calls = std::fs::read_to_string(format!("{repo}.calls")).unwrap();
        let ready = calls.lines().find(|line| line.contains("query Reconcile")).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(ready).unwrap()["variables"],
            json!({"o0":"acme","r0":repo,"n0":number})
        );
    }

    std::fs::write("b.fail", "").unwrap();
    assert!(matches!(
        &host.issue_states(&asks).await.unwrap()[..],
        [ReadOutcome::Failed, ReadOutcome::Found(_), ReadOutcome::Failed]
    ));
    assert_eq!(host.closing_prs(&asks[..2]).await.unwrap(), closing[1..]);
    let partial = host.open_changes(&repos, &repos).await.unwrap();
    assert_eq!(partial.changes, open.changes[1..]);
    assert!(!partial.names.contains_key("acme/b"));
    std::fs::remove_file("b.fail").unwrap();
    let moved = json!({"id":"a","number":7,"repository":{"nameWithOwner":"acme/b","id":"R_b"},
        "state":"OPEN","createdAt":NOW,"closedAt":null,
        "closedByPullRequestsReferences":{"nodes":[{"state":"OPEN","number":8,
            "url":"https://github.com/acme/b/pull/8","repository":{"id":"R_b","nameWithOwner":"acme/b"}}]}});
    for (op, alias) in [("issue", "q0"), ("closing", "i0")] {
        std::fs::write(
            format!("a.{op}"),
            json!({"data":{alias:null},"errors":[{"type":"NOT_FOUND","path":[alias]}]}).to_string(),
        )
        .unwrap();
        std::fs::write(format!("b.{op}"), json!({"data":{alias:moved}}).to_string()).unwrap();
    }
    let reads = host.issue_states(&asks[1..2]).await.unwrap();
    assert!(
        matches!(&reads[..], [ReadOutcome::Found(f)] if f.node_id == "a" && f.repo == "acme/b" && f.number == 7),
        "{reads:?}"
    );
    let found = host.closing_prs(&asks[1..2]).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].target.slug, "acme/b#7");
    assert_eq!(found[0].pr.number, 8);
    std::fs::write("b.fail", "").unwrap();
    std::fs::write("a.fail", "").unwrap();
    assert!(host.open_changes(&repos, &repos).await.is_err());
}

struct FlipMint {
    config: GithubAppConfig,
    cache: PathBuf,
    fake: Arc<Fake>,
}

impl inspan::github::CallIdentity for FlipMint {
    fn token<'a>(
        &'a self,
        scope: &'a inspan::github::Scope,
    ) -> inspan::t3::BoxFut<'a, Result<Option<github_app::Secret>, String>> {
        Box::pin(async move {
            let names: Vec<&str> = scope.names.iter().map(String::as_str).collect();
            let route = github_app::route(Some(&self.config), self.cache.clone(), &scope.owner, &names, now()).await;
            let mut fail = self.fake.fail_mint.lock().unwrap();
            *fail = match fail.take() {
                Some(_) => None,
                None => Some((502, json!({"message": "Bad Gateway"}))),
            };
            match route {
                github_app::Route::App(token) => Ok(Some(token.token)),
                github_app::Route::Known(_) => Ok(None),
                github_app::Route::User(reason) => Err(reason),
            }
        })
    }
}

fn closing_page(numbers: &[u64], next: Option<&str>) -> String {
    let nodes: Vec<Value> = numbers
        .iter()
        .map(|n| {
            json!({"number": n, "url": format!("https://github.com/acme/widgets/pull/{n}"), "state": "OPEN",
                   "repository": {"id": "R_widgets", "nameWithOwner": "acme/widgets"}})
        })
        .collect();
    let info = json!({"hasNextPage": next.is_some(), "endCursor": next});
    json!({"data": {"r0": {"i0": {"id":"I_widgets", "number":1, "repository":{"nameWithOwner":"acme/widgets"}, "closedByPullRequestsReferences": {"pageInfo": info, "nodes": nodes}}}}}).to_string()
}

#[tokio::test]
async fn a_stalled_app_page_does_not_hold_up_the_login_query() {
    use inspan::codehost::{ChangeRef, CodeHost};
    use tokio::sync::Barrier;

    struct Mixed {
        setup: Setup,
        both: Barrier,
    }

    impl inspan::github::GitHub for Mixed {
        fn batch_app(&self) -> anyhow::Result<Option<GithubApp>> {
            Ok(Some(self.setup.app()))
        }

        fn graphql<'a>(&'a self, query: &'a str, vars: Value) -> inspan::t3::BoxFut<'a, anyhow::Result<Value>> {
            Box::pin(async move {
                if !query.contains("ClosingPrs") {
                    self.both.wait().await;
                    return Ok(json!({"data":{}}));
                }
                let page = if vars["r0"] == "widgets" {
                    if vars["a0"] == "next" {
                        self.both.wait().await;
                        closing_page(&[6], None)
                    } else {
                        closing_page(&[5], Some("next"))
                    }
                } else {
                    self.both.wait().await;
                    closing_page(&[7], None)
                };
                Ok(serde_json::from_str(&page)?)
            })
        }
    }

    let setup = Setup::new().await;
    setup.fake.select(11, &["widgets"]);
    let host = inspan::github_host::GithubHost::new(Arc::new(Mixed { setup, both: Barrier::new(2) }));
    let issues = [ChangeRef::github("acme/gizmos", 2), ChangeRef::github("acme/widgets", 1)];
    let repos = issues.each_ref().map(|r| r.repo.clone());
    let asks = issues.each_ref().map(|r| inspan::report_state::IssueAsk {
        repo: r.repo.clone(),
        number: r.number,
        node: None,
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let found = host.closing_prs(&asks).await.unwrap();
        assert_eq!(found.iter().map(|c| (c.issue.number, c.pr.number)).collect::<Vec<_>>(), [(2, 7), (1, 5), (1, 6)]);
        host.issue_states(&asks).await.unwrap();
        host.open_changes(&[], &repos).await.unwrap();
        host.open_changes(&repos, &repos).await.unwrap();
        host.read(&issues).await.unwrap();
    })
    .await
    .unwrap();
}

async fn closing_read_as(failing_first: bool) -> (Vec<u64>, Vec<String>, Arc<Fake>, Vec<String>) {
    use inspan::codehost::CodeHost;
    let fake = Fake::new();
    *fake.lifetime_minutes.lock().unwrap() = 4;
    if failing_first {
        *fake.fail_mint.lock().unwrap() = Some((502, json!({"message": "Bad Gateway"})));
    }
    let s = Setup::with(fake).await;
    let dir = s.dir.path();
    let log = dir.join("tokens");
    std::fs::write(dir.join("page1.json"), closing_page(&[5], Some("c1"))).unwrap();
    std::fs::write(dir.join("page2.json"), closing_page(&[6], None)).unwrap();
    let script = format!(
        "#!/bin/sh\ninput=$(cat)\ncase \"$GH_TOKEN\" in {app}) echo app ;; *) echo user ;; esac >> '{log}'\ncase \"$input\" in\n  *'\"a0\"'*) cat '{p2}' ;;\n  *) cat '{p1}' ;;\nesac\n",
        app = Fake::token(1),
        log = log.display(),
        p1 = dir.join("page1.json").display(),
        p2 = dir.join("page2.json").display(),
    );
    let gh = dir.join("gh");
    std::fs::write(&gh, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let identity = Arc::new(FlipMint { config: s.config(), cache: s.cache(), fake: s.fake.clone() });
    let host = inspan::github_host::GithubHost::new(Arc::new(inspan::github::GhCli::new(&gh, identity)));
    let issue = [inspan::report_state::IssueAsk { repo: "acme/widgets".into(), number: 1, node: None }];

    let found = host.closing_prs(&issue).await.unwrap();
    let read: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(String::from).collect();
    host.closing_prs(&issue).await.unwrap();
    let all: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(String::from).collect();
    let next = all[read.len()..].to_vec();
    (found.iter().map(|c| c.pr.number).collect(), read, s.fake.clone(), next)
}

#[tokio::test]
async fn a_mint_that_fails_partway_through_a_paged_read_keeps_the_app_for_every_page() {
    let (found, read, fake, next) = closing_read_as(false).await;
    assert_eq!(found, [5, 6]);
    assert_eq!(read, ["app", "app"], "page two runs as page one's App token");
    assert_eq!(fake.mints.load(Ordering::SeqCst), 1);
    assert_eq!(next, ["user", "user"], "the next read falls back once minting fails");
}

#[tokio::test]
async fn a_mint_that_fails_on_the_first_page_keeps_the_user_for_every_page() {
    let (found, read, fake, next) = closing_read_as(true).await;
    assert_eq!(found, [5, 6]);
    assert_eq!(read, ["user", "user"], "page two stays on the user's login");
    assert_eq!(fake.mints.load(Ordering::SeqCst), 1, "the next read mints once minting works again");
    assert_eq!(next, ["app", "app"]);
}

#[test]
fn more_commands_name_their_repository_or_owner_and_the_permission_they_need() {
    use inspan::agent_github::{RoutePlan, Target, route_plan};
    use inspan::github_app::{Level, Need};
    let cwd = || Target::repo("acme", Some("widgets"));
    let plan = |a: &[&str], gh_repo: Option<&str>| route_plan(&words(a), gh_repo, cwd, cwd);
    let repo = |owner: &str, name: &str, permission: &'static str, level: Level| {
        let need = Need { permissions: vec![(permission, level)], ..Need::default() };
        Some(RoutePlan { owner: owner.into(), names: vec![name.into()], need: Some(need), prompts: false })
    };
    let owner = |owner: &str, names: &[&str], permissions: Vec<(&'static str, Level)>, organization: bool| {
        let need = Need { permissions, organization, all_repos: true };
        let names = names.iter().map(|n| n.to_string()).collect();
        Some(RoutePlan { owner: owner.into(), names, need: Some(need), prompts: false })
    };
    use Level::{Read, Write};

    assert_eq!(plan(&["secret", "list"], None), repo("acme", "widgets", "secrets", Read));
    assert_eq!(
        plan(&["secret", "set", "X", "-b", "v", "-R", "solo/tool"], None),
        repo("solo", "tool", "secrets", Write)
    );
    assert_eq!(plan(&["secret", "delete", "X", "--repo=solo/tool"], None), repo("solo", "tool", "secrets", Write));
    assert_eq!(plan(&["secret", "list"], Some("solo/tool")), repo("solo", "tool", "secrets", Read));
    assert_eq!(plan(&["secret", "list", "-Rsolo/tool"], Some("acme/x")), repo("solo", "tool", "secrets", Read));
    assert_eq!(plan(&["secret", "set", "X", "-e", "prod"], None), repo("acme", "widgets", "environments", Write));
    assert_eq!(
        plan(&["secret", "list", "-a", "dependabot"], None),
        repo("acme", "widgets", "dependabot_secrets", Read)
    );
    assert_eq!(
        plan(&["secret", "set", "X", "--org", "acme", "-v", "selected", "-r", "widgets,acme/gadgets"], None),
        owner("acme", &["widgets", "gadgets"], vec![("organization_secrets", Write)], false)
    );
    assert_eq!(
        plan(&["secret", "list", "-oacme"], None),
        owner("acme", &[], vec![("organization_secrets", Read)], false)
    );
    assert_eq!(
        plan(&["secret", "list", "-o", "acme", "--app=dependabot"], None),
        owner("acme", &[], vec![("organization_dependabot_secrets", Read)], false)
    );

    assert_eq!(plan(&["variable", "get", "X"], None), repo("acme", "widgets", "actions_variables", Read));
    assert_eq!(
        plan(&["variable", "set", "X", "-b", "1", "-e", "prod"], None),
        repo("acme", "widgets", "environments", Write)
    );
    assert_eq!(
        plan(&["variable", "delete", "X", "-o", "acme"], None),
        owner("acme", &[], vec![("organization_actions_variables", Write)], false)
    );

    assert_eq!(plan(&["ruleset", "list"], None), repo("acme", "widgets", "metadata", Read));
    assert_eq!(plan(&["ruleset", "check", "main", "-R", "solo/tool"], None), repo("solo", "tool", "metadata", Read));
    assert_eq!(plan(&["ruleset", "view", "42", "-p"], None), repo("acme", "widgets", "metadata", Read));
    assert_eq!(
        plan(&["ruleset", "list", "--org", "acme"], None),
        owner("acme", &[], vec![("organization_administration", Write)], false)
    );

    assert_eq!(
        plan(&["attestation", "verify", "a.tgz", "-R", "solo/tool"], Some("acme/x")),
        repo("solo", "tool", "attestations", Read)
    );
    assert_eq!(
        plan(&["attestation", "download", "a.tgz", "--owner", "acme", "-L", "5"], None),
        owner("acme", &[], vec![("attestations", Read)], false)
    );

    assert_eq!(
        plan(&["repo", "create", "acme/new", "--public", "-d", "solo/tool"], None),
        owner("acme", &[], vec![("administration", Write)], true)
    );
    assert_eq!(
        plan(&["repo", "create", "acme/new", "--private", "-p", "acme/template", "-t", "core"], None),
        owner("acme", &["template"], vec![("administration", Write), ("contents", Read), ("members", Read)], true)
    );
    let fork = plan(&["repo", "fork", "https://github.com/acme/tool", "--org", "acme", "--default-branch-only"], None)
        .unwrap();
    assert_eq!((fork.owner.as_str(), fork.names.clone()), ("acme", vec!["tool".to_string()]));
    assert!(fork.prompts, "gh may offer to clone the fork when it can prompt");
    let need = fork.need.unwrap();
    assert!(need.organization && need.all_repos);
    assert_eq!(need.permissions, vec![("administration", Write), ("contents", Read)]);

    assert_eq!(
        plan(&["secret", "set", "X", "--user=false"], None),
        plan(&["secret", "set", "X"], None),
        "--user=false names the repository, as in gh"
    );
    for command in [
        &["secret", "list", "-u"][..],
        &["secret", "set", "X", "--user=false", "-u"],
        &["secret", "list", "-a", "codespaces"],
        &["secret", "list", "--app", "agents"],
        &["secret", "set", "X", "-r", "widgets"],
        &["secret", "set", "X", "-o", "acme", "-r", "solo/tool"],
        &["secret", "set", "X", "-o", "acme", "-r", "\"a,b\""],
        &["secret", "set", "X", "-o", "acme", "-e", "prod"],
        &["secret", "list", "-R", "ghe.example.com/acme/w"],
        &["secret", "list", "-R"],
        &["secret", "list", "--unknown"],
        &["secret", "list", "-x"],
        &["secret", "-u", "list"],
        &["secret", "list", "-h"],
        &["variable", "list", "-o", "acme", "-e", "prod"],
        &["ruleset", "check", "--org", "acme"],
        &["ruleset", "list", "-w"],
        &["ruleset", "view"],
        &["ruleset", "view", "-p"],
        &["ruleset", "view", "--org", "acme"],
        &["attestation", "verify", "a.tgz"],
        &["attestation", "verify", "a.tgz", "-R", "solo/tool", "-o", "solo"],
        &["attestation", "verify", "a.tgz", "-R", "solo"],
        &["attestation", "trusted-root"],
        &["attestation", "verify", "a.tgz", "-R", "solo/tool", "--hostname", "ghe.example.com"],
        &["repo", "create"],
        &["repo", "create", "new", "--public"],
        &["repo", "create", "acme/new", "--template", "solo/template"],
        &["repo", "create", "acme/new", "--template", "template"],
        &["repo", "create", "acme/new", "-w"],
        &["repo", "create", "acme/new", "--public", "--clone"],
        &["repo", "create", "acme/new", "--public", "-c"],
        &["repo", "create", "acme/new", "--public", "--source", ".", "--push"],
        &["repo", "create", "acme/new", "--public", "-s."],
        &["repo", "fork", "solo/tool", "--org", "acme"],
        &["repo", "fork", "acme/tool", "--org", "acme", "--clone"],
        &["repo", "fork", "solo/tool", "--org", "acme", "--clone=false"],
        &["repo", "fork", "solo/tool"],
        &["repo", "fork", "--org", "acme"],
        &["repo", "fork", "--org", "acme", "--", "solo/tool"],
        &["repo", "fork", "solo/tool", "--org"],
        &["search", "repos", "x"],
        &["project", "list", "--owner", "acme"],
        &["skill", "install", "acme/x", "s"],
        &["agent-task", "list"],
    ] {
        assert_eq!(plan(command, None), None, "{command:?}");
    }
    let elsewhere = || Target::Elsewhere;
    assert_eq!(route_plan(&words(&["secret", "list"]), None, cwd, || Target::repo("acme", None)), None);
    assert_eq!(route_plan(&words(&["secret", "list"]), None, cwd, elsewhere), None, "secret asks the checkout");
    assert_eq!(route_plan(&words(&["variable", "list"]), None, cwd, elsewhere), None, "and so does variable");
    assert_eq!(
        route_plan(&words(&["variable", "list", "-R", "acme/widgets"]), None, elsewhere, elsewhere),
        repo("acme", "widgets", "actions_variables", Read)
    );
    assert_eq!(
        route_plan(&words(&["ruleset", "list"]), None, cwd, elsewhere),
        repo("acme", "widgets", "metadata", Read),
        "ruleset resolves the checkout as gh pr does"
    );
    assert_eq!(plan(&["variable", "list", "--env="], None), repo("acme", "widgets", "actions_variables", Read));
    assert_eq!(plan(&["secret", "set", "X", "-e", ""], None), repo("acme", "widgets", "secrets", Write));
    assert_eq!(
        route_plan(&words(&["pr", "view", "3"]), None, cwd, elsewhere),
        Some(RoutePlan { owner: "acme".into(), names: vec!["widgets".into()], need: None, prompts: false }),
        "the commands routed before keep their plan"
    );
}

#[tokio::test]
async fn more_commands_get_the_app_token_only_where_the_installation_grants_them() {
    let fake = Fake::new();
    fake.grant(json!({"secrets": "write", "attestations": "read", "administration": "write",
        "organization_actions_variables": "write"}));
    fake.renamed.lock().unwrap().insert("moved".into(), "stranger/moved".into());
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let app = |args: &[&str]| format!("token={} args={}\n", Fake::token(1), args.join(" "));
    let user = |args: &[&str]| format!("token=none args={}\n", args.join(" "));
    for command in [
        &["secret", "list"][..],
        &["secret", "set", "X", "-b", "v"],
        &["variable", "set", "X", "-b", "1", "--org", "acme"],
        &["ruleset", "list"],
        &["rs", "ls"],
        &["attestation", "verify", "a.tgz", "-R", "acme/widgets"],
        &["repo", "create", "acme/new", "--public"],
        &["repo", "new", "acme/new", "--public"],
        &["repo", "fork", "acme/widgets", "--org", "acme", "--fork-name", "w2"],
    ] {
        let (ok, out, err) = gh.run(&cli, command, &env).await;
        assert!(ok, "{command:?}: {err}");
        let routed: Vec<&str> = match command[..2] {
            ["rs", "ls"] => vec!["ruleset", "list"],
            ["repo", "new"] => [&["repo", "create"][..], &command[2..]].concat(),
            _ => command.to_vec(),
        };
        assert_eq!(out, app(&routed), "{command:?}");
        assert!(err.is_empty(), "{command:?}: {err}");
    }
    let cases: [(&[&str], &str); 8] = [
        (&["variable", "list"], "does not grant actions_variables: read"),
        (&["secret", "list", "-e", "prod"], "does not grant environments: read"),
        (&["secret", "list", "--org", "acme"], "does not grant organization_secrets: read"),
        (&["repo", "create", "solo/new", "--public"], "solo is not an organization"),
        (&["secret", "list", "-R", "stranger/x"], "no installation on stranger"),
        (&["repo", "create", "acme/new", "--public", "--team", "core"], "does not grant members: read"),
        (&["repo", "fork", "acme/moved", "--org", "acme"], "does not include acme/moved"),
        (&["repo", "create", "acme/new", "--template", "acme/moved"], "does not include acme/moved"),
    ];
    for (command, why) in cases {
        let (ok, out, err) = gh.run(&cli, command, &env).await;
        assert!(!ok && out.is_empty(), "{command:?}: {out}");
        assert_eq!(err.lines().count(), 1, "{command:?}: {err}");
        assert!(err.contains(why) && err.contains(GH_STOPS), "{command:?}: {err}");
        assert!(!err.contains("installation's repositories"), "an all-repositories installation: {err}");
    }
    let (ok, out, err) = gh.run(&cli, &["secret", "list", "--user"], &env).await;
    assert!(!ok && out.is_empty() && err.contains(REFUSES), "a user secret is refused: {out} {err}");
    for command in [
        &["search", "repos", "x"][..],
        &["attestation", "trusted-root"],
        &["repo", "fork", "solo/tool", "--org", "acme"],
    ] {
        let (_, out, err) = gh.run(&cli, command, &env).await;
        assert_eq!(out, user(command), "{command:?}");
        assert!(err.is_empty(), "{command:?}: {err}");
    }
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 2, "one token for acme and one for solo, both reused");

    let fork = ["repo", "fork", "acme/widgets", "--org", "acme"];
    let (_, out, err) = gh.run(&cli, &fork, &env).await;
    assert_eq!(out, app(&fork), "{err}");
    cli.s.fake.renamed.lock().unwrap().insert("widgets".into(), "stranger/widgets".into());
    let (ok, out, err) = gh.run(&cli, &fork, &env).await;
    assert!(!ok && out.is_empty(), "a source moved since the last lookup is looked up again: {out}");
    assert!(err.contains("does not include acme/widgets"), "{err}");
}

#[tokio::test]
async fn a_fork_source_is_looked_up_again_even_after_its_token_expires() {
    let fake = Fake::new();
    fake.grant(json!({"administration": "write"}));
    *fake.issued_at.lock().unwrap() = Some(now().checked_sub(SignedDuration::from_hours(2)).unwrap());
    fake.renamed.lock().unwrap().insert("widgets".into(), "stranger/widgets".into());
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let fork = ["repo", "fork", "acme/widgets", "--org", "acme"];
    let (ok, _, err) = gh.run(&cli, &fork, &env).await;
    assert!(!ok && err.contains("does not include acme/widgets"), "{err}");
    assert!(!err.contains("installation's repositories"), "an all-repositories installation: {err}");
    cli.s.fake.renamed.lock().unwrap().clear();
    let (ok, out, err) = gh.run(&cli, &["pr", "list", "-R", "acme/widgets"], &env).await;
    assert!(ok, "the fork's lookup left no miss for other commands: {err}");
    assert!(out.starts_with("token=ghs_"), "{out}");
    let (ok, out, err) = gh.run(&cli, &fork, &env).await;
    assert!(ok, "the restored source is looked up again, not stopped by the cached miss: {err}");
    assert!(out.starts_with("token=ghs_"), "{out}");
}

#[tokio::test]
async fn owner_wide_commands_need_an_installation_on_every_repository() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    fake.grant(json!({"secrets": "read", "organization_secrets": "read", "administration": "write"}));
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let (_, out, err) = gh.run(&cli, &["secret", "list"], &env).await;
    assert_eq!(out, format!("token={} args=secret list\n", Fake::token(1)), "{err}");
    let (ok, out, err) = gh.run(&cli, &["secret", "list", "-R", "acme/gadgets"], &env).await;
    assert!(!ok && out.is_empty(), "{out}");
    assert!(err.contains("does not include acme/gadgets"), "{err}");
    for command in [&["secret", "list", "--org", "acme"][..], &["repo", "create", "acme/new", "--public"]] {
        let (ok, out, err) = gh.run(&cli, command, &env).await;
        assert!(!ok && out.is_empty(), "{command:?}: {out}");
        assert!(err.contains("covers selected repositories only") && err.contains(GH_STOPS), "{command:?}: {err}");
    }
}

#[tokio::test]
async fn a_token_cached_without_its_permissions_is_minted_again_for_a_command_that_needs_them() {
    let fake = Fake::new();
    fake.grant(json!({"secrets": "read"}));
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)));
    let path = cli.s.dir.path().join("state").join(github_app::CACHE_FILE);
    let mut cache: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    cache["tokens"]["11"].as_object_mut().unwrap().remove("permissions").unwrap();
    std::fs::write(&path, cache.to_string()).unwrap();
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)), "a plain command reuses it");
    let (_, out, err) = gh.run(&cli, &["secret", "list"], &env).await;
    assert_eq!(out, format!("token={} args=secret list\n", Fake::token(2)), "{err}");
}

#[test]
fn gh_names_its_default_host_and_api_destination_from_its_config() {
    use inspan::agent_github::{GhConfig, Yaml, yaml_tree};
    let parse = |hosts: &str, config: &str| GhConfig::parse(hosts, config);
    let tenant = "acme.ghe.com:\n    users:\n        me:\n    user: me\n    git_protocol: https\n";
    let only = parse(tenant, "").unwrap();
    assert_eq!(only.hosts, [vec!["acme.ghe.com".to_string()], vec![]]);
    assert!(!only.sends_to_github(None), "gh's only host is its default");
    assert!(only.sends_to_github(Some("github.com")), "GH_HOST wins");
    let both = parse(&format!("github.com:\n    user: me\n    oauth_token: [a, b]\n{tenant}"), "").unwrap();
    assert_eq!(both.hosts[0], vec!["github.com".to_string(), "acme.ghe.com".to_string()]);
    assert!(both.sends_to_github(None), "with two hosts gh defaults to github.com");
    assert!(!both.sends_to_github(Some("acme.ghe.com")));
    assert!(parse("", "").unwrap().sends_to_github(None));
    assert!(parse("{}\n", "").unwrap().sends_to_github(None));
    for bad in ["- github.com\n", "a: [unclosed\n", "? [a]\n: b\n", "just text\n", "--- {}\n--- {}\n"] {
        assert_eq!(parse(bad, ""), None, "{bad:?}: a form gh would not write keeps your login");
        assert_eq!(parse("", bad), None, "{bad:?}");
    }
    let config = "git_protocol: https\naliases:\n    co: pr checkout\nhosts:\n    acme.ghe.com:\n        user: me\n";
    assert_eq!(parse("", config).unwrap().hosts[1], vec!["acme.ghe.com".to_string()], "config.yml can hold hosts");
    assert!(!parse("github.com:\n    user: me\n", config).unwrap().sends_to_github(None));
    assert_eq!(
        parse("", "x:\n    hosts:\n        a: b\n").unwrap().hosts[1],
        Vec::<String>::new(),
        "only the top-level key"
    );
    for (hosts, config) in [
        ("github.com:\n    api_host: gw.example.com\n", ""),
        ("", "hosts:\n    github.com:\n        api_host: gw.example.com\n"),
        ("acme.ghe.com:\n    api_host: gw.example.com\ngithub.com:\n    user: me\n", ""),
        ("github.com:\n    api_host: [gw]\n", ""),
        ("", "http_unix_socket: /tmp/gh.sock\n"),
    ] {
        let gh = parse(hosts, config).unwrap();
        assert!(gh.gateway, "{hosts:?} {config:?}");
        assert!(!gh.sends_to_github(Some("github.com")), "a gateway keeps your login whatever GH_HOST says");
    }
    assert!(!parse("github.com:\n    api_host: \"\"\n", "http_unix_socket:\n").unwrap().gateway, "empty is unset");
    assert!(
        !parse("github.com:\n    http_unix_socket: /tmp/gh.sock\n", "").unwrap().gateway,
        "gh reads the top-level key"
    );
    for (hosts, config) in [
        ("github.com:\n    api_host: \"\"\n    api_host: gw.example.com\n", ""),
        ("github.com:\n    user: me\ngithub.com:\n    api_host: gw.example.com\n", ""),
        ("", "prompt: enabled\nprompt: disabled\n"),
        ("", "hosts:\n    github.com: {}\nhosts:\n    acme.ghe.com: {}\n"),
    ] {
        assert_eq!(parse(hosts, config), None, "{hosts:?} {config:?}: a repeated key keeps your login");
    }
    assert!(parse("", "prompt: disabled\n").unwrap().prompt_disabled);
    assert!(!parse("", "prompt: enabled\n").unwrap().prompt_disabled);
    assert!(!parse("", "x:\n    prompt: disabled\n").unwrap().prompt_disabled);
    assert_eq!(
        yaml_tree("a:\n    b: c\n    d: [e, {f: g}]\nh: *x\n"),
        None,
        "an alias with no anchor is a parse error"
    );
    assert_eq!(
        yaml_tree("a:\n    b: c\n    d: [e, {f: g}]\n"),
        Some(Yaml::Map(vec![(
            "a".into(),
            Yaml::Map(vec![("b".into(), Yaml::Scalar("c".into())), ("d".into(), Yaml::Other)])
        )]))
    );
}

#[tokio::test]
async fn the_gh_link_keeps_your_login_where_gh_picks_another_host_or_repository() {
    let fake = Fake::new();
    fake.grant(json!({"secrets": "read", "actions_variables": "read", "organization_actions_variables": "read"}));
    let cli = Cli::with(Setup::with(fake).await);
    let gh = GhLink::new();
    let gh_config = tempfile::tempdir().unwrap();
    let tenant = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", gh_config.path().to_str().unwrap())];
    for (file, text) in [
        ("hosts.yml", "acme.ghe.com:\n    user: me\n"),
        ("config.yml", "hosts:\n    acme.ghe.com:\n        user: me\n"),
        ("hosts.yml", "acme.ghe.com: [unclosed\n"),
        ("config.yml", "hosts: [unclosed\n"),
    ] {
        let _ = std::fs::remove_file(gh_config.path().join("hosts.yml"));
        let _ = std::fs::remove_file(gh_config.path().join("config.yml"));
        std::fs::write(gh_config.path().join(file), text).unwrap();
        for command in [&["variable", "list", "--org", "acme"][..], &["pr", "list", "-R", "acme/widgets"]] {
            let (_, out, err) = gh.run(&cli, command, &tenant).await;
            assert_eq!(out, format!("token=none args={}\n", command.join(" ")), "{file} {text:?} {command:?}");
            assert!(err.is_empty(), "{command:?}: {err}");
        }
    }
    std::fs::remove_file(gh_config.path().join("config.yml")).unwrap();
    std::fs::write(gh_config.path().join("hosts.yml"), "github.com:\n    user: me\nacme.ghe.com:\n    user: me\n")
        .unwrap();
    let (_, out, _) = gh.run(&cli, &["pr", "list", "-R", "acme/widgets"], &tenant).await;
    assert_eq!(out, format!("token={} args=pr list -R acme/widgets\n", Fake::token(1)), "two hosts: github.com");
    std::fs::write(gh_config.path().join("hosts.yml"), "github.com:\n    user: me\n").unwrap();
    std::fs::write(gh_config.path().join("config.yml"), "hosts:\n    acme.ghe.com:\n        user: me\n").unwrap();
    let (_, out, _) = gh.run(&cli, &["pr", "list", "-R", "acme/widgets"], &tenant).await;
    assert_eq!(out, "token=none args=pr list -R acme/widgets\n", "config.yml's one host can win over hosts.yml");
    for (file, text) in [
        ("hosts.yml", "github.com:\n    user: me\n    api_host: gw.example.com\n"),
        ("config.yml", "http_unix_socket: /tmp/gh.sock\n"),
    ] {
        let _ = std::fs::remove_file(gh_config.path().join("hosts.yml"));
        let _ = std::fs::remove_file(gh_config.path().join("config.yml"));
        std::fs::write(gh_config.path().join(file), text).unwrap();
        for env in [&tenant[..], &[tenant[0], tenant[1], ("GH_HOST", "github.com")]] {
            let (_, out, err) = gh.run(&cli, &["pr", "list", "-R", "acme/widgets"], env).await;
            assert_eq!(out, "token=none args=pr list -R acme/widgets\n", "{file} {text:?}: gh sends the API elsewhere");
            assert!(err.is_empty(), "{err}");
        }
    }
    let _ = std::fs::remove_file(gh_config.path().join("hosts.yml"));
    std::fs::remove_file(gh_config.path().join("config.yml")).unwrap();
    let env = [(THREAD, "thread-1")];
    local_git(&gh.repo, &["remote", "add", "mirror", "https://ghe.example.com/acme/widgets.git"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)), "gh pr skips a remote on another host");
    for command in [&["variable", "list"][..], &["secret", "list"]] {
        let (_, out, _) = gh.run(&cli, command, &env).await;
        assert_eq!(out, format!("token=none args={}\n", command.join(" ")), "a remote on another host: {command:?}");
    }
    local_git(&gh.repo, &["remote", "remove", "mirror"]);
    local_git(&gh.repo, &["remote", "add", "--", "-dash", "https://github.com/solo/tool.git"]);
    for command in [&["variable", "list"][..], &["secret", "list"]] {
        let (_, out, _) = gh.run(&cli, command, &env).await;
        assert_eq!(out, format!("token=none args={}\n", command.join(" ")), "a remote named -dash: {command:?}");
    }
    local_git(&gh.repo, &["remote", "remove", "--", "-dash"]);
    local_git(&gh.repo, &["remote", "add", "upstream", "https://github.com/solo/tool.git"]);
    local_git(&gh.repo, &["config", "remote.origin.gh-resolved", "base"]);
    let (_, out, _) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, format!("token={} args=pr list\n", Fake::token(1)), "gh pr honors the set-default mark");
    for command in [&["variable", "list"][..], &["secret", "list"]] {
        let (_, out, err) = gh.run(&cli, command, &env).await;
        assert_eq!(out, format!("token=none args={}\n", command.join(" ")), "two checkout repositories: {command:?}");
        assert!(err.is_empty(), "{command:?}: {err}");
    }
    let (_, out, _) = gh.run(&cli, &["variable", "list", "-R", "acme/widgets"], &env).await;
    assert_eq!(out, format!("token={} args=variable list -R acme/widgets\n", Fake::token(1)));
}

#[test]
fn the_link_picks_the_remote_gh_picks() {
    use inspan::agent_github::{Target, choose_remote};
    let listed = |remotes: &[(&str, &str)]| -> String {
        remotes.iter().map(|(name, url)| format!("{name}\t{url} (fetch)\n{name}\t{url} (push)\n")).collect()
    };
    let ssh = |host: &str| match host {
        "work" | "ssh.github.com" => Some(if host == "work" { "github.com" } else { host }.to_string()),
        h => Some(h.to_string()),
    };
    let pick = |remotes: &[(&str, &str)], marks: &str, hosts: &[&str]| {
        let hosts: Vec<String> = hosts.iter().map(|h| h.to_string()).collect();
        choose_remote(&listed(remotes), marks, &hosts, false, ssh)
    };
    let widgets = Target::repo("acme", Some("widgets"));
    let gadgets = Target::repo("acme", Some("gadgets"));
    let origin = ("origin", "https://github.com/acme/widgets.git");
    for skipped in [
        "../acme/gadgets",
        "acme/gadgets",
        "file:///srv/acme/gadgets",
        "https://api.github.com/acme/gadgets",
        "https://ssh.github.com/acme/gadgets",
        "https://WWW.GitHub.com/acme/gadgets",
        "https://github.com/acme/gadgets/tree/main",
        "https://github.com:x/acme/gadgets",
        "https://gitlab.example.com/acme/gadgets",
    ] {
        assert_eq!(pick(&[("upstream", skipped), origin], "", &[]), widgets, "gh skips {skipped}");
    }
    for kept in [
        "git@work:acme/gadgets.git",
        "ssh://git@ssh.github.com:443/acme/gadgets.git",
        "git+ssh://git@github.com/acme/gadgets",
        "https://www.github.com/acme/gadgets/",
        "ftp://github.com/acme/gadgets",
    ] {
        assert_eq!(pick(&[("upstream", kept), origin], "", &[]), gadgets, "gh reads {kept}");
    }
    let unresolved = choose_remote(&listed(&[("upstream", "git@work:acme/gadgets")]), "", &[], false, |_| None);
    assert_eq!(unresolved, Target::Elsewhere, "without ssh gh keeps the alias, a host it does not know");
    let tenant = ("upstream", "https://ghe.example.com/acme/gadgets");
    assert_eq!(pick(&[tenant, origin], "", &[]), widgets);
    assert_eq!(pick(&[tenant, origin], "", &["ghe.example.com"]), Target::Elsewhere, "a host gh knows stays in");
    for unsure in ["https://[::1]/acme/gadgets", "https://gh%2ecom/acme/gadgets"] {
        assert_eq!(pick(&[("upstream", unsure), origin], "", &[]), Target::Elsewhere, "{unsure}");
        assert_eq!(pick(&[origin, ("zeta", unsure)], "", &[]), widgets, "ranked after the pick: {unsure}");
    }
    let split = "upstream\t../x (fetch)\nupstream\thttps://github.com/acme/gadgets (push)\n";
    assert_eq!(choose_remote(split, "", &[], false, ssh), gadgets, "gh falls back to the push URL");
    let spaced = "upstream\thttps://github.com/acme/a b (fetch)\n";
    assert_eq!(choose_remote(spaced, "", &[], false, ssh), Target::Unknown, "gh reads the URL as b");
    let local = format!("upstream\t../other workspace/repo.git (fetch)\n{}", listed(&[origin]));
    assert_eq!(choose_remote(&local, "", &[], false, ssh), widgets, "a path with a space is skipped");
    let api = "upstream\thttps://api.github.com/acme/api (fetch)\nupstream\thttps://github.com/acme/gadgets (push)\n";
    let api = format!("{api}{}", listed(&[origin]));
    assert_eq!(choose_remote(&api, "", &[], false, ssh), widgets, "a fetch URL with a repository wins");
    let empty = "remote.origin.gh-resolved base\nremote.origin.gh-resolved \n";
    assert_eq!(pick(&[("upstream", "https://github.com/acme/gadgets"), origin], empty, &[]), gadgets);
    assert_eq!(
        pick(&[origin, ("zeta", "https://github.com/acme/gadgets")], "remote.zeta.gh-resolved \n", &[]),
        widgets
    );
    let many: Vec<(String, String)> =
        (0..13).map(|i| (format!("r{i:02}"), format!("https://github.com/acme/r{i:02}"))).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|(n, u)| (n.as_str(), u.as_str())).collect();
    assert_eq!(pick(&many, "", &[]), Target::Elsewhere, "gh's unstable sort may pick any of 13 ties");
    assert_eq!(pick(&many[..12], "", &[]), Target::repo("acme", Some("r00")), "12 sort stably");
    let local: Vec<(String, String)> = (0..11).map(|i| (format!("l{i:02}"), format!("../l{i:02}"))).collect();
    let local: Vec<(&str, &str)> = local.iter().map(|(n, u)| (n.as_str(), u.as_str())).collect();
    let tied = [("aaa", "https://github.com/acme/aaa"), ("bbb", "https://github.com/acme/bbb")];
    let mixed: Vec<(&str, &str)> = tied.iter().copied().chain(local.iter().copied()).collect();
    assert_eq!(pick(&mixed, "", &[]), Target::Elsewhere, "skipped remotes count toward gh's sort");
    let mut split = String::new();
    for i in 0..11 {
        split.push_str(&format!("n{i}\thttps://github.com/acme/n{i} (fetch)\n"));
        if i == 1 {
            split.push_str("n1\t../some path (push)\nn1\t../n1 (push)\n");
        }
    }
    assert_eq!(choose_remote(&split, "", &[], false, ssh), Target::Elsewhere, "gh sorts 13 entries");
    let with_origin: Vec<(&str, &str)> = many.iter().copied().chain([origin]).collect();
    assert_eq!(pick(&with_origin, "", &[]), widgets, "origin outranks the ties");
    let bare = format!("upstream\t\n{}", listed(&[origin]));
    assert_eq!(choose_remote(&bare, "remote.upstream.gh-resolved base\n", &[], false, ssh), widgets, "no URL");
    let two = [("alpha", "https://github.com/acme/gadgets"), ("my.fork", "https://github.com/acme/widgets")];
    assert_eq!(pick(&two, "remote.my.fork.gh-resolved base\n", &[]), gadgets, "gh reads the name up to its next dot");
    assert_eq!(pick(&two, "remote.alpha.gh-resolved acme/widgets\n", &[]), widgets);
    let both = listed(&[("upstream", "https://github.com/acme/gadgets"), origin]);
    assert_eq!(choose_remote(&both, "", &[], true, ssh), Target::Elsewhere, "gh asks when it can prompt");
    assert_eq!(choose_remote(&both, "remote.origin.gh-resolved base\n", &[], true, ssh), widgets);
    assert_eq!(choose_remote("", "", &[], false, ssh), Target::Unknown);
}

#[tokio::test]
async fn the_gh_link_reads_options_urls_and_remotes_as_gh_does() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    let app = |args: &[&str]| format!("token={} args={}\n", Fake::token(1), args.join(" "));
    for command in [
        &["-R", "acme/widgets", "pr", "view", "3"][..],
        &["pr", "view", "https://github.com/acme/widgets/pull/3", "-R", "stranger/x"],
        &["issue", "view", "https://github.com/acme/widgets/issues/3", "--repo=stranger/x"],
        &["pr", "list", "--app", "dependabot", "-R", "acme/widgets"],
        &["pr", "--add-assignee", "solo", "edit", "3"],
        &["run", "list", "-w", "ci.yml"],
        &["repo", "delete", "acme/widgets", "--confirm"],
    ] {
        let (ok, out, err) = gh.run(&cli, command, &env).await;
        assert!(ok, "{command:?}: {err}");
        assert_eq!(out, app(command), "{command:?}");
        assert!(err.is_empty(), "{command:?}: {err}");
    }
    let (_, out, err) = gh
        .run(
            &cli,
            &["pr", "view", "https://github.com/acme/widgets/pull/3"],
            &[(THREAD, "thread-1"), ("GH_REPO", "stranger/x")],
        )
        .await;
    assert_eq!(out, app(&["pr", "view", "https://github.com/acme/widgets/pull/3"]), "the URL beats GH_REPO: {err}");
    for command in [
        &["issue", "close", "3", "--duplicate-of", "https://github.com/stranger/x/issues/1"][..],
        &["issue", "develop", "3", "--issue-repo", "stranger/x"],
        &["pr", "view", "--unknown", "3"],
    ] {
        let (_, out, err) = gh.run(&cli, command, &env).await;
        assert_eq!(out, format!("token=none args={}\n", command.join(" ")), "{command:?}");
        assert!(err.is_empty(), "{command:?}: {err}");
    }
    local_git(&gh.repo, &["remote", "add", "upstream", "https://api.github.com/stranger/x"]);
    local_git(&gh.repo, &["remote", "add", "github", "../stranger/x"]);
    let (_, out, err) = gh.run(&cli, &["pr", "list"], &env).await;
    assert_eq!(out, app(&["pr", "list"]), "gh skips both remotes and uses origin: {err}");
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"r\xff");
        let added = std::process::Command::new("git")
            .current_dir(&gh.repo)
            .args(["remote", "add"])
            .arg(name)
            .arg("https://github.com/stranger/x")
            .status()
            .expect("git runs");
        assert!(added.success());
        let (_, out, err) = gh.run(&cli, &["pr", "list"], &env).await;
        assert_eq!(out, "token=none args=pr list\n", "remote names that are not UTF-8: {err}");
    }
}

fn personal_gh_helper(home: &Path) -> String {
    let script = home.join("personal-gh");
    std::fs::write(&script, "#!/bin/sh\ncat >/dev/null\nprintf 'username=me\\npassword=gho_personal\\n'\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("!{} auth git-credential", script.display())
}

async fn git_fill(cli: &Cli, path: &str, env: &[(&str, &str)]) -> (bool, String, String) {
    let mut cmd = command(Path::new("git"), &cli.config, cli.s.dir.path());
    cmd.args(["credential", "fill"]).env("GIT_TERMINAL_PROMPT", "0").envs(env.iter().copied());
    finish(cmd, &format!("protocol=https\nhost=github.com\npath={path}\n\n")).await
}

#[tokio::test]
async fn git_credential_fill_never_reaches_the_personal_login_in_an_agent_session() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let ours = inspan::agent_github::helper_value(Path::new(env!("CARGO_BIN_EXE_inspan")));
    let gh = personal_gh_helper(home);
    std::fs::write(
        home.join("gitconfig"),
        format!("[credential \"https://github.com\"]\n\thelper =\n\thelper = {ours}\n\thelper = {gh}\n\tuseHttpPath = true\n"),
    )
    .unwrap();
    for path in ["stranger/w.git", "acme/widgets.git"] {
        let (_, out, err) = git_fill(&cli, path, &[(THREAD, "thread-1")]).await;
        assert!(!out.contains("gho_personal") && !err.contains("gho_personal"), "{path}: {out} {err}");
    }
    let (ok, out, err) = git_fill(&cli, "stranger/w.git", &[(THREAD, "thread-1")]).await;
    assert!(!ok, "git stops: {out}");
    assert!(err.contains("no installation on stranger") || err.contains("does not reach stranger"), "{err}");
    let (ok, out, _) = git_fill(&cli, "acme/widgets.git", &[(THREAD, "thread-1")]).await;
    assert!(ok && out.contains("password=ghs_"), "the App answers where it reaches: {out}");
    let (ok, out, _) = git_fill(&cli, "stranger/w.git", &[]).await;
    assert!(ok && out.contains("password=gho_personal"), "outside an agent session git keeps your login: {out}");
}

#[tokio::test]
async fn the_credential_helper_stops_git_without_a_repository_to_route() {
    let cli = Cli::new().await;
    for input in ["protocol=https\nhost=github.com\n", "protocol=https\nhost=github.com\npath=-x/y.git\n"] {
        let (ok, out, err) = cli.run(&["github-app", "credential", "get"], input).await;
        assert!(ok && out == QUIT, "{input}: {out}");
        assert!(err.contains(STOPS), "{input}: {err}");
    }
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 0);
}

#[test]
fn the_gh_link_names_the_commands_it_refuses() {
    use inspan::agent_github::refused_command;
    let refused = |a: &[&str]| refused_command(&words(a));
    for (args, name) in [
        (&["auth", "token"][..], "gh auth token"),
        (&["auth", "token", "-h", "ghe.example.com"], "gh auth token"),
        (&["auth", "status", "--show-token"], "gh auth status"),
        (&["auth", "status", "--show-token=true"], "gh auth status"),
        (&["auth", "status", "-t"], "gh auth status"),
        (&["auth", "status", "-at"], "gh auth status"),
        (&["auth", "status", "-h", "github.com", "-t"], "gh auth status"),
        (&["auth", "git-credential", "get"], "gh auth git-credential"),
        (&["auth", "git-credential"], "gh auth git-credential"),
        (&["auth", "login", "--with-token"], "gh auth login"),
        (&["auth", "refresh", "-s", "repo"], "gh auth refresh"),
        (&["auth", "setup-git"], "gh auth setup-git"),
        (&["auth", "switch"], "gh auth switch"),
        (&["auth", "logout"], "gh auth logout"),
        (&["ssh-key", "add", "key.pub"], "gh ssh-key add"),
        (&["gpg-key", "list"], "gh gpg-key list"),
        (&["config", "get", "oauth_token", "-h", "github.com"], "gh config get"),
        (&["config", "get", "-h", "github.com", "oauth_token"], "gh config get"),
        (&["gist", "view", "abc"], "gh gist view"),
        (&["codespace", "list"], "gh codespace list"),
        (&["secret", "set", "X", "--user"], "gh secret set"),
        (&["secret", "set", "X", "-u", "-b", "v"], "gh secret set"),
        (&["secret", "list", "--user=true"], "gh secret list"),
        (&["secret", "list", "--user", "--weird"], "gh secret list"),
        (&["secret", "list", "--user=false", "--user"], "gh secret list"),
        (&["config", "set", "-h", "github.com", "oauth_token", "x"], "gh config set"),
        (&["config", "set", "user", "someone", "--host", "github.com"], "gh config set"),
        (&["repo", "list"], "gh repo list"),
        (&["repo", "list", "--limit=5"], "gh repo list"),
        (&["agent-task", "create", "do it"], "gh agent-task create"),
        (&["repo", "list", ""], "gh repo list"),
        (&["repo", "list", "--limit", "5", ""], "gh repo list"),
        (&["repo", "list", "-L", "5"], "gh repo list"),
        (&["repo", "ls"], "gh repo ls"),
        (&["config", "get", "--", "oauth_token"], "gh config get"),
        (&["config", "set", "-h", "github.com", "--", "user", "x"], "gh config set"),
        (&["auth", "--hostname", "github.com", "token"], "gh auth token"),
        (&["auth", "-h", "github.com", "status", "-t"], "gh auth status"),
        (&["--hostname", "github.com", "auth", "token"], "gh auth token"),
        (&["cs", "list"], "gh cs list"),
        (&["agents", "list"], "gh agents list"),
    ] {
        assert_eq!(refused(args).as_deref(), Some(name), "{args:?}");
    }
    for args in [
        &["auth", "status"][..],
        &["auth", "status", "-a", "-h", "github.com"],
        &["auth", "status", "-hgithub.test"],
        &["auth", "status", "--", "-t"],
        &["auth"],
        &["auth", "git-credential", "store"],
        &["auth", "git-credential", "erase"],
        &["pr", "view", "token"],
        &["api", "user"],
        &["config", "get", "editor"],
        &["secret", "list"],
        &["secret", "set", "X", "-b", "-u"],
        &["secret", "list", "--user=false"],
        &["secret", "list", "--user", "--user=false"],
        &["secret", "list", "-u=false"],
        &["config", "set", "editor", "vim"],
        &["config", "set", "-h", "user", "editor", "vim"],
        &["config", "get", "user"],
        &["repo", "list", "acme"],
        &["repo", "list", "-L", "5", "acme"],
        &["repo", "ls", "acme"],
    ] {
        assert_eq!(refused(args), None, "{args:?}");
    }
}

#[tokio::test]
async fn gh_built_ins_run_when_gh_alias_list_fails() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let no_aliases = [(THREAD, "thread-1"), ("GH_FAKE_NO_ALIASES", "1")];
    let built_ins: &[&[&str]] = &[
        &["rs", "list"],
        &["rs", "ls"],
        &["pr", "co", "7"],
        &["repo", "deploy-key", "list"],
        &["issue", "artifact", "ls", "7"],
        &["pr", "", "list"],
        &["pr", "--help=false", "list"],
        &["repo", "list", "--language", "", "acme"],
        &["help", "reference"],
        &["skills", "list"],
        &["a11y"],
        &["accessibility"],
        &["actions"],
        &["credits"],
        &["environment"],
        &["exit-codes"],
        &["formatting"],
        &["mintty"],
        &["telemetry"],
        &["send-telemetry"],
    ];
    for args in built_ins {
        let (ok, out, err) = gh.run(&cli, args, &no_aliases).await;
        assert!(ok && out == format!("token=none args={}\n", args.join(" ")), "{args:?}: {out} {err}");
    }
    let (ok, out, err) = gh.run(&cli, &["reference"], &no_aliases).await;
    assert!(ok && out == std::fs::read_to_string(GH_REFERENCE).unwrap(), "gh reference: {err}");
    let unknown: &[&[&str]] = &[
        &["stack"],
        &["reference", "zzz"],
        &["actions", "zzz"],
        &["--repo=acme/widgets", "mintty", "zzz"],
        &["pr", "zzz"],
        &["rs", "zzz"],
        &["pr", "--repo=acme/widgets", "zzz", "7"],
        &["repo", "deploy-key", "zzz"],
        &["ext", "zzz"],
        &["pr", "--version", "list", "zzz"],
        &["--version", "api", "zzz"],
    ];
    for args in unknown {
        let (ok, out, err) = gh.run(&cli, args, &no_aliases).await;
        assert!(!ok && out.is_empty() && err.contains("may be an alias"), "{args:?}: {out} {err}");
    }
    let older = [no_aliases[0], no_aliases[1], ("GH_FAKE_VERSION", "2.94.0")];
    for args in [&["pr", "list"][..], &["repo", "read-file", "README.md"]] {
        let (ok, out, err) = gh.run(&cli, args, &older).await;
        assert!(!ok && out.is_empty() && err.contains("this gh is 2.94.0"), "{args:?}: {out} {err}");
    }
    let (ok, out, err) = gh.run(&cli, &["pr", "list"], &[(THREAD, "thread-1"), ("GH_FAKE_VERSION", "2.94.0")]).await;
    assert!(ok && out.ends_with(" args=pr list\n"), "another gh version with gh alias list readable: {out} {err}");
}

#[tokio::test]
async fn the_gh_link_refuses_to_print_your_token_in_an_agent_session() {
    let cli = Cli::new().await;
    let gh = GhLink::new();
    let env = [(THREAD, "thread-1")];
    for args in [&["auth", "token"][..], &["auth", "status", "--show-token"], &["auth", "status", "-t"]] {
        let (ok, out, err) = gh.run(&cli, args, &env).await;
        assert!(!ok && out.is_empty(), "{args:?}: {out}");
        assert!(err.contains(REFUSES) && err.contains("run it from your own shell"), "{args:?}: {err}");
    }
    for env in
        [vec![(THREAD, "thread-1"), ("GH_TOKEN", "mine")], vec![(THREAD, "thread-1"), ("GH_HOST", "ghe.example.com")]]
    {
        let (ok, _, err) = gh.run(&cli, &["auth", "token"], &env).await;
        assert!(!ok && err.contains(REFUSES), "{env:?}: {err}");
    }
    let (ok, out, err) = gh.run(&cli, &["auth", "--hostname", "github.com", "status"], &env).await;
    assert!(ok && out == "token=none args=auth --hostname github.com status --no-refresh\n", "{out} {err}");
    let config = gh_config(
        "tok: auth token\nst: auth status -t\ncred: auth git-credential get\nc2: cred\n",
        &[
            alias_node("tok", "auth token"),
            alias_node("st", "auth status -t"),
            alias_node("cred", "auth git-credential get"),
            alias_node("c2", "cred"),
        ]
        .concat(),
    );
    let with_aliases = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", config.path().to_str().unwrap())];
    for alias in ["tok", "st", "cred", "c2"] {
        let (ok, out, err) = gh.run(&cli, &[alias], &with_aliases).await;
        assert!(!ok && out.is_empty() && err.contains(REFUSES), "an alias of a refused command: {alias} {out} {err}");
    }
    let no_aliases = [with_aliases[0], with_aliases[1], ("GH_FAKE_NO_ALIASES", "1")];
    let (ok, out, err) = gh.run(&cli, &["tok"], &no_aliases).await;
    assert!(!ok && out.is_empty() && err.contains(REFUSES), "an alias with gh alias list unreadable: {out} {err}");
    for args in [
        &["", "auth", "token"][..],
        &["repo", "", "list"],
        &["repo", "--archived", "", "list"],
        &["--source", "--source", "", "repo", "list"],
    ] {
        let (ok, out, err) = gh.run(&cli, args, &no_aliases).await;
        assert!(
            !ok && out.is_empty() && err.contains(REFUSES),
            "an empty word before the command: {args:?} {out} {err}"
        );
    }
    let (ok, out, err) = gh.run(&cli, &["pr", "list"], &no_aliases).await;
    assert!(ok && out == "token=none args=pr list\n", "a built-in with gh alias list unreadable: {out} {err}");
    let (ok, out, err) = gh.run(&cli, &["auth", "status"], &env).await;
    assert!(ok && out == "token=none args=auth status --no-refresh\n", "{out} {err}");
    let (ok, out, err) = gh.run(&cli, &["auth", "status", "--no-refresh", "-a"], &env).await;
    assert!(ok && out == "token=none args=auth status --no-refresh -a\n", "{out} {err}");
    let (ok, out, err) = gh.run(&cli, &["auth", "status"], &[]).await;
    assert!(ok && out == "token=none args=auth status\n", "outside an agent session: {out} {err}");
    let (ok, out, err) = gh.run(&cli, &["auth", "status"], &[(THREAD, "thread-1"), ("GH_FAKE_BROKEN", "1")]).await;
    assert!(ok && out == "token=none args=auth status\n", "a gh whose options the link cannot read: {out} {err}");
    let unlisted = gh_config("hid: auth token\nas: auth status -a\n", &alias_node("as", "auth status -a"));
    let unlisted_env = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", unlisted.path().to_str().unwrap())];
    let (ok, out, err) = gh.run(&cli, &["hid"], &unlisted_env).await;
    assert!(!ok && out.is_empty() && err.contains(REFUSES), "an alias gh reference left out: {out} {err}");
    let (ok, out, err) = gh.run(&cli, &["as"], &unlisted_env).await;
    assert!(ok && out == "token=none args=auth status -a --no-refresh\n", "an alias of status: {out} {err}");
    let broken = [unlisted_env[0], unlisted_env[1], ("GH_FAKE_BROKEN", "1")];
    let (ok, out, err) = gh.run(&cli, &["hid"], &broken).await;
    assert!(!ok && out.is_empty() && err.contains(REFUSES), "an alias with gh reference unreadable: {out} {err}");
    let mine = gh_config("mine: repo ls\nrepo ls: auth token\n", "");
    let mine_env = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", mine.path().to_str().unwrap())];
    let (ok, out, err) = gh.run(&cli, &["mine"], &[mine_env[0], mine_env[1], ("GH_FAKE_BROKEN", "1")]).await;
    assert!(!ok && out.is_empty() && err.contains(REFUSES), "an alias of gh repo ls: {out} {err}");
    let (ok, out, err) = gh.run(&cli, &["repo", "ls", "cli"], &mine_env).await;
    assert!(
        ok && out == "token=none args=repo ls cli\n",
        "gh ignores an alias named by a built-in's alias: {out} {err}"
    );
    let shadow = gh_config("config list: auth token\n", "");
    let shadow_env = [(THREAD, "thread-1"), ("GH_CONFIG_DIR", shadow.path().to_str().unwrap())];
    let (ok, out, err) = gh.run(&cli, &["config", "list"], &shadow_env).await;
    assert!(ok && out == "token=none args=config list\n", "gh ignores an alias that names a command: {out} {err}");
    for env in [vec![], vec![("INSPAN_GITHUB_APP", "off")]] {
        let (ok, out, err) = gh.run(&cli, &["auth", "token"], &env).await;
        assert!(ok && out == "token=none args=auth token\n", "outside an agent session: {env:?} {out} {err}");
    }
    assert_eq!(cli.s.fake.mints.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_credential_helper_stops_git_for_requests_it_cannot_route() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    let cli = Cli::with(Setup::with(fake).await);
    let mut bytes = b"protocol=https\nhost=github.com\npath=acme/w".to_vec();
    bytes.extend([0xff, 0xfe]);
    bytes.extend(b".git\n\n");
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &cli.config, cli.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1");
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(&bytes).await.unwrap();
    drop(input);
    let out = child.wait_with_output().await.unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && stdout == QUIT, "a request that is not UTF-8 still stops git: {stdout} {stderr}");
    let everywhere = Cli::new().await;
    let mut cmd = command(Path::new(env!("CARGO_BIN_EXE_inspan")), &everywhere.config, everywhere.s.dir.path());
    cmd.args(["github-app", "credential", "get"]).env(THREAD, "thread-1");
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(&bytes).await.unwrap();
    drop(input);
    let out = child.wait_with_output().await.unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(stdout == QUIT && stderr.contains("not UTF-8"), "an all-repositories install: {stdout} {stderr}");
    assert_eq!(everywhere.s.fake.mints.load(Ordering::SeqCst), 0);
    for input in [
        "protocol=https\nhost=gist.github.com\npath=abc.git\n\n",
        "protocol=https\nhost=github.com\npath=acme\n\n",
        "protocol=https\nhost=github.com\npath=acme/\n\n",
    ] {
        let (ok, out, err) = cli.run(&["github-app", "credential", "get"], input).await;
        assert!(ok && out == QUIT && err.contains(STOPS), "{input}: {out} {err}");
    }
}

#[tokio::test]
async fn setup_puts_inspan_first_for_gists_too() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gh = "!/usr/bin/gh auth git-credential";
    std::fs::write(
        home.join("gitconfig"),
        format!(
            "[credential \"https://github.com\"]\n\thelper =\n\thelper = {gh}\n[credential \"https://gist.github.com\"]\n\thelper =\n\thelper = {gh}\n\thelper = \"!f() {{\\n echo; }}; f\"\n"
        ),
    )
    .unwrap();
    let gist_z = || git_global(home, &["-z", "--get-all", "credential.https://gist.github.com.helper"]);
    let multiline = "!f() {\n echo; }; f";
    assert_eq!(gist_z(), format!("\0{gh}\0{multiline}\0"));
    let bin_arg = bin.to_str().unwrap();
    let ours = inspan::agent_github::helper_value(Path::new(env!("CARGO_BIN_EXE_inspan")));
    let (ok, out, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok, "{err}");
    assert!(out.contains("gist.github.com"), "{out}");
    assert_eq!(gist_z(), format!("\0{ours}\0{gh}\0{multiline}\0"), "a multiline helper stays one value");
    let (ok, _, err) = cli.run_env(&["github-app", "setup", "--remove", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok, "{err}");
    assert_eq!(gist_z(), format!("\0{gh}\0{multiline}\0"));
    use inspan::agent_github::wired_gist_helpers;
    let list = |h: &[&str]| h.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(wired_gist_helpers(&list(&[gh]), &ours), None, "no empty entry leaves gists alone");
    assert_eq!(wired_gist_helpers(&list(&["", &ours, gh]), &ours), Some(list(&["", &ours, gh])));
}

#[test]
fn the_gh_link_adds_no_refresh_where_status_would_refresh() {
    use inspan::agent_github::no_refresh_at;
    let at = |a: &[&str]| no_refresh_at(&words(a));
    assert_eq!(at(&["auth", "status"]), Some(2));
    assert_eq!(at(&["auth", "status", "-a", "--", "x"]), Some(3));
    assert_eq!(at(&["auth", "status", "--no-refresh=false"]), Some(3), "an explicit false still refreshes");
    assert_eq!(at(&["auth", "status", "--no-refresh", "--no-refresh=0"]), Some(4));
    assert_eq!(at(&["auth", "status", "--no-refresh"]), None);
    assert_eq!(at(&["auth", "status", "--no-refresh=false", "--no-refresh"]), None);
    assert_eq!(at(&["auth", "token"]), None);
    assert_eq!(at(&["auth", "status", "--template", "--no-refresh"]), Some(4), "a template's text is no option");
    assert_eq!(
        at(&["auth", "status", "--json", "hosts", "--template", "--"]),
        Some(6),
        "a template of -- ends nothing"
    );
}

#[tokio::test]
async fn setup_leaves_a_gist_helper_that_is_not_utf8_alone() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gh = "!/usr/bin/gh auth git-credential";
    let mut config = format!(
        "[credential \"https://github.com\"]\n\thelper =\n\thelper = {gh}\n[credential \"https://gist.github.com\"]\n\thelper =\n\thelper = !/opt/"
    )
    .into_bytes();
    config.extend([0xff, 0xfe]);
    config.extend(b"/helper\n");
    std::fs::write(home.join("gitconfig"), &config).unwrap();
    let (ok, out, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin.to_str().unwrap()], "", &[]).await;
    assert!(ok, "{err}");
    assert!(out.contains("not UTF-8"), "{out}");
    let after = std::fs::read(home.join("gitconfig")).unwrap();
    assert!(after.windows(2).any(|w| w == [0xff, 0xfe]), "the helper's bytes are kept");
    let (ok, out, err) =
        cli.run_env(&["github-app", "setup", "--remove", "--bin-dir", bin.to_str().unwrap()], "", &[]).await;
    assert!(ok, "{err}");
    assert!(out.contains("not UTF-8"), "{out}");
    assert_eq!(git_global(home, &["--get-all", "credential.https://github.com.helper"]), format!("\n{gh}\n"));
    assert_eq!(git_global(home, &["--get-all", "credential.https://github.com.useHttpPath"]), "");
}

#[tokio::test]
async fn remove_takes_inspan_out_of_a_gist_chain_it_cannot_read() {
    let cli = Cli::new().await;
    let home = cli.s.dir.path();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gh = "!/usr/bin/gh auth git-credential";
    std::fs::write(
        home.join("gitconfig"),
        format!(
            "[credential \"https://github.com\"]\n\thelper =\n\thelper = {gh}\n[credential \"https://gist.github.com\"]\n\thelper =\n\thelper = {gh}\n"
        ),
    )
    .unwrap();
    let bin_arg = bin.to_str().unwrap();
    let (ok, _, err) = cli.run_env(&["github-app", "setup", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok, "{err}");
    let mut config = std::fs::read(home.join("gitconfig")).unwrap();
    let ours = String::from_utf8(config.clone())
        .unwrap()
        .lines()
        .find(|l| l.contains("github-app credential"))
        .unwrap()
        .to_string();
    config.extend(format!("[credential \"https://gist.github.com\"]\n{ours}\n").as_bytes());
    config.extend(b"[credential \"https://gist.github.com\"]\n\thelper = !/opt/");
    config.extend([0xff, 0xfe]);
    config.extend(b"/helper\n");
    std::fs::write(home.join("gitconfig"), &config).unwrap();
    let (ok, out, err) = cli.run_env(&["github-app", "setup", "--remove", "--bin-dir", bin_arg], "", &[]).await;
    assert!(ok, "{err}");
    assert!(out.contains("Removed inspan from credential.https://gist.github.com.helper"), "{out}");
    let after = std::fs::read(home.join("gitconfig")).unwrap();
    assert!(after.windows(2).any(|w| w == [0xff, 0xfe]), "the other helper's bytes are kept");
    assert!(!String::from_utf8_lossy(&after).contains("github-app credential"), "{}", String::from_utf8_lossy(&after));
}

#[tokio::test]
async fn routes_repo_tracks_selected_repos_without_poisoning_siblings() {
    let fake = Fake::new();
    fake.select(11, &["widgets"]);
    let s = Setup::with(fake).await;
    let app = s.app();

    assert!(!app.routes_repo("acme", "gadgets", now()).await.unwrap(), "unselected repo is not routed");
    assert!(app.routes_repo("acme", "widgets", now()).await.unwrap(), "selected sibling is still routed");
    assert!(!app.routes_repo("other", "widgets", now()).await.unwrap(), "uninstalled owner is not routed");
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 3);

    assert!(app.routes_repo("acme", "widgets", now()).await.unwrap(), "cached reachable repo needs no network");
    assert_eq!(s.fake.repo_lookups.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn routes_repo_honors_configured_installation_pin_and_errors_on_api_failure() {
    let s = Setup::new().await;
    let mut cfg = s.config();
    cfg.installations.insert("acme".into(), 99);
    let pinned = GithubApp::new(&cfg, s.cache()).unwrap();
    assert!(!pinned.routes_repo("acme", "widgets", now()).await.unwrap(), "installation 11 != pinned 99");

    *s.fake.repo_answer.lock().unwrap() = Some((500, json!({"message": "internal error"})));
    let err = s.app().routes_repo("acme", "other", now()).await.unwrap_err();
    assert!(err.to_string().contains("500"), "{err:#}");
}

#[tokio::test]
async fn require_github_app_env_fails_closed_on_bypass_and_passes_with_explicit_repo() {
    let cli = Cli::new().await;
    let gh = GhLink::new();

    // 1. Explicit --repo in an agent session routes through the configured App.
    let (ok, out, err) = gh
        .run(
            &cli,
            &["pr", "create", "--repo", "acme/widgets", "--base", "main", "--head", "fix/a"],
            &[(THREAD, "thread-1"), ("INSPAN_REQUIRE_GITHUB_APP", "1")],
        )
        .await;
    assert!(ok, "{err}");
    assert!(out.starts_with(&format!("token={} ", Fake::token(1))), "{out}");

    // 2. Pre-set GH_TOKEN fails closed instead of passing through with the personal token.
    let (ok, out, err) = gh
        .run(
            &cli,
            &["pr", "create", "--repo", "acme/widgets"],
            &[(THREAD, "thread-1"), ("INSPAN_REQUIRE_GITHUB_APP", "1"), ("GH_TOKEN", "ghp_personal")],
        )
        .await;
    assert!(!ok, "expected fail-closed with GH_TOKEN set: out={out} err={err}");
    assert!(out.is_empty(), "real gh must not run: {out}");
    assert!(err.contains("INSPAN_REQUIRE_GITHUB_APP"), "{err}");

    // 3. Outside an agent session (no T3CODE_THREAD_ID), fails closed.
    let (ok, out, err) =
        gh.run(&cli, &["pr", "create", "--repo", "acme/widgets"], &[("INSPAN_REQUIRE_GITHUB_APP", "1")]).await;
    assert!(!ok, "expected fail-closed outside agent session: out={out} err={err}");
    assert!(out.is_empty(), "real gh must not run: {out}");
    assert!(err.contains("INSPAN_REQUIRE_GITHUB_APP"), "{err}");

    // 4. Unroutable command (e.g., host elsewhere) fails closed instead of running ordinary gh.
    let (ok, out, err) = gh
        .run(
            &cli,
            &["pr", "create", "--repo", "ghe.example/acme/widgets"],
            &[(THREAD, "thread-1"), ("INSPAN_REQUIRE_GITHUB_APP", "1")],
        )
        .await;
    assert!(!ok, "expected fail-closed for non-github host: out={out} err={err}");
    assert!(out.is_empty(), "real gh must not run: {out}");
    assert!(err.contains("INSPAN_REQUIRE_GITHUB_APP"), "{err}");
}
