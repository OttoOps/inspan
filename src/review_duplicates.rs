use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::typesafe::{Answer, Ask, NoulCriteria, Question, TypesafeError};
use crate::wf::Wf;

pub const RUBRIC: &str = "review-duplicates-1";
pub const MAX_FINDINGS: usize = 500;
pub const MAX_SHORTLIST: usize = 512;
pub const MAX_ASKED: usize = 12;
pub const PAGE: usize = 30;
pub const PAGE_BYTES: usize = 12_000;
pub const MAX_LABEL_BYTES: usize = 128;
pub const MAX_PATH_BYTES: usize = 512;
pub const MAX_REF_BYTES: usize = 1024;
pub const MAX_CLAIM_CHARS: usize = 800;
pub const MAX_TRIGGER_CHARS: usize = 400;
pub const SAME_AT: f64 = 0.8;
pub const UNCERTAIN_AT: f64 = 0.5;
pub const CONFLICT_AT: f64 = 0.5;
pub const RESEND_AFTER: Duration = Duration::from_secs(600);
const LINE_WINDOW: u64 = 30;
const MIN_OVERLAP: f64 = 0.1;
const MIN_WORDS: usize = 4;
const MIN_ATTEMPT: Duration = Duration::from_millis(200);
const DEADLINE_RESERVE: Duration = Duration::from_millis(250);
const CACHE_ENTRIES: usize = 4096;
const NOTE: &str = "Suggestions only. Confirm each pair yourself against both reports. Keep every finding with its own severity, reference and thread: a suggested pair never lowers a severity, resolves a thread, hides a finding, or shows that a fix shipped.";
const INPUT_RULE: &str = "wf.reviewDuplicates: the input does not match its signature: repo (owner/name), pr or branch, findings (each with id, reviewer, round, severity and claim, and path, line and blob to compare it), and offset";

