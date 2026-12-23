use crate::common::*;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::jira_issue;
use inspan::jira::{Bound, Fetched, JiraRead, JiraRef, NO_TOKEN, Reason, Verdict};
use inspan::jira_connector::MAX_ANSWER;
use inspan::jira_search::{JiraSearch, MAX_CANDIDATES};
use inspan::store::{JiraApplied, JiraAsk, JiraKind, JiraOpened};
use inspan::wf::LAST_PASS;
use serde_json::{Value, json};

const SITE: &str = "jira.acme.example/jira";
const BASE: &str = "https://jira.acme.example/jira";
const URL: &str = "https://jira.acme.example/jira/browse/PROJ-7";

fn connector_only() -> Config {
    Config::from_value(json!({ "trackers": { "jira": { "PROJ": { "project": "p-widgets", "site": SITE } } } })).unwrap()
}

fn h_file() -> H {
    H::build(Vec::new(), connector_only())
}

async fn on_board(h: &H) {
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "PROJ-1", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "PROJ-1 PR 1/1", "role": "worker"})).await;
}

async fn read_for(h: &H, raw: &str, asker: &str) -> JiraRead {
    h.app.wf.read_jira_for(raw, Some(asker.into())).await.unwrap()
}

fn asks(h: &H, thread: &str) -> Vec<String> {
    h.sent()
        .into_iter()
        .filter(|s| s["threadId"] == thread)
        .filter_map(|s| s["message"].as_str().map(String::from))
        .filter(|m| m.contains("Jira read request"))
        .collect()
}

fn done_issue() -> Value {
    jira_issue(BASE, "PROJ-7", "Map: checkout rewrite", "Done", "done")
}

fn answer_args(request: &str, extra: Value) -> Value {
    let mut args = json!({"request": request, "ref": URL, "site": SITE});
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    args
}

async fn answer(h: &H, thread: &str, request: &str, extra: Value) -> Value {
    h.wf(thread, "jira.answer", answer_args(request, extra)).await
}

fn pending(h: &H) -> Vec<String> {
    h.app.store.jira_requests().unwrap().into_iter().map(|r| r.id).collect()
}

#[tokio::test]
async fn a_read_with_no_service_access_round_trips_through_the_asked_threads_connector() {
    let h = h_file();
    on_board(&h).await;

    let asked = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!((asked.verdict, asked.reason), (Verdict::Inaccessible, Some(Reason::Requested)));
    assert_eq!(asked.request.as_deref(), Some("jr-1"));
    assert_eq!(asked.url.as_deref(), Some(URL));
    assert!(!asked.done());
    assert!(asked.detail.as_deref().unwrap().contains("asked PROJ-1 to read it"), "{:?}", asked.detail);
    let wakes = asks(&h, TICKET);
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert!(wakes[0].starts_with("[inspan reply from=inspan msg="), "{}", wakes[0]);
    for part in ["jr-1", URL, SITE, "wf.jira.answer", "httpStatus", "noConnector"] {
        assert!(wakes[0].contains(part), "the wake names {part}: {}", wakes[0]);
    }
    assert!(h.jira.calls().is_empty(), "no CLI runs for a site with no access");

    let again = read_for(&h, "https://JIRA.acme.example:443/jira/browse/proj-7", TICKET).await;
    assert_eq!(again.request.as_deref(), Some("jr-1"), "one open request per ticket");
    assert_eq!(asks(&h, TICKET).len(), 1, "an open request isn't asked twice");

    let code = format!(
        "async () => wf.jira.answer({{ request: \"jr-1\", ref: \"{URL}\", site: \"{SITE}\", issue: {} }})",
        done_issue()
    );
    let out = result(&h.exec_as(TICKET, &code).await);
    assert_eq!(out["status"], "accepted", "{out}");
    assert_eq!(out["read"]["verdict"], "complete", "{out}");
    assert_eq!(out["read"]["ticket"]["summary"], "Map: checkout rewrite");

    let read = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(read.verdict, Verdict::Complete);
    assert!(read.done());
    assert_eq!(read.request, None);
    assert_eq!(h.app.wf.read_jira("PROJ-7").await.unwrap().verdict, Verdict::Complete, "any reader gets the answer");
    let peer = h.peer().wf.read_jira("PROJ-7").await.unwrap();
    assert_eq!(peer.verdict, Verdict::Complete, "another process on the store gets the answer");
    assert!(pending(&h).is_empty());
    assert_eq!(asks(&h, TICKET).len(), 1);
}

