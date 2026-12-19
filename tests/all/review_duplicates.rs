use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use inspan::config::Config;
use inspan::typesafe::{Client, TypesafeConfig};
use serde_json::{Value, json};

use crate::common::{H, err_text, result};
use crate::typesafe::{Logs, MARKER, key_file};

const FIXTURE: &str = include_str!("../fixtures/review-duplicates-labeled.json");
const CALLER: &str = "worker:1222";

fn labeled() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

fn label(f: &Value) -> String {
    format!("{}:{}:{}", f["reviewer"].as_str().unwrap(), f["round"], f["id"].as_str().unwrap())
}

fn sent(fixture: &Value) -> Vec<Value> {
    fixture["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let mut f = f.clone();
            let o = f.as_object_mut().unwrap();
            o.remove("group");
            o.remove("case");
            f
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Mode {
    Oracle,
    Fail(u16),
    FailAfter(usize),
    Stall,
    Overloaded,
}

struct Oracle {
    by_claim: HashMap<String, (String, String)>,
    overrides: HashMap<BTreeSet<String>, (f64, f64)>,
    mode: Mutex<Mode>,
    seen: Mutex<Vec<Value>>,
}

impl Oracle {
    fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }
}

async fn answer(State(o): State<Arc<Oracle>>, body: Bytes) -> Response {
    let request: Value = serde_json::from_slice(&body).unwrap();
    let n = {
        let mut seen = o.seen.lock().unwrap();
        seen.push(request.clone());
        seen.len()
    };
    let mode = *o.mode.lock().unwrap();
    let fail = match mode {
        Mode::Stall => std::future::pending().await,
        Mode::Overloaded => {
            let mut r = (StatusCode::from_u16(529).unwrap(), "{}").into_response();
            r.headers_mut().insert("retry-after", "1".parse().unwrap());
            return r;
        }
        Mode::Oracle => None,
        Mode::Fail(code) => Some(code),
        Mode::FailAfter(k) => (n > k).then_some(529),
    };
    if let Some(code) = fail {
        return (StatusCode::from_u16(code).unwrap(), "{}").into_response();
    }
    let side = |s: &str| o.by_claim.get(request["state"][s]["claim"].as_str().unwrap()).cloned().unwrap();
    let ((la, ga), (lb, gb)) = (side("a"), side("b"));
    let (same, conflict) = o.overrides.get(&BTreeSet::from([la, lb])).copied().unwrap_or(if ga == gb {
        (0.95, 0.05)
    } else {
        (0.08, 0.05)
    });
    let body = json!({
        "model": "jev-1.16.0",
        "answers": { "same": { "type": "noul", "noul": same }, "conflict": { "type": "noul", "noul": conflict } },
        "usage": { "input_tokens": 300, "output_tokens": 4 }
    });
    let mut response = (StatusCode::OK, body.to_string()).into_response();
    response.headers_mut().insert("content-type", "application/json".parse().unwrap());
    response
}

async fn oracle(fixture: &Value) -> (Arc<Oracle>, String) {
    let mut by_claim = HashMap::new();
    for f in fixture["findings"].as_array().unwrap() {
        by_claim
            .entry(f["claim"].as_str().unwrap().to_string())
            .or_insert((label(f), f["group"].as_str().unwrap().to_string()));
    }
    let overrides = fixture["mock"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let pair = BTreeSet::from([m["a"].as_str().unwrap().to_string(), m["b"].as_str().unwrap().to_string()]);
            (pair, (m["same"].as_f64().unwrap(), m["conflict"].as_f64().unwrap()))
        })
        .collect();
    let o = Arc::new(Oracle { by_claim, overrides, mode: Mutex::new(Mode::Oracle), seen: Mutex::default() });
    let app = Router::new().route("/v1/systemone", post(answer)).with_state(o.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (o, base)
}

fn scoped(dir: &std::path::Path, repos: &[&str]) -> Config {
    let typesafe = TypesafeConfig {
        enabled: true,
        api_key: Some(key_file(dir)),
        review_duplicates: repos.iter().map(|r| r.to_string()).collect(),
        ..TypesafeConfig::default()
    };
    Config { typesafe, ..Config::default() }
}

fn bind_caller(h: &H, origin: &str) {
    let mut thread = inspan::fake::thread(CALLER, "running", crate::common::T0);
    thread["projectId"] = json!("p-widgets");
    h.fake.put(thread);
    h.fake.set_projects(vec![inspan::fake::project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", origin);
}

async fn harness_with_client(config: Config, fixture: &Value) -> (H, Arc<Oracle>, Arc<Client>) {
    let h = H::build(Vec::new(), config);
    bind_caller(&h, "https://github.com/acme/widgets.git");
    let (o, base) = oracle(fixture).await;
    let client = h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    (h, o, client)
}

async fn harness(config: Config, fixture: &Value) -> (H, Arc<Oracle>) {
    let (h, o, _) = harness_with_client(config, fixture).await;
    (h, o)
}

fn input(fixture: &Value, findings: &[Value]) -> Value {
    json!({ "repo": fixture["repo"], "pr": fixture["pr"], "findings": findings })
}

async fn call(h: &H, input: &Value) -> Value {
    result(&h.exec_as(CALLER, &format!("async () => wf.reviewDuplicates({input})")).await)
}

async fn every_page(h: &H, fixture: &Value) -> Vec<Value> {
    let mut seen = Vec::new();
    let mut body = input(fixture, &sent(fixture));
    loop {
        let out = h.exec_as(CALLER, &format!("async () => wf.reviewDuplicates({body})")).await;
        assert!(!out.text.contains("TRUNCATED") && out.text.len() < 24_000, "a page fits the tool output");
        let page = result(&out);
        for s in page["suggestions"].as_array().unwrap() {
            seen.push(s["ids"].clone());
        }
        assert!(page["reason"].as_str().is_none_or(|r| !r.contains("changed")), "{page:#}");
        match page["next"].as_u64() {
            Some(n) => {
                body["offset"] = json!(n);
                body["cursor"] = page["cursor"].clone();
            }
            None => return seen,
        }
    }
}

fn held(out: &Value) -> BTreeMap<(String, String), String> {
    out["held"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            let ids = h["ids"].as_array().unwrap();
            ((ids[0].as_str().unwrap().into(), ids[1].as_str().unwrap().into()), h["why"].as_str().unwrap().into())
        })
        .collect()
}

fn suggested(out: &Value) -> BTreeSet<(String, String)> {
    out["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["ids"][0].as_str().unwrap().into(), s["ids"][1].as_str().unwrap().into()))
        .collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[tokio::test]
async fn off_by_default_sends_nothing_and_reads_no_key() {
    let fixture = labeled();
    let (h, o, client) = harness_with_client(Config::default(), &fixture).await;
    let out = call(&h, &input(&fixture, &sent(&fixture))).await;
    assert_eq!(out["status"], "off");
    assert_eq!(out["findings"], 24);
    assert_eq!(out["suggestions"], json!([]));
    assert_eq!(out["held"], json!([]));
    assert_eq!(o.requests(), 0);
    assert_eq!(client.asked(), 0, "the key was never read");
}

#[tokio::test]
async fn a_repository_outside_the_list_or_typesafe_off_stays_off() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/other"]), &fixture).await;
    let out = call(&h, &input(&fixture, &sent(&fixture))).await;
    assert_eq!(out["status"], "off");
    assert!(out["reason"].as_str().unwrap().contains("does not list this repository"));
    let mut off = scoped(dir.path(), &["acme/widgets"]);
    off.typesafe.enabled = false;
    let (h2, o2) = harness(off, &fixture).await;
    let out = call(&h2, &input(&fixture, &sent(&fixture))).await;
    assert_eq!(out["status"], "off");
    assert_eq!(o.requests() + o2.requests(), 0);
}

#[tokio::test]
async fn the_labeled_set_groups_true_duplicates_and_holds_the_rest() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["Acme/Widgets"]), &fixture).await;
    let out = call(&h, &input(&fixture, &sent(&fixture))).await;
    assert_eq!(out["status"], "ok", "{out:#}");
    assert_eq!(out["findings"], 24, "every finding is still counted");
    assert_eq!(suggested(&out), BTreeSet::from([pair("r1:1:S1", "r2:1:S4"), pair("r2:1:S5", "r1:2:S2")]), "{out:#}");
    let held = held(&out);
    assert_eq!(held[&pair("r1:1:S3", "r1:2:S1")], "revision", "a recurrence after a fix stays separate");
    assert_eq!(held[&pair("r1:1:S6", "r2:1:S2")], "clipped");
    assert_eq!(held[&pair("r1:1:S8", "r2:1:S6")], "sensitive");
    assert_eq!(held[&pair("r1:1:S9", "r2:1:S7")], "sensitive");
    assert_eq!(held[&pair("r1:1:S10", "r2:1:S8")], "insufficient");
    assert_eq!(held[&pair("r1:1:S7", "r2:1:S3")], "conflicting");
    assert_eq!(held[&pair("r1:1:S12", "r2:1:S10")], "uncertain");
    assert_eq!(out["distinct"], 2, "same-line different triggers and the same-file false positive: {out:#}");
    assert_eq!(out["asked"].as_u64().unwrap() as usize, o.requests());

    let dup = out["suggestions"].as_array().unwrap().iter().find(|s| s["ids"][0] == "r1:1:S1").unwrap();
    assert_eq!(dup["findings"][0]["severity"], "blocker");
    assert_eq!(dup["findings"][1]["severity"], "should", "each finding keeps its own severity");
    assert_eq!(dup["findings"][0]["ref"], "https://github.com/acme/widgets/pull/81#r1-S1");
    assert_eq!(dup["findings"][1]["evidence"], "read");
    assert!(dup["findings"][0].get("claim").is_none(), "the result echoes references, not the text");
    let d: Vec<&str> = dup["disagreements"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(d.iter().any(|x| x.starts_with("severity: S1 blocker, S4 should")), "{d:?}");
    assert!(d.iter().any(|x| x.starts_with("evidence:")), "{d:?}");
    assert!(out["note"].as_str().unwrap().contains("never lowers a severity"));

    for request in o.seen.lock().unwrap().iter() {
        let text = request.to_string();
        assert!(!text.contains("ghs_"), "a token left the machine: {text}");
        assert!(!text.contains(".env"), "a sensitive path left the machine: {text}");
        assert!(!text.contains("severity") && !text.contains("r1-S1"), "only the excerpt is sent: {text}");
        assert_eq!(request["questions"].as_object().unwrap().len(), 2);
        assert_eq!(request["questions"]["same"]["type"], "noul");
    }
    let usage = h.app.wf.api_usage("typesafe", None).unwrap();
    assert_eq!(usage.calls as usize, o.requests());
    let calls = h.app.store.api_calls("typesafe", None).unwrap();
    assert!(calls.iter().all(|c| c.rubric.as_deref() == Some("review-duplicates-1")), "{calls:?}");
}

#[tokio::test]
async fn a_reread_asks_nothing_and_a_new_pr_or_revision_asks_again() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    let findings = sent(&fixture);
    let first = call(&h, &input(&fixture, &findings)).await;
    let asked = o.requests();
    assert!(asked > 0);
    let again = call(&h, &input(&fixture, &findings)).await;
    assert_eq!(o.requests(), asked, "a reread makes no new call");
    assert_eq!(again["asked"], 0);
    assert_eq!(again["cached"].as_u64().unwrap() as usize, asked);
    assert_eq!(again["suggestions"], first["suggestions"]);

    let body = input(&fixture, &findings);
    futures_util::future::join_all((0..3).map(|_| call(&h, &body))).await;
    assert_eq!(o.requests(), asked, "concurrent rereads make no new call");

    let other_pr = json!({ "repo": "acme/widgets", "pr": 82, "findings": findings });
    call(&h, &other_pr).await;
    assert_eq!(o.requests(), asked * 2, "another pull request never reuses an answer");

    let moved: Vec<Value> = findings
        .iter()
        .map(|f| {
            let mut f = f.clone();
            if f["path"] == "src/github_host.rs" {
                f["blob"] = json!("gh-v2");
            }
            f
        })
        .collect();
    let out = call(&h, &input(&fixture, &moved)).await;
    assert_eq!(out["asked"], 1, "a new content revision asks again: {out:#}");
}

