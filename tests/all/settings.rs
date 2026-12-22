use std::path::PathBuf;
use std::time::Duration;

use inspan::board::BOARD;
use inspan::clock::Clock;
use inspan::config::{Config, RemoteOrigin};
use inspan::config_edit::{Document, Stale, effective};
use inspan::fake::provider;
use inspan::store::Limit;
use inspan::{pairing, server};
use reqwest::Method;
use serde_json::{Value, json};

use crate::common::*;
use crate::config_edit::{apply, every_kind_of_key, set};

const ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/settings"),
    ("HEAD", "/api/settings"),
    ("PUT", "/api/settings"),
    ("GET", "/api/settings/pools"),
    ("HEAD", "/api/settings/pools"),
    ("GET", "/api/settings/workflow"),
    ("HEAD", "/api/settings/workflow"),
    ("PUT", "/api/settings/workflow/review"),
    ("DELETE", "/api/settings/workflow/review"),
    ("PUT", "/api/settings/workflow/reviewer"),
    ("DELETE", "/api/settings/workflow/reviewer"),
    ("PUT", "/api/settings/workflow/repos/passes"),
    ("DELETE", "/api/settings/workflow/repos/passes"),
    ("PUT", "/api/settings/workflow/tiers"),
    ("DELETE", "/api/settings/workflow/tiers"),
    ("PUT", "/api/settings/workflow/repos/roles"),
    ("DELETE", "/api/settings/workflow/repos/roles"),
    ("PUT", "/api/models/repos/ticket"),
    ("DELETE", "/api/models/repos/ticket"),
    ("PUT", "/api/models/projects/worker"),
    ("DELETE", "/api/models/projects/worker"),
    ("POST", "/api/update/offer/dismiss"),
    ("GET", "/api/settings/typesafe-key"),
    ("HEAD", "/api/settings/typesafe-key"),
    ("PUT", "/api/settings/typesafe-key"),
    ("DELETE", "/api/settings/typesafe-key"),
    ("POST", "/api/settings/typesafe-key/test"),
    ("GET", "/api/settings/unridden"),
    ("HEAD", "/api/settings/unridden"),
    ("POST", "/api/settings/unridden/install"),
    ("POST", "/api/settings/unridden/cancel"),
    ("PUT", "/api/settings/unridden/active"),
    ("DELETE", "/api/settings/unridden/models/e4b"),
    ("DELETE", "/api/settings/unridden"),
    ("GET", "/api/settings/unridden/worker"),
    ("HEAD", "/api/settings/unridden/worker"),
    ("POST", "/api/settings/unridden/worker/start"),
    ("POST", "/api/settings/unridden/worker/stop"),
    ("POST", "/api/settings/unridden/worker/unload"),
    ("PUT", "/api/settings/unridden/worker/model"),
    ("POST", "/api/settings/unridden/test"),
];

struct Board {
    h: H,
    base: String,
    http: reqwest::Client,
}

impl Board {
    async fn start(h: H) -> Board {
        let (listener, addr) = server::bind(0).await.unwrap();
        let app = h.app.clone();
        tokio::spawn(async move {
            let _ = server::serve(app, listener, std::future::pending()).await;
        });
        Board { h, base: format!("http://{addr}"), http: reqwest::Client::builder().no_proxy().build().unwrap() }
    }

    fn file(&self) -> PathBuf {
        self.h.dir.path().join("inspan-config.json")
    }

    fn write(&self, text: &str) {
        std::fs::write(self.file(), text).unwrap();
    }

    fn text(&self) -> Option<String> {
        std::fs::read_to_string(self.file()).ok()
    }

    fn request(&self, method: &str, path: &str) -> reqwest::RequestBuilder {
        self.http.request(Method::from_bytes(method.as_bytes()).unwrap(), format!("{}{path}", self.base))
    }

    async fn get(&self, path: &str) -> Value {
        let r = self.request("GET", path).send().await.unwrap();
        assert_eq!(r.status(), 200, "{path}");
        r.json().await.unwrap()
    }

    async fn settings(&self) -> Value {
        self.get("/api/settings").await
    }

    async fn put(&self, body: &Value) -> (u16, Value) {
        let req = self.request("PUT", "/api/settings").header("X-Inspan-CSRF", &self.h.app.csrf).json(body);
        let r = req.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn save(&self, file: Value) -> (u16, Value) {
        let revision = self.settings().await["revision"].clone();
        self.put(&json!({"revision": revision, "file": file})).await
    }

    async fn saved(&self, file: Value) -> Value {
        let (status, body) = self.save(file).await;
        assert_eq!(status, 200, "{body}");
        body
    }
}

fn remote_config(remote: Value) -> Config {
    Config::from_value(json!({"board": {"remote": remote}})).unwrap()
}

const REMOTE_HOST: &str = "board.acme.example:47732";
const OWNER: &str = "alice@acme.example";
const OTHER: &str = "bob@acme.example";

struct Remote {
    b: Board,
    origin: String,
    signed_in: Vec<(&'static str, String)>,
}

impl Remote {
    async fn start(remote: Value, login: Option<&str>, paired: bool) -> Remote {
        let origin = format!("https://{REMOTE_HOST}");
        let h = H::build(Vec::new(), remote_config(remote));
        h.tailscale.set_host_login(OWNER);
        let mut signed_in = Vec::new();
        if let Some(login) = login {
            signed_in.push(("tailscale-user-login", login.to_string()));
        }
        if paired {
            let (store, now) = (&h.app.store, h.clock.now());
            let minted = pairing::mint_pairing_token(store, &RemoteOrigin::parse(&origin).unwrap(), None, now).unwrap();
            let (session, _) = pairing::redeem_pairing_token(store, &minted.token, None, now).unwrap().unwrap();
            signed_in.push(("cookie", format!("{}={session}", pairing::SESSION_COOKIE)));
        }
        Remote { b: Board::start(h).await, origin, signed_in }
    }

