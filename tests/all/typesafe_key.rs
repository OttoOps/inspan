use std::path::PathBuf;

use inspan::config::Config;
use inspan::server;
use inspan::typesafe::{Client, TypesafeConfig};
use reqwest::Method;
use serde_json::{Value, json};

use crate::common::H;
use crate::typesafe::{Logs, MARKER, ok, start};

const KEY: &str = "/api/settings/typesafe-key";
const TEST: &str = "/api/settings/typesafe-key/test";
const OTHER: &str = "tsk-SECOND-SYNTHETIC-1216";

struct Board {
    h: H,
    root: PathBuf,
    base: String,
    http: reqwest::Client,
}

impl Board {
    fn secrets(&self) -> Vec<String> {
        let names = std::fs::read_dir(self.managed().parent().unwrap()).unwrap().flatten();
        names.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.ends_with(".inspan-lock")).collect()
    }

    async fn start(config: Config) -> Board {
        let h = H::build(Vec::new(), config);
        let (listener, addr) = server::bind(0).await.unwrap();
        let app = h.app.clone();
        tokio::spawn(async move {
            let _ = server::serve(app, listener, std::future::pending()).await;
        });
        let root = h.dir.path().to_path_buf();
        Board { h, root, base: format!("http://{addr}"), http: reqwest::Client::builder().no_proxy().build().unwrap() }
    }

    fn move_config(&mut self, root: PathBuf) {
        std::fs::create_dir_all(&root).unwrap();
        self.h.app.wf.set_config_path(root.join("inspan-config.json"));
        self.root = root;
    }

    fn config(&self) -> PathBuf {
        self.root.join("inspan-config.json")
    }

    fn managed(&self) -> PathBuf {
        self.root.join("secrets").join("typesafe-api-key")
    }

    fn write(&self, file: Value) {
        std::fs::write(self.config(), file.to_string()).unwrap();
    }

    fn text(&self) -> Option<String> {
        std::fs::read_to_string(self.config()).ok()
    }

    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (u16, String) {
        let url = format!("{}{path}", self.base);
        let mut req = self.http.request(Method::from_bytes(method.as_bytes()).unwrap(), url);
        if method != "GET" {
            req = req.header("X-Inspan-CSRF", &self.h.app.csrf);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let r = req.send().await.unwrap();
        let status = r.status().as_u16();
        let text = r.text().await.unwrap();
        assert!(!text.contains(MARKER) && !text.contains(OTHER), "{method} {path} shows the key: {text}");
        (status, text)
    }

    async fn json(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (status, text) = self.send(method, path, body).await;
        (status, serde_json::from_str(&text).unwrap())
    }

    async fn status(&self) -> Value {
        let (code, body) = self.json("GET", KEY, None).await;
        assert_eq!(code, 200, "{body}");
        body
    }

    async fn set(&self, key: &str) -> (u16, Value) {
        self.json("PUT", KEY, Some(json!({ "key": key }))).await
    }

    async fn test(&self) -> Value {
        let (code, body) = self.json("POST", TEST, None).await;
        assert_eq!(code, 200, "{body}");
        body
    }

    fn running_key(&self) -> Option<String> {
        self.h.app.config().typesafe.api_key.clone()
    }
}

fn enabled() -> Config {
    Config { typesafe: TypesafeConfig { enabled: true, ..TypesafeConfig::default() }, ..Config::default() }
}

fn test_answer() -> Value {
    json!({ "test": { "type": "noul", "noul": 0.97 } })
}

fn capture() -> (Logs, tracing::subscriber::DefaultGuard) {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let guard = tracing::subscriber::set_default(subscriber);
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    (logs, guard)
}

