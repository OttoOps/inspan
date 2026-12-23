use crate::common::*;
use inspan::board::{jira_origin, jira_site};
use inspan::config::Config;
use inspan::fake::{jira_issue, project};
use inspan::jira::{
    Bound, Fetched, GapKind, JiraRead, JiraRef, MAX_DESCRIPTION, MAX_RELATED, Reason, Resolved, Snapshot, Verdict,
    resolve,
};
use inspan::jira_search::{Backlinks, JiraSearch, MAX_CANDIDATES, MAX_SEARCH_PAGES, SEARCH_PAGE};
use serde_json::{Value, json};

const SITE: &str = "jira.acme.example/jira";
const BASE: &str = "https://jira.acme.example/jira";

fn config(trackers: Value) -> Config {
    Config::from_value(json!({ "trackers": trackers })).unwrap()
}

fn acme() -> Value {
    json!({
        "jira": { "PROJ": { "project": "p-widgets", "site": SITE }, "OPS": "p-ops" },
        "hosts": { "jira.acme.example": "p-ops" },
        "sites": { SITE: { "cli": "jira-acme", "config": "~/.config/.jira/acme.yml" } }
    })
}

fn acme_h() -> H {
    H::build(Vec::new(), config(acme()))
}

fn related(key: &str, summary: &str, status: &str, category: &str) -> Value {
    json!({ "key": key, "fields": { "summary": summary, "status": { "name": status, "statusCategory": { "key": category } } } })
}

fn full_issue() -> Value {
    let mut issue = jira_issue(BASE, "PROJ-7", "Map: checkout rewrite", "In Progress", "indeterminate");
    issue["fields"]["description"] = json!("Part of [PROJ-1|https://jira.acme.example/jira/browse/PROJ-1]");
    issue["fields"]["parent"] = related("PROJ-1", "Checkout", "In Progress", "indeterminate");
    issue["fields"]["subtasks"] = json!([related("PROJ-8", "Cart API", "Done", "done")]);
    issue["fields"]["issuelinks"] = json!([
        { "type": { "name": "Blocks", "inward": "is blocked by", "outward": "blocks" },
          "inwardIssue": related("PROJ-3", "Schema", "To Do", "new") },
        { "type": { "name": "Relates", "inward": "relates to", "outward": "relates to" },
          "outwardIssue": related("OTHER-4", "Docs", "Done", "done") }
    ]);
    issue
}

async fn read(h: &H, raw: &str) -> JiraRead {
    h.app.wf.read_jira(raw).await.unwrap()
}

fn json_of(r: &JiraRead) -> Value {
    serde_json::to_value(r).unwrap()
}

#[test]
fn trackers_map_jira_keys_to_sites_and_sites_to_their_cli() {
    let c = config(json!({
        "jira": { "PROJ": { "project": "p-widgets", "site": "JIRA.Acme.Example/jira/" }, "OPS": "p-ops", "DOCS": { "site": SITE } },
        "sites": { "Jira.Acme.Example:443/jira": {}, "jira.acme.example:8443": { "cli": "jira-8443" } }
    }));
    assert_eq!(c.trackers.jira_project("proj"), Some(("PROJ", "p-widgets")));
    assert_eq!(c.trackers.jira_project("DOCS"), None);
    assert_eq!(c.trackers.jira_key("docs").unwrap().1.site().as_deref(), Some(SITE));
    assert_eq!(c.trackers.site_access(SITE).unwrap().cli(), "jira");
    assert_eq!(c.trackers.site_access("jira.acme.example:8443").unwrap().cli(), "jira-8443");
    assert_eq!(jira_site("https://Jira.acme.example:443/jira/").as_deref(), Some(SITE));
    assert_eq!(jira_site("http://jira.acme.example:80/jira").as_deref(), Some("http://jira.acme.example/jira"));
    assert_eq!(jira_site("HTTP://jira.acme.example:8080/jira").as_deref(), Some("http://jira.acme.example:8080/jira"));
    assert_eq!(jira_origin(SITE).as_deref(), Some(BASE));
    assert_eq!(jira_origin("jira.acme.example:80/jira").as_deref(), Some("https://jira.acme.example:80/jira"));
    assert_eq!(
        jira_origin("http://jira.acme.example:8080/jira").as_deref(),
        Some("http://jira.acme.example:8080/jira")
    );
    assert!(c.trackers.site_access("jira.acme.example").is_none());
    let both = config(json!({ "sites": { "http://jira.acme.example:8080": {}, "jira.acme.example:8080": {} } }));
    assert_eq!(both.trackers.sites.len(), 2, "http and https on one port are two sites");
    assert_eq!(
        c.trackers.launch_view(),
        json!({ "jira": { "OPS": "p-ops", "PROJ": "p-widgets" }, "jiraSites": { "PROJ": SITE }, "hosts": {} })
    );
    assert_eq!(c.trackers.jira_project_on("PROJ", None), Some(("PROJ", "p-widgets")));
    assert_eq!(c.trackers.jira_project_on("PROJ", Some(SITE)), Some(("PROJ", "p-widgets")));
    assert_eq!(c.trackers.jira_project_on("PROJ", Some("jira.acme.example")), None);
    assert_eq!(c.trackers.jira_project_on("OPS", Some("jira.other.example")), Some(("OPS", "p-ops")));

    for (bad, needle) in [
        (json!({"jira": {"PROJ": {}}}), "must set project, site or both"),
        (json!({"jira": {"PROJ": {"project": " "}}}), "jira.PROJ.project must name a T3 project"),
        (json!({"jira": {"PROJ": {"site": "ftp://jira.acme.example"}}}), "jira.PROJ.site"),
        (json!({"jira": {"PROJ": {"project": "p", "token": "x"}}}), "a T3 project id or title, or an object"),
        (json!({"sites": {"ftp://jira.acme.example": {}}}), "must be a Jira site"),
        (json!({"sites": {"jira.acme.example/a b": {}}}), "must be a Jira site"),
        (json!({"sites": {"jira.acme.example/jira": {}, "https://jira.acme.example:443/jira": {}}}), "same Jira site"),
        (json!({"sites": {"jira.acme.example/jira": {}, "JIRA.acme.example/jira/": {}}}), "same Jira site"),
        (
            json!({"sites": {"http://jira.acme.example/jira": {}, "http://jira.acme.example:80/jira": {}}}),
            "same Jira site",
        ),
        (json!({"sites": {SITE: {"cli": " "}}}), "must name the CLI"),
        (json!({"sites": {SITE: {"config": ""}}}), "must name the CLI's config file"),
        (json!({"sites": {SITE: {"token": "x"}}}), "unknown field"),
    ] {
        let err = format!("{:#}", Config::from_value(json!({ "trackers": bad.clone() })).unwrap_err());
        assert!(err.contains(needle), "{bad}: expected {needle:?} in {err:?}");
    }
}

