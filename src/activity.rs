use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::clock::parse_ts;
use crate::config::Config;
use crate::decide::{Decide, DecideError, Decision, DecisionProvider, Query, Verdict};
use crate::store::handle_seq;
use crate::t3::truncate_chars;
use crate::typesafe::TypesafeError;
use crate::upstream::REDACTED;
use crate::usage::DecisionKey;
use crate::wf::Wf;

pub const RUBRIC: &str = "activity-v1";
pub const MAX_EXCERPT_CHARS: usize = 400;
pub const MAX_CONCURRENT: usize = 4;
pub const MAX_QUEUED_TICKETS: usize = 64;
pub const ACTIVITY_DEADLINE: Duration = Duration::from_secs(15);
pub const MIN_CONFIDENCE: f64 = 0.60;
pub const MIN_TOP_PROB: f64 = 0.55;
pub const MIN_MARGIN: f64 = 0.15;

const QUESTION_NAME: &str = "activity";
const UNCLEAR_CHOICE: &str = "unclear";

const SECRET_PREFIXES: &[&str] =
    &["tsk-", "sk-", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AIza", "AKIA"];

const FULL_LINE_HEADERS: &[&str] = &["authorization", "proxy-authorization", "cookie", "set-cookie"];

const SENSITIVE_FIELDS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "x-auth-token",
    "api_key",
    "apikey",
    "api-key",
    "access_token",
    "access-token",
    "refresh_token",
    "refresh-token",
    "id_token",
    "id-token",
    "client_secret",
    "client-secret",
    "private_key",
    "private-key",
    "secret",
    "password",
    "passwd",
    "token",
    "jwt",
    "cookie",
    "set-cookie",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityLabel {
    Implementation,
    Testing,
    Review,
    WaitingForCi,
    AddressingFeedback,
}

impl ActivityLabel {
    pub const fn as_str(self) -> &'static str {
        match self {
            ActivityLabel::Implementation => "implementation",
            ActivityLabel::Testing => "testing",
            ActivityLabel::Review => "review",
            ActivityLabel::WaitingForCi => "waiting_for_ci",
            ActivityLabel::AddressingFeedback => "addressing_feedback",
        }
    }

    pub const fn choice_key(self) -> &'static str {
        match self {
            ActivityLabel::Implementation => "implementation",
            ActivityLabel::Testing => "testing",
            ActivityLabel::Review => "review",
            ActivityLabel::WaitingForCi => "waiting for CI",
            ActivityLabel::AddressingFeedback => "addressing feedback",
        }
    }

    pub fn from_choice(choice: &str) -> Option<Self> {
        match choice {
            "implementation" => Some(ActivityLabel::Implementation),
            "testing" => Some(ActivityLabel::Testing),
            "review" => Some(ActivityLabel::Review),
            "waiting for CI" | "waiting_for_ci" => Some(ActivityLabel::WaitingForCi),
            "addressing feedback" | "addressing_feedback" => Some(ActivityLabel::AddressingFeedback),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityMetrics {
    pub eligible_notes: u64,
    pub calls: u64,
    pub dedup_hits: u64,
    pub labeled: u64,
    pub abstained: u64,
    pub stale_discarded: u64,
    pub timeouts: u64,
    pub errors: u64,
    pub skipped: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct ActivityCandidate {
    pub handle: String,
    pub ticket: String,
    pub is_ticket: bool,
    pub body: String,
    pub at: String,
}

/// Captures the effective dispatch settings for a job so config reloads invalidate
/// queued and in-flight work deterministically.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ActivitySpec {
    provider: DecisionProvider,
    configured_model: String,
    base_url: Option<String>,
    api_key: Option<String>,
    timeout_secs: Option<u64>,
    rubric: String,
}

#[derive(Clone, Debug)]
struct ActivityJob {
    handle: String,
    seq: i64,
    at: String,
    ticket: String,
    is_ticket: bool,
    body: String,
    spec: ActivitySpec,
    spec_gen: u64,
    flight_key: (String, String),
}

enum AliasObservation {
    Current { moved: bool },
    Superseded,
}

#[derive(Default)]
struct ActivityState {
    in_flight: usize,
    in_flight_keys: HashSet<(String, String)>,
    queue: VecDeque<ActivityJob>,
    /// Monotonic generation incremented on every effective activity spec change (prevents ABA).
    spec_gen: u64,
    /// Tracks `(attempt_seq, resolved_model)` for a moving alias such as `jev-latest`.
    alias_models: HashMap<(String, String, Option<String>), (u64, String)>,
    metrics: ActivityMetrics,
}

impl ActivityState {
    fn queue_push_latest(&mut self, job: ActivityJob) {
        if let Some(pos) = self.queue.iter().position(|q| q.ticket == job.ticket) {
            if is_newer_job(&job, &self.queue[pos]) {
                self.queue.remove(pos);
                self.metrics.stale_discarded += 1;
                self.queue.push_back(job);
            } else {
                self.metrics.stale_discarded += 1;
            }
        } else {
            if self.queue.len() >= MAX_QUEUED_TICKETS {
                self.queue.pop_front();
                self.metrics.stale_discarded += 1;
            }
            self.queue.push_back(job);
        }
    }
}

pub(crate) struct ActivityRunner {
    /// Serializes final generation checks, label writes, and alias publication against config reloads.
    /// Lock ordering: `commit_lock` -> `inner` (and `commit_lock` -> `store`). Never reversed.
    commit_lock: Mutex<()>,
    inner: Mutex<ActivityState>,
    idle: tokio::sync::Notify,
    spec_tx: tokio::sync::watch::Sender<u64>,
    #[cfg(any(test, feature = "test-faults"))]
    deadline_override: Mutex<Option<Duration>>,
}

impl Default for ActivityRunner {
    fn default() -> Self {
        let (spec_tx, _) = tokio::sync::watch::channel(0u64);
        ActivityRunner {
            commit_lock: Mutex::new(()),
            inner: Mutex::new(ActivityState::default()),
            idle: tokio::sync::Notify::new(),
            spec_tx,
            #[cfg(any(test, feature = "test-faults"))]
            deadline_override: Mutex::new(None),
        }
    }
}

impl ActivityRunner {
    pub fn metrics(&self) -> ActivityMetrics {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.clone()
    }

    pub async fn wait_idle(&self) {
        loop {
            let notified = self.idle.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if state.in_flight == 0 && state.queue.is_empty() {
                    return;
                }
            }
            notified.await;
        }
    }

    fn deadline(&self) -> Duration {
        #[cfg(any(test, feature = "test-faults"))]
        if let Some(d) = *self.deadline_override.lock().unwrap_or_else(|e| e.into_inner()) {
            return d;
        }
        ACTIVITY_DEADLINE
    }

    #[cfg(any(test, feature = "test-faults"))]
    pub fn set_deadline(&self, deadline: Option<Duration>) {
        *self.deadline_override.lock().unwrap_or_else(|e| e.into_inner()) = deadline;
    }

    fn note_skipped(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.skipped += 1;
    }

    fn note_dedup(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.dedup_hits += 1;
    }

    fn resolved_cache_key(&self, spec: &ActivitySpec, unridden_weights: Option<String>) -> Option<String> {
        let mut weights = None;
        let model = match spec.provider {
            DecisionProvider::Off => return None,
            DecisionProvider::Typesafe => {
                if crate::typesafe::is_versioned(&spec.configured_model) {
                    spec.configured_model.clone()
                } else {
                    let state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    state
                        .alias_models
                        .get(&(
                            spec.provider.as_str().to_string(),
                            spec.configured_model.clone(),
                            spec.base_url.clone(),
                        ))?
                        .1
                        .clone()
                }
            }
            DecisionProvider::Unridden => {
                weights = Some(unridden_weights?);
                crate::unridden_run::API_MODEL.to_string()
            }
        };
        Some(
            DecisionKey { provider: spec.provider.as_str().into(), model, weights, rubric: spec.rubric.clone() }
                .cache_key(),
        )
    }

    pub(crate) fn apply_config_change(&self, prev: &Config, next: &Config, publish: impl FnOnce()) {
        let _commit = self.commit_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        publish();
        let prev_spec = configured_spec(prev, RUBRIC);
        let next_spec = configured_spec(next, RUBRIC);
        if prev_spec != next_spec {
            state.spec_gen += 1;
            let gen_now = state.spec_gen;
            self.spec_tx.send_replace(gen_now);
            let before = state.queue.len();
            state.queue.retain(|job| {
                job.spec_gen == gen_now && configured_spec(next, &job.spec.rubric).as_ref() == Some(&job.spec)
            });
            let dropped = before.saturating_sub(state.queue.len());
            state.metrics.stale_discarded += dropped as u64;
        }
        let active_alias = next_spec.and_then(|spec| {
            (spec.provider == DecisionProvider::Typesafe && !crate::typesafe::is_versioned(&spec.configured_model))
                .then_some((spec.provider.as_str().to_string(), spec.configured_model, spec.base_url))
        });
        match active_alias {
            Some(key) => state.alias_models.retain(|k, _| *k == key),
            None => state.alias_models.clear(),
        }
        if state.in_flight == 0 && state.queue.is_empty() {
            self.idle.notify_waiters();
        }
    }

    fn current_gen(&self) -> u64 {
        *self.spec_tx.borrow()
    }

    fn subscribe_gen(&self) -> tokio::sync::watch::Receiver<u64> {
        self.spec_tx.subscribe()
    }

    fn is_alias_superseded(&self, spec: &ActivitySpec, attempt_seq: u64, resolved_model: &str) -> bool {
        if spec.provider != DecisionProvider::Typesafe || crate::typesafe::is_versioned(&spec.configured_model) {
            return false;
        }
        let state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let key = (spec.provider.as_str().to_string(), spec.configured_model.clone(), spec.base_url.clone());
        state.alias_models.get(&key).is_some_and(|(existing_seq, existing_model)| {
            attempt_seq < *existing_seq && existing_model != resolved_model
        })
    }

    fn observe_alias_model(&self, spec: &ActivitySpec, attempt_seq: u64, resolved_model: &str) -> AliasObservation {
        if spec.provider != DecisionProvider::Typesafe || crate::typesafe::is_versioned(&spec.configured_model) {
            return AliasObservation::Current { moved: false };
        }
        let mut state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let key = (spec.provider.as_str().to_string(), spec.configured_model.clone(), spec.base_url.clone());
        if let Some((existing_seq, existing_model)) = state.alias_models.get(&key)
            && attempt_seq < *existing_seq
        {
            return if existing_model == resolved_model {
                AliasObservation::Current { moved: false }
            } else {
                AliasObservation::Superseded
            };
        }
        let moved = state.alias_models.get(&key).is_some_and(|(_, m)| m != resolved_model);
        state.alias_models.insert(key, (attempt_seq, resolved_model.to_string()));
        AliasObservation::Current { moved }
    }
}

fn configured_spec(config: &Config, rubric: &str) -> Option<ActivitySpec> {
    if !config.decisions.activity {
        return None;
    }
    match config.decision_provider() {
        DecisionProvider::Off => None,
        DecisionProvider::Typesafe => config.typesafe.enabled.then(|| ActivitySpec {
            provider: DecisionProvider::Typesafe,
            configured_model: config.typesafe.model.clone(),
            base_url: Some(config.typesafe.base_url.clone()),
            api_key: config.typesafe.api_key.clone(),
            timeout_secs: Some(config.typesafe.timeout_secs),
            rubric: rubric.into(),
        }),
        DecisionProvider::Unridden => Some(ActivitySpec {
            provider: DecisionProvider::Unridden,
            configured_model: "unridden".into(),
            base_url: None,
            api_key: None,
            timeout_secs: None,
            rubric: rubric.into(),
        }),
    }
}

fn flight_key_for(spec: &ActivitySpec) -> String {
    DecisionKey {
        provider: spec.provider.as_str().into(),
        model: spec.configured_model.clone(),
        weights: None,
        rubric: spec.rubric.clone(),
    }
    .cache_key()
}

pub fn active_key(config: &Config, rubric: &str) -> Option<DecisionKey> {
    let spec = configured_spec(config, rubric)?;
    Some(DecisionKey {
        provider: spec.provider.as_str().into(),
        model: spec.configured_model,
        weights: None,
        rubric: spec.rubric,
    })
}

pub fn build_query(excerpt: &str, rubric: &str, deadline: Duration) -> Decide {
    let mut criteria = Map::new();
    criteria.insert(
        "implementation".into(),
        json!("Currently writing, editing, refactoring, or building code, configuration, or docs."),
    );
    criteria.insert(
        "testing".into(),
        json!("Currently running, writing, or debugging local tests, linters, builds, or verification checks."),
    );
    criteria.insert(
        "review".into(),
        json!("Currently reviewing code, running a review loop, or reading review comments or PR feedback."),
    );
    criteria.insert(
        "waiting for CI".into(),
        json!("Currently waiting for remote CI checks, pipelines, or automated PR reviewers to finish."),
    );
    criteria.insert(
        "addressing feedback".into(),
        json!("Currently making fixes or updates in response to review comments, requested changes, or PR feedback."),
    );
    criteria.insert(
        UNCLEAR_CHOICE.into(),
        json!(
            "Too vague, ambiguous, a status or bookkeeping note, or does not clearly fit one of the five activities."
        ),
    );

    let instructions = json!(
        "Classify what the agent is currently doing now from its latest progress note. \
         If the note mentions a finished earlier step and a new current step (such as tests passed, now reading review comments), \
         classify the current step. Choose \"unclear\" if the evidence is weak or ambiguous."
    );
    let query = Query::Choice { instructions: Some(instructions), criteria };
    Decide {
        state: json!(excerpt),
        questions: BTreeMap::from([(QUESTION_NAME.to_string(), query)]),
        rubric: rubric.into(),
        deadline: Some(deadline),
    }
}

pub fn decide_label(decision: &Decision) -> Option<ActivityLabel> {
    let Verdict::Choice { choice, confidence, probabilities } = decision.answers.get(QUESTION_NAME)? else {
        return None;
    };
    if choice == UNCLEAR_CHOICE {
        return None;
    }
    let label = ActivityLabel::from_choice(choice)?;
    if !confidence.is_finite() || *confidence < MIN_CONFIDENCE {
        return None;
    }
    let top = probabilities.get(choice).copied()?;
    if !top.is_finite() || top < MIN_TOP_PROB {
        return None;
    }
    let runner_up =
        probabilities.iter().filter(|(k, _)| k.as_str() != choice.as_str()).map(|(_, v)| *v).fold(0.0_f64, f64::max);
    if !runner_up.is_finite() || (top - runner_up) < MIN_MARGIN {
        return None;
    }
    Some(label)
}

pub fn prepare_excerpt(raw: &str, redact: &dyn Fn(String) -> String) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_generated_notice(trimmed) || is_structured_json(trimmed) {
        return None;
    }
    let without_publishing = strip_publishing_tail(trimmed);
    let simplified = simplify_tokens(without_publishing);
    let redacted = redact_inline_secrets(&redact(simplified));
    let flat = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    let bounded =
        if flat.chars().count() > MAX_EXCERPT_CHARS { truncate_chars(&flat, MAX_EXCERPT_CHARS - 3) } else { flat };
    if !has_substantive_text(&bounded) {
        return None;
    }
    Some(bounded)
}

