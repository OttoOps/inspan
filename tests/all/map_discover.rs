use std::collections::HashMap;

use crate::common::*;
use crate::map_run::{
    BASE, EIGHT, MAP, SITE, answer_found, blockers_of, child_text, eight, issue, keys, launched, mapped, preview, runs,
    start,
};
use inspan::app::ToolOutput;
use inspan::board::BOARD;
use inspan::fake::{Gate, Rule};
use inspan::store::JiraRequest;
use serde_json::{Value, json};

const THREAD: &str = "mcp:map";
type Issues = HashMap<&'static str, Value>;

fn connector_only() -> H {
    mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), false)
}

fn map_url() -> String {
    format!("{BASE}/browse/{MAP}")
}

fn map_issue(children: &[&str]) -> Value {
    let list: Vec<String> = children.iter().map(|k| format!("* {k}")).collect();
    issue(MAP, &format!("h2. Children\n{}\n", list.join("\n")), "To Do", "new")
}

fn child_issue(key: &str, blockers: &[&str]) -> Value {
    issue(key, &child_text(blockers), "To Do", "new")
}

async fn ticket(h: &H, thread: &str, status: &str, input: Value) {
    h.fake.put(inspan::fake::thread(thread, status, T0));
    h.wf(thread, "join", input).await;
}

async fn map_ticket(h: &H, status: &str) {
    ticket(h, THREAD, status, json!({ "parent": BOARD, "label": MAP, "role": "ticket", "issue": map_url() })).await;
}

async fn discover_as(h: &H, thread: &str, input: Value) -> ToolOutput {
    h.exec_as(thread, &format!("async () => wf.flow.discover({input})")).await
}

async fn discover(h: &H) -> Value {
    result(&discover_as(h, THREAD, json!({ "epic": map_url() })).await)
}

async fn retry(h: &H) -> Value {
    result(&discover_as(h, THREAD, json!({ "epic": map_url(), "retry": true })).await)
}

fn parts(d: &Value, list: &str) -> Vec<(String, String)> {
    let text = |v: &Value| v.as_str().unwrap().to_string();
    d[list].as_array().unwrap().iter().map(|e| (text(&e["part"]), text(&e["key"]))).collect()
}

fn part(part: &str, key: &str) -> (String, String) {
    (part.into(), key.into())
}

fn candidates(keys: &[&str]) -> Vec<(String, String)> {
    keys.iter().map(|k| part("candidate", k)).collect()
}

fn open(h: &H) -> Vec<JiraRequest> {
    h.app.store.jira_requests().unwrap()
}

