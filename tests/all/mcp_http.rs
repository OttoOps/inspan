use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use crate::common::*;
use inspan::server;
use serde_json::{Value, json};

struct Srv {
    base: String,
    http: reqwest::Client,
    _h: H,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Srv {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

async fn start(h: H) -> Srv {
    let (listener, addr) = server::bind(0).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = h.app.clone();
    tokio::spawn(async move {
        server::serve(app, listener, async move {
            let _ = rx.await;
        })
        .await
        .unwrap();
    });
    Srv {
        base: format!("http://{addr}"),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        _h: h,
        stop: Some(tx),
    }
}

impl Srv {
    async fn rpc(&self, body: Value, thread: Option<&str>) -> reqwest::Response {
        let mut req = self
            .http
            .post(format!("{}/mcp", self.base))
            .header("MCP-Protocol-Version", "2025-06-18")
            .header("Accept", "application/json, text/event-stream")
            .json(&body);
        if let Some(t) = thread {
            req = req.header("X-T3-Thread", t);
        }
        req.send().await.unwrap()
    }

    async fn call(&self, tool: &str, args: Value, thread: Option<&str>) -> Value {
        let r = self
            .rpc(
                json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": tool, "arguments": args}}),
                thread,
            )
            .await;
        assert_eq!(r.status(), 200);
        r.json::<Value>().await.unwrap()["result"].clone()
    }
}

#[tokio::test]
async fn initialize_list_and_call_over_http() {
    let h = H::with_tools();
    h.load_catalog().await;
    let s = start(h).await;

    let r = s
        .rpc(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}), None)
        .await;
    assert_eq!(r.status(), 200);
    assert!(r.headers().get("mcp-session-id").is_some());
    assert_eq!(r.headers().get("content-type").unwrap(), "application/json");
    let init: Value = r.json().await.unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "inspan");
    assert_eq!(
        init["result"]["instructions"],
        "T3 Code's tools (threads, projects, PRs, issues, schedules) and the configured MCP servers in two tools: \
         `search` the API catalog with code, then `execute` code against it. \
         When a task takes more than one T3 call, chain them in one `execute` and return only what you need, \
         instead of separate `mcp__t3-code__*` calls; background waits, delegate_task and previews stay direct. \
         For one-time process approvals or a branch push the App cannot make, search for `wf.exception` to ask the owner on the board."
    );

    let r = s.rpc(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), None).await;
    assert_eq!(r.status(), 202);

    let r = s.rpc(json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}), None).await;
    assert_eq!(r.json::<Value>().await.unwrap()["result"], json!({}));

    let list = |thread: Option<&'static str>| {
        let s = &s;
        async move {
            s.rpc(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}), thread)
                .await
                .json::<Value>()
                .await
                .unwrap()
        }
    };
    let anon = list(None).await;
    let tools = anon["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["search", "execute"]);
    assert_eq!(anon, list(Some(WORKER)).await);
    assert_eq!(anon, list(Some(BOSS)).await);
    for t in tools {
        let d = t["description"].as_str().unwrap();
        println!("{} description: {} chars (~{} tokens)", t["name"], d.len(), d.len() / 4);
        assert!(d.len() / 4 < 600, "{} description too long", t["name"]);
    }

    let r = s.call("search", json!({"code": "async () => catalog.filter(t => t.kind === 't3').length"}), None).await;
    assert_eq!(r["content"][0]["text"], r#"{"result":74}"#);
    assert!(r.get("isError").is_none());

    let code = "async () => { const { threads } = await t3.t3_thread_list({ allProjects: true, limit: 20 }); \
                const by = {}; for (const t of threads) by[t.status] = (by[t.status] ?? 0) + 1; return by }";
    let r = s.call("execute", json!({"code": code}), None).await;
    assert_eq!(r["content"][0]["text"], r#"{"result":{"idle":3}}"#);

    let r = s
        .call("execute", json!({"code": "async () => (await wf.init({ role: 'ticket' })).thread"}), Some(TICKET))
        .await;
    assert_eq!(r["content"][0]["text"], r#"{"result":"mcp:ticket"}"#);
    let r = s
        .call(
            "execute",
            json!({"code": "async () => (await wf.init({ role: 'worker' })).thread", "thread": WORKER}),
            None,
        )
        .await;
    assert_eq!(r["content"][0]["text"], r#"{"result":"mcp:worker"}"#);

    let r = s.call("execute", json!({"code": "async () => nope"}), None).await;
    assert_eq!(r["isError"], true);
    assert!(r["content"][0]["text"].as_str().unwrap().contains("Available globals"));

    let r = s.call("execute", json!({}), None).await;
    assert_eq!(r["isError"], true);
}

#[tokio::test]
async fn http_edges() {
    let s = start(H::new()).await;
    let r = s.http.get(format!("{}/mcp", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 405);
    let r = s.http.get(format!("{}/healthz", s.base)).send().await.unwrap();
    let health: Value = r.json().await.unwrap();
    assert_eq!(health["version"], env!("CARGO_PKG_VERSION"));
    assert!(health["store"].as_str().unwrap().ends_with("store.db"));
    assert_eq!(health["t3"]["connected"], true);
    let r = s
        .http
        .post(format!("{}/mcp", s.base))
        .header("Origin", "https://evil.example")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let r = s
        .http
        .post(format!("{}/mcp", s.base))
        .header("Origin", "http://localhost:3000")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let r = s.http.post(format!("{}/mcp", s.base)).body("{not json").send().await.unwrap();
    assert_eq!(r.status(), 400);
    let r = s.rpc(json!({"jsonrpc": "2.0", "id": 9, "method": "resources/list"}), None).await;
    assert_eq!(r.json::<Value>().await.unwrap()["error"]["code"], -32601);
    let r = s.rpc(json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "other", "arguments": {"code": "1"}}}), None).await;
    assert_eq!(r.json::<Value>().await.unwrap()["error"]["code"], -32602);
    let r = s.rpc(json!({"jsonrpc": "2.0", "id": 9, "method": "tools/list"}), Some("${T3CODE_THREAD_ID}")).await;
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn the_capabilities_route_lists_the_harness_providers() {
    let s = start(H::new()).await;

    let r = s.http.get(format!("{}/capabilities", s.base)).send().await.unwrap();

    assert_eq!(r.status(), 200);
    let caps: Value = r.json().await.unwrap();
    assert_eq!(caps["providers"][0]["providerInstanceId"], "claudeAgent", "{caps}");
    assert_eq!(caps["providers"][0]["driverKind"], "claudeAgent", "{caps}");
    s._h.fake.fail_tool("orchestrator_capabilities");
    let r = s.http.get(format!("{}/capabilities", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 502);
    assert!(r.json::<Value>().await.unwrap()["error"].is_string());
}

#[tokio::test]
async fn the_capabilities_route_passes_a_search_to_the_catalog() {
    let s = start(H::new()).await;
    s._h.fake.set_providers(vec![inspan::fake::provider(
        "claudeAgent",
        "claudeAgent",
        &["claude-opus-5-5", "claude-catalog-only"],
    )]);
    s._h.fake.set_short_list(1);
    let ids = |caps: &Value| -> Vec<String> {
        caps["providers"][0]["models"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["id"].as_str().map(String::from))
            .collect()
    };
    let short: Value = s.http.get(format!("{}/capabilities", s.base)).send().await.unwrap().json().await.unwrap();
    assert!(!ids(&short).contains(&"claude-catalog-only".to_string()), "{short}");
    let found: Value = s
        .http
        .get(format!("{}/capabilities?search=claude-catalog-only", s.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(ids(&found).contains(&"claude-catalog-only".to_string()), "{found}");
}

#[tokio::test]
async fn the_slots_route_resolves_slots_and_enforces_guards() {
    let h = H::new();
    let home = h.dir.path().join("home");
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    h.app.wf.set_slot_folders(inspan::slots::Folders::under(&home, None));
    h.fake.set_projects(vec![inspan::fake::project("proj:widgets", &repo.to_string_lossy())]);
    let mut th = inspan::fake::thread("mcp:caller", "running", T0);
    th["providerInstanceId"] = json!("claudeAgent");
    th["projectId"] = json!("proj:widgets");
    h.fake.put(th);
    h.app.store.ask_insert("triage:1", &json!({"kind": "triageDag"})).unwrap();
    let s = start(h).await;

    let r =
        s.http.post(format!("{}/slots", s.base)).json(&json!({"repo": repo.to_string_lossy()})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["repo"], repo.to_string_lossy().as_ref());
    assert!(v["roles"].is_array(), "{v}");

    let r = s.http.post(format!("{}/slots", s.base)).header("X-T3-Thread", "mcp:caller").send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["repo"], repo.to_string_lossy().as_ref());
    assert_eq!(v["context"]["instance"], "claudeAgent");

    let r = s.http.post(format!("{}/slots", s.base)).body("{").send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("parse error"));

    let r = s.http.post(format!("{}/slots", s.base)).json(&json!([])).send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "expected a JSON object");

    let r = s
        .http
        .post(format!("{}/slots", s.base))
        .json(&json!({"repo": repo.to_string_lossy(), "profile": "missing"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("no profile"));

    let r = s
        .http
        .post(format!("{}/slots", s.base))
        .header("X-T3-Thread", "triage:1")
        .json(&json!({"repo": repo.to_string_lossy()}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("read-only"));

    let r = s.http.get(format!("{}/slots", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 405);
}

#[tokio::test]
async fn the_slots_route_enforces_concurrency_and_wall_limits() {
    // /slots bounds concurrent slot lookups on its own semaphore without wedging execute.
    let busy_cfg = inspan::config::Config::from_value(json!({
        "maxConcurrentRuns": 1,
        "runQueueMs": 50
    }))
    .unwrap();
    let busy_h = H::build(Vec::new(), busy_cfg);
    let busy_home = busy_h.dir.path().join("home");
    let busy_repo = busy_h.dir.path().join("repo");
    std::fs::create_dir_all(&busy_repo).unwrap();
    busy_h.app.wf.set_slot_folders(inspan::slots::Folders::under(&busy_home, None));
    busy_h.fake.set_delay(std::time::Duration::from_millis(350));
    let busy_s = start(busy_h).await;
    let first_slots =
        busy_s.http.post(format!("{}/slots", busy_s.base)).json(&json!({"repo": busy_repo.to_string_lossy()})).send();
    let second_slots_and_exec = async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let h: Value =
                busy_s.http.get(format!("{}/healthz", busy_s.base)).send().await.unwrap().json().await.unwrap();
            if h["runs"]["calls"] == 1 {
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "first /slots did not start: {h}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let second = busy_s
            .http
            .post(format!("{}/slots", busy_s.base))
            .json(&json!({"repo": busy_repo.to_string_lossy()}))
            .send()
            .await
            .unwrap();
        let exec = busy_s.call("execute", json!({"code": "async () => 42"}), None).await;
        (second, exec)
    };
    let (first_resp, (second_resp, exec_resp)) = tokio::join!(first_slots, second_slots_and_exec);
    assert_eq!(first_resp.unwrap().status(), 200);
    assert_eq!(second_resp.status(), 503);
    assert!(second_resp.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("inspan is busy"));
    assert_eq!(exec_resp["isError"], Value::Null, "{exec_resp}");
    assert!(exec_resp["content"][0]["text"].as_str().unwrap().contains("42"), "{exec_resp}");

    // Cancelling a queued run decrements runs.queued while the first run stays gated.
    let cancel_cfg = inspan::config::Config::from_value(json!({
        "maxConcurrentRuns": 1,
        "runQueueMs": 5000
    }))
    .unwrap();
    let cancel_h = H::build(Vec::new(), cancel_cfg);
    let gate = inspan::fake::Gate::new();
    cancel_h.fake.fault(inspan::fake::Rule::on("sleep").gate(&gate));
    let cancel_s = start(cancel_h).await;
    let hold = cancel_s.call("execute", json!({"code": "async () => (await t3.call('sleep', { ms: 0 })).ms"}), None);
    let queued_cancel = async {
        struct Release<'a>(&'a inspan::fake::Gate);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                self.0.release();
            }
        }
        let _release = Release(&gate);
        gate.arrived().await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let h: Value =
                cancel_s.http.get(format!("{}/healthz", cancel_s.base)).send().await.unwrap().json().await.unwrap();
            if h["runs"]["running"] == 1 {
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "first run never acquired permit: {h}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let client = cancel_s.http.clone();
        let url = format!("{}/mcp", cancel_s.base);
        let queued_req = tokio::spawn(async move {
            let _ = client
                .post(url)
                .json(&json!({
                    "jsonrpc": "2.0",
                    "id": 9,
                    "method": "tools/call",
                    "params": {"name": "execute", "arguments": {"code": "async () => 1"}}
                }))
                .send()
                .await;
        });
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let h: Value =
                cancel_s.http.get(format!("{}/healthz", cancel_s.base)).send().await.unwrap().json().await.unwrap();
            if h["runs"]["queued"] == 1 && h["runs"]["running"] == 1 {
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "second run never entered queue: {h}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        queued_req.abort();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        let health = loop {
            let h: Value =
                cancel_s.http.get(format!("{}/healthz", cancel_s.base)).send().await.unwrap().json().await.unwrap();
            if h["runs"]["queued"] == 0 {
                break h;
            }
            assert!(tokio::time::Instant::now() < deadline, "queued counter leaked: {h}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        };
        assert_eq!(health["runs"]["running"], 1, "first run must still be gated when queued clears: {health}");
        health
    };
    let (_held, health) = tokio::join!(hold, queued_cancel);
    assert_eq!(health["runs"]["queued"], 0, "{health}");

    // Caller timeout_ms can exceed defaultTimeoutMs up to maxTimeoutMs, and invalid values return 400.
    let flex_cfg = inspan::config::Config::from_value(json!({
        "defaultTimeoutMs": 100,
        "maxTimeoutMs": 2000
    }))
    .unwrap();
    let flex_h = H::build(Vec::new(), flex_cfg);
    let flex_home = flex_h.dir.path().join("home");
    let flex_repo = flex_h.dir.path().join("repo");
    std::fs::create_dir_all(&flex_repo).unwrap();
    flex_h.app.wf.set_slot_folders(inspan::slots::Folders::under(&flex_home, None));
    flex_h.fake.set_delay(std::time::Duration::from_millis(250));
    let flex_s = start(flex_h).await;
    let bad = flex_s
        .http
        .post(format!("{}/slots", flex_s.base))
        .json(&json!({"repo": flex_repo.to_string_lossy(), "timeout_ms": "fast"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);
    let default_timeout = flex_s
        .http
        .post(format!("{}/slots", flex_s.base))
        .json(&json!({"repo": flex_repo.to_string_lossy()}))
        .send()
        .await
        .unwrap();
    assert_eq!(default_timeout.status(), 504);
    let raised = flex_s
        .http
        .post(format!("{}/slots", flex_s.base))
        .json(&json!({"repo": flex_repo.to_string_lossy(), "timeout_ms": 1500}))
        .send()
        .await
        .unwrap();
    assert_eq!(raised.status(), 200);

    // Caller timeout_ms is still clamped by maxTimeoutMs.
    let capped_cfg = inspan::config::Config::from_value(json!({
        "defaultTimeoutMs": 100,
        "maxTimeoutMs": 100
    }))
    .unwrap();
    let capped_h = H::build(Vec::new(), capped_cfg);
    let capped_home = capped_h.dir.path().join("home");
    let capped_repo = capped_h.dir.path().join("repo");
    std::fs::create_dir_all(&capped_repo).unwrap();
    capped_h.app.wf.set_slot_folders(inspan::slots::Folders::under(&capped_home, None));
    capped_h.fake.set_delay(std::time::Duration::from_millis(400));
    let capped_s = start(capped_h).await;
    let resp = capped_s
        .http
        .post(format!("{}/slots", capped_s.base))
        .json(&json!({"repo": capped_repo.to_string_lossy(), "timeout_ms": 60_000}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 504);
    assert!(resp.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("timed out"));
}

#[cfg(unix)]
#[tokio::test]
async fn slots_rejects_a_non_regular_config_file_without_blocking() {
    struct UnblockFifo(std::path::PathBuf);
    impl Drop for UnblockFifo {
        fn drop(&mut self) {
            let _ = std::fs::OpenOptions::new().read(true).write(true).open(&self.0);
        }
    }

    let h = H::new();
    let home = h.dir.path().join("home");
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    h.app.wf.set_slot_folders(inspan::slots::Folders::under(&home, None));
    let fifo = repo.join(".inspan.json");
    let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success(), "mkfifo failed");
    let s = start(h).await;
    let _unblock = UnblockFifo(fifo);

    let resp = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        s.http.post(format!("{}/slots", s.base)).json(&json!({"repo": repo.to_string_lossy()})).send(),
    )
    .await
    .expect("FIFO config must not block /slots")
    .unwrap();
    assert_eq!(resp.status(), 200);
    let v: Value = resp.json().await.unwrap();
    assert!(
        v["problems"].as_array().unwrap().iter().any(|p| p.as_str().is_some_and(|s| s.contains("not a regular file"))),
        "{v}"
    );
}

#[tokio::test]
async fn a_stopping_server_serves_the_board_until_its_tool_calls_finish() {
    let h = H::new();
    let (listener, addr) = server::bind(0).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let served = tokio::spawn(server::serve(h.app.clone(), listener, async move {
        let _ = rx.await;
    }));
    let s = Srv {
        base: format!("http://{addr}"),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        _h: h,
        stop: None,
    };
    let slow = s.call("execute", json!({"code": "async () => (await t3.call('sleep', { ms: 1500 })).ms"}), None);
    let stopping = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        tx.send(()).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let health: Value = s.http.get(format!("{}/healthz", s.base)).send().await.unwrap().json().await.unwrap();
        let board = s.http.get(format!("{}/api/state", s.base)).send().await.unwrap().status();
        let refused = s.call("execute", json!({"code": "async () => 1"}), None).await;
        let slots_refused = s.http.post(format!("{}/slots", s.base)).json(&json!({})).send().await.unwrap();
        let listed = s.rpc(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}), None).await.status();
        (health, board, refused, slots_refused, listed)
    };
    let (done, (health, board, refused, slots_refused, listed)) = tokio::join!(slow, stopping);
    assert_eq!(
        (health["runs"]["draining"].clone(), health["runs"]["calls"].clone()),
        (json!(true), json!(1)),
        "{health}"
    );
    assert_eq!(board, 200);
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(refused["content"][0]["text"].as_str().unwrap().contains("inspan is stopping"), "{refused}");
    assert_eq!(slots_refused.status(), 503);
    assert!(slots_refused.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("inspan is stopping"));
    assert_eq!(listed, 200);
    assert_eq!(done["isError"], Value::Null, "{done}");
    assert!(done["content"][0]["text"].as_str().unwrap().contains("1500"), "{done}");
    tokio::time::timeout(std::time::Duration::from_secs(5), served).await.unwrap().unwrap().unwrap();
    assert!(s.http.get(format!("{}/healthz", s.base)).send().await.is_err());
}

#[tokio::test]
async fn mcp_and_healthz_refuse_remote_hosts_origins_and_proxy_headers() {
    let cfg = inspan::config::Config::from_value(json!({
        "board": {
            "remote": {
                "mode": "tailscale",
                "origin": "https://board.acme.example:47732"
            }
        }
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let port = s.base.rsplit(':').next().unwrap();
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});

    // Direct loopback (127.0.0.1, localhost, [::1]) behaves as before even with board.remote set.
    for host in [format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")] {
        let r = s.http.post(format!("{}/mcp", s.base)).header("Host", &host).json(&ping).send().await.unwrap();
        assert_eq!(r.status(), 200, "POST /mcp Host={host}");
        let r = s.http.get(format!("{}/healthz", s.base)).header("Host", &host).send().await.unwrap();
        assert_eq!(r.status(), 200, "GET /healthz Host={host}");
    }
    let r =
        s.http.post(format!("{}/mcp", s.base)).header("Origin", "http://[::1]:3000").json(&ping).send().await.unwrap();
    assert_eq!(r.status(), 200);

    // Non-loopback hosts (including the configured remote board host) are refused on /mcp and /healthz.
    for host in ["evil.example:47731", "board.acme.example:47732", "127.0.0.1:0", "127.0.0.1@evil.example"] {
        let r = s.http.post(format!("{}/mcp", s.base)).header("Host", host).json(&ping).send().await.unwrap();
        assert_eq!(r.status(), 403, "POST /mcp Host={host}");
        let r = s.http.get(format!("{}/mcp", s.base)).header("Host", host).send().await.unwrap();
        assert_eq!(r.status(), 403, "GET /mcp Host={host}");
        let r = s.http.put(format!("{}/mcp", s.base)).header("Host", host).send().await.unwrap();
        assert_eq!(r.status(), 403, "PUT /mcp Host={host}");
        let r = s.http.get(format!("{}/healthz", s.base)).header("Host", host).send().await.unwrap();
        assert_eq!(r.status(), 403, "GET /healthz Host={host}");
        let r = s.http.post(format!("{}/healthz", s.base)).header("Host", host).send().await.unwrap();
        assert_eq!(r.status(), 403, "POST /healthz Host={host}");
        let r = s.http.post(format!("{}/slots", s.base)).header("Host", host).json(&json!({})).send().await.unwrap();
        assert_eq!(r.status(), 403, "POST /slots Host={host}");
        let r = s.http.get(format!("{}/slots", s.base)).header("Host", host).send().await.unwrap();
        assert_eq!(r.status(), 403, "GET /slots Host={host}");
    }

    // Non-loopback origins (including the configured remote board origin) are refused on /mcp, /healthz and /slots.
    for origin in [
        "https://evil.example",
        "https://board.acme.example:47732",
        "http://127.0.0.1@evil.example",
        "http://127.0.0.1:3000/path",
        "null",
    ] {
        let r = s.http.post(format!("{}/mcp", s.base)).header("Origin", origin).json(&ping).send().await.unwrap();
        assert_eq!(r.status(), 403, "POST /mcp Origin={origin}");
        let r = s.http.get(format!("{}/healthz", s.base)).header("Origin", origin).send().await.unwrap();
        assert_eq!(r.status(), 403, "GET /healthz Origin={origin}");
        let r =
            s.http.post(format!("{}/slots", s.base)).header("Origin", origin).json(&json!({})).send().await.unwrap();
        assert_eq!(r.status(), 403, "POST /slots Origin={origin}");
    }

    // Any proxy header is refused on /mcp, /healthz and /slots even when Host is loopback.
    for (name, value) in [
        ("Tailscale-User-Login", "alice@acme.example"),
        ("Tailscale-User-Login", ""),
        ("X-Forwarded-Host", "board.acme.example:47732"),
        ("X-Forwarded-For", "100.64.0.1"),
        ("X-Forwarded-Proto", "https"),
        ("X-Forwarded-Port", "47732"),
        ("Forwarded", "for=100.64.0.1;proto=https"),
    ] {
        let r = s.http.post(format!("{}/mcp", s.base)).header(name, value).json(&ping).send().await.unwrap();
        assert_eq!(r.status(), 403, "POST /mcp {name}={value:?}");
        let r = s.http.get(format!("{}/mcp", s.base)).header(name, value).send().await.unwrap();
        assert_eq!(r.status(), 403, "GET /mcp {name}={value:?}");
        let r = s.http.get(format!("{}/healthz", s.base)).header(name, value).send().await.unwrap();
        assert_eq!(r.status(), 403, "GET /healthz {name}={value:?}");
        let r = s.http.post(format!("{}/slots", s.base)).header(name, value).json(&json!({})).send().await.unwrap();
        assert_eq!(r.status(), 403, "POST /slots {name}={value:?}");
        let r = s.http.get(format!("{}/slots", s.base)).header(name, value).send().await.unwrap();
        assert_eq!(r.status(), 403, "GET /slots {name}={value:?}");
    }
}

#[tokio::test]
async fn the_deny_list_is_enforced_host_side() {
    let h = H::with_tools();
    h.load_catalog().await;
    for code in [
        "async () => t3.t3_project_delete({ projectId: 'p' })",
        "async () => t3.project_delete({ projectId: 'p' })",
        "async () => t3.call('t3_environment_unlink', {})",
        "async () => t3.call('environment_unlink', {})",
    ] {
        let out = h.exec(code).await;
        assert!(err_text(&out).contains("denied by the inspan deny list; do not retry it"), "{code}: {}", out.text);
    }
    assert!(!h.fake.calls().iter().any(|c| c.contains("delete") || c.contains("unlink")));
    let out = h.exec("async () => t3.call('t3_no_such_tool', {})").await;
    assert!(err_text(&out).contains("unknown T3 tool"), "{}", out.text);
    let out = h.exec("async () => (await t3.thread_list({ limit: 1 })).threads.length").await;
    assert_eq!(result(&out), json!(1));
}

#[test]
fn stdio_mode_speaks_mcp() {
    check_stdio(true);
}

#[test]
fn codex_without_a_thread_falls_back_to_the_shell() {
    check_stdio(false);
}

fn check_stdio(has_thread: bool) {
    let home = tempfile::tempdir().unwrap();
    if !has_thread {
        std::fs::write(home.path().join("state"), "not a directory").unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(["stdio", "--state-dir"])
        .arg(home.path().join("state"))
        .env("T3CODE_HOME", home.path())
        .env("INSPAN_T3_BIN", "/bin/false")
        .env("INSPAN_CONFIG", home.path().join("none.json"))
        .env("INSPAN_REQUIRE_T3_THREAD", "1")
        .env("T3CODE_THREAD_ID", if has_thread { "mcp:stdio" } else { "" })
        .env("RUST_LOG", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |v: Value| -> Value {
        writeln!(stdin, "{v}").unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let init =
        ask(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}));
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    let list = ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), if has_thread { 2 } else { 0 });
    let r = ask(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "execute",
        "arguments": {"code": "async () => (await wf.init({ role: 'overseer' })).thread"}}}));
    if has_thread {
        assert_eq!(r["result"]["content"][0]["text"], r#"{"result":"mcp:stdio"}"#);
    } else {
        assert!(init["result"]["instructions"].as_str().unwrap().contains("inspan exec -"));
        assert!(r["error"]["message"].as_str().unwrap().contains("inspan exec -"));
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
}
