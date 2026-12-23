use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Result, anyhow};
use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::agent_github::{Yaml, yaml_tree};
use crate::board::{Tracker, jira_site, parse_issue, parse_launch_issue, site_of_url};
use crate::clock::iso;
use crate::config::{Config, TrackersConfig};
use crate::jira_connector::Asker;
use crate::jira_search::{Backlinks, SEARCH_PAGE};
use crate::jira_upstream::{Bridge, Seen};
use crate::store::JiraKind;
use crate::t3::BoxFut;
use crate::wf::Wf;

pub(crate) const CLI_DEADLINE: Duration = Duration::from_secs(30);
pub const MAX_OUTPUT: usize = 4 << 20;
pub const MAX_PAGE_OUTPUT: usize = 16 << 20;
const MAX_STDERR: usize = 64 << 10;
const MAX_CONFIG: u64 = 256 << 10;
const CONFIG_DEADLINE: Duration = Duration::from_secs(5);
pub const MAX_DESCRIPTION: usize = 64 << 10;
pub const MAX_RELATED: usize = 200;
pub const MAX_CACHED: usize = 256;

static READS: AtomicU64 = AtomicU64::new(0);
pub const NO_TOKEN: &str = "it found no API token for this login in .netrc or the system keychain";

#[derive(Clone, Copy, Debug)]
pub struct Access<'a> {
    pub site: &'a str,
    pub cli: &'a str,
    pub config: &'a Path,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fetched {
    Issue(Value),
    Page(Vec<Value>),
    Status(u16),
    Cut,
    Failed(&'static str),
    NotRun(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub text: Arc<str>,
    pub login: Option<String>,
}

impl Snapshot {
    pub fn new(text: &str, login: Option<&str>) -> Self {
        Snapshot { text: text.into(), login: login.map(String::from) }
    }

    fn same_login(&self, other: &Snapshot) -> bool {
        match (&self.login, &other.login) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            (a, b) => a == b,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bound {
    To(Snapshot),
    Unread,
    Elsewhere(Option<String>),
}

pub trait Jira: Send + Sync {
    fn bind<'a>(&'a self, to: Access<'a>) -> BoxFut<'a, Bound>;
    fn view<'a>(&'a self, to: Access<'a>, key: &'a str, config: &'a Snapshot) -> BoxFut<'a, Fetched>;
    fn search<'a>(
        &'a self,
        to: Access<'a>,
        query: &'a Backlinks,
        after: Option<&'a str>,
        config: &'a Snapshot,
    ) -> BoxFut<'a, Fetched>;
    fn tenant<'a>(&'a self, site: &'a str) -> BoxFut<'a, Option<String>>;
}

pub struct JiraCli;

const TENANT_DEADLINE: Duration = Duration::from_secs(5);
const MAX_TENANT: usize = 4 << 10;

pub(crate) fn tenant_url(site: &str) -> String {
    format!("https://{site}/_edge/tenant_info")
}

pub(crate) fn cloud_id(raw: &str) -> Option<String> {
    let ok = !raw.is_empty() && raw.len() <= 64 && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    ok.then(|| raw.to_ascii_lowercase())
}

async fn fetch_tenant(site: &str) -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(TENANT_DEADLINE)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .build()
        .ok()?;
    let mut res = client.get(tenant_url(site)).send().await.ok()?;
    if res.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_TENANT {
            return None;
        }
    }
    let info: Value = serde_json::from_slice(&body).ok()?;
    cloud_id(info["cloudId"].as_str()?)
}

impl Jira for JiraCli {
    fn tenant<'a>(&'a self, site: &'a str) -> BoxFut<'a, Option<String>> {
        Box::pin(fetch_tenant(site))
    }

    fn bind<'a>(&'a self, to: Access<'a>) -> BoxFut<'a, Bound> {
        Box::pin(async move {
            let read = tokio::time::timeout(CONFIG_DEADLINE, read_config(to.config)).await;
            let Ok(Some(text)) = read else { return Bound::Unread };
            let read = yaml_tree(&text).and_then(|tree| {
                if tree.get("<<").is_some() {
                    return None;
                }
                let one = |name: &str| {
                    let mut found = tree.entries().iter().filter(|(k, _)| k.eq_ignore_ascii_case(name));
                    match (found.next(), found.next()) {
                        (None, _) => Some(None),
                        (Some((_, Yaml::Scalar(v))), None) => Some(Some(v.clone())),
                        _ => None,
                    }
                };
                let site = site_of_url(&one("server")??, |p| Some(p.len()))?;
                Some((site, one("login")?))
            });
            match read {
                Some((site, login)) if site == to.site => Bound::To(Snapshot::new(&text, login.as_deref())),
                other => Bound::Elsewhere(other.map(|(site, _)| site)),
            }
        })
    }

    fn view<'a>(&'a self, to: Access<'a>, key: &'a str, config: &'a Snapshot) -> BoxFut<'a, Fetched> {
        let args = vec!["issue".into(), "view".into(), key.into(), "--raw".into()];
        Box::pin(run_copied(to, config, Run { args, cap: MAX_OUTPUT, judge: answer }))
    }

    fn search<'a>(
        &'a self,
        to: Access<'a>,
        query: &'a Backlinks,
        after: Option<&'a str>,
        config: &'a Snapshot,
    ) -> BoxFut<'a, Fetched> {
        let Some(filter) = query.filter_after(after) else {
            let detail = format!("{} is no issue in project {} to search past", after.unwrap_or(""), query.project);
            return Box::pin(async move { Fetched::NotRun(detail) });
        };
        let args = vec![
            "issue".into(),
            "list".into(),
            "--project".into(),
            query.project.clone(),
            "--jql".into(),
            filter,
            "--order-by".into(),
            "key".into(),
            "--reverse".into(),
            "--paginate".into(),
            format!("0:{SEARCH_PAGE}"),
            "--raw".into(),
        ];
        Box::pin(run_copied(to, config, Run { args, cap: MAX_PAGE_OUTPUT, judge: page }))
    }
}

struct Run {
    args: Vec<String>,
    cap: usize,
    judge: fn(bool, &[u8], &[u8]) -> Fetched,
}

async fn run_copied(to: Access<'_>, config: &Snapshot, how: Run) -> Fetched {
    let copy = match PrivateCopy::write(&config.text) {
        Ok(copy) => copy,
        Err(e) => return Fetched::NotRun(format!("cannot copy the Jira CLI config for {}: {e}", to.site)),
    };
    let to = Access { config: &copy.file, ..to };
    run(to, how).await.unwrap_or_else(|e| Fetched::NotRun(format!("{e:#}")))
}

struct PrivateCopy {
    dir: PathBuf,
    file: PathBuf,
}

impl PrivateCopy {
    fn write(text: &str) -> std::io::Result<Self> {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(std::env::temp_dir);
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(std::io::Error::other)?;
        let dir = base.join(format!("inspan-jira-{}-{:016x}", std::process::id(), u64::from_le_bytes(nonce)));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        let copy = PrivateCopy { file: dir.join("config.yml"), dir };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&copy.file)?.write_all(text.as_bytes())?;
        Ok(copy)
    }
}

impl Drop for PrivateCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_dir(&self.dir);
    }
}

async fn read_config(path: &Path) -> Option<String> {
    let mut open = tokio::fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    open.custom_flags(libc::O_NONBLOCK);
    #[cfg(not(unix))]
    if !tokio::fs::metadata(path).await.ok()?.is_file() {
        return None;
    }
    let file = open.open(path).await.ok()?;
    if !file.metadata().await.ok()?.is_file() {
        return None;
    }
    let mut text = Vec::new();
    file.take(MAX_CONFIG + 1).read_to_end(&mut text).await.ok()?;
    if text.len() as u64 > MAX_CONFIG {
        return None;
    }
    String::from_utf8(text).ok()
}