fn is_generated_notice(trimmed: &str) -> bool {
    let low = trimmed.get(..8).map(str::to_ascii_lowercase);
    matches!(low.as_deref(), Some(s) if s.starts_with("[inspan ") || s.starts_with("[t3cm "))
}

fn is_structured_json(trimmed: &str) -> bool {
    let looks_json =
        (trimmed.starts_with('{') && trimmed.ends_with('}')) || (trimmed.starts_with('[') && trimmed.ends_with(']'));
    looks_json && serde_json::from_str::<Value>(trimmed).is_ok()
}

fn strip_publishing_tail(text: &str) -> &str {
    let mut start = 0;
    while let Some(pos) = text[start..].find("Publishing:") {
        let abs = start + pos;
        let boundary = abs == 0 || text[..abs].chars().next_back().is_some_and(char::is_whitespace);
        if boundary {
            return text[..abs].trim_end();
        }
        start = abs + "Publishing:".len();
    }
    text
}

/// Turns `[[kind:label]]` board tokens into `label` so classification sees plain text.
fn simplify_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        if let Some(close) = after.find("]]") {
            let inner = &after[..close];
            if let Some((_, label)) = inner.split_once(':') {
                out.push_str(label);
            } else {
                out.push_str(inner);
            }
            rest = &after[close + 2..];
        } else {
            out.push_str(&rest[open..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn redact_inline_secrets(text: &str) -> String {
    let text = redact_pem_blocks(text);
    let text = redact_urls(&text);
    let text = redact_kv_and_headers(&text);
    redact_tokens(&text)
}

fn redact_pem_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("-----BEGIN ") {
        out.push_str(&rest[..start]);
        out.push_str(REDACTED);
        let after = &rest[start + "-----BEGIN ".len()..];
        if let Some(end_tag) = after.find("-----END ") {
            let tail = &after[end_tag + "-----END ".len()..];
            if let Some(end_dashes) = tail.find("-----") {
                rest = &tail[end_dashes + "-----".len()..];
                continue;
            }
        }
        return out;
    }
    out.push_str(rest);
    out
}

/// Parses every URL (`scheme://...`) with `reqwest::Url` and strips userinfo, queries, and
/// fragments (including IPv6 hosts and literal apostrophes). Recognizes enclosing `"..."`,
/// `'...'`, and `<...>` delimiters separately from characters inside the URL, and replaces any
/// unparseable URL candidate with `[redacted]`.
fn redact_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(scheme_pos) = rest.find("://") {
        let before = &rest[..scheme_pos];
        let scheme_len =
            before.bytes().rev().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')).count();
        let url_start = scheme_pos - scheme_len;
        let enclosing = if url_start > 0 {
            match rest.as_bytes()[url_start - 1] {
                b'"' => Some(b'"'),
                b'\'' => Some(b'\''),
                b'<' => Some(b'>'),
                _ => None,
            }
        } else {
            None
        };
        out.push_str(&rest[..url_start]);
        let after_scheme = scheme_pos + 3;
        let tail = &rest[after_scheme..];
        let raw_end = find_url_end(tail, enclosing);
        let candidate = &rest[url_start..after_scheme + raw_end];
        let trimmed = trim_url_trailing_punct(candidate, enclosing);
        let trailing = &candidate[trimmed.len()..];
        let has_nested_scheme = trimmed.get(scheme_len + 3..).is_some_and(|rest_url| rest_url.contains("://"));
        if scheme_len > 0
            && !has_nested_scheme
            && let Ok(mut parsed) = reqwest::Url::parse(trimmed)
        {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.set_query(None);
            parsed.set_fragment(None);
            out.push_str(parsed.as_str());
        } else {
            out.push_str(REDACTED);
        }
        out.push_str(trailing);
        rest = &tail[raw_end..];
    }
    out.push_str(rest);
    out
}

fn find_url_end(tail: &str, enclosing: Option<u8>) -> usize {
    let bytes = tail.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            return i;
        }
        if let Some(delim) = enclosing {
            if delim == b'"' && b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == delim {
                if delim == b'\'' {
                    let at_boundary = i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace();
                    if !at_boundary {
                        i += 1;
                        continue;
                    }
                }
                return i;
            }
        }
        i += 1;
    }
    bytes.len()
}

