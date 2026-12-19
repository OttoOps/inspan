use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use anyhow::Result;
use serde_json::{Map, Value, json};

use crate::board::{BoardState, Capacity};
use crate::decide::{Decide, Decision, DecisionProvider, Query, Verdict};
use crate::wf::Wf;

pub const RUBRIC: &str = "ask-intent-1";
pub const INTENT: &str = "intent";
pub const SCOPE: &str = "scope";
pub const DEADLINE: Duration = Duration::from_secs(3);
const MIN_CONFIDENCE: f64 = 0.8;
const MIN_MARGIN: f64 = 0.5;
const LISTED: usize = 12;
const REASON_CHARS: usize = 100;
const STALE_FLOOR_MINS: f64 = 30.0;

const ACTION_WORDS: &[&str] = &[
    "abort",
    "add",
    "approve",
    "archive",
    "assign",
    "bump",
    "cancel",
    "change",
    "close",
    "comment",
    "create",
    "delete",
    "deploy",
    "disable",
    "dismiss",
    "dispatch",
    "edit",
    "enable",
    "file",
    "fix",
    "kick",
    "kill",
    "label",
    "launch",
    "merge",
    "move",
    "notify",
    "nudge",
    "pause",
    "ping",
    "post",
    "push",
    "rebase",
    "re-run",
    "re-trigger",
    "reject",
    "release",
    "remove",
    "rename",
    "reopen",
    "requeue",
    "rerun",
    "queue",
    "enqueue",
    "run",
    "again",
    "redo",
    "rebuild",
    "recheck",
    "re-check",
    "restart",
    "resume",
    "retrigger",
    "retries",
    "retry",
    "revert",
    "schedule",
    "send",
    "set",
    "settle",
    "spawn",
    "start",
    "stop",
    "tag",
    "trigger",
    "unassign",
    "unblock",
    "unpause",
    "update",
];

const READ_STARTS: &[&str] = &[
    "what",
    "which",
    "how",
    "who",
    "whose",
    "where",
    "when",
    "why",
    "is",
    "are",
    "was",
    "were",
    "do",
    "does",
    "did",
    "can",
    "could",
    "will",
    "would",
    "have",
    "has",
    "any",
    "anything",
    "show",
    "list",
    "tell",
    "give",
    "count",
    "summarize",
    "summarise",
];

const ASKS_TO: &[&str] = &["can", "could", "would", "will"];
const READ_VERBS: &[&str] = &["show", "list", "tell", "give", "count", "summarize", "summarise", "say"];

const FILLERS: &[&str] =
    &["please", "pls", "so", "ok", "okay", "hey", "hi", "oh", "and", "then", "also", "now", "just"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    NeedsMe,
    FailingChecks,
    Capacity,
}

impl Intent {
    pub fn as_str(self) -> &'static str {
        match self {
            Intent::NeedsMe => "needsMe",
            Intent::FailingChecks => "failingChecks",
            Intent::Capacity => "capacity",
        }
    }

    fn of_choice(choice: &str) -> Option<Intent> {
        match choice {
            "needs_me" => Some(Intent::NeedsMe),
            "failing_checks" => Some(Intent::FailingChecks),
            "capacity" => Some(Intent::Capacity),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Board,
    Named,
}

/// Why a question took the thread path. It names no question content, so it is safe to log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    Disabled,
    Action,
    Failed,
    Uncertain,
    Unsupported,
    Unscoped,
    Unresolved,
    Unavailable,
}

impl Fallback {
    pub fn as_str(self) -> &'static str {
        match self {
            Fallback::Disabled => "disabled",
            Fallback::Action => "action",
            Fallback::Failed => "failed",
            Fallback::Uncertain => "uncertain",
            Fallback::Unsupported => "unsupported",
            Fallback::Unscoped => "unscoped",
            Fallback::Unresolved => "unresolved",
            Fallback::Unavailable => "unavailable",
        }
    }
}

fn criteria(pairs: &[(&str, &str)]) -> Map<String, Value> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect()
}

/// The classification sent to the decision provider: the question as `state`, and fixed intent and scope
/// definitions. Nothing from the board goes with it.
pub(crate) fn questions() -> BTreeMap<String, Query> {
    let intent = Query::Choice {
        instructions: Some(json!(
            "Classify a user's request to their work board. Choose a listed question only when the whole request \
             is that one read-only question. Choose other for anything else."
        )),
        criteria: criteria(&[
            ("needs_me", "Asks what waits on the user: which decisions, cards, approvals or tickets need them now."),
            ("failing_checks", "Asks which pull requests have failing, red or broken CI checks."),
            (
                "capacity",
                "Asks how much room is left for work: free ticket slots, free active-work slots, or how many more \
                 tickets could start.",
            ),
            (
                "other",
                "Anything else: a request to do, change, retry, rerun, merge, launch, fix or answer something, even \
                 alongside a question; more than one question; or a question about something not listed.",
            ),
        ]),
    };
    let scope = Query::Choice {
        instructions: Some(json!("Say which part of the board the user's request covers.")),
        criteria: criteria(&[
            ("board", "The whole board, with no filter."),
            ("named", "One repository or project, named in the request."),
            (
                "other",
                "Narrowed by anything else, such as a ticket, issue, pull request, person, label, date, time or \
                 state, or by more than one repository or project.",
            ),
        ]),
    };
    BTreeMap::from([(INTENT.to_string(), intent), (SCOPE.to_string(), scope)])
}

pub fn build_query(question: &str, deadline: Duration) -> Decide {
    Decide { state: json!(question), questions: questions(), rubric: RUBRIC.into(), deadline: Some(deadline) }
}

fn confident(verdict: Option<&Verdict>) -> Result<&str, Fallback> {
    let Some(Verdict::Choice { choice, confidence, probabilities }) = verdict else { return Err(Fallback::Failed) };
    if !confidence.is_finite() || *confidence < MIN_CONFIDENCE {
        return Err(Fallback::Uncertain);
    }
    let top = probabilities.get(choice).copied().filter(|p| p.is_finite()).ok_or(Fallback::Uncertain)?;
    let runner_up = probabilities
        .iter()
        .filter(|(k, _)| k.as_str() != choice.as_str())
        .map(|(_, v)| if v.is_finite() { *v } else { 1.0 })
        .fold(0.0_f64, f64::max);
    if top < MIN_CONFIDENCE || top - runner_up < MIN_MARGIN {
        return Err(Fallback::Uncertain);
    }
    Ok(choice)
}

