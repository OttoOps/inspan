use crate::common::*;
use inspan::board::{BOARD, CardRef, LaunchArgs};
use inspan::config::{Config, FlowConfig, OptIn};
use inspan::doctor;
use inspan::fake::{Failure, FakeGitHub, Gate, Nth, Rule, github_issue, github_pr, project, pull_request, thread};
use inspan::github::{self, EnsureLabelOutcome, LabelSpec, LinkOutcome, UnlinkOutcome};
use inspan::reach::ReachPoint;
use inspan::report_state::{IssueFacts, ReadOutcome, ReportRead, ReportState};
use inspan::server;
use inspan::store::{AfterLaunch, LaunchAfter};
use serde_json::{Value, json};

const REPORT: &str = "async () => wf.issue({ url: 'https://github.com/Acme/widgets/issues/41', title: 'Fix the grader', note: 'found while testing' })";

fn snapshot(h: &H) -> Value {
    h.app.wf.snapshot().unwrap()
}

fn new_ids(v: &Value) -> Vec<Value> {
    v.as_array().unwrap().iter().map(|i| i["id"].clone()).collect()
}

fn map_widgets(h: &H) {
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:Acme/widgets.git");
}

#[tokio::test]
async fn wf_issue_records_the_issue_with_its_filing_thread_and_time() {
    let h = H::new();
    let r = result(&h.exec_as(WORKER, REPORT).await);
    assert_eq!(r["added"], true);
    assert_eq!(r["message"], "https://github.com/Acme/widgets/issues/41 is on the board's new issues as n1");
    let i = &r["issue"];
    assert_eq!(i["id"], "n1");
    assert_eq!(i["url"], "https://github.com/Acme/widgets/issues/41");
    assert_eq!(i["repo"], "Acme/widgets");
    assert_eq!(i["number"], 41);
    assert_eq!(i["label"], "widgets#41");
    assert_eq!(i["title"], "Fix the grader");
    assert_eq!(i["note"], "found while testing");
    assert_eq!(i["thread"], WORKER);
    assert_eq!(i["threadLink"], format!("https://t3/{WORKER}"));
    assert_eq!(i["threadTitle"], WORKER);
    assert_eq!(i["at"], T0);
    assert_eq!(i["dismissed"], false);
    let s = snapshot(&h);
    assert_eq!(new_ids(&s["newIssues"]), [json!("n1")]);
    assert_eq!(s["counts"]["newIssues"], 1);
    assert_eq!(s["dismissedIssues"], json!([]));
    assert!(h.app.store.link_get(WORKER).unwrap().is_none(), "wf.issue must not need or make a link");
}

#[tokio::test]
async fn wf_issue_needs_a_caller_and_a_real_issue() {
    let h = H::new();
    let out = h.exec("async () => wf.issue({ url: 'Acme/widgets#41' })").await;
    assert!(err_text(&out).contains("caller's T3 thread id"), "{}", out.text);
    let out = h.exec_as(WORKER, "async () => wf.issue({ url: 'not an issue' })").await;
    assert!(err_text(&out).contains("is not a GitHub issue"), "{}", out.text);
    let out = h.exec_as(WORKER, "async () => wf.issue({ url: 'https://github.com/Acme/widgets/pull/42' })").await;
    assert!(err_text(&out).contains("is not a GitHub issue"), "a pull request is not an issue: {}", out.text);
    let long = "x".repeat(301);
    let out = h.exec_as(WORKER, &format!("async () => wf.issue({{ url: 'Acme/widgets#41', title: '{long}' }})")).await;
    assert!(err_text(&out).contains("title is over 300 chars"), "{}", out.text);
    assert!(h.app.store.new_issues().unwrap().is_empty());
}

#[tokio::test]
async fn reporting_the_same_issue_twice_adds_nothing() {
    let h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    let again = result(&h.exec_as(TICKET, "async () => wf.issue({ url: 'acme/WIDGETS#41', title: 'Other' })").await);
    assert_eq!(again["added"], false);
    assert_eq!(again["reason"], "reported");
    assert_eq!(again["issue"]["id"], "n1");
    assert_eq!(again["issue"]["thread"], WORKER);
    assert_eq!(again["issue"]["title"], "Fix the grader");
    assert!(again["message"].as_str().unwrap().contains("already on the board's new issues as n1"), "{again}");
    assert_eq!(h.app.store.new_issues().unwrap().len(), 1);
}

#[tokio::test]
async fn reporting_again_fills_in_a_thread_link_that_t3_could_not_give() {
    let h = H::new();
    h.fake.fail_tool("t3_thread_read");
    let r = result(&h.exec_as(WORKER, REPORT).await);
    assert_eq!(r["added"], true);
    assert_eq!(r["issue"]["thread"], WORKER);
    assert_eq!(r["issue"]["threadLink"], Value::Null);
    h.fake.clear_faults_on("t3_thread_read");
    let again = result(&h.exec_as(TICKET, REPORT).await);
    assert_eq!(again["reason"], "reported");
    assert_eq!(again["issue"]["thread"], WORKER);
    assert_eq!(again["issue"]["threadLink"], format!("https://t3/{WORKER}"));
    assert_eq!(again["issue"]["threadTitle"], WORKER);
}

#[tokio::test]
async fn reporting_an_issue_that_has_a_ticket_adds_nothing() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let r = result(&h.exec_as(WORKER, REPORT).await);
    assert_eq!(r["added"], false);
    assert_eq!(r["reason"], "ticket");
    assert_eq!(r["ticket"]["label"], "widgets#41");
    assert_eq!(r["ticket"]["thread"], TICKET);
    assert!(r["message"].as_str().unwrap().contains("already has a ticket"), "{r}");
    let r = result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'acme/WIDGETS#41' })").await);
    assert_eq!(r["reason"], "ticket", "labels match ignoring case: {r}");
    assert!(h.app.store.new_issues().unwrap().is_empty());

    map_widgets(&h);
    result(&h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#42' })").await);
    let r = result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#42' })").await);
    assert_eq!(r["reason"], "ticket", "a launched ticket that has not joined yet still counts: {r}");
    assert_eq!(r["ticket"]["thread"], "launch:1");
    assert!(h.app.store.new_issues().unwrap().is_empty());
}

#[tokio::test]
async fn new_issues_survive_a_restart() {
    let mut h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    h.reopen();
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n1")]);
    let again = result(&h.exec_as(WORKER, REPORT).await);
    assert_eq!(again["reason"], "reported");
}

fn key_number(key: &str) -> u64 {
    key.rsplit('#').next().unwrap().parse().unwrap()
}

fn read_of(key: &str, asked: &str, at: &str, closed: bool) -> ReportRead {
    let number = key_number(key);
    ReportRead {
        key: key.into(),
        asked: asked.into(),
        number,
        at: at.into(),
        outcome: ReadOutcome::Found(IssueFacts {
            node_id: format!("I_{asked}#{number}"),
            repo_id: format!("R_{asked}"),
            repo: asked.into(),
            number,
            closed,
            closed_at: closed.then(|| at.to_string()),
            created_at: "2026-11-17T11:55:00Z".into(),
        }),
    }
}

fn failed_read(key: &str, at: &str) -> ReportRead {
    ReportRead {
        key: key.into(),
        asked: "Acme/widgets".into(),
        number: key_number(key),
        at: at.into(),
        outcome: ReadOutcome::Failed,
    }
}

#[tokio::test]
async fn reports_read_unknown_until_github_verifies_them_by_their_full_repository() {
    let h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Other/widgets#41' })").await);
    let s = snapshot(&h);
    for i in s["newIssues"].as_array().unwrap() {
        assert_eq!(i["github"]["state"], "unknown", "{i}");
        assert_eq!(i["github"]["checkedAt"], Value::Null, "{i}");
        assert_eq!(i["checkedAtLocal"], Value::Null, "{i}");
    }

    let reads = [
        read_of("acme/widgets#41", "Acme/widgets", &at(30), true),
        read_of("other/widgets#41", "Acme/widgets", &at(30), true),
    ];
    assert_eq!(h.app.wf.apply_report_reads(&reads).await.unwrap(), 1);
    let s = snapshot(&h);
    let by_repo = |repo: &str| s["newIssues"].as_array().unwrap().iter().find(|i| i["repo"] == repo).unwrap().clone();
    let acme = by_repo("Acme/widgets");
    assert_eq!(acme["github"]["state"], "closed");
    assert_eq!(acme["github"]["checkedAt"], at(30));
    assert_eq!(acme["checkedAtLocal"], "05:30 MST");
    assert_eq!(acme["github"]["nodeId"], "I_Acme/widgets#41");
    assert_eq!(acme["github"]["repo"], "Acme/widgets");
    assert_eq!(acme["github"]["history"], json!([{"state": "closed", "seenAt": at(30)}]));
    let other = by_repo("Other/widgets");
    assert_eq!(other["github"]["state"], "unknown", "a read of Acme/widgets#41 says nothing about Other's: {other}");
    assert_eq!(other["github"]["nodeId"], Value::Null);
    assert_eq!(other["github"]["stale"], Value::Null);
    assert_eq!(h.app.wf.apply_report_reads(&reads).await.unwrap(), 0, "the same reads again change nothing");
}

#[tokio::test]
async fn a_report_keeps_its_id_filing_dismissal_and_state_through_a_restart_and_a_re_report() {
    let mut h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), true)]).await.unwrap();
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    h.clock.set(&at(90));
    h.reopen();

    h.app.wf.apply_report_reads(&[failed_read("node:I_Acme/widgets#41", &at(95))]).await.unwrap();
    let again = result(&h.exec_as(TICKET, "async () => wf.issue({ url: 'acme/WIDGETS#41', title: 'Other' })").await);
    assert_eq!(again["reason"], "reported", "{again}");
    let i = &again["issue"];
    assert_eq!(i["id"], "n1");
    assert_eq!(i["thread"], WORKER);
    assert_eq!(i["at"], T0);
    assert_eq!(i["title"], "Fix the grader");
    assert_eq!(i["dismissed"], true);
    assert_eq!(i["github"]["state"], "closed", "a failed read keeps the last known state: {i}");
    assert_eq!(i["github"]["checkedAt"], at(30));
    assert_eq!(i["github"]["stale"], json!({"since": at(95), "last": at(95), "reason": "failed"}));
    assert_eq!(i["checkedAtLocal"], "05:30 MST");
    let s = snapshot(&h);
    assert_eq!(s["newIssues"], json!([]));
    assert_eq!(new_ids(&s["dismissedIssues"]), [json!("n1")]);
    assert_eq!(s["dismissedIssues"][0]["github"]["state"], "closed");
}

#[tokio::test]
async fn a_read_never_undoes_a_dismissal_and_a_restore_keeps_the_read() {
    let h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();
    let s = snapshot(&h);
    assert_eq!(new_ids(&s["dismissedIssues"]), [json!("n1")]);
    assert_eq!(s["dismissedIssues"][0]["github"]["state"], "open");
    h.app.wf.restore_new_issue("n1").await.unwrap();
    let s = snapshot(&h);
    assert_eq!(new_ids(&s["newIssues"]), [json!("n1")]);
    assert_eq!(s["newIssues"][0]["github"]["state"], "open");
    assert_eq!(s["newIssues"][0]["github"]["checkedAt"], at(30));
}

fn found_as(key: &str, asked: &str, at: &str, node: &str, repo: &str, number: u64) -> ReportRead {
    ReportRead {
        key: key.into(),
        asked: asked.into(),
        number: key_number(key),
        at: at.into(),
        outcome: ReadOutcome::Found(IssueFacts {
            node_id: node.into(),
            repo_id: format!("R_{repo}"),
            repo: repo.into(),
            number,
            closed: false,
            closed_at: None,
            created_at: "2026-11-17T11:55:00Z".into(),
        }),
    }
}

#[tokio::test]
async fn wf_issue_resolves_each_filing_before_a_slug_can_be_reused() {
    let mut h = H::new();
    let mut old = github_issue(41, "Original", &[], T0);
    old["id"] = json!("I_old");
    h.github.set_issue("Acme/widgets", old.clone());
    let first = result(&h.exec_as(WORKER, REPORT).await);
    assert_eq!(first["issue"]["github"]["nodeId"], "I_old");
    assert_eq!(first["issue"]["github"]["state"], "unknown");

    h.github.set_issue("Acme/renamed", old);
    h.github.update_issue("Acme/widgets", 41, json!({"id":"I_replacement"}));
    let second = result(&h.exec_as(TICKET, REPORT).await);
    assert_eq!(second["added"], true, "{second}");
    assert_eq!(second["issue"]["github"]["nodeId"], "I_replacement");
    h.reopen();
    let again = result(&h.exec_as(TICKET, "async () => wf.issue({ url: 'Acme/renamed#41' })").await);
    assert_eq!(again["issue"]["id"], "n1");
    assert_eq!(again["issue"]["thread"], WORKER);
    assert_eq!(h.app.store.new_issues().unwrap().len(), 2);
}

#[tokio::test]
async fn a_retry_verifies_an_offline_filing_without_replacing_its_reporter() {
    let h = H::new();
    on_github(&h, "Acme/widgets", 41);
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("offline")));
    assert_eq!(result(&h.exec_as(WORKER, REPORT).await)["added"], true);
    let retry = result(&h.exec_as(TICKET, REPORT).await);
    assert_eq!(retry["added"], false, "{retry}");
    assert_eq!(retry["issue"]["id"], "n1");
    assert_eq!(retry["issue"]["thread"], WORKER);
    assert!(retry["issue"]["github"]["nodeId"].is_string());
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n1")]);
}

#[tokio::test]
async fn a_redirected_retry_keeps_the_offline_filing_in_either_read_order() {
    for reconcile_first in [false, true] {
        let h = H::new();
        result(&h.exec_as(WORKER, REPORT).await);
        on_github(&h, "Acme/new", 41);
        h.github.alias_repo("Acme/widgets", "Acme/new");
        if reconcile_first {
            h.app.wf.reconcile().await.unwrap();
        }
        let retry = result(&h.exec_as(TICKET, REPORT).await);
        assert_eq!(retry["added"], false, "{retry}");
        assert_eq!(retry["issue"]["id"], "n1");
        assert_eq!(retry["issue"]["thread"], WORKER);
        let reports = h.app.store.new_issues().unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].1.github.repo.as_deref(), Some("Acme/new"));
        assert_eq!(reports[0].1.github.node_id.as_deref(), h.github.issue("Acme/new", 41).unwrap()["id"].as_str());
    }
}

#[tokio::test]
async fn an_unverified_filing_cannot_absorb_a_later_issue_at_the_same_address() {
    for reconcile_first in [false, true] {
        let h = H::new();
        result(&h.exec_as(WORKER, REPORT).await);
        h.clock.advance_minutes(1);
        h.github.set_issue("Acme/widgets", github_issue(41, "Replacement", &[], "2026-11-17T12:00:30Z"));
        if reconcile_first {
            h.app.wf.reconcile().await.unwrap();
            let original = h.app.store.new_issue_get(1).unwrap().unwrap();
            assert!(original.github.node_id.is_none());
            assert!(original.github.stale.is_some());
        }
        let retry = result(&h.exec_as(TICKET, REPORT).await);
        assert_eq!(retry["issue"]["id"], "n2", "{retry}");
        assert_eq!(retry["issue"]["thread"], TICKET);
        assert!(retry["issue"]["github"]["nodeId"].is_string());
        h.clock.advance_minutes(1);
        h.app.wf.reconcile().await.unwrap();
        let original = h.app.store.new_issue_get(1).unwrap().unwrap();
        assert!(original.github.node_id.is_none());
        assert_eq!(original.thread, WORKER);
    }
}

#[tokio::test]
async fn a_stalled_node_lookup_leaves_time_to_record_the_issue() {
    let h = H::new();
    h.github.fault(Rule::on("issueNode").gate(&Gate::new()));
    h.fake.fault(Rule::on("t3_thread_read").gate(&Gate::new()));
    let r = result(&h.run(Some(WORKER), REPORT, Some(1000)).await);
    assert_eq!(r["added"], true, "{r}");
    assert!(r["issue"]["github"]["nodeId"].is_null());
    assert_eq!(h.github.operations(), ["issueNode"]);
    assert!(r["issue"]["threadLink"].is_null());
    h.fake.clear_faults_on("t3_thread_read");
    let backfilled = result(&h.exec_as(WORKER, "async () => wf.issue({url:'Acme/widgets#41', sync:false})").await);
    assert_eq!(backfilled["issue"]["threadLink"], format!("https://t3/{WORKER}"));
}

#[tokio::test]
async fn wf_issue_keeps_an_unknown_filing_on_read_failure_and_reconcile_can_verify_it() {
    let h = H::new();
    on_github(&h, "Acme/widgets", 41);
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("offline")));
    let r = result(&h.exec_as(WORKER, "async () => wf.issue({url:'Acme/widgets#41', track:'auth'})").await);
    assert_eq!(r["added"], true, "{r}");
    assert!(r["issue"]["github"]["nodeId"].is_null());
    assert_eq!(r["wiring"]["errors"][0]["op"], "readIssue");
    assert_eq!(h.github.operations().iter().filter(|op| *op == "issueNode").count(), 1);
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    let row = h.app.store.new_issue_get(1).unwrap().unwrap();
    assert_eq!(row.github.state, ReportState::Open);
    assert_eq!(row.github.node_id.as_deref(), h.github.issue("Acme/widgets", 41).unwrap()["id"].as_str());
}

#[tokio::test]
async fn an_issue_wf_file_issues_files_is_reported_with_its_node() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");
    let r = result(
        &h.exec_as(WORKER, r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [{ title: "Filed" }] })"#)
            .await,
    );
    let github = &r["issues"][0]["reported"]["issue"]["github"];
    assert_eq!(github["nodeId"], "I_acme/widgets#1", "{r}");
    assert_eq!(github["repo"], "Acme/widgets");
    assert_eq!(github["number"], 1);
    assert_eq!(github["state"], "unknown", "filing is not a read: {github}");
}

#[tokio::test]
async fn filing_at_a_reused_slug_keeps_both_verified_reports() {
    let mut h = H::new();
    h.github.add_repo("Acme/widgets");
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#1' })").await);
    let verified = found_as("acme/widgets#1", "Acme/widgets", &at(1), "I_old", "Acme/widgets", 1);
    h.app.wf.apply_report_reads(&[verified]).await.unwrap();
    let r = result(
        &h.exec_as(TICKET, r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [{ title: "Filed" }] })"#)
            .await,
    );
    let reported = &r["issues"][0]["reported"];
    assert_eq!(reported["added"], true, "{r}");
    assert_eq!(reported["issue"]["id"], "n2");
    h.github.update_issue("Acme/widgets", 1, json!({"id": reported["issue"]["github"]["nodeId"]}));
    h.reopen();
    h.clock.set(&at(40));
    h.app.wf.reconcile().await.unwrap();
    let rows = h.app.store.new_issues().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].1.github.node_id.as_deref(), Some("I_old"));
    assert_eq!(rows[0].1.github.checked_at, Some(at(1)));
    assert!(rows[0].1.github.stale.is_some());
    assert_eq!(rows[1].1.github.node_id.as_deref(), Some("I_acme/widgets#1"));
    assert_eq!(rows[1].1.github.state, ReportState::Open);
    assert_eq!(rows[1].1.github.stale, None);
}

#[tokio::test]
async fn reporting_at_a_reused_slug_and_restoring_by_the_new_name_keep_both_ids() {
    let h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    let moved = found_as("acme/widgets#41", "Acme/widgets", &at(1), "I_old", "Acme/new", 41);
    h.app.wf.apply_report_reads(&[moved]).await.unwrap();
    let fresh = result(&h.exec_as(TICKET, REPORT).await);
    assert_eq!(fresh["added"], true, "{fresh}");
    assert_eq!(fresh["issue"]["id"], "n2");
    assert!(h.app.store.new_issue_launch_seq(1).unwrap());
    let back = result(&h.exec_as(TICKET, "async () => wf.issue({ url: 'Acme/new#41' })").await);
    assert_eq!(back["restored"], true, "{back}");
    assert_eq!(back["issue"]["id"], "n1");
    assert_eq!(back["issue"]["thread"], WORKER);
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n2"), json!("n1")]);
}

#[tokio::test]
async fn filing_matches_a_renamed_report_by_node_even_when_its_old_slug_is_occupied() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/old#9' })").await);
    let verified = found_as("acme/old#9", "Acme/old", &at(1), "I_acme/widgets#1", "Acme/old", 9);
    h.app.wf.apply_report_reads(&[verified]).await.unwrap();
    assert!(h.app.store.new_issue_launch_seq(1).unwrap());
    let mut other = h.app.store.launched_reports().unwrap().remove(0);
    other.github.node_id = Some("I_other".into());
    h.app.store.new_issue_add("acme/old#9", &other).unwrap();
    let r = result(
        &h.exec_as(TICKET, r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [{ title: "Filed" }] })"#)
            .await,
    );
    let back = &r["issues"][0]["reported"];
    assert_eq!(back["restored"], true, "{back}");
    assert_eq!(back["issue"]["id"], "n1");
    assert_eq!(back["issue"]["thread"], WORKER);
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n2"), json!("n1")]);
}

#[tokio::test]
async fn a_report_without_a_node_never_guesses_between_two_verified_issues() {
    let h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    let mut first = h.app.store.new_issue_get(1).unwrap().unwrap();
    first.github.node_id = Some("I_first".into());
    h.app.store.new_issue_update(1, &first).unwrap();
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    first.github.node_id = Some("I_second".into());
    assert_eq!(h.app.store.new_issue_add("acme/widgets#41", &first).unwrap(), Some(2));
    assert!(h.app.store.new_issue_launch_seq(2).unwrap());
    let fresh = result(&h.exec_as(TICKET, REPORT).await);
    assert_eq!(fresh["issue"]["id"], "n3", "{fresh}");
    assert!(fresh["issue"]["github"]["nodeId"].is_null());
    let again = result(&h.exec_as(TICKET, REPORT).await);
    assert_eq!(again["issue"]["id"], "n3");
    assert_eq!(h.app.store.launched_reports().unwrap().len(), 1);
}

#[tokio::test]
async fn launching_a_reused_slug_leaves_the_only_verified_report_in_place_even_on_legacy_replay() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();
    let mut current = github_issue(41, "Current", &[], T0);
    current["id"] = json!("I_replacement");
    h.github.set_issue("Acme/widgets", current);
    result(&h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await);
    let pending = h.app.store.pending_all().unwrap().remove(0);
    assert_eq!(pending.identity.issue_node.as_deref(), Some("I_replacement"));
    assert_eq!(pending.launch.new_issue_seq, None);
    assert!(h.app.store.new_issue_get(1).unwrap().is_some());
    queue_status_move(&h);
    h.app.wf.resume_launches().await.unwrap();
    assert!(h.app.store.new_issue_get(1).unwrap().is_some());
    assert!(h.app.store.launched_reports().unwrap().is_empty());
}

