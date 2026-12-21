use crate::common;

use inspan::catalog::Catalog;
use inspan::types::{sanitize_identifier, schema_to_ts};
use serde_json::json;

#[test]
fn every_fixture_tool_gets_a_signature() {
    let tools = common::fixture_tools();
    assert_eq!(tools.len(), 74);
    let cat = Catalog::build(&tools);
    assert_eq!(cat.t3_names.len(), 74);
    for e in cat.entries.iter().filter(|e| e.kind == "t3") {
        assert!(e.signature.contains(&format!("t3.{}(input", e.name)), "{}", e.signature);
        assert!(e.signature.contains("): Promise<"), "{}", e.signature);
        assert!(!e.signature.contains("*/*"), "{}", e.signature);
    }
    let decls = cat.declarations();
    let builtins: Vec<_> = cat
        .entries
        .iter()
        .filter(|e| !matches!(e.kind, "t3" | "mcp" | "status"))
        .map(|e| json!({"name": e.name, "description": e.description, "inputSchema": e.input_schema}))
        .collect();
    let raw = serde_json::to_string(&tools).unwrap().len() + serde_json::to_string(&builtins).unwrap().len();
    let per_tool: usize = cat.entries.iter().filter(|e| e.kind == "t3").map(|e| e.signature.len()).sum();
    println!(
        "TS declarations: {} chars (~{} tokens); t3 signatures {} chars; raw tool JSON {} chars (~{} tokens)",
        decls.len(),
        decls.len() / 4,
        per_tool,
        raw,
        raw / 4
    );
    assert!(decls.len() < raw, "{} declaration bytes exceed the {raw}-byte budget", decls.len());
    println!("Remaining declaration budget: {} bytes", raw - decls.len());
    assert!(decls.starts_with("declare const t3: {\n"));
}

#[test]
fn issue_reports_include_restoration_and_github_state() {
    let entries = inspan::catalog::builtins();
    for (name, prefix) in [("wf.issue", "Promise<{ "), ("wf.fileIssues", "reported: { ")] {
        let signature = &entries.iter().find(|e| e.name == name).unwrap().signature;
        let (_, report) = signature.split_once(prefix).unwrap();
        assert!(report.starts_with("added: boolean; restored?: true;"), "{name}: {report}");
        let (_, issue) = report.split_once("issue?: { ").unwrap();
        let (issue, _) = issue.split_once(" }; ticket?:").unwrap();
        for field in [
            r#"github: { state: "open" | "closed" | "unknown"; checkedAt: string | null"#,
            r#"stale: { since: string; last: string; reason: "failed" | "notFound" | "identity" } | null"#,
            "nodeId: string | null; repoId: string | null; repo: string | null; number: number | null",
            "closedAt: string | null",
            r#"history: { state: "open" | "closed" | "unknown"; seenAt: string }[] }; checkedAtLocal: string | null"#,
        ] {
            assert!(issue.contains(field), "{name} missing {field} in {issue}");
        }
    }
}

#[test]
fn the_send_signature_reads_naturally() {
    let tools = common::fixture_tools();
    let cat = Catalog::build(&tools);
    let send = cat.entries.iter().find(|e| e.name == "t3_thread_send").unwrap();
    assert!(send.signature.contains("threadId: string;"));
    assert!(send.signature.contains("mode?: \"auto\" | \"queue\" | \"steer\" | \"restart\";"));
    assert!(send.signature.contains("link?: string | null;"));
    assert!(send.signature.starts_with("/** Send a message to any thread."));
}

#[test]
fn schema_conversion_covers_the_common_keywords() {
    let s = json!({
        "type": "object",
        "$defs": {"Node": {"type": "object", "properties": {"next": {"$ref": "#/$defs/Node"}, "v": {"type": "integer"}}, "required": ["v"]}},
        "properties": {
            "id": {"type": "string", "description": "the id */ here"},
            "kind": {"enum": ["a", "b"]},
            "c": {"const": 3},
            "maybe": {"anyOf": [{"type": "string"}, {"type": "null"}]},
            "both": {"allOf": [{"type": "object", "properties": {"x": {"type": "number"}}}, {"type": "object", "properties": {"y": {"type": "number"}}}]},
            "list": {"type": "array", "items": {"type": ["string", "number"]}},
            "pair": {"type": "array", "items": [{"type": "string"}, {"type": "boolean"}]},
            "node": {"$ref": "#/$defs/Node"},
            "bag": {"type": "object", "additionalProperties": {"type": "boolean"}},
            "any": {},
            "nul": {"type": "string", "nullable": true},
            "weird-key": {"type": "string"}
        },
        "required": ["id", "kind"]
    });
    let ts = schema_to_ts(&s, 0);
    for want in [
        "/** the id *\\/ here */",
        "id: string;",
        "kind: \"a\" | \"b\";",
        "c?: 3;",
        "maybe?: string | null;",
        "x?: number;",
        "} & {",
        "list?: (string | number)[];",
        "pair?: [string, boolean];",
        "next?: unknown;",
        "v: number;",
        "bag?: Record<string, boolean>;",
        "any?: unknown;",
        "nul?: string | null;",
        "\"weird-key\"?: string;",
    ] {
        assert!(ts.contains(want), "missing {want:?} in:\n{ts}");
    }
}

#[test]
fn the_depth_guard_stops_runaway_nesting() {
    let mut s = json!({"type": "string"});
    for _ in 0..40 {
        s = json!({"type": "object", "properties": {"n": s}});
    }
    let ts = schema_to_ts(&s, 0);
    assert!(ts.contains("unknown"));
    assert!(ts.len() < 2000);
}

#[test]
fn identifiers_are_sanitized() {
    assert_eq!(sanitize_identifier("my-tool"), "my_tool");
    assert_eq!(sanitize_identifier("delete"), "delete_");
    assert_eq!(sanitize_identifier("1st"), "_1st");
    assert_eq!(sanitize_identifier("t3_thread_list"), "t3_thread_list");
}