#[tokio::test]
async fn unavailable_inference_keeps_every_finding_and_suggests_nothing() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    for code in [401, 402, 500, 529] {
        let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
        o.set(Mode::Fail(code));
        let out = call(&h, &input(&fixture, &sent(&fixture))).await;
        assert_eq!(out["status"], "unavailable", "{code}: {out:#}");
        assert_eq!(out["findings"], 24);
        assert_eq!(out["suggestions"], json!([]));
        assert!(out["held"].as_array().unwrap().iter().any(|h| h["why"] == "unavailable"));
        assert!(o.requests() <= 4, "{code}: it stops asking after the first failure");
    }

    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    o.set(Mode::FailAfter(1));
    let out = call(&h, &input(&fixture, &sent(&fixture))).await;
    assert_eq!(out["status"], "partial", "{out:#}");
    assert_eq!(out["reason"], "overloaded");
    assert_eq!(out["findings"], 24);
}

#[tokio::test]
async fn a_short_deadline_returns_in_time_without_suggestions() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, _o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    let mut body = input(&fixture, &sent(&fixture));
    body["timeoutMs"] = json!(50);
    let out = call(&h, &body).await;
    assert_eq!(out["status"], "unavailable", "{out:#}");
    assert_eq!(out["reason"], "timeout");
    assert_eq!(out["asked"], 0);
}