fn asks(h: &H) -> Vec<String> {
    let to_map = h.sent().into_iter().filter(|s| s["threadId"] == THREAD);
    to_map
        .filter_map(|s| s["message"].as_str().map(String::from))
        .flat_map(|m| {
            m.split("Jira ")
                .filter(|t| t.starts_with("read request j") || t.starts_with("search request j"))
                .map(|t| t.split([' ', ':']).nth(2).unwrap().to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

async fn answer_key(h: &H, search: bool, key: &str, extra: Value) {
    let prefix = if search { "js-" } else { "jr-" };
    let r = open(h).into_iter().find(|r| r.key == key && r.id.starts_with(prefix)).expect("an open request");
    let mut args = json!({ "request": r.id, "ref": r.url, "site": r.site });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let out = h.wf(&r.thread, "jira.answer", args).await;
    assert_eq!(out["status"], "accepted", "{out}");
}

async fn discovered(h: &H, issues: &Issues, found: &[&str]) -> Value {
    for _ in 0..5 {
        let d = discover(h).await;
        if d["status"] != "waiting" {
            return d;
        }
        answer_found(h, issues, None, found, true).await;
    }
    panic!("discovery never settled: {:#}", discover(h).await);
}

fn eight_issues() -> Issues {
    let mut issues: Issues = EIGHT.iter().map(|k| (*k, child_issue(k, &blockers_of(k)))).collect();
    issues.insert(MAP, map_issue(&EIGHT));
    issues
}

fn assert_started_nothing(h: &H) {
    assert!(h.fake.launched().is_empty(), "{:?}", h.fake.launched());
    assert!(runs(h).is_empty());
    assert!(h.app.wf.cards().unwrap().is_empty());
}

#[tokio::test]
async fn a_connector_only_map_discovers_to_the_preview_a_cli_read_gives_and_starts_up_to_its_slots() {
    let cli = mapped(8, 2, json!({ "project": "p-widgets", "site": SITE }), true);
    let [a, b, .., last] = eight(&cli);
    let late = "PROJ-10";
    cli.jira.put(SITE, child_issue(late, &[]));
    cli.jira.put_backlinks(SITE, MAP, vec![child_issue(late, &[])]);
    map_ticket(&cli, "running").await;
    let by_cli = preview(&cli, &map_url()).await;
    assert_eq!(by_cli["children"], 9, "{by_cli:#}");
    let read = discover(&cli).await;
    assert_eq!((&read["status"], &read["asked"]), (&json!("complete"), &json!([])), "a CLI site asks no one: {read:#}");

    let h = connector_only();
    map_ticket(&h, "running").await;
    let mut issues = eight_issues();
    issues.insert(late, child_issue(late, &[]));

    let first = discover(&h).await;
    assert_eq!((&first["status"], &first["membershipConfirmed"]), (&json!("waiting"), &json!(false)), "{first:#}");
    assert_eq!(first["target"], json!({ "kind": "jiraMap", "site": SITE, "key": MAP, "url": map_url() }));
    assert_eq!(parts(&first, "asked"), [part("map", MAP)], "{first:#}");
    assert!(first["asked"][0]["handle"].as_str().unwrap().starts_with('m'), "{first:#}");
    assert!(first["next"].as_str().unwrap().contains("wf.jira.answer"), "{first:#}");
    assert_eq!(discover(&h).await["asked"], first["asked"], "an open request is not asked twice");
    answer_found(&h, &issues, None, &[], true).await;

    let second = discover(&h).await;
    assert_eq!(parts(&second, "read"), [part("map", MAP)], "{second:#}");
    let mut layer = vec![part("backlinks", MAP)];
    layer.extend(candidates(&EIGHT));
    assert_eq!(parts(&second, "asked"), layer, "{second:#}");
    answer_found(&h, &issues, None, &[late], true).await;

    let third = discover(&h).await;
    assert_eq!(parts(&third, "asked"), candidates(&[late]), "only the search finds {late}: {third:#}");
    assert_eq!(answer_found(&h, &issues, None, &[], true).await, 1);

    let done = discover(&h).await;
    assert_eq!((&done["status"], &done["membershipConfirmed"]), (&json!("complete"), &json!(true)), "{done:#}");
    assert_eq!((&done["asked"], &done["failed"]), (&json!([]), &json!([])));
    assert_eq!(done["read"].as_array().unwrap().len(), 11, "the map, its search and 9 candidates: {done:#}");
    assert!(done["next"].as_str().unwrap().contains("wf.flow.preview"), "{done:#}");
    assert_started_nothing(&h);
    assert!(h.jira.calls().is_empty());

    let p = preview(&h, &map_url()).await;
    assert_eq!(p, by_cli, "the connector's answers give the CLI's preview");
    assert!(keys(&p["wait"]).contains(&last), "{p:#}");
    result(&start(&h, &map_url(), &p["membership"]).await);
    assert_eq!(launched(&h), [a, b], "two independent children fill the two slots and {late} waits");

    assert_eq!(discover(&h).await["status"], "complete");
    let again = result(&start(&h, &map_url(), &p["membership"]).await);
    assert_eq!(again["reused"], true, "{again:#}");
    assert_eq!((launched(&h).len(), runs(&h).len()), (2, 1), "discovery and a second start launch nothing twice");
}

#[tokio::test]
async fn only_the_maps_own_open_board_ticket_can_discover_it() {
    let h = connector_only();
    map_ticket(&h, "running").await;
    let worker = json!({ "parent": THREAD, "label": "PROJ-1 PR 1/1", "role": "worker", "issue": map_url() });
    ticket(&h, WORKER, "running", worker).await;
    let other = json!({ "parent": BOARD, "label": "PROJ-9", "role": "ticket", "issue": "PROJ-9" });
    ticket(&h, "mcp:other", "running", other).await;
    let same_key = "https://jira.other.example/jira/browse/PROJ-1";
    let elsewhere = json!({ "parent": BOARD, "label": "other PROJ-1", "role": "ticket", "issue": same_key });
    ticket(&h, "mcp:elsewhere", "running", elsewhere).await;
    let only = "only the open board ticket whose issue is";

    for thread in [WORKER, "mcp:other", "mcp:elsewhere", "mcp:nobody"] {
        let out = discover_as(&h, thread, json!({ "epic": map_url() })).await;
        assert!(err_text(&out).contains(only), "{thread}: {}", out.text);
    }
    for epic in [same_key, "https://jira.acme.example/browse/PROJ-1", "PROJ-2"] {
        let out = discover_as(&h, THREAD, json!({ "epic": epic })).await;
        assert!(err_text(&out).contains(only), "{epic}: {}", out.text);
    }
    let unmapped = discover_as(&h, THREAD, json!({ "epic": "OTHER-1" })).await;
    assert!(err_text(&unmapped).contains("no trackers.jira entry maps OTHER"), "{}", unmapped.text);
    let github = discover_as(&h, THREAD, json!({ "epic": "acme/widgets#1" })).await;
    assert!(err_text(&github).contains("not a Jira key or browse URL"), "{}", github.text);
    assert!(open(&h).is_empty(), "a refused discovery asks no one");

    assert_eq!(parts(&discover(&h).await, "asked"), [part("map", MAP)]);
    h.wf(THREAD, "send", json!({ "kind": "handoff", "body": "stopped" })).await;
    let closed = discover_as(&h, THREAD, json!({ "epic": map_url() })).await;
    assert!(err_text(&closed).contains(only), "{}", closed.text);
    assert_started_nothing(&h);
}

#[tokio::test]
async fn a_refused_failed_or_partial_answer_blocks_the_start_until_a_retry_reads_it() {
    let h = connector_only();
    map_ticket(&h, "running").await;
    let [a, b] = ["PROJ-2", "PROJ-3"];
    let issues = Issues::from([(MAP, map_issue(&[a, b])), (a, child_issue(a, &[])), (b, child_issue(b, &[a]))]);
    discover(&h).await;
    answer_key(&h, false, MAP, json!({ "httpStatus": 403 })).await;

    let denied = discover(&h).await;
    assert_eq!((&denied["status"], &denied["asked"]), (&json!("incomplete"), &json!([])), "{denied:#}");
    let failed = &denied["failed"][0];
    assert_eq!((&failed["part"], &failed["reason"]), (&json!("map"), &json!("denied")), "{denied:#}");
    assert!(failed["why"].as_str().unwrap().contains("HTTP 403"), "{denied:#}");
    let next = denied["next"].as_str().unwrap();
    assert!(next.contains("retry: true") && next.contains("wf.flow.start refuses"), "{next}");
    assert!(open(&h).is_empty(), "a stored refusal is reported, not asked again");
    let epic = map_url();
    let unread = h.exec_as(THREAD, &format!("async () => wf.flow.preview({{ epic: {epic:?} }})")).await;
    assert!(err_text(&unread).contains("HTTP 403"), "{}", unread.text);

    let asked = retry(&h).await;
    assert_eq!((&asked["status"], parts(&asked, "asked")), (&json!("waiting"), vec![part("map", MAP)]), "{asked:#}");
    assert_eq!(retry(&h).await["asked"], asked["asked"], "a retry never doubles an open request");
    answer_key(&h, false, MAP, json!({ "issue": issues[MAP] })).await;

    assert_eq!(discover(&h).await["asked"].as_array().unwrap().len(), 3);
    answer_key(&h, true, MAP, json!({ "issues": [], "isLast": false })).await;
    answer_key(&h, false, a, json!({ "issue": issues[a] })).await;
    answer_key(&h, false, b, json!({ "error": "failed" })).await;
    let partial = discover(&h).await;
    assert_eq!((&partial["status"], &partial["membershipConfirmed"]), (&json!("incomplete"), &json!(false)));
    assert_eq!(parts(&partial, "failed"), [part("backlinks", MAP), part("candidate", b)], "{partial:#}");
    assert_eq!(parts(&partial, "read"), [part("map", MAP), part("candidate", a)], "{partial:#}");
    let p = preview(&h, &map_url()).await;
    assert_eq!(p["membershipConfirmed"], false, "{p:#}");
    let early = start(&h, &map_url(), &p["membership"]).await;
    assert!(err_text(&early).contains("was not read in full"), "{}", early.text);

    let asked = retry(&h).await;
    assert_eq!(parts(&asked, "asked"), [part("backlinks", MAP), part("candidate", b)], "{asked:#}");
    assert_eq!(asked["failed"], json!([]), "what is asked again no longer counts as failed: {asked:#}");
    answer_key(&h, true, MAP, json!({ "issues": [], "isLast": true })).await;
    let half = discover(&h).await;
    assert_eq!((&half["status"], parts(&half, "asked")), (&json!("waiting"), candidates(&[b])), "{half:#}");
    answer_key(&h, false, b, json!({ "issue": issues[b], "truncated": ["description"] })).await;
    let cut = discover(&h).await;
    assert_eq!((&cut["status"], parts(&cut, "failed")), (&json!("incomplete"), candidates(&[b])), "{cut:#}");
    assert_eq!(cut["membershipConfirmed"], true, "{b} still names the map as its parent: {cut:#}");
    assert!(cut["next"].as_str().unwrap().contains("holds each one"), "{cut:#}");
    let held = preview(&h, &map_url()).await;
    assert_eq!((keys(&held["skipped"]), &held["skipped"][0]["reason"]), (vec![b], &json!("unread")));
    retry(&h).await;
    answer_key(&h, false, b, json!({ "issue": issues[b] })).await;
    assert_eq!(discover(&h).await["status"], "complete");
    assert_eq!(retry(&h).await["status"], "complete", "a retry asks for nothing that was read in full");
    assert!(open(&h).is_empty());
    assert_started_nothing(&h);
    let full = preview(&h, &map_url()).await;
    assert_eq!((keys(&full["start"]), keys(&full["wait"])), (vec![a], vec![b]), "{full:#}");
    assert_eq!(held["membership"], full["membership"], "the held child was already a member");
}

#[tokio::test]
async fn an_approval_that_outlives_the_answers_starts_after_a_second_discovery_of_the_same_membership() {
    for grown in [false, true] {
        let h = connector_only();
        map_ticket(&h, "running").await;
        let [a, b, c] = ["PROJ-2", "PROJ-3", "PROJ-4"];
        let mut issues = Issues::from([
            (MAP, map_issue(&[a, b])),
            (a, child_issue(a, &[])),
            (b, child_issue(b, &[])),
            (c, child_issue(c, &[])),
        ]);
        assert_eq!(discovered(&h, &issues, &[]).await["status"], "complete");
        let approved = preview(&h, &map_url()).await["membership"].clone();

        h.clock.advance_minutes(6);
        let late = start(&h, &map_url(), &approved).await;
        assert!(err_text(&late).contains("could not be read"), "{}", late.text);
        assert!(open(&h).is_empty(), "a start asks no agent");
        if grown {
            issues.insert(MAP, map_issue(&[a, b, c]));
        }
        let again = discover(&h).await;
        let mut whole = vec![part("map", MAP), part("backlinks", MAP)];
        whole.extend(candidates(&[a, b]));
        assert_eq!(parts(&again, "asked"), whole, "expired answers are asked for in one round: {again:#}");
        assert_eq!(discovered(&h, &issues, &[]).await["status"], "complete");
        assert_started_nothing(&h);

        let out = start(&h, &map_url(), &approved).await;
        if grown {
            assert!(err_text(&out).contains("gained or lost children since its preview"), "{}", out.text);
            assert_started_nothing(&h);
        } else {
            result(&out);
            assert_eq!(launched(&h), [a, b]);
        }
    }
}

#[tokio::test]
async fn a_restart_mid_discovery_keeps_its_requests_and_never_launches_a_child_twice() {
    let mut h = connector_only();
    map_ticket(&h, "idle").await;
    let [a, b] = ["PROJ-2", "PROJ-3"];
    let issues = Issues::from([(MAP, map_issue(&[a, b])), (a, child_issue(a, &[])), (b, child_issue(b, &[a]))]);
    discover(&h).await;
    answer_found(&h, &issues, None, &[], true).await;
    let before = discover(&h).await["asked"].clone();
    let ids: Vec<String> = open(&h).into_iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), 3);
    let count = |h: &H, id: &str| asks(h).iter().filter(|a| *a == id).count();
    assert!(ids.iter().all(|id| count(&h, id) == 1), "{:?}", asks(&h));

    h.clock.advance_minutes(1);
    h.reopen();
    let after = discover(&h).await;
    let requests =
        |asked: &Value| -> Vec<Value> { asked.as_array().unwrap().iter().map(|a| a["request"].clone()).collect() };
    assert_eq!(requests(&after["asked"]), requests(&before), "the open requests outlive the restart");
    assert!(ids.iter().all(|id| count(&h, id) == 1), "discovery sends no second copy: {:?}", asks(&h));
    h.advance_tick(1).await;
    h.advance_tick(1).await;
    assert!(ids.iter().all(|id| count(&h, id) == 2), "the restart sends each once more: {:?}", asks(&h));
    assert_eq!(discovered(&h, &issues, &[]).await["status"], "complete");
    assert_started_nothing(&h);

    let p = preview(&h, &map_url()).await;
    result(&start(&h, &map_url(), &p["membership"]).await);
    assert_eq!(launched(&h), [a]);
    h.reopen();
    assert_eq!(discover(&h).await["status"], "complete", "kept answers outlive the restart too");
    let again = result(&start(&h, &map_url(), &p["membership"]).await);
    assert_eq!(again["reused"], true, "{again:#}");
    assert_eq!((launched(&h), runs(&h).len()), (vec![a.to_string()], 1));

    h.clock.advance_minutes(6);
    let unlisted = Issues::from([(MAP, map_issue(&[a])), (a, issues[a].clone()), (b, issues[b].clone())]);
    let mut whole = vec![part("map", MAP), part("backlinks", MAP)];
    whole.extend(candidates(&[a, b]));
    assert_eq!(parts(&discovered(&h, &unlisted, &[]).await, "read"), whole, "the run's own children are read too");
}

#[tokio::test]
async fn a_failed_refresh_of_the_map_serves_the_older_answer_and_keeps_the_start_unavailable() {
    let h = connector_only();
    map_ticket(&h, "running").await;
    let a = "PROJ-2";
    let issues = Issues::from([(MAP, map_issue(&[a])), (a, child_issue(a, &[]))]);
    assert_eq!(discovered(&h, &issues, &[]).await["status"], "complete");
    let approved = preview(&h, &map_url()).await["membership"].clone();

    h.clock.advance_minutes(6);
    assert_eq!(discover(&h).await["asked"].as_array().unwrap().len(), 3);
    answer_key(&h, false, MAP, json!({ "error": "failed" })).await;
    answer_found(&h, &issues, None, &[], true).await;
    let old = discover(&h).await;
    assert_eq!((&old["status"], &old["membershipConfirmed"]), (&json!("incomplete"), &json!(false)), "{old:#}");
    assert_eq!((parts(&old, "failed"), &old["failed"][0]["verdict"]), (vec![part("map", MAP)], &json!("stale")));
    let early = start(&h, &map_url(), &approved).await;
    assert!(err_text(&early).contains("was not read in full"), "{}", early.text);
    assert_started_nothing(&h);

    assert_eq!(parts(&retry(&h).await, "asked"), [part("map", MAP)]);
    assert_eq!(discovered(&h, &issues, &[]).await["status"], "complete");
    result(&start(&h, &map_url(), &approved).await);
    assert_eq!(launched(&h), [a]);
}

#[tokio::test]
async fn a_discovery_that_fails_after_its_caller_left_puts_no_card_on_the_board() {
    let h = connector_only();
    map_ticket(&h, "idle").await;
    let a = "PROJ-2";
    ticket(&h, "mcp:a", "idle", json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a })).await;
    h.app.wf.read_jira_for(a, Some("mcp:a".into())).await.unwrap();
    let request = open(&h).remove(0).id;
    h.app.store.jira_answer_apply(&request, i64::MAX, "not an answer", 256).unwrap();
    discover(&h).await;
    answer_key(&h, false, MAP, json!({ "issue": map_issue(&[a]) })).await;

    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").gate(&gate));
    tokio::select! {
        _ = h.wf(THREAD, "flow.discover", json!({ "epic": map_url() })) => panic!("the search's wake was not held"),
        _ = gate.arrived() => {}
    }
    gate.release();
    h.wf_err(THREAD, "flow.discover", json!({ "epic": map_url() })).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_started_nothing(&h);
}

