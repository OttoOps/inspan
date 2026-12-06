use crate::common::*;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::{Failure, Gate, Rule, github_issue, project};
use inspan::field;
use inspan::store::Pending;
use serde_json::{Value, json};

const REPO: &str = "acme/widgets";
const TOOLS: &str = "acme/tools";
const FLOW: &str = "flow";

fn flowing(max: usize) -> H {
    flowing_with(max, "ask")
}

fn flowing_with(max: usize, launch: &str) -> H {
    capped(max.max(8), max, launch)
}

fn capped(total: usize, max: usize, launch: &str) -> H {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": total,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": max, "launch": launch},
    }));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h
}

fn issue(h: &H, repo: &str, number: u64, labels: &[&str], day: u32) {
    let created = format!("2026-10-{day:02}T09:00:00Z");
    h.github.set_issue(repo, github_issue(number, &format!("Issue {number}"), labels, &created));
}

async fn flow(h: &H) -> Value {
    result(&h.exec("async () => wf.flow()").await)
}

async fn graph(h: &H) -> Value {
    h.app.wf.flow(true).await.unwrap()
}

fn labels(list: &Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
}

async fn ticket(h: &H, thread: &str, label: &str) {
    h.fake.put(inspan::fake::thread(thread, "running", T0));
    h.wf(thread, "join", json!({"parent": BOARD, "label": label, "role": "ticket"})).await;
}

#[tokio::test]
async fn the_queue_runs_by_priority_then_milestone_due_date_then_age() {
    let h = flowing(3);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW, "priority: low"], 2);
    issue(&h, REPO, 3, &[FLOW, "priority: high"], 9);
    issue(&h, TOOLS, 4, &[FLOW, "Priority: Medium"], 8);
    issue(&h, REPO, 5, &[FLOW, "priority: medium"], 3);
    issue(&h, REPO, 6, &[FLOW, "priority: medium"], 1);
    issue(&h, REPO, 7, &[FLOW, "priority: medium"], 2);
    h.github.set_milestone(REPO, 5, "v0.7.0", Some("2026-11-30T00:00:00Z"));
    h.github.set_milestone(TOOLS, 4, "v0.8.0", Some("2026-12-31T00:00:00Z"));
    h.github.set_milestone(REPO, 7, "someday", None);

    let f = flow(&h).await;

    assert_eq!(
        labels(&f["queue"]),
        ["widgets#3", "widgets#5", "tools#4", "widgets#6", "widgets#7", "widgets#2", "widgets#1"]
    );
    let first = &f["queue"][0];
    assert_eq!(first["repo"], REPO);
    assert_eq!(first["url"], "https://github.com/acme/widgets/issues/3");
    assert_eq!(first["priority"], "high");
    assert_eq!(f["queue"][1]["milestone"], json!({"title": "v0.7.0", "dueOn": "2026-11-30T00:00:00Z"}));
    assert_eq!(f["queue"][6]["priority"], Value::Null);
    assert_eq!(f["enabled"], true);
    assert_eq!(f["launch"], "ask");
}

#[tokio::test]
async fn blocked_external_ticketed_and_unlabelled_issues_stay_out_of_the_queue() {
    let h = flowing(3);
    issue(&h, REPO, 10, &[FLOW], 1);
    issue(&h, REPO, 11, &[FLOW, "priority: high"], 2);
    issue(&h, REPO, 12, &[FLOW, "blocked: external"], 3);
    issue(&h, REPO, 13, &["priority: high"], 4);
    issue(&h, REPO, 14, &[FLOW], 5);
    issue(&h, REPO, 15, &[FLOW], 6);
    issue(&h, REPO, 16, &[FLOW], 7);
    issue(&h, TOOLS, 17, &[FLOW], 8);
    issue(&h, REPO, 18, &[FLOW], 9);
    issue(&h, REPO, 19, &[FLOW], 10);
    h.github.set_blockers(REPO, 11, &[(REPO, 10), (TOOLS, 17)]);
    h.github.set_blockers(REPO, 18, &[(REPO, 19)]);
    h.github.close_issue(REPO, 19);
    h.github.set_parent(REPO, 15, (REPO, 14));
    h.github.set_parent(REPO, 16, (REPO, 10));
    ticket(&h, "mcp:t14", "widgets#14").await;

    let f = flow(&h).await;

    assert_eq!(labels(&f["queue"]), ["widgets#10", "widgets#16", "tools#17", "widgets#18"]);
    assert_eq!(f["queue"][3]["unblockedBy"][0]["label"], "widgets#19");
    assert_eq!(f["queue"][1]["parent"]["label"], "widgets#10");
    assert_eq!(labels(&f["blocked"]), ["widgets#11", "widgets#12"]);
    assert_eq!(labels(&f["blocked"][0]["blockers"]), ["widgets#10", "tools#17"]);
    assert_eq!(f["blocked"][0]["external"], false);
    assert_eq!(f["blocked"][1]["external"], true);
    assert_eq!(f["blocked"][1]["blockers"], json!([]));
    assert_eq!(labels(&f["running"]), ["widgets#14"]);
}

#[tokio::test]
async fn free_slots_are_max_tickets_minus_open_flow_tickets() {
    let h = flowing(3);
    issue(&h, REPO, 1, &[FLOW], 1);
    ticket(&h, "mcp:t1", "widgets#1").await;
    ticket(&h, "mcp:t2", "tools#2").await;
    ticket(&h, "mcp:t3", "gadgets#3").await;
    ticket(&h, "mcp:t4", "widgets#4").await;
    h.wf("mcp:t4", "send", json!({"kind": "handoff", "body": "done"})).await;

    let f = flow(&h).await;

    assert_eq!(f["maxTickets"], 3);
    assert_eq!(f["free"], 1);
    assert_eq!(f["queue"], json!([]));
    let running = f["running"].as_array().unwrap();
    assert_eq!(labels(&f["running"]), ["widgets#1", "tools#2"]);
    assert_eq!(running[0]["thread"], "mcp:t1");
    assert_eq!(running[0]["repo"], REPO);
    assert_eq!(running[1]["url"], "https://github.com/acme/tools/issues/2");
}

#[tokio::test]
async fn a_launch_not_yet_joined_takes_a_slot_and_free_slots_never_go_below_zero() {
    let h = flowing(1);
    issue(&h, TOOLS, 9, &[FLOW], 1);
    ticket(&h, "mcp:t1", "widgets#1").await;
    let params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    let pending = Pending {
        parent: BOARD.into(),
        label: "tools#9".into(),
        role: "ticket".into(),
        params,
        at: T0.into(),
        reported: false,
        thread: None,
        link: None,
        project: None,
        identity: Default::default(),
        brief: None,
        nudged: None,
        unlinked: false,
        launch: Default::default(),
        launch_id: None,
        profile: None,
    };
    h.app.store.pending_put(&pending).unwrap();

    let f = flow(&h).await;

    assert_eq!(f["free"], 0);
    assert_eq!(labels(&f["running"]), ["widgets#1", "tools#9"]);
    assert_eq!(f["running"][1]["thread"], Value::Null);
    assert_eq!(f["queue"], json!([]));
}

#[tokio::test]
async fn the_queue_reads_every_page_of_a_repo() {
    let h = flowing(2);
    for n in 1..=5 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    issue(&h, REPO, 6, &[], 6);
    h.github.set_issue_page(2);

    let f = flow(&h).await;

    assert_eq!(labels(&f["queue"]), ["widgets#1", "widgets#2", "widgets#3", "widgets#4", "widgets#5"]);
    let reads: Vec<Value> = h.github.calls().into_iter().filter(|c| c["operation"] == "flowIssues").collect();
    assert_eq!(reads.len(), 4);
    assert_eq!(reads[0]["variables"]["label"], FLOW);
}

#[tokio::test]
async fn every_page_of_a_repo_runs_as_the_identity_of_its_first_page() {
    let h = flowing(2);
    for n in 1..=5 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    h.github.set_issue_page(2);
    h.github.set_identities(vec![Ok(Some("ghs_app".into())), Err("GitHub answered 502".into())]);

    let f = flow(&h).await;

    assert_eq!(labels(&f["queue"]), ["widgets#1", "widgets#2", "widgets#3", "widgets#4", "widgets#5"]);
    let ran = |repo: &str| -> Vec<Value> {
        let reads = h.github.calls().into_iter().filter(|c| c["operation"] == "flowIssues");
        reads.filter(|c| c["variables"]["name"] == repo).map(|c| c["as"].clone()).collect()
    };
    let widgets = ran("widgets");
    assert_eq!(widgets.len(), 3, "{widgets:?}");
    assert!(widgets.iter().all(|w| *w == widgets[0]), "a failed mint split the read: {widgets:?}");
    let tools = ran("tools");
    assert!(!tools.is_empty() && tools.iter().all(|t| *t == tools[0]), "{tools:?}");
    assert_ne!(widgets[0], tools[0], "each repository's read chooses its own identity");
}

#[tokio::test]
async fn a_transferred_repositorys_pr_file_pages_run_as_the_identity_of_its_first_page() {
    let h = flowing(2);
    let moved = "other/widgets";
    h.github.add_repo(moved);
    h.github.alias_repo(REPO, moved);
    issue(&h, moved, 30, &[], 7);
    let files = ["src/a.rs", "src/b.rs", "src/c.rs"];
    h.github.set_pr(moved, 300, open_pr(300, "main", "feat/30-big", "Closes #30", &[(moved, 30)], &files));
    h.github.set_pr_file_page(2);
    h.github.set_identities(vec![Err("GitHub answered 502".into()), Ok(Some("ghs_app".into()))]);

    graph(&h).await;

    let calls = h.github.calls();
    let tails: Vec<usize> = (0..calls.len()).filter(|i| calls[*i]["operation"] == "flowPrFiles").collect();
    assert!(!tails.is_empty(), "{:?}", h.github.operations());
    for t in tails {
        let first = calls[..t].iter().rev().find(|c| c["variables"]["withPrFiles"] == true).unwrap();
        assert_eq!(
            calls[t]["as"],
            first["as"],
            "{:?}",
            calls.iter().map(|c| (&c["operation"], &c["as"])).collect::<Vec<_>>()
        );
        assert_eq!(calls[t]["variables"]["owner"], "other", "the tail reads the repository GitHub answered with");
    }
}

fn node<'a>(f: &'a Value, id: &str) -> &'a Value {
    f["graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .unwrap_or_else(|| panic!("no node {id}: {f}"))
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

async fn gadget_ticket(h: &H) {
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-gadgets", "/src/gadgets")]);
    h.remotes.set("/src/gadgets", "git@github.com:acme/gadgets.git");
    h.github.set_issue("acme/gadgets", github_issue(3, "Gadget work", &[], "2026-10-20T09:00:00Z"));
    let mut th = inspan::fake::thread("mcp:g3", "running", T0);
    th["projectId"] = json!("p-gadgets");
    h.fake.put(th);
    h.wf("mcp:g3", "join", json!({"parent": BOARD, "label": "gadgets#3", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();
}

#[tokio::test]
async fn the_graph_covers_flow_issues_and_active_tickets_with_their_edges() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW, "track: board"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[], 3);
    issue(&h, REPO, 4, &[FLOW], 4);
    issue(&h, REPO, 5, &[], 5);
    issue(&h, REPO, 6, &["priority: high"], 6);
    issue(&h, TOOLS, 7, &[], 7);
    issue(&h, REPO, 10, &[FLOW], 10);
    issue(&h, REPO, 11, &[FLOW], 11);
    h.github.set_blockers(REPO, 2, &[(REPO, 1), (REPO, 3)]);
    h.github.close_issue(REPO, 3);
    h.github.set_parent(REPO, 4, (REPO, 5));
    h.github.set_milestone(REPO, 4, "v0.9.0", None);
    h.github.set_blockers(REPO, 6, &[(TOOLS, 7)]);
    h.github.set_parent(REPO, 11, (REPO, 10));
    ticket(&h, "mcp:t6", "widgets#6").await;
    gadget_ticket(&h).await;
    h.github.set_blockers("acme/gadgets", 3, &[(REPO, 11)]);
    let before = h.github.calls().len();

    let f = graph(&h).await;

    let ops: Vec<String> = h.github.operations()[before..].to_vec();
    assert_eq!(ops, ["flowIssues", "flowIssues", "flowTickets"]);
    let g = &f["graph"];
    let all: Vec<&str> = g["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap()).collect();
    assert_eq!(
        all,
        [
            "acme/gadgets#3",
            "acme/tools#7",
            "acme/widgets#1",
            "acme/widgets#2",
            "acme/widgets#3",
            "acme/widgets#4",
            "acme/widgets#5",
            "acme/widgets#6",
            "acme/widgets#10",
            "acme/widgets#11"
        ]
    );
    assert_eq!(
        g["edges"],
        json!([
            {"from": "acme/gadgets#3", "to": "acme/widgets#11", "kind": "blockedBy", "source": "github"},
            {"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"},
            {"from": "acme/widgets#2", "to": "acme/widgets#3", "kind": "blockedBy", "source": "github"},
            {"from": "acme/widgets#4", "to": "acme/widgets#5", "kind": "parent", "source": "github"},
            {"from": "acme/widgets#6", "to": "acme/tools#7", "kind": "blockedBy", "source": "github"},
            {"from": "acme/widgets#11", "to": "acme/widgets#10", "kind": "parent", "source": "github"},
        ])
    );

    let one = node(&f, "acme/widgets#1");
    assert_eq!(one["tracked"], true);
    assert_eq!(one["flowList"], "queue");
    assert_eq!(one["ready"], true);
    assert_eq!(one["external"], false);
    assert_eq!(ids(&one["unlocks"]), ["acme/widgets#2"]);
    assert_eq!((one["track"].as_str(), one["trackBy"].as_str()), (Some("board"), Some("label")));
    assert_eq!(one["ticket"], Value::Null);

    let two = node(&f, "acme/widgets#2");
    assert_eq!(two["flowList"], "blocked");
    assert_eq!((two["ready"].as_bool(), two["external"].as_bool()), (Some(false), Some(false)));
    assert_eq!(ids(&two["blockedBy"]), ["acme/widgets#1", "acme/widgets#3"]);
    assert_eq!((two["track"].as_str(), two["trackBy"].as_str()), (Some("board"), Some("component")));

    let three = node(&f, "acme/widgets#3");
    assert_eq!(three["tracked"], false);
    assert_eq!(three["state"], "closed");
    assert_eq!(three["title"], "Issue 3");
    assert_eq!(three["url"], "https://github.com/acme/widgets/issues/3");

    let four = node(&f, "acme/widgets#4");
    assert_eq!(four["parent"], "acme/widgets#5");
    assert_eq!(four["milestone"]["title"], "v0.9.0");
    assert_eq!((four["track"].as_str(), four["trackBy"].as_str()), (Some("widgets#5"), Some("epic")));
    let five = node(&f, "acme/widgets#5");
    assert_eq!((five["tracked"].as_bool(), five["state"].as_str()), (Some(true), Some("open")));
    assert_eq!(ids(&five["subIssues"]), ["acme/widgets#4"]);
    assert_eq!((five["track"].as_str(), five["trackBy"].as_str()), (Some("widgets#5"), Some("epic")));

    let six = node(&f, "acme/widgets#6");
    assert_eq!(six["tracked"], true);
    assert_eq!(six["flowList"], Value::Null);
    assert_eq!(six["priority"], "high");
    assert_eq!(six["ticket"]["thread"], "mcp:t6");
    assert_eq!(six["ticket"]["status"], "running");
    assert_eq!(six["external"], false);
    assert_eq!((six["track"].as_str(), six["trackBy"].as_str()), (Some("tools#7"), Some("component")));

    let ten = node(&f, "acme/widgets#10");
    assert_eq!(ids(&ten["subIssues"]), ["acme/widgets#11"]);
    assert_eq!(node(&f, "acme/widgets#11")["parent"], "acme/widgets#10");
    assert_eq!(ids(&node(&f, "acme/widgets#11")["unlocks"]), ["acme/gadgets#3"]);

    let gadget = node(&f, "acme/gadgets#3");
    assert_eq!(gadget["title"], "Gadget work");
    assert_eq!(gadget["ticket"]["thread"], "mcp:g3");
    assert_eq!(gadget["tracked"], true);
}

#[tokio::test]
async fn a_node_is_external_by_label_or_when_every_open_blocker_is_outside_the_tracked_repos() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW, "Blocked: External"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    issue(&h, REPO, 4, &[FLOW], 4);
    issue(&h, REPO, 5, &["priority: low"], 5);
    h.github.set_blockers(REPO, 2, &[("acme/outside", 9)]);
    h.github.set_blockers(REPO, 3, &[("acme/outside", 9), (TOOLS, 7)]);
    h.github.set_issue(TOOLS, github_issue(8, "Tool fix", &[], "2026-10-01T09:00:00Z"));
    h.github.set_blockers(REPO, 4, &[(TOOLS, 8)]);
    h.github.close_issue(TOOLS, 8);
    h.github.set_blockers(REPO, 5, &[("acme/outside", 9)]);
    ticket(&h, "mcp:t5", "widgets#5").await;

    let f = graph(&h).await;

    let ext = |id: &str| (node(&f, id)["external"].as_bool().unwrap(), node(&f, id)["ready"].as_bool().unwrap());
    assert_eq!(ext("acme/widgets#1"), (true, false));
    assert_eq!(ext("acme/widgets#2"), (true, false));
    assert_eq!(ext("acme/widgets#3"), (false, false));
    assert_eq!(ext("acme/widgets#4"), (false, true));
    assert_eq!(ext("acme/widgets#5"), (true, false));
    assert_eq!(node(&f, "acme/widgets#5")["ticket"]["thread"], "mcp:t5");
    assert_eq!(node(&f, "acme/outside#9")["tracked"], false);
    assert_eq!(f["blocked"].as_array().unwrap().iter().find(|b| b["label"] == "widgets#2").unwrap()["external"], false);
}

#[tokio::test]
async fn the_ticket_reads_share_one_query_per_fifty_tickets() {
    let h = flowing(80);
    for n in 1..=60 {
        issue(&h, REPO, n, &[], 1);
        h.github.close_issue(REPO, n);
        ticket(&h, &format!("mcp:t{n}"), &format!("widgets#{n}")).await;
    }
    let before = h.github.calls().len();

    let f = graph(&h).await;

    let ops: Vec<String> = h.github.operations()[before..].to_vec();
    assert_eq!(ops, ["flowIssues", "flowIssues", "flowTickets", "flowTickets"]);
    assert_eq!(f["graph"]["nodes"].as_array().unwrap().len(), 60);
    let missing: Vec<&Value> =
        f["graph"]["nodes"].as_array().unwrap().iter().filter(|n| !n["ticket"]["thread"].is_string()).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[tokio::test]
async fn with_no_flow_block_the_graph_discovers_t3_project_repos_and_reads_their_dag() {
    let h = H::new();
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[], 2);
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    let mut th = inspan::fake::thread("mcp:t1", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();
    let before = h.github.calls().len();

    let f = graph(&h).await;

    assert_eq!(h.github.operations()[before..], ["flowIssues"]);
    assert_eq!(f["enabled"], false);
    assert_eq!(f["launch"], Value::Null);
    assert_eq!(f["maxTickets"], 0);
    assert_eq!(f["queue"], json!([]));
    let n1 = node(&f, "acme/widgets#1");
    assert_eq!(n1["tracked"], true);
    assert_eq!(n1["title"], "Issue 1");
    assert_eq!(n1["ticket"]["thread"], "mcp:t1");
    assert_eq!((n1["track"].as_str(), n1["trackBy"].as_str()), (Some("widgets#1"), Some("component")));
    let n2 = node(&f, "acme/widgets#2");
    assert_eq!(ids(&n2["blockedBy"]), ["acme/widgets#1"]);
    assert_eq!(
        f["graph"]["edges"],
        json!([{"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"}])
    );
}

#[tokio::test]
async fn with_no_flow_block_the_flow_is_off_and_reads_nothing() {
    let h = H::new();

    let f = flow(&h).await;

    assert_eq!(
        f,
        json!({"enabled": false, "launch": null, "maxTickets": 0, "maxTicketsTotal": 8, "active": 0, "free": 0, "running": [], "queue": [], "blocked": [],
               "skipped": []})
    );
    assert_eq!(graph(&h).await["graph"], json!({"nodes": [], "edges": [], "warnings": []}));
    assert!(h.github.calls().is_empty());
}

#[tokio::test]
async fn a_repo_github_cannot_read_fails_the_call() {
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2}}));
    let h = H::build(Vec::new(), cfg.unwrap());
    issue(&h, REPO, 1, &[FLOW], 1);

    let out = h.exec("async () => wf.flow()").await;

    assert!(err_text(&out).contains("reading acme/tools's issues failed"), "{}", out.text);
    h.github.add_repo(TOOLS);
    h.github.unreachable();
    let out = h.exec("async () => wf.flow()").await;
    assert!(err_text(&out).contains("not logged in"), "{}", out.text);
}

#[tokio::test]
async fn wf_flow_is_in_the_catalog_with_its_signature() {
    let h = H::new();
    let out = h.app.search(r#"async () => catalog.find(t => t.name === "wf.flow").signature"#).await;
    let sig = ok_json(&out)["result"].as_str().unwrap().to_string();
    assert!(sig.contains("wf.flow(input?: { graph?: boolean }): Promise<{ enabled: boolean;"), "{sig}");
    assert!(sig.contains("graph?: { nodes:"), "{sig}");
    assert!(sig.contains(r#"source: "github" | "body" | "git" | "code""#), "{sig}");
    assert!(sig.contains("warnings: {"), "{sig}");
    assert!(sig.contains("queue:"), "{sig}");
}

fn config_error(flow: Value) -> (String, String) {
    let e = Config::from_value(json!({ "flow": flow })).unwrap_err();
    (field::of(&e).to_string(), format!("{e:#}"))
}

#[test]
fn the_flow_block_is_validated() {
    let ok = json!({"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 2});
    let cfg = Config::from_value(json!({ "flow": ok })).unwrap();
    let flow = cfg.flow.unwrap();
    assert_eq!(flow.launch, inspan::config::Launch::Ask);
    assert_eq!(flow.max_tickets, Some(2));

    let auto = Config::from_value(
        json!({"flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "auto"}}),
    );
    assert_eq!(auto.unwrap().flow.unwrap().launch, inspan::config::Launch::Auto);

    let (at, msg) = config_error(json!({"repos": [], "optIn": {"label": FLOW}, "maxTickets": 1}));
    assert_eq!(at, "flow.repos");
    assert!(msg.contains("at least one"), "{msg}");
    let (at, msg) = config_error(json!({"repos": [REPO, "widgets"], "optIn": {"label": FLOW}, "maxTickets": 1}));
    assert_eq!(at, "flow.repos.1");
    assert!(msg.contains("not an owner/name"), "{msg}");
    let (at, msg) = config_error(json!({"repos": [REPO, "Acme/Widgets"], "optIn": {"label": FLOW}, "maxTickets": 1}));
    assert_eq!(at, "flow.repos.1");
    assert!(msg.contains("twice"), "{msg}");
    let (at, msg) = config_error(json!({"repos": [REPO, "other/widgets"], "optIn": {"label": FLOW}, "maxTickets": 1}));
    assert_eq!(at, "flow.repos.1");
    assert!(msg.contains("share the name widgets"), "{msg}");
    let (at, _) = config_error(json!({"repos": [REPO], "optIn": {"label": " "}, "maxTickets": 1}));
    assert_eq!(at, "flow.optIn.label");
    let (at, _) = config_error(json!({"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 0}));
    assert_eq!(at, "flow.maxTickets");
    let (_, msg) = config_error(json!({"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "now"}));
    assert!(msg.contains("now"), "{msg}");
    let (_, msg) = config_error(json!({"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 1, "project": 3}));
    assert!(msg.contains("project"), "{msg}");

    // Optional repos, optIn, includeRepos/excludeRepos, and graph-only flow blocks.
    let no_opt_in = Config::from_value(json!({"flow": {"repos": [REPO], "maxTickets": 1}})).unwrap().flow.unwrap();
    assert!(no_opt_in.opt_in.is_none());
    assert_eq!(no_opt_in.launch, inspan::config::Launch::Ask);
    assert!(no_opt_in.queue_enabled());

    let discovered = Config::from_value(
        json!({"flow": {"includeRepos": [REPO], "excludeRepos": [TOOLS], "optIn": {"milestone": "v1.0"}, "maxTickets": 2}}),
    )
    .unwrap()
    .flow
    .unwrap();
    assert!(discovered.repos.is_none());
    assert_eq!(discovered.include_repos, [REPO]);
    assert_eq!(discovered.exclude_repos, [TOOLS]);
    assert_eq!(discovered.opt_in.as_ref().unwrap().milestone.as_deref(), Some("v1.0"));
    assert_eq!(discovered.launch, inspan::config::Launch::Ask);

    let graph_only = Config::from_value(json!({"flow": {"excludeRepos": [TOOLS]}})).unwrap().flow.unwrap();
    assert!(!graph_only.queue_enabled());
    assert_eq!(graph_only.launch, inspan::config::Launch::Off);

    let (at, _) = config_error(json!({"launch": "ask"}));
    assert_eq!(at, "flow.maxTickets");
    let (at, _) = config_error(json!({"launch": "auto"}));
    assert_eq!(at, "flow.maxTickets");
    let (at, _) = config_error(json!({"optIn": {}, "maxTickets": 1}));
    assert_eq!(at, "flow.optIn");
    let (at, _) = config_error(json!({"optIn": {"milestone": " "}, "maxTickets": 1}));
    assert_eq!(at, "flow.optIn.milestone");
    let (at, msg) = config_error(json!({"includeRepos": ["widgets"]}));
    assert_eq!(at, "flow.includeRepos.0");
    assert!(msg.contains("not an owner/name"), "{msg}");
    let (at, msg) = config_error(json!({"includeRepos": [REPO, "Acme/Widgets"]}));
    assert_eq!(at, "flow.includeRepos.1");
    assert!(msg.contains("twice"), "{msg}");
    let (at, msg) = config_error(json!({"excludeRepos": ["widgets"]}));
    assert_eq!(at, "flow.excludeRepos.0");
    assert!(msg.contains("not an owner/name"), "{msg}");
    let (at, msg) = config_error(json!({"excludeRepos": [REPO, "Acme/Widgets"]}));
    assert_eq!(at, "flow.excludeRepos.1");
    assert!(msg.contains("twice"), "{msg}");
}

fn flow_cards(h: &H) -> Vec<Value> {
    h.app
        .wf
        .cards()
        .unwrap()
        .into_iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .filter(|c| c["kind"] == "flow")
        .collect()
}

async fn next(h: &H) -> Value {
    result(&h.exec("async () => wf.flow.next()").await)
}

async fn reconcile(h: &H) {
    h.app.wf.reconcile().await.unwrap();
}

#[tokio::test]
async fn in_ask_mode_a_handoff_raises_a_launch_card_for_the_top_ready_issue() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW, "priority: low"], 3);
    issue(&h, REPO, 4, &[FLOW, "priority: high"], 4);
    issue(&h, REPO, 9, &[], 5);
    h.github.set_blockers(REPO, 4, &[(REPO, 9)]);
    h.github.close_issue(REPO, 9);
    ticket(&h, "mcp:t1", "widgets#1").await;
    ticket(&h, "mcp:t2", "widgets#2").await;

    reconcile(&h).await;
    assert!(flow_cards(&h).is_empty());
    h.wf("mcp:t1", "send", json!({"kind": "handoff", "body": "done"})).await;

    let c = flow_cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(
        c[0]["text"],
        "Launch widgets#4 next? (priority: high, unblocked by #9), here: https://github.com/acme/widgets/issues/4"
    );
    assert_eq!(c[0]["options"], json!(["launch", "skip"]));
    assert_eq!(c[0]["label"], "widgets#4");
    assert_eq!(c[0]["ticket"], Value::Null);
    assert_eq!(c[0]["flow"]["url"], "https://github.com/acme/widgets/issues/4");
    reconcile(&h).await;
    assert_eq!(flow_cards(&h).len(), 1);
    assert!(h.fake.launched().is_empty());

    let id = c[0]["id"].as_str().unwrap();
    let r = h.app.wf.answer(id, "launch").await.unwrap();
    assert_eq!(r["launched"]["ok"], true);
    assert_eq!(h.fake.launched()[0]["title"], "widgets#4: Issue 4");
    assert!(flow_cards(&h).is_empty());
    reconcile(&h).await;
    assert!(flow_cards(&h).is_empty());
    let f = flow(&h).await;
    assert_eq!(f["free"], 0);
    assert_eq!(labels(&f["queue"]), ["widgets#3"]);
    assert_eq!(labels(&f["skipped"]), ["widgets#1"]);
}

#[tokio::test]
async fn in_auto_mode_a_handoff_launches_the_next_issue_and_posts_a_feed_event() {
    let h = flowing_with(1, "auto");
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW, "priority: high"], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    ticket(&h, "mcp:t1", "widgets#1").await;

    h.wf("mcp:t1", "send", json!({"kind": "handoff", "body": "done"})).await;

    let launched = h.fake.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(launched[0]["title"], "widgets#2: Issue 2");
    assert_eq!(launched[0]["projectId"], "p-widgets");
    assert!(flow_cards(&h).is_empty());
    let feed = h.app.wf.feed(10).unwrap();
    assert!(
        feed.iter().any(|m| m["kind"] == "event" && m["head"] == "Flow launched widgets#2 (priority: high)"),
        "{feed:?}"
    );
    reconcile(&h).await;
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test]
async fn an_auto_launch_that_fails_skips_the_issue_instead_of_retrying_it() {
    let h = flowing_with(1, "auto");
    issue(&h, TOOLS, 5, &[FLOW], 1);

    let r = next(&h).await;

    assert_eq!(r["picked"][0]["launched"]["ok"], false);
    assert!(h.fake.launched().is_empty());
    let f = flow(&h).await;
    assert_eq!(labels(&f["skipped"]), ["tools#5"]);
    assert_eq!(next(&h).await["reason"], "no ready issue to launch");
}

#[tokio::test]
async fn with_launch_off_nothing_launches_and_nothing_is_read() {
    let h = flowing_with(1, "off");
    issue(&h, REPO, 1, &[FLOW], 1);
    ticket(&h, "mcp:t1", "widgets#1").await;

    h.wf("mcp:t1", "send", json!({"kind": "handoff", "body": "done"})).await;
    let r = next(&h).await;

    assert_eq!(r["launch"], "off");
    assert_eq!(r["picked"], json!([]));
    assert!(r["reason"].as_str().unwrap().contains("off"), "{r}");
    assert!(flow_cards(&h).is_empty());
    assert!(h.fake.launched().is_empty());
    assert!(h.github.calls().is_empty());
}

#[tokio::test]
async fn an_issue_becomes_ready_on_the_next_reconcile_tick_after_its_last_blocker_closes() {
    let h = flowing(1);
    issue(&h, REPO, 5, &[FLOW], 1);
    issue(&h, REPO, 6, &[], 2);
    issue(&h, TOOLS, 7, &[], 3);
    h.github.set_blockers(REPO, 5, &[(REPO, 6), (TOOLS, 7)]);

    reconcile(&h).await;
    assert!(flow_cards(&h).is_empty());
    h.github.close_issue(REPO, 6);
    reconcile(&h).await;
    assert!(flow_cards(&h).is_empty());
    h.github.close_issue(TOOLS, 7);
    reconcile(&h).await;

    let c = flow_cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["label"], "widgets#5");
    assert!(c[0]["text"].as_str().unwrap().contains("(priority: none, unblocked by #6, tools#7)"), "{}", c[0]["text"]);
}

fn error_cards(h: &H) -> Vec<String> {
    h.app
        .wf
        .cards()
        .unwrap()
        .into_iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .filter(|c| c["kind"] == "error")
        .map(|c| c["text"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn at_the_global_cap_every_launch_path_is_refused_and_the_queue_waits() {
    let h = capped(2, 2, "auto");
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    ticket(&h, "mcp:t8", "gadgets#8").await;
    ticket(&h, "mcp:t9", "other#9").await;

    let f = flow(&h).await;
    assert_eq!(f["maxTickets"], 2);
    assert_eq!(f["maxTicketsTotal"], 2);
    assert_eq!(f["running"], json!([]), "neither ticket is in a flow repo");
    assert_eq!(f["free"], 0, "the global cap holds the flow's own free slots");
    assert_eq!(labels(&f["queue"]), ["widgets#1", "widgets#2"]);

    let r = next(&h).await;
    assert_eq!(r["picked"], json!([]));
    assert!(r["reason"].as_str().unwrap().contains("maxTicketsTotal cap of 2"), "{r}");

    let err = err_text(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2' })").await).to_string();
    assert!(err.contains("Cannot launch widgets#2: 2 tickets are running, at the maxTicketsTotal cap of 2"), "{err}");

    let s = crate::board::start(h).await;
    let r = s.post("/api/launch", json!({"issues": ["acme/widgets#1"]}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    let res = &body["results"][0];
    assert_eq!(res["ok"], false, "{res}");
    assert_eq!(res["atCap"], true, "{res}");
    assert!(res["error"].as_str().unwrap().contains("maxTicketsTotal cap of 2"), "{res}");
    let h = &s.h;
    assert!(h.fake.launched().is_empty());
    let cards = error_cards(h);
    assert_eq!(cards.len(), 2, "{cards:?}");
    assert!(cards.iter().all(|c| c.contains("maxTicketsTotal cap of 2")), "{cards:?}");

    let f = flow(h).await;
    assert_eq!(f["skipped"], json!([]), "a refusal at the cap skips nothing");

    h.wf("mcp:t8", "send", json!({"kind": "handoff", "body": "done"})).await;

    let launched = h.fake.launched();
    assert_eq!(launched.len(), 1, "a closed ticket frees one slot under the cap: {launched:?}");
    assert_eq!(launched[0]["title"], "widgets#1: Issue 1");
    let f = flow(h).await;
    assert_eq!(f["free"], 0);
    assert_eq!(labels(&f["queue"]), ["widgets#2"]);
}

#[tokio::test]
async fn answering_a_launch_card_at_the_global_cap_refuses_and_keeps_the_issue_queued() {
    let h = capped(2, 2, "ask");
    issue(&h, REPO, 1, &[FLOW], 1);
    ticket(&h, "mcp:t8", "gadgets#8").await;
    let card = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    ticket(&h, "mcp:t9", "other#9").await;

    let e = h.app.wf.answer(&card, "launch").await.unwrap_err();

    assert!(format!("{e:#}").contains("no ticket slot is free: 2 tickets are running"), "{e:#}");
    assert!(h.fake.launched().is_empty());
    let cards = error_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].contains("Cannot launch widgets#1: 2 tickets are running, at the maxTicketsTotal cap of 2"));
    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#1"]);
    assert_eq!(f["skipped"], json!([]));
}

#[tokio::test]
async fn the_global_cap_counts_each_open_ticket_even_when_two_share_a_label() {
    let h = capped(2, 1, "off");
    ticket(&h, "mcp:t8", "gadgets#8").await;
    ticket(&h, "mcp:t9", "gadgets#8").await;

    let err = err_text(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await).to_string();

    assert!(err.contains("2 tickets are running, at the maxTicketsTotal cap of 2"), "{err}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn a_dispatch_at_the_global_cap_is_refused() {
    let h = capped(1, 1, "off");
    ticket(&h, "mcp:t8", "gadgets#8").await;

    let err = err_text(&h.exec("async () => wf.dispatch({ project: 'p-widgets', request: 'tidy the README' })").await)
        .to_string();

    assert!(err.contains("1 ticket is running, at the maxTicketsTotal cap of 1"), "{err}");
    assert!(h.fake.launched().is_empty());
    assert_eq!(error_cards(&h).len(), 1);
}

#[test]
fn flow_max_tickets_above_the_global_cap_fails_naming_both_keys() {
    let flow = |max: usize| json!({"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": max});
    assert_eq!(Config::default().max_tickets_total, 8);
    assert_eq!(Config::from_value(json!({"flow": flow(8)})).unwrap().flow.unwrap().max_tickets, Some(8));

    let e = Config::from_value(json!({"flow": flow(9)})).unwrap_err();
    assert_eq!(field::of(&e), "flow.maxTickets");
    let msg = format!("{e:#}");
    assert!(msg.contains("flow.maxTickets (9) must not exceed maxTicketsTotal (8)"), "{msg}");

    let e = Config::from_value(json!({"maxTicketsTotal": 3, "flow": flow(4)})).unwrap_err();
    assert!(format!("{e:#}").contains("flow.maxTickets (4) must not exceed maxTicketsTotal (3)"), "{e:#}");
    assert_eq!(Config::from_value(json!({"maxTicketsTotal": 12, "flow": flow(9)})).unwrap().max_tickets_total, 12);

    let e = Config::from_value(json!({"maxTicketsTotal": 0})).unwrap_err();
    assert_eq!(field::of(&e), "maxTicketsTotal");
}

#[tokio::test]
async fn a_flow_tickets_issue_closing_opens_its_slot() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    ticket(&h, "mcp:t1", "widgets#1").await;

    reconcile(&h).await;
    assert!(flow_cards(&h).is_empty());
    h.github.close_issue(REPO, 1);
    reconcile(&h).await;

    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#2"]);
    let f = flow(&h).await;
    assert_eq!(f["running"], json!([]));
    assert_eq!(f["free"], 1);
}

#[tokio::test]
async fn a_skipped_issue_stays_out_of_the_picks_until_its_labels_or_blockers_change() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW, "priority: high"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[], 3);

    let first = next(&h).await;
    let id = first["picked"][0]["card"].as_str().unwrap().to_string();
    assert_eq!(first["picked"][0]["label"], "widgets#1");
    let r = h.app.wf.answer(&id, "skip").await.unwrap();

    assert_eq!(r["skipped"], "widgets#1");
    assert_eq!(r["next"]["picked"][0]["label"], "widgets#2");
    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#2"]);
    let f = flow(&h).await;
    assert_eq!(labels(&f["skipped"]), ["widgets#1"]);
    assert_eq!(labels(&f["queue"]), ["widgets#2"]);
    let two = flow_cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&two, "skip").await.unwrap();
    reconcile(&h).await;
    assert!(flow_cards(&h).is_empty());

    h.github.update_issue(REPO, 1, json!({"labels": {"nodes": [{"name": FLOW}, {"name": "priority: medium"}]}}));
    h.github.set_blockers(REPO, 2, &[(REPO, 3)]);
    h.github.close_issue(REPO, 3);
    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#1", "widgets#2"]);
    assert_eq!(f["skipped"], json!([]));
    reconcile(&h).await;
    h.github.update_issue(REPO, 1, json!({"labels": {"nodes": [{"name": FLOW}, {"name": "priority: high"}]}}));
    assert_eq!(labels(&flow(&h).await["queue"]), ["widgets#1", "widgets#2"]);
}

#[tokio::test]
async fn wf_flow_next_runs_one_pick_and_open_cards_hold_their_slots() {
    let h = flowing(3);
    for n in 1..=4 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }

    assert_eq!(next(&h).await["picked"][0]["label"], "widgets#1");
    let second = next(&h).await;
    assert_eq!(second["picked"][0]["label"], "widgets#2");
    assert_eq!(second["offered"][0]["label"], "widgets#1");
    reconcile(&h).await;
    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#1", "widgets#2", "widgets#3"]);
    let full = next(&h).await;
    assert_eq!(full["picked"], json!([]));
    assert_eq!(full["reason"], "no free ticket slot");

    h.github.close_issue(REPO, 2);
    reconcile(&h).await;
    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#1", "widgets#3", "widgets#4"]);
    let resolved = h.app.wf.cards_with(true).unwrap();
    let gone = resolved.iter().find(|c| c.label.as_deref() == Some("widgets#2")).unwrap();
    assert_eq!(gone.resolution.as_deref(), Some("no longer ready"));
}

#[tokio::test]
async fn a_flow_card_takes_only_launch_or_skip() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();

    let e = h.app.wf.answer(&id, "maybe").await.unwrap_err();

    assert!(format!("{e:#}").contains("takes \"launch\" or \"skip\""), "{e:#}");
    assert_eq!(flow_cards(&h).len(), 1);
}

#[tokio::test]
async fn wf_flow_next_is_in_the_catalog() {
    let h = H::new();
    let out = h.app.search(r#"async () => catalog.find(t => t.name === "wf.flow.next").signature"#).await;
    let sig = ok_json(&out)["result"].as_str().unwrap().to_string();
    assert!(sig.contains("wf.flow.next(): Promise<{ launch:"), "{sig}");
}

#[tokio::test]
async fn a_launch_card_for_an_issue_no_longer_ready_launches_nothing() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    h.github.close_issue(REPO, 1);

    let e = h.app.wf.answer(&id, "launch").await.unwrap_err();

    assert!(format!("{e:#}").contains("widgets#1 is no longer ready"), "{e:#}");
    assert!(h.fake.launched().is_empty());
    assert!(flow_cards(&h).is_empty());
}

#[tokio::test]
async fn a_card_whose_issue_launched_elsewhere_no_longer_holds_a_slot() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    reconcile(&h).await;
    let cards = flow_cards(&h);
    assert_eq!(labels(&json!(cards)), ["widgets#1", "widgets#2"]);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await);

    let r = h.app.wf.answer(cards[1]["id"].as_str().unwrap(), "launch").await.unwrap();

    assert_eq!(r["launched"]["ok"], true);
    assert_eq!(h.fake.launched().len(), 2);
}

#[tokio::test]
async fn a_skip_expires_when_a_blocker_reopens_and_closes_again() {
    let h = flowing(1);
    issue(&h, REPO, 5, &[FLOW], 1);
    issue(&h, REPO, 6, &[], 2);
    h.github.set_blockers(REPO, 5, &[(REPO, 6)]);
    h.github.close_issue(REPO, 6);
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, "skip").await.unwrap();

    h.github.update_issue(REPO, 6, json!({"state": "OPEN"}));
    reconcile(&h).await;
    h.github.close_issue(REPO, 6);

    assert_eq!(labels(&flow(&h).await["queue"]), ["widgets#5"]);
}

#[tokio::test]
async fn a_ticket_that_finishes_while_its_issue_is_blocked_frees_it_once_the_blocker_closes() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[], 2);
    h.github.set_blockers(REPO, 1, &[(REPO, 2)]);
    ticket(&h, "mcp:t1", "widgets#1").await;

    h.wf("mcp:t1", "send", json!({"kind": "handoff", "body": "done"})).await;
    h.github.close_issue(REPO, 2);

    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#1"]);
    assert_eq!(f["skipped"], json!([]));
}

#[tokio::test]
async fn with_more_cards_than_slots_the_oldest_ready_card_keeps_the_slot() {
    let h = flowing(2);
    for n in 1..=3 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    reconcile(&h).await;
    let cards = flow_cards(&h);
    assert_eq!(labels(&json!(cards)), ["widgets#1", "widgets#2"]);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3' })").await);

    let r = h.app.wf.answer(cards[0]["id"].as_str().unwrap(), "launch").await.unwrap();

    assert_eq!(r["launched"]["ok"], true);
    assert_eq!(h.fake.launched().len(), 2);
}

#[tokio::test]
async fn switching_to_auto_retires_the_open_launch_cards_and_launches() {
    let mut h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    next(&h).await;
    assert_eq!(flow_cards(&h).len(), 1);
    h.config = Config::from_value(
        json!({"flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "auto"}}),
    )
    .unwrap();
    h.reopen();

    reconcile(&h).await;

    assert!(flow_cards(&h).is_empty());
    assert_eq!(h.fake.launched()[0]["title"], "widgets#1: Issue 1");
}

#[tokio::test]
async fn an_auto_pick_does_not_launch_a_sub_issue_after_launching_its_parent() {
    let h = flowing_with(2, "auto");
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.set_parent(REPO, 2, (REPO, 1));

    reconcile(&h).await;

    let launched: Vec<String> = h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched, ["widgets#1: Issue 1"]);
}

#[tokio::test]
async fn an_auto_pick_launches_a_sub_issue_when_only_a_fork_ticket_shares_its_parent_label() {
    let h = flowing_with(1, "auto");
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.set_parent(REPO, 2, (REPO, 1));
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-other", "/src/other")]);
    h.remotes.set("/src/other", "git@github.com:other/widgets.git");
    let mut th = inspan::fake::thread("mcp:o1", "running", T0);
    th["projectId"] = json!("p-other");
    h.fake.put(th);
    h.wf("mcp:o1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();

    reconcile(&h).await;

    let launched: Vec<String> = h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched, ["widgets#2: Issue 2"]);
}

#[tokio::test]
async fn an_auto_pick_launches_an_issue_whose_label_a_fork_ticket_holds_and_refuses_it_twice() {
    let h = flowing_with(2, "auto");
    issue(&h, REPO, 5, &[FLOW], 1);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-other", "/src/other")]);
    h.remotes.set("/src/other", "git@github.com:other/widgets.git");
    let mut th = inspan::fake::thread("mcp:o5", "running", T0);
    th["projectId"] = json!("p-other");
    h.fake.put(th);
    h.wf(
        "mcp:o5",
        "join",
        json!({"parent": BOARD, "label": "widgets#5", "role": "ticket", "issue": "other/widgets#5"}),
    )
    .await;
    h.app.wf.board_tick().await.unwrap();

    reconcile(&h).await;

    let launched: Vec<String> = h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched, ["acme/widgets#5: Issue 5"]);
    assert!(h.app.store.pending_all().unwrap().iter().any(|p| p.label == "acme/widgets#5"));
    let again = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#5' })").await;
    assert!(err_text(&again).contains("acme/widgets#5 was launched and has not joined yet"), "{}", again.text);
    let fork = h.exec("async () => wf.launchTicket({ issue: 'other/widgets#5' })").await;
    assert!(err_text(&fork).contains("widgets#5 is already on the board"), "{}", fork.text);
    let f = graph(&h).await;
    assert_eq!(labels(&f["running"]), ["acme/widgets#5"]);
    assert_eq!(f["queue"], json!([]));
}

#[tokio::test]
async fn an_auto_launched_sub_issue_names_its_parent_on_the_ticket() {
    let h = flowing_with(1, "auto");
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.set_parent(REPO, 2, (REPO, 1));

    reconcile(&h).await;

    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    assert!(msg.contains(r#"issue: "acme/widgets#2", parentIssue: "acme/widgets#1", launchId: ""#), "{msg}");
    let tree = h.app.wf.tree().unwrap();
    assert_eq!(tree[0]["issue"], "acme/widgets#2");
    assert_eq!(tree[0]["parentIssue"], "acme/widgets#1");
    assert_eq!(tree[0]["part"], Value::Null);
}

async fn board_queue(h: &H) {
    issue(h, REPO, 1, &[FLOW, "priority: high"], 1);
    issue(h, REPO, 2, &[FLOW], 2);
    issue(h, REPO, 3, &[], 3);
    issue(h, REPO, 4, &[FLOW, "priority: low"], 4);
    issue(h, TOOLS, 5, &[], 5);
    issue(h, REPO, 6, &[FLOW, "blocked: external"], 6);
    issue(h, REPO, 7, &[FLOW], 7);
    h.github.set_blockers(REPO, 2, &[(REPO, 3)]);
    h.github.close_issue(REPO, 3);
    h.github.set_blockers(REPO, 4, &[(TOOLS, 5)]);
    h.github.set_blockers(REPO, 6, &[(TOOLS, 5)]);
    h.github.set_milestone(REPO, 7, "v0.7.0", Some("2026-11-30T00:00:00Z"));
    let first = next(h).await;
    let id = first["picked"][0]["card"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, "skip").await.unwrap();
}

#[tokio::test]
async fn the_board_route_returns_the_queue_wf_flow_returns() {
    let h = flowing(1);
    board_queue(&h).await;
    let want = result(&h.exec("async () => wf.flow({ graph: true })").await);
    let lean = flow(&h).await;
    let s = crate::board::start(h).await;

    let got = s.get("/api/flow").await;

    let mut base = got.clone();
    for k in ["initiatives", "topBottleneck", "waitingByCause", "syncedAt", "stale"] {
        assert!(base.as_object_mut().unwrap().remove(k).is_some() || k == "topBottleneck", "{k}: {got}");
    }
    for n in base["graph"]["nodes"].as_array_mut().unwrap() {
        let n = n.as_object_mut().unwrap();
        for k in [
            "rootEpic",
            "initiativeId",
            "directUnlocksCount",
            "transitiveUnlocksCount",
            "transitiveUnlocks",
            "crossScopeUnlocks",
        ] {
            n.remove(k);
        }
    }
    assert_eq!(base, want);
    assert!(lean.get("graph").is_none(), "{lean}");
    assert!(got["graph"]["nodes"].as_array().is_some_and(|n| !n.is_empty()), "{got}");
    assert_eq!(labels(&got["queue"]), ["widgets#7", "widgets#2"]);
    assert_eq!(labels(&got["blocked"]), ["widgets#4", "widgets#6"]);
    assert_eq!(labels(&got["skipped"]), ["widgets#1"]);
    assert_eq!(s.get("/api/state").await["flow"], true);
}

#[tokio::test]
async fn the_board_route_writes_no_skip_state_and_launches_nothing() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    let first = next(&h).await;
    let id = first["picked"][0]["card"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, "skip").await.unwrap();
    for c in flow_cards(&h) {
        h.app.wf.dismiss(c["id"].as_str().unwrap()).await.unwrap();
    }
    h.github.update_issue(REPO, 1, json!({"labels": {"nodes": [{"name": FLOW}, {"name": "priority: high"}]}}));
    let s = crate::board::start(h).await;

    let got = s.get("/api/flow").await;

    assert_eq!(labels(&got["queue"]), ["widgets#1", "widgets#2"]);
    assert_eq!(got["free"], 2);
    assert!(s.h.app.store.meta_get("flow_skip:acme/widgets#1").unwrap().is_some());
    assert!(flow_cards(&s.h).is_empty());
    assert!(s.h.fake.launched().is_empty());
}

const PANEL: &str = r##"
const q = (sel) => document.querySelector(sel);
const tick = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };
const reply = (status, body) => Promise.resolve({ ok: status < 400, status, json: async () => body });
const rows = (id) => document.querySelectorAll("#" + id + " li").map((li) => ({
  n: li.querySelector(".fn").textContent,
  label: li.querySelector(".tl").textContent,
  href: (li.querySelector(".tl a") || { getAttribute: () => null }).getAttribute("href"),
  title: li.querySelector(".ttl").textContent,
  why: li.querySelector(".f2").textContent,
}));
const flowFetches = () => fetches.filter((f) => f.url === "/api/flow").length;
"##;

async fn panel_page(h: H) -> (String, Value, Value) {
    let s = crate::board::start(h).await;
    let html = s.http.get(format!("{}/", s.base)).send().await.unwrap().text().await.unwrap();
    let st = s.get("/api/state").await;
    let view = s.get("/api/flow").await;
    (html, st, view)
}

fn panel(html: &str, st: &Value, view: &Value, body: &str) -> Value {
    crate::board::run_page_async_with(
        html,
        "",
        &format!("async () => {{\n{PANEL}\nconst base = {st};\nconst view = {view};\n{body}\n}}"),
    )
}

#[tokio::test]
async fn the_flow_queue_shows_ready_blocked_and_skipped_columns_that_fold() {
    let h = flowing(1);
    board_queue(&h).await;
    let (html, st, view) = panel_page(h).await;

    let r = panel(
        &html,
        &st,
        &view,
        r##"
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {});
emitState(base);
await tick();
const shown = {
  hidden: q("#p-flow").hidden, pill: q("#n-flow").textContent, slots: q("#flow-slots").textContent,
  queue: rows("flow-q"), empty: q("#flow-empty").hidden,
  blocked: { open: q("#flow-blocked-btn").getAttribute("aria-expanded"), list: q("#flow-b").hidden, n: q("#n-flow-b").textContent, rows: rows("flow-b") },
  skipped: { open: q("#flow-skipped-btn").getAttribute("aria-expanded"), list: q("#flow-s").hidden, n: q("#n-flow-s").textContent, rows: rows("flow-s") },
};
q("#flow-blocked-btn").dispatch("click");
const unfolded = { open: q("#flow-blocked-btn").getAttribute("aria-expanded"), list: q("#flow-b").hidden };
q("#flow-blocked-btn").dispatch("click");
emitState(base);
await tick();
const again = flowFetches();
emitState({ ...base, tree: [...base.tree, { label: "widgets#9", done: false }] });
await tick();
const link = document.querySelectorAll("#flow-b li")[1].querySelectorAll("a").find((x) => x.textContent === "tools#5");
link.focus();
paintFlow({ ...view, free: 0 });
const now = document.activeElement;
const kept = { focused: now.getAttribute("href"), row: now.closest("li").getAttribute("data-issue"), fresh: now !== link, slots: q("#flow-slots").textContent };
return { shown, unfolded, fetched: [again, flowFetches()], kept };
"##,
    );

    let s = &r["shown"];
    assert_eq!(s["hidden"], false, "{r}");
    assert_eq!(s["pill"], "2", "{r}");
    assert_eq!(s["slots"], "1 of 1 flow slot free · launch: ask", "{r}");
    assert_eq!(
        s["queue"],
        json!([
            {"n": "1", "label": "widgets#7", "href": "https://github.com/acme/widgets/issues/7", "title": "Issue 7",
             "why": "priority: none · v0.7.0, due 2026-11-30"},
            {"n": "2", "label": "widgets#2", "href": "https://github.com/acme/widgets/issues/2", "title": "Issue 2",
             "why": "priority: none · unblocked by #3"},
        ]),
        "{r}"
    );
    assert_eq!(s["empty"], true, "{r}");
    assert_eq!(s["blocked"]["open"], "true", "{r}");
    assert_eq!(s["blocked"]["list"], false, "{r}");
    assert_eq!(s["blocked"]["n"], "2", "{r}");
    let blocked: Vec<&str> =
        s["blocked"]["rows"].as_array().unwrap().iter().map(|x| x["why"].as_str().unwrap()).collect();
    assert_eq!(
        blocked,
        ["blocked by tools#5 · priority: low", "blocked: external; blocked by tools#5 · priority: none"],
        "{r}"
    );
    assert_eq!(s["skipped"]["n"], "1", "{r}");
    assert_eq!(s["skipped"]["list"], false, "{r}");
    assert_eq!(s["skipped"]["rows"][0]["label"], "widgets#1", "{r}");
    assert_eq!(s["skipped"]["rows"][0]["why"], "priority: high", "{r}");
    assert_eq!(r["unfolded"], json!({"open": "false", "list": true}), "a column header folds its list: {r}");
    assert_eq!(r["fetched"], json!([1, 2]), "{r}");
    assert_eq!(
        r["kept"],
        json!({"focused": "https://github.com/acme/tools/issues/5", "row": "acme/widgets#6", "fresh": true, "slots": "0 of 1 flow slot free (global cap) · launch: ask"}),
        "{r}"
    );
}

#[tokio::test]
async fn the_flow_queue_names_the_flow_cap_apart_from_the_global_caps() {
    let h = flowing(1);
    board_queue(&h).await;
    let (html, st, view) = panel_page(h).await;

    let r = panel(
        &html,
        &st,
        &view,
        r##"
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {});
emitState(base);
await tick();
const seen = (v) => { paintFlow({ ...view, ...v }); return [q("#flow-slots").textContent, q("#flow-slots").getAttribute("title")]; };
return {
  flowFull: seen({ maxTickets: 8, maxTicketsTotal: 16, active: 12, free: 0 }),
  globalFull: seen({ maxTickets: 8, maxTicketsTotal: 16, active: 3, free: 2 }),
  open: seen({ maxTickets: 8, maxTicketsTotal: 16, active: 3, free: 5 }),
  older: seen({ maxTickets: 8, maxTicketsTotal: 16, active: undefined, free: 0 }),
};
"##,
    );

    assert_eq!(r["flowFull"][0], "0 of 8 flow slots free (12 active) · launch: ask", "{r}");
    let tip = r["flowFull"][1].as_str().unwrap();
    assert!(tip.starts_with("Flow slots: the flow queue runs at most 8 tickets at once (flow.maxTickets)."), "{r}");
    assert!(tip.contains("The flow limit is full: 12 flow tickets count against it"), "{r}");
    assert!(tip.contains("launches nothing until fewer than 8 do, whatever room the global caps have"), "{r}");
    assert_eq!(r["globalFull"][0], "2 of 8 flow slots free (global cap) · launch: ask", "{r}");
    assert!(
        r["globalFull"][1]
            .as_str()
            .unwrap()
            .ends_with("The flow limit leaves 5 free, but the global caps have room for only 2 more."),
        "{r}"
    );
    assert_eq!(r["open"][0], "5 of 8 flow slots free · launch: ask", "{r}");
    assert!(!r["open"][1].as_str().unwrap().contains("The flow limit"), "{r}");
    assert_eq!(r["older"][0], "0 of 8 flow slots free · launch: ask", "a view without active names no cause: {r}");
}

#[tokio::test]
async fn the_up_next_panel_hides_without_a_flow_and_says_when_github_fails() {
    let (html, st, view) = panel_page(H::new()).await;
    assert_eq!(st["flow"], false);
    assert_eq!(view["enabled"], false);

    let r = panel(
        &html,
        &st,
        &view,
        r##"
fetchReply = (url) => url === "/api/flow" ? reply(502, { error: "wf.flow: GitHub said no" }) : new Promise(() => {});
emitState(base);
await tick();
const off = { hidden: q("#p-flow").hidden, fetched: flowFetches() };
emitState({ ...base, flow: true });
await tick();
const failed = { hidden: q("#p-flow").hidden, err: q("#flow-err").hidden, text: q("#flow-err-text").textContent };
emitState(base);
await tick();
return { off, failed, gone: { hidden: q("#p-flow").hidden, err: q("#flow-err").hidden } };
"##,
    );

    assert_eq!(r["off"], json!({"hidden": true, "fetched": 0}), "{r}");
    assert_eq!(
        r["failed"],
        json!({"hidden": false, "err": false, "text": "Could not read the flow queue: wf.flow: GitHub said no"}),
        "{r}"
    );
    assert_eq!(r["gone"], json!({"hidden": true, "err": true}), "{r}");
}

#[tokio::test]
async fn the_up_next_panel_says_when_it_shows_a_stale_flow() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    let (html, st, view) = panel_page(h).await;

    let r = panel(
        &html,
        &st,
        &view,
        r##"
fetchReply = (url) => url === "/api/flow" ? reply(200, { ...view, stale: true }) : new Promise(() => {});
emitState({ ...base, flow: true });
await tick();
const stale = { hidden: q("#p-flow").hidden, err: q("#flow-err").hidden, text: q("#flow-err-text").textContent };
fetchReply = (url) => url === "/api/flow" ? reply(200, { ...view, stale: false }) : new Promise(() => {});
await loadFlow();
await tick();
return { stale, fresh: { err: q("#flow-err").hidden } };
"##,
    );

    assert_eq!(
        r["stale"],
        json!({"hidden": false, "err": false, "text": "Could not read the flow queue from GitHub, so this is the last read."}),
        "{r}"
    );
    assert_eq!(r["fresh"], json!({"err": true}), "{r}");
}

#[tokio::test]
async fn rows_pills_and_the_telemetry_show_ready_and_external_work() {
    let h = flowing(3);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW, "blocked: external"], 2);
    issue(&h, REPO, 3, &[], 3);
    issue(&h, REPO, 4, &[], 4);
    h.github.set_blockers(REPO, 3, &[("acme/outside", 9)]);
    ticket(&h, "mcp:t3", "widgets#3").await;
    ticket(&h, "mcp:t4", "widgets#4").await;
    let (html, st, view) = panel_page(h).await;

    let r = panel(
        &html,
        &st,
        &view,
        r##"
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {});
const byId = (id) => document.getElementById(id);
const pill = (thread) => { const p = q('#open [data-thread="' + thread + '"] [data-part="ext"]'); return p ? !p.hidden : false; };
const open = () => [...document.getElementById("open").children].filter((e) => e.dataset.thread && !e.classList.contains("gone")).map((e) => e.dataset.thread);
const flowRows = (id) => [...document.querySelectorAll("#" + id + " li")].map((li) => ({
  label: li.querySelector(".tl").textContent, hidden: li.hidden,
  pill: li.querySelector(".spill") ? li.querySelector(".spill").textContent : null,
  slot: li.querySelector('[data-part="slot"]') ? li.querySelector('[data-part="slot"]').textContent : null }));
emitState(base);
await tick();
const before = {
  pills: [pill("mcp:t3"), pill("mcp:t4")],
  slots: [byId("t-slots").hidden, byId("t-slots-n").textContent],
  queueTab: [byId("vn-queue").textContent, byId("vt-queue").getAttribute("aria-label")],
  queue: flowRows("flow-q"), blocked: flowRows("flow-b"),
};
setFilter({ statuses: ["external"] });
await tick();
const external = { open: open(), queue: flowRows("flow-q"), blocked: flowRows("flow-b"), n: q("#n-flow").textContent };
setFilter({ statuses: ["ready"] });
await tick();
const ready = { open: open(), queue: flowRows("flow-q"), n: q("#n-flow").textContent, nb: q("#n-flow-b").textContent };
setFilter({ statuses: ["paused", "blocked", "external"] });
const held = open();
setFilter({});
emitState({ ...base, flow: false, flowMaxTickets: null });
const off = { pill: pill("mcp:t3"), slots: [byId("t-slots").hidden, byId("t-slots-n").textContent] };
return { before, external, ready, held, off };
"##,
    );

    let b = &r["before"];
    assert_eq!(b["pills"], json!([true, false]), "{r}");
    assert_eq!(b["slots"], json!([false, "2/8 active (6 free) · 2/8 open · 0 workers running"]), "{r}");
    assert_eq!(b["queueTab"], json!(["1", "Queue and Graph, 1 ready to launch"]), "{r}");
    assert_eq!(
        b["queue"],
        json!([{"label": "widgets#1", "hidden": false, "pill": null, "slot": "Offered free slot (a1)"}]),
        "a ready row carries no redundant ready pill, only its slot: {r}"
    );
    assert_eq!(b["blocked"], json!([{"label": "widgets#2", "hidden": false, "pill": "external", "slot": null}]), "{r}");
    let e = &r["external"];
    assert_eq!(e["open"], json!(["mcp:t3"]), "{r}");
    assert_eq!(e["queue"][0]["hidden"], true, "{r}");
    assert_eq!(e["blocked"][0]["hidden"], false, "{r}");
    assert_eq!(e["n"], "0/1", "{r}");
    let rd = &r["ready"];
    assert_eq!(rd["open"], json!([]), "{r}");
    assert_eq!(rd["queue"][0]["hidden"], false, "{r}");
    assert_eq!((rd["n"].as_str(), rd["nb"].as_str()), (Some("1/1"), Some("0/1")), "{r}");
    assert_eq!(r["held"], json!(["mcp:t3"]), "{r}");
    assert_eq!(
        r["off"],
        json!({"pill": false, "slots": [false, "2/8 active (6 free) · 2/8 open · 0 workers running"]}),
        "{r}"
    );
}

#[tokio::test]
async fn the_header_counts_every_open_ticket_and_pending_launch_against_the_cap() {
    let h = capped(3, 2, "ask");
    ticket(&h, "mcp:t8", "gadgets#8").await;
    ticket(&h, "mcp:t9", "other#9").await;
    let params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    let pending = Pending {
        parent: BOARD.into(),
        label: "tools#9".into(),
        role: "ticket".into(),
        params,
        at: T0.into(),
        reported: false,
        thread: None,
        link: None,
        project: None,
        identity: Default::default(),
        brief: None,
        nudged: None,
        unlinked: false,
        launch: Default::default(),
        launch_id: None,
        profile: None,
    };
    h.app.store.pending_put(&pending).unwrap();
    let (html, st, view) = panel_page(h).await;
    assert_eq!(
        (&st["openTickets"], &st["flowMaxTickets"], &st["maxTicketsTotal"]),
        (&json!(3), &json!(2), &json!(3)),
        "{st}"
    );

    let r = panel(
        &html,
        &st,
        &view,
        r##"
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {});
const byId = (id) => document.getElementById(id);
const read = () => ({ text: byId("t-slots-n").textContent, dot: byId("t-slots-dot").className,
  label: byId("t-slots").getAttribute("aria-label") });
emitState(base);
await tick();
const full = read();
const freed = { ...base, openTickets: 1, capacity: { ...base.capacity, slotsUsed: 1, slotsFree: 2, activeWorkUsed: 1, activeWorkFree: 2 } };
emitState(freed);
await tick();
const one = read();
emitState({ ...freed, flowMaxTickets: 3 });
await tick();
const raised = read().label;
return { full, one, raised };
"##,
    );
    assert_eq!(
        r["full"],
        json!({"text": "3/3 active (0 free) · 3/3 open · 0 workers running", "dot": "dot warn",
               "label": "3 of 3 execution slots used, 0 free, 3 of 3 open ticket slots used, 0 free, 0 workers running, flow limit 2, at the execution and ticket caps. Open Queue and Graph"}),
        "{r}"
    );
    assert_eq!(
        r["one"],
        json!({"text": "1/3 active (2 free) · 1/3 open · 0 workers running", "dot": "dot info",
               "label": "1 of 3 execution slots used, 2 free, 1 of 3 open ticket slots used, 2 free, 0 workers running, flow limit 2. Open Queue and Graph"}),
        "{r}"
    );
    assert_eq!(
        r["raised"],
        "1 of 3 execution slots used, 2 free, 1 of 3 open ticket slots used, 2 free, 0 workers running, flow limit 3. Open Queue and Graph",
        "the latest state wins over the loaded flow view: {r}"
    );
}

#[tokio::test]
async fn a_ticket_whose_repo_the_board_knows_is_read_there_and_picks_read_only_state() {
    let h = flowing(3);
    issue(&h, REPO, 5, &[FLOW], 1);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-other", "/src/other")]);
    h.remotes.set("/src/other", "git@github.com:other/widgets.git");
    h.github.set_issue("other/widgets", github_issue(5, "Fork work", &[], "2026-10-20T09:00:00Z"));
    let mut th = inspan::fake::thread("mcp:o5", "running", T0);
    th["projectId"] = json!("p-other");
    h.fake.put(th);
    h.wf("mcp:o5", "join", json!({"parent": BOARD, "label": "widgets#5", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();
    issue(&h, REPO, 6, &[], 2);
    ticket(&h, "mcp:t6", "widgets#6").await;

    let f = graph(&h).await;

    assert_eq!(node(&f, "other/widgets#5")["ticket"]["thread"], "mcp:o5");
    assert_eq!(node(&f, "other/widgets#5")["title"], "Fork work");
    assert_eq!(node(&f, "acme/widgets#5")["ticket"], Value::Null);
    assert_eq!(labels(&f["running"]), ["widgets#6"]);
    assert_eq!(f["free"], 2);
    assert_eq!(labels(&f["queue"]), ["widgets#5"]);
    assert_eq!(node(&f, "acme/widgets#5")["ready"], true);
    h.github.close_issue(REPO, 6);
    let f = graph(&h).await;
    assert_eq!(f["running"], json!([]));
    assert_eq!(f["free"], 3);
    h.github.update_issue(REPO, 6, json!({"state": "OPEN"}));
    let before = h.github.calls().len();
    next(&h).await;
    let reads: Vec<Value> =
        h.github.calls()[before..].iter().filter(|c| c["operation"] == "flowTickets").cloned().collect();
    assert_eq!(reads.len(), 1);
    assert!(!reads[0]["query"].as_str().unwrap().contains("blockedBy"), "{}", reads[0]["query"]);
    assert_eq!(reads[0]["variables"]["o0"], "acme");
}

const GRAPH: &str = r##"
const btn = (id) => q('.gnode[data-id="' + id + '"]');
const nodes = () => document.querySelectorAll(".gnode").map((b) => b.dataset.id);
const spot = (id) => { const f = btn(id).parentNode; return [+f.getAttribute("x"), +f.getAttribute("y")]; };
const lanes = () => document.querySelectorAll(".glt").map((t) => t.childNodes.filter((n) => n.nodeType === 3).map((n) => n.data).join(""));
const marks = () => Object.fromEntries(nodes().map((id) => [id, ["hot", "up", "down", "dim", "out"].filter((c) => btn(id).classList.contains(c)).join(" ")]));
const edges = () => document.querySelectorAll(".ge").map((p) => p.getAttribute("class"));
const dp = (name) => q('#drawer [data-part="' + name + '"]');
const deps = () => document.querySelectorAll("#drawer .dr-dep").map((d) => d.textContent);
const chip = (label) => document.querySelectorAll("#drawer .dr-dep button").find((b) => b.textContent === label);
"##;

async fn graph_page() -> (String, Value, Value) {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW, "track: board"], 1);
    issue(&h, REPO, 2, &[FLOW, "track: board", "priority: high"], 2);
    issue(&h, REPO, 3, &[], 3);
    issue(&h, REPO, 4, &[FLOW], 4);
    issue(&h, REPO, 5, &[], 5);
    issue(&h, REPO, 6, &[], 6);
    issue(&h, TOOLS, 7, &[FLOW], 7);
    h.github.set_blockers(REPO, 2, &[(REPO, 1), (REPO, 3)]);
    h.github.close_issue(REPO, 3);
    h.github.set_blockers(REPO, 4, &[(REPO, 2)]);
    h.github.set_parent(REPO, 4, (REPO, 5));
    h.github.set_milestone(REPO, 2, "v0.9.0", None);
    ticket(&h, "mcp:t6", "widgets#6").await;
    panel_page(h).await
}

#[tokio::test]
async fn the_graph_tab_draws_lanes_and_traces_blockers_and_unlocks() {
    let (html, st, view) = graph_page().await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {{}});
emitState(base);
await tick();
selectTab("graph");
const first = {{ lanes: lanes(), nodes: nodes(), edges: edges(), n: q("#n-graph").textContent, note: q("#graph-note").textContent,
  at: Object.fromEntries(nodes().map((id) => [id, spot(id)])) }};
emitState({{ ...base }});
await tick();
const again = Object.fromEntries(nodes().map((id) => [id, spot(id)]));
btn("acme/widgets#2").dispatch("pointerover");
const hover = {{ marks: marks(), edges: edges() }};
q("#gscroll").dispatch("pointerleave");
const left = Object.values(marks()).filter(Boolean).length;
btn("acme/widgets#4").dispatch("focusin");
btn("acme/widgets#2").dispatch("pointerover");
q("#gscroll").dispatch("pointerover");
const focused = marks()["acme/widgets#4"];
q("#gscroll").dispatch("pointerleave");
const stays = marks()["acme/widgets#4"];
btn("acme/widgets#2").dispatch("pointerover");
btn("acme/widgets#1").dispatch("focusin");
const latest = [marks()["acme/widgets#1"], marks()["acme/widgets#2"]];
btn("acme/widgets#1").dispatch("focusout");
q("#gscroll").dispatch("pointerleave");
advance(1);
btn("acme/widgets#4").dispatch("focusout");
advance(1);
setFilter({{ statuses: ["ready"] }});
await tick();
const ready = {{ marks: marks(), n: q("#n-graph").textContent }};
setFilter({{}});
return {{ first, same: JSON.stringify(again) === JSON.stringify(first.at), hover, left, focused, stays, latest, ready }};
"##
        ),
    );
    let f = &r["first"];
    assert_eq!(
        f["lanes"],
        json!(["acme/widgets: Independent", "board", "widgets#5", "acme/tools: Independent"]),
        "lanes follow each node's track, and lanes holding a ticket come first: {r}"
    );
    assert_eq!(
        f["nodes"],
        json!([
            "acme/widgets#6",
            "acme/widgets#1",
            "acme/widgets#3",
            "acme/widgets#2",
            "acme/widgets#5",
            "acme/widgets#4",
            "acme/tools#7"
        ]),
        "lane by lane, column by column: {r}"
    );
    assert_eq!(f["edges"], json!(["ge", "ge", "ge", "ge par"]), "three blocked-by links and one parent link: {r}");
    assert_eq!(f["n"], "7", "{r}");
    assert!(f["note"].as_str().unwrap().starts_with("4 lanes by track"), "{r}");
    let at = |id: &str| f["at"][id].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect::<Vec<_>>();
    assert!(at("acme/widgets#1")[0] < at("acme/widgets#2")[0], "a blocker sits left of what it blocks: {r}");
    assert!(at("acme/widgets#2")[0] < at("acme/widgets#4")[0], "{r}");
    assert!(at("acme/widgets#5")[0] < at("acme/widgets#4")[0], "a parent sits left of its sub-issues: {r}");
    assert_eq!(r["same"], true, "the same graph lays out the same way: {r}");
    let h = &r["hover"]["marks"];
    assert_eq!(
        (&h["acme/widgets#2"], &h["acme/widgets#1"], &h["acme/widgets#3"], &h["acme/widgets#4"], &h["acme/widgets#5"]),
        (&json!("hot"), &json!("up"), &json!("dim"), &json!("down"), &json!("dim")),
        "a closed blocker no longer traces as blocking: {r}"
    );
    assert_eq!(r["hover"]["edges"], json!(["ge up", "ge dim", "ge down", "ge par dim"]), "{r}");
    assert_eq!(r["left"], 0, "leaving the graph clears the trace: {r}");
    assert_eq!(
        (&r["focused"], &r["stays"]),
        (&json!("hot"), &json!("hot")),
        "with no node under the pointer, the focused node keeps its trace: {r}"
    );
    assert_eq!(r["latest"], json!(["hot", "down"]), "focus moved after the hover drives the trace: {r}");
    let rd = &r["ready"];
    assert_eq!(rd["n"], "2/7", "{r}");
    assert_eq!((&rd["marks"]["acme/widgets#1"], &rd["marks"]["acme/tools#7"]), (&json!(""), &json!("")), "{r}");
    assert_eq!(rd["marks"]["acme/widgets#2"], "out", "{r}");
}

#[tokio::test]
async fn queue_rows_take_j_k_and_enter_and_a_clicked_node_pins_its_trace() {
    let (html, st, view) = graph_page().await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {{}});
const press = (el, key) => {{ const ev = el.dispatch("keydown", {{ key }}); for (const f of document.listeners.keydown) f(ev); }};
emitState(base);
await tick();
selectTab("graph");
const qrows = () => ["flow-q", "flow-b", "flow-s"].flatMap((id) => [...document.getElementById(id).children]);
const all = qrows();
const keys = all.map((r) => [r.parentNode.id, r.dataset.key, r.classList.contains("queue-row")]);
const list = all[0].parentNode;
focusList(list);
const start = document.activeElement.dataset.key;
press(document.activeElement, "j");
const moved = document.activeElement.dataset.key;
paintFlow({{ ...view, free: 0 }});
const kept = document.activeElement.dataset.key;
const from = document.activeElement;
press(from, "Enter");
const opened = {{ open: q("#drawer").classList.contains("open"), id: dp("id").textContent, marked: document.activeElement === dp("title"),
  shaded: qrows().filter((r) => r.hasAttribute("data-inspected")).map((r) => r.dataset.key) }};
press(document.activeElement, "Escape");
const back = document.activeElement.dataset.key;
const two = [...list.children];
two[1].hidden = true;
focusItem(list, two[0]);
press(two[0], "j");
const skipsHidden = document.activeElement !== two[1] && two[1].getAttribute("tabindex") === "-1";
two[1].hidden = false;
btn("acme/widgets#2").dispatch("click");
press(document.activeElement, "Escape");
q("#gscroll").dispatch("pointerleave");
const pinned = {{ hot: marks()["acme/widgets#2"], up: marks()["acme/widgets#1"], clear: q("#graph-clear").hidden ? null : q("#graph-clear").textContent }};
btn("acme/widgets#2").dispatch("focusin");
q("#graph-clear").dispatch("click");
const cleared = {{ marks: Object.values(marks()).filter(Boolean).length, clear: q("#graph-clear").hidden }};
return {{ keys, start, moved, kept, opened, back, skipsHidden, pinned, cleared }};
"##
        ),
    );
    let keys = r["keys"].as_array().unwrap();
    assert!(keys.len() >= 2, "{r}");
    assert!(keys.iter().all(|k| k[2] == json!(true)), "every flow row is a queue row: {r}");
    assert_ne!(r["start"], r["moved"], "j moves down the queue: {r}");
    assert_eq!(r["kept"], r["moved"], "a repaint keeps focus on the same row: {r}");
    assert_eq!(r["opened"]["open"], true, "{r}");
    assert_eq!(r["opened"]["marked"], true, "{r}");
    assert_eq!(r["opened"]["shaded"], json!([r["moved"]]), "the row is shaded in place: {r}");
    assert_eq!(r["back"], r["moved"], "Esc returns focus to the queue row: {r}");
    assert_eq!(r["skipsHidden"], true, "j skips a row the filter hides: {r}");
    assert_eq!(
        r["pinned"],
        json!({"hot": "hot", "up": "up", "clear": "Clear trace of widgets#2"}),
        "a clicked node keeps its trace after the pointer leaves: {r}"
    );
    assert_eq!(r["cleared"], json!({"marks": 0, "clear": true}), "{r}");
}

#[tokio::test]
async fn a_graph_node_opens_the_inspector_and_its_chips_move_between_issues() {
    let (html, st, view) = graph_page().await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {{}});
emitState(base);
await tick();
selectTab("graph");
const box = q("#gscroll");
box.scrollTop = 80;
btn("acme/widgets#2").dispatch("click");
const issue = {{ kind: q("#drawer").getAttribute("data-kind"), id: dp("id").textContent, title: dp("title").textContent, st: dp("st").textContent,
  prio: dp("prio").hidden ? null : dp("prio").textContent, ms: dp("ms").hidden ? null : dp("ms").textContent,
  gh: dp("gh-issue").getAttribute("href"), lane: dp("deps-lane").textContent, deps: deps(),
  marked: document.querySelectorAll(".gnode[data-inspected]").map((b) => b.dataset.id) }};
chip("widgets#4").dispatch("click");
const moved = {{ id: dp("id").textContent, deps: deps(), scroll: box.scrollTop, focus: document.activeElement === dp("title") }};
chip("widgets#5").dispatch("click");
const parent = {{ id: dp("id").textContent, note: dp("note-m").textContent, deps: deps() }};
btn("acme/widgets#6").dispatch("click");
const ticket = {{ kind: q("#drawer").getAttribute("data-kind"), id: dp("id").textContent, deps: dp("deps").hidden, lane: dp("deps-lane").textContent }};
closeDrawer(true);
return {{ issue, moved, parent, ticket, back: document.activeElement === btn("acme/widgets#6") }};
"##
        ),
    );
    let i = &r["issue"];
    assert_eq!(
        (&i["kind"], &i["id"], &i["title"], &i["st"], &i["prio"], &i["ms"]),
        (
            &json!("issue"),
            &json!("widgets#2"),
            &json!("Issue 2"),
            &json!("blocked"),
            &json!("priority: high"),
            &json!("v0.9.0")
        ),
        "{r}"
    );
    assert_eq!(i["gh"], "https://github.com/acme/widgets/issues/2", "{r}");
    assert_eq!(i["lane"], "Lane board, from its track label.", "{r}");
    assert_eq!(i["deps"], json!(["Blocked bywidgets#1readywidgets#3closed", "Unlockswidgets#4blocked"]), "{r}");
    assert_eq!(i["marked"], json!(["acme/widgets#2"]), "{r}");
    let m = &r["moved"];
    assert_eq!(m["id"], "widgets#4", "{r}");
    assert_eq!(m["deps"], json!(["Blocked bywidgets#2blocked", "Parentwidgets#5open"]), "{r}");
    assert_eq!(
        (&m["scroll"], &m["focus"]),
        (&json!(80), &json!(true)),
        "a chip moves the inspector, not the board: {r}"
    );
    let p = &r["parent"];
    assert_eq!(p["deps"], json!(["Sub-issueswidgets#4blocked"]), "{r}");
    assert!(p["note"].as_str().unwrap().starts_with("Not opted into the flow"), "{r}");
    assert_eq!(
        r["ticket"],
        json!({"kind": "ticket", "id": "widgets#6", "deps": false, "lane": "Lane acme/widgets: Independent, from unlinked issues in its repository."}),
        "{r}"
    );
    assert_eq!(r["back"], true, "Esc-style close returns focus to the node: {r}");
}

#[tokio::test]
async fn the_graph_says_when_a_refresh_fails_until_a_read_succeeds() {
    let (html, st, view) = graph_page().await;
    let r = panel(
        &html,
        &st,
        &view,
        r##"
let fail = false;
fetchReply = (url) => url === "/api/flow" ? (fail ? reply(502, { error: "GitHub said no" }) : reply(200, view)) : new Promise(() => {});
emitState(base);
await tick();
selectTab("graph");
const note = () => q("#graph-note").textContent.startsWith("Could not refresh");
const good = note();
fail = true;
loadFlow();
await tick();
const failed = [note(), document.querySelectorAll(".gnode").length];
closeErr("flow-err");
emitState({ ...base });
const dismissed = note();
fail = false;
loadFlow();
await tick();
return { good, failed, dismissed, back: note() };
"##,
    );
    assert_eq!(
        r,
        json!({"good": false, "failed": [true, 7], "dismissed": true, "back": false}),
        "the last graph stays, says it is stale, and recovers on the same payload: {r}"
    );
}

#[tokio::test]
async fn zero_config_graph_discovers_t3_project_repos_and_keeps_launching_off() {
    let h = H::new();
    let mut tools_proj = project("p-tools", "/src/tools");
    tools_proj["repositoryIdentity"] = json!({
        "canonicalKey": "github.com/acme/tools", "owner": "acme", "name": "tools",
        "locator": {"source": "git-remote", "remoteName": "origin", "remoteUrl": "https://github.com/acme/tools.git"}
    });
    let mut archived = project("p-old", "/src/old");
    archived["archivedAt"] = json!("2026-10-01T00:00:00Z");
    let gitlab = project("p-gl", "/src/gl");
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), tools_proj, archived, gitlab]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/old", "git@github.com:acme/old.git");
    h.remotes.set("/src/gl", "https://gitlab.example.com/team/app.git");

    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[], 2);
    issue(&h, REPO, 3, &[], 3);
    issue(&h, REPO, 4, &[], 4);
    issue(&h, TOOLS, 10, &[], 5);
    issue(&h, TOOLS, 11, &[], 6);
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);

    // Viewing the graph never implies launching: wf.flow() and wf.flow.next() stay off and read nothing.
    let lean = flow(&h).await;
    assert_eq!(lean["enabled"], false);
    assert_eq!(lean["launch"], Value::Null);
    assert_eq!(lean["queue"], json!([]));
    let pick = next(&h).await;
    assert_eq!(pick["launch"], Value::Null);
    assert_eq!(pick["picked"], json!([]));
    assert!(h.github.calls().is_empty(), "off flow makes no GitHub reads: {:?}", h.github.calls());
    assert!(h.fake.launched().is_empty());

    // GET /api/flow and the Graph tab discover acme/widgets and acme/tools (ignoring archived and GitLab).
    let (html, st, view) = panel_page(h).await;
    assert_eq!(st["flow"], false);
    assert_eq!(st["flowMaxTickets"], Value::Null);
    assert_eq!(view["enabled"], false);
    assert_eq!(view["launch"], Value::Null);
    assert_eq!(view["queue"], json!([]));
    assert_eq!(
        view["graph"]["edges"],
        json!([{"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"}])
    );
    for id in ["acme/widgets#3", "acme/widgets#4"] {
        assert_eq!(
            (node(&view, id)["track"].as_str(), node(&view, id)["trackBy"].as_str()),
            (Some("acme/widgets: Independent"), Some("independent")),
            "widgets singletons share one lane: {view}"
        );
    }
    for id in ["acme/tools#10", "acme/tools#11"] {
        assert_eq!(
            (node(&view, id)["track"].as_str(), node(&view, id)["trackBy"].as_str()),
            (Some("acme/tools: Independent"), Some("independent")),
            "tools singletons share one lane: {view}"
        );
    }

    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
let fail = false;
fetchReply = (url) => url === "/api/flow" ? (fail ? reply(502, {{ error: "gh down" }}) : reply(200, view)) : new Promise(() => {{}});
emitState(base);
await tick();
const onOpen = {{ flowHidden: q("#p-flow").hidden, fetches: flowFetches() }};
selectTab("graph");
await tick();
const onGraph = {{
  flowHidden: q("#p-flow").hidden,
  fetches: flowFetches(),
  lanes: lanes(),
  nodes: nodes(),
  edges: edges(),
  n: q("#n-graph").textContent,
  note: q("#graph-note").textContent,
}};
fail = true;
loadFlow();
await tick();
const afterErr = {{
  flowHidden: q("#p-flow").hidden,
  flowErrHidden: q("#flow-err").hidden,
  stale: q("#graph-note").textContent.startsWith("Could not refresh"),
}};
return {{ onOpen, onGraph, afterErr }};
"##
        ),
    );
    assert_eq!(r["onOpen"], json!({"flowHidden": true, "fetches": 0}), "{r}");
    assert_eq!(r["onGraph"]["flowHidden"], true, "Graph tab never reveals Up next without launch config: {r}");
    assert_eq!(r["onGraph"]["fetches"], 1, "{r}");
    assert_eq!(
        r["onGraph"]["lanes"],
        json!(["widgets#1", "acme/tools: Independent", "acme/widgets: Independent"]),
        "{r}"
    );
    assert_eq!(r["onGraph"]["edges"], json!(["ge"]), "{r}");
    assert_eq!(r["onGraph"]["n"], "6", "{r}");
    assert!(r["onGraph"]["note"].as_str().unwrap().starts_with("3 lanes by track"), "{r}");
    assert_eq!(
        r["afterErr"],
        json!({"flowHidden": true, "flowErrHidden": true, "stale": true}),
        "Graph refresh error with no flow block keeps Up next hidden: {r}"
    );
}

#[tokio::test]
async fn discovered_repos_skip_an_unreadable_repo_when_others_succeed_and_fail_when_all_fail() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-missing", "/src/missing")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/missing", "git@github.com:acme/missing.git");
    issue(&h, REPO, 1, &[], 1);

    let f = graph(&h).await;
    assert_eq!(node(&f, "acme/widgets#1")["title"], "Issue 1");

    let only_missing = H::new();
    only_missing.fake.set_projects(vec![project("p-missing", "/src/missing")]);
    only_missing.remotes.set("/src/missing", "git@github.com:acme/missing.git");
    let err = only_missing.app.wf.flow(true).await.unwrap_err();
    assert!(format!("{err:#}").contains("reading acme/missing's issues failed"), "{err:#}");
}

#[tokio::test]
async fn flow_repos_defaults_to_discovered_projects_with_include_and_exclude_overrides() {
    let cfg = Config::from_value(json!({
        "flow": {
            "includeRepos": ["acme/extra"],
            "excludeRepos": ["acme/archive"],
            "maxTickets": 2,
            "launch": "ask"
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-archive", "/src/archive")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/archive", "git@github.com:acme/archive.git");
    issue(&h, REPO, 1, &[], 1);
    issue(&h, "acme/extra", 2, &[], 2);
    // acme/archive is intentionally NOT registered on fake GitHub; excluding it prevents any query for it.

    let f = graph(&h).await;
    assert_eq!(f["enabled"], true);
    assert_eq!(labels(&f["queue"]), ["widgets#1", "extra#2"]);
    assert_eq!(node(&f, "acme/widgets#1")["ready"], true);
    assert_eq!(node(&f, "acme/extra#2")["ready"], true);

    // Graph-only override (no maxTickets) keeps launching and snapshot.flow off while still honoring overrides.
    let graph_only_cfg = Config::from_value(json!({"flow": {"excludeRepos": ["acme/archive"]}})).unwrap();
    let g = H::build(Vec::new(), graph_only_cfg);
    g.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-archive", "/src/archive")]);
    g.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    g.remotes.set("/src/archive", "git@github.com:acme/archive.git");
    issue(&g, REPO, 5, &[], 1);

    assert_eq!(g.app.wf.snapshot().unwrap()["flow"], false);
    assert_eq!(g.app.wf.snapshot().unwrap()["flowMaxTickets"], Value::Null);
    assert_eq!(flow(&g).await["enabled"], false);
    assert!(g.github.calls().is_empty());
    let gv = graph(&g).await;
    assert_eq!(gv["enabled"], false);
    assert_eq!(node(&gv, "acme/widgets#5")["title"], "Issue 5");
}

#[tokio::test]
async fn optional_opt_in_supports_milestone_and_combined_label_filters() {
    let ms_cfg = Config::from_value(json!({
        "flow": {"repos": [REPO], "optIn": {"milestone": "v1.0"}, "maxTickets": 3}
    }))
    .unwrap();
    let h = H::build(Vec::new(), ms_cfg);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[], 2);
    issue(&h, REPO, 3, &[], 3);
    h.github.set_milestone(REPO, 1, "V1.0", None);
    h.github.set_milestone(REPO, 2, "v2.0", None);

    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#1"]);

    let both_cfg = Config::from_value(json!({
        "flow": {"repos": [REPO], "optIn": {"label": "ready", "milestone": "v1.0"}, "maxTickets": 3}
    }))
    .unwrap();
    let h2 = H::build(Vec::new(), both_cfg);
    issue(&h2, REPO, 1, &["ready"], 1);
    issue(&h2, REPO, 2, &["ready"], 2);
    issue(&h2, REPO, 3, &[], 3);
    h2.github.set_milestone(REPO, 1, "v1.0", None);
    h2.github.set_milestone(REPO, 3, "v1.0", None);

    let f2 = flow(&h2).await;
    assert_eq!(labels(&f2["queue"]), ["widgets#1"]);
}

#[tokio::test]
async fn transitive_blocker_chains_survive_unlabelled_intermediates() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    h.github.set_blockers(REPO, 3, &[(REPO, 2)]);

    let f = graph(&h).await;

    assert_eq!(labels(&f["queue"]), Vec::<String>::new());
    assert_eq!(labels(&f["blocked"]), ["widgets#3"]);
    for id in ["acme/widgets#1", "acme/widgets#2", "acme/widgets#3"] {
        assert_eq!(node(&f, id)["tracked"], true, "{id} should be fully read: {f}");
    }
    assert_eq!(ids(&node(&f, "acme/widgets#3")["blockedBy"]), ["acme/widgets#2"]);
    assert_eq!(ids(&node(&f, "acme/widgets#2")["blockedBy"]), ["acme/widgets#1"]);
    assert_eq!(ids(&node(&f, "acme/widgets#2")["unlocks"]), ["acme/widgets#3"]);
    assert_eq!(ids(&node(&f, "acme/widgets#1")["unlocks"]), ["acme/widgets#2"]);
    assert_eq!(node(&f, "acme/widgets#1")["flowList"], Value::Null);
    assert_eq!(node(&f, "acme/widgets#2")["flowList"], Value::Null);
    assert_eq!(node(&f, "acme/widgets#3")["flowList"], "blocked");
    assert_eq!(
        f["graph"]["edges"],
        json!([
            {"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"},
            {"from": "acme/widgets#3", "to": "acme/widgets#2", "kind": "blockedBy", "source": "github"},
        ])
    );
}

#[tokio::test]
async fn smart_lane_grouping_follows_five_tier_precedence_and_collapses_singletons() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

    // Tier 1: track:<name> > *-track > area:* (all beat parent epic and milestone).
    issue(&h, REPO, 1, &["workflow-track", "area: ui", "track: flow-dag"], 1);
    issue(&h, REPO, 2, &["area: ui", "workflow-track"], 2);
    issue(&h, REPO, 3, &["area: board"], 3);
    h.github.set_milestone(REPO, 1, "m1", None);
    h.github.set_milestone(REPO, 2, "m1", None);
    h.github.set_milestone(REPO, 3, "m1", None);

    // Tier 2a: sub-issue with no label inherits parent epic's explicit track even when it has a milestone.
    issue(&h, REPO, 4, &[], 4);
    h.github.set_parent(REPO, 4, (REPO, 1));
    h.github.set_milestone(REPO, 4, "m2", None);

    // Tier 2b: unlabelled epic root + sub-issues + grandchild share one epic lane, beating milestone.
    issue(&h, REPO, 10, &[], 10);
    issue(&h, REPO, 11, &[], 11);
    issue(&h, REPO, 12, &[], 12);
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_milestone(REPO, 11, "m2", None);

    // Tier 2c: unlabelled epic root whose sub-issues all have explicit labels joins their component track.
    issue(&h, REPO, 15, &[], 15);
    issue(&h, REPO, 16, &["area: docs"], 16);
    h.github.set_parent(REPO, 16, (REPO, 15));

    // Tier 3: milestone when no track label and no parent epic.
    issue(&h, REPO, 20, &[], 20);
    h.github.set_milestone(REPO, 20, "v1.0", None);

    // Tier 4: connected component only when size >= 2.
    issue(&h, REPO, 25, &[], 25);
    issue(&h, REPO, 26, &[], 26);
    h.github.set_blockers(REPO, 26, &[(REPO, 25)]);
    issue(&h, REPO, 27, &[], 27);
    issue(&h, REPO, 28, &[], 28);
    h.github.set_milestone(REPO, 27, "v2.0", None);
    h.github.set_blockers(REPO, 28, &[(REPO, 27)]);

    // Tier 5: singleton unlinked issues share one per-repo Independent lane.
    issue(&h, REPO, 30, &[], 30);
    issue(&h, REPO, 31, &[], 31);
    issue(&h, TOOLS, 40, &[], 40);
    issue(&h, TOOLS, 41, &[], 41);

    let f = graph(&h).await;
    let lane = |id: &str| {
        let n = node(&f, id);
        (n["track"].as_str().unwrap().to_string(), n["trackBy"].as_str().unwrap().to_string())
    };

    assert_eq!(lane("acme/widgets#1"), ("flow-dag".into(), "label".into()));
    assert_eq!(lane("acme/widgets#2"), ("workflow".into(), "label".into()));
    assert_eq!(lane("acme/widgets#3"), ("board".into(), "label".into()));
    assert_eq!(lane("acme/widgets#4"), ("flow-dag".into(), "epic".into()));
    assert_eq!(lane("acme/widgets#10"), ("widgets#10".into(), "epic".into()));
    assert_eq!(lane("acme/widgets#11"), ("widgets#10".into(), "epic".into()));
    assert_eq!(lane("acme/widgets#12"), ("widgets#10".into(), "epic".into()));
    assert_eq!(lane("acme/widgets#15"), ("docs".into(), "component".into()));
    assert_eq!(lane("acme/widgets#16"), ("docs".into(), "label".into()));
    assert_eq!(lane("acme/widgets#20"), ("v1.0".into(), "milestone".into()));
    assert_eq!(lane("acme/widgets#25"), ("widgets#25".into(), "component".into()));
    assert_eq!(lane("acme/widgets#26"), ("widgets#25".into(), "component".into()));
    assert_eq!(lane("acme/widgets#27"), ("v2.0".into(), "milestone".into()));
    assert_eq!(lane("acme/widgets#28"), ("v2.0".into(), "component".into()));
    assert_eq!(lane("acme/widgets#30"), ("acme/widgets: Independent".into(), "independent".into()));
    assert_eq!(lane("acme/widgets#31"), ("acme/widgets: Independent".into(), "independent".into()));
    assert_eq!(lane("acme/tools#40"), ("acme/tools: Independent".into(), "independent".into()));
    assert_eq!(lane("acme/tools#41"), ("acme/tools: Independent".into(), "independent".into()));
}

#[tokio::test]
async fn shared_short_repo_names_from_discovered_projects_keep_separate_lanes() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-acme", "/src/acme"), project("p-fork", "/src/fork")]);
    h.remotes.set("/src/acme", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/fork", "git@github.com:fork/widgets.git");
    issue(&h, "acme/widgets", 1, &[], 1);
    issue(&h, "acme/widgets", 2, &[], 2);
    issue(&h, "acme/widgets", 3, &[], 3);
    issue(&h, "fork/widgets", 1, &[], 1);
    issue(&h, "fork/widgets", 2, &[], 2);
    issue(&h, "fork/widgets", 3, &[], 3);
    h.github.set_parent("acme/widgets", 2, ("acme/widgets", 1));
    h.github.set_parent("fork/widgets", 2, ("fork/widgets", 1));

    let f = graph(&h).await;

    assert_eq!(node(&f, "acme/widgets#2")["track"], "acme/widgets#1");
    assert_eq!(node(&f, "fork/widgets#2")["track"], "fork/widgets#1");
    assert_eq!(node(&f, "acme/widgets#3")["track"], "acme/widgets: Independent");
    assert_eq!(node(&f, "fork/widgets#3")["track"], "fork/widgets: Independent");
}

#[tokio::test]
async fn graph_paginates_past_ten_pages_while_queue_reads_keep_label_filter() {
    let h = flowing(2);
    for n in 1..=12 {
        let lbls: &[&str] = if n == 12 { &[FLOW] } else { &[] };
        issue(&h, REPO, n, lbls, n as u32);
    }
    h.github.set_issue_page(1);

    let before_queue = h.github.calls().len();
    let f = flow(&h).await;
    let queue_reads: Vec<Value> = h.github.calls()[before_queue..]
        .iter()
        .filter(|c| c["operation"] == "flowIssues" && c["variables"]["name"] == "widgets")
        .cloned()
        .collect();
    assert_eq!(labels(&f["queue"]), ["widgets#12"]);
    assert_eq!(queue_reads.len(), 1, "queue read filters server-side by optIn.label: {queue_reads:?}");
    assert_eq!(queue_reads[0]["variables"]["label"], FLOW);

    let before_graph = h.github.calls().len();
    let g = graph(&h).await;
    let graph_reads: Vec<Value> = h.github.calls()[before_graph..]
        .iter()
        .filter(|c| c["operation"] == "flowIssues" && c["variables"]["name"] == "widgets")
        .cloned()
        .collect();
    assert_eq!(graph_reads.len(), 12, "graph read paginates through all 12 pages: {graph_reads:?}");
    assert!(graph_reads[0]["variables"].get("label").is_none());
    assert_eq!(g["graph"]["nodes"].as_array().unwrap().len(), 12);
}

#[tokio::test]
async fn an_identity_only_discovered_project_launches_ready_issues() {
    let cfg = Config::from_value(json!({"flow": {"maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    let mut tools_proj = project("p-tools", "/src/tools");
    tools_proj["repositoryIdentity"] = json!({
        "canonicalKey": "github.com/acme/tools", "owner": "acme", "name": "tools",
        "locator": {"source": "git-remote", "remoteName": "origin", "remoteUrl": "https://github.com/acme/tools.git"}
    });
    h.fake.set_projects(vec![tools_proj]);
    issue(&h, TOOLS, 7, &[], 1);

    let pick = next(&h).await;

    assert_eq!(pick["picked"][0]["launched"]["ok"], true, "{pick}");
    assert_eq!(h.fake.launched().len(), 1);
    assert_eq!(h.fake.launched()[0]["projectId"], "p-tools");
    assert_eq!(h.fake.launched()[0]["title"], "tools#7: Issue 7");
}

#[tokio::test]
async fn switching_to_graph_only_flow_retires_open_launch_cards() {
    let mut h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    let picked = next(&h).await;
    let id = picked["picked"][0]["card"].as_str().unwrap().to_string();
    assert_eq!(flow_cards(&h).len(), 1);

    h.config = Config::from_value(json!({"flow": {"excludeRepos": [TOOLS]}})).unwrap();
    h.reopen();
    reconcile(&h).await;

    assert!(flow_cards(&h).is_empty(), "stale launch card should be retired");
    let resolved = h.app.wf.cards_with(true).unwrap();
    let card = resolved.iter().find(|c| c.id == id).unwrap();
    assert_eq!(card.resolution.as_deref(), Some("flow.launch is off"));
}

#[tokio::test]
async fn padded_opt_in_label_matches_identically_in_queue_and_graph_reads() {
    let cfg = Config::from_value(json!({
        "flow": {"repos": [REPO], "optIn": {"label": " flow "}, "maxTickets": 2}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[], 2);

    let q = flow(&h).await;
    let g = graph(&h).await;

    assert_eq!(labels(&q["queue"]), ["widgets#1"]);
    assert_eq!(labels(&g["queue"]), ["widgets#1"]);
    assert_eq!(node(&g, "acme/widgets#1")["ready"], true);
    let queue_call = h.github.calls().into_iter().find(|c| c["operation"] == "flowIssues").unwrap();
    assert_eq!(queue_call["variables"]["label"], FLOW);
}

#[tokio::test]
async fn launch_routing_prefers_matching_origin_port_before_identity_fallback() {
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO], "maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg.clone());
    let mut wrong_port = project("p-port", "/src/port");
    wrong_port["repositoryIdentity"] = json!({"owner": "acme", "name": "widgets"});
    let right_origin = project("p-origin", "/src/origin");
    h.fake.set_projects(vec![wrong_port.clone(), right_origin]);
    h.remotes.set("/src/port", "https://github.com:8443/acme/widgets.git");
    h.remotes.set("/src/origin", "https://github.com/acme/widgets.git");
    issue(&h, REPO, 4, &[], 1);

    let pick = next(&h).await;

    assert_eq!(pick["picked"][0]["launched"]["ok"], true, "{pick}");
    assert_eq!(h.fake.launched()[0]["projectId"], "p-origin");

    // When only a mismatched-origin project exists, identity fallback must not select it.
    let h2 = H::build(Vec::new(), cfg);
    h2.fake.set_projects(vec![wrong_port]);
    h2.remotes.set("/src/port", "https://github.com:8443/acme/widgets.git");
    issue(&h2, REPO, 5, &[], 1);

    let pick2 = next(&h2).await;

    assert_eq!(pick2["picked"][0]["launched"]["ok"], false, "{pick2}");
    assert!(h2.fake.launched().is_empty());
}

#[tokio::test]
async fn local_mirror_origin_falls_back_to_github_identity_for_discovery_and_launch() {
    let mut mirror = project("p-mirror", "/src/mirror");
    mirror["repositoryIdentity"] = json!({"owner": "acme", "name": "widgets"});

    // Zero-config graph discovers the repo via repositoryIdentity when origin is a local path.
    let h_graph = H::build(Vec::new(), Config::default());
    h_graph.fake.set_projects(vec![mirror.clone()]);
    h_graph.remotes.set("/src/mirror", "/mirrors/widgets.git");
    issue(&h_graph, REPO, 1, &[], 1);

    let g = graph(&h_graph).await;
    assert_eq!(g["graph"]["nodes"].as_array().unwrap().len(), 1, "{g}");
    assert_eq!(node(&g, "acme/widgets#1")["repo"], REPO);

    // Auto-launch also falls back to repositoryIdentity when origin cannot be parsed as a remote.
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO], "maxTickets": 1, "launch": "auto"}})).unwrap();
    let h_launch = H::build(Vec::new(), cfg);
    h_launch.fake.set_projects(vec![mirror]);
    h_launch.remotes.set("/src/mirror", "/mirrors/widgets.git");
    issue(&h_launch, REPO, 2, &[], 1);

    let pick = next(&h_launch).await;
    assert_eq!(pick["picked"][0]["launched"]["ok"], true, "{pick}");
    assert_eq!(h_launch.fake.launched()[0]["projectId"], "p-mirror");
}

#[tokio::test]
async fn single_segment_non_github_and_unavailable_origins_block_identity_fallback() {
    let mut ssh_proj = project("p-ssh", "/src/ssh");
    ssh_proj["repositoryIdentity"] = json!({"owner": "acme", "name": "widgets"});
    let mut timeout_proj = project("p-timeout", "/src/timeout");
    timeout_proj["repositoryIdentity"] = json!({"owner": "acme", "name": "widgets"});

    // Zero-config graph must not discover acme/widgets from either project.
    let h_graph = H::build(Vec::new(), Config::default());
    h_graph.fake.set_projects(vec![ssh_proj.clone(), timeout_proj.clone()]);
    h_graph.remotes.set("/src/ssh", "ssh://git@git.example.com/widgets.git");
    h_graph.remotes.set_unavailable("/src/timeout");
    issue(&h_graph, REPO, 1, &[], 1);

    let g = graph(&h_graph).await;
    assert_eq!(g["graph"]["nodes"], json!([]), "{g}");
    assert!(h_graph.github.calls().is_empty(), "{:?}", h_graph.github.calls());

    // Auto-launch must not route acme/widgets issues to either project.
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO], "maxTickets": 1, "launch": "auto"}})).unwrap();
    let h_launch = H::build(Vec::new(), cfg);
    h_launch.fake.set_projects(vec![ssh_proj, timeout_proj]);
    h_launch.remotes.set("/src/ssh", "ssh://git@git.example.com/widgets.git");
    h_launch.remotes.set_unavailable("/src/timeout");
    issue(&h_launch, REPO, 2, &[], 1);

    let pick = next(&h_launch).await;
    assert_eq!(pick["picked"][0]["launched"]["ok"], false, "{pick}");
    assert!(h_launch.fake.launched().is_empty());
}

#[tokio::test]
async fn discovery_does_not_overwrite_cached_project_repo_for_legacy_tickets() {
    let fork = "fork/widgets";
    let cfg = Config::from_value(json!({"flow": {"includeRepos": [REPO], "maxTickets": 2, "launch": "ask"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    let mut proj = project("p-widgets", "/src/widgets");
    proj["repositoryIdentity"] = json!({"owner": "acme", "name": "widgets"});
    h.fake.set_projects(vec![proj]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");

    // Open a legacy ticket without a stored issue URL, placed in p-widgets, and learn its repo.
    let mut th = inspan::fake::thread("mcp:legacy41", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:legacy41", "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();

    // Now the workspace origin points at fork/widgets while both repos have an open #41.
    h.remotes.set("/src/widgets", "git@github.com:fork/widgets.git");
    issue(&h, REPO, 41, &[], 1);
    issue(&h, fork, 41, &[], 2);

    let g = graph(&h).await;

    assert_eq!(g["running"].as_array().unwrap().len(), 1, "{g}");
    assert_eq!(g["running"][0]["repo"], REPO, "legacy ticket must stay on original repo: {g}");
    assert_eq!(g["queue"].as_array().unwrap().len(), 1, "{g}");
    assert_eq!(g["queue"][0]["repo"], fork, "fork#41 must remain queued instead of suppressed: {g}");
}

#[tokio::test]
async fn renamed_repo_routes_launch_applies_canonical_exclude_and_deduplicates_issues() {
    let old = "acme/old";
    let cfg = Config::from_value(json!({"flow": {"includeRepos": [REPO], "maxTickets": 2, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-old", "/src/old")]);
    h.remotes.set("/src/old", "https://github.com/acme/old.git");
    h.github.alias_repo(old, REPO);
    issue(&h, REPO, 1, &[], 1);

    // Discovered acme/old and included acme/widgets both return acme/widgets#1: queue lists it once.
    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#1"], "{f}");

    // Launch routing uses the verified canonical alias so p-old receives the launch.
    let pick = next(&h).await;
    assert_eq!(pick["picked"][0]["launched"]["ok"], true, "{pick}");
    assert_eq!(h.fake.launched()[0]["projectId"], "p-old");

    // Excluding the canonical name acme/widgets suppresses issues discovered via stale acme/old.
    let ex_cfg =
        Config::from_value(json!({"flow": {"excludeRepos": [REPO], "maxTickets": 1, "launch": "auto"}})).unwrap();
    let h2 = H::build(Vec::new(), ex_cfg);
    h2.fake.set_projects(vec![project("p-old", "/src/old")]);
    h2.remotes.set("/src/old", "https://github.com/acme/old.git");
    h2.github.alias_repo(old, REPO);
    issue(&h2, REPO, 2, &[], 1);

    let f2 = flow(&h2).await;
    assert_eq!(f2["queue"], json!([]), "{f2}");
    let pick2 = next(&h2).await;
    assert_eq!(pick2["picked"], json!([]), "{pick2}");
    assert!(h2.fake.launched().is_empty());
}

#[tokio::test]
async fn unreadable_discovered_repo_preserves_running_ticket_capacity() {
    let cfg = Config::from_value(json!({"flow": {"maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    // Only acme/tools is readable in FakeGitHub; acme/widgets returns a GraphQL error.
    issue(&h, TOOLS, 2, &[], 1);

    // Open running ticket in acme/widgets fills the single maxTickets slot.
    let mut th = inspan::fake::thread("mcp:w1", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf(
        "mcp:w1",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "https://github.com/acme/widgets/issues/1"}),
    )
    .await;

    let pick = next(&h).await;
    assert_eq!(pick["free"], 0, "unreadable repo's running ticket must keep its slot: {pick}");
    assert_eq!(pick["picked"], json!([]), "{pick}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn unavailable_origin_keeps_auto_launch_retryable_until_git_recovers() {
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO], "maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg.clone());
    let mut timeout_proj = project("p-timeout", "/src/timeout");
    timeout_proj["repositoryIdentity"] = json!({"owner": "acme", "name": "widgets"});
    h.fake.set_projects(vec![timeout_proj]);
    h.remotes.set_unavailable("/src/timeout");
    issue(&h, REPO, 1, &[], 1);

    let pick1 = next(&h).await;
    assert_eq!(pick1["picked"][0]["launched"]["ok"], false, "{pick1}");
    assert_eq!(pick1["picked"][0]["launched"]["retryable"], true, "{pick1}");
    assert!(h.fake.launched().is_empty());
    let f = flow(&h).await;
    assert_eq!(labels(&f["skipped"]), Vec::<String>::new(), "unavailable origin must not save skip: {f}");
    assert_eq!(labels(&f["queue"]), ["widgets#1"], "{f}");

    // Once git recovers, auto-launch retries and launches without any label/blocker change.
    h.remotes.set("/src/timeout", "git@github.com:acme/widgets.git");
    let pick2 = next(&h).await;
    assert_eq!(pick2["picked"][0]["launched"]["ok"], true, "{pick2}");
    assert_eq!(h.fake.launched()[0]["projectId"], "p-timeout");

    // Confirmed mismatch still saves a skip as before.
    let h_mismatch = H::build(Vec::new(), cfg);
    let mut ssh_proj = project("p-ssh", "/src/ssh");
    ssh_proj["repositoryIdentity"] = json!({"owner": "acme", "name": "widgets"});
    h_mismatch.fake.set_projects(vec![ssh_proj]);
    h_mismatch.remotes.set("/src/ssh", "ssh://git@git.example.com/widgets.git");
    issue(&h_mismatch, REPO, 2, &[], 1);

    let pick_m = next(&h_mismatch).await;
    assert_eq!(pick_m["picked"][0]["launched"]["ok"], false, "{pick_m}");
    assert_ne!(pick_m["picked"][0]["launched"]["retryable"], true, "{pick_m}");
    assert_eq!(labels(&flow(&h_mismatch).await["skipped"]), ["widgets#2"]);
}

#[tokio::test]
async fn recreated_old_repo_evicts_cached_alias_during_launch_routing() {
    let old = "acme/old";
    let h = H::build(Vec::new(), Config::default());
    h.fake.set_projects(vec![project("p-old", "/src/old")]);
    h.remotes.set("/src/old", "https://github.com/acme/old.git");
    h.github.alias_repo(old, REPO);
    issue(&h, REPO, 1, &[], 1);

    // Graph read caches acme/old -> acme/widgets.
    let g = graph(&h).await;
    assert_eq!(node(&g, "acme/widgets#1")["repo"], REPO);

    // Owner later recreates an unrelated repo at acme/old, ending the redirect.
    h.github.unalias_repo(old);
    h.github.add_repo(old);

    let res = h
        .app
        .wf
        .launch_ticket(inspan::board::LaunchArgs {
            issue: format!("{REPO}#7"),
            parent_issue: None,
            part: None,
            project: None,
            title: None,
            model: None,
            effort: None,
            profile: None,
        })
        .await
        .unwrap();
    assert_eq!(res["ok"], false, "recreated old repo must not match stale alias: {res}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn pre_rename_open_ticket_matches_canonical_issue_in_plan_graph_and_launch_guard() {
    let old = "acme/old";
    let cfg = Config::from_value(json!({"flow": {"maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-old", "/src/old")]);
    h.remotes.set("/src/old", "https://github.com/acme/old.git");
    h.github.alias_repo(old, REPO);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[], 2);

    // Existing open ticket still stores the pre-rename URL acme/old#1.
    let mut th = inspan::fake::thread("mcp:old1", "running", T0);
    th["projectId"] = json!("p-old");
    h.fake.put(th);
    h.wf(
        "mcp:old1",
        "join",
        json!({"parent": BOARD, "label": "old#1", "role": "ticket", "issue": "https://github.com/acme/old/issues/1"}),
    )
    .await;

    let g = graph(&h).await;
    assert_eq!(g["running"].as_array().unwrap().len(), 1, "{g}");
    assert_eq!(g["running"][0]["repo"], REPO, "{g}");
    assert_eq!(g["free"], 0, "{g}");
    assert_eq!(labels(&g["queue"]), ["widgets#2"], "widgets#1 must not re-enter queue: {g}");
    assert_eq!(node(&g, "acme/widgets#1")["ticket"]["thread"], "mcp:old1", "{g}");
    assert!(
        g["graph"]["nodes"].as_array().unwrap().iter().all(|n| n["id"] != "acme/old#1"),
        "graph must attach ticket to canonical node without duplicate orphan: {g}"
    );

    // Duplicate-launch guard also blocks launching acme/widgets#1 while acme/old#1 is open.
    let dup = h
        .app
        .wf
        .launch_ticket(inspan::board::LaunchArgs {
            issue: format!("{REPO}#1"),
            parent_issue: None,
            part: None,
            project: None,
            title: None,
            model: None,
            effort: None,
            profile: None,
        })
        .await;
    assert!(dup.is_err(), "duplicate launch of renamed issue must fail: {dup:?}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn ambiguous_legacy_ticket_without_metadata_reserves_capacity_without_attaching() {
    let cfg = Config::from_value(json!({"flow": {"maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-acme", "/src/acme"), project("p-fork", "/src/fork")]);
    h.remotes.set("/src/acme", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/fork", "git@github.com:fork/widgets.git");
    // Only acme/widgets is readable; fork/widgets returns a GraphQL error.
    issue(&h, REPO, 41, &[], 1);
    issue(&h, REPO, 42, &[], 2);

    // Legacy running ticket has no stored issue, repo, or project metadata.
    ticket(&h, "mcp:ambig41", "widgets#41").await;

    let f = flow(&h).await;
    assert_eq!(f["free"], 0, "ambiguous legacy ticket must reserve capacity: {f}");
    assert_eq!(labels(&f["queue"]), ["widgets#41", "widgets#42"], "ambiguous ticket must not attach to acme#41: {f}");
    let pick = next(&h).await;
    assert_eq!(pick["free"], 0, "{pick}");
    assert_eq!(pick["picked"], json!([]), "{pick}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn unavailable_origin_during_discovery_preserves_running_ticket_capacity() {
    let cfg = Config::from_value(json!({"flow": {"maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set_unavailable("/src/widgets");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    issue(&h, TOOLS, 2, &[], 1);

    // Open running ticket occupies the single slot on p-widgets whose origin lookup timed out.
    let mut th = inspan::fake::thread("mcp:w1", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf(
        "mcp:w1",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "https://github.com/acme/widgets/issues/1"}),
    )
    .await;

    // Partial graph still renders acme/tools#2, while capacity stays occupied so nothing launches.
    let g = graph(&h).await;
    assert_eq!(node(&g, "acme/tools#2")["title"], "Issue 2", "{g}");
    assert_eq!(g["free"], 0, "unavailable discovery must preserve running ticket slot: {g}");
    let pick = next(&h).await;
    assert_eq!(pick["free"], 0, "{pick}");
    assert_eq!(pick["picked"], json!([]), "{pick}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn pending_ticket_uses_saved_project_under_unavailable_discovery() {
    let cfg = Config::from_value(json!({"flow": {"maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg.clone());
    h.fake.set_projects(vec![
        project("p-gitlab", "/src/gitlab"),
        project("p-timeout", "/src/timeout"),
        project("p-tools", "/src/tools"),
    ]);
    h.remotes.set("/src/gitlab", "git@gitlab.com:acme/internal.git");
    h.remotes.set_unavailable("/src/timeout");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    issue(&h, TOOLS, 2, &[], 1);

    // A pending dispatch saved with confirmed non-GitHub p-gitlab must not consume the GitHub slot.
    let params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    h.app
        .store
        .pending_put(&Pending {
            parent: BOARD.into(),
            label: "gitlab: refactor".into(),
            role: "ticket".into(),
            params,
            at: T0.into(),
            reported: false,
            thread: None,
            link: None,
            project: Some("p-gitlab".into()),
            identity: Default::default(),
            brief: None,
            nudged: None,
            unlinked: false,
            launch: Default::default(),
            launch_id: None,
            profile: None,
        })
        .unwrap();

    let f = flow(&h).await;
    assert_eq!(f["free"], 1, "non-GitHub pending dispatch must not consume slot: {f}");

    // A pending dispatch saved with unavailable p-timeout must still reserve capacity.
    let h2 = H::build(Vec::new(), cfg);
    h2.fake.set_projects(vec![project("p-timeout", "/src/timeout"), project("p-tools", "/src/tools")]);
    h2.remotes.set_unavailable("/src/timeout");
    h2.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    issue(&h2, TOOLS, 3, &[], 1);
    h2.app
        .store
        .pending_put(&Pending {
            parent: BOARD.into(),
            label: "timeout: task".into(),
            role: "ticket".into(),
            params,
            at: T0.into(),
            reported: false,
            thread: None,
            link: None,
            project: Some("p-timeout".into()),
            identity: Default::default(),
            brief: None,
            nudged: None,
            unlinked: false,
            launch: Default::default(),
            launch_id: None,
            profile: None,
        })
        .unwrap();

    let pick2 = next(&h2).await;
    assert_eq!(pick2["free"], 0, "pending ticket on unavailable project must keep slot: {pick2}");
    assert_eq!(pick2["picked"], json!([]), "{pick2}");
    assert!(h2.fake.launched().is_empty());
}

#[tokio::test]
async fn body_dependencies_block_the_queue_emit_body_edges_and_skip_fenced_code() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[], 1); // Unlabelled epic
    issue(&h, REPO, 2, &[], 2); // Unlabelled open blocker
    issue(&h, REPO, 3, &[FLOW], 3); // Blocked by #2 via prose + Flow Track
    issue(&h, REPO, 4, &[FLOW], 4); // Blocked by cross-repo tools#7 via ## Flow + fenced noise
    issue(&h, REPO, 5, &[FLOW], 5); // Both native + body blocker on #2 (native wins)
    issue(&h, REPO, 6, &[FLOW], 6); // Ready: only mentions Depends on #2 inside fenced & inline code
    issue(&h, TOOLS, 7, &[], 7); // Cross-repo blocker
    issue(&h, REPO, 8, &[FLOW], 8); // Child via #1 tasklist + After #2

    h.github.set_body(
        REPO,
        1,
        "## Tasks\n- [ ] #8 Child task\n- [ ] Write docs for #999\n\n## Flow\n- Track: flow-dag\n",
    );
    h.github.set_body(
        REPO,
        3,
        "Depends on #2 (Phase 1).\nPhase P1 of #1.\n\n## Flow\n- Parent: #1\n- Track: flow-dag\n- Touches: `src/flow.rs`, `src/board.html`\n",
    );
    h.github.set_body(
        REPO,
        4,
        "```markdown\nDepends on #999\n## Flow\n- Track: fake-track\n```\n~~~\nBlocked by #888\n~~~\n\n## Flow\n- Blocked by: acme/tools#7\n- Track: sync-track\n",
    );
    h.github.set_blockers(REPO, 5, &[(REPO, 2)]);
    h.github.set_body(REPO, 5, "Blocked by #2\n\n## Flow\n- Blocked by: #2\n");
    h.github.set_body(
        REPO,
        6,
        "Docs note: write `Depends on #2` or ``Blocked by #7``.\n<!-- Depends on #2 -->\n```text\nDepends on #2\n```\nAfter merging, check the logs.\n",
    );
    h.github.set_body(REPO, 8, "After #2\n");

    // Queue-only read (wf.flow() with optIn.label) must still block on unlabelled body blockers (#2 and tools#7).
    let q = flow(&h).await;
    assert_eq!(labels(&q["queue"]), ["widgets#6"], "only #6 is unblocked: {q}");
    assert_eq!(labels(&q["blocked"]), ["widgets#3", "widgets#4", "widgets#5", "widgets#8"], "{q}");
    let b4 = q["blocked"].as_array().unwrap().iter().find(|x| x["label"] == "widgets#4").unwrap();
    assert_eq!(labels(&b4["blockers"]), ["tools#7"]);

    // Full graph read carries source provenance, Flow Track lanes, tasklist parent, and zero false warnings.
    let g = graph(&h).await;
    assert_eq!(g["graph"]["warnings"], json!([]), "clean DAG must have no warnings: {g}");
    assert_eq!(
        (node(&g, "acme/widgets#3")["track"].as_str(), node(&g, "acme/widgets#3")["trackBy"].as_str()),
        (Some("flow-dag"), Some("label"))
    );
    assert_eq!(
        (node(&g, "acme/widgets#4")["track"].as_str(), node(&g, "acme/widgets#4")["trackBy"].as_str()),
        (Some("sync-track"), Some("label"))
    );
    assert_eq!(node(&g, "acme/widgets#8")["parent"], "acme/widgets#1");
    assert_eq!(
        g["graph"]["edges"],
        json!([
            {"from": "acme/widgets#3", "to": "acme/widgets#2", "kind": "blockedBy", "source": "body"},
            {"from": "acme/widgets#3", "to": "acme/widgets#1", "kind": "parent", "source": "body"},
            {"from": "acme/widgets#4", "to": "acme/tools#7", "kind": "blockedBy", "source": "body"},
            {"from": "acme/widgets#5", "to": "acme/widgets#2", "kind": "blockedBy", "source": "github"},
            {"from": "acme/widgets#8", "to": "acme/widgets#2", "kind": "blockedBy", "source": "body"},
            {"from": "acme/widgets#8", "to": "acme/widgets#1", "kind": "parent", "source": "body"},
        ])
    );

    // Closing #2 unblocks #3, #5, and #8 in both wf.flow() and graph, preserving body edge + unblockedBy.
    h.github.close_issue(REPO, 2);
    let q2 = flow(&h).await;
    assert_eq!(labels(&q2["queue"]), ["widgets#3", "widgets#5", "widgets#6", "widgets#8"], "{q2}");
    let q3 = q2["queue"].as_array().unwrap().iter().find(|x| x["label"] == "widgets#3").unwrap();
    assert_eq!(labels(&q3["unblockedBy"]), ["widgets#2"]);
    let g2 = graph(&h).await;
    assert_eq!(node(&g2, "acme/widgets#2")["state"], "closed");
    assert_eq!(node(&g2, "acme/widgets#3")["ready"], true);
}

#[tokio::test]
async fn plain_blocked_label_holds_issue_with_diagnostic_while_external_keeps_its_behavior() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW, "blocked"], 1);
    issue(&h, REPO, 2, &[FLOW, "Blocked"], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    issue(&h, REPO, 4, &[FLOW, "blocked: external"], 4);
    h.github.set_body(REPO, 2, "Depends on #3");

    let g = graph(&h).await;
    assert_eq!(labels(&g["queue"]), ["widgets#3"], "{g}");
    assert_eq!(labels(&g["blocked"]), ["widgets#1", "widgets#2", "widgets#4"], "{g}");

    let b = |lbl: &str| g["blocked"].as_array().unwrap().iter().find(|x| x["label"] == lbl).unwrap();
    assert_eq!(b("widgets#1")["blockedLabel"], true);
    assert_eq!(b("widgets#1")["external"], false);
    assert_eq!(b("widgets#1")["blockers"], json!([]));
    assert_eq!(b("widgets#2")["blockedLabel"], true);
    assert_eq!(labels(&b("widgets#2")["blockers"]), ["widgets#3"]);
    assert_eq!(b("widgets#4")["external"], true);
    assert!(b("widgets#4").get("blockedLabel").is_none());

    // Only #1 has no open blocker linked, so only #1 gets the blockedLabel diagnostic.
    assert_eq!(
        node(&g, "acme/widgets#1")["warnings"],
        json!([{"kind": "blockedLabel", "message": "Labelled \"blocked\" with no open blocker linked"}])
    );
    assert_eq!(node(&g, "acme/widgets#2")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#4")["warnings"], json!([]));
    assert_eq!(
        g["graph"]["warnings"],
        json!([{
            "kind": "blockedLabel",
            "message": "widgets#1: Labelled \"blocked\" with no open blocker linked",
            "nodes": ["acme/widgets#1"]
        }])
    );

    // Once #3 closes, #2 still stays blocked by its plain `blocked` label and now gets the diagnostic.
    h.github.close_issue(REPO, 3);
    let g2 = graph(&h).await;
    assert_eq!(labels(&g2["queue"]), Vec::<String>::new());
    assert_eq!(labels(&g2["blocked"]), ["widgets#1", "widgets#2", "widgets#4"]);
    assert_eq!(node(&g2, "acme/widgets#2")["warnings"][0]["kind"], "blockedLabel");
}

#[tokio::test]
async fn sibling_title_and_phase_references_resolve_unambiguously_and_flag_unresolved_refs() {
    let h = flowing(4);
    // Epic #10 with unlabelled Phase 1 (#11) and flow-opted Phase 2 (#12) & title-ref (#13).
    h.github.set_issue(REPO, github_issue(10, "Epic: DAG", &[], "2026-10-01T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(11, "feat: zero-config graph", &[], "2026-10-02T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(12, "feat: body parser", &[FLOW], "2026-10-03T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(13, "feat: UI edges", &[FLOW], "2026-10-04T09:00:00Z"));
    h.github.set_body(REPO, 11, "## Scope (Phase 1 of #10)\n");
    h.github.set_body(REPO, 12, "Part of #10\nDepends on Phase 1\n");
    h.github.set_body(REPO, 13, "Part of #10\nBlocked by \"zero-config graph\"\n");

    // Second epic #20 also has a Phase 1 (#21) so repo-wide "Phase 1" is ambiguous.
    h.github.set_issue(REPO, github_issue(20, "Epic: Auth", &[], "2026-10-05T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(21, "Phase 1: auth schema", &[], "2026-10-06T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(22, "Phase 2: auth UI", &[FLOW], "2026-10-07T09:00:00Z"));
    h.github.set_body(REPO, 21, "Part of #20\n");
    h.github.set_body(REPO, 22, "Part of #20\nDepends on Phase 1\n");

    // Unparented #30 references ambiguous "Phase 1"; #31 references nonexistent "Phase 9"; #32 references missing #999.
    h.github.set_issue(REPO, github_issue(30, "Ambiguous dep", &[FLOW], "2026-10-08T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(31, "Missing phase", &[FLOW], "2026-10-09T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(32, "Missing issue num", &[FLOW], "2026-10-10T09:00:00Z"));
    h.github.set_body(REPO, 30, "Depends on Phase 1\n");
    h.github.set_body(REPO, 31, "Depends on Phase 9\n");
    h.github.set_body(REPO, 32, "Depends on #999\n");

    // Both queue-only wf.flow() and full graph must resolve unlabelled siblings and block unresolved issues.
    let q = flow(&h).await;
    let g = graph(&h).await;
    assert_eq!(labels(&q["queue"]), Vec::<String>::new(), "{q}");
    assert_eq!(
        labels(&q["blocked"]),
        ["widgets#12", "widgets#13", "widgets#22", "widgets#30", "widgets#31", "widgets#32"]
    );
    assert_eq!(labels(&g["blocked"]), labels(&q["blocked"]));

    // Epic-scoped resolution bound #12 and #13 -> #11, and #22 -> #21.
    assert_eq!(ids(&node(&g, "acme/widgets#12")["blockedBy"]), ["acme/widgets#11"]);
    assert_eq!(ids(&node(&g, "acme/widgets#13")["blockedBy"]), ["acme/widgets#11"]);
    assert_eq!(ids(&node(&g, "acme/widgets#22")["blockedBy"]), ["acme/widgets#21"]);
    assert_eq!(node(&g, "acme/widgets#12")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#13")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#22")["warnings"], json!([]));

    // Ambiguous and missing references raise explicit diagnostics without creating phantom #999.
    assert!(g["graph"]["nodes"].as_array().unwrap().iter().all(|n| n["id"] != "acme/widgets#999"));
    assert_eq!(node(&g, "acme/widgets#30")["warnings"][0]["kind"], "unresolved");
    assert!(
        node(&g, "acme/widgets#30")["warnings"][0]["message"].as_str().unwrap().contains("Ambiguous"),
        "{}",
        node(&g, "acme/widgets#30")["warnings"]
    );
    assert_eq!(node(&g, "acme/widgets#31")["warnings"][0]["raw"], "Phase 9");
    assert_eq!(node(&g, "acme/widgets#32")["warnings"][0]["raw"], "#999");
    let graph_warns = g["graph"]["warnings"].as_array().unwrap();
    assert_eq!(graph_warns.len(), 3, "{graph_warns:?}");
}

#[tokio::test]
async fn backticked_phase_titles_resolve_and_backticked_prose_raises_no_parent() {
    let h = flowing(4);
    h.github.set_issue(REPO, github_issue(39, "Epic: fuzzing", &[], "2026-10-01T09:00:00Z"));
    h.github.set_issue(
        REPO,
        github_issue(120, "feat: board primitives for answers and notes", &[], "2026-10-02T09:00:00Z"),
    );
    h.github.set_issue(
        REPO,
        github_issue(
            244,
            "test: add shared arbitrary op decoder, swarm weights, and ddmin shrinker",
            &[],
            "2026-10-03T09:00:00Z",
        ),
    );
    h.github.set_issue(
        REPO,
        github_issue(
            256,
            "feat: wire native GitHub dependencies on issue filing and sync parsed links",
            &[],
            "2026-10-04T09:00:00Z",
        ),
    );
    h.github.set_issue(REPO, github_issue(245, "test: add gate-able fakes", &[FLOW], "2026-10-05T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(187, "feat: adopt cargo-mutants", &[FLOW], "2026-10-06T09:00:00Z"));
    h.github.set_body(REPO, 120, "## Scope (Phase P2 of #39)\n");
    h.github.set_body(REPO, 244, "## Scope (Phase P2 of #39)\n");
    h.github.set_body(REPO, 256, "## Scope (Phase P2 of #39)\n");
    h.github.set_body(
        REPO,
        245,
        "Depends on Phase P2 (`test: add shared arbitrary op decoder, swarm weights, and ddmin shrinker`).\n\n## Scope (Phases P3 + P4 of #39)\n",
    );
    h.github.set_body(
        REPO,
        187,
        "Adopt `cargo-mutants` as a full, low-friction part of `inspan`'s testing workflow and CI without slowing down normal PR turnaround.\n",
    );
    h.github.close_issue(REPO, 244);
    h.github.close_issue(REPO, 256);

    let g = graph(&h).await;
    assert_eq!(labels(&g["queue"]), ["widgets#245", "widgets#187"], "{g}");
    assert_eq!(ids(&node(&g, "acme/widgets#245")["blockedBy"]), ["acme/widgets#244"]);
    assert_eq!(node(&g, "acme/widgets#245")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#187")["warnings"], json!([]));
    assert_eq!(g["graph"]["warnings"], json!([]));
}

#[tokio::test]
async fn cycles_unresolved_refs_and_edge_sources_surface_in_graph_warnings_and_board_ui() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    issue(&h, REPO, 4, &[FLOW], 4);
    issue(&h, REPO, 5, &[FLOW, "blocked"], 5);
    issue(&h, REPO, 6, &[FLOW], 6);
    issue(&h, REPO, 7, &[FLOW], 7);
    issue(&h, REPO, 8, &[FLOW], 8);

    h.github.set_body(REPO, 1, "Depends on #2\n");
    h.github.set_body(REPO, 2, "Depends on #1\n");
    h.github.set_body(REPO, 3, "Depends on #3\n");
    h.github.set_body(REPO, 4, "Depends on Phase 9\n");
    h.github.set_blockers(REPO, 6, &[(REPO, 7)]);
    h.github.set_body(REPO, 8, "Depends on #7\n");

    let (html, st, view) = panel_page(h).await;
    assert_eq!(labels(&view["queue"]), ["widgets#7"], "{view}");
    assert_eq!(
        labels(&view["blocked"]),
        ["widgets#1", "widgets#2", "widgets#3", "widgets#4", "widgets#5", "widgets#6", "widgets#8"]
    );
    let warns = view["graph"]["warnings"].as_array().unwrap();
    assert_eq!(warns.len(), 4, "2 cycles + 1 unresolved + 1 blockedLabel: {warns:?}");
    assert!(warns.iter().any(
        |w| w["kind"] == "cycle" && w["message"].as_str().unwrap().contains("widgets#1 -> widgets#2 -> widgets#1")
    ));
    assert!(
        warns
            .iter()
            .any(|w| w["kind"] == "cycle" && w["message"].as_str().unwrap().contains("widgets#3 depends on itself"))
    );
    assert!(warns.iter().any(|w| w["kind"] == "unresolved" && w["raw"] == "Phase 9"));
    assert!(warns.iter().any(|w| w["kind"] == "blockedLabel" && w["nodes"] == json!(["acme/widgets#5"])));

    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {{}});
emitState(base);
await tick();
const blockedRows = Object.fromEntries(rows("flow-b").map((row) => [row.label, row.why]));
selectTab("graph");
const banner = {{
  hidden: q("#graph-warn").hidden,
  head: q("#graph-warn .gwarn-h") ? q("#graph-warn .gwarn-h").textContent : null,
  items: document.querySelectorAll("#graph-warn li").map((li) => [li.dataset.kind, li.textContent]),
}};
const edgeMeta = document.querySelectorAll(".ge").map((p) => [p.getAttribute("class"), p.getAttribute("data-source")]);
const warnBadge = (id) => {{
  const b = btn(id);
  const w = b.querySelector('[data-part="warn"]');
  return {{ warnClass: b.classList.contains("warn"), hidden: w.hidden, text: w.textContent }};
}};
const badges = {{
  cycle: warnBadge("acme/widgets#1"),
  selfCycle: warnBadge("acme/widgets#3"),
  unresolved: warnBadge("acme/widgets#4"),
  blockedLabel: warnBadge("acme/widgets#5"),
  clean: warnBadge("acme/widgets#7"),
}};
btn("acme/widgets#8").dispatch("click");
const bodyDepDrawer = {{ deps: deps(), warnsHidden: dp("deps-w").hidden }};
btn("acme/widgets#4").dispatch("click");
const warnDrawer = {{
  warnsHidden: dp("deps-w").hidden,
  warns: document.querySelectorAll('#drawer [data-part="deps-w"] li').map((li) => li.textContent),
  note: dp("note-m").textContent,
}};
btn("acme/widgets#8").dispatch("pointerover");
const hoverBodyEdge = document.querySelectorAll(".ge").map((p) => p.getAttribute("class"));
// Clean payload hides the warning banner again.
paintFlow({{ ...view, graph: {{ ...view.graph, warnings: [] }} }});
const clearedHidden = q("#graph-warn").hidden;
return {{ blockedRows, banner, edgeMeta, badges, bodyDepDrawer, warnDrawer, hoverBodyEdge, clearedHidden }};
"##
        ),
    );

    assert_eq!(r["blockedRows"]["widgets#4"], "unresolved: Phase 9 · priority: none", "{r}");
    assert_eq!(r["blockedRows"]["widgets#5"], "labelled blocked (no blocker linked) · priority: none", "{r}");
    assert_eq!(r["banner"]["hidden"], false, "{r}");
    assert_eq!(
        r["banner"]["head"], "Graph diagnostics: 2 cycles, 1 unresolved reference, 1 unlinked blocked label",
        "{r}"
    );
    assert_eq!(r["banner"]["items"].as_array().unwrap().len(), 4, "{r}");
    assert!(
        r["edgeMeta"].as_array().unwrap().contains(&json!(["ge", "github"]))
            && r["edgeMeta"].as_array().unwrap().contains(&json!(["ge src-body", "body"])),
        "native and body edges render with distinct classes and data-source: {r}"
    );
    assert_eq!(r["badges"]["cycle"], json!({"warnClass": true, "hidden": false, "text": "cycle"}), "{r}");
    assert_eq!(r["badges"]["selfCycle"], json!({"warnClass": true, "hidden": false, "text": "cycle"}), "{r}");
    assert_eq!(r["badges"]["unresolved"], json!({"warnClass": true, "hidden": false, "text": "unresolved"}), "{r}");
    assert_eq!(r["badges"]["blockedLabel"], json!({"warnClass": true, "hidden": false, "text": "warning"}), "{r}");
    assert_eq!(r["badges"]["clean"], json!({"warnClass": false, "hidden": true, "text": ""}), "{r}");
    assert_eq!(r["bodyDepDrawer"], json!({"deps": ["Blocked bywidgets#7readybody"], "warnsHidden": true}), "{r}");
    assert_eq!(r["warnDrawer"]["warnsHidden"], false, "{r}");
    assert_eq!(r["warnDrawer"]["warns"], json!(["Unresolved blocker reference \"Phase 9\""]), "{r}");
    assert!(r["hoverBodyEdge"].as_array().unwrap().contains(&json!("ge src-body up")), "{r}");
    assert_eq!(r["clearedHidden"], true, "{r}");
}

#[tokio::test]
async fn body_blocker_changes_invalidate_skip_memory() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[], 2);
    let first = next(&h).await;
    let id = first["picked"][0]["card"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, "skip").await.unwrap();
    assert_eq!(labels(&flow(&h).await["skipped"]), ["widgets#1"]);

    // Adding an open body blocker moves #1 to blocked and clears stale skip when it later closes.
    h.github.set_body(REPO, 1, "Depends on #2\n");
    assert_eq!(labels(&flow(&h).await["blocked"]), ["widgets#1"]);
    h.github.close_issue(REPO, 2);
    assert_eq!(labels(&flow(&h).await["queue"]), ["widgets#1"]);
}

#[tokio::test]
async fn closing_a_symbolic_sibling_unblocks_its_dependent_without_rebinding_or_warning() {
    let h = flowing(4);
    // Epic #10 with Phase 1 (#11) and Phase 2 (#12, Depends on Phase 1) and title-ref (#13).
    h.github.set_issue(REPO, github_issue(10, "Epic: DAG", &[], "2026-10-01T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(11, "feat: zero-config graph", &[], "2026-10-02T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(12, "feat: body parser", &[FLOW], "2026-10-03T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(13, "feat: UI edges", &[FLOW], "2026-10-04T09:00:00Z"));
    h.github.set_body(REPO, 11, "## Scope (Phase 1 of #10)\n");
    h.github.set_body(REPO, 12, "Part of #10\nDepends on Phase 1\n");
    h.github.set_body(REPO, 13, "Part of #10\nBlocked by \"zero-config graph\"\n");

    // Second open Phase 1 in another epic must never steal resolution when #11 closes, and an
    // unparented issue referencing ambiguous "Phase 1" must stay ambiguous after #11 closes.
    h.github.set_issue(REPO, github_issue(20, "Epic: Other", &[], "2026-10-05T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(21, "Phase 1: other work", &[], "2026-10-06T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(30, "Ambiguous dep", &[FLOW], "2026-10-07T09:00:00Z"));
    h.github.set_body(REPO, 21, "Part of #20\n");
    h.github.set_body(REPO, 30, "Depends on Phase 1\n");

    // While #11 is open, #12 and #13 are blocked by #11.
    assert_eq!(labels(&flow(&h).await["queue"]), Vec::<String>::new());

    // Closing #11 unblocks #12 and #13 cleanly in both wf.flow() and graph, while #30 stays ambiguous.
    h.github.close_issue(REPO, 11);
    let q = flow(&h).await;
    assert_eq!(labels(&q["queue"]), ["widgets#12", "widgets#13"], "{q}");
    assert_eq!(labels(&q["queue"][0]["unblockedBy"]), ["widgets#11"]);
    assert_eq!(labels(&q["queue"][1]["unblockedBy"]), ["widgets#11"]);
    assert_eq!(labels(&q["blocked"]), ["widgets#30"], "ambiguous ref must not rebind to #21: {q}");

    let g = graph(&h).await;
    assert_eq!(labels(&g["queue"]), ["widgets#12", "widgets#13"], "{g}");
    assert_eq!(node(&g, "acme/widgets#11")["state"], "closed");
    assert_eq!(ids(&node(&g, "acme/widgets#12")["blockedBy"]), ["acme/widgets#11"]);
    assert_eq!(node(&g, "acme/widgets#12")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#13")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#30")["warnings"][0]["kind"], "unresolved");
}

#[tokio::test]
async fn active_unlabelled_epic_tasklist_suppresses_its_child_in_queue_and_launch() {
    let h = flowing_with(2, "auto");
    // Unlabelled epic #10 lists #11 in a tasklist; #11 has optIn label but no Parent: line of its own.
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 11, &[FLOW], 2);
    issue(&h, REPO, 12, &[FLOW], 3);
    h.github.set_body(REPO, 10, "## Tasks\n- [ ] #11 Build parser\n");
    // Also verify trailing prose after an explicit ref (#10) does not leave #12 blocked after #10 closes.
    h.github.set_body(REPO, 12, "Depends on #10, which sets up the epic.\n");
    ticket(&h, "mcp:t10", "widgets#10").await;

    // Both wf.flow() and wf.flow({ graph: true }) must suppress #11 while #10 has an active ticket.
    let q = flow(&h).await;
    let g = graph(&h).await;
    assert_eq!(labels(&q["queue"]), Vec::<String>::new(), "wf.flow() must suppress tasklist child #11: {q}");
    assert_eq!(labels(&g["queue"]), Vec::<String>::new(), "graph must suppress tasklist child #11: {g}");
    assert_eq!(labels(&q["blocked"]), ["widgets#12"], "{q}");
    assert_eq!(node(&g, "acme/widgets#12")["warnings"], json!([]), "trailing prose must not warn: {g}");

    // wf.flow.next() must not launch #11 either.
    let pick = next(&h).await;
    assert_eq!(pick["picked"], json!([]), "auto launch must not pick tasklist child #11: {pick}");
    assert!(h.fake.launched().is_empty());

    // Closing #10 on GitHub while its ticket is still active unblocks #12 (blocker) while
    // keeping #11 suppressed consistently across wf.flow(), wf.flow({ graph: true }), and next().
    h.github.close_issue(REPO, 10);
    let q2 = flow(&h).await;
    let g2 = graph(&h).await;
    assert_eq!(labels(&q2["queue"]), ["widgets#12"], "{q2}");
    assert_eq!(labels(&g2["queue"]), ["widgets#12"], "graph queue must match wf.flow(): {g2}");
    assert_eq!(labels(&q2["queue"][0]["unblockedBy"]), ["widgets#10"]);
    assert_eq!(node(&g2, "acme/widgets#11")["ready"], false);

    // Once #10's board ticket hands off, auto-launch picks up both #11 and #12 consistently.
    h.wf("mcp:t10", "send", json!({"kind": "handoff", "body": "done"})).await;
    let q3 = flow(&h).await;
    let g3 = graph(&h).await;
    assert_eq!(labels(&q3["running"]), ["widgets#11", "widgets#12"], "{q3}");
    assert_eq!(labels(&g3["running"]), ["widgets#11", "widgets#12"], "{g3}");
    assert_eq!(labels(&q3["queue"]), Vec::<String>::new(), "{q3}");
    assert_eq!(labels(&g3["queue"]), Vec::<String>::new(), "{g3}");
}

#[tokio::test]
async fn closed_symbolic_sibling_paginates_past_100_and_closed_epic_never_overrides_open_epic() {
    let h = flowing(4);
    // S1: older closed blocker #1 ("Setup auth") buried behind 105 newer closed issues.
    h.github.set_issue(REPO, github_issue(1, "Setup auth", &[], "2026-01-01T00:00:00Z"));
    h.github.close_issue(REPO, 1);
    for n in 100..205u64 {
        let day = ((n - 100) % 28) + 1;
        let month = ((n - 100) / 28) + 2;
        h.github.set_issue(
            REPO,
            github_issue(n, &format!("Closed noise {n}"), &[], &format!("2026-{month:02}-{day:02}T00:00:00Z")),
        );
        h.github.close_issue(REPO, n);
    }
    h.github.set_issue(REPO, github_issue(2, "Use auth", &[FLOW], "2026-10-01T09:00:00Z"));
    h.github.set_body(REPO, 2, "Depends on \"Setup auth\"\n");

    // S7: older closed epic #3 lists closed Phase 1 (#4) AND open child #12 in its tasklist,
    // while current open epic #10 lists open Phase 1 (#11) and open child #12.
    h.github.set_issue(REPO, github_issue(3, "Old closed epic", &[], "2026-01-02T00:00:00Z"));
    h.github.set_body(REPO, 3, "- [x] #4\n- [x] #12\n");
    h.github.close_issue(REPO, 3);
    h.github.set_issue(REPO, github_issue(4, "Phase 1: old", &[], "2026-01-03T00:00:00Z"));
    h.github.close_issue(REPO, 4);

    h.github.set_issue(REPO, github_issue(10, "Current open epic", &[], "2026-10-02T09:00:00Z"));
    h.github.set_body(REPO, 10, "- [ ] #11\n- [ ] #12\n");
    h.github.set_issue(REPO, github_issue(11, "Phase 1: current", &[], "2026-10-03T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(12, "Phase 2: current", &[FLOW], "2026-10-04T09:00:00Z"));
    h.github.set_body(REPO, 12, "Depends on Phase 1\n");

    let q = flow(&h).await;
    let g = graph(&h).await;
    // #2 resolves older closed #1 past 100 newer closed issues and is ready with zero warnings.
    assert_eq!(labels(&q["queue"]), ["widgets#2"], "{q}");
    assert_eq!(labels(&q["queue"][0]["unblockedBy"]), ["widgets#1"]);
    assert_eq!(node(&g, "acme/widgets#2")["warnings"], json!([]));
    // #12 stays blocked by open #11 (from open epic #10), never redirected to closed #4 via closed epic #3.
    assert_eq!(labels(&q["blocked"]), ["widgets#12"], "{q}");
    assert_eq!(labels(&q["blocked"][0]["blockers"]), ["widgets#11"]);
    assert_eq!(labels(&g["queue"]), ["widgets#2"], "{g}");
    assert_eq!(ids(&node(&g, "acme/widgets#12")["blockedBy"]), ["acme/widgets#11"]);
    assert_eq!(node(&g, "acme/widgets#12")["parent"], "acme/widgets#10");
}

#[tokio::test]
async fn sole_closed_epic_context_open_epic_precedence_and_after_prose_work_consistently() {
    let h = flowing(6);

    // S9: closed epic #1 is the sole parent of closed Phase 1 (#2) and open Phase 2 (#3);
    // another epic #20 also has Phase 1 (#21), yet #3 resolves cleanly to #2 via its sole epic #1.
    h.github.set_issue(REPO, github_issue(1, "Closed sole epic", &[], "2026-01-01T00:00:00Z"));
    h.github.set_body(REPO, 1, "- [x] #2\n- [ ] #3\n");
    h.github.close_issue(REPO, 1);
    h.github.set_issue(REPO, github_issue(2, "Phase 1: old init", &[], "2026-01-02T00:00:00Z"));
    h.github.close_issue(REPO, 2);
    h.github.set_issue(REPO, github_issue(3, "Phase 2: follow-up", &[FLOW], "2026-01-03T00:00:00Z"));
    h.github.set_body(REPO, 3, "Depends on Phase 1\n");

    h.github.set_issue(REPO, github_issue(20, "Other open epic", &[], "2026-02-01T00:00:00Z"));
    h.github.set_body(REPO, 20, "- [ ] #21\n- [ ] #30\n");
    h.github.set_issue(REPO, github_issue(21, "Phase 1: other", &[], "2026-02-02T00:00:00Z"));

    // S10: closed epic #10 with an active ticket AND open unlabelled epic #20 both list #30;
    // both wf.flow() and wf.flow({ graph: true }) must pick open epic #20 and mark #30 ready.
    h.github.set_issue(REPO, github_issue(10, "Old closed ticket epic", &[], "2026-01-04T00:00:00Z"));
    h.github.set_body(REPO, 10, "- [x] #30\n");
    h.github.close_issue(REPO, 10);
    ticket(&h, "mcp:t10", "widgets#10").await;
    h.github.set_issue(REPO, github_issue(30, "Moved child", &[FLOW], "2026-02-03T00:00:00Z"));

    // S6 + S11: colonless `After #42, Setup auth` resolves Setup auth (#43) as a real blocker;
    // `After #42, the board renders edges.` and `Depends on #42, please review before merging.`
    // stay unblocked once #42 closes; `Depends on Setup auth, Do database migration` keeps both.
    h.github.set_issue(REPO, github_issue(42, "Closed base", &[], "2026-03-01T00:00:00Z"));
    h.github.close_issue(REPO, 42);
    h.github.set_issue(REPO, github_issue(43, "Setup auth", &[], "2026-03-02T00:00:00Z"));
    h.github.set_issue(REPO, github_issue(44, "Do database migration", &[], "2026-03-03T00:00:00Z"));

    h.github.set_issue(REPO, github_issue(50, "Needs auth via After", &[FLOW], "2026-03-04T00:00:00Z"));
    h.github.set_body(REPO, 50, "After #42, Setup auth\n");

    h.github.set_issue(REPO, github_issue(51, "After with trailing prose", &[FLOW], "2026-03-05T00:00:00Z"));
    h.github.set_body(REPO, 51, "After #42, the board renders edges.\n");

    h.github.set_issue(REPO, github_issue(52, "Depends with trailing prose", &[FLOW], "2026-03-06T00:00:00Z"));
    h.github.set_body(REPO, 52, "Depends on #42, please review before merging.\n");

    h.github.set_issue(REPO, github_issue(53, "Pure title list", &[FLOW], "2026-03-07T00:00:00Z"));
    h.github.set_body(REPO, 53, "Depends on Setup auth, Do database migration\n");

    let q = flow(&h).await;
    let g = graph(&h).await;

    // Ready queue agrees across wf.flow() and wf.flow({ graph: true }): #3 (S9), #30 (S10), #51 (S6 prose), #52 (S11 prose).
    assert_eq!(labels(&q["queue"]), ["widgets#3", "widgets#30", "widgets#51", "widgets#52"], "{q}");
    assert_eq!(labels(&g["queue"]), ["widgets#3", "widgets#30", "widgets#51", "widgets#52"], "{g}");
    assert_eq!(labels(&q["queue"][0]["unblockedBy"]), ["widgets#2"]);
    assert_eq!(node(&g, "acme/widgets#3")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#30")["ready"], true);
    assert_eq!(node(&g, "acme/widgets#30")["parent"], "acme/widgets#20");
    assert_eq!(node(&g, "acme/widgets#30")["track"], "widgets#20");
    assert_eq!(node(&g, "acme/widgets#51")["warnings"], json!([]));
    assert_eq!(node(&g, "acme/widgets#52")["warnings"], json!([]));

    // #50 stays blocked by open #43 ("Setup auth"); #53 stays blocked by both #43 and #44 ("Do database migration").
    assert_eq!(labels(&q["blocked"]), ["widgets#50", "widgets#53"], "{q}");
    assert_eq!(labels(&q["blocked"][0]["blockers"]), ["widgets#43"]);
    assert_eq!(labels(&q["blocked"][1]["blockers"]), ["widgets#43", "widgets#44"]);
    assert_eq!(ids(&node(&g, "acme/widgets#50")["blockedBy"]), ["acme/widgets#42", "acme/widgets#43"]);
    assert_eq!(ids(&node(&g, "acme/widgets#53")["blockedBy"]), ["acme/widgets#43", "acme/widgets#44"]);
}

#[tokio::test]
async fn failed_sibling_read_and_out_of_range_issue_numbers_keep_dependents_safe() {
    let h = flowing_with(4, "auto");
    // #1 is closed; #2 is open unlabelled ("Setup auth"); #3 is open unlabelled blocker in another repo.
    h.github.set_issue(REPO, github_issue(1, "Base", &[], "2026-03-01T00:00:00Z"));
    h.github.close_issue(REPO, 1);
    h.github.set_issue(REPO, github_issue(2, "Setup auth", &[], "2026-03-02T00:00:00Z"));
    h.github.set_issue(TOOLS, github_issue(7, "External tool", &[], "2026-03-02T00:00:00Z"));

    // #10 has an out-of-range issue number alongside a real open cross-repo blocker: only the
    // invalid number becomes unresolved, while the batch lookup for tools#7 still succeeds.
    h.github.set_issue(REPO, github_issue(10, "Huge ref", &[FLOW], "2026-03-03T00:00:00Z"));
    h.github.set_body(REPO, 10, "Depends on #9999999999999, acme/tools#7\n");

    // #11 uses `After #1, Setup auth`. When the supplemental unlabelled OPEN read fails, Flow
    // must NOT treat `OptionalSymbolic::NotFound` as trailing prose or launch #11.
    h.github.set_issue(REPO, github_issue(11, "After failed open read", &[FLOW], "2026-03-04T00:00:00Z"));
    h.github.set_body(REPO, 11, "After #1, Setup auth\n");

    // #12 uses a required symbolic ref `After #1, "Dup auth"` where closed #3 and open unlabelled
    // #4 share the title "Dup auth". When the open-sibling read fails, Flow must NOT accept closed
    // #3 as definitive and launch #12 while #4 is open.
    h.github.set_issue(REPO, github_issue(3, "Dup auth", &[], "2026-03-01T10:00:00Z"));
    h.github.close_issue(REPO, 3);
    h.github.set_issue(REPO, github_issue(4, "Dup auth", &[], "2026-03-02T10:00:00Z"));
    h.github.set_issue(REPO, github_issue(12, "Required symbolic failed open read", &[FLOW], "2026-03-05T00:00:00Z"));
    h.github.set_body(REPO, 12, "After #1, \"Dup auth\"\n");

    h.github.fault(
        Rule::on("flowIssues.unlabelledOpen").fail(Failure::refused("transient GraphQL error on open siblings")),
    );

    let q = flow(&h).await;
    assert_eq!(labels(&q["queue"]), Vec::<String>::new(), "none of #10, #11, #12 may enter queue: {q}");
    assert_eq!(labels(&q["blocked"]), ["widgets#10", "widgets#11", "widgets#12"], "{q}");
    assert_eq!(labels(&q["blocked"][0]["blockers"]), ["tools#7"]);
    assert_eq!(q["blocked"][0]["unresolved"], json!(["#9999999999999"]));
    assert_eq!(q["blocked"][1]["unresolved"], json!(["Setup auth"]));
    assert_eq!(q["blocked"][2]["unresolved"], json!(["Dup auth"]));

    // wf.flow.next() must refuse to launch #11 or #12 while the supplemental open-sibling read failed.
    let pick = next(&h).await;
    assert_eq!(pick["picked"], json!([]), "{pick}");
    assert!(h.fake.launched().is_empty());

    // Once the supplemental open read recovers, #10 resolves tools#7, #11 resolves open #2, and
    // #12 stays blocked as ambiguous between closed #3 and open #4.
    h.github.clear_faults_on("flowIssues.unlabelledOpen");
    let q2 = flow(&h).await;
    assert_eq!(labels(&q2["blocked"]), ["widgets#10", "widgets#11", "widgets#12"], "{q2}");
    assert_eq!(labels(&q2["blocked"][1]["blockers"]), ["widgets#2"]);
    assert!(q2["blocked"][1].get("unresolved").is_none());
    assert_eq!(q2["blocked"][2]["unresolved"], json!(["Dup auth"]));
}

#[tokio::test]
async fn board_sync_links_materializes_body_edges_idempotently_and_refreshes_graph() {
    let h = flowing(4);
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 1, &[FLOW], 2);
    issue(&h, TOOLS, 7, &[], 3);
    issue(&h, REPO, 2, &[FLOW], 4);
    issue(&h, REPO, 3, &[FLOW], 5);

    h.github.set_body(
        REPO,
        2,
        "## Goal\nSync links.\n\n## Flow\n- Parent: #10\n- Blocked by: #1, acme/tools#7\n- Track: flow-dag\n",
    );
    // Issue #3 filed via GitHub Issue Form headings (`### Parent / Epic`, `### Blocked by`).
    h.github.set_body(
        REPO,
        3,
        "### Problem or use case\nFollow-up.\n\n### Parent / Epic\n\n#10\n\n### Blocked by\n\n#2\n\n### Track\n\n_No response_\n",
    );

    let s = crate::board::start(h).await;

    // Before sync, all 5 edges are source: "body".
    let before = s.get("/api/flow").await;
    let body_before: Vec<&Value> =
        before["graph"]["edges"].as_array().unwrap().iter().filter(|e| e["source"] == "body").collect();
    assert_eq!(body_before.len(), 5, "{body_before:?}");

    // Route enforces CSRF, same-origin loopback Origin, and request body validation.
    let no_csrf = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);

    let bad_origin = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", "http://evil.example")
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_origin.status(), 403);

    let bad_json = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .body("not-json")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_json.status(), 400);

    let unknown_field = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"extra": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown_field.status(), 400);

    // Valid POST syncs all 5 body edges and returns refreshed graph with source: "github".
    let resp = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let synced: Value = resp.json().await.unwrap();
    assert_eq!(synced["ok"], true, "{synced}");
    assert_eq!(synced["total"], 5, "{synced}");
    assert_eq!(synced["synced"], 5, "{synced}");
    assert_eq!(synced["alreadyLinked"], 0, "{synced}");
    assert_eq!(synced["failed"], 0, "{synced}");
    assert_eq!(synced["errors"], json!([]), "{synced}");
    assert!(synced.get("refreshError").is_none(), "{synced}");

    // Sub-issue mutations send GraphQL-Features: sub_issues header.
    let sub_calls: Vec<Value> = s.h.github.calls().into_iter().filter(|c| c["operation"] == "addSubIssue").collect();
    assert_eq!(sub_calls.len(), 2, "{sub_calls:?}");
    for c in &sub_calls {
        assert_eq!(c["headers"]["GraphQL-Features"], "sub_issues", "{c}");
    }

    // Refreshed graph in response and fresh GET /api/flow both report every edge as source: "github".
    let refreshed_edges = synced["flow"]["graph"]["edges"].as_array().unwrap();
    assert_eq!(refreshed_edges.len(), 5, "{refreshed_edges:?}");
    assert!(refreshed_edges.iter().all(|e| e["source"] == "github"), "{refreshed_edges:?}");
    let after = s.get("/api/flow").await;
    assert!(after["graph"]["edges"].as_array().unwrap().iter().all(|e| e["source"] == "github"), "{after}");

    // Second POST (with empty body) is completely idempotent and sends zero mutations.
    let calls_before = s.h.github.calls().len();
    let again_resp = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .send()
        .await
        .unwrap();
    assert_eq!(again_resp.status(), 200);
    let again: Value = again_resp.json().await.unwrap();
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["total"], 0, "{again}");
    assert_eq!(again["synced"], 0, "{again}");
    assert_eq!(again["failed"], 0, "{again}");
    let mut_ops: Vec<String> =
        s.h.github
            .calls()
            .into_iter()
            .skip(calls_before)
            .filter(|c| matches!(c["operation"].as_str(), Some("addBlockedBy" | "addSubIssue")))
            .map(|c| c["operation"].as_str().unwrap().to_string())
            .collect();
    assert!(mut_ops.is_empty(), "idempotent repeat must send no mutations: {mut_ops:?}");
}

#[tokio::test]
async fn board_sync_links_reports_permission_errors_parent_conflicts_and_self_loops_per_link() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 10, &[], 2);
    issue(&h, REPO, 20, &[], 3);
    issue(&h, REPO, 2, &[FLOW], 4);
    issue(&h, REPO, 3, &[FLOW], 5);
    issue(&h, REPO, 4, &[FLOW], 6);

    // #2 already has native parent #10; body adds blocker #1 (should succeed) and conflicting parent #20.
    h.github.set_parent(REPO, 2, (REPO, 10));
    h.github.set_body(REPO, 2, "## Flow\n- Parent: #20\n- Blocked by: #1\n");
    // #3 has NO native parent, but TWO body parents (#10 and #20): #10 links, #20 conflicts with #10.
    h.github.set_body(REPO, 3, "## Flow\n- Parent: #10, #20\n");
    // #4 has a self-loop blocker (must error without calling addBlockedBy on itself).
    h.github.set_body(REPO, 4, "Depends on #4\n");

    let s = crate::board::start(h).await;
    let r: Value = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["total"], 5, "{r}");
    assert_eq!(r["synced"], 2, "#2->#1 blocker and #3->#10 parent succeed: {r}");
    assert_eq!(r["failed"], 3, "#2->#20 conflict, #3->#20 conflict, #4->#4 self-loop: {r}");
    let errs = r["errors"].as_array().unwrap();
    assert_eq!(errs.len(), 3, "{errs:?}");

    let c2 = errs.iter().find(|e| e["from"] == "acme/widgets#2" && e["to"] == "acme/widgets#20").unwrap();
    assert_eq!(c2["kind"], "parent");
    assert_eq!(c2["permission"], false);
    assert_eq!(c2["conflict"], true);
    assert_eq!(c2["existingParent"], "acme/widgets#10");

    let c3 = errs.iter().find(|e| e["from"] == "acme/widgets#3" && e["to"] == "acme/widgets#20").unwrap();
    assert_eq!(c3["kind"], "parent");
    assert_eq!(c3["permission"], false);
    assert_eq!(c3["conflict"], true);
    assert_eq!(c3["existingParent"], "acme/widgets#10");

    let self_err = errs.iter().find(|e| e["from"] == "acme/widgets#4" && e["to"] == "acme/widgets#4").unwrap();
    assert_eq!(self_err["kind"], "blockedBy");
    assert_eq!(self_err["permission"], false);
    assert_eq!(self_err["conflict"], false);
    assert!(self_err["message"].as_str().unwrap().contains("blocked by itself"), "{self_err}");

    // Refreshed graph shows #2->#1 and #3->#10 upgraded to native "github".
    let edges = r["flow"]["graph"]["edges"].as_array().unwrap();
    assert!(
        edges.contains(
            &json!({"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"})
        )
    );
    assert!(
        edges.contains(
            &json!({"from": "acme/widgets#3", "to": "acme/widgets#10", "kind": "parent", "source": "github"})
        )
    );
    assert!(s.h.github.issue(REPO, 4).unwrap()["blockers"].as_array().unwrap().is_empty());

    // Now test FORBIDDEN permission error on addBlockedBy while addSubIssue still works.
    issue(&s.h, REPO, 5, &[FLOW], 7);
    s.h.github.set_body(REPO, 5, "## Flow\n- Parent: #10\n- Blocked by: #1\n");
    s.h.github
        .fault(Rule::on("addBlockedBy").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));
    let perm_res: Value = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let perm_err = perm_res["errors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["from"] == "acme/widgets#5" && e["to"] == "acme/widgets#1")
        .unwrap();
    assert_eq!(perm_err["permission"], true, "{perm_err}");
    assert_eq!(perm_err["conflict"], false, "{perm_err}");
    assert_eq!(perm_err["op"], "addBlockedBy");
    assert!(
        perm_res["flow"]["graph"]["edges"].as_array().unwrap().contains(
            &json!({"from": "acme/widgets#5", "to": "acme/widgets#10", "kind": "parent", "source": "github"})
        ),
        "parent edge on #5 still synced despite blockedBy FORBIDDEN: {perm_res}"
    );

    // When GitHub is completely unreachable on initial read, endpoint returns 502.
    s.h.github.unreachable();
    let down = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(down.status(), 502);
}

#[tokio::test]
async fn board_sync_links_writes_graph_primary_parent_and_conflicts_lower_precedence_candidates() {
    let h = flowing(4);
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 20, &[], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    // Epic #10 lists #3 in its tasklist (sorts before #20), while #3 declares Parent: #20.
    // The graph picks #20 as #3's primary parent; sync must write #20 and report #10 as a conflict.
    h.github.set_body(REPO, 10, "- [ ] #3\n");
    h.github.set_body(REPO, 3, "## Flow\n- Parent: #20\n");

    let s = crate::board::start(h).await;
    let before = s.get("/api/flow").await;
    assert_eq!(node(&before, "acme/widgets#3")["parent"], "acme/widgets#20", "{before}");

    let r: Value = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["total"], 2, "{r}");
    assert_eq!(r["synced"], 1, "{r}");
    assert_eq!(r["failed"], 1, "{r}");
    assert_eq!(
        s.h.github.issue(REPO, 3).unwrap()["parentRef"],
        json!([REPO, 20]),
        "primary parent #20 must be written to GitHub: {r}"
    );
    let errs = r["errors"].as_array().unwrap();
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0]["from"], "acme/widgets#3");
    assert_eq!(errs[0]["to"], "acme/widgets#10");
    assert_eq!(errs[0]["kind"], "parent");
    assert_eq!(errs[0]["conflict"], true);
    assert_eq!(errs[0]["existingParent"], "acme/widgets#20");
    let edges = r["flow"]["graph"]["edges"].as_array().unwrap();
    assert!(
        edges.contains(
            &json!({"from": "acme/widgets#3", "to": "acme/widgets#20", "kind": "parent", "source": "github"})
        ),
        "{edges:?}"
    );

    // If the primary parent fails with a permission error, sync must NOT fall back to writing the secondary candidate.
    issue(&s.h, REPO, 30, &[], 4);
    issue(&s.h, REPO, 4, &[FLOW], 5);
    s.h.github.set_body(REPO, 10, "- [ ] #3\n- [ ] #4\n");
    s.h.github.set_body(REPO, 4, "## Flow\n- Parent: #30\n");
    s.h.github
        .fault(Rule::on("addSubIssue").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));

    let denied: Value = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s.h.github.issue(REPO, 4).unwrap()["parentRef"], Value::Null, "{denied}");
    let d_errs = denied["errors"].as_array().unwrap();
    let e30 = d_errs.iter().find(|e| e["from"] == "acme/widgets#4" && e["to"] == "acme/widgets#30").unwrap();
    assert_eq!(e30["permission"], true, "{e30}");
    let e10 = d_errs.iter().find(|e| e["from"] == "acme/widgets#4" && e["to"] == "acme/widgets#10").unwrap();
    assert_eq!(e10["conflict"], true, "{e10}");
    assert!(e10.get("existingParent").is_none(), "{e10}");

    // S6: if GitHub acquires a secondary parent candidate between the graph snapshot and readIssue,
    // sync must report that secondary candidate as alreadyLinked rather than conflicting with itself.
    struct ParentRaceGitHub {
        inner: std::sync::Arc<inspan::fake::FakeGitHub>,
        triggered: std::sync::atomic::AtomicBool,
    }
    impl inspan::github::GitHub for ParentRaceGitHub {
        fn graphql<'a>(&'a self, query: &'a str, variables: Value) -> inspan::t3::BoxFut<'a, anyhow::Result<Value>> {
            self.graphql_with_headers(query, variables, &[])
        }
        fn graphql_with_headers<'a>(
            &'a self,
            query: &'a str,
            variables: Value,
            headers: &'a [(&'a str, &'a str)],
        ) -> inspan::t3::BoxFut<'a, anyhow::Result<Value>> {
            if query.starts_with("query IssueNode(") && !self.triggered.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                self.inner.set_parent(REPO, 3, (REPO, 10));
            }
            self.inner.graphql_with_headers(query, variables, headers)
        }
    }

    let rh = flowing(4);
    issue(&rh, REPO, 10, &[], 1);
    issue(&rh, REPO, 20, &[], 2);
    issue(&rh, REPO, 3, &[FLOW], 3);
    rh.github.set_body(REPO, 10, "- [ ] #3\n");
    rh.github.set_body(REPO, 3, "## Flow\n- Parent: #20\n");
    let racy_gh = std::sync::Arc::new(ParentRaceGitHub {
        inner: rh.github.clone(),
        triggered: std::sync::atomic::AtomicBool::new(false),
    });
    let racy_app = inspan::app::App::with_host_and_tailscale(
        rh.config.clone(),
        std::sync::Arc::new(inspan::store::Store::open(rh.dir.path()).unwrap()),
        rh.fake.clone(),
        rh.clock.clone(),
        rh.remotes.clone(),
        racy_gh,
        rh.desktop.clone(),
        rh.tailscale.clone(),
    );
    let raced = racy_app.wf.sync_flow_links().await.unwrap();
    assert!(!raced.ok);
    assert_eq!(raced.total, 2);
    assert_eq!(raced.synced, 0);
    assert_eq!(raced.already_linked, 1);
    assert_eq!(raced.failed, 1);
    assert_eq!(raced.errors.len(), 1);
    assert_eq!(raced.errors[0].to, "acme/widgets#20");
    assert!(raced.errors[0].conflict);
    assert_eq!(raced.errors[0].existing_parent.as_deref(), Some("acme/widgets#10"));
    let r10 = raced.results.iter().find(|r| r.to == "acme/widgets#10").unwrap();
    assert_eq!(r10.status, "alreadyLinked");
    assert!(!r10.conflict);

    // When the graph already selected a native parent (#20) and the body mentions a conflicting parent (#10),
    // sync must never promote #10 even if native parent #20 is removed between the graph snapshot and readIssue.
    struct NativeParentRemovedRaceGitHub {
        inner: std::sync::Arc<inspan::fake::FakeGitHub>,
        triggered: std::sync::atomic::AtomicBool,
    }
    impl inspan::github::GitHub for NativeParentRemovedRaceGitHub {
        fn graphql<'a>(&'a self, query: &'a str, variables: Value) -> inspan::t3::BoxFut<'a, anyhow::Result<Value>> {
            self.graphql_with_headers(query, variables, &[])
        }
        fn graphql_with_headers<'a>(
            &'a self,
            query: &'a str,
            variables: Value,
            headers: &'a [(&'a str, &'a str)],
        ) -> inspan::t3::BoxFut<'a, anyhow::Result<Value>> {
            if query.starts_with("query IssueNode(") && !self.triggered.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                self.inner.update_issue(REPO, 3, json!({"parentRef": Value::Null}));
            }
            self.inner.graphql_with_headers(query, variables, headers)
        }
    }

    let nh = flowing(4);
    issue(&nh, REPO, 10, &[], 1);
    issue(&nh, REPO, 20, &[], 2);
    issue(&nh, REPO, 3, &[FLOW], 3);
    nh.github.set_parent(REPO, 3, (REPO, 20));
    nh.github.set_body(REPO, 3, "## Flow\n- Parent: #10\n");
    let native_gh = std::sync::Arc::new(NativeParentRemovedRaceGitHub {
        inner: nh.github.clone(),
        triggered: std::sync::atomic::AtomicBool::new(false),
    });
    let native_app = inspan::app::App::with_host_and_tailscale(
        nh.config.clone(),
        std::sync::Arc::new(inspan::store::Store::open(nh.dir.path()).unwrap()),
        nh.fake.clone(),
        nh.clock.clone(),
        nh.remotes.clone(),
        native_gh,
        nh.desktop.clone(),
        nh.tailscale.clone(),
    );
    let native_res = native_app.wf.sync_flow_links().await.unwrap();
    assert!(!native_res.ok);
    assert_eq!(native_res.synced, 0);
    assert_eq!(native_res.failed, 1);
    assert_eq!(native_res.errors[0].to, "acme/widgets#10");
    assert!(native_res.errors[0].conflict);
    assert_eq!(nh.github.issue(REPO, 3).unwrap()["parentRef"], Value::Null);
    assert!(
        !nh.github.operations().iter().any(|op| op == "addSubIssue"),
        "sync must never send addSubIssue when graph chose a native parent: {:?}",
        nh.github.operations()
    );
}

#[tokio::test]
async fn board_sync_links_enforces_remote_auth_and_csrf() {
    let cfg = Config::from_value(json!({
        "board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732"}},
        "flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 2}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.tailscale.set_host_login("alice@acme.example");
    h.github.add_repo(REPO);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.set_body(REPO, 2, "Depends on #1\n");
    let s = crate::board::start(h).await;

    // Missing Tailscale header -> 401.
    let unauth = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), 401);

    // Disallowed user -> 403.
    let denied = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "bob@acme.example")
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 403);

    // Allowed user without CSRF -> 403.
    let no_csrf = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);

    // Allowed user with CSRF -> 200 and upgrades edge to native GitHub.
    let ok = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), 200);
    let body: Value = ok.json().await.unwrap();
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["synced"], 1, "{body}");
    assert_eq!(body["flow"]["graph"]["edges"][0]["source"], "github");
}

#[tokio::test]
async fn graph_tab_sync_button_syncs_body_links_updates_edges_and_shows_errors() {
    let h = flowing(4);
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 1, &[FLOW], 2);
    issue(&h, REPO, 2, &[FLOW], 3);
    h.github.set_body(REPO, 2, "## Flow\n- Parent: #10\n- Blocked by: #1\n");

    let s = crate::board::start(h).await;
    let html = s.http.get(format!("{}/", s.base)).send().await.unwrap().text().await.unwrap();
    let st = s.get("/api/state").await;
    let before_view = s.get("/api/flow").await;

    // Run real sync on the server to get an authentic synced payload for the browser script.
    let synced_res: Value = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // Build a partial-failure payload (1 synced, 1 permission error, 1 parent conflict, 1 body edge left).
    let partial_view = {
        let mut v = before_view.clone();
        v["graph"]["edges"] = json!([
            {"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"},
            {"from": "acme/widgets#2", "to": "acme/widgets#10", "kind": "parent", "source": "body"},
        ]);
        v
    };
    let partial_res = json!({
        "ok": false,
        "total": 3,
        "synced": 1,
        "alreadyLinked": 0,
        "failed": 2,
        "results": [],
        "errors": [
            {
                "from": "acme/widgets#2",
                "to": "acme/widgets#10",
                "kind": "parent",
                "op": "addSubIssue",
                "message": "Sub-issue already has a parent",
                "permission": false,
                "conflict": true,
                "existingParent": "acme/widgets#1"
            },
            {
                "from": "acme/widgets#2",
                "to": "acme/widgets#1",
                "kind": "blockedBy",
                "op": "addBlockedBy",
                "message": "Resource not accessible by integration",
                "permission": true,
                "conflict": false
            }
        ],
        "flow": partial_view,
    });

    let r = panel(
        &html,
        &st,
        &before_view,
        &format!(
            r##"{GRAPH}
const syncedRes = {synced_res};
const partialRes = {partial_res};
let mode = "ok";
const syncReqs = [];
fetchReply = (url, opts) => {{
  if (url === "/api/flow") return reply(200, view);
  if (url === "/api/flow/sync-links") {{
    syncReqs.push({{ method: opts && opts.method, csrf: opts && opts.headers && opts.headers["X-Inspan-CSRF"] }});
    if (mode === "ok") return reply(200, syncedRes);
    if (mode === "partial") return reply(200, partialRes);
    return reply(502, {{ error: "gh down" }});
  }}
  return new Promise(() => {{}});
}};
emitState(base);
await tick();
selectTab("graph");
const before = {{
  btnHidden: q("#graph-sync").hidden,
  btnText: q("#graph-sync").textContent,
  resHidden: q("#graph-sync-res").hidden,
  edges: document.querySelectorAll(".ge").map((p) => [p.getAttribute("class"), p.getAttribute("data-source")]),
}};
// Open inspector on #2 so we verify drawer drops the "body" badge after sync.
btn("acme/widgets#2").dispatch("click");
const drawerBefore = deps();

q("#graph-sync").dispatch("click");
await tick();
const syncCall = syncReqs[0];
const afterOk = {{
  method: syncCall && syncCall.method,
  csrf: syncCall && syncCall.csrf,
  btnHidden: q("#graph-sync").hidden,
  resHidden: q("#graph-sync-res").hidden,
  resOk: q("#graph-sync-res").classList.contains("ok"),
  resMsg: q("#graph-sync-res .gsync-msg") ? q("#graph-sync-res .gsync-msg").textContent : null,
  edges: document.querySelectorAll(".ge").map((p) => [p.getAttribute("class"), p.getAttribute("data-source")]),
  drawerAfter: deps(),
}};
q("#graph-sync-close").dispatch("click");
const dismissedHidden = q("#graph-sync-res").hidden;

// Reload body-edges view and trigger partial failure response.
paintFlow(view);
mode = "partial";
q("#graph-sync").dispatch("click");
await tick();
const afterPartial = {{
  btnHidden: q("#graph-sync").hidden,
  btnText: q("#graph-sync").textContent,
  resErr: q("#graph-sync-res").classList.contains("err"),
  resMsg: q("#graph-sync-res .gsync-msg") ? q("#graph-sync-res .gsync-msg").textContent : null,
  items: document.querySelectorAll("#graph-sync-res li").map((li) => [
    li.dataset.kind, li.dataset.permission, li.dataset.conflict, li.textContent
  ]),
  edges: document.querySelectorAll(".ge").map((p) => [p.getAttribute("class"), p.getAttribute("data-source")]),
}};

// Trigger HTTP 502 error.
mode = "fail";
q("#graph-sync").dispatch("click");
await tick();
const afterFail = {{
  btnDisabled: q("#graph-sync").getAttribute("aria-disabled"),
  resErr: q("#graph-sync-res").classList.contains("err"),
  resMsg: q("#graph-sync-res .gsync-msg") ? q("#graph-sync-res .gsync-msg").textContent : null,
}};
return {{ before, drawerBefore, afterOk, dismissedHidden, afterPartial, afterFail }};
"##
        ),
    );

    assert_eq!(r["before"]["btnHidden"], false, "{r}");
    assert_eq!(r["before"]["btnText"], "Sync 2 parsed links to GitHub", "{r}");
    assert_eq!(r["before"]["resHidden"], true, "{r}");
    assert!(r["before"]["edges"].as_array().unwrap().iter().all(|e| e[1] == "body"), "edges start as body: {r}");
    assert!(
        r["drawerBefore"].as_array().unwrap().iter().any(|d| d.as_str().unwrap().contains("body")),
        "drawer shows body badge before sync: {r}"
    );

    assert_eq!(r["afterOk"]["method"], "POST", "{r}");
    assert!(r["afterOk"]["csrf"].as_str().is_some_and(|c| !c.is_empty()), "{r}");
    assert_eq!(r["afterOk"]["btnHidden"], true, "button hides once 0 body edges remain: {r}");
    assert_eq!(r["afterOk"]["resHidden"], false, "{r}");
    assert_eq!(r["afterOk"]["resOk"], true, "{r}");
    assert_eq!(r["afterOk"]["resMsg"], "Synced 2 parsed links to GitHub.", "{r}");
    assert!(
        r["afterOk"]["edges"].as_array().unwrap().iter().all(|e| e[1] == "github"),
        "edges refresh to native github: {r}"
    );
    assert!(
        r["afterOk"]["drawerAfter"].as_array().unwrap().iter().all(|d| !d.as_str().unwrap().contains("body")),
        "drawer drops body badge after sync: {r}"
    );
    assert_eq!(r["dismissedHidden"], true, "{r}");

    assert_eq!(r["afterPartial"]["btnHidden"], false, "{r}");
    assert_eq!(
        r["afterPartial"]["btnText"], "Sync 1 parsed link to GitHub",
        "singular label for 1 remaining edge: {r}"
    );
    assert_eq!(r["afterPartial"]["resErr"], true, "{r}");
    assert_eq!(r["afterPartial"]["resMsg"], "Sync finished (synced 1, 2 failed of 3).", "{r}");
    let items = r["afterPartial"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0][0], "parent");
    assert_eq!(items[0][1], "false");
    assert_eq!(items[0][2], "true");
    assert!(items[0][3].as_str().unwrap().contains("parent conflict, existing parent widgets#1"), "{items:?}");
    assert_eq!(items[1][0], "blockedBy");
    assert_eq!(items[1][1], "true");
    assert_eq!(items[1][2], "false");
    assert!(items[1][3].as_str().unwrap().contains("(permission)"), "{items:?}");

    assert_eq!(r["afterFail"]["btnDisabled"], Value::Null, "{r}");
    assert_eq!(r["afterFail"]["resErr"], true, "{r}");
    assert_eq!(r["afterFail"]["resMsg"], "Could not sync parsed links: gh down", "{r}");

    // Stale GET /api/flow started before sync must not overwrite synced edges or bring back the sync button,
    // and a refresh queued during sync must still run after sync and the stale GET settle.
    let post_sync_view = {
        let mut v = synced_res["flow"].clone();
        v["graph"]["nodes"][0]["title"] = json!("Post-sync refreshed title");
        v
    };
    let race = panel(
        &html,
        &st,
        &before_view,
        &format!(
            r##"{GRAPH}
const syncedRes = {synced_res};
const postSyncView = {post_sync_view};
let resolveStaleGet = null;
let resolvePost = null;
let getCount = 0;
fetchReply = (url) => {{
  if (url === "/api/flow") {{
    getCount += 1;
    if (getCount === 1) return reply(200, view);
    if (getCount === 2) return new Promise((resolve) => {{ resolveStaleGet = () => resolve(reply(200, view)); }});
    return reply(200, postSyncView);
  }}
  if (url === "/api/flow/sync-links") {{
    return new Promise((resolve) => {{ resolvePost = () => resolve(reply(200, syncedRes)); }});
  }}
  return new Promise(() => {{}});
}};
emitState(base);
await tick();
selectTab("graph");
// 1. Start a poll GET /api/flow that stays in flight while sync completes.
loadFlow();
q("#graph-sync").dispatch("click");
await tick();
// 2. Simulate a board state change queuing a refresh during sync.
loadFlow();
// 3. POST resolves before the stale pre-sync GET.
resolvePost();
await tick();
const afterSync = {{
  btnHidden: q("#graph-sync").hidden,
  edges: document.querySelectorAll(".ge").map((p) => p.getAttribute("data-source")),
  getCount,
}};
// 4. Resolve the pre-sync GET with stale body edges: it must be discarded, and the queued refresh must run.
resolveStaleGet();
await tick();
const afterStaleGet = {{
  btnHidden: q("#graph-sync").hidden,
  edges: document.querySelectorAll(".ge").map((p) => p.getAttribute("data-source")),
  getCount,
  nodeTitle: flow.view && flow.view.graph && flow.view.graph.nodes[0] && flow.view.graph.nodes[0].title,
}};
return {{ afterSync, afterStaleGet }};
"##
        ),
    );
    assert_eq!(race["afterSync"]["btnHidden"], true, "{race}");
    assert_eq!(race["afterSync"]["getCount"], 2, "no third GET while stale GET is still busy: {race}");
    assert!(race["afterSync"]["edges"].as_array().unwrap().iter().all(|s| s == "github"), "{race}");
    assert_eq!(race["afterStaleGet"]["btnHidden"], true, "stale poll must not bring back sync button: {race}");
    assert!(
        race["afterStaleGet"]["edges"].as_array().unwrap().iter().all(|s| s == "github"),
        "stale poll must not overwrite synced edges: {race}"
    );
    assert_eq!(race["afterStaleGet"]["getCount"], 3, "queued refresh must run after sync settles: {race}");
    assert_eq!(race["afterStaleGet"]["nodeTitle"], "Post-sync refreshed title", "{race}");
}

fn open_pr(number: u64, base: &str, head: &str, body: &str, closing: &[(&str, u64)], files: &[&str]) -> Value {
    let closing_nodes: Vec<Value> =
        closing.iter().map(|(r, n)| json!({"number": n, "repository": {"nameWithOwner": r}})).collect();
    let file_nodes: Vec<Value> = files.iter().map(|p| json!({"path": p})).collect();
    json!({
        "id": format!("PR_{number}"),
        "number": number,
        "state": "OPEN",
        "isDraft": false,
        "baseRefName": base,
        "headRefName": head,
        "headRefOid": format!("{number:040x}"),
        "isCrossRepository": false,
        "body": body,
        "closingIssuesReferences": {"nodes": closing_nodes},
        "files": {"nodes": file_nodes},
    })
}

fn run_git(dir: &std::path::Path, args: &[&str]) {
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0");
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
        "GIT_SUPER_PREFIX",
    ] {
        cmd.env_remove(var);
    }
    let out = cmd.output().expect("run git");
    assert!(out.status.success(), "git {args:?} failed in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
}

#[tokio::test]
async fn pr_stack_from_open_prs_holds_dependent_until_base_merges_and_paginates_open_prs() {
    let h = flowing_with(4, "auto");
    issue(&h, REPO, 10, &[], 1); // Epic parent of #2
    issue(&h, REPO, 1, &[FLOW], 2);
    issue(&h, REPO, 2, &[FLOW], 3);
    issue(&h, REPO, 3, &[FLOW], 4);
    h.github.set_parent(REPO, 2, (REPO, 10));

    // PR #101 closes #1 (targets main).
    h.github.set_pr(REPO, 101, open_pr(101, "main", "feat/1-base", "Closes #1", &[(REPO, 1)], &["src/a.rs"]));
    // PR #102 targets PR #101's head branch; body references sub-issue #2 AND parent epic #10 (epic pruned).
    h.github.set_pr(REPO, 102, open_pr(102, "feat/1-base", "feat/2-stack", "Refs #2\nRefs #10", &[], &["src/b.rs"]));
    // PR #103 targets PR #102's head branch; matched solely via branch `<type>/<n>-...`.
    h.github.set_pr(REPO, 103, open_pr(103, "feat/2-stack", "feat/3-branch-only", "No refs here", &[], &["src/c.rs"]));
    // PR #104 has a bogus branch issue number #999 (does not exist on GitHub -> dropped without phantom node).
    h.github.set_pr(REPO, 104, open_pr(104, "feat/1-base", "feat/999-missing", "", &[], &[]));
    // PR #105 mentions PR number #101 in `Refs #101` (not an issue -> dropped without phantom node).
    h.github.set_pr(REPO, 105, open_pr(105, "feat/1-base", "chore/followup", "Refs #101", &[], &[]));
    // Force pagination of open PRs (`flowOpenPrs`) across 2 PRs per page.
    h.github.set_pr_page(2);

    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#1"], "{f}");
    assert_eq!(labels(&f["blocked"]), ["widgets#2", "widgets#3"], "{f}");
    assert_eq!(
        f["blocked"][0]["prStack"],
        json!([{
            "repo": REPO,
            "number": 1,
            "label": "widgets#1",
            "url": "https://github.com/acme/widgets/issues/1",
            "branch": "feat/2-stack",
            "baseBranch": "feat/1-base",
            "pr": 102,
            "basePr": 101
        }]),
        "{f}"
    );
    assert_eq!(labels(&f["blocked"][0]["blockers"]), ["widgets#1"]);
    assert_eq!(
        f["blocked"][1]["prStack"],
        json!([{
            "repo": REPO,
            "number": 2,
            "label": "widgets#2",
            "url": "https://github.com/acme/widgets/issues/2",
            "branch": "feat/3-branch-only",
            "baseBranch": "feat/2-stack",
            "pr": 103,
            "basePr": 102
        }]),
        "{f}"
    );
    assert!(
        h.github.operations().iter().any(|op| op == "flowOpenPrs"),
        "expected flowOpenPrs pagination query: {:?}",
        h.github.operations()
    );

    let g = graph(&h).await;
    let edges = g["graph"]["edges"].as_array().unwrap();
    assert!(
        edges.contains(&json!({
            "from": "acme/widgets#2",
            "to": "acme/widgets#1",
            "kind": "prStack",
            "source": "git",
            "branch": "feat/2-stack",
            "baseBranch": "feat/1-base",
            "pr": 102,
            "basePr": 101
        })),
        "{edges:?}"
    );
    assert!(
        edges.contains(&json!({
            "from": "acme/widgets#3",
            "to": "acme/widgets#2",
            "kind": "prStack",
            "source": "git",
            "branch": "feat/3-branch-only",
            "baseBranch": "feat/2-stack",
            "pr": 103,
            "basePr": 102
        })),
        "{edges:?}"
    );
    let node_ids: Vec<&str> =
        g["graph"]["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap()).collect();
    assert!(
        !node_ids.contains(&"acme/widgets#999") && !node_ids.contains(&"acme/widgets#101"),
        "bogus branch/PR numbers must not produce phantom nodes: {node_ids:?}"
    );
    // Epic #10 must not receive a prStack edge from #102 because #2 is its sub-issue.
    assert!(
        edges.iter().all(|e| !(e["kind"] == "prStack" && e["from"] == "acme/widgets#10")),
        "parent epic must be pruned when sub-issue matches: {edges:?}"
    );

    // Auto-launch picks only #1 while #2 and #3 are held by prStack.
    reconcile(&h).await;
    let launched: Vec<String> = h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched, ["widgets#1: Issue 1"]);

    // Once PR #101 merges (and #1 closes), #2 unblocks and enters queue while #3 stays stacked on PR #102.
    h.github.update_pr(REPO, 101, json!({"state": "MERGED"}));
    h.github.close_issue(REPO, 1);
    let f2 = flow(&h).await;
    assert_eq!(labels(&f2["queue"]), ["widgets#2"], "{f2}");
    assert_eq!(labels(&f2["blocked"]), ["widgets#3"], "{f2}");

    // Once PR #102 merges too, #3 enters queue.
    h.github.update_pr(REPO, 102, json!({"state": "MERGED"}));
    let f3 = flow(&h).await;
    assert_eq!(labels(&f3["queue"]), ["widgets#2", "widgets#3"], "{f3}");
    assert_eq!(labels(&f3["blocked"]), Vec::<String>::new(), "{f3}");
}

#[tokio::test]
async fn local_worktree_branch_ancestry_and_dirty_edits_infer_pr_stack_and_file_conflict() {
    let td = tempfile::tempdir().unwrap();
    let repo_dir = td.path().join("repo");
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    run_git(&repo_dir, &["init", "-b", "main"]);
    std::fs::write(repo_dir.join("src/alpha.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(repo_dir.join("src/beta.rs"), "pub fn b() {}\n").unwrap();
    std::fs::write(repo_dir.join("src/shared.rs"), "pub fn s() {}\n").unwrap();
    run_git(&repo_dir, &["add", "."]);
    run_git(&repo_dir, &["commit", "-m", "init"]);

    let wt1 = td.path().join("wt-1");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/1-base", wt1.to_str().unwrap(), "main"]);
    std::fs::write(wt1.join("src/alpha.rs"), "pub fn a() { /* base */ }\n").unwrap();
    run_git(&wt1, &["commit", "-am", "base"]);

    let wt2 = td.path().join("wt-2");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/2-child", wt2.to_str().unwrap(), "feat/1-base"]);
    std::fs::write(wt2.join("src/beta.rs"), "pub fn b() { /* child */ }\n").unwrap();
    run_git(&wt2, &["commit", "-am", "child"]);

    let wt3 = td.path().join("wt-3");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/3-grandchild", wt3.to_str().unwrap(), "feat/2-child"]);
    std::fs::write(wt3.join("src/shared.rs"), "pub fn s() { /* grandchild */ }\n").unwrap();
    run_git(&wt3, &["commit", "-am", "grandchild"]);

    // Independent worktree #4 branched from main with an uncommitted edit to src/beta.rs (conflicts with #2).
    let wt4 = td.path().join("wt-4");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/4-dirty", wt4.to_str().unwrap(), "main"]);
    std::fs::write(wt4.join("src/beta.rs"), "pub fn b() { /* dirty */ }\n").unwrap();

    let cfg = Config::from_value(json!({
        "flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "ask"}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo_dir.to_str().unwrap())]);
    h.remotes.set(repo_dir.to_str().unwrap(), "git@github.com:acme/widgets.git");
    for n in 1..=4 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }

    let g = graph(&h).await;
    assert_eq!(labels(&g["queue"]), ["widgets#1", "widgets#4"], "{g}");
    assert_eq!(labels(&g["blocked"]), ["widgets#2", "widgets#3"], "{g}");

    let edges = g["graph"]["edges"].as_array().unwrap();
    let pr_stacks: Vec<&Value> = edges.iter().filter(|e| e["kind"] == "prStack").collect();
    assert_eq!(
        pr_stacks,
        vec![
            &json!({
                "from": "acme/widgets#2",
                "to": "acme/widgets#1",
                "kind": "prStack",
                "source": "git",
                "branch": "feat/2-child",
                "baseBranch": "feat/1-base"
            }),
            &json!({
                "from": "acme/widgets#3",
                "to": "acme/widgets#2",
                "kind": "prStack",
                "source": "git",
                "branch": "feat/3-grandchild",
                "baseBranch": "feat/2-child"
            }),
        ],
        "3-deep worktree stack must transitively reduce #3 -> #1: {pr_stacks:?}"
    );
    let conflicts: Vec<&Value> = edges.iter().filter(|e| e["kind"] == "fileConflict").collect();
    assert_eq!(
        conflicts,
        vec![&json!({
            "from": "acme/widgets#2",
            "to": "acme/widgets#4",
            "kind": "fileConflict",
            "source": "code",
            "files": ["src/beta.rs"]
        })],
        "stacked worktrees diff against stack base (no false #3/#1 or #3/#2 conflict), dirty #4 conflicts with #2: {conflicts:?}"
    );

    // Once feat/1-base merges into main, #2 is no longer stacked on #1 and enters queue.
    run_git(&repo_dir, &["merge", "--ff-only", "feat/1-base"]);
    let f2 = flow(&h).await;
    assert_eq!(labels(&f2["queue"]), ["widgets#1", "widgets#2", "widgets#4"], "{f2}");
    assert_eq!(labels(&f2["blocked"]), ["widgets#3"], "{f2}");
}

#[tokio::test]
async fn sequential_ticket_part_chains_emit_pr_stack_and_unblock_when_earlier_part_closes() {
    let h = flowing(4);
    issue(&h, REPO, 100, &[], 1); // Epic
    issue(&h, REPO, 101, &[FLOW], 2);
    issue(&h, REPO, 102, &[FLOW], 3);
    issue(&h, REPO, 103, &[FLOW], 4);

    // Ticket thread for part 1/3 is open; worker/pending links hold parts 2/3 and 3/3 under parentIssue #100.
    h.fake.put(inspan::fake::thread("mcp:t101", "running", T0));
    h.wf(
        "mcp:t101",
        "join",
        json!({
            "parent": BOARD,
            "label": "widgets#101",
            "role": "ticket",
            "issue": "acme/widgets#101",
            "parentIssue": "acme/widgets#100",
            "part": "1/3"
        }),
    )
    .await;
    let params = h.app.wf.config().link_params("ticket", "worker").unwrap();
    for (num, part) in [(102u64, "2/3"), (103u64, "3/3")] {
        h.app
            .store
            .pending_put(&Pending {
                parent: "mcp:overseer".into(),
                label: format!("widgets#{num}"),
                role: "worker".into(),
                params,
                at: T0.into(),
                reported: false,
                thread: None,
                link: None,
                project: None,
                identity: inspan::store::Identity {
                    issue: Some(format!("acme/widgets#{num}")),
                    parent_issue: Some("acme/widgets#100".into()),
                    part: Some(part.into()),
                },
                brief: None,
                nudged: None,
                unlinked: false,
                launch: Default::default(),
                launch_id: None,
                profile: None,
            })
            .unwrap();
    }

    let g = graph(&h).await;
    assert_eq!(labels(&g["queue"]), Vec::<String>::new(), "{g}");
    assert_eq!(labels(&g["blocked"]), ["widgets#102", "widgets#103"], "{g}");
    assert_eq!(g["blocked"][0]["prStack"][0]["part"], "1/3 -> 2/3");
    assert_eq!(g["blocked"][1]["prStack"][0]["part"], "2/3 -> 3/3");
    let pr_stacks: Vec<&Value> =
        g["graph"]["edges"].as_array().unwrap().iter().filter(|e| e["kind"] == "prStack").collect();
    assert_eq!(
        pr_stacks,
        vec![
            &json!({
                "from": "acme/widgets#102",
                "to": "acme/widgets#101",
                "kind": "prStack",
                "source": "git",
                "part": "1/3 -> 2/3"
            }),
            &json!({
                "from": "acme/widgets#103",
                "to": "acme/widgets#102",
                "kind": "prStack",
                "source": "git",
                "part": "2/3 -> 3/3"
            }),
        ],
        "{pr_stacks:?}"
    );

    // Closing #101 releases the pure part 1/3 -> 2/3 hold so #102 enters queue while #103 still waits on #102.
    h.github.close_issue(REPO, 101);
    let f2 = flow(&h).await;
    assert_eq!(labels(&f2["queue"]), ["widgets#102"], "{f2}");
    assert_eq!(labels(&f2["blocked"]), ["widgets#103"], "{f2}");
}

#[tokio::test]
async fn file_conflicts_verify_paths_against_repo_tree_and_serialize_when_enabled() {
    let td = tempfile::tempdir().unwrap();
    let repo_dir = td.path().join("widgets");
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    run_git(&repo_dir, &["init", "-b", "main"]);
    std::fs::write(repo_dir.join("src/flow.rs"), "// flow\n").unwrap();
    std::fs::write(repo_dir.join("src/board.html"), "<!-- board -->\n").unwrap();
    std::fs::write(repo_dir.join("src/other.rs"), "// other\n").unwrap();
    run_git(&repo_dir, &["add", "."]);
    run_git(&repo_dir, &["commit", "-m", "init"]);

    let setup = |serialize: bool, launch: &str, max: usize| -> H {
        let cfg = Config::from_value(json!({
            "flow": {
                "repos": [REPO, TOOLS],
                "optIn": {"label": FLOW},
                "maxTickets": max,
                "launch": launch,
                "serializeFileConflicts": serialize
            }
        }))
        .unwrap();
        let h = H::build(Vec::new(), cfg);
        h.github.add_repo(REPO);
        h.github.add_repo(TOOLS);
        h.fake.set_projects(vec![project("p-widgets", repo_dir.to_str().unwrap()), project("p-tools", "/src/tools")]);
        h.remotes.set(repo_dir.to_str().unwrap(), "git@github.com:acme/widgets.git");
        h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

        issue(&h, REPO, 1, &[FLOW, "priority: high"], 1);
        issue(&h, REPO, 2, &[FLOW, "priority: medium"], 2);
        issue(&h, REPO, 3, &[FLOW, "priority: low"], 3);
        issue(&h, REPO, 4, &[FLOW, "priority: low"], 4);
        issue(&h, REPO, 5, &[FLOW, "priority: low"], 5);
        issue(&h, TOOLS, 1, &[FLOW, "priority: low"], 6);

        // #1 declares real src/flow.rs + nonexistent src/ghost.rs in Touches.
        h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/flow.rs`, `src/ghost.rs`\n");
        // #2 mentions src/flow.rs and src/ghost.rs in prose + Touches src/board.html.
        h.github.set_body(
            REPO,
            2,
            "Update `src/flow.rs` and `src/ghost.rs`.\n\n## Flow\n- Touches: `src/board.html`\n",
        );
        // #3 has an open PR modifying src/board.html (overlaps with #2's Touches).
        h.github.set_pr(REPO, 201, open_pr(201, "main", "feat/3-ui", "Closes #3", &[(REPO, 3)], &["src/board.html"]));
        // #4 touches independent src/other.rs.
        h.github.set_body(REPO, 4, "## Flow\n- Touches: `src/other.rs`\n");
        // #5 is a sub-issue of #1 touching src/flow.rs (epic/sub-issue pair must NOT emit fileConflict).
        h.github.set_parent(REPO, 5, (REPO, 1));
        h.github.set_body(REPO, 5, "## Flow\n- Touches: `src/flow.rs`\n");
        // Cross-repo tools#1 mentions src/flow.rs (different repo -> must NOT conflict with widgets#1).
        h.github.set_body(TOOLS, 1, "## Flow\n- Touches: `src/flow.rs`\n");
        h
    };

    // 1. Default (serializeFileConflicts: false): edges appear in graph, but queue & auto-launch stay unblocked.
    let h_off = setup(false, "auto", 2);
    let g_off = graph(&h_off).await;
    let conflicts: Vec<&Value> =
        g_off["graph"]["edges"].as_array().unwrap().iter().filter(|e| e["kind"] == "fileConflict").collect();
    assert_eq!(
        conflicts,
        vec![
            &json!({
                "from": "acme/widgets#1",
                "to": "acme/widgets#2",
                "kind": "fileConflict",
                "source": "code",
                "files": ["src/flow.rs"]
            }),
            &json!({
                "from": "acme/widgets#2",
                "to": "acme/widgets#3",
                "kind": "fileConflict",
                "source": "code",
                "files": ["src/board.html"]
            }),
            &json!({
                "from": "acme/widgets#2",
                "to": "acme/widgets#5",
                "kind": "fileConflict",
                "source": "code",
                "files": ["src/flow.rs"]
            }),
        ],
        "ghost.rs dropped, parent-child #1/#5 skipped (while unrelated #2/#5 still conflicts), cross-repo tools#1 skipped: {conflicts:?}"
    );
    assert_eq!(labels(&g_off["queue"]), ["widgets#1", "widgets#2", "widgets#3", "widgets#4", "widgets#5", "tools#1"]);
    reconcile(&h_off).await;
    let launched_off: Vec<String> =
        h_off.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched_off, ["widgets#1: Issue 1", "widgets#2: Issue 2"]);

    // 2. serializeFileConflicts: true in auto mode: batch pick launches #1, skips colliding #2, launches #3 and #4.
    let h_auto = setup(true, "auto", 3);
    reconcile(&h_auto).await;
    let launched_on: Vec<String> =
        h_auto.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(
        launched_on,
        ["widgets#1: Issue 1", "widgets#3: Issue 3", "widgets#4: Issue 4"],
        "colliding #2 must be held while higher-priority #1 launches, non-conflicting #3 & #4 fill slots"
    );

    // 3. With #1 actively running, wf.flow() moves #2 into blocked with fileConflicts details until #1 hands off.
    let h_run = setup(true, "ask", 3);
    ticket(&h_run, "mcp:t1", "widgets#1").await;
    let f_run = flow(&h_run).await;
    assert_eq!(labels(&f_run["blocked"]), ["widgets#2"], "{f_run}");
    assert_eq!(
        f_run["blocked"][0]["fileConflicts"],
        json!([{
            "repo": REPO,
            "number": 1,
            "label": "widgets#1",
            "url": "https://github.com/acme/widgets/issues/1",
            "files": ["src/flow.rs"]
        }]),
        "{f_run}"
    );
    assert_eq!(labels(&f_run["queue"]), ["widgets#3", "widgets#4", "tools#1"], "{f_run}");

    // Hand off #1 -> #2 returns to queue cleanly.
    h_run.wf("mcp:t1", "send", json!({"kind": "handoff", "body": "done"})).await;
    let f_after = flow(&h_run).await;
    assert_eq!(labels(&f_after["blocked"]), Vec::<String>::new(), "{f_after}");
    assert!(labels(&f_after["queue"]).contains(&"widgets#2".to_string()), "{f_after}");

    // 4. serializeFileConflicts: true in ask mode offers #1 and #3 (skipping colliding #2),
    // and retires/refuses a stale lower-priority colliding card when serialization turns on later.
    let h_ask = setup(true, "ask", 2);
    reconcile(&h_ask).await;
    let offered: Vec<String> = flow_cards(&h_ask).iter().map(|c| c["label"].as_str().unwrap().to_string()).collect();
    assert_eq!(offered, ["widgets#1", "widgets#3"], "ask mode must not offer colliding #2 alongside #1");

    let mut h_retire = setup(false, "ask", 2);
    reconcile(&h_retire).await;
    let pre_cards = flow_cards(&h_retire);
    assert_eq!(pre_cards.iter().map(|c| c["label"].as_str().unwrap()).collect::<Vec<_>>(), ["widgets#1", "widgets#2"]);
    let card2_id = pre_cards[1]["id"].as_str().unwrap().to_string();
    h_retire.config = Config::from_value(json!({
        "flow": {
            "repos": [REPO, TOOLS],
            "optIn": {"label": FLOW},
            "maxTickets": 2,
            "launch": "ask",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    h_retire.reopen();
    let refused = h_retire.app.wf.answer(&card2_id, "launch").await.unwrap_err().to_string();
    assert!(refused.contains("conflicts with a higher-priority offered launch"), "{refused}");
    assert!(h_retire.fake.launched().is_empty());
}

#[tokio::test]
async fn graph_tab_renders_pr_stack_and_file_conflict_styles_legend_tooltips_and_inspector() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 4,
            "launch": "ask",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");

    issue(&h, REPO, 1, &[FLOW, "priority: high"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    issue(&h, REPO, 4, &[FLOW], 4);
    h.github.set_pr(REPO, 101, open_pr(101, "main", "feat/1-base", "Closes #1", &[(REPO, 1)], &["src/flow.rs"]));
    h.github.set_pr(
        REPO,
        102,
        open_pr(102, "feat/1-base", "feat/2-stack", "Closes #2", &[(REPO, 2)], &["src/board.html"]),
    );
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `src/board.html`\n");
    h.github.set_body(REPO, 4, "## Flow\n- Touches: `src/flow.rs`\n");
    ticket(&h, "mcp:t1", "widgets#1").await;

    let (html, st, view) = panel_page(h).await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {{}});
emitState(base);
await tick();
const blockedRows = Object.fromEntries(rows("flow-b").map((row) => [row.label, row.why]));
selectTab("graph");
const legend = document.querySelectorAll("#graph-key span").map((s) => s.textContent.trim());
const edgeInfo = document.querySelectorAll(".ge").map((p) => ({{
  cls: p.getAttribute("class"),
  kind: p.getAttribute("data-kind"),
  source: p.getAttribute("data-source"),
  marker: p.getAttribute("marker-end"),
  title: p.querySelector("title") ? p.querySelector("title").textContent : null,
}}));
btn("acme/widgets#2").dispatch("pointerover");
const hover2Edges = document.querySelectorAll(".ge").map((p) => [p.getAttribute("data-kind"), p.getAttribute("class")]);
const hover2Marks = marks();
btn("acme/widgets#2").dispatch("click");
const drawer2 = deps();
const note2 = dp("note-m").textContent;
btn("acme/widgets#1").dispatch("click");
const drawer1 = deps();
return {{ blockedRows, legend, edgeInfo, hover2Edges, hover2Marks, drawer2, note2, drawer1 }};
"##
        ),
    );

    assert!(
        html.contains(r#"class="k-stack""#)
            && html.contains("PR stack")
            && html.contains(r#"class="k-conflict""#)
            && html.contains("file conflict"),
        "Graph legend HTML must include PR stack and file conflict entries"
    );

    assert!(
        r["blockedRows"]["widgets#2"].as_str().unwrap().contains("stacked on #1"),
        "Up next blocked row must name PR stack hold: {r}"
    );
    assert!(
        r["blockedRows"]["widgets#4"].as_str().unwrap().contains("file conflict with #1 (src/flow.rs)"),
        "Up next blocked row must name file conflict hold: {r}"
    );

    let edges = r["edgeInfo"].as_array().unwrap();
    let stack_e = edges.iter().find(|e| e["kind"] == "prStack").expect("prStack edge");
    assert_eq!(stack_e["cls"], "ge stack src-git");
    assert_eq!(stack_e["source"], "git");
    assert_eq!(stack_e["marker"], "url(#gm-git)");
    let stack_title = stack_e["title"].as_str().unwrap();
    assert!(
        stack_title.contains("feat/2-stack")
            && stack_title.contains("feat/1-base")
            && stack_title.contains("#102")
            && stack_title.contains("#101"),
        "prStack tooltip must name branches and PRs: {stack_title}"
    );

    let conflict_e = edges
        .iter()
        .find(|e| e["kind"] == "fileConflict" && e["title"].as_str().unwrap().contains("src/board.html"))
        .expect("fileConflict edge");
    assert_eq!(conflict_e["cls"], "ge conflict src-code off");
    assert_eq!(conflict_e["source"], "code");
    assert_eq!(conflict_e["marker"], Value::Null);

    // Hovering #2 traces upstream prStack (#1 -> up), keeps incident fileConflict peer #3 undimmed,
    // highlights incident conflict edge (#2/#3 -> hot), dims unrelated #4, and hides its conflict edge.
    assert_eq!(r["hover2Marks"]["acme/widgets#2"], "hot", "{r}");
    assert_eq!(r["hover2Marks"]["acme/widgets#1"], "up", "{r}");
    assert_eq!(r["hover2Marks"]["acme/widgets#3"], "", "{r}");
    assert_eq!(r["hover2Marks"]["acme/widgets#4"], "dim", "{r}");
    let h2 = r["hover2Edges"].as_array().unwrap();
    assert!(h2.contains(&json!(["prStack", "ge stack src-git up"])), "{h2:?}");
    assert!(h2.contains(&json!(["fileConflict", "ge conflict src-code hot"])), "{h2:?}");
    assert!(h2.contains(&json!(["fileConflict", "ge conflict src-code off"])), "{h2:?}");

    // Inspector for #2 lists PR stack + branch/PR details and File conflicts + overlapping path.
    let d2: Vec<&str> = r["drawer2"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(
        d2.iter().any(|s| s.contains("PR stack") && s.contains("widgets#1") && s.contains("feat/2-stack")),
        "drawer #2 PR stack detail missing: {d2:?}"
    );
    assert!(
        d2.iter().any(|s| s.contains("File conflicts") && s.contains("widgets#3") && s.contains("src/board.html")),
        "drawer #2 File conflicts detail missing: {d2:?}"
    );
    assert!(r["note2"].as_str().unwrap().contains("stacked PR"), "{r}");

    // Inspector for #1 lists Stacked (incoming prStack from #2) and File conflicts with #4.
    let d1: Vec<&str> = r["drawer1"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(
        d1.iter().any(|s| s.contains("Stacked") && s.contains("widgets#2")),
        "drawer #1 Stacked section missing: {d1:?}"
    );
    assert!(
        d1.iter().any(|s| s.contains("File conflicts") && s.contains("widgets#4") && s.contains("src/flow.rs")),
        "drawer #1 File conflicts section missing: {d1:?}"
    );
}

#[tokio::test]
async fn squash_merged_base_worktree_and_missing_middle_branch_and_paginated_pr_files_work_correctly() {
    // S1 + S3: real git repo with worktrees to test:
    // (a) squash-merged base PR with leftover local worktree unblocks dependent (both when base issue stays open and when it closes),
    // (b) 3-branch stack with nonexistent intermediate issue #999 preserves tip -> base edge after endpoint verification.
    let td = tempfile::tempdir().unwrap();
    let repo_dir = td.path().join("repo");
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    run_git(&repo_dir, &["init", "-b", "main"]);
    std::fs::write(repo_dir.join("src/a.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(repo_dir.join("src/b.rs"), "pub fn b() {}\n").unwrap();
    std::fs::write(repo_dir.join("src/c.rs"), "pub fn c() {}\n").unwrap();
    run_git(&repo_dir, &["add", "."]);
    run_git(&repo_dir, &["commit", "-m", "init"]);

    // Stack 1 (S1): feat/1-base -> feat/2-child.
    let wt1 = td.path().join("wt-1");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/1-base", wt1.to_str().unwrap(), "main"]);
    std::fs::write(wt1.join("src/a.rs"), "pub fn a() { /* v1 */ }\n").unwrap();
    run_git(&wt1, &["commit", "-am", "base"]);
    let wt1_head = String::from_utf8(
        std::process::Command::new("git").current_dir(&wt1).args(["rev-parse", "HEAD"]).output().unwrap().stdout,
    )
    .unwrap()
    .trim()
    .to_string();

    let wt2 = td.path().join("wt-2");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/2-child", wt2.to_str().unwrap(), "feat/1-base"]);
    std::fs::write(wt2.join("src/b.rs"), "pub fn b() { /* v2 */ }\n").unwrap();
    run_git(&wt2, &["commit", "-am", "child"]);

    // Squash-merge feat/1-base onto main (creating a NEW commit SHA so git merge-base still sees feat/1-base unmerged),
    // while leaving wt-1 on disk!
    run_git(&repo_dir, &["merge", "--squash", "feat/1-base"]);
    run_git(&repo_dir, &["commit", "-m", "feat: base (#101)"]);

    // Stack 2 (S1 closed-issue local-only base): feat/10-closed -> feat/11-dep (no PR at all; #10 unlabelled & closed).
    let wt10 = td.path().join("wt-10");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/10-closed", wt10.to_str().unwrap(), "main"]);
    std::fs::write(wt10.join("src/a.rs"), "pub fn a() { /* closed local */ }\n").unwrap();
    run_git(&wt10, &["commit", "-am", "closed local"]);
    let wt11 = td.path().join("wt-11");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/11-dep", wt11.to_str().unwrap(), "feat/10-closed"]);
    std::fs::write(wt11.join("src/b.rs"), "pub fn b() { /* dep of closed */ }\n").unwrap();
    run_git(&wt11, &["commit", "-am", "dep of closed"]);

    // Stack 3 (S3): feat/20-base -> feat/999-missing -> feat/21-tip (#999 does NOT exist on GitHub).
    let wt20 = td.path().join("wt-20");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/20-base", wt20.to_str().unwrap(), "main"]);
    std::fs::write(wt20.join("src/a.rs"), "pub fn a() { /* 20 */ }\n").unwrap();
    run_git(&wt20, &["commit", "-am", "base 20"]);
    let wt999 = td.path().join("wt-999");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/999-missing", wt999.to_str().unwrap(), "feat/20-base"]);
    std::fs::write(wt999.join("src/b.rs"), "pub fn b() { /* 999 */ }\n").unwrap();
    run_git(&wt999, &["commit", "-am", "mid 999"]);
    let wt21 = td.path().join("wt-21");
    run_git(&repo_dir, &["worktree", "add", "-b", "feat/21-tip", wt21.to_str().unwrap(), "feat/999-missing"]);
    std::fs::write(wt21.join("src/c.rs"), "pub fn c() { /* 21 */ }\n").unwrap();
    run_git(&wt21, &["commit", "-am", "tip 21"]);

    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 6,
            "launch": "auto",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo_dir.to_str().unwrap())]);
    h.remotes.set(repo_dir.to_str().unwrap(), "git@github.com:acme/widgets.git");

    // #1 stays OPEN (Refs #1) even though PR #101 was squash-merged!
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    let mut pr101 = open_pr(101, "main", "feat/1-base", "Refs #1", &[], &["src/a.rs"]);
    pr101["state"] = json!("MERGED");
    pr101["headRefOid"] = json!(wt1_head);
    h.github.set_pr(REPO, 101, pr101);

    // #10 is unlabelled, has no active ticket, and is CLOSED on GitHub (learned during endpoint verification).
    issue(&h, REPO, 10, &[], 3);
    h.github.close_issue(REPO, 10);
    issue(&h, REPO, 11, &[FLOW], 4);

    // #20 (open unlabelled base) and #21 (tip); #999 does NOT exist on GitHub.
    issue(&h, REPO, 20, &[], 5);
    issue(&h, REPO, 21, &[FLOW], 6);
    // Add BOTH a merged fork PR (matching branch name + even matching SHA!) and an earlier same-repo merged PR
    // with an unrelated/absent SHA for feat/20-base: neither may clear #21 -> #20.
    let wt20_head = String::from_utf8(
        std::process::Command::new("git").current_dir(&wt20).args(["rev-parse", "HEAD"]).output().unwrap().stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    let mut fork_pr = open_pr(201, "main", "feat/20-base", "Fork PR", &[], &[]);
    fork_pr["state"] = json!("MERGED");
    fork_pr["isCrossRepository"] = json!(true);
    fork_pr["headRefOid"] = json!(wt20_head);
    h.github.set_pr(REPO, 201, fork_pr);
    let mut unrelated_pr = open_pr(200, "main", "feat/20-base", "Old unrelated PR", &[], &[]);
    unrelated_pr["state"] = json!("MERGED");
    unrelated_pr["headRefOid"] = json!("deadbeefdeadbeefdeadbeefdeadbeefdeadbeef");
    h.github.set_pr(REPO, 200, unrelated_pr);

    let f = flow(&h).await;
    assert_eq!(
        labels(&f["queue"]),
        ["widgets#2", "widgets#11"],
        "squash-merged base PR (#1) and closed local-only base (#10) must not hold #2 or #11: {f}"
    );
    assert_eq!(
        labels(&f["blocked"]),
        ["widgets#21"],
        "fork PR, unrelated merged SHA, and missing intermediate #999 must not discard valid #21 -> #20 stack edge: {f}"
    );
    assert_eq!(f["blocked"][0]["prStack"][0]["label"], "widgets#20", "{f}");

    // S2 + S4: unlabelled running ticket #30 has an EMPTY issue body, and its open PR #300 modifies 3 files
    // paginated 2 per page with the colliding file on page 2 (`src/c.rs`). Queued #31 touches `src/c.rs`.
    issue(&h, REPO, 30, &[], 7); // No FLOW label, empty body ""!
    issue(&h, REPO, 31, &[FLOW], 8);
    h.github.set_body(REPO, 31, "## Flow\n- Touches: `src/c.rs`\n");
    h.github.set_pr(
        REPO,
        300,
        open_pr(300, "main", "feat/30-big", "Closes #30", &[(REPO, 30)], &["src/a.rs", "src/b.rs", "src/c.rs"]),
    );
    h.github.set_pr_file_page(2);
    ticket(&h, "mcp:t30", "widgets#30").await;

    let f2 = flow(&h).await;
    assert!(
        h.github.operations().iter().any(|op| op == "flowPrFiles"),
        "expected flowPrFiles pagination query: {:?}",
        h.github.operations()
    );
    let b31 = f2["blocked"].as_array().unwrap().iter().find(|b| b["label"] == "widgets#31").unwrap_or_else(|| {
        panic!("widgets#31 must be held by running empty-body ticket #30's paginated PR file: {f2}")
    });
    assert_eq!(
        b31["fileConflicts"],
        json!([{
            "repo": REPO,
            "number": 30,
            "label": "widgets#30",
            "url": "https://github.com/acme/widgets/issues/30",
            "files": ["src/c.rs"]
        }])
    );

    // Auto-launch must not launch widgets#31 while #30 is running.
    reconcile(&h).await;
    let launched: Vec<String> = h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert!(
        !launched.iter().any(|t| t.starts_with("widgets#31:")),
        "auto-launch must hold widgets#31 on paginated PR file conflict with empty-body running ticket: {launched:?}"
    );
}

#[tokio::test]
async fn exact_spaced_paths_pending_worktrees_priority_displacement_optional_pr_files_and_live_recheck() {
    // 1. Exact paths with spaces/Unicode in GitHub PRs (including page 2) and dirty local worktrees + UTF-8 PR bodies.
    let td = tempfile::tempdir().unwrap();
    let repo_dir = td.path().join("repo");
    std::fs::create_dir_all(repo_dir.join("docs")).unwrap();
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    run_git(&repo_dir, &["init", "-b", "main"]);
    std::fs::write(repo_dir.join("docs/Release Notes.md"), "v1\n").unwrap();
    std::fs::write(repo_dir.join("docs/café.md"), "c1\n").unwrap();
    std::fs::write(repo_dir.join("src/alpha.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(repo_dir.join("src/beta.rs"), "pub fn b() {}\n").unwrap();
    std::fs::write(repo_dir.join("src/gamma.rs"), "pub fn g() {}\n").unwrap();
    run_git(&repo_dir, &["add", "."]);
    run_git(&repo_dir, &["commit", "-m", "init"]);

    // Pending (unjoined!) ticket #10 on a non-issue branch name with a live worktree editing `docs/Release Notes.md` and `docs/café.md`.
    let wt10 = td.path().join("wt-10");
    run_git(&repo_dir, &["worktree", "add", "-b", "wip/scratch", wt10.to_str().unwrap(), "main"]);
    std::fs::write(wt10.join("docs/Release Notes.md"), "v2 dirty\n").unwrap();
    std::fs::write(wt10.join("docs/café.md"), "c2 dirty\n").unwrap();

    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 4,
            "launch": "ask",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo_dir.to_str().unwrap())]);
    h.remotes.set(repo_dir.to_str().unwrap(), "git@github.com:acme/widgets.git");

    issue(&h, REPO, 10, &[], 1); // pending unjoined running ticket (unlabelled, empty body)
    issue(&h, REPO, 11, &[FLOW], 2);
    issue(&h, REPO, 12, &[FLOW], 3);
    // PR #111 (closes #11) has `docs/Release Notes.md` on page 2 and PR #112 has multibyte UTF-8 prose + `docs/café.md`.
    h.github.set_pr(
        REPO,
        111,
        open_pr(111, "main", "feat/11-notes", "Closes #11", &[(REPO, 11)], &["src/alpha.rs", "docs/Release Notes.md"]),
    );
    h.github.set_pr(
        REPO,
        112,
        open_pr(112, "main", "feat/12-utf8", "Résumé\nFixes nação\nRefs #12", &[], &["docs/café.md"]),
    );
    h.github.set_pr_file_page(1);

    // Put live thread for pending ticket #10 (with worktreePath, branch without issue number, never joined).
    let mut th10 = inspan::fake::thread("mcp:p10", "running", T0);
    th10["projectId"] = json!("p-widgets");
    th10["branch"] = json!("wip/scratch");
    th10["worktreePath"] = json!(wt10.to_str().unwrap());
    h.fake.put(th10);
    let params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    h.app
        .store
        .pending_put(&Pending {
            parent: BOARD.into(),
            label: "widgets#10".into(),
            role: "ticket".into(),
            params,
            at: T0.into(),
            reported: false,
            thread: Some("mcp:p10".into()),
            link: Some("https://t3/mcp:p10".into()),
            project: Some("p-widgets".into()),
            identity: inspan::store::Identity { issue: Some("acme/widgets#10".into()), parent_issue: None, part: None },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: Default::default(),
            launch_id: None,
            profile: None,
        })
        .unwrap();
    h.app.wf.board_tick().await.unwrap();

    let f = flow(&h).await;
    assert_eq!(labels(&f["blocked"]), ["widgets#11", "widgets#12"], "{f}");
    assert_eq!(f["blocked"][0]["fileConflicts"][0]["label"], "widgets#10");
    assert_eq!(f["blocked"][0]["fileConflicts"][0]["files"], json!(["docs/Release Notes.md"]));
    assert_eq!(f["blocked"][1]["fileConflicts"][0]["label"], "widgets#10");
    assert_eq!(f["blocked"][1]["fileConflicts"][0]["files"], json!(["docs/café.md"]));

    // 2. When serializeFileConflicts is false, queue planning & picking skip PR file reads/pagination entirely
    // (a failing flowPrFiles page 2 does not break queue reads or picks, while graph still requests PR files).
    let cfg_off = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 2,
            "launch": "ask",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h_off = H::build(Vec::new(), cfg_off);
    h_off.github.add_repo(REPO);
    h_off.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h_off.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h_off, REPO, 1, &[FLOW], 1);
    issue(&h_off, REPO, 2, &[FLOW], 2);
    h_off.github.set_pr(
        REPO,
        201,
        open_pr(201, "main", "feat/1-base", "Closes #1", &[(REPO, 1)], &["src/a.rs", "src/b.rs"]),
    );
    h_off.github.set_pr(
        REPO,
        202,
        open_pr(202, "feat/1-base", "feat/2-stack", "Closes #2", &[(REPO, 2)], &["src/b.rs", "src/c.rs"]),
    );
    h_off.github.set_pr_file_page(1);
    h_off.github.fault(Rule::on("flowPrFiles").fail(Failure::refused("file page 2 unavailable")));

    let f_off = flow(&h_off).await;
    assert_eq!(labels(&f_off["queue"]), ["widgets#1"], "prStack still holds #2 without PR files: {f_off}");
    assert_eq!(labels(&f_off["blocked"]), ["widgets#2"], "{f_off}");
    reconcile(&h_off).await;
    assert_eq!(flow_cards(&h_off).len(), 1);
    assert!(
        !h_off.github.operations().iter().any(|op| op == "flowPrFiles"),
        "queue planning with serializeFileConflicts: false must not call flowPrFiles: {:?}",
        h_off.github.operations()
    );
    let g_err = h_off.app.wf.flow(true).await.unwrap_err().to_string();
    assert!(g_err.contains("file page 2 unavailable"), "graph view must still paginate PR files: {g_err}");

    // 3. Higher-priority conflicting candidate displaces lower-priority offered card while keeping non-conflicting cards.
    let cfg_prio = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 2,
            "launch": "ask",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h_prio = H::build(Vec::new(), cfg_prio);
    h_prio.github.add_repo(REPO);
    h_prio.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h_prio.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h_prio, REPO, 1, &["priority: high"], 1); // not opted in yet
    issue(&h_prio, REPO, 2, &[FLOW, "priority: low"], 2);
    issue(&h_prio, REPO, 3, &[FLOW, "priority: low"], 3);
    h_prio.github.set_body(REPO, 1, "## Flow\n- Touches: `src/alpha.rs`\n");
    h_prio.github.set_body(REPO, 2, "## Flow\n- Touches: `src/alpha.rs`\n");
    h_prio.github.set_body(REPO, 3, "## Flow\n- Touches: `src/gamma.rs`\n");

    reconcile(&h_prio).await;
    let initial_cards = flow_cards(&h_prio);
    assert_eq!(
        initial_cards.iter().map(|c| c["label"].as_str().unwrap()).collect::<Vec<_>>(),
        ["widgets#2", "widgets#3"]
    );
    let card3_id = initial_cards[1]["id"].as_str().unwrap().to_string();

    // Now high-priority #1 becomes ready and conflicts with offered #2 (not #3).
    h_prio.github.update_issue(REPO, 1, json!({"labels": {"nodes": [{"name": FLOW}, {"name": "priority: high"}]}}));
    reconcile(&h_prio).await;
    let after_cards = flow_cards(&h_prio);
    let after_labels: Vec<&str> = after_cards.iter().map(|c| c["label"].as_str().unwrap()).collect();
    assert_eq!(
        after_labels,
        ["widgets#3", "widgets#1"],
        "higher-priority #1 must displace conflicting #2: {after_cards:?}"
    );
    assert_eq!(after_cards[0]["id"], card3_id, "non-conflicting #3 card must be preserved without churn");

    // Even with only 1 free slot held by low-priority #2, higher-priority conflicting #1 displaces #2,
    // whereas a non-conflicting higher-priority #4 does not churn an existing card.
    let cfg_one = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 1,
            "launch": "ask",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h_one = H::build(Vec::new(), cfg_one);
    h_one.github.add_repo(REPO);
    h_one.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h_one.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h_one, REPO, 1, &["priority: high"], 1);
    issue(&h_one, REPO, 2, &[FLOW, "priority: low"], 2);
    issue(&h_one, REPO, 4, &["priority: high"], 3);
    h_one.github.set_body(REPO, 1, "## Flow\n- Touches: `src/alpha.rs`\n");
    h_one.github.set_body(REPO, 2, "## Flow\n- Touches: `src/alpha.rs`\n");
    h_one.github.set_body(REPO, 4, "## Flow\n- Touches: `src/gamma.rs`\n");
    reconcile(&h_one).await;
    let c2_id = flow_cards(&h_one)[0]["id"].as_str().unwrap().to_string();
    // Non-conflicting #4 becomes ready while #2 holds the sole slot -> #2 stays untouched.
    h_one.github.update_issue(REPO, 4, json!({"labels": {"nodes": [{"name": FLOW}, {"name": "priority: high"}]}}));
    reconcile(&h_one).await;
    assert_eq!(flow_cards(&h_one).len(), 1);
    assert_eq!(flow_cards(&h_one)[0]["id"], c2_id, "non-conflicting higher-priority #4 must not churn #2");
    // Conflicting #1 becomes ready -> displaces #2 even when free == 1.
    h_one.github.update_issue(REPO, 1, json!({"labels": {"nodes": [{"name": FLOW}, {"name": "priority: high"}]}}));
    reconcile(&h_one).await;
    let displaced = flow_cards(&h_one);
    assert_eq!(displaced.len(), 1);
    assert_eq!(displaced[0]["label"], "widgets#1", "conflicting higher-priority #1 must displace #2: {displaced:?}");

    // 4. Auto-launch revalidates live worktree edits before launching a subsequent pick.
    let td2 = tempfile::tempdir().unwrap();
    let repo2 = td2.path().join("repo");
    std::fs::create_dir_all(repo2.join("src")).unwrap();
    run_git(&repo2, &["init", "-b", "main"]);
    std::fs::write(repo2.join("src/alpha.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(repo2.join("src/beta.rs"), "pub fn b() {}\n").unwrap();
    run_git(&repo2, &["add", "."]);
    run_git(&repo2, &["commit", "-m", "init"]);

    let wt_run = td2.path().join("wt-run");
    run_git(&repo2, &["worktree", "add", "-b", "feat/1-running", wt_run.to_str().unwrap(), "main"]);

    struct DirtyWorktreeOnLaunchT3 {
        inner: std::sync::Arc<inspan::fake::FakeT3>,
        file_to_dirty: std::path::PathBuf,
        dirtied: std::sync::atomic::AtomicBool,
    }
    impl inspan::t3::T3Client for DirtyWorktreeOnLaunchT3 {
        fn call<'a>(
            &'a self,
            tool: &'a str,
            args: Value,
        ) -> inspan::t3::BoxFut<'a, Result<Value, inspan::t3::T3Error>> {
            if tool == "t3_thread_launch" && !self.dirtied.swap(true, std::sync::atomic::Ordering::SeqCst) {
                std::fs::write(&self.file_to_dirty, "pub fn b() { /* edited mid-pick */ }\n").unwrap();
            }
            self.inner.call(tool, args)
        }

        fn list_tools(&self) -> inspan::t3::BoxFut<'_, Result<Vec<Value>, inspan::t3::T3Error>> {
            self.inner.list_tools()
        }
    }

    let cfg_live = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 3,
            "launch": "auto",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let hl = H::build(Vec::new(), cfg_live);
    hl.github.add_repo(REPO);
    hl.fake.set_projects(vec![project("p-widgets", repo2.to_str().unwrap())]);
    hl.remotes.set(repo2.to_str().unwrap(), "git@github.com:acme/widgets.git");
    issue(&hl, REPO, 1, &[], 1); // running ticket with clean worktree initially
    issue(&hl, REPO, 2, &[FLOW, "priority: high"], 2);
    issue(&hl, REPO, 3, &[FLOW, "priority: medium"], 3);
    hl.github.set_body(REPO, 2, "## Flow\n- Touches: `src/alpha.rs`\n");
    hl.github.set_body(REPO, 3, "## Flow\n- Touches: `src/beta.rs`\n");
    ticket(&hl, "mcp:t1", "widgets#1").await;

    let live_t3 = std::sync::Arc::new(DirtyWorktreeOnLaunchT3 {
        inner: hl.fake.clone(),
        file_to_dirty: wt_run.join("src/beta.rs"),
        dirtied: std::sync::atomic::AtomicBool::new(false),
    });
    let live_app = inspan::app::App::with_host_and_tailscale(
        hl.config.clone(),
        std::sync::Arc::new(inspan::store::Store::open(hl.dir.path()).unwrap()),
        live_t3,
        hl.clock.clone(),
        hl.remotes.clone(),
        hl.github.clone(),
        hl.desktop.clone(),
        hl.tailscale.clone(),
    );
    live_app.wf.set_skills_home(inspan::drift::Home::under(&hl.dir.path().join("home")));
    live_app.wf.set_slot_folders(inspan::slots::Folders::under(&hl.dir.path().join("home"), None));
    live_app.wf.set_config_path(hl.dir.path().join("inspan-config.json"));
    live_app.wf.reconcile().await.unwrap();

    let launched_live: Vec<String> =
        hl.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(
        launched_live,
        ["widgets#2: Issue 2"],
        "live worktree edit by running #1 on src/beta.rs must block auto-launch of #3 while #2 still launches: {launched_live:?}"
    );
}

#[tokio::test]
async fn a_flow_read_gives_a_url_titled_ticket_its_issue_title_with_no_extra_read() {
    let h = flowing(3);
    issue(&h, REPO, 1, &[FLOW], 1);
    h.fake.put(inspan::fake::thread("mcp:t1", "running", T0));
    h.fake.update("mcp:t1", json!({"title": "widgets#1: https://github.com/acme/widgets/issues/1"}));
    h.wf("mcp:t1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}))
        .await;
    h.tick(0).await;
    assert_eq!(h.app.wf.tree().unwrap()[0]["humanTitle"], Value::Null);

    flow(&h).await;

    assert_eq!(h.app.wf.tree().unwrap()[0]["humanTitle"], "Issue 1");
    h.app.wf.board_tick().await.unwrap();
    assert!(!h.github.operations().iter().any(|o| o == "issueNode"), "{:?}", h.github.operations());
}

#[tokio::test]
async fn code_dep_cargo_workspace_and_rust_modules_and_symbols_are_strictly_advisory() {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("repo");
    for d in ["crates/core/src", "crates/app/src", "crates/unrelated/src"] {
        std::fs::create_dir_all(repo.join(d)).unwrap();
    }
    run_git(&repo, &["init", "-b", "main"]);
    std::fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n[workspace.dependencies]\nacme-core = { path = \"crates/core\" }\n",
    )
    .unwrap();
    std::fs::write(repo.join("crates/core/Cargo.toml"), "[package]\nname = \"acme-core\"\nversion = \"0.1.0\"\n")
        .unwrap();
    std::fs::write(
        repo.join("crates/core/src/lib.rs"),
        "pub mod storage;\npub mod cache;\npub mod cycle_a;\npub mod cycle_b;\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("crates/core/src/storage.rs"),
        "pub struct AuditLedger { pub count: u64 }\npub fn write_audit() {}\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("crates/core/src/cache.rs"),
        "use crate::storage::AuditLedger;\npub fn warm_cache(_l: &AuditLedger) {}\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("crates/core/src/cycle_a.rs"),
        "use crate::cycle_b::ping_beta;\npub fn ping_alpha() { ping_beta(); }\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("crates/core/src/cycle_b.rs"),
        "use crate::cycle_a::ping_alpha;\npub fn ping_beta() { ping_alpha(); }\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("crates/app/Cargo.toml"),
        "[package]\nname = \"acme-app\"\nversion = \"0.1.0\"\n[dependencies]\nacme-core.workspace = true\n",
    )
    .unwrap();
    std::fs::write(repo.join("crates/app/src/main.rs"), "fn main() { acme_core::storage::write_audit(); }\n").unwrap();
    std::fs::write(
        repo.join("crates/unrelated/Cargo.toml"),
        "[package]\nname = \"acme-unrelated\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(repo.join("crates/unrelated/src/lib.rs"), "pub fn standalone_util() {}\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init workspace"]);

    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 4,
            "launch": "auto",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo.to_str().unwrap())]);
    h.remotes.set(repo.to_str().unwrap(), "git@github.com:acme/widgets.git");

    // #1 runs on storage.rs; #2..#7 are open candidates; #8 is parent epic of #1.
    issue(&h, REPO, 1, &[FLOW, "priority: high"], 1);
    issue(&h, REPO, 2, &[FLOW, "priority: high"], 2);
    issue(&h, REPO, 3, &[FLOW, "priority: medium"], 3);
    issue(&h, REPO, 4, &[FLOW, "priority: medium"], 4);
    issue(&h, REPO, 5, &[FLOW, "priority: low"], 5);
    issue(&h, REPO, 6, &[FLOW, "priority: low"], 6);
    issue(&h, REPO, 7, &[FLOW, "priority: low"], 7);
    issue(&h, REPO, 8, &[], 8);

    h.github.set_body(REPO, 1, "## Flow\n- Touches: `crates/core/src/storage.rs`\n");
    h.github.set_body(REPO, 2, "## Flow\n- Touches: `crates/core/src/cache.rs`\n");
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `crates/app/src/main.rs`\n");
    h.github.set_body(REPO, 4, "Extend `AuditLedger` serialization in follow-up work.\n");
    h.github.set_body(REPO, 5, "## Flow\n- Touches: `crates/core/src/cycle_a.rs`\n");
    h.github.set_body(REPO, 6, "## Flow\n- Touches: `crates/core/src/cycle_b.rs`\n");
    h.github.set_body(REPO, 7, "## Flow\n- Touches: `crates/unrelated/src/lib.rs`\n");
    h.github.set_body(REPO, 8, "## Flow\n- Touches: `crates/app/src/main.rs`\n");
    h.github.set_parent(REPO, 1, (REPO, 8));
    ticket(&h, "mcp:t1", "widgets#1").await;

    // Queue-only read skips graph and keeps all codeDep-linked issues ready even with #1 running & serializeFileConflicts=true.
    let q_only = flow(&h).await;
    assert!(q_only.get("graph").is_none(), "queue-only read must omit graph: {q_only}");
    assert_eq!(labels(&q_only["blocked"]), Vec::<String>::new(), "codeDep must never block issues: {q_only}");
    assert_eq!(
        labels(&q_only["queue"]),
        ["widgets#2", "widgets#3", "widgets#4", "widgets#5", "widgets#6", "widgets#7"],
        "all non-running opted-in issues remain ready: {q_only}"
    );

    // Graph read emits advisory codeDep edges with module/symbol details and zero cycle warnings.
    let g = result(&h.exec("async () => wf.flow({ graph: true })").await);
    assert_eq!(labels(&g["blocked"]), Vec::<String>::new(), "codeDep must not enter blocked: {g}");
    assert_eq!(labels(&g["queue"]), ["widgets#2", "widgets#3", "widgets#4", "widgets#5", "widgets#6", "widgets#7"]);
    let warnings = g["graph"]["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().all(|w| w["kind"] != "cycle"),
        "mutual codeDep edges must never raise a cycle warning: {warnings:?}"
    );

    let code_deps: Vec<&Value> =
        g["graph"]["edges"].as_array().unwrap().iter().filter(|e| e["kind"] == "codeDep").collect();
    let find_cd = |from: u64, to: u64| {
        let f = format!("{REPO}#{from}");
        let t = format!("{REPO}#{to}");
        code_deps.iter().copied().find(|e| e["from"] == f && e["to"] == t)
    };

    let e21 = find_cd(2, 1).expect("#2 -> #1 via Rust use crate::storage");
    assert_eq!(e21["source"], "code");
    assert!(
        e21["modules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "crates/core/src/cache.rs -> crates/core/src/storage.rs"),
        "{e21}"
    );
    assert!(e21["symbols"].as_array().unwrap().iter().any(|s| s == "crates/core/src/storage.rs::AuditLedger"), "{e21}");

    let e31 = find_cd(3, 1).expect("#3 -> #1 via Cargo workspace crate dep");
    assert_eq!(e31["source"], "code");
    let e31_mods = e31["modules"].as_array().unwrap();
    assert!(e31_mods.iter().any(|m| m == "crate acme-app -> acme-core"), "{e31}");
    assert!(e31_mods.iter().any(|m| m == "crates/app/src/main.rs -> crates/core/src/storage.rs"), "{e31}");

    let e41 = find_cd(4, 1).expect("#4 -> #1 via body symbol reference");
    assert_eq!(e41["source"], "code");
    assert!(e41.get("modules").is_none(), "{e41}");
    assert_eq!(e41["symbols"], json!(["crates/core/src/storage.rs::AuditLedger"]));

    // Mutual module imports emit both directed advisory codeDep edges without cycle warnings.
    assert!(find_cd(5, 6).is_some(), "expected #5 -> #6 codeDep: {code_deps:?}");
    assert!(find_cd(6, 5).is_some(), "expected #6 -> #5 codeDep: {code_deps:?}");

    // Unrelated #7 must have zero incident codeDep edges.
    assert!(
        code_deps.iter().all(|e| e["from"] != format!("{REPO}#7") && e["to"] != format!("{REPO}#7")),
        "unrelated #7 must not get any codeDep edge: {code_deps:?}"
    );

    // Parent epic #8 must not get a codeDep edge to its sub-issue #1.
    assert!(find_cd(8, 1).is_none(), "parent epic #8 must not emit codeDep to child #1: {code_deps:?}");

    // codeDep must not pull independent issues out of their Independent lane.
    let node_of = |num: u64| {
        let id = format!("{REPO}#{num}");
        g["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap()
    };
    assert_eq!(node_of(2)["trackBy"], "independent");
    assert_eq!(node_of(3)["trackBy"], "independent");
    assert_eq!(node_of(4)["trackBy"], "independent");
    assert_eq!(node_of(7)["trackBy"], "independent");

    // Auto-launch must NOT hold #2, #3, #4 behind running #1 even with serializeFileConflicts=true.
    reconcile(&h).await;
    let launched: Vec<String> = h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(
        launched,
        ["widgets#2: Issue 2", "widgets#3: Issue 3", "widgets#4: Issue 4"],
        "advisory codeDep must never hold auto-launches: {launched:?}"
    );

    // Catalog exposes codeDep, modules and symbols in wf.flow signature.
    let sig = result(&h.app.search(r#"async () => catalog.find((t) => t.name === "wf.flow").signature"#).await);
    let sig_s = sig.as_str().unwrap();
    assert!(
        sig_s.contains("\"codeDep\"") && sig_s.contains("modules?: string[]") && sig_s.contains("symbols?: string[]"),
        "wf.flow catalog signature missing codeDep fields: {sig_s}"
    );
}

#[tokio::test]
async fn code_dep_js_ts_workspaces_and_python_imports() {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("repo");
    for d in ["packages/shared/src", "packages/web/src", "packages/standalone/src", "src/acmelib"] {
        std::fs::create_dir_all(repo.join(d)).unwrap();
    }
    run_git(&repo, &["init", "-b", "main"]);
    std::fs::write(repo.join("package.json"), r#"{"private": true, "workspaces": ["packages/*"]}"#).unwrap();
    std::fs::write(repo.join("packages/shared/package.json"), r#"{"name": "@acme/shared", "main": "src/index.ts"}"#)
        .unwrap();
    std::fs::write(
        repo.join("packages/shared/src/index.ts"),
        "export { verifySession } from './auth.js';\nexport { formatMoney } from './money.js';\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("packages/shared/src/auth.ts"),
        "export function verifySession(tok: string): boolean { return tok.length > 0; }\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("packages/shared/src/money.ts"),
        "export function formatMoney(n: number): string { return String(n); }\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("packages/web/package.json"),
        r#"{"name": "@acme/web", "dependencies": {"@acme/shared": "workspace:*"}}"#,
    )
    .unwrap();
    std::fs::write(
        repo.join("packages/web/src/page.tsx"),
        "import { verifySession } from '@acme/shared';\nexport function LoginPage() { return verifySession('x'); }\n",
    )
    .unwrap();
    std::fs::write(repo.join("packages/standalone/package.json"), r#"{"name": "@acme/standalone"}"#).unwrap();
    std::fs::write(repo.join("packages/standalone/src/index.ts"), "export const STANDALONE_FLAG = true;\n").unwrap();
    std::fs::write(repo.join("pyproject.toml"), "[project]\nname = \"acmelib\"\n").unwrap();
    std::fs::write(repo.join("src/acmelib/__init__.py"), "from .models import InvoiceLedger\n").unwrap();
    std::fs::write(repo.join("src/acmelib/models.py"), "class InvoiceLedger:\n    pass\n").unwrap();
    std::fs::write(repo.join("src/acmelib/views.py"), "from . import InvoiceLedger\n").unwrap();
    std::fs::write(repo.join("src/acmelib/unrelated.py"), "def isolated_job():\n    return 1\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init polyglot repo"]);

    let h = H::build(Vec::new(), Config::default());
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo.to_str().unwrap())]);
    h.remotes.set(repo.to_str().unwrap(), "git@github.com:acme/widgets.git");

    for n in 1u64..=6 {
        issue(&h, REPO, n, &[], n as u32);
    }
    h.github.set_body(REPO, 1, "## Flow\n- Touches: `packages/shared/src/auth.ts`\n");
    h.github.set_body(REPO, 2, "## Flow\n- Touches: `packages/web/src/page.tsx`\n");
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `packages/standalone/src/index.ts`\n");
    h.github.set_body(REPO, 4, "## Flow\n- Touches: `src/acmelib/models.py`\n");
    h.github.set_body(REPO, 5, "## Flow\n- Touches: `src/acmelib/views.py`\n");
    h.github.set_body(REPO, 6, "## Flow\n- Touches: `src/acmelib/unrelated.py`\n");

    let g = result(&h.exec("async () => wf.flow({ graph: true })").await);
    let code_deps: Vec<&Value> =
        g["graph"]["edges"].as_array().unwrap().iter().filter(|e| e["kind"] == "codeDep").collect();
    let find_cd = |from: u64, to: u64| {
        let f = format!("{REPO}#{from}");
        let t = format!("{REPO}#{to}");
        code_deps.iter().copied().find(|e| e["from"] == f && e["to"] == t)
    };

    let e21 = find_cd(2, 1).expect("JS/TS workspace + barrel edge #2 -> #1");
    let e21_mods = e21["modules"].as_array().unwrap();
    assert!(e21_mods.iter().any(|m| m == "workspace @acme/web -> @acme/shared"), "{e21}");
    assert!(e21_mods.iter().any(|m| m == "packages/web/src/page.tsx -> packages/shared/src/auth.ts"), "{e21}");
    assert!(
        e21["symbols"].as_array().unwrap().iter().any(|s| s == "packages/shared/src/auth.ts::verifySession"),
        "{e21}"
    );

    let e54 = find_cd(5, 4).expect("Python __init__ re-export edge #5 -> #4");
    assert!(
        e54["modules"].as_array().unwrap().iter().any(|m| m == "src/acmelib/views.py -> src/acmelib/models.py"),
        "{e54}"
    );
    assert!(e54["symbols"].as_array().unwrap().iter().any(|s| s == "src/acmelib/models.py::InvoiceLedger"), "{e54}");

    assert!(
        code_deps.iter().all(|e| {
            let f = e["from"].as_str().unwrap();
            let t = e["to"].as_str().unwrap();
            f != format!("{REPO}#3") && t != format!("{REPO}#3") && f != format!("{REPO}#6") && t != format!("{REPO}#6")
        }),
        "unrelated JS/Python issues must have no codeDep edges: {code_deps:?}"
    );
}

#[tokio::test]
async fn code_dep_survives_python_utf8_escapes_and_repeated_workspace_globs() {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("repo");
    for d in ["src/pkg", "packages/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r/s/t/lib", "packages/app/src"] {
        std::fs::create_dir_all(repo.join(d)).unwrap();
    }
    run_git(&repo, &["init", "-b", "main"]);
    let pathological = format!("packages/{}/missing", vec!["**"; 20].join("/"));
    std::fs::write(
        repo.join("package.json"),
        format!(r#"{{"private": true, "workspaces": ["{pathological}", "packages/**/lib", "packages/app"]}}"#),
    )
    .unwrap();
    std::fs::write(
        repo.join("packages/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r/s/t/lib/package.json"),
        r#"{"name": "@acme/deep-lib", "main": "index.js"}"#,
    )
    .unwrap();
    std::fs::write(
        repo.join("packages/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r/s/t/lib/index.js"),
        "export const DEEP_TOKEN = 1;\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("packages/app/package.json"),
        r#"{"name": "@acme/app", "dependencies": {"@acme/deep-lib": "workspace:*"}}"#,
    )
    .unwrap();
    std::fs::write(repo.join("packages/app/src/index.js"), "import { DEEP_TOKEN } from '@acme/deep-lib';\n").unwrap();
    std::fs::write(repo.join("pyproject.toml"), "[project]\nname = \"pkg\"\n").unwrap();
    std::fs::write(repo.join("src/pkg/__init__.py"), "").unwrap();
    std::fs::write(repo.join("src/pkg/core.py"), "class SafeLedger:\n    pass\n").unwrap();
    std::fs::write(repo.join("src/pkg/escapes.py"), "SINGLE = r\"\\é\"\nTRIPLE = r\"\"\"\\é\"\"\"\n").unwrap();
    std::fs::write(repo.join("src/pkg/consumer.py"), "from pkg.core import SafeLedger\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 4,
            "launch": "ask"
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo.to_str().unwrap())]);
    h.remotes.set(repo.to_str().unwrap(), "git@github.com:acme/widgets.git");

    for n in 1u64..=5 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/pkg/escapes.py`\n");
    h.github.set_body(REPO, 2, "## Flow\n- Touches: `src/pkg/core.py`\n");
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `src/pkg/consumer.py`\n");
    h.github.set_body(REPO, 4, "## Flow\n- Touches: `packages/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r/s/t/lib/index.js`\n");
    h.github.set_body(REPO, 5, "## Flow\n- Touches: `packages/app/src/index.js`\n");

    let g = result(&h.exec("async () => wf.flow({ graph: true })").await);
    let code_deps: Vec<&Value> =
        g["graph"]["edges"].as_array().unwrap().iter().filter(|e| e["kind"] == "codeDep").collect();
    let find_cd = |from: u64, to: u64| {
        let f = format!("{REPO}#{from}");
        let t = format!("{REPO}#{to}");
        code_deps.iter().copied().find(|e| e["from"] == f && e["to"] == t)
    };

    let py_edge = find_cd(3, 2).expect("separate Python import edge #3 -> #2 must survive escapes.py");
    assert!(
        py_edge["modules"].as_array().unwrap().iter().any(|m| m == "src/pkg/consumer.py -> src/pkg/core.py"),
        "{py_edge}"
    );
    let js_edge = find_cd(5, 4).expect("JS workspace edge #5 -> #4 must resolve with bounded glob matching");
    assert!(
        js_edge["modules"].as_array().unwrap().iter().any(|m| m == "workspace @acme/app -> @acme/deep-lib"),
        "{js_edge}"
    );
}

#[tokio::test]
async fn graph_tab_renders_code_dep_dashed_edge_legend_tooltip_hover_and_inspector() {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    std::fs::write(repo.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub mod storage;\npub mod service;\npub mod auth;\npub mod api;\n")
        .unwrap();
    std::fs::write(repo.join("src/storage.rs"), "pub struct LedgerStore;\n").unwrap();
    std::fs::write(repo.join("src/service.rs"), "use crate::storage::LedgerStore;\n").unwrap();
    std::fs::write(repo.join("src/auth.rs"), "use crate::api::ApiRoute;\npub struct SessionToken;\n").unwrap();
    std::fs::write(repo.join("src/api.rs"), "use crate::auth::SessionToken;\npub struct ApiRoute;\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 4,
            "launch": "ask"
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo.to_str().unwrap())]);
    h.remotes.set(repo.to_str().unwrap(), "git@github.com:acme/widgets.git");

    for n in 1u64..=4 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/storage.rs`\n");
    h.github.set_body(REPO, 2, "## Flow\n- Touches: `src/service.rs`\n");
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `src/auth.rs`\n");
    h.github.set_body(REPO, 4, "## Flow\n- Touches: `src/api.rs`\n");

    let (html, st, view) = panel_page(h).await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {{}});
emitState(base);
await tick();
selectTab("graph");
const legend = document.querySelectorAll("#graph-key span").map((s) => s.textContent.trim());
const edgeInfo = document.querySelectorAll(".ge").map((p) => ({{
  cls: p.getAttribute("class"),
  kind: p.getAttribute("data-kind"),
  source: p.getAttribute("data-source"),
  marker: p.getAttribute("marker-end"),
  d: p.getAttribute("d"),
  title: p.querySelector("title") ? p.querySelector("title").textContent : null,
}}));
btn("acme/widgets#2").dispatch("pointerover");
const hover2Edges = document.querySelectorAll(".ge").map((p) => [
  p.getAttribute("data-kind"),
  p.getAttribute("class"),
  p.getAttribute("marker-end"),
]);
const hover2Marks = marks();
btn("acme/widgets#2").dispatch("click");
const drawer2 = deps();
btn("acme/widgets#1").dispatch("click");
const drawer1 = deps();
return {{ legend, edgeInfo, hover2Edges, hover2Marks, drawer2, drawer1 }};
"##
        ),
    );

    assert!(
        html.contains(r#"class="k-codedep""#)
            && html.contains("code dep")
            && html.contains(".ge.codedep")
            && html.contains(".gmk.code"),
        "Graph legend and styles HTML must include codeDep entry"
    );

    let edges = r["edgeInfo"].as_array().unwrap();
    let cd = edges
        .iter()
        .find(|e| e["kind"] == "codeDep" && e["title"].as_str().unwrap().contains("src/service.rs -> src/storage.rs"))
        .expect("service -> storage codeDep edge");
    assert_eq!(cd["cls"], "ge codedep src-code off");
    assert_eq!(cd["source"], "code");
    assert_eq!(cd["marker"], "url(#gm-code)");
    assert!(cd["title"].as_str().unwrap().starts_with("Code dependency hint (code):"), "{cd}");

    // Reciprocal codeDep edges (#3 <-> #4) in the same column must use distinct bend X coordinates so curves don't overlap.
    let e34 = edges
        .iter()
        .find(|e| e["kind"] == "codeDep" && e["title"].as_str().unwrap().contains("src/auth.rs -> src/api.rs"))
        .expect("auth -> api codeDep edge");
    let e43 = edges
        .iter()
        .find(|e| e["kind"] == "codeDep" && e["title"].as_str().unwrap().contains("src/api.rs -> src/auth.rs"))
        .expect("api -> auth codeDep edge");
    let bend_x = |d: &str| d.split('C').nth(1).unwrap().split_whitespace().next().unwrap().to_string();
    assert_ne!(
        bend_x(e34["d"].as_str().unwrap()),
        bend_x(e43["d"].as_str().unwrap()),
        "reciprocal same-column codeDep curves must have distinct bends: {e34} vs {e43}"
    );

    // Hovering #2 highlights incident #2->#1 codeDep as hot (keeping code marker) and keeps #1 undimmed (not red "up"),
    // while dimming unrelated #3, #4 and hiding their #4->#3 codeDep edge.
    assert_eq!(r["hover2Marks"]["acme/widgets#2"], "hot", "{r}");
    assert_eq!(r["hover2Marks"]["acme/widgets#1"], "", "{r}");
    assert_eq!(r["hover2Marks"]["acme/widgets#3"], "dim", "{r}");
    assert_eq!(r["hover2Marks"]["acme/widgets#4"], "dim", "{r}");
    let h2 = r["hover2Edges"].as_array().unwrap();
    assert!(h2.contains(&json!(["codeDep", "ge codedep src-code hot", "url(#gm-code)"])), "{h2:?}");
    assert!(h2.contains(&json!(["codeDep", "ge codedep src-code off", "url(#gm-code)"])), "{h2:?}");

    // Inspector shows outgoing Code deps on #2 and incoming Code used by on #1 with module details.
    let d2: Vec<&str> = r["drawer2"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(
        d2.iter().any(|s| s.contains("Code deps")
            && s.contains("widgets#1")
            && s.contains("src/service.rs -> src/storage.rs")),
        "drawer #2 Code deps detail missing: {d2:?}"
    );
    let d1: Vec<&str> = r["drawer1"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(
        d1.iter().any(|s| s.contains("Code used by")
            && s.contains("widgets#2")
            && s.contains("src/service.rs -> src/storage.rs")),
        "drawer #1 Code used by detail missing: {d1:?}"
    );
}

#[tokio::test]
async fn board_flow_edge_edits_confirm_dismiss_restore_add_remove_and_persist() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("widgets");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    std::fs::write(repo.join("Cargo.toml"), "[package]\nname = \"widgets\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
        .unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub mod core;\npub mod api;\npub mod shared;\n").unwrap();
    std::fs::write(repo.join("src/core.rs"), "pub struct Core;\n").unwrap();
    std::fs::write(repo.join("src/api.rs"), "use crate::core::Core;\n").unwrap();
    std::fs::write(repo.join("src/shared.rs"), "pub fn shared() {}\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 4,
            "launch": "ask",
            "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    let store_dir = h.app.store.path().parent().unwrap().to_path_buf();
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo.to_str().unwrap())]);
    h.remotes.set(repo.to_str().unwrap(), "git@github.com:acme/widgets.git");

    // #10 epic, #11 second epic, #1 core, #2 api (body blockedBy #1, body parent #10, codeDep #1),
    // #3 touches shared.rs, #4 touches shared.rs (fileConflict with #3).
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 11, &[], 2);
    issue(&h, REPO, 1, &[FLOW], 3);
    issue(&h, REPO, 2, &[FLOW], 4);
    issue(&h, REPO, 3, &[FLOW], 5);
    issue(&h, REPO, 4, &[FLOW], 6);
    h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/core.rs`\n");
    h.github.set_body(REPO, 2, "## Flow\n- Parent: #10\n- Blocked by: #1\n- Touches: `src/api.rs`\n");
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `src/shared.rs`\n");
    h.github.set_body(REPO, 4, "## Flow\n- Touches: `src/shared.rs`\n");
    // Open a running board ticket on #3 so serializeFileConflicts blocks #4 until dismissed.
    h.fake.put(inspan::fake::thread("t-3", "running", "2026-10-18T10:00:00Z"));
    h.wf("t-3", "join", json!({"parent": BOARD, "label": "widgets#3", "role": "ticket", "issue": "acme/widgets#3"}))
        .await;

    let s = crate::board::start(h).await;
    let post_edge = |body: Value| {
        let http = s.http.clone();
        let url = format!("{}/api/flow/edge", s.base);
        let origin = s.base.clone();
        let csrf = s.csrf().to_string();
        async move {
            let r =
                http.post(url).header("Origin", origin).header("X-Inspan-CSRF", csrf).json(&body).send().await.unwrap();
            let st = r.status().as_u16();
            let v: Value = r.json().await.unwrap();
            (st, v)
        }
    };

    // Guard & validation checks.
    let no_csrf = s
        .http
        .post(format!("{}/api/flow/edge", s.base))
        .header("Origin", &s.base)
        .json(&json!({"action": "add", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);
    assert_eq!(
        post_edge(json!({"action": "add", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy", "extra": 1}))
            .await
            .0,
        400
    );
    assert_eq!(
        post_edge(json!({"action": "add", "from": "acme/widgets#2", "to": "#2", "kind": "blockedBy"})).await.0,
        400
    );
    assert_eq!(
        post_edge(json!({"action": "remove", "from": "acme/widgets#2", "to": "#1", "kind": "codeDep"})).await.0,
        400
    );

    // Initially #4 is blocked by fileConflict with running #3.
    let initial = s.get("/api/flow").await;
    assert!(
        initial["blocked"].as_array().unwrap().iter().any(|b| b["number"] == 4),
        "fileConflict with running #3 blocks #4: {initial}"
    );
    assert!(
        initial["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "codeDep" && e["from"] == "acme/widgets#2" && e["to"] == "acme/widgets#1"),
        "{initial}"
    );

    // 1. Confirm body blockedBy (#2 -> #1) writes natively and refreshes graph to source: "github".
    let (st, res) =
        post_edge(json!({"action": "confirm", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["status"], "linked", "{res}");
    assert!(
        res["flow"]["graph"]["edges"].as_array().unwrap().iter().any(|e| {
            e["kind"] == "blockedBy"
                && e["source"] == "github"
                && e["from"] == "acme/widgets#2"
                && e["to"] == "acme/widgets#1"
        }),
        "refreshed graph should show native github edge: {res}"
    );

    // 2. Confirm body parent (#2 -> #10) writes addSubIssue; trying to add parent #11 without replaceParent conflicts.
    let (st, res) =
        post_edge(json!({"action": "confirm", "from": "acme/widgets#2", "to": "#10", "kind": "parent"})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["status"], "linked", "{res}");
    let (st, conflict) =
        post_edge(json!({"action": "add", "from": "acme/widgets#2", "to": "#11", "kind": "parent"})).await;
    assert_eq!(st, 200, "{conflict}");
    assert_eq!(conflict["ok"], false, "{conflict}");
    assert_eq!(conflict["conflict"], true, "{conflict}");
    assert_eq!(conflict["existingParent"], "acme/widgets#10", "{conflict}");

    // Retrying with replaceParent: true succeeds and refreshes parent to #11.
    let (st, replaced) = post_edge(
        json!({"action": "add", "from": "acme/widgets#2", "to": "#11", "kind": "parent", "replaceParent": true}),
    )
    .await;
    assert_eq!(st, 200, "{replaced}");
    assert_eq!(replaced["ok"], true, "{replaced}");
    assert_eq!(
        replaced["flow"]["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "acme/widgets#2").unwrap()["parent"],
        "acme/widgets#11",
        "{replaced}"
    );

    // 3. Remove native parent (#2 -> #11) and native blockedBy (#2 -> #1).
    let (st, rm_par) =
        post_edge(json!({"action": "remove", "from": "acme/widgets#2", "to": "#11", "kind": "parent"})).await;
    assert_eq!(st, 200, "{rm_par}");
    assert_eq!(rm_par["ok"], true, "{rm_par}");
    assert_eq!(rm_par["status"], "removed", "{rm_par}");
    let (st, rm_blk) =
        post_edge(json!({"action": "remove", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"})).await;
    assert_eq!(st, 200, "{rm_blk}");
    assert_eq!(rm_blk["ok"], true, "{rm_blk}");
    assert_eq!(rm_blk["status"], "removed", "{rm_blk}");

    // 4. Dismiss inferred body blockedBy (#2 -> #1) and fileConflict (#4 <-> #3, reversed endpoint order!).
    let (st, dis_body) =
        post_edge(json!({"action": "dismiss", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"})).await;
    assert_eq!(st, 200, "{dis_body}");
    assert_eq!(dis_body["status"], "dismissed", "{dis_body}");
    assert!(
        !dis_body["flow"]["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "blockedBy" && e["from"] == "acme/widgets#2" && e["to"] == "acme/widgets#1"),
        "dismissed body blockedBy must vanish from graph: {dis_body}"
    );
    assert!(
        dis_body["flow"]["graph"]["dismissedEdges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "blockedBy" && e["from"] == "acme/widgets#2" && e["to"] == "acme/widgets#1"),
        "dismissedEdges should record dismissed body edge: {dis_body}"
    );

    // Dismissing fileConflict (#4, #3) removes the conflict edge AND unblocks #4 into queue!
    let (st, dis_fc) =
        post_edge(json!({"action": "dismiss", "from": "acme/widgets#4", "to": "#3", "kind": "fileConflict"})).await;
    assert_eq!(st, 200, "{dis_fc}");
    assert_eq!(dis_fc["status"], "dismissed", "{dis_fc}");
    assert!(
        !dis_fc["flow"]["graph"]["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "fileConflict"),
        "dismissed fileConflict must vanish: {dis_fc}"
    );
    assert!(
        dis_fc["flow"]["queue"].as_array().unwrap().iter().any(|i| i["number"] == 4),
        "dismissing fileConflict unblocks #4 into ready queue: {dis_fc}"
    );

    // sync-links skips the dismissed body blockedBy (#2 -> #1) and only syncs non-dismissed body parent (#2 -> #10).
    let synced: Value = s
        .http
        .post(format!("{}/api/flow/sync-links", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(synced["total"], 1, "only non-dismissed body parent should sync: {synced}");
    assert_eq!(synced["results"][0]["kind"], "parent", "{synced}");

    // 5. Confirming codeDep with permission error does NOT dismiss the advisory edge; clearing error promotes it.
    s.h.github
        .fault(Rule::on("addBlockedBy").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));
    let (st, perm_err) =
        post_edge(json!({"action": "confirm", "from": "acme/widgets#2", "to": "#1", "kind": "codeDep"})).await;
    assert_eq!(st, 200, "{perm_err}");
    assert_eq!(perm_err["ok"], false, "{perm_err}");
    assert_eq!(perm_err["permission"], true, "{perm_err}");
    assert!(
        perm_err["flow"]["graph"]["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "codeDep"),
        "failed confirm must keep codeDep visible: {perm_err}"
    );
    s.h.github.clear_faults();

    let (st, conf_cd) =
        post_edge(json!({"action": "confirm", "from": "acme/widgets#2", "to": "#1", "kind": "codeDep"})).await;
    assert_eq!(st, 200, "{conf_cd}");
    assert_eq!(conf_cd["ok"], true, "{conf_cd}");
    assert_eq!(conf_cd["status"], "linked", "{conf_cd}");
    assert!(
        conf_cd["flow"]["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "blockedBy" && e["source"] == "github" && e["from"] == "acme/widgets#2"),
        "confirming codeDep creates native blockedBy: {conf_cd}"
    );
    assert!(
        !conf_cd["flow"]["graph"]["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "codeDep"),
        "confirming codeDep suppresses duplicate advisory edge: {conf_cd}"
    );

    // 6. Durable persistence: reopening store.db still holds the dismissed fileConflict edge.
    let reopened = inspan::store::Store::open(&store_dir).unwrap();
    let persisted = reopened.flow_dismissed_edges().unwrap();
    assert!(
        persisted
            .iter()
            .any(|r| r.kind == "fileConflict" && r.from_key == "acme/widgets#3" && r.to_key == "acme/widgets#4"),
        "fileConflict dismissal must persist canonically in store.db: {persisted:?}"
    );

    // 7. Restoring fileConflict brings it back on the graph immediately.
    let (st, restored) =
        post_edge(json!({"action": "restore", "from": "acme/widgets#3", "to": "#4", "kind": "fileConflict"})).await;
    assert_eq!(st, 200, "{restored}");
    assert_eq!(restored["status"], "restored", "{restored}");
    assert!(
        restored["flow"]["graph"]["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "fileConflict"),
        "restoring fileConflict brings edge back: {restored}"
    );
}

#[tokio::test]
async fn board_flow_issue_updates_track_and_priority_labels_preserving_unrelated_labels() {
    let h = flowing(4);
    issue(&h, REPO, 5, &[FLOW, "workflow-track", "track: old-track", "priority: low", "area: core"], 1);
    issue(&h, REPO, 6, &[FLOW, "track: keep-me", "priority: medium"], 2);
    let s = crate::board::start(h).await;
    let post_issue = |body: Value| {
        let http = s.http.clone();
        let url = format!("{}/api/flow/issue", s.base);
        let origin = s.base.clone();
        let csrf = s.csrf().to_string();
        async move {
            let r =
                http.post(url).header("Origin", origin).header("X-Inspan-CSRF", csrf).json(&body).send().await.unwrap();
            let st = r.status().as_u16();
            let v: Value = r.json().await.unwrap();
            (st, v)
        }
    };

    // Validation & CSRF.
    let no_csrf = s
        .http
        .post(format!("{}/api/flow/issue", s.base))
        .header("Origin", &s.base)
        .json(&json!({"issue": "acme/widgets#5", "track": "auth"}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);
    assert_eq!(post_issue(json!({"issue": "acme/widgets#5"})).await.0, 400);
    assert_eq!(post_issue(json!({"issue": "acme/widgets#5", "priority": "urgent"})).await.0, 400);
    assert_eq!(post_issue(json!({"issue": "acme/widgets#5", "track": "auth", "unknown": 1})).await.0, 400);

    // Replace track and priority -> removes old track:/priority: labels while preserving workflow-track & area: core!
    let (st, res) = post_issue(json!({"issue": "acme/widgets#5", "track": "flow-dag", "priority": "high"})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["track"], "flow-dag", "{res}");
    assert_eq!(res["priority"], "high", "{res}");
    let node = res["flow"]["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "acme/widgets#5").unwrap();
    assert_eq!(node["track"], "flow-dag", "{node}");
    assert_eq!(node["priority"], "high", "{node}");
    let labels: Vec<&str> = node["labels"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(labels.contains(&"track: flow-dag"), "{labels:?}");
    assert!(labels.contains(&"priority: high"), "{labels:?}");
    assert!(labels.contains(&"workflow-track"), "must not remove *-track labels: {labels:?}");
    assert!(labels.contains(&"area: core"), "must not remove area: labels: {labels:?}");
    assert!(!labels.contains(&"track: old-track"), "old track: label removed: {labels:?}");
    assert!(!labels.contains(&"priority: low"), "old priority: label removed: {labels:?}");

    // Clearing track and priority via null removes only track:* and priority:* labels.
    let (st, cleared) = post_issue(json!({"issue": "acme/widgets#5", "track": null, "priority": null})).await;
    assert_eq!(st, 200, "{cleared}");
    assert_eq!(cleared["ok"], true, "{cleared}");
    assert_eq!(cleared["track"], Value::Null, "{cleared}");
    assert_eq!(cleared["priority"], Value::Null, "{cleared}");
    let node2 =
        cleared["flow"]["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "acme/widgets#5").unwrap();
    let labels2: Vec<&str> = node2["labels"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(!labels2.iter().any(|l| l.starts_with("track:")), "{labels2:?}");
    assert!(!labels2.iter().any(|l| l.starts_with("priority:")), "{labels2:?}");
    assert!(labels2.contains(&"workflow-track"), "{labels2:?}");
    assert!(labels2.contains(&"area: core"), "{labels2:?}");

    // Failed replacement attach must preserve existing track and priority labels (attach before remove).
    s.h.github.fault(Rule::on("addLabelsToLabelable").fail(Failure::refused("label attach refused")));
    let (st, failed_rep) =
        post_issue(json!({"issue": "acme/widgets#6", "track": "new-track", "priority": "high"})).await;
    assert_eq!(st, 200, "{failed_rep}");
    assert_eq!(failed_rep["ok"], false, "{failed_rep}");
    let node6 =
        failed_rep["flow"]["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "acme/widgets#6").unwrap();
    let labels6: Vec<&str> = node6["labels"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(labels6.contains(&"track: keep-me"), "existing track must survive add failure: {labels6:?}");
    assert!(labels6.contains(&"priority: medium"), "existing priority must survive add failure: {labels6:?}");
}

#[tokio::test]
async fn board_triage_dag_proposes_read_only_and_writes_only_after_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("widgets");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    std::fs::write(repo.join("src/auth.rs"), "pub fn login() {}\n").unwrap();
    std::fs::write(repo.join("src/ui.rs"), "pub fn form() {}\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let cfg = Config::from_value(json!({
        "board": {"runtimeMode": "full-access"},
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 4,
            "launch": "ask"
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo.to_str().unwrap())]);
    h.remotes.set(repo.to_str().unwrap(), "git@github.com:acme/widgets.git");

    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    h.github.set_body(REPO, 1, "Auth overhaul epic");
    h.github.set_body(REPO, 2, "Build login API in src/auth.rs");
    h.github.set_body(REPO, 3, "Build login screen in src/ui.rs");

    let s = crate::board::start(h).await;
    let mutations = || -> Vec<String> {
        s.h.github
            .operations()
            .into_iter()
            .filter(|op| {
                matches!(
                    op.as_str(),
                    "addBlockedBy"
                        | "removeBlockedBy"
                        | "addSubIssue"
                        | "removeSubIssue"
                        | "createLabel"
                        | "addLabelsToLabelable"
                        | "removeLabelsFromLabelable"
                )
            })
            .collect()
    };

    // Start triage via POST /api/flow/triage (read-only).
    let resp = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let started: Value = resp.json().await.unwrap();
    let tid = started["id"].as_str().unwrap().to_string();
    assert_eq!(tid, "t1");
    assert_eq!(started["status"], "running");
    assert_eq!(started["issueCount"], 3);

    // Scratch thread launches idle + read-only (approval-required + plan, never board.runtimeMode),
    // registers in store.db BEFORE t3_thread_send delivers the brief, and blocks both identified triage
    // thread calls and unidentified tool/write execute calls while open.
    let launched = s.h.fake.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(launched[0]["scratch"], true);
    assert_eq!(launched[0]["runtimeMode"], "approval-required");
    assert_eq!(launched[0]["interactionMode"], "plan");
    assert!(
        launched[0].get("message").is_none(),
        "triage thread must launch idle before registration: {}",
        launched[0]
    );
    let sent = s.h.fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["threadId"], "launch:1");
    let prompt = sent[0]["message"].as_str().unwrap();
    assert!(prompt.contains("STRICT READ-ONLY RULE"), "{prompt}");
    assert!(prompt.contains("src/auth.rs") && prompt.contains("src/ui.rs"), "{prompt}");
    assert!(prompt.contains("acme/widgets#3"), "{prompt}");
    let blocked_exec = s.h.exec_as("launch:1", "async () => wf.issue({ url: 'acme/widgets#3', track: 'pwn' })").await;
    assert!(blocked_exec.is_error, "triage scratch thread must not run inspan execute ops: {}", blocked_exec.text);
    assert!(blocked_exec.text.contains("read-only"), "{}", blocked_exec.text);
    let blocked_anon =
        s.h.exec("async () => wf.fileIssues({ repo: 'acme/widgets', issues: [{ title: 'pwn' }] })").await;
    assert!(blocked_anon.is_error, "unidentified write must be blocked while triage is open: {}", blocked_anon.text);
    assert!(blocked_anon.text.contains("caller thread id is required"), "{}", blocked_anon.text);
    let blocked_anon_tool = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(
        blocked_anon_tool.is_error,
        "unidentified tool call must be blocked while triage is open: {}",
        blocked_anon_tool.text
    );
    assert!(blocked_anon_tool.text.contains("caller thread id is required"), "{}", blocked_anon_tool.text);
    let other_ok = s.h.exec_as("t-other", "async () => { await mem.set('k', 1); return mem.get('k'); }").await;
    assert!(!other_ok.is_error, "identified non-triage threads must keep working: {}", other_ok.text);
    assert!(mutations().is_empty(), "starting triage must not write to GitHub: {:?}", mutations());

    // Starting a second triage while one is running returns 409 Conflict.
    let conflict = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status(), 409);

    // Triage does not pollute regular asks, and is exposed on /api/state as flowTriage.
    let st_running = s.get("/api/state").await;
    assert_eq!(st_running["asks"], json!([]));
    assert_eq!(st_running["flowTriage"]["id"], "t1");
    assert_eq!(st_running["flowTriage"]["status"], "running");

    // Complete the scratch thread with a fenced JSON proposal.
    let proposal = r##"```json
{
  "summary": "Wire UI under auth epic, block #3 on #2, and set track/priority.",
  "changes": [
    {"kind": "blockedBy", "issue": "acme/widgets#3", "target": "#2", "reason": "UI calls login API"},
    {"kind": "parent", "issue": "#3", "target": "#1", "reason": "Part of auth epic"},
    {"kind": "track", "issue": "#3", "value": "auth", "reason": "Auth feature lane"},
    {"kind": "priority", "issue": "#2", "value": "high", "reason": "Unblocks #3"}
  ]
}
```"##;
    s.h.fake.update("launch:1", json!({"status": "completed"}));
    s.h.fake.set_items("launch:1", vec![json!({"type": "assistant_message", "position": 1, "text": proposal})]);
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());

    // Scratch thread is archived, proposals are ready, and STILL zero writes hit GitHub!
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert!(mutations().is_empty(), "completing triage must not write to GitHub: {:?}", mutations());
    let st_ready = s.get("/api/state").await;
    assert_eq!(st_ready["flowTriage"]["status"], "ready");
    assert_eq!(st_ready["flowTriage"]["counts"]["pending"], 4);

    // Skip c3 (track) -> still zero GitHub writes.
    let skip_resp = s
        .http
        .post(format!("{}/api/flow/triage/{tid}/dismiss", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"changeIds": ["c3"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(skip_resp.status(), 200);
    assert!(mutations().is_empty(), "skipping a change must not write to GitHub");

    // Confirm c1 (blockedBy #3 -> #2) alone.
    let apply1: Value = s
        .http
        .post(format!("{}/api/flow/triage/{tid}/apply", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"changeIds": ["c1"]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(apply1["ok"], true, "{apply1}");
    assert_eq!(apply1["applied"], 1, "{apply1}");
    assert_eq!(mutations(), vec!["addBlockedBy"], "only confirmed change writes to GitHub");

    // Confirm all remaining pending changes (c2 parent, c4 priority; c3 stays skipped).
    let apply_rest: Value = s
        .http
        .post(format!("{}/api/flow/triage/{tid}/apply", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"all": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(apply_rest["ok"], true, "{apply_rest}");
    assert_eq!(apply_rest["applied"], 2, "{apply_rest}");
    assert_eq!(apply_rest["triage"]["counts"]["pending"], 0, "{apply_rest}");
    assert_eq!(apply_rest["triage"]["counts"]["dismissed"], 1, "{apply_rest}");
    let nodes = apply_rest["flow"]["graph"]["nodes"].as_array().unwrap();
    let n3 = nodes.iter().find(|n| n["id"] == "acme/widgets#3").unwrap();
    let n2 = nodes.iter().find(|n| n["id"] == "acme/widgets#2").unwrap();
    assert_eq!(n3["parent"], "acme/widgets#1", "{n3}");
    assert_eq!(n3["blockedBy"], json!(["acme/widgets#2"]), "{n3}");
    assert!(
        !n3["labels"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().starts_with("track:")),
        "skipped track change must never be written: {n3}"
    );
    assert_eq!(n2["priority"], "high", "{n2}");

    // Dismiss the triage panel -> flowTriage clears to null; unknown id returns 404.
    let dis_all = s
        .http
        .post(format!("{}/api/flow/triage/{tid}/dismiss", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"all": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(dis_all.status(), 200);
    assert_eq!(s.get("/api/state").await["flowTriage"], Value::Null);

    let missing = s
        .http
        .post(format!("{}/api/flow/triage/t999/dismiss", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"all": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);

    // Partial mutation refresh: if attaching a replacement label succeeds but removing the old one fails,
    // apply_flow_triage still refreshes and returns the updated graph.
    let start2: Value = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(start2["id"], "t2");
    s.h.fake.update("launch:2", json!({"status": "completed"}));
    s.h.fake.set_items(
        "launch:2",
        vec![json!({
            "type": "assistant_message",
            "position": 1,
            "text": r#"{"summary":"Adjust priority","changes":[{"kind":"priority","issue":"acme/widgets#2","value":"low","reason":"Lower urgency"}]}"#
        })],
    );
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());
    s.h.github.fault(Rule::on("removeLabelsFromLabelable").fail(Failure::refused("remove refused")));
    let partial: Value = s
        .http
        .post(format!("{}/api/flow/triage/t2/apply", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"all": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(partial["ok"], false, "{partial}");
    assert_eq!(partial["failed"], 1, "{partial}");
    assert!(partial["flow"]["graph"]["nodes"].is_array(), "partial mutation must still refresh graph: {partial}");
    let n2_partial =
        partial["flow"]["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "acme/widgets#2").unwrap();
    assert!(
        n2_partial["labels"].as_array().unwrap().iter().any(|l| l == "priority: low"),
        "attached label should appear in refreshed graph: {n2_partial}"
    );

    // Dismissing a running triage while check_asks awaits t3_thread_read must not resurrect the canceled run.
    let start3: Value = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(start3["id"], "t3");
    s.h.fake.update("launch:3", json!({"status": "completed"}));
    s.h.fake.set_items(
        "launch:3",
        vec![json!({"type": "assistant_message", "position": 1, "text": r#"{"summary":"Should stay dismissed","changes":[]}"#})],
    );
    s.h.fake.set_delay(std::time::Duration::from_millis(60));
    let http = s.http.clone();
    let dismiss_url = format!("{}/api/flow/triage/t3/dismiss", s.base);
    let origin = s.base.clone();
    let csrf = s.csrf().to_string();
    let (poll_res, dismiss_res) = tokio::join!(s.h.app.wf.check_asks(None), async move {
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        http.post(dismiss_url)
            .header("Origin", origin)
            .header("X-Inspan-CSRF", csrf)
            .json(&json!({"all": true}))
            .send()
            .await
            .unwrap()
    });
    poll_res.unwrap();
    assert_eq!(dismiss_res.status(), 200);
    s.h.fake.set_delay(std::time::Duration::ZERO);
    assert_eq!(
        s.get("/api/state").await["flowTriage"],
        Value::Null,
        "canceled triage must not reappear after in-flight poll"
    );
    let (open3, data3) = s.h.app.store.triage_get(3).unwrap().unwrap();
    assert!(!open3, "{data3}");
    assert_eq!(data3["status"], "dismissed", "{data3}");
    assert!(data3["settledAt"].is_string(), "{data3}");

    // Timeout while scratch thread is still running: interrupt fails -> row closes as timed out
    // with threadStopped=false, anonymous write/tool guard STAYS active, and the next poll retries
    // t3_thread_interrupt until confirmed stopped (then unlocks anonymous calls).
    let start4: Value = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(start4["id"], "t4");
    s.h.fake.fail_tool("t3_thread_interrupt");
    s.h.clock.set(&at(120));
    assert!(s.h.app.wf.check_asks(None).await.unwrap(), "unstopped timed-out triage must keep polling");
    let (open4, data4) = s.h.app.store.triage_get(4).unwrap().unwrap();
    assert!(!open4, "{data4}");
    assert_eq!(data4["status"], "timed out", "{data4}");
    assert_eq!(data4["threadStopped"], false, "{data4}");
    let still_blocked = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(
        still_blocked.is_error,
        "anonymous tool call must stay blocked after timeout until scratch thread is stopped: {}",
        still_blocked.text
    );
    assert!(still_blocked.text.contains("caller thread id is required"), "{}", still_blocked.text);
    s.h.fake.clear_faults_on("t3_thread_interrupt");
    assert!(!s.h.app.wf.check_asks(None).await.unwrap(), "retry should stop thread and finish polling");
    assert!(
        s.h.fake.interrupted().iter().any(|v| v["threadId"] == "launch:4" && v["stop"] == true),
        "timed-out scratch thread must be interrupted: {:?}",
        s.h.fake.interrupted()
    );
    let (_, data4_after) = s.h.app.store.triage_get(4).unwrap().unwrap();
    assert_eq!(data4_after["threadStopped"], true, "{data4_after}");
    let unlocked = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(!unlocked.is_error, "anonymous calls unlock once thread is confirmed stopped: {}", unlocked.text);

    // Pending background tasks on a "completed" triage thread keep the row open and the guard active
    // until T3 reports no pending background tasks or thread waits.
    let start5: Value = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(start5["id"], "t5");
    s.h.fake.update("launch:5", json!({"status": "completed", "pendingBackgroundTasks": ["bg-1"]}));
    s.h.fake.set_items(
        "launch:5",
        vec![json!({"type": "assistant_message", "position": 1, "text": r#"{"summary":"Done","changes":[]}"#})],
    );
    assert!(s.h.app.wf.check_asks(None).await.unwrap(), "pendingBackgroundTasks must keep triage open");
    let (open5, data5) = s.h.app.store.triage_get(5).unwrap().unwrap();
    assert!(open5, "{data5}");
    assert_eq!(data5["threadStopped"], false, "{data5}");
    let bg_blocked = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(bg_blocked.is_error && bg_blocked.text.contains("caller thread id is required"), "{}", bg_blocked.text);
    // An unrecognized status also keeps the triage row open and the anonymous write guard active.
    s.h.fake.update("launch:5", json!({"status": "streaming", "pendingBackgroundTasks": []}));
    assert!(s.h.app.wf.check_asks(None).await.unwrap(), "unrecognized status must keep triage open");
    let (open5_unk, data5_unk) = s.h.app.store.triage_get(5).unwrap().unwrap();
    assert!(open5_unk, "{data5_unk}");
    assert_eq!(data5_unk["threadStopped"], false, "{data5_unk}");
    let unk_blocked = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(unk_blocked.is_error && unk_blocked.text.contains("caller thread id is required"), "{}", unk_blocked.text);
    s.h.fake.update("launch:5", json!({"status": "completed", "pendingBackgroundTasks": []}));
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());
    let (open5_after, data5_after) = s.h.app.store.triage_get(5).unwrap().unwrap();
    assert!(!open5_after, "{data5_after}");
    assert_eq!(data5_after["threadStopped"], true, "{data5_after}");
    assert!(!s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await.is_error);
}

#[tokio::test]
async fn board_inspector_dag_editing_and_triage_dag_ui_flow() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    h.github.set_body(REPO, 2, "## Flow\n- Blocked by: #1\n");
    let (html, st, mut before_view) = panel_page(h).await;
    before_view["graph"]["edges"].as_array_mut().unwrap().push(json!({
        "from": "acme/widgets#2",
        "to": "acme/widgets#3",
        "kind": "fileConflict",
        "source": "code",
        "files": ["src/shared.rs"]
    }));

    let mut after_fc_confirm = before_view.clone();
    after_fc_confirm["graph"]["edges"] = json!([
        {"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "body"},
        {"from": "acme/widgets#3", "to": "acme/widgets#2", "kind": "blockedBy", "source": "github"}
    ]);
    let mut after_confirm = before_view.clone();
    after_confirm["graph"]["edges"] = json!([
        {"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"},
        {"from": "acme/widgets#3", "to": "acme/widgets#2", "kind": "blockedBy", "source": "github"}
    ]);
    let mut after_dismiss = before_view.clone();
    after_dismiss["graph"]["edges"] = json!([
        {"from": "acme/widgets#3", "to": "acme/widgets#2", "kind": "blockedBy", "source": "github"}
    ]);
    after_dismiss["graph"]["dismissedEdges"] = json!([
        {"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "at": "2026-10-18T10:00:00Z"}
    ]);
    let mut after_track = after_confirm.clone();
    after_track["graph"]["nodes"][1]["track"] = json!("auth");
    after_track["graph"]["nodes"][1]["trackBy"] = json!("label");
    after_track["graph"]["nodes"][1]["labels"] = json!(["flow", "track: auth"]);
    after_track["graph"]["nodes"][2]["priority"] = json!("medium");
    after_track["graph"]["nodes"][2]["labels"] = json!(["flow", "priority: medium"]);
    let mut after_prio = after_track.clone();
    after_prio["graph"]["nodes"][1]["priority"] = json!("high");
    after_prio["graph"]["nodes"][1]["labels"] = json!(["flow", "track: auth", "priority: high"]);

    let triage_running = json!({
        "id": "t1", "seq": 1, "status": "running", "issueCount": 3, "repos": [REPO],
        "changes": [], "counts": {"total": 0, "pending": 0, "applied": 0, "dismissed": 0, "failed": 0}
    });
    let triage_ready = json!({
        "id": "t1", "seq": 1, "status": "ready", "issueCount": 3, "repos": [REPO],
        "summary": "Link #3 to #2 and tag track.",
        "changes": [
            {"id": "c1", "kind": "blockedBy", "issue": "acme/widgets#3", "issueLabel": "widgets#3",
             "target": "acme/widgets#2", "targetLabel": "widgets#2", "reason": "UI needs API", "status": "pending"},
            {"id": "c2", "kind": "track", "issue": "acme/widgets#3", "issueLabel": "widgets#3",
             "value": "auth", "reason": "Auth lane", "status": "pending"}
        ],
        "counts": {"total": 2, "pending": 2, "applied": 0, "dismissed": 0, "failed": 0}
    });
    let triage_applied = json!({
        "id": "t1", "seq": 1, "status": "ready", "issueCount": 3, "repos": [REPO],
        "summary": "Link #3 to #2 and tag track.",
        "changes": [
            {"id": "c1", "kind": "blockedBy", "issue": "acme/widgets#3", "issueLabel": "widgets#3",
             "target": "acme/widgets#2", "targetLabel": "widgets#2", "reason": "UI needs API", "status": "applied"},
            {"id": "c2", "kind": "track", "issue": "acme/widgets#3", "issueLabel": "widgets#3",
             "value": "auth", "reason": "Auth lane", "status": "dismissed"}
        ],
        "counts": {"total": 2, "pending": 0, "applied": 1, "dismissed": 1, "failed": 0}
    });

    let r = panel(
        &html,
        &st,
        &before_view,
        &format!(
            r##"{GRAPH}
const afterConfirm = {after_confirm};
const afterFcConfirm = {after_fc_confirm};
const afterDismiss = {after_dismiss};
const afterTrack = {after_track};
const afterPrio = {after_prio};
const triageRunning = {triage_running};
const triageReady = {triage_ready};
const triageApplied = {triage_applied};
const reqs = [];
let resolveClearPrio = null;
fetchReply = (url, opts) => {{
  const payload = opts && opts.body ? JSON.parse(opts.body) : null;
  if (url !== "/api/flow") reqs.push({{ url, method: opts && opts.method, payload }});
  if (url === "/api/flow") return reply(200, view);
  if (url === "/api/flow/edge") {{
    if (payload.action === "dismiss") return reply(200, {{ ok: true, action: "dismiss", from: payload.from, to: payload.to, kind: payload.kind, status: "dismissed", flow: afterDismiss }});
    if (payload.action === "restore") return reply(200, {{ ok: true, action: "restore", from: payload.from, to: payload.to, kind: payload.kind, status: "restored", flow: afterFcConfirm }});
    if (payload.action === "confirm" && payload.kind === "fileConflict") return reply(200, {{ ok: true, action: "confirm", from: payload.from, to: payload.to, kind: payload.kind, status: "linked", flow: afterFcConfirm }});
    if (payload.action === "confirm") return reply(200, {{ ok: true, action: "confirm", from: payload.from, to: payload.to, kind: payload.kind, status: "linked", flow: afterConfirm }});
    if (payload.action === "add" && payload.kind === "parent" && !payload.replaceParent) {{
      return reply(200, {{ ok: false, action: "add", from: payload.from, to: payload.to, kind: "parent", status: "error", conflict: true, existingParent: "acme/widgets#1", error: "already has a parent", flow: afterConfirm }});
    }}
    return reply(200, {{ ok: true, action: payload.action, from: payload.from, to: payload.to, kind: payload.kind, status: "linked", flow: afterConfirm }});
  }}
  if (url === "/api/flow/issue") {{
    const nextFlow = "priority" in payload ? (payload.priority ? afterPrio : afterTrack) : afterTrack;
    const body = {{ ok: true, issue: payload.issue, track: payload.track, priority: payload.priority, labels: [], errors: [], flow: nextFlow }};
    if ("priority" in payload && payload.priority === null) {{
      return new Promise((res) => {{ resolveClearPrio = () => res(reply(200, body)); }});
    }}
    return reply(200, body);
  }}
  if (url === "/api/flow/triage") return reply(200, triageRunning);
  if (url === "/api/flow/triage/t1/dismiss") return reply(200, {{ ok: true, dismissed: !!payload.all, id: "t1", triage: payload.all ? null : triageReady }});
  if (url === "/api/flow/triage/t1/apply") return reply(200, {{ ok: true, applied: 1, alreadySet: 0, failed: 0, results: [], triage: triageApplied, flow: afterTrack }});
  return new Promise(() => {{}});
}};
emitState(base);
await tick();
selectTab("graph");

// Open inspector on #2: confirm icon-only actions don't pollute .dr-dep textContent!
btn("acme/widgets#2").dispatch("click");
const depTextBefore = deps();
const fcFrom2 = [q('#drawer [data-edge-act="confirm"][data-kind="fileConflict"]').dataset.from, q('#drawer [data-edge-act="confirm"][data-kind="fileConflict"]').dataset.to];
// Open #3 and confirm fileConflict proposes the exact same blocker direction before mutation.
btn("acme/widgets#3").dispatch("click");
const fcFrom3 = [q('#drawer [data-edge-act="confirm"][data-kind="fileConflict"]').dataset.from, q('#drawer [data-edge-act="confirm"][data-kind="fileConflict"]').dataset.to];
const reqsBeforeFcPreview = reqs.length;
q('#drawer [data-edge-act="confirm"][data-kind="fileConflict"]').dispatch("click");
const reqsAfterFcPreview = reqs.length;
const fcPreviewText = dp("deps-msg").textContent;
q('#drawer [data-edit-btn="flip-fc"]').dispatch("click");
const fcFlippedText = dp("deps-msg").textContent;
q('#drawer [data-edit-btn="flip-fc"]').dispatch("click");
q('#drawer [data-edit-btn="confirm-fc"]').dispatch("click");
await tick();

// Switch back to #2 for body edge dismiss/restore/confirm, parent conflict, track & priority editing.
btn("acme/widgets#2").dispatch("click");
q('#drawer [data-edge-act="dismiss"][data-kind="blockedBy"]').dispatch("click");
await tick();
const hasRestore = !!q('#drawer [data-edge-act="restore"]');
q('#drawer [data-edge-act="restore"]').dispatch("click");
await tick();
// Confirm body edge -> native github edge with Remove button.
q('#drawer [data-edge-act="confirm"][data-kind="blockedBy"]').dispatch("click");
await tick();
const hasRemove = !!q('#drawer [data-edge-act="remove"]');
// Parent conflict -> Replace parent retry button.
q('#drawer [data-edit="parent"]').value = "#3";
q('#drawer [data-edit-form="parent"]').dispatch("submit");
await tick();
const hasReplace = !!q('#drawer [data-edit-btn="replace-parent"]');
q('#drawer [data-edit-btn="replace-parent"]').dispatch("click");
await tick();
// Track and priority controls save and clear through /api/flow/issue.
q('#drawer [data-edit="track"]').value = "auth";
q('#drawer [data-edit-form="track"]').dispatch("submit");
await tick();
const laneAfterTrack = dp("deps-lane").textContent;
q('#drawer [data-edit="priority"]').value = "high";
q('#drawer [data-edit-form="priority"]').dispatch("submit");
await tick();
const prioAfterSet = dp("prio").textContent;
// Clear priority on #2, switch to #3 BEFORE response arrives: #3's priority select must stay "medium"!
q('#drawer [data-edit-btn="priority-clear"]').dispatch("click");
btn("acme/widgets#3").dispatch("click");
resolveClearPrio();
await tick();
const prioOn3AfterClear2 = q('#drawer [data-edit="priority"]').value;
btn("acme/widgets#2").dispatch("click");
const prioHiddenAfterClear = dp("prio").hidden;

// Triage DAG button -> running -> SSE ready -> Skip c2 -> Confirm all (only writes after click!).
q("#graph-triage").dispatch("click");
await tick();
const runningTitle = q("#graph-triage-box .gtriage-title").textContent;
const reqCountBeforeReady = reqs.length;
emitState({{ ...base, flowTriage: triageReady }});
await tick();
const readyRows = document.querySelectorAll("#graph-triage-box .gtriage-row").length;
const reqCountAfterReady = reqs.length;
q('#graph-triage-box [data-triage-act="dismiss"][data-change-id="c2"]').dispatch("click");
await tick();
q("#graph-triage-apply-all").dispatch("click");
await tick();
const finalStatuses = document.querySelectorAll("#graph-triage-box .gtriage-row").map((el) => el.dataset.status);
return {{ depTextBefore, fcFrom2, fcFrom3, reqsBeforeFcPreview, reqsAfterFcPreview, fcPreviewText, fcFlippedText, hasRestore, hasRemove, hasReplace, laneAfterTrack, prioAfterSet, prioOn3AfterClear2, prioHiddenAfterClear, runningTitle, reqCountBeforeReady, reqCountAfterReady, readyRows, finalStatuses, reqs }};
"##
        ),
    );

    assert_eq!(
        r["depTextBefore"][0],
        json!("Blocked bywidgets#1readybody"),
        "icon buttons must keep .dr-dep text clean: {r}"
    );
    assert_eq!(r["fcFrom2"], json!(["acme/widgets#3", "acme/widgets#2"]), "{r}");
    assert_eq!(r["fcFrom3"], r["fcFrom2"], "fileConflict direction must match from both endpoints: {r}");
    assert_eq!(
        r["reqsBeforeFcPreview"], r["reqsAfterFcPreview"],
        "clicking fileConflict confirm must preview direction first: {r}"
    );
    assert!(r["fcPreviewText"].as_str().unwrap().contains("acme/widgets#3 blocked by acme/widgets#2"), "{r}");
    assert!(r["fcFlippedText"].as_str().unwrap().contains("acme/widgets#2 blocked by acme/widgets#3"), "{r}");
    assert_eq!(r["hasRestore"], true, "{r}");
    assert_eq!(r["hasRemove"], true, "{r}");
    assert_eq!(r["hasReplace"], true, "{r}");
    assert!(r["laneAfterTrack"].as_str().unwrap().contains("Lane auth"), "{r}");
    assert_eq!(r["prioAfterSet"], "priority: high", "{r}");
    assert_eq!(
        r["prioOn3AfterClear2"], "medium",
        "clearing #2 priority then switching to #3 must not blank #3 select: {r}"
    );
    assert_eq!(r["prioHiddenAfterClear"], true, "{r}");
    assert!(r["runningTitle"].as_str().unwrap().contains("Triaging DAG (3 open issues)"), "{r}");
    assert_eq!(r["readyRows"], 2, "{r}");
    assert_eq!(
        r["reqCountBeforeReady"], r["reqCountAfterReady"],
        "receiving ready triage proposals must not trigger any write request: {r}"
    );
    assert_eq!(r["finalStatuses"], json!(["applied", "dismissed"]), "{r}");
    let reqs = r["reqs"].as_array().unwrap();
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/edge"
        && x["payload"]["action"] == "confirm"
        && x["payload"]["kind"] == "fileConflict"
        && x["payload"]["from"] == "acme/widgets#3"
        && x["payload"]["to"] == "acme/widgets#2"));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/edge" && x["payload"]["action"] == "dismiss"));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/edge" && x["payload"]["action"] == "restore"));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/edge"
        && x["payload"]["action"] == "confirm"
        && x["payload"]["kind"] == "blockedBy"));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/edge" && x["payload"]["replaceParent"] == true));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/issue" && x["payload"]["track"] == "auth"));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/issue" && x["payload"]["priority"] == "high"));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/issue" && x["payload"]["priority"].is_null()));
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/triage"));
    assert!(
        reqs.iter().any(|x| x["url"] == "/api/flow/triage/t1/dismiss" && x["payload"]["changeIds"] == json!(["c2"]))
    );
    assert!(reqs.iter().any(|x| x["url"] == "/api/flow/triage/t1/apply" && x["payload"]["all"] == true));
}

#[tokio::test]
async fn a_triage_repaint_keeps_the_proposal_list_scroll_and_focus() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    let (html, st, view) = panel_page(h).await;

    let r = panel(
        &html,
        &st,
        &view,
        r##"
const triage = (statuses) => {
  const changes = statuses.map((status, i) => ({
    id: "c" + (i + 1), kind: "track", issue: "acme/widgets#2", issueLabel: "widgets#2",
    value: "lane" + (i + 1), reason: "Lane " + (i + 1), status,
  }));
  const pending = statuses.filter((s) => s === "pending").length;
  return { id: "t1", seq: 1, status: "ready", issueCount: 2, repos: ["acme/widgets"], changes,
    counts: { total: changes.length, pending, applied: statuses.filter((s) => s === "applied").length,
      dismissed: statuses.filter((s) => s === "dismissed").length, failed: 0 } };
};
let next = null;
fetchReply = (url) => {
  if (url === "/api/flow") return reply(200, view);
  if (url === "/api/flow/triage/t1/apply") return reply(200, { ok: true, applied: 1, alreadySet: 0, failed: 0, results: [], triage: next });
  if (url === "/api/flow/triage/t1/dismiss") return reply(200, { ok: true, dismissed: false, id: "t1", triage: next });
  return new Promise(() => {});
};
const list = () => q("#graph-triage-box .gtriage-list");
const act = (kind, id) => q('#graph-triage-box [data-triage-act="' + kind + '"][data-change-id="' + id + '"]');
const where = () => {
  const a = document.activeElement;
  return { top: list().scrollTop, act: a.dataset.triageAct || null, row: a.dataset.changeId || null };
};
emitState(base);
await tick();
selectTab("graph");
const ready = triage(["pending", "pending", "pending", "pending", "pending"]);
emitState({ ...base, flowTriage: ready });
await tick();
list().scrollTop = 120;
act("apply", "c2").focus();
emitState({ ...base, flowTriage: ready });
await tick();
const afterPoll = where();
const chipIn = (id) => q('#graph-triage-box .gtriage-row[data-change-id="' + id + '"] .gtriage-diff button');
chipIn("c1").focus();
emitState({ ...base, flowTriage: ready });
await tick();
const chipKept = { top: list().scrollTop, same: document.activeElement === chipIn("c1"), act: document.activeElement.dataset.triageAct || null };
const gone = triage(["pending", "pending", "pending", "pending", "pending"]);
gone.changes[0].issue = "acme/widgets#99";
emitState({ ...base, flowTriage: gone });
await tick();
const chipGone = { top: list().scrollTop, act: document.activeElement.dataset.triageAct || null };
emitState({ ...base, flowTriage: ready });
await tick();
act("apply", "c2").focus();

next = triage(["pending", "applied", "pending", "pending", "pending"]);
act("apply", "c2").dispatch("click");
await tick();
const afterConfirm = where();

act("dismiss", "c3").focus();
next = triage(["pending", "applied", "dismissed", "error", "pending"]);
act("dismiss", "c3").dispatch("click");
await tick();
const afterSkip = where();

act("dismiss", "c5").focus();
next = triage(["pending", "applied", "dismissed", "error", "dismissed"]);
act("dismiss", "c5").dispatch("click");
await tick();
const afterLastSkip = where();
return { afterPoll, chipKept, chipGone, afterConfirm, afterSkip, afterLastSkip };
"##,
    );

    assert_eq!(
        r["afterPoll"],
        json!({"top": 120, "act": "apply", "row": "c2"}),
        "a state-poll repaint must keep the list's scroll and the focused button: {r}"
    );
    assert_eq!(
        r["chipKept"],
        json!({"top": 120, "same": true, "act": null}),
        "a focused issue chip must stay focused, not move to a write button: {r}"
    );
    assert_eq!(
        r["chipGone"],
        json!({"top": 120, "act": null}),
        "when the focused chip turns to plain text, focus must not move to a write button: {r}"
    );
    assert_eq!(
        r["afterConfirm"],
        json!({"top": 120, "act": "apply", "row": "c3"}),
        "after Confirm, focus moves to the next pending row: {r}"
    );
    assert_eq!(
        r["afterSkip"],
        json!({"top": 120, "act": "dismiss", "row": "c5"}),
        "after Skip, focus moves to the next pending row's Skip, past an error row: {r}"
    );
    assert_eq!(
        r["afterLastSkip"],
        json!({"top": 120, "act": "dismiss", "row": "c1"}),
        "skipping the last pending row moves focus back to the nearest pending row: {r}"
    );
}

#[tokio::test]
async fn board_triage_dag_safety_guards_cycles_vars_and_scope() {
    let cfg = Config::from_value(json!({
        "flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "ask"}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo("acme/other");
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");

    issue(&h, REPO, 1, &[FLOW, "priority: high"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, "acme/other", 9, &[FLOW], 3);
    h.github.set_body("acme/other", 9, "TOP_SECRET_OTHER_REPO\n- Blocked by: #1\n");
    h.fake.put(inspan::fake::thread("t-other-repo", "running", "2026-10-18T10:00:00Z"));
    h.wf(
        "t-other-repo",
        "join",
        json!({"parent": BOARD, "label": "other#9", "role": "ticket", "issue": "acme/other#9"}),
    )
    .await;

    let s = crate::board::start(h).await;

    // 1. Start triage t1: uncovered repo acme/other#9 must not leak into the triage prompt (CR#7).
    let start1: Value = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(start1["id"], "t1");
    let prompt = s.h.fake.sent()[0]["message"].as_str().unwrap().to_string();
    assert!(!prompt.contains("TOP_SECRET_OTHER_REPO"), "uncovered repo body leaked into triage prompt: {prompt}");
    assert!(!prompt.contains("acme/other#9"), "uncovered repo node/edge leaked into triage prompt: {prompt}");

    // 2. Session vars persistence is blocked for both the triage thread and caller-less runs while triage is live (CR#1).
    let _ = s.h.exec_as("launch:1", "async () => { vars.pwn = 1; return 1; }").await;
    assert!(
        s.h.app.store.kv_get("thread:launch:1", inspan::app::VARS_KEY).unwrap().is_none(),
        "triage thread must not persist session vars"
    );
    let _ = s.h.exec("async () => { vars.anon = 1; return 1; }").await;
    assert!(
        s.h.app.store.kv_get("default", inspan::app::VARS_KEY).unwrap().is_none(),
        "anonymous run must not persist session vars while triage is live"
    );

    // 2b. Body `thread` fallback without X-T3-Thread header (or with unexpanded `${...}`) cannot bypass triage guards (CR R2).
    let mcp_call = |header: Option<&str>, args: Value| {
        let base = s.base.clone();
        let http = s.http.clone();
        let header = header.map(String::from);
        async move {
            let mut req = http.post(format!("{base}/mcp")).json(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {"name": "execute", "arguments": args}
            }));
            if let Some(h) = header {
                req = req.header("X-T3-Thread", h);
            }
            req.send().await.unwrap().json::<Value>().await.unwrap()["result"].clone()
        }
    };
    let spoof_no_hdr = mcp_call(
        None,
        json!({"code": "async () => { vars.spoof = 1; await mem.set('spoof', 1); return 1; }", "thread": "mcp:worker"}),
    )
    .await;
    assert_eq!(spoof_no_hdr["isError"], true, "{spoof_no_hdr}");
    assert!(spoof_no_hdr["content"][0]["text"].as_str().unwrap_or("").contains("X-T3-Thread"), "{spoof_no_hdr}");
    let spoof_template_hdr = mcp_call(
        Some("${T3CODE_THREAD_ID}"),
        json!({"code": "async () => { vars.spoof = 1; await mem.set('spoof', 1); return 1; }", "thread": "mcp:worker"}),
    )
    .await;
    assert_eq!(spoof_template_hdr["isError"], true, "{spoof_template_hdr}");
    let spoof_triage_hdr = mcp_call(
        Some("launch:1"),
        json!({"code": "async () => { await mem.set('spoof', 1); return 1; }", "thread": "mcp:worker"}),
    )
    .await;
    assert_eq!(spoof_triage_hdr["isError"], true, "{spoof_triage_hdr}");
    assert!(s.h.app.store.kv_get("thread:mcp:worker", inspan::app::VARS_KEY).unwrap().is_none());
    assert!(s.h.app.store.kv_get("thread:mcp:worker", "spoof").unwrap().is_none());
    // Header-authenticated non-triage thread still works while triage is live.
    let legit_hdr =
        mcp_call(Some("mcp:worker"), json!({"code": "async () => { vars.ok = 1; await mem.set('ok', 1); return 1; }"}))
            .await;
    assert!(legit_hdr.get("isError").is_none(), "{legit_hdr}");
    assert_eq!(s.h.app.store.kv_get("thread:mcp:worker", "ok").unwrap(), Some(json!(1)));
    assert_eq!(s.h.app.store.kv_get("thread:mcp:worker", inspan::app::VARS_KEY).unwrap(), Some(json!({"ok": 1})));

    // 3. Omitted blockedOnThreadWait / pendingBackgroundTasks in terminal thread reply keeps triage open (CR#10).
    s.h.fake.put(json!({
        "threadId": "launch:1", "status": "completed", "updatedAt": "2026-10-18T10:01:00Z",
        "link": "https://t3/launch:1", "pendingRequestCount": 0, "archived": false, "title": "launch:1"
    }));
    let proposal = r##"{"summary":"Cycle test","changes":[
        {"kind":"blockedBy","issue":"acme/widgets#1","target":"acme/widgets#2","reason":"first"},
        {"kind":"blockedBy","issue":"acme/widgets#2","target":"acme/widgets#1","reason":"cycle"},
        {"kind":"parent","issue":"acme/widgets#1","target":"acme/widgets#2","reason":"first parent"},
        {"kind":"parent","issue":"acme/widgets#2","target":"acme/widgets#1","reason":"parent cycle"}
    ]}"##;
    s.h.fake.set_items("launch:1", vec![json!({"type": "assistant_message", "position": 1, "text": proposal})]);
    assert!(
        s.h.app.wf.check_asks(None).await.unwrap(),
        "omitted blockedOnThreadWait/pendingBackgroundTasks must keep triage open"
    );
    let (open1, _) = s.h.app.store.triage_get(1).unwrap().unwrap();
    assert!(open1);

    // Explicitly empty pending-work fields allow completion.
    s.h.fake.put(inspan::fake::thread("launch:1", "completed", "2026-10-18T10:01:00Z"));
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());

    // Once no triage run is live, body `thread` fallback works again for non-triage threads.
    let post_triage_arg =
        mcp_call(None, json!({"code": "async () => { await mem.set('after', 1); return 1; }", "thread": "mcp:worker"}))
            .await;
    assert!(post_triage_arg.get("isError").is_none(), "{post_triage_arg}");
    assert_eq!(s.h.app.store.kv_get("thread:mcp:worker", "after").unwrap(), Some(json!(1)));

    // 4. Applying conflicting cycle proposals applies first edge and rejects cycle edge before GitHub write (CR#6).
    let applied: Value = s
        .http
        .post(format!("{}/api/flow/triage/t1/apply", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"all": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(applied["applied"], 2, "{applied}");
    assert_eq!(applied["failed"], 2, "{applied}");
    let results = applied["results"].as_array().unwrap();
    assert_eq!(results[0]["status"], "applied", "{results:?}");
    assert_eq!(results[1]["status"], "error", "{results:?}");
    assert!(results[1]["error"].as_str().unwrap().contains("cycle"), "{results:?}");
    assert_eq!(results[2]["status"], "applied", "{results:?}");
    assert_eq!(results[3]["status"], "error", "{results:?}");
    assert!(results[3]["error"].as_str().unwrap().contains("cycle"), "{results:?}");

    // 5. Failed replacement triage send preserves existing ready review t1 (CR#4).
    s.h.fake.fail_tool("t3_thread_send");
    let fail_start = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert!(!fail_start.status().is_success(), "send failure must fail triage start");
    s.h.fake.clear_faults_on("t3_thread_send");
    assert_eq!(s.get("/api/state").await["flowTriage"]["id"], "t1", "previous ready triage must stay active");

    // 6. Dismissing t1 settles it; retrying failed change on settled t1 is rejected with 400 (CR#5).
    let dis = s
        .http
        .post(format!("{}/api/flow/triage/t1/dismiss", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"all": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(dis.status(), 200);
    let stale_apply = s
        .http
        .post(format!("{}/api/flow/triage/t1/apply", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"changeIds": ["c2"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(stale_apply.status(), 400, "settled triage must reject confirmation");

    // 7. Non-404 read failure past deadline still stops and times out triage (CR#3).
    let start3: Value = s
        .http
        .post(format!("{}/api/flow/triage", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let tid3 = start3["seq"].as_i64().unwrap();
    s.h.fake.fail_tool("t3_thread_read");
    s.h.clock.set(&at(120));
    // Read fails so stop_triage_thread cannot confirm via t3_thread_read -> closes as timed out with threadStopped=false and keeps polling.
    assert!(s.h.app.wf.check_asks(None).await.unwrap());
    let (open3, data3) = s.h.app.store.triage_get(tid3).unwrap().unwrap();
    assert!(!open3, "{data3}");
    assert_eq!(data3["status"], "timed out", "{data3}");
    assert_eq!(data3["threadStopped"], false, "{data3}");
    s.h.fake.clear_faults_on("t3_thread_read");
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());
    let (_, data3_after) = s.h.app.store.triage_get(tid3).unwrap().unwrap();
    assert_eq!(data3_after["threadStopped"], true, "{data3_after}");

    // 8. Concurrent priority updates on the same issue serialize so only one priority label remains (CR#9).
    s.h.github.set_delay(std::time::Duration::from_millis(20));
    let post_prio = |prio: &'static str| {
        let http = s.http.clone();
        let url = format!("{}/api/flow/issue", s.base);
        let origin = s.base.clone();
        let csrf = s.csrf().to_string();
        async move {
            http.post(url)
                .header("Origin", origin)
                .header("X-Inspan-CSRF", csrf)
                .json(&json!({"issue": "acme/widgets#1", "priority": prio}))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        }
    };
    let (r_med, r_low) = tokio::join!(post_prio("medium"), post_prio("low"));
    s.h.github.set_delay(std::time::Duration::ZERO);
    assert_eq!(r_med["ok"], true, "{r_med}");
    assert_eq!(r_low["ok"], true, "{r_low}");
    let fresh = s.get("/api/flow").await;
    let n1 = fresh["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "acme/widgets#1").unwrap();
    let prios: Vec<&str> = n1["labels"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|l| l.starts_with("priority:"))
        .collect();
    assert_eq!(prios.len(), 1, "serialized edits must leave exactly one priority label: {n1}");
}

#[tokio::test]
async fn launching_pending_tickets_render_and_click_identically_in_flow_mode_and_on_join() {
    let h = flowing(4);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h, REPO, 1, &[FLOW, "track: board"], 1);
    issue(&h, REPO, 2, &[FLOW, "track: board"], 2);
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    // Create the pending launch and hydrate known project metadata via board_tick.
    let params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    h.app
        .store
        .pending_put(&Pending {
            parent: BOARD.into(),
            label: "widgets#2".into(),
            role: "ticket".into(),
            params,
            at: T0.into(),
            reported: false,
            thread: None,
            link: None,
            project: Some("p-widgets".into()),
            identity: inspan::store::Identity { issue: Some("acme/widgets#2".into()), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: Default::default(),
            launch_id: None,
            profile: None,
        })
        .unwrap();
    h.app.wf.board_tick().await.unwrap();

    let (html, st, view) = panel_page(h).await;
    // Backend /api/state populates repo/project on pending tickets via p.project.
    assert_eq!(st["tree"][0]["label"], "widgets#2", "{st}");
    assert_eq!(st["tree"][0]["thread"], Value::Null, "{st}");
    assert_eq!(st["tree"][0]["status"], "launching", "{st}");
    assert_eq!(st["tree"][0]["repo"], "acme/widgets", "{st}");
    assert_eq!(st["tree"][0]["project"]["id"], "p-widgets", "{st}");
    // Backend /api/flow includes the pending launching ticket in graph.nodes via open_tickets().
    let n2 = view["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "acme/widgets#2").unwrap();
    assert_eq!(n2["ticket"], json!({"thread": null, "link": null, "status": "launching"}), "{n2}");

    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
let flowCalls = 0;
let currentView = view;
fetchReply = (url) => {{
  if (url === "/api/flow") {{
    flowCalls++;
    return reply(200, currentView);
  }}
  return new Promise(() => {{}});
}};
emitState(base);
await tick();
selectTab("graph");

const initial = {{
  nOpen: q("#n-open").textContent,
  nGraph: q("#n-graph").textContent,
  nodes: document.querySelectorAll(".gnode").map((b) => [b.dataset.id, b.querySelector('[data-part="st"]').textContent]),
}};

// Clicking the flow-mode launching node announces "has not joined yet", opens launching view, and keeps DAG deps visible.
btn("acme/widgets#2").dispatch("click");
advance(100);
const clicked = {{
  live: q("#live").textContent,
  open: q("#drawer").classList.contains("open"),
  kind: q("#drawer").getAttribute("data-kind"),
  goneHidden: dp("gone").hidden,
  st: dp("st").textContent,
  note: dp("note-m").textContent,
  t3Empty: !dp("t3").firstChild,
  depsHidden: dp("deps").hidden,
  deps: deps(),
}};

// Launching an issue already in graph.nodes (before /api/flow refreshes) AND an unmapped pending ticket both appear with no duplicates.
const p1 = {{ ...base.tree[0], label: "widgets#1", issue: "acme/widgets#1", thread: null, ticket: null, link: null, joined: false, status: "launching" }};
const pFree = {{ ...base.tree[0], label: "Refactor logging", issue: null, repo: "acme/widgets", thread: null, ticket: null, link: null, joined: false, status: "launching" }};
const staleCalls = flowCalls;
// Hold /api/flow in flight by returning unresolved promise to verify immediate overlay before flow refreshes.
fetchReply = (url) => url === "/api/flow" ? (flowCalls++, new Promise(() => {{}})) : new Promise(() => {{}});
emitState({{ ...base, tree: [...base.tree, p1, pFree] }});
const inFlight = {{
  nOpen: q("#n-open").textContent,
  nGraph: q("#n-graph").textContent,
  nodes: document.querySelectorAll(".gnode").map((b) => [b.dataset.id, b.querySelector('[data-part="st"]').textContent]),
  triggeredFlow: flowCalls > staleCalls,
}};

// Joining widgets#2 upgrades the open drawer to the live ticket and triggers a /api/flow refresh (flowSig includes thread).
const joined2 = {{ ...base.tree[0], thread: "mcp:t2", ticket: "mcp:t2", link: "https://t3/mcp:t2", joined: true, status: "running" }};
const callsBeforeJoin = flowCalls;
// Clear flow.busy so we observe flowSig triggering loadFlow on thread join.
flow.busy = false;
emitState({{ ...base, tree: [joined2] }});
const afterJoin = {{
  triggeredFlowOnJoin: flowCalls > callsBeforeJoin,
  drawerKind: q("#drawer").getAttribute("data-kind"),
  drawerSt: dp("st").textContent,
  drawerDepsHidden: dp("deps").hidden,
  nodes: document.querySelectorAll(".gnode").map((b) => [b.dataset.id, b.querySelector('[data-part="st"]').textContent]),
}};
closeDrawer(false);
document.activeElement.blur();
q("#gscroll").dispatch("focusout");
advance(1);

// Unmatched flow-mode ticket ("Refactor logging") stays on Graph and upgrades its open drawer when it joins (S1).
emitState({{ ...base, tree: [joined2, pFree] }});
document.querySelectorAll(".gnode").find((b) => b.dataset.id === "pending:Refactor logging").dispatch("click");
const freePendingKind = q("#drawer").getAttribute("data-kind");
const joinedFree = {{ ...pFree, thread: "mcp:t-free", ticket: "mcp:t-free", link: "https://t3/mcp:t-free", joined: true, status: "running" }};
emitState({{ ...base, tree: [joined2, joinedFree] }});
const afterFreeJoin = {{
  nOpen: q("#n-open").textContent,
  nGraph: q("#n-graph").textContent,
  drawerKind: q("#drawer").getAttribute("data-kind"),
  drawerId: dp("id").textContent,
  drawerGoneHidden: dp("gone").hidden,
  nodes: document.querySelectorAll(".gnode").map((b) => [b.dataset.id, b.querySelector('[data-part="st"]').textContent]),
}};
closeDrawer(false);
document.activeElement.blur();
q("#gscroll").dispatch("focusout");
advance(1);

// A ticket whose canonical issue belongs to a different repo (other/widgets#1) must not collide by short label with acme/widgets#1 (S2).
const otherRepo = {{ ...base.tree[0], label: "widgets#1", issue: "other/widgets#1", repo: "other/widgets", thread: null, ticket: null, link: null, joined: false, status: "launching" }};
emitState({{ ...base, tree: [joined2, otherRepo] }});
const crossRepo = {{
  nodes: document.querySelectorAll(".gnode").map((b) => [b.dataset.id, b.querySelector('[data-part="st"]').textContent]),
}};

// An explicit GitLab ticket with short label widgets#1 and repo acme/widgets must not map onto GitHub flow node acme/widgets#1.
const gitlabTicket = {{ ...base.tree[0], label: "widgets#1", issue: "gitlab.example/acme/widgets#1", repo: "acme/widgets", thread: null, ticket: null, link: null, joined: false, status: "launching" }};
emitState({{ ...base, tree: [joined2, gitlabTicket] }});
const gitlabCrossForge = {{
  nodes: document.querySelectorAll(".gnode").map((b) => [b.dataset.id, b.querySelector('[data-part="st"]').textContent]),
}};

// A failed other/widgets#1 launch (reserved label widgets#1) must not transfer its open drawer to a joined acme/widgets#1 ticket whose flow node displays widgets#1.
const joinedAcme1 = {{ ...base.tree[0], label: "acme/widgets#1", issue: "acme/widgets#1", repo: "acme/widgets", thread: "mcp:t1-acme", ticket: "mcp:t1-acme", link: "https://t3/mcp:t1-acme", joined: true, status: "running" }};
emitState({{ ...base, tree: [joined2, otherRepo, joinedAcme1] }});
btn("pending:widgets#1").dispatch("click");
emitState({{ ...base, tree: [joined2, joinedAcme1] }});
const failedLaunchDrawer = {{
  kind: q("#drawer").getAttribute("data-kind"),
  goneHidden: dp("gone").hidden,
  goneText: dp("gone").textContent,
}};
closeDrawer(false);
document.activeElement.blur();
q("#gscroll").dispatch("focusout");
advance(1);

// A relaunch replaces a stale cached flow ticket whose previous thread is no longer open, dropping the old thread link (S4).
const cachedWithOldThread = {{
  ...view,
  graph: {{
    ...view.graph,
    nodes: view.graph.nodes.map((n) => n.id === "acme/widgets#1"
      ? {{ ...n, ready: false, flowList: null, ticket: {{ thread: "mcp:t1-old", link: "https://t3/mcp:t1-old", status: "running" }} }}
      : n),
  }},
}};
paintFlow(cachedWithOldThread);
const doneOld1 = {{ ...base.tree[0], label: "widgets#1", issue: "acme/widgets#1", thread: "mcp:t1-old", ticket: "mcp:t1-old", link: "https://t3/mcp:t1-old", joined: true, done: true, status: "done" }};
const relaunch1 = {{ ...base.tree[0], label: "widgets#1", issue: "acme/widgets#1", thread: null, ticket: null, link: null, joined: false, done: false, status: "launching" }};
emitState({{ ...base, tree: [doneOld1, relaunch1, joined2] }});
btn("acme/widgets#1").dispatch("click");
const relaunched = {{
  nodes: document.querySelectorAll(".gnode").map((b) => [b.dataset.id, b.querySelector('[data-part="st"]').textContent]),
  drawerKind: q("#drawer").getAttribute("data-kind"),
  drawerSt: dp("st").textContent,
  drawerNote: dp("note-m").textContent,
  t3Empty: !dp("t3").firstChild,
}};
closeDrawer(false);
document.activeElement.blur();
q("#gscroll").dispatch("focusout");
advance(1);

// Verify PR 8 refresh guards (editing, syncing, triageBusy) remain intact.
flow.busy = false;
flow.again = false;
const callsBeforeGuard = flowCalls;
graph.editing = true;
loadFlow();
const guardedEditing = flowCalls === callsBeforeGuard && flow.again === true;
graph.editing = false;
flow.again = false;
graph.syncing = true;
loadFlow();
const guardedSyncing = flowCalls === callsBeforeGuard && flow.again === true;
graph.syncing = false;

return {{ initial, clicked, inFlight, afterJoin, freePendingKind, afterFreeJoin, crossRepo, gitlabCrossForge, failedLaunchDrawer, relaunched, guardedEditing, guardedSyncing }};
"##
        ),
    );

    assert_eq!(
        r["initial"],
        json!({
            "nOpen": "1",
            "nGraph": "2",
            "nodes": [["acme/widgets#1", "ready"], ["acme/widgets#2", "launching"]],
        }),
        "flow mode renders pending launching ticket without duplicating pending:widgets#2: {r}"
    );
    assert!(
        r["clicked"]["live"].as_str().unwrap().contains("has not joined yet"),
        "clicking flow-mode pending node announces not joined yet: {r}"
    );
    assert_eq!(
        (
            &r["clicked"]["open"],
            &r["clicked"]["kind"],
            &r["clicked"]["goneHidden"],
            &r["clicked"]["st"],
            &r["clicked"]["t3Empty"],
            &r["clicked"]["depsHidden"]
        ),
        (&json!(true), &json!("issue"), &json!(true), &json!("launching"), &json!(true), &json!(false)),
        "{r}"
    );
    assert!(
        r["clicked"]["note"].as_str().unwrap().contains("has not joined yet"),
        "drawer says the thread has not joined yet in flow mode too: {r}"
    );
    assert_eq!(r["clicked"]["deps"], json!(["Blocked bywidgets#1ready"]), "{r}");
    assert_eq!(
        r["inFlight"],
        json!({
            "nOpen": "3",
            "nGraph": "3",
            "nodes": [
                ["acme/widgets#1", "launching"],
                ["acme/widgets#2", "launching"],
                ["pending:Refactor logging", "launching"],
            ],
            "triggeredFlow": true,
        }),
        "in-flight launches overlay matched flow nodes and show unmatched pending tickets with no duplicates: {r}"
    );
    assert_eq!(
        r["afterJoin"],
        json!({
            "triggeredFlowOnJoin": true,
            "drawerKind": "ticket",
            "drawerSt": "running",
            "drawerDepsHidden": false,
            "nodes": [["acme/widgets#1", "ready"], ["acme/widgets#2", "running"]],
        }),
        "joining transitions flow-mode node and open drawer cleanly to the live ticket: {r}"
    );
    assert_eq!(r["freePendingKind"], "issue", "{r}");
    assert_eq!(
        r["afterFreeJoin"],
        json!({
            "nOpen": "2",
            "nGraph": "3",
            "drawerKind": "ticket",
            "drawerId": "Refactor logging",
            "drawerGoneHidden": true,
            "nodes": [
                ["acme/widgets#1", "ready"],
                ["acme/widgets#2", "running"],
                ["t:mcp:t-free", "running"],
            ],
        }),
        "unmatched flow-mode ticket remains on Graph as t:<thread> after join and upgrades its open drawer: {r}"
    );
    assert_eq!(
        r["crossRepo"]["nodes"],
        json!([["acme/widgets#1", "ready"], ["acme/widgets#2", "running"], ["pending:widgets#1", "launching"],]),
        "different-repo canonical issue must not collide with acme/widgets#1 by short label: {r}"
    );
    assert_eq!(
        r["gitlabCrossForge"]["nodes"],
        json!([["acme/widgets#1", "ready"], ["acme/widgets#2", "running"], ["pending:widgets#1", "launching"],]),
        "explicit GitLab issue must not map onto GitHub flow node acme/widgets#1: {r}"
    );
    assert_eq!(
        (&r["failedLaunchDrawer"]["kind"], &r["failedLaunchDrawer"]["goneHidden"]),
        (&json!("issue"), &json!(false)),
        "failed launch drawer must stay gone instead of transferring to acme/widgets#1: {r}"
    );
    assert!(
        r["failedLaunchDrawer"]["goneText"].as_str().unwrap().contains("no longer in the graph"),
        "failed launch drawer shows the gone message: {r}"
    );
    assert_eq!(
        r["relaunched"]["nodes"],
        json!([["acme/widgets#1", "launching"], ["acme/widgets#2", "running"]]),
        "relaunch replaces stale cached thread on acme/widgets#1: {r}"
    );
    assert_eq!(
        (&r["relaunched"]["drawerKind"], &r["relaunched"]["drawerSt"], &r["relaunched"]["t3Empty"]),
        (&json!("issue"), &json!("launching"), &json!(true)),
        "relaunched node opens launching view without stale thread link: {r}"
    );
    assert!(
        r["relaunched"]["drawerNote"].as_str().unwrap().contains("has not joined yet"),
        "relaunched drawer says the thread has not joined yet: {r}"
    );
    assert_eq!(r["guardedEditing"], true, "{r}");
    assert_eq!(r["guardedSyncing"], true, "{r}");
}

const GRAPH_GEOM: &str = r##"
function sampleSvgPath(d) {
  const toks = d.match(/[MLC]|-?\d+(?:\.\d+)?/g) || [];
  let i = 0, cx = 0, cy = 0;
  const pts = [];
  const horizYs = [];
  while (i < toks.length) {
    const cmd = toks[i++];
    if (cmd === "M") {
      cx = +toks[i++]; cy = +toks[i++];
      pts.push([cx, cy]);
    } else if (cmd === "L") {
      const nx = +toks[i++], ny = +toks[i++];
      if (Math.abs(ny - cy) < 0.01 && Math.abs(nx - cx) > 40) horizYs.push(cy);
      const steps = Math.max(2, Math.ceil(Math.hypot(nx - cx, ny - cy) / 2));
      for (let s = 1; s <= steps; s++) {
        const t = s / steps;
        pts.push([cx + (nx - cx) * t, cy + (ny - cy) * t]);
      }
      cx = nx; cy = ny;
    } else if (cmd === "C") {
      const x1 = +toks[i++], y1 = +toks[i++], x2 = +toks[i++], y2 = +toks[i++], nx = +toks[i++], ny = +toks[i++];
      for (let s = 1; s <= 32; s++) {
        const t = s / 32, u = 1 - t;
        pts.push([
          u*u*u*cx + 3*u*u*t*x1 + 3*u*t*t*x2 + t*t*t*nx,
          u*u*u*cy + 3*u*u*t*y1 + 3*u*t*t*y2 + t*t*t*ny,
        ]);
      }
      cx = nx; cy = ny;
    } else {
      throw new Error("unexpected SVG path command: " + cmd);
    }
  }
  return { pts, horizYs, start: pts[0], end: pts[pts.length - 1], mid: pts[Math.floor(pts.length / 2)] };
}

function verifyGraphEdges() {
  const svg = q("#gscroll svg");
  const w = +svg.getAttribute("width"), h = +svg.getAttribute("height");
  const rects = Object.fromEntries(document.querySelectorAll("foreignObject").filter((f) => f.querySelector(".gnode")).map((f) => {
    const id = f.querySelector(".gnode").dataset.id;
    return [id, { x: +f.getAttribute("x"), y: +f.getAttribute("y"), w: +f.getAttribute("width"), h: +f.getAttribute("height") }];
  }));
  const laneRects = document.querySelectorAll(".glane").map((r) => ({ y: +r.getAttribute("y"), h: +r.getAttribute("height") }));
  const violations = [];
  const edgeMeta = [];
  for (const p of document.querySelectorAll(".ge")) {
    const from = p.getAttribute("data-from"), to = p.getAttribute("data-to"), d = p.getAttribute("d");
    const sampled = sampleSvgPath(d);
    for (let k = 0; k < sampled.pts.length; k++) {
      const [px, py] = sampled.pts[k];
      if (px < 0 || px > w || py < 0 || py > h) violations.push({ from, to, reason: "oob", px, py, w, h });
      for (const [id, r] of Object.entries(rects)) {
        if (id === from || id === to) {
          if (k > 0 && k < sampled.pts.length - 1 && px > r.x + 0.5 && px < r.x + r.w - 0.5 && py > r.y + 0.5 && py < r.y + r.h - 0.5) {
            violations.push({ from, to, hit: id, reason: "endpoint-interior", px, py, r });
          }
        } else if (px >= r.x - 1 && px <= r.x + r.w + 1 && py >= r.y - 1 && py <= r.y + r.h + 1) {
          violations.push({ from, to, hit: id, reason: "intermediate-node", px, py, r });
        }
      }
    }
    edgeMeta.push({
      from, to,
      kind: p.getAttribute("data-kind"),
      source: p.getAttribute("data-source"),
      cls: p.getAttribute("class"),
      marker: p.getAttribute("marker-end"),
      d,
      routed: d.includes("L"),
      horizYs: sampled.horizYs,
      start: sampled.start,
      end: sampled.end,
      mid: sampled.mid,
      title: p.querySelector("title") ? p.querySelector("title").textContent : null,
    });
  }
  return { w, h, rects, laneRects, violations, edgeMeta };
}
"##;

#[tokio::test]
async fn graph_edges_route_through_gutters_for_diamond_skip_and_backward_cycle() {
    let h = flowing(4);
    for n in 1u64..=4 {
        issue(&h, REPO, n, &[FLOW, "track: board"], n as u32);
    }
    // Diamond: A(#1) -> B(#2) -> D(#4), A(#1) -> C(#3) -> D(#4),
    // plus skip edge A(#1) -> D(#4) (parsed from body) and backward cycle edge D(#4) -> A(#1).
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    h.github.set_blockers(REPO, 3, &[(REPO, 1)]);
    h.github.set_blockers(REPO, 4, &[(REPO, 2), (REPO, 3)]);
    h.github.set_body(REPO, 4, "## Flow\n- Blocked by: #1\n");
    h.github.set_blockers(REPO, 1, &[(REPO, 4)]);

    let (html, st, view) = panel_page(h).await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
{GRAPH_GEOM}
fetchReply = (url) => url === "/api/flow" ? reply(200, view) : new Promise(() => {{}});
emitState(base);
await tick();
selectTab("graph");
const full = verifyGraphEdges();

// Hover tracing on #4 highlights upstream skip edge (#1->#4) and downstream cycle edge (#4->#1) cleanly.
btn("acme/widgets#4").dispatch("pointerover");
const hover4 = document.querySelectorAll(".ge").map((p) => [
  p.getAttribute("data-to") + "->" + p.getAttribute("data-from"),
  p.getAttribute("class"),
  p.getAttribute("marker-end"),
]);
q("#gscroll").dispatch("pointerleave");

// Measure minimal gutter growth: adjacent-only diamond vs diamond+skip vs diamond+skip+cycle.
const baseEdges = view.graph.edges.filter((e) => !(e.from === "acme/widgets#4" && e.to === "acme/widgets#1") && !(e.from === "acme/widgets#1" && e.to === "acme/widgets#4"));
const skipOnlyEdges = view.graph.edges.filter((e) => !(e.from === "acme/widgets#1" && e.to === "acme/widgets#4"));
paintFlow({{ ...view, graph: {{ ...view.graph, edges: baseEdges }} }});
const adjOnly = verifyGraphEdges();
paintFlow({{ ...view, graph: {{ ...view.graph, edges: skipOnlyEdges }} }});
const withSkip = verifyGraphEdges();

// Adjacent two-card reciprocal cycle stays inside the existing column gap with zero SVG growth.
const twoNodes = view.graph.nodes.filter((n) => n.id === "acme/widgets#1" || n.id === "acme/widgets#2");
const fwdEdge = [{{ from: "acme/widgets#2", to: "acme/widgets#1", kind: "blockedBy", source: "github" }}];
const recipEdges = [...fwdEdge, {{ from: "acme/widgets#1", to: "acme/widgets#2", kind: "blockedBy", source: "github" }}];
paintFlow({{ ...view, graph: {{ ...view.graph, nodes: twoNodes, edges: fwdEdge }} }});
const twoFwd = verifyGraphEdges();
paintFlow({{ ...view, graph: {{ ...view.graph, nodes: twoNodes, edges: recipEdges }} }});
const twoRecip = verifyGraphEdges();

return {{ full, hover4, adjOnly, withSkip, twoFwd, twoRecip }};
"##
        ),
    );

    assert_eq!(r["full"]["violations"], json!([]), "diamond + skip + backward cycle had node/viewBox collisions: {r}");
    assert_eq!(r["adjOnly"]["violations"], json!([]), "adjacent-only diamond had collisions: {r}");
    assert_eq!(r["withSkip"]["violations"], json!([]), "diamond + skip had collisions: {r}");
    assert_eq!(r["twoFwd"]["violations"], json!([]), "two-card forward had collisions: {r}");
    assert_eq!(r["twoRecip"]["violations"], json!([]), "two-card reciprocal had collisions: {r}");

    let rects = &r["full"]["rects"];
    let edges = r["full"]["edgeMeta"].as_array().unwrap();
    let find_e = |to: &str, from: &str| {
        edges
            .iter()
            .find(|e| e["to"] == to && e["from"] == from)
            .unwrap_or_else(|| panic!("missing {to}->{from}: {edges:?}"))
    };

    // Adjacent edges keep single cubic curves (no routed L segments).
    for (to, from) in [
        ("acme/widgets#1", "acme/widgets#2"),
        ("acme/widgets#1", "acme/widgets#3"),
        ("acme/widgets#2", "acme/widgets#4"),
        ("acme/widgets#3", "acme/widgets#4"),
    ] {
        let e = find_e(to, from);
        assert_eq!(e["routed"], false, "adjacent edge {to}->{from} should keep cubic curve: {e}");
        assert_eq!(e["marker"], "url(#gm-base)", "{e}");
    }

    // Multi-column skip edge A(#1) -> D(#4) routes through top gutter above intermediate B(#2), ending at D's left border.
    let skip = find_e("acme/widgets#1", "acme/widgets#4");
    assert_eq!(skip["routed"], true, "multi-column skip edge must route through gutter: {skip}");
    assert_eq!(skip["cls"], "ge src-body", "{skip}");
    assert_eq!(skip["marker"], "url(#gm-body)", "{skip}");
    let skip_bus_y = skip["horizYs"][0].as_f64().unwrap();
    let b_y = rects["acme/widgets#2"]["y"].as_f64().unwrap();
    assert!(skip_bus_y < b_y - 2.0, "skip edge bus y={skip_bus_y} should clear intermediate node B top y={b_y}");
    let d_x = rects["acme/widgets#4"]["x"].as_f64().unwrap();
    assert!(
        (skip["end"][0].as_f64().unwrap() - (d_x - 2.0)).abs() < 0.05,
        "skip edge must land at D left edge: {skip}"
    );

    // Backward cycle edge D(#4) -> A(#1) leaves D's facing left border, routes through the row gutter between B and C,
    // and lands on A's facing right border without needing left-gutter growth.
    let back = find_e("acme/widgets#4", "acme/widgets#1");
    assert_eq!(back["routed"], true, "backward cycle edge must route through gutters: {back}");
    assert_eq!(back["cls"], "ge", "{back}");
    assert_eq!(back["marker"], "url(#gm-base)", "{back}");
    let back_bus_y = back["horizYs"][0].as_f64().unwrap();
    let b_bottom = b_y + rects["acme/widgets#2"]["h"].as_f64().unwrap();
    let c_y = rects["acme/widgets#3"]["y"].as_f64().unwrap();
    assert!(
        back_bus_y > b_bottom + 2.0 && back_bus_y < c_y - 2.0,
        "backward edge bus y={back_bus_y} should route inside row gutter ({b_bottom}..{c_y})"
    );
    let a_right = rects["acme/widgets#1"]["x"].as_f64().unwrap() + rects["acme/widgets#1"]["w"].as_f64().unwrap();
    assert!(
        (back["start"][0].as_f64().unwrap() - d_x).abs() < 0.05,
        "backward edge must leave D facing left border: {back}"
    );
    assert!(
        (back["end"][0].as_f64().unwrap() - (a_right + 2.0)).abs() < 0.05,
        "backward edge must land at A facing right border: {back}"
    );

    // Hover tracing on #4 keeps upstream/downstream classes and markers on routed edges.
    let h4 = r["hover4"].as_array().unwrap();
    assert!(h4.contains(&json!(["acme/widgets#1->acme/widgets#4", "ge src-body up", "url(#gm-up)"])), "{h4:?}");
    assert!(h4.contains(&json!(["acme/widgets#4->acme/widgets#1", "ge down", "url(#gm-down)"])), "{h4:?}");

    // Minimal gutter growth: left margin and SVG width stay unchanged across all three diamond variants;
    // only horizontal gutters used by routed edges expand.
    assert_eq!(r["adjOnly"]["rects"]["acme/widgets#1"]["x"], json!(10), "{r}");
    assert_eq!(r["withSkip"]["rects"]["acme/widgets#1"]["x"], json!(10), "{r}");
    assert_eq!(r["full"]["rects"]["acme/widgets#1"]["x"], json!(10), "{r}");
    assert_eq!(r["adjOnly"]["w"], r["full"]["w"], "facing-port routing needs no extra SVG width: {r}");
    assert!(
        r["adjOnly"]["h"].as_f64().unwrap() < r["withSkip"]["h"].as_f64().unwrap()
            && r["withSkip"]["h"].as_f64().unwrap() < r["full"]["h"].as_f64().unwrap(),
        "gutters should grow only as routed edges require: adj={} skip={} full={}",
        r["adjOnly"]["h"],
        r["withSkip"]["h"],
        r["full"]["h"]
    );

    // Adjacent two-card reciprocal cycle stays within the existing column gap (zero width/height growth) and separates paths.
    assert_eq!(
        (&r["twoFwd"]["w"], &r["twoFwd"]["h"]),
        (&r["twoRecip"]["w"], &r["twoRecip"]["h"]),
        "adding reverse edge between adjacent cards must not grow SVG: fwd={} recip={}",
        r["twoFwd"],
        r["twoRecip"]
    );
    let rec_edges = r["twoRecip"]["edgeMeta"].as_array().unwrap();
    assert_eq!(rec_edges.len(), 2, "{rec_edges:?}");
    assert_eq!((&rec_edges[0]["routed"], &rec_edges[1]["routed"]), (&json!(false), &json!(false)), "{rec_edges:?}");
    let mid_dy = (rec_edges[0]["mid"][1].as_f64().unwrap() - rec_edges[1]["mid"][1].as_f64().unwrap()).abs();
    assert!(mid_dy >= 10.0, "adjacent reciprocal curves must separate cleanly inside the gap: {rec_edges:?}");
}

#[tokio::test]
async fn graph_routed_parallel_and_cross_lane_edges_spread_tracks_and_keep_kinds() {
    let h = flowing(4);
    for n in 1u64..=3 {
        issue(&h, REPO, n, &[FLOW, "track: alpha"], n as u32);
    }
    for n in 4u64..=6 {
        issue(&h, REPO, n, &[FLOW, "track: beta"], n as u32);
    }
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    h.github.set_blockers(REPO, 3, &[(REPO, 2)]);
    h.github.set_blockers(REPO, 5, &[(REPO, 4)]);
    h.github.set_blockers(REPO, 6, &[(REPO, 5)]);

    let (html, st, view) = panel_page(h).await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
{GRAPH_GEOM}
// Inject all 5 edge kinds sharing the top gutter (A#1 -> C#3), cross-lane forward (#1 -> #6) and backward (#6 -> #1)
// sharing the inter-lane gutter, and same-column reciprocal codeDep (#2 <-> #5).
const extraEdges = [
  {{ from: "acme/widgets#3", to: "acme/widgets#1", kind: "blockedBy", source: "github" }},
  {{ from: "acme/widgets#3", to: "acme/widgets#1", kind: "parent", source: "body" }},
  {{ from: "acme/widgets#3", to: "acme/widgets#1", kind: "prStack", source: "git", branch: "feat/3", baseBranch: "feat/1", pr: 30, basePr: 10 }},
  {{ from: "acme/widgets#3", to: "acme/widgets#1", kind: "fileConflict", source: "code", files: ["src/board.html"] }},
  {{ from: "acme/widgets#3", to: "acme/widgets#1", kind: "codeDep", source: "code", modules: ["src/c.rs -> src/a.rs"] }},
  {{ from: "acme/widgets#6", to: "acme/widgets#1", kind: "blockedBy", source: "github" }},
  {{ from: "acme/widgets#1", to: "acme/widgets#6", kind: "codeDep", source: "code", modules: ["src/a.rs -> src/f.rs"] }},
  {{ from: "acme/widgets#5", to: "acme/widgets#2", kind: "codeDep", source: "code", modules: ["src/e.rs -> src/b.rs"] }},
  {{ from: "acme/widgets#2", to: "acme/widgets#5", kind: "codeDep", source: "code", modules: ["src/b.rs -> src/e.rs"] }},
];
const customView = {{ ...view, graph: {{ ...view.graph, edges: [...view.graph.edges, ...extraEdges] }} }};
fetchReply = (url) => url === "/api/flow" ? reply(200, customView) : new Promise(() => {{}});
emitState(base);
await tick();
selectTab("graph");
return verifyGraphEdges();
"##
        ),
    );

    assert_eq!(r["violations"], json!([]), "parallel + cross-lane + same-col edges had collisions: {r}");
    let all = r["edgeMeta"].as_array().unwrap();

    // All 5 parallel #1 -> #3 routed edges share the top gutter on 5 distinct Y tracks and keep their styles/markers/tooltips.
    let par13: Vec<&Value> =
        all.iter().filter(|e| e["to"] == "acme/widgets#1" && e["from"] == "acme/widgets#3").collect();
    assert_eq!(par13.len(), 5, "{par13:?}");
    let mut par_ys: Vec<f64> = par13.iter().map(|e| e["horizYs"][0].as_f64().unwrap()).collect();
    par_ys.sort_by(|a, b| a.total_cmp(b));
    for pair in par_ys.windows(2) {
        assert!(pair[1] - pair[0] >= 7.5, "parallel routed tracks must be separated: {par_ys:?}");
    }
    let by_kind = |k: &str| par13.iter().find(|e| e["kind"] == k).unwrap();
    assert_eq!(
        (&by_kind("blockedBy")["cls"], &by_kind("blockedBy")["marker"]),
        (&json!("ge"), &json!("url(#gm-base)"))
    );
    assert_eq!((&by_kind("parent")["cls"], &by_kind("parent")["marker"]), (&json!("ge par src-body"), &Value::Null));
    assert_eq!(
        (&by_kind("prStack")["cls"], &by_kind("prStack")["marker"]),
        (&json!("ge stack src-git"), &json!("url(#gm-git)"))
    );
    assert!(by_kind("prStack")["title"].as_str().unwrap().contains("feat/3 (PR #30) on feat/1 (PR #10)"));
    assert_eq!(
        (&by_kind("fileConflict")["cls"], &by_kind("fileConflict")["marker"]),
        (&json!("ge conflict src-code off"), &Value::Null)
    );
    assert!(by_kind("fileConflict")["title"].as_str().unwrap().contains("src/board.html"));
    assert_eq!(
        (&by_kind("codeDep")["cls"], &by_kind("codeDep")["marker"]),
        (&json!("ge codedep src-code off"), &json!("url(#gm-code)"))
    );
    assert!(by_kind("codeDep")["title"].as_str().unwrap().contains("src/c.rs -> src/a.rs"));

    // Cross-lane forward (#1 -> #6) and backward (#6 -> #1) route inside the inter-lane gutter on distinct Y tracks.
    let lanes = r["laneRects"].as_array().unwrap();
    let lane0_bot = lanes[0]["y"].as_f64().unwrap() + lanes[0]["h"].as_f64().unwrap();
    let lane1_top = lanes[1]["y"].as_f64().unwrap();
    let xl_fwd = all.iter().find(|e| e["to"] == "acme/widgets#1" && e["from"] == "acme/widgets#6").unwrap();
    let xl_back = all.iter().find(|e| e["to"] == "acme/widgets#6" && e["from"] == "acme/widgets#1").unwrap();
    let yf = xl_fwd["horizYs"][0].as_f64().unwrap();
    let yb = xl_back["horizYs"][0].as_f64().unwrap();
    assert!(
        yf > lane0_bot && yf < lane1_top,
        "cross-lane forward y={yf} must sit in inter-lane gutter ({lane0_bot}..{lane1_top})"
    );
    assert!(
        yb > lane0_bot && yb < lane1_top,
        "cross-lane backward y={yb} must sit in inter-lane gutter ({lane0_bot}..{lane1_top})"
    );
    assert!((yf - yb).abs() >= 7.5, "overlapping cross-lane edges must get distinct tracks: {yf} vs {yb}");

    // Same-column reciprocal codeDep (#2 <-> #5) keep distinct cubic bend X coordinates.
    let sc25 = all.iter().find(|e| e["to"] == "acme/widgets#2" && e["from"] == "acme/widgets#5").unwrap();
    let sc52 = all.iter().find(|e| e["to"] == "acme/widgets#5" && e["from"] == "acme/widgets#2").unwrap();
    let bend_x = |d: &str| d.split('C').nth(1).unwrap().split_whitespace().next().unwrap().to_string();
    assert_ne!(
        bend_x(sc25["d"].as_str().unwrap()),
        bend_x(sc52["d"].as_str().unwrap()),
        "same-column reciprocal curves must keep distinct bend X: {sc25} vs {sc52}"
    );
}

fn graph_node<'a>(res: &'a Value, id: &str) -> &'a Value {
    res["flow"]["graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .unwrap_or_else(|| panic!("no node {id} in {res}"))
}

fn gh_labels(h: &H, repo: &str, number: u64) -> Vec<String> {
    labels_of(&h.github.issue(repo, number).unwrap())
}

fn labels_of(issue: &Value) -> Vec<String> {
    issue["labels"]["nodes"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap().to_string()).collect()
}

fn queue_ids(res: &Value) -> Vec<String> {
    labels(&res["flow"]["queue"])
}

#[tokio::test]
async fn board_flow_opt_in_toggles_the_label_and_refreshes_the_ready_queue() {
    let h = flowing(4);
    issue(&h, REPO, 1, &["area: core"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.close_issue(REPO, 2);
    issue(&h, REPO, 3, &[FLOW, "blocked: external"], 3);
    issue(&h, REPO, 4, &[FLOW], 4);
    h.github.add_repo("acme/other");
    issue(&h, "acme/other", 5, &[], 5);
    ticket(&h, "t-4", "widgets#4").await;
    let s = crate::board::start(h).await;
    let post = |body: Value| {
        let http = s.http.clone();
        let url = format!("{}/api/flow/opt-in", s.base);
        let origin = s.base.clone();
        let csrf = s.csrf().to_string();
        async move {
            let r =
                http.post(url).header("Origin", origin).header("X-Inspan-CSRF", csrf).json(&body).send().await.unwrap();
            let st = r.status().as_u16();
            let v: Value = r.json().await.unwrap();
            (st, v)
        }
    };

    let no_csrf = s
        .http
        .post(format!("{}/api/flow/opt-in", s.base))
        .header("Origin", &s.base)
        .json(&json!({"issue": "acme/widgets#1", "on": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);
    assert_eq!(post(json!({"issue": "acme/widgets#1"})).await.0, 400);
    assert_eq!(post(json!({"issue": "acme/widgets#1", "on": true, "label": "x"})).await.0, 400);
    assert_eq!(post(json!({"issue": "not an issue", "on": true})).await.0, 400);

    let before = graph(&s.h).await;
    let n1 = node(&before, "acme/widgets#1");
    assert_eq!(n1["optIn"], json!({"on": false, "inFlow": false}), "{n1}");
    assert_eq!(node(&before, "acme/widgets#4")["optIn"]["locked"], "A ticket is running for this issue");
    assert_eq!(node(&before, "acme/widgets#3")["optIn"]["locked"], "External issues wait on work outside the flow");

    let writes = |h: &H| {
        h.github
            .operations()
            .into_iter()
            .filter(|o| o == "addLabelsToLabelable" || o == "removeLabelsFromLabelable" || o == "createLabel")
            .count()
    };

    let (st, on) = post(json!({"issue": "acme/widgets#1", "on": true})).await;
    assert_eq!(st, 200, "{on}");
    assert_eq!(on["ok"], true, "{on}");
    assert_eq!(on["status"], "added", "{on}");
    assert_eq!(on["label"], FLOW, "{on}");
    assert!(gh_labels(&s.h, REPO, 1).contains(&FLOW.to_string()), "label added on GitHub");
    assert!(gh_labels(&s.h, REPO, 1).contains(&"area: core".to_string()), "other labels kept");
    assert!(queue_ids(&on).contains(&"widgets#1".to_string()), "unblocked issue goes straight into Ready: {on}");
    assert_eq!(graph_node(&on, "acme/widgets#1")["optIn"], json!({"on": true, "inFlow": true}));
    assert_eq!(graph_node(&on, "acme/widgets#1")["ready"], true);

    let after_on = writes(&s.h);
    let (st, again) = post(json!({"issue": "acme/widgets#1", "on": true})).await;
    assert_eq!(st, 200, "{again}");
    assert_eq!((again["ok"].clone(), again["status"].clone()), (json!(true), json!("unchanged")), "{again}");
    assert_eq!(writes(&s.h), after_on, "a repeat toggle on writes nothing");

    let (st, off) = post(json!({"issue": "acme/widgets#1", "on": false})).await;
    assert_eq!(st, 200, "{off}");
    assert_eq!((off["ok"].clone(), off["status"].clone()), (json!(true), json!("removed")), "{off}");
    assert!(!gh_labels(&s.h, REPO, 1).contains(&FLOW.to_string()), "label removed on GitHub");
    assert!(gh_labels(&s.h, REPO, 1).contains(&"area: core".to_string()), "other labels kept");
    assert!(!queue_ids(&off).contains(&"widgets#1".to_string()), "{off}");
    assert_eq!(graph_node(&off, "acme/widgets#1")["optIn"], json!({"on": false, "inFlow": false}));

    let after_off = writes(&s.h);
    let (_, again) = post(json!({"issue": "acme/widgets#1", "on": false})).await;
    assert_eq!((again["ok"].clone(), again["status"].clone()), (json!(true), json!("unchanged")), "{again}");
    assert_eq!(writes(&s.h), after_off, "a repeat toggle off writes nothing");

    for (issue, on, why) in [
        ("acme/widgets#2", false, "Closed issues stay out of the flow"),
        ("acme/widgets#3", false, "External issues wait on work outside the flow"),
        ("acme/widgets#4", false, "A ticket is running for this issue"),
        ("acme/other#5", true, "The flow does not cover this repository"),
    ] {
        let (st, res) = post(json!({"issue": issue, "on": on})).await;
        assert_eq!(st, 200, "{res}");
        assert_eq!(res["ok"], false, "{issue}: {res}");
        assert_eq!(res["status"], "refused", "{issue}: {res}");
        assert_eq!(res["error"], why, "{issue}: {res}");
    }
    assert_eq!(writes(&s.h), after_off, "refused toggles write nothing");
    assert!(gh_labels(&s.h, REPO, 3).contains(&FLOW.to_string()));
    assert!(gh_labels(&s.h, REPO, 4).contains(&FLOW.to_string()));
    assert!(!gh_labels(&s.h, "acme/other", 5).contains(&FLOW.to_string()));

    s.h.github.fault(
        Rule::on("addLabelsToLabelable").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")),
    );
    let (st, denied) = post(json!({"issue": "acme/widgets#1", "on": true})).await;
    assert_eq!(st, 200, "{denied}");
    assert_eq!(denied["ok"], false, "{denied}");
    assert_eq!(denied["status"], "error", "{denied}");
    assert_eq!(denied["permission"], true, "{denied}");
    assert_eq!(denied["error"], "Resource not accessible by integration", "{denied}");
    assert!(!gh_labels(&s.h, REPO, 1).contains(&FLOW.to_string()));
    assert!(denied["flow"]["graph"].is_object(), "a failed toggle still refreshes the graph: {denied}");
    s.h.github.clear_faults();

    let (_, on) = post(json!({"issue": "acme/widgets#1", "on": true})).await;
    assert_eq!(on["status"], "added", "{on}");
    s.h.github.fault(Rule::on("removeLabelsFromLabelable").fail(Failure::refused("label removal refused")));
    let (_, stuck) = post(json!({"issue": "acme/widgets#1", "on": false})).await;
    assert_eq!((stuck["ok"].clone(), stuck["status"].clone()), (json!(false), json!("error")), "{stuck}");
    assert_eq!(stuck["error"], "label removal refused", "{stuck}");
    assert!(gh_labels(&s.h, REPO, 1).contains(&FLOW.to_string()));
}

#[tokio::test]
async fn board_flow_opt_in_needs_an_opt_in_label() {
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO], "optIn": {"milestone": "v1"}, "maxTickets": 2}}));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.github.add_repo(REPO);
    issue(&h, REPO, 1, &[], 1);
    let g = graph(&h).await;
    assert_eq!(node(&g, "acme/widgets#1")["optIn"]["locked"], "flow.optIn sets no label to toggle");
    let s = crate::board::start(h).await;
    let r = s
        .http
        .post(format!("{}/api/flow/opt-in", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"issue": "acme/widgets#1", "on": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let body: Value = r.json().await.unwrap();
    assert!(body["error"].as_str().unwrap().contains("flow.optIn.label is not set"), "{body}");
}

#[tokio::test]
async fn with_no_opt_in_filter_graph_nodes_carry_no_opt_in_state() {
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO], "maxTickets": 2}}));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.github.add_repo(REPO);
    issue(&h, REPO, 1, &[], 1);
    let g = graph(&h).await;
    assert!(node(&g, "acme/widgets#1").get("optIn").is_none(), "{g}");
}

#[tokio::test]
async fn the_inspector_switch_toggles_flow_opt_in_and_marks_opted_out_nodes() {
    let (html, st, view) = graph_page().await;
    let r = panel(
        &html,
        &st,
        &view,
        &format!(
            r##"{GRAPH}
const after = JSON.parse(JSON.stringify(view));
const n5 = after.graph.nodes.find((n) => n.id === "acme/widgets#5");
n5.optIn = {{ on: true, inFlow: true }};
n5.ready = true;
n5.flowList = "queue";
n5.labels = ["flow"];
after.queue.push({{ ...after.queue[0], number: 5, label: "widgets#5", url: "https://github.com/acme/widgets/issues/5", title: "Issue 5", priority: null, milestone: null, unblockedBy: [] }});
const reqs = [];
let deny = false;
fetchReply = (url, opts) => {{
  if (url === "/api/flow") return reply(200, view);
  if (url === "/api/flow/opt-in") {{
    const payload = JSON.parse(opts.body);
    reqs.push(payload);
    if (deny) return reply(200, {{ ok: false, issue: payload.issue, on: payload.on, label: "flow", status: "error", error: "Resource not accessible by integration", permission: true, labels: [], errors: [], flow: after }});
    return reply(200, {{ ok: true, issue: payload.issue, on: payload.on, label: "flow", status: "added", labels: [], errors: [], flow: after }});
  }}
  return new Promise(() => {{}});
}};
emitState(base);
await tick();
selectTab("graph");
const tag = (id) => !part(btn(id), "optout").hidden;
const marked = {{ n1: [btn("acme/widgets#1").classList.contains("optout"), tag("acme/widgets#1")],
  n5: [btn("acme/widgets#5").classList.contains("optout"), tag("acme/widgets#5")],
  n6: tag("acme/widgets#6"), label5: btn("acme/widgets#5").getAttribute("aria-label") }};
const sw = () => q("#drawer [data-optin]");
btn("acme/widgets#5").dispatch("click");
const open5 = {{ shown: !dp("optin").hidden, checked: !!sw().checked, disabled: sw().disabled, why: dp("optin-why").hidden }};
sw().checked = true;
sw().dispatch("change");
await tick();
const toggled = {{ msg: dp("optin-msg").textContent, ok: dp("optin-msg").classList.contains("ok"), checked: !!sw().checked,
  tag: tag("acme/widgets#5"), queue: document.querySelectorAll("#flow-q li").map((li) => li.querySelector(".tl").textContent) }};
deny = true;
sw().checked = false;
sw().dispatch("change");
await tick();
const denied = {{ msg: dp("optin-msg").textContent, err: dp("optin-msg").classList.contains("err"), invalid: sw().getAttribute("aria-invalid"), checked: !!sw().checked }};
btn("acme/widgets#6").dispatch("click");
const running = {{ kind: q("#drawer").getAttribute("data-kind"), shown: !dp("optin").hidden, disabled: sw().disabled, why: dp("optin-why").textContent, msg: dp("optin-msg").hidden }};
btn("acme/widgets#3").dispatch("click");
const closed = {{ shown: !dp("optin").hidden, disabled: sw().disabled, why: dp("optin-why").textContent }};
return {{ marked, open5, toggled, denied, running, closed, reqs }};
"##
        ),
    );
    assert_eq!(r["marked"]["n1"], json!([false, false]), "an opted-in issue is not marked: {r}");
    assert_eq!(r["marked"]["n5"], json!([true, true]), "an opted-out issue is marked: {r}");
    assert_eq!(r["marked"]["n6"], true, "a ticket on an unlabelled issue still reads as outside the flow: {r}");
    assert!(r["marked"]["label5"].as_str().unwrap().contains("not in the flow"), "{r}");
    assert_eq!(r["open5"], json!({"shown": true, "checked": false, "disabled": false, "why": true}), "{r}");
    assert_eq!(r["reqs"][0], json!({"issue": "acme/widgets#5", "on": true}), "{r}");
    let t = &r["toggled"];
    assert_eq!(
        (&t["msg"], &t["ok"], &t["checked"], &t["tag"]),
        (&json!("Added “flow” on GitHub."), &json!(true), &json!(true), &json!(false)),
        "{r}"
    );
    assert!(t["queue"].as_array().unwrap().contains(&json!("widgets#5")), "the Ready queue refreshes at once: {r}");
    assert_eq!(r["reqs"][1], json!({"issue": "acme/widgets#5", "on": false}), "{r}");
    assert_eq!(
        r["denied"],
        json!({"msg": "[permission] Resource not accessible by integration", "err": true, "invalid": "true", "checked": true}),
        "a GitHub error shows on the control and the label stays on: {r}"
    );
    assert_eq!(
        r["running"],
        json!({"kind": "ticket", "shown": true, "disabled": true, "why": "A ticket is running for this issue.", "msg": true}),
        "{r}"
    );
    assert_eq!(
        r["closed"],
        json!({"shown": true, "disabled": true, "why": "Closed issues stay out of the flow."}),
        "{r}"
    );
}

const LANE: &str = "track: alpha";

fn titles(h: &H) -> Vec<String> {
    h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect()
}

fn diamond(h: &H) {
    for n in 1..=4 {
        issue(h, REPO, n, &[LANE], n as u32);
    }
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    h.github.set_blockers(REPO, 3, &[(REPO, 1)]);
    h.github.set_blockers(REPO, 4, &[(REPO, 2), (REPO, 3)]);
}

async fn finish(h: &H, n: u64) {
    let launched = h.fake.launched();
    let idx = launched
        .iter()
        .position(|l| l["title"].as_str().unwrap().starts_with(&format!("widgets#{n}:")))
        .unwrap_or_else(|| panic!("widgets#{n} never launched: {launched:?}"));
    let thread = format!("launch:{}", idx + 1);
    h.wf(&thread, "join", json!({"parent": BOARD, "label": format!("widgets#{n}"), "role": "ticket"})).await;
    h.github.close_issue(REPO, n);
    h.wf(&thread, "send", json!({"kind": "handoff", "body": "merged"})).await;
}

fn entry_labels(list: &Value) -> Vec<String> {
    labels(list)
}

#[tokio::test]
async fn a_lane_run_launches_a_diamond_in_dependency_order_with_no_further_clicks() {
    let h = flowing(2);
    diamond(&h);

    let p = result(&h.exec("async () => wf.flow.preview({ lane: 'alpha' })").await);
    assert_eq!(p["slots"], 2);
    assert_eq!(p["free"], 2);
    assert_eq!(entry_labels(&p["optIn"]), ["widgets#1", "widgets#2", "widgets#3", "widgets#4"]);
    assert_eq!(entry_labels(&p["start"]), ["widgets#1"]);
    assert_eq!(entry_labels(&p["wait"]), ["widgets#2", "widgets#3", "widgets#4"]);
    assert_eq!(p["wait"][2]["on"], json!(["widgets#2", "widgets#3"]));
    assert_eq!(p["skipped"], json!([]));
    assert!(h.fake.launched().is_empty());
    assert!(gh_labels(&h, REPO, 1).iter().all(|l| l != FLOW));

    let r = result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert_eq!(r["run"]["id"], "run-1");
    assert_eq!(r["run"]["state"], "active");
    for n in 1..=4 {
        assert!(gh_labels(&h, REPO, n).iter().any(|l| l == FLOW), "widgets#{n} was not opted in");
    }
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);
    assert!(flow_cards(&h).is_empty(), "a run launches even with flow.launch ask");

    finish(&h, 1).await;
    assert_eq!(titles(&h), ["widgets#1: Issue 1", "widgets#2: Issue 2", "widgets#3: Issue 3"]);
    finish(&h, 2).await;
    assert_eq!(titles(&h).len(), 3, "widgets#4 still waits on widgets#3");
    finish(&h, 3).await;
    assert_eq!(titles(&h).last().unwrap(), "widgets#4: Issue 4");
    assert!(flow_cards(&h).is_empty());

    let f = flow(&h).await;
    let run = &f["runs"][0];
    assert_eq!(
        run["progress"],
        json!({"total": 4, "running": 1, "blocked": 0, "ready": 0, "waiting": 0, "skipped": 0, "done": 3})
    );
    finish(&h, 4).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done");
    assert_eq!(titles(&h).len(), 4);
}

#[tokio::test]
async fn the_preview_lists_what_a_run_launches_and_what_it_skips() {
    let h = flowing(3);
    issue(&h, REPO, 1, &[LANE, "priority: low"], 1);
    issue(&h, REPO, 2, &[LANE, FLOW, "priority: high"], 2);
    issue(&h, REPO, 3, &[LANE], 3);
    issue(&h, REPO, 4, &[LANE, "blocked: external"], 4);
    issue(&h, REPO, 5, &[LANE], 5);
    issue(&h, REPO, 6, &[LANE], 6);
    issue(&h, REPO, 7, &[LANE], 7);
    issue(&h, REPO, 8, &[LANE], 8);
    issue(&h, REPO, 9, &["track: beta"], 9);
    h.github.set_blockers(REPO, 5, &[(REPO, 6)]);
    h.github.set_blockers(REPO, 6, &[(REPO, 5)]);
    h.github.set_blockers(REPO, 8, &[(REPO, 9)]);
    ticket(&h, "mcp:t7", "widgets#7").await;
    ticket(&h, "mcp:other", "tools#40").await;

    let p = result(&h.exec("async () => wf.flow.preview({ lane: 'alpha', slots: 2 })").await);

    assert_eq!(p["slots"], 2);
    assert_eq!(entry_labels(&p["start"]), ["widgets#2", "widgets#1"]);
    assert_eq!(entry_labels(&p["wait"]), ["widgets#3", "widgets#8"]);
    assert_eq!(p["wait"][0]["why"], "Waits for a free run slot");
    assert_eq!(p["wait"][1]["on"], json!(["widgets#9"]));
    assert_eq!(p["wait"][1]["why"], "Waits on widgets#9 (some outside this run)");
    let skipped: Vec<(String, String)> = p["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["label"].as_str().unwrap().to_string(), e["reason"].as_str().unwrap().to_string()))
        .collect();
    assert_eq!(
        skipped,
        [
            ("widgets#4".to_string(), "external".to_string()),
            ("widgets#5".to_string(), "cycle".to_string()),
            ("widgets#6".to_string(), "cycle".to_string()),
            ("widgets#7".to_string(), "running".to_string()),
        ]
    );
    assert_eq!(entry_labels(&p["optIn"]), ["widgets#1", "widgets#3", "widgets#8"]);

    let r = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 2 })").await);

    let launched: Vec<String> =
        r["pick"]["picked"].as_array().unwrap().iter().map(|v| v["label"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched, entry_labels(&p["start"]));
    assert_eq!(titles(&h), ["widgets#2: Issue 2", "widgets#1: Issue 1"]);
    assert_eq!(r["pick"]["picked"][0]["run"], "run-1");
    let members: Vec<String> =
        r["run"]["members"].as_array().unwrap().iter().map(|m| m["label"].as_str().unwrap().to_string()).collect();
    assert_eq!(members, ["widgets#1", "widgets#2", "widgets#3", "widgets#8"]);
    assert_eq!(r["run"]["optedIn"], json!(["acme/widgets#1", "acme/widgets#3", "acme/widgets#8"]));
}

#[tokio::test]
async fn a_run_never_launches_past_the_global_ticket_cap() {
    let h = capped(2, 2, "ask");
    for n in 1..=3 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    ticket(&h, "mcp:other", "tools#40").await;

    let p = result(&h.exec("async () => wf.flow.preview({ lane: 'alpha', slots: 2 })").await);
    assert_eq!(p["free"], 1);
    assert_eq!(entry_labels(&p["start"]), ["widgets#1"]);

    result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 2 })").await);
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);
    reconcile(&h).await;
    assert_eq!(titles(&h).len(), 1);
}

#[tokio::test]
async fn an_epic_run_takes_the_epics_sub_issues() {
    let h = flowing(2);
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 11, &[], 2);
    issue(&h, REPO, 12, &[], 3);
    issue(&h, REPO, 13, &[], 4);
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 10));
    h.github.set_blockers(REPO, 12, &[(REPO, 11)]);

    let p = result(&h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#10' })").await);

    assert_eq!(p["target"], json!({"kind": "epic", "epic": "acme/widgets#10"}));
    assert_eq!(entry_labels(&p["start"]), ["widgets#11"]);
    assert_eq!(entry_labels(&p["wait"]), ["widgets#12"]);
    let lone = h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#13' })").await;
    assert!(err_text(&lone).contains("widgets#13 has no sub-issues to run"), "{}", err_text(&lone));
    let both = h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#10', lane: 'x' })").await;
    assert!(err_text(&both).contains("exactly one of lane or epic"), "{}", err_text(&both));
}

#[tokio::test]
async fn a_run_survives_a_restart() {
    let mut h = flowing(1);
    diamond(&h);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await);
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);

    h.reopen();

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["id"], "run-1");
    assert_eq!(runs[0]["state"], "active");
    assert_eq!(runs[0]["target"], json!({"kind": "lane", "lane": "alpha"}));
    finish(&h, 1).await;
    assert_eq!(titles(&h), ["widgets#1: Issue 1", "widgets#2: Issue 2"]);
    assert!(flow_cards(&h).is_empty());
}

#[tokio::test]
async fn pausing_a_run_from_the_board_stops_launches_until_it_resumes() {
    let h = flowing(1);
    for n in 1..=2 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let post = |path: &'static str, body: Value| s.post(path, body, Some(&csrf), Some(&s.base));

    let bad = post("/api/flow/runs/preview", json!({"lane": "alpha", "slot": 1})).await;
    assert_eq!(bad.status(), 400);
    let p: Value = post("/api/flow/runs/preview", json!({"lane": "alpha"})).await.json().await.unwrap();
    assert_eq!(entry_labels(&p["start"]), ["widgets#1"]);
    let started = post("/api/flow/runs", json!({"lane": "alpha"})).await;
    assert_eq!(started.status(), 200);
    assert_eq!(titles(&s.h), ["widgets#1: Issue 1"]);

    let paused = post("/api/flow/runs/run-1/pause", json!({})).await;
    assert_eq!(paused.status(), 200);
    let paused: Value = paused.json().await.unwrap();
    assert_eq!(paused["run"]["state"], "paused");
    assert_eq!(post("/api/flow/runs/run-1/pause", json!({})).await.status(), 400);
    assert_eq!(post("/api/flow/runs/run-9/pause", json!({})).await.status(), 404);
    assert_eq!(post("/api/flow/runs/run-1/explode", json!({})).await.status(), 404);

    finish(&s.h, 1).await;
    reconcile(&s.h).await;
    assert_eq!(titles(&s.h).len(), 1, "a paused run launches nothing");
    assert!(flow_cards(&s.h).is_empty(), "a paused run's issues raise no launch cards");
    let runs = s.get("/api/flow/runs").await;
    assert_eq!(runs["runs"][0]["state"], "paused");
    assert_eq!(runs["runs"][0]["progress"]["ready"], 1);

    let resumed: Value = post("/api/flow/runs/run-1/resume", json!({})).await.json().await.unwrap();
    assert_eq!(resumed["run"]["state"], "active");
    assert_eq!(titles(&s.h), ["widgets#1: Issue 1", "widgets#2: Issue 2"]);
    assert_eq!(s.get("/api/flow").await["runs"][0]["id"], "run-1");
}

#[tokio::test]
async fn cancelling_a_run_opts_its_waiting_issues_back_out_and_leaves_tickets_alone() {
    let h = flowing_with(1, "auto");
    for n in 1..=2 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;

    let r = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert_eq!(r["run"]["state"], "cancelled");
    let out: Vec<(String, String)> = r["optOut"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| (o["issue"].as_str().unwrap().to_string(), o["status"].as_str().unwrap().to_string()))
        .collect();
    assert_eq!(
        out,
        [("acme/widgets#1".to_string(), "refused".to_string()), ("acme/widgets#2".to_string(), "removed".to_string())]
    );
    assert!(gh_labels(&h, REPO, 1).iter().any(|l| l == FLOW));
    assert!(gh_labels(&h, REPO, 2).iter().all(|l| l != FLOW));
    finish(&h, 1).await;
    assert_eq!(titles(&h).len(), 1, "a cancelled run launches nothing more");
    let again = h.exec("async () => wf.flow.resume({ run: 'run-1' })").await;
    assert!(err_text(&again).contains("run-1 is cancelled, so it cannot be resumed"), "{}", err_text(&again));
}

#[tokio::test]
async fn a_preview_counts_the_slots_an_older_run_takes_first() {
    let h = capped(2, 2, "ask");
    issue(&h, REPO, 1, &[LANE], 1);
    issue(&h, REPO, 2, &[LANE], 2);
    issue(&h, REPO, 3, &["track: other"], 3);
    issue(&h, REPO, 5, &["track: beta"], 5);
    h.github.set_blockers(REPO, 2, &[(REPO, 3)]);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);
    h.github.close_issue(REPO, 3);

    let p = result(&h.exec("async () => wf.flow.preview({ lane: 'beta' })").await);

    assert_eq!(p["free"], 0);
    assert_eq!(p["start"], json!([]));
    assert_eq!(entry_labels(&p["wait"]), ["widgets#5"]);
    let r = result(&h.exec("async () => wf.flow.start({ lane: 'beta' })").await);
    assert_eq!(r["pick"]["picked"][0]["run"], "run-1");
    assert_eq!(titles(&h), ["widgets#1: Issue 1", "widgets#2: Issue 2"]);
}

#[tokio::test]
async fn cancel_removes_the_runs_own_label_after_the_config_drops_it() {
    let mut h = flowing(1);
    issue(&h, REPO, 1, &[LANE], 1);
    issue(&h, REPO, 2, &[LANE], 2);
    issue(&h, REPO, 9, &["track: beta"], 9);
    h.github.set_blockers(REPO, 2, &[(REPO, 9)]);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert!(gh_labels(&h, REPO, 2).iter().any(|l| l == FLOW));
    h.config = Config::from_value(json!({
        "flow": {"repos": [REPO, TOOLS], "optIn": {"milestone": "v1"}, "maxTickets": 1, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();

    let r = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(gh_labels(&h, REPO, 2).iter().all(|l| l != FLOW), "{r}");
    assert!(gh_labels(&h, REPO, 1).iter().any(|l| l == FLOW), "widgets#1 has a launch, so its label stays");
    assert_eq!(r["run"]["optedIn"], json!([]));
}

#[tokio::test]
async fn a_crash_at_any_write_of_a_start_leaves_every_label_it_added_removable() {
    use futures_util::FutureExt;
    let clean = flowing(1);
    diamond(&clean);
    let before = clean.app.store.writes();
    clean.app.wf.dispatch("flow.start", None, json!({"lane": "alpha"})).await.unwrap();
    let writes = clean.app.store.writes() - before;
    assert!(writes > 4, "a start writes {writes} times");

    for k in 1..=writes {
        let mut h = flowing(1);
        diamond(&h);
        h.app.store.set_fault(Some(h.app.store.writes() + k));
        let start = h.app.wf.dispatch("flow.start", None, json!({"lane": "alpha"}));
        assert!(
            std::panic::AssertUnwindSafe(start).catch_unwind().await.is_err(),
            "write {k} of {writes} did not crash"
        );
        h.reopen();
        let runs = h.app.wf.dispatch("flow.runs", None, json!({})).await.unwrap();
        if runs[0]["state"] == "paused" {
            let launched = h.fake.launched().len();
            reconcile(&h).await;
            assert_eq!(h.fake.launched().len(), launched, "a start cut short at write {k} launched a member");
        }
        if runs.as_array().is_some_and(|r| !r.is_empty()) {
            let _ = h.app.wf.dispatch("flow.cancel", None, json!({"run": "run-1"})).await;
        }
        let tickets = labels(&flow(&h).await["running"]);
        for n in 1..=4 {
            let label = format!("widgets#{n}");
            let flagged = gh_labels(&h, REPO, n).iter().any(|l| l == FLOW);
            assert!(
                !flagged || tickets.contains(&label),
                "a crash at start write {k} of {writes} left {label} labelled"
            );
        }
    }
}

#[tokio::test]
async fn a_paused_run_still_holds_its_issues_after_the_repo_is_renamed() {
    let h = flowing_with(1, "auto");
    for n in 1..=2 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    finish(&h, 1).await;
    let renamed = "acme/gizmos";
    h.github.add_repo(renamed);
    h.github.set_issue(renamed, h.github.issue(REPO, 2).unwrap());
    h.github.alias_repo(REPO, renamed);

    reconcile(&h).await;

    assert_eq!(titles(&h), ["widgets#1: Issue 1"], "a paused run's issue launched after the rename");
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["members"][1]["repo"], renamed);
    assert_eq!(runs[0]["members"][1]["status"], "ready");
}

#[tokio::test]
async fn an_epic_run_refuses_an_epic_with_more_sub_issues_than_one_read() {
    let h = flowing(1);
    issue(&h, REPO, 1000, &[], 1);
    for n in 1..=101 {
        issue(&h, REPO, n, &[], 2);
        h.github.set_parent(REPO, n, (REPO, 1000));
    }

    let p = h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#1000' })").await;

    assert!(err_text(&p).contains("widgets#1000 has more sub-issues than one GitHub read returns"), "{}", err_text(&p));
}

#[tokio::test]
async fn a_label_add_whose_response_was_lost_stays_owned_by_the_run() {
    let h = flowing(1);
    for n in 1..=2 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    h.github.fault(Rule::on("addLabelsToLabelable").call(1).fail_after_effect(Failure::down("connection reset")));

    let r = result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);

    assert_eq!(r["run"]["optedIn"], json!(["acme/widgets#1", "acme/widgets#2"]), "{r}");
    assert_eq!(r["run"]["members"].as_array().unwrap().len(), 2);
    let c = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert!(gh_labels(&h, REPO, 2).iter().all(|l| l != FLOW), "{c}");
}

fn run_counts(p: &Value) -> String {
    let c = |k: &str| p[k].as_u64().unwrap_or(0);
    let skipped = if c("skipped") > 0 { format!(" · {} skipped", c("skipped")) } else { String::new() };
    format!(
        "{} of {} done · {} running · {} ready · {} waiting{skipped}",
        c("done"),
        c("total"),
        c("running"),
        c("ready"),
        c("waiting")
    )
}

#[tokio::test]
async fn the_board_previews_starts_and_follows_a_lane_run_with_the_apis_own_answers() {
    let h = flowing(2);
    diamond(&h);
    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let post = |path: &'static str, body: Value| s.post(path, body, Some(&csrf), Some(&s.base));
    let html = s.http.get(format!("{}/", s.base)).send().await.unwrap().text().await.unwrap();
    let st = s.get("/api/state").await;
    let before = s.get("/api/flow").await;
    let two: Value = post("/api/flow/runs/preview", json!({"lane": "alpha", "slots": 2})).await.json().await.unwrap();
    let one: Value = post("/api/flow/runs/preview", json!({"lane": "alpha", "slots": 1})).await.json().await.unwrap();
    let started: Value = post("/api/flow/runs", json!({"lane": "alpha", "slots": 1})).await.json().await.unwrap();
    let after = s.get("/api/flow").await;
    finish(&s.h, 1).await;
    reconcile(&s.h).await;
    let later = s.get("/api/flow").await;
    assert_ne!(after["runs"][0]["progress"], later["runs"][0]["progress"], "the run moved on: {later}");

    let r = crate::board::run_page_async_with(
        &html,
        r#"globalThis.__storage = { "t3board.view": "queue" };"#,
        &format!(
            r##"async () => {{
{PANEL}
const base = {st};
let cur = {before};
const previews = {{ 2: {two}, 1: {one} }};
const started = {started};
fetchReply = (url, opts) => {{
  if (url === "/api/flow") return reply(200, cur);
  if (url === "/api/flow/runs/preview") return reply(200, previews[JSON.parse(opts.body).slots]);
  if (url === "/api/flow/runs") {{ cur = {after}; return reply(200, started); }}
  return new Promise(() => {{}});
}};
emitState(base);
await tick();
const dlg = q("#run-dlg");
const list = (k) => dlg.querySelectorAll('[data-part="' + k + '-l"] li').map((li) => li.querySelector(".tl").textContent);
const why = (k) => dlg.querySelectorAll('[data-part="' + k + '-l"] li').map((li) => (li.querySelector(".why") || {{ textContent: null }}).textContent);
const shown = (k) => !dlg.querySelector('[data-part="' + k + '"]').hidden;
const lane = document.querySelectorAll(".glrun").find((b) => b.getAttribute("aria-label") === "Launch lane alpha as a flow run");
lane.click();
await tick();
const first = {{ open: dlg.open, title: q("#run-h").textContent, slots: q("#run-slots").value, focus: document.activeElement.id,
  optin: list("optin"), start: list("start"), wait: list("wait"), waitWhy: why("wait"), skip: shown("skip") && list("skip"),
  go: q("#run-go").getAttribute("aria-disabled"), msg: q("#run-msg").textContent }};
const input = q("#run-slots");
input.value = "1";
input.dispatch("input");
const typing = q("#run-go").getAttribute("aria-disabled");
advance(300);
await tick();
const second = {{ start: list("start"), wait: list("wait"), note: q("#run-slots-note").textContent, go: q("#run-go").getAttribute("aria-disabled") }};
q("#run-go").click();
await tick();
advance(100);
await tick();
const row = () => q('#runs-l [data-run="run-1"]');
const panel = {{ open: dlg.open, focus: document.activeElement === lane, live: q("#live").textContent, shown: !q("#p-runs").hidden,
  state: row().getAttribute("data-state"), title: row().querySelector(".run-t").textContent, counts: row().querySelector("p.meta").textContent,
  bar: row().querySelector(".run-bar").getAttribute("aria-label"), acts: row().querySelectorAll("[data-act]").map((b) => b.textContent) }};
cur = {later};
loadFlow();
await tick();
const posts = fetches.filter((f) => f.url.startsWith("/api/flow/runs")).map((f) => [f.url, JSON.parse(f.body)]);
const reads = () => fetches.filter((f) => f.url === "/api/flow").length;
const readsBefore = reads();
emitState({{ ...base, cards: [...base.cards, {{ id: "b1", kind: "blocker", ticket: "launch:2", text: "pick", options: [] }}] }});
await tick();
const heldRefetch = reads() > readsBefore;
return {{ first, typing, second, panel, progressed: row().querySelector("p.meta").textContent, posts, heldRefetch }};
}}"##
        ),
    );

    assert_eq!(r["first"]["open"], true, "{r}");
    assert_eq!(r["first"]["title"], "Launch lane alpha", "{r}");
    assert_eq!(r["first"]["slots"], "2", "the slots default to flow.maxTickets: {r}");
    assert_eq!(r["first"]["focus"], "run-slots", "{r}");
    assert_eq!(r["first"]["optin"], json!(labels(&two["optIn"])), "{r}");
    assert_eq!(r["first"]["start"], json!(labels(&two["start"])), "{r}");
    assert_eq!(r["first"]["wait"], json!(labels(&two["wait"])), "{r}");
    let whys: Vec<Value> = two["wait"].as_array().unwrap().iter().map(|e| e["why"].clone()).collect();
    assert_eq!(r["first"]["waitWhy"], json!(whys), "each waiting issue says what it waits on: {r}");
    assert_eq!(r["first"]["skip"], json!([]), "{r}");
    assert_eq!(r["first"]["go"], Value::Null, "{r}");
    assert_eq!(r["typing"], "true", "Start waits for the preview of the slots typed: {r}");
    assert_eq!(r["second"]["start"], json!(labels(&one["start"])), "{r}");
    assert_eq!(r["second"]["wait"], json!(labels(&one["wait"])), "{r}");
    assert!(r["second"]["note"].as_str().unwrap().contains(&format!("{} slot is free now", one["free"])), "{r}");
    assert_eq!(r["second"]["go"], Value::Null, "{r}");
    assert_eq!(
        r["posts"],
        json!([
            ["/api/flow/runs/preview", {"lane": "alpha", "slots": 2}],
            ["/api/flow/runs/preview", {"lane": "alpha", "slots": 1}],
            ["/api/flow/runs", {"lane": "alpha", "slots": 1}],
        ]),
        "the confirm starts the run with the inputs it previewed: {r}"
    );
    assert_eq!(r["panel"]["open"], false, "{r}");
    assert_eq!(r["panel"]["focus"], true, "focus goes back to the lane's control: {r}");
    assert_eq!(r["panel"]["live"], "Started flow run run-1 for lane alpha with 4 issues.", "{r}");
    assert_eq!(r["panel"]["shown"], true, "{r}");
    assert_eq!(r["panel"]["state"], "active", "{r}");
    assert_eq!(r["panel"]["title"], "Lane alpha", "{r}");
    assert_eq!(r["panel"]["counts"], run_counts(&after["runs"][0]["progress"]), "{r}");
    assert_eq!(r["panel"]["bar"], run_counts(&after["runs"][0]["progress"]), "{r}");
    assert_eq!(r["panel"]["acts"], json!(["Pause", "Cancel…", "Show issues"]), "{r}");
    assert_eq!(r["progressed"], run_counts(&later["runs"][0]["progress"]), "progress follows the launches: {r}");
    assert_eq!(r["heldRefetch"], true, "a new blocker card refreshes the run's blocked count: {r}");
}

fn epic(h: &H) {
    issue(h, REPO, 10, &[], 1);
    issue(h, REPO, 11, &[], 2);
    issue(h, REPO, 12, &[], 3);
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 10));
    h.github.set_blockers(REPO, 12, &[(REPO, 11)]);
}

fn run_cards(h: &H) -> Vec<Value> {
    h.app
        .wf
        .cards()
        .unwrap()
        .into_iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .filter(|c| c["run"].is_object())
        .collect()
}

fn told(h: &H, thread: &str) -> Vec<String> {
    h.fake
        .sent()
        .iter()
        .filter(|s| s["threadId"] == thread)
        .map(|s| s["message"].as_str().unwrap_or_default().to_string())
        .collect()
}

async fn join_launched(h: &H, n: u64) -> String {
    let launched = h.fake.launched();
    let idx = launched
        .iter()
        .position(|l| l["title"].as_str().unwrap().starts_with(&format!("widgets#{n}:")))
        .unwrap_or_else(|| panic!("widgets#{n} never launched: {launched:?}"));
    let thread = format!("launch:{}", idx + 1);
    let label = format!("widgets#{n}");
    let mut args = json!({"parent": BOARD, "label": label, "role": "ticket"});
    if let Some(id) =
        h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == label).and_then(|p| p.launch_id)
    {
        args["launchId"] = json!(id);
    }
    h.wf(&thread, "join", args).await;
    thread
}

#[tokio::test]
async fn launching_an_epics_ticket_offers_a_run_preview_in_place_of_a_serial_split() {
    let h = flowing(2);
    epic(&h);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11"], "{r}");
    assert_eq!(entry_labels(&r["epicRun"]["preview"]["wait"]), ["widgets#12"], "{r}");
    assert_eq!(titles(&h), ["widgets#10: https://github.com/acme/widgets/issues/10"], "only the epic's own ticket");
    let brief = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    assert!(brief.contains("widgets#10 is an epic with open sub-issues"), "{brief}");
    assert!(brief.contains("\"Epic runs\""), "{brief}");
    assert!(brief.find("\"Epic runs\"") < brief.find("## inspan link"), "the link block stays last: {brief}");
    assert_eq!(r["epicRun"]["card"], Value::Null, "the card waits for the ticket to join: {r}");
    assert!(run_cards(&h).is_empty());
    let watcher = join_launched(&h, 10).await;
    let cards = run_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let card = &cards[0];
    assert_eq!(card["kind"], "gate");
    assert_eq!(card["label"], "widgets#10");
    assert_eq!(h.app.store.link_get(&watcher).unwrap().unwrap().gate.as_deref(), Some("epic_run"));
    assert_eq!(h.app.wf.tree().unwrap()[0]["isEpicWatcher"], true);
    assert_eq!(card["run"], json!({"epic": "acme/widgets#10"}));
    assert_eq!(card["options"], json!(["start run", "split serially"]));
    assert_eq!(card["ticket"], "launch:1");
    assert!(card["text"].as_str().unwrap().contains("2 open sub-issues of widgets#10 (1 start now, 1 wait"), "{card}");

    let started = h.app.wf.answer(card["id"].as_str().unwrap(), "start run").await.unwrap();

    assert_eq!(started["started"]["run"]["state"], "active", "{started}");
    assert_eq!(started["started"]["watchers"], json!([watcher]), "{started}");
    assert!(run_cards(&h).is_empty(), "starting the run answers the card");
    assert_eq!(titles(&h)[1..], ["widgets#11: Issue 11"], "the epic's own ticket holds no sub-issue back");
    let msgs = told(&h, &watcher);
    assert!(msgs.iter().any(|m| m.contains("Flow run run-1 started for epic acme/widgets#10")), "{msgs:?}");
    let f = flow(&h).await;
    let members = &f["runs"][0]["members"];
    assert_eq!(members[1]["label"], "widgets#12");
    assert_eq!(members[1]["why"], "Waits on widgets#11", "{f}");

    finish(&h, 11).await;
    assert_eq!(titles(&h).last().unwrap(), "widgets#12: Issue 12");
    finish(&h, 12).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done", "{runs}");
    let msgs = told(&h, &watcher);
    assert!(msgs.iter().any(|m| m.contains("Flow run run-1 finished")), "{msgs:?}");
}

#[tokio::test]
async fn an_epics_ticket_confirmed_only_by_a_resend_still_gets_its_run_card() {
    let h = flowing(2);
    epic(&h);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));

    let out = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await;
    assert!(out.text.contains("did not confirm launching widgets#10"), "{}", out.text);
    h.app.wf.resume_launches().await.unwrap();
    assert!(run_cards(&h).is_empty(), "the card waits for the ticket to join");
    join_launched(&h, 10).await;

    let cards = run_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["run"], json!({"epic": "acme/widgets#10"}));
    assert_eq!(cards[0]["ticket"], "launch:1");
}

#[tokio::test]
async fn an_epics_ticket_that_joins_before_t3_confirms_it_still_gets_its_run_card() {
    let h = flowing(2);
    epic(&h);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));

    let out = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await;
    assert!(out.text.contains("did not confirm launching widgets#10"), "{}", out.text);
    join_launched(&h, 10).await;
    assert!(run_cards(&h).is_empty());

    h.app.wf.resume_launches().await.unwrap();

    let cards = run_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["ticket"], "launch:1");
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 2, "the resend named the thread");
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(run_cards(&h).len(), 1, "the steps run once");
}

#[tokio::test]
async fn a_flow_launch_card_for_an_epic_raises_the_run_preview_and_a_split_reaches_the_ticket() {
    let h = flowing(2);
    epic(&h);
    h.github.set_issue(REPO, github_issue(10, "Issue 10", &[FLOW], "2026-10-01T09:00:00Z"));
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();

    let r = h.app.wf.answer(&id, "launch").await.unwrap();

    assert_eq!(r["launched"]["ok"], true, "{r}");
    assert!(r["launched"]["epicRun"]["preview"]["start"].is_array(), "{r}");
    let watcher = join_launched(&h, 10).await;
    let card = run_cards(&h)[0]["id"].as_str().unwrap().to_string();

    h.app.wf.answer(&card, "split serially").await.unwrap();

    assert!(run_cards(&h).is_empty());
    let msgs = told(&h, &watcher);
    assert!(msgs.iter().any(|m| m.contains("The user says \"split serially\"")), "{msgs:?}");
    assert!(result(&h.exec("async () => wf.flow.runs()").await).as_array().unwrap().is_empty());
}

#[tokio::test]
async fn an_epic_whose_run_is_already_open_launches_its_ticket_as_the_watcher() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert_eq!(r["epicRun"], json!({"run": "run-1"}), "{r}");
    assert!(run_cards(&h).is_empty());
    let brief = h.fake.launched().last().unwrap()["message"].as_str().unwrap().to_string();
    assert!(brief.contains("already run as flow run run-1"), "{brief}");
    let watcher = join_launched(&h, 10).await;
    finish(&h, 11).await;
    assert_eq!(titles(&h).last().unwrap(), "widgets#12: Issue 12", "the watcher holds no sub-issue back");
    let cancelled = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert_eq!(cancelled["run"]["state"], "cancelled");
    assert!(told(&h, &watcher).iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, &watcher));
}

fn tree_row(h: &H, thread: &str) -> Value {
    h.app.wf.tree().unwrap().into_iter().find(|t| t["ticket"] == thread).unwrap()
}

fn slots_used(h: &H) -> Value {
    h.app.wf.snapshot().unwrap()["capacity"]["slotsUsed"].clone()
}

#[tokio::test]
async fn an_epic_watcher_stays_flagged_while_its_run_is_open_and_holds_no_ticket_slot() {
    let h = capped(2, 2, "ask");
    epic(&h);
    issue(&h, REPO, 13, &[], 4);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    let watcher = join_launched(&h, 10).await;

    assert_eq!(h.app.store.link_get(&watcher).unwrap().unwrap().gate.as_deref(), Some("epic_run"));
    assert_eq!(tree_row(&h, &watcher)["isEpicWatcher"], true);
    assert_eq!(slots_used(&h), 0, "a gated watcher holds no maxTicketsTotal slot");
    assert_eq!(active_used(&h), 0, "nor an execution slot");

    let card = run_cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&card, "start run").await.unwrap();

    assert_eq!(tree_row(&h, &watcher)["isEpicWatcher"], true, "the watcher of a started run stays flagged");
    assert_eq!(slots_used(&h), 1, "only widgets#11 holds a slot");
    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#13' })").await);
    assert_eq!(r["ok"], true, "the watcher leaves room under the cap of 2: {r}");
    assert_eq!(slots_used(&h), 2);

    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    assert_eq!(tree_row(&h, &watcher)["isEpicWatcher"], true, "the watcher of a paused run stays flagged");
    assert_eq!(slots_used(&h), 2);
    assert_eq!(active_used(&h), 2, "a watcher holds no execution slot while its run is paused");

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert_eq!(h.app.store.link_get(&watcher).unwrap().unwrap().gate.as_deref(), Some("epic_run"), "never cleared");
    assert!(tree_row(&h, &watcher).get("isEpicWatcher").is_none(), "{}", tree_row(&h, &watcher));
    assert_eq!(slots_used(&h), 3, "once its run closes the ticket counts again");
    assert_eq!(active_used(&h), 3);
}

#[tokio::test]
async fn an_epic_ticket_split_serially_holds_its_slot_though_its_gate_stays_set() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    let watcher = join_launched(&h, 10).await;
    let card = run_cards(&h)[0]["id"].as_str().unwrap().to_string();

    h.app.wf.answer(&card, "split serially").await.unwrap();

    assert_eq!(h.app.store.link_get(&watcher).unwrap().unwrap().gate.as_deref(), Some("epic_run"));
    assert!(tree_row(&h, &watcher).get("isEpicWatcher").is_none(), "{}", tree_row(&h, &watcher));
    assert_eq!(slots_used(&h), 1);
}

#[tokio::test]
async fn a_pick_that_finishes_an_epic_run_offers_nothing_past_the_returning_watchers_slot() {
    let h = capped(2, 2, "ask");
    epic(&h);
    issue(&h, REPO, 13, &[FLOW], 4);
    ticket(&h, "mcp:t9", "gadgets#9").await;
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    join_launched(&h, 10).await;
    let card = run_cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&card, "start run").await.unwrap();
    finish(&h, 11).await;

    finish(&h, 12).await;

    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");
    assert_eq!(slots_used(&h), 2, "the watcher counts again beside gadgets#9");
    let offers: Vec<_> = h.app.wf.cards().unwrap().into_iter().filter(|c| c.flow.is_some()).collect();
    assert!(offers.is_empty(), "no launch card past the cap: {offers:?}");
}

#[tokio::test]
async fn an_epic_runs_preview_frees_the_slots_its_watchers_will_stop_holding() {
    let h = capped(2, 2, "ask");
    epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    ticket(&h, "mcp:t9", "gadgets#9").await;
    assert_eq!(slots_used(&h), 2);

    let p = result(&h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#10' })").await);

    assert_eq!(entry_labels(&p["start"]), ["widgets#11"], "the epic's own ticket will hold no slot: {p}");
}

#[tokio::test]
async fn the_watcher_of_a_finished_epic_run_is_flagged_no_longer() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    let watcher = join_launched(&h, 10).await;

    assert_eq!(h.app.store.link_get(&watcher).unwrap().unwrap().gate, None, "a run already open raises no gate");
    assert_eq!(tree_row(&h, &watcher)["isEpicWatcher"], true);

    finish(&h, 11).await;
    finish(&h, 12).await;

    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");
    assert!(tree_row(&h, &watcher).get("isEpicWatcher").is_none(), "{}", tree_row(&h, &watcher));
    assert_eq!(slots_used(&h), 1, "the epic's ticket counts once its run is done");
}

#[tokio::test]
async fn the_tickets_on_an_epic_and_its_nested_epic_watch_the_run_and_hold_no_slot() {
    let h = capped(3, 3, "ask");
    for n in 10..=13 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 10));
    ticket(&h, "mcp:t10", "widgets#10").await;
    ticket(&h, "mcp:t11", "widgets#11").await;
    ticket(&h, "mcp:t9", "gadgets#9").await;
    assert_eq!(slots_used(&h), 3);

    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);

    assert_eq!(tree_row(&h, "mcp:t10")["isEpicWatcher"], true);
    assert_eq!(tree_row(&h, "mcp:t11")["isEpicWatcher"], true, "a nested epic's ticket watches the run too");
    assert!(tree_row(&h, "mcp:t9").get("isEpicWatcher").is_none());
    let mut launched = titles(&h);
    launched.sort();
    assert_eq!(launched, ["widgets#12: Issue 12", "widgets#13: Issue 13"], "the watchers leave two slots free");
    assert_eq!(slots_used(&h), 3);
}

#[tokio::test]
async fn a_plain_issue_launches_with_the_plain_brief() {
    let h = flowing(2);
    issue(&h, REPO, 13, &[], 1);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#13' })").await);

    assert!(r.get("epicRun").is_none(), "{r}");
    assert!(run_cards(&h).is_empty());
    assert!(!h.fake.launched()[0]["message"].as_str().unwrap().contains("Epic runs"));
}

fn board_rows(h: &H) -> Vec<String> {
    h.app.store.pending_all().unwrap().into_iter().filter(|p| p.parent == BOARD).map(|p| p.label).collect()
}

async fn within<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(20), f).await.unwrap_or_else(|_| panic!("{what} hung"))
}

#[tokio::test]
async fn a_slow_epic_preview_reserves_nothing_and_holds_up_no_other_launch() {
    let h = flowing(2);
    epic(&h);
    issue(&h, REPO, 13, &[], 4);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").call(1).gate(&gate));

    let (out, ()) = within("the epic launch", async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })"), async {
            gate.arrived().await;
            assert!(board_rows(&h).is_empty(), "no pending row while the preview runs");
            assert!(h.fake.launched().is_empty());
            let twice = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await;
            assert!(err_text(&twice).contains("widgets#10 is launching now"), "{}", err_text(&twice));
            let other = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#13' })").await);
            assert_eq!(other["ok"], true, "{other}");
            let picked = next(&h).await;
            assert_eq!(picked["picked"], json!([]), "{picked}");
            assert_eq!(titles(&h), ["widgets#13: https://github.com/acme/widgets/issues/13"]);
            gate.release();
        })
    })
    .await;

    let r = result(&out);
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11"], "{r}");
    assert!(h.fake.launched()[1]["message"].as_str().unwrap().contains("widgets#10 is an epic with open sub-issues"));
    join_launched(&h, 10).await;
    assert_eq!(run_cards(&h).len(), 1, "the joined epic still raises its run card");
}

#[tokio::test]
async fn an_epic_preview_past_its_budget_launches_a_plain_ticket() {
    let h = flowing(2);
    epic(&h);
    h.app.wf.set_epic_preview_budget(std::time::Duration::from_millis(50));
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").call(1).gate(&gate));

    let r =
        result(&within("the epic launch", h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })")).await);
    gate.release();

    assert_eq!(r["ok"], true, "{r}");
    assert!(r.get("epicRun").is_none(), "{r}");
    assert!(!h.fake.launched()[0]["message"].as_str().unwrap().contains("Epic runs"));
    join_launched(&h, 10).await;
    assert!(run_cards(&h).is_empty());
    assert!(board_rows(&h).is_empty(), "{:?}", board_rows(&h));
}

#[tokio::test]
async fn a_failed_epic_preview_launches_a_plain_ticket() {
    let h = flowing(2);
    epic(&h);
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").fail(Failure::down("gh: timed out")));

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert_eq!(r["ok"], true, "{r}");
    assert!(r.get("epicRun").is_none(), "{r}");
    assert_eq!(titles(&h), ["widgets#10: https://github.com/acme/widgets/issues/10"]);
}

const GADGETS: &str = "acme/gadgets";

fn three_repos() -> H {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO, TOOLS, GADGETS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }));
    let h = H::build(Vec::new(), cfg.unwrap());
    for repo in [REPO, TOOLS, GADGETS] {
        h.github.add_repo(repo);
    }
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h
}

fn repo_reads(h: &H, repo: &str) -> usize {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    h.github
        .calls()
        .iter()
        .filter(|c| c["operation"] == "flowIssues" && c["variables"]["label"].is_null())
        .filter(|c| !text(&c["query"]).contains("states: CLOSED"))
        .filter(|c| format!("{}/{}", text(&c["variables"]["owner"]), text(&c["variables"]["name"])) == repo)
        .count()
}

async fn launch_epic(h: &H, n: u64) -> Value {
    result(&h.exec(&format!("async () => wf.launchTicket({{ issue: 'acme/widgets#{n}' }})")).await)
}

#[tokio::test]
async fn an_epic_preview_reads_no_flow_repo_outside_its_tree() {
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    issue(&h, GADGETS, 40, &[], 5);

    let r = launch_epic(&h, 10).await;

    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11"], "{r}");
    assert_eq!((repo_reads(&h, REPO), repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 0, 0));
}

#[tokio::test]
async fn an_epic_preview_follows_a_sub_issue_into_its_repo() {
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    h.github.set_parent(TOOLS, 20, (REPO, 10));
    issue(&h, GADGETS, 40, &[], 5);

    let r = launch_epic(&h, 10).await;

    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11", "tools#20"], "{r}");
    assert_eq!((repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 0));
}

#[tokio::test]
async fn an_epic_preview_reads_the_repo_of_a_blocker_so_it_waits_rather_than_skips() {
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    issue(&h, GADGETS, 40, &[], 5);
    h.github.set_blockers(REPO, 11, &[(GADGETS, 40)]);

    let r = launch_epic(&h, 10).await;

    let wait = r["epicRun"]["preview"]["wait"].as_array().unwrap();
    let eleven = wait.iter().find(|e| e["label"] == "widgets#11").unwrap_or_else(|| panic!("{r}"));
    assert_eq!((eleven["status"].as_str(), eleven["on"].clone()), (Some("waiting"), json!(["gadgets#40"])), "{r}");
    assert_eq!((repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (0, 1));
}

#[tokio::test]
async fn an_epic_preview_follows_blockers_of_blockers_to_find_a_cycle() {
    for through_parent in [false, true] {
        let h = three_repos();
        epic(&h);
        issue(&h, TOOLS, 20, &[], 4);
        issue(&h, GADGETS, 40, &[], 5);
        h.github.set_blockers(REPO, 11, &[(TOOLS, 20)]);
        if through_parent {
            h.github.set_parent(TOOLS, 20, (GADGETS, 40));
        } else {
            h.github.set_blockers(TOOLS, 20, &[(GADGETS, 40)]);
        }
        h.github.set_blockers(GADGETS, 40, &[(REPO, 11)]);

        let r = launch_epic(&h, 10).await;

        let skipped = &r["epicRun"]["preview"]["skipped"];
        let first = (skipped[0]["label"].as_str(), skipped[0]["reason"].as_str());
        assert_eq!(first, (Some("widgets#11"), Some("cycle")), "through_parent={through_parent}: {r}");
        assert_eq!((repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 1));
    }
}

#[tokio::test]
async fn epic_launches_inside_the_cache_window_reuse_the_last_repo_read() {
    let h = flowing(2);
    epic(&h);
    for (n, day) in [(20, 4), (21, 5), (30, 6), (31, 7)] {
        issue(&h, REPO, n, &[], day);
    }
    h.github.set_parent(REPO, 21, (REPO, 20));
    h.github.set_parent(REPO, 31, (REPO, 30));

    let first = launch_epic(&h, 10).await;
    let second = launch_epic(&h, 20).await;

    assert_eq!(entry_labels(&first["epicRun"]["preview"]["start"]), ["widgets#11"], "{first}");
    assert_eq!(entry_labels(&second["epicRun"]["preview"]["start"]), ["widgets#21"], "{second}");
    assert_eq!((repo_reads(&h, REPO), repo_reads(&h, TOOLS)), (1, 0), "the second launch read no repo again");
    h.clock.advance_minutes(2);

    let third = launch_epic(&h, 30).await;

    assert_eq!(entry_labels(&third["epicRun"]["preview"]["start"]), ["widgets#31"], "{third}");
    assert_eq!(repo_reads(&h, REPO), 2, "a stale read is read again");
}

#[tokio::test]
async fn an_epic_changed_since_the_cached_read_is_read_again() {
    let h = flowing(2);
    epic(&h);
    graph(&h).await;
    issue(&h, REPO, 13, &[], 4);
    h.github.set_parent(REPO, 13, (REPO, 10));

    let r = launch_epic(&h, 10).await;

    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11", "widgets#13"], "{r}");
    assert_eq!(repo_reads(&h, REPO), 2);
}

#[tokio::test]
async fn an_epic_launch_whose_caller_leaves_mid_preview_launches_once_with_its_run() {
    let h = flowing(2);
    epic(&h);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").call(1).gate(&gate));

    tokio::select! {
        _ = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })") => panic!("the preview should hold"),
        () = gate.arrived() => {}
    }
    assert!(board_rows(&h).is_empty(), "{:?}", board_rows(&h));
    let twice = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await;
    assert!(err_text(&twice).contains("widgets#10 is launching now"), "{}", err_text(&twice));
    gate.release();

    within("the left launch", async {
        while h.fake.launched().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
    })
    .await;
    assert_eq!(h.fake.launched().len(), 1, "the epic launched once");
    assert!(h.fake.launched()[0]["message"].as_str().unwrap().contains("widgets#10 is an epic with open sub-issues"));
    join_launched(&h, 10).await;
    assert_eq!(run_cards(&h).len(), 1, "the joined epic still raises its run card");
}

#[tokio::test]
async fn a_flow_launch_previews_its_epic_without_holding_the_flow() {
    let h = flowing_with(2, "auto");
    epic(&h);
    issue(&h, REPO, 13, &[], 4);
    h.github.set_issue(REPO, github_issue(10, "Issue 10", &[FLOW], "2026-10-01T09:00:00Z"));
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").call(1).gate(&gate));

    let (picked, ()) = within("the flow pick", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            assert!(board_rows(&h).is_empty(), "no pending row while the preview runs");
            let again = next(&h).await;
            assert_eq!(again["picked"], json!([]), "the epic is claimed, so a second pick leaves it: {again}");
            let other = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#13' })").await);
            assert_eq!(other["ok"], true, "{other}");
            gate.release();
        })
    })
    .await;

    assert_eq!(picked["picked"][0]["launched"]["ok"], true, "{picked}");
    assert!(picked["picked"][0]["launched"]["epicRun"]["preview"]["start"].is_array(), "{picked}");
    assert_eq!(
        titles(&h),
        ["widgets#13: https://github.com/acme/widgets/issues/13", "widgets#10: Issue 10"],
        "the epic launched once"
    );
}

#[tokio::test]
async fn an_epic_picked_with_its_only_child_still_offers_the_run() {
    let h = flowing_with(2, "auto");
    h.github.set_issue(REPO, github_issue(10, "Issue 10", &[FLOW], "2026-10-01T09:00:00Z"));
    h.github.set_issue(REPO, github_issue(11, "Issue 11", &[FLOW], "2026-10-02T09:00:00Z"));
    h.github.set_parent(REPO, 11, (REPO, 10));

    h.app.wf.reconcile().await.unwrap();

    assert_eq!(titles(&h), ["widgets#10: Issue 10"], "the child waits for its parent's ticket");
    let brief = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    assert!(brief.contains("widgets#10 is an epic with open sub-issues"), "{brief}");
    join_launched(&h, 10).await;
    assert_eq!(run_cards(&h).len(), 1);
}

#[tokio::test]
async fn a_pick_during_a_launch_cards_preview_leaves_the_answer_standing() {
    let h = flowing(2);
    epic(&h);
    h.github.set_issue(REPO, github_issue(10, "Issue 10", &[FLOW], "2026-10-01T09:00:00Z"));
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").call(1).gate(&gate));

    let (answered, ()) = within("the card answer", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            gate.arrived().await;
            assert!(board_rows(&h).is_empty(), "no pending row while the preview runs");
            let again = next(&h).await;
            assert_eq!(again["picked"], json!([]), "{again}");
            gate.release();
        })
    })
    .await;

    let r = answered.unwrap();
    assert_eq!(r["launched"]["ok"], true, "{r}");
    assert!(r["launched"]["epicRun"]["preview"]["start"].is_array(), "{r}");
    assert_eq!(titles(&h), ["widgets#10: Issue 10"]);
}

#[tokio::test]
async fn a_launch_card_leaves_an_issue_a_run_took_during_its_preview() {
    let h = flowing(2);
    issue(&h, REPO, 20, &[], 1);
    h.github.set_issue(REPO, github_issue(21, "Issue 21", &[FLOW], "2026-10-02T09:00:00Z"));
    issue(&h, REPO, 22, &[], 3);
    h.github.set_parent(REPO, 21, (REPO, 20));
    h.github.set_parent(REPO, 22, (REPO, 21));
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").call(1).gate(&gate));

    let (answered, ()) = within("the card answer", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            gate.arrived().await;
            let started = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#20' })").await);
            assert_eq!(started["run"]["state"], "active", "{started}");
            gate.release();
        })
    })
    .await;

    let e = format!("{:#}", answered.unwrap_err());
    assert!(e.contains("widgets#21 belongs to flow run run-1"), "{e}");
    assert!(!titles(&h).iter().any(|t| t.starts_with("widgets#21:")), "{:?}", titles(&h));
}

#[tokio::test]
async fn a_run_started_during_a_childs_launch_keeps_the_child() {
    let h = flowing(2);
    epic(&h);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (launched, ()) = within("the child launch", async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#11' })"), async {
            gate.arrived().await;
            let started = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
            assert_eq!(started["run"]["state"], "active", "{started}");
            gate.release();
        })
    })
    .await;

    assert_eq!(result(&launched)["ok"], true, "{}", result(&launched));
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let members: Vec<&str> =
        runs[0]["members"].as_array().unwrap().iter().filter_map(|m| m["label"].as_str()).collect();
    assert_eq!(members, ["widgets#11", "widgets#12"], "a claim without a ticket keeps the child in the run: {runs}");
}

#[tokio::test]
async fn a_launch_card_takes_the_last_free_slot() {
    let h = capped(1, 1, "ask");
    h.github.set_issue(REPO, github_issue(13, "Issue 13", &[FLOW], "2026-10-01T09:00:00Z"));
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();

    let r = h.app.wf.answer(&id, "launch").await.unwrap();

    assert_eq!(r["launched"]["ok"], true, "{r}");
    assert_eq!(titles(&h), ["widgets#13: Issue 13"]);
}

#[tokio::test]
async fn an_epic_run_takes_nested_epics_through_their_sub_issues() {
    let h = flowing(4);
    for n in 10..=14 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));

    let p = result(&h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#10' })").await);

    let mut members = entry_labels(&p["start"]);
    members.sort();
    assert_eq!(members, ["widgets#12", "widgets#13", "widgets#14"], "{p}");
    assert_eq!(p["skipped"][0]["label"], "widgets#11");
    assert_eq!(p["skipped"][0]["reason"], "epic");
    ticket(&h, "mcp:t11", "widgets#11").await;
    ticket(&h, "mcp:t10", "widgets#10").await;

    let r = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);

    assert_eq!(entry_labels(&r["run"]["nested"]), ["widgets#11"], "{r}");
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(entry_labels(&runs[0]["nested"]), ["widgets#11"], "{runs}");
    let mut launched = titles(&h);
    launched.sort();
    assert_eq!(launched, ["widgets#12: Issue 12", "widgets#13: Issue 13", "widgets#14: Issue 14"]);
}

#[tokio::test]
async fn a_lane_run_still_leaves_out_the_sub_issues_of_an_epic_with_a_ticket() {
    let h = flowing(2);
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 11, &[LANE], 2);
    issue(&h, REPO, 12, &[LANE], 3);
    h.github.set_parent(REPO, 11, (REPO, 10));
    ticket(&h, "mcp:t10", "widgets#10").await;

    let p = result(&h.exec("async () => wf.flow.preview({ lane: 'alpha' })").await);

    assert_eq!(entry_labels(&p["start"]), ["widgets#12"], "{p}");
    assert_eq!(p["skipped"][0]["label"], "widgets#11");
    assert_eq!(p["skipped"][0]["reason"], "parentTicket", "{p}");
}

#[tokio::test]
async fn the_epics_run_card_opens_the_boards_run_preview() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    join_launched(&h, 10).await;
    let s = crate::board::start(h).await;
    let csrf = s.csrf();
    let html = s.http.get(format!("{}/", s.base)).send().await.unwrap().text().await.unwrap();
    let st = s.get("/api/state").await;
    let fl = s.get("/api/flow").await;
    let preview: Value = s
        .post("/api/flow/runs/preview", json!({"epic": "acme/widgets#10", "slots": 2}), Some(&csrf), Some(&s.base))
        .await
        .json()
        .await
        .unwrap();

    let r = crate::board::run_page_async_with(
        &html,
        "",
        &format!(
            r##"async () => {{
{PANEL}
fetchReply = (url) => {{
  if (url === "/api/flow") return reply(200, {fl});
  if (url === "/api/flow/runs/preview") return reply(200, {preview});
  return new Promise(() => {{}});
}};
emitState({st});
await tick();
const card = document.querySelectorAll(".card").find((c) => c.getAttribute("data-kind") === "gate");
const buttons = card.querySelectorAll('[data-part="opts"] button').map((b) => b.textContent);
const run = card.querySelector('[data-part="runbtn"]');
const after = [run.closest(".tail") !== null, run.closest('[data-part="lead"]') === null];
card.querySelector('[data-part="runbtn"]').click();
await tick();
const posts = fetches.filter((f) => f.url === "/api/flow/runs/preview").map((f) => JSON.parse(f.body));
return {{ buttons, after, open: q("#run-dlg").open, title: q("#run-h").textContent, posts,
  start: q("#run-dlg").querySelectorAll('[data-part="start-l"] li').map((li) => li.querySelector(".tl").textContent) }};
}}"##
        ),
    );

    assert_eq!(r["buttons"], json!(["start run", "split serially"]), "the reply leads the card: {r}");
    assert_eq!(r["after"], json!([true, true]), "Preview run sits after the reply, not in its column: {r}");
    assert_eq!(r["open"], true, "{r}");
    assert_eq!(r["title"], "Launch epic widgets#10", "{r}");
    assert_eq!(r["posts"][0]["epic"], "acme/widgets#10", "{r}");
    assert_eq!(r["start"], json!(labels(&preview["start"])), "{r}");
}

#[tokio::test]
async fn a_run_started_before_the_epics_ticket_joins_tells_it_on_join_and_raises_no_card() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    let started = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(
        started["watchers"],
        json!(["launch:1"]),
        "a launched ticket hears of the run before it joins: {started}"
    );

    let watcher = join_launched(&h, 10).await;

    assert!(run_cards(&h).is_empty(), "the run already started, so the offer is spent");
    assert_eq!(h.app.store.link_get(&watcher).unwrap().unwrap().gate, None);
    let msgs = told(&h, &watcher);
    let starts = msgs.iter().filter(|m| m.contains("Flow run run-1 started for epic acme/widgets#10")).count();
    assert_eq!(starts, 1, "the join adds no second start message: {msgs:?}");
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert!(runs[0].get("nested").is_none(), "{runs}");
}

#[tokio::test]
async fn the_watcher_hears_when_a_nested_epics_sub_issues_are_done_so_its_dependents_can_launch() {
    let h = flowing(4);
    for n in 10..=14 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    h.github.set_blockers(REPO, 14, &[(REPO, 11)]);
    ticket(&h, "mcp:t10", "widgets#10").await;

    let r = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);

    assert_eq!(r["watchers"], json!(["mcp:t10"]), "a ticket labelled widgets#10 with no issue identity watches: {r}");
    assert!(r["run"].get("within").is_none(), "{r}");
    let mut launched = titles(&h);
    launched.sort();
    assert_eq!(launched, ["widgets#12: Issue 12", "widgets#13: Issue 13"]);
    finish(&h, 12).await;
    assert!(!told(&h, "mcp:t10").iter().any(|m| m.contains("nested epic widgets#11")));
    finish(&h, 13).await;
    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("close widgets#11"), "{notes:?}");
    h.github.close_issue(REPO, 11);
    reconcile(&h).await;
    assert_eq!(titles(&h).last().unwrap(), "widgets#14: Issue 14");
    assert_eq!(told(&h, "mcp:t10").iter().filter(|m| m.contains("nested epic widgets#11")).count(), 1);
}

#[tokio::test]
async fn a_nested_epics_notice_waits_for_a_sub_issue_that_was_already_running() {
    let h = flowing(4);
    for n in 10..=14 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    h.github.set_blockers(REPO, 14, &[(REPO, 11)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    ticket(&h, "mcp:t12", "widgets#12").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(titles(&h), ["widgets#13: Issue 13"]);

    finish(&h, 13).await;

    assert!(!told(&h, "mcp:t10").iter().any(|m| m.contains("nested epic widgets#11")), "widgets#12 still runs");
    h.github.close_issue(REPO, 12);
    h.wf("mcp:t12", "send", json!({"kind": "handoff", "body": "merged"})).await;
    reconcile(&h).await;
    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
}

#[tokio::test]
async fn an_epic_run_stays_open_until_a_sub_issue_that_was_already_running_is_done() {
    let h = flowing(4);
    epic(&h);
    h.github.set_blockers(REPO, 12, &[]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    ticket(&h, "mcp:t12", "widgets#12").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);

    finish(&h, 11).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "active", "widgets#12 still runs: {runs}");
    assert!(!told(&h, "mcp:t10").iter().any(|m| m.contains("finished")));
    h.wf("mcp:t12", "send", json!({"kind": "handoff", "body": "handing back"})).await;
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "active", "widgets#12 is still open after its ticket left: {runs}");
    h.github.close_issue(REPO, 12);
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done", "{runs}");
    assert!(told(&h, "mcp:t10").iter().any(|m| m.contains("Flow run run-1 finished")));
}

fn relabel(h: &H, n: u64, labels: &[&str]) {
    let labels = github_issue(n, "", labels, "2026-10-01T09:00:00Z")["labels"].clone();
    h.github.update_issue(REPO, n, json!({ "labels": labels }));
}

fn two_sub_epic(h: &H) {
    for n in 10..=12 {
        issue(h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 10));
    h.github.set_blockers(REPO, 12, &[(REPO, 11)]);
}

#[tokio::test]
async fn an_epic_run_left_with_only_skipped_members_finishes_and_names_them_to_its_watcher() {
    let h = flowing(4);
    two_sub_epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(titles(&h), ["widgets#11: Issue 11"]);
    relabel(&h, 12, &[FLOW, "blocked: external"]);

    finish(&h, 11).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done", "widgets#12 is skipped, so nothing is left to launch: {runs}");
    assert_eq!(runs[0]["members"][1]["status"], "skipped", "{runs}");
    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("Flow run run-1 finished")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(msgs[0].contains("Sub-issue acme/widgets#12 was skipped and is still open"), "{msgs:?}");
    let feed = h.app.wf.feed(20).unwrap();
    assert!(
        feed.iter().any(|m| m["kind"] == "event"
            && m["head"]
                .as_str()
                .is_some_and(|t| t.contains("finished") && t.ends_with("still open: acme/widgets#12"))),
        "{feed:?}"
    );
}

#[tokio::test]
async fn a_watcher_that_joins_after_an_epic_run_finished_hears_the_finish_once() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);
    finish(&h, 11).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done", "{runs}");

    ticket(&h, "mcp:t10", "widgets#10").await;
    h.app.wf.board_tick().await.unwrap();

    let finished = |h: &H| -> Vec<String> {
        told(h, "mcp:t10").into_iter().filter(|m| m.contains("Flow run run-1 finished")).collect()
    };
    let msgs = finished(&h);
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(msgs[0].contains("Sub-issue acme/widgets#12 was skipped and is still open"), "{msgs:?}");
    reconcile(&h).await;
    reconcile(&h).await;
    assert_eq!(finished(&h).len(), 1, "{:?}", finished(&h));
}

#[tokio::test]
async fn a_late_finish_notice_names_only_the_skipped_issues_still_open_when_the_watcher_joins() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);
    finish(&h, 11).await;
    h.github.close_issue(REPO, 12);
    reconcile(&h).await;

    ticket(&h, "mcp:t10", "widgets#10").await;
    reconcile(&h).await;

    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("Flow run run-1 finished")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(!msgs[0].contains("skipped"), "widgets#12 closed before the watcher joined: {msgs:?}");
}

#[tokio::test]
async fn a_late_finish_notice_still_names_a_skipped_issue_whose_blocker_cleared() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);
    finish(&h, 11).await;
    relabel(&h, 12, &[FLOW]);
    reconcile(&h).await;

    ticket(&h, "mcp:t10", "widgets#10").await;
    reconcile(&h).await;

    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("Flow run run-1 finished")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(msgs[0].contains("Sub-issue acme/widgets#12 was skipped and is still open"), "{msgs:?}");
}

#[tokio::test]
async fn a_late_finish_notice_still_names_a_skipped_issue_that_left_the_flow() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);
    finish(&h, 11).await;
    relabel(&h, 12, &[]);
    reconcile(&h).await;

    ticket(&h, "mcp:t10", "widgets#10").await;
    reconcile(&h).await;

    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("Flow run run-1 finished")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(msgs[0].contains("Sub-issue acme/widgets#12 was skipped and is still open"), "{msgs:?}");
}

#[tokio::test]
async fn a_watcher_that_joins_after_an_epic_run_was_cancelled_hears_the_cancel_once() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let cancelled = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert_eq!(cancelled["run"]["state"], "cancelled", "{cancelled}");

    ticket(&h, "mcp:t10", "widgets#10").await;
    h.app.wf.board_tick().await.unwrap();
    reconcile(&h).await;

    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("was cancelled")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
}

#[tokio::test]
async fn a_cancel_whose_opt_out_failed_still_reaches_a_watcher_that_joins_after_the_retry() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.unreachable();
    let failed = h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await;
    assert!(!err_text(&failed).is_empty(), "{failed:?}");
    h.github.clear_faults();
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "cancelled", "the failed cancel saved the run cancelled: {runs}");
    let retried = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert_eq!(retried["run"]["state"], "cancelled", "{retried}");

    ticket(&h, "mcp:t10", "widgets#10").await;
    h.app.wf.board_tick().await.unwrap();
    reconcile(&h).await;

    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("was cancelled")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
}

#[tokio::test]
async fn a_finish_notice_a_watcher_heard_is_not_sent_again_to_a_later_watcher() {
    let h = flowing(4);
    two_sub_epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    finish(&h, 11).await;
    finish(&h, 12).await;
    assert_eq!(told(&h, "mcp:t10").iter().filter(|m| m.contains("Flow run run-1 finished")).count(), 1);
    h.wf("mcp:t10", "send", json!({"kind": "handoff", "body": "closed the epic"})).await;

    ticket(&h, "mcp:t11", "widgets#10").await;
    reconcile(&h).await;

    assert!(!told(&h, "mcp:t11").iter().any(|m| m.contains("finished")), "{:?}", told(&h, "mcp:t11"));
}

#[tokio::test]
async fn an_epic_run_with_a_waiting_member_stays_open_beside_a_skipped_one() {
    let h = flowing(4);
    two_sub_epic(&h);
    issue(&h, REPO, 13, &[], 4);
    issue(&h, REPO, 20, &[], 5);
    h.github.set_parent(REPO, 13, (REPO, 10));
    h.github.set_blockers(REPO, 13, &[(REPO, 20)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);

    finish(&h, 11).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "active", "widgets#13 still waits on widgets#20: {runs}");
    assert_eq!((runs[0]["progress"]["waiting"].as_u64(), runs[0]["progress"]["skipped"].as_u64()), (Some(1), Some(1)));
    assert!(!told(&h, "mcp:t10").iter().any(|m| m.contains("finished")));
}

#[tokio::test]
async fn a_nested_epics_notice_names_a_member_skipped_after_the_run_started() {
    let h = flowing(4);
    for n in 10..=14 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    h.github.set_blockers(REPO, 13, &[(REPO, 12)]);
    h.github.set_blockers(REPO, 14, &[(REPO, 11)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(titles(&h), ["widgets#12: Issue 12"]);
    relabel(&h, 13, &[FLOW, "blocked: external"]);

    finish(&h, 12).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("is done or skipped"), "{notes:?}");
    assert!(notes[0].contains("Sub-issue acme/widgets#13 was skipped and is still open"), "{notes:?}");

    h.github.close_issue(REPO, 13);
    reconcile(&h).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 2, "widgets#13 closed, so widgets#11 can close now: {notes:?}");
    assert!(notes[1].contains("is done.") && !notes[1].contains("skipped"), "{notes:?}");
    reconcile(&h).await;
    assert_eq!(told(&h, "mcp:t10").iter().filter(|m| m.contains("nested epic widgets#11")).count(), 2);
}

#[tokio::test]
async fn a_nested_epic_warned_of_a_skipped_member_hears_again_after_the_run_finishes() {
    let h = flowing(4);
    for n in 10..=14 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    h.github.set_blockers(REPO, 13, &[(REPO, 12)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 13, &[FLOW, "blocked: external"]);
    finish(&h, 12).await;
    finish(&h, 14).await;
    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");

    h.github.close_issue(REPO, 13);
    reconcile(&h).await;
    reconcile(&h).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[1].contains("is done.") && !notes[1].contains("skipped"), "{notes:?}");
}

#[tokio::test]
async fn a_nested_epic_whose_skip_comes_due_as_the_run_finishes_hears_once_it_closes() {
    let h = flowing(4);
    for n in 10..=13 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    h.github.set_blockers(REPO, 13, &[(REPO, 12)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 13, &[FLOW, "blocked: external"]);
    finish(&h, 12).await;
    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");

    h.github.close_issue(REPO, 13);
    reconcile(&h).await;
    reconcile(&h).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("is done.") && !notes[0].contains("skipped"), "{notes:?}");
}

#[tokio::test]
async fn a_skipped_member_of_a_finished_epic_run_queues_once_cleared() {
    let h = flowing(4);
    two_sub_epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'https://github.com/acme/widgets/issues/10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);
    finish(&h, 11).await;
    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");

    relabel(&h, 12, &[FLOW]);
    reconcile(&h).await;

    let f = flow(&h).await;
    assert_eq!(f["queue"][0]["label"], "widgets#12", "the epic's watcher holds it no longer: {f}");
}

#[tokio::test]
async fn a_skipped_member_of_a_finished_epic_run_moved_under_another_epic_stays_held() {
    let h = flowing(4);
    two_sub_epic(&h);
    issue(&h, REPO, 20, &[], 5);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);
    finish(&h, 11).await;
    ticket(&h, "mcp:t20", "widgets#20").await;

    h.github.set_parent(REPO, 12, (REPO, 20));
    relabel(&h, 12, &[FLOW]);
    reconcile(&h).await;

    let f = flow(&h).await;
    assert_eq!(f["queue"], json!([]), "widgets#20's ticket holds it: {f}");
}

#[tokio::test]
async fn a_nested_epics_notice_waits_for_its_skipped_external_sub_issue_to_close() {
    let h = flowing(4);
    for n in [10, 11, 12, 14] {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    issue(&h, REPO, 13, &["blocked: external"], 4);
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    h.github.set_blockers(REPO, 14, &[(REPO, 11)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(titles(&h), ["widgets#12: Issue 12"]);

    finish(&h, 12).await;

    assert!(!told(&h, "mcp:t10").iter().any(|m| m.contains("nested epic widgets#11")), "widgets#13 is open");
    h.github.close_issue(REPO, 13);
    reconcile(&h).await;
    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
}

#[tokio::test]
async fn a_nested_epic_with_an_external_sub_issue_from_the_start_hears_after_the_run_finishes() {
    let h = flowing(4);
    for n in [10, 11, 12] {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    issue(&h, REPO, 13, &["blocked: external"], 4);
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    finish(&h, 12).await;
    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");

    h.github.close_issue(REPO, 13);
    reconcile(&h).await;
    reconcile(&h).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
}

#[tokio::test]
async fn an_epic_launched_under_its_renamed_repo_finds_its_open_run() {
    let h = flowing(4);
    epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let renamed = "acme/gizmos";
    h.github.add_repo(renamed);
    for n in 10..=12 {
        h.github.set_issue(renamed, h.github.issue(REPO, n).unwrap());
    }
    h.github.alias_repo(REPO, renamed);
    h.github.set_parent(renamed, 11, (renamed, 10));
    h.github.set_parent(renamed, 12, (renamed, 10));
    reconcile(&h).await;

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/gizmos#10', project: 'p-widgets' })").await);

    assert_eq!(r["epicRun"]["run"], "run-1", "{r}");
}

#[tokio::test]
async fn an_epic_run_stays_open_for_a_sub_issue_another_run_launched() {
    let h = flowing(4);
    issue(&h, REPO, 10, &[], 1);
    issue(&h, REPO, 11, &[], 2);
    issue(&h, REPO, 12, &[LANE], 3);
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 10));
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert_eq!(titles(&h), ["widgets#12: Issue 12"]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    let r = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(r["preview"]["skipped"][0]["reason"], "inRun", "{r}");

    finish(&h, 11).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let epic_run = runs.as_array().unwrap().iter().find(|r| r["target"]["epic"].is_string()).unwrap();
    assert_eq!(epic_run["state"], "active", "widgets#12 still runs: {runs}");
    finish(&h, 12).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let epic_run = runs.as_array().unwrap().iter().find(|r| r["target"]["epic"].is_string()).unwrap();
    assert_eq!(epic_run["state"], "done", "{runs}");
}

#[tokio::test]
async fn nested_epics_two_levels_deep_are_named_deepest_first_in_one_notice() {
    let h = flowing(4);
    for n in 10..=14 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 12));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_blockers(REPO, 14, &[(REPO, 11)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);

    finish(&h, 13).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epics")).collect();
    assert_eq!(notes.len(), 1, "{:?}", told(&h, "mcp:t10"));
    assert!(notes[0].contains("nested epics widgets#12, then widgets#11"), "{notes:?}");
    h.github.close_issue(REPO, 12);
    h.github.close_issue(REPO, 11);
    reconcile(&h).await;
    assert_eq!(titles(&h).last().unwrap(), "widgets#14: Issue 14");
}

#[tokio::test]
async fn a_short_label_ticket_does_not_watch_another_owners_epic_of_the_same_name() {
    let h = flowing(2);
    epic(&h);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-other", "/src/other")]);
    h.remotes.set("/src/other", "git@github.com:other/widgets.git");
    h.github.add_repo("other/widgets");
    h.github.set_issue("other/widgets", github_issue(5, "Other 5", &[], "2026-10-01T09:00:00Z"));
    result(&h.exec("async () => wf.launchTicket({ issue: 'other/widgets#5', project: 'p-other' })").await);
    ticket(&h, "mcp:t10", "widgets#10").await;

    let r = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);

    assert!(r.get("watchers").is_none(), "an ambiguous short label watches nothing: {r}");
}

#[tokio::test]
async fn a_nested_epics_notice_waits_for_a_watcher_to_join() {
    let h = flowing(4);
    for n in 10..=14 {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 14, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    h.github.set_blockers(REPO, 14, &[(REPO, 11)]);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    finish(&h, 12).await;
    finish(&h, 13).await;

    ticket(&h, "mcp:t10", "widgets#10").await;
    reconcile(&h).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "a watcher that joins later still hears it: {notes:?}");
    reconcile(&h).await;
    assert_eq!(told(&h, "mcp:t10").iter().filter(|m| m.contains("nested epic widgets#11")).count(), 1);
}

#[tokio::test]
async fn a_short_label_ticket_still_watches_its_epic_after_the_repo_is_renamed() {
    let h = flowing(2);
    issue(&h, REPO, 5, &[], 1);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#5' })").await);
    let mut t = inspan::fake::thread("mcp:t10", "running", T0);
    t["projectId"] = json!("p-widgets");
    h.fake.put(t);
    h.wf("mcp:t10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket"})).await;
    let renamed = "acme/gizmos";
    h.github.add_repo(renamed);
    h.github.alias_repo(REPO, renamed);
    for n in 10..=11 {
        issue(&h, renamed, n, &[], n as u32);
    }
    h.github.set_parent(renamed, 11, (renamed, 10));

    let r = result(&h.exec("async () => wf.flow.start({ epic: 'acme/gizmos#10' })").await);

    assert_eq!(r["watchers"], json!(["mcp:t10"]), "{r}");
    assert_eq!(tree_row(&h, "mcp:t10")["isEpicWatcher"], true, "the board flags the same watcher");
}

#[tokio::test]
async fn a_run_counts_a_member_whose_ticket_waits_on_a_person_as_blocked() {
    let h = flowing(4);
    for n in 1..=3 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    issue(&h, REPO, 5, &[FLOW], 5);
    let r = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 3 })").await);
    assert_eq!(r["run"]["state"], "active", "{r}");
    let mut threads = Vec::new();
    for n in 1..=3 {
        threads.push(join_launched(&h, n).await);
    }
    h.wf(&threads[1], "send", json!({"kind": "blocker", "body": "**ACTION NEEDED:** pick a schema"})).await;
    h.wf(&threads[2], "send", json!({"kind": "gate", "gate": "scope", "body": "**ACTION NEEDED:** settle the scope"}))
        .await;
    reconcile(&h).await;

    let f = flow(&h).await;
    let p = &f["runs"][0]["progress"];
    assert_eq!(p, &json!({"total": 3, "running": 1, "blocked": 2, "ready": 0, "waiting": 0, "skipped": 0, "done": 0}));
    let statuses: Vec<&Value> = f["runs"][0]["members"].as_array().unwrap().iter().map(|m| &m["status"]).collect();
    assert!(statuses.iter().all(|s| *s == "running"), "member statuses keep their meaning: {statuses:?}");
    let st = h.app.wf.snapshot().unwrap();
    assert_eq!(st["capacity"]["waitingPersonOpenTickets"], 2, "{st}");
    assert_eq!(st["capacity"]["waitingPersonLaunchOffers"], flow_cards(&h).len(), "{st}");
    assert_eq!(flow_cards(&h).len(), 1, "widgets#5 is offered for the free slot");

    let blocker = st["cards"].as_array().unwrap().iter().find(|c| c["kind"] == "blocker").unwrap();
    h.app.wf.answer(blocker["id"].as_str().unwrap(), "go ahead").await.unwrap();
    let p = flow(&h).await["runs"][0]["progress"].clone();
    assert_eq!((p["running"].clone(), p["blocked"].clone()), (json!(2), json!(1)), "an answered card frees it: {p}");
}

#[tokio::test]
async fn the_board_flow_serves_the_last_good_view_as_stale_when_github_fails() {
    let cold = flowing(2);
    cold.github.fault(Rule::on("flowIssues").fail(Failure::refused("GitHub is down")));
    assert!(cold.app.wf.flow_board().await.is_err(), "no cached view to fall back on");

    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let fresh = h.app.wf.flow_board().await.unwrap();
    assert_eq!(fresh["stale"], false, "{fresh}");
    let synced = fresh["syncedAt"].clone();
    assert!(synced.is_string(), "{fresh}");
    assert_eq!(labels(&fresh["queue"]), ["widgets#1"]);
    assert!(fresh["initiatives"].is_array() && fresh["waitingByCause"]["slot"] == 1, "{fresh}");

    h.clock.advance_minutes(30);
    h.github.fault(Rule::on("flowIssues").fail(Failure::refused("GitHub is down")));
    let cached = h.app.wf.flow_board().await.unwrap();
    assert_eq!(cached["stale"], true, "{cached}");
    assert_eq!(cached["syncedAt"], synced);
    assert_eq!(labels(&cached["queue"]), ["widgets#1"]);

    h.github.clear_faults();
    let again = h.app.wf.flow_board().await.unwrap();
    assert_eq!(again["stale"], false);
    assert_ne!(again["syncedAt"], synced);
}

#[tokio::test]
async fn the_board_flow_never_serves_a_view_from_before_a_flow_write() {
    let h = flowing(4);
    for n in 1..=3 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    h.github.set_body(REPO, 3, "## Flow\n- Blocked by: #1\n");
    let s = crate::board::start(h).await;
    let get_flow = || async {
        let r = s.http.get(format!("{}/api/flow", s.base)).send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };
    let srv = &s;
    let edge = |body: Value| async move {
        let r = srv
            .http
            .post(format!("{}/api/flow/edge", srv.base))
            .header("Origin", &srv.base)
            .header("X-Inspan-CSRF", srv.csrf())
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        r.json::<Value>().await.unwrap()
    };
    let down = || s.h.github.fault(Rule::on("flowIssues").fail(Failure::refused("GitHub is down")));

    let (st, fresh) = get_flow().await;
    assert_eq!((st, labels(&fresh["queue"])), (200, vec!["widgets#1".to_string(), "widgets#2".to_string()]));

    down();
    let added = edge(json!({"action": "add", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"})).await;
    assert_eq!((added["ok"].clone(), added["flow"].clone()), (json!(true), Value::Null), "{added}");
    let (st, after_add) = get_flow().await;
    assert_eq!(st, 502, "a GitHub write drops the view from before it: {after_add}");

    s.h.github.clear_faults();
    let (st, synced) = get_flow().await;
    assert_eq!(
        (st, synced["stale"].clone(), labels(&synced["queue"])),
        (200, json!(false), vec!["widgets#1".to_string()])
    );

    down();
    let dismissed = edge(json!({"action": "dismiss", "from": "acme/widgets#3", "to": "#1", "kind": "blockedBy"})).await;
    assert_eq!(dismissed["status"], "dismissed", "{dismissed}");
    let (st, after_dismiss) = get_flow().await;
    assert_eq!(st, 502, "a dismissed edge drops the view from before it: {after_dismiss}");

    s.h.github.clear_faults();
    s.h.clock.advance_minutes(5);
    let removed = edge(json!({"action": "remove", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"})).await;
    assert_eq!(removed["status"], "removed", "{removed}");
    down();
    let (st, cached) = get_flow().await;
    assert_eq!(st, 200, "{cached}");
    assert_eq!(cached["stale"], true, "{cached}");
    assert_ne!(cached["syncedAt"], synced["syncedAt"], "the write's own read refreshes the fallback: {cached}");
    assert_eq!(labels(&cached["queue"]), ["widgets#1", "widgets#2", "widgets#3"], "{cached}");

    let noop = edge(json!({"action": "restore", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"})).await;
    assert_eq!(noop["status"], "notDismissed", "{noop}");
    let (st, kept) = get_flow().await;
    assert_eq!((st, kept["syncedAt"].clone()), (200, cached["syncedAt"].clone()), "a no-op keeps the fallback: {kept}");
}

#[tokio::test]
async fn a_skip_or_a_peer_write_drops_the_last_good_flow_view() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW, "priority: high"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    let down = || h.github.fault(Rule::on("flowIssues").fail(Failure::refused("GitHub is down")));

    let card = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    assert_eq!(labels(&h.app.wf.flow_board().await.unwrap()["queue"]), ["widgets#1", "widgets#2"]);
    h.app.wf.answer(&card, "skip").await.unwrap();
    down();
    assert!(h.app.wf.flow_board().await.is_err(), "a skip drops the view from before it");

    h.github.clear_faults();
    assert_eq!(labels(&h.app.wf.flow_board().await.unwrap()["queue"]), ["widgets#2"]);
    let peer = h.peer();
    let args = json!({"action": "add", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"});
    assert!(peer.wf.edit_flow_edge(serde_json::from_value(args).unwrap()).await.unwrap().ok);
    down();
    assert!(h.app.wf.flow_board().await.is_err(), "a write through another process drops the view from before it");

    h.github.clear_faults();
    assert_eq!(h.app.wf.flow_board().await.unwrap()["maxTickets"], 1);
    let flow = json!({"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"});
    std::fs::write(h.dir.path().join("inspan-config.json"), json!({"maxTicketsTotal": 8, "flow": flow}).to_string())
        .unwrap();
    h.app.wf.reload_config().await.unwrap();
    down();
    assert!(h.app.wf.flow_board().await.is_err(), "a flow config change drops the view from before it");

    h.github.clear_faults();
    assert_eq!(h.app.wf.flow_board().await.unwrap()["free"], 2);
    std::fs::write(
        h.dir.path().join("inspan-config.json"),
        json!({"maxTicketsTotal": 8, "maxActiveWork": 3, "flow": flow}).to_string(),
    )
    .unwrap();
    h.app.wf.reload_config().await.unwrap();
    down();
    assert!(h.app.wf.flow_board().await.is_err(), "a cap change drops the view from before it");
}

#[tokio::test]
async fn an_auto_launch_moves_the_issue_to_in_progress() {
    let h = flowing_with(1, "auto");
    h.github.set_planning_statuses(REPO, &["Backlog", "Todo", "In progress", "In review", "Done"]);
    issue(&h, REPO, 2, &[FLOW], 2);
    result(&h.exec("async () => wf.issueStatus({ url: 'acme/widgets#2', status: 'Todo' })").await);

    let r = next(&h).await;

    assert_eq!(r["picked"][0]["launched"]["ok"], true, "{r}");
    assert_eq!(r["picked"][0]["launched"]["issueStatus"]["status"], "In progress", "{r}");
    assert_eq!(h.github.issue_status(REPO, 2).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn an_auto_launch_whose_status_write_fails_still_launches_and_says_so() {
    let h = flowing_with(1, "auto");
    h.github.set_planning_statuses(REPO, &["Backlog", "In progress"]);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.fault(Rule::on("setIssueStatus").fail(Failure::typed("FORBIDDEN", "Resource not accessible")));

    let r = next(&h).await;

    assert_eq!(r["picked"][0]["launched"]["ok"], true, "{r}");
    assert_eq!(h.fake.launched().len(), 1);
    let feed = h.app.wf.feed(10).unwrap();
    assert!(
        feed.iter()
            .any(|m| m["head"].as_str().is_some_and(|t| t.contains("launched widgets#2, but its Status did not move"))),
        "{feed:?}"
    );
}

#[tokio::test]
async fn a_triage_launch_whose_reply_was_lost_records_one_read_only_thread_when_resent() {
    let cfg = Config::from_value(json!({
        "flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "ask"}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));

    let e = h.app.wf.start_flow_triage().await.unwrap_err();
    assert!(format!("{e:#}").contains("did not confirm"), "{e:#}");
    assert!(h.app.wf.flow_triage_view().unwrap().is_null());
    assert!(!h.app.store.read_only_thread("launch:1").unwrap());
    assert!(h.fake.sent().is_empty());
    let stored = h.app.store.ask_launches().unwrap();
    assert_eq!(stored.len(), 1, "{stored:?}");
    let again = h.app.wf.start_flow_triage().await.unwrap_err();
    assert!(again.is::<inspan::flow_triage::TriageRunning>(), "{again:#}");

    h.app.wf.resume_launches().await.unwrap();
    let launches = || h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count();
    assert_eq!(launches(), 2);
    let launched = h.fake.launched();
    assert_eq!(launched.len(), 1, "the resend reuses the stored id: {launched:?}");
    assert_eq!(launched[0]["clientRequestId"].as_str(), Some(stored[0].client_request_id.as_str()));
    assert!(h.app.store.read_only_thread("launch:1").unwrap());
    assert!(h.app.store.ask_launches().unwrap().is_empty());
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["threadId"], "launch:1");
    assert!(sent[0]["message"].as_str().unwrap().contains("acme/widgets#2"), "{}", sent[0]);
    let view = h.app.wf.flow_triage_view().unwrap();
    assert_eq!((&view["thread"], &view["status"]), (&json!("launch:1"), &json!("running")), "{view}");

    h.app.wf.resume_launches().await.unwrap();
    assert_eq!((launches(), h.fake.sent().len()), (2, 1));
}

#[tokio::test]
async fn a_profile_label_launches_with_its_profile_and_an_unknown_one_launches_without() {
    let h = flowing_with(2, "auto");
    let cfg = inspan::platform::config_dir_under(&h.dir.path().join("home"), None).join("workflow.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(cfg, json!({"profiles": {"docs": {"passes": []}}}).to_string()).unwrap();
    issue(&h, REPO, 1, &[FLOW, "Profile: DOCS"], 1);
    issue(&h, REPO, 2, &[FLOW, "profile:nope"], 2);

    let g = graph(&h).await;
    assert_eq!(node(&g, "acme/widgets#1")["profile"], "DOCS");
    let f = flow(&h).await;
    assert_eq!(f["queue"][0]["profile"], "DOCS");

    next(&h).await;
    let r = next(&h).await;

    let launched = h.fake.launched();
    assert_eq!(launched.len(), 2, "{r}");
    let message = |i: usize| launched[i]["message"].as_str().unwrap().to_string();
    assert!(message(0).contains("issue: \"acme/widgets#1\", profile: \"docs\""), "{}", message(0));
    assert!(!message(1).contains("profile"), "{}", message(1));
    let warning = r["picked"][0]["profileWarning"].as_str().unwrap();
    assert_eq!(
        warning,
        "Flow launches widgets#2 without its profile:nope label's profile: no profile \"nope\"; profiles are docs"
    );
    let feed = h.app.wf.feed(10).unwrap();
    assert!(feed.iter().any(|m| m["head"] == warning), "{feed:?}");
    let pending = h.app.store.pending_all().unwrap();
    let profile_of = |label: &str| pending.iter().find(|p| p.label == label).unwrap().profile.clone();
    assert_eq!((profile_of("widgets#1").as_deref(), profile_of("widgets#2")), (Some("docs"), None));
}

fn active_capped(active: usize, total: usize, max: usize) -> H {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": total,
        "maxActiveWork": active,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": max, "launch": "ask"},
    }));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h
}

async fn worker(h: &H, ticket: &str, thread: &str) {
    h.fake.put(inspan::fake::thread(thread, "running", T0));
    h.wf(thread, "join", json!({"parent": ticket, "label": format!("{thread} PR"), "role": "worker"})).await;
}

fn capacity(h: &H) -> Value {
    h.app.wf.snapshot().unwrap()["capacity"].clone()
}

fn active_used(h: &H) -> Value {
    capacity(h)["activeWorkUsed"].clone()
}

#[test]
fn max_active_work_defaults_to_the_ticket_cap_and_sits_between_both_caps() {
    let flow = |max: usize| json!({"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": max});
    let old = Config::from_value(json!({"maxTicketsTotal": 6, "flow": flow(6)})).unwrap();
    assert_eq!((old.max_active_work, old.active_work_cap()), (None, 6), "an old config loads unchanged");
    assert_eq!(serde_json::to_value(&old).unwrap()["maxActiveWork"], Value::Null);

    let set = Config::from_value(json!({"maxTicketsTotal": 4, "maxActiveWork": 2, "flow": flow(2)})).unwrap();
    assert_eq!(set.active_work_cap(), 2);

    let e = Config::from_value(json!({"maxTicketsTotal": 4, "maxActiveWork": 5})).unwrap_err();
    assert_eq!(field::of(&e), "maxActiveWork");
    assert!(format!("{e:#}").contains("maxActiveWork (5) must be from 1 to maxTicketsTotal (4)"), "{e:#}");
    assert_eq!(field::of(&Config::from_value(json!({"maxActiveWork": 0})).unwrap_err()), "maxActiveWork");

    let e = Config::from_value(json!({"maxTicketsTotal": 4, "maxActiveWork": 2, "flow": flow(3)})).unwrap_err();
    assert_eq!(field::of(&e), "flow.maxTickets");
    assert!(format!("{e:#}").contains("flow.maxTickets (3) must not exceed maxActiveWork (2)"), "{e:#}");
}

#[tokio::test]
async fn an_old_config_without_max_active_work_reports_both_budgets_alike() {
    let h = capped(3, 2, "ask");
    ticket(&h, "mcp:t8", "gadgets#8").await;

    let st = h.app.wf.snapshot().unwrap();

    assert_eq!(st["maxActiveWork"], 3, "{st}");
    let c = &st["capacity"];
    assert_eq!((&c["slotsUsed"], &c["slotsCap"], &c["slotsFree"]), (&json!(1), &json!(3), &json!(2)), "{c}");
    assert_eq!((&c["activeWorkUsed"], &c["activeWorkCap"], &c["activeWorkFree"]), (&json!(1), &json!(3), &json!(2)));
}

#[tokio::test]
async fn a_ticket_with_two_workers_takes_two_execution_slots_and_the_flow_waits_at_the_cap() {
    let h = active_capped(2, 4, 2);
    issue(&h, REPO, 1, &[FLOW], 1);
    ticket(&h, "mcp:t8", "gadgets#8").await;
    worker(&h, "mcp:t8", "mcp:w1").await;
    assert_eq!(active_used(&h), 1, "the first worker takes over its ticket's slot");

    worker(&h, "mcp:t8", "mcp:w2").await;

    let c = capacity(&h);
    assert_eq!((&c["slotsUsed"], &c["activeWorkUsed"], &c["activeWorkFree"]), (&json!(1), &json!(2), &json!(0)), "{c}");
    assert_eq!(c["activeRunningWorkers"], 2, "running workers, not tickets with one: {c}");
    assert_eq!(flow(&h).await["free"], 0);
    let r = next(&h).await;
    assert_eq!(r["picked"], json!([]), "{r}");
    let why = r["reason"].as_str().unwrap();
    assert!(why.contains("2 execution slots are in use, at the maxActiveWork cap of 2"), "{why}");
    assert!(flow_cards(&h).is_empty());

    h.wf("mcp:w2", "send", json!({"kind": "handoff", "body": "merged"})).await;

    assert_eq!(active_used(&h), 1);
    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#1"], "the worker's handoff frees a pick");
}

#[tokio::test]
async fn a_paused_ticket_frees_its_execution_slot_for_a_flow_pick() {
    let h = active_capped(2, 4, 2);
    issue(&h, REPO, 1, &[FLOW], 1);
    ticket(&h, "mcp:t8", "gadgets#8").await;
    ticket(&h, "mcp:t9", "gadgets#9").await;
    assert_eq!(next(&h).await["picked"], json!([]), "two idle tickets keep their slots");

    h.wf("mcp:t8", "pause", json!({})).await;

    let c = capacity(&h);
    assert_eq!((&c["slotsUsed"], &c["activeWorkUsed"]), (&json!(2), &json!(1)), "{c}");
    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#1"], "the pause itself runs a pick");
    let card = flow_cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    h.wf("mcp:t8", "pause", json!({"paused": false})).await;
    assert_eq!(active_used(&h), 3, "a resumed ticket takes its slot back past the cap; nothing is stopped");
}

#[tokio::test]
async fn a_ticket_at_the_execution_cap_still_opens_more_workers_and_launches_still_go_through() {
    let h = active_capped(2, 4, 2);
    ticket(&h, "mcp:t8", "gadgets#8").await;
    ticket(&h, "mcp:t9", "gadgets#9").await;
    worker(&h, "mcp:t8", "mcp:w1").await;

    for n in 2..=3 {
        let r = h.wf("mcp:t8", "openChild", json!({"role": "worker", "label": format!("gadgets#8 PR {n}")})).await;
        assert!(r["brief"].is_string(), "the cap is soft for a ticket's own workers: {r}");
    }

    assert_eq!(active_used(&h), 4, "both pending workers count: {}", capacity(&h));
    assert_eq!(capacity(&h)["activeWorkFree"], 0);
    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await);
    assert_eq!(r["ok"], true, "a manual launch checks maxTicketsTotal only: {r}");
    assert_eq!(capacity(&h)["slotsUsed"], 3);
}

#[tokio::test]
async fn a_flow_run_takes_no_more_slots_than_max_active_work() {
    let h = active_capped(2, 4, 2);
    diamond(&h);

    let e = err_text(&h.exec("async () => wf.flow.preview({ lane: 'alpha', slots: 3 })").await).to_string();

    assert!(e.contains("a flow run's slots (3) must not exceed maxActiveWork (2)"), "{e}");
}

#[tokio::test]
async fn a_paused_flow_ticket_frees_its_max_tickets_slot_too() {
    let h = active_capped(2, 4, 2);
    for n in 1..=3 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    ticket(&h, "mcp:t1", "widgets#1").await;
    ticket(&h, "mcp:t2", "widgets#2").await;
    assert_eq!(flow(&h).await["free"], 0);

    h.wf("mcp:t1", "pause", json!({})).await;

    let f = flow(&h).await;
    assert_eq!(f["free"], 1, "{f}");
    assert_eq!(labels(&f["running"]), ["widgets#1", "widgets#2"], "a paused ticket stays a flow ticket");
    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#3"]);
}

#[tokio::test]
async fn closing_a_worker_from_its_ticket_frees_an_execution_slot_for_a_pick() {
    let h = active_capped(2, 4, 2);
    issue(&h, REPO, 1, &[FLOW], 1);
    ticket(&h, "mcp:t8", "gadgets#8").await;
    worker(&h, "mcp:t8", "mcp:w1").await;
    worker(&h, "mcp:t8", "mcp:w2").await;
    assert!(flow_cards(&h).is_empty());

    h.wf("mcp:t8", "close", json!({"child": "mcp:w2"})).await;

    assert_eq!(active_used(&h), 1);
    assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#1"]);
}

#[tokio::test]
async fn a_flow_launch_rechecks_execution_slots_when_it_reserves_its_label() {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 4,
        "maxActiveWork": 2,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "auto"},
    }));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    ticket(&h, "mcp:t8", "gadgets#8").await;
    issue(&h, REPO, 1, &[FLOW], 1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (picked, ()) = within("the flow pick", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            worker(&h, "mcp:t8", "mcp:w1").await;
            worker(&h, "mcp:t8", "mcp:w2").await;
            gate.release();
        })
    })
    .await;

    assert!(h.fake.launched().is_empty(), "{picked}");
    let launched = &picked["picked"][0]["launched"];
    assert_eq!(launched["atCap"], true, "{picked}");
    assert!(launched["error"].as_str().unwrap().contains("at the maxActiveWork cap of 2"), "{picked}");
}

async fn renamed_run_with_old_slug_watcher() -> H {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.alias_repo(REPO, GIZMOS);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [GIZMOS, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    h.remotes.set("/src/widgets", "git@github.com:acme/gizmos.git");
    let mut th = inspan::fake::thread("mcp:w10", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:w10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:w10")["repo"], GIZMOS);
    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:w10"));
    h
}

const GIZMOS: &str = "acme/gizmos";

#[tokio::test]
async fn the_board_adds_the_renamed_repos_slug_beside_an_old_slug_issue() {
    let h = renamed_run_with_old_slug_watcher().await;
    for (thread, label, identity) in [
        ("mcp:o10", "widgets#10", json!({"issue": "acme/widgets#10"})),
        ("mcp:o11", "gizmos#11", json!({"issue": "acme/gizmos#11", "parentIssue": "acme/widgets#10"})),
    ] {
        let mut th = inspan::fake::thread(thread, "running", T0);
        th["projectId"] = json!("p-widgets");
        h.fake.put(th);
        let mut join = json!({"parent": BOARD, "label": label, "role": "ticket"});
        join.as_object_mut().unwrap().extend(identity.as_object().unwrap().clone());
        h.wf(thread, "join", join).await;
    }
    h.app.wf.board_tick().await.unwrap();

    let (o10, o11) = (tree_row(&h, "mcp:o10"), tree_row(&h, "mcp:o11"));
    assert_eq!((&o10["issue"], &o10["liveIssue"]), (&json!("acme/widgets#10"), &json!("acme/gizmos#10")), "{o10}");
    assert_eq!(o10["isEpicWatcher"], true, "{o10}");
    assert_eq!(o11["parentIssue"], "acme/widgets#10", "{o11}");
    assert_eq!(o11["liveParentIssue"], "acme/gizmos#10", "{o11}");
    assert!(o11.get("liveIssue").is_none(), "an issue already on the live slug gets no twin: {o11}");
}

#[tokio::test]
async fn the_board_keeps_an_old_slug_that_github_confirms_as_its_own_repo() {
    let h = renamed_run_with_old_slug_watcher().await;
    h.github.add_repo(REPO);
    h.github.unalias_repo(REPO);
    h.github.set_issue(REPO, github_issue(10, "Recreated 10", &[], "2026-10-01T09:00:00Z"));
    h.fake.put(inspan::fake::thread("mcp:r10", "running", T0));
    h.wf(
        "mcp:r10",
        "join",
        json!({"parent": BOARD, "label": "acme/widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;
    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();

    assert!(tree_row(&h, "mcp:r10").get("liveIssue").is_none(), "{}", tree_row(&h, "mcp:r10"));
}

#[tokio::test]
async fn an_old_slug_label_watcher_known_only_from_run_members_hears_the_cancel() {
    let h = renamed_run_with_old_slug_watcher().await;

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn an_old_slug_label_watcher_known_only_from_run_members_hears_the_finish() {
    let h = renamed_run_with_old_slug_watcher().await;
    for n in 11..=12 {
        h.github.close_issue(GIZMOS, n);
    }

    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#11", "role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "merged"})).await;

    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");
    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("finished")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn a_ticket_on_a_recreated_old_slug_hears_nothing_of_the_moved_runs_end() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.alias_repo(REPO, GIZMOS);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    h.github.unalias_repo(REPO);
    for n in 10..=12 {
        issue(&h, REPO, n, &[], n as u32);
    }
    h.reopen();
    reconcile(&h).await;
    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    assert!(r["epicRun"]["run"].is_null(), "a launch on the recreated slug is not briefed as the run's watcher: {r}");
    let u10 = join_launched(&h, 10).await;
    h.wf(
        "mcp:g10",
        "join",
        json!({"parent": BOARD, "label": "gizmos#10", "role": "ticket", "issue": "acme/gizmos#10"}),
    )
    .await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:g10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:g10"));

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(
        told(&h, "mcp:g10").iter().any(|m| m.contains("epic acme/gizmos#10 was cancelled")),
        "{:?}",
        told(&h, "mcp:g10")
    );
    assert!(!told(&h, &u10).iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, &u10));
}

fn rename_unseen_then_old_slug_taken(h: &mut H) {
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.set_parent(GIZMOS, 11, (GIZMOS, 10));
    h.github.set_parent(GIZMOS, 12, (GIZMOS, 10));
    h.github.set_blockers(GIZMOS, 12, &[(GIZMOS, 11)]);
    h.github.remove_repo(REPO);
    for n in 10..=12 {
        issue(h, REPO, n, &[], n as u32);
    }
    h.reopen();
}

#[tokio::test]
async fn a_run_never_saved_after_a_rename_keeps_its_epic_once_an_unrelated_repo_takes_the_old_slug() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_unseen_then_old_slug_taken(&mut h);
    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    assert!(r["epicRun"]["run"].is_null(), "the unrelated repo's #10 is not the run's epic: {r}");
    let u10 = join_launched(&h, 10).await;
    h.fake.put(inspan::fake::thread("mcp:g10", "running", T0));
    h.wf(
        "mcp:g10",
        "join",
        json!({"parent": BOARD, "label": "gizmos#10", "role": "ticket", "issue": "acme/gizmos#10"}),
    )
    .await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:g10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:g10"));
    assert_ne!(tree_row(&h, &u10)["isEpicWatcher"], true, "{}", tree_row(&h, &u10));
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let repos: Vec<&str> = runs[0]["members"].as_array().unwrap().iter().map(|m| m["repo"].as_str().unwrap()).collect();
    assert_eq!(repos, [GIZMOS, GIZMOS], "{runs}");
    assert_eq!(runs[0]["target"]["epic"], "acme/gizmos#10", "{runs}");
    assert_eq!(runs[0]["members"][0]["url"], "https://github.com/acme/gizmos/issues/11", "{runs}");

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(
        told(&h, "mcp:g10").iter().any(|m| m.contains("epic acme/gizmos#10 was cancelled")),
        "{:?}",
        told(&h, "mcp:g10")
    );
    assert!(!told(&h, &u10).iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, &u10));
}

#[tokio::test]
async fn a_watcher_told_before_the_rename_still_hears_the_run_once_its_old_slug_is_taken() {
    let mut h = flowing(2);
    epic(&h);
    h.fake.put(inspan::fake::thread("mcp:w10", "running", T0));
    h.wf(
        "mcp:w10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("started")), "{:?}", told(&h, "mcp:w10"));
    rename_unseen_then_old_slug_taken(&mut h);
    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:w10"));

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn a_live_run_never_launches_the_issue_that_took_a_members_old_slug() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.set_parent(GIZMOS, 11, (GIZMOS, 10));
    h.github.set_parent(GIZMOS, 12, (GIZMOS, 10));
    h.github.set_blockers(GIZMOS, 12, &[(GIZMOS, 11)]);
    h.github.remove_repo(REPO);
    issue(&h, REPO, 12, &[FLOW], 12);

    reconcile(&h).await;
    next(&h).await;

    assert!(!titles(&h).iter().any(|t| t.starts_with("widgets#12")), "{:?}", titles(&h));
}

#[tokio::test]
async fn a_run_whose_issues_github_cannot_place_tells_no_watcher_by_slug() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.fault(Rule::on("issueNodes").fail(Failure::down("GitHub is unreachable")));
    rename_unseen_then_old_slug_taken(&mut h);
    reconcile(&h).await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf(
        "mcp:u10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(!told(&h, "mcp:u10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:u10"));
}

#[tokio::test]
async fn a_run_does_not_finish_on_the_replacement_of_a_sub_issue_that_had_a_ticket() {
    let mut h = flowing(2);
    epic(&h);
    ticket(&h, "mcp:t11", "widgets#11").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(labels(&runs[0]["members"]), ["widgets#12"], "{runs}");
    rename_unseen_then_old_slug_taken(&mut h);
    h.github.close_issue(REPO, 11);
    h.github.close_issue(GIZMOS, 12);

    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();
    next(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["state"], "done", "gizmos#11 is still open: {runs}");
}

fn rename_live_then_old_slug_taken(h: &H) {
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.set_parent(GIZMOS, 11, (GIZMOS, 10));
    h.github.set_parent(GIZMOS, 12, (GIZMOS, 10));
    h.github.set_blockers(GIZMOS, 12, &[(GIZMOS, 11)]);
    h.github.remove_repo(REPO);
    for n in 10..=12 {
        issue(h, REPO, n, &[], n as u32);
    }
}

#[tokio::test]
async fn launching_the_issue_that_took_the_epics_old_slug_does_not_join_the_run() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_live_then_old_slug_taken(&h);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert!(r["epicRun"]["run"].is_null(), "{r}");
}

#[tokio::test]
async fn launching_the_moved_epic_before_inspan_sees_the_move_joins_the_run() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.remove_repo(REPO);
    h.github.add_repo(REPO);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/gizmos#10', project: 'p-widgets' })").await);

    assert_eq!(r["epicRun"]["run"], "run-1", "{r}");
}

#[tokio::test]
async fn a_cancel_whose_scoped_lookup_is_rate_limited_still_places_its_members() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.fault(Rule::on("issueNodes").call(1).fail(Failure::typed("RATE_LIMITED", "API rate limit exceeded")));

    let r = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    let stuck: Vec<&Value> = r["optOut"].as_array().unwrap().iter().filter(|o| o["status"] == "error").collect();
    assert!(stuck.is_empty(), "{r}");
}

#[tokio::test]
async fn launching_the_epics_node_under_another_issue_number_does_not_join_the_run() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let mut moved = h.github.issue(REPO, 10).unwrap();
    moved["number"] = json!(30);
    h.github.update_issue(REPO, 10, json!({"id": "I_left_behind"}));
    h.github.set_issue(GIZMOS, moved);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/gizmos#30', project: 'p-widgets' })").await);

    assert!(r["epicRun"]["run"].is_null(), "{r}");
}

#[tokio::test]
async fn a_start_does_not_claim_a_members_slug_another_issue_took_mid_start() {
    let h = flowing(2);
    for n in 1..=2 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));

    let (r, ()) = within("the start", async {
        tokio::join!(h.exec("async () => wf.flow.start({ lane: 'alpha' })"), async {
            gate.arrived().await;
            h.github.update_issue(REPO, 1, json!({"id": "I_replacement"}));
            relabel(&h, 1, &[LANE, FLOW]);
            gate.release();
        })
    })
    .await;

    let r = result(&r);
    assert_eq!(r["run"]["optedIn"], json!(["acme/widgets#2"]), "{r}");
}

#[tokio::test]
async fn a_finished_runs_nested_epic_hears_of_its_moved_sub_issue_after_a_restart() {
    let mut h = flowing(4);
    for n in [10, 11, 12] {
        issue(&h, REPO, n, &[], n as u32 - 9);
    }
    issue(&h, REPO, 13, &["blocked: external"], 4);
    h.github.set_parent(REPO, 11, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 11));
    h.github.set_parent(REPO, 13, (REPO, 11));
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    finish(&h, 12).await;
    assert_eq!(result(&h.exec("async () => wf.flow.runs()").await)[0]["state"], "done");
    h.github.add_repo(GIZMOS);
    for n in 10..=13 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.set_parent(GIZMOS, 11, (GIZMOS, 10));
    for n in [12, 13] {
        h.github.set_parent(GIZMOS, n, (GIZMOS, 11));
    }
    h.github.remove_repo(REPO);
    for n in 10..=13 {
        issue(&h, REPO, n, &[], n as u32);
    }
    h.reopen();
    h.github.close_issue(GIZMOS, 13);

    h.app.wf.board_tick().await.unwrap();
    reconcile(&h).await;
    reconcile(&h).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic gizmos#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
}

#[tokio::test]
async fn a_run_does_not_finish_on_a_stale_slug_of_a_member_github_once_could_not_find() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let t11 = join_launched(&h, 11).await;
    let ids: Vec<Value> = [11, 12].map(|n| h.github.issue(REPO, n).unwrap()["id"].clone()).to_vec();
    for n in [11, 12] {
        h.github.update_issue(REPO, n, json!({"id": format!("I_hidden_{n}")}));
    }
    h.clock.advance_minutes(11);
    h.app.wf.board_tick().await.unwrap();
    for (n, id) in [11, 12].into_iter().zip(ids) {
        h.github.update_issue(REPO, n, json!({ "id": id }));
    }
    reconcile(&h).await;
    h.github.fault(Rule::on("issueNodes").fail(Failure::down("GitHub is unreachable")));
    rename_live_then_old_slug_taken(&h);
    for n in [11, 12] {
        h.github.close_issue(REPO, n);
    }
    h.wf(&t11, "send", json!({"kind": "handoff", "body": "paused"})).await;

    next(&h).await;
    next(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["state"], "done", "{runs}");
}

#[tokio::test]
async fn a_slow_watcher_lookup_at_join_holds_up_no_other_join() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    issue(&h, REPO, 13, &[], 4);
    for t in ["mcp:w10", "mcp:w13"] {
        h.fake.put(inspan::fake::thread(t, "running", T0));
    }
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let join = |t: &'static str, n: u64| {
        h.wf(t, "join", json!({"parent": BOARD, "label": format!("widgets#{n}"), "role": "ticket", "issue": format!("acme/widgets#{n}")}))
    };

    within("the joins", async {
        tokio::join!(join("mcp:w10", 10), async {
            gate.arrived().await;
            join("mcp:w13", 13).await;
            gate.release();
        })
    })
    .await;
}

#[tokio::test]
async fn a_ticket_that_joins_on_the_epic_after_the_start_stays_its_watcher_past_the_rename() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.fake.put(inspan::fake::thread("mcp:w10", "running", T0));
    h.wf(
        "mcp:w10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;
    rename_unseen_then_old_slug_taken(&mut h);
    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn a_cancel_github_cannot_place_leaves_the_replacements_label_and_reports_a_retry() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.fault(Rule::on("issueNodes").fail(Failure::down("GitHub is unreachable")));
    rename_unseen_then_old_slug_taken(&mut h);
    issue(&h, REPO, 12, &[FLOW], 12);
    reconcile(&h).await;

    let r = result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    let stuck: Vec<&Value> = r["optOut"].as_array().unwrap().iter().filter(|o| o["status"] == "error").collect();
    assert_eq!(stuck.len(), 2, "{r}");
    let labels = &h.github.issue(REPO, 12).unwrap()["labels"]["nodes"];
    assert!(labels.as_array().unwrap().iter().any(|l| l["name"] == FLOW), "{labels}");
}

#[tokio::test]
async fn a_run_does_not_finish_while_github_cannot_place_a_sub_issue_that_had_a_ticket() {
    let mut h = flowing(2);
    epic(&h);
    ticket(&h, "mcp:t11", "widgets#11").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.fault(Rule::on("issueNodes").fail(Failure::down("GitHub is unreachable")));
    rename_unseen_then_old_slug_taken(&mut h);
    h.github.close_issue(REPO, 11);
    h.github.close_issue(GIZMOS, 12);

    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();
    next(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["state"], "done", "{runs}");
}

#[tokio::test]
async fn a_running_service_finds_a_moved_epic_within_the_recheck_interval() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_live_then_old_slug_taken(&h);

    h.clock.advance_minutes(11);
    h.app.wf.board_tick().await.unwrap();

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["target"]["epic"], "acme/gizmos#10", "{runs}");
}

#[tokio::test]
async fn a_ticket_joining_on_the_epics_old_slug_after_a_live_rename_is_not_the_runs_watcher() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_live_then_old_slug_taken(&h);
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf(
        "mcp:u10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(!told(&h, "mcp:u10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:u10"));
}

#[tokio::test]
async fn a_live_run_does_not_finish_on_a_stale_read_of_its_members_old_slug() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let t11 = join_launched(&h, 11).await;
    rename_live_then_old_slug_taken(&h);
    h.wf(&t11, "send", json!({"kind": "handoff", "body": "paused"})).await;

    next(&h).await;
    next(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["state"], "done", "{runs}");
}

#[tokio::test]
async fn a_live_run_does_not_finish_on_the_closed_replacement_of_a_tracked_sub_issue() {
    let h = flowing(2);
    epic(&h);
    issue(&h, TOOLS, 12, &[], 12);
    h.github.set_parent(TOOLS, 12, (REPO, 10));
    h.github.set_parent(REPO, 12, (REPO, 99));
    ticket(&h, "mcp:t11", "widgets#11").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(labels(&runs[0]["members"]), ["tools#12"], "{runs}");
    rename_live_then_old_slug_taken(&h);
    h.github.close_issue(REPO, 11);
    h.github.close_issue(TOOLS, 12);
    h.wf("mcp:t11", "send", json!({"kind": "handoff", "body": "paused"})).await;

    next(&h).await;
    next(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["state"], "done", "gizmos#11 is still open: {runs}");
}

#[tokio::test]
async fn a_ticket_joining_on_a_middle_name_inspan_never_saw_stays_the_runs_watcher() {
    let sprockets = "acme/sprockets";
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_live_then_old_slug_taken(&h);
    h.fake.put(inspan::fake::thread("mcp:g10", "running", T0));
    h.wf(
        "mcp:g10",
        "join",
        json!({"parent": BOARD, "label": "gizmos#10", "role": "ticket", "issue": "acme/gizmos#10"}),
    )
    .await;
    h.github.add_repo(sprockets);
    for n in 10..=12 {
        h.github.set_issue(sprockets, h.github.issue(GIZMOS, n).unwrap());
    }
    h.github.remove_repo(GIZMOS);
    for n in 10..=12 {
        issue(&h, GIZMOS, n, &[], n as u32);
    }

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:g10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:g10"));
}

#[tokio::test]
async fn a_cancel_leaves_the_label_on_an_issue_that_took_a_members_slug_mid_cancel() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));

    let (r, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            rename_live_then_old_slug_taken(&h);
            for n in 11..=12 {
                issue(&h, REPO, n, &[FLOW], n as u32);
            }
            gate.release();
        })
    })
    .await;

    let r = result(&r);
    let stuck = r["optOut"].as_array().unwrap().iter().filter(|o| o["status"] == "error").count();
    assert!(stuck >= 1, "{r}");
    for n in 11..=12 {
        let labels = &h.github.issue(REPO, n).unwrap()["labels"]["nodes"];
        assert!(labels.as_array().unwrap().iter().any(|l| l["name"] == FLOW), "widgets#{n}: {labels}");
    }
}

#[tokio::test]
async fn a_run_follows_its_epic_past_a_middle_name_another_repo_reused() {
    let sprockets = "acme/sprockets";
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.alias_repo(REPO, GIZMOS);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    h.github.add_repo(sprockets);
    for n in 10..=12 {
        h.github.set_issue(sprockets, h.github.issue(GIZMOS, n).unwrap());
    }
    h.github.set_parent(sprockets, 11, (sprockets, 10));
    h.github.set_parent(sprockets, 12, (sprockets, 10));
    h.github.remove_repo(GIZMOS);
    h.github.unalias_repo(REPO);
    for n in 10..=12 {
        issue(&h, GIZMOS, n, &[], n as u32);
        issue(&h, REPO, n, &[], n as u32);
    }
    h.reopen();
    reconcile(&h).await;
    for (thread, issue) in [("mcp:s10", "acme/sprockets#10"), ("mcp:g10", "acme/gizmos#10")] {
        h.fake.put(inspan::fake::thread(thread, "running", T0));
        h.wf(thread, "join", json!({"parent": BOARD, "label": issue, "role": "ticket", "issue": issue})).await;
    }
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:s10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:s10"));
    assert_ne!(tree_row(&h, "mcp:g10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:g10"));

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(
        told(&h, "mcp:s10").iter().any(|m| m.contains("epic acme/sprockets#10 was cancelled")),
        "{:?}",
        told(&h, "mcp:s10")
    );
    assert!(!told(&h, "mcp:g10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:g10"));
}

async fn an_unconfirmed_old_slug_ticket_after(failure: Failure) {
    let h = renamed_run_with_old_slug_watcher().await;
    h.github.fault(Rule::on("repoCanonical").fail(failure));
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "acme/widgets#10", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(!told(&h, "mcp:u10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:u10"));
}

#[tokio::test]
async fn a_ticket_on_an_old_slug_github_cannot_confirm_hears_nothing_of_the_moved_runs_end() {
    an_unconfirmed_old_slug_ticket_after(Failure::down("GitHub is unreachable")).await;
}

#[tokio::test]
async fn a_ticket_on_an_old_slug_github_answers_with_an_error_hears_nothing_of_the_moved_runs_end() {
    an_unconfirmed_old_slug_ticket_after(Failure::typed("RATE_LIMITED", "API rate limit exceeded")).await;
}

async fn a_run_moved_off_a_cached_redirect() -> H {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.set_parent(GIZMOS, 11, (GIZMOS, 10));
    h.github.set_parent(GIZMOS, 12, (GIZMOS, 10));
    h.github.set_blockers(GIZMOS, 12, &[(GIZMOS, 11)]);
    h.github.remove_repo(REPO);
    h.github.alias_repo(REPO, GIZMOS);
    reconcile(&h).await;
    h.clock.advance_minutes(11);
    h.app.wf.board_tick().await.unwrap();
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    h.github.unalias_repo(REPO);
    h.github.add_repo(REPO);
    for n in 10..=12 {
        issue(&h, REPO, n, &[], n as u32);
    }
    h
}

#[tokio::test]
async fn a_launch_on_a_slug_recreated_since_its_redirect_was_cached_is_not_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    for n in 11..=12 {
        h.github.close_issue(REPO, n);
    }

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    assert!(r["epicRun"]["run"].is_null(), "a launch on the recreated slug is not briefed as the run's watcher: {r}");
    let u10 = join_launched(&h, 10).await;
    let row = tree_row(&h, &u10);
    assert!(row["isEpicWatcher"].is_null(), "{row}");

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(!told(&h, &u10).iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, &u10));
}

#[tokio::test]
async fn a_launch_on_a_cached_redirect_github_cannot_recheck_is_not_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.github.alias_repo(REPO, GIZMOS);
    h.github.fault(Rule::on("repoCanonical").fail(Failure::down("GitHub is unreachable")));
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is unreachable")));

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    assert!(r["epicRun"]["run"].is_null(), "an unchecked slug is not briefed as the run's watcher: {r}");
    let u10 = join_launched(&h, 10).await;
    let row = tree_row(&h, &u10);
    assert!(row["isEpicWatcher"].is_null(), "{row}");
}

#[tokio::test]
async fn a_launch_on_a_cached_redirect_github_still_confirms_is_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.github.alias_repo(REPO, GIZMOS);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    assert_eq!(r["epicRun"]["run"], "run-1", "{r}");
    let u10 = join_launched(&h, 10).await;
    assert_eq!(tree_row(&h, &u10)["isEpicWatcher"], true, "{}", tree_row(&h, &u10));
}

#[tokio::test]
async fn a_ticket_joining_on_a_slug_recreated_since_its_redirect_was_cached_is_not_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));

    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": REPO_10})).await;

    let row = tree_row(&h, "mcp:u10");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert!(!told(&h, "mcp:u10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:u10"));
}

const REPO_10: &str = "acme/widgets#10";

#[tokio::test]
async fn the_board_pass_rechecks_the_slug_of_a_label_ticket_before_flagging_it_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    let mut th = inspan::fake::thread("mcp:u10", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket"})).await;

    h.app.wf.board_tick().await.unwrap();

    let row = tree_row(&h, "mcp:u10");
    assert_eq!(row["repo"], REPO, "{row}");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
}

#[tokio::test]
async fn a_launch_on_a_slug_github_now_sends_to_the_recreated_repo_is_not_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.github.alias_repo(REPO, GIZMOS);
    h.github.alias_repo("acme/legacy", GIZMOS);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/legacy#999', project: 'p-widgets' })").await);
    h.github.unalias_repo(REPO);
    h.github.alias_repo("acme/legacy", REPO);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/legacy#10', project: 'p-widgets' })").await);

    assert!(r["epicRun"]["run"].is_null(), "{r}");
}

#[tokio::test]
async fn the_board_pass_rechecks_the_slug_a_full_issue_label_names() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": REPO_10, "role": "ticket"})).await;

    h.app.wf.board_tick().await.unwrap();

    let row = tree_row(&h, "mcp:u10");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
}

#[tokio::test]
async fn a_launch_on_an_old_slug_github_answers_not_found_for_is_not_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.github.remove_repo(REPO);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10', project: 'p-widgets' })").await);

    assert!(r["epicRun"]["run"].is_null(), "{r}");
}

#[tokio::test]
async fn the_board_pass_rechecks_the_slugs_a_short_label_can_name() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket"})).await;

    h.app.wf.board_tick().await.unwrap();

    let row = tree_row(&h, "mcp:u10");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
}

#[tokio::test]
async fn a_launch_through_a_cached_chain_longer_than_the_rechecked_hops_is_not_the_runs_watcher() {
    let mut h = a_run_moved_off_a_cached_redirect().await;
    let slugs = ["acme/aa", "acme/bb", "acme/cc", "acme/dd", "acme/ee", "acme/ff", GIZMOS];
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 10,
        "flow": {"repos": slugs, "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    for repo in slugs {
        h.github.add_repo(repo);
    }
    for pair in slugs.windows(2) {
        h.github.alias_repo(pair[0], pair[1]);
    }
    h.github.alias_repo("acme/aa", GIZMOS);
    graph(&h).await;
    h.github.unalias_repo("acme/bb");
    issue(&h, "acme/bb", 10, &[], 1);
    h.github.alias_repo("acme/aa", "acme/bb");

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/aa#10', project: 'p-widgets' })").await);

    assert!(r["epicRun"]["run"].is_null(), "{r}");
}

#[tokio::test]
async fn a_watcher_on_a_slug_github_hid_is_flagged_again_once_github_redirects_it() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.github.alias_repo(REPO, GIZMOS);
    ticket(&h, "mcp:w10", REPO_10).await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true);
    h.github.remove_repo(REPO);
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:w10")["isEpicWatcher"].is_null());

    h.github.alias_repo(REPO, GIZMOS);
    h.app.wf.board_tick().await.unwrap();

    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:w10"));
}

#[tokio::test]
async fn a_short_label_both_a_moved_and_a_recreated_repo_can_name_is_not_the_runs_watcher() {
    let dest = "other/widgets";
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.add_repo(dest);
    for n in 10..=12 {
        h.github.set_issue(dest, h.github.issue(REPO, n).unwrap());
    }
    h.github.alias_repo(REPO, dest);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    h.github.unalias_repo(REPO);
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [dest, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    h.remotes.set("/src/widgets", "git@github.com:other/widgets.git");
    ticket(&h, "mcp:ambiguous10", "widgets#10").await;

    h.app.wf.board_tick().await.unwrap();

    let row = tree_row(&h, "mcp:ambiguous10");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert!(
        !told(&h, "mcp:ambiguous10").iter().any(|m| m.contains("was cancelled")),
        "{:?}",
        told(&h, "mcp:ambiguous10")
    );
}

#[tokio::test]
async fn a_bare_label_is_not_the_runs_watcher_while_its_old_same_named_slug_is_unchecked() {
    let dest = "other/widgets";
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.add_repo(dest);
    for n in 10..=12 {
        h.github.set_issue(dest, h.github.issue(REPO, n).unwrap());
    }
    h.github.alias_repo(REPO, dest);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    h.github.remove_repo(REPO);
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [dest, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    h.remotes.set("/src/widgets", "git@github.com:other/widgets.git");
    ticket(&h, "mcp:bare10", "widgets#10").await;

    h.app.wf.board_tick().await.unwrap();

    let row = tree_row(&h, "mcp:bare10");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert!(!told(&h, "mcp:bare10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:bare10"));
}

#[tokio::test]
async fn a_cancel_notice_rechecks_a_slug_github_hid_and_reaches_its_watcher_once_it_redirects_again() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.github.alias_repo(REPO, GIZMOS);
    ticket(&h, "mcp:w10", REPO_10).await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true);
    h.github.remove_repo(REPO);
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:w10")["isEpicWatcher"].is_null());
    h.github.alias_repo(REPO, GIZMOS);

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn a_cancel_notice_rechecks_a_moved_slug_the_board_confirmed_as_its_own_repo() {
    let h = a_run_moved_off_a_cached_redirect().await;
    ticket(&h, "mcp:w10", REPO_10).await;
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:w10")["isEpicWatcher"].is_null());
    h.github.remove_repo(REPO);
    h.github.alias_repo(REPO, GIZMOS);

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn a_dispatch_rechecks_the_boards_watcher_slugs_before_it_checks_the_ticket_cap() {
    let mut h = a_run_moved_off_a_cached_redirect().await;
    h.github.alias_repo(REPO, GIZMOS);
    ticket(&h, "mcp:w10", REPO_10).await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true);
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 2,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true);
    h.github.remove_repo(REPO);

    let request = "async () => wf.dispatch({ project: 'p-widgets', request: 'Cut a release.', title: 'release' })";
    let err = err_text(&h.exec(request).await).to_string();

    assert!(err.contains("at the maxTicketsTotal cap of 2"), "{err}");
}

#[tokio::test]
async fn a_launch_at_the_cap_rechecks_a_ticket_whose_slug_github_redirects_to_the_run_again() {
    let mut h = a_run_moved_off_a_cached_redirect().await;
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 2,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    ticket(&h, "mcp:w10", REPO_10).await;
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:w10")["isEpicWatcher"].is_null());
    h.github.alias_repo(REPO, GIZMOS);
    issue(&h, TOOLS, 5, &[], 5);
    issue(&h, TOOLS, 6, &[], 6);
    h.github.set_parent(TOOLS, 6, (TOOLS, 5));

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/tools#5', project: 'p-widgets' })").await);

    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["epicRun"]["preview"]["target"]["epic"], "acme/tools#5", "the epic-preview claim rechecks too: {r}");
}

#[tokio::test]
async fn answering_a_launch_card_at_the_cap_rechecks_a_ticket_whose_slug_redirects_to_the_run_again() {
    let mut h = a_run_moved_off_a_cached_redirect().await;
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 3,
        "flow": {"repos": [TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    ticket(&h, "mcp:w10", "widgets#10").await;
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:w10")["isEpicWatcher"].is_null());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    issue(&h, TOOLS, 5, &[FLOW], 5);
    let card = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    ticket(&h, "mcp:t9", "other#9").await;
    let u11 = join_launched(&h, 11).await;
    h.wf(&u11, "send", json!({"kind": "handoff", "body": "done"})).await;
    ticket(&h, "mcp:t8", "other#8").await;
    h.github.alias_repo(REPO, GIZMOS);

    let r = h.app.wf.answer(&card, "launch").await.unwrap();

    assert_eq!(r["launched"]["ok"], true, "{r}");
    assert_eq!(r["launched"]["label"], "tools#5", "{r}");
}

#[tokio::test]
async fn a_launch_at_the_cap_with_no_epic_preview_rechecks_a_ticket_whose_slug_redirects_to_the_run_again() {
    let mut h = a_run_moved_off_a_cached_redirect().await;
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 2,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "off"},
    }))
    .unwrap();
    h.reopen();
    ticket(&h, "mcp:w10", REPO_10).await;
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:w10")["isEpicWatcher"].is_null());
    h.github.alias_repo(REPO, GIZMOS);
    issue(&h, TOOLS, 5, &[], 5);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/tools#5', project: 'p-widgets' })").await);

    assert_eq!(r["ok"], true, "{r}");
}

#[tokio::test]
async fn a_ticket_starting_through_init_on_a_recreated_slug_is_not_the_runs_watcher() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));

    h.wf("mcp:u10", "init", json!({"role": "ticket", "label": "widgets#10", "issue": REPO_10})).await;

    let row = tree_row(&h, "mcp:u10");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
}

#[tokio::test]
async fn a_run_notice_leaves_unchecked_slugs_no_open_ticket_names_alone() {
    let legacy = "acme/legacy";
    let h = H::build(
        vec![],
        Config::from_value(json!({
            "flow": {"repos": [GIZMOS, legacy], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"}
        }))
        .unwrap(),
    );
    h.github.add_repo(GIZMOS);
    h.github.alias_repo(legacy, GIZMOS);
    saved_run(&h, json!({"kind": "epic", "epic": "acme/gizmos#10"}), vec![]);
    h.app.wf.flow(true).await.unwrap();
    h.fake.put(inspan::fake::thread("mcp:l10", "running", T0));
    h.wf(
        "mcp:l10",
        "join",
        json!({"parent": BOARD, "label": "legacy#10", "role": "ticket", "issue": "acme/legacy#10"}),
    )
    .await;
    h.github.remove_repo(legacy);
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:l10")["isEpicWatcher"].is_null());
    let mut ln = h.app.store.link_get("mcp:l10").unwrap().unwrap();
    ln.closed = true;
    h.app.store.link_save(&ln).unwrap();
    let before = h.github.calls().len();

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    let calls = h.github.calls();
    let asked = |c: &Value| c["operation"] == "repoCanonical" && c["variables"]["name"] == "legacy";
    assert!(!calls[before..].iter().any(asked), "{:?}", &calls[before..]);
}
#[tokio::test]
async fn an_older_runs_rename_of_a_slug_does_not_hide_an_epic_runs_rename_of_it_from_the_recheck() {
    let h = flowing(2);
    epic(&h);
    let record = |target: Value, repo: &str, n: u64| {
        json!({
            "target": target, "members": [{"id": format!("acme/widgets#{n}"), "repo": repo, "number": n,
                "label": format!("widgets#{n}"), "url": format!("https://github.com/{repo}/issues/{n}"), "title": "Issue"}],
            "slots": 1, "state": "paused", "startedAt": T0, "updatedAt": T0
        })
    };
    let lane = record(json!({"kind": "lane", "lane": "some-lane"}), "acme/first", 30);
    let epic_run = record(json!({"kind": "epic", "epic": "acme/widgets#10"}), "acme/second", 11);
    h.app.store.flow_run_add(&lane.to_string()).unwrap();
    h.app.store.flow_run_add(&epic_run.to_string()).unwrap();

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10', project: 'p-widgets' })").await);

    assert!(r["epicRun"]["run"].is_null(), "{r}");
}

fn saved_run(h: &H, target: Value, members: Vec<Value>) {
    let run =
        json!({"target": target, "members": members, "slots": 1, "state": "paused", "startedAt": T0, "updatedAt": T0});
    h.app.store.flow_run_add(&run.to_string()).unwrap();
}

fn moved_member(from: &str, to: &str, n: u64) -> Value {
    json!({"id": format!("{from}#{n}"), "repo": to, "number": n, "label": format!("{to}#{n}"),
           "url": format!("https://github.com/{to}/issues/{n}"), "title": "Issue"})
}

#[tokio::test]
async fn the_board_pass_rechecks_a_slug_only_the_boards_newest_first_run_order_links_to_the_epic() {
    let mut h = H::build(
        vec![],
        Config::from_value(json!({
            "board": {"reconcileIdleMinutes": 0},
            "flow": {"repos": [GIZMOS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"}
        }))
        .unwrap(),
    );
    for repo in [REPO, "acme/transition", GIZMOS] {
        h.github.add_repo(repo);
    }
    saved_run(
        &h,
        json!({"kind": "lane", "lane": "older"}),
        vec![moved_member(REPO, "acme/first", 30), moved_member("acme/transition", GIZMOS, 31)],
    );
    saved_run(&h, json!({"kind": "lane", "lane": "newer"}), vec![moved_member(REPO, "acme/transition", 40)]);
    saved_run(&h, json!({"kind": "epic", "epic": "acme/gizmos#10"}), vec![]);
    h.fake.put(inspan::fake::thread("mcp:w10", "running", T0));
    h.wf("mcp:w10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": REPO_10})).await;
    h.reopen();

    h.app.wf.board_tick().await.unwrap();

    let row = tree_row(&h, "mcp:w10");
    assert!(row["isEpicWatcher"].is_null(), "{row}");
}

#[tokio::test]
async fn a_cancel_notice_rechecks_an_unchecked_slug_a_flow_read_cached_as_its_own_repo() {
    let legacy = "acme/legacy";
    let h = H::build(
        vec![],
        Config::from_value(json!({
            "flow": {"repos": [GIZMOS, legacy], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"}
        }))
        .unwrap(),
    );
    h.github.add_repo(GIZMOS);
    h.github.alias_repo(legacy, GIZMOS);
    saved_run(&h, json!({"kind": "epic", "epic": "acme/gizmos#10"}), vec![]);
    h.app.wf.flow(true).await.unwrap();
    h.fake.put(inspan::fake::thread("mcp:l10", "running", T0));
    h.wf(
        "mcp:l10",
        "join",
        json!({"parent": BOARD, "label": "legacy#10", "role": "ticket", "issue": "acme/legacy#10"}),
    )
    .await;
    assert_eq!(tree_row(&h, "mcp:l10")["isEpicWatcher"], true);
    h.github.remove_repo(legacy);
    h.app.wf.board_tick().await.unwrap();
    assert!(tree_row(&h, "mcp:l10")["isEpicWatcher"].is_null());
    h.github.add_repo(legacy);
    h.app.wf.flow(true).await.unwrap();
    h.github.remove_repo(legacy);
    h.github.alias_repo(legacy, GIZMOS);

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:l10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:l10"));
}

#[tokio::test]
async fn a_recreated_slug_is_rechecked_and_flagged_again_once_github_redirects_it_to_the_run() {
    let h = a_run_moved_off_a_cached_redirect().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": REPO_10})).await;
    assert!(tree_row(&h, "mcp:u10")["isEpicWatcher"].is_null());
    h.github.alias_repo(REPO, GIZMOS);

    h.app.wf.board_tick().await.unwrap();

    assert_eq!(tree_row(&h, "mcp:u10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:u10"));
}

#[tokio::test]
async fn flow_next_with_the_flow_off_rechecks_no_slug() {
    let mut h = a_run_moved_off_a_cached_redirect().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": REPO_10})).await;
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "off"},
    }))
    .unwrap();
    h.reopen();
    let before = h.github.operations().len();

    result(&h.exec("async () => wf.flow.next()").await);

    let ops = h.github.operations();
    assert!(!ops[before..].iter().any(|op| op == "repoCanonical"), "{:?}", &ops[before..]);
}
