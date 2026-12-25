use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::activity::{
    ActivitySpec, MAX_CONCURRENT, UNCLEAR_CHOICE, confident_choice, prepare_excerpt, provider_spec,
    redact_inline_secrets, wait_for_gen_change,
};
use crate::board::{Card, free_text_ask};
use crate::config::Config;
use crate::decide::{Decide, DecideError, Decision, DecisionProvider, Query};
use crate::flow::FlowView;
use crate::issues::NewIssueView;
use crate::markdown;
use crate::reply_check::mentions_credential;
use crate::typesafe::TypesafeError;
use crate::upstream::REDACTED;
use crate::wait_label::{holds_secret_prefix, is_opaque};
use crate::wf::Wf;

pub const REPORT_RUBRIC: &str = "glance-report-v1";
pub const ASK_RUBRIC: &str = "glance-ask-v1";
pub const NAME_RUBRIC: &str = "glance-name-v1";
pub const MAX_TEXT_CHARS: usize = 300;
pub const SHORT_TITLE_CHARS: usize = 28;
pub const MAX_TITLES: usize = 200;
pub const MAX_PHRASES: usize = 8;
pub const MAX_PHRASE_WORDS: usize = 6;
pub const MAX_PHRASE_CHARS: usize = 32;

pub(crate) const FEATURE: &str = "glance";

const SCAN_EVERY: Duration = Duration::from_secs(5);
const YIELD_EVERY: Duration = Duration::from_millis(50);
const SHOW_EVERY: Duration = Duration::from_secs(1);

const COMMIT_TYPES: &[&str] =
    &["feat", "fix", "docs", "chore", "refactor", "perf", "test", "tests", "ci", "build", "style", "revert"];
const JOINING_WORDS: &[&str] =
    &["for", "from", "with", "in", "on", "and", "to", "so", "when", "while", "into", "after", "before"];
const WEAK_ENDS: &[&str] = &["a", "an", "the", "of", "or", "by", "at", "as", "is", "are", "be", "it", "its"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum SenseProvider {
    Typesafe,
    Unridden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ReportSense {
    Broken,
    Experience,
    Upkeep,
}

impl ReportSense {
    pub const ALL: [ReportSense; 3] = [ReportSense::Broken, ReportSense::Experience, ReportSense::Upkeep];

    pub const fn as_str(self) -> &'static str {
        match self {
            ReportSense::Broken => "broken",
            ReportSense::Experience => "experience",
            ReportSense::Upkeep => "upkeep",
        }
    }

    const fn criterion(self) -> &'static str {
        match self {
            ReportSense::Broken => {
                "Something that should work fails, gives a wrong result, or blocks work now, such as a bug, a crash, a \
                 regression, or a flaky or failing check."
            }
            ReportSense::Experience => "Changes what people see or can do, such as a feature, usability, or design.",
            ReportSense::Upkeep => {
                "Internal work that users don't see, such as a refactor, a migration, tests, CI, releases, or docs."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum AskSense {
    Approve,
    Choose,
    Provide,
    Unblock,
}

impl AskSense {
    pub const ALL: [AskSense; 4] = [AskSense::Approve, AskSense::Choose, AskSense::Provide, AskSense::Unblock];

    pub const fn as_str(self) -> &'static str {
        match self {
            AskSense::Approve => "approve",
            AskSense::Choose => "choose",
            AskSense::Provide => "provide",
            AskSense::Unblock => "unblock",
        }
    }

    const fn criterion(self) -> &'static str {
        match self {
            AskSense::Approve => "Wants a yes or no, such as a merge, a sign-off, or a go-ahead.",
            AskSense::Choose => "Wants the person to pick between two or more options.",
            AskSense::Provide => {
                "Wants the person to send something, such as an answer, a file, a screenshot, or a sign-in."
            }
            AskSense::Unblock => "Says something failed or is stuck, and wants the person to look into it.",
        }
    }
}

/// What the decision model made of the words on the board, for the page alone. Nothing else reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardSense {
    pub provider: SenseProvider,
    pub reports: BTreeMap<String, ReportSense>,
    pub asks: BTreeMap<String, AskSense>,
    pub names: BTreeMap<String, String>,
}

/// One thing to judge, by its exact words: new words are a new item, and the same words keep their answer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Item {
    Ask { id: String, ask: String },
    Report { id: String, title: String },
    Name { title: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    Report(ReportSense),
    Ask(AskSense),
    Name(String),
}

struct Question {
    excerpt: String,
    phrases: Vec<String>,
}

impl Item {
    fn text(&self) -> &str {
        match self {
            Item::Ask { ask, .. } => ask,
            Item::Report { title, .. } | Item::Name { title } => title,
        }
    }

    fn rubric(&self) -> &'static str {
        match self {
            Item::Ask { .. } => ASK_RUBRIC,
            Item::Report { .. } => REPORT_RUBRIC,
            Item::Name { .. } => NAME_RUBRIC,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Item::Ask { .. } => "ask",
            Item::Report { .. } => "report",
            Item::Name { .. } => "name",
        }
    }

    fn question(&self, redact: &dyn Fn(String) -> String) -> Option<Question> {
        let excerpt = whole_excerpt(self.text(), redact)?;
        let phrases = match self {
            Item::Name { title } => {
                let kept: Vec<String> = phrases(title).into_iter().filter(|p| excerpt.contains(&flat(p))).collect();
                (kept.len() >= 2).then_some(kept)?
            }
            _ => Vec::new(),
        };
        Some(Question { excerpt, phrases })
    }

    fn queries(&self, phrases: &[String]) -> BTreeMap<String, Query> {
        let query = match self {
            Item::Ask { .. } => choice(
                "An agent asked the person it works for to do something. Classify what the ask wants from them. \
                 Choose \"unclear\" if the words do not clearly fit one of the choices.",
                AskSense::ALL.map(|a| (a.as_str().to_string(), a.criterion().to_string())),
                "Too vague or ambiguous, more than one of the above, or asks for nothing.",
            ),
            Item::Report { .. } => choice(
                "This is the title of a newly filed issue. Classify what kind of work it reports. \
                 Choose \"unclear\" if the title does not clearly fit one of the choices.",
                ReportSense::ALL.map(|r| (r.as_str().to_string(), r.criterion().to_string())),
                "Too vague or ambiguous, or fits more than one of the above equally well.",
            ),
            Item::Name { .. } => choice(
                "This is the title of a piece of work. Every other choice is a phrase copied from it. Choose the \
                 phrase that best names the work for someone scanning a dashboard: the one that says what the work is \
                 about without the rest of the title. Choose \"unclear\" if none does.",
                phrases.iter().enumerate().map(|(i, p)| (phrase_key(i), p.clone())),
                "None of the phrases names the work on its own.",
            ),
        };
        BTreeMap::from([(self.name().to_string(), query)])
    }

    fn answer(&self, decision: &Decision, phrases: &[String]) -> Option<Answer> {
        let choice = confident_choice(decision, self.name())?;
        match self {
            Item::Ask { .. } => AskSense::ALL.into_iter().find(|a| a.as_str() == choice).map(Answer::Ask),
            Item::Report { .. } => ReportSense::ALL.into_iter().find(|r| r.as_str() == choice).map(Answer::Report),
            Item::Name { .. } => {
                phrases.iter().enumerate().find(|(i, _)| phrase_key(*i) == choice).map(|(_, p)| Answer::Name(p.clone()))
            }
        }
    }
}

