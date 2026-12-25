use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use fancy_regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::decide::{Decide, DecisionProvider, Query, Verdict as Answer};
use crate::open_issue::OpenIssue;
use crate::wf::Wf;

pub const RUBRIC: &str = "card-reply-v1";
pub const BUDGET: Duration = Duration::from_millis(850);
/// The provider stops itself at `BUDGET` and records its usage; this stop only bounds a provider that does not.
const HARD_STOP: Duration = Duration::from_millis(1250);
pub const MAX_ASK_CHARS: usize = 300;
pub const MAX_OPTION_CHARS: usize = 120;
pub const MAX_REPLY_CHARS: usize = 2000;
pub const MIN_CONFIDENCE: f64 = 0.60;

const KIND: &str = "reply";
const OPTION: &str = "option";
const NO_OPTION: &str = "none";
const ACTION: &str = "**ACTION NEEDED:**";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplyKind {
    Question,
    Comment,
    Decision,
    Unclear,
}

impl ReplyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ReplyKind::Question => "question",
            ReplyKind::Comment => "comment",
            ReplyKind::Decision => "decision",
            ReplyKind::Unclear => "unclear",
        }
    }

    fn from_choice(choice: &str) -> Option<ReplyKind> {
        [ReplyKind::Question, ReplyKind::Comment, ReplyKind::Decision, ReplyKind::Unclear]
            .into_iter()
            .find(|k| k.as_str() == choice)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyVerdict {
    pub kind: ReplyKind,
    pub suggest: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Ticket { ticket: String, worker: Option<String> },
    OpenIssue(OpenIssue),
}

/// What the user saw when they replied. The answer path compares the card against it again after the check, so a
/// late verdict never acts on a card that changed, moved or was replaced while the check ran. `text` is the reply
/// as typed, which an answer forwards whole; `reply` is the redacted copy the provider sees. Neither is logged.
#[derive(Clone)]
pub struct Probe {
    pub id: String,
    pub at: String,
    pub token: String,
    pub options: Vec<String>,
    pub sent: Vec<String>,
    pub shown: Vec<String>,
    pub target: Target,
    pub ask: String,
    pub reply: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyCheckMetrics {
    pub checks: u64,
    pub questions: u64,
    pub comments: u64,
    pub decisions: u64,
    pub unclear: u64,
    pub fallbacks: u64,
    pub stale: u64,
    pub waited_ms: u64,
    pub max_wait_ms: u64,
}

pub fn enabled(config: &Config) -> bool {
    config.decisions.replies
        && match config.decision_provider() {
            DecisionProvider::Off => false,
            DecisionProvider::Typesafe => config.typesafe.enabled,
            DecisionProvider::Unridden => true,
        }
}

fn clip(text: &str, max: usize) -> String {
    crate::markdown::head(text.trim(), max)
}

static CREDENTIAL_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:^|[\s"'{\[(,;?&])["']?[a-z0-9_.\-]*(?:password|passwd|pwd|passphrase|secret|token|api[_\s-]?key|access[_\s-]?key|private[_\s-]?key|client[_\s-]?key|signing[_\s-]?key|credential|authorization|cookie|session[_\s-]?id)[a-z0-9_.\-]*(?:[ ](?:key|id|value|token|string))?["']?[ \t]*[:=]"#,
    )
    .expect("credential field pattern")
});

static CREDENTIAL_SHAPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)-----begin|\bbearer\s+[a-z0-9._~+/=-]{8,}|\b(?:password|passwd|passphrase)\s+(?:is|was)\s+\S")
        .expect("credential shape pattern")
});

const CREDENTIAL_WORD: &str = r"(?<![/\w])(?:[a-z0-9]+_)*(?:password|passwd|passphrase|secret|token|api[_\s-]?key|access[_\s-]?key|private[_\s-]?key|credential|session[_\s-]?id|cookie)s?(?![-/]?[a-z0-9])";
const OPAQUE_VALUE: &str = r"(?:(?<![\w+=/.-])(?=[A-Za-z0-9+=_]*[0-9])(?=[A-Za-z0-9+=_]*[A-Za-z])[A-Za-z0-9+=_]{16,}|(?<![\w/])[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})";

