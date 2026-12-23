use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{Shared, join_all};
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::config::{configured_secrets, resolve, resolve_reference, sole_reference, validate_name};
use super::grants::{Grant, GrantStore, needs_login, secret_forms};
use super::oauth::{Prompt, SignIn};
use super::{
    BACKOFF_MAX, BACKOFF_MIN, BoxFut, CONNECT_TIMEOUT, Connector, ERROR_CHARS, McpConnector, ResolvedTransport, Secret,
    T3_NAMESPACE, ToolDef, ToolFilter, Upstream, UpstreamConfig, UpstreamError, UpstreamState, UpstreamStatus,
    describe, qualified, redact_json, redact_secrets, server_info,
};
use crate::t3::truncate_chars;

type Conn = Arc<dyn Upstream>;
type ConnectFut = Shared<BoxFut<'static, Result<Conn, UpstreamError>>>;

pub const MAX_TIMEOUTS: u32 = 3;
const BACKSTOP_GRACE: Duration = Duration::from_millis(250);

pub fn connect_budget(config: &UpstreamConfig) -> Duration {
    CONNECT_TIMEOUT.max(Duration::from_millis(config.timeout_ms))
}

pub struct Redactor {
    secrets: Vec<Secret>,
    conns: Vec<Conn>,
}

impl Redactor {
    pub fn apply(&self, text: String) -> String {
        let mut out = redact_secrets(text, &self.secrets);
        for c in &self.conns {
            out = c.redact(out);
        }
        out
    }

    pub(crate) fn secret_values(&self) -> Vec<String> {
        self.secrets.iter().map(|s| s.expose().to_string()).collect()
    }
}

pub struct UpstreamManager {
    inner: Arc<Inner>,
}

/// How a finished sign-in left its upstream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    pub state: UpstreamState,
    pub tools: usize,
    pub error: Option<String>,
}

struct Inner {
    connector: Arc<dyn Connector>,
    grants: GrantStore,
    sign_ins: AtomicU64,
    slots: Vec<Slot>,
    generation: AtomicU64,
    closed: AtomicBool,
}

struct Slot {
    config: UpstreamConfig,
    filter: ToolFilter,
    state: Mutex<SlotState>,
    /// Held while the saved grant changes, so a sign-in that a logout stopped can't save its grant after it.
    grant_change: Mutex<()>,
}

#[derive(Default)]
struct SlotState {
    conn: Option<Conn>,
    connecting: Option<ConnectFut>,
    tools: Option<Vec<ToolDef>>,
    state: UpstreamState,
    failures: u32,
    timeouts: u32,
    restarts: u32,
    connect_started: Option<Instant>,
    last_error: Option<String>,
    retry_at: Option<(Instant, String)>,
    secrets: Vec<Secret>,
    server: Option<Value>,
    described: Option<String>,
    login: Option<String>,
    /// Goes up when a sign-in or a logout replaces the grant, so a connect started before it is dropped.
    epoch: u64,
    /// The grant the last connect used.
    tried: Option<String>,
    signing_in: Option<(u64, oneshot::Sender<()>)>,
}

/// What failed: a live connection, or a connect started in an epoch.
#[derive(Clone, Copy)]
enum Source<'a> {
    Conn(&'a Conn),
    Connect(u64),
}

/// One running sign-in. Dropping it before `done` records that it was cancelled.
struct Turn {
    inner: Arc<Inner>,
    idx: usize,
    id: u64,
    done: bool,
}

impl Turn {
    fn fail(&mut self, reason: &str) {
        self.done = true;
        self.inner.end_sign_in(self.idx, self.id, Some(reason));
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if !self.done {
            self.inner.end_sign_in(self.idx, self.id, Some("the sign-in was cancelled"));
        }
    }
}

fn same(a: &Conn, b: &Conn) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

fn backoff_delay(failures: u32) -> Duration {
    if failures <= 1 {
        return Duration::ZERO;
    }
    let shift = (failures - 2).min(16);
    BACKOFF_MIN.saturating_mul(1 << shift).min(BACKOFF_MAX)
}