const SAME: &str = "Report A and report B come from two code reviews of the same file. Do they describe the same failure, \
triggered under the same conditions, so that one fix would answer both? Two reports on the same line with different \
triggers or different consequences are different failures.";
const CONFLICT: &str = "Do report A and report B contradict each other about whether the failure happens, what triggers \
it, or what goes wrong?";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Finding {
    pub id: String,
    pub reviewer: String,
    pub round: u32,
    pub severity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    #[serde(skip_serializing)]
    pub claim: String,
    #[serde(default, skip_serializing)]
    pub trigger: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "ref")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clipped: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    pub repo: String,
    #[serde(default)]
    pub pr: Option<u64>,
    #[serde(default)]
    pub branch: Option<String>,
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Off,
    Ok,
    Partial,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Held {
    Revision,
    Clipped,
    Insufficient,
    Sensitive,
    Conflicting,
    Uncertain,
    Unavailable,
    Cap,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub ids: [String; 2],
    pub same: f64,
    pub findings: [Finding; 2],
    pub disagreements: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct HeldPair {
    pub ids: [String; 2],
    pub why: Held,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub findings: usize,
    pub unlocated: usize,
    pub shortlisted: usize,
    pub capped: usize,
    pub asked: usize,
    pub cached: usize,
    pub distinct: usize,
    pub suggestions_total: usize,
    pub held_total: usize,
    pub suggestions: Vec<Suggestion>,
    pub held: Vec<HeldPair>,
    pub next: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    pub note: &'static str,
}

impl Outcome {
    fn off(findings: usize, reason: &str) -> Outcome {
        Outcome {
            status: Status::Off,
            reason: Some(reason.into()),
            findings,
            unlocated: 0,
            shortlisted: 0,
            capped: 0,
            asked: 0,
            cached: 0,
            distinct: 0,
            suggestions_total: 0,
            held_total: 0,
            suggestions: Vec::new(),
            held: Vec::new(),
            next: None,
            cursor: None,
            note: NOTE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Judged {
    same: f64,
    conflict: f64,
}

/// Holds a sent pair from a resend when the caller drops the call mid-request, timed from the drop.
struct Pending<'a> {
    entries: &'a mut Entries,
    key: Option<String>,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.entries.unanswered.insert(key, Instant::now());
        }
    }
}

#[derive(Default)]
struct Entries {
    map: HashMap<String, Judged>,
    order: VecDeque<String>,
    unanswered: HashMap<String, Instant>,
}

impl Entries {
    fn put(&mut self, key: String, judged: Judged) {
        self.unanswered.remove(&key);
        if self.map.insert(key.clone(), judged).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > CACHE_ENTRIES {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }

    fn sent_without_answer(&mut self, key: &str) -> bool {
        self.unanswered.retain(|_, at| at.elapsed() < RESEND_AFTER);
        self.unanswered.contains_key(key)
    }
}

/// Answers keyed by a digest of the PR, both content revisions and both excerpts, never the text itself. The lock
/// is held for a whole call, so a reread that races the first read waits and reuses its answers.
#[derive(Default)]
pub struct Cache(tokio::sync::Mutex<Entries>);

pub fn in_scope(config: &Config, repo: &str) -> bool {
    config.typesafe.enabled && config.typesafe.review_duplicates.iter().any(|r| r.eq_ignore_ascii_case(repo))
}

fn off_reason(config: &Config, repo: &str) -> Option<&'static str> {
    if config.typesafe.review_duplicates.is_empty() {
        Some("typesafe.reviewDuplicates lists no repository")
    } else if !config.typesafe.enabled {
        Some("typesafe.enabled is false")
    } else if !in_scope(config, repo) {
        Some("typesafe.reviewDuplicates does not list this repository")
    } else {
        None
    }
}

fn check(input: &Input) -> Result<()> {
    if !input.repo.split_once('/').is_some_and(|(o, n)| !o.is_empty() && !n.is_empty() && !n.contains('/')) {
        bail!("wf.reviewDuplicates: repo must be owner/name");
    }
    if input.pr.is_none() && input.branch.as_deref().is_none_or(str::is_empty) {
        bail!("wf.reviewDuplicates: pass pr, or branch before the pull request opens");
    }
    if input.findings.len() > MAX_FINDINGS {
        bail!("wf.reviewDuplicates: at most {MAX_FINDINGS} findings in one call");
    }
    if input.offset.is_some() && input.cursor.as_deref().is_none_or(str::is_empty) {
        bail!("wf.reviewDuplicates: pass the cursor from the first page with offset");
    }
    let mut ids = BTreeSet::new();
    for (i, f) in input.findings.iter().enumerate() {
        if f.id.is_empty() || !ids.insert((f.reviewer.as_str(), f.round, f.id.as_str())) {
            bail!("wf.reviewDuplicates: finding {i} needs an id unique within its reviewer and round");
        }
        let long = |v: Option<&str>, max: usize| v.is_some_and(|v| json_len(v) > max);
        if [
            Some(f.id.as_str()),
            Some(f.reviewer.as_str()),
            Some(f.severity.as_str()),
            f.evidence.as_deref(),
            f.blob.as_deref(),
        ]
        .into_iter()
        .any(|v| long(v, MAX_LABEL_BYTES))
            || long(f.path.as_deref(), MAX_PATH_BYTES)
            || long(f.reference.as_deref(), MAX_REF_BYTES)
        {
            bail!(
                "wf.reviewDuplicates: finding {i} has a field over its limit as JSON ({MAX_LABEL_BYTES} bytes, path {MAX_PATH_BYTES}, ref {MAX_REF_BYTES})"
            );
        }
    }
    Ok(())
}

fn json_len(s: &str) -> usize {
    serde_json::to_string(s).map_or(usize::MAX, |t| t.len())
}

/// A repository-relative path, so a URL, an absolute path or a parent step never reaches TypeSafe.
fn canonical_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains("://")
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

fn located(f: &Finding) -> bool {
    f.line.is_some()
        && f.blob.as_deref().is_some_and(|b| !b.is_empty())
        && f.path.as_deref().is_some_and(canonical_path)
}

fn words(text: &str) -> BTreeSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "that", "this", "with", "when", "from", "into", "are", "was", "but", "not", "can", "its",
        "has", "have", "will", "which", "then", "than", "there", "their", "every", "only", "does", "should",
    ];
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(&w.as_str()))
        .collect()
}

fn features(f: &Finding) -> BTreeSet<String> {
    let bounded = |t: &str, max: usize| t.chars().take(max + 1).collect::<String>();
    let claim = bounded(&f.claim, MAX_CLAIM_CHARS);
    let trigger = bounded(f.trigger.as_deref().unwrap_or(""), MAX_TRIGGER_CHARS);
    words(&format!("{claim} {trigger}"))
}

