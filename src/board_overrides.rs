use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::board::{ModelSettingBody, ValidatedModelSetting, model_error, repo_model_problem};
use crate::config::Config;
use crate::slots::{self, Resolved};
use crate::wf::Wf;

const ROLES: &[&str] = slots::USER_PROJECT_ROLES;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LaunchChoice {
    pub mode: String,
    pub source: String,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub instance_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub pool: Option<String>,
    #[serde(default)]
    pub mixed: Option<bool>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub reserve: Option<f64>,
    #[serde(default)]
    pub usage_left: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    Repo,
    Project,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProfileNote {
    pub name: String,
    pub source: String,
    pub choice: LaunchChoice,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OverrideRole {
    pub effective: LaunchChoice,
    pub saved: bool,
    pub personal: Option<Value>,
    pub inherited: LaunchChoice,
    pub checked_in: Option<LaunchChoice>,
    pub profiles: Vec<ProfileNote>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TargetProject {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OverrideTarget {
    pub kind: TargetKind,
    pub id: String,
    pub key: String,
    pub label: String,
    pub title: Option<String>,
    pub repo: Option<String>,
    pub projects: Vec<TargetProject>,
    pub overridden: bool,
    pub editable: bool,
    pub missing: bool,
    pub ticket: OverrideRole,
    pub worker: OverrideRole,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LaunchOverrides {
    pub targets: Vec<OverrideTarget>,
    pub problems: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, ts(concrete(V = ModelSettingBody)))]
pub struct RepoModelBody<V = ModelSettingBody> {
    pub repo: String,
    pub value: V,
    pub rev: u64,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub session: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct RepoModelClearBody {
    pub repo: String,
    pub rev: u64,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub session: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, ts(concrete(V = ModelSettingBody)))]
pub struct ProjectModelBody<V = ModelSettingBody> {
    pub project: String,
    pub value: V,
    pub rev: u64,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub session: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ProjectModelClearBody {
    pub project: String,
    pub rev: u64,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub session: Option<String>,
}

pub(crate) struct Scoped {
    pub(crate) pid: String,
    pub(crate) title: String,
    pub(crate) origin: Option<String>,
    pub(crate) with: Result<Resolved, String>,
    pub(crate) without: Result<Resolved, String>,
}

pub(crate) struct UserConfig {
    pub(crate) path: PathBuf,
    pub(crate) bytes: std::result::Result<Option<Vec<u8>>, String>,
    pub(crate) raw: Map<String, Value>,
}

impl UserConfig {
    pub(crate) fn read(path: PathBuf) -> UserConfig {
        let bytes = slots::read_optional_bytes(&path);
        let raw = match &bytes {
            Ok(Some(b)) => slots::parse_user_config(&path, b).unwrap_or_default(),
            _ => Map::new(),
        };
        UserConfig { path, bytes, raw }
    }

    fn scoped(&self, repo: Option<&str>, project: Option<&str>) -> Resolved {
        Resolved::build_user_scoped(self.path.clone(), self.bytes.clone(), repo, project)
    }

    fn entries(&self, map: &str) -> Option<&Map<String, Value>> {
        self.raw.get(map).and_then(Value::as_object)
    }
}

#[derive(Default)]
struct Choices {
    values: Vec<Value>,
    keys: HashMap<String, usize>,
}

impl Choices {
    fn add(&mut self, key: Option<String>, v: Value) -> usize {
        let i = self.values.len();
        self.values.push(v);
        if let Some(k) = key {
            self.keys.insert(k, i);
        }
        i
    }

    fn get(&self, i: usize) -> LaunchChoice {
        let v = &self.values[i];
        serde_json::from_value(v.clone()).unwrap_or_else(|e| LaunchChoice {
            mode: "model".into(),
            source: v["source"].as_str().unwrap_or("unknown").into(),
            error: Some(format!("unreadable model choice: {e}")),
            ..LaunchChoice::default()
        })
    }
}

struct Cx<'a> {
    config: &'a Config,
    caps: &'a mut Option<Value>,
    caps_err: Option<&'a str>,
    memo: Choices,
}

struct RoleIdx {
    effective: usize,
    saved: bool,
    personal: Option<Value>,
    inherited: usize,
    checked_in: Option<usize>,
    profiles: Vec<(String, String, usize)>,
}

struct TargetIdx {
    kind: TargetKind,
    key: String,
    title: Option<String>,
    repo: Option<String>,
    projects: Vec<TargetProject>,
    missing: bool,
    roles: Vec<RoleIdx>,
}

fn is_checked_in(source: &str) -> bool {
    source == "AGENTS.md" || slots::REPO_CONFIG_FILES.contains(&source)
}

fn saved_role<'a>(entry: Option<&'a Value>, role: &str) -> Option<&'a Value> {
    entry?.get("models")?.get(role)
}

fn find_case<'a>(map: &'a Map<String, Value>, want: &str) -> Option<&'a str> {
    map.keys()
        .find(|k| k.as_str() == want)
        .or_else(|| map.keys().find(|k| k.eq_ignore_ascii_case(want)))
        .map(String::as_str)
}

