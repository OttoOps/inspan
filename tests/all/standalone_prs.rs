use crate::common::*;
use inspan::board::{BOARD, Card};
use inspan::fake::{
    Failure, Gate, Rule, base_ref, check_run, github_pr, project, pull_request, review_threads, thread as thread_json,
};
use serde_json::{Value, json};

const SOLO: &str = "mcp:solo";
const REPO: &str = "acme/widgets";
const URL: &str = "https://github.com/acme/widgets/pull/7";
const ISSUE: &str = "https://github.com/acme/widgets/issues/41";
const HEAD: &str = "1111111111111111111111111111111111111111";
const MERGED: &str = "3333333333333333333333333333333333333333";

fn watched(h: &H, repos: &[&str]) {
    let projects = repos.iter().map(|r| project(&format!("p:{r}"), &format!("/src/{r}"))).collect();
    h.fake.set_projects(projects);
    for r in repos {
        h.remotes.set(&format!("/src/{r}"), &format!("git@github.com:{r}.git"));
    }
}

fn authored(head: &str, merge_state: &str, login: &str, kind: &str) -> Value {
    let mut pr = github_pr(head, merge_state, false);
    pr["title"] = json!("ci: split the gate by event");
    pr["author"] = json!({"__typename": kind, "login": login});
    pr
}

fn loose(h: &H) -> Vec<Value> {
    h.app.wf.snapshot().unwrap()["loosePrs"].as_array().unwrap().clone()
}

async fn board_pass(h: &H, minutes: i64) {
    h.clock.set(&at(minutes));
    h.app.wf.board_tick().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
}

fn reads_of(h: &H, op: &str) -> usize {
    h.github.operations().iter().filter(|o| *o == op).count()
}

fn loose_cards(h: &H) -> Vec<Card> {
    pr_cards(h).into_iter().filter(|c| c.pr.as_ref().is_some_and(|p| p.loose.is_some())).collect()
}

fn pr_cards(h: &H) -> Vec<Card> {
    h.app.wf.cards().unwrap().into_iter().filter(|c| c.kind == "report" && c.text.contains("acme/widgets#7")).collect()
}

#[tokio::test]
async fn stalled_closing_and_standalone_reads_each_get_one_minute() {
    let h = H::new();
    watched(&h, &[REPO]);
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    let closing = Gate::new();
    let standalone = Gate::new();
    h.github.fault(Rule::on("closingPrs").gate(&closing));
    h.github.fault(Rule::on("openPrs").gate(&standalone));
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    let pass = tokio::time::timeout(std::time::Duration::from_secs(125), h.app.wf.reconcile()).await.unwrap();
    let err = format!("{:#}", pass.unwrap_err());
    assert!(err.contains("pull requests that close board issues: GitHub gave no answer in 60s"), "{err}");
    assert!(err.contains("standalone pull requests: GitHub gave no answer in 60s"), "{err}");
    assert!(start.elapsed().as_secs() >= 120);
}

#[tokio::test]
async fn an_open_pr_the_board_user_opened_with_no_issue_shows_standalone_with_its_conflict() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    let pr = &prs[0];
    assert_eq!(pr["url"], URL);
    assert_eq!(pr["number"], 7);
    assert_eq!(pr["source"], "standalone");
    assert_eq!(pr["title"], "ci: split the gate by event");
    assert_eq!(pr["thread"], Value::Null);
    assert_eq!(pr["issue"], Value::Null);
    assert_eq!(pr["issueRef"], Value::Null);
    assert_eq!(pr["readiness"]["mergeStateStatus"], "DIRTY");
    assert_eq!(pr["verdict"], "conflict");
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].ticket, None, "no ticket works it, so the card is the board's");
    assert!(cards[0].text.starts_with("acme/widgets#7 conflicts with its base branch at 1111111"), "{}", cards[0].text);

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MERGED}, "mergedAt": at(4), "closedAt": at(4)}),
    );
    board_pass(&h, 10).await;
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_standalone_pr_with_review_threads_holding_its_merge_raises_its_card() {
    let h = H::new();
    watched(&h, &[REPO]);
    let mut pr = authored(HEAD, "BLOCKED", "board-user", "User");
    pr["baseRef"] = base_ref(false, true);
    pr["reviewThreads"] = review_threads(&[false]);
    h.github.set_pr(REPO, 7, pr);

    board_pass(&h, 1).await;

    let cards = loose_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(
        cards[0].text.starts_with("acme/widgets#7 has unresolved review threads that block its merge"),
        "{}",
        cards[0].text
    );

    h.github.update_pr(REPO, 7, json!({"reviewThreads": review_threads(&[true])}));
    board_pass(&h, 10).await;
    assert!(loose_cards(&h).is_empty(), "{:?}", loose_cards(&h));
}