#[tokio::test]
async fn a_bare_key_and_a_context_path_browse_url_both_return_the_full_read() {
    let h = acme_h();
    h.jira.put(SITE, full_issue());

    let bare = read(&h, "PROJ-7").await;
    assert_eq!(bare.verdict, Verdict::Complete, "{}", json_of(&bare));
    assert_eq!(
        json_of(&bare),
        json!({
            "site": SITE, "key": "PROJ-7", "url": "https://jira.acme.example/jira/browse/PROJ-7",
            "verdict": "complete", "fetchedAt": T0,
            "ticket": {
                "summary": "Map: checkout rewrite",
                "description": "Part of [PROJ-1|https://jira.acme.example/jira/browse/PROJ-1]", "format": "wiki",
                "status": { "name": "In Progress", "category": "indeterminate" },
                "parent": { "key": "PROJ-1", "url": "https://jira.acme.example/jira/browse/PROJ-1", "summary": "Checkout",
                            "status": { "name": "In Progress", "category": "indeterminate" } },
                "subtasks": [{ "key": "PROJ-8", "url": "https://jira.acme.example/jira/browse/PROJ-8", "summary": "Cart API",
                               "status": { "name": "Done", "category": "done" } }],
                "links": [
                    { "kind": "Blocks", "direction": "inward", "label": "is blocked by",
                      "issue": { "key": "PROJ-3", "url": "https://jira.acme.example/jira/browse/PROJ-3", "summary": "Schema",
                                 "status": { "name": "To Do", "category": "new" } } },
                    { "kind": "Relates", "direction": "outward", "label": "relates to",
                      "issue": { "key": "OTHER-4", "url": "https://jira.acme.example/jira/browse/OTHER-4", "summary": "Docs",
                                 "status": { "name": "Done", "category": "done" } } }
                ]
            }
        })
    );
    assert!(!bare.done());

    let url = read(&h, "https://jira.acme.example/jira/browse/proj-7?focusedCommentId=9").await;
    assert_eq!(url.verdict, Verdict::Complete);
    assert_eq!(url.url.as_deref(), Some("https://jira.acme.example/jira/browse/PROJ-7"));
    assert_eq!(url.ticket, bare.ticket);

    let calls = h.jira.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    for call in &calls {
        assert!(call.starts_with("jira.acme.example/jira PROJ-7 via jira-acme --config "), "{call}");
        assert!(call.ends_with(".config/.jira/acme.yml") && !call.contains('~'), "{call}");
    }
}

#[tokio::test]
async fn a_launched_browse_url_keeps_its_context_path_for_later_reads() {
    let h = acme_h();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.jira.put(SITE, full_issue());

    let out = h.exec("async () => wf.launchTicket({ issue: 'https://jira.acme.example/jira/browse/PROJ-7' })").await;
    assert_eq!(result(&out)["projectId"], "p-widgets", "{}", out.text);
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let call = msg.lines().find(|line| line.starts_with("async () =>")).unwrap();
    h.exec_as("launch:1", call).await;
    let stored = h.app.store.link_get("launch:1").unwrap().unwrap().identity.issue.unwrap();
    assert_eq!(stored, "https://jira.acme.example/jira/browse/PROJ-7");

    let again = read(&h, &stored).await;
    assert_eq!((again.verdict, again.site.as_deref()), (Verdict::Complete, Some(SITE)));
    assert_eq!(again.url.as_deref(), Some(stored.as_str()));
}

#[test]
fn equivalent_refs_on_one_site_share_an_identity_and_other_sites_stay_distinct() {
    let trackers = config(acme()).trackers;
    let id = |raw: &str| match resolve(raw, &trackers).unwrap() {
        Resolved::Found(t) => t.id,
        other => panic!("{raw}: {other:?}"),
    };
    let proj7 = JiraRef { site: SITE.into(), key: "PROJ-7".into() };
    for same in [
        "PROJ-7",
        "proj-7",
        "https://jira.acme.example/jira/browse/PROJ-7",
        "https://JIRA.ACME.EXAMPLE/jira/browse/proj-7/",
        "https://jira.acme.example/jira/browse/PROJ-7#comment",
        "https://jira.acme.example:443/jira/browse/PROJ-7",
    ] {
        assert_eq!(id(same), proj7, "{same}");
    }
    let others = [
        ("https://jira.acme.example/browse/PROJ-7", "jira.acme.example"),
        ("https://jira.acme.example/Jira/browse/PROJ-7", "jira.acme.example/Jira"),
        ("https://jira.acme.example:8443/jira/browse/PROJ-7", "jira.acme.example:8443/jira"),
        ("http://jira.acme.example/jira/browse/PROJ-7", "http://jira.acme.example/jira"),
        ("https://jira.acme.example:80/jira/browse/PROJ-7", "jira.acme.example:80/jira"),
        ("http://jira.acme.example:8443/jira/browse/PROJ-7", "http://jira.acme.example:8443/jira"),
        ("https://jira.other.example/jira/browse/PROJ-7", "jira.other.example/jira"),
    ];
    let mut distinct = std::collections::BTreeSet::from([proj7]);
    for (raw, site) in others {
        let other = id(raw);
        assert_eq!((other.site.as_str(), other.key.as_str()), (site, "PROJ-7"), "{raw}");
        assert!(distinct.insert(other), "{raw} collided");
    }
    assert_eq!(id("jira.acme.example/PROJ-7"), id("https://jira.acme.example/browse/PROJ-7"));
    assert!(resolve("acme/widgets#4", &trackers).is_err());
}

