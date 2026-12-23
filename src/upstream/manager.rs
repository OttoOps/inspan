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

use super::client_http::{EXPIRED, REFUSED};
use super::config::{configured_secrets, resolve, resolve_reference, sole_reference, validate_name};
use super::grants::{Grant, GrantStore, needs_login, secret_forms};
use super::oauth::{NotRenewed, Prompt, SignIn};
use super::{
    Access, BACKOFF_MAX, BACKOFF_MIN, BoxFut, CONNECT_TIMEOUT, Connector, ERROR_CHARS, McpConnector, ResolvedTransport,
    Secret, T3_NAMESPACE, ToolDef, ToolFilter, Upstream, UpstreamConfig, UpstreamError, UpstreamState, UpstreamStatus,
    describe, qualified, redact_json, redact_secrets, server_info,
};
use crate::t3::truncate_chars;

type Conn = Arc<dyn Upstream>;
type ConnectFut = Shared<BoxFut<'static, Result<Conn, UpstreamError>>>;

pub const MAX_TIMEOUTS: u32 = 3;
const BACKSTOP_GRACE: Duration = Duration::from_millis(250);
/// How many issued values one upstream keeps in the redactor. Each refresh adds up to six.
const MAX_ISSUED: usize = 64;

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
    /// Held from a token request until its answer is saved. A shutdown waits for it, so it can't lose a rotated
    /// refresh token.
    refreshing: tokio::sync::Mutex<()>,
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
    /// Values that a sign-in or a refresh issued, oldest first.
    issued: Vec<Secret>,
    server: Option<Value>,
    described: Option<String>,
    login: Option<String>,
    /// Goes up when a sign-in or a logout replaces the grant, so a connect started before it is dropped.
    epoch: u64,
    /// The grant the last connect used.
    tried: Option<String>,
    signing_in: Option<(u64, oneshot::Sender<()>)>,
    renewal: Renewal,
}

/// Where one sign-in's access stands. A login or a logout resets it.
#[derive(Default)]
struct Renewal {
    /// What the live connection sends.
    access: Option<Access>,
    /// The last access token the server refused, until it accepts one.
    refused: Option<Secret>,
    /// The token that took the place of a refused one. If the server refuses this one too, the sign-in is over, so a
    /// server that refuses every token can't cause a loop of refreshes.
    trial: Option<Secret>,
    /// A refreshed grant that could not be saved, with the one it replaces. Its refresh token may be the only good one.
    unsaved: Option<(Grant, Grant)>,
}

