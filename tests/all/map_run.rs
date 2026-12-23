use crate::common::*;
use inspan::app::ToolOutput;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::{jira_issue, project};
use serde_json::{Value, json};

pub(crate) const SITE: &str = "jira.acme.example/jira";
pub(crate) const BASE: &str = "https://jira.acme.example/jira";
pub(crate) const MAP: &str = "PROJ-1";
pub(crate) const EIGHT: [&str; 8] = ["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5", "PROJ-6", "PROJ-7", "PROJ-8", "PROJ-9"];

pub(crate) fn mapped(total: usize, max_tickets: usize, proj: Value, sites: bool) -> H {
    let mut trackers = json!({ "jira": { "PROJ": proj } });
    if sites {
        trackers["sites"] = json!({ SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } });
    }
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": total,
        "flow": { "maxTickets": max_tickets, "launch": "ask" },
        "trackers": trackers
    }));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h
}

fn mapping(total: usize, max_tickets: usize) -> H {
    mapped(total, max_tickets, json!({ "project": "p-widgets", "site": SITE }), true)
}

pub(crate) fn issue(key: &str, description: &str, status: &str, category: &str) -> Value {
    let mut issue = jira_issue(BASE, key, &format!("Ticket {key}"), status, category);
    issue["fields"]["description"] = json!(description);
    issue
}

fn put_status(h: &H, key: &str, description: &str, status: &str, category: &str) {
    h.jira.put(SITE, issue(key, description, status, category));
}

fn put(h: &H, key: &str, description: &str, done: bool) {
    let (status, category) = if done { ("Done", "done") } else { ("To Do", "new") };
    put_status(h, key, description, status, category);
}

pub(crate) fn child_text(blockers: &[&str]) -> String {
    let mut text = format!("Part of {MAP}");
    if !blockers.is_empty() {
        text.push_str(&format!("\nBlocked by: {}", blockers.join(", ")));
    }
    text
}

fn child(h: &H, key: &str, blockers: &[&str]) {
    put(h, key, &child_text(blockers), false);
}

fn map(h: &H, children: &[&str]) {
    let list: Vec<String> = children.iter().map(|k| format!("* {k}")).collect();
    put(h, MAP, &format!("h2. Children\n{}\n", list.join("\n")), false);
    h.jira.put_backlinks(SITE, MAP, Vec::new());
}

pub(crate) fn eight(h: &H) -> [&'static str; 8] {
    let [a, b, c, d, e, f, g, last] = EIGHT;
    map(h, &EIGHT);
    child(h, a, &[]);
    child(h, b, &[]);
    child(h, c, &[a]);
    for k in [d, e, f] {
        child(h, k, &[b]);
    }
    child(h, g, &[d, e, f]);
    child(h, last, &[g]);
    EIGHT
}

pub(crate) fn blockers_of(key: &str) -> Vec<&'static str> {
    let [a, b, _, d, e, f, g, _] = EIGHT;
    match EIGHT.iter().position(|k| *k == key) {
        Some(2) => vec![a],
        Some(3..=5) => vec![b],
        Some(6) => vec![d, e, f],
        Some(7) => vec![g],
        _ => Vec::new(),
    }
}

pub(crate) async fn preview(h: &H, epic: &str) -> Value {
    result(&h.exec(&format!("async () => wf.flow.preview({{ epic: {epic:?} }})")).await)
}

pub(crate) async fn start(h: &H, epic: &str, membership: &Value) -> ToolOutput {
    h.exec(&format!("async () => wf.flow.start({{ epic: {epic:?}, membership: {membership} }})")).await
}

pub(crate) fn launched(h: &H) -> Vec<String> {
    h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().split(':').next().unwrap().to_string()).collect()
}

pub(crate) async fn join(h: &H, key: &str) -> String {
    let all = h.fake.launched();
    let at = all
        .iter()
        .rposition(|l| l["title"].as_str().unwrap().starts_with(&format!("{key}:")))
        .unwrap_or_else(|| panic!("{key} never launched: {all:?}"));
    let thread = format!("launch:{}", at + 1);
    h.wf(&thread, "join", json!({ "parent": BOARD, "label": key, "role": "ticket", "issue": key })).await;
    thread
}

async fn finish(h: &H, thread: &str, key: &str) {
    put(h, key, &child_text(&blockers_of(key)), true);
    h.wf(thread, "send", json!({ "kind": "handoff", "body": "merged" })).await;
}

pub(crate) async fn pick(h: &H) {
    h.app.wf.refresh_map_runs().await;
    h.app.wf.reconcile().await.unwrap();
}

pub(crate) fn runs(h: &H) -> Vec<Value> {
    h.app.store.flow_runs().unwrap().iter().map(|(_, data)| serde_json::from_str(data).unwrap()).collect()
}

pub(crate) fn keys(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|e| e["key"].as_str().unwrap()).collect()
}

fn assert_no_github_writes(h: &H) {
    let writes: Vec<String> = h
        .github
        .calls()
        .iter()
        .filter(|c| c["query"].as_str().unwrap_or_default().trim_start().starts_with("mutation"))
        .map(|c| c["operation"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(writes.is_empty(), "a Jira map run writes nothing to GitHub: {writes:?}");
}

#[tokio::test]
async fn a_jira_map_run_frees_each_branch_as_its_blockers_finish_and_joins_wait_for_every_predecessor() {
    let h = mapping(8, 3);
    let [a, b, c, d, e, f, g, last] = eight(&h);
    let p = preview(&h, MAP).await;
    assert_eq!(keys(&p["start"]), [a, b], "{p:#}");

    let r = result(&start(&h, MAP, &p["membership"]).await);

    assert_eq!(r["run"]["target"], json!({ "kind": "map", "site": SITE, "key": MAP }), "{r:#}");
    assert_eq!(r["run"]["membership"], p["membership"]);
    assert_eq!(r["run"]["state"], "active");
    assert_eq!(keys(&r["run"]["jira"]), EIGHT);
    assert_eq!(launched(&h), [a, b]);
    let brief = &h.fake.launched()[0];
    assert_eq!(brief["projectId"], "p-widgets");
    let message = brief["message"].as_str().unwrap();
    assert!(message.contains(&format!("{BASE}/browse/{a}")), "{message}");
    assert!(message.contains(&format!("parentIssue: \"{BASE}/browse/{MAP}\"")), "{message}");
    let ta = join(&h, a).await;
    let tb = join(&h, b).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "C waits on A and D, E, F on B");

    finish(&h, &tb, b).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, d, e], "B's dependents fill the two free run slots while A still runs");
    let p = preview(&h, MAP).await;
    let wait: Vec<(&str, &str)> = p["wait"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["key"].as_str().unwrap(), e["why"].as_str().unwrap()))
        .collect();
    assert!(wait.contains(&(f, "Waits for a free run slot")), "{p:#}");
    assert!(wait.contains(&(c, &*format!("Waits on {a}"))), "{p:#}");
    assert!(wait.contains(&(g, &*format!("Waits on {d}, {e}, {f}"))), "{p:#}");

    let td = join(&h, d).await;
    let te = join(&h, e).await;
    finish(&h, &td, d).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, d, e, f]);
    let tf = join(&h, f).await;
    finish(&h, &te, e).await;
    pick(&h).await;
    assert_eq!(launched(&h).len(), 5, "G still waits on F");
    finish(&h, &tf, f).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, d, e, f, g], "G starts once D, E and F are all done");
    finish(&h, &ta, a).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, d, e, f, g, c]);
    let tg = join(&h, g).await;
    finish(&h, &tg, g).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, d, e, f, g, c, last]);

    let tc = join(&h, c).await;
    let tl = join(&h, last).await;
    finish(&h, &tc, c).await;
    finish(&h, &tl, last).await;
    pick(&h).await;
    let runs = runs(&h);
    assert_eq!(runs[0]["state"], "done", "{runs:#?}");
    assert_eq!(launched(&h).len(), 8, "each child launched once");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_second_start_by_another_spelling_reuses_the_run_and_a_changed_membership_refuses_the_start() {
    let h = mapping(8, 2);
    let [a, b, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    let first = result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);

    for spelling in [format!("{BASE}/browse/{MAP}"), format!(" {MAP} ")] {
        let again = result(&start(&h, &spelling, &p["membership"]).await);
        assert_eq!(again["reused"], true, "{spelling}: {again:#}");
        assert_eq!(again["run"]["id"], first["run"]["id"]);
    }
    assert_eq!(runs(&h).len(), 1);
    assert_eq!(launched(&h), [a, b], "a reused run launches nothing twice");

    let mut grown = EIGHT.to_vec();
    grown.push("PROJ-10");
    map(&h, &grown);
    child(&h, "PROJ-10", &[]);
    let refused = start(&h, &format!("{BASE}/browse/{MAP}"), &p["membership"]).await;
    assert!(err_text(&refused).contains("gained or lost children since its preview"), "{}", refused.text);
    let live = preview(&h, MAP).await;
    assert_ne!(live["membership"], p["membership"]);
    let late = live["skipped"].as_array().unwrap().iter().find(|e| e["key"] == "PROJ-10").unwrap();
    assert_eq!(late["reason"], "unapproved", "{live:#}");

    let none = h.exec(&format!("async () => wf.flow.start({{ epic: {MAP:?} }})")).await;
    assert!(err_text(&none).contains("starts only from its preview"), "{}", none.text);
    let grown = result(&start(&h, MAP, &live["membership"]).await);
    assert_eq!(grown["reused"], true);
    assert_eq!(grown["run"]["membership"], live["membership"]);
    assert_eq!(launched(&h), [a, b], "both run slots are still in use");
    assert_no_github_writes(&h);

    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let missing = s.post("/api/flow/runs", json!({ "epic": MAP }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(missing.status(), 400);
    assert!(missing.text().await.unwrap().contains("starts only from its preview"));
    let stale = s
        .post("/api/flow/runs", json!({ "epic": MAP, "membership": p["membership"] }), Some(&csrf), Some(&s.base))
        .await;
    assert_eq!(stale.status(), 400);
    assert!(stale.text().await.unwrap().contains("gained or lost children since its preview"));
    let ok = s
        .post(
            "/api/flow/runs",
            json!({ "epic": format!("{BASE}/browse/proj-1"), "membership": live["membership"] }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(ok.status(), 200);
    let started: Value = ok.json().await.unwrap();
    assert_eq!(started["reused"], true);
    assert_eq!(started["run"]["membership"], live["membership"]);
}

#[tokio::test]
async fn a_jira_map_runs_watcher_takes_no_slot_and_a_child_whose_ticket_closed_undone_never_launches_again() {
    let h = mapping(2, 2);
    let [a, b, ..] = eight(&h);
    h.fake.put(inspan::fake::thread("mcp:map", "running", "2026-12-01T00:00:00Z"));
    h.wf("mcp:map", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP })).await;

    let p = preview(&h, MAP).await;
    assert_eq!(p["free"], 2, "the map's own ticket is its watcher: {p:#}");
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);

    let ta = join(&h, a).await;
    h.wf(&ta, "send", json!({ "kind": "handoff", "body": "stopped" })).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "A's ticket closed while A is open in Jira");
    let p = preview(&h, MAP).await;
    let stalled = p["skipped"].as_array().unwrap().iter().find(|e| e["key"] == a).unwrap();
    assert_eq!(
        (&stalled["status"], &stalled["why"]),
        (&json!("stalled"), &json!("Its ticket closed while the issue is still open"))
    );
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_child_another_map_run_holds_is_skipped_as_in_run() {
    let h = mapping(8, 2);
    let [a, b, c, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);

    put(&h, c, "Part of PROJ-20", false);
    put(&h, "PROJ-20", &format!("h2. Children\n* {c}\n"), false);
    h.jira.put_backlinks(SITE, "PROJ-20", Vec::new());
    let other = preview(&h, "PROJ-20").await;
    let held = other["skipped"].as_array().unwrap().iter().find(|e| e["key"] == c).unwrap();
    assert_eq!((&held["reason"], &held["why"]), (&json!("inRun"), &json!("Already in another open run")), "{other:#}");
    let refused = start(&h, "PROJ-20", &other["membership"]).await;
    assert!(err_text(&refused).contains("nothing to run"), "{}", refused.text);
    assert_eq!(launched(&h), [a, b]);
}

#[tokio::test]
async fn a_paused_map_run_launches_nothing_until_it_resumes_and_a_cancelled_one_releases_its_children() {
    let h = mapping(8, 2);
    let [a, b, c, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    let r = result(&start(&h, MAP, &p["membership"]).await);
    let id = r["run"]["id"].as_str().unwrap().to_string();
    let ta = join(&h, a).await;
    join(&h, b).await;

    result(&h.exec(&format!("async () => wf.flow.pause({{ run: {id:?} }})")).await);
    finish(&h, &ta, a).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "a paused run launches nothing");
    let shown = listed(&h).await;
    assert_eq!((&shown["id"], &shown["state"]), (&json!(id), &json!("paused")), "{shown:#}");
    let ready = child_of(&shown, c);
    assert_eq!(ready["status"], "ready", "{ready:#}");
    assert!(ready["why"].as_str().unwrap().contains("the run is paused"), "{ready:#}");

    let resumed = result(&h.exec(&format!("async () => wf.flow.resume({{ run: {id:?} }})")).await);
    assert_eq!(resumed["run"]["state"], "active");
    assert_eq!(launched(&h), [a, b, c], "resuming picks at once");

    let cancelled = result(&h.exec(&format!("async () => wf.flow.cancel({{ run: {id:?} }})")).await);
    assert_eq!(cancelled["run"]["state"], "cancelled");
    let again = preview(&h, MAP).await;
    assert!(again["skipped"].as_array().unwrap().iter().all(|e| e["reason"] != "inRun"), "{again:#}");
    assert_no_github_writes(&h);
}

pub(crate) fn child_of<'a>(run: &'a Value, key: &str) -> &'a Value {
    run["map"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == key)
        .unwrap_or_else(|| panic!("{key}: {run:#}"))
}

pub(crate) async fn listed(h: &H) -> Value {
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs.as_array().unwrap().len(), 1, "{runs:#}");
    runs[0].clone()
}

#[tokio::test]
async fn the_board_keeps_the_last_map_read_for_a_late_finisher() {
    let h = mapping(8, 2);
    map(&h, &["PROJ-2"]);
    child(&h, "PROJ-2", &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    crate::flow::add_finished_runs(&h, json!({"kind": "map", "site": SITE, "key": "PROJ-3"}));
    crate::flow::add_finished_runs(&h, json!({"kind": "lane", "lane": "alpha"}));
    h.clock.advance_minutes(11);
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    h.app.wf.refresh_map_runs().await;

    let runs = h.app.wf.run_list().await.unwrap();
    assert_eq!(runs.len(), 20);
    let recent = runs.iter().find(|r| r.id == "run-1").unwrap();
    assert_eq!(recent.map.as_ref().unwrap().title.as_deref(), Some("Ticket PROJ-1"));
    assert!(!runs.iter().any(|r| r.id == "run-11"));
}

#[tokio::test]
async fn a_map_run_on_the_board_shows_its_watcher_and_every_child_with_a_reason_and_its_controls_work() {
    let h = mapping(8, 2);
    let [a, b, c, d, e, f, g, last] = eight(&h);
    h.fake.set_voice("https://voice.example", &["tok-SECRET-1"]);
    let mut watcher = inspan::fake::thread("mcp:map", "running", "2026-12-01T00:00:00Z");
    watcher["link"] = json!("https://t3/mcp:map?key=tok-SECRET-1");
    h.fake.put(watcher);
    h.wf("mcp:map", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP })).await;
    let p = preview(&h, MAP).await;
    let r = result(&start(&h, MAP, &p["membership"]).await);
    let id = r["run"]["id"].as_str().unwrap().to_string();
    let ta = join(&h, a).await;
    let tb = join(&h, b).await;

    let run = listed(&h).await;
    assert_eq!(run["target"], json!({ "kind": "map", "site": SITE, "key": MAP }), "{run:#}");
    assert_eq!(run["map"]["url"], format!("{BASE}/browse/{MAP}"));
    assert_eq!(run["map"]["title"], format!("Ticket {MAP}"));
    assert_eq!(run["members"], json!([]), "a map run lists its Jira children, not GitHub members");
    let watchers = run["map"]["watchers"].as_array().unwrap();
    assert_eq!(watchers.len(), 1, "{run:#}");
    assert_eq!((&watchers[0]["label"], &watchers[0]["thread"]), (&json!(MAP), &json!("mcp:map")));
    let keys: Vec<&str> =
        run["map"]["children"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap()).collect();
    assert_eq!(keys, EIGHT);
    for child in run["map"]["children"].as_array().unwrap() {
        assert!(!child["why"].as_str().unwrap().is_empty(), "{child:#}");
        assert_eq!(child["url"], format!("{BASE}/browse/{}", child["key"].as_str().unwrap()));
    }
    for (key, thread) in [(a, &ta), (b, &tb)] {
        let running = child_of(&run, key);
        assert_eq!(running["status"], "running", "{running:#}");
        assert_eq!((&running["ticket"]["label"], &running["ticket"]["thread"]), (&json!(key), &json!(thread)));
    }
    let waits = |key: &str, on: &[&str]| {
        let w = child_of(&run, key);
        assert_eq!(w["status"], "waiting", "{w:#}");
        assert_eq!(w["on"], json!(on), "{w:#}");
        assert_eq!(w["why"], format!("Waits on {}", on.join(", ")), "{w:#}");
    };
    waits(c, &[a]);
    for k in [d, e, f] {
        waits(k, &[b]);
    }
    waits(g, &[d, e, f]);
    waits(last, &[g]);
    assert_eq!(
        run["progress"],
        json!({ "total": 8, "running": 2, "blocked": 0, "ready": 0, "waiting": 6, "skipped": 0, "stalled": 0, "done": 0 })
    );

    h.wf("mcp:map", "send", json!({ "kind": "gate", "gate": "scope", "body": "**ACTION NEEDED:** settle the scope" }))
        .await;
    h.wf(
        &ta,
        "send",
        json!({ "kind": "blocker", "ask": "Which schema?", "options": ["v1", "v2"], "body": "two schemas" }),
    )
    .await;
    let run = listed(&h).await;
    assert_eq!(run["map"]["watchers"][0]["blocked"], true, "the map's decision waits on the user: {run:#}");
    assert_eq!(child_of(&run, a)["ticket"]["blocked"], true, "{run:#}");
    assert_eq!((&run["progress"]["running"], &run["progress"]["blocked"]), (&json!(1), &json!(1)));

    let mut renamed = jira_issue(BASE, a, "Renamed in Jira", "To Do", "new");
    renamed["fields"]["description"] = json!(child_text(&blockers_of(a)));
    h.jira.put(SITE, renamed);
    finish(&h, &tb, b).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, d], "B's place goes to D");
    let run = listed(&h).await;
    assert_eq!(child_of(&run, a)["title"], "Renamed in Jira", "a running child shows its latest title: {run:#}");
    assert_eq!(child_of(&run, b)["status"], "done");
    let launching = child_of(&run, d);
    assert_eq!((&launching["status"], &launching["ticket"]["label"]), (&json!("running"), &json!(d)), "{run:#}");
    for k in [e, f] {
        let w = child_of(&run, k);
        assert_eq!((&w["status"], &w["why"]), (&json!("ready"), &json!("Waits for a free run slot")), "{w:#}");
    }

    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let act = |action: &str| format!("/api/flow/runs/{id}/{action}");
    let board_run = |v: Value| v["runs"].as_array().unwrap().iter().find(|r| r["id"] == id.as_str()).cloned().unwrap();
    let paused = s.post(&act("pause"), json!({}), Some(&csrf), Some(&s.base)).await;
    assert_eq!(paused.status(), 200);
    assert_eq!(board_run(s.get("/api/flow/runs").await)["state"], "paused");
    let resumed = s.post(&act("resume"), json!({}), Some(&csrf), Some(&s.base)).await;
    assert_eq!(resumed.status(), 200);
    assert_eq!(board_run(s.get("/api/flow/runs").await)["state"], "active");
    let cancelled = s.post(&act("cancel"), json!({}), Some(&csrf), Some(&s.base)).await;
    assert_eq!(cancelled.status(), 200);
    let gone = board_run(s.get("/api/flow/runs").await);
    assert_eq!(gone["state"], "cancelled");
    assert_eq!(child_of(&gone, a)["status"], "running", "cancelling leaves running tickets alone: {gone:#}");
    for shown in [gone, board_run(s.get("/api/flow").await)] {
        let watcher = &shown["map"]["watchers"][0];
        assert_eq!(watcher["label"], MAP);
        assert_eq!(watcher["link"], "https://t3/mcp:map?key=[redacted]", "{shown:#}");
    }
    assert_no_github_writes(&s.h);
}

#[tokio::test]
async fn a_map_run_not_read_since_a_restart_shows_its_children_unread_until_a_pick_reads_its_map() {
    let mut h = mapping(8, 2);
    let [a, b, c, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    let r = result(&start(&h, MAP, &p["membership"]).await);
    let id = r["run"]["id"].as_str().unwrap().to_string();
    join(&h, a).await;
    join(&h, b).await;
    result(&h.exec(&format!("async () => wf.flow.pause({{ run: {id:?} }})")).await);

    h.reopen();
    let run = listed(&h).await;
    assert_eq!(child_of(&run, a)["status"], "running", "{run:#}");
    let unread = child_of(&run, c);
    assert_eq!((&unread["status"], &unread["reason"]), (&json!("skipped"), &json!("unread")), "{run:#}");
    assert!(unread["why"].as_str().unwrap().starts_with("Not read from Jira since inspan started"), "{unread:#}");

    pick(&h).await;
    let run = listed(&h).await;
    assert_eq!(run["state"], "paused");
    assert_eq!(child_of(&run, c)["status"], "waiting", "a pick reads a paused run's map for the board: {run:#}");
    assert_eq!(launched(&h), [a, b], "a paused run launches nothing");
}

#[tokio::test]
async fn a_new_membership_keeps_the_children_the_run_launched_so_none_launches_twice() {
    let h = mapping(8, 2);
    let [a, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;
    h.wf(&ta, "send", json!({ "kind": "handoff", "body": "stopped" })).await;

    map(&h, &EIGHT[1..]);
    let without = preview(&h, MAP).await;
    let r = result(&start(&h, MAP, &without["membership"]).await);
    assert_eq!(r["reused"], true, "{r:#}");
    let kept = r["run"]["jira"].as_array().unwrap().iter().find(|m| m["key"] == a).cloned();
    assert_eq!(kept.map(|m| m["launched"].clone()), Some(json!(true)), "{r:#}");

    map(&h, &EIGHT);
    result(&start(&h, MAP, &p["membership"]).await);
    pick(&h).await;
    assert_eq!(launched(&h).iter().filter(|k| *k == a).count(), 1, "{:?}", launched(&h));
    let back = preview(&h, MAP).await;
    let stalled = back["skipped"].as_array().unwrap().iter().find(|e| e["key"] == a).unwrap();
    assert_eq!(stalled["status"], "stalled", "{back:#}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_child_that_names_another_parent_before_its_launch_is_left_for_a_later_pick() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 2);
    let [a, b, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let (r, ()) = tokio::join!(start(&h, MAP, &p["membership"]), async {
        gate.arrived().await;
        put(&h, b, "Part of PROJ-20", false);
        gate.release();
    });
    let r = result(&r);
    assert_eq!(launched(&h), [a]);
    let held = r["pick"]["picked"].as_array().unwrap().iter().find(|v| v["label"] == b).unwrap();
    let why = format!("{b} no longer names {MAP} as its only parent, so a later pick plans it again");
    assert_eq!(held["reason"], why, "{r:#}");
    let run = &runs(&h)[0];
    let member = run["jira"].as_array().unwrap().iter().find(|m| m["key"] == b).unwrap();
    assert!(member.get("launched").is_none() && member.get("failed").is_none(), "{run:#}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_launch_t3_does_not_confirm_counts_as_launched() {
    use inspan::fake::{Failure, Rule};
    let h = mapping(8, 2);
    let [a, b, ..] = eight(&h);
    h.fake.fault(Rule::on("t3_thread_launch").fail_after_effect(Failure::down("lost reply")));
    let p = preview(&h, MAP).await;
    let r = result(&start(&h, MAP, &p["membership"]).await);
    let picked = r["pick"]["picked"].as_array().unwrap();
    assert!(picked.iter().all(|v| v["launched"]["pending"] == true), "{r:#}");
    let run = &runs(&h)[0];
    let sent: Vec<&str> = run["jira"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["launched"] == true)
        .map(|m| m["key"].as_str().unwrap())
        .collect();
    assert_eq!(sent, [a, b], "{run:#}");
}

#[tokio::test]
async fn a_map_whose_backlink_search_fails_starts_no_run() {
    let h = mapping(8, 2);
    eight(&h);
    h.jira.answer_page(SITE, None, inspan::jira::Fetched::Status(500));
    let p = preview(&h, MAP).await;
    let refused = start(&h, MAP, &p["membership"]).await;
    assert!(err_text(&refused).contains("was not read in full"), "{}", refused.text);
    assert!(runs(&h).is_empty());
    assert!(launched(&h).is_empty());
}

#[tokio::test]
async fn a_child_with_an_open_ticket_fills_a_run_slot_in_the_preview_and_the_start() {
    let h = mapping(8, 2);
    let [a, b, ..] = eight(&h);
    h.fake.put(inspan::fake::thread("mcp:a", "running", "2026-12-01T00:00:00Z"));
    h.wf("mcp:a", "join", json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a })).await;
    let p = preview(&h, MAP).await;
    assert_eq!((&p["free"], keys(&p["start"])), (&json!(1), vec![b]), "{p:#}");
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [b]);
}

#[tokio::test]
async fn a_child_whose_blocker_reopens_before_its_launch_waits_for_a_later_pick() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 3);
    let [a, b, _, d, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    join(&h, a).await;
    let tb = join(&h, b).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    tokio::join!(
        async {
            finish(&h, &tb, b).await;
            pick(&h).await
        },
        async {
            gate.arrived().await;
            child(&h, b, &[]);
            gate.release();
        }
    );
    assert_eq!(launched(&h), [a, b, d], "E and F wait once B reopens");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_run_whose_slots_fill_while_a_launch_resolves_its_project_launches_nothing_over_them() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 2);
    let [_, _, c, d, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    let gate = Gate::new();
    // Call 1 is map_start's active-project routing snapshot; call 2 is launch_unlocked resolving the first child.
    h.fake.fault(Rule::on("t3_project_list").call(2).gate(&gate));
    let (r, ()) = tokio::join!(start(&h, MAP, &p["membership"]), async {
        gate.arrived().await;
        for key in [c, d] {
            let thread = format!("mcp:{key}");
            h.fake.put(inspan::fake::thread(&thread, "running", "2026-12-01T00:00:00Z"));
            h.wf(&thread, "join", json!({ "parent": BOARD, "label": key, "role": "ticket", "issue": key })).await;
        }
        gate.release();
    });
    let r = result(&r);
    assert!(launched(&h).is_empty(), "{r:#}");
    let first = &r["pick"]["picked"][0]["launched"];
    assert_eq!(first["retryable"], true, "{r:#}");
    assert!(first["error"].as_str().unwrap().contains("every slot of flow run"), "{r:#}");
}

#[tokio::test]
async fn a_start_that_read_the_map_before_another_start_approved_a_new_membership_starts_nothing() {
    let h = mapping(8, 2);
    let [_, _, c, ..] = eight(&h);
    let old = preview(&h, MAP).await;
    result(&start(&h, MAP, &old["membership"]).await);
    let release = h.jira.hold_bind_after_next_view(SITE);
    let (late, newer) = tokio::join!(start(&h, MAP, &old["membership"]), async {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !h.jira.bind_held() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the late start never read the map");
        let without: Vec<&str> = EIGHT.iter().copied().filter(|k| *k != c).collect();
        map(&h, &without);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        release.notify_one();
        p
    });
    assert!(err_text(&late).contains("another start approved a different membership"), "{}", late.text);
    let runs = runs(&h);
    assert_eq!(runs[0]["membership"], newer["membership"], "{runs:#?}");
    assert!(runs[0]["jira"].as_array().unwrap().iter().all(|m| m["key"] != c), "{runs:#?}");
}

#[tokio::test]
async fn a_child_that_gains_a_blocker_no_one_can_resolve_waits_and_picks_carry_their_title_and_why() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 3);
    let [a, b, _, d, e, f, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    join(&h, a).await;
    let tb = join(&h, b).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    tokio::join!(
        async {
            finish(&h, &tb, b).await;
            pick(&h).await
        },
        async {
            gate.arrived().await;
            put(&h, e, &format!("Part of {MAP}\nBlocked by: {b}, pending design approval"), false);
            gate.release();
        }
    );
    assert_eq!(launched(&h), [a, b, d], "E waits on a blocker no one can resolve");
    h.app.wf.refresh_map_runs().await;
    let r = result(&h.exec("async () => wf.flow.next()").await);
    assert_eq!(launched(&h), [a, b, d, f], "{r:#}");
    let pick = &r["picked"][0];
    assert_eq!((&pick["label"], &pick["title"]), (&json!(f), &json!(format!("Ticket {f}"))), "{r:#}");
    assert!(pick["why"].is_string() && pick.get("priority").is_some(), "{r:#}");
}

#[tokio::test]
async fn a_start_that_read_the_map_before_others_approved_and_restored_its_membership_starts_nothing() {
    let h = mapping(8, 2);
    let [_, _, c, d, ..] = eight(&h);
    let all = preview(&h, MAP).await;
    result(&start(&h, MAP, &all["membership"]).await);
    let without = |gone: &str| EIGHT.iter().copied().filter(|k| *k != gone).collect::<Vec<_>>();
    map(&h, &without(c));
    let smaller = preview(&h, MAP).await;
    let release = h.jira.hold_bind_after_next_view(SITE);
    let (late, ()) = tokio::join!(start(&h, MAP, &smaller["membership"]), async {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !h.jira.bind_held() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the late start never read the map");
        map(&h, &without(d));
        let other = preview(&h, MAP).await;
        result(&start(&h, MAP, &other["membership"]).await);
        map(&h, &EIGHT);
        let back = preview(&h, MAP).await;
        assert_eq!(back["membership"], all["membership"]);
        result(&start(&h, MAP, &back["membership"]).await);
        release.notify_one();
    });
    assert!(err_text(&late).contains("another start approved a different membership"), "{}", late.text);
    let runs = runs(&h);
    assert_eq!(runs[0]["membership"], all["membership"], "{runs:#?}");
    assert!(runs[0]["jira"].as_array().unwrap().iter().any(|m| m["key"] == c), "{runs:#?}");
}

#[tokio::test]
async fn a_run_finishes_once_a_child_whose_launch_failed_is_done_in_jira() {
    use inspan::fake::{Failure, Rule};
    let h = mapping(8, 2);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    map(&h, &[a, b]);
    child(&h, a, &[]);
    child(&h, b, &[]);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("no such project")));
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [b]);
    let tb = join(&h, b).await;
    put(&h, a, &child_text(&[]), true);
    finish(&h, &tb, b).await;
    pick(&h).await;
    let runs = runs(&h);
    assert_eq!(runs[0]["state"], "done", "{runs:#?}");
}