fn entry_problems(problems: &[String], label: &str) -> Vec<String> {
    problems
        .iter()
        .filter(|p| p.strip_prefix(label).is_some_and(|t| t.is_empty() || t.starts_with([':', '.'])))
        .cloned()
        .collect()
}

fn sets_a_launch_role(entry: &Value) -> bool {
    entry.get("models").and_then(Value::as_object).is_some_and(|m| ROLES.iter().any(|r| m.contains_key(*r)))
}

fn project_labels(targets: &[TargetIdx]) -> Vec<String> {
    let name = |t: &TargetIdx| t.title.clone().unwrap_or_else(|| t.key.clone());
    let count = |f: &dyn Fn(&TargetIdx) -> String, want: &str| {
        targets.iter().filter(|t| t.kind == TargetKind::Project && f(t).eq_ignore_ascii_case(want)).count()
    };
    let with_repo = |t: &TargetIdx| match (&t.repo, t.missing) {
        (_, true) => format!("{} (not a T3 project)", name(t)),
        (Some(r), _) => format!("{} ({r})", name(t)),
        (None, _) => format!("{} (no origin)", name(t)),
    };
    let labels: Vec<String> = targets
        .iter()
        .map(|t| {
            if t.kind == TargetKind::Repo {
                return t.key.clone();
            }
            if !t.missing && count(&name, &name(t)) < 2 {
                return name(t);
            }
            let long = with_repo(t);
            if count(&with_repo, &long) < 2 { long } else { format!("{long} · {}", t.key) }
        })
        .collect();
    let mut labels = labels;
    loop {
        let repeats = |l: &str| labels.iter().filter(|o| *o == l).count() > 1;
        let next: Vec<String> = labels
            .iter()
            .zip(targets)
            .map(|(l, t)| {
                let suffix = format!(" · {}", t.key);
                if t.kind == TargetKind::Project && repeats(l) && !l.ends_with(&suffix) {
                    format!("{l}{suffix}")
                } else {
                    l.clone()
                }
            })
            .collect();
        if next == labels {
            return labels;
        }
        labels = next;
    }
}

pub(crate) fn launch_role(role: &str) -> Result<&str> {
    ROLES.iter().copied().find(|r| *r == role).ok_or_else(|| {
        anyhow!("{role:?} is not a launch role; a repository or project override sets {}", ROLES.join(" or "))
    })
}

fn repo_key(key: &str) -> Result<String> {
    if !slots::repo_key_ok(key) {
        bail!("{key:?} is not a repository; name it owner/name for GitHub, or host/path for another host");
    }
    Ok(key.to_string())
}

fn project_key(key: &str) -> Result<String> {
    if !slots::project_key_ok(key) {
        bail!("{key:?} is not a T3 project id");
    }
    Ok(key.to_string())
}

fn object_at<'a>(path: &Path, label: &str, v: &'a mut Value) -> Result<&'a mut Map<String, Value>> {
    match v {
        Value::Object(o) => Ok(o),
        _ => bail!("{}: {label} must be a JSON object; fix it in the file first", path.display()),
    }
}

