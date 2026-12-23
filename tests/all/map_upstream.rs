use std::time::Duration;

use crate::common::*;
use crate::jira_upstream::{Bridge, Over, bound, trackers, world};
use crate::map_run::{
    BASE, EIGHT, MAP, SITE, blockers_of, child_of, child_text, entry, hand_off, issue, join, keys, launched, listed,
    mapped, pick, preview, runs, start,
};
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::doctor::{self, Findings};
use inspan::fake::project;
use serde_json::{Value, json};

fn ticket(key: &str, text: &str, status: &str, category: &str) -> Value {
    let mut ticket = issue(key, text, status, category);
    let id = (10_000 + key.rsplit('-').next().unwrap().parse::<u32>().unwrap()).to_string();
    ticket["self"] = json!(format!("{BASE}/rest/api/2/issue/{id}"));
    ticket["id"] = json!(id);
    ticket
}

fn eight_issues() -> Vec<Value> {
    let list: Vec<String> = EIGHT.iter().map(|k| format!("* {k}")).collect();
    let map = ticket(MAP, &format!("h2. Children\n{}\n", list.join("\n")), "To Do", "new");
    let children = EIGHT.iter().map(|k| ticket(k, &child_text(&blockers_of(k)), "To Do", "new"));
    std::iter::once(map).chain(children).collect()
}

async fn mapping(over: Over, extra: Value) -> Bridge {
    let settings = json!({"maxTicketsTotal": 8, "flow": {"maxTickets": 3, "launch": "ask"}});
    let bridge = Bridge::configured(over, world(BASE, eight_issues()), extra, settings).await;
    bridge.h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    bridge
}

fn by_cli() -> H {
    let h = mapped(8, 3, json!({"project": "p-widgets", "site": SITE}), true);
    let issues = eight_issues();
    issues.iter().for_each(|issue| h.jira.put(SITE, issue.clone()));
    h.jira.put_backlinks(SITE, MAP, issues);
    h
}

impl Bridge {
    fn put(&mut self, key: &str, issue: Value) {
        let mut issues = self.world["issues"].clone();
        *issues.as_array_mut().unwrap().iter_mut().find(|i| i["key"] == key).unwrap() = issue;
        self.set("issues", issues);
    }

    fn done(&mut self, key: &str) {
        self.put(key, ticket(key, &child_text(&blockers_of(key)), "Done", "done"));
    }

    fn assert_no_agent_and_no_cli(&self) {
        assert!(self.h.app.store.jira_requests().unwrap().is_empty(), "no agent was asked to read Jira");
        assert!(self.h.jira.calls().is_empty(), "the CLI never ran: {:?}", self.h.jira.calls());
    }
}

async fn map_ticket(h: &H) {
    h.fake.put(inspan::fake::thread("mcp:map", "running", T0));
    h.wf("mcp:map", "join", json!({"parent": BOARD, "label": MAP, "role": "ticket", "issue": MAP})).await;
}

async fn discover(h: &H) -> Value {
    result(&h.exec_as("mcp:map", &format!("async () => wf.flow.discover({{ epic: '{BASE}/browse/{MAP}' }})")).await)
}

async fn preview_error(h: &H) -> String {
    let out = h.exec(&format!("async () => wf.flow.preview({{ epic: {MAP:?} }})")).await;
    err_text(&out).to_string()
}

async fn launch(h: &H) -> (Value, String) {
    let out = result(&h.exec(&format!("async () => wf.launchTicket({{ issue: {MAP:?} }})")).await);
    let brief = h.fake.launched().last().unwrap()["message"].as_str().unwrap().to_string();
    (out["epicRun"].clone(), brief)
}

