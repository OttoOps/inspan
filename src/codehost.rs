use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::report_state::{IssueAsk, ReadOutcome};
use crate::t3::BoxFut;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Forge {
    Github,
    Gitlab { host: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChangeRef {
    pub forge: Forge,
    pub repo: String,
    pub number: u64,
}

impl Forge {
    pub fn name(&self) -> &'static str {
        match self {
            Forge::Github => "GitHub",
            Forge::Gitlab { .. } => "GitLab",
        }
    }

    pub fn sender(&self) -> &'static str {
        match self {
            Forge::Github => "github",
            Forge::Gitlab { .. } => "gitlab",
        }
    }
}

impl ChangeRef {
    pub fn github(repo: &str, number: u64) -> ChangeRef {
        ChangeRef { forge: Forge::Github, repo: repo.into(), number }
    }

    pub fn gitlab(host: &str, path: &str, number: u64) -> ChangeRef {
        ChangeRef { forge: Forge::Gitlab { host: host.to_ascii_lowercase() }, repo: path.to_ascii_lowercase(), number }
    }

    pub fn of_key(key: &str, number: u64) -> ChangeRef {
        match key.split_once('/') {
            Some((host, path)) if path.contains('/') => ChangeRef::gitlab(host, path, number),
            _ => ChangeRef::github(key, number),
        }
    }

