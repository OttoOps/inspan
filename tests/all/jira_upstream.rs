use std::path::PathBuf;

use crate::common::*;
use crate::fake_atlassian::FakeAtlassian;
use crate::http_server::{self, FakeHttp};
use inspan::config::Config;
use inspan::fake::jira_issue;
use inspan::jira::{Bound, JiraRead, JiraRef, Reason, Verdict};
use inspan::jira_search::{JiraSearch, MAX_CANDIDATES};
use inspan::upstream::SIGN_IN_FORBIDS;
use serde_json::{Value, json};

const SITE: &str = "jira.acme.example/jira";
const BASE: &str = "https://jira.acme.example/jira";
const CLOUD: &str = "acme.atlassian.net";
const CLOUD_BASE: &str = "https://acme.atlassian.net";
const CLOUD_ID: &str = "11111111-2222-3333-4444-555555555555";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Over {
    Stdio,
    Http,
}

pub(crate) struct Bridge {
    pub(crate) h: H,
    pub(crate) world: Value,
    file: PathBuf,
    _dir: tempfile::TempDir,
}

pub(crate) fn world(base: &str, issues: Vec<Value>) -> Value {
    let keys: Vec<Value> = issues.iter().map(|i| i["key"].clone()).collect();
    json!({"base": base, "cloud": base == CLOUD_BASE, "issues": issues, "found": keys})
}

pub(crate) fn trackers(site: &str, access: Value) -> Value {
    json!({"jira": {"PROJ": {"project": "p-widgets", "site": site}}, "sites": {site: access}})
}

pub(crate) fn bound() -> Value {
    json!({"upstream": "atlassian", "adapter": "mcp-atlassian"})
}

impl Bridge {
    async fn start(over: Over, world: Value) -> Bridge {
        Bridge::with(over, world, json!({})).await
    }

    async fn with(over: Over, world: Value, extra: Value) -> Bridge {
        Bridge::configured(over, world, extra, json!({})).await
    }

    pub(crate) async fn configured(over: Over, world: Value, extra: Value, settings: Value) -> Bridge {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("world.json");
        std::fs::write(&file, world.to_string()).unwrap();
        let mut upstream = match over {
            Over::Stdio => json!({"name": "atlassian", "transport": "stdio", "stdio": {
                "command": env!("CARGO_BIN_EXE_inspan-fake-mcp"), "env": {"FAKE_ATLASSIAN_WORLD": file}
            }}),
            Over::Http => {
                let (_, url) = http_server::start(FakeHttp::with_atlassian(FakeAtlassian::at(&file))).await;
                json!({"name": "atlassian", "transport": "http", "http": {"url": url}})
            }
        };
        upstream.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let site = world["base"].as_str().unwrap().strip_prefix("https://").unwrap();
        let mut config = json!({"upstreams": [upstream], "trackers": trackers(site, bound())});
        config.as_object_mut().unwrap().extend(settings.as_object().unwrap().clone());
        Bridge { h: H::build(Vec::new(), Config::from_value(config).unwrap()), world, file, _dir: dir }
    }

    pub(crate) fn set(&mut self, name: &str, value: Value) {
        self.world[name] = value;
        std::fs::write(&self.file, self.world.to_string()).unwrap();
    }