#[tokio::test]
async fn a_launch_through_an_old_redirect_follows_the_node_and_keeps_its_close_policy_on_retry() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    let moved = found_as("acme/widgets#41", "Acme/widgets", &at(1), "I_old", "Acme/new", 41);
    h.app.wf.apply_report_reads(&[moved]).await.unwrap();
    let mut current = github_issue(41, "Moved", &[], T0);
    current["id"] = json!("I_old");
    current["state"] = json!("CLOSED");
    h.github.set_issue("Acme/new", current);
    h.github.alias_repo("Acme/widgets", "Acme/new");
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 restarting")));
    let out = h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await;
    assert!(out.text.contains("did not confirm launching"), "{}", out.text);
    let p = h.app.store.pending_all().unwrap().remove(0);
    assert_eq!(p.identity.issue_node.as_deref(), Some("I_old"));
    assert_eq!(p.launch.new_issue_seq, Some(1));
    h.app.wf.resume_launches().await.unwrap();
    assert!(h.app.store.new_issues().unwrap().is_empty());
    let p = h.app.store.pending_all().unwrap().remove(0);
    h.fake.put(thread(p.thread.as_deref().unwrap(), "error", T0));
    let retry = h.app.wf.retry_launch(&p.label, p.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(retry["ok"], true, "{retry}");
    let p = h.app.store.pending_all().unwrap().remove(0);
    let drop = h.app.wf.drop_launch(&p.label, p.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(drop["report"], "n1", "{drop}");
}

#[tokio::test]
async fn a_slug_launch_and_drop_follow_the_current_node_past_an_unverified_report() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    let mut verified = h.app.store.new_issue_get(1).unwrap().unwrap();
    verified.github.node_id = Some("I_current".into());
    assert_eq!(h.app.store.new_issue_add("acme/widgets#41", &verified).unwrap(), Some(2));
    let launch = "async () => wf.launchTicket({ issue: 'acme/widgets#41' })";
    let refused = h.exec(launch).await;
    assert!(err_text(&refused).contains("from GitHub failed"), "{}", refused.text);
    assert_eq!(h.app.store.new_issues().unwrap().len(), 2);
    let mut current = github_issue(41, "Current", &[], T0);
    current["id"] = json!("I_current");
    h.github.set_issue("Acme/widgets", current);
    let out = result(&h.exec(launch).await);
    assert_eq!(out["ok"], true, "{out}");
    let pending = h.app.store.pending_all().unwrap().remove(0);
    assert_eq!(pending.identity.issue_node.as_deref(), Some("I_current"));
    assert_eq!(pending.launch.new_issue_seq, Some(2));
    assert!(h.app.store.new_issue_get(1).unwrap().is_some());
    assert!(h.app.store.new_issue_get(2).unwrap().is_none());
    let dropped = h.app.wf.drop_launch(&pending.label, pending.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(dropped["report"], "n2", "{dropped}");
}

#[tokio::test]
async fn a_slug_launch_restores_the_report_verified_under_a_new_name_while_archived() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    let moved = found_as("acme/widgets#41", "Acme/widgets", &at(1), "I_old", "Acme/new", 41);
    result(&h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await);
    let p = h.app.store.pending_all().unwrap().remove(0);
    assert_eq!(p.launch.new_issue_seq, Some(1));
    h.app.wf.apply_report_reads(&[moved]).await.unwrap();
    let dropped = h.app.wf.drop_launch(&p.label, p.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(dropped["report"], "n1", "{dropped}");
    assert_eq!(h.app.store.new_issue_get(1).unwrap().unwrap().github.node_id.as_deref(), Some("I_old"));
}

#[tokio::test]
async fn verifying_an_old_redirect_cannot_bypass_the_original_dismissal() {
    let h = H::new();
    result(&h.exec_as(WORKER, REPORT).await);
    let moved = found_as("acme/widgets#41", "Acme/widgets", &at(1), "I_old", "Acme/new", 41);
    h.app.wf.apply_report_reads(std::slice::from_ref(&moved)).await.unwrap();
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    result(&h.exec_as(TICKET, REPORT).await);
    h.app.wf.apply_report_reads(&[moved]).await.unwrap();
    assert!(h.app.store.new_issue_get(2).unwrap().unwrap().dismissed_at.is_some());
    assert_eq!(snapshot(&h)["newIssues"], json!([]));
}

#[tokio::test]
async fn a_filed_issue_is_not_given_a_report_an_older_release_left_launched_of_another_node() {
    let h = H::new();
    map_widgets(&h);
    h.github.add_repo("Acme/widgets");
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#1', title: 'Before the rename' })").await);
    let verified = found_as("acme/widgets#1", "Acme/widgets", &at(30), "I_old", "Acme/widgets", 1);
    h.app.wf.apply_report_reads(&[verified]).await.unwrap();
    assert!(h.app.store.new_issue_launch_seq(1).unwrap());

    let r = result(
        &h.exec_as(TICKET, r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [{ title: "Filed" }] })"#)
            .await,
    );
    let reported = &r["issues"][0]["reported"];
    assert_eq!(reported["added"], true, "{r}");
    assert_eq!(reported["restored"], Value::Null);
    assert_eq!(reported["issue"]["id"], "n2");
    assert_eq!(reported["issue"]["thread"], TICKET);
    let launched = h.app.store.launched_reports().unwrap();
    assert_eq!(launched.len(), 1, "the first report stays launched");
    assert_eq!(launched[0].github.node_id.as_deref(), Some("I_old"));
}

#[tokio::test]
async fn a_filed_issue_is_not_given_a_report_an_older_release_left_launched_never_verified() {
    let h = H::new();
    map_widgets(&h);
    h.github.add_repo("Acme/widgets");
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#1', title: 'Before the rename' })").await);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await);
    let p = h.app.store.pending_all().unwrap().remove(0);
    h.app.store.pending_remove(BOARD, &p.label).unwrap();

    let r = result(
        &h.exec_as(TICKET, r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [{ title: "Filed" }] })"#)
            .await,
    );
    let reported = &r["issues"][0]["reported"];
    assert_eq!(reported["added"], true, "{r}");
    assert_eq!(reported["restored"], Value::Null);
    assert_eq!(reported["issue"]["id"], "n2");
    assert_eq!(reported["issue"]["thread"], TICKET);
    let launched = h.app.store.launched_reports().unwrap();
    assert_eq!(launched.len(), 1, "the first report stays launched");
    assert_eq!(launched[0].title.as_deref(), Some("Before the rename"));
}

#[tokio::test]
async fn a_re_report_under_the_name_github_moved_the_issue_to_adds_nothing() {
    let h = H::new();
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/old#4' })").await);
    h.app.wf.apply_report_reads(&[found_as("acme/old#4", "Acme/old", &at(30), "I_4", "Acme/new", 4)]).await.unwrap();
    let again = result(&h.exec_as(TICKET, "async () => wf.issue({ url: 'Acme/new#4' })").await);
    assert_eq!(again["added"], false, "{again}");
    assert_eq!(again["reason"], "reported");
    assert_eq!(again["issue"]["id"], "n1");
    assert_eq!(h.app.store.new_issues().unwrap().len(), 1);
}

#[tokio::test]
async fn a_ticket_at_the_place_github_moved_the_issue_to_takes_the_report_off_the_list() {
    let h = H::new();
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/old#4' })").await);
    h.app.wf.apply_report_reads(&[found_as("acme/old#4", "Acme/old", &at(30), "I_4", "Acme/new", 4)]).await.unwrap();
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "new#4", "role": "ticket", "issue": "Acme/new#4"})).await;
    let s = snapshot(&h);
    assert_eq!(s["newIssues"], json!([]), "{s}");
    assert_eq!(s["counts"]["newIssues"], 0);
}

#[tokio::test]
async fn a_ticket_for_another_issue_at_a_moved_reports_old_address_leaves_it_listed_and_read() {
    let h = H::new();
    let mut moved = github_issue(4, "Issue 4", &[], CREATED);
    moved["id"] = json!("I_4");
    h.github.set_issue("Acme/new", moved);
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/old#4' })").await);
    h.app.wf.apply_report_reads(&[found_as("acme/old#4", "Acme/old", &at(30), "I_4", "Acme/new", 4)]).await.unwrap();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "old#4", "role": "ticket", "issue": "Acme/old#4"})).await;
    pin_node(&h, "I_other").await;
    assert_eq!(disposition_in(&h, "Acme/old", 4), "triage/open", "the ticket works on another issue");

    h.github.update_issue("Acme/new", 4, json!({"state": "CLOSED", "closedAt": at(40)}));
    h.clock.set(&at(400));
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(disposition_in(&h, "Acme/old", 4), "closed/closed", "the report is still read: {:?}", state_reads(&h));
}

#[tokio::test]
async fn a_report_an_older_release_left_launched_comes_back_as_first_reported() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();
    let mut current = github_issue(41, "Current", &[], T0);
    current["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", current);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#41' })").await);
    assert!(h.app.store.new_issues().unwrap().is_empty());
    h.app.wf.apply_report_reads(&[read_of("node:I_Acme/widgets#41", "Acme/widgets", &at(40), true)]).await.unwrap();
    let p = h.app.store.pending_all().unwrap().remove(0);
    h.app.store.pending_remove(BOARD, &p.label).unwrap();
    h.clock.set(&at(60));

    let back = result(&h.exec_as(TICKET, "async () => wf.issue({ url: 'acme/widgets#41', title: 'Other' })").await);
    assert_eq!(back["added"], true, "{back}");
    assert_eq!(back["restored"], true);
    assert_eq!(back["message"], "https://github.com/Acme/widgets/issues/41 is back on the board's new issues as n1");
    let i = &back["issue"];
    assert_eq!(i["id"], "n1");
    assert_eq!(i["thread"], WORKER);
    assert_eq!(i["at"], T0);
    assert_eq!(i["title"], "Fix the grader");
    assert_eq!(i["github"]["state"], "closed", "a read of a launched report is kept: {i}");
    let states: Vec<Value> = i["github"]["history"].as_array().unwrap().iter().map(|c| c["state"].clone()).collect();
    assert_eq!(states, [json!("open"), json!("closed")]);
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n1")]);
    assert!(h.app.store.launched_reports().unwrap().is_empty());
    let again = result(&h.exec_as(TICKET, REPORT).await);
    assert_eq!(again["reason"], "reported");
    assert_eq!(again["issue"]["id"], "n1");
}

#[tokio::test]
async fn a_launch_that_ends_before_its_thread_joins_puts_its_report_back_on_the_list() {
    let mut h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#41' })").await);
    assert_eq!(snapshot(&h)["newIssues"], json!([]), "the launch is the report's route");
    h.tick(76).await;
    let stuck = h.app.store.pending_all().unwrap().remove(0);
    h.app.wf.retry_launch(&stuck.label, stuck.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(snapshot(&h)["newIssues"], json!([]), "a retry launches it again, so the report stays off");
    assert_eq!(h.app.store.launched_reports().unwrap().len(), 1);

    let retried = h.app.store.pending_all().unwrap().remove(0);
    h.fake.archive(retried.thread.as_deref().unwrap());
    assert_eq!(h.tick(77).await, vec!["dropped pending widgets#41: thread was archived"]);
    let back = entry(&h, "Acme/widgets", 41);
    assert_eq!((&back["id"], &back["at"]), (&json!("n1"), &json!(T0)), "the first report, as filed: {back}");
    assert_eq!(disposition(&h, 41), "triage/unchecked");
    assert!(h.app.store.launched_reports().unwrap().is_empty());
    let notes = h.app.store.msgs_recent(&["note"], &[BOARD.to_string()], 20).unwrap();
    assert!(notes.iter().any(|m| m.body.ends_with("Its report is back on New issues as n1.")), "{notes:?}");
    h.reopen();
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n1")]);
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);

    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#41' })").await);
    let p = h.app.store.pending_all().unwrap().remove(0);
    let dropped = h.app.wf.drop_launch(&p.label, p.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(dropped["report"], "n1", "{dropped}");
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n1")]);
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn a_launch_that_knows_the_issues_node_puts_back_the_unchecked_report_it_took() {
    let h = H::new();
    map_widgets(&h);
    let mut issue = github_issue(41, "Fix the grader", &[], T0);
    issue["id"] = json!("I_41");
    h.github.set_issue("Acme/widgets", issue);
    result(&h.exec_as(WORKER, REPORT).await);
    let out = h.app.wf.launch_ticket(launch_args_with_node("Acme/widgets#41", "I_41")).await.unwrap();
    assert_eq!(snapshot(&h)["newIssues"], json!([]), "{out}");
    let p = h.app.store.pending_all().unwrap().remove(0);
    assert_eq!(p.identity.issue_node.as_deref(), Some("I_41"));
    let dropped = h.app.wf.drop_launch(&p.label, p.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(dropped["report"], "n1", "no read has given the report a node to compare: {dropped}");
    assert_eq!(disposition(&h, 41), "triage/unchecked");
}

#[tokio::test]
async fn a_stuck_launch_the_doctor_drops_puts_its_report_back_on_the_list() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#41' })").await);
    h.clock.set(&at(90));
    let fixed = doctor::pending(&h.app.store, &*h.clock, true);
    assert!(fixed.warnings[0].ends_with("put report n1 back on New issues"), "{:?}", fixed.warnings);
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n1")]);
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn a_launched_issue_closed_after_its_ticket_finished_comes_back_when_it_reopens() {
    let mut h = H::new();
    on_github(&h, "Acme/widgets", 41);
    result(&h.exec_as(WORKER, REPORT).await);
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.new_issue_launch("acme/widgets#41").unwrap());
    let ticket = json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"});
    h.wf(TICKET, "join", ticket).await;
    h.clock.set(&at(370));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(state_reads(&h).len(), 1, "its open ticket owns the issue, so the report is not read");

    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "stopped short"})).await;
    h.clock.set(&at(400));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(state_reads(&h).len(), 2, "a finished ticket's report is read");
    assert_eq!(h.app.store.launched_reports().unwrap().len(), 1, "open at handoff, it stays launched");
    assert_eq!(snapshot(&h)["newIssues"], json!([]));
    let card = h.app.wf.cards().unwrap().remove(0);
    assert_eq!(card.open_issue.as_ref().map(|o| o.issue.as_str()), Some("acme/widgets#41"), "{card:?}");
    h.app.wf.dismiss(&card.id).await.unwrap();

    h.github.update_issue("Acme/widgets", 41, json!({"state": "CLOSED", "closedAt": at(410)}));
    h.clock.advance_minutes(360);
    h.app.wf.reconcile().await.unwrap();
    let launched = h.app.store.launched_reports().unwrap();
    assert_eq!(launched[0].github.state, ReportState::Closed, "{launched:?}");
    assert_eq!(snapshot(&h)["newIssues"], json!([]));

    h.github.update_issue("Acme/widgets", 41, json!({"state": "OPEN", "closedAt": null}));
    h.reopen();
    h.clock.advance_minutes(300);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.app.store.launched_reports().unwrap().len(), 1, "a launched report is read every six hours");
    h.clock.advance_minutes(60);
    h.app.wf.reconcile().await.unwrap();
    let back = entry(&h, "Acme/widgets", 41);
    assert_eq!(back["id"], "n1", "{back}");
    assert_eq!(disposition(&h, 41), "triage/reopened");
    assert!(h.app.store.launched_reports().unwrap().is_empty());
    let notes = h.app.store.msgs_recent(&["note"], &[BOARD.to_string()], 20).unwrap();
    let said =
        "acme/widgets#41 reopened on GitHub after its ticket finished, so its report is back on New issues as n1.";
    assert!(notes.iter().any(|m| m.body == said), "{notes:?}");
    h.reopen();
    assert_eq!(disposition(&h, 41), "triage/reopened");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn a_loose_pr_for_another_issue_at_a_moved_reports_old_address_leaves_it_in_triage() {
    const SOLO: &str = "mcp:solo";
    let h = H::build(Vec::new(), Config::from_value(json!({"board": {"reconcileIdleMinutes": 0}})).unwrap());
    h.fake.put(thread(SOLO, "idle", T0));
    result(&h.exec_as(SOLO, "async () => wf.issue({ url: 'Acme/old#4' })").await);
    h.app
        .wf
        .apply_report_reads(&[found_as("acme/old#4", "Acme/old", &at(30), "I_other", "Acme/old", 4)])
        .await
        .unwrap();
    assert!(h.app.store.new_issue_launch("acme/old#4").unwrap());
    let mut moved = h.app.store.launched_reports().unwrap().remove(0);
    moved.thread = WORKER.into();
    moved.github.node_id = Some("I_4".into());
    moved.github.repo = Some("Acme/new".into());
    h.app.store.new_issue_add("acme/old#4", &moved).unwrap();
    h.fake.set_prs(SOLO, vec![pull_request("Acme/old", 9, "open")]);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(h.app.store.loose_prs().unwrap().len(), 1, "the PR is on the board for SOLO's report");

    assert_eq!(disposition_in(&h, "Acme/old", 4), "triage/open", "{}", entry(&h, "Acme/old", 4));
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn a_finished_workers_open_pr_under_a_settled_ticket_routes_the_report_through_a_restart() {
    const W: &str = "mcp:worker-a";
    const HEAD: &str = "1111111111111111111111111111111111111111";
    let mut h = H::new();
    h.fake.put(thread(W, "idle", T0));
    on_github(&h, "Acme/widgets", 42);
    report_issue(&h, "Acme/widgets", 42).await;
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "Acme/widgets#50"}))
        .await;
    let w = json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker", "issue": "Acme/widgets#42",
                   "parentIssue": "Acme/widgets#50"});
    h.wf(W, "join", w).await;
    h.fake.set_prs(W, vec![pull_request("Acme/widgets", 7, "open")]);
    h.github.set_pr("acme/widgets", 7, github_pr(HEAD, "CLEAN", false));
    let publishing = "Publishing: pr skill; passes: none configured";
    h.wf(W, "pr", json!({"event": "opened", "repo": "acme/widgets", "pr": 7, "head": HEAD, "publishing": publishing}))
        .await;
    h.tick(1).await;
    h.app.wf.reconcile().await.unwrap();
    h.wf(W, "send", json!({"kind": "handoff", "body": "done, PR 7 open"})).await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    let mut settled = h.app.store.link_get(TICKET).unwrap().unwrap();
    settled.settled_at = Some(at(2));
    h.app.store.link_save(&settled).unwrap();
    assert_eq!(disposition(&h, 42), "routed/pr");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 0);

    h.reopen();
    let cold = entry(&h, "Acme/widgets", 42);
    assert_eq!(disposition(&h, 42), "routed/pr", "the PR the worker reported, as last read: {cold}");
    assert_eq!(cold["why"], "PR #7 from worker #50 PR 1/1 under widgets#50 was open when inspan last read it.");
    assert_eq!(cold["route"]["url"], "https://github.com/acme/widgets/pull/7");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 0);

    h.clock.set(&at(3));
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(disposition(&h, 42), "routed/pr", "the first read after the restart finds it still open");

    h.fake.set_prs(W, vec![pull_request("Acme/widgets", 7, "merged")]);
    h.clock.set(&at(4));
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(
        disposition(&h, 42),
        "triage/coverageEnded",
        "the watcher reads the worker under the settled ticket again"
    );
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn a_finished_workers_open_follow_up_pr_routes_the_report_through_a_restart() {
    const W: &str = "mcp:worker-a";
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const NEXT: &str = "2222222222222222222222222222222222222222";
    let mut h = H::new();
    h.fake.put(thread(W, "idle", T0));
    on_github(&h, "Acme/widgets", 42);
    report_issue(&h, "Acme/widgets", 42).await;
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "Acme/widgets#50"}))
        .await;
    let w = json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker", "issue": "Acme/widgets#42",
                   "parentIssue": "Acme/widgets#50"});
    h.wf(W, "join", w).await;
    h.fake.set_prs(W, vec![pull_request("Acme/widgets", 5, "open"), pull_request("Acme/widgets", 6, "open")]);
    h.github.set_pr("acme/widgets", 5, github_pr(HEAD, "CLEAN", false));
    h.github.set_pr("acme/widgets", 6, github_pr(NEXT, "CLEAN", false));
    let publishing = "Publishing: pr skill; passes: none configured";
    for (pr, head) in [(5, HEAD), (6, NEXT)] {
        let opened =
            json!({"event": "opened", "repo": "acme/widgets", "pr": pr, "head": head, "publishing": publishing});
        h.wf(W, "pr", opened).await;
    }
    h.tick(1).await;
    h.app.wf.reconcile().await.unwrap();
    let mut merged = github_pr(HEAD, "CLEAN", false);
    merged["state"] = json!("MERGED");
    merged["mergedAt"] = json!(at(2));
    h.github.set_pr("acme/widgets", 5, merged);
    h.fake.set_prs(W, vec![pull_request("Acme/widgets", 5, "merged"), pull_request("Acme/widgets", 6, "open")]);
    h.clock.set(&at(2));
    h.app.wf.reconcile().await.unwrap();
    h.wf(W, "send", json!({"kind": "handoff", "body": "done, PR 6 open"})).await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    let mut settled = h.app.store.link_get(TICKET).unwrap().unwrap();
    settled.settled_at = Some(at(3));
    h.app.store.link_save(&settled).unwrap();
    assert_eq!(disposition(&h, 42), "routed/pr");

    h.reopen();
    let cold = entry(&h, "Acme/widgets", 42);
    assert_eq!(disposition(&h, 42), "routed/pr", "the open follow-up, as last read: {cold}");
    assert_eq!(cold["route"]["label"], "PR #6");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 0);
}

#[tokio::test]
async fn a_sub_issue_the_flow_holds_for_its_parents_open_ticket_is_routed_to_that_ticket() {
    let mut h = H::build(Vec::new(), flow_config());
    h.github.add_repo(FLOWING);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.github.set_issue(FLOWING, github_issue(1, "Parent", &[], CREATED));
    h.github.set_issue(FLOWING, github_issue(2, "Child", &["flow"], CREATED));
    h.github.set_parent(FLOWING, 2, (FLOWING, 1));
    report_issue(&h, FLOWING, 2).await;
    let mut parent = thread(TICKET, "running", T0);
    parent["projectId"] = json!("p-widgets");
    h.fake.put(parent);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#1", "role": "ticket", "issue": "acme/widgets#1"}))
        .await;
    h.app.wf.board_tick().await.unwrap();
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();

    let held = entry(&h, FLOWING, 2);
    assert_eq!(disposition_in(&h, FLOWING, 2), "routed/ticket", "{held}");
    assert_eq!((&held["route"]["label"], &held["route"]["thread"]), (&json!("widgets#1"), &json!(TICKET)));
    assert_eq!(held["why"], "The flow holds it for ticket widgets#1, which is open for its parent acme/widgets#1.");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 0);
    h.reopen();
    assert_eq!(disposition_in(&h, FLOWING, 2), "routed/ticket", "the hold survives a restart");

    h.wf(TICKET, "send", json!({"kind": "closed", "body": "stopped"})).await;
    assert_ne!(disposition_in(&h, FLOWING, 2), "routed/ticket", "a finished ticket holds nothing");
    h.config = Config::default();
    h.reopen();
    assert_eq!(disposition_in(&h, FLOWING, 2), "triage/open");
}

