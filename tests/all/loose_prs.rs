use crate::common::*;
use inspan::board::BOARD;
use inspan::fake::{Failure, Rule, check_run, github_issue, github_pr, pull_request, thread as thread_json};
use serde_json::{Value, json};

const SOLO: &str = "mcp:solo";
const REPO: &str = "acme/widgets";
const URL: &str = "https://github.com/acme/widgets/pull/7";
const ISSUE: &str = "https://github.com/Acme/widgets/issues/41";
const HEAD: &str = "1111111111111111111111111111111111111111";
const MERGED: &str = "3333333333333333333333333333333333333333";

async fn report_issue(h: &H, thread: &str) {
    report(h, thread, ISSUE).await;
}

async fn report(h: &H, thread: &str, issue: &str) {
    if h.fake.thread(thread).is_none() {
        h.fake.put(thread_json(thread, "idle", T0));
    }
    let code = format!("async () => wf.issue({{ url: '{issue}', title: 'Fix the grader' }})");
    assert_eq!(result(&h.exec_as(thread, &code).await)["added"], true);
}

fn loose(h: &H) -> Vec<Value> {
    h.app.wf.snapshot().unwrap()["loosePrs"].as_array().unwrap().clone()
}

async fn board_pass(h: &H, minutes: i64) {
    h.clock.set(&at(minutes));
    h.app.wf.board_tick().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
}

fn assert_watch_guidance(text: &Value) {
    let guidance = text.as_str().expect("PR watch instructions");
    for part in [
        "file only",
        "file and fix",
        "reporting only",
        "Do not link it, watch it or call wf.pr",
        "list_thread_pull_requests",
        "--force-with-lease=refs/heads/<branch>:<old sha>",
        "issue URL",
        "watch_pull_request",
        "watching: true",
    ] {
        assert!(guidance.contains(part), "missing {part} in {guidance}");
    }
}

#[tokio::test]
async fn watch_guidance_reaches_signature_only_callers() {
    let h = H::new();
    let entries =
        result(&h.app.search(r#"async () => catalog.filter(t => ["wf.issue", "wf.pr"].includes(t.name))"#).await);
    assert_eq!(entries.as_array().unwrap().len(), 2);
    for entry in entries.as_array().unwrap() {
        assert_watch_guidance(&entry["signature"]);
        assert_watch_guidance(&entry["description"]);
        if entry["name"] == "wf.pr" {
            assert!(entry["signature"].as_str().unwrap().contains("watchGuidance"));
        }
    }
}

#[tokio::test]
async fn mentioning_another_owners_pr_in_an_issue_report_leaves_the_row_free() {
    let h = H::new();
    h.fake.put(thread_json(SOLO, "idle", T0));
    let r = h.wf(SOLO, "issue", json!({"url": ISSUE, "note": URL})).await;
    assert_eq!(r["added"], true);
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none());

    let owner = "mcp:owner";
    report(&h, owner, "https://github.com/acme/widgets/issues/42").await;
    for (event, head) in [("opened", HEAD), ("updated", MERGED)] {
        let r = h.wf(owner, "pr", json!({"event": event, "repo": REPO, "pr": 7, "head": head})).await;
        assert_eq!(r["status"], "loose");
        let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
        assert_eq!(row.thread, owner);
        assert_eq!(row.head.as_deref(), Some(head));
    }
}

#[tokio::test]
async fn watch_guidance_on_loose_reports_never_registers_a_watch_or_claims_confirmation() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, SOLO, "https://github.com/Acme/widgets/issues/43").await;
    for (event, head) in [("opened", HEAD), ("updated", MERGED)] {
        let args = json!({"event": event, "repo": REPO, "pr": 7, "head": head, "issue": ISSUE});
        let r = h.wf(SOLO, "pr", args).await;
        assert_eq!(r["status"], "loose");
        assert_eq!(r["pr"], URL);
        assert_eq!(r["issue"], ISSUE);
        assert_watch_guidance(&r["watchGuidance"]);
        assert!(r.get("watching").is_none());
        let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
        assert_eq!(row.issue, ISSUE);
        assert_eq!(row.head.as_deref(), Some(head));
    }
    assert!(h.app.store.link_get(SOLO).unwrap().is_none());
    assert!(!h.fake.calls().iter().any(|call| call == "watch_pull_request" || call == "link_pull_request"));
}

#[tokio::test]
async fn watch_guidance_follows_a_worker_head_without_creating_a_loose_pr() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    let opened = json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "publishing": "Publishing: template"});
    let r = h.wf(WORKER, "pr", opened).await;
    assert_eq!(r["status"], "ticket");
    assert_watch_guidance(&r["watchGuidance"]);
    let next = h.wf(WORKER, "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED})).await;
    assert_eq!(next["status"], "recorded");
    assert_watch_guidance(&next["watchGuidance"]);
    assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().head, MERGED);
    assert!(loose(&h).is_empty());
}

#[tokio::test]
async fn a_pr_t3_links_to_an_issue_reporting_thread_shows_with_its_conflict() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    let pr = &prs[0];
    assert_eq!(pr["url"], URL);
    assert_eq!(pr["number"], 7);
    assert_eq!(pr["thread"], SOLO);
    assert_eq!(pr["threadLink"], format!("https://t3/{SOLO}"));
    assert_eq!(pr["issue"], ISSUE);
    assert_eq!(pr["issueRef"], "Acme/widgets#41");
    assert_eq!(pr["issueTitle"], "Fix the grader");
    assert_eq!(pr["source"], "t3");
    assert_eq!(pr["readiness"]["mergeStateStatus"], "DIRTY");
    assert_eq!(pr["verdict"], "conflict");
    assert_eq!(pr["head"], HEAD);
}

