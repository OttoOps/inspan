use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::board::{GitRemotes, Remotes};
use crate::board_theme_sessions::ThemeTurnBody;
use crate::catalog::{Catalog, aliases};
use crate::clock::{Clock, iso};
use crate::config::{Config, MIN_TIMEOUT_MS, OpenLinks, RemoteMode};
use crate::desktop::{Desktop, app_link, platform_desktop};
use crate::detach::Carded;
use crate::github::{GhCli, GitHub};
use crate::gitlab::{GitLab, GlabCli};
use crate::sandbox::{self, Host, Limits, NoHost, Run};
use crate::store::Store;
use crate::t3::{BoxFut, T3Client};
use crate::tailscale::{TailscaleCli, TailscaleRunner};
use crate::theme::schema::ThemeFile;
use crate::upstream::grants::GrantStore;
use crate::upstream::{McpConnector, T3_NAMESPACE, UpstreamManager, qualified, split_qualified};
use crate::wf::{LAST_PASS, Wf, child_target};
use crate::{js, truncate};

pub const VARS_KEY: &str = "__vars__";
pub const EXEC_GLOBALS: &str = "t3, mem, vars, wf, console";
const EXEC_TAIL: &str = "tools, mem, vars, wf, console";
pub const SEARCH_GLOBALS: &str = "catalog, console";
const TOOLS_CACHE: &str = "t3_tools";
const MAX_VALUE: usize = 1024 * 1024;
const REFRESH_BACKOFF: Duration = Duration::from_secs(30);
pub const RUN_CONNECT_WAIT: Duration = Duration::from_secs(2);

const EXEC_PRELUDE: &str = r#"
(() => {
  const host = globalThis.__host;
  const names = globalThis.__names;
  const upstreams = globalThis.__upstreams;
  const room = globalThis.__typesafe;
  delete globalThis.__host;
  delete globalThis.__names;
  delete globalThis.__upstreams;
  delete globalThis.__typesafe;
  const call = async (op, args) => {
    const r = JSON.parse(await host(op, JSON.stringify(args === undefined ? null : args)));
    if (!r.ok) throw new Error(r.error);
    return r.value;
  };
  const input = (x) => (x === undefined ? null : x);
  const tool = (ns, name, x) => call("call", { ns, name: String(name), input: input(x) });
  const define = (k, v) =>
    Object.defineProperty(globalThis, k, { value: v, writable: false, enumerable: true, configurable: false });
  const t3 = { call: (name, x) => tool("t3", name, x) };
  for (const n of names) t3[n] = (x) => tool("t3", n, x);
  for (const n of names) {
    if (n.startsWith("t3_") && !(n.slice(3) in t3)) t3[n.slice(3)] = t3[n];
  }
  const known = Object.freeze(t3);
  const later = (k) => typeof k === "string" && !(k in known) && k !== "then" && k !== "toJSON";
  define("t3", names.length > 0 ? known : new Proxy(known, { get: (o, k) => (later(k) ? (x) => tool("t3", k, x) : o[k]) }));
  for (const [ns, members] of upstreams) {
    const api = {};
    const put = (k, v) => Object.defineProperty(api, k, { value: v, enumerable: true });
    put("call", (name, x) => tool(ns, name, x));
    for (const [n, alias] of members) {
      if (n === "call") continue;
      const f = (x) => tool(ns, n, x);
      put(n, f);
      if (alias !== null) put(alias, f);
    }
    define(ns, Object.freeze(api));
  }
  define("tools", Object.freeze({ call: (name, x) => call("call", { qualified: String(name), input: input(x) }) }));
  const memApi = (ns) => Object.freeze({
    get: (key) => call("mem.get", { ns, key }),
    set: (key, value) => call("mem.set", { ns, key, value }),
    del: (key) => call("mem.del", { ns, key }),
    list: (prefix) => call("mem.list", { ns, prefix }),
    ns: (name) => memApi(String(name)),
  });
  const m = (name) => (x) => call("wf." + name, input(x));
  const wf = Object.freeze({
    init: m("init"), openChild: m("openChild"), join: m("join"), send: m("send"), reply: m("reply"), cardReply: m("cardReply"),
    reviveCard: (card, x) => call("wf.reviveCard", Object.assign({}, input(x) || {}, { card })),
    gate: m("gate"), close: m("close"), inbox: m("inbox"), board: m("board"), adopt: m("adopt"), sweep: m("sweep"),
    show: (handle) => call("wf.show", { handle }),
    launchTicket: m("launchTicket"), dispatch: m("dispatch"), cards: m("cards"), feed: m("feed"), merge: m("merge"), pr: m("pr"),
    pick: m("pick"), pickPanel: m("pickPanel"), picked: m("picked"), reviewDuplicates: m("reviewDuplicates"), pools: m("pools"), usageStats: m("usageStats"), issue: m("issue"), issueStatus: m("issueStatus"), fileIssues: m("fileIssues"), status: m("status"),
    flow: Object.freeze(Object.assign(m("flow"), {
      next: m("flow.next"), discover: m("flow.discover"), preview: m("flow.preview"), start: m("flow.start"), runs: m("flow.runs"),
      pause: m("flow.pause"), resume: m("flow.resume"), cancel: m("flow.cancel"),
      retry: m("flow.retry"), drop: m("flow.drop"),
    })),
    slot: (name, x) => call("wf.slot", Object.assign({}, input(x) || {}, { name })),
    slots: m("slots"), renewal: m("renewal"), skill: m("skill"),
    split: Object.freeze(Object.assign(m("split"), { launched: m("split.launched") })),
    theme: Object.freeze({ read: m("theme.read"), propose: m("theme.propose") }),
    jira: Object.freeze({ answer: m("jira.answer") }),
    exception: Object.freeze(Object.assign(m("exception"), { take: m("exception.take"), cancel: m("exception.cancel") })),
    answer: (id, text) => call("wf.answer", { id, text }),
    waiting: Object.freeze({
      add: m("waiting.add"),
      list: m("waiting.list"),
      resolve: (id, note) => call("wf.waiting.resolve", note === undefined ? { id } : { id, note }),
    }),
  });
  define("mem", memApi(null));
  define("wf", wf);
  if (room) {
    const now = Date.now;
    const typed = (code, message, retryAfterMs) => {
      const e = new Error(code + ": " + message);
      e.name = "TypesafeError";
      e.code = code;
      if (retryAfterMs !== undefined) e.retryAfterMs = retryAfterMs;
      return e;
    };
    const held = { calls: 0, bytes: 0, queue: [] };
    const fits = (n) => held.calls === 0 || (held.calls < room.calls && held.bytes + n <= room.bytes);
    const pump = () => {
      while (held.queue.length > 0 && fits(held.queue[0].n)) {
        const next = held.queue.shift();
        held.calls++;
        held.bytes += next.n;
        next.go();
      }
    };
    const enter = (n) => {
      if (held.queue.length === 0 && fits(n)) {
        held.calls++;
        held.bytes += n;
        return null;
      }
      return new Promise((go) => held.queue.push({ n, go }));
    };
    const leave = (n) => {
      held.calls--;
      held.bytes -= n;
      pump();
    };
    const ask = async (x) => {
      let json;
      try {
        json = JSON.stringify([now(), input(x)]);
      } catch (_) {}
      if (typeof json !== "string") {
        throw typed("invalid", "TypeSafe request is invalid: typesafe.ask(input): input must be JSON-serializable");
      }
      const wait = enter(json.length);
      if (wait) await wait;
      try {
        const r = JSON.parse(await host("typesafe.ask", json));
        if (!r.ok) throw new Error(r.error);
        if (r.value.error) throw typed(r.value.error.code, r.value.error.message, r.value.error.retryAfterMs);
        return r.value.answer;
      } finally {
        leave(json.length);
      }
    };
    define("typesafe", Object.freeze({ ask }));
  }
})();
"#;

