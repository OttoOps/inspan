use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::activity::OptIn;
use crate::t3::BoxFut;
use crate::typesafe::{Answer, Ask, NoulCriteria, Question, TypesafeConfig, TypesafeError};
use crate::unridden_run::{UnriddenRunConfig, WorkerUse};
use crate::usage::DecisionKey;
use crate::wf::Wf;

const MAX_RUBRIC_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionProvider {
    #[default]
    Off,
    Typesafe,
    Unridden,
}

impl DecisionProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            DecisionProvider::Off => "off",
            DecisionProvider::Typesafe => "typesafe",
            DecisionProvider::Unridden => "unridden",
        }
    }
}

/// `provider` unset follows `typesafe.enabled`, so a config from before the setting keeps its behavior.
/// `activity`, `replies`, `ask`, `launch` and `glance` are separate default-off opt-ins: labeling current activity
/// from progress notes, checking ambiguous board card replies before they resolve a card or relaunch a ticket,
/// answering common read-only Ask questions from board data with no thread, suggesting a Launch line's project
/// before the shared resolver thread, and judging new issues, card asks and long titles for the board page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DecisionsConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<DecisionProvider>,
    #[serde(default)]
    pub activity: bool,
    #[serde(default)]
    pub replies: bool,
    #[serde(default)]
    pub ask: bool,
    #[serde(default)]
    pub launch: bool,
    #[serde(default)]
    pub glance: bool,
    #[serde(default, skip_serializing_if = "UnriddenRunConfig::is_default")]
    pub unridden: UnriddenRunConfig,
}