#[tokio::test]
async fn wf_pr_opened_from_an_unlinked_issue_thread_shows_its_failing_checks() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "UNSTABLE", false));
    h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE")]));

    let r = h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;

    assert_eq!(r["status"], "loose", "{r}");
    assert_eq!(r["issue"], ISSUE);
    assert!(h.app.store.link_get(SOLO).unwrap().is_none(), "the report path must not make a link");
    board_pass(&h, 1).await;
    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!(prs[0]["source"], "report");
    assert_eq!(prs[0]["readiness"]["checks"], "failing");
    assert_eq!(prs[0]["verdict"], "checksFailing");
}

#[tokio::test]
async fn wf_pr_from_an_unlinked_thread_with_no_reported_issue_is_refused() {
    let h = H::new();
    let err = h.wf_err(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert!(err.contains("no open parent link and reported no open board issue"), "{err}");
    report_issue(&h, SOLO).await;
    let err = h.wf_err(SOLO, "pr", json!({"event": "ready", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert!(err.contains("ready needs an inspan link"), "{err}");
    assert!(loose(&h).is_empty());
}

#[tokio::test]
async fn a_merged_loose_pr_leaves_the_board() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    board_pass(&h, 1).await;
    assert_eq!(loose(&h)[0]["verdict"], "ready");

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MERGED}, "mergedAt": at(4), "closedAt": at(4)}),
    );
    board_pass(&h, 10).await;
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));

    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    board_pass(&h, 20).await;
    assert!(loose(&h).is_empty(), "a T3 link that still reads open must not bring it back: {:?}", loose(&h));

    board_pass(&h, 90).await;
    assert!(loose(&h).is_empty(), "a recheck that finds it still merged keeps it off: {:?}", loose(&h));

    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "mergeCommit": null, "mergedAt": null, "closedAt": null}));
    board_pass(&h, 160).await;
    assert_eq!(loose(&h).len(), 1, "a reopened PR comes back once the forge reads it open");

    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(170)}));
    board_pass(&h, 175).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "closed")]);
    h.clock.advance_minutes(24 * 60 + 1);
    h.app.wf.board_tick().await.unwrap();
    assert!(h.app.store.loose_prs().unwrap().is_empty(), "the ended marker goes after a day");
}

#[tokio::test]
async fn a_new_pr_shows_only_once_the_forge_reads_it_open() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
    board_pass(&h, 1).await;
    assert_eq!(loose(&h).len(), 1);
}

#[tokio::test]
async fn a_linked_workers_prs_never_turn_loose() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    report(&h, WORKER, "https://github.com/Acme/widgets/issues/42").await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));

    board_pass(&h, 1).await;

    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
}

#[tokio::test]
async fn a_dismissed_issue_stops_feeding_its_threads_prs() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);

    board_pass(&h, 1).await;

    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
}

#[tokio::test]
async fn a_pr_goes_to_the_reported_issue_in_its_own_repo_or_the_one_named() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, SOLO, "https://github.com/Acme/gadgets/issues/42").await;
    report(&h, SOLO, "https://github.com/Acme/widgets/issues/43").await;

    let r = h.wf(SOLO, "pr", json!({"event": "opened", "repo": "acme/gadgets", "pr": 5, "head": HEAD})).await;
    assert_eq!(r["issue"], "https://github.com/Acme/gadgets/issues/42", "{r}");
    let r = h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert_eq!(r["issue"], "https://github.com/Acme/widgets/issues/43", "newest in the same repo: {r}");
    let named = json!({"event": "opened", "repo": REPO, "pr": 8, "head": HEAD, "issue": "Acme/widgets#41"});
    assert_eq!(h.wf(SOLO, "pr", named).await["issue"], ISSUE);
    let err = h
        .wf_err(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 9, "head": HEAD, "issue": "acme/widgets#99"}))
        .await;
    assert!(err.contains("is not an open board issue this thread reported"), "{err}");
    let err = h.wf_err(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 4294967296u64, "head": HEAD})).await;
    assert!(err.contains("is not a pull request number"), "{err}");
}

#[tokio::test]
async fn a_loose_update_checks_dismissal_on_the_node_its_thread_reported() {
    for legacy in [false, true] {
        let mut h = H::new();
        report_issue(&h, SOLO).await;
        h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
        if legacy {
            let mut row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
            row.issue_seq = None;
            h.app.store.loose_pr_admit(&row, true, 10, 200).unwrap();
        }
        let mut first = h.app.store.new_issue_get(1).unwrap().unwrap();
        first.github.node_id = Some("I_first".into());
        h.app.store.new_issue_update(1, &first).unwrap();

        if legacy {
            h.reopen();
            h.wf(SOLO, "pr", json!({"event":"updated", "repo":REPO, "pr":7, "head":HEAD})).await;
            let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
            assert_eq!(row.issue_seq, Some(1));
            assert_eq!(row.issue_node.as_deref(), Some("I_first"));
        }
        let mut second = first;
        second.github.node_id = Some("I_second".into());
        assert_eq!(h.app.store.new_issue_add("acme/widgets#41", &second).unwrap(), Some(2));
        h.app.wf.dismiss_new_issue("n2").await.unwrap();
        report(&h, SOLO, "https://github.com/Acme/widgets/issues/43").await;
        h.reopen();
        let update = json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED});
        assert_eq!(h.wf(SOLO, "pr", update.clone()).await["issue"], ISSUE);
        assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().issue_node.as_deref(), Some("I_first"));
        h.app.wf.dismiss_new_issue("n1").await.unwrap();
        assert_eq!(h.wf(SOLO, "pr", update).await["issue"], "https://github.com/Acme/widgets/issues/43");
    }
}

