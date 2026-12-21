use crate::common::*;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::{jira_issue, project};
use serde_json::{Value, json};

const SITE: &str = "jira.acme.example/jira";
const BASE: &str = "https://jira.acme.example/jira";

fn mapping(flow: Value) -> H {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": flow,
        "trackers": {
            "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
            "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
        }
    }));
    H::build(Vec::new(), cfg.unwrap())
}

fn put(h: &H, key: &str, description: &str) {
    let mut issue = jira_issue(BASE, key, &format!("Ticket {key}"), "To Do", "new");
    issue["fields"]["description"] = json!(description);
    h.jira.put(SITE, issue);
}

fn child(h: &H, key: &str, blockers: &[&str]) {
    let mut text = "Part of PROJ-1".to_string();
    if !blockers.is_empty() {
        text.push_str(&format!("\nBlocked by: {}", blockers.join(", ")));
    }
    put(h, key, &text);
}

fn map(h: &H, children: &[&str]) {
    let list: Vec<String> = children.iter().map(|k| format!("* {k}")).collect();
    put(h, "PROJ-1", &format!("h2. Children\n{}\n", list.join("\n")));
    h.jira.put_backlinks(SITE, "PROJ-1", Vec::new());
}

async fn preview(h: &H, input: Value) -> Value {
    result(&h.exec(&format!("async () => wf.flow.preview({input})")).await)
}

fn keys(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|e| e["key"].as_str().unwrap()).collect()
}

fn find<'a>(p: &'a Value, list: &str, key: &str) -> &'a Value {
    p[list].as_array().unwrap().iter().find(|e| e["key"] == key).unwrap_or_else(|| panic!("{key} not in {list}: {p:#}"))
}

fn assert_read_only(h: &H) {
    assert!(h.github.operations().is_empty(), "no GitHub call: {:?}", h.github.operations());
    assert!(h.fake.launched().is_empty(), "no launch: {:?}", h.fake.launched());
    let calls = h.jira.calls();
    assert!(!calls.is_empty());
    for call in calls {
        assert!(call.contains(" via jira-acme --config "), "only Jira reads: {call}");
    }
}

#[tokio::test]
async fn a_jira_map_previews_its_ready_children_to_start_and_the_rest_waiting_on_their_blockers() {
    let h = mapping(json!({ "maxTickets": 2, "launch": "ask" }));
    let (a, b, c, d, e, f, g, last) = ("PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5", "PROJ-6", "PROJ-7", "PROJ-8", "PROJ-9");
    map(&h, &[a, b, c, d, e, f, g, last]);
    child(&h, a, &[]);
    child(&h, b, &[]);
    child(&h, c, &[a]);
    for k in [d, e, f] {
        child(&h, k, &[b]);
    }
    child(&h, g, &[d, e, f]);
    child(&h, last, &[g]);

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;

    assert_eq!(
        p["target"],
        json!({ "kind": "jiraMap", "site": SITE, "key": "PROJ-1", "url": format!("{BASE}/browse/PROJ-1") })
    );
    assert_eq!((&p["verdict"], &p["slots"], &p["free"]), (&json!("complete"), &json!(2), &json!(2)), "{p:#}");
    assert_eq!(keys(&p["start"]), [a, b], "{p:#}");
    assert_eq!(keys(&p["wait"]), [c, d, e, f, g, last]);
    for (key, on) in [(c, vec![a]), (d, vec![b]), (e, vec![b]), (f, vec![b]), (g, vec![d, e, f]), (last, vec![g])] {
        let w = find(&p, "wait", key);
        assert_eq!((&w["status"], &w["on"]), (&json!("waiting"), &json!(on)), "{w}");
        assert_eq!(w["why"], format!("Waits on {}", on.join(", ")));
    }
    assert_eq!(find(&p, "start", a)["why"], "Starts now");
    assert_eq!((&p["skipped"], &p["problems"]), (&json!([]), &json!([])));
    let fingerprint = p["membership"].as_str().unwrap();
    assert!(fingerprint.starts_with("sha256:") && fingerprint.len() == 71, "{fingerprint}");

    for same in [format!("{BASE}/browse/PROJ-1"), "PROJ-1 ".to_string()] {
        let again = preview(&h, json!({ "epic": same })).await;
        assert_eq!((&again["target"], &again["membership"]), (&p["target"], &p["membership"]), "{same}");
    }
    let narrow = preview(&h, json!({ "epic": "PROJ-1", "slots": 1 })).await;
    assert_eq!(keys(&narrow["start"]), [a]);
    assert_eq!(find(&narrow, "wait", b)["why"], "Waits for a free run slot");
    assert_read_only(&h);
}

