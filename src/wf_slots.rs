use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::family::model_family;
use crate::harness::to_json;
use crate::pools::{self, PoolConfig, PoolMember};
use crate::slots::{self, Caller, Caps, Folders, PoolLook, Resolved, Side};
use crate::store::InstanceFolder;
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
}

const FILE_SLOTS: &[&str] = &["delivery", "review", "models", "passes"];
const PROFILE_SLOTS: &[&str] = &["review", "models", "passes"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenewalArgs {
    output: String,
    repo: Option<String>,
    instance: Option<String>,
}

fn parse<T: serde::de::DeserializeOwned>(method: &str, args: Value) -> Result<T> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| anyhow!("wf.{method}: {e}"))
}

pub struct Ctx {
    pub folders: Folders,
    pub root: PathBuf,
    pub key: String,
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
        let caps = self.harness().capabilities(None).await.ok()?;
        let mut known = self.drivers.lock().unwrap_or_else(|e| e.into_inner());
        for p in caps.providers.into_iter().filter(|p| !p.driver.is_empty()) {
            known.insert(p.instance_id, p.driver);
        }
        known.get(instance).cloned()
    }

    async fn project_root(&self, project: &str) -> Option<PathBuf> {
        let projects = self.project_list().await.ok()?;
        let p = projects.into_iter().find(|p| p.id == project)?;
        p.workspace_root.filter(|r| !r.is_empty()).map(PathBuf::from)
    }

    pub async fn slot_ctx(
        &self,
        caller: Option<&str>,
        rep: &Reported,
        repo: Option<&str>,
        instance: Option<&str>,
    ) -> Result<Ctx> {
        let mut folders = self.base_folders()?;
        let home = folders.home.clone();
        let mut warnings = Vec::new();
        let mut thread = Value::Null;
        if let Some(me) = caller {
            match self.read_thread(me).await {
                Ok(th) => thread = th,
                Err(e) => warnings.push(format!("could not read thread {me} ({e}); resolving without its instance")),
            }
        }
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
        let (root, key) = match repo {
            Some(r) => {
                let start = expand(&home, r);
                let root = tokio::task::spawn_blocking(move || slots::git_root(&start)).await?;
                let key = format!("repo:{}", root.display());
                (root, key)
            }
            None => {
                let project = thread["projectId"].as_str().map(String::from);
                let Some(project) = project else {
                    bail!("pass {{ repo }}: there is no caller thread whose project names the repository");
                };
                let Some(root) = self.project_root(&project).await else {
                    bail!("T3 has no workspace root for project {project}; pass {{ repo }}");
                };
                (root, format!("project:{project}"))
            }
        };
        Ok(Ctx { folders, root, key, instance, driver, model, caller_driver, folder_source, warnings })
    }

    pub async fn resolve_slots(&self, ctx: &Ctx, listed: &[String]) -> Result<Resolved> {
        let skill_tool = slots::has_skill_tool(ctx.driver.as_deref());
        let folders = ctx.folders.clone();
        let root = ctx.root.clone();
        let listed = listed.to_vec();
        let key = format!("{}|{}", ctx.key, ctx.instance.as_deref().unwrap_or("-"));
        let store = self.store.clone();
        let at = self.now();
        let r = tokio::task::spawn_blocking(move || -> Result<Resolved> {
            let snap = slots::Snapshot::capture(&folders, &root, &listed);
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

    pub(crate) async fn resolve_project_slots(&self, workspace_root: Option<&str>) -> Result<Resolved> {
        match workspace_root.filter(|r| !r.trim().is_empty()) {
            Some(r) => {
                let ctx = self.slot_ctx(None, &Reported::default(), Some(r), None).await?;
                self.resolve_slots(&ctx, &[]).await
            }
            None => {
                let folders = self.base_folders()?;
                Ok(tokio::task::spawn_blocking(move || Resolved::build_user_only(&folders)).await?)
            }
        }
    }

    pub(crate) async fn caps_for_spec(
        &self,
        spec: Option<&serde_json::Map<String, Value>>,
        exact_instance: bool,
        only: Option<&[String]>,
    ) -> Caps {
        let mut base = match self.harness().capabilities(None).await {
            Ok(c) => to_json(&c),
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
        let check = within(scoped(&base), only);
        let search = match spec {
            None => slots::default_model_needs_search(&check).then(|| slots::DEFAULT_MODEL.to_string()),
            Some(s) if s.contains_key("pool") => None,
            Some(s) => s
                .get("model")
                .and_then(Value::as_str)
                .filter(|_| slots::model_needs_search(s, &check))
                .map(String::from),
        };
        if let Some(model) = search
            && let Ok(extra) = self.harness().capabilities(Some(&model)).await
        {
            slots::merge_caps(&mut base, &to_json(&extra));
        }
        Caps::Got(scoped(&base))
    }

    pub(crate) async fn caps_for(&self, r: &Resolved, only: Option<&[String]>) -> Caps {
        let mut base = match self.harness().capabilities(None).await {
            Ok(c) => to_json(&c),
            Err(e) => return Caps::Failed(e.to_string()),
        };
        let searches = r.model_searches();
        if !searches.is_empty() {
            let specs = r.checked_specs();
            let needs_search = |caps: &Value, model: &str| {
                specs.iter().any(|spec| match spec {
                    None => model == slots::DEFAULT_MODEL && slots::default_model_needs_search(caps),
                    Some(s) if s.contains_key("pool") => false,
                    Some(s) => {
                        s.get("model").and_then(Value::as_str) == Some(model) && slots::model_needs_search(s, caps)
                    }
                })
            };
            for model in searches {
                if needs_search(&within(base.clone(), only), &model)
                    && let Ok(extra) = self.harness().capabilities(Some(&model)).await
                {
                    slots::merge_caps(&mut base, &to_json(&extra));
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
            Some(p) if slots::provider_disabled(p) => return Some(format!("{id} is disabled")),
            Some(p) => match pools::member_unready(pool, m, p)? {
                (why, false) => return Some(format!("{id} {why}")),
                (why, true) => why,
            },
        };
        let model = pool.model_of(m).to_string();
        if !searched.contains_key(&model) {
            let mut found = self.harness().capabilities(Some(&model)).await;
            if found.is_err() {
                found = self.harness().capabilities(Some(&model)).await;
            }
            searched.insert(model.clone(), found.map(|c| to_json(&c)).map_err(|e| e.to_string()));
        }
        match &searched[&model] {
            Ok(found) => match provider_in(found, id) {
                Some(p) => pools::member_unready(pool, m, p).map(|(why, _)| format!("{id} {why}")),
                None => Some(format!("{id} {why}")),
            },
            Err(e) => Some(format!("{id}: T3 did not answer a search for {model}: {e}")),
        }
    }

    pub(crate) async fn choose_reviewers(
        &self,
        thread: &Caller,
        eff: &mut Value,
        caps: &Caps,
        worker_caps: &Caps,
        only: Option<&[String]>,
    ) {
        let has_chain = |models: &Value| models[slots::REVIEWER_ROLE]["chain"].is_array();
        let mut sets: Vec<&Value> = vec![&eff["models"]];
        sets.extend(eff["profiles"].as_array().into_iter().flatten().map(|p| &p["models"]));
        sets.retain(|m| has_chain(m));
        if sets.is_empty() {
            return;
        }
        let mut callers: Vec<Caller> = Vec::new();
        let mut names = BTreeSet::new();
        let mut searched = Searches::new();
        for models in &sets {
            let worker_pool = match models["worker"]["spec"]["pool"].as_str() {
                Some(p) => self.pool_sides(p, worker_caps, &mut searched).await,
                None => None,
            };
            callers.push(Caller::worker(models, worker_caps, worker_pool.as_deref()));
            let chain = models[slots::REVIEWER_ROLE]["chain"].as_array().into_iter().flatten();
            names.extend(chain.filter_map(|c| c["spec"]["pool"].as_str()).map(String::from));
        }
        let mut base: BTreeMap<String, Option<std::result::Result<(), String>>> = BTreeMap::new();
        let mut unlike: BTreeMap<(String, Option<String>, Option<String>), bool> = BTreeMap::new();
        for name in &names {
            if !self.config().pools.contains_key(name) {
                base.insert(name.clone(), None);
                continue;
            }
            let can = match self.could_pick(name, None, None, only).await {
                Err(e) if pools::refused(&e) => Err(format!("{e:#}")),
                _ => Ok(()),
            };
            if can.is_ok() {
                for c in callers.iter().chain([thread]).filter(|c| c.family.is_some() || c.driver.is_some()) {
                    let key = (name.clone(), c.family.clone(), c.driver.clone());
                    if let std::collections::btree_map::Entry::Vacant(slot) = unlike.entry(key) {
                        let refused = self.could_pick(name, c.driver.as_deref(), c.family.as_deref(), only).await;
                        slot.insert(!refused.is_err_and(|e| pools::refused(&e)));
                    }
                }
            }
            base.insert(name.clone(), Some(can));
        }
        let look = |pool: &str, c: &Caller| match base.get(pool) {
            None | Some(None) => PoolLook::Missing,
            Some(Some(Err(why))) => PoolLook::Unrunnable(why.clone()),
            Some(Some(Ok(()))) => PoolLook::Ready {
                unlike: unlike.get(&(pool.to_string(), c.family.clone(), c.driver.clone())).copied().unwrap_or(true),
            },
        };
        let mut workers = callers.into_iter();
        let mut choose = |models: &mut Value| {
            if !has_chain(models) {
                return;
            }
            let worker = workers.next().unwrap_or_default();
            let who = if thread.family.is_some() || thread.driver.is_some() { thread } else { &worker };
            let entry = &mut models[slots::REVIEWER_ROLE];
            let mut against_worker = entry.clone();
            slots::choose_reviewer(&mut against_worker, &worker, caps, &look);
            slots::choose_reviewer(entry, who, caps, &look);
            entry["workerWarning"] = against_worker.get("warning").cloned().unwrap_or(Value::Null);
        };
        choose(&mut eff["models"]);
        for p in eff["profiles"].as_array_mut().into_iter().flatten() {
            choose(&mut p["models"]);
        }
    }

    async fn pool_has_other_driver(&self, pool: &str, driver: &str, only: Option<&[String]>) -> bool {
        let Some(pool) = self.config().pools.get(pool).cloned().filter(|p| p.mixed) else { return false };
        for m in pool.members.iter().filter(|m| only.is_none_or(|o| o.contains(&m.instance_id))) {
            if self.driver_of(&m.instance_id).await.is_some_and(|d| d != driver) {
                return true;
            }
        }
        false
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
        match method {
            "slots" => {
                let a: Where = parse(method, args)?;
                let ctx = self.slot_ctx(caller, rep, a.repo.as_deref(), a.instance.as_deref()).await?;
                let r = self.resolve_slots(&ctx, &a.skills.unwrap_or_default()).await?;
                let mut warnings = ctx.warnings.clone();
                let active = self
                    .active_profile(method, caller, &r, a.profile.as_deref(), a.files.as_deref(), &mut warnings)
                    .await?;
                let caps = self.caps_for(&r, None).await;
                let mut v = r.all_with(&caps, active.as_ref());
                self.choose_reviewers(&ctx.caller(), &mut v, &caps, &caps, None).await;
                warnings.extend(reviewer_warnings(&v));
                v["problems"] = json!(r.problems());
                v["context"] = ctx.view();
                v["warnings"] = json!(warnings);
                Ok(v)
            }
            "slot" => {
                let a: SlotArgs = parse(method, args)?;
                if !slots::SLOTS.contains(&a.name.as_str()) {
                    bail!("wf.slot: no slot {:?}; slots are {}", a.name, slots::SLOTS.join(", "));
                }
                if a.files.is_some() && !FILE_SLOTS.contains(&a.name.as_str()) {
                    bail!("wf.slot: files is only supported for the {} slots", FILE_SLOTS.join(", "));
                }
                let profiled = PROFILE_SLOTS.contains(&a.name.as_str());
                if a.profile.is_some() && !profiled {
                    bail!("wf.slot: profile is only supported for the {} slots", PROFILE_SLOTS.join(", "));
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
                let screen = if a.name == "review" { self.reviewer_screen().await } else { None };
                let refused = screen.as_ref().map(|(_, r)| r.clone()).unwrap_or_default();
                let free = screen.map(|(f, _)| f);
                let caps = match a.name.as_str() {
                    "models" => self.caps_for(&view, None).await,
                    "review" => match view.models.iter().find(|m| m.role == slots::REVIEWER_ROLE) {
                        Some(m) if m.chain.is_some() => self.caps_for(&view, free.as_deref()).await,
                        Some(m) if m.spec.as_ref().is_some_and(|s| s.contains_key("model")) => {
                            self.caps_for_spec(m.spec.as_ref(), false, free.as_deref()).await
                        }
                        _ => Caps::Unchecked,
                    },
                    _ => Caps::Unchecked,
                };
                let full_caps = caps.clone();
                let caps = match &free {
                    Some(free) => only_providers(caps, free),
                    None => caps,
                };
                let mut eff = view.base_json(&caps);
                if free.is_some() {
                    let mut whole = view.models_json(&full_caps);
                    eff["models"]["worker"] = whole["worker"].take();
                }
                if matches!(a.name.as_str(), "review" | "models") {
                    self.choose_reviewers(&ctx.caller(), &mut eff, &caps, &full_caps, free.as_deref()).await;
                }
                let files = if a.name == "delivery" { a.files.as_deref() } else { None };
                let mut out = slot_view(&a.name, &eff, ctx.instance.as_deref(), &caps, files);
                if a.name == "review" {
                    let reviewer = &eff["models"][slots::REVIEWER_ROLE];
                    out["model"] = if reviewer["spec"].is_null() {
                        Value::Null
                    } else {
                        let mut m = reviewer.clone();
                        m["modelSelection"] = model_selection(reviewer, ctx.instance.as_deref(), &caps);
                        m
                    };
                    if a.instance.is_none()
                        && out["model"]["chain"].is_null()
                        && let (Some(driver), Some(pool)) =
                            (ctx.driver.as_deref(), out["model"]["spec"]["pool"].as_str())
                        && self.pool_has_other_driver(pool, driver, free.as_deref()).await
                    {
                        out["model"]["modelSelection"] = json!({
                            "pool": pool,
                            "avoidDriver": driver,
                            "pick": format!("wf.pick({{ pool: {pool:?}, avoidDriver: {driver:?} }}) gives the modelSelection"),
                        });
                    }
                }
                if let Some(free) = &free {
                    hold_to_credential_free(&mut out["model"], free, &refused, &full_caps);
                    let sel = out["model"]["modelSelection"].clone();
                    if let Some(pool) = sel["pool"].as_str()
                        && let Err(e) = self
                            .could_pick(pool, sel["avoidDriver"].as_str(), sel["avoidFamily"].as_str(), Some(free))
                            .await
                    {
                        out["model"]["modelSelection"] = Value::Null;
                        out["model"]["problem"] = json!(format!("{e:#}"));
                    }
                    out["reviewerInstances"] = json!(free);
                }
                if profiled {
                    out["profile"] = active.as_ref().map_or(Value::Null, slots::ActiveProfile::to_json);
                }
                let line = if a.name == "delivery" {
                    slots::delivery_line(&out)
                } else {
                    slots::slot_line(&eff, &a.name).join("\n")
                };
                out["line"] = json!(line);
                warnings.extend(r.problems().into_iter().map(|p| format!("config problem (ignored): {p}")));
                let chosen = if a.name == "review" { &out["model"] } else { &out[slots::REVIEWER_ROLE] };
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
            other => bail!("wf has no method {other}"),
        }
    }
}

fn within(mut caps: Value, only: Option<&[String]>) -> Value {
    if let (Some(free), Some(providers)) = (only, caps["providers"].as_array_mut()) {
        providers.retain(|p| p["providerInstanceId"].as_str().is_some_and(|id| free.iter().any(|f| f == id)));
    }
    caps
}

fn only_providers(caps: Caps, free: &[String]) -> Caps {
    match caps {
        Caps::Got(c) => Caps::Got(within(c, Some(free))),
        other => other,
    }
}

fn hold_to_credential_free(
    model: &mut Value,
    free: &[String],
    refused: &std::collections::BTreeMap<String, String>,
    full_caps: &Caps,
) {
    if model["chain"].is_array() {
        name_credentialed_candidates(model, free, refused, full_caps);
    }
    let sel = model["modelSelection"].clone();
    if sel["pool"].is_string() {
        model["modelSelection"]["reviewer"] = json!(true);
        if let Some(pick) = sel["pick"].as_str().and_then(|p| p.split_once(" })")) {
            model["modelSelection"]["pick"] = json!(format!("{}, reviewer: true }}){}", pick.0, pick.1));
        }
        return;
    }
    if let Some(id) = sel["instanceId"].as_str() {
        if !free.iter().any(|f| f == id) {
            model["modelSelection"] = Value::Null;
            model["problem"] = json!(match refused.get(id) {
                Some(why) => format!(
                    "{id} cannot run a review thread without GitHub credentials: {why}; {}",
                    crate::reviewer_env::SETUP_HINT
                ),
                None => format!("{id} runs with GitHub credentials; {}", crate::reviewer_env::SETUP_HINT),
            });
        }
        return;
    }
    let Some(name) = model["spec"]["model"].as_str().map(String::from) else { return };
    let offers = full_caps.get().map(|c| slots::model_offers(c, &name, None)).unwrap_or_default();
    if !offers.is_empty() && model["chain"].is_null() {
        let why: Vec<String> =
            offers.iter().filter_map(|(id, _)| refused.get(id).map(|why| format!("{id}: {why}"))).collect();
        let why = if why.is_empty() { String::new() } else { format!(" ({})", why.join("; ")) };
        model["modelSelection"] = Value::Null;
        model["problem"] = json!(format!(
            "every T3 provider instance that runs {name} has GitHub credentials{why}; {}",
            crate::reviewer_env::SETUP_HINT
        ));
    }
}

fn name_credentialed_candidates(
    model: &mut Value,
    free: &[String],
    refused: &std::collections::BTreeMap<String, String>,
    full_caps: &Caps,
) {
    let Some(caps) = full_caps.get() else { return };
    let free_caps = within(caps.clone(), Some(free));
    let held = |spec: &Value| {
        let spec = spec.as_object().filter(|s| !s.contains_key("pool"))?;
        let name = spec.get("model").and_then(Value::as_str)?;
        let mut what = name.to_string();
        if let Some(e) = spec.get("effort").and_then(Value::as_str).filter(|e| !e.is_empty()) {
            what.push_str(&format!(" at effort {e}"));
        }
        let runnable = slots::check_model(spec, &free_caps).is_some() && slots::check_model(spec, caps).is_none();
        let unpinned = || {
            let mut s = spec.clone();
            s.remove("provider");
            slots::check_model(&s, &free_caps).is_none()
        };
        let provider = spec.get("provider").and_then(Value::as_str).filter(|p| !p.is_empty());
        let effort = spec.get("effort").and_then(Value::as_str).filter(|e| !e.is_empty());
        let reasons: Vec<String> = slots::model_offers(caps, name, provider)
            .iter()
            .filter(|(_, entry)| effort.is_none_or(|e| slots::offers_effort(entry, e)))
            .filter_map(|(id, _)| refused.get(id).map(|why| format!("{id}: {why}")))
            .collect();
        let creds = if reasons.is_empty() {
            "has GitHub credentials".to_string()
        } else {
            format!("has GitHub credentials ({})", reasons.join("; "))
        };
        runnable.then(|| match provider {
            Some(p) if unpinned() => format!(
                "every T3 provider instance that matches provider {p} and runs {what} {creds}; \
                 name a credential-free instance as its provider, or drop the provider"
            ),
            Some(p) => format!("every T3 provider instance that matches provider {p} and runs {what} {creds}"),
            None => format!("every T3 provider instance that runs {what} {creds}"),
        })
    };
    let mut any = false;
    for c in model["chain"].as_array_mut().into_iter().flatten() {
        if c["problem"].is_string()
            && let Some(why) = held(&c["spec"])
        {
            c["problem"] = json!(why);
            any = true;
        }
    }
    if !any {
        return;
    }
    let chain = model["chain"].clone();
    let mut skipped = Vec::new();
    for s in model["skipped"].as_array_mut().into_iter().flatten() {
        let i = s["index"].as_u64().unwrap_or_default() as usize;
        if let Some(why) = chain[i]["problem"].as_str() {
            s["reason"] = json!(why);
        }
        skipped.push(format!("[{i}] {}: {}", slots::spec_label(&s["spec"]), s["reason"].as_str().unwrap_or_default()));
    }
    let skipped = skipped.join("; ");
    match model["chosen"].as_u64() {
        Some(i) => {
            let mut reason = format!("chose [{i}] {}", slots::spec_label(&chain[i as usize]["spec"]));
            if !skipped.is_empty() {
                reason.push_str(&format!("; skipped {skipped}"));
            }
            model["reason"] = json!(reason);
        }
        None => {
            model["reason"] = json!(format!("skipped {skipped}"));
            model["problem"] =
                json!(format!("no reviewer candidate can run: {skipped}; {}", crate::reviewer_env::SETUP_HINT));
        }
    }
}

fn with_how(e: &Value) -> Value {
    let mut e = e.clone();
    if e.is_object() {
        e["how"] = json!(slots::skill_how(&e));
    }
    e
}

pub(crate) fn model_selection(m: &Value, instance: Option<&str>, caps: &Caps) -> Value {
    let spec = &m["spec"];
    if m["chain"].is_array() && m["chosen"].is_null() {
        return Value::Null;
    }
    if let Some(pool) = spec["pool"].as_str() {
        let mut sel = json!({"pool": pool});
        let mut args = format!("pool: {pool:?}");
        for k in ["avoidFamily", "avoidDriver"] {
            if let Some(v) = m[k].as_str() {
                sel[k] = json!(v);
                args.push_str(&format!(", {k}: {v:?}"));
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
    let mut offers = slots::model_offers(caps, model, spec["provider"].as_str());
    if let Some(avoid) = m["avoidDriver"].as_str() {
        offers.retain(|(id, _)| slots::instance_driver(caps, id).as_deref() != Some(avoid));
    }
    let fitting: Vec<&(String, Value)> =
        offers.iter().filter(|(_, e)| effort.is_some_and(|want| slots::offers_effort(e, want))).collect();
    let pool: Vec<&(String, Value)> = if fitting.is_empty() { offers.iter().collect() } else { fitting };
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

fn slot_view(name: &str, eff: &Value, instance: Option<&str>, caps: &Caps, files: Option<&[String]>) -> Value {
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
                m["modelSelection"] = model_selection(&m, instance, caps);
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

type Searches = BTreeMap<String, std::result::Result<Value, String>>;

fn provider_in<'a>(caps: &'a Value, id: &str) -> Option<&'a Value> {
    caps["providers"].as_array()?.iter().find(|p| p["providerInstanceId"].as_str() == Some(id))
}
