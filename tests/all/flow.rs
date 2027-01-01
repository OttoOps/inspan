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

pub(crate) fn capped(total: usize, max: usize, launch: &str) -> H {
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

pub(crate) fn issue(h: &H, repo: &str, number: u64, labels: &[&str], day: u32) {
    let created = format!("2026-10-{day:02}T09:00:00Z");
    h.github.set_issue(repo, github_issue(number, &format!("Issue {number}"), labels, &created));
}

async fn flow(h: &H) -> Value {
    result(&h.exec("async () => wf.flow()").await)
}

async fn graph(h: &H) -> Value {
    h.app.wf.flow(true).await.unwrap()
}

pub(crate) fn labels(list: &Value) -> Vec<String> {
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
async fn reclaiming_a_slug_during_open_issue_pagination_keeps_the_original_issues() {
    for all_open in [false, true] {
        let h = flowing(2);
        let moved = "other/widgets";
        issue(&h, moved, 1, &[FLOW], 1);
        issue(&h, moved, 2, &[FLOW], 2);
        issue(&h, REPO, 3, &[FLOW], 1);
        issue(&h, REPO, 4, &[FLOW], 2);
        h.github.alias_repo(REPO, moved);
        h.github.set_issue_page(1);
        let gate = Gate::new();
        h.github.fault(Rule::on("flowIssues").target(REPO).call(1).gate_after_effect(&gate));
        let (view, ()) = within("open issue pagination", async {
            tokio::join!(h.app.wf.flow(all_open), async {
                gate.arrived().await;
                h.github.unalias_repo(REPO);
                gate.release();
            })
        })
        .await;
        let view = view.unwrap();
        assert_eq!(labels(&view["queue"]), ["widgets#1", "widgets#2"], "{view}");
        assert!(view["queue"].as_array().unwrap().iter().all(|i| i["repo"] == moved));
    }
}

#[tokio::test]
async fn reclaiming_a_slug_during_closed_issue_pagination_keeps_the_symbolic_blocker() {
    let h = flowing(2);
    for n in 1..=3 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    h.github.close_issue(REPO, 1);
    h.github.close_issue(REPO, 2);
    h.github.set_body(REPO, 3, "Depends on \"Issue 1\"\n");
    h.github.set_issue_page(1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").target(REPO).call(2).gate_after_effect(&gate));
    let (view, ()) = within("closed issue pagination", async {
        tokio::join!(graph(&h), async {
            gate.arrived().await;
            h.github.alias_repo(REPO, TOOLS);
            gate.release();
        })
    })
    .await;
    assert_eq!(labels(&view["queue"]), ["widgets#3"], "{view}");
    assert_eq!(labels(&view["queue"][0]["unblockedBy"]), ["widgets#1"], "{view}");
}

#[tokio::test]
async fn reclaiming_a_slug_during_pr_or_file_pagination_keeps_the_original_conflict() {
    for (op, target) in [("flowOpenPrs", REPO), ("flowPrFiles", "acme/widgets#102")] {
        let h = flowing(2);
        issue(&h, REPO, 1, &[FLOW], 1);
        issue(&h, REPO, 2, &[FLOW], 2);
        h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/ours.rs`, `src/theirs.rs`\n");
        for (repo, path) in [(REPO, "src/ours.rs"), ("other/widgets", "src/theirs.rs")] {
            h.github.set_pr(repo, 101, open_pr(101, "main", "chore/other", "", &[], &[]));
            h.github.set_pr(repo, 102, open_pr(102, "main", "feat/2-test", "Refs #2", &[], &["src/a.rs", path]));
        }
        h.github.set_pr_page(1);
        h.github.set_pr_file_page(1);
        let gate = Gate::new();
        h.github.fault(Rule::on(op).target(target).gate(&gate));
        let (view, ()) = within(op, async {
            tokio::join!(graph(&h), async {
                gate.arrived().await;
                h.github.alias_repo(REPO, "other/widgets");
                gate.release();
            })
        })
        .await;
        let conflicts: Vec<_> = view["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "fileConflict")
            .map(|e| &e["files"])
            .collect();
        assert_eq!(conflicts, [&json!(["src/ours.rs"])], "{op}: {view}");
    }
}

#[tokio::test]
async fn symbolic_siblings_stay_on_the_original_repository_after_a_slug_change() {
    let moved = "other/widgets";
    for graph in [false, true] {
        let h = flowing(2);
        h.github.alias_repo(REPO, moved);
        issue(&h, moved, 1, &[FLOW], 1);
        issue(&h, moved, 2, &[FLOW], 2);
        h.github.set_body(moved, 2, "Depends on \"Setup auth\"\n");
        h.github.set_issue(moved, github_issue(3, "Setup auth", &[], "2026-10-03T00:00:00Z"));
        h.github.set_issue(REPO, github_issue(4, "Setup auth", &[], "2026-10-04T00:00:00Z"));
        h.github.close_issue(REPO, 4);
        h.github.set_issue_page(1);
        h.github.set_identities(vec![Ok(None)]);
        let gate = Gate::new();
        h.github.fault(Rule::on("flowIssues").target(REPO).call(1).gate_after_effect(&gate));
        let (view, ()) = within("sibling reads", async {
            tokio::join!(h.app.wf.flow(graph), async {
                gate.arrived().await;
                h.github.unalias_repo(REPO);
                h.github.alias_repo(moved, REPO);
                gate.release();
            })
        })
        .await;
        let view = view.unwrap();
        assert_eq!(labels(&view["blocked"]), ["widgets#2"], "{view}");
        assert_eq!(labels(&view["blocked"][0]["blockers"]), ["widgets#3"], "{view}");
        let siblings: Vec<_> = h
            .github
            .calls()
            .into_iter()
            .filter(|c| {
                c["operation"] == "flowIssues"
                    && c["variables"]["after"].is_null()
                    && c["variables"]["repoId"].is_string()
            })
            .collect();
        assert_eq!(siblings.len(), if graph { 1 } else { 2 });
        for call in siblings {
            assert_eq!(call["scope"], json!({"owner":"acme", "names":["widgets"]}));
            assert_eq!(call["variables"]["repoId"], "R_other/widgets");
        }
    }
}

#[tokio::test]
async fn a_deleted_repository_cannot_supply_a_pr_file_tail() {
    let h = flowing(2);
    h.github.set_pr(REPO, 101, open_pr(101, "main", "feat/1-test", "", &[], &["a.rs", "b.rs"]));
    h.github.set_pr_file_page(1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowPrFiles").pr(REPO, 101).gate(&gate));
    let (view, ()) = within("file page after repository deletion", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrived().await;
            h.github.remove_repo(REPO);
            gate.release();
        })
    })
    .await;
    let err = view.unwrap_err();
    assert!(err.to_string().contains("no files for acme/widgets#101"), "{err}");
}

#[tokio::test]
async fn a_rename_during_issue_pagination_does_not_publish_stale_issue_references() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.set_issue_page(1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").target(REPO).call(1).gate_after_effect(&gate));
    let (view, ()) = within("a repository rename", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrived().await;
            issue(&h, "other/replacement", 2, &[FLOW], 2);
            h.github.alias_repo(REPO, "other/replacement");
            for n in [1, 2] {
                h.github.update_issue(REPO, n, json!({"nameWithOwner":"other/widgets"}));
            }
            gate.release();
        })
    })
    .await;
    let err = view.unwrap_err();
    assert!(err.to_string().contains("moved during pagination"), "{err}");
}

#[tokio::test]
async fn watched_names_cannot_merge_distinct_repositories_under_one_slug() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, TOOLS, 1, &[FLOW], 1);
    h.github.update_issue(TOOLS, 1, json!({"nameWithOwner": REPO}));
    let error = h.app.wf.flow(true).await.unwrap_err();
    assert!(error.to_string().contains("conflicting repository IDs for acme/widgets"), "{error}");
}

#[tokio::test]
async fn a_requested_alias_cannot_also_name_another_repository() {
    let h = flowing(2);
    h.github.alias_repo(REPO, GADGETS);
    issue(&h, GADGETS, 1, &[FLOW], 1);
    issue(&h, TOOLS, 2, &[FLOW], 2);
    h.github.update_issue(TOOLS, 2, json!({"nameWithOwner": REPO, "body": "Depends on #1"}));
    let error = h.app.wf.flow(true).await.unwrap_err();
    assert!(error.to_string().contains("conflicting repository IDs for acme/widgets"), "{error}");
}

#[tokio::test]
async fn watched_names_cannot_publish_one_repository_under_two_slugs() {
    let h = flowing(2);
    h.github.alias_repo(REPO, TOOLS);
    issue(&h, TOOLS, 1, &[FLOW], 1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(2).gate(&gate));
    let (view, ()) = within("rename between watched reads", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrived().await;
            h.github.update_issue(TOOLS, 1, json!({"nameWithOwner": "other/tools"}));
            gate.release();
        })
    })
    .await;
    let error = view.unwrap_err();
    assert!(error.to_string().contains("conflicting repository names"), "{error}");
}

#[tokio::test]
async fn duplicate_watched_names_keep_the_first_reads_sibling_scope() {
    let h = flowing(2);
    h.github.alias_repo(REPO, TOOLS);
    issue(&h, TOOLS, 1, &[FLOW], 1);
    h.github.set_body(TOOLS, 1, "Depends on \"Setup auth\"\n");
    h.github.set_identities(vec![Ok(None)]);
    graph(&h).await;
    let sibling = h.github.calls().into_iter().find(|c| c["variables"]["repoId"] == "R_acme/tools").unwrap();
    assert_eq!(sibling["scope"], json!({"owner": "acme", "names": ["widgets"]}));
}

#[tokio::test]
async fn losing_the_repository_during_a_closed_sibling_read_stops_the_scan() {
    for partial in [false, true] {
        let h = flowing(2);
        for n in 1..=3 {
            issue(&h, REPO, n, &[FLOW], n as u32);
        }
        h.github.close_issue(REPO, 1);
        h.github.close_issue(REPO, 2);
        h.github.set_body(REPO, 3, "Depends on \"Issue 1\"\n");
        h.github.set_issue_page(1);
        let gate = Gate::new();
        h.github.fault(Rule::on("flowIssues").target(REPO).call(2).gate_after_effect(&gate));
        let (view, ()) = within("lost sibling repository", async {
            tokio::join!(h.app.wf.flow(true), async {
                gate.arrived().await;
                let failure = if partial {
                    h.github.update_issue(REPO, 2, json!({"nameWithOwner": "other/widgets"}));
                    Failure::field("title", "issue title unavailable")
                } else {
                    Failure::typed("NOT_FOUND", "no access to node")
                };
                h.github.fault(Rule::on("flowIssues").target(REPO).fail(failure));
                gate.release();
            })
        })
        .await;
        let error = view.unwrap_err();
        let reason = if partial { "moved during pagination" } else { "no access to node" };
        assert!(error.to_string().contains(reason), "{error}");
    }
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
        reads.filter(|c| c["scope"]["names"] == json!([repo])).map(|c| c["as"].clone()).collect()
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
    let first = calls.iter().find(|c| c["operation"] == "flowIssues" && c["variables"]["name"] == "widgets").unwrap();
    let tail = calls.iter().find(|c| c["operation"] == "flowPrFiles").unwrap();
    assert_eq!(tail["as"], first["as"]);
    assert_eq!(tail["scope"], json!({"owner": "acme", "names": ["widgets"]}));
    assert_eq!(tail["variables"], json!({"id": h.github.pr(moved, 300)["id"], "after": "2"}));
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
               "skipped": [], "capacity": {"flow": {"used": 0, "cap": 0, "free": 0}, "tickets": {"used": 0, "cap": 8, "free": 8},
               "execution": {"used": 0, "cap": 8, "free": 8}, "room": 8, "free": 0, "heldBy": null, "runningWorkers": 0,
               "pendingLaunches": 0, "watchers": 0, "offers": 0, "eligible": 0, "runs": [], "idleReleaseMinutes": 120}})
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
    assert!(sig.contains("retryable?: true"), "{sig}");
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
    assert_eq!(f["running"][0]["uncounted"], "notInFlow");
    assert_eq!(f["free"], 3);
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
        .filter(|c| {
            c["operation"] == "flowIssues"
                && (c["variables"]["name"] == "widgets" || c["variables"]["repoId"] == "R_acme/widgets")
        })
        .cloned()
        .collect();
    assert_eq!(labels(&f["queue"]), ["widgets#12"]);
    assert_eq!(queue_reads.len(), 1, "queue read filters server-side by optIn.label: {queue_reads:?}");
    assert_eq!(queue_reads[0]["variables"]["label"], FLOW);

    let before_graph = h.github.calls().len();
    let g = graph(&h).await;
    let graph_reads: Vec<Value> = h.github.calls()[before_graph..]
        .iter()
        .filter(|c| {
            c["operation"] == "flowIssues"
                && (c["variables"]["name"] == "widgets" || c["variables"]["repoId"] == "R_acme/widgets")
        })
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
            node: None,
            issue: format!("{REPO}#7"),
            parent_issue: None,
            part: None,
            project: None,
            title: None,
            model: None,
            effort: None,
            profile: None,
            note: None,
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
            node: None,
            issue: format!("{REPO}#1"),
            parent_issue: None,
            part: None,
            project: None,
            title: None,
            model: None,
            effort: None,
            profile: None,
            note: None,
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
    assert_eq!(node(&g, "acme/widgets#30")["warnings"][0]["role"], "blocker");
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
        Rule::on("flowIssues.unlabelledOpen").fail(Failure::field("title", "transient GraphQL error on open siblings")),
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
    assert_eq!(labels(&f["queue"]), Vec::<String>::new(), "{f}");
    assert_eq!(labels(&f["blocked"]), ["widgets#1", "widgets#2", "widgets#3"], "{f}");
    assert_eq!(f["blocked"][0]["openPrs"][0]["number"], 101, "{f}");
    assert_eq!(
        f["blocked"][1]["prStack"],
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
    assert_eq!(labels(&f["blocked"][1]["blockers"]), ["widgets#1"]);
    assert_eq!(
        f["blocked"][2]["prStack"],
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

    // Auto-launch launches nothing while #1, #2, and #3 all have open unowned PRs (#2 and #3 also stacked).
    reconcile(&h).await;
    assert!(h.fake.launched().is_empty(), "{:?}", h.fake.launched());

    // Once PR #101 merges (and #1 closes), #2's prStack clears (still held by its own open PR #102) while #3 stays stacked on PR #102.
    h.github.update_pr(REPO, 101, json!({"state": "MERGED"}));
    h.github.close_issue(REPO, 1);
    let f2 = flow(&h).await;
    assert_eq!(labels(&f2["queue"]), Vec::<String>::new(), "{f2}");
    assert_eq!(labels(&f2["blocked"]), ["widgets#2", "widgets#3"], "{f2}");
    assert!(f2["blocked"][0]["prStack"].is_null(), "{f2}");
    assert_eq!(f2["blocked"][0]["openPrs"][0]["number"], 102, "{f2}");
    assert_eq!(f2["blocked"][1]["prStack"][0]["basePr"], 102, "{f2}");

    // Once PR #102 merges too, #2 and branch-only #3 enter queue (branch-only PR #103 participates in prStack
    // dependency inference, but does not hold #3 on branch name alone without an explicit link or ref).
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
                    issue_node: None,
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

fn serializing_flow(launch: &str) -> H {
    let cfg = Config::from_value(json!({"flow": {
        "repos": [REPO, TOOLS], "maxTickets": 3, "launch": launch, "serializeFileConflicts": true
    }}))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    h
}

#[tokio::test]
async fn a_failed_live_conflict_check_defers_only_the_affected_pick() {
    let h = serializing_flow("auto");
    issue(&h, REPO, 1, &[LANE], 1);
    issue(&h, REPO, 2, &[], 2);
    issue(&h, TOOLS, 3, &[], 3);
    h.github.fault(Rule::on("flowOpenPrs").target(REPO).call(1).fail(Failure::down("read timed out")));

    let r = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await);
    let picked = &r["pick"]["picked"];
    assert_eq!(picked[0]["launched"]["ok"], true, "{r}");
    assert_eq!(labels(picked), ["widgets#1", "widgets#2", "tools#3"]);
    assert_eq!(picked[1]["retryable"], true, "{r}");
    let reason = picked[1]["reason"].as_str().unwrap();
    assert!(reason.contains("live file conflict") && reason.contains("read timed out"), "{reason}");
    assert_eq!(picked[2]["launched"]["ok"], true, "{r}");
    assert_eq!(titles(&h), ["widgets#1: Issue 1", "tools#3: Issue 3"]);
    let feed = h.app.wf.feed(10).unwrap();
    assert!(
        feed.iter()
            .any(|m| m["kind"] == "event" && m["head"] == format!("Flow deferred widgets#2 for retry: {reason}")),
        "{feed:?}"
    );

    let view = flow(&h).await;
    assert!(labels(&view["skipped"]).is_empty(), "{view}");
    assert_eq!(labels(&view["queue"]), ["widgets#2"]);
    assert_eq!(next(&h).await["picked"][0]["launched"]["ok"], true);
    assert_eq!(titles(&h), ["widgets#1: Issue 1", "tools#3: Issue 3", "widgets#2: Issue 2"]);
}

#[tokio::test]
async fn a_partial_live_ticket_read_defers_the_pick_until_the_issue_is_readable() {
    let h = serializing_flow("auto");
    ticket(&h, "mcp:t1", "widgets#1").await;
    issue(&h, REPO, 2, &[], 2);

    let pick = next(&h).await;
    let deferred = &pick["picked"][0];
    assert_eq!(deferred["label"], "widgets#2", "{pick}");
    assert_eq!(deferred["retryable"], true, "{pick}");
    assert!(deferred["reason"].as_str().unwrap().contains("acme/widgets#1: no issue"), "{pick}");
    assert!(h.fake.launched().is_empty());

    issue(&h, REPO, 1, &[], 1);
    assert_eq!(next(&h).await["picked"][0]["launched"]["ok"], true);
    assert_eq!(titles(&h), ["widgets#2: Issue 2"]);
}

#[tokio::test]
async fn a_failed_live_conflict_check_on_a_card_allows_a_new_offer() {
    let h = serializing_flow("ask");
    issue(&h, REPO, 1, &[], 1);
    ticket(&h, "mcp:t1", "widgets#1").await;
    issue(&h, REPO, 2, &[], 2);
    let pick = next(&h).await;
    let card = pick["picked"][0]["card"].as_str().unwrap();
    h.github.fault(Rule::on("flowOpenPrs").target(REPO).call(1).fail(Failure::refused("PRs unavailable")));

    let error = h.app.wf.answer(card, "launch").await.unwrap_err().to_string();
    assert!(error.contains("resolved and nothing launched") && error.contains("PRs unavailable"), "{error}");
    assert!(h.fake.launched().is_empty());
    assert!(flow_cards(&h).is_empty());
    let feed = h.app.wf.feed(10).unwrap();
    assert!(
        feed.iter().any(|m| m["kind"] == "event" && m["head"].as_str().unwrap().contains("PRs unavailable")),
        "{feed:?}"
    );
    let again = next(&h).await;
    assert_eq!(again["picked"][0]["label"], "widgets#2", "{again}");
    h.app.wf.answer(again["picked"][0]["card"].as_str().unwrap(), "launch").await.unwrap();
    assert_eq!(titles(&h), ["widgets#2: Issue 2"]);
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
    assert_eq!(labels(&g_off["queue"]), ["widgets#1", "widgets#2", "widgets#4", "widgets#5", "tools#1"]);
    assert_eq!(labels(&g_off["blocked"]), ["widgets#3"]);
    reconcile(&h_off).await;
    let launched_off: Vec<String> =
        h_off.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched_off, ["widgets#1: Issue 1", "widgets#2: Issue 2"]);

    // 2. serializeFileConflicts: true in auto mode: batch pick launches #1, skips colliding #2 (and #3 held by open PR), launches #4 (and #5 defers to parent #1).
    let h_auto = setup(true, "auto", 3);
    reconcile(&h_auto).await;
    let launched_on: Vec<String> =
        h_auto.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(
        launched_on,
        ["widgets#1: Issue 1", "widgets#4: Issue 4"],
        "colliding #2 must be held while higher-priority #1 launches, non-conflicting #4 fills slot"
    );

    // 3. With #1 actively running, wf.flow() moves #2 into blocked with fileConflicts details until #1 hands off.
    let h_run = setup(true, "ask", 3);
    ticket(&h_run, "mcp:t1", "widgets#1").await;
    let f_run = flow(&h_run).await;
    assert_eq!(labels(&f_run["blocked"]), ["widgets#2", "widgets#3"], "{f_run}");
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
    assert_eq!(labels(&f_run["queue"]), ["widgets#4", "tools#1"], "{f_run}");

    // Hand off #1 -> #2 returns to queue cleanly (while #3 remains held by open PR #201).
    h_run.wf("mcp:t1", "send", json!({"kind": "handoff", "body": "done"})).await;
    let f_after = flow(&h_run).await;
    assert_eq!(labels(&f_after["blocked"]), ["widgets#3"], "{f_after}");
    assert!(labels(&f_after["queue"]).contains(&"widgets#2".to_string()), "{f_after}");

    // 4. serializeFileConflicts: true in ask mode offers #1 and #4 (skipping colliding #2 and open-PR-held #3),
    // and retires/refuses a stale lower-priority colliding card when serialization turns on later.
    let h_ask = setup(true, "ask", 2);
    reconcile(&h_ask).await;
    let offered: Vec<String> = flow_cards(&h_ask).iter().map(|c| c["label"].as_str().unwrap().to_string()).collect();
    assert_eq!(offered, ["widgets#1", "widgets#4"], "ask mode must not offer colliding #2 alongside #1");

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
async fn a_repeat_scan_reads_an_unchanged_pull_requests_file_pages_once() {
    let cfg = Config::from_value(json!({
        "flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "ask", "serializeFileConflicts": true}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h, REPO, 30, &[], 1);
    issue(&h, REPO, 31, &[FLOW], 2);
    h.github.set_body(REPO, 31, "## Flow\n- Touches: `src/e.rs`\n");
    let files = ["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs", "src/e.rs"];
    let mut big = open_pr(300, "main", "feat/30-big", "Closes #30", &[(REPO, 30)], &files);
    big["baseRefOid"] = json!(format!("{:040x}", 1));
    h.github.set_pr(REPO, 300, big.clone());
    h.github.set_pr_file_page(2);
    ticket(&h, "mcp:t30", "widgets#30").await;
    let file_pages = |h: &H| h.github.operations().iter().filter(|op| *op == "flowPrFiles").count();
    let held = |f: &Value| {
        f["blocked"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["label"] == "widgets#31" && b["fileConflicts"][0]["files"] == json!(["src/e.rs"]))
    };

    let f = flow(&h).await;
    assert!(held(&f), "the last file page must hold widgets#31: {f}");
    let first = file_pages(&h);
    assert_eq!(first, 2, "{:?}", h.github.operations());

    let f = flow(&h).await;
    assert!(held(&f), "the cached file list must still hold widgets#31: {f}");
    assert_eq!(file_pages(&h), first, "an unchanged pull request must not page its files again");
    graph(&h).await;
    graph(&h).await;
    assert_eq!(file_pages(&h), first, "a full graph scan must reuse the file list too");

    let mut pushed = open_pr(300, "main", "feat/30-big", "Closes #30", &[(REPO, 30)], &files[..4]);
    pushed["baseRefOid"] = big["baseRefOid"].clone();
    pushed["headRefOid"] = json!(format!("{:040x}", 301));
    h.github.set_pr(REPO, 300, pushed);
    let f = flow(&h).await;
    assert_eq!(file_pages(&h), first + 1, "a new head must page its files again");
    assert!(!held(&f), "the new head no longer touches src/e.rs: {f}");
}

#[tokio::test]
async fn a_first_file_page_with_a_null_node_is_not_cached() {
    let h = flowing(4);
    issue(&h, REPO, 30, &[], 1);
    let mut big =
        open_pr(300, "main", "feat/30-big", "Closes #30", &[(REPO, 30)], &["src/a.rs", "src/b.rs", "src/c.rs"]);
    big["baseRefOid"] = json!(format!("{:040x}", 1));
    big["files"]["nodes"].as_array_mut().unwrap().insert(0, Value::Null);
    h.github.set_pr(REPO, 300, big);
    h.github.set_pr_file_page(2);
    let file_pages = |h: &H| h.github.operations().iter().filter(|op| *op == "flowPrFiles").count();
    graph(&h).await;
    let first = file_pages(&h);
    assert!(first > 0, "{:?}", h.github.operations());
    graph(&h).await;
    assert_eq!(file_pages(&h), 2 * first, "a list read past a null first-page node must be read again");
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
            identity: inspan::store::Identity { issue: Some("acme/widgets#10".into()), ..Default::default() },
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
    issue(&h_off, REPO, 3, &[FLOW], 3);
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
    assert_eq!(
        labels(&f_off["queue"]),
        ["widgets#3"],
        "open PR holds #1 and prStack holds #2 without PR files: {f_off}"
    );
    assert_eq!(labels(&f_off["blocked"]), ["widgets#1", "widgets#2"], "{f_off}");
    assert_eq!(f_off["blocked"][0]["openPrs"][0]["number"], 201, "{f_off}");
    assert_eq!(f_off["blocked"][1]["prStack"][0]["basePr"], 201, "{f_off}");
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
async fn repeated_scans_of_an_unchanged_worktree_run_no_clean_filter() {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("repo");
    let cleaned = td.path().join("cleaned");
    let clean = format!("tee -a '{}'", cleaned.to_str().unwrap().replace('\\', "/"));
    std::fs::create_dir_all(repo.join("art")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "filter.big.clean", &clean]);
    std::fs::write(repo.join(".gitattributes"), "*.bin filter=big\n").unwrap();
    std::fs::write(repo.join("art/logo.bin"), "logo-0\n").unwrap();
    std::fs::write(repo.join("art/icon.bin"), "icon-0\n").unwrap();
    std::fs::write(repo.join("notes.txt"), "0\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);
    let wt = td.path().join("wt-1");
    run_git(&repo, &["worktree", "add", "-b", "feat/1-running", wt.to_str().unwrap(), "main"]);
    std::fs::write(wt.join("art/logo.bin"), "logo-1\n").unwrap();

    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 2,
            "launch": "auto", "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", repo.to_str().unwrap())]);
    h.remotes.set(repo.to_str().unwrap(), "git@github.com:acme/widgets.git");
    issue(&h, REPO, 1, &[], 1);
    for (n, touches) in [(2, "art/logo.bin"), (3, "art/icon.bin"), (4, "notes.txt")] {
        issue(&h, REPO, n, &[FLOW], n as u32);
        h.github.set_body(REPO, n, &format!("## Flow\n- Touches: `{touches}`\n"));
    }
    ticket(&h, "mcp:t1", "widgets#1").await;

    let conflicts = |g: &Value| -> Vec<String> {
        let edges = g["graph"]["edges"].as_array().unwrap();
        edges
            .iter()
            .filter(|e| e["kind"] == "fileConflict")
            .flat_map(|e| e["files"].as_array().unwrap())
            .map(|f| f.as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(conflicts(&graph(&h).await), ["art/logo.bin"]);
    std::fs::remove_file(&cleaned).expect("the first scan compares the edited file");

    for _ in 0..2 {
        assert_eq!(conflicts(&graph(&h).await), ["art/logo.bin"]);
    }
    assert!(!cleaned.exists(), "an unchanged scan ran the clean filter");
    reconcile(&h).await;
    assert_eq!(
        h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect::<Vec<_>>(),
        ["widgets#3: Issue 3", "widgets#4: Issue 4"],
        "the live check runs for each launch and #2 stays held"
    );
    assert!(!cleaned.exists(), "the live conflict check ran the clean filter");

    std::fs::write(wt.join("art/logo.bin"), "logo-0\n").unwrap();
    std::fs::write(wt.join("notes.txt"), "1\n").unwrap();
    assert_eq!(conflicts(&graph(&h).await), ["notes.txt"]);
    run_git(&wt, &["commit", "-am", "notes"]);
    std::fs::remove_file(wt.join("art/logo.bin")).unwrap();
    let mut both = conflicts(&graph(&h).await);
    both.sort();
    assert_eq!(both, ["art/logo.bin", "notes.txt"]);
}

async fn serialized_flow_with_running_ticket(count: u64, launch: &str) -> H {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 5,
            "launch": launch, "serializeFileConflicts": true
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    for n in 1..=count {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    ticket(&h, "mcp:t1", "widgets#1").await;
    h
}

#[tokio::test]
async fn auto_launch_rechecks_issue_paths_after_the_first_pick() {
    let h = serialized_flow_with_running_ticket(5, "auto").await;
    let shared = "## Flow\n- Touches: `src/shared.rs`";
    h.github.set_body(REPO, 3, shared);
    h.github.set_body(REPO, 4, "## Flow\n- Touches: `src/old.rs`");
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));

    let (actions, ()) = within("the auto-launch batch", async {
        tokio::join!(h.app.wf.reconcile(), async {
            gate.arrived().await;
            h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/shared.rs`, `src/old.rs`");
            h.github.set_body(REPO, 4, "");
            h.github.set_body(REPO, 5, shared);
            gate.release();
        })
    })
    .await;

    let actions = actions.unwrap();
    let picks: Vec<_> = actions.iter().filter_map(|a| a.strip_prefix("flow picked ")).collect();
    assert_eq!(picks, ["widgets#2", "widgets#3", "widgets#4", "widgets#5"]);
    let launched = h.fake.launched();
    let titles: Vec<_> = launched.iter().map(|l| l["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["widgets#2: Issue 2", "widgets#4: Issue 4"]);
}

#[tokio::test]
async fn auto_launch_keeps_paths_added_during_the_pr_read_when_the_next_body_is_missing() {
    let h = serialized_flow_with_running_ticket(3, "auto").await;
    h.github.set_body(REPO, 2, "## Flow\n- Touches: `src/a.rs`");
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `src/b.rs`");
    let first = Gate::new();
    let second = Gate::new();
    h.github.fault(Rule::on("flowOpenPrs").call(1).gate(&first));
    h.github.fault(Rule::on("flowOpenPrs").call(2).gate(&second));

    within("both PR reads", async {
        tokio::join!(reconcile(&h), async {
            first.arrived().await;
            h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/a.rs`, `src/b.rs`");
            first.release();
            second.arrived().await;
            h.github.update_issue(REPO, 1, json!({"body": null}));
            second.release();
        })
    })
    .await;

    assert!(h.fake.launched().is_empty(), "{:?}", h.fake.launched());
}

#[tokio::test]
async fn auto_launch_rechecks_a_running_ticket_reopened_after_planning() {
    let h = serialized_flow_with_running_ticket(3, "auto").await;
    h.github.close_issue(REPO, 1);
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `src/shared.rs`");
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));

    within("the first launch", async {
        tokio::join!(reconcile(&h), async {
            gate.arrived().await;
            h.github.update_issue(REPO, 1, json!({"state": "OPEN", "body": "## Flow\n- Touches: `src/shared.rs`"}));
            gate.release();
        })
    })
    .await;

    let launched = h.fake.launched();
    assert_eq!(launched.len(), 1, "{launched:?}");
    assert_eq!(launched[0]["title"], "widgets#2: Issue 2");
}

#[tokio::test]
async fn live_conflict_check_keeps_paths_from_a_closed_issue_when_it_reopens_without_a_body() {
    let h = serialized_flow_with_running_ticket(3, "auto").await;
    h.github.set_body(REPO, 3, "## Flow\n- Touches: `src/shared.rs`");
    let first = Gate::new();
    let second = Gate::new();
    h.github.fault(Rule::on("flowOpenPrs").call(1).gate(&first));
    h.github.fault(Rule::on("flowOpenPrs").call(2).gate(&second));
    within("closing and reopening a running issue", async {
        tokio::join!(reconcile(&h), async {
            first.arrived().await;
            h.github.set_body(REPO, 1, "## Flow\n- Touches: `src/shared.rs`");
            h.github.close_issue(REPO, 1);
            first.release();
            second.arrived().await;
            h.github.update_issue(REPO, 1, json!({"state": "OPEN", "body": null}));
            second.release();
        })
    })
    .await;
    assert_eq!(titles(&h), ["widgets#2: Issue 2"]);
}

#[tokio::test]
async fn live_conflict_check_holds_a_candidate_closed_during_the_pr_read() {
    let h = serialized_flow_with_running_ticket(2, "auto").await;
    let gate = Gate::new();
    h.github.fault(Rule::on("flowOpenPrs").call(1).gate(&gate));

    let (pick, ()) = within("the live PR read", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            h.github.close_issue(REPO, 2);
            gate.release();
        })
    })
    .await;

    assert_eq!(pick["picked"][0]["reason"], "widgets#2 is closed", "{pick}");
    assert!(titles(&h).is_empty());
}

#[tokio::test]
async fn live_conflict_check_leaves_the_same_card_open_on_a_failed_issue_read() {
    let h = serialized_flow_with_running_ticket(2, "ask").await;
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let before = flow_cards(&h);
    let preview = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&preview));
    let read = Gate::new();
    h.github.fault(Rule::on("flowOpenPrs").call(1).gate(&read));

    let (answer, ()) = within("the card recheck", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            preview.arrived().await;
            let during = next(&h).await;
            assert_eq!(during["picked"], json!([]));
            assert_eq!(during["offered"], json!([{"label": "widgets#2", "card": id}]));
            let duplicate = h.app.wf.answer(&id, "launch").await.unwrap_err();
            assert!(duplicate.to_string().contains("already being answered"), "{duplicate}");
            preview.release();
            read.arrived().await;
            h.github.fault(Rule::on("flowTickets").call(1).fail(Failure::down("issue refresh failed")));
            read.release();
        })
    })
    .await;

    let err = format!("{:#}", answer.unwrap_err());
    assert!(err.contains("issue refresh failed"), "{err}");
    assert!(titles(&h).is_empty());
    assert_eq!(flow_cards(&h), before);
    h.app.wf.answer(&id, "launch").await.unwrap();
    assert_eq!(titles(&h), ["widgets#2: Issue 2"]);
    assert!(flow_cards(&h).is_empty());
}

#[tokio::test]
async fn live_conflict_check_retries_a_missing_running_issue_on_the_same_card() {
    let h = serialized_flow_with_running_ticket(2, "ask").await;
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let before = flow_cards(&h);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowOpenPrs").call(1).gate(&gate));

    let (answer, ()) = within("the partial issue read", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            gate.arrived().await;
            let candidate = h.github.issue(REPO, 2).unwrap();
            h.github.remove_repo(REPO);
            h.github.set_issue(REPO, candidate);
            gate.release();
        })
    })
    .await;

    let err = format!("{:#}", answer.unwrap_err());
    assert!(err.contains("no issue"), "{err}");
    assert!(titles(&h).is_empty());
    assert_eq!(flow_cards(&h), before);
    h.app.wf.answer(&id, "launch").await.unwrap();
    assert_eq!(titles(&h), ["widgets#2: Issue 2"]);
}

#[tokio::test]
async fn live_conflict_check_retains_the_last_known_paths_when_a_running_issue_disappears() {
    let h = serialized_flow_with_running_ticket(2, "auto").await;
    let shared = "## Flow\n- Touches: `src/shared.rs`";
    h.github.set_body(REPO, 1, shared);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowOpenPrs").call(1).gate(&gate));
    let (first, ()) = within("losing a running issue", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            h.github.remove_repo(REPO);
            issue(&h, REPO, 2, &[FLOW], 2);
            h.github.set_body(REPO, 2, shared);
            gate.release();
        })
    })
    .await;
    assert_eq!(first["picked"][0]["retryable"], true, "{first}");
    let retry = next(&h).await;
    assert_eq!(retry["picked"][0]["reason"], "conflicts with running ticket widgets#1 on src/shared.rs", "{retry}");
    assert!(titles(&h).is_empty());
    issue(&h, REPO, 1, &[FLOW], 1);
    assert_eq!(next(&h).await["picked"][0]["launched"]["ok"], true);
}

#[tokio::test]
async fn live_conflict_check_still_uses_pr_files_for_a_missing_running_issue() {
    let h = serialized_flow_with_running_ticket(2, "auto").await;
    h.github.remove_repo(REPO);
    issue(&h, REPO, 2, &[FLOW], 2);
    h.github.set_body(REPO, 2, "## Flow\n- Touches: `src/shared.rs`");
    let first = next(&h).await;
    assert_eq!(first["picked"][0]["retryable"], true, "{first}");
    let gate = Gate::new();
    h.github.fault(Rule::on("flowOpenPrs").call(1).gate(&gate));
    let (pick, ()) = within("adding a PR for a missing issue", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            h.github.set_pr(REPO, 101, open_pr(101, "main", "feat/1-base", "Refs #1", &[], &["src/shared.rs"]));
            gate.release();
        })
    })
    .await;
    assert_eq!(pick["picked"][0]["reason"], "conflicts with running ticket widgets#1 on src/shared.rs", "{pick}");
    assert!(titles(&h).is_empty());
}

async fn set_ask_limit(h: &H, limit: usize) {
    let cfg = json!({"maxTicketsTotal": 2, "flow": {"repos": [REPO], "optIn": {"label": FLOW},
        "maxTickets": limit, "launch": "ask", "serializeFileConflicts": true}});
    std::fs::write(h.dir.path().join("inspan-config.json"), cfg.to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
}

#[tokio::test]
async fn live_conflict_check_respects_a_lower_flow_limit_during_preview() {
    for concurrent_pick in [true, false] {
        let h = serialized_flow_with_running_ticket(2, "ask").await;
        set_ask_limit(&h, 2).await;
        let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
        let preview = Gate::new();
        h.github.fault(Rule::on("flowTickets").call(1).gate(&preview));
        let (answer, ()) = within("lowering the Flow limit", async {
            tokio::join!(h.app.wf.answer(&id, "launch"), async {
                preview.arrived().await;
                assert_eq!(next(&h).await["offered"][0]["card"], id);
                set_ask_limit(&h, 1).await;
                if concurrent_pick {
                    assert_eq!(next(&h).await["retired"], json!([id]));
                }
                preview.release();
            })
        })
        .await;
        assert!(answer.is_err(), "{answer:?}");
        assert!(flow_cards(&h).is_empty());
        assert!(titles(&h).is_empty());
    }
}

#[tokio::test]
async fn live_conflict_check_dismissal_releases_the_preview_slot_immediately() {
    let h = serialized_flow_with_running_ticket(2, "ask").await;
    set_ask_limit(&h, 2).await;
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let preview = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&preview));
    let (answer, pick) = within("dismissing a preview", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            preview.arrived().await;
            h.app.wf.dismiss(&id).await.unwrap();
            let pick = next(&h).await;
            preview.release();
            pick
        })
    })
    .await;
    assert!(answer.is_err(), "{answer:?}");
    assert_eq!(pick["picked"][0]["label"], "widgets#2", "{pick}");
    assert!(titles(&h).is_empty());
}

#[tokio::test]
async fn live_conflict_check_retires_a_previewing_card_when_flow_turns_off() {
    let h = serialized_flow_with_running_ticket(2, "ask").await;
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let preview = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&preview));

    let (answer, ()) = within("switching flow off", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            preview.arrived().await;
            let cfg = json!({"flow": {"repos": [REPO], "maxTickets": 5, "launch": "off"}});
            std::fs::write(h.dir.path().join("inspan-config.json"), cfg.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            assert_eq!(next(&h).await["launch"], "off");
            assert!(flow_cards(&h).is_empty());
            preview.release();
        })
    })
    .await;

    assert!(answer.is_err(), "{answer:?}");
    assert!(titles(&h).is_empty());
    assert!(!h.github.operations().iter().any(|op| op == "flowOpenPrs"));
}

#[tokio::test]
async fn live_conflict_check_yields_a_previewing_card_to_an_auto_pick() {
    let h = serialized_flow_with_running_ticket(2, "ask").await;
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let preview = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&preview));

    let (answer, pick) = within("switching flow to auto", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            preview.arrived().await;
            let cfg =
                json!({"flow": {"repos": [REPO], "maxTickets": 2, "launch": "auto", "serializeFileConflicts": true}});
            std::fs::write(h.dir.path().join("inspan-config.json"), cfg.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            let pick = next(&h).await;
            preview.release();
            pick
        })
    })
    .await;

    assert!(answer.is_err(), "{answer:?}");
    assert_eq!(pick["retired"], json!([id]));
    assert_eq!(pick["picked"][0]["launched"]["ok"], true, "{pick}");
    assert_eq!(titles(&h), ["widgets#2: Issue 2"]);
}

#[tokio::test]
async fn open_pr_hold_covers_drafts_ready_forks_closing_body_and_cross_references() {
    let cfg = Config::from_value(json!({
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "auto"}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

    for n in 1u64..=6 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }

    // #1: open draft PR from a fork.
    let mut fork_draft = open_pr(71, "main", "fork-fix-1", "Closes #1", &[(REPO, 1)], &[]);
    fork_draft["isDraft"] = json!(true);
    fork_draft["isCrossRepository"] = json!(true);
    fork_draft["title"] = json!("Fork draft for #1");
    fork_draft["url"] = json!("https://github.com/acme/widgets/pull/71");
    fork_draft["author"] = json!({"login": "fork-dev"});
    h.github.set_pr(REPO, 71, fork_draft);

    // #2 + #3: one ready same-repo PR closes #2 AND references #3 in its body (both must be held).
    let mut multi = open_pr(72, "main", "feat/2-and-3", "Closes #2\nRefs #3", &[(REPO, 2)], &[]);
    multi["title"] = json!("Fix #2 and prep #3");
    multi["url"] = json!("https://github.com/acme/widgets/pull/72");
    multi["author"] = json!({"login": "same-dev"});
    h.github.set_pr(REPO, 72, multi);

    // #4: closedByPullRequestsReferences has a MERGED PR (ignored) and an OPEN draft PR (holds).
    h.github.set_issue_closed_by_prs(
        REPO,
        4,
        vec![
            json!({
                "number": 73,
                "url": "https://github.com/acme/widgets/pull/73",
                "title": "Already merged",
                "state": "MERGED",
                "isDraft": false,
                "author": {"login": "old-dev"},
                "repository": {"nameWithOwner": REPO}
            }),
            json!({
                "number": 74,
                "url": "https://github.com/acme/widgets/pull/74",
                "title": "Draft closing #4",
                "state": "OPEN",
                "isDraft": true,
                "author": {"login": "draft-dev"},
                "repository": {"nameWithOwner": REPO}
            }),
        ],
    );

    // #5: cross-referenced by an open ready PR in another repository (acme/tools#88).
    h.github.set_issue_cross_ref_prs(
        REPO,
        5,
        vec![json!({
            "number": 88,
            "url": "https://github.com/acme/tools/pull/88",
            "title": "Cross-repo work for widgets#5",
            "state": "OPEN",
            "isDraft": false,
            "author": {"login": "cross-dev"},
            "repository": {"nameWithOwner": TOOLS}
        })],
    );

    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#6"], "{f}");
    assert_eq!(labels(&f["blocked"]), ["widgets#1", "widgets#2", "widgets#3", "widgets#4", "widgets#5"], "{f}");

    let by = |n: u64| f["blocked"].as_array().unwrap().iter().find(|b| b["number"] == n).unwrap().clone();
    assert_eq!(
        by(1)["openPrs"],
        json!([{
            "repo": REPO,
            "number": 71,
            "url": "https://github.com/acme/widgets/pull/71",
            "draft": true,
            "author": "fork-dev",
            "title": "Fork draft for #1"
        }])
    );
    assert_eq!(by(1)["wait"]["kind"], "openPr");
    assert_eq!(by(1)["wait"]["targets"][0]["kind"], "pr");
    assert_eq!(by(1)["wait"]["targets"][0]["draft"], true);
    assert_eq!(by(1)["wait"]["targets"][0]["author"], "fork-dev");

    assert_eq!(by(2)["openPrs"][0]["number"], 72);
    assert_eq!(by(2)["openPrs"][0]["draft"], false);
    assert_eq!(by(2)["openPrs"][0]["author"], "same-dev");
    assert_eq!(by(3)["openPrs"][0]["number"], 72);
    assert_eq!(by(3)["openPrs"][0]["url"], "https://github.com/acme/widgets/pull/72");

    // Merged PR #73 ignored; open draft PR #74 holds #4.
    assert_eq!(by(4)["openPrs"].as_array().unwrap().len(), 1, "{}", by(4));
    assert_eq!(by(4)["openPrs"][0]["number"], 74);
    assert_eq!(by(4)["openPrs"][0]["draft"], true);
    assert_eq!(by(4)["openPrs"][0]["author"], "draft-dev");

    // Cross-repo PR acme/tools#88 holds widgets#5.
    assert_eq!(
        by(5)["openPrs"],
        json!([{
            "repo": TOOLS,
            "number": 88,
            "url": "https://github.com/acme/tools/pull/88",
            "draft": false,
            "author": "cross-dev",
            "title": "Cross-repo work for widgets#5"
        }])
    );

    // Auto-launch launches ONLY #6 (never competes with #1..=#5).
    reconcile(&h).await;
    assert_eq!(titles(&h), ["widgets#6: Issue 6"]);
}

#[tokio::test]
async fn open_pr_hold_exempts_only_active_board_ticket_for_that_particular_issue_across_repos() {
    let cfg = Config::from_value(json!({
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 6, "launch": "ask"}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

    // Matching issue number #42 across BOTH repos, plus #43, #44, #45, #46 in widgets.
    issue(&h, REPO, 42, &[FLOW], 1);
    issue(&h, REPO, 43, &[FLOW], 2);
    issue(&h, REPO, 44, &[FLOW], 3);
    issue(&h, REPO, 45, &[FLOW], 4);
    issue(&h, REPO, 46, &[FLOW], 5);
    issue(&h, TOOLS, 42, &[FLOW], 6);

    // Active board ticket for acme/widgets#42 owns acme/widgets#100.
    ticket(&h, "mcp:t-w42", "widgets#42").await;
    h.wf(
        "mcp:t-w42",
        "pr",
        json!({"event": "opened", "repo": REPO, "pr": 100, "head": "aaaaaaa", "publishing": "Publishing: pr -> (none)"}),
    )
    .await;
    // PR acme/widgets#100 closes widgets#42, ALSO references widgets#43 AND acme/tools#42!
    let mut pr100 = open_pr(100, "main", "feat/42", "Closes #42\nRefs #43\nRefs acme/tools#42", &[(REPO, 42)], &[]);
    pr100["author"] = json!({"login": "bot-dev"});
    h.github.set_pr(REPO, 100, pr100);

    // Active board ticket for acme/tools#99 owns acme/tools#200 (via child worker).
    // Verify acme/widgets#200 (same PR number, different repo) is NOT exempted on widgets#44,
    // and acme/tools#200 cross-referencing widgets#45 is NOT exempted on widgets#45.
    issue(&h, TOOLS, 99, &[], 7);
    ticket(&h, "mcp:t-tools99", "tools#99").await;
    h.fake.put(inspan::fake::thread("mcp:w-tools99", "running", T0));
    h.wf(
        "mcp:w-tools99",
        "join",
        json!({"parent": "mcp:t-tools99", "label": "tools#99 PR 1/1", "role": "worker", "issue": "acme/tools#99"}),
    )
    .await;
    h.wf(
        "mcp:w-tools99",
        "pr",
        json!({"event": "opened", "repo": TOOLS, "pr": 200, "head": "bbbbbbb", "publishing": "Publishing: pr -> (none)"}),
    )
    .await;
    let mut pr_w200 = open_pr(200, "main", "feat/44", "Closes #44", &[(REPO, 44)], &[]);
    pr_w200["author"] = json!({"login": "external-dev"});
    h.github.set_pr(REPO, 200, pr_w200);
    h.github.set_issue_cross_ref_prs(
        REPO,
        45,
        vec![json!({
            "number": 200,
            "url": "https://github.com/acme/tools/pull/200",
            "title": "Tools PR 200",
            "state": "OPEN",
            "isDraft": false,
            "author": {"login": "tools-dev"},
            "repository": {"nameWithOwner": TOOLS}
        })],
    );

    // Closed board ticket for widgets#46 owned widgets#106, but the ticket is now closed while PR #106 & issue #46 stay open.
    ticket(&h, "mcp:t-w46", "widgets#46").await;
    h.wf(
        "mcp:t-w46",
        "pr",
        json!({"event": "opened", "repo": REPO, "pr": 106, "head": "ccccccc", "publishing": "Publishing: pr -> (none)"}),
    )
    .await;
    h.wf("mcp:t-w46", "send", json!({"kind": "handoff", "body": "stopped"})).await;
    let mut pr106 = open_pr(106, "main", "feat/46", "Closes #46", &[(REPO, 46)], &[]);
    pr106["author"] = json!({"login": "former-bot"});
    h.github.set_pr(REPO, 106, pr106);

    // Also open an unqualified PR acme/tools#201 `Closes #44` - must NOT hold acme/widgets#44 (different repo).
    let mut pr_t201 = open_pr(201, "main", "feat/44-tools", "Closes #44", &[(TOOLS, 44)], &[]);
    pr_t201["author"] = json!({"login": "tools-other"});
    h.github.set_pr(TOOLS, 201, pr_t201);

    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), Vec::<String>::new(), "{f}");
    assert_eq!(labels(&f["blocked"]), ["widgets#43", "widgets#44", "widgets#45", "widgets#46", "tools#42"], "{f}");
    let by = |repo: &str, n: u64| {
        f["blocked"].as_array().unwrap().iter().find(|b| b["repo"] == repo && b["number"] == n).unwrap().clone()
    };
    // widgets#43 is held by widgets#100 even though widgets#42's ticket owns widgets#100.
    assert_eq!(by(REPO, 43)["openPrs"][0]["number"], 100);
    // tools#42 is held by widgets#100 (cross-repo ref) even though widgets#42's ticket owns widgets#100.
    assert_eq!(by(TOOLS, 42)["openPrs"][0]["repo"], REPO);
    assert_eq!(by(TOOLS, 42)["openPrs"][0]["number"], 100);
    // widgets#44 is held ONLY by widgets#200 (NOT exempted by tools#200, and NOT matched by tools#201 Closes #44).
    assert_eq!(by(REPO, 44)["openPrs"].as_array().unwrap().len(), 1, "{}", by(REPO, 44));
    assert_eq!(by(REPO, 44)["openPrs"][0]["repo"], REPO);
    assert_eq!(by(REPO, 44)["openPrs"][0]["number"], 200);
    // widgets#45 is held by tools#200 even though tools#99's active ticket owns tools#200.
    assert_eq!(by(REPO, 45)["openPrs"][0]["repo"], TOOLS);
    assert_eq!(by(REPO, 45)["openPrs"][0]["number"], 200);
    // widgets#46 is held by widgets#106 because its ticket closed.
    assert_eq!(by(REPO, 46)["openPrs"][0]["number"], 106);
}

#[tokio::test]
async fn live_pre_reservation_check_holds_standalone_issue_for_fork_draft_pr_with_serialization_off() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 1,
            "launch": "auto",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h, REPO, 1, &[FLOW], 1);

    // Gate on `issueNode` (the final pre-reservation GitHub read inside `reserve_label`, after scan,
    // project resolution, model resolution, and epic preview) to prove a fork draft PR opened during
    // the very last await before reservation still stops the launch and leaves the slot free.
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));

    let (pick, ()) = within("fork draft PR opened between scan and reservation", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            let mut fork_draft = open_pr(77, "main", "fork-draft-1", "Closes #1", &[(REPO, 1)], &[]);
            fork_draft["isDraft"] = json!(true);
            fork_draft["isCrossRepository"] = json!(true);
            fork_draft["title"] = json!("WIP fork fix for #1");
            fork_draft["url"] = json!("https://github.com/acme/widgets/pull/77");
            fork_draft["author"] = json!({"login": "forker"});
            h.github.set_pr(REPO, 77, fork_draft);
            gate.release();
        })
    })
    .await;

    // Competing launch prevented, launch slot stays free.
    assert!(h.fake.launched().is_empty(), "must not launch: {pick}");
    assert!(board_rows(&h).is_empty(), "must not reserve a board slot");
    let reason = pick["picked"][0]["reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("#77") && reason.contains("draft") && reason.contains("@forker"),
        "expected open PR block reason, got: {pick}"
    );

    // Subsequent board flow read immediately shows the newly opened draft PR and free slot.
    let f = flow(&h).await;
    assert_eq!(f["active"], 0, "{f}");
    assert_eq!(f["free"], 1, "{f}");
    assert_eq!(labels(&f["queue"]), Vec::<String>::new(), "{f}");
    assert_eq!(labels(&f["blocked"]), ["widgets#1"], "{f}");
    assert_eq!(
        f["blocked"][0]["openPrs"],
        json!([{
            "repo": REPO,
            "number": 77,
            "url": "https://github.com/acme/widgets/pull/77",
            "draft": true,
            "author": "forker",
            "title": "WIP fork fix for #1"
        }]),
        "{f}"
    );
}

