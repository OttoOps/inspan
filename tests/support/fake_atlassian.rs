use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

pub struct FakeAtlassian {
    world: PathBuf,
}

impl FakeAtlassian {
    pub fn at(world: impl Into<PathBuf>) -> FakeAtlassian {
        FakeAtlassian { world: world.into() }
    }

    fn world(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(&self.world).unwrap()).unwrap()
    }

    pub fn log(world: &Path) -> PathBuf {
        world.with_extension("calls")
    }

    pub fn tools(&self) -> Vec<Value> {
        let world = self.world();
        let tool = |name: &str, required: &str, takes: &[&str]| {
            let kept = takes.iter().filter(|a| world["dropped_arguments"][name] != **a);
            let properties: Map<String, Value> = kept
                .map(|a| (a.to_string(), world["argument_schemas"].get(a).unwrap_or(&argument(a)).clone()))
                .collect();
            json!({"name": name, "description": name, "annotations": {"readOnlyHint": true},
                   "inputSchema": {"type": "object", "properties": properties, "required": [required]}})
        };
        let get = ["issue_key", "fields", "expand", "comment_limit", "properties", "update_history"];
        let search = ["jql", "fields", "limit", "start_at", "projects_filter", "expand", "page_token"];
        let mut tools = vec![
            tool("jira_get_issue", "issue_key", &get),
            tool("jira_search", "jql", &search),
            tool("jira_delete_issue", "issue_key", &["issue_key"]),
        ];
        tools.retain(|t| world["missing_tool"] != t["name"]);
        tools
    }

    #[allow(dead_code)]
    pub fn delay(&self, name: &str, args: &Value) -> std::time::Duration {
        let delays = &self.world()["delays"];
        let own = delays[args["issue_key"].as_str().unwrap_or_default()].as_u64();
        std::time::Duration::from_millis(own.or(delays[name].as_u64()).unwrap_or(0))
    }

    pub fn call(&self, name: &str, args: &Value) -> Value {
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(Self::log(&self.world)).unwrap();
        writeln!(log, "{}", json!([name, args])).unwrap();
        let world = self.world();
        let errors = &world["errors"];
        let backlinks = args["jql"].as_str().is_some_and(|jql| jql.starts_with("project = "));
        if let Some(error) = errors["backlinks"].as_str().filter(|_| backlinks) {
            return json!({"isError": true, "content": [{"type": "text", "text": error}]});
        }
        if let Some(error) = errors[name].as_str().or(errors[args["issue_key"].as_str().unwrap_or_default()].as_str()) {
            return json!({"isError": true, "content": [{"type": "text", "text": error}]});
        }
        let text = match world["answers"][name].as_str() {
            Some(text) => text.to_string(),
            None => match name {
                "jira_get_issue" => get_issue(&world, args),
                "jira_search" => search(&world, args),
                _ => Err(format!("{name} must never run")),
            }
            .map_or_else(|error| format!("\u{0}{error}"), |v| v.to_string()),
        };
        match text.strip_prefix('\u{0}') {
            Some(error) => json!({"isError": true, "content": [{"type": "text", "text": error}]}),
            None => json!({"content": [{"type": "text", "text": text}], "structuredContent": {"result": text}}),
        }
    }
}

fn argument(name: &str) -> Value {
    match name {
        "fields" => json!({"type": "string", "default": "summary"}),
        "expand" | "page_token" | "projects_filter" => {
            json!({"anyOf": [{"type": "string"}, {"type": "null"}], "default": null})
        }
        "comment_limit" => json!({"type": "integer", "minimum": 0, "maximum": 100}),
        "limit" => json!({"type": "integer", "minimum": 1}),
        "update_history" => json!({"type": "boolean"}),
        "issue_key" | "jql" => json!({"type": "string"}),
        _ => json!({}),
    }
}

fn issues(world: &Value) -> &Vec<Value> {
    world["issues"].as_array().unwrap()
}

fn get_issue(world: &Value, args: &Value) -> Result<Value, String> {
    if args["update_history"] != false {
        return Err("a read must not record a visit".into());
    }
    let key = args["issue_key"].as_str().unwrap();
    let found = issues(world).iter().find(|i| i["asked"].as_str().or(i["key"].as_str()) == Some(key));
    let issue = found.ok_or_else(|| format!("Error calling tool 'get_issue': Issue {key} not found."))?;
    let mut shown = simplified(world, issue, args["fields"].as_str().unwrap(), "2");
    if shown.contains_key("description") {
        shown.insert(
            "description".into(),
            json!(issue["markdown"].as_str().unwrap_or("- - Flow\n```\nlossy Markdown\n```")),
        );
    }
    if let Some(html) = issue["html"].as_str()
        && args["expand"] == "renderedFields"
    {
        shown.insert("rendered_fields".into(), json!({"description": html}));
    }
    Ok(Value::Object(shown))
}