#[tokio::test]
async fn a_request_another_thread_answers_during_a_discovery_is_not_left_waiting() {
    let h = connector_only();
    map_ticket(&h, "idle").await;
    let [a, b] = ["PROJ-2", "PROJ-3"];
    ticket(&h, "mcp:a", "idle", json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a })).await;
    h.app.wf.read_jira_for(a, Some("mcp:a".into())).await.unwrap();
    let issues = Issues::from([(MAP, map_issue(&[a])), (a, child_issue(a, &[])), (b, child_issue(b, &[]))]);
    discover(&h).await;
    answer_key(&h, false, MAP, json!({ "issue": issues[MAP] })).await;
    discover(&h).await;
    answer_found(&h, &issues, Some(&[]), &[b], true).await;

    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").gate(&gate));
    let (found, ()) = tokio::join!(discover(&h), async {
        gate.arrived().await;
        answer_key(&h, false, a, json!({ "issue": issues[a] })).await;
        gate.release();
    });
    assert_eq!(parts(&found, "asked"), candidates(&[b]), "{a} was answered while {b} was being asked: {found:#}");
    assert!(parts(&found, "read").contains(&part("candidate", a)), "{found:#}");
}

#[tokio::test]
async fn a_read_another_thread_was_asked_for_first_names_that_thread() {
    let h = connector_only();
    map_ticket(&h, "running").await;
    let a = "PROJ-2";
    let other = json!({ "parent": BOARD, "label": a, "role": "ticket", "issue": a });
    ticket(&h, "mcp:a", "running", other).await;
    h.app.wf.read_jira_for(a, Some("mcp:a".into())).await.unwrap();
    discover(&h).await;
    answer_key(&h, false, MAP, json!({ "issue": map_issue(&[a]) })).await;
    discover(&h).await;
    answer_key(&h, true, MAP, json!({ "issues": [], "isLast": true })).await;

    let waiting = discover(&h).await;
    assert_eq!((&waiting["status"], &waiting["asked"][0]["waitsOn"]), (&json!("waiting"), &json!(a)), "{waiting:#}");
    assert!(waiting["asked"][0]["handle"].is_null(), "{waiting:#}");
    let next = waiting["next"].as_str().unwrap();
    assert!(next.contains("send no wake here") && !next.contains("Answer each request"), "{next}");
    answer_key(&h, false, a, json!({ "issue": child_issue(a, &[]) })).await;
    assert_eq!(discover(&h).await["status"], "complete");
}
