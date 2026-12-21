use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt;
use std::future::Future;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::OnceCell;
use tokio::time::Instant;

use crate::github_app::{GithubApp, Secret, warn_once};

use crate::t3::BoxFut;

const GH_DEADLINE: Duration = Duration::from_secs(30);

pub const SUB_ISSUES_HEADERS: &[(&str, &str)] = &[("GraphQL-Features", "sub_issues")];

pub const REPO_ID: &str = "query RepoId($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    id
    nameWithOwner
  }
}";

pub const ISSUE_NODE: &str = "query IssueNode($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    id
    nameWithOwner
    issue(number: $number) {
      id
      number
      url
      title
      state
      createdAt
      parent { id number repository { nameWithOwner } }
      blockedBy(first: 100) {
        nodes { id number repository { nameWithOwner } }
      }
      labels(first: 100) {
        nodes { id name }
      }
    }
  }
}";

pub const REPO_LABEL: &str = "query RepoLabel($owner: String!, $name: String!, $label: String!) {
  repository(owner: $owner, name: $name) {
    id
    label(name: $label) { id name }
  }
}";

pub const CREATE_LABEL: &str =
    "mutation CreateLabel($repoId: ID!, $name: String!, $color: String!, $description: String) {
  createLabel(input: { repositoryId: $repoId, name: $name, color: $color, description: $description }) {
    label { id name }
  }
}";

pub const ADD_LABELS: &str = "mutation AddLabelsToLabelable($labelableId: ID!, $labelIds: [ID!]!) {
  addLabelsToLabelable(input: { labelableId: $labelableId, labelIds: $labelIds }) {
    labelable { __typename }
  }
}";

pub const REMOVE_LABELS: &str = "mutation RemoveLabelsFromLabelable($labelableId: ID!, $labelIds: [ID!]!) {
  removeLabelsFromLabelable(input: { labelableId: $labelableId, labelIds: $labelIds }) {
    labelable { __typename }
  }
}";

pub const ADD_BLOCKED_BY: &str = "mutation AddBlockedBy($issueId: ID!, $blockingIssueId: ID!) {
  addBlockedBy(input: { issueId: $issueId, blockingIssueId: $blockingIssueId }) {
    issue { id number }
    blockingIssue { id number }
  }
}";

pub const REMOVE_BLOCKED_BY: &str = "mutation RemoveBlockedBy($issueId: ID!, $blockingIssueId: ID!) {
  removeBlockedBy(input: { issueId: $issueId, blockingIssueId: $blockingIssueId }) {
    issue { id number }
    blockingIssue { id number }
  }
}";

pub const ADD_SUB_ISSUE: &str = "mutation AddSubIssue($issueId: ID!, $subIssueId: ID!, $replaceParent: Boolean) {
  addSubIssue(input: { issueId: $issueId, subIssueId: $subIssueId, replaceParent: $replaceParent }) {
    issue { id number }
    subIssue { id number }
  }
}";

pub const REMOVE_SUB_ISSUE: &str = "mutation RemoveSubIssue($issueId: ID!, $subIssueId: ID!) {
  removeSubIssue(input: { issueId: $issueId, subIssueId: $subIssueId }) {
    issue { id number }
    subIssue { id number }
  }
}";

pub const CREATE_ISSUE: &str = "mutation CreateIssue($repoId: ID!, $title: String!, $body: String, $labelIds: [ID!]) {
  createIssue(input: { repositoryId: $repoId, title: $title, body: $body, labelIds: $labelIds }) {
    issue { id number url title }
  }
}";

pub const ISSUE_STATUS: &str = "query IssueStatus($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    id
    planningStatuses(first: 100) { nodes { id name } }
    issue(number: $number) {
      id
      state
      stateReason
      status { id name }
    }
  }
}";

pub const SET_ISSUE_STATUS: &str = "mutation SetIssueStatus($issueId: ID!, $statusId: ID!) {
  setIssueStatus(input: { issueId: $issueId, statusId: $statusId }) {
    issue { id status { id name } }
  }
}";

macro_rules! flow_pr_fields {
    () => {
        "id number title url body isDraft author { login } baseRefName baseRefOid headRefName headRefOid isCrossRepository
        closingIssuesReferences(first: 20) { nodes { number repository { nameWithOwner } } }
        files(first: 100) @include(if: $withPrFiles) { pageInfo { hasNextPage endCursor } nodes { path } }"
    };
}
pub(crate) use flow_pr_fields;

macro_rules! issue_pr_ref_fields {
    () => {
        "closedByPullRequestsReferences(first: 20, includeClosedPrs: false) {
          pageInfo { hasNextPage endCursor }
          nodes { number title url isDraft state isCrossRepository headRefName repository { nameWithOwner } author { login } }
        }
        timelineItems(itemTypes: [CROSS_REFERENCED_EVENT], first: 50) {
          pageInfo { hasNextPage endCursor }
          nodes {
            ... on CrossReferencedEvent {
              source {
                ... on PullRequest {
                  number title url isDraft state isCrossRepository headRefName repository { nameWithOwner } author { login }
                }
              }
            }
          }
        }"
    };
}
pub(crate) use issue_pr_ref_fields;

pub const FLOW_ISSUE_OPEN_PRS: &str = concat!(
    "query FlowIssueOpenPrs($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    id
    nameWithOwner
    issue(number: $number) {
      id
      state
      ",
    issue_pr_ref_fields!(),
    "
    }
  }
}"
);

pub const FLOW_ISSUE_CLOSED_BY_PRS_TAIL: &str = "query FlowIssueClosedByPrsTail($owner: String!, $name: String!, $number: Int!, $after: String!) {
  repository(owner: $owner, name: $name) {
    id
    nameWithOwner
    issue(number: $number) {
      id
      state
      closedByPullRequestsReferences(first: 20, after: $after, includeClosedPrs: false) {
        pageInfo { hasNextPage endCursor }
        nodes { number title url isDraft state isCrossRepository headRefName repository { nameWithOwner } author { login } }
      }
    }
  }
}";