fn edit_role(
    path: &Path,
    label: &str,
    entry: &mut Map<String, Value>,
    role: &str,
    spec: Option<&Value>,
) -> Result<bool> {
    let models_label = format!("{label}.models");
    match spec {
        Some(spec) => {
            let models = object_at(path, &models_label, entry.entry("models").or_insert_with(|| json!({})))?;
            if models.get(role) == Some(spec) {
                return Ok(false);
            }
            models.insert(role.to_string(), spec.clone());
        }
        None => {
            let Some(models) = entry.get_mut("models") else { return Ok(false) };
            let models = object_at(path, &models_label, models)?;
            if models.shift_remove(role).is_none() {
                return Ok(false);
            }
            if models.is_empty() {
                entry.shift_remove("models");
            }
        }
    }
    Ok(true)
}

enum Target {
    Repo(String),
    Project(String),
}

impl Target {
    fn map(&self) -> &'static str {
        match self {
            Target::Repo(_) => slots::USER_REPOS_KEY,
            Target::Project(_) => slots::USER_PROJECTS_KEY,
        }
    }

    fn label(&self, key: &str) -> String {
        match self {
            Target::Repo(_) => slots::repo_entry_label(slots::USER_CONFIG_FILE, key),
            Target::Project(_) => slots::project_entry_label(slots::USER_CONFIG_FILE, key),
        }
    }

    fn saved_key(&self, map: &Map<String, Value>) -> Option<String> {
        match self {
            Target::Repo(repo) => find_case(map, repo).map(String::from),
            Target::Project(id) => map.contains_key(id).then(|| id.clone()),
        }
    }

    fn key(&self) -> &str {
        match self {
            Target::Repo(k) | Target::Project(k) => k,
        }
    }
}

impl Wf {
    async fn slot_choice(&self, cx: &mut Cx<'_>, r: &Resolved, role: &str) -> usize {
        let slot = r.models.iter().find(|m| m.role == role).filter(|m| {
            m.source != "default" && (m.spec.is_some() || m.chain.is_some() || !m.source.starts_with("profile "))
        });
        let key = match slot {
            Some(s) => format!("{role}|{}", serde_json::to_string(s).unwrap_or_default()),
            None => format!("{role}|default"),
        };
        if let Some(i) = cx.memo.keys.get(&key) {
            return *i;
        }
        let v = match slot {
            Some(s) => match self.slot_base_spec(s).await {
                Ok(b) => self.inspect_base_spec(cx.config, b, cx.caps.as_mut(), cx.caps_err).await,
                Err(e) => model_error(&s.source, e),
            },
            None if role == "ticket" => {
                self.inspect_base_spec(cx.config, Wf::legacy_ticket_base(cx.config), cx.caps.as_mut(), cx.caps_err)
                    .await
            }
            None => self.inspect_default_worker(cx.caps.as_mut(), cx.caps_err).await,
        };
        cx.memo.add(Some(key), v)
    }

    async fn role_choice(&self, cx: &mut Cx<'_>, r: &Resolved, role: &str) -> usize {
        if !r.config_problems.is_empty() {
            let why = format!("workflow config problem: {}", r.config_problems.join("; "));
            return cx.memo.add(None, model_error("user", why));
        }
        if let Some(problem) = repo_model_problem(r, role) {
            return cx.memo.add(None, problem);
        }
        self.slot_choice(cx, r, role).await
    }

    async fn checked_in_choice(&self, cx: &mut Cx<'_>, r: &Resolved, role: &str) -> Option<usize> {
        let base = r.beneath.as_deref().unwrap_or(r);
        if let Some(problem) = repo_model_problem(base, role) {
            return Some(cx.memo.add(None, problem));
        }
        let slot = base.models.iter().find(|m| m.role == role)?;
        if !is_checked_in(&slot.source) {
            return None;
        }
        Some(self.slot_choice(cx, base, role).await)
    }