#[tokio::test]
async fn a_child_that_gains_a_blocker_outside_the_map_before_its_launch_waits() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 2);
    let [a, b, ..] = eight(&h);
    put(&h, "PROJ-30", "Elsewhere", true);
    let p = preview(&h, MAP).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let (r, ()) = tokio::join!(start(&h, MAP, &p["membership"]), async {
        gate.arrived().await;
        put(&h, b, &format!("Part of {MAP}\nBlocked by: PROJ-30"), false);
        gate.release();
    });
    let r = result(&r);
    assert_eq!(launched(&h), [a], "{r:#}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_run_whose_new_approval_leaves_the_map_empty_finishes() {
    let h = mapping(8, 2);
    let a = "PROJ-2";
    map(&h, &[a]);
    child(&h, a, &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    put(&h, a, "Moved elsewhere", false);
    map(&h, &[]);
    let empty = preview(&h, MAP).await;
    let r = result(&start(&h, MAP, &empty["membership"]).await);
    assert_eq!(r["reused"], true, "{r:#}");
    pick(&h).await;
    let runs = runs(&h);
    assert_eq!(runs[0]["state"], "done", "{runs:#?}");
}

#[tokio::test]
async fn a_child_whose_done_blocker_leaves_the_map_before_its_launch_waits() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 2);
    let [free, blocker, waiting] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[free, blocker, waiting]);
    child(&h, free, &[]);
    put(&h, blocker, &child_text(&[]), true);
    child(&h, waiting, &[blocker]);
    let p = preview(&h, MAP).await;
    assert_eq!(keys(&p["start"]), [free, waiting], "{p:#}");
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let (r, ()) = tokio::join!(start(&h, MAP, &p["membership"]), async {
        gate.arrived().await;
        put(&h, blocker, "Part of PROJ-99", true);
        gate.release();
    });
    let r = result(&r);
    assert_eq!(launched(&h), [free], "{r:#}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn launch_resolves_project_before_reading_jira_and_clarifies_ambiguous_routing() {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": {
            "jira": { "PROJ": { "project": "Widgets", "site": SITE } },
            "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    let mut a = project("p-widgets-a", "/src/widgets-a");
    a["title"] = json!("Widgets");
    let mut b = project("p-widgets-b", "/src/widgets-b");
    b["title"] = json!("widgets");
    h.fake.set_projects(vec![a, b]);
    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);
    child(&h, "PROJ-3", &["PROJ-2"]);

    // Direct wf.launchTicket fails on ambiguous project title without reading Jira
    let direct = h.exec("async () => wf.launchTicket({ issue: 'PROJ-1' })").await;
    assert!(err_text(&direct).contains("matches several T3 projects"), "{}", direct.text);
    assert!(h.jira.calls().is_empty(), "must not read Jira before project resolves: {:?}", h.jira.calls());

    let s = crate::board::start(h).await;
    let csrf = s.csrf();

    // Board /api/launch asks to clarify ambiguous project routing without reading Jira
    let ambig = s.post("/api/launch", json!({ "issues": ["PrOj-1"] }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(ambig.status(), 200);
    let body: Value = ambig.json().await.unwrap();
    let row = &body["results"][0];
    assert_eq!(row["ok"], false, "{body:#}");
    assert_eq!(row["resolution"], "clarify", "{body:#}");
    let opts = row["options"].as_array().unwrap();
    assert_eq!(opts.len(), 2, "{row:#}");
    assert!(s.h.jira.calls().is_empty(), "must not read Jira on ambiguous routing: {:?}", s.h.jira.calls());
    assert!(s.h.fake.launched().is_empty());

    // Unmapped Jira key also asks which project without reading Jira
    let unmapped = s.post("/api/launch", json!({ "issues": ["OTHER-5"] }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(unmapped.status(), 200);
    let ubody: Value = unmapped.json().await.unwrap();
    assert_eq!(ubody["results"][0]["resolution"], "clarify", "{ubody:#}");
    assert!(s.h.jira.calls().is_empty(), "must not read Jira on unmapped routing: {:?}", s.h.jira.calls());

    // Providing an explicit project id resolves cleanly, launches watcher, and offers the map run
    let picked = s
        .post(
            "/api/launch",
            json!({ "issues": [{ "issue": "PrOj-1", "project": "p-widgets-b" }] }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(picked.status(), 200);
    let pbody: Value = picked.json().await.unwrap();
    let res = &pbody["results"][0];
    assert_eq!(res["ok"], true, "{pbody:#}");
    assert_eq!(res["projectId"], "p-widgets-b", "{pbody:#}");
    assert_eq!(keys(&res["epicRun"]["preview"]["start"]), ["PROJ-2"], "{pbody:#}");
    assert_eq!(keys(&res["epicRun"]["preview"]["wait"]), ["PROJ-3"], "{pbody:#}");
    assert_eq!(res["epicRun"]["preview"]["children"], json!(2));
    assert_eq!(res["epicRun"]["preview"]["membershipConfirmed"], json!(true));

    // Previewing without the chosen project surfaces ambiguous child routing instead of promising start
    let unrouted_preview: Value = s
        .post("/api/flow/runs/preview", json!({ "epic": "PROJ-1", "slots": 2 }), Some(&csrf), Some(&s.base))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(keys(&unrouted_preview["start"]), Vec::<String>::new(), "{unrouted_preview:#}");
    assert_eq!(unrouted_preview["skipped"][0]["reason"], "unrouted", "{unrouted_preview:#}");

    // Join watcher -> card carries chosen project -> starting launches PROJ-2 in p-widgets-b
    let watcher = res["thread"].as_str().unwrap().to_string();
    let brief = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    s.h.exec_as(&watcher, &join_call).await;
    let card = s.h.app.wf.cards().unwrap().into_iter().find(|c| c.run.is_some()).expect("map offer card");
    assert_eq!(card.run.as_ref().unwrap().project.as_deref(), Some("p-widgets-b"));
    // S12: a card-bound start rejects a conflicting project instead of launching children in the wrong workspace
    let bad_proj = s
        .post(
            "/api/flow/runs",
            json!({
                "epic": "PROJ-1",
                "slots": 2,
                "membership": res["epicRun"]["preview"]["membership"],
                "project": "p-widgets-a",
                "card": card.id,
                "at": card.at,
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(bad_proj.status(), 400);
    assert!(bad_proj.text().await.unwrap().contains("p-widgets-b"));
    assert!(s.h.app.wf.cards().unwrap().iter().any(|c| c.id == card.id), "card stays open on project mismatch");

    let start = s
        .post(
            "/api/flow/runs",
            json!({
                "epic": "PROJ-1",
                "slots": 2,
                "membership": res["epicRun"]["preview"]["membership"],
                "project": "p-widgets-b",
                "card": card.id,
                "at": card.at,
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(start.status(), 200);
    let receipt: Value = start.json().await.unwrap();
    assert_eq!(receipt["pick"]["picked"][0]["launched"]["ok"], true, "{receipt:#}");
    assert_eq!(receipt["pick"]["picked"][0]["launched"]["projectId"], "p-widgets-b", "{receipt:#}");
    assert_eq!(launched(&s.h), ["PROJ-1", "PROJ-2"], "{receipt:#}");

    // S13: preview and start reject a conflicting project for an existing pinned map run
    let conflict_preview = s
        .post(
            "/api/flow/runs/preview",
            json!({ "epic": "PROJ-1", "slots": 2, "project": "p-widgets-a" }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(conflict_preview.status(), 400);
    assert!(conflict_preview.text().await.unwrap().contains("already pinned"));
    let conflict_start = s
        .post(
            "/api/flow/runs",
            json!({
                "epic": "PROJ-1",
                "slots": 2,
                "membership": res["epicRun"]["preview"]["membership"],
                "project": "p-widgets-a",
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(conflict_start.status(), 400);
    assert!(conflict_start.text().await.unwrap().contains("already pinned"));

    // S3: typing the Jira key prefix ("FIXED") must not match an unrelated T3 project
    let file = s.h.dir.path().join("inspan-config.json");
    std::fs::write(
        &file,
        json!({
            "maxTicketsTotal": 8,
            "flow": { "maxTickets": 2, "launch": "ask" },
            "trackers": {
                "jira": {
                    "STALE": { "project": "RemovedProject", "site": SITE },
                    "FIXED": { "project": "p-widgets-a", "site": SITE }
                },
                "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
            }
        })
        .to_string(),
    )
    .unwrap();
    s.h.app.wf.set_config_path(file);
    s.h.app.wf.reload_config().await.unwrap();
    put(&s.h, "FIXED-1", "Plain fixed ticket", false);
    s.h.jira.put_backlinks(SITE, "FIXED-1", Vec::new());

    let stale = s.post("/api/launch", json!({ "issues": ["STALE-1"] }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(stale.status(), 200);
    let stale_body: Value = stale.json().await.unwrap();
    assert_eq!(stale_body["results"][0]["resolution"], "clarify", "{stale_body:#}");

    // S3: typing the Jira key prefix ("FIXED") must clarify instead of matching a project by issue key
    let prefix_answer = s
        .post(
            "/api/launch",
            json!({ "issues": [{ "issue": "FIXED-1", "answer": "FIXED" }] }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(prefix_answer.status(), 200);
    let pfx_body: Value = prefix_answer.json().await.unwrap();
    assert_eq!(pfx_body["results"][0]["resolution"], "clarify", "{pfx_body:#}");

    // Typed clarification answer ("p-widgets-b") wins even though FIXED now maps unambiguously to p-widgets-a
    let answered = s
        .post(
            "/api/launch",
            json!({ "issues": [{ "issue": "FIXED-1", "answer": "p-widgets-b" }] }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(answered.status(), 200);
    let abody: Value = answered.json().await.unwrap();
    assert_eq!(abody["results"][0]["ok"], true, "{abody:#}");
    assert_eq!(abody["results"][0]["projectId"], "p-widgets-b", "{abody:#}");
}

#[tokio::test]
async fn launch_offers_jira_map_card_from_key_or_url_and_handles_decline_and_start() {
    let h = mapping(8, 2);
    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);
    child(&h, "PROJ-3", &["PROJ-2"]);
    let s = crate::board::start(h).await;
    let csrf = s.csrf();

    // Launch via mixed-case key -> watcher ticket + offer preview matching browse URL preview
    let r = s.post("/api/launch", json!({ "issues": ["PrOj-1"] }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let launched_body: Value = r.json().await.unwrap();
    let res = &launched_body["results"][0];
    assert_eq!(res["ok"], true, "{launched_body:#}");
    let offer_preview = &res["epicRun"]["preview"];
    let url_preview: Value = s
        .post(
            "/api/flow/runs/preview",
            json!({ "epic": format!("{BASE}/browse/proj-1"), "slots": 2 }),
            Some(&csrf),
            Some(&s.base),
        )
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(offer_preview["target"], url_preview["target"]);
    assert_eq!(offer_preview["membership"], url_preview["membership"]);
    assert_eq!(offer_preview["start"], url_preview["start"]);
    assert_eq!(offer_preview["wait"], url_preview["wait"]);
    assert_eq!(offer_preview["free"], json!(2), "watcher's own claim must not consume a preview slot");

    let brief = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    assert!(brief.contains("Jira map with child issues"), "{brief}");
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    let watcher1 = res["thread"].as_str().unwrap().to_string();
    s.h.exec_as(&watcher1, &join_call).await;

    let cards = s.h.app.wf.cards().unwrap();
    assert_eq!(cards.len(), 1, "{cards:?}");
    let card = &cards[0];
    assert_eq!(card.options, vec!["start run", "split serially"]);
    assert!(
        card.text.contains("all PROJ children") && card.text.contains(SITE) && card.text.contains("p-widgets"),
        "{}",
        card.text
    );
    let rc = card.run.as_ref().unwrap();
    assert_eq!(rc.site.as_deref(), Some(SITE));
    assert_eq!(rc.key.as_deref(), Some("PROJ-1"));
    assert_eq!(rc.membership.as_deref(), offer_preview["membership"].as_str());

    // Declining starts no run and no children, and a stale RunDialog start carrying the declined card is refused
    s.h.app.wf.answer(&card.id, "split serially").await.unwrap();
    assert!(s.h.app.store.flow_runs().unwrap().is_empty(), "declining must start no run");
    assert_eq!(s.h.fake.launched().len(), 1, "declining must start no children");
    let stale_start = s
        .post(
            "/api/flow/runs",
            json!({
                "epic": format!("{BASE}/browse/PROJ-1"),
                "slots": 2,
                "membership": url_preview["membership"],
                "card": card.id,
                "at": card.at,
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(stale_start.status(), 404);
    assert!(s.h.app.store.flow_runs().unwrap().is_empty(), "stale card start must not create a run");
    assert_eq!(s.h.fake.launched().len(), 1, "stale card start must not launch children");
    s.h.wf(&watcher1, "send", json!({ "kind": "handoff", "body": "done" })).await;

    // Launch via browse URL, then start through POST /api/flow/runs with previewed membership
    let r2 =
        s.post("/api/launch", json!({ "issues": [format!("{BASE}/browse/proj-1")] }), Some(&csrf), Some(&s.base)).await;
    let body2: Value = r2.json().await.unwrap();
    let res2 = &body2["results"][0];
    assert_eq!(res2["ok"], true, "{body2:#}");
    let watcher2 = res2["thread"].as_str().unwrap().to_string();
    let brief2 = s.h.fake.launched()[1]["message"].as_str().unwrap().to_string();
    let join2 = brief2.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    s.h.exec_as(&watcher2, &join2).await;
    assert_eq!(s.h.app.wf.cards().unwrap().len(), 1);

    let start_resp = s
        .post(
            "/api/flow/runs",
            json!({
                "epic": format!("{BASE}/browse/PROJ-1"),
                "slots": 2,
                "membership": url_preview["membership"]
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(start_resp.status(), 200);
    let started: Value = start_resp.json().await.unwrap();
    assert_eq!(started["run"]["target"], json!({ "kind": "map", "site": SITE, "key": "PROJ-1" }));
    assert!(s.h.app.wf.cards().unwrap().is_empty(), "starting the map run resolves its open offer card");
    assert_eq!(launched(&s.h), ["PROJ-1", "PROJ-1", "PROJ-2"], "ready child launched");
    assert_no_github_writes(&s.h);
}

#[tokio::test]
async fn launch_carries_the_site_or_key_problem_into_the_ticket_without_claiming_a_map() {
    let cfg = Config::from_value(json!({ "flow": { "maxTickets": 2, "launch": "ask" }, "trackers": {} })).unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let url = format!("{BASE}/browse/{MAP}");
    for (index, (raw, expected)) in
        [(url.as_str(), "trackers.sites"), ("PROJ-9", "no trackers.jira entry maps PROJ")].into_iter().enumerate()
    {
        let input = json!({ "issues": [{ "issue": raw, "project": "p-widgets" }] });
        let body: Value = s.post("/api/launch", input, Some(&csrf), Some(&s.base)).await.json().await.unwrap();
        let row = &body["results"][0];
        assert_eq!(row["ok"], true, "{body:#}");
        let why = row["epicRun"]["unread"].as_str().unwrap();
        assert!(why.contains(expected), "{why}");
        if raw == url {
            assert!(why.contains(SITE) && why.contains("Direct connector reads"), "{why}");
            assert!(!why.contains("project") && !why.contains("trackers.jira"), "{why}");
        }
        let launches = s.h.fake.launched();
        let brief = launches[index]["message"].as_str().unwrap();
        assert!(brief.contains(why) && brief.contains("If this is a Jira map"), "{brief}");
        assert!(brief.contains("wf.flow.discover") && brief.contains("wf.flow.preview"), "{brief}");
        assert!(brief.contains("wf.join"), "{brief}");
    }
    assert_eq!(s.h.fake.launched().len(), 2);
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    assert!(s.h.app.store.jira_requests().unwrap().is_empty());
    assert!(runs(&s.h).is_empty());
}

#[tokio::test]
async fn a_map_card_that_cannot_show_the_whole_destination_requires_preview() {
    let site = format!("{SITE}/{}", "path/".repeat(65).trim_end_matches('/'));
    let base = format!("https://{site}");
    let cfg = Config::from_value(json!({
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": { "sites": { (site.clone()): { "cli": "jira-acme", "config": "acme.yml" } } }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    for (key, description) in [(MAP, "h2. Children\n* PROJ-2"), ("PROJ-2", "Part of PROJ-1")] {
        let mut ticket = jira_issue(&base, key, key, "To Do", "new");
        ticket["fields"]["description"] = json!(description);
        h.jira.put(&site, ticket);
    }
    h.jira.put_backlinks(&site, MAP, Vec::new());
    let row = result(
        &h.exec(&format!("async () => wf.launchTicket({{ issue: '{base}/browse/{MAP}', project: 'p-widgets' }})"))
            .await,
    );
    assert_eq!(keys(&row["epicRun"]["preview"]["start"]), ["PROJ-2"], "{row:#}");
    let launches = h.fake.launched();
    let join = launches[0]["message"].as_str().unwrap().lines().find(|l| l.starts_with("async () =>")).unwrap();
    result(&h.exec_as(row["thread"].as_str().unwrap(), join).await);
    let card = &h.app.wf.cards().unwrap()[0];
    assert!(card.text.contains("Preview run"), "{}", card.text);
    assert_eq!(card.options, ["split serially"]);
    let run = card.run.as_ref().unwrap();
    assert_eq!(run.project.as_deref(), Some("p-widgets"));
    assert_eq!(run.site.as_deref(), Some(site.as_str()));
    assert!(run.membership.is_none());
    let err = h.app.wf.answer(&card.id, "start run").await.unwrap_err();
    assert!(err.to_string().contains("preview"), "{err}");
    assert!(runs(&h).is_empty());
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test]
async fn launch_keeps_unrouted_children_visible_without_offering_to_start_an_empty_run() {
    let h = mapping(8, 2);
    map(&h, &["OTHER-2", "OTHER-3"]);
    for key in ["OTHER-2", "OTHER-3"] {
        child(&h, key, &[]);
    }
    let row = result(&h.exec("async () => wf.launchTicket({ issue: 'PROJ-1' })").await);
    let epic = &row["epicRun"];
    let p = &epic["preview"];
    assert_eq!(p["membershipConfirmed"], true, "{row:#}");
    assert!(epic.get("unread").is_none() && epic.get("card").is_none());
    assert_eq!(keys(&p["skipped"]), ["OTHER-2", "OTHER-3"]);
    let launches = h.fake.launched();
    let brief = launches[0]["message"].as_str().unwrap();
    for e in p["skipped"].as_array().unwrap() {
        assert_eq!(e["reason"], "unrouted", "{e}");
        let why = e["why"].as_str().unwrap();
        assert!(why.contains("trackers.jira.OTHER") && !why.contains("explicit project"), "{why}");
        assert!(brief.contains(e["url"].as_str().unwrap()), "{brief}");
    }
    let join = brief.lines().find(|l| l.starts_with("async () =>")).unwrap();
    result(&h.exec_as(row["thread"].as_str().unwrap(), join).await);
    assert!(h.app.wf.cards().unwrap().is_empty());
    assert!(runs(&h).is_empty());
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test]
async fn launch_explains_the_distinct_login_requirement_without_copying_configs() {
    let cfg = Config::from_value(json!({
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": { "sites": {
            SITE: { "cli": "jira-acme", "config": "acme.yml" },
            "other.acme.example": { "cli": "jira-other", "config": "other.yml" }
        }}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    for site in [SITE, "other.acme.example"] {
        h.jira.set_bound(
            site,
            inspan::jira::Bound::To(inspan::jira::Snapshot::new("private config", Some("shared-login"))),
        );
    }
    let row = result(
        &h.exec(&format!("async () => wf.launchTicket({{ issue: '{BASE}/browse/{MAP}', project: 'p-widgets' }})"))
            .await,
    );
    let why = row["epicRun"]["unread"].as_str().unwrap();
    assert!(why.contains(SITE) && why.contains("distinct login"), "{why}");
    assert!(!why.contains("shared-login") && !why.contains("private config"), "{why}");
    assert!(h.fake.launched()[0]["message"].as_str().unwrap().contains(why));
    assert!(h.jira.calls().is_empty());
}

#[tokio::test]
async fn launch_handles_partial_map_reads_plain_tickets_and_unreadable_jira_tickets() {
    let h = mapping(8, 2);
    // 1. Plain Jira ticket (readable, 0 children) -> plain ticket, no card, no epicRun
    put(&h, "PROJ-50", "Just a standalone ticket", false);
    h.jira.put_backlinks(SITE, "PROJ-50", Vec::new());

    // 2. Partial map read (lists PROJ-2 and unreadable PROJ-3) -> card without 1-click start
    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);

    let s = crate::board::start(h).await;
    let csrf = s.csrf();

    let plain = s.post("/api/launch", json!({ "issues": ["PROJ-50"] }), Some(&csrf), Some(&s.base)).await;
    let plain_body: Value = plain.json().await.unwrap();
    assert_eq!(plain_body["results"][0]["ok"], true, "{plain_body:#}");
    assert!(plain_body["results"][0].get("epicRun").is_none(), "plain ticket gets no epicRun: {plain_body:#}");

    let plain_launch = &s.h.fake.launched()[0];
    let brief = plain_launch["message"].as_str().unwrap();
    assert!(
        brief.starts_with(&format!("Work {BASE}/browse/PROJ-50 with the inspan-ticket skill.\n\n## inspan link")),
        "{brief}"
    );

    s.h.jira.answer(SITE, "PROJ-99", inspan::jira::Fetched::NotRun("private reader output".into()));
    let unread = s.post("/api/launch", json!({ "issues": ["PROJ-99"] }), Some(&csrf), Some(&s.base)).await;
    let unread_body: Value = unread.json().await.unwrap();
    assert_eq!(unread_body["results"][0]["ok"], true, "{unread_body:#}");
    let why = unread_body["results"][0]["epicRun"]["unread"].as_str().unwrap();
    assert!(why.contains("PROJ-99") && why.contains(SITE) && why.contains("failed"), "{why}");
    assert!(!why.contains("private reader output") && !why.contains("no access"), "{why}");
    let launches = s.h.fake.launched();
    let brief = launches[1]["message"].as_str().unwrap();
    assert!(brief.contains(why) && !brief.contains("private reader output"), "{brief}");
    assert!(s.h.app.wf.cards().unwrap().is_empty(), "unreadable Jira ticket raises no map card");

    // 4. Partial map -> raises card without one-click start run, then retry once readable allows start
    let partial = s.post("/api/launch", json!({ "issues": ["PROJ-1"] }), Some(&csrf), Some(&s.base)).await;
    let partial_body: Value = partial.json().await.unwrap();
    assert_eq!(partial_body["results"][0]["ok"], true, "{partial_body:#}");
    assert_eq!(partial_body["results"][0]["epicRun"]["preview"]["verdict"], "partial", "{partial_body:#}");
    let watcher = partial_body["results"][0]["thread"].as_str().unwrap().to_string();
    let brief = s.h.fake.launched()[2]["message"].as_str().unwrap().to_string();
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    s.h.exec_as(&watcher, &join_call).await;
    let cards = s.h.app.wf.cards().unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].options, vec!["split serially"]);
    assert_eq!(cards[0].run.as_ref().unwrap().membership, None);

    // Fix missing child and retry preview via board API
    child(&s.h, "PROJ-3", &["PROJ-2"]);
    let retry: Value = s
        .post("/api/flow/runs/preview", json!({ "epic": "PROJ-1", "slots": 2 }), Some(&csrf), Some(&s.base))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(retry["verdict"], "complete", "{retry:#}");
    let start_resp = s
        .post(
            "/api/flow/runs",
            json!({ "epic": "PROJ-1", "slots": 2, "membership": retry["membership"] }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(start_resp.status(), 200);
    assert!(s.h.app.wf.cards().unwrap().is_empty());
}

#[tokio::test]
async fn closing_an_empty_map_offer_rechecks_the_card_and_children_without_starting() {
    let h = mapping(8, 2);
    map(&h, &["PROJ-2"]);
    child(&h, "PROJ-2", &[]);
    let row = result(&h.exec("async () => wf.launchTicket({ issue: 'PROJ-1' })").await);
    let watcher = row["thread"].as_str().unwrap();
    let launches = h.fake.launched();
    let join = launches[0]["message"].as_str().unwrap().lines().find(|l| l.starts_with("async () =>")).unwrap();
    result(&h.exec_as(watcher, join).await);
    let card = h.app.wf.cards().unwrap().remove(0);
    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let path = format!("/api/cards/{}/close-empty-offer", card.id);
    let close = |body| s.post(&path, body, Some(&csrf), Some(&s.base));
    put(&s.h, "PROJ-2", "Part of PROJ-1", true);
    let p = preview(&s.h, MAP).await;
    assert_eq!(p["skipped"][0]["reason"], "closed");
    assert_eq!(s.h.app.wf.cards().unwrap().len(), 1);
    let body = json!({ "at": card.at, "token": card.token, "membership": p["membership"] });
    let mut stale = body.clone();
    stale["token"] = json!("old");
    assert_eq!(close(stale).await.status(), 404);

    child(&s.h, "PROJ-2", &[]);
    assert_eq!(close(body.clone()).await.status(), 400);
    put(&s.h, "PROJ-2", "Part of PROJ-1\nBlocked by: OPS-9", false);
    assert_eq!(close(body.clone()).await.status(), 400);
    put(&s.h, "PROJ-2", "Part of PROJ-1", true);
    map(&s.h, &["PROJ-2", "PROJ-3"]);
    put(&s.h, "PROJ-3", "Part of PROJ-1", true);
    assert_eq!(close(body.clone()).await.status(), 400);
    assert_eq!(s.h.app.wf.cards().unwrap().len(), 1);
    assert!(watcher_msgs(&s.h, watcher).iter().all(|m| !m.contains("No flow run")));

    map(&s.h, &["PROJ-2"]);
    assert_eq!(close(body.clone()).await.status(), 200);
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    assert_eq!(close(body).await.status(), 404);
    assert_eq!(watcher_msgs(&s.h, watcher).iter().filter(|m| m.contains("No flow run for Jira map PROJ-1")).count(), 1);
    assert!(runs(&s.h).is_empty());
    assert_eq!(s.h.fake.launched().len(), 1);
}

#[tokio::test]
async fn card_start_run_passes_previewed_membership_and_rejects_drift() {
    let h = mapping(8, 2);
    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);
    child(&h, "PROJ-3", &["PROJ-2"]);
    let s = crate::board::start(h).await;
    let csrf = s.csrf();

    let r = s.post("/api/launch", json!({ "issues": ["PROJ-1"] }), Some(&csrf), Some(&s.base)).await;
    let body: Value = r.json().await.unwrap();
    let watcher = body["results"][0]["thread"].as_str().unwrap().to_string();
    let brief = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    s.h.exec_as(&watcher, &join_call).await;
    let card_id = s.h.app.wf.cards().unwrap()[0].id.clone();

    // If a child joins before "start run" is clicked, membership mismatch refuses and keeps the card open
    map(&s.h, &["PROJ-2", "PROJ-3", "PROJ-4"]);
    child(&s.h, "PROJ-4", &[]);
    let err = s.h.app.wf.answer(&card_id, "start run").await.unwrap_err().to_string();
    assert!(err.contains("gained or lost children"), "{err}");
    assert_eq!(s.h.app.wf.cards().unwrap().len(), 1, "card stays open on membership drift");

    // Restore original membership -> clicking "start run" succeeds and starts the run
    map(&s.h, &["PROJ-2", "PROJ-3"]);
    let ans = s.h.app.wf.answer(&card_id, "start run").await.unwrap();
    assert_eq!(ans["card"], card_id);
    assert_eq!(ans["started"]["run"]["target"], json!({ "kind": "map", "site": SITE, "key": "PROJ-1" }));
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    assert_eq!(launched(&s.h), ["PROJ-1", "PROJ-2"]);
}

#[tokio::test]
async fn jira_map_edge_cases_cover_late_join_backlink_failure_and_spent_cards() {
    let h = mapping(8, 2);
    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);
    child(&h, "PROJ-3", &["PROJ-2"]);
    let s = crate::board::start(h).await;
    let csrf = s.csrf();

    // 1. Late watcher join after standalone start receives start reply instead of silent drop
    let r = s.post("/api/launch", json!({ "issues": ["PROJ-1"] }), Some(&csrf), Some(&s.base)).await;
    let body: Value = r.json().await.unwrap();
    let watcher = body["results"][0]["thread"].as_str().unwrap().to_string();
    let membership = body["results"][0]["epicRun"]["preview"]["membership"].as_str().unwrap().to_string();
    let brief = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();

    let start_resp = s
        .post(
            "/api/flow/runs",
            json!({ "epic": "PROJ-1", "slots": 2, "membership": membership }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(start_resp.status(), 200);

    // Now the watcher joins after the run already started
    s.h.exec_as(&watcher, &join_call).await;
    assert!(s.h.app.wf.cards().unwrap().is_empty(), "no offer card when run already holds the map");
    let sent = s.h.fake.sent();
    assert!(
        sent.iter().any(|m| {
            m["threadId"] == watcher
                && m["message"].as_str().is_some_and(|t| t.contains("Flow run run-1 started for Jira map PROJ-1"))
        }),
        "late-joining watcher must receive start reply: {sent:?}"
    );

    // 2. Backlink-only map whose backlink search fails with zero candidates keeps a partial offer card
    put(&s.h, "PROJ-20", "Map whose children come only from backlinks", false);
    s.h.jira.answer_page(SITE, None, inspan::jira::Fetched::Failed("Jira 503"));
    let r2 = s.post("/api/launch", json!({ "issues": ["PROJ-20"] }), Some(&csrf), Some(&s.base)).await;
    let body2: Value = r2.json().await.unwrap();
    assert_eq!(body2["results"][0]["ok"], true, "{body2:#}");
    assert_eq!(body2["results"][0]["epicRun"]["preview"]["membershipConfirmed"], json!(false), "{body2:#}");
    assert!(
        body2["results"][0]["epicRun"]["preview"]["missing"].as_array().is_some_and(|m| !m.is_empty()),
        "{body2:#}"
    );
    let w2 = body2["results"][0]["thread"].as_str().unwrap().to_string();
    let brief2 = s.h.fake.launched().last().unwrap()["message"].as_str().unwrap().to_string();
    let join2 = brief2.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    s.h.exec_as(&w2, &join2).await;
    let cards2 = s.h.app.wf.cards().unwrap();
    assert_eq!(cards2.len(), 1, "partial backlink discovery must keep an offer card with retry");
    assert_eq!(cards2[0].options, vec!["split serially"]);
    s.h.app.wf.answer(&cards2[0].id, "split serially").await.unwrap();
    s.h.jira.forget_page_answers(SITE);

    // 3. Spent Jira offer card closes when every child becomes Done in Jira (on start run and on flow pick)
    put(&s.h, "PROJ-30", "h2. Children\n* PROJ-31\n", false);
    s.h.jira.put_backlinks(SITE, "PROJ-30", Vec::new());
    put(&s.h, "PROJ-31", "Part of PROJ-30", false);
    let r3 = s.post("/api/launch", json!({ "issues": ["PROJ-30"] }), Some(&csrf), Some(&s.base)).await;
    let body3: Value = r3.json().await.unwrap();
    let w3 = body3["results"][0]["thread"].as_str().unwrap().to_string();
    let brief3 = s.h.fake.launched().last().unwrap()["message"].as_str().unwrap().to_string();
    let join3 = brief3.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    s.h.exec_as(&w3, &join3).await;
    let card3 = s.h.app.wf.cards().unwrap().remove(0);

    // Mark PROJ-31 held by an external blocker -> NOT spent, so card stays open on start run and on flow pick
    put(&s.h, "PROJ-31", "Part of PROJ-30\nBlocked by: OPS-9", false);
    let ext_err = s.h.app.wf.answer(&card3.id, "start run").await.unwrap_err().to_string();
    assert!(ext_err.contains("nothing to run") && !ext_err.contains("its run card is closed"), "{ext_err}");
    assert_eq!(s.h.app.wf.cards().unwrap().len(), 1, "external blocker must keep the offer card open");
    pick(&s.h).await;
    assert_eq!(s.h.app.wf.cards().unwrap().len(), 1, "flow pick must not close a card held by an external blocker");

    // Mark PROJ-31 Done -> flow pick closes the spent Jira map offer card cleanly
    put(&s.h, "PROJ-31", "Part of PROJ-30", true);
    pick(&s.h).await;
    assert!(s.h.app.wf.cards().unwrap().is_empty(), "spent Jira map card must close on flow pick");

    // 4. S1: later picks keep an unrouted cross-project child held instead of marking it launchFailed
    put(&s.h, "PROJ-40", "h2. Children\n* PROJ-41\n* OTHER-42\n", false);
    s.h.jira.put_backlinks(SITE, "PROJ-40", Vec::new());
    put(&s.h, "PROJ-41", "Part of PROJ-40", false);
    put(&s.h, "OTHER-42", "Part of PROJ-40", false);
    let p40 = preview(&s.h, "PROJ-40").await;
    assert_eq!(keys(&p40["start"]), ["PROJ-41"], "{p40:#}");
    assert_eq!(p40["skipped"][0]["reason"], "unrouted", "{p40:#}");
    let r40 = result(&start(&s.h, "PROJ-40", &p40["membership"]).await);
    assert_eq!(r40["run"]["target"]["key"], "PROJ-40");
    pick(&s.h).await;
    let runs_now = runs(&s.h);
    let run40 = runs_now.iter().find(|r| r["target"]["key"] == "PROJ-40").unwrap();
    let other_child = run40["jira"].as_array().unwrap().iter().find(|m| m["key"] == "OTHER-42").unwrap();
    assert!(
        other_child.get("failed").is_none(),
        "unrouted child must not become launchFailed on later pick: {run40:#}"
    );
}

#[tokio::test]
async fn jira_map_launch_retries_cleanly_if_site_mapping_reloads_mid_preview() {
    const SITE_B: &str = "jira-b.acme.example/jira";
    const BASE_B: &str = "https://jira-b.acme.example/jira";
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": {
            "jira": { "PROJ": { "project": "p-widgets-a", "site": SITE } },
            "sites": {
                SITE: { "cli": "jira-a", "config": "~/.config/.jira/a.yml" },
                SITE_B: { "cli": "jira-b", "config": "~/.config/.jira/b.yml" }
            }
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets-a", "/src/widgets-a"), project("p-widgets-b", "/src/widgets-b")]);
    map(&h, &["PROJ-2"]);
    child(&h, "PROJ-2", &[]);
    // Site B has different children for PROJ-1 and maps to p-widgets-b
    let mut b_map = jira_issue(BASE_B, "PROJ-1", "Site B map", "To Do", "new");
    b_map["fields"]["description"] = json!("h2. Children\n* PROJ-9\n");
    h.jira.put(SITE_B, b_map);
    h.jira.put_backlinks(SITE_B, "PROJ-1", Vec::new());
    let mut b_child = jira_issue(BASE_B, "PROJ-9", "Site B child", "To Do", "new");
    b_child["fields"]["description"] = json!("Part of PROJ-1");
    h.jira.put(SITE_B, b_child);

    let file = h.dir.path().join("inspan-config.json");
    std::fs::write(
        &file,
        json!({
            "maxTicketsTotal": 8,
            "flow": { "maxTickets": 2, "launch": "ask" },
            "trackers": {
                "jira": { "PROJ": { "project": "p-widgets-b", "site": SITE_B } },
                "sites": {
                    SITE: { "cli": "jira-a", "config": "~/.config/.jira/a.yml" },
                    SITE_B: { "cli": "jira-b", "config": "~/.config/.jira/b.yml" }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    h.app.wf.set_config_path(file);

    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let release = s.h.jira.hold_bind_after_next_view(SITE);
    let (resp, ()) =
        tokio::join!(s.post("/api/launch", json!({ "issues": ["PROJ-1"] }), Some(&csrf), Some(&s.base)), async {
            while !s.h.jira.bind_held() {
                tokio::task::yield_now().await;
            }
            s.h.app.wf.reload_config().await.unwrap();
            release.notify_waiters();
        });
    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().await.unwrap();
    let res = &body["results"][0];
    assert_eq!(res["ok"], true, "{res:#}");
    assert_eq!(res["projectId"], "p-widgets-b", "must re-resolve reloaded project too: {res:#}");
    assert_eq!(res["epicRun"]["preview"]["target"]["site"], SITE_B, "must re-preview site B: {res:#}");
    assert_eq!(keys(&res["epicRun"]["preview"]["start"]), ["PROJ-9"], "{res:#}");
    let launched = s.h.fake.launched();
    let launched_msg = launched[0]["message"].as_str().unwrap();
    assert!(launched_msg.contains(BASE_B), "watcher must target site B: {launched_msg}");
}

#[tokio::test]
async fn jira_map_backlink_timeout_preserves_parent_read_as_partial_offer() {
    let h = mapping(8, 2);
    put(&h, "PROJ-1", "Backlink-only map", false);
    h.app.wf.set_epic_preview_budget(std::time::Duration::from_millis(80));
    let release = h.jira.hold_bind_after_next_search(SITE);
    let out = h.exec("async () => wf.launchTicket({ issue: 'PROJ-1' })").await;
    release.notify_waiters();
    let res = result(&out);
    assert_eq!(res["ok"], true, "{res:#}");
    assert_eq!(res["epicRun"]["preview"]["verdict"], "partial", "{res:#}");
    assert_eq!(res["epicRun"]["preview"]["membershipConfirmed"], json!(false), "{res:#}");
    let launched = h.fake.launched();
    let brief = launched[0]["message"].as_str().unwrap();
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap();
    h.exec_as(res["thread"].as_str().unwrap(), join_call).await;
    let cards = h.app.wf.cards().unwrap();
    assert_eq!(cards.len(), 1, "timed-out backlink discovery must still offer a partial card with retry");
    assert_eq!(cards[0].options, vec!["split serially"]);
}

#[tokio::test]
async fn jira_map_child_timeout_retains_completed_children_and_card_uses_exact_project_id() {
    use inspan::fake::{Failure, Gate, Rule};
    // 1. S16: child-read timeout on the FIRST candidate retains later completed child PROJ-3 while naming PROJ-2
    let h = mapping(8, 2);
    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);
    child(&h, "PROJ-3", &[]);
    h.app.wf.set_epic_preview_budget(std::time::Duration::from_millis(80));
    let release = h.jira.hold_bind_after_key(SITE, "PROJ-2");
    let out = h.exec("async () => wf.launchTicket({ issue: 'PROJ-1' })").await;
    release.notify_waiters();
    let res = result(&out);
    assert_eq!(res["ok"], true, "{res:#}");
    let prev = &res["epicRun"]["preview"];
    assert_eq!(prev["children"], json!(1), "later completed child must be retained when first times out: {prev:#}");
    assert_eq!(prev["start"], json!([]), "PROJ-2's unread links could block PROJ-3: {prev:#}");
    assert_eq!(entry(prev, "wait", "PROJ-3")["on"], json!(["PROJ-2"]), "{prev:#}");
    assert_eq!(prev["membershipConfirmed"], json!(false), "{prev:#}");
    assert!(
        prev["missing"].as_array().is_some_and(|m| m.iter().any(|s| s.as_str().is_some_and(|t| t.contains("PROJ-2")))),
        "timed-out first candidate must be named in missing: {prev:#}"
    );

    // 2. S12 & S18: card's stored project ID never falls back to another project with that ID as its title on preview or start
    let h2 = mapping(8, 2);
    map(&h2, &["PROJ-2"]);
    child(&h2, "PROJ-2", &[]);
    let s = crate::board::start(h2).await;
    let csrf = s.csrf();
    let r = s.post("/api/launch", json!({ "issues": ["PROJ-1"] }), Some(&csrf), Some(&s.base)).await;
    let body: Value = r.json().await.unwrap();
    let watcher = body["results"][0]["thread"].as_str().unwrap().to_string();
    let brief = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap().to_string();
    s.h.exec_as(&watcher, &join_call).await;
    let card = s.h.app.wf.cards().unwrap().remove(0);
    assert_eq!(card.run.as_ref().unwrap().project.as_deref(), Some("p-widgets"));

    // Delete p-widgets and add an imposter project whose title is "p-widgets"
    let mut imposter = project("p-imposter", "/src/imposter");
    imposter["title"] = json!("p-widgets");
    s.h.fake.set_projects(vec![imposter]);

    let preview_card = s
        .post(
            "/api/flow/runs/preview",
            json!({
                "epic": "PROJ-1",
                "slots": 2,
                "card": card.id,
                "at": card.at,
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(preview_card.status(), 400);
    assert!(preview_card.text().await.unwrap().contains("no T3 project with id"));

    let preview_card_with_proj = s
        .post(
            "/api/flow/runs/preview",
            json!({
                "epic": "PROJ-1",
                "slots": 2,
                "project": "p-widgets",
                "card": card.id,
                "at": card.at,
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(preview_card_with_proj.status(), 400);

    let start = s
        .post(
            "/api/flow/runs",
            json!({
                "epic": "PROJ-1",
                "slots": 2,
                "membership": body["results"][0]["epicRun"]["preview"]["membership"],
                "card": card.id,
                "at": card.at,
            }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(start.status(), 400);
    assert!(start.text().await.unwrap().contains("no T3 project with id"));
    assert_eq!(s.h.app.wf.cards().unwrap().len(), 1, "card stays open when exact project id is gone");
    assert_eq!(s.h.fake.launched().len(), 1, "must not launch children into imposter project");

    // 3. S2 & S17: reload making routing ambiguous mid-preview clarifies without creating or dismissing any board card
    let h3 = mapping(8, 2);
    let mut wa = project("p-widgets-a", "/src/widgets-a");
    wa["title"] = json!("Widgets");
    let mut wb = project("p-widgets-b", "/src/widgets-b");
    wb["title"] = json!("Widgets");
    h3.fake.set_projects(vec![project("p-widgets", "/src/widgets"), wa, wb]);
    map(&h3, &["PROJ-2"]);
    child(&h3, "PROJ-2", &[]);
    let file = h3.dir.path().join("inspan-config.json");
    std::fs::write(
        &file,
        json!({
            "maxTicketsTotal": 8,
            "flow": { "maxTickets": 2, "launch": "ask" },
            "trackers": {
                "jira": { "PROJ": { "project": "Widgets", "site": SITE } },
                "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
            }
        })
        .to_string(),
    )
    .unwrap();
    h3.app.wf.set_config_path(file);
    let s3 = crate::board::start(h3).await;
    let csrf3 = s3.csrf();
    let release3 = s3.h.jira.hold_bind_after_next_view(SITE);
    let (resp3, ()) =
        tokio::join!(s3.post("/api/launch", json!({ "issues": ["PROJ-1"] }), Some(&csrf3), Some(&s3.base)), async {
            while !s3.h.jira.bind_held() {
                tokio::task::yield_now().await;
            }
            s3.h.app.wf.reload_config().await.unwrap();
            release3.notify_waiters();
        });
    assert_eq!(resp3.status(), 200);
    let body3: Value = resp3.json().await.unwrap();
    assert_eq!(body3["results"][0]["resolution"], "clarify", "{body3:#}");
    assert!(s3.h.app.wf.cards().unwrap().is_empty(), "clarified reload must leave no stray error card");

    // 4. S1: if a pinned T3 project disappears between find_project and t3_thread_launch, defer instead of launchFailed
    let h4 = mapping(8, 2);
    map(&h4, &["PROJ-2"]);
    child(&h4, "PROJ-2", &[]);
    let p4 = preview(&h4, MAP).await;
    let gate = Gate::new();
    h4.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    h4.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("project deleted")));
    let start_code = format!(
        "async () => wf.flow.start({{ epic: '{MAP}', membership: {}, project: 'p-widgets' }})",
        p4["membership"]
    );
    let (start4, ()) = tokio::join!(h4.exec(&start_code), async {
        gate.arrived().await;
        h4.fake.set_projects(Vec::new());
        gate.release();
    });
    let _ = result(&start4);
    let runs4 = runs(&h4);
    assert_eq!(runs4.len(), 1, "{runs4:#?}");
    assert!(
        runs4[0]["jira"][0].get("failed").is_none(),
        "vanished pinned project must defer retryably instead of persisting launchFailed: {runs4:#?}"
    );
    // Restoring p-widgets lets the next pick launch PROJ-2.
    h4.fake.clear_faults();
    h4.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    pick(&h4).await;
    assert_eq!(launched(&h4), ["PROJ-2"]);

    // 5. S1: if t3_project_list fails during the recheck after a refusal, defer retryably instead of launchFailed
    let h5 = mapping(8, 2);
    map(&h5, &["PROJ-2"]);
    child(&h5, "PROJ-2", &[]);
    let p5 = preview(&h5, MAP).await;
    let gate5 = Gate::new();
    h5.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate5));
    h5.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("project lookup failed")));
    let start5_code = format!(
        "async () => wf.flow.start({{ epic: '{MAP}', membership: {}, project: 'p-widgets' }})",
        p5["membership"]
    );
    let (start5, ()) = tokio::join!(h5.exec(&start5_code), async {
        gate5.arrived().await;
        h5.fake.fault(Rule::on("t3_project_list").call(1).fail(Failure::down("T3 unavailable")));
        gate5.release();
    });
    let _ = result(&start5);
    let runs5 = runs(&h5);
    assert_eq!(runs5.len(), 1, "{runs5:#?}");
    assert!(
        runs5[0]["jira"][0].get("failed").is_none(),
        "project-list failure during recheck must defer retryably: {runs5:#?}"
    );
    h5.fake.clear_faults();
    pick(&h5).await;
    assert_eq!(launched(&h5), ["PROJ-2"]);

    // 6. S22: previewing a missing/closed card returns 404
    let missing_card = s
        .post(
            "/api/flow/runs/preview",
            json!({ "epic": "PROJ-1", "slots": 2, "card": "c999" }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(missing_card.status(), 404);

    // 7. S21: capacity timeout after a full Jira read with 0 children keeps a plain Jira ticket plain
    let h6 = mapping(8, 2);
    map(&h6, &["PROJ-2"]);
    child(&h6, "PROJ-2", &[]);
    put(&h6, "PROJ-99", "Plain ticket with no children", false);
    h6.jira.put_backlinks(SITE, "PROJ-99", Vec::new());
    let p6 = preview(&h6, MAP).await;
    let gate6 = Gate::new();
    h6.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate6));
    let start6_code = format!(
        "async () => wf.flow.start({{ epic: '{MAP}', membership: {}, project: 'p-widgets' }})",
        p6["membership"]
    );
    let (_start6, plain_out) = tokio::join!(h6.exec(&start6_code), async {
        gate6.arrived().await;
        h6.app.wf.set_epic_preview_budget(std::time::Duration::from_millis(20));
        let (out, ()) = tokio::join!(h6.exec("async () => wf.launchTicket({ issue: 'PROJ-99' })"), async {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            gate6.release();
        });
        out
    });
    let plain_res = result(&plain_out);
    assert_eq!(plain_res["ok"], true, "{plain_res:#}");
    assert!(
        plain_res.get("epicRun").is_none(),
        "plain ticket must not become a watcher on capacity timeout: {plain_res:#}"
    );
}

#[tokio::test]
async fn jira_map_start_applies_routing_conflicts_and_transient_project_lookup_retries() {
    use inspan::fake::{Failure, Rule};

    // 1. High #2 & #3: without an explicit project and with serializeFileConflicts on,
    //    a higher-priority unmapped child touching the same file never steals the slot or blocks a mapped sibling.
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": { "maxTickets": 1, "launch": "ask", "serializeFileConflicts": true },
        "trackers": {
            "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
            "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    put(&h, MAP, "h2. Children\n* OTHER-2\n* PROJ-3\n", false);
    h.jira.put_backlinks(SITE, MAP, Vec::new());
    let mut unmapped = jira_issue(BASE, "OTHER-2", "Unmapped high", "To Do", "new");
    unmapped["fields"]["priority"] = json!({ "name": "High" });
    unmapped["fields"]["description"] = json!("Part of PROJ-1\nTouches: docs/notes.md");
    h.jira.put(SITE, unmapped);
    let mut mapped = jira_issue(BASE, "PROJ-3", "Mapped low", "To Do", "new");
    mapped["fields"]["priority"] = json!({ "name": "Low" });
    mapped["fields"]["description"] = json!("Part of PROJ-1\nTouches: docs/notes.md");
    h.jira.put(SITE, mapped);

    let p = preview(&h, MAP).await;
    assert_eq!(keys(&p["start"]), ["PROJ-3"], "{p:#}");
    let r = result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), ["PROJ-3"], "unmapped child must not steal slot or block mapped sibling: {r:#}");
    assert!(h.app.wf.cards().unwrap().is_empty(), "must not emit an error card for the unrouted child");

    // 2. High #4: transient t3_project_list failure inside launch_unlocked (before t3_thread_launch)
    //    defers retryably even when the subsequent project list succeeds.
    let h2 = mapping(8, 2);
    map(&h2, &["PROJ-2"]);
    child(&h2, "PROJ-2", &[]);
    let p2 = preview(&h2, MAP).await;
    // Call 1 is map_start's routing snapshot; call 2 is launch_unlocked's find_project_with.
    h2.fake.fault(Rule::on("t3_project_list").call(2).fail(Failure::down("T3 blip")));
    let _ = result(&start(&h2, MAP, &p2["membership"]).await);
    let runs2 = runs(&h2);
    assert!(
        runs2[0]["jira"][0].get("failed").is_none(),
        "transient find_project_with outage must not persist launchFailed: {runs2:#?}"
    );
    assert!(launched(&h2).is_empty());
    h2.fake.clear_faults();
    pick(&h2).await;
    assert_eq!(launched(&h2), ["PROJ-2"]);

    // 3. High #1: Jira context paths differing only in case do not inherit the map's T3 project.
    use inspan::jira::{Bound, Snapshot};
    const SITE_UPPER: &str = "jira.acme.example/Team";
    const SITE_LOWER: &str = "jira.acme.example/team";
    const BASE_UPPER: &str = "https://jira.acme.example/Team";
    const BASE_LOWER: &str = "https://jira.acme.example/team";
    let cfg3 = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": {
            "jira": { "PROJ": { "project": "p-upper", "site": SITE_UPPER } },
            "sites": {
                SITE_UPPER: { "cli": "jira-upper", "config": "~/.config/.jira/upper.yml" },
                SITE_LOWER: { "cli": "jira-lower", "config": "~/.config/.jira/lower.yml" }
            }
        }
    }))
    .unwrap();
    let h3 = H::build(Vec::new(), cfg3);
    h3.jira.set_bound(SITE_UPPER, Bound::To(Snapshot::new("upper", Some("upper-bot"))));
    h3.jira.set_bound(SITE_LOWER, Bound::To(Snapshot::new("lower", Some("lower-bot"))));
    h3.fake.set_projects(vec![project("p-upper", "/src/upper")]);
    let mut upper_map = jira_issue(BASE_UPPER, "PROJ-1", "Upper map", "To Do", "new");
    upper_map["fields"]["description"] = json!(format!("h2. Children\n* {BASE_LOWER}/browse/PROJ-2\n"));
    h3.jira.put(SITE_UPPER, upper_map);
    h3.jira.put_backlinks(SITE_UPPER, "PROJ-1", Vec::new());
    let mut lower_child = jira_issue(BASE_LOWER, "PROJ-2", "Lower child", "To Do", "new");
    lower_child["fields"]["description"] = json!(format!("Part of {BASE_UPPER}/browse/PROJ-1"));
    h3.jira.put(SITE_LOWER, lower_child);

    let p3 = result(
        &h3.exec(&format!("async () => wf.flow.preview({{ epic: '{BASE_UPPER}/browse/PROJ-1', project: 'p-upper' }})"))
            .await,
    );
    assert!(
        p3["start"].as_array().unwrap().is_empty(),
        "lower-case site child must not inherit upper-case site project: {p3:#}"
    );
    assert_eq!(p3["skipped"][0]["reason"], "unrouted", "{p3:#}");
}

pub(crate) fn entry<'a>(preview: &'a Value, list: &str, key: &str) -> &'a Value {
    preview[list].as_array().unwrap().iter().find(|e| e["key"] == key).unwrap_or_else(|| panic!("{key}: {preview:#}"))
}

pub(crate) async fn hand_off(h: &H, thread: &str) {
    h.wf(thread, "send", json!({ "kind": "handoff", "body": "merged" })).await;
}

#[tokio::test]
async fn a_blocker_frees_its_dependents_only_once_a_complete_read_says_done_and_its_ticket_closed() {
    let h = mapping(8, 3);
    let [a, b, _, d, e, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    join(&h, a).await;
    let tb = join(&h, b).await;

    put(&h, b, &child_text(&[]), true);
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "B is done in Jira while its ticket still delivers it");
    let p = preview(&h, MAP).await;
    assert_eq!(entry(&p, "wait", d)["why"], format!("Waits on {b} (done in Jira, its ticket still open)"));

    h.jira.answer(SITE, b, inspan::jira::Fetched::Status(403));
    hand_off(&h, &tb).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "a denied read of B frees nothing");

    let mut cut = issue(b, &child_text(&[]), "Done", "done");
    cut["fields"].as_object_mut().unwrap().remove("issuelinks");
    h.jira.put(SITE, cut);
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "a partial read of B frees nothing");

    put(&h, b, &child_text(&[]), true);
    assert!(h.app.wf.read_jira(b).await.unwrap().done());
    h.jira.set_down(SITE, true);
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "a stale read of B frees nothing");

    h.jira.set_down(SITE, false);
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, d, e], "a complete read of B, done, with its ticket closed frees D and E");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_map_whose_read_outlasts_twenty_seconds_still_advances_and_picks_never_wait_on_it() {
    let h = mapping(8, 3);
    let [a, b, _, d, e, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    join(&h, a).await;
    let tb = join(&h, b).await;
    finish(&h, &tb, b).await;

    let release = h.jira.hold_bind_after_next_view(SITE);
    let wf = h.app.wf.clone();
    let refresh = tokio::spawn(async move { wf.refresh_map_runs().await });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !h.jira.bind_held() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the refresh never read the map");
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(25)).await;
    tokio::time::resume();

    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a, b], "a pick plans from the last graph while the map's read is under way");
    release.notify_one();
    refresh.await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a, b, d, e], "the read that took over 20 seconds frees D and E");
}

#[tokio::test]
async fn a_projects_terminal_statuses_decide_delivery_and_a_dropped_blocker_holds_its_dependents() {
    let terminal = json!({ "delivered": ["Released"], "dropped": ["Won't Do"] });
    let h = mapped(8, 3, json!({ "project": "p-widgets", "site": SITE, "terminal": terminal }), true);
    let [a, b, c, d] = ["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5"];
    map(&h, &[a, b, c, d]);
    child(&h, a, &[]);
    child(&h, b, &[]);
    child(&h, c, &[a]);
    child(&h, d, &[b]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);
    let ta = join(&h, a).await;
    let tb = join(&h, b).await;

    put_status(&h, a, &child_text(&[]), "Done", "done");
    hand_off(&h, &ta).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "Done is not among the project's delivered statuses");
    assert_eq!(entry(&preview(&h, MAP).await, "wait", c)["why"], format!("Waits on {a}"));

    put_status(&h, a, &child_text(&[]), "Released", "done");
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, c]);

    put_status(&h, b, &child_text(&[]), "Won't Do", "done");
    hand_off(&h, &tb).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, c], "a dropped blocker frees nothing");
    let p = preview(&h, MAP).await;
    let held = entry(&p, "skipped", d);
    assert_eq!((&held["reason"], &held["on"]), (&json!("blockerDropped"), &json!([b])), "{p:#}");
    let dropped = entry(&p, "skipped", b);
    assert_eq!((&dropped["reason"], &dropped["why"]), (&json!("dropped"), &json!("Dropped in Jira (Won't Do)")));
    assert_eq!(runs(&h)[0]["state"], "active", "D has no outcome yet");

    let tc = join(&h, c).await;
    put_status(&h, c, &child_text(&[a]), "Released", "done");
    hand_off(&h, &tc).await;
    put_status(&h, d, &child_text(&[b]), "Won't Do", "done");
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done", "every child is delivered or dropped");
    assert_eq!(launched(&h), [a, b, c]);
}

async fn answer_reads(h: &H, issues: &std::collections::HashMap<&str, Value>) -> usize {
    answer_found(h, issues, None, &[], true).await
}

pub(crate) async fn answer_found(
    h: &H,
    issues: &std::collections::HashMap<&str, Value>,
    reads: Option<&[&str]>,
    found: &[&str],
    whole: bool,
) -> usize {
    let mut open = h.app.store.jira_requests().unwrap();
    open.retain(|r| r.id.starts_with("js-") || reads.is_none_or(|keys| keys.contains(&r.key.as_str())));
    for r in &open {
        assert_eq!(r.thread, "mcp:map", "a map run's reads ask the map's own ticket: {r:?}");
        let mut args = json!({ "request": r.id, "ref": r.url, "site": r.site });
        if r.id.starts_with("js-") {
            let hit = |i: &Value| {
                let f = &i["fields"];
                json!({ "id": i["id"], "key": i["key"], "self": i["self"], "fields": { "summary": f["summary"], "status": f["status"] } })
            };
            args["issues"] = found.iter().map(|k| hit(&issues[k])).collect();
            args["isLast"] = json!(whole);
        } else {
            args["issue"] = issues[r.key.as_str()].clone();
        }
        let out = h.wf("mcp:map", "jira.answer", args).await;
        assert_eq!(out["status"], "accepted", "{out}");
    }
    open.len()
}

#[tokio::test]
async fn a_cold_map_preview_can_reuse_fresh_answers_to_the_tickets_read_and_search_requests() {
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let url = format!("{BASE}/browse/{MAP}");
    let issues = std::collections::HashMap::from([
        (MAP, issue(MAP, "h2. Children\n* PROJ-2", "To Do", "new")),
        ("PROJ-2", issue("PROJ-2", &child_text(&[]), "To Do", "new")),
        ("PROJ-3", issue("PROJ-3", &child_text(&[]), "To Do", "new")),
    ]);
    h.fake.put(inspan::fake::thread("mcp:map", "running", "2026-12-01T00:00:00Z"));
    h.wf("mcp:map", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": url })).await;
    let call = format!("async () => wf.flow.preview({{ epic: {url:?} }})");
    let cold = h.exec_as("mcp:map", &call).await;
    assert!(err_text(&cold).contains("trackers.sites"), "{}", cold.text);
    assert!(h.app.store.jira_requests().unwrap().is_empty());
    let mut answers = 0;
    for _ in 0..3 {
        h.app.wf.jira_map_graph(&url, Some("mcp:map".into())).await.unwrap();
        answers += answer_found(&h, &issues, None, &["PROJ-3"], true).await;
    }
    assert_eq!(answers, 4);
    let p = result(&h.exec_as("mcp:map", &call).await);
    assert_eq!(p["target"]["url"], url);
    assert_eq!(p["membershipConfirmed"], true, "{p:#}");
    assert_eq!(keys(&p["start"]), ["PROJ-2", "PROJ-3"], "{p:#}");
    assert!(h.app.store.jira_requests().unwrap().is_empty());
    assert!(h.jira.calls().is_empty());
    assert!(runs(&h).is_empty());
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn a_map_run_on_a_connector_only_site_asks_the_maps_ticket_and_advances_on_its_answers() {
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    let mut issues = std::collections::HashMap::from([
        (MAP, issue(MAP, &format!("h2. Children\n* {a}\n* {b}\n"), "To Do", "new")),
        (a, issue(a, &child_text(&[]), "To Do", "new")),
        (b, issue(b, &child_text(&[a]), "To Do", "new")),
    ]);
    h.fake.put(inspan::fake::thread("mcp:map", "running", "2026-12-01T00:00:00Z"));
    h.wf("mcp:map", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP })).await;
    let binding = h.app.store.link_get("mcp:map").unwrap().unwrap().binding;
    let rejoined = inspan::jira_connector::Asker { thread: "mcp:map", binding: Some(binding + 1) };
    h.app.wf.jira_map_graph(MAP, Some(rejoined)).await.unwrap();
    assert!(h.app.store.jira_requests().unwrap().is_empty(), "a thread that rejoined as other work is never asked");
    for _ in 0..3 {
        h.app.wf.jira_map_graph(MAP, Some("mcp:map".into())).await.unwrap();
        answer_reads(&h, &issues).await;
    }
    let p = preview(&h, MAP).await;
    assert_eq!(keys(&p["start"]), [a], "{p:#}");
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a]);

    let ta = join(&h, a).await;
    issues.insert(a, issue(a, &child_text(&[]), "Done", "done"));
    hand_off(&h, &ta).await;
    h.clock.advance_minutes(6);
    pick(&h).await;
    assert_eq!(launched(&h), [a], "a requested read never counts as done");
    assert_eq!(answer_reads(&h, &issues).await, 4, "the refresh asked for the map, its search and each child");
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "the answered reads free B");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_blocker_a_child_gains_after_the_last_refresh_frees_it_only_once_its_ticket_closed() {
    let h = mapping(8, 2);
    let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, b, c]);
    for k in [a, b, c] {
        child(&h, k, &[]);
    }
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);
    let ta = join(&h, a).await;
    let tb = join(&h, b).await;
    put(&h, b, &child_text(&[]), true);
    pick(&h).await;

    child(&h, c, &[b]);
    finish(&h, &ta, a).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a, b], "C's live read names B, done in Jira with its ticket still open");

    hand_off(&h, &tb).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, b, c]);
}

#[tokio::test]
async fn a_run_is_done_only_from_a_read_that_began_after_its_last_ticket_closed() {
    let h = mapping(8, 2);
    let a = "PROJ-2";
    map(&h, &[a]);
    child(&h, a, &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;
    put(&h, a, &child_text(&[]), true);
    pick(&h).await;

    child(&h, a, &[]);
    hand_off(&h, &ta).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(runs(&h)[0]["state"], "active", "A was read as done while its ticket was open, then reopened");
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active", "the next read finds A open again");

    put(&h, a, &child_text(&[]), true);
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

#[tokio::test]
async fn a_ticket_another_process_closes_reaches_a_pick_through_the_next_refresh() {
    let h = mapping(8, 3);
    let [a, b, _, d, e, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    join(&h, a).await;
    let tb = join(&h, b).await;
    put(&h, b, &child_text(&[]), true);
    pick(&h).await;
    assert_eq!(launched(&h), [a, b]);

    let mut ln = h.app.store.link_get(&tb).unwrap().unwrap();
    ln.closed = true;
    h.app.store.link_save(&ln).unwrap();
    h.app.wf.refresh_map_runs().await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(launched(&h), [a, b, d, e], "the refresh saw B's ticket close and made a pick due");
}

#[tokio::test]
async fn a_connector_answer_to_a_request_from_before_a_childs_ticket_closed_never_finishes_its_run() {
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let a = "PROJ-2";
    let mut issues = std::collections::HashMap::from([
        (MAP, issue(MAP, &format!("h2. Children\n* {a}\n"), "To Do", "new")),
        (a, issue(a, &child_text(&[]), "To Do", "new")),
    ]);
    h.fake.put(inspan::fake::thread("mcp:map", "running", "2026-12-01T00:00:00Z"));
    h.wf("mcp:map", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP })).await;
    for _ in 0..3 {
        h.app.wf.jira_map_graph(MAP, Some("mcp:map".into())).await.unwrap();
        answer_reads(&h, &issues).await;
    }
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;

    issues.insert(a, issue(a, &child_text(&[]), "Done", "done"));
    h.clock.advance_minutes(5);
    pick(&h).await;
    let early = h.app.store.jira_requests().unwrap().into_iter().find(|r| r.key == a).expect("the refresh asked for A");
    hand_off(&h, &ta).await;
    pick(&h).await;
    let args = json!({ "request": early.id, "ref": early.url, "site": early.site, "issue": issues[a] });
    let late = h.wf("mcp:map", "jira.answer", args).await;
    assert_ne!(late["status"], "accepted", "A was read for a request made while its ticket was open: {late}");
    assert_eq!(runs(&h)[0]["state"], "active");

    answer_reads(&h, &issues).await;
    h.app.wf.refresh_map_runs().await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(runs(&h)[0]["state"], "done", "a read asked for after the ticket closed finishes the run");
}

#[tokio::test]
async fn a_refresh_after_a_partial_map_read_still_waits_for_a_child_whose_ticket_is_open() {
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    let mut issues = std::collections::HashMap::from([
        (MAP, issue(MAP, &format!("h2. Children\n* {a}\n"), "To Do", "new")),
        (a, issue(a, &child_text(&[]), "To Do", "new")),
        (b, issue(b, &child_text(&[]), "To Do", "new")),
    ]);
    h.fake.put(inspan::fake::thread("mcp:map", "running", "2026-12-01T00:00:00Z"));
    h.wf("mcp:map", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP })).await;
    for _ in 0..3 {
        h.app.wf.jira_map_graph(MAP, Some("mcp:map".into())).await.unwrap();
        answer_found(&h, &issues, None, &[b], true).await;
    }
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);
    let ta = join(&h, a).await;
    let tb = join(&h, b).await;

    h.clock.advance_minutes(6);
    pick(&h).await;
    answer_found(&h, &issues, Some(&[MAP, a]), &[], false).await;
    pick(&h).await;
    issues.insert(a, issue(a, &child_text(&[]), "Done", "done"));
    hand_off(&h, &ta).await;
    pick(&h).await;

    h.clock.advance_minutes(3);
    issues.insert(b, issue(b, &child_text(&[]), "Done", "done"));
    answer_found(&h, &issues, None, &[], false).await;
    hand_off(&h, &tb).await;

    h.clock.advance_minutes(3);
    pick(&h).await;
    answer_found(&h, &issues, Some(&[MAP]), &[b], true).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active", "B was read while its ticket was open, so its read is asked again");
    answer_found(&h, &issues, None, &[b], true).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

async fn run_action(h: &H, action: &str, id: &str) -> Value {
    result(&h.exec(&format!("async () => wf.flow.{action}({{ run: {id:?} }})")).await)
}

async fn open_ticket(h: &H, thread: &str, key: &str) {
    h.fake.put(inspan::fake::thread(thread, "running", "2026-12-01T00:00:00Z"));
    h.wf(thread, "join", json!({ "parent": BOARD, "label": key, "role": "ticket", "issue": key })).await;
}

async fn connector_map(h: &H, issues: &std::collections::HashMap<&str, Value>) {
    open_ticket(h, "mcp:map", MAP).await;
    for _ in 0..3 {
        h.app.wf.jira_map_graph(MAP, Some("mcp:map".into())).await.unwrap();
        answer_reads(h, issues).await;
    }
}

#[tokio::test]
async fn a_resumed_run_asks_again_for_a_child_worked_by_hand_while_it_was_paused() {
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let a = "PROJ-2";
    let mut issues = std::collections::HashMap::from([
        (MAP, issue(MAP, &format!("h2. Children\n* {a}\n"), "To Do", "new")),
        (a, issue(a, &child_text(&[]), "To Do", "new")),
    ]);
    connector_map(&h, &issues).await;
    let p = preview(&h, MAP).await;
    let id = result(&start(&h, MAP, &p["membership"]).await)["run"]["id"].as_str().unwrap().to_string();
    let ta = join(&h, a).await;
    hand_off(&h, &ta).await;
    h.clock.advance_minutes(6);
    pick(&h).await;
    answer_reads(&h, &issues).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active", "A's ticket closed with A still to do");

    run_action(&h, "pause", &id).await;
    open_ticket(&h, "mcp:a", a).await;
    issues.insert(a, issue(a, &child_text(&[]), "Done", "done"));
    h.clock.advance_minutes(6);
    for _ in 0..3 {
        h.app.wf.jira_map_graph(MAP, Some("mcp:map".into())).await.unwrap();
        answer_reads(&h, &issues).await;
    }
    hand_off(&h, "mcp:a").await;
    run_action(&h, "resume", &id).await;
    assert_eq!(runs(&h)[0]["state"], "active", "A was read while its hand-made ticket was open");
    answer_reads(&h, &issues).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

#[tokio::test]
async fn a_child_approved_with_an_open_ticket_after_a_run_closed_is_asked_again_once_it_closes() {
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    let mut issues = std::collections::HashMap::from([
        (MAP, issue(MAP, &format!("h2. Children\n* {a}\n"), "To Do", "new")),
        (a, issue(a, &child_text(&[]), "To Do", "new")),
        (b, issue(b, &child_text(&[]), "To Do", "new")),
    ]);
    connector_map(&h, &issues).await;
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;
    hand_off(&h, &ta).await;
    h.clock.advance_minutes(6);
    pick(&h).await;
    answer_reads(&h, &issues).await;
    pick(&h).await;

    issues.insert(MAP, issue(MAP, &format!("h2. Children\n* {a}\n* {b}\n"), "To Do", "new"));
    issues.insert(a, issue(a, &child_text(&[]), "Done", "done"));
    issues.insert(b, issue(b, &child_text(&[]), "Done", "done"));
    open_ticket(&h, "mcp:b", b).await;
    h.clock.advance_minutes(6);
    pick(&h).await;
    answer_reads(&h, &issues).await;
    pick(&h).await;
    answer_reads(&h, &issues).await;
    pick(&h).await;
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    hand_off(&h, "mcp:b").await;
    assert_eq!(runs(&h)[0]["state"], "active", "B was approved and read while its ticket was open");
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active", "B's read is asked again now that its ticket closed");
    answer_reads(&h, &issues).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

#[tokio::test]
async fn a_run_resumed_while_an_earlier_refresh_still_reads_its_map_reads_it_again_at_once() {
    let h = mapping(8, 3);
    let [a, b, _, d, e, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    let id = result(&start(&h, MAP, &p["membership"]).await)["run"]["id"].as_str().unwrap().to_string();
    join(&h, a).await;
    let tb = join(&h, b).await;
    finish(&h, &tb, b).await;

    let release = h.jira.hold_bind_after_next_view(SITE);
    let wf = h.app.wf.clone();
    let refresh = tokio::spawn(async move { wf.refresh_map_runs().await });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !h.jira.bind_held() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the refresh never read the map");
    run_action(&h, "pause", &id).await;
    run_action(&h, "resume", &id).await;
    assert_eq!(launched(&h), [a, b, d, e], "the resume read the map while the earlier read was held");
    let before = h.jira.calls().len();
    h.app.wf.refresh_map_runs().await;
    assert!(h.jira.calls().len() > before, "the read held from before the pause holds off no later refresh");
    release.notify_one();
    refresh.await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a, b, d, e]);
}

#[tokio::test]
async fn a_run_whose_map_shares_a_child_with_another_run_finishes_once_its_own_children_do() {
    let h = mapping(8, 3);
    let [a, b, c, ..] = eight(&h);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);

    let [other, y] = ["PROJ-20", "PROJ-21"];
    put(&h, c, &format!("Part of {other}"), false);
    put(&h, y, &format!("Part of {other}"), false);
    put(&h, other, &format!("h2. Children\n* {y}\n* {c}\n"), false);
    h.jira.put_backlinks(SITE, other, Vec::new());
    let p = preview(&h, other).await;
    result(&start(&h, other, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b, y]);
    let ty = join(&h, y).await;
    put(&h, y, &format!("Part of {other}"), true);
    hand_off(&h, &ty).await;
    pick(&h).await;
    let states: Vec<Value> = runs(&h).iter().map(|r| r["state"].clone()).collect();
    assert_eq!(states, ["active", "done"], "{c} belongs to the first run, so the second finishes with {y}");
}

#[tokio::test]
async fn a_child_another_process_approves_while_its_ticket_is_open_never_finishes_the_run_from_an_earlier_read() {
    let h = mapping(8, 2);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    map(&h, &[a]);
    child(&h, a, &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;

    map(&h, &[a, b]);
    put(&h, b, &child_text(&[]), true);
    open_ticket(&h, "mcp:b", b).await;
    put(&h, a, &child_text(&[]), true);
    hand_off(&h, &ta).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active", "B is on the map but not approved");

    let p = preview(&h, MAP).await;
    let (seq, data) = h.app.store.flow_runs().unwrap().remove(0);
    let mut run: Value = serde_json::from_str(&data).unwrap();
    let mut added = run["jira"][0].clone();
    added["key"] = json!(b);
    added["url"] = json!(added["url"].as_str().unwrap().replace(a, b));
    added.as_object_mut().unwrap().retain(|k, _| ["site", "key", "url"].contains(&k.as_str()));
    run["jira"].as_array_mut().unwrap().push(added);
    run["membership"] = p["membership"].clone();
    h.app.store.flow_run_update(seq, &run.to_string()).unwrap();
    hand_off(&h, "mcp:b").await;
    assert_eq!(runs(&h)[0]["state"], "active", "the kept read found B's ticket open");
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

#[tokio::test]
async fn a_blocker_whose_ticket_opens_while_its_dependent_launches_holds_the_dependent() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 2);
    let [b, c] = ["PROJ-2", "PROJ-3"];
    map(&h, &[b, c]);
    child(&h, b, &[]);
    child(&h, c, &[b]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [b]);
    let tb = join(&h, b).await;
    finish(&h, &tb, b).await;
    h.app.wf.refresh_map_runs().await;

    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_project_list").call(2).gate(&gate));
    let (r, ()) = tokio::join!(h.exec("async () => wf.flow.next()"), async {
        gate.arrived().await;
        open_ticket(&h, "mcp:again", b).await;
        gate.release();
    });
    let r = result(&r);
    assert_eq!(launched(&h), [b], "B's ticket opened before C's reservation: {r:#}");
    hand_off(&h, "mcp:again").await;
    pick(&h).await;
    assert_eq!(launched(&h), [b, c]);
}

#[tokio::test]
async fn a_restart_at_every_point_of_a_map_launch_ends_with_one_launch_per_child() {
    use inspan::fake::{Failure, Rule};

    // 1. Crash right after intent was saved on FlowRun, before any Pending row exists.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        let r = result(&start(&h, MAP, &p["membership"]).await);
        assert_eq!(launched(&h), [a]);
        // Simulate crash before Pending/T3 on a fresh child B added to the map.
        let b = "PROJ-3";
        map(&h, &[a, b]);
        child(&h, b, &[]);
        let p2 = preview(&h, MAP).await;
        // Inject intent for B before Pending exists, without running launch.
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        let ta = join(&h, a).await;
        finish(&h, &ta, a).await;
        run["membership"] = p2["membership"].clone();
        run["jira"].as_array_mut().unwrap().push(json!({
            "site": SITE,
            "key": b,
            "url": format!("https://{SITE}/browse/{b}"),
            "intent": {
                "launchId": "lid-before-pending",
                "clientRequestId": "inspan-board-before-pending",
                "at": "2026-12-01T00:00:00Z",
                "dispatched": false,
            }
        }));
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();

        h.reopen();
        h.app.wf.refresh_map_runs().await;
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(
            launched(&h).iter().filter(|k| **k == b).count(),
            1,
            "intent with no Pending or T3 thread clears and launches B once: {:?}",
            launched(&h)
        );
        let run = &runs(&h)[0];
        let mb = run["jira"].as_array().unwrap().iter().find(|m| m["key"] == b).unwrap();
        assert_eq!(mb["launched"], true, "{run:#}");
        assert!(mb.get("intent").is_none(), "{run:#}");
        let _ = r;
    }

    // 2. Crash after Pending(Preparing) was written, before T3 was called.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        let id = result(&start(&h, MAP, &p["membership"]).await)["run"]["id"].as_str().unwrap().to_string();
        run_action(&h, "pause", &id).await;
        let ta = join(&h, a).await;
        finish(&h, &ta, a).await;
        let b = "PROJ-3";
        map(&h, &[a, b]);
        child(&h, b, &[]);
        let p2 = preview(&h, MAP).await;
        result(&start(&h, MAP, &p2["membership"]).await);
        // Simulate Pending(Preparing) + intent on B, then resume + reopen before dispatch.
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        run["state"] = json!("active");
        let mb = run["jira"].as_array_mut().unwrap().iter_mut().find(|m| m["key"] == b).unwrap();
        mb["intent"] = json!({
            "launchId": "lid-preparing",
            "clientRequestId": "inspan-board-preparing",
            "at": "2026-12-01T00:00:00Z",
            "dispatched": false,
        });
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();
        h.app
            .store
            .pending_put(&inspan::store::Pending {
                parent: BOARD.into(),
                label: b.into(),
                role: "ticket".into(),
                params: inspan::config::LinkParams { down: 15, miss: 2, stall: 60 },
                at: "2026-12-01T00:00:00Z".into(),
                reported: false,
                thread: None,
                link: None,
                project: Some("p-widgets".into()),
                identity: inspan::store::Identity {
                    issue: Some(format!("{SITE}/{b}")),
                    parent_issue: Some(format!("{SITE}/{MAP}")),
                    part: None,
                    issue_node: None,
                },
                brief: None,
                nudged: None,
                unlinked: false,
                launch: inspan::store::PendingLaunch {
                    stage: Some(inspan::store::LaunchStage::Preparing),
                    client_request_id: Some("inspan-board-preparing".into()),
                    ..Default::default()
                },
                launch_id: Some("lid-preparing".into()),
                profile: None,
            })
            .unwrap();

        h.reopen();
        h.app.wf.refresh_map_runs().await;
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(launched(&h).iter().filter(|k| **k == b).count(), 1, "{:?}", launched(&h));
    }

    // 3. Crash after T3 created thread (lost reply / Pending still Dispatching) AND FlowRun still holds intent.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        assert_eq!(launched(&h), [a]);
        // Simulate crash before dispatch_map saved launched=true: restore intent & launched=false on FlowRun.
        let pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma["intent"] = json!({
            "launchId": pending.launch_id.clone().unwrap(),
            "clientRequestId": pending.launch.client_request_id.clone().unwrap(),
            "at": "2026-12-01T00:00:00Z",
        });
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(launched(&h), [a], "resending the same clientRequestId must not launch A twice");
        let run = &runs(&h)[0];
        assert_eq!(run["jira"][0]["launched"], true, "{run:#}");
        assert!(run["jira"][0].get("intent").is_none(), "{run:#}");
        assert!(run["jira"][0]["thread"].as_str().is_some(), "{run:#}");

        // Even if that thread joins and closes undone, A stays stalled and never launches again.
        let ta = join(&h, a).await;
        hand_off(&h, &ta).await;
        pick(&h).await;
        assert_eq!(launched(&h), [a], "closing undone must not relaunch A");
    }

    // 4. Crash after bind_launched (Pending AwaitingJoin exists), before FlowRun saved launched=true.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": pending.launch_id.clone().unwrap(),
            "clientRequestId": pending.launch.client_request_id.clone().unwrap(),
            "at": "2026-12-01T00:00:00Z",
        });
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(launched(&h), [a]);
        let run = &runs(&h)[0];
        assert_eq!(run["jira"][0]["launched"], true, "{run:#}");
        assert_eq!(run["jira"][0]["thread"], json!(pending.thread.unwrap()), "{run:#}");
    }

    // 5. Crash after thread ALREADY joined and closed undone before FlowRun saved launched=true.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let ta = join(&h, a).await;
        let ln = h.app.store.link_get(&ta).unwrap().unwrap();
        let lid = ln.launch_id.clone().unwrap();
        hand_off(&h, &ta).await;
        // Roll FlowRun back to pre-save intent state.
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": lid,
            "clientRequestId": "inspan-board-closed-link",
            "at": "2026-12-01T00:00:00Z",
        });
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        pick(&h).await;
        assert_eq!(launched(&h), [a], "closed link matching launchId must prevent duplicate launch");
        let run = &runs(&h)[0];
        assert_eq!(run["jira"][0]["launched"], true, "{run:#}");
        assert_eq!(run["jira"][0]["thread"], json!(ta), "{run:#}");
    }

    // 6. Crash after T3 created thread, Pending & Link absent, AND launch_status unsupported -> scans T3 threads.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        let lid = pending.launch_id.clone().unwrap();
        let expected_thread = pending.thread.clone().unwrap();
        // Remove Pending row and disable launch_status so recovery must scan T3's thread list & opening message.
        h.app.store.pending_remove(BOARD, &pending.label).unwrap();
        h.fake.set_launch_status_unsupported(true);
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": lid,
            "clientRequestId": "inspan-board-lost-pending",
            "at": "2026-12-01T00:00:00Z",
        });
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        pick(&h).await;
        assert_eq!(launched(&h), [a], "thread scan matching launchId must prevent duplicate launch");
        let run = &runs(&h)[0];
        assert_eq!(run["jira"][0]["launched"], true, "{run:#}");
        assert_eq!(run["jira"][0]["thread"], json!(expected_thread), "{run:#}");
        // S11: restored board pending row lets the recovered worker thread complete its wf.join with launchId.
        h.app
            .wf
            .dispatch(
                "join",
                Some(&expected_thread),
                json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a, "launchId": lid }),
            )
            .await
            .expect("recovered orphan thread must be able to join");
        let joined = h.app.store.link_get(&expected_thread).unwrap().expect("link bound");
        assert_eq!(joined.parent, BOARD);
        assert!(!joined.closed);
    }

    // 7. T3 unavailable during recovery holds the intent without launching a duplicate, then recovers once T3 is back.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        let lid = pending.launch_id.clone().unwrap();
        let req = pending.launch.client_request_id.clone().unwrap();
        h.app.store.pending_remove(BOARD, &pending.label).unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": lid,
            "clientRequestId": req,
            "at": "2026-12-01T00:00:00Z",
        });
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();

        h.fake.fault(Rule::on("t3_thread_launch_status").fail(Failure::down("t3 restarting")));
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(launched(&h), [a], "unreachable T3 must hold intent, not relaunch");
        assert!(runs(&h)[0]["jira"][0].get("intent").is_some());

        h.fake.clear_faults();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(launched(&h), [a], "once T3 answers, intent matches the existing thread");
        assert_eq!(runs(&h)[0]["jira"][0]["launched"], true);
        assert!(runs(&h)[0]["jira"][0].get("intent").is_none());
    }
}