#[tokio::test]
async fn a_standalone_pr_with_a_failing_check_raises_its_card() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "UNSTABLE", "board-user", "User"));
    h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE")]));

    board_pass(&h, 1).await;

    assert_eq!(loose(&h)[0]["verdict"], "checksFailing");
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].text.starts_with("acme/widgets#7 fails a check that counts"), "{}", cards[0].text);
}

#[tokio::test]
async fn only_the_board_users_and_its_app_bots_prs_count() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_viewer("Paul");
    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "paul", "User"));
    h.github.set_pr(REPO, 8, authored(HEAD, "CLEAN", "someone-else", "User"));
    h.github.set_pr(REPO, 9, authored(HEAD, "CLEAN", "paul", "Bot"));
    h.github.set_pr(REPO, 10, github_pr(HEAD, "CLEAN", false));

    board_pass(&h, 1).await;

    let numbers: Vec<u64> = loose(&h).iter().filter_map(|p| p["number"].as_u64()).collect();
    assert_eq!(numbers, [7], "a bot named like the user is not the user, and no App is set");
    assert_eq!(reads_of(&h, "viewer"), 1);
    board_pass(&h, 10).await;
    assert_eq!(reads_of(&h, "viewer"), 1, "the viewer is read once and kept");
}

#[tokio::test]
async fn no_standalone_read_runs_without_a_watched_repo() {
    let h = H::new();
    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "board-user", "User"));

    board_pass(&h, 1).await;

    assert_eq!(reads_of(&h, "openPrs") + reads_of(&h, "viewer"), 0, "{:?}", h.github.operations());
    assert!(loose(&h).is_empty());
}

#[tokio::test]
async fn standalone_reads_take_one_owner_a_pass_in_turn() {
    let h = H::new();
    watched(&h, &[REPO, "acme/gadgets", "globex/gears"]);
    h.github.set_pr("globex/gears", 3, authored(HEAD, "CLEAN", "board-user", "User"));

    board_pass(&h, 1).await;
    board_pass(&h, 10).await;

    let reads: Vec<Value> =
        h.github.calls().into_iter().filter(|c| c["operation"] == "openPrs").map(|c| c["variables"].clone()).collect();
    let acme = json!({"o0": "acme", "r0": "gadgets", "o1": "acme", "r1": "widgets"});
    let globex = json!({"o0": "globex", "r0": "gears"});
    assert!(reads.len() >= 2, "{reads:?}");
    for (i, read) in reads.iter().enumerate() {
        assert_eq!(*read, if i % 2 == 0 { acme.clone() } else { globex.clone() }, "{reads:?}");
    }
    let numbers: Vec<u64> = loose(&h).iter().filter_map(|p| p["number"].as_u64()).collect();
    assert_eq!(numbers, [3]);
}

#[tokio::test]
async fn a_pr_a_worker_shows_never_turns_standalone_and_one_it_takes_up_leaves() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));
    board_pass(&h, 1).await;
    assert_eq!(loose(&h).len(), 1);
    assert_eq!(pr_cards(&h).len(), 1);

    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.tick(5).await;
    board_pass(&h, 10).await;

    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none(), "the standalone row is dropped");
    assert!(loose_cards(&h).is_empty(), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_thread_reporting_a_standalone_pr_takes_it_over() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "board-user", "User"));
    board_pass(&h, 1).await;
    assert_eq!(loose(&h)[0]["source"], "standalone");

    h.fake.put(thread_json(SOLO, "idle", T0));
    let code = format!("async () => wf.issue({{ url: '{ISSUE}', title: 'Fix the grader' }})");
    assert_eq!(result(&h.exec_as(SOLO, &code).await)["added"], true);
    let r = h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert_eq!(r["status"], "loose", "{r}");
    board_pass(&h, 10).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!(prs[0]["source"], "report");
    assert_eq!(prs[0]["thread"], SOLO);
    assert_eq!(prs[0]["issue"], ISSUE);
}