#[tokio::test]
async fn a_mismatched_or_oversized_answer_is_refused_and_applies_nothing() {
    let h = h_file();
    on_board(&h).await;
    read_for(&h, "PROJ-7", TICKET).await;
    read_for(&h, "PROJ-8", TICKET).await;
    let issue = json!({"issue": done_issue()});

    let wrong_ref = h
        .wf(TICKET, "jira.answer", json!({"request": "jr-1", "ref": "PROJ-8", "site": SITE, "issue": done_issue()}))
        .await;
    assert_eq!((wrong_ref["status"].as_str(), wrong_ref["reason"].as_str()), (Some("refused"), Some("wrongRef")));
    let other_site = "https://jira.acme.example/browse/PROJ-7";
    let elsewhere = h
        .wf(TICKET, "jira.answer", json!({"request": "jr-1", "ref": other_site, "site": SITE, "issue": done_issue()}))
        .await;
    assert_eq!(elsewhere["reason"], "wrongRef", "a browse URL on another site is another ticket");
    let wrong_site = h
        .wf(
            TICKET,
            "jira.answer",
            json!({"request": "jr-1", "ref": URL, "site": "jira.acme.example", "issue": done_issue()}),
        )
        .await;
    assert_eq!(wrong_site["reason"], "wrongSite");
    assert_eq!(answer(&h, TICKET, "jr-2", issue.clone()).await["reason"], "wrongRef", "jr-2 is PROJ-8's request");
    assert_eq!(answer(&h, TICKET, "jr-99", issue.clone()).await["reason"], "unknownRequest");
    assert_eq!(answer(&h, TICKET, "PROJ-7", issue.clone()).await["reason"], "unknownRequest");
    for alias in ["jr-01", "jr-+1", "JR-1"] {
        assert_eq!(answer(&h, TICKET, alias, issue.clone()).await["reason"], "unknownRequest", "{alias}");
    }
    assert_eq!(answer(&h, WORKER, "jr-1", issue.clone()).await["reason"], "notAsked");

    let root = jira_issue("https://jira.acme.example", "PROJ-7", "Root", "To Do", "new");
    let root = answer(&h, TICKET, "jr-1", json!({"issue": root})).await;
    assert_eq!(root["reason"], "wrongSite", "{root}");
    assert!(root["detail"].as_str().unwrap().contains("self link names jira.acme.example,"), "{root}");
    let mut odd = done_issue();
    odd["self"] = json!("https://jira.acme.example/jira/somewhere/else");
    let odd = answer(&h, TICKET, "jr-1", json!({"issue": odd})).await;
    assert_eq!(odd["reason"], "wrongSite", "a self link that names no issue names no site: {odd}");
    let gateway = jira_issue("https://api.atlassian.com/ex/jira/5f1c-cloud", "PROJ-7", "Cloud", "Done", "done");
    let gateway = answer(&h, TICKET, "jr-1", json!({"issue": gateway})).await;
    assert_eq!(gateway["reason"], "wrongSite", "the cloud gateway answers only for a Jira Cloud site: {gateway}");

    let mut crossed = done_issue();
    crossed["self"] = json!(format!("{BASE}/rest/api/2/issue/PROJ-8"));
    let crossed = answer(&h, TICKET, "jr-1", json!({"issue": crossed})).await;
    assert_eq!(crossed["reason"], "wrongRef", "a self link for another issue: {crossed}");
    let mut renumbered = done_issue();
    renumbered["self"] = json!(format!("{BASE}/rest/api/2/issue/10002"));
    assert_eq!(answer(&h, TICKET, "jr-1", json!({"issue": renumbered})).await["reason"], "wrongRef");
    let mut idless = done_issue();
    idless.as_object_mut().unwrap().remove("id");
    idless["self"] = json!(format!("{BASE}/rest/api/2/issue/10002"));
    let idless = answer(&h, TICKET, "jr-1", json!({"issue": idless})).await;
    assert_eq!(idless["reason"], "wrongRef", "a numbered self link needs the issue's id: {idless}");

    let paged = answer(&h, TICKET, "jr-1", json!({"issue": done_issue(), "truncated": ["comments"]})).await;
    assert_eq!(paged["reason"], "malformed", "{paged}");
    let loose = answer(&h, TICKET, "jr-1", json!({"httpStatus": 404, "truncated": ["summary"]})).await;
    assert_eq!(loose["reason"], "malformed", "{loose}");
    let padded = answer(&h, TICKET, "jr-1", json!({"issue": done_issue(), "truncated": vec!["summary"; 7]})).await;
    assert_eq!(padded["reason"], "malformed", "{padded}");

    let mut big = done_issue();
    big["fields"]["description"] = json!("x".repeat(MAX_ANSWER));
    let over = answer(&h, TICKET, "jr-1", json!({"issue": big})).await;
    assert_eq!(over["reason"], "tooLarge", "{over}");
    assert!(over["detail"].as_str().unwrap().contains("1048576-byte bound"), "{over}");

    let both = answer(&h, TICKET, "jr-1", json!({"issue": done_issue(), "httpStatus": 404})).await;
    assert_eq!(both["reason"], "malformed");
    assert_eq!(answer(&h, TICKET, "jr-1", json!({})).await["reason"], "malformed");
    let keyless = answer(&h, TICKET, "jr-1", json!({"issue": {"fields": {}}})).await;
    assert_eq!(keyless["reason"], "malformed");
    assert_eq!(answer(&h, TICKET, "jr-1", json!({"httpStatus": 7})).await["reason"], "malformed");
    let unknown_field = h.wf_err(TICKET, "jira.answer", answer_args("jr-1", json!({"token": "hunter2"}))).await;
    assert!(unknown_field.contains("unknown field"), "{unknown_field}");

    let still = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(
        (still.verdict, still.reason, still.request.as_deref()),
        (Verdict::Inaccessible, Some(Reason::Requested), Some("jr-1"))
    );
    assert!(!still.done());
    assert_eq!(pending(&h), ["jr-1", "jr-2"]);

    let ok = answer(&h, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    assert_eq!(ok["status"], "accepted", "a refusal leaves the request open for a good answer: {ok}");
    let eight = read_for(&h, "PROJ-8", TICKET).await;
    assert_eq!(
        (eight.verdict, eight.request.as_deref()),
        (Verdict::Inaccessible, Some("jr-2")),
        "PROJ-7's answer isn't PROJ-8's"
    );
    let twice = answer(&h, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    assert_eq!(twice["reason"], "unknownRequest", "an answered request takes no second answer");
}

#[tokio::test]
async fn a_restart_resends_every_open_request_and_the_ticket_never_counts_as_done_meanwhile() {
    let mut h = h_file();
    on_board(&h).await;
    read_for(&h, "PROJ-7", TICKET).await;
    read_for(&h, "PROJ-8", WORKER).await;
    assert_eq!(
        h.tick(1).await.iter().filter(|a| a.contains("Jira read request")).count(),
        0,
        "no re-send before a restart"
    );
    assert_eq!((asks(&h, TICKET).len(), asks(&h, WORKER).len()), (1, 1));

    h.reopen();
    let waiting = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!((waiting.verdict, waiting.request.as_deref()), (Verdict::Inaccessible, Some("jr-1")));
    assert!(!waiting.done());
    assert_eq!(asks(&h, TICKET).len(), 1, "a read finds the persisted request and doesn't ask again");

    let actions = h.tick(2).await;
    assert!(actions.contains(&format!("re-sent Jira read request jr-1 to {TICKET}")), "{actions:?}");
    assert!(actions.contains(&format!("re-sent Jira read request jr-2 to {WORKER}")), "{actions:?}");
    let (ticket, worker) = (asks(&h, TICKET), asks(&h, WORKER));
    assert_eq!((ticket.len(), worker.len()), (2, 2));
    assert!(
        ticket[1].contains("inspan restarted") && ticket[1].contains("jr-1") && ticket[1].contains(URL),
        "{}",
        ticket[1]
    );
    assert!(worker[1].contains("jr-2") && worker[1].contains("browse/PROJ-8"), "{}", worker[1]);
    h.tick(3).await;
    assert_eq!(asks(&h, TICKET).len(), 2, "a request is re-sent once per restart");
    assert!(!h.app.wf.read_jira("PROJ-7").await.unwrap().done());

    let peer = h.peer();
    let ok = peer.wf.dispatch("jira.answer", Some(TICKET), answer_args("jr-1", json!({"issue": done_issue()})));
    assert_eq!(ok.await.unwrap()["status"], "accepted", "a thread's own stdio process takes the answer");
    assert!(read_for(&h, "PROJ-7", TICKET).await.done());
    assert_eq!(pending(&h), ["jr-2"]);
}

#[tokio::test]
async fn a_wake_still_queued_at_a_restart_is_delivered_once_and_not_re_sent() {
    let mut h = h_file();
    on_board(&h).await;
    h.fake.put(inspan::fake::thread(TICKET, "idle", T0));
    h.tick(0).await;
    h.fake.start_run(TICKET, None);
    let asked = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(asked.request.as_deref(), Some("jr-1"));
    assert!(asks(&h, TICKET).is_empty(), "the ask waits in the outbox while the thread runs");

    h.tick(1).await;
    h.reopen();
    let actions = h.tick(2).await;
    assert!(!actions.iter().any(|a| a.contains("re-sent")), "the queued ask still stands: {actions:?}");
    h.fake.finish_run(TICKET, "idle");
    h.tick(3).await;
    h.tick(4).await;
    let wakes = asks(&h, TICKET);
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert_eq!(wakes[0].matches("Jira read request jr-1").count(), 1, "{}", wakes[0]);
}

#[tokio::test]
async fn a_request_ends_when_the_asked_thread_rejoins() {
    let h = h_file();
    on_board(&h).await;
    let rejoin = || h.wf(WORKER, "join", json!({"parent": TICKET, "label": "PROJ-1 PR 1/1", "role": "worker"}));

    read_for(&h, "PROJ-7", WORKER).await;
    rejoin().await;
    let reasked = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(reasked.request.as_deref(), Some("jr-2"), "a read drops the old binding's request");
    assert!(reasked.detail.unwrap().contains("asked PROJ-1 to read it"));
    assert_eq!(answer(&h, WORKER, "jr-1", json!({"issue": done_issue()})).await["reason"], "unknownRequest");

    read_for(&h, "PROJ-8", WORKER).await;
    rejoin().await;
    let late =
        h.wf(WORKER, "jira.answer", json!({"request": "jr-3", "ref": "PROJ-8", "site": SITE, "httpStatus": 404})).await;
    assert_eq!(late["reason"], "notAsked", "{late}");
    assert_eq!(pending(&h), ["jr-2"], "the refused request is dropped");

    read_for(&h, "PROJ-9", WORKER).await;
    rejoin().await;
    let actions = h.tick(5).await;
    assert!(actions.iter().any(|a| a.starts_with("dropped Jira read request jr-4")), "{actions:?}");
    assert_eq!(pending(&h), ["jr-2"]);

    read_for(&h, "PROJ-10", WORKER).await;
    rejoin().await;
    let applied = h.app.store.jira_answer_apply("jr-5", 0, "{}", 256).unwrap();
    assert_eq!(applied, JiraApplied::Unbound, "the answer's own transaction checks the binding");
    assert_eq!(pending(&h), ["jr-2"]);
    assert!(h.app.store.jira_answer_get(JiraKind::Read, SITE, "PROJ-10").unwrap().is_none());
}

#[tokio::test]
async fn a_request_held_for_a_busy_thread_never_reaches_it_once_it_rejoins() {
    let h = h_file();
    on_board(&h).await;
    h.app.store.meta_set(LAST_PASS, T0).unwrap();
    h.fake.update(WORKER, json!({"status": "running"}));
    read_for(&h, "PROJ-7", WORKER).await;
    assert!(asks(&h, WORKER).is_empty(), "held while the thread is mid-turn");

    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "PROJ-1 PR 1/1", "role": "worker"})).await;
    h.fake.update(WORKER, json!({"status": "idle"}));
    h.wf(TICKET, "reply", json!({"to": WORKER, "body": "carry on"})).await;
    assert!(h.sent().iter().any(|s| s["threadId"] == WORKER), "the reply is delivered");
    assert!(asks(&h, WORKER).is_empty(), "{:?}", asks(&h, WORKER));
    assert!(pending(&h).is_empty(), "{:?}", pending(&h));
}

const CLOUD: &str = "acme.atlassian.net";
const CLOUD_EU: &str = "acme-eu.atlassian.net";
const CLOUD_ID: &str = "5f1c0000-0000-4000-8000-00000000000a";
const CLOUD_EU_ID: &str = "7e2d0000-0000-4000-8000-00000000000b";

fn two_clouds() -> H {
    let config =
        Config::from_value(json!({ "trackers": { "jira": { "ACME": { "project": "p-widgets", "site": CLOUD } } } }))
            .unwrap();
    let h = H::build(Vec::new(), config);
    h.jira.put_tenant(CLOUD, Some(CLOUD_ID));
    h.jira.put_tenant(CLOUD_EU, Some(CLOUD_EU_ID));
    h
}