#[tokio::test]
async fn a_map_run_takes_in_manual_jira_completions_and_external_tickets() {
    let mut h = mapping(8, 1);
    let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, b, c]);
    child(&h, a, &[]);
    child(&h, b, &[a]);
    child(&h, c, &[b]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a]);

    // Someone launches B as a ticket outside the run while A is still running!
    open_ticket(&h, "mcp:ext-b", b).await;
    let run = &runs(&h)[0];
    let mb = run["jira"].as_array().unwrap().iter().find(|m| m["key"] == b).unwrap();
    assert_eq!(mb["launched"], true, "run must adopt external ticket for B: {run:#}");
    assert_eq!(mb["thread"], "mcp:ext-b", "{run:#}");

    // Someone finishes A in Jira by hand and closes A's ticket, and external ticket for B closes undone.
    let ta = join(&h, a).await;
    finish(&h, &ta, a).await;
    hand_off(&h, "mcp:ext-b").await;
    h.reopen();
    pick(&h).await;
    assert_eq!(launched(&h), [a], "adopted external ticket closing undone makes B stalled, not relaunched");
    let shown = listed(&h).await;
    assert_eq!(child_of(&shown, b)["status"], "stalled", "{shown:#}");

    // Someone finishes B in Jira by hand -> frees C!
    put(&h, b, &child_text(&[a]), true);
    pick(&h).await;
    assert_eq!(launched(&h), [a, c], "manual Jira completion of B frees dependent C");

    // Someone finishes C in Jira by hand after its ticket closes -> run finishes!
    let tc = join(&h, c).await;
    finish(&h, &tc, c).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

