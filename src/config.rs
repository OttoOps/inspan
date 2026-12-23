use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{gh_name, is_jira_project_key, is_tracker_host, jira_origin, jira_site};
use crate::capabilities::CapabilityConfig;
use crate::decide::DecisionsConfig;
use crate::field::{self, invalid, within};
use crate::pools::PoolConfig;
use crate::typesafe::TypesafeConfig;
use crate::upstream::UpstreamConfig;

pub const UP_KINDS: &[&str] = &["note", "event", "gate", "blocker", "report", "handoff", "closed"];
pub const CLOSING: &[&str] = &["handoff", "closed"];
const EXTRA_WAKE_KINDS: &[&str] = &["escalate", "reply"];

pub const MIN_TIMEOUT_MS: u64 = 100;
pub const MAX_LIMIT_HOLD_MINUTES: u64 = 7 * 24 * 60;
pub const LEGACY_BOARD_TICKET_KEYS: &[&str] = &["instanceId", "ticketModel", "ticketEffort", "pool"];
const BOARD_ASK_KEYS: &[&str] = &["askInstanceId", "askModel", "askEffort", "askPool"];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]

pub struct LinkParams {
    pub down: i64,
    pub miss: i64,
    pub stall: i64,
}

impl LinkParams {
    pub fn validate(&self) -> Result<()> {
        for (k, v) in [("down", self.down), ("miss", self.miss), ("stall", self.stall)] {
            if v < 1 {
                return Err(invalid(k, format!("{k} must be a positive integer, got {v}")));
            }
        }
        if self.stall <= self.down {
            return Err(invalid("stall", format!("stall ({}) must exceed down ({})", self.stall, self.down)));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChildPolicy {
    pub down: Option<i64>,
    pub miss: Option<i64>,
    pub stall: Option<i64>,
    pub wake: Option<Vec<String>>,
    pub body_cap: Option<usize>,
    pub relay: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkPolicy {
    pub wake: Vec<String>,
    pub body_cap: usize,
    pub relay: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleConfig {
    #[serde(default)]
    pub children: BTreeMap<String, ChildPolicy>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoardConfig {
    pub instance_id: String,
    #[serde(default)]
    pub pool: Option<String>,
    pub ticket_model: String,
    pub ticket_effort: Option<String>,
    #[serde(default)]
    pub ask_instance_id: Option<String>,
    #[serde(default)]
    pub ask_pool: Option<String>,
    pub ask_model: String,
    pub ask_effort: Option<String>,
    pub runtime_mode: Option<String>,
    pub ask_poll_secs: u64,
    pub ask_timeout_minutes: u64,
    pub feed: usize,
    pub settle_after_hours: u64,
    pub undo_secs: u64,
    pub reconcile_active_minutes: u64,
    pub reconcile_idle_minutes: u64,
    pub open_links: OpenLinks,
    #[serde(default)]
    pub layout: BoardLayout,
    #[serde(default)]
    pub remote: Option<BoardRemoteConfig>,
    #[serde(skip)]
    pub legacy_ticket_keys: Vec<String>,
    #[serde(skip)]
    pub ask_configured: bool,
}

impl BoardConfig {
    pub fn has_legacy_ticket_keys(&self) -> bool {
        !self.legacy_ticket_keys.is_empty()
    }

    pub fn has_legacy_ticket_key(&self, key: &str) -> bool {
        self.legacy_ticket_keys.iter().any(|k| k == key)
    }

    pub fn legacy_ticket_spec(&self) -> Option<serde_json::Map<String, Value>> {
        let mut spec = serde_json::Map::new();
        if let Some(pool) = &self.pool {
            spec.insert("pool".into(), json!(pool));
            return Some(spec);
        }
        if !self.has_legacy_ticket_keys() {
            return None;
        }
        if self.has_legacy_ticket_key("instanceId") {
            spec.insert("provider".into(), json!(self.instance_id));
        }
        spec.insert("model".into(), json!(self.ticket_model));
        if (self.has_legacy_ticket_key("ticketEffort") || self.ticket_model == crate::slots::DEFAULT_MODEL)
            && let Some(effort) = &self.ticket_effort
        {
            spec.insert("effort".into(), json!(effort));
        }
        Some(spec)
    }

    pub(crate) fn copy_ask_from(&mut self, other: &BoardConfig) {
        self.ask_instance_id.clone_from(&other.ask_instance_id);
        self.ask_pool.clone_from(&other.ask_pool);
        self.ask_model.clone_from(&other.ask_model);
        self.ask_effort.clone_from(&other.ask_effort);
        self.ask_configured = other.ask_configured;
    }

    pub fn active_remote(&self) -> Option<(RemoteMode, RemoteOrigin)> {
        self.remote.as_ref().and_then(BoardRemoteConfig::active)
    }

    pub fn active_remote_config(&self) -> Option<(&BoardRemoteConfig, RemoteOrigin)> {
        self.remote.as_ref().and_then(|r| r.active().map(|(_, origin)| (r, origin)))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteMode {
    #[default]
    Off,
    Pairing,
    Tailscale,
}

impl RemoteMode {
    pub fn as_str(self) -> &'static str {
        match self {
            RemoteMode::Off => "off",
            RemoteMode::Pairing => "pairing",
            RemoteMode::Tailscale => "tailscale",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoardRemoteConfig {
    #[serde(default)]
    pub mode: RemoteMode,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_users: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_pairing: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings_users: Vec<String>,
}

impl BoardRemoteConfig {
    pub fn validate(&self) -> Result<()> {
        if let Some(origin) = &self.origin {
            RemoteOrigin::parse(origin).map_err(|e| within(e, "board.remote.origin", "board.remote.origin"))?;
        }
        if self.mode != RemoteMode::Off && self.origin.is_none() {
            return Err(invalid(
                "board.remote.origin",
                format!("board.remote.origin is required when board.remote.mode is {:?}", self.mode.as_str()),
            ));
        }
        for (i, user) in self.allow_users.iter().enumerate() {
            crate::tailscale::validate_login(user)
                .map_err(|e| within(e, &format!("board.remote.allowUsers.{i}"), "board.remote.allowUsers"))?;
        }
        for (i, user) in self.settings_users.iter().enumerate() {
            let at = format!("board.remote.settingsUsers.{i}");
            crate::tailscale::validate_login(user).map_err(|e| within(e, &at, "board.remote.settingsUsers"))?;
            if !self.allow_users.is_empty() && !self.allow_users.iter().any(|u| u.eq_ignore_ascii_case(user)) {
                return Err(invalid(
                    at,
                    format!("board.remote.settingsUsers: {user:?} is not in board.remote.allowUsers"),
                ));
            }
        }
        Ok(())
    }

    pub fn active(&self) -> Option<(RemoteMode, RemoteOrigin)> {
        if self.mode == RemoteMode::Off {
            return None;
        }
        let origin = self.origin.as_deref().and_then(|o| RemoteOrigin::parse(o).ok())?;
        Some((self.mode, origin))
    }

    pub fn pairing_enabled(&self) -> bool {
        match self.mode {
            RemoteMode::Off => false,
            RemoteMode::Pairing => true,
            RemoteMode::Tailscale => self.require_pairing,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteOrigin {
    pub host: String,
    pub port: u16,
}

impl RemoteOrigin {
    pub fn parse(raw: &str) -> Result<Self> {
        if raw.is_empty() || raw != raw.trim() {
            bail!("must be an https:// origin with no surrounding whitespace");
        }
        let Some(authority) = raw.strip_prefix("https://") else {
            bail!("must use https://, got {raw:?}");
        };
        if authority.is_empty()
            || authority.contains(['/', '?', '#', '@'])
            || authority.bytes().any(|b| b.is_ascii_whitespace())
        {
            bail!("must be an https:// origin with no path, query, fragment, or credentials, got {raw:?}");
        }
        let Some((host, parsed_port)) = parse_host_header(authority) else {
            bail!("invalid host or port in {raw:?}");
        };
        let url = reqwest::Url::parse(raw).with_context(|| format!("invalid https:// origin {raw:?}"))?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.host_str().is_none()
        {
            bail!("must be an https:// origin with no path, query, fragment, or credentials, got {raw:?}");
        }
        if !host.starts_with('[') && url.host_str() != Some(host.as_str()) {
            bail!("host must be a canonical hostname or IP address, got {raw:?}");
        }
        let port = parsed_port.unwrap_or(443);
        Ok(Self { host, port })
    }

    pub fn canonical(&self) -> String {
        if self.port == 443 { format!("https://{}", self.host) } else { format!("https://{}:{}", self.host, self.port) }
    }

    pub fn matches_host(&self, host_header: &str) -> bool {
        let Some((host, port)) = parse_host_header(host_header) else {
            return false;
        };
        host == self.host && port.unwrap_or(443) == self.port
    }

    pub fn matches_origin(&self, origin_header: &str) -> bool {
        Self::parse(origin_header).is_ok_and(|o| o == *self)
    }
}

pub fn parse_host_header(raw: &str) -> Option<(String, Option<u16>)> {
    if raw.is_empty() || raw.bytes().any(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'@' | b'?' | b'#' | b'\\'))
    {
        return None;
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let (v6, after) = rest.split_once(']')?;
        let addr: std::net::Ipv6Addr = v6.parse().ok()?;
        let port = match after {
            "" => None,
            s => Some(parse_port(s.strip_prefix(':')?)?),
        };
        return Some((format!("[{addr}]"), port));
    }
    let (host, port) = match raw.split_once(':') {
        Some((h, p)) => (h, Some(parse_port(p)?)),
        None => (raw, None),
    };
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
        return None;
    }
    Some((host.to_ascii_lowercase(), port))
}

fn parse_port(raw: &str) -> Option<u16> {
    if raw.is_empty() || raw.starts_with('0') || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum OpenLinks {
    Desktop,
    Tab,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoardLayout {
    #[default]
    Dispatch,
    Workspace,
}

impl BoardLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            BoardLayout::Dispatch => "dispatch",
            BoardLayout::Workspace => "workspace",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub deny: Vec<String>,
    pub watcher_interval_secs: u64,
    pub max_hold_minutes: f64,
    pub cpu_budget_ms: u64,
    pub default_timeout_ms: u64,
    pub max_timeout_ms: u64,
    pub max_concurrent_runs: usize,
    pub run_queue_ms: u64,
    pub max_tickets_total: usize,
    #[serde(default)]
    pub max_active_work: Option<usize>,
    pub link: LinkParams,
    pub wake: Vec<String>,
    pub body_cap: usize,
    pub reply_cap: usize,
    pub digest_lines: usize,
    pub roles: BTreeMap<String, RoleConfig>,
    pub board: BoardConfig,
    #[serde(default)]
    pub upstreams: Vec<UpstreamConfig>,
    #[serde(default)]
    pub pools: BTreeMap<String, PoolConfig>,
    #[serde(default)]
    pub instances: Instances,
    #[serde(default, skip_serializing_if = "CapabilityConfig::is_empty")]
    pub capabilities: CapabilityConfig,
    pub limit_hold_minutes: u64,
    pub update_check: bool,
    pub update_push: bool,
    pub auto_update: bool,
    #[serde(default)]
    pub flow: Option<FlowConfig>,
    #[serde(default)]
    pub trackers: TrackersConfig,
    #[serde(default)]
    pub forges: Forges,
    #[serde(default, skip_serializing_if = "HarnessKind::is_default")]
    pub harness: HarnessKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_app: Option<GithubAppConfig>,
    #[serde(default)]
    pub typesafe: TypesafeConfig,
    #[serde(default)]
    pub decisions: DecisionsConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AppId {
    Number(u64),
    Text(String),
}

impl AppId {
    pub fn key(&self) -> String {
        match self {
            AppId::Number(n) => n.to_string(),
            AppId::Text(s) => s.trim().to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GithubAppConfig {
    pub app_id: AppId,
    pub private_key_path: PathBuf,
    #[serde(default)]
    pub installations: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
}

impl GithubAppConfig {
    pub fn key_path(&self) -> PathBuf {
        match self.private_key_path.strip_prefix("~") {
            Ok(rest) => crate::platform::home().join(rest),
            Err(_) => self.private_key_path.clone(),
        }
    }

    pub fn api(&self) -> &str {
        self.api_url.as_deref().unwrap_or(crate::github_app::DEFAULT_API).trim_end_matches('/')
    }

    fn validate(&self) -> Result<()> {
        let empty = match &self.app_id {
            AppId::Number(n) => *n == 0,
            AppId::Text(s) => s.trim().is_empty(),
        };
        if empty {
            return Err(invalid("githubApp.appId", "githubApp.appId must name the App's ID or client ID"));
        }
        if self.private_key_path.as_os_str().is_empty() {
            return Err(invalid("githubApp.privateKeyPath", "githubApp.privateKeyPath must not be empty"));
        }
        for (owner, id) in &self.installations {
            let at = field::display(&["githubApp", "installations", owner]);
            if !crate::github_app::is_owner(owner) {
                return Err(invalid(at, format!("githubApp.installations: {owner:?} is not a GitHub account name")));
            }
            if *id == 0 {
                return Err(invalid(at, format!("githubApp.installations.{owner} must be a positive installation ID")));
            }
        }
        if let Some(url) = &self.api_url
            && !crate::github_app::is_api_url(url)
        {
            return Err(invalid(
                "githubApp.apiUrl",
                "githubApp.apiUrl must be an https URL, or plain http on 127.0.0.1 or localhost, with no user name or password",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HarnessKind {
    #[default]
    T3code,
}

impl HarnessKind {
    fn is_default(&self) -> bool {
        *self == HarnessKind::default()
    }
}

pub type Forges = BTreeMap<String, ForgeConfig>;

pub type Instances = BTreeMap<String, InstanceConfig>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstanceConfig {
    #[serde(default)]
    pub reserve: f64,
}

fn validate_instances(instances: &Instances) -> Result<()> {
    for (id, instance) in instances {
        let at = field::display(&["instances", id]);
        if id.trim().is_empty() {
            return Err(invalid(at, "an instance needs an id"));
        }
        let r = instance.reserve;
        if !r.is_finite() || !(0.0..=100.0).contains(&r) {
            return Err(invalid(
                field::display(&["instances", id, "reserve"]),
                format!("instance {id}: reserve must be between 0 and 100, got {r}"),
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    Gitlab,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ForgeConfig {
    pub kind: ForgeKind,
    #[serde(default = "glab")]
    pub cli: String,
}

fn glab() -> String {
    "glab".into()
}

pub fn gitlab_cli<'a>(forges: &'a Forges, host: &str) -> Option<&'a str> {
    forges.iter().find(|(h, f)| f.kind == ForgeKind::Gitlab && h.eq_ignore_ascii_case(host)).map(|(_, f)| f.cli.trim())
}

fn validate_forges(forges: &Forges) -> Result<()> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for (host, forge) in forges {
        let at = field::display(&["forges", host]);
        if !is_tracker_host(host) {
            return Err(invalid(
                at,
                format!(
                    "forges: {host:?} must be a hostname without scheme, port or path (such as \"gitlab.example.com\")"
                ),
            ));
        }
        if host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("www.github.com") {
            return Err(invalid(at, "forges: github.com is built in and needs no entry"));
        }
        if let Some(other) = seen.insert(host.to_ascii_lowercase(), host) {
            return Err(invalid(at, format!("forges lists both {other:?} and {host:?}, which are the same host")));
        }
        if forge.cli.trim().is_empty() {
            return Err(invalid(
                format!("{at}.cli"),
                format!("forges.{}.cli must name the CLI to run", field::segment(host)),
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, expecting = "a T3 project id or title, or an object with project, site and terminal")]
pub enum JiraKey {
    Project(String),
    Mapped(JiraKeyMap),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JiraKeyMap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalStatuses>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalStatuses {
    #[serde(default)]
    pub delivered: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Delivered,
    Dropped,
}

impl TerminalStatuses {
    pub fn outcome(&self, status: &str) -> Outcome {
        let named = |list: &[String]| list.iter().any(|s| unicase::eq(s.trim(), status.trim()));
        if named(&self.delivered) {
            Outcome::Delivered
        } else if named(&self.dropped) {
            Outcome::Dropped
        } else {
            Outcome::Open
        }
    }

    fn validate(&self, key: &str) -> Result<()> {
        let at = |list: &str| field::display(&["jira", key, "terminal", list]);
        if self.delivered.is_empty() {
            return Err(invalid(
                at("delivered"),
                format!("jira.{key}.terminal.delivered must name at least one Jira status, such as \"Done\""),
            ));
        }
        let mut seen: BTreeMap<unicase::UniCase<&str>, &str> = BTreeMap::new();
        for (list, names) in [("delivered", &self.delivered), ("dropped", &self.dropped)] {
            for name in names {
                if name.trim().is_empty() {
                    return Err(invalid(at(list), format!("jira.{key}.terminal.{list} names an empty status")));
                }
                if let Some(other) = seen.insert(unicase::UniCase::new(name.trim()), list) {
                    return Err(invalid(
                        at(list),
                        format!("jira.{key}.terminal names the status {name:?} twice, in {other} and {list}"),
                    ));
                }
            }
        }
        Ok(())
    }
}

impl JiraKey {
    pub fn project(&self) -> Option<&str> {
        match self {
            JiraKey::Project(p) => Some(p.trim()),
            JiraKey::Mapped(m) => m.project.as_deref().map(str::trim),
        }
    }

    pub fn site(&self) -> Option<String> {
        match self {
            JiraKey::Project(_) => None,
            JiraKey::Mapped(m) => m.site.as_deref().and_then(jira_site),
        }
    }

    pub fn origin(&self) -> Option<String> {
        match self {
            JiraKey::Project(_) => None,
            JiraKey::Mapped(m) => m.site.as_deref().and_then(jira_origin),
        }
    }

    pub fn terminal(&self) -> Option<&TerminalStatuses> {
        match self {
            JiraKey::Project(_) => None,
            JiraKey::Mapped(m) => m.terminal.as_ref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JiraSite {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<JiraAdapter>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JiraAdapter {
    #[serde(rename = "mcp-atlassian")]
    McpAtlassian,
}

impl JiraAdapter {
    pub fn name(self) -> &'static str {
        match self {
            JiraAdapter::McpAtlassian => "mcp-atlassian",
        }
    }
}

impl JiraSite {
    pub fn cli(&self) -> &str {
        self.cli.as_deref().map_or("jira", str::trim)
    }

    pub fn bound(&self) -> Option<(&str, JiraAdapter)> {
        Some((self.upstream.as_deref()?, self.adapter?))
    }

    fn validate(&self, site: &str) -> Result<()> {
        let at = field::display(&["sites", site]);
        let name = format!("sites.{}", field::segment(site));
        if self.upstream.is_some() || self.adapter.is_some() {
            if self.cli.is_some() || self.config.is_some() {
                return Err(invalid(
                    at,
                    format!("{name} can't set cli or config next to upstream and adapter: a site has one reader"),
                ));
            }
            if self.adapter.is_none() {
                return Err(invalid(
                    format!("{at}.adapter"),
                    format!("{name}.adapter must name how to read the upstream's answers, such as \"mcp-atlassian\""),
                ));
            }
            if self.upstream.as_deref().is_none_or(|u| u.trim().is_empty()) {
                return Err(invalid(
                    format!("{at}.upstream"),
                    format!("{name}.upstream must name an entry of upstreams"),
                ));
            }
        }
        if self.cli.as_deref().is_some_and(|c| c.trim().is_empty()) {
            return Err(invalid(format!("{at}.cli"), format!("{name}.cli must name the CLI to run")));
        }
        if self.config.as_ref().is_some_and(|c| c.as_os_str().is_empty()) {
            return Err(invalid(
                format!("{at}.config"),
                format!("{name}.config must name the CLI's config file, or be left out"),
            ));
        }
        Ok(())
    }

    pub fn config_path(&self) -> PathBuf {
        match self.config.as_ref().map(|path| path.strip_prefix("~").map_err(|_| path)) {
            Some(Ok(rest)) => crate::platform::home().join(rest),
            Some(Err(path)) => path.clone(),
            None => std::env::var_os("XDG_CONFIG_HOME")
                .filter(|home| !home.is_empty())
                .map_or_else(|| crate::platform::home().join(".config"), PathBuf::from)
                .join(".jira/.config.yml"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrackersConfig {
    #[serde(default)]
    pub jira: BTreeMap<String, JiraKey>,
    #[serde(default)]
    pub hosts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sites: BTreeMap<String, JiraSite>,
}

impl TrackersConfig {
    pub fn validate(&self) -> Result<()> {
        let mut seen_jira: BTreeMap<String, &str> = BTreeMap::new();
        for (key, project) in &self.jira {
            let at = field::display(&["jira", key]);
            if !is_jira_project_key(key) {
                return Err(invalid(
                    at,
                    format!(
                        "jira: {key:?} is not a Jira project key (start with a letter and use at least two letters, digits or _, such as \"PROJ\")"
                    ),
                ));
            }
            if let Some(other) = seen_jira.insert(key.to_ascii_uppercase(), key) {
                return Err(invalid(
                    at,
                    format!("jira maps both {other:?} and {key:?}, which are the same Jira project key"),
                ));
            }
            match project {
                JiraKey::Project(p) if p.trim().is_empty() => {
                    return Err(invalid(at, format!("jira.{key} must name a T3 project id or title")));
                }
                JiraKey::Project(_) => {}
                JiraKey::Mapped(m) => {
                    if m.project.is_none() && m.site.is_none() {
                        return Err(invalid(at, format!("jira.{key} must set project, site or both")));
                    }
                    if m.project.as_deref().is_some_and(|p| p.trim().is_empty()) {
                        return Err(invalid(
                            field::display(&["jira", key, "project"]),
                            format!("jira.{key}.project must name a T3 project id or title"),
                        ));
                    }
                    if let Some(site) = &m.site
                        && jira_site(site).is_none()
                    {
                        return Err(invalid(
                            field::display(&["jira", key, "site"]),
                            format!(
                                "jira.{key}.site: {site:?} must be a Jira site as [http://]<host>[:port][/context path] (such as \"jira.acme.example/jira\")"
                            ),
                        ));
                    }
                    if let Some(terminal) = &m.terminal {
                        terminal.validate(key)?;
                    }
                }
            }
        }
        let mut seen_hosts: BTreeMap<String, &str> = BTreeMap::new();
        for (host, project) in &self.hosts {
            let at = field::display(&["hosts", host]);
            if !is_tracker_host(host) {
                return Err(invalid(
                    at,
                    format!(
                        "hosts: {host:?} must be a hostname without scheme, port or path (such as \"jira.example.com\")"
                    ),
                ));
            }
            if host.eq_ignore_ascii_case("github.com") {
                return Err(invalid(
                    at,
                    "hosts: github.com repositories match by git origin remote, not trackers.hosts",
                ));
            }
            if let Some(other) = seen_hosts.insert(host.to_ascii_lowercase(), host) {
                return Err(invalid(at, format!("hosts maps both {other:?} and {host:?}, which are the same host")));
            }
            if project.trim().is_empty() {
                return Err(invalid(at, format!("hosts.{} must name a T3 project id or title", field::segment(host))));
            }
        }
        let mut seen_sites: BTreeMap<String, &str> = BTreeMap::new();
        for (site, access) in &self.sites {
            let at = field::display(&["sites", site]);
            let Some(id) = jira_site(site) else {
                return Err(invalid(
                    at,
                    format!(
                        "sites: {site:?} must be a Jira site as [http://]<host>[:port][/context path] (such as \"jira.acme.example/jira\")"
                    ),
                ));
            };
            if let Some(other) = seen_sites.insert(id, site) {
                return Err(invalid(
                    at,
                    format!("sites lists both {other:?} and {site:?}, which are the same Jira site"),
                ));
            }
            access.validate(site)?;
        }
        Ok(())
    }

    pub fn jira_key(&self, project_key: &str) -> Option<(&str, &JiraKey)> {
        self.jira.iter().find(|(k, _)| k.eq_ignore_ascii_case(project_key)).map(|(k, v)| (k.as_str(), v))
    }

    pub fn jira_project(&self, project_key: &str) -> Option<(&str, &str)> {
        self.jira_key(project_key).and_then(|(k, v)| Some((k, v.project()?)))
    }

    pub fn jira_project_on(&self, project_key: &str, site: Option<&str>) -> Option<(&str, &str)> {
        let (k, v) = self.jira_key(project_key)?;
        let on_site = match (site, v.site()) {
            (Some(site), Some(own)) => own == site,
            _ => true,
        };
        on_site.then_some((k, v.project()?))
    }

    pub fn outcome(&self, site: &str, key: &str, status: Option<&crate::jira::Status>) -> Outcome {
        let Some(status) = status else { return Outcome::Open };
        let terminal = key
            .rsplit_once('-')
            .and_then(|(project, _)| self.jira_key(project))
            .filter(|(_, v)| v.site().is_none_or(|own| own == site))
            .and_then(|(_, v)| v.terminal());
        match terminal {
            Some(terminal) => terminal.outcome(&status.name),
            None if status.category.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("done")) => Outcome::Delivered,
            None => Outcome::Open,
        }
    }

    pub fn jira_projects(&self) -> impl Iterator<Item = (&str, &str)> {
        self.jira.iter().filter_map(|(k, v)| Some((k.as_str(), v.project()?)))
    }

    pub fn site_access(&self, site: &str) -> Option<&JiraSite> {
        self.sites.iter().find(|(k, _)| jira_site(k).as_deref() == Some(site)).map(|(_, v)| v)
    }

    pub fn bound(&self, site: &str) -> Option<(&str, JiraAdapter)> {
        self.site_access(site)?.bound()
    }

    pub fn launch_view(&self) -> Value {
        let jira: BTreeMap<&str, &str> = self.jira_projects().collect();
        let sites: BTreeMap<&str, String> = self
            .jira
            .iter()
            .filter_map(|(k, v)| Some((k.as_str(), v.site()?)))
            .filter(|(k, _)| jira.contains_key(k))
            .collect();
        let mut view = json!({ "jira": jira, "hosts": self.hosts });
        if !sites.is_empty() {
            view["jiraSites"] = json!(sites);
        }
        view
    }

    pub fn host_project(&self, host: &str) -> Option<(&str, &str)> {
        self.hosts.iter().find(|(h, _)| h.eq_ignore_ascii_case(host)).map(|(h, v)| (h.as_str(), v.trim()))
    }
}

const IDLE_RELEASE_MINUTES: u64 = 120;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlowConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repos: Option<Vec<String>>,
    #[serde(default)]
    pub include_repos: Vec<String>,
    #[serde(default)]
    pub exclude_repos: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opt_in: Option<OptIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tickets: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_release_minutes: Option<u64>,
    #[serde(default)]
    pub launch: Launch,
    #[serde(default)]
    pub serialize_file_conflicts: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestone: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Launch {
    #[default]
    Ask,
    Auto,
    Off,
}

impl Launch {
    pub fn as_str(self) -> &'static str {
        match self {
            Launch::Ask => "ask",
            Launch::Auto => "auto",
            Launch::Off => "off",
        }
    }
}

pub(crate) fn check_repo_list(field: &str, repos: &[String], forbid_shared_short: bool) -> Result<()> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    let mut names: BTreeMap<String, &str> = BTreeMap::new();
    for (i, repo) in repos.iter().enumerate() {
        let at = format!("{field}.{i}");
        let Some((_, name)) = repo.split_once('/').filter(|(o, n)| gh_name(o) && gh_name(n)) else {
            return Err(invalid(at, format!("{field}: {repo:?} is not an owner/name repository")));
        };
        if seen.insert(repo.to_ascii_lowercase(), repo).is_some() {
            return Err(invalid(at, format!("{field} lists {repo} twice")));
        }
        if forbid_shared_short && let Some(other) = names.insert(name.to_ascii_lowercase(), repo) {
            return Err(invalid(
                at,
                format!(
                    "{field}: {other} and {repo} share the name {name}, and board ticket labels ({name}#41) cannot tell them apart"
                ),
            ));
        }
    }
    Ok(())
}

impl FlowConfig {
    pub fn queue_enabled(&self) -> bool {
        self.max_tickets.is_some()
    }

    pub fn idle_release(&self) -> u64 {
        self.idle_release_minutes.unwrap_or(IDLE_RELEASE_MINUTES)
    }

    fn validate(&self) -> Result<()> {
        if let Some(repos) = &self.repos {
            if repos.is_empty() {
                return Err(invalid("repos", "repos must name at least one owner/name repository"));
            }
            check_repo_list("repos", repos, true)?;
        }
        check_repo_list("includeRepos", &self.include_repos, false)?;
        check_repo_list("excludeRepos", &self.exclude_repos, false)?;
        if let Some(opt_in) = &self.opt_in {
            if opt_in.label.as_deref().is_some_and(|l| l.trim().is_empty()) {
                return Err(invalid("optIn.label", "optIn.label must name a label"));
            }
            if opt_in.milestone.as_deref().is_some_and(|m| m.trim().is_empty()) {
                return Err(invalid("optIn.milestone", "optIn.milestone must name a milestone"));
            }
            if opt_in.label.is_none() && opt_in.milestone.is_none() {
                return Err(invalid("optIn", "optIn must set label or milestone"));
            }
        }
        if self.max_tickets == Some(0) {
            return Err(invalid("maxTickets", "maxTickets must be at least 1"));
        }
        if self.max_tickets.is_none() && self.launch != Launch::Off {
            return Err(invalid(
                "maxTickets",
                format!("maxTickets must be at least 1 when launch is {:?}", self.launch.as_str()),
            ));
        }
        Ok(())
    }
}

pub fn builtin_defaults() -> Value {
    json!({
        "deny": ["t3_project_delete", "t3_environment_unlink"],
        "watcherIntervalSecs": 60,
        "maxHoldMinutes": 30,
        "cpuBudgetMs": 2000,
        "defaultTimeoutMs": 60000,
        "maxTimeoutMs": 600000,
        "maxConcurrentRuns": 16,
        "runQueueMs": 10000,
        "maxTicketsTotal": 8,
        "link": {"down": 45, "miss": 2, "stall": 240},
        "wake": ["event", "gate", "blocker", "handoff", "closed", "report", "escalate", "reply"],
        "bodyCap": 1500,
        "replyCap": 1500,
        "digestLines": 6,
        "limitHoldMinutes": 60,
        "updateCheck": true,
        "updatePush": true,
        "autoUpdate": false,
        "roles": {
            "overseer": {"children": {"ticket": {
                "down": 75, "stall": 480,
                "wake": ["gate", "blocker", "handoff", "closed", "report", "escalate"],
                "bodyCap": 600
            }}},
            "ticket": {"children": {"worker": {}}},
            "worker": {"children": {}}
        },
        "board": {
            "instanceId": "claudeAgent",
            "pool": null,
            "ticketModel": "claude-opus-5-5",
            "ticketEffort": "high",
            "askInstanceId": null,
            "askPool": null,
            "askModel": "claude-haiku-5-5",
            "askEffort": null,
            "runtimeMode": "full-access",
            "askPollSecs": 4,
            "askTimeoutMinutes": 15,
            "feed": 50,
            "settleAfterHours": 24,
            "undoSecs": 3,
            "reconcileActiveMinutes": 2,
            "reconcileIdleMinutes": 10,
            "openLinks": "desktop",
            "layout": "dispatch",
            "remote": null
        },
        "trackers": {
            "jira": {},
            "hosts": {}
        },
        "forges": {},
        "typesafe": {
            "enabled": false,
            "sandbox": false,
            "reviewDuplicates": [],
            "apiKey": null,
            "model": crate::typesafe::DEFAULT_MODEL,
            "baseUrl": crate::typesafe::DEFAULT_BASE_URL,
            "timeoutSecs": crate::typesafe::DEFAULT_TIMEOUT_SECS
        },
        "decisions": {
            "activity": false,
            "replies": false,
            "ask": false,
            "launch": false,
            "glance": false
        }
    })
}

fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

pub(crate) fn with_defaults(over: Value) -> Value {
    let mut v = builtin_defaults();
    if !over.is_null() {
        merge(&mut v, over);
    }
    v
}

const FILE: &str = "config.json";

pub fn default_path() -> PathBuf {
    if let Ok(p) = std::env::var("INSPAN_CONFIG") {
        return PathBuf::from(p);
    }
    pick_path(crate::platform::config_dir().join(FILE), crate::platform::legacy_config_dir().join(FILE))
}

pub fn pick_path(new: PathBuf, legacy: PathBuf) -> PathBuf {
    if !new.exists() && legacy.exists() { legacy } else { new }
}

impl Default for Config {
    fn default() -> Self {
        Config::from_value(Value::Null).expect("built-in defaults are valid")
    }
}

impl Config {
    pub fn installs_releases(&self) -> bool {
        self.update_check && self.auto_update
    }

    pub fn decision_provider(&self) -> crate::decide::DecisionProvider {
        self.decisions.resolved(&self.typesafe)
    }

    pub fn answers_ask_locally(&self) -> bool {
        self.decisions.ask && self.decision_provider() != crate::decide::DecisionProvider::Off
    }

    pub fn load(path: &Path) -> Result<Config> {
        let over = match std::fs::read_to_string(path) {
            Ok(s) => {
                if let Some(field) = crate::typesafe::repeated_field(&s) {
                    let e = invalid(field.clone(), format!("{field} appears more than once"));
                    return Err(e).with_context(|| format!("config {}", path.display()));
                }
                serde_json::from_str(&s).with_context(|| format!("{} is not valid JSON", path.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        Config::from_value(over).with_context(|| format!("config {}", path.display()))
    }

    pub fn from_value(over: Value) -> Result<Config> {
        let legacy_ticket_keys = over
            .get("board")
            .and_then(Value::as_object)
            .map(|b| {
                LEGACY_BOARD_TICKET_KEYS
                    .iter()
                    .filter(|&&k| match b.get(k) {
                        Some(v) if k == "pool" => !v.is_null(),
                        Some(_) => true,
                        None => false,
                    })
                    .map(|&k| k.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let ask_configured = over.get("board").and_then(Value::as_object).is_some_and(|b| {
            BOARD_ASK_KEYS.iter().any(|&k| match b.get(k) {
                Some(v) if matches!(k, "askInstanceId" | "askEffort" | "askPool") => !v.is_null(),
                Some(_) => true,
                None => false,
            })
        });
        let flow_launch_explicit =
            over.get("flow").and_then(Value::as_object).is_some_and(|f| f.contains_key("launch"));
        let v = with_defaults(over);
        match v.get("typesafe") {
            Some(Value::Object(section)) => crate::typesafe::check_section(section)?,
            Some(_) => return Err(invalid("typesafe", "typesafe must be an object")),
            None => {}
        }
        if v.get("decisions").is_some_and(|d| !d.is_object()) {
            return Err(invalid("decisions", "decisions must be an object"));
        }
        if let Some(pools) = v.get("pools") {
            let pools = pools.as_object().ok_or_else(|| invalid("pools", "pools must be an object of named pools"))?;
            for (name, raw) in pools {
                crate::pools::check_value(name, raw)?;
            }
        }
        let mut cfg: Config = field::deserialize(v).map_err(|(at, e)| {
            let message = if at.is_empty() { e.to_string() } else { format!("{at}: {e}") };
            invalid(at, message)
        })?;
        cfg.board.legacy_ticket_keys = legacy_ticket_keys;
        cfg.board.ask_configured = ask_configured;
        if let Some(flow) = &mut cfg.flow
            && flow.max_tickets.is_none()
            && !flow_launch_explicit
        {
            flow.launch = Launch::Off;
        }
        cfg.validate()?;
        Ok(cfg)
    }

    fn validate(&self) -> Result<()> {
        if self.max_concurrent_runs == 0 {
            return Err(invalid("maxConcurrentRuns", "maxConcurrentRuns must be at least 1"));
        }
        if self.max_timeout_ms < MIN_TIMEOUT_MS {
            return Err(invalid("maxTimeoutMs", format!("maxTimeoutMs must be at least {MIN_TIMEOUT_MS}")));
        }
        if self.max_tickets_total == 0 {
            return Err(invalid("maxTicketsTotal", "maxTicketsTotal must be at least 1"));
        }
        if let Some(active) = self.max_active_work
            && !(1..=self.max_tickets_total).contains(&active)
        {
            return Err(invalid(
                "maxActiveWork",
                format!(
                    "maxActiveWork ({active}) must be from 1 to maxTicketsTotal ({}); lower maxActiveWork or raise maxTicketsTotal",
                    self.max_tickets_total
                ),
            ));
        }
        self.link.validate().map_err(|e| within(e, "link", "link"))?;
        let (active, idle) = (self.board.reconcile_active_minutes, self.board.reconcile_idle_minutes);
        if idle > 0 && !(1..=idle).contains(&active) {
            return Err(invalid(
                "board.reconcileActiveMinutes",
                format!("board.reconcileActiveMinutes must be from 1 to reconcileIdleMinutes ({idle}), got {active}"),
            ));
        }
        if !(1..=60).contains(&self.board.undo_secs) {
            return Err(invalid(
                "board.undoSecs",
                format!("board.undoSecs must be from 1 to 60, got {}", self.board.undo_secs),
            ));
        }
        if !self.roles.get("overseer").is_some_and(|r| r.children.contains_key("ticket")) {
            return Err(invalid(
                "roles.overseer.children.ticket",
                "the board needs the overseer role to open ticket links",
            ));
        }
        check_wake(&self.wake).map_err(|e| within(e, "wake", "wake"))?;
        for (role, rc) in &self.roles {
            for child in rc.children.keys() {
                let at = child_path(role, child);
                if !self.roles.contains_key(child) {
                    return Err(invalid(at, format!("role {role} opens links to unknown role {child}")));
                }
                self.link_params(role, child)?;
                if let Some(w) = &rc.children[child].wake {
                    check_wake(w).map_err(|e| within(e, &format!("{at}.wake"), &format!("{role} -> {child} wake")))?;
                }
                if let Some(c) = rc.children[child].body_cap
                    && c < 200
                {
                    return Err(invalid(
                        format!("{at}.bodyCap"),
                        format!("{role} -> {child}: bodyCap must be at least 200"),
                    ));
                }
            }
        }
        crate::upstream::config::validate(&self.upstreams).context("upstreams")?;
        if !(1..=MAX_LIMIT_HOLD_MINUTES).contains(&self.limit_hold_minutes) {
            return Err(invalid(
                "limitHoldMinutes",
                format!("limitHoldMinutes must be between 1 and {MAX_LIMIT_HOLD_MINUTES} (a week)"),
            ));
        }
        validate_instances(&self.instances)?;
        self.capabilities.validate()?;
        for (name, pool) in &self.pools {
            let at = field::display(&["pools", name]);
            if name.trim().is_empty() {
                return Err(invalid(at, "a pool needs a name"));
            }
            pool.validate().map_err(|e| within(e, &at, &format!("pool {name}")))?;
        }
        if let Some(p) = &self.board.pool
            && !self.pools.contains_key(p)
        {
            return Err(invalid("board.pool", format!("board.pool names {p:?}, which is not in pools")));
        }
        if let Some(p) = &self.board.ask_pool
            && !self.pools.contains_key(p)
        {
            return Err(invalid("board.askPool", format!("board.askPool names {p:?}, which is not in pools")));
        }
        if self.board.ask_model.trim().is_empty() {
            return Err(invalid("board.askModel", "board.askModel must not be empty"));
        }
        if self.board.ask_instance_id.as_deref().is_some_and(|s| s.trim().is_empty()) {
            return Err(invalid("board.askInstanceId", "board.askInstanceId must not be empty"));
        }
        if self.board.ask_effort.as_deref().is_some_and(|s| s.trim().is_empty()) {
            return Err(invalid("board.askEffort", "board.askEffort must not be empty"));
        }
        if let Some(remote) = &self.board.remote {
            remote.validate()?;
        }
        if let Some(flow) = &self.flow {
            flow.validate().map_err(|e| within(e, "flow", "flow"))?;
            if let Some(max) = flow.max_tickets
                && max > self.max_tickets_total
            {
                return Err(invalid(
                    "flow.maxTickets",
                    format!(
                        "flow.maxTickets ({max}) must not exceed maxTicketsTotal ({}); lower flow.maxTickets or raise maxTicketsTotal",
                        self.max_tickets_total
                    ),
                ));
            }
            if let Some(max) = flow.max_tickets
                && max > self.active_work_cap()
            {
                return Err(invalid(
                    "flow.maxTickets",
                    format!(
                        "flow.maxTickets ({max}) must not exceed maxActiveWork ({}); lower flow.maxTickets or raise maxActiveWork",
                        self.active_work_cap()
                    ),
                ));
            }
        }
        self.trackers.validate().map_err(|e| within(e, "trackers", "trackers"))?;
        for (site, access) in &self.trackers.sites {
            if let Some((name, _)) = access.bound()
                && !self.upstreams.iter().any(|u| u.name == name)
            {
                return Err(invalid(
                    format!("{}.upstream", field::display(&["trackers", "sites", site])),
                    format!(
                        "trackers.sites.{}.upstream names {name:?}, which is not in upstreams",
                        field::segment(site)
                    ),
                ));
            }
        }
        validate_forges(&self.forges)?;
        if let Some(app) = &self.github_app {
            app.validate()?;
        }
        self.typesafe.validate()?;
        self.decisions.unridden.warn_if_linked_unavailable();
        if self.typesafe.in_sandbox()
            && self.upstreams.iter().any(|u| u.enabled && u.name == crate::typesafe_sandbox::NAMESPACE)
        {
            return Err(invalid(
                "typesafe.sandbox",
                "typesafe.sandbox can't be on while an upstream is named typesafe: rename or disable that upstream first",
            ));
        }
        Ok(())
    }

    pub(crate) fn hold_restart_only(&mut self, running: &Config) -> Vec<&'static str> {
        let mut held = Vec::new();
        if self.max_concurrent_runs != running.max_concurrent_runs {
            self.max_concurrent_runs = running.max_concurrent_runs;
            held.push("maxConcurrentRuns");
        }
        if self.upstreams != running.upstreams {
            self.upstreams.clone_from(&running.upstreams);
            held.push("upstreams");
        }
        let remote = |config: &Config| config.board.remote.clone().unwrap_or_default();
        if remote(self) != remote(running) {
            held.push("board.remote");
        }
        self.board.remote.clone_from(&running.board.remote);
        if self.harness != running.harness {
            self.harness = running.harness;
            held.push("harness");
        }
        held
    }

    pub fn active_work_cap(&self) -> usize {
        self.max_active_work.unwrap_or(self.max_tickets_total)
    }

    pub fn idle_release_minutes(&self) -> u64 {
        self.flow.as_ref().map_or(IDLE_RELEASE_MINUTES, FlowConfig::idle_release)
    }

    pub fn check_role(&self, role: &str) -> Result<()> {
        if self.roles.contains_key(role) {
            Ok(())
        } else {
            let known: Vec<&str> = self.roles.keys().map(String::as_str).collect();
            Err(anyhow!("unknown role {role:?}; roles are {}", known.join(", ")))
        }
    }

    pub fn board_oversees(&self, role: &str) -> bool {
        self.roles.get("overseer").is_some_and(|r| r.children.contains_key(role))
    }

    pub fn link_params(&self, parent_role: &str, child_role: &str) -> Result<LinkParams> {
        self.check_role(parent_role)?;
        let child = self.roles[parent_role]
            .children
            .get(child_role)
            .ok_or_else(|| anyhow!("role {parent_role:?} opens no links to {child_role:?}"))?;
        let p = LinkParams {
            down: child.down.unwrap_or(self.link.down),
            miss: child.miss.unwrap_or(self.link.miss),
            stall: child.stall.unwrap_or(self.link.stall),
        };
        p.validate().map_err(|e| {
            let key = match field::of(&e) {
                "stall" if child.stall.is_none() && child.down.is_some() => "down",
                key => key,
            };
            let own = match key {
                "down" => child.down.is_some(),
                "miss" => child.miss.is_some(),
                _ => child.stall.is_some(),
            };
            let at = if own { format!("{}.{key}", child_path(parent_role, child_role)) } else { format!("link.{key}") };
            invalid(at, format!("{parent_role} -> {child_role} link numbers: {e}"))
        })?;
        Ok(p)
    }

    pub fn link_policy(&self, parent_role: Option<&str>, child_role: &str) -> LinkPolicy {
        let child = parent_role.and_then(|r| self.roles.get(r)).and_then(|rc| rc.children.get(child_role));
        LinkPolicy {
            wake: child.and_then(|c| c.wake.clone()).unwrap_or_else(|| self.wake.clone()),
            body_cap: child.and_then(|c| c.body_cap).unwrap_or(self.body_cap),
            relay: child.and_then(|c| c.relay).unwrap_or(true),
        }
    }
}

fn child_path(role: &str, child: &str) -> String {
    field::display(&["roles", role, "children", child])
}

fn check_wake(kinds: &[String]) -> Result<()> {
    for (i, k) in kinds.iter().enumerate() {
        if k == "note" {
            return Err(invalid(i.to_string(), "a note never wakes its parent; take it out of wake"));
        }
        if !UP_KINDS.contains(&k.as_str()) && !EXTRA_WAKE_KINDS.contains(&k.as_str()) {
            return Err(invalid(i.to_string(), format!("unknown wake kind {k:?}")));
        }
    }
    Ok(())
}