const SEARCH_PRELUDE: &str = "delete globalThis.__host;";

pub struct ExecuteRequest {
    pub code: String,
    pub session: Option<String>,
    pub timeout_ms: Option<u64>,
    pub caller: Option<String>,
    pub caller_from_arg: bool,
    pub reported: crate::wf_slots::Reported,
}

#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub is_error: bool,
    pub text: String,
}

pub struct App {
    pub store: Arc<Store>,
    pub t3: Arc<dyn T3Client>,
    pub clock: Arc<dyn Clock>,
    pub wf: Arc<Wf>,
    pub upstreams: Arc<UpstreamManager>,
    pub desktop: Arc<dyn Desktop>,
    pub tailscale: Arc<dyn TailscaleRunner>,
    pub openvsx: Arc<crate::theme::openvsx::OpenVsx>,
    pub csrf: String,
    pub stopping: tokio::sync::watch::Sender<bool>,
    pub drain: Arc<crate::drain::Drain>,
    built: RwLock<Built>,
    last_refresh: Mutex<Option<Instant>>,
    warming: tokio::sync::Mutex<()>,
    ts_host_cache: Mutex<Option<CachedHostLogin>>,
    started: Instant,
    runs: Arc<Semaphore>,
    queued: AtomicUsize,
    slots_runs: Arc<Semaphore>,
}

struct CachedHostLogin {
    checked_at: Instant,
    result: Result<Option<String>, String>,
}

struct Built {
    catalog: Arc<Catalog>,
    t3_tools: Arc<Vec<Value>>,
    generation: u64,
}

fn exec_globals(namespaces: &[String], typesafe: bool) -> String {
    let mut extra: Vec<&str> = namespaces.iter().map(String::as_str).collect();
    if typesafe {
        extra.push(crate::typesafe_sandbox::NAMESPACE);
    }
    if extra.is_empty() { EXEC_GLOBALS.to_string() } else { format!("t3, {}, {EXEC_TAIL}", extra.join(", ")) }
}

fn object_input(qualified: &str, input: Option<&Value>) -> Result<Value, String> {
    match input {
        Some(v @ Value::Object(_)) => Ok(v.clone()),
        Some(Value::Null) | None => Ok(json!({})),
        Some(_) => Err(format!("{qualified}(input): input must be an object")),
    }
}

