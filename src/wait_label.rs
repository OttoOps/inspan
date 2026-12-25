use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::activity::{
    ActivitySpec, MAX_CONCURRENT, SECRET_PREFIXES, UNCLEAR_CHOICE, confident_choice, configured_spec,
    has_substantive_text, prepare_excerpt, redact_inline_secrets, wait_for_gen_change,
};
use crate::board::BOARD;
use crate::decide::{DecideError, Decision, DecisionProvider, Query};
use crate::markdown;
use crate::store::Link;
use crate::typesafe::TypesafeError;
use crate::upstream::REDACTED;
use crate::wf::Wf;

pub const RUBRIC: &str = "wait-v1";
pub const MAX_GATE_CHARS: usize = 200;

const QUESTION_NAME: &str = "wait";
const OPAQUE_MIN_CHARS: usize = 16;
const PROTOCOL_GATES: &[&str] = &["merge", "review", "user", crate::flow_run::EPIC_GATE];
const PROTOCOL_PREFIXES: &[&str] = &["delivery:", "relay:"];
const SCAN_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitLabel {
    ExternalApproval,
    MissingInput,
    Ci,
    Review,
}

impl WaitLabel {
    pub const ALL: [WaitLabel; 4] =
        [WaitLabel::ExternalApproval, WaitLabel::MissingInput, WaitLabel::Ci, WaitLabel::Review];

    pub const fn as_str(self) -> &'static str {
        match self {
            WaitLabel::ExternalApproval => "external_approval",
            WaitLabel::MissingInput => "missing_input",
            WaitLabel::Ci => "ci",
            WaitLabel::Review => "review",
        }
    }

    pub const fn choice_key(self) -> &'static str {
        match self {
            WaitLabel::ExternalApproval => "external approval",
            WaitLabel::MissingInput => "missing input",
            WaitLabel::Ci => "CI",
            WaitLabel::Review => "review",
        }
    }

    const fn criterion(self) -> &'static str {
        match self {
            WaitLabel::ExternalApproval => {
                "Waiting for a person or team outside the agent to approve, grant, sign off, or allow something."
            }
            WaitLabel::MissingInput => {
                "Waiting for an answer, a file, a credential, a sign-in, or a decision the agent needs before it can go on."
            }
            WaitLabel::Ci => "Waiting for remote CI checks, pipelines, builds, deploys, or a merge queue to finish.",
            WaitLabel::Review => "Waiting for someone to review code, a pull request, a design, or a document.",
        }
    }

    pub fn from_choice(choice: &str) -> Option<WaitLabel> {
        WaitLabel::ALL.into_iter().find(|l| l.choice_key() == choice || l.as_str() == choice)
    }
}

/// Gate names the workflow itself sets. They carry state the board already shows, so they are never text to
/// classify.
pub fn is_protocol_gate(gate: &str) -> bool {
    PROTOCOL_GATES.contains(&gate) || PROTOCOL_PREFIXES.iter().any(|p| gate.starts_with(p))
}

/// The minimized text of a gate a thread opened in its own words, or `None` when the gate is not eligible. A stored
/// gate joins its words with underscores, which hides where a credential starts and ends, so a gate that any
/// redaction would change, or that holds a known credential prefix, is never sent rather than sent in part. The words
/// of a link stand in for it, and long opaque words are replaced whole.
pub fn gate_excerpt(gate: &str, redact: &dyn Fn(String) -> String) -> Option<String> {
    if is_protocol_gate(gate) || holds_secret_prefix(gate) {
        return None;
    }
    let spaced = gate.replace('_', " ");
    let untouched = |text: &str| {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        redact_inline_secrets(&redact(flat.clone())) == flat
    };
    if !untouched(gate) || !untouched(&spaced) || !untouched(&glued_to_separators(gate)) {
        return None;
    }
    let excerpt =
        prepare_excerpt(&markdown::unlink(gate).replace('_', " "), redact).filter(|e| !e.contains(REDACTED))?;
    let words: Vec<&str> = excerpt.split(' ').map(|w| if is_opaque(w) { REDACTED } else { w }).collect::<Vec<_>>();
    let joined = words.join(" ");
    let bounded = markdown::fit(&joined, MAX_GATE_CHARS);
    has_substantive_text(&bounded).then_some(bounded)
}

