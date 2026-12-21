pub use inspan_core::decide::*;

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;

use crate::t3::BoxFut;
use crate::typesafe::{Ask, Question, TypesafeConfig};
use crate::unridden_run::WorkerUse;
use crate::usage::DecisionKey;
use crate::wf::Wf;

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
    activity: bool,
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
                .typesafe_call_gated(self.config.clone(), ask, Some(&rubric), self.activity, self.gate)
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
    gate: Option<crate::typesafe::Gate<'w>>,
}

impl Decider for Unridden<'_> {
    fn provider(&self) -> DecisionProvider {
        DecisionProvider::Unridden
    }

    fn decide(&self, ask: Decide) -> BoxFut<'_, Result<Decision, DecideError>> {
        let usage = WorkerUse::Decision(ask.questions);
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::typesafe::Answer;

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

impl Wf {
    fn decider_for<'a>(
        &'a self,
        config: &crate::config::Config,
        activity: bool,
        model: Option<String>,
        gate: Option<crate::typesafe::Gate<'a>>,
    ) -> Box<dyn Decider + 'a> {
        match config.decision_provider() {
            DecisionProvider::Off => Box::new(Off),
            DecisionProvider::Typesafe => {
                Box::new(Typesafe { wf: self, config: config.typesafe.clone(), activity, model, gate })
            }
            DecisionProvider::Unridden => Box::new(Unridden { wf: self, gate }),
        }
    }

    /// Asks the provider the running config selects at the time of the call, with no T3 call.
    pub async fn decide(&self, ask: Decide) -> Result<Decision, DecideError> {
        let config = self.config();
        check_rubric(&ask.rubric)?;
        self.decider_for(&config, false, None, None).decide(ask).await
    }

    /// Asks the provider a caller's config snapshot selects, so the caller's opt-in check and the provider it
    /// reaches read the same configuration.
    pub(crate) async fn decide_in(&self, config: &crate::config::Config, ask: Decide) -> Result<Decision, DecideError> {
        check_rubric(&ask.rubric)?;
        self.decider_for(config, false, None, None).decide(ask).await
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
        self.decider_for(config, fixed == FixedRubric::Activity, model, None)
            .decide_fixed(fixed, state, rubric.into(), deadline)
            .await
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
        self.decider_for(config, true, model, gate)
            .decide_fixed(FixedRubric::Wait, excerpt, crate::wait_label::RUBRIC.into(), deadline)
            .await
    }
}