pub const FLOW_ISSUE_CROSS_REFS_TAIL: &str = "query FlowIssueCrossRefsTail($owner: String!, $name: String!, $number: Int!, $after: String!) {
  repository(owner: $owner, name: $name) {
    id
    nameWithOwner
    issue(number: $number) {
      id
      state
      timelineItems(itemTypes: [CROSS_REFERENCED_EVENT], first: 50, after: $after) {
        pageInfo { hasNextPage endCursor }
        nodes {
          ... on CrossReferencedEvent {
            source {
              ... on PullRequest {
                number title url isDraft state isCrossRepository headRefName repository { nameWithOwner } author { login }
              }
            }
          }
        }
      }
    }
  }
}";

macro_rules! flow_open_prs {
    () => {
        concat!(
            "pullRequests(states: OPEN, first: 100, after: $after, orderBy: {field: UPDATED_AT, direction: DESC}) {
      pageInfo { hasNextPage endCursor }
      nodes { ",
            flow_pr_fields!(),
            " }
    }"
        )
    };
}

pub const FLOW_OPEN_PRS: &str = concat!(
    "query FlowOpenPrs($owner: String!, $name: String!, $after: String, $withPrFiles: Boolean!) {
  repository(owner: $owner, name: $name) {
    id nameWithOwner
    defaultBranchRef { name }
    ",
    flow_open_prs!(),
    "
  }
}"
);

pub const FLOW_OPEN_PRS_TAIL: &str = concat!(
    "query FlowOpenPrs($repoId: ID!, $after: String!, $withPrFiles: Boolean!) {
  repository: node(id: $repoId) {
    ... on Repository { nameWithOwner ",
    flow_open_prs!(),
    " }
  }
}"
);

pub const FLOW_RESERVE_OPEN_PRS: &str = concat!(
    "query FlowReserveOpenPrs($owner: String!, $name: String!, $after: String, $withPrFiles: Boolean!) {
  repository(owner: $owner, name: $name) {
    id nameWithOwner
    defaultBranchRef { name }
    ",
    flow_open_prs!(),
    "
  }
}"
);

pub const FLOW_RESERVE_OPEN_PRS_TAIL: &str = concat!(
    "query FlowReserveOpenPrs($repoId: ID!, $after: String!, $withPrFiles: Boolean!) {
  repository: node(id: $repoId) {
    ... on Repository { nameWithOwner ",
    flow_open_prs!(),
    " }
  }
}"
);

pub const FLOW_PR_FILES: &str = "query FlowPrFiles($id: ID!, $after: String!) {
  node(id: $id) {
    ... on PullRequest {
      repository { nameWithOwner }
      headRefOid baseRefOid
      files(first: 100, after: $after) {
        pageInfo { hasNextPage endCursor }
        nodes { path }
      }
    }
  }
}";

pub const FLOW_BRANCH_MERGED: &str = "query FlowBranchMerged(";

pub trait GitHub: Send + Sync {
    fn batch_app(&self) -> Result<Option<GithubApp>> {
        Ok(None)
    }

    fn graphql<'a>(&'a self, query: &'a str, variables: Value) -> BoxFut<'a, Result<Value>>;

    fn graphql_with_headers<'a>(
        &'a self,
        query: &'a str,
        variables: Value,
        headers: &'a [(&'a str, &'a str)],
    ) -> BoxFut<'a, Result<Value>> {
        let _ = headers;
        self.graphql(query, variables)
    }
}

pub(crate) type OnWrite = std::sync::Arc<dyn Fn() + Send + Sync>;

pub(crate) struct CountingWrites {
    inner: std::sync::Arc<dyn GitHub>,
    on_write: OnWrite,
}

impl CountingWrites {
    pub(crate) fn wrap(inner: std::sync::Arc<dyn GitHub>, on_write: OnWrite) -> std::sync::Arc<dyn GitHub> {
        std::sync::Arc::new(CountingWrites { inner, on_write })
    }

    fn counted<'a>(&'a self, query: &str, call: BoxFut<'a, Result<Value>>) -> BoxFut<'a, Result<Value>> {
        if !query.trim_start().starts_with("mutation") {
            return call;
        }
        Box::pin(async move {
            (self.on_write)();
            let _wrote = WroteOnDrop(&*self.on_write);
            call.await
        })
    }
}

struct WroteOnDrop<'a>(&'a (dyn Fn() + Send + Sync));

impl Drop for WroteOnDrop<'_> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl GitHub for CountingWrites {
    fn batch_app(&self) -> Result<Option<GithubApp>> {
        self.inner.batch_app()
    }

    fn graphql<'a>(&'a self, query: &'a str, variables: Value) -> BoxFut<'a, Result<Value>> {
        self.counted(query, self.inner.graphql(query, variables))
    }

    fn graphql_with_headers<'a>(
        &'a self,
        query: &'a str,
        variables: Value,
        headers: &'a [(&'a str, &'a str)],
    ) -> BoxFut<'a, Result<Value>> {
        self.counted(query, self.inner.graphql_with_headers(query, variables, headers))
    }
}

/// The GitHub identity a call runs as: an App installation token, or `None` for the user's own login.
pub trait CallIdentity: Send + Sync {
    fn batch_app(&self) -> Result<Option<GithubApp>> {
        Ok(None)
    }

    fn token<'a>(&'a self, scope: &'a Scope) -> BoxFut<'a, std::result::Result<Option<Secret>, String>>;
}

/// The service's own route: the agent GitHub App where it reaches the scope, else the user's login.
pub struct AppRoute;

impl CallIdentity for AppRoute {
    fn batch_app(&self) -> Result<Option<GithubApp>> {
        crate::github_app::own_config()?
            .map(|config| GithubApp::new(&config, GithubApp::default_cache_path()))
            .transpose()
    }

    fn token<'a>(&'a self, scope: &'a Scope) -> BoxFut<'a, std::result::Result<Option<Secret>, String>> {
        Box::pin(async move {
            let names: Vec<&str> = scope.names.iter().map(String::as_str).collect();
            crate::github_app::own_call_token(&scope.owner, &names).await
        })
    }
}

pub struct GhCli {
    program: OsString,
    identity: Arc<dyn CallIdentity>,
}

impl Default for GhCli {
    fn default() -> GhCli {
        GhCli::new("gh", Arc::new(AppRoute))
    }
}