#[tokio::test]
async fn the_input_is_checked_without_echoing_it() {
    let h = H::new();
    let out = h
        .exec(&format!(
            "async () => wf.reviewDuplicates({{ repo: 'a/b', pr: 1, findings: [{{ id: 1, claim: '{MARKER}' }}] }})"
        ))
        .await;
    let text = err_text(&out);
    assert!(text.contains("does not match its signature") && !text.contains(MARKER), "{text}");
    let out = h.exec("async () => wf.reviewDuplicates({ repo: 'a/b', findings: [] })").await;
    assert!(err_text(&out).contains("pass pr, or branch"));
    let dup =
        json!({ "id": "S1", "reviewer": "r", "round": 1, "severity": "nit", "path": "p", "blob": "b", "claim": "c" });
    let out =
        h.exec(&format!("async () => wf.reviewDuplicates({{ repo: 'a/b', pr: 1, findings: [{dup}, {dup}] }})")).await;
    assert!(err_text(&out).contains("unique"));
    let mut long = dup.clone();
    long["ref"] = json!(format!("https://example.com/{MARKER}{}", "x".repeat(2100)));
    let out = h.exec(&format!("async () => wf.reviewDuplicates({{ repo: 'a/b', pr: 1, findings: [{long}] }})")).await;
    let text = err_text(&out);
    assert!(text.contains("over its limit") && !text.contains(MARKER), "{text}");
}