#[cfg(unix)]
fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn set_test_replace_and_remove_a_managed_key() {
    let (logs, _guard) = capture();
    let b = Board::start(enabled()).await;
    b.write(json!({ "typesafe": { "enabled": true } }));
    let (mock, base) = start(vec![ok(test_answer())]).await;
    b.h.app.wf.set_typesafe_client(Client::with_endpoint(&base));

    let before = b.status().await;
    assert_eq!(before["state"], "notSet");
    assert_eq!(before["editable"], true);
    assert_eq!(before["enabled"], true);
    let tested = b.test().await;
    assert_eq!((&tested["ok"], &tested["code"]), (&json!(false), &json!("no_key")), "{tested}");
    assert_eq!(mock.requests(), 0);

    let (code, set) = b.set(&format!("  {MARKER}\n")).await;
    assert_eq!(code, 200, "{set}");
    assert_eq!((&set["state"], &set["source"], &set["editable"]), (&json!("set"), &json!("managed"), &json!(true)));
    assert_eq!(std::fs::read_to_string(b.managed()).unwrap(), format!("{MARKER}\n"));
    #[cfg(unix)]
    {
        assert_eq!(mode(&b.managed()), 0o600, "the key file is private");
        assert_eq!(mode(b.managed().parent().unwrap()), 0o700, "the secrets directory is private");
    }
    let saved: Value = serde_json::from_str(&b.text().unwrap()).unwrap();
    let reference = saved["typesafe"]["apiKey"].as_str().unwrap().to_string();
    assert!(reference.starts_with("${file:") && reference.ends_with("secrets/typesafe-api-key}"), "{reference}");
    assert_eq!(saved["typesafe"]["enabled"], true, "the rest of the section is kept");
    assert_eq!(b.running_key().as_deref(), Some(reference.as_str()), "the reference applies with no restart");

    let tested = b.test().await;
    assert_eq!(tested["ok"], true, "{tested}");
    assert_eq!(tested["model"], "jev-1.16.0");
    let (headers, sent) = mock.first();
    assert_eq!(headers["authorization"], format!("Bearer {MARKER}"));
    assert_eq!(sent["questions"]["test"]["type"], "noul");
    assert_eq!(b.h.app.wf.api_usage("typesafe", None).unwrap().calls, 1, "a key test is billed, so it is counted");

    let config_text = b.text();
    let (code, replaced) = b.set(OTHER).await;
    assert_eq!(code, 200, "{replaced}");
    assert_eq!(replaced["state"], "set");
    assert_eq!(b.text(), config_text, "a replaced key leaves the config file as it was");
    assert_eq!(std::fs::read_to_string(b.managed()).unwrap(), format!("{OTHER}\n"));
    assert_eq!(b.secrets(), ["typesafe-api-key"], "no temp file is left behind");
    b.test().await;
    assert_eq!(mock.seen_headers(1)["authorization"], format!("Bearer {OTHER}"), "the next call reads the new key");

    let (_, shown) = b.send("GET", "/api/settings", None).await;
    assert!(shown.contains("typesafe-api-key"), "the settings view shows the reference: {shown}");
    b.send("GET", "/api/state", None).await;

    let (code, removed) = b.json("DELETE", KEY, None).await;
    assert_eq!(code, 200, "{removed}");
    assert_eq!(removed["state"], "notSet");
    assert!(!b.managed().exists(), "the managed key is deleted");
    let saved: Value = serde_json::from_str(&b.text().unwrap()).unwrap();
    assert_eq!(saved["typesafe"], json!({ "enabled": true }), "only the reference is cleared");
    assert_eq!(b.running_key(), None);
    let tested = b.test().await;
    assert_eq!(tested["code"], "no_key", "a removed key is not used from any cache: {tested}");
    assert_eq!(mock.requests(), 2);

    let (code, again) = b.json("DELETE", KEY, None).await;
    assert_eq!((code, &again["state"]), (200, &json!("notSet")), "removing nothing is not an error");

    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(!text.contains(MARKER) && !text.contains(OTHER), "the log shows the key");
    assert!(text.contains("typesafe call"), "{text}");
}

#[tokio::test]
async fn a_disabled_client_tests_nothing() {
    let b = Board::start(Config::default()).await;
    let (mock, base) = start(vec![ok(test_answer())]).await;
    b.h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    let (code, set) = b.set(MARKER).await;
    assert_eq!((code, &set["enabled"]), (200, &json!(false)));
    let tested = b.test().await;
    assert_eq!((&tested["ok"], &tested["code"]), (&json!(false), &json!("disabled")));
    assert_eq!(mock.requests(), 0);
}