fn glued_to_separators(gate: &str) -> String {
    let chars: Vec<char> = gate.chars().collect();
    let separator = |at: Option<&char>| matches!(at, Some('=' | ':'));
    let mut out = String::with_capacity(gate.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '_' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let run = i;
        while i < chars.len() && chars[i] == '_' {
            i += 1;
        }
        if !separator(run.checked_sub(1).and_then(|k| chars.get(k))) && !separator(chars.get(i)) {
            out.extend(&chars[run..i]);
        }
    }
    out
}

pub(crate) fn holds_secret_prefix(text: &str) -> bool {
    SECRET_PREFIXES.iter().any(|prefix| {
        text.match_indices(prefix)
            .any(|(i, _)| text[..i].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric()))
    })
}

pub(crate) fn is_opaque(word: &str) -> bool {
    let core = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    core.chars().count() >= OPAQUE_MIN_CHARS
        && core.chars().any(|c| c.is_ascii_digit())
        && core.chars().any(|c| c.is_ascii_alphabetic())
        && core.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '/' | '=' | '.'))
}

pub(crate) fn questions() -> BTreeMap<String, Query> {
    let mut criteria = Map::new();
    for label in WaitLabel::ALL {
        criteria.insert(label.choice_key().into(), json!(label.criterion()));
    }
    criteria.insert(
        UNCLEAR_CHOICE.into(),
        json!("Too vague or ambiguous, more than one of the above, or not a wait on any of them."),
    );
    let instructions = json!(
        "An agent opened a wait and described it in a few words. Classify what it is waiting on. \
         Choose \"unclear\" if the words do not clearly name one of the choices."
    );
    BTreeMap::from([(QUESTION_NAME.to_string(), Query::Choice { instructions: Some(instructions), criteria })])
}

fn wait_spec(config: &crate::config::Config) -> Option<ActivitySpec> {
    configured_spec(config, RUBRIC).map(ActivitySpec::unprepared)
}

pub fn decide_wait(decision: &Decision) -> Option<WaitLabel> {
    confident_choice(decision, QUESTION_NAME).and_then(WaitLabel::from_choice)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitMetrics {
    pub calls: u64,
    pub dedup_hits: u64,
    pub labeled: u64,
    pub abstained: u64,
    pub stale_discarded: u64,
    pub timeouts: u64,
    pub errors: u64,
    pub skipped: u64,
}

/// One thread's open gate, by its exact words: new words are a new source, and the same words keep their answer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Source {
    thread: String,
    gate: String,
}

#[derive(Clone, Debug)]
struct Cached {
    generation: u64,
    provider: DecisionProvider,
    label: Option<WaitLabel>,
}

/// The answer for the model the board decorates with, or any answer while a hosted alias has no resolved version.
fn answer_for<'c>(
    answers: Option<&'c HashMap<String, Cached>>,
    generation: u64,
    active: Option<&str>,
) -> Option<&'c Cached> {
    let answers = answers?;
    match active {
        Some(key) => answers.get(key).filter(|c| c.generation == generation),
        None => answers.values().find(|c| c.generation == generation),
    }
}

#[derive(Clone, Debug)]
struct WaitJob {
    id: u64,
    source: Source,
    generation: u64,
    active: Option<String>,
    spec: ActivitySpec,
}

impl WaitJob {
    fn attempt(&self) -> (Source, u64, Option<String>) {
        (self.source.clone(), self.generation, self.active.clone())
    }
}

#[derive(Default)]
struct WaitState {
    cache: HashMap<Source, HashMap<String, Cached>>,
    tried: HashMap<(Source, u64, Option<String>), u64>,
    next_job: u64,
    busy: HashSet<Source>,
    queue: VecDeque<WaitJob>,
    in_flight: usize,
    metrics: WaitMetrics,
}

impl WaitState {
    /// Frees a job's attempt only while that job still holds it, so a stale job never frees a newer job's.
    fn release(&mut self, job: &WaitJob) {
        let attempt = job.attempt();
        if self.tried.get(&attempt) == Some(&job.id) {
            self.tried.remove(&attempt);
        }
    }

    fn idle(&self) -> bool {
        self.in_flight == 0 && self.queue.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct WaitRunner {
    inner: Mutex<WaitState>,
    idle: tokio::sync::Notify,
    scan_every: Mutex<Option<Duration>>,
}

impl WaitRunner {
    fn state(&self) -> std::sync::MutexGuard<'_, WaitState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.state().idle()
    }
}

fn joined_secrets(secrets: &[String]) -> Vec<String> {
    secrets
        .iter()
        .filter(|s| s.split_whitespace().nth(1).is_some())
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join("_"))
        .filter(|j| j.len() >= crate::upstream::MIN_SECRET_LEN)
        .collect()
}