#[tokio::test]
async fn logs_never_hold_the_submitted_text() {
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
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    call(&h, &input(&fixture, &sent(&fixture))).await;
    assert!(o.requests() > 0);
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    for f in fixture["findings"].as_array().unwrap() {
        let claim = f["claim"].as_str().unwrap();
        assert!(!text.contains(claim), "the log shows a claim: {text}");
    }
    assert!(!text.contains("same failure"), "the log shows the question: {text}");
    assert!(!text.contains(MARKER));
}

struct Tally {
    false_groupings: usize,
    missed: usize,
    to_compare: usize,
}

fn truth(fixture: &Value) -> (BTreeSet<(String, String)>, Vec<Value>) {
    let findings = fixture["findings"].as_array().unwrap().clone();
    let mut dups = BTreeSet::new();
    for (i, a) in findings.iter().enumerate() {
        for b in &findings[i + 1..] {
            if a["group"] == b["group"] {
                dups.insert((label(a), label(b)));
            }
        }
    }
    (dups, findings)
}

fn line_heuristic(findings: &[Value], dups: &BTreeSet<(String, String)>) -> (Tally, usize) {
    let mut grouped = BTreeSet::new();
    let mut cross = 0;
    for (i, a) in findings.iter().enumerate() {
        for b in &findings[i + 1..] {
            if a["reviewer"] == b["reviewer"] && a["round"] == b["round"] {
                continue;
            }
            cross += 1;
            let near = a["path"] == b["path"] && a["line"].as_u64().unwrap().abs_diff(b["line"].as_u64().unwrap()) <= 3;
            if near {
                grouped.insert((label(a), label(b)));
            }
        }
    }
    let false_groupings = grouped.difference(dups).count();
    let missed = dups.difference(&grouped).count();
    (Tally { false_groupings, missed, to_compare: cross }, cross)
}