#[tokio::test]
async fn an_ambiguous_legacy_pr_update_needs_an_explicit_issue() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    let mut legacy = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    legacy.issue_seq = None;
    h.app.store.loose_pr_admit(&legacy, true, 10, 200).unwrap();
    let mut issue = h.app.store.new_issue_get(1).unwrap().unwrap();
    issue.github.node_id = Some("I_new".into());
    h.app.store.new_issue_add("acme/widgets#41", &issue).unwrap();
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    let mut update = json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED});
    let err = h.wf_err(SOLO, "pr", update.clone()).await;
    assert!(err.contains("more than one report"), "{err}");
    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap(), Some(legacy));
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    board_pass(&h, 1).await;
    assert!(loose(&h)[0]["issueRef"].is_null());
    update["issue"] = json!(ISSUE);
    h.wf(SOLO, "pr", update).await;
    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().issue_seq, Some(2));
}

#[tokio::test]
async fn an_explicit_issue_prefers_the_exact_filing_among_aliases_of_one_node() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, SOLO, "Acme/old#41").await;
    for seq in [1, 2] {
        let mut issue = h.app.store.new_issue_get(seq).unwrap().unwrap();
        issue.github.node_id = Some("I_same".into());
        issue.github.repo = Some("Acme/widgets".into());
        issue.github.number = Some(41);
        h.app.store.new_issue_update(seq, &issue).unwrap();
    }
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "issue": ISSUE})).await;
    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().issue_seq, Some(1));
}

#[tokio::test]
async fn an_explicit_issue_distinguishes_verified_current_addresses_after_a_rename() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    let mut issue = h.app.store.new_issue_get(1).unwrap().unwrap();
    issue.github.node_id = Some("I_old".into());
    issue.github.repo = Some("Acme/renamed".into());
    issue.github.number = Some(42);
    h.app.store.new_issue_update(1, &issue).unwrap();
    issue.github.node_id = Some("I_new".into());
    issue.github.repo = Some("Acme/widgets".into());
    issue.github.number = Some(41);
    h.app.store.new_issue_add("acme/widgets#41", &issue).unwrap();
    for (named, seq) in [("Acme/renamed#42", 1), ("Acme/widgets#41", 2)] {
        h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "issue": named})).await;
        assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().issue_seq, Some(seq));
    }
    h.app.wf.dismiss_new_issue("n2").await.unwrap();
    let err =
        h.wf_err(SOLO, "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED, "issue": ISSUE})).await;
    assert!(err.contains("not an open board issue"), "{err}");
    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().issue_seq, Some(2));
}

#[tokio::test]
async fn an_update_moves_off_a_dismissed_issue_and_hides_the_old_heads_readiness() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    board_pass(&h, 1).await;
    assert_eq!(loose(&h)[0]["verdict"], "ready");

    report(&h, SOLO, "https://github.com/Acme/widgets/issues/43").await;
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    h.clock.set(&at(2));
    let r = h.wf(SOLO, "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED})).await;

    assert_eq!(r["issue"], "https://github.com/Acme/widgets/issues/43", "{r}");
    let pr = &loose(&h)[0];
    assert_eq!(pr["head"], MERGED, "{pr}");
    assert_eq!(pr["verdict"], "open", "the old head's readiness must not show: {pr}");
    assert!(pr.get("readiness").is_none(), "{pr}");

    h.github.set_pr(REPO, 7, github_pr(MERGED, "DIRTY", false));
    board_pass(&h, 3).await;
    let pr = &loose(&h)[0];
    assert_eq!((&pr["head"], &pr["verdict"]), (&json!(MERGED), &json!("conflict")), "{pr}");
}

#[tokio::test]
async fn a_pr_t3_links_only_as_linked_pull_request_still_shows() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.update(SOLO, json!({"linkedPullRequest": pull_request(REPO, 7, "open")}));
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));

    board_pass(&h, 1).await;

    assert_eq!(loose(&h).iter().map(|p| p["url"].clone()).collect::<Vec<_>>(), [json!(URL)]);
}

#[tokio::test]
async fn a_loose_pr_keeps_its_issue_after_the_issue_leaves_new_issues() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    report(&h, SOLO, "https://github.com/Acme/widgets/issues/43").await;

    assert!(h.app.store.new_issue_launch("acme/widgets#41").unwrap());
    let r = h.wf(SOLO, "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert_eq!(r["issue"], ISSUE, "an update keeps a launched issue: {r}");
    board_pass(&h, 1).await;

    let pr = &loose(&h)[0];
    assert_eq!((&pr["issueRef"], &pr["issueTitle"]), (&json!("Acme/widgets#41"), &json!("Fix the grader")), "{pr}");
}

#[tokio::test]
async fn a_close_read_before_a_fresh_report_does_not_end_the_row() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(4)}));

    h.clock.set(&at(5));
    h.wf(SOLO, "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED})).await;
    h.app.wf.reconcile().await.unwrap();
    let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!(row.ended_at, None, "a read that did not start after the report leaves it: {row:?}");

    h.clock.set(&at(6));
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().ended_at.is_some());
}