    pub(crate) fn calls(&self) -> Vec<Value> {
        let log = std::fs::read_to_string(FakeAtlassian::log(&self.file)).unwrap_or_default();
        log.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    async fn read(&self, key: &str) -> JiraRead {
        self.h.app.wf.read_jira(key).await.unwrap()
    }

    async fn search(&self) -> JiraSearch {
        search(&self.h, self.world["base"].as_str().unwrap()).await
    }
}

async fn search(h: &H, base: &str) -> JiraSearch {
    let map = JiraRef { site: base.strip_prefix("https://").unwrap().into(), key: "PROJ-1".into() };
    h.app.wf.search_jira_backlinks(&map, None).await.unwrap()
}

fn cli(base: &str, issues: &[Value]) -> H {
    let site = base.strip_prefix("https://").unwrap();
    let h = H::build(Vec::new(), Config::from_value(json!({"trackers": trackers(site, json!({}))})).unwrap());
    issues.iter().for_each(|issue| h.jira.put(site, issue.clone()));
    h.jira.put_backlinks(site, "PROJ-1", issues.to_vec());
    h
}

fn related(key: &str, summary: &str, status: &str, category: &str) -> Value {
    json!({"key": key, "fields": {"summary": summary, "status": {"name": status, "statusCategory": {"key": category}}}})
}

fn issue(base: &str, number: u32, summary: &str, category: &str) -> Value {
    let mut issue = jira_issue(base, &format!("PROJ-{number}"), summary, "Some status", category);
    issue["id"] = json!((10_000 + number).to_string());
    issue["self"] = json!(format!("{base}/rest/api/2/issue/{}", 10_000 + number));
    issue
}

fn full(base: &str) -> Value {
    let mut issue = issue(base, 7, "Map: checkout rewrite", "indeterminate");
    issue["fields"]["description"] = json!(
        "h2. Flow\r\n* Parent: [PROJ-1|https://jira.acme.example/jira/browse/PROJ-1]\r\n{noformat}\r\nas *is*\r\n{noformat}"
    );
    issue["fields"]["parent"] = related("PROJ-1", "Checkout", "In Progress", "indeterminate");
    issue["fields"]["subtasks"] = json!([related("PROJ-8", "Cart API", "Done", "done")]);
    issue["fields"]["issuelinks"] = json!([
        {"type": {"name": "Blocks", "inward": "is blocked by", "outward": "blocks"},
         "inwardIssue": related("PROJ-3", "Schema", "To Do", "new")},
        {"type": {"name": "Relates", "inward": "relates to", "outward": "relates to"},
         "outwardIssue": related("OTHER-4", "Docs", "Done", "done")}
    ]);
    issue
}

fn cloud_issue() -> Value {
    let mut issue = issue(CLOUD_BASE, 9, "Cloud child", "new");
    issue["fields"]["description"] = json!({"type": "doc", "content": [
        {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Flow"}]},
        {"type": "paragraph", "content": [
            {"type": "text", "text": "Blocked by: "},
            {"type": "inlineCard", "attrs": {"url": "https://acme.atlassian.net/browse/PROJ-3"}}
        ]}
    ]});
    issue["plain"] = json!("Flow\nBlocked by: \nhttps://acme.atlassian.net/browse/PROJ-3");
    issue["html"] = json!(
        "<h2><a name=\"Flow\"></a>Flow</h2>\n\n<p>Blocked by: <a href=\"https://acme.atlassian.net/browse/PROJ-3\" title=\"smart-link\">https://acme.atlassian.net/browse/PROJ-3</a></p>"
    );
    issue
}

fn as_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn gaps(read: &JiraRead) -> Vec<&str> {
    read.gaps.iter().map(|g| g.field).collect()
}

async fn same_verdicts(over: Over) {
    let mut issues = vec![issue(BASE, 1, "The map", "indeterminate"), full(BASE), issue(BASE, 9, "Bare", "done")];
    issues.extend((20..140).map(|n| issue(BASE, n, "Child", "new")));
    let bridge = Bridge::start(over, world(BASE, issues.clone())).await;
    let by_cli = cli(BASE, &issues);
    for key in ["PROJ-7", "PROJ-9", "PROJ-20"] {
        let read = bridge.read(key).await;
        assert_eq!((read.verdict, &read.detail), (Verdict::Complete, &None), "{over:?} {key}: {read:?}");
        assert_eq!(as_json(&read), as_json(&by_cli.app.wf.read_jira(key).await.unwrap()), "{over:?} {key}");
    }
    assert!(bridge.read("PROJ-9").await.done());
    let found = bridge.search().await;
    assert_eq!((found.verdict, found.candidates.len()), (Verdict::Complete, 122), "{over:?}: {found:?}");
    assert_eq!(as_json(&found), as_json(&search(&by_cli, BASE).await), "{over:?}");

    let bounds: Vec<Value> =
        bridge.calls().into_iter().filter(|c| c[1]["jql"].to_string().contains("description ~")).collect();
    assert_eq!(bounds.len(), 3, "{bounds:?}");
    assert!(bounds[1][1]["jql"].as_str().unwrap().contains(r#" AND key > "PROJ-"#), "{bounds:?}");
    for call in bridge.calls() {
        assert!(["jira_get_issue", "jira_search"].contains(&call[0].as_str().unwrap()), "{call}");
    }
    assert!(bridge.h.jira.calls().is_empty(), "a bound site never runs the CLI: {:?}", bridge.h.jira.calls());

    let cloud =
        Bridge::start(over, world(CLOUD_BASE, vec![issue(CLOUD_BASE, 1, "The map", "new"), cloud_issue()])).await;
    let by_cli = cli(CLOUD_BASE, &[issue(CLOUD_BASE, 1, "The map", "new"), cloud_issue()]);
    for key in ["PROJ-1", "PROJ-9"] {
        let read = cloud.read(key).await;
        assert_eq!(read.verdict, Verdict::Complete, "{over:?} {key}: {read:?}");
        assert_eq!(as_json(&read), as_json(&by_cli.app.wf.read_jira(key).await.unwrap()), "{over:?} {key}");
    }
    assert_eq!(as_json(&cloud.search().await), as_json(&search(&by_cli, CLOUD_BASE).await), "{over:?}");
}

#[tokio::test]
async fn a_stdio_upstream_gives_the_verdicts_the_cli_gives() {
    same_verdicts(Over::Stdio).await;
}

#[tokio::test]
async fn an_http_upstream_gives_the_verdicts_the_cli_gives() {
    same_verdicts(Over::Http).await;
}

#[test]
fn a_site_has_one_reader() {
    let upstream = json!({"name": "atlassian", "transport": "http", "http": {"url": "https://mcp.acme.example"}});
    let parse = |access: Value| {
        Config::from_value(json!({"upstreams": [upstream], "trackers": {"sites": {SITE: access}}}))
            .map_err(|e| format!("{e:#}"))
    };
    let config = parse(bound()).unwrap();
    assert_eq!(
        config.trackers.bound(SITE).map(|(name, adapter)| (name, adapter.name())),
        Some(("atlassian", "mcp-atlassian"))
    );
    assert_eq!(parse(json!({"cli": "jira"})).unwrap().trackers.bound(SITE), None);
    for (access, needle) in [
        (json!({"upstream": "atlassian", "adapter": "mcp-atlassian", "cli": "jira"}), "a site has one reader"),
        (json!({"upstream": "atlassian", "adapter": "mcp-atlassian", "config": "~/a.yml"}), "a site has one reader"),
        (json!({"upstream": "atlassian"}), "adapter must name how to read"),
        (json!({"adapter": "mcp-atlassian"}), "upstream must name an entry of upstreams"),
        (json!({"upstream": " ", "adapter": "mcp-atlassian"}), "upstream must name an entry of upstreams"),
        (json!({"upstream": "other", "adapter": "mcp-atlassian"}), "names \"other\", which is not in upstreams"),
        (json!({"upstream": "atlassian", "adapter": "rovo"}), "unknown variant `rovo`"),
    ] {
        let error = parse(access.clone()).unwrap_err();
        assert!(error.contains(needle), "{access}: expected {needle:?} in {error:?}");
    }
}

#[tokio::test]
async fn an_answer_that_proves_less_than_the_whole_ticket_is_never_complete() {
    let mut bridge = Bridge::start(Over::Http, world(BASE, vec![full(BASE), issue(BASE, 9, "Bare", "done")])).await;
    let all = vec!["description", "parent", "subtasks", "links"];
    let with = |field: &str, value: Value| {
        let mut issue = full(BASE);
        issue[field] = value;
        json!([issue, issue_9()])
    };
    fn issue_9() -> Value {
        issue(BASE, 9, "Bare", "done")
    }
    for (name, value, gone, needle) in [
        ("issues", with("left_out", json!("subtasks")), vec!["subtasks"], "left out subtasks that Jira holds"),
        ("issues", with("left_out", json!("issuelinks")), vec!["links"], "left out links that Jira holds"),
        ("issues", with("left_out", json!("description")), vec!["description"], "did not find it"),
        ("issues", with("left_out", json!("summary")), vec!["summary"], ""),
        ("issues", with("left_out", json!("status")), vec!["status"], ""),
        ("issues", with("searched", json!({"updated": null})), all.clone(), "left out when PROJ-7 last changed"),
        ("changing", json!("PROJ-7"), all.clone(), "changed while the service read it"),
        ("errors", json!({"jira_search": "Error: 'PROJ-7' does not exist token-1234"}), all.clone(), "left out failed"),
    ] {
        let before = bridge.world.clone();
        bridge.set(name, value);
        let read = bridge.read("PROJ-7").await;
        assert_eq!(read.verdict, Verdict::Partial, "{name}: {read:?}");
        let held = gaps(&read);
        assert!(gone.iter().all(|g| held.contains(g)), "{name}: {held:?} lacks one of {gone:?}");
        let detail = read.detail.clone().unwrap_or_default();
        assert!(detail.contains(needle) && !detail.contains("token-1234"), "{needle:?}: {detail:?}");
        assert!(!read.done());
        bridge.world = before;
        bridge.set("found", json!([]));
        assert_eq!(bridge.read("PROJ-7").await.verdict, Verdict::Complete);
    }
    let mut hidden = issue_9();
    hidden["left_out"] = json!("issuelinks");
    hidden["fields"]["issuelinks"] = full(BASE)["fields"]["issuelinks"].clone();
    bridge.set("issues", json!([hidden]));
    let read = bridge.read("PROJ-9").await;
    assert_eq!((read.verdict, read.done()), (Verdict::Partial, false), "a hidden link holds a done ticket: {read:?}");
}

#[tokio::test]
async fn a_read_ends_as_its_check_does() {
    let plain = || world(BASE, vec![full(BASE)]);
    let checked = |searched: Value| {
        let mut ticket = full(BASE);
        ticket["searched"] = searched;
        world(BASE, vec![ticket])
    };
    let and = |name: &str, value: Value| {
        let mut world = plain();
        world[name] = value;
        world
    };
    let other = "https://jira.acme.example/rest/api/2/issue/10007";
    for (world, extra, reason, needle) in [
        (
            checked(json!({"url": other})),
            json!({}),
            Reason::WrongSite,
            "answered the check of PROJ-7 from jira.acme.example;",
        ),
        (checked(json!({"url": null})), json!({}), Reason::WrongSite, "names no site"),
        (
            checked(json!({"id": "20007", "url": "https://jira.other.example/rest/api/2/issue/20007"})),
            json!({}),
            Reason::WrongSite,
            "from jira.other.example;",
        ),
        (checked(json!({"id": "PROJ"})), json!({}), Reason::Unreachable, "does not know"),
        (checked(json!({"id": 10007})), json!({}), Reason::Unreachable, "does not know"),
        (and("projects_filter", json!("PROJ")), json!({}), Reason::NoAccess, "JIRA_PROJECTS_FILTER"),
        (and("missing_tool", json!("jira_search")), json!({}), Reason::NoAccess, "offers no jira_search tool"),
        (
            and("dropped_arguments", json!({"jira_search": "limit"})),
            json!({}),
            Reason::NoAccess,
            "not a supported version",
        ),
        (plain(), json!({"allow": ["jira_get_issue"]}), Reason::NoAccess, "leave out jira_search"),
        (
            and("errors", json!({"jira_search": "boom token-1234"})),
            json!({}),
            Reason::Unreachable,
            "answered with an error",
        ),
    ] {
        let bridge = Bridge::with(Over::Http, world, extra).await;
        let read = bridge.read("PROJ-7").await;
        assert_eq!((read.verdict, read.reason), (Verdict::Inaccessible, Some(reason)), "{needle}: {read:?}");
        let detail = read.detail.unwrap();
        assert!(detail.contains(needle) && !detail.contains("token-1234"), "{needle}: {detail}");
    }
}

#[tokio::test]
async fn a_refused_unavailable_or_unsupported_upstream_names_its_cause() {
    let ticket = || world(BASE, vec![issue(BASE, 1, "The map", "new"), full(BASE)]);
    let said = |tool: &str, text: &str| json!({tool: text});
    for (name, value, reason, needle) in [
        ("errors", said("*", "Authentication failed for Jira API (403)."), Reason::Denied, "may not read PROJ"),
        ("errors", said("*", "Authentication failed for Jira API (401)."), Reason::Denied, "(HTTP 401)"),
        (
            "errors",
            said("*", "An issue with key 'PROJ-7' does not exist for field 'key'."),
            Reason::Missing,
            "cannot see it",
        ),
        ("errors", said("*", SIGN_IN_FORBIDS), Reason::NoAccess, "the sign-in of upstream atlassian does not allow"),
        ("errors", said("*", "something broke near token-1234"), Reason::Unreachable, "answered with an error"),
        ("answers", said("*", "not JSON"), Reason::Unreachable, "a format the mcp-atlassian adapter does not know"),
        ("answers", said("*", "[]"), Reason::Unreachable, "a format the mcp-atlassian adapter does not know"),
        (
            "answers",
            said("*", "{\"issues\": {}}"),
            Reason::Unreachable,
            "a format the mcp-atlassian adapter does not know",
        ),
        ("self_base", json!("https://jira.acme.example"), Reason::WrongSite, "answered"),
        ("self_base", json!("https://jira.other.example/jira"), Reason::WrongSite, "point trackers.sites"),
    ] {
        let mut bridge = Bridge::start(Over::Http, ticket()).await;
        let value = match value.get("*") {
            Some(text) => json!({"jira_get_issue": text, "jira_search": text}),
            None => value,
        };
        bridge.set(name, value.clone());
        let read = bridge.read("PROJ-7").await;
        let found = bridge.search().await;
        for (verdict, why, detail) in
            [(read.verdict, read.reason, read.detail.clone()), (found.verdict, found.reason, found.detail.clone())]
        {
            assert_eq!((verdict, why), (Verdict::Inaccessible, Some(reason)), "{value}: {detail:?}");
            let detail = detail.unwrap();
            assert!(detail.contains(needle) && !detail.contains("token-1234"), "{value}: {detail}");
        }
        assert!(read.ticket.is_none() && found.candidates.is_empty());
        assert!(bridge.h.jira.calls().is_empty(), "no fallback to the CLI");
    }

    let mut cut = Bridge::start(Over::Http, ticket()).await;
    let half = r#"{"id": "10007", "key": "PROJ-7", "summ"#;
    cut.set("answers", json!({"jira_get_issue": half, "jira_search": r#"{"total": 3, "issues": [{"key": "PR"#}));
    let read = cut.read("PROJ-7").await;
    assert_eq!((read.verdict, gaps(&read)), (Verdict::Partial, vec!["response"]), "{read:?}");
    let found = cut.search().await;
    assert_eq!(found.verdict, Verdict::Partial, "{found:?}");

    for (setup, extra, needle) in [
        (json!({}), json!({"deny": ["jira_*"]}), "allow and deny lists of upstream atlassian leave out"),
        (json!({}), json!({"allow": ["other"]}), "allow and deny lists of upstream atlassian leave out"),
        (json!({}), json!({"enabled": false}), "is not running"),
        (
            json!({"dropped_arguments": {"jira_get_issue": "update_history", "jira_search": "limit"}}),
            json!({}),
            "not a supported version",
        ),
        (
            json!({"argument_schemas": {"comment_limit": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "limit": {"type": ["integer", "null"], "maximum": 49}}}),
            json!({}),
            "not a supported version",
        ),
    ] {
        let mut world = ticket();
        world.as_object_mut().unwrap().extend(setup.as_object().unwrap().clone());
        let bridge = Bridge::with(Over::Http, world, extra.clone()).await;
        let (read, found) = (bridge.read("PROJ-7").await, bridge.search().await);
        assert_eq!((read.reason, found.reason), (Some(Reason::NoAccess), Some(Reason::NoAccess)), "{read:?} {found:?}");
        for detail in [read.detail.unwrap(), found.detail.unwrap()] {
            assert!(detail.contains(needle), "{extra}: {detail}");
        }
        assert!(bridge.calls().is_empty(), "nothing was called: {:?}", bridge.calls());
    }
    for tool in ["jira_get_issue", "jira_search"] {
        let mut world = ticket();
        world["missing_tool"] = json!(tool);
        let bridge = Bridge::start(Over::Http, world).await;
        let (read, found) = (bridge.read("PROJ-7").await, bridge.search().await);
        assert_eq!(read.reason, Some(Reason::NoAccess), "{tool}: {read:?}");
        let why = if tool == "jira_search" { found.detail } else { read.detail };
        assert!(why.unwrap().contains(&format!("offers no {tool} tool")));
    }
}

#[tokio::test]
async fn a_moved_ticket_is_named_only_when_the_bound_site_answered() {
    let mut moved = issue(BASE, 9, "Elsewhere", "new");
    moved["key"] = json!("OTHER-9");
    moved["asked"] = json!("PROJ-7");
    let mut bridge = Bridge::start(Over::Http, world(BASE, vec![moved])).await;
    let read = bridge.read("PROJ-7").await;
    assert_eq!((read.verdict, read.reason), (Verdict::Inaccessible, Some(Reason::Moved)), "{read:?}");
    assert!(read.detail.unwrap().contains("read OTHER-9 by its own key"));
    for elsewhere in ["https://jira.other.example/jira", "https://jira.acme.example", "https://"] {
        bridge.set("self_base", json!(elsewhere));
        let read = bridge.read("PROJ-7").await;
        assert_eq!((read.verdict, read.reason), (Verdict::Inaccessible, Some(Reason::WrongSite)), "{read:?}");
        let detail = read.detail.unwrap();
        assert!(!detail.contains("OTHER-9") && detail.contains("point trackers.sites"), "{detail}");
    }
}

#[tokio::test]
async fn a_search_that_cannot_show_its_reach_is_never_complete() {
    let children = |n: u32| (1..=n).map(|n| issue(BASE, n, "Child", "new")).collect::<Vec<_>>();
    let mut bridge = Bridge::start(Over::Http, world(BASE, children(3))).await;
    for (name, value, needle) in [
        ("search_changes", json!({"issues": [], "total": 0}), "did not find PROJ-1 itself"),
        ("search_changes", json!({"total": 900}), "no new issue in project PROJ"),
        ("search_changes", json!({"total": 1}), "does not know"),
        ("search_changes", json!({"start_at": 50}), "does not know"),
        ("search_changes", json!({"total": -1, "max_results": 7}), "does not know"),
        ("search_changes", json!({"total": null}), "does not know"),
    ] {
        bridge.set(name, value.clone());
        let found = bridge.search().await;
        assert_ne!(found.verdict, Verdict::Complete, "{value}: {found:?}");
        assert!(found.detail.as_deref().unwrap().contains(needle), "{value}: {found:?}");
    }
    let many = Bridge::start(Over::Http, world(BASE, children(MAX_CANDIDATES as u32 + 40))).await;
    let found = many.search().await;
    assert_eq!((found.verdict, found.candidates.len()), (Verdict::Partial, MAX_CANDIDATES), "{:?}", found.detail);
}

#[tokio::test]
async fn a_cloud_gateway_answer_counts_only_for_the_sites_own_cloud_id() {
    let gateway = format!("https://api.atlassian.com/ex/jira/{CLOUD_ID}");
    let mut site = world(CLOUD_BASE, vec![issue(CLOUD_BASE, 1, "The map", "new"), cloud_issue()]);
    site["self_base"] = json!(gateway);
    for (tenant, want) in [
        (Some(CLOUD_ID), (Verdict::Complete, None)),
        (Some("99999999-2222-3333-4444-555555555555"), (Verdict::Inaccessible, Some(Reason::WrongSite))),
        (None, (Verdict::Inaccessible, Some(Reason::Unreachable))),
    ] {
        let bridge = Bridge::start(Over::Http, site.clone()).await;
        bridge.h.jira.put_tenant(CLOUD, tenant);
        let (read, found) = (bridge.read("PROJ-9").await, bridge.search().await);
        assert_eq!((read.verdict, read.reason), want, "{tenant:?}: {read:?}");
        assert_eq!((found.verdict, found.reason), want, "{tenant:?}: {found:?}");
    }
    let mut server = world(BASE, vec![full(BASE)]);
    server["self_base"] = json!(gateway);
    let read = Bridge::start(Over::Http, server).await.read("PROJ-7").await;
    assert_eq!(read.reason, Some(Reason::WrongSite), "a server site has no cloud id: {read:?}");
}

#[tokio::test]
async fn a_cloud_description_the_service_cannot_carry_over_holds_the_read() {
    for (html, needle) in [
        (json!("<h2>Flow</h2><p>Blocked by:</p>"), "lost an issue key"),
        (json!("<h2>Flow</h2><!-- ADF macro (type = 'table') -->"), "can't read in full"),
        (Value::Null, "left the rendered description out"),
    ] {
        let mut ticket = cloud_issue();
        ticket["html"] = html.clone();
        let bridge = Bridge::start(Over::Http, world(CLOUD_BASE, vec![ticket])).await;
        let read = bridge.read("PROJ-9").await;
        assert_eq!((read.verdict, gaps(&read)), (Verdict::Partial, vec!["description"]), "{html}: {read:?}");
        assert!(read.detail.as_deref().unwrap().contains(needle), "{html}: {read:?}");
    }
    for (html, markdown, whole) in [
        ("<p>Blocked by:</p>", "Blocked by:", false),
        ("<p></p>", "Blocked by: PROJ-3", false),
        ("<p><img src=\"/a.png\"/></p>", "![](a.png)", true),
    ] {
        let mut ticket = cloud_issue();
        ticket["html"] = json!(html);
        ticket["markdown"] = json!(markdown);
        ticket["searched"] = json!({"description": null});
        let bridge = Bridge::start(Over::Http, world(CLOUD_BASE, vec![ticket])).await;
        let read = bridge.read("PROJ-9").await;
        assert_eq!(read.verdict == Verdict::Complete, whole, "{html}: {read:?}");
        assert_eq!(gaps(&read).contains(&"description"), !whole, "{html}: {read:?}");
    }
}

#[tokio::test]
async fn a_bound_site_asks_no_agent_and_leaves_cli_sites_alone() {
    const OTHER: &str = "jira.other.example";
    let mut bridge = Bridge::start(Over::Http, world(BASE, vec![full(BASE)])).await;
    bridge.set("errors", json!({"jira_get_issue": "boom", "jira_search": "boom"}));
    bridge.h.wf(TICKET, "join", json!({"parent": inspan::board::BOARD, "label": "PROJ-7", "role": "ticket"})).await;
    let read = bridge.h.app.wf.read_jira_for("PROJ-7", Some(TICKET.into())).await.unwrap();
    assert_eq!((read.reason, &read.request), (Some(Reason::Unreachable), &None), "{read:?}");
    let map = JiraRef { site: SITE.into(), key: "PROJ-1".into() };
    let found = bridge.h.app.wf.search_jira_backlinks(&map, Some(TICKET.into())).await.unwrap();
    assert_eq!((found.reason, &found.request), (Some(Reason::Unreachable), &None), "{found:?}");
    assert!(bridge.h.app.store.jira_requests().unwrap().is_empty(), "no agent was asked");

    let mut both = trackers(SITE, bound());
    both["sites"][OTHER] = json!({"cli": "jira-other"});
    let upstream = json!({"name": "atlassian", "transport": "http", "http": {"url": "http://127.0.0.1:9/mcp"}});
    let h = H::build(Vec::new(), Config::from_value(json!({"upstreams": [upstream], "trackers": both})).unwrap());
    h.jira.set_bound(SITE, Bound::Unread);
    h.jira.put(OTHER, jira_issue("https://jira.other.example", "DEMO-3", "Elsewhere", "Done", "done"));
    let read = h.app.wf.read_jira("https://jira.other.example/browse/DEMO-3").await.unwrap();
    assert_eq!(read.verdict, Verdict::Complete, "a bound site has no CLI login to compare: {read:?}");
    let down = h.app.wf.read_jira("PROJ-7").await.unwrap();
    assert_eq!((down.verdict, down.reason), (Verdict::Inaccessible, Some(Reason::Unreachable)), "{down:?}");
    assert!(down.detail.unwrap().contains("upstream atlassian is unavailable"));
}

#[tokio::test]
async fn an_outage_serves_the_last_read_as_stale_and_a_refusal_drops_it() {
    let mut bridge = Bridge::start(Over::Http, world(BASE, vec![issue(BASE, 9, "Ship it", "done")])).await;
    assert!(bridge.read("PROJ-9").await.done());
    bridge.set("errors", json!({"jira_get_issue": "boom"}));
    let stale = bridge.read("PROJ-9").await;
    assert_eq!((stale.verdict, stale.reason, stale.done()), (Verdict::Stale, Some(Reason::Unreachable), false));
    bridge.set("errors", json!({"jira_get_issue": "Authentication failed for Jira API (403)."}));
    assert_eq!(bridge.read("PROJ-9").await.reason, Some(Reason::Denied));
    bridge.set("errors", json!({"jira_get_issue": "boom"}));
    let after = bridge.read("PROJ-9").await;
    assert_eq!((after.verdict, after.ticket), (Verdict::Inaccessible, None), "a denied read never comes back");

    bridge.set("errors", Value::Null);
    assert!(bridge.read("PROJ-9").await.done());
    let file = bridge.h.dir.path().join("inspan-config.json");
    std::fs::write(&file, json!({"trackers": trackers(SITE, json!({"cli": "jira-acme"}))}).to_string()).unwrap();
    bridge.h.app.wf.set_config_path(file);
    bridge.h.app.wf.reload_config().await.unwrap();
    bridge.h.jira.set_down(SITE, true);
    let moved = bridge.read("PROJ-9").await;
    assert_eq!(
        (moved.verdict, moved.ticket),
        (Verdict::Inaccessible, None),
        "the CLI never serves the upstream's read"
    );
}