impl DecisionsConfig {
    pub fn resolved(&self, typesafe: &TypesafeConfig) -> DecisionProvider {
        self.provider.unwrap_or(if typesafe.enabled { DecisionProvider::Typesafe } else { DecisionProvider::Off })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Query {
    Noul {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<Value>,
        #[serde(default, rename = "true", skip_serializing_if = "Option::is_none")]
        yes: Option<Value>,
        #[serde(default, rename = "false", skip_serializing_if = "Option::is_none")]
        no: Option<Value>,
    },
    Choice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<Value>,
        criteria: Map<String, Value>,
    },
    Score {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<Value>,
        criteria: Vec<Value>,
    },
}

impl From<Query> for Question {
    fn from(query: Query) -> Question {
        match query {
            Query::Noul { instructions, yes, no } => {
                let criteria = (yes.is_some() || no.is_some()).then_some(NoulCriteria { yes, no });
                Question::Noul { instructions, criteria }
            }
            Query::Choice { instructions, criteria } => Question::Choice { instructions, criteria },
            Query::Score { instructions, criteria } => Question::Score { instructions, criteria },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Verdict {
    Noul { noul: f64 },
    Choice { choice: String, confidence: f64, probabilities: BTreeMap<String, f64> },
    Score { score: f64, confidence: f64, legend: BTreeMap<String, Value>, probabilities: BTreeMap<String, f64> },
}

/// How sure a choice is. A feature acts on a choice only when it meets the feature's own limits, so what Inspan
/// decides and what a release check measures come from these numbers alone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    pub confidence: f64,
    pub top: f64,
    pub margin: f64,
}

impl Scores {
    pub fn meet(self, limits: Scores) -> bool {
        [(self.confidence, limits.confidence), (self.top, limits.top), (self.margin, limits.margin)]
            .into_iter()
            .all(|(score, limit)| score.is_finite() && score >= limit)
    }
}

impl Verdict {
    /// The option this verdict chose and how sure it is, or `None` when it isn't a choice.
    pub fn choice(&self) -> Option<(&str, Scores)> {
        let Verdict::Choice { choice, confidence, probabilities } = self else { return None };
        let top = probabilities.get(choice).copied().unwrap_or(0.0);
        let runner_up = probabilities
            .iter()
            .filter(|(option, _)| *option != choice)
            .map(|(_, p)| if p.is_finite() { *p } else { f64::INFINITY })
            .fold(0.0_f64, f64::max);
        Some((choice, Scores { confidence: *confidence, top, margin: top - runner_up }))
    }
}

impl TryFrom<Answer> for Verdict {
    type Error = DecideError;

    fn try_from(answer: Answer) -> Result<Verdict, DecideError> {
        match answer {
            Answer::Noul { noul } => Ok(Verdict::Noul { noul }),
            Answer::Choice { choice, confidence, probabilities } => {
                Ok(Verdict::Choice { choice, confidence, probabilities })
            }
            Answer::Score { score, confidence, legend, probabilities } => {
                Ok(Verdict::Score { score, confidence, legend, probabilities })
            }
            Answer::Box { .. } => Err(DecideError::Typesafe(TypesafeError::BadResponse {
                detail: "a text question got a box answer".into(),
            })),
        }
    }
}

/// One bounded question set from a board feature. `rubric` names the version of the feature's questions, so
/// cached decisions and usage stay apart when the questions change. It holds no question content.
#[derive(Clone, Debug, Default)]
pub struct Decide {
    pub state: Value,
    pub questions: BTreeMap<String, Query>,
    pub rubric: String,
    pub deadline: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub key: DecisionKey,
    pub answers: BTreeMap<String, Verdict>,
    pub(crate) attempt_seq: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DecideError {
    Off,
    Unavailable { reason: String },
    Invalid { detail: String },
    Busy,
    Timeout,
    Stale,
    Unsupported { detail: String },
    Typesafe(TypesafeError),
}

impl DecideError {
    pub fn code(&self) -> &'static str {
        match self {
            DecideError::Off => "off",
            DecideError::Unavailable { .. } => "unavailable",
            DecideError::Invalid { .. } => "invalid",
            DecideError::Busy => "busy",
            DecideError::Timeout => "timeout",
            DecideError::Stale => "stale",
            DecideError::Unsupported { .. } => "unsupported",
            DecideError::Typesafe(e) => e.code(),
        }
    }

    pub fn unavailable(reason: impl Into<String>) -> DecideError {
        DecideError::Unavailable { reason: reason.into() }
    }
}

impl std::fmt::Display for DecideError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecideError::Off => write!(f, "board decisions are off (decisions.provider is off)"),
            DecideError::Unavailable { reason } => write!(f, "the local decision model is unavailable: {reason}"),
            DecideError::Invalid { detail } => write!(f, "the decision request is invalid: {detail}"),
            DecideError::Busy => write!(f, "the local decision model is answering another request"),
            DecideError::Timeout => write!(f, "the local decision model did not answer in time"),
            DecideError::Stale => {
                write!(f, "the local decision model changed while it answered, so inspan dropped the answer")
            }
            DecideError::Unsupported { detail } => {
                write!(f, "the local decision model can't take this request: {detail}")
            }
            DecideError::Typesafe(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for DecideError {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FixedRubric {
    Activity,
    Ask,
    Wait,
}

impl FixedRubric {
    pub(crate) fn questions(self) -> BTreeMap<String, Query> {
        match self {
            Self::Activity => crate::activity::questions(),
            Self::Ask => crate::ask_local::questions(),
            Self::Wait => crate::wait_label::questions(),
        }
    }
}

/// Answers a board feature's bounded questions. Each provider fails on its own terms: a failed or uncertain
/// local decision never falls back to another provider.
pub trait Decider: Send + Sync {
    fn provider(&self) -> DecisionProvider;

    fn decide(&self, ask: Decide) -> BoxFut<'_, Result<Decision, DecideError>>;

    fn decide_fixed(
        &self,
        fixed: FixedRubric,
        state: String,
        rubric: String,
        deadline: Duration,
    ) -> BoxFut<'_, Result<Decision, DecideError>> {
        self.decide(Decide {
            state: Value::String(state),
            questions: fixed.questions(),
            rubric,
            deadline: Some(deadline),
        })
    }
}

struct Off;

impl Decider for Off {
    fn provider(&self) -> DecisionProvider {
        DecisionProvider::Off
    }

    fn decide(&self, _: Decide) -> BoxFut<'_, Result<Decision, DecideError>> {
        Box::pin(async { Err(DecideError::Off) })
    }
}

struct Typesafe<'w> {
    wf: &'w Wf,
    config: TypesafeConfig,
    opt_in: Option<OptIn>,
    model: Option<String>,
    gate: Option<crate::typesafe::Gate<'w>>,
}

impl Decider for Typesafe<'_> {
    fn provider(&self) -> DecisionProvider {
        DecisionProvider::Typesafe
    }

    fn decide(&self, ask: Decide) -> BoxFut<'_, Result<Decision, DecideError>> {
        Box::pin(async move {
            let rubric = ask.rubric;
            let questions = ask.questions.into_iter().map(|(name, q)| (name, Question::from(q))).collect();
            let ask = Ask {
                model: self.model.clone(),
                state: ask.state,
                questions,
                deadline: ask.deadline,
                ..Ask::default()
            };
            let key = |model: String| DecisionKey {
                provider: DecisionProvider::Typesafe.as_str().into(),
                model,
                weights: None,
                rubric: rubric.clone(),
            };
            let answered = self
                .wf
                .typesafe_call_gated(self.config.clone(), ask, Some(&rubric), self.opt_in, self.gate)
                .await
                .map_err(DecideError::Typesafe)?;
            let answers =
                answered.answers.into_iter().map(|(n, a)| Ok((n, Verdict::try_from(a)?))).collect::<Result<_, _>>()?;
            Ok(Decision { key: key(answered.model), answers, attempt_seq: answered.attempt_seq })
        })
    }
}