#[tokio::test]
async fn a_github_outage_spends_github_rechecks_and_keeps_gitlab_ones_it_never_tried() {
    let h = H::new();
    let ended = |repo: &str, number: u64, url: &str| inspan::store::LoosePr {
        repo: repo.into(),
        number,
        url: url.into(),
        thread: SOLO.into(),
        issue: ISSUE.into(),
        issue_ref: "Acme/widgets#41".into(),
        issue_node: None,
        issue_seq: None,
        issue_title: None,
        title: None,
        source: inspan::store::LooseSource::T3,
        head: None,
        head_at: None,
        at: T0.into(),
        ended_at: Some(T0.into()),
        repo_id: None,
        recheck: true,
        checked_at: Some(at(70)),
    };
    let lab = "gitlab.example/acme/widgets";
    h.app.store.loose_pr_admit(&ended(REPO, 7, URL), true, 10, 200).unwrap();
    h.app
        .store
        .loose_pr_admit(&ended(lab, 3, "https://gitlab.example/acme/widgets/-/merge_requests/3"), true, 10, 200)
        .unwrap();
    h.github.unreachable();

    h.clock.set(&at(75));
    assert!(h.app.wf.reconcile().await.is_err());

    let hub = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!(
        (hub.recheck, hub.checked_at),
        (false, Some(at(75))),
        "the attempted GitHub recheck starts its cooldown"
    );
    assert!(h.app.store.loose_pr_get(lab, 3).unwrap().unwrap().recheck, "GitLab was never read");
}

#[tokio::test]
async fn a_thread_that_reported_an_issue_since_launched_still_gets_its_t3_pr_on_the_board() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    assert!(h.app.store.new_issue_launch("acme/widgets#41").unwrap());
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 6, "closed")]);
    h.fake.update(SOLO, json!({"linkedPullRequest": pull_request(REPO, 7, "open")}));
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.iter().map(|p| p["url"].clone()).collect::<Vec<_>>(), [json!(URL)], "{prs:?}");
    assert_eq!(prs[0]["issueRef"], "Acme/widgets#41");
}

#[tokio::test]
async fn a_thread_cannot_report_more_than_ten_loose_prs() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    for n in 1..=10 {
        h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": n, "head": HEAD})).await;
    }
    let err = h.wf_err(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 11, "head": HEAD})).await;
    assert!(err.contains("already has 10 pull requests on the board"), "{err}");
    h.wf(SOLO, "pr", json!({"event": "updated", "repo": REPO, "pr": 10, "head": MERGED})).await;
}

#[tokio::test]
async fn another_unlinked_thread_cannot_take_over_a_loose_pr() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, "mcp:other", "https://github.com/Acme/widgets/issues/43").await;
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;

    let err = h.wf_err("mcp:other", "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED})).await;

    assert!(err.contains("is on the board for another thread's report"), "{err}");
    let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!((row.thread.as_str(), row.head.as_deref()), (SOLO, Some(HEAD)));
}

#[tokio::test]
async fn a_reported_head_stays_until_the_forge_shows_it_or_half_an_hour_passes() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    board_pass(&h, 1).await;
    h.clock.set(&at(2));
    h.wf(SOLO, "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": MERGED})).await;

    board_pass(&h, 3).await;
    let lagging = loose(&h)[0].clone();
    board_pass(&h, 40).await;
    let gave_up = loose(&h)[0].clone();

    assert_eq!((&lagging["head"], &lagging["verdict"]), (&json!(MERGED), &json!("open")), "{lagging}");
    assert_eq!((&gave_up["head"], &gave_up["verdict"]), (&json!(HEAD), &json!("ready")), "{gave_up}");
}

#[tokio::test]
async fn with_reconcile_off_a_loose_pr_shows_without_readiness_until_t3_lists_it_merged() {
    let config = inspan::config::Config::from_value(json!({"board": {"reconcileIdleMinutes": 0}})).unwrap();
    let h = H::build(Vec::new(), config);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    let stale = |state: &str, checks: &str| inspan::store::PrSeen {
        repo: REPO.into(),
        pr: if state == "OPEN" { 7 } else { 8 },
        state: state.into(),
        head: HEAD.into(),
        checks: Some(checks.into()),
        merge_state: Some("CLEAN".into()),
        ..Default::default()
    };
    h.app.store.pr_seen_put(&stale("OPEN", "failing")).unwrap();
    h.app.store.pr_seen_put(&stale("CLOSED", "passing")).unwrap();
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 8, "head": HEAD})).await;

    h.clock.set(&at(1));
    h.app.wf.board_tick().await.unwrap();
    let shown = loose(&h);
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "merged")]);
    h.clock.set(&at(2));
    h.app.wf.board_tick().await.unwrap();

    let summary = |prs: &[Value]| prs.iter().map(|p| (p["number"].clone(), p["verdict"].clone())).collect::<Vec<_>>();
    assert_eq!(summary(&shown), [(json!(8), json!("open")), (json!(7), json!("open"))], "{shown:?}");
    assert!(shown.iter().all(|p| p.get("readiness").is_none()), "{shown:?}");
    assert_eq!(summary(&loose(&h)), [(json!(8), json!("open"))]);
}

#[tokio::test]
async fn a_launched_report_still_names_the_thread_behind_its_pr() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert!(h.app.store.new_issue_launch("acme/widgets#41").unwrap());

    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();

    let pr = &loose(&h)[0];
    assert_eq!(pr["threadLink"], format!("https://t3/{SOLO}"), "{pr}");
}

fn closing_reads(h: &H) -> usize {
    h.github.operations().iter().filter(|o| *o == "closingPrs").count()
}