#[tokio::test]
async fn a_closed_standalone_pr_reopened_comes_back() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "board-user", "User"));
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(4)}));
    board_pass(&h, 10).await;
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));

    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "closedAt": null}));
    h.clock.set(&at(20));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h).len(), 1, "{:?}", loose(&h));
}

#[tokio::test]
async fn a_follow_up_pr_a_worker_recorded_is_not_standalone() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    let mut ln = h.app.store.link_get(WORKER).unwrap().unwrap();
    ln.pr = Some(inspan::store::LinkPr {
        repo: REPO.into(),
        number: 6,
        head: HEAD.into(),
        waiting: false,
        waiting_since: None,
        no_ci: false,
        followups: vec![(REPO.into(), 7)],
        primary_refused: false,
    });
    h.app.store.link_save(&ln).unwrap();

    board_pass(&h, 1).await;

    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
}

#[tokio::test]
async fn a_claimed_standalone_row_leaves_even_while_the_open_pr_read_fails() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h).len(), 1);

    h.github.fault(Rule::on("openPrs").fail(Failure::down("gh api graphql failed: timed out")));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.tick(5).await;
    h.clock.set(&at(10));
    assert!(h.app.wf.reconcile().await.is_err(), "the failed read is reported");

    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none(), "the claimed row goes anyway");
    assert!(loose_cards(&h).is_empty(), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_reopened_standalone_pr_that_now_closes_a_board_issue_moves_to_it_in_one_read() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "board-user", "User"));
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(4)}));
    board_pass(&h, 10).await;
    assert!(loose(&h).is_empty());
    let ended = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert!(ended.ended_at.is_some(), "{ended:?}");

    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "closedAt": null}));
    h.clock.set(&at(20));
    h.app.wf.reconcile().await.unwrap();

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!(prs[0]["source"], "closes");
    assert_eq!(prs[0]["thread"], TICKET);
}

#[tokio::test]
async fn a_closed_standalone_pr_a_worker_takes_up_before_it_reopens_stays_with_the_worker() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "board-user", "User"));
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(4)}));
    board_pass(&h, 10).await;
    assert!(loose(&h).is_empty());

    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "closedAt": null, "mergeStateStatus": "DIRTY"}));
    h.tick(15).await;
    h.clock.set(&at(20));
    h.app.wf.reconcile().await.unwrap();

    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
    assert!(loose_cards(&h).is_empty(), "{:?}", loose_cards(&h));
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none_or(|r| r.ended_at.is_some()));
}

#[tokio::test]
async fn a_worker_pr_under_a_repos_old_name_is_not_standalone_under_its_new_one() {
    let h = H::new();
    watched(&h, &["acme/gizmos"]);
    h.github.alias_repo("acme/gizmos", REPO);
    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "board-user", "User"));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/gizmos", 7, "open")]);
    h.tick(1).await;

    h.clock.set(&at(2));
    h.app.wf.reconcile().await.unwrap();

    assert!(h.app.store.loose_prs().unwrap().is_empty(), "{:?}", h.app.store.loose_prs().unwrap());
}

#[tokio::test]
async fn a_worker_pr_under_a_repos_old_name_is_not_standalone_under_the_watched_new_one() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.alias_repo("acme/gizmos", REPO);
    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/gizmos", 7, "open")]);
    h.tick(1).await;

    h.clock.set(&at(2));
    h.app.wf.reconcile().await.unwrap();

    assert!(h.app.store.loose_prs().unwrap().is_empty(), "{:?}", h.app.store.loose_prs().unwrap());
    assert!(loose_cards(&h).is_empty(), "{:?}", loose_cards(&h));

    board_pass(&h, 4).await;
    assert!(h.app.store.loose_prs().unwrap().is_empty(), "{:?}", h.app.store.loose_prs().unwrap());
    assert_eq!(reads_of(&h, "repoCanonical"), 0);
}