    fn routes() -> [Vec<(&'static str, String)>; 2] {
        let by_host = vec![("host", REMOTE_HOST.to_string()), ("x-forwarded-proto", "https".to_string())];
        let by_proxy = vec![("x-forwarded-host", REMOTE_HOST.to_string()), ("x-forwarded-proto", "https".to_string())];
        [by_host, by_proxy]
    }

    fn send(&self, route: &[(&'static str, String)], method: &str, path: &str) -> reqwest::RequestBuilder {
        let mut req = self.b.request(method, path).header("origin", &self.origin);
        for (name, value) in route.iter().chain(&self.signed_in) {
            req = req.header(*name, value);
        }
        req
    }

    async fn signed_in(&self, route: &[(&'static str, String)], settings: u16) {
        let allowed = self.send(route, "GET", "/api/models").send().await.unwrap();
        assert_eq!(allowed.status(), 200, "the request must be authenticated");
        let read = self.send(route, "GET", "/api/settings").send().await.unwrap();
        assert_eq!(read.status(), settings, "the board's Settings read");
    }

    async fn refused(&self, remote: &Value, why: &str) {
        let revision = self.b.settings().await["revision"].clone();
        self.b.h.fake.set_providers(vec![provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"])]);
        for route in Remote::routes() {
            self.signed_in(&route, 403).await;
            let pick =
                json!({"mode": "model", "provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"});
            let req = self.send(&route, "PUT", "/api/models/ticket").header("X-Inspan-CSRF", &self.b.h.app.csrf);
            let saved = req.json(&pick).send().await.unwrap();
            assert_eq!(saved.status(), 200, "a refused board still saves its ticket model: {remote}");
            for (method, path) in ROUTES {
                let body = json!({"revision": revision, "file": {"deny": []}});
                let req = self.send(&route, method, path).header("X-Inspan-CSRF", &self.b.h.app.csrf);
                let r = req.json(&body).send().await.unwrap();
                assert_eq!(r.status(), 403, "{method} {path} {remote}");
                if *method != "HEAD" {
                    let said: Value = r.json().await.unwrap();
                    assert!(said["error"].as_str().unwrap().contains(why), "{said}");
                }
            }
        }
        assert_eq!(self.b.text(), None, "a refused save writes nothing");
        assert_eq!(self.b.h.app.config().deny, Config::default().deny);
        assert_eq!(self.b.h.app.store.meta_get("auto_update_offer").unwrap(), None);
    }

    async fn allowed(&self) {
        for route in Remote::routes() {
            self.signed_in(&route, 200).await;
            for (method, path) in ROUTES.iter().filter(|(m, _)| !matches!(*m, "PUT" | "DELETE" | "POST")) {
                let r = self.send(&route, method, path).send().await.unwrap();
                assert_eq!(r.status(), 200, "{method} {path}");
            }
            let revision = self.b.settings().await["revision"].clone();
            let body = json!({"revision": revision, "file": {"board": {"feed": 33}}});
            let put = || self.send(&route, "PUT", "/api/settings").json(&body);
            assert_eq!(put().send().await.unwrap().status(), 403, "no CSRF token");
            assert_eq!(put().header("X-Inspan-CSRF", "guess").send().await.unwrap().status(), 403, "wrong CSRF token");
            assert_eq!(self.b.text(), None, "a save without the token writes nothing");
            let saved = put().header("X-Inspan-CSRF", &self.b.h.app.csrf).send().await.unwrap();
            assert_eq!(saved.status(), 200);
            assert_eq!(self.b.h.app.config().board.feed, 33);
            std::fs::remove_file(self.b.file()).unwrap();
            let clear = || self.send(&route, "DELETE", "/api/settings/workflow/review");
            assert_eq!(clear().send().await.unwrap().status(), 403, "no CSRF token");
            assert_eq!(clear().header("X-Inspan-CSRF", &self.b.h.app.csrf).send().await.unwrap().status(), 200);
            let legacy = clear().header("X-T3CM-CSRF", &self.b.h.app.csrf).send().await.unwrap();
            assert_eq!(legacy.status(), 200, "the old header name still works for one release");
        }
    }
}

const TAILSCALE: &str = r#"{"mode": "tailscale", "origin": "https://board.acme.example:47732"}"#;

fn tailscale(extra: Value) -> Value {
    let mut remote: Value = serde_json::from_str(TAILSCALE).unwrap();
    remote.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    remote
}

async fn remote_update(r: &Remote) -> (Vec<u16>, usize) {
    let launcher = std::sync::Arc::new(crate::board_update::FakeLauncher::default());
    crate::board_update::with_updater(&r.b.h, r.b.h.dir.path().join("state"), launcher.clone());
    let mut statuses = Vec::new();
    for route in Remote::routes() {
        let req = r.send(&route, "POST", "/api/update").header("X-Inspan-CSRF", &r.b.h.app.csrf);
        statuses.push(req.json(&json!({})).send().await.unwrap().status().as_u16());
    }
    (statuses, launcher.jobs().len())
}

#[tokio::test]
async fn only_the_board_owner_can_start_an_update_remotely() {
    let pairing = json!({"mode": "pairing", "origin": "https://board.acme.example:47732"});
    let viewer = tailscale(json!({"allowUsers": [OWNER, OTHER]}));
    for (remote, login, paired) in
        [(pairing, None, true), (tailscale(json!({})), None, false), (viewer, Some(OTHER), false)]
    {
        let r = Remote::start(remote.clone(), login, paired).await;
        let (statuses, launched) = remote_update(&r).await;
        assert!(statuses.iter().all(|s| [401, 403].contains(s)), "{remote}: {statuses:?}");
        assert_eq!(launched, 0, "{remote}");
    }
    let owner = Remote::start(tailscale(json!({})), Some(OWNER), false).await;
    let (statuses, launched) = remote_update(&owner).await;
    assert_eq!(statuses, [202, 409], "the owner starts one update, and the second request finds it running");
    assert_eq!(launched, 1);
}

#[tokio::test]
async fn the_board_owner_can_dismiss_the_automatic_updates_offer_remotely() {
    let r = Remote::start(tailscale(json!({})), Some(OWNER), false).await;
    for route in Remote::routes() {
        let dismiss = || r.send(&route, "POST", "/api/update/offer/dismiss").json(&json!({}));
        assert_eq!(dismiss().send().await.unwrap().status(), 403, "no CSRF token");
        let sent = dismiss().header("X-Inspan-CSRF", &r.b.h.app.csrf).send().await.unwrap();
        assert_eq!(sent.status(), 200);
    }
    assert_eq!(r.b.h.app.store.meta_get("auto_update_offer").unwrap().as_deref(), Some("dismissed"));
}

#[tokio::test]
async fn every_settings_route_refuses_a_paired_remote_browser() {
    let remote = json!({"mode": "pairing", "origin": "https://board.acme.example:47732"});
    Remote::start(remote.clone(), None, true).await.refused(&remote, "in Tailscale mode, the board's owner").await;
}

#[tokio::test]
async fn a_pairing_session_with_the_owner_login_header_is_still_refused() {
    let remote = json!({"mode": "pairing", "origin": "https://board.acme.example:47732"});
    Remote::start(remote.clone(), Some(OWNER), true).await.refused(&remote, "in Tailscale mode").await;
}

#[tokio::test]
async fn the_tailscale_owner_reaches_every_settings_route() {
    Remote::start(tailscale(json!({})), Some(OWNER), false).await.allowed().await;
}

#[tokio::test]
async fn a_paired_tailscale_owner_reaches_every_settings_route() {
    Remote::start(tailscale(json!({"requirePairing": true})), Some(OWNER), true).await.allowed().await;
}

#[tokio::test]
async fn every_settings_route_refuses_another_allowed_tailscale_user() {
    let remote = tailscale(json!({"allowUsers": [OWNER, OTHER]}));
    Remote::start(remote.clone(), Some(OTHER), false).await.refused(&remote, "board.remote.settingsUsers").await;
    let paired = tailscale(json!({"allowUsers": [OWNER, OTHER], "requirePairing": true}));
    Remote::start(paired.clone(), Some(OTHER), true).await.refused(&paired, "board.remote.settingsUsers").await;
}

#[tokio::test]
async fn settings_users_replace_the_host_login() {
    let remote = tailscale(json!({"allowUsers": [OWNER, OTHER], "settingsUsers": [OTHER]}));
    Remote::start(remote.clone(), Some(OTHER), false).await.allowed().await;
    Remote::start(remote.clone(), Some(OWNER), false).await.refused(&remote, "board.remote.settingsUsers").await;
}

#[tokio::test]
async fn a_failed_host_login_lookup_is_retryable_not_a_refusal() {
    let r = Remote::start(tailscale(json!({"allowUsers": [OWNER]})), Some(OWNER), false).await;
    r.b.h.tailscale.set_status_error("tailscale status timed out");
    for route in Remote::routes() {
        let res = r.send(&route, "GET", "/api/settings").send().await.unwrap();
        assert_eq!(res.status(), 503);
        let said: Value = res.json().await.unwrap();
        assert!(said["error"].as_str().unwrap().contains("try again"), "{said}");
        assert_eq!(r.send(&route, "GET", "/api/models").send().await.unwrap().status(), 200, "the board still answers");
    }
    r.b.h.tailscale.set_status(inspan::tailscale::TailscaleStatus {
        backend_state: Some("Running".into()),
        dns_name: Some("box.acme.ts.net".into()),
        cert_domains: vec!["box.acme.ts.net".into()],
        host_login: None,
        ipv4: None,
    });
    for route in Remote::routes() {
        assert_eq!(r.send(&route, "GET", "/api/settings").send().await.unwrap().status(), 503, "no host login yet");
    }
    r.b.h.tailscale.set_host_login(OWNER);
    r.allowed().await;
}

#[tokio::test]
async fn remote_settings_need_https() {
    let r = Remote::start(tailscale(json!({})), Some(OWNER), false).await;
    let plain = [vec![("host", REMOTE_HOST.to_string())], vec![("x-forwarded-host", REMOTE_HOST.to_string())]];
    for route in plain {
        assert_eq!(r.send(&route, "GET", "/api/models").send().await.unwrap().status(), 200, "the board still answers");
        for (method, path) in ROUTES {
            let req = r.send(&route, method, path).header("X-Inspan-CSRF", &r.b.h.app.csrf);
            let res = req.json(&json!({"revision": "absent", "file": {"deny": []}})).send().await.unwrap();
            assert_eq!(res.status(), 403, "{method} {path}");
            if *method != "HEAD" {
                let said: Value = res.json().await.unwrap();
                assert!(said["error"].as_str().unwrap().contains("X-Forwarded-Proto: https"), "{said}");
            }
        }
    }
    assert_eq!(r.b.text(), None);
}

#[test]
fn changed_keys_name_each_leaf_that_differs() {
    let old = json!({"board": {"feed": 10, "remote": {"mode": "off"}}, "deny": ["a"], "pools": {"a.b": {"x": 1}}});
    let new = json!({"board": {"feed": 10, "remote": {"mode": "tailscale", "origin": "o"}}, "deny": ["a", "b"], "maxConcurrentRuns": 2});
    assert_eq!(
        inspan::config_edit::changed_keys(&old, &new),
        ["board.remote.mode", "board.remote.origin", "deny", "maxConcurrentRuns", "pools"]
    );
    assert!(inspan::config_edit::changed_keys(&old, &old).is_empty());
}

#[tokio::test]
async fn every_settings_route_keeps_the_board_guard() {
    let b = Board::start(H::new()).await;
    let body = json!({"revision": "absent", "file": {"deny": []}});
    let refused = [
        ("host", "board.acme.example"),
        ("host", "127.0.0.1:1"),
        ("origin", "https://evil.example"),
        ("origin", "http://127.0.0.1:1"),
        ("x-forwarded-for", "100.64.0.9"),
        ("tailscale-user-login", "alice@acme.example"),
    ];
    for (method, path) in ROUTES {
        for (name, value) in refused {
            let req = b.request(method, path).header("X-Inspan-CSRF", &b.h.app.csrf).header(name, value).json(&body);
            assert_eq!(req.send().await.unwrap().status(), 403, "{method} {path} {name}: {value}");
        }
    }
    let put = || b.request("PUT", "/api/settings").json(&body);
    assert_eq!(put().send().await.unwrap().status(), 403, "no CSRF token");
    assert_eq!(put().header("X-Inspan-CSRF", "guess").send().await.unwrap().status(), 403, "wrong CSRF token");
    assert_eq!(b.text(), None);
}

#[tokio::test]
async fn execute_code_has_no_config_global() {
    let h = H::new();
    assert_eq!(result(&h.exec("async () => typeof wf.config").await), "undefined");
    for method in ["config.get", "config.set", "settings"] {
        assert!(h.app.wf.dispatch(method, Some(BOSS), json!({})).await.is_err(), "{method}");
    }
}

#[tokio::test]
async fn settings_show_each_value_and_whether_the_file_sets_it() {
    let b = Board::start(H::new()).await;
    let fresh = b.settings().await;
    assert_eq!(fresh["revision"], "absent");
    assert_eq!(fresh["file"], json!({}));
    assert_eq!(fresh["values"], effective(&Config::default()));
    let mut defaults = effective(&Config::default());
    defaults["decisions"] =
        json!({ "activity": false, "replies": false, "ask": false, "launch": false, "glance": false });
    assert_eq!(fresh["defaults"], defaults, "the decision provider's default follows typesafe.enabled");
    assert_eq!(fresh["running"], fresh["values"]);
    assert_eq!((&fresh["errors"], &fresh["restart"]), (&json!([]), &json!([])));
    assert_eq!(fresh["path"], json!(b.file().to_string_lossy()));

    let file = json!({"maxConcurrentRuns": 4, "board": {"feed": 7, "settleAfterHours": 24}});
    b.write(&file.to_string());
    let shown = b.settings().await;
    assert_eq!(shown["file"], file);
    assert_eq!(shown["file"]["board"]["settleAfterHours"], 24, "a key set to its default still counts as set");
    assert_eq!(shown["file"]["board"].get("askPollSecs"), None);
    assert_eq!(shown["values"]["board"]["askPollSecs"], 4);
    assert_eq!(shown["values"]["board"]["feed"], 7);
    assert_eq!(shown["defaults"]["board"]["feed"], 50, "the file does not move the defaults");
    assert_eq!(shown["running"]["board"]["feed"], 50, "a hand edit waits for a reload");
    assert_eq!(shown["restart"], json!(["maxConcurrentRuns"]));
    assert_ne!(shown["revision"], fresh["revision"]);
}

#[tokio::test]
async fn a_save_applies_at_once_and_returns_what_waits_for_a_restart() {
    let b = Board::start(H::new()).await;
    let first = b.saved(json!({"maxConcurrentRuns": 4, "board": {"feed": 7}})).await;
    assert_eq!(first["restart"], json!(["maxConcurrentRuns"]));
    assert_eq!(first["warnings"], json!([]));
    assert_eq!((b.h.app.config().board.feed, b.h.app.config().max_concurrent_runs), (7, 16));

    let body = json!({"revision": first["revision"], "file": {"maxConcurrentRuns": 4, "deny": ["t3_thread_launch"]}});
    let (status, next) = b.put(&body).await;
    assert_eq!(status, 200, "the returned revision is good for the next save: {next}");
    assert_eq!(next["restart"], json!(["maxConcurrentRuns"]), "an earlier change still waits");
    assert_eq!(b.h.app.config().deny, ["t3_thread_launch"]);
    assert_eq!(b.h.app.config().board.feed, 50, "a key left out takes its default");

    assert_eq!(b.saved(json!({})).await["restart"], json!([]));
    assert_eq!(b.h.app.config().deny, Config::default().deny);
}

#[tokio::test]
async fn a_saved_idle_release_limit_reads_back_and_moves_the_slots_at_once() {
    let b = Board::start(H::new()).await;
    b.h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    let used = || b.h.app.wf.snapshot().unwrap()["capacity"]["activeWorkUsed"].clone();
    b.h.tick(60).await;
    assert_eq!(used(), 1, "an hour is short of the default with no flow block");
    b.saved(json!({"flow": {"excludeRepos": []}})).await;
    assert_eq!(b.settings().await["values"]["flow"]["idleReleaseMinutes"], 120);
    assert_eq!(used(), 1, "or with one that leaves it out");

    for (minutes, slots) in [(60, 0), (61, 1), (0, 1)] {
        let file = json!({"flow": {"idleReleaseMinutes": minutes}});
        b.saved(file.clone()).await;

        let shown = b.settings().await;
        assert_eq!(shown["file"], file);
        assert_eq!(shown["values"]["flow"]["idleReleaseMinutes"], minutes);
        assert_eq!(shown["running"]["flow"]["idleReleaseMinutes"], minutes);
        assert_eq!(used(), slots, "{minutes} minutes");
    }
}

#[tokio::test]
async fn a_save_that_changes_nothing_still_reloads() {
    let b = Board::start(H::new()).await;
    let text = "{ \"board\": {\"feed\":  9} }";
    b.write(text);
    b.saved(json!({"board": {"feed": 9}})).await;
    assert_eq!(b.text().unwrap(), text);
    assert_eq!(b.h.app.config().board.feed, 9);
}

#[tokio::test]
async fn a_save_keeps_the_layout_of_what_it_does_not_change() {
    let b = Board::start(H::new()).await;
    let text = "{\n    \"deny\":  [\"a\", \"b\"],\n\n    \"board\": { \"settleAfterHours\": 48, \"feed\": 50 }\n}\n";
    b.write(text);
    b.saved(json!({"board": {"feed": 80, "settleAfterHours": 48}, "deny": ["a", "b"]})).await;
    assert_eq!(b.text().unwrap(), text.replace("50", "80"));
}

#[tokio::test]
async fn every_key_saves_through_the_board() {
    let b = Board::start(H::new()).await;
    b.h.fake.set_providers(vec![
        provider("codex-a", "codex", &["gpt-6.1"]),
        provider("codex-b", "codex", &["gpt-6.1"]),
        provider("claude-a", "claudeAgent", &["claude-opus-5-5"]),
    ]);
    let mirror = b.h.dir.path().join("mirror.json");
    for (path, value) in every_kind_of_key() {
        apply(&mirror, set(path, value));
        let want = Document::read(&mirror).unwrap().value().unwrap();
        b.saved(want.clone()).await;
        assert_eq!(Document::read(&b.file()).unwrap().value().unwrap(), want, "{path}");
    }
    assert_eq!(b.settings().await["values"], effective(&Config::load(&mirror).unwrap()));

    b.saved(json!({"bodyCap": 900})).await;
    assert_eq!(Document::read(&b.file()).unwrap().value().unwrap(), json!({"bodyCap": 900}));
}

#[tokio::test]
async fn a_list_grows_and_shrinks_as_a_whole_value() {
    let b = Board::start(H::new()).await;
    let docs = |allow: Value| json!({"name": "docs", "transport": "stdio", "stdio": {"command": "d"}, "allow": allow});
    for allow in [json!(["*", "search*"]), json!(["*", "search*", "read*"]), json!(["read*"])] {
        b.saved(json!({"upstreams": [docs(allow.clone())]})).await;
        assert_eq!(json!(Config::load(&b.file()).unwrap().upstreams[0].allow), allow);
    }
}

#[tokio::test]
async fn an_invalid_save_names_its_field_and_leaves_the_file() {
    let b = Board::start(H::new()).await;
    let text = "{\"board\":   {\"feed\": 10}}";
    b.write(text);
    b.h.app.wf.reload_config().await.unwrap();
    let cases = [
        (json!({"board": {"feed": "lots"}}), "board.feed"),
        (json!({"board": {"typo": 1}}), "board.typo"),
        (json!({"board": {"askPool": "ghost"}}), "board.askPool"),
        (json!({"link": {"stall": 1}}), "link.stall"),
        (json!({"flow": {"maxTickets": 9}}), "flow.maxTickets"),
        (json!({"maxTicketsTotal": 2, "flow": {"maxTickets": 3}}), "flow.maxTickets"),
        (json!({"flow": {"idleReleaseMinutes": -1}}), "flow.idleReleaseMinutes"),
        (json!({"flow": {"idleReleaseMinutes": 1.5}}), "flow.idleReleaseMinutes"),
        (json!({"maxTicketsTotal": 0}), "maxTicketsTotal"),
        (json!({"maxTicketsTotal": 2, "maxActiveWork": 3}), "maxActiveWork"),
        (json!({"maxActiveWork": 2, "flow": {"maxTickets": 3}}), "flow.maxTickets"),
        (json!({"wake": ["event", "note"]}), "wake.1"),
        (json!({"deny": "t3_thread_launch"}), "deny"),
        (json!({"board": {"remote": {"mode": "pairing"}}}), "board.remote.origin"),
        (
            json!({"board": {"remote": {"mode": "tailscale", "origin": "https://board.acme.example", "allowUsers": ["alice@acme.example"], "settingsUsers": ["bob@acme.example"]}}}),
            "board.remote.settingsUsers.0",
        ),
        (json!({"pools": {"gpt-6.1": {"driver": "codex", "model": "m", "members": []}}}), "pools.\"gpt-6.1\".members"),
        (json!({"upstreams": [{"name": "wf", "transport": "stdio", "stdio": {"command": "x"}}]}), "upstreams.0.name"),
    ];
    for (file, want) in cases {
        let (status, body) = b.save(file.clone()).await;
        assert_eq!(status, 422, "{file}: {body}");
        assert_eq!(body["errors"][0]["field"], want, "{file}: {body}");
        assert!(!body["errors"][0]["message"].as_str().unwrap().is_empty());
        assert!(!body["error"].as_str().unwrap().is_empty());
        assert_eq!(b.text().unwrap(), text, "{file}");
        assert_eq!(b.h.app.config().board.feed, 10, "{file}");
    }
}

#[tokio::test]
async fn a_save_against_a_stale_revision_is_refused() {
    let b = Board::start(H::new()).await;
    let opened = b.settings().await["revision"].clone();
    let theirs = "{\"bodyCap\": 900}\n";
    b.write(theirs);
    for file in [json!({"board": {"feed": 7}}), json!({"bodyCap": 900}), json!({"board": {"feed": "invalid"}})] {
        let (status, body) = b.put(&json!({"revision": opened, "file": file})).await;
        assert_eq!(status, 409, "{body}");
        assert!(body["error"].as_str().unwrap().contains("changed on disk"), "{body}");
        assert_eq!(b.text().unwrap(), theirs);
    }
    assert_eq!(b.h.app.config().board.feed, 50);

    let seen = b.settings().await["revision"].clone();
    std::fs::remove_file(b.file()).unwrap();
    assert_eq!(b.put(&json!({"revision": seen, "file": {}})).await.0, 409);
    assert_eq!(b.text(), None, "a deleted file is not written back");
}

#[tokio::test(start_paused = true)]
async fn a_change_during_the_member_check_is_not_overwritten() {
    let h = H::new();
    let path = h.dir.path().join("inspan-config.json");
    let pool = json!({"mixed": true, "members": [{"instanceId": "claudeAgent", "model": "claude-opus-5-5"}]});
    let body = json!({"revision": Document::read(&path).unwrap().revision(), "file": {"pools": {"p": pool}}});
    h.fake.set_delay(Duration::from_secs(1));
    let wf = h.app.wf.clone();
    let saving = tokio::spawn(async move { wf.save_settings(serde_json::from_value(body).unwrap()).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::write(&path, "{\"bodyCap\": 900}\n").unwrap();
    assert!(saving.await.unwrap().unwrap_err().is::<Stale>());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"bodyCap\": 900}\n");
    assert!(h.app.config().pools.is_empty());
}

#[tokio::test]
async fn a_save_takes_only_a_whole_object_and_a_revision() {
    let b = Board::start(H::new()).await;
    let text = "{\"bodyCap\": 900}";
    b.write(text);
    let revision = b.settings().await["revision"].clone();
    for body in [
        json!({"revision": revision, "file": null}),
        json!({"revision": revision, "file": []}),
        json!({"revision": revision}),
        json!({"file": {}}),
        json!({"revision": revision, "file": {}, "edits": []}),
    ] {
        assert_eq!(b.put(&body).await.0, 400, "{body}");
        assert_eq!(b.text().unwrap(), text);
    }
}

#[tokio::test]
async fn an_invalid_file_still_opens() {
    let b = Board::start(H::new()).await;
    b.write("{\"board\": ");
    let broken = b.settings().await;
    assert_eq!((&broken["file"], &broken["values"], &broken["restart"]), (&Value::Null, &Value::Null, &Value::Null));
    assert!(broken["errors"][0]["message"].as_str().unwrap().contains("not valid JSON"), "{broken}");
    assert_eq!(broken["running"]["board"]["feed"], 50);
    assert_eq!(b.save(json!({})).await.0, 422);
    assert_eq!(b.text().unwrap(), "{\"board\": ", "broken JSON is never replaced blind");

    b.write(r#"{"board": {"feed": "lots"}}"#);
    let invalid = b.settings().await;
    assert_eq!(invalid["file"]["board"]["feed"], "lots");
    assert_eq!(invalid["errors"][0]["field"], "board.feed");
    b.saved(json!({"board": {"feed": 9}})).await;
    assert_eq!(b.h.app.config().board.feed, 9);
}

#[cfg(unix)]
#[tokio::test]
async fn a_dangling_symlink_is_an_error_and_not_an_empty_config() {
    let b = Board::start(H::new()).await;
    std::os::unix::fs::symlink(b.h.dir.path().join("gone.json"), b.file()).unwrap();
    let r = b.request("GET", "/api/settings").send().await.unwrap();
    assert_eq!(r.status(), 500);
    assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("symlink"));
}

#[tokio::test]
async fn a_changed_pool_has_its_members_checked() {
    let b = Board::start(H::new()).await;
    b.h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex-a", "codex", &["gpt-6-astra"]),
    ]);
    let pools = |id: &str| {
        let pool = json!({"driver": "claudeAgent", "model": "claude-opus-5-5", "members": [{"instanceId": id}]});
        json!({"pools": {"opus": pool}})
    };
    for (id, why) in [("ghost", "not a T3 provider instance"), ("codex-a", "is a codex instance")] {
        let (status, body) = b.save(pools(id)).await;
        assert_eq!(status, 422, "{body}");
        assert_eq!(body["errors"][0]["field"], "pools.opus.members.0.instanceId");
        assert!(body["errors"][0]["message"].as_str().unwrap().contains(why), "{body}");
        assert_eq!(b.text(), None);
    }

    b.h.fake.fail_tool("orchestrator_capabilities");
    let unchecked = b.saved(pools("ghost")).await;
    assert!(unchecked["warnings"][0].as_str().unwrap().contains("not checked against T3"), "{unchecked}");

    b.h.fake.clear_faults_on("orchestrator_capabilities");
    let mut unrelated = pools("ghost");
    unrelated["bodyCap"] = json!(900);
    assert_eq!(b.saved(unrelated).await["warnings"], json!([]), "a pool left alone is not checked again");
}

#[tokio::test]
async fn repairing_another_field_leaves_an_unchanged_pool_unchecked() {
    let b = Board::start(H::new()).await;
    let pools = |id: &str| json!({"p": {"mixed": true, "members": [{"instanceId": id, "model": "m"}]}});
    let broken = json!({"board": {"feed": "lots"}, "pools": pools("retired")}).to_string();
    b.write(&broken);
    let (status, body) = b.save(json!({"board": {"feed": 9}, "pools": pools("ghost")})).await;
    assert_eq!(status, 422, "a changed pool is still checked: {body}");
    assert_eq!(body["errors"][0]["field"], "pools.p.members.0.instanceId");
    assert_eq!(b.text().unwrap(), broken);
    assert_eq!(b.saved(json!({"board": {"feed": 9}, "pools": pools("retired")})).await["warnings"], json!([]));
}

#[tokio::test]
async fn pool_member_state_is_live_and_separate_from_the_file() {
    let b = Board::start(H::new()).await;
    b.h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &["claude-opus-5-5"]),
        provider("claude-b", "claudeAgent", &["claude-opus-5-5"]),
    ]);
    let members = json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b"}]);
    let pool = json!({"driver": "claudeAgent", "model": "claude-opus-5-5", "members": members});
    let saved = b.saved(json!({"pools": {"opus": pool}})).await;
    let limit = Limit { until: at(90), reason: None, at: at(0), thread: None };
    b.h.app.store.limit_set("claude-b", &limit).unwrap();

    let shown = b.get("/api/settings/pools").await;
    let states: Vec<&Value> = shown["pools"][0]["members"].as_array().unwrap().iter().map(|m| &m["state"]).collect();
    assert_eq!(states, ["ready", "limited"]);
    assert_eq!(shown["pools"], b.h.wf(BOSS, "pools", json!({})).await);
    assert_eq!(b.settings().await["revision"], saved["revision"], "live state never makes a form stale");

    b.h.fake.fail_tool("orchestrator_capabilities");
    let down = b.get("/api/settings/pools").await;
    assert_eq!(down["pools"][0]["members"][0]["state"], "unknown");
    assert!(down["pools"][0]["error"].as_str().unwrap().contains("T3 did not answer"), "{down}");
    assert_eq!(b.settings().await["values"]["pools"]["opus"]["model"], "claude-opus-5-5", "the file needs no T3");
}

fn opus_pool() -> Value {
    json!({"driver": "claudeAgent", "model": "claude-opus-5-5", "members": [{"instanceId": "claude-a"}]})
}

fn workflow_config(b: &Board) -> PathBuf {
    inspan::slots::Folders::under(&b.h.dir.path().join("home"), None).config
}

fn write_workflow_models(b: &Board, models: Value) {
    let path = workflow_config(b);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, json!({"version": 1, "models": models}).to_string()).unwrap();
}

fn workflow_models(b: &Board) -> Value {
    serde_json::from_str::<Value>(&std::fs::read_to_string(workflow_config(b)).unwrap()).unwrap()["models"].clone()
}

#[tokio::test]
async fn a_pool_rename_moves_its_board_and_workflow_references_in_one_save() {
    let b = Board::start(H::new()).await;
    let before =
        json!({"board": {"askPool": "opus", "pool": "opus"}, "pools": {"opus": opus_pool(), "spare": opus_pool()}});
    b.write(&before.to_string());
    let revision = b.settings().await["revision"].clone();
    b.h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &["claude-opus-5-5"])]);
    write_workflow_models(&b, json!({"ticket": {"pool": "opus"}, "worker": {"pool": "spare"}}));
    let want =
        json!({"board": {"askPool": "fast", "pool": "fast"}, "pools": {"fast": opus_pool(), "spare": opus_pool()}});
    let (status, body) = b.put(&json!({"revision": revision, "file": want, "renames": {"opus": "fast"}})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["warnings"], json!([]), "{body}");
    assert_eq!(Document::read(&b.file()).unwrap().value().unwrap(), want);
    assert_eq!(workflow_models(&b), json!({"ticket": {"pool": "fast"}, "worker": {"pool": "spare"}}));
    let running = b.h.app.wf.config();
    assert_eq!(running.board.ask_pool.as_deref(), Some("fast"));
    assert_eq!(running.board.pool.as_deref(), Some("fast"));
    assert!(running.pools.contains_key("fast") && !running.pools.contains_key("opus"));
}

#[tokio::test]
async fn a_pool_rename_moves_the_references_in_repo_overrides_too() {
    let b = Board::start(H::new()).await;
    b.write(&json!({"pools": {"opus": opus_pool()}}).to_string());
    let revision = b.settings().await["revision"].clone();
    b.h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &["claude-opus-5-5"])]);
    let path = workflow_config(&b);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        json!({"version": 1, "repos": {"acme/widgets": {
            "models": {"ticket": {"pool": "opus"}, "reviewer": [{"pool": "opus"}, {"model": "claude-opus-5-5"}]},
            "profiles": {"docs": {"models": {"worker": {"pool": "opus"}}}}
        }}})
        .to_string(),
    )
    .unwrap();
    let file = json!({"pools": {"fast": opus_pool()}});
    let (status, body) = b.put(&json!({"revision": revision, "file": file, "renames": {"opus": "fast"}})).await;
    assert_eq!(status, 200, "{body}");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let entry = &saved["repos"]["acme/widgets"];
    assert_eq!(entry["models"]["ticket"], json!({"pool": "fast"}));
    assert_eq!(entry["models"]["reviewer"], json!([{"pool": "fast"}, {"model": "claude-opus-5-5"}]));
    assert_eq!(entry["profiles"]["docs"]["models"]["worker"], json!({"pool": "fast"}));
}