struct Srv {
    base: String,
    http: reqwest::Client,
    h: H,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Srv {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

const CREATED: &str = "2026-11-17T11:55:00Z";

fn on_github(h: &H, repo: &str, number: u64) {
    h.github.set_issue(repo, github_issue(number, &format!("Issue {number}"), &[], CREATED));
}

async fn report_issue(h: &H, repo: &str, number: u64) {
    result(&h.exec_as(WORKER, &format!("async () => wf.issue({{ url: '{repo}#{number}' }})")).await);
}

fn state_reads(h: &H) -> Vec<Value> {
    h.github.calls().into_iter().filter(|c| c["operation"] == "reportStates").collect()
}

fn entry(h: &H, repo: &str, number: u64) -> Value {
    let s = snapshot(h);
    let all = s["newIssues"].as_array().unwrap().iter().chain(s["dismissedIssues"].as_array().unwrap());
    all.into_iter().find(|i| i["repo"] == repo && i["number"] == number).cloned().unwrap()
}

fn states(history: &Value) -> Vec<(String, String)> {
    let changes = history.as_array().unwrap().iter();
    changes.map(|c| (c["state"].as_str().unwrap().into(), c["seenAt"].as_str().unwrap().into())).collect()
}

fn change(state: &str, minutes: i64) -> (String, String) {
    (state.into(), at(minutes))
}

#[tokio::test]
async fn a_mixed_batch_moves_only_the_reports_github_answered_for() {
    let mut h = H::new();
    const COVERING: &str = "mcp:worker-2";
    h.fake.put(thread(COVERING, "idle", T0));
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"}))
        .await;
    let worker =
        json!({"parent": TICKET, "label": "#50 PR 1/2", "role": "worker", "issue": "acme/widgets#45", "part": "1/2"});
    h.wf(COVERING, "join", worker).await;
    h.fake.set_prs(COVERING, vec![pull_request("acme/widgets", 6, "merged")]);
    h.tick(0).await;
    for n in 41..=45 {
        report_issue(&h, "Acme/widgets", n).await;
        on_github(&h, "Acme/widgets", n);
    }
    h.github.update_issue("Acme/widgets", 42, json!({"state": "CLOSED", "closedAt": T0}));

    h.clock.set(&at(1));
    let gate = Gate::new();
    h.github.fault(Rule::on("reportStates").gate(&gate));
    let dismiss = async {
        gate.arrived().await;
        h.app.wf.dismiss_new_issue("n4").await.unwrap();
        gate.release();
    };
    let (pass, ()) = tokio::join!(h.app.wf.reconcile(), dismiss);
    pass.unwrap();
    h.github.clear_faults();
    assert_eq!(state_reads(&h).len(), 1);
    let first = &state_reads(&h)[0]["variables"];
    assert_eq!((first["ro0"].as_str(), first["in0"].as_u64()), (Some("Acme"), Some(41)), "{first}");
    assert!(
        first["id0"].is_null() && first["in4"] == 45,
        "every report is unverified, so each is asked by slug: {first}"
    );
    for n in [41, 43, 45] {
        let i = entry(&h, "Acme/widgets", n);
        assert_eq!(i["github"]["state"], "open", "{i}");
        assert_eq!(i["github"]["checkedAt"], at(1), "{i}");
        assert_eq!(states(&i["github"]["history"]), [change("open", 1)], "{i}");
    }
    let closed = entry(&h, "Acme/widgets", 42);
    assert_eq!(closed["github"]["state"], "closed", "closed outside inspan: {closed}");
    assert_eq!(closed["github"]["closedAt"], T0);
    assert_eq!(closed["dismissed"], false, "a closed report is never dismissed for you: {closed}");
    let dismissed = entry(&h, "Acme/widgets", 44);
    assert_eq!(dismissed["dismissed"], true, "the dismissal made during the read stands: {dismissed}");
    assert_eq!(dismissed["github"]["state"], "open", "{dismissed}");
    let covered = entry(&h, "Acme/widgets", 45);
    assert_eq!(covered["coveredBy"][0]["kind"], "merged", "{covered}");
    assert_eq!(covered["github"]["state"], "open", "a merged pull request does not close the issue: {covered}");
    assert_eq!(dispositions(&h, 41..=44), ["triage/open", "closed/closed", "triage/open", "dismissed/dismissed"]);
    assert_eq!(disposition(&h, 45), "routed/worker", "its worker is still open");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 2, "#41 and #43 wait; #42 closed, #44 dismissed, #45 covered");

    h.github.update_issue("Acme/widgets", 41, json!({"state": "CLOSED", "closedAt": at(10)}));
    h.github.update_issue("Acme/widgets", 42, json!({"state": "OPEN", "closedAt": null}));
    h.github.fault(Rule::on("reportStates.issue").target("acme/widgets#43").fail(Failure::refused("timeout")));
    h.clock.set(&at(20));
    h.reopen();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(state_reads(&h).len(), 1, "a restart keeps when each report was read, so none is read early");

    h.clock.set(&at(40));
    h.app.wf.reconcile().await.unwrap();
    let second = &state_reads(&h)[1]["variables"];
    let asked: Vec<&str> = (0..3).filter_map(|k| second[format!("id{k}")].as_str()).collect();
    assert_eq!(asked.len(), 3, "the open reports, by the node the first read verified: {second}");
    assert!(second["id3"].is_null() && second["ro0"].is_null(), "{second}");
    let closed = entry(&h, "Acme/widgets", 41);
    assert_eq!(closed["github"]["state"], "closed", "{closed}");
    assert_eq!(closed["github"]["closedAt"], at(10));
    assert_eq!(states(&closed["github"]["history"]), [change("open", 1), change("closed", 40)]);
    assert_eq!(entry(&h, "Acme/widgets", 42)["github"]["state"], "closed", "a closed report waits its longer turn");
    let failed = entry(&h, "Acme/widgets", 43);
    assert_eq!(failed["github"]["state"], "open", "a failed read keeps the last known state: {failed}");
    assert_eq!(failed["github"]["checkedAt"], at(1));
    assert_eq!(failed["github"]["stale"], json!({"since": at(40), "last": at(40), "reason": "failed"}));
    assert_eq!(entry(&h, "Acme/widgets", 44)["github"]["checkedAt"], at(1), "a dismissed report is not read again");

    h.github.clear_faults();
    h.clock.set(&at(361));
    h.app.wf.reconcile().await.unwrap();
    let reopened = entry(&h, "Acme/widgets", 42);
    assert_eq!(reopened["github"]["state"], "open", "a reopen after the close shows: {reopened}");
    assert_eq!(states(&reopened["github"]["history"]), [change("closed", 1), change("open", 361)]);
    assert_eq!(reopened["github"]["closedAt"], T0, "the last close is kept");
    let recovered = entry(&h, "Acme/widgets", 43);
    assert_eq!((&recovered["github"]["stale"], &recovered["github"]["checkedAt"]), (&Value::Null, &json!(at(361))));
    assert_eq!(entry(&h, "Acme/widgets", 41)["github"]["checkedAt"], at(40), "the close read at 40 waits six hours");
    let s = snapshot(&h);
    assert_eq!(new_ids(&s["newIssues"]), [json!("n5"), json!("n3"), json!("n2"), json!("n1")]);
    assert_eq!(new_ids(&s["dismissedIssues"]), [json!("n4")]);
    let placed = ["closed/closed", "triage/reopened", "triage/open", "dismissed/dismissed"];
    assert_eq!(dispositions(&h, 41..=44), placed, "a close and a reopen after the restart move each report");
    assert_eq!(s["counts"]["newIssues"], 2, "#42 came back once it reopened, and #41 left once it closed");
    h.app.wf.dismiss_new_issue("n2").await.unwrap();
    assert_eq!(disposition(&h, 42), "dismissed/dismissed", "a dismissal outranks the reopen");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
    h.app.wf.restore_new_issue("n2").await.unwrap();
    assert_eq!(disposition(&h, 42), "triage/reopened");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 2);
}

fn disposition(h: &H, number: u64) -> String {
    disposition_in(h, "Acme/widgets", number)
}

fn disposition_in(h: &H, repo: &str, number: u64) -> String {
    let i = entry(h, repo, number);
    assert!(i["why"].as_str().is_some_and(|w| !w.is_empty()), "every report says why: {i}");
    format!("{}/{}", i["disposition"].as_str().unwrap(), i["reason"].as_str().unwrap())
}

fn dispositions(h: &H, numbers: std::ops::RangeInclusive<u64>) -> Vec<String> {
    numbers.map(|n| disposition(h, n)).collect()
}

const FLOWING: &str = "acme/widgets";

fn flow_config() -> Config {
    let flow = json!({"repos": [FLOWING], "optIn": {"label": "flow"}, "maxTickets": 1, "launch": "ask"});
    Config::from_value(json!({"maxTicketsTotal": 8, "flow": flow})).unwrap()
}

fn lane_run(number: u64, state: &str) -> String {
    let id = format!("{FLOWING}#{number}");
    let member = json!({"id": id, "repo": FLOWING, "number": number,
                        "label": format!("widgets#{number}"), "title": format!("Issue {number}"),
                        "url": format!("https://github.com/{FLOWING}/issues/{number}")});
    json!({"target": {"kind": "lane", "lane": "grader"}, "members": [member], "slots": 1, "state": state,
           "optedIn": [id], "startedAt": at(1), "updatedAt": at(1)})
    .to_string()
}

#[tokio::test]
async fn queued_and_run_held_reports_stay_out_of_the_count_through_a_restart_until_the_flow_is_off() {
    let mut h = H::build(Vec::new(), flow_config());
    h.github.add_repo(FLOWING);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    for (n, labels) in [(1, vec!["flow"]), (2, vec!["flow"]), (3, vec![]), (4, vec![]), (5, vec![])] {
        h.github.set_issue(FLOWING, github_issue(n, &format!("Issue {n}"), &labels, CREATED));
        report_issue(&h, FLOWING, n).await;
    }
    h.github.set_blockers(FLOWING, 2, &[(FLOWING, 3)]);
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    h.app.store.flow_run_add(&lane_run(4, "active")).unwrap();
    h.app.store.flow_run_add(&lane_run(5, "cancelled")).unwrap();

    let placed = |h: &H| (1..=5).map(|n| disposition_in(h, FLOWING, n)).collect::<Vec<_>>();
    let with_flow = ["routed/card", "routed/queued", "triage/open", "routed/run", "routed/run"];
    assert_eq!(
        placed(&h),
        with_flow,
        "#1 has a launch card, #2 waits on #3, #4 is in a lane run, #5 keeps its label after a cancelled run"
    );
    assert!(entry(&h, FLOWING, 5)["why"].as_str().unwrap().contains("was cancelled"));
    let saved: Value = serde_json::from_str(&h.app.store.meta_get("flow_queued").unwrap().unwrap()).unwrap();
    assert!(saved["nodes"][format!("{FLOWING}#2")].is_string(), "the pass saves each issue's node: {saved}");
    let offer = entry(&h, FLOWING, 1);
    assert_eq!(offer["route"]["id"], h.app.wf.cards().unwrap()[0].id, "{offer}");
    assert_eq!(entry(&h, FLOWING, 4)["route"]["label"], "lane grader");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);

    h.reopen();
    assert_eq!(placed(&h), with_flow, "the queue the last flow pass saw survives a restart");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);

    let relabeled = json!({"repos": [FLOWING], "optIn": {"label": "later"}, "maxTickets": 1, "launch": "ask"});
    h.config = Config::from_value(json!({"maxTicketsTotal": 8, "flow": relabeled})).unwrap();
    h.reopen();
    assert_eq!(disposition_in(&h, FLOWING, 2), "triage/open", "the saved queue came from other flow settings");

    h.config = Config::default();
    h.reopen();
    assert_eq!(placed(&h), ["triage/open"; 5], "nothing launches them now, the launch card included");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 5);
}

#[tokio::test]
async fn flow_work_recorded_for_another_issue_at_the_same_address_leaves_the_report_in_triage() {
    let h = H::build(Vec::new(), flow_config());
    for n in 4..=9 {
        report_issue(&h, FLOWING, n).await;
        let read = found_as(&format!("{FLOWING}#{n}"), FLOWING, &at(30), &format!("I_{n}"), FLOWING, n);
        h.app.wf.apply_report_reads(&[read]).await.unwrap();
    }
    for (n, node) in [(4, "I_other"), (5, "I_5")] {
        let mut run: Value = serde_json::from_str(&lane_run(n, "active")).unwrap();
        run["members"][0]["node"] = json!(node);
        h.app.store.flow_run_add(&run.to_string()).unwrap();
    }
    let queue = json!({"flow": flow_config().flow, "keys": [format!("{FLOWING}#6"), format!("{FLOWING}#7")],
                       "nodes": {format!("{FLOWING}#6"): "I_other", format!("{FLOWING}#7"): "I_7"}});
    h.app.store.meta_set("flow_queued", &queue.to_string()).unwrap();
    for (id, n, node) in [("b1", 8, "I_other"), ("b2", 9, "I_9")] {
        let url = format!("https://github.com/{FLOWING}/issues/{n}");
        let pick = json!({"repo": FLOWING, "number": n, "label": format!("widgets#{n}"), "url": url, "title": "",
                          "key": format!("{FLOWING}#{n}"), "node": node});
        let data = json!({"kind": "flow", "ticket": null, "handle": null, "options": ["launch", "skip"], "pr": null,
                          "flow": pick});
        let item = inspan::store::WaitingItem {
            id: id.into(),
            text: "Launch it next?".into(),
            from: None,
            link: None,
            at: at(31),
        };
        h.app.store.waiting_insert(BOARD, &item, Some(&data)).unwrap();
    }

    let placed: Vec<String> = (4..=9).map(|n| disposition_in(&h, FLOWING, n)).collect();
    assert_eq!(placed, ["triage/open", "routed/run", "triage/open", "routed/queued", "triage/open", "routed/card"]);
}

#[tokio::test]
async fn an_issue_the_flow_could_not_launch_leaves_the_queue_and_waits_in_triage() {
    let flow = json!({"repos": [FLOWING], "optIn": {"label": "flow"}, "maxTickets": 1, "launch": "auto"});
    let mut h = H::build(Vec::new(), Config::from_value(json!({"maxTicketsTotal": 8, "flow": flow})).unwrap());
    h.github.add_repo(FLOWING);
    h.github.set_issue(FLOWING, github_issue(1, "Issue 1", &["flow"], CREATED));
    report_issue(&h, FLOWING, 1).await;
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(disposition_in(&h, FLOWING, 1), "triage/open", "no T3 project has the repo, so the flow skips it");
    h.reopen();
    assert_eq!(disposition_in(&h, FLOWING, 1), "triage/open");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn an_issue_skipped_from_its_launch_card_leaves_the_queue_and_waits_in_triage() {
    let mut h = H::build(Vec::new(), flow_config());
    h.github.add_repo(FLOWING);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.github.set_issue(FLOWING, github_issue(1, "Issue 1", &["flow"], CREATED));
    report_issue(&h, FLOWING, 1).await;
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(disposition_in(&h, FLOWING, 1), "routed/card");

    let card = h.app.wf.cards().unwrap()[0].id.clone();
    h.github.fault(Rule::on("flowIssues").call(2).fail(Failure::refused("timeout")));
    h.app.wf.answer(&card, "skip").await.unwrap();

    assert_eq!(disposition_in(&h, FLOWING, 1), "triage/open", "the pass after the skip failed");
    h.reopen();
    assert_eq!(disposition_in(&h, FLOWING, 1), "triage/open");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn a_loose_pr_t3_lists_as_ended_leaves_its_report_waiting_with_coverage_ended() {
    const SOLO: &str = "mcp:solo";
    let h = H::build(Vec::new(), Config::from_value(json!({"board": {"reconcileIdleMinutes": 0}})).unwrap());
    h.fake.put(thread(SOLO, "idle", T0));
    result(&h.exec_as(SOLO, "async () => wf.issue({ url: 'Acme/widgets#44' })").await);
    h.fake.set_prs(SOLO, vec![pull_request("Acme/widgets", 9, "open")]);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(disposition(&h, 44), "routed/pr");

    h.fake.set_prs(SOLO, vec![pull_request("Acme/widgets", 9, "merged")]);
    h.clock.set(&at(5));
    h.app.wf.board_tick().await.unwrap();
    let ended = entry(&h, "Acme/widgets", 44);
    assert_eq!(disposition(&h, 44), "triage/coverageEnded", "{ended}");
    assert!(ended["why"].as_str().unwrap().starts_with("PR #9 is no longer tracked as open, but"), "{ended}");
}

#[tokio::test]
async fn a_worker_still_starting_under_its_ticket_routes_the_report() {
    let h = H::new();
    on_github(&h, "Acme/widgets", 42);
    report_issue(&h, "Acme/widgets", 42).await;
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "Acme/widgets#50"}))
        .await;
    let mut ticket = h.app.store.link_get(TICKET).unwrap().unwrap();
    ticket.link = Some("https://t3/ticket".into());
    h.app.store.link_save(&ticket).unwrap();
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#50 PR 1/1", "issue": "Acme/widgets#42"})).await;
    let starting = entry(&h, "Acme/widgets", 42);
    assert_eq!(disposition(&h, 42), "routed/worker", "{starting}");
    assert_eq!(starting["why"], "Worker #50 PR 1/1 is starting under widgets#50.");
    let route = (&starting["route"]["thread"], &starting["route"]["link"]);
    assert_eq!(
        route,
        (&json!(TICKET), &json!("https://t3/ticket")),
        "the ticket stands in until the worker has a thread"
    );
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 0);

    let mut launch = h.app.store.pending_all().unwrap().into_iter().find(|p| p.parent == TICKET).unwrap();
    launch.thread = Some("mcp:starting".into());
    launch.link = None;
    h.app.store.pending_put(&launch).unwrap();
    let launched = entry(&h, "Acme/widgets", 42);
    let route = (&launched["route"]["thread"], &launched["route"]["link"]);
    assert_eq!(route, (&json!("mcp:starting"), &Value::Null), "a thread never borrows another thread's link");

    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    assert_eq!(disposition(&h, 42), "triage/unchecked", "a closed ticket launches no reserved worker");
}

#[tokio::test]
async fn a_report_comes_back_when_its_direct_ticket_finishes_with_the_issue_still_open() {
    let mut h = H::new();
    const DIRECT: &str = "mcp:direct";
    h.fake.put(thread(DIRECT, "idle", T0));
    on_github(&h, "Acme/widgets", 41);
    report_issue(&h, "Acme/widgets", 41).await;
    h.wf(DIRECT, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "Acme/widgets#41"}))
        .await;
    h.tick(1).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(snapshot(&h)["newIssues"], json!([]), "the open ticket keeps the report off the list");

    h.wf(DIRECT, "send", json!({"kind": "handoff", "body": "stopped short"})).await;
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();
    let card = h.app.wf.cards().unwrap().remove(0);
    let back = entry(&h, "Acme/widgets", 41);
    assert_eq!(disposition(&h, 41), "routed/card", "the open-issue card asks about it: {back}");
    assert_eq!((&back["route"]["id"], &back["route"]["thread"]), (&json!(card.id), &json!(DIRECT)));
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 0);

    h.app.wf.dismiss(&card.id).await.unwrap();
    h.reopen();
    let left = entry(&h, "Acme/widgets", 41);
    assert_eq!(disposition(&h, 41), "triage/coverageEnded", "{left}");
    assert_eq!(
        left["why"],
        "Ticket widgets#41 finished, but GitHub still shows the issue open, and nothing else covers it."
    );
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 1);
}

#[tokio::test]
async fn mixed_pull_requests_a_loose_pr_and_a_direct_ticket_each_put_a_report_where_its_work_is() {
    let mut h = H::new();
    const FIRST: &str = "mcp:worker-a";
    const SECOND: &str = "mcp:worker-b";
    const SOLO: &str = "mcp:solo";
    const DIRECT: &str = "mcp:direct";
    const HEAD: &str = "1111111111111111111111111111111111111111";
    for t in [FIRST, SECOND, SOLO, DIRECT] {
        h.fake.put(thread(t, "idle", T0));
    }
    for n in 41..=43 {
        on_github(&h, "Acme/widgets", n);
        report_issue(&h, "Acme/widgets", n).await;
    }
    on_github(&h, "Acme/widgets", 44);
    result(&h.exec_as(SOLO, "async () => wf.issue({ url: 'Acme/widgets#44' })").await);
    h.wf(DIRECT, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "Acme/widgets#41"}))
        .await;
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "Acme/widgets#50"}))
        .await;
    for (t, part) in [(FIRST, "1/2"), (SECOND, "2/2")] {
        let w = json!({"parent": TICKET, "label": format!("#50 PR {part}"), "role": "worker",
                       "issue": "Acme/widgets#42", "parentIssue": "Acme/widgets#50", "part": part});
        h.wf(t, "join", w).await;
    }
    h.fake.set_prs(FIRST, vec![pull_request("Acme/widgets", 6, "merged")]);
    h.fake.set_prs(SECOND, vec![pull_request("Acme/widgets", 7, "open")]);
    h.wf(FIRST, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.github.set_pr("acme/widgets", 9, github_pr(HEAD, "CLEAN", false));
    let loose = h.wf(SOLO, "pr", json!({"event": "opened", "repo": "acme/widgets", "pr": 9, "head": HEAD})).await;
    assert_eq!(loose["status"], "loose", "{loose}");
    h.tick(1).await;
    h.app.wf.reconcile().await.unwrap();

    let s = snapshot(&h);
    let listed: Vec<u64> = s["newIssues"].as_array().unwrap().iter().map(|i| i["number"].as_u64().unwrap()).collect();
    assert_eq!(listed, [44, 43, 42], "the direct ticket keeps #41 off the list, as before");
    assert_eq!(dispositions(&h, 42..=44), ["routed/pr", "triage/open", "routed/pr"]);
    assert_eq!(entry(&h, "Acme/widgets", 42)["route"]["label"], "PR #7", "the open PR outranks the merged one");
    let solo = entry(&h, "Acme/widgets", 44);
    assert_eq!(
        (&solo["route"]["url"], &solo["route"]["thread"]),
        (&json!("https://github.com/acme/widgets/pull/9"), &json!(SOLO))
    );
    assert_eq!(s["counts"]["newIssues"], 1);

    h.fake.set_prs(SECOND, vec![pull_request("Acme/widgets", 7, "closed")]);
    h.wf(SECOND, "send", json!({"kind": "handoff", "body": "abandoned"})).await;
    h.tick(2).await;
    let ended = entry(&h, "Acme/widgets", 42);
    assert_eq!(disposition(&h, 42), "triage/coverageEnded", "{ended}");
    assert_eq!(
        ended["why"],
        "PR #6 merged (and 1 more), but GitHub still shows the issue open, and nothing else covers it."
    );
    assert_eq!(ended["coveredBy"].as_array().unwrap().len(), 1, "the merged worker stays as evidence: {ended}");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 2);

    h.reopen();
    let cold = entry(&h, "Acme/widgets", 42);
    assert_eq!(disposition(&h, 42), "triage/open", "no thread is read yet, so no worker is said to have ended: {cold}");
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 2);
    h.tick(3).await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(dispositions(&h, 42..=44), ["triage/coverageEnded", "triage/open", "routed/pr"]);
    assert_eq!(
        entry(&h, "Acme/widgets", 42)["why"],
        "PR #6 merged (and 1 more), but GitHub still shows the issue open, and nothing else covers it."
    );
    assert_eq!(snapshot(&h)["counts"]["newIssues"], 2);
}

#[tokio::test]
async fn reports_are_read_one_owner_a_pass_as_that_owner_and_each_owner_in_turn() {
    let h = H::new();
    h.github.set_identities(vec![Ok(Some("app-token".into()))]);
    for (repo, n) in [("Acme/widgets", 41), ("Other/widgets", 42), ("acme/gadgets", 43)] {
        on_github(&h, repo, n);
        report_issue(&h, repo, n).await;
    }
    for minutes in 1..=3 {
        h.clock.set(&at(minutes));
        h.app.wf.reconcile().await.unwrap();
    }
    let reads = state_reads(&h);
    assert_eq!(reads.len(), 2, "the third pass finds nothing due: {reads:?}");
    let scope = |r: &Value| (r["scope"]["owner"].as_str().unwrap().to_ascii_lowercase(), r["scope"]["names"].clone());
    assert_eq!(scope(&reads[0]), ("acme".into(), json!(["gadgets", "widgets"])));
    assert_eq!(scope(&reads[1]), ("other".into(), json!(["widgets"])));
    assert!(reads.iter().all(|r| r["as"] == "app-token"), "{reads:?}");
    for (repo, n, read) in [("Acme/widgets", 41, 1), ("Other/widgets", 42, 2), ("acme/gadgets", 43, 1)] {
        assert_eq!(entry(&h, repo, n)["github"]["checkedAt"], at(read), "{repo}#{n}");
    }
}

async fn report_offline(h: &H, repo: &str) {
    let r = result(&h.exec_as(WORKER, &format!("async () => wf.issue({{ url: '{repo}#41', sync: false }})")).await);
    assert_eq!(r["added"], true, "{r}");
    assert!(r["issue"]["github"]["nodeId"].is_null());
}