impl GhCli {
    pub fn new(program: impl Into<OsString>, identity: Arc<dyn CallIdentity>) -> GhCli {
        GhCli { program: program.into(), identity }
    }
}

impl GitHub for GhCli {
    fn batch_app(&self) -> Result<Option<GithubApp>> {
        self.identity.batch_app()
    }

    fn graphql<'a>(&'a self, query: &'a str, variables: Value) -> BoxFut<'a, Result<Value>> {
        self.graphql_with_headers(query, variables, &[])
    }

    fn graphql_with_headers<'a>(
        &'a self,
        query: &'a str,
        variables: Value,
        headers: &'a [(&'a str, &'a str)],
    ) -> BoxFut<'a, Result<Value>> {
        Box::pin(async move {
            let scope = call_scope(&variables);
            let body = serde_json::to_vec(&json!({"query": query, "variables": variables}))?;
            let mut cmd = tokio::process::Command::new(&self.program);
            cmd.env_remove(crate::github_app::THREAD_ENV);
            if let Some(scope) = scope
                && let Some(token) = call_token(&scope, || self.identity.token(&scope)).await
            {
                cmd.env("GH_TOKEN", token.expose());
            }
            cmd.args(["api", "graphql"]);
            for (k, v) in headers {
                cmd.args(["-H", &format!("{k}: {v}")]);
            }
            let mut child = cmd
                .args(["--input", "-"])
                .env("GH_PROMPT_DISABLED", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| anyhow!("cannot run gh: {e}"))?;
            let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("gh has no stdin"))?;
            let run = async move {
                stdin.write_all(&body).await?;
                drop(stdin);
                child.wait_with_output().await
            };
            let out = tokio::time::timeout(GH_DEADLINE, run)
                .await
                .map_err(|_| anyhow!("gh api graphql timed out after {}s", GH_DEADLINE.as_secs()))??;
            gh_response(out.status.success(), &out.stdout, &out.stderr)
        })
    }
}

#[derive(Default)]
struct Pin(OnceCell<Option<Secret>>);

tokio::task_local! {
    static PIN: Arc<Pin>;
}

/// Runs one paged read so every page runs as the GitHub identity its first page chose. A read
/// nested in another paged read shares the outer read's identity.
pub async fn paged<F: Future>(read: F) -> F::Output {
    if PIN.try_with(|_| ()).is_ok() {
        return read.await;
    }
    PIN.scope(Arc::default(), read).await
}

pub(crate) async fn paged_repo<F: Future>(repo: &str, read: F) -> F::Output {
    as_repos(&[repo], paged(read)).await
}

