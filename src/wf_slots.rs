use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

tokio::task_local! {
    static BLOCKING_HOLD: Arc<dyn std::any::Any + Send + Sync>;
}

pub(crate) async fn with_blocking_hold<T, F: std::future::Future<Output = T>>(
    hold: Arc<dyn std::any::Any + Send + Sync>,
    fut: F,
) -> T {
    BLOCKING_HOLD.scope(hold, fut).await
}

fn spawn_blocking_held<F, R>(f: F) -> tokio::task::JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    let hold = BLOCKING_HOLD.try_with(Arc::clone).ok();
    tokio::task::spawn_blocking(move || {
        let _hold = hold;
        f()
    })
}

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::capabilities::{self, Tagger};
use crate::family::model_family;
use crate::pools::{self, PoolConfig, PoolMember};
use crate::slots::{self, Caller, Caps, Folders, ModelSlot, PoolLook, Resolved, Side};
use crate::store::{InstanceFolder, LaunchModel};
use crate::wf::Wf;

pub const CONFIG_DIR_HEADER: &str = "x-t3-config-dir";
pub const CLAUDE_DIR_HEADER: &str = "x-t3-claude-config-dir";
pub const CODEX_HOME_HEADER: &str = "x-t3-codex-home";
pub const GEMINI_HOME_HEADER: &str = "x-t3-gemini-home";
const CODEX: &str = "codex";
const CLAUDE: &str = "claudeAgent";
const REREGISTER: &str = "run `inspan skills update`, which re-registers Claude Code's inspan server with the \
X-T3-Config-Dir header, then start a new session";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reported {
    pub own: Option<String>,
    pub claude: Option<String>,
    pub codex: Option<String>,
    pub gemini: Option<String>,
}

fn header_value(raw: Option<&str>) -> Option<String> {
    let v = raw?.trim();
    if v.contains("${") { None } else { Some(v.to_string()) }
}

impl Reported {
    pub fn from_header_map(h: &axum::http::HeaderMap) -> Reported {
        Reported::from_headers(|name| h.get(name).and_then(|v| std::str::from_utf8(v.as_bytes()).ok()))
    }

    pub fn from_headers<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Reported {
        Reported {
            own: header_value(get(CONFIG_DIR_HEADER)),
            claude: header_value(get(CLAUDE_DIR_HEADER)),
            codex: header_value(get(CODEX_HOME_HEADER)),
            gemini: header_value(get(GEMINI_HOME_HEADER)),
        }
    }

    pub fn from_env() -> Reported {
        let var = |k| Some(std::env::var_os(k).map(|v| v.to_string_lossy().into_owned()).unwrap_or_default());
        Reported { own: None, claude: var("CLAUDE_CONFIG_DIR"), codex: var("CODEX_HOME"), gemini: var("GEMINI_HOME") }
    }