async fn a_map_runs_as_it_does_by_the_cli(over: Over) {
    let (bridge, cli) = (mapping(over, json!({})).await, by_cli());
    let h = &bridge.h;
    map_ticket(h).await;
    map_ticket(&cli).await;
    let [a, b, ..] = EIGHT;

    let shown = preview(h, MAP).await;
    assert_eq!(shown, preview(&cli, MAP).await, "{over:?}");
    assert_eq!((&shown["verdict"], keys(&shown["start"])), (&json!("complete"), vec![a, b]), "{shown:#}");
    assert_eq!(entry(&shown, "wait", "PROJ-8")["on"], json!(["PROJ-5", "PROJ-6", "PROJ-7"]), "{shown:#}");

    let found = discover(h).await;
    assert_eq!((&found["status"], &found["asked"]), (&json!("complete"), &json!([])), "{found:#}");
    let next = found["next"].as_str().unwrap();
    assert!(next.contains("upstream atlassian") && !next.contains("5 minutes"), "{next}");

    let run = result(&start(h, MAP, &shown["membership"]).await);
    let same = result(&start(&cli, MAP, &shown["membership"]).await);
    assert_eq!((&run["run"]["membership"], &run["run"]["state"]), (&same["run"]["membership"], &json!("active")));
    assert_eq!((launched(h), launched(&cli)), (vec![a.into(), b.into()], vec![a.into(), b.into()]));
    bridge.assert_no_agent_and_no_cli();
}

#[tokio::test]
async fn a_map_read_through_a_stdio_upstream_runs_as_it_does_by_the_cli() {
    a_map_runs_as_it_does_by_the_cli(Over::Stdio).await;
}

#[tokio::test]
async fn a_map_read_through_an_http_upstream_runs_as_it_does_by_the_cli() {
    a_map_runs_as_it_does_by_the_cli(Over::Http).await;
}

#[tokio::test]
async fn a_refresh_through_an_upstream_frees_a_dependent_only_on_a_whole_read_of_a_delivered_closed_blocker() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let [a, b, c, d, e, ..] = EIGHT;
    let p = preview(&bridge.h, MAP).await;
    assert!(launched(&bridge.h).is_empty(), "nothing starts before the approval");
    result(&start(&bridge.h, MAP, &p["membership"]).await);
    join(&bridge.h, a).await;
    let tb = join(&bridge.h, b).await;

    bridge.done(b);
    pick(&bridge.h).await;
    assert_eq!(launched(&bridge.h), [a, b], "B is done in Jira while its ticket still delivers it");
    let run = listed(&bridge.h).await;
    assert_eq!(child_of(&run, d)["why"], format!("Waits on {b} (done in Jira, its ticket still open)"), "{run:#}");
    let whole = bridge.world.clone();
    bridge.set("errors", json!({"jira_get_issue": "boom"}));
    pick(&bridge.h).await;
    hand_off(&bridge.h, &tb).await;

    let hidden = |key: &str| {
        let mut ticket = ticket(key, &child_text(&[]), "Done", "done");
        ticket["left_out"] = json!("issuelinks");
        ticket["fields"]["issuelinks"] = json!([{"type": {"name": "Blocks", "inward": "is blocked by", "outward": "blocks"},
            "inwardIssue": {"key": c, "fields": {"summary": "C", "status": {"name": "To Do", "statusCategory": {"key": "new"}}}}}]);
        ticket
    };
    let mut cut = whole["issues"].clone();
    *cut.as_array_mut().unwrap().iter_mut().find(|i| i["key"] == b).unwrap() = hidden(b);
    let boom = "boom token-1234";
    let denied = "Authentication failed for Jira API (403).";
    let errored = "the jira_get_issue tool of upstream atlassian answered with an error";
    for (name, value, says) in [
        ("errors", json!({b: boom}), [(b, errored), (d, "PROJ-3 could not be read")]),
        (
            "errors",
            json!({b: denied}),
            [(b, "upstream atlassian may not read PROJ-3"), (d, "PROJ-3 could not be read")],
        ),
        ("issues", cut, [(b, "upstream atlassian left out subtasks or links"), (d, "Waits on PROJ-3")]),
        ("errors", json!({b: boom}), [(b, errored), (d, "Waits on PROJ-3")]),
        ("errors", json!({"jira_get_issue": boom}), [(b, errored), (d, errored)]),
        ("errors", json!({"jira_get_issue": denied}), [(b, "may not read PROJ-1"), (d, "may not read PROJ-1")]),
        ("errors", json!({"jira_search": boom}), [(b, "the jira_search tool of upstream"), (d, "jira_search tool")]),
        ("self_base", json!("https://jira.other.example/jira"), [(b, "point trackers.sites"), (d, "trackers.sites")]),
    ] {
        bridge.set(name, value.clone());
        pick(&bridge.h).await;
        assert_eq!(launched(&bridge.h), [a, b], "{name} {value} freed a child");
        let run = listed(&bridge.h).await;
        for (key, needle) in says {
            let child = child_of(&run, key);
            let why = child["why"].as_str().unwrap();
            assert!(why.contains(needle) && !why.contains("token-1234"), "{name} {key}: {needle}: {why}");
        }
        bridge.world = whole.clone();
        bridge.set("changing", Value::Null);
    }
    assert_eq!(runs(&bridge.h)[0]["state"], "active");

    pick(&bridge.h).await;
    assert_eq!(launched(&bridge.h), [a, b, d, e], "a whole read of B, delivered and closed, frees D and E");
    bridge.assert_no_agent_and_no_cli();
}