#[tokio::test]
async fn aliases_keep_independent_read_eligibility_and_exact_launch_recovery() {
    let h = H::new();
    on_github(&h, "Acme/widgets", 41);
    for name in ["Acme/first", "Acme/second", "Acme/third"] {
        h.github.alias_repo(name, "Acme/widgets");
    }
    report_offline(&h, "Acme/first").await;
    report_offline(&h, "Acme/second").await;
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.dismiss_new_issue("n2").await.unwrap();
    let dismissed = h.app.store.new_issue_get(2).unwrap().unwrap();
    h.clock.set(&at(40));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.app.store.new_issue_get(2).unwrap().unwrap(), dismissed);
    let first = h.app.store.new_issue_get(1).unwrap().unwrap();
    assert_eq!(first.github.checked_at, Some(at(40)));
    assert!(h.app.store.new_issue_launch_seq(1).unwrap());
    assert_eq!(h.app.store.new_issue_return_launched_seq(1).unwrap(), Some((1, first)));
    assert!(h.app.store.new_issue_launch_seq(2).unwrap());
    assert_eq!(h.app.store.new_issue_return_launched_seq(2).unwrap(), Some((2, dismissed)));
    assert!(h.app.store.new_issue_launch_seq(1).unwrap());
    report_offline(&h, "Acme/third").await;
    h.clock.set(&at(41));
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.new_issue_get(3).unwrap().unwrap().dismissed_at.is_some());
}

#[tokio::test]
async fn an_archived_dismissal_follows_an_alias_but_does_not_hide_another_filings_reopen() {
    let h = H::new();
    on_github(&h, "Acme/widgets", 41);
    h.github.alias_repo("Acme/first", "Acme/widgets");
    h.github.alias_repo("Acme/third", "Acme/widgets");
    report_offline(&h, "Acme/first").await;
    report_offline(&h, "Acme/widgets").await;
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    assert!(h.app.store.new_issue_launch_seq(1).unwrap());
    assert!(h.app.store.new_issue_launch_seq(2).unwrap());
    report_offline(&h, "Acme/third").await;
    h.clock.set(&at(2));
    h.app.wf.reconcile().await.unwrap();
    let alias = h.app.store.new_issue_get(3).unwrap().unwrap();
    assert!(alias.dismissed_at.is_some());
    h.github.update_issue("Acme/widgets", 41, json!({"state": "CLOSED", "closedAt": at(3)}));
    h.clock.advance_minutes(360);
    h.app.wf.reconcile().await.unwrap();
    h.github.update_issue("Acme/widgets", 41, json!({"state": "OPEN", "closedAt": null}));
    h.clock.advance_minutes(360);
    h.app.wf.reconcile().await.unwrap();
    assert!(h.app.store.new_issue_get(2).unwrap().unwrap().github.reopened());
    assert_eq!(h.app.store.new_issue_get(3).unwrap().unwrap(), alias);
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n2")]);
}

#[tokio::test]
async fn reports_github_ties_to_one_node_share_one_read_by_that_node() {
    let h = H::new();
    on_github(&h, "Acme/widgets", 41);
    h.github.alias_repo("Acme/gizmos", "Acme/widgets");
    report_offline(&h, "Acme/gizmos").await;
    report_offline(&h, "Acme/widgets").await;
    h.clock.set(&at(1));
    h.app.wf.reconcile().await.unwrap();
    for repo in ["Acme/gizmos", "Acme/widgets"] {
        let i = entry(&h, repo, 41);
        assert_eq!((&i["github"]["state"], &i["github"]["repo"]), (&json!("open"), &json!("Acme/widgets")), "{i}");
    }

    h.github.update_issue("Acme/widgets", 41, json!({"state": "CLOSED", "closedAt": at(20)}));
    h.clock.set(&at(40));
    h.app.wf.reconcile().await.unwrap();
    let second = &state_reads(&h)[1]["variables"];
    assert_eq!(second.as_object().unwrap().len(), 1, "one read by node for both reports: {second}");
    assert_eq!(second["id0"], entry(&h, "Acme/widgets", 41)["github"]["nodeId"]);
    for repo in ["Acme/gizmos", "Acme/widgets"] {
        assert_eq!(entry(&h, repo, 41)["github"]["state"], "closed", "{repo}");
    }
}

#[tokio::test]
async fn showing_the_board_reads_nothing_from_github() {
    let h = H::new();
    for n in [41, 42] {
        on_github(&h, "Acme/widgets", n);
        report_issue(&h, "Acme/widgets", n).await;
    }
    let before = h.github.calls().len();
    for _ in 0..3 {
        snapshot(&h);
        h.app.wf.new_issues().unwrap();
    }
    assert_eq!(h.github.calls().len(), before, "rendering reads only what inspan stored");
    h.clock.set(&at(1));
    h.app.wf.reconcile_soon().await.unwrap();
    assert_eq!(state_reads(&h).len(), 1, "one read for every report, not one a row");
    h.clock.set(&at(2));
    h.app.wf.reconcile_soon().await.unwrap();
    snapshot(&h);
    assert_eq!(state_reads(&h).len(), 1, "a page load reads no report that is not due");
}

#[tokio::test]
async fn a_read_github_leaves_unanswered_fails_and_the_reconcile_goes_on() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#50", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 7, "open")]);
    h.github.set_pr("acme/widgets", 7, github_pr(&"1".repeat(40), "CLEAN", false));
    h.tick(0).await;
    on_github(&h, "Acme/widgets", 41);
    report_issue(&h, "Acme/widgets", 41).await;
    h.clock.set(&at(1));
    let gate = Gate::new();
    h.github.fault(Rule::on("reportStates").gate(&gate));
    tokio::time::pause();
    let (pass, ()) = tokio::time::timeout(std::time::Duration::from_secs(120), async {
        tokio::join!(h.app.wf.reconcile(), async {
            gate.arrived().await;
            tokio::time::advance(std::time::Duration::from_secs(61)).await;
        })
    })
    .await
    .expect("the reconcile reached the report read and timed it out");
    let err = format!("{:#}", pass.unwrap_err());
    assert!(err.contains("reported issues: GitHub gave no answer in 60s"), "{err}");
    let ops = h.github.operations();
    let read = ops.iter().rposition(|op| op == "reportStates").unwrap();
    assert!(ops[read..].iter().any(|op| op == "reconcile"), "the tracked pull request is read after: {ops:?}");
    let i = entry(&h, "Acme/widgets", 41);
    assert_eq!(i["github"]["state"], "unknown", "{i}");
    assert_eq!(
        (i["github"]["stale"]["reason"].as_str(), i["github"]["stale"]["last"].as_str()),
        (Some("failed"), Some(&*at(1)))
    );
}

#[tokio::test]
async fn with_the_reconcile_off_no_report_is_read() {
    let config = Config::from_value(json!({"board": {"reconcileIdleMinutes": 0}})).unwrap();
    let h = H::build(Vec::new(), config);
    on_github(&h, "Acme/widgets", 41);
    report_issue(&h, "Acme/widgets", 41).await;
    h.tick(1).await;
    h.app.wf.reconcile_soon().await.unwrap();
    assert_eq!(state_reads(&h), Vec::<Value>::new());
    assert_eq!(entry(&h, "Acme/widgets", 41)["github"]["state"], "unknown");
}

async fn start(h: H) -> Srv {
    let (listener, addr) = server::bind(0).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = h.app.clone();
    tokio::spawn(async move {
        server::serve(app, listener, async move {
            let _ = rx.await;
        })
        .await
        .unwrap();
    });
    Srv {
        base: format!("http://{addr}"),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        h,
        stop: Some(tx),
    }
}

impl Srv {
    async fn post(&self, path: &str, csrf: bool) -> (u16, Value) {
        let mut req = self.http.post(format!("{}{path}", self.base)).header("Origin", &self.base);
        if csrf {
            req = req.header("X-Inspan-CSRF", self.h.app.csrf.clone());
        }
        let r = req.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    async fn list(&self) -> Value {
        self.http.get(format!("{}/api/new-issues", self.base)).send().await.unwrap().json().await.unwrap()
    }
}

#[tokio::test]
async fn launch_from_the_list_starts_a_ticket_and_moves_the_entry_to_tickets() {
    let s = start(H::new()).await;
    map_widgets(&s.h);
    result(&s.h.exec_as(WORKER, REPORT).await);
    assert_eq!(new_ids(&s.list().await["issues"]), [json!("n1")]);
    let (status, r) = s.post("/api/new-issues/n1/launch", true).await;
    assert_eq!(status, 200, "{r}");
    assert_eq!(r["ok"], true);
    assert_eq!(r["id"], "n1");
    assert_eq!(r["label"], "widgets#41");
    let l = &s.h.fake.launched()[0];
    assert_eq!(l["projectId"], "p-widgets");
    assert_eq!(l["title"], "widgets#41: Fix the grader");
    assert!(
        l["message"]
            .as_str()
            .unwrap()
            .starts_with("Work https://github.com/Acme/widgets/issues/41 with the inspan-ticket skill.")
    );
    let st = snapshot(&s.h);
    assert_eq!(st["newIssues"], json!([]));
    assert_eq!(st["counts"]["newIssues"], 0);
    let labels: Vec<Value> = st["tree"].as_array().unwrap().iter().map(|t| t["label"].clone()).collect();
    assert_eq!(labels, [json!("widgets#41")]);
    assert!(s.h.app.store.new_issues().unwrap().is_empty());
    let again = result(&s.h.exec_as(WORKER, REPORT).await);
    assert_eq!(again["reason"], "ticket");
    let (status, _) = s.post("/api/new-issues/n1/launch", true).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_verified_report_launches_only_while_its_slug_still_names_the_issue() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();
    let mut other = github_issue(41, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_41");
    h.github.set_issue("Acme/widgets", other);
    let out = h.app.wf.launch_new_issue("n1").await;
    let text = match &out {
        Ok(v) => v.to_string(),
        Err(e) => e.to_string(),
    };
    assert!(text.contains("now points at another issue"), "{text}");
    assert!(h.fake.launched().is_empty());
    assert_eq!(new_ids(&snapshot(&h)["newIssues"]), [json!("n1")]);
}

#[tokio::test]
async fn launching_from_the_launch_box_also_takes_the_entry_off_the_list() {
    let s = start(H::new()).await;
    map_widgets(&s.h);
    result(&s.h.exec_as(WORKER, REPORT).await);
    result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#41' })").await);
    assert_eq!(s.list().await["issues"], json!([]));
    assert!(s.h.app.store.new_issues().unwrap().is_empty());
}

#[tokio::test]
async fn the_list_hides_a_secret_the_board_state_hides() {
    let s = start(H::new()).await;
    s.h.fake.set_voice("https://voice.example", &["tok-SECRET-1"]);
    result(
        &s.h.exec_as(
            WORKER,
            "async () => wf.issue({ url: 'Acme/widgets#41', title: 'Fix tok-SECRET-1', note: 'saw tok-SECRET-1' })",
        )
        .await,
    );
    const SOLO: &str = "mcp:solo";
    const BUSY: &str = "mcp:busy";
    let mut solo = thread(SOLO, "idle", T0);
    solo["link"] = json!("https://t3/mcp:solo?key=tok-SECRET-1");
    s.h.fake.put(solo);
    let mut busy = thread(BUSY, "running", T0);
    busy["link"] = json!("https://t3/mcp:busy?key=tok-SECRET-1");
    s.h.fake.put(busy);
    result(&s.h.exec_as(SOLO, "async () => wf.issue({ url: 'Acme/widgets#42' })").await);
    s.h.wf(
        TICKET,
        "join",
        json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "Acme/widgets#50"}),
    )
    .await;
    s.h.wf(
        BUSY,
        "join",
        json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker", "issue": "Acme/widgets#42"}),
    )
    .await;
    s.h.tick(1).await;
    let listed = s.list().await["issues"].clone();
    let shown = snapshot(&s.h)["newIssues"].clone();
    for entries in [&listed, &shown] {
        let at = |n: u64| entries.as_array().unwrap().iter().find(|e| e["number"] == n).unwrap().clone();
        assert_eq!(at(41)["title"], "Fix [redacted]", "{entries}");
        assert_eq!(at(41)["note"], "saw [redacted]", "{entries}");
        assert_eq!(at(42)["threadLink"], "https://t3/mcp:solo?key=[redacted]", "{entries}");
        assert_eq!(at(42)["route"]["link"], "https://t3/mcp:busy?key=[redacted]", "{entries}");
    }
}

#[tokio::test]
async fn a_failed_launch_keeps_the_entry_and_leaves_an_error_card() {
    let s = start(H::new()).await;
    result(&s.h.exec_as(WORKER, REPORT).await);
    let (status, r) = s.post("/api/new-issues/n1/launch", true).await;
    assert_eq!(status, 200, "{r}");
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("no T3 project has github.com/Acme/widgets"), "{r}");
    assert_eq!(s.h.app.wf.cards().unwrap()[0].kind, "error");
    assert_eq!(new_ids(&s.list().await["issues"]), [json!("n1")]);
}

#[tokio::test]
async fn dismiss_takes_an_issue_off_the_list_and_restore_brings_it_back() {
    let s = start(H::new()).await;
    result(&s.h.exec_as(WORKER, REPORT).await);
    result(&s.h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#42' })").await);
    assert_eq!(new_ids(&s.list().await["issues"]), [json!("n2"), json!("n1")]);

    let (status, _) = s.post("/api/new-issues/n1/dismiss", false).await;
    assert_eq!(status, 403);
    let (status, r) = s.post("/api/new-issues/n1/dismiss", true).await;
    assert_eq!((status, r), (200, json!({"id": "n1", "dismissed": true})));
    let l = s.list().await;
    assert_eq!(new_ids(&l["issues"]), [json!("n2")]);
    assert_eq!(new_ids(&l["dismissed"]), [json!("n1")]);
    assert_eq!(l["dismissed"][0]["dismissedAt"], T0);
    assert_eq!(snapshot(&s.h)["counts"]["newIssues"], 1);
    let (status, r) = s.post("/api/new-issues/n1/dismiss", true).await;
    assert_eq!(status, 400, "{r}");

    let again = result(&s.h.exec_as(WORKER, REPORT).await);
    assert_eq!(again["reason"], "reported");
    assert!(again["message"].as_str().unwrap().contains("is dismissed"), "{again}");
    assert_eq!(new_ids(&s.list().await["dismissed"]), [json!("n1")]);

    let (status, r) = s.post("/api/new-issues/n1/restore", true).await;
    assert_eq!((status, r), (200, json!({"id": "n1", "dismissed": false})));
    let l = s.list().await;
    assert_eq!(new_ids(&l["issues"]), [json!("n2"), json!("n1")]);
    assert_eq!(l["dismissed"], json!([]));
    let (status, _) = s.post("/api/new-issues/n1/restore", true).await;
    assert_eq!(status, 400);
    let (status, _) = s.post("/api/new-issues/n9/dismiss", true).await;
    assert_eq!(status, 404);
    let (status, _) = s.post("/api/new-issues/bogus/restore", true).await;
    assert_eq!(status, 404);
}

fn issue_label_names(gh: &FakeGitHub, repo: &str, number: u64) -> Vec<String> {
    gh.issue(repo, number).unwrap()["labels"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn wf_issue_wires_blockers_parent_and_labels_idempotently() {
    let h = H::new();
    h.github.set_issue("Acme/widgets", github_issue(10, "Epic", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(40, "Blocker 1", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(41, "Target issue", &[], T0));
    h.github.set_issue("Other/core", github_issue(7, "Cross-repo blocker", &[], T0));
    h.github.add_label("Acme/widgets", "priority: high", "b60205");

    let first = result(
        &h.exec_as(
            WORKER,
            r##"async () => wf.issue({
                url: "https://github.com/Acme/widgets/issues/41",
                title: "Target issue",
                blockedBy: ["#40", "Other/core#7", "https://github.com/Acme/widgets/issues/40"],
                parent: "#10",
                track: "flow-dag",
                priority: "high",
            })"##,
        )
        .await,
    );
    assert_eq!(first["added"], true, "{first}");
    let w = &first["wiring"];
    assert_eq!(w["ok"], true, "{first}");
    assert_eq!(w["errors"], json!([]));
    assert_eq!(w["parent"], json!({"ref": "Acme/widgets#10", "status": "linked"}));
    assert_eq!(
        w["blockedBy"],
        json!([
            {"ref": "Acme/widgets#40", "status": "linked"},
            {"ref": "Other/core#7", "status": "linked"},
        ])
    );
    assert_eq!(
        w["labels"],
        json!([
            {"name": "track: flow-dag", "status": "createdAndAdded"},
            {"name": "priority: high", "status": "added"},
        ])
    );

    // Sub-issue mutation sends GraphQL-Features: sub_issues header.
    let sub_call = h.github.calls().into_iter().find(|c| c["operation"] == "addSubIssue").unwrap();
    assert_eq!(sub_call["headers"]["GraphQL-Features"], "sub_issues");

    // Verify mutated fake GitHub state.
    let stored = h.github.issue("Acme/widgets", 41).unwrap();
    assert_eq!(stored["parentRef"], json!(["Acme/widgets", 10]));
    assert_eq!(stored["blockers"], json!([["Acme/widgets", 40], ["Other/core", 7]]));
    assert_eq!(issue_label_names(&h.github, "Acme/widgets", 41), vec!["track: flow-dag", "priority: high"]);

    // Second call is completely idempotent: no mutation calls needed and wiring.ok stays true.
    let calls_before = h.github.calls().len();
    let second = result(
        &h.exec_as(
            WORKER,
            r##"async () => wf.issue({
                url: "Acme/widgets#41",
                blockedBy: ["#40", "Other/core#7"],
                parent: "#10",
                track: "flow-dag",
                priority: "high",
            })"##,
        )
        .await,
    );
    assert_eq!(second["added"], false);
    assert_eq!(second["reason"], "reported");
    let w2 = &second["wiring"];
    assert_eq!(w2["ok"], true, "{second}");
    assert_eq!(w2["errors"], json!([]));
    assert_eq!(w2["parent"]["status"], "alreadyLinked");
    assert_eq!(w2["blockedBy"][0]["status"], "alreadyLinked");
    assert_eq!(w2["blockedBy"][1]["status"], "alreadyLinked");
    assert_eq!(w2["labels"][0]["status"], "alreadyApplied");
    assert_eq!(w2["labels"][1]["status"], "alreadyApplied");
    let new_ops: Vec<String> =
        h.github.calls().into_iter().skip(calls_before).map(|c| c["operation"].as_str().unwrap().to_string()).collect();
    assert_eq!(new_ops, vec!["issueNode"], "idempotent repeat should not resend mutations: {new_ops:?}");
}

#[tokio::test]
async fn wf_issue_reuses_compact_track_and_priority_labels_and_respects_sync_false() {
    let h = H::new();
    h.github.set_issue("Acme/widgets", github_issue(1, "B", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(2, "T", &[], T0));
    h.github.add_label("Acme/widgets", "track:auth", "1d76db");
    h.github.add_label("Acme/widgets", "priority:low", "0e8a16");

    // sync: false skips every GitHub call.
    let no_sync = result(
        &h.exec_as(
            WORKER,
            r##"async () => wf.issue({ url: "Acme/widgets#2", blockedBy: ["#1"], track: "auth", priority: "low", sync: false })"##,
        )
        .await,
    );
    assert_eq!(no_sync["added"], true);
    assert!(no_sync.get("wiring").is_none());
    assert!(h.github.calls().is_empty());

    // Calling again with sync default (true) wires links and reuses existing compact labels.
    let synced = result(
        &h.exec_as(
            WORKER,
            r##"async () => wf.issue({ url: "Acme/widgets#2", blockedBy: ["#1"], track: "auth", priority: "low" })"##,
        )
        .await,
    );
    assert_eq!(synced["wiring"]["ok"], true, "{synced}");
    assert_eq!(
        synced["wiring"]["labels"],
        json!([
            {"name": "track:auth", "status": "added"},
            {"name": "priority:low", "status": "added"},
        ])
    );
    assert_eq!(issue_label_names(&h.github, "Acme/widgets", 2), vec!["track:auth", "priority:low"]);
    assert!(!h.github.operations().contains(&"createLabel".to_string()));
}

#[tokio::test]
async fn wf_issue_reports_permission_and_parent_conflict_errors_without_dropping_them() {
    let h = H::new();
    h.github.set_issue("Acme/widgets", github_issue(1, "Old Epic", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(2, "New Epic", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(3, "Blocker", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(4, "Target", &[], T0));
    h.github.set_parent("Acme/widgets", 4, ("Acme/widgets", 1));
    h.github
        .fault(Rule::on("addBlockedBy").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));
    h.github.fault(
        Rule::on("createLabel").fail(Failure::typed("FORBIDDEN", "Viewer does not have permission to create labels")),
    );

    let r = result(
        &h.exec_as(
            WORKER,
            r##"async () => wf.issue({
                url: "Acme/widgets#4",
                parent: "#2",
                blockedBy: ["#3"],
                track: "new-track",
            })"##,
        )
        .await,
    );
    assert_eq!(r["added"], true, "issue must still be recorded on board: {r}");
    let w = &r["wiring"];
    assert_eq!(w["ok"], false, "{r}");
    assert_eq!(w["parent"]["status"], "error");
    assert!(w["parent"]["error"].as_str().unwrap().contains("already has a parent"), "{w}");
    assert_eq!(w["blockedBy"][0]["status"], "error");
    assert_eq!(w["labels"][0]["status"], "error");
    let errs = w["errors"].as_array().unwrap();
    assert_eq!(errs.len(), 3, "{errs:?}");
    let blocked_err = errs.iter().find(|e| e["op"] == "addBlockedBy").unwrap();
    assert_eq!(blocked_err["permission"], true);
    let label_err = errs.iter().find(|e| e["op"] == "ensureLabel").unwrap();
    assert_eq!(label_err["permission"], true);
    let parent_err = errs.iter().find(|e| e["op"] == "addSubIssue").unwrap();
    assert_eq!(parent_err["permission"], false);
    assert!(r["message"].as_str().unwrap().contains("GitHub wiring failed"), "{r}");
    assert!(r["message"].as_str().unwrap().contains("[permission]"), "{r}");
}

#[tokio::test]
async fn wf_issue_validates_new_fields_before_touching_store_or_github() {
    let h = H::new();
    let bad_cases = [
        ("async () => wf.issue({ url: 'Acme/widgets#41', blockedBy: ['#41'] })", "blocked by itself"),
        ("async () => wf.issue({ url: 'Acme/widgets#41', parent: 'acme/widgets#41' })", "its own parent"),
        ("async () => wf.issue({ url: 'Acme/widgets#41', priority: 'urgent' })", "priority must be"),
        ("async () => wf.issue({ url: 'Acme/widgets#41', blockedBy: ['bogus'] })", "not a GitHub issue"),
    ];
    for (code, want) in bad_cases {
        let out = h.exec_as(WORKER, code).await;
        assert!(err_text(&out).contains(want), "for {code}: {}", out.text);
    }
    assert!(h.app.store.new_issues().unwrap().is_empty());
    assert!(h.github.calls().is_empty());
}

#[tokio::test]
async fn wf_file_issues_sorts_topologically_writes_flow_blocks_wires_links_and_round_trips_into_flow_graph() {
    let cfg = Config {
        flow: Some(FlowConfig {
            repos: Some(vec!["Acme/widgets".into()]),
            opt_in: Some(OptIn { label: Some("flow".into()), milestone: None }),
            max_tickets: Some(2),
            ..Default::default()
        }),
        ..Default::default()
    };
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo("Acme/widgets");
    h.github.set_issue("Acme/widgets", github_issue(10, "Existing prereq", &[], T0));

    let r = result(
        &h.exec_as(
            WORKER,
            r###"async () => wf.fileIssues({
                repo: "Acme/widgets",
                track: "flow-dag",
                priority: "high",
                labels: ["enhancement"],
                issues: [
                    {
                        id: "P2",
                        title: "Phase 2: board sync",
                        body: "## Goal\nSync parsed links.",
                        parent: "E",
                        blockedBy: ["P1"],
                        touches: ["src/web.rs", "src/board.html"],
                        queue: true,
                    },
                    {
                        id: "P1",
                        title: "Phase 1: wire mutations",
                        body: "## Goal\nWire mutations.\n\n## Flow\n- Parent: E\n- Blocked by: P0",
                        parent: "E",
                        blockedBy: ["P0", "#10"],
                        touches: ["src/issues.rs", "src/github.rs"],
                        queue: true,
                    },
                    {
                        id: "P0",
                        title: "Phase 0: foundation",
                        body: "## Goal\nParse bodies.",
                        parent: "E",
                        blockedBy: ["#10"],
                        priority: "medium",
                        touches: ["src/flow_body.rs"],
                        queue: true,
                    },
                    {
                        id: "E",
                        title: "Epic: dependency DAG",
                        body: "## Goal\nUmbrella epic.",
                        queue: false,
                    },
                ],
            })"###,
        )
        .await,
    );

    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["errors"], json!([]));
    assert_eq!(r["order"], json!(["E", "P0", "P1", "P2"]));
    assert_eq!(r["byId"]["E"]["number"], 11);
    assert_eq!(r["byId"]["P0"]["number"], 12);
    assert_eq!(r["byId"]["P1"]["number"], 13);
    assert_eq!(r["byId"]["P2"]["number"], 14);

    // Check generated ## Flow blocks carry substituted real #N references.
    let p1_body = h.github.issue("Acme/widgets", 13).unwrap()["body"].as_str().unwrap().to_string();
    assert!(!p1_body.contains("Parent: E"), "stale symbolic ## Flow must be replaced:\n{p1_body}");
    assert!(
        p1_body.contains("## Flow\n- Parent: #11\n- Blocked by: #12, #10\n- Track: flow-dag\n- Priority: high\n- Touches: `src/issues.rs`, `src/github.rs`"),
        "{p1_body}"
    );
    let p2_body = h.github.issue("Acme/widgets", 14).unwrap()["body"].as_str().unwrap().to_string();
    assert!(
        p2_body.contains("## Flow\n- Parent: #11\n- Blocked by: #13\n- Track: flow-dag\n- Priority: high\n- Touches: `src/web.rs`, `src/board.html`"),
        "{p2_body}"
    );

    // Check labels: epic has NO `flow` queue opt-in label; P0/P1/P2 DO have `flow`.
    let epic_labels = issue_label_names(&h.github, "Acme/widgets", 11);
    assert!(epic_labels.contains(&"track: flow-dag".into()), "{epic_labels:?}");
    assert!(epic_labels.contains(&"priority: high".into()), "{epic_labels:?}");
    assert!(epic_labels.contains(&"enhancement".into()), "{epic_labels:?}");
    assert!(!epic_labels.contains(&"flow".into()), "queue: false epic must not carry flow label: {epic_labels:?}");
    let p0_labels = issue_label_names(&h.github, "Acme/widgets", 12);
    assert!(p0_labels.contains(&"flow".into()), "{p0_labels:?}");
    assert!(p0_labels.contains(&"priority: medium".into()), "{p0_labels:?}");

    // Check board new-issues list recorded all 4 created issues.
    assert_eq!(h.app.store.new_issues().unwrap().len(), 4);

    // End-to-end check with wf.flow({ graph: true }): native GitHub edges, track, priority, no warnings.
    let flow = result(&h.exec("async () => wf.flow({ graph: true })").await);
    assert_eq!(flow["graph"]["warnings"], json!([]), "{flow}");
    let edges = flow["graph"]["edges"].as_array().unwrap();
    assert!(
        edges.contains(
            &json!({"from": "Acme/widgets#13", "to": "Acme/widgets#12", "kind": "blockedBy", "source": "github"})
        ),
        "{edges:?}"
    );
    assert!(
        edges.contains(
            &json!({"from": "Acme/widgets#13", "to": "Acme/widgets#11", "kind": "parent", "source": "github"})
        ),
        "{edges:?}"
    );
    assert!(
        edges.contains(
            &json!({"from": "Acme/widgets#14", "to": "Acme/widgets#13", "kind": "blockedBy", "source": "github"})
        ),
        "{edges:?}"
    );
}