#[tokio::test]
async fn a_pool_rename_moves_the_references_in_project_overrides_too() {
    let b = Board::start(H::new()).await;
    b.write(&json!({"pools": {"opus": opus_pool()}}).to_string());
    let revision = b.settings().await["revision"].clone();
    b.h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &["claude-opus-5-5"])]);
    let path = workflow_config(&b);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        json!({"version": 1, "projects": {"proj:widgets": {
            "models": {"ticket": {"pool": "opus"}, "worker": [{"pool": "opus"}, {"model": "claude-opus-5-5"}]}
        }}})
        .to_string(),
    )
    .unwrap();
    let file = json!({"pools": {"fast": opus_pool()}});
    let (status, body) = b.put(&json!({"revision": revision, "file": file, "renames": {"opus": "fast"}})).await;
    assert_eq!(status, 200, "{body}");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let models = &saved["projects"]["proj:widgets"]["models"];
    assert_eq!(models["ticket"], json!({"pool": "fast"}));
    assert_eq!(models["worker"], json!([{"pool": "fast"}, {"model": "claude-opus-5-5"}]));
}

#[tokio::test]
async fn a_rename_the_file_does_not_hold_is_refused() {
    let b = Board::start(H::new()).await;
    b.h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &["claude-opus-5-5"])]);
    write_workflow_models(&b, json!({"ticket": {"pool": "opus"}}));
    let file = json!({"pools": {"opus": opus_pool(), "fast": opus_pool()}});
    let revision = b.settings().await["revision"].clone();
    let (status, body) = b.put(&json!({"revision": revision, "file": file, "renames": {"opus": "fast"}})).await;
    assert_eq!((status, &body["errors"][0]["field"]), (422, &json!("pools.fast")), "no file yet: {body}");
    assert_eq!(b.text(), None, "nothing is written");

    let saved = json!({"pools": {"opus": opus_pool(), "fast": opus_pool()}}).to_string();
    b.write(&saved);
    let revision = b.settings().await["revision"].clone();
    for (renames, field) in [(json!({"opus": "fast"}), "pools.fast"), (json!({"gone": "slow"}), "pools.slow")] {
        let (status, body) = b.put(&json!({"revision": revision, "file": file, "renames": renames})).await;
        assert_eq!(status, 422, "{body}");
        assert_eq!(body["errors"][0]["field"], field, "{body}");
        assert_eq!(b.text().unwrap(), saved, "nothing is written");
    }
    assert_eq!(workflow_models(&b), json!({"ticket": {"pool": "opus"}}));

    let swap = json!({"revision": revision, "file": file, "renames": {"opus": "fast", "fast": "opus"}});
    let (status, body) = b.put(&swap).await;
    assert_eq!(status, 200, "two pools can trade names: {body}");
    assert_eq!(workflow_models(&b), json!({"ticket": {"pool": "fast"}}));
}

