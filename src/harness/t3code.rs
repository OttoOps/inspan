use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{
    Capabilities, Delivery, Features, Harness, HarnessError, Interrupt, Launch, LaunchStatus, Launched, ListThreads,
    Message, ModelSelection, Organize, Page, Project, ReadThread, Repository, Result, Thread, ThreadRead, View,
};
use crate::t3::{BoxFut, T3Client};

pub struct T3CodeHarness {
    t3: Arc<dyn T3Client>,
}

impl T3CodeHarness {
    pub fn new(t3: Arc<dyn T3Client>) -> T3CodeHarness {
        T3CodeHarness { t3 }
    }

    async fn call(&self, tool: &str, args: Value) -> Result<Value> {
        Ok(self.t3.call(tool, args).await?)
    }
}

fn parse<T: DeserializeOwned>(tool: &str, what: &str, v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| HarnessError::Malformed(format!("{tool} returned a malformed {what}: {e}")))
}

const LAUNCH: &str = "t3_thread_launch";
const LAUNCH_STATUS: &str = "t3_thread_launch_status";

fn launched(r: &Value) -> Result<Launched> {
    let Some(thread_id) = r["threadId"].as_str() else {
        let shown = crate::t3::truncate_chars(&r.to_string(), 200);
        return Err(HarnessError::Malformed(format!("{LAUNCH} returned no threadId: {shown}")));
    };
    let text = |k: &str| r[k].as_str().map(String::from);
    Ok(Launched { thread_id: thread_id.into(), link: text("link"), status: text("status"), run_id: text("runId") })
}

fn is_missing_tool_error(msg: &str, tool: &str) -> bool {
    let lower = msg.to_lowercase();
    let tool = tool.to_lowercase();
    let mut body = lower.trim();
    if let Some(rest) = body.strip_prefix(&format!("{tool}:")) {
        body = rest.trim();
    }
    for prefix in ["mcp error -32601:", "mcp error -32602:", "invalid params:"] {
        if let Some(rest) = body.strip_prefix(prefix) {
            body = rest.trim();
        }
    }
    let body = body.trim_end_matches('.');
    if matches!(body, "unknown tool" | "tool not found" | "method not found" | "no such tool" | "unsupported tool") {
        return true;
    }
    [tool.clone(), format!("'{tool}'"), format!("\"{tool}\""), format!("`{tool}`")].iter().any(|name| {
        body == format!("tool {name} not found")
            || body == format!("tool {name} was not found")
            || body == format!("tool {name} is not registered")
            || body == format!("tool {name} is not supported")
            || body == format!("unknown tool {name}")
            || body == format!("unknown tool: {name}")
            || body == format!("tool not found: {name}")
            || body == format!("no such tool {name}")
            || body == format!("no such tool: {name}")
            || body == format!("unsupported tool {name}")
            || body == format!("unsupported tool: {name}")
            || body == format!("fake t3 has no tool {name}")
    })
}

fn non_empty_thread_id(v: Option<&Value>, label: &str) -> Result<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
        Some(_) => Err(HarnessError::Malformed(format!("{LAUNCH_STATUS} returned an invalid {label}"))),
    }
}

const THREAD_METADATA_KEYS: &[&str] =
    &["thread", "threadId", "link", "runId", "latestRunId", "threadStatus", "archived"];

fn parse_launch_status(r: &Value) -> Result<LaunchStatus> {
    let Some(obj) = r.as_object() else {
        return Err(HarnessError::Malformed(format!("{LAUNCH_STATUS} returned a non-object payload")));
    };
    let Some(status) = obj.get("status").and_then(Value::as_str) else {
        return Err(HarnessError::Malformed(format!("{LAUNCH_STATUS} returned missing or non-string status")));
    };
    let has_thread_metadata = THREAD_METADATA_KEYS.iter().any(|k| obj.get(*k).is_some_and(|v| !v.is_null()));
    match status {
        "found" => {
            let nested = match obj.get("thread") {
                None | Some(Value::Null) => None,
                Some(Value::Object(map)) => Some(map),
                Some(_) => {
                    return Err(HarnessError::Malformed(format!("{LAUNCH_STATUS} returned a non-object thread field")));
                }
            };
            let flat_id = non_empty_thread_id(obj.get("threadId"), "threadId")?;
            let nested_id = non_empty_thread_id(nested.and_then(|t| t.get("threadId")), "thread.threadId")?;
            let thread_id = match (flat_id, nested_id) {
                (Some(a), Some(b)) if a != b => {
                    return Err(HarnessError::Malformed(format!(
                        "{LAUNCH_STATUS} returned conflicting threadId values"
                    )));
                }
                (Some(a), _) | (None, Some(a)) => a,
                (None, None) => {
                    return Err(HarnessError::Malformed(format!(
                        "{LAUNCH_STATUS} returned found without a non-empty threadId"
                    )));
                }
            };
            let text_in = |key: &str| {
                obj.get(key)
                    .and_then(Value::as_str)
                    .or_else(|| nested.and_then(|t| t.get(key)).and_then(Value::as_str))
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            };
            let thread_status = obj
                .get("threadStatus")
                .and_then(Value::as_str)
                .or_else(|| nested.and_then(|t| t.get("status")).and_then(Value::as_str))
                .filter(|s| !s.is_empty())
                .map(String::from);
            let run_id = text_in("runId").or_else(|| text_in("latestRunId"));
            Ok(LaunchStatus::Found(Launched { thread_id, link: text_in("link"), status: thread_status, run_id }))
        }
        "in_flight" | "pending" | "rejected" | "not_found" if has_thread_metadata => {
            Err(HarnessError::Malformed(format!("{LAUNCH_STATUS} returned a non-found status with thread metadata")))
        }
        "in_flight" | "pending" => Ok(LaunchStatus::InFlight),
        "rejected" => {
            let reason = ["error", "reason", "message"]
                .iter()
                .find_map(|k| obj.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from));
            Ok(LaunchStatus::Rejected(reason))
        }
        "not_found" => Ok(LaunchStatus::NotFound),
        _ => Err(HarnessError::Malformed(format!("{LAUNCH_STATUS} returned an unrecognized status"))),
    }
}