#[tokio::test]
async fn an_external_reference_is_shown_and_never_replaced_or_deleted() {
    let b = Board::start(Config::default()).await;
    let external = b.h.dir.path().join("vault").join("typesafe.key");
    std::fs::create_dir_all(external.parent().unwrap()).unwrap();
    std::fs::write(&external, format!("{MARKER}\n")).unwrap();
    let cases = [
        (format!("${{file:{}}}", external.display()), "file", "set"),
        ("${env:INSPAN_TEST_TYPESAFE_KEY_UNSET_1216}".to_string(), "env", "unreadable"),
    ];
    for (reference, source, state) in cases {
        b.write(json!({ "typesafe": { "apiKey": reference } }));
        let before = (b.text(), std::fs::read(&external).unwrap());
        let status = b.status().await;
        assert_eq!((&status["source"], &status["state"]), (&json!(source), &json!(state)), "{status}");
        assert_eq!(status["editable"], false);
        let (code, refused) = b.set(OTHER).await;
        assert_eq!(code, 409, "{refused}");
        assert!(refused["error"].as_str().unwrap().contains("does not manage"), "{refused}");
        let (code, _) = b.json("DELETE", KEY, None).await;
        assert_eq!(code, 409);
        assert_eq!((b.text(), std::fs::read(&external).unwrap()), before, "{source}: nothing changed");
        assert!(!b.managed().parent().unwrap().exists(), "a refusal creates no secrets folder");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_at_the_managed_path_is_replaced_and_its_target_kept() {
    let b = Board::start(Config::default()).await;
    let target = b.h.dir.path().join("elsewhere.key");
    std::fs::write(&target, format!("{MARKER}\n")).unwrap();
    std::fs::create_dir_all(b.managed().parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, b.managed()).unwrap();
    let (code, _) = b.set(OTHER).await;
    assert_eq!(code, 200);
    assert!(!std::fs::symlink_metadata(b.managed()).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(b.managed()).unwrap(), format!("{OTHER}\n"));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), format!("{MARKER}\n"), "the link's target is untouched");
    let (code, _) = b.json("DELETE", KEY, None).await;
    assert_eq!(code, 200);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), format!("{MARKER}\n"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_secrets_folder_is_refused() {
    let b = Board::start(Config::default()).await;
    let vault = b.h.dir.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(vault.join("typesafe-api-key"), format!("{MARKER}\n")).unwrap();
    std::os::unix::fs::symlink(&vault, b.managed().parent().unwrap()).unwrap();
    let mode =
        |p: &std::path::Path| std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(p).unwrap().permissions());
    let vault_mode = mode(&vault);
    let (code, _) = b.set(OTHER).await;
    assert_eq!(code, 500);
    assert_eq!(b.text(), None, "no reference was written");
    let (code, _) = b.json("DELETE", KEY, None).await;
    assert_eq!(code, 500);
    assert_eq!(std::fs::read_to_string(vault.join("typesafe-api-key")).unwrap(), format!("{MARKER}\n"));
    assert_eq!(mode(&vault), vault_mode, "the linked folder keeps its mode");
    assert_eq!(b.status().await["editable"], false, "Settings offers no save it would refuse");
    b.write(json!({ "typesafe": { "apiKey": format!("${{file:{}}}", b.managed().display()) } }));
    let status = b.status().await;
    assert_eq!((&status["source"], &status["editable"]), (&json!("managed"), &json!(false)), "{status}");
}

#[tokio::test]
async fn a_replaced_key_applies_a_reference_not_yet_reloaded() {
    let b = Board::start(enabled()).await;
    let reference = format!("${{file:{}}}", b.managed().display());
    let us = inspan::typesafe::US_BASE_URL;
    b.write(json!({ "typesafe": { "enabled": true, "apiKey": reference, "baseUrl": us, "timeoutSecs": 0 } }));
    assert_eq!(b.set(OTHER).await.0, 422, "a config that fails its checks is fixed first");
    assert!(std::fs::symlink_metadata(b.managed()).is_err(), "and no key is written");
    b.write(json!({ "typesafe": { "enabled": true, "apiKey": reference, "baseUrl": us } }));
    assert_eq!(b.running_key(), None);
    assert_eq!(b.set(OTHER).await.0, 200);
    assert_eq!(b.running_key(), Some(reference), "the next call reads the key just saved");
    assert_eq!(b.h.app.config().typesafe.base_url, us, "and goes to the host the file names");
}