pub fn classify(decision: &Decision) -> Result<(Intent, Reach), Fallback> {
    let intent = confident(decision.answers.get(INTENT))?;
    let intent = match Intent::of_choice(intent) {
        Some(i) => i,
        None if intent == "other" => return Err(Fallback::Unsupported),
        None => return Err(Fallback::Failed),
    };
    let reach = match confident(decision.answers.get(SCOPE))? {
        "board" => Reach::Board,
        "named" => Reach::Named,
        "other" => return Err(Fallback::Unscoped),
        _ => return Err(Fallback::Failed),
    };
    Ok((intent, reach))
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '/' | '.' | '_')))
        .map(|w| w.trim_matches(|c: char| matches!(c, '-' | '/' | '.' | '_')).to_lowercase())
        .filter(|w| !w.is_empty())
}

fn sentences(text: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let next_blank = chars.get(i + 1).is_none_or(|n| n.is_whitespace());
        let ends = matches!(c, '?' | '!' | ';' | '\n') || (c == '.' && next_blank);
        if ends {
            out.push((std::mem::take(&mut cur), c == '?'));
        } else {
            cur.push(c);
        }
    }
    out.push((cur, false));
    out.retain(|(s, _)| words(s).next().is_some());
    out
}

fn starts_a_read(clause: &[String]) -> bool {
    let mut said = clause.iter().map(String::as_str).filter(|w| !FILLERS.contains(w));
    let Some(first) = said.next() else { return true };
    if ASKS_TO.contains(&first) && said.next() == Some("you") {
        return said.next().is_some_and(|verb| READ_VERBS.contains(&verb));
    }
    if first == "open" {
        return said.next().is_some_and(|noun| GENERIC.contains(&noun));
    }
    [READ_STARTS, GENERIC, DETERMINERS].iter().any(|list| list.contains(&first))
}

/// A request that names an action never counts as a read, whatever the classification says. That covers a known
/// action verb anywhere, and any sentence or "and"/"then" clause that doesn't open as a question, such as "please
/// start a fresh CI run". Only the request's first clause, when its sentence ends in a question mark, may open any
/// other way.
pub fn names_an_action(question: &str) -> bool {
    let verbs =
        question.split(|c: char| !(c.is_alphanumeric() || c == '-')).map(|w| w.trim_matches('-').to_lowercase());
    if verbs.chain(words(question)).any(|w| ACTION_WORDS.contains(&w.as_str())) {
        return true;
    }
    sentences(question).into_iter().enumerate().any(|(n, (sentence, asked))| {
        let words: Vec<String> = words(&sentence).collect();
        let clauses: Vec<&[String]> = words.split(|w| w == "and" || w == "then").filter(|c| !c.is_empty()).collect();
        clauses.iter().enumerate().any(|(i, clause)| !(n == 0 && i == 0 && asked) && !starts_a_read(clause))
    })
}

fn spaced(text: &str) -> String {
    let joined: Vec<String> = words(text).collect();
    format!(" {} ", joined.join(" "))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub repo: Option<String>,
    pub project: Option<String>,
    pub title: Option<String>,
}

impl Place {
    fn of(repo: &Value, project: &Value) -> Place {
        let s = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        Place { repo: s(repo).map(|r| r.to_ascii_lowercase()), project: s(&project["id"]), title: s(&project["title"]) }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub repo: Option<String>,
    pub project: Option<String>,
    pub name: Option<String>,
}

impl Scope {
    pub fn is_board(&self) -> bool {
        self.repo.is_none() && self.project.is_none()
    }

    fn holds(&self, p: &Place) -> bool {
        if self.is_board() {
            return true;
        }
        if self.project.is_some() {
            return self.project == p.project;
        }
        self.repo.as_deref().is_some_and(|r| p.repo.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(r)))
    }

    fn suffix(&self) -> String {
        self.name.as_deref().map(|n| format!(" in {n}")).unwrap_or_default()
    }
}

const NEGATIONS: &[&str] =
    &["outside", "except", "excluding", "besides", "without", "not", "other", "but", "beyond", "apart"];
const FILTERS: &[&str] =
    &["in", "for", "on", "from", "under", "within", "about", "by", "since", "of", "or", "nor", "and", "vs", "versus"];
const DETERMINERS: &[&str] = &[
    "the", "my", "our", "this", "these", "those", "a", "an", "all", "any", "every", "each", "whole", "entire", "more",
    "new", "open",
];
const GENERIC: &[&str] = &[
    "me",
    "us",
    "you",
    "it",
    "them",
    "board",
    "inspan",
    "tickets",
    "ticket",
    "work",
    "workers",
    "slots",
    "room",
    "prs",
    "pull",
    "requests",
    "checks",
    "ci",
    "decisions",
    "cards",
    "now",
    "everything",
];