#[tokio::test]
async fn closing_discovery_rejects_a_later_issue_and_recovers_with_its_own_reporter() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_issue(REPO, github_issue(41, "Replacement", &[], "2026-11-17T12:00:30Z"));
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none());
    assert!(h.app.store.new_issue_get(1).unwrap().unwrap().github.node_id.is_none());
    report_issue(&h, "mcp:replacement").await;
    board_pass(&h, 2).await;
    assert_eq!(loose(&h)[0]["thread"], "mcp:replacement");
    let card = h.app.wf.cards().unwrap().into_iter().find(|c| c.text.contains("acme/widgets#7")).unwrap();
    let body = h.app.store.msg_get(card.handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains("reported from https://t3/mcp:replacement."), "{body}");
}

#[tokio::test]
async fn closing_discovery_keeps_a_ticket_without_crediting_an_older_report_at_its_address() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_issue(REPO, github_issue(41, "Replacement", &[], "2026-11-17T12:00:30Z"));
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": ISSUE})).await;
    board_pass(&h, 1).await;
    assert_eq!(loose(&h)[0]["thread"], TICKET);
    let card = h.app.wf.cards().unwrap().into_iter().find(|c| c.text.contains("acme/widgets#7")).unwrap();
    let body = h.app.store.msg_get(card.handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(!body.contains("reported from"), "{body}");
}

#[tokio::test]
async fn closing_discovery_needs_a_creation_time_to_link_a_tickets_unverified_report() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    let mut issue = github_issue(41, "Original", &[], T0);
    issue["createdAt"] = Value::Null;
    h.github.set_issue(REPO, issue);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().is_none());

    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": ISSUE})).await;
    board_pass(&h, 2).await;
    let message = || {
        let card = h.app.wf.cards().unwrap().into_iter().find(|c| c.text.contains("acme/widgets#7")).unwrap();
        h.app.store.msg_get(card.handle.as_deref().unwrap()).unwrap().unwrap().body
    };
    assert_eq!(loose(&h)[0]["thread"], TICKET);
    assert!(!message().contains("reported from"));
    h.github.update_issue(REPO, 41, json!({"createdAt": T0}));
    board_pass(&h, 3).await;
    assert!(message().contains(&format!("reported from https://t3/{SOLO}.")), "{}", message());
}

#[tokio::test]
async fn closing_prs_follow_distinct_nodes_before_the_board_learns_a_rename() {
    let mut h = H::new();
    let mut old = github_issue(41, "Original", &[], T0);
    old["id"] = json!("I_old");
    h.github.set_issue(REPO, old.clone());
    report_issue(&h, SOLO).await;
    old["number"] = json!(73);
    h.github.set_issue("acme/renamed", old);
    h.github.update_issue(REPO, 41, json!({"id":"I_new"}));
    report_issue(&h, "mcp:other").await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_pr(REPO, 8, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing("acme/renamed", 73, &[(REPO, 7)]);
    h.github.set_closing(REPO, 41, &[(REPO, 8)]);
    h.github.fault(Rule::on("closingPrs").call(1).fail(Failure::down("offline")));
    let err = h.app.wf.reconcile().await.unwrap_err();
    assert!(err.to_string().contains("offline"), "{err}");
    assert!(loose(&h).is_empty());
    h.reopen();
    h.app.wf.reconcile().await.unwrap();
    for (number, reporter, node) in [(7, SOLO, "I_old"), (8, "mcp:other", "I_new")] {
        let row = h.app.store.loose_pr_get(REPO, number).unwrap().unwrap();
        assert_eq!(row.thread, reporter);
        assert_eq!(row.issue_node.as_deref(), Some(node));
        if number == 7 {
            assert_eq!(row.issue_ref, "acme/renamed#73");
            assert_eq!(row.issue, "https://github.com/acme/renamed/issues/73");
        }
        let card =
            h.app.wf.cards().unwrap().into_iter().find(|c| c.text.contains(&format!("{REPO}#{number}"))).unwrap();
        let body = h.app.store.msg_get(card.handle.as_deref().unwrap()).unwrap().unwrap().body;
        assert!(body.contains(&format!("reported from https://t3/{reporter}.")), "{body}");
    }
}

#[tokio::test]
async fn an_open_closing_card_and_row_follow_the_issue_when_its_address_changes() {
    let h = H::new();
    h.github.set_issue(REPO, github_issue(41, "Original", &[], T0));
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    let first = loose(&h).remove(0);
    let original = h.github.issue(REPO, 41).unwrap();
    h.github.set_issue("acme/new", original);
    h.github.update_issue(REPO, 41, json!({"id":"I_replacement"}));
    h.github.set_closing(REPO, 41, &[]);
    h.github.set_closing("acme/new", 41, &[(REPO, 7)]);
    report_issue(&h, "mcp:other").await;
    board_pass(&h, 2).await;
    let row = loose(&h).remove(0);
    assert_eq!(row["thread"], SOLO);
    assert_eq!(row["at"], first["at"]);
    assert_eq!(row["issueRef"], "acme/new#41");
    let card = h.app.wf.cards().unwrap().into_iter().find(|c| c.text.contains("acme/widgets#7")).unwrap();
    let body = h.app.store.msg_get(card.handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains(&format!("It closes acme/new#41, reported from https://t3/{SOLO}.")), "{body}");
}

#[tokio::test]
async fn closing_card_links_a_renamed_ticket_to_its_reporter_even_when_the_new_slug_had_another_report() {
    let h = H::new();
    let mut issue = github_issue(41, "Original", &[], T0);
    issue["id"] = json!("I_original");
    h.github.set_issue("acme/old", issue.clone());
    report(&h, SOLO, "acme/old#41").await;
    h.github.set_issue(REPO, github_issue(41, "Other", &[], T0));
    report_issue(&h, "mcp:other").await;
    h.github.update_issue("acme/old", 41, json!({"id": "I_replacement"}));
    h.github.set_issue(REPO, issue);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"}))
        .await;
    let mut ticket = h.app.store.link_get(TICKET).unwrap().unwrap();
    ticket.identity.issue_node = Some("I_original".into());
    h.app.store.link_save(&ticket).unwrap();
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h)[0]["thread"], TICKET);
    let card = h.app.wf.cards().unwrap().into_iter().find(|c| c.text.contains("acme/widgets#7")).unwrap();
    let body = h.app.store.msg_get(card.handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains(&format!("reported from https://t3/{SOLO}.")), "{body}");
}