#[tokio::test]
async fn wf_file_issues_with_sync_false_round_trips_body_flow_block_through_flow_graph() {
    let cfg = Config {
        flow: Some(FlowConfig { repos: Some(vec!["Acme/widgets".into(), "Acme/core".into()]), ..Default::default() }),
        ..Default::default()
    };
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo("Acme/widgets");
    h.github.add_repo("Acme/core");

    let r = result(
        &h.exec(
            r#"async () => wf.fileIssues({
                sync: false,
                issues: [
                    { id: "epic", repo: "Acme/core", title: "Cross-repo epic", track: "platform" },
                    { id: "core-1", repo: "Acme/core", title: "Core step", parent: "epic", track: "platform" },
                    { id: "app-1", repo: "Acme/widgets", title: "App step", parent: "epic", blockedBy: ["core-1"], track: "platform", touches: ["src/app.rs"] },
                ],
            })"#,
        )
        .await,
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["issues"][2]["wiring"], Value::Null);
    let app_body = r["issues"][2]["body"].as_str().unwrap();
    assert!(app_body.contains("- Parent: Acme/core#1"), "{app_body}");
    assert!(app_body.contains("- Blocked by: Acme/core#2"), "{app_body}");
    assert!(app_body.contains("- Track: platform"), "{app_body}");
    assert!(app_body.contains("- Touches: `src/app.rs`"), "{app_body}");

    // With sync: false, no native links exist; wf.flow({ graph: true }) must recover every edge
    // and track cleanly via src/flow_body.rs with zero warnings.
    let flow = result(&h.exec("async () => wf.flow({ graph: true })").await);
    assert_eq!(flow["graph"]["warnings"], json!([]), "{flow}");
    let edges = flow["graph"]["edges"].as_array().unwrap();
    assert!(
        edges.contains(&json!({"from": "Acme/widgets#1", "to": "Acme/core#1", "kind": "parent", "source": "body"})),
        "{edges:?}"
    );
    assert!(
        edges.contains(&json!({"from": "Acme/widgets#1", "to": "Acme/core#2", "kind": "blockedBy", "source": "body"})),
        "{edges:?}"
    );
    let app_node = flow["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "Acme/widgets#1").unwrap();
    assert_eq!(app_node["track"], "platform");
}

#[tokio::test]
async fn wf_file_issues_rejects_cycles_and_bad_plans_with_zero_partial_writes() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");

    let cases = [
        (
            r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "Self blocker", blockedBy: ["A"] }
            ]})"#,
            "dependency cycle detected",
        ),
        (
            r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "Self parent", parent: "A" }
            ]})"#,
            "dependency cycle detected",
        ),
        (
            r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "D", title: "Independent" },
                { id: "A", title: "A", blockedBy: ["C"] },
                { id: "B", title: "B", blockedBy: ["A"] },
                { id: "C", title: "C", blockedBy: ["B"] }
            ]})"#,
            "dependency cycle detected",
        ),
        (
            r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "A", parent: "B" },
                { id: "B", title: "B", blockedBy: ["A"] }
            ]})"#,
            "dependency cycle detected",
        ),
        (
            r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "A", blockedBy: ["MISSING"] }
            ]})"#,
            "unknown blockedBy",
        ),
        (
            r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "dup", title: "First" },
                { id: "DUP", title: "Second" }
            ]})"#,
            "duplicate local id",
        ),
        (
            r#"async () => wf.fileIssues({ repo: "Acme/nonexistent", issues: [
                { id: "A", title: "First" }
            ]})"#,
            "cannot read repository",
        ),
        (
            r##"async () => wf.fileIssues({ repo: "Acme/widgets", sync: false, issues: [
                { id: "A", title: "Guessed number", blockedBy: ["#1"] }
            ]})"##,
            "external issue reference Acme/widgets#1 does not exist",
        ),
        (
            r##"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "Missing external parent", parent: "#999" }
            ]})"##,
            "external issue reference Acme/widgets#999 does not exist",
        ),
        (
            r###"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "Body-only self blocker", body: "## Flow\n- Blocked by: #1" }
            ]})"###,
            "body references nonexistent or unreadable issue Acme/widgets#1",
        ),
        (
            r###"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "Body prose blocker", body: "Depends on #1", track: "core" }
            ]})"###,
            "body references nonexistent or unreadable issue Acme/widgets#1",
        ),
        (
            r###"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "Body symbolic blocker", body: "## Flow\n- Blocked by: P0" }
            ]})"###,
            "body contains symbolic dependency",
        ),
    ];

    for (code, want) in cases {
        let out = h.exec_as(WORKER, code).await;
        assert!(err_text(&out).contains(want), "for {code}: {}", out.text);
    }

    // Zero issues created on GitHub and zero new-issues stored on board.
    assert!(h.github.issue("Acme/widgets", 1).is_none());
    assert!(!h.github.operations().contains(&"createIssue".to_string()));
    assert!(h.app.store.new_issues().unwrap().is_empty());
}

#[tokio::test]
async fn wf_file_issues_inherits_top_level_parent_without_self_linking_parent_item_and_reports_wiring_errors() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");
    h.github.fault(Rule::on("addBlockedBy").fail(Failure::typed("FORBIDDEN", "No permission to add blocked-by links")));

    let r = result(
        &h.exec_as(
            WORKER,
            r#"async () => wf.fileIssues({
                repo: "Acme/widgets",
                parent: "E",
                report: false,
                issues: [
                    { id: "P1", title: "Step 1", blockedBy: ["P0"] },
                    { id: "P0", title: "Step 0" },
                    { id: "E", title: "Epic" },
                ],
            })"#,
        )
        .await,
    );

    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["order"], json!(["E", "P0", "P1"]));
    assert_eq!(r["issues"][0]["parent"], Value::Null, "E must not inherit itself as parent");
    assert_eq!(r["issues"][1]["parent"], "Acme/widgets#1");
    assert_eq!(r["issues"][2]["parent"], "Acme/widgets#1");
    assert_eq!(r["issues"][2]["wiring"]["parent"]["status"], "linked");
    assert_eq!(r["issues"][2]["wiring"]["blockedBy"][0]["status"], "error");
    assert_eq!(r["errors"].as_array().unwrap().len(), 1);
    assert_eq!(r["errors"][0]["op"], "addBlockedBy");
    assert_eq!(r["errors"][0]["permission"], true);
    assert!(h.app.store.new_issues().unwrap().is_empty(), "report: false skips board new-issues");
}

#[tokio::test]
async fn github_dependency_and_label_helpers_are_idempotent_and_support_removal() {
    let gh = FakeGitHub::default();
    gh.set_issue("Acme/widgets", github_issue(1, "Epic", &[], T0));
    gh.set_issue("Acme/widgets", github_issue(2, "New Epic", &[], T0));
    gh.set_issue("Acme/widgets", github_issue(3, "Blocker", &[], T0));
    gh.set_issue("Acme/widgets", github_issue(4, "Task", &[], T0));

    let repo = github::read_repo(&gh, "Acme", "widgets").await.unwrap();
    let epic = github::read_issue_node(&gh, "Acme", "widgets", 1).await.unwrap();
    let new_epic = github::read_issue_node(&gh, "Acme", "widgets", 2).await.unwrap();
    let blocker = github::read_issue_node(&gh, "Acme", "widgets", 3).await.unwrap();
    let task = github::read_issue_node(&gh, "Acme", "widgets", 4).await.unwrap();

    // addBlockedBy -> Linked, repeat -> AlreadyLinked, removeBlockedBy -> Removed, repeat -> NotLinked.
    assert_eq!(github::add_blocked_by(&gh, &task.id, &blocker.id).await.unwrap(), LinkOutcome::Linked);
    assert_eq!(github::add_blocked_by(&gh, &task.id, &blocker.id).await.unwrap(), LinkOutcome::AlreadyLinked);
    assert_eq!(github::remove_blocked_by(&gh, &task.id, &blocker.id).await.unwrap(), UnlinkOutcome::Removed);
    assert_eq!(github::remove_blocked_by(&gh, &task.id, &blocker.id).await.unwrap(), UnlinkOutcome::NotLinked);

    // addSubIssue -> Linked, repeat -> AlreadyLinked, different parent without replace -> Err, with replace -> Linked.
    assert_eq!(github::add_sub_issue(&gh, &epic.id, &task.id, false).await.unwrap(), LinkOutcome::Linked);
    assert_eq!(github::add_sub_issue(&gh, &epic.id, &task.id, false).await.unwrap(), LinkOutcome::AlreadyLinked);
    let conflict = github::add_sub_issue(&gh, &new_epic.id, &task.id, false).await.unwrap_err();
    assert!(conflict.message.contains("already has a parent"), "{conflict}");
    assert_eq!(github::add_sub_issue(&gh, &new_epic.id, &task.id, true).await.unwrap(), LinkOutcome::Linked);
    assert_eq!(github::remove_sub_issue(&gh, &new_epic.id, &task.id).await.unwrap(), UnlinkOutcome::Removed);
    assert_eq!(github::remove_sub_issue(&gh, &new_epic.id, &task.id).await.unwrap(), UnlinkOutcome::NotLinked);

    // ensure_label creates once then returns Existing.
    let spec = LabelSpec { name: "track: api", alt_name: Some("track:api"), color: "1d76db", description: None };
    let first = github::ensure_label(&gh, &repo, &spec).await.unwrap();
    assert!(matches!(first, EnsureLabelOutcome::Created(_)));
    let second = github::ensure_label(&gh, &repo, &spec).await.unwrap();
    assert!(matches!(second, EnsureLabelOutcome::Existing(_)));

    // Both addSubIssue and removeSubIssue pass GraphQL-Features: sub_issues header.
    let sub_ops: Vec<Value> = gh
        .calls()
        .into_iter()
        .filter(|c| matches!(c["operation"].as_str(), Some("addSubIssue" | "removeSubIssue")))
        .collect();
    assert!(!sub_ops.is_empty());
    for c in sub_ops {
        assert_eq!(c["headers"]["GraphQL-Features"], "sub_issues", "{c}");
    }
}

#[test]
fn catalog_exposes_extended_wf_issue_and_wf_file_issues() {
    let entries = inspan::catalog::builtins();
    let issue = entries.iter().find(|e| e.name == "wf.issue").unwrap();
    for field in ["blockedBy", "parent", "track", "priority", "sync"] {
        assert!(issue.signature.contains(field), "wf.issue signature missing {field}: {}", issue.signature);
        assert!(issue.input_schema["properties"].get(field).is_some(), "wf.issue schema missing {field}");
    }
    let file_issues = entries.iter().find(|e| e.name == "wf.fileIssues").unwrap();
    for field in ["blockedBy", "parent", "track", "priority", "touches", "queue"] {
        assert!(
            file_issues.signature.contains(field),
            "wf.fileIssues signature missing {field}: {}",
            file_issues.signature
        );
    }
}

#[tokio::test]
async fn wf_file_issues_returns_completed_results_when_a_later_create_issue_fails() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");
    h.github.set_issue("Acme/widgets", github_issue(10, "Existing prereq", &[], T0));
    h.github.fault(Rule::on("addBlockedBy").fail(Failure::typed("FORBIDDEN", "No permission for blockedBy")));
    h.github.fault(Rule::on("createIssue").nth(Nth::From(2)).fail(Failure::typed("FORBIDDEN", "Secondary rate limit")));

    let r = result(
        &h.exec_as(
            WORKER,
            r##"async () => wf.fileIssues({
                repo: "Acme/widgets",
                issues: [
                    { id: "A", title: "First issue", blockedBy: ["#10"] },
                    { id: "B", title: "Second issue", blockedBy: ["A"] },
                    { id: "C", title: "Third issue", blockedBy: ["B"] },
                ],
            })"##,
        )
        .await,
    );

    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["order"], json!(["A"]));
    assert_eq!(r["issues"].as_array().unwrap().len(), 1);
    assert_eq!(r["issues"][0]["url"], "https://github.com/Acme/widgets/issues/11");
    assert_eq!(r["issues"][0]["wiring"]["ok"], false);
    assert_eq!(r["issues"][0]["wiring"]["blockedBy"][0]["status"], "error");
    assert_eq!(r["issues"][0]["reported"]["added"], true);
    assert_eq!(r["byId"]["A"]["number"], 11);
    assert!(r["byId"].get("B").is_none());
    let errs = r["errors"].as_array().unwrap();
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(
        errs.iter().any(|e| e["op"] == "addBlockedBy" && e["issue"] == "Acme/widgets#11" && e["permission"] == true)
    );
    assert!(errs.iter().any(|e| e["op"] == "createIssue" && e["issue"] == "B" && e["permission"] == true));
    assert!(h.github.issue("Acme/widgets", 12).is_none(), "C must not be created after B failed");
}

#[tokio::test]
async fn wf_file_issues_reports_board_store_failure_without_hiding_created_github_issues() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");
    {
        let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
        db.execute(
            "CREATE TRIGGER fail_second_issue BEFORE INSERT ON new_issues \
             WHEN json_extract(NEW.data, '$.number') = 2 \
             BEGIN SELECT RAISE(ABORT, 'simulated store failure'); END;",
            [],
        )
        .unwrap();
    }

    let r = result(
        &h.exec_as(
            WORKER,
            r#"async () => wf.fileIssues({
                repo: "Acme/widgets",
                issues: [
                    { id: "A", title: "First issue" },
                    { id: "B", title: "Second issue", blockedBy: ["A"] },
                    { id: "C", title: "Third issue", blockedBy: ["B"] },
                ],
            })"#,
        )
        .await,
    );

    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["order"], json!(["A", "B", "C"]));
    assert_eq!(r["issues"].as_array().unwrap().len(), 3);
    assert_eq!(r["issues"][0]["reported"]["added"], true);
    assert_eq!(r["issues"][1]["url"], "https://github.com/Acme/widgets/issues/2");
    assert_eq!(r["issues"][1]["reported"]["added"], false);
    assert!(r["issues"][1]["reported"]["error"].as_str().unwrap().contains("simulated store failure"), "{r}");
    assert_eq!(r["issues"][2]["url"], "https://github.com/Acme/widgets/issues/3");
    assert_eq!(r["issues"][2]["reported"]["added"], true);
    assert_eq!(r["errors"].as_array().unwrap().len(), 1);
    assert_eq!(r["errors"][0]["op"], "reportBoard");
    assert_eq!(r["errors"][0]["issue"], "Acme/widgets#2");
}

const STATUSES: &[&str] = &["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"];

#[tokio::test]
async fn wf_issue_status_sets_the_status_named_case_insensitively() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(7, "Grader", &[], T0));

    let r = result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#7', status: 'in PROGRESS' })").await);
    assert_eq!(
        r,
        json!({"set": true, "changed": true, "issue": "Acme/widgets#7", "status": "In progress", "previous": null})
    );
    assert_eq!(h.github.issue_status("Acme/widgets", 7).as_deref(), Some("In progress"));

    let r = result(
        &h.exec_as(
            WORKER,
            "async () => wf.issueStatus({ url: 'https://github.com/Acme/widgets/issues/7', status: 'In review' })",
        )
        .await,
    );
    assert_eq!(r["changed"], true, "{r}");
    assert_eq!(r["previous"], "In progress");
    assert_eq!(h.github.issue_status("Acme/widgets", 7).as_deref(), Some("In review"));

    let writes = h.github.operations().iter().filter(|o| *o == "setIssueStatus").count();
    let r = result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#7', status: 'in review' })").await);
    assert_eq!(
        r,
        json!({"set": true, "changed": false, "issue": "Acme/widgets#7", "status": "In review", "previous": "In review"})
    );
    assert_eq!(
        h.github.operations().iter().filter(|o| *o == "setIssueStatus").count(),
        writes,
        "an issue already at the status is not written again"
    );
}

#[tokio::test]
async fn wf_issue_status_is_a_no_op_when_the_repo_has_no_planning_statuses() {
    let h = H::new();
    h.github.set_issue("Acme/widgets", github_issue(7, "Grader", &[], T0));

    let r = result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#7', status: 'In progress' })").await);
    assert_eq!(r["set"], false, "{r}");
    assert_eq!(r["reason"], "noStatuses");
    assert_eq!(r["message"], "Acme/widgets has no planning statuses; Acme/widgets#7 was left as is");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
    assert_eq!(h.github.issue_status("Acme/widgets", 7), None);
}

#[tokio::test]
async fn wf_issue_status_is_a_no_op_when_the_status_name_is_missing() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(7, "Grader", &[], T0));

    let r = result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#7', status: 'Shipped' })").await);
    assert_eq!(r["set"], false, "{r}");
    assert_eq!(r["reason"], "unknownStatus");
    assert_eq!(r["available"], json!(STATUSES));
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
    assert_eq!(h.github.issue_status("Acme/widgets", 7), None);
}

#[tokio::test]
async fn wf_issue_status_reports_a_failed_write_without_throwing() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(7, "Grader", &[], T0));
    h.github
        .fault(Rule::on("setIssueStatus").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));

    let r = result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#7', status: 'Done' })").await);
    assert_eq!(r["set"], false, "{r}");
    assert_eq!(r["reason"], "failed");
    assert_eq!(r["permission"], true);
    assert_eq!(r["message"], "setting Acme/widgets#7 to \"Done\" failed: Resource not accessible by integration");
    assert_eq!(h.github.issue_status("Acme/widgets", 7), None);

    h.github.clear_faults();
    h.github.unreachable();
    let r = result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#7', status: 'Done' })").await);
    assert_eq!(r["set"], false, "{r}");
    assert_eq!(r["reason"], "failed");

    h.github.clear_faults();
    let r = result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#99', status: 'Done' })").await);
    assert_eq!(r["set"], false, "{r}");
    assert_eq!(r["reason"], "failed");
}

#[tokio::test]
async fn wf_issue_status_rejects_a_malformed_issue_or_empty_status() {
    let h = H::new();
    let out = h.exec("async () => wf.issueStatus({ url: 'PROJ-12', status: 'Done' })").await;
    assert!(err_text(&out).contains("wf.issueStatus: \"PROJ-12\" is not a GitHub issue"), "{}", out.text);
    let out = h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#7', status: '  ' })").await;
    assert!(err_text(&out).contains("wf.issueStatus: status must not be empty"), "{}", out.text);
    assert!(h.github.operations().is_empty());
}

#[tokio::test]
async fn wf_issue_files_into_backlog_and_never_moves_a_worked_issue_back() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(7, "Grader", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(8, "Rubric", &[], T0));

    let r = result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#7' })").await);
    assert_eq!(r["added"], true, "{r}");
    assert_eq!(
        r["issueStatus"],
        json!({"set": true, "changed": true, "issue": "Acme/widgets#7", "status": "Backlog", "previous": null})
    );
    assert_eq!(h.github.issue_status("Acme/widgets", 7).as_deref(), Some("Backlog"));

    result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#8', status: 'In progress' })").await);
    let r = result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#8' })").await);
    assert_eq!(r["issueStatus"]["set"], false, "{r}");
    assert_eq!(r["issueStatus"]["reason"], "kept");
    assert_eq!(h.github.issue_status("Acme/widgets", 8).as_deref(), Some("In progress"));

    let calls = h.github.calls().len();
    let r = result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#7', sync: false })").await);
    assert!(r.get("issueStatus").is_none(), "{r}");
    assert_eq!(h.github.calls().len(), calls, "sync: false makes no GitHub call");
}