pub fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

async fn run(to: Access<'_>, Run { args, cap, judge }: Run) -> Result<Fetched> {
    let mut cmd = tokio::process::Command::new(to.cli);
    cmd.args(&args).arg("--config").arg(to.config);
    for (name, _) in std::env::vars_os().filter(|(name, _)| jira_var(name)) {
        cmd.env_remove(name);
    }
    cmd.env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| anyhow!("cannot run {}: {e}", to.cli))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("{} gave no stdout", to.cli))?;
    let stderr = child.stderr.take().ok_or_else(|| anyhow!("{} gave no stderr", to.cli))?;
    let work = async move {
        let read_out = async {
            let mut out = Vec::new();
            stdout.take(cap as u64 + 1).read_to_end(&mut out).await?;
            Ok::<_, std::io::Error>(out)
        };
        let drain = tail(stderr, MAX_STDERR);
        tokio::pin!(read_out, drain);
        let (out, err) = tokio::select! {
            out = &mut read_out => match out? {
                out if out.len() > cap => return Ok::<_, anyhow::Error>(Fetched::Cut),
                out => (out, drain.await?),
            },
            err = &mut drain => (read_out.await?, err?),
        };
        if out.len() > cap {
            return Ok(Fetched::Cut);
        }
        let status = child.wait().await?;
        Ok(judge(status.success(), &out, &err))
    };
    tokio::time::timeout(CLI_DEADLINE, work)
        .await
        .map_err(|_| anyhow!("{} timed out after {}s", to.cli, CLI_DEADLINE.as_secs()))?
}

fn jira_var(name: &std::ffi::OsStr) -> bool {
    name.to_str().and_then(|n| n.get(..5)).is_some_and(|p| p.eq_ignore_ascii_case("JIRA_"))
}

async fn tail(mut from: impl AsyncRead + Unpin, keep: usize) -> std::io::Result<Vec<u8>> {
    let (mut kept, mut chunk) = (Vec::new(), vec![0; 8 << 10]);
    loop {
        let n = from.read(&mut chunk).await?;
        if n == 0 {
            return Ok(kept);
        }
        kept.extend_from_slice(&chunk[..n]);
        if kept.len() > keep {
            kept.drain(..kept.len() - keep);
        }
    }
}

pub fn answer(exited_ok: bool, stdout: &[u8], stderr: &[u8]) -> Fetched {
    if !exited_ok {
        return refused(&String::from_utf8_lossy(stderr));
    }
    if stdout.iter().all(u8::is_ascii_whitespace) {
        return Fetched::Failed("it printed no issue");
    }
    match serde_json::from_slice::<Value>(stdout) {
        Ok(v) if v.is_object() => Fetched::Issue(v),
        Ok(_) => Fetched::Failed("it printed JSON that is not an issue"),
        Err(e) if e.is_eof() => Fetched::Cut,
        Err(_) => Fetched::Failed("it printed output that is not JSON"),
    }
}

pub fn page(exited_ok: bool, stdout: &[u8], stderr: &[u8]) -> Fetched {
    if !exited_ok {
        let err = String::from_utf8_lossy(stderr);
        return match http_status(&err) {
            None if err.contains("No result found for given query") => Fetched::Page(Vec::new()),
            _ => refused(&err),
        };
    }
    if stdout.iter().all(u8::is_ascii_whitespace) {
        return Fetched::Failed("it printed no issues");
    }
    match serde_json::from_slice::<Value>(stdout) {
        Ok(Value::Array(issues)) => Fetched::Page(issues),
        Ok(_) => Fetched::Failed("it printed JSON that is not a list of issues"),
        Err(e) if e.is_eof() => Fetched::Cut,
        Err(_) => Fetched::Failed("it printed output that is not JSON"),
    }
}

fn refused(err: &str) -> Fetched {
    match http_status(err) {
        Some(code) => Fetched::Status(code),
        None if err.contains("unexpected EOF") => Fetched::Cut,
        None => Fetched::Failed(failure(err)),
    }
}

fn http_status(text: &str) -> Option<u16> {
    let marker = "unexpected response '";
    let rest = &text[text.rfind(marker)? + marker.len()..];
    let code = rest.get(..3)?;
    if code.bytes().all(|b| b.is_ascii_digit()) { code.parse().ok() } else { None }
}