#[tokio::test]
async fn a_failed_read_names_the_upstream_for_a_child_last_read_in_part_or_missing_from_the_map() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let [.., g, h] = EIGHT;
    let whole = bridge.world.clone();
    let p = preview(&bridge.h, MAP).await;
    result(&start(&bridge.h, MAP, &p["membership"]).await);
    let errored = "the jira_get_issue tool of upstream atlassian answered with an error";
    let link = json!([{"type": {"name": "Relates", "inward": "relates to", "outward": "relates to"},
        "inwardIssue": {"key": "OTHER-1", "fields": {"summary": "Other", "status": {"name": "To Do", "statusCategory": {"key": "new"}}}}}]);
    let partly = |mut ticket: Value| {
        ticket["left_out"] = json!("issuelinks");
        ticket["fields"]["issuelinks"] = link.clone();
        ticket
    };

    bridge.put(g, partly(ticket(g, &child_text(&blockers_of(g)), "To Do", "new")));
    let missing = preview(&bridge.h, MAP).await["missing"].to_string();
    assert!(missing.contains("upstream atlassian left out subtasks or links"), "{missing}");
    bridge.set("errors", json!({g: "boom"}));
    let missing = preview(&bridge.h, MAP).await["missing"].to_string();
    assert!(missing.contains(errored) && !missing.contains("Jira's answer left"), "{missing}");

    bridge.world = whole;
    let list: Vec<String> = EIGHT.iter().filter(|k| **k != h).map(|k| format!("* {k}")).collect();
    let text = format!("h2. Children\n{}\n", list.join("\n"));
    bridge.set("errors", Value::Null);
    bridge.put(h, ticket(h, "Moved to another map", "To Do", "new"));
    bridge.put(MAP, partly(ticket(MAP, &text, "To Do", "new")));
    pick(&bridge.h).await;
    let why = child_of(&listed(&bridge.h).await, h)["why"].as_str().unwrap().to_string();
    assert!(why.starts_with("Missing from the last read of PROJ-1") && !why.contains("upstream"), "{why}");
    bridge.set("errors", json!({h: "boom"}));
    pick(&bridge.h).await;
    let why = child_of(&listed(&bridge.h).await, h)["why"].as_str().unwrap().to_string();
    assert!(why.starts_with("Missing from the last read of PROJ-1") && why.contains(errored), "{why}");
    bridge.set("errors", json!({"jira_get_issue": "boom"}));
    pick(&bridge.h).await;
    let why = child_of(&listed(&bridge.h).await, h)["why"].as_str().unwrap().to_string();
    assert!(why.starts_with("Missing from the last read of PROJ-1") && why.contains(errored), "{why}");
}

#[tokio::test]
async fn an_approved_child_jira_denies_says_why_in_the_map_and_out_of_it() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let [a, b, .., h] = EIGHT;
    let p = preview(&bridge.h, MAP).await;
    result(&start(&bridge.h, MAP, &p["membership"]).await);
    let denied = "upstream atlassian may not read PROJ-9";
    bridge.set("errors", json!({h: "Authentication failed for Jira API (403)."}));
    pick(&bridge.h).await;
    let listed_why = child_of(&listed(&bridge.h).await, h)["why"].as_str().unwrap().to_string();
    assert!(listed_why.contains(denied), "{listed_why}");

    let list: Vec<String> = EIGHT.iter().filter(|k| **k != h).map(|k| format!("* {k}")).collect();
    bridge.put(MAP, ticket(MAP, &format!("h2. Children\n{}\n", list.join("\n")), "To Do", "new"));
    bridge.set("found", json!([MAP]));
    pick(&bridge.h).await;
    let left_why = child_of(&listed(&bridge.h).await, h)["why"].as_str().unwrap().to_string();
    assert!(left_why.contains(denied) && left_why.contains("this read of PROJ-1 did not find it"), "{left_why}");
    let missing = preview(&bridge.h, MAP).await["missing"].to_string();
    assert!(missing.contains(denied), "{missing}");
    assert_eq!(launched(&bridge.h), [a, b]);
    bridge.assert_no_agent_and_no_cli();
}

