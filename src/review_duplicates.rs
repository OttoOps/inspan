use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::typesafe::{Answer, Ask, NoulCriteria, Question, TypesafeError};
use crate::upstream::REDACTED;
use crate::wf::Wf;

pub const RUBRIC: &str = "review-duplicates-1";
pub const MAX_FINDINGS: usize = 500;
pub const MAX_ASKED: usize = 12;
pub const MAX_CLAIM_CHARS: usize = 800;
pub const MAX_TRIGGER_CHARS: usize = 400;
pub const SAME_AT: f64 = 0.8;
pub const UNCERTAIN_AT: f64 = 0.5;
pub const CONFLICT_AT: f64 = 0.5;
const LINE_WINDOW: u64 = 30;
const MIN_OVERLAP: f64 = 0.1;
const MIN_WORDS: usize = 4;
const MIN_ATTEMPT: Duration = Duration::from_millis(200);
const DEADLINE_RESERVE: Duration = Duration::from_millis(250);
const CACHE_ENTRIES: usize = 2048;
const NOTE: &str = "Suggestions only. Confirm each pair yourself against both reports. Keep every finding with its own severity, reference and thread: a suggested pair never lowers a severity, resolves a thread, hides a finding, or shows that a fix shipped.";
const INPUT_RULE: &str = "wf.reviewDuplicates: the input does not match its signature: repo (owner/name), pr or branch, and findings, each with id, reviewer, round, severity, path, blob and claim";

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
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    pub blob: String,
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
    pub shortlisted: usize,
    pub asked: usize,
    pub cached: usize,
    pub distinct: usize,
    pub suggestions: Vec<Suggestion>,
    pub held: Vec<HeldPair>,
    pub note: &'static str,
}