fn names_another_filter(question: &str, known: &dyn Fn(&str) -> bool) -> bool {
    let words: Vec<String> = words(question).collect();
    let mut i = 0;
    while i < words.len() {
        if FILTERS.contains(&words[i].as_str()) {
            let mut j = i + 1;
            while j < words.len() && DETERMINERS.contains(&words[j].as_str()) {
                j += 1;
            }
            if let Some(w) = words.get(j)
                && !GENERIC.contains(&w.as_str())
                && !known(w)
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Repo(String),
    Project(String),
}

/// Resolves the request's scope from the names the board knows. A board-wide classification that names a known
/// repository or project, a named one that names none or several, or a filter phrase such as "in sprockets" whose
/// name the board doesn't know, cannot be resolved.
pub fn resolve_scope(question: &str, reach: Reach, places: &[Place]) -> Option<Scope> {
    let text = spaced(question);
    let said_in = |text: &str, name: &str| {
        let name = spaced(name);
        name.trim().len() > 1 && text.contains(&name)
    };
    let repo_names: BTreeSet<String> = places
        .iter()
        .filter_map(|p| p.repo.as_deref())
        .flat_map(|r| [spaced(r), spaced(r.rsplit('/').next().unwrap_or(r))])
        .collect();
    let mut targets = BTreeSet::new();
    let mut project_repo: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    let mut outside_titles = text.clone();
    for p in places {
        if let (Some(id), Some(title)) = (&p.project, &p.title) {
            let known = project_repo.entry(id.clone()).or_default();
            if known.is_none() {
                known.clone_from(&p.repo);
            }
            titles.entry(id.clone()).or_insert_with(|| title.clone());
            if said_in(&text, title) {
                targets.insert(Target::Project(id.clone()));
                if !repo_names.contains(&spaced(title)) {
                    outside_titles = outside_titles.replace(&spaced(title), " | ");
                }
            }
        }
    }
    for p in places {
        if let Some(repo) = &p.repo {
            let bare = repo.rsplit('/').next().unwrap_or(repo);
            if said_in(&outside_titles, repo) || said_in(&outside_titles, bare) {
                targets.insert(Target::Repo(repo.clone()));
            }
        }
    }
    let known = |w: &str| {
        places.iter().any(|p| {
            let names = [p.repo.as_deref(), p.repo.as_deref().and_then(|r| r.rsplit('/').next()), p.title.as_deref()];
            names.into_iter().flatten().any(|n| words(n).next().is_some_and(|x| x == w) || n.eq_ignore_ascii_case(w))
        })
    };
    if names_another_filter(question, &known) {
        return None;
    }
    if !targets.is_empty() && words(question).any(|w| NEGATIONS.contains(&w.as_str())) {
        return None;
    }
    match reach {
        Reach::Board => targets.is_empty().then(Scope::default),
        Reach::Named => {
            let repos: Vec<&String> =
                targets.iter().filter_map(|t| if let Target::Repo(r) = t { Some(r) } else { None }).collect();
            let projects: Vec<&String> =
                targets.iter().filter_map(|t| if let Target::Project(id) = t { Some(id) } else { None }).collect();
            let repo_scope = |r: &String| Some(Scope { repo: Some(r.clone()), project: None, name: Some(r.clone()) });
            let said: Vec<String> = words(question).collect();
            let says = |w: &[&str]| said.iter().any(|x| w.contains(&x.as_str()));
            let (wants_project, wants_repo) = (says(&["project"]), says(&["repo", "repository"]));
            match (repos.as_slice(), projects.as_slice()) {
                ([r], []) if !wants_project => repo_scope(r),
                ([], [id]) if !wants_repo => {
                    Some(Scope { repo: None, project: Some((*id).clone()), name: titles.get(*id).cloned() })
                }
                ([r], ids)
                    if ids.iter().all(|id| {
                        project_repo.get(*id).cloned().flatten().as_ref() == Some(*r)
                            && titles.get(*id).is_some_and(|t| repo_names.contains(&spaced(t)))
                    }) =>
                {
                    let shared = places.iter().any(|p| {
                        p.repo.as_ref() == Some(*r) && p.project.as_ref().is_some_and(|id| !ids.contains(&id))
                    });
                    match (wants_project, wants_repo, ids) {
                        (true, false, [id]) => {
                            Some(Scope { repo: None, project: Some((*id).clone()), name: titles.get(*id).cloned() })
                        }
                        (false, true, _) => repo_scope(r),
                        (false, false, [_]) if !shared => repo_scope(r),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFact {
    pub id: String,
    pub who: Option<String>,
    pub reason: String,
    pub snoozed: bool,
    pub place: Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatcherFact {
    pub ticket: String,
    pub paused: bool,
    pub place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    Failing,
    Pending,
    Passing,
    Unknown,
}

impl Checks {
    fn of_seen(checks: Option<&str>) -> Checks {
        match checks {
            Some("failing") => Checks::Failing,
            Some("pending") => Checks::Pending,
            Some("passing") => Checks::Passing,
            _ => Checks::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrFact {
    pub pr: String,
    pub checks: Checks,
    pub ticket: Option<String>,
    pub place: Place,
    pub read_mins: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChecksRead {
    Off,
    Never,
    On { stale_after: f64 },
}

#[derive(Clone, Debug)]
pub struct Facts {
    pub cards: Vec<CardFact>,
    pub watchers: Vec<WatcherFact>,
    pub prs: Vec<PrFact>,
    pub capacity: Capacity,
    pub checks: ChecksRead,
    pub t3: bool,
    pub places: Vec<Place>,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn age(mins: f64) -> String {
    let m = mins.max(0.0).floor() as u64;
    match m {
        0 => "less than a minute ago".into(),
        m if m < 60 => format!("{m}m ago"),
        m if m % 60 == 0 => format!("{}h ago", m / 60),
        m => format!("{}h {}m ago", m / 60, m % 60),
    }
}

fn needs_me(scope: &Scope, f: &Facts) -> Vec<String> {
    let (snoozed, open): (Vec<&CardFact>, Vec<&CardFact>) =
        f.cards.iter().filter(|c| scope.holds(&c.place)).partition(|c| c.snoozed);
    let at = scope.suffix();
    let mut lines = vec![match open.len() {
        0 => format!("Nothing waits on you{at}."),
        1 => format!("1 decision waits on you{at}:"),
        n => format!("{n} decisions wait on you{at}:"),
    }];
    for (i, c) in open.iter().take(LISTED).enumerate() {
        let who = c.who.as_deref().map(|w| format!("{w}: ")).unwrap_or_default();
        lines.push(format!("{}. [[card:{}]] {who}{}", i + 1, c.id, c.reason));
    }
    if open.len() > LISTED {
        lines.push(format!("{} more on the board.", plural(open.len() - LISTED, "decision waits", "decisions wait")));
    }
    if !snoozed.is_empty() {
        lines.push(format!("{} until later.", plural(snoozed.len(), "more is snoozed", "more are snoozed")));
    }
    for w in f.watchers.iter().filter(|w| scope.holds(&w.place)) {
        lines.push(if w.paused {
            format!("[[ticket:{}]] is paused and watching its epic's flow run. It doesn't wait on you.", w.ticket)
        } else {
            format!("[[ticket:{}]] is watching its epic's flow run and doesn't wait on you.", w.ticket)
        });
    }
    lines
}

fn failing_checks(scope: &Scope, f: &Facts) -> Vec<String> {
    let mut listed = BTreeSet::new();
    let prs: Vec<&PrFact> = f
        .prs
        .iter()
        .filter(|p| scope.holds(&p.place) && listed.insert((p.place.repo.as_deref(), p.pr.as_str())))
        .collect();
    let at = scope.suffix();
    if prs.is_empty() {
        return vec![format!("No open pull requests on the board{at}.")];
    }
    let open = plural(prs.len(), "open pull request", "open pull requests");
    let mins = match f.checks {
        ChecksRead::Off => {
            return vec![format!(
                "Inspan doesn't read pull request checks while board.reconcileIdleMinutes is 0, so it can't tell \
                 which of the {open}{at} fail."
            )];
        }
        ChecksRead::Never => {
            return vec![format!(
                "Inspan hasn't read pull request checks yet, so it can't tell which of the {open}{at} fail."
            )];
        }
        ChecksRead::On { stale_after } => stale_after,
    };
    let of = |c: Checks| prs.iter().copied().filter(move |p| p.checks == c);
    let failing: Vec<&PrFact> = of(Checks::Failing).collect();
    let unknown: Vec<&PrFact> = of(Checks::Unknown).collect();
    let pending = of(Checks::Pending).count();
    let mut lines = vec![match failing.len() {
        0 if !unknown.is_empty() => format!("No failing checks were seen{at}."),
        0 => format!("No open pull request{at} has failing checks."),
        n => format!("{}{at}:", plural(n, "pull request has failing checks", "pull requests have failing checks")),
    }];
    for (i, p) in failing.iter().take(LISTED).enumerate() {
        let on = p.ticket.as_deref().map(|t| format!(", on [[ticket:{t}]]")).unwrap_or_default();
        lines.push(format!("{}. [[pr:{}]]{on}", i + 1, p.pr));
    }
    if failing.len() > LISTED {
        lines.push(format!("{} more on the board.", plural(failing.len() - LISTED, "fails", "fail")));
    }
    if !unknown.is_empty() {
        let named: Vec<String> = unknown.iter().take(LISTED).map(|p| format!("[[pr:{}]]", p.pr)).collect();
        let more = unknown.len().saturating_sub(LISTED);
        let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
        let verb = if unknown.len() == 1 { "has" } else { "have" };
        lines.push(format!(
            "Check results are unknown for {}{tail}: Inspan can't say whether {} {verb} failing checks.",
            named.join(", "),
            if unknown.len() == 1 { "it" } else { "they" }
        ));
    }
    if pending > 0 {
        lines.push(format!(
            "{} still running.",
            plural(pending, "pull request has checks", "pull requests have checks")
        ));
    }
    lines.push("This follows the board's check state, which can leave out optional checks.".into());
    let oldest = prs.iter().filter_map(|p| p.read_mins).reduce(f64::max);
    if let Some(oldest) = oldest {
        lines.push(if oldest > mins {
            format!("Checks were last read {}, so this may be out of date.", age(oldest))
        } else {
            format!("Checks were last read {}.", age(oldest))
        });
    }
    lines
}

fn capacity(f: &Facts) -> Vec<String> {
    let c = &f.capacity;
    let mut lines = vec![
        format!("Tickets: {} of {} free ({} open).", c.slots_free, plural(c.slots_cap, "slot", "slots"), c.slots_used),
        format!(
            "Active work: {} of {} free ({} in use, {} running).",
            c.active_work_free,
            plural(c.active_work_cap, "slot", "slots"),
            c.active_work_used,
            plural(c.active_running_workers, "worker", "workers")
        ),
    ];
    if !f.watchers.is_empty() {
        lines.push("Tickets watching their epic's flow run take no active-work slot.".into());
    }
    lines
}

/// Builds the answer from the board's facts alone. A capacity question scoped to one repository has no answer
/// here, since the caps are board-wide.
pub fn answer(intent: Intent, scope: &Scope, f: &Facts) -> Option<String> {
    let mut lines = match intent {
        Intent::NeedsMe => needs_me(scope, f),
        Intent::FailingChecks => failing_checks(scope, f),
        Intent::Capacity if scope.is_board() => capacity(f),
        Intent::Capacity => return None,
    };
    if !f.t3 {
        lines.push("T3 is not connected, so the board may be missing recent changes.".into());
    }
    Some(lines.join("\n"))
}

fn reason_of(kind: &str, text: &str, ask: Option<&str>) -> String {
    let raw = ask.unwrap_or(text);
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let line = line.strip_prefix("**ACTION NEEDED:**").unwrap_or(line).trim();
    let line = match line.find(", here:") {
        Some(at) => &line[..at],
        None => line,
    };
    let line = line.trim().trim_end_matches(['.', ':']);
    if line.is_empty() { format!("a {kind} card") } else { crate::t3::truncate_chars(line, REASON_CHARS) }
}

fn ticket_ref(t: &Value) -> Option<String> {
    t["issue"].as_str().or_else(|| t["label"].as_str()).filter(|s| !s.is_empty()).map(String::from)
}

impl Wf {
    fn checks_read(&self) -> ChecksRead {
        let idle = self.config().board.reconcile_idle_minutes;
        if idle == 0 {
            return ChecksRead::Off;
        }
        let at = self.store.meta_get(crate::reconcile::LAST_CHECK).ok().flatten();
        match self.mins(at.as_deref()) {
            None => ChecksRead::Never,
            Some(_) => ChecksRead::On { stale_after: (2.0 * idle as f64).max(STALE_FLOOR_MINS) },
        }
    }

    pub(crate) fn ask_facts(&self, state: &BoardState) -> Facts {
        let forges = self.config().forges.clone();
        let open_tickets: Vec<&Value> = state.tree.iter().filter(|t| t["done"] == false).collect();
        let mut places: Vec<Place> = Vec::new();
        let carded: BTreeSet<&str> =
            state.cards.iter().filter(|c| c.card.resolved.is_none()).filter_map(|c| c.card.ticket.as_deref()).collect();
        let cards = state
            .cards
            .iter()
            .filter(|c| c.card.resolved.is_none())
            .map(|c| {
                let mut place = Place::of(&c.repo, &c.project);
                if place.repo.is_none() {
                    place.repo = c.card.flow.as_ref().map(|f| f.repo.to_ascii_lowercase());
                }
                places.push(place.clone());
                CardFact {
                    id: c.card.id.clone(),
                    who: c.card.label.clone().filter(|l| !l.is_empty()),
                    reason: reason_of(&c.card.kind, &c.card.text, c.card.ask.as_deref()),
                    snoozed: c.card.snoozed_until.is_some(),
                    place,
                }
            })
            .collect();
        let mut watchers = Vec::new();
        let mut prs: Vec<PrFact> = Vec::new();
        let mut seen = BTreeSet::new();
        let mut add_pr = |pr: &Value, ticket: Option<&str>, place: &Place, prs: &mut Vec<PrFact>| {
            let state = pr["state"].as_str().unwrap_or("open").to_ascii_lowercase();
            if !matches!(state.as_str(), "open" | "queued") {
                return;
            }
            let Some(url) = pr["url"].as_str() else { return };
            let Some(r) = crate::reconcile::change_refs(url, &forges).into_iter().next() else { return };
            if !seen.insert((r.key(), r.number, place.project.clone())) {
                return;
            }
            let place = Place { repo: Some(r.key()), ..place.clone() };
            let read = self.store.displayed_pr_seen(&r.key(), r.number).ok().flatten().filter(|s| s.state == "OPEN");
            let reported = pr["head"].as_str().filter(|h| !h.is_empty());
            let current = |s: &crate::store::PrSeen| reported.is_none_or(|h| crate::wf_pr::same_head(h, &s.head));
            let (checks, read_mins) = match &read {
                Some(s) if s.merge_state.is_some() && current(s) => {
                    (Checks::of_seen(s.checks.as_deref()), self.mins(Some(&s.at)))
                }
                _ => (Checks::Unknown, None),
            };
            prs.push(PrFact {
                pr: format!("{}#{}", r.repo, r.number),
                checks,
                ticket: ticket.map(String::from),
                place,
                read_mins,
            });
        };
        for t in &open_tickets {
            let place = Place::of(&t["repo"], &t["project"]);
            places.push(place.clone());
            let ticket = ticket_ref(t);
            let thread = t["thread"].as_str().unwrap_or_default();
            if t["isEpicWatcher"] == true
                && !carded.contains(thread)
                && let Some(ticket) = &ticket
            {
                watchers.push(WatcherFact {
                    ticket: ticket.clone(),
                    paused: t["paused"] == true,
                    place: place.clone(),
                });
            }
            let workers = t["workers"].as_array().into_iter().flatten();
            let nodes = std::iter::once(*t).chain(workers);
            for node in nodes {
                let others = node["otherPrs"].as_array().into_iter().flatten();
                for pr in std::iter::once(&node["pr"]).chain(others) {
                    add_pr(pr, ticket.as_deref(), &place, &mut prs);
                }
            }
        }
        for pr in &state.loose_prs {
            add_pr(pr, None, &Place::default(), &mut prs);
        }
        places.extend(prs.iter().map(|p| p.place.clone()));
        let known = self.known_projects.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (id, p) in known {
            places.push(Place::of(&p["repo"], &json!({"id": id, "title": p["title"]})));
        }
        Facts {
            cards,
            watchers,
            prs,
            capacity: state.capacity.clone(),
            checks: self.checks_read(),
            t3: self.t3.status().connected,
            places,
        }
    }

    async fn classify_ask(&self, config: &crate::config::Config, question: &str) -> Result<(Intent, Reach), Fallback> {
        if !config.decisions.ask || config.decision_provider() == DecisionProvider::Off {
            return Err(Fallback::Disabled);
        }
        if names_an_action(question) {
            return Err(Fallback::Action);
        }
        let decision = self
            .decide_fixed(config, crate::decide::FixedRubric::Ask, question.into(), RUBRIC, DEADLINE, None)
            .await
            .map_err(|e| {
                tracing::info!(code = e.code(), "board question: the decision provider gave no classification");
                Fallback::Failed
            })?;
        classify(&decision)
    }

    /// Answers a supported read-only board question from the board's own data, with no T3 thread, and records it
    /// in Ask history. Returns `None` when the question takes the thread path instead, which it then takes once.
    pub(crate) async fn local_ask(&self, question: &str) -> Option<Value> {
        let config = self.config();
        if !config.decisions.ask {
            return None;
        }
        let answered = async {
            let (intent, reach) = self.classify_ask(&config, question).await?;
            let state = self.redacted_state().map_err(|e| {
                tracing::warn!("board question: reading the board for a local answer failed: {e:#}");
                Fallback::Unavailable
            })?;
            let facts = self.ask_facts(&state);
            let scope = resolve_scope(question, reach, &facts.places).ok_or(Fallback::Unresolved)?;
            let text = (self.redactor())(answer(intent, &scope, &facts).ok_or(Fallback::Unresolved)?);
            Ok::<_, Fallback>((intent, text))
        };
        let (intent, text) = match answered.await {
            Ok(x) => x,
            Err(why) => {
                tracing::info!(reason = why.as_str(), "board question: taking the thread path");
                return None;
            }
        };
        let at = self.now();
        let data = json!({
            "question": question, "thread": "", "link": null, "status": "answered", "answer": text,
            "at": at, "answeredAt": at, "archived": false, "request": null,
            "local": { "intent": intent.as_str(), "provider": config.decision_provider().as_str() },
        });
        let seq = match self.store.ask_insert_closed(&data) {
            Ok(seq) => seq,
            Err(e) => {
                tracing::warn!("board question: recording a local answer failed, taking the thread path: {e:#}");
                return None;
            }
        };
        tracing::info!(intent = intent.as_str(), "board question: answered from the board");
        self.changed();
        let mut out = crate::board::ask_view(seq, &data);
        out["local"] = data["local"].clone();
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typesafe::{Ask, Question};
    use crate::usage::DecisionKey;

    fn decision(answers: &[(&str, &str, f64)]) -> Decision {
        let answers = answers
            .iter()
            .map(|(q, choice, p)| {
                let probabilities = BTreeMap::from([((*choice).to_string(), *p), ("other_x".into(), 1.0 - p)]);
                ((*q).to_string(), Verdict::Choice { choice: (*choice).into(), confidence: *p, probabilities })
            })
            .collect();
        Decision {
            key: DecisionKey {
                provider: "typesafe".into(),
                model: "jev-1.16.0".into(),
                weights: None,
                rubric: RUBRIC.into(),
            },
            answers,
            attempt_seq: 0,
        }
    }

    #[test]
    fn the_query_sends_only_the_question_and_fixed_definitions() {
        let d = build_query("What needs me?", DEADLINE);
        assert_eq!(d.state, json!("What needs me?"));
        assert_eq!(d.rubric, RUBRIC);
        assert_eq!(d.questions.keys().collect::<Vec<_>>(), vec![INTENT, SCOPE]);
        let again = build_query("Something else entirely", DEADLINE);
        assert_eq!(d.questions, again.questions, "the definitions never change with the question");
        let questions = d.questions.into_iter().map(|(n, q)| (n, Question::from(q))).collect();
        let ask = Ask { state: d.state, questions, ..Ask::default() };
        crate::typesafe::build(&ask, crate::typesafe::DEFAULT_MODEL).expect("the query is a valid TypeSafe request");
    }

    #[test]
    fn a_confident_classification_names_the_intent_and_reach() {
        let d = decision(&[(INTENT, "failing_checks", 0.95), (SCOPE, "board", 0.9)]);
        assert_eq!(classify(&d), Ok((Intent::FailingChecks, Reach::Board)));
        let d = decision(&[(INTENT, "needs_me", 0.95), (SCOPE, "named", 0.9)]);
        assert_eq!(classify(&d), Ok((Intent::NeedsMe, Reach::Named)));
    }

    #[test]
    fn other_uncertain_or_missing_answers_fall_back() {
        let cases = [
            (decision(&[(INTENT, "other", 0.99), (SCOPE, "board", 0.9)]), Fallback::Unsupported),
            (decision(&[(INTENT, "capacity", 0.6), (SCOPE, "board", 0.9)]), Fallback::Uncertain),
            (decision(&[(INTENT, "capacity", 0.7), (SCOPE, "board", 0.9)]), Fallback::Uncertain),
            (decision(&[(INTENT, "capacity", 0.95), (SCOPE, "other", 0.9)]), Fallback::Unscoped),
            (decision(&[(INTENT, "capacity", 0.95)]), Fallback::Failed),
            (decision(&[(INTENT, "made_up", 0.95), (SCOPE, "board", 0.9)]), Fallback::Failed),
        ];
        for (d, want) in cases {
            assert_eq!(classify(&d), Err(want), "{d:?}");
        }
        let mut close = decision(&[(INTENT, "capacity", 0.85), (SCOPE, "board", 0.9)]);
        if let Some(Verdict::Choice { probabilities, .. }) = close.answers.get_mut(INTENT) {
            probabilities.insert("needs_me".into(), 0.5);
        }
        assert_eq!(classify(&close), Err(Fallback::Uncertain), "a close runner-up is uncertain");
        let mut nan = decision(&[(INTENT, "capacity", 0.95), (SCOPE, "board", 0.9)]);
        if let Some(Verdict::Choice { confidence, .. }) = nan.answers.get_mut(INTENT) {
            *confidence = f64::NAN;
        }
        assert_eq!(classify(&nan), Err(Fallback::Uncertain));
    }

    #[test]
    fn a_request_to_act_is_never_a_read() {
        for q in [
            "show failing PRs and retry them",
            "Which PRs fail? Rerun them",
            "Which PRs have failing checks? Please start a fresh CI run on them.",
            "Which PRs have failing checks and kick off CI again",
            "list failing PRs then rebuild them",
            "What needs me? Approve the easy ones.",
            "Show failing PRs and run them again",
            "Show failing PRs and retry/re-run them",
            "Which PRs have failing checks? Can you run them again?",
            "Which PRs have failing checks? Could you queue them?",
            "Which PRs have failing checks? Could you look into them?",
            "Which PRs have failing checks? Open an issue.",
            "open the failing PRs",
            "re-run the failing checks",
            "merge whatever is ready",
            "close the stale tickets",
        ] {
            assert!(names_an_action(q), "{q}");
        }
        for q in [
            "What needs me?",
            "Which PRs have failing checks?",
            "How much room do I have?",
            "Which PRs in acme/widgets fail?",
            "failing checks?",
            "Please tell me what needs me.",
            "Can you show me what needs me?",
            "Open PRs with failing checks?",
            "Which open PRs have failing checks?",
            "What needs me in acme/widgets.io?",
            "Which PRs have failing check runs?",
        ] {
            assert!(!names_an_action(q), "{q}");
        }
    }

    fn place(repo: &str, project: Option<(&str, &str)>) -> Place {
        Place { repo: Some(repo.into()), project: project.map(|p| p.0.into()), title: project.map(|p| p.1.into()) }
    }

    #[test]
    fn scope_resolves_one_named_repository_or_project_or_falls_back() {
        let places = [
            place("acme/widgets", Some(("p-widgets", "Widgets App"))),
            place("acme/gizmo", None),
            place("other/gizmo", None),
        ];
        let repo = |r: &str| Some(Scope { repo: Some(r.into()), project: None, name: Some(r.into()) });
        assert_eq!(resolve_scope("What needs me?", Reach::Board, &places), Some(Scope::default()));
        assert_eq!(resolve_scope("What needs me in widgets?", Reach::Named, &places), repo("acme/widgets"));
        assert_eq!(resolve_scope("failing checks on acme/widgets", Reach::Named, &places), repo("acme/widgets"));
        let app = Some(Scope { repo: None, project: Some("p-widgets".into()), name: Some("Widgets App".into()) });
        assert_eq!(resolve_scope("what needs me in the widgets app", Reach::Named, &places), app);
        let same =
            [place("acme/widgets", Some(("p-widgets", "Widgets"))), place("acme/widgets", Some(("p-t", "Tools")))];
        assert_eq!(resolve_scope("what needs me in widgets", Reach::Named, &same), None, "the repo or its project?");
        assert_eq!(resolve_scope("what needs me in the widgets repo", Reach::Named, &same), repo("acme/widgets"));
        assert_eq!(
            resolve_scope("What needs me in the Widgets project?", Reach::Named, &same),
            Some(Scope { repo: None, project: Some("p-widgets".into()), name: Some("Widgets".into()) })
        );
        let split = [place("acme/widgets", Some(("p-f", "Frontend"))), place("acme/widgets", Some(("p-b", "Backend")))];
        assert_eq!(
            resolve_scope("What needs me in the Widgets project?", Reach::Named, &split),
            None,
            "no such project"
        );
        assert_eq!(resolve_scope("What needs me in the Frontend repo?", Reach::Named, &split), None, "no such repo");
        let alone = [place("acme/widgets", Some(("p-widgets", "Widgets")))];
        assert_eq!(
            resolve_scope("what needs me in widgets", Reach::Named, &alone),
            repo("acme/widgets"),
            "a project titled like its repository, alone on it, names the repository"
        );
        assert_eq!(resolve_scope("What needs me in widgets or sprockets?", Reach::Named, &places), None);
        let twins = [place("acme/widgets", Some(("p-a", "Widgets"))), place("acme/widgets", Some(("p-b", "Widgets")))];
        assert_eq!(resolve_scope("what needs me in widgets", Reach::Named, &twins), None, "two projects, one title");
        let nightly = [place("acme/widgets", None), place("acme/nightly", Some(("p-n", "Nightly Console")))];
        assert_eq!(
            resolve_scope("What needs me in widgets or console plus?", Reach::Named, &nightly),
            None,
            "a word from inside another title is no name"
        );
        assert_eq!(resolve_scope("what needs me in Widgets or Tools", Reach::Named, &same), None, "two projects");
        assert_eq!(resolve_scope("What needs me outside widgets?", Reach::Named, &places), None, "a negated name");
        assert_eq!(resolve_scope("What needs me in widgets but not gizmo?", Reach::Named, &places), None);
        assert_eq!(resolve_scope("failing checks in acme/gizmo?", Reach::Named, &places), repo("acme/gizmo"));
        assert_eq!(resolve_scope("failing checks in gizmo?", Reach::Named, &places), None, "a bare name on two owners");
        assert_eq!(resolve_scope("What needs me in sprockets?", Reach::Named, &places), None, "no known name");
        assert_eq!(resolve_scope("What needs me in widgets or gizmo?", Reach::Named, &places), None);
        assert_eq!(resolve_scope("What needs me in widgets?", Reach::Board, &places), None, "the two disagree");
        assert_eq!(resolve_scope("What needs me in sprockets?", Reach::Board, &places), None, "an unknown filter");
        assert_eq!(resolve_scope("What needs me in widgets for alice?", Reach::Named, &places), None);
        assert_eq!(resolve_scope("What needs me from the last hour?", Reach::Board, &places), None);
        for q in ["What waits on me?", "How much room is there for more tickets?", "Which PRs on the board fail?"] {
            assert_eq!(resolve_scope(q, Reach::Board, &places), Some(Scope::default()), "{q}");
        }
        let titled = [
            place("acme/widgets", Some(("p-w", "Widgets App"))),
            Place { repo: None, project: Some("p-t".into()), title: Some("Tools".into()) },
        ];
        assert_eq!(
            resolve_scope("What needs me in Tools?", Reach::Named, &titled),
            Some(Scope { repo: None, project: Some("p-t".into()), name: Some("Tools".into()) })
        );
    }

    fn capacity_of(free: usize, active_free: usize) -> Capacity {
        Capacity {
            slots_used: 8 - free,
            slots_cap: 8,
            slots_free: free,
            active_work_used: 4 - active_free,
            active_work_cap: 4,
            active_work_free: active_free,
            active_running_workers: 2,
            waiting_person_open_tickets: 0,
            waiting_person_launch_offers: 0,
        }
    }

    fn widgets() -> Place {
        place("acme/widgets", Some(("p-widgets", "Widgets")))
    }

    fn gizmo() -> Place {
        place("acme/gizmo", None)
    }

    fn fixture() -> Facts {
        let card = |id: &str, who: &str, reason: &str, place: Place| CardFact {
            id: id.into(),
            who: Some(who.into()),
            reason: reason.into(),
            snoozed: false,
            place,
        };
        let pr = |pr: &str, checks: Checks, ticket: Option<&str>, place: Place| PrFact {
            pr: pr.into(),
            checks,
            ticket: ticket.map(String::from),
            place,
            read_mins: (checks != Checks::Unknown).then_some(4.0),
        };
        Facts {
            cards: vec![
                card("b1", "widgets#12", "reply \"merge\" to merge #81 at head d4db97c", widgets()),
                card("b2", "gizmo#3", "decide each open review finding", gizmo()),
                CardFact { snoozed: true, ..card("b3", "gizmo#4", "check back after the release", gizmo()) },
            ],
            watchers: vec![
                WatcherFact { ticket: "acme/widgets#40".into(), paused: false, place: widgets() },
                WatcherFact { ticket: "acme/gizmo#50".into(), paused: true, place: gizmo() },
            ],
            prs: vec![
                pr("acme/widgets#81", Checks::Failing, Some("acme/widgets#12"), widgets()),
                pr("acme/widgets#82", Checks::Unknown, Some("acme/widgets#13"), widgets()),
                pr("acme/gizmo#7", Checks::Passing, Some("acme/gizmo#3"), gizmo()),
                pr("acme/gizmo#8", Checks::Pending, None, gizmo()),
            ],
            capacity: capacity_of(3, 1),
            checks: ChecksRead::On { stale_after: 30.0 },
            t3: true,
            places: vec![widgets(), gizmo()],
        }
    }

    fn scoped(repo: &str) -> Scope {
        Scope { repo: Some(repo.into()), project: None, name: Some(repo.into()) }
    }

    #[test]
    fn what_needs_me_lists_open_cards_and_never_a_watcher() {
        let f = fixture();
        assert_eq!(
            answer(Intent::NeedsMe, &Scope::default(), &f).unwrap(),
            "2 decisions wait on you:\n\
             1. [[card:b1]] widgets#12: reply \"merge\" to merge #81 at head d4db97c\n\
             2. [[card:b2]] gizmo#3: decide each open review finding\n\
             1 more is snoozed until later.\n\
             [[ticket:acme/widgets#40]] is watching its epic's flow run and doesn't wait on you.\n\
             [[ticket:acme/gizmo#50]] is paused and watching its epic's flow run. It doesn't wait on you."
        );
        assert_eq!(
            answer(Intent::NeedsMe, &scoped("acme/widgets"), &f).unwrap(),
            "1 decision waits on you in acme/widgets:\n\
             1. [[card:b1]] widgets#12: reply \"merge\" to merge #81 at head d4db97c\n\
             [[ticket:acme/widgets#40]] is watching its epic's flow run and doesn't wait on you."
        );
        let empty = Facts { cards: Vec::new(), watchers: Vec::new(), ..fixture() };
        assert_eq!(answer(Intent::NeedsMe, &Scope::default(), &empty).unwrap(), "Nothing waits on you.");
        assert_eq!(
            answer(Intent::NeedsMe, &scoped("acme/sprockets"), &f).unwrap(),
            "Nothing waits on you in acme/sprockets."
        );
    }

    #[test]
    fn failing_checks_keep_unknowns_apart_from_passing() {
        let f = fixture();
        assert_eq!(
            answer(Intent::FailingChecks, &Scope::default(), &f).unwrap(),
            "1 pull request has failing checks:\n\
             1. [[pr:acme/widgets#81]], on [[ticket:acme/widgets#12]]\n\
             Check results are unknown for [[pr:acme/widgets#82]]: Inspan can't say whether it has failing checks.\n\
             1 pull request has checks still running.\n\
             This follows the board's check state, which can leave out optional checks.\n\
             Checks were last read 4m ago."
        );
        assert_eq!(
            answer(Intent::FailingChecks, &scoped("acme/gizmo"), &f).unwrap(),
            "No open pull request in acme/gizmo has failing checks.\n\
             1 pull request has checks still running.\n\
             This follows the board's check state, which can leave out optional checks.\n\
             Checks were last read 4m ago."
        );
        let mut unread = fixture();
        unread.prs.retain(|p| p.checks == Checks::Unknown);
        assert_eq!(
            answer(Intent::FailingChecks, &Scope::default(), &unread).unwrap(),
            "No failing checks were seen.\n\
             Check results are unknown for [[pr:acme/widgets#82]]: Inspan can't say whether it has failing checks.\n\
             This follows the board's check state, which can leave out optional checks."
        );
        let none = Facts { prs: Vec::new(), ..fixture() };
        assert_eq!(
            answer(Intent::FailingChecks, &Scope::default(), &none).unwrap(),
            "No open pull requests on the board."
        );
    }

    #[test]
    fn unread_and_stale_checks_say_so() {
        let off = Facts { checks: ChecksRead::Off, ..fixture() };
        assert_eq!(
            answer(Intent::FailingChecks, &Scope::default(), &off).unwrap(),
            "Inspan doesn't read pull request checks while board.reconcileIdleMinutes is 0, so it can't tell which of \
             the 4 open pull requests fail."
        );
        let never = Facts { checks: ChecksRead::Never, ..fixture() };
        assert_eq!(
            answer(Intent::FailingChecks, &scoped("acme/widgets"), &never).unwrap(),
            "Inspan hasn't read pull request checks yet, so it can't tell which of the 2 open pull requests in \
             acme/widgets fail."
        );
        let mut stale = Facts { t3: false, ..fixture() };
        stale.prs[0].read_mins = Some(95.0);
        let text = answer(Intent::FailingChecks, &scoped("acme/widgets"), &stale).unwrap();
        assert!(
            text.ends_with(
                "Checks were last read 1h 35m ago, so this may be out of date.\n\
                 T3 is not connected, so the board may be missing recent changes."
            ),
            "{text}"
        );
    }

    #[test]
    fn capacity_reports_ticket_and_active_work_slots_apart() {
        let f = fixture();
        assert_eq!(
            answer(Intent::Capacity, &Scope::default(), &f).unwrap(),
            "Tickets: 3 of 8 slots free (5 open).\n\
             Active work: 1 of 4 slots free (3 in use, 2 workers running).\n\
             Tickets watching their epic's flow run take no active-work slot."
        );
        assert_eq!(answer(Intent::Capacity, &scoped("acme/widgets"), &f), None, "the caps are board-wide");
        let full = Facts { capacity: capacity_of(0, 0), watchers: Vec::new(), ..fixture() };
        assert_eq!(
            answer(Intent::Capacity, &Scope::default(), &full).unwrap(),
            "Tickets: 0 of 8 slots free (8 open).\nActive work: 0 of 4 slots free (4 in use, 2 workers running)."
        );
    }

    #[test]
    fn a_card_reason_is_its_first_line_without_the_action_marker_or_url() {
        assert_eq!(
            reason_of(
                "gate",
                "**ACTION NEEDED:** reply \"merge\" to merge #81, here: https://example.invalid/81\nmore",
                None
            ),
            "reply \"merge\" to merge #81"
        );
        assert_eq!(
            reason_of("blocker", "ignored", Some("Fix main first, or merge past it?")),
            "Fix main first, or merge past it?"
        );
        assert_eq!(reason_of("gate", "", None), "a gate card");
    }
}
