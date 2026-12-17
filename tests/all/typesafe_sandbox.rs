use std::path::Path;
use std::time::{Duration, Instant};

use inspan::config::Config;
use inspan::truncate;
use inspan::typesafe::{Client, TypesafeConfig};
use serde_json::{Value, json};

use crate::common::*;
use crate::typesafe::{Logs, MARKER, Mock, Reply, key_file, noul_answer, ok, start, status};

const ASK: &str = r#"typesafe.ask({ state: "private state text", questions: { private_question: { type: "noul", instructions: "Which tools should t3 order?" } } })"#;

fn access(dir: &Path, enabled: bool, sandbox: bool) -> Config {
    let typesafe = TypesafeConfig { enabled, sandbox, api_key: Some(key_file(dir)), ..TypesafeConfig::default() };
    Config { typesafe, ..Config::default() }
}

async fn with_mock(config: Config, replies: Vec<Reply>) -> (H, std::sync::Arc<Mock>) {
    let tool = json!({ "name": "t3_thread_list", "description": "List threads.", "inputSchema": { "type": "object" } });
    let h = H::build(vec![tool], config);
    let (mock, base) = start(replies).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    (h, mock)
}

fn caught(call: &str) -> String {
    format!(
        "async () => {{ try {{ return {{ ok: await {call} }}; }} catch (e) {{ return {{ name: e.name, code: e.code, message: e.message, retryAfterMs: e.retryAfterMs ?? null }}; }} }}"
    )
}

async fn listed(h: &H) -> Vec<Value> {
    let out =
        h.app.search(r#"async () => catalog.filter(t => t.server === "typesafe" || /typesafe/.test(t.name))"#).await;
    result(&out).as_array().unwrap().clone()
}

fn no_marker(what: &str, text: &str) {
    assert!(!text.contains(MARKER), "{what} shows the key: {text}");
}

#[tokio::test]
async fn typesafe_ask_answers_from_execute_with_no_t3_call() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer())]).await;

    let out = h.exec(&format!("async () => await {ASK}")).await;
    no_marker("the result", &out.text);
    assert_eq!(
        result(&out),
        json!({
            "model": "jev-1.16.0",
            "answers": { "private_question": { "type": "noul", "noul": 0.98 } },
            "usage": { "input_tokens": 120, "output_tokens": 12 }
        })
    );
    assert_eq!(
        (h.fake.calls().len(), h.fake.tool_lists()),
        (0, 0),
        "no T3 call or tool list, even from a cold catalog"
    );
    assert_eq!(mock.requests(), 1);
    let (headers, body) = mock.first();
    assert_eq!(headers["authorization"], format!("Bearer {MARKER}").as_str());
    assert!(headers.get("typesafe-danger-zone-images").is_none());
    assert!(headers.get("typesafe-danger-zone-long-context").is_none());
    assert_eq!(body["model"], "jev-1.16.0");
    assert_eq!(body["state"], "private state text");

    let usage = h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!((usage.calls, usage.input_tokens, usage.output_tokens), (1, 120, 12));
}

#[tokio::test]
async fn a_cold_t3_catalog_loads_on_the_first_t3_call() {
    let dir = tempfile::tempdir().unwrap();
    let (h, _) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer())]).await;
    let code = r#"async () => {
        const same = (await t3) === t3;
        const shown = JSON.stringify(t3);
        const named = globalThis["t" + "3"];
        await Promise.all([t3.thread_list({}), named.thread_list({})]);
        return [same, shown, typeof named.thread_list];
    }"#;
    assert_eq!(h.fake.tool_lists(), 0);
    assert_eq!(result(&h.exec(code).await), json!([true, "{}", "function"]));
    assert_eq!(h.fake.tool_lists(), 1);
    assert_eq!(h.fake.calls(), ["t3_thread_list", "t3_thread_list"]);
}