/// The labeled comparison the PR reports. The mock answers from the labels, so this measures the local shortlist
/// and the conservative holds, never Jev's accuracy. Reconciliation effort is a proxy: the pairs a worker reads.
#[tokio::test]
async fn labeled_comparison_against_the_current_workflow() {
    let fixture = labeled();
    let (dups, findings) = truth(&fixture);
    let (baseline, cross) = line_heuristic(&findings, &dups);

    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    let started = Instant::now();
    let out = call(&h, &input(&fixture, &sent(&fixture))).await;
    let elapsed = started.elapsed();
    if let Ok(path) = std::env::var("REVIEW_DUPLICATES_OUTCOME") {
        std::fs::write(path, serde_json::to_string_pretty(&out).unwrap()).unwrap();
    }
    let suggestions = suggested(&out);
    let held = held(&out);
    let to_confirm = suggestions.len() + held.len();
    let assisted = Tally {
        false_groupings: suggestions.difference(&dups).count(),
        missed: dups.iter().filter(|d| !suggestions.contains(d)).count(),
        to_compare: to_confirm,
    };
    let held_dups = dups.iter().filter(|d| held.contains_key(*d)).count();

    eprintln!(
        "labeled set: {} findings, {} cross-source pairs, {} true duplicate pairs",
        findings.len(),
        cross,
        dups.len()
    );
    eprintln!("current workflow, all pairs read by the worker (proxy): {} pairs to compare", baseline.to_compare);
    eprintln!(
        "current workflow, same path within 3 lines (proxy heuristic): {} false groupings, {} missed",
        baseline.false_groupings, baseline.missed
    );
    eprintln!(
        "with suggestions (mock oracle): {} false groupings, {} not suggested ({} of them held), {} pairs put in front of the worker, {} asked",
        assisted.false_groupings,
        assisted.missed,
        held_dups,
        assisted.to_compare,
        o.requests()
    );
    eprintln!("call time with the local mock (measured, no model latency): {} ms", elapsed.as_millis());

    assert_eq!(cross, 165);
    assert_eq!(dups.len(), 7);
    assert_eq!(assisted.false_groupings, 0);
    assert!(baseline.false_groupings >= 2, "same-line triggers and same-file neighbors fool the line heuristic");
    assert_eq!(assisted.missed, 5);
    assert_eq!(held_dups, 5, "every true duplicate not suggested is held for a stated reason");
    assert_eq!(assisted.to_compare, 9);
    assert!(assisted.to_compare * 10 < baseline.to_compare);
}

#[tokio::test]
async fn more_new_pairs_than_the_cap_are_held_for_the_next_call() {
    let findings: Vec<Value> = (0..15)
        .flat_map(|n| {
            let claim = format!("Handler number {n} drops the retry budget when the upstream answers with status {n}");
            ["r1", "r2"].map(|r| {
                json!({ "group": format!("g{n}"), "case": "cap", "id": format!("S{n}"), "reviewer": r, "round": 1,
                        "severity": "should", "path": format!("src/h{n}.rs"), "line": 10, "blob": "v1",
                        "claim": if r == "r1" { claim.clone() } else { format!("{claim}, as reviewer two saw it") } })
            })
        })
        .collect();
    let fixture = json!({ "repo": "acme/widgets", "pr": 81, "findings": findings, "mock": [] });
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    let out = call(&h, &input(&fixture, &sent(&fixture))).await;
    assert_eq!(out["status"], "partial");
    assert_eq!(out["asked"], 12);
    assert_eq!(out["suggestions"].as_array().unwrap().len(), 12);
    assert_eq!(held(&out).values().filter(|w| *w == "cap").count(), 3);
    let next = call(&h, &input(&fixture, &sent(&fixture))).await;
    assert_eq!(
        (next["status"].as_str(), next["asked"].as_u64(), next["cached"].as_u64()),
        (Some("ok"), Some(3), Some(12))
    );
    assert_eq!(o.requests(), 15);
}