fn overlap(wa: &BTreeSet<String>, wb: &BTreeSet<String>) -> f64 {
    let union = wa.union(wb).count();
    if union == 0 { 0.0 } else { wa.intersection(wb).count() as f64 / union as f64 }
}

fn line_gap(a: &Finding, b: &Finding) -> u64 {
    a.line.unwrap_or(0).abs_diff(b.line.unwrap_or(0))
}

fn shortlisted(a: &Finding, wa: &BTreeSet<String>, b: &Finding, wb: &BTreeSet<String>) -> Option<f64> {
    if a.path != b.path || (a.reviewer == b.reviewer && a.round == b.round) {
        return None;
    }
    let gap = line_gap(a, b);
    if gap > LINE_WINDOW {
        return None;
    }
    let shared = overlap(wa, wb);
    (gap == 0 || shared >= MIN_OVERLAP).then_some(shared)
}

fn is_clipped(f: &Finding) -> bool {
    let ends_cut = |t: &str| {
        let t = t.trim_end();
        t.ends_with("...") || t.ends_with('\u{2026}')
    };
    f.clipped
        || f.claim.chars().nth(MAX_CLAIM_CHARS).is_some()
        || f.trigger.as_deref().is_some_and(|t| t.chars().nth(MAX_TRIGGER_CHARS).is_some() || ends_cut(t))
        || ends_cut(&f.claim)
}

fn too_short(f: &Finding) -> bool {
    f.claim.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).count() < MIN_WORDS
}

pub fn sensitive_path(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    let name = low.rsplit('/').next().unwrap_or(&low);
    let segments: Vec<&str> = low.split('/').collect();
    name.starts_with(".env")
        || [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".asc", ".gpg"].iter().any(|e| name.ends_with(e))
        || ["id_rsa", "id_ecdsa", "id_ed25519", "id_dsa", ".netrc", ".npmrc", ".pypirc"]
            .iter()
            .any(|p| name.starts_with(p))
        || name.contains("credential")
        || name.contains("secret")
        || segments.iter().any(|s| matches!(*s, "secrets" | ".ssh" | ".aws" | ".gnupg"))
}

/// A request that ended this way may have been answered, and billed, upstream, so its pair waits before it is
/// sent again. A refusal before or instead of an answer does not.
fn may_have_reached(e: &TypesafeError) -> bool {
    match e {
        TypesafeError::Timeout | TypesafeError::Transport { .. } | TypesafeError::BadResponse { .. } => true,
        TypesafeError::Status { status } => *status >= 500,
        _ => false,
    }
}

struct Prepared {
    claim: String,
    trigger: Option<String>,
}

/// Every string a request would carry goes through the service's redaction, as written and as sent. Any change at
/// all holds the finding, so nothing that needed redacting is sent, even in its redacted form.
fn prepare(f: &Finding, redact: &dyn Fn(String) -> String) -> Result<Prepared, Held> {
    if is_clipped(f) {
        return Err(Held::Clipped);
    }
    if too_short(f) {
        return Err(Held::Insufficient);
    }
    let path = f.path.as_deref().unwrap_or("");
    if sensitive_path(path) {
        return Err(Held::Sensitive);
    }
    let unchanged = |t: &str| crate::activity::redact_inline_secrets(&redact(t.to_string())) == t;
    let clean = |t: &str| -> Result<String, Held> {
        let flat = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if unchanged(t) && unchanged(&flat) { Ok(flat) } else { Err(Held::Sensitive) }
    };
    if clean(path)? != path {
        return Err(Held::Sensitive);
    }
    let claim = clean(&f.claim)?;
    let trigger = match f.trigger.as_deref() {
        Some(t) if !t.trim().is_empty() => Some(clean(t)?),
        _ => None,
    };
    Ok(Prepared { claim, trigger })
}