#[tokio::test]
async fn a_backlink_search_that_fails_alone_holds_the_ready_children_and_says_why() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let [a, b, _, d, ..] = EIGHT;
    let p = preview(&bridge.h, MAP).await;
    result(&start(&bridge.h, MAP, &p["membership"]).await);
    join(&bridge.h, a).await;
    let tb = join(&bridge.h, b).await;
    bridge.done(b);
    bridge.set("errors", json!({"backlinks": "boom token-1234"}));
    hand_off(&bridge.h, &tb).await;
    pick(&bridge.h).await;
    assert_eq!(launched(&bridge.h), [a, b], "D could wait on an issue only the search finds");
    let shown = preview(&bridge.h, MAP).await;
    assert_eq!((&shown["read"]["verdict"], &shown["start"]), (&json!("complete"), &json!([])), "{shown:#}");
    for child in [child_of(&listed(&bridge.h).await, d), entry(&shown, "wait", d)] {
        let why = child["why"].as_str().unwrap();
        assert!(why.starts_with("Waits for Jira to answer the search for issues that link to PROJ-1"), "{why}");
        assert!(why.ends_with("the jira_search tool of upstream atlassian answered with an error"), "{why}");
    }
    bridge.set("errors", Value::Null);
    pick(&bridge.h).await;
    assert!(launched(&bridge.h).contains(&d.to_string()), "a whole read frees D");
}

#[tokio::test]
async fn a_start_refused_for_an_unread_child_or_search_names_the_upstream_problem() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let p = preview(&bridge.h, MAP).await;
    let denied = "Authentication failed for Jira API (403).";
    let refused = "Jira map PROJ-1 was not read in full, so its membership can't be confirmed and no run started; \
                   start it again once Jira answers in full. ";
    for (errors, needle, more) in [
        (json!({"PROJ-4": denied}), "PROJ-4 could not be read in full: the Jira account of upstream atlassian", None),
        (json!({"backlinks": "boom token-1234"}), "Backlink search was not complete: the jira_search tool", None),
        (
            json!({"PROJ-2": denied, "PROJ-3": denied, "PROJ-4": denied, "PROJ-5": denied, "PROJ-6": denied}),
            "PROJ-2 could not be read in full",
            Some("Its preview names 2 more."),
        ),
    ] {
        bridge.set("errors", errors);
        let out = start(&bridge.h, MAP, &p["membership"]).await;
        let why = err_text(&out);
        assert!(why.contains(refused) && why.contains(needle) && !why.contains("token-1234"), "{why}");
        assert_eq!(why.contains("Its preview names"), more.is_some(), "{why}");
        assert!(more.is_none_or(|more| why.contains(more)), "{why}");
        assert!(runs(&bridge.h).is_empty() && launched(&bridge.h).is_empty());
    }
}

#[tokio::test]
async fn starting_an_open_run_again_clears_the_failure_of_its_last_refresh() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let [.., h] = EIGHT;
    let p = preview(&bridge.h, MAP).await;
    result(&start(&bridge.h, MAP, &p["membership"]).await);
    bridge.set("errors", json!({"jira_get_issue": "Authentication failed for Jira API (403)."}));
    pick(&bridge.h).await;
    let why = |run: &Value| child_of(run, h)["why"].as_str().unwrap().to_string();
    let held = why(&listed(&bridge.h).await);
    assert!(held.contains("upstream atlassian may not read PROJ-1"), "{held}");
    bridge.set("errors", Value::Null);
    let again = result(&start(&bridge.h, MAP, &p["membership"]).await);
    let run = listed(&bridge.h).await;
    assert_eq!((&again["run"]["id"], &again["reused"]), (&run["id"], &json!(true)), "{again:#}");
    let held = why(&run);
    assert!(held.starts_with("Waits on ") && !held.contains("upstream"), "{held}");
}