#[tokio::test]
async fn an_unmapped_key_fails_without_reading_any_project() {
    let h = acme_h();
    h.jira.put(SITE, jira_issue(BASE, "OPS-3", "Ops work", "Done", "done"));
    h.jira.put(SITE, jira_issue(BASE, "DEMO-3", "Demo work", "Done", "done"));

    let unmapped = read(&h, "DEMO-3").await;
    assert_eq!(
        (unmapped.verdict, unmapped.reason, unmapped.site.as_deref(), unmapped.url.as_deref()),
        (Verdict::Inaccessible, Some(Reason::Unmapped), None, None)
    );
    assert!(unmapped.detail.as_deref().unwrap().contains("no trackers.jira entry maps DEMO"), "{unmapped:?}");

    let no_site = read(&h, "OPS-3").await;
    assert_eq!((no_site.verdict, no_site.reason), (Verdict::Inaccessible, Some(Reason::Unmapped)));
    assert!(no_site.detail.as_deref().unwrap().contains("trackers.jira.OPS names no site"), "{no_site:?}");

    let elsewhere = read(&h, "https://jira.other.example/browse/PROJ-7").await;
    assert_eq!((elsewhere.verdict, elsewhere.reason), (Verdict::Inaccessible, Some(Reason::NoAccess)));
    assert_eq!(elsewhere.site.as_deref(), Some("jira.other.example"));

    for r in [&unmapped, &no_site, &elsewhere] {
        assert!(r.ticket.is_none() && !r.done(), "{r:?}");
    }
    assert!(h.jira.calls().is_empty(), "{:?}", h.jira.calls());
    assert!(h.app.wf.read_jira("acme/widgets#4").await.is_err());
}

#[tokio::test]
async fn a_denied_read_is_inaccessible_and_drops_what_it_knew() {
    let h = acme_h();
    h.jira.put(SITE, full_issue());
    assert_eq!(read(&h, "PROJ-7").await.verdict, Verdict::Complete);

    h.jira.answer(SITE, "PROJ-7", Fetched::Status(403));
    let denied = read(&h, "PROJ-7").await;
    assert_eq!((denied.verdict, denied.reason), (Verdict::Inaccessible, Some(Reason::Denied)));
    assert!(denied.ticket.is_none() && !denied.done());

    h.jira.answer(SITE, "PROJ-9", Fetched::Status(401));
    assert_eq!(read(&h, "PROJ-9").await.reason, Some(Reason::Denied));
    let missing = read(&h, "PROJ-404").await;
    assert_eq!((missing.verdict, missing.reason), (Verdict::Inaccessible, Some(Reason::Missing)));

    h.jira.set_down(SITE, true);
    let down = read(&h, "PROJ-7").await;
    assert_eq!((down.verdict, down.reason), (Verdict::Inaccessible, Some(Reason::Unreachable)));
    assert!(down.ticket.is_none(), "a denied read must not come back from the cache: {down:?}");
}

#[tokio::test]
async fn a_truncated_answer_or_an_oversized_ticket_reads_as_partial() {
    let h = acme_h();
    h.jira.answer(SITE, "PROJ-7", Fetched::Cut);
    let cut = read(&h, "PROJ-7").await;
    assert_eq!(cut.verdict, Verdict::Partial);
    assert_eq!(json_of(&cut)["gaps"], json!([{ "field": "response", "why": "truncated" }]));
    assert!(cut.ticket.is_none() && !cut.done());

    let mut big = jira_issue(BASE, "PROJ-7", "Big", "Done", "done");
    big["fields"]["description"] = json!("x".repeat(MAX_DESCRIPTION + 10));
    let subtasks: Vec<Value> =
        (1..=MAX_RELATED as u64 + 1).map(|n| related(&format!("PROJ-{}", 100 + n), "Sub", "Done", "done")).collect();
    big["fields"]["subtasks"] = json!(subtasks);
    h.jira.put(SITE, big);
    let partial = read(&h, "PROJ-7").await;
    assert_eq!(partial.verdict, Verdict::Partial);
    let truncated: Vec<&str> = partial.gaps.iter().filter(|g| g.why == GapKind::Truncated).map(|g| g.field).collect();
    assert_eq!(truncated, ["description", "subtasks"]);
    let ticket = partial.ticket.as_ref().unwrap();
    assert_eq!((ticket.description.as_ref().unwrap().len(), ticket.subtasks.len()), (MAX_DESCRIPTION, MAX_RELATED));
    assert_eq!(ticket.status.as_ref().unwrap().category.as_deref(), Some("done"));
    assert!(!partial.done(), "a partial read never reads as done");

    let mut bare = jira_issue(BASE, "PROJ-7", "Bare", "Done", "done");
    let fields = bare["fields"].as_object_mut().unwrap();
    fields.remove("status");
    fields.remove("issuelinks");
    h.jira.put(SITE, bare);
    let thin = read(&h, "PROJ-7").await;
    assert_eq!(thin.verdict, Verdict::Partial);
    assert_eq!(
        json_of(&thin)["gaps"],
        json!([{ "field": "status", "why": "absent" }, { "field": "links", "why": "absent" }])
    );
}