fn csrf_token() -> String {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).expect("system randomness");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn nonempty(s: Option<String>) -> Option<String> {
    s.map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

fn error_output(msg: &str, logs: Vec<String>, globals: &str) -> ToolOutput {
    let mut text = format!("Error: {msg}");
    if msg.contains("is not defined") {
        text.push_str(&format!("\nAvailable globals: {globals}."));
    }
    if !logs.is_empty() {
        text.push_str("\nLogs:\n");
        text.push_str(&logs.join("\n"));
    }
    if text.len() > truncate::MAX_CHARS {
        let note = format!(
            "\n{} The error output was {} chars, over the {} cap; the rest was cut.",
            truncate::MARKER,
            text.len(),
            truncate::MAX_CHARS
        );
        let mut end = truncate::MAX_CHARS - note.len();
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str(&note);
    }
    ToolOutput { is_error: true, text }
}

fn configured_upstreams(config: &Config, store: &Store) -> Arc<UpstreamManager> {
    let grants = GrantStore::beside(store.path());
    Arc::new(UpstreamManager::with_grants(config.upstreams.clone(), Arc::new(McpConnector), grants))
}

struct Outside {
    remotes: Arc<dyn Remotes>,
    github: Arc<dyn GitHub>,
    gitlab: Arc<dyn GitLab>,
    desktop: Arc<dyn Desktop>,
    tailscale: Arc<dyn TailscaleRunner>,
}

impl App {
    pub fn new(config: Config, store: Arc<Store>, t3: Arc<dyn T3Client>, clock: Arc<dyn Clock>) -> Arc<App> {
        let upstreams = configured_upstreams(&config, &store);
        App::build(config, store, t3, clock, Arc::new(GitRemotes), upstreams)
    }

    pub fn with_upstreams(
        config: Config,
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        upstreams: Arc<UpstreamManager>,
    ) -> Arc<App> {
        App::build(config, store, t3, clock, Arc::new(GitRemotes), upstreams)
    }

    pub fn with_remotes(
        config: Config,
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        remotes: Arc<dyn Remotes>,
    ) -> Arc<App> {
        App::with_host(config, store, t3, clock, remotes, Arc::new(GhCli::default()), platform_desktop())
    }

    pub fn with_host(
        config: Config,
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        remotes: Arc<dyn Remotes>,
        github: Arc<dyn GitHub>,
        desktop: Arc<dyn Desktop>,
    ) -> Arc<App> {
        App::with_host_and_tailscale(
            config,
            store,
            t3,
            clock,
            remotes,
            github,
            desktop,
            Arc::new(TailscaleCli::from_env()),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_host_and_tailscale(
        config: Config,
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        remotes: Arc<dyn Remotes>,
        github: Arc<dyn GitHub>,
        desktop: Arc<dyn Desktop>,
        tailscale: Arc<dyn TailscaleRunner>,
    ) -> Arc<App> {
        App::with_forges(config, store, t3, clock, remotes, github, Arc::new(GlabCli), desktop, tailscale)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_forges(
        config: Config,
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        remotes: Arc<dyn Remotes>,
        github: Arc<dyn GitHub>,
        gitlab: Arc<dyn GitLab>,
        desktop: Arc<dyn Desktop>,
        tailscale: Arc<dyn TailscaleRunner>,
    ) -> Arc<App> {
        let upstreams = configured_upstreams(&config, &store);
        App::assemble(config, store, t3, clock, upstreams, Outside { remotes, github, gitlab, desktop, tailscale })
    }

    pub fn build(
        config: Config,
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        remotes: Arc<dyn Remotes>,
        upstreams: Arc<UpstreamManager>,
    ) -> Arc<App> {
        App::assemble(
            config,
            store,
            t3,
            clock,
            upstreams,
            Outside {
                remotes,
                github: Arc::new(GhCli::default()),
                gitlab: Arc::new(GlabCli),
                desktop: platform_desktop(),
                tailscale: Arc::new(TailscaleCli::from_env()),
            },
        )
    }

    fn assemble(
        config: Config,
        store: Arc<Store>,
        t3: Arc<dyn T3Client>,
        clock: Arc<dyn Clock>,
        upstreams: Arc<UpstreamManager>,
        Outside { remotes, github, gitlab, desktop, tailscale }: Outside,
    ) -> Arc<App> {
        let runs = Arc::new(Semaphore::new(config.max_concurrent_runs));
        let slots_runs = Arc::new(Semaphore::new(config.max_concurrent_runs));
        let wf = Wf::new(
            store.clone(),
            t3.clone(),
            clock.clone(),
            Arc::new(config),
            remotes,
            github,
            gitlab,
            upstreams.clone(),
        );
        let cached: Vec<Value> =
            store.meta_get(TOOLS_CACHE).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let generation = upstreams.generation();
        let catalog =
            Arc::new(Catalog::build_with(&cached, &upstreams.cached_tools()).with_notes(&upstreams.login_notes()));
        Arc::new(App {
            drain: wf.drain.clone(),
            store,
            t3,
            clock,
            wf,
            upstreams,
            desktop,
            tailscale,
            openvsx: Arc::new(crate::theme::openvsx::OpenVsx::new()),
            csrf: csrf_token(),
            stopping: tokio::sync::watch::channel(false).0,
            built: RwLock::new(Built { catalog, t3_tools: Arc::new(cached), generation }),
            last_refresh: Mutex::new(None),
            warming: tokio::sync::Mutex::new(()),
            ts_host_cache: Mutex::new(None),
            started: Instant::now(),
            runs,
            queued: AtomicUsize::new(0),
            slots_runs,
        })
    }

    pub async fn open_link(&self, link: &str) -> anyhow::Result<Value> {
        let url = app_link(link).ok_or_else(|| anyhow::anyhow!("not a T3 thread link: {link:?}"))?;
        let opened = self.config().board.open_links == OpenLinks::Desktop && self.desktop.open(&url).await;
        Ok(json!({"opened": opened}))
    }

    pub fn config(&self) -> Arc<Config> {
        self.wf.config()
    }

    pub fn catalog(&self) -> Arc<Catalog> {
        self.built.read().unwrap().catalog.clone()
    }

    fn rebuild(&self, t3_tools: Option<Vec<Value>>) -> Arc<Catalog> {
        let generation = self.upstreams.generation();
        let upstream_tools = self.upstreams.cached_tools();
        let t3_tools = t3_tools.map(Arc::new).unwrap_or_else(|| self.built.read().unwrap().t3_tools.clone());
        let catalog =
            Arc::new(Catalog::build_with(&t3_tools, &upstream_tools).with_notes(&self.upstreams.login_notes()));
        *self.built.write().unwrap() = Built { catalog: catalog.clone(), t3_tools, generation };
        catalog
    }

    async fn refresh_t3(&self) -> Result<usize, String> {
        *self.last_refresh.lock().unwrap() = Some(Instant::now());
        let tools = self.t3.list_tools().await.map_err(|e| e.to_string())?;
        if tools.is_empty() {
            return Ok(self.catalog().t3_names.len());
        }
        let _ = self.store.meta_set(TOOLS_CACHE, &Value::Array(tools.clone()).to_string());
        Ok(self.rebuild(Some(tools)).t3_names.len())
    }

    fn rebuild_if_stale(&self) {
        if self.built.read().unwrap().generation != self.upstreams.generation() {
            self.rebuild(None);
        }
    }

    pub async fn refresh_catalog(&self) -> Result<usize, String> {
        let (_, t3) = tokio::join!(self.upstreams.refresh(), self.refresh_t3());
        self.rebuild_if_stale();
        t3
    }

    pub async fn refresh_t3_catalog(&self) -> Result<usize, String> {
        let t3 = self.refresh_t3().await;
        self.rebuild_if_stale();
        t3
    }

    pub async fn refresh_upstreams(&self) {
        for (name, r) in self.upstreams.refresh().await {
            if let Err(e) = r {
                tracing::debug!(upstream = %name, "upstream refresh failed: {e}");
            }
        }
        self.rebuild_if_stale();
    }

    async fn warm_t3(&self) {
        if !self.catalog().t3_names.is_empty() {
            return;
        }
        let _one = self.warming.lock().await;
        let stale = self.last_refresh.lock().unwrap().is_none_or(|t| t.elapsed() >= REFRESH_BACKOFF);
        if stale && self.catalog().t3_names.is_empty() {
            let _ = self.refresh_t3().await;
        }
    }

    async fn catalog_for_run(&self, t3: bool) -> Arc<Catalog> {
        if t3 {
            self.warm_t3().await;
        }
        if !self.upstreams.namespaces().is_empty() {
            let _ = self.upstreams.tools_for_run(RUN_CONNECT_WAIT).await;
        }
        let built = self.built.read().unwrap();
        if built.generation == self.upstreams.generation() {
            return built.catalog.clone();
        }
        drop(built);
        self.rebuild(None)
    }

    pub fn redact(&self, text: String) -> String {
        self.wf.redact(text)
    }

    pub(crate) fn redact_value(&self, value: Value) -> Value {
        self.wf.redact_value(value)
    }

    pub(crate) fn redact_board_value(&self, value: Value) -> Value {
        self.wf.redact_board_value(value)
    }

    pub(crate) fn wall_limit(&self, timeout_ms: Option<u64>) -> Duration {
        self.limits(timeout_ms).wall
    }

    pub(crate) async fn acquire_slots_permit(&self) -> Result<OwnedSemaphorePermit, String> {
        self.acquire_permit(&self.slots_runs, None, "slot resolutions").await
    }

    fn limits(&self, timeout_ms: Option<u64>) -> Limits {
        let config = self.config();
        let ms = timeout_ms.unwrap_or(config.default_timeout_ms).clamp(MIN_TIMEOUT_MS, config.max_timeout_ms);
        Limits {
            memory: sandbox::MEMORY_LIMIT,
            cpu: Duration::from_millis(config.cpu_budget_ms),
            wall: Duration::from_millis(ms),
        }
    }

    async fn run_slot(&self) -> Result<OwnedSemaphorePermit, String> {
        self.acquire_permit(&self.runs, Some(&self.queued), "runs").await
    }

    async fn acquire_permit(
        &self,
        sem: &Arc<Semaphore>,
        queued: Option<&AtomicUsize>,
        what: &str,
    ) -> Result<OwnedSemaphorePermit, String> {
        if let Ok(p) = sem.clone().try_acquire_owned() {
            return Ok(p);
        }
        struct QueuedGuard<'a>(&'a AtomicUsize);
        impl Drop for QueuedGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::Relaxed);
            }
        }
        let _queued = queued.map(|q| {
            q.fetch_add(1, Ordering::Relaxed);
            QueuedGuard(q)
        });
        let config = self.config();
        let wait = Duration::from_millis(config.run_queue_ms);
        let got = tokio::time::timeout(wait, sem.clone().acquire_owned()).await;
        drop(_queued);
        match got {
            Ok(Ok(p)) => Ok(p),
            _ => Err(format!(
                "inspan is busy: {} {what} are in progress and none finished within {} ms; retry shortly",
                config.max_concurrent_runs, config.run_queue_ms
            )),
        }
    }

    pub fn session_ns(session: Option<String>, caller: Option<&str>) -> String {
        nonempty(session).unwrap_or_else(|| match caller {
            Some(c) => format!("thread:{c}"),
            None => "default".into(),
        })
    }

    pub async fn execute(self: &Arc<Self>, req: ExecuteRequest) -> ToolOutput {
        let namespaces = self.upstreams.namespaces();
        let typesafe = self.typesafe_in_sandbox(&namespaces);
        let globals = exec_globals(&namespaces, typesafe);
        let js = match js::prepare(&req.code) {
            Ok(j) => j,
            Err(e) => return error_output(&e, Vec::new(), &globals),
        };
        let caller = nonempty(req.caller);
        let caller_from_arg = req.caller_from_arg && caller.is_some();
        if caller_from_arg {
            match self.store.triage_live() {
                Ok(true) => {
                    return error_output(
                        "X-T3-Thread header is required instead of the `thread` argument while a read-only DAG triage or launch resolver is running",
                        Vec::new(),
                        &globals,
                    );
                }
                Err(e) => return error_output(&format!("store: {e}"), Vec::new(), &globals),
                Ok(false) => {}
            }
        }
        let ns = App::session_ns(req.session, caller.as_deref());
        let keep_vars = matches!(self.triage_blocks_vars(caller.as_deref(), caller_from_arg), Ok(false));
        let vars = if keep_vars {
            self.store.kv_get(&ns, VARS_KEY).ok().flatten().filter(Value::is_object).unwrap_or_else(|| json!({}))
        } else {
            json!({})
        };
        let catalog = self.catalog_for_run(false).await;
        let names = serde_json::to_string(&catalog.t3_names).unwrap_or_else(|_| "[]".into());
        let upstreams: Vec<Value> = namespaces.iter().map(|n| json!([n, aliases(&catalog.tools_of(n))])).collect();
        let caller_for_save = caller.clone();
        let host = Arc::new(ExecHost {
            app: self.clone(),
            caller,
            caller_from_arg,
            reported: req.reported,
            ns: ns.clone(),
            catalog,
        });
        let _slot = match self.run_slot().await {
            Ok(p) => p,
            Err(e) => return error_output(&e, Vec::new(), &globals),
        };
        let out = sandbox::run(Run {
            js,
            prelude: EXEC_PRELUDE,
            globals: vec![
                ("__names", names),
                ("__upstreams", Value::Array(upstreams).to_string()),
                ("__typesafe", crate::typesafe_sandbox::room(typesafe).to_string()),
                ("vars", vars.to_string()),
            ],
            host,
            limits: self.limits(req.timeout_ms),
            keep_vars,
        })
        .await;
        let mut logs: Vec<String> = out.logs.into_iter().map(|l| self.redact(l)).collect();
        if let Some(v) = out.vars {
            match self.triage_blocks_vars(caller_for_save.as_deref(), caller_from_arg) {
                Ok(true) => {}
                Err(e) => logs.push(format!("[inspan] vars not saved: {e}")),
                Ok(false) => {
                    if v.to_string().len() > MAX_VALUE {
                        logs.push("[inspan] vars not saved: over 1 MB serialized".into());
                    } else if let Err(e) = self.store.kv_set(&ns, VARS_KEY, &v, &iso(self.clock.now())) {
                        logs.push(format!("[inspan] vars not saved: {e}"));
                    }
                }
            }
        }
        let output = match out.result {
            Ok(v) => ToolOutput { is_error: false, text: truncate::render(self.redact_value(v), logs) },
            Err(e) => error_output(&self.redact(e), logs, &globals),
        };
        ToolOutput { text: self.redact(output.text), ..output }
    }

    pub async fn search(self: &Arc<Self>, code: &str) -> ToolOutput {
        let js = match js::prepare(code) {
            Ok(j) => j,
            Err(e) => return error_output(&e, Vec::new(), SEARCH_GLOBALS),
        };
        let catalog = self.catalog_for_run(true).await;
        let _slot = match self.run_slot().await {
            Ok(p) => p,
            Err(e) => return error_output(&e, Vec::new(), SEARCH_GLOBALS),
        };
        let listed = if self.typesafe_in_sandbox(&self.upstreams.namespaces()) {
            catalog.json_with(&[crate::catalog::typesafe_ask()])
        } else {
            catalog.json.clone()
        };
        let out = sandbox::run(Run {
            js,
            prelude: SEARCH_PRELUDE,
            globals: vec![("catalog", listed)],
            host: Arc::new(NoHost),
            limits: self.limits(None),
            keep_vars: false,
        })
        .await;
        let logs: Vec<String> = out.logs.into_iter().map(|l| self.redact(l)).collect();
        let output = match out.result {
            Ok(v) => ToolOutput { is_error: false, text: truncate::render(self.redact_value(v), logs) },
            Err(e) => error_output(&self.redact(e), logs, SEARCH_GLOBALS),
        };
        ToolOutput { text: self.redact(output.text), ..output }
    }

    fn spawn_ask_poll(self: &Arc<Self>, seq: i64) {
        let app = self.clone();
        let every = Duration::from_secs(self.config().board.ask_poll_secs.max(1));
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                match app.wf.check_asks(Some(seq)).await {
                    Ok(false) => break,
                    Ok(true) => {}
                    Err(e) => tracing::warn!("ask q{seq} check failed: {}", app.redact(e.to_string())),
                }
                if !app.wf.ask_poll_due(seq) {
                    break;
                }
            }
        });
    }

    pub async fn ask(self: &Arc<Self>, question: &str) -> anyhow::Result<Value> {
        let (app, question) = (self.clone(), question.to_string());
        self.wf
            .detached("ask", move |_| async move {
                let v = app.wf.ask_inline(&question).await?;
                if v["local"].is_null() {
                    app.spawn_ask_poll(v["seq"].as_i64().unwrap_or_default());
                }
                Ok(v)
            })
            .await
    }

    pub async fn theme_ask(
        self: &Arc<Self>,
        request: &str,
        based_on: Option<&str>,
        file: &ThemeFile,
    ) -> anyhow::Result<Value> {
        let (app, request, based_on, file) =
            (self.clone(), request.to_string(), based_on.map(str::to_string), file.clone());
        self.wf
            .detached("theme ask", move |_| async move {
                let v = app.wf.theme_ask_inline(&request, based_on.as_deref(), &file).await?;
                if let Some(seq) = v["seq"].as_i64() {
                    app.spawn_ask_poll(seq);
                }
                Ok(v)
            })
            .await
    }

    pub async fn theme_session(
        self: &Arc<Self>,
        request: &str,
        based_on: Option<&str>,
        file: &ThemeFile,
    ) -> anyhow::Result<Value> {
        let (app, request, based_on, file) =
            (self.clone(), request.to_string(), based_on.map(str::to_string), file.clone());
        self.wf
            .detached("theme session", move |_| async move {
                let (session, seq) = app.wf.theme_session_inline(&request, based_on.as_deref(), &file).await?;
                if let Some(seq) = seq {
                    app.spawn_ask_poll(seq);
                }
                if session.thread.is_some() {
                    app.spawn_theme_session_poll(&session.id);
                }
                Ok(serde_json::to_value(session)?)
            })
            .await
    }

    pub async fn theme_session_turn(self: &Arc<Self>, id: &str, body: ThemeTurnBody) -> anyhow::Result<Value> {
        let (app, id) = (self.clone(), id.to_string());
        self.wf
            .detached("theme session turn", move |_| async move {
                let session = app.wf.theme_session_turn(&id, &body).await?;
                app.spawn_theme_session_poll(&id);
                Ok(serde_json::to_value(session)?)
            })
            .await
    }

    fn spawn_theme_session_poll(self: &Arc<Self>, id: &str) {
        let (app, id) = (self.clone(), id.to_string());
        let every = Duration::from_secs(self.config().board.ask_poll_secs.max(1));
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                match app.wf.check_theme_sessions(Some(&id)).await {
                    Ok(false) => break,
                    Ok(true) => {}
                    Err(e) => tracing::warn!("theme session {id} check failed: {}", app.redact(e.to_string())),
                }
            }
        });
    }

    pub async fn resolve_launch_lines(
        self: &Arc<Self>,
        lines: Vec<(String, Option<String>)>,
    ) -> anyhow::Result<Vec<Value>> {
        self.resolve_launch_batch(lines.into_iter().map(Into::into).collect()).await
    }

    pub(crate) async fn resolve_launch_batch(
        self: &Arc<Self>,
        lines: Vec<crate::launch_line::ResolveLine>,
    ) -> anyhow::Result<Vec<Value>> {
        let app = self.clone();
        let v = self
            .wf
            .detached("launch resolve", move |_| async move {
                let (seq, pending) =
                    app.wf.start_launch_resolve_inline(lines).await.map_err(|e| match e.downcast::<Carded>() {
                        Ok(c) => anyhow::Error::new(Carded(app.redact(c.0))),
                        Err(e) => anyhow::anyhow!(app.redact(format!("{e:#}"))),
                    })?;
                if let Some(seq) = seq {
                    app.spawn_ask_poll(seq);
                }
                Ok(json!({"lines": pending}))
            })
            .await?;
        Ok(serde_json::from_value(v["lines"].clone())?)
    }

    pub async fn start_flow_triage(self: &Arc<Self>) -> anyhow::Result<Value> {
        let app = self.clone();
        self.wf
            .detached("triage", move |wf| async move {
                let v = wf.start_flow_triage_inline().await?;
                if let Some(seq) = v["seq"].as_i64() {
                    app.spawn_ask_poll(seq);
                }
                Ok(v)
            })
            .await
    }

    fn cached_tailscale_host_login(&self) -> Option<Result<Option<String>, String>> {
        let base_ttl = self.tailscale.cache_ttl();
        if base_ttl.is_zero() {
            return None;
        }
        let guard = self.ts_host_cache.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.as_ref()?;
        let ttl = if entry.result.is_ok() { base_ttl } else { base_ttl.min(Duration::from_secs(10)) };
        (entry.checked_at.elapsed() < ttl).then(|| entry.result.clone())
    }

    pub fn tailscale_host_login(&self) -> Result<Option<String>, String> {
        if let Some(hit) = self.cached_tailscale_host_login() {
            return hit;
        }
        let res = match self.tailscale.status() {
            Ok(st) if !st.is_running() => Err(format!(
                "Tailscale is not running (BackendState: {})",
                st.backend_state.as_deref().unwrap_or("unknown")
            )),
            Ok(st) => Ok(st.host_login),
            Err(e) => Err(format!("{e:#}")),
        };
        if !self.tailscale.cache_ttl().is_zero() {
            *self.ts_host_cache.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(CachedHostLogin { checked_at: Instant::now(), result: res.clone() });
        }
        res
    }

    pub async fn tailscale_host_login_async(self: &Arc<Self>) -> Result<Option<String>, String> {
        if let Some(hit) = self.cached_tailscale_host_login() {
            return hit;
        }
        let app = self.clone();
        tokio::task::spawn_blocking(move || app.tailscale_host_login())
            .await
            .unwrap_or_else(|e| Err(format!("tailscale status task failed: {e}")))
    }

    fn remote_health_with(&self, ts_login: Option<Result<Option<String>, String>>) -> Value {
        let active_sessions = self.store.board_sessions_active(&iso(self.clock.now())).map(|s| s.len()).unwrap_or(0);
        let config = self.config();
        let Some((cfg, origin)) = config.board.active_remote_config() else {
            return json!({
                "mode": "off",
                "enabled": false,
                "origin": Value::Null,
                "requirePairing": false,
                "activeSessions": active_sessions,
            });
        };
        match cfg.mode {
            RemoteMode::Off => json!({
                "mode": "off",
                "enabled": false,
                "origin": Value::Null,
                "requirePairing": false,
                "activeSessions": active_sessions,
            }),
            RemoteMode::Pairing => json!({
                "mode": "pairing",
                "enabled": true,
                "origin": origin.canonical(),
                "requirePairing": true,
                "activeSessions": active_sessions,
            }),
            RemoteMode::Tailscale => {
                if !cfg.allow_users.is_empty() {
                    json!({
                        "mode": "tailscale",
                        "enabled": true,
                        "origin": origin.canonical(),
                        "requirePairing": cfg.require_pairing,
                        "allowUsers": cfg.allow_users,
                        "allowUsersSource": "config",
                        "hostLogin": Value::Null,
                        "tailscaleError": Value::Null,
                        "activeSessions": active_sessions,
                    })
                } else {
                    let lookup = ts_login.unwrap_or_else(|| self.tailscale_host_login());
                    match lookup {
                        Ok(Some(login)) => json!({
                            "mode": "tailscale",
                            "enabled": true,
                            "origin": origin.canonical(),
                            "requirePairing": cfg.require_pairing,
                            "allowUsers": [login],
                            "allowUsersSource": "tailscale",
                            "hostLogin": login,
                            "tailscaleError": Value::Null,
                            "activeSessions": active_sessions,
                        }),
                        Ok(None) => json!({
                            "mode": "tailscale",
                            "enabled": true,
                            "origin": origin.canonical(),
                            "requirePairing": cfg.require_pairing,
                            "allowUsers": [],
                            "allowUsersSource": "unavailable",
                            "hostLogin": Value::Null,
                            "tailscaleError": "Tailscale status did not report a host user login",
                            "activeSessions": active_sessions,
                        }),
                        Err(e) => json!({
                            "mode": "tailscale",
                            "enabled": true,
                            "origin": origin.canonical(),
                            "requirePairing": cfg.require_pairing,
                            "allowUsers": [],
                            "allowUsersSource": "unavailable",
                            "hostLogin": Value::Null,
                            "tailscaleError": e,
                            "activeSessions": active_sessions,
                        }),
                    }
                }
            }
        }
    }

    fn health_with_remote(&self, remote: Value) -> Value {
        let last_pass = self.store.meta_get(LAST_PASS).ok().flatten();
        let config = self.config();
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "uptimeSecs": self.started.elapsed().as_secs(),
            "t3": self.t3.status(),
            "tools": self.catalog().t3_names.len(),
            "watcher": {
                "lastPass": last_pass,
                "alive": self.wf.watcher_alive(),
                "intervalSecs": config.watcher_interval_secs,
            },
            "runs": {
                "running": config.max_concurrent_runs - self.runs.available_permits(),
                "queued": self.queued.load(Ordering::Relaxed),
                "max": config.max_concurrent_runs,
                "calls": self.drain.in_flight(),
                "draining": self.drain.draining(),
            },
            "store": self.store.path().display().to_string(),
            "upstreams": self.upstreams.status(),
            "jiraSites": self.wf.bound_sites(),
            "update": self.wf.update_view(),
            "skills": self.wf.skills_view(),
            "remote": remote,
        })
    }

    pub fn health(&self) -> Value {
        self.health_with_remote(self.remote_health_with(None))
    }

    pub async fn health_async(self: &Arc<Self>) -> Value {
        let ts_login = if self
            .config()
            .board
            .active_remote_config()
            .is_some_and(|(cfg, _)| cfg.mode == RemoteMode::Tailscale && cfg.allow_users.is_empty())
        {
            Some(self.tailscale_host_login_async().await)
        } else {
            None
        };
        self.health_with_remote(self.remote_health_with(ts_login))
    }

    fn triage_blocks_vars(&self, caller: Option<&str>, caller_from_arg: bool) -> Result<bool, String> {
        let store_err = |e: anyhow::Error| format!("store: {e}");
        let caller = caller.filter(|c| !c.is_empty());
        if let Some(c) = caller
            && self.store.read_only_thread(c).map_err(store_err)?
        {
            return Ok(true);
        }
        if caller.is_none() || caller_from_arg {
            return self.store.triage_live().map_err(store_err);
        }
        Ok(false)
    }

    async fn host_op(&self, op: &str, args: Value, ctx: &ExecHost) -> Result<Value, String> {
        let store_err = |e: anyhow::Error| format!("store: {e}");
        let caller = ctx.caller.as_deref().filter(|c| !c.is_empty());
        let reported = &ctx.reported;
        let ns = ctx.ns.as_str();
        let catalog = ctx.catalog.as_ref();
        const TRIAGE_ANON_READ_ONLY: &[&str] = &[
            "mem.get",
            "mem.list",
            "wf.flow",
            "wf.board",
            "wf.cards",
            "wf.feed",
            "wf.show",
            "wf.slot",
            "wf.slots",
            "wf.skill",
            "wf.usageStats",
            "wf.limits",
            "wf.status",
            "wf.theme.read",
        ];
        if let Some(c) = caller
            && self.store.read_only_thread(c).map_err(store_err)?
        {
            return Err(
                "triage and launch resolver scratch threads are read-only; no inspan tool or wf operations are allowed"
                    .into(),
            );
        }
        if ctx.caller_from_arg && self.store.triage_live().map_err(store_err)? {
            return Err(
                "X-T3-Thread header is required instead of the `thread` argument while a read-only DAG triage or launch resolver is running"
                    .into(),
            );
        }
        if caller.is_none() && !TRIAGE_ANON_READ_ONLY.contains(&op) && self.store.triage_live().map_err(store_err)? {
            return Err(
                "caller thread id is required for tool and write operations while a read-only DAG triage or launch resolver is running"
                    .into(),
            );
        }
        let pick_ns = |args: &Value| -> Result<String, String> {
            match &args["ns"] {
                Value::Null => Ok(ns.to_string()),
                Value::String(s) if !s.trim().is_empty() && s.len() <= 200 => Ok(s.clone()),
                _ => Err("mem.ns(name): name must be a non-empty string of at most 200 chars".into()),
            }
        };
        let key = |args: &Value, method: &str| -> Result<String, String> {
            match args["key"].as_str() {
                Some(k) if !k.is_empty() && k.len() <= 512 => Ok(k.to_string()),
                _ => Err(format!("mem.{method}(key): key must be a non-empty string of at most 512 chars")),
            }
        };
        match op {
            "call" => {
                let (ns, tool) = match args["qualified"].as_str() {
                    Some(q) => split_qualified(q).ok_or_else(|| {
                        format!(
                            "tools.call(name): name must be \"<namespace>.<tool>\", got {q:?}; namespaces are {}",
                            self.namespace_list()
                        )
                    })?,
                    None => (args["ns"].as_str().unwrap_or_default(), args["name"].as_str().unwrap_or_default()),
                };
                self.call_tool(ns, tool, args.get("input"), caller, catalog).await
            }
            "mem.get" => {
                let (ns, key) = (pick_ns(&args)?, key(&args, "get")?);
                self.store.kv_get(&ns, &key).map(|v| v.unwrap_or(Value::Null)).map_err(store_err)
            }
            "mem.set" => {
                let (ns, key) = (pick_ns(&args)?, key(&args, "set")?);
                if key == VARS_KEY {
                    return Err(format!("{VARS_KEY} is reserved for vars; assign to vars instead"));
                }
                let value =
                    args.get("value").ok_or("mem.set(key, value): value must be JSON-serializable, not undefined")?;
                if value.to_string().len() > MAX_VALUE {
                    return Err("mem.set: value is over 1 MB serialized".into());
                }
                self.store.kv_set(&ns, &key, value, &iso(self.clock.now())).map_err(store_err)?;
                Ok(Value::Null)
            }
            "mem.del" => {
                let (ns, key) = (pick_ns(&args)?, key(&args, "del")?);
                self.store.kv_del(&ns, &key).map(Value::Bool).map_err(store_err)
            }
            crate::typesafe_sandbox::ASK_OP => Ok(self.wf.typesafe_sandbox_ask(args).await),
            "mem.list" => {
                let ns = pick_ns(&args)?;
                let prefix = args["prefix"].as_str().unwrap_or("");
                let keys = self.store.kv_list(&ns, prefix).map_err(store_err)?;
                Ok(json!(keys.into_iter().filter(|k| k != VARS_KEY).collect::<Vec<_>>()))
            }
            other => match other.strip_prefix("wf.") {
                Some(method @ "reviewDuplicates") if ctx.caller_from_arg => {
                    self.wf.dispatch_from(method, None, reported, args).await.map_err(|e| e.to_string())
                }
                Some(method) => self.wf.dispatch_from(method, caller, reported, args).await.map_err(|e| e.to_string()),
                None => Err(format!("unknown host operation {other}")),
            },
        }
    }
}