#[tokio::test]
async fn a_person_can_retry_or_drop_a_failed_or_stalled_map_child_via_wf_and_board_api() {
    use inspan::fake::{Failure, Rule};

    let h = mapping(8, 2);
    let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, b, c]);
    child(&h, a, &[]);
    child(&h, b, &[]);
    child(&h, c, &[b]);
    // Fail A's initial launch permanently (refused by T3).
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("model unavailable")));
    let p = preview(&h, MAP).await;
    let r = result(&start(&h, MAP, &p["membership"]).await);
    let id = r["run"]["id"].as_str().unwrap().to_string();
    assert_eq!(launched(&h), [b], "A failed to launch, B launched");

    // Refusals: cannot retry/drop running B or unstarted C.
    let err_running = h.exec(&format!("async () => wf.flow.retry({{ run: {id:?}, child: {b:?} }})")).await;
    assert!(err_text(&err_running).contains("open ticket or launch"), "{}", err_running.text);
    let err_unstarted = h.exec(&format!("async () => wf.flow.drop({{ run: {id:?}, child: {c:?} }})")).await;
    assert!(err_text(&err_unstarted).contains("neither failed to launch nor stalled"), "{}", err_unstarted.text);

    // Retry failed A through wf.flow.retry -> launches A immediately!
    let retried = result(&h.exec(&format!("async () => wf.flow.retry({{ run: {id:?}, child: {a:?} }})")).await);
    assert_eq!(retried["child"], a);
    assert_eq!(launched(&h), [b, a], "retrying failed A launches it: {retried:#}");

    // Stall B by closing its ticket undone -> retry via board HTTP API POST /api/flow/runs/{id}/retry!
    let tb = join(&h, b).await;
    hand_off(&h, &tb).await;
    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let retry_http =
        s.post(&format!("/api/flow/runs/{id}/retry"), json!({ "child": b }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(retry_http.status(), 200);
    assert_eq!(launched(&s.h), [b, a, b], "HTTP retry relaunched stalled B");

    // Stall B again, then DROP B via wf.flow.drop -> holds C as blockerDropped!
    let tb2 = join(&s.h, b).await;
    hand_off(&s.h, &tb2).await;
    let ta = join(&s.h, a).await;
    finish(&s.h, &ta, a).await;
    pick(&s.h).await;
    let dropped = result(&s.h.exec(&format!("async () => wf.flow.drop({{ run: {id:?}, child: {b:?} }})")).await);
    assert_eq!(dropped["child"], b);
    let shown = listed(&s.h).await;
    assert_eq!(child_of(&shown, b)["reason"], "dropped", "{shown:#}");
    assert_eq!(child_of(&shown, c)["reason"], "blockerDropped", "dropping B holds dependent C: {shown:#}");
    assert_eq!(runs(&s.h)[0]["state"], "active", "C is still open, so run stays active");

    // Retrying a previously dropped child clears dropped and relaunches it!
    let retried_dropped =
        result(&s.h.exec(&format!("async () => wf.flow.retry({{ run: {id:?}, child: {b:?} }})")).await);
    assert_eq!(launched(&s.h), [b, a, b, b], "retrying dropped B launches it: {retried_dropped:#}");
    let tb3 = join(&s.h, b).await;
    hand_off(&s.h, &tb3).await;
    pick(&s.h).await;

    // Now drop B via HTTP API and mark C dropped in Jira -> run finishes!
    let drop_http =
        s.post(&format!("/api/flow/runs/{id}/drop"), json!({ "child": b }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(drop_http.status(), 200);
    put(&s.h, c, &child_text(&[]), true);
    pick(&s.h).await;
    assert_eq!(runs(&s.h)[0]["state"], "done", "dropping B and finishing C finishes the run");

    // Refusal on finished run.
    let after_done =
        s.post(&format!("/api/flow/runs/{id}/retry"), json!({ "child": b }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(after_done.status(), 400);
}

#[tokio::test]
async fn persisted_map_refresh_lets_an_active_run_advance_immediately_after_restart() {
    let mut h = mapping(8, 2);
    let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, b, c]);
    child(&h, a, &[]);
    child(&h, b, &[]);
    child(&h, c, &[b]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, b]);
    let ta = join(&h, a).await;
    let tb = join(&h, b).await;
    finish(&h, &tb, b).await;
    // Refresh persists the graph showing B delivered (and A still running).
    h.app.wf.refresh_map_runs().await;

    // Restart BEFORE any pick runs!
    h.reopen();
    // 1. wf.flow.runs() immediately sees the persisted graph (C is ready/start, NOT unread).
    let shown = listed(&h).await;
    assert_ne!(child_of(&shown, c)["reason"], "unread", "active run should keep its persisted graph: {shown:#}");
    // 2. flow_next() immediately launches C from the persisted graph WITHOUT waiting for a new refresh!
    h.app.wf.flow_next().await.unwrap();
    assert_eq!(launched(&h), [a, b, c], "active run must advance from persisted refresh right after restart");

    // 3. Stale persisted graph (> 30 min old) waits for a fresh refresh after restart.
    let tc = join(&h, c).await;
    finish(&h, &ta, a).await;
    finish(&h, &tc, c).await;
    h.app.wf.refresh_map_runs().await;
    h.clock.advance_minutes(31);
    h.reopen();
    h.app.wf.flow_next().await.unwrap();
    assert_eq!(runs(&h)[0]["state"], "active", "a persisted graph over 30 min old must wait for a fresh refresh");

    // 4. Failed refresh clears the persisted graph so restart does not resurrect it.
    h.app.wf.refresh_map_runs().await;
    assert_eq!(runs(&h)[0]["state"], "active");
    // Start a fresh run with one child to test failed refresh clearing persisted graph.
    let map2 = "PROJ-50";
    let x = "PROJ-51";
    put(&h, map2, &format!("h2. Children\n* {x}\n"), false);
    put(&h, x, &format!("Part of {map2}"), false);
    h.jira.put_backlinks(SITE, map2, Vec::new());
    let p2 = preview(&h, map2).await;
    result(&start(&h, map2, &p2["membership"]).await);
    let tx = join(&h, x).await;
    put(&h, x, &format!("Part of {map2}"), true);
    hand_off(&h, &tx).await;
    h.jira.answer(SITE, map2, inspan::jira::Fetched::Status(500));
    h.app.wf.refresh_map_runs().await;
    h.reopen();
    h.app.wf.flow_next().await.unwrap();
    let run2 = runs(&h).into_iter().find(|r| r["target"]["key"] == map2).unwrap();
    assert_eq!(run2["state"], "active", "a failed refresh must drop the persisted graph too: {run2:#}");
}

#[tokio::test]
async fn a_stale_read_of_the_map_plans_nothing_even_across_a_restart_until_a_fresh_read() {
    let mut h = mapping(8, 2);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    map(&h, &[a, b]);
    child(&h, a, &[]);
    child(&h, b, &[a]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a], "B waits on A in the last usable graph");

    finish(&h, &ta, a).await;
    h.jira.answer(SITE, MAP, inspan::jira::Fetched::Status(500));
    pick(&h).await;
    assert_eq!(launched(&h), [a], "a stale read of the map plans nothing from its old membership and edges");
    let seq = h.app.store.flow_runs().unwrap()[0].0;
    let saved: Value = serde_json::from_str(&h.app.store.map_refresh_get(seq).unwrap().unwrap()).unwrap();
    assert!(saved["graph"].is_null(), "the stale read leaves no graph saved: {saved:#}");
    let shown = listed(&h).await;
    let ready = child_of(&shown, b);
    assert_eq!(ready["status"], "ready", "the board promises no launch from a stale read of the map: {shown:#}");
    assert!(ready["why"].as_str().unwrap().contains("fresh read"), "{shown:#}");
    h.reopen();
    h.app.wf.flow_next().await.unwrap();
    assert_eq!(launched(&h), [a], "a restart brings back no graph from the stale read");

    map(&h, &[a, b]);
    h.app.wf.refresh_map_runs().await;
    let saved = h
        .app
        .store
        .map_refresh_edit_checked(seq, |_, existing| {
            let mut v: Value = serde_json::from_str(existing.expect("a saved refresh"))?;
            assert_eq!(v["graph"]["graph"]["read"]["verdict"], "complete", "a fresh read saves its graph: {v:#}");
            v["graph"]["graph"]["verdict"] = json!("stale");
            v["graph"]["graph"]["read"]["verdict"] = json!("stale");
            Ok(Some(Some(v.to_string())))
        })
        .unwrap();
    assert!(saved);
    h.reopen();
    let r = h.app.wf.flow_next().await.unwrap();
    assert_eq!(r["picked"], json!([]), "a graph saved from a stale read of the map plans nothing after a restart");
    assert_eq!(launched(&h), [a]);

    let outside = "PROJ-60";
    put(&h, outside, "Elsewhere", false);
    child(&h, b, &[a, outside]);
    h.app.wf.refresh_map_runs().await;
    let r = h.app.wf.flow_next().await.unwrap();
    assert_eq!(r["picked"], json!([]), "a fresh read holds B on the outside blocker it gained");
    assert_eq!(launched(&h), [a]);
    child(&h, b, &[a]);
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "a fresh read plans again from the map's current membership and edges");
}

#[tokio::test]
async fn a_map_graph_saved_before_cloud_ids_were_checked_waits_for_a_fresh_read_after_restart() {
    let mut h = mapping(8, 2);
    let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, b, c]);
    child(&h, a, &[]);
    child(&h, b, &[]);
    child(&h, c, &[b]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    join(&h, a).await;
    let tb = join(&h, b).await;
    finish(&h, &tb, b).await;
    h.app.wf.refresh_map_runs().await;
    let mut row: serde_json::Value = serde_json::from_str(&h.app.store.map_refresh_get(1).unwrap().unwrap()).unwrap();
    assert_eq!(row["graph"]["cloudChecked"], true, "{row:#}");
    row["graph"].as_object_mut().unwrap().remove("cloudChecked");
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute("UPDATE map_refresh SET data = ?1 WHERE run_seq = 1", [row.to_string()]).unwrap();

    h.reopen();
    h.app.wf.flow_next().await.unwrap();
    assert_eq!(launched(&h), [a, b], "a graph saved by an older build drives nothing after a restart");
    h.app.wf.refresh_map_runs().await;
    h.app.wf.flow_next().await.unwrap();
    assert_eq!(launched(&h), [a, b, c], "a fresh read lets the run advance");
}

#[tokio::test]
async fn pause_resume_and_cancel_each_hold_across_a_restart() {
    // 1. Pause across restart launches nothing; resume rechecks readiness!
    {
        let mut h = mapping(8, 2);
        let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
        map(&h, &[a, b, c]);
        child(&h, a, &[]);
        child(&h, b, &[a]);
        child(&h, c, &[b]);
        let p = preview(&h, MAP).await;
        let id = result(&start(&h, MAP, &p["membership"]).await)["run"]["id"].as_str().unwrap().to_string();
        let ta = join(&h, a).await;
        run_action(&h, "pause", &id).await;

        finish(&h, &ta, a).await;
        h.reopen();
        pick(&h).await;
        assert_eq!(launched(&h), [a], "paused run must launch nothing across a restart");

        // Reopen A in Jira before resuming -> resume rechecks readiness and does NOT launch B!
        child(&h, a, &[]);
        run_action(&h, "resume", &id).await;
        assert_eq!(launched(&h), [a], "resume must recheck Jira readiness instead of using stale state");

        // Now deliver A in Jira and pause + restart + resume -> B launches!
        run_action(&h, "pause", &id).await;
        put(&h, a, &child_text(&[]), true);
        h.reopen();
        run_action(&h, "resume", &id).await;
        assert_eq!(launched(&h), [a, b], "resume after restart must recheck readiness and launch freed B");
    }

    // 2. Cancel across restart leaves open tickets alone and stops all later launches!
    {
        let mut h = mapping(8, 2);
        let [a, b] = ["PROJ-2", "PROJ-3"];
        map(&h, &[a, b]);
        child(&h, a, &[]);
        child(&h, b, &[a]);
        let p = preview(&h, MAP).await;
        let id = result(&start(&h, MAP, &p["membership"]).await)["run"]["id"].as_str().unwrap().to_string();
        let ta = join(&h, a).await;
        run_action(&h, "cancel", &id).await;

        h.reopen();
        let ln = h.app.store.link_get(&ta).unwrap().unwrap();
        assert!(!ln.closed, "cancel across restart must leave open ticket A alone");
        finish(&h, &ta, a).await;
        pick(&h).await;
        assert_eq!(launched(&h), [a], "cancelled run must launch nothing after restart");
        assert_eq!(runs(&h)[0]["state"], "cancelled");
    }
}

#[tokio::test]
async fn a_pause_and_resume_from_another_process_between_watcher_passes_resets_the_services_map_refresh() {
    let h = mapping(8, 2);
    let a = "PROJ-2";
    map(&h, &[a]);
    child(&h, a, &[]);
    let p = preview(&h, MAP).await;
    let id = result(&start(&h, MAP, &p["membership"]).await)["run"]["id"].as_str().unwrap().to_string();
    let ta = join(&h, a).await;
    put(&h, a, &child_text(&[]), true);
    hand_off(&h, &ta).await;

    // Start an in-flight refresh in the service while A is Done, held mid-read!
    let release = h.jira.hold_bind_after_next_view(SITE);
    let wf = h.app.wf.clone();
    let refresh = tokio::spawn(async move { wf.refresh_map_runs().await });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !h.jira.bind_held() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the refresh never read the map");

    // Another process (e.g. `inspan stdio`) pauses AND resumes between watcher passes while A reopens!
    let peer = h.peer();
    peer.wf.run_set(&id, inspan::flow_run::RunAction::Pause).await.unwrap();
    child(&h, a, &[]);
    peer.wf.run_set(&id, inspan::flow_run::RunAction::Resume).await.unwrap();
    release.notify_one();
    refresh.await.unwrap();

    // The pre-pause in-flight refresh must NOT land or mark the run done!
    h.app.wf.flow_next().await.unwrap();
    assert_eq!(
        runs(&h)[0]["state"],
        "active",
        "pause+resume from another process must reset the service's graph and reject the pre-pause read"
    );

    // Next refresh reads fresh post-resume Jira state (still open -> stays active; once delivered -> done).
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active");
    put(&h, a, &child_text(&[]), true);
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

#[tokio::test]
async fn a_ticket_that_opens_and_closes_between_refreshes_drops_its_connector_answer_and_rechecks() {
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let a = "PROJ-2";
    let mut issues = std::collections::HashMap::from([
        (MAP, issue(MAP, &format!("h2. Children\n* {a}\n"), "To Do", "new")),
        (a, issue(a, &child_text(&[]), "To Do", "new")),
    ]);
    connector_map(&h, &issues).await;
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;
    hand_off(&h, &ta).await;

    // Refresh 1 establishes `closed` coverage with no open tickets.
    h.clock.advance_minutes(6);
    pick(&h).await;
    answer_reads(&h, &issues).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active");

    // Between two refreshes (via a peer process!): a ticket opens for A, A is read as Done while open
    // (storing a 5-min fresh connector answer), someone reopens A in Jira, and the ticket closes!
    let peer = h.peer();
    h.fake.put(inspan::fake::thread("mcp:peer-a", "running", "2026-12-01T00:00:00Z"));
    peer.wf
        .dispatch("join", Some("mcp:peer-a"), json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a }))
        .await
        .unwrap();
    issues.insert(a, issue(a, &child_text(&[]), "Done", "done"));
    h.clock.advance_minutes(6);
    h.app.wf.jira_map_graph(MAP, Some("mcp:map".into())).await.unwrap();
    answer_reads(&h, &issues).await;
    // Someone reopens A in Jira, and the ticket hands off in the peer process before the next refresh!
    issues.insert(a, issue(a, &child_text(&[]), "To Do", "new"));
    peer.wf.dispatch("send", Some("mcp:peer-a"), json!({ "kind": "handoff", "body": "done" })).await.unwrap();

    // The next refresh must NOT trust the stored Done answer from while the ticket was open!
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active", "closing the ticket must drop its connector answer and recheck");
    answer_reads(&h, &issues).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "active", "fresh read sees A reopened");

    // Once A is actually Done and answered fresh, the run finishes.
    issues.insert(a, issue(a, &child_text(&[]), "Done", "done"));
    h.clock.advance_minutes(6);
    pick(&h).await;
    answer_reads(&h, &issues).await;
    pick(&h).await;
    assert_eq!(runs(&h)[0]["state"], "done");
}

#[tokio::test]
async fn recovery_handles_session_renewal_unsent_cancel_same_second_retry_and_multisite_keys() {
    use inspan::fake::{Failure, Rule};

    // S1: Lost launch reply followed by T3 session renewal must bind the original thread without relaunching.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
        let p = preview(&h, MAP).await;
        let r = result(&start(&h, MAP, &p["membership"]).await);
        assert_eq!(r["pick"]["picked"][0]["launched"]["pending"], true, "{r:#}");
        assert_eq!(launched(&h), [a]);

        h.fake.clear_faults();
        h.fake.renew_session();
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        pick(&h).await;
        assert_eq!(launched(&h), [a], "session renewal during recovery must not launch a second thread");
        let run = &runs(&h)[0];
        assert_eq!(run["jira"][0]["launched"], true, "{run:#}");
        assert!(run["jira"][0]["thread"].as_str().is_some(), "{run:#}");
        assert!(run["jira"][0].get("intent").is_none(), "{run:#}");
    }

    // S2: Crash after Dispatching (awaiting_post: true) + peer cancel before restart must never POST to T3.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        // Pause and cancel after setting up a synthetic unsent Dispatching row + intent.
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run_json: Value = serde_json::from_str(&raw).unwrap();
        let control_epoch = run_json["controlEpoch"].as_u64().unwrap_or(0);
        let ma = &mut run_json["jira"].as_array_mut().unwrap()[0];
        let old_pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        h.app.store.pending_remove(BOARD, &old_pending.label).unwrap();
        let before_count = launched(&h).len();
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": "lid-unsent",
            "clientRequestId": "inspan-board-unsent",
            "at": "2026-12-01T00:00:00Z",
            "controlEpoch": control_epoch,
            "dispatched": false,
        });
        h.app.store.flow_run_update(seq, &run_json.to_string()).unwrap();
        let unsent = inspan::store::Pending {
            parent: BOARD.into(),
            label: a.into(),
            role: "ticket".into(),
            params: inspan::config::LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-01T00:00:00Z".into(),
            reported: false,
            thread: None,
            link: None,
            project: Some("p-widgets".into()),
            identity: inspan::store::Identity {
                issue: Some(format!("https://{SITE}/browse/{a}")),
                ..Default::default()
            },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: inspan::store::PendingLaunch {
                awaiting_post: true,
                stage: Some(inspan::store::LaunchStage::Dispatching),
                client_request_id: Some("inspan-board-unsent".into()),
                request: Some(json!({
                    "projectId": "p-widgets",
                    "title": format!("{a}: Ticket {a}"),
                    "model": {"provider": "codex", "model": "gpt-6.2-sol"},
                    "message": "unsent",
                    "clientRequestId": "inspan-board-unsent"
                })),
                map_run: Some(inspan::store::MapLaunchGuard {
                    run_seq: seq,
                    control_epoch,
                    child_site: SITE.into(),
                    child_key: a.into(),
                    intent_launch_id: "lid-unsent".into(),
                    refresh_generation: None,
                    cloud_checked: true,
                }),
                ..Default::default()
            },
            launch_id: Some("lid-unsent".into()),
            profile: None,
        };
        h.app.store.pending_put(&unsent).unwrap();

        // Peer cancels the run before restart.
        let peer = h.peer();
        peer.wf.dispatch("flow.cancel", None, json!({"run": "run-1"})).await.unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(launched(&h).len(), before_count, "cancelled run must not POST an unsent Dispatching row");
        assert!(h.app.store.pending_all().unwrap().is_empty(), "unsent pending row must be rolled back");
        assert!(runs(&h)[0]["jira"][0].get("intent").is_none());
    }

    // S6: Retry within the same second followed by crash before Pending must not attach to the previously closed link.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let ta = join(&h, a).await;
        hand_off(&h, &ta).await;
        // Same wall-clock second (no clock advance!): retry A, then simulate crash after saving new intent before Pending.
        let peer = h.peer();
        peer.wf.dispatch("flow.pause", None, json!({"run": "run-1"})).await.unwrap();
        peer.wf.dispatch("flow.retry", None, json!({"run": "run-1", "child": a})).await.unwrap();
        peer.wf.dispatch("flow.resume", None, json!({"run": "run-1"})).await.unwrap();
        // Force an intent at the exact same second as the closed link (dispatched: true to exercise fallback path).
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run_json: Value = serde_json::from_str(&raw).unwrap();
        let closed_at = h.app.store.link_get(&ta).unwrap().unwrap().opened;
        let ma = &mut run_json["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": "lid-retry-same-sec",
            "clientRequestId": "inspan-board-retry-same-sec",
            "at": closed_at,
            "launchNamespace": "fake-session-1",
            "dispatched": true,
        });
        h.app.store.flow_run_update(seq, &run_json.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        h.app.wf.refresh_map_runs().await;
        pick(&h).await;
        assert_eq!(launched(&h), [a, a], "same-second retry must not attach to previously closed ticket");
    }

    // S5: Bare key in wf.flow.retry is rejected as ambiguous when a multi-site map has two PROJ-2 children.
    {
        let site_b = "jira-b.acme.example/jira";
        let base_b = "https://jira-b.acme.example/jira";
        let cfg = Config::from_value(json!({
            "maxTicketsTotal": 8,
            "flow": { "maxTickets": 2, "launch": "ask" },
            "trackers": {
                "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
                "sites": {
                    SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" },
                    site_b: { "cli": "jira-acme-b", "config": "~/.config/.jira/acme-b.yml" },
                }
            }
        }))
        .unwrap();
        let h = H::build(Vec::new(), cfg);
        h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
        let url_a = format!("{BASE}/browse/PROJ-2");
        let url_b = format!("{base_b}/browse/PROJ-2");
        put(&h, MAP, &format!("h2. Children\n* {url_a}\n* {url_b}\n"), false);
        h.jira.put_backlinks(SITE, MAP, Vec::new());
        child(&h, "PROJ-2", &[]);
        let mut issue_b = jira_issue(base_b, "PROJ-2", "Other site PROJ-2", "To Do", "new");
        issue_b["fields"]["description"] = json!(format!("Part of {BASE}/browse/{MAP}"));
        h.jira.put(site_b, issue_b);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        // Mark both children failed so both are eligible for retry, and pause the run so retry only mutates state.
        h.app.wf.dispatch("flow.pause", None, json!({"run": "run-1"})).await.unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run_json: Value = serde_json::from_str(&raw).unwrap();
        for m in run_json["jira"].as_array_mut().unwrap() {
            m.as_object_mut().unwrap().remove("launched");
            m.as_object_mut().unwrap().remove("thread");
            m["failed"] = json!("boom");
        }
        h.app.store.flow_run_update(seq, &run_json.to_string()).unwrap();
        // Also close/remove any open pending rows from initial start.
        for row in h.app.store.pending_all().unwrap() {
            h.app.store.pending_remove(&row.parent, &row.label).unwrap();
        }

        let err = h
            .app
            .wf
            .dispatch("flow.retry", None, json!({"run": "run-1", "child": "PROJ-2"}))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("more than one child"), "bare key must be rejected as ambiguous: {err}");

        h.app
            .wf
            .dispatch("flow.retry", None, json!({"run": "run-1", "child": url_b}))
            .await
            .expect("browse URL must disambiguate site-b PROJ-2");
        let run = &runs(&h)[0];
        let a_member = run["jira"].as_array().unwrap().iter().find(|m| m["site"] == SITE).unwrap();
        let b_member = run["jira"].as_array().unwrap().iter().find(|m| m["site"] == site_b).unwrap();
        assert_eq!(a_member["failed"], "boom", "site-a member must stay untouched");
        assert!(b_member.get("failed").is_none(), "site-b member must be retried");
    }

    // S12: A newer failed refresh clears the persisted graph and blocks an older refresh from restoring it.
    {
        let mut h = mapping(8, 2);
        let [a, b] = ["PROJ-2", "PROJ-3"];
        map(&h, &[a, b]);
        child(&h, a, &[]);
        child(&h, b, &[a]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        // Simulate a newer peer refresh failing (bumps generation and saves graph: None).
        let peer = h.peer();
        h.jira.answer(SITE, MAP, inspan::jira::Fetched::Status(500));
        peer.wf.refresh_map_runs().await;
        let persisted_raw = h.app.store.map_refresh_get(1).unwrap().expect("row persists failed generation");
        let persisted: Value = serde_json::from_str(&persisted_raw).unwrap();
        assert!(persisted["generation"].as_u64().unwrap_or(0) >= 2, "{persisted:#}");
        assert!(persisted.get("graph").is_none(), "failed refresh must clear persisted graph: {persisted:#}");

        // After restart, the service hydrates the cleared state and waits for a fresh read rather than using a stale graph.
        h.reopen();
        let shown = listed(&h).await;
        assert_eq!(child_of(&shown, b)["reason"], "unread", "cleared graph must show unread: {shown:#}");
    }
}