fn write_workflow_json(b: &Board, doc: &Value) {
    let path = workflow_config(b);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, doc.to_string()).unwrap();
}

fn read_workflow_json(b: &Board) -> Value {
    serde_json::from_str(&std::fs::read_to_string(workflow_config(b)).unwrap()).unwrap()
}

fn init_git_origin(dir: &std::path::Path, url: &str) -> bool {
    std::fs::create_dir_all(dir).unwrap();
    let git = |args: &[&str]| {
        inspan::platform::git().arg("-C").arg(dir).args(args).output().is_ok_and(|o| o.status.success())
    };
    git(&["init", "-q"]) && git(&["remote", "add", "origin", url])
}

async fn send_wf(b: &Board, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let r = b.request(method, path).header("X-Inspan-CSRF", &b.h.app.csrf).json(body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn roles_board() -> Board {
    let cfg = Config::from_value(json!({
        "pools": {
            "opus": {"driver": "claudeAgent", "model": "claude-opus-5-5", "members": [{"instanceId": "claudeAgent"}]}
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"]),
        provider("codex", "codex", &["gpt-6.2-sol"]),
    ]);
    Board::start(h).await
}

#[tokio::test]
async fn workflow_view_exposes_builtin_and_user_tiers_with_problems() {
    let b = roles_board().await;
    let fresh = b.get("/api/settings/workflow").await;
    let tiers = fresh["tiers"].as_array().unwrap();
    let names: Vec<&str> = tiers.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["senior", "mid", "fast"], "{fresh}");
    assert_eq!(fresh["tiersProblems"], json!([]));
    for t in tiers {
        assert_eq!(t["builtin"], true, "{t}");
        assert_eq!(t["set"], false, "{t}");
        assert_eq!(t["editable"], true, "{t}");
        assert_eq!(t["source"], "built-in tier", "{t}");
        assert_eq!(t["value"], Value::Null, "{t}");
        assert!(t["default"].is_object(), "{t}");
        assert!(t["defaultLine"].as_str().is_some_and(|s| !s.is_empty()), "{t}");
        assert_eq!(t["problems"], json!([]), "{t}");
    }
    assert_eq!(tiers[0]["target"], "claude-opus-5-5 effort high on claudeAgent");
    assert_eq!(tiers[1]["target"], "claude-sonnet-5-5 on claudeAgent");
    assert_eq!(tiers[2]["target"], "claude-haiku-5-5 on claudeAgent");

    // Valid workflow.json: user tier overrides are active and live pool/model problems report on their own rows.
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "tiers": {
                "Senior": {"pool": "opus"},
                "custom": [{"pool": "ghost"}, {"provider": "codex", "model": "gpt-6.2-sol", "effort": "high"}],
                "missing-model": {"model": "nope-model"}
            }
        }),
    );
    let view = b.get("/api/settings/workflow").await;
    let tiers = view["tiers"].as_array().unwrap();
    let find = |n: &str| tiers.iter().find(|t| t["name"] == n).unwrap_or_else(|| panic!("no tier {n}: {view}"));

    let senior = find("Senior");
    assert_eq!(senior["builtin"], true);
    assert_eq!(senior["set"], true);
    assert_eq!(senior["source"], "user tier");
    assert_eq!(senior["value"], json!({"pool": "opus"}));
    assert_eq!(senior["target"], "pool opus");
    assert_eq!(senior["problems"], json!([]));
    assert!(senior["defaultLine"].as_str().unwrap().contains("claude-opus-5-5"));

    let custom = find("custom");
    assert_eq!(custom["builtin"], false);
    assert_eq!(custom["set"], true);
    assert_eq!(custom["source"], "user tier");
    assert_eq!(custom["default"], Value::Null);
    assert_eq!(custom["defaultLine"], Value::Null);
    assert_eq!(custom["target"], "gpt-6.2-sol effort high on codex");
    assert!(
        custom["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("pool ghost")),
        "{custom}"
    );

    let missing = find("missing-model");
    assert!(
        missing["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("nope-model")),
        "{missing}"
    );

    // When workflow.json has a schema error anywhere, Resolved ignores the user file: valid overrides stay editable
    // via `value`, while `source`/`target` reflect the built-in fallback (or inactive for custom tiers).
    // Dotted tier names (`fast.model` vs `fast`) never leak errors across rows.
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "tiers": {
                "Senior": {"pool": "opus"},
                "fast": {"model": "claude-haiku-5-5"},
                "fast.model": {"effort": "high"},
                "custom": {"pool": "opus"},
                "bad tier": {"pool": "opus"}
            }
        }),
    );
    let broken_view = b.get("/api/settings/workflow").await;
    let btiers = broken_view["tiers"].as_array().unwrap();
    let bfind =
        |n: &str| btiers.iter().find(|t| t["name"] == n).unwrap_or_else(|| panic!("no tier {n}: {broken_view}"));

    let bsenior = bfind("Senior");
    assert_eq!(bsenior["set"], true);
    assert_eq!(bsenior["value"], json!({"pool": "opus"}));
    assert_eq!(bsenior["source"], "built-in tier", "user file is ignored while configProblems is non-empty");
    assert_eq!(bsenior["target"], "claude-opus-5-5 effort high on claudeAgent");
    assert_eq!(bsenior["problems"], json!([]));

    let bcustom = bfind("custom");
    assert_eq!(bcustom["set"], true);
    assert_eq!(bcustom["source"], "inactive");
    assert_eq!(bcustom["effective"], Value::Null);
    assert_eq!(bcustom["target"], "");

    let bfast = bfind("fast");
    assert_eq!(bfast["problems"], json!([]), "fast.model error must not land on fast: {bfast}");
    let bfast_model = bfind("fast.model");
    assert_eq!(bfast_model["editable"], true);
    assert!(
        bfast_model["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("needs model or pool")),
        "{bfast_model}"
    );

    let bad_name = bfind("bad tier");
    assert_eq!(bad_name["editable"], false);
    assert!(
        bad_name["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("is not a tier name")),
        "{bad_name}"
    );

    write_workflow_json(&b, &json!({"version": 1, "tiers": "not-an-object"}));
    let malformed = b.get("/api/settings/workflow").await;
    assert_eq!(malformed["tiersProblems"].as_array().map(Vec::len), Some(1), "{malformed}");
    assert!(malformed["tiersProblems"][0].as_str().unwrap().contains("must be an object"));
    assert_eq!(malformed["tiers"].as_array().map(Vec::len), Some(3), "built-ins stay listed");
}

#[tokio::test]
async fn workflow_view_exposes_repo_roles_with_resolution_and_doctor_problems() {
    let b = roles_board().await;
    let widgets = b.h.dir.path().join("widgets");
    let broken_repo = b.h.dir.path().join("broken-repo");
    if !init_git_origin(&widgets, "https://github.com/acme/widgets.git")
        || !init_git_origin(&broken_repo, "https://github.com/acme/broken.git")
    {
        return;
    }
    std::fs::write(
        widgets.join(".inspan.json"),
        json!({
            "version": 1,
            "roles": {
                "design": {"description": "System architect", "side": "worker", "tier": "senior"},
                "image-gen": {"description": "Image creator", "side": "worker", "tier": "mid", "needs": ["imagegen"]},
                "blind-judge": {"description": "Independent judge", "side": "reviewer", "needs": ["imagegen"]}
            },
            "profiles": {
                "docs": {"models": {"reviewer": {"provider": "codex", "model": "gpt-6.2-sol"}}}
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        broken_repo.join(".inspan.json"),
        json!({
            "version": 1,
            "roles": {
                "bad": {"description": "Bad side", "side": "nobody"}
            }
        })
        .to_string(),
    )
    .unwrap();
    b.h.fake.set_projects(vec![
        json!({"id": "p-widgets", "title": "Widgets", "workspaceRoot": widgets.to_string_lossy()}),
        json!({"id": "p-broken", "title": "Broken", "workspaceRoot": broken_repo.to_string_lossy()}),
    ]);
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "tiers": {"mid": {"provider": "claudeAgent", "model": "claude-opus-5-5"}},
            "repos": {
                "Acme/Widgets": {
                    "roles": {
                        "image-gen": {"tier": "mid"},
                        "scout": {"tier": "senior"}
                    }
                },
                "acme/orphan": {
                    "roles": {
                        "triage": {"pool": "opus"}
                    }
                }
            }
        }),
    );

    let view = b.get("/api/settings/workflow").await;
    let groups = view["roles"].as_array().unwrap();
    let group_of = |key: &str| {
        groups
            .iter()
            .find(|g| g["key"].as_str().is_some_and(|k| k.eq_ignore_ascii_case(key)))
            .unwrap_or_else(|| panic!("missing role group {key}: {view}"))
    };

    let w = group_of("acme/widgets");
    assert_eq!(w["projectId"], "p-widgets");
    assert_eq!(w["title"], "Widgets");
    assert_eq!(w["key"], "Acme/Widgets");
    assert_eq!(w["editable"], true);
    assert_eq!(w["catalog"], ".inspan.json");
    assert_eq!(w["problems"], json!([]));
    let w_roles = w["roles"].as_array().unwrap();
    let r_of = |n: &str| w_roles.iter().find(|r| r["role"] == n).unwrap_or_else(|| panic!("no role {n}: {w}"));

    let design = r_of("design");
    assert_eq!(design["description"], "System architect");
    assert_eq!(design["side"], "worker");
    assert_eq!(design["tier"], "senior");
    assert_eq!(design["needs"], json!([]));
    assert_eq!(design["binding"], Value::Null);
    assert_eq!(design["source"], "built-in tier");
    assert_eq!(design["via"], "tiers.senior");
    assert_eq!(design["target"], "claude-opus-5-5 effort high on claudeAgent");
    assert!(design["line"].as_str().unwrap().contains("role design:"), "{design}");
    assert_eq!(design["info"], json!([]));
    assert_eq!(design["problems"], json!([]));

    let img = r_of("image-gen");
    assert_eq!(img["binding"], json!({"tier": "mid"}));
    assert_eq!(img["source"], "user tier");
    assert_eq!(img["via"], "tiers.mid");
    assert!(
        img["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("needs imagegen")),
        "bound role unmet needs is a doctor problem: {img}"
    );

    let judge = r_of("blind-judge");
    assert_eq!(judge["via"], "models.reviewer");
    assert_eq!(judge["binding"], Value::Null);
    assert!(
        judge["info"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i.as_str().unwrap().contains("resolves through models.reviewer")),
        "{judge}"
    );
    assert!(
        judge["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("under profile docs")),
        "profile unmet needs is a doctor problem: {judge}"
    );

    let unused = w["unusedBindings"].as_array().unwrap();
    assert_eq!(unused.len(), 1, "{w}");
    assert_eq!(unused[0]["role"], "scout");
    assert_eq!(unused[0]["binding"], json!({"tier": "senior"}));
    assert_eq!(unused[0]["unused"], true);
    assert_eq!(unused[0]["editable"], true);
    assert!(unused[0]["warning"].as_str().unwrap().contains("declares no role 'scout'"), "{unused:?}");

    let brk = group_of("acme/broken");
    assert_eq!(brk["roles"], json!([]));
    assert!(
        brk["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains(".inspan.json.roles.bad.side")),
        "repo catalog problem surfaces on the repo group: {brk}"
    );

    let orphan = group_of("acme/orphan");
    assert_eq!(orphan["projectId"], Value::Null);
    assert_eq!(orphan["key"], "acme/orphan");
    assert_eq!(orphan["editable"], true);
    assert_eq!(orphan["roles"], json!([]));
    assert_eq!(orphan["unusedBindings"][0]["role"], "triage");
    assert_eq!(orphan["unusedBindings"][0]["unused"], false);
    assert_eq!(orphan["unusedBindings"][0]["warning"], Value::Null);

    // Built-in tier falls back to models.<side> with info when T3 does not offer Claude.
    b.h.fake.set_providers(vec![provider("codex", "codex", &["gpt-6.2-sol"])]);
    write_workflow_json(&b, &json!({"version": 1}));
    let fallback_view = b.get("/api/settings/workflow").await;
    let fw = fallback_view["roles"].as_array().unwrap().iter().find(|g| g["key"] == "acme/widgets").unwrap();
    let fdesign = fw["roles"].as_array().unwrap().iter().find(|r| r["role"] == "design").unwrap();
    assert_eq!(fdesign["via"], "models.worker");
    assert!(
        fdesign["info"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i.as_str().unwrap().contains("built-in default for tier senior")),
        "{fdesign}"
    );
}

#[tokio::test]
async fn workflow_tier_routes_save_validate_prevent_broken_state_and_clean_up() {
    let b = roles_board().await;
    let view = b.get("/api/settings/workflow").await;
    let mut rev = view["modelsRev"].as_u64().unwrap();
    let session = view["modelsSession"].as_str().unwrap().to_string();

    // Missing CSRF is rejected.
    let no_csrf = b
        .request("PUT", "/api/settings/workflow/tiers")
        .json(&json!({"tier": "senior", "value": {"mode": "pool", "pool": "opus"}, "rev": rev}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);

    // Save single pool, single model (any instance), single model (explicit provider), and fallback list.
    let cases = [
        ("senior", json!({"mode": "pool", "pool": "opus"}), json!({"pool": "opus"})),
        (
            "mid",
            json!({"mode": "model", "model": "gpt-6.2-sol", "effort": "high"}),
            json!({"model": "gpt-6.2-sol", "effort": "high"}),
        ),
        (
            "Custom",
            json!([
                {"mode": "pool", "pool": "opus"},
                {"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "effort": "high"}
            ]),
            json!([
                {"pool": "opus"},
                {"provider": "codex", "model": "gpt-6.2-sol", "effort": "high"}
            ]),
        ),
        (
            "custom",
            json!([{"mode": "model", "provider": "codex", "model": "gpt-6.2-sol"}]),
            json!({"provider": "codex", "model": "gpt-6.2-sol"}),
        ),
    ];
    for (tier, sent, want) in cases {
        let (code, body) = send_wf(
            &b,
            "PUT",
            "/api/settings/workflow/tiers",
            &json!({"tier": tier, "value": sent, "rev": rev, "session": session}),
        )
        .await;
        assert_eq!(code, 200, "{tier}: {body}");
        rev = body["modelsRev"].as_u64().unwrap();
        let on_disk = read_workflow_json(&b);
        let saved_key = if tier.eq_ignore_ascii_case("custom") { "Custom" } else { tier };
        assert_eq!(on_disk["tiers"][saved_key], want, "{tier}: {on_disk}");
    }

    // Invalid inputs are refused with 400 and leave the file untouched.
    let before = read_workflow_json(&b);
    let bad_puts = [
        (json!({"tier": "", "value": {"mode": "pool", "pool": "opus"}, "rev": rev}), "is not a tier name"),
        (json!({"tier": "bad tier", "value": {"mode": "pool", "pool": "opus"}, "rev": rev}), "is not a tier name"),
        (json!({"tier": "fast", "value": [], "rev": rev}), "at least one"),
        (json!({"tier": "fast", "value": {"tier": "senior"}, "rev": rev}), "tier fast"),
        (json!({"tier": "fast", "value": {"mode": "pool", "pool": "ghost"}, "rev": rev}), "ghost"),
        (json!({"tier": "fast", "value": {"mode": "model", "provider": "codex", "model": "nope"}, "rev": rev}), "nope"),
        (json!({"tier": "fast", "rev": rev}), "value"),
    ];
    for (payload, needle) in bad_puts {
        let (code, body) = send_wf(&b, "PUT", "/api/settings/workflow/tiers", &payload).await;
        assert_eq!(code, 400, "{payload}: {body}");
        assert!(body["error"].as_str().unwrap().contains(needle), "{payload}: {body}");
    }
    assert_eq!(read_workflow_json(&b), before);

    // Stale rev / wrong session return 409.
    let (code, _) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/tiers",
        &json!({"tier": "fast", "value": {"mode": "pool", "pool": "opus"}, "rev": rev + 1}),
    )
    .await;
    assert_eq!(code, 409);
    let (code, _) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/tiers",
        &json!({"tier": "senior", "rev": rev, "session": "other-session"}),
    )
    .await;
    assert_eq!(code, 409);

    // Bind roles to both built-in `senior` and custom `Custom`.
    let (code, view) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/widgets", "role": "design", "value": {"tier": "custom"}, "rev": rev}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();
    let (code, view) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/widgets", "role": "triage", "value": {"tier": "senior"}, "rev": rev}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();

    // Deleting custom tier while referenced by a role binding is refused!
    let (code, body) =
        send_wf(&b, "DELETE", "/api/settings/workflow/tiers", &json!({"tier": "custom", "rev": rev})).await;
    assert_eq!(code, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("acme/widgets role design"), "{body}");
    assert!(read_workflow_json(&b)["tiers"].get("Custom").is_some());

    // Deleting built-in tier override `senior` SUCCEEDS even while `triage` references `{tier: "senior"}`.
    let (code, view) =
        send_wf(&b, "DELETE", "/api/settings/workflow/tiers", &json!({"tier": "senior", "rev": rev})).await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();
    assert!(read_workflow_json(&b)["tiers"].get("senior").is_none());

    // Clear the referencing role binding, then delete `custom` and `mid` -> empty `tiers` object is removed.
    let (code, view) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/widgets", "role": "design", "rev": rev}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();
    for tier in ["custom", "mid"] {
        let (code, view) =
            send_wf(&b, "DELETE", "/api/settings/workflow/tiers", &json!({"tier": tier, "rev": rev})).await;
        assert_eq!(code, 200, "{tier}: {view}");
        rev = view["modelsRev"].as_u64().unwrap();
    }
    assert!(read_workflow_json(&b).get("tiers").is_none(), "empty tiers object is dropped");

    // Idempotent delete of unset tier succeeds without bumping rev.
    let (code, view) =
        send_wf(&b, "DELETE", "/api/settings/workflow/tiers", &json!({"tier": "fast", "rev": rev})).await;
    assert_eq!(code, 200, "{view}");
    assert_eq!(view["modelsRev"].as_u64(), Some(rev));
}

#[tokio::test]
async fn workflow_repo_role_routes_save_validate_conflict_and_clean_up() {
    let b = roles_board().await;
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "tiers": {"research": {"pool": "opus"}},
            "repos": {
                "Acme/Widgets": {"passes": ["pr"], "roles": {"Design": {"tier": "senior"}}}
            }
        }),
    );
    let view = b.get("/api/settings/workflow").await;
    let mut rev = view["modelsRev"].as_u64().unwrap();
    let session = view["modelsSession"].as_str().unwrap().to_string();

    // Update existing role (case-insensitive repo & role spelling preserved), add model, pool, {mode: "tier"}, list.
    let (code, view) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/repos/roles",
        &json!({
            "repo": "acme/widgets",
            "role": "design",
            "value": {"mode": "tier", "tier": "Research"},
            "rev": rev,
            "session": session
        }),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();
    let (code, view) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/repos/roles",
        &json!({
            "repo": "ACME/widgets",
            "role": "security",
            "value": [
                {"mode": "pool", "pool": "opus"},
                {"mode": "model", "model": "gpt-6.2-sol", "effort": "high"}
            ],
            "rev": rev
        }),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();
    let lab = "gitlab.acme.example/team/widgets";
    let (code, view) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/repos/roles",
        &json!({
            "repo": lab,
            "role": "triage",
            "value": {"mode": "model", "provider": "claudeAgent", "model": "claude-haiku-5-5"},
            "rev": rev
        }),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();

    let on_disk = read_workflow_json(&b);
    assert_eq!(
        on_disk["repos"]["Acme/Widgets"]["roles"],
        json!({
            "Design": {"tier": "research"},
            "security": [{"pool": "opus"}, {"model": "gpt-6.2-sol", "effort": "high"}]
        })
    );
    assert_eq!(
        on_disk["repos"][lab]["roles"],
        json!({"triage": {"provider": "claudeAgent", "model": "claude-haiku-5-5"}})
    );

    // Refusals: bad repo, bad/builtin role, unknown tier, mixed tier keys, tier in list, bad model/pool.
    let refusals = [
        (json!({"repo": "widgets", "role": "design", "value": {"tier": "senior"}, "rev": rev}), "is not a repository"),
        (
            json!({"repo": "acme/widgets", "role": "worker", "value": {"tier": "senior"}, "rev": rev}),
            "built-in model role",
        ),
        (
            json!({"repo": "acme/widgets", "role": "reviewer", "value": {"tier": "senior"}, "rev": rev}),
            "built-in model role",
        ),
        (
            json!({"repo": "acme/widgets", "role": "bad role", "value": {"tier": "senior"}, "rev": rev}),
            "is not a role name",
        ),
        (json!({"repo": "acme/widgets", "role": "design", "value": {"tier": "ghost"}, "rev": rev}), "names no tier"),
        (
            json!({"repo": "acme/widgets", "role": "design", "value": {"tier": "senior", "pool": "opus"}, "rev": rev}),
            "tier alone",
        ),
        (json!({"repo": "acme/widgets", "role": "design", "value": [{"tier": "senior"}], "rev": rev}), "role design"),
        (
            json!({"repo": "acme/widgets", "role": "design", "value": {"mode": "pool", "pool": "ghost"}, "rev": rev}),
            "ghost",
        ),
    ];
    for (payload, needle) in refusals {
        let (code, body) = send_wf(&b, "PUT", "/api/settings/workflow/repos/roles", &payload).await;
        assert_eq!(code, 400, "{payload}: {body}");
        assert!(body["error"].as_str().unwrap().contains(needle), "{payload}: {body}");
    }
    assert_eq!(read_workflow_json(&b), on_disk);

    // Outside edit causes 409 on stale rev.
    let mut outside = on_disk.clone();
    outside["passes"] = json!(["pr"]);
    write_workflow_json(&b, &outside);
    let (code, _) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": lab, "role": "triage", "rev": rev}),
    )
    .await;
    assert_eq!(code, 409);
    rev = b.get("/api/settings/workflow").await["modelsRev"].as_u64().unwrap();

    // Cleanup cascade: removing role removes empty `roles` while keeping sibling `passes`;
    // removing last binding on `lab` removes empty `lab` entry.
    for (repo, role) in [("acme/widgets", "design"), ("acme/widgets", "security"), (lab, "triage")] {
        let (code, view) = send_wf(
            &b,
            "DELETE",
            "/api/settings/workflow/repos/roles",
            &json!({"repo": repo, "role": role, "rev": rev}),
        )
        .await;
        assert_eq!(code, 200, "{repo}/{role}: {view}");
        rev = view["modelsRev"].as_u64().unwrap();
    }
    let after = read_workflow_json(&b);
    assert_eq!(after["repos"], json!({"Acme/Widgets": {"passes": ["pr"]}}));

    // Removing the only role on a repo with no other slots removes `repos` entirely.
    write_workflow_json(&b, &json!({"version": 1, "repos": {"acme/solo": {"roles": {"sec": {"tier": "fast"}}}}}));
    rev = b.get("/api/settings/workflow").await["modelsRev"].as_u64().unwrap();
    let (code, view) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/solo", "role": "sec", "rev": rev}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    rev = view["modelsRev"].as_u64().unwrap();
    assert_eq!(read_workflow_json(&b), json!({"version": 1}));

    // Idempotent delete of absent binding succeeds without bumping rev.
    let (code, view) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/solo", "role": "sec", "rev": rev}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    assert_eq!(view["modelsRev"].as_u64(), Some(rev));
}