#[tokio::test]
async fn a_caller_waiting_behind_another_call_returns_within_its_own_deadline() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    o.set(Mode::Stall);
    let mut slow = input(&fixture, &sent(&fixture));
    slow["timeoutMs"] = json!(3000);
    let mut quick = slow.clone();
    quick["timeoutMs"] = json!(300);
    let first = call(&h, &slow);
    let second = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let started = Instant::now();
        let out = call(&h, &quick).await;
        (out, started.elapsed())
    };
    let (_, (out, waited)) = tokio::join!(first, second);
    assert_eq!(out["status"], "unavailable", "{out:#}");
    assert_eq!(out["reason"], "timeout");
    assert_eq!(out["asked"], 0);
    assert!(waited < std::time::Duration::from_millis(1500), "{waited:?}");
}

#[tokio::test]
async fn the_opt_in_follows_the_calling_threads_repository() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    let body = input(&fixture, &sent(&fixture));
    let anonymous = result(&h.exec(&format!("async () => wf.reviewDuplicates({body})")).await);
    assert_eq!(anonymous["status"], "off");
    assert_eq!(anonymous["reason"], "could not confirm the calling thread's repository");
    let claimed = result(
        &h.app
            .execute(inspan::app::ExecuteRequest {
                code: format!("async () => wf.reviewDuplicates({body})"),
                session: None,
                timeout_ms: None,
                caller: Some(CALLER.into()),
                caller_from_arg: true,
                reported: Default::default(),
            })
            .await,
    );
    assert_eq!(
        claimed["reason"], "could not confirm the calling thread's repository",
        "a `thread` argument is a claim"
    );
    bind_caller(&h, "git@github.com:acme/private-thing.git");
    let elsewhere = call(&h, &body).await;
    assert_eq!(elsewhere["status"], "off");
    assert_eq!(elsewhere["reason"], "the calling thread's project is another repository");
    assert_eq!(o.requests(), 0, "a listed label from another project sends nothing");
}

#[tokio::test]
async fn revoking_the_opt_in_during_a_retry_stops_the_resend() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    o.set(Mode::Overloaded);
    let body = input(&fixture, &sent(&fixture));
    let revoke = async {
        while o.requests() == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        std::fs::write(h.dir.path().join("inspan-config.json"), "{}").unwrap();
        h.app.wf.reload_config().await.unwrap();
    };
    let (out, ()) = tokio::join!(call(&h, &body), revoke);
    assert_eq!(o.requests(), 1, "no retry after the opt-in was removed: {out:#}");
    assert_eq!(out["status"], "unavailable");
    assert_eq!(out["reason"], "disabled");
}

#[tokio::test]
async fn findings_without_a_location_are_counted_and_never_compared() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    let mut findings = sent(&fixture);
    findings.push(json!({ "id": "B1", "reviewer": "r2", "round": 1, "severity": "should",
                          "claim": "The pull request as a whole adds no test for the retry path." }));
    findings.push(json!({ "id": "B2", "reviewer": "r1", "round": 1, "severity": "should", "line": 1, "blob": "x",
                          "path": "https://github.com/acme/widgets/blob/main/src/a.rs",
                          "claim": "The retry path in this file has no test at all." }));
    let out = call(&h, &input(&fixture, &findings)).await;
    assert_eq!(out["status"], "ok", "{out:#}");
    assert_eq!(out["findings"], 26);
    assert_eq!(out["unlocated"], 2);
    for request in o.seen.lock().unwrap().iter() {
        assert!(!request.to_string().contains("https://github.com/acme"), "{request}");
    }
}

fn forty_duplicate_pairs() -> Value {
    let findings: Vec<Value> = (0..40)
        .flat_map(|n| {
            let claim = format!("Handler number {n} drops the retry budget when the upstream answers with status {n}");
            ["r1", "r2"].map(|r| {
                json!({ "group": format!("g{n}"), "case": "page", "id": format!("S{n}"), "reviewer": r, "round": 1,
                        "severity": "should", "path": format!("src/h{n}.rs"), "line": 10, "blob": "v1",
                        "claim": if r == "r1" { claim.clone() } else { format!("{claim}, as reviewer two saw it") } })
            })
        })
        .collect();
    json!({ "repo": "acme/widgets", "pr": 81, "findings": findings, "mock": [] })
}

