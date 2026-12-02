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

async fn access_token(State(fake): State<Arc<Fake>>, UrlPath(id): UrlPath<u64>, headers: HeaderMap) -> Response {
    fake.auth.lock().unwrap().push(headers["authorization"].to_str().unwrap().to_string());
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
    (
        StatusCode::CREATED,
        Json(json!({"token": Fake::token(n), "expires_at": iso(expires), "permissions": {}, "installation": id})),
    )
        .into_response()
}

async fn start(fake: Fake) -> (Arc<Fake>, String) {
    let fake = Arc::new(fake);
    let app = Router::new()
        .route("/{kind}/{owner}/installation", get(installation))
        .route("/app/installations/{id}/access_tokens", post(access_token))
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
        run_with(&self.config, self.s.dir.path(), args, stdin).await
    }
}

async fn run_with(config: &Path, home: &Path, args: &[&str], stdin: &str) -> (bool, String, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(args)
        .env("HOME", home)
        .env("INSPAN_CONFIG", config)
        .env("INSPAN_STATE_DIR", home.join("state"))
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("RUST_LOG", "trace")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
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
        ("get", "protocol=https\nhost=github.com\n"),
        ("get", "protocol=https\nhost=github.com\npath=stranger/w.git\n"),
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
async fn a_failed_mint_leaves_git_to_its_other_helpers_without_leaking() {
    let leak = "ghs_ShouldNeverBeShown";
    let fake = Fake::new();
    *fake.fail_mint.lock().unwrap() = Some((403, json!({"message": "Resource not accessible", "token": leak})));
    let cli = Cli::with(Setup::with(fake).await);
    let (ok, out, err) =
        cli.run(&["github-app", "credential", "get"], "protocol=https\nhost=github.com\npath=acme/w.git\n").await;
    assert!(ok);
    assert!(out.is_empty(), "{out}");
    assert!(err.contains("403") && err.contains("falls back"), "{err}");
    assert!(!err.contains(leak), "{err}");
    let (ok, out, err) = cli.run(&["github-app", "token", "--owner", "acme"], "").await;
    assert!(!ok);
    assert!(out.is_empty());
    assert!(!err.contains(leak), "{err}");
}