#[tokio::test]
async fn pool_rename_and_swap_update_tiers_and_repo_role_bindings() {
    let b = Board::start(H::new()).await;
    let pool_a = json!({"driver": "claudeAgent", "model": "claude-opus-5-5", "members": [{"instanceId": "claude-a"}]});
    let pool_b = json!({"driver": "codex", "model": "gpt-6.2-sol", "members": [{"instanceId": "codex-b"}]});
    let before_cfg = json!({"pools": {"opus": pool_a, "spare": pool_b}});
    b.write(&before_cfg.to_string());
    b.h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex-b", "codex", &["gpt-6.2-sol"]),
    ]);
    // Include an unrelated pre-existing schema error (`passes: "bad"`) so we verify the swap still rewrites
    // tier and role pool references rather than leaving them pointing at the swapped pool names.
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "passes": "bad",
            "tiers": {
                "senior": {"pool": "opus"},
                "mixed": [{"pool": "spare"}, {"provider": "claude-a", "model": "claude-opus-5-5"}]
            },
            "repos": {
                "acme/widgets": {
                    "roles": {
                        "design": {"pool": "opus"},
                        "security": [{"pool": "opus"}, {"pool": "spare"}],
                        "triage": {"tier": "senior"}
                    }
                }
            }
        }),
    );

    // Swap `opus` <-> `spare` in one save (distinct pools & members).
    let swapped_cfg = json!({"pools": {"opus": pool_b, "spare": pool_a}});
    let revision = b.settings().await["revision"].clone();
    let (status, body) = b
        .put(&json!({
            "revision": revision,
            "file": swapped_cfg,
            "renames": {"opus": "spare", "spare": "opus"}
        }))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["warnings"], json!([]), "pool rename must succeed despite unrelated workflow.json error: {body}");
    let after_swap = read_workflow_json(&b);
    assert_eq!(after_swap["tiers"]["senior"], json!({"pool": "spare"}));
    assert_eq!(
        after_swap["tiers"]["mixed"],
        json!([{"pool": "opus"}, {"provider": "claude-a", "model": "claude-opus-5-5"}])
    );
    assert_eq!(after_swap["repos"]["acme/widgets"]["roles"]["design"], json!({"pool": "spare"}));
    assert_eq!(after_swap["repos"]["acme/widgets"]["roles"]["security"], json!([{"pool": "spare"}, {"pool": "opus"}]));
    assert_eq!(after_swap["repos"]["acme/widgets"]["roles"]["triage"], json!({"tier": "senior"}));
}