#[tokio::test]
async fn round2_guards_cover_suffixed_orphan_join_declined_edit_and_crash_before_post() {
    use inspan::fake::{Failure, Rule};
    // S11: Orphan thread restored under a suffixed label still lets the recovered worker join by launchId.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        let lid = pending.launch_id.clone().unwrap();
        let expected_thread = pending.thread.clone().unwrap();
        h.app.store.pending_remove(BOARD, &pending.label).unwrap();
        // Occupy label PROJ-2 with an unrelated pending row so recovery must restore under a suffixed label.
        h.app
            .store
            .pending_put(&inspan::store::Pending {
                parent: BOARD.into(),
                label: a.into(),
                role: "ticket".into(),
                params: inspan::config::LinkParams { down: 45, miss: 2, stall: 240 },
                at: "2026-12-01T00:00:00Z".into(),
                reported: false,
                thread: Some("launch:other".into()),
                link: None,
                project: Some("p-widgets".into()),
                identity: inspan::store::Identity { issue: Some("acme/widgets#99".into()), ..Default::default() },
                brief: None,
                nudged: None,
                unlinked: false,
                launch: inspan::store::PendingLaunch {
                    stage: Some(inspan::store::LaunchStage::AwaitingJoin),
                    ..Default::default()
                },
                launch_id: Some("lid-other".into()),
                profile: None,
            })
            .unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": lid,
            "clientRequestId": pending.launch.client_request_id.unwrap(),
            "at": "2026-12-01T00:00:00Z",
            "dispatched": true,
        });
        h.app.store.flow_run_update(seq, &run.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        // Worker calls wf.join using its original brief's label ("PROJ-2") and launchId.
        h.app
            .wf
            .dispatch(
                "join",
                Some(&expected_thread),
                json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a, "launchId": lid }),
            )
            .await
            .expect("worker with original label + matching launchId must join suffixed restored row");
        let joined = h.app.store.link_get(&expected_thread).unwrap().expect("link bound");
        assert_eq!(joined.parent, BOARD);
        assert!(!joined.closed);
    }

    // S17: flow_run_edit with clear_refresh=true must NOT delete map_refresh when edit returns Ok(None).
    {
        let h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        assert!(h.app.store.map_refresh_get(1).unwrap().is_some());
        let changed = h.app.store.flow_run_edit(1, true, |_| Ok(None)).unwrap();
        assert!(!changed);
        assert!(
            h.app.store.map_refresh_get(1).unwrap().is_some(),
            "declined flow_run_edit must not delete map_refresh"
        );
    }

    // S18: Crash after recording target (awaiting_post: false) BEFORE POST reaches T3.
    // (a) Same session recovers automatically and launches once.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("lost before POST")));
        let p = preview(&h, MAP).await;
        let r = result(&start(&h, MAP, &p["membership"]).await);
        assert_eq!(r["pick"]["picked"][0]["launched"]["pending"], true, "{r:#}");
        assert!(launched(&h).is_empty(), "POST failed before reaching T3");
        let row = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        assert!(!row.launch.awaiting_post, "target must be committed before POST");

        h.fake.clear_faults();
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(launched(&h), [a], "same-session crash before POST must resend once");
        let run = &runs(&h)[0];
        assert_eq!(run["jira"][0]["launched"], true, "{run:#}");
        assert!(run["jira"][0]["thread"].as_str().is_some(), "{run:#}");
        assert!(run["jira"][0].get("intent").is_none(), "{run:#}");
    }

    // (a2) A launch planned from a graph kept before cloud ids were checked is never resent, even after a fresh read.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("lost before POST")));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        assert!(launched(&h).is_empty(), "POST failed before reaching T3");
        let raw = h.app.store.map_refresh_get(1).unwrap().unwrap();
        let mut saved: Value = serde_json::from_str(&raw).unwrap();
        saved["graph"].as_object_mut().unwrap().remove("cloudChecked");
        let conn = rusqlite::Connection::open(h.app.store.path()).unwrap();
        conn.execute("UPDATE map_refresh SET data = ?1 WHERE run_seq = 1", [saved.to_string()]).unwrap();
        drop(conn);
        let mut row = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        let lid = row.launch_id.clone().unwrap();
        row.launch.map_run.as_mut().unwrap().cloud_checked = false;
        h.app.store.pending_put(&row).unwrap();

        h.fake.clear_faults();
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert!(launched(&h).is_empty(), "an untrusted graph must not back a resend");
        h.app.wf.refresh_map_runs().await;
        h.app.wf.board_tick().await.unwrap();
        assert!(launched(&h).is_empty(), "a fresh read must not authorize a launch planned from an untrusted graph");
        let retry = h.app.wf.retry_launch(a, &lid).await.unwrap_err();
        assert!(format!("{retry:#}").contains("drop it"), "{retry:#}");
        assert!(launched(&h).is_empty(), "Retry must not launch a child planned from an untrusted graph");
        h.app.wf.drop_launch(a, &lid).await.unwrap();
        pick(&h).await;
        assert_eq!(launched(&h), [a], "once the stuck launch is dropped, a pick from the trusted graph launches once");
    }

    // (b) Renewed session after crash-before-POST stays fail-closed (no duplicate in new session),
    // and operator drop_launch clears the stuck reservation + intent so the next pick launches once.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("lost before POST")));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        assert!(launched(&h).is_empty(), "POST failed before reaching T3");
        let row = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == BOARD).unwrap();
        let lid = row.launch_id.clone().unwrap();

        h.fake.clear_faults();
        h.fake.renew_session();
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert!(launched(&h).is_empty(), "renewed session must stay fail-closed without reposting");
        // Operator drops the stuck pending launch -> clears intent so next pick launches once cleanly.
        h.app.wf.drop_launch(a, &lid).await.unwrap();
        assert!(runs(&h)[0]["jira"][0].get("intent").is_none());
        pick(&h).await;
        assert_eq!(launched(&h), [a], "after dropping stuck launch, pick launches once cleanly");
    }
}

#[tokio::test]
async fn round3_guards_hold_unverified_scans_block_cancel_race_and_preserve_recovered_joins() {
    use inspan::board::BOARD;
    use inspan::config::LinkParams;
    use inspan::store::{Identity, LaunchStage, Pending, PendingLaunch};

    // S15: Paginated thread-list scan returning no match under a different/missing namespace holds intent fail-closed.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.app.store.pending_remove(BOARD, a).unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run_json: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run_json["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": "lid-unverified-scan",
            "clientRequestId": "inspan-board-unverified-scan",
            "at": "2026-12-17T00:00:00Z",
            "launchNamespace": "old-expired-session",
            "dispatched": true,
        });
        h.app.store.flow_run_update(seq, &run_json.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        h.app.wf.refresh_map_runs().await;
        pick(&h).await;
        assert_eq!(launched(&h), [a], "unverified paginated scan miss must not clear intent and launch a duplicate");
        assert!(runs(&h)[0]["jira"][0].get("intent").is_some(), "intent must remain held fail-closed");
    }

    // S19: Cancelling an active run while map_start is reading Jira rejects the stale start instead of creating a new run.
    {
        let h = mapping(8, 2);
        let [a, b] = ["PROJ-2", "PROJ-3"];
        map(&h, &[a, b]);
        child(&h, a, &[]);
        child(&h, b, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let release = h.jira.hold_bind_after_next_view(SITE);
        let peer = h.peer();
        let (late, ()) = tokio::join!(start(&h, MAP, &p["membership"]), async {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                while !h.jira.bind_held() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("late start never paused on Jira bind");
            peer.wf.dispatch("flow.cancel", None, json!({"run": "run-1"})).await.unwrap();
            release.notify_one();
        });
        assert!(late.is_error, "start racing with cancel must fail: {}", late.text);
        assert!(err_text(&late).contains("cancelled or finished"), "{}", late.text);
        let all = runs(&h);
        assert_eq!(all.len(), 1, "cancelled run must not be replaced by a new run from the pre-cancel read: {all:#?}");
        assert_eq!(all[0]["state"], "cancelled");
    }

    // S23: Repeating a recovered wf.join preserves the suffixed label and does not reclaim an occupied original label.
    {
        let mut h = mapping(8, 2);
        let [a, b] = ["PROJ-2", "PROJ-3"];
        map(&h, &[a, b]);
        child(&h, a, &[]);
        child(&h, b, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let orig_pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == a).unwrap();
        let orig_lid = orig_pending.launch_id.clone().unwrap();
        let orig_req = orig_pending.launch.client_request_id.clone().unwrap();
        let orig_thread = orig_pending.thread.clone().unwrap();
        let other_pending = Pending {
            parent: BOARD.into(),
            label: a.into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:05:00Z".into(),
            reported: false,
            thread: None,
            link: None,
            project: Some("p-widgets".into()),
            identity: Identity { issue: Some("o/widgets#99".into()), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch { stage: Some(LaunchStage::Dispatching), ..Default::default() },
            launch_id: Some("lid-other".into()),
            profile: None,
        };
        h.app.store.pending_put(&other_pending).unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run_json: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run_json["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": orig_lid,
            "clientRequestId": orig_req,
            "at": "2026-12-17T00:00:00Z",
            "label": a,
            "dispatched": true,
        });
        h.app.store.flow_run_update(seq, &run_json.to_string()).unwrap();

        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        let join_js = format!(
            "async () => wf.join({{ parent: {BOARD:?}, label: {a:?}, role: 'ticket', issue: {url:?}, launchId: {orig_lid:?} }})",
            url = format!("{BASE}/browse/{a}"),
        );
        let first = h.exec_as(&orig_thread, &join_js).await;
        assert!(!first.is_error, "first join failed: {}", first.text);
        let suffixed = h.app.store.link_get(&orig_thread).unwrap().unwrap().label;
        assert_ne!(suffixed, a, "first join must bind under suffixed pending label");

        let second = h.exec_as(&orig_thread, &join_js).await;
        assert!(!second.is_error, "repeated join failed: {}", second.text);
        assert_eq!(
            h.app.store.link_get(&orig_thread).unwrap().unwrap().label,
            suffixed,
            "repeated join must preserve the suffixed label instead of reclaiming {a}"
        );
        h.app.wf.drop_launch(a, "lid-other").await.unwrap();
    }

    // S24: A pending ticket that joins while reconcile_pending is reading T3 must leave zero failure cards on the live ticket.
    {
        use inspan::fake::{Gate, Rule};
        let h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let row = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == a).unwrap();
        let thread = row.thread.clone().unwrap();
        let lid = row.launch_id.clone().unwrap();
        // Mark thread failed so reconcile_pending would enter fail_pending once t3_thread_read finishes,
        // and gate t3_thread_read so the ticket joins in between snapshot and fail_pending.
        h.fake.update(&thread, json!({"status": "failed", "updatedAt": "2026-12-17T00:00:00Z"}));
        h.clock.advance_minutes(10);
        let gate = Gate::new();
        h.fake.fault(Rule::on("t3_thread_read").target(&thread).call(1).gate(&gate));
        let peer = h.peer();
        let url = format!("{BASE}/browse/{a}");
        let cards_before = h.app.wf.cards().unwrap().len();
        let (tick_res, joined) = tokio::join!(h.app.wf.tick(), async {
            gate.arrived().await;
            let res = peer
                .wf
                .dispatch(
                    "join",
                    Some(&thread),
                    json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": url, "launchId": lid }),
                )
                .await;
            gate.release();
            res
        });
        tick_res.unwrap();
        joined.unwrap();
        assert_eq!(
            h.app.wf.cards().unwrap().len(),
            cards_before,
            "ticket that joined during reconcile_pending must not get a false dropped-launch failure card"
        );
    }
}

#[tokio::test]
async fn round4_guards_prevent_inflight_refund_cancelled_intent_relaunch_and_card_loss() {
    use inspan::board::BOARD;
    use inspan::fake::{Gate, Rule};

    // S25: Pausing and running peer recovery while a same-session POST is in flight after pending_launch_target
    // must NOT refund the reservation on NotFound (which would allow a duplicate launch after resume).
    {
        let h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        let gate = Gate::new();
        h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
        let peer = h.peer();
        let (started, ()) = tokio::join!(start(&h, MAP, &p["membership"]), async {
            gate.arrived().await;
            // Target is already committed (awaiting_post: false) while POST is still on its way to T3.
            peer.wf.dispatch("flow.pause", None, json!({"run": "run-1"})).await.unwrap();
            peer.wf.board_tick().await.unwrap();
            assert!(
                !h.app.store.pending_all().unwrap().is_empty(),
                "peer recovery on NotFound after target commit must defer refund instead of dropping in-flight POST"
            );
            gate.release();
        });
        result(&started);
        peer.wf.dispatch("flow.resume", None, json!({"run": "run-1"})).await.unwrap();
        h.app.wf.refresh_map_runs().await;
        pick(&h).await;
        assert_eq!(launched(&h), [a], "in-flight POST plus pause/recover/resume must end with exactly one launch");
    }

    // S26: Cancelling a run that holds an unresolved orphan intent must not let a replacement run relaunch that child.
    {
        let mut h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let orig_pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == a).unwrap();
        let orig_lid = orig_pending.launch_id.clone().unwrap();
        let orig_req = orig_pending.launch.client_request_id.clone().unwrap();
        h.app.store.pending_remove(BOARD, a).unwrap();
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run_json: Value = serde_json::from_str(&raw).unwrap();
        let ma = &mut run_json["jira"].as_array_mut().unwrap()[0];
        ma.as_object_mut().unwrap().remove("launched");
        ma.as_object_mut().unwrap().remove("thread");
        ma["intent"] = json!({
            "launchId": orig_lid,
            "clientRequestId": orig_req,
            "at": "2026-12-17T00:00:00Z",
            "launchNamespace": "old-session",
            "dispatched": true,
        });
        h.app.store.flow_run_update(seq, &run_json.to_string()).unwrap();

        h.fake.renew_session();
        h.fake.fault(Rule::on("t3_thread_list").fail(inspan::fake::Failure::down("t3 list unavailable")));
        h.reopen();
        h.app.wf.dispatch("flow.cancel", None, json!({"run": "run-1"})).await.unwrap();

        let p2 = preview(&h, MAP).await;
        let r2 = start(&h, MAP, &p2["membership"]).await;
        if !r2.is_error {
            h.app.wf.refresh_map_runs().await;
            pick(&h).await;
        }
        assert_eq!(
            launched(&h),
            [a],
            "replacement run must not relaunch a child whose orphan intent is unresolved in a cancelled run"
        );
    }

    // S31: Pause arriving AFTER resend_launch sees NotFound and BEFORE resend_launch's same_target callback
    // must still defer instead of refunding while the original POST is in flight.
    {
        let h = mapping(8, 2);
        let a = "PROJ-2";
        map(&h, &[a]);
        child(&h, a, &[]);
        let p = preview(&h, MAP).await;
        let orig_gate = Gate::new();
        let status_gate = Gate::new();
        h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&orig_gate));
        h.fake.fault(Rule::on("t3_thread_launch_status").call(1).gate(&status_gate));
        let peer = h.peer();
        let peer2 = h.peer();
        let (started, (), ()) = tokio::join!(
            start(&h, MAP, &p["membership"]),
            async {
                orig_gate.arrived().await;
                // Peer starts recovery while run is STILL Active so launch_status returns NotFound.
                peer.wf.board_tick().await.unwrap();
            },
            async {
                status_gate.arrived().await;
                // Release status check (returns NotFound), pause the run right after so same_target sees MapMoved,
                // then release the original in-flight POST.
                peer2.wf.dispatch("flow.pause", None, json!({"run": "run-1"})).await.unwrap();
                status_gate.release();
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                orig_gate.release();
            }
        );
        result(&started);
        peer2.wf.dispatch("flow.resume", None, json!({"run": "run-1"})).await.unwrap();
        h.app.wf.refresh_map_runs().await;
        pick(&h).await;
        assert_eq!(
            launched(&h),
            [a],
            "pause inside resend pre-POST callback after NotFound must not refund in-flight POST and launch twice (S31)"
        );
    }

    // HeyDeer #1: Recovered unsent (awaiting_post: true) map launch whose blocker reopened during downtime
    // retires on recovery and rechecks Jira readiness instead of launching blindly.
    {
        use inspan::config::LinkParams;
        use inspan::store::{Identity, LaunchStage, MapLaunchGuard, Pending, PendingLaunch};
        let mut h = mapping(8, 2);
        let [a, b] = ["PROJ-2", "PROJ-3"];
        map(&h, &[a, b]);
        child(&h, a, &[]);
        child(&h, b, &[a]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let ta = join(&h, a).await;
        finish(&h, &ta, a).await;
        h.app.wf.refresh_map_runs().await;

        // Simulate crash with B reserved at Dispatching(awaiting_post: true), then reopen A in Jira during downtime.
        let (seq, raw) = h.app.store.flow_runs().unwrap().remove(0);
        let mut run_json: Value = serde_json::from_str(&raw).unwrap();
        let control_epoch = run_json["controlEpoch"].as_u64().unwrap_or(0);
        let mb = &mut run_json["jira"].as_array_mut().unwrap()[1];
        mb["intent"] = json!({
            "launchId": "lid-unsent-recheck",
            "clientRequestId": "inspan-board-unsent-recheck",
            "at": "2026-12-17T00:05:00Z",
            "controlEpoch": control_epoch,
            "dispatched": false,
        });
        h.app.store.flow_run_update(seq, &run_json.to_string()).unwrap();
        let unsent = Pending {
            parent: BOARD.into(),
            label: b.into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:05:00Z".into(),
            reported: false,
            thread: None,
            link: None,
            project: Some("p-widgets".into()),
            identity: Identity { issue: Some(format!("{BASE}/browse/{b}")), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch {
                stage: Some(LaunchStage::Dispatching),
                awaiting_post: true,
                client_request_id: Some("inspan-board-unsent-recheck".into()),
                request: Some(json!({
                    "projectId": "p-widgets",
                    "title": format!("{b}: Ticket {b}"),
                    "model": {"instanceId": "claudeAgent", "model": "claude-opus-5-5"},
                    "message": "unsent",
                    "clientRequestId": "inspan-board-unsent-recheck"
                })),
                map_run: Some(MapLaunchGuard {
                    run_seq: seq,
                    control_epoch,
                    child_site: SITE.into(),
                    child_key: b.into(),
                    intent_launch_id: "lid-unsent-recheck".into(),
                    refresh_generation: None,
                    cloud_checked: true,
                }),
                ..Default::default()
            },
            launch_id: Some("lid-unsent-recheck".into()),
            profile: None,
        };
        h.app.store.pending_put(&unsent).unwrap();

        // Reopen blocker A in Jira during downtime before restart.
        child(&h, a, &[]);
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(
            launched(&h),
            [a],
            "recovered unsent map launch must retire and recheck Jira instead of launching B while blocker A reopened"
        );
        assert!(runs(&h)[0]["jira"][1].get("intent").is_none());
    }

    // HeyDeer #2: Hydrating an older peer refresh generation while a newer local read is in flight
    // must not discard the newer local read.
    {
        let h = mapping(8, 2);
        let [a, b] = ["PROJ-2", "PROJ-3"];
        map(&h, &[a, b]);
        child(&h, a, &[]);
        child(&h, b, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        // Mint older generation 11 for peer before local starts generation 12.
        let older_gen = h.app.store.next_map_refresh_gen().unwrap();
        let release = h.jira.hold_bind_after_next_view(SITE);
        let ((), ()) = tokio::join!(h.app.wf.refresh_map_runs(), async {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                while !h.jira.bind_held() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("local refresh never paused on Jira read");
            // While local newer generation is in flight, persist older failure tombstone and hydrate it locally.
            h.app
                .store
                .map_refresh_edit_checked(1, |_, _| {
                    Ok(Some(Some(json!({"controlEpoch": 0, "generation": older_gen}).to_string())))
                })
                .unwrap();
            h.app.wf.spawn_map_refreshes();
            release.notify_one();
        });
        let stored: Value = serde_json::from_str(&h.app.store.map_refresh_get(1).unwrap().unwrap()).unwrap();
        assert!(
            stored["generation"].as_u64().unwrap() > older_gen && !stored["graph"].is_null(),
            "newer local refresh must not be discarded by hydrating an older peer generation: {stored:#}"
        );
    }

    // HeyDeer #3: Reject retry and drop for a child already delivered in Jira.
    {
        let h = mapping(8, 2);
        let [a, b] = ["PROJ-2", "PROJ-3"];
        map(&h, &[a, b]);
        child(&h, a, &[]);
        child(&h, b, &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let ta = join(&h, a).await;
        finish(&h, &ta, a).await;
        h.app.wf.refresh_map_runs().await;

        let retry_err = h.app.wf.dispatch("flow.retry", None, json!({"run": "run-1", "child": a})).await.unwrap_err();
        assert!(retry_err.to_string().contains("already delivered in Jira"), "{retry_err:#}");
        let drop_err = h.app.wf.dispatch("flow.drop", None, json!({"run": "run-1", "child": a})).await.unwrap_err();
        assert!(drop_err.to_string().contains("already delivered in Jira"), "{drop_err:#}");
        assert_eq!(runs(&h)[0]["jira"][0]["launched"], true);
        assert!(runs(&h)[0]["jira"][0].get("dropped").is_none());
    }

    // HeyDeer #5: When resend_launch sends an awaiting_post guarded model-override launch and T3 definitively
    // refuses it, rollback_resend uses the committed target and cleans up the pending row on the first pass.
    {
        use inspan::config::LinkParams;
        use inspan::fake::Failure;
        use inspan::store::{Identity, LaunchModel, LaunchStage, ModelOverrides, Pending, PendingLaunch};
        let h = mapping(8, 2);
        let row = Pending {
            parent: BOARD.into(),
            label: "o/widgets#77".into(),
            role: "ticket".into(),
            params: LinkParams { down: 45, miss: 2, stall: 240 },
            at: "2026-12-17T00:05:00Z".into(),
            reported: false,
            thread: None,
            link: None,
            project: Some("p-widgets".into()),
            identity: Identity { issue: Some("o/widgets#77".into()), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch {
                stage: Some(LaunchStage::Dispatching),
                awaiting_post: true,
                client_request_id: Some("inspan-board-refuse-resend".into()),
                model_overrides: ModelOverrides {
                    ticket: LaunchModel::Model {
                        provider: "claudeAgent".into(),
                        model: "claude-opus-5-5".into(),
                        effort: None,
                    },
                    ..Default::default()
                },
                request: Some(json!({
                    "projectId": "p-widgets",
                    "title": "o/widgets#77",
                    "model": {"instanceId": "claudeAgent", "model": "claude-opus-5-5"},
                    "message": "hi",
                    "clientRequestId": "inspan-board-refuse-resend"
                })),
                ..Default::default()
            },
            launch_id: Some("lid-refuse-resend".into()),
            profile: None,
        };
        h.app.store.pending_put(&row).unwrap();
        h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("project deleted")));
        h.app.wf.resume_launches().await.unwrap();
        assert!(
            h.app.store.pending_all().unwrap().is_empty(),
            "definitively refused first resend must roll back on the first pass using its committed target"
        );
    }
}

fn watcher_msgs(h: &H, watcher: &str) -> Vec<String> {
    h.fake
        .sent()
        .into_iter()
        .filter(|m| m["threadId"] == watcher)
        .filter_map(|m| m["message"].as_str().map(String::from))
        .collect()
}

#[tokio::test]
async fn a_map_decision_queued_before_cloud_ids_were_checked_is_dropped_and_sent_again_from_a_fresh_read() {
    use inspan::fake::{Failure, Rule};
    let mut h = mapping(8, 2);
    map(&h, &["PROJ-2", "PROJ-4"]);
    child(&h, "PROJ-2", &[]);
    put(&h, "PROJ-4", &format!("Part of {MAP}\nBlocked by: #42"), false);
    open_ticket(&h, "t-legacy-watch", MAP).await;
    h.fake.fault(Rule::on("t3_thread_send").target("t-legacy-watch").fail(Failure::down("watcher unreachable")));
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let held = h.app.store.outbox_all().unwrap();
    let decision = held
        .iter()
        .find(|o| o.map_decision_meta.is_some())
        .expect("decision notice queued while the watcher is unreachable");
    assert!(decision.text.contains("PROJ-4 (unresolved)"), "{held:#?}");
    let mut meta: Value = serde_json::from_str(decision.map_decision_meta.as_deref().unwrap()).unwrap();
    assert_eq!(meta["cloudChecked"], true, "{meta:#}");
    meta.as_object_mut().unwrap().remove("cloudChecked");
    let conn = rusqlite::Connection::open(h.app.store.path()).unwrap();
    conn.execute(
        "UPDATE outbox SET text = text || ' LEGACY', map_decision_meta = ?1 WHERE id = ?2",
        rusqlite::params![meta.to_string(), decision.id],
    )
    .unwrap();
    drop(conn);

    h.fake.clear_faults();
    h.reopen();
    h.fake.update("t-legacy-watch", json!({ "status": "idle" }));
    h.tick(1).await;
    pick(&h).await;
    h.tick(1).await;
    let msgs = watcher_msgs(&h, "t-legacy-watch");
    assert!(msgs.iter().all(|m| !m.contains("LEGACY")), "a notice from an unchecked graph must not be sent: {msgs:#?}");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-4 (unresolved)")).count(),
        1,
        "a fresh read sends the decision once: {msgs:#?}"
    );
}

#[tokio::test]
async fn a_map_watcher_hears_start_each_unresolved_decision_once_and_final_outcomes() {
    use inspan::fake::{Failure, Rule};
    let mut h = mapped(
        8,
        3,
        json!({
            "project": "p-widgets",
            "site": SITE,
            "terminal": { "delivered": ["Done"], "dropped": ["Won't Do"] }
        }),
        true,
    );
    map(&h, &["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5"]);
    child(&h, "PROJ-2", &[]);
    child(&h, "PROJ-3", &["PROJ-2"]);
    // PROJ-4 has an ambiguous/unresolved blocker reference (#42 in Jira description).
    put(&h, "PROJ-4", &format!("Part of {MAP}\nBlocked by: #42"), false);
    child(&h, "PROJ-5", &[]);

    open_ticket(&h, "t-map-watcher", MAP).await;

    // Make PROJ-5's initial launch fail definitively (PROJ-2 is call 1, PROJ-5 is call 2).
    h.fake.fault(Rule::on("t3_thread_launch").call(2).fail(Failure::refused("branch policy refused")));

    let p = preview(&h, MAP).await;
    let started = result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(started["watchers"], json!(["t-map-watcher"]), "{started:#}");
    // Internal notice tracking stays hidden from public summaries.
    assert!(started["run"].get("mapNotices").is_none(), "{started:#}");
    assert!(started["run"].get("mapOutcomes").is_none(), "{started:#}");
    assert!(started["run"].get("mapExcluded").is_none(), "{started:#}");

    let msgs = watcher_msgs(&h, "t-map-watcher");
    assert!(
        msgs.iter()
            .any(|m| m.contains("Flow run run-1 started for Jira map PROJ-1") && m.contains("\"Jira map runs\"")),
        "watcher must receive start notice pointing to Jira map runs: {msgs:#?}"
    );
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-4 (unresolved)")).count(),
        1,
        "unresolved child must be reported once right after start: {msgs:#?}"
    );
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-5 (launch failed)") && m.contains("wf.flow.retry")).count(),
        1,
        "launch failure must be reported once right after start: {msgs:#?}"
    );

    // Repeated refreshes, picks, and a service restart must not re-send unresolved or launchFailed.
    pick(&h).await;
    pick(&h).await;
    h.reopen();
    pick(&h).await;
    let msgs = watcher_msgs(&h, "t-map-watcher");
    assert_eq!(msgs.iter().filter(|m| m.contains("PROJ-4 (unresolved)")).count(), 1, "{msgs:#?}");
    assert_eq!(msgs.iter().filter(|m| m.contains("PROJ-5 (launch failed)")).count(), 1, "{msgs:#?}");

    // PROJ-2 closes WITHOUT completing in Jira -> stalls.
    let t2 = join(&h, "PROJ-2").await;
    hand_off(&h, &t2).await;

    // A pick BEFORE a fresh refresh after ticket close must not emit a premature stalled notice.
    h.app.wf.flow_next().await.unwrap();
    let msgs = watcher_msgs(&h, "t-map-watcher");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-2 (stalled)")).count(),
        0,
        "stale graph from before ticket close must not emit stalled: {msgs:#?}"
    );

    // Fresh refresh after ticket close emits stalled ONCE, and not again on subsequent refreshes/restart.
    pick(&h).await;
    pick(&h).await;
    h.reopen();
    pick(&h).await;
    let msgs = watcher_msgs(&h, "t-map-watcher");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-2 (stalled)") && m.contains("wf.flow.drop")).count(),
        1,
        "stalled child must be reported once across refreshes and restart: {msgs:#?}"
    );

    // Retrying PROJ-2 clears its notice signature so a second stall reports once again.
    h.app.wf.dispatch("flow.retry", None, json!({"run": "run-1", "child": "PROJ-2"})).await.unwrap();
    let t2_retry = join(&h, "PROJ-2").await;
    hand_off(&h, &t2_retry).await;
    pick(&h).await;
    pick(&h).await;
    let msgs = watcher_msgs(&h, "t-map-watcher");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-2 (stalled)")).count(),
        2,
        "a new stall after retry must notify once more: {msgs:#?}"
    );

    // Dropping PROJ-2 by hand causes PROJ-3 (blocked by PROJ-2) to report blockerDropped ONCE.
    h.app.wf.dispatch("flow.drop", None, json!({"run": "run-1", "child": "PROJ-2"})).await.unwrap();
    pick(&h).await;
    pick(&h).await;
    let msgs = watcher_msgs(&h, "t-map-watcher");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-3 (blocker dropped)")).count(),
        1,
        "blockerDropped child must be reported once: {msgs:#?}"
    );

    // Adding an unapproved child PROJ-6 reports unapproved ONCE.
    map(&h, &["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5", "PROJ-6"]);
    child(&h, "PROJ-6", &[]);
    pick(&h).await;
    pick(&h).await;
    let msgs = watcher_msgs(&h, "t-map-watcher");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-6 (unapproved)")).count(),
        1,
        "unapproved child must be reported once: {msgs:#?}"
    );

    // Account for every child: remove unapproved PROJ-6, drop PROJ-3 in Jira (Won't Do),
    // deliver PROJ-4 and PROJ-5 in Jira (Done), while PROJ-2 remains dropped from the run by hand.
    map(&h, &["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5"]);
    put_status(&h, "PROJ-3", &child_text(&["PROJ-2"]), "Won't Do", "done");
    put_status(&h, "PROJ-4", &child_text(&[]), "Done", "done");
    put_status(&h, "PROJ-5", &child_text(&[]), "Done", "done");
    pick(&h).await;
    pick(&h).await;

    assert_eq!(runs(&h)[0]["state"], "done", "{:#?}", runs(&h));
    let msgs = watcher_msgs(&h, "t-map-watcher");
    let finished: Vec<&String> =
        msgs.iter().filter(|m| m.contains("Flow run run-1 finished for Jira map PROJ-1")).collect();
    assert_eq!(finished.len(), 1, "final report must be sent exactly once: {msgs:#?}");
    let report = finished[0];
    assert!(report.contains("- PROJ-2: dropped from the run by hand (still open in Jira: To Do)"), "{report}");
    assert!(report.contains("- PROJ-3: dropped in Jira (Won't Do)"), "{report}");
    assert!(report.contains("- PROJ-4: delivered in Jira (Done)"), "{report}");
    assert!(report.contains("- PROJ-5: delivered in Jira (Done)"), "{report}");
    assert!(report.contains("tracker's approvals"), "{report}");
    assert!(report.contains("never substitute a GitHub close for a Jira transition"), "{report}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_map_watcher_hears_cancel_with_outcomes_and_late_watchers_receive_unheard_notices() {
    use inspan::flow_run::RunAction;

    // Part A: Active watcher receives cancel report with every child's outcome.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        open_ticket(&h, "t-watch-a", MAP).await;

        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let _t2 = join(&h, "PROJ-2").await;
        h.app.wf.refresh_map_runs().await;

        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        // Subsequent picks do not duplicate the cancel notice.
        h.app.wf.flow_next().await.unwrap();

        let msgs = watcher_msgs(&h, "t-watch-a");
        let cancelled: Vec<&String> =
            msgs.iter().filter(|m| m.contains("Flow run run-1 for Jira map PROJ-1 was cancelled")).collect();
        assert_eq!(cancelled.len(), 1, "cancel notice must be sent once: {msgs:#?}");
        assert!(
            cancelled[0].contains("- PROJ-2: ticket still running (left open; Jira last observed: To Do"),
            "{}",
            cancelled[0]
        );
        assert!(
            cancelled[0].contains("- PROJ-3: not launched (left the flow; Jira last observed: To Do"),
            "{}",
            cancelled[0]
        );
        assert_no_github_writes(&h);
    }

    // Part B: No watcher open during stall/finish -> late-joining watcher receives pending decision and unheard finish.
    {
        let mut h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);

        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        hand_off(&h, &t2).await;
        pick(&h).await;

        // No watcher existed yet, so mapNotices stays empty until a watcher joins.
        open_ticket(&h, "t-late-watcher", MAP).await;
        h.app.wf.flow_next().await.unwrap();
        let msgs = watcher_msgs(&h, "t-late-watcher");
        assert_eq!(
            msgs.iter().filter(|m| m.contains("PROJ-2 (stalled)")).count(),
            1,
            "late-joining watcher must receive pending unresolved decision once: {msgs:#?}"
        );

        // Rejoin t-late-watcher as a different ticket so it stops watching PROJ-1.
        h.wf(
            "t-late-watcher",
            "join",
            json!({ "parent": BOARD, "label": "OTHER-9", "role": "ticket", "issue": "OTHER-9" }),
        )
        .await;

        // Complete all children while NO watcher is on PROJ-1 -> run finishes with unheard=true.
        put(&h, "PROJ-2", &child_text(&[]), true);
        put(&h, "PROJ-3", &child_text(&["PROJ-2"]), true);
        pick(&h).await;
        assert_eq!(runs(&h)[0]["state"], "done");
        assert!(
            watcher_msgs(&h, "t-late-watcher").iter().all(|m| !m.contains("finished for Jira map PROJ-1")),
            "rejoined thread on another issue must never receive PROJ-1 finish notice"
        );

        // Restart and join a new watcher on PROJ-1 -> late finish report arrives once with outcomes.
        h.reopen();
        open_ticket(&h, "t-final-watcher", MAP).await;
        h.app.wf.flow_next().await.unwrap();
        h.app.wf.flow_next().await.unwrap();
        let final_msgs = watcher_msgs(&h, "t-final-watcher");
        let done_msgs: Vec<&String> =
            final_msgs.iter().filter(|m| m.contains("Flow run run-1 finished for Jira map PROJ-1")).collect();
        assert_eq!(done_msgs.len(), 1, "late watcher must receive unheard final report once: {final_msgs:#?}");
        assert!(done_msgs[0].contains("- PROJ-2: delivered in Jira (Done)"), "{}", done_msgs[0]);
        assert!(done_msgs[0].contains("- PROJ-3: delivered in Jira (Done)"), "{}", done_msgs[0]);
    }
}