impl Outcome {
    fn off(findings: usize, reason: &str) -> Outcome {
        Outcome {
            status: Status::Off,
            reason: Some(reason.into()),
            findings,
            shortlisted: 0,
            asked: 0,
            cached: 0,
            distinct: 0,
            suggestions: Vec::new(),
            held: Vec::new(),
            note: NOTE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Judged {
    same: f64,
    conflict: f64,
}

#[derive(Default)]
struct Entries {
    map: HashMap<String, Judged>,
    order: VecDeque<String>,
}

impl Entries {
    fn put(&mut self, key: String, judged: Judged) {
        if self.map.insert(key.clone(), judged).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > CACHE_ENTRIES {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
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
    let mut ids = BTreeSet::new();
    for (i, f) in input.findings.iter().enumerate() {
        if f.id.is_empty() || !ids.insert((f.reviewer.as_str(), f.round, f.id.as_str())) {
            bail!("wf.reviewDuplicates: finding {i} needs an id unique within its reviewer and round");
        }
        if f.path.is_empty() || f.blob.is_empty() {
            bail!("wf.reviewDuplicates: finding {i} needs path and blob");
        }
    }
    Ok(())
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

fn overlap(a: &Finding, b: &Finding) -> f64 {
    let wa = words(&format!("{} {}", a.claim, a.trigger.as_deref().unwrap_or("")));
    let wb = words(&format!("{} {}", b.claim, b.trigger.as_deref().unwrap_or("")));
    let union = wa.union(&wb).count();
    if union == 0 { 0.0 } else { wa.intersection(&wb).count() as f64 / union as f64 }
}

fn line_gap(a: &Finding, b: &Finding) -> Option<u64> {
    Some(a.line?.abs_diff(b.line?))
}

fn shortlisted(a: &Finding, b: &Finding) -> Option<f64> {
    if a.path != b.path || (a.reviewer == b.reviewer && a.round == b.round) {
        return None;
    }
    let gap = line_gap(a, b);
    if gap.is_some_and(|g| g > LINE_WINDOW) {
        return None;
    }
    let shared = overlap(a, b);
    (gap == Some(0) || shared >= MIN_OVERLAP).then_some(shared)
}

fn is_clipped(f: &Finding) -> bool {
    let ends_cut = |t: &str| {
        let t = t.trim_end();
        t.ends_with("...") || t.ends_with('\u{2026}')
    };
    f.clipped
        || f.claim.chars().count() > MAX_CLAIM_CHARS
        || f.trigger.as_deref().is_some_and(|t| t.chars().count() > MAX_TRIGGER_CHARS || ends_cut(t))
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

struct Prepared {
    claim: String,
    trigger: Option<String>,
}

fn prepare(f: &Finding, redact: &dyn Fn(String) -> String) -> Result<Prepared, Held> {
    if sensitive_path(&f.path) {
        return Err(Held::Sensitive);
    }
    let clean = |t: &str| {
        let flat = t.split_whitespace().collect::<Vec<_>>().join(" ");
        let before = flat.matches(REDACTED).count();
        let out = crate::activity::redact_inline_secrets(&redact(flat));
        (out.matches(REDACTED).count() > before, out)
    };
    let (hit, claim) = clean(&f.claim);
    let (hit_trigger, trigger) = match f.trigger.as_deref() {
        Some(t) if !t.trim().is_empty() => {
            let (hit, t) = clean(t);
            (hit, Some(t))
        }
        _ => (false, None),
    };
    if hit || hit_trigger { Err(Held::Sensitive) } else { Ok(Prepared { claim, trigger }) }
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
    for part in [RUBRIC, model, &input.repo.to_ascii_lowercase(), &identity, &a.path] {
        put(part);
    }
    let side = |f: &Finding, p: &Prepared| {
        format!(
            "{}\u{0}{}\u{0}{}\u{0}{}",
            f.blob,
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

impl Wf {
    /// Suggests pairs of review findings that may report one failure. It never edits, drops or merges a finding:
    /// the caller keeps the whole list and confirms each pair itself. Off, out of scope, or with TypeSafe
    /// unavailable, it returns no suggestions and the caller reconciles as it would without it.
    pub async fn review_duplicates(&self, args: Value) -> Result<Outcome> {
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

        let findings = &input.findings;
        let mut pairs: Vec<(usize, usize, Option<u64>, f64)> = Vec::new();
        for i in 0..findings.len() {
            for j in i + 1..findings.len() {
                if let Some(shared) = shortlisted(&findings[i], &findings[j]) {
                    pairs.push((i, j, line_gap(&findings[i], &findings[j]), shared));
                }
            }
        }
        pairs.sort_by(|x, y| {
            x.2.unwrap_or(u64::MAX)
                .cmp(&y.2.unwrap_or(u64::MAX))
                .then(y.3.total_cmp(&x.3))
                .then((x.0, x.1).cmp(&(y.0, y.1)))
        });

        let redact = self.redactor();
        let prepared: Vec<Result<Prepared, Held>> = findings
            .iter()
            .map(|f| {
                if is_clipped(f) {
                    Err(Held::Clipped)
                } else if too_short(f) {
                    Err(Held::Insufficient)
                } else {
                    prepare(f, &redact)
                }
            })
            .collect();

        let mut out = Outcome { status: Status::Ok, shortlisted: pairs.len(), ..Outcome::off(total, "") };
        out.reason = None;
        let ids = |i: usize, j: usize| [label(&findings[i]), label(&findings[j])];
        let wait = deadline.saturating_duration_since(Instant::now());
        let mut cache = tokio::time::timeout(wait, self.review_dups.0.lock()).await.ok();
        let mut failure: Option<String> = cache.is_none().then(|| TypesafeError::Timeout.code().into());
        let mut answered = 0;
        for (i, j, _, _) in pairs {
            let (a, b) = (&findings[i], &findings[j]);
            let hold = |why| HeldPair { ids: ids(i, j), why };
            if a.blob != b.blob {
                out.held.push(hold(Held::Revision));
                continue;
            }
            let (pa, pb) = match (&prepared[i], &prepared[j]) {
                (Err(why), _) | (_, Err(why)) => {
                    out.held.push(hold(*why));
                    continue;
                }
                (Ok(pa), Ok(pb)) => (pa, pb),
            };
            if failure.is_some() {
                out.held.push(hold(Held::Unavailable));
                continue;
            }
            let now = self.config();
            if !in_scope(&now, &input.repo) {
                failure = Some("disabled".into());
                out.held.push(hold(Held::Unavailable));
                continue;
            }
            let key = cache_key(&input, &now.typesafe.model, a, pa, b, pb);
            let Some(cache) = cache.as_mut() else {
                out.held.push(hold(Held::Unavailable));
                continue;
            };
            let answer = if let Some(hit) = cache.map.get(&key) {
                out.cached += 1;
                *hit
            } else {
                if out.asked >= MAX_ASKED {
                    out.held.push(hold(Held::Cap));
                    continue;
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left < MIN_ATTEMPT {
                    failure = Some(TypesafeError::Timeout.code().into());
                    out.held.push(hold(Held::Unavailable));
                    continue;
                }
                out.asked += 1;
                let asked = self
                    .typesafe_call(now.typesafe.clone(), ask_for(a, pa, b, pb, left), Some(RUBRIC), false)
                    .await
                    .and_then(|r| {
                        judged(&r.answers).ok_or(TypesafeError::BadResponse { detail: "missing noul answers".into() })
                    });
                match asked {
                    Ok(judged) => {
                        cache.put(key, judged);
                        judged
                    }
                    Err(e) => {
                        failure = Some(e.code().into());
                        out.held.push(hold(Held::Unavailable));
                        continue;
                    }
                }
            };
            answered += 1;
            if answer.conflict >= CONFLICT_AT && answer.same >= UNCERTAIN_AT {
                out.held.push(hold(Held::Conflicting));
            } else if answer.same >= SAME_AT {
                out.suggestions.push(Suggestion {
                    ids: ids(i, j),
                    same: (answer.same * 100.0).round() / 100.0,
                    findings: [a.clone(), b.clone()],
                    disagreements: disagreements(a, b),
                });
            } else if answer.same >= UNCERTAIN_AT {
                out.held.push(hold(Held::Uncertain));
            } else {
                out.distinct += 1;
            }
        }
        if let Some(code) = failure {
            out.status = if answered > 0 { Status::Partial } else { Status::Unavailable };
            out.reason = Some(code);
        } else if out.held.iter().any(|h| h.why == Held::Cap) {
            out.status = Status::Partial;
            out.reason = Some(format!("asked at most {MAX_ASKED} pairs in one call; call again for the rest"));
        }
        out.held.sort_by(|x, y| x.why.cmp(&y.why).then(x.ids.cmp(&y.ids)));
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
            path: "src/a.rs".into(),
            line,
            blob: "b1".into(),
            claim: claim.into(),
            trigger: None,
            reference: None,
            clipped: false,
        }
    }

    #[test]
    fn the_shortlist_needs_the_same_path_a_near_line_and_shared_behavior() {
        let a = f("S1", "r1", Some(40), "the retry loop drops the last page of review threads");
        let b = f("S2", "r2", Some(44), "review threads past the first page are dropped by the retry");
        assert!(shortlisted(&a, &b).is_some());
        let far = Finding { line: Some(400), ..b.clone() };
        assert!(shortlisted(&a, &far).is_none());
        let other_file = Finding { path: "src/b.rs".into(), ..b.clone() };
        assert!(shortlisted(&a, &other_file).is_none());
        let same_reviewer = Finding { reviewer: "r1".into(), ..b.clone() };
        assert!(shortlisted(&a, &same_reviewer).is_none());
        let unrelated = f("S3", "r2", Some(45), "the log message misspells the word thread");
        assert!(shortlisted(&a, &unrelated).is_none());
        let same_line = f("S4", "r2", Some(40), "integer overflow on huge counts");
        assert!(shortlisted(&a, &same_line).is_some(), "the same line is always compared");
    }

    #[test]
    fn clipped_short_and_sensitive_findings_are_held_locally() {
        let id = |s: String| s;
        assert!(is_clipped(&f("S1", "r", None, &"x ".repeat(MAX_CLAIM_CHARS))));
        assert!(is_clipped(&f("S1", "r", None, "the loop drops the last page and...")));
        assert!(is_clipped(&Finding { clipped: true, ..f("S1", "r", None, "a full claim with words") }));
        assert!(too_short(&f("S1", "r", None, "bad loop")));
        assert!(!too_short(&f("S1", "r", None, "the loop drops pages")));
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
        assert!(matches!(prepare(&token, &id), Err(Held::Sensitive)));
        let plain = f("S1", "r", None, "the loop drops the last page of review threads");
        assert!(prepare(&plain, &id).is_ok());
    }

    #[test]
    fn the_cache_key_changes_with_the_pr_and_the_revision_but_not_the_order() {
        let input =
            |pr| Input { repo: "o/r".into(), pr: Some(pr), branch: None, findings: Vec::new(), timeout_ms: None };
        let a = f("S1", "r1", Some(1), "the loop drops the last page");
        let b = f("S2", "r2", Some(2), "the last page is dropped by the loop");
        let p = |x: &Finding| Prepared { claim: x.claim.clone(), trigger: None };
        let k = cache_key(&input(1), "jev-1.16.0", &a, &p(&a), &b, &p(&b));
        assert_eq!(k, cache_key(&input(1), "jev-1.16.0", &b, &p(&b), &a, &p(&a)));
        assert_ne!(k, cache_key(&input(2), "jev-1.16.0", &a, &p(&a), &b, &p(&b)));
        let moved = Finding { blob: "b2".into(), ..a.clone() };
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
}