impl SlotState {
    fn known_secrets(&self) -> Vec<Secret> {
        let mut secrets: Vec<Secret> = self.secrets.iter().chain(&self.issued).cloned().collect();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.expose().len()));
        secrets
    }

    /// Whether the live connection needs new access before its next request.
    fn stale(&self) -> bool {
        self.renewal.access.as_ref().is_some_and(|a| a.expired() || self.renewal.refused.as_ref() == Some(&a.token))
    }

    /// The server accepted `token`. An answer to an older one says nothing about the current one.
    fn accepted(&mut self, token: &Secret) {
        let current = self.renewal.access.as_ref().is_some_and(|a| a.token == *token);
        if current && self.renewal.refused.as_ref() != Some(token) {
            self.renewal.refused = None;
            self.renewal.trial = None;
        }
    }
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
            secrets.extend(st.known_secrets());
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

    fn remember_issued(&self, idx: usize, secrets: Vec<Secret>) {
        let mut st = self.slots[idx].lock();
        for s in secrets {
            st.issued.retain(|known| *known != s);
            st.issued.push(s);
        }
        let extra = st.issued.len().saturating_sub(MAX_ISSUED);
        st.issued.drain(..extra);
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

    fn install(&self, idx: usize, epoch: u64, conn: Conn, tools: Vec<ToolDef>, access: Option<Access>) -> bool {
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
        st.renewal.access = access.clone();
        if let Some(access) = access {
            st.accepted(&access.token);
        }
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
        let (err, refused) = match self.redact_error(err) {
            UpstreamError::Refused { token, message } => (UpstreamError::NeedsAuth(message), Some(token)),
            err => (err, None),
        };
        let mut st = self.slots[idx].lock();
        let current = match source {
            Source::Conn(conn) => {
                st.conn.as_ref().is_some_and(|c| same(c, conn))
                    && (refused.is_none() || st.renewal.access.as_ref().map(|a| &a.token) == refused.as_ref())
            }
            Source::Connect(epoch) => st.epoch == epoch,
        };
        if !current {
            return (err, None);
        }
        let dropped = st.conn.take();
        if refused.is_some() {
            st.renewal.refused = refused;
        }
        if matches!(source, Source::Connect(_)) {
            st.connecting = None;
            st.connect_started = None;
        }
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

    /// The saved grant for an OAuth upstream and whether its access can be sent now. When it can't be, the grant has
    /// a refresh token to try. Every other case ends here, and sends nothing.
    fn saved_grant(&self, idx: usize, epoch: u64) -> Result<(Grant, bool), UpstreamError> {
        let config = &self.slots[idx].config;
        let found = self.grants.usable(config);
        self.remember_issued(idx, found.as_ref().map_or_else(|_| self.grants.secrets(&config.name), Grant::secrets));
        let mut st = self.slots[idx].lock();
        if st.epoch != epoch {
            drop(st);
            return Err(self.not_installed(idx));
        }
        st.tried = found.as_ref().ok().map(|g| g.id.clone());
        let need = |why: &str| needs_login(&config.name, why);
        let grant = found.map_err(|missing| need(&missing.to_string()))?;
        let access = grant.access().map_err(|why| need(&why))?;
        let refused = st.renewal.refused.as_ref() == Some(&access.token);
        if refused && (grant.refresh_token.is_none() || st.renewal.trial == st.renewal.refused) {
            return Err(need(if access.expired() { EXPIRED } else { REFUSED }));
        }
        if !refused && !access.expired() {
            self.on_trial(&mut st, &grant);
            return Ok((grant, true));
        }
        Ok((grant, false))
    }

    fn on_trial(&self, st: &mut SlotState, grant: &Grant) {
        if st.renewal.refused.is_some() {
            st.renewal.trial = Some(grant.access_token.clone());
        }
    }

    /// The grant to connect with, renewed first when its access expired or the server refused it. A renewed grant is
    /// on disk before this returns it, unless a login or a logout changed the saved one meanwhile.
    async fn grant(&self, idx: usize, epoch: u64) -> Result<Grant, UpstreamError> {
        if let (grant, true) = self.saved_grant(idx, epoch)? {
            return Ok(grant);
        }
        let slot = &self.slots[idx];
        let name = slot.name();
        let failed = |why: String| UpstreamError::Unavailable(format!("{name}: cannot renew the sign-in: {why}"));
        let _turn = self.grants.turn(name).await.map_err(failed)?;
        let _refreshing = slot.refreshing.lock().await;
        loop {
            let (old, fresh) = self.saved_grant(idx, epoch)?;
            if fresh {
                return Ok(old);
            }
            if self.closed.load(Ordering::SeqCst) {
                return Err(self.shutting_down(idx));
            }
            let unsaved = slot.lock().renewal.unsaved.take().filter(|(from, _)| *from == old);
            let renewed = match unsaved {
                Some((_, new)) => Ok(new),
                None => self.refresh_grant(idx, &old).await,
            };
            let (new, ended) = match renewed {
                Ok(new) => (new, None),
                Err(NotRenewed::Failed(why)) => return Err(failed(why)),
                Err(NotRenewed::Refused(why)) => return Err(needs_login(name, &why)),
                Err(NotRenewed::Ended(why)) => (Grant { refresh_token: None, ..old.clone() }, Some(why)),
            };
            match (self.grants.replace(&old, &new), ended) {
                (Ok(false), _) => {}
                (saved, Some(why)) => {
                    if let Err(e) = saved {
                        tracing::warn!(upstream = %name, "{e}");
                    }
                    return Err(needs_login(name, &why));
                }
                (Ok(true), None) => {
                    tracing::info!(upstream = %name, "renewed the sign-in");
                    self.on_trial(&mut slot.lock(), &new);
                    return Ok(new);
                }
                (Err(why), None) => {
                    let mut st = slot.lock();
                    if st.epoch == epoch {
                        st.renewal.unsaved = Some((old, new));
                    }
                    return Err(failed(why));
                }
            }
        }
    }

    async fn refresh_grant(&self, idx: usize, grant: &Grant) -> Result<Grant, NotRenewed> {
        let hide = |secret: Secret| self.remember_issued(idx, vec![secret]);
        self.oauth_side(idx, &hide).map_err(NotRenewed::Failed)?.refresh(grant).await
    }

    /// Gives the live connection new access without ending its session. `false` means the connection can't take it,
    /// because it is gone or belongs to another sign-in.
    async fn renew_access(&self, idx: usize, epoch: u64, conn: &Conn) -> Result<bool, UpstreamError> {
        let slot = &self.slots[idx];
        let opened_with = slot.lock().tried.clone();
        let grant = self.grant(idx, epoch).await?;
        let access = grant.access().map_err(|why| needs_login(slot.name(), &why))?;
        let mut st = slot.lock();
        let live = st.epoch == epoch && st.conn.as_ref().is_some_and(|c| same(c, conn) && c.is_alive());
        if !live || opened_with != Some(grant.id) {
            return Ok(false);
        }
        conn.renew(access.clone(), st.known_secrets());
        st.renewal.access = Some(access);
        st.connecting = None;
        st.connect_started = None;
        Ok(true)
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

    /// Connects with the access there is. When the server refuses it, `grant` renews it, at most once in a row.
    async fn attempt(&self, idx: usize, epoch: u64) -> Result<(Conn, Vec<ToolDef>, Option<Access>), UpstreamError> {
        let config = &self.slots[idx].config;
        self.remember_secrets(idx, &configured_secrets(config));
        loop {
            if self.closed.load(Ordering::SeqCst) {
                return Err(self.shutting_down(idx));
            }
            let grant = match config.oauth() {
                Some(_) => Some(self.grant(idx, epoch).await?),
                None => None,
            };
            let token = match self.open(idx, grant).await {
                Err(UpstreamError::Refused { token, .. }) => token,
                done => return done,
            };
            let mut st = self.slots[idx].lock();
            if st.epoch == epoch {
                st.renewal.refused = Some(token);
            }
        }
    }

    async fn open(
        &self,
        idx: usize,
        grant: Option<Grant>,
    ) -> Result<(Conn, Vec<ToolDef>, Option<Access>), UpstreamError> {
        let config = &self.slots[idx].config;
        let budget = connect_budget(config);
        let deadline = Instant::now() + budget;
        let timed_out =
            || UpstreamError::Unavailable(format!("{}: connect timed out after {} s", config.name, budget.as_secs()));
        let mut spec = resolve(config)?;
        self.remember_secrets(idx, &spec.secrets);
        let mut sent = None;
        if let Some(grant) = grant
            && let ResolvedTransport::Http { access, .. } = &mut spec.transport
        {
            *access = Some(grant.access().map_err(|why| needs_login(&config.name, &why))?);
            sent = access.clone();
            spec.secrets.extend(grant.secrets());
        }
        let conn =
            tokio::time::timeout_at(deadline, self.connector.connect(&spec)).await.map_err(|_| timed_out())??;
        match tokio::time::timeout_at(deadline, conn.list_tools()).await {
            Ok(Ok(tools)) => Ok((conn, tools, sent)),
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

    /// Connects, or first tries to give a `live` connection new access.
    async fn connect_task(self: Arc<Inner>, idx: usize, epoch: u64, live: Option<Conn>) -> Result<Conn, UpstreamError> {
        if let Some(conn) = live {
            match self.renew_access(idx, epoch, &conn).await {
                Ok(true) => return Ok(conn),
                Ok(false) => {
                    let old = {
                        let mut st = self.slots[idx].lock();
                        let own = st.epoch == epoch && !self.closed.load(Ordering::SeqCst);
                        own.then(|| {
                            st.state = UpstreamState::Connecting;
                            st.conn.take()
                        })
                        .flatten()
                    };
                    if let Some(old) = old {
                        old.shutdown().await;
                    }
                }
                Err(e) => return Err(self.fail_and_close(idx, Source::Connect(epoch), e).await),
            }
        }
        match self.attempt(idx, epoch).await {
            Ok((conn, tools, access)) => {
                if self.install(idx, epoch, conn.clone(), tools, access) {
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
        if let Some(conn) = &st.conn
            && !(conn.is_alive() && st.stale())
        {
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
        let live = st.conn.clone();
        if live.is_none() {
            st.state = UpstreamState::Connecting;
        }
        let handle = tokio::spawn(self.clone().connect_task(idx, st.epoch, live));
        let task: BoxFut<'static, Result<Conn, UpstreamError>> = Box::pin(async move {
            handle.await.unwrap_or_else(|e| Err(UpstreamError::Unavailable(format!("{name}: connect failed: {e}"))))
        });
        let fut = task.shared();
        st.connecting = Some(fut.clone());
        st.connect_started = Some(Instant::now());
        Ok(Err(fut))
    }

    fn redact_unlocked(&self, st: &SlotState, text: String) -> String {
        redact_secrets(text, &st.known_secrets())
    }

    fn run_deadline(&self, idx: usize, budget: Duration) -> Option<Instant> {
        let untried = self.untried_grant(idx);
        let st = self.slots[idx].lock();
        let now = Instant::now();
        if st.conn.as_ref().is_some_and(|c| c.is_alive()) && !st.stale() {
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

    /// Sends one request, and sends it once more when the server refused its access token and the access could be
    /// renewed. Returns the connection that gave the result.
    async fn with_access<T, F>(
        self: &Arc<Inner>,
        idx: usize,
        conn: Conn,
        send: impl Fn(Conn) -> F,
    ) -> (Conn, Result<T, UpstreamError>)
    where
        F: Future<Output = Result<T, UpstreamError>>,
    {
        let send = async |conn: Conn| {
            let sent = self.slots[idx].lock().renewal.access.as_ref().map(|a| a.token.clone());
            let result = send(conn).await;
            let answered = match &result {
                Ok(_) => true,
                Err(e) => !e.restarts_connection() && !matches!(e, UpstreamError::Timeout(_)),
            };
            if let Some(token) = sent.filter(|_| answered) {
                self.slots[idx].lock().accepted(&token);
            }
            result
        };
        let refused = match send(conn.clone()).await {
            Err(UpstreamError::Refused { token, .. }) => token,
            done => return (conn, done),
        };
        {
            let mut st = self.slots[idx].lock();
            let current = st.conn.as_ref().is_some_and(|c| same(c, &conn))
                && st.renewal.access.as_ref().is_some_and(|a| a.token == refused);
            if current {
                st.renewal.refused = Some(refused);
            }
        }
        match self.ensure(idx, true).await {
            Ok(conn) => {
                let again = send(conn.clone()).await;
                (conn, again)
            }
            Err(e) => (conn, Err(e)),
        }
    }

    async fn relist(self: &Arc<Inner>, idx: usize, conn: &Conn) -> Result<usize, UpstreamError> {
        let list = |conn: Conn| async move {
            tokio::time::timeout(CONNECT_TIMEOUT, conn.list_tools()).await.unwrap_or_else(|_| {
                Err(UpstreamError::Timeout(format!(
                    "{}: tools/list timed out after {} s",
                    self.slots[idx].name(),
                    CONNECT_TIMEOUT.as_secs()
                )))
            })
        };
        let (conn, listed) = self.with_access(idx, conn.clone(), list).await;
        let conn = &conn;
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

    async fn relist_if_changed(self: &Arc<Inner>, idx: usize, conn: &Conn) {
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

    fn allowed(&self, ns: &str, tool: &str) -> Result<usize, UpstreamError> {
        let Some(idx) = self.find(ns) else {
            let mut names = vec![T3_NAMESPACE.to_string()];
            names.extend(self.enabled().map(|(_, s)| s.name().to_string()));
            return Err(UpstreamError::UnknownNamespace(format!(
                "unknown namespace {ns:?}; namespaces are {}",
                names.join(", ")
            )));
        };
        if !self.slots[idx].filter.allows(tool) {
            return Err(UpstreamError::Denied(format!(
                "{} is not allowed by the inspan config for upstream {ns}; do not retry it",
                qualified(ns, tool)
            )));
        }
        Ok(idx)
    }

    async fn ready(self: &Arc<Inner>, ns: &str, tool: &str) -> Result<(usize, Conn), UpstreamError> {
        let idx = self.allowed(ns, tool)?;
        let conn = self.ensure(idx, true).await.map_err(|e| self.redact_error(e))?;
        self.relist_if_changed(idx, &conn).await;
        if !self.known_tool(idx, tool) {
            return Err(UpstreamError::UnknownTool(format!(
                "unknown tool {}; use the search tool to find the right name",
                qualified(ns, tool)
            )));
        }
        Ok((idx, conn))
    }

    fn listed(&self, idx: usize, ns: &str, tool: &str) -> Result<ToolDef, UpstreamError> {
        let st = self.slots[idx].lock();
        let known = st.tools.iter().flatten().find(|t| t.name == tool).cloned();
        known.ok_or_else(|| UpstreamError::UnknownTool(format!("unknown tool {}", qualified(ns, tool))))
    }

    fn peek(&self, ns: &str, tool: &str) -> Result<ToolDef, UpstreamError> {
        let idx = self.allowed(ns, tool)?;
        let status = self.status_of(&self.slots[idx]);
        let last = status.last_error.unwrap_or_default();
        match status.state {
            UpstreamState::Ready => self.listed(idx, ns, tool),
            UpstreamState::NeedsAuth => Err(UpstreamError::NeedsAuth(last)),
            _ => Err(UpstreamError::Unavailable(last)),
        }
    }

    async fn tool(self: &Arc<Inner>, ns: &str, tool: &str) -> Result<ToolDef, UpstreamError> {
        let (idx, _) = self.ready(ns, tool).await?;
        self.listed(idx, ns, tool)
    }

    async fn call(
        self: &Arc<Inner>,
        ns: &str,
        tool: &str,
        args: Value,
        most: Option<Duration>,
    ) -> Result<Value, UpstreamError> {
        let (idx, conn) = self.ready(ns, tool).await?;
        let (slot, name) = (&self.slots[idx], qualified(ns, tool));
        let limit = Duration::from_millis(slot.config.timeout_ms);
        let (limit, wait) = match most.filter(|most| *most < limit) {
            Some(most) => (most, most),
            None => (limit, limit + BACKSTOP_GRACE),
        };
        let send = |conn: Conn| {
            let (args, name) = (args.clone(), &name);
            async move {
                tokio::time::timeout(wait, conn.call(tool, args)).await.unwrap_or_else(|_| {
                    Err(UpstreamError::Timeout(format!("{name}: timed out after {} ms", limit.as_millis())))
                })
            }
        };
        let (conn, result) = self.with_access(idx, conn, send).await;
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
    fn start_over(&self, idx: usize) -> Option<Conn> {
        let mut st = self.slots[idx].lock();
        st.epoch += 1;
        st.connecting = None;
        st.connect_started = None;
        st.failures = 0;
        st.timeouts = 0;
        st.retry_at = None;
        st.last_error = None;
        st.tried = None;
        st.renewal = Renewal::default();
        st.login = None;
        st.state = UpstreamState::Idle;
        self.generation.fetch_add(1, Ordering::SeqCst);
        st.conn.take()
    }

    /// What a sign-in or a refresh takes from the config. `hide` adds what the provider issues to the redactor.
    fn oauth_side<'a>(&'a self, idx: usize, hide: &'a (dyn Fn(Secret) + Send + Sync)) -> Result<SignIn<'a>, String> {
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
        Ok(SignIn { name: &config.name, server, headers, config: oauth, client_secret, hide })
    }

    async fn sign_in(&self, idx: usize, announce: impl FnOnce(Prompt) + Send) -> Result<Grant, String> {
        let hide = |secret: Secret| self.remember_issued(idx, vec![secret]);
        self.remember_issued(idx, self.grants.secrets(self.slots[idx].name()));
        self.oauth_side(idx, &hide)?.run(announce).await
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
            Ok(self.start_over(idx))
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
                let old = self.start_over(idx);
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
                let state = SlotState {
                    state: if config.enabled { UpstreamState::Idle } else { UpstreamState::Disabled },
                    secrets: if config.enabled { configured_secrets(&config) } else { Vec::new() },
                    issued: if config.oauth().is_some() { grants.secrets(&config.name) } else { Vec::new() },
                    ..SlotState::default()
                };
                Slot {
                    filter: ToolFilter::new(&config.allow, &config.deny),
                    config,
                    state: Mutex::new(state),
                    grant_change: Mutex::new(()),
                    refreshing: tokio::sync::Mutex::new(()),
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
        self.inner.call(ns, tool, args, None).await
    }

    pub(crate) async fn call_within(
        &self,
        ns: &str,
        tool: &str,
        args: Value,
        most: Duration,
    ) -> Result<Value, UpstreamError> {
        self.inner.call(ns, tool, args, Some(most)).await
    }

    pub async fn tool(&self, ns: &str, tool: &str) -> Result<ToolDef, UpstreamError> {
        self.inner.tool(ns, tool).await
    }

    /// Looks a tool up in what the upstream last listed, and never connects.
    pub(crate) fn peek(&self, ns: &str, tool: &str) -> Result<ToolDef, UpstreamError> {
        self.inner.peek(ns, tool)
    }

    pub(crate) fn connecting(&self, ns: &str) -> bool {
        self.inner.find(ns).is_some_and(|idx| self.inner.slots[idx].lock().connecting.is_some())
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

    /// Waits until no token request is running, and tries once more to save an answer that could not be saved. After
    /// `closed`, no other request starts.
    async fn refreshed(&self) {
        let each = self.inner.slots.iter().map(|slot| async move {
            let _refreshing = slot.refreshing.lock().await;
            let unsaved = slot.lock().renewal.unsaved.take();
            if let Some(Err(e)) = unsaved.map(|(old, new)| self.inner.grants.replace(&old, &new)) {
                tracing::warn!(upstream = %slot.name(), "shutdown: {e}");
            }
        });
        join_all(each).await;
    }

    pub async fn shutdown(&self) {
        let live = self.take_live();
        tokio::join!(join_all(live.iter().map(|c| c.shutdown())), self.refreshed());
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
        let all = async { tokio::join!(join_all(each), self.refreshed()) };
        if tokio::time::timeout_at(deadline, all).await.is_ok() {
            tracing::info!(upstreams = live.len(), "shutdown: upstreams finished");
            return Vec::new();
        }
        let mut left = closing.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let renewing = self.inner.slots.iter().filter(|s| s.refreshing.try_lock().is_err());
        left.extend(renewing.map(|s| s.name().to_string()));
        let left = Vec::from_iter(left);
        tracing::warn!(upstreams = ?left, "shutdown: upstreams still closing at the deadline; leaving them");
        left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_redactor_keeps_the_newest_issued_values_only() {
        let config = serde_json::json!({"name": "acme", "transport": "http", "http": {"url": "https://a.example/mcp"}});
        let up = UpstreamManager::new(vec![serde_json::from_value(config).unwrap()]);
        let issued = |n: usize| Secret::new(format!("issued-value-{n:04}"));
        for n in 0..MAX_ISSUED * 3 {
            up.inner.remember_issued(0, vec![issued(0), issued(n)]);
        }
        let last = MAX_ISSUED * 3 - 1;
        assert_eq!(up.inner.slots[0].lock().issued.len(), MAX_ISSUED);
        let shown = up.redact([issued(0), issued(last), issued(1)].map(|s| s.expose().to_string()).join(" "));
        assert_eq!(shown, "[redacted] [redacted] issued-value-0001");
    }
}