#[tokio::test]
async fn a_pr_that_closes_a_reported_issue_shows_with_no_t3_link() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    let pr = &prs[0];
    assert_eq!(pr["url"], URL);
    assert_eq!(pr["thread"], SOLO);
    assert_eq!(pr["issue"], ISSUE);
    assert_eq!(pr["issueRef"], "Acme/widgets#41");
    assert_eq!(pr["source"], "closes");
    assert_eq!(pr["readiness"]["mergeStateStatus"], "DIRTY");
    assert_eq!(pr["verdict"], "conflict");

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MERGED}, "mergedAt": at(4), "closedAt": at(4)}),
    );
    board_pass(&h, 10).await;
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
}

#[tokio::test]
async fn a_pr_that_closes_a_reported_issue_shows_once_its_direct_ticket_finishes() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    let ticket = json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "Acme/widgets#41"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "stopped short"})).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!((&prs[0]["thread"], &prs[0]["source"]), (&json!(SOLO), &json!("closes")));
}

#[tokio::test]
async fn a_pr_that_closes_a_tickets_issue_shows_under_the_ticket() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 8, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 50, &[(REPO, 8)]);

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!(prs[0]["number"], 8);
    assert_eq!(prs[0]["thread"], TICKET);
    assert_eq!(prs[0]["issue"], "https://github.com/acme/widgets/issues/50");
    assert_eq!(prs[0]["issueRef"], "acme/widgets#50");
    assert_eq!(prs[0]["source"], "closes");
    assert_eq!(prs[0]["readiness"]["mergeStateStatus"], "CLEAN");
}

#[tokio::test]
async fn a_closing_pr_a_worker_already_shows_stays_off_the_loose_list() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.tick(1).await;

    board_pass(&h, 1).await;

    assert_eq!(closing_reads(&h), 2, "one read for each of the two reconciles");
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
}

#[tokio::test]
async fn a_deleted_repo_link_does_not_block_a_closing_pr_with_the_same_number() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "side", "role": "ticket"})).await;
    h.fake.set_prs(TICKET, vec![pull_request("acme/deleted", 7, "open")]);
    h.tick(1).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h)[0]["url"], URL);
}

#[tokio::test]
async fn a_worker_claim_frees_a_closing_pr_slot_on_a_full_thread() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    let closing: Vec<_> = (1..=11).map(|n| (REPO, n)).collect();
    for &(repo, n) in &closing {
        h.github.set_pr(repo, n, github_pr(HEAD, "CLEAN", false));
    }
    h.github.set_closing(REPO, 50, &closing);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h).len(), 10);
    assert!(h.app.store.loose_pr_get(REPO, 11).unwrap().is_none());

    h.fake.set_prs(WORKER, vec![pull_request("Acme/Widgets", 1, "open")]);
    h.tick(2).await;
    h.github.set_closing(REPO, 50, &[(REPO, 11), (REPO, 1)]);
    h.app.wf.reconcile().await.unwrap();

    let mut numbers: Vec<_> = loose(&h).iter().map(|p| p["number"].as_u64().unwrap()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (2..=11).collect::<Vec<_>>());

    h.github.update_pr(REPO, 1, json!({"state": "CLOSED", "closedAt": at(3)}));
    h.clock.set(&at(4));
    h.app.wf.reconcile().await.unwrap();
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 2, "open")]);
    h.tick(5).await;
    h.github.set_pr(REPO, 12, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 50, &[(REPO, 12)]);
    h.app.wf.reconcile().await.unwrap();

    assert!(loose(&h).iter().any(|p| p["number"] == 12));
    assert!(h.app.store.loose_pr_get(REPO, 1).unwrap().is_none());
}

#[tokio::test]
async fn a_pr_closed_during_a_ticket_claim_does_not_take_the_last_slot_on_release() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    let closing: Vec<_> = (1..=10).map(|n| (REPO, n)).collect();
    for n in 1..=11 {
        h.github.set_pr(REPO, n, github_pr(HEAD, "CLEAN", false));
    }
    h.github.set_closing(REPO, 41, &closing);
    h.app.wf.reconcile().await.unwrap();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "side", "role": "ticket"})).await;
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 1, "open")]);
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h).len(), 9);

    h.github.update_pr(REPO, 1, json!({"state": "CLOSED", "closedAt": at(3)}));
    h.github.set_closing(REPO, 41, &[(REPO, 11)]);
    h.fake.set_prs(TICKET, vec![]);
    h.tick(4).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h).len(), 10);
    assert!(loose(&h).iter().any(|pr| pr["number"] == 11));
}

