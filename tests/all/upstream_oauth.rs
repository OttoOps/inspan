use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::*;
use crate::oauth_server::{self, OauthServer, open};
use inspan::config::Config;
use inspan::server;
use inspan::upstream::fake::{FakeUpstream, tool};
use inspan::upstream::grants::GrantStore;
use inspan::upstream::manager::SignedIn;
use inspan::upstream::oauth::Prompt;
use inspan::upstream::{
    BoxFut, Connector, McpConnector, ResolvedUpstream, SIGN_IN_FORBIDS, ToolDef, Upstream, UpstreamConfig,
    UpstreamError, UpstreamManager, UpstreamState, UpstreamStatus,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const COMMAND: &str = "run `inspan upstream login acme`";

fn entry(name: &str, url: &str, oauth: Value) -> Value {
    json!({"name": name, "transport": "http", "http": {"url": url, "oauth": oauth}, "deny": ["admin_*"], "timeout_ms": 5000})
}

fn manager(dir: &std::path::Path, entries: Vec<Value>) -> Arc<UpstreamManager> {
    let configs: Vec<UpstreamConfig> = entries.into_iter().map(|v| serde_json::from_value(v).unwrap()).collect();
    Arc::new(UpstreamManager::with_grants(configs, Arc::new(McpConnector), GrantStore::under(dir)))
}

struct Rig {
    dir: tempfile::TempDir,
    server: Arc<OauthServer>,
    up: Arc<UpstreamManager>,
}

impl Rig {
    async fn new() -> Rig {
        Rig::with(json!({})).await
    }

    async fn with(oauth: Value) -> Rig {
        let server = oauth_server::start().await;
        let dir = tempfile::tempdir().unwrap();
        let up = manager(dir.path(), vec![entry("acme", &server.url(), oauth)]);
        Rig { dir, server, up }
    }

    async fn signed_in() -> Rig {
        let rig = Rig::new().await;
        let done = rig.login().await.unwrap();
        assert_eq!(done, SignedIn { state: UpstreamState::Ready, tools: 3, error: None });
        rig
    }

    fn restarted(&self) -> Arc<UpstreamManager> {
        manager(self.dir.path(), vec![entry("acme", &self.server.url(), json!({}))])
    }

    async fn login(&self) -> Result<SignedIn, String> {
        login(&self.up, "acme", &self.server).await
    }

    fn grant_path(&self) -> std::path::PathBuf {
        GrantStore::under(self.dir.path()).path("acme").unwrap()
    }

    fn grant(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.grant_path()).unwrap()).unwrap()
    }

    async fn echo(&self) -> Result<Value, UpstreamError> {
        self.up.call("acme", "echo", json!({"a": 1})).await
    }

    fn assert_clean(&self, text: &str) {
        for secret in self.server.secrets().iter().filter(|s| !s.is_empty()) {
            assert!(!text.contains(secret.as_str()), "{secret} in {text}");
        }
    }

    /// One failed sign-in: the upstream needs a login, says why and how, and keeps nothing.
    async fn assert_waits_for_login(&self, why: &str) {
        let status = self.up.status().remove(0);
        let last = status.last_error.clone().unwrap_or_default();
        assert_eq!(status.state, UpstreamState::NeedsAuth, "{last}");
        assert!(last.contains(why), "{why:?} not in {last:?}");
        assert_eq!(last.matches(COMMAND).count(), 1, "{last}");
        self.assert_clean(&serde_json::to_string(&self.up.status()).unwrap());
        assert!(!self.grant_path().exists());
        let hits = self.server.hits().len();
        let e = self.echo().await.unwrap_err();
        assert!(matches!(&e, UpstreamError::NeedsAuth(m) if m.contains(COMMAND)), "{e:?}");
        assert_eq!(self.server.hits().len(), hits, "a call without a sign-in sent a request");
    }
}

async fn login(up: &UpstreamManager, name: &str, server: &OauthServer) -> Result<SignedIn, String> {
    let (tx, rx) = oneshot::channel::<Prompt>();
    let browser = async {
        if let Ok(prompt) = rx.await {
            let (status, page) = server.browse(&prompt.url).await;
            assert_eq!(status, 200, "{page}");
        }
    };
    tokio::join!(up.login(name, move |p| drop(tx.send(p))), browser).0
}

/// Starts a sign-in in the background and returns it with the URL it wants opened.
async fn begin(up: &Arc<UpstreamManager>) -> (tokio::task::JoinHandle<Result<SignedIn, String>>, Prompt) {
    let (tx, rx) = oneshot::channel::<Prompt>();
    let up = up.clone();
    let task = tokio::spawn(async move { up.login("acme", move |p| drop(tx.send(p))).await });
    (task, rx.await.unwrap())
}

#[tokio::test]
async fn nothing_is_sent_before_the_first_sign_in() {
    let rig = Rig::new().await;
    for _ in 0..3 {
        let e = rig.echo().await.unwrap_err();
        assert!(
            matches!(&e, UpstreamError::NeedsAuth(m) if m.contains("not signed in") && m.contains(COMMAND)),
            "{e:?}"
        );
        assert!(rig.up.tools().await.iter().all(|(_, tools)| tools.is_empty()));
        assert!(rig.up.refresh().await.iter().all(|(_, r)| r.is_err()));
        rig.up.tools_for_run(Duration::from_secs(1)).await;
    }
    assert!(rig.server.hits().is_empty(), "{:?}", rig.server.hits());
    let status = rig.up.status().remove(0);
    assert_eq!((status.state, status.retry_at), (UpstreamState::NeedsAuth, None));
}