#[tokio::test]
async fn a_worker_pr_under_a_name_the_board_confirmed_before_a_rename_is_not_standalone() {
    let h = H::new();
    watched(&h, &["acme/gizmos"]);
    h.github.set_pr("acme/gizmos", 7, authored(HEAD, "DIRTY", "board-user", "User"));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/gizmos", 7, "open")]);
    h.tick(1).await;
    h.clock.set(&at(2));
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.loose_prs().unwrap().is_empty());

    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));
    h.github.alias_repo("acme/gizmos", REPO);
    watched(&h, &[REPO]);
    board_pass(&h, 4).await;

    assert!(h.app.store.loose_prs().unwrap().is_empty(), "{:?}", h.app.store.loose_prs().unwrap());
    assert!(loose_cards(&h).is_empty(), "{:?}", loose_cards(&h));
}

#[tokio::test]
async fn a_standalone_row_under_a_repos_old_name_is_not_taken_again_under_its_new_one() {
    let h = H::new();
    watched(&h, &["acme/gizmos"]);
    h.github.set_pr("acme/gizmos", 7, authored(HEAD, "CLEAN", "board-user", "User"));
    board_pass(&h, 1).await;
    assert_eq!(h.app.store.loose_prs().unwrap().len(), 1);

    h.github.set_pr(REPO, 7, authored(HEAD, "CLEAN", "board-user", "User"));
    h.github.alias_repo("acme/gizmos", REPO);
    watched(&h, &[REPO]);
    board_pass(&h, 4).await;

    let rows = h.app.store.loose_prs().unwrap();
    assert_eq!(rows.iter().map(|r| (r.repo.as_str(), r.number)).collect::<Vec<_>>(), [("acme/gizmos", 7)]);
}

#[tokio::test]
async fn a_pr_whose_number_an_unreadable_held_name_holds_waits_and_others_still_show() {
    let h = H::new();
    watched(&h, &[REPO]);
    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));
    h.github.set_pr(REPO, 8, authored(HEAD, "CLEAN", "board-user", "User"));
    h.github.forbid_repo("acme/gizmos");
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/gizmos", 7, "open")]);
    h.tick(1).await;

    h.clock.set(&at(2));
    h.app.wf.reconcile().await.unwrap();

    let rows = h.app.store.loose_prs().unwrap();
    assert_eq!(rows.iter().map(|r| r.number).collect::<Vec<_>>(), [8], "{rows:?}");
    assert!(loose_cards(&h).is_empty(), "{:?}", loose_cards(&h));
    assert_eq!(reads_of(&h, "repoCanonical"), 0);
}

#[tokio::test]
async fn the_first_takeover_after_a_rename_checks_names_even_if_closing_pagination_stalls() {
    let h = H::new();
    let new = "acme/gizmos";
    for repo in [REPO, new] {
        h.github.set_repo_id(repo, "original");
        h.github.set_pr(repo, 7, github_pr(HEAD, "DIRTY", false));
    }
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    h.github.alias_repo(REPO, new);
    h.fake.set_prs(TICKET, vec![pull_request(new, 7, "open")]);
    h.tick(2).await;
    h.github.set_closing(REPO, 50, &[(new, 7); 101]);
    h.github.fault(Rule::on("closingPrs").call(2).gate(&Gate::new()));
    let before = reads_of(&h, "openPrs");
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(start.elapsed().as_secs(), 30);
    assert_eq!(reads_of(&h, "openPrs"), before + 1);
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none());
    assert!(h.app.store.pr_seen_get(REPO, 7).unwrap().is_some());
}

#[tokio::test]
async fn a_stalled_owner_does_not_hide_a_rename_during_takeover() {
    let h = H::new();
    let new = "acme/gizmos";
    for repo in [REPO, new] {
        h.github.set_repo_id(repo, "original");
        h.github.set_pr(repo, 7, github_pr(HEAD, "DIRTY", false));
    }
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    h.github.alias_repo(REPO, new);
    h.fake.set_prs(TICKET, vec![pull_request(new, 7, "open"), pull_request("aaa/other", 7, "open")]);
    h.tick(2).await;
    h.github.fault(Rule::on("closingPrs").gate(&Gate::new()));
    h.github.fault(Rule::on("openPrs").call(1).gate(&Gate::new()));
    let before = reads_of(&h, "openPrs");
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    assert!(h.app.wf.reconcile().await.is_err());
    assert_eq!(start.elapsed().as_secs(), 60);
    assert_eq!(reads_of(&h, "openPrs"), before + 2);
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none());
    assert!(h.app.store.pr_seen_get(REPO, 7).unwrap().is_some());
}