fn browse(site: &str, key: &str) -> String {
    format!("https://{site}/browse/{key}")
}

fn gateway_issue(cloud_id: &str, key: &str) -> Value {
    jira_issue(&format!("https://api.atlassian.com/ex/jira/{cloud_id}"), key, "Cloud", "To Do", "new")
}

async fn answer_on(h: &H, request: &str, site: &str, key: &str, extra: Value) -> Value {
    let mut args = json!({"request": request, "ref": browse(site, key), "site": site});
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    h.wf(TICKET, "jira.answer", args).await
}

fn refusal(out: &Value) -> (Option<&str>, Option<&str>) {
    (out["status"].as_str(), out["reason"].as_str())
}

#[tokio::test]
async fn the_cloud_api_gateway_answers_for_a_jira_cloud_site_whose_cloud_id_it_names() {
    let h = two_clouds();
    on_board(&h).await;
    read_for(&h, "ACME-6", TICKET).await;
    let mut issue = gateway_issue(CLOUD_ID, "ACME-6");
    issue["self"] = json!(format!("{}?fields=summary#top", issue["self"].as_str().unwrap()));
    let out =
        h.wf(TICKET, "jira.answer", json!({"request": "jr-1", "ref": "ACME-6", "site": CLOUD, "issue": issue})).await;
    assert_eq!(out["read"]["verdict"], "complete", "{out}");
    assert_eq!(out["read"]["url"], "https://acme.atlassian.net/browse/ACME-6");
    assert_eq!(h.jira.tenant_calls(), [CLOUD], "the site's cloud id is looked up once, from the site");
}

#[tokio::test]
async fn two_cloud_sites_sharing_a_project_key_take_only_answers_from_their_own_cloud_id() {
    let h = two_clouds();
    on_board(&h).await;
    let us = read_for(&h, &browse(CLOUD, "ACME-6"), TICKET).await;
    let eu = read_for(&h, &browse(CLOUD_EU, "ACME-6"), TICKET).await;
    assert_eq!((us.request.as_deref(), eu.request.as_deref()), (Some("jr-1"), Some("jr-2")));

    let crossed = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": gateway_issue(CLOUD_EU_ID, "ACME-6")})).await;
    assert_eq!(refusal(&crossed), (Some("refused"), Some("wrongSite")), "{crossed}");
    assert!(crossed["detail"].as_str().unwrap().contains(CLOUD_EU_ID), "{crossed}");
    let unknown = gateway_issue("9a9a0000-0000-4000-8000-00000000000c", "ACME-6");
    let unknown = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": unknown})).await;
    assert_eq!(refusal(&unknown), (Some("refused"), Some("wrongSite")), "{unknown}");
    let said =
        answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": done_issue_on(CLOUD), "cloudId": CLOUD_EU_ID})).await;
    assert_eq!(refusal(&said), (Some("refused"), Some("wrongSite")), "a cloudId of another site is refused: {said}");
    let held = read_for(&h, &browse(CLOUD, "ACME-6"), TICKET).await;
    assert_eq!((held.verdict, held.reason), (Verdict::Inaccessible, Some(Reason::Requested)), "{held:?}");
    assert!(!held.done());
    assert_eq!(pending(&h), ["jr-1", "jr-2"], "a refused answer leaves its request open");

    let looked = |site: &str| h.jira.tenant_calls().into_iter().filter(|s| s == site).count();
    assert_eq!(looked(CLOUD), 1, "a fresh binding isn't looked up again for a cloud id that differs");
    let ours = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": gateway_issue(CLOUD_ID, "ACME-6")})).await;
    assert_eq!(ours["read"]["verdict"], "complete", "{ours}");
    assert_eq!(ours["read"]["url"], browse(CLOUD, "ACME-6"));
    let theirs = answer_on(
        &h,
        "jr-2",
        CLOUD_EU,
        "ACME-6",
        json!({"issue": gateway_issue(CLOUD_EU_ID.to_uppercase().as_str(), "ACME-6"), "cloudId": CLOUD_EU_ID}),
    )
    .await;
    assert_eq!(theirs["read"]["verdict"], "complete", "{theirs}");
    assert_eq!(theirs["read"]["url"], browse(CLOUD_EU, "ACME-6"));
    let direct = read_for(&h, &browse(CLOUD, "ACME-7"), TICKET).await;
    let direct = answer_on(
        &h,
        direct.request.as_deref().unwrap(),
        CLOUD,
        "ACME-7",
        json!({"issue": done_issue_at(CLOUD, "ACME-7")}),
    )
    .await;
    assert_eq!(direct["read"]["verdict"], "complete", "a self link on the site itself needs no cloud id: {direct}");
    assert_eq!((looked(CLOUD), looked(CLOUD_EU)), (1, 1), "a bound site's matching answers look nothing up");
}

fn done_issue_on(site: &str) -> Value {
    done_issue_at(site, "ACME-6")
}

fn done_issue_at(site: &str, key: &str) -> Value {
    jira_issue(&format!("https://{site}"), key, "Cloud", "Done", "done")
}

#[tokio::test]
async fn a_gateway_answer_is_refused_until_the_sites_cloud_id_is_known_and_the_binding_is_kept() {
    let h = two_clouds();
    h.jira.put_tenant(CLOUD, None);
    on_board(&h).await;
    read_for(&h, "ACME-6", TICKET).await;

    let unverified = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": gateway_issue(CLOUD_ID, "ACME-6")})).await;
    assert_eq!(refusal(&unverified), (Some("refused"), Some("unverifiedSite")), "{unverified}");
    assert!(unverified["detail"].as_str().unwrap().contains("https://acme.atlassian.net/_edge/tenant_info"));
    assert!(!read_for(&h, "ACME-6", TICKET).await.done(), "an unverified answer is not the site's");
    assert_eq!(pending(&h), ["jr-1"]);

    h.jira.put_tenant(CLOUD, Some(CLOUD_ID));
    let taken = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": gateway_issue(CLOUD_ID, "ACME-6")})).await;
    assert_eq!(taken["read"]["verdict"], "complete", "{taken}");
    assert_eq!(h.app.store.jira_cloud_id(CLOUD).unwrap().as_deref(), Some(CLOUD_ID));

    h.jira.put_tenant(CLOUD, None);
    let peer = h.peer();
    peer.wf.read_jira_for("ACME-7", Some(TICKET.into())).await.unwrap();
    let request = h.app.store.jira_requests().unwrap().into_iter().find(|r| r.key == "ACME-7").unwrap().id;
    let args = json!({"request": request, "ref": browse(CLOUD, "ACME-7"), "site": CLOUD, "issue": gateway_issue(CLOUD_ID, "ACME-7")});
    let kept = peer.wf.dispatch("jira.answer", Some(TICKET), args).await.unwrap();
    assert_eq!(kept["read"]["verdict"], "complete", "another process uses the stored binding: {kept}");
    assert_eq!(h.jira.tenant_calls().len(), 2, "no lookup while the binding is fresh");
}

#[tokio::test]
async fn a_cloud_id_on_a_site_that_is_not_jira_cloud_is_refused() {
    let h = h_file();
    on_board(&h).await;
    read_for(&h, "PROJ-7", TICKET).await;
    let out = answer(&h, TICKET, "jr-1", json!({"issue": done_issue(), "cloudId": CLOUD_ID})).await;
    assert_eq!(refusal(&out), (Some("refused"), Some("wrongSite")), "{out}");
    let gateway = answer(&h, TICKET, "jr-1", json!({"issue": gateway_issue(CLOUD_ID, "PROJ-7")})).await;
    assert_eq!(refusal(&gateway), (Some("refused"), Some("wrongSite")), "{gateway}");
    let odd = answer(&h, TICKET, "jr-1", json!({"issue": done_issue(), "cloudId": "not a cloud id"})).await;
    assert_eq!(refusal(&odd), (Some("refused"), Some("malformed")), "{odd}");
    assert!(h.jira.tenant_calls().is_empty());
    let wakes = asks(&h, TICKET);
    assert!(!wakes[0].contains("cloudId"), "only a Cloud site's wake asks for a cloud id: {}", wakes[0]);
}