fn cache_key(input: &Input, model: &str, a: &Finding, pa: &Prepared, b: &Finding, pb: &Prepared) -> String {
    let mut h = Sha256::new();
    let mut put = |s: &str| {
        h.update((s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    };
    let identity = match input.pr {
        Some(n) => format!("pr:{n}"),
        None => format!("branch:{}", input.branch.as_deref().unwrap_or("")),
    };
    for part in [RUBRIC, model, &input.repo.to_ascii_lowercase(), &identity, a.path.as_deref().unwrap_or("")] {
        put(part);
    }
    let side = |f: &Finding, p: &Prepared| {
        format!(
            "{}\u{0}{}\u{0}{}\u{0}{}",
            f.blob.as_deref().unwrap_or(""),
            f.line.map_or(String::new(), |l| l.to_string()),
            p.claim,
            p.trigger.as_deref().unwrap_or("")
        )
    };
    let (sa, sb) = (side(a, pa), side(b, pb));
    let (first, second) = if sa <= sb { (sa, sb) } else { (sb, sa) };
    put(&first);
    put(&second);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn ask_for(a: &Finding, pa: &Prepared, b: &Finding, pb: &Prepared, deadline: Duration) -> Ask {
    let report = |f: &Finding, p: &Prepared| {
        let mut r = json!({ "claim": p.claim });
        if let Some(t) = &p.trigger {
            r["when"] = json!(t);
        }
        if let Some(l) = f.line {
            r["line"] = json!(l);
        }
        r
    };
    let noul = |instructions: &str, yes: &str, no: &str| Question::Noul {
        instructions: Some(json!(instructions)),
        criteria: Some(NoulCriteria { yes: Some(json!(yes)), no: Some(json!(no)) }),
    };
    let questions = BTreeMap::from([
        (
            "same".to_string(),
            noul(SAME, "One failure under the same conditions", "Different failures, triggers or conditions"),
        ),
        (
            "conflict".to_string(),
            noul(CONFLICT, "They contradict each other", "They agree or concern different things"),
        ),
    ]);
    Ask {
        state: json!({ "path": a.path, "a": report(a, pa), "b": report(b, pb) }),
        questions,
        deadline: Some(deadline),
        ..Ask::default()
    }
}

fn judged(answers: &BTreeMap<String, Answer>) -> Option<Judged> {
    let noul = |name: &str| match answers.get(name) {
        Some(Answer::Noul { noul }) if noul.is_finite() => Some(*noul),
        _ => None,
    };
    Some(Judged { same: noul("same")?, conflict: noul("conflict")? })
}

fn disagreements(a: &Finding, b: &Finding) -> Vec<String> {
    let mut out = Vec::new();
    if !a.severity.eq_ignore_ascii_case(&b.severity) {
        out.push(format!("severity: {} {}, {} {}", a.id, a.severity, b.id, b.severity));
    }
    if a.evidence != b.evidence {
        let shown = |f: &Finding| f.evidence.clone().unwrap_or_else(|| "unstated".into());
        out.push(format!("evidence: {} {}, {} {}", a.id, shown(a), b.id, shown(b)));
    }
    if a.line != b.line {
        let shown = |f: &Finding| f.line.map_or("none".into(), |l| l.to_string());
        out.push(format!("line: {} {}, {} {}", a.id, shown(a), b.id, shown(b)));
    }
    if a.reviewer != b.reviewer {
        out.push(format!("reviewer: {} {}, {} {}", a.id, a.reviewer, b.id, b.reviewer));
    }
    if a.round != b.round {
        out.push(format!("round: {} {}, {} {}", a.id, a.round, b.id, b.round));
    }
    out
}

fn label(f: &Finding) -> String {
    format!("{}:{}:{}", f.reviewer, f.round, f.id)
}

fn same_repo(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

impl Wf {
    /// The GitHub repository of the calling thread's T3 project, so the opt-in applies to where the findings came
    /// from rather than to a label the caller chose.
    async fn caller_repo(&self, caller: Option<&str>) -> Option<String> {
        let thread = self.read_thread(caller.filter(|c| !c.is_empty())?).await.ok()?;
        let project = thread["projectId"].as_str().filter(|p| !p.is_empty())?;
        self.project_github_repo_by_id(project).await
    }

    /// Suggests pairs of review findings that may report one failure. It never edits, drops or merges a finding:
    /// the caller keeps the whole list and confirms each pair itself. Off, out of scope, or with TypeSafe
    /// unavailable, it returns no suggestions and the caller reconciles as it would without it.
    pub async fn review_duplicates(&self, caller: Option<&str>, args: Value) -> Result<Outcome> {
        let input: Input = serde_json::from_value(if args.is_null() { json!({}) } else { args })
            .map_err(|_| anyhow::anyhow!(INPUT_RULE))?;
        check(&input)?;
        let total = input.findings.len();
        let config = self.config();
        if let Some(reason) = off_reason(&config, &input.repo) {
            return Ok(Outcome::off(total, reason));
        }
        let started = Instant::now();
        let mut budget = Duration::from_secs(config.typesafe.timeout_secs);
        if let Some(ms) = input.timeout_ms {
            budget = budget.min(Duration::from_millis(ms));
        }
        let mut deadline = started + budget;
        if let Some(outer) = crate::sandbox::call_deadline() {
            deadline = deadline.min(outer.checked_sub(DEADLINE_RESERVE).unwrap_or(outer));
        }
        let wait = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(wait, self.caller_repo(caller)).await {
            Ok(Some(repo)) if same_repo(&repo, &input.repo) => {}
            Ok(Some(_)) => return Ok(Outcome::off(total, "the calling thread's project is another repository")),
            Ok(None) | Err(_) => {
                return Ok(Outcome::off(total, "could not confirm the calling thread's repository"));
            }
        }

        let findings = &input.findings;
        let mut out = Outcome { status: Status::Ok, ..Outcome::off(total, "") };
        out.reason = None;
        let mut by_path: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, f) in findings.iter().enumerate() {
            if located(f) {
                by_path.entry(f.path.as_deref().unwrap_or("")).or_default().push(i);
            } else {
                out.unlocated += 1;
            }
        }
        let feats: Vec<Option<BTreeSet<String>>> = findings.iter().map(|f| located(f).then(|| features(f))).collect();
        let mut pairs: Vec<(usize, usize, u64, f64)> = Vec::new();
        let mut late = false;
        'buckets: for members in by_path.values() {
            for (k, &i) in members.iter().enumerate() {
                if Instant::now() >= deadline {
                    late = true;
                    break 'buckets;
                }
                for &j in &members[k + 1..] {
                    let (Some(wi), Some(wj)) = (&feats[i], &feats[j]) else { continue };
                    if let Some(shared) = shortlisted(&findings[i], wi, &findings[j], wj) {
                        pairs.push((i, j, line_gap(&findings[i], &findings[j]), shared));
                    }
                }
            }
        }
        pairs.sort_by(|x, y| x.2.cmp(&y.2).then(y.3.total_cmp(&x.3)).then((x.0, x.1).cmp(&(y.0, y.1))));
        out.shortlisted = pairs.len();
        if pairs.len() > MAX_SHORTLIST {
            out.capped = pairs.len() - MAX_SHORTLIST;
            pairs.truncate(MAX_SHORTLIST);
        }

        let redact = self.redactor();
        let mut prepared: HashMap<usize, Result<Prepared, Held>> = HashMap::new();
        let ids = |i: usize, j: usize| [label(&findings[i]), label(&findings[j])];
        let mut cache = tokio::time::timeout_at(deadline.into(), self.review_dups.0.lock()).await.ok();
        let mut failure: Option<String> =
            if late || cache.is_none() { Some(TypesafeError::Timeout.code().into()) } else { None };
        let mut answered = 0;
        let mut resend_held = false;
        let mut suggestions = Vec::new();
        let mut held = Vec::new();
        let repo = input.repo.clone();
        let still_allowed = || in_scope(&self.config(), &repo);
        let may_ask = input.offset.is_none();
        for (i, j, _, _) in pairs {
            let (a, b) = (&findings[i], &findings[j]);
            let hold = |why| HeldPair { ids: ids(i, j), why };
            if a.blob != b.blob {
                held.push(hold(Held::Revision));
                continue;
            }
            for k in [i, j] {
                prepared.entry(k).or_insert_with(|| prepare(&findings[k], &redact));
            }
            let (pa, pb) = match (&prepared[&i], &prepared[&j]) {
                (Err(why), _) | (_, Err(why)) => {
                    held.push(hold(*why));
                    continue;
                }
                (Ok(pa), Ok(pb)) => (pa, pb),
            };
            let Some(cache) = cache.as_mut() else {
                held.push(hold(Held::Unavailable));
                continue;
            };
            let now = self.config();
            if !in_scope(&now, &input.repo) {
                failure = Some(TypesafeError::Disabled.code().into());
                held.push(hold(Held::Unavailable));
                continue;
            }
            let key = cache_key(&input, &now.typesafe.model, a, pa, b, pb);
            let answer = if let Some(hit) = cache.map.get(&key) {
                out.cached += 1;
                *hit
            } else if cache.sent_without_answer(&key) {
                resend_held = true;
                held.push(hold(Held::Unavailable));
                continue;
            } else {
                if failure.is_some() {
                    held.push(hold(Held::Unavailable));
                    continue;
                }
                if out.asked >= MAX_ASKED || !may_ask {
                    held.push(hold(Held::Cap));
                    continue;
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left < MIN_ATTEMPT {
                    failure = Some(TypesafeError::Timeout.code().into());
                    held.push(hold(Held::Unavailable));
                    continue;
                }
                out.asked += 1;
                cache.unanswered.insert(key.clone(), Instant::now());
                let mut pending = Pending { entries: cache, key: Some(key.clone()) };
                let asked = self
                    .typesafe_call_gated(
                        now.typesafe.clone(),
                        ask_for(a, pa, b, pb, left),
                        Some(RUBRIC),
                        false,
                        Some(&still_allowed),
                    )
                    .await
                    .and_then(|r| {
                        judged(&r.answers).ok_or(TypesafeError::BadResponse { detail: "missing noul answers".into() })
                    });
                pending.key = None;
                drop(pending);
                match asked {
                    Ok(judged) => {
                        cache.unanswered.remove(&key);
                        cache.put(key, judged);
                        judged
                    }
                    Err(e) => {
                        if may_have_reached(&e) {
                            cache.unanswered.insert(key, Instant::now());
                        } else {
                            cache.unanswered.remove(&key);
                        }
                        failure = Some(e.code().into());
                        held.push(hold(Held::Unavailable));
                        continue;
                    }
                }
            };
            answered += 1;
            if answer.conflict >= CONFLICT_AT {
                held.push(hold(Held::Conflicting));
            } else if answer.same >= SAME_AT {
                suggestions.push(Suggestion {
                    ids: ids(i, j),
                    same: (answer.same * 100.0).round() / 100.0,
                    findings: [a.clone(), b.clone()],
                    disagreements: disagreements(a, b),
                });
            } else if answer.same >= UNCERTAIN_AT {
                held.push(hold(Held::Uncertain));
            } else {
                out.distinct += 1;
            }
        }
        if let Some(code) = failure {
            out.status = if answered > 0 { Status::Partial } else { Status::Unavailable };
            out.reason = Some(code);
        } else if resend_held {
            out.status = Status::Partial;
            out.reason = Some(format!(
                "a request for a pair ended without an answer, so it is not sent again for {} minutes",
                RESEND_AFTER.as_secs() / 60
            ));
        } else if held.iter().any(|h| h.why == Held::Cap) {
            out.status = Status::Partial;
            out.reason = Some(if may_ask {
                format!("asked at most {MAX_ASKED} new pairs; call again without offset for the rest")
            } else {
                "a page with offset asks nothing new; the first page's status and reason say whether to call again"
                    .into()
            });
        } else if out.capped > 0 {
            out.status = Status::Partial;
            out.reason = Some(format!(
                "only the closest {MAX_SHORTLIST} pairs are compared; reconcile the other {} by hand",
                out.capped
            ));
        }
        held.sort_by(|x, y| x.ids.cmp(&y.ids));
        out.suggestions_total = suggestions.len();
        out.held_total = held.len();
        let split = suggestions.len();
        let records = split + held.len();
        let mut digest = Sha256::new();
        for s in &suggestions {
            digest.update(format!("s\u{0}{}\u{0}{}\u{0}", s.ids[0], s.ids[1]));
        }
        for h in &held {
            digest.update(format!("h\u{0}{}\u{0}{}\u{0}", h.ids[0], h.ids[1]));
        }
        let cursor: String = digest.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
        if input.offset.is_some() && input.cursor.as_deref().is_some_and(|c| c != cursor) {
            out.status = Status::Partial;
            out.reason =
                Some("the list changed since the first page; read again from the first page, without offset".into());
            out.cursor = Some(cursor);
            return Ok(out);
        }
        out.cursor = Some(cursor);
        let size = |k: usize| {
            let text = if k < split {
                serde_json::to_string(&suggestions[k])
            } else {
                serde_json::to_string(&held[k - split])
            };
            text.map_or(0, |t| t.len())
        };
        let from = input.offset.unwrap_or(0).min(records);
        let (mut to, mut bytes) = (from, 0);
        while to < records && to - from < PAGE {
            let n = size(to);
            if to > from && bytes + n > PAGE_BYTES {
                break;
            }
            bytes += n;
            to += 1;
        }
        out.next = (to < records).then_some(to);
        out.suggestions = suggestions.into_iter().take(to).skip(from).collect();
        out.held = held.into_iter().take(to.saturating_sub(split)).skip(from.saturating_sub(split)).collect();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: &str, reviewer: &str, line: Option<u64>, claim: &str) -> Finding {
        Finding {
            id: id.into(),
            reviewer: reviewer.into(),
            round: 1,
            severity: "should".into(),
            evidence: Some("read".into()),
            path: Some("src/a.rs".into()),
            line,
            blob: Some("b1".into()),
            claim: claim.into(),
            trigger: None,
            reference: None,
            clipped: false,
        }
    }

    fn listed(a: &Finding, b: &Finding) -> bool {
        shortlisted(a, &features(a), b, &features(b)).is_some()
    }

    #[test]
    fn the_shortlist_needs_the_same_path_a_near_line_and_shared_behavior() {
        let a = f("S1", "r1", Some(40), "the retry loop drops the last page of review threads");
        let b = f("S2", "r2", Some(44), "review threads past the first page are dropped by the retry");
        assert!(listed(&a, &b));
        assert!(!listed(&a, &Finding { line: Some(400), ..b.clone() }));
        assert!(!listed(&a, &Finding { path: Some("src/b.rs".into()), ..b.clone() }));
        assert!(!listed(&a, &Finding { reviewer: "r1".into(), ..b.clone() }));
        assert!(!listed(&a, &f("S3", "r2", Some(45), "the log message misspells the word thread")));
        assert!(listed(&a, &f("S4", "r2", Some(40), "integer overflow on huge counts")), "the same line is compared");
    }

    #[test]
    fn a_finding_without_a_location_is_never_compared() {
        let base = f("S1", "r", Some(1), "the loop drops the last page");
        assert!(located(&base));
        for unlocated in [
            Finding { line: None, ..base.clone() },
            Finding { blob: None, ..base.clone() },
            Finding { path: None, ..base.clone() },
            Finding { path: Some("https://github.com/o/r/blob/main/a.rs".into()), ..base.clone() },
            Finding { path: Some("/home/me/a.rs".into()), ..base.clone() },
            Finding { path: Some("../a.rs".into()), ..base.clone() },
        ] {
            assert!(!located(&unlocated), "{:?}", unlocated.path);
        }
    }

    #[test]
    fn clipped_short_and_sensitive_findings_are_held_locally() {
        let id = |s: String| s;
        let held = |x: &Finding| prepare(x, &id).err();
        assert_eq!(held(&f("S1", "r", None, &"x ".repeat(MAX_CLAIM_CHARS))), Some(Held::Clipped));
        assert_eq!(held(&f("S1", "r", None, "the loop drops the last page and...")), Some(Held::Clipped));
        assert_eq!(
            held(&Finding { clipped: true, ..f("S1", "r", None, "a full claim with words") }),
            Some(Held::Clipped)
        );
        assert_eq!(held(&f("S1", "r", None, "bad loop")), Some(Held::Insufficient));
        for path in [
            ".env",
            "deploy/.env.local",
            "certs/server.pem",
            "secrets/token.txt",
            "config/credentials.json",
            "home/.ssh/id_ed25519",
        ] {
            assert!(sensitive_path(path), "{path}");
        }
        assert!(!sensitive_path("src/review_duplicates.rs"));
        let token =
            f("S1", "r", None, "the header sends Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789 in logs");
        assert_eq!(held(&token), Some(Held::Sensitive));
        let query = f("S1", "r", None, "the client calls https://api.example.com/v1?token=abc123 on every retry");
        assert_eq!(held(&query), Some(Held::Sensitive), "a removed query holds the finding too");
        let known = |s: String| s.replace("hunter2", "[redacted]");
        let named =
            Finding { path: Some("src/hunter2.rs".into()), ..f("S1", "r", None, "the loop drops the last page") };
        assert_eq!(prepare(&named, &known).err(), Some(Held::Sensitive), "the path is checked too");
        let spaced = |s: String| s.replace("pass  phrase", "[redacted]");
        let wide = f("S1", "r", None, "the fixture logs the pass  phrase when the retry loop fails");
        assert_eq!(prepare(&wide, &spaced).err(), Some(Held::Sensitive), "checked before whitespace collapses");
        assert!(prepare(&f("S1", "r", None, "the loop drops the last page of review threads"), &id).is_ok());
    }

    #[test]
    fn the_cache_key_changes_with_the_pr_and_the_revision_but_not_the_order() {
        let input = |pr| Input {
            repo: "o/r".into(),
            pr: Some(pr),
            branch: None,
            findings: Vec::new(),
            timeout_ms: None,
            offset: None,
            cursor: None,
        };
        let a = f("S1", "r1", Some(1), "the loop drops the last page");
        let b = f("S2", "r2", Some(2), "the last page is dropped by the loop");
        let p = |x: &Finding| Prepared { claim: x.claim.clone(), trigger: None };
        let k = cache_key(&input(1), "jev-1.16.0", &a, &p(&a), &b, &p(&b));
        assert_eq!(k, cache_key(&input(1), "jev-1.16.0", &b, &p(&b), &a, &p(&a)));
        assert_ne!(k, cache_key(&input(2), "jev-1.16.0", &a, &p(&a), &b, &p(&b)));
        let moved = Finding { blob: Some("b2".into()), ..a.clone() };
        assert_ne!(k, cache_key(&input(1), "jev-1.16.0", &moved, &p(&moved), &b, &p(&b)));
        assert_ne!(k, cache_key(&input(1), "jev-1.17.0", &a, &p(&a), &b, &p(&b)));
        assert!(!k.contains("loop"));
    }

    #[test]
    fn disagreements_name_every_difference_between_the_pair() {
        let a = f("S1", "r1", Some(1), "the loop drops the last page");
        let b = Finding {
            severity: "blocker".into(),
            evidence: Some("reproduced".into()),
            round: 2,
            ..f("S2", "r2", Some(3), "x")
        };
        let d = disagreements(&a, &b);
        assert_eq!(d.len(), 5, "{d:?}");
        assert!(d[0].contains("S1 should") && d[0].contains("S2 blocker"));
    }

    #[test]
    fn a_dropped_send_holds_its_pair_from_the_drop() {
        let mut e = Entries::default();
        let early = Instant::now().checked_sub(RESEND_AFTER - Duration::from_secs(1)).unwrap();
        e.unanswered.insert("k".into(), early);
        drop(Pending { entries: &mut e, key: Some("k".into()) });
        assert!(e.unanswered["k"] > early, "timed from the drop, not the first send");
        let mut answered = Entries::default();
        drop(Pending { entries: &mut answered, key: None });
        assert!(answered.unanswered.is_empty());
    }

    #[test]
    fn the_largest_suggestion_fits_a_page() {
        let fill = |max: usize| "\u{20ac}".repeat((max - 2) / 3);
        let big = |id: &str| Finding {
            id: format!("{id}{}", fill(MAX_LABEL_BYTES - 3)),
            reviewer: format!("{id}{}", fill(MAX_LABEL_BYTES - 3)),
            round: u32::MAX,
            severity: fill(MAX_LABEL_BYTES),
            evidence: Some(fill(MAX_LABEL_BYTES)),
            path: Some(fill(MAX_PATH_BYTES)),
            line: Some(u64::MAX),
            blob: Some(fill(MAX_LABEL_BYTES)),
            claim: String::new(),
            trigger: None,
            reference: Some(fill(MAX_REF_BYTES)),
            clipped: true,
        };
        let (a, b) = (big("a"), Finding { round: 0, line: Some(0), ..big("b") });
        for field in [&a.id, &a.reviewer, &a.severity] {
            assert!(json_len(field) <= MAX_LABEL_BYTES);
        }
        let worst = Suggestion {
            ids: [label(&a), label(&b)],
            same: 0.99,
            disagreements: disagreements(&a, &b),
            findings: [a, b],
        };
        let bytes = serde_json::to_string(&worst).unwrap().len();
        assert!(bytes <= PAGE_BYTES, "{bytes}");
        assert!(serde_json::to_string_pretty(&worst).unwrap().len() < 20_000);
    }

    #[test]
    fn an_unanswered_send_is_not_resent_until_it_expires() {
        let mut e = Entries::default();
        e.unanswered.insert("k".into(), Instant::now());
        assert!(e.sent_without_answer("k"));
        e.unanswered.insert("old".into(), Instant::now().checked_sub(RESEND_AFTER + Duration::from_secs(1)).unwrap());
        assert!(!e.sent_without_answer("old"));
        e.put("k".into(), Judged { same: 0.1, conflict: 0.1 });
        assert!(!e.sent_without_answer("k"));
    }
}