impl App {
    pub(crate) fn typesafe_in_sandbox(&self, namespaces: &[String]) -> bool {
        self.config().typesafe.in_sandbox() && !namespaces.iter().any(|n| n == crate::typesafe_sandbox::NAMESPACE)
    }

    fn namespace_list(&self) -> String {
        let mut all = vec![T3_NAMESPACE.to_string()];
        all.extend(self.upstreams.namespaces());
        all.join(", ")
    }

    async fn call_tool(
        &self,
        ns: &str,
        tool: &str,
        input: Option<&Value>,
        caller: Option<&str>,
        catalog: &Catalog,
    ) -> Result<Value, String> {
        if ns == T3_NAMESPACE {
            return self.call_t3(tool, input, caller, catalog).await;
        }
        if !self.upstreams.is_namespace(ns) {
            return Err(format!("unknown namespace {ns:?}; namespaces are {}", self.namespace_list()));
        }
        let input = object_input(&qualified(ns, tool), input)?;
        let value = self.upstreams.call(ns, tool, input).await.map_err(|e| e.to_string())?;
        Ok(self.redact_value(value))
    }

    async fn call_t3(
        &self,
        name: &str,
        input: Option<&Value>,
        caller: Option<&str>,
        catalog: &Catalog,
    ) -> Result<Value, String> {
        let warmed;
        let catalog = if catalog.t3_names.is_empty() {
            self.warm_t3().await;
            warmed = self.catalog();
            &*warmed
        } else {
            catalog
        };
        let resolved = if catalog.t3_names.is_empty() || catalog.t3_names.contains(name) {
            name.to_string()
        } else if catalog.t3_names.contains(&format!("t3_{name}")) {
            format!("t3_{name}")
        } else {
            return Err(format!("unknown T3 tool {name:?}; use the search tool to find the right name"));
        };
        if self.config().deny.contains(&resolved) {
            return Err(format!("{resolved} is denied by the inspan deny list; do not retry it"));
        }
        let input = object_input(&format!("t3.{resolved}"), input)?;
        if resolved == "t3_thread_organize"
            && let Some(me) = caller.filter(|me| crate::self_settle::targets_caller(me, &input))
        {
            if input["action"] == "settle" {
                return self.wf.settle_self(me).await.map(|v| self.redact_value(v)).map_err(|e| e.to_string());
            }
            if input["action"] == "unsettle" {
                self.wf.cancel_self_settle(me).await.map_err(|e| e.to_string())?;
            }
        }
        let child =
            (resolved == "t3_thread_launch").then(|| input["message"].as_str().and_then(child_target)).flatten();
        let _binding = if let Some(target) = &child {
            let guard = self.wf.binding_guard(&target.parent).await;
            self.wf.check_worker_launch(target, &input["modelSelection"]).await.map_err(|e| e.to_string())?;
            Some(guard)
        } else {
            None
        };
        let value = self.t3.call(&resolved, input).await.map_err(|e| e.to_string())?;
        if let Some(target) = child
            && let Err(e) =
                self.wf.note_child_launch(&target.parent, &target.label, target.launch_id.as_deref(), &value).await
        {
            tracing::warn!("t3_thread_launch succeeded, but recording its thread on a pending link failed: {e:#}");
        }
        Ok(self.redact_value(value))
    }
}