#[tokio::test]
async fn malformed_repo_roles_container_is_rejected_and_preserved() {
    let b = roles_board().await;
    let saved = json!({"version": 1, "repos": {"acme/widgets": {"roles": [{"tier": "senior"}]}}});
    write_workflow_json(&b, &saved);
    let rev = b.get("/api/settings/workflow").await["modelsRev"].as_u64().unwrap();

    let (code, body) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/widgets", "role": "design", "value": {"tier": "senior"}, "rev": rev}),
    )
    .await;
    assert_eq!(code, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("must be a JSON object"), "{body}");
    assert_eq!(read_workflow_json(&b), saved, "PUT must not clobber malformed roles container");

    let (code, body) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/widgets", "role": "design", "rev": rev}),
    )
    .await;
    assert_eq!(code, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("must be a JSON object"), "{body}");
    assert_eq!(read_workflow_json(&b), saved, "DELETE must not drop malformed roles container");
}

#[tokio::test]
async fn through_side_role_inherits_side_model_doctor_problems() {
    let b = roles_board().await;
    let widgets = b.h.dir.path().join("widgets");
    if !init_git_origin(&widgets, "https://github.com/acme/widgets.git") {
        return;
    }
    std::fs::write(
        widgets.join(".inspan.json"),
        json!({
            "version": 1,
            "roles": {
                "design": {"description": "System architect", "side": "worker"}
            }
        })
        .to_string(),
    )
    .unwrap();
    b.h.fake.set_projects(vec![json!({
        "id": "p-widgets",
        "title": "Widgets",
        "workspaceRoot": widgets.to_string_lossy()
    })]);
    write_workflow_json(&b, &json!({"version": 1, "models": {"worker": {"pool": "removed-pool"}}}));

    let view = b.get("/api/settings/workflow").await;
    let design = &view["roles"][0]["roles"][0];
    assert_eq!(design["role"], "design");
    assert_eq!(design["via"], "models.worker");
    assert!(
        design["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("removed-pool")),
        "inherited side-model missing pool must surface in role problems: {design}"
    );
}

#[tokio::test]
async fn unrelated_tier_edits_succeed_despite_existing_dangling_role_tier_binding() {
    let b = roles_board().await;
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "tiers": {"extra": {"pool": "opus"}},
            "repos": {"acme/widgets": {"roles": {"design": {"tier": "ghost"}}}}
        }),
    );
    let mut rev = b.get("/api/settings/workflow").await["modelsRev"].as_u64().unwrap();

    let (code, view) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/tiers",
        &json!({"tier": "other", "value": {"mode": "pool", "pool": "opus"}, "rev": rev}),
    )
    .await;
    assert_eq!(code, 200, "adding unrelated tier should not fail on existing dangling binding: {view}");
    rev = view["modelsRev"].as_u64().unwrap();

    let (code, view) =
        send_wf(&b, "DELETE", "/api/settings/workflow/tiers", &json!({"tier": "extra", "rev": rev})).await;
    assert_eq!(code, 200, "deleting unrelated tier should not fail on existing dangling binding: {view}");
    assert!(read_workflow_json(&b)["tiers"].get("extra").is_none());
    assert!(read_workflow_json(&b)["tiers"].get("other").is_some());
}