    async fn profile_notes(&self, cx: &mut Cx<'_>, r: &Resolved, role: &str) -> Vec<(String, String, usize)> {
        if !r.config_problems.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for p in &r.profiles {
            let Some(name) = p["name"].as_str() else { continue };
            if p["models"].get(role).is_none() {
                continue;
            }
            let Some(profiled) = r.with_profile(name) else { continue };
            let i = self.slot_choice(cx, &profiled, role).await;
            out.push((name.to_string(), p["source"].as_str().unwrap_or_default().to_string(), i));
        }
        out
    }

    async fn role_idx(
        &self,
        cx: &mut Cx<'_>,
        top: &Resolved,
        below: &Resolved,
        entry: Option<&Value>,
        role: &str,
    ) -> RoleIdx {
        RoleIdx {
            effective: self.role_choice(cx, top, role).await,
            saved: saved_role(entry, role).is_some(),
            personal: saved_role(entry, role).filter(|v| slots::launch_value_ok(v)).cloned(),
            inherited: self.role_choice(cx, below, role).await,
            checked_in: self.checked_in_choice(cx, below, role).await,
            profiles: self.profile_notes(cx, top, role).await,
        }
    }

    pub(crate) async fn override_scopes(&self, projects: &[Value], user: &UserConfig) -> Vec<Scoped> {
        let mut out = Vec::with_capacity(projects.len());
        for p in projects {
            let Some(pid) = p["id"].as_str().filter(|s| !s.is_empty()) else { continue };
            let title = p["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(pid).to_string();
            let scoped = match p["workspaceRoot"].as_str().filter(|s| !s.is_empty()) {
                Some(root) => {
                    let (with, origin) = match self
                        .resolve_project_slots_with_user_config(root, Some(pid), user.path.clone(), user.bytes.clone())
                        .await
                    {
                        Ok((r, origin)) => (Ok(r), origin),
                        Err(e) => (Err(format!("{e:#}")), None),
                    };
                    let without = match &with {
                        Ok(r) if r.user_project.is_none() => Ok(r.clone()),
                        _ => self
                            .resolve_project_slots_with_user_config(root, None, user.path.clone(), user.bytes.clone())
                            .await
                            .map(|(r, _)| r)
                            .map_err(|e| format!("{e:#}")),
                    };
                    Scoped { pid: pid.to_string(), title, origin, with, without }
                }
                None => Scoped {
                    pid: pid.to_string(),
                    title,
                    origin: None,
                    with: Ok(user.scoped(None, Some(pid))),
                    without: Ok(user.scoped(None, None)),
                },
            };
            out.push(scoped);
        }
        out
    }

    pub(crate) async fn launch_overrides(
        &self,
        config: &Config,
        user: &UserConfig,
        scopes: &[Scoped],
        listed: bool,
        caps: &mut Option<Value>,
        caps_err: Option<&str>,
    ) -> LaunchOverrides {
        let mut cx = Cx { config, caps, caps_err, memo: Choices::default() };
        let mut problems = Vec::new();
        let mut targets: Vec<TargetIdx> = Vec::new();
        let saved_projects = user.entries(slots::USER_PROJECTS_KEY);
        let saved_repos = user.entries(slots::USER_REPOS_KEY);

        let mut order: Vec<&Scoped> = scopes.iter().collect();
        order.sort_by_key(|s| (s.title.to_lowercase(), s.pid.clone()));

        for sc in &order {
            let (with, without) = match (&sc.with, &sc.without) {
                (Ok(w), Ok(b)) => (w, b),
                (Err(e), _) | (_, Err(e)) => {
                    problems.push(format!("project {}: {e}", sc.title));
                    continue;
                }
            };
            let entry = saved_projects.and_then(|m| m.get(&sc.pid));
            let mut roles = Vec::with_capacity(ROLES.len());
            for role in ROLES {
                roles.push(self.role_idx(&mut cx, with, without, entry, role).await);
            }
            targets.push(TargetIdx {
                kind: TargetKind::Project,
                key: sc.pid.clone(),
                title: Some(sc.title.clone()),
                repo: sc.origin.clone(),
                projects: Vec::new(),
                missing: false,
                roles,
            });
        }

        for (key, entry) in saved_projects.into_iter().flatten() {
            if scopes.iter().any(|s| &s.pid == key) || !sets_a_launch_role(entry) {
                continue;
            }
            let (with, without) = (user.scoped(None, Some(key)), user.scoped(None, None));
            let mut roles = Vec::with_capacity(ROLES.len());
            for role in ROLES {
                roles.push(self.role_idx(&mut cx, &with, &without, Some(entry), role).await);
            }
            targets.push(TargetIdx {
                kind: TargetKind::Project,
                key: key.clone(),
                title: None,
                repo: None,
                projects: Vec::new(),
                missing: listed,
                roles,
            });
        }

        let mut repos: Vec<String> = Vec::new();
        for origin in order.iter().filter_map(|s| s.origin.as_deref()) {
            let key = saved_repos.and_then(|m| find_case(m, origin)).unwrap_or(origin);
            if !repos.iter().any(|r| r.eq_ignore_ascii_case(key)) {
                repos.push(key.to_string());
            }
        }
        for (key, entry) in saved_repos.into_iter().flatten() {
            if sets_a_launch_role(entry) && !repos.iter().any(|r| r.eq_ignore_ascii_case(key)) {
                repos.push(key.clone());
            }
        }
        repos.sort_by_key(|k| (k.to_lowercase(), k.clone()));
        for key in repos {
            let sharing: Vec<&&Scoped> =
                order.iter().filter(|s| s.origin.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(&key))).collect();
            let entry = saved_repos.and_then(|m| find_case(m, &key)).and_then(|k| saved_repos?.get(k));
            let own;
            let top = match sharing.iter().find_map(|s| s.without.as_ref().ok()) {
                Some(r) => r,
                None => {
                    own = user.scoped(Some(&key), None);
                    &own
                }
            };
            let below = top.beneath.as_deref().unwrap_or(top);
            let mut roles = Vec::with_capacity(ROLES.len());
            for role in ROLES {
                roles.push(self.role_idx(&mut cx, top, below, entry, role).await);
            }
            targets.push(TargetIdx {
                kind: TargetKind::Repo,
                repo: Some(key.clone()),
                key,
                title: None,
                projects: sharing.iter().map(|s| TargetProject { id: s.pid.clone(), title: s.title.clone() }).collect(),
                missing: false,
                roles,
            });
        }

        self.report_direct_reserves(config, cx.memo.values.iter_mut()).await;

        let mut checked = Map::new();
        for map in [slots::USER_REPOS_KEY, slots::USER_PROJECTS_KEY, slots::TIERS_KEY] {
            if let Some(v) = user.raw.get(map) {
                checked.insert(map.to_string(), v.clone());
            }
        }
        let entry_checks = slots::validate_config(&checked, slots::USER_CONFIG_FILE);
        let labels = project_labels(&targets);
        let memo = &cx.memo;
        let role = |r: &RoleIdx| OverrideRole {
            effective: memo.get(r.effective),
            saved: r.saved,
            personal: r.personal.clone(),
            inherited: memo.get(r.inherited),
            checked_in: r.checked_in.map(|i| memo.get(i)),
            profiles: r
                .profiles
                .iter()
                .map(|(name, source, i)| ProfileNote {
                    name: name.clone(),
                    source: source.clone(),
                    choice: memo.get(*i),
                })
                .collect(),
        };
        let out = targets
            .iter()
            .zip(labels)
            .map(|(t, label)| {
                let (prefix, editable, map, target) = match t.kind {
                    TargetKind::Repo => ("repo", slots::repo_key_ok(&t.key), saved_repos, Target::Repo(t.key.clone())),
                    TargetKind::Project => {
                        ("project", slots::project_key_ok(&t.key), saved_projects, Target::Project(t.key.clone()))
                    }
                };
                let saved_key = map.and_then(|m| target.saved_key(m));
                let checked_in = t.kind == TargetKind::Repo && t.roles.iter().any(|r| r.checked_in.is_some());
                OverrideTarget {
                    kind: t.kind,
                    id: format!("{prefix}:{}", t.key),
                    key: t.key.clone(),
                    label,
                    title: t.title.clone(),
                    repo: t.repo.clone(),
                    projects: t.projects.clone(),
                    overridden: checked_in || t.roles.iter().any(|r| r.saved),
                    editable,
                    missing: t.missing,
                    ticket: role(&t.roles[0]),
                    worker: role(&t.roles[1]),
                    problems: saved_key.map(|k| entry_problems(&entry_checks, &target.label(&k))).unwrap_or_default(),
                }
            })
            .collect();
        LaunchOverrides { targets: out, problems }
    }