#[tokio::test]
async fn a_ticket_claim_frees_a_closing_pr_slot_on_a_full_board() {
    let h = H::new_memory();
    for issue in 1..=20 {
        let url = format!("https://github.com/{REPO}/issues/{issue}");
        report(&h, &format!("mcp:reporter-{issue}"), &url).await;
        let closing: Vec<_> = (1..=10).map(|i| (REPO, 10 * issue + i)).collect();
        for &(repo, n) in &closing {
            h.github.set_pr(repo, n, github_pr(HEAD, "CLEAN", false));
        }
        h.github.set_closing(REPO, issue, &closing);
    }
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(loose(&h).len(), 200);
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 211, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 211)]);
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.loose_pr_get(REPO, 211).unwrap().is_none());

    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "side", "role": "ticket"})).await;
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 11, "open")]);
    h.tick(2).await;
    h.github.set_closing(REPO, 1, &[]);
    h.app.wf.reconcile().await.unwrap();

    let prs = loose(&h);
    assert_eq!(prs.len(), 200);
    assert!(prs.iter().any(|p| p["number"] == 211 && p["thread"] == SOLO));
    assert!(prs.iter().all(|p| p["number"] != 11));
}

#[tokio::test]
async fn closing_prs_past_the_first_page_reach_the_board_up_to_the_thread_cap() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, (1..=100).map(|n| pull_request(REPO, n, "open")).collect());
    for n in 1..=115 {
        h.github.set_pr(REPO, n, github_pr(HEAD, "CLEAN", false));
    }
    let closing: Vec<(&str, u64)> = (1..=115).map(|n| (REPO, n)).collect();
    h.github.set_closing(REPO, 50, &closing);
    h.tick(1).await;

    board_pass(&h, 1).await;

    let prs = loose(&h);
    let mut numbers: Vec<u64> = prs.iter().map(|p| p["number"].as_u64().unwrap()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (101..=110).collect::<Vec<_>>(), "{prs:?}");
    assert!(prs.iter().all(|p| p["thread"] == TICKET && p["source"] == "closes"), "{prs:?}");
    assert_eq!(closing_reads(&h), 4, "two pages for each of the two reconciles");
}

#[tokio::test]
async fn no_closing_read_runs_when_the_board_knows_no_issue() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "PROJ-9", "role": "ticket", "issue": "PROJ-9"})).await;

    board_pass(&h, 1).await;

    assert_eq!(closing_reads(&h), 0, "{:?}", h.github.operations());
}

#[tokio::test]
async fn closing_reads_batch_every_known_issue_into_one_query() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, SOLO, "https://github.com/acme/gadgets/issues/3").await;
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr("acme/gadgets", 9, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing("acme/gadgets", 3, &[("acme/gadgets", 9)]);

    board_pass(&h, 1).await;

    assert_eq!(closing_reads(&h), 2, "one read for each of the two reconciles: {:?}", h.github.operations());
    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!(prs[0]["url"], "https://github.com/acme/gadgets/pull/9");
    assert_eq!(prs[0]["issueRef"], "acme/gadgets#3");
}

#[tokio::test]
async fn a_launched_issue_whose_ticket_closed_feeds_no_closing_read() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    assert!(h.app.store.new_issue_launch("acme/widgets#41").unwrap());
    let ticket = json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(TICKET, "send", json!({"kind": "closed", "body": "done"})).await;

    board_pass(&h, 1).await;

    assert_eq!(closing_reads(&h), 0, "{:?}", h.github.operations());
}

#[tokio::test]
async fn a_closing_pr_a_finished_worker_still_shows_stays_off_the_loose_list() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.tick(1).await;
    h.wf(WORKER, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);

    board_pass(&h, 2).await;

    assert!(h.app.store.link_get(WORKER).unwrap().unwrap().closed);
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
}

#[tokio::test]
async fn a_thread_reporting_a_pr_github_gave_another_reporter_takes_it_over() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, "mcp:other", "https://github.com/acme/widgets/issues/42").await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    assert_eq!(loose(&h)[0]["thread"], SOLO);

    let r = h.wf("mcp:other", "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;

    assert_eq!(r["status"], "loose", "{r}");
    let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!((row.thread.as_str(), row.issue_ref.as_str()), ("mcp:other", "acme/widgets#42"));
    let err = h.wf_err(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert!(err.contains("another thread's report"), "{err}");
}

#[tokio::test]
async fn closing_reads_take_a_hundred_issues_a_pass_in_turn() {
    let h = H::new();
    for n in 1..=150 {
        h.app
            .store
            .new_issue_add(
                &format!("acme/widgets#{n}"),
                &inspan::store::NewIssue {
                    url: format!("https://github.com/acme/widgets/issues/{n}"),
                    repo: REPO.into(),
                    number: n,
                    label: format!("widgets#{n}"),
                    title: None,
                    note: None,
                    thread: SOLO.into(),
                    thread_link: None,
                    thread_title: None,
                    at: at(0),
                    dismissed_at: None,
                    restored_at: None,
                    github: Default::default(),
                },
            )
            .unwrap();
    }

    board_pass(&h, 1).await;

    let read: Vec<Vec<u64>> = h
        .github
        .calls()
        .iter()
        .filter(|c| c["operation"] == "closingPrs")
        .map(|c| {
            let vars = c["variables"].as_object().unwrap();
            let mut ns: Vec<u64> =
                vars.iter().filter(|(k, _)| k.starts_with('n')).filter_map(|(_, v)| v.as_u64()).collect();
            ns.sort();
            ns
        })
        .collect();
    assert_eq!(read.iter().map(Vec::len).collect::<Vec<_>>(), [100, 50], "one read for each of the two reconciles");
    let mut both: Vec<u64> = read.concat();
    both.sort();
    both.dedup();
    assert_eq!(both.len(), 150, "the second pass reads the issues the first left out");
}

#[tokio::test]
async fn a_closing_pr_only_a_reported_link_names_still_shows() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    let mut ln = h.app.store.link_get(WORKER).unwrap().unwrap();
    ln.pr = Some(inspan::store::LinkPr {
        repo: REPO.into(),
        number: 7,
        head: HEAD.into(),
        waiting: false,
        waiting_since: None,
        no_ci: false,
        followups: vec![],
        primary_refused: false,
    });
    h.app.store.link_save(&ln).unwrap();
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    h.tick(1).await;

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.iter().map(|p| p["number"].clone()).collect::<Vec<_>>(), [json!(7)], "{prs:?}");
}