#[tokio::test]
async fn a_read_gives_up_after_30_seconds_and_leaves_restarts_to_the_upstreams_own_limit() {
    let mut bridge = mapping(Over::Http, json!({"timeout_ms": 60_000})).await;
    preview(&bridge.h, MAP).await;
    bridge.set("delays", json!({MAP: 45_000}));
    tokio::time::pause();
    for _ in 0..4 {
        let at = tokio::time::Instant::now();
        let read = preview(&bridge.h, MAP).await["read"].clone();
        assert_eq!(read["detail"], "upstream atlassian did not answer jira_get_issue in 30 seconds", "{read}");
        assert!(at.elapsed() < Duration::from_secs(31), "{:?}", at.elapsed());
    }
    let status = bridge.h.app.health()["upstreams"][0].clone();
    assert_eq!((&status["state"], &status["lastError"]), (&json!("ready"), &Value::Null), "{status}");
}

#[tokio::test]
async fn a_restart_with_the_upstream_down_holds_the_run_and_says_why() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let [a, b, c, ..] = EIGHT;
    let p = preview(&bridge.h, MAP).await;
    result(&start(&bridge.h, MAP, &p["membership"]).await);
    let ta = join(&bridge.h, a).await;
    join(&bridge.h, b).await;
    bridge.done(a);
    let whole = bridge.world.clone();
    bridge.set("errors", json!({"jira_get_issue": "Authentication failed for Jira API (403)."}));
    pick(&bridge.h).await;
    bridge.h.reopen();
    hand_off(&bridge.h, &ta).await;
    pick(&bridge.h).await;
    assert_eq!(launched(&bridge.h), [a, b]);
    let run = listed(&bridge.h).await;
    let why = child_of(&run, c)["why"].as_str().unwrap();
    assert!(why.starts_with("Not read from Jira since inspan started: "), "{why}");
    assert!(why.contains("upstream atlassian may not read PROJ-1"), "{why}");

    bridge.world = whole;
    bridge.set("errors", Value::Null);
    pick(&bridge.h).await;
    assert_eq!(launched(&bridge.h), [a, b, c], "the first whole read after the restart frees C");
    bridge.assert_no_agent_and_no_cli();
}

#[tokio::test]
async fn launch_and_preview_name_the_upstream_problem() {
    let said = |text: &str| json!({"jira_get_issue": text, "jira_search": text});
    let cases = [
        (json!({"errors": said("Authentication failed for Jira API (403).")}), json!({}), "may not read PROJ-1"),
        (
            json!({"errors": said("Issue PROJ-1 not found.")}),
            json!({}),
            "Jira account of upstream atlassian cannot see it",
        ),
        (json!({"errors": said("boom token-1234")}), json!({}), "upstream atlassian answered with an error"),
        (json!({"self_base": "https://jira.other.example/jira"}), json!({}), "point trackers.sites"),
        (json!({"answers": said("not JSON")}), json!({}), "upstream atlassian answered in a format"),
        (json!({"missing_tool": "jira_get_issue"}), json!({}), "upstream atlassian offers no jira_get_issue tool"),
        (json!({}), json!({"deny": ["jira_*"]}), "allow and deny lists of upstream atlassian leave out"),
        (json!({}), json!({"enabled": false}), "upstream atlassian, which trackers.sites names"),
    ];
    for (changes, extra, needle) in cases {
        let mut bridge = mapping(Over::Http, extra).await;
        for (name, value) in changes.as_object().unwrap() {
            bridge.set(name, value.clone());
        }
        let refused = preview_error(&bridge.h).await;
        let (epic, brief) = launch(&bridge.h).await;
        let why = epic["unread"].as_str().unwrap_or_else(|| panic!("{needle}: {epic:#}"));
        for text in [refused.as_str(), why, brief.as_str()] {
            assert!(text.contains(needle), "{needle}: {text}");
            assert!(!text.contains("token-1234") && !text.contains("Jira CLI"), "{text}");
        }
        assert!(why.starts_with(&format!("The Jira read for {MAP} on {SITE} failed: ")), "{why}");
        assert!(runs(&bridge.h).is_empty());
        bridge.assert_no_agent_and_no_cli();
    }
}