#[tokio::test]
async fn wf_file_issues_sets_backlog_or_todo_for_a_queued_issue() {
    let cfg = Config {
        flow: Some(FlowConfig {
            repos: Some(vec!["Acme/widgets".into()]),
            opt_in: Some(OptIn { label: Some("flow".into()), milestone: None }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let h = H::build(Vec::new(), cfg);
    h.github.add_repo("Acme/widgets");
    h.github.set_planning_statuses("Acme/widgets", STATUSES);

    let r = result(
        &h.exec_as(
            WORKER,
            r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [
                { id: "A", title: "Later" },
                { id: "B", title: "Next", queue: true },
            ] })"#,
        )
        .await,
    );
    assert_eq!(r["ok"], true, "{r}");
    let (a, b) = (r["byId"]["A"]["number"].as_u64().unwrap(), r["byId"]["B"]["number"].as_u64().unwrap());
    assert_eq!(h.github.issue_status("Acme/widgets", a).as_deref(), Some("Backlog"));
    assert_eq!(h.github.issue_status("Acme/widgets", b).as_deref(), Some("Todo"));
    let statuses: Vec<&Value> = r["issues"].as_array().unwrap().iter().map(|i| &i["issueStatus"]["status"]).collect();
    assert_eq!(statuses, [&json!("Backlog"), &json!("Todo")]);
}

#[tokio::test]
async fn filing_and_launching_in_a_repo_without_planning_statuses_behave_as_before() {
    let h = H::new();
    map_widgets(&h);
    h.github.add_repo("Acme/widgets");
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));

    let r = result(&h.exec_as(WORKER, REPORT).await);
    assert_eq!(r["added"], true, "{r}");
    assert!(r.get("issueStatus").is_none(), "{r}");

    let r = result(
        &h.exec_as(WORKER, r#"async () => wf.fileIssues({ repo: "Acme/widgets", issues: [{ title: "More" }] })"#).await,
    );
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["issues"][0].get("issueStatus").is_none(), "{r}");

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await);
    assert_eq!(r["ok"], true, "{r}");
    assert!(r.get("issueStatus").is_none(), "{r}");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
}

#[tokio::test]
async fn a_launched_ticket_moves_its_issue_to_in_progress_and_reports_a_failed_write() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(42, "Fix the rubric", &[], T0));
    result(&h.exec_as(WORKER, REPORT).await);

    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await);
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["issueStatus"]["status"], "In progress", "{r}");
    assert_eq!(r["issueStatus"]["previous"], "Backlog", "{r}");
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));

    h.github
        .fault(Rule::on("setIssueStatus").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));
    let r = result(&h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#42' })").await);
    assert_eq!(r["ok"], true, "a failed Status write does not hold up the launch: {r}");
    assert_eq!(r["issueStatus"]["set"], false, "{r}");
    assert_eq!(r["issueStatus"]["reason"], "failed");
    assert_eq!(h.github.issue_status("Acme/widgets", 42), None);
}

#[tokio::test]
async fn a_launch_confirmed_only_by_a_resend_still_moves_its_issue_and_clears_it_from_new_issues() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    result(&h.exec_as(WORKER, REPORT).await);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));

    let out = h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await;
    assert!(out.text.contains("did not confirm launching widgets#41"), "{}", out.text);
    assert_ne!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
    assert_eq!(h.app.store.new_issues().unwrap().len(), 1);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
    assert!(h.app.store.new_issues().unwrap().is_empty());
}

#[tokio::test]
async fn a_launch_keeps_its_post_launch_steps_stored_until_they_finish() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    let gate = Gate::new();
    h.github.fault(Rule::on("setIssueStatus").call(1).gate(&gate));

    let scenario = async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })"), async {
            gate.arrived().await;
            let queued = h.app.store.launch_after_all().unwrap();
            h.app.wf.resume_launches().await.unwrap();
            let still = h.app.store.launch_after_all().unwrap();
            gate.release();
            (queued, still)
        })
    };
    let (launched, (queued, still)) = tokio::time::timeout(std::time::Duration::from_secs(10), scenario)
        .await
        .expect("the launch never moved its Status");

    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].1.after.status.as_deref(), Some("Acme/widgets#41"));
    assert_eq!(queued[0].1.after.new_issue_seq, Some(1));
    assert_eq!(still, queued);
    assert_eq!(result(&launched)["issueStatus"]["status"], "In progress");
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
    let mut replacement = h.app.store.launched_reports().unwrap().remove(0);
    replacement.github.node_id = Some("I_replacement".into());
    let seq = h.app.store.new_issue_add("acme/widgets#41", &replacement).unwrap().unwrap();
    h.app.store.launch_after_put(&queued[0].0, &queued[0].1).unwrap();
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(h.app.store.new_issue_get(seq).unwrap(), Some(replacement));
}

#[tokio::test]
async fn replay_cannot_archive_a_report_restored_by_drop_during_the_status_move() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    let gate = Gate::new();
    h.github.fault(Rule::on("setIssueStatus").call(1).gate(&gate));

    let scenario = async {
        tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })"), async {
            gate.arrived().await;
            let (thread, queued) = h.app.store.launch_after_all().unwrap().remove(0);
            let p = h.app.store.pending_all().unwrap().remove(0);
            assert_eq!(queued.after.report_launch_id, p.launch_id);
            let dropped = h.app.wf.drop_launch(&p.label, p.launch_id.as_deref().unwrap()).await.unwrap();
            assert_eq!(dropped["report"], "n1");
            let remaining = h.app.store.launch_after_get(&thread).unwrap().unwrap();
            assert_eq!(remaining.after.new_issue_seq, None);
            assert_eq!(remaining.after.status, queued.after.status);
            gate.release();
            (thread, queued)
        })
    };
    let (launched, (thread, queued)) =
        tokio::time::timeout(std::time::Duration::from_secs(10), scenario).await.unwrap();
    assert_eq!(result(&launched)["ok"], true);
    h.app.store.launch_after_put(&thread, &queued).unwrap();
    h.app.wf.resume_launches().await.unwrap();
    assert!(h.app.store.new_issue_get(1).unwrap().is_some());
    assert!(h.app.store.launched_reports().unwrap().is_empty());
}

#[tokio::test]
async fn a_resent_launch_frees_its_label_once_t3_confirms_its_thread() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 is restarting")));
    h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await;
    let p = h.app.store.pending_all().unwrap();
    let (label, id) = (p[0].label.clone(), p[0].launch_id.clone().unwrap());
    let gate = Gate::new();
    h.github.fault(Rule::on("setIssueStatus").call(1).gate(&gate));

    let scenario = async {
        tokio::join!(h.app.wf.resume_launches(), async {
            gate.arrived().await;
            h.app.wf.drop_launch(&label, &id).await.unwrap();
            let again = h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })");
            let sent = async {
                while h.fake.launched().len() < 2 {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            };
            tokio::pin!(again);
            let early = tokio::select! {
                r = &mut again => Some(r),
                () = sent => None,
            };
            gate.release();
            match early {
                Some(r) => r,
                None => again.await,
            }
        })
    };
    let (resumed, again) =
        tokio::time::timeout(std::time::Duration::from_secs(10), scenario).await.expect("the resend never finished");

    resumed.unwrap();
    assert_eq!(result(&again)["ok"], true, "{}", again.text);
    assert_eq!(h.fake.launched().len(), 2);
}

#[tokio::test]
async fn queued_post_launch_steps_leave_the_queue_only_once_they_finish() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    let queued = LaunchAfter {
        label: "widgets#41".into(),
        project: None,
        after: AfterLaunch { status: Some("Acme/widgets#41".into()), ..Default::default() },
        attempts: 0,
    };
    h.app.store.launch_after_put("t-widgets-41", &queued).unwrap();
    let gate = Gate::new();
    h.github.fault(Rule::on("setIssueStatus").call(1).gate(&gate));

    let scenario = async {
        tokio::join!(h.app.wf.resume_launches(), async {
            gate.arrived().await;
            let during = h.app.store.launch_after_all().unwrap();
            gate.release();
            during
        })
    };
    let (resumed, during) =
        tokio::time::timeout(std::time::Duration::from_secs(10), scenario).await.expect("the queued steps never ran");
    resumed.unwrap();

    assert_eq!(during, vec![("t-widgets-41".to_string(), queued)]);
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

fn queue_status_move(h: &H) {
    let queued = LaunchAfter {
        label: "widgets#41".into(),
        project: None,
        after: AfterLaunch {
            status: Some("Acme/widgets#41".into()),
            new_issue: Some("acme/widgets#41".into()),
            ..Default::default()
        },
        attempts: 0,
    };
    h.app.store.launch_after_put("t-widgets-41", &queued).unwrap();
}

#[tokio::test]
async fn a_failed_post_launch_step_stays_queued_and_runs_again_next_pass() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    queue_status_move(&h);
    h.github.fault(Rule::on("setIssueStatus").call(1).fail(Failure::down("GitHub is down")));

    h.app.wf.resume_launches().await.unwrap();

    assert_ne!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
    let kept = h.app.store.launch_after_get("t-widgets-41").unwrap().expect("the failed steps stay queued");
    assert_eq!(kept.attempts, 1);
    assert_eq!(kept.after, AfterLaunch { status: Some("Acme/widgets#41".into()), ..Default::default() });

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_resent_launch_whose_status_move_fails_spends_one_attempt_per_pass() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    result(&h.exec_as(WORKER, REPORT).await);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    h.github.fault(Rule::on("setIssueStatus").fail(Failure::down("GitHub is down")));
    let out = h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await;
    assert!(out.text.contains("did not confirm launching widgets#41"), "{}", out.text);

    h.app.wf.resume_launches().await.unwrap();

    let queued = h.app.store.launch_after_all().unwrap();
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].1.attempts, 1);
}

#[tokio::test]
async fn a_post_launch_step_that_keeps_failing_is_dropped_after_five_passes() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    queue_status_move(&h);
    h.github.fault(Rule::on("setIssueStatus").fail(Failure::down("GitHub is down")));

    for _ in 0..4 {
        h.app.wf.resume_launches().await.unwrap();
    }
    assert_eq!(h.app.store.launch_after_get("t-widgets-41").unwrap().map(|q| q.attempts), Some(4));
    h.app.wf.resume_launches().await.unwrap();

    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_launch_whose_status_move_fails_leaves_it_for_the_next_pass() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    h.github.fault(Rule::on("setIssueStatus").call(1).fail(Failure::down("GitHub is down")));

    let launched = result(&h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await);

    assert_eq!(launched["issueStatus"]["set"], false, "{launched}");
    assert_eq!(h.app.store.launch_after_all().unwrap().len(), 1);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_launch_during_filing_keeps_in_progress_over_backlog() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    let gate = Gate::new();
    h.github.fault(Rule::on("issueStatus").call(1).gate(&gate));

    let scenario = async {
        tokio::join!(
            h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#41' })"),
            async {
                gate.arrived().await;
                h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await
            },
            async {
                gate.arrived().await;
                while h.app.wf.reach().count(ReachPoint::StatusWriteWaited) == 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                gate.release();
            },
        )
    };
    let (filed, launched, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), scenario)
        .await
        .expect("filing never read the Status, or the launch never waited on its Status write");

    assert_eq!(result(&filed)["issueStatus"]["status"], "Backlog");
    assert_eq!(result(&launched)["issueStatus"]["status"], "In progress");
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_slow_status_write_does_not_hold_the_flow_lock_against_the_next_launch() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    h.github.set_issue("Acme/widgets", github_issue(42, "Fix the rubric", &[], T0));
    let gate = Gate::new();
    h.github.fault(Rule::on("setIssueStatus").call(1).gate(&gate));

    let (first, ()) = tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })"), async {
        gate.arrived().await;
        let next = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#42' })"),
        )
        .await
        .expect("the second launch waited on the first launch's Status write");
        let next = result(&next);
        assert_eq!(next["issueStatus"]["status"], "In progress", "{next}");
        gate.release();
    });

    let first = result(&first);
    assert_eq!(first["issueStatus"]["status"], "In progress", "{first}");
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
}

async fn ticket_on(h: &H, issue: &str) {
    let code = format!("async () => wf.init({{ role: 'ticket', issue: '{issue}' }})");
    assert_eq!(result(&h.exec_as(TICKET, &code).await)["parent"], BOARD);
}

async fn ticket_sends(h: &H, kind: &str) -> Value {
    h.wf(TICKET, "send", json!({"kind": kind, "body": "widgets#41 is done"})).await
}

#[tokio::test]
async fn a_rejoin_during_the_status_read_prevents_a_stale_write() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    h.github.close_issue("Acme/widgets", 41);
    let gate = Gate::new();
    h.github.fault(Rule::on("issueStatus").call(1).gate(&gate));
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(ticket_sends(&h, "handoff"), async {
            gate.arrived().await;
            h.wf(
                TICKET,
                "join",
                json!({"parent":BOARD,"role":"ticket","label":"widgets#42","issue":"Acme/widgets#42"}),
            )
            .await;
            gate.release();
        })
    })
    .await
    .unwrap();
    assert!(!h.github.operations().iter().any(|op| op == "setIssueStatus"));
    assert_eq!(h.github.issue_status("Acme/widgets", 41), None);
}

#[tokio::test]
async fn conflicting_workers_cannot_move_either_closed_issues_status() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "role": "ticket", "label": "widgets#41"})).await;
    for (worker, repo) in [("mcp:first", "fork/widgets"), ("mcp:second", "acme/widgets")] {
        h.github.set_planning_statuses(repo, STATUSES);
        h.github.set_issue(repo, github_issue(41, "Fix the grader", &[], T0));
        h.github.close_issue(repo, 41);
        h.fake.put(inspan::fake::thread(worker, "running", T0));
        h.wf(
            worker,
            "join",
            json!({"parent": TICKET, "role": "worker", "label": worker, "issue": format!("{repo}#41")}),
        )
        .await;
    }

    let out = ticket_sends(&h, "closed").await;
    assert_eq!(out["closed"], true);
    assert!(out.get("issueStatus").is_none(), "{out}");
    assert!(!h.github.operations().iter().any(|op| op == "setIssueStatus"));
    assert_eq!(h.github.issue_status("fork/widgets", 41), None);
    assert_eq!(h.github.issue_status("acme/widgets", 41), None);
}

#[tokio::test]
async fn agreeing_workers_still_settle_their_parent_when_node_lookup_fails() {
    let h = H::new();
    h.github.set_planning_statuses("acme/widgets", STATUSES);
    h.github.set_issue("acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    h.github.close_issue("acme/widgets", 41);
    h.wf(TICKET, "join", json!({"parent": BOARD, "role": "ticket", "label": "widgets#41"})).await;
    for n in [42, 43] {
        let worker = format!("mcp:part-{n}");
        h.fake.put(inspan::fake::thread(&worker, "running", T0));
        h.wf(
            &worker,
            "join",
            json!({"parent": TICKET, "role": "worker", "label": worker,
            "issue": format!("acme/widgets#{n}"), "parentIssue": "acme/widgets#41"}),
        )
        .await;
    }
    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("transient")));
    let out = ticket_sends(&h, "handoff").await;
    assert_eq!(out["issueStatus"]["status"], "Done", "{out}");
    assert_eq!(h.github.issue_status("acme/widgets", 41).as_deref(), Some("Done"));
}

#[tokio::test]
async fn a_ticket_that_closes_its_issue_lands_it_on_done() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#41', status: 'In review' })").await);
    ticket_on(&h, "Acme/widgets#41").await;
    h.github.close_issue("Acme/widgets", 41);

    let r = ticket_sends(&h, "handoff").await;
    assert_eq!(
        r["issueStatus"],
        json!({"set": true, "changed": true, "issue": "Acme/widgets#41", "status": "Done", "previous": "In review"}),
        "{r}"
    );
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("Done"));
}

#[tokio::test]
async fn a_ticket_closed_as_not_planned_lands_its_issue_on_not_planned() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#41', status: 'In progress' })").await);
    ticket_on(&h, "Acme/widgets#41").await;
    h.github.close_issue_as("Acme/widgets", 41, "NOT_PLANNED");

    let r = ticket_sends(&h, "closed").await;
    assert_eq!(r["issueStatus"]["status"], "Not planned", "{r}");
    assert_eq!(r["issueStatus"]["previous"], "In progress", "{r}");
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("Not planned"));
}

#[tokio::test]
async fn a_ticket_that_leaves_its_issue_open_moves_nothing() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    result(&h.exec("async () => wf.issueStatus({ url: 'Acme/widgets#41', status: 'In progress' })").await);
    ticket_on(&h, "Acme/widgets#41").await;
    let writes = h.github.operations().iter().filter(|o| *o == "setIssueStatus").count();

    let r = ticket_sends(&h, "closed").await;
    assert!(r.get("issueStatus").is_none(), "{r}");
    assert_eq!(h.github.operations().iter().filter(|o| *o == "setIssueStatus").count(), writes);
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_closed_ticket_in_a_repo_without_planning_statuses_behaves_as_before() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    h.github.close_issue("Acme/widgets", 41);

    let r = ticket_sends(&h, "handoff").await;
    assert_eq!(r["closed"], true, "{r}");
    assert!(r.get("issueStatus").is_none(), "{r}");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()));
    assert_eq!(h.github.issue_status("Acme/widgets", 41), None);
}

#[tokio::test]
async fn a_failed_done_write_is_reported_and_the_handoff_still_lands() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    h.github.close_issue("Acme/widgets", 41);
    h.github
        .fault(Rule::on("setIssueStatus").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));

    let r = ticket_sends(&h, "handoff").await;
    assert_eq!(r["issueStatus"]["set"], false, "{r}");
    assert_eq!(r["issueStatus"]["reason"], "failed", "{r}");
    assert!(
        h.app.store.link_get(TICKET).unwrap().unwrap().closed,
        "a failed Status write does not hold up the handoff"
    );
}

fn open_issue_cards(h: &H) -> Vec<inspan::board::Card> {
    h.app.wf.cards().unwrap().into_iter().filter(|c| c.open_issue.is_some()).collect()
}

#[tokio::test]
async fn a_ticket_that_hands_off_on_an_open_issue_cards_the_issue() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;

    let r = ticket_sends(&h, "handoff").await;

    assert_eq!(r["closed"], true, "{r}");
    assert_eq!(r["openIssue"]["issue"], "Acme/widgets#41", "{r}");
    let cards = open_issue_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let card = &cards[0];
    assert_eq!(r["openIssue"]["card"], card.id.as_str(), "{r}");
    assert_eq!(card.kind, "report");
    assert_eq!(card.ticket, None, "the ticket is closed, so the card stands on its own");
    assert_eq!(card.open_issue.as_ref().map(|o| o.ticket.as_str()), Some(TICKET));
    assert_eq!(card.options, ["closed it", "launch again"]);
    assert!(card.pr.is_none(), "{:?}", card.pr);
    let shown =
        snapshot(&h)["cards"].as_array().unwrap().iter().find(|c| c["id"] == card.id.as_str()).cloned().unwrap();
    assert_eq!(
        shown["openIssue"],
        json!({"issue": "Acme/widgets#41", "ticket": TICKET, "node": "I_acme/widgets#41"}),
        "{shown}"
    );
    assert_eq!(
        card.text,
        "Acme/widgets#41 is still open (https://github.com/Acme/widgets/issues/41): close it and reply \
         \"closed it\", or reply what remains"
    );
    assert!(!h.github.operations().iter().any(|o| o.to_ascii_lowercase().contains("close")), "never closes the issue");
}

#[tokio::test]
async fn the_open_issue_link_survives_the_longest_github_names() {
    let h = H::new();
    let repo = format!("{}/{}", "o".repeat(39), "r".repeat(100));
    h.github.add_repo(&repo);
    h.github.set_issue(&repo, github_issue(2_147_483_647, "Fix the grader", &[], T0));
    ticket_on(&h, &format!("{repo}#2147483647")).await;

    ticket_sends(&h, "handoff").await;

    let card = open_issue_cards(&h).remove(0);
    let url = format!("https://github.com/{repo}/issues/2147483647");
    assert!(card.text.contains(&format!("({url})")), "{}", card.text);
}

#[tokio::test]
async fn a_ticket_that_hands_off_on_a_closed_issue_opens_no_card() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    h.github.close_issue("Acme/widgets", 41);

    let r = ticket_sends(&h, "handoff").await;

    assert!(r.get("openIssue").is_none(), "{r}");
    assert!(open_issue_cards(&h).is_empty());
}

#[tokio::test]
async fn an_open_issue_is_carded_in_a_repo_without_planning_statuses() {
    let h = H::new();
    h.github.add_repo("Acme/widgets");
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;

    let r = ticket_sends(&h, "closed").await;

    assert!(r.get("issueStatus").is_none(), "{r}");
    assert_eq!(r["openIssue"]["issue"], "Acme/widgets#41", "{r}");
    let cards = open_issue_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].text.starts_with("Acme/widgets#41 is still open ("), "{}", cards[0].text);
    let full = h.app.store.msg_get(cards[0].handle.as_deref().unwrap()).unwrap().unwrap();
    assert!(
        full.body.contains("Ticket mcp:ticket closed, but no pull request closed Acme/widgets#41"),
        "{}",
        full.body
    );
}

#[tokio::test]
async fn closed_it_settles_the_card_only_once_the_issue_is_closed() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0).id;

    let early = h.app.wf.answer(&card, "closed it").await.unwrap_err().to_string();
    assert!(early.contains("Acme/widgets#41 is still open on GitHub"), "{early}");
    assert_eq!(open_issue_cards(&h).len(), 1, "the card stays while the issue is open");

    h.github.close_issue("Acme/widgets", 41);
    let out = h.app.wf.answer(&card, "closed it").await.unwrap();

    assert_eq!(out["closed"], true, "{out}");
    assert_eq!(out["issueStatus"]["status"], "Done", "{out}");
    assert!(open_issue_cards(&h).is_empty());
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("Done"));
}

#[tokio::test]
async fn launch_again_starts_a_new_ticket_for_the_open_issue() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0).id;

    let asked = h.app.wf.answer(&card, "what is left?").await.unwrap_err().to_string();
    assert!(asked.contains("no thread can answer a question"), "{asked}");

    let out = h.app.wf.answer(&card, "launch again").await.unwrap();

    assert_eq!(out["launch"]["ok"], true, "{out}");
    assert!(open_issue_cards(&h).is_empty());
    let pending = h.app.store.pending_all().unwrap();
    assert!(
        pending.iter().any(|p| p.identity.issue.as_deref().is_some_and(|i| i.contains("widgets") && i.contains("41"))),
        "a new ticket launch holds the issue: {pending:?}"
    );
}

#[tokio::test]
async fn a_typed_answer_launches_a_new_ticket_told_what_remains() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    ticket_sends(&h, "closed").await;
    let card = open_issue_cards(&h).remove(0).id;

    let out = h.app.wf.answer(&card, "Do the docs page for the new flag").await.unwrap();

    assert_eq!(out["note"], "Do the docs page for the new flag", "{out}");
    assert!(open_issue_cards(&h).is_empty());
    let launched = h.fake.launched();
    let msg = launched.last().unwrap()["message"].as_str().unwrap();
    assert!(
        msg.starts_with(
            "Work https://github.com/Acme/widgets/issues/41 with the inspan-ticket skill.\n\n\
             The user says this remains of the issue: Do the docs page for the new flag\n\n"
        ),
        "{msg}"
    );
}

async fn finished_with_jev(
    replies: bool,
    script: Vec<crate::reply_check::Step>,
) -> (H, std::sync::Arc<crate::reply_check::Jev>, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let h = H::build(Vec::new(), crate::reply_check::replies_config(dir.path(), replies));
    let (jev, base) = crate::reply_check::jev(script).await;
    crate::reply_check::with_jev(&h, &base);
    map_widgets(&h);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0).id;
    (h, jev, card, dir)
}

const STILL_OPEN: &str = "Why is this still open";

async fn reply(h: &H, card: &str, text: &str, decision: bool) -> anyhow::Result<Value> {
    h.app.wf.answer_reply(card, text, &CardRef::default(), decision, None).await
}