#[tokio::test]
async fn a_connector_map_run_holds_unread_notices_while_requests_are_open_and_reports_left_and_normal_handoff_silently()
{
    // Connector-only site (no CLI).
    let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
    let mut issues = std::collections::HashMap::new();
    issues.insert(MAP, issue(MAP, "h2. Children\n* PROJ-2\n* PROJ-3\n", "To Do", "new"));
    issues.insert("PROJ-2", issue("PROJ-2", &child_text(&[]), "To Do", "new"));
    issues.insert("PROJ-3", issue("PROJ-3", &child_text(&["PROJ-2"]), "To Do", "new"));
    connector_map(&h, &issues).await;

    open_ticket(&h, "t-conn-watch", MAP).await;
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let t2 = join(&h, "PROJ-2").await;

    // Normal completion of PROJ-2: mark Done, hand off ticket -> connector answer is dropped and a
    // refresh opens a Jira read request (Reason::Requested). Neither stalled nor unread may fire!
    issues.insert("PROJ-2", issue("PROJ-2", &child_text(&[]), "Done", "done"));
    hand_off(&h, &t2).await;
    h.app.wf.refresh_map_runs().await;
    h.app.wf.flow_next().await.unwrap();
    let msgs = watcher_msgs(&h, "t-conn-watch");
    assert!(
        msgs.iter().all(|m| !m.contains("PROJ-2 (stalled)") && !m.contains("PROJ-2 (unreadable)")),
        "pending connector read request and normal completion must not emit spurious notices: {msgs:#?}"
    );

    // Answer the open read request for PROJ-2 as Done, and answer PROJ-3 with 403 Denied.
    assert!(answer_reads(&h, &issues).await > 0);
    h.clock.advance_minutes(6);
    h.app.wf.refresh_map_runs().await;
    let reqs = h.app.store.jira_requests().unwrap();
    for req in reqs {
        if req.key == "PROJ-3" {
            h.wf(
                &req.thread,
                "jira.answer",
                json!({ "request": req.id, "ref": req.url, "site": req.site, "httpStatus": 403 }),
            )
            .await;
        } else if let Some(val) = issues.get(req.key.as_str()) {
            let body = if req.id.starts_with("js-") {
                json!({ "request": req.id, "ref": req.url, "site": req.site, "issues": [], "isLast": true })
            } else {
                json!({ "request": req.id, "ref": req.url, "site": req.site, "issue": val })
            };
            h.wf(&req.thread, "jira.answer", body).await;
        }
    }
    h.app.wf.refresh_map_runs().await;
    h.app.wf.flow_next().await.unwrap();
    h.app.wf.flow_next().await.unwrap();
    let msgs = watcher_msgs(&h, "t-conn-watch");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-3 (unreadable)")).count(),
        1,
        "denied child read must report unreadable once: {msgs:#?}"
    );

    // Now remove PROJ-3 from PROJ-1 completely and answer cleanly -> PROJ-3 reports `left the map` once.
    issues.insert(MAP, issue(MAP, "h2. Children\n* PROJ-2\n", "To Do", "new"));
    h.clock.advance_minutes(6);
    h.app.wf.refresh_map_runs().await;
    assert!(answer_reads(&h, &issues).await > 0);
    h.app.wf.refresh_map_runs().await;
    h.app.wf.flow_next().await.unwrap();
    h.app.wf.flow_next().await.unwrap();
    let msgs = watcher_msgs(&h, "t-conn-watch");
    assert_eq!(
        msgs.iter().filter(|m| m.contains("PROJ-3 (left the map)")).count(),
        1,
        "approved child that left the map must be reported once: {msgs:#?}"
    );
}

#[tokio::test]
async fn a_map_watcher_handles_rejoins_reapprovals_ambiguity_pauses_and_replacements() {
    use inspan::fake::{Failure, Rule};
    use inspan::flow_run::RunAction;

    // S1a: Stale run offer card whose thread rejoined on another issue never receives map notices.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        let launch = h
            .app
            .wf
            .launch_ticket(serde_json::from_value(json!({ "issue": format!("{BASE}/browse/{MAP}") })).unwrap())
            .await
            .unwrap();
        let watcher = launch["thread"].as_str().unwrap_or_else(|| panic!("expected thread: {launch:#}")).to_string();
        h.wf(
            &watcher,
            "join",
            json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": format!("{BASE}/browse/{MAP}") }),
        )
        .await;
        // Offer card is now open on `watcher` for PROJ-1; rejoin `watcher` on OTHER-9 while card stays open.
        h.wf(&watcher, "join", json!({ "parent": BOARD, "label": "OTHER-9", "role": "ticket", "issue": "OTHER-9" }))
            .await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.app.wf.refresh_map_runs().await;
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        h.app.wf.flow_next().await.unwrap();
        let msgs = watcher_msgs(&h, &watcher);
        assert!(
            msgs.iter().all(|m| !m.contains("Flow run run-1 started for Jira map PROJ-1")
                && !m.contains("Flow run run-1 for Jira map PROJ-1 was cancelled")),
            "rejoined thread with stale offer card must never receive PROJ-1 notices: {msgs:#?}"
        );
    }

    // S1b: Held outbox wake with target_binding is dropped if the watcher rejoins on another issue before flush.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-held-watch", MAP).await;
        h.tick(1).await;
        h.fake.update("t-held-watch", json!({ "status": "running" }));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        assert!(watcher_msgs(&h, "t-held-watch").is_empty(), "active thread must hold outbox wake before rejoin");
        assert!(
            !h.app.store.outbox_all().unwrap().is_empty(),
            "held map wake must remain queued in outbox before rejoin"
        );
        // Rejoin t-held-watch on OTHER-9 while the PROJ-1 wake is held in outbox.
        h.wf(
            "t-held-watch",
            "join",
            json!({ "parent": BOARD, "label": "OTHER-9", "role": "ticket", "issue": "OTHER-9" }),
        )
        .await;
        h.fake.update("t-held-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        let msgs = watcher_msgs(&h, "t-held-watch");
        assert!(
            msgs.iter().all(|m| !m.contains("Flow run run-1 started for Jira map PROJ-1")),
            "held map wake bound to old link binding must be dropped after rejoin: {msgs:#?}"
        );
        assert!(h.app.store.outbox_all().unwrap().is_empty(), "dropped wake must be removed from outbox");
    }

    // S2: Re-approval preserves departed unlaunched child in final report, and inRun child appears in excluded list.
    {
        let h = mapping(8, 2);
        // Start another run on PROJ-90 holding PROJ-4 (waiting on PROJ-91 so PROJ-4 has no open ticket -> inRun).
        put(&h, "PROJ-90", "h2. Children\n* PROJ-91\n* PROJ-4\n", false);
        put(&h, "PROJ-91", "Part of PROJ-90", false);
        put(&h, "PROJ-4", "Part of PROJ-90\nBlocked by: PROJ-91", false);
        let p90 = preview(&h, "PROJ-90").await;
        result(&start(&h, "PROJ-90", &p90["membership"]).await);
        let _t91 = join(&h, "PROJ-91").await;

        // Start run-2 on PROJ-1 with PROJ-2 and PROJ-3 (waiting on PROJ-2, unlaunched).
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        open_ticket(&h, "t-s2-watch", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;

        // PROJ-3 leaves the map before launch, while PROJ-4 (still held by run-1) is moved under PROJ-1.
        map(&h, &["PROJ-2", "PROJ-4"]);
        put(&h, "PROJ-4", &format!("Part of {MAP}"), false);
        let p2 = preview(&h, MAP).await;
        result(&start(&h, MAP, &p2["membership"]).await);

        // Complete PROJ-2 -> run-2 finishes.
        finish(&h, &t2, "PROJ-2").await;
        pick(&h).await;
        let msgs = watcher_msgs(&h, "t-s2-watch");
        let report = msgs
            .iter()
            .find(|m| m.contains("Flow run run-2 finished for Jira map PROJ-1"))
            .expect("final report for run-2");
        assert!(
            report.contains("PROJ-3: left the map in Jira before launch (removed on re-approval)"),
            "departed unlaunched child must remain in final report: {report}"
        );
        assert!(
            report.contains("PROJ-4 (in another run)"),
            "current child held by another run must appear in final report exclusions: {report}"
        );
    }

    // S3: Map-level Problem::Ambiguous child link is reported once as a decision and named in the final report.
    {
        let h = mapping(8, 2);
        put(&h, MAP, &format!("h2. Children\n* PROJ-2\n* [PROJ-88|{BASE}/browse/PROJ-99]\n"), false);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-s3-watch", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        pick(&h).await;
        pick(&h).await;
        let msgs = watcher_msgs(&h, "t-s3-watch");
        assert_eq!(
            msgs.iter().filter(|m| m.contains("PROJ-1 (ambiguous reference)")).count(),
            1,
            "map-level ambiguous child reference must be reported once: {msgs:#?}"
        );
        let t2 = join(&h, "PROJ-2").await;
        finish(&h, &t2, "PROJ-2").await;
        pick(&h).await;
        let msgs = watcher_msgs(&h, "t-s3-watch");
        let report = msgs
            .iter()
            .find(|m| m.contains("Flow run run-1 finished for Jira map PROJ-1"))
            .expect("final report for run-1");
        assert!(
            report.contains("PROJ-1 (ambiguous reference)"),
            "final report must name map-level ambiguous reference: {report}"
        );
    }

    // S5: Cancelling a paused run after restart never labels a delivered/closed child as stalled.
    {
        let mut h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        open_ticket(&h, "t-s5-watch", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        finish(&h, &t2, "PROJ-2").await;
        h.app.wf.run_set("run-1", RunAction::Pause).await.unwrap();
        h.reopen();
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        let msgs = watcher_msgs(&h, "t-s5-watch");
        let report = msgs
            .iter()
            .find(|m| m.contains("Flow run run-1 for Jira map PROJ-1 was cancelled"))
            .expect("cancel report for run-1");
        assert!(
            report.contains("PROJ-2: ticket closed (Jira status unknown)"),
            "paused cancel after restart must report unknown Jira status, not stalled: {report}"
        );
        assert!(!report.contains("stalled"), "must not mislabel delivered child as stalled: {report}");
    }

    // S6: Re-approval read that raced a child handoff does not emit a false stalled notice.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        open_ticket(&h, "t-s6-watch", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;

        // Add PROJ-4 and start re-approval; hold Jira read after PROJ-2 is read as To Do, then finish PROJ-2.
        map(&h, &["PROJ-2", "PROJ-3", "PROJ-4"]);
        child(&h, "PROJ-4", &["PROJ-2"]);
        let p2 = preview(&h, MAP).await;
        let release = h.jira.hold_bind_after_next_view(SITE);
        let (reapproved, ()) = tokio::join!(start(&h, MAP, &p2["membership"]), async {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                while !h.jira.bind_held() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("reapproval read never paused");
            finish(&h, &t2, "PROJ-2").await;
            release.notify_one();
        });
        result(&reapproved);
        // Immediate pick before a post-handoff refresh must NOT emit a false stalled notice.
        h.app.wf.flow_next().await.unwrap();
        let msgs = watcher_msgs(&h, "t-s6-watch");
        assert!(
            msgs.iter().all(|m| !m.contains("PROJ-2 (stalled)")),
            "re-approval read raced by handoff must not emit false stalled notice: {msgs:#?}"
        );
    }

    // S7: Parallel handoff on connector-only Jira (child A finishes while child B stays open) emits no false stall.
    {
        let h = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false);
        let mut issues = std::collections::HashMap::new();
        issues.insert(MAP, issue(MAP, "h2. Children\n* PROJ-2\n* PROJ-3\n", "To Do", "new"));
        issues.insert("PROJ-2", issue("PROJ-2", &child_text(&[]), "To Do", "new"));
        issues.insert("PROJ-3", issue("PROJ-3", &child_text(&[]), "To Do", "new"));
        connector_map(&h, &issues).await;

        open_ticket(&h, "t-s7-watch", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        let _t3 = join(&h, "PROJ-3").await;

        // Refresh while both are open caches To Do answers for PROJ-2 and PROJ-3.
        h.app.wf.refresh_map_runs().await;
        answer_reads(&h, &issues).await;
        h.app.wf.refresh_map_runs().await;

        // Advance clock 1 min, transition PROJ-2 to Done, and hand off PROJ-2 while PROJ-3 stays open.
        h.clock.advance_minutes(1);
        issues.insert("PROJ-2", issue("PROJ-2", &child_text(&[]), "Done", "done"));
        hand_off(&h, &t2).await;

        // Refresh while PROJ-3 is still open must NOT reuse PROJ-2's pre-handoff To Do answer to report stalled.
        h.app.wf.refresh_map_runs().await;
        h.app.wf.flow_next().await.unwrap();
        let msgs = watcher_msgs(&h, "t-s7-watch");
        assert!(
            msgs.iter().all(|m| !m.contains("PROJ-2 (stalled)")),
            "parallel handoff on connector-only Jira must not emit false stalled notice: {msgs:#?}"
        );
    }

    // S8: Replacement watcher receives still-unresolved decision once.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-s8-first", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        hand_off(&h, &t2).await;
        pick(&h).await;
        assert_eq!(watcher_msgs(&h, "t-s8-first").iter().filter(|m| m.contains("PROJ-2 (stalled)")).count(), 1);
        // First watcher closes, replacement joins while PROJ-2 is still stalled.
        hand_off(&h, "t-s8-first").await;
        open_ticket(&h, "t-s8-second", MAP).await;
        h.app.wf.flow_next().await.unwrap();
        h.app.wf.flow_next().await.unwrap();
        assert_eq!(
            watcher_msgs(&h, "t-s8-second").iter().filter(|m| m.contains("PROJ-2 (stalled)")).count(),
            1,
            "replacement watcher must receive unresolved decision once"
        );
    }

    // S9: Launch-failed child that leaves the map still emits `left the map` once.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &[]);
        open_ticket(&h, "t-s9-watch", MAP).await;
        h.fake.fault(Rule::on("t3_thread_launch").call(2).fail(Failure::refused("branch policy refused")));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        assert_eq!(watcher_msgs(&h, "t-s9-watch").iter().filter(|m| m.contains("PROJ-3 (launch failed)")).count(), 1);
        // Remove PROJ-3 from the map in Jira after launch failure was reported.
        map(&h, &["PROJ-2"]);
        pick(&h).await;
        pick(&h).await;
        let msgs = watcher_msgs(&h, "t-s9-watch");
        assert_eq!(
            msgs.iter().filter(|m| m.contains("PROJ-3 (left the map)")).count(),
            1,
            "launch-failed child removed from map must emit left-the-map decision once: {msgs:#?}"
        );
    }

    // S12: Starting a replacement run does not discard an earlier run's unheard cancel report.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.app.wf.refresh_map_runs().await;
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();

        // Start replacement run-2 while still no watcher exists.
        let p2 = preview(&h, MAP).await;
        result(&start(&h, MAP, &p2["membership"]).await);

        // Now join a watcher and run flow_next -> earlier unheard cancel report arrives naming run-2.
        open_ticket(&h, "t-s12-watch", MAP).await;
        h.app.wf.flow_next().await.unwrap();
        h.app.wf.flow_next().await.unwrap();
        let msgs = watcher_msgs(&h, "t-s12-watch");
        let report = msgs
            .iter()
            .find(|m| m.contains("Flow run run-1 for Jira map PROJ-1 was cancelled"))
            .expect("earlier unheard cancel report must still be delivered after replacement run");
        assert!(
            report.contains("a later flow run (run-2) is currently open"),
            "earlier report must identify the open replacement run: {report}"
        );
    }
}

#[tokio::test]
async fn a_map_watcher_survives_offers_adoptions_drops_migrations_and_restarts() {
    use inspan::fake::{Failure, Rule};
    use inspan::flow_run::RunAction;

    // R1: Stale launch offer meta for PROJ-1 is discarded when the thread joins OTHER-9 instead.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        let launch = h
            .app
            .wf
            .launch_ticket(serde_json::from_value(json!({ "issue": format!("{BASE}/browse/{MAP}") })).unwrap())
            .await
            .unwrap();
        let watcher = launch["thread"].as_str().unwrap().to_string();
        // Start PROJ-1's run BEFORE the thread joins, then join that thread on OTHER-9 instead of PROJ-1.
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.wf(&watcher, "join", json!({ "parent": BOARD, "label": "OTHER-9", "role": "ticket", "issue": "OTHER-9" }))
            .await;
        let msgs = watcher_msgs(&h, &watcher);
        assert!(
            msgs.iter().all(|m| !m.contains("for Jira map PROJ-1")),
            "stale launch offer must never bind a PROJ-1 wake to a thread joined on OTHER-9: {msgs:#?}"
        );
        assert!(
            h.app.store.meta_get(&format!("flow_epic_offer:{watcher}")).unwrap().is_none(),
            "stale flow_epic_offer meta must be cleaned up"
        );
    }

    // T7: Stale launch offer with NO open run must not raise a run card when the thread joins OTHER-9.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        let launch = h
            .app
            .wf
            .launch_ticket(serde_json::from_value(json!({ "issue": format!("{BASE}/browse/{MAP}") })).unwrap())
            .await
            .unwrap();
        let watcher = launch["thread"].as_str().unwrap().to_string();
        assert!(
            h.app.store.meta_get(&format!("flow_epic_offer:{watcher}")).unwrap().is_some(),
            "expected pending flow_epic_offer meta before join"
        );
        h.wf(&watcher, "join", json!({ "parent": BOARD, "label": "OTHER-9", "role": "ticket", "issue": "OTHER-9" }))
            .await;
        assert!(
            h.app.wf.cards().unwrap().iter().all(|c| c.ticket.as_deref() != Some(watcher.as_str())),
            "stale offer with no open run must not raise a PROJ-1 card on a thread joined on OTHER-9"
        );
        assert!(
            h.app.store.meta_get(&format!("flow_epic_offer:{watcher}")).unwrap().is_none(),
            "stale flow_epic_offer meta must be deleted"
        );
    }

    // R3: wf.adopt must not retarget bound map wakes onto another thread that also happens to have binding 1.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-r3-old", MAP).await;
        open_ticket(&h, "t-r3-new", "OTHER-9").await;
        h.tick(1).await;
        h.fake.update("t-r3-old", json!({ "status": "running" }));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        assert!(
            h.app.store.outbox_all().unwrap().iter().any(|o| o.to == "t-r3-old" && o.target_binding == Some(1)),
            "expected bound PROJ-1 wake held on t-r3-old"
        );
        h.wf("t-r3-new", "adopt", json!({ "from": "t-r3-old" })).await;
        h.tick(1).await;
        assert!(
            watcher_msgs(&h, "t-r3-new").iter().all(|m| !m.contains("for Jira map PROJ-1")),
            "wf.adopt must never retarget bound map wakes to another ticket: {:#?}",
            watcher_msgs(&h, "t-r3-new")
        );
        assert!(
            h.app.store.outbox_all().unwrap().iter().all(|o| o.to != "t-r3-new"),
            "adopted thread must not hold t-r3-old's bound map wake"
        );
    }

    // R4: If the sole watcher closes before a held terminal report is sent, a replacement watcher still receives it.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-r4-sole", MAP).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        // Hold the sole watcher while cancelling so the terminal cancel report stays queued in outbox.
        h.fake.update("t-r4-sole", json!({ "status": "running" }));
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        assert!(
            watcher_msgs(&h, "t-r4-sole").iter().all(|m| !m.contains("was cancelled")),
            "running sole watcher must hold cancel report before close"
        );
        assert!(
            h.app.store.outbox_all().unwrap().iter().any(|o| o.to == "t-r4-sole" && o.map_terminal_seq == Some(1)),
            "terminal report must stay queued with map_terminal_seq=1"
        );
        // Sole watcher closes before delivery -> its outbox wake is purged, unheard remains true.
        hand_off(&h, "t-r4-sole").await;
        assert!(h.app.store.outbox_all().unwrap().is_empty());
        // Replacement watcher joins and finishes its turn -> board_tick delivers the terminal report once.
        open_ticket(&h, "t-r4-repl", MAP).await;
        h.fake.update("t-r4-repl", json!({ "status": "idle" }));
        h.app.wf.board_tick().await.unwrap();
        h.app.wf.board_tick().await.unwrap();
        let msgs = watcher_msgs(&h, "t-r4-repl");
        assert_eq!(
            msgs.iter().filter(|m| m.contains("Flow run run-1 for Jira map PROJ-1 was cancelled")).count(),
            1,
            "replacement watcher must receive terminal report when sole watcher closed before delivery: {msgs:#?}"
        );
        // After delivery succeeds, unheard is cleared and no duplicate arrives on further ticks.
        assert!(h.app.store.outbox_all().unwrap().is_empty());
    }

    // R5 + U1: Pre-upgrade legacy map wakes migrate site-root slugs (`host/KEY`) and browse URLs,
    // and delete wrong-site, bare-key, and site-less spent-card wakes.
    {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("store.db");
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE links (child TEXT PRIMARY KEY, parent TEXT NOT NULL, closed INTEGER NOT NULL, data TEXT NOT NULL);
                 CREATE TABLE outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, to_id TEXT NOT NULL, text TEXT NOT NULL,
                   handle TEXT NOT NULL, queued TEXT NOT NULL, allow_closed INTEGER NOT NULL DEFAULT 0, adopted_from TEXT);
                 CREATE TABLE flow_runs (seq INTEGER PRIMARY KEY AUTOINCREMENT, data TEXT NOT NULL);",
            )
            .unwrap();
            let link_json = |child: &str, label: &str, issue: &str, binding: i64| {
                json!({
                    "child": child, "parent": BOARD, "label": label, "role": "ticket",
                    "params": {"down": 45, "miss": 2, "stall": 240},
                    "opened": "2026-12-18T00:00:00Z", "lastUp": "2026-12-18T00:00:00Z",
                    "nudges": 0, "escalated": false, "reported": [], "unread": [],
                    "closed": false, "binding": binding,
                    "issue": issue
                })
                .to_string()
            };
            let site_root = "acme.atlassian.net";
            conn.execute(
                "INSERT INTO flow_runs (seq, data) VALUES (1, ?1)",
                rusqlite::params![
                    json!({
                        "target": {"kind": "map", "site": site_root, "key": MAP},
                        "slots": 1, "state": "active",
                        "startedAt": "2026-12-18T00:00:00Z", "updatedAt": "2026-12-18T00:00:00Z"
                    })
                    .to_string()
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO flow_runs (seq, data) VALUES (2, ?1)",
                rusqlite::params![
                    json!({
                        "target": {"kind": "map", "site": SITE, "key": MAP},
                        "slots": 1, "state": "active",
                        "startedAt": "2026-12-18T00:00:00Z", "updatedAt": "2026-12-18T00:00:00Z"
                    })
                    .to_string()
                ],
            )
            .unwrap();
            // Realistic site-root slug stored by Issue::slug ("acme.atlassian.net/PROJ-1")
            // AND context-path browse URL ("https://jira.acme.example/jira/browse/PROJ-1").
            let slug = inspan::board::parse_issue(&format!("https://{site_root}/browse/{MAP}")).unwrap().slug();
            assert_eq!(slug, format!("{site_root}/{MAP}"));
            conn.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, 0, ?3)",
                rusqlite::params!["t-slug", BOARD, link_json("t-slug", MAP, &slug, 5)],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, 0, ?3)",
                rusqlite::params!["t-match", BOARD, link_json("t-match", MAP, &format!("{BASE}/browse/{MAP}"), 3)],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, 0, ?3)",
                rusqlite::params![
                    "t-wrong-site",
                    BOARD,
                    link_json("t-wrong-site", MAP, "other.atlassian.net/PROJ-1", 6)
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, 0, ?3)",
                rusqlite::params!["t-moved", BOARD, link_json("t-moved", "OTHER-9", "OTHER-9", 2)],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, 0, ?3)",
                rusqlite::params!["t-bare", BOARD, link_json("t-bare", MAP, MAP, 4)],
            )
            .unwrap();
            for (to, handle, text) in [
                (
                    "t-slug",
                    "m0",
                    "[inspan reply from=board msg=m0]\nFlow run run-1 started for Jira map PROJ-1 over 1 child: PROJ-2.",
                ),
                (
                    "t-match",
                    "m1",
                    "[inspan reply from=board msg=m1]\nFlow run run-2 started for Jira map PROJ-1 over 1 child: PROJ-2.",
                ),
                (
                    "t-wrong-site",
                    "m5",
                    "[inspan reply from=board msg=m5]\nFlow run run-1 started for Jira map PROJ-1 over 1 child: PROJ-2.",
                ),
                (
                    "t-moved",
                    "m2",
                    "[inspan reply from=board msg=m2]\nFlow run run-1 started for Jira map PROJ-1 over 1 child: PROJ-2.",
                ),
                (
                    "t-bare",
                    "m4",
                    "[inspan reply from=board msg=m4]\nFlow run run-1 started for Jira map PROJ-1 over 1 child: PROJ-2.",
                ),
                (
                    "t-slug",
                    "m6",
                    "[inspan reply from=board msg=m6]\nNo flow run for Jira map PROJ-1: every child is already done.",
                ),
                (
                    "t-moved",
                    "m3",
                    "[inspan reply from=worker-1 msg=m3]\nPlease check notes for Jira map PROJ-1 before merging.",
                ),
            ] {
                conn.execute(
                    "INSERT INTO outbox (to_id, text, handle, queued, allow_closed) VALUES (?1, ?2, ?3, ?4, 0)",
                    rusqlite::params![to, text, handle, "2026-12-18T00:01:00Z"],
                )
                .unwrap();
            }
        }
        let store = inspan::store::Store::open(dir.path()).unwrap();
        let rows = store.outbox_all().unwrap();
        assert_eq!(
            rows.len(),
            3,
            "site-root slug, browse URL, and ordinary reply survive; wrong-site, bare-key, and spent-card wakes delete: {rows:#?}"
        );
        assert_eq!(rows[0].handle, "m0");
        assert_eq!(rows[0].target_binding, Some(5));
        assert_eq!(rows[0].target_map.as_deref(), Some("acme.atlassian.net|PROJ-1"));
        assert!(rows[0].client_request_id.is_some());
        assert_eq!(rows[1].handle, "m1");
        assert_eq!(rows[1].target_binding, Some(3));
        assert_eq!(rows[1].target_map.as_deref(), Some("jira.acme.example/jira|PROJ-1"));
        assert!(rows[1].client_request_id.is_some());
        assert_eq!(rows[2].handle, "m3");
        assert_eq!(rows[2].target_binding, None);
        assert_eq!(rows[2].target_map, None);
    }

    // T4: Usage-limit move (Store::rebind) moving a held terminal wake to a fork does not duplicate on recovery.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-t4-old", MAP).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.fake.update("t-t4-old", json!({ "status": "running" }));
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        assert_eq!(h.app.store.outbox_all().unwrap().iter().filter(|o| o.map_terminal_seq == Some(1)).count(), 1);
        // Simulate Store::rebind (usage-limit move) from t-t4-old -> t-t4-fork while terminal wake is held.
        h.fake.put(inspan::fake::thread("t-t4-fork", "running", "2026-12-01T00:00:00Z"));
        let rebind = inspan::store::Rebind {
            old: "t-t4-old",
            new: "t-t4-fork",
            link: None,
            board: BOARD,
            pick: 0,
            card: None,
            summary: "moved",
            at: "2026-12-18T00:05:00Z",
        };
        assert!(h.app.store.rebind(&rebind).unwrap());
        // Recovery runs while the moved terminal row is still held in outbox -> must NOT enqueue a duplicate!
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(
            h.app.store.outbox_all().unwrap().iter().filter(|o| o.map_terminal_seq == Some(1)).count(),
            1,
            "usage-limit move must not duplicate held terminal map report: {:#?}",
            h.app.store.outbox_all().unwrap()
        );
    }

    // T2: Spent-card "No flow run" reply enters outbox bound with clientRequestId and drops on rejoin.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        let launch = h
            .app
            .wf
            .launch_ticket(serde_json::from_value(json!({ "issue": format!("{BASE}/browse/{MAP}") })).unwrap())
            .await
            .unwrap();
        let watcher = launch["thread"].as_str().unwrap().to_string();
        h.wf(
            &watcher,
            "join",
            json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": format!("{BASE}/browse/{MAP}") }),
        )
        .await;
        h.tick(1).await;
        h.fake.update(&watcher, json!({ "status": "running" }));
        // Complete PROJ-2 in Jira so the map offer card is spent; next flow pass closes it and queues bound wake.
        put(&h, "PROJ-2", &child_text(&[]), true);
        h.app.wf.flow_next().await.unwrap();
        let held = h.app.store.outbox_all().unwrap();
        assert!(
            held.iter().any(|o| o.to == watcher && o.target_binding.is_some() && o.client_request_id.is_some()),
            "spent-card reply must be queued with target_binding and client_request_id: {held:#?}"
        );
        // Rejoin watcher on OTHER-9 before delivery -> held spent-card wake is dropped on flush.
        h.wf(&watcher, "join", json!({ "parent": BOARD, "label": "OTHER-9", "role": "ticket", "issue": "OTHER-9" }))
            .await;
        h.fake.update(&watcher, json!({ "status": "idle" }));
        h.tick(1).await;
        assert!(
            watcher_msgs(&h, &watcher).iter().all(|m| !m.contains("No flow run for Jira map PROJ-1")),
            "held spent-card reply must drop after rejoin: {:#?}",
            watcher_msgs(&h, &watcher)
        );
        assert!(h.app.store.outbox_all().unwrap().is_empty());
    }

    // R6 + R7: Cancel with fresh full read keeps outside ambiguous references; cancel with stale ticket_epoch
    // does not confirm terminal Jira status and includes an incomplete-inventory notice.
    {
        let h = mapping(8, 2);
        put(&h, MAP, &format!("h2. Children\n* PROJ-2\n* [PROJ-88|{BASE}/browse/PROJ-99]\n"), false);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-r7-watch", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.app.wf.refresh_map_runs().await;
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        let msgs = watcher_msgs(&h, "t-r7-watch");
        let report = msgs.iter().find(|m| m.contains("was cancelled")).expect("cancel report");
        assert!(
            report.contains("PROJ-1 (ambiguous reference)"),
            "cancel report with fresh full read must preserve map-level ambiguity: {report}"
        );
    }
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        open_ticket(&h, "t-r6-watch", MAP).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        // Finish PROJ-2 (advances ticket_epoch) and cancel BEFORE any post-close refresh runs.
        finish(&h, &t2, "PROJ-2").await;
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        let msgs = watcher_msgs(&h, "t-r6-watch");
        let report = msgs.iter().find(|m| m.contains("was cancelled")).expect("cancel report");
        assert!(
            report.contains("PROJ-2: ticket closed (Jira status unverified")
                || report.contains("PROJ-2: ticket closed (Jira status unknown)"),
            "cancel with obsolete ticket_epoch must not confirm delivered/stalled: {report}"
        );
        assert!(
            report.contains("was not freshly read in full at cancel time"),
            "cancel without fresh full read must warn watcher to preview inventory: {report}"
        );
    }

    // R9: Durable board_tick recovery delivers an unheard terminal map report after restart with no active runs.
    {
        let mut h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        finish(&h, &t2, "PROJ-2").await;
        pick(&h).await;
        assert_eq!(runs(&h)[0]["state"], "done");
        // Open watcher and immediately restart before any pick runs -> board_tick recovers the unheard report.
        open_ticket(&h, "t-r9-watch", MAP).await;
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        let msgs = watcher_msgs(&h, "t-r9-watch");
        assert_eq!(
            msgs.iter().filter(|m| m.contains("Flow run run-1 finished for Jira map PROJ-1")).count(),
            1,
            "board_tick must durably recover unheard terminal map report after restart: {msgs:#?}"
        );
    }

    // R10: When a later replacement run has already ended, the earlier run's late report says it ended.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.app.wf.refresh_map_runs().await;
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        let p2 = preview(&h, MAP).await;
        result(&start(&h, MAP, &p2["membership"]).await);
        h.app.wf.run_set("run-2", RunAction::Cancel).await.unwrap();
        open_ticket(&h, "t-r10-watch", MAP).await;
        h.app.wf.board_tick().await.unwrap();
        let msgs = watcher_msgs(&h, "t-r10-watch");
        let report1 = msgs
            .iter()
            .find(|m| m.contains("Flow run run-1 for Jira map PROJ-1 was cancelled"))
            .expect("run-1 cancel report");
        assert!(
            report1.contains("a later flow run (run-2) for Jira map PROJ-1 has already ended (cancelled)"),
            "earlier report must distinguish an already-ended replacement run: {report1}"
        );
    }

    // R11: Bound map wakes send a persisted clientRequestId and reuse it identically on retry.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-r11-watch", MAP).await;
        h.fake.fault(Rule::on("t3_thread_send").call(1).fail(Failure::down("temporary T3 disconnect")));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let pending = h.app.store.outbox_all().unwrap();
        assert_eq!(pending.len(), 1, "failed first send must stay queued: {pending:#?}");
        let crid = pending[0].client_request_id.clone().expect("bound map wake must persist client_request_id");
        // Retry delivery via tick once thread is idle -> succeeds on call 2 with the exact persisted clientRequestId.
        h.fake.update("t-r11-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        assert!(h.app.store.outbox_all().unwrap().is_empty());
        let sends: Vec<Value> = h.fake.sent().into_iter().filter(|a| a["threadId"] == "t-r11-watch").collect();
        assert_eq!(sends.len(), 1, "expected delivered retry send: {sends:#?}");
        assert_eq!(sends[0]["clientRequestId"], json!(crid), "{sends:#?}");
    }
}