#[tokio::test]
async fn closing_reads_take_one_owner_a_pass() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, SOLO, "https://github.com/globex/gears/issues/3").await;

    board_pass(&h, 1).await;

    let owners: Vec<String> = h
        .github
        .calls()
        .iter()
        .filter(|c| c["operation"] == "closingPrs")
        .map(|c| c["variables"]["o0"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(owners, ["acme", "globex"]);
    assert!(h.github.calls().iter().all(|c| c["variables"].get("o1").is_none()));
}

#[tokio::test]
async fn a_closing_pr_a_worker_off_the_board_has_still_shows() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.wf("mcp:overseer", "init", json!({"role": "overseer", "root": true})).await;
    h.wf(WORKER, "join", json!({"parent": "mcp:overseer", "label": "side", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    h.tick(1).await;

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.iter().map(|p| p["number"].clone()).collect::<Vec<_>>(), [json!(7)], "{prs:?}");
}

#[tokio::test]
async fn a_closing_pr_for_a_launch_still_joining_the_board_shows() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    assert!(h.app.store.new_issue_launch("acme/widgets#41").unwrap());
    let pending = inspan::store::Pending {
        parent: BOARD.into(),
        label: "widgets#41".into(),
        role: "ticket".into(),
        params: h.app.wf.config().link_params("overseer", "ticket").unwrap(),
        at: at(0),
        reported: false,
        thread: None,
        link: None,
        project: None,
        identity: inspan::store::Identity { issue: Some(ISSUE.into()), ..Default::default() },
        brief: None,
        nudged: None,
        unlinked: false,
        launch: Default::default(),
        launch_id: None,
        profile: None,
    };
    h.app.store.pending_put(&pending).unwrap();
    assert!(h.app.store.new_issues().unwrap().is_empty());
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);

    board_pass(&h, 1).await;

    assert_eq!(h.app.store.pending_all().unwrap().len(), 1, "the launch is still joining");
    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!((prs[0]["number"].clone(), prs[0]["thread"].clone()), (json!(7), json!(SOLO)));
}

#[tokio::test]
async fn a_closing_pr_for_a_ticket_named_only_by_label_shows_under_it() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);

    board_pass(&h, 1).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!((prs[0]["thread"].clone(), prs[0]["issueRef"].clone()), (json!(TICKET), json!("Acme/widgets#41")));
}

#[tokio::test]
async fn a_found_pr_moves_to_the_ticket_its_issue_becomes() {
    let h = H::new();
    h.github.set_issue(REPO, github_issue(41, "Verified", &[], T0));
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    assert_eq!(loose(&h)[0]["thread"], SOLO);

    let ticket = json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"});
    h.wf(TICKET, "join", ticket).await;
    board_pass(&h, 2).await;

    let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!((row.thread.as_str(), row.ended_at.as_deref()), (TICKET, None));
    assert_eq!(loose(&h)[0]["ticketThread"], TICKET);
}

#[tokio::test]
async fn a_pr_closing_issues_of_two_threads_stays_with_its_first() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    report(&h, "mcp:other", "https://github.com/globex/gears/issues/3").await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    h.github.set_closing("globex/gears", 3, &[(REPO, 7)]);

    for pass in 1..=3 {
        board_pass(&h, pass).await;
        let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
        assert_eq!((row.thread.as_str(), row.issue_ref.as_str()), (SOLO, "Acme/widgets#41"), "pass {pass}");
    }
}

#[tokio::test]
async fn a_worker_read_does_not_reopen_an_ended_closing_row() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(2)}));
    board_pass(&h, 3).await;
    let ended = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().ended_at.unwrap();

    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "side", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "side PR", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "closedAt": null}));
    h.tick(4).await;
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().ended_at, Some(ended));
    assert!(loose(&h).is_empty());
}

#[tokio::test]
async fn a_closing_pr_reopened_within_the_hour_shows_on_the_next_read() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(2)}));
    board_pass(&h, 3).await;
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));

    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "closedAt": null}));
    board_pass(&h, 5).await;

    let prs = loose(&h);
    assert_eq!(prs.len(), 1, "{prs:?}");
    assert_eq!((prs[0]["number"].clone(), prs[0]["thread"].clone()), (json!(7), json!(SOLO)));
}

#[tokio::test]
async fn a_closing_pr_reopened_after_its_issue_became_a_ticket_comes_back_under_the_ticket() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(2)}));
    board_pass(&h, 3).await;
    assert!(loose(&h).is_empty(), "{:?}", loose(&h));
    for n in 100..110 {
        h.github.set_pr(REPO, n, github_pr(HEAD, "CLEAN", false));
        let mut row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
        (row.number, row.url, row.source, row.ended_at) =
            (n, format!("https://github.com/{REPO}/pull/{n}"), inspan::store::LooseSource::Report, None);
        assert_eq!(h.app.store.loose_pr_admit(&row, true, 10, 200).unwrap(), inspan::store::LooseAdmit::Saved);
    }
    let ticket = json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"});
    h.wf(TICKET, "join", ticket).await;

    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "closedAt": null}));
    board_pass(&h, 5).await;

    let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!((row.thread.as_str(), row.ended_at.as_deref()), (TICKET, None), "{row:?}");
}