static CREDENTIAL_NEAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        "(?i){CREDENTIAL_WORD}[^\\n]{{0,40}}?{OPAQUE_VALUE}|{OPAQUE_VALUE}[^\\n]{{0,30}}?{CREDENTIAL_WORD}"
    ))
    .expect("credential beside a value pattern")
});

/// A credential field such as `AWS_SECRET_ACCESS_KEY=`, a YAML `refresh_token:` block, a Markdown `**API key:**`
/// label or a PEM header, or a credential word on the same line as an opaque value or UUID, as in a table row, which the redactors may
/// not fully mask, is never sent: the board answers it by its own rules instead. A word such as "secret" in a
/// repository name or in prose is not a field and stays eligible.
pub fn mentions_credential(text: &str) -> bool {
    let plain: String = text.chars().filter(|c| !matches!(c, '*' | '`' | '~')).collect();
    let found = |re: &Regex| re.is_match(&plain).unwrap_or(true);
    found(&CREDENTIAL_FIELD) || found(&CREDENTIAL_SHAPE) || found(&CREDENTIAL_NEAR)
}

pub enum Probed {
    Rules,
    Seen { at: String, token: String, check: Option<String> },
    Check(Box<Probe>),
}

pub fn short_ask(ask: Option<&str>, text: &str) -> String {
    let from_text = || {
        text.lines()
            .map(|l| l.trim().trim_start_matches(ACTION).trim())
            .find(|l| !l.is_empty())
            .unwrap_or_default()
            .to_string()
    };
    let ask = ask.map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).unwrap_or_else(from_text);
    clip(&ask, MAX_ASK_CHARS)
}

pub fn build(probe: &Probe, deadline: Duration) -> Decide {
    let shown: Vec<String> = probe.sent.iter().map(|o| clip(o, MAX_OPTION_CHARS)).collect();
    let mut kinds = Map::new();
    kinds.insert(
        ReplyKind::Question.as_str().into(),
        json!("The reply asks for information, an explanation or a check before the person decides, even with no question mark."),
    );
    kinds.insert(
        ReplyKind::Comment.as_str().into(),
        json!("The reply comments, gives context or thinks aloud, but does not yet choose what happens next."),
    );
    kinds.insert(
        ReplyKind::Decision.as_str().into(),
        json!("The reply tells the agent what to do next: it picks a course, gives an instruction, or sets a condition with an instruction."),
    );
    kinds.insert(
        ReplyKind::Unclear.as_str().into(),
        json!("The reply is too short, garbled or ambiguous to tell which of the other three it is."),
    );
    let mut questions = BTreeMap::from([(
        KIND.to_string(),
        Query::Choice {
            instructions: Some(json!(
                "A person replied to a card on a work board. The state holds the card's ask, the answers it shows as \
                 buttons, and the reply, which may be typed or dictated and so may lack punctuation. Classify the reply."
            )),
            criteria: kinds,
        },
    )]);
    if !shown.is_empty() {
        let mut picks = Map::new();
        for (i, o) in shown.iter().enumerate() {
            picks.insert(format!("{}", i + 1), json!(format!("The reply plainly points to the button {o:?}.")));
        }
        picks.insert(NO_OPTION.into(), json!("The reply points to no single button, or to none of them."));
        questions.insert(
            OPTION.to_string(),
            Query::Choice {
                instructions: Some(json!("Which button, if any, does the reply point to?")),
                criteria: picks,
            },
        );
    }
    Decide {
        state: json!({ "ask": probe.ask, "options": shown, "reply": clip(&probe.reply, MAX_REPLY_CHARS) }),
        questions,
        rubric: RUBRIC.into(),
        deadline: Some(deadline),
    }
}

fn confident(answer: Option<&Answer>) -> Option<&str> {
    let Some(Answer::Choice { choice, confidence, .. }) = answer else { return None };
    (confidence.is_finite() && *confidence >= MIN_CONFIDENCE).then_some(choice.as_str())
}