struct ExecHost {
    app: Arc<App>,
    caller: Option<String>,
    caller_from_arg: bool,
    reported: crate::wf_slots::Reported,
    ns: String,
    catalog: Arc<Catalog>,
}

impl Host for ExecHost {
    fn call(&self, op: String, args: Value) -> BoxFut<'static, Result<Value, String>> {
        let ctx = ExecHost {
            app: self.app.clone(),
            caller: self.caller.clone(),
            caller_from_arg: self.caller_from_arg,
            reported: self.reported.clone(),
            ns: self.ns.clone(),
            catalog: self.catalog.clone(),
        };
        Box::pin(async move { ctx.app.host_op(&op, args, &ctx).await.map_err(|e| ctx.app.redact(e)) })
    }
}

#[test]
fn typesafe_releases_queued_asks_only_when_their_bytes_fit() {
    let rt = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&rt).unwrap();
    context.with(|ctx| {
        let room = crate::typesafe_sandbox::room(true);
        ctx.eval::<(), _>(format!("globalThis.__typesafe = {room}")).unwrap();
        ctx.eval::<(), _>(
            r#"
            globalThis.__names = globalThis.__upstreams = [];
            let now = 1000;
            Date.now = () => now;
            const pending = [];
            globalThis.__host = (op, json) => new Promise(resolve => {
                pending.push({ resolve, askedAt: JSON.parse(json)[0] });
            });
            "#,
        )
        .unwrap();
        ctx.eval::<(), _>(EXEC_PRELUDE).unwrap();
        let asks = ctx
            .eval::<rquickjs::Promise, _>(
                r#"(async () => {
                    const state = Array(120).fill("x".repeat(100_000));
                    const ask = () => typesafe.ask({ state, questions: { q: { type: "noul" } } });
                    const first = ask();
                    ask();
                    ask();
                    const sent = pending.length;
                    now += 2000;
                    pending[0].resolve(JSON.stringify({ ok: true, value: { answer: true } }));
                    await first;
                    return [sent, pending.length, pending[2]?.askedAt ?? 0];
                })()"#,
            )
            .unwrap();
        assert_eq!(asks.finish::<Vec<usize>>().unwrap(), [2, 3, 1000]);
    });
}