#[tokio::test]
async fn live_pre_reservation_check_holds_card_launch_for_cross_ref_pr_with_serialization_off() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO, TOOLS],
            "optIn": {"label": FLOW},
            "maxTickets": 1,
            "launch": "ask",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    issue(&h, REPO, 1, &[FLOW], 1);

    let card = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssueOpenPrs").call(1).gate(&gate));

    let (answer, ()) = within("cross-repo draft PR opened before card launch reservation", async {
        tokio::join!(h.app.wf.answer(&card, "launch"), async {
            gate.arrived().await;
            h.github.set_issue_cross_ref_prs(
                REPO,
                1,
                vec![json!({
                    "number": 91,
                    "url": "https://github.com/acme/tools/pull/91",
                    "title": "Cross-repo draft",
                    "state": "OPEN",
                    "isDraft": true,
                    "author": {"login": "ext-contributor"},
                    "repository": {"nameWithOwner": TOOLS}
                })],
            );
            gate.release();
        })
    })
    .await;

    let err = format!("{:#}", answer.unwrap_err());
    assert!(
        err.contains("resolved and nothing launched")
            && err.contains("acme/tools#91")
            && err.contains("draft")
            && err.contains("@ext-contributor"),
        "{err}"
    );
    assert!(h.fake.launched().is_empty());
    assert!(flow_cards(&h).is_empty());

    let f = flow(&h).await;
    assert_eq!(f["free"], 1, "{f}");
    assert_eq!(labels(&f["blocked"]), ["widgets#1"], "{f}");
    assert_eq!(f["blocked"][0]["openPrs"][0]["repo"], TOOLS);
    assert_eq!(f["blocked"][0]["openPrs"][0]["number"], 91);
    assert_eq!(f["blocked"][0]["openPrs"][0]["draft"], true);
    assert_eq!(f["blocked"][0]["openPrs"][0]["author"], "ext-contributor");
}

#[tokio::test]
async fn open_pr_hold_paginates_closing_and_cross_reference_connections_and_fails_closed() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO, TOOLS],
            "optIn": {"label": FLOW},
            "maxTickets": 2,
            "launch": "auto",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    // Force 1 node per page on issue-side PR connections so the open PR sits on page 2.
    h.github.set_issue_pr_ref_page(1);
    h.github.set_issue_closed_by_prs(
        REPO,
        1,
        vec![
            json!({
                "number": 10, "url": "https://github.com/acme/widgets/pull/10",
                "title": "Old merged", "state": "MERGED", "isDraft": false,
                "author": {"login": "old"}, "repository": {"nameWithOwner": REPO}
            }),
            json!({
                "number": 11, "url": "https://github.com/acme/widgets/pull/11",
                "title": "Page 2 draft", "state": "OPEN", "isDraft": true,
                "author": {"login": "page2-close"}, "repository": {"nameWithOwner": REPO}
            }),
        ],
    );
    h.github.set_issue_cross_ref_prs(
        REPO,
        2,
        vec![
            json!({
                "number": 20, "url": "https://github.com/acme/tools/pull/20",
                "title": "Closed cross ref", "state": "CLOSED", "isDraft": false,
                "author": {"login": "old"}, "repository": {"nameWithOwner": TOOLS}
            }),
            json!({
                "number": 21, "url": "https://github.com/acme/tools/pull/21",
                "title": "Page 2 cross ref", "state": "OPEN", "isDraft": false,
                "author": {"login": "page2-xref"}, "repository": {"nameWithOwner": TOOLS}
            }),
        ],
    );

    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#3"], "{f}");
    assert_eq!(labels(&f["blocked"]), ["widgets#1", "widgets#2"], "{f}");
    assert_eq!(f["blocked"][0]["openPrs"][0]["number"], 11, "{f}");
    assert_eq!(f["blocked"][1]["openPrs"][0]["repo"], TOOLS, "{f}");
    assert_eq!(f["blocked"][1]["openPrs"][0]["number"], 21, "{f}");

    // During live reservation for widgets#3, a cross-ref PR appears on page 2 and the tail page fails:
    // must fail closed (retryable deferral, nothing launched).
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let (pick, ()) = within("failed cross-ref tail during reservation", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            h.github.fault(Rule::on("flowIssueCrossRefsTail").call(1).fail(Failure::down("tail page failed")));
            h.github.set_issue_cross_ref_prs(
                REPO,
                3,
                vec![
                    json!({
                        "number": 30, "url": "https://github.com/acme/tools/pull/30",
                        "title": "Closed xref", "state": "CLOSED", "isDraft": false,
                        "author": {"login": "old"}, "repository": {"nameWithOwner": TOOLS}
                    }),
                    json!({
                        "number": 31, "url": "https://github.com/acme/tools/pull/31",
                        "title": "Open page 2 xref", "state": "OPEN", "isDraft": true,
                        "author": {"login": "late-xref"}, "repository": {"nameWithOwner": TOOLS}
                    }),
                ],
            );
            gate.release();
        })
    })
    .await;
    assert!(h.fake.launched().is_empty(), "must fail closed when tail page fails: {pick}");
    assert_eq!(pick["picked"][0]["retryable"], true, "{pick}");
}

#[tokio::test]
async fn open_pr_hold_ignores_unrelated_fork_branch_name_without_issue_refs() {
    let h = flowing(2);
    issue(&h, REPO, 42, &[FLOW], 1);
    let mut fork_pr = open_pr(95, "main", "fix/42-incident", "Unrelated fork work", &[], &[]);
    fork_pr["isCrossRepository"] = json!(true);
    fork_pr["title"] = json!("Unrelated refactor");
    fork_pr["author"] = json!({"login": "fork-dev"});
    h.github.set_pr(REPO, 95, fork_pr);

    let f = flow(&h).await;
    assert_eq!(labels(&f["queue"]), ["widgets#42"], "{f}");
    assert_eq!(labels(&f["blocked"]), Vec::<String>::new(), "{f}");
}

#[tokio::test]
async fn manual_board_launch_defers_in_progress_status_when_unowned_open_pr_exists() {
    let h = flowing(2);
    h.github.set_planning_statuses(REPO, &["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"]);
    issue(&h, REPO, 41, &[], 1);
    issue(&h, REPO, 42, &[], 2);
    let mut fork_draft = open_pr(81, "main", "fork-41", "Closes #41", &[(REPO, 41)], &[]);
    fork_draft["isDraft"] = json!(true);
    fork_draft["isCrossRepository"] = json!(true);
    fork_draft["author"] = json!({"login": "contributor"});
    h.github.set_pr(REPO, 81, fork_draft);

    let r1 = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#41' })").await);
    assert_eq!(r1["ok"], true, "{r1}");
    assert_eq!(r1["issueStatus"]["set"], false, "must defer In progress Status write while open PR exists: {r1}");
    assert_eq!(r1["issueStatus"]["reason"], "openPr", "{r1}");
    assert!(
        !h.github.operations().iter().any(|op| op == "setIssueStatus"),
        "must not write setIssueStatus before user approves existing_pr gate: {:?}",
        h.github.operations()
    );

    // Issue without an open PR still moves to In progress on manual launch.
    let r2 = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#42' })").await);
    assert_eq!(r2["ok"], true, "{r2}");
    assert_eq!(r2["issueStatus"]["status"], "In progress", "{r2}");

    // If the open-PR verification fails, manual launch fails closed and surfaces deferred Status write.
    issue(&h, REPO, 43, &[], 3);
    let writes_before = h.github.operations().iter().filter(|op| *op == "setIssueStatus").count();
    h.github.fault(Rule::on("flowReserveOpenPrs").call(1).fail(Failure::down("open PR read failed")));
    let r3 = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#43' })").await);
    assert_eq!(r3["ok"], true, "{r3}");
    assert_eq!(r3["issueStatus"]["set"], false, "must defer In progress Status write when open PR check fails: {r3}");
    assert_eq!(r3["issueStatus"]["reason"], "deferred", "{r3}");
    assert_eq!(
        h.github.operations().iter().filter(|op| *op == "setIssueStatus").count(),
        writes_before,
        "must not write setIssueStatus when open PR check fails"
    );
}

#[tokio::test]
async fn open_pr_reservation_check_rejects_issue_node_change_during_pr_read() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 1,
            "launch": "auto",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h, REPO, 1, &[FLOW], 1);

    let gate = Gate::new();
    h.github.fault(Rule::on("flowReserveOpenPrs").call(1).gate(&gate));
    let (pick, ()) = within("issue node changes during open-PR reservation read", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            // After issueNode verified the original node ID, the slug is reused for a different issue node.
            h.github.update_issue(REPO, 1, json!({"id": "I_reused_slug_after_rename"}));
            gate.release();
        })
    })
    .await;

    assert!(h.fake.launched().is_empty(), "must not reserve after issue node changed: {pick}");
    assert_eq!(pick["picked"][0]["retryable"], true, "{pick}");
    assert_eq!(pick["picked"][0]["launched"]["nodeMoved"], true, "{pick}");
}

#[tokio::test]
async fn open_pr_reservation_check_does_not_hold_board_lock_across_github_reads() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 2,
            "launch": "auto",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 99, &[], 2);

    // Put an unrelated ticket with an open board gate card on the board.
    h.fake.put(inspan::fake::thread("mcp:other", "running", T0));
    h.wf(
        "mcp:other",
        "join",
        json!({"parent": BOARD, "label": "widgets#99", "role": "ticket", "issue": "acme/widgets#99"}),
    )
    .await;
    h.wf(
        "mcp:other",
        "send",
        json!({"kind": "gate", "gate": "confirm", "body": "**ACTION NEEDED:** continue?", "options": ["yes", "no"]}),
    )
    .await;
    let other_card = h.app.wf.cards().unwrap()[0].id.clone();

    let gate = Gate::new();
    h.github.fault(Rule::on("flowReserveOpenPrs").call(1).gate(&gate));
    let (pick, answered) = within("answering unrelated card while open-PR reservation read is in flight", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            // Must succeed without deadlocking on the global board mutex while flowReserveOpenPrs is gated.
            let ans = h.app.wf.answer(&other_card, "yes").await.unwrap();
            gate.release();
            ans
        })
    })
    .await;

    assert_eq!(answered["card"], other_card, "{answered}");
    assert_eq!(pick["picked"][0]["launched"]["ok"], true, "{pick}");
}

#[tokio::test]
async fn board_start_run_card_refuses_when_epic_has_unowned_open_pr() {
    let h = flowing(2);
    epic(&h);
    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    assert_eq!(r["ok"], true, "{r}");
    let _watcher = join_launched(&h, 10).await;
    let cards = run_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let card_id = cards[0]["id"].as_str().unwrap().to_string();

    // Before the user clicks "start run" on the board card, a fork draft PR opens targeting the epic.
    let mut fork_draft = open_pr(99, "main", "fork-epic-10", "Closes #10", &[(REPO, 10)], &[]);
    fork_draft["isDraft"] = json!(true);
    fork_draft["isCrossRepository"] = json!(true);
    fork_draft["author"] = json!({"login": "ext-dev"});
    h.github.set_pr(REPO, 99, fork_draft);

    let err = h.app.wf.answer(&card_id, "start run").await.unwrap_err().to_string();
    assert!(err.contains("PR #99") && err.contains("@ext-dev"), "{err}");
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert!(runs.as_array().unwrap().is_empty(), "must not start epic run when epic has open PR: {runs}");

    // Uncarded board start (Graph / Inspector "Launch epic..." -> run_start) is also blocked.
    let err2 = h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await.text;
    assert!(err2.contains("PR #99") && err2.contains("@ext-dev"), "{err2}");

    // Explicitly naming the approved PR overrides only that PR and allows starting the epic run.
    let ok = result(
        &h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10', allowOpenPrs: ['acme/widgets#99'] })").await,
    );
    assert_eq!(ok["run"]["state"], "active", "{ok}");
}

#[tokio::test]
async fn dismissing_flow_card_during_open_pr_reservation_read_launches_nothing() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 1,
            "launch": "ask",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h, REPO, 1, &[FLOW], 1);

    let card_id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let gate = Gate::new();
    h.github.fault(Rule::on("flowReserveOpenPrs").call(1).gate(&gate));
    let (ans, dismissed) = within("dismissing card while flowReserveOpenPrs is in flight", async {
        tokio::join!(h.app.wf.answer(&card_id, "launch"), async {
            gate.arrived().await;
            let d = h.app.wf.dismiss(&card_id).await.unwrap();
            gate.release();
            d
        })
    })
    .await;

    assert_eq!(dismissed["dismissed"], true, "{dismissed}");
    assert!(ans.is_err(), "dismissed card must not launch: {ans:?}");
    assert!(h.fake.launched().is_empty(), "must launch zero threads after dismissal");
}

#[tokio::test]
async fn open_pr_reservation_tail_rejects_issue_closed_mid_pagination() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO, TOOLS],
            "optIn": {"label": FLOW},
            "maxTickets": 1,
            "launch": "auto",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    issue(&h, REPO, 1, &[FLOW], 1);
    h.github.set_issue_pr_ref_page(1);

    let issue_gate = Gate::new();
    let tail_gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&issue_gate));
    let (pick, ()) = within("issue closes before cross-ref tail page returns", async {
        tokio::join!(next(&h), async {
            issue_gate.arrived().await;
            // Add two closed cross-refs so reservation must fetch page 2, then gate that tail page.
            h.github.set_issue_cross_ref_prs(
                REPO,
                1,
                vec![
                    json!({
                        "number": 30, "url": "https://github.com/acme/tools/pull/30",
                        "title": "Closed 1", "state": "CLOSED", "isDraft": false,
                        "author": {"login": "old"}, "repository": {"nameWithOwner": TOOLS}
                    }),
                    json!({
                        "number": 31, "url": "https://github.com/acme/tools/pull/31",
                        "title": "Closed 2", "state": "CLOSED", "isDraft": false,
                        "author": {"login": "old"}, "repository": {"nameWithOwner": TOOLS}
                    }),
                ],
            );
            h.github.fault(Rule::on("flowIssueCrossRefsTail").call(1).gate(&tail_gate));
            issue_gate.release();
            tail_gate.arrived().await;
            h.github.update_issue(REPO, 1, json!({"state": "CLOSED"}));
            tail_gate.release();
        })
    })
    .await;

    assert!(h.fake.launched().is_empty(), "must not reserve after issue closed mid-pagination: {pick}");
    assert_eq!(pick["picked"][0]["retryable"], true, "{pick}");
}

