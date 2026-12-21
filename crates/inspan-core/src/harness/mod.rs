mod t3code;
mod types;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use t3code::T3CodeHarness;
pub use types::*;

use crate::config::HarnessKind;
use crate::t3::{BoxFut, T3Client, T3Error};

pub const ACTIVE: &[&str] = &["preparing", "queued", "starting", "running"];

pub type Result<T> = std::result::Result<T, HarnessError>;

#[derive(Debug, Clone, PartialEq)]
pub enum HarnessError {
    Tool(String),
    Unavailable(String),
    Unsupported(&'static str),
    Malformed(String),
}

impl HarnessError {
    pub fn message(&self) -> String {
        match self {
            HarnessError::Tool(m) | HarnessError::Unavailable(m) | HarnessError::Malformed(m) => m.clone(),
            HarnessError::Unsupported(what) => format!("this harness does not support {what}"),
        }
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, HarnessError::Tool(m) if m.to_lowercase().contains("not found"))
    }

    pub fn is_uncertain_send(&self) -> bool {
        let HarnessError::Tool(message) = self else { return false };
        let body = message.strip_prefix("t3_thread_send:").unwrap_or(message).trim();
        let projection_error = |detail: &str| {
            detail.starts_with("Unable to load thread ") || detail.ends_with("without a durable run projection.")
        };
        if let Some(detail) = body.strip_prefix("orchestration_error:") {
            return projection_error(detail.trim());
        }
        serde_json::from_str::<serde_json::Value>(body).is_ok_and(|error| {
            error["code"] == "orchestration_error" && error["message"].as_str().is_some_and(projection_error)
        })
    }

    pub fn is_thread_not_found(&self, thread: &str) -> bool {
        let HarnessError::Tool(message) = self else { return false };
        let body = message
            .strip_prefix("t3_thread_read:")
            .or_else(|| message.strip_prefix("t3_thread_organize:"))
            .unwrap_or(message)
            .trim()
            .trim_end_matches('.');
        body == "The thread was not found"
            || body == format!("Thread {thread} was not found")
            || body == format!("thread {thread} not found")
    }
}

impl std::fmt::Display for HarnessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for HarnessError {}