#[tokio::test]
async fn a_test_answer_that_does_not_fit_is_not_echoed() {
    let b = Board::start(enabled()).await;
    let (_mock, base) = start(vec![ok(json!({ "test": { "type": "noul", "noul": 1216.25 } }))]).await;
    b.h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    b.write(json!({ "typesafe": { "enabled": true } }));
    assert_eq!(b.set(OTHER).await.0, 200);
    let tested = b.test().await;
    assert_eq!(tested["code"], "bad_response");
    assert!(!tested.to_string().contains("1216"), "{tested}");
}

#[tokio::test]
async fn a_folder_at_the_key_path_is_left_alone() {
    let b = Board::start(Config::default()).await;
    std::fs::create_dir_all(b.managed().join("inner")).unwrap();
    assert_eq!(b.set(OTHER).await.0, 500);
    assert_eq!(b.text(), None, "no reference was written");
    assert!(b.managed().join("inner").is_dir(), "the folder is where it was");
    assert_eq!(b.secrets(), ["typesafe-api-key"], "nothing was moved aside");
    let status = b.status().await;
    assert_eq!((&status["source"], &status["editable"]), (&Value::Null, &json!(false)), "{status}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_second_writer_waits_for_the_key_lock() {
    let b = Board::start(Config::default()).await;
    std::fs::create_dir_all(b.managed().parent().unwrap()).unwrap();
    let lock = b.managed().with_file_name(".typesafe-api-key.inspan-lock");
    let held = std::fs::File::create(&lock).unwrap();
    held.lock().unwrap();
    let put = tokio::spawn({
        let (base, http, csrf) = (b.base.clone(), b.http.clone(), b.h.app.csrf.clone());
        async move {
            let r = http.put(format!("{base}{KEY}")).header("X-Inspan-CSRF", csrf).json(&json!({ "key": OTHER }));
            r.send().await.unwrap().status().as_u16()
        }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(b.text(), None, "the save waits while another inspan holds the key lock");
    held.unlock().unwrap();
    assert_eq!(put.await.unwrap(), 200);
    assert!(b.text().unwrap().contains("typesafe-api-key"));
}

#[tokio::test]
async fn a_literal_key_in_the_file_is_refused_and_not_shown() {
    let b = Board::start(Config::default()).await;
    b.write(json!({ "typesafe": { "apiKey": MARKER } }));
    let before = b.text();
    let status = b.status().await;
    assert_eq!(
        (&status["state"], &status["source"], &status["editable"]),
        (&json!("unreadable"), &Value::Null, &json!(false))
    );
    assert_eq!(b.set(OTHER).await.0, 409);
    assert_eq!(b.json("DELETE", KEY, None).await.0, 409);
    assert_eq!(b.text(), before);
}

#[tokio::test]
async fn a_bad_key_or_body_is_refused_without_echoing_it() {
    let b = Board::start(Config::default()).await;
    for key in ["", "   ", &format!("{MARKER} {MARKER}"), &format!("{MARKER}\u{e9}")] {
        let (code, refused) = b.set(key).await;
        assert_eq!(code, 422, "{refused}");
    }
    for body in [json!({ "key": 1216 }), json!({ "key": MARKER, "extra": MARKER }), json!([MARKER])] {
        let (code, _) = b.json("PUT", KEY, Some(body)).await;
        assert_eq!(code, 400);
    }
    assert_eq!(b.text(), None);
    assert!(!b.managed().exists());
}

#[tokio::test]
async fn the_key_routes_need_the_csrf_token_and_a_local_origin() {
    let b = Board::start(Config::default()).await;
    for (method, path) in [("PUT", KEY), ("DELETE", KEY), ("POST", TEST)] {
        let url = format!("{}{path}", b.base);
        let req =
            || b.http.request(Method::from_bytes(method.as_bytes()).unwrap(), &url).json(&json!({ "key": MARKER }));
        assert_eq!(req().send().await.unwrap().status(), 403, "{method} {path} with no token");
        let foreign = req().header("X-Inspan-CSRF", &b.h.app.csrf).header("origin", "https://evil.example");
        assert_eq!(foreign.send().await.unwrap().status(), 403, "{method} {path} from another origin");
    }
    assert_eq!(b.text(), None);
    assert!(!b.managed().exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_config_save_puts_the_old_state_back() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let mut b = Board::start(Config::default()).await;
    b.move_config(b.h.dir.path().join("conf"));
    b.write(json!({ "board": { "feed": 7 } }));
    std::fs::create_dir_all(b.managed().parent().unwrap()).unwrap();
    std::fs::write(b.managed(), "orphan\n").unwrap();
    let dir = b.root.clone();
    let lock = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
    let before = b.text();

    lock(0o500);
    let (code, _) = b.set(MARKER).await;
    lock(0o700);
    assert_eq!(code, 500);
    assert_eq!(b.text(), before, "the config file is unchanged");
    assert_eq!(std::fs::read_to_string(b.managed()).unwrap(), "orphan\n", "the old key file is put back");
    assert_eq!(b.running_key(), None);

    let target = b.h.dir.path().join("elsewhere.key");
    std::fs::write(&target, "kept\n").unwrap();
    std::fs::remove_file(b.managed()).unwrap();
    std::os::unix::fs::symlink(&target, b.managed()).unwrap();
    lock(0o500);
    let (code, _) = b.set(MARKER).await;
    lock(0o700);
    assert_eq!(code, 500);
    assert_eq!(std::fs::read_link(b.managed()).unwrap(), target, "a link at the path is put back");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept\n");

    std::fs::remove_file(b.managed()).unwrap();
    let (code, _) = b.set(MARKER).await;
    assert_eq!(code, 200);
    let reference = b.running_key();
    let before = b.text();
    lock(0o500);
    let (code, _) = b.json("DELETE", KEY, None).await;
    lock(0o700);
    assert_eq!(code, 500);
    assert_eq!(b.text(), before, "a failed removal keeps the reference");
    assert_eq!(std::fs::read_to_string(b.managed()).unwrap(), format!("{MARKER}\n"), "and the key");
    assert_eq!(b.running_key(), reference);

    let secrets = b.managed().parent().unwrap().to_path_buf();
    std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o500)).unwrap();
    let (code, _) = b.json("DELETE", KEY, None).await;
    std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(code, 500);
    assert_ne!(b.text(), before, "the reference is cleared");
    assert_eq!(b.running_key(), None);
    let status = b.status().await;
    assert_eq!(
        (&status["state"], &status["source"], &status["editable"]),
        (&json!("notSet"), &json!("managed"), &json!(true)),
        "the file left behind shows, so Remove key can delete it"
    );
    assert_eq!(b.json("DELETE", KEY, None).await.0, 200);
    assert!(std::fs::symlink_metadata(b.managed()).is_err());
    assert_eq!(b.status().await["source"], Value::Null);
}

#[tokio::test]
async fn a_settings_save_that_repeats_the_key_is_refused() {
    let b = Board::start(Config::default()).await;
    let revision = b.json("GET", "/api/settings", None).await.1["revision"].clone();
    let bodies = [
        format!(
            r#"{{"revision": {revision}, "file": {{"typesafe": {{"apiKey": "{MARKER}", "apiKey": "${{env:TYPESAFE_API_KEY}}"}}}}}}"#
        ),
        format!(
            r#"{{"revision": {revision}, "file": {{"typesafe": {{"apiKey": "{MARKER}"}}, "typesafe": {{"apiKey": "${{env:K}}"}}}}}}"#
        ),
    ];
    for (body, field) in bodies.iter().zip(["typesafe.apiKey", "typesafe"]) {
        let url = format!("{}/api/settings", b.base);
        let req = b.http.put(url).header("X-Inspan-CSRF", &b.h.app.csrf).header("content-type", "application/json");
        let r = req.body(body.clone()).send().await.unwrap();
        assert_eq!(r.status(), 422);
        let text = r.text().await.unwrap();
        assert!(!text.contains(MARKER), "{text}");
        let said: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(said["errors"][0]["field"], field, "{said}");
    }
    assert_eq!(b.text(), None, "nothing was written");
}