#[tokio::test]
async fn manual_launch_status_guard_defers_when_pr_check_sees_different_issue_node() {
    let h = flowing(2);
    h.github.set_planning_statuses(REPO, &["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"]);
    issue(&h, REPO, 44, &[], 1);

    let gate = Gate::new();
    h.github.fault(Rule::on("flowReserveOpenPrs").call(1).gate(&gate));
    let (r, ()) = within("issue node changes between issueStatus and open-PR check", async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#44' })"), async {
            gate.arrived().await;
            h.github.update_issue(REPO, 44, json!({"id": "I_other_issue_node"}));
            gate.release();
        })
    })
    .await;
    let r = result(&r);
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["issueStatus"]["set"], false, "{r}");
    assert_eq!(r["issueStatus"]["reason"], "deferred", "{r}");
    assert!(
        !h.github.operations().iter().any(|op| op == "setIssueStatus"),
        "must not write setIssueStatus when PR check sees a different issue node: {:?}",
        h.github.operations()
    );
}

#[tokio::test]
async fn manual_launch_status_guard_stops_when_issue_closes_before_open_pr_read() {
    let h = flowing(2);
    h.github.set_planning_statuses(REPO, &["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"]);
    issue(&h, REPO, 45, &[], 1);

    let gate = Gate::new();
    h.github.fault(Rule::on("flowReserveOpenPrs").call(1).gate(&gate));
    let (r, ()) = within("issue closes between issueStatus and open-PR check", async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#45' })"), async {
            gate.arrived().await;
            h.github.update_issue(REPO, 45, json!({"state": "CLOSED"}));
            gate.release();
        })
    })
    .await;
    let r = result(&r);
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["issueStatus"]["set"], false, "{r}");
    assert_eq!(r["issueStatus"]["reason"], "closed", "{r}");
    assert!(
        !h.github.operations().iter().any(|op| op == "setIssueStatus"),
        "must not write setIssueStatus after issue confirmed closed: {:?}",
        h.github.operations()
    );
}

#[tokio::test]
async fn dismissing_flow_card_after_reservation_does_not_fail_dispatch_or_skip_status() {
    let cfg = Config::from_value(json!({
        "flow": {
            "repos": [REPO],
            "optIn": {"label": FLOW},
            "maxTickets": 1,
            "launch": "ask",
            "serializeFileConflicts": false
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.set_planning_statuses(REPO, &["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    issue(&h, REPO, 1, &[FLOW], 1);

    let card_id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let (ans, dismissed) = within("dismissing card after reservation while harness launch is in flight", async {
        tokio::join!(h.app.wf.answer(&card_id, "launch"), async {
            gate.arrived().await;
            let d = h.app.wf.dismiss(&card_id).await;
            gate.release();
            d
        })
    })
    .await;

    assert!(dismissed.is_err(), "card must already be consumed atomically at reservation: {dismissed:?}");
    let out = ans.unwrap();
    assert_eq!(out["launched"]["ok"], true, "{out}");
    assert_eq!(out["launched"]["issueStatus"]["status"], "In progress", "{out}");
}

#[tokio::test]
async fn live_conflict_check_retires_a_previewing_card_when_a_pick_sees_a_blocker() {
    let h = serialized_flow_with_running_ticket(2, "ask").await;
    let id = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let preview = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&preview));

    let (answer, pick) = within("blocking the previewing issue", async {
        tokio::join!(h.app.wf.answer(&id, "launch"), async {
            preview.arrived().await;
            h.github.update_issue(REPO, 2, json!({"labels": {"nodes": [{"name": FLOW}, {"name": "blocked"}]}}));
            let pick = next(&h).await;
            preview.release();
            pick
        })
    })
    .await;

    assert_eq!(pick["retired"], json!([id]));
    assert_eq!(pick["offered"], json!([]));
    assert!(answer.is_err(), "{answer:?}");
    assert!(titles(&h).is_empty());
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
async fn a_triage_stopped_before_its_brief_is_briefed_once_after_a_restart() {
    let h = flowing(4);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    let s = crate::board::start(h).await;
    crate::board::stop_at_the_brief(&s, s.h.app.wf.start_flow_triage()).await;
    assert!(s.h.fake.sent().is_empty());
    let unbriefed = s.h.app.store.asks_unbriefed().unwrap();
    assert_eq!(unbriefed.len(), 1, "{unbriefed:?}");
    let stored = unbriefed[0].brief.clone();
    assert!(stored.send_request_id.starts_with("inspan-triage-send-"), "{stored:?}");

    let s = s.restart().await;
    assert!(s.get("/api/state").await["flowTriage"].get("brief").is_none());
    s.h.app.wf.board_tick().await.unwrap();
    s.h.app.wf.board_tick().await.unwrap();
    let sent = s.h.fake.sent();
    assert_eq!(sent.len(), 1, "the brief goes out once: {sent:?}");
    assert_eq!(
        (&sent[0]["threadId"], &sent[0]["clientRequestId"], &sent[0]["message"]),
        (&json!("launch:1"), &json!(stored.send_request_id), &json!(stored.brief))
    );
    assert!(s.h.app.store.asks_unbriefed().unwrap().is_empty());

    s.h.fake.put(inspan::fake::thread("launch:1", "completed", "2026-10-18T10:01:00Z"));
    s.h.fake.set_items(
        "launch:1",
        vec![
            json!({"type": "assistant_message", "position": 1, "text": r#"{"summary": "No changes.", "changes": []}"#}),
        ],
    );
    s.h.app.wf.check_asks(None).await.unwrap();
    let triage = s.get("/api/state").await["flowTriage"].clone();
    assert_eq!((&triage["id"], &triage["status"]), (&json!("t1"), &json!("ready")), "{triage}");
}

fn finish_triage(s: &crate::board::Srv, thread: &str) {
    s.h.fake.put(inspan::fake::thread(thread, "completed", "2026-10-18T10:01:00Z"));
    s.h.fake.set_items(
        thread,
        vec![
            json!({"type": "assistant_message", "position": 1, "text": r#"{"summary": "No changes.", "changes": []}"#}),
        ],
    );
}

#[tokio::test]
async fn a_triage_that_answers_before_t3_confirms_its_brief_supersedes_the_last_review() {
    let h = flowing(4);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    let s = crate::board::start(h).await;
    s.h.app.wf.start_flow_triage().await.unwrap();
    finish_triage(&s, "launch:1");
    s.h.app.wf.check_asks(None).await.unwrap();
    assert_eq!(s.get("/api/state").await["flowTriage"]["status"], "ready");

    s.h.fake.fault(Rule::on("t3_thread_send").fail_after_effect(Failure::down("the reply was lost")));
    let started = s.h.app.wf.start_flow_triage().await.unwrap();
    assert_eq!((&started["id"], &started["status"]), (&json!("t2"), &json!("running")), "{started}");
    assert_eq!(s.h.app.store.asks_unbriefed().unwrap().len(), 1);
    finish_triage(&s, "launch:2");
    s.h.app.wf.check_asks(None).await.unwrap();

    assert!(s.h.app.store.asks_unbriefed().unwrap().is_empty());
    let (_, t1) = s.h.app.store.triage_get(1).unwrap().unwrap();
    assert!(!t1["settledAt"].is_null(), "the answered replacement supersedes t1: {t1}");
    let triage = s.get("/api/state").await["flowTriage"].clone();
    assert_eq!((&triage["id"], &triage["status"]), (&json!("t2"), &json!("ready")), "{triage}");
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
    let skill_read =
        s.h.exec(&format!("async () => (await wf.skill({{ name: 'pr', repo: {:?} }})).status", s.h.dir.path())).await;
    assert!(!skill_read.is_error, "an unidentified skill lookup stays allowed: {}", skill_read.text);
    let theme_read = s.h.exec("async () => (await wf.theme.read()).active.dark.id").await;
    assert!(!theme_read.is_error, "an unidentified theme read stays allowed: {}", theme_read.text);
    let theme_write = s.h.exec("async () => wf.theme.propose({ theme: {} })").await;
    assert!(theme_write.text.contains("caller thread id is required"), "{}", theme_write.text);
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
    assert!(s.h.app.wf.ask_poll_due(4), "the answer poll keeps retrying the stop past the timeout");
    s.h.fake.clear_faults_on("t3_thread_interrupt");
    assert!(!s.h.app.wf.check_asks(None).await.unwrap(), "retry should stop thread and finish polling");
    assert!(!s.h.app.wf.ask_poll_due(4));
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
    s.h.fake.fault(Rule::on("t3_thread_send").fail(Failure::refused("t3_thread_send: send refused")));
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
        json!({"total": 4, "running": 1, "blocked": 0, "ready": 0, "waiting": 0, "skipped": 0, "stalled": 0, "done": 3})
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
async fn the_board_keeps_finished_runs_by_finish_time() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[LANE], 1);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    add_finished_runs(&h, json!({"kind": "lane", "lane": "beta"}));
    h.clock.advance_minutes(11);
    finish(&h, 1).await;

    let runs = h.app.wf.run_list().await.unwrap();
    assert_eq!(runs.len(), 10);
    assert!(runs.iter().any(|r| r.id == "run-1" && r.state == inspan::flow_run::RunState::Done));
    assert!(!runs.iter().any(|r| r.id == "run-11"));
}

pub(crate) fn add_finished_runs(h: &H, target: Value) {
    for minute in (1..=10).rev() {
        let run = json!({
            "target": target, "members": [], "slots": 1,
            "state": "done", "startedAt": T0, "updatedAt": at(minute)
        });
        h.app.store.flow_run_add(&run.to_string()).unwrap();
    }
}

#[tokio::test]
async fn retrying_label_cleanup_does_not_make_an_old_cancel_recent() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.unreachable();
    let failed = h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await;
    assert!(!err_text(&failed).is_empty(), "{failed:?}");
    h.github.clear_faults();
    add_finished_runs(&h, json!({"kind": "lane", "lane": "beta"}));
    h.clock.advance_minutes(11);

    let runs = h.app.wf.run_list().await.unwrap();
    assert_eq!(runs.len(), 11);
    assert!(runs.iter().any(|r| r.id == "run-1" && !r.held.is_empty()));
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    let runs = h.app.wf.run_list().await.unwrap();
    assert_eq!(runs.len(), 10);
    assert!(!runs.iter().any(|r| r.id == "run-1"));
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

async fn stale_run_card(h: &H) -> (String, String) {
    epic(h);
    launch_epic(h, 10).await;
    let watcher = join_launched(h, 10).await;
    let card = run_cards(h)[0]["id"].as_str().unwrap().to_string();
    h.github.close_issue(REPO, 12);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#11' })").await);
    join_launched(h, 11).await;
    (watcher, card)
}

#[tokio::test]
async fn start_run_on_a_card_with_nothing_left_to_start_closes_it_and_says_why() {
    let h = flowing(4);
    let (watcher, card) = stale_run_card(&h).await;

    let err = format!("{:#}", h.app.wf.answer(&card, "start run").await.unwrap_err());

    assert!(err.contains("nothing to run"), "{err}");
    assert!(err.contains("widgets#11: A ticket is running for this issue"), "{err}");
    assert!(err.contains("its run card is closed"), "{err}");
    assert!(run_cards(&h).is_empty());
    let msgs = told(&h, &watcher);
    assert!(msgs.iter().any(|m| m.contains("No flow run for epic acme/widgets#10")), "{msgs:?}");
    assert!(result(&h.exec("async () => wf.flow.runs()").await).as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_flow_pick_closes_a_run_card_once_nothing_is_left_to_start() {
    let h = flowing(4);
    epic(&h);
    launch_epic(&h, 10).await;
    join_launched(&h, 10).await;
    next(&h).await;
    assert_eq!(run_cards(&h).len(), 1, "a card with sub-issues left to start stays");
    let h = flowing(4);
    let (watcher, _) = stale_run_card(&h).await;

    next(&h).await;

    assert!(run_cards(&h).is_empty());
    let msgs = told(&h, &watcher);
    assert!(msgs.iter().any(|m| m.contains("No flow run for epic acme/widgets#10")), "{msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("already has a ticket") || m.contains("A ticket is running")), "{msgs:?}");
}

#[tokio::test]
async fn a_run_card_stays_while_a_body_defined_sub_issue_is_open() {
    let h = flowing(4);
    epic(&h);
    issue(&h, REPO, 13, &[], 4);
    h.github.set_body(REPO, 13, "## Flow\n- Parent: #10\n");
    launch_epic(&h, 10).await;
    let watcher = join_launched(&h, 10).await;
    h.github.close_issue(REPO, 11);
    h.github.close_issue(REPO, 12);

    next(&h).await;

    assert_eq!(run_cards(&h).len(), 1);
    let msgs = told(&h, &watcher);
    assert!(!msgs.iter().any(|m| m.contains("No flow run for epic")), "{msgs:?}");
}

#[tokio::test]
async fn a_run_card_stays_for_a_sub_issue_added_since_the_cached_read() {
    let h = flowing(4);
    epic(&h);
    launch_epic(&h, 10).await;
    join_launched(&h, 10).await;
    for n in [11, 12] {
        result(&h.exec(&format!("async () => wf.launchTicket({{ issue: 'acme/widgets#{n}' }})")).await);
        join_launched(&h, n).await;
    }
    issue(&h, REPO, 13, &[], 4);
    h.github.set_body(REPO, 13, "## Flow\n- Parent: #10\n");

    next(&h).await;

    assert_eq!(run_cards(&h).len(), 1, "widgets#13 is left to start");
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
async fn a_local_ask_names_an_epic_watcher_as_watching_or_paused_and_never_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::from_value(json!({
        "maxTicketsTotal": 2,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    cfg.typesafe = crate::typesafe::enabled(dir.path());
    cfg.decisions.ask = true;
    let h = H::build(Vec::new(), cfg);
    std::mem::forget(dir);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let replies = (0..3).map(|_| crate::ask_local::classified("needs_me", "board", 0.97)).collect();
    let (_mock, base) = crate::typesafe::start(replies).await;
    h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    epic(&h);
    issue(&h, REPO, 13, &[], 4);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    let watcher = join_launched(&h, 10).await;
    let ask = || async { h.app.wf.ask("What needs me?").await.unwrap()["answer"].as_str().unwrap().to_string() };
    let watching = "[[ticket:acme/widgets#10]] is watching its epic's flow run and doesn't wait on you.";
    let paused = "[[ticket:acme/widgets#10]] is paused and watching its epic's flow run. It doesn't wait on you.";

    let card = run_cards(&h)[0]["id"].as_str().unwrap().to_string();
    let offered = ask().await;
    assert!(offered.contains(&format!("[[card:{card}]]")), "{offered}");
    h.app.wf.answer(&card, "start run").await.unwrap();
    let launched = h.fake.launched().len();
    let started = ask().await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    h.app.wf.pause_link(&watcher, true).await.unwrap();
    let held = ask().await;

    assert!(started.ends_with(watching) && !started.contains("decision"), "{started}");
    assert!(held.ends_with(paused), "{held}");
    assert_eq!(h.fake.launched().len(), launched, "a local answer launches nothing");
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
async fn an_epic_runs_preview_frees_the_slot_of_its_epics_ticket_once_it_has_a_node_id() {
    let h = capped(2, 2, "ask");
    epic(&h);
    h.fake.put(inspan::fake::thread("mcp:t10", "running", T0));
    h.wf(
        "mcp:t10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;
    ticket(&h, "mcp:t9", "gadgets#9").await;
    flow(&h).await;
    assert!(h.app.store.link_get("mcp:t10").unwrap().unwrap().identity.issue_node.is_some());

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

fn reads_of(h: &H, repo: &str) -> usize {
    h.github
        .calls()
        .iter()
        .filter(|c| c["operation"] == "flowIssues")
        .filter(|c| {
            format!(
                "{}/{}",
                c["variables"]["owner"].as_str().unwrap_or_default(),
                c["variables"]["name"].as_str().unwrap_or_default()
            ) == repo
        })
        .count()
}

async fn read_started(h: &H, repo: &str) {
    while reads_of(h, repo) == 0 {
        tokio::task::yield_now().await;
    }
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_flow_scan_reads_its_repos_at_once() {
    let h = three_repos();
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, TOOLS, 2, &[FLOW], 2);
    issue(&h, GADGETS, 3, &[FLOW], 3);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").gate(&gate));

    let (view, ()) = within("the scan with every repo read held", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrivals(3).await;
            gate.release();
        })
    })
    .await;

    assert_eq!(labels(&view.unwrap()["queue"]), ["widgets#1", "tools#2", "gadgets#3"]);
}

#[tokio::test]
async fn the_first_configured_repo_error_wins_over_a_faster_later_one() {
    let h = three_repos();
    issue(&h, REPO, 1, &[FLOW], 1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").target(TOOLS).gate(&gate));
    h.github.fault(Rule::on("flowIssues").target(TOOLS).fail(Failure::refused("tools is down")));
    h.github.fault(Rule::on("flowIssues").target(GADGETS).fail(Failure::refused("gadgets is down")));

    let (view, ()) = within("the scan with a held failure", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrived().await;
            read_started(&h, GADGETS).await;
            gate.release();
        })
    })
    .await;

    let err = format!("{:#}", view.unwrap_err());
    assert!(err.contains("tools is down") && !err.contains("gadgets"), "{err}");
}

#[tokio::test]
async fn the_first_discovered_repo_error_wins_when_every_discovered_repo_fails() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-alpha", "/src/alpha"), project("p-beta", "/src/beta")]);
    h.remotes.set("/src/alpha", "git@github.com:acme/alpha.git");
    h.remotes.set("/src/beta", "git@github.com:acme/beta.git");
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").target("acme/alpha").gate(&gate));

    let (view, ()) = within("the scan with a held discovered repo", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrived().await;
            read_started(&h, "acme/beta").await;
            gate.release();
        })
    })
    .await;

    let err = format!("{:#}", view.unwrap_err());
    assert!(err.contains("acme/alpha") && !err.contains("acme/beta"), "{err}");
}

#[tokio::test]
async fn an_epic_preview_reads_the_repos_its_tree_reaches_at_once() {
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    issue(&h, GADGETS, 40, &[], 5);
    h.github.set_parent(TOOLS, 20, (REPO, 10));
    h.github.set_parent(GADGETS, 40, (REPO, 10));
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").target(TOOLS).gate(&gate));
    h.github.fault(Rule::on("flowIssues.unlabelledOpen").target(GADGETS).gate(&gate));

    let (r, ()) = within("the preview with both sub-issue repos held", async {
        tokio::join!(launch_epic(&h, 10), async {
            gate.arrivals(2).await;
            gate.release();
        })
    })
    .await;

    assert!(r["epicRun"]["preview"]["start"].is_array(), "{r}");
    assert_eq!((repo_reads(&h, REPO), repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 1, 1));
}

#[tokio::test]
async fn an_epic_preview_joins_a_running_board_scan() {
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    issue(&h, GADGETS, 40, &[], 5);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let (board, r) = within("the preview that joined the board scan", async {
        tokio::join!(h.app.wf.flow_board(false), async {
            gate.arrived().await;
            let mut launch = Box::pin(launch_epic(&h, 10));
            tokio::select! {
                r = &mut launch => {
                    gate.release();
                    r
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {
                    gate.release();
                    launch.await
                }
            }
        })
    })
    .await;
    board.unwrap();
    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11"], "{r}");
    assert_eq!(repo_reads(&h, REPO), 1, "the preview read the board scan's widgets read");
}

#[tokio::test]
async fn an_epic_with_body_links_joins_a_running_board_scan() {
    let h = three_repos();
    epic(&h);
    h.github.add_repo("acme/other");
    issue(&h, "acme/other", 5, &[], 4);
    h.github.set_body(REPO, 10, "Part of acme/other#5\n");
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let (board, r) = within("the preview that joined the board scan", async {
        tokio::join!(h.app.wf.flow_board(false), async {
            gate.arrived().await;
            let mut launch = Box::pin(launch_epic(&h, 10));
            tokio::select! {
                r = &mut launch => {
                    gate.release();
                    r
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {
                    gate.release();
                    launch.await
                }
            }
        })
    })
    .await;
    board.unwrap();
    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11"], "{r}");
    let ticket_reads = h.github.operations().iter().filter(|op| *op == "flowTickets").count();
    assert_eq!(ticket_reads, 2, "the board scan and the epic head read tickets, the preview none");
}

#[tokio::test]
async fn an_epic_preview_reads_its_own_repos_when_the_board_scan_fails() {
    let h = three_repos();
    epic(&h);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    h.github.fault(Rule::on("flowIssues").call(1).fail(Failure::refused("GitHub is down")));
    let (board, r) = within("the preview after the failed board scan", async {
        tokio::join!(h.app.wf.flow_board(false), async {
            gate.arrived().await;
            let mut launch = Box::pin(launch_epic(&h, 10));
            tokio::select! {
                r = &mut launch => {
                    gate.release();
                    r
                }
                _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {
                    gate.release();
                    launch.await
                }
            }
        })
    })
    .await;
    assert!(board.is_err());
    assert_eq!(entry_labels(&r["epicRun"]["preview"]["start"]), ["widgets#11"], "{r}");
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
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    issue(&h, GADGETS, 40, &[], 5);
    h.github.set_blockers(REPO, 11, &[(TOOLS, 20)]);
    h.github.set_blockers(TOOLS, 20, &[(GADGETS, 40)]);
    h.github.set_blockers(GADGETS, 40, &[(REPO, 11)]);

    let r = launch_epic(&h, 10).await;

    let skipped = &r["epicRun"]["preview"]["skipped"];
    let first = (skipped[0]["label"].as_str(), skipped[0]["reason"].as_str());
    assert_eq!(first, (Some("widgets#11"), Some("cycle")), "{r}");
    assert_eq!((repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 1));
}

#[tokio::test]
async fn an_epic_preview_follows_a_blockers_parent_without_calling_it_a_cycle() {
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    issue(&h, GADGETS, 40, &[], 5);
    h.github.set_blockers(REPO, 11, &[(TOOLS, 20)]);
    h.github.set_parent(TOOLS, 20, (GADGETS, 40));
    h.github.set_blockers(GADGETS, 40, &[(REPO, 11)]);

    let r = launch_epic(&h, 10).await;

    let preview = &r["epicRun"]["preview"];
    assert_eq!(preview["skipped"], json!([]), "{r}");
    let eleven = preview["wait"].as_array().unwrap().iter().find(|e| e["label"] == "widgets#11").unwrap();
    assert_eq!((eleven["status"].as_str(), eleven["on"].clone()), (Some("waiting"), json!(["tools#20"])), "{r}");
    assert_eq!((repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 1));
}

#[tokio::test]
async fn an_epic_blocked_by_its_own_sub_issues_still_runs_them() {
    let h = flowing(2);
    epic(&h);
    h.github.set_blockers(REPO, 10, &[(REPO, 11), (REPO, 12)]);

    let r = launch_epic(&h, 10).await;

    let preview = &r["epicRun"]["preview"];
    assert_eq!(entry_labels(&preview["start"]), ["widgets#11"], "{r}");
    assert_eq!(preview["skipped"], json!([]), "{r}");
    let g = result(&h.exec("async () => (await wf.flow({ graph: true })).graph").await);
    let cycles: Vec<&Value> = g["warnings"].as_array().unwrap().iter().filter(|w| w["kind"] == "cycle").collect();
    assert!(cycles.is_empty(), "{cycles:?}");

    let started = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(started["run"]["members"].as_array().unwrap().len(), 2, "{started}");
    assert_eq!(titles(&h)[1..], ["widgets#11: Issue 11"]);
    finish(&h, 11).await;
    assert_eq!(titles(&h)[1..], ["widgets#11: Issue 11", "widgets#12: Issue 12"]);
}

#[tokio::test]
async fn an_epic_preview_climbs_a_blockers_parents_to_find_a_body_only_sub_issue() {
    for tasklist in [false, true] {
        let h = three_repos();
        epic(&h);
        issue(&h, TOOLS, 20, &[], 4);
        issue(&h, TOOLS, 21, &[], 5);
        issue(&h, GADGETS, 40, &[], 6);
        issue(&h, GADGETS, 41, &[], 7);
        h.github.set_blockers(REPO, 11, &[(TOOLS, 20)]);
        if tasklist {
            h.github.set_body(TOOLS, 21, "## Tasks\n- [ ] #20\n");
        } else {
            h.github.set_parent(TOOLS, 20, (TOOLS, 21));
        }
        h.github.set_parent(TOOLS, 21, (GADGETS, 40));
        h.github.set_body(GADGETS, 41, "## Flow\n- Parent: acme/tools#20\n");
        h.github.set_blockers(GADGETS, 41, &[(REPO, 11)]);

        let r = launch_epic(&h, 10).await;

        let skipped = &r["epicRun"]["preview"]["skipped"];
        let first = (skipped[0]["label"].as_str(), skipped[0]["reason"].as_str());
        assert_eq!(first, (Some("widgets#11"), Some("cycle")), "tasklist={tasklist}: {r}");
        assert_eq!((repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 1), "tasklist={tasklist}");
    }
}

#[tokio::test]
async fn an_epic_preview_follows_a_blockers_sub_issue_to_find_a_cycle() {
    let h = three_repos();
    epic(&h);
    issue(&h, TOOLS, 20, &[], 4);
    issue(&h, GADGETS, 40, &[], 5);
    h.github.set_blockers(REPO, 11, &[(TOOLS, 20)]);
    h.github.set_parent(GADGETS, 40, (TOOLS, 20));
    h.github.set_blockers(GADGETS, 40, &[(REPO, 11)]);

    let r = launch_epic(&h, 10).await;

    let skipped = &r["epicRun"]["preview"]["skipped"];
    let first = (skipped[0]["label"].as_str(), skipped[0]["reason"].as_str());
    assert_eq!(first, (Some("widgets#11"), Some("cycle")), "{r}");
    assert_eq!((repo_reads(&h, TOOLS), repo_reads(&h, GADGETS)), (1, 1));
}

#[tokio::test]
async fn a_sub_issue_blocked_by_its_own_epic_is_skipped_as_a_cycle() {
    let h = flowing(2);
    epic(&h);
    h.github.set_blockers(REPO, 11, &[(REPO, 10)]);

    let p = result(&h.exec("async () => wf.flow.preview({ epic: 'acme/widgets#10' })").await);

    let mut skipped: Vec<(&str, &str)> = p["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["label"].as_str().unwrap(), e["reason"].as_str().unwrap()))
        .collect();
    skipped.sort();
    assert_eq!(skipped, [("widgets#11", "cycle"), ("widgets#12", "cycle")], "{p}");
    assert!(entry_labels(&p["start"]).is_empty(), "{p}");
}

#[tokio::test]
async fn a_slow_scan_does_not_refresh_the_age_of_an_earlier_repository_read() {
    let h = flowing(2);
    epic(&h);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").target(TOOLS).gate(&gate));
    within("delayed second repo", async {
        tokio::join!(graph(&h), async {
            gate.arrived().await;
            h.clock.set("2026-11-17T12:02:00Z");
            gate.release();
        });
    })
    .await;
    h.clock.set("2026-11-17T12:02:30Z");
    launch_epic(&h, 10).await;
    assert_eq!(repo_reads(&h, REPO), 2);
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

#[tokio::test]
async fn a_member_whose_ticket_closes_on_an_open_issue_stalls_the_run_until_the_issue_closes() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "merged, issue left open"})).await;
    reconcile(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "active", "{runs}");
    let member = &runs[0]["members"][0];
    assert_eq!(member["status"], "stalled", "{runs}");
    assert_eq!(member["why"], "Its ticket closed while the issue is still open");
    assert_eq!(
        runs[0]["progress"],
        json!({"total": 1, "running": 0, "blocked": 0, "ready": 0, "waiting": 0, "skipped": 0, "stalled": 1, "done": 0})
    );
    assert_eq!(flow(&h).await["runs"][0]["members"][0]["status"], "stalled");
    assert_eq!(titles(&h).len(), 1, "a stalled member is not launched again");

    h.github.close_issue(REPO, 1);
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["members"][0]["status"], "done", "{runs}");
    assert_eq!(runs[0]["state"], "done", "{runs}");
}

#[tokio::test]
async fn a_member_whose_ticket_is_closed_from_the_board_does_not_stall() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.fake.update("launch:1", json!({"status": "idle"}));
    h.app.wf.close_ticket("launch:1", false).await.unwrap();
    reconcile(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["members"][0]["status"], "stalled", "{runs}");
    assert_eq!(runs[0]["progress"]["stalled"], 0, "{runs}");
}

#[tokio::test]
async fn a_replacement_ticket_closed_from_the_board_clears_an_older_handoffs_stall() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "merged, issue left open"})).await;
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["members"][0]["status"], "stalled", "{runs}");

    h.fake.put(inspan::fake::thread("mcp:t2", "idle", T0));
    h.wf("mcp:t2", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}))
        .await;
    h.app.wf.close_ticket("mcp:t2", false).await.unwrap();
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["members"][0]["status"], "stalled", "{runs}");
}

fn widgets_project(repos: &[&str], origin: &str) -> H {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"includeRepos": repos, "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    for repo in repos {
        h.github.add_repo(repo);
    }
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", &format!("git@github.com:{origin}.git"));
    h
}

fn legacy_handoff(id: &str) -> inspan::store::Link {
    let mut link = crate::wf::bare_link(id, BOARD, "widgets#1");
    link.closed = true;
    link.closed_at = Some(T0.into());
    link.closed_how = Some("handoff".into());
    link
}

fn run_by_id<'a>(runs: &'a Value, id: &str) -> &'a Value {
    runs.as_array().unwrap().iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("missing run {id} in {runs}"))
}

fn member_by_number(run: &Value, n: u64) -> &Value {
    run["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["number"] == n)
        .unwrap_or_else(|| panic!("missing member #{n} in {run}"))
}

#[tokio::test]
async fn a_closed_label_only_ticket_does_not_stall_another_repo_after_workspace_repointing_and_restart() {
    let fork = "fork/widgets";
    let mut h = widgets_project(&[fork, REPO], fork);
    issue(&h, fork, 1, &["track: fork-lane"], 2);
    issue(&h, fork, 2, &["track: fork-lane", "priority: high"], 1);
    issue(&h, REPO, 1, &["track: acme-lane"], 1);

    let fork_started = result(&h.exec("async () => wf.flow.start({ lane: 'fork-lane', slots: 1 })").await);
    let fork_id = fork_started["run"]["id"].as_str().unwrap().to_string();

    let mut th = inspan::fake::thread("mcp:t-fork", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-fork", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("mcp:t-fork", "send", json!({"kind": "handoff", "body": "handed off, issue left open"})).await;

    let saved = h.app.store.link_get("mcp:t-fork").unwrap().unwrap();
    assert_eq!(saved.identity.issue.as_deref(), Some("fork/widgets#1"));
    assert_eq!(saved.identity.issue_node.as_deref(), Some("I_fork/widgets#1"));

    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.reopen();
    reconcile(&h).await;

    let acme_started = result(&h.exec("async () => wf.flow.start({ lane: 'acme-lane' })").await);
    let acme_id = acme_started["run"]["id"].as_str().unwrap().to_string();
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let acme_run = run_by_id(&runs, &acme_id);
    assert_ne!(member_by_number(acme_run, 1)["status"], "stalled", "{acme_run}");
    assert_eq!(acme_run["progress"]["stalled"], 0, "{acme_run}");

    let fork_run = run_by_id(&runs, &fork_id);
    assert_eq!(fork_run["state"], "active", "{fork_run}");
    assert_eq!(member_by_number(fork_run, 1)["status"], "stalled", "{fork_run}");
    assert_eq!(fork_run["progress"]["stalled"], 1, "{fork_run}");

    h.github.close_issue(fork, 1);
    h.github.close_issue(fork, 2);
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let fork_after = run_by_id(&runs, &fork_id);
    assert_eq!(member_by_number(fork_after, 1)["status"], "done", "{fork_after}");
    assert_eq!(fork_after["state"], "done", "{fork_after}");
}

#[tokio::test]
async fn a_legacy_label_only_closed_link_without_placement_evidence_does_not_stall_a_run_member() {
    let fork = "fork/widgets";
    for include in [vec![fork, REPO], vec![REPO]] {
        let mut h = widgets_project(&include, REPO);
        if !include.contains(&fork) {
            h.github.add_repo(fork);
        }
        issue(&h, fork, 1, &[], 1);
        issue(&h, REPO, 1, &[LANE], 2);
        issue(&h, REPO, 2, &[LANE, "priority: high"], 1);

        let started = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await);
        let run_id = started["run"]["id"].as_str().unwrap().to_string();

        let mut legacy = legacy_handoff("mcp:legacy");
        legacy.project = Some("p-widgets".into());
        h.app.store.link_save(&legacy).unwrap();

        h.reopen();
        reconcile(&h).await;

        let runs = result(&h.exec("async () => wf.flow.runs()").await);
        let run = run_by_id(&runs, &run_id);
        assert_eq!(member_by_number(run, 1)["status"], "skipped", "{run}");
        assert_eq!(run["progress"]["stalled"], 0, "{run}");

        h.github.close_issue(REPO, 2);
        reconcile(&h).await;
        let runs = result(&h.exec("async () => wf.flow.runs()").await);
        let run_after = run_by_id(&runs, &run_id);
        assert_eq!(run_after["state"], "done", "legacy unplaced ticket must not keep the run stalled: {run_after}");
    }
}

#[tokio::test]
async fn a_legacy_label_only_closed_link_with_closing_time_placement_evidence_pins_to_its_own_repo() {
    let fork = "fork/widgets";
    let mut h = widgets_project(&[fork, REPO], fork);
    issue(&h, fork, 1, &["track: fork-lane"], 2);
    issue(&h, fork, 2, &["track: fork-lane", "priority: high"], 1);
    issue(&h, REPO, 1, &["track: acme-lane"], 1);

    let fork_started = result(&h.exec("async () => wf.flow.start({ lane: 'fork-lane', slots: 1 })").await);
    let fork_id = fork_started["run"]["id"].as_str().unwrap().to_string();

    let mut th = inspan::fake::thread("mcp:t-outage", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-outage", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("GitHub is down")));
    h.wf("mcp:t-outage", "send", json!({"kind": "handoff", "body": "handed off during outage"})).await;

    let saved = h.app.store.link_get("mcp:t-outage").unwrap().unwrap();
    assert_eq!(saved.identity.issue, None);
    assert_eq!(saved.closed_repo.as_deref(), Some("fork/widgets"));

    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.reopen();
    reconcile(&h).await;

    let acme_started = result(&h.exec("async () => wf.flow.start({ lane: 'acme-lane' })").await);
    let acme_id = acme_started["run"]["id"].as_str().unwrap().to_string();
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let acme_run = run_by_id(&runs, &acme_id);
    assert_ne!(member_by_number(acme_run, 1)["status"], "stalled", "{acme_run}");
    assert_eq!(acme_run["progress"]["stalled"], 0, "{acme_run}");

    let fork_run = run_by_id(&runs, &fork_id);
    assert_eq!(member_by_number(fork_run, 1)["status"], "stalled", "{fork_run}");
    assert_eq!(fork_run["progress"]["stalled"], 1, "{fork_run}");
}

#[tokio::test]
async fn a_closed_link_records_verified_issue_node_and_pins_stall_to_that_node() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 2);
    issue(&h, REPO, 2, &[LANE, "priority: high"], 1);
    let started = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await);
    let run_id = started["run"]["id"].as_str().unwrap().to_string();

    h.fake.put(inspan::fake::thread("mcp:t-id", "running", T0));
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("GitHub blinked during join")));
    h.wf(
        "mcp:t-id",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}),
    )
    .await;
    assert_eq!(h.app.store.link_get("mcp:t-id").unwrap().unwrap().identity.issue_node, None);

    h.wf("mcp:t-id", "send", json!({"kind": "closed", "body": "closing with open issue"})).await;
    let saved = h.app.store.link_get("mcp:t-id").unwrap().unwrap();
    assert_eq!(saved.identity.issue.as_deref(), Some("acme/widgets#1"));
    assert_eq!(saved.identity.issue_node.as_deref(), Some("I_acme/widgets#1"));

    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let run = run_by_id(&runs, &run_id);
    assert_eq!(member_by_number(run, 1)["status"], "stalled", "{run}");
    assert_eq!(run["progress"]["stalled"], 1, "{run}");

    let mut other = github_issue(1, "Different issue", &[LANE], "2026-10-02T09:00:00Z");
    other["id"] = json!("I_different_issue");
    h.github.set_issue(REPO, other);
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let run_after = run_by_id(&runs, &run_id);
    assert_ne!(member_by_number(run_after, 1)["status"], "stalled", "{run_after}");
}