#[tokio::test]
async fn the_namespace_needs_both_opt_ins() {
    for (enabled, sandbox) in [(false, false), (true, false), (false, true)] {
        let dir = tempfile::tempdir().unwrap();
        let (h, mock) = with_mock(access(dir.path(), enabled, sandbox), vec![ok(noul_answer())]).await;
        assert!(listed(&h).await.is_empty(), "search lists typesafe with enabled={enabled} sandbox={sandbox}");
        assert_eq!(result(&h.exec("async () => typeof typesafe").await), "undefined");
        let out = h.exec(&format!("async () => await {ASK}")).await;
        let text = err_text(&out);
        assert!(text.contains("typesafe is not defined"), "{text}");
        assert!(!text.contains("Available globals: t3, typesafe"), "{text}");
        assert_eq!(mock.requests(), 0, "nothing is sent with enabled={enabled} sandbox={sandbox}");
    }

    let dir = tempfile::tempdir().unwrap();
    let (h, _) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer())]).await;
    let entries = listed(&h).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0]["name"], "typesafe.ask");
    assert_eq!(entries[0]["kind"], "typesafe");
    assert!(entries[0]["signature"].as_str().unwrap().contains("typesafe.ask(input: { state:"));
    assert_eq!(
        result(&h.exec("async () => [typeof typesafe, Object.isFrozen(typesafe)]").await),
        json!(["object", true])
    );
    let text = h.exec("async () => missing").await.text;
    assert!(text.contains("Available globals: t3, typesafe, tools"), "{text}");
}

#[tokio::test]
async fn a_reload_grants_and_withdraws_sandbox_access_in_place() {
    let h = H::new();
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    let path = h.dir.path().join("inspan-config.json");
    let write = |sandbox: bool| {
        let file = json!({ "typesafe": { "enabled": true, "sandbox": sandbox, "apiKey": key_file(h.dir.path()) } });
        std::fs::write(&path, file.to_string()).unwrap();
    };

    write(false);
    assert!(h.app.wf.reload_config().await.unwrap().restart.is_empty());
    assert!(listed(&h).await.is_empty());

    write(true);
    assert!(h.app.wf.reload_config().await.unwrap().restart.is_empty());
    assert_eq!(listed(&h).await.len(), 1);
    result(&h.exec(&format!("async () => await {ASK}")).await);

    write(false);
    h.app.wf.reload_config().await.unwrap();
    assert!(listed(&h).await.is_empty());
    assert_eq!(result(&h.exec("async () => typeof typesafe").await), "undefined");
    assert_eq!(mock.requests(), 1);
}

#[tokio::test]
async fn the_sandbox_cannot_choose_the_host_headers_or_key() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer())]).await;
    let attempts = [
        r#"{ state: "s", questions: { q: { type: "noul" } }, url: "http://127.0.0.1:9/v1/systemone" }"#,
        r#"{ state: "s", questions: { q: { type: "noul" } }, baseUrl: "https://elsewhere.example" }"#,
        r#"{ state: "s", questions: { q: { type: "noul" } }, headers: { Authorization: "Bearer other" } }"#,
        r#"{ state: "s", questions: { q: { type: "noul" } }, apiKey: "${env:HOME}" }"#,
        r#"{ state: "s", questions: { q: { type: "noul" } }, model: "https://elsewhere.example" }"#,
        r#"{ state: "s", questions: { q: { type: "noul", headers: { "TypeSafe-Danger-Zone-Images": "true" } } }, images: false, assets: { s: { format: "png", data_base64: "AA==" } } }"#,
    ];
    for input in attempts {
        let got = result(&h.exec(&caught(&format!("typesafe.ask({input})"))).await);
        assert_eq!(got["name"], "TypesafeError", "{input}: {got}");
        assert_eq!(got["code"], "invalid", "{input}: {got}");
        assert!(!got["message"].as_str().unwrap().contains("elsewhere"), "{got}");
    }
    let probe =
        "async () => [typeof __host, typeof fetch, typeof globalThis.__typesafe, Reflect.set(typesafe, 'ask', 1)]";
    assert_eq!(result(&h.exec(probe).await), json!(["undefined", "undefined", "undefined", false]));
    assert_eq!(mock.requests(), 0);
}