#[tokio::test]
async fn without_the_check_an_unpunctuated_question_on_a_finished_ticket_relaunches() {
    let (h, jev, card, _dir) = finished_with_jev(false, vec![crate::reply_check::Step::Say("question", None)]).await;

    let out = reply(&h, &card, STILL_OPEN, false).await.unwrap();

    assert_eq!(out["launch"]["ok"], true, "today's rule launches: {out}");
    assert_eq!(jev.requests(), 0);
}

#[tokio::test]
async fn a_dictated_question_on_a_finished_ticket_asks_before_any_relaunch() {
    let (h, jev, card, _dir) = finished_with_jev(true, vec![crate::reply_check::Step::Say("question", None)]).await;

    let out = reply(&h, &card, STILL_OPEN, false).await.unwrap();

    assert_eq!(out["clarify"]["kind"], "question", "{out}");
    assert_eq!(out["clarify"]["discuss"], false, "a finished ticket has no thread to discuss with: {out}");
    assert!(out["clarify"]["prompt"].as_str().unwrap().contains("Acme/widgets#41"), "{out}");
    assert!(h.fake.launched().is_empty(), "nothing relaunches before the user confirms");
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert_eq!(open_issue_cards(&h).len(), 1);
    assert_eq!(jev.state(0)["options"], json!(["closed it", "launch again"]));
    assert_eq!(jev.state(0)["reply"], STILL_OPEN);

    let unpinned = reply(&h, &card, STILL_OPEN, true).await.unwrap_err().to_string();
    assert!(unpinned.contains("at and token"), "a confirmation names the card it confirms: {unpinned}");
    assert!(h.fake.launched().is_empty());
    let seen = CardRef { at: out["at"].as_str(), token: out["token"].as_str() };
    let out = h.app.wf.answer_reply(&card, STILL_OPEN, &seen, true, out["clarify"]["check"].as_str()).await.unwrap();

    assert_eq!(out["launch"]["ok"], true, "a confirmed reply launches with it as what remains: {out}");
    assert_eq!(out["note"], STILL_OPEN, "{out}");
    assert_eq!(jev.requests(), 1, "a confirmed reply is not checked again");
    assert!(open_issue_cards(&h).is_empty());
}

#[tokio::test]
async fn closed_it_and_launch_again_are_never_checked() {
    let (h, jev, card, _dir) = finished_with_jev(true, vec![crate::reply_check::Step::Say("question", None)]).await;

    let early = reply(&h, &card, "Closed it", false).await.unwrap_err().to_string();
    assert!(early.contains("is still open on GitHub"), "{early}");
    let asked = reply(&h, &card, "what is left?", false).await.unwrap_err().to_string();
    assert!(asked.contains("no thread can answer a question"), "{asked}");
    let out = reply(&h, &card, "launch again", false).await.unwrap();

    assert_eq!(out["launch"]["ok"], true, "{out}");
    assert_eq!(jev.requests(), 0, "explicit verification and relaunch keep their own rules");
}

#[tokio::test]
async fn a_merge_word_on_a_finished_tickets_card_is_still_checked() {
    let (h, jev, card, _dir) = finished_with_jev(true, vec![crate::reply_check::Step::Say("question", None)]).await;

    let out = reply(&h, &card, "Merge status please", false).await.unwrap();

    assert_eq!(out["clarify"]["kind"], "question", "{out}");
    assert!(h.fake.launched().is_empty(), "nothing relaunches before the user confirms");
    assert_eq!(jev.requests(), 1);
}

#[tokio::test]
async fn what_remains_still_launches_when_the_check_reads_it_as_a_decision() {
    let (h, _jev, card, _dir) = finished_with_jev(true, vec![crate::reply_check::Step::Say("decision", None)]).await;

    let out = reply(&h, &card, "Do the docs page for the new flag", false).await.unwrap();

    assert_eq!(out["note"], "Do the docs page for the new flag", "{out}");
    assert_eq!(out["launch"]["ok"], true, "{out}");
}

#[tokio::test]
async fn a_failed_check_on_a_finished_ticket_keeps_the_launch_rule() {
    let (h, _jev, card, _dir) = finished_with_jev(true, vec![crate::reply_check::Step::Stall]).await;

    let out = reply(&h, &card, "Do the docs page for the new flag", false).await.unwrap();

    assert_eq!(out["launch"]["ok"], true, "{out}");
    assert_eq!(h.app.wf.reply_check_metrics().fallbacks, 1);
}

const RELAUNCH_CORPUS: &[(&str, &str)] = &[
    ("Why is this still open", "question"),
    ("what is left on it", "question"),
    ("hm i thought the last PR closed this", "comment"),
    ("not sure what happened here", "comment"),
    ("Do the docs page for the new flag", "decision"),
    ("finish the migration test", "decision"),
];

async fn relaunches(replies: bool) -> (usize, usize) {
    let (mut unexpected, mut missed) = (0, 0);
    for (text, kind) in RELAUNCH_CORPUS {
        let (h, jev, card, _dir) = finished_with_jev(replies, vec![crate::reply_check::Step::Fail(500)]).await;
        jev.label(text, kind);
        let out = reply(&h, &card, text, false).await.unwrap();
        let launched = out.get("launch").is_some();
        unexpected += usize::from(launched && *kind != "decision");
        missed += usize::from(!launched && *kind == "decision");
    }
    (unexpected, missed)
}

#[tokio::test]
async fn measured_unexpected_relaunches_on_a_labelled_corpus() {
    let (off, off_missed) = relaunches(false).await;
    let (on, on_missed) = relaunches(true).await;
    println!(
        "open-issue corpus: {} replies; unexpected relaunches off={off} on={on}; decisions not launched off={off_missed} on={on_missed}",
        RELAUNCH_CORPUS.len()
    );
    assert_eq!(off, 4, "today every unpunctuated question or comment relaunches");
    assert_eq!((on, on_missed), (0, 0));
}

#[tokio::test]
async fn closed_it_trusts_a_closed_issue_whose_status_write_fails() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0).id;
    h.github.close_issue("Acme/widgets", 41);
    h.github
        .fault(Rule::on("setIssueStatus").fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")));

    let out = h.app.wf.answer(&card, "closed it").await.unwrap();

    assert_eq!(out["closed"], true, "{out}");
    assert_eq!(out["issueStatus"]["reason"], "failed", "{out}");
    assert!(open_issue_cards(&h).is_empty());
}

async fn pin_node(h: &H, node: &str) {
    let mut ln = h.app.store.link_get(TICKET).unwrap().unwrap();
    ln.identity.issue_node = Some(node.into());
    h.app.store.link_save(&ln).unwrap();
}

#[tokio::test]
async fn closed_it_refuses_a_slug_that_now_names_another_issue() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut first = github_issue(41, "Fix the grader", &[], T0);
    first["id"] = json!("I_the_issue_the_ticket_worked");
    h.github.set_issue("Acme/widgets", first);
    ticket_on(&h, "Acme/widgets#41").await;
    pin_node(&h, "I_the_issue_the_ticket_worked").await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0);
    assert_eq!(card.open_issue.as_ref().and_then(|o| o.node.as_deref()), Some("I_the_issue_the_ticket_worked"));
    let mut other = github_issue(41, "Another repository's issue", &[], T0);
    other["id"] = json!("I_a_different_issue");
    h.github.set_issue("Acme/widgets", other);
    h.github.close_issue("Acme/widgets", 41);

    let err = h.app.wf.answer(&card.id, "closed it").await.unwrap_err().to_string();

    assert!(err.contains("now names a different GitHub issue"), "{err}");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write");
    assert_eq!(open_issue_cards(&h).len(), 1);
}

#[tokio::test]
async fn a_handoff_on_a_slug_that_now_names_another_issue_writes_and_cards_nothing() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    pin_node(&h, "I_the_issue_the_ticket_worked").await;
    h.github.close_issue("Acme/widgets", 41);

    let r = ticket_sends(&h, "handoff").await;

    assert_eq!(r["issueStatus"]["reason"], "otherIssue", "{r}");
    assert!(r.get("openIssue").is_none(), "{r}");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write on another issue");
    assert!(open_issue_cards(&h).is_empty());
}

#[tokio::test]
async fn a_fallback_read_of_another_issue_reports_other_issue() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    ticket_on(&h, "Acme/widgets#41").await;
    pin_node(&h, "I_the_issue_the_ticket_worked").await;
    h.github.fault(Rule::on("issueStatus").call(1).fail(Failure::down("GitHub blinked")));

    let r = ticket_sends(&h, "handoff").await;

    assert_eq!(r["issueStatus"]["reason"], "otherIssue", "{r}");
    assert!(r.get("openIssue").is_none(), "{r}");
    assert!(open_issue_cards(&h).is_empty());
}

#[tokio::test]
async fn closed_it_settles_when_the_stored_node_still_matches() {
    let h = H::new();
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    let node = github::issue_state(&*h.github, "Acme", "widgets", 41).await.unwrap().node.unwrap();
    ticket_on(&h, "Acme/widgets#41").await;
    pin_node(&h, &node).await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0).id;
    h.github.close_issue("Acme/widgets", 41);

    let out = h.app.wf.answer(&card, "closed it").await.unwrap();

    assert_eq!(out["issueStatus"]["status"], "Done", "{out}");
    assert!(open_issue_cards(&h).is_empty());
}

#[tokio::test]
async fn a_card_that_cannot_be_added_lands_on_the_feed() {
    let h = H::new();
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    h.github.add_repo("Acme/widgets");
    ticket_on(&h, "Acme/widgets#41").await;
    for id in inspan::wf::waiting_ids() {
        let item = inspan::store::WaitingItem { id, text: "filler".into(), from: None, link: None, at: T0.into() };
        h.app.store.waiting_insert(BOARD, &item, None).unwrap();
    }

    let r = ticket_sends(&h, "handoff").await;

    assert_eq!(r["closed"], true, "{r}");
    assert!(r.get("openIssue").is_none(), "{r}");
    let feed = h.app.wf.feed(50).unwrap();
    assert!(
        feed.iter().any(|f| f
            .to_string()
            .contains("Acme/widgets#41 is still open on GitHub after its ticket mcp:ticket handed off, and its card could not be added")),
        "{feed:?}"
    );
}

#[tokio::test]
async fn a_second_close_on_the_same_open_issue_replaces_its_card() {
    let h = H::new();
    h.github.set_issue("Acme/widgets", github_issue(41, "Fix the grader", &[], T0));
    h.github.add_repo("Acme/widgets");
    ticket_on(&h, "Acme/widgets#41").await;
    ticket_sends(&h, "handoff").await;
    let first = open_issue_cards(&h).remove(0).id;

    let again = "async () => wf.init({ role: 'ticket', issue: 'Acme/widgets#41', label: 'widgets#41 again' })";
    result(&h.exec_as("t-again", again).await);
    h.wf("t-again", "send", json!({"kind": "closed", "body": "stopped"})).await;

    let cards = open_issue_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_ne!(cards[0].id, first);
    assert_eq!(cards[0].open_issue.as_ref().map(|o| o.ticket.as_str()), Some("t-again"));
}

fn launch_args_with_node(issue: &str, node: &str) -> LaunchArgs {
    LaunchArgs {
        issue: issue.into(),
        parent_issue: None,
        part: None,
        project: None,
        title: None,
        model: None,
        effort: None,
        profile: None,
        node: Some(node.into()),
        note: None,
    }
}

#[tokio::test]
async fn launch_again_resend_refuses_when_the_open_issue_node_moved() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut first = github_issue(41, "Fix the grader", &[], T0);
    first["id"] = json!("I_orig_41");
    h.github.set_issue("Acme/widgets", first);
    ticket_on(&h, "Acme/widgets#41").await;
    pin_node(&h, "I_orig_41").await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0).id;

    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 is restarting")));
    let out = h.app.wf.answer(&card, "launch again").await.unwrap();
    assert_eq!(out["launch"]["pending"], true, "{out}");
    assert!(open_issue_cards(&h).is_empty());

    let mut other = github_issue(41, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_41");
    h.github.set_issue("Acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert!(h.fake.launched().is_empty(), "resend must not launch a thread for another issue");
    assert!(h.app.store.pending_all().unwrap().is_empty(), "pending launch must roll back");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write");
}

#[tokio::test]
async fn launch_and_replay_leave_a_report_verified_as_another_node_during_dispatch() {
    for (resend, known) in [(false, true), (true, true), (false, false), (true, false)] {
        let h = H::new();
        map_widgets(&h);
        result(&h.exec_as(WORKER, REPORT).await);
        let mut issue = github_issue(41, "New", &[], T0);
        issue["id"] = json!("I_new");
        h.github.set_issue("Acme/widgets", issue);
        let args = || {
            let mut args = launch_args_with_node("Acme/widgets#41", "I_new");
            if !known {
                args.node = None;
            }
            args
        };
        if resend {
            h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 restarting")));
            assert_eq!(h.app.wf.launch_ticket(args()).await.unwrap()["pending"], true);
        }
        let gate = Gate::new();
        h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
        let launch = async {
            if resend {
                h.app.wf.resume_launches().await.unwrap();
            } else {
                assert_eq!(h.app.wf.launch_ticket(args()).await.unwrap()["ok"], true);
            }
        };
        let verify = async {
            gate.arrived().await;
            let pending = h.app.store.pending_all().unwrap().remove(0);
            assert_eq!(pending.launch.new_issue_seq, Some(1));
            h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(1), false)]).await.unwrap();
            gate.release();
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), async { tokio::join!(launch, verify) }).await.unwrap();
        assert_eq!(h.app.store.new_issue_get(1).unwrap().unwrap().github.node_id.as_deref(), Some("I_Acme/widgets#41"));
        assert!(h.app.store.launched_reports().unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_post_launch_status_move_skips_when_the_slug_moved_to_another_issue() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut first = github_issue(41, "Fix the grader", &[], T0);
    first["id"] = json!("I_orig_41");
    h.github.set_issue("Acme/widgets", first);

    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let scenario = async {
        tokio::join!(h.app.wf.launch_ticket(launch_args_with_node("Acme/widgets#41", "I_orig_41")), async {
            gate.arrived().await;
            let mut other = github_issue(41, "Another repository's issue", &[], T0);
            other["id"] = json!("I_other_41");
            h.github.set_issue("Acme/widgets", other);
            gate.release();
        })
    };
    let (launched, ()) =
        tokio::time::timeout(std::time::Duration::from_secs(10), scenario).await.expect("launch timed out");
    let out = launched.unwrap();

    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["issueStatus"]["set"], false, "{out}");
    assert_eq!(out["issueStatus"]["reason"], "otherIssue", "{out}");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write on another issue");
    assert!(h.app.store.launch_after_all().unwrap().is_empty(), "otherIssue must not keep retrying");
}

#[tokio::test]
async fn a_resent_launch_status_move_skips_when_the_slug_moved_after_resend_dispatch() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut first = github_issue(41, "Fix the grader", &[], T0);
    first["id"] = json!("I_orig_41");
    h.github.set_issue("Acme/widgets", first);
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 is restarting")));

    let out = h.app.wf.launch_ticket(launch_args_with_node("Acme/widgets#41", "I_orig_41")).await.unwrap();
    assert_eq!(out["pending"], true, "{out}");

    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let scenario = async {
        tokio::join!(h.app.wf.resume_launches(), async {
            gate.arrived().await;
            let mut other = github_issue(41, "Another repository's issue", &[], T0);
            other["id"] = json!("I_other_41");
            h.github.set_issue("Acme/widgets", other);
            gate.release();
        })
    };
    let (resumed, ()) =
        tokio::time::timeout(std::time::Duration::from_secs(10), scenario).await.expect("resend timed out");
    resumed.unwrap();

    assert_eq!(h.fake.launched().len(), 1);
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write on another issue");
    assert!(h.app.store.launch_after_all().unwrap().is_empty(), "otherIssue must not stay queued");
}