    async fn checked_model_value<T: serde::de::DeserializeOwned>(
        &self,
        raw: &[u8],
        rev: (u64, Option<&str>),
        value: impl FnOnce(T) -> ModelSettingBody,
    ) -> Result<Value> {
        self.check_models_rev(rev).await?;
        let checked = match serde_json::from_slice::<T>(raw) {
            Ok(edit) => match self.validate_model_setting(value(edit)).await {
                Ok(v) => self.own_effort(v).await,
                Err(e) => Err(e),
            },
            Err(e) => Err(anyhow!("value: {e}")),
        };
        match checked {
            Ok(v) => Ok(v.spec()),
            Err(e) => {
                self.check_models_rev(rev).await?;
                Err(e)
            }
        }
    }

    async fn own_effort(&self, v: ValidatedModelSetting) -> Result<ValidatedModelSetting> {
        let ValidatedModelSetting::Model { provider, model, effort: None } = v else { return Ok(v) };
        let mut spec = Map::new();
        spec.insert("provider".into(), json!(provider));
        spec.insert("model".into(), json!(model));
        let offer = match self.caps_for_spec_with(Some(&spec), true, false).await {
            slots::Caps::Got(caps) => caps["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["providerInstanceId"] == provider.as_str())
                .flat_map(|p| p["models"].as_array().into_iter().flatten())
                .find(|m| m["id"] == model.as_str())
                .and_then(slots::effort_option),
            _ => None,
        };
        let effort = match offer {
            Some((_, Some(default))) => Some(default),
            Some((efforts, None)) if !efforts.is_empty() => {
                bail!("{model} on {provider} lists no default effort. Choose one of {}", efforts.join(", "))
            }
            _ => None,
        };
        Ok(ValidatedModelSetting::Model { provider, model, effort })
    }

    async fn check_models_rev(&self, (rev, session): (u64, Option<&str>)) -> Result<()> {
        let path = self.base_folders()?.user_config();
        let now = {
            let _g = self.config_lock.lock().await;
            let bytes = tokio::task::spawn_blocking(move || slots::read_optional_bytes(&path)).await?;
            self.sync_workflow_rev_bytes_locked(bytes.as_ref().ok().and_then(|o| o.as_deref()))
        };
        if now != rev || session.is_some_and(|s| s != self.models_session) {
            return Err(crate::board_workflow::StaleRev.into());
        }
        Ok(())
    }

    async fn edit_launch_override(
        &self,
        target: Target,
        role: &str,
        spec: Option<Value>,
        rev: (u64, Option<&str>),
    ) -> Result<()> {
        self.check_models_rev(rev).await?;
        let wrote = {
            let _g = self.config_lock.lock().await;
            crate::board_workflow::off_worker(|| {
                self.repair_workflow_config_checked_locked(rev, |path, merged| {
                    let map_name = target.map();
                    if spec.is_none() && !merged.contains_key(map_name) {
                        return Ok(false);
                    }
                    let map = object_at(path, map_name, merged.entry(map_name).or_insert_with(|| json!({})))?;
                    let saved = target.saved_key(map);
                    let label = target.label(saved.as_deref().unwrap_or(target.key()));
                    let mut entry = match saved.as_ref().and_then(|k| map.get_mut(k)) {
                        Some(v) => object_at(path, &label, v)?.clone(),
                        None if spec.is_none() => return Ok(false),
                        None => Map::new(),
                    };
                    if !edit_role(path, &label, &mut entry, role, spec.as_ref())? {
                        return Ok(false);
                    }
                    let key = saved.unwrap_or_else(|| target.key().to_string());
                    if entry.is_empty() {
                        map.shift_remove(&key);
                    } else {
                        map.insert(key, Value::Object(entry));
                    }
                    if map.is_empty() {
                        merged.shift_remove(map_name);
                    }
                    Ok(true)
                })
            })?
        };
        if wrote {
            self.changed();
        }
        Ok(())
    }

    async fn known_project_id(&self, id: &str) -> Result<()> {
        let projects = self.projects().await.map_err(|e| {
            anyhow!("not saved: T3 could not list projects to check {id:?}: {}", self.t3.redact(e.to_string()))
        })?;
        if !projects.iter().any(|p| p["id"].as_str() == Some(id)) {
            bail!("{id:?} is not a T3 project; choose one T3 lists");
        }
        Ok(())
    }

    pub async fn set_repo_model(&self, role: &str, raw: &[u8]) -> Result<(String, Value)> {
        let body: RepoModelBody<IgnoredAny> =
            serde_json::from_slice(raw).map_err(|e| anyhow!("bad request body: {e}"))?;
        let role = launch_role(role)?;
        let repo = repo_key(&body.repo)?;
        let rev = (body.rev, body.session.as_deref());
        let spec = self.checked_model_value(raw, rev, |edit: RepoModelBody| edit.value).await?;
        self.edit_launch_override(Target::Repo(repo), role, Some(spec), rev).await?;
        Ok((body.repo, self.models_view().await?))
    }

    pub async fn clear_repo_model(&self, role: &str, body: RepoModelClearBody) -> Result<Value> {
        let role = launch_role(role)?;
        let repo = repo_key(&body.repo)?;
        self.edit_launch_override(Target::Repo(repo), role, None, (body.rev, body.session.as_deref())).await?;
        self.models_view().await
    }

    pub async fn set_project_model(&self, role: &str, raw: &[u8]) -> Result<(String, Value)> {
        let body: ProjectModelBody<IgnoredAny> =
            serde_json::from_slice(raw).map_err(|e| anyhow!("bad request body: {e}"))?;
        let role = launch_role(role)?;
        let project = project_key(&body.project)?;
        let rev = (body.rev, body.session.as_deref());
        self.check_models_rev(rev).await?;
        if let Err(e) = self.known_project_id(&project).await {
            self.check_models_rev(rev).await?;
            return Err(e);
        }
        let spec = self.checked_model_value(raw, rev, |edit: ProjectModelBody| edit.value).await?;
        self.edit_launch_override(Target::Project(project), role, Some(spec), rev).await?;
        Ok((body.project, self.models_view().await?))
    }

    pub async fn clear_project_model(&self, role: &str, body: ProjectModelClearBody) -> Result<Value> {
        let role = launch_role(role)?;
        let project = project_key(&body.project)?;
        self.edit_launch_override(Target::Project(project), role, None, (body.rev, body.session.as_deref())).await?;
        self.models_view().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(key: &str, title: &str, repo: Option<&str>) -> TargetIdx {
        TargetIdx {
            kind: TargetKind::Project,
            key: key.into(),
            title: Some(title.into()),
            repo: repo.map(String::from),
            projects: Vec::new(),
            missing: false,
            roles: Vec::new(),
        }
    }

    #[test]
    fn every_project_label_is_unique_even_when_a_title_reads_like_another_label() {
        let targets = [
            project("p-a", "widgets", Some("acme/widgets")),
            project("p-b", "widgets", Some("gitlab.acme.example/acme/widgets")),
            project("p-c", "widgets (acme/widgets)", None),
            project("p-d", "tools", None),
            project("p-e", "tools", None),
            project("p-f", "widgets (acme/widgets) · p-a", None),
            project("p-G", "gears", Some("acme/gears")),
            project("p-g", "gears", Some("acme/gears")),
        ];
        let labels = project_labels(&targets);
        assert_eq!(
            labels,
            [
                "widgets (acme/widgets) · p-a",
                "widgets (gitlab.acme.example/acme/widgets)",
                "widgets (acme/widgets) · p-c",
                "tools (no origin) · p-d",
                "tools (no origin) · p-e",
                "widgets (acme/widgets) · p-a · p-f",
                "gears (acme/gears) · p-G",
                "gears (acme/gears) · p-g",
            ]
        );
    }
}