#[tokio::test]
async fn pages_after_a_failed_first_page_keep_their_cursor() {
    let fixture = forty_duplicate_pairs();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    o.set(Mode::FailAfter(2));
    let seen = every_page(&h, &fixture).await;
    assert_eq!(seen.len(), 2, "the answered pairs show, and paging past the failure isn't refused");
}

#[tokio::test]
async fn a_terminal_failure_still_shows_cached_answers_on_every_page() {
    let fixture = forty_duplicate_pairs();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    let later = sent(&fixture).split_off(40);
    call(&h, &input(&fixture, &later)).await;
    assert_eq!(o.requests(), 12);
    o.set(Mode::Fail(402));
    let first = call(&h, &input(&fixture, &sent(&fixture))).await;
    assert_eq!((first["status"].as_str(), first["reason"].as_str()), (Some("partial"), Some("insufficient_credits")));
    assert_eq!(first["cached"], 12, "answers after the failing pair still show: {first:#}");
    assert_eq!(o.requests(), 13);
    let mut page = input(&fixture, &sent(&fixture));
    page["offset"] = first["next"].clone();
    page["cursor"] = first["cursor"].clone();
    let second = call(&h, &page).await;
    let reason = second["reason"].as_str().unwrap_or("");
    assert!(!reason.contains("changed") && !reason.contains("call again without offset"), "{second:#}");
    assert_eq!(every_page(&h, &fixture).await.len(), 12);
    assert_eq!(o.requests(), 14, "each first page asks once more, then stops");
}

#[tokio::test]
async fn a_large_result_comes_in_pages_that_fit_the_output() {
    let fixture = forty_duplicate_pairs();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    for answered in [12, 24, 36, 40] {
        let seen = every_page(&h, &fixture).await;
        assert_eq!(o.requests(), answered, "only the first page of each pass asks, at most 12 new pairs");
        assert_eq!(seen.len(), answered, "following next shows every suggestion answered so far");
        assert_eq!(seen.iter().map(Value::to_string).collect::<BTreeSet<_>>().len(), answered, "each once");
    }

    let mut fresh = input(&fixture, &sent(&fixture));
    fresh["cursor"] = json!("0000000000000000");
    let first = call(&h, &fresh).await;
    assert!(first["reason"].is_null() && !first["suggestions"].as_array().unwrap().is_empty(), "{first:#}");

    let mut stale = input(&fixture, &sent(&fixture));
    stale["offset"] = json!(30);
    stale["cursor"] = json!("0000000000000000");
    let out = call(&h, &stale).await;
    assert!(out["reason"].as_str().unwrap().contains("changed"), "{out:#}");
    assert_eq!(
        (out["suggestions"].clone(), out["held"].clone(), out["next"].clone()),
        (json!([]), json!([]), Value::Null)
    );
    stale["cursor"] = Value::Null;
    let refused = h.exec_as(CALLER, &format!("async () => wf.reviewDuplicates({stale})")).await;
    assert!(err_text(&refused).contains("cursor"), "{}", refused.text);
    assert_eq!(o.requests(), 40, "neither asks anything");
}

#[tokio::test]
async fn a_dropped_call_still_holds_its_pair_from_a_resend() {
    let fixture = labeled();
    let dir = tempfile::tempdir().unwrap();
    let (h, o) = harness(scoped(dir.path(), &["acme/widgets"]), &fixture).await;
    o.set(Mode::Stall);
    let body = input(&fixture, &sent(&fixture));
    let dropped = tokio::time::timeout(
        std::time::Duration::from_millis(200),
        h.app.wf.review_duplicates(Some(CALLER), body.clone()),
    )
    .await;
    assert!(dropped.is_err(), "the caller gave up first");
    assert_eq!(o.requests(), 1);
    o.set(Mode::Oracle);
    let after = call(&h, &body).await;
    assert_eq!(after["status"], "partial", "{after:#}");
    assert!(after["reason"].as_str().unwrap().contains("not sent again"), "{after:#}");
    assert_eq!(held(&after).values().filter(|w| *w == "unavailable").count(), 1);
    assert_eq!(o.requests(), 6, "the other five pairs are asked, the dropped one is not");
}