#[tokio::test]
async fn failures_throw_a_typed_error_with_its_code() {
    let dir = tempfile::tempdir().unwrap();
    let limited = Reply::Json(
        429,
        json!({ "detail": format!("{MARKER} private state text") }),
        vec![("retry-after", "120".into())],
    );
    let (h, mock) = with_mock(
        access(dir.path(), true, true),
        vec![status(401, json!({ "detail": MARKER })), limited.clone(), limited],
    )
    .await;

    let got = result(&h.exec(&caught(ASK)).await);
    assert_eq!(got["name"], "TypesafeError");
    assert_eq!(got["code"], "unauthorized");
    assert_eq!(got["retryAfterMs"], Value::Null);
    let got = result(&h.exec(&caught(ASK)).await);
    assert_eq!(got["code"], "rate_limited");
    assert_eq!(got["retryAfterMs"], 120_000);
    no_marker("the caught error", &got.to_string());

    let out = h.exec(&format!("async () => await {ASK}")).await;
    let text = err_text(&out);
    assert!(text.contains("TypesafeError: rate_limited:"), "{text}");
    no_marker("the uncaught error", text);
    assert!(!text.contains("private state text"), "{text}");
    assert_eq!(mock.requests(), 3);

    let usage = h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!(usage.calls, 3);
    assert_eq!(usage.outcomes, [("rate_limited".to_string(), 2), ("unauthorized".to_string(), 1)].into());
}

#[tokio::test]
async fn the_run_timeout_bounds_the_call_and_leaves_room_to_fall_back() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![Reply::Stall]).await;
    let code = caught(ASK);

    let started = Instant::now();
    let got = result(&h.run(None, &code, Some(1000)).await);
    let took = started.elapsed();
    assert_eq!(got["code"], "timeout", "{got}");
    assert!(took < Duration::from_millis(1000), "took {took:?}");
    assert!(took >= Duration::from_millis(700), "took {took:?}");

    let started = Instant::now();
    let short = caught(&ASK.replace("questions:", "timeoutMs: 300, questions:"));
    let got = result(&h.exec(&short).await);
    assert_eq!(got["code"], "timeout", "{got}");
    assert!(started.elapsed() < Duration::from_secs(2), "took {:?}", started.elapsed());

    assert_eq!(mock.requests(), 2);
    let usage = h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!(usage.outcomes, [("timeout".to_string(), 2)].into());
}

#[tokio::test]
async fn the_output_cap_applies_to_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (h, _) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer())]).await;
    let code = format!("async () => {{ const a = await {ASK}; return Array.from({{ length: 2000 }}, () => a); }}");
    let out = h.exec(&code).await;
    assert!(!out.is_error, "{}", out.text);
    assert!(out.text.chars().count() <= truncate::MAX_CHARS + 500, "{} chars", out.text.chars().count());
    assert!(out.text.contains(truncate::MARKER), "{}", &out.text[..200]);
}

#[tokio::test]
async fn logs_from_a_sandbox_call_hold_no_key_or_content() {
    let dir = tempfile::tempdir().unwrap();
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    let echo = status(400, json!({ "detail": format!("{MARKER} private state text") }));
    let (h, _) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer()), echo]).await;

    let first = h.exec(&format!("async () => {{ console.log(JSON.stringify(await {ASK})); return 1; }}")).await;
    let second = h.exec(&caught(ASK)).await;
    no_marker("the execute output", &format!("{} {}", first.text, second.text));
    assert_eq!(result(&second)["code"], "invalid");

    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    no_marker("the log", &text);
    assert!(text.contains("typesafe call") && text.contains("kinds=noul"), "{text}");
    for private in ["private_question", "private state text", "Which tools should t3 order?", "0.98"] {
        assert!(!text.contains(private), "the log shows {private}: {text}");
    }
}