#[tokio::test]
async fn launch_names_an_upstream_that_outlasts_its_limit() {
    let late = 60_000;
    for (delays, unread) in [
        (json!({"tools/list": late}), Some("it timed out while upstream atlassian was still connecting.")),
        (json!({MAP: late}), Some("it timed out waiting for upstream atlassian.")),
        (json!({"jira_search": late}), Some("it timed out waiting for upstream atlassian.")),
        (json!({"PROJ-2": late}), None),
    ] {
        let mut bridge = mapping(Over::Http, json!({})).await;
        if delays["tools/list"].is_null() {
            preview(&bridge.h, MAP).await;
        }
        bridge.set("delays", delays.clone());
        bridge.h.app.wf.set_epic_preview_budget(Duration::from_millis(750));
        let (epic, brief) = launch(&bridge.h).await;
        match unread {
            Some(needle) => {
                let why = epic["unread"].as_str().unwrap();
                assert!(why.ends_with(needle) && brief.contains(why), "{delays}: {why}");
            }
            None => {
                let shown = &epic["preview"];
                assert_eq!((&shown["verdict"], &shown["start"]), (&json!("partial"), &json!([])), "{shown:#}");
                let missing = shown["missing"].to_string();
                assert!(missing.contains("PROJ-2 from Jira timed out waiting for upstream atlassian"), "{missing}");
            }
        }
        assert!(runs(&bridge.h).is_empty());
        bridge.assert_no_agent_and_no_cli();
    }
}

#[tokio::test]
async fn a_bound_map_has_twice_launchs_limit() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    preview(&bridge.h, MAP).await;
    bridge.set("delays", json!({"jira_get_issue": 400, "jira_search": 400}));
    bridge.h.app.wf.set_epic_preview_budget(Duration::from_millis(1_800));
    let (epic, _) = launch(&bridge.h).await;
    assert_eq!(keys(&epic["preview"]["start"]), ["PROJ-2", "PROJ-3"], "{epic:#}");
    assert_eq!(epic["preview"]["verdict"], "complete", "{epic:#}");
}

#[tokio::test]
async fn the_board_launches_a_bound_map_and_its_card_starts_the_run() {
    let bridge = mapping(Over::Http, json!({})).await;
    let s = crate::board::start(bridge.h).await;
    let csrf = s.csrf();
    let r = s.post("/api/launch", json!({"issues": [MAP]}), Some(&csrf), Some(&s.base)).await;
    let body: Value = r.json().await.unwrap();
    let row = &body["results"][0];
    assert_eq!(keys(&row["epicRun"]["preview"]["start"]), ["PROJ-2", "PROJ-3"], "{body:#}");
    let brief = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let join_call = brief.lines().find(|l| l.starts_with("async () =>")).unwrap();
    s.h.exec_as(row["thread"].as_str().unwrap(), join_call).await;
    assert!(runs(&s.h).is_empty(), "nothing starts before the approval");
    let card = s.h.app.wf.cards().unwrap().remove(0);
    s.h.app.wf.answer(&card.id, "start run").await.unwrap();
    assert_eq!(launched(&s.h), [MAP, "PROJ-2", "PROJ-3"]);
    assert!(s.h.app.store.jira_requests().unwrap().is_empty() && s.h.jira.calls().is_empty());
}

#[tokio::test]
async fn discovery_of_a_bound_map_names_what_failed_and_asks_no_one() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    map_ticket(&bridge.h).await;
    bridge.set("errors", json!({"PROJ-4": "boom"}));
    let found = discover(&bridge.h).await;
    assert_eq!((&found["status"], &found["asked"]), (&json!("incomplete"), &json!([])), "{found:#}");
    let failed = &found["failed"][0];
    assert_eq!(failed["key"], "PROJ-4", "{found:#}");
    assert!(failed["why"].as_str().unwrap().contains("upstream atlassian answered with an error"), "{found:#}");
    let next = found["next"].as_str().unwrap();
    assert!(next.contains("again through upstream atlassian"), "{next}");
    assert!(!next.contains("5 minutes") && !next.contains("retry: true"), "{next}");

    bridge.set("errors", Value::Null);
    let found = discover(&bridge.h).await;
    assert_eq!(found["status"], "complete", "the next read is live: {found:#}");
    bridge.assert_no_agent_and_no_cli();
}