#[tokio::test]
async fn a_map_watcher_enforces_routing_moves_approvals_and_spent_wake_guards() {
    use inspan::flow_run::RunAction;

    // U2: Remapping a bare Jira key to a different site drops held site-A map wakes even with unchanged binding.
    {
        let mut h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        // Join with bare key PROJ-1 (which resolves to SITE under current config).
        h.fake.put(inspan::fake::thread("t-u2-watch", "running", "2026-12-01T00:00:00Z"));
        h.wf("t-u2-watch", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP })).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let pending = h.app.store.outbox_all().unwrap();
        assert_eq!(pending.len(), 1, "start wake must be held while running: {pending:#?}");
        assert_eq!(pending[0].target_map.as_deref(), Some("jira.acme.example/jira|PROJ-1"));
        // Remap bare PROJ keys to a different Jira site without changing the ticket's binding.
        h.config = Config::from_value(json!({
            "maxTicketsTotal": 8,
            "flow": { "maxTickets": 2, "launch": "ask" },
            "trackers": {
                "jira": { "PROJ": { "project": "p-widgets", "site": "other.atlassian.net" } },
                "sites": { "other.atlassian.net": { "cli": "jira-other", "config": "~/.config/.jira/other.yml" } }
            }
        }))
        .unwrap();
        h.reopen();
        h.fake.update("t-u2-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        assert!(h.app.store.outbox_all().unwrap().is_empty(), "wrong-site held map wake must be dropped");
        assert!(
            watcher_msgs(&h, "t-u2-watch").is_empty(),
            "site-A wake must not be delivered after bare key remapped to site-B: {:#?}",
            watcher_msgs(&h, "t-u2-watch")
        );
    }

    // U3 + U8: rebind_checked rejects a changed binding, and migrates FlowRun.map_notices to the fork on valid move.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-u8-old", MAP).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        // Close PROJ-2 without marking it Done in Jira -> emits a stalled decision for t-u8-old#1.
        h.wf(&t2, "send", json!({ "kind": "handoff", "body": "stopped early" })).await;
        h.tick(1).await;
        pick(&h).await;
        h.fake.update("t-u8-old", json!({ "status": "idle" }));
        h.tick(1).await;
        assert_eq!(
            watcher_msgs(&h, "t-u8-old").iter().filter(|m| m.contains("PROJ-2 (stalled)")).count(),
            1,
            "initial stall decision must be delivered once"
        );
        // Stale expected_binding is rejected without moving link or map_notices.
        h.fake.put(inspan::fake::thread("t-u8-fork", "idle", "2026-12-01T00:00:00Z"));
        let rebind = inspan::store::Rebind {
            old: "t-u8-old",
            new: "t-u8-fork",
            link: None,
            board: BOARD,
            pick: 0,
            card: None,
            summary: "moved",
            at: "2026-12-18T00:05:00Z",
        };
        assert!(h.app.store.rebind_checked(&rebind, Some(Some(99))).is_err());
        assert!(h.app.store.link_get("t-u8-old").unwrap().is_some());
        // Matching expected_binding moves link AND migrates map_notices from t-u8-old#1 -> t-u8-fork#1.
        assert!(h.app.store.rebind_checked(&rebind, Some(Some(1))).unwrap());
        pick(&h).await;
        h.tick(1).await;
        assert!(
            watcher_msgs(&h, "t-u8-fork").iter().all(|m| !m.contains("PROJ-2 (stalled)")),
            "migrated map_notices must prevent duplicate stall notice on fork: {:#?}",
            watcher_msgs(&h, "t-u8-fork")
        );
    }

    // U4 + U7: close_spent_run_card targets a rebound fork and aborts if an open run exists;
    // deliver_map_unheard for an ended run does not resolve a fresh offer card raised afterward.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        let launch = h
            .app
            .wf
            .launch_ticket(serde_json::from_value(json!({ "issue": format!("{BASE}/browse/{MAP}") })).unwrap())
            .await
            .unwrap();
        let watcher = launch["thread"].as_str().unwrap().to_string();
        h.wf(
            &watcher,
            "join",
            json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": format!("{BASE}/browse/{MAP}") }),
        )
        .await;
        h.tick(1).await;
        // Move the watcher + its open offer card to a fork via rebind, then mark PROJ-2 Done so the card is spent.
        h.fake.put(inspan::fake::thread("t-u4-fork", "idle", "2026-12-01T00:00:00Z"));
        let rebind = inspan::store::Rebind {
            old: &watcher,
            new: "t-u4-fork",
            link: None,
            board: BOARD,
            pick: 0,
            card: None,
            summary: "moved",
            at: "2026-12-18T00:05:00Z",
        };
        assert!(h.app.store.rebind_checked(&rebind, Some(Some(1))).unwrap());
        put(&h, "PROJ-2", &child_text(&[]), true);
        h.app.wf.flow_next().await.unwrap();
        assert_eq!(
            watcher_msgs(&h, "t-u4-fork").iter().filter(|m| m.contains("No flow run for Jira map PROJ-1")).count(),
            1,
            "spent-card reply must reach the rebound fork: {:#?}",
            watcher_msgs(&h, "t-u4-fork")
        );
    }
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        // Start and finish run-1 with NO watcher open so run-1 stays unheard.
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        finish(&h, &t2, "PROJ-2").await;
        pick(&h).await;
        assert_eq!(runs(&h)[0]["state"], "done");
        // Now add a new open child PROJ-3 and launch a watcher that raises a fresh offer card for PROJ-1.
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-3", &[]);
        let launch = h
            .app
            .wf
            .launch_ticket(serde_json::from_value(json!({ "issue": format!("{BASE}/browse/{MAP}") })).unwrap())
            .await
            .unwrap();
        let watcher = launch["thread"].as_str().unwrap().to_string();
        h.wf(
            &watcher,
            "join",
            json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": format!("{BASE}/browse/{MAP}") }),
        )
        .await;
        h.tick(1).await;
        let open_run_cards_before: usize = h.app.wf.cards().unwrap().into_iter().filter(|c| c.run.is_some()).count();
        assert_eq!(open_run_cards_before, 1, "fresh offer card must be open");
        // Delivering run-1's late finish report must NOT resolve the fresh offer card raised after run-1 ended.
        h.app.wf.board_tick().await.unwrap();
        let open_run_cards_after: usize = h.app.wf.cards().unwrap().into_iter().filter(|c| c.run.is_some()).count();
        assert_eq!(open_run_cards_after, 1, "deliver_map_unheard must not resolve a fresh offer card");
    }

    // U6: Start wake is durably queued inside flow_run_add_map and survives a restart before delivery.
    {
        let mut h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-u6-watch", MAP).await;
        h.tick(1).await;
        h.fake.update("t-u6-watch", json!({ "status": "running" }));
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        // Simulate process restart while start wake is still in outbox.
        assert_eq!(h.app.store.outbox_all().unwrap().len(), 1);
        h.reopen();
        h.fake.update("t-u6-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        assert_eq!(
            watcher_msgs(&h, "t-u6-watch")
                .iter()
                .filter(|m| m.contains("Flow run run-1 started for Jira map PROJ-1"))
                .count(),
            1,
            "durably queued start wake must deliver once after restart"
        );
    }

    // U5: A persisted map_refresh graph from approvals=1 does not claim a newly approved child (approvals=2)
    // "left the map" during planning or on cancel before its replacement graph is published.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-u5-watch", MAP).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.app.wf.refresh_map_runs().await;
        // Simulate a re-approval commit (approvals=2 adding PROJ-3) landing before its replacement graph publishes.
        h.app
            .store
            .flow_run_edit(1, false, |raw| {
                let mut v: Value = serde_json::from_str(raw)?;
                v["approvals"] = json!(2);
                v["jira"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({ "site": SITE, "key": "PROJ-3", "url": format!("{BASE}/browse/PROJ-3") }));
                Ok(Some(v.to_string()))
            })
            .unwrap();
        h.fake.update("t-u5-watch", json!({ "status": "idle" }));
        h.app.wf.reconcile().await.unwrap();
        h.tick(1).await;
        assert!(
            watcher_msgs(&h, "t-u5-watch").iter().all(|m| !m.contains("PROJ-3 (left the map)")),
            "stale approvals=1 graph must not report newly approved PROJ-3 as left the map: {:#?}",
            watcher_msgs(&h, "t-u5-watch")
        );
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        h.tick(1).await;
        let msgs = watcher_msgs(&h, "t-u5-watch");
        let report = msgs.iter().find(|m| m.contains("was cancelled")).expect("cancel report");
        assert!(
            !report.contains("PROJ-3: left the map in Jira"),
            "cancel with mismatched approvals must not falsely claim PROJ-3 left the map: {report}"
        );
        assert!(
            report.contains("was not freshly read in full at cancel time"),
            "cancel with mismatched approvals must mark inventory unverified: {report}"
        );
    }

    // V1: Legacy migration classifies truncated outbox wakes from full messages body and retires pruned truncated wakes.
    {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("store.db");
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE links (child TEXT PRIMARY KEY, parent TEXT NOT NULL, closed INTEGER NOT NULL, data TEXT NOT NULL);
                 CREATE TABLE messages (seq INTEGER PRIMARY KEY AUTOINCREMENT, from_id TEXT NOT NULL, to_id TEXT NOT NULL,
                   kind TEXT NOT NULL, body TEXT NOT NULL, at TEXT NOT NULL);
                 CREATE TABLE outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, to_id TEXT NOT NULL, text TEXT NOT NULL,
                   handle TEXT NOT NULL, queued TEXT NOT NULL, allow_closed INTEGER NOT NULL DEFAULT 0, adopted_from TEXT);
                 CREATE TABLE flow_runs (seq INTEGER PRIMARY KEY AUTOINCREMENT, data TEXT NOT NULL);",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO flow_runs (seq, data) VALUES (1, ?1)",
                rusqlite::params![
                    json!({
                        "target": {"kind": "map", "site": "acme.atlassian.net", "key": MAP},
                        "slots": 1, "state": "active",
                        "startedAt": "2026-12-18T00:00:00Z", "updatedAt": "2026-12-18T00:00:00Z"
                    })
                    .to_string()
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO links (child, parent, closed, data) VALUES (?1, ?2, 0, ?3)",
                rusqlite::params![
                    "t-v1",
                    BOARD,
                    json!({
                        "child": "t-v1", "parent": BOARD, "label": MAP, "role": "ticket",
                        "params": {"down": 45, "miss": 2, "stall": 240},
                        "opened": "2026-12-18T00:00:00Z", "lastUp": "2026-12-18T00:00:00Z",
                        "nudges": 0, "escalated": false, "reported": [], "unread": [],
                        "closed": false, "binding": 7, "issue": "acme.atlassian.net/PROJ-1"
                    })
                    .to_string()
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO messages (seq, from_id, to_id, kind, body, at) VALUES (10, ?1, ?2, 'reply', ?3, ?4)",
                rusqlite::params![
                    BOARD,
                    "t-v1",
                    "Flow run run-1 started for Jira map PROJ-1 over 1 child: PROJ-2.",
                    "2026-12-18T00:01:00Z"
                ],
            )
            .unwrap();
            // Truncated outbox text WITH full body in messages -> migrates to binding 7 + target_map.
            conn.execute(
                "INSERT INTO outbox (to_id, text, handle, queued, allow_closed) VALUES (?1, ?2, 'm10', ?3, 0)",
                rusqlite::params![
                    "t-v1",
                    "[inspan reply from=board msg=m10]\nFlow run run-1\n... (50 more chars; full: wf.show(\"m10\"))",
                    "2026-12-18T00:01:00Z"
                ],
            )
            .unwrap();
            // Truncated outbox text WITHOUT messages row -> retired (deleted).
            conn.execute(
                "INSERT INTO outbox (to_id, text, handle, queued, allow_closed) VALUES (?1, ?2, 'm11', ?3, 0)",
                rusqlite::params![
                    "t-v1",
                    "[inspan reply from=board msg=m11]\nFlow run run-1\n... (50 more chars; full: wf.show(\"m11\"))",
                    "2026-12-18T00:01:00Z"
                ],
            )
            .unwrap();
        }
        let store = inspan::store::Store::open(dir.path()).unwrap();
        let rows = store.outbox_all().unwrap();
        assert_eq!(rows.len(), 1, "m10 must migrate via full messages body, pruned truncated m11 deleted: {rows:#?}");
        assert_eq!(rows[0].handle, "m10");
        assert_eq!(rows[0].target_binding, Some(7));
        assert_eq!(rows[0].target_map.as_deref(), Some("acme.atlassian.net|PROJ-1"));
        assert!(rows[0].client_request_id.is_some());
    }

    // V3: rebind_checked refuses to overwrite a destination thread that already holds an open link.
    {
        let h = mapping(8, 2);
        open_ticket(&h, "t-v3-src", MAP).await;
        open_ticket(&h, "t-v3-dst", "OTHER-9").await;
        let rebind = inspan::store::Rebind {
            old: "t-v3-src",
            new: "t-v3-dst",
            link: None,
            board: BOARD,
            pick: 0,
            card: None,
            summary: "moved",
            at: "2026-12-18T00:05:00Z",
        };
        assert!(h.app.store.rebind_checked(&rebind, Some(Some(1))).is_err());
        assert_eq!(h.app.store.link_get("t-v3-dst").unwrap().unwrap().label, "OTHER-9");
        assert!(h.app.store.link_get("t-v3-src").unwrap().is_some());
    }

    // V4: Dropping a held decision wake on routing remap A -> B releases its mapNotices signature so B -> A replays it.
    {
        let mut h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        h.fake.put(inspan::fake::thread("t-v4-watch", "idle", "2026-12-01T00:00:00Z"));
        h.wf("t-v4-watch", "join", json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP })).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        h.fake.update("t-v4-watch", json!({ "status": "running" }));
        // Close PROJ-2 without marking Done -> stalled decision queues in outbox (held while running).
        h.wf(&t2, "send", json!({ "kind": "handoff", "body": "stopped" })).await;
        h.tick(1).await;
        pick(&h).await;
        assert!(h.app.store.outbox_all().unwrap().iter().any(|o| o.to == "t-v4-watch"));
        // Remap bare PROJ to site B -> flush drops the site A decision wake AND releases its pending signature.
        let orig_cfg = h.config.clone();
        h.config = Config::from_value(json!({
            "maxTicketsTotal": 8,
            "flow": { "maxTickets": 2, "launch": "ask" },
            "trackers": {
                "jira": { "PROJ": { "project": "p-widgets", "site": "other.atlassian.net" } },
                "sites": { "other.atlassian.net": { "cli": "jira-other", "config": "~/.config/.jira/other.yml" } }
            }
        }))
        .unwrap();
        h.reopen();
        h.fake.update("t-v4-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        assert!(h.app.store.outbox_all().unwrap().is_empty());
        assert!(watcher_msgs(&h, "t-v4-watch").iter().all(|m| !m.contains("PROJ-2 (stalled)")));
        // Restore site A routing -> next pick re-emits the stalled decision once!
        h.config = orig_cfg;
        h.reopen();
        pick(&h).await;
        h.tick(1).await;
        assert_eq!(
            watcher_msgs(&h, "t-v4-watch").iter().filter(|m| m.contains("PROJ-2 (stalled)")).count(),
            1,
            "dropped decision wake must release its signature so restoring routing delivers it once: {:#?}",
            watcher_msgs(&h, "t-v4-watch")
        );
    }

    // V5: Starting a map run retires any queued spent-card "No flow run" wake for that map.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        let launch = h
            .app
            .wf
            .launch_ticket(serde_json::from_value(json!({ "issue": format!("{BASE}/browse/{MAP}") })).unwrap())
            .await
            .unwrap();
        let watcher = launch["thread"].as_str().unwrap().to_string();
        h.wf(
            &watcher,
            "join",
            json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": format!("{BASE}/browse/{MAP}") }),
        )
        .await;
        h.tick(1).await;
        h.fake.update(&watcher, json!({ "status": "running" }));
        put(&h, "PROJ-2", &child_text(&[]), true);
        h.app.wf.flow_next().await.unwrap();
        assert!(
            h.app.store.outbox_all().unwrap().iter().any(|o| o.text.contains("No flow run for Jira map PROJ-1")),
            "spent-card wake must be held in outbox while watcher is running"
        );
        // Reopen PROJ-2 and start a new run -> flow_run_add_map retires the queued spent-card wake.
        put(&h, "PROJ-2", &child_text(&[]), false);
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        h.fake.update(&watcher, json!({ "status": "idle" }));
        h.tick(1).await;
        let msgs = watcher_msgs(&h, &watcher);
        assert!(
            msgs.iter().all(|m| !m.contains("No flow run for Jira map PROJ-1")),
            "starting a new map run must retire held spent-card wakes: {msgs:#?}"
        );
        assert!(
            msgs.iter().any(|m| m.contains("Flow run run-1 started for Jira map PROJ-1")),
            "watcher must receive the new start notice instead: {msgs:#?}"
        );
    }
}