/// The token a call in `scope` runs with, `None` for the user's own login. Inside [`paged`], the
/// read's first call with a scope chooses, and every later call reuses its choice, even one that
/// names the repository by the name GitHub redirected page one to, so a failed App token mint
/// sends the whole read down one route.
pub async fn call_token<'a, F>(scope: &Scope, resolve: F) -> Option<Secret>
where
    F: FnOnce() -> BoxFut<'a, std::result::Result<Option<Secret>, String>>,
{
    let choose = async {
        match resolve().await {
            Ok(token) => token,
            Err(reason) => {
                warn_once(&scope.owner, &reason);
                None
            }
        }
    };
    match PIN.try_with(Arc::clone) {
        Ok(pin) => pin.0.get_or_init(|| choose).await.clone(),
        Err(_) => choose.await,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub owner: String,
    pub names: Vec<String>,
}

impl Scope {
    fn new(owner: &str, names: impl IntoIterator<Item = String>) -> Scope {
        let mut kept: Vec<String> = Vec::new();
        for name in names {
            if !kept.iter().any(|k| k.eq_ignore_ascii_case(&name)) {
                kept.push(name);
            }
        }
        Scope { owner: owner.to_string(), names: kept }
    }
}

tokio::task_local! {
    static SCOPE: Scope;
}

tokio::task_local! {
    static OWNER_DEADLINE: (Instant, Duration);
}

pub(crate) const OWNER_READ_LIMIT: Duration = Duration::from_secs(60);

pub(crate) fn read_deadline() -> Option<Instant> {
    OWNER_DEADLINE.try_with(|(at, _)| *at).ok()
}

pub(crate) fn check_deadline() -> Result<()> {
    if let Ok((at, limit)) = OWNER_DEADLINE.try_with(|deadline| *deadline)
        && Instant::now() >= at
    {
        bail!("GitHub gave no answer in {}s", limit.as_secs());
    }
    Ok(())
}

pub(crate) async fn owner_read<T>(read: impl Future<Output = Result<T>>) -> Result<T> {
    owner_read_for(OWNER_READ_LIMIT, read).await
}

pub(crate) async fn owner_read_for<T>(limit: Duration, read: impl Future<Output = Result<T>>) -> Result<T> {
    check_deadline()?;
    let deadline = (Instant::now() + limit, limit);
    let (at, limit) = OWNER_DEADLINE.try_with(|outer| deadline.min(*outer)).unwrap_or(deadline);
    OWNER_DEADLINE
        .scope((at, limit), tokio::time::timeout_at(at, read))
        .await
        .map_err(|_| anyhow!("GitHub gave no answer in {}s", limit.as_secs()))?
}

pub(crate) struct OwnerBatch {
    pub indices: Vec<usize>,
    unresolved: HashSet<String>,
    scope: Option<Scope>,
    pin: Arc<Pin>,
}

impl OwnerBatch {
    pub fn uses_app(&self) -> bool {
        self.pin.0.get().is_some_and(Option::is_some)
    }

    pub async fn with_login<F: Future>(&self, read: F) -> F::Output {
        self.run(PIN.scope(Arc::new(Pin(OnceCell::new_with(Some(None)))), read)).await
    }

    pub fn unresolved(&self, repo: &str) -> bool {
        !self.unresolved.is_empty() && self.unresolved.contains(&repo.to_ascii_lowercase())
    }

    pub async fn run<F: Future>(&self, read: F) -> F::Output {
        let read = PIN.scope(self.pin.clone(), read);
        match self.scope.clone() {
            Some(scope) => SCOPE.scope(scope, read).await,
            None => read.await,
        }
    }
}

pub(crate) async fn owner_batches(gh: &dyn GitHub, repos: &[&str]) -> Vec<OwnerBatch> {
    if repos.is_empty() {
        return Vec::new();
    }
    let batch = |indices: Vec<usize>, token, unresolved| {
        let names: Vec<_> = indices.iter().map(|&i| repos[i]).collect();
        OwnerBatch { indices, unresolved, scope: repos_scope(&names), pin: Arc::new(Pin(OnceCell::new_with(token))) }
    };
    let app = match gh.batch_app() {
        Ok(Some(app)) => app,
        Ok(None) => return vec![batch((0..repos.len()).collect(), None, HashSet::new())],
        Err(e) => {
            warn_once(repos[0], &format!("{e:#}"));
            let unresolved = repos.iter().map(|repo| repo.to_ascii_lowercase()).collect();
            return vec![batch((0..repos.len()).collect(), Some(None), unresolved)];
        }
    };
    let mut owners = std::collections::BTreeMap::<String, Vec<usize>>::new();
    let mut user = Vec::new();
    let mut unresolved = HashSet::new();
    for (i, repo) in repos.iter().enumerate() {
        match crate::github_app::split_repo(repo) {
            Some((owner, _)) => owners.entry(owner.to_ascii_lowercase()).or_default().push(i),
            None => user.push(i),
        }
    }
    let mut batches = Vec::new();
    let now = Instant::now();
    let end = read_deadline().unwrap_or(now + OWNER_READ_LIMIT);
    let route_by = now + end.saturating_duration_since(now) / 2;
    for (owner, indices) in owners {
        let names: Vec<_> = indices.iter().map(|&i| repos[i]).collect();
        let scope = repos_scope(&names).unwrap();
        match app.read_selection(&owner, &scope.names, jiff::Timestamp::now(), route_by).await {
            Ok(Some(selection)) => {
                let (other, selected): (Vec<_>, Vec<_>) = indices.into_iter().partition(|&i| {
                    let key = repos[i].to_ascii_lowercase();
                    selection.outside.contains(&key) || selection.unresolved.contains(&key)
                });
                unresolved.extend(selection.unresolved);
                user.extend(other);
                if !selected.is_empty() {
                    batches.push(batch(selected, Some(Some(selection.token)), HashSet::new()));
                }
            }
            Ok(None) => user.extend(indices),
            Err(e) => {
                warn_once(&owner, &format!("{e:#}"));
                unresolved.extend(names.into_iter().map(str::to_ascii_lowercase));
                user.extend(indices);
            }
        }
    }
    if !user.is_empty() {
        user.sort_unstable();
        batches.insert(0, batch(user, Some(None), unresolved));
    }
    batches
}

pub async fn as_repos<F: std::future::Future>(repos: &[&str], f: F) -> F::Output {
    match repos_scope(repos) {
        Some(scope) => SCOPE.scope(scope, f).await,
        None => f.await,
    }
}

pub async fn as_owner<F: std::future::Future>(owner: &str, f: F) -> F::Output {
    match owner {
        "" => f.await,
        owner => SCOPE.scope(Scope::new(owner, Vec::new()), f).await,
    }
}

pub fn repos_scope(repos: &[&str]) -> Option<Scope> {
    let mut split = repos.iter().map(|r| r.split_once('/').filter(|(o, n)| !o.is_empty() && !n.is_empty()));
    let (owner, first) = split.next()??;
    let mut names = vec![first.to_string()];
    for (o, n) in split.collect::<Option<Vec<_>>>()? {
        if !o.eq_ignore_ascii_case(owner) {
            return None;
        }
        names.push(n.to_string());
    }
    Some(Scope::new(owner, names))
}

pub fn call_scope(variables: &Value) -> Option<Scope> {
    request_scope(variables).or_else(|| SCOPE.try_with(Scope::clone).ok())
}

pub fn request_scope(variables: &Value) -> Option<Scope> {
    if let Some(owner) = variables.get("owner").and_then(Value::as_str) {
        let names = variables.get("name").and_then(Value::as_str).map(str::to_string);
        return Some(Scope::new(owner, names));
    }
    let vars = variables.as_object()?;
    let mut owner: Option<&str> = None;
    let mut names = Vec::new();
    let mut every_named = true;
    for (k, v) in vars {
        let Some(i) = k.strip_prefix('o').filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit())) else {
            continue;
        };
        let Some(o) = v.as_str() else { continue };
        match owner {
            Some(first) if !first.eq_ignore_ascii_case(o) => return None,
            Some(_) => {}
            None => owner = Some(o),
        }
        match vars.get(&format!("r{i}")).and_then(Value::as_str) {
            Some(name) => names.push(name.to_string()),
            None => every_named = false,
        }
    }
    let names = if every_named { names } else { Vec::new() };
    owner.map(|o| Scope::new(o, names))
}

pub fn gh_response(ok: bool, stdout: &[u8], stderr: &[u8]) -> Result<Value> {
    if let Ok(v) = serde_json::from_slice::<Value>(stdout)
        && (v.get("data").is_some() || v.get("errors").is_some())
    {
        return Ok(v);
    }
    let err = String::from_utf8_lossy(stderr).trim().to_string();
    if ok {
        bail!("gh api graphql returned no GraphQL response");
    }
    bail!("gh api graphql failed: {}", if err.is_empty() { "no output" } else { &err })
}