#[tokio::test]
async fn a_child_that_changes_a_starting_childs_files_names_the_conflict_even_when_no_slot_is_left() {
    let h = mapping(json!({ "maxTickets": 1, "launch": "ask", "serializeFileConflicts": true }));
    map(&h, &["PROJ-7", "PROJ-8", "PROJ-9"]);
    put(&h, "PROJ-7", "Part of PROJ-1\n## Flow\n- Touches: `docs/notes.md`\n- Priority: high");
    put(&h, "PROJ-8", "Part of PROJ-1\n## Flow\n- Touches: `docs/notes.md`");
    put(&h, "PROJ-9", "Part of PROJ-1");

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;

    assert_eq!(keys(&p["start"]), ["PROJ-7"], "{p:#}");
    assert_eq!(find(&p, "wait", "PROJ-8")["why"], "Waits for a launch that changes the same files", "{p:#}");
    assert_eq!(find(&p, "wait", "PROJ-9")["why"], "Waits for a free run slot", "{p:#}");
}

#[tokio::test]
async fn a_jira_map_preview_holds_children_on_blockers_it_cannot_settle() {
    let h = mapping(json!({ "maxTickets": 3, "launch": "ask", "serializeFileConflicts": true }));
    map(&h, &["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5", "PROJ-6", "PROJ-7", "PROJ-8", "PROJ-10", "PROJ-11"]);
    child(&h, "PROJ-2", &["PROJ-3"]);
    child(&h, "PROJ-4", &["OPS-9"]);
    child(&h, "PROJ-5", &["PROJ-2"]);
    let mut shipped = jira_issue(BASE, "PROJ-6", "Ticket PROJ-6", "Done", "done");
    shipped["fields"]["description"] = json!("Part of PROJ-1\n## Flow\n- Touches: `.gitignore`");
    h.jira.put(SITE, shipped);
    put(&h, "PROJ-11", "Part of PROJ-1\n## Flow\n- Touches: `.gitignore`");
    put(&h, "PROJ-7", "Part of PROJ-1\n## Flow\n- Touches: `docs/Release Notes.md`\n- Priority: high");
    put(&h, "PROJ-8", "Part of PROJ-1\n## Flow\n- Touches: `docs/Release Notes.md`");
    put(&h, "PROJ-10", "Spun off a while ago");
    h.wf("launch:1", "join", json!({ "parent": BOARD, "label": "PROJ-6", "role": "ticket", "issue": "PROJ-6" })).await;

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;

    assert_eq!(p["verdict"], "partial", "{p:#}");
    let held = find(&p, "skipped", "PROJ-2");
    assert_eq!((&held["reason"], &held["on"]), (&json!("blockerUnread"), &json!(["PROJ-3"])), "{held}");
    assert!(held["why"].as_str().unwrap().contains("PROJ-3 could not be read"), "{held}");
    let unread = find(&p, "skipped", "PROJ-3");
    assert_eq!(unread["reason"], "unread", "{unread}");
    let outside = find(&p, "skipped", "PROJ-4");
    assert_eq!((&outside["reason"], &outside["on"]), (&json!("external"), &json!(["OPS-9"])), "{outside}");
    assert!(outside["why"].as_str().unwrap().contains("bring it into PROJ-1 or drop the link"), "{outside}");
    let behind = find(&p, "wait", "PROJ-5");
    assert_eq!((&behind["status"], &behind["on"]), (&json!("waiting"), &json!(["PROJ-2"])), "{behind}");
    let ticketed = find(&p, "skipped", "PROJ-6");
    assert_eq!(ticketed["reason"], "running", "{ticketed}");
    assert_eq!(p["start"], json!([]), "a denied read of PROJ-3 could hide a link that blocks any child: {p:#}");
    for key in ["PROJ-7", "PROJ-8", "PROJ-11"] {
        let held = find(&p, "wait", key);
        assert_eq!((&held["status"], &held["on"]), (&json!("waiting"), &json!(["PROJ-3"])), "{held}");
        assert_eq!(
            held["why"],
            "Waits until Jira reads PROJ-3 in full: a link only it shows could block this child, so no child of \
             PROJ-1 starts before then"
        );
    }
    let unconfirmed = find(&p, "skipped", "PROJ-10");
    assert_eq!(unconfirmed["reason"], "unconfirmed", "{unconfirmed}");
    let problems: Vec<(&str, &str)> = p["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["kind"].as_str().unwrap(), d["issue"]["key"].as_str().unwrap()))
        .collect();
    assert_eq!(problems, [("unreadable", "PROJ-3"), ("unconfirmed", "PROJ-10")]);
    assert_eq!(h.fake.launched(), Vec::<Value>::new());
    assert!(h.github.operations().is_empty());
}

#[tokio::test]
async fn a_jira_map_it_cannot_read_throws_and_a_github_epic_still_takes_the_epic_path() {
    let h = mapping(json!({ "maxTickets": 2, "launch": "ask" }));
    let out = h.exec("async () => wf.flow.preview({ epic: 'PROJ-1' })").await;
    assert!(
        err_text(&out).contains("the Jira map \"PROJ-1\" could not be read: jira.acme.example/jira has no PROJ-1"),
        "{}",
        out.text
    );
    let out = h.exec("async () => wf.flow.preview({ epic: 'ZZZ-1' })").await;
    assert!(err_text(&out).contains("no trackers.jira entry maps ZZZ"), "{}", out.text);
    let out = h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#1' })").await;
    assert!(!err_text(&out).contains("Jira map"), "{}", out.text);
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn a_jira_map_preview_shows_the_graphs_problems_and_holds_the_children_they_touch() {
    let h = mapping(json!({ "maxTickets": 3, "launch": "ask" }));
    map(&h, &["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5", "PROJ-6", "PROJ-7", "PROJ-8"]);
    child(&h, "PROJ-2", &["PROJ-3"]);
    child(&h, "PROJ-3", &["PROJ-2"]);
    put(&h, "PROJ-4", "Part of PROJ-1\nPart of PROJ-50");
    let mut finished = jira_issue(BASE, "PROJ-5", "Ticket PROJ-5", "Done", "done");
    finished["fields"]["description"] = json!("Part of PROJ-1");
    h.jira.put(SITE, finished);
    child(&h, "PROJ-6", &["PROJ-5"]);
    child(&h, "PROJ-7", &["PROJ-7"]);
    put(&h, "PROJ-8", &format!("Part of PROJ-1\nBlocked by: [PROJ-9|{BASE}/browse/PROJ-10]"));

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;

    assert_eq!(keys(&p["start"]), ["PROJ-6", "PROJ-7"], "{p:#}");
    assert_eq!(p["wait"], json!([]));
    let reasons: Vec<(&str, &str)> = p["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["key"].as_str().unwrap(), e["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(
        reasons,
        [
            ("PROJ-2", "cycle"),
            ("PROJ-3", "cycle"),
            ("PROJ-4", "parents"),
            ("PROJ-5", "closed"),
            ("PROJ-8", "unresolved")
        ]
    );
    let mut kinds: Vec<&str> = p["problems"].as_array().unwrap().iter().map(|d| d["kind"].as_str().unwrap()).collect();
    kinds.sort();
    assert_eq!(kinds, ["ambiguous", "contradictoryParents", "cycle", "selfLink"], "{:#}", p["problems"]);
    assert!(find(&p, "skipped", "PROJ-2")["why"].as_str().unwrap().starts_with("In a dependency cycle: "));
    assert_read_only(&h);
}

#[tokio::test]
async fn a_jira_map_preview_trusts_only_complete_reads_for_status_and_blockers() {
    let h = mapping(json!({ "maxTickets": 3, "launch": "ask" }));
    map(&h, &["PROJ-2", "PROJ-3", "PROJ-4"]);
    let mut cut = jira_issue(BASE, "PROJ-3", "Ticket PROJ-3", "Done", "done");
    cut["fields"]["description"] = json!(format!("Part of PROJ-1\n{}", "a".repeat(inspan::jira::MAX_DESCRIPTION)));
    h.jira.put(SITE, cut);
    child(&h, "PROJ-2", &["PROJ-3"]);
    child(&h, "PROJ-4", &[]);

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(find(&p, "skipped", "PROJ-3")["reason"], "unread", "{p:#}");
    assert_eq!(find(&p, "wait", "PROJ-2")["on"], json!(["PROJ-3"]), "a done status from a cut read releases nothing");
    assert_eq!(keys(&p["start"]), ["PROJ-4"]);

    h.jira.set_down(SITE, true);
    let stale = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(stale["start"], json!([]), "{stale:#}");
    let held = find(&stale, "skipped", "PROJ-4");
    assert_eq!(held["reason"], "unread", "{held}");
    assert!(held["why"].as_str().unwrap().contains("an older answer Jira could not refresh"), "{held}");
}

#[tokio::test]
async fn a_cold_map_preview_recovers_site_access_before_routing_children() {
    let mut cfg = json!({ "flow": { "maxTickets": 2, "launch": "ask" }, "trackers": {} });
    let h = H::build(Vec::new(), Config::from_value(cfg.clone()).unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    let url = format!("{BASE}/browse/PROJ-1");
    h.wf("mcp:map", "join", json!({ "parent": BOARD, "label": "PROJ-1", "role": "ticket", "issue": url })).await;
    let call = format!("async () => wf.flow.preview({{ epic: {url:?} }})");
    let cold = h.exec_as("mcp:map", &call).await;
    let why = err_text(&cold);
    assert!(why.contains(&format!("no access to {SITE}")) && why.contains("trackers.sites"), "{why}");
    assert!(why.contains("Direct connector reads") && why.contains("no agent"), "{why}");
    assert!(!why.contains("project") && !why.contains("trackers.jira"), "{why}");
    assert!(h.app.store.jira_requests().unwrap().is_empty());
    assert!(h.jira.calls().is_empty());
    assert!(h.fake.launched().is_empty());

    cfg["trackers"]["sites"] = json!({ SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } });
    std::fs::write(h.dir.path().join("inspan-config.json"), cfg.to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    let bare = h.exec_as("mcp:map", "async () => wf.flow.preview({ epic: 'PROJ-1' })").await;
    assert!(err_text(&bare).contains("no trackers.jira entry maps PROJ"), "{}", bare.text);
    assert!(h.jira.calls().is_empty());

    h.jira.answer(SITE, "PROJ-1", inspan::jira::Fetched::Status(403));
    let denied = h.exec_as("mcp:map", &call).await;
    assert!(err_text(&denied).contains("HTTP 403"), "{}", denied.text);
    assert!(!err_text(&denied).contains("trackers.sites"), "{}", denied.text);

    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);
    let partial = result(&h.exec_as("mcp:map", &call).await);
    assert_eq!(partial["membershipConfirmed"], false, "{partial:#}");
    assert!(!partial["missing"].as_array().unwrap().is_empty());

    child(&h, "PROJ-3", &[]);
    let p = result(&h.exec_as("mcp:map", &call).await);
    assert_eq!(p["target"]["url"], url);
    assert_eq!(p["membershipConfirmed"], true, "{p:#}");
    assert_eq!(p["start"], json!([]));
    assert_eq!(keys(&p["skipped"]), ["PROJ-2", "PROJ-3"]);
    for e in p["skipped"].as_array().unwrap() {
        assert_eq!(e["reason"], "unrouted", "{e}");
        let why = e["why"].as_str().unwrap();
        assert!(why.contains(e["key"].as_str().unwrap()) && why.contains("key prefix"), "{why}");
    }
    let routed = preview(&h, json!({ "epic": url, "project": "p-widgets" })).await;
    assert_eq!(routed["membership"], p["membership"]);
    assert_eq!(keys(&routed["start"]), ["PROJ-2", "PROJ-3"], "{routed:#}");
    assert!(h.app.store.flow_runs().unwrap().is_empty());
    assert!(h.app.store.jira_requests().unwrap().is_empty());
    assert_read_only(&h);
}

#[tokio::test]
async fn a_jira_map_preview_asks_no_agent_to_read_and_the_board_api_previews_mixed_case_and_urls() {
    let cfg = Config::from_value(json!({
        "flow": { "maxTickets": 2, "launch": "ask" },
        "trackers": { "jira": { "PROJ": { "project": "p-widgets", "site": SITE } } }
    }));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.wf("launch:1", "join", json!({ "parent": BOARD, "label": "PROJ-9", "role": "ticket" })).await;
    let out = h.exec_as("launch:1", "async () => wf.flow.preview({ epic: 'PROJ-1' })").await;
    assert!(err_text(&out).contains("could not be read"), "{}", out.text);
    assert!(!err_text(&out).contains("request"), "{}", out.text);
    assert!(h.app.store.jira_requests().unwrap().is_empty(), "no connector request opened");
    assert!(h.sent().iter().all(|m| !m["message"].as_str().unwrap_or_default().contains("Jira")), "{:?}", h.sent());

    let h = mapping(json!({ "maxTickets": 2, "launch": "ask" }));
    map(&h, &["PROJ-2", "PROJ-3"]);
    child(&h, "PROJ-2", &[]);
    child(&h, "PROJ-3", &["PROJ-2"]);
    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let by_mixed =
        s.post("/api/flow/runs/preview", json!({ "epic": "PrOj-1", "slots": 2 }), Some(&csrf), Some(&s.base)).await;
    assert_eq!(by_mixed.status(), 200);
    let p1: Value = by_mixed.json().await.unwrap();
    let by_url = s
        .post(
            "/api/flow/runs/preview",
            json!({ "epic": format!("{BASE}/browse/proj-1"), "slots": 2 }),
            Some(&csrf),
            Some(&s.base),
        )
        .await;
    assert_eq!(by_url.status(), 200);
    let p2: Value = by_url.json().await.unwrap();
    assert_eq!(p1["target"], p2["target"]);
    assert_eq!(p1["membership"], p2["membership"]);
    assert_eq!(p1["start"], p2["start"]);
    assert_eq!(p1["wait"], p2["wait"]);
    assert_eq!(p1["skipped"], p2["skipped"]);
    assert_eq!((&p1["slots"], &p1["free"], &p1["verdict"]), (&json!(2), &json!(2), &json!("complete")), "{p1:#}");
    assert_eq!(keys(&p1["start"]), ["PROJ-2"]);
    assert_eq!(keys(&p1["wait"]), ["PROJ-3"]);
}

fn blocks_link(key: &str) -> Value {
    json!({
        "type": { "name": "Blocks", "inward": "is blocked by", "outward": "blocks" },
        "outwardIssue": { "key": key, "fields": { "summary": format!("Ticket {key}"),
                          "status": { "name": "To Do", "statusCategory": { "key": "new" } } } }
    })
}

fn blocker(h: &H, key: &str, blocks: &str, done: bool) {
    let (status, category) = if done { ("Done", "done") } else { ("To Do", "new") };
    let mut issue = jira_issue(BASE, key, &format!("Ticket {key}"), status, category);
    issue["fields"]["description"] = json!("Part of PROJ-1");
    issue["fields"]["issuelinks"] = json!([blocks_link(blocks)]);
    h.jira.put(SITE, issue);
}

#[tokio::test]
async fn a_jira_map_preview_holds_every_child_while_a_read_that_could_hide_a_blocker_is_incomplete() {
    let h = mapping(json!({ "maxTickets": 3, "launch": "ask" }));
    let (a, b, c) = ("PROJ-2", "PROJ-3", "PROJ-4");
    map(&h, &[a, b, c]);
    blocker(&h, a, b, false);
    child(&h, b, &[]);
    child(&h, c, &[]);

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(keys(&p["start"]), [a, c], "{p:#}");
    assert_eq!(find(&p, "wait", b)["on"], json!([a]), "only A's read names the link: {p:#}");

    let hold = format!(
        "Waits until Jira reads {a} in full: a link only it shows could block this child, so no child of PROJ-1 \
         starts before then"
    );
    for code in [401, 403, 404] {
        h.jira.answer(SITE, a, inspan::jira::Fetched::Status(code));
        let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
        assert_eq!(p["start"], json!([]), "{code}: {p:#}");
        for key in [b, c] {
            let held = find(&p, "wait", key);
            assert_eq!((&held["status"], &held["on"], &held["why"]), (&json!("waiting"), &json!([a]), &json!(hold)));
        }
        assert_eq!(find(&p, "skipped", a)["reason"], "unread", "{code}: {p:#}");
    }

    let mut cut = jira_issue(BASE, a, &format!("Ticket {a}"), "To Do", "new");
    cut["fields"]["description"] = json!("Part of PROJ-1");
    cut["fields"].as_object_mut().unwrap().remove("issuelinks");
    h.jira.put(SITE, cut);
    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(p["start"], json!([]), "an incomplete link read of A holds the map: {p:#}");
    assert_eq!(find(&p, "wait", b)["why"], hold);
    assert_eq!(find(&p, "skipped", a)["reason"], "unread", "{p:#}");

    let mut wordy = jira_issue(BASE, a, &format!("Ticket {a}"), "To Do", "new");
    wordy["fields"]["description"] = json!(format!("Part of PROJ-1\n{}", "a".repeat(inspan::jira::MAX_DESCRIPTION)));
    wordy["fields"]["issuelinks"] = json!([blocks_link(b)]);
    h.jira.put(SITE, wordy);
    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(keys(&p["start"]), [c], "a cut description hides no link, so only A's dependents wait: {p:#}");
    assert_eq!(find(&p, "wait", b)["on"], json!([a]), "{p:#}");

    blocker(&h, a, b, true);
    h.wf("launch:1", "join", json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a })).await;
    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(keys(&p["start"]), [c], "{p:#}");
    assert_eq!(find(&p, "wait", b)["why"], format!("Waits on {a} (done in Jira, its ticket still open)"));

    h.wf("launch:1", "send", json!({ "kind": "handoff", "body": "merged" })).await;
    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(keys(&p["start"]), [b, c], "A delivered with its ticket closed frees B: {p:#}");
    assert_read_only(&h);
}

#[tokio::test]
async fn a_jira_map_preview_holds_every_child_while_its_backlink_search_is_cut() {
    let h = mapping(json!({ "maxTickets": 3, "launch": "ask" }));
    map(&h, &["PROJ-2"]);
    child(&h, "PROJ-2", &[]);
    let mentions: Vec<Value> = (10..=20)
        .map(|n| {
            let mut issue = jira_issue(BASE, &format!("PROJ-{n}"), "Mentions the map", "To Do", "new");
            issue["fields"]["description"] = json!("Spun off from PROJ-1");
            h.jira.put(SITE, issue.clone());
            issue
        })
        .collect();
    h.jira.put_backlinks(SITE, "PROJ-1", mentions);
    h.jira.serve_pages_of(SITE, 1);

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(p["start"], json!([]), "a cut search may leave out the only issue that says it blocks PROJ-2: {p:#}");
    let held = find(&p, "wait", "PROJ-2");
    assert_eq!((&held["status"], &held["on"]), (&json!("waiting"), &json!(null)), "{held}");
    assert!(held["why"].as_str().unwrap().starts_with("Waits for a full read of PROJ-1"), "{held}");
}

#[tokio::test]
async fn a_jira_map_preview_holds_only_for_reads_that_could_hide_a_link_and_waits_on_a_blocker_with_two_parents() {
    let h = mapping(json!({ "maxTickets": 3, "launch": "ask" }));
    let (a, b, c) = ("PROJ-2", "PROJ-3", "PROJ-4");
    map(&h, &[a, b, c]);
    let mut a_issue = jira_issue(BASE, a, &format!("Ticket {a}"), "Done", "done");
    a_issue["fields"]["description"] = json!("Part of PROJ-1\nPart of PROJ-50");
    a_issue["fields"]["issuelinks"] = json!([blocks_link(b)]);
    h.jira.put(SITE, a_issue);
    child(&h, b, &[]);
    child(&h, c, &[]);
    let mut stray = jira_issue(BASE, "PROJ-9", "Mentions the map", "To Do", "new");
    stray["fields"]["description"] = json!("Part of PROJ-60, unlike PROJ-1");
    stray["fields"].as_object_mut().unwrap().remove("status");
    h.jira.put(SITE, stray.clone());
    h.jira.put_backlinks(SITE, "PROJ-1", vec![stray]);

    let p = preview(&h, json!({ "epic": "PROJ-1" })).await;
    assert_eq!(keys(&p["start"]), [c], "an outside issue missing only its status hides no link: {p:#}");
    assert_eq!(find(&p, "skipped", a)["reason"], "closed", "{p:#}");
    let held = find(&p, "wait", b);
    assert_eq!((&held["status"], &held["on"]), (&json!("waiting"), &json!([a])), "{held}");
}