#[tokio::test]
async fn a_legacy_label_only_closed_link_with_only_pr_does_not_stall_an_issue() {
    let mut h = widgets_project(&["fork/widgets", REPO], REPO);
    issue(&h, REPO, 1, &["track: acme-lane"], 2);
    issue(&h, REPO, 2, &["track: acme-lane", "priority: high"], 1);

    let acme_started = result(&h.exec("async () => wf.flow.start({ lane: 'acme-lane', slots: 1 })").await);
    let acme_id = acme_started["run"]["id"].as_str().unwrap().to_string();

    let mut legacy = legacy_handoff("mcp:legacy-pr");
    legacy.project = Some("p-widgets".into());
    legacy.pr = Some(serde_json::from_value(json!({"repo": REPO, "number": 9, "head": "abc1234"})).unwrap());
    h.app.store.link_save(&legacy).unwrap();

    h.reopen();
    reconcile(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let acme_run = run_by_id(&runs, &acme_id);
    assert_ne!(member_by_number(acme_run, 1)["status"], "stalled", "{acme_run}");
    assert_eq!(acme_run["progress"]["stalled"], 0, "{acme_run}");
}

#[tokio::test]
async fn a_gitlab_merge_request_does_not_record_a_github_issue_on_close() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    let mut th = inspan::fake::thread("mcp:t-gl", "running", T0);
    th["pullRequests"] = json!([{
        "number": 7,
        "url": "https://gitlab.example.com/acme/widgets/-/merge_requests/7",
        "state": "open",
        "repository": REPO,
    }]);
    h.fake.put(th);
    h.wf("mcp:t-gl", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("mcp:t-gl", "send", json!({"kind": "handoff", "body": "done on gitlab"})).await;

    let saved = h.app.store.link_get("mcp:t-gl").unwrap().unwrap();
    assert_eq!(saved.identity.issue, None, "GitLab MR must not verify as GitHub issue");
    assert_eq!(saved.closed_repo, None, "GitLab MR must not record as GitHub closed_repo");
}

#[tokio::test]
async fn closing_a_label_only_ticket_uses_fresh_project_discovery_over_stale_cache() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork, REPO], REPO);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, fork, 1, &[], 1);

    let mut first = inspan::fake::thread("mcp:t-first", "running", T0);
    first["projectId"] = json!("p-widgets");
    h.fake.put(first);
    h.wf("mcp:t-first", "join", json!({"parent": BOARD, "label": "widgets#9", "role": "ticket"})).await;
    h.app.wf.board_tick().await.unwrap();

    h.remotes.set("/src/widgets", "git@github.com:fork/widgets.git");
    let mut second = inspan::fake::thread("mcp:t-second", "running", T0);
    second["projectId"] = json!("p-widgets");
    h.fake.put(second);
    h.wf("mcp:t-second", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("mcp:t-second", "send", json!({"kind": "handoff", "body": "handed off on fork"})).await;

    let saved = h.app.store.link_get("mcp:t-second").unwrap().unwrap();
    assert_eq!(saved.identity.issue.as_deref(), Some("fork/widgets#1"));
    assert_eq!(saved.identity.issue_node.as_deref(), Some("I_fork/widgets#1"));

    let mut archived = inspan::fake::thread("mcp:t-archived", "idle", T0);
    archived["projectId"] = json!("p-widgets");
    h.fake.put(archived);
    h.wf("mcp:t-archived", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.fake.update("mcp:t-archived", json!({"archived": true}));
    h.app.wf.tick().await.unwrap();
    let saved_archived = h.app.store.link_get("mcp:t-archived").unwrap().unwrap();
    assert!(saved_archived.closed);
    assert_eq!(saved_archived.identity.issue.as_deref(), Some("fork/widgets#1"));
    assert_eq!(saved_archived.identity.issue_node.as_deref(), Some("I_fork/widgets#1"));
}

#[tokio::test]
async fn a_worker_added_after_close_does_not_override_recorded_closed_repo() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork, REPO], fork);
    issue(&h, fork, 1, &["track: fork-lane"], 2);
    issue(&h, fork, 2, &["track: fork-lane", "priority: high"], 1);
    issue(&h, REPO, 1, &["track: acme-lane"], 2);
    issue(&h, REPO, 2, &["track: acme-lane", "priority: high"], 1);

    let fork_id = result(&h.exec("async () => wf.flow.start({ lane: 'fork-lane', slots: 1 })").await)["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let acme_id = result(&h.exec("async () => wf.flow.start({ lane: 'acme-lane', slots: 1 })").await)["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let mut th = inspan::fake::thread("mcp:t-closed", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-closed", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("GitHub is down")));
    h.wf("mcp:t-closed", "send", json!({"kind": "handoff", "body": "handed off during outage"})).await;
    assert_eq!(h.app.store.link_get("mcp:t-closed").unwrap().unwrap().closed_repo.as_deref(), Some("fork/widgets"));

    h.fake.put(inspan::fake::thread("mcp:w-late", "running", T0));
    h.wf(
        "mcp:w-late",
        "join",
        json!({"parent": "mcp:t-closed", "label": "#1 PR 1/1", "role": "worker", "issue": "acme/widgets#1"}),
    )
    .await;

    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let acme_run = run_by_id(&runs, &acme_id);
    assert_ne!(member_by_number(acme_run, 1)["status"], "stalled", "{acme_run}");
    let fork_run = run_by_id(&runs, &fork_id);
    assert_eq!(member_by_number(fork_run, 1)["status"], "stalled", "{fork_run}");
}

#[tokio::test]
async fn a_same_second_worker_after_unplaced_close_does_not_place_or_stall_the_ticket() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 2);
    issue(&h, REPO, 2, &[LANE, "priority: high"], 1);
    let run_id = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await)["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    h.app.store.link_save(&legacy_handoff("mcp:t-legacy")).unwrap();

    h.fake.put(inspan::fake::thread("mcp:w-same-sec", "running", T0));
    h.wf(
        "mcp:w-same-sec",
        "join",
        json!({"parent": "mcp:t-legacy", "label": "#1 PR 1/1", "role": "worker", "issue": "acme/widgets#1"}),
    )
    .await;
    h.wf("mcp:w-same-sec", "send", json!({"kind": "handoff", "body": "done in same second"})).await;

    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let run = run_by_id(&runs, &run_id);
    assert_ne!(member_by_number(run, 1)["status"], "stalled", "{run}");
    assert_eq!(run["progress"]["stalled"], 0, "{run}");
}

#[tokio::test]
async fn a_fork_ticket_with_an_upstream_pr_leaves_conflicting_placement_unresolved() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork, REPO], fork);
    issue(&h, fork, 1, &[], 1);
    issue(&h, REPO, 1, &[], 1);

    let mut th = inspan::fake::thread("mcp:t-fork-pr", "running", T0);
    th["projectId"] = json!("p-widgets");
    th["pullRequests"] = json!([{
        "number": 7,
        "url": "https://github.com/acme/widgets/pull/7",
        "state": "open",
        "repository": REPO,
    }]);
    h.fake.put(th);
    h.wf("mcp:t-fork-pr", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("mcp:t-fork-pr", "send", json!({"kind": "handoff", "body": "opened upstream pr"})).await;

    let saved = h.app.store.link_get("mcp:t-fork-pr").unwrap().unwrap();
    assert_eq!(saved.identity.issue, None, "conflicting upstream PR must not pin fork ticket to acme/widgets#1");
    assert_eq!(saved.identity.issue_node, None);
    assert_eq!(saved.closed_repo, None, "conflicting workspace and PR placement must remain unresolved");

    let mut th2 = inspan::fake::thread("mcp:t-fork-followup", "running", T0);
    th2["projectId"] = json!("p-widgets");
    h.fake.put(th2);
    h.wf("mcp:t-fork-followup", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    let mut ln2 = h.app.store.link_get("mcp:t-fork-followup").unwrap().unwrap();
    ln2.pr = Some(inspan::store::LinkPr {
        repo: fork.into(),
        number: 8,
        head: "abc1234".into(),
        waiting: false,
        waiting_since: None,
        no_ci: false,
        followups: vec![(REPO.into(), 9)],
        primary_refused: false,
    });
    h.app.store.link_save(&ln2).unwrap();
    h.wf("mcp:t-fork-followup", "send", json!({"kind": "handoff", "body": "follow-up upstream pr"})).await;

    let saved2 = h.app.store.link_get("mcp:t-fork-followup").unwrap().unwrap();
    assert_eq!(saved2.identity.issue, None, "conflicting follow-up PR must leave placement unresolved");
    assert_eq!(saved2.closed_repo, None);
}

#[tokio::test]
async fn conflicting_worker_issues_leave_closing_placement_unresolved() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork, REPO], fork);
    issue(&h, fork, 1, &[], 1);
    issue(&h, REPO, 1, &[], 1);

    let mut th = inspan::fake::thread("mcp:t-conflict", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-conflict", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;

    h.fake.put(inspan::fake::thread("mcp:w-fork", "running", T0));
    h.wf(
        "mcp:w-fork",
        "join",
        json!({"parent": "mcp:t-conflict", "label": "#1 PR 1/2", "role": "worker", "issue": "fork/widgets#1"}),
    )
    .await;
    h.fake.put(inspan::fake::thread("mcp:w-acme", "running", T0));
    h.wf(
        "mcp:w-acme",
        "join",
        json!({"parent": "mcp:t-conflict", "label": "#1 PR 2/2", "role": "worker", "issue": "acme/widgets#1"}),
    )
    .await;

    let out = h.wf("mcp:t-conflict", "send", json!({"kind": "handoff", "body": "conflicting workers"})).await;
    let saved = h.app.store.link_get("mcp:t-conflict").unwrap().unwrap();
    assert_eq!(saved.identity.issue, None, "conflicting worker issues must not fall back to workspace");
    assert_eq!(saved.identity.issue_node, None);
    assert_eq!(saved.closed_repo, None);
    assert!(out.get("openIssue").is_none(), "{out}");
    assert!(!h.app.wf.cards().unwrap().iter().any(|c| c.open_issue.is_some()));
    assert!(!h.github.operations().iter().any(|op| op == "issueStatus" || op == "setIssueStatus"));
}

#[tokio::test]
async fn a_failed_thread_refresh_cannot_verify_a_workspace_only_close() {
    let h = widgets_project(&[REPO, "fork/widgets"], REPO);
    issue(&h, REPO, 1, &[], 1);
    let id = "mcp:offline";
    h.fake.put(inspan::fake::thread(id, "running", T0));
    h.fake.update(
        id,
        json!({"projectId":"p-widgets","pullRequests":[inspan::fake::pull_request("fork/widgets", 7, "open")]}),
    );
    h.wf(id, "join", json!({"parent":BOARD, "label":"widgets#1", "role":"ticket"})).await;
    h.fake.fault(Rule::on("t3_thread_read").target(id).call(1).fail(Failure::down("offline")));
    let out = h.wf(id, "send", json!({"kind":"handoff","body":"done"})).await;
    let link = h.app.store.link_get(id).unwrap().unwrap();
    assert!(link.closed);
    assert_eq!(link.identity.issue, None);
    assert_eq!(link.closed_repo, None);
    assert!(out.get("openIssue").is_none(), "{out}");
}

#[tokio::test]
async fn a_rejoined_ticket_does_not_inherit_an_issue_from_an_old_worker() {
    let h = widgets_project(&[REPO, "fork/widgets"], REPO);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, "fork/widgets", 1, &[], 1);
    let id = "mcp:reused";
    ticket(&h, id, "widgets#1").await;
    let worker = "mcp:old-worker";
    h.fake.put(inspan::fake::thread(worker, "running", T0));
    h.wf(worker, "join", json!({"parent":id,"role":"worker","label":"worker","issue":"fork/widgets#1"})).await;
    h.wf(worker, "send", json!({"kind":"handoff","body":"done"})).await;
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("offline")));
    h.wf(id, "send", json!({"kind":"closed","body":"first"})).await;
    assert_eq!(h.app.store.link_get(id).unwrap().unwrap().identity.issue, None);
    h.fake.update(id, json!({"projectId":"p-widgets"}));
    h.wf(id, "join", json!({"parent":BOARD,"role":"ticket","label":"widgets#1"})).await;
    let out = h.wf(id, "send", json!({"kind":"handoff","body":"second"})).await;
    assert_eq!(out["openIssue"]["issue"], "acme/widgets#1");
    assert_eq!(h.app.store.link_get(id).unwrap().unwrap().identity.issue.as_deref(), Some("acme/widgets#1"));
}

#[tokio::test]
async fn conflicting_parent_issues_are_not_filtered_by_the_short_label() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[], 1);
    let id = "mcp:parent-conflict";
    ticket(&h, id, "widgets#1").await;
    for n in [1, 2] {
        let worker = format!("mcp:worker-{n}");
        h.fake.put(inspan::fake::thread(&worker, "running", T0));
        h.wf(
            &worker,
            "join",
            json!({"parent":id,"role":"worker","label":worker,
            "issue":format!("acme/widgets#{}",n+2),"parentIssue":format!("acme/widgets#{n}")}),
        )
        .await;
    }
    let out = h.wf(id, "send", json!({"kind":"handoff","body":"done"})).await;
    assert_eq!(h.app.store.link_get(id).unwrap().unwrap().identity.issue, None);
    assert!(out.get("openIssue").is_none(), "{out}");
    assert!(!h.github.operations().iter().any(|op| op == "issueStatus"));
}

#[tokio::test]
async fn unarchiving_without_a_rejoin_keeps_the_ticket_open() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[], 1);
    let id = "mcp:unarchived";
    ticket(&h, id, "acme/widgets#1").await;
    h.app.store.outbox_push(id, "waiting for you", "m1", T0).unwrap();
    h.fake.archive(id);
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let (tick, ()) = within("unarchive during verification", async {
        tokio::join!(h.app.wf.tick(), async {
            gate.arrived().await;
            h.fake.update(id, json!({"archived":false,"status":"running"}));
            gate.release();
        })
    })
    .await;
    assert!(tick.unwrap().is_empty());
    assert!(!h.app.store.link_get(id).unwrap().unwrap().closed);
    assert_eq!(h.app.store.outbox_all().unwrap()[0].handle, "m1");
}

#[tokio::test]
async fn a_same_second_rejoin_invalidates_an_archived_read() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[], 1);
    let id = "mcp:rejoined";
    let join = json!({"parent": BOARD, "role": "ticket", "label": "widgets#1"});
    h.fake.put(inspan::fake::thread(id, "idle", T0));
    h.fake.update(id, json!({"projectId": "p-widgets"}));
    h.wf(id, "join", join.clone()).await;
    h.fake.archive(id);
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let (tick, ()) = within("rejoin during archive verification", async {
        tokio::join!(h.app.wf.tick(), async {
            gate.arrived().await;
            h.fake.update(id, json!({"archived": false, "status": "running"}));
            h.wf(id, "join", join).await;
            gate.release();
        })
    })
    .await;
    assert!(tick.unwrap().is_empty());
    assert!(!h.app.store.link_get(id).unwrap().unwrap().closed);
}

#[tokio::test]
async fn a_ticket_joining_during_an_archive_scan_gets_its_own_verification() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[], 1);
    ticket(&h, "mcp:first", "acme/widgets#1").await;
    h.fake.archive("mcp:first");
    let id = "mcp:late";
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let (tick, ()) = within("join during archive scan", async {
        tokio::join!(h.app.wf.tick(), async {
            gate.arrived().await;
            ticket(&h, id, "acme/widgets#2").await;
            h.fake.archive(id);
            gate.release();
        })
    })
    .await;
    tick.unwrap();
    h.app.wf.tick().await.unwrap();
    let ln = h.app.store.link_get(id).unwrap().unwrap();
    assert!(ln.closed);
    assert_eq!(ln.identity.issue_node.as_deref(), Some("I_acme/widgets#2"));
}

#[tokio::test]
async fn a_same_second_reclose_only_cards_the_new_issue() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[], 1);
    issue(&h, REPO, 2, &[], 1);
    let id = "mcp:twice";
    ticket(&h, id, "acme/widgets#1").await;
    let gate = Gate::new();
    h.github.fault(Rule::on("issueStatus").call(1).gate(&gate));
    let (first, second) = within("two closes during one clock tick", async {
        tokio::join!(h.wf(id, "send", json!({"kind":"handoff","body":"first"})), async {
            gate.arrived().await;
            h.wf(id, "join", json!({"parent":BOARD, "role":"ticket", "label":"widgets#2", "issue":"acme/widgets#2"}))
                .await;
            let out = h.wf(id, "send", json!({"kind":"handoff","body":"second"})).await;
            gate.release();
            out
        })
    })
    .await;
    assert!(first.get("openIssue").is_none(), "{first}");
    assert_eq!(second["openIssue"]["issue"], "acme/widgets#2");
    let cards = h.app.wf.cards().unwrap();
    let issues: Vec<_> = cards.iter().filter_map(|c| c.open_issue.as_ref().map(|o| o.issue.as_str())).collect();
    assert_eq!(issues, ["acme/widgets#2"]);
}

#[tokio::test]
async fn a_live_pr_read_during_verification_invalidates_workspace_placement() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[], 1);
    let id = "mcp:pr-read";
    h.fake.put(inspan::fake::thread(id, "running", T0));
    h.fake.update(id, json!({"projectId": "p-widgets"}));
    h.wf(id, "join", json!({"parent": BOARD, "label":"widgets#1", "role":"ticket"})).await;
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let (out, ()) = within("live PR read during close", async {
        tokio::join!(h.wf(id, "send", json!({"kind":"closed","body":"done"})), async {
            gate.arrived().await;
            h.fake.update(id, json!({"pullRequests":[inspan::fake::pull_request("fork/widgets", 7, "open")]}));
            h.app.wf.tick().await.unwrap();
            gate.release();
        })
    })
    .await;
    let ln = h.app.store.link_get(id).unwrap().unwrap();
    assert!(ln.closed);
    assert_eq!(ln.identity.issue, None);
    assert_eq!(ln.closed_repo, None);
    assert!(out.get("openIssue").is_none());
}

#[tokio::test]
async fn closing_a_ticket_returns_within_deadline_when_status_settlement_stalls() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork], fork);
    issue(&h, fork, 1, &[], 1);

    let mut th = inspan::fake::thread("mcp:t-settle-slow", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-settle-slow", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;

    let gate = Gate::new();
    h.github.fault(Rule::on("issueStatus").call(1).gate(&gate));
    let out = h
        .run(
            Some("mcp:t-settle-slow"),
            "async () => wf.send({ kind: 'handoff', body: 'done while settlement stalls' })",
            Some(600),
        )
        .await;
    assert!(!out.is_error, "handoff must return within execute deadline while settlement finishes: {out:?}");
    let saved = h.app.store.link_get("mcp:t-settle-slow").unwrap().unwrap();
    assert!(saved.closed);
    assert_eq!(saved.identity.issue.as_deref(), Some("fork/widgets#1"));
    assert_eq!(saved.identity.issue_node.as_deref(), Some("I_fork/widgets#1"));

    gate.release();
    for _ in 0..40 {
        if h.app.wf.cards().unwrap().iter().any(|c| c.open_issue.is_some()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(
        h.app.wf.cards().unwrap().iter().any(|c| c.open_issue.is_some()),
        "detached settlement should still complete and open the open-issue card"
    );
}

#[tokio::test]
async fn an_unpinned_board_close_at_another_slug_does_not_clear_a_moved_nodes_stall() {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "ask"},
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

    let mut issue_a = github_issue(1, "Issue A", &[LANE, FLOW], "2026-10-01T09:00:00Z");
    issue_a["id"] = json!("I_moved_A");
    h.github.set_issue(REPO, issue_a);
    issue(&h, REPO, 2, &[LANE, "priority: high"], 1);
    let mut issue_b = github_issue(1, "Issue B", &[LANE, FLOW], "2026-10-01T08:00:00Z");
    issue_b["id"] = json!("I_other_B");
    h.github.set_issue(TOOLS, issue_b);

    let run_id = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await)["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let launched_before = h.fake.launched().len();

    h.fake.put(inspan::fake::thread("mcp:t-a", "running", T0));
    h.wf(
        "mcp:t-a",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}),
    )
    .await;
    h.wf("mcp:t-a", "send", json!({"kind": "handoff", "body": "handed off A"})).await;
    reconcile(&h).await;

    h.fake.put(inspan::fake::thread("mcp:t-b", "idle", T0));
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("transient")));
    h.wf("mcp:t-b", "join", json!({"parent": BOARD, "label": "tools#1", "role": "ticket", "issue": "acme/tools#1"}))
        .await;
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("transient")));
    h.app.wf.close_ticket("mcp:t-b", false).await.unwrap();
    assert_eq!(h.app.store.link_get("mcp:t-b").unwrap().unwrap().identity.issue_node, None);

    let mut moved_a = github_issue(1, "Issue A", &[LANE, FLOW], "2026-10-01T09:00:00Z");
    moved_a["id"] = json!("I_moved_A");
    h.github.set_issue(TOOLS, moved_a);
    let mut issue_c = github_issue(1, "Issue C", &[LANE, FLOW], "2026-10-02T09:00:00Z");
    issue_c["id"] = json!("I_new_C");
    h.github.set_issue(REPO, issue_c);
    h.github.close_issue(REPO, 2);
    reconcile(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let run = run_by_id(&runs, &run_id);
    let moved_member = run["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["node"] == "I_moved_A")
        .unwrap_or_else(|| panic!("missing moved node I_moved_A in {run}"));
    assert_eq!(moved_member["repo"], TOOLS, "{run}");
    assert_eq!(moved_member["status"], "stalled", "{run}");
    assert_eq!(h.fake.launched().len(), launched_before, "unpinned close at destination slug must not clear stall");
}

#[tokio::test]
async fn a_node_pinned_close_does_not_skip_a_new_issue_at_its_old_slug() {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "off"},
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    let mut issue_a = github_issue(1, "Issue A", &[LANE, FLOW], "2026-10-01T09:00:00Z");
    issue_a["id"] = json!("I_moved_A");
    h.github.set_issue(REPO, issue_a);

    h.fake.put(inspan::fake::thread("mcp:t-a", "running", T0));
    h.wf(
        "mcp:t-a",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}),
    )
    .await;
    h.wf("mcp:t-a", "send", json!({"kind": "handoff", "body": "handed off A"})).await;
    assert_eq!(h.app.store.link_get("mcp:t-a").unwrap().unwrap().identity.issue_node.as_deref(), Some("I_moved_A"));

    let mut issue_b = github_issue(1, "Issue B", &[LANE, FLOW], "2026-10-02T09:00:00Z");
    issue_b["id"] = json!("I_new_B");
    h.github.set_issue(REPO, issue_b);

    reconcile(&h).await;
    let view = flow(&h).await;
    let queued: Vec<&str> = view["queue"].as_array().unwrap().iter().filter_map(|i| i["label"].as_str()).collect();
    let skipped: Vec<&str> = view["skipped"].as_array().unwrap().iter().filter_map(|i| i["label"].as_str()).collect();
    assert!(queued.contains(&"widgets#1"), "new issue B at old slug must stay queued: {view}");
    assert!(!skipped.contains(&"widgets#1"), "node-pinned close for A must not skip B: {view}");
}

#[tokio::test]
async fn a_conflicting_pr_added_during_close_verification_drops_inferred_identity() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork, REPO], fork);
    issue(&h, fork, 1, &[], 1);
    issue(&h, REPO, 1, &[], 1);

    let mut th = inspan::fake::thread("mcp:t-race", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-race", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;

    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    within("close race with conflicting PR", async {
        tokio::join!(
            h.wf("mcp:t-race", "send", json!({"kind": "handoff", "body": "handed off while pr lands"})),
            async {
                gate.arrived().await;
                let mut ln = h.app.store.link_get("mcp:t-race").unwrap().unwrap();
                ln.pr = Some(inspan::store::LinkPr {
                    repo: REPO.into(),
                    number: 9,
                    head: "abc1234".into(),
                    waiting: false,
                    waiting_since: None,
                    no_ci: false,
                    followups: Vec::new(),
                    primary_refused: false,
                });
                h.app.store.link_save(&ln).unwrap();
                gate.release();
            }
        )
    })
    .await;

    let saved = h.app.store.link_get("mcp:t-race").unwrap().unwrap();
    assert!(saved.closed);
    assert_eq!(saved.identity.issue, None, "inferred identity must not commit after evidence changed");
    assert_eq!(saved.closed_repo, None);
}

#[tokio::test]
async fn a_moved_pinned_close_does_not_suppress_an_unpinned_stall_at_its_old_slug() {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "ask"},
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

    let mut issue_a = github_issue(1, "Issue A", &[LANE, FLOW], "2026-10-01T08:00:00Z");
    issue_a["id"] = json!("I_moved_A");
    h.github.set_issue(REPO, issue_a);

    h.fake.put(inspan::fake::thread("mcp:t-a", "idle", T0));
    h.wf(
        "mcp:t-a",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}),
    )
    .await;
    let mut ln_a = h.app.store.link_get("mcp:t-a").unwrap().unwrap();
    ln_a.identity.issue_node = Some("I_moved_A".into());
    h.app.store.link_save(&ln_a).unwrap();

    let mut moved_a = github_issue(1, "Issue A", &[LANE, FLOW], "2026-10-01T08:00:00Z");
    moved_a["id"] = json!("I_moved_A");
    h.github.set_issue(TOOLS, moved_a);
    let mut issue_b = github_issue(1, "Issue B", &[LANE, FLOW], "2026-10-02T09:00:00Z");
    issue_b["id"] = json!("I_new_B");
    h.github.set_issue(REPO, issue_b);
    issue(&h, REPO, 2, &[LANE, "priority: high"], 1);

    let run_id = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await)["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let mut th_b = inspan::fake::thread("mcp:t-b", "running", T0);
    th_b["projectId"] = json!("p-widgets");
    h.fake.put(th_b);
    h.wf("mcp:t-b", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("GitHub down")));
    h.wf("mcp:t-b", "send", json!({"kind": "handoff", "body": "handed off B during outage"})).await;
    assert_eq!(h.app.store.link_get("mcp:t-b").unwrap().unwrap().closed_repo.as_deref(), Some(REPO));

    h.clock.advance_minutes(1);
    h.app.wf.close_ticket("mcp:t-a", false).await.unwrap();

    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let run = run_by_id(&runs, &run_id);
    let b_member = run["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["node"] == "I_new_B")
        .unwrap_or_else(|| panic!("missing I_new_B in {run}"));
    assert_eq!(b_member["status"], "stalled", "moved A's close must not suppress B's unpinned stall: {run}");
}

#[tokio::test]
async fn a_missing_qualified_issue_does_not_stall_a_later_issue_at_that_address() {
    let mut h = flowing(2);
    ticket(&h, "mcp:missing", "acme/widgets#1").await;
    h.wf("mcp:missing", "send", json!({"kind":"handoff","body":"missing"})).await;
    h.reopen();
    issue(&h, REPO, 1, &[LANE], 1);
    issue(&h, REPO, 2, &[LANE, "priority: high"], 1);
    result(&h.exec("async () => wf.flow.start({lane:'alpha',slots:1})").await);
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["progress"]["stalled"], 0, "{runs}");
    assert_eq!(member_by_number(&runs[0], 1)["status"], "ready", "{runs}");
}

#[tokio::test]
async fn a_later_board_close_wins_a_same_second_tie_in_reverse_join_order() {
    let mut h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    issue(&h, REPO, 2, &[LANE, "priority: high"], 1);
    result(&h.exec("async () => wf.flow.start({lane:'alpha',slots:1})").await);
    let older = "mcp:older";
    h.fake.put(inspan::fake::thread(older, "idle", T0));
    h.wf(older, "join", json!({"parent":BOARD,"label":"widgets#1","role":"ticket","issue":"acme/widgets#1"})).await;
    ticket(&h, "mcp:newer", "acme/widgets#1").await;
    h.wf("mcp:newer", "send", json!({"kind":"handoff","body":"done"})).await;
    h.app.wf.close_ticket(older, false).await.unwrap();
    let last = h.app.store.link_get(older).unwrap().unwrap();
    let first = h.app.store.link_get("mcp:newer").unwrap().unwrap();
    assert_eq!(last.closed_at, first.closed_at);
    assert_eq!(last.identity.issue_node, first.identity.issue_node);
    assert!(last.identity.issue_node.is_some());
    h.reopen();
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["progress"]["stalled"], 0, "{runs}");
}

#[tokio::test]
async fn a_later_board_close_at_the_same_address_clears_a_stall_when_node_lookup_fails() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "merged, issue left open"})).await;
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["progress"]["stalled"], 1, "{runs}");

    h.clock.advance_minutes(1);
    let id = "mcp:replacement";
    h.fake.put(inspan::fake::thread(id, "idle", T0));
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("offline")));
    h.wf(id, "join", json!({"parent":BOARD,"label":"widgets#1","role":"ticket","issue":"acme/widgets#1"})).await;
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("offline")));
    h.app.wf.close_ticket(id, false).await.unwrap();
    assert_eq!(h.app.store.link_get(id).unwrap().unwrap().identity.issue_node, None);
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["progress"]["stalled"], 0, "{runs}");
}

#[tokio::test]
async fn an_archived_replacement_ticket_verifies_its_node_and_clears_a_pinned_stall() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "merged, issue left open"})).await;
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["members"][0]["status"], "stalled", "{runs}");

    h.fake.put(inspan::fake::thread("mcp:t-arch", "idle", T0));
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("transient")));
    h.wf(
        "mcp:t-arch",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}),
    )
    .await;
    assert_eq!(h.app.store.link_get("mcp:t-arch").unwrap().unwrap().identity.issue_node, None);
    h.fake.update("mcp:t-arch", json!({"archived": true}));
    h.app.wf.tick().await.unwrap();
    assert_eq!(
        h.app.store.link_get("mcp:t-arch").unwrap().unwrap().identity.issue_node.as_deref(),
        Some("I_acme/widgets#1")
    );

    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_ne!(runs[0]["members"][0]["status"], "stalled", "{runs}");
}

#[tokio::test]
async fn rejoining_a_ticket_while_detached_settlement_runs_does_not_publish_open_issue_card() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork], fork);
    issue(&h, fork, 1, &[], 1);

    let mut th = inspan::fake::thread("mcp:t-rejoin", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-rejoin", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;

    let gate = Gate::new();
    h.github.fault(Rule::on("issueStatus").call(1).gate(&gate));
    let out = h
        .run(
            Some("mcp:t-rejoin"),
            "async () => wf.send({ kind: 'handoff', body: 'done while settlement stalls' })",
            Some(600),
        )
        .await;
    assert!(!out.is_error, "{out:?}");

    h.clock.advance_minutes(1);
    h.wf("mcp:t-rejoin", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    gate.release();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    assert!(
        !h.app.wf.cards().unwrap().iter().any(|c| c.open_issue.is_some()),
        "detached settlement must not publish a launch-again card after the ticket rejoined"
    );
}

#[tokio::test]
async fn closing_a_ticket_returns_within_deadline_when_flow_read_stalls() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork], fork);
    issue(&h, fork, 1, &[], 1);

    let mut th = inspan::fake::thread("mcp:t-flow-slow", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-flow-slow", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;

    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues.open").call(1).gate(&gate));
    let out = h
        .run(
            Some("mcp:t-flow-slow"),
            "async () => wf.send({ kind: 'handoff', body: 'done while flow read stalls' })",
            Some(600),
        )
        .await;
    gate.release();

    assert!(!out.is_error, "handoff must return within execute deadline while flow pass stalls: {out:?}");
    let saved = h.app.store.link_get("mcp:t-flow-slow").unwrap().unwrap();
    assert!(saved.closed);
    assert_eq!(saved.identity.issue.as_deref(), Some("fork/widgets#1"));
}