#[tokio::test]
async fn a_retried_post_launch_status_move_preserves_and_checks_its_node() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut first = github_issue(41, "Fix the grader", &[], T0);
    first["id"] = json!("I_orig_41");
    h.github.set_issue("Acme/widgets", first);
    h.github.fault(Rule::on("setIssueStatus").call(1).fail(Failure::down("GitHub is down")));

    let out = h.app.wf.launch_ticket(launch_args_with_node("Acme/widgets#41", "I_orig_41")).await.unwrap();
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["issueStatus"]["reason"], "failed", "{out}");
    let queued = h.app.store.launch_after_all().unwrap();
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].1.after.status_node.as_deref(), Some("I_orig_41"));

    let mut other = github_issue(41, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_41");
    h.github.set_issue("Acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(
        h.github.operations().iter().filter(|o| *o == "setIssueStatus").count(),
        1,
        "retry must not write Status to another issue"
    );
    assert_ne!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_legacy_queued_status_move_uses_its_links_recorded_issue_node() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut other = github_issue(41, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_41");
    h.github.set_issue("Acme/widgets", other);
    ticket_on(&h, "Acme/widgets#41").await;
    pin_node(&h, "I_orig_41").await;
    let queued = LaunchAfter {
        label: "widgets#41".into(),
        project: None,
        after: AfterLaunch { status: Some("Acme/widgets#41".into()), ..Default::default() },
        attempts: 0,
    };
    h.app.store.launch_after_put(TICKET, &queued).unwrap();

    h.app.wf.resume_launches().await.unwrap();

    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write on another issue");
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_legacy_queued_status_move_keeps_its_node_across_pending_to_link_handoff() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut first = github_issue(41, "Fix the grader", &[], T0);
    first["id"] = json!("I_orig_41");
    h.github.set_issue("Acme/widgets", first);
    h.github.fault(Rule::on("setIssueStatus").call(1).fail(Failure::down("GitHub is down")));

    let out = h.app.wf.launch_ticket(launch_args_with_node("Acme/widgets#41", "I_orig_41")).await.unwrap();
    assert_eq!(out["ok"], true, "{out}");
    let thread = out["thread"].as_str().unwrap().to_string();
    let (_, before_join) = h.app.store.thread_launch_context(&thread).unwrap();
    assert_eq!(before_join.and_then(|i| i.issue_node).as_deref(), Some("I_orig_41"));

    // Overwrite launch_after with a legacy row (no statusNode) while the thread is still pending.
    let legacy = LaunchAfter {
        label: "widgets#41".into(),
        project: Some("p-widgets".into()),
        after: AfterLaunch { status: Some("Acme/widgets#41".into()), ..Default::default() },
        attempts: 0,
    };
    h.app.store.launch_after_put(&thread, &legacy).unwrap();

    // Join hands identity atomically from pending -> link; thread_launch_context must still see I_orig_41.
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let call = msg.lines().find(|l| l.starts_with("async () =>")).expect("join call").to_string();
    let joined = h.exec_as(&thread, &call).await;
    assert!(!joined.is_error, "{}", joined.text);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    let (_, after_join) = h.app.store.thread_launch_context(&thread).unwrap();
    assert_eq!(after_join.and_then(|i| i.issue_node).as_deref(), Some("I_orig_41"));

    let mut other = github_issue(41, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_41");
    h.github.set_issue("Acme/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(
        h.github.operations().iter().filter(|o| *o == "setIssueStatus").count(),
        1,
        "legacy retry after pending->link handoff must not write Status to another issue"
    );
    assert!(h.app.store.launch_after_all().unwrap().is_empty());
}

#[tokio::test]
async fn launch_again_resend_recovers_after_a_transient_github_outage() {
    let h = H::new();
    map_widgets(&h);
    h.github.set_planning_statuses("Acme/widgets", STATUSES);
    let mut first = github_issue(41, "Fix the grader", &[], T0);
    first["id"] = json!("I_orig_41");
    h.github.set_issue("Acme/widgets", first);
    ticket_on(&h, "Acme/widgets#41").await;
    pin_node(&h, "I_orig_41").await;
    ticket_sends(&h, "handoff").await;
    let card = open_issue_cards(&h).remove(0).id;

    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 is restarting")));
    let out = h.app.wf.answer(&card, "finish the docs").await.unwrap();
    assert_eq!(out["launch"]["pending"], true, "{out}");
    assert!(open_issue_cards(&h).is_empty());

    h.github.fault(Rule::on("issueNode").call(1).fail(Failure::down("GitHub is down")));
    h.app.wf.resume_launches().await.unwrap();

    assert!(h.fake.launched().is_empty(), "must not dispatch while GitHub is unreachable");
    assert_eq!(h.app.store.pending_all().unwrap().len(), 1, "pending launch stays queued for recovery");

    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(h.fake.launched().len(), 1);
    assert!(h.fake.launched()[0]["message"].as_str().unwrap().contains("finish the docs"));
    assert_eq!(h.github.issue_status("Acme/widgets", 41).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn launch_new_issue_refuses_closed_routed_dismissed_and_unverified_ended_reports() {
    const HEAD: &str = "1111111111111111111111111111111111111111";
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);

    // Confirmed closed -> refused.
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), true)]).await.unwrap();
    let r = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("closed"), "{r}");
    assert!(h.fake.launched().is_empty());

    // Dismissed -> refused.
    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    let r = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("dismissed"), "{r}");
    assert!(h.fake.launched().is_empty());
    h.app.wf.restore_new_issue("n1").await.unwrap();

    // Open with a standalone merged PR -> allowed only with current open state, refused when stale.
    const SOLO: &str = "mcp:solo-relaunch";
    h.fake.put(thread(SOLO, "idle", T0));
    result(&h.exec_as(SOLO, "async () => wf.issue({ url: 'Acme/widgets#42' })").await);
    h.github.set_pr("acme/widgets", 19, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": "acme/widgets", "pr": 19, "head": HEAD})).await;
    h.app.wf.reconcile().await.unwrap();
    // Routed to open standalone PR -> refused.
    let r = h.app.wf.launch_new_issue("n2").await.unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert!(h.fake.launched().is_empty());

    // Standalone PR merges while issue is still open (unverified -> refused; verified open -> allowed).
    let mut merged = github_pr(HEAD, "CLEAN", false);
    merged["state"] = json!("MERGED");
    h.github.set_pr("acme/widgets", 19, merged);
    h.clock.set(&at(5));
    h.app.wf.reconcile().await.unwrap();
    let r = h.app.wf.launch_new_issue("n2").await.unwrap();
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("current open state"), "{r}");
    assert!(h.fake.launched().is_empty());

    let mut gh42 = github_issue(42, "Follow-up", &[], T0);
    gh42["id"] = json!("I_Acme/widgets#42");
    h.github.set_issue("Acme/widgets", gh42);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#42", "Acme/widgets", &at(35), false)]).await.unwrap();
    // Empty body (no explicit confirmation) on ended-coverage report -> refused (S21).
    let unconfirmed = h.app.wf.launch_new_issue("n2").await.unwrap();
    assert_eq!(unconfirmed["ok"], false, "{unconfirmed}");
    assert!(unconfirmed["error"].as_str().unwrap().contains("explicit confirmation"), "{unconfirmed}");
    assert!(h.fake.launched().is_empty());

    // Explicit target + node confirmation on verified-open ended-coverage report -> allowed.
    let r = h
        .app
        .wf
        .launch_new_issue_with(
            "n2",
            inspan::issues::LaunchNewIssueConfirm {
                target: Some("Acme/widgets#42".into()),
                node_id: Some("I_Acme/widgets#42".into()),
                relaunch: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test]
async fn standalone_pr_evidence_stays_on_report_after_merge_and_after_issue_close() {
    const SOLO: &str = "mcp:solo-cover";
    const HEAD: &str = "1111111111111111111111111111111111111111";
    let h = H::new();
    h.fake.put(thread(SOLO, "idle", T0));
    result(&h.exec_as(SOLO, "async () => wf.issue({ url: 'Acme/widgets#44' })").await);
    h.github.set_pr("acme/widgets", 9, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": "acme/widgets", "pr": 9, "head": HEAD})).await;
    h.app.wf.reconcile().await.unwrap();

    // Open standalone PR + issue confirmed closed -> PR URL stays in coveredBy.
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#44", "Acme/widgets", &at(20), true)]).await.unwrap();
    let closed_entry = entry(&h, "Acme/widgets", 44);
    assert_eq!(closed_entry["disposition"], "closed", "{closed_entry}");
    assert_eq!(closed_entry["coveredBy"][0]["kind"], "pr", "{closed_entry}");
    assert_eq!(closed_entry["coveredBy"][0]["pr"]["url"], "https://github.com/acme/widgets/pull/9", "{closed_entry}");

    // Standalone PR merges while issue reopens -> merged PR URL stays in coveredBy for Review status.
    let mut merged = github_pr(HEAD, "CLEAN", false);
    merged["state"] = json!("MERGED");
    h.github.set_pr("acme/widgets", 9, merged);
    h.clock.set(&at(25));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.apply_report_reads(&[read_of("node:I_Acme/widgets#44", "Acme/widgets", &at(30), false)]).await.unwrap();
    let open_entry = entry(&h, "Acme/widgets", 44);
    assert_eq!(open_entry["disposition"], "triage", "{open_entry}");
    assert_eq!(open_entry["coveredBy"][0]["kind"], "merged", "{open_entry}");
    assert_eq!(open_entry["coveredBy"][0]["pr"]["url"], "https://github.com/acme/widgets/pull/9", "{open_entry}");

    // Standalone PR closed without merging still retains its URL in coveredBy even after issue closes.
    const SOLO2: &str = "mcp:solo-closed-pr";
    h.fake.put(thread(SOLO2, "idle", T0));
    result(&h.exec_as(SOLO2, "async () => wf.issue({ url: 'Acme/widgets#45' })").await);
    h.github.set_pr("acme/widgets", 10, github_pr(HEAD, "CLEAN", false));
    h.wf(SOLO2, "pr", json!({"event": "opened", "repo": "acme/widgets", "pr": 10, "head": HEAD})).await;
    h.clock.set(&at(35));
    h.app.wf.reconcile().await.unwrap();
    let mut closed_pr = github_pr(HEAD, "CLEAN", false);
    closed_pr["state"] = json!("CLOSED");
    h.github.set_pr("acme/widgets", 10, closed_pr);
    h.clock.set(&at(40));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#45", "Acme/widgets", &at(45), true)]).await.unwrap();
    let closed_unmerged = entry(&h, "Acme/widgets", 45);
    assert_eq!(closed_unmerged["disposition"], "closed", "{closed_unmerged}");
    assert_eq!(closed_unmerged["coveredBy"][0]["kind"], "pr", "{closed_unmerged}");
    assert_eq!(closed_unmerged["coveredBy"][0]["pr"]["state"], "closed", "{closed_unmerged}");
    assert_eq!(
        closed_unmerged["coveredBy"][0]["pr"]["url"], "https://github.com/acme/widgets/pull/10",
        "{closed_unmerged}"
    );
}

#[tokio::test]
async fn confirmed_relaunch_rejects_target_or_node_mismatch_and_live_github_closure() {
    use inspan::issues::LaunchNewIssueConfirm;

    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    // Target mismatch (S11) -> refused before touching GitHub or T3.
    let bad_target = h
        .app
        .wf
        .launch_new_issue_with(
            "n1",
            LaunchNewIssueConfirm {
                target: Some("Acme/other#41".into()),
                node_id: Some("I_Acme/widgets#41".into()),
                relaunch: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(bad_target["ok"], false, "{bad_target}");
    assert!(bad_target["error"].as_str().unwrap().contains("no longer matches"), "{bad_target}");
    assert!(h.fake.launched().is_empty());

    // Node mismatch (S11) -> refused before touching GitHub or T3.
    let bad_node = h
        .app
        .wf
        .launch_new_issue_with(
            "n1",
            LaunchNewIssueConfirm {
                target: Some("Acme/widgets#41".into()),
                node_id: Some("I_other".into()),
                relaunch: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(bad_node["ok"], false, "{bad_node}");
    assert!(bad_node["error"].as_str().unwrap().contains("identity changed"), "{bad_node}");
    assert!(h.fake.launched().is_empty());

    // Live GitHub preflight redirects to another repo/number with the same node ID (S20) -> refused.
    let mut gh_redirected = github_issue(41, "Redirected issue", &[], T0);
    gh_redirected["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_redirected);
    h.github.update_issue("Acme/widgets", 41, json!({"nameWithOwner": "Acme/renamed"}));
    let redirected = h
        .app
        .wf
        .launch_new_issue_with(
            "n1",
            LaunchNewIssueConfirm {
                target: Some("Acme/widgets#41".into()),
                node_id: Some("I_Acme/widgets#41".into()),
                relaunch: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(redirected["ok"], false, "{redirected}");
    assert!(redirected["error"].as_str().unwrap().contains("redirected on GitHub"), "{redirected}");
    assert!(h.fake.launched().is_empty());

    // Live GitHub preflight confirms issue closed between poll and submit (S12) -> refused.
    let mut gh_closed = github_issue(41, "Closed right before submit", &[], T0);
    gh_closed["id"] = json!("I_Acme/widgets#41");
    gh_closed["state"] = json!("CLOSED");
    h.github.set_issue("Acme/widgets", gh_closed);
    let closed_live = h
        .app
        .wf
        .launch_new_issue_with(
            "n1",
            LaunchNewIssueConfirm {
                target: Some("Acme/widgets#41".into()),
                node_id: Some("I_Acme/widgets#41".into()),
                relaunch: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(closed_live["ok"], false, "{closed_live}");
    assert!(closed_live["error"].as_str().unwrap().contains("confirmed closed on GitHub"), "{closed_live}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn confirmed_relaunch_resend_refuses_after_github_closes_the_issue() {
    use inspan::issues::LaunchNewIssueConfirm;

    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    let mut gh_open = github_issue(41, "Still open at submit", &[], T0);
    gh_open["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open);

    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 restarting")));
    let first = h
        .app
        .wf
        .launch_new_issue_with(
            "n1",
            LaunchNewIssueConfirm {
                target: Some("Acme/widgets#41".into()),
                node_id: Some("I_Acme/widgets#41".into()),
                relaunch: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(first["pending"], true, "{first}");
    assert!(h.fake.launched().is_empty());

    // Issue closes on GitHub before resend runs (S19) -> resend must refuse instead of starting a thread.
    let mut gh_closed = github_issue(41, "Closed before resend", &[], T0);
    gh_closed["id"] = json!("I_Acme/widgets#41");
    gh_closed["state"] = json!("CLOSED");
    h.github.set_issue("Acme/widgets", gh_closed);
    h.app.wf.resume_launches().await.unwrap();

    assert!(h.fake.launched().is_empty(), "resend must not launch a thread after GitHub confirms closed");
    assert!(h.app.store.pending_all().unwrap().is_empty(), "refused resend rolls back pending reservation");
}

#[tokio::test]
async fn launching_a_transferred_report_archives_the_exact_source_row_and_keeps_unrelated_destination_rows() {
    use inspan::report_state::{IssueFacts, ReadOutcome, ReportRead};

    let h = H::new();
    map_widgets(&h);
    // Report n1 filed under old repo Acme/old#41, later transferred on GitHub to Acme/widgets#99.
    result(&h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/old#41', title: 'Moved issue' })").await);
    // Report n2 is a separate report stored at destination key acme/widgets#99.
    result(
        &h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#99', title: 'Other row at destination' })").await,
    );

    let first_read = ReportRead {
        key: "acme/old#41".into(),
        asked: "Acme/old".into(),
        number: 41,
        at: at(20),
        outcome: ReadOutcome::Found(IssueFacts {
            node_id: "I_moved_41".into(),
            repo_id: "R_Acme/old".into(),
            repo: "Acme/old".into(),
            number: 41,
            closed: false,
            closed_at: None,
            created_at: "2026-11-17T11:55:00Z".into(),
        }),
    };
    let moved_read = ReportRead {
        key: "node:I_moved_41".into(),
        asked: "Acme/old".into(),
        number: 41,
        at: at(30),
        outcome: ReadOutcome::Found(IssueFacts {
            node_id: "I_moved_41".into(),
            repo_id: "R_Acme/widgets".into(),
            repo: "Acme/widgets".into(),
            number: 99,
            closed: false,
            closed_at: None,
            created_at: "2026-11-17T11:55:00Z".into(),
        }),
    };
    h.app.wf.apply_report_reads(&[first_read, moved_read]).await.unwrap();

    let mut gh99 = github_issue(99, "Moved issue", &[], T0);
    gh99["id"] = json!("I_moved_41");
    h.github.set_issue("Acme/widgets", gh99);

    let out = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["label"], "widgets#99", "{out}");

    // n1 (stored under acme/old#41) was archived by exact seq; n2 (stored under acme/widgets#99) was untouched.
    let remaining: Vec<i64> = h.app.store.new_issues().unwrap().into_iter().map(|(seq, _)| seq).collect();
    assert_eq!(remaining, vec![2], "exact source row n1 must archive and leave n2 intact");

    // Retrying a stuck launch for the transferred report must keep new_issue_seq=1 and leave n2 intact (S18).
    let stuck = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == "widgets#99").unwrap();
    assert_eq!(stuck.launch.new_issue_seq, Some(1));
    let launch_id = stuck.launch_id.clone().unwrap();
    let mut stuck_thread = thread(stuck.thread.as_deref().unwrap(), "error", T0);
    stuck_thread["status"] = json!("error");
    h.fake.put(stuck_thread);
    let retried = h.app.wf.retry_launch("widgets#99", &launch_id).await.unwrap();
    assert_eq!(retried["ok"], true, "{retried}");
    let after_retry: Vec<i64> = h.app.store.new_issues().unwrap().into_iter().map(|(seq, _)| seq).collect();
    assert_eq!(after_retry, vec![2], "retry must not archive unrelated destination row n2");

    // Dropping the unjoined launch returns n1 by node_id under its original seq without clobbering n2.
    let back = h.app.store.new_issue_return_launched("acme/widgets#99", Some("I_moved_41")).unwrap();
    assert_eq!(back.map(|(seq, _)| seq), Some(1), "dropped transferred launch must restore original report n1");
    let after_return: Vec<i64> = h.app.store.new_issues().unwrap().into_iter().map(|(seq, _)| seq).collect();
    assert_eq!(after_return, vec![1, 2]);
}

#[tokio::test]
async fn report_retry_preserves_saved_node_and_refuses_open_replacement_issue() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    let mut gh_open = github_issue(41, "Original issue", &[], T0);
    gh_open["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open);

    let out = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(out["ok"], true, "{out}");
    let stuck = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == "widgets#41").unwrap();
    let launch_id = stuck.launch_id.clone().unwrap();
    h.fake.put(thread(stuck.thread.as_deref().unwrap(), "error", T0));

    // Another open issue occupies the same owner/repo#number before Retry starts (S26).
    let mut replacement = github_issue(41, "Replacement open issue", &[], T0);
    replacement["id"] = json!("I_replacement_41");
    h.github.set_issue("Acme/widgets", replacement);

    let err = h.app.wf.retry_launch("widgets#41", &launch_id).await.unwrap_err();
    assert!(err.to_string().contains("now points at another issue"), "{err}");
    assert_eq!(h.fake.launched().len(), 1, "retry must not launch a replacement issue at the old address");
    assert!(
        h.app.store.pending_all().unwrap().iter().any(|p| p.launch_id.as_deref() == Some(launch_id.as_str())),
        "stuck launch must stay in place when node verification fails"
    );
}

#[tokio::test]
async fn refused_resend_and_preparing_recovery_after_retry_restore_the_source_report() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    let mut gh_open = github_issue(41, "Original issue", &[], T0);
    gh_open["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open);

    // Initial launch succeeds and archives n1; thread then gets stuck unjoined.
    let out = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(out["ok"], true, "{out}");
    assert!(h.app.store.new_issues().unwrap().is_empty());
    let stuck = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == "widgets#41").unwrap();
    let launch_id = stuck.launch_id.clone().unwrap();
    h.fake.put(thread(stuck.thread.as_deref().unwrap(), "error", T0));

    // Retry swaps the stuck launch, T3 fails to confirm dispatch, then GitHub closes the issue before resend (S27).
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 restarting")));
    let retried = h.app.wf.retry_launch("widgets#41", &launch_id).await.unwrap();
    assert_eq!(retried["launch"]["pending"], true, "{retried}");
    assert!(h.app.store.new_issues().unwrap().is_empty());

    let mut gh_closed = github_issue(41, "Closed before resend", &[], T0);
    gh_closed["id"] = json!("I_Acme/widgets#41");
    gh_closed["state"] = json!("CLOSED");
    h.github.set_issue("Acme/widgets", gh_closed);
    h.app.wf.resume_launches().await.unwrap();

    assert!(h.app.store.pending_all().unwrap().is_empty());
    let restored: Vec<i64> = h.app.store.new_issues().unwrap().into_iter().map(|(seq, _)| seq).collect();
    assert_eq!(restored, vec![1], "refused resend after retry must restore source report n1");

    // Restart while a retry replacement is still in Preparing must also restore the archived report (S27).
    let mut gh_open2 = github_issue(41, "Reopened", &[], T0);
    gh_open2["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open2);
    h.fake.clear_faults();
    let out2 = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(out2["ok"], true, "{out2}");
    let mut pending = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == "widgets#41").unwrap();
    assert_eq!(pending.launch.new_issue_seq, Some(1));
    pending.thread = None;
    pending.link = None;
    pending.launch.stage = Some(inspan::store::LaunchStage::Preparing);
    h.app.store.pending_put(&pending).unwrap();
    assert!(h.app.store.new_issues().unwrap().is_empty());
    h.app.wf.resume_launches().await.unwrap();
    assert!(h.app.store.pending_all().unwrap().is_empty());
    let restored2: Vec<i64> = h.app.store.new_issues().unwrap().into_iter().map(|(seq, _)| seq).collect();
    assert_eq!(restored2, vec![1], "stale Preparing retirement must restore source report n1");
}

#[tokio::test]
async fn launch_stops_when_issue_closes_during_epic_lookup_before_dispatch() {
    use inspan::issues::LaunchNewIssueConfirm;

    let h = crate::flow::capped(8, 2, "ask");
    // Start an epic run with a node id so epic_run_verified queries GitHub issueNode before dispatch (S28).
    crate::flow::issue(&h, "acme/widgets", 10, &[], 1);
    crate::flow::issue(&h, "acme/widgets", 11, &[], 2);
    h.github.set_parent("acme/widgets", 11, ("acme/widgets", 10));
    result(&h.exec("async () => wf.flow.start({ epic: 'acme/widgets#10', slots: 1 })").await);
    let initial_launched = h.fake.launched().len();

    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "acme/widgets", &at(30), false)]).await.unwrap();

    let mut gh_open = github_issue(41, "Open during epic lookup", &[], T0);
    gh_open["id"] = json!("I_acme/widgets#41");
    h.github.set_issue("acme/widgets", gh_open);

    // Gate epic_run_verified's issueNode read on #41; close the issue while that lookup is blocked.
    let gate = Gate::new();
    h.github.fault(Rule::on("issueNode").target("acme/widgets#41").call(1).gate_after_effect(&gate));
    let (res, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(
            h.app.wf.launch_new_issue_with(
                "n1",
                LaunchNewIssueConfirm {
                    target: Some("acme/widgets#41".into()),
                    node_id: Some("I_acme/widgets#41".into()),
                    relaunch: true,
                },
            ),
            async {
                gate.arrived().await;
                let mut gh_closed = github_issue(41, "Closed during epic lookup", &[], T0);
                gh_closed["id"] = json!("I_acme/widgets#41");
                gh_closed["state"] = json!("CLOSED");
                h.github.set_issue("acme/widgets", gh_closed);
                gate.release();
            }
        )
    })
    .await
    .expect("close during epic lookup timed out");
    let out = res.unwrap();
    assert_eq!(out["ok"], false, "{out}");
    assert!(out["error"].as_str().unwrap().contains("confirmed closed on GitHub"), "{out}");
    assert_eq!(
        h.fake.launched().len(),
        initial_launched,
        "must not dispatch to T3 when issue closes during epic_run_verified"
    );
    assert!(
        h.app.store.pending_all().unwrap().iter().all(|p| p.identity.issue.as_deref() != Some("acme/widgets#41")),
        "no reservation should be created for a closed issue"
    );
}

#[tokio::test]
async fn resend_recovers_already_created_thread_even_when_github_is_down() {
    use inspan::issues::LaunchNewIssueConfirm;

    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    let mut gh_open = github_issue(41, "Open at submit", &[], T0);
    gh_open["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open);

    // T3 creates the thread but the reply is lost, leaving the launch pending for resend.
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let first = h
        .app
        .wf
        .launch_new_issue_with(
            "n1",
            LaunchNewIssueConfirm {
                target: Some("Acme/widgets#41".into()),
                node_id: Some("I_Acme/widgets#41".into()),
                relaunch: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(first["pending"], true, "{first}");
    assert_eq!(h.fake.launched().len(), 1);

    // GitHub fails before resend runs (S29) -> resend must still recover and bind the already-created thread.
    h.github.fault(Rule::on("issueNode").fail(Failure::down("GitHub is down")));
    h.app.wf.resume_launches().await.unwrap();

    assert_eq!(h.fake.launched().len(), 1, "must bind existing thread without launching a duplicate");
    let bound = h.app.store.pending_all().unwrap().into_iter().find(|p| p.label == "widgets#41").unwrap();
    assert!(bound.thread.is_some(), "already-created thread must be bound even while GitHub is down: {bound:?}");
}

#[tokio::test]
async fn ordinary_launch_rejects_unchecked_report_with_node_id_when_github_confirms_closed() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);

    // Simulate wf.fileIssues saving a node_id before the first state refresh (S33).
    let mut row = h.app.store.new_issue_get(1).unwrap().unwrap();
    assert_eq!(row.github.state, ReportState::Unknown);
    row.github.node_id = Some("I_Acme/widgets#41".into());
    h.app.store.new_issue_update(1, &row).unwrap();

    let mut gh_closed = github_issue(41, "Closed before first refresh", &[], T0);
    gh_closed["id"] = json!("I_Acme/widgets#41");
    gh_closed["state"] = json!("CLOSED");
    h.github.set_issue("Acme/widgets", gh_closed);

    let out = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(out["ok"], false, "{out}");
    assert!(out["error"].as_str().unwrap().contains("confirmed closed on GitHub"), "{out}");
    assert!(h.fake.launched().is_empty(), "ordinary launch must not dispatch confirmed closed work");
}

#[tokio::test]
async fn launch_stops_when_report_is_dismissed_during_preflight() {
    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    let mut gh_open = github_issue(41, "Open before dismiss", &[], T0);
    gh_open["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open);

    // Gate find_project's t3_project_list; dismiss the report while preflight is blocked (S32).
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_project_list").call(1).gate_after_effect(&gate));
    let (res, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(h.app.wf.launch_new_issue("n1"), async {
            gate.arrived().await;
            h.app.wf.dismiss_new_issue("n1").await.unwrap();
            gate.release();
        })
    })
    .await
    .expect("dismiss during preflight timed out");
    let out = res.unwrap();
    assert_eq!(out["ok"], false, "{out}");
    assert!(out["error"].as_str().unwrap().contains("report is dismissed"), "{out}");
    assert!(h.fake.launched().is_empty(), "dismissed report must not launch");
    let stored = h.app.store.new_issue_get(1).unwrap().unwrap();
    assert!(stored.dismissed_at.is_some(), "dismissed report must remain dismissed and unarchived");
}

#[tokio::test]
async fn launch_stops_when_issue_closes_while_waiting_on_board_lock() {
    use inspan::issues::LaunchNewIssueConfirm;

    let h = H::new();
    map_widgets(&h);
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    let mut gh_open = github_issue(41, "Open before lock wait", &[], T0);
    gh_open["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open);

    // Put an archived board ticket on the board so tick() holds wf.lock across its second t3_thread_read (S28).
    let mut archived = thread("t-archived", "idle", T0);
    archived["archived"] = json!(true);
    h.fake.put(archived);
    h.wf("t-archived", "join", json!({"parent": BOARD, "label": "widgets#99", "role": "ticket"})).await;

    let tick_gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").call(2).gate_after_effect(&tick_gate));
    let (tick_res, launch_res) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(h.app.wf.tick(), async {
            tick_gate.arrived().await;
            let launch_fut = h.app.wf.launch_new_issue_with(
                "n1",
                LaunchNewIssueConfirm {
                    target: Some("Acme/widgets#41".into()),
                    node_id: Some("I_Acme/widgets#41".into()),
                    relaunch: true,
                },
            );
            tokio::pin!(launch_fut);
            // Poll launch until it blocks waiting on wf.lock (held by tick()), then close #41 on GitHub.
            let mut gh_closed = github_issue(41, "Closed during board lock wait", &[], T0);
            gh_closed["id"] = json!("I_Acme/widgets#41");
            gh_closed["state"] = json!("CLOSED");
            let mut closed_now = false;
            loop {
                tokio::select! {
                    res = &mut launch_fut => break res,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(20)), if !closed_now => {
                        h.github.set_issue("Acme/widgets", gh_closed.clone());
                        closed_now = true;
                        tick_gate.release();
                    }
                }
            }
        })
    })
    .await
    .expect("close during board lock wait timed out");
    tick_res.unwrap();
    let out = launch_res.unwrap();
    assert_eq!(out["ok"], false, "{out}");
    assert!(out["error"].as_str().unwrap().contains("confirmed closed on GitHub"), "{out}");
    assert!(h.fake.launched().is_empty(), "must not dispatch to T3 when issue closes during board lock wait");
}

#[tokio::test]
async fn retiring_a_launch_restores_its_report_when_another_ticket_holds_the_same_slug_for_another_node() {
    let h = H::new();
    map_widgets(&h);

    // A report at Acme/widgets#41 is verified with node ID I_Acme/widgets#41.
    result(&h.exec_as(WORKER, REPORT).await);
    h.app.wf.apply_report_reads(&[read_of("acme/widgets#41", "Acme/widgets", &at(30), false)]).await.unwrap();

    // Another open ticket on the board holds the same slug for an older node ID (I_old_41).
    h.fake.put(thread("t-old", "running", T0));
    h.wf(
        "t-old",
        "join",
        json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "Acme/widgets#41"}),
    )
    .await;
    let mut old_link = h.app.store.link_get("t-old").unwrap().unwrap();
    old_link.identity.issue_node = Some("I_old_41".into());
    h.app.store.link_save(&old_link).unwrap();

    let mut gh_open = github_issue(41, "New issue at reused slug", &[], T0);
    gh_open["id"] = json!("I_Acme/widgets#41");
    h.github.set_issue("Acme/widgets", gh_open);

    let out = h.app.wf.launch_new_issue("n1").await.unwrap();
    assert_eq!(out["ok"], true, "{out}");
    assert!(h.app.store.new_issues().unwrap().is_empty(), "n1 should be archived on launch");

    // Simulate a restart while the replacement launch is still in Preparing; retiring it must restore n1.
    let mut pending = h
        .app
        .store
        .pending_all()
        .unwrap()
        .into_iter()
        .find(|p| p.identity.issue_node.as_deref() == Some("I_Acme/widgets#41"))
        .unwrap();
    pending.thread = None;
    pending.link = None;
    pending.launch.stage = Some(inspan::store::LaunchStage::Preparing);
    h.app.store.pending_put(&pending).unwrap();

    h.app.wf.resume_launches().await.unwrap();
    let restored: Vec<i64> = h.app.store.new_issues().unwrap().into_iter().map(|(seq, _)| seq).collect();
    assert_eq!(restored, vec![1], "n1 must be restored because t-old holds a different node ID");
}