fn redact_joined(text: String, joined: &[String]) -> String {
    joined.iter().fold(text, |out, j| out.replace(j.as_str(), REDACTED))
}

fn pr_waits(pr: &Value) -> bool {
    pr["state"] == "queued" || (pr["state"] == "open" && pr["readiness"]["checks"] == "pending")
}

fn quiet_node(view: &Value) -> bool {
    view["status"] == "idle"
        && view["statusAt"].is_string()
        && view["statusStale"].is_null()
        && view["paused"] != true
        && view["isEpicWatcher"] != true
        && view["readyWait"].is_null()
        && !pr_waits(&view["pr"])
        && !view["otherPrs"].as_array().is_some_and(|prs| prs.iter().any(pr_waits))
        && !view["gate"].as_str().is_some_and(is_protocol_gate)
}

impl Wf {
    pub fn wait_metrics(&self) -> WaitMetrics {
        self.waits.state().metrics.clone()
    }

    pub async fn wait_labels_idle(&self) {
        loop {
            let notified = self.waits.idle.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.waits.state().idle() {
                return;
            }
            notified.await;
        }
    }

    /// Every open free-text gate on an open board ticket or its open workers, each marked eligible while Glance
    /// could show its reason: the ticket and its workers are idle, with no card, pause, protocol wait or pull request
    /// whose checks already explain the wait.
    fn wait_sources(&self) -> anyhow::Result<Vec<(Source, bool)>> {
        let carded = crate::board::carded_tickets(&self.cards()?);
        let watch = self.run_watch()?;
        let redact = self.gate_redactor();
        let mut out = Vec::new();
        for t in self.store.children(BOARD, true)? {
            if t.settled_at.is_some() {
                continue;
            }
            let workers = self.store.children(&t.child, true)?;
            let nodes: Vec<(&Link, Value)> =
                std::iter::once(&t).chain(&workers).map(|n| (n, self.node_view_in(n, &watch))).collect();
            let eligible = !carded.contains(&t.child) && nodes.iter().all(|(_, view)| quiet_node(view));
            out.extend(nodes.iter().filter_map(|(n, _)| {
                let gate = n.gate.as_deref().filter(|g| gate_excerpt(g, &redact).is_some())?;
                let source = Source { thread: n.child.clone(), gate: gate.to_string() };
                Some((source, eligible))
            }));
        }
        Ok(out)
    }

    fn wait_source_eligible(&self, source: &Source) -> bool {
        self.wait_sources().is_ok_and(|sources| sources.iter().any(|(s, eligible)| *eligible && s == source))
    }