    pub fn headers(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        for (name, v) in [
            (CONFIG_DIR_HEADER, &self.own),
            (CLAUDE_DIR_HEADER, &self.claude),
            (CODEX_HOME_HEADER, &self.codex),
            (GEMINI_HOME_HEADER, &self.gemini),
        ] {
            if let Some(v) = v {
                out.push((name, v.clone()));
            }
        }
        out
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Where {
    repo: Option<String>,
    instance: Option<String>,
    skills: Option<Vec<String>>,
    files: Option<Vec<String>>,
    profile: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotArgs {
    name: String,
    repo: Option<String>,
    instance: Option<String>,
    skills: Option<Vec<String>>,
    files: Option<Vec<String>>,
    profile: Option<String>,
    #[serde(rename = "avoidFamilies")]
    avoid_families: Option<Vec<String>>,
    #[serde(rename = "avoidDrivers")]
    avoid_drivers: Option<Vec<String>>,
    role: Option<String>,
}

const ROLE_SLOT: &str = "role";
const FILE_SLOTS: &[&str] = &["delivery", "review", "models", "passes", ROLE_SLOT];
const PROFILE_SLOTS: &[&str] = &["review", "models", "passes", ROLE_SLOT];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenewalArgs {
    output: String,
    repo: Option<String>,
    instance: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillArgs {
    name: String,
    repo: Option<String>,
    skills: Option<Vec<String>>,
}

fn parse<T: serde::de::DeserializeOwned>(method: &str, args: Value) -> Result<T> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| anyhow!("wf.{method}: {e}"))
}

#[cfg(unix)]
pub type DirId = (u64, u64);
#[cfg(not(unix))]
pub type DirId = u64;

#[cfg(unix)]
fn dir_id(p: &Path) -> Option<DirId> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().filter(|m| m.is_dir()).map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn dir_id(p: &Path) -> Option<DirId> {
    use std::hash::{Hash, Hasher};
    let real = std::fs::canonicalize(p).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    real.hash(&mut h);
    Some(h.finish())
}

pub struct Ctx {
    pub folders: Folders,
    pub root: PathBuf,
    pub key: String,
    pub project: Option<String>,
    pub root_id: Option<DirId>,
    pub instance: Option<String>,
    pub driver: Option<String>,
    pub model: Option<String>,
    pub caller_driver: Option<String>,
    pub folder_source: &'static str,
    pub warnings: Vec<String>,
}

impl Ctx {
    fn caller(&self) -> Caller {
        Caller::thread(self.model.as_deref(), self.caller_driver.as_deref())
    }

    fn view(&self) -> Value {
        json!({
            "instance": self.instance,
            "driver": self.driver,
            "claudeDir": self.folders.claude.to_string_lossy(),
            "codexHome": self.folders.codex.to_string_lossy(),
            "geminiHome": self.folders.gemini.to_string_lossy(),
            "folderFrom": self.folder_source,
            "config": self.folders.user_config().to_string_lossy(),
        })
    }
}

fn expand(home: &Path, v: &str) -> PathBuf {
    match v.strip_prefix("~/").or_else(|| v.strip_prefix("~\\")) {
        Some(rest) => home.join(rest),
        None if v == "~" => home.to_path_buf(),
        None => PathBuf::from(v),
    }
}

fn reported_path(home: &Path, v: &str, default: PathBuf) -> PathBuf {
    if v.trim().is_empty() { default } else { expand(home, v.trim()) }
}

impl Wf {
    pub fn set_slot_folders(&self, f: Folders) {
        *self.slot_folders.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub(crate) fn base_folders(&self) -> Result<Folders> {
        if let Some(f) = self.slot_folders.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Ok(f);
        }
        Folders::from_env()
    }

    pub(crate) async fn driver_of(&self, instance: &str) -> Option<String> {
        if let Some(d) = self.drivers.lock().unwrap_or_else(|e| e.into_inner()).get(instance) {
            return Some(d.clone());
        }
        let caps = self.capabilities(None).await.ok()?;
        let mut known = self.drivers.lock().unwrap_or_else(|e| e.into_inner());
        for p in caps["providers"].as_array().into_iter().flatten() {
            if let (Some(id), Some(driver)) =
                (p["providerInstanceId"].as_str(), p["driverKind"].as_str().filter(|d| !d.is_empty()))
            {
                known.insert(id.to_string(), driver.to_string());
            }
        }
        known.get(instance).cloned()
    }

    async fn caller_driver(&self, me: &str) -> Result<(Value, String)> {
        let retry = "so the invoke mode is unknown; retry";
        let thread =
            self.read_thread(me).await.map_err(|e| anyhow!("wf.skill: could not read thread {me} ({e}), {retry}"))?;
        let Some(instance) = thread["providerInstanceId"].as_str() else {
            bail!("wf.skill: thread {me} names no provider instance, {retry}");
        };
        match self.driver_of(instance).await {
            Some(d) => Ok((thread, d)),
            None => bail!("wf.skill: T3 did not report the driver of instance {instance}, {retry}"),
        }
    }

    async fn project_root(&self, project: &str) -> Option<PathBuf> {
        let projects = self.project_list().await.ok()?;
        let p = projects.into_iter().find(|p| p.id == project)?;
        p.workspace_root.filter(|r| !r.is_empty()).map(PathBuf::from)
    }

    async fn own_checkout_project(&self, thread: &Value, root: &Path) -> Option<(String, PathBuf, DirId)> {
        let project = thread["projectId"].as_str().filter(|p| !p.is_empty())?.to_string();
        let checkout = match thread["worktreePath"].as_str().filter(|p| !p.is_empty()) {
            Some(p) => PathBuf::from(p),
            None => self.project_root(&project).await?,
        };
        let root = root.to_path_buf();
        let real = spawn_blocking_held(move || {
            let root = std::fs::canonicalize(&root).ok().filter(|r| r.to_str().is_some())?;
            std::fs::canonicalize(&checkout).ok().filter(|c| c.to_str().is_some())?;
            let id = dir_id(&root)?;
            let own = std::fs::canonicalize(slots::git_root(&checkout)).ok()?;
            (own == root && dir_id(&own).as_ref() == Some(&id)).then_some((root, id))
        })
        .await
        .ok()??;
        Some((project, real.0, real.1))
    }

    pub async fn slot_ctx(
        &self,
        caller: Option<&str>,
        rep: &Reported,
        repo: Option<&str>,
        instance: Option<&str>,
    ) -> Result<Ctx> {
        let folders = self.base_folders()?;
        let mut warnings = Vec::new();
        let mut thread = Value::Null;
        if let Some(me) = caller {
            match self.read_thread(me).await {
                Ok(th) => thread = th,
                Err(e) => warnings.push(format!("could not read thread {me} ({e}); resolving without its instance")),
            }
        }
        self.slot_ctx_from(folders, caller, thread, warnings, rep, repo, instance).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn slot_ctx_from(
        &self,
        mut folders: Folders,
        caller: Option<&str>,
        thread: Value,
        mut warnings: Vec<String>,
        rep: &Reported,
        repo: Option<&str>,
        instance: Option<&str>,
    ) -> Result<Ctx> {
        let home = folders.home.clone();
        let own_instance = thread["providerInstanceId"].as_str().map(String::from);
        let reports_apply = instance.is_none() || instance == own_instance.as_deref();
        let model = thread["model"].as_str().or_else(|| thread["modelSelection"]["model"].as_str()).map(String::from);
        let caller_driver = match &own_instance {
            Some(i) => self.driver_of(i).await,
            None => None,
        };
        let instance = instance.map(String::from).or(own_instance);
        let driver = match &instance {
            Some(i) => self.driver_of(i).await,
            None => None,
        };
        let codex = driver.as_deref() == Some(CODEX);
        let (own_default, other_default) = if codex {
            (folders.default_codex(), folders.default_claude())
        } else {
            (folders.default_claude(), folders.default_codex())
        };
        let (own_rep, other_rep) = if codex { (&rep.codex, &rep.claude) } else { (&rep.claude, &rep.codex) };
        let mut folder_source = "reported";
        let reported = if reports_apply { rep.own.as_ref().or(own_rep.as_ref()) } else { None };
        let own = match reported {
            Some(v) => {
                let p = reported_path(&home, v, own_default);
                if let Some(i) = &instance {
                    let at = self.now();
                    let driver = driver.clone().unwrap_or_else(|| CLAUDE.to_string());
                    let rec =
                        InstanceFolder { instance: i.clone(), driver, folder: p.to_string_lossy().into_owned(), at };
                    if let Err(e) = self.store.instance_folder_set(&rec) {
                        tracing::warn!("recording the config folder for {i}: {e:#}");
                    }
                }
                p
            }
            None => {
                let recorded = match &instance {
                    Some(i) => self.store.instance_folder(i)?.map(|r| PathBuf::from(r.folder)),
                    None => None,
                };
                let (p, from) = match recorded {
                    Some(p) => {
                        folder_source = "recorded";
                        (p, "the folder recorded for this instance")
                    }
                    None => {
                        folder_source = "default";
                        (own_default, "the default folder")
                    }
                };
                if reports_apply && (caller.is_some() || instance.is_some()) {
                    warnings.push(format!(
                        "this call reported no config folder, so slots resolved with {from}, {}; to fix it, {REREGISTER}",
                        p.display()
                    ));
                }
                p
            }
        };
        let other = match other_rep.as_ref().filter(|_| reports_apply) {
            Some(v) => reported_path(&home, v, other_default),
            None => other_default,
        };
        if codex {
            folders.codex = own;
            folders.claude = other;
        } else {
            folders.claude = own;
            folders.codex = other;
        }
        if let Some(v) = rep.gemini.as_ref().filter(|_| reports_apply) {
            folders.gemini = reported_path(&home, v, folders.gemini.clone());
        }
        let (root, key, project, root_id) = match repo {
            Some(r) => {
                if crate::sandbox::call_deadline().is_some_and(|d| Instant::now() >= d) {
                    return Err(slots::ScanTimedOut.into());
                }
                let start = expand(&home, r);
                let root = spawn_blocking_held(move || slots::git_root(&start)).await?;
                match self.own_checkout_project(&thread, &root).await {
                    Some((p, real, id)) => {
                        let key = format!("repo:{}|project:{p}", real.display());
                        (real, key, Some(p), Some(id))
                    }
                    None => {
                        let key = format!("repo:{}", root.display());
                        (root, key, None, None)
                    }
                }
            }
            None => {
                let project = thread["projectId"].as_str().map(String::from);
                let Some(project) = project else {
                    bail!("pass {{ repo }}: there is no caller thread whose project names the repository");
                };
                let Some(root) = self.project_root(&project).await else {
                    bail!("T3 has no workspace root for project {project}; pass {{ repo }}");
                };
                (root, format!("project:{project}"), Some(project), None)
            }
        };
        Ok(Ctx {
            folders,
            root,
            key,
            project,
            root_id,
            instance,
            driver,
            model,
            caller_driver,
            folder_source,
            warnings,
        })
    }

    pub async fn resolve_slots(&self, ctx: &Ctx, listed: &[String]) -> Result<Resolved> {
        self.resolve_slots_with(ctx, listed, |folders, root, listed, deadline| {
            slots::Snapshot::capture_before(folders, root, listed, deadline)
        })
        .await
    }

    async fn resolve_slots_with<F>(&self, ctx: &Ctx, listed: &[String], capture: F) -> Result<Resolved>
    where
        F: FnOnce(
                &Folders,
                &Path,
                &[String],
                Option<Instant>,
            ) -> std::result::Result<slots::Snapshot, slots::ScanTimedOut>
            + Send
            + 'static,
    {
        let deadline = crate::sandbox::call_deadline();
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(slots::ScanTimedOut.into());
        }
        let skill_tool = slots::has_skill_tool(ctx.driver.as_deref());
        let folders = ctx.folders.clone();
        let root = ctx.root.clone();
        let listed = listed.to_vec();
        let key = format!("{}|{}", ctx.key, ctx.instance.as_deref().unwrap_or("-"));
        let project = ctx.project.clone();
        let root_id = ctx.root_id;
        let store = self.store.clone();
        let at = self.now();
        let r = spawn_blocking_held(move || -> Result<Resolved> {
            let moved = || root_id.is_some_and(|id| dir_id(&root) != Some(id));
            if moved() {
                bail!(
                    "{} changed after it was matched to project {}; call again",
                    root.display(),
                    project.as_deref().unwrap_or("-")
                );
            }
            let snap = capture(&folders, &root, &listed, deadline)?;
            if moved() {
                bail!("{} changed while its slots were read; call again", root.display());
            }
            let snap = snap.for_project(project.as_deref());
            if !listed.is_empty() {
                return Ok(snap.build());
            }
            if let Some((stored, data)) = store.slot_resolution(&key)?
                && stored == snap.fingerprint
                && let Ok(r) = serde_json::from_value::<Resolved>(data)
            {
                return Ok(r);
            }
            let r = snap.build();
            store.slot_resolution_set(&key, &snap.fingerprint, &serde_json::to_value(&r)?, &at)?;
            Ok(r)
        })
        .await??;
        Ok(if skill_tool { r } else { r.without_skill_tool() })
    }

    pub(crate) async fn resolve_project_slots_with_user_config(
        &self,
        workspace_root: &str,
        project: Option<&str>,
        config_path: PathBuf,
        config_raw: std::result::Result<Option<Vec<u8>>, String>,
    ) -> Result<(Resolved, Option<String>)> {
        let ctx = self.slot_ctx(None, &Reported::default(), Some(workspace_root), None).await?;
        let skill_tool = slots::has_skill_tool(ctx.driver.as_deref());
        let folders = ctx.folders.clone();
        let root = ctx.root.clone();
        let project = project.filter(|p| !p.is_empty()).map(String::from);
        let scope = project.as_deref().map(|p| format!("|project:{p}")).unwrap_or_default();
        let key = format!("{}{scope}|{}", ctx.key, ctx.instance.as_deref().unwrap_or("-"));
        let store = self.store.clone();
        let at = self.now();
        let (r, origin) = spawn_blocking_held(move || -> Result<(Resolved, Option<String>)> {
            let origin = slots::origin_repo(&root);
            let snap = slots::Snapshot::capture_with_user_config(
                &folders,
                &root,
                &[],
                config_path,
                config_raw,
                origin.clone(),
            )
            .for_project(project.as_deref());
            if let Some((stored, data)) = store.slot_resolution(&key)?
                && stored == snap.fingerprint
                && let Ok(r) = serde_json::from_value::<Resolved>(data)
            {
                return Ok((r, origin));
            }
            let r = snap.build();
            store.slot_resolution_set(&key, &snap.fingerprint, &serde_json::to_value(&r)?, &at)?;
            Ok((r, origin))
        })
        .await??;
        let r = if skill_tool { r } else { r.without_skill_tool() };
        Ok((r, origin))
    }

    pub(crate) async fn resolve_project_slots(
        &self,
        workspace_root: Option<&str>,
        project: Option<&str>,
    ) -> Result<Resolved> {
        match workspace_root.filter(|r| !r.trim().is_empty()) {
            Some(r) => {
                let mut ctx = self.slot_ctx(None, &Reported::default(), Some(r), None).await?;
                if let Some(p) = project.filter(|p| !p.is_empty()) {
                    ctx.key = format!("{}|project:{p}", ctx.key);
                    ctx.project = Some(p.to_string());
                }
                self.resolve_slots(&ctx, &[]).await
            }
            None => {
                let folders = self.base_folders()?;
                let project = project.map(String::from);
                Ok(spawn_blocking_held(move || Resolved::build_user_for_project(&folders, project.as_deref())).await?)
            }
        }
    }

    pub(crate) async fn caps_for_spec(
        &self,
        spec: Option<&serde_json::Map<String, Value>>,
        exact_instance: bool,
    ) -> Caps {
        self.caps_for_spec_with(spec, exact_instance, false).await
    }

    pub(crate) async fn caps_for_spec_with(
        &self,
        spec: Option<&serde_json::Map<String, Value>>,
        exact_instance: bool,
        driver_only: bool,
    ) -> Caps {
        self.read_spec_caps(spec, exact_instance, driver_only, false).await
    }

    async fn read_spec_caps(
        &self,
        spec: Option<&serde_json::Map<String, Value>>,
        exact_instance: bool,
        driver_only: bool,
        require_search: bool,
    ) -> Caps {
        let mut base = match self.capabilities(None).await {
            Ok(c) => c,
            Err(e) => return Caps::Failed(e.to_string()),
        };
        let scoped = |caps: &Value| -> Value {
            let Some(id) =
                exact_instance.then(|| spec.and_then(|s| s.get("provider")).and_then(Value::as_str)).flatten()
            else {
                return caps.clone();
            };
            let providers: Vec<Value> = caps["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["providerInstanceId"].as_str() == Some(id))
                .cloned()
                .collect();
            json!({"providers": providers})
        };
        let check = scoped(&base);
        let search = match spec {
            None => slots::default_model_needs_search(&check).then(|| slots::DEFAULT_MODEL.to_string()),
            Some(s) if s.contains_key("pool") => None,
            Some(s) => s
                .get("model")
                .and_then(Value::as_str)
                .filter(|_| {
                    if driver_only {
                        slots::model_needs_search_for_driver(s, &check)
                    } else {
                        slots::model_needs_search(s, &check)
                    }
                })
                .map(String::from),
        };
        if let Some(model) = search {
            match self.capabilities(Some(&model)).await {
                Ok(extra) => slots::merge_caps(&mut base, &extra),
                Err(e) if require_search => return Caps::Failed(e.to_string()),
                Err(_) => {}
            }
        }
        Caps::Got(scoped(&base))
    }

    pub(crate) async fn caps_for(&self, r: &Resolved) -> Caps {
        self.caps_for_specs(&r.checked_specs()).await
    }

    pub(crate) async fn caps_for_specs(&self, specs: &[Option<serde_json::Map<String, Value>>]) -> Caps {
        let tagged: Vec<(Option<serde_json::Map<String, Value>>, bool)> =
            specs.iter().cloned().map(|s| (s, false)).collect();
        self.caps_for_specs_with(&tagged).await
    }

    pub(crate) async fn caps_for_specs_with(&self, specs: &[(Option<serde_json::Map<String, Value>>, bool)]) -> Caps {
        let mut base = match self.capabilities(None).await {
            Ok(c) => c,
            Err(e) => return Caps::Failed(e.to_string()),
        };
        let raw: Vec<Option<serde_json::Map<String, Value>>> = specs.iter().map(|(s, _)| s.clone()).collect();
        let searches = slots::model_searches(&raw);
        if !searches.is_empty() {
            let needs_search = |caps: &Value, model: &str| {
                specs.iter().any(|(spec, driver_only)| match spec {
                    None => model == slots::DEFAULT_MODEL && slots::default_model_needs_search(caps),
                    Some(s) if s.contains_key("pool") => false,
                    Some(s) => {
                        s.get("model").and_then(Value::as_str) == Some(model)
                            && if *driver_only {
                                slots::model_needs_search_for_driver(s, caps)
                            } else {
                                slots::model_needs_search(s, caps)
                            }
                    }
                })
            };
            for model in searches {
                if needs_search(&base, &model)
                    && let Ok(extra) = self.capabilities(Some(&model)).await
                {
                    slots::merge_caps(&mut base, &extra);
                }
            }
        }
        Caps::Got(base)
    }

    async fn pool_sides(&self, name: &str, caps: &Caps, searched: &mut Searches) -> Option<Vec<Side>> {
        let pool = self.config().pools.get(name).cloned()?;
        let mut sides = Vec::new();
        for m in &pool.members {
            let unready = match caps {
                Caps::Got(c) => self.member_unready(&pool, m, c, searched).await,
                _ => None,
            };
            let held = match caps {
                Caps::Got(c) => Some(c),
                _ => None,
            };
            let listed = held.and_then(|c| slots::instance_driver(c, &m.instance_id)).filter(|d| !d.is_empty());
            let driver = match pool.driver.clone().filter(|_| !pool.mixed).or(listed) {
                Some(d) => Some(d),
                None => self.driver_of(&m.instance_id).await,
            };
            sides.push(Side {
                family: model_family(pool.model_of(m)).map(String::from),
                drivers: driver.into_iter().collect(),
                unready,
            });
        }
        Some(sides)
    }

    async fn member_unready(
        &self,
        pool: &PoolConfig,
        m: &PoolMember,
        caps: &Value,
        searched: &mut Searches,
    ) -> Option<String> {
        let id = m.instance_id.as_str();
        let why = match provider_in(caps, id) {
            None => return Some(format!("{id} is not a T3 provider instance")),
            Some(p) if slots::provider_disabled(p) => {
                let disabled = slots::provider_disabled_constraints(p);
                return Some(format!("{id} is disabled ({})", disabled.join("; ")));
            }
            Some(p) => match pools::member_unready(pool, m, p)? {
                (why, false) => return Some(format!("{id} {why}")),
                (why, true) => why,
            },
        };
        let model = pool.model_of(m).to_string();
        if !searched.contains_key(&model) {
            let mut found = self.capabilities(Some(&model)).await;
            if found.is_err() {
                found = self.capabilities_fresh(Some(&model)).await;
            }
            searched.insert(model.clone(), found.map_err(|e| format!("{e:#}")));
        }
        match &searched[&model] {
            Ok(found) => match provider_in(found, id) {
                Some(p) => pools::member_unready(pool, m, p).map(|(why, _)| format!("{id} {why}")),
                None => Some(format!("{id} {why}")),
            },
            Err(e) => Some(format!("{id}: T3 did not answer a search for {model}: {e}")),
        }
    }

    pub(crate) async fn pool_bases(&self, names: &BTreeSet<String>) -> PoolBases {
        self.pool_bases_sides(names).await.0
    }

    async fn pool_bases_sides(&self, names: &BTreeSet<String>) -> (PoolBases, BTreeMap<String, Vec<Side>>) {
        let mut base = PoolBases::new();
        let mut sides = BTreeMap::new();
        for name in names {
            if !self.config().pools.contains_key(name) {
                base.insert(name.clone(), None);
                continue;
            }
            let can = match self.plan_sides(name, &[], &[], &[]).await {
                Ok(s) => {
                    sides.insert(name.clone(), s);
                    Ok(())
                }
                Err(e) => Err((format!("{e:#}"), pools::refused(&e))),
            };
            base.insert(name.clone(), Some(can));
        }
        (base, sides)
    }

    pub(crate) async fn settle_slot(&self, slot: &ModelSlot) -> std::result::Result<ModelSlot, String> {
        self.settle_slot_with(slot, None).await
    }

    pub(crate) async fn settle_slot_with(
        &self,
        slot: &ModelSlot,
        effort: Option<&str>,
    ) -> std::result::Result<ModelSlot, String> {
        self.settle_slot_why(slot, effort).await.map(|(settled, _)| settled)
    }

    pub(crate) async fn settle_slot_why(
        &self,
        slot: &ModelSlot,
        effort: Option<&str>,
    ) -> std::result::Result<(ModelSlot, Option<String>), String> {
        let Some(chain) = &slot.chain else { return Ok((slot.clone(), None)) };
        let config = self.config();
        let mut chain = chain.clone();
        let mut rejected = BTreeMap::new();
        let mut checks = BTreeMap::new();
        if let Some(effort) = effort {
            for (i, spec) in chain.iter_mut().enumerate() {
                let Some(p) = spec.get("pool").and_then(Value::as_str).map(String::from) else {
                    spec.insert("effort".into(), json!(effort));
                    continue;
                };
                match config.pools.get(&p) {
                    Some(c) if c.mixed => {
                        rejected.insert(i, format!("pool {p} is a mixed pool, which takes no effort {effort}"));
                    }
                    Some(c) if c.effort.as_deref() != Some(effort) => {
                        let mut m = serde_json::Map::new();
                        m.insert("model".into(), json!(c.model.clone().unwrap_or_default()));
                        if let Some(d) = &c.driver {
                            m.insert("provider".into(), json!(d));
                        }
                        m.insert("effort".into(), json!(effort));
                        checks.insert(p, m);
                    }
                    _ => {}
                }
            }
        }
        let slot = ModelSlot { chain: Some(chain.clone()), ..slot.clone() };
        let specs: Vec<Option<serde_json::Map<String, Value>>> = chain.iter().cloned().map(Some).collect();
        let mut caps = self.caps_for_specs(&specs).await;
        if let Caps::Got(base) = &mut caps {
            for m in checks.values() {
                if slots::model_needs_search_for_driver(m, base)
                    && let Some(model) = m.get("model").and_then(Value::as_str)
                    && let Ok(extra) = self.capabilities(Some(model)).await
                {
                    slots::merge_caps(base, &extra);
                }
            }
        }
        let names = chain.iter().filter_map(|s| s.get("pool").and_then(Value::as_str)).map(String::from).collect();
        let mut base = self.pool_bases(&names).await;
        for (p, m) in &checks {
            let why = match caps.get() {
                Some(c) => slots::check_model_for_driver(m, c),
                None => Some(format!("unverified: {}", caps.why())),
            };
            let can = match why {
                None => Ok(()),
                Some(why) => Err((format!("pool {p} launches its model at effort {}: {why}", m["effort"]), true)),
            };
            base.insert(p.clone(), Some(can));
        }
        let mut entry = slots::model_entry(&slot, &caps);
        require_caps(&mut entry, &caps);
        let exact = slot.role == "ticket";
        for (i, c) in entry["chain"].as_array_mut().into_iter().flatten().enumerate() {
            if let Some(why) = rejected.get(&i) {
                c["problem"] = json!(why);
            }
            if !c["problem"].is_null() {
                continue;
            }
            if let Some(pool) = c["spec"]["pool"].as_str() {
                if matches!(base.get(pool), Some(Some(Ok(())))) {
                    break;
                }
                continue;
            }
            let Some(spec) = c["spec"].as_object().cloned() else { continue };
            let Some(id) = spec.get("provider").and_then(Value::as_str).map(String::from).filter(|_| exact) else {
                break;
            };
            let problem = match self.caps_for_spec(Some(&spec), true).await {
                Caps::Got(found) => slots::check_model(&spec, &found),
                other => Some(format!("unverified: {}", other.why())),
            };
            match problem {
                Some(problem) => c["problem"] = json!(format!("{problem}; a launch runs only on instance {id}")),
                None => break,
            }
        }
        slots::choose_reviewer(&mut entry, &Caller::default(), &caps, &|pool, _| launch_look(&base, pool));
        match entry["chosen"].as_u64().and_then(|i| chain.get(i as usize)) {
            Some(spec) => Ok((
                ModelSlot { spec: Some(spec.clone()), chain: None, ..slot.clone() },
                entry["reason"].as_str().filter(|r| r.contains("skipped")).map(String::from),
            )),
            None => Err(entry["problem"].as_str().unwrap_or("no list entry can run").to_string()),
        }
    }

    pub(crate) async fn choose_reviewers(&self, thread: &Caller, eff: &mut Value, caps: &Caps, launch: &[&str]) {
        self.choose_reviewers_needing(thread, eff, caps, launch, &[]).await;
    }

    async fn choose_reviewers_needing(
        &self,
        thread: &Caller,
        eff: &mut Value,
        caps: &Caps,
        launch: &[&str],
        needs: &[String],
    ) -> ReviewerProbes {
        let chained = |models: &Value, role: &str| models[role]["chain"].is_array();
        let has_chain = |models: &Value| chained(models, slots::REVIEWER_ROLE) || thread.known() || thread.explicit;
        let pools_of = |entry: &Value| -> Vec<String> {
            let chain = entry["chain"].as_array().into_iter().flatten().map(|c| &c["spec"]);
            chain.chain([&entry["spec"]]).filter_map(|s| s["pool"].as_str()).map(String::from).collect()
        };
        let mut names = BTreeSet::new();
        {
            let mut all: Vec<&Value> = vec![&eff["models"]];
            all.extend(eff["profiles"].as_array().into_iter().flatten().map(|p| &p["models"]));
            for models in all {
                for role in launch.iter().copied().filter(|r| chained(models, r)) {
                    names.extend(pools_of(&models[role]));
                }
                if has_chain(models) {
                    names.extend(pools_of(&models[slots::REVIEWER_ROLE]));
                }
            }
        }
        let (base, unhinted) = self.pool_bases_sides(&names).await;
        let settle = |models: &mut Value| {
            for role in launch.iter().copied().filter(|r| *r != slots::REVIEWER_ROLE) {
                if chained(models, role) {
                    require_caps(&mut models[role], caps);
                    slots::choose_reviewer(&mut models[role], &Caller::default(), caps, &|pool, _| {
                        launch_look(&base, pool)
                    });
                }
            }
        };
        settle(&mut eff["models"]);
        for p in eff["profiles"].as_array_mut().into_iter().flatten() {
            settle(&mut p["models"]);
        }
        let mut sets: Vec<&Value> = vec![&eff["models"]];
        sets.extend(eff["profiles"].as_array().into_iter().flatten().map(|p| &p["models"]));
        sets.retain(|m| has_chain(m));
        if sets.is_empty() {
            return ReviewerProbes { unhinted, looks: BTreeMap::new() };
        }
        let mut callers: Vec<Caller> = Vec::new();
        let mut reviewer_pools = BTreeSet::new();
        let mut searched = Searches::new();
        for models in &sets {
            let worker_pool =
                match models["worker"]["spec"]["pool"].as_str().filter(|_| chained(models, slots::REVIEWER_ROLE)) {
                    Some(p) => self.pool_sides(p, caps, &mut searched).await,
                    None => None,
                };
            callers.push(Caller::worker(models, caps, worker_pool.as_deref()));
            reviewer_pools.extend(pools_of(&models[slots::REVIEWER_ROLE]));
        }
        let mut looks: BTreeMap<LookKey, PoolLook> = BTreeMap::new();
        for name in &reviewer_pools {
            if !matches!(base.get(name), Some(Some(Ok(()) | Err((_, false))))) {
                continue;
            }
            for c in callers.iter().chain([thread]).filter(|c| c.known()) {
                let key = look_key(name, c);
                if let std::collections::btree_map::Entry::Vacant(slot) = looks.entry(key) {
                    let probe = match self.plan_sides(name, &c.drivers, &c.families, needs).await {
                        Ok(sides) => {
                            let verified = sides.iter().any(|s| slots::is_unlike(s, c));
                            PoolLook::Ready { unlike: true, verified }
                        }
                        Err(e) if pools::refused(&e) => PoolLook::Ready { unlike: false, verified: false },
                        Err(_) => PoolLook::Inconclusive,
                    };
                    slot.insert(probe);
                }
            }
        }
        let lone_look = |pool: &str, c: &Caller| match base.get(pool) {
            None | Some(None) => PoolLook::Missing,
            Some(Some(Err((why, true)))) => PoolLook::Unrunnable(why.clone()),
            Some(Some(Ok(()) | Err((_, false)))) if !c.known() => PoolLook::Ready { unlike: true, verified: true },
            Some(Some(Ok(()) | Err((_, false)))) => {
                looks.get(&look_key(pool, c)).cloned().unwrap_or(PoolLook::Inconclusive)
            }
        };
        let chain_look = |pool: &str, c: &Caller| match base.get(pool) {
            None | Some(None) => PoolLook::Missing,
            Some(Some(Err((why, _)))) => PoolLook::Unrunnable(why.clone()),
            Some(Some(Ok(()))) if !c.known() => PoolLook::Ready { unlike: true, verified: true },
            Some(Some(Ok(()))) => looks.get(&look_key(pool, c)).cloned().unwrap_or(PoolLook::Inconclusive),
        };
        let mut workers = callers.into_iter();
        let mut choose = |models: &mut Value| {
            if !has_chain(models) {
                return;
            }
            let worker = workers.next().unwrap_or_default();
            let entry = &mut models[slots::REVIEWER_ROLE];
            if !entry["chain"].is_array() {
                slots::judge_reviewer(entry, thread, caps, &lone_look);
                return;
            }
            let who = if thread.known() || thread.explicit { thread } else { &worker };
            let mut against_worker = entry.clone();
            slots::choose_reviewer(&mut against_worker, &worker, caps, &chain_look);
            slots::choose_reviewer(entry, who, caps, &chain_look);
            entry["workerWarning"] = against_worker.get("warning").cloned().unwrap_or(Value::Null);
        };
        choose(&mut eff["models"]);
        for p in eff["profiles"].as_array_mut().into_iter().flatten() {
            choose(&mut p["models"]);
        }
        ReviewerProbes { unhinted, looks }
    }

    pub(crate) async fn role_needs(
        &self,
        caller: &Caller,
        v: &Value,
        unchosen: &Value,
        caps: &Caps,
    ) -> BTreeMap<String, Value> {
        let tagger = Tagger::new(&self.config());
        let mut settled: BTreeMap<(String, Vec<String>), Value> = BTreeMap::new();
        let mut ready = BTreeMap::new();
        let mut out = BTreeMap::new();
        for role in v["roles"].as_array().into_iter().flatten() {
            let (Some(name), Some(key)) = (role["role"].as_str(), slots::role_needs_key(role)) else { continue };
            if !slots::through_side(role) {
                continue;
            }
            if !settled.contains_key(&key) {
                let (side, needs) = &key;
                let mut one = json!({"models": unchosen.clone()});
                capabilities::mark_needs(&mut one["models"][side], side, needs, &tagger);
                self.mark_ready_needs(&mut one["models"][side], needs, &mut ready).await;
                let reviewing = if side == slots::REVIEWER_ROLE { needs.as_slice() } else { &[] };
                self.choose_reviewers_needing(caller, &mut one, caps, LAUNCH_ROLES, reviewing).await;
                let mut entry = one["models"][side].take();
                capabilities::settle_needs(&mut entry, needs);
                settled.insert(key.clone(), entry);
            }
            out.insert(name.to_string(), settled[&key].clone());
        }
        out
    }

    async fn mark_ready_needs(
        &self,
        entry: &mut Value,
        needs: &[String],
        seen: &mut BTreeMap<(String, Vec<String>), Option<String>>,
    ) {
        for pool in capabilities::open_pools(entry) {
            self.probe_needs(&pool, needs, seen).await;
        }
        capabilities::mark_unready(entry, needs, &|pool| {
            seen.get(&(pool.to_string(), needs.to_vec())).cloned().flatten()
        });
    }

    async fn probe_needs(
        &self,
        pool: &str,
        needs: &[String],
        seen: &mut BTreeMap<(String, Vec<String>), Option<String>>,
    ) {
        let key = (pool.to_string(), needs.to_vec());
        if seen.contains_key(&key) {
            return;
        }
        let why = match self.could_pick_with(pool, &[], &[], needs).await {
            Err(e) if pools::refused(&e) => Some(format!("{e:#}")),
            _ => None,
        };
        seen.insert(key, why);
    }

    pub(crate) async fn role_looks(&self, r: &Resolved, only: Option<&Value>) -> slots::RoleLooks {
        let names = r.role_pools(only);
        let base = self.pool_bases(&names).await;
        let mut failures = BTreeMap::new();
        for (pool, needs) in r.role_pool_needs(only) {
            if matches!(base.get(&pool), Some(Some(Ok(()))))
                && let Err(e) = self.could_pick_with(&pool, &[], &[], &needs).await
            {
                let why = format!("{e:#}");
                let failure = if pools::refused(&e) {
                    slots::RolePoolFailure::Unmet(why)
                } else {
                    slots::RolePoolFailure::Unavailable(why)
                };
                failures.insert((pool, needs), failure);
            }
        }
        let pools = names.into_iter().map(|name| (name.clone(), launch_look(&base, &name))).collect();
        slots::RoleLooks { pools, failures }
    }

    async fn pool_has_runnable_other_driver(&self, pool: &str, driver: &str) -> bool {
        let mixed = self.config().pools.get(pool).is_some_and(|p| p.mixed);
        if !mixed {
            return false;
        }
        self.plan_sides(pool, &[driver.to_string()], &[], &[])
            .await
            .is_ok_and(|sides| sides.iter().any(|s| s.drivers.iter().any(|d| !d.is_empty() && d != driver)))
    }

    pub(crate) async fn check_worker_launch(&self, target: &crate::wf::JoinTarget, selection: &Value) -> Result<()> {
        let pending =
            self.store.pending_all()?.into_iter().find(|p| p.parent == target.parent && p.label == target.label);
        let Some(p) = pending.filter(|p| p.role == "worker") else {
            if target.worker
                && target.launch_id.is_some()
                && self.store.link_get(&target.parent)?.is_some_and(|l| l.parent == crate::board::BOARD)
            {
                bail!("worker reservation missing; request a fresh brief");
            }
            return Ok(());
        };
        if let Some(binding) = p.launch.worker_parent_binding
            && (p.launch_id != target.launch_id
                || self.store.link_get(&target.parent)?.is_none_or(|l| l.closed || l.binding != binding))
        {
            bail!("the ticket or worker reservation changed; request a fresh brief");
        }
        let worker = self.ticket_models(&target.parent).await?.worker;
        if worker.inherits() {
            return Ok(());
        }
        let selection = normalize_selection(selection);
        if let Some(why) = self.launch_selection_problem("worker", &worker, &selection).await? {
            bail!("{why}");
        }
        Ok(())
    }

    pub(crate) async fn launch_selection_problem(
        &self,
        role: &str,
        choice: &LaunchModel,
        selection: &Value,
    ) -> Result<Option<String>> {
        let matches = match choice {
            LaunchModel::Inherit => true,
            LaunchModel::Pool { pool } => self.pool_accepts_selection(pool, selection).await?,
            LaunchModel::Model { .. } => {
                let (entry, caps) = self.launch_entry_with_caps(role, choice).await;
                if let Caps::Failed(why) = caps {
                    bail!("{role} model unavailable: {}", self.t3.redact(why));
                }
                if let Some(why) = entry["problem"].as_str() {
                    return Ok(Some(format!("{role} model unavailable: {why}")));
                }
                entry["modelSelection"] == *selection
            }
        };
        Ok((!matches).then(|| format!("{role} modelSelection must match this ticket's launch override")))
    }

    pub(crate) async fn launch_model_entry(&self, role: &str, choice: &LaunchModel) -> Value {
        self.launch_entry_with_caps(role, choice).await.0
    }

    pub(crate) fn launch_problem(&self, provider: &Value) -> Option<String> {
        pools::provider_constraint(provider).map(|why| self.t3.redact(why))
    }

    async fn launch_entry_with_caps(&self, role: &str, choice: &LaunchModel) -> (Value, Caps) {
        let mut spec = json!(choice);
        spec.as_object_mut().unwrap().remove("mode");
        let slot = ModelSlot::from_value(role.into(), &spec, "launch".into());
        let caps = match choice {
            LaunchModel::Pool { .. } => Caps::Unchecked,
            _ => self.read_spec_caps(slot.spec.as_ref(), true, false, true).await,
        };
        let mut entry = slots::model_entry(&slot, &caps);
        if let LaunchModel::Pool { pool } = choice
            && let Err(e) = self.could_pick_with(pool, &[], &[], &[]).await
        {
            entry["problem"] = json!(self.t3.redact(format!("{e:#}")));
        }
        if let Caps::Failed(why) = &caps {
            entry["problem"] = json!(self.t3.redact(format!("T3 capabilities unreachable: {why}")));
        }
        let selection = model_selection(&entry, None, &caps);
        if let LaunchModel::Model { provider, .. } = choice {
            if let Some(p) = caps.get().and_then(|c| slots::provider_by_id(c, provider))
                && let Some(why) = self.launch_problem(p)
            {
                entry["problem"] = json!(why);
            } else if !entry["problem"].is_string() && selection["instanceId"] != *provider {
                entry["problem"] = json!(format!("T3 does not offer this model on {provider}"));
            }
        }
        entry["modelSelection"] = if entry["problem"].is_string() { Value::Null } else { selection };
        (entry, caps)
    }

    async fn linked_profile(&self, caller: Option<&str>) -> Option<(String, &'static str)> {
        let own = self.store.link_get(caller?).ok().flatten().filter(|l| !l.closed)?;
        if let Some(p) = own.profile {
            return Some((p, "link"));
        }
        let parent = self.store.link_get(&own.parent).ok().flatten()?;
        parent.profile.map(|p| (p, "parent"))
    }

    pub(crate) async fn active_profile(
        &self,
        method: &str,
        caller: Option<&str>,
        r: &Resolved,
        profile: Option<&str>,
        files: Option<&[String]>,
        warnings: &mut Vec<String>,
    ) -> Result<Option<slots::ActiveProfile>> {
        let linked = if profile.is_some() { None } else { self.linked_profile(caller).await };
        let linked = linked.as_ref().map(|(name, source)| (name.as_str(), *source));
        slots::select_profile(r, profile, linked, files, warnings).map_err(|e| anyhow!("wf.{method}: {e}"))
    }

    pub async fn slot_call(&self, method: &str, caller: Option<&str>, rep: &Reported, args: Value) -> Result<Value> {
        Box::pin(pools::with_caps_memo(self.slot_call_in(method, caller, rep, args))).await
    }

    async fn slot_call_in(&self, method: &str, caller: Option<&str>, rep: &Reported, args: Value) -> Result<Value> {
        match method {
            "slots" => {
                let a: Where = parse(method, args)?;
                let ctx = self.slot_ctx(caller, rep, a.repo.as_deref(), a.instance.as_deref()).await?;
                let r = self.resolve_slots(&ctx, &a.skills.unwrap_or_default()).await?;
                let mut warnings = ctx.warnings.clone();
                let active = self
                    .active_profile(method, caller, &r, a.profile.as_deref(), a.files.as_deref(), &mut warnings)
                    .await?;
                let caps = self.caps_for_specs_with(&r.role_checked_specs(None)).await;
                let tagger = Tagger::new(&self.config());
                let look = self.role_looks(&r, None).await;
                let mut v = r.all_listing(&caps, active.as_ref(), Some(&look), &tagger);
                let unchosen = v["models"].clone();
                self.choose_reviewers(&ctx.caller(), &mut v, &caps, LAUNCH_ROLES).await;
                let entries = self.role_needs(&ctx.caller(), &v, &unchosen, &caps).await;
                slots::refresh_roles_with(&mut v, &entries);
                slots::profile_needs(&mut v, &tagger);
                warnings.extend(reviewer_warnings(&v));
                warnings.extend(r.role_warnings.iter().cloned());
                v["problems"] = json!(r.problems());
                v["context"] = ctx.view();
                v["warnings"] = json!(warnings);
                Ok(v)
            }
            "slot" => {
                let a: SlotArgs = parse(method, args)?;
                let is_role = a.name == ROLE_SLOT;
                if !slots::SLOTS.contains(&a.name.as_str()) && !is_role {
                    bail!("wf.slot: no slot {:?}; slots are {}, {ROLE_SLOT}", a.name, slots::SLOTS.join(", "));
                }
                match (is_role, a.role.as_deref().map(str::trim)) {
                    (true, None | Some("")) => bail!("wf.slot: the {ROLE_SLOT} slot needs {{ role }}, a role name"),
                    (false, Some(_)) => bail!("wf.slot: role is only supported for the {ROLE_SLOT} slot"),
                    _ => {}
                }
                if a.files.is_some() && !FILE_SLOTS.contains(&a.name.as_str()) {
                    bail!("wf.slot: files is only supported for the {} slots", FILE_SLOTS.join(", "));
                }
                let profiled = PROFILE_SLOTS.contains(&a.name.as_str());
                if a.profile.is_some() && !profiled {
                    bail!("wf.slot: profile is only supported for the {} slots", PROFILE_SLOTS.join(", "));
                }
                if (a.avoid_families.is_some() || a.avoid_drivers.is_some())
                    && !matches!(a.name.as_str(), "review" | "models")
                {
                    bail!("wf.slot: avoidFamilies and avoidDrivers are only supported for the review and models slots");
                }
                let ctx = self.slot_ctx(caller, rep, a.repo.as_deref(), a.instance.as_deref()).await?;
                let r = self.resolve_slots(&ctx, &a.skills.unwrap_or_default()).await?;
                let mut warnings = ctx.warnings.clone();
                let active = if profiled {
                    self.active_profile(method, caller, &r, a.profile.as_deref(), a.files.as_deref(), &mut warnings)
                        .await?
                } else {
                    None
                };
                let view = active.as_ref().and_then(|p| r.with_profile(&p.name)).unwrap_or_else(|| r.clone());
                let role = if is_role {
                    let want = a.role.as_deref().unwrap_or_default().trim();
                    let catalog = json!({"roles": view.roles});
                    let Some(role) = slots::find_role(&catalog, want) else {
                        let names = slots::role_names(&catalog);
                        let problems = r.problems();
                        let known = if !names.is_empty() {
                            format!("roles are {}", names.join(", "))
                        } else if problems.is_empty() {
                            format!("{} declares no roles", slots::REPO_CONFIG_FILE)
                        } else {
                            format!("no catalog loaded; config problems: {}", problems.join("; "))
                        };
                        bail!("wf.slot: no role {want:?}; {known}");
                    };
                    Some(role.clone())
                } else {
                    None
                };
                let caps = match a.name.as_str() {
                    "models" => self.caps_for(&view).await,
                    ROLE_SLOT => self.caps_for_specs_with(&view.role_checked_specs(role.as_ref())).await,
                    "review" => match view.models.iter().find(|m| m.role == slots::REVIEWER_ROLE) {
                        Some(m) if m.chain.is_some() => self.caps_for(&view).await,
                        Some(m) if m.spec.as_ref().is_some_and(|s| s.contains_key("model")) => {
                            self.caps_for_spec(m.spec.as_ref(), false).await
                        }
                        _ => Caps::Unchecked,
                    },
                    _ => Caps::Unchecked,
                };
                let mut eff = view.base_json(&caps);
                if let Some((side, needs)) = role.as_ref().and_then(slots::role_needs_key) {
                    let tagger = Tagger::new(&self.config());
                    capabilities::mark_needs(&mut eff["models"][&side], &side, &needs, &tagger);
                    self.mark_ready_needs(&mut eff["models"][&side], &needs, &mut BTreeMap::new()).await;
                }
                let thread_id = caller;
                let caller = ctx.caller().avoiding(a.avoid_families, a.avoid_drivers);
                let reviewer_chained = view.models.iter().any(|m| m.role == slots::REVIEWER_ROLE && m.chain.is_some());
                let launch = match (a.name.as_str(), reviewer_chained) {
                    ("models" | ROLE_SLOT, _) => LAUNCH_ROLES,
                    (_, true) => REVIEW_LAUNCH_ROLES,
                    _ => &[],
                };
                let mut probes = ReviewerProbes::default();
                if matches!(a.name.as_str(), "review" | "models" | ROLE_SLOT) {
                    let reviewing = role
                        .as_ref()
                        .and_then(slots::role_needs_key)
                        .filter(|(side, _)| side == slots::REVIEWER_ROLE)
                        .map(|(_, needs)| needs)
                        .unwrap_or_default();
                    probes = self.choose_reviewers_needing(&caller, &mut eff, &caps, launch, &reviewing).await;
                    let reviewer = &mut eff["models"][slots::REVIEWER_ROLE];
                    if a.instance.is_some()
                        && !caller.explicit
                        && !reviewer["chain"].is_array()
                        && let Some(o) = reviewer.as_object_mut()
                    {
                        for k in ["avoidFamily", "avoidFamilies", "avoidDriver", "avoidDrivers"] {
                            o.remove(k);
                        }
                        if caller.known()
                            && o.get("warning").is_none_or(Value::is_null)
                            && let Some(pool) = o.get("spec").and_then(|s| s["pool"].as_str()).map(String::from)
                            && self.config().pools.contains_key(&pool)
                        {
                            let unhinted = if reviewing.is_empty() {
                                probes.unhinted.get(&pool).cloned()
                            } else {
                                self.plan_sides(&pool, &[], &[], &reviewing).await.ok()
                            };
                            match unhinted {
                                Some(sides) => {
                                    if let Some(w) = unhinted_pool_warning(&pool, &sides, &caller, true) {
                                        o.insert("warning".into(), json!(w));
                                    }
                                }
                                None => {
                                    o.insert(
                                        "warning".into(),
                                        json!(format!(
                                            "could not verify what pool {pool} will pick without avoid hints, \
                                             so the review may not be independent"
                                        )),
                                    );
                                }
                            }
                        }
                    }
                }
                let files = if a.name == "delivery" { a.files.as_deref() } else { None };
                let mut out = slot_view(&a.name, &eff, ctx.instance.as_deref(), &caps, files, &view.models);
                let worker_role = role.as_ref().filter(|r| slots::role_side(r) == "worker");
                if (a.name == "models" || worker_role.is_some())
                    && let Some(thread) = thread_id
                {
                    let models = self.ticket_models(thread).await?;
                    for (side, choice) in [("ticket", models.ticket), ("worker", models.worker)] {
                        if choice.inherits() || (side == "ticket" && worker_role.is_some()) {
                            continue;
                        }
                        let mut entry = self.launch_model_entry(side, &choice).await;
                        if let Some((_, needs)) = worker_role.and_then(slots::role_needs_key) {
                            capabilities::mark_needs(&mut entry, side, &needs, &Tagger::new(&self.config()));
                            self.mark_ready_needs(&mut entry, &needs, &mut BTreeMap::new()).await;
                        }
                        eff["models"][side] = entry.clone();
                        out[side] = entry;
                    }
                }
                if let Some(role) = &role {
                    let needs = capabilities::needs_of(role);
                    let tagger = Tagger::new(&self.config());
                    let look = self.role_looks(&view, Some(role)).await;
                    out = view.role_entry(role, &out, &caps, Some(&look), &tagger);
                    if !slots::through_side(&out) {
                        out["modelSelection"] = if out["problem"].is_string() {
                            Value::Null
                        } else {
                            model_selection(&out, ctx.instance.as_deref(), &caps)
                        };
                        capabilities::needs_selection(&mut out, &needs);
                    } else if !needs.is_empty()
                        && let Some(pool) = out["modelSelection"]["pool"].as_str().map(String::from)
                    {
                        let (families, drivers) = slots::avoid_hints(&out["modelSelection"]);
                        match self.plan_sides(&pool, &drivers, &families, &needs).await {
                            Ok(sides) => {
                                if out["side"].as_str() == Some(slots::REVIEWER_ROLE)
                                    && out["chain"].is_null()
                                    && caller.known()
                                    && families.is_empty()
                                    && drivers.is_empty()
                                    && let Some(o) = out.as_object_mut()
                                {
                                    match unhinted_pool_warning(&pool, &sides, &caller, a.instance.is_some()) {
                                        Some(w) => {
                                            o.insert("warning".into(), json!(w));
                                        }
                                        None => {
                                            o.remove("warning");
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                out["modelSelection"] = Value::Null;
                                out["problem"] = json!(format!("{e:#}"));
                            }
                        }
                    }
                    warnings.extend(r.role_warnings.iter().cloned());
                }
                if a.name == "review" {
                    let reviewer = &eff["models"][slots::REVIEWER_ROLE];
                    out["model"] = if reviewer["spec"].is_null() {
                        Value::Null
                    } else {
                        let mut m = reviewer.clone();
                        m["modelSelection"] = model_selection(reviewer, ctx.instance.as_deref(), &caps);
                        m
                    };
                    let lone = out["model"]["chain"].is_null();
                    let mut validated_fallback = false;
                    if a.instance.is_none()
                        && !caller.explicit
                        && lone
                        && slots::avoid_hints(&out["model"]["modelSelection"]) == (Vec::new(), Vec::new())
                        && let (Some(driver), Some(pool)) =
                            (ctx.driver.as_deref(), out["model"]["spec"]["pool"].as_str())
                        && matches!(
                            probes.looks.get(&look_key(pool, &caller)),
                            Some(PoolLook::Ready { unlike: false, .. })
                        )
                        && self.pool_has_runnable_other_driver(pool, driver).await
                    {
                        out["model"]["modelSelection"] = json!({
                            "pool": pool,
                            "avoidDriver": driver,
                            "pick": format!("wf.pick({{ pool: {pool:?}, avoidDriver: {driver:?} }}) gives the modelSelection"),
                        });
                        validated_fallback = true;
                    }
                    let sel = out["model"]["modelSelection"].clone();
                    let (families, drivers) = slots::avoid_hints(&sel);
                    if !validated_fallback && let Some(pool) = sel["pool"].as_str() {
                        match self.plan_sides(pool, &drivers, &families, &[]).await {
                            Ok(sides) => {
                                if lone && caller.known() && families.is_empty() && drivers.is_empty() {
                                    let warning = unhinted_pool_warning(pool, &sides, &caller, a.instance.is_some());
                                    for target in [&mut out["model"], &mut eff["models"][slots::REVIEWER_ROLE]] {
                                        if let Some(o) = target.as_object_mut() {
                                            match &warning {
                                                Some(w) => {
                                                    o.insert("warning".into(), json!(w));
                                                }
                                                None => {
                                                    o.remove("warning");
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                let keep_inconclusive = lone
                                    && out["model"]["warning"].is_string()
                                    && self.config().pools.contains_key(pool)
                                    && !pools::refused(&e);
                                if !keep_inconclusive {
                                    out["model"]["modelSelection"] = Value::Null;
                                    out["model"]["problem"] = json!(format!("{e:#}"));
                                }
                            }
                        }
                    }
                }
                if profiled {
                    out["profile"] = active.as_ref().map_or(Value::Null, slots::ActiveProfile::to_json);
                }
                let line = if a.name == "delivery" {
                    slots::delivery_line(&out)
                } else if is_role {
                    slots::role_line(&out)
                } else {
                    slots::slot_line(&eff, &a.name).join("\n")
                };
                out["line"] = json!(line);
                warnings.extend(r.problems().into_iter().map(|p| format!("config problem (ignored): {p}")));
                let chosen = match a.name.as_str() {
                    "review" => &eff["models"][slots::REVIEWER_ROLE],
                    ROLE_SLOT => &out,
                    _ => &out[slots::REVIEWER_ROLE],
                };
                if let Some(w) = chosen["warning"].as_str() {
                    warnings.push(format!("model reviewer: {w}"));
                }
                out["warnings"] = json!(warnings);
                Ok(out)
            }
            "renewal" => {
                let a: RenewalArgs = parse(method, args)?;
                let ctx = self.slot_ctx(caller, rep, a.repo.as_deref(), a.instance.as_deref()).await?;
                let r = self.resolve_slots(&ctx, &[]).await?;
                let (hit, mut warnings) = slots::renewal(&r, &a.output);
                warnings.extend(ctx.warnings);
                if hit.is_null() {
                    for w in &warnings {
                        tracing::info!("wf.renewal: {w}");
                    }
                    return Ok(Value::Null);
                }
                let mut hit = hit;
                hit["warnings"] = json!(warnings);
                Ok(hit)
            }
            "skill" => {
                let a: SkillArgs = parse(method, args)?;
                let name = a.name.trim().trim_start_matches('/').to_string();
                if name.is_empty() {
                    bail!("wf.skill: name is empty");
                }
                let folders = self.base_folders()?;
                let (thread, driver) = match caller {
                    Some(me) => {
                        let (thread, driver) = self.caller_driver(me).await?;
                        (thread, Some(driver))
                    }
                    None => (Value::Null, None),
                };
                let ctx = self.slot_ctx_from(folders, caller, thread, Vec::new(), rep, a.repo.as_deref(), None).await?;
                let skill_tool = slots::has_skill_tool(driver.as_deref());
                let deadline = crate::sandbox::call_deadline();
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return Err(slots::ScanTimedOut.into());
                }
                let (folders, root, listed) = (ctx.folders.clone(), ctx.root.clone(), a.skills.unwrap_or_default());
                let mut e = spawn_blocking_held(move || {
                    slots::lookup_skill_before(&folders, &root, &listed, &name, skill_tool, deadline)
                })
                .await??;
                e["how"] = json!(skill_lookup_how(&e, skill_tool));
                e["warnings"] = json!(ctx.warnings);
                Ok(e)
            }
            other => bail!("wf has no method {other}"),
        }
    }
}

fn skill_lookup_how(e: &Value, skill_tool: bool) -> String {
    let reference = e["ref"].as_str().unwrap_or_default();
    if e["status"] == "missing" {
        let others: Vec<&str> = e["others"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let alt = if others.is_empty() { String::new() } else { format!(" (installed: {})", others.join(", ")) };
        return format!("skip: {reference}: no installed skill has this name{alt}");
    }
    if !skill_tool && e["invoke"] == "skill" {
        return format!(
            "skip: {reference}: listed for this session, but no SKILL.md on disk to read, and this harness has no Skill tool"
        );
    }
    slots::skill_how(e)
}

fn with_how(e: &Value) -> Value {
    let mut e = e.clone();
    if e.is_object() {
        e["how"] = json!(slots::skill_how(&e));
    }
    e
}

fn normalize_selection(raw: &Value) -> Value {
    let id = raw.get("instanceId").unwrap_or(&raw["provider"]);
    let mut selection =
        json!({"instanceId": id.as_str().map(str::trim), "model": raw["model"].as_str().map(str::trim)});
    let option = |key: &str, value: &Value| {
        let value = match value.as_str() {
            Some(s) => json!(s.trim()),
            None => value.clone(),
        };
        json!({"id": key.trim(), "value": value})
    };
    let options: Vec<_> = match raw.get("options") {
        None => return selection,
        Some(Value::Object(map)) => map
            .iter()
            .filter(|(k, v)| {
                !k.trim().is_empty() && (v.is_boolean() || v.as_str().is_some_and(|s| !s.trim().is_empty()))
            })
            .map(|(k, v)| option(k, v))
            .collect(),
        Some(Value::Array(list)) => {
            list.iter().map(|o| option(o["id"].as_str().unwrap_or_default(), &o["value"])).collect()
        }
        Some(_) => return Value::Null,
    };
    if !options.is_empty() {
        selection["options"] = Value::Array(options);
    }
    selection
}

pub(crate) fn model_selection(m: &Value, instance: Option<&str>, caps: &Caps) -> Value {
    let driver_only = matches!(m["source"].as_str(), Some("default" | slots::BUILTIN_TIER_SOURCE));
    model_selection_with(m, instance, caps, driver_only)
}

pub(crate) fn model_selection_for_driver(m: &Value, instance: Option<&str>, caps: &Caps) -> Value {
    model_selection_with(m, instance, caps, true)
}

fn model_selection_with(m: &Value, instance: Option<&str>, caps: &Caps, driver_only: bool) -> Value {
    let spec = &m["spec"];
    if m["chain"].is_array() && m["chosen"].is_null() {
        return Value::Null;
    }
    if let Some(pool) = spec["pool"].as_str() {
        let mut sel = json!({"pool": pool});
        let mut args = format!("pool: {pool:?}");
        for k in ["avoidFamily", "avoidFamilies", "avoidDriver", "avoidDrivers"] {
            if !m[k].is_null() {
                sel[k] = m[k].clone();
                args.push_str(&format!(", {k}: {}", m[k]));
            }
        }
        sel["pick"] = json!(format!("wf.pick({{ {args} }}) gives the modelSelection"));
        return sel;
    }
    let (Some(model), Caps::Got(caps)) = (spec["model"].as_str(), caps) else { return Value::Null };
    let effort = spec["effort"].as_str();
    let option_of = |entry: &Value| -> Option<Value> {
        let effort = effort?;
        entry["options"].as_array().into_iter().flatten().find_map(|o| {
            let fits = o["id"].as_str().is_some_and(|i| slots::EFFORT_OPTIONS.contains(&i))
                && o["values"].as_array().is_some_and(|v| v.iter().any(|x| x == effort));
            fits.then(|| json!({"id": o["id"], "value": effort}))
        })
    };
    let mut offers = if driver_only {
        slots::model_offers_for_driver(caps, model, spec["provider"].as_str())
    } else {
        slots::model_offers(caps, model, spec["provider"].as_str())
    };
    let (_, avoid) = slots::avoid_hints(m);
    if !avoid.is_empty() {
        offers.retain(|(id, _)| slots::instance_driver(caps, id).is_none_or(|d| !avoid.contains(&d)));
    }
    let pool: Vec<&(String, Value)> = match effort.filter(|e| !e.is_empty()) {
        Some(want) => offers.iter().filter(|(_, e)| slots::offers_effort(e, want)).collect(),
        None => offers.iter().collect(),
    };
    let pick = pool
        .iter()
        .find(|(id, _)| Some(id.as_str()) == instance)
        .or_else(|| spec["provider"].as_str().and_then(|p| pool.iter().find(|(id, _)| id == p)));
    let Some((id, entry)) = pick.or(pool.first()).copied() else { return Value::Null };
    let mut sel = json!({"instanceId": id, "model": model});
    if let Some(o) = option_of(entry) {
        sel["options"] = json!([o]);
    }
    sel
}

fn slot_view(
    name: &str,
    eff: &Value,
    instance: Option<&str>,
    caps: &Caps,
    files: Option<&[String]>,
    models: &[slots::ModelSlot],
) -> Value {
    match name {
        "review" => {
            let mut v = eff["review"].clone();
            v["skill"] = with_how(&v["skill"]);
            v
        }
        "passes" => {
            let mut v = eff["passes"].clone();
            v["skills"] = json!(v["skills"].as_array().into_iter().flatten().map(with_how).collect::<Vec<_>>());
            v
        }
        "credentials" => {
            let mut v = eff["credentials"].clone();
            let renewals: Vec<Value> = v["renewals"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| json!({"match": x["match"], "skill": with_how(&x["skill"])}))
                .collect();
            v["renewals"] = json!(renewals);
            v
        }
        "delivery" => {
            let mut v = eff["delivery"].clone();
            if let Some(files) = files {
                slots::filter_delivery_steps(&mut v, files);
            }
            if let Some(steps) = v["steps"].as_array_mut() {
                for step in steps {
                    if step["skill"].is_object() {
                        step["skill"] = with_how(&step["skill"]);
                    }
                }
            }
            if v["skill"].is_object() {
                v["skill"] = with_how(&v["skill"]);
            }
            v
        }
        _ => {
            let mut out = json!({"slot": "models"});
            for (role, m) in eff["models"].as_object().into_iter().flatten() {
                let mut m = m.clone();
                let synthesized_default =
                    models.iter().any(|s| s.role == *role && s.spec.is_none() && s.chain.is_none());
                m["modelSelection"] = if synthesized_default {
                    model_selection_for_driver(&m, instance, caps)
                } else {
                    model_selection(&m, instance, caps)
                };
                out[role] = m;
            }
            out
        }
    }
}

fn reviewer_warnings(v: &Value) -> Vec<String> {
    let warning =
        |models: &Value| models[slots::REVIEWER_ROLE]["warning"].as_str().map(|w| format!("model reviewer: {w}"));
    let profiles = v["profiles"].as_array().into_iter().flatten().filter_map(|p| {
        warning(&p["models"]).map(|w| format!("profile {}: {w}", p["name"].as_str().unwrap_or_default()))
    });
    warning(&v["models"]).into_iter().chain(profiles).collect()
}

type LookKey = (String, Vec<String>, Vec<String>, bool);

fn look_key(pool: &str, c: &Caller) -> LookKey {
    (pool.to_string(), c.families.clone(), c.drivers.clone(), c.implicit_drivers)
}

fn unhinted_pool_warning(pool: &str, sides: &[Side], caller: &Caller, named_instance: bool) -> Option<String> {
    let known_unlike = |s: &Side| {
        if !caller.families.is_empty() {
            s.family.as_ref().is_some_and(|f| !caller.families.contains(f))
        } else {
            slots::is_unlike(s, caller)
        }
    };
    if sides.iter().all(known_unlike) {
        return None;
    }
    if !named_instance && sides.iter().all(|s| slots::is_like(s, caller)) {
        return Some(format!(
            "every member of pool {pool} that can run is like {}, so the review is not independent",
            caller.from
        ));
    }
    let why = if named_instance { " when instance is named" } else { "" };
    Some(format!(
        "pool {pool} has no avoid hint{why} and can pick a member \
         not known to be unlike {}, so the review may not be independent",
        caller.from
    ))
}

#[derive(Default)]
struct ReviewerProbes {
    unhinted: BTreeMap<String, Vec<Side>>,
    looks: BTreeMap<LookKey, PoolLook>,
}

type Searches = BTreeMap<String, std::result::Result<Value, String>>;

pub(crate) type PoolBases = BTreeMap<String, Option<std::result::Result<(), (String, bool)>>>;

pub(crate) const LAUNCH_ROLES: &[&str] = &["ticket", "worker"];
pub(crate) const REVIEW_LAUNCH_ROLES: &[&str] = &["worker"];

use slots::require_caps;

pub(crate) fn launch_look(base: &PoolBases, pool: &str) -> PoolLook {
    match base.get(pool) {
        None | Some(None) => PoolLook::Missing,
        Some(Some(Err((why, _)))) => PoolLook::Unrunnable(why.clone()),
        Some(Some(Ok(()))) => PoolLook::Ready { unlike: true, verified: true },
    }
}

fn provider_in<'a>(caps: &'a Value, id: &str) -> Option<&'a Value> {
    caps["providers"].as_array()?.iter().find(|p| p["providerInstanceId"].as_str() == Some(id))
}

#[cfg(test)]
mod blocking_hold_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn timed_out_blocking_work_holds_its_guard_until_the_closure_exits() {
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let dropped = Arc::new(AtomicBool::new(false));
        let hold: Arc<dyn std::any::Any + Send + Sync> = Arc::new(DropFlag(Arc::clone(&dropped)));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();

        let fut = with_blocking_hold(Arc::clone(&hold), async move {
            spawn_blocking_held(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            })
            .await
        });
        let timed_out = tokio::time::timeout(Duration::from_millis(50), fut).await;
        assert!(timed_out.is_err());
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(hold);
        assert!(!dropped.load(Ordering::SeqCst), "guard must stay held while blocking closure runs");

        release_tx.send(()).unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !dropped.load(Ordering::SeqCst) {
            assert!(tokio::time::Instant::now() < deadline, "guard was not dropped after blocking closure exited");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use crate::clock::FakeClock;
    use crate::config::Config;
    use crate::fake::{FakeGitHub, FakeGitLab, FakeRemotes, FakeT3};
    use crate::sandbox::{self, Host, Limits, Run};
    use crate::store::Store;
    use crate::upstream::UpstreamManager;

    #[tokio::test]
    async fn resolve_slots_propagates_sandbox_deadline_into_worker_and_leaves_cache_empty_on_midscan_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for name in ["a", "b", "c", "d", "e"] {
            let d = home.join(".claude/skills").join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("SKILL.md"), format!("---\nname: {name}\n---\n\nBody.\n")).unwrap();
        }
        let folders = Folders::under(&home, None);
        let store = Arc::new(Store::open_memory().unwrap());
        let wf = Wf::new(
            store.clone(),
            Arc::new(FakeT3::default()),
            Arc::new(FakeClock::at("2026-04-12T10:00:00Z")),
            Arc::new(Config::default()),
            Arc::new(FakeRemotes::default()),
            Arc::new(FakeGitHub::default()),
            Arc::new(FakeGitLab::default()),
            Arc::new(UpstreamManager::empty()),
        );
        let ctx = Ctx {
            folders,
            root: repo,
            key: "project:proj:widgets".into(),
            project: Some("proj:widgets".into()),
            root_id: None,
            instance: Some("claudeAgent".into()),
            driver: Some("claudeAgent".into()),
            model: None,
            caller_driver: Some("claudeAgent".into()),
            folder_source: "reported",
            warnings: Vec::new(),
        };

        let worker_deadline = Arc::new(Mutex::new(None));
        let visited = Arc::new(Mutex::new(Vec::<String>::new()));

        struct WorkerDeadlineHost {
            wf: Arc<Wf>,
            ctx: Mutex<Option<Ctx>>,
            worker_deadline: Arc<Mutex<Option<Option<Instant>>>>,
            visited: Arc<Mutex<Vec<String>>>,
        }
        impl Host for WorkerDeadlineHost {
            fn call(
                &self,
                _op: String,
                _args: Value,
            ) -> crate::t3::BoxFut<'static, std::result::Result<Value, String>> {
                let wf = self.wf.clone();
                let ctx = self.ctx.lock().unwrap().take().expect("single call");
                let worker_deadline = self.worker_deadline.clone();
                let visited = self.visited.clone();
                Box::pin(async move {
                    wf.resolve_slots_with(&ctx, &[], move |folders, root, listed, deadline| {
                        *worker_deadline.lock().unwrap() = Some(deadline);
                        let d = deadline.expect("sandbox deadline must reach spawn_blocking worker");
                        let clock = Rc::new(Cell::new(d - Duration::from_secs(1)));
                        let clock_read = clock.clone();
                        let visited_in = visited.clone();
                        slots::Snapshot::capture_before_with_hooks(
                            folders,
                            root,
                            listed,
                            deadline,
                            || clock.get(),
                            move |p, file, _meta| {
                                use std::io::Read;
                                let name = p.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
                                let mut v = visited_in.lock().unwrap();
                                v.push(name);
                                if v.len() == 2 {
                                    clock_read.set(d);
                                }
                                let mut raw = Vec::new();
                                file.take(slots::SKILL_PREFIX_BYTES as u64).read_to_end(&mut raw).ok()?;
                                Some(raw)
                            },
                        )
                    })
                    .await
                    .map(|_| json!("ok"))
                    .map_err(|e| e.to_string())
                })
            }
        }

        let js = r#"globalThis.__main = async () => {
            const env = JSON.parse(await __host("resolve", "{}"));
            if (!env.ok) throw new Error(env.error);
            return env.value;
        };"#;
        let out = sandbox::run(Run {
            js: js.into(),
            prelude: "",
            globals: Vec::new(),
            host: Arc::new(WorkerDeadlineHost {
                wf,
                ctx: Mutex::new(Some(ctx)),
                worker_deadline: worker_deadline.clone(),
                visited: visited.clone(),
            }),
            limits: Limits { memory: sandbox::MEMORY_LIMIT, cpu: Duration::from_secs(2), wall: Duration::from_secs(5) },
            keep_vars: false,
        })
        .await;

        assert!(
            out.result.as_ref().is_err_and(|e| e.contains("timed out")),
            "mid-scan worker cutoff must propagate timeout error: {out:?}"
        );
        assert!(
            worker_deadline.lock().unwrap().flatten().is_some(),
            "spawn_blocking worker must receive Some(deadline)"
        );
        assert_eq!(*visited.lock().unwrap(), vec!["a", "b"], "worker must stop between files once deadline passes");
        assert!(
            store.slot_resolution("project:proj:widgets|claudeAgent").unwrap().is_none(),
            "mid-scan worker cutoff must leave slot_resolution cache empty"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_project_bound_read_refuses_a_checkout_replaced_before_or_during_capture() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let store = Arc::new(Store::open_memory().unwrap());
        let wf = Wf::new(
            store.clone(),
            Arc::new(FakeT3::default()),
            Arc::new(FakeClock::at("2026-04-12T10:00:00Z")),
            Arc::new(Config::default()),
            Arc::new(FakeRemotes::default()),
            Arc::new(FakeGitHub::default()),
            Arc::new(FakeGitLab::default()),
            Arc::new(UpstreamManager::empty()),
        );
        let ctx = |root_id| Ctx {
            folders: Folders::under(&home, None),
            root: repo.clone(),
            key: "repo:bound|project:proj:widgets".into(),
            project: Some("proj:widgets".into()),
            root_id,
            instance: Some("claudeAgent".into()),
            driver: Some("claudeAgent".into()),
            model: None,
            caller_driver: Some("claudeAgent".into()),
            folder_source: "reported",
            warnings: Vec::new(),
        };
        let id = dir_id(&repo).unwrap();

        let ok = wf
            .resolve_slots_with(&ctx(Some(id)), &[], |folders, root, listed, deadline| {
                slots::Snapshot::capture_before(folders, root, listed, deadline)
            })
            .await;
        assert!(ok.is_ok(), "an unchanged checkout resolves: {ok:?}");
        let cached = || store.slot_resolution("repo:bound|project:proj:widgets|claudeAgent").unwrap().map(|(fp, _)| fp);
        let first = cached();
        assert!(first.is_some());

        let moved = dir.path().join("moved");
        let swap = {
            let (repo, moved) = (repo.clone(), moved.clone());
            move || {
                std::fs::rename(&repo, &moved).unwrap();
                std::fs::create_dir_all(&repo).unwrap();
                std::fs::write(repo.join(".inspan.json"), r#"{"models":{"worker":"claude-other"}}"#).unwrap();
            }
        };
        let during = wf
            .resolve_slots_with(&ctx(Some(id)), &[], move |folders, root, listed, deadline| {
                swap();
                slots::Snapshot::capture_before(folders, root, listed, deadline)
            })
            .await
            .unwrap_err()
            .to_string();
        assert!(during.contains("changed while its slots were read"), "{during}");

        let called = Arc::new(Mutex::new(false));
        let seen = called.clone();
        let before = wf
            .resolve_slots_with(&ctx(Some(id)), &[], move |folders, root, listed, deadline| {
                *seen.lock().unwrap() = true;
                slots::Snapshot::capture_before(folders, root, listed, deadline)
            })
            .await
            .unwrap_err()
            .to_string();
        assert!(before.contains("changed after it was matched to project proj:widgets"), "{before}");
        assert!(!*called.lock().unwrap(), "a replaced checkout is never read");
        assert_eq!(cached(), first, "a refused read leaves the cache alone");

        let unbound = wf
            .resolve_slots_with(&ctx(None), &[], |folders, root, listed, deadline| {
                slots::Snapshot::capture_before(folders, root, listed, deadline)
            })
            .await;
        assert!(unbound.is_ok(), "a path-keyed read without a project binding is unchanged: {unbound:?}");
    }
}