#[tokio::test]
async fn failed_repo_config_load_surfaces_in_roles_and_capabilities_are_memoized() {
    let b = roles_board().await;
    let p1 = b.h.dir.path().join("repo-one");
    let p2 = b.h.dir.path().join("repo-two");
    let p3 = b.h.dir.path().join("repo-bad-json");
    let p4 = b.h.dir.path().join("repo-bad-sibling");
    if !init_git_origin(&p1, "https://github.com/acme/one.git")
        || !init_git_origin(&p2, "https://github.com/acme/two.git")
        || !init_git_origin(&p3, "https://github.com/acme/bad-json.git")
        || !init_git_origin(&p4, "https://github.com/acme/bad-sibling.git")
    {
        return;
    }
    let roles_doc = json!({
        "version": 1,
        "roles": {"design": {"description": "Architect", "side": "worker", "tier": "senior"}}
    })
    .to_string();
    std::fs::write(p1.join(".inspan.json"), &roles_doc).unwrap();
    std::fs::write(p2.join(".inspan.json"), &roles_doc).unwrap();
    std::fs::write(p3.join(".inspan.json"), "{not json").unwrap();
    std::fs::write(
        p4.join(".inspan.json"),
        json!({
            "version": 1,
            "models": {"worker": 42},
            "roles": {"design": {"description": "Architect", "side": "worker"}}
        })
        .to_string(),
    )
    .unwrap();
    b.h.fake.set_projects(vec![
        json!({"id": "p1", "title": "One", "workspaceRoot": p1.to_string_lossy()}),
        json!({"id": "p2", "title": "Two", "workspaceRoot": p2.to_string_lossy()}),
        json!({"id": "p3", "title": "BadJson", "workspaceRoot": p3.to_string_lossy()}),
        json!({"id": "p4", "title": "BadSibling", "workspaceRoot": p4.to_string_lossy()}),
    ]);

    let before_caps = b.h.fake.calls().iter().filter(|c| c.as_str() == "orchestrator_capabilities").count();
    let view = b.get("/api/settings/workflow").await;
    let after_caps = b.h.fake.calls().iter().filter(|c| c.as_str() == "orchestrator_capabilities").count();
    assert_eq!(
        after_caps - before_caps,
        1,
        "GET /api/settings/workflow should memoize base orchestrator_capabilities across all projects"
    );

    let groups = view["roles"].as_array().unwrap();
    let bad_json = groups.iter().find(|g| g["projectId"] == "p3").expect("malformed .inspan.json must appear");
    assert_eq!(bad_json["roles"], json!([]));
    assert!(!bad_json["problems"].as_array().unwrap().is_empty(), "{bad_json}");

    let bad_sibling = groups.iter().find(|g| g["projectId"] == "p4").expect("bad sibling field must appear");
    assert_eq!(bad_sibling["roles"], json!([]));
    assert!(
        bad_sibling["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("models.worker")),
        "{bad_sibling}"
    );

    // When all built-in tiers are overridden with Codex models on a Codex-only machine,
    // GET /api/settings/workflow must not send wasted Claude capability searches.
    b.h.fake.set_providers(vec![provider("codex", "codex", &["gpt-6.2-sol"])]);
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "models": {
                "ticket": {"provider": "codex", "model": "gpt-6.2-sol"},
                "worker": {"provider": "codex", "model": "gpt-6.2-sol"}
            },
            "tiers": {
                "senior": {"provider": "codex", "model": "gpt-6.2-sol"},
                "mid": {"provider": "codex", "model": "gpt-6.2-sol"},
                "fast": {"provider": "codex", "model": "gpt-6.2-sol"}
            }
        }),
    );
    let before_codex = b.h.fake.calls().iter().filter(|c| c.as_str() == "orchestrator_capabilities").count();
    let codex_view = b.get("/api/settings/workflow").await;
    let after_codex = b.h.fake.calls().iter().filter(|c| c.as_str() == "orchestrator_capabilities").count();
    assert_eq!(
        after_codex - before_codex,
        1,
        "overridden built-in tiers on Codex-only setup must not trigger Claude model searches: {codex_view}"
    );

    // When orchestrator_capabilities fails, the failure is memoized across reviewer (even with a mixed worker pool),
    // tiers, and all projects.
    let mixed_cfg = Config::from_value(json!({
        "pools": {
            "mixed": {
                "mixed": true,
                "members": [
                    {"instanceId": "claude-a", "model": "claude-opus-5-5"},
                    {"instanceId": "codex-b", "model": "gpt-6.2-sol"}
                ]
            }
        }
    }))
    .unwrap();
    let b_fail = Board::start(H::build(Vec::new(), mixed_cfg)).await;
    b_fail.h.fake.set_projects(vec![
        json!({"id": "p1", "title": "One", "workspaceRoot": p1.to_string_lossy()}),
        json!({"id": "p2", "title": "Two", "workspaceRoot": p2.to_string_lossy()}),
    ]);
    write_workflow_json(
        &b_fail,
        &json!({
            "version": 1,
            "models": {
                "worker": {"pool": "mixed"},
                "reviewer": [{"provider": "codex-b", "model": "gpt-6.2-sol"}, {"provider": "claude-a", "model": "claude-opus-5-5"}]
            }
        }),
    );
    b_fail.h.fake.fail_tool("orchestrator_capabilities");
    let before_fail = b_fail.h.fake.calls().iter().filter(|c| c.as_str() == "orchestrator_capabilities").count();
    let failed_view = b_fail.get("/api/settings/workflow").await;
    let after_fail = b_fail.h.fake.calls().iter().filter(|c| c.as_str() == "orchestrator_capabilities").count();
    assert_eq!(
        after_fail - before_fail,
        1,
        "failing orchestrator_capabilities must be memoized once per view even with mixed worker pool + reviewer list: {failed_view}"
    );
}