fn trim_url_trailing_punct(s: &str, enclosing: Option<u8>) -> &str {
    let mut end = s.len();
    let mut stripped_quote = false;
    loop {
        let cur = &s[..end];
        let Some(last) = cur.chars().next_back() else {
            break;
        };
        let strip = match last {
            ',' | '.' | ';' => true,
            '\'' if enclosing == Some(b'\'') && !stripped_quote => {
                stripped_quote = true;
                true
            }
            ')' => cur.matches(')').count() > cur.matches('(').count(),
            ']' => cur.matches(']').count() > cur.matches('[').count(),
            _ => false,
        };
        if strip {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    &s[..end]
}

/// Redacts credential values in HTTP headers (`Authorization: ...`, `Cookie: a=1; b=2`,
/// `x-api-key:...`), inline JSON (`"apiKey":"..."`, `"token": "..."`), and `key=value` pairs.
fn redact_kv_and_headers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let Some((name_end, is_quoted, quote_ch, full_line_header)) = match_sensitive_key(text, i) else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        };
        let mut cursor = name_end;
        if is_quoted {
            if cursor >= bytes.len() || bytes[cursor] != quote_ch {
                let ch = text[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            cursor += 1;
        }
        let skip_ws = |b: u8| if is_quoted { b.is_ascii_whitespace() } else { matches!(b, b' ' | b'\t') };
        while cursor < bytes.len() && skip_ws(bytes[cursor]) {
            cursor += 1;
        }
        if cursor >= bytes.len() || !matches!(bytes[cursor], b':' | b'=') {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let sep = bytes[cursor];
        cursor += 1; // consume ':' or '='
        while cursor < bytes.len() && skip_ws(bytes[cursor]) {
            cursor += 1;
        }
        if cursor >= bytes.len() || matches!(bytes[cursor], b'\n' | b'\r' | b',' | b'}' | b']') {
            out.push_str(&text[i..cursor]);
            i = cursor;
            continue;
        }
        out.push_str(&text[i..cursor]);
        if matches!(bytes[cursor], b'"' | b'\'') {
            let q = bytes[cursor];
            out.push(q as char);
            cursor += 1;
            let mut escaped = false;
            while cursor < bytes.len() {
                let b = bytes[cursor];
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == q {
                    break;
                }
                cursor += 1;
            }
            out.push_str(REDACTED);
            if cursor < bytes.len() && bytes[cursor] == q {
                out.push(q as char);
                cursor += 1;
            }
            i = cursor;
        } else if full_line_header && sep == b':' {
            while cursor < bytes.len() && !matches!(bytes[cursor], b'\n' | b'\r') {
                cursor += 1;
            }
            out.push_str(REDACTED);
            i = cursor;
        } else {
            let val_start = cursor;
            while cursor < bytes.len()
                && !bytes[cursor].is_ascii_whitespace()
                && !matches!(bytes[cursor], b',' | b';' | b'}' | b']' | b')')
            {
                cursor += 1;
            }
            let first_word = &text[val_start..cursor];
            // Consume a second token when the value begins with an auth scheme (`Bearer <token>`).
            if matches!(first_word.to_ascii_lowercase().as_str(), "bearer" | "basic" | "token") {
                let mut after_scheme = cursor;
                while after_scheme < bytes.len() && matches!(bytes[after_scheme], b' ' | b'\t') {
                    after_scheme += 1;
                }
                if after_scheme > cursor && after_scheme < bytes.len() {
                    let mut tok_end = after_scheme;
                    while tok_end < bytes.len()
                        && !bytes[tok_end].is_ascii_whitespace()
                        && !matches!(bytes[tok_end], b',' | b';' | b'}' | b']' | b')' | b'"' | b'\'')
                    {
                        tok_end += 1;
                    }
                    cursor = tok_end;
                }
            }
            out.push_str(REDACTED);
            i = cursor;
        }
    }
    out
}

fn match_sensitive_key(text: &str, pos: usize) -> Option<(usize, bool, u8, bool)> {
    let bytes = text.as_bytes();
    let (start, quoted, quote_ch) = if matches!(bytes[pos], b'"' | b'\'') {
        (pos + 1, true, bytes[pos])
    } else {
        if pos > 0 && is_ident_byte(bytes[pos - 1]) {
            return None;
        }
        (pos, false, 0)
    };
    let mut end = start;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }
    if end == start {
        return None;
    }
    let key = &text[start..end];
    let low = key.to_ascii_lowercase();
    let full_line = FULL_LINE_HEADERS.contains(&low.as_str());
    is_sensitive_name(&low).then_some((end, quoted, quote_ch, full_line))
}

fn is_sensitive_name(low: &str) -> bool {
    if SENSITIVE_FIELDS.iter().any(|f| low == *f || low.ends_with(&format!("_{f}")) || low.ends_with(&format!("-{f}")))
    {
        return true;
    }
    const SUFFIXES: &[&str] =
        &["token", "secret", "password", "passwd", "apikey", "privatekey", "authorization", "cookie", "credential"];
    SUFFIXES.iter().any(|s| low.ends_with(s))
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn redact_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_auth_scheme = false;
    for (idx, word) in text.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        if prev_auth_scheme && word.len() >= 6 && word != REDACTED {
            out.push_str(REDACTED);
            prev_auth_scheme = false;
            continue;
        }
        let low = word.to_ascii_lowercase();
        if let Some((scheme, rest)) = low.split_once(':').or_else(|| low.split_once('='))
            && matches!(scheme, "bearer" | "basic" | "token")
            && rest.len() >= 6
        {
            out.push_str(&word[..scheme.len() + 1]);
            out.push_str(REDACTED);
            prev_auth_scheme = false;
            continue;
        }
        prev_auth_scheme = matches!(low.as_str(), "bearer" | "basic" | "token");
        if has_secret_prefix(word) || is_jwt_like(word) {
            out.push_str(REDACTED);
        } else {
            out.push_str(word);
        }
    }
    out
}