    /// The board's redactor, plus each configured secret with its whitespace joined by underscores the way a stored
    /// gate joins its words, so `gate_excerpt` sees a secret either form would hide.
    fn gate_redactor(&self) -> impl Fn(String) -> String + '_ {
        let base = self.redactor();
        let mut secrets = self.t3.secret_values();
        secrets.extend(self.upstreams.redactor().secret_values());
        let joined = joined_secrets(&secrets);
        move |text| redact_joined(base(text), &joined)
    }

    /// Asks the decision provider once for each eligible gate revision it has no answer for under the current
    /// provider, model and rubric. Board reads never call this; the board server's follower does, and a gate's new
    /// text or a new opening is a new revision. Off, or the activity opt-in off, reads and sends nothing.
    pub fn scan_waits(&self) {
        let cfg = self.config();
        let Some(spec) = wait_spec(&cfg) else { return };
        let active = self.resolved_key(&spec).map(|k| k.cache_key());
        if spec.provider == DecisionProvider::Unridden && active.is_none() {
            return;
        }
        let generation = self.activity.current_gen();
        let sources = match self.wait_sources() {
            Ok(sources) => sources,
            Err(e) => {
                tracing::warn!("could not list open gates to explain: {e:#}");
                return self.wait_note(|m| m.errors += 1);
            }
        };
        let present: HashSet<&Source> = sources.iter().map(|(s, _)| s).collect();
        let mut guard = self.waits.state();
        let state = &mut *guard;
        state.cache.retain(|s, _| present.contains(s));
        state.tried.retain(|(s, g, _), _| *g == generation && (present.contains(s) || state.busy.contains(s)));
        for (source, _) in sources.iter().filter(|(_, eligible)| *eligible) {
            if answer_for(state.cache.get(source), generation, active.as_deref()).is_some() {
                continue;
            }
            let attempt = (source.clone(), generation, active.clone());
            if state.tried.contains_key(&attempt) || state.busy.contains(source) {
                state.metrics.dedup_hits += 1;
                continue;
            }
            state.busy.insert(source.clone());
            state.next_job += 1;
            let id = state.next_job;
            state.tried.insert(attempt, id);
            let job = WaitJob { id, source: source.clone(), generation, active: active.clone(), spec: spec.clone() };
            state.queue.push_back(job);
        }
        drop(guard);
        if let Some(wf) = self.me.upgrade() {
            wf.start_wait_jobs();
        }
    }

    pub(crate) async fn follow_waits(self: Arc<Self>) {
        loop {
            self.scan_waits();
            let every = *self.waits.scan_every.lock().unwrap_or_else(|e| e.into_inner());
            tokio::time::sleep(every.unwrap_or(SCAN_EVERY)).await;
        }
    }

    #[cfg(any(test, feature = "test-faults"))]
    pub fn set_wait_scan_every(&self, every: Option<Duration>) {
        *self.waits.scan_every.lock().unwrap_or_else(|e| e.into_inner()) = every;
    }

    /// Stamps each open gate on the board tree that has a sure answer for its current revision. It only reads the
    /// cache, so a refresh never sends anything.
    pub(crate) fn decorate_waits(&self, tree: &mut [Value]) {
        if self.waits.state().cache.is_empty() {
            return;
        }
        let cfg = self.config();
        let Some(spec) = wait_spec(&cfg) else { return };
        let active = self.resolved_key(&spec).map(|k| k.cache_key());
        if spec.provider == DecisionProvider::Unridden && active.is_none() {
            return;
        }
        let generation = self.activity.current_gen();
        let state = self.waits.state();
        let stamp = |node: &mut Value| {
            let (Some(thread), Some(gate)) = (node["thread"].as_str(), node["gate"].as_str()) else { return };
            let source = Source { thread: thread.to_string(), gate: gate.to_string() };
            if let Some(Cached { label: Some(label), provider, .. }) =
                answer_for(state.cache.get(&source), generation, active.as_deref())
            {
                node["inferredWait"] = json!({ "reason": label.as_str(), "provider": provider.as_str() });
            }
        };
        for t in tree.iter_mut().filter(|t| t["done"] == false) {
            stamp(t);
            for w in t["workers"].as_array_mut().into_iter().flatten().filter(|w| w["done"] != true) {
                stamp(w);
            }
        }
    }

    fn start_wait_jobs(self: &Arc<Self>) {
        let limit = match self.config().decision_provider() {
            DecisionProvider::Unridden => 1,
            _ => MAX_CONCURRENT,
        };
        let mut state = self.waits.state();
        while state.in_flight < limit
            && let Some(job) = state.queue.pop_front()
        {
            state.in_flight += 1;
            let wf = self.clone();
            let source = job.source.clone();
            tokio::spawn(async move {
                wf.process_wait_job(job).await;
                {
                    let mut state = wf.waits.state();
                    state.in_flight -= 1;
                    state.busy.remove(&source);
                }
                wf.start_wait_jobs();
            });
        }
        if state.idle() {
            self.waits.idle.notify_waiters();
        }
    }

    fn wait_note(&self, f: impl FnOnce(&mut WaitMetrics)) {
        f(&mut self.waits.state().metrics);
    }

    /// Drops a job that never got a usable answer and frees its attempt, so the wait is asked about once it is
    /// eligible again.
    fn wait_discard(&self, job: &WaitJob) {
        let mut state = self.waits.state();
        state.metrics.stale_discarded += 1;
        state.release(job);
    }

    async fn process_wait_job(&self, job: WaitJob) {
        let mut gen_rx = self.activity.subscribe_gen();
        let cfg = self.config();
        if self.activity.current_gen() != job.generation || wait_spec(&cfg).as_ref() != Some(&job.spec) {
            return self.wait_discard(&job);
        }
        let Some(excerpt) = gate_excerpt(&job.source.gate, &self.gate_redactor()) else {
            return self.wait_note(|m| m.skipped += 1);
        };
        if job.spec.provider == DecisionProvider::Unridden {
            let Some(manager) = self.unridden() else { return self.wait_note(|m| m.skipped += 1) };
            tokio::select! {
                biased;
                _ = wait_for_gen_change(&mut gen_rx, job.generation) => return self.wait_discard(&job),
                ready = manager.prepare_activity(&cfg.decisions.unridden) => {
                    if !ready {
                        return self.wait_note(|m| m.skipped += 1);
                    }
                }
            }
        }
        let resolved = self.resolved_key(&job.spec);
        if resolved.as_ref().map(|k| k.cache_key()) != job.active || !self.wait_source_eligible(&job.source) {
            return self.wait_discard(&job);
        }
        let pin = resolved.filter(|_| job.spec.provider == DecisionProvider::Typesafe).map(|k| k.model);
        let still_eligible = || self.wait_source_eligible(&job.source);
        self.wait_note(|m| m.calls += 1);
        let result = tokio::select! {
            biased;
            _ = wait_for_gen_change(&mut gen_rx, job.generation) => return self.wait_discard(&job),
            res = self.decide_wait(&cfg, excerpt, self.activity.deadline(), pin, Some(&still_eligible)) => res,
        };
        match result {
            Ok(decision) => {
                let label = decide_wait(&decision);
                let stored = {
                    let _commit = self.activity.commit_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let current = self.activity.current_gen() == job.generation
                        && wait_spec(&self.config()).as_ref() == Some(&job.spec)
                        && self.wait_source_eligible(&job.source);
                    let mut state = self.waits.state();
                    if current {
                        let answer = Cached { generation: job.generation, provider: job.spec.provider, label };
                        state.cache.entry(job.source.clone()).or_default().insert(decision.key.cache_key(), answer);
                        if label.is_some() {
                            state.metrics.labeled += 1;
                        } else {
                            state.metrics.abstained += 1;
                        }
                    }
                    current
                };
                if !stored {
                    self.wait_discard(&job);
                } else if label.is_some() {
                    self.changed();
                }
            }
            Err(DecideError::Typesafe(TypesafeError::Disabled) | DecideError::Stale) => self.wait_discard(&job),
            Err(DecideError::Typesafe(TypesafeError::Timeout) | DecideError::Timeout) => {
                self.wait_note(|m| m.timeouts += 1)
            }
            Err(DecideError::Off) => self.wait_note(|m| m.skipped += 1),
            Err(e) => {
                tracing::debug!(outcome = e.code(), "wait classification failed");
                self.wait_note(|m| m.errors += 1)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::DecisionKey;

    fn decision(choice: &str, confidence: f64, probs: &[(&str, f64)]) -> Decision {
        let probabilities = probs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
        Decision {
            key: DecisionKey {
                provider: "typesafe".into(),
                model: "jev-1.16.0".into(),
                weights: None,
                rubric: RUBRIC.into(),
            },
            answers: BTreeMap::from([(
                QUESTION_NAME.to_string(),
                crate::decide::Verdict::Choice { choice: choice.into(), confidence, probabilities },
            )]),
            attempt_seq: 0,
        }
    }

    fn clear(choice: &str) -> Decision {
        let all = ["external approval", "missing input", "CI", "review", "unclear"];
        let probs: Vec<(&str, f64)> = all.iter().map(|&k| (k, if k == choice { 0.9 } else { 0.025 })).collect();
        decision(choice, 0.9, &probs)
    }

    #[test]
    fn protocol_gates_are_never_classified() {
        let noop = |s: String| s;
        for gate in ["merge", "review", "user", "epic_run", "delivery:deploy", "relay:blocker"] {
            assert!(is_protocol_gate(gate), "{gate}");
            assert_eq!(gate_excerpt(gate, &noop), None, "{gate}");
        }
        assert_eq!(
            gate_excerpt("waiting_for_the_AWS_quota_approval", &noop).as_deref(),
            Some("waiting for the AWS quota approval")
        );
    }

    #[test]
    fn a_gate_excerpt_is_minimized_and_bounded() {
        let keep = |s: String| s;
        let excerpt = gate_excerpt("waiting_on_widgets#81_at_deadbeefcafe0123456789_for_legal", &keep).unwrap();
        assert_eq!(excerpt, format!("waiting on widgets#81 at {REDACTED} for legal"));
        let long = format!("waiting_for_{}", "approval_".repeat(60));
        assert!(gate_excerpt(&long, &keep).unwrap().chars().count() <= MAX_GATE_CHARS);
        assert_eq!(gate_excerpt("_waiting__for_legal_", &keep).as_deref(), Some("waiting for legal"));
        for empty in ["___", "1234567890abcdef1234"] {
            assert_eq!(gate_excerpt(empty, &keep), None, "{empty}");
        }
    }

    #[test]
    fn a_gate_that_redaction_would_change_is_never_sent() {
        let custom = |s: String| s.replace("SUPER_SECRET_T3", REDACTED);
        for gate in [
            "waiting_on_SUPER_SECRET_T3_rotation",
            "waiting_for_password:_hunter_2",
            "retry_with_api_key=SYNTH_KEY_42",
            "blocked_on_token_=_abc_SYNTHdef",
            "see_https://alice:pw@ci.example.com/run",
            "Authorization:_Bearer_SYNTHabc_def",
        ] {
            assert_eq!(gate_excerpt(gate, &custom), None, "{gate}");
        }
    }

    #[test]
    fn a_credential_field_spaced_from_its_separator_is_never_sent() {
        let keep = |s: String| s;
        for gate in [
            "deploy_blocked_api_key_=_abc123",
            "api_key_=_short1",
            "waiting_on_private_key_:_short1",
            "retry_with_x-api-key_:_short1",
            "blocked_until_token_=_abc123",
            "rotate_\"client_secret\"_:_\"short1\"",
        ] {
            assert_eq!(gate_excerpt(gate, &keep), None, "{gate}");
        }
        assert!(gate_excerpt("waiting_for_ratio_=_2:1_approval", &keep).is_some());
    }

    #[test]
    fn a_configured_secret_with_spaces_is_caught_in_its_stored_form() {
        let joined = joined_secrets(&["SYNTH key_part 42".into(), "nospaces".into(), "a b".into()]);
        assert_eq!(joined, ["SYNTH_key_part_42"]);
        let redact = |t: String| redact_joined(t, &joined);
        assert_eq!(gate_excerpt("waiting_on_SYNTH_key_part_42_rotation", &redact), None);
        assert!(gate_excerpt("waiting_on_key_rotation", &redact).is_some());
    }

    #[test]
    fn only_idle_work_with_nothing_structured_to_explain_it_is_quiet() {
        let read = |mut view: Value| {
            view["statusAt"] = json!("2026-11-17T12:00:00Z");
            view
        };
        assert!(quiet_node(&read(json!({ "status": "idle", "gate": "waiting_for_legal", "pr": null }))));
        let open = json!({ "state": "open", "readiness": { "checks": "passing" } });
        assert!(quiet_node(&read(json!({ "status": "idle", "pr": open, "otherPrs": [open] }))));
        assert!(!quiet_node(&json!({ "status": "idle", "statusAt": null })), "a launch never read yet");
        let loud = [
            json!({ "status": "unknown" }),
            json!({ "status": "idle", "statusStale": { "since": "2026-11-17T12:00:00Z", "error": "timeout" } }),
            json!({ "status": "running" }),
            json!({ "status": "waiting" }),
            json!({ "status": "failed" }),
            json!({ "status": "gone" }),
            json!({ "status": "paused", "paused": true }),
            json!({ "status": "idle", "isEpicWatcher": true }),
            json!({ "status": "idle", "readyWait": { "pr": "acme/widgets#81" } }),
            json!({ "status": "idle", "pr": { "state": "queued" } }),
            json!({ "status": "idle", "pr": { "state": "open", "readiness": { "checks": "pending" } } }),
            json!({ "status": "idle", "otherPrs": [{ "state": "queued" }] }),
            json!({ "status": "idle", "gate": "merge" }),
            json!({ "status": "idle", "gate": "delivery:deploy" }),
        ];
        for view in loud.map(read) {
            assert!(!quiet_node(&view), "{view}");
        }
    }

    #[test]
    fn a_stale_job_never_frees_the_attempt_a_newer_job_holds() {
        let source = Source { thread: "t1".into(), gate: "waiting_for_legal".into() };
        let spec = ActivitySpec::hosted(&crate::typesafe::TypesafeConfig::default(), RUBRIC);
        let job = |id| WaitJob { id, source: source.clone(), generation: 1, active: None, spec: spec.clone() };
        let mut state = WaitState::default();
        state.tried.insert(job(2).attempt(), 2);
        state.release(&job(1));
        assert!(state.tried.contains_key(&job(2).attempt()), "the old job leaves the new reservation alone");
        state.release(&job(2));
        assert!(state.tried.is_empty());
    }

    #[test]
    fn an_answer_is_picked_only_from_the_current_settings() {
        let old = Cached { generation: 1, provider: DecisionProvider::Typesafe, label: Some(WaitLabel::Review) };
        let new = Cached { generation: 2, provider: DecisionProvider::Typesafe, label: Some(WaitLabel::Ci) };
        let answers: HashMap<String, Cached> = [("a".to_string(), old), ("b".to_string(), new)].into();
        for _ in 0..8 {
            assert_eq!(answer_for(Some(&answers), 2, None).and_then(|c| c.label), Some(WaitLabel::Ci));
        }
        assert!(answer_for(Some(&answers), 2, Some("a")).is_none());
        assert_eq!(answer_for(Some(&answers), 1, Some("a")).and_then(|c| c.label), Some(WaitLabel::Review));
    }

    #[test]
    fn a_gate_with_a_credential_prefix_after_its_words_is_never_sent() {
        let keep = |s: String| s;
        for gate in [
            "waiting_for_token_ghp_SYNTHab12_cd34",
            "use_github_pat_SYNTH_ab_cd_to_retry",
            "blocked:sk-SYNTH1_on_deploy",
            "waiting_for_xoxb-1-2-SYNTH_reply",
            "AKIASYNTH_key_rotation",
        ] {
            assert_eq!(gate_excerpt(gate, &keep), None, "{gate}");
        }
        assert_eq!(
            gate_excerpt("risk-free_rollout_needs_approval", &keep).as_deref(),
            Some("risk-free rollout needs approval")
        );
    }

    #[test]
    fn a_wait_never_takes_the_prepared_activity_route() {
        let mut plain = crate::config::Config::default();
        plain.decisions.activity = true;
        plain.decisions.provider = Some(DecisionProvider::Unridden);
        let mut prepared = plain.clone();
        prepared.decisions.unridden.prepared_activity = true;
        let differs = configured_spec(&prepared, RUBRIC) != configured_spec(&plain, RUBRIC);
        assert_eq!(differs, crate::unridden_run::UnriddenServer::linked_available());
        assert_eq!(wait_spec(&prepared), configured_spec(&plain, RUBRIC));
    }

    #[test]
    fn the_query_offers_the_four_waits_and_unclear() {
        let asked = questions();
        assert_eq!(asked.len(), 1);
        let Query::Choice { criteria, .. } = &asked[QUESTION_NAME] else { panic!("a choice question") };
        let keys: Vec<&str> = criteria.keys().map(String::as_str).collect();
        assert_eq!(keys, ["external approval", "missing input", "CI", "review", "unclear"]);
    }

    #[test]
    fn only_a_sure_answer_names_a_wait() {
        assert_eq!(decide_wait(&clear("CI")), Some(WaitLabel::Ci));
        assert_eq!(decide_wait(&clear("external approval")), Some(WaitLabel::ExternalApproval));
        assert_eq!(decide_wait(&clear("missing input")), Some(WaitLabel::MissingInput));
        assert_eq!(decide_wait(&clear("review")), Some(WaitLabel::Review));
        assert_eq!(decide_wait(&clear("unclear")), None);
        let unsure = decision("CI", 0.4, &[("CI", 0.6), ("review", 0.2), ("unclear", 0.2)]);
        assert_eq!(decide_wait(&unsure), None, "low confidence");
        let split = decision("CI", 0.7, &[("CI", 0.5), ("external approval", 0.45), ("unclear", 0.05)]);
        assert_eq!(decide_wait(&split), None, "two answers that disagree");
        let foreign = decision("testing", 0.9, &[("testing", 0.9), ("unclear", 0.1)]);
        assert_eq!(decide_wait(&foreign), None, "a choice outside the rubric");
    }

    #[test]
    fn a_gate_excerpt_never_splits_markdown() {
        crate::markdown::check::every_cut(MAX_GATE_CHARS, 0, |s| {
            let stored = s.split_whitespace().collect::<Vec<_>>().join("_");
            gate_excerpt(&stored, &|t| t).unwrap_or_default()
        });
    }
}
