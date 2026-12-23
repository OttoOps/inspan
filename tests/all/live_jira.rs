use std::time::{Duration, Instant};

use crate::common::*;
use crate::map_run::{keys, preview, runs, start};
use inspan::config::Config;
use inspan::doctor;
use inspan::fake::project;
use serde_json::{Value, json};

const SITE: &str = "INSPAN_LIVE_JIRA_SITE";
const MAP: &str = "INSPAN_LIVE_JIRA_MAP";
const FIELDS: &str = "summary,description,status,parent,subtasks,issuelinks";

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} for the live Jira test"))
}

fn mapped(site: &str, scope: &str, access: Value, upstreams: Value) -> H {
    let config = json!({
        "maxTicketsTotal": 8,
        "flow": {"maxTickets": 2, "launch": "ask"},
        "upstreams": upstreams,
        "trackers": {"jira": {scope: {"project": "p-widgets", "site": site}}, "sites": {site: access}}
    });
    let h = H::build(Vec::new(), Config::from_value(config).unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h
}

struct Rest {
    client: reqwest::Client,
    base: String,
    cloud: bool,
}

impl Rest {
    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Value {
        let api = if self.cloud { 3 } else { 2 };
        let url = reqwest::Url::parse_with_params(&format!("{}/rest/api/{api}/{path}", self.base), query).unwrap();
        self.client.get(url).send().await.unwrap().error_for_status().unwrap().json().await.unwrap()
    }

    async fn fill(&self, h: &H, site: &str, scope: &str, map: &str) {
        let jql = format!(r#"project = "{scope}" AND description ~ "\"{map}\"" ORDER BY key ASC"#);
        let path = if self.cloud { "search/jql" } else { "search" };
        let found = self.get(path, &[("jql", &jql), ("fields", "summary,status"), ("maxResults", "100")]).await;
        let found = found["issues"].as_array().unwrap().clone();
        let top = self.get(&format!("issue/{map}"), &[("fields", FIELDS)]).await;
        let subtasks = top["fields"]["subtasks"].as_array().unwrap().iter();
        let linked = top["fields"]["issuelinks"].as_array().unwrap().iter();
        let linked = linked.flat_map(|l| [&l["inwardIssue"], &l["outwardIssue"]]);
        let mut wanted: Vec<String> =
            subtasks.chain(linked).chain(&found).filter_map(|i| i["key"].as_str().map(String::from)).collect();
        wanted.sort();
        wanted.dedup();
        h.jira.put(site, top);
        for key in wanted {
            h.jira.put(site, self.get(&format!("issue/{key}"), &[("fields", FIELDS)]).await);
        }
        h.jira.put_backlinks(site, map, found);
    }
}

#[tokio::test]
#[ignore = "live Jira: set INSPAN_LIVE_JIRA_SITE to a public site and INSPAN_LIVE_JIRA_MAP to an issue there with open subtasks; needs uvx"]
async fn a_public_map_runs_through_mcp_atlassian_as_jiras_own_answers_do() {
    let (site, map) = (var(SITE), var(MAP));
    let (base, scope) = (format!("https://{site}"), map.split('-').next().unwrap());
    let upstream = json!({
        "name": "atlassian", "transport": "stdio", "allow": ["jira_get_issue", "jira_search"],
        "stdio": {"command": "uvx", "args": ["mcp-atlassian==0.24.11"],
                  "env": {"JIRA_URL": base, "ATLASSIAN_EXTERNAL_AUTH_ENABLE": "true", "READ_ONLY_MODE": "true"}}
    });
    let access = json!({"upstream": "atlassian", "adapter": "mcp-atlassian"});
    let h = mapped(&site, scope, access, json!([upstream]));
    let at = Instant::now();
    h.app.upstreams.tools().await;
    println!("connected in {:?}", at.elapsed());
    let checked = doctor::jira_sites(Some(&h.config), Some(&h.app.health()));
    assert!(checked.problems.is_empty() && checked.warnings.is_empty(), "{checked:?}");

    let at = Instant::now();
    let launch = result(&h.exec(&format!("async () => wf.launchTicket({{ issue: '{base}/browse/{map}' }})")).await);
    println!("launched in {:?}: {}", at.elapsed(), launch["epicRun"]["preview"]["verdict"]);
    assert!(at.elapsed() < Duration::from_secs(14), "Launch kept its limit");

    let at = Instant::now();
    let shown = preview(&h, &map).await;
    println!("previewed {} children in {:?}: {}", shown["children"], at.elapsed(), shown["verdict"]);
    let by_jira = mapped(&site, scope, json!({"cli": "jira"}), json!([]));
    let client = reqwest::Client::new();
    let rest = Rest { client, base: base.clone(), cloud: site.ends_with(".atlassian.net") };
    rest.fill(&by_jira, &site, scope, &map).await;
    assert_eq!(shown, preview(&by_jira, &map).await);
    assert_eq!(launch["epicRun"]["preview"]["membership"], shown["membership"], "{launch:#}");

    let run = result(&start(&h, &map, &shown["membership"]).await);
    println!("started {:?}", keys(&run["preview"]["start"]));
    h.app.wf.refresh_map_runs().await;
    assert_eq!(runs(&h)[0]["state"], "active");
    assert!(h.app.store.jira_requests().unwrap().is_empty() && h.jira.calls().is_empty());
}