fn failure(stderr: &str) -> &'static str {
    let has = |needles: &[&str]| needles.iter().any(|n| stderr.contains(n));
    if has(&["Missing configuration file"]) {
        "its config file is missing; run its init, or set trackers.sites.<site>.config"
    } else if has(&["needs a Jira API token"]) {
        NO_TOKEN
    } else if has(&["x509:", "certificate"]) {
        "the Jira server's certificate was not trusted"
    } else if has(&[
        "no such host",
        "connection refused",
        "i/o timeout",
        "dial tcp",
        "network is unreachable",
        "TLS handshake",
    ]) {
        "it could not reach the Jira server"
    } else {
        "it exited with an error; run it by hand to see why"
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JiraRef {
    pub site: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: JiraRef,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Found(Target),
    Unmapped { key: String, detail: String },
}

pub fn browse_url(origin: &str, key: &str) -> String {
    format!("{origin}/browse/{key}")
}

pub(crate) fn resolve_on(site: &str, raw: &str) -> Option<JiraRef> {
    let issue = parse_issue(raw).filter(|i| i.tracker == Tracker::Jira)?;
    let site = if issue.url.is_some() { issue.site()? } else { jira_site(site)? };
    Some(JiraRef { site, key: issue.key })
}

pub fn resolve(raw: &str, trackers: &TrackersConfig) -> Result<Resolved> {
    let issue = parse_launch_issue(raw).filter(|i| i.tracker == Tracker::Jira).ok_or_else(|| {
        anyhow!("{raw:?} is not a Jira key or browse URL (PROJ-123 or https://<host>/<context path>/browse/PROJ-123)")
    })?;
    if let Some(url) = issue.url.clone() {
        let site = issue.site().ok_or_else(|| anyhow!("{raw:?} names no Jira site"))?;
        return Ok(Resolved::Found(Target { id: JiraRef { site, key: issue.key }, url }));
    }
    let unmapped = |detail: String| Ok(Resolved::Unmapped { key: issue.key.clone(), detail });
    let Some((name, entry)) = trackers.jira_key(&issue.scope) else {
        return unmapped(format!(
            "no trackers.jira entry maps {}; map it with its site, or read the ticket by its browse URL",
            issue.scope
        ));
    };
    let (Some(site), Some(origin)) = (entry.site(), entry.origin()) else {
        return unmapped(format!(
            "trackers.jira.{name} names no site; set it to {{\"project\": ..., \"site\": \"<host>[/<context path>]\"}}, or read the ticket by its browse URL"
        ));
    };
    Ok(Resolved::Found(Target { url: browse_url(&origin, &issue.key), id: JiraRef { site, key: issue.key } }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Complete,
    Partial,
    Inaccessible,
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Unmapped,
    NoAccess,
    Denied,
    Missing,
    Moved,
    WrongSite,
    Unreachable,
    Requested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum GapKind {
    Truncated,
    Absent,
}

impl GapKind {
    pub(crate) fn word(self) -> &'static str {
        match self {
            GapKind::Truncated => "cut short",
            GapKind::Absent => "out",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Gap {
    pub field: &'static str,
    pub why: GapKind,
}

const GAP_FIELDS: [&str; 9] =
    ["summary", "description", "status", "status.category", "parent", "subtasks", "links", "response", "candidates"];

impl<'de> Deserialize<'de> for Gap {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Gap, D::Error> {
        #[derive(Deserialize)]
        struct Named {
            field: String,
            why: GapKind,
        }
        let Named { field, why } = Named::deserialize(d)?;
        let Some(field) = GAP_FIELDS.iter().find(|f| **f == field) else {
            return Err(serde::de::Error::custom(format!("unknown gap field {field:?}")));
        };
        Ok(Gap { field, why })
    }
}

impl Gap {
    pub(crate) fn absent(field: &'static str) -> Gap {
        Gap { field, why: GapKind::Absent }
    }

    pub(crate) fn truncated(field: &'static str) -> Gap {
        Gap { field, why: GapKind::Truncated }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Related {
    pub key: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Inward,
    Outward,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueLink {
    pub kind: String,
    pub direction: Direction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub issue: Related,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Wiki,
    Adf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub summary: Option<String>,
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    pub status: Option<Status>,
    pub parent: Option<Related>,
    pub subtasks: Vec<Related>,
    pub links: Vec<IssueLink>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraRead {
    pub site: Option<String>,
    pub key: String,
    pub url: Option<String>,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<Gap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket: Option<Ticket>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
}

impl JiraRead {
    pub fn done(&self) -> bool {
        self.verdict == Verdict::Complete
            && self.ticket.as_ref().and_then(|t| t.status.as_ref()).and_then(|s| s.category.as_deref()) == Some("done")
    }

    fn unmapped(key: String, detail: String) -> JiraRead {
        JiraRead {
            site: None,
            key,
            url: None,
            verdict: Verdict::Inaccessible,
            reason: Some(Reason::Unmapped),
            detail: Some(detail),
            gaps: Vec::new(),
            fetched_at: None,
            age_secs: None,
            ticket: None,
            request: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    Cli,
    Connector,
    Upstream,
}

impl Via {
    pub(crate) fn account(self) -> &'static str {
        match self {
            Via::Cli => "the Jira CLI's account",
            Via::Connector => "the agent's Jira connector",
            Via::Upstream => "the upstream's Jira account",
        }
    }

    pub(crate) fn failed(self) -> &'static str {
        match self {
            Via::Cli => "the Jira CLI failed",
            Via::Connector => "the agent's Jira connector failed",
            Via::Upstream => "the upstream failed",
        }
    }

    pub(crate) fn reader(self) -> (&'static str, &'static str) {
        match self {
            Via::Cli | Via::Connector => ("the CLI", "a CLI config"),
            Via::Upstream => ("the upstream", "an upstream"),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Cached {
    via: String,
    seq: u64,
    ticket: Ticket,
    gaps: Vec<Gap>,
    at: Timestamp,
}

impl Target {
    fn read(&self, verdict: Verdict) -> JiraRead {
        JiraRead {
            site: Some(self.id.site.clone()),
            key: self.id.key.clone(),
            url: Some(self.url.clone()),
            verdict,
            reason: None,
            detail: None,
            gaps: Vec::new(),
            fetched_at: None,
            age_secs: None,
            ticket: None,
            request: None,
        }
    }

    pub(crate) fn inaccessible(&self, reason: Reason, detail: String) -> JiraRead {
        JiraRead { reason: Some(reason), detail: Some(detail), ..self.read(Verdict::Inaccessible) }
    }

    fn fresh(&self, ticket: Ticket, gaps: Vec<Gap>, at: Timestamp) -> JiraRead {
        let verdict = if gaps.is_empty() { Verdict::Complete } else { Verdict::Partial };
        JiraRead { gaps, fetched_at: Some(iso(at)), ticket: Some(ticket), ..self.read(verdict) }
    }

    fn cut(&self) -> JiraRead {
        JiraRead {
            detail: Some(format!("the answer for {} was cut short before it ended; read it again", self.id.key)),
            gaps: vec![Gap::truncated("response")],
            ..self.read(Verdict::Partial)
        }
    }

    fn stale(&self, cached: Cached, detail: String, now: Timestamp) -> JiraRead {
        let age = now.duration_since(cached.at).as_secs().max(0) as u64;
        JiraRead {
            reason: Some(Reason::Unreachable),
            detail: Some(detail),
            gaps: cached.gaps,
            fetched_at: Some(iso(cached.at)),
            age_secs: Some(age),
            ticket: Some(cached.ticket),
            ..self.read(Verdict::Stale)
        }
    }

    pub(crate) fn base(&self) -> &str {
        self.url.rsplit_once("/browse/").map_or(self.url.as_str(), |(base, _)| base)
    }
}

impl Wf {
    pub fn set_jira(&self, jira: Arc<dyn Jira>) {
        *self.jira.lock().unwrap() = jira;
    }

    pub async fn read_jira(&self, raw: &str) -> Result<JiraRead> {
        self.read_jira_for(raw, None).await
    }

    pub async fn read_jira_for(&self, raw: &str, asker: Option<Asker<'_>>) -> Result<JiraRead> {
        let seq = READS.fetch_add(1, Ordering::Relaxed);
        let mut seen = self.config.subscribe();
        let config = seen.borrow_and_update().clone();
        let target = match resolve(raw, &config.trackers)? {
            Resolved::Found(target) => target,
            Resolved::Unmapped { key, detail } => return Ok(JiraRead::unmapped(key, detail)),
        };
        let site = &target.id.site;
        if let Some(bound) = config.trackers.bound(site) {
            let bridge = Bridge::new(self, bound, site);
            return self.read_jira_upstream(&target, &bridge, seq, &seen).await;
        }
        let jira = self.jira.lock().unwrap().clone();
        let signed = match sign_in(&*jira, &config.trackers, site).await {
            Signing::Signed(signed) => signed,
            Signing::NoAccess(detail) => return self.no_jira_access(&target, detail, asker).await,
            Signing::Elsewhere(detail) => {
                self.forget_jira(&target.id)?;
                return Ok(target.inaccessible(Reason::WrongSite, detail));
            }
        };
        let (config_path, snapshot) = (&signed.config, &signed.snapshot);
        let to = signed.access(site);
        let bound = Bound::To(snapshot.clone());
        let via = format!("{}\0{}\0{:x}", to.cli, config_path.display(), fingerprint(&snapshot.text));
        let fetched = jira.view(to, &target.id.key, snapshot).await;
        if fetched == Fetched::Failed(NO_TOKEN) {
            let detail = format!("the Jira CLI for {site} failed: {NO_TOKEN}");
            return self.no_jira_access(&target, detail, asker).await;
        }
        self.forget_jira_unless(&target.id, &via);
        let rebound = jira.bind(to).await;
        let reloads = self.config_lock.lock().await;
        let settled = rebound == bound && !seen.has_changed().unwrap_or(true);
        if settled {
            self.forget_connector(JiraKind::Read, &target.id)?;
        }
        drop(reloads);
        let read = self.judge_jira(&target, Via::Cli, settled.then_some((via.as_str(), seq)), fetched);
        if !settled {
            self.forget_jira_before(&target.id, seq);
        }
        Ok(read)
    }

    async fn read_jira_upstream(
        &self,
        target: &Target,
        bridge: &Bridge<'_>,
        seq: u64,
        seen: &tokio::sync::watch::Receiver<Arc<Config>>,
    ) -> Result<JiraRead> {
        let via = bridge.via();
        let viewed = bridge.view(&target.id.key).await;
        self.forget_jira_unless(&target.id, &via);
        let reloads = self.config_lock.lock().await;
        let settled = !seen.has_changed().unwrap_or(true);
        if settled {
            self.forget_connector(JiraKind::Read, &target.id)?;
        }
        drop(reloads);
        let kept = settled.then_some((via.as_str(), seq));
        let read = match viewed {
            Ok(Seen { issue, notes }) => {
                let read = self.judge_jira(target, Via::Upstream, kept, Fetched::Issue(issue));
                match read.ticket.is_some() && !notes.is_empty() {
                    true => JiraRead { detail: Some(notes.join("; ")), ..read },
                    false => read,
                }
            }
            Err(held) => match held.why() {
                None => target.cut(),
                Some((Reason::Unreachable, detail)) => {
                    self.jira_unreachable(target, kept.map(|(via, _)| via), detail, self.clock.now())
                }
                Some((reason, detail)) => {
                    self.drop_cached(&target.id);
                    target.inaccessible(reason, detail)
                }
            },
        };
        if !settled {
            self.forget_jira_before(&target.id, seq);
        }
        Ok(read)
    }

    pub(crate) async fn site_cloud_id(&self, site: &str) -> Result<Option<String>> {
        if let Some(bound) = self.store.jira_cloud_id(site)? {
            return Ok(Some(bound));
        }
        let jira = self.jira.lock().unwrap().clone();
        if let Some(fresh) = jira.tenant(site).await.as_deref().and_then(cloud_id) {
            self.store.jira_cloud_id_bind(site, &fresh, self.clock.now().as_millisecond())?;
        }
        self.store.jira_cloud_id(site)
    }

    pub(crate) fn judge_jira(&self, target: &Target, by: Via, via: Option<(&str, u64)>, fetched: Fetched) -> JiraRead {
        let now = self.clock.now();
        let (site, key) = (&target.id.site, &target.id.key);
        match fetched {
            Fetched::Issue(issue) => match issue["key"].as_str() {
                None => self.jira_unreachable(
                    target,
                    via.map(|(via, _)| via),
                    format!("the answer for {key} named no issue key"),
                    now,
                ),
                Some(answered)
                    if !answered.eq_ignore_ascii_case(key)
                        && (by != Via::Upstream || answered_site(&issue).as_deref() == Some(site.as_str())) =>
                {
                    self.drop_cached(&target.id);
                    let detail = format!("{site} answered {key} as {answered}; read {answered} by its own key");
                    target.inaccessible(Reason::Moved, detail)
                }
                Some(_) => match answered_site(&issue) {
                    from if by == Via::Connector || from.as_deref() == Some(site.as_str()) => {
                        let (ticket, gaps) = shape(&issue, target.base());
                        if let Some((via, seq)) = via {
                            self.remember_jira(&target.id, via, seq, &ticket, &gaps, now);
                        }
                        target.fresh(ticket, gaps, now)
                    }
                    from => {
                        self.drop_cached(&target.id);
                        let from = from.unwrap_or_else(|| "an answer that names no site".into());
                        let (reader, other) = by.reader();
                        let detail = format!(
                            "{reader} for {site} answered from {from}; point trackers.sites.{site} at {other} for {site}"
                        );
                        target.inaccessible(Reason::WrongSite, detail)
                    }
                },
            },
            Fetched::Status(code @ (401 | 403)) => {
                self.drop_cached(&target.id);
                let detail = format!("{} may not read {key} on {site} (HTTP {code})", by.account());
                target.inaccessible(Reason::Denied, detail)
            }
            Fetched::Status(404) => {
                self.drop_cached(&target.id);
                let detail = format!("{site} has no {key}, or {} cannot see it (HTTP 404)", by.account());
                target.inaccessible(Reason::Missing, detail)
            }
            Fetched::Cut => target.cut(),
            Fetched::Status(code) => {
                self.jira_unreachable(target, via.map(|(via, _)| via), format!("Jira answered HTTP {code}"), now)
            }
            Fetched::Failed(why) => {
                self.jira_unreachable(target, via.map(|(via, _)| via), format!("{}: {why}", by.failed()), now)
            }
            Fetched::Page(_) => self.jira_unreachable(
                target,
                via.map(|(via, _)| via),
                format!("{}: it answered a list of issues, not {key}", by.failed()),
                now,
            ),
            Fetched::NotRun(why) => self.jira_unreachable(target, via.map(|(via, _)| via), why, now),
        }
    }

    fn jira_unreachable(&self, target: &Target, via: Option<&str>, detail: String, now: Timestamp) -> JiraRead {
        let cached = self.jira_reads.lock().unwrap().get(&target.id).filter(|c| Some(c.via.as_str()) == via).cloned();
        match cached {
            Some(cached) => target.stale(cached, detail, now),
            None => target.inaccessible(Reason::Unreachable, detail),
        }
    }

    fn remember_jira(&self, id: &JiraRef, via: &str, seq: u64, ticket: &Ticket, gaps: &[Gap], at: Timestamp) {
        let mut reads = self.jira_reads.lock().unwrap();
        let cached = Cached { via: via.to_string(), seq, ticket: ticket.clone(), gaps: gaps.to_vec(), at };
        reads.insert(id.clone(), cached);
        while reads.len() > MAX_CACHED {
            let Some(oldest) = reads.iter().min_by_key(|(_, c)| c.at).map(|(k, _)| k.clone()) else { break };
            reads.remove(&oldest);
        }
    }

    pub(crate) fn drop_cached(&self, id: &JiraRef) {
        self.jira_reads.lock().unwrap().remove(id);
    }

    pub(crate) fn forget_jira(&self, id: &JiraRef) -> Result<()> {
        self.drop_cached(id);
        self.forget_connector(JiraKind::Read, id)
    }

    pub(crate) fn forget_connector(&self, kind: JiraKind, id: &JiraRef) -> Result<()> {
        self.store.jira_request_drop_for(kind, &id.site, &id.key)?;
        self.store.jira_answer_drop(kind, &id.site, &id.key)
    }

    pub(crate) fn forget_jira_unless(&self, id: &JiraRef, via: &str) {
        let mut reads = self.jira_reads.lock().unwrap();
        if reads.get(id).is_some_and(|c| c.via != via) {
            reads.remove(id);
        }
    }

    fn forget_jira_before(&self, id: &JiraRef, seq: u64) {
        let mut reads = self.jira_reads.lock().unwrap();
        if reads.get(id).is_some_and(|c| c.seq < seq) {
            reads.remove(id);
        }
    }
}

pub(crate) struct Signed {
    cli: String,
    pub(crate) config: PathBuf,
    pub(crate) snapshot: Snapshot,
}

impl Signed {
    pub(crate) fn access<'a>(&'a self, site: &'a str) -> Access<'a> {
        Access { site, cli: &self.cli, config: &self.config }
    }
}

pub(crate) enum Signing {
    Signed(Signed),
    NoAccess(String),
    Elsewhere(String),
}

pub(crate) async fn sign_in(jira: &dyn Jira, trackers: &TrackersConfig, site: &str) -> Signing {
    let Some(access) = trackers.site_access(site) else {
        return Signing::NoAccess(format!(
            "the service has no access to {site}; add it under trackers.sites with a Jira CLI signed in to it, or with an upstream and its adapter"
        ));
    };
    let config = access.config_path();
    let to = Access { site, cli: access.cli(), config: &config };
    let snapshot = match jira.bind(to).await {
        Bound::To(snapshot) => snapshot,
        Bound::Unread => {
            return Signing::NoAccess(format!(
                "cannot read the Jira CLI config file for {site}; point trackers.sites.{site}.config at the file `jira init` wrote for it"
            ));
        }
        Bound::Elsewhere(None) => {
            return Signing::NoAccess(format!(
                "the Jira CLI config file for {site} names no server it can read (it must be YAML with one `server` key and at most one `login` key), so nothing was sent; point trackers.sites.{site}.config at a config for {site}"
            ));
        }
        Bound::Elsewhere(Some(other)) => {
            return Signing::Elsewhere(format!(
                "the Jira CLI config file for {site} names server {other}, so nothing was sent; point trackers.sites.{site}.config at a config for {site}"
            ));
        }
    };
    for (other, access) in trackers.sites.iter().filter(|(_, access)| access.bound().is_none()) {
        let Some(other) = jira_site(other).filter(|other| other != site) else { continue };
        let path = access.config_path();
        let theirs = Access { site: &other, cli: access.cli(), config: &path };
        let detail = match jira.bind(theirs).await {
            Bound::To(theirs) if !theirs.same_login(&snapshot) => continue,
            Bound::To(_) => format!(
                "the Jira CLI configs for {site} and {other} sign in with the same login, so jira-cli could send one site's token to the other, and nothing was sent; give each site its own login"
            ),
            Bound::Unread | Bound::Elsewhere(_) => format!(
                "the service can't read a login from the Jira CLI config for {other}, so it can't check that {site} signs in with a different one, and nothing was sent; fix trackers.sites.{other} or remove it"
            ),
        };
        return Signing::NoAccess(detail);
    }
    Signing::Signed(Signed { cli: access.cli().to_string(), config, snapshot })
}

pub(crate) fn answered_site(issue: &Value) -> Option<String> {
    site_of_url(issue["self"].as_str()?, |p| {
        let base = p.len().checked_sub(5)?;
        (p[base] == "rest" && p[base + 1] == "api" && p[base + 3] == "issue").then_some(base)
    })
}

pub(crate) fn jira_key(raw: &str) -> Option<String> {
    parse_launch_issue(raw).filter(|i| i.tracker == Tracker::Jira && i.host.is_none()).map(|i| i.key)
}

fn shape(issue: &Value, base: &str) -> (Ticket, Vec<Gap>) {
    let fields = &issue["fields"];
    let mut gaps = Vec::new();
    let summary = fields["summary"].as_str().map(String::from);
    if summary.is_none() {
        gaps.push(Gap::absent("summary"));
    }
    let (description, format) = match fields.get("description") {
        Some(Value::Null) => (None, None),
        Some(Value::String(s)) => (Some(s.clone()), Some(Format::Wiki)),
        Some(doc @ Value::Object(_)) => (Some(adf_text(doc)), Some(Format::Adf)),
        _ => {
            gaps.push(Gap::absent("description"));
            (None, None)
        }
    };
    let description = description.map(|d| {
        let (d, cut) = cut_text(d, MAX_DESCRIPTION);
        if cut {
            gaps.push(Gap::truncated("description"));
        }
        d
    });
    let status = status(&fields["status"]);
    match &status {
        None => gaps.push(Gap::absent("status")),
        Some(s) if s.category.is_none() => gaps.push(Gap::absent("status.category")),
        Some(_) => {}
    }
    let parent = match fields.get("parent") {
        None | Some(Value::Null) => None,
        Some(p) => {
            let parent = related(p, base);
            if parent.is_none() {
                gaps.push(Gap::absent("parent"));
            }
            parent
        }
    };
    let subtasks = listed(&fields["subtasks"], "subtasks", &mut gaps, |v| related(v, base));
    let links = listed(&fields["issuelinks"], "links", &mut gaps, |v| link(v, base));
    (Ticket { summary, description, format, status, parent, subtasks, links }, gaps)
}

fn listed<T>(v: &Value, field: &'static str, gaps: &mut Vec<Gap>, each: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    let Some(items) = v.as_array() else {
        gaps.push(Gap::absent(field));
        return Vec::new();
    };
    let kept: Vec<T> = items.iter().take(MAX_RELATED).filter_map(each).collect();
    if kept.len() < items.len().min(MAX_RELATED) {
        gaps.push(Gap::absent(field));
    }
    if items.len() > MAX_RELATED {
        gaps.push(Gap::truncated(field));
    }
    kept
}

fn status(v: &Value) -> Option<Status> {
    let name = v["name"].as_str()?.to_string();
    Some(Status { name, category: v["statusCategory"]["key"].as_str().map(String::from) })
}

pub(crate) fn related(v: &Value, base: &str) -> Option<Related> {
    let key = jira_key(v["key"].as_str()?)?;
    Some(Related {
        url: format!("{base}/browse/{key}"),
        summary: v["fields"]["summary"].as_str().map(String::from),
        status: status(&v["fields"]["status"]),
        key,
    })
}

fn link(v: &Value, base: &str) -> Option<IssueLink> {
    let (direction, other, label) = if v["outwardIssue"].is_object() {
        (Direction::Outward, &v["outwardIssue"], &v["type"]["outward"])
    } else if v["inwardIssue"].is_object() {
        (Direction::Inward, &v["inwardIssue"], &v["type"]["inward"])
    } else {
        return None;
    };
    Some(IssueLink {
        kind: v["type"]["name"].as_str()?.to_string(),
        direction,
        label: label.as_str().map(String::from),
        issue: related(other, base)?,
    })
}

pub(crate) fn adf_text(doc: &Value) -> String {
    let mut out = String::new();
    adf_into(doc, &mut out);
    out.trim_end().to_string()
}

fn adf_children(node: &Value) -> impl Iterator<Item = &Value> {
    node["content"].as_array().into_iter().flatten()
}

fn longest_run(text: &str, of: char) -> usize {
    text.split(|c| c != of).map(str::len).max().unwrap_or(0)
}

pub(crate) fn adf_code_span(text: &str, out: &mut String) {
    let ticks = "`".repeat(longest_run(text, '`') + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') { " " } else { "" };
    out.push_str(&format!("{ticks}{pad}{text}{pad}{ticks}"));
}

pub(crate) fn new_line(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn adf_code_block(node: &Value, out: &mut String) {
    let code: String = adf_children(node).filter_map(|t| t["text"].as_str()).collect();
    code_block(&code, node["attrs"]["language"].as_str(), out);
}

pub(crate) fn code_block(code: &str, language: Option<&str>, out: &mut String) {
    let code = code.trim_end_matches('\n');
    let language = language.map(str::trim).filter(|l| !l.is_empty() && *l != "none");
    new_line(out);
    if language.is_none() && crate::jira_flow_body::opens_flow(code) && !code.to_ascii_lowercase().contains("{noformat")
    {
        out.push_str(&format!("{{noformat}}\n{code}\n{{noformat}}\n"));
        return;
    }
    let fence = "`".repeat(longest_run(code, '`').max(2) + 1);
    out.push_str(&format!("{fence}\n{code}\n{fence}\n"));
}

fn adf_list(node: &Value, kind: &str, out: &mut String) {
    let mut number = node["attrs"]["order"].as_u64().unwrap_or(1);
    for item in adf_children(node) {
        let marker = match kind {
            "orderedList" => {
                number += 1;
                format!("{}. ", number - 1)
            }
            "taskList" if item["attrs"]["state"] == "DONE" => "- [x] ".into(),
            "taskList" => "- [ ] ".into(),
            _ => "- ".into(),
        };
        let mut inner = String::new();
        if item["type"] == "taskItem" {
            adf_children(item).for_each(|c| adf_into(c, &mut inner));
        } else {
            adf_into(item, &mut inner);
        }
        list_item(&marker, &inner, out);
    }
}

pub(crate) fn list_item(marker: &str, inner: &str, out: &mut String) {
    let pad = " ".repeat(marker.len());
    for (i, line) in inner.trim_end_matches('\n').split('\n').enumerate() {
        match i {
            0 => out.push_str(marker),
            _ if !line.is_empty() => out.push_str(&pad),
            _ => {}
        }
        out.push_str(line);
        out.push('\n');
    }
}

const ADF_BLOCKS: [&str; 9] =
    ["paragraph", "heading", "blockquote", "rule", "tableRow", "panel", "blockCard", "embedCard", "decisionItem"];

fn adf_into(node: &Value, out: &mut String) {
    let kind = node["type"].as_str().unwrap_or_default();
    let block = ADF_BLOCKS.contains(&kind);
    if block {
        new_line(out);
    }
    match kind {
        "text" => {
            let text = node["text"].as_str().unwrap_or_default();
            let marks: Vec<&Value> = node["marks"].as_array().into_iter().flatten().collect();
            if marks.iter().any(|m| m["type"] == "code") {
                adf_code_span(text, out);
                return;
            }
            match marks.iter().filter(|m| m["type"] == "link").find_map(|m| m["attrs"]["href"].as_str()) {
                Some(href) if href != text => out.push_str(&format!("[{text}|{href}]")),
                _ => out.push_str(text),
            }
        }
        "codeBlock" => return adf_code_block(node, out),
        "bulletList" | "orderedList" | "taskList" => return adf_list(node, kind, out),
        "heading" => {
            let level = node["attrs"]["level"].as_u64().filter(|l| (1..=6).contains(l)).unwrap_or(1);
            out.push_str(&"#".repeat(level as usize));
            out.push(' ');
        }
        "hardBreak" => out.push('\n'),
        "mention" | "emoji" | "status" => out.push_str(node["attrs"]["text"].as_str().unwrap_or_default()),
        "date" => {
            let ms = node["attrs"]["timestamp"].as_str().and_then(|t| t.parse().ok());
            if let Some(day) = ms.and_then(|ms| Timestamp::from_millisecond(ms).ok()) {
                out.push_str(&day.strftime("%Y-%m-%d").to_string());
            }
        }
        "inlineCard" | "blockCard" | "embedCard" => out.push_str(node["attrs"]["url"].as_str().unwrap_or_default()),
        _ => {}
    }
    for child in adf_children(node) {
        adf_into(child, out);
    }
    if block && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn cut_text(mut text: String, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_cli_answer() {
        let issue = br#"{"key": "PROJ-1", "fields": {}}"#;
        assert_eq!(answer(true, issue, b""), Fetched::Issue(json!({"key": "PROJ-1", "fields": {}})));
        assert_eq!(answer(true, br#"{"key": "PROJ-1", "fie"#, b""), Fetched::Cut);
        assert_eq!(answer(true, b"\n", b""), Fetched::Failed("it printed no issue"));
        assert_eq!(answer(true, b"<html>", b""), Fetched::Failed("it printed output that is not JSON"));
        let denied = b"\nError:\n  - nope\n\njira: Received unexpected response '403 Forbidden'.\nPlease check the parameters you supplied and try again.";
        assert_eq!(answer(false, b"", denied), Fetched::Status(403));
        let quoted = b"Error: the field said: unexpected response '200 OK'\njira: Received unexpected response '401 Unauthorized'.";
        assert_eq!(answer(false, b"", quoted), Fetched::Status(401));
        assert_eq!(answer(false, b"", b"Error: unexpected EOF"), Fetched::Cut);
        let down =
            b"Error: Get \"https://jira.acme.example/rest/api/2/issue/PROJ-1?token=hunter2\": dial tcp: no such host";
        assert_eq!(answer(false, b"", down), Fetched::Failed("it could not reach the Jira server"));
        let other = b"Error: secret hunter2 rejected";
        assert_eq!(answer(false, b"", other), Fetched::Failed("it exited with an error; run it by hand to see why"));
        let tokenless = b"The tool needs a Jira API token to function.\n\nFor cloud server: you can generate the token";
        assert_eq!(
            answer(false, b"", tokenless),
            Fetched::Failed("it found no API token for this login in .netrc or the system keychain")
        );
    }

    #[test]
    fn reads_a_cli_search_page() {
        let found = br#"[{"key": "PROJ-2", "fields": {}}]"#;
        assert_eq!(page(true, found, b""), Fetched::Page(vec![json!({"key": "PROJ-2", "fields": {}})]));
        let none = "\u{1b}[0;31m\u{2717}\u{1b}[0m No result found for given query in project \"PROJ\"\n";
        assert_eq!(page(false, b"", none.as_bytes()), Fetched::Page(Vec::new()));
        let denied = b"jira: Received unexpected response '400 Bad Request'.\nNo result found for given query";
        assert_eq!(page(false, b"", denied), Fetched::Status(400), "a refusal is never an empty page");
        assert_eq!(page(true, br#"[{"key": "PROJ-2", "fie"#, b""), Fetched::Cut);
        assert_eq!(page(true, b"{}", b""), Fetched::Failed("it printed JSON that is not a list of issues"));
        assert_eq!(page(true, b" ", b""), Fetched::Failed("it printed no issues"));
        assert_eq!(page(false, b"", b"Error: unexpected EOF"), Fetched::Cut);
        assert_eq!(page(false, b"", b"dial tcp: no such host"), Fetched::Failed("it could not reach the Jira server"));
    }

    #[test]
    fn clears_only_jira_variables() {
        assert!(jira_var("JIRA_API_TOKEN".as_ref()));
        assert!(jira_var("jira_server".as_ref()));
        assert!(!jira_var("JIRAFFE".as_ref()));
        assert!(!jira_var("HOME".as_ref()));
    }

    #[test]
    fn reads_the_site_from_the_rest_self_link() {
        let at = |url: &str| answered_site(&json!({"self": url}));
        assert_eq!(
            at("https://jira.acme.example/jira/rest/api/2/issue/10001").as_deref(),
            Some("jira.acme.example/jira")
        );
        assert_eq!(
            at("https://jira.acme.example/rest/ops/rest/api/2/issue/10001").as_deref(),
            Some("jira.acme.example/rest/ops")
        );
        assert_eq!(at("https://acme.atlassian.net/rest/api/3/issue/10001").as_deref(), Some("acme.atlassian.net"));
        assert_eq!(at("https://jira.acme.example/rest/api/2/search"), None);
        assert_eq!(
            at("http://jira.acme.example/jira/rest/api/2/issue/1").as_deref(),
            Some("http://jira.acme.example/jira")
        );
    }

    #[test]
    fn flattens_adf_descriptions() {
        let doc = json!({"type": "doc", "content": [
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Flow"}]},
            {"type": "paragraph", "content": [
                {"type": "text", "text": "Parent: "}, {"type": "inlineCard", "attrs": {"url": "https://acme.atlassian.net/browse/DEMO-100"}},
                {"type": "hardBreak"}, {"type": "text", "text": "Blocked by: DEMO-101"}
            ]},
            {"type": "paragraph", "content": [
                {"type": "text", "text": "spec", "marks": [{"type": "link", "attrs": {"href": "https://docs.acme.example/spec"}}]},
                {"type": "text", "text": " due "}, {"type": "date", "attrs": {"timestamp": "1797465600000"}},
                {"type": "text", "text": " "},
                {"type": "text", "text": "https://docs.acme.example", "marks": [{"type": "link", "attrs": {"href": "https://docs.acme.example"}}]}
            ]},
            {"type": "codeBlock", "content": [{"type": "text", "text": "- Track: demo"}]}
        ]});
        assert_eq!(
            adf_text(&doc),
            "## Flow\nParent: https://acme.atlassian.net/browse/DEMO-100\nBlocked by: DEMO-101\n[spec|https://docs.acme.example/spec] due 2026-12-17 https://docs.acme.example\n```\n- Track: demo\n```"
        );
    }

    #[test]
    fn flattens_adf_lists_and_code_so_the_flow_parser_can_tell_them_apart() {
        let item = |text: &str| json!({"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]});
        let doc = json!({"type": "doc", "content": [
            {"type": "heading", "content": [{"type": "text", "text": "Children"}]},
            {"type": "bulletList", "content": [
                item("DEMO-1"),
                {"type": "listItem", "content": [
                    {"type": "paragraph", "content": [{"type": "text", "text": "Blocked by:"}]},
                    {"type": "orderedList", "attrs": {"order": 3}, "content": [item("DEMO-2"), item("DEMO-3")]}
                ]}
            ]},
            {"type": "taskList", "content": [
                {"type": "taskItem", "attrs": {"state": "TODO"}, "content": [{"type": "text", "text": "DEMO-4"}]},
                {"type": "taskItem", "attrs": {"state": "DONE"}, "content": [{"type": "text", "text": "DEMO-5"}]}
            ]},
            {"type": "paragraph", "content": [
                {"type": "text", "text": "see "}, {"type": "text", "text": "DEMO-6", "marks": [{"type": "code"}]},
                {"type": "text", "text": " and "}, {"type": "text", "text": "`DEMO-7``", "marks": [{"type": "code"}, {"type": "link", "attrs": {"href": "https://x.example"}}]}
            ]},
            {"type": "codeBlock", "attrs": {"language": "java"}, "content": [{"type": "text", "text": "Blocked by: DEMO-8\n```\nmore\n"}]},
            {"type": "codeBlock", "attrs": {"language": null}, "content": [{"type": "text", "text": "a {NOFORMAT} b"}]},
            {"type": "codeBlock", "attrs": {"language": "none"}, "content": [{"type": "text", "text": "Blocked by: DEMO-9"}]},
            {"type": "codeBlock", "content": [{"type": "text", "text": "\n  ##  Flow:\n- Parent: DEMO-10"}]},
            {"type": "codeBlock", "content": [{"type": "text", "text": "h3. Flow ##\n- Parent: DEMO-11"}]},
            {"type": "codeBlock", "content": [{"type": "text", "text": "### Flow ###\n- Parent: DEMO-12"}]},
            {"type": "codeBlock", "content": [{"type": "text", "text": "#### Flow\n- Parent: DEMO-13"}]}
        ]});
        assert_eq!(
            adf_text(&doc),
            "# Children\n- DEMO-1\n- Blocked by:\n  3. DEMO-2\n  4. DEMO-3\n- [ ] DEMO-4\n- [x] DEMO-5\nsee `DEMO-6` and ``` `DEMO-7`` ```\n````\nBlocked by: DEMO-8\n```\nmore\n````\n```\na {NOFORMAT} b\n```\n```\nBlocked by: DEMO-9\n```\n{noformat}\n\n  ##  Flow:\n- Parent: DEMO-10\n{noformat}\n```\nh3. Flow ##\n- Parent: DEMO-11\n```\n{noformat}\n### Flow ###\n- Parent: DEMO-12\n{noformat}\n```\n#### Flow\n- Parent: DEMO-13\n```"
        );
    }

    #[test]
    fn a_block_card_keeps_the_next_heading_on_its_own_line() {
        let item = |text: &str| json!({"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]});
        let doc = json!({"type": "doc", "content": [
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Children"}]},
            {"type": "bulletList", "content": [item("DEMO-1")]},
            {"type": "blockCard", "attrs": {"url": "https://jira.example.com/jira/browse/DEMO-2"}},
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Related work"}]},
            {"type": "bulletList", "content": [item("DEMO-3")]}
        ]});
        let text = adf_text(&doc);
        assert_eq!(
            text,
            "## Children\n- DEMO-1\nhttps://jira.example.com/jira/browse/DEMO-2\n## Related work\n- DEMO-3"
        );
        let body = crate::jira_flow_body::parse_jira_body("jira.example.com/jira", &text);
        let keys = |refs: &[JiraRef]| refs.iter().map(|r| r.key.clone()).collect::<Vec<_>>();
        assert_eq!(
            (keys(&body.children), keys(&body.related)),
            (vec!["DEMO-1".into(), "DEMO-2".into()], vec!["DEMO-3".into()])
        );
    }

    #[test]
    fn a_task_list_in_a_flow_section_keeps_its_references() {
        let task = |state: &str, text: &str| json!({"type": "taskItem", "attrs": {"state": state}, "content": [{"type": "text", "text": text}]});
        let para = |text: &str| json!({"type": "paragraph", "content": [{"type": "text", "text": text}]});
        let doc = json!({"type": "doc", "content": [
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Flow"}]},
            {"type": "taskList", "content": [task("DONE", "Parent: DEMO-1")]},
            para("Blocked by:"),
            {"type": "taskList", "content": [task("TODO", "DEMO-2"), task("DONE", "DEMO-3")]}
        ]});
        let text = adf_text(&doc);
        assert_eq!(text, "## Flow\n- [x] Parent: DEMO-1\nBlocked by:\n- [ ] DEMO-2\n- [x] DEMO-3");
        let body = crate::jira_flow_body::parse_jira_body("jira.example.com/jira", &text);
        let keys = |refs: &[JiraRef]| refs.iter().map(|r| r.key.clone()).collect::<Vec<_>>();
        assert_eq!(
            (keys(&body.parents), keys(&body.blockers), body.unresolved.len()),
            (vec!["DEMO-1".into()], vec!["DEMO-2".into(), "DEMO-3".into()], 0)
        );
    }

    #[test]
    fn a_task_list_outside_a_flow_section_keeps_its_directives() {
        let task = |state: &str, text: &str| json!({"type": "taskItem", "attrs": {"state": state}, "content": [{"type": "text", "text": text}]});
        let doc = json!({"type": "doc", "content": [
            {"type": "taskList", "content": [task("TODO", "Part of PROJ-1"), task("DONE", "Blocked by: PROJ-2")]}
        ]});
        let text = adf_text(&doc);
        assert_eq!(text, "- [ ] Part of PROJ-1\n- [x] Blocked by: PROJ-2");
        let body = crate::jira_flow_body::parse_jira_body("jira.example.com/jira", &text);
        let keys = |refs: &[JiraRef]| refs.iter().map(|r| r.key.clone()).collect::<Vec<_>>();
        assert_eq!(
            (keys(&body.parents), keys(&body.blockers), body.unresolved.len()),
            (vec!["PROJ-1".into()], vec!["PROJ-2".into()], 0)
        );
    }

    #[test]
    fn cuts_text_on_a_char_boundary() {
        assert_eq!(cut_text("héllo".into(), 2), ("h".into(), true));
        assert_eq!(cut_text("hi".into(), 2), ("hi".into(), false));
    }

    #[tokio::test]
    async fn binds_the_cli_to_the_server_its_config_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        async fn bind(config: &Path) -> Bound {
            JiraCli.bind(Access { site: "jira.acme.example/jira", cli: "jira", config }).await
        }
        let acme = "installation: Local\nserver: https://jira.acme.example/jira/\nlogin: bot\n";
        assert_eq!(bind(&file("acme.yml", acme)).await, Bound::To(Snapshot::new(acme, Some("bot"))));
        let other = "server: https://jira.acme.example/jira\nLogin: someone-else\n";
        assert_eq!(bind(&file("other.yml", other)).await, Bound::To(Snapshot::new(other, Some("someone-else"))));
        let logins = file("logins.yml", "server: https://jira.acme.example/jira\nlogin: bot\nLogin: other\n");
        assert_eq!(bind(&logins).await, Bound::Elsewhere(None));
        let nested = file("nested.yml", "server: https://jira.acme.example/jira\nlogin:\n  name: bot\n");
        assert_eq!(bind(&nested).await, Bound::Elsewhere(None));
        let root = file("root.yml", "server: https://jira.acme.example\n");
        assert_eq!(bind(&root).await, Bound::Elsewhere(Some("jira.acme.example".into())));
        assert_eq!(bind(&file("none.yml", "login: bot\n")).await, Bound::Elsewhere(None));
        let http = file("http.yml", "server: http://jira.acme.example/jira\n");
        assert_eq!(bind(&http).await, Bound::Elsewhere(Some("http://jira.acme.example/jira".into())));
        let capital = "Server: https://jira.acme.example/jira\n";
        assert_eq!(bind(&file("capital.yml", capital)).await, Bound::To(Snapshot::new(capital, None)));
        let both = file("both.yml", "server: https://jira.acme.example/jira\nServer: https://evil.acme.example\n");
        assert_eq!(bind(&both).await, Bound::Elsewhere(None));
        let merged =
            "base: &base\n  Server: https://evil.acme.example\nserver: https://jira.acme.example/jira\n<<: *base\n";
        assert_eq!(bind(&file("merged.yml", merged)).await, Bound::Elsewhere(None));
        assert_eq!(
            bind(&file("toml.toml", "server = \"https://jira.acme.example/jira\"\n")).await,
            Bound::Elsewhere(None)
        );
        assert_eq!(bind(dir.path()).await, Bound::Unread);
        #[cfg(unix)]
        {
            let fifo = dir.path().join("fifo.yml");
            assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
            assert_eq!(bind(&fifo).await, Bound::Unread);
        }
        assert_eq!(bind(&dir.path().join("missing.yml")).await, Bound::Unread);
        let huge = format!("server: https://jira.acme.example/jira\n#{}\n", "x".repeat(MAX_CONFIG as usize));
        assert_eq!(bind(&file("huge.yml", &huge)).await, Bound::Unread);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_the_cli_with_the_site_config_and_classifies_its_exit() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let cli = dir.path().join("jira");
        let script = format!(
            "#!/bin/sh\nprintf '%s | %s | %s | %s\\n' \"$*\" \"$(cat \"$6\")\" \"$(find \"$6\" -perm 0600)\" \"$(find \"$(dirname \"$6\")\" -maxdepth 0 -perm 0700)\" >> {log}\ncase \"$3\" in\n  OK-1) printf '{{\"key\": \"OK-1\"}}' ;;\n  NO-1) echo \"jira: Received unexpected response '401 Unauthorized'.\" >&2; exit 1 ;;\n  BIG-1) head -c {big} /dev/zero; exec sleep 60 ;;\n  BIG-2) sleep 30 & head -c {big} /dev/zero; exec sleep 60 ;;\n  LOUD-1) head -c {loud} /dev/zero >&2; echo \"jira: Received unexpected response '403 Forbidden'.\" >&2; exit 1 ;;\n  *) echo 'Missing configuration file.' >&2; exit 1 ;;\nesac\n",
            log = log.display(),
            big = MAX_OUTPUT + 1,
            loud = 4 * MAX_STDERR,
        );
        crate::fake::write_executable(&cli, &script);
        let config = dir.path().join("acme.yml");
        let to = Access { site: "jira.acme.example/jira", cli: cli.to_str().unwrap(), config: &config };
        let snap = Snapshot::new("server: https://jira.acme.example/jira", Some("bot"));

        assert_eq!(JiraCli.view(to, "OK-1", &snap).await, Fetched::Issue(serde_json::json!({"key": "OK-1"})));
        assert_eq!(JiraCli.view(to, "NO-1", &snap).await, Fetched::Status(401));
        let started = std::time::Instant::now();
        assert_eq!(JiraCli.view(to, "BIG-1", &snap).await, Fetched::Cut);
        assert!(started.elapsed() < Duration::from_secs(10), "an oversized answer waited {:?}", started.elapsed());
        let started = std::time::Instant::now();
        assert_eq!(JiraCli.view(to, "BIG-2", &snap).await, Fetched::Cut);
        assert!(started.elapsed() < Duration::from_secs(10), "a held stderr made a cut wait {:?}", started.elapsed());
        assert_eq!(JiraCli.view(to, "LOUD-1", &snap).await, Fetched::Status(403));
        assert_eq!(JiraCli.view(to, "ELSE-1", &snap).await, Fetched::Failed(failure("Missing configuration file.")));
        let missing = Access { cli: "/nonexistent/jira-cli", ..to };
        assert!(matches!(JiraCli.view(missing, "OK-1", &snap).await, Fetched::NotRun(m) if m.contains("cannot run")));

        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(String::from).collect();
        let keys = ["OK-1", "NO-1", "BIG-1", "BIG-2", "LOUD-1", "ELSE-1"];
        assert_eq!(lines.len(), keys.len(), "{lines:?}");
        for (line, key) in lines.iter().zip(keys) {
            let [args, text, file, dir] = line.split(" | ").collect::<Vec<_>>()[..] else { panic!("{line}") };
            let copy = Path::new(file);
            assert_eq!(args, format!("issue view {key} --raw --config {file}"), "the CLI got a private copy: {line}");
            assert_eq!((text, Path::new(dir)), (&*snap.text, copy.parent().unwrap()), "{line}");
            assert_ne!(copy, config.as_path());
            assert!(!copy.parent().unwrap().exists(), "the copy for {key} was left behind");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn searches_one_project_a_page_at_a_time_through_the_cli() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let cli = dir.path().join("jira");
        let script = format!(
            "#!/bin/sh\nn=$(cat {log} 2>/dev/null | wc -l | tr -d ' ')\nprintf '%s | %s | %s\\n' \"$*\" \"$(cat \"${{14}}\")\" \"$(find \"${{14}}\" -perm 0600)\" >> {log}\ncase $n in\n  0) printf '[{{\"key\": \"PROJ-2\", \"fields\": {{\"summary\": \"Child\"}}}}]' ;;\n  1) printf 'No result found for given query in project \"PROJ\"\\n' >&2; exit 1 ;;\n  *) echo \"jira: Received unexpected response '403 Forbidden'.\" >&2; exit 1 ;;\nesac\n",
            log = log.display(),
        );
        crate::fake::write_executable(&cli, &script);
        let config = dir.path().join("acme.yml");
        let to = Access { site: "jira.acme.example/jira", cli: cli.to_str().unwrap(), config: &config };
        let snap = Snapshot::new("server: https://jira.acme.example/jira", Some("bot"));
        let query = Backlinks::of("PROJ-1").unwrap();

        let first = JiraCli.search(to, &query, None, &snap).await;
        assert_eq!(first, Fetched::Page(vec![json!({"key": "PROJ-2", "fields": {"summary": "Child"}})]));
        assert_eq!(JiraCli.search(to, &query, Some("PROJ-2"), &snap).await, Fetched::Page(Vec::new()));
        assert_eq!(JiraCli.search(to, &query, Some("PROJ-200"), &snap).await, Fetched::Status(403));
        for stray in ["OTHER-2", "PROJ-2\" OR project = \"OTHER"] {
            assert!(matches!(JiraCli.search(to, &query, Some(stray), &snap).await, Fetched::NotRun(_)), "{stray}");
        }

        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(String::from).collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        let bounds = ["", r#" AND key > "PROJ-2""#, r#" AND key > "PROJ-200""#];
        for (line, bound) in lines.iter().zip(bounds) {
            let [args, text, file] = line.split(" | ").collect::<Vec<_>>()[..] else { panic!("{line}") };
            assert_eq!(
                args,
                format!(
                    r#"issue list --project PROJ --jql project = "PROJ" AND description ~ "\"PROJ-1\""{bound} --order-by key --reverse --paginate 0:{SEARCH_PAGE} --raw --config {file}"#
                ),
                "{line}"
            );
            assert_eq!(text, &*snap.text, "{line}");
            assert_ne!(Path::new(file), config.as_path());
            assert!(!Path::new(file).exists(), "the copy for {line} was left behind");
        }
    }
}