#[tokio::test]
async fn discovery_of_a_bound_map_asks_again_for_a_child_only_a_connector_reads() {
    let mut bridge = mapping(Over::Http, json!({})).await;
    let other = "https://jira.other.example/jira/browse/OTHER-1";
    let list: Vec<String> = EIGHT.iter().map(|k| format!("* {k}")).collect();
    let text = format!("h2. Children\n{}\n* {other}\n", list.join("\n"));
    bridge.put(MAP, ticket(MAP, &text, "To Do", "new"));
    map_ticket(&bridge.h).await;
    let found = discover(&bridge.h).await;
    assert_eq!((&found["status"], keys(&found["asked"])), (&json!("waiting"), vec!["OTHER-1"]), "{found:#}");
    let answer = json!({"request": found["asked"][0]["request"], "ref": other, "site": "jira.other.example/jira",
        "error": "failed"});
    assert_eq!(bridge.h.wf("mcp:map", "jira.answer", answer).await["status"], "accepted");

    let found = discover(&bridge.h).await;
    assert_eq!((&found["status"], keys(&found["failed"])), (&json!("incomplete"), vec!["OTHER-1"]), "{found:#}");
    let next = found["next"].as_str().unwrap();
    assert!(next.contains("retry: true") && next.contains("5 minutes") && !next.contains("upstream"), "{next}");
    let retry = format!("async () => wf.flow.discover({{ epic: '{BASE}/browse/{MAP}', retry: true }})");
    let found = result(&bridge.h.exec_as("mcp:map", &retry).await);
    assert_eq!(keys(&found["asked"]), ["OTHER-1"], "{found:#}");
}

#[tokio::test]
async fn doctor_names_what_keeps_a_bound_site_from_being_read() {
    let check = |bridge: &Bridge| doctor::jira_sites(Some(&bridge.h.config), Some(&bridge.h.app.health()));
    let said = |f: &Findings| (f.problems.join("\n"), f.warnings.join("\n"), f.info.join("\n"));

    let bridge = mapping(Over::Http, json!({})).await;
    let (problems, warnings, _) = said(&check(&bridge));
    assert!(problems.is_empty() && warnings.contains("upstream atlassian is not connected"), "{problems} {warnings}");
    assert!(bridge.calls().is_empty(), "doctor sends Jira nothing");
    bridge.h.app.upstreams.tools().await;
    let (problems, warnings, info) = said(&check(&bridge));
    assert!(problems.is_empty() && warnings.is_empty(), "{problems} {warnings}");
    assert!(info.contains("upstream atlassian is connected"), "{info}");
    assert!(bridge.calls().is_empty(), "doctor sends Jira nothing");

    for (changes, extra, needle) in [
        (json!({"missing_tool": "jira_search"}), json!({}), "offers no jira_search tool"),
        (json!({"dropped_arguments": {"jira_get_issue": "expand"}}), json!({}), "not a supported version"),
        (json!({"argument_schemas": {"fields": {"type": "array"}}}), json!({}), "not a supported version"),
        (
            json!({"argument_schemas": {"limit": {"type": "integer", "maximum": 25}}}),
            json!({}),
            "the jira_search tool of upstream atlassian does not take the arguments",
        ),
        (json!({}), json!({"allow": ["jira_get_issue"]}), "leave out jira_search"),
        (
            json!({}),
            json!({"allow": ["jira_get_issue"], "http": {"url": "http://127.0.0.1:9/mcp"}}),
            "leave out jira_search",
        ),
        (json!({}), json!({"enabled": false}), "is not running; enable it and restart inspan"),
        (json!({}), json!({"http": {"url": "http://127.0.0.1:9/mcp"}}), "upstream atlassian is unavailable ("),
    ] {
        let mut bridge = mapping(Over::Http, extra).await;
        for (name, value) in changes.as_object().unwrap() {
            bridge.set(name, value.clone());
        }
        bridge.h.app.upstreams.tools().await;
        let (problems, ..) = said(&check(&bridge));
        assert!(problems.starts_with("trackers.sites.") && problems.contains(needle), "{needle}: {problems}");
    }

    let cli = by_cli();
    let quiet = doctor::jira_sites(Some(&cli.config), Some(&cli.app.health()));
    assert_eq!(said(&quiet), Default::default(), "a site read by the CLI is not checked here");
    let mut moved =
        json!({"upstreams": [{"name": "atlassian", "transport": "http", "http": {"url": "http://127.0.0.1:9/mcp"}}]});
    moved["trackers"] = trackers(SITE, bound());
    let moved = Config::from_value(moved).unwrap();
    let (problems, ..) = said(&doctor::jira_sites(Some(&moved), Some(&cli.app.health())));
    assert!(problems.contains("restart inspan to apply the config"), "{problems}");
}