#[tokio::test]
async fn a_sign_in_connects_filters_tools_and_survives_a_restart() {
    let rig = Rig::new().await;
    rig.echo().await.unwrap_err();
    let done = rig.login().await.unwrap();
    assert_eq!(done, SignedIn { state: UpstreamState::Ready, tools: 3, error: None });
    assert_eq!(rig.echo().await.unwrap(), json!({"echo": {"a": 1}}));
    let denied = rig.up.call("acme", "admin_wipe", json!({})).await.unwrap_err();
    assert!(matches!(denied, UpstreamError::Denied(_)), "{denied:?}");
    let shown = rig.up.redact(rig.up.call("acme", "whoami", json!({})).await.unwrap().to_string());
    assert!(shown.contains("Bearer [redacted]"), "{shown}");

    let asked = rig.server.last("GET /authorize").query;
    assert_eq!(asked["scope"], "read", "the scope of the server's challenge wins over scopes_supported");
    assert_eq!(asked["resource"], rig.server.url());
    assert!(asked["redirect_uri"].starts_with("http://127.0.0.1:"), "{asked:?}");
    let registered: Value = serde_json::from_str(&rig.server.last("POST /register").body).unwrap();
    assert_eq!(registered["redirect_uris"], json!([asked["redirect_uri"]]));
    assert_eq!(registered["token_endpoint_auth_method"], "none");

    let grant = rig.grant();
    assert_eq!(grant["upstream"], "acme");
    assert_eq!(grant["server"], rig.server.url());
    assert_eq!(grant["resource"], rig.server.url());
    assert_eq!(grant["issuer"], rig.server.auth);
    assert_eq!(grant["tokenEndpoint"], format!("{}/token", rig.server.auth));
    assert_eq!(grant["client"]["registered"], true);
    for key in ["accessToken", "refreshToken", "expiresAt", "scope"] {
        assert!(grant[key].is_string(), "{key}: {grant}");
    }

    let sign_ins = rig.server.count("POST /token");
    let again = rig.restarted();
    assert_eq!(again.call("acme", "echo", json!({"b": 2})).await.unwrap(), json!({"echo": {"b": 2}}));
    let shown = again.redact(again.call("acme", "whoami", json!({})).await.unwrap().to_string());
    assert!(shown.contains("Bearer [redacted]"), "{shown}");
    assert_eq!(rig.server.count("POST /token"), sign_ins);
    rig.assert_clean(&shown);
}

#[cfg(unix)]
#[tokio::test]
async fn a_grant_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::signed_in().await;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&rig.grant_path()), 0o600);
    assert_eq!(mode(rig.grant_path().parent().unwrap()), 0o700);
    assert_eq!(std::fs::read_dir(rig.grant_path().parent().unwrap()).unwrap().count(), 1);
}

#[tokio::test]
async fn a_declined_or_refused_sign_in_leaves_one_actionable_status() {
    let rig = Rig::new().await;
    rig.server.change(|s| s.decline = true);
    let e = rig.login().await.unwrap_err();
    assert_eq!(e, "the sign-in was declined in the browser");
    rig.assert_waits_for_login("the sign-in was declined in the browser").await;

    rig.server.change(|s| s.decline = false);
    let echo =
        r#"{"error":"invalid_grant","error_description":"code {code} verifier {verifier}\u0007","hint":"extra"}"#;
    rig.server.canned("POST /token", 400, vec![], echo);
    let e = rig.login().await.unwrap_err();
    assert_eq!(
        e,
        "the token endpoint refused the sign-in (HTTP 400): invalid_grant: code [redacted] verifier [redacted]"
    );
    rig.assert_waits_for_login("invalid_grant").await;

    rig.server.change(|s| s.canned.clear());
    assert_eq!(rig.login().await.unwrap().state, UpstreamState::Ready);
}