#[tokio::test]
async fn a_ticket_claim_under_a_renamed_repo_clears_the_old_closing_row_even_if_discovery_fails() {
    let h = H::new();
    h.github.set_repo_id(REPO, "original");
    h.github.set_repo_id("acme/gizmos", "original");
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_pr("acme/gizmos", 7, github_pr(HEAD, "DIRTY", false));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h)[0]["source"], "closes");
    assert_eq!(loose_cards(&h).len(), 1);

    h.github.alias_repo(REPO, "acme/gizmos");
    h.fake.set_prs(TICKET, vec![pull_request("Acme/Gizmos", 7, "open")]);
    h.tick(2).await;
    h.github.fault(Rule::on("closingPrs").fail(Failure::down("timed out")));
    assert!(h.app.wf.reconcile().await.is_err());
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none());
    assert!(loose_cards(&h).is_empty());
    assert_eq!(h.app.wf.snapshot().unwrap()["tree"][0]["pr"]["verdict"], "conflict");

    h.github.clear_faults_on("closingPrs");
    h.github.set_closing(REPO, 50, &[("acme/gizmos", 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert!(loose(&h).is_empty());

    let before = reads_of(&h, "openPrs");
    assert!(h.app.store.pr_seen_get(REPO, 7).unwrap().is_some());
    h.github.fault(Rule::on("closingPrs").gate(&Gate::new()));
    h.github.fault(Rule::on("openPrs").gate(&Gate::new()));
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    assert!(h.app.wf.reconcile().await.is_err());
    assert_eq!(start.elapsed().as_secs(), 60);
    assert_eq!(reads_of(&h, "openPrs"), before + 1);
    assert!(h.app.store.pr_seen_get(REPO, 7).unwrap().is_some());
    tokio::time::resume();
    h.github.clear_faults_on("closingPrs");
    h.github.clear_faults_on("openPrs");

    h.github.set_repo_id(REPO, "replacement");
    h.github.unalias_repo(REPO);
    h.github.set_closing(REPO, 50, &[]);
    h.fake.set_prs(TICKET, vec![]);
    h.tick(3).await;
    h.app.wf.reconcile().await.unwrap();
    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!(prs[0]["url"], "https://github.com/acme/gizmos/pull/7");
    assert_eq!(h.app.store.loose_prs().unwrap().len(), 1);
}

#[tokio::test]
async fn a_legacy_row_needs_fresh_closing_evidence_to_establish_its_identity() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    let mut legacy = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    legacy.repo_id = None;
    h.app.store.loose_pr_admit(&legacy, true, 10, 200).unwrap();

    h.github.set_closing(REPO, 50, &[]);
    h.github.set_repo_id(REPO, "replacement");
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 7, "open")]);
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().repo_id, None);

    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none());
    h.fake.set_prs(TICKET, vec![]);
    h.tick(3).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h)[0]["url"], URL);
    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().repo_id.as_deref(), Some("replacement"));
}

#[tokio::test]
async fn a_rename_during_a_claim_restores_one_row_before_discovery_catches_up() {
    let h = H::new();
    let new = "acme/gizmos";
    h.github.set_repo_id(REPO, "original");
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    h.github.fault(Rule::on("openPrs").fail(Failure::down("unavailable")));
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 7, "open")]);
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();
    assert!(loose(&h).is_empty());

    h.github.clear_faults_on("openPrs");
    h.github.set_repo_id(REPO, "replacement");
    h.github.set_closing(REPO, 50, &[]);
    h.fake.set_prs(TICKET, vec![]);
    h.tick(3).await;
    h.app.wf.reconcile().await.unwrap();
    assert!(loose(&h).is_empty(), "a replacement must not inherit the original issue");

    h.github.alias_repo(REPO, new);
    h.github.set_repo_id(new, "original");
    h.github.set_pr(new, 7, github_pr(HEAD, "CLEAN", false));
    h.tick(4).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h)[0]["url"], "https://github.com/acme/gizmos/pull/7");

    h.github.set_closing(REPO, 50, &[(new, 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h).len(), 1);
}