pub fn errors(resp: &Value) -> Option<String> {
    let errs = resp["errors"].as_array().filter(|a| !a.is_empty())?;
    let msgs: Vec<&str> = errs.iter().filter_map(|e| e["message"].as_str()).collect();
    Some(if msgs.is_empty() { "GitHub returned an error".into() } else { msgs.join("; ") })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphQlError {
    pub message: String,
    pub permission: bool,
}

impl GraphQlError {
    pub fn new(message: impl Into<String>, permission: bool) -> Self {
        Self { message: message.into(), permission }
    }

    pub fn from_transport(err: anyhow::Error) -> Self {
        let message = err.to_string();
        let permission = is_permission_message(&message);
        Self { message, permission }
    }
}

impl fmt::Display for GraphQlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for GraphQlError {}

pub fn is_permission_message(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    [
        "permission",
        "forbidden",
        "not accessible",
        "insufficient",
        "must have push",
        "must have write",
        "must have triage",
        "must have admin",
        "viewer does not have",
        "cannot modify",
        "unauthorized",
        "http 403",
        "status 403",
        "not logged in",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub fn graphql_error(resp: &Value) -> Option<GraphQlError> {
    let errs = resp["errors"].as_array().filter(|a| !a.is_empty())?;
    let msgs: Vec<&str> = errs.iter().filter_map(|e| e["message"].as_str()).collect();
    let message = if msgs.is_empty() { "GitHub returned an error".to_string() } else { msgs.join("; ") };
    let typed_perm = errs.iter().any(|e| {
        e["type"]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case("FORBIDDEN") || t.eq_ignore_ascii_case("INSUFFICIENT_SCOPES"))
    });
    let permission = typed_perm || is_permission_message(&message);
    Some(GraphQlError { message, permission })
}

fn is_already_blocked_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("already blocked")
        || lower.contains("already exists")
        || lower.contains("already linked")
        || lower.contains("has already been added")
        || lower.contains("duplicate")
        || lower.contains("relationship already")
}

pub fn is_parent_conflict_message(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("already has a parent")
        || lower.contains("only have one parent")
        || lower.contains("different parent")
        || lower.contains("parent conflict")
}

fn is_already_sub_issue_error(msg: &str) -> bool {
    // Do NOT treat "already has a parent" (different parent conflict) as idempotent success.
    if is_parent_conflict_message(msg) {
        return false;
    }
    let lower = msg.to_ascii_lowercase();
    lower.contains("already a sub-issue")
        || lower.contains("already a sub issue")
        || lower.contains("duplicate sub-issue")
        || lower.contains("duplicate sub issue")
        || lower.contains("sub-issue is already")
        || lower.contains("already exists")
        || lower.contains("already linked")
        || lower.contains("parent already has")
}

fn is_not_blocked_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("not blocked")
        || lower.contains("does not block")
        || lower.contains("dependency does not exist")
        || lower.contains("relationship does not exist")
        || lower.contains("no blocking relationship")
}

fn is_not_sub_issue_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("not a sub-issue")
        || lower.contains("not a sub issue")
        || lower.contains("sub-issue does not exist")
        || lower.contains("sub-issue relationship does not exist")
}