fn iso_ms(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn retry_after(delay: Duration) -> (Instant, String) {
    let wall = Timestamp::now().checked_add(SignedDuration::try_from(delay).unwrap_or_default());
    (Instant::now() + delay, iso_ms(wall.unwrap_or_else(|_| Timestamp::now())))
}

fn login_reason(name: &str, message: &str) -> String {
    let reason = message.strip_prefix(&format!("{name}: ")).unwrap_or(message);
    reason.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn with_login_note(about: Option<String>, reason: &str) -> String {
    match about {
        Some(about) => format!("{about}; needs a login: {reason}"),
        None => format!("needs a login: {reason}"),
    }
}

fn filtered(filter: &ToolFilter, tools: Vec<ToolDef>) -> Vec<ToolDef> {
    let mut seen = BTreeSet::new();
    tools.into_iter().filter(|t| seen.insert(t.name.clone())).filter(|t| filter.allows(&t.name)).collect()
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, SlotState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn name(&self) -> &str {
        &self.config.name
    }

    fn lock_grant(&self) -> MutexGuard<'_, ()> {
        self.grant_change.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Inner {
    fn enabled(&self) -> impl Iterator<Item = (usize, &Slot)> {
        self.slots.iter().enumerate().filter(|(_, s)| s.config.enabled)
    }

    fn find(&self, ns: &str) -> Option<usize> {
        self.enabled().find(|(_, s)| s.name() == ns).map(|(i, _)| i)
    }

    fn redactor(&self) -> Redactor {
        let mut secrets: Vec<Secret> = Vec::new();
        let mut conns: Vec<Conn> = Vec::new();
        for slot in &self.slots {
            let st = slot.lock();
            secrets.extend(st.secrets.iter().cloned());
            conns.extend(st.conn.iter().cloned());
        }
        secrets.sort_by_key(|s| std::cmp::Reverse(s.expose().len()));
        Redactor { secrets, conns }
    }

    fn redact(&self, text: String) -> String {
        self.redactor().apply(text)
    }

    fn redact_tool(r: &Redactor, tool: ToolDef) -> ToolDef {
        let f = |s: String| r.apply(s);
        ToolDef {
            description: r.apply(tool.description),
            input_schema: redact_json(tool.input_schema, &f),
            output_schema: tool.output_schema.map(|v| redact_json(v, &f)),
            annotations: tool.annotations.map(|v| redact_json(v, &f)),
            name: tool.name,
        }
    }

    fn redact_error(&self, e: UpstreamError) -> UpstreamError {
        e.map_message(|m| self.redact(m))
    }

    fn remember_secrets(&self, idx: usize, secrets: &[Secret]) {
        let mut st = self.slots[idx].lock();
        for s in secrets {
            if !st.secrets.iter().any(|known| known == s) {
                st.secrets.push(s.clone());
            }
        }
    }

    fn shown_tools(&self, idx: usize, tools: Vec<ToolDef>) -> Vec<ToolDef> {
        let r = self.redactor();
        filtered(&self.slots[idx].filter, tools).into_iter().map(|t| Inner::redact_tool(&r, t)).collect()
    }

    fn set_tools(&self, st: &mut SlotState, tools: Vec<ToolDef>) -> usize {
        let count = tools.len();
        if st.tools.as_ref() != Some(&tools) {
            st.tools = Some(tools);
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        count
    }

    fn install(&self, idx: usize, epoch: u64, conn: Conn, tools: Vec<ToolDef>) -> bool {
        let tools = self.shown_tools(idx, tools);
        let r = self.redactor();
        let raw = conn.status().server;
        let described = describe(raw.as_ref(), &|s| r.apply(s));
        let server = server_info(raw, &|s| r.apply(s));
        let mut st = self.slots[idx].lock();
        if st.epoch != epoch {
            return false;
        }
        if self.closed.load(Ordering::SeqCst) {
            st.connecting = None;
            return false;
        }
        let count = self.set_tools(&mut st, tools);
        tracing::info!(upstream = %self.slots[idx].name(), tools = count, "upstream connected");
        st.conn = Some(conn);
        st.connecting = None;
        st.connect_started = None;
        st.state = UpstreamState::Ready;
        st.failures = 0;
        st.timeouts = 0;
        st.retry_at = None;
        st.last_error = None;
        if st.login.take().is_some() {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        st.server = server;
        st.described = described;
        true
    }

    fn fail(&self, idx: usize, source: Source<'_>, err: UpstreamError) -> (UpstreamError, Option<Conn>) {
        let err = self.redact_error(err);
        let mut st = self.slots[idx].lock();
        let current = match source {
            Source::Conn(conn) => st.conn.as_ref().is_some_and(|c| same(c, conn)),
            Source::Connect(epoch) => st.epoch == epoch,
        };
        if !current {
            return (err, None);
        }
        let dropped = st.conn.take();
        st.connecting = None;
        st.connect_started = None;
        st.timeouts = 0;
        st.restarts = st.restarts.saturating_add(1);
        st.last_error = Some(err.message().to_string());
        if let UpstreamError::NeedsAuth(message) = &err {
            st.state = UpstreamState::NeedsAuth;
            st.retry_at = self.slots[idx].config.oauth().is_none().then(|| retry_after(BACKOFF_MAX));
            if st.login.is_none() {
                tracing::warn!(upstream = %self.slots[idx].name(), "upstream needs a login: {message}");
            }
            st.login = Some(login_reason(self.slots[idx].name(), message));
            self.generation.fetch_add(1, Ordering::SeqCst);
            return (err, dropped);
        }
        if st.login.take().is_some() {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        st.state = UpstreamState::Backoff;
        st.failures = st.failures.saturating_add(1);
        st.retry_at = Some(retry_after(backoff_delay(st.failures)));
        tracing::warn!(
            upstream = %self.slots[idx].name(),
            restarts = st.restarts,
            retry_at = %st.retry_at.as_ref().map(|r| r.1.as_str()).unwrap_or_default(),
            "upstream unavailable: {}",
            err.message()
        );
        (err, dropped)
    }

    async fn fail_and_close(&self, idx: usize, source: Source<'_>, err: UpstreamError) -> UpstreamError {
        let (err, dropped) = self.fail(idx, source, err);
        if let Some(conn) = dropped {
            conn.shutdown().await;
        }
        err
    }

    /// The saved grant for an OAuth upstream. Without one, the connect ends here and sends nothing.
    fn grant(&self, idx: usize) -> Result<Grant, UpstreamError> {
        let config = &self.slots[idx].config;
        self.remember_secrets(idx, &self.grants.secrets(&config.name));
        let found = self.grants.usable(config);
        self.slots[idx].lock().tried = found.as_ref().ok().map(|g| g.id.clone());
        found.map_err(|missing| needs_login(&config.name, &missing.to_string()))
    }

    /// Whether an OAuth upstream that waits for a sign-in has a grant it has not used yet, such as one that another
    /// inspan process saved. This reads one local file and sends nothing.
    fn untried_grant(&self, idx: usize) -> bool {
        let slot = &self.slots[idx];
        if slot.config.oauth().is_none() {
            return false;
        }
        let tried = {
            let st = slot.lock();
            if st.state != UpstreamState::NeedsAuth {
                return false;
            }
            st.tried.clone()
        };
        self.grants.usable(&slot.config).is_ok_and(|g| Some(g.id) != tried)
    }

    async fn attempt(&self, idx: usize) -> Result<(Conn, Vec<ToolDef>), UpstreamError> {
        let config = &self.slots[idx].config;
        let budget = connect_budget(config);
        let deadline = Instant::now() + budget;
        let timed_out =
            || UpstreamError::Unavailable(format!("{}: connect timed out after {} s", config.name, budget.as_secs()));
        self.remember_secrets(idx, &configured_secrets(config));
        let grant = match config.oauth() {
            Some(_) => Some(self.grant(idx)?),
            None => None,
        };
        let mut spec = resolve(config)?;
        if let Some(grant) = grant
            && let ResolvedTransport::Http { access, .. } = &mut spec.transport
        {
            *access = Some(grant.access().map_err(|why| needs_login(&config.name, &why))?);
            spec.secrets.extend(grant.secrets());
        }
        self.remember_secrets(idx, &spec.secrets);
        let conn =
            tokio::time::timeout_at(deadline, self.connector.connect(&spec)).await.map_err(|_| timed_out())??;
        match tokio::time::timeout_at(deadline, conn.list_tools()).await {
            Ok(Ok(tools)) => Ok((conn, tools)),
            Ok(Err(e)) => {
                conn.shutdown().await;
                Err(e)
            }
            Err(_) => {
                conn.shutdown().await;
                Err(timed_out())
            }
        }
    }

    async fn connect_task(self: Arc<Inner>, idx: usize, epoch: u64) -> Result<Conn, UpstreamError> {
        match self.attempt(idx).await {
            Ok((conn, tools)) => {
                if self.install(idx, epoch, conn.clone(), tools) {
                    Ok(conn)
                } else {
                    conn.shutdown().await;
                    Err(self.not_installed(idx))
                }
            }
            Err(e) => Err(self.fail_and_close(idx, Source::Connect(epoch), e).await),
        }
    }

    fn shutting_down(&self, idx: usize) -> UpstreamError {
        UpstreamError::Unavailable(format!("{}: the service is shutting down", self.slots[idx].name()))
    }

    fn not_installed(&self, idx: usize) -> UpstreamError {
        if self.closed.load(Ordering::SeqCst) {
            return self.shutting_down(idx);
        }
        UpstreamError::Unavailable(format!(
            "{}: its sign-in changed during the connect; try again",
            self.slots[idx].name()
        ))
    }

    fn fail_fast(&self, idx: usize, st: &SlotState, on_call: bool, untried: bool) -> Option<UpstreamError> {
        if self.slots[idx].config.oauth().is_some() && st.state == UpstreamState::NeedsAuth {
            let reason = st.login.as_deref().unwrap_or("not signed in");
            let name = self.slots[idx].name();
            return (!untried).then(|| UpstreamError::NeedsAuth(format!("{name} needs a login: {reason}")));
        }
        let (at, iso) = st.retry_at.as_ref()?;
        let due = Instant::now() >= *at;
        let name = self.slots[idx].name();
        let last = st.last_error.clone().unwrap_or_default();
        match st.state {
            UpstreamState::Backoff if !due => {
                Some(UpstreamError::Unavailable(format!("{name} is unavailable (retry at {iso}): {last}")))
            }
            UpstreamState::NeedsAuth if !(due && on_call) => {
                Some(UpstreamError::NeedsAuth(format!("{name} needs a login (next try on a call after {iso}): {last}")))
            }
            _ => None,
        }
    }

    fn pending(self: &Arc<Inner>, idx: usize, on_call: bool) -> Result<Result<Conn, ConnectFut>, UpstreamError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(self.shutting_down(idx));
        }
        let untried = self.untried_grant(idx);
        let mut st = self.slots[idx].lock();
        if let Some(conn) = &st.conn {
            if conn.is_alive() {
                return Ok(Ok(conn.clone()));
            }
            let dead = st.conn.take().expect("checked above");
            st.restarts = st.restarts.saturating_add(1);
            st.last_error = dead.status().last_error.map(|e| self.redact_unlocked(&st, e));
            tracing::info!(upstream = %self.slots[idx].name(), "upstream exited; reconnecting");
            tokio::spawn(async move { dead.shutdown().await });
        }
        if let Some(fut) = &st.connecting {
            return Ok(Err(fut.clone()));
        }
        if let Some(e) = self.fail_fast(idx, &st, on_call, untried) {
            return Err(e);
        }
        let name = self.slots[idx].name().to_string();
        let handle = tokio::spawn(self.clone().connect_task(idx, st.epoch));
        let task: BoxFut<'static, Result<Conn, UpstreamError>> = Box::pin(async move {
            handle.await.unwrap_or_else(|e| Err(UpstreamError::Unavailable(format!("{name}: connect failed: {e}"))))
        });
        let fut = task.shared();
        st.state = UpstreamState::Connecting;
        st.connecting = Some(fut.clone());
        st.connect_started = Some(Instant::now());
        Ok(Err(fut))
    }

    fn redact_unlocked(&self, st: &SlotState, text: String) -> String {
        redact_secrets(text, &st.secrets)
    }

    fn run_deadline(&self, idx: usize, budget: Duration) -> Option<Instant> {
        let untried = self.untried_grant(idx);
        let st = self.slots[idx].lock();
        let now = Instant::now();
        if st.conn.as_ref().is_some_and(|c| c.is_alive()) {
            return Some(now + budget);
        }
        if st.tools.is_some() {
            return None;
        }
        if st.connecting.is_some() {
            return st.connect_started.map(|t| t + budget);
        }
        if self.fail_fast(idx, &st, false, untried).is_some() {
            return None;
        }
        Some(now + budget)
    }

    fn note_success(&self, idx: usize, conn: &Conn) {
        let mut st = self.slots[idx].lock();
        if st.conn.as_ref().is_some_and(|c| same(c, conn)) {
            st.timeouts = 0;
        }
    }

    async fn note_timeout(&self, idx: usize, conn: &Conn) {
        let count = {
            let mut st = self.slots[idx].lock();
            if !st.conn.as_ref().is_some_and(|c| same(c, conn)) {
                return;
            }
            st.timeouts = st.timeouts.saturating_add(1);
            st.timeouts
        };
        if count >= MAX_TIMEOUTS {
            let name = self.slots[idx].name();
            let e = UpstreamError::Unavailable(format!("{name}: {count} requests in a row timed out; restarting it"));
            self.fail_and_close(idx, Source::Conn(conn), e).await;
        }
    }

    async fn ensure(self: &Arc<Inner>, idx: usize, on_call: bool) -> Result<Conn, UpstreamError> {
        match self.pending(idx, on_call)? {
            Ok(conn) => Ok(conn),
            Err(fut) => fut.await,
        }
    }

    async fn relist(&self, idx: usize, conn: &Conn) -> Result<usize, UpstreamError> {
        let listed = match tokio::time::timeout(CONNECT_TIMEOUT, conn.list_tools()).await {
            Ok(r) => r,
            Err(_) => Err(UpstreamError::Timeout(format!(
                "{}: tools/list timed out after {} s",
                self.slots[idx].name(),
                CONNECT_TIMEOUT.as_secs()
            ))),
        };
        match listed {
            Ok(tools) => {
                self.note_success(idx, conn);
                let tools = self.shown_tools(idx, tools);
                let mut st = self.slots[idx].lock();
                let current = st.conn.as_ref().is_some_and(|c| same(c, conn));
                Ok(if current { self.set_tools(&mut st, tools) } else { tools.len() })
            }
            Err(e) if e.restarts_connection() => Err(self.fail_and_close(idx, Source::Conn(conn), e).await),
            Err(e @ UpstreamError::Timeout(_)) => {
                self.note_timeout(idx, conn).await;
                Err(self.redact_error(e))
            }
            Err(e) => Err(self.redact_error(e)),
        }
    }

    async fn relist_if_changed(&self, idx: usize, conn: &Conn) {
        if conn.tools_changed() {
            let _ = self.relist(idx, conn).await;
        }
    }

    async fn warm(self: &Arc<Inner>, idx: usize) {
        if let Ok(conn) = self.ensure(idx, false).await {
            self.relist_if_changed(idx, &conn).await;
        }
    }

    async fn refresh_one(self: &Arc<Inner>, idx: usize) -> Result<usize, String> {
        let live = self.slots[idx].lock().conn.clone();
        let result = match live {
            Some(conn) => self.relist(idx, &conn).await,
            None => self.ensure(idx, false).await.map(|_| self.slots[idx].lock().tools.as_ref().map_or(0, Vec::len)),
        };
        result.map_err(|e| e.message().to_string())
    }

    fn known_tool(&self, idx: usize, tool: &str) -> bool {
        self.slots[idx].lock().tools.as_ref().is_some_and(|ts| ts.iter().any(|t| t.name == tool))
    }

    async fn ready(self: &Arc<Inner>, ns: &str, tool: &str) -> Result<(usize, Conn), UpstreamError> {
        let Some(idx) = self.find(ns) else {
            let mut names = vec![T3_NAMESPACE.to_string()];
            names.extend(self.enabled().map(|(_, s)| s.name().to_string()));
            return Err(UpstreamError::UnknownNamespace(format!(
                "unknown namespace {ns:?}; namespaces are {}",
                names.join(", ")
            )));
        };
        let name = qualified(ns, tool);
        if !self.slots[idx].filter.allows(tool) {
            return Err(UpstreamError::Denied(format!(
                "{name} is not allowed by the inspan config for upstream {ns}; do not retry it"
            )));
        }
        let conn = self.ensure(idx, true).await.map_err(|e| self.redact_error(e))?;
        self.relist_if_changed(idx, &conn).await;
        if !self.known_tool(idx, tool) {
            return Err(UpstreamError::UnknownTool(format!(
                "unknown tool {name}; use the search tool to find the right name"
            )));
        }
        Ok((idx, conn))
    }

    async fn tool(self: &Arc<Inner>, ns: &str, tool: &str) -> Result<ToolDef, UpstreamError> {
        let (idx, _) = self.ready(ns, tool).await?;
        let st = self.slots[idx].lock();
        let known = st.tools.iter().flatten().find(|t| t.name == tool).cloned();
        known.ok_or_else(|| UpstreamError::UnknownTool(format!("unknown tool {}", qualified(ns, tool))))
    }

    async fn call(self: &Arc<Inner>, ns: &str, tool: &str, args: Value) -> Result<Value, UpstreamError> {
        let (idx, conn) = self.ready(ns, tool).await?;
        let (slot, name) = (&self.slots[idx], qualified(ns, tool));
        let limit = Duration::from_millis(slot.config.timeout_ms) + BACKSTOP_GRACE;
        let result = match tokio::time::timeout(limit, conn.call(tool, args)).await {
            Ok(r) => r,
            Err(_) => Err(UpstreamError::Timeout(format!("{name}: timed out after {} ms", slot.config.timeout_ms))),
        };
        match result {
            Ok(v) => {
                self.note_success(idx, &conn);
                self.relist_if_changed(idx, &conn).await;
                Ok(v)
            }
            Err(e) if e.restarts_connection() => Err(self.fail_and_close(idx, Source::Conn(&conn), e).await),
            Err(e @ UpstreamError::Timeout(_)) => {
                self.note_timeout(idx, &conn).await;
                Err(self.redact_error(e))
            }
            Err(e) => {
                self.note_success(idx, &conn);
                self.relist_if_changed(idx, &conn).await;
                Err(self.redact_error(e))
            }
        }
    }

    fn oauth_slot(&self, name: &str) -> Result<usize, String> {
        let Some(idx) = self.slots.iter().position(|s| s.name() == name) else {
            return Err(format!(
                "no upstream is named {name:?} in the config this service started with; after a change under upstreams, restart the service"
            ));
        };
        let config = &self.slots[idx].config;
        if config.oauth().is_none() {
            return Err(format!(
                "{name} has no http.oauth section in the config this service started with; add one, then restart the service"
            ));
        }
        if !config.enabled {
            return Err(format!("{name} is disabled in the config"));
        }
        Ok(idx)
    }

    fn begin_sign_in(self: &Arc<Inner>, idx: usize) -> Result<(Turn, oneshot::Receiver<()>), String> {
        let name = self.slots[idx].name();
        if self.closed.load(Ordering::SeqCst) {
            return Err("the service is shutting down".into());
        }
        let mut st = self.slots[idx].lock();
        if st.signing_in.is_some() {
            return Err(format!(
                "a sign-in to {name} is already waiting; finish it in the browser, or press Ctrl-C where it runs"
            ));
        }
        let id = self.sign_ins.fetch_add(1, Ordering::SeqCst);
        let (stop, stopped) = oneshot::channel();
        st.signing_in = Some((id, stop));
        Ok((Turn { inner: self.clone(), idx, id, done: false }, stopped))
    }

    /// Ends a sign-in that is still the slot's own. A failure shows in the status only when the upstream has no
    /// connection and no other grant to use.
    fn end_sign_in(&self, idx: usize, id: u64, failure: Option<&str>) {
        let slot = &self.slots[idx];
        let usable = self.grants.usable(&slot.config).ok().map(|g| g.id);
        let mut st = slot.lock();
        if st.signing_in.as_ref().is_none_or(|(own, _)| *own != id) {
            return;
        }
        st.signing_in = None;
        let Some(reason) = failure else { return };
        tracing::info!(upstream = %slot.name(), "sign-in failed: {reason}");
        let idle = st.conn.is_none()
            && st.connecting.is_none()
            && matches!(st.state, UpstreamState::Idle | UpstreamState::NeedsAuth);
        if idle && (usable.is_none() || usable == st.tried) {
            self.park(idx, &mut st, reason);
        }
    }

    fn park(&self, idx: usize, st: &mut SlotState, reason: &str) {
        let name = self.slots[idx].name();
        let why = needs_login(name, reason);
        st.state = UpstreamState::NeedsAuth;
        st.retry_at = None;
        st.login = Some(login_reason(name, why.message()));
        st.last_error = Some(why.message().to_string());
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Drops the connection and every failure that belongs to the old grant.
    fn renew(&self, idx: usize) -> Option<Conn> {
        let mut st = self.slots[idx].lock();
        st.epoch += 1;
        st.connecting = None;
        st.connect_started = None;
        st.failures = 0;
        st.timeouts = 0;
        st.retry_at = None;
        st.last_error = None;
        st.tried = None;
        st.login = None;
        st.state = UpstreamState::Idle;
        self.generation.fetch_add(1, Ordering::SeqCst);
        st.conn.take()
    }

    async fn sign_in(&self, idx: usize, announce: impl FnOnce(Prompt) + Send) -> Result<Grant, String> {
        let config = &self.slots[idx].config;
        let oauth = config.oauth().ok_or("not an OAuth upstream")?;
        let client_secret = match oauth.client_secret.as_deref().and_then(sole_reference) {
            Some(reference) => {
                Some(resolve_reference(&reference).map_err(|why| format!("http.oauth.client_secret: {why}"))?)
            }
            None => None,
        };
        self.remember_secrets(idx, &client_secret.iter().flat_map(secret_forms).collect::<Vec<_>>());
        let spec = resolve(config).map_err(|e| e.message().to_string())?;
        self.remember_secrets(idx, &spec.secrets);
        let ResolvedTransport::Http { url, headers, .. } = spec.transport else {
            return Err("not an http upstream".into());
        };
        let server = reqwest::Url::parse(url.expose()).map_err(|_| "http.url is not a valid URL".to_string())?;
        let hide = |secret: Secret| self.remember_secrets(idx, &[secret]);
        SignIn { name: &config.name, server, headers, config: oauth, client_secret, hide: &hide }.run(announce).await
    }

    async fn login(self: &Arc<Inner>, name: &str, announce: impl FnOnce(Prompt) + Send) -> Result<SignedIn, String> {
        let idx = self.oauth_slot(name)?;
        let slot = &self.slots[idx];
        let (mut turn, stopped) = self.begin_sign_in(idx)?;
        let result = tokio::select! {
            r = self.sign_in(idx, announce) => r,
            _ = stopped => return Err("the sign-in was stopped by a logout or by the service shutting down".into()),
        };
        let saved = result.and_then(|grant| {
            let _change = slot.lock_grant();
            if slot.lock().signing_in.as_ref().is_none_or(|(own, _)| *own != turn.id) {
                return Err("the sign-in was stopped by a logout or by the service shutting down".to_string());
            }
            self.grants.save(&grant)?;
            turn.done = true;
            self.end_sign_in(idx, turn.id, None);
            Ok(self.renew(idx))
        });
        match saved {
            Ok(old) => {
                tracing::info!(upstream = %name, "signed in");
                if let Some(old) = old {
                    tokio::spawn(async move { old.shutdown().await });
                }
            }
            Err(why) => {
                let why = truncate_chars(&self.redact(why), ERROR_CHARS);
                turn.fail(&why);
                return Err(why);
            }
        }
        let connected = self.ensure(idx, true).await;
        let status = self.status_of(slot);
        Ok(SignedIn {
            state: status.state,
            tools: status.tools,
            error: connected.err().map(|e| self.redact_error(e).message().to_string()),
        })
    }

    async fn logout(&self, name: &str) -> Result<bool, String> {
        let Some(slot) = self.slots.iter().find(|s| s.name() == name) else {
            validate_name(name).map_err(|e| e.to_string())?;
            return self.grants.remove(name);
        };
        let idx = self.find(name).filter(|_| slot.config.oauth().is_some());
        let (had, old) = {
            let _change = slot.lock_grant();
            let had = self.grants.remove(name)?;
            let stopped = slot.lock().signing_in.take();
            if let Some((_, stop)) = stopped {
                let _ = stop.send(());
            }
            let old = idx.and_then(|idx| {
                let old = self.renew(idx);
                self.park(idx, &mut slot.lock(), "signed out");
                old
            });
            (had, old)
        };
        tracing::info!(upstream = %name, had, "signed out");
        if let Some(old) = old {
            old.shutdown().await;
        }
        Ok(had)
    }

    fn status_of(&self, slot: &Slot) -> UpstreamStatus {
        let st = slot.lock();
        let enabled = slot.config.enabled;
        let exited = st.conn.as_ref().filter(|c| !c.is_alive()).map(|c| c.status().last_error);
        let state = match (&exited, enabled) {
            (_, false) => UpstreamState::Disabled,
            (Some(_), true) => UpstreamState::Idle,
            (None, true) => st.state,
        };
        let last_error = match exited {
            Some(e) => e.map(|e| self.redact_unlocked(&st, e)),
            None => st.last_error.clone(),
        };
        UpstreamStatus {
            enabled,
            state,
            tools: st.tools.as_ref().map_or(0, Vec::len),
            restarts: st.restarts,
            last_error,
            retry_at: if matches!(st.state, UpstreamState::Backoff | UpstreamState::NeedsAuth) {
                st.retry_at.as_ref().map(|(_, s)| s.clone())
            } else {
                None
            },
            server: st.server.clone(),
            ..UpstreamStatus::new(slot.name(), slot.config.transport)
        }
    }

    fn cached(&self) -> Vec<(String, Vec<ToolDef>)> {
        self.enabled()
            .map(|(_, s)| {
                let st = s.lock();
                let mut tools = st.tools.clone().unwrap_or_default();
                if let Some(reason) = &st.login {
                    for t in &mut tools {
                        t.description = format!("Needs a login: {reason}\n\n{}", t.description);
                    }
                }
                (s.name().to_string(), tools)
            })
            .collect()
    }
}

impl UpstreamManager {
    pub fn new(configs: Vec<UpstreamConfig>) -> UpstreamManager {
        UpstreamManager::with_connector(configs, Arc::new(McpConnector))
    }

    pub fn with_connector(configs: Vec<UpstreamConfig>, connector: Arc<dyn Connector>) -> UpstreamManager {
        UpstreamManager::with_grants(configs, connector, GrantStore::none())
    }

    pub fn with_grants(
        configs: Vec<UpstreamConfig>,
        connector: Arc<dyn Connector>,
        grants: GrantStore,
    ) -> UpstreamManager {
        let slots = configs
            .into_iter()
            .map(|config| {
                let mut secrets = if config.enabled { configured_secrets(&config) } else { Vec::new() };
                if config.oauth().is_some() {
                    secrets.extend(grants.secrets(&config.name));
                }
                let state = SlotState {
                    state: if config.enabled { UpstreamState::Idle } else { UpstreamState::Disabled },
                    secrets,
                    ..SlotState::default()
                };
                Slot {
                    filter: ToolFilter::new(&config.allow, &config.deny),
                    config,
                    state: Mutex::new(state),
                    grant_change: Mutex::new(()),
                }
            })
            .collect();
        UpstreamManager {
            inner: Arc::new(Inner {
                connector,
                grants,
                sign_ins: AtomicU64::new(0),
                slots,
                generation: AtomicU64::new(0),
                closed: AtomicBool::new(false),
            }),
        }
    }

    pub fn empty() -> UpstreamManager {
        UpstreamManager::new(Vec::new())
    }

    pub fn namespaces(&self) -> Vec<String> {
        self.inner.enabled().map(|(_, s)| s.name().to_string()).collect()
    }

    pub fn descriptions(&self) -> Vec<(String, Option<String>)> {
        let r = self.inner.redactor();
        self.inner
            .enabled()
            .map(|(_, s)| {
                let st = s.lock();
                let about = s.config.about.clone().or_else(|| st.described.clone().map(|d| r.apply(d)));
                let about = match &st.login {
                    Some(reason) => Some(with_login_note(about, reason)),
                    None => about,
                };
                (s.name().to_string(), about)
            })
            .collect()
    }

    pub fn is_namespace(&self, ns: &str) -> bool {
        self.inner.find(ns).is_some()
    }

    pub async fn tools(&self) -> Vec<(String, Vec<ToolDef>)> {
        let indexes: Vec<usize> = self.inner.enabled().map(|(i, _)| i).collect();
        join_all(indexes.into_iter().map(|i| self.inner.warm(i))).await;
        self.inner.cached()
    }

    pub async fn tools_for_run(&self, budget: Duration) -> Vec<(String, Vec<ToolDef>)> {
        let mut waits = Vec::new();
        for (idx, _) in self.inner.enabled() {
            let deadline = self.inner.run_deadline(idx, budget);
            let inner = self.inner.clone();
            let handle = tokio::spawn(async move { inner.warm(idx).await });
            if let Some(deadline) = deadline {
                waits.push(tokio::time::timeout_at(deadline, handle));
            }
        }
        join_all(waits).await;
        self.inner.cached()
    }

    pub fn cached_tools(&self) -> Vec<(String, Vec<ToolDef>)> {
        self.inner.cached()
    }

    pub fn login_notes(&self) -> Vec<(String, String)> {
        self.inner.enabled().filter_map(|(_, s)| Some((s.name().to_string(), s.lock().login.clone()?))).collect()
    }

    pub fn generation(&self) -> u64 {
        self.inner.generation.load(Ordering::SeqCst)
    }

    pub async fn refresh(&self) -> Vec<(String, Result<usize, String>)> {
        let targets: Vec<(usize, String)> = self.inner.enabled().map(|(i, s)| (i, s.name().to_string())).collect();
        let results = join_all(targets.iter().map(|(i, _)| self.inner.refresh_one(*i))).await;
        targets.into_iter().map(|(_, n)| n).zip(results).collect()
    }

    pub async fn call(&self, ns: &str, tool: &str, args: Value) -> Result<Value, UpstreamError> {
        self.inner.call(ns, tool, args).await
    }

    pub async fn tool(&self, ns: &str, tool: &str) -> Result<ToolDef, UpstreamError> {
        self.inner.tool(ns, tool).await
    }

    /// Runs one browser sign-in for an OAuth upstream, then connects it. `announce` gets the URL to open. Dropping
    /// the future cancels the sign-in.
    pub async fn login(&self, name: &str, announce: impl FnOnce(Prompt) + Send) -> Result<SignedIn, String> {
        self.inner.login(name, announce).await
    }

    /// Deletes one upstream's saved sign-in and drops its connection. Returns whether there was one.
    pub async fn logout(&self, name: &str) -> Result<bool, String> {
        self.inner.logout(name).await
    }

    pub fn status(&self) -> Vec<UpstreamStatus> {
        self.inner.slots.iter().map(|s| self.inner.status_of(s)).collect()
    }

    pub fn redact(&self, text: String) -> String {
        self.inner.redact(text)
    }

    pub fn redactor(&self) -> Redactor {
        self.inner.redactor()
    }

    fn take_live(&self) -> Vec<Conn> {
        self.inner.closed.store(true, Ordering::SeqCst);
        let mut live: Vec<Conn> = Vec::new();
        for slot in &self.inner.slots {
            let mut st = slot.lock();
            if let Some(conn) = st.conn.take() {
                live.push(conn);
                st.state = UpstreamState::Idle;
            }
            st.connecting = None;
            st.signing_in = None;
        }
        live
    }

    pub async fn shutdown(&self) {
        join_all(self.take_live().iter().map(|c| c.shutdown())).await;
    }

    pub async fn shutdown_by(&self, deadline: Instant) -> Vec<String> {
        let live = self.take_live();
        let closing: Mutex<BTreeSet<String>> = Mutex::new(live.iter().map(|c| c.name().to_string()).collect());
        let each = live.iter().map(|c| {
            let closing = &closing;
            async move {
                let started = Instant::now();
                c.shutdown().await;
                closing.lock().unwrap_or_else(|e| e.into_inner()).remove(c.name());
                let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                tracing::info!(upstream = c.name(), ms, "shutdown: upstream shutdown finished");
            }
        });
        if tokio::time::timeout_at(deadline, join_all(each)).await.is_ok() {
            tracing::info!(upstreams = live.len(), "shutdown: upstreams finished");
            return Vec::new();
        }
        let left: Vec<String> = closing.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect();
        tracing::warn!(upstreams = ?left, "shutdown: upstreams still closing at the deadline; leaving them");
        left
    }
}