#[tokio::test]
async fn a_retired_pr_and_a_replacement_can_both_return_without_a_redirect() {
    let h = H::new();
    let new = "acme/gizmos";
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_repo_id(REPO, "original");
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    let original = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 7, "open")]);
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.loose_prs().unwrap().is_empty());

    h.github.set_repo_id(REPO, "replacement");
    h.fake.set_prs(TICKET, vec![]);
    h.tick(3).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().repo_id.as_deref(), Some("replacement"));

    h.github.set_pr(new, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_repo_id(new, "original");
    h.github.set_closing(REPO, 50, &[(REPO, 7), (new, 7)]);
    h.tick(4).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h).len(), 2);
    let restored = h.app.store.loose_pr_get(new, 7).unwrap().unwrap();
    assert_eq!(restored.at, original.at);
    assert_eq!(restored.repo_id, original.repo_id);
}

#[tokio::test]
async fn a_worker_read_under_the_current_name_updates_a_ticket_using_the_old_name() {
    let h = H::new();
    h.github.set_repo_id(REPO, "original");
    h.github.set_repo_id("acme/gizmos", "original");
    let new = "acme/gizmos";
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h)[0]["verdict"], "conflict");

    h.github.alias_repo(REPO, new);
    h.github.set_pr(new, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 50, &[]);
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 7, "open")]);
    h.fake.set_prs(WORKER, vec![pull_request(new, 7, "open")]);
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();
    let mut old = h.app.store.pr_seen_get(REPO, 7).unwrap().unwrap();
    old.tickets.push((TICKET.to_owned(), at(2)));
    h.app.store.pr_seen_put(&old).unwrap();
    h.fake.set_prs(WORKER, vec![]);
    h.tick(3).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.app.wf.snapshot().unwrap()["tree"][0]["pr"]["verdict"], "ready");

    h.fake.set_prs(WORKER, vec![pull_request(new, 7, "open")]);
    h.github.update_pr(new, 7, json!({"state": "CLOSED", "closedAt": at(4)}));
    h.tick(5).await;
    h.app.wf.reconcile().await.unwrap();
    h.fake.set_prs(TICKET, vec![]);
    h.fake.set_prs(WORKER, vec![]);
    h.tick(6).await;
    h.app.wf.reconcile().await.unwrap();
    assert!(loose(&h).is_empty());
    assert!(loose_cards(&h).is_empty());
}

#[tokio::test]
async fn a_ticket_claim_does_not_retire_a_distinct_pr_under_a_reused_slug() {
    let h = H::new();
    watched(&h, &["acme/gizmos"]);
    h.github.alias_repo(REPO, "acme/gizmos");
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_pr("acme/gizmos", 7, github_pr(HEAD, "CLEAN", false));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    let card = loose_cards(&h).remove(0);

    h.github.unalias_repo(REPO);
    h.fake.set_prs(TICKET, vec![pull_request("acme/gizmos", 7, "open")]);
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(loose(&h)[0]["url"], URL);
    assert_eq!(loose_cards(&h)[0].id, card.id);
}

#[tokio::test]
async fn a_standalone_row_under_a_repos_old_name_leaves_when_its_pr_closes_a_board_issue() {
    let h = H::new();
    watched(&h, &["acme/gizmos"]);
    h.github.set_pr("acme/gizmos", 7, authored(HEAD, "DIRTY", "board-user", "User"));
    board_pass(&h, 1).await;
    assert_eq!(h.app.store.loose_prs().unwrap().len(), 1);

    h.github.set_pr(REPO, 7, authored(HEAD, "DIRTY", "board-user", "User"));
    h.github.alias_repo("acme/gizmos", REPO);
    watched(&h, &[REPO]);
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    board_pass(&h, 4).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!(prs[0]["source"], "closes");
    let open = h.app.store.loose_prs().unwrap().into_iter().filter(|r| r.ended_at.is_none()).count();
    assert_eq!(open, 1);
}