impl From<T3Error> for HarnessError {
    fn from(e: T3Error) -> HarnessError {
        match e {
            T3Error::Tool(m) => HarnessError::Tool(m),
            T3Error::Unavailable(m) => HarnessError::Unavailable(m),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features {
    pub interrupt: bool,
    pub pool_moves: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListThreads {
    pub project_id: Option<String>,
    pub statuses: Vec<String>,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub include_subagents: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Messages,
    Activity,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadThread {
    pub thread_id: String,
    pub view: Option<View>,
    pub limit: Option<u32>,
    pub max_chars_per_item: Option<u32>,
    pub item_id: Option<String>,
    pub text_offset: Option<u64>,
    pub after_position: Option<i64>,
    pub before_position: Option<u64>,
    pub run_limit: Option<u32>,
}

impl ReadThread {
    pub fn latest(thread_id: &str) -> ReadThread {
        ReadThread { thread_id: thread_id.into(), limit: Some(1), max_chars_per_item: Some(1), ..ReadThread::default() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Project(String),
    Scratch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkspaceStrategy {
    Root,
    #[serde(rename_all = "camelCase")]
    ExistingWorktree {
        worktree_path: String,
    },
    #[serde(rename_all = "camelCase")]
    Worktree {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_ref: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_from_origin: Option<bool>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "LaunchWire", into = "LaunchWire")]
pub struct Launch {
    pub place: Place,
    pub title: String,
    pub model: ModelSelection,
    pub message: Option<String>,
    pub runtime_mode: Option<String>,
    pub interaction_mode: Option<String>,
    pub workspace_strategy: Option<WorkspaceStrategy>,
    pub client_request_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaunchWire {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    scratch: bool,
    title: String,
    model_selection: ModelSelection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runtime_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    interaction_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace_strategy: Option<WorkspaceStrategy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_request_id: Option<String>,
}

impl TryFrom<LaunchWire> for Launch {
    type Error = String;

    fn try_from(w: LaunchWire) -> std::result::Result<Launch, String> {
        let place = match (w.project_id, w.scratch) {
            (Some(id), false) => Place::Project(id),
            (None, true) => Place::Scratch,
            _ => return Err("a launch names either a projectId or scratch".into()),
        };
        Ok(Launch {
            place,
            title: w.title,
            model: w.model_selection,
            message: w.message,
            runtime_mode: w.runtime_mode,
            interaction_mode: w.interaction_mode,
            workspace_strategy: w.workspace_strategy,
            client_request_id: w.client_request_id,
        })
    }
}

impl From<Launch> for LaunchWire {
    fn from(l: Launch) -> LaunchWire {
        let (project_id, scratch) = match l.place {
            Place::Project(id) => (Some(id), false),
            Place::Scratch => (None, true),
        };
        LaunchWire {
            project_id,
            scratch,
            title: l.title,
            model_selection: l.model,
            message: l.message,
            runtime_mode: l.runtime_mode,
            interaction_mode: l.interaction_mode,
            workspace_strategy: l.workspace_strategy,
            client_request_id: l.client_request_id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Auto,
    Queue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub thread_id: String,
    pub message: String,
    pub delivery: Delivery,
    pub client_request_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Organize {
    Settle,
    Unsettle,
    Archive,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Interrupt {
    pub thread_id: String,
    pub reason: Option<String>,
    pub client_request_id: Option<String>,
}

pub trait Harness: Send + Sync {
    fn name(&self) -> &'static str;

    fn capabilities<'a>(&'a self, search: Option<&'a str>) -> BoxFut<'a, Result<Capabilities>>;

    fn list_projects<'a>(&'a self, cursor: Option<&'a str>, limit: u32) -> BoxFut<'a, Result<Page<Project>>>;

    fn list_threads<'a>(&'a self, query: &'a ListThreads) -> BoxFut<'a, Result<Page<Thread>>>;

    fn read_thread<'a>(&'a self, read: &'a ReadThread) -> BoxFut<'a, Result<ThreadRead>>;

    fn launch_thread<'a>(&'a self, launch: &'a Launch) -> BoxFut<'a, Result<Launched>>;

    fn launch_checked<'a>(
        &'a self,
        launch: &'a Launch,
        before: &'a mut crate::t3::BeforePost<'_>,
    ) -> BoxFut<'a, Result<Launched>> {
        Box::pin(async move {
            if !before(self.launch_namespace(), None) {
                return Err(HarnessError::Unavailable("request reservation changed".into()));
            }
            self.launch_thread(launch).await
        })
    }

    fn send<'a>(&'a self, send: &'a Message) -> BoxFut<'a, Result<()>>;

    fn send_checked<'a>(
        &'a self,
        send: &'a Message,
        before: &'a mut crate::t3::BeforePost<'_>,
    ) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            if !before(self.launch_namespace(), None) {
                return Err(HarnessError::Unavailable("request reservation changed".into()));
            }
            self.send(send).await
        })
    }

    fn organize<'a>(&'a self, thread_id: &'a str, action: Organize) -> BoxFut<'a, Result<()>>;

    fn archive_checked<'a>(
        &'a self,
        thread: &'a str,
        before: &'a mut crate::t3::BeforePost<'_>,
    ) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            if !before(None, None) {
                return Err(HarnessError::Unavailable("archive claim changed".into()));
            }
            self.organize(thread, Organize::Archive).await
        })
    }

    fn expected_launch_id(&self, _request: &str) -> Option<String> {
        None
    }

    fn features(&self) -> Features {
        Features::default()
    }

    fn interrupt<'a>(&'a self, _interrupt: &'a Interrupt) -> BoxFut<'a, Result<()>> {
        Box::pin(async { Err(HarnessError::Unsupported("interrupting a thread")) })
    }

    fn configure<'a>(&'a self, _thread_id: &'a str, _model: &'a ModelSelection) -> BoxFut<'a, Result<()>> {
        Box::pin(async { Err(HarnessError::Unsupported("changing a thread's model")) })
    }

    fn thread_model<'a>(&'a self, _thread_id: &'a str) -> BoxFut<'a, Result<Option<ModelSelection>>> {
        Box::pin(async { Err(HarnessError::Unsupported("reading a thread's model")) })
    }

    fn transfer<'a>(&'a self, _thread_id: &'a str, _title: &'a str) -> BoxFut<'a, Result<String>> {
        Box::pin(async { Err(HarnessError::Unsupported("moving a thread to a new thread")) })
    }

    fn launch_status<'a>(&'a self, _client_request_id: &'a str) -> BoxFut<'a, Result<LaunchStatus>> {
        Box::pin(async { Err(HarnessError::Unsupported("checking thread launch status")) })
    }

    fn launch_status_with_namespace<'a>(
        &'a self,
        client_request_id: &'a str,
    ) -> BoxFut<'a, Result<(LaunchStatus, Option<String>)>> {
        Box::pin(async move { Ok((self.launch_status(client_request_id).await?, None)) })
    }

    fn launch_namespace(&self) -> Option<String> {
        None
    }

    fn link_pull_request<'a>(&'a self, _thread_id: &'a str, _url: &'a str) -> BoxFut<'a, Result<()>> {
        Box::pin(async { Err(HarnessError::Unsupported("linking a pull request to a thread")) })
    }
}