#[test]
fn config_set_takes_only_a_boolean_for_sandbox_access() {
    use inspan::config_edit::{Document, Edit};
    use inspan::field;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let set = |value: Value| Edit::Set { path: field::parse("typesafe.sandbox").unwrap(), value };
    let rejected = Document::read(&path).unwrap().edit(&[set(json!(MARKER))]).unwrap_err();
    assert_eq!(rejected.errors[0].field, "typesafe.sandbox");
    assert!(!format!("{rejected} {rejected:?}").contains(MARKER));
    Document::read(&path).unwrap().edit(&[set(json!(true))]).unwrap().save().unwrap();
    let loaded = Config::load(&path).unwrap();
    assert!(loaded.typesafe.sandbox && !loaded.typesafe.enabled && !loaded.typesafe.in_sandbox());
    assert!(!Config::default().typesafe.sandbox);
}

#[tokio::test]
async fn an_answer_that_repeats_the_key_never_reaches_the_sandbox() {
    let dir = tempfile::tempdir().unwrap();
    let leaked = json!({ "level": { "type": "score", "score": 0.4, "confidence": 0.6,
        "legend": { "0": format!("low {MARKER}"), "1": "high" }, "probabilities": { "0": 0.6, "1": 0.4 } } });
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![ok(leaked)]).await;
    let out = h
        .exec(&caught(
            r#"typesafe.ask({ state: "s", questions: { level: { type: "score", criteria: ["low", "high"] } } })"#,
        ))
        .await;
    no_marker("the result", &out.text);
    assert_eq!(result(&out)["code"], "bad_response");
    assert_eq!(mock.requests(), 1);
    let usage = h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!((usage.calls, usage.input_tokens), (1, 120), "a rejected answer still bills");
}

#[tokio::test]
async fn a_call_the_run_leaves_behind_still_finishes_and_counts() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![Reply::Stall]).await;
    let left = ASK.replace("questions:", "timeoutMs: 300, questions:");
    let code = format!(r#"async () => {{ {left}; await mem.get("x"); throw new Error("a sibling failed"); }}"#);
    assert!(err_text(&h.exec(&code).await).contains("a sibling failed"));
    let started = Instant::now();
    while h.app.wf.api_usage("typesafe", None).unwrap().calls == 0 && started.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(mock.requests(), 1);
    let usage = h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!(usage.outcomes, [("timeout".to_string(), 1)].into());
}

#[tokio::test]
async fn a_short_run_still_leaves_time_to_ask() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer())]).await;
    let got = result(&h.run(None, &caught(ASK), Some(250)).await);
    assert_eq!(got["ok"]["model"], "jev-1.16.0", "{got}");
    assert_eq!(mock.requests(), 1);
}

async fn leave_running(h: &H, timeout_ms: u64) {
    let held = ASK.replace("questions:", &format!("timeoutMs: {timeout_ms}, questions:"));
    let n = inspan::typesafe_sandbox::IN_FLIGHT;
    let code = format!(
        r#"async () => {{ for (let i = 0; i < {n}; i++) {held}.catch(() => null); await mem.get("x"); return 1; }}"#
    );
    assert_eq!(result(&h.exec(&code).await), 1);
}

async fn counted(h: &H, n: usize) {
    let started = Instant::now();
    while h.app.wf.api_usage("typesafe", None).unwrap().calls < n as u64 && started.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn asks_left_running_hold_their_slots_into_later_runs() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![Reply::Stall]).await;
    let n = inspan::typesafe_sandbox::IN_FLIGHT;
    leave_running(&h, 2000).await;
    let quick = ASK.replace("questions:", "timeoutMs: 200, questions:");
    assert_eq!(result(&h.exec(&caught(&quick)).await)["code"], "timeout");
    assert_eq!(mock.requests(), n);
    counted(&h, n).await;
    assert_eq!(h.app.wf.api_usage("typesafe", None).unwrap().outcomes, [("timeout".to_string(), n as u64)].into());
    assert_eq!(mock.requests(), n);
}

#[tokio::test]
async fn an_ask_still_waiting_for_a_slot_ends_with_its_run() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![Reply::Stall]).await;
    let n = inspan::typesafe_sandbox::IN_FLIGHT;
    leave_running(&h, 500).await;
    let code = format!(r#"async () => {{ {ASK}.catch(() => null); await mem.get("x"); return 1; }}"#);
    assert_eq!(result(&h.exec(&code).await), 1);
    counted(&h, n).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(mock.requests(), n);
}