fn token_value_candidate(word: &str) -> &str {
    fn trim(s: &str) -> &str {
        s.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
    }
    let stripped = trim(word);
    trim(stripped.rsplit_once('=').map_or(stripped, |(_, rhs)| rhs))
}

fn has_secret_prefix(word: &str) -> bool {
    let candidate = token_value_candidate(word);
    SECRET_PREFIXES.iter().any(|prefix| {
        candidate.strip_prefix(prefix).is_some_and(|rest| {
            rest.len() >= 8 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
    })
}

fn is_jwt_like(word: &str) -> bool {
    let candidate = token_value_candidate(word);
    if !candidate.starts_with("eyJ") {
        return false;
    }
    let mut parts = candidate.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(b), Some(c), None) => {
            a.len() >= 8
                && b.len() >= 8
                && c.len() >= 8
                && [a, b, c].iter().all(|p| p.bytes().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-')))
        }
        _ => false,
    }
}

fn has_substantive_text(text: &str) -> bool {
    let without_redacted = text.replace(REDACTED, "");
    without_redacted.chars().any(char::is_alphabetic)
}

/// Matches `board::newer`: newer timestamp wins; on a same-second tie the ticket's own
/// message outranks a worker's, and equal-precedence ties break by higher message sequence.
fn is_newer_job(incoming: &ActivityJob, existing: &ActivityJob) -> bool {
    let (a, b) = (parse_ts(&incoming.at), parse_ts(&existing.at));
    if a != b {
        return a > b;
    }
    if incoming.is_ticket != existing.is_ticket {
        return incoming.is_ticket;
    }
    incoming.seq > existing.seq
}

async fn wait_for_gen_change(gen_rx: &mut tokio::sync::watch::Receiver<u64>, expected_gen: u64) {
    loop {
        if *gen_rx.borrow() != expected_gen {
            return;
        }
        if gen_rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Wf {
    pub fn activity_metrics(&self) -> ActivityMetrics {
        self.activity.metrics()
    }

    pub async fn wait_activity_idle(&self) {
        self.activity.wait_idle().await;
    }

    #[cfg(any(test, feature = "test-faults"))]
    pub fn set_activity_deadline(&self, deadline: Option<Duration>) {
        self.activity.set_deadline(deadline);
    }

    pub(crate) fn activity_enabled(&self) -> bool {
        configured_spec(&self.config(), RUBRIC).is_some()
    }

    pub(crate) fn active_activity_cache_key(&self) -> Option<String> {
        let cfg = self.config();
        let spec = configured_spec(&cfg, RUBRIC)?;
        self.activity.resolved_cache_key(&spec, self.unridden_weights(&spec))
    }

    fn unridden_weights(&self, spec: &ActivitySpec) -> Option<String> {
        (spec.provider == DecisionProvider::Unridden).then(|| self.unridden_installed()).flatten().map(|i| i.weights)
    }

    pub(crate) fn maybe_classify_activity(&self, candidate: ActivityCandidate) {
        self.enqueue_activity(candidate, RUBRIC);
    }

    /// Public entry point for tests to re-submit a stored handle with a specific rubric version
    /// (verifying handle + model + rubric deduplication without creating a new message).
    #[cfg(any(test, feature = "test-faults"))]
    pub fn classify_activity_for_test(&self, handle: &str, ticket: &str, body: &str, rubric: &str) {
        let msg = self.store.msg_get(handle).ok().flatten();
        let is_ticket = msg.as_ref().is_none_or(|m| m.from == ticket);
        let at = msg.map(|m| m.at).unwrap_or_else(|| self.now());
        self.enqueue_activity(
            ActivityCandidate {
                handle: handle.to_string(),
                ticket: ticket.to_string(),
                is_ticket,
                body: body.to_string(),
                at,
            },
            rubric,
        );
    }

    fn enqueue_activity(&self, candidate: ActivityCandidate, rubric: &str) {
        let seq = handle_seq(&candidate.handle).unwrap_or(0);
        let spawn = {
            let mut state = self.activity.inner.lock().unwrap_or_else(|e| e.into_inner());
            let cfg = self.config();
            let Some(spec) = configured_spec(&cfg, rubric) else {
                state.metrics.skipped += 1;
                return;
            };
            let spec_gen = state.spec_gen;
            let flight_key = (candidate.handle.clone(), flight_key_for(&spec));
            if state.in_flight_keys.contains(&flight_key) || state.queue.iter().any(|q| q.flight_key == flight_key) {
                state.metrics.dedup_hits += 1;
                return;
            }
            let job = ActivityJob {
                handle: candidate.handle,
                seq,
                at: candidate.at,
                ticket: candidate.ticket,
                is_ticket: candidate.is_ticket,
                body: candidate.body,
                spec,
                spec_gen,
                flight_key,
            };
            if state.in_flight < MAX_CONCURRENT {
                state.in_flight += 1;
                state.in_flight_keys.insert(job.flight_key.clone());
                Some(job)
            } else {
                state.queue_push_latest(job);
                None
            }
        };
        if let Some(job) = spawn {
            if let Some(wf) = self.me.upgrade() {
                tokio::spawn(async move {
                    wf.run_activity_worker(job).await;
                });
            } else {
                let mut state = self.activity.inner.lock().unwrap_or_else(|e| e.into_inner());
                state.in_flight_keys.remove(&job.flight_key);
                state.in_flight = state.in_flight.saturating_sub(1);
                if state.in_flight == 0 && state.queue.is_empty() {
                    self.activity.idle.notify_waiters();
                }
            }
        }
    }

    async fn run_activity_worker(self: Arc<Self>, mut job: ActivityJob) {
        loop {
            let flight_key = job.flight_key.clone();
            self.process_activity_job(&job).await;
            let next = {
                let mut state = self.activity.inner.lock().unwrap_or_else(|e| e.into_inner());
                state.in_flight_keys.remove(&flight_key);
                if let Some(next_job) = state.queue.pop_front() {
                    state.in_flight_keys.insert(next_job.flight_key.clone());
                    Some(next_job)
                } else {
                    state.in_flight = state.in_flight.saturating_sub(1);
                    if state.in_flight == 0 && state.queue.is_empty() {
                        self.activity.idle.notify_waiters();
                    }
                    None
                }
            };
            match next {
                Some(next_job) => job = next_job,
                None => return,
            }
        }
    }

    async fn process_activity_job(&self, job: &ActivityJob) {
        let mut gen_rx = self.activity.subscribe_gen();
        let cfg = self.config();
        if *gen_rx.borrow_and_update() != job.spec_gen
            || configured_spec(&cfg, &job.spec.rubric).as_ref() != Some(&job.spec)
        {
            self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.stale_discarded += 1;
            return;
        }
        let Some(excerpt) = prepare_excerpt(&job.body, &self.redactor()) else {
            self.activity.note_skipped();
            return;
        };
        if !matches!(self.latest_ticket_handle(&job.ticket), Ok(Some(ref latest)) if latest == &job.handle) {
            self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.stale_discarded += 1;
            return;
        }
        if let Some(cache_key) = self.activity.resolved_cache_key(&job.spec, self.unridden_weights(&job.spec))
            && self.store.activity_label_has(&job.handle, &cache_key).unwrap_or(false)
        {
            self.activity.note_dedup();
            return;
        }
        let deadline = self.activity.deadline();
        let ask = build_query(&excerpt, &job.spec.rubric, deadline);
        {
            let mut state = self.activity.inner.lock().unwrap_or_else(|e| e.into_inner());
            state.metrics.eligible_notes += 1;
            state.metrics.calls += 1;
        }
        let result = tokio::select! {
            biased;
            _ = wait_for_gen_change(&mut gen_rx, job.spec_gen) => {
                self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.stale_discarded += 1;
                tracing::debug!(handle = %job.handle, outcome = "config_cancelled", "activity classification cancelled");
                return;
            }
            res = self.decide_with(&cfg, ask) => res,
        };
        match result {
            Ok(decision) => {
                let label = decide_label(&decision);
                let label_str = label.map(ActivityLabel::as_str);
                let outcome = if label.is_some() { "labeled" } else { "abstained" };
                let now = self.now();
                let resolved_key = decision.key.cache_key();
                let notify = {
                    let _commit = self.activity.commit_lock.lock().unwrap_or_else(|e| e.into_inner());
                    if self.activity.current_gen() != job.spec_gen
                        || configured_spec(&self.config(), &job.spec.rubric).as_ref() != Some(&job.spec)
                    {
                        self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.stale_discarded += 1;
                        tracing::debug!(handle = %job.handle, outcome = "config_changed", "activity classification discarded");
                        return;
                    }
                    if self.activity.is_alias_superseded(&job.spec, decision.attempt_seq, &decision.key.model) {
                        self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.stale_discarded += 1;
                        tracing::debug!(
                            handle = %job.handle,
                            outcome = "alias_superseded",
                            "activity classification discarded"
                        );
                        return;
                    }
                    let stored = match self.store.activity_label_put_if_latest(
                        &job.ticket,
                        &job.handle,
                        &resolved_key,
                        label_str,
                        outcome,
                        Some(decision.key.model.as_str()),
                        &now,
                    ) {
                        Ok(stored) => stored,
                        Err(e) => {
                            tracing::warn!(handle = %job.handle, "could not store activity label: {e:#}");
                            self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.errors += 1;
                            return;
                        }
                    };
                    if !stored {
                        self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.stale_discarded += 1;
                        tracing::debug!(handle = %job.handle, outcome = "stale_discarded", "activity classification discarded");
                        return;
                    }
                    let alias_moved =
                        match self.activity.observe_alias_model(&job.spec, decision.attempt_seq, &decision.key.model) {
                            AliasObservation::Current { moved } => moved,
                            AliasObservation::Superseded => {
                                self.activity
                                    .inner
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .metrics
                                    .stale_discarded += 1;
                                tracing::debug!(
                                    handle = %job.handle,
                                    outcome = "alias_superseded",
                                    "activity classification discarded"
                                );
                                return;
                            }
                        };
                    {
                        let mut state = self.activity.inner.lock().unwrap_or_else(|e| e.into_inner());
                        if label.is_some() {
                            state.metrics.labeled += 1;
                        } else {
                            state.metrics.abstained += 1;
                        }
                    }
                    label.is_some() || alias_moved
                };
                tracing::debug!(
                    handle = %job.handle,
                    outcome,
                    label = label_str.unwrap_or("none"),
                    "activity classification finished"
                );
                if notify {
                    self.changed();
                }
            }
            Err(DecideError::Typesafe(TypesafeError::Timeout) | DecideError::Timeout) => {
                self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.timeouts += 1;
                tracing::debug!(handle = %job.handle, outcome = "timeout", "activity classification timed out");
            }
            Err(DecideError::Off) => {
                self.activity.note_skipped();
            }
            Err(e) => {
                self.activity.inner.lock().unwrap_or_else(|e| e.into_inner()).metrics.errors += 1;
                tracing::debug!(handle = %job.handle, outcome = e.code(), "activity classification failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice_decision(choice: &str, confidence: f64, probs: &[(&str, f64)]) -> Decision {
        let probabilities: BTreeMap<String, f64> = probs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
        Decision {
            key: DecisionKey {
                provider: "typesafe".into(),
                model: "jev-1.16.0".into(),
                weights: None,
                rubric: RUBRIC.into(),
            },
            answers: BTreeMap::from([(
                QUESTION_NAME.to_string(),
                Verdict::Choice { choice: choice.to_string(), confidence, probabilities },
            )]),
            attempt_seq: 0,
        }
    }

    #[test]
    fn excerpt_skips_generated_structured_and_empty_notes() {
        let noop = |s: String| s;
        for skip in [
            "",
            "   \n\t ",
            "[inspan note from=worker msg=m1]\nhello",
            "[t3cm nudge from=watcher]\ncheck in",
            r#"{"event":"pr_opened","number":42}"#,
            r#"["item1","item2"]"#,
            "Publishing: pr skill; passes: none",
            "   --- 123 ---   ",
        ] {
            assert_eq!(prepare_excerpt(skip, &noop), None, "expected skip for {skip:?}");
        }
    }

    #[test]
    fn excerpt_redacts_secrets_strips_publishing_and_bounds_length() {
        let custom_redact = |s: String| s.replace("SUPER_SECRET_T3", REDACTED);
        let raw = "Tests passed, now reading review comments on [[pr:widgets#81]] with Bearer SYNTH_BEARER_TOKEN_12345 and ghp_1234567890abcdef and https://alice:pass123@git.example.com/repo and SUPER_SECRET_T3\nPublishing: pr skill; passes: none";
        let excerpt = prepare_excerpt(raw, &custom_redact).unwrap();
        assert!(excerpt.contains("Tests passed, now reading review comments on widgets#81"));
        assert!(!excerpt.contains("SYNTH_BEARER_TOKEN_12345"), "{excerpt}");
        assert!(!excerpt.contains("ghp_1234567890abcdef"), "{excerpt}");
        assert!(!excerpt.contains("alice:pass123"), "{excerpt}");
        assert!(!excerpt.contains("SUPER_SECRET_T3"), "{excerpt}");
        assert!(!excerpt.contains("Publishing:"), "{excerpt}");

        let long = format!("Working on implementation: {}", "a".repeat(1000));
        let bounded = prepare_excerpt(&long, &custom_redact).unwrap();
        assert!(bounded.chars().count() <= MAX_EXCERPT_CHARS, "len={}", bounded.chars().count());
    }

    #[test]
    fn excerpt_redacts_query_params_nospace_headers_inline_json_and_jwts() {
        let noop = |s: String| s;
        // Assemble synthetic JWT test fixtures at runtime so static secret scanners do not match literals.
        let jwt_hdr = ["eyJ", "hbGciOiJIUzI1NiJ9"].concat();
        let jwt_pay = ["eyJ", "zdWIiOiIxMjM0NTY3OCJ9"].concat();
        let synth_jwt = format!("{jwt_hdr}.{jwt_pay}.SYNTH_JWT_SIG_12345");
        let jwt_sample = format!(
            "Verified jwt {synth_jwt}, sentence-ending {synth_jwt}., quoted JWT=\"{synth_jwt}\", SESSION='{synth_jwt}', and FOO=\"ghp_1234567890abcdef\"."
        );
        let samples: [(&str, &[&str]); 5] = [
            (
                "Checking webhook https://hooks.example.com/cb?%74oken=SYNTH_Q_TOK_99&api_key=SYNTH_API_KEY_88&page=2#access_token=SYNTH_FRAG_77 and https://user:pass@[::1]:8080/cb?token=SYNTH_IPV6_TOK#frag=SYNTH_IPV6_FRAG and http://[::1]bad?secret=SYNTH_BAD_URL and https://example.com/cb?q=o'reilly&token=SYNTH_APOS_TOK#frag=SYNTH_APOS_FRAG and 'https://example.com/cb?q=o'reilly&token=SYNTH_Q_APOS_TOK' and 'https://example.com/cb?a=x';token=SYNTH_APOS_PUNCT_1' and 'https://example.com/cb?a=x'!'&token=SYNTH_APOS_PUNCT_2', and https://a.example/old,https://alice:SYNTH_ADJ_PASS@b.example/new",
                &[
                    "SYNTH_Q_TOK_99",
                    "SYNTH_API_KEY_88",
                    "SYNTH_FRAG_77",
                    "SYNTH_IPV6_TOK",
                    "SYNTH_IPV6_FRAG",
                    "SYNTH_BAD_URL",
                    "SYNTH_APOS_TOK",
                    "SYNTH_APOS_FRAG",
                    "SYNTH_Q_APOS_TOK",
                    "SYNTH_APOS_PUNCT_1",
                    "SYNTH_APOS_PUNCT_2",
                    "SYNTH_ADJ_PASS",
                    "user:pass",
                ],
            ),
            (
                "Debugging 401 with Authorization:Bearer SYNTH_NOSPACE_BEARER\nCookie: a=1; session=SYNTH_COOKIE_1; csrf=SYNTH_COOKIE_2\nx-api-key:SYNTH_HEADER_KEY\nNow running tests",
                &["SYNTH_NOSPACE_BEARER", "SYNTH_COOKIE_1", "SYNTH_COOKIE_2", "SYNTH_HEADER_KEY"],
            ),
            (
                r#"Auth diagnostic returned {"apiKey":"SYNTH_JSON_KEY","accessToken":"SYNTH_CAMEL_TOK","clientSecret":"SYNTH_CAMEL_SEC","token":"SYNTH_JSON_TOK","password":"SYNTH_JSON_PW","status":401}"#,
                &["SYNTH_JSON_KEY", "SYNTH_CAMEL_TOK", "SYNTH_CAMEL_SEC", "SYNTH_JSON_TOK", "SYNTH_JSON_PW"],
            ),
            (
                "Debugging login response:\n{\n  \"password\":\n    \"SYNTH_MULTILINE_PW\",\n  \"apiKey\"\n    :\n    \"SYNTH_MULTILINE_KEY\"\n}",
                &["SYNTH_MULTILINE_PW", "SYNTH_MULTILINE_KEY"],
            ),
            (&jwt_sample, &["SYNTH_JWT_SIG_12345", "ghp_1234567890abcdef"]),
        ];
        for (raw, secrets) in samples {
            let excerpt = prepare_excerpt(raw, &noop).unwrap();
            for secret in secrets {
                assert!(!excerpt.contains(secret), "secret {secret} leaked in {excerpt:?}");
            }
        }
    }

    #[test]
    fn queued_job_ordering_keeps_newer_note() {
        let spec = ActivitySpec {
            provider: DecisionProvider::Typesafe,
            configured_model: "jev-1.16.0".into(),
            base_url: None,
            api_key: None,
            timeout_secs: None,
            rubric: RUBRIC.into(),
        };
        let mk = |handle: &str, seq: i64, at: &str, is_ticket: bool| ActivityJob {
            handle: handle.into(),
            seq,
            at: at.into(),
            ticket: "t1".into(),
            is_ticket,
            body: handle.into(),
            spec: spec.clone(),
            spec_gen: 0,
            flight_key: (handle.into(), "k".into()),
        };
        let older = mk("m10", 10, "2026-12-17T10:00:00Z", true);
        let newer = mk("m11", 11, "2026-12-17T10:01:00Z", false);
        assert!(is_newer_job(&newer, &older));
        assert!(!is_newer_job(&older, &newer));

        // Same-second tie: ticket's own note outranks a worker's note even with a smaller seq.
        let ticket_tie = mk("m20", 20, "2026-12-17T10:02:00Z", true);
        let worker_tie = mk("m21", 21, "2026-12-17T10:02:00Z", false);
        assert!(!is_newer_job(&worker_tie, &ticket_tie), "worker must not evict same-second ticket note");
        assert!(is_newer_job(&ticket_tie, &worker_tie), "ticket must replace same-second worker note");

        // Same-second tie between two worker notes breaks by higher seq.
        let worker_tie_2 = mk("m22", 22, "2026-12-17T10:02:00Z", false);
        assert!(is_newer_job(&worker_tie_2, &worker_tie));
        assert!(!is_newer_job(&worker_tie, &worker_tie_2));

        // Exercise real queue replacement in both arrival orders when all workers are busy.
        let mut q1 = ActivityState { in_flight: MAX_CONCURRENT, ..Default::default() };
        q1.queue_push_latest(ticket_tie.clone());
        q1.queue_push_latest(worker_tie.clone());
        assert_eq!(q1.queue.len(), 1);
        assert_eq!(q1.queue[0].handle, "m20", "ticket note stays queued over same-second worker note");

        let mut q2 = ActivityState { in_flight: MAX_CONCURRENT, ..Default::default() };
        q2.queue_push_latest(worker_tie);
        q2.queue_push_latest(ticket_tie);
        assert_eq!(q2.queue.len(), 1);
        assert_eq!(q2.queue[0].handle, "m20", "ticket note replaces same-second worker note in queue");
    }

    #[test]
    fn decide_label_accepts_clear_choices_and_abstains_on_weak_or_unclear() {
        let clear = choice_decision(
            "review",
            0.88,
            &[
                ("implementation", 0.03),
                ("testing", 0.05),
                ("review", 0.88),
                ("waiting for CI", 0.01),
                ("addressing feedback", 0.02),
                ("unclear", 0.01),
            ],
        );
        assert_eq!(decide_label(&clear), Some(ActivityLabel::Review));

        let unclear = choice_decision(
            "unclear",
            0.85,
            &[
                ("implementation", 0.05),
                ("testing", 0.03),
                ("review", 0.03),
                ("waiting for CI", 0.02),
                ("addressing feedback", 0.02),
                ("unclear", 0.85),
            ],
        );
        assert_eq!(decide_label(&unclear), None);

        let low_conf = choice_decision(
            "testing",
            0.42,
            &[
                ("implementation", 0.15),
                ("testing", 0.60),
                ("review", 0.10),
                ("waiting for CI", 0.05),
                ("addressing feedback", 0.05),
                ("unclear", 0.05),
            ],
        );
        assert_eq!(decide_label(&low_conf), None);

        let narrow_margin = choice_decision(
            "review",
            0.70,
            &[
                ("implementation", 0.02),
                ("testing", 0.45),
                ("review", 0.50),
                ("waiting for CI", 0.01),
                ("addressing feedback", 0.01),
                ("unclear", 0.01),
            ],
        );
        assert_eq!(decide_label(&narrow_margin), None);
    }

    #[test]
    fn query_contains_all_six_choice_categories() {
        let decide = build_query("Tests passed, now reading review comments", RUBRIC, ACTIVITY_DEADLINE);
        assert_eq!(decide.rubric, RUBRIC);
        let Query::Choice { criteria, .. } = &decide.questions[QUESTION_NAME] else {
            panic!("expected Choice query");
        };
        for key in ["implementation", "testing", "review", "waiting for CI", "addressing feedback", "unclear"] {
            assert!(criteria.contains_key(key), "missing choice {key}");
        }
        assert_eq!(criteria.len(), 6);
    }
}