#[tokio::test]
async fn closing_a_ticket_bounds_github_verification_within_the_call_deadline() {
    let fork = "fork/widgets";
    let h = widgets_project(&[fork], fork);
    issue(&h, fork, 1, &[], 1);

    let mut th = inspan::fake::thread("mcp:t-slow", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:t-slow", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;

    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let out = h
        .run(
            Some("mcp:t-slow"),
            "async () => wf.send({ kind: 'handoff', body: 'handed off during gh stall' })",
            Some(600),
        )
        .await;
    gate.release();

    assert!(!out.is_error, "close should succeed within the remaining execute deadline: {out:?}");
    let saved = h.app.store.link_get("mcp:t-slow").unwrap().unwrap();
    assert!(saved.closed, "ticket must be persisted as closed even when GitHub stalls");
    assert_eq!(saved.identity.issue, None);
    assert_eq!(saved.closed_repo.as_deref(), Some("fork/widgets"));
}

#[tokio::test]
async fn a_later_close_on_a_reused_slug_for_another_node_preserves_the_moved_nodes_stall() {
    let cfg = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 4, "launch": "ask"},
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo(REPO);
    h.github.add_repo(TOOLS);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");

    let mut moved = github_issue(1, "Moved issue", &[LANE, FLOW], "2026-10-01T09:00:00Z");
    moved["id"] = json!("I_moved_A");
    h.github.set_issue(REPO, moved);
    issue(&h, REPO, 2, &[LANE, "priority: high"], 1);

    let run_id = result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await)["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let launched_before = h.fake.launched().len();

    h.fake.put(inspan::fake::thread("mcp:t-a", "running", T0));
    h.wf(
        "mcp:t-a",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}),
    )
    .await;
    h.wf("mcp:t-a", "send", json!({"kind": "handoff", "body": "handed off A"})).await;
    assert_eq!(h.app.store.link_get("mcp:t-a").unwrap().unwrap().identity.issue_node.as_deref(), Some("I_moved_A"));
    reconcile(&h).await;

    let mut moved_to_tools = github_issue(1, "Moved issue", &[LANE, FLOW], "2026-10-01T09:00:00Z");
    moved_to_tools["id"] = json!("I_moved_A");
    h.github.set_issue(TOOLS, moved_to_tools);
    let mut replacement = github_issue(1, "New issue B", &[LANE, FLOW], "2026-10-02T09:00:00Z");
    replacement["id"] = json!("I_new_B");
    h.github.set_issue(REPO, replacement);

    h.fake.put(inspan::fake::thread("mcp:t-b", "idle", T0));
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("transient")));
    h.wf(
        "mcp:t-b",
        "join",
        json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}),
    )
    .await;
    assert_eq!(h.app.store.link_get("mcp:t-b").unwrap().unwrap().identity.issue_node, None);
    h.app.wf.close_ticket("mcp:t-b", false).await.unwrap();

    h.github.close_issue(REPO, 2);
    reconcile(&h).await;
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    let run = run_by_id(&runs, &run_id);
    let moved_member = run["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["node"] == "I_moved_A")
        .unwrap_or_else(|| panic!("missing moved node I_moved_A in {run}"));
    assert_eq!(moved_member["repo"], TOOLS, "{run}");
    assert_eq!(moved_member["number"], 1, "{run}");
    assert_eq!(moved_member["status"], "stalled", "{run}");
    assert_eq!(h.fake.launched().len(), launched_before, "moved stalled member must not be relaunched");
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
async fn a_cancelled_run_lists_the_issues_its_failed_opt_out_still_holds() {
    let h = flowing(4);
    two_sub_epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.unreachable();
    let failed = h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await;
    assert!(!err_text(&failed).is_empty(), "{failed:?}");
    h.github.clear_faults();

    let f = flow(&h).await;
    let run = &f["runs"][0];
    assert_eq!(run["state"], "cancelled", "{f}");
    assert_eq!(run["held"], json!(["acme/widgets#11", "acme/widgets#12"]), "{run}");

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    let run = &flow(&h).await["runs"][0];
    assert!(run.get("held").is_none(), "a retried opt-out holds nothing: {run}");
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

async fn promptly<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(5), f)
        .await
        .unwrap_or_else(|_| panic!("{what} waited on a hung GitHub read"))
}

fn hang_node_reads(h: &H) -> Gate {
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNodes").call(1).gate(&gate));
    gate
}

#[tokio::test]
async fn a_hung_github_read_for_a_runs_start_notice_holds_up_no_join_or_pick() {
    let h = flowing(2);
    epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    let gate = hang_node_reads(&h);

    let (started, ()) = within("the run start", async {
        tokio::join!(h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })"), async {
            gate.arrived().await;
            promptly("a join", ticket(&h, "mcp:other", "other")).await;
            promptly("a pick", next(&h)).await;
            gate.release();
        })
    })
    .await;

    let started = result(&started);
    assert_eq!(started["watchers"], json!(["mcp:t10"]), "{started}");
    assert_eq!(told(&h, "mcp:t10").iter().filter(|m| m.contains("Flow run run-1 started")).count(), 1);
}

#[tokio::test]
async fn a_run_cancelled_while_its_start_notice_reads_github_never_says_it_started() {
    let h = flowing(2);
    epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNodes").call(1).gate(&gate));

    let (started, ()) = within("the run start", async {
        tokio::join!(h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })"), async {
            gate.arrived().await;
            let c = result(&promptly("a cancel", h.exec("async () => wf.flow.cancel({ run: 'run-1' })")).await);
            assert_eq!(c["run"]["state"], "cancelled", "{c}");
            gate.release();
        })
    })
    .await;

    let started = result(&started);
    assert!(started.get("watchers").is_none(), "{started}");
    let msgs = told(&h, "mcp:t10");
    assert!(!msgs.iter().any(|m| m.contains("Flow run run-1 started")), "{msgs:?}");
    assert_eq!(msgs.iter().filter(|m| m.contains("was cancelled")).count(), 1, "{msgs:?}");
}

#[tokio::test]
async fn a_hung_github_read_for_a_runs_finish_notice_holds_up_no_join_or_pick() {
    let h = flowing(4);
    two_sub_epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    relabel(&h, 12, &[FLOW, "blocked: external"]);
    let gate = hang_node_reads(&h);

    within("the finish", async {
        tokio::join!(finish(&h, 11), async {
            gate.arrived().await;
            promptly("a join", ticket(&h, "mcp:other", "other")).await;
            promptly("a pick", next(&h)).await;
            gate.release();
        })
    })
    .await;
    reconcile(&h).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done", "{runs}");
    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("Flow run run-1 finished")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
}

#[tokio::test]
async fn a_pick_whose_notice_read_outlasts_a_lane_runs_cancel_launches_nothing_it_released() {
    let h = flowing_with(4, "auto");
    two_sub_epic(&h);
    for n in 1..=2 {
        issue(&h, REPO, n, &[LANE], n as u32 + 20);
    }
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha', slots: 1 })").await);
    finish(&h, 11).await;
    assert_eq!(titles(&h), ["widgets#11: Issue 11", "widgets#1: Issue 1", "widgets#12: Issue 12"]);
    let gate = hang_node_reads(&h);

    within("the epic run's finish", async {
        tokio::join!(finish(&h, 12), async {
            gate.arrived().await;
            let c = result(&promptly("a cancel", h.exec("async () => wf.flow.cancel({ run: 'run-2' })")).await);
            assert_eq!(c["run"]["state"], "cancelled", "{c}");
            gate.release();
        })
    })
    .await;

    assert!(gh_labels(&h, REPO, 2).iter().all(|l| l != FLOW), "the cancel took widgets#2's label");
    assert!(!titles(&h).iter().any(|t| t.starts_with("widgets#2:")), "{:?}", titles(&h));
}

#[tokio::test]
async fn a_hung_github_read_for_a_nested_epics_notice_holds_up_no_join_or_pick() {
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
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    finish(&h, 12).await;
    let gate = hang_node_reads(&h);

    within("the last sub-issue's finish", async {
        tokio::join!(finish(&h, 13), async {
            gate.arrived().await;
            promptly("a join", ticket(&h, "mcp:other", "other")).await;
            promptly("a pick", next(&h)).await;
            gate.release();
        })
    })
    .await;
    reconcile(&h).await;

    let notes: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("nested epic widgets#11")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
}

#[tokio::test]
async fn a_hung_github_read_for_a_cancel_notice_holds_up_no_join_or_pick() {
    let h = flowing(2);
    epic(&h);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    let gate = hang_node_reads(&h);

    let (cancelled, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            promptly("a join", ticket(&h, "mcp:other", "other")).await;
            promptly("a pick", next(&h)).await;
            gate.release();
        })
    })
    .await;

    let cancelled = result(&cancelled);
    assert_eq!(cancelled["run"]["state"], "cancelled", "{cancelled}");
    assert_eq!(told(&h, "mcp:t10").iter().filter(|m| m.contains("was cancelled")).count(), 1);
}

#[tokio::test]
async fn an_epic_run_skips_members_caught_in_a_cycle_formed_after_it_started() {
    let h = flowing(4);
    two_sub_epic(&h);
    issue(&h, REPO, 13, &[], 4);
    h.github.set_parent(REPO, 13, (REPO, 10));
    h.github.set_blockers(REPO, 13, &[(REPO, 11)]);
    ticket(&h, "mcp:t10", "widgets#10").await;
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(titles(&h), ["widgets#11: Issue 11"]);
    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["progress"]["waiting"], 2, "{runs}");
    h.github.set_blockers(REPO, 12, &[(REPO, 11), (REPO, 13)]);
    h.github.set_blockers(REPO, 13, &[(REPO, 11), (REPO, 12)]);

    finish(&h, 11).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done", "widgets#12 and widgets#13 block each other: {runs}");
    for m in &runs[0]["members"].as_array().unwrap()[1..] {
        assert_eq!((m["status"].as_str(), m["reason"].as_str()), (Some("skipped"), Some("cycle")), "{runs}");
    }
    assert_eq!(titles(&h), ["widgets#11: Issue 11"]);
    let msgs: Vec<String> = told(&h, "mcp:t10").into_iter().filter(|m| m.contains("Flow run run-1 finished")).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(
        msgs[0].contains("Sub-issues acme/widgets#12, acme/widgets#13 were skipped and are still open"),
        "{msgs:?}"
    );
}

#[tokio::test]
async fn a_lane_run_skips_a_cycle_through_a_member_held_by_its_parents_ticket() {
    let h = flowing(4);
    for n in 1..=3 {
        issue(&h, REPO, n, &[LANE], n as u32);
    }
    issue(&h, REPO, 20, &[], 9);
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    h.github.set_blockers(REPO, 3, &[(REPO, 1)]);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);
    ticket(&h, "mcp:t20", "widgets#20").await;
    h.github.set_parent(REPO, 3, (REPO, 20));
    h.github.set_blockers(REPO, 2, &[(REPO, 1), (REPO, 3)]);
    h.github.set_blockers(REPO, 3, &[(REPO, 1), (REPO, 2)]);

    finish(&h, 1).await;

    let runs = result(&h.exec("async () => wf.flow.runs()").await);
    assert_eq!(runs[0]["state"], "done", "widgets#3 waits on its parent's ticket and on widgets#2: {runs}");
    for m in &runs[0]["members"].as_array().unwrap()[1..] {
        assert_eq!((m["status"].as_str(), m["reason"].as_str()), (Some("skipped"), Some("cycle")), "{runs}");
    }
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);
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
    assert_eq!(
        p,
        &json!({"total": 3, "running": 1, "blocked": 2, "ready": 0, "waiting": 0, "skipped": 0, "stalled": 0, "done": 0})
    );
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
    assert!(cold.app.wf.flow_board(false).await.is_err(), "no cached view to fall back on");

    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let fresh = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(fresh["stale"], false, "{fresh}");
    let synced = fresh["syncedAt"].clone();
    assert!(synced.is_string(), "{fresh}");
    assert_eq!(labels(&fresh["queue"]), ["widgets#1"]);
    assert!(fresh["initiatives"].is_array() && fresh["waitingByCause"]["slot"] == 1, "{fresh}");

    h.clock.advance_minutes(30);
    h.github.fault(Rule::on("flowIssues").fail(Failure::refused("GitHub is down")));
    ticket(&h, "mcp:t8", "widgets#8").await;
    ticket(&h, "mcp:t9", "widgets#9").await;
    let cached = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(cached["stale"], true, "{cached}");
    assert_eq!(cached["syncedAt"], synced);
    assert_eq!(labels(&cached["queue"]), ["widgets#1"]);
    assert_eq!(cached["capacity"], fresh["capacity"], "capacity stays as of syncedAt: {cached}");
    assert_eq!(cached["queue"][0]["wait"], fresh["queue"][0]["wait"], "{cached}");

    h.github.clear_faults();
    let again = h.app.wf.flow_board(false).await.unwrap();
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
    s.h.clock.advance_minutes(1);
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
    assert_eq!(labels(&h.app.wf.flow_board(false).await.unwrap()["queue"]), ["widgets#1", "widgets#2"]);
    h.app.wf.answer(&card, "skip").await.unwrap();
    down();
    assert!(h.app.wf.flow_board(false).await.is_err(), "a skip drops the view from before it");

    h.github.clear_faults();
    assert_eq!(labels(&h.app.wf.flow_board(false).await.unwrap()["queue"]), ["widgets#2"]);
    let peer = h.peer();
    let args = json!({"action": "add", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"});
    assert!(peer.wf.edit_flow_edge(serde_json::from_value(args).unwrap()).await.unwrap().ok);
    down();
    assert!(h.app.wf.flow_board(false).await.is_err(), "a write through another process drops the view from before it");

    h.github.clear_faults();
    assert_eq!(h.app.wf.flow_board(false).await.unwrap()["maxTickets"], 1);
    let flow = json!({"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"});
    std::fs::write(h.dir.path().join("inspan-config.json"), json!({"maxTicketsTotal": 8, "flow": flow}).to_string())
        .unwrap();
    h.app.wf.reload_config().await.unwrap();
    down();
    assert!(h.app.wf.flow_board(false).await.is_err(), "a flow config change drops the view from before it");

    h.github.clear_faults();
    assert_eq!(h.app.wf.flow_board(false).await.unwrap()["free"], 2);
    std::fs::write(
        h.dir.path().join("inspan-config.json"),
        json!({"maxTicketsTotal": 8, "maxActiveWork": 3, "flow": flow}).to_string(),
    )
    .unwrap();
    h.app.wf.reload_config().await.unwrap();
    down();
    assert!(h.app.wf.flow_board(false).await.is_err(), "a cap change drops the view from before it");
}

fn scans(h: &H) -> usize {
    h.github.operations().iter().filter(|op| *op == "flowIssues").count()
}

async fn one_scan(h: &H) -> usize {
    let before = scans(h);
    h.app.wf.flow(true).await.unwrap();
    let one = scans(h) - before;
    assert!(one > 0, "a flow scan reads the flow repos");
    one
}

#[tokio::test]
async fn concurrent_flow_reads_share_one_scan() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let one = one_scan(&h).await;

    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").gate(&gate));
    let before = scans(&h);
    let (views, ()) = within("the shared scan", async {
        tokio::join!(futures_util::future::join_all((0..5).map(|_| h.app.wf.flow(true))), async {
            gate.arrived().await;
            gate.release();
        })
    })
    .await;
    assert_eq!(scans(&h) - before, one, "five concurrent reads ran one scan");
    for v in views {
        assert_eq!(labels(&v.unwrap()["queue"]), ["widgets#1"]);
    }

    let before = scans(&h);
    for _ in 0..3 {
        h.app.wf.flow(true).await.unwrap();
    }
    assert_eq!(scans(&h) - before, 3 * one, "a read after a scan finished starts its own");
}

#[tokio::test]
async fn a_failed_shared_scan_fails_every_joined_read_and_the_next_read_scans_again() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").gate(&gate));
    h.github.fault(Rule::on("flowIssues").fail(Failure::refused("GitHub is down")));
    let before = scans(&h);
    let (views, ()) = within("the failed scan", async {
        tokio::join!(futures_util::future::join_all((0..3).map(|_| h.app.wf.flow(true))), async {
            gate.arrived().await;
            gate.release();
        })
    })
    .await;
    let joined = scans(&h) - before;
    for v in views {
        assert!(format!("{:#}", v.unwrap_err()).contains("GitHub is down"));
    }
    let before = scans(&h);
    assert!(h.app.wf.flow(true).await.is_err());
    assert_eq!(joined, scans(&h) - before, "the joined reads shared the one failed scan");

    h.github.clear_faults();
    assert_eq!(labels(&h.app.wf.flow(true).await.unwrap()["queue"]), ["widgets#1"]);
}

#[tokio::test]
async fn a_cancelled_shared_scan_hands_its_readers_to_a_new_one() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let one = one_scan(&h).await;
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let before = scans(&h);
    let leader = h.app.wf.flow(true);
    let follower = h.app.wf.flow(true);
    let (follower, ()) = within("the handed-over scan", async {
        let mut leader = Box::pin(leader);
        let mut follower = Box::pin(follower);
        tokio::select! {
            _ = &mut leader => panic!("the gated scan finished before its release"),
            _ = gate.arrived() => {}
        }
        tokio::select! {
            biased;
            _ = &mut follower => panic!("the follower finished while the scan was parked"),
            () = std::future::ready(()) => {}
        }
        drop(leader);
        tokio::join!(follower, async {})
    })
    .await;
    assert_eq!(labels(&follower.unwrap()["queue"]), ["widgets#1"]);
    assert!(scans(&h) - before >= one, "the follower ran a scan of its own");
    assert!(!gate.is_released(), "the follower did not wait on the cancelled scan");
}

#[tokio::test]
async fn a_dropped_refresh_leaves_the_running_scan_joinable() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    h.app.wf.flow_board(false).await.unwrap();
    h.clock.advance_minutes(1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").gate(&gate));
    let (passive, later) = within("the joined scan", async {
        let mut passive = Box::pin(h.app.wf.flow_board(false));
        let mut forced = Box::pin(h.app.wf.flow_board(true));
        let mut later = Box::pin(h.app.wf.flow_board(false));
        tokio::select! {
            _ = &mut passive => panic!("the passive scan finished before its release"),
            _ = gate.arrivals(1) => {}
        }
        tokio::select! {
            _ = &mut forced => panic!("the forced scan finished before its release"),
            _ = gate.arrivals(2) => {}
        }
        drop(forced);
        tokio::select! {
            _ = &mut later => panic!("the later read finished before the release"),
            _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {}
        }
        assert_eq!(gate.count(), 2, "the later read joined the passive scan instead of starting one");
        gate.release();
        tokio::join!(passive, later)
    })
    .await;
    assert_eq!(labels(&passive.unwrap()["queue"]), ["widgets#1"]);
    assert_eq!(labels(&later.unwrap()["queue"]), ["widgets#1"]);
}

#[tokio::test]
async fn a_worker_part_change_drops_the_cached_scan() {
    let h = flowing(4);
    issue(&h, REPO, 100, &[], 1);
    issue(&h, REPO, 101, &[FLOW], 2);
    issue(&h, REPO, 102, &[FLOW], 3);
    h.fake.put(inspan::fake::thread("mcp:t101", "running", T0));
    h.wf(
        "mcp:t101",
        "join",
        json!({"parent": BOARD, "label": "widgets#101", "role": "ticket", "issue": "acme/widgets#101",
               "parentIssue": "acme/widgets#100", "part": "1/2"}),
    )
    .await;
    let first = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(labels(&first["queue"]), ["widgets#102"], "{first}");

    let params = h.app.wf.config().link_params("ticket", "worker").unwrap();
    h.app
        .store
        .pending_put(&Pending {
            parent: "mcp:overseer".into(),
            label: "widgets#102".into(),
            role: "worker".into(),
            params,
            at: T0.into(),
            reported: false,
            thread: None,
            link: None,
            project: None,
            identity: inspan::store::Identity {
                issue: Some("acme/widgets#102".into()),
                parent_issue: Some("acme/widgets#100".into()),
                part: Some("2/2".into()),
                issue_node: None,
            },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: Default::default(),
            launch_id: None,
            profile: None,
        })
        .unwrap();
    let after = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(labels(&after["blocked"]), ["widgets#102"], "a new part link drops the cached scan: {after}");
}

#[tokio::test]
async fn a_ticket_opened_during_a_scan_scans_again() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let one = one_scan(&h).await;
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let before = scans(&h);
    let (view, ()) = within("the scan a ticket overtook", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrived().await;
            ticket(&h, "mcp:t1", "widgets#1").await;
            gate.release();
        })
    })
    .await;
    let view = view.unwrap();
    assert_eq!(labels(&view["running"]), ["widgets#1"], "{view}");
    assert!(labels(&view["queue"]).is_empty(), "{view}");
    assert_eq!(scans(&h) - before, 2 * one, "the read scanned again with the new ticket");
}

#[tokio::test]
async fn a_scan_retried_after_a_flow_write_keeps_the_stale_fallback() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let (fresh, ()) = within("the scan a ticket and a write overtook", async {
        tokio::join!(h.app.wf.flow_board(false), async {
            gate.arrived().await;
            ticket(&h, "mcp:t1", "widgets#1").await;
            let args = json!({"action": "add", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"});
            assert!(h.peer().wf.edit_flow_edge(serde_json::from_value(args).unwrap()).await.unwrap().ok);
            gate.release();
        })
    })
    .await;
    assert_eq!(labels(&fresh.unwrap()["running"]), ["widgets#1"]);
    h.github.fault(Rule::on("flowIssues").fail(Failure::refused("GitHub is down")));
    let stale = h.app.wf.flow_board(true).await.unwrap();
    assert_eq!(stale["stale"], true, "the retried scan's view is the fallback: {stale}");
}

#[tokio::test]
async fn a_reload_during_a_scan_keeps_that_scans_caps() {
    let h = flowing(2);
    for n in 1..=3u32 {
        issue(&h, REPO, n.into(), &[FLOW], n);
    }
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let (view, ()) = within("the scan a reload overtook", async {
        tokio::join!(h.app.wf.flow_board(false), async {
            gate.arrived().await;
            let flow = json!({"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "ask"});
            std::fs::write(
                h.dir.path().join("inspan-config.json"),
                json!({"maxTicketsTotal": 8, "maxActiveWork": 1, "flow": flow}).to_string(),
            )
            .unwrap();
            h.app.wf.reload_config().await.unwrap();
            gate.release();
        })
    })
    .await;
    let view = view.unwrap();
    assert_eq!(view["free"], 2, "{view}");
    let next = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(next["free"], 1, "{next}");
}

#[tokio::test]
async fn the_board_flow_serves_a_recent_scan_with_fresh_cards() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let one = one_scan(&h).await;

    let first = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(first["waitingByCause"]["personLaunchOffers"], 0, "{first}");
    issue(&h, REPO, 2, &[FLOW], 2);
    let card = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();

    let before = scans(&h);
    let cached = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(scans(&h), before, "a read inside the TTL serves the last scan");
    assert_eq!(cached["syncedAt"], first["syncedAt"]);
    assert_eq!(labels(&cached["queue"]), ["widgets#1"], "an edit made on GitHub waits for the TTL");
    assert_eq!(cached["waitingByCause"]["personLaunchOffers"], 1, "cards are read fresh: {cached}");
    assert!(h.app.wf.snapshot().unwrap()["cards"].as_array().unwrap().iter().any(|c| c["id"] == card.as_str()));

    h.clock.advance_minutes(1);
    let before = scans(&h);
    let expired = h.app.wf.flow_board(false).await.unwrap();
    assert_eq!(scans(&h) - before, one, "a read past the TTL scans again");
    assert_eq!(labels(&expired["queue"]), ["widgets#1", "widgets#2"]);
}

#[tokio::test]
async fn refresh_one_on_the_board_flow_skips_the_cache() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let one = one_scan(&h).await;
    let s = &crate::board::start(h).await;
    let get = move |path: &'static str| async move {
        let r = s.http.get(format!("{}{path}", s.base)).send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };

    let (st, _) = get("/api/flow").await;
    assert_eq!(st, 200);
    issue(&s.h, REPO, 2, &[FLOW], 2);
    let before = scans(&s.h);
    let (_, cached) = get("/api/flow").await;
    assert_eq!((scans(&s.h) - before, labels(&cached["queue"])), (0, vec!["widgets#1".to_string()]));

    let before = scans(&s.h);
    let (st, fresh) = get("/api/flow?refresh=1").await;
    assert_eq!(st, 200, "{fresh}");
    assert_eq!(scans(&s.h) - before, one, "refresh=1 runs a new scan");
    assert_eq!(labels(&fresh["queue"]), ["widgets#1", "widgets#2"]);

    let before = scans(&s.h);
    let (_, after) = get("/api/flow").await;
    assert_eq!((scans(&s.h) - before, labels(&after["queue"]).len()), (0, 2), "the refreshed scan is cached");

    for bad in [
        "/api/flow?refresh=yes",
        "/api/flow?refresh=0",
        "/api/flow?refresh=1&refresh=1",
        "/api/flow?x=1",
        "/api/flow?refresh=1&&",
        "/api/flow?&&",
    ] {
        let (st, body) = get(bad).await;
        assert_eq!(st, 400, "{bad}: {body}");
    }
}

#[tokio::test]
async fn concurrent_board_flow_gets_run_one_scan() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW], 1);
    let one = one_scan(&h).await;
    h.clock.advance_minutes(1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").gate(&gate));
    let s = crate::board::start(h).await;
    let before = scans(&s.h);
    let get = || async {
        let r = s.http.get(format!("{}/api/flow", s.base)).send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };
    let (views, ()) = within("the shared board scan", async {
        tokio::join!(futures_util::future::join_all((0..5).map(|_| get())), async {
            gate.arrived().await;
            gate.release();
        })
    })
    .await;
    assert_eq!(scans(&s.h) - before, one, "five concurrent board reads ran one scan");
    for (st, v) in views {
        assert_eq!((st, labels(&v["queue"])), (200, vec!["widgets#1".to_string()]));
    }
}

#[tokio::test]
async fn every_flow_mutation_drops_the_cached_scan() {
    let h = flowing(4);
    for n in 1..=3 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    h.github.set_body(REPO, 3, "## Flow\n- Blocked by: #1\n");
    let s = crate::board::start(h).await;
    let post = |path: &'static str, body: Value| {
        let http = s.http.clone();
        let url = format!("{}{path}", s.base);
        let (origin, csrf) = (s.base.clone(), s.csrf());
        async move {
            let r =
                http.post(url).header("Origin", origin).header("X-Inspan-CSRF", csrf).json(&body).send().await.unwrap();
            assert_eq!(r.status(), 200, "{path}");
            r.json::<Value>().await.unwrap()
        }
    };
    let queue = || async { labels(&s.get("/api/flow").await["queue"]) };
    assert_eq!(queue().await, ["widgets#1", "widgets#2"]);

    let mutations: Vec<(&str, Value)> = vec![
        ("/api/flow/edge", json!({"action": "dismiss", "from": "acme/widgets#3", "to": "#1", "kind": "blockedBy"})),
        ("/api/flow/edge", json!({"action": "add", "from": "acme/widgets#2", "to": "#1", "kind": "blockedBy"})),
        ("/api/flow/issue", json!({"issue": "acme/widgets#1", "priority": "high"})),
        ("/api/flow/opt-in", json!({"issue": "acme/widgets#1", "on": false})),
        ("/api/flow/sync-links", json!({})),
    ];
    for (i, (path, body)) in mutations.into_iter().enumerate() {
        let n = 10 + i as u64;
        issue(&s.h, REPO, n, &[FLOW], 10 + i as u32);
        let label = format!("widgets#{n}");
        assert!(!queue().await.contains(&label), "{path}: the GitHub edit waits for the TTL");
        post(path, body).await;
        assert!(queue().await.contains(&label), "{path}: the write dropped the cached scan");
    }

    issue(&s.h, REPO, 19, &[FLOW], 19);
    assert!(!queue().await.contains(&"widgets#19".to_string()));
    let args = json!({"action": "restore", "from": "acme/widgets#3", "to": "#1", "kind": "blockedBy"});
    assert!(s.h.peer().wf.edit_flow_edge(serde_json::from_value(args).unwrap()).await.unwrap().ok);
    assert!(queue().await.contains(&"widgets#19".to_string()), "a write through another process drops the cached scan");

    issue(&s.h, REPO, 20, &[FLOW], 20);
    assert!(!queue().await.contains(&"widgets#20".to_string()));
    let started = result(&s.h.exec("async () => wf.flow.start({ lane: 'acme/widgets: Independent', slots: 1 })").await);
    let run = started["run"]["id"].as_str().unwrap().to_string();
    assert!(queue().await.contains(&"widgets#20".to_string()), "a run start drops the cached scan: {started}");

    issue(&s.h, REPO, 21, &[FLOW], 21);
    assert!(!queue().await.contains(&"widgets#21".to_string()));
    result(&s.h.exec(&format!("async () => wf.flow.pause({{ run: '{run}' }})")).await);
    assert!(queue().await.contains(&"widgets#21".to_string()), "a run pause drops the cached scan");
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

fn uncounted(f: &Value) -> Vec<(String, Option<String>)> {
    let why = |t: &Value| t["uncounted"].as_str().map(String::from);
    let label = |t: &Value| t["label"].as_str().unwrap().to_string();
    f["running"].as_array().unwrap().iter().map(|t| (label(t), why(t))).collect()
}

fn counts(label: &str) -> (String, Option<String>) {
    (label.into(), None)
}

fn left_out(label: &str, why: &str) -> (String, Option<String>) {
    (label.into(), Some(why.into()))
}

async fn assert_flow_used(h: &H, used: u64, why: &str) -> Value {
    let f = flow(h).await;
    for f in [&f, &graph(h).await, &h.app.wf.flow(false).await.unwrap()] {
        assert_eq!(f["active"], used, "{why}: {f}");
        assert_eq!(f["capacity"]["flow"]["used"], used, "{why}: {f}");
    }
    f
}

fn merged_pr(h: &H, number: u64) {
    let mut pr = inspan::fake::github_pr("abc", "UNKNOWN", false);
    pr["state"] = json!("MERGED");
    h.github.set_pr(REPO, number, pr);
}

#[tokio::test]
async fn an_epics_watcher_takes_no_flow_slot_until_its_run_ends() {
    let h = flowing(4);
    epic(&h);
    relabel(&h, 10, &[FLOW]);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    join_launched(&h, 10).await;
    let f = assert_flow_used(&h, 0, "a ticket waiting on its run card watches").await;
    assert_eq!(uncounted(&f), [left_out("widgets#10", "watchesRun")]);
    assert_eq!(f["free"], 4, "{f}");

    let card = run_cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&card, "start run").await.unwrap();

    let f = assert_flow_used(&h, 1, "only the run's member holds a slot").await;
    assert_eq!(uncounted(&f), [left_out("widgets#10", "watchesRun"), counts("widgets#11")]);

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    let f = assert_flow_used(&h, 2, "the epic's ticket counts again").await;
    assert_eq!(uncounted(&f)[0], counts("widgets#10"));
}

#[tokio::test]
async fn a_label_that_names_a_pull_request_takes_no_flow_slot() {
    for opt_in in [json!({"label": FLOW}), Value::Null] {
        let mut cfg = json!({"flow": {"repos": [REPO], "maxTickets": 1, "launch": "auto"}});
        if !opt_in.is_null() {
            cfg["flow"]["optIn"] = opt_in;
        }
        let h = H::build(Vec::new(), Config::from_value(cfg).unwrap());
        h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
        h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
        issue(&h, REPO, 1, &[FLOW], 1);
        merged_pr(&h, 81);
        ticket(&h, "mcp:t81", "widgets#81").await;

        let f = assert_flow_used(&h, 0, "#81 is no issue").await;

        assert_eq!(uncounted(&f), [left_out("widgets#81", "pullRequest")]);
        let pick = next(&h).await;
        assert_eq!(pick["picked"][0]["label"], "widgets#1", "{pick}");
    }
}

#[tokio::test]
async fn an_issue_outside_the_opt_in_filter_takes_no_flow_slot() {
    let cfg = json!({"flow": {"repos": [REPO], "optIn": {"label": FLOW, "milestone": "v1.0"}, "maxTickets": 4}});
    let h = H::build(Vec::new(), Config::from_value(cfg).unwrap());
    for (n, labels, milestone) in
        [(1, &[FLOW][..], "V1.0"), (2, &[], "v1.0"), (3, &[FLOW], "v2.0"), (4, &["Flow"], "v1.0")]
    {
        issue(&h, REPO, n, labels, n as u32);
        h.github.set_milestone(REPO, n, milestone, None);
        ticket(&h, &format!("mcp:t{n}"), &format!("widgets#{n}")).await;
    }

    let f = assert_flow_used(&h, 2, "two issues match both filters").await;

    assert_eq!(
        uncounted(&f),
        [
            counts("widgets#1"),
            left_out("widgets#2", "notInFlow"),
            left_out("widgets#3", "notInFlow"),
            counts("widgets#4")
        ]
    );
}