fn is_label_exists_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("already exists") || lower.contains("already been taken")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoNode {
    pub id: String,
    pub owner: String,
    pub name: String,
    pub name_with_owner: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueNodeRef {
    pub id: String,
    pub repo: String,
    pub number: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelNode {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueNode {
    pub id: String,
    pub repo_id: String,
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub title: String,
    pub closed: bool,
    pub created_at: Option<String>,
    pub parent: Option<IssueNodeRef>,
    pub blocked_by: Vec<IssueNodeRef>,
    pub labels: Vec<LabelNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedIssue {
    pub id: String,
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    AlreadyLinked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlinkOutcome {
    Removed,
    NotLinked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnsureLabelOutcome {
    Existing(LabelNode),
    Created(LabelNode),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueStatusOutcome {
    Set { status: String, previous: Option<String> },
    Unchanged { status: String },
    Kept { status: String },
    NoStatuses,
    UnknownStatus { wanted: String, available: Vec<String> },
    StillOpen,
    OtherIssue,
    IssueClosed { status: Option<String> },
}

pub const STATUS_DONE: &str = "Done";
pub const STATUS_NOT_PLANNED: &str = "Not planned";

#[derive(Clone, Copy, Debug)]
pub enum StatusMove<'a> {
    To(&'a str),
    WhileOpen { status: &'a str, only_from: Option<&'a [&'a str]>, node: Option<&'a str> },
    Closed { node: Option<&'a str> },
}

#[derive(Clone, Copy, Debug)]
pub struct LabelSpec<'a> {
    pub name: &'a str,
    pub alt_name: Option<&'a str>,
    pub color: &'a str,
    pub description: Option<&'a str>,
}

fn parse_issue_node_ref(v: &Value) -> Option<IssueNodeRef> {
    let id = v["id"].as_str()?.to_string();
    let number = v["number"].as_u64()?;
    let repo = v["repository"]["nameWithOwner"].as_str()?.to_string();
    Some(IssueNodeRef { id, repo, number })
}

pub async fn read_repo(gh: &dyn GitHub, owner: &str, name: &str) -> std::result::Result<RepoNode, GraphQlError> {
    let resp =
        gh.graphql(REPO_ID, json!({"owner": owner, "name": name})).await.map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        return Err(err);
    }
    let repo = &resp["data"]["repository"];
    let id = repo["id"]
        .as_str()
        .ok_or_else(|| GraphQlError::new(format!("repository {owner}/{name} was not found"), false))?
        .to_string();
    let name_with_owner = repo["nameWithOwner"].as_str().map_or_else(|| format!("{owner}/{name}"), String::from);
    let (canon_owner, canon_name) = name_with_owner.split_once('/').unwrap_or((owner, name));
    Ok(RepoNode { id, owner: canon_owner.to_string(), name: canon_name.to_string(), name_with_owner })
}

pub async fn read_issue_node(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    number: u64,
) -> std::result::Result<IssueNode, GraphQlError> {
    if number == 0 || number > i32::MAX as u64 {
        return Err(GraphQlError::new(format!("invalid GitHub issue number #{number}"), false));
    }
    let resp = gh
        .graphql(ISSUE_NODE, json!({"owner": owner, "name": name, "number": number}))
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        return Err(err);
    }
    let repo = &resp["data"]["repository"];
    let repo_id = repo["id"]
        .as_str()
        .ok_or_else(|| GraphQlError::new(format!("repository {owner}/{name} was not found"), false))?
        .to_string();
    let repo_name = repo["nameWithOwner"].as_str().map_or_else(|| format!("{owner}/{name}"), String::from);
    let issue = &repo["issue"];
    let id = issue["id"]
        .as_str()
        .ok_or_else(|| GraphQlError::new(format!("{repo_name}#{number} was not found"), false))?
        .to_string();
    let num = issue["number"].as_u64().unwrap_or(number);
    let url =
        issue["url"].as_str().map_or_else(|| format!("https://github.com/{repo_name}/issues/{num}"), String::from);
    let title = issue["title"].as_str().unwrap_or_default().to_string();
    let closed = issue["state"] == "CLOSED";
    let parent = parse_issue_node_ref(&issue["parent"]);
    let blocked_by =
        issue["blockedBy"]["nodes"].as_array().into_iter().flatten().filter_map(parse_issue_node_ref).collect();
    let labels = issue["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| Some(LabelNode { id: l["id"].as_str()?.to_string(), name: l["name"].as_str()?.to_string() }))
        .collect();
    let created_at = issue["createdAt"].as_str().map(String::from);
    Ok(IssueNode {
        id,
        repo_id,
        repo: repo_name,
        number: num,
        url,
        title,
        closed,
        created_at,
        parent,
        blocked_by,
        labels,
    })
}

pub async fn find_label(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    label: &str,
) -> std::result::Result<Option<LabelNode>, GraphQlError> {
    let resp = gh
        .graphql(REPO_LABEL, json!({"owner": owner, "name": name, "label": label}))
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        return Err(err);
    }
    let node = &resp["data"]["repository"]["label"];
    let Some(id) = node["id"].as_str() else {
        return Ok(None);
    };
    let found_name = node["name"].as_str().unwrap_or(label).to_string();
    Ok(Some(LabelNode { id: id.to_string(), name: found_name }))
}

pub async fn ensure_label(
    gh: &dyn GitHub,
    repo: &RepoNode,
    spec: &LabelSpec<'_>,
) -> std::result::Result<EnsureLabelOutcome, GraphQlError> {
    as_repos(&[&repo.name_with_owner], ensure_label_as(gh, repo, spec)).await
}

async fn ensure_label_as(
    gh: &dyn GitHub,
    repo: &RepoNode,
    spec: &LabelSpec<'_>,
) -> std::result::Result<EnsureLabelOutcome, GraphQlError> {
    if let Some(found) = find_label(gh, &repo.owner, &repo.name, spec.name).await? {
        return Ok(EnsureLabelOutcome::Existing(found));
    }
    if let Some(alt) = spec.alt_name
        && !alt.eq_ignore_ascii_case(spec.name)
        && let Some(found) = find_label(gh, &repo.owner, &repo.name, alt).await?
    {
        return Ok(EnsureLabelOutcome::Existing(found));
    }
    let resp = gh
        .graphql(
            CREATE_LABEL,
            json!({
                "repoId": repo.id,
                "name": spec.name,
                "color": spec.color,
                "description": spec.description,
            }),
        )
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        if is_label_exists_error(&err.message)
            && let Some(found) = find_label(gh, &repo.owner, &repo.name, spec.name).await?
        {
            return Ok(EnsureLabelOutcome::Existing(found));
        }
        return Err(err);
    }
    let node = &resp["data"]["createLabel"]["label"];
    let id = node["id"]
        .as_str()
        .ok_or_else(|| GraphQlError::new(format!("GitHub returned no label id for {:?}", spec.name), false))?
        .to_string();
    let name = node["name"].as_str().unwrap_or(spec.name).to_string();
    Ok(EnsureLabelOutcome::Created(LabelNode { id, name }))
}

pub async fn add_labels(
    gh: &dyn GitHub,
    labelable_id: &str,
    label_ids: &[String],
) -> std::result::Result<(), GraphQlError> {
    if label_ids.is_empty() {
        return Ok(());
    }
    let resp = gh
        .graphql(ADD_LABELS, json!({"labelableId": labelable_id, "labelIds": label_ids}))
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        return Err(err);
    }
    Ok(())
}

pub async fn remove_labels(
    gh: &dyn GitHub,
    labelable_id: &str,
    label_ids: &[String],
) -> std::result::Result<(), GraphQlError> {
    if label_ids.is_empty() {
        return Ok(());
    }
    let resp = gh
        .graphql(REMOVE_LABELS, json!({"labelableId": labelable_id, "labelIds": label_ids}))
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        return Err(err);
    }
    Ok(())
}

pub async fn add_blocked_by(
    gh: &dyn GitHub,
    issue_id: &str,
    blocking_issue_id: &str,
) -> std::result::Result<LinkOutcome, GraphQlError> {
    let resp = gh
        .graphql(ADD_BLOCKED_BY, json!({"issueId": issue_id, "blockingIssueId": blocking_issue_id}))
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        if is_already_blocked_error(&err.message) {
            return Ok(LinkOutcome::AlreadyLinked);
        }
        return Err(err);
    }
    Ok(LinkOutcome::Linked)
}

pub async fn remove_blocked_by(
    gh: &dyn GitHub,
    issue_id: &str,
    blocking_issue_id: &str,
) -> std::result::Result<UnlinkOutcome, GraphQlError> {
    let resp = gh
        .graphql(REMOVE_BLOCKED_BY, json!({"issueId": issue_id, "blockingIssueId": blocking_issue_id}))
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        if is_not_blocked_error(&err.message) {
            return Ok(UnlinkOutcome::NotLinked);
        }
        return Err(err);
    }
    Ok(UnlinkOutcome::Removed)
}

pub async fn add_sub_issue(
    gh: &dyn GitHub,
    parent_id: &str,
    sub_issue_id: &str,
    replace_parent: bool,
) -> std::result::Result<LinkOutcome, GraphQlError> {
    let resp = gh
        .graphql_with_headers(
            ADD_SUB_ISSUE,
            json!({"issueId": parent_id, "subIssueId": sub_issue_id, "replaceParent": replace_parent}),
            SUB_ISSUES_HEADERS,
        )
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        if is_already_sub_issue_error(&err.message) {
            return Ok(LinkOutcome::AlreadyLinked);
        }
        return Err(err);
    }
    Ok(LinkOutcome::Linked)
}

pub async fn remove_sub_issue(
    gh: &dyn GitHub,
    parent_id: &str,
    sub_issue_id: &str,
) -> std::result::Result<UnlinkOutcome, GraphQlError> {
    let resp = gh
        .graphql_with_headers(
            REMOVE_SUB_ISSUE,
            json!({"issueId": parent_id, "subIssueId": sub_issue_id}),
            SUB_ISSUES_HEADERS,
        )
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        if is_not_sub_issue_error(&err.message) {
            return Ok(UnlinkOutcome::NotLinked);
        }
        return Err(err);
    }
    Ok(UnlinkOutcome::Removed)
}