#[tokio::test]
async fn a_cloud_answer_kept_before_cloud_ids_were_checked_is_dropped_and_asked_again() {
    let h = two_clouds();
    on_board(&h).await;
    read_for(&h, "ACME-6", TICKET).await;
    answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": gateway_issue(CLOUD_ID, "ACME-6")})).await;
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute("UPDATE jira_answers SET data = json_set(data, '$.shape', 1)", []).unwrap();

    let again = read_for(&h, "ACME-6", TICKET).await;
    assert_eq!(
        (again.verdict, again.reason, again.request.as_deref()),
        (Verdict::Inaccessible, Some(Reason::Requested), Some("jr-2")),
        "{again:?}"
    );
    let wakes = asks(&h, TICKET);
    assert!(wakes[1].contains("cloudId"), "a Cloud site's wake asks for its cloud id: {}", wakes[1]);

    let direct = h_file();
    on_board(&direct).await;
    read_for(&direct, "PROJ-7", TICKET).await;
    answer(&direct, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    let db = rusqlite::Connection::open(direct.app.store.path()).unwrap();
    db.execute("UPDATE jira_answers SET data = json_set(data, '$.shape', 1)", []).unwrap();
    assert_eq!(read_for(&direct, "PROJ-7", TICKET).await.verdict, Verdict::Complete, "another site's answer stays");
}

#[tokio::test]
async fn an_answer_ages_out_and_the_next_read_asks_again_serving_it_as_stale() {
    let h = h_file();
    on_board(&h).await;
    read_for(&h, "PROJ-7", TICKET).await;
    answer(&h, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    h.clock.advance_minutes(4);
    assert_eq!(read_for(&h, "PROJ-7", TICKET).await.verdict, Verdict::Complete);
    assert_eq!(asks(&h, TICKET).len(), 1);

    h.clock.advance_minutes(2);
    let stale = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!((stale.verdict, stale.reason), (Verdict::Stale, Some(Reason::Requested)));
    assert_eq!((stale.request.as_deref(), stale.age_secs), (Some("jr-2"), Some(360)));
    assert!(!stale.done(), "a stale read never counts as done");
    assert_eq!(stale.ticket.unwrap().summary.as_deref(), Some("Map: checkout rewrite"));
    assert_eq!(asks(&h, TICKET).len(), 2);

    let failed = answer(&h, TICKET, "jr-2", json!({"error": "failed"})).await;
    assert_eq!(
        (failed["read"]["verdict"].as_str(), failed["read"]["reason"].as_str()),
        (Some("stale"), Some("unreachable"))
    );
    assert_eq!(failed["read"]["detail"], "the agent's Jira connector failed");
    h.clock.advance_minutes(1);
    let held = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!((held.verdict, held.age_secs, held.request), (Verdict::Stale, Some(420), None));
}

#[tokio::test]
async fn an_answer_kept_in_an_older_shape_is_dropped_and_asked_again() {
    let h = h_file();
    on_board(&h).await;
    read_for(&h, "PROJ-7", TICKET).await;
    answer(&h, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute("UPDATE jira_answers SET data = json_remove(data, '$.shape')", []).unwrap();
    let (_, kept) = h.app.store.jira_answer_get(JiraKind::Read, SITE, "PROJ-7").unwrap().unwrap();
    h.app.store.jira_answer_drop_if(JiraKind::Read, SITE, "PROJ-7", "{}").unwrap();
    assert_eq!(
        h.app.store.jira_answer_get(JiraKind::Read, SITE, "PROJ-7").unwrap().map(|(_, data)| data),
        Some(kept),
        "an answer that replaced the one checked stays"
    );

    let again = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(
        (again.verdict, again.reason, again.request.as_deref()),
        (Verdict::Inaccessible, Some(Reason::Requested), Some("jr-2")),
        "an answer flattened by an older build is neither fresh nor a stale fallback"
    );
    assert_eq!(h.app.store.jira_answer_get(JiraKind::Read, SITE, "PROJ-7").unwrap(), None);
    assert_eq!(asks(&h, TICKET).len(), 2);
}

#[tokio::test]
async fn opening_a_request_never_takes_an_older_shaped_read_answer_as_its_answer() {
    let h = h_file();
    on_board(&h).await;
    read_for(&h, "PROJ-7", TICKET).await;
    answer(&h, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute("UPDATE jira_answers SET data = json_remove(data, '$.shape')", []).unwrap();
    let ask = |shape| JiraAsk {
        kind: JiraKind::Read,
        site: SITE,
        key: "PROJ-7",
        url: URL,
        thread: TICKET,
        binding: 0,
        epoch: 0,
        at: "",
        sent_at: 0,
        answered_after: 0,
        shape,
    };
    assert!(matches!(h.app.store.jira_request_open(&ask(0), 16).unwrap(), JiraOpened::Answered(_)));
    assert!(
        !matches!(h.app.store.jira_request_open(&ask(1), 16).unwrap(), JiraOpened::Answered(_)),
        "an answer an older build wrote between the cache check and the open is no answer"
    );
}

#[tokio::test]
async fn connector_answers_get_the_same_verdicts_as_cli_reads() {
    let h = h_file();
    on_board(&h).await;
    let verdict =
        |v: &Value| (v["read"]["verdict"].as_str().map(String::from), v["read"]["reason"].as_str().map(String::from));
    let s = |a: &str, b: &str| (Some(a.to_string()), Some(b.to_string()));

    read_for(&h, "PROJ-1", TICKET).await;
    let denied =
        h.wf(TICKET, "jira.answer", json!({"request": "jr-1", "ref": "PROJ-1", "site": SITE, "httpStatus": 403})).await;
    assert_eq!(verdict(&denied), s("inaccessible", "denied"));
    assert!(
        denied["read"]["detail"].as_str().unwrap().contains("the agent's Jira connector may not read PROJ-1"),
        "{denied}"
    );
    let held = read_for(&h, "PROJ-1", TICKET).await;
    assert_eq!((held.reason, held.request), (Some(Reason::Denied), None), "an answer holds for its window");

    read_for(&h, "PROJ-2", TICKET).await;
    let gone =
        h.wf(TICKET, "jira.answer", json!({"request": "jr-2", "ref": "PROJ-2", "site": SITE, "httpStatus": 404})).await;
    assert_eq!(verdict(&gone), s("inaccessible", "missing"));

    read_for(&h, "PROJ-3", TICKET).await;
    let none = h
        .wf(TICKET, "jira.answer", json!({"request": "jr-3", "ref": "PROJ-3", "site": SITE, "error": "noConnector"}))
        .await;
    assert_eq!(verdict(&none), s("inaccessible", "noAccess"));
    assert!(none["read"]["detail"].as_str().unwrap().contains("PROJ-1 has no approved Jira connector"), "{none}");

    read_for(&h, "PROJ-4", TICKET).await;
    let moved = jira_issue(BASE, "NEW-5", "Moved", "To Do", "new");
    let moved =
        h.wf(TICKET, "jira.answer", json!({"request": "jr-4", "ref": "PROJ-4", "site": SITE, "issue": moved})).await;
    assert_eq!(verdict(&moved), s("inaccessible", "moved"));

    read_for(&h, "PROJ-5", TICKET).await;
    let paged = h
        .wf(
            TICKET,
            "jira.answer",
            json!({"request": "jr-5", "ref": "PROJ-5", "site": SITE, "issue": jira_issue(BASE, "PROJ-5", "Paged", "Done", "done"), "truncated": ["issuelinks", "summary"]}),
        )
        .await;
    assert_eq!(paged["read"]["verdict"], "partial", "{paged}");
    assert_eq!(
        paged["read"]["gaps"],
        json!([{"field": "links", "why": "truncated"}, {"field": "summary", "why": "truncated"}])
    );
    assert!(!read_for(&h, "PROJ-5", TICKET).await.done(), "a paged answer never counts as done");

    read_for(&h, "PROJ-7", TICKET).await;
    let mut bare = done_issue();
    bare.as_object_mut().unwrap().remove("self");
    bare["fields"].as_object_mut().unwrap().remove("subtasks");
    let bare = h.wf(TICKET, "jira.answer", json!({"request": "jr-6", "ref": URL, "site": SITE, "issue": bare})).await;
    assert_eq!(bare["read"]["verdict"], "partial", "{bare}");
    assert_eq!(bare["read"]["gaps"], json!([{"field": "subtasks", "why": "absent"}]));
}

#[tokio::test]
async fn only_a_thread_with_an_open_link_is_asked_and_a_closed_ones_request_is_dropped() {
    let h = h_file();
    on_board(&h).await;
    let alone = h.app.wf.read_jira("PROJ-7").await.unwrap();
    assert_eq!((alone.verdict, alone.reason, alone.request), (Verdict::Inaccessible, Some(Reason::NoAccess), None));
    let unlinked = read_for(&h, "PROJ-7", "mcp:stranger").await;
    assert_eq!((unlinked.reason, unlinked.request), (Some(Reason::NoAccess), None));
    assert!(unlinked.detail.unwrap().contains("mcp:stranger has no open link"));
    assert!(pending(&h).is_empty());

    read_for(&h, "PROJ-7", WORKER).await;
    let shared = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(shared.request.as_deref(), Some("jr-1"));
    assert!(shared.detail.unwrap().contains("asked PROJ-1 PR 1/1"), "the open request names the thread it asked");
    h.wf(WORKER, "send", json!({"kind": "closed", "body": "stopped"})).await;

    let actions = h.tick(5).await;
    assert!(actions.iter().any(|a| a.starts_with("dropped Jira read request jr-1")), "{actions:?}");
    let reasked = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(reasked.request.as_deref(), Some("jr-2"));
    assert_eq!(asks(&h, TICKET).len(), 1);
    assert_eq!(answer(&h, WORKER, "jr-1", json!({"issue": done_issue()})).await["reason"], "unknownRequest");
}

#[tokio::test]
async fn a_site_whose_cli_config_cant_be_used_reads_through_the_connector() {
    let config = Config::from_value(json!({ "trackers": {
        "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
        "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
    }}))
    .unwrap();
    let h = H::build(Vec::new(), config);
    on_board(&h).await;
    h.jira.set_bound(SITE, Bound::Unread);
    let asked = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!((asked.reason, asked.request.as_deref()), (Some(Reason::Requested), Some("jr-1")));
    assert!(asked.detail.unwrap().starts_with("cannot read the Jira CLI config file"));

    h.jira.set_bound(SITE, Bound::Elsewhere(None));
    let unparsed = read_for(&h, "PROJ-5", TICKET).await;
    assert_eq!((unparsed.reason, unparsed.request.as_deref()), (Some(Reason::Requested), Some("jr-2")));

    h.jira
        .set_bound(SITE, Bound::To(inspan::jira::Snapshot::new("server: https://jira.acme.example/jira", Some("bot"))));
    h.jira.answer(SITE, "PROJ-6", Fetched::Failed(NO_TOKEN));
    let tokenless = read_for(&h, "PROJ-6", TICKET).await;
    assert_eq!((tokenless.reason, tokenless.request.as_deref()), (Some(Reason::Requested), Some("jr-3")));
    assert!(tokenless.detail.unwrap().contains(NO_TOKEN));
    let tokenless_issue = jira_issue(BASE, "PROJ-6", "Tokenless", "Done", "done");
    let took = h
        .wf(TICKET, "jira.answer", json!({"request": "jr-3", "ref": "PROJ-6", "site": SITE, "issue": tokenless_issue}))
        .await;
    assert_eq!(took["status"], "accepted", "{took}");
    let answered = read_for(&h, "PROJ-6", TICKET).await;
    assert_eq!(
        (answered.verdict, answered.request),
        (Verdict::Complete, None),
        "a still-tokenless CLI keeps the connector's answer"
    );

    h.jira.set_bound(SITE, Bound::Elsewhere(Some("jira.acme.example".into())));
    let wrong = read_for(&h, "PROJ-8", TICKET).await;
    assert_eq!(
        (wrong.reason, wrong.request),
        (Some(Reason::WrongSite), None),
        "a config for another server stays an error"
    );

    answer(&h, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    h.jira.set_bound(SITE, Bound::Unread);
    assert_eq!(read_for(&h, "PROJ-7", TICKET).await.verdict, Verdict::Complete);
    h.jira
        .set_bound(SITE, Bound::To(inspan::jira::Snapshot::new("server: https://jira.acme.example/jira", Some("bot"))));
    h.jira.put(SITE, jira_issue(BASE, "PROJ-7", "From the CLI", "In Progress", "indeterminate"));
    let cli = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(cli.ticket.unwrap().summary.as_deref(), Some("From the CLI"), "service access reads through the CLI");
    h.jira.set_bound(SITE, Bound::Unread);
    let back = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(
        (back.verdict, back.request.as_deref()),
        (Verdict::Inaccessible, Some("jr-4")),
        "the CLI read dropped the connector's"
    );
    h.jira
        .set_bound(SITE, Bound::To(inspan::jira::Snapshot::new("server: https://jira.acme.example/jira", Some("bot"))));
    read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(pending(&h), ["jr-2"], "a CLI read retires the ticket's open connector request");
    let late = answer(&h, TICKET, "jr-4", json!({"issue": done_issue()})).await;
    assert_eq!(late["reason"], "unknownRequest", "{late}");
}

#[tokio::test]
async fn an_answered_or_dropped_request_takes_its_queued_wake_with_it() {
    let h = h_file();
    on_board(&h).await;
    h.fake.put(inspan::fake::thread(WORKER, "idle", T0));
    h.tick(0).await;
    h.fake.start_run(WORKER, None);
    read_for(&h, "PROJ-7", WORKER).await;
    let queued = |h: &H| h.app.store.outbox_all().unwrap().iter().filter(|o| o.text.contains("jr-1")).count();
    assert_eq!(queued(&h), 1);
    let wake = |text: &str, handle: &str| inspan::store::OutboxItem {
        id: 0,
        to: WORKER.into(),
        text: text.into(),
        handle: handle.into(),
        queued: T0.into(),
        allow_closed: false,
        target_binding: None,
        target_map: None,
        client_request_id: None,
        map_terminal_seq: None,
        map_decision_meta: None,
    };
    let twin = wake("Jira read request jr-1", "m-twin");
    assert!(
        !h.app.store.jira_request_queue("jr-1", None, &twin, 0).unwrap(),
        "a second watcher that read jr-1 before its wake was queued queues no other"
    );
    assert!(
        !h.app.store.jira_request_sent("jr-1", "m-twin", 0).unwrap(),
        "a watcher holding a handle jr-1 no longer carries can't put it back"
    );
    assert_eq!(queued(&h), 1);
    let answered = answer(&h, WORKER, "jr-1", json!({"httpStatus": 404})).await;
    assert_eq!(answered["status"], "accepted", "{answered}");
    assert_eq!(queued(&h), 0, "an answered request's wake leaves the outbox");

    read_for(&h, "PROJ-8", WORKER).await;
    let queued = |h: &H| h.app.store.outbox_all().unwrap().iter().filter(|o| o.text.contains("jr-2")).count();
    assert_eq!(queued(&h), 1);
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "PROJ-1 PR 1/1", "role": "worker"})).await;
    let actions = h.tick(1).await;
    assert!(actions.iter().any(|a| a.starts_with("dropped Jira read request jr-2")), "{actions:?}");
    assert_eq!(queued(&h), 0, "the dropped request's wake leaves the outbox");
    let late = wake("Jira read request jr-2", "m-late");
    assert!(!h.app.store.jira_request_queue("jr-2", None, &late, 0).unwrap(), "a dropped request queues no wake");
    assert_eq!(queued(&h), 0);
    h.fake.finish_run(WORKER, "idle");
    h.tick(2).await;
    assert!(asks(&h, WORKER).is_empty());
}

#[tokio::test]
async fn a_cli_read_that_a_reload_overtakes_leaves_the_new_request_open() {
    let with_cli = json!({
        "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
        "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
    });
    let h = H::build(Vec::new(), Config::from_value(json!({ "trackers": with_cli })).unwrap());
    on_board(&h).await;
    h.jira.put(SITE, done_issue());
    let release = h.jira.hold_bind_after_next_view(SITE);
    let wf = h.app.wf.clone();
    let reading = tokio::spawn(async move { wf.read_jira_for("PROJ-7", Some(TICKET.into())).await.unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !h.jira.bind_held() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the CLI read never reached its last check");
    let file = h.dir.path().join("inspan-config.json");
    let without = json!({ "jira": { "PROJ": { "project": "p-widgets", "site": SITE } } });
    std::fs::write(&file, json!({ "trackers": without }).to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    let asked = read_for(&h, "PROJ-7", TICKET).await;
    assert_eq!(asked.request.as_deref(), Some("jr-1"));
    release.notify_one();
    reading.await.unwrap();
    assert_eq!(pending(&h), ["jr-1"], "the overtaken CLI read leaves the new config's request open");
}

fn with_upstream(sites: Value) -> Value {
    json!({
        "upstreams": [{"name": "atlassian", "transport": "http", "http": {"url": "http://127.0.0.1:9/mcp"}}],
        "trackers": { "jira": { "PROJ": { "project": "p-widgets", "site": SITE } }, "sites": sites }
    })
}

fn bound_site() -> Value {
    with_upstream(json!({ SITE: { "upstream": "atlassian", "adapter": "mcp-atlassian" } }))
}

#[tokio::test]
async fn a_restart_with_the_site_bound_to_an_upstream_drops_its_requests_and_their_wakes() {
    let mut h = h_file();
    on_board(&h).await;
    h.fake.put(inspan::fake::thread(WORKER, "idle", T0));
    h.tick(0).await;
    read_for(&h, "PROJ-7", TICKET).await;
    search_for(&h, TICKET).await;
    h.fake.start_run(WORKER, None);
    read_for(&h, "PROJ-8", WORKER).await;
    assert_eq!(pending(&h), ["jr-1", "jr-2", "js-1"]);
    assert!(asks(&h, WORKER).is_empty(), "the worker's ask waits in the outbox while it runs");

    h.config = Config::from_value(bound_site()).unwrap();
    h.reopen();
    let actions = h.tick(2).await;
    for request in ["read request jr-1", "read request jr-2", "search request js-1"] {
        let dropped = format!("dropped Jira {request}: {SITE} now reads through upstream atlassian");
        assert!(actions.contains(&dropped), "{dropped}: {actions:?}");
    }
    assert!(pending(&h).is_empty());
    h.fake.finish_run(WORKER, "idle");
    h.tick(3).await;
    h.tick(4).await;
    let sent = (asks(&h, TICKET).len(), search_asks(&h, TICKET).len(), asks(&h, WORKER).len());
    assert_eq!(sent, (1, 1, 0), "no agent is asked once the site is bound");
}

#[tokio::test]
async fn a_reload_that_binds_the_site_to_an_upstream_refuses_the_answer_it_had_asked_for() {
    let h = H::build(Vec::new(), Config::from_value(with_upstream(json!({}))).unwrap());
    on_board(&h).await;
    assert_eq!(read_for(&h, "PROJ-7", TICKET).await.request.as_deref(), Some("jr-1"));
    std::fs::write(h.dir.path().join("inspan-config.json"), bound_site().to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    let late = answer(&h, TICKET, "jr-1", json!({"issue": done_issue()})).await;
    assert_eq!(refusal(&late), (Some("refused"), Some("notAsked")), "{late}");
    assert!(late["detail"].as_str().unwrap().contains("now reads through upstream atlassian"), "{late}");
    assert!(pending(&h).is_empty());
    assert!(h.app.store.jira_answer_get(JiraKind::Read, SITE, "PROJ-7").unwrap().is_none());
}

const MAP_URL: &str = "https://jira.acme.example/jira/browse/PROJ-1";

fn map() -> JiraRef {
    JiraRef { site: SITE.into(), key: "PROJ-1".into() }
}

async fn search_for(h: &H, asker: &str) -> JiraSearch {
    h.app.wf.search_jira_backlinks(&map(), Some(asker.into())).await.unwrap()
}

fn search_asks(h: &H, thread: &str) -> Vec<String> {
    h.sent()
        .into_iter()
        .filter(|s| s["threadId"] == thread)
        .filter_map(|s| s["message"].as_str().map(String::from))
        .filter(|m| m.contains("Jira search request"))
        .collect()
}

fn child(key: &str) -> Value {
    jira_issue(BASE, key, &format!("Child {key}"), "To Do", "new")
}

async fn answer_search(h: &H, thread: &str, request: &str, extra: Value) -> Value {
    let mut args = json!({"request": request, "ref": MAP_URL, "site": SITE});
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    h.wf(thread, "jira.answer", args).await
}

#[tokio::test]
async fn a_search_with_no_service_access_round_trips_through_the_asked_threads_connector() {
    let h = h_file();
    on_board(&h).await;

    let asked = search_for(&h, TICKET).await;
    assert_eq!((asked.verdict, asked.reason), (Verdict::Inaccessible, Some(Reason::Requested)), "{asked:?}");
    assert_eq!(asked.request.as_deref(), Some("js-1"));
    assert!(asked.detail.as_deref().unwrap().contains("asked PROJ-1 to search it"), "{asked:?}");
    let wakes = search_asks(&h, TICKET);
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert!(wakes[0].starts_with("[inspan reply from=inspan msg="), "{}", wakes[0]);
    for part in [
        "js-1",
        MAP_URL,
        SITE,
        asked.jql.as_str(),
        "wf.jira.answer",
        "issues: <",
        "isLast",
        "httpStatus",
        "noConnector",
    ] {
        assert!(wakes[0].contains(part), "the wake names {part}: {}", wakes[0]);
    }
    assert!(h.jira.calls().is_empty(), "no CLI runs for a site with no access");

    let read = read_for(&h, "PROJ-1", TICKET).await;
    assert_eq!(read.request.as_deref(), Some("jr-1"), "reading the map is a request of its own");
    assert_eq!(search_for(&h, TICKET).await.request.as_deref(), Some("js-1"), "one open search per map");
    assert_eq!(search_asks(&h, TICKET).len(), 1);

    let mut lower = child("PROJ-3");
    lower["key"] = json!("proj-3");
    let issues = json!([child("PROJ-3"), child("PROJ-2"), lower, child("PROJ-1")]);
    let code = format!(
        "async () => wf.jira.answer({{ request: \"js-1\", ref: \"{MAP_URL}\", site: \"{SITE}\", issues: {issues}, isLast: true }})"
    );
    let out = result(&h.exec_as(TICKET, &code).await);
    assert_eq!(out["status"], "accepted", "{out}");
    assert_eq!(out["search"]["verdict"], "complete", "{out}");
    let keys: Vec<&str> =
        out["search"]["candidates"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["PROJ-3", "PROJ-2"], "each candidate once, without the map");

    let held = search_for(&h, TICKET).await;
    assert_eq!((held.verdict, held.request.as_deref(), held.candidates.len()), (Verdict::Complete, None, 2));
    let peer = h.peer().wf.search_jira_backlinks(&map(), None).await.unwrap();
    assert_eq!(peer.verdict, Verdict::Complete, "another process on the store gets the answer");
    assert_eq!(pending(&h), ["jr-1"], "the read request stays open");
    let map_issue = jira_issue(BASE, "PROJ-1", "Map: demo", "To Do", "new");
    let read_answer =
        h.wf(TICKET, "jira.answer", json!({"request": "jr-1", "ref": "PROJ-1", "site": SITE, "issue": map_issue}));
    assert_eq!(read_answer.await["status"], "accepted");
    assert_eq!(search_for(&h, TICKET).await.candidates.len(), 2, "a read answer leaves the search answer alone");
}

#[tokio::test]
async fn a_truncated_capped_or_refused_search_answer_is_never_complete() {
    let h = h_file();
    on_board(&h).await;
    search_for(&h, TICKET).await;
    let verdict = |v: &Value| {
        (v["search"]["verdict"].as_str().map(String::from), v["search"]["reason"].as_str().map(String::from))
    };

    let paged = answer_search(&h, TICKET, "js-1", json!({"issues": [child("PROJ-2")], "isLast": false})).await;
    assert_eq!(verdict(&paged), (Some("partial".into()), None), "{paged}");
    assert_eq!(paged["search"]["gaps"], json!([{"field": "candidates", "why": "truncated"}]));
    assert_eq!(paged["search"]["candidates"][0]["key"], "PROJ-2");

    h.clock.advance_minutes(6);
    let stale = search_for(&h, TICKET).await;
    assert_eq!(
        (stale.verdict, stale.reason, stale.request.as_deref()),
        (Verdict::Stale, Some(Reason::Requested), Some("js-2"))
    );
    assert_eq!((stale.age_secs, stale.candidates.len()), (Some(360), 1), "the last answer is served as stale");
    let failed = answer_search(&h, TICKET, "js-2", json!({"error": "failed"})).await;
    assert_eq!(verdict(&failed), (Some("stale".into()), Some("unreachable".into())), "{failed}");

    h.clock.advance_minutes(6);
    search_for(&h, TICKET).await;
    let many: Vec<Value> = (2..=MAX_CANDIDATES + 2).map(|n| child(&format!("PROJ-{n}"))).collect();
    let capped = answer_search(&h, TICKET, "js-3", json!({"issues": many, "isLast": true})).await;
    assert_eq!(verdict(&capped), (Some("partial".into()), None), "{capped}");
    assert_eq!(capped["search"]["candidates"].as_array().unwrap().len(), MAX_CANDIDATES);

    for (n, extra, want) in [
        (4, json!({"httpStatus": 403}), ("inaccessible", "denied")),
        (5, json!({"httpStatus": 400}), ("inaccessible", "missing")),
        (6, json!({"httpStatus": 503}), ("inaccessible", "unreachable")),
        (7, json!({"error": "noConnector"}), ("inaccessible", "noAccess")),
    ] {
        h.clock.advance_minutes(6);
        h.app.store.jira_answer_drop(JiraKind::Search, SITE, "PROJ-1").unwrap();
        assert_eq!(search_for(&h, TICKET).await.request, Some(format!("js-{n}")));
        let out = answer_search(&h, TICKET, &format!("js-{n}"), extra.clone()).await;
        assert_eq!(verdict(&out), (Some(want.0.into()), Some(want.1.into())), "{extra}: {out}");
        assert_eq!(out["search"]["candidates"], json!([]), "{out}");
    }

    let read = json!([child("PROJ-2"), child("PROJ-3")]);
    for (n, failed, want, kept) in [
        (8, json!({"httpStatus": 503}), ("partial", "unreachable"), 2),
        (9, json!({"error": "failed"}), ("partial", "unreachable"), 2),
        (10, json!({"httpStatus": 404}), ("partial", "missing"), 2),
        (11, json!({"httpStatus": 401}), ("inaccessible", "denied"), 0),
        (12, json!({"httpStatus": 403}), ("inaccessible", "denied"), 0),
    ] {
        h.clock.advance_minutes(6);
        assert_eq!(search_for(&h, TICKET).await.request, Some(format!("js-{n}")));
        let mut extra = json!({"issues": read, "isLast": false});
        extra.as_object_mut().unwrap().extend(failed.as_object().unwrap().clone());
        let out = answer_search(&h, TICKET, &format!("js-{n}"), extra.clone()).await;
        assert_eq!(verdict(&out), (Some(want.0.into()), Some(want.1.into())), "{extra}: {out}");
        assert_eq!(out["search"]["candidates"].as_array().unwrap().len(), kept, "{out}");
        if kept > 0 {
            assert_eq!(out["search"]["gaps"], json!([{"field": "candidates", "why": "truncated"}]), "{out}");
            assert!(out["search"]["detail"].as_str().unwrap().ends_with("on a later page"), "{out}");
        }
    }
    h.clock.advance_minutes(6);
    search_for(&h, TICKET).await;
    let first = answer_search(&h, TICKET, "js-13", json!({"issues": [], "isLast": false, "httpStatus": 503})).await;
    assert_eq!(verdict(&first), (Some("inaccessible".into()), Some("unreachable".into())), "{first}");
}

#[tokio::test]
async fn a_search_answer_off_its_site_project_or_request_is_refused() {
    let h = h_file();
    on_board(&h).await;
    search_for(&h, TICKET).await;
    read_for(&h, "PROJ-7", TICKET).await;
    let issues = |list: Value| json!({"issues": list, "isLast": true});

    let foreign = answer_search(&h, TICKET, "js-1", issues(json!([child("PROJ-2"), child("OTHER-3")]))).await;
    assert_eq!(foreign["reason"], "wrongProject", "{foreign}");
    let root = jira_issue("https://jira.acme.example", "PROJ-2", "Root", "To Do", "new");
    assert_eq!(answer_search(&h, TICKET, "js-1", issues(json!([root]))).await["reason"], "wrongSite");
    let mut crossed = child("PROJ-2");
    crossed["self"] = json!(format!("{BASE}/rest/api/2/issue/PROJ-9"));
    assert_eq!(answer_search(&h, TICKET, "js-1", issues(json!([crossed]))).await["reason"], "wrongRef");
    let other_map = h
        .wf(
            TICKET,
            "jira.answer",
            json!({"request": "js-1", "ref": "PROJ-7", "site": SITE, "issues": [], "isLast": true}),
        )
        .await;
    assert_eq!(other_map["reason"], "wrongRef", "{other_map}");
    let other_site = h
        .wf(
            TICKET,
            "jira.answer",
            json!({"request": "js-1", "ref": MAP_URL, "site": "jira.acme.example", "issues": [], "isLast": true}),
        )
        .await;
    assert_eq!(other_site["reason"], "wrongSite", "{other_site}");

    assert_eq!(answer_search(&h, TICKET, "js-1", json!({"issues": []})).await["reason"], "malformed");
    assert_eq!(
        answer_search(&h, TICKET, "js-1", json!({"httpStatus": 403, "isLast": true})).await["reason"],
        "malformed"
    );
    assert_eq!(answer_search(&h, TICKET, "js-1", issues(json!([{"fields": {}}]))).await["reason"], "malformed");
    for both in [
        json!({"issues": [child("PROJ-2")], "isLast": true, "httpStatus": 503}),
        json!({"issues": [child("PROJ-2")], "httpStatus": 503}),
        json!({"issues": [child("PROJ-2")], "isLast": false, "error": "noConnector"}),
        json!({"httpStatus": 503, "error": "failed"}),
        json!({"isLast": false, "error": "failed"}),
    ] {
        assert_eq!(answer_search(&h, TICKET, "js-1", both.clone()).await["reason"], "malformed", "{both}");
    }
    let big = json!([{"key": "PROJ-2", "fields": {"summary": "x".repeat(MAX_ANSWER)}}]);
    assert_eq!(answer_search(&h, TICKET, "js-1", issues(big)).await["reason"], "tooLarge");
    assert_eq!(answer_search(&h, WORKER, "js-1", issues(json!([]))).await["reason"], "notAsked");
    let crossed_kind = answer_search(&h, TICKET, "jr-1", issues(json!([]))).await;
    assert_eq!(crossed_kind["reason"], "malformed", "a read request takes no issues: {crossed_kind}");
    let read_as_search = answer(&h, TICKET, "js-1", json!({"issue": done_issue()})).await;
    assert_eq!(read_as_search["reason"], "malformed", "a search request takes no issue: {read_as_search}");
    let paged_search =
        answer_search(&h, TICKET, "js-1", json!({"issues": [], "isLast": true, "truncated": ["summary"]}));
    assert_eq!(paged_search.await["reason"], "malformed");
    assert_eq!(answer_search(&h, TICKET, "js-9", issues(json!([]))).await["reason"], "unknownRequest");
    let unknown =
        h.wf_err(TICKET, "jira.answer", json!({"request": "js-1", "ref": MAP_URL, "site": SITE, "token": "x"}));
    assert!(unknown.await.contains("unknown field"));

    let waiting = search_for(&h, TICKET).await;
    assert_eq!((waiting.verdict, waiting.request.as_deref()), (Verdict::Inaccessible, Some("js-1")));
    assert_eq!(pending(&h), ["jr-1", "js-1"], "a refusal applies nothing");
    let ok = answer_search(&h, TICKET, "js-1", issues(json!([child("PROJ-2")]))).await;
    assert_eq!(ok["status"], "accepted", "{ok}");
}

#[tokio::test]
async fn a_restart_resends_an_open_search_and_a_cli_without_a_token_asks_the_connector() {
    let mut h = h_file();
    on_board(&h).await;
    search_for(&h, TICKET).await;
    h.tick(1).await;
    h.reopen();
    let actions = h.tick(2).await;
    assert!(actions.contains(&format!("re-sent Jira search request js-1 to {TICKET}")), "{actions:?}");
    let wakes = search_asks(&h, TICKET);
    assert_eq!(wakes.len(), 2, "{wakes:?}");
    assert!(wakes[1].contains("inspan restarted, and this Jira search request still waits on you"), "{}", wakes[1]);

    let config = Config::from_value(json!({ "trackers": {
        "jira": { "PROJ": { "project": "p-widgets", "site": SITE } },
        "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
    }}))
    .unwrap();
    let h = H::build(Vec::new(), config);
    on_board(&h).await;
    h.jira.answer_page(SITE, None, Fetched::Failed(NO_TOKEN));
    let tokenless = search_for(&h, TICKET).await;
    assert_eq!((tokenless.reason, tokenless.request.as_deref()), (Some(Reason::Requested), Some("js-1")));
    assert!(tokenless.detail.unwrap().contains(NO_TOKEN));
    h.jira.forget_page_answers(SITE);
    let by_cli = search_for(&h, TICKET).await;
    assert_eq!((by_cli.verdict, by_cli.request.as_deref()), (Verdict::Complete, None), "{by_cli:?}");
    assert!(pending(&h).is_empty(), "a search the CLI answers retires the connector's request");
    h.jira.set_bound(SITE, Bound::Elsewhere(Some("jira.acme.example".into())));
    let wrong = search_for(&h, TICKET).await;
    assert_eq!(
        (wrong.reason, wrong.request),
        (Some(Reason::WrongSite), None),
        "a config for another server asks no one"
    );
}

async fn cloud_search(h: &H, site: &str, map: &str) -> JiraSearch {
    let map = JiraRef { site: site.into(), key: map.into() };
    h.app.wf.search_jira_backlinks(&map, Some(TICKET.into())).await.unwrap()
}

#[tokio::test]
async fn an_empty_cloud_search_is_complete_only_with_the_sites_cloud_id() {
    let h = two_clouds();
    on_board(&h).await;
    assert_eq!(cloud_search(&h, CLOUD, "ACME-1").await.request.as_deref(), Some("js-1"));
    assert_eq!(cloud_search(&h, CLOUD_EU, "ACME-1").await.request.as_deref(), Some("js-2"));
    let wakes = search_asks(&h, TICKET);
    assert!(wakes[0].contains("cloudId"), "a Cloud site's search wake asks for its cloud id: {}", wakes[0]);
    let empty = json!({"issues": [], "isLast": true});

    let mut crossed = empty.clone();
    crossed["cloudId"] = json!(CLOUD_EU_ID);
    let crossed = answer_on(&h, "js-1", CLOUD, "ACME-1", crossed).await;
    assert_eq!(refusal(&crossed), (Some("refused"), Some("wrongSite")), "{crossed}");

    let unshown = answer_on(&h, "js-1", CLOUD, "ACME-1", empty.clone()).await;
    assert_eq!(unshown["status"], "accepted", "{unshown}");
    assert_eq!(unshown["search"]["verdict"], "partial", "an empty Cloud search with no site evidence: {unshown}");
    assert_eq!(unshown["search"]["gaps"], json!([{"field": "candidates", "why": "truncated"}]));
    assert!(unshown["search"]["detail"].as_str().unwrap().contains("gave no cloudId"), "{unshown}");
    assert_ne!(cloud_search(&h, CLOUD, "ACME-1").await.verdict, Verdict::Complete);

    let mut shown = empty.clone();
    shown["cloudId"] = json!(CLOUD_EU_ID);
    let shown = answer_on(&h, "js-2", CLOUD_EU, "ACME-1", shown).await;
    assert_eq!(shown["search"]["verdict"], "complete", "{shown}");
    assert_eq!(cloud_search(&h, CLOUD_EU, "ACME-1").await.verdict, Verdict::Complete);

    assert_eq!(cloud_search(&h, CLOUD, "ACME-2").await.request.as_deref(), Some("js-3"));
    let theirs = json!({"issues": [gateway_issue(CLOUD_EU_ID, "ACME-4")], "isLast": true});
    let theirs = answer_on(&h, "js-3", CLOUD, "ACME-2", theirs).await;
    assert_eq!(refusal(&theirs), (Some("refused"), Some("wrongSite")), "{theirs}");
    assert!(theirs["detail"].as_str().unwrap().contains("ACME-4's self link"), "{theirs}");
    let ours = json!({"issues": [gateway_issue(CLOUD_ID, "ACME-4")], "isLast": true});
    let ours = answer_on(&h, "js-3", CLOUD, "ACME-2", ours).await;
    assert_eq!(ours["search"]["verdict"], "complete", "{ours}");
    assert_eq!(ours["search"]["candidates"][0]["key"], "ACME-4");
}

#[tokio::test]
async fn an_empty_search_on_a_site_that_is_not_jira_cloud_stays_complete() {
    let h = h_file();
    on_board(&h).await;
    search_for(&h, TICKET).await;
    assert!(!search_asks(&h, TICKET)[0].contains("cloudId"));
    let out = answer_search(&h, TICKET, "js-1", json!({"issues": [], "isLast": true})).await;
    assert_eq!(out["search"]["verdict"], "complete", "{out}");
    assert!(h.jira.tenant_calls().is_empty());
}

#[tokio::test]
async fn a_related_issue_from_another_cloud_tenant_is_refused() {
    let h = two_clouds();
    on_board(&h).await;
    read_for(&h, "ACME-6", TICKET).await;
    let mut issue = done_issue_on(CLOUD);
    issue["fields"]["parent"] = gateway_issue(CLOUD_EU_ID, "ACME-1");
    let out = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": issue})).await;
    assert_eq!(refusal(&out), (Some("refused"), Some("wrongSite")), "{out}");
    assert!(out["detail"].as_str().unwrap().contains("ACME-1's self link"), "{out}");
    let mut issue = done_issue_on(CLOUD);
    issue["fields"]["issuelinks"] =
        json!([{"type": {"name": "Relates"}, "outwardIssue": gateway_issue(CLOUD_EU_ID, "ACME-2")}]);
    let out = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": issue})).await;
    assert_eq!(refusal(&out), (Some("refused"), Some("wrongSite")), "{out}");
    let mut issue = done_issue_on(CLOUD);
    issue["fields"]["subtasks"] = json!([gateway_issue(CLOUD_ID, "ACME-8")]);
    let out = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": issue})).await;
    assert_eq!(out["read"]["verdict"], "complete", "related issues from the site's own tenant pass: {out}");
}

#[tokio::test]
async fn a_cloud_search_that_finds_only_the_map_needs_site_evidence() {
    let h = two_clouds();
    on_board(&h).await;
    cloud_search(&h, CLOUD, "ACME-1").await;
    cloud_search(&h, CLOUD, "ACME-2").await;
    let mut bare = done_issue_at(CLOUD, "ACME-1");
    bare.as_object_mut().unwrap().remove("self");
    let unshown = answer_on(&h, "js-1", CLOUD, "ACME-1", json!({"issues": [bare], "isLast": true})).await;
    assert_eq!(unshown["search"]["verdict"], "partial", "{unshown}");
    let shown =
        answer_on(&h, "js-2", CLOUD, "ACME-2", json!({"issues": [done_issue_at(CLOUD, "ACME-2")], "isLast": true}))
            .await;
    assert_eq!(shown["search"]["verdict"], "complete", "a self link on the site is site evidence: {shown}");
    assert!(h.jira.tenant_calls().is_empty());
}

#[tokio::test]
async fn a_cloud_id_given_as_the_site_url_counts_without_a_lookup() {
    let h = two_clouds();
    on_board(&h).await;
    cloud_search(&h, CLOUD, "ACME-1").await;
    let other = answer_on(
        &h,
        "js-1",
        CLOUD,
        "ACME-1",
        json!({"issues": [], "isLast": true, "cloudId": "https://acme-eu.atlassian.net"}),
    )
    .await;
    assert_eq!(refusal(&other), (Some("refused"), Some("wrongSite")), "{other}");
    let own = answer_on(
        &h,
        "js-1",
        CLOUD,
        "ACME-1",
        json!({"issues": [], "isLast": true, "cloudId": "https://acme.atlassian.net/"}),
    )
    .await;
    assert_eq!(own["search"]["verdict"], "complete", "{own}");
    assert!(h.jira.tenant_calls().is_empty());
}

#[tokio::test]
async fn a_site_is_bound_once_and_a_later_lookup_never_changes_it() {
    let h = two_clouds();
    on_board(&h).await;
    read_for(&h, "ACME-6", TICKET).await;
    let taken = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": gateway_issue(CLOUD_ID, "ACME-6")})).await;
    assert_eq!(taken["read"]["verdict"], "complete", "{taken}");

    let moved = "1b1b0000-0000-4000-8000-00000000000d";
    h.jira.put_tenant(CLOUD, Some(moved));
    h.clock.advance_minutes(3 * 24 * 60);
    read_for(&h, "ACME-7", TICKET).await;
    let request = h.app.store.jira_requests().unwrap().into_iter().find(|r| r.key == "ACME-7").unwrap().id;
    let other = answer_on(&h, &request, CLOUD, "ACME-7", json!({"issue": gateway_issue(moved, "ACME-7")})).await;
    assert_eq!(refusal(&other), (Some("refused"), Some("wrongSite")), "{other}");
    let ours = answer_on(&h, &request, CLOUD, "ACME-7", json!({"issue": gateway_issue(CLOUD_ID, "ACME-7")})).await;
    assert_eq!(ours["read"]["verdict"], "complete", "{ours}");
    assert_eq!(h.app.store.jira_cloud_id(CLOUD).unwrap().as_deref(), Some(CLOUD_ID));
    assert_eq!(h.jira.tenant_calls(), [CLOUD], "a bound site is never looked up again");
}

#[tokio::test]
async fn a_gateway_link_whose_tenant_segment_is_a_host_is_no_cloud_id() {
    let h = two_clouds();
    on_board(&h).await;
    cloud_search(&h, CLOUD, "ACME-1").await;
    let mut map = done_issue_at(CLOUD, "ACME-1");
    map["self"] = json!("https://api.atlassian.com/ex/jira/acme.atlassian.net/rest/api/3/issue/10001");
    let out = answer_on(&h, "js-1", CLOUD, "ACME-1", json!({"issues": [map], "isLast": true})).await;
    assert_eq!(refusal(&out), (Some("refused"), Some("wrongSite")), "{out}");
}

#[tokio::test]
async fn a_related_issue_on_another_site_is_refused() {
    let h = two_clouds();
    on_board(&h).await;
    read_for(&h, "ACME-6", TICKET).await;
    let mut issue = done_issue_on(CLOUD);
    issue["fields"]["parent"] = done_issue_at(CLOUD_EU, "ACME-1");
    let out = answer_on(&h, "jr-1", CLOUD, "ACME-6", json!({"issue": issue})).await;
    assert_eq!(refusal(&out), (Some("refused"), Some("wrongSite")), "{out}");
    assert!(out["detail"].as_str().unwrap().contains("for ACME-1"), "{out}");
}
