use inspan::config::{Config, HarnessKind};
use inspan::config_edit::effective;
use inspan::field;
use inspan::harness::{Features, ReadThread};
use serde_json::json;

use crate::common::*;

#[test]
fn the_harness_key_defaults_to_t3_code_and_stays_out_of_the_shown_config() {
    let config = Config::default();

    assert_eq!(config.harness, HarnessKind::T3code);
    assert!(effective(&config).get("harness").is_none());
    assert_eq!(Config::from_value(json!({"harness": "t3code"})).unwrap().harness, HarnessKind::T3code);
}

#[test]
fn an_unknown_harness_is_rejected_with_its_field() {
    for bad in [json!("codex"), json!(""), json!(3)] {
        let err = Config::from_value(json!({"harness": bad})).unwrap_err();
        assert_eq!(field::of(&err), "harness", "{bad}: {err:#}");
    }
}

#[tokio::test]
async fn the_service_runs_the_configured_harness_against_t3() {
    let h = H::new();

    let harness = h.app.wf.harness();
    let read = harness.read_thread(&ReadThread::latest(WORKER)).await.unwrap();

    assert_eq!(harness.name(), "t3code");
    assert_eq!(harness.features(), Features { interrupt: true, pool_moves: true });
    assert_eq!(read.thread.id, WORKER);
    assert_eq!(read.thread.status, "idle");
    assert!(h.fake.calls().iter().any(|c| c == "t3_thread_read"));
}

#[tokio::test]
async fn saving_the_running_harness_needs_no_restart() {
    let h = H::new();
    std::fs::write(h.dir.path().join("inspan-config.json"), json!({"harness": "t3code"}).to_string()).unwrap();

    let reloaded = h.app.wf.reload_config().await.unwrap();

    assert!(reloaded.restart.is_empty(), "{:?}", reloaded.restart);
    assert_eq!(h.app.config().harness, HarnessKind::T3code);
}

const AGENT_SURFACE: &[(&str, &str, &str)] = &[
    ("src/app.rs", r#"resolved == "t3_thread_launch""#, "the sandbox's launch hook spots an agent's launch"),
    ("src/app.rs", "\"t3_thread_launch succeeded, but", "the launch hook's warning names the agent's call"),
    ("src/app.rs", r#"resolved == "t3_thread_organize""#, "the sandbox defers an agent's settle of its own thread"),
    ("src/bench.rs", "await t3.t3_thread_list({ limit: 1 })", "the benchmark times a sandbox call"),
    (
        "crates/inspan-core/src/catalog.rs",
        "Pass modelSelection to t3_thread_launch,",
        "wf.pick's description tells agents where its selection goes",
    ),
    (
        "crates/inspan-core/src/config.rs",
        r#""deny": ["t3_project_delete", "t3_environment_unlink"]"#,
        "the default deny list filters the sandbox's tools",
    ),
    ("src/mcp.rs", r#"t.name === "t3_thread_send""#, "the search tool's example finds a sandbox tool"),
    (
        "src/mcp.rs",
        "await t3.t3_thread_list({ allProjects: true })",
        "the execute tool's description shows a sandbox call",
    ),
    ("src/wf.rs", "t3.t3_thread_read shows where it is", "a stall report tells the parent which sandbox call to make"),
    ("src/wf.rs", "(t3.t3_thread_read), then wf.reply", "an idle report tells the parent which sandbox call to make"),
];

fn t3_tool_names() -> Vec<String> {
    fixture_tools()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .filter(|n| n.starts_with("t3_") || *n == "orchestrator_capabilities")
        .map(String::from)
        .collect()
}

fn source_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            source_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn names_tool(text: &str, tool: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(tool).any(|(at, _)| !text[..at].ends_with(word) && !text[at + tool.len()..].starts_with(word))
}

#[test]
fn only_the_harness_and_the_fake_name_t3_tools() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let tools = t3_tool_names();
    assert!(tools.iter().any(|t| t == "t3_thread_send"), "{tools:?}");
    let mut files = Vec::new();
    for dir in ["src", "crates"] {
        source_files(&root.join(dir), &mut files);
    }
    let mut named = Vec::new();
    for path in files {
        let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let core = rel.strip_prefix("crates/inspan-core/src/").unwrap_or_default();
        if core.starts_with("harness/") || core == "fake.rs" || core.starts_with("fake/") {
            continue;
        }
        let Ok(mut text) = std::fs::read_to_string(&path) else { continue };
        for (file, needle, _why) in AGENT_SURFACE.iter().filter(|(f, ..)| *f == rel) {
            assert!(text.contains(needle), "{file} no longer names {needle}; drop it from AGENT_SURFACE");
            text = text.replace(needle, "");
        }
        named.extend(tools.iter().filter(|t| names_tool(&text, t)).map(|t| format!("{rel}: {t}")));
    }
    assert!(
        named.is_empty(),
        "call T3 through the Harness in crates/inspan-core/src/harness/, not by tool name: {named:#?}"
    );
}