pub async fn create_issue(
    gh: &dyn GitHub,
    repo: &RepoNode,
    title: &str,
    body: &str,
    label_ids: &[String],
) -> std::result::Result<CreatedIssue, GraphQlError> {
    as_repos(&[&repo.name_with_owner], create_issue_as(gh, repo, title, body, label_ids)).await
}

async fn create_issue_as(
    gh: &dyn GitHub,
    repo: &RepoNode,
    title: &str,
    body: &str,
    label_ids: &[String],
) -> std::result::Result<CreatedIssue, GraphQlError> {
    let mut vars = json!({"repoId": repo.id, "title": title, "body": body});
    if !label_ids.is_empty() {
        vars["labelIds"] = json!(label_ids);
    }
    let resp = gh.graphql(CREATE_ISSUE, vars).await.map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        return Err(err);
    }
    let issue = &resp["data"]["createIssue"]["issue"];
    let id = issue["id"]
        .as_str()
        .ok_or_else(|| GraphQlError::new("GitHub returned no created issue id", false))?
        .to_string();
    let number =
        issue["number"].as_u64().ok_or_else(|| GraphQlError::new("GitHub returned no created issue number", false))?;
    let url = issue["url"]
        .as_str()
        .map_or_else(|| format!("https://github.com/{}/issues/{number}", repo.name_with_owner), String::from);
    let out_title = issue["title"].as_str().unwrap_or(title).to_string();
    Ok(CreatedIssue { id, repo: repo.name_with_owner.clone(), number, url, title: out_title })
}

pub async fn set_issue_status(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    number: u64,
    status: &str,
) -> std::result::Result<IssueStatusOutcome, GraphQlError> {
    move_issue_status(gh, owner, name, number, StatusMove::To(status)).await
}

pub async fn move_issue_status(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    number: u64,
    mv: StatusMove<'_>,
) -> std::result::Result<IssueStatusOutcome, GraphQlError> {
    move_issue_status_guarded(gh, owner, name, number, mv, std::future::ready(Some(())))
        .await
        .map(|out| out.expect("unconditional status move"))
}

pub struct IssueState {
    pub node: Option<String>,
    pub open: bool,
}

pub async fn issue_state(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    number: u64,
) -> std::result::Result<IssueState, GraphQlError> {
    let read = async {
        let resp = gh
            .graphql(ISSUE_STATUS, json!({"owner": owner, "name": name, "number": number}))
            .await
            .map_err(GraphQlError::from_transport)?;
        if let Some(err) = graphql_error(&resp) {
            return Err(err);
        }
        let issue = &resp["data"]["repository"]["issue"];
        match issue["state"].as_str() {
            Some(state) => Ok(IssueState { node: issue["id"].as_str().map(String::from), open: state != "CLOSED" }),
            None => Err(GraphQlError::new(format!("{owner}/{name}#{number} was not found"), false)),
        }
    };
    as_repos(&[&format!("{owner}/{name}")], read).await
}

pub(crate) async fn move_issue_status_before_write<F, Fut>(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    number: u64,
    mv: StatusMove<'_>,
    before_write: F,
) -> std::result::Result<Option<IssueStatusOutcome>, GraphQlError>
where
    F: FnOnce(Option<String>, String) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    if number == 0 || number > i32::MAX as u64 {
        return Err(GraphQlError::new(format!("invalid GitHub issue number #{number}"), false));
    }
    as_repos(&[&format!("{owner}/{name}")], async {
        let resp = gh
            .graphql(ISSUE_STATUS, json!({"owner": owner, "name": name, "number": number}))
            .await
            .map_err(GraphQlError::from_transport)?;
        apply_issue_status_if(gh, owner, name, number, mv, &resp, before_write).await
    })
    .await
}

pub(crate) async fn move_issue_status_guarded<G>(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    number: u64,
    mv: StatusMove<'_>,
    guard: impl std::future::Future<Output = Option<G>>,
) -> std::result::Result<Option<IssueStatusOutcome>, GraphQlError> {
    if number == 0 || number > i32::MAX as u64 {
        return Err(GraphQlError::new(format!("invalid GitHub issue number #{number}"), false));
    }
    as_repos(&[&format!("{owner}/{name}")], async {
        let resp = gh
            .graphql(ISSUE_STATUS, json!({"owner": owner, "name": name, "number": number}))
            .await
            .map_err(GraphQlError::from_transport)?;
        let Some(_guard) = guard.await else { return Ok(None) };
        apply_issue_status_if(gh, owner, name, number, mv, &resp, |_, _| std::future::ready(true)).await
    })
    .await
}