fn cursor_out(v: &Value) -> Option<String> {
    match v {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn cursor_in(c: &str) -> Value {
    c.parse::<u64>().map_or_else(|_| json!(c), |n| json!(n))
}

fn project(tool: &str, raw: &Value) -> Result<Project> {
    let id = &raw["repositoryIdentity"];
    let repository = id.is_object().then(|| Repository {
        canonical_key: id["canonicalKey"].as_str().map(String::from),
        owner: id["owner"].as_str().map(String::from),
        name: id["name"].as_str().map(String::from),
        web_url: id["webUrl"].as_str().map(String::from),
        remote_url: id["locator"]["remoteUrl"].as_str().map(String::from),
    });
    let text = |k: &str| raw[k].as_str().map(String::from);
    Ok(Project {
        id: text("id").ok_or_else(|| HarnessError::Malformed(format!("{tool} returned a project with no id")))?,
        title: text("title").unwrap_or_default(),
        workspace_root: text("workspaceRoot"),
        repository,
        archived_at: text("archivedAt"),
        deleted_at: text("deletedAt"),
    })
}

fn send_args(send: &Message) -> Value {
    let mode = match send.delivery {
        Delivery::Auto => "auto",
        Delivery::Queue => "queue",
    };
    let mut args = json!({"threadId": send.thread_id, "message": send.message, "mode": mode});
    if let Some(id) = &send.client_request_id {
        args["clientRequestId"] = json!(id);
    }
    args
}

fn organize_action(action: Organize) -> &'static str {
    match action {
        Organize::Settle => "settle",
        Organize::Unsettle => "unsettle",
        Organize::Archive => "archive",
    }
}

impl Harness for T3CodeHarness {
    fn name(&self) -> &'static str {
        "t3code"
    }

    fn capabilities<'a>(&'a self, search: Option<&'a str>) -> BoxFut<'a, Result<Capabilities>> {
        Box::pin(async move {
            let args = search.map_or_else(|| json!({}), |s| json!({"search": s}));
            let r = self.call("orchestrator_capabilities", args).await?;
            parse("orchestrator_capabilities", "capability list", r)
        })
    }

    fn list_projects<'a>(&'a self, cursor: Option<&'a str>, limit: u32) -> BoxFut<'a, Result<Page<Project>>> {
        Box::pin(async move {
            const TOOL: &str = "t3_project_list";
            let mut args = json!({"limit": limit});
            if let Some(c) = cursor {
                args["cursor"] = cursor_in(c);
            }
            let r = self.call(TOOL, args).await?;
            let items =
                r["projects"].as_array().into_iter().flatten().map(|p| project(TOOL, p)).collect::<Result<_>>()?;
            Ok(Page { items, next_cursor: cursor_out(&r["nextCursor"]), total: None })
        })
    }

    fn list_threads<'a>(&'a self, query: &'a ListThreads) -> BoxFut<'a, Result<Page<Thread>>> {
        Box::pin(async move {
            const TOOL: &str = "t3_thread_list";
            let mut args = match &query.project_id {
                Some(p) => json!({"projectId": p}),
                None => json!({"allProjects": true}),
            };
            if !query.statuses.is_empty() {
                args["statuses"] = json!(query.statuses);
            }
            if let Some(l) = query.limit {
                args["limit"] = json!(l);
            }
            if let Some(c) = &query.cursor {
                args["cursor"] = cursor_in(c);
            }
            if query.include_subagents {
                args["includeSubagents"] = json!(true);
            }
            let r = self.call(TOOL, args).await?;
            let threads =
                r.get("threads").ok_or_else(|| HarnessError::Malformed(format!("{TOOL}: missing threads array")))?;
            let items = parse(TOOL, "thread list", threads.clone())?;
            let next_cursor = match r.get("nextCursor") {
                Some(Value::Null) => None,
                Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
                Some(Value::Number(n)) if n.as_u64().is_some() => Some(n.to_string()),
                Some(other) => {
                    return Err(HarnessError::Malformed(format!(
                        "{TOOL}: nextCursor must be a non-empty string, integer, or null (got {other})"
                    )));
                }
                None => return Err(HarnessError::Malformed(format!("{TOOL}: missing nextCursor"))),
            };
            let total = match r.get("total") {
                Some(v) if v.as_u64().is_some() => v.as_u64(),
                Some(other) => {
                    return Err(HarnessError::Malformed(format!(
                        "{TOOL}: total must be a non-negative integer (got {other})"
                    )));
                }
                None => return Err(HarnessError::Malformed(format!("{TOOL}: missing total"))),
            };
            Ok(Page { items, next_cursor, total })
        })
    }

    fn read_thread<'a>(&'a self, read: &'a ReadThread) -> BoxFut<'a, Result<ThreadRead>> {
        Box::pin(async move {
            let mut args = json!({"threadId": read.thread_id});
            if let Some(v) = read.view {
                args["view"] = json!(match v {
                    View::Messages => "messages",
                    View::Activity => "activity",
                });
            }
            if let Some(item_id) = &read.item_id {
                args["itemId"] = json!(item_id);
            }
            if let Some(after) = read.after_position {
                args["afterPosition"] = json!(after);
            }
            for (k, v) in [
                ("limit", read.limit.map(u64::from)),
                ("maxCharsPerItem", read.max_chars_per_item.map(u64::from)),
                ("textOffset", read.text_offset),
                ("beforePosition", read.before_position),
                ("runLimit", read.run_limit.map(u64::from)),
            ] {
                if let Some(v) = v {
                    args[k] = json!(v);
                }
            }
            let r = self.call("t3_thread_read", args).await?;
            let items_present = r.get("items").is_some_and(Value::is_array);
            let mut parsed: ThreadRead = parse("t3_thread_read", "thread", r)?;
            parsed.items_present = items_present;
            Ok(parsed)
        })
    }

    fn launch_thread<'a>(&'a self, launch: &'a Launch) -> BoxFut<'a, Result<Launched>> {
        Box::pin(async move {
            let args = serde_json::to_value(launch).map_err(|e| HarnessError::Malformed(e.to_string()))?;
            launched(&self.call(LAUNCH, args).await?)
        })
    }

    fn launch_checked<'a>(
        &'a self,
        launch: &'a Launch,
        before: &'a mut crate::t3::BeforePost<'_>,
    ) -> BoxFut<'a, Result<Launched>> {
        Box::pin(async move {
            let args = serde_json::to_value(launch).map_err(|e| HarnessError::Malformed(e.to_string()))?;
            launched(&self.t3.call_checked(LAUNCH, args, before).await?)
        })
    }

    fn send<'a>(&'a self, send: &'a Message) -> BoxFut<'a, Result<()>> {
        Box::pin(async move { self.call("t3_thread_send", send_args(send)).await.map(drop) })
    }

    fn send_checked<'a>(
        &'a self,
        send: &'a Message,
        before: &'a mut crate::t3::BeforePost<'_>,
    ) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            self.t3.call_checked("t3_thread_send", send_args(send), before).await?;
            Ok(())
        })
    }

    fn organize<'a>(&'a self, thread_id: &'a str, action: Organize) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            let args = json!({"threadId": thread_id, "action": organize_action(action)});
            self.call("t3_thread_organize", args).await.map(drop)
        })
    }

    fn archive_checked<'a>(
        &'a self,
        thread: &'a str,
        before: &'a mut crate::t3::BeforePost<'_>,
    ) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            let args = json!({"threadId": thread, "action": "archive"});
            self.t3.call_checked("t3_thread_organize", args, before).await?;
            Ok(())
        })
    }

    fn expected_launch_id(&self, request: &str) -> Option<String> {
        self.t3.expected_launch_id(request)
    }

    fn features(&self) -> Features {
        Features { interrupt: true, pool_moves: true }
    }

    fn interrupt<'a>(&'a self, interrupt: &'a Interrupt) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            let mut args = json!({"threadId": interrupt.thread_id, "stop": true});
            if let Some(r) = &interrupt.reason {
                args["reason"] = json!(r);
            }
            if let Some(id) = &interrupt.client_request_id {
                args["clientRequestId"] = json!(id);
            }
            self.call("t3_thread_interrupt", args).await.map(drop)
        })
    }

    fn configure<'a>(&'a self, thread_id: &'a str, model: &'a ModelSelection) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            let args = json!({"threadId": thread_id, "modelSelection": model});
            self.call("t3_thread_configure", args).await.map(drop)
        })
    }

    fn thread_model<'a>(&'a self, thread_id: &'a str) -> BoxFut<'a, Result<Option<ModelSelection>>> {
        Box::pin(async move {
            let r = self.call("t3_thread_configure", json!({"threadId": thread_id})).await?;
            match &r["modelSelection"] {
                v if v.is_object() => ModelSelection::from_json(v).map(Some),
                _ => Ok(None),
            }
        })
    }

    fn transfer<'a>(&'a self, thread_id: &'a str, run_id: &'a str, title: &'a str) -> BoxFut<'a, Result<String>> {
        Box::pin(async move {
            const TOOL: &str = "t3_thread_transfer";
            let source = json!({"type": "run", "runId": run_id});
            let args = json!({"action": "fork", "threadId": thread_id, "sourcePoint": source, "title": title});
            let r = self.call(TOOL, args).await?;
            r["targetThreadId"]
                .as_str()
                .map(String::from)
                .ok_or_else(|| HarnessError::Malformed(format!("{TOOL} returned no fork thread for {thread_id}")))
        })
    }

    fn launch_status<'a>(&'a self, client_request_id: &'a str) -> BoxFut<'a, Result<LaunchStatus>> {
        Box::pin(async move { self.launch_status_with_namespace(client_request_id).await.map(|(s, _)| s) })
    }

    fn launch_status_with_namespace<'a>(
        &'a self,
        client_request_id: &'a str,
    ) -> BoxFut<'a, Result<(LaunchStatus, Option<String>)>> {
        Box::pin(async move {
            match self.t3.call_with_session(LAUNCH_STATUS, json!({"clientRequestId": client_request_id})).await {
                Ok((v, ns)) => match parse_launch_status(&v)? {
                    LaunchStatus::Rejected(Some(reason)) => {
                        let redacted = crate::t3::truncate_chars(&self.t3.redact(reason), 200);
                        Ok((LaunchStatus::Rejected(Some(redacted)), ns))
                    }
                    other => Ok((other, ns)),
                },
                Err(crate::t3::T3Error::Tool(m)) if is_missing_tool_error(&m, LAUNCH_STATUS) => {
                    Err(HarnessError::Unsupported("checking thread launch status"))
                }
                Err(crate::t3::T3Error::Tool(_)) => {
                    Err(HarnessError::Tool(format!("{LAUNCH_STATUS} returned a tool error")))
                }
                Err(crate::t3::T3Error::Unavailable(_)) => {
                    Err(HarnessError::Unavailable(format!("{LAUNCH_STATUS} is unavailable")))
                }
            }
        })
    }

    fn launch_namespace(&self) -> Option<String> {
        self.t3.session_id()
    }

    fn link_pull_request<'a>(&'a self, thread_id: &'a str, url: &'a str) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            let args = json!({"threadId": thread_id, "url": url});
            self.call("link_pull_request", args).await.map(drop)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeT3, disabled_provider, project as fake_project, provider, pull_request, thread};
    use crate::harness::{ChosenOption, OptionValue, Place};
    use crate::t3::T3Error;

    fn harness() -> (Arc<FakeT3>, T3CodeHarness) {
        let fake = Arc::new(FakeT3::new());
        (fake.clone(), T3CodeHarness::new(fake))
    }

    fn selection() -> ModelSelection {
        ModelSelection {
            instance_id: "claude-a".into(),
            model: "claude-opus-5-5".into(),
            options: vec![ChosenOption { id: "effort".into(), value: OptionValue::Text("high".into()) }],
        }
    }

    #[tokio::test]
    async fn capabilities_type_each_provider_and_pass_the_search() {
        let (fake, h) = harness();
        fake.set_providers(vec![
            provider("claude-a", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
            disabled_provider("codex-a", "codex"),
        ]);

        let caps = h.capabilities(None).await.unwrap();

        assert_eq!(caps.runtime_mode.as_deref(), Some("full-access"));
        let claude = &caps.providers[0];
        assert_eq!((claude.instance_id.as_str(), claude.driver.as_str()), ("claude-a", "claudeAgent"));
        assert_eq!(claude.display_name.as_deref(), Some("claude-a"));
        assert!(!claude.disabled());
        let opus = &claude.models[0];
        assert_eq!(opus.id, "claude-opus-5-5");
        assert_eq!(opus.options[0].id, "effort");
        assert_eq!(opus.options[0].values[2], OptionValue::Text("high".into()));
        assert_eq!(opus.options[0].default, Some(OptionValue::Text("medium".into())));
        assert!(caps.providers[1].disabled());
        assert!(caps.providers[1].models.is_empty());

        let found = h.capabilities(Some("haiku")).await.unwrap();
        let ids: Vec<&str> = found.providers[0].models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["claude-haiku-5-5"]);
    }

    #[tokio::test]
    async fn projects_carry_their_repository_identity() {
        let (fake, h) = harness();
        let mut known = fake_project("p1", "/src/widgets");
        known["repositoryIdentity"] = json!({
            "canonicalKey": "github.com/acme/widgets", "owner": "acme", "name": "widgets",
            "locator": {"remoteUrl": "git@github.com:acme/widgets.git"}
        });
        let mut gone = fake_project("p2", "/src/old");
        gone["archivedAt"] = json!("2026-11-02T00:00:00Z");
        fake.set_projects(vec![known, gone]);

        let page = h.list_projects(None, 100).await.unwrap();

        assert_eq!(page.next_cursor, None);
        let p = &page.items[0];
        assert_eq!((p.id.as_str(), p.title.as_str(), p.workspace_root.as_deref()), ("p1", "p1", Some("/src/widgets")));
        assert!(p.active());
        let repo = p.repository.as_ref().unwrap();
        assert_eq!(repo.canonical_key.as_deref(), Some("github.com/acme/widgets"));
        assert_eq!((repo.owner.as_deref(), repo.name.as_deref()), (Some("acme"), Some("widgets")));
        assert_eq!(repo.remote_url.as_deref(), Some("git@github.com:acme/widgets.git"));
        assert_eq!(page.items[1].repository, None);
        let mut rootless = fake_project("p3", "/x");
        rootless.as_object_mut().unwrap().remove("workspaceRoot");
        fake.set_projects(vec![rootless]);
        assert_eq!(h.list_projects(None, 100).await.unwrap().items[0].workspace_root, None);
        assert!(!page.items[1].active());
    }

    #[tokio::test]
    async fn projects_serialize_their_identity_in_t3s_shape() {
        let (fake, h) = harness();
        let mut known = fake_project("p1", "/src/widgets");
        let identity = json!({
            "canonicalKey": "github.com/acme/widgets", "owner": "acme", "name": "widgets",
            "webUrl": "https://github.com/acme/widgets", "locator": {"remoteUrl": "git@github.com:acme/widgets.git"}
        });
        known["repositoryIdentity"] = identity.clone();
        fake.set_projects(vec![known]);

        let page = h.list_projects(None, 100).await.unwrap();
        let shown = crate::harness::to_json(&page.items[0]);

        assert_eq!(
            page.items[0].repository.as_ref().unwrap().web_url.as_deref(),
            Some("https://github.com/acme/widgets")
        );
        assert_eq!(shown["repositoryIdentity"], identity);
        assert_eq!(shown["workspaceRoot"], "/src/widgets");
        assert!(shown.get("archivedAt").is_none());
    }

    #[tokio::test]
    async fn fields_that_name_no_identity_may_be_missing() {
        let (fake, h) = harness();
        fake.set_providers(vec![json!({"providerInstanceId": "codex", "driverKind": null, "models": [{"id": "gpt"}]})]);
        let mut th = thread("w", "idle", "2026-11-17T12:00:00Z");
        th["pendingBackgroundTasks"] = json!([{"id": "b1"}]);
        th["linkedPullRequest"] = json!({"number": 7});
        fake.put(th);
        fake.set_items("w", vec![json!({"position": 1, "type": null, "text": "?"})]);
        fake.set_runs("w", vec![json!({"status": "completed"})]);

        let caps = h.capabilities(None).await.unwrap();
        let r = h.read_thread(&ReadThread::latest("w")).await.unwrap();

        assert_eq!(caps.providers[0].driver, "");
        assert!(crate::harness::to_json(&caps)["providers"][0].get("driverKind").is_none());
        assert_eq!(r.thread.pending_background_tasks.as_ref().map(Vec::len), Some(1));
        assert_eq!(r.thread.linked_pull_request.as_ref().unwrap().url, "");
        assert_eq!((r.items[0].kind.as_str(), r.recent_runs[0].run_id.as_str()), ("", ""));
    }

    #[tokio::test]
    async fn thread_lists_filter_by_status_and_page_with_an_opaque_cursor() {
        let (fake, h) = harness();
        for id in ["a", "b", "c"] {
            fake.put(thread(id, "running", "2026-11-17T12:00:00Z"));
        }
        fake.put(thread("d", "idle", "2026-11-17T12:00:00Z"));
        let mut query = ListThreads { statuses: vec!["running".into()], limit: Some(2), ..ListThreads::default() };

        let first = h.list_threads(&query).await.unwrap();
        query.cursor = first.next_cursor.clone();
        let second = h.list_threads(&query).await.unwrap();

        let ids = |p: &Page<Thread>| p.items.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&first), ["a", "b"]);
        assert_eq!(first.next_cursor.as_deref(), Some("2"));
        assert_eq!(first.total, Some(3));
        assert_eq!(ids(&second), ["c"]);
        assert_eq!(second.next_cursor, None);
        let a = &first.items[0];
        assert_eq!(a.status, "running");
        assert_eq!(a.link.as_deref(), Some("https://t3/a"));
        assert_eq!(a.pending_request_count, Some(0));
        assert_eq!(a.pending_background_tasks.as_deref(), Some(&[][..]));
        assert_eq!(a.blocked_on_thread_wait, Some(false));
    }

    #[tokio::test]
    async fn a_thread_read_types_the_thread_its_items_runs_and_pull_requests() {
        let (fake, h) = harness();
        let mut th = thread("w", "idle", "2026-11-17T12:00:00Z");
        th["providerInstanceId"] = json!("claude-a");
        th["model"] = json!("claude-opus-5-5");
        th["projectId"] = json!("p1");
        th["branch"] = json!("fix/7");
        th["settled"] = json!(true);
        fake.put(th);
        fake.set_prs("w", vec![pull_request("acme/widgets", 7, "open"), pull_request("acme/widgets", 6, "merged")]);
        fake.set_items("w", vec![json!({"position": 3, "itemId": "i3", "type": "assistant_message", "status": "completed", "text": "done"})]);
        fake.set_runs("w", vec![json!({"runId": "run:w:1", "status": "completed", "providerInstanceId": "claude-a", "completedAt": "2026-11-17T12:05:00Z"})]);

        let r = h.read_thread(&ReadThread::latest("w")).await.unwrap();

        let t = &r.thread;
        assert_eq!(t.id, "w");
        assert_eq!(t.provider_instance_id.as_deref(), Some("claude-a"));
        assert_eq!(t.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(t.project_id.as_deref(), Some("p1"));
        assert_eq!(t.branch.as_deref(), Some("fix/7"));
        assert_eq!((t.archived, t.settled), (Some(false), Some(true)));
        assert_eq!((t.pull_request_count, t.open_pull_request_count), (Some(2), Some(1)));
        let pr = &t.pull_requests.as_ref().unwrap()[0];
        assert_eq!(pr.url, "https://github.com/acme/widgets/pull/7");
        assert_eq!((pr.number, pr.state.as_deref()), (Some(7), Some("open")));
        assert_eq!(r.items[0].kind, "assistant_message");
        assert_eq!(r.items[0].text.as_deref(), Some("done"));
        assert_eq!(r.recent_runs[0].run_id, "run:w:1");
        assert_eq!(r.recent_runs[0].completed_at.as_deref(), Some("2026-11-17T12:05:00Z"));
        assert_eq!(r.earlier_position, None);

        let missing = h.read_thread(&ReadThread::latest("nope")).await.unwrap_err();
        assert!(missing.is_not_found(), "{missing}");
    }

    #[tokio::test]
    async fn launches_send_the_place_model_and_optional_fields() {
        let (fake, h) = harness();
        let launch = Launch {
            place: Place::Project("p1".into()),
            title: "#7: fix".into(),
            model: selection(),
            message: Some("go".into()),
            runtime_mode: Some("full-access".into()),
            interaction_mode: None,
            workspace_strategy: None,
            client_request_id: Some("req-1".into()),
        };

        let launched = h.launch_thread(&launch).await.unwrap();
        let scratch = Launch {
            place: Place::Scratch,
            message: None,
            client_request_id: Some("req-scratch".into()),
            ..launch.clone()
        };
        h.launch_thread(&scratch).await.unwrap();
        let worktree = Launch {
            workspace_strategy: Some(crate::harness::WorkspaceStrategy::Worktree {
                branch: Some("fix/7".into()),
                base_ref: Some("origin/fix/7".into()),
                start_from_origin: Some(true),
            }),
            client_request_id: Some("req-wt".into()),
            ..launch.clone()
        };
        let wt_launched = h.launch_thread(&worktree).await.unwrap();
        h.link_pull_request(&wt_launched.thread_id, "https://github.com/acme/widgets/pull/7").await.unwrap();

        assert_eq!(launched.thread_id, "launch:1");
        assert_eq!(launched.link.as_deref(), Some("https://t3/launch:1"));
        assert_eq!(launched.status.as_deref(), Some("running"));
        let sent = fake.launched();
        assert_eq!(
            sent[0],
            json!({"projectId": "p1", "title": "#7: fix", "message": "go", "runtimeMode": "full-access",
                   "clientRequestId": "req-1",
                   "modelSelection": {"instanceId": "claude-a", "model": "claude-opus-5-5",
                                      "options": [{"id": "effort", "value": "high"}]}})
        );
        assert_eq!(sent[1]["scratch"], true);
        assert!(sent[1].get("projectId").is_none() && sent[1].get("message").is_none());
        assert_eq!(
            sent[2]["workspaceStrategy"],
            json!({"type": "worktree", "branch": "fix/7", "baseRef": "origin/fix/7", "startFromOrigin": true})
        );
        assert_eq!(
            fake.linked_prs(),
            [json!({"threadId": wt_launched.thread_id, "url": "https://github.com/acme/widgets/pull/7"})]
        );
    }

    #[test]
    fn a_launch_with_a_thread_id_counts_whatever_its_other_fields_hold() {
        let odd = launched(&json!({"threadId": "t1", "link": 7, "status": {"x": 1}, "runId": null})).unwrap();
        assert_eq!(odd, Launched { thread_id: "t1".into(), link: None, status: None, run_id: None });

        let none = launched(&json!({"status": "queued"})).unwrap_err();
        assert!(none.to_string().starts_with("t3_thread_launch returned no threadId"), "{none}");
    }

    #[tokio::test]
    async fn send_and_organize_map_onto_t3_modes_and_actions() {
        let (fake, h) = harness();
        fake.put(thread("w", "idle", "2026-11-17T12:00:00Z"));

        h.send(&Message {
            thread_id: "w".into(),
            message: "hi".into(),
            delivery: Delivery::Queue,
            client_request_id: None,
        })
        .await
        .unwrap();
        h.send(&Message {
            thread_id: "w".into(),
            message: "go".into(),
            delivery: Delivery::Auto,
            client_request_id: Some("req-2".into()),
        })
        .await
        .unwrap();
        for action in [Organize::Settle, Organize::Unsettle, Organize::Archive] {
            h.organize("w", action).await.unwrap();
        }

        assert_eq!(
            fake.sent(),
            [
                json!({"threadId": "w", "message": "hi", "mode": "queue"}),
                json!({"threadId": "w", "message": "go", "mode": "auto", "clientRequestId": "req-2"}),
            ]
        );
        let actions: Vec<Value> = fake.organized().iter().map(|o| o["action"].clone()).collect();
        assert_eq!(actions, [json!("settle"), json!("unsettle"), json!("archive")]);
        assert_eq!(fake.thread("w").unwrap()["archived"], true);
    }

    #[tokio::test]
    async fn t3_code_offers_interrupt_and_pool_moves() {
        let (fake, h) = harness();
        let mut th = thread("old", "failed", "2026-11-17T12:00:00Z");
        th["providerInstanceId"] = json!("claude-b");
        fake.put(th);

        assert_eq!(h.features(), Features { interrupt: true, pool_moves: true });
        let new = h.transfer("old", "run:old:1", "#7: fix").await.unwrap();
        h.configure(&new, &selection()).await.unwrap();
        let stop = Interrupt { thread_id: "old".into(), reason: Some("superseded".into()), client_request_id: None };
        h.interrupt(&stop).await.unwrap();

        assert_eq!(new, "fork:1");
        let forked = fake.thread("fork:1").unwrap();
        assert_eq!((forked["title"].as_str(), forked["forkedFrom"].as_str()), (Some("#7: fix"), Some("old")));
        assert_eq!(forked["forkedFromRun"], "run:old:1");
        assert_eq!(forked["providerInstanceId"], "claude-a");
        assert_eq!(fake.interrupted(), [json!({"threadId": "old", "stop": true, "reason": "superseded"})]);
        assert!(h.transfer("nope", "run:nope:1", "x").await.unwrap_err().is_not_found());
    }

    #[tokio::test]
    async fn t3_errors_keep_their_kind() {
        let (fake, h) = harness();
        fake.fail_tool("t3_thread_send");
        let send =
            Message { thread_id: "w".into(), message: "hi".into(), delivery: Delivery::Queue, client_request_id: None };

        let err = h.send(&send).await.unwrap_err();

        assert!(matches!(err, HarnessError::Tool(_) | HarnessError::Unavailable(_)), "{err:?}");
    }

    struct Canned(Value);

    impl T3Client for Canned {
        fn call<'a>(&'a self, _tool: &'a str, _args: Value) -> BoxFut<'a, std::result::Result<Value, T3Error>> {
            let v = self.0.clone();
            Box::pin(async move { Ok(v) })
        }

        fn list_tools(&self) -> BoxFut<'_, std::result::Result<Vec<Value>, T3Error>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    #[tokio::test]
    async fn a_result_missing_its_id_is_malformed() {
        let h = T3CodeHarness::new(Arc::new(Canned(json!({"link": "https://t3/x", "status": "running"}))));

        let launch = Launch {
            place: Place::Scratch,
            title: "t".into(),
            model: selection(),
            message: None,
            runtime_mode: None,
            interaction_mode: None,
            workspace_strategy: None,
            client_request_id: None,
        };
        let err = h.launch_thread(&launch).await.unwrap_err();
        assert!(matches!(&err, HarnessError::Malformed(m) if m.contains("t3_thread_launch")), "{err:?}");
        assert!(matches!(h.transfer("w", "run:w:1", "t").await, Err(HarnessError::Malformed(_))));
        assert!(matches!(h.list_threads(&ListThreads::default()).await, Err(HarnessError::Malformed(_))));
        let missing_pagination = T3CodeHarness::new(Arc::new(Canned(json!({"threads": []}))));
        assert!(matches!(
            missing_pagination.list_threads(&ListThreads::default()).await,
            Err(HarnessError::Malformed(_))
        ));
        let bad_cursor = T3CodeHarness::new(Arc::new(Canned(json!({"threads": [], "nextCursor": true, "total": 0}))));
        assert!(matches!(bad_cursor.list_threads(&ListThreads::default()).await, Err(HarnessError::Malformed(_))));
        let bad_total = T3CodeHarness::new(Arc::new(Canned(json!({"threads": [], "nextCursor": null, "total": "0"}))));
        assert!(matches!(bad_total.list_threads(&ListThreads::default()).await, Err(HarnessError::Malformed(_))));
        assert!(matches!(h.list_projects(None, 10).await, Ok(p) if p.items.is_empty()));
        assert!(matches!(h.capabilities(None).await, Err(HarnessError::Malformed(_))));
    }

    #[tokio::test]
    async fn string_cursors_pass_through_both_ways() {
        let h = T3CodeHarness::new(Arc::new(Canned(json!({"projects": [], "nextCursor": "abc"}))));

        let page = h.list_projects(Some("abc"), 10).await.unwrap();

        assert_eq!(page.next_cursor.as_deref(), Some("abc"));
        assert_eq!(cursor_in("abc"), json!("abc"));
        assert_eq!(cursor_in("40"), json!(40));
        assert_eq!(cursor_out(&json!("")), None);
        assert_eq!(cursor_out(&Value::Null), None);
    }

    struct ErrClient(T3Error);

    impl T3Client for ErrClient {
        fn call<'a>(&'a self, _tool: &'a str, _args: Value) -> BoxFut<'a, std::result::Result<Value, T3Error>> {
            let e = self.0.clone();
            Box::pin(async move { Err(e) })
        }

        fn list_tools(&self) -> BoxFut<'_, std::result::Result<Vec<Value>, T3Error>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    #[tokio::test]
    async fn launch_status_maps_all_contract_variants_and_malformed_payloads() {
        let found_flat = T3CodeHarness::new(Arc::new(Canned(json!({
            "status": "found",
            "threadId": "launch:1",
            "link": "https://t3/launch:1",
            "threadStatus": "running",
            "runId": "run:launch:1:1",
            "archived": true,
        }))));
        assert_eq!(
            found_flat.launch_status("req-1").await.unwrap(),
            LaunchStatus::Found(Launched {
                thread_id: "launch:1".into(),
                link: Some("https://t3/launch:1".into()),
                status: Some("running".into()),
                run_id: Some("run:launch:1:1".into()),
            })
        );

        let found_nested = T3CodeHarness::new(Arc::new(Canned(json!({
            "status": "found",
            "thread": {
                "threadId": "launch:2",
                "link": "https://t3/launch:2",
                "status": "idle",
                "latestRunId": "run:launch:2:1",
            }
        }))));
        assert_eq!(
            found_nested.launch_status("req-2").await.unwrap(),
            LaunchStatus::Found(Launched {
                thread_id: "launch:2".into(),
                link: Some("https://t3/launch:2".into()),
                status: Some("idle".into()),
                run_id: Some("run:launch:2:1".into()),
            })
        );

        let found_minimal = T3CodeHarness::new(Arc::new(Canned(json!({
            "status": "found",
            "threadId": "launch:3",
        }))));
        assert_eq!(
            found_minimal.launch_status("req-3").await.unwrap(),
            LaunchStatus::Found(Launched { thread_id: "launch:3".into(), link: None, status: None, run_id: None })
        );

        for raw in [json!({"status": "in_flight"}), json!({"status": "pending"})] {
            let h = T3CodeHarness::new(Arc::new(Canned(raw)));
            assert_eq!(h.launch_status("req-4").await.unwrap(), LaunchStatus::InFlight);
        }

        let rej_err = T3CodeHarness::new(Arc::new(Canned(json!({"status": "rejected", "error": "bad model"}))));
        assert_eq!(rej_err.launch_status("req-5").await.unwrap(), LaunchStatus::Rejected(Some("bad model".into())));

        let rej_reason = T3CodeHarness::new(Arc::new(Canned(json!({"status": "rejected", "reason": "denied"}))));
        assert_eq!(rej_reason.launch_status("req-6").await.unwrap(), LaunchStatus::Rejected(Some("denied".into())));

        let rej_plain = T3CodeHarness::new(Arc::new(Canned(json!({"status": "rejected"}))));
        assert_eq!(rej_plain.launch_status("req-7").await.unwrap(), LaunchStatus::Rejected(None));

        let nf = T3CodeHarness::new(Arc::new(Canned(json!({"status": "not_found"}))));
        assert_eq!(nf.launch_status("req-8").await.unwrap(), LaunchStatus::NotFound);

        for bad in [
            json!(null),
            json!([]),
            json!({}),
            json!({"status": 1}),
            json!({"status": "bogus", "secret": "t3_secret_value"}),
            json!({"status": "found"}),
            json!({"status": "found", "threadId": ""}),
            json!({"status": "found", "threadId": "   "}),
            json!({"status": "found", "threadId": 42}),
            json!({"status": "found", "thread": "not-an-object", "threadId": "launch:1"}),
            json!({"status": "found", "threadId": "launch:1", "thread": {"threadId": "launch:2"}}),
            json!({"status": "found", "threadId": "launch:1", "thread": {"threadId": ""}}),
            json!({"status": "not_found", "threadId": "launch:1"}),
            json!({"status": "not_found", "thread": {"threadId": "launch:1"}}),
            json!({"status": "not_found", "link": "https://t3/launch:1"}),
            json!({"status": "not_found", "runId": "run:launch:1:1"}),
            json!({"status": "rejected", "threadId": "launch:1"}),
            json!({"status": "rejected", "latestRunId": "run:launch:1:1"}),
            json!({"status": "rejected", "threadStatus": "running"}),
            json!({"status": "rejected", "archived": true}),
            json!({"status": "in_flight", "thread": {"threadId": "launch:1"}}),
        ] {
            let h = T3CodeHarness::new(Arc::new(Canned(bad.clone())));
            let err = h.launch_status("req-bad").await.unwrap_err();
            assert!(matches!(&err, HarnessError::Malformed(_)), "{bad}: {err:?}");
            assert!(!err.to_string().contains("t3_secret_value"), "malformed error leaked payload: {err}");
        }

        // Identical flat and nested threadIds agree and succeed.
        let matching = T3CodeHarness::new(Arc::new(Canned(json!({
            "status": "found",
            "threadId": "launch:1",
            "thread": {"threadId": "launch:1", "status": "idle"},
        }))));
        assert_eq!(
            matching.launch_status("req-match").await.unwrap(),
            LaunchStatus::Found(Launched {
                thread_id: "launch:1".into(),
                link: None,
                status: Some("idle".into()),
                run_id: None,
            })
        );

        // Rejection reasons pass through T3Client::redact before returning.
        struct RedactingCanned(Value, String);
        impl T3Client for RedactingCanned {
            fn call<'a>(&'a self, _tool: &'a str, _args: Value) -> BoxFut<'a, std::result::Result<Value, T3Error>> {
                let v = self.0.clone();
                Box::pin(async move { Ok(v) })
            }
            fn list_tools(&self) -> BoxFut<'_, std::result::Result<Vec<Value>, T3Error>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn redact(&self, text: String) -> String {
                text.replace(&self.1, "[redacted]")
            }
        }
        let secret_rej = T3CodeHarness::new(Arc::new(RedactingCanned(
            json!({"status": "rejected", "error": "bearer tok-xyz rejected"}),
            "tok-xyz".into(),
        )));
        assert_eq!(
            secret_rej.launch_status("req-sec").await.unwrap(),
            LaunchStatus::Rejected(Some("bearer [redacted] rejected".into()))
        );

        // Default T3Client::call_with_session returns None instead of post-reply session_id().
        struct SessionOnlyCanned(Value);
        impl T3Client for SessionOnlyCanned {
            fn call<'a>(&'a self, _tool: &'a str, _args: Value) -> BoxFut<'a, std::result::Result<Value, T3Error>> {
                let v = self.0.clone();
                Box::pin(async move { Ok(v) })
            }
            fn list_tools(&self) -> BoxFut<'_, std::result::Result<Vec<Value>, T3Error>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn session_id(&self) -> Option<String> {
                Some("unattributed-session".into())
            }
        }
        let default_ns = T3CodeHarness::new(Arc::new(SessionOnlyCanned(json!({"status": "not_found"}))));
        assert_eq!(default_ns.launch_status_with_namespace("req-ns").await.unwrap(), (LaunchStatus::NotFound, None));
    }

    #[tokio::test]
    async fn launch_status_maps_missing_tool_errors_to_unsupported_and_preserves_other_errors() {
        for msg in [
            "fake T3 has no tool t3_thread_launch_status",
            "Tool 't3_thread_launch_status' not found",
            "t3_thread_launch_status: Tool 't3_thread_launch_status' not found",
            "Tool t3_thread_launch_status not found",
            "MCP error -32602: Tool t3_thread_launch_status not found",
            "Unknown tool: t3_thread_launch_status",
            "t3_thread_launch_status: unknown tool",
            "Method not found",
            "t3_thread_launch_status: tool not found",
        ] {
            let h = T3CodeHarness::new(Arc::new(ErrClient(T3Error::Tool(msg.into()))));
            assert!(
                matches!(h.launch_status("req-1").await, Err(HarnessError::Unsupported(_))),
                "expected Unsupported for {msg:?}"
            );
        }

        for msg in [
            "t3_thread_launch_status: clientRequestId req-1 not found (secret-payload)",
            "t3_thread_launch_status lookup failed: launch cache not found",
            "t3_thread_launch_status: unknown tool in audit log",
            "t3_thread_launch_status: tool foo not found",
            "t3_thread_launch_status: clientRequestId is unknown",
        ] {
            let tool_err = T3CodeHarness::new(Arc::new(ErrClient(T3Error::Tool(msg.into()))));
            let err = tool_err.launch_status("req-1").await.unwrap_err();
            assert!(matches!(&err, HarnessError::Tool(_)), "expected Tool error to stay Tool for {msg:?}: {err:?}");
            assert!(!err.to_string().contains("secret-payload"), "tool error leaked upstream text: {err}");
        }

        let down = T3CodeHarness::new(Arc::new(ErrClient(T3Error::Unavailable("T3 is down: secret-token".into()))));
        let err = down.launch_status("req-1").await.unwrap_err();
        assert!(matches!(&err, HarnessError::Unavailable(_)), "{err:?}");
        assert!(!err.to_string().contains("secret-token"), "unavailable error leaked upstream text: {err}");
    }
}