#[tokio::test]
async fn a_cancelled_sign_in_closes_its_port_and_leaves_one_actionable_status() {
    let rig = Rig::new().await;
    let (task, prompt) = begin(&rig.up).await;
    let callback = rig.server.approve(&prompt.url).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    rig.assert_waits_for_login("the sign-in was cancelled").await;
    let mut closed = false;
    for _ in 0..50 {
        closed = reqwest::Client::builder().no_proxy().build().unwrap().get(&callback).send().await.is_err();
        if closed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(closed, "the callback port stayed open");
    assert_eq!(rig.server.count("POST /token"), 0);
    assert_eq!(rig.login().await.unwrap().state, UpstreamState::Ready);
}

#[tokio::test]
async fn an_unfinished_sign_in_times_out() {
    let rig = Rig::new().await;
    let (task, prompt) = begin(&rig.up).await;
    assert_eq!(prompt.expires_in, Duration::from_secs(300));
    tokio::time::pause();
    tokio::time::advance(prompt.expires_in + Duration::from_secs(1)).await;
    let e = task.await.unwrap().unwrap_err();
    tokio::time::resume();
    assert_eq!(e, "nobody finished the sign-in within 5 minutes");
    rig.assert_waits_for_login("nobody finished the sign-in within 5 minutes").await;
}

#[tokio::test]
async fn a_failed_second_sign_in_keeps_the_working_connection() {
    let rig = Rig::signed_in().await;
    let grant = rig.grant();
    rig.server.change(|s| s.decline = true);
    rig.login().await.unwrap_err();
    let (task, _) = begin(&rig.up).await;
    task.abort();
    let _ = task.await;
    let status = rig.up.status().remove(0);
    assert_eq!((status.state, status.last_error), (UpstreamState::Ready, None));
    assert_eq!(rig.grant(), grant);
    rig.echo().await.unwrap();
}

#[tokio::test]
async fn a_logout_drops_only_its_own_upstream() {
    let (one, two) = (oauth_server::start().await, oauth_server::start().await);
    let dir = tempfile::tempdir().unwrap();
    let up = manager(dir.path(), vec![entry("acme", &one.url(), json!({})), entry("other", &two.url(), json!({}))]);
    login(&up, "acme", &one).await.unwrap();
    login(&up, "other", &two).await.unwrap();

    assert_eq!(up.logout("acme").await, Ok(true));
    let hits = one.hits().len();
    let e = up.call("acme", "echo", json!({})).await.unwrap_err();
    assert!(matches!(&e, UpstreamError::NeedsAuth(m) if m.contains("signed out") && m.contains(COMMAND)), "{e:?}");
    assert_eq!(one.hits().len(), hits);
    let grants = GrantStore::under(dir.path());
    assert!(!grants.path("acme").unwrap().exists() && grants.path("other").unwrap().exists());
    up.call("other", "echo", json!({})).await.unwrap();
    assert_eq!(up.status()[1].state, UpstreamState::Ready);

    assert_eq!(up.logout("acme").await, Ok(false));
    assert!(up.logout("../other").await.is_err());
    assert_eq!(up.logout("gone").await, Ok(false));
    std::fs::copy(grants.path("other").unwrap(), grants.path("gone").unwrap()).unwrap();
    assert_eq!(up.logout("gone").await, Ok(true));
    up.call("other", "echo", json!({})).await.unwrap();
}

#[tokio::test]
async fn a_logout_stops_a_waiting_sign_in_and_a_running_connect() {
    let rig = Rig::new().await;
    let (task, prompt) = begin(&rig.up).await;
    let callback = rig.server.approve(&prompt.url).await;
    assert_eq!(rig.up.logout("acme").await, Ok(false));
    let _ = reqwest::Client::builder().no_proxy().build().unwrap().get(&callback).send().await;
    let e = task.await.unwrap().unwrap_err();
    assert!(e.contains("stopped by a logout"), "{e}");
    rig.assert_waits_for_login("signed out").await;

    rig.login().await.unwrap();
    let up = rig.restarted();
    rig.server.change(|s| s.mcp_delay = Duration::from_millis(400));
    let hits = rig.server.count("POST /mcp");
    let call = tokio::spawn({
        let up = up.clone();
        async move { up.call("acme", "echo", json!({})).await }
    });
    while rig.server.count("POST /mcp") == hits {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(up.logout("acme").await, Ok(true));
    let e = call.await.unwrap().unwrap_err();
    assert!(e.message().contains("sign-in changed"), "{e:?}");
    assert_eq!(up.status()[0].state, UpstreamState::NeedsAuth);
    assert!(up.status()[0].last_error.as_ref().unwrap().contains("signed out"));
}

#[tokio::test]
async fn revoked_access_waits_for_a_login_without_retries() {
    let rig = Rig::signed_in().await;
    rig.server.revoke();
    let e = rig.echo().await.unwrap_err();
    assert!(matches!(&e, UpstreamError::NeedsAuth(m) if m.contains("HTTP 401") && m.contains(COMMAND)), "{e:?}");
    let hits = rig.server.hits().len();
    for _ in 0..3 {
        rig.echo().await.unwrap_err();
        rig.up.refresh().await;
    }
    assert_eq!(rig.server.hits().len(), hits);
    let status = rig.up.status().remove(0);
    assert_eq!((status.state, status.retry_at), (UpstreamState::NeedsAuth, None));

    let up = rig.restarted();
    up.call("acme", "echo", json!({})).await.unwrap_err();
    let tried = rig.server.hits().len();
    assert_eq!(tried, hits + 1, "a restart tries the saved grant once");
    up.call("acme", "echo", json!({})).await.unwrap_err();
    assert_eq!(rig.server.hits().len(), tried);

    assert_eq!(rig.login().await.unwrap().state, UpstreamState::Ready);
    rig.echo().await.unwrap();
}

#[tokio::test]
async fn expired_access_is_never_sent() {
    let rig = Rig::new().await;
    rig.server.change(|s| s.token = json!({"expires_in": 1}));
    rig.login().await.unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    for up in [rig.up.clone(), rig.restarted()] {
        let hits = rig.server.hits().len();
        let e = up.call("acme", "echo", json!({})).await.unwrap_err();
        assert!(matches!(&e, UpstreamError::NeedsAuth(m) if m.contains("expired") && m.contains(COMMAND)), "{e:?}");
        assert_eq!(rig.server.hits().len(), hits);
    }
}

#[tokio::test]
async fn a_grant_is_never_sent_to_another_url() {
    let rig = Rig::signed_in().await;
    let other = oauth_server::start().await;
    for url in [other.url(), format!("{}?tenant=2", rig.server.url())] {
        let hits = rig.server.hits().len();
        let up = manager(rig.dir.path(), vec![entry("acme", &url, json!({}))]);
        let e = up.call("acme", "echo", json!({})).await.unwrap_err();
        assert!(matches!(&e, UpstreamError::NeedsAuth(m) if m.contains("another server URL")), "{e:?}");
        assert_eq!(rig.server.hits().len(), hits);
    }
    assert!(other.hits().is_empty());

    std::fs::rename(rig.grant_path(), GrantStore::under(rig.dir.path()).path("copied").unwrap()).unwrap();
    let up = manager(rig.dir.path(), vec![entry("copied", &rig.server.url(), json!({}))]);
    let hits = rig.server.hits().len();
    up.call("copied", "echo", json!({})).await.unwrap_err();
    assert_eq!(rig.server.hits().len(), hits);
}

#[tokio::test]
async fn a_broken_grant_file_needs_a_login() {
    let rig = Rig::signed_in().await;
    let version = json!({"version": 99});
    let mut newer = rig.grant();
    newer["version"] = version["version"].clone();
    let mut bad_expiry = rig.grant();
    bad_expiry["expiresAt"] = json!("soon");
    for text in ["", "{}", &newer.to_string(), &bad_expiry.to_string()] {
        std::fs::write(rig.grant_path(), text).unwrap();
        let hits = rig.server.hits().len();
        let e = rig.restarted().call("acme", "echo", json!({})).await.unwrap_err();
        assert!(matches!(&e, UpstreamError::NeedsAuth(m) if m.contains("cannot read") && m.contains(COMMAND)), "{e:?}");
        assert_eq!(rig.server.hits().len(), hits);
        rig.assert_clean(e.message());
    }
}

#[tokio::test]
async fn a_sign_in_from_another_process_is_picked_up() {
    let rig = Rig::new().await;
    rig.echo().await.unwrap_err();
    login(&rig.restarted(), "acme", &rig.server).await.unwrap();
    rig.echo().await.unwrap();
}

#[tokio::test]
async fn hostile_metadata_stops_a_sign_in_before_any_code_or_client_exists() {
    let rig = Rig::new().await;
    let huge = "x".repeat(70 * 1024);
    let cases: Vec<(Value, Value, &str)> = vec![
        (json!({"resource": "https://mcp.example.com/mcp"}), json!({}), "is for another resource"),
        (json!({"resource": null}), json!({}), "is for another resource"),
        (json!({"authorization_servers": []}), json!({}), "names no authorization server"),
        (json!({"authorization_servers": ["http://login.example.com"]}), json!({}), "must use https://"),
        (json!({"authorization_servers": ["https://me:pw@login.example.com"]}), json!({}), "holds a user name"),
        (json!({"authorization_servers": ["file:///etc/passwd"]}), json!({}), "must use https://"),
        (json!({"padding": huge}), json!({}), "over 64 KiB"),
        (json!({}), json!({"issuer": "https://login.example.com"}), "is for another issuer"),
        (json!({}), json!({"issuer": null}), "is for another issuer"),
        (json!({}), json!({"authorization_endpoint": "http://login.example.com/a"}), "must use https://"),
        (json!({}), json!({"authorization_endpoint": "javascript:alert(1)"}), "must use https://"),
        (json!({}), json!({"token_endpoint": "http://login.example.com/t"}), "must use https://"),
        (json!({}), json!({"token_endpoint": null}), "names no authorization or token endpoint"),
        (json!({}), json!({"registration_endpoint": "http://login.example.com/r"}), "must use https://"),
        (json!({}), json!({"registration_endpoint": null}), "http.oauth.client_id"),
        (json!({}), json!({"code_challenge_methods_supported": ["plain"]}), "does not offer PKCE"),
        (json!({}), json!({"code_challenge_methods_supported": null}), "does not offer PKCE"),
        (json!({}), json!({"padding": huge}), "over 64 KiB"),
    ];
    for (resource, issuer, why) in cases {
        rig.server.change(|s| (s.resource, s.issuer) = (resource.clone(), issuer.clone()));
        let e = rig.login().await.unwrap_err();
        assert!(e.contains(why), "{resource} {issuer}: {e}");
        rig.assert_waits_for_login(why).await;
    }
    for line in ["GET /authorize", "POST /register", "POST /token"] {
        assert_eq!(rig.server.count(line), 0, "{line}");
    }
}

#[tokio::test]
async fn sign_in_requests_follow_no_redirect() {
    let lines = [
        "GET /.well-known/oauth-protected-resource/mcp",
        "GET /.well-known/oauth-authorization-server",
        "POST /register",
        "POST /token",
    ];
    for line in lines {
        let rig = Rig::new().await;
        let trap = oauth_server::start().await;
        for status in [302, 307] {
            rig.server.canned(line, status, vec![("location", format!("{}/trap", trap.mcp))], "");
            let e = rig.login().await.unwrap_err();
            assert!(e.contains(&format!("HTTP {status}")), "{line}: {e}");
            rig.assert_waits_for_login(&format!("HTTP {status}")).await;
        }
        assert!(trap.hits().is_empty(), "{line}: {:?}", trap.hits());
    }
}

#[tokio::test]
async fn only_the_answer_to_this_sign_in_counts() {
    let rig = Rig::new().await;
    let (task, prompt) = begin(&rig.up).await;
    let callback = rig.server.approve(&prompt.url).await;
    let mut wrong = reqwest::Url::parse(&callback).unwrap();
    let kept: Vec<(String, String)> =
        wrong.query_pairs().filter(|(k, _)| k != "state").map(|(k, v)| (k.into(), v.into())).collect();
    wrong.query_pairs_mut().clear().extend_pairs(&kept);
    assert_eq!(open(wrong.as_str()).await.0, 400);
    wrong.query_pairs_mut().append_pair("state", "guess");
    assert_eq!(open(wrong.as_str()).await.0, 400);
    assert_eq!(open(&format!("{}?error=access_denied", prompt.redirect_uri)).await.0, 400);
    let by_name = callback.replace("127.0.0.1", "localhost");
    let rebound = reqwest::Client::builder()
        .no_proxy()
        .resolve("localhost", "127.0.0.1:0".parse().unwrap())
        .build()
        .unwrap()
        .get(&by_name)
        .send()
        .await
        .unwrap();
    assert_eq!(rebound.status(), 400);
    assert_eq!(rig.server.count("POST /token"), 0);

    let (status, page) = open(&callback).await;
    assert_eq!(status, 200);
    rig.assert_clean(&page);
    assert_eq!(task.await.unwrap().unwrap().state, UpstreamState::Ready);
}

#[tokio::test]
async fn an_answer_from_another_authorization_server_is_refused() {
    let rig = Rig::new().await;
    for (iss, why) in [("https://login.example.com", "another authorization server"), ("", "does not name")] {
        rig.server.change(|s| s.iss = Some(iss.into()));
        let e = rig.login().await.unwrap_err();
        assert!(e.contains(why), "{e}");
        rig.assert_waits_for_login(why).await;
    }
    assert_eq!(rig.server.count("POST /token"), 0);
    rig.server.change(|s| s.issuer = json!({"authorization_response_iss_parameter_supported": null}));
    assert_eq!(rig.login().await.unwrap().state, UpstreamState::Ready);
}

#[tokio::test]
async fn a_registered_client_uses_its_configured_secret_and_never_saves_it() {
    const SECRET: &str = "configured/secret+4f1b";
    unsafe { std::env::set_var("UPOAUTH_CLIENT_SECRET", SECRET) };
    for (method, var) in [("client_secret_basic", "{basic}"), ("client_secret_post", "{secret}")] {
        let rig = Rig::with(json!({
            "client_id": "acme-inspan", "client_secret": "${env:UPOAUTH_CLIENT_SECRET}", "scopes": ["read", "admin"]
        }))
        .await;
        rig.server.client("acme-inspan", method, SECRET);
        rig.server.change(|s| s.issuer = json!({"token_endpoint_auth_methods_supported": [method]}));
        let body = format!(r#"{{"error":"invalid_client","error_description":"got {var}"}}"#);
        rig.server.canned("POST /token", 401, vec![], &body);
        let e = rig.login().await.unwrap_err();
        assert!(e.ends_with("(HTTP 401): invalid_client: got [redacted]"), "{e}");
        rig.server.change(|s| s.canned.clear());

        assert_eq!(rig.login().await.unwrap().state, UpstreamState::Ready);
        assert_eq!(rig.server.count("POST /register"), 0);
        assert_eq!(rig.server.last("GET /authorize").query["scope"], "read admin");
        let grant = rig.grant();
        assert_eq!(grant["client"], json!({"id": "acme-inspan", "auth": method, "registered": false}));
        rig.echo().await.unwrap();
    }
}

#[tokio::test]
async fn a_secret_issued_at_registration_is_saved_and_hidden() {
    for method in ["client_secret_basic", "client_secret_post"] {
        let rig = Rig::new().await;
        rig.server.change(|s| s.issuer = json!({"token_endpoint_auth_methods_supported": [method]}));
        rig.server.canned("POST /token", 400, vec![], r#"{"error":"nope","error_description":"{secret}{basic}"}"#);
        let e = rig.login().await.unwrap_err();
        assert!(e.ends_with("(HTTP 400): nope: [redacted]"), "{e}");
        rig.server.change(|s| s.canned.clear());
        assert_eq!(rig.login().await.unwrap().state, UpstreamState::Ready);
        let secret = rig.grant()["client"]["secret"].as_str().unwrap().to_string();
        assert!(secret.starts_with("issued/secret+"));
        assert_eq!(rig.up.redact(format!("x {secret} y")), "x [redacted] y");
        assert_eq!(rig.restarted().redact(format!("x {secret} y")), "x [redacted] y");
    }
}

#[tokio::test]
async fn unusable_registration_and_token_answers_are_refused() {
    let cases: Vec<(Value, Value, &str)> = vec![
        (json!({"client_id": null}), json!({}), "no usable client_id"),
        (json!({"token_endpoint_auth_method": "private_key_jwt"}), json!({}), "private_key_jwt"),
        (json!({"token_endpoint_auth_method": "client_secret_basic"}), json!({}), "no client_secret"),
        (json!({}), json!({"access_token": null}), "no access_token"),
        (json!({}), json!({"access_token": "short"}), "cannot send or keep out of output"),
        (json!({}), json!({"access_token": "sixteen bytes or more"}), "cannot send or keep out of output"),
        (json!({}), json!({"token_type": "mac"}), "did not issue a bearer token"),
    ];
    let rig = Rig::new().await;
    for (registration, token, why) in cases {
        rig.server.change(|s| (s.registration, s.token) = (registration, token));
        let e = rig.login().await.unwrap_err();
        assert!(e.contains(why), "{e}");
        rig.assert_waits_for_login(why).await;
    }
    rig.server.change(|s| (s.registration, s.token) = (json!({}), json!({"expires_in": null, "refresh_token": null})));
    assert_eq!(rig.login().await.unwrap().state, UpstreamState::Ready);
    assert!(rig.grant()["expiresAt"].is_null() && rig.grant()["refreshToken"].is_null());
}

#[tokio::test]
async fn discovery_works_without_a_usable_challenge() {
    let rig = Rig::new().await;
    rig.server.change(|s| s.no_challenge = true);
    rig.login().await.unwrap();
    assert_eq!(rig.server.last("GET /authorize").query["scope"], "read write");
    for scope in ["", "read  write"] {
        rig.server.change(|s| (s.no_challenge, s.challenge_scope) = (false, Some(scope.into())));
        rig.server.revoke();
        rig.login().await.unwrap();
        assert_eq!(rig.server.last("GET /authorize").query["scope"], "read write", "{scope:?}");
    }
}

/// A connection that a logout overtakes after its tools were listed and before the manager takes it over.
struct Overtaken {
    inner: Arc<FakeUpstream>,
    up: Mutex<Option<Arc<UpstreamManager>>>,
}

impl Upstream for Overtaken {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn list_tools(&self) -> BoxFut<'_, Result<Vec<ToolDef>, UpstreamError>> {
        self.inner.list_tools()
    }

    fn call<'a>(&'a self, tool: &'a str, args: Value) -> BoxFut<'a, Result<Value, UpstreamError>> {
        self.inner.call(tool, args)
    }

    fn status(&self) -> UpstreamStatus {
        if let Some(up) = self.up.lock().unwrap().take() {
            let logout = async { up.logout("acme").await };
            let had = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(logout));
            assert_eq!(had, Ok(true));
        }
        self.inner.status()
    }

    fn shutdown(&self) -> BoxFut<'_, ()> {
        self.inner.shutdown()
    }
}

struct Ready(Arc<Overtaken>);

impl Connector for Ready {
    fn connect<'a>(&'a self, _: &'a ResolvedUpstream) -> BoxFut<'a, Result<Arc<dyn Upstream>, UpstreamError>> {
        Box::pin(async { Ok(self.0.clone() as Arc<dyn Upstream>) })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connect_that_a_logout_overtakes_leaves_no_tools() {
    let rig = Rig::signed_in().await;
    let inner = FakeUpstream::new("acme", vec![tool("echo", "", json!({"type": "object"}))]);
    let conn = Arc::new(Overtaken { inner: inner.clone(), up: Mutex::new(None) });
    let config = serde_json::from_value(entry("acme", &rig.server.url(), json!({}))).unwrap();
    let grants = GrantStore::under(rig.dir.path());
    let up = Arc::new(UpstreamManager::with_grants(vec![config], Arc::new(Ready(conn.clone())), grants));
    *conn.up.lock().unwrap() = Some(up.clone());
    let e = up.call("acme", "echo", json!({})).await.unwrap_err();
    assert!(e.message().contains("sign-in changed"), "{e:?}");
    let status = up.status().remove(0);
    assert_eq!((status.state, status.tools), (UpstreamState::NeedsAuth, 0));
    assert!(up.cached_tools().iter().all(|(_, tools)| tools.is_empty()));
    assert_eq!((inner.shutdowns(), inner.calls().len()), (1, 0));
}

#[tokio::test]
async fn a_logout_that_cannot_delete_the_grant_changes_nothing() {
    let rig = Rig::new().await;
    let (task, prompt) = begin(&rig.up).await;
    std::fs::create_dir_all(rig.grant_path()).unwrap();
    let e = rig.up.logout("acme").await.unwrap_err();
    assert!(e.contains("cannot delete the saved sign-in"), "{e}");
    std::fs::remove_dir(rig.grant_path()).unwrap();
    rig.server.browse(&prompt.url).await;
    assert_eq!(task.await.unwrap().unwrap().state, UpstreamState::Ready);
}

#[tokio::test]
async fn one_sign_in_runs_at_a_time() {
    let rig = Rig::new().await;
    let (task, prompt) = begin(&rig.up).await;
    let e = rig.up.login("acme", |_| panic!("a second prompt")).await.unwrap_err();
    assert!(e.contains("already waiting"), "{e}");
    rig.server.browse(&prompt.url).await;
    assert_eq!(task.await.unwrap().unwrap().state, UpstreamState::Ready);
}

#[tokio::test]
async fn a_fixed_callback_port_is_used_or_reported() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let rig = Rig::with(json!({"callback_port": port})).await;
    let e = rig.login().await.unwrap_err();
    assert!(e.contains(&format!("127.0.0.1:{port} (http.oauth.callback_port)")), "{e}");
    assert_eq!(rig.server.count("POST /register"), 0);
    drop(taken);
    rig.login().await.unwrap();
    assert_eq!(rig.server.last("GET /authorize").query["redirect_uri"], format!("http://127.0.0.1:{port}/callback"));
}

#[tokio::test]
async fn a_forbidden_call_keeps_the_connection_and_a_forbidden_connect_does_not() {
    let rig = Rig::signed_in().await;
    let e = rig.up.call("acme", "limited", json!({})).await.unwrap_err();
    assert!(
        matches!(&e, UpstreamError::Tool(m) if m.contains(SIGN_IN_FORBIDS) && m.contains("\"admin\"") && m.contains("http.oauth.scopes")),
        "{e:?}"
    );
    assert_eq!(rig.up.status()[0].state, UpstreamState::Ready);
    rig.echo().await.unwrap();

    rig.server.canned("POST /mcp", 403, vec![], "no");
    let up = rig.restarted();
    let e = up.call("acme", "echo", json!({})).await.unwrap_err();
    assert!(matches!(&e, UpstreamError::NeedsAuth(m) if m.contains("HTTP 403") && m.contains(COMMAND)), "{e:?}");
}

#[tokio::test]
async fn only_an_oauth_upstream_in_the_running_config_can_sign_in() {
    let server = oauth_server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut off = entry("off", &server.url(), json!({}));
    off["enabled"] = json!(false);
    let plain = json!({"name": "plain", "transport": "http", "http": {"url": server.url()}});
    let up = manager(dir.path(), vec![off, plain]);
    for (name, why) in [("nope", "no upstream is named"), ("plain", "no http.oauth section"), ("off", "disabled")] {
        let e = up.login(name, |_| panic!("a prompt for {name}")).await.unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    assert!(server.hits().is_empty());
}

#[test]
fn the_oauth_section_is_checked() {
    let base = |http: Value| json!({"upstreams": [{"name": "acme", "transport": "http", "http": http}]});
    let url = "https://mcp.example.com/mcp";
    Config::from_value(base(json!({"url": url, "headers": {"X-Team": "acme"}, "oauth": {
        "client_id": "abc", "client_secret": "${file:~/secret}", "scopes": ["a:b", "c/d"], "callback_port": 8123
    }})))
    .unwrap();
    Config::from_value(base(json!({"url": "http://127.0.0.1:9/mcp", "oauth": {}}))).unwrap();
    let bad = [
        (json!({"url": "http://mcp.example.com/mcp", "oauth": {}}), "https://"),
        (json!({"url": "http://mcp.example.com/mcp", "allow_insecure": true, "oauth": {}}), "https://"),
        (json!({"url": "http://mcp.example.com\\@127.0.0.1/mcp", "oauth": {}}), "https://"),
        (json!({"url": "http://mcp.example.com\\@127.0.0.1/mcp", "headers": {"X-Key": "${env:X}"}}), "cleartext"),
        (json!({"url": "https://mcp.example.com/${env:X}", "oauth": {}}), "http.url"),
        (json!({"url": "https://me:pw@mcp.example.com/", "oauth": {}}), "user name"),
        (json!({"url": "https://mcp.example.com/#x", "oauth": {}}), "fragment"),
        (
            json!({"url": url, "headers": {"authorization": "Bearer ${env:X}"}, "oauth": {}}),
            "http.headers.authorization",
        ),
        (json!({"url": url, "oauth": {"client_id": ""}}), "client_id"),
        (json!({"url": url, "oauth": {"client_id": "${env:X}"}}), "client_id"),
        (json!({"url": url, "oauth": {"client_id": "a", "client_secret": "plain-text"}}), "client_secret"),
        (json!({"url": url, "oauth": {"client_secret": "${env:X}"}}), "client_secret"),
        (json!({"url": url, "oauth": {"scopes": ["a b"]}}), "scopes[0]"),
        (json!({"url": url, "oauth": {"callback_port": 0}}), "callback_port"),
        (json!({"url": url, "oauth": {"token": "x"}}), "token"),
    ];
    for (http, why) in bad {
        let e = format!("{:#}", Config::from_value(base(http.clone())).unwrap_err());
        assert!(e.contains(why), "{http}: {e}");
        assert!(!e.contains("plain-text"), "{e}");
    }
}

struct Service {
    base: String,
    http: reqwest::Client,
    h: H,
    server: Arc<OauthServer>,
    _stop: oneshot::Sender<()>,
}

async fn service() -> Service {
    let oauth = oauth_server::start().await;
    let config = Config::from_value(json!({"upstreams": [entry("acme", &oauth.url(), json!({}))]})).unwrap();
    let h = H::build(fixture_tools(), config);
    h.load_catalog().await;
    let (listener, addr) = server::bind(0).await.unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let app = h.app.clone();
    tokio::spawn(async move {
        server::serve(app, listener, async move { drop(stopped.await) }).await.unwrap();
    });
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    Service { base: format!("http://{addr}"), http, h, server: oauth, _stop: stop }
}

impl Service {
    fn ask(&self, what: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}/upstream/{what}", self.base))
            .header(server::CLI_HEADER, "1")
            .json(&json!({"name": "acme"}))
    }

    async fn tool(&self, tool: &str, code: &str) -> String {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": {"code": code}}});
        let resp = self
            .http
            .post(format!("{}/mcp", self.base))
            .header("Accept", "application/json, text/event-stream")
            .json(&body)
            .send()
            .await
            .unwrap();
        resp.text().await.unwrap()
    }

    fn state(&self) -> (UpstreamState, String) {
        let status = self.h.app.upstreams.status().remove(0);
        (status.state, status.last_error.unwrap_or_default())
    }
}

async fn next_line(resp: &mut reqwest::Response) -> Value {
    let chunk = resp.chunk().await.unwrap().expect("an event");
    assert_eq!(chunk.iter().filter(|b| **b == b'\n').count(), 1);
    serde_json::from_slice(&chunk).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_web_page_cannot_start_or_end_a_sign_in() {
    let s = service().await;
    for what in ["login", "logout"] {
        let url = format!("{}/upstream/{what}", s.base);
        let body = r#"{"name":"acme"}"#;
        let refused = [
            s.http.post(&url).body(body),
            s.http.post(&url).body(body).header("content-type", "text/plain").header("origin", &s.base),
            s.ask(what).header("origin", &s.base),
            s.ask(what).header("origin", "null"),
            s.ask(what).header("sec-fetch-site", "same-origin"),
            s.ask(what).header("sec-fetch-mode", "navigate"),
            s.ask(what).header("host", "evil.example"),
        ];
        for request in refused {
            let resp = request.send().await.unwrap();
            assert_eq!(resp.status(), 403, "{what}");
            assert!(resp.headers().get("access-control-allow-origin").is_none());
        }
        assert_eq!(s.http.get(&url).header(server::CLI_HEADER, "1").send().await.unwrap().status(), 405);
        let preflight = s
            .http
            .request(reqwest::Method::OPTIONS, &url)
            .header("origin", "https://evil.example")
            .header("access-control-request-method", "POST")
            .header("access-control-request-headers", server::CLI_HEADER)
            .send()
            .await
            .unwrap();
        assert!(!preflight.status().is_success());
        assert!(preflight.headers().get("access-control-allow-headers").is_none());
    }
    assert_eq!(s.ask("login").body("{").send().await.unwrap().status(), 400);
    assert!(s.server.hits().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_service_signs_in_reports_and_signs_out() {
    let s = service().await;
    for (tool, code) in [
        ("execute", "async () => acme.echo({ a: 1 })"),
        ("execute", "async () => tools.call('acme.echo', { a: 1 })"),
        ("search", "async () => catalog.length"),
        ("search", "async () => catalog.filter(t => t.server === 'acme')"),
    ] {
        s.tool(tool, code).await;
    }
    let noted = s.tool("search", "async () => catalog.filter(t => t.server === 'acme')").await;
    assert!(noted.contains("inspan upstream login acme"), "{noted}");
    let told = s.tool("execute", "async () => tools.call('acme.echo', {})").await;
    assert!(told.contains("inspan upstream login acme"), "{told}");
    assert!(s.server.hits().is_empty(), "code mode reached the server: {:?}", s.server.hits());

    let mut stream = s.ask("login").send().await.unwrap();
    let asked = next_line(&mut stream).await;
    assert_eq!((&asked["event"], &asked["expiresInSeconds"]), (&json!("authorize"), &json!(300)));
    drop(stream);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !s.state().1.contains("the sign-in was cancelled") {
        assert!(std::time::Instant::now() < deadline, "{:?}", s.state());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(s.state().0, UpstreamState::NeedsAuth);

    let mut stream = s.ask("login").send().await.unwrap();
    assert_eq!(stream.headers()["cache-control"], "no-store");
    let asked = next_line(&mut stream).await;
    s.server.browse(asked["url"].as_str().unwrap()).await;
    let result = next_line(&mut stream).await;
    assert_eq!(result, json!({"event": "result", "ok": true, "state": "ready", "tools": 3, "error": null}));
    assert!(stream.chunk().await.unwrap().is_none());

    let called = s.tool("execute", "async () => acme.echo({ a: 1 })").await;
    assert!(called.contains("echo"), "{called}");
    let denied = s.tool("execute", "async () => tools.call('acme.admin_wipe', {})").await;
    assert!(denied.contains("not allowed by the inspan config"), "{denied}");
    let shown = s.tool("execute", "async () => acme.whoami({})").await;
    assert!(shown.contains("[redacted]"), "{shown}");

    let gone: Value = s.ask("logout").send().await.unwrap().json().await.unwrap();
    assert_eq!(gone, json!({"signedOut": true}));
    let health = s.http.get(format!("{}/healthz", s.base)).send().await.unwrap().text().await.unwrap();
    for secret in s.server.secrets() {
        for text in [&told, &called, &denied, &shown, &health, &result.to_string()] {
            assert!(!text.contains(&secret), "{secret} in {text}");
        }
    }
    assert_eq!(s.state().0, UpstreamState::NeedsAuth);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopping_service_ends_a_waiting_sign_in() {
    let s = service().await;
    let mut stream = s.ask("login").send().await.unwrap();
    next_line(&mut stream).await;
    s.h.app.stopping.send_replace(true);
    let result = next_line(&mut stream).await;
    assert_eq!(result["ok"], false);
    assert!(result["error"].as_str().unwrap().contains("the service is stopping"), "{result}");
}

#[cfg(unix)]
mod cli {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::time::Instant;

    struct Kill(Child);

    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn inspan(home: &Path, port: u16) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_inspan"));
        cmd.env("HOME", home)
            .env("T3CODE_HOME", home)
            .env("INSPAN_T3_BIN", home.join("no-t3"))
            .env("INSPAN_TAILSCALE_BIN", home.join("no-tailscale"))
            .env("INSPAN_CONFIG", home.join("config.json"))
            .env("INSPAN_STATE_DIR", home.join("state"))
            .env("INSPAN_PORT", port.to_string())
            .env("INSPAN_NO_UPDATE_CHECK", "1")
            .env("PATH", format!("{}:/usr/bin:/bin", home.join("bin").display()))
            .env("RUST_LOG", "debug");
        cmd
    }

    async fn until<T>(what: &str, mut ready: impl AsyncFnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(found) = ready().await {
                return found;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    async fn health(port: u16) -> Option<Value> {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        http.get(format!("http://127.0.0.1:{port}/healthz")).send().await.ok()?.json().await.ok()
    }

    async fn serve(home: &Path, port: u16) -> Kill {
        let child = inspan(home, port)
            .args(["serve", "--no-watcher", "--log-file"])
            .arg(home.join("inspan.log"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        until("the service", async || health(port).await).await;
        Kill(child)
    }

    async fn echo(port: u16) -> String {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "execute",
            "arguments": {"code": "async () => [await tools.call('acme.echo', { a: 41 }), await acme.whoami({})]"}}});
        let request = http
            .post(format!("http://127.0.0.1:{port}/mcp"))
            .header("Accept", "application/json, text/event-stream")
            .json(&body);
        request.send().await.unwrap().text().await.unwrap()
    }

    async fn finished(child: Child) -> (bool, String, String) {
        let out = tokio::task::spawn_blocking(move || child.wait_with_output().unwrap()).await.unwrap();
        let text = |raw: Vec<u8>| String::from_utf8(raw).unwrap();
        (out.status.success(), text(out.stdout), text(out.stderr))
    }

    fn piped(cmd: &mut Command) -> Child {
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
    }

    /// Runs `inspan upstream login acme` with a stand-in browser opener, and answers in the browser.
    async fn sign_in(home: &Path, port: u16, server: &OauthServer) -> (bool, String, String) {
        let opened = home.join("opened");
        let _ = std::fs::remove_file(&opened);
        let child = piped(inspan(home, port).args(["upstream", "login", "acme"]));
        let url = until("the browser", async || std::fs::read_to_string(&opened).ok()).await;
        server.browse(&url).await;
        finished(child).await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_command_line_signs_in_across_restarts_and_leaks_nothing() {
        let server = oauth_server::start().await;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir(home.join("bin")).unwrap();
        for opener in ["xdg-open", "open"] {
            let path = home.join("bin").join(opener);
            let to = home.join("opened");
            let script = format!("#!/bin/sh\nprintf %s \"$1\" > '{0}.tmp' && mv '{0}.tmp' '{0}'\n", to.display());
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let config = json!({"upstreams": [entry("acme", &server.url(), json!({}))]}).to_string();
        std::fs::write(home.join("config.json"), &config).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();

        let (ok, _, err) = finished(piped(inspan(home, port).args(["upstream", "login", "acme"]))).await;
        assert!(!ok && err.contains(&format!("127.0.0.1:{port}")), "{err}");

        let service = serve(home, port).await;
        let mut seen = vec![echo(port).await];
        assert!(seen[0].contains("inspan upstream login acme"), "{seen:?}");
        assert!(server.hits().is_empty());

        server.change(|s| s.decline = true);
        let (ok, _, err) = sign_in(home, port, &server).await;
        assert!(!ok && err.contains("not signed in to acme: the sign-in was declined in the browser"), "{err}");
        server.change(|s| s.decline = false);

        let mut waiting = Kill(piped(inspan(home, port).args(["upstream", "login", "acme", "--no-browser"])));
        let asked = server.count("POST /register");
        until("a second sign-in", async || (server.count("POST /register") > asked).then_some(())).await;
        until("the waiting sign-in", async || {
            let (ok, _, err) = finished(piped(inspan(home, port).args(["upstream", "login", "acme"]))).await;
            (!ok && err.contains("already waiting")).then_some(())
        })
        .await;
        waiting.0.kill().unwrap();
        until("the cancelled status", async || {
            let last = health(port).await?["upstreams"][0]["lastError"].to_string();
            last.contains("the sign-in was cancelled").then_some(())
        })
        .await;

        let (ok, out, err) = sign_in(home, port, &server).await;
        assert!(ok, "{out}{err}");
        assert!(out.contains("Press Ctrl-C to cancel") && out.contains("Signed in to acme: 3 tools."), "{out}");
        assert_eq!(health(port).await.unwrap()["upstreams"][0]["state"], "ready");
        seen.push(echo(port).await);

        drop(service);
        let _service = serve(home, port).await;
        let tokens = server.count("POST /token");
        seen.push(echo(port).await);
        assert_eq!(server.count("POST /token"), tokens);
        for text in &seen[1..] {
            assert!(text.contains("41") && text.contains("[redacted]"), "{text}");
        }

        for expected in ["Signed out of acme.", "acme was not signed in."] {
            let (ok, out, err) = finished(piped(inspan(home, port).args(["upstream", "logout", "acme"]))).await;
            assert!(ok && out.trim() == expected, "{out}{err}");
        }
        let status = health(port).await.unwrap();
        assert_eq!(status["upstreams"][0]["state"], "needs_auth");
        seen.push(status.to_string());
        seen.push(echo(port).await);

        let log = std::fs::read_to_string(home.join("inspan.log")).unwrap();
        assert!(log.contains("signed in") && log.contains("signed out"), "{log}");
        seen.push(log);
        assert_eq!(std::fs::read_to_string(home.join("config.json")).unwrap(), config);
        for secret in server.secrets() {
            for text in &seen {
                assert!(!text.contains(&secret), "{secret} in {text}");
            }
        }
    }
}