/// The local provider. It holds no TypeSafe config, so it can't read or send the hosted key, and a question it
/// can't answer returns to the caller's own rules.
struct Unridden<'w> {
    wf: &'w Wf,
    opt_in: Option<OptIn>,
    gate: Option<crate::typesafe::Gate<'w>>,
}

impl Decider for Unridden<'_> {
    fn provider(&self) -> DecisionProvider {
        DecisionProvider::Unridden
    }

    fn decide(&self, ask: Decide) -> BoxFut<'_, Result<Decision, DecideError>> {
        let usage = match self.opt_in {
            Some(OptIn::Glance) => WorkerUse::Glance(ask.questions),
            _ => WorkerUse::Decision(ask.questions),
        };
        Box::pin(self.wf.unridden_decide(ask.state, usage, ask.rubric, ask.deadline, self.gate))
    }

    fn decide_fixed(
        &self,
        fixed: FixedRubric,
        state: String,
        rubric: String,
        deadline: Duration,
    ) -> BoxFut<'_, Result<Decision, DecideError>> {
        let usage = WorkerUse::Fixed(fixed);
        Box::pin(self.wf.unridden_decide(Value::String(state), usage, rubric, Some(deadline), self.gate))
    }
}

fn check_rubric(rubric: &str) -> Result<(), DecideError> {
    let ok = !rubric.is_empty()
        && rubric.chars().count() <= MAX_RUBRIC_CHARS
        && rubric.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'));
    if ok {
        Ok(())
    } else {
        Err(DecideError::Invalid {
            detail: format!("the rubric must be 1 to {MAX_RUBRIC_CHARS} of a-z, 0-9, '.', '-' and '_'"),
        })
    }
}