#[tokio::test]
async fn roles_view_normalizes_tilde_root_and_keeps_case_duplicate_repos_for_repair() {
    let b = roles_board().await;
    let home = b.h.dir.path().join("home");
    let repo_dir = home.join("tilde-widgets");
    if !init_git_origin(&repo_dir, "https://github.com/acme/widgets.git") {
        return;
    }
    std::fs::write(
        repo_dir.join(".inspan.json"),
        json!({
            "version": 1,
            "roles": {
                "qa": {"description": "QA verification", "side": "worker", "tier": "fast"}
            }
        })
        .to_string(),
    )
    .unwrap();
    // Supply a tilde-prefixed workspaceRoot so origin derivation must use the normalized slot_ctx root.
    b.h.fake.set_projects(vec![json!({
        "id": "p-tilde",
        "title": "Widgets",
        "workspaceRoot": "~/tilde-widgets"
    })]);

    // Save two case-duplicate repo entries under `repos` so both spellings must stay visible for repair.
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "repos": {
                "acme/widgets": {
                    "roles": {
                        "qa": {"provider": "codex-b", "model": "gpt-6.2-sol"}
                    }
                },
                "Acme/Widgets": {
                    "roles": {
                        "design": {"provider": "claude-a", "model": "claude-opus-5-5"}
                    }
                }
            }
        }),
    );

    let view = b.get("/api/settings/workflow").await;
    let groups = view["roles"].as_array().unwrap();
    assert_eq!(groups.len(), 2, "active project and unmatched case-duplicate repo must both appear: {view}");

    let project = groups.iter().find(|g| g["projectId"] == "p-tilde").expect("tilde project must resolve");
    assert_eq!(project["repo"], "acme/widgets", "{project}");
    assert_eq!(project["key"], "acme/widgets", "{project}");
    assert_eq!(project["editable"], true, "{project}");
    assert_eq!(project["roles"][0]["role"], "qa", "{project}");
    assert_eq!(project["roles"][0]["binding"], json!({"provider": "codex-b", "model": "gpt-6.2-sol"}), "{project}");
    assert_eq!(
        project["roles"][0]["source"], "built-in tier",
        "duplicate repo key disables user config until repaired: {project}"
    );
    assert!(
        view["repoChoices"].as_array().unwrap().iter().any(|c| c["key"] == "acme/widgets"),
        "normalized tilde project must appear in repoChoices: {view}"
    );

    let dup = groups.iter().find(|g| g["projectId"].is_null()).expect("unmatched case-duplicate repo must appear");
    assert_eq!(dup["key"], "Acme/Widgets", "{dup}");
    assert_eq!(dup["editable"], true, "{dup}");
    assert_eq!(dup["unusedBindings"][0]["role"], "design", "{dup}");
    assert_eq!(
        dup["unusedBindings"][0]["binding"],
        json!({"provider": "claude-a", "model": "claude-opus-5-5"}),
        "{dup}"
    );

    // An external write after GET must reject a stale DELETE with HTTP 409 and preserve the external edit.
    let stale_rev = view["modelsRev"].as_u64().unwrap();
    let session = view["modelsSession"].as_str().unwrap().to_string();
    write_workflow_json(
        &b,
        &json!({
            "version": 1,
            "tiers": {
                "senior": {"provider": "codex-b", "model": "gpt-6.2-sol"}
            },
            "repos": {
                "acme/widgets": {
                    "roles": {
                        "qa": {"provider": "codex-b", "model": "gpt-6.2-sol"}
                    }
                },
                "Acme/Widgets": {
                    "roles": {
                        "design": {"provider": "claude-a", "model": "claude-opus-5-5"}
                    }
                }
            }
        }),
    );
    let (status, _) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "Acme/Widgets", "role": "design", "rev": stale_rev, "session": session}),
    )
    .await;
    assert_eq!(status, 409, "external edit must fail stale delete with 409");
    assert_eq!(
        read_workflow_json(&b)["repos"]["Acme/Widgets"]["roles"]["design"],
        json!({"provider": "claude-a", "model": "claude-opus-5-5"})
    );

    // Re-reading gives the fresh rev; deleting the exact duplicate spelling repairs the duplicate.
    let fresh = b.get("/api/settings/workflow").await;
    let fresh_rev = fresh["modelsRev"].as_u64().unwrap();
    let (status, repaired) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "Acme/Widgets", "role": "design", "rev": fresh_rev, "session": session}),
    )
    .await;
    assert_eq!(status, 200, "repairing duplicate repo entry must succeed: {repaired}");
    assert_eq!(repaired["roles"].as_array().unwrap().len(), 1, "{repaired}");
    assert_eq!(repaired["roles"][0]["key"], "acme/widgets", "{repaired}");
    assert_eq!(repaired["roles"][0]["roles"][0]["source"], "role binding", "{repaired}");
}

#[tokio::test]
async fn null_role_binding_reports_set_and_provider_kind_saves_in_tiers_and_roles() {
    let b = roles_board().await;
    let widgets = b.h.dir.path().join("widgets");
    if !init_git_origin(&widgets, "https://github.com/acme/widgets.git") {
        return;
    }
    std::fs::write(
        widgets.join(".inspan.json"),
        json!({
            "version": 1,
            "roles": {
                "design": {"description": "Architect", "side": "worker", "tier": "senior"},
                "qa": {"description": "QA", "side": "worker", "tier": "fast"}
            }
        })
        .to_string(),
    )
    .unwrap();
    b.h.fake.set_projects(vec![json!({
        "id": "p-widgets",
        "title": "Widgets",
        "workspaceRoot": widgets.to_string_lossy()
    })]);
    write_workflow_json(&b, &json!({"version": 1, "repos": {"acme/widgets": {"roles": {"design": null}}}}));

    let view = b.get("/api/settings/workflow").await;
    let rows = view["roles"][0]["roles"].as_array().unwrap();
    let design = rows.iter().find(|r| r["role"] == "design").unwrap();
    let qa = rows.iter().find(|r| r["role"] == "qa").unwrap();
    assert_eq!(design["set"], true, "{design}");
    assert_eq!(design["binding"], Value::Null, "{design}");
    assert!(!design["problems"].as_array().unwrap().is_empty(), "{design}");
    assert_eq!(qa["set"], false, "{qa}");

    let mut rev = view["modelsRev"].as_u64().unwrap();
    let (code, cleared) = send_wf(
        &b,
        "DELETE",
        "/api/settings/workflow/repos/roles",
        &json!({"repo": "acme/widgets", "role": "design", "rev": rev}),
    )
    .await;
    assert_eq!(code, 200, "{cleared}");
    rev = cleared["modelsRev"].as_u64().unwrap();
    let design_after = cleared["roles"][0]["roles"].as_array().unwrap().iter().find(|r| r["role"] == "design").unwrap();
    assert_eq!(design_after["set"], false, "{design_after}");

    // Provider-kind selector ("codex" when instance id is "codex-b") saves cleanly in tiers and repo roles.
    let (code, tier_saved) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/tiers",
        &json!({
            "tier": "custom",
            "value": [{"mode": "model", "provider": "codex", "model": "gpt-6.2-sol"}, {"mode": "pool", "pool": "opus"}],
            "rev": rev
        }),
    )
    .await;
    assert_eq!(code, 200, "{tier_saved}");
    rev = tier_saved["modelsRev"].as_u64().unwrap();
    assert_eq!(
        read_workflow_json(&b)["tiers"]["custom"],
        json!([{"provider": "codex", "model": "gpt-6.2-sol"}, {"pool": "opus"}])
    );

    let (code, role_saved) = send_wf(
        &b,
        "PUT",
        "/api/settings/workflow/repos/roles",
        &json!({
            "repo": "acme/widgets",
            "role": "design",
            "value": {"mode": "model", "provider": "claudeAgent", "model": "claude-opus-5-5"},
            "rev": rev
        }),
    )
    .await;
    assert_eq!(code, 200, "{role_saved}");
    assert_eq!(
        read_workflow_json(&b)["repos"]["acme/widgets"]["roles"]["design"],
        json!({"provider": "claudeAgent", "model": "claude-opus-5-5"})
    );
}