#[tokio::test]
async fn a_lost_connection_serves_the_last_read_as_stale_until_it_reconnects() {
    let h = acme_h();
    h.jira.put(SITE, jira_issue(BASE, "PROJ-7", "Ship it", "Done", "done"));
    let fresh = read(&h, "PROJ-7").await;
    assert!(fresh.done(), "{fresh:?}");

    h.jira.set_down(SITE, true);
    h.clock.advance_minutes(5);
    let stale = read(&h, "PROJ-7").await;
    assert_eq!((stale.verdict, stale.reason), (Verdict::Stale, Some(Reason::Unreachable)));
    assert_eq!((stale.fetched_at.as_deref(), stale.age_secs), (Some(T0), Some(300)));
    assert_eq!(stale.ticket, fresh.ticket);
    assert!(!stale.done(), "a stale read never reads as done");
    let detail = stale.detail.as_deref().unwrap();
    assert!(detail.contains("could not reach the Jira server"), "{detail}");

    let never_read = read(&h, "PROJ-8").await;
    assert_eq!((never_read.verdict, never_read.reason), (Verdict::Inaccessible, Some(Reason::Unreachable)));

    h.jira.set_down(SITE, false);
    let back = read(&h, "PROJ-7").await;
    assert_eq!((back.verdict, back.fetched_at.as_deref()), (Verdict::Complete, Some(at(5).as_str())));
}

#[tokio::test]
async fn a_changed_site_access_never_serves_the_old_access_read() {
    let h = acme_h();
    h.jira.put(SITE, full_issue());
    let first = Bound::To(Snapshot::new("six", Some("bot")));
    h.jira.set_bound(SITE, first.clone());
    assert_eq!(read(&h, "PROJ-7").await.verdict, Verdict::Complete);
    h.jira.set_bound(SITE, Bound::To(Snapshot::new("seven", Some("bot"))));
    h.jira.set_down(SITE, true);
    let edited = read(&h, "PROJ-7").await;
    assert_eq!((edited.verdict, edited.reason), (Verdict::Inaccessible, Some(Reason::Unreachable)));
    assert!(edited.ticket.is_none(), "a read taken before the config file changed must not come back: {edited:?}");
    h.jira.set_bound(SITE, first);
    let reverted = read(&h, "PROJ-7").await;
    assert!(reverted.ticket.is_none(), "a dropped read stays dropped once the edit is undone: {reverted:?}");
    h.jira.set_down(SITE, false);
    assert_eq!(read(&h, "PROJ-7").await.verdict, Verdict::Complete);
    h.jira.set_down(SITE, true);
    h.jira.rebind_during_next_view(SITE, Bound::To(Snapshot::new("nine", Some("bot"))));
    let mid = read(&h, "PROJ-7").await;
    assert!(mid.ticket.is_none(), "a config change during the call must not serve the old read: {mid:?}");
    h.jira.set_down(SITE, false);

    let file = h.dir.path().join("inspan-config.json");
    let mut next = acme();
    next["sites"][SITE] = json!({ "cli": "jira-acme", "config": "~/.config/.jira/other.yml" });
    std::fs::write(&file, json!({ "trackers": next }).to_string()).unwrap();
    h.app.wf.set_config_path(file);
    h.app.wf.reload_config().await.unwrap();
    h.jira.set_down(SITE, true);

    let after = read(&h, "PROJ-7").await;
    assert_eq!((after.verdict, after.reason), (Verdict::Inaccessible, Some(Reason::Unreachable)));
    assert!(after.ticket.is_none(), "a read taken through other access must not come back: {after:?}");
    assert!(h.jira.calls().last().unwrap().ends_with(".config/.jira/other.yml"), "{:?}", h.jira.calls());
}

#[tokio::test]
async fn an_answer_for_another_key_or_site_is_refused() {
    let h = acme_h();
    h.jira.answer(SITE, "PROJ-7", Fetched::Issue(jira_issue(BASE, "NEW-5", "Moved", "Done", "done")));
    let moved = read(&h, "PROJ-7").await;
    assert_eq!((moved.verdict, moved.reason), (Verdict::Inaccessible, Some(Reason::Moved)));
    assert!(moved.detail.as_deref().unwrap().contains("NEW-5"), "{moved:?}");

    h.jira.put(SITE, jira_issue("https://jira.acme.example", "PROJ-8", "Root site", "Done", "done"));
    let wrong = read(&h, "PROJ-8").await;
    assert_eq!((wrong.verdict, wrong.reason), (Verdict::Inaccessible, Some(Reason::WrongSite)));
    assert!(wrong.detail.as_deref().unwrap().contains("answered from jira.acme.example;"), "{wrong:?}");

    let mut unsigned = jira_issue(BASE, "PROJ-9", "No self", "Done", "done");
    unsigned.as_object_mut().unwrap().remove("self");
    h.jira.put(SITE, unsigned);
    assert_eq!(read(&h, "PROJ-9").await.reason, Some(Reason::WrongSite));
    for r in [&moved, &wrong] {
        assert!(r.ticket.is_none() && !r.done());
    }
}