fn phrase_key(at: usize) -> String {
    format!("c{}", at + 1)
}

fn choice(instructions: &str, choices: impl IntoIterator<Item = (String, String)>, unclear: &str) -> Query {
    let mut criteria: Map<String, Value> = choices.into_iter().map(|(k, v)| (k, json!(v))).collect();
    criteria.insert(UNCLEAR_CHOICE.into(), json!(unclear));
    Query::Choice { instructions: Some(json!(instructions)), criteria }
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words to send, whole or not at all: text that any redaction would change, or that looks like it holds a
/// credential, is never sent in part. Long opaque words are replaced whole.
fn whole_excerpt(text: &str, redact: &dyn Fn(String) -> String) -> Option<String> {
    let flat = flat(text);
    let clean = !text.contains(REDACTED)
        && !holds_secret_prefix(text)
        && !mentions_credential(text)
        && redact(text.to_string()) == text
        && redact_inline_secrets(&redact(flat.clone())) == flat;
    if !clean {
        return None;
    }
    let excerpt = prepare_excerpt(&flat, redact).filter(|e| !e.contains(REDACTED))?;
    let masked: Vec<&str> = excerpt.split(' ').map(|w| if is_opaque(w) { REDACTED } else { w }).collect();
    let joined = masked.join(" ");
    let bounded = markdown::fit(&joined, MAX_TEXT_CHARS);
    crate::activity::has_substantive_text(&bounded).then_some(bounded)
}

fn without_prefixes(title: &str) -> &str {
    let mut rest = title.trim();
    while let Some((head, tail)) = rest.split_once(':') {
        let head = head.trim_end_matches('!');
        let kind = head.strip_suffix(')').and_then(|h| h.split_once('(')).map_or(head, |(kind, _)| kind);
        let known = kind.eq_ignore_ascii_case("epic") || COMMIT_TYPES.iter().any(|t| kind.eq_ignore_ascii_case(t));
        if !known {
            break;
        }
        rest = tail.trim_start();
    }
    rest
}

fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                out.push((s, &text[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn balanced(word: &str) -> bool {
    [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')]
        .iter()
        .all(|(o, c)| word.matches(*o).count() == word.matches(*c).count())
}

fn closes(word: &str, quoted: bool) -> bool {
    match word.chars().next_back() {
        Some(
            '"' | '`' | '*' | ',' | ';' | '!' | '?' | '.' | '|' | '\u{2026}' | '\u{201d}' | '\u{2013}' | '\u{2014}',
        ) => true,
        Some(':') => !word.starts_with(':'),
        Some('\'' | '\u{2019}') => quoted,
        Some(')' | ']' | '}' | '>') => !balanced(word),
        _ => false,
    }
}

/// The spans of the words between two pieces of punctuation or joining words, each a run copied from `text`.
fn segments(text: &str) -> Vec<Vec<(usize, usize)>> {
    let opens = |c: char| {
        matches!(
            c,
            '(' | '[' | '{' | '<' | '"' | '\'' | '`' | '*' | ',' | ';' | '!' | '?' | '|' | '\u{201c}' | '\u{2018}'
        )
    };
    let mut out = vec![Vec::new()];
    let mut quoted = false;
    for (at, word) in words(text) {
        let mut core = word.trim_start_matches(opens);
        let start = at + word.len() - core.len();
        quoted |= word[..word.len() - core.len()].contains(['\'', '\u{2018}']);
        let whole = core.len();
        while closes(core, quoted) {
            let last = core.chars().next_back().map_or(0, char::len_utf8);
            quoted &= !core.ends_with(['\'', '\u{2019}']);
            core = &core[..core.len() - last];
        }
        let joins = JOINING_WORDS.iter().any(|j| core.eq_ignore_ascii_case(j));
        let kept = core.contains(char::is_alphanumeric) && balanced(core) && !joins;
        if !kept || start > at {
            out.push(Vec::new());
        }
        if kept {
            out.last_mut().expect("a segment").push((start, start + core.len()));
        }
        if core.len() < whole {
            out.push(Vec::new());
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

/// Up to [`MAX_PHRASES`] runs of words copied from `title` that could name the work, in the order they appear.
pub fn phrases(title: &str) -> Vec<String> {
    let text = without_prefixes(title);
    let mut out: Vec<String> = Vec::new();
    for segment in segments(text) {
        let weak = |&(s, e): &(usize, usize)| WEAK_ENDS.iter().any(|w| text[s..e].eq_ignore_ascii_case(w));
        let trimmed = |mut run: &[(usize, usize)]| -> Option<String> {
            while run.first().is_some_and(weak) {
                run = &run[1..];
            }
            while run.last().is_some_and(weak) {
                run = &run[..run.len() - 1];
            }
            let phrase = &text[run.first()?.0..run.last()?.1];
            let fits = run.len() <= MAX_PHRASE_WORDS && phrase.chars().count() <= MAX_PHRASE_CHARS;
            (fits && phrase.chars().count() > 1 && phrase.contains(char::is_alphabetic)).then(|| phrase.to_string())
        };
        let n = segment.len();
        let found = match trimmed(&segment) {
            Some(whole) => vec![whole],
            None => {
                let head = (1..n).rev().find_map(|end| trimmed(&segment[..end]));
                let tail = (1..n).find_map(|start| trimmed(&segment[start..]));
                head.into_iter().chain(tail).collect()
            }
        };
        for phrase in found {
            if out.len() < MAX_PHRASES && !out.iter().any(|p| p.eq_ignore_ascii_case(&phrase)) {
                out.push(phrase);
            }
        }
    }
    out
}

pub(crate) fn glance_spec(config: &Config) -> Option<ActivitySpec> {
    config.decisions.glance.then(|| provider_spec(config, FEATURE)).flatten().map(ActivitySpec::unprepared)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SenseMetrics {
    pub calls: u64,
    pub answered: u64,
    pub unsure: u64,
    pub dropped: u64,
    pub timeouts: u64,
    pub errors: u64,
    pub skipped: u64,
}

/// The settings generation and model an answer belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    generation: u64,
    model: String,
}

/// `Failed` outlives its words leaving the board, so a timeout or an error is not asked again when they come back.
#[derive(Clone, Debug)]
enum Slot {
    Asking,
    Settled(Option<Answer>),
    Failed,
}

#[derive(Clone, Debug)]
struct Entry {
    stamp: Stamp,
    slot: Slot,
}

#[derive(Clone, Debug)]
struct Job {
    item: Item,
    stamp: Stamp,
    spec: ActivitySpec,
}

enum Outcome {
    Answered(Option<Answer>),
    TimedOut,
    Failed,
    Skipped,
    Dropped,
}

/// Every queued or running job holds its item's `Asking` entry, so an item has at most one request at a time.
#[derive(Default)]
struct SenseState {
    items: HashMap<Item, Entry>,
    queue: VecDeque<Job>,
    running: usize,
    initiatives: Vec<String>,
    blockers: Vec<String>,
    unshown: bool,
    shown_at: Option<Instant>,
    metrics: SenseMetrics,
}

impl SenseState {
    fn idle(&self) -> bool {
        self.running == 0 && self.queue.is_empty()
    }

    fn drop_queued(&mut self, gone: impl Fn(&Job) -> bool) {
        let (dropped, kept): (VecDeque<Job>, VecDeque<Job>) =
            std::mem::take(&mut self.queue).into_iter().partition(|job| gone(job));
        self.queue = kept;
        self.metrics.dropped += dropped.len() as u64;
        for job in dropped {
            self.items.remove(&job.item);
        }
    }
}

pub(crate) struct SenseRunner {
    inner: Mutex<SenseState>,
    generation: tokio::sync::watch::Sender<u64>,
    idle: tokio::sync::Notify,
    scan_every: Mutex<Option<Duration>>,
}

impl Default for SenseRunner {
    fn default() -> Self {
        SenseRunner {
            inner: Mutex::default(),
            generation: tokio::sync::watch::channel(0).0,
            idle: tokio::sync::Notify::new(),
            scan_every: Mutex::default(),
        }
    }
}

impl SenseRunner {
    fn state(&self) -> std::sync::MutexGuard<'_, SenseState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a new settings generation: running jobs stop, and every kept answer goes. The caller holds the activity
    /// commit lock.
    pub(crate) fn renew(&self) {
        let mut state = self.state();
        self.generation.send_modify(|g| *g += 1);
        state.drop_queued(|_| true);
        state.items.retain(|_, e| matches!(e.slot, Slot::Asking));
        if state.idle() {
            self.idle.notify_waiters();
        }
    }

    pub(crate) fn apply_config_change(&self, prev: &Config, next: &Config) {
        let spec = glance_spec(next);
        if glance_spec(prev) == spec {
            return;
        }
        self.renew();
        if spec.is_none() {
            let mut state = self.state();
            state.initiatives.clear();
            state.blockers.clear();
        }
    }
}

impl Wf {
    pub fn sense_metrics(&self) -> SenseMetrics {
        self.sense.state().metrics.clone()
    }

    pub async fn sense_idle(&self) {
        loop {
            let notified = self.sense.idle.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.sense.state().idle() {
                return;
            }
            notified.await;
        }
    }

    #[cfg(any(test, feature = "test-faults"))]
    pub fn set_sense_scan_every(&self, every: Option<Duration>) {
        *self.sense.scan_every.lock().unwrap_or_else(|e| e.into_inner()) = every;
    }

    /// The hosted model is the one the settings name, so an alias that moves asks nothing again. The local one is the
    /// installed model and its weights, or `None` when nothing is installed.
    fn sense_stamp(&self, spec: &ActivitySpec) -> Option<Stamp> {
        let generation = *self.sense.generation.borrow();
        let model = match spec.provider {
            DecisionProvider::Off => return None,
            DecisionProvider::Typesafe => spec.configured_model.clone(),
            DecisionProvider::Unridden => self.resolved_key(spec)?.cache_key(),
        };
        Some(Stamp { generation, model })
    }

    /// Keeps the initiative names and the titles of open issues that block another open issue from the flow view the
    /// page was just given, for the next scan.
    pub(crate) fn note_flow_titles(&self, view: &FlowView) {
        if glance_spec(&self.config()).is_none() {
            return;
        }
        let initiatives = view.rollups.initiatives.iter().flatten().map(|i| i.name.clone()).collect();
        let nodes = view.graph.as_ref().map_or(&[][..], |g| &g.nodes);
        let open: HashSet<&str> = nodes.iter().filter(|n| n.state == Some("open")).map(|n| n.id.as_str()).collect();
        let blockers = nodes
            .iter()
            .filter(|n| open.contains(n.id.as_str()) && n.unlocks.iter().any(|u| open.contains(u.as_str())))
            .filter_map(|n| n.title.clone())
            .collect();
        let mut state = self.sense.state();
        state.initiatives = initiatives;
        state.blockers = blockers;
    }

    fn sense_titles(&self) -> anyhow::Result<Vec<String>> {
        let (mut titles, blockers) = {
            let state = self.sense.state();
            (state.initiatives.clone(), state.blockers.clone())
        };
        titles.extend(self.open_ticket_titles()?);
        titles.extend(blockers);
        titles.extend(self.open_report_titles()?.into_iter().map(|(_, title)| title));
        Ok(titles)
    }

    fn sense_items(&self) -> anyhow::Result<Vec<Item>> {
        let asks = self.cards()?.into_iter().filter_map(|c| Some(Item::Ask { ask: free_text_ask(&c)?, id: c.id }));
        let reports = self.open_report_titles()?.into_iter().map(|(id, title)| Item::Report { id, title });
        let mut seen = HashSet::new();
        let names = self
            .sense_titles()?
            .into_iter()
            .filter(|t| t.chars().count() > SHORT_TITLE_CHARS && seen.insert(t.clone()))
            .map(|title| Item::Name { title });
        Ok(asks.chain(reports).chain(names).collect())
    }

    fn sense_item_open(&self, item: &Item) -> bool {
        let open = || -> anyhow::Result<bool> {
            Ok(match item {
                Item::Ask { id, ask } => {
                    self.cards()?.iter().any(|c| c.id == *id && free_text_ask(c).as_ref() == Some(ask))
                }
                Item::Report { id, title } => self.open_report_titles()?.iter().any(|(i, t)| i == id && t == title),
                Item::Name { title } => self.sense_titles()?.contains(title),
            })
        };
        open().unwrap_or(false)
    }

    /// Asks the decision provider once about each new issue, free-text card ask and long title it has no answer for.
    /// Board reads never call this; the board server's follower does. Off, or the glance opt-in off, reads and sends
    /// nothing.
    pub fn scan_sense(&self) {
        let cfg = self.config();
        let Some(spec) = glance_spec(&cfg) else { return };
        let Some(stamp) = self.sense_stamp(&spec) else { return };
        let items = match self.sense_items() {
            Ok(items) => items,
            Err(e) => {
                tracing::warn!("could not list board text to judge: {e:#}");
                self.sense.state().metrics.errors += 1;
                return;
            }
        };
        let known: HashSet<Item> = self.sense.state().items.keys().cloned().collect();
        let redact = self.clipped_tail_redactor();
        let mut titles = 0;
        let mut present = Vec::new();
        for item in items {
            let named = matches!(item, Item::Name { .. });
            if named && titles == MAX_TITLES {
                break;
            }
            if known.contains(&item) || item.question(&redact).is_some() {
                titles += usize::from(named);
                present.push(item);
            }
        }
        {
            let mut state = self.sense.state();
            if *self.sense.generation.borrow() != stamp.generation {
                return;
            }
            let here: HashSet<&Item> = present.iter().collect();
            state.drop_queued(|job| job.stamp != stamp || !here.contains(&job.item));
            state.items.retain(|item, e| match e.slot {
                Slot::Asking => true,
                Slot::Failed => e.stamp == stamp,
                Slot::Settled(_) => e.stamp == stamp && here.contains(item),
            });
            for item in &present {
                if state.items.contains_key(item) {
                    continue;
                }
                state.items.insert(item.clone(), Entry { stamp: stamp.clone(), slot: Slot::Asking });
                state.queue.push_back(Job { item: item.clone(), stamp: stamp.clone(), spec: spec.clone() });
            }
        }
        self.show_sense();
        if let Some(wf) = self.me.upgrade() {
            wf.start_sense_jobs();
        }
    }

    pub(crate) async fn follow_sense(self: Arc<Self>) {
        loop {
            self.scan_sense();
            let every = *self.sense.scan_every.lock().unwrap_or_else(|e| e.into_inner());
            tokio::time::sleep(every.unwrap_or(SCAN_EVERY)).await;
        }
    }

    fn start_sense_jobs(self: &Arc<Self>) {
        let limit = match self.config().decision_provider() {
            DecisionProvider::Unridden => 1,
            _ => MAX_CONCURRENT,
        };
        let mut state = self.sense.state();
        while state.running < limit
            && let Some(job) = state.queue.pop_front()
        {
            state.running += 1;
            let wf = self.clone();
            tokio::spawn(async move {
                wf.run_sense_job(job).await;
                wf.sense.state().running -= 1;
                wf.show_sense();
                wf.start_sense_jobs();
            });
        }
        if state.idle() {
            self.sense.idle.notify_waiters();
        }
    }

    /// Pushes new answers to open pages, at most once a second while more are on their way.
    fn show_sense(&self) {
        let due = {
            let mut state = self.sense.state();
            let due =
                state.unshown && (state.idle() || state.shown_at.is_none_or(|shown| shown.elapsed() >= SHOW_EVERY));
            if due {
                state.unshown = false;
                state.shown_at = Some(Instant::now());
            }
            due
        };
        if due {
            self.changed();
        }
    }

    fn sense_job_current(&self, job: &Job) -> bool {
        glance_spec(&self.config()).as_ref() == Some(&job.spec)
            && self.sense_stamp(&job.spec).as_ref() == Some(&job.stamp)
    }

    async fn run_sense_job(&self, job: Job) {
        let mut generation = self.sense.generation.subscribe();
        let outcome = tokio::select! {
            biased;
            _ = wait_for_gen_change(&mut generation, job.stamp.generation) => Outcome::Dropped,
            outcome = self.ask_sense(&job) => outcome,
        };
        let _commit = self.activity.commit_lock.lock().unwrap_or_else(|e| e.into_inner());
        let current = self.sense_job_current(&job);
        let open = self.sense_item_open(&job.item);
        let mut state = self.sense.state();
        let slot = match outcome {
            Outcome::Answered(answer) if current && open => {
                match &answer {
                    Some(_) => state.metrics.answered += 1,
                    None => state.metrics.unsure += 1,
                }
                state.unshown |= answer.is_some();
                Slot::Settled(answer)
            }
            Outcome::Answered(_) | Outcome::Dropped => {
                state.metrics.dropped += 1;
                state.items.remove(&job.item);
                if open {
                    state.drop_queued(|queued| queued.stamp == job.stamp);
                }
                return;
            }
            Outcome::TimedOut => {
                state.metrics.timeouts += 1;
                Slot::Failed
            }
            Outcome::Failed => {
                state.metrics.errors += 1;
                Slot::Failed
            }
            Outcome::Skipped => {
                state.metrics.skipped += 1;
                Slot::Settled(None)
            }
        };
        state.items.insert(job.item, Entry { stamp: job.stamp, slot });
    }

    async fn ask_sense(&self, job: &Job) -> Outcome {
        let cfg = self.config();
        if !self.sense_job_current(job) {
            return Outcome::Dropped;
        }
        let Some(question) = job.item.question(&self.clipped_tail_redactor()) else { return Outcome::Skipped };
        if job.spec.provider == DecisionProvider::Unridden {
            let Some(manager) = self.unridden() else { return Outcome::Skipped };
            if !manager.prepare_activity(&cfg.decisions.unridden).await {
                return Outcome::Skipped;
            }
            while !self.activity.is_idle() || !self.waits.is_idle() {
                tokio::time::sleep(YIELD_EVERY).await;
            }
        }
        let sent = AtomicBool::new(false);
        let may_send = || {
            let first =
                self.sense_job_current(job) && self.sense_item_open(&job.item) && !sent.swap(true, Ordering::SeqCst);
            if first {
                self.sense.state().metrics.calls += 1;
            }
            first
        };
        let ask = Decide {
            state: Value::String(question.excerpt),
            questions: job.item.queries(&question.phrases),
            rubric: job.item.rubric().into(),
            deadline: Some(self.activity.deadline()),
        };
        match self.decide_glance(&cfg, ask, &may_send).await {
            Ok(decision) => Outcome::Answered(job.item.answer(&decision, &question.phrases)),
            Err(DecideError::Typesafe(TypesafeError::Timeout) | DecideError::Timeout) => Outcome::TimedOut,
            Err(DecideError::Off | DecideError::Stale | DecideError::Typesafe(TypesafeError::Disabled))
                if !sent.load(Ordering::SeqCst) =>
            {
                Outcome::Dropped
            }
            Err(e) => {
                tracing::debug!(rubric = job.item.rubric(), outcome = e.code(), "glance judgment failed");
                Outcome::Failed
            }
        }
    }

    /// The sure answers for the words on the board now. It only reads what is already known, so building the board
    /// state never sends anything.
    pub(crate) fn board_sense(
        &self,
        cards: &[Card],
        reports: &[NewIssueView],
        redact: &dyn Fn(String) -> String,
    ) -> Option<BoardSense> {
        if self.sense.state().items.is_empty() {
            return None;
        }
        let spec = glance_spec(&self.config())?;
        let provider = match spec.provider {
            DecisionProvider::Off => return None,
            DecisionProvider::Typesafe => SenseProvider::Typesafe,
            DecisionProvider::Unridden => SenseProvider::Unridden,
        };
        let stamp = self.sense_stamp(&spec)?;
        let state = self.sense.state();
        let answered = |e: &Entry| match &e.slot {
            Slot::Settled(answer) if e.stamp == stamp => answer.clone(),
            _ => None,
        };
        let answer = |item: Item| state.items.get(&item).and_then(answered);
        let shown = |text: &String| redact(text.clone()) == *text;
        let reports: BTreeMap<String, ReportSense> = reports
            .iter()
            .filter_map(|r| match answer(Item::Report { id: r.id.clone(), title: r.issue.title.clone()? })? {
                Answer::Report(sense) => Some((r.id.clone(), sense)),
                _ => None,
            })
            .collect();
        let asks: BTreeMap<String, AskSense> = cards
            .iter()
            .filter_map(|c| match answer(Item::Ask { id: c.id.clone(), ask: free_text_ask(c)? })? {
                Answer::Ask(sense) => Some((c.id.clone(), sense)),
                _ => None,
            })
            .collect();
        let names: BTreeMap<String, String> = state
            .items
            .iter()
            .filter_map(|(item, entry)| match (item, answered(entry)?) {
                (Item::Name { title }, Answer::Name(name)) if shown(title) && shown(&name) => {
                    Some((title.clone(), name))
                }
                _ => None,
            })
            .collect();
        let empty = reports.is_empty() && asks.is_empty() && names.is_empty();
        (!empty).then_some(BoardSense { provider, reports, asks, names })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: String) -> String {
        text
    }

    fn decided(question: &str, choice: &str, confidence: f64, probabilities: Value) -> Decision {
        let answers = json!({
            question: { "type": "choice", "choice": choice, "confidence": confidence, "probabilities": probabilities }
        });
        Decision {
            key: crate::usage::DecisionKey {
                provider: "typesafe".into(),
                model: "jev-1.16.0".into(),
                weights: None,
                rubric: REPORT_RUBRIC.into(),
            },
            answers: serde_json::from_value(answers).unwrap(),
            attempt_seq: 0,
        }
    }

    fn criteria(item: &Item, phrases: &[String]) -> Vec<String> {
        let queries = item.queries(phrases);
        let Query::Choice { criteria, .. } = &queries[item.name()] else { panic!("{queries:?}") };
        assert_eq!(queries.len(), 1);
        criteria.keys().cloned().collect()
    }

    #[test]
    fn a_title_splits_at_punctuation_and_joining_words() {
        for (title, want) in [
            (
                "Epic: Track carrier outages and reroute parcels before the holiday rush",
                &["Track carrier outages", "reroute parcels", "holiday rush"][..],
            ),
            ("feat(board)!: add a week view to the delivery calendar", &["add a week view", "delivery calendar"]),
            ("fix: feat(x): retry uploads (large files) when offline", &["retry uploads", "large files", "offline"]),
            ("Parcel map, live: show van positions", &["Parcel map", "live", "show van positions"]),
            ("Show the driver's route on the parcel map", &["Show the driver's route", "parcel map"]),
            ("Rename 'parcel hub' to depot", &["Rename", "parcel hub", "depot"]),
            ("Install :8080/:8084 server units on native Linux", &["Install :8080/:8084 server units", "native Linux"]),
            ("Parcel map : show van positions", &["Parcel map", "show van positions"]),
            ("Fix :truck: icons on the parcel map", &["Fix :truck: icons", "parcel map"]),
        ] {
            assert_eq!(phrases(title), want, "{title}");
        }
    }

    #[test]
    fn every_phrase_is_a_bounded_run_of_words_from_the_title() {
        let titles = [
            "Epic: Move the parcel tracking service to the new event store without losing any scans",
            "refactor(store): split the very long module that keeps every parcel, van, driver and depot in memory",
            "CI: the nightly end-to-end suite fails on every second run since the runner image changed",
            "Überweisungen für Händler prüfen, während der Import läuft \u{2013} täglich um sechs",
            "a b c d e f g h i j k l m n o p q r s t u v w x y z and one, two, three, four, five, six, seven, eight, nine",
            "Supercalifragilisticexpialidocious-parcel-rerouting, van list",
        ];
        for title in titles {
            let found = phrases(title);
            assert!(!found.is_empty() && found.len() <= MAX_PHRASES, "{title}: {found:?}");
            for phrase in &found {
                assert!(title.contains(phrase.as_str()), "{phrase:?} is copied from {title:?}");
                assert!((1..=MAX_PHRASE_WORDS).contains(&phrase.split_whitespace().count()), "{phrase:?}");
                assert!(phrase.chars().count() <= MAX_PHRASE_CHARS, "{phrase:?}");
            }
            let distinct: HashSet<String> = found.iter().map(|p| p.to_lowercase()).collect();
            assert_eq!(distinct.len(), found.len(), "{found:?}");
        }
    }

    #[test]
    fn a_title_with_fewer_than_two_phrases_is_not_asked_about() {
        for title in ["", "Epic:", "feat(board):", "Rework the parcel tracking board", "and to for with", "12, 34, 56"]
        {
            assert!(phrases(title).len() < 2, "{title:?}: {:?}", phrases(title));
            assert!(Item::Name { title: title.into() }.question(&plain).is_none(), "{title:?}");
        }
        let question = Item::Name { title: "Show van positions on the parcel map".into() }.question(&plain).unwrap();
        assert_eq!(question.phrases, ["Show van positions", "parcel map"]);
    }

    #[test]
    fn each_question_is_one_fixed_choice_with_an_unclear_way_out() {
        let ask = Item::Ask { id: "a1".into(), ask: "Send me the export".into() };
        let report = Item::Report { id: "n1".into(), title: "Import crashes".into() };
        let name = Item::Name { title: "Show van positions on the parcel map".into() };
        let sorted = |mut keys: Vec<String>| {
            keys.sort();
            keys
        };
        assert_eq!(sorted(criteria(&ask, &[])), ["approve", "choose", "provide", "unblock", "unclear"]);
        assert_eq!(sorted(criteria(&report, &[])), ["broken", "experience", "unclear", "upkeep"]);
        let found = ["Show van positions".to_string(), "parcel map".to_string()];
        assert_eq!(sorted(criteria(&name, &found)), ["c1", "c2", "unclear"]);
        let rubrics = [ask.rubric(), report.rubric(), name.rubric()];
        assert_eq!(rubrics, ["glance-ask-v1", "glance-report-v1", "glance-name-v1"]);
    }

    #[test]
    fn a_name_is_mapped_back_from_its_key_so_the_model_adds_no_words() {
        let name = Item::Name { title: "Show van positions on the parcel map".into() };
        let found = ["Show van positions".to_string(), "parcel map".to_string()];
        let picked = |choice: &str| name.answer(&decided("name", choice, 0.9, json!({ choice: 0.9 })), &found);
        assert_eq!(picked("c2"), Some(Answer::Name("parcel map".into())));
        for other in ["c3", "c0", "parcel map", "Van positions, live", "unclear"] {
            assert_eq!(picked(other), None, "{other}");
        }
    }

    #[test]
    fn an_answer_below_a_threshold_is_unsure() {
        let report = Item::Report { id: "n1".into(), title: "Import crashes".into() };
        let answer =
            |confidence, probabilities| report.answer(&decided("report", "broken", confidence, probabilities), &[]);
        assert_eq!(answer(0.9, json!({ "broken": 0.9, "upkeep": 0.1 })), Some(Answer::Report(ReportSense::Broken)));
        assert_eq!(answer(0.59, json!({ "broken": 0.9, "upkeep": 0.1 })), None, "confidence");
        assert_eq!(answer(0.9, json!({ "broken": 0.54, "upkeep": 0.2 })), None, "top probability");
        assert_eq!(answer(0.9, json!({ "broken": 0.56, "upkeep": 0.43 })), None, "margin");
    }

    #[test]
    fn words_a_redaction_would_change_are_never_sent() {
        let secret = |text: String| text.replace("hunter2", REDACTED);
        for text in [
            "Log in with hunter2 on the parcel board",
            "Rotate ghp_abcdefghijklmnopqrstuvwxyz0123456789 on the runner",
            "Import fails with [redacted] in the header",
            "Send me the API key: abc123",
            "Open https://parcels.example.com/reset?token=abc123 and confirm",
        ] {
            assert!(whole_excerpt(text, &secret).is_none(), "{text}");
        }
        assert_eq!(
            whole_excerpt("  Import\n crashes   on empty files ", &secret).unwrap(),
            "Import crashes on empty files"
        );
    }

    #[test]
    fn long_text_is_cut_before_it_is_sent() {
        let long = "parcel scan fails ".repeat(80);
        let sent = whole_excerpt(&long, &plain).unwrap();
        assert!(sent.chars().count() <= MAX_TEXT_CHARS, "{}", sent.chars().count());
        assert!(sent.starts_with("parcel scan fails"));
    }

    #[test]
    fn the_glance_switch_is_its_own_opt_in() {
        let on = |decisions: Value| {
            glance_spec(
                &Config::from_value(json!({ "typesafe": { "enabled": true }, "decisions": decisions })).unwrap(),
            )
        };
        assert!(on(json!({ "glance": true })).is_some());
        assert!(on(json!({ "activity": true })).is_none());
        assert!(on(json!({ "provider": "off", "glance": true })).is_none());
        assert_eq!(on(json!({ "provider": "unridden", "glance": true })).unwrap().provider, DecisionProvider::Unridden);
        let hosted_off = json!({ "decisions": { "provider": "typesafe", "glance": true } });
        assert!(glance_spec(&Config::from_value(hosted_off).unwrap()).is_none(), "TypeSafe itself is off");
    }

    #[test]
    fn an_excerpt_never_splits_markdown() {
        crate::markdown::check::every_cut(MAX_TEXT_CHARS, 0, |s| whole_excerpt(s, &plain).unwrap_or_default());
    }
}