#[tokio::test]
async fn with_no_opt_in_every_covered_issue_takes_a_flow_slot() {
    let cfg = json!({"flow": {"repos": [REPO], "maxTickets": 2}});
    let h = H::build(Vec::new(), Config::from_value(cfg).unwrap());
    issue(&h, REPO, 1, &[], 1);
    ticket(&h, "mcp:t1", "widgets#1").await;

    let f = assert_flow_used(&h, 1, "no filter leaves the issue out").await;

    assert_eq!(uncounted(&f), [counts("widgets#1")]);
}

#[tokio::test]
async fn a_run_member_outside_the_filter_takes_a_flow_slot_while_the_run_is_open() {
    let h = flowing(4);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    join_launched(&h, 11).await;
    relabel(&h, 11, &[]);

    let f = assert_flow_used(&h, 1, "an active run's member is in the flow").await;
    assert_eq!(uncounted(&f), [counts("widgets#11")]);
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    assert_flow_used(&h, 1, "so is a paused run's").await;
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    let f = assert_flow_used(&h, 0, "a cancelled run's is not").await;
    assert_eq!(uncounted(&f), [left_out("widgets#11", "notInFlow")]);
}

#[tokio::test]
async fn an_issue_github_cannot_read_keeps_its_flow_slot() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[], 1);
    ticket(&h, "mcp:t1", "widgets#1").await;
    ticket(&h, "mcp:t2", "widgets#2").await;
    h.fake.put(inspan::fake::thread("mcp:t3", "running", T0));
    h.wf("mcp:t3", "join", json!({"parent": BOARD, "label": "widgets#3", "role": "ticket", "issue": "acme/widgets#3"}))
        .await;
    merged_pr(&h, 3);

    let f = assert_flow_used(&h, 2, "GitHub answers for neither issue").await;

    assert_eq!(uncounted(&f), [left_out("widgets#1", "notInFlow"), counts("widgets#2"), counts("widgets#3")]);
}

#[tokio::test]
async fn a_ticket_whose_issue_moved_away_keeps_its_flow_slot() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW], 1);
    h.fake.put(inspan::fake::thread("mcp:t1", "running", T0));
    h.wf("mcp:t1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}))
        .await;
    assert_flow_used(&h, 1, "its issue is in the flow").await;
    assert!(h.app.store.link_get("mcp:t1").unwrap().unwrap().identity.issue_node.is_some());

    relabel(&h, 1, &[]);
    h.github.update_issue(REPO, 1, json!({"id": "I_recreated"}));

    let f = assert_flow_used(&h, 1, "the unlabelled #1 is another issue").await;
    assert_eq!(uncounted(&f), [counts("widgets#1")]);
}

#[tokio::test]
async fn a_jira_ticket_takes_no_flow_slot_when_its_projects_repo_is_unreadable() {
    let cfg = Config::from_value(json!({"flow": {"maxTickets": 1, "launch": "auto"}})).unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
    issue(&h, TOOLS, 2, &[], 1);
    let mut th = inspan::fake::thread("mcp:j1", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    let join = |issue: &str| json!({"parent": BOARD, "label": "PROJ-1", "role": "ticket", "issue": issue});
    h.wf("mcp:j1", "join", join("https://jira.acme.example/browse/PROJ-1")).await;

    assert_flow_used(&h, 0, "PROJ-1 is no GitHub issue").await;
}

#[tokio::test]
async fn a_paused_flow_ticket_says_why_it_takes_no_slot() {
    let h = flowing(4);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[], 2);
    ticket(&h, "mcp:t1", "widgets#1").await;
    ticket(&h, "mcp:t2", "widgets#2").await;
    h.wf("mcp:t1", "pause", json!({})).await;
    h.wf("mcp:t2", "pause", json!({})).await;

    let f = assert_flow_used(&h, 0, "both are paused").await;

    let why = [left_out("widgets#1", "paused"), left_out("widgets#2", "notInFlow")];
    assert_eq!(uncounted(&f), why, "resuming #2 would still take no slot");
}

async fn one_slot_beside_uncounted_tickets(launch: &str) -> H {
    let h = flowing_with(1, launch);
    epic(&h);
    relabel(&h, 10, &[FLOW]);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    join_launched(&h, 10).await;
    merged_pr(&h, 81);
    ticket(&h, "mcp:t81", "widgets#81").await;
    issue(&h, REPO, 13, &[], 4);
    ticket(&h, "mcp:t13", "widgets#13").await;
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    h
}

#[tokio::test]
async fn picks_card_answers_waits_and_wf_flow_share_one_flow_count() {
    let h = one_slot_beside_uncounted_tickets("ask").await;
    let f = assert_flow_used(&h, 0, "none of the three takes the slot").await;
    assert_eq!(f["free"], 1, "{f}");

    let pick = next(&h).await;
    assert_eq!((&pick["free"], &pick["picked"][0]["label"]), (&json!(1), &json!("widgets#1")), "{pick}");
    let id = pick["picked"][0]["card"].as_str().unwrap().to_string();
    let answered = h.app.wf.answer(&id, "launch").await.unwrap();
    assert_eq!(answered["launched"]["ok"], true, "{answered}");

    let f = assert_flow_used(&h, 1, "the launched issue fills it").await;
    assert_eq!(f["queue"][0]["wait"]["kind"], "flowFull", "{f}");
    assert!(f["queue"][0]["wait"]["next"].as_str().unwrap().contains("1 of 1 flow slots are in use"), "{f}");
    let full = next(&h).await;
    assert_eq!((&full["free"], &full["picked"]), (&json!(0), &json!([])), "{full}");
}

#[tokio::test]
async fn an_auto_pick_fills_the_slot_uncounted_tickets_leave_free() {
    let h = one_slot_beside_uncounted_tickets("auto").await;

    let pick = next(&h).await;

    assert_eq!(pick["picked"][0]["launched"]["ok"], true, "{pick}");
    assert_eq!(next(&h).await["picked"], json!([]));
    assert_flow_used(&h, 1, "one pick filled the one slot").await;
}

#[tokio::test]
async fn a_launch_by_hand_outside_the_flow_leaves_the_slot_free_from_its_claim_on() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[FLOW], 1);
    issue(&h, REPO, 13, &[], 2);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (launched, ()) = within("the launch by hand", async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#13' })"), async {
            gate.arrived().await;
            assert_flow_used(&h, 0, "the claimed launch is outside the flow").await;
            assert_eq!(next(&h).await["picked"][0]["label"], "widgets#1");
            gate.release();
        })
    })
    .await;

    assert_eq!(result(&launched)["ok"], true);
    assert_flow_used(&h, 0, "so is the launched ticket").await;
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
async fn an_old_slug_watcher_hears_the_cancel_when_a_join_checks_its_redirect_meanwhile() {
    let h = renamed_run_with_old_slug_watcher().await;
    let gate = Gate::new();
    h.github.fault(Rule::on("repoCanonical").call(1).gate_after_effect(&gate));

    let (cancelled, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            h.fake.put(inspan::fake::thread("mcp:r11", "running", T0));
            let joined =
                json!({"parent": BOARD, "label": "acme/widgets#11", "role": "ticket", "issue": "acme/widgets#11"});
            promptly("a join", h.wf("mcp:r11", "join", joined)).await;
            gate.release();
        })
    })
    .await;

    assert_eq!(result(&cancelled)["run"]["state"], "cancelled");
    let heard = told(&h, "mcp:w10");
    assert_eq!(heard.iter().filter(|m| m.contains("was cancelled")).count(), 1, "{heard:?}");
}

#[tokio::test]
async fn an_overtaken_redirect_answer_a_join_agreed_with_needs_no_second_check() {
    let h = renamed_run_with_old_slug_watcher().await;
    let gate = Gate::new();
    h.github.fault(Rule::on("repoCanonical").call(1).gate_after_effect(&gate));

    let (cancelled, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            h.fake.put(inspan::fake::thread("mcp:r11", "running", T0));
            let joined =
                json!({"parent": BOARD, "label": "acme/widgets#11", "role": "ticket", "issue": "acme/widgets#11"});
            promptly("a join", h.wf("mcp:r11", "join", joined)).await;
            h.github
                .fault(Rule::on("repoCanonical").nth(inspan::fake::Nth::From(1)).fail(Failure::down("GitHub is down")));
            gate.release();
        })
    })
    .await;

    assert_eq!(result(&cancelled)["run"]["state"], "cancelled");
    let heard = told(&h, "mcp:w10");
    assert_eq!(heard.iter().filter(|m| m.contains("was cancelled")).count(), 1, "{heard:?}");
}

#[tokio::test]
async fn a_late_redirect_answer_never_overwrites_a_slug_confirmed_meanwhile() {
    let h = renamed_run_with_old_slug_watcher().await;
    let gate = Gate::new();
    h.github.fault(Rule::on("repoCanonical").call(1).gate_after_effect(&gate));

    let (cancelled, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            h.github.add_repo(REPO);
            h.github.unalias_repo(REPO);
            h.github.set_issue(REPO, github_issue(10, "Recreated 10", &[], "2026-10-01T09:00:00Z"));
            h.fake.put(inspan::fake::thread("mcp:r10", "running", T0));
            let joined =
                json!({"parent": BOARD, "label": "acme/widgets#10", "role": "ticket", "issue": "acme/widgets#10"});
            promptly("a join", h.wf("mcp:r10", "join", joined)).await;
            gate.release();
        })
    })
    .await;

    assert_eq!(result(&cancelled)["run"]["state"], "cancelled");
    assert!(!told(&h, "mcp:r10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:r10"));
}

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
        "flow": {"optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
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
    for slug in slugs {
        let before = repo_reads(&h, slug);
        h.remotes.set("/src/widgets", &format!("git@github.com:{slug}.git"));
        graph(&h).await;
        assert_eq!(repo_reads(&h, slug), before + 1);
    }
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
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
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is unreachable")));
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

fn rename_seen_then_old_slug_recreated(h: &H) {
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.alias_repo(REPO, GIZMOS);
}

fn recreate_old_slug(h: &H) {
    h.github.unalias_repo(REPO);
    for n in 10..=12 {
        issue(h, REPO, n, &[], n as u32);
    }
}

async fn moved_run_cached_on_a_recreated_slug() -> H {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_seen_then_old_slug_recreated(&h);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    recreate_old_slug(&h);
    h
}

#[tokio::test]
async fn a_cached_redirect_to_a_moved_run_is_rechecked_before_its_cancel_notice_and_a_launch_brief() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_seen_then_old_slug_recreated(&h);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    result(&h.exec("async () => wf.flow.resume({ run: 'run-1' })").await);
    h.wf(
        "mcp:g10",
        "join",
        json!({"parent": BOARD, "label": "gizmos#10", "role": "ticket", "issue": "acme/gizmos#10"}),
    )
    .await;
    recreate_old_slug(&h);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    assert!(r["epicRun"]["run"].is_null(), "a launch on the recreated slug is not briefed as the run's watcher: {r}");
    let u10 = join_launched(&h, 10).await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(tree_row(&h, "mcp:g10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:g10"));
    assert_ne!(tree_row(&h, &u10)["isEpicWatcher"], true, "{}", tree_row(&h, &u10));

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(
        told(&h, "mcp:g10").iter().any(|m| m.contains("epic acme/gizmos#10 was cancelled")),
        "{:?}",
        told(&h, "mcp:g10")
    );
    assert!(!told(&h, &u10).iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, &u10));
}

#[tokio::test]
async fn a_launch_github_cannot_tell_apart_from_a_ticket_on_the_board_is_held_for_a_retry() {
    let h = moved_run_cached_on_a_recreated_slug().await;
    h.fake.put(inspan::fake::thread("mcp:g10", "running", T0));
    h.wf(
        "mcp:g10",
        "join",
        json!({"parent": BOARD, "label": "gizmos#10", "role": "ticket", "issue": "acme/gizmos#10"}),
    )
    .await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::down("GitHub is unreachable")));

    let held = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await;
    h.github.clear_faults_on("repoCanonical");
    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert!(err_text(&held).contains("GitHub could not confirm whether acme/widgets#10 is gizmos#10"), "{}", held.text);
    assert!(r["epicRun"]["run"].is_null(), "{r}");
}

#[tokio::test]
async fn a_ticket_joining_by_label_on_a_recreated_slug_is_not_flagged_as_the_moved_runs_watcher() {
    let h = moved_run_cached_on_a_recreated_slug().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "acme/widgets#10", "role": "ticket"})).await;

    assert_ne!(tree_row(&h, "mcp:u10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:u10"));
}

#[tokio::test]
async fn a_ticket_joining_by_label_with_a_blank_issue_is_not_flagged_as_the_moved_runs_watcher() {
    let h = moved_run_cached_on_a_recreated_slug().await;
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "acme/widgets#10", "role": "ticket", "issue": "  "}))
        .await;

    assert_ne!(tree_row(&h, "mcp:u10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:u10"));
}

#[tokio::test]
async fn a_ticket_joining_by_short_label_on_a_recreated_slug_is_not_flagged_as_the_moved_runs_watcher() {
    let h = moved_run_cached_on_a_recreated_slug().await;
    let mut th = inspan::fake::thread("mcp:u10", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "widgets#10", "role": "ticket"})).await;
    assert_ne!(tree_row(&h, "mcp:u10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:u10"));
}

#[tokio::test]
async fn a_label_only_ticket_in_the_recreated_repos_project_is_not_flagged_as_the_moved_runs_watcher() {
    let h = moved_run_cached_on_a_recreated_slug().await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::down("GitHub is unreachable")));
    let mut th = inspan::fake::thread("mcp:u10", "running", T0);
    th["projectId"] = json!("p-widgets");
    h.fake.put(th);
    h.app.wf.board_tick().await.unwrap();
    h.wf("mcp:u10", "join", json!({"parent": BOARD, "label": "acme/widgets#10", "role": "ticket"})).await;

    let row = tree_row(&h, "mcp:u10");
    assert_eq!(row["repo"], REPO, "{row}");
    assert_ne!(row["isEpicWatcher"], true, "{row}");
}

#[tokio::test]
async fn a_cancel_notice_skips_a_ticket_that_took_the_old_slug_during_its_label_cleanup() {
    let h = flowing(4);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_seen_then_old_slug_recreated(&h);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    h.fake.put(inspan::fake::thread("mcp:g10", "running", T0));
    h.wf(
        "mcp:g10",
        "join",
        json!({"parent": BOARD, "label": "gizmos#10", "role": "ticket", "issue": "acme/gizmos#10"}),
    )
    .await;

    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let (cancel, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            recreate_old_slug(&h);
            h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
            h.wf(
                "mcp:u10",
                "join",
                json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
            )
            .await;
            gate.release();
        })
    })
    .await;

    let cancel = result(&cancel);
    assert!(cancel["optOut"].as_array().is_some_and(|o| !o.is_empty()), "{cancel}");
    assert!(told(&h, "mcp:g10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:g10"));
    assert!(!told(&h, "mcp:u10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:u10"));
}

async fn moved_run_with_its_ticket_on_the_board() -> H {
    let h = moved_run_cached_on_a_recreated_slug().await;
    join_moved_epic(&h).await;
    h
}

async fn join_moved_epic(h: &H) {
    h.fake.put(inspan::fake::thread("mcp:g10", "running", T0));
    h.wf(
        "mcp:g10",
        "join",
        json!({"parent": BOARD, "label": "gizmos#10", "role": "ticket", "issue": "acme/gizmos#10"}),
    )
    .await;
}

#[tokio::test]
async fn a_launch_on_a_redirect_github_still_confirms_is_refused_as_a_duplicate() {
    let h = moved_run_with_its_ticket_on_the_board().await;
    h.github.alias_repo(REPO, GIZMOS);

    let refused = launch_widgets_10(&h).await;

    assert!(refused.contains("gizmos#10 is already on the board"), "{refused}");
}

#[tokio::test]
async fn a_launch_on_a_redirect_github_answers_not_found_for_is_held_until_github_names_the_repo() {
    let h = moved_run_with_its_ticket_on_the_board().await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::typed("NOT_FOUND", "Repository not visible")));

    for _ in 0..2 {
        let held = launch_widgets_10(&h).await;
        assert!(held.contains("GitHub could not confirm whether acme/widgets#10 is gizmos#10"), "{held}");
    }
    h.github.clear_faults_on("repoCanonical");
    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert_eq!(r["ok"], true, "{r}");
}

#[tokio::test]
async fn a_launch_stays_held_after_another_check_found_no_repository_under_its_name() {
    let h = moved_run_with_its_ticket_on_the_board().await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::typed("NOT_FOUND", "Repository not visible")));
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#999' })").await);

    let held = launch_widgets_10(&h).await;

    assert!(held.contains("GitHub could not confirm whether acme/widgets#10 is gizmos#10"), "{held}");
}

#[tokio::test]
async fn a_launch_through_two_renames_is_not_held_once_github_answers_for_the_middle_name() {
    let h = flowing(4);
    epic(&h);
    rename_seen_then_old_slug_recreated(&h);
    saved_run(&h, json!({"kind": "epic", "epic": "acme/tools#1"}), vec![]);
    h.app.wf.flow(true).await.unwrap();
    join_moved_epic(&h).await;
    h.github.alias_repo("acme/legacy", REPO);
    issue(&h, REPO, 20, &[], 20);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/legacy#20', project: 'p-widgets' })").await);
    h.github.remove_repo(REPO);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#999' })").await);
    recreate_old_slug(&h);
    let before = h.github.calls().len();

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/legacy#10', project: 'p-widgets' })").await);

    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(repo_checks(&h, before), ["acme/legacy", REPO]);
}

#[tokio::test]
async fn a_launch_held_on_a_name_github_cannot_find_goes_through_once_no_run_is_held() {
    let h = moved_run_with_its_ticket_on_the_board().await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::typed("NOT_FOUND", "Repository not visible")));
    let held = launch_widgets_10(&h).await;
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert!(held.contains("GitHub could not confirm"), "{held}");
    assert_eq!(r["ok"], true, "{r}");
}

#[tokio::test]
async fn a_run_pick_held_on_a_name_github_cannot_find_says_so() {
    let h = flowing(5);
    epic(&h);
    issue(&h, REPO, 9, &[], 4);
    h.github.set_blockers(REPO, 11, &[(REPO, 9)]);
    h.github.add_repo("acme/legacy");
    h.github.alias_repo("acme/legacy", REPO);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/legacy#999', project: 'p-widgets' })").await);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    ticket(&h, "mcp:l11", "acme/legacy#11").await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::typed("NOT_FOUND", "Repository not visible")));
    h.app.wf.board_tick().await.unwrap();
    h.github.close_issue(REPO, 9);

    let view = flow(&h).await;
    let picked = next(&h).await;

    let wait = &view["queue"][0]["wait"];
    assert_ne!(wait["kind"], "launching", "{view}");
    assert_eq!(wait["hold"], "enforced", "{view}");
    assert!(wait["next"].as_str().unwrap_or_default().contains("GitHub confirms"), "{view}");
    let reason = picked["picked"][0]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("GitHub could not confirm"), "{picked}");
}

#[tokio::test]
async fn a_retry_beside_a_launch_github_cannot_tell_it_apart_from_is_held() {
    let h = flowing(4);
    epic(&h);
    issue(&h, REPO, 20, &[], 4);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#20' })").await);
    let id = pending_launch_id(&h, "widgets#20");
    rename_seen_then_old_slug_recreated(&h);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 20).unwrap());
    reconcile(&h).await;
    recreate_old_slug(&h);
    issue(&h, REPO, 20, &[], 4);

    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));
    let (launched, ()) = within("the launch", async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'acme/gizmos#20', project: 'p-widgets' })"), async {
            gate.arrived().await;
            h.github.alias_repo(REPO, GIZMOS);
            reconcile(&h).await;
            h.github.fault(Rule::on("repoCanonical").fail(Failure::down("GitHub is unreachable")));
            let e = format!("{:#}", h.app.wf.retry_launch("widgets#20", &id).await.unwrap_err());
            assert!(e.contains("GitHub could not confirm whether acme/widgets#20 is gizmos#20"), "{e}");
            gate.release();
        })
    })
    .await;

    assert!(err_text(&launched).contains("GitHub could not confirm"), "{}", launched.text);
}

#[tokio::test]
async fn a_launch_on_the_moved_repo_goes_through_beside_a_ticket_on_the_recreated_slug() {
    let h = moved_run_cached_on_a_recreated_slug().await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::down("GitHub is unreachable")));
    ticket(&h, "mcp:u10", REPO_10).await;
    h.github.clear_faults_on("repoCanonical");

    let launch = "async () => wf.launchTicket({ issue: 'acme/gizmos#10', project: 'p-widgets' })";
    let r = result(&h.exec(launch).await);

    assert_eq!((&r["ok"], &r["epicRun"]["run"]), (&json!(true), &json!("run-1")), "{r}");
}

#[tokio::test]
async fn a_retried_launch_on_a_recreated_slug_goes_through_beside_the_moved_issues_ticket() {
    let h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);
    let id = pending_launch_id(&h, "widgets#10");
    rename_seen_then_old_slug_recreated(&h);
    reconcile(&h).await;
    join_moved_epic(&h).await;
    recreate_old_slug(&h);

    let r = h.app.wf.retry_launch("widgets#10", &id).await.unwrap();

    assert_eq!(r["launch"]["ok"], true, "{r}");
}

#[tokio::test]
async fn with_the_flow_off_a_launch_and_a_label_join_recheck_no_slug() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_seen_then_old_slug_recreated(&h);
    h.config = Config::from_value(json!({
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "off"},
    }))
    .unwrap();
    h.reopen();
    join_moved_epic(&h).await;
    graph(&h).await;
    recreate_old_slug(&h);
    let before = h.github.calls().len();

    let refused = launch_widgets_10(&h).await;
    ticket(&h, "mcp:u10", REPO_10).await;

    assert!(refused.contains("gizmos#10 is already on the board"), "{refused}");
    assert_eq!(repo_checks(&h, before), Vec::<String>::new());
}

#[tokio::test]
async fn a_cancel_notice_follows_an_epic_whose_repo_was_renamed_during_its_label_cleanup() {
    let h = flowing(4);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);

    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").call(1).gate(&gate));
    let (cancel, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            rename_seen_then_old_slug_recreated(&h);
            h.github.remove_repo(REPO);
            recreate_old_slug(&h);
            ticket(&h, "mcp:u10", REPO_10).await;
            ticket(&h, "mcp:g10", "acme/gizmos#10").await;
            gate.release();
        })
    })
    .await;

    result(&cancel);
    assert!(
        told(&h, "mcp:g10").iter().any(|m| m.contains("epic acme/gizmos#10 was cancelled")),
        "{:?}",
        told(&h, "mcp:g10")
    );
    assert!(!told(&h, "mcp:u10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:u10"));
}

#[tokio::test]
async fn a_cancel_notice_skips_a_ticket_that_took_the_old_slug_after_its_cleanup_read_the_flow() {
    let h = flowing(4);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    rename_seen_then_old_slug_recreated(&h);
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    join_moved_epic(&h).await;

    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let (cancel, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            recreate_old_slug(&h);
            ticket(&h, "mcp:u10", REPO_10).await;
            gate.release();
        })
    })
    .await;

    result(&cancel);
    assert!(told(&h, "mcp:g10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:g10"));
    assert!(!told(&h, "mcp:u10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:u10"));
}

#[tokio::test]
async fn an_old_slug_watcher_hears_the_cancel_when_github_goes_down_during_its_label_cleanup() {
    let h = renamed_run_with_old_slug_watcher().await;
    ticket(&h, "mcp:g10", "acme/gizmos#10").await;

    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));
    let (cancel, ()) = within("the cancel", async {
        tokio::join!(h.exec("async () => wf.flow.cancel({ run: 'run-1' })"), async {
            gate.arrived().await;
            h.github.fault(Rule::on("repoCanonical").fail(Failure::down("GitHub is unreachable")));
            gate.release();
        })
    })
    .await;

    result(&cancel);
    for thread in ["mcp:w10", "mcp:g10"] {
        let heard = told(&h, thread);
        assert_eq!(heard.iter().filter(|m| m.contains("was cancelled")).count(), 1, "{thread}: {heard:?}");
    }
}

async fn a_launch_board_that_cached_widgets_moving_to_gizmos() -> H {
    let h = flowing_with(2, "off");
    issue(&h, REPO, 10, &[FLOW], 1);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 10).unwrap());
    h.github.remove_repo(REPO);
    h.github.alias_repo(REPO, GIZMOS);
    flow(&h).await;
    h.fake.set_projects(vec![project("p-gizmos", "/src/gizmos")]);
    h.remotes.set("/src/gizmos", "git@github.com:acme/gizmos.git");
    h
}

async fn launch_widgets_10(h: &H) -> String {
    err_text(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await).to_string()
}

fn repo_checks(h: &H, from: usize) -> Vec<String> {
    h.github.calls()[from..]
        .iter()
        .filter(|c| c["operation"] == "repoCanonical")
        .map(|c| format!("{}/{}", c["variables"]["owner"].as_str().unwrap(), c["variables"]["name"].as_str().unwrap()))
        .collect()
}

#[tokio::test]
async fn a_slow_scan_cannot_restore_a_redirect_after_a_newer_check() {
    let h = a_launch_board_that_cached_widgets_moving_to_gizmos().await;
    let gate = Gate::new();
    h.github.fault(Rule::on("flowIssues").target(TOOLS).gate(&gate));
    let (scan, ()) = within("a newer repository check", async {
        tokio::join!(h.app.wf.flow(true), async {
            gate.arrived().await;
            h.github.unalias_repo(REPO);
            h.github.add_repo(REPO);
            let launch = launch_widgets_10(&h).await;
            assert!(launch.contains("no T3 project has github.com/acme/widgets"), "{launch}");
            gate.release();
        })
    })
    .await;
    let error = scan.unwrap_err();
    assert!(error.to_string().contains("acme/widgets changed during the scan"), "{error}");
    let before = h.github.calls().len();
    launch_widgets_10(&h).await;
    assert!(repo_checks(&h, before).is_empty());
}

#[tokio::test]
async fn a_launch_forgets_a_cached_redirect_once_github_no_longer_has_the_old_slug() {
    let h = a_launch_board_that_cached_widgets_moving_to_gizmos().await;
    h.github.unalias_repo(REPO);

    let first = launch_widgets_10(&h).await;
    assert!(first.contains("no T3 project has github.com/acme/widgets"), "{first}");
    let before = h.github.calls().len();
    let again = launch_widgets_10(&h).await;

    assert!(again.contains("no T3 project has github.com/acme/widgets"), "{again}");
    assert_eq!(repo_checks(&h, before), Vec::<String>::new());
}

#[tokio::test]
async fn a_launch_keeps_a_cached_redirect_and_retries_when_github_answers_with_an_error() {
    let h = a_launch_board_that_cached_widgets_moving_to_gizmos().await;
    h.github.fault(Rule::on("repoCanonical").fail(Failure::typed("FORBIDDEN", "Resource not accessible")));

    let r = launch_widgets_10(&h).await;
    assert!(r.contains("verifying a T3 project's git repository failed, so retry"), "{r}");
    h.github.clear_faults();
    let retried = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert_eq!((&retried["ok"], &retried["projectId"]), (&json!(true), &json!("p-gizmos")), "{retried}");
}

#[tokio::test]
async fn a_launch_through_a_cached_redirect_github_still_confirms_finds_the_new_repos_project() {
    let h = a_launch_board_that_cached_widgets_moving_to_gizmos().await;
    let before = h.github.calls().len();

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await);

    assert_eq!((&r["ok"], &r["projectId"]), (&json!(true), &json!("p-gizmos")), "{r}");
    assert_eq!(repo_checks(&h, before), [REPO, GIZMOS]);
}

#[tokio::test]
async fn a_member_with_an_open_ticket_in_a_renamed_repo_gets_no_second_ticket_after_a_restart() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
    join_launched(&h, 11).await;
    h.github.add_repo(GIZMOS);
    for n in 10..=12 {
        h.github.set_issue(GIZMOS, h.github.issue(REPO, n).unwrap());
    }
    h.github.set_parent(GIZMOS, 11, (GIZMOS, 10));
    h.github.set_parent(GIZMOS, 12, (GIZMOS, 10));
    h.github.set_blockers(GIZMOS, 12, &[(GIZMOS, 11)]);
    h.github.remove_repo(REPO);
    h.config = Config::from_value(json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [GIZMOS, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
    }))
    .unwrap();
    h.reopen();
    h.remotes.set("/src/widgets", "git@github.com:acme/gizmos.git");

    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();
    next(&h).await;

    assert_eq!(titles(&h).len(), 1, "gizmos#11 already has a ticket: {:?}", titles(&h));
}

#[tokio::test]
async fn a_ticket_on_the_issue_that_took_the_epics_old_slug_is_neither_shown_nor_counted_as_its_watcher() {
    let h = flowing(2);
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
    h.github.remove_repo(REPO);
    for n in 10..=12 {
        issue(&h, REPO, n, &[], n as u32);
    }
    let before = slots_used(&h).as_u64().unwrap();
    h.fake.put(inspan::fake::thread("mcp:u10", "running", T0));
    h.wf(
        "mcp:u10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;

    assert_ne!(tree_row(&h, "mcp:u10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:u10"));
    assert_eq!(slots_used(&h), before + 1, "the replacement's ticket holds a slot");
}

#[tokio::test]
async fn a_watcher_whose_join_time_read_failed_is_stored_on_a_later_board_tick() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is unreachable")));
    h.fake.put(inspan::fake::thread("mcp:w10", "running", T0));
    h.wf(
        "mcp:w10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;
    h.github.clear_faults_on("issueNode");
    h.app.wf.board_tick().await.unwrap();
    rename_unseen_then_old_slug_taken(&mut h);
    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn a_watcher_stored_before_node_ids_keeps_its_run_once_its_old_slug_is_taken() {
    let mut h = flowing(2);
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is unreachable")));
    h.fake.put(inspan::fake::thread("mcp:w10", "running", T0));
    h.wf(
        "mcp:w10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;
    h.app.store.meta_set("flow_run_watcher:1:mcp:w10", "1").unwrap();
    rename_unseen_then_old_slug_taken(&mut h);
    h.github.clear_faults_on("issueNode");
    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();

    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:w10"));
    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);
    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn tickets_with_no_issue_do_not_use_up_the_ticks_node_reads() {
    let mut h = capped(16, 2, "ask");
    epic(&h);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    for n in 1..=9 {
        ticket(&h, &format!("mcp:x{n}"), &format!("chore-{n}")).await;
    }
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is unreachable")));
    h.fake.put(inspan::fake::thread("mcp:w10", "running", T0));
    h.wf(
        "mcp:w10",
        "join",
        json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": "acme/widgets#10"}),
    )
    .await;
    h.github.clear_faults_on("issueNode");
    h.app.wf.board_tick().await.unwrap();
    rename_unseen_then_old_slug_taken(&mut h);
    reconcile(&h).await;
    h.app.wf.board_tick().await.unwrap();

    result(&h.exec("async () => wf.flow.cancel({ run: 'run-1' })").await);

    assert!(told(&h, "mcp:w10").iter().any(|m| m.contains("was cancelled")), "{:?}", told(&h, "mcp:w10"));
}

#[tokio::test]
async fn the_issue_that_took_a_ticketed_issues_old_slug_still_launches_after_a_restart() {
    let mut h = flowing(2);
    issue(&h, REPO, 11, &[], 1);
    h.fake.put(inspan::fake::thread("mcp:t11", "running", T0));
    h.wf(
        "mcp:t11",
        "join",
        json!({"parent": BOARD, "label": "widgets#11", "role": "ticket", "issue": "acme/widgets#11"}),
    )
    .await;
    flow(&h).await;
    assert!(h.app.store.link_get("mcp:t11").unwrap().unwrap().identity.issue_node.is_some());
    h.github.add_repo(GIZMOS);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 11).unwrap());
    h.github.remove_repo(REPO);
    issue(&h, REPO, 11, &[FLOW], 11);

    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.reopen();
    let r = h.app.wf.answer(&card, "launch").await.unwrap();

    assert_eq!(titles(&h).len(), 1, "{r} {:?}", titles(&h));
    assert!(titles(&h)[0].contains("widgets#11"), "{:?}", titles(&h));
}

#[tokio::test]
async fn the_issue_that_took_an_unjoined_launchs_old_slug_still_launches() {
    let mut h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
    h.github.add_repo(GIZMOS);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 11).unwrap());
    h.github.remove_repo(REPO);
    issue(&h, REPO, 11, &[FLOW], 11);

    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.reopen();
    let r = h.app.wf.answer(&card, "launch").await.unwrap();

    assert_eq!(titles(&h).len(), 2, "{r} {:?}", titles(&h));
}

#[tokio::test]
async fn a_watcher_that_rejoins_on_another_issue_loses_the_watcher_badge() {
    let h = flowing(2);
    epic(&h);
    issue(&h, REPO, 13, &[], 4);
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10' })").await);
    h.fake.put(inspan::fake::thread("mcp:w10", "running", T0));
    let join = |issue: &str| json!({"parent": BOARD, "label": "widgets#10", "role": "ticket", "issue": issue});
    h.wf("mcp:w10", "join", join("acme/widgets#10")).await;
    assert_eq!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:w10"));

    h.wf("mcp:w10", "join", join("acme/widgets#13")).await;

    assert_ne!(tree_row(&h, "mcp:w10")["isEpicWatcher"], true, "{}", tree_row(&h, "mcp:w10"));
}