#[tokio::test]
async fn a_reload_during_the_last_check_never_serves_the_old_access_read() {
    let h = acme_h();
    h.jira.put(SITE, full_issue());
    assert_eq!(read(&h, "PROJ-7").await.verdict, Verdict::Complete);
    h.jira.set_down(SITE, true);
    let release = h.jira.hold_bind_after_next_view(SITE);
    let wf = h.app.wf.clone();
    let reading = tokio::spawn(async move { wf.read_jira("PROJ-7").await.unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !h.jira.bind_held() {
            assert!(!reading.is_finished(), "the read finished before its last check");
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the read never reached its last check");
    let file = h.dir.path().join("inspan-config.json");
    let mut next = acme();
    next["sites"][SITE] = json!({ "cli": "jira-other", "config": "~/.config/.jira/acme.yml" });
    h.app.wf.set_config_path(file.clone());
    for trackers in [next, acme()] {
        std::fs::write(&file, json!({ "trackers": trackers }).to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();
    }
    release.notify_one();
    let after = reading.await.unwrap();
    assert_eq!((after.verdict, after.reason), (Verdict::Inaccessible, Some(Reason::Unreachable)));
    assert!(after.ticket.is_none(), "a reload during the call must not serve the old read: {after:?}");
    let retry = read(&h, "PROJ-7").await;
    assert!(retry.ticket.is_none(), "the next read must not bring the dropped read back: {retry:?}");
}

#[tokio::test]
async fn sites_that_share_a_login_send_nothing() {
    const OTHER: &str = "jira.other.example";
    let mut trackers = acme();
    trackers["sites"][OTHER] = json!({ "cli": "jira-other", "config": "~/.config/.jira/other.yml" });
    let h = H::build(Vec::new(), config(trackers));
    h.jira.put(SITE, full_issue());
    h.jira.set_bound(SITE, Bound::To(Snapshot::new("acme", Some("bot"))));
    h.jira.set_bound(OTHER, Bound::To(Snapshot::new("other", Some("Bot"))));
    let shared = read(&h, "PROJ-7").await;
    assert_eq!((shared.verdict, shared.reason), (Verdict::Inaccessible, Some(Reason::NoAccess)));
    assert!(shared.detail.as_deref().unwrap().contains(OTHER), "{shared:?}");
    assert!(!shared.detail.as_deref().unwrap().contains("bot"), "the detail names no login: {shared:?}");
    assert!(h.jira.calls().is_empty(), "{:?}", h.jira.calls());

    for unknown in [Bound::Unread, Bound::Elsewhere(None), Bound::Elsewhere(Some("jira.third.example".into()))] {
        h.jira.set_bound(OTHER, unknown);
        let unchecked = read(&h, "PROJ-7").await;
        assert_eq!((unchecked.verdict, unchecked.reason), (Verdict::Inaccessible, Some(Reason::NoAccess)));
        assert!(unchecked.detail.as_deref().unwrap().contains("can't read a login"), "{unchecked:?}");
    }
    assert!(h.jira.calls().is_empty(), "{:?}", h.jira.calls());
    h.jira.set_bound(OTHER, Bound::To(Snapshot::new("other", Some("ops"))));
    assert_eq!(read(&h, "PROJ-7").await.verdict, Verdict::Complete);
    h.jira.set_bound(SITE, Bound::To(Snapshot::new("acme", None)));
    h.jira.set_bound(OTHER, Bound::To(Snapshot::new("other", None)));
    assert_eq!(read(&h, "PROJ-7").await.reason, Some(Reason::NoAccess), "two configs with no login share one");
}

#[tokio::test]
async fn a_reload_during_a_jira_launch_stops_it_before_it_dispatches() {
    let h = acme_h();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-ops", "/src/ops")]);
    h.fake.set_delay(std::time::Duration::from_millis(300));
    let file = h.dir.path().join("inspan-config.json");
    let mut next = acme();
    next["jira"]["PROJ"] = json!({ "project": "p-ops", "site": SITE });
    std::fs::write(&file, json!({ "trackers": next }).to_string()).unwrap();
    h.app.wf.set_config_path(file);
    let (out, ()) = tokio::join!(h.exec("async () => wf.launchTicket({ issue: 'PROJ-12' })"), async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        h.app.wf.reload_config().await.unwrap();
    });
    assert!(err_text(&out).contains("the config changed while it launched; launch it again"), "{}", out.text);
    assert!(h.fake.launched().is_empty(), "{:?}", h.fake.launched());
    assert!(h.app.store.pending_all().unwrap().is_empty(), "the reservation was left behind");
    h.fake.set_delay(std::time::Duration::ZERO);
    let again = h.exec("async () => wf.launchTicket({ issue: 'PROJ-12' })").await;
    assert_eq!(result(&again)["projectId"], json!("p-ops"), "{}", again.text);
}

#[tokio::test]
async fn a_config_file_for_another_site_or_none_sends_nothing() {
    let h = acme_h();
    h.jira.put(SITE, full_issue());
    h.jira.set_bound(SITE, Bound::Elsewhere(Some("jira.acme.example".into())));
    let elsewhere = read(&h, "PROJ-7").await;
    assert_eq!((elsewhere.verdict, elsewhere.reason), (Verdict::Inaccessible, Some(Reason::WrongSite)));
    assert!(elsewhere.detail.as_deref().unwrap().contains("names server jira.acme.example, so nothing was sent"));
    h.jira.set_bound(SITE, Bound::Unread);
    let unread = read(&h, "PROJ-7").await;
    assert_eq!((unread.verdict, unread.reason), (Verdict::Inaccessible, Some(Reason::NoAccess)));
    assert!(h.jira.calls().is_empty(), "{:?}", h.jira.calls());
}

#[tokio::test]
async fn a_site_only_key_still_needs_an_explicit_project_and_keeps_its_scheme() {
    let mut trackers = acme();
    trackers["jira"]["DOCS"] = json!({ "site": SITE });
    trackers["jira"]["WEB"] = json!({ "project": "p-widgets", "site": "http://jira.acme.example:8080/jira" });
    let h = H::build(Vec::new(), config(trackers));
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-ops", "/src/ops")]);

    let out = h.exec("async () => wf.launchTicket({ issue: 'DOCS-3' })").await;
    assert!(err_text(&out).contains("no T3 project is mapped for Jira key DOCS"), "{}", out.text);
    assert!(h.fake.launched().is_empty(), "{:?}", h.fake.launched());

    let out = h.exec("async () => wf.launchTicket({ issue: 'WEB-4' })").await;
    assert_eq!(result(&out)["projectId"], json!("p-widgets"), "{}", out.text);
    let pending = h.app.store.pending_all().unwrap();
    let launched: Vec<_> = pending.iter().filter_map(|p| p.identity.issue.as_deref()).collect();
    assert_eq!(launched, ["http://jira.acme.example:8080/jira/browse/WEB-4"]);
    let Resolved::Found(target) = resolve("WEB-4", &h.app.config().trackers).unwrap() else {
        panic!("WEB-4 is mapped")
    };
    assert_eq!((target.id.site.as_str(), target.url.as_str()), ("http://jira.acme.example:8080/jira", launched[0]));
}

#[tokio::test]
async fn an_object_mapping_still_routes_launches_and_the_board_sees_only_projects() {
    let h = acme_h();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-ops", "/src/ops")]);
    for (issue, want) in [
        ("PROJ-12", "p-widgets"),
        ("https://jira.acme.example/jira/browse/PROJ-13", "p-widgets"),
        ("https://jira.acme.example/browse/PROJ-14", "p-ops"),
    ] {
        let out = h.exec(&format!("async () => wf.launchTicket({{ issue: {} }})", json!(issue))).await;
        assert_eq!(result(&out)["projectId"], json!(want), "{issue}: {}", out.text);
    }
    let pending = h.app.store.pending_all().unwrap();
    let launched: Vec<_> = pending.iter().filter_map(|p| p.identity.issue.as_deref()).collect();
    assert!(launched.contains(&"https://jira.acme.example/jira/browse/PROJ-12"), "{launched:?}");
    let again = h
        .exec(
            "async () => wf.launchTicket({ issue: 'https://JIRA.acme.example:443/jira/browse/PROJ-12/', project: 'p-ops' })",
        )
        .await;
    assert!(err_text(&again).contains("PROJ-12 was launched and has not joined yet"), "{}", again.text);
    assert_eq!(
        h.app.config().trackers.launch_view(),
        json!({
            "jira": { "OPS": "p-ops", "PROJ": "p-widgets" },
            "jiraSites": { "PROJ": SITE },
            "hosts": { "jira.acme.example": "p-ops" }
        })
    );
}

fn map() -> JiraRef {
    JiraRef { site: SITE.into(), key: "PROJ-1".into() }
}

fn hit(key: &str) -> Value {
    jira_issue(BASE, key, &format!("Child {key}"), "To Do", "new")
}

fn hits(from: u32, to: u32) -> Vec<Value> {
    (from..=to).map(|n| hit(&format!("PROJ-{n}"))).collect()
}

async fn search(h: &H) -> JiraSearch {
    h.app.wf.search_jira_backlinks(&map(), None).await.unwrap()
}

fn keys(s: &JiraSearch) -> Vec<&str> {
    s.candidates.iter().map(|c| c.key.as_str()).collect()
}

fn search_calls(h: &H) -> Vec<String> {
    h.jira.calls().into_iter().filter(|c| c.contains(" search ")).collect()
}

fn searched_past(calls: &[String]) -> Vec<Option<String>> {
    calls.iter().map(|c| c.split(r#"AND key > ""#).nth(1).map(|k| k.split('"').next().unwrap().to_string())).collect()
}

async fn search_held(h: &H) -> tokio::task::JoinHandle<JiraSearch> {
    let wf = h.app.wf.clone();
    let searching = tokio::spawn(async move { wf.search_jira_backlinks(&map(), None).await.unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !h.jira.bind_held() {
            assert!(!searching.is_finished(), "the search finished before its first page's check");
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the search never reached its first page's check");
    searching
}

#[tokio::test]
async fn a_search_that_spans_several_pages_returns_each_candidate_once() {
    let h = acme_h();
    let mut found = vec![hit("PROJ-1")];
    found.extend(hits(2, 100));
    found.extend([hit("PROJ-100"), hit("PROJ-57")]);
    found.extend(hits(101, 150));
    assert_eq!(found.len(), SEARCH_PAGE + 52);
    h.jira.put_backlinks(SITE, "PROJ-1", found);

    let s = search(&h).await;
    assert_eq!((s.verdict, s.reason, &s.gaps), (Verdict::Complete, None, &vec![]), "{s:?}");
    assert!(s.complete());
    let want: Vec<String> = (2..=150).map(|n| format!("PROJ-{n}")).collect();
    assert_eq!(keys(&s), want, "each candidate once, in Jira's order, without the map itself");
    assert_eq!(
        serde_json::to_value(&s.candidates[0]).unwrap(),
        json!({ "key": "PROJ-2", "url": "https://jira.acme.example/jira/browse/PROJ-2", "summary": "Child PROJ-2",
                "status": { "name": "To Do", "category": "new" } })
    );
    assert_eq!(
        (s.site.as_str(), s.url.as_str(), s.project.as_str()),
        (SITE, "https://jira.acme.example/jira/browse/PROJ-1", "PROJ")
    );
    assert_eq!(s.jql, r#"project = "PROJ" AND description ~ "\"PROJ-1\"" ORDER BY key ASC"#);
    assert_eq!(s.fetched_at.as_deref(), Some(T0));
    let calls = search_calls(&h);
    let query = Backlinks::of("PROJ-1").unwrap();
    assert_eq!(calls.len(), 3, "it pages until Jira answers an empty page: {calls:?}");
    for (call, after) in calls.iter().zip([None, Some("PROJ-100"), Some("PROJ-150")]) {
        let filter = query.filter_after(after).unwrap();
        assert!(call.starts_with(&format!("{SITE} search {filter} via jira-acme --config ")), "{call}");
    }

    h.jira.serve_pages_of(SITE, 60);
    let before = search_calls(&h).len();
    let short = search(&h).await;
    assert_eq!((short.verdict, keys(&short)), (Verdict::Complete, keys(&s)), "pages Jira keeps short: {short:?}");
    let past = searched_past(&search_calls(&h)[before..]);
    let want = [None, Some("PROJ-60"), Some("PROJ-119"), Some("PROJ-150")].map(|k| k.map(String::from));
    assert_eq!(past, want, "each page starts after the last key it read");

    h.jira.put_backlinks(SITE, "PROJ-1", Vec::new());
    let none = search(&h).await;
    assert_eq!((none.verdict, none.candidates.len()), (Verdict::Complete, 0), "a search Jira answers empty");
}

#[tokio::test]
async fn a_capped_or_unpageable_search_is_partial_never_complete() {
    let h = acme_h();
    h.jira.put_backlinks(SITE, "PROJ-1", hits(2, MAX_CANDIDATES as u32 + 51));
    let capped = search(&h).await;
    assert_eq!(capped.verdict, Verdict::Partial, "{capped:?}");
    assert_eq!(serde_json::to_value(&capped.gaps).unwrap(), json!([{ "field": "candidates", "why": "truncated" }]));
    assert_eq!(capped.candidates.len(), MAX_CANDIDATES);
    assert_eq!(capped.candidates.last().unwrap().key, format!("PROJ-{}", MAX_CANDIDATES + 1));
    assert!(capped.detail.as_deref().unwrap().contains(&format!("kept the first {MAX_CANDIDATES}")), "{capped:?}");

    h.jira.serve_pages_of(SITE, 2);
    h.jira.put_backlinks(SITE, "PROJ-1", hits(2, 30));
    let before = search_calls(&h).len();
    let paged = search(&h).await;
    assert_eq!(search_calls(&h).len() - before, MAX_SEARCH_PAGES, "the page cap bounds the calls");
    assert_eq!((paged.verdict, paged.candidates.len()), (Verdict::Partial, 2 * MAX_SEARCH_PAGES), "{paged:?}");
    assert_eq!(serde_json::to_value(&paged.gaps).unwrap(), json!([{ "field": "candidates", "why": "truncated" }]));
    assert!(paged.detail.as_deref().unwrap().contains(&format!("stopped after {MAX_SEARCH_PAGES} pages")));

    h.jira.serve_pages_of(SITE, SEARCH_PAGE);
    h.jira.ignore_key_bounds(SITE);
    for n in [SEARCH_PAGE as u32 + 1, 31] {
        h.jira.put_backlinks(SITE, "PROJ-1", hits(2, n));
        let repeated = search(&h).await;
        assert_eq!((repeated.verdict, repeated.candidates.len()), (Verdict::Partial, n as usize - 1), "{repeated:?}");
        assert!(repeated.detail.as_deref().unwrap().contains("only issues it had already sent"), "{repeated:?}");
        assert_eq!(
            serde_json::to_value(&repeated.gaps).unwrap(),
            json!([{ "field": "candidates", "why": "truncated" }])
        );
    }

    let h = acme_h();
    let other = jira_issue(BASE, "OTHER-3", "Elsewhere", "To Do", "new");
    h.jira.put_backlinks(SITE, "PROJ-1", vec![hit("PROJ-2"), other.clone()]);
    let mixed = search(&h).await;
    assert_eq!(searched_past(&search_calls(&h)), [None, Some("PROJ-2".into())], "it pages past its project's last key");
    assert_eq!(mixed.verdict, Verdict::Partial, "{mixed:?}");
    h.jira.put_backlinks(SITE, "PROJ-1", vec![other]);
    let foreign = search(&h).await;
    assert!(foreign.detail.as_deref().unwrap().contains("named no issue in project PROJ"), "{foreign:?}");
}

#[tokio::test]
async fn a_search_pages_by_key_and_stops_when_its_access_changes() {
    let h = acme_h();
    h.jira.put_backlinks(SITE, "PROJ-1", hits(2, SEARCH_PAGE as u32 + 2));
    let release = h.jira.hold_bind_after_next_view(SITE);
    let searching = search_held(&h).await;
    let mut shifted = hits(2, SEARCH_PAGE as u32 + 2);
    shifted.retain(|i| i["key"] != "PROJ-50");
    h.jira.put_backlinks(SITE, "PROJ-1", shifted);
    release.notify_one();
    let s = searching.await.unwrap();
    assert_eq!((s.verdict, s.candidates.len()), (Verdict::Complete, SEARCH_PAGE + 1), "{s:?}");
    assert_eq!(keys(&s).last(), Some(&"PROJ-102"), "an issue leaving page one moves no other past page two");

    let release = h.jira.hold_bind_after_next_view(SITE);
    let searching = search_held(&h).await;
    let before = search_calls(&h).len();
    let file = h.dir.path().join("inspan-config.json");
    let mut removed = acme();
    removed["sites"] = json!({});
    h.app.wf.set_config_path(file.clone());
    std::fs::write(&file, json!({ "trackers": removed }).to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    release.notify_one();
    let stopped = searching.await.unwrap();
    assert_eq!((stopped.verdict, stopped.candidates.len()), (Verdict::Partial, SEARCH_PAGE), "{stopped:?}");
    assert!(stopped.detail.as_deref().unwrap().contains("config changed during page 1"), "{stopped:?}");
    assert_eq!(search_calls(&h).len(), before, "no page runs on access the config took away");

    let h = acme_h();
    h.jira.put_backlinks(SITE, "PROJ-1", hits(2, SEARCH_PAGE as u32 + 2));
    h.jira.rebind_during_next_view(SITE, Bound::To(Snapshot::new("server: elsewhere", Some("someone-else"))));
    let rebound = search(&h).await;
    assert_eq!((rebound.verdict, rebound.candidates.len()), (Verdict::Partial, SEARCH_PAGE), "{rebound:?}");
    assert!(rebound.detail.as_deref().unwrap().contains("Jira CLI config changed during page 1"), "{rebound:?}");
    assert_eq!(search_calls(&h).len(), 1, "no page runs on a CLI config that changed under the search");

    let h = acme_h();
    h.jira.put_backlinks(SITE, "PROJ-1", hits(2, SEARCH_PAGE as u32 + 2));
    let release = h.jira.hold_bind_after_next_view(SITE);
    let searching = search_held(&h).await;
    h.jira.rebind_during_next_view(SITE, Bound::To(Snapshot::new("server: elsewhere", Some("someone-else"))));
    release.notify_one();
    let later = searching.await.unwrap();
    assert_eq!((later.verdict, later.candidates.len()), (Verdict::Partial, SEARCH_PAGE + 1), "{later:?}");
    assert!(later.detail.as_deref().unwrap().contains("changed during page 2"), "{later:?}");
    assert_eq!(search_calls(&h).len(), 2, "a change during page 2 stops the search before page 3");

    let h = acme_h();
    h.jira.rebind_during_next_view(SITE, Bound::To(Snapshot::new("server: elsewhere", Some("someone-else"))));
    let empty = search(&h).await;
    assert_eq!(
        (empty.verdict, empty.candidates.len()),
        (Verdict::Partial, 0),
        "an empty page under moved access: {empty:?}"
    );
}

#[tokio::test]
async fn a_denied_cut_or_broken_search_never_reads_as_complete() {
    let h = acme_h();
    h.jira.put_backlinks(SITE, "PROJ-1", hits(2, 150));
    for (fetched, reason) in [
        (Fetched::Status(403), Reason::Denied),
        (Fetched::Status(401), Reason::Denied),
        (Fetched::Status(400), Reason::Missing),
        (Fetched::Status(500), Reason::Unreachable),
    ] {
        h.jira.answer_page(SITE, None, fetched.clone());
        let s = search(&h).await;
        assert_eq!((s.verdict, s.reason), (Verdict::Inaccessible, Some(reason)), "{fetched:?}: {s:?}");
        assert!(s.candidates.is_empty() && s.fetched_at.is_none() && !s.complete(), "{s:?}");
    }
    let denied = {
        h.jira.answer_page(SITE, None, Fetched::Status(403));
        search(&h).await
    };
    assert!(denied.detail.as_deref().unwrap().contains("may not search PROJ on jira.acme.example/jira (HTTP 403)"));

    h.jira.answer_page(SITE, None, Fetched::Cut);
    let cut = search(&h).await;
    assert_eq!(cut.verdict, Verdict::Partial, "{cut:?}");
    assert_eq!(
        serde_json::to_value(&cut.gaps).unwrap(),
        json!([{ "field": "response", "why": "truncated" }, { "field": "candidates", "why": "truncated" }])
    );
    assert!(cut.candidates.is_empty());

    h.jira.answer_page(SITE, None, Fetched::Page(hits(2, SEARCH_PAGE as u32 + 1)));
    h.jira.answer_page(SITE, Some("PROJ-101"), Fetched::Status(403));
    let denied = search(&h).await;
    assert_eq!((denied.verdict, denied.reason), (Verdict::Inaccessible, Some(Reason::Denied)), "{denied:?}");
    assert!(denied.candidates.is_empty(), "a search denied on any page is inaccessible");

    h.jira.answer_page(SITE, Some("PROJ-101"), Fetched::Status(500));
    let midway = search(&h).await;
    assert_eq!((midway.verdict, midway.reason), (Verdict::Partial, Some(Reason::Unreachable)), "{midway:?}");
    assert_eq!(midway.candidates.len(), SEARCH_PAGE, "what the first page found stays, marked partial");
    assert!(midway.detail.as_deref().unwrap().ends_with("on page 2"), "{midway:?}");

    h.jira.answer_page(SITE, Some("PROJ-101"), Fetched::Cut);
    let truncated = search(&h).await;
    assert_eq!((truncated.verdict, truncated.candidates.len()), (Verdict::Partial, SEARCH_PAGE));

    let h = acme_h();
    h.jira.set_down(SITE, true);
    let down = search(&h).await;
    assert_eq!((down.verdict, down.reason), (Verdict::Inaccessible, Some(Reason::Unreachable)), "{down:?}");
}

#[tokio::test]
async fn a_search_stays_on_its_site_and_project() {
    let h = acme_h();
    let mut elsewhere = hits(2, 3);
    elsewhere.push(jira_issue("https://jira.acme.example", "PROJ-4", "Root site", "To Do", "new"));
    h.jira.put_backlinks(SITE, "PROJ-1", elsewhere);
    let wrong = search(&h).await;
    assert_eq!((wrong.verdict, wrong.reason), (Verdict::Inaccessible, Some(Reason::WrongSite)), "{wrong:?}");
    assert!(wrong.candidates.is_empty());

    let mut mixed = hits(2, 3);
    mixed.push(jira_issue(BASE, "OTHER-4", "Another project", "To Do", "new"));
    mixed.push(json!({ "fields": { "summary": "No key" } }));
    h.jira.put_backlinks(SITE, "PROJ-1", mixed);
    let stray = search(&h).await;
    assert_eq!((stray.verdict, keys(&stray)), (Verdict::Partial, vec!["PROJ-2", "PROJ-3"]), "{stray:?}");
    assert_eq!(serde_json::to_value(&stray.gaps).unwrap(), json!([{ "field": "candidates", "why": "absent" }]));
    assert!(stray.detail.as_deref().unwrap().contains("left out 2 issues"), "{stray:?}");

    let calls = h.jira.calls().len();
    h.jira.set_bound(SITE, Bound::Elsewhere(Some("jira.acme.example".into())));
    let other_server = search(&h).await;
    assert_eq!(other_server.reason, Some(Reason::WrongSite));
    h.jira.set_bound(SITE, Bound::Unread);
    assert_eq!(search(&h).await.reason, Some(Reason::NoAccess));
    assert_eq!(h.jira.calls().len(), calls, "a search sends nothing to a site it can't bind");

    let unsited = JiraRef { site: "jira.other.example".into(), key: "PROJ-1".into() };
    let no_access = h.app.wf.search_jira_backlinks(&unsited, None).await.unwrap();
    assert_eq!((no_access.verdict, no_access.reason), (Verdict::Inaccessible, Some(Reason::NoAccess)));
    for (site, key) in [(BASE, "PROJ-1"), ("JIRA.acme.example/jira", "PROJ-1"), (SITE, "proj-1"), (SITE, "PROJ")] {
        let odd = JiraRef { site: site.into(), key: key.into() };
        assert!(h.app.wf.search_jira_backlinks(&odd, None).await.is_err(), "{site} {key}");
    }
}