#[tokio::test]
async fn withdrawing_access_stops_an_ask_still_waiting_for_a_slot() {
    let h = H::new();
    let (mock, base) = start(vec![Reply::Stall]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    let path = h.dir.path().join("inspan-config.json");
    let write = |sandbox: bool| {
        let file = json!({ "typesafe": { "enabled": true, "sandbox": sandbox, "apiKey": key_file(h.dir.path()) } });
        std::fs::write(&path, file.to_string()).unwrap();
    };
    write(true);
    h.app.wf.reload_config().await.unwrap();

    leave_running(&h, 600).await;
    let late = caught(&ASK.replace("questions:", "timeoutMs: 2000, questions:"));
    let withdraw = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        write(false);
        h.app.wf.reload_config().await.unwrap();
    };
    let (out, ()) = tokio::join!(h.exec(&late), withdraw);
    assert_eq!(result(&out)["code"], "disabled");
    assert_eq!(mock.requests(), inspan::typesafe_sandbox::IN_FLIGHT);
}

#[tokio::test]
async fn a_run_hands_the_host_at_most_its_byte_budget_of_asks_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![Reply::Stall]).await;
    let code = r#"async () => {
        const state = Array(120).fill("x".repeat(100_000));
        const one = () => typesafe.ask({ state, questions: { q: { type: "noul" } }, timeoutMs: 1500 }).then(() => "ok", (e) => e.code);
        return await Promise.all([one(), one(), one()]);
    }"#;
    assert_eq!(result(&h.exec(code).await), json!(["timeout", "timeout", "timeout"]));
    assert_eq!(mock.requests(), 2, "the third waits in the run until its time has passed");
}

#[tokio::test]
async fn tool_descriptions_name_typesafe_only_while_agents_have_access() {
    for (sandbox, on) in [(false, false), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let (h, _) = with_mock(access(dir.path(), true, sandbox), vec![ok(noul_answer())]).await;
        let listed = inspan::mcp::handle(&h.app, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), None)
            .await
            .unwrap();
        let tools = &listed["result"]["tools"];
        assert_eq!(*tools == inspan::mcp::tools_with(&[]), !on, "{tools}");
        for tool in tools.as_array().unwrap() {
            let text = tool["description"].as_str().unwrap();
            assert_eq!(text.contains("typesafe.ask"), on, "{}: {text}", tool["name"]);
        }
    }
}

#[tokio::test]
async fn input_json_cannot_encode_is_a_typed_invalid_error() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mock) = with_mock(access(dir.path(), true, true), vec![ok(noul_answer())]).await;
    for input in [
        r#"{ state: 1n, questions: { q: { type: "noul" } } }"#,
        r#"(() => { const s = {}; s.self = s; return { state: s, questions: { q: { type: "noul" } } }; })()"#,
        "() => 1",
        r#"Symbol("x")"#,
        "{ toJSON: () => undefined }",
    ] {
        let got = result(&h.exec(&caught(&format!("typesafe.ask({input})"))).await);
        assert_eq!((got["name"].as_str(), got["code"].as_str()), (Some("TypesafeError"), Some("invalid")), "{got}");
    }
    assert_eq!(mock.requests(), 0);
}

#[test]
fn sandbox_access_refuses_an_upstream_named_typesafe() {
    let upstream = |enabled: bool| json!([{ "name": "typesafe", "transport": "stdio", "stdio": { "command": "typesafe-mcp" }, "enabled": enabled }]);
    let config = |sandbox: bool, enabled: bool| {
        Config::from_value(json!({
            "upstreams": upstream(enabled),
            "typesafe": { "enabled": true, "sandbox": sandbox, "apiKey": "${env:TYPESAFE_API_KEY}" }
        }))
    };
    let e = config(true, true).unwrap_err();
    assert_eq!(inspan::field::of(&e), "typesafe.sandbox");
    config(false, true).unwrap();
    config(true, false).unwrap();
}