/// Reads the provider's answer. A weak or missing classification is `unclear`, and a suggested button is only a
/// suggestion: the board shows it for the user to press, never presses it.
pub fn read(answers: &BTreeMap<String, Answer>, shown: &[String]) -> Option<ReplyVerdict> {
    let kind = match answers.get(KIND) {
        Some(Answer::Choice { choice, .. }) => {
            let kind = ReplyKind::from_choice(choice)?;
            if confident(answers.get(KIND)).is_some() { kind } else { ReplyKind::Unclear }
        }
        _ => return None,
    };
    let suggest = confident(answers.get(OPTION))
        .filter(|c| *c != NO_OPTION)
        .and_then(|c| c.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| shown.get(i).cloned());
    let no_button = confident(answers.get(OPTION)) == Some(NO_OPTION);
    let kind = if kind == ReplyKind::Decision && !shown.is_empty() && suggest.is_none() && !no_button {
        ReplyKind::Unclear
    } else {
        kind
    };
    Some(ReplyVerdict { kind, suggest })
}

/// Names the buttons and the thread a clarification was asked against, so a confirmation never lands after the card
/// moved to another ticket or worker or changed its buttons, which keeps its time and token.
pub fn confirm_key(options: &[String], target: &Target) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut put = |part: &str| {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    };
    for o in options {
        put(o);
    }
    match target {
        Target::Ticket { ticket, worker } => {
            put("ticket");
            put(ticket);
            put(worker.as_deref().unwrap_or_default());
        }
        Target::OpenIssue(open) => {
            put("issue");
            put(&open.issue);
            put(&open.ticket);
            put(open.node.as_deref().unwrap_or_default());
        }
    }
    h.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

pub fn clarify(probe: &Probe, verdict: &ReplyVerdict, discuss: bool) -> Value {
    let prompt = match &probe.target {
        Target::OpenIssue(open) => format!(
            "This ticket has finished, so no thread can answer that. Launch a new ticket for {} with your reply as \
             what remains, or answer \"{}\".",
            open.issue,
            crate::open_issue::CLOSED_IT
        ),
        Target::Ticket { .. } if verdict.kind == ReplyKind::Decision => {
            "Your reply may choose one of this card's buttons. Press that button to choose it, or send your words as \
             your answer."
                .to_string()
        }
        Target::Ticket { .. } => {
            "inspan could not tell whether your reply answers this card or asks about it. Send it as your answer, \
             or ask it as a question."
                .to_string()
        }
    };
    json!({
        "card": probe.id,
        "at": probe.at,
        "token": probe.token,
        "clarify": {
            "kind": verdict.kind.as_str(),
            "prompt": prompt,
            "suggest": verdict.suggest,
            "discuss": discuss,
            "check": confirm_key(&probe.options, &probe.target),
        },
    })
}