#[tokio::test]
async fn an_auto_flow_launches_the_issue_that_took_a_ticketed_issues_old_slug() {
    let h = flowing_with(2, "auto");
    issue(&h, REPO, 11, &[], 1);
    h.fake.put(inspan::fake::thread("mcp:t11", "running", T0));
    h.wf(
        "mcp:t11",
        "join",
        json!({"parent": BOARD, "label": "widgets#11", "role": "ticket", "issue": "acme/widgets#11"}),
    )
    .await;
    flow(&h).await;
    h.github.add_repo(GIZMOS);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 11).unwrap());
    h.github.remove_repo(REPO);
    issue(&h, REPO, 11, &[FLOW], 11);

    let picked = next(&h).await;

    assert_eq!(titles(&h).len(), 1, "{picked} {:?}", titles(&h));
}

async fn ticketed_then_moved(h: &H, thread: &str, label: &str) {
    issue(h, REPO, 11, &[], 1);
    h.fake.put(inspan::fake::thread(thread, "running", T0));
    h.wf(thread, "join", json!({"parent": BOARD, "label": label, "role": "ticket", "issue": "acme/widgets#11"})).await;
    flow(h).await;
    assert!(h.app.store.link_get(thread).unwrap().unwrap().identity.issue_node.is_some());
    h.github.add_repo(GIZMOS);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 11).unwrap());
    h.github.remove_repo(REPO);
    issue(h, REPO, 11, &[FLOW], 11);
}

fn pending_launch_id(h: &H, label: &str) -> String {
    let p = h.app.store.pending_all().unwrap();
    let row = p.iter().find(|p| p.label == label).unwrap_or_else(|| panic!("no pending {label}: {p:?}"));
    row.launch_id.clone().unwrap()
}

#[tokio::test]
async fn a_retried_launch_of_the_issue_that_took_a_ticketed_issues_old_slug_launches_again() {
    let h = flowing(2);
    ticketed_then_moved(&h, "mcp:t11", "widgets#11").await;
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
    let id = pending_launch_id(&h, "acme/widgets#11");

    let r = h.app.wf.retry_launch("acme/widgets#11", &id).await.unwrap();

    assert_eq!(r["launch"]["ok"], true, "{r}");
    assert_eq!(titles(&h).len(), 2, "{:?}", titles(&h));
}

#[tokio::test]
async fn a_retry_that_cannot_read_its_issue_keeps_the_stuck_launch() {
    let h = flowing(2);
    ticketed_then_moved(&h, "mcp:t11", "widgets#11").await;
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "acme/widgets#11");
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is unreachable")));

    let e = format!("{:#}", h.app.wf.retry_launch("acme/widgets#11", &id).await.unwrap_err());

    assert!(e.contains("cannot retry acme/widgets#11 yet"), "{e}");
    assert_eq!(pending_launch_id(&h, "acme/widgets#11"), id, "the stuck launch and its Retry stay");
    h.github.clear_faults_on("issueNode");
    let r = h.app.wf.retry_launch("acme/widgets#11", &id).await.unwrap();
    assert_eq!(r["launch"]["ok"], true, "{r}");
}

#[tokio::test]
async fn a_retry_that_cannot_read_its_issue_keeps_the_stuck_launch_beside_an_unjoined_one() {
    let mut h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    h.github.add_repo(GIZMOS);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 11).unwrap());
    h.github.remove_repo(REPO);
    issue(&h, REPO, 11, &[FLOW], 11);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.reopen();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "acme/widgets#11");
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is unreachable")));

    let e = format!("{:#}", h.app.wf.retry_launch("acme/widgets#11", &id).await.unwrap_err());

    assert!(e.contains("cannot retry acme/widgets#11 yet"), "{e}");
    assert_eq!(pending_launch_id(&h, "acme/widgets#11"), id, "the stuck launch and its Retry stay");
}

#[tokio::test]
async fn a_retried_launch_drops_its_node_once_its_slug_points_at_another_issue() {
    let h = flowing(2);
    ticketed_then_moved(&h, "mcp:t11", "widgets#11").await;
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "acme/widgets#11");
    h.github.add_repo(TOOLS);
    h.github.set_issue(TOOLS, h.github.issue(REPO, 11).unwrap());
    h.github.remove_repo(REPO);
    issue(&h, REPO, 11, &[], 12);

    let r = h.app.wf.retry_launch("acme/widgets#11", &id).await;

    let e = format!("{:#}", r.unwrap_err());
    assert!(e.contains("widgets#11 is already on the board"), "{e}");
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
}

#[tokio::test]
async fn a_previewing_launch_of_the_issue_that_took_a_ticketed_issues_old_slug_holds_its_slot() {
    let h = capped(2, 2, "ask");
    ticketed_then_moved(&h, "mcp:t11", "widgets#11").await;
    issue(&h, REPO, 13, &[], 4);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (answered, ()) = within("the replacement launch", async {
        tokio::join!(h.app.wf.answer(&card, "launch"), async {
            gate.arrived().await;
            let other = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#13' })").await;
            assert!(err_text(&other).contains("at the maxTicketsTotal cap of 2"), "{}", other.text);
            gate.release();
        })
    })
    .await;

    let r = answered.unwrap();
    assert_eq!(r["launched"]["ok"], true, "{r}");
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
}

#[tokio::test]
async fn the_issue_that_took_a_ticketed_issues_old_slug_launches_with_both_its_labels_taken() {
    let h = flowing_with(3, "auto");
    h.github.add_repo("globex/widgets");
    issue(&h, "globex/widgets", 11, &[], 1);
    h.fake.put(inspan::fake::thread("mcp:g11", "running", T0));
    h.wf(
        "mcp:g11",
        "join",
        json!({"parent": BOARD, "label": "widgets#11", "role": "ticket", "issue": "globex/widgets#11"}),
    )
    .await;
    ticketed_then_moved(&h, "mcp:t11", "acme/widgets#11").await;

    let picked = next(&h).await;

    assert_eq!(titles(&h).len(), 1, "{picked} {:?}", titles(&h));
    assert!(titles(&h)[0].starts_with("acme/widgets#11 (2): "), "{:?}", titles(&h));
}

fn move_away_and_take_slug(h: &H) {
    h.github.add_repo(GIZMOS);
    h.github.set_issue(GIZMOS, h.github.issue(REPO, 11).unwrap());
    h.github.remove_repo(REPO);
    issue(h, REPO, 11, &[], 12);
}

#[tokio::test]
async fn a_flow_launch_whose_slug_moves_during_its_preview_launches_nothing() {
    let h = flowing_with(2, "auto");
    issue(&h, REPO, 11, &[FLOW], 1);
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (picked, ()) = within("the flow launch", async {
        tokio::join!(next(&h), async {
            gate.arrived().await;
            move_away_and_take_slug(&h);
            gate.release();
        })
    })
    .await;

    assert!(titles(&h).is_empty(), "{picked} {:?}", titles(&h));
    assert!(board_rows(&h).is_empty(), "{:?}", board_rows(&h));
}

#[tokio::test]
async fn a_carded_launch_whose_slug_moves_during_its_preview_launches_nothing() {
    let h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (answered, ()) = within("the carded launch", async {
        tokio::join!(h.app.wf.answer(&card, "launch"), async {
            gate.arrived().await;
            move_away_and_take_slug(&h);
            gate.release();
        })
    })
    .await;

    let r = answered.unwrap();
    assert_eq!(r["launched"]["ok"], false, "{r}");
    assert!(r["launched"]["error"].as_str().unwrap().contains("now points at another issue"), "{r}");
    assert!(titles(&h).is_empty(), "{:?}", titles(&h));
}

#[tokio::test]
async fn a_retry_whose_slug_moves_during_its_preview_keeps_the_stuck_launch() {
    let h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
    let id = pending_launch_id(&h, "widgets#11");
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (retried, ()) = within("the retry", async {
        tokio::join!(h.app.wf.retry_launch("widgets#11", &id), async {
            gate.arrived().await;
            move_away_and_take_slug(&h);
            gate.release();
        })
    })
    .await;

    let e = format!("{:#}", retried.unwrap_err());
    assert!(e.contains("cannot retry widgets#11 yet: Cannot launch widgets#11: acme/widgets#11 now points"), "{e}");
    assert_eq!(pending_launch_id(&h, "widgets#11"), id, "the stuck launch and its Retry stay");
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
}

#[tokio::test]
async fn a_second_retry_of_a_previewing_retry_is_refused_and_the_first_launches() {
    let h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "widgets#11");
    let gate = Gate::new();
    h.github.fault(Rule::on("flowTickets").call(1).gate(&gate));

    let (first, ()) = within("the retries", async {
        tokio::join!(h.app.wf.retry_launch("widgets#11", &id), async {
            gate.arrived().await;
            let e = format!("{:#}", h.app.wf.retry_launch("widgets#11", &id).await.unwrap_err());
            assert!(e.contains("widgets#11 is launching now"), "{e}");
            assert_eq!(pending_launch_id(&h, "widgets#11"), id, "the second retry leaves the row alone");
            gate.release();
        })
    })
    .await;

    let r = first.unwrap();
    assert_eq!(r["launch"]["ok"], true, "{r}");
    assert_eq!(titles(&h).len(), 2, "{:?}", titles(&h));
}

#[tokio::test]
async fn a_retry_whose_slug_moves_while_t3_finds_its_project_keeps_the_stuck_launch() {
    let h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "widgets#11");
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_project_list").call(1).gate(&gate));

    let (retried, ()) = within("the retry", async {
        tokio::join!(h.app.wf.retry_launch("widgets#11", &id), async {
            gate.arrived().await;
            move_away_and_take_slug(&h);
            gate.release();
        })
    })
    .await;

    let e = format!("{:#}", retried.unwrap_err());
    assert!(e.contains("cannot retry widgets#11 yet: Cannot launch widgets#11: acme/widgets#11 now points"), "{e}");
    assert_eq!(pending_launch_id(&h, "widgets#11"), id, "the stuck launch and its Retry stay");
    assert_eq!(titles(&h).len(), 1, "{:?}", titles(&h));
}

#[tokio::test]
async fn a_launch_of_a_retrys_label_waits_while_the_retry_reads_its_issue() {
    let h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "widgets#11");
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));

    let (retried, ()) = within("the retry", async {
        tokio::join!(h.app.wf.retry_launch("widgets#11", &id), async {
            gate.arrived().await;
            h.app.wf.drop_launch("widgets#11", &id).await.unwrap();
            let other = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#11' })").await;
            assert!(err_text(&other).contains("widgets#11 is launching now"), "{}", other.text);
            gate.release();
        })
    })
    .await;

    let e = format!("{:#}", retried.unwrap_err());
    assert!(e.contains("no pending launch \"widgets#11\""), "{e}");
    let again = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#11' })").await);
    assert_eq!(again["ok"], true, "the retry's hold ends with it: {again}");
}

#[tokio::test]
async fn a_flow_launch_of_a_retrys_label_defers_instead_of_skipping_the_issue() {
    let h = flowing(2);
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "widgets#11");
    let auto = json!({
        "maxTicketsTotal": 8,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "auto"},
    });
    std::fs::write(h.dir.path().join("inspan-config.json"), auto.to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").call(1).gate(&gate));

    let (retried, ()) = within("the retry", async {
        tokio::join!(h.app.wf.retry_launch("widgets#11", &id), async {
            gate.arrived().await;
            h.app.wf.drop_launch("widgets#11", &id).await.unwrap();
            let r = next(&h).await;
            assert_ne!(r["picked"][0]["launched"]["ok"], true, "{r}");
            gate.release();
        })
    })
    .await;

    assert!(retried.is_err());
    assert!(labels(&flow(&h).await["skipped"]).is_empty());
    let r = next(&h).await;
    assert_eq!(r["picked"][0]["launched"]["ok"], true, "{r}");
}

#[tokio::test]
async fn a_retry_holds_its_slot_from_a_dispatch_while_it_launches_with_the_flow_off() {
    let h = capped(2, 2, "ask");
    issue(&h, REPO, 11, &[FLOW], 1);
    let picked = next(&h).await;
    let card = picked["picked"][0]["card"].as_str().unwrap_or_else(|| panic!("no card: {picked}")).to_string();
    h.app.wf.answer(&card, "launch").await.unwrap();
    let id = pending_launch_id(&h, "widgets#11");
    let off = json!({
        "maxTicketsTotal": 1,
        "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 1, "launch": "off"},
    });
    std::fs::write(h.dir.path().join("inspan-config.json"), off.to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_project_list").call(1).gate(&gate));

    let (retried, ()) = within("the retry", async {
        tokio::join!(h.app.wf.retry_launch("widgets#11", &id), async {
            gate.arrived().await;
            let other = h.exec("async () => wf.dispatch({ project: 'p-widgets', request: 'tidy the README' })").await;
            assert!(err_text(&other).contains("at the maxTicketsTotal cap of 1"), "{}", other.text);
            gate.release();
        })
    })
    .await;

    assert_eq!(retried.unwrap()["launch"]["ok"], true);
    assert_eq!(titles(&h).len(), 2, "{:?}", titles(&h));
}

#[tokio::test]
async fn a_flow_launch_resend_refuses_when_the_issue_node_moved() {
    let h = flowing_with(2, "auto");
    h.github.set_planning_statuses(REPO, &["Backlog", "In progress", "Done"]);
    let mut first = github_issue(11, "Original flow issue", &[FLOW], "2026-10-01T09:00:00Z");
    first["id"] = json!("I_flow_orig_11");
    h.github.set_issue(REPO, first);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 is restarting")));

    let _ = next(&h).await;
    let pending = h.app.store.pending_all().unwrap();
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(pending[0].identity.issue_node.as_deref(), Some("I_flow_orig_11"));
    assert_eq!(pending[0].launch.after.as_ref().and_then(|a| a.status_node.as_deref()), Some("I_flow_orig_11"));

    let mut other = github_issue(11, "Another repository's issue", &[FLOW], "2026-10-01T09:00:00Z");
    other["id"] = json!("I_flow_other_11");
    h.github.set_issue(REPO, other);

    h.app.wf.resume_launches().await.unwrap();

    assert!(h.fake.launched().is_empty(), "flow resend must not launch for another issue");
    assert!(h.app.store.pending_all().unwrap().is_empty(), "pending launch must roll back");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write");
}

fn wait_of<'a>(list: &'a Value, repo: &str, number: u64) -> &'a Value {
    let item = list.as_array().unwrap().iter().find(|i| i["repo"] == repo && i["number"] == number);
    &item.unwrap_or_else(|| panic!("{repo}#{number} is not listed: {list}"))["wait"]
}

fn setting(key: &str) -> Value {
    json!([{"kind": "setting", "key": key}])
}

fn issue_target(repo: &str, number: u64) -> Value {
    let short = repo.rsplit_once('/').unwrap().1;
    json!({"kind": "issue", "repo": repo, "number": number, "label": format!("{short}#{number}"),
           "url": format!("https://github.com/{repo}/issues/{number}")})
}

#[tokio::test]
async fn each_waiting_flow_item_names_its_next_event_who_acts_and_its_target() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[FLOW, "priority: high"], 1);
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    issue(&h, REPO, 4, &[FLOW, "blocked: external"], 4);
    issue(&h, REPO, 5, &[FLOW], 5);
    issue(&h, REPO, 6, &[], 6);
    h.github.set_blockers(REPO, 5, &[(REPO, 6)]);
    ticket(&h, "mcp:t9", "widgets#9").await;

    let f = flow(&h).await;
    let w = wait_of(&f["queue"], REPO, 1);
    assert_eq!((&w["kind"], &w["actor"], &w["hold"]), (&json!("offerNext"), &json!("planner"), &json!("none")), "{w}");
    assert_eq!(w["targets"], json!([issue_target(REPO, 1)]));
    let w = wait_of(&f["queue"], REPO, 2);
    assert_eq!((&w["kind"], &w["actor"], &w["hold"]), (&json!("queued"), &json!("work"), &json!("enforced")), "{w}");
    assert_eq!(w["targets"], json!([issue_target(REPO, 1)]));

    let card = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let f = flow(&h).await;
    let w = wait_of(&f["queue"], REPO, 1);
    assert_eq!((&w["kind"], &w["actor"]), (&json!("offered"), &json!("person")), "{w}");
    assert_eq!(w["targets"], json!([{"kind": "card", "id": card}]));
    let w = wait_of(&f["queue"], REPO, 3);
    assert_eq!((&w["kind"], &w["actor"]), (&json!("queued"), &json!("person")), "{w}");
    assert_eq!(w["targets"], json!([{"kind": "card", "id": card}]), "the offer, not ranked work, holds the slot");
    let w = wait_of(&f["blocked"], REPO, 4);
    assert_eq!((&w["kind"], &w["actor"]), (&json!("external"), &json!("person")), "{w}");
    assert_eq!(w["targets"], json!([issue_target(REPO, 4)]));
    let w = wait_of(&f["blocked"], REPO, 5);
    assert_eq!((&w["kind"], &w["actor"], &w["hold"]), (&json!("blocker"), &json!("work"), &json!("enforced")), "{w}");
    assert_eq!(w["targets"], json!([issue_target(REPO, 6)]));
    assert_eq!(w["next"], "widgets#6 closes");
    let c = &f["capacity"];
    assert_eq!(c["flow"], json!({"used": 1, "cap": 2, "free": 1}), "{c}");
    assert_eq!(
        (&c["offers"], &c["eligible"], &c["free"], &c["heldBy"]),
        (&json!(1), &json!(3), &json!(1), &Value::Null)
    );

    h.app.wf.answer(&card, "skip").await.unwrap();
    let f = flow(&h).await;
    let w = wait_of(&f["skipped"], REPO, 1);
    assert_eq!((&w["kind"], &w["actor"]), (&json!("skipped"), &json!("person")), "{w}");
    assert_eq!(w["targets"], json!([issue_target(REPO, 1)]));
    for list in ["queue", "blocked", "skipped"] {
        for i in f[list].as_array().unwrap() {
            assert!(i["wait"]["kind"].is_string(), "{list} item without a wait reason: {i}");
        }
    }
}

#[tokio::test]
async fn a_busy_flow_holds_ready_work_on_its_own_limit_and_counts_pending_launches() {
    let h = flowing_with(2, "auto");
    issue(&h, REPO, 2, &[FLOW], 2);
    issue(&h, REPO, 3, &[FLOW], 3);
    ticket(&h, "mcp:t1", "widgets#1").await;
    let params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    h.app
        .store
        .pending_put(&Pending {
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
        })
        .unwrap();

    let f = flow(&h).await;

    for n in [2, 3] {
        let w = wait_of(&f["queue"], REPO, n);
        assert_eq!((&w["kind"], &w["actor"], &w["hold"]), (&json!("flowFull"), &json!("work"), &json!("enforced")));
        assert_eq!(w["targets"], setting("flow.maxTickets"));
    }
    let c = &f["capacity"];
    assert_eq!(c["flow"], json!({"used": 2, "cap": 2, "free": 0}), "{c}");
    assert_eq!(c["tickets"], json!({"used": 2, "cap": 8, "free": 6}), "{c}");
    assert_eq!(c["execution"], json!({"used": 2, "cap": 8, "free": 6}), "{c}");
    assert_eq!(
        (&c["pendingLaunches"], &c["heldBy"], &c["free"], &c["room"]),
        (&json!(1), &json!("flow"), &json!(0), &json!(6))
    );
    assert_eq!(c["eligible"], 2);
}

#[tokio::test]
async fn a_full_cap_and_zero_eligible_work_are_reported_together() {
    let h = capped(2, 2, "auto");
    ticket(&h, "mcp:t8", "gadgets#8").await;
    ticket(&h, "mcp:t9", "other#9").await;

    let s = crate::board::start(h).await;
    let f = s.get("/api/flow").await;

    assert_eq!((&f["queue"], &f["free"]), (&json!([]), &json!(0)), "{f}");
    let c = &f["capacity"];
    assert_eq!(c["tickets"], json!({"used": 2, "cap": 2, "free": 0}), "{c}");
    assert_eq!(c["execution"], json!({"used": 2, "cap": 2, "free": 0}), "{c}");
    assert_eq!(c["flow"], json!({"used": 0, "cap": 2, "free": 2}), "{c}");
    assert_eq!(
        (&c["heldBy"], &c["room"], &c["eligible"], &c["offers"]),
        (&json!("tickets"), &json!(0), &json!(0), &json!(0))
    );

    issue(&s.h, REPO, 1, &[FLOW], 1);
    let f = flow(&s.h).await;
    let w = wait_of(&f["queue"], REPO, 1);
    assert_eq!((&w["kind"], &w["actor"]), (&json!("capFull"), &json!("work")), "{w}");
    assert_eq!(w["targets"], setting("maxTicketsTotal"));
    assert_eq!(f["capacity"]["eligible"], 1);
}

#[tokio::test]
async fn with_launch_off_ready_work_waits_on_a_person_and_nothing_is_eligible() {
    let h = flowing_with(1, "off");
    issue(&h, REPO, 1, &[FLOW], 1);

    let f = flow(&h).await;

    let w = wait_of(&f["queue"], REPO, 1);
    assert_eq!((&w["kind"], &w["actor"], &w["hold"]), (&json!("manual"), &json!("person"), &json!("enforced")));
    assert_eq!(w["targets"], setting("flow.launch"));
    assert_eq!((&f["capacity"]["eligible"], &f["capacity"]["free"]), (&json!(0), &json!(1)));

    let full = capped(1, 1, "off");
    issue(&full, REPO, 1, &[FLOW], 1);
    ticket(&full, "mcp:t8", "gadgets#8").await;
    let w = &flow(&full).await["queue"][0]["wait"];
    assert_eq!((&w["kind"], &w["actor"]), (&json!("capFull"), &json!("work")), "a manual launch would be refused: {w}");
    assert_eq!(w["targets"], setting("maxTicketsTotal"));

    let off = flow(&H::new()).await;
    assert_eq!(off["enabled"], false);
    assert_eq!(off["capacity"]["flow"], json!({"used": 0, "cap": 0, "free": 0}));
    assert_eq!((&off["capacity"]["eligible"], &off["capacity"]["heldBy"]), (&json!(0), &Value::Null));
}

#[tokio::test]
async fn equal_issue_numbers_in_two_repositories_keep_their_own_wait_reasons() {
    let h = flowing(1);
    issue(&h, REPO, 7, &[FLOW], 1);
    issue(&h, TOOLS, 7, &[FLOW], 2);
    issue(&h, REPO, 8, &[FLOW], 3);
    issue(&h, TOOLS, 8, &[], 4);
    h.github.set_blockers(REPO, 8, &[(TOOLS, 8)]);

    let card = next(&h).await["picked"][0]["card"].as_str().unwrap().to_string();
    let f = flow(&h).await;

    let w = wait_of(&f["queue"], REPO, 7);
    assert_eq!((&w["kind"], &w["targets"]), (&json!("offered"), &json!([{"kind": "card", "id": card}])), "{w}");
    assert_eq!(wait_of(&f["queue"], TOOLS, 7)["kind"], "queued");
    let w = wait_of(&f["blocked"], REPO, 8);
    assert_eq!(w["targets"], json!([issue_target(TOOLS, 8)]), "{w}");
    assert_eq!(w["next"], "tools#8 closes");
}

#[tokio::test]
async fn a_run_member_waits_on_its_run_slot_and_then_on_the_paused_run() {
    let h = flowing(1);
    issue(&h, REPO, 1, &[LANE], 1);
    issue(&h, REPO, 2, &[LANE], 2);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    assert_eq!(titles(&h), ["widgets#1: Issue 1"]);

    let f = flow(&h).await;
    let w = wait_of(&f["queue"], REPO, 2);
    assert_eq!((&w["kind"], &w["actor"]), (&json!("runSlot"), &json!("work")), "{w}");
    assert_eq!(w["targets"], json!([{"kind": "run", "id": "run-1", "state": "active"}]));
    assert_eq!(f["capacity"]["runs"], json!([{"id": "run-1", "state": "active", "slots": 1, "busy": 1, "free": 0}]));
    assert_eq!(f["capacity"]["eligible"], 0, "the run, not the ordinary flow, launches its members");

    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);
    let f = flow(&h).await;
    let w = wait_of(&f["queue"], REPO, 2);
    assert_eq!((&w["kind"], &w["actor"]), (&json!("runPaused"), &json!("person")), "{w}");
    assert_eq!(w["targets"], json!([{"kind": "run", "id": "run-1", "state": "paused"}]));
}

#[tokio::test]
async fn an_automatic_pick_names_the_issue_the_next_pass_launches() {
    let h = flowing_with(2, "auto");
    issue(&h, TOOLS, 3, &[FLOW], 1);

    let f = flow(&h).await;

    let w = wait_of(&f["queue"], TOOLS, 3);
    assert_eq!((&w["kind"], &w["actor"], &w["hold"]), (&json!("starts"), &json!("planner"), &json!("none")), "{w}");
    assert_eq!(w["targets"], json!([issue_target(TOOLS, 3)]));
    assert!(!w["next"].as_str().unwrap().contains(':'), "no start time is promised: {w}");
}

#[tokio::test]
async fn a_stalled_member_of_a_paused_run_still_waits_on_a_person_to_close_or_relaunch_it() {
    let h = flowing(2);
    issue(&h, REPO, 1, &[LANE], 1);
    result(&h.exec("async () => wf.flow.start({ lane: 'alpha' })").await);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "merged, issue left open"})).await;
    reconcile(&h).await;
    result(&h.exec("async () => wf.flow.pause({ run: 'run-1' })").await);

    let f = flow(&h).await;

    let w = ["queue", "blocked", "skipped"]
        .iter()
        .flat_map(|l| f[*l].as_array().unwrap())
        .find(|i| i["repo"] == REPO && i["number"] == 1)
        .map(|i| &i["wait"])
        .unwrap_or_else(|| panic!("widgets#1 is not listed: {f}"));
    assert_eq!((&w["kind"], &w["actor"]), (&json!("runStalled"), &json!("person")), "{w}");
    assert_eq!(w["targets"], json!([issue_target(REPO, 1), {"kind": "run", "id": "run-1", "state": "paused"}]));
}

mod jira_map {
    use super::*;
    use inspan::fake::jira_issue;
    use inspan::jira::{Fetched, JiraRef, MAX_DESCRIPTION, Reason, Verdict};
    use inspan::jira_map::{Blocked, Claim, EdgeVia, Evidence, JiraMapGraph, Problem};

    const SITE: &str = "jira.acme.example/jira";
    const BASE: &str = "https://jira.acme.example/jira";

    fn jira_h() -> H {
        let cfg = Config::from_value(json!({ "trackers": {
            "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
            "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
        }}));
        H::build(Vec::new(), cfg.unwrap())
    }

    fn at(key: &str) -> JiraRef {
        JiraRef { site: SITE.into(), key: key.into() }
    }

    fn ticket(key: &str, description: Value) -> Value {
        let mut issue = jira_issue(BASE, key, &format!("Ticket {key}"), "To Do", "new");
        issue["fields"]["description"] = description;
        issue
    }

    fn put(h: &H, key: &str, description: &str) {
        h.jira.put(SITE, ticket(key, json!(description)));
    }

    fn related(key: &str) -> Value {
        json!({ "key": key, "fields": { "summary": format!("Ticket {key}"), "status": { "name": "To Do", "statusCategory": { "key": "new" } } } })
    }

    fn link(name: &str, inward: &str, outward: &str, toward: &str, key: &str) -> Value {
        let mut link = json!({ "type": { "name": name, "inward": inward, "outward": outward } });
        link[format!("{toward}Issue")] = related(key);
        link
    }

    fn blocks(toward: &str, key: &str) -> Value {
        link("Blocks", "is blocked by", "blocks", toward, key)
    }

    fn backlinks(h: &H, keys: &[&str]) {
        h.jira.put_backlinks(SITE, "PROJ-1", keys.iter().map(|k| ticket(k, Value::Null)).collect());
    }

    async fn graph(h: &H, raw: &str) -> JiraMapGraph {
        h.app.wf.jira_map_graph(raw, None).await.unwrap()
    }

    fn children(g: &JiraMapGraph) -> Vec<&str> {
        g.children.iter().map(|c| c.key.as_str()).collect()
    }

    fn edges(g: &JiraMapGraph) -> Vec<(&str, &str, Vec<EdgeVia>)> {
        g.edges.iter().map(|e| (e.child.key.as_str(), e.blocker.key.as_str(), e.via.clone())).collect()
    }

    fn problems(g: &JiraMapGraph) -> Vec<(Problem, Option<&str>)> {
        g.diagnostics.iter().map(|d| (d.kind, d.issue.as_ref().map(|i| i.key.as_str()))).collect()
    }

    fn adf(content: Value) -> Value {
        json!({ "type": "doc", "version": 1, "content": content })
    }

    fn para(parts: Value) -> Value {
        json!({ "type": "paragraph", "content": parts })
    }

    fn text(t: &str) -> Value {
        json!({ "type": "text", "text": t })
    }

    fn code(t: &str) -> Value {
        json!({ "type": "text", "text": t, "marks": [{ "type": "code" }] })
    }

    fn item(parts: Value) -> Value {
        json!({ "type": "listItem", "content": [para(parts)] })
    }

    fn bullets(items: Value) -> Value {
        json!({ "type": "bulletList", "content": items })
    }