    pub fn key(&self) -> String {
        match &self.forge {
            Forge::Github => self.repo.to_ascii_lowercase(),
            Forge::Gitlab { host } => format!("{host}/{}", self.repo).to_ascii_lowercase(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Merged,
    Closed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Open => "OPEN",
            State::Merged => "MERGED",
            State::Closed => "CLOSED",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rollup {
    pub failing: Vec<String>,
    pub pending: Vec<String>,
    pub settled: Vec<String>,
    pub advisory: Vec<String>,
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub title: Option<String>,
    pub repo_id: Option<String>,
    pub id: Option<String>,
    pub state: State,
    pub draft: bool,
    pub head: String,
    pub merge_state: String,
    pub review_decision: Option<String>,
    pub checks: Option<Rollup>,
    pub queue: bool,
    pub queued: bool,
    pub position: Option<u64>,
    pub commit: Option<String>,
    pub ended: Option<String>,
    pub removal: Option<(String, String)>,
    pub method: Option<String>,
    pub closing_issue: Option<String>,
    pub closing_issues: Vec<String>,
    pub closing_issues_truncated: bool,
    /// Unresolved review threads the base branch requires resolved before a merge: `Some(0)` when
    /// none hold the merge, `None` when the read cannot tell.
    pub blocking_threads: Option<u64>,
    pub head_branch: Option<String>,
    pub base_branch: Option<String>,
    pub is_fork: Option<bool>,
    pub author: Option<Author>,
}

impl Change {
    pub fn commit(&self) -> &str {
        self.commit.as_deref().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeRequest {
    pub author: Option<String>,
    pub commit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub change: Change,
    pub body: String,
    pub author: Option<Author>,
    pub files: Vec<String>,
    pub more_files: bool,
    pub change_requests: Vec<ChangeRequest>,
}

pub const REQUESTED_CHANGES_CAP: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosingPr {
    pub repo_id: String,
    pub issue: ChangeRef,
    pub pr: ChangeRef,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenChange {
    pub asked: String,
    pub pr: ChangeRef,
    pub url: String,
    pub title: String,
    pub author: Option<Author>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenRead {
    pub changes: Vec<OpenChange>,
    pub names: std::collections::HashMap<String, Named>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    Is { name: String, id: String },
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    pub login: String,
    pub bot: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestedChanges {
    pub items: Vec<RequestedChange>,
    pub total: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestedChange {
    pub id: String,
    pub summary: String,
    pub excerpt: String,
    pub path: Option<String>,
    pub line: Option<u64>,
    pub url: String,
    pub author: Option<String>,
    pub outdated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<ChangeReply>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeReply {
    pub author: Option<String>,
    pub body: String,
}

#[derive(Debug)]
pub enum Read {
    Found(Box<Change>),
    NotFound(String),
    Failed(String),
}

#[derive(Debug)]
pub enum Viewed {
    Found(Box<Detail>),
    NotFound,
    Refused(String),
}

#[derive(Clone, Copy, Debug)]
pub enum Landing<'a> {
    Queue { method: &'a str },
    Merge { method: &'a str },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Landed {
    Queued { position: Option<u64> },
    Merged { commit: Option<String> },
    Waiting(String),
    Unconfirmed(String),
    Changed(String),
    Refused(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Branch {
    Unread(String),
    NotMerged(String),
    Fork(String),
    Gone(String),
    TipMoved { branch: String, tip: String },
    Deleted(String),
    Failed { branch: String, why: String },
}

pub trait CodeHost: Send + Sync {
    fn read<'a>(&'a self, refs: &'a [ChangeRef]) -> BoxFut<'a, Result<Vec<Read>>>;

    fn view<'a>(&'a self, r: &'a ChangeRef) -> BoxFut<'a, Result<Viewed>>;

    fn merge<'a>(
        &'a self,
        r: &'a ChangeRef,
        id: &'a str,
        head: &'a str,
        how: Landing<'a>,
    ) -> BoxFut<'a, Result<Landed>>;

    fn delete_branch<'a>(&'a self, r: &'a ChangeRef, id: &'a str, head: &'a str) -> BoxFut<'a, Branch>;

    fn url(&self, r: &ChangeRef) -> String;

    fn requested_changes<'a>(&'a self, _r: &'a ChangeRef) -> BoxFut<'a, Result<Option<RequestedChanges>>> {
        Box::pin(async { Ok(None) })
    }

    /// The open pull requests that say they close each of `issues`, where `ChangeRef::number` is
    /// the issue number. A forge that cannot tell returns none.
    fn closing_prs<'a>(&'a self, _issues: &'a [ChangeRef]) -> BoxFut<'a, Result<Vec<ClosingPr>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The open pull requests in each of `repos`, given as `owner/name`, with their authors, and the
    /// current name of each of `names`, keyed by the lowercased name asked. A name the forge could
    /// not read is left out. A forge that cannot tell returns none.
    fn open_changes<'a>(&'a self, _repos: &'a [String], _names: &'a [String]) -> BoxFut<'a, Result<OpenRead>> {
        Box::pin(async { Ok(OpenRead::default()) })
    }

    /// What the forge says about each of `asks`, one owner's issues, in order. A read the forge
    /// answered only in part fails for the asks it left out, and an error means no ask was read.
    /// A forge that cannot tell returns none.
    fn issue_states<'a>(&'a self, _asks: &'a [IssueAsk]) -> BoxFut<'a, Result<Vec<ReadOutcome>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub struct Router {
    github: Arc<dyn CodeHost>,
    gitlab: Arc<dyn CodeHost>,
}

impl Router {
    pub fn new(github: Arc<dyn CodeHost>, gitlab: Arc<dyn CodeHost>) -> Router {
        Router { github, gitlab }
    }

    fn of(&self, r: &ChangeRef) -> &dyn CodeHost {
        match r.forge {
            Forge::Github => &*self.github,
            Forge::Gitlab { .. } => &*self.gitlab,
        }
    }
}

impl CodeHost for Router {
    fn read<'a>(&'a self, refs: &'a [ChangeRef]) -> BoxFut<'a, Result<Vec<Read>>> {
        Box::pin(async move {
            let (hub, lab): (Vec<ChangeRef>, Vec<ChangeRef>) =
                refs.iter().cloned().partition(|r| r.forge == Forge::Github);
            let mut hub = if hub.is_empty() { Vec::new() } else { self.github.read(&hub).await? }.into_iter();
            let mut lab = if lab.is_empty() { Vec::new() } else { self.gitlab.read(&lab).await? }.into_iter();
            Ok(refs
                .iter()
                .map(|r| {
                    let next = if r.forge == Forge::Github { hub.next() } else { lab.next() };
                    next.unwrap_or_else(|| Read::Failed(format!("{} returned no read", r.forge.name())))
                })
                .collect())
        })
    }

    fn view<'a>(&'a self, r: &'a ChangeRef) -> BoxFut<'a, Result<Viewed>> {
        self.of(r).view(r)
    }

    fn merge<'a>(
        &'a self,
        r: &'a ChangeRef,
        id: &'a str,
        head: &'a str,
        how: Landing<'a>,
    ) -> BoxFut<'a, Result<Landed>> {
        self.of(r).merge(r, id, head, how)
    }

    fn delete_branch<'a>(&'a self, r: &'a ChangeRef, id: &'a str, head: &'a str) -> BoxFut<'a, Branch> {
        self.of(r).delete_branch(r, id, head)
    }

    fn url(&self, r: &ChangeRef) -> String {
        self.of(r).url(r)
    }

    fn requested_changes<'a>(&'a self, r: &'a ChangeRef) -> BoxFut<'a, Result<Option<RequestedChanges>>> {
        self.of(r).requested_changes(r)
    }

    fn closing_prs<'a>(&'a self, issues: &'a [ChangeRef]) -> BoxFut<'a, Result<Vec<ClosingPr>>> {
        Box::pin(async move {
            let (hub, lab): (Vec<ChangeRef>, Vec<ChangeRef>) =
                issues.iter().cloned().partition(|r| r.forge == Forge::Github);
            let mut out = if hub.is_empty() { Vec::new() } else { self.github.closing_prs(&hub).await? };
            if !lab.is_empty() {
                out.extend(self.gitlab.closing_prs(&lab).await?);
            }
            Ok(out)
        })
    }

    fn open_changes<'a>(&'a self, repos: &'a [String], names: &'a [String]) -> BoxFut<'a, Result<OpenRead>> {
        self.github.open_changes(repos, names)
    }

    fn issue_states<'a>(&'a self, asks: &'a [IssueAsk]) -> BoxFut<'a, Result<Vec<ReadOutcome>>> {
        self.github.issue_states(asks)
    }
}