impl Wf {
    pub fn reply_check_metrics(&self) -> ReplyCheckMetrics {
        *self.reply_checks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn reply_metric(&self, f: impl FnOnce(&mut ReplyCheckMetrics)) {
        f(&mut self.reply_checks.lock().unwrap_or_else(|e| e.into_inner()));
    }

    pub(crate) fn reply_stale(&self) {
        self.reply_metric(|m| m.stale += 1);
    }

    /// Asks the decision provider what a residual reply means, bounded by `BUDGET` (`HARD_STOP` at worst) and outside every workflow lock.
    /// `None` is the fallback: the check is off, failed or ran out of time, and the board's own rules apply.
    pub(crate) async fn check_reply(&self, probe: &Probe) -> Option<ReplyVerdict> {
        let config = self.config();
        if !enabled(&config) {
            return None;
        }
        let started = Instant::now();
        let ask = build(probe, BUDGET);
        let asked = tokio::time::timeout(HARD_STOP, self.decide_in(&config, ask)).await;
        let ms = started.elapsed().as_millis() as u64;
        let verdict = match asked {
            Ok(Ok(decision)) => {
                let verdict = read(&decision.answers, &probe.shown);
                if verdict.is_none() {
                    tracing::debug!(card = %probe.id, outcome = "invalid", waited_ms = ms, "card reply check unreadable");
                }
                verdict
            }
            Ok(Err(e)) => {
                tracing::debug!(card = %probe.id, outcome = e.code(), waited_ms = ms, "card reply check failed");
                None
            }
            Err(_) => {
                tracing::debug!(card = %probe.id, outcome = "timeout", waited_ms = ms, "card reply check timed out");
                None
            }
        };
        self.reply_metric(|m| {
            m.checks += 1;
            m.waited_ms += ms;
            m.max_wait_ms = m.max_wait_ms.max(ms);
            match verdict.as_ref().map(|v| v.kind) {
                Some(ReplyKind::Question) => m.questions += 1,
                Some(ReplyKind::Comment) => m.comments += 1,
                Some(ReplyKind::Decision) => m.decisions += 1,
                Some(ReplyKind::Unclear) => m.unclear += 1,
                None => m.fallbacks += 1,
            }
        });
        if let Some(v) = &verdict {
            tracing::debug!(card = %probe.id, outcome = v.kind.as_str(), waited_ms = ms, "card reply checked");
        }
        verdict
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_fields_are_caught_and_names_that_only_mention_one_are_not() {
        for text in [
            "set AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMIK7MDENG on the runner",
            "db:\n  password: |\n    hunter2-hunter2\n",
            "auth:\n  refresh_token: >-\n    opaque-value-0123456789\n",
            r#"{"client_secret": "abc"}"#,
            "curl https://api.example.com/v1?token=abc123",
            "Authorization: Bearer abcdefgh12345678",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "my password is hunter2",
            "API key: 7f3a9c0e5b2d4f61",
            "session id: 0123456789abcdef",
            "client secret = opaque-value",
            "secret key: opaque-value",
            "**API key:** 7f3a9c0e5b2d4f61",
            "`session id`: 0123456789abcdef",
            "| API key | 7f3a9c0e5b2d4f61a |",
            "the token is 7f3a9c0e5b2d4f61a9",
            "my session id is 123e4567-e89b-12d3-a456-426614174000",
            "| session id | 123e4567-e89b-12d3-a456-426614174000 |",
            "7f3a9c0e5b2d4f61a9 is the new API key",
            "| refresh_token | 123e4567-e89b-12d3-a456-426614174000 |",
            "| client_secret | 7f3a9c0e5b2d4f61a9 |",
            "| access_token | 7f3a9c0e5b2d4f61a9 |",
            "| AWS_SECRET_ACCESS_KEY | wJalrXUtnFEMIK7MDENG |",
        ] {
            assert!(mentions_credential(text), "{text:?}");
        }
        for text in [
            "**ACTION NEEDED:** Acme/secret-rotation#41 is still open (https://github.com/Acme/secret-rotation/issues/41): \
             close it and reply \"closed it\", or reply what remains",
            "Why is this still open",
            "paste the new private key or reply skip",
            "rotate the token tomorrow, the secret store is fine",
            "the secret-rotation check failed at d4db97c, see https://github.com/acme/secret-rotation/pull/1221",
            "Tell me why secret-rotation fails at https://github.com/acme/secret-rotation/commit/0123456789abcdef0123456789abcdef01234567",
            "the token refresh broke\nrelease 7f3a9c0e5b2d4f61a9 shipped yesterday",
            "Why does acme/secret_rotation fail at https://github.com/acme/secret_rotation/commit/0123456789abcdef0123456789abcdef01234567",
        ] {
            assert!(!mentions_credential(text), "{text:?}");
        }
    }

    fn probe(shown: &[&str]) -> Probe {
        Probe {
            id: "b1".into(),
            at: "t".into(),
            token: "1".into(),
            options: shown.iter().map(|s| s.to_string()).collect(),
            sent: shown.iter().map(|s| s.to_string()).collect(),
            shown: shown.iter().map(|s| s.to_string()).collect(),
            target: Target::Ticket { ticket: "t1".into(), worker: None },
            ask: "Ship the bootlog check?".into(),
            reply: "tell me what the bootlog check guards first".into(),
            text: "tell me what the bootlog check guards first".into(),
        }
    }

    fn choice(choice: &str, confidence: f64) -> Answer {
        Answer::Choice { choice: choice.into(), confidence, probabilities: BTreeMap::new() }
    }

    #[test]
    fn the_short_ask_drops_the_action_marker_and_is_clipped() {
        let text = "**ACTION NEEDED:** decide the bootlog check, here: https://example.test\n\nmore";
        assert_eq!(short_ask(None, text), "decide the bootlog check, here: https://example.test");
        assert_eq!(short_ask(Some("  Fix main first?  "), text), "Fix main first?");
        assert_eq!(short_ask(Some(&"a".repeat(400)), text).chars().count(), MAX_ASK_CHARS);
    }

    #[test]
    fn the_request_carries_only_the_ask_the_options_and_the_reply() {
        let p = probe(&["fix it", "ship as is"]);
        let ask = build(&p, BUDGET);
        assert_eq!(
            ask.state,
            json!({ "ask": p.ask, "options": ["fix it", "ship as is"], "reply": p.reply }),
            "nothing else of the card leaves inspan"
        );
        assert_eq!(ask.rubric, RUBRIC);
        assert_eq!(ask.questions.len(), 2);
        let Query::Choice { criteria, .. } = &ask.questions[OPTION] else { panic!("choice") };
        assert_eq!(criteria.keys().cloned().collect::<Vec<_>>(), ["1", "2", "none"]);
        assert_eq!(build(&probe(&[]), BUDGET).questions.len(), 1, "no buttons, no option question");
    }

    #[test]
    fn a_weak_answer_is_unclear_and_a_suggestion_names_a_shown_button() {
        let shown = vec!["fix it".to_string(), "ship as is".to_string()];
        let clear = BTreeMap::from([(KIND.into(), choice("question", 0.9)), (OPTION.into(), choice("2", 0.9))]);
        assert_eq!(
            read(&clear, &shown),
            Some(ReplyVerdict { kind: ReplyKind::Question, suggest: Some("ship as is".into()) })
        );
        let weak = BTreeMap::from([(KIND.into(), choice("decision", 0.4)), (OPTION.into(), choice("1", 0.4))]);
        assert_eq!(read(&weak, &shown), Some(ReplyVerdict { kind: ReplyKind::Unclear, suggest: None }));
        let none = BTreeMap::from([(KIND.into(), choice("comment", 0.9)), (OPTION.into(), choice("none", 0.9))]);
        assert_eq!(read(&none, &shown).unwrap().suggest, None);
        let beyond = BTreeMap::from([(KIND.into(), choice("comment", 0.9)), (OPTION.into(), choice("7", 0.9))]);
        assert_eq!(read(&beyond, &shown).unwrap().suggest, None);
        let unsure = BTreeMap::from([(KIND.into(), choice("decision", 0.9)), (OPTION.into(), choice("1", 0.4))]);
        assert_eq!(
            read(&unsure, &shown).unwrap().kind,
            ReplyKind::Unclear,
            "a decision is forwarded only when the provider is sure it picks no button"
        );
        let plain = BTreeMap::from([(KIND.into(), choice("decision", 0.9)), (OPTION.into(), choice("none", 0.9))]);
        assert_eq!(read(&plain, &shown), Some(ReplyVerdict { kind: ReplyKind::Decision, suggest: None }));
        assert_eq!(read(&unsure, &[]).unwrap().kind, ReplyKind::Decision, "a card with no buttons has none to pick");
        assert_eq!(read(&BTreeMap::from([(KIND.into(), choice("other", 0.9))]), &shown), None);
        assert_eq!(read(&BTreeMap::new(), &shown), None);
    }

    #[test]
    fn an_ask_an_answer_and_a_reply_never_split_markdown() {
        use crate::markdown::check::every_cut;
        every_cut(MAX_ASK_CHARS, 0, |s| short_ask(None, s));
        every_cut(MAX_ASK_CHARS, 0, |s| short_ask(Some(s), ""));
        for max in [MAX_OPTION_CHARS, MAX_REPLY_CHARS] {
            every_cut(max, 0, |s| clip(s, max));
        }
    }
}