fn simplified(world: &Value, issue: &Value, fields: &str, api: &str) -> Map<String, Value> {
    let base = world["self_base"].as_str().unwrap_or(world["base"].as_str().unwrap());
    let wants = |name: &str| fields.split(',').any(|f| f == name) && issue["left_out"] != name;
    let mut out = Map::from_iter([("id".to_string(), issue["id"].clone()), ("key".to_string(), issue["key"].clone())]);
    let shown = &issue["fields"];
    if wants("summary") {
        out.insert("summary".into(), shown["summary"].clone());
    }
    if wants("url") {
        out.insert("url".into(), json!(format!("{base}/rest/api/{api}/issue/{}", issue["id"].as_str().unwrap())));
        out.insert(
            "browse_url".into(),
            json!(format!("{}/browse/{}", world["base"].as_str().unwrap(), issue["key"].as_str().unwrap())),
        );
    }
    let description = issue["plain"].as_str().or(shown["description"].as_str());
    if let Some(text) = description.filter(|t| wants("description") && !t.is_empty()) {
        out.insert("description".into(), json!(text));
    }
    if wants("status") {
        out.insert("status".into(), status(&shown["status"]));
    }
    if wants("updated") {
        out.insert("updated".into(), json!("2026-12-01 09:00:00 UTC"));
    }
    if wants("parent") && shown["parent"].is_object() {
        out.insert("parent".into(), shown["parent"].clone());
    }
    if wants("subtasks") && shown["subtasks"].as_array().is_some_and(|s| !s.is_empty()) {
        out.insert("subtasks".into(), shown["subtasks"].clone());
    }
    if wants("issuelinks") && shown["issuelinks"].as_array().is_some_and(|s| !s.is_empty()) {
        let links = shown["issuelinks"].as_array().unwrap().iter().map(|link| {
            let mut out = Map::from_iter([("type".to_string(), link["type"].clone())]);
            for (from, to) in [("inwardIssue", "inward_issue"), ("outwardIssue", "outward_issue")] {
                if link[from].is_object() {
                    let mut other = link[from].clone();
                    other["fields"]["status"] = status(&other["fields"]["status"]);
                    out.insert(to.into(), other);
                }
            }
            Value::Object(out)
        });
        out.insert("issuelinks".into(), links.collect());
    }
    out
}

fn status(rest: &Value) -> Value {
    let (category, color) = match rest["statusCategory"]["key"].as_str() {
        Some("new") => ("To Do", "default"),
        Some("indeterminate") => ("In Progress", "inprogress"),
        Some("done") => ("Done", "success"),
        _ => ("", ""),
    };
    json!({"name": rest["name"], "category": category, "color": color})
}

fn search(world: &Value, args: &Value) -> Result<Value, String> {
    let (jql, fields) = (args["jql"].as_str().unwrap(), args["fields"].as_str().unwrap());
    if jql.contains("id = ") && world["projects_filter"].is_string() {
        return Err("Error searching issues: JQL issue ID cannot be checked against the configured JIRA_PROJECTS_FILTER. Use issue keys while the filter is set.".into());
    }
    let quoted = |after: &str| jql.split(after).nth(1).map(|rest| rest.split('"').next().unwrap().to_string());
    let number = |key: &str| key.rsplit_once('-').and_then(|(_, n)| n.parse::<u64>().ok()).unwrap_or(0);
    let mut found: Vec<Value> = match quoted(r#"project = ""#) {
        Some(project) => {
            let map = quoted(r#"key = ""#).unwrap();
            assert!(jql.contains(&format!(r#"(description ~ "\"{map}\"" OR key = "{map}")"#)), "{jql}");
            assert!(jql.ends_with(" ORDER BY key ASC"), "{jql}");
            let after = quoted(r#"key > ""#).map_or(0, |k| number(&k));
            let named = |i: &&Value| i["key"] == *map || world["found"].as_array().unwrap().contains(&i["key"]);
            let kept = issues(world).iter().filter(named).filter(|i| {
                let key = i["key"].as_str().unwrap();
                key.starts_with(&format!("{project}-")) && number(key) > after
            });
            kept.cloned().collect()
        }
        None => {
            let id = jql.split("id = ").nth(1).unwrap().split([' ', ')']).next().unwrap();
            let own = issues(world).iter().find(|i| i["id"] == id).ok_or("no such issue")?;
            let empty = own["fields"]["description"].is_null();
            let mut out = vec![];
            if empty || !jql.contains("description is EMPTY") {
                out.push(own.clone());
            }
            let links = own["fields"]["issuelinks"].as_array().unwrap();
            let linked =
                links.iter().map(|l| if l["inwardIssue"].is_object() { &l["inwardIssue"] } else { &l["outwardIssue"] });
            let asks = |text: &str| jql.contains(&format!("{text}(\"{}\")", own["key"].as_str().unwrap()));
            if asks("issue in linkedIssues") {
                out.extend(linked.cloned());
            }
            if jql.contains("AND issuetype in subTaskIssueTypes()") {
                out.extend(own["fields"]["subtasks"].as_array().unwrap().iter().cloned());
            }
            out
        }
    };
    found.sort_by_key(|i| number(i["key"].as_str().unwrap()));
    let limit = args["limit"].as_u64().unwrap().min(50) as usize;
    let total = found.len();
    found.truncate(limit);
    let cloud = world["cloud"] == true;
    let api = if cloud { "3" } else { "2" };
    let shown: Vec<Value> =
        found.iter().map(|i| with_updates(world, i, simplified(world, &filled(i), fields, api))).collect();
    let mut answer =
        json!({"total": if cloud { -1 } else { total as i64 }, "start_at": 0, "max_results": limit, "issues": shown});
    if cloud && total > limit {
        answer["next_page_token"] = json!("next");
    }
    if let Some(changes) = world["search_changes"].as_object() {
        for (name, value) in changes {
            answer[name] = value.clone();
        }
    }
    Ok(answer)
}

fn with_updates(world: &Value, issue: &Value, mut shown: Map<String, Value>) -> Value {
    if world["changing"] == issue["key"] && shown.contains_key("updated") {
        shown.insert("updated".into(), json!("2026-12-01 09:00:07 UTC"));
    }
    for (name, value) in issue["searched"].as_object().into_iter().flatten() {
        match value {
            Value::Null => shown.remove(name),
            value => shown.insert(name.clone(), value.clone()),
        };
    }
    Value::Object(shown)
}

fn filled(issue: &Value) -> Value {
    let mut issue = issue.clone();
    issue["id"] = json!(issue["id"].as_str().unwrap_or("90001"));
    issue
}