#[tokio::test]
async fn a_map_watcher_handles_hand_dropped_departures_unsent_cancels_and_obsolete_decisions() {
    use inspan::flow_run::RunAction;

    // HeyDeer #1 + #3: Hand-dropped blocker reports "dropped from the run by hand (still open in Jira)",
    // and when that hand-dropped child leaves the map the watcher gets a `left the map` notice until re-approved.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        open_ticket(&h, "t-hd1-watch", MAP).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        h.wf(&t2, "send", json!({ "kind": "handoff", "body": "stalled" })).await;
        h.tick(1).await;
        pick(&h).await;
        // Drop PROJ-2 by hand while it remains open in Jira -> PROJ-3 gets hand-dropped blocker explanation.
        result(&h.exec(r#"async () => wf.flow.drop({ run: "run-1", child: "PROJ-2" })"#).await);
        h.fake.update("t-hd1-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        let msgs = watcher_msgs(&h, "t-hd1-watch");
        assert!(
            msgs.iter().any(|m| m.contains("PROJ-3 (blocker dropped)")
                && m.contains("dropped from the run by hand (still open in Jira)")),
            "hand-dropped blocker must not be misreported as dropped in Jira: {msgs:#?}"
        );
        // Remove hand-dropped PROJ-2 from Jira map and deliver PROJ-3 -> watcher must hear `left the map`.
        map(&h, &["PROJ-3"]);
        put(&h, "PROJ-3", &child_text(&[]), true);
        pick(&h).await;
        h.tick(1).await;
        let msgs = watcher_msgs(&h, "t-hd1-watch");
        assert!(
            msgs.iter().any(|m| m.contains("PROJ-2 (left the map)")),
            "departed hand-dropped child must emit `left the map` so watcher can seek re-approval: {msgs:#?}"
        );
        // Re-approve the new membership -> run finishes cleanly and stops asking for re-approval.
        let p2 = preview(&h, MAP).await;
        result(&start(&h, MAP, &p2["membership"]).await);
        pick(&h).await;
        h.tick(1).await;
        assert_eq!(runs(&h)[0]["state"], "done");
    }

    // HeyDeer #2: Cancellation distinguishes unsent reservation from a confirmed running ticket.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2", "PROJ-3"]);
        child(&h, "PROJ-2", &[]);
        child(&h, "PROJ-3", &["PROJ-2"]);
        open_ticket(&h, "t-hd2-watch", MAP).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        // Put an unsent reservation (intent.dispatched=false) on PROJ-3, then cancel.
        h.app
            .store
            .flow_run_edit(1, false, |raw| {
                let mut v: Value = serde_json::from_str(raw)?;
                v["jira"][1]["intent"] = json!({
                    "launchId": "lid-unsent",
                    "clientRequestId": "crid-unsent",
                    "at": "2026-12-18T00:02:00Z",
                    "dispatched": false
                });
                Ok(Some(v.to_string()))
            })
            .unwrap();
        h.app.wf.run_set("run-1", RunAction::Cancel).await.unwrap();
        h.fake.update("t-hd2-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        let msgs = watcher_msgs(&h, "t-hd2-watch");
        let report = msgs.iter().find(|m| m.contains("was cancelled")).expect("cancel report");
        assert!(
            report.contains("PROJ-3: not launched (unsent reservation cancelled before dispatch"),
            "unsent launch reservation must not be reported as a running ticket: {report}"
        );
    }

    // HeyDeer #4: Held decision notice is dropped instead of sent if resolved by retry before watcher goes idle.
    {
        let h = mapping(8, 2);
        map(&h, &["PROJ-2"]);
        child(&h, "PROJ-2", &[]);
        open_ticket(&h, "t-hd4-watch", MAP).await;
        h.tick(1).await;
        let p = preview(&h, MAP).await;
        result(&start(&h, MAP, &p["membership"]).await);
        let t2 = join(&h, "PROJ-2").await;
        h.fake.update("t-hd4-watch", json!({ "status": "running" }));
        // Stall PROJ-2 -> decision wake queues in outbox while watcher is running.
        h.wf(&t2, "send", json!({ "kind": "handoff", "body": "stalled" })).await;
        h.tick(1).await;
        pick(&h).await;
        assert!(
            h.app.store.outbox_all().unwrap().iter().any(|o| o.text.contains("PROJ-2 (stalled)")),
            "stall decision wake must be held in outbox"
        );
        // Operator retries PROJ-2 while watcher is still busy -> when watcher becomes idle, stale wake drops.
        result(&h.exec(r#"async () => wf.flow.retry({ run: "run-1", child: "PROJ-2" })"#).await);
        h.fake.update("t-hd4-watch", json!({ "status": "idle" }));
        h.tick(1).await;
        assert!(
            watcher_msgs(&h, "t-hd4-watch").iter().all(|m| !m.contains("PROJ-2 (stalled)")),
            "obsolete held decision wake must be dropped after retry: {:#?}",
            watcher_msgs(&h, "t-hd4-watch")
        );
        assert!(h.app.store.outbox_all().unwrap().is_empty());
    }
}

const ONE_PASTE_GITLAB_HOST: &str = "gitlab.acme.example";
const ONE_PASTE_GITLAB_PATH: &str = "acme/platform/widgets";
const ONE_PASTE_GITLAB_KEY: &str = "gitlab.acme.example/acme/platform/widgets";
const ONE_PASTE_PUBLISHING: &str = "Publishing: pr skill; passes: none configured";

fn one_paste_task_title(key: &str) -> &'static str {
    match key {
        "PROJ-2" => "Task A: Prepare schema",
        "PROJ-3" => "Task B: Add pipeline hook",
        "PROJ-4" => "Task C: Migrate storage",
        "PROJ-5" => "Task D: Wire ingest",
        "PROJ-6" => "Task E: Wire transform",
        "PROJ-7" => "Task F: Wire publish",
        "PROJ-8" => "Task G: Verify end-to-end flow",
        "PROJ-9" => "Task H: Cut over traffic",
        _ => panic!("unexpected synthetic task key: {key}"),
    }
}

fn one_paste_wiki_link(key: &str) -> String {
    format!("[{key}|{BASE}/browse/{key}]")
}

fn one_paste_map_description() -> String {
    let items: Vec<String> =
        EIGHT.iter().map(|k| format!("* {} - {}", one_paste_wiki_link(k), one_paste_task_title(k))).collect();
    format!("Coordinate the eight widgets rollout tasks.\n\nh2. Children\n{}\n", items.join("\n"))
}

fn one_paste_child_description(key: &str, blockers: &[&str]) -> String {
    let blocked_by = if blockers.is_empty() {
        "none".to_string()
    } else {
        blockers.iter().map(|b| one_paste_wiki_link(b)).collect::<Vec<_>>().join(", ")
    };
    format!(
        "Deliver {} in the mapped GitLab repository.\n\n\
         h2. Flow\n\
         * Parent: {}\n\
         * Blocked by: {blocked_by}\n\
         * Track: widgets-rollout\n\
         * Priority: medium\n",
        one_paste_task_title(key),
        one_paste_wiki_link(MAP),
    )
}

fn one_paste_put_task(h: &H, key: &str, summary: &str, description: &str, done: bool) {
    let (status, category) = if done { ("Done", "done") } else { ("To Do", "new") };
    let mut task = jira_issue(BASE, key, summary, status, category);
    task["fields"]["issuetype"] = json!({ "name": "Task" });
    task["fields"]["description"] = json!(description);
    h.jira.put(SITE, task);
}

fn one_paste_put_map(h: &H) {
    one_paste_put_task(h, MAP, "Map: Roll out widgets pipeline", &one_paste_map_description(), false);
    h.jira.put_backlinks(SITE, MAP, Vec::new());
}

fn one_paste_setup() -> H {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 16,
        "watcherIntervalSecs": 5,
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": {
            "jira": {
                "PROJ": {
                    "project": "p-widgets",
                    "site": SITE,
                    "terminal": { "delivered": ["Done"], "dropped": ["Won't Do"] }
                }
            },
            "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
        },
        "forges": {
            ONE_PASTE_GITLAB_HOST: { "kind": "gitlab" }
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    let home = h.dir.path().join("home");
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let delivery =
        json!({ "delivery": { "steps": [{ "id": "merge", "kind": "builtin", "gate": "always", "scope": "pr" }] } });
    let wf_cfg = home.join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(wf_cfg.parent().unwrap()).unwrap();
    std::fs::write(wf_cfg, delivery.to_string()).unwrap();
    let repo_path = repo.to_string_lossy().to_string();
    h.fake.set_projects(vec![project("p-widgets", &repo_path)]);
    h.remotes.set(&repo_path, &format!("https://{ONE_PASTE_GITLAB_HOST}/{ONE_PASTE_GITLAB_PATH}.git"));

    one_paste_put_map(&h);
    for key in EIGHT {
        let blockers = blockers_of(key);
        one_paste_put_task(&h, key, one_paste_task_title(key), &one_paste_child_description(key, &blockers), false);
    }
    h
}

fn one_paste_child_launches(h: &H) -> Vec<String> {
    launched(h).into_iter().filter(|k| k != MAP).collect()
}

async fn one_paste_join_launched_child(h: &H, key: &str) -> String {
    let all = h.fake.launched();
    let at = all
        .iter()
        .rposition(|l| l["title"].as_str().unwrap_or_default().starts_with(&format!("{key}:")))
        .unwrap_or_else(|| panic!("{key} never launched: {all:#?}"));
    let thread = format!("launch:{}", at + 1);
    let brief = all[at]["message"].as_str().expect("launch brief");
    assert!(brief.contains(&format!("{BASE}/browse/{key}")), "{brief}");
    assert!(brief.contains(&format!("parentIssue: \"{BASE}/browse/{MAP}\"")), "{brief}");
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).expect("join call in brief");
    let out = h.exec_as(&thread, join_call).await;
    result(&out);
    thread
}

async fn one_paste_deliver_gitlab_and_jira_done(
    s: &crate::board::Srv,
    csrf: &str,
    ticket_thread: &str,
    key: &str,
    mr_iid: u64,
) {
    let issue_url = format!("{BASE}/browse/{key}");
    let map_url = format!("{BASE}/browse/{MAP}");
    let worker_id = format!("mcp:worker-{key}");
    let mut worker_thread = inspan::fake::thread(&worker_id, "idle", T0);
    worker_thread["projectId"] = json!("p-widgets");
    s.h.fake.put(worker_thread);

    let opened_child =
        s.h.wf(
            ticket_thread,
            "openChild",
            json!({
                "role": "worker",
                "label": format!("{key} PR 1/1"),
                "issue": issue_url,
                "parentIssue": map_url,
                "part": "1/1",
                "pr": { "format": "pr", "method": "squash" }
            }),
        )
        .await;
    let worker_join = opened_child["brief"]
        .as_str()
        .expect("worker brief")
        .lines()
        .find(|l| l.starts_with("async () =>"))
        .expect("worker join call");
    result(&s.h.exec_as(&worker_id, worker_join).await);

    let head = format!("{mr_iid:040x}");
    let mr_url = format!("https://{ONE_PASTE_GITLAB_HOST}/{ONE_PASTE_GITLAB_PATH}/-/merge_requests/{mr_iid}");
    let mr_body = format!(
        "## Summary\n\n```text\n{key}\n  gitlab mr !{mr_iid}\n```\n\n\
         ## Evidence\n\n- **Before:** none\n  **After:** green\n\n\
         ## Merge Danger\n\n**Door:** two-way\n\n**Blast Radius:** widgets\n\n\
         Refs {issue_url} {map_url}\n"
    );
    let mut mr = inspan::fake::gitlab_mr(&head, "mergeable");
    mr["description"] = json!(mr_body);
    s.h.gitlab.set_mr(ONE_PASTE_GITLAB_HOST, ONE_PASTE_GITLAB_PATH, mr_iid, mr);
    s.h.gitlab.set_files(ONE_PASTE_GITLAB_HOST, ONE_PASTE_GITLAB_PATH, mr_iid, &["src/lib.rs"]);
    s.h.gitlab.set_pipeline(ONE_PASTE_GITLAB_HOST, ONE_PASTE_GITLAB_PATH, mr_iid, "success");

    let opened =
        s.h.wf(
            &worker_id,
            "pr",
            json!({
                "event": "opened",
                "repo": mr_url,
                "head": head,
                "publishing": ONE_PASTE_PUBLISHING,
                "checks": "pending"
            }),
        )
        .await;
    assert_eq!(opened["status"], "open", "{key} opened: {opened:#}");

    let ready =
        s.h.wf(&worker_id, "pr", json!({ "event": "ready", "repo": ONE_PASTE_GITLAB_KEY, "pr": mr_iid, "head": head }))
            .await;
    assert_eq!(ready["status"], "gated", "{key} ready: {ready:#}");
    let merge_card = ready["card"].as_str().expect("merge card id").to_string();

    let merged =
        s.post(&format!("/api/cards/{merge_card}/answer"), json!({ "text": "merge" }), Some(csrf), Some(&s.base)).await;
    assert_eq!(merged.status(), 200);
    let merged_body: Value = merged.json().await.unwrap();
    assert_eq!(merged_body["merge"]["status"], "merged", "{key} merge: {merged_body:#}");
    assert_eq!(s.h.gitlab.mr(ONE_PASTE_GITLAB_HOST, ONE_PASTE_GITLAB_PATH, mr_iid)["state"], "merged");
    let worker_msgs = watcher_msgs(&s.h, &worker_id);
    assert!(
        worker_msgs.iter().any(|m| m.contains(&format!("Merged #{mr_iid}")) && m.contains("Hand off.")),
        "{key} worker must hear merge handoff: {worker_msgs:#?}"
    );

    s.h.wf(&worker_id, "send", json!({ "kind": "handoff", "body": format!("merged {mr_url}") })).await;
    let blockers = blockers_of(key);
    one_paste_put_task(&s.h, key, one_paste_task_title(key), &one_paste_child_description(key, &blockers), true);
}

async fn one_paste_handoff_ticket(s: &crate::board::Srv, ticket_thread: &str, key: &str, mr_iid: u64) {
    s.h.wf(ticket_thread, "send", json!({ "kind": "handoff", "body": format!("delivered {key} via !{mr_iid}") })).await;
}

fn assert_eight_child_preview_and_edges(p: &Value) {
    let [a, b, c, d, e, f, g, h_key] = EIGHT;
    assert_eq!(
        p["target"],
        json!({ "kind": "jiraMap", "site": SITE, "key": MAP, "url": format!("{BASE}/browse/{MAP}") }),
        "{p:#}"
    );
    assert_eq!((&p["verdict"], &p["membershipConfirmed"]), (&json!("complete"), &json!(true)), "{p:#}");
    assert_eq!((&p["children"], &p["slots"], &p["free"]), (&json!(8), &json!(2), &json!(2)), "{p:#}");
    assert_eq!(keys(&p["start"]), [a, b], "{p:#}");
    assert_eq!(keys(&p["wait"]), [c, d, e, f, g, h_key], "{p:#}");
    assert_eq!((&p["skipped"], &p["problems"]), (&json!([]), &json!([])), "{p:#}");

    let expected_edges: [(&str, &[&str]); 6] =
        [(c, &[a]), (d, &[b]), (e, &[b]), (f, &[b]), (g, &[d, e, f]), (h_key, &[g])];
    let mut edge_count = 0usize;
    for (child_key, expected_on) in expected_edges {
        let row = entry(p, "wait", child_key);
        let actual_on: Vec<&str> = row["on"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(actual_on, expected_on, "edge mismatch for {child_key}: {p:#}");
        assert_eq!(row["status"], "waiting", "{row:#}");
        assert_eq!(row["why"], format!("Waits on {}", expected_on.join(", ")), "{row:#}");
        edge_count += actual_on.len();
    }
    assert_eq!(edge_count, 8, "preview must report exactly eight dependency edges: {p:#}");
}

async fn prove_one_paste_jira_map_run(paste: &str, approve_via_run_dialog: bool) {
    let [a, b, c, d, e, f, g, h_key] = EIGHT;
    let s = crate::board::start(one_paste_setup()).await;
    let csrf = s.csrf();

    // 1. Real Launch with a single pasted Jira key or browse URL.
    let launch_resp = s.post("/api/launch", json!({ "issues": [paste] }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(launch_resp.status(), 200);
    let launch_body: Value = launch_resp.json().await.unwrap();
    let res = &launch_body["results"][0];
    assert_eq!(res["ok"], true, "{launch_body:#}");
    let offer_preview = &res["epicRun"]["preview"];
    assert_eight_child_preview_and_edges(offer_preview);
    assert_eq!(launched(&s.h), [MAP], "Launch must start only the map watcher before approval");
    assert!(one_paste_child_launches(&s.h).is_empty(), "no child may launch before approval");

    // Confirm POST /api/flow/runs/preview produces the exact same target, membership and 8-edge plan.
    let dialog_preview: Value = s
        .post("/api/flow/runs/preview", json!({ "epic": paste, "slots": 2 }), Some(&csrf), Some(&s.base))
        .await
        .json()
        .await
        .unwrap();
    assert_eight_child_preview_and_edges(&dialog_preview);
    assert_eq!(offer_preview["membership"], dialog_preview["membership"]);

    // Watcher thread joins from its real Launch brief and settles to idle while waiting on approval.
    let watcher = res["thread"].as_str().expect("watcher thread").to_string();
    let watcher_brief = s.h.fake.launched()[0]["message"].as_str().expect("watcher brief").to_string();
    assert!(watcher_brief.contains("Jira map with child issues"), "{watcher_brief}");
    let watcher_join = watcher_brief.lines().find(|l| l.starts_with("async () =>")).expect("watcher join");
    result(&s.h.exec_as(&watcher, watcher_join).await);
    s.h.fake.update(&watcher, json!({ "status": "idle" }));

    let cards = s.h.app.wf.cards().unwrap();
    assert_eq!(cards.len(), 1, "{cards:?}");
    let offer_card = cards[0].clone();
    assert_eq!(offer_card.options, vec!["start run", "split serially"]);
    let rc = offer_card.run.as_ref().expect("offer card run metadata");
    assert_eq!(rc.site.as_deref(), Some(SITE));
    assert_eq!(rc.key.as_deref(), Some(MAP));
    assert_eq!(rc.membership.as_deref(), offer_preview["membership"].as_str());
    assert!(runs(&s.h).is_empty(), "no map run may exist before approval");
    assert!(one_paste_child_launches(&s.h).is_empty(), "joining the watcher must not launch children before approval");

    // 2. Approve the run with 2 slots: only A and B launch.
    if approve_via_run_dialog {
        let start_resp = s
            .post(
                "/api/flow/runs",
                json!({
                    "epic": paste,
                    "slots": 2,
                    "membership": dialog_preview["membership"],
                    "card": offer_card.id,
                    "at": offer_card.at,
                }),
                Some(&csrf),
                Some(&s.base),
            )
            .await;
        assert_eq!(start_resp.status(), 200);
    } else {
        let ans = s
            .post(
                &format!("/api/cards/{}/answer", offer_card.id),
                json!({ "text": "start run" }),
                Some(&csrf),
                Some(&s.base),
            )
            .await;
        assert_eq!(ans.status(), 200);
    }
    s.h.tick(1).await;
    assert!(s.h.app.wf.cards().unwrap().is_empty(), "offer card must resolve after approval");
    assert_eq!(one_paste_child_launches(&s.h), [a, b], "only A and B start after approval with two slots");
    let start_msgs = watcher_msgs(&s.h, &watcher);
    assert!(
        start_msgs.iter().any(|m| m.contains("Flow run run-1 started for Jira map PROJ-1 over 8 children")),
        "watcher must receive start notice: {start_msgs:#?}"
    );

    let ta = one_paste_join_launched_child(&s.h, a).await;
    let tb = one_paste_join_launched_child(&s.h, b).await;
    pick(&s.h).await;
    assert_eq!(one_paste_child_launches(&s.h), [a, b], "C waits for A and D/E/F wait for B");

    // 3. Complete B first via fake GitLab delivery. While B's ticket is still open, D/E/F must wait.
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &tb, b, 1).await;
    pick(&s.h).await;
    assert_eq!(one_paste_child_launches(&s.h), [a, b], "D/E/F must wait until B's board ticket closes");
    one_paste_handoff_ticket(&s, &tb, b, 1).await;
    pick(&s.h).await;
    assert_eq!(one_paste_child_launches(&s.h), [a, b, d], "D takes B's freed slot while A still runs");

    let run = s.get("/api/flow/runs").await["runs"][0].clone();
    assert_eq!(child_of(&run, a)["status"], "running");
    assert_eq!(child_of(&run, b)["status"], "done");
    assert_eq!(child_of(&run, c)["status"], "waiting");
    assert_eq!(child_of(&run, c)["on"], json!([a]));
    assert_eq!(child_of(&run, d)["status"], "running");
    for k in [e, f] {
        assert_eq!(child_of(&run, k)["status"], "ready");
        assert_eq!(child_of(&run, k)["why"], "Waits for a free run slot");
    }
    assert_eq!(child_of(&run, g)["on"], json!([d, e, f]));
    assert_eq!(child_of(&run, h_key)["on"], json!([g]));

    // 4. Finish D while A still runs -> E takes the free slot while C still waits for A.
    let td = one_paste_join_launched_child(&s.h, d).await;
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &td, d, 2).await;
    one_paste_handoff_ticket(&s, &td, d, 2).await;
    pick(&s.h).await;
    assert_eq!(one_paste_child_launches(&s.h), [a, b, d, e], "E takes D's freed slot while A still runs");
    let te = one_paste_join_launched_child(&s.h, e).await;

    // 5. Restart Inspan mid-run: active state persists and no child launches twice.
    let s = s.restart().await;
    let csrf = s.csrf();
    let after_restart = s.get("/api/flow/runs").await["runs"][0].clone();
    assert_eq!(after_restart["state"], "active", "{after_restart:#}");
    assert_eq!(child_of(&after_restart, a)["status"], "running", "{after_restart:#}");
    assert_eq!(child_of(&after_restart, e)["status"], "running", "{after_restart:#}");
    assert_eq!(child_of(&after_restart, f)["status"], "ready", "{after_restart:#}");
    assert_eq!(one_paste_child_launches(&s.h), [a, b, d, e], "restart must not duplicate any launch");

    // Drive the post-restart denied refresh (HTTP 403) and restoration through the production watcher loop.
    s.h.jira.answer(SITE, MAP, inspan::jira::Fetched::Status(403));
    s.h.jira.answer_page(SITE, None, inspan::jira::Fetched::Status(403));
    tokio::time::pause();
    let watching = inspan::watcher::spawn(s.h.app.clone());
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let cleared =
                s.h.app
                    .store
                    .map_refresh_get(1)
                    .unwrap()
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                    .is_some_and(|v| v.get("graph").is_none() || v["graph"].is_null());
            if cleared {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("production watcher must clear the persisted graph on a denied refresh");

    // Finish E to free a slot while access stays denied: observe two consecutive post-handoff watcher passes
    // (because lastPass is recorded before board_tick/dispatch) so a complete denied dispatch pass finishes
    // with 403 still installed before restoring access.
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &te, e, 3).await;
    one_paste_handoff_ticket(&s, &te, e, 3).await;
    for pass_min in [2, 3] {
        let pass_at = at(pass_min);
        s.h.clock.set(&pass_at);
        tokio::time::advance(std::time::Duration::from_secs(6)).await;
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while s.h.app.health()["watcher"]["lastPass"] != json!(pass_at) {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await
        .expect("production watcher must finish a post-handoff pass while Jira access is denied");
    }
    assert_eq!(runs(&s.h)[0]["state"], "active", "denied refresh must never finish the run prematurely");
    assert_eq!(one_paste_child_launches(&s.h), [a, b, d, e], "denied refresh must not launch F");
    assert!(
        watcher_msgs(&s.h, &watcher).iter().all(|m| !m.contains("Flow run run-1 finished")),
        "watcher must not hear premature finish while refresh is denied"
    );

    // Restore Jira access and let the production watcher schedule the next refresh and launch F on its own.
    one_paste_put_map(&s.h);
    s.h.jira.forget_page_answers(SITE);
    tokio::time::advance(std::time::Duration::from_secs(65)).await;
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while one_paste_child_launches(&s.h).len() < 5 {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("production watcher must refresh Jira and launch F after access is restored");
    watching.abort();
    let _ = watching.await;
    tokio::time::resume();

    assert_eq!(one_paste_child_launches(&s.h), [a, b, d, e, f], "restored access launches F into the free slot");
    let while_f = s.get("/api/flow/runs").await["runs"][0].clone();
    assert_eq!(child_of(&while_f, g)["status"], "waiting", "G waits for F even after D and E finish: {while_f:#}");
    assert_eq!(child_of(&while_f, g)["on"], json!([f]), "{while_f:#}");
    assert_eq!(child_of(&while_f, c)["status"], "waiting", "{while_f:#}");
    assert_eq!(child_of(&while_f, c)["on"], json!([a]), "{while_f:#}");

    // 6. Finish F while A still runs -> G starts once D, E and F are all delivered; H still waits for G.
    let tf = one_paste_join_launched_child(&s.h, f).await;
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &tf, f, 4).await;
    one_paste_handoff_ticket(&s, &tf, f, 4).await;
    pick(&s.h).await;
    assert_eq!(
        one_paste_child_launches(&s.h),
        [a, b, d, e, f, g],
        "G starts once D, E and F are all done while C still waits for A"
    );
    let while_g = s.get("/api/flow/runs").await["runs"][0].clone();
    assert_eq!(child_of(&while_g, h_key)["status"], "waiting", "H waits for G: {while_g:#}");
    assert_eq!(child_of(&while_g, h_key)["on"], json!([g]), "{while_g:#}");
    assert_eq!(child_of(&while_g, c)["status"], "waiting", "{while_g:#}");
    let tg = one_paste_join_launched_child(&s.h, g).await;

    // 7. Finish A -> C starts into A's freed slot while G still runs and H waits for G.
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &ta, a, 5).await;
    one_paste_handoff_ticket(&s, &ta, a, 5).await;
    pick(&s.h).await;
    assert_eq!(one_paste_child_launches(&s.h), [a, b, d, e, f, g, c], "C starts once A finishes");
    let tc = one_paste_join_launched_child(&s.h, c).await;

    // 8. Finish G -> H starts into G's freed slot while C still runs.
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &tg, g, 6).await;
    one_paste_handoff_ticket(&s, &tg, g, 6).await;
    pick(&s.h).await;
    assert_eq!(one_paste_child_launches(&s.h), [a, b, d, e, f, g, c, h_key], "H starts once G finishes");
    let th = one_paste_join_launched_child(&s.h, h_key).await;

    // 9. Finish C with H still open -> no premature completion.
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &tc, c, 7).await;
    one_paste_handoff_ticket(&s, &tc, c, 7).await;
    pick(&s.h).await;
    s.h.tick(1).await;
    assert_eq!(runs(&s.h)[0]["state"], "active", "map run stays open while H is still running");
    assert!(
        watcher_msgs(&s.h, &watcher).iter().all(|m| !m.contains("Flow run run-1 finished")),
        "no final watcher report while H is still open"
    );

    // 10. Deliver H -> prove completion waits for a fresh read begun AFTER H's board ticket closes.
    one_paste_deliver_gitlab_and_jira_done(&s, &csrf, &th, h_key, 8).await;
    pick(&s.h).await;
    s.h.tick(1).await;
    assert_eq!(runs(&s.h)[0]["state"], "active", "run must stay active while H's board ticket is still open");
    assert!(
        watcher_msgs(&s.h, &watcher).iter().all(|m| !m.contains("Flow run run-1 finished")),
        "no final watcher report while H's board ticket is still open"
    );

    // Close H's ticket without refreshing yet: pre-close read must NOT finish the run.
    one_paste_handoff_ticket(&s, &th, h_key, 8).await;
    s.h.app.wf.reconcile().await.unwrap();
    s.h.tick(1).await;
    assert_eq!(
        runs(&s.h)[0]["state"],
        "active",
        "a pre-close read must not finish the run on H's handoff before a post-close refresh"
    );
    assert!(
        watcher_msgs(&s.h, &watcher).iter().all(|m| !m.contains("Flow run run-1 finished")),
        "no final watcher report before a post-close refresh"
    );

    // Post-close refresh completes the run and delivers one final report linking all eight outcomes.
    pick(&s.h).await;
    s.h.tick(1).await;

    assert_eq!(runs(&s.h)[0]["state"], "done", "{:#?}", runs(&s.h));
    let final_launches = one_paste_child_launches(&s.h);
    assert_eq!(final_launches.len(), 8, "exactly eight child launches total: {final_launches:?}");
    for key in EIGHT {
        assert_eq!(
            final_launches.iter().filter(|k| k.as_str() == key).count(),
            1,
            "{key} must launch exactly once across restart: {final_launches:?}"
        );
    }
    for iid in 1..=8 {
        assert_eq!(s.h.gitlab.mr(ONE_PASTE_GITLAB_HOST, ONE_PASTE_GITLAB_PATH, iid)["state"], "merged");
    }
    assert_no_github_writes(&s.h);

    let board_done = s.get("/api/flow/runs").await["runs"][0].clone();
    assert_eq!(board_done["state"], "done", "{board_done:#}");
    assert_eq!(board_done["progress"]["done"], 8, "{board_done:#}");
    for key in EIGHT {
        let row = child_of(&board_done, key);
        assert_eq!(row["status"], "done", "{row:#}");
        assert_eq!(row["url"], format!("{BASE}/browse/{key}"), "{row:#}");
    }

    let msgs = watcher_msgs(&s.h, &watcher);
    assert!(
        msgs.iter().all(|m| !m.contains("needs a decision") && !m.contains("need a decision")),
        "clean run must emit no spurious decision notices: {msgs:#?}"
    );
    let reports: Vec<&String> =
        msgs.iter().filter(|m| m.contains("Flow run run-1 finished for Jira map PROJ-1")).collect();
    assert_eq!(reports.len(), 1, "watcher must receive the final report exactly once: {msgs:#?}");
    let report = reports[0];
    for key in EIGHT {
        let expected = format!("- {key}: delivered in Jira (Done) - {BASE}/browse/{key}");
        assert!(report.contains(&expected), "final watcher report must link {key}'s outcome ({expected}): {report}");
    }
}

#[tokio::test]
async fn a_one_paste_jira_map_run_by_key_completes_eight_children_across_restart_and_denied_refresh() {
    prove_one_paste_jira_map_run(MAP, false).await;
}

#[tokio::test]
async fn a_one_paste_jira_map_run_by_url_completes_eight_children_across_restart_and_denied_refresh() {
    prove_one_paste_jira_map_run(&format!("{BASE}/browse/{MAP}"), true).await;
}

#[tokio::test]
async fn a_capped_map_finish_report_returns_every_linked_outcome_through_wf_show() {
    // Use 180 children on a long supported Jira context path so the full finish report exceeds both
    // replyCap (wake truncation) and App::execute's 24,000-byte output cap.
    let long_site = "jira.acme.example/enterprise/platform/engineering/tracker/service/jira";
    let long_base = format!("https://{long_site}");
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 30,
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": {
            "jira": { "PROJ": { "project": "p-widgets", "site": long_site } },
            "sites": { long_site: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);

    let keys_owned: Vec<String> = (2..=181).map(|n| format!("PROJ-{n}")).collect();
    let child_keys: Vec<&str> = keys_owned.iter().map(String::as_str).collect();
    let put_long = |key: &str, desc: &str, done: bool| {
        let (status, cat) = if done { ("Done 🚀", "done") } else { ("To Do", "new") };
        let mut issue = jira_issue(&long_base, key, &format!("Ticket {key}"), status, cat);
        issue["fields"]["description"] = json!(desc);
        h.jira.put(long_site, issue);
    };
    let map_desc =
        format!("h2. Children\n{}\n", child_keys.iter().map(|k| format!("* {k}")).collect::<Vec<_>>().join("\n"));
    put_long(MAP, &map_desc, false);
    h.jira.put_backlinks(long_site, MAP, Vec::new());
    for &key in &child_keys {
        put_long(key, &child_text(&[]), false);
    }
    open_ticket(&h, "t-cap-watcher", MAP).await;
    h.fake.update("t-cap-watcher", json!({ "status": "idle" }));

    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let t2 = join(&h, "PROJ-2").await;
    let t3 = join(&h, "PROJ-3").await;
    for &key in &child_keys {
        put_long(key, &child_text(&[]), true);
    }
    h.wf(&t2, "send", json!({ "kind": "handoff", "body": "done" })).await;
    h.wf(&t3, "send", json!({ "kind": "handoff", "body": "done" })).await;
    pick(&h).await;
    h.tick(1).await;

    assert_eq!(runs(&h)[0]["state"], "done", "{:#?}", runs(&h));
    assert!(h.app.store.outbox_all().unwrap().is_empty(), "T3 accepted and acknowledged the finish wake");
    let msgs = watcher_msgs(&h, "t-cap-watcher");
    let wake = msgs
        .iter()
        .find(|m| m.contains("Flow run run-1 finished for Jira map PROJ-1"))
        .expect("finish wake for capped 180-child report");
    assert!(wake.contains("full: wf.show(\""), "180 linked outcomes must exceed default replyCap: {wake}");
    let after = wake.split_once("full: wf.show(\"").unwrap().1;
    let handle = after.split_once("\")").unwrap().0;

    // Capture the exact pre-prune full report body directly from store before simulating post-acceptance pruning.
    let expected_full = h.app.store.msg_get(handle).unwrap().expect("stored report before prune").body;
    assert!(
        expected_full.len() > 24_000,
        "fixture must exceed execute's 24,000-byte output cap, got {} bytes",
        expected_full.len()
    );

    // Prune past KEEP_MESSAGES after T3 has already acknowledged the wake so messages table drops the row.
    for i in 0..5100 {
        h.app.store.msg_new("other", BOARD, "event", "tick", &format!("2026-12-18T01:00:{:02}Z", i % 60)).unwrap();
    }
    assert!(
        h.app.store.msg_get(handle).unwrap().is_none(),
        "messages table must have pruned {handle} after T3 acknowledgement"
    );

    // Fetching the full body whole through App::execute must demonstrably truncate at the 24,000-byte cap.
    let whole_out = h.exec_as("t-cap-watcher", &format!("async () => (await wf.show({handle:?})).body")).await;
    assert!(!whole_out.is_error, "{}", whole_out.text);
    assert!(
        !whole_out.text.contains(&format!("- PROJ-181: delivered in Jira (Done 🚀) - {long_base}/browse/PROJ-181")),
        "whole execute fetch must demonstrate truncation past 24,000 bytes: len={}",
        whole_out.text.len()
    );

    // Recover the entire report byte for byte using the documented Unicode code-point pagination through execute.
    let mut recovered = String::new();
    let mut offset = 0usize;
    loop {
        let code = format!(
            "async () => {{ \
               const chars = Array.from((await wf.show({handle:?})).body); \
               return {{ total: chars.length, chunk: chars.slice({offset}, {end}).join('') }}; \
             }}",
            end = offset + 3000
        );
        let page = result(&h.exec_as("t-cap-watcher", &code).await);
        let chunk = page["chunk"].as_str().expect("chunk str");
        recovered.push_str(chunk);
        offset += chunk.chars().count();
        if offset >= page["total"].as_u64().expect("total code points") as usize || chunk.is_empty() {
            break;
        }
    }
    assert_eq!(recovered, expected_full, "documented pagination must recover pruned terminal report byte for byte");
    for &key in &child_keys {
        let expected = format!("- {key}: delivered in Jira (Done 🚀) - {long_base}/browse/{key}");
        assert!(recovered.contains(&expected), "recovered report must include {expected}");
    }
}

#[tokio::test]
async fn a_pre_upgrade_queued_terminal_report_survives_ack_and_pruning() {
    let mut h = mapping(30, 2);
    put(&h, MAP, "h2. Children\n* PROJ-2\n", false);
    h.jira.put_backlinks(SITE, MAP, Vec::new());
    put(&h, "PROJ-2", &child_text(&[]), false);
    open_ticket(&h, "t-pre-watcher", MAP).await;
    h.fake.update("t-pre-watcher", json!({ "status": "idle" }));

    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let t2 = join(&h, "PROJ-2").await;
    put(&h, "PROJ-2", &child_text(&[]), true);
    h.wf(&t2, "send", json!({ "kind": "handoff", "body": "done" })).await;
    pick(&h).await;
    h.tick(1).await;
    assert_eq!(runs(&h)[0]["state"], "done");
    assert!(h.app.store.outbox_all().unwrap().is_empty());

    // Simulate a terminal report that was already queued before upgrading (empty mapReportHandles,
    // original full body in messages, outbox row bound to the watcher with map_terminal_seq = 1).
    let pre_body = "Flow run run-1 finished for Jira map PROJ-1: pre-upgrade queued body.\n\
                    - PROJ-2: delivered in Jira (Done)";
    let pre_handle = h.app.store.msg_new(BOARD, "t-pre-watcher", "reply", pre_body, "2026-12-18T00:10:00Z").unwrap();
    let binding = h.app.store.link_get("t-pre-watcher").unwrap().expect("watcher link").binding;
    {
        let conn = rusqlite::Connection::open(h.dir.path().join(inspan::platform::STORE_FILE)).unwrap();
        let raw: String = conn.query_row("SELECT data FROM flow_runs WHERE seq = 1", [], |r| r.get(0)).unwrap();
        let mut val: Value = serde_json::from_str(&raw).unwrap();
        val.as_object_mut().unwrap().remove("mapReportHandles");
        val.as_object_mut().unwrap().insert("unheard".into(), json!(true));
        conn.execute("UPDATE flow_runs SET data = ?1 WHERE seq = 1", [serde_json::to_string(&val).unwrap()]).unwrap();
        conn.execute(
            "INSERT INTO outbox (to_id, text, handle, queued, allow_closed, target_binding, target_map, \
             client_request_id, map_terminal_seq) \
             VALUES ('t-pre-watcher', ?1, ?2, '2026-12-18T00:10:00Z', 0, ?3, ?4, ?5, 1)",
            rusqlite::params![
                format!(
                    "[inspan reply from=board msg={pre_handle}]\ncapped\n\
                     ... (100 more chars; full: wf.show(\"{pre_handle}\"))"
                ),
                pre_handle,
                binding,
                format!("{SITE}|{MAP}"),
                format!("inspan-outbox-{pre_handle}-preupgrade")
            ],
        )
        .unwrap();
    }

    // Reopen on the upgraded store, deliver and acknowledge via flush_outbox, then prune messages past KEEP_MESSAGES.
    h.reopen();
    assert_eq!(h.app.store.outbox_all().unwrap().len(), 1);
    h.tick(1).await;
    assert!(
        h.app.store.outbox_all().unwrap().is_empty(),
        "upgraded flush_outbox must deliver and ack pre-upgrade wake"
    );
    assert!(
        watcher_msgs(&h, "t-pre-watcher").iter().any(|m| m.contains(&format!("full: wf.show(\"{pre_handle}\")"))),
        "pre-upgrade wake must be delivered to watcher before acknowledgement"
    );
    for i in 0..5100 {
        h.app.store.msg_new("other", BOARD, "event", "tick", &format!("2026-12-18T02:00:{:02}Z", i % 60)).unwrap();
    }
    assert!(h.app.store.msg_get(&pre_handle).unwrap().is_none(), "messages row must be pruned after ack");

    let shown = result(&h.exec_as("t-pre-watcher", &format!("async () => await wf.show({pre_handle:?})")).await);
    assert_eq!(
        shown["body"].as_str(),
        Some(pre_body),
        "pre-upgrade queued terminal report must keep its original body after ack and pruning: {shown:#}"
    );
}

fn blocking(h: &H, key: &str, blocks: &str, done: bool) {
    let (status, category) = if done { ("Done", "done") } else { ("To Do", "new") };
    let mut a = issue(key, &child_text(&[]), status, category);
    a["fields"]["issuelinks"] = json!([{
        "type": { "name": "Blocks", "inward": "is blocked by", "outward": "blocks" },
        "outwardIssue": { "key": blocks, "fields": { "summary": format!("Ticket {blocks}"),
                          "status": { "name": "To Do", "statusCategory": { "key": "new" } } } }
    }]);
    h.jira.put(SITE, a);
}

#[tokio::test]
async fn a_run_launches_nothing_from_its_map_while_a_read_that_could_hide_a_blocker_is_incomplete() {
    let h = mapping(8, 2);
    let [a, b, c, d] = ["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5"];
    map(&h, &[a, b, c, d]);
    blocking(&h, a, b, false);
    for k in [b, c, d] {
        child(&h, k, &[]);
    }
    let p = preview(&h, MAP).await;
    assert_eq!(entry(&p, "wait", b)["on"], json!([a]), "only A's read names the link: {p:#}");
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a, c]);
    let ta = join(&h, a).await;
    let tc = join(&h, c).await;

    h.jira.answer(SITE, a, inspan::jira::Fetched::Status(403));
    pick(&h).await;
    put(&h, c, &child_text(&[]), true);
    hand_off(&h, &tc).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, c], "a denied read of A launches neither B nor its sibling D");
    let held = entry(&preview(&h, MAP).await, "wait", d).clone();
    assert_eq!((&held["status"], &held["on"]), (&json!("waiting"), &json!([a])), "{held}");

    let mut cut = issue(a, &child_text(&[]), "Done", "done");
    cut["fields"].as_object_mut().unwrap().remove("issuelinks");
    h.jira.put(SITE, cut);
    hand_off(&h, &ta).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, c], "an incomplete link read of A, done in Jira, still launches nothing");

    blocking(&h, a, b, false);
    h.wf("launch:9", "join", json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a })).await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, c, d], "a complete read frees D, and B waits on the open A");
    assert_eq!(entry(&preview(&h, MAP).await, "wait", b)["on"], json!([a]));

    blocking(&h, a, b, true);
    pick(&h).await;
    assert_eq!(launched(&h), [a, c, d], "B waits while A's ticket is open, though A is done in Jira");
    hand_off(&h, "launch:9").await;
    pick(&h).await;
    assert_eq!(launched(&h), [a, c, d, b], "A delivered with its ticket closed frees B");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_child_whose_blocker_only_the_blocker_names_reopens_before_its_launch_waits() {
    use inspan::fake::{Gate, Rule};
    let h = mapping(8, 3);
    let [a, c, b] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, c, b]);
    blocking(&h, a, b, false);
    child(&h, c, &[a]);
    child(&h, b, &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    tokio::join!(
        async {
            blocking(&h, a, b, true);
            hand_off(&h, &ta).await;
            pick(&h).await
        },
        async {
            gate.arrived().await;
            blocking(&h, a, b, false);
            gate.release();
        }
    );
    assert_eq!(launched(&h), [a, c], "B's own read names no blocker, yet it waits once A reopens");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_blocker_jira_denies_at_launch_stops_the_maps_pass_until_a_refresh() {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": { "maxTickets": 2, "launch": "ask", "serializeFileConflicts": true },
        "trackers": { "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
                      "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } } }
    }));
    let mut h = H::build(Vec::new(), cfg.unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    let [a, b, e] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, b, e]);
    let touching = |h: &H, key: &str, done: bool| {
        let mut issue = issue(key, &format!("{}\n## Flow\n- Touches: `docs/a.md`", child_text(&[])), "To Do", "new");
        if done {
            issue["fields"]["status"] = json!({ "name": "Done", "statusCategory": { "key": "done", "name": "Done" } });
        }
        issue["fields"]["issuelinks"] = json!([{
            "type": { "name": "Blocks", "inward": "is blocked by", "outward": "blocks" },
            "outwardIssue": { "key": b, "fields": { "summary": format!("Ticket {b}"),
                              "status": { "name": "To Do", "statusCategory": { "key": "new" } } } }
        }]);
        h.jira.put(SITE, issue);
    };
    touching(&h, a, false);
    child(&h, b, &[]);
    put(&h, e, &format!("{}\n## Flow\n- Touches: `docs/a.md`", child_text(&[])), false);
    let p = preview(&h, MAP).await;
    assert_eq!(keys(&p["start"]), [a], "{p:#}");
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;

    touching(&h, a, true);
    pick(&h).await;
    assert_eq!(launched(&h), [a]);

    h.jira.answer(SITE, a, inspan::jira::Fetched::Status(403));
    hand_off(&h, &ta).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a], "B's launch read of A is denied, so E, planned beside it, waits too");
    h.wf("launch:9", "join", json!({ "parent": BOARD, "label": b, "role": "ticket", "issue": b })).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a], "a pick from the same graph launches nothing, though B now has a ticket");
    h.reopen();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a], "the hold is saved with the graph, so a restart keeps it");

    h.jira.answer(SITE, MAP, inspan::jira::Fetched::Status(500));
    h.app.wf.refresh_map_runs().await;
    h.reopen();
    let run = listed(&h).await;
    let held = child_of(&run, e);
    assert_eq!((&held["status"], &held["on"]), (&json!("waiting"), &json!([a])), "{run:#}");
    assert!(held["why"].as_str().unwrap_or_default().contains(&format!("until Jira reads {a} in full")), "{held:#}");
    map(&h, &[a, b, e]);

    pick(&h).await;
    assert_eq!(launched(&h), [a], "the refresh sees the denial and holds the map");

    touching(&h, a, true);
    let p = preview(&h, MAP).await;
    let why = entry(&p, "wait", e)["why"].as_str().unwrap_or_default().to_string();
    assert!(why.starts_with(&format!("Waits until Jira reads {a} in full")), "the preview keeps the run's hold: {p:#}");
    pick(&h).await;
    assert_eq!(launched(&h), [a, e], "a complete read frees E");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn an_approved_blocker_that_drops_out_of_the_maps_search_holds_it_until_jira_says_it_left() {
    let h = mapping(8, 2);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    map(&h, &[b]);
    blocking(&h, a, b, false);
    h.jira.put_backlinks(SITE, MAP, vec![issue(a, &child_text(&[]), "To Do", "new")]);
    child(&h, b, &[]);
    let p = preview(&h, MAP).await;
    assert_eq!(entry(&p, "wait", b)["on"], json!([a]), "{p:#}");
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a]);

    h.jira.put_backlinks(SITE, MAP, Vec::new());
    h.jira.answer(SITE, a, inspan::jira::Fetched::Status(403));
    pick(&h).await;
    assert_eq!(launched(&h), [a], "A left the search and Jira denies it, so B may still wait on it");
    let p = preview(&h, MAP).await;
    assert_eq!(entry(&p, "wait", b)["on"], json!([a]), "{p:#}");
    assert_eq!(entry(&p, "skipped", a)["reason"], "unread", "{p:#}");

    put(&h, a, "Spun off on its own", false);
    pick(&h).await;
    assert_eq!(launched(&h), [a, b], "a complete read says A left the map, so B starts");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn an_approved_blocker_that_leaves_the_map_but_still_blocks_a_child_holds_it() {
    let h = mapping(8, 2);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    map(&h, &[b]);
    blocking(&h, a, b, false);
    h.jira.put_backlinks(SITE, MAP, vec![issue(a, &child_text(&[]), "To Do", "new")]);
    child(&h, b, &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a]);

    h.jira.put_backlinks(SITE, MAP, Vec::new());
    let mut left = issue(a, "Spun off on its own", "To Do", "new");
    left["fields"]["issuelinks"] = json!([{
        "type": { "name": "Blocks", "inward": "is blocked by", "outward": "blocks" },
        "outwardIssue": { "key": b, "fields": { "summary": format!("Ticket {b}"),
                          "status": { "name": "To Do", "statusCategory": { "key": "new" } } } }
    }]);
    h.jira.put(SITE, left);
    pick(&h).await;
    assert_eq!(launched(&h), [a], "A left the map, but its own read still says it blocks B");
    let p = preview(&h, MAP).await;
    assert_eq!(entry(&p, "skipped", b)["reason"], "external", "{p:#}");
    assert_eq!(entry(&p, "skipped", b)["on"], json!([a]), "{p:#}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn an_approved_blocker_that_stops_naming_the_map_but_still_blocks_a_child_holds_it() {
    let h = mapping(8, 2);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    map(&h, &[a, b]);
    blocking(&h, a, b, false);
    child(&h, b, &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [a]);

    let mut orphan = issue(a, "No parent named here", "To Do", "new");
    orphan["fields"]["issuelinks"] = json!([{
        "type": { "name": "Blocks", "inward": "is blocked by", "outward": "blocks" },
        "outwardIssue": { "key": b, "fields": { "summary": format!("Ticket {b}"),
                          "status": { "name": "To Do", "statusCategory": { "key": "new" } } } }
    }]);
    h.jira.put(SITE, orphan);
    pick(&h).await;
    assert_eq!(launched(&h), [a], "the map still lists A, which names no parent but still blocks B");
    let p = preview(&h, MAP).await;
    assert_eq!(entry(&p, "skipped", b)["on"], json!([a]), "{p:#}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_map_whose_backlink_search_jira_refuses_starts_nothing_until_it_answers() {
    let h = mapping(8, 2);
    let [a, b] = ["PROJ-2", "PROJ-3"];
    map(&h, &[a, b]);
    child(&h, a, &[]);
    child(&h, b, &[]);
    h.jira.answer_page(SITE, None, inspan::jira::Fetched::Status(403));
    let p = preview(&h, MAP).await;
    assert_eq!(keys(&p["start"]), Vec::<&str>::new(), "{p:#}");
    let why = entry(&p, "wait", a)["why"].as_str().unwrap_or_default().to_string();
    assert!(why.starts_with("Waits for Jira to answer the search for issues that link to"), "{p:#}");

    h.jira.forget_page_answers(SITE);
    let p = preview(&h, MAP).await;
    assert_eq!(keys(&p["start"]), [a, b], "{p:#}");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_child_jira_denies_at_its_own_launch_stops_the_maps_pass() {
    let h = mapping(8, 3);
    let [a, x, e] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[a, x, e]);
    child(&h, a, &[]);
    child(&h, x, &[a]);
    child(&h, e, &[a]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    let ta = join(&h, a).await;
    put(&h, a, &child_text(&[]), true);
    pick(&h).await;
    assert_eq!(launched(&h), [a]);

    h.jira.answer(SITE, x, inspan::jira::Fetched::Status(403));
    hand_off(&h, &ta).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(launched(&h), [a], "X's own launch read is denied, so E, planned beside it, waits too");
    assert_no_github_writes(&h);
}

#[tokio::test]
async fn a_start_rechecks_an_approved_child_the_maps_search_lost() {
    let h = mapping(8, 2);
    let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
    map(&h, &[b, c]);
    let mut issue_a = issue(a, &child_text(&[c]), "To Do", "new");
    issue_a["fields"]["issuelinks"] = json!([{
        "type": { "name": "Blocks", "inward": "is blocked by", "outward": "blocks" },
        "outwardIssue": { "key": b, "fields": { "summary": format!("Ticket {b}"),
                          "status": { "name": "To Do", "statusCategory": { "key": "new" } } } }
    }]);
    h.jira.put(SITE, issue_a.clone());
    h.jira.put_backlinks(SITE, MAP, vec![issue_a]);
    child(&h, b, &[]);
    child(&h, c, &[]);
    let p = preview(&h, MAP).await;
    result(&start(&h, MAP, &p["membership"]).await);
    assert_eq!(launched(&h), [c]);

    h.jira.put_backlinks(SITE, MAP, Vec::new());
    h.jira.answer(SITE, a, inspan::jira::Fetched::Status(403));
    let p = preview(&h, MAP).await;
    assert_eq!(entry(&p, "wait", b)["on"], json!([a]), "{p:#}");
    let out = start(&h, MAP, &p["membership"]).await;
    assert!(err_text(&out).contains("was not read in full"), "{}", out.text);
    assert_eq!(launched(&h), [c], "the start approves nothing that drops A");
    assert_no_github_writes(&h);
}
