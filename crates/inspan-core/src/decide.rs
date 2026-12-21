use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::typesafe::{Answer, NoulCriteria, Question, TypesafeConfig, TypesafeError};
use crate::unridden_config::UnriddenRunConfig;
use crate::usage::DecisionKey;

pub const MAX_RUBRIC_CHARS: usize = 64;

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
/// `activity`, `replies`, `ask` and `launch` are separate default-off opt-ins: labeling current activity from
/// progress notes, checking ambiguous board card replies before they resolve a card or relaunch a ticket,
/// answering common read-only Ask questions from board data with no thread, and suggesting a Launch line's
/// project before the shared resolver thread.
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
    pub attempt_seq: i64,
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