async fn apply_issue_status_if<F, Fut>(
    gh: &dyn GitHub,
    owner: &str,
    name: &str,
    number: u64,
    mv: StatusMove<'_>,
    resp: &Value,
    before_write: F,
) -> std::result::Result<Option<IssueStatusOutcome>, GraphQlError>
where
    F: FnOnce(Option<String>, String) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    if let Some(err) = graphql_error(resp) {
        return Err(err);
    }
    let repo = &resp["data"]["repository"];
    if repo.is_null() {
        return Err(GraphQlError::new(format!("repository {owner}/{name} was not found"), false));
    }
    let statuses: Vec<(&str, &str)> = repo["planningStatuses"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| Some((n["id"].as_str()?, n["name"].as_str()?)))
        .collect();
    let issue = &repo["issue"];
    let closed = issue["state"] == "CLOSED";
    if let StatusMove::Closed { node: Some(node) } | StatusMove::WhileOpen { node: Some(node), .. } = mv
        && issue["id"].as_str().is_some_and(|id| id != node)
    {
        return Ok(Some(IssueStatusOutcome::OtherIssue));
    }
    if let StatusMove::Closed { .. } = mv
        && !closed
        && issue["id"].is_string()
    {
        return Ok(Some(IssueStatusOutcome::StillOpen));
    }
    if statuses.is_empty() {
        return Ok(Some(IssueStatusOutcome::NoStatuses));
    }
    let missing = || GraphQlError::new(format!("{owner}/{name}#{number} was not found"), false);
    if let StatusMove::WhileOpen { .. } = mv
        && closed
    {
        return Ok(Some(IssueStatusOutcome::IssueClosed {
            status: issue["status"]["name"].as_str().map(String::from),
        }));
    }
    let wanted = match mv {
        StatusMove::To(status) | StatusMove::WhileOpen { status, .. } => status.trim(),
        StatusMove::Closed { .. } if issue["id"].as_str().is_none() => return Err(missing()),
        StatusMove::Closed { .. } if issue["stateReason"] == "NOT_PLANNED" => STATUS_NOT_PLANNED,
        StatusMove::Closed { .. } => STATUS_DONE,
    };
    let Some(&(status_id, status_name)) = statuses.iter().find(|(_, n)| n.trim().eq_ignore_ascii_case(wanted)) else {
        return Ok(Some(IssueStatusOutcome::UnknownStatus {
            wanted: wanted.to_string(),
            available: statuses.iter().map(|(_, n)| (*n).to_string()).collect(),
        }));
    };
    let issue_id = issue["id"].as_str().ok_or_else(missing)?;
    if issue["status"]["id"].as_str() == Some(status_id) {
        return Ok(Some(IssueStatusOutcome::Unchanged { status: status_name.to_string() }));
    }
    let previous = issue["status"]["name"].as_str().map(String::from);
    if let (StatusMove::WhileOpen { only_from: Some(from), .. }, Some(current)) = (mv, previous.as_deref())
        && !from.iter().any(|f| f.trim().eq_ignore_ascii_case(current.trim()))
    {
        return Ok(Some(IssueStatusOutcome::Kept { status: current.to_string() }));
    }
    let repo_id = repo["id"].as_str().filter(|s| !s.is_empty()).map(String::from);
    if !before_write(repo_id, issue_id.to_string()).await {
        return Ok(None);
    }
    let resp = gh
        .graphql(SET_ISSUE_STATUS, json!({"issueId": issue_id, "statusId": status_id}))
        .await
        .map_err(GraphQlError::from_transport)?;
    if let Some(err) = graphql_error(&resp) {
        return Err(err);
    }
    Ok(Some(IssueStatusOutcome::Set { status: status_name.to_string(), previous }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    type Answer = std::result::Result<Option<&'static str>, &'static str>;

    struct Script(Mutex<Vec<Answer>>);

    impl Script {
        fn new(answers: &[Answer]) -> Script {
            Script(Mutex::new(answers.iter().rev().cloned().collect()))
        }

        fn left(&self) -> usize {
            self.0.lock().unwrap().len()
        }

        async fn token(&self, owner: &str) -> Option<String> {
            let scope = Scope::new(owner, ["widgets".to_string()]);
            let next = || -> BoxFut<'_, std::result::Result<Option<Secret>, String>> {
                Box::pin(async move {
                    let answer = self.0.lock().unwrap().pop().expect("an answer for every resolution");
                    answer.map(|t| t.map(Secret::new)).map_err(String::from)
                })
            };
            call_token(&scope, next).await.map(|t| t.expose().to_string())
        }
    }

    #[tokio::test]
    async fn a_mint_that_fails_after_the_first_page_keeps_the_app_for_the_read() {
        let script = Script::new(&[Ok(Some("ghs_one")), Err("GitHub answered 502 to POST")]);
        let pages = paged(async { [script.token("acme").await, script.token("acme").await] }).await;
        assert_eq!(pages, [Some("ghs_one".to_string()), Some("ghs_one".to_string())]);
        assert_eq!(script.left(), 1, "page two reuses page one's identity without resolving again");
    }

    #[tokio::test]
    async fn a_mint_that_fails_on_the_first_page_keeps_the_user_for_the_read() {
        let script = Script::new(&[Err("GitHub answered 502 to POST"), Ok(Some("ghs_two"))]);
        let pages = paged(async { [script.token("acme").await, script.token("ACME").await] }).await;
        assert_eq!(pages, [None, None]);
        assert_eq!(script.left(), 1);
    }

    #[tokio::test]
    async fn a_read_chooses_once_and_a_new_read_chooses_again() {
        let script = Script::new(&[Ok(Some("ghs_acme")), Ok(Some("ghs_next"))]);
        let read = paged(async {
            let nested = paged(script.token("acme")).await;
            [script.token("acme").await, script.token("moved").await, nested]
        });
        let first = Some("ghs_acme".to_string());
        assert_eq!(read.await, [first.clone(), first.clone(), first], "a redirected owner keeps page one's choice");
        assert_eq!(paged(script.token("acme")).await, Some("ghs_next".into()), "a new read chooses again");
        assert_eq!(script.left(), 0);
    }

    #[tokio::test]
    async fn a_call_outside_a_paged_read_chooses_each_time() {
        let script = Script::new(&[Ok(Some("ghs_one")), Err("no installation")]);
        assert_eq!(script.token("acme").await, Some("ghs_one".into()));
        assert_eq!(script.token("acme").await, None);
    }

    #[test]
    fn classifies_permission_and_idempotent_errors() {
        let forbidden = json!({"errors": [{"type": "FORBIDDEN", "message": "Resource not accessible by integration"}]});
        let err = graphql_error(&forbidden).unwrap();
        assert!(err.permission);

        let not_found = json!({"errors": [{"type": "NOT_FOUND", "message": "Could not resolve to an Issue"}]});
        let err = graphql_error(&not_found).unwrap();
        assert!(!err.permission);

        assert!(is_already_blocked_error("Issue is already blocked by this issue"));
        assert!(!is_already_blocked_error("Viewer does not have permission"));

        assert!(is_already_sub_issue_error("Sub-issue is already a sub-issue of this issue"));
        assert!(
            !is_already_sub_issue_error("Sub-issue already has a parent"),
            "different parent conflict must not be treated as already linked"
        );
        assert!(
            !is_already_sub_issue_error("Issue may only have one parent"),
            "single-parent conflict must not be treated as already linked"
        );

        assert!(is_not_blocked_error("Issue is not blocked by this issue"));
        assert!(is_not_sub_issue_error("Issue is not a sub-issue of this issue"));
        assert!(is_label_exists_error("Name has already been taken"));
    }
}