    #[tokio::test]
    async fn a_jira_map_graph_has_exactly_its_confirmed_children_edges_and_external_blockers() {
        let h = jira_h();
        let mut map = ticket(
            "PROJ-1",
            json!(
                "Map: checkout rewrite. History lives in PROJ-90.

h2. Children
* [PROJ-2|https://jira.acme.example/jira/browse/PROJ-2] Cart API
* PROJ-3 Checkout page
* https://jira.acme.example/jira/browse/PROJ-2
{code}
* PROJ-30
Blocked by: PROJ-31
{code}

h2. Related work
* PROJ-20 shares the cart service
* OPS-5 lives in another project
"
            ),
        );
        map["fields"]["issuelinks"] = json!([link("Relates", "relates to", "relates to", "outward", "PROJ-20")]);
        h.jira.put(SITE, map);
        let mut cart = ticket(
            "PROJ-2",
            json!(
                "Part of [PROJ-1|https://jira.acme.example/jira/browse/PROJ-1]
Blocked by: PROJ-3, OPS-9

{noformat}
## Flow
- Parent: PROJ-1
- Blocked by: PROJ-3, OPS-9
- Track: checkout
- Priority: high
- Touches: `src/cart.rs`, `src/api.rs`
{noformat}

An example from the docs:
```text
Blocked by: PROJ-32
```
"
            ),
        );
        cart["fields"]["issuelinks"] = json!([blocks("inward", "PROJ-3"), blocks("inward", "OPS-9")]);
        h.jira.put(SITE, cart);
        let mut page = ticket("PROJ-3", json!("Part of PROJ-1\n{code:java}\nBlocked by: PROJ-33\n{code}"));
        page["fields"]["issuelinks"] =
            json!([blocks("outward", "PROJ-2"), link("Relates", "relates to", "relates to", "outward", "PROJ-20")]);
        h.jira.put(SITE, page);
        let pay = adf(json!([
            para(json!([text("Part of "), { "type": "inlineCard", "attrs": { "url": format!("{BASE}/browse/PROJ-1") } }])),
            { "type": "codeBlock", "content": [text("Blocked by: PROJ-36\nPart of PROJ-37")] },
            para(json!([text("Mirrors "), code("PROJ-38"), text(" and "), code("Blocked by: PROJ-39")])),
            { "type": "heading", "attrs": { "level": 2 }, "content": [text("Flow")] },
            bullets(json!([
                { "type": "listItem", "content": [para(json!([text("Blocked by:")])), bullets(json!([item(json!([text("PROJ-2")])), item(json!([text("OPS-9")]))]))] },
                item(json!([text("Track: checkout")])),
                item(json!([text("Touches: "), code("src/pay.rs")]))
            ])),
            { "type": "codeBlock", "attrs": { "language": "java" }, "content": [text("Blocked by: PROJ-34\n## Flow\n- Parent: PROJ-35")] },
            { "type": "codeBlock", "content": [text("- Parent: PROJ-1\nBlocked by: PROJ-40")] }
        ]));
        h.jira.put(SITE, ticket("PROJ-4", pay));
        let canonical = adf(json!([
            para(json!([text("Ships the receipts.")])),
            { "type": "codeBlock", "content": [text("## Flow\n- Parent: PROJ-1\n- Blocked by: PROJ-3\n- Priority: low")] }
        ]));
        h.jira.put(SITE, ticket("PROJ-5", canonical));
        let example = adf(json!([
            para(json!([text("See PROJ-1 for the plan.")])),
            { "type": "heading", "attrs": { "level": 2 }, "content": [text("Flow")] },
            { "type": "codeBlock", "content": [text("- Parent: PROJ-1\n- Blocked by: PROJ-2")] }
        ]));
        h.jira.put(SITE, ticket("PROJ-6", example));
        put(&h, "PROJ-11", "Spun off from PROJ-1.\nPart of PROJ-200");
        backlinks(&h, &["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5", "PROJ-6", "PROJ-11"]);

        let g = graph(&h, "PROJ-1").await;
        assert_eq!(
            (g.verdict, g.read.verdict, g.search.as_ref().map(|s| s.verdict)),
            (Verdict::Complete, Verdict::Complete, Some(Verdict::Complete)),
            "{g:#?}"
        );
        assert!(g.complete());
        assert_eq!(children(&g), ["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5"], "{g:#?}");
        assert!(g.diagnostics.is_empty(), "{:#?}", g.diagnostics);
        assert_eq!(
            edges(&g),
            [
                ("PROJ-2", "PROJ-3", vec![EdgeVia::Description, EdgeVia::Link]),
                ("PROJ-4", "PROJ-2", vec![EdgeVia::Description]),
                ("PROJ-5", "PROJ-3", vec![EdgeVia::Description])
            ]
        );
        assert_eq!(g.external.len(), 1, "{:#?}", g.external);
        assert_eq!(
            (g.external[0].key.as_str(), g.external[0].url.as_str()),
            ("OPS-9", "https://jira.acme.example/jira/browse/OPS-9")
        );
        let blocked = |key: &str, via: Vec<EdgeVia>| Blocked { child: at(key), via };
        assert_eq!(
            g.external[0].blocks,
            [
                blocked("PROJ-2", vec![EdgeVia::Description, EdgeVia::Link]),
                blocked("PROJ-4", vec![EdgeVia::Description])
            ]
        );

        let [cart, page, pay, receipts] = &g.children[..] else { unreachable!() };
        assert_eq!((&receipts.confirmed, receipts.priority.as_deref()), (&vec![Claim::Named], Some("low")));
        assert_eq!((&cart.found, &cart.confirmed), (&vec![Evidence::Listed, Evidence::Backlink], &vec![Claim::Named]));
        assert_eq!((&page.found, &pay.found), (&vec![Evidence::Listed, Evidence::Backlink], &vec![Evidence::Backlink]));
        assert_eq!(pay.confirmed, [Claim::Named]);
        assert_eq!((pay.track.as_deref(), &pay.touches), (Some("checkout"), &vec!["src/pay.rs".to_string()]));
        assert_eq!(
            serde_json::to_value(cart).unwrap(),
            json!({
                "site": SITE, "key": "PROJ-2", "url": "https://jira.acme.example/jira/browse/PROJ-2",
                "summary": "Ticket PROJ-2", "status": { "name": "To Do", "category": "new" },
                "found": ["listed", "backlink"], "confirmed": ["named"],
                "read": { "verdict": "complete", "fetchedAt": T0 },
                "track": "checkout", "priority": "high", "touches": ["src/cart.rs", "src/api.rs"]
            })
        );
        let json = serde_json::to_value(&g).unwrap();
        assert_eq!(
            json["edges"][0],
            json!({ "child": { "site": SITE, "key": "PROJ-2" }, "blocker": { "site": SITE, "key": "PROJ-3" }, "via": ["description", "link"] })
        );
        let views: Vec<String> = h.jira.calls().into_iter().filter(|c| !c.contains(" search ")).collect();
        for key in ["PROJ-20", "OPS-5", "PROJ-30", "PROJ-90"] {
            assert!(!views.iter().any(|c| c.contains(&format!(" {key} "))), "{key} is not a candidate: {views:?}");
        }

        let by_url = graph(&h, &format!("{BASE}/browse/PROJ-1")).await;
        assert_eq!((children(&by_url), &by_url.edges), (children(&g), &g.edges), "a browse URL keeps its context path");
        assert_eq!(by_url.url.as_deref(), Some("https://jira.acme.example/jira/browse/PROJ-1"));
    }

    #[tokio::test]
    async fn a_jira_map_graph_reports_every_problem_it_finds() {
        let h = jira_h();
        put(
            &h,
            "PROJ-1",
            "Blocked by: PROJ-1

h2. Children
* PROJ-1
* PROJ-5
* PROJ-6
* PROJ-7
* PROJ-8
* [PROJ-9|https://jira.acme.example/jira/browse/PROJ-10]
",
        );
        put(&h, "PROJ-5", "Part of PROJ-200");
        put(&h, "PROJ-6", "Nothing names a parent here.");
        let mut partial = ticket("PROJ-8", json!("Part of PROJ-1"));
        partial["fields"].as_object_mut().unwrap().remove("status");
        h.jira.put(SITE, partial);
        put(&h, "PROJ-12", "Part of PROJ-1\nPart of PROJ-300");
        put(&h, "PROJ-13", "Part of PROJ-1\nBlocked by: PROJ-13\n\nh2. Children\n* PROJ-13");
        put(&h, "PROJ-14", "Part of PROJ-1\nBlocked by: PROJ-15");
        put(&h, "PROJ-15", "Part of PROJ-1\nBlocked by: PROJ-14");
        put(&h, "PROJ-16", "Part of PROJ-1\nBlocked by: [PROJ-17|https://jira.acme.example/jira/browse/PROJ-18]");
        h.jira.answer(SITE, "PROJ-19", Fetched::Cut);
        let cut = format!("{}\nPart of PROJ-123", "a".repeat(MAX_DESCRIPTION - 15));
        put(&h, "PROJ-20", &cut);
        put(&h, "PROJ-21", "Part of [PROJ-1|https://jira.acme.example/jira/browse/PROJ-9]");
        backlinks(&h, &["PROJ-12", "PROJ-13", "PROJ-14", "PROJ-15", "PROJ-16", "PROJ-19", "PROJ-20", "PROJ-21"]);

        let g = graph(&h, "PROJ-1").await;
        assert_eq!(g.verdict, Verdict::Partial, "unreadable children leave the graph partial: {g:#?}");
        assert_eq!(children(&g), ["PROJ-8", "PROJ-12", "PROJ-13", "PROJ-14", "PROJ-15", "PROJ-16"], "{g:#?}");
        assert_eq!(
            edges(&g),
            [("PROJ-14", "PROJ-15", vec![EdgeVia::Description]), ("PROJ-15", "PROJ-14", vec![EdgeVia::Description])]
        );
        assert!(g.external.is_empty(), "{:#?}", g.external);
        assert_eq!(
            problems(&g),
            [
                (Problem::SelfLink, Some("PROJ-1")),
                (Problem::SelfLink, Some("PROJ-1")),
                (Problem::Ambiguous, Some("PROJ-1")),
                (Problem::ContradictoryParents, Some("PROJ-5")),
                (Problem::Unconfirmed, Some("PROJ-6")),
                (Problem::Unreadable, Some("PROJ-7")),
                (Problem::Unreadable, Some("PROJ-8")),
                (Problem::ContradictoryParents, Some("PROJ-12")),
                (Problem::SelfLink, Some("PROJ-13")),
                (Problem::SelfLink, Some("PROJ-13")),
                (Problem::Ambiguous, Some("PROJ-16")),
                (Problem::Unreadable, Some("PROJ-19")),
                (Problem::Unreadable, Some("PROJ-20")),
                (Problem::Ambiguous, Some("PROJ-21")),
                (Problem::Cycle, None),
            ],
            "{:#?}",
            g.diagnostics
        );
        let d = |n: usize| &g.diagnostics[n];
        assert_eq!(
            (d(0).detail.as_str(), d(1).detail.as_str()),
            ("PROJ-1 names itself as its own blocker", "PROJ-1 names itself as its own child")
        );
        assert_eq!(d(2).text.as_deref(), Some("[PROJ-9|https://jira.acme.example/jira/browse/PROJ-10]"));
        assert_eq!(d(3).refs, [at("PROJ-200")]);
        assert!(d(5).detail.contains("HTTP 404"), "{:?}", d(5));
        assert!(d(6).detail.contains("status out"), "{:?}", d(6));
        assert_eq!(d(7).refs, [at("PROJ-1"), at("PROJ-300")]);
        assert_eq!(
            (d(8).detail.as_str(), d(9).detail.as_str()),
            ("PROJ-13 names itself as its own blocker", "PROJ-13 names itself as its own child")
        );
        assert!(d(11).detail.contains("cut short"), "{:?}", d(11));
        assert!(d(12).detail.contains("description cut short"), "a cut key confirms nothing: {:?}", d(12));
        assert_eq!(d(13).text.as_deref(), Some("[PROJ-1|https://jira.acme.example/jira/browse/PROJ-9]"));
        assert_eq!(d(14).refs, [at("PROJ-14"), at("PROJ-15")]);
        assert_eq!(d(14).detail, "dependency cycle: PROJ-14 -> PROJ-15 -> PROJ-14");
        let json = serde_json::to_value(d(1)).unwrap();
        assert_eq!(
            json,
            json!({ "kind": "selfLink", "issue": { "site": SITE, "key": "PROJ-1" }, "detail": "PROJ-1 names itself as its own child" })
        );
    }

    #[tokio::test]
    async fn native_subtasks_and_parent_links_join_a_jira_map() {
        let h = jira_h();
        let mut map = ticket("PROJ-1", Value::Null);
        map["fields"]["subtasks"] = json!([related("PROJ-2"), related("PROJ-6")]);
        map["fields"]["issuelinks"] = json!([
            link("Hierarchy", "is child of", "is parent of", "outward", "PROJ-3"),
            link("Relates", "relates to", "relates to", "outward", "PROJ-4"),
            blocks("outward", "PROJ-1")
        ]);
        h.jira.put(SITE, map);
        let mut sub = ticket("PROJ-2", Value::Null);
        sub["fields"]["parent"] = related("PROJ-1");
        sub["fields"]["subtasks"] = json!([related("PROJ-2")]);
        h.jira.put(SITE, sub);
        let mut linked = ticket("PROJ-3", Value::Null);
        linked["fields"]["issuelinks"] =
            json!([link("Hierarchy", "is child of", "is parent of", "inward", "PROJ-1"), blocks("inward", "PROJ-2")]);
        h.jira.put(SITE, linked);
        let mut in_epic = ticket("PROJ-5", json!("Part of PROJ-1"));
        in_epic["fields"]["parent"] = related("PROJ-50");
        h.jira.put(SITE, in_epic);
        let mut moved = ticket("PROJ-6", json!("Part of PROJ-1"));
        moved["fields"]["parent"] = related("PROJ-60");
        h.jira.put(SITE, moved);
        put(&h, "PROJ-7", "Part of PROJ-7, after PROJ-1");
        let mut own_child = ticket("PROJ-8", json!("after PROJ-1"));
        own_child["fields"]["issuelinks"] =
            json!([link("Hierarchy", "is child of", "is parent of", "inward", "PROJ-8"), blocks("inward", "PROJ-8")]);
        h.jira.put(SITE, own_child);
        backlinks(&h, &["PROJ-5", "PROJ-7", "PROJ-8"]);

        let g = graph(&h, "PROJ-1").await;
        assert_eq!(
            (g.verdict, children(&g)),
            (Verdict::Complete, vec!["PROJ-2", "PROJ-6", "PROJ-3", "PROJ-5"]),
            "{g:#?}"
        );
        let found: Vec<_> = g.children.iter().map(|c| (c.found.clone(), c.confirmed.clone())).collect();
        assert_eq!(
            found,
            [
                (vec![Evidence::Subtask], vec![Claim::Parent]),
                (vec![Evidence::Subtask], vec![Claim::Named]),
                (vec![Evidence::Link], vec![Claim::Link]),
                (vec![Evidence::Backlink], vec![Claim::Named])
            ]
        );
        assert_eq!(edges(&g), [("PROJ-3", "PROJ-2", vec![EdgeVia::Link])]);
        assert_eq!(
            problems(&g),
            [
                (Problem::SelfLink, Some("PROJ-1")),
                (Problem::SelfLink, Some("PROJ-2")),
                (Problem::ContradictoryParents, Some("PROJ-6")),
                (Problem::SelfLink, Some("PROJ-7")),
                (Problem::SelfLink, Some("PROJ-8"))
            ],
            "a subtask whose own parent is another issue contradicts the map, an epic over a backlink child does not: {:#?}",
            g.diagnostics
        );
        let details: Vec<&str> = g.diagnostics.iter().map(|d| d.detail.as_str()).collect();
        assert_eq!(
            [details[0], details[1], details[3], details[4]],
            [
                "PROJ-1 names itself as its own blocker",
                "PROJ-2 names itself as its own child",
                "PROJ-7 names itself as its own parent",
                "PROJ-8 names itself as its own parent"
            ],
            "the map's own links count, and a search candidate's self parent shows though it never joins"
        );
        assert_eq!(g.diagnostics[2].refs, [at("PROJ-1"), at("PROJ-60")]);
        assert!(!h.jira.calls().iter().any(|c| c.contains(" PROJ-4 ")), "a related link is never a candidate");
    }

    #[tokio::test]
    async fn a_jira_map_graph_follows_every_search_page_and_carries_its_verdicts() {
        let h = jira_h();
        put(&h, "PROJ-1", "h2. Children\n* PROJ-2");
        let keys = ["PROJ-2", "PROJ-3", "PROJ-4", "PROJ-5", "PROJ-6", "PROJ-7"];
        for key in keys {
            put(&h, key, "Part of PROJ-1");
        }
        backlinks(&h, &keys);
        h.jira.serve_pages_of(SITE, 2);
        let g = graph(&h, "PROJ-1").await;
        assert_eq!((g.verdict, children(&g)), (Verdict::Complete, keys.to_vec()), "{g:#?}");
        let searches = h.jira.calls().into_iter().filter(|c| c.contains(" search ")).count();
        assert_eq!(searches, 4, "three pages of two, then the empty page that ends the search");

        h.jira.answer_page(SITE, Some("PROJ-5"), Fetched::Status(500));
        let broken = graph(&h, "PROJ-1").await;
        let search = broken.search.as_ref().unwrap();
        assert_eq!((search.verdict, search.reason), (Verdict::Partial, Some(Reason::Unreachable)), "{broken:#?}");
        assert_eq!((broken.verdict, children(&broken)), (Verdict::Partial, keys[..4].to_vec()));
        assert!(!broken.complete(), "a search that broke off is never read as no more children");

        h.jira.answer_page(SITE, None, Fetched::Status(403));
        let denied = graph(&h, "PROJ-1").await;
        let search = denied.search.as_ref().unwrap();
        assert_eq!((search.verdict, search.reason), (Verdict::Inaccessible, Some(Reason::Denied)), "{denied:#?}");
        assert_eq!((denied.verdict, children(&denied)), (Verdict::Partial, vec!["PROJ-2"]));

        h.jira.forget_page_answers(SITE);
        h.jira.set_down(SITE, true);
        let down = graph(&h, "PROJ-1").await;
        assert_eq!((down.read.verdict, down.search.as_ref().unwrap().verdict), (Verdict::Stale, Verdict::Inaccessible));
        assert_eq!((down.verdict, children(&down)), (Verdict::Partial, vec!["PROJ-2"]), "{down:#?}");
        assert_eq!(down.children[0].read.verdict, Verdict::Stale);
        h.jira.set_down(SITE, false);

        let before = h.jira.calls().len();
        let missing = graph(&h, "PROJ-99").await;
        assert_eq!(
            (missing.verdict, missing.read.reason, missing.search.is_none()),
            (Verdict::Inaccessible, Some(Reason::Missing), true)
        );
        assert!(missing.children.is_empty() && missing.diagnostics.is_empty());
        assert_eq!(h.jira.calls().len(), before + 1, "a map it can't read is not searched");
    }

    #[tokio::test]
    async fn a_stale_read_keeps_the_gaps_it_was_cut_with() {
        let h = jira_h();
        let cut = format!("Part of PROJ-1\n{}", "a".repeat(MAX_DESCRIPTION));
        put(&h, "PROJ-1", "h2. Children\n* PROJ-2");
        put(&h, "PROJ-2", &cut);
        backlinks(&h, &[]);
        let unreadable = |g: &JiraMapGraph| {
            g.diagnostics.iter().filter(|d| d.kind == Problem::Unreadable).map(|d| d.detail.clone()).collect::<Vec<_>>()
        };
        let fresh = graph(&h, "PROJ-1").await;
        assert_eq!((fresh.verdict, children(&fresh)), (Verdict::Partial, vec!["PROJ-2"]), "{fresh:#?}");
        assert_eq!(unreadable(&fresh).len(), 1, "{fresh:#?}");

        h.jira.set_down(SITE, true);
        let down = graph(&h, "PROJ-1").await;
        assert_eq!((down.read.verdict, down.children[0].read.verdict), (Verdict::Stale, Verdict::Stale), "{down:#?}");
        assert_eq!((down.verdict, children(&down)), (Verdict::Partial, vec!["PROJ-2"]));
        assert_eq!(unreadable(&down), ["PROJ-2 could not be read in full: Jira's answer left description cut short"]);
    }
}

mod idle_slots {
    use super::*;

    const LIMIT: i64 = 60;

    fn releasing(limit: Option<i64>) -> H {
        let mut cfg = json!({
            "maxTicketsTotal": 4,
            "maxActiveWork": 2,
            "flow": {"repos": [REPO, TOOLS], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "ask"},
        });
        if let Some(limit) = limit {
            cfg["flow"]["idleReleaseMinutes"] = json!(limit);
        }
        let h = H::build(Vec::new(), Config::from_value(cfg).unwrap());
        h.github.add_repo(REPO);
        h.github.add_repo(TOOLS);
        h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
        h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
        for n in 1..=3 {
            issue(&h, REPO, n, &[FLOW], n as u32);
        }
        h
    }

    async fn two_tickets(limit: Option<i64>) -> H {
        let h = releasing(limit);
        ticket(&h, "mcp:t1", "widgets#1").await;
        ticket(&h, "mcp:t2", "widgets#2").await;
        h
    }

    fn stop(h: &H, thread: &str, minutes: i64) {
        h.fake.update(thread, json!({"status": "idle", "updatedAt": at(minutes)}));
    }

    async fn assert_slots(h: &H, flow_used: u64, active: u64, why: &str) -> Value {
        let f = assert_flow_used(h, flow_used, why).await;
        assert_eq!(f["capacity"]["execution"]["used"], active, "{why}: {f}");
        assert_eq!(active_used(h), active, "{why}: {}", capacity(h));
        f
    }

    fn slots_of(h: &H, label: &str) -> Value {
        let tree = h.app.wf.snapshot().unwrap()["tree"].clone();
        tree.as_array().unwrap().iter().find(|t| t["label"] == label).unwrap()["activeSlots"].clone()
    }

    #[tokio::test]
    async fn an_idle_ticket_frees_both_slots_by_the_next_check_and_takes_them_back_when_it_runs() {
        let h = two_tickets(Some(LIMIT)).await;
        stop(&h, "mcp:t1", 0);

        h.tick(LIMIT - 1).await;
        reconcile(&h).await;
        assert_slots(&h, 2, 2, "one minute short of the limit").await;
        assert!(flow_cards(&h).is_empty());

        h.tick(LIMIT).await;
        reconcile(&h).await;
        assert_eq!(labels(&json!(flow_cards(&h))), ["widgets#3"], "the check offers the freed slot");
        let f = assert_slots(&h, 1, 1, "the limit has passed").await;
        assert_eq!(uncounted(&f), [left_out("widgets#1", "idle"), counts("widgets#2")]);
        assert_eq!((slots_of(&h, "widgets#1"), slots_of(&h, "widgets#2")), (json!(0), json!(1)));
        assert_eq!(f["capacity"]["tickets"]["used"], 2, "an idle ticket is still open: {f}");
        assert_eq!(labels(&f["queue"]), ["widgets#3"], "its issue stays out of the queue: {f}");

        h.fake.update("mcp:t1", json!({"status": "running", "updatedAt": at(LIMIT + 1)}));
        h.tick(LIMIT + 1).await;
        let f = assert_slots(&h, 2, 2, "it runs again").await;
        assert_eq!(uncounted(&f), [counts("widgets#1"), counts("widgets#2")]);
        assert_eq!(f["free"], 0);
    }

    #[tokio::test]
    async fn a_ticket_that_comes_back_past_the_limits_keeps_running() {
        let h = two_tickets(Some(LIMIT)).await;
        stop(&h, "mcp:t1", 0);
        h.tick(LIMIT).await;
        reconcile(&h).await;
        let card = flow_cards(&h)[0]["id"].as_str().unwrap().to_string();
        h.app.wf.answer(&card, "launch").await.unwrap();

        h.fake.update("mcp:t1", json!({"status": "running", "updatedAt": at(LIMIT + 1)}));
        h.tick(LIMIT + 1).await;

        let f = assert_slots(&h, 3, 3, "all three hold slots").await;
        assert_eq!(f["free"], 0, "{f}");
        assert_eq!(h.fake.thread("mcp:t1").unwrap()["status"], "running");
    }

    #[tokio::test]
    async fn a_ticket_waiting_on_a_person_frees_its_slots_after_the_same_limit() {
        for waiting in [
            json!({"status": "idle", "updatedAt": at(0)}),
            json!({"status": "waiting", "pendingRequestCount": 1, "updatedAt": at(0)}),
        ] {
            let h = two_tickets(Some(LIMIT)).await;
            let ask = json!({"kind": "gate", "gate": "merge", "body": "**ACTION NEEDED:** reply \"merge\""});
            h.wf("mcp:t1", "send", ask).await;
            h.fake.update("mcp:t1", waiting.clone());

            h.tick(LIMIT - 1).await;
            assert_slots(&h, 2, 2, &format!("{waiting} is short of the limit")).await;
            h.tick(LIMIT).await;

            let f = assert_slots(&h, 1, 1, &format!("{waiting} has waited long enough")).await;
            assert_eq!(uncounted(&f)[0], left_out("widgets#1", "idle"));
        }
    }

    #[tokio::test]
    async fn zero_never_releases_and_unset_means_two_hours() {
        for (limit, last, released) in [(Some(0), 600, false), (None, 119, false), (None, 120, true)] {
            let h = two_tickets(limit).await;
            stop(&h, "mcp:t1", 0);
            stop(&h, "mcp:t2", 0);

            h.tick(last).await;

            let used = if released { 0 } else { 2 };
            assert_slots(&h, used, used, &format!("{limit:?} at {last} minutes")).await;
        }
    }

    #[tokio::test]
    async fn the_capacity_names_the_idle_limit_the_waits_use() {
        for (limit, minutes, frees) in [
            (Some(0), 0, "finishes or is paused:"),
            (Some(1), 1, "finishes, is paused or stays idle for 1 minute:"),
            (None, 120, "finishes, is paused or stays idle for 120 minutes:"),
        ] {
            let h = two_tickets(limit).await;

            let f = flow(&h).await;

            assert_eq!(f["capacity"]["idleReleaseMinutes"], minutes, "{limit:?}: {f}");
            let next = f["queue"][0]["wait"]["next"].as_str().unwrap();
            assert!(next.contains(frees), "{limit:?}: {next}");
            assert_eq!(graph(&h).await["capacity"], f["capacity"], "{limit:?}");
        }
    }

    #[tokio::test]
    async fn an_idle_tickets_open_workers_must_be_idle_too() {
        let h = two_tickets(Some(LIMIT)).await;
        worker(&h, "mcp:t1", "mcp:w1").await;
        worker(&h, "mcp:t1", "mcp:w2").await;
        worker(&h, "mcp:w2", "mcp:w3").await;
        for thread in ["mcp:t1", "mcp:w1", "mcp:w2"] {
            stop(&h, thread, 0);
        }

        h.tick(LIMIT).await;
        assert_slots(&h, 2, 3, "a thread two links down still runs").await;

        stop(&h, "mcp:w3", LIMIT);
        h.tick(2 * LIMIT - 1).await;
        assert_slots(&h, 2, 3, "it stopped less than an hour ago").await;

        h.tick(2 * LIMIT).await;
        let f = assert_slots(&h, 1, 1, "all four threads have been idle for an hour").await;
        assert_eq!(uncounted(&f)[0], left_out("widgets#1", "idle"));

        h.fake.update("mcp:w1", json!({"status": "running", "updatedAt": at(2 * LIMIT + 1)}));
        h.tick(2 * LIMIT + 1).await;
        assert_slots(&h, 2, 3, "one worker running takes the ticket's slots back").await;
    }

    #[tokio::test]
    async fn a_closed_worker_does_not_hold_its_tickets_slots() {
        let h = two_tickets(Some(LIMIT)).await;
        worker(&h, "mcp:t1", "mcp:w1").await;
        h.wf("mcp:w1", "send", json!({"kind": "handoff", "body": "merged"})).await;
        stop(&h, "mcp:t1", 0);

        h.tick(LIMIT).await;

        assert_slots(&h, 1, 1, "the worker's link has closed").await;
    }

    #[tokio::test]
    async fn a_worker_still_launching_keeps_its_tickets_slots() {
        let h = two_tickets(Some(LIMIT)).await;
        stop(&h, "mcp:t1", 0);
        let opened = h.wf("mcp:t1", "openChild", json!({"role": "worker", "label": "widgets#1 PR 1"})).await;
        assert!(opened["brief"].is_string(), "{opened}");

        h.tick(LIMIT).await;

        assert_slots(&h, 2, 2, "the worker has not joined").await;
    }

    #[tokio::test]
    async fn a_thread_wait_or_a_background_task_keeps_the_slots_and_starts_the_limit_again() {
        for (waits, done) in [
            (json!({"blockedOnThreadWait": true}), json!({"blockedOnThreadWait": false})),
            (json!({"pendingBackgroundTasks": [{"id": "b1"}]}), json!({"pendingBackgroundTasks": []})),
        ] {
            let h = two_tickets(Some(LIMIT)).await;
            stop(&h, "mcp:t1", 0);
            h.fake.update("mcp:t1", waits.clone());
            h.tick(3 * LIMIT).await;
            assert_slots(&h, 2, 2, &format!("{waits}")).await;

            h.fake.update("mcp:t1", done);
            h.tick(3 * LIMIT + 1).await;
            assert_slots(&h, 2, 2, &format!("{waits} has just ended")).await;
            h.tick(4 * LIMIT).await;
            assert_slots(&h, 2, 2, &format!("{waits} ended less than an hour ago")).await;
            h.tick(4 * LIMIT + 1).await;
            assert_slots(&h, 1, 1, &format!("{waits} ended an hour ago")).await;
        }
    }

    #[tokio::test]
    async fn a_stale_read_keeps_the_slots_until_a_read_succeeds() {
        let h = two_tickets(Some(LIMIT)).await;
        stop(&h, "mcp:t1", 0);
        h.tick(LIMIT).await;
        assert_slots(&h, 1, 1, "the read says idle").await;

        h.fake.fault(Rule::on("t3_thread_read").target("mcp:t1").fail(Failure::down("T3 is restarting")));
        h.tick(LIMIT + 1).await;
        assert_slots(&h, 2, 2, "the last read failed").await;

        h.fake.clear_faults();
        h.tick(LIMIT + 2).await;
        assert_slots(&h, 1, 1, "a read says idle again").await;
    }

    #[tokio::test]
    async fn a_read_the_watcher_has_not_refreshed_keeps_the_slots() {
        let h = two_tickets(Some(LIMIT)).await;
        stop(&h, "mcp:t1", 0);
        h.tick(LIMIT).await;
        h.clock.set(&at(LIMIT + 3));
        assert_slots(&h, 1, 1, "three passes is a normal gap").await;

        h.clock.set(&at(LIMIT + 4));

        assert_slots(&h, 2, 2, "the watcher has stopped").await;
    }

    #[tokio::test]
    async fn an_unread_thread_keeps_its_slots_after_a_restart() {
        let mut h = two_tickets(Some(LIMIT)).await;
        stop(&h, "mcp:t1", 0);
        h.tick(LIMIT).await;
        assert_slots(&h, 1, 1, "the read says idle").await;

        h.reopen();

        assert_slots(&h, 2, 2, "nothing has been read since the restart").await;
        h.tick(LIMIT + 1).await;
        assert_slots(&h, 1, 1, "the first pass reads it").await;
    }

    #[tokio::test]
    async fn the_end_of_the_last_run_counts_not_a_later_change_to_the_thread() {
        let h = two_tickets(Some(LIMIT)).await;
        let ended = |run: u64, at: String| json!({"runId": format!("run:mcp:t1:{run}"), "completedAt": at});
        stop(&h, "mcp:t1", LIMIT - 1);
        h.fake.set_runs("mcp:t1", vec![ended(1, at(0))]);
        h.tick(LIMIT).await;
        assert_slots(&h, 1, 1, "its last run ended an hour ago").await;

        h.fake.update("mcp:t1", json!({"latestRunId": "run:mcp:t1:2"}));
        h.tick(LIMIT + 1).await;
        assert_slots(&h, 2, 2, "the run it names is not listed, so updatedAt counts").await;

        h.fake.set_runs("mcp:t1", vec![ended(2, at(LIMIT)), ended(1, at(0))]);
        h.tick(2 * LIMIT - 1).await;
        assert_slots(&h, 2, 2, "the second run ended less than an hour ago").await;
        h.tick(2 * LIMIT).await;
        assert_slots(&h, 1, 1, "and now an hour ago").await;
    }

    #[tokio::test]
    async fn a_thread_with_no_time_to_go_by_keeps_its_slots() {
        for unknown in [json!({"updatedAt": null}), json!({"updatedAt": "yesterday"})] {
            let h = two_tickets(Some(LIMIT)).await;
            stop(&h, "mcp:t1", 0);
            h.fake.update("mcp:t1", unknown.clone());

            h.tick(600).await;

            assert_slots(&h, 2, 2, &format!("{unknown}")).await;
        }
    }

    #[tokio::test]
    async fn a_paused_ticket_reads_paused_and_one_outside_the_flow_frees_only_its_execution_slot() {
        let h = two_tickets(Some(LIMIT)).await;
        ticket(&h, "mcp:t8", "gadgets#8").await;
        for thread in ["mcp:t1", "mcp:t8"] {
            stop(&h, thread, 0);
        }
        h.wf("mcp:t1", "pause", json!({})).await;
        h.tick(LIMIT - 1).await;
        assert_slots(&h, 1, 2, "widgets#1 is paused").await;

        h.tick(LIMIT).await;

        let f = assert_slots(&h, 1, 1, "gadgets#8 is idle").await;
        assert_eq!(uncounted(&f)[0], left_out("widgets#1", "paused"));
    }

    #[tokio::test]
    async fn an_idle_ticket_the_flow_cannot_place_takes_no_flow_slot() {
        let cfg = json!({"flow": {"maxTickets": 1, "launch": "auto", "idleReleaseMinutes": LIMIT}});
        let h = H::build(Vec::new(), Config::from_value(cfg).unwrap());
        h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-tools", "/src/tools")]);
        h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
        h.remotes.set("/src/tools", "git@github.com:acme/tools.git");
        issue(&h, TOOLS, 2, &[], 1);
        let mut th = inspan::fake::thread("mcp:u1", "running", T0);
        th["projectId"] = json!("p-widgets");
        h.fake.put(th);
        h.wf("mcp:u1", "join", json!({"parent": BOARD, "label": "cleanup", "role": "ticket"})).await;
        assert_slots(&h, 1, 1, "its project's repo cannot be read").await;
        stop(&h, "mcp:u1", 0);

        h.tick(LIMIT).await;

        assert_slots(&h, 0, 0, "idle").await;
    }

    #[tokio::test]
    async fn the_open_ticket_cap_still_counts_idle_tickets() {
        let cfg = json!({"maxTicketsTotal": 2, "flow": {
            "repos": [REPO], "optIn": {"label": FLOW}, "maxTickets": 2, "launch": "auto", "idleReleaseMinutes": LIMIT,
        }});
        let h = H::build(Vec::new(), Config::from_value(cfg).unwrap());
        h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
        h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
        for n in 1..=3 {
            issue(&h, REPO, n, &[FLOW], n as u32);
        }
        for n in 1..=2 {
            ticket(&h, &format!("mcp:t{n}"), &format!("widgets#{n}")).await;
            stop(&h, &format!("mcp:t{n}"), 0);
        }

        h.tick(LIMIT).await;
        reconcile(&h).await;

        let f = assert_slots(&h, 0, 0, "both are idle").await;
        assert_eq!((&f["free"], &f["capacity"]["heldBy"]), (&json!(0), &json!("tickets")), "{f}");
        assert!(h.fake.launched().is_empty());
        let refused = err_text(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3' })").await).to_string();
        assert!(refused.contains("maxTicketsTotal"), "{refused}");
    }

    #[tokio::test]
    async fn a_flow_runs_own_slots_still_count_an_idle_member() {
        let cfg = json!({"maxTicketsTotal": 8, "flow": {
            "repos": [REPO], "maxTickets": 4, "launch": "ask", "idleReleaseMinutes": LIMIT,
        }});
        let h = H::build(Vec::new(), Config::from_value(cfg).unwrap());
        h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
        h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
        issue(&h, REPO, 10, &[], 1);
        for n in [11, 12] {
            issue(&h, REPO, n, &[], n as u32);
            h.github.set_parent(REPO, n, (REPO, 10));
        }
        let started = result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10', slots: 1 })").await);
        let member = join_launched(&h, 11).await;
        stop(&h, &member, 0);

        h.tick(LIMIT).await;
        reconcile(&h).await;

        let f = assert_slots(&h, 0, 0, "the member is idle").await;
        assert_eq!(uncounted(&f), [left_out("widgets#11", "idle")]);
        assert_eq!(h.fake.launched().len(), 1, "the run's one slot is taken: {started}");
        assert_eq!(f["runs"][0]["members"][1]["why"], "Waits for a free run slot", "{f}");
    }

    #[tokio::test]
    async fn waits_name_the_idle_limit_as_a_way_to_free_a_slot() {
        let full = |h: H| async move { flow(&h).await["queue"][0]["wait"]["next"].as_str().unwrap().to_string() };

        assert_eq!(
            full(two_tickets(Some(LIMIT)).await).await,
            "a flow ticket finishes, is paused or stays idle for 60 minutes: 2 of 2 flow slots are in use"
        );
        assert_eq!(
            full(two_tickets(Some(1)).await).await,
            "a flow ticket finishes, is paused or stays idle for 1 minute: 2 of 2 flow slots are in use"
        );
        assert_eq!(
            full(two_tickets(Some(0)).await).await,
            "a flow ticket finishes or is paused: 2 of 2 flow slots are in use"
        );

        let h = releasing(Some(LIMIT));
        ticket(&h, "mcp:t8", "gadgets#8").await;
        ticket(&h, "mcp:t9", "gadgets#9").await;
        assert_eq!(
            full(h).await,
            "a worker or ticket anywhere on the board finishes or is paused, or a ticket stays idle for 60 minutes: \
             the execution slots (maxActiveWork) are full"
        );
    }
}