pub fn build(kind: HarnessKind, t3: Arc<dyn T3Client>) -> Arc<dyn Harness> {
    match kind {
        HarnessKind::T3code => Arc::new(T3CodeHarness::new(t3)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bare;

    impl Harness for Bare {
        fn name(&self) -> &'static str {
            "bare"
        }

        fn capabilities<'a>(&'a self, _search: Option<&'a str>) -> BoxFut<'a, Result<Capabilities>> {
            Box::pin(async { Ok(Capabilities::default()) })
        }

        fn list_projects<'a>(&'a self, _cursor: Option<&'a str>, _limit: u32) -> BoxFut<'a, Result<Page<Project>>> {
            Box::pin(async { Ok(Page::default()) })
        }

        fn list_threads<'a>(&'a self, _query: &'a ListThreads) -> BoxFut<'a, Result<Page<Thread>>> {
            Box::pin(async { Ok(Page::default()) })
        }

        fn read_thread<'a>(&'a self, read: &'a ReadThread) -> BoxFut<'a, Result<ThreadRead>> {
            Box::pin(async move { Err(HarnessError::Tool(format!("thread {} not found", read.thread_id))) })
        }

        fn launch_thread<'a>(&'a self, _launch: &'a Launch) -> BoxFut<'a, Result<Launched>> {
            Box::pin(async { Err(HarnessError::Unavailable("down".into())) })
        }

        fn send<'a>(&'a self, _send: &'a Message) -> BoxFut<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }

        fn organize<'a>(&'a self, _thread_id: &'a str, _action: Organize) -> BoxFut<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn a_harness_without_the_optional_methods_reports_them_unsupported() {
        let h = Bare;
        let model = ModelSelection { instance_id: "a".into(), model: "m".into(), options: Vec::new() };
        let stop = Interrupt { thread_id: "t".into(), reason: None, client_request_id: None };

        assert_eq!(h.features(), Features { interrupt: false, pool_moves: false });
        let unsupported = [
            h.interrupt(&stop).await.unwrap_err(),
            h.configure("t", &model).await.unwrap_err(),
            h.transfer("t", "x").await.map(drop).unwrap_err(),
            h.launch_status("req-1").await.map(drop).unwrap_err(),
        ];
        for e in unsupported {
            assert!(matches!(e, HarnessError::Unsupported(_)), "{e:?}");
            assert!(e.to_string().starts_with("this harness does not support"), "{e}");
            assert!(!e.is_not_found());
        }
        assert!(h.read_thread(&ReadThread::latest("t")).await.unwrap_err().is_not_found());
    }

    #[test]
    fn t3_errors_convert_by_kind() {
        assert_eq!(HarnessError::from(T3Error::Tool("x".into())), HarnessError::Tool("x".into()));
        assert_eq!(HarnessError::from(T3Error::Unavailable("y".into())), HarnessError::Unavailable("y".into()));
    }

    #[test]
    fn the_config_kind_builds_its_harness() {
        let h = build(HarnessKind::T3code, Arc::new(crate::fake::FakeT3::new()));
        assert_eq!(h.name(), "t3code");
        assert_eq!(h.features(), Features { interrupt: true, pool_moves: true });
    }
}