impl Wf {
    fn decider_for<'a>(
        &'a self,
        config: &crate::config::Config,
        opt_in: Option<OptIn>,
        model: Option<String>,
        gate: Option<crate::typesafe::Gate<'a>>,
    ) -> Box<dyn Decider + 'a> {
        match config.decision_provider() {
            DecisionProvider::Off => Box::new(Off),
            DecisionProvider::Typesafe => {
                Box::new(Typesafe { wf: self, config: config.typesafe.clone(), opt_in, model, gate })
            }
            DecisionProvider::Unridden => Box::new(Unridden { wf: self, opt_in, gate }),
        }
    }

    /// Asks the provider the running config selects at the time of the call, with no T3 call.
    pub async fn decide(&self, ask: Decide) -> Result<Decision, DecideError> {
        let config = self.config();
        check_rubric(&ask.rubric)?;
        self.decider_for(&config, None, None, None).decide(ask).await
    }

    /// Asks the provider a caller's config snapshot selects, so the caller's opt-in check and the provider it
    /// reaches read the same configuration.
    pub(crate) async fn decide_in(&self, config: &crate::config::Config, ask: Decide) -> Result<Decision, DecideError> {
        check_rubric(&ask.rubric)?;
        self.decider_for(config, None, None, None).decide(ask).await
    }

    /// Asks the provider selected by a caller-supplied config snapshot so opt-in checks and provider
    /// dispatch observe the exact same configuration.
    pub(crate) async fn decide_fixed(
        &self,
        config: &crate::config::Config,
        fixed: FixedRubric,
        state: String,
        rubric: &str,
        deadline: Duration,
        model: Option<String>,
    ) -> Result<Decision, DecideError> {
        check_rubric(rubric)?;
        self.decider_for(config, (fixed == FixedRubric::Activity).then_some(OptIn::Activity), model, None)
            .decide_fixed(fixed, state, rubric.into(), deadline)
            .await
    }

    /// Asks one of the fixed question sets as its board feature does, and returns the scores its limits then read.
    #[cfg(any(test, feature = "test-faults"))]
    pub async fn decide_fixed_for_test(
        &self,
        fixed: FixedRubric,
        state: &str,
        deadline: Duration,
    ) -> Result<Decision, DecideError> {
        let rubric = match fixed {
            FixedRubric::Activity => crate::activity::RUBRIC,
            FixedRubric::Ask => crate::ask_local::RUBRIC,
            FixedRubric::Wait => crate::wait_label::RUBRIC,
        };
        self.decide_fixed(&self.config(), fixed, state.into(), rubric, deadline, None).await
    }

    /// Asks which wait an open gate's words describe, under the activity opt-in's limits. A `gate` runs before
    /// every hosted attempt, and on the local worker once it is free to answer.
    pub(crate) async fn decide_wait(
        &self,
        config: &crate::config::Config,
        excerpt: String,
        deadline: Duration,
        model: Option<String>,
        gate: Option<crate::typesafe::Gate<'_>>,
    ) -> Result<Decision, DecideError> {
        self.decider_for(config, Some(OptIn::Activity), model, gate)
            .decide_fixed(FixedRubric::Wait, excerpt, crate::wait_label::RUBRIC.into(), deadline)
            .await
    }

    /// Asks one Glance judgment under its own opt-in. A `gate` runs before every hosted attempt, and on the local
    /// worker once nothing else waits for it.
    pub(crate) async fn decide_glance(
        &self,
        config: &crate::config::Config,
        ask: Decide,
        gate: crate::typesafe::Gate<'_>,
    ) -> Result<Decision, DecideError> {
        check_rubric(&ask.rubric)?;
        self.decider_for(config, Some(OptIn::Glance), None, Some(gate)).decide(ask).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_unset_provider_follows_the_typesafe_switch() {
        let unset = DecisionsConfig::default();
        let on = TypesafeConfig { enabled: true, ..TypesafeConfig::default() };
        assert_eq!(unset.resolved(&TypesafeConfig::default()), DecisionProvider::Off);
        assert_eq!(unset.resolved(&on), DecisionProvider::Typesafe);
        for provider in [DecisionProvider::Off, DecisionProvider::Typesafe, DecisionProvider::Unridden] {
            let set = DecisionsConfig { provider: Some(provider), ..DecisionsConfig::default() };
            assert_eq!(set.resolved(&on), provider);
            assert_eq!(set.resolved(&TypesafeConfig::default()), provider);
        }
    }

    #[test]
    fn a_noul_query_keeps_its_criteria_on_the_wire() {
        let query: Query =
            serde_json::from_value(json!({ "type": "noul", "instructions": "i", "true": "yes", "false": "no" }))
                .unwrap();
        let question = serde_json::to_value(Question::from(query)).unwrap();
        assert_eq!(
            question,
            json!({ "type": "noul", "instructions": "i", "criteria": { "true": "yes", "false": "no" } })
        );
        let bare = serde_json::to_value(Question::from(Query::Noul { instructions: None, yes: None, no: None }));
        assert_eq!(bare.unwrap(), json!({ "type": "noul" }));
    }

    #[test]
    fn a_choice_meets_its_limits_only_when_every_score_does() {
        let limits = Scores { confidence: 0.8, top: 0.7, margin: 0.5 };
        assert!(limits.meet(limits), "a score at its limit meets it");
        for under in [
            Scores { confidence: 0.79, ..limits },
            Scores { top: 0.69, ..limits },
            Scores { margin: 0.49, ..limits },
            Scores { confidence: f64::NAN, ..limits },
            Scores { confidence: f64::INFINITY, ..limits },
            Scores { top: f64::INFINITY, ..limits },
        ] {
            assert!(!under.meet(limits), "{under:?}");
        }
        let choice = |chosen: &str, probabilities: &[(&str, f64)]| Verdict::Choice {
            choice: chosen.into(),
            confidence: 0.9,
            probabilities: probabilities.iter().map(|(k, p)| (k.to_string(), *p)).collect(),
        };
        let sure = choice("a", &[("a", 0.75), ("b", 0.25), ("c", 0.0)]);
        assert_eq!(sure.choice(), Some(("a", Scores { confidence: 0.9, top: 0.75, margin: 0.5 })));
        let unlisted = choice("d", &[("a", 0.75)]);
        assert_eq!(unlisted.choice(), Some(("d", Scores { confidence: 0.9, top: 0.0, margin: -0.75 })));
        let broken = choice("a", &[("a", 0.75), ("b", f64::NAN)]);
        assert!(!broken.choice().unwrap().1.meet(Scores { confidence: 0.0, top: 0.0, margin: -9.0 }));
        assert_eq!(Verdict::Noul { noul: 1.0 }.choice(), None);
    }

    #[test]
    fn a_box_query_is_not_a_decision() {
        let refused = serde_json::from_value::<Query>(json!({ "type": "box" }));
        assert!(refused.is_err());
        let boxed = Answer::Box {
            bounds: crate::typesafe::BoxCoordinates { top: 0.0, bottom: 1.0, left: 0.0, right: 1.0 },
            confidence: None,
        };
        assert_eq!(Verdict::try_from(boxed).unwrap_err().code(), "bad_response");
    }

    #[test]
    fn the_rubric_is_a_short_version_name() {
        for ok in ["activity-1", "launch.2", "ask_v3"] {
            check_rubric(ok).unwrap();
        }
        let long = "a".repeat(MAX_RUBRIC_CHARS + 1);
        for bad in ["", "Has Spaces", "private question text?", long.as_str()] {
            assert_eq!(check_rubric(bad).unwrap_err().code(), "invalid", "{bad}");
        }
    }
}
