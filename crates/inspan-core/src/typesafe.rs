use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use anyhow::Result;
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::field::invalid;
use crate::upstream::REDACTED;
use crate::upstream::config::sole_reference;

pub const DEFAULT_MODEL: &str = "jev-1.16.0";
pub const DEFAULT_BASE_URL: &str = "https://api.typesafe.ai";
pub const US_BASE_URL: &str = "https://api.us.typesafe.ai";
pub const BASE_URLS: &[&str] = &[DEFAULT_BASE_URL, US_BASE_URL];
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
pub const MAX_TIMEOUT_SECS: u64 = 300;
pub const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_DEPTH: usize = 64;
pub const MAX_CHOICES: usize = 255;
pub const MAX_LEVELS: usize = 10;
pub const MAX_ATTEMPTS: u32 = 4;
pub const NAMESPACE: &str = "typesafe";
pub const SERVICE: &str = "typesafe";
pub const IMAGES_HEADER: &str = "TypeSafe-Danger-Zone-Images";
pub const LONG_CONTEXT_HEADER: &str = "TypeSafe-Danger-Zone-Long-Context";

pub const PATH: &str = "/v1/systemone";
const MAX_NAME_CHARS: usize = 16;
const FIELDS: &[&str] = &["enabled", "sandbox", "reviewDuplicates", "apiKey", "model", "baseUrl", "timeoutSecs"];
pub const SCHEMA_WORDS: &[&str] = &[
    "body",
    "model",
    "state",
    "questions",
    "assets",
    "type",
    "instructions",
    "criteria",
    "true",
    "false",
    "format",
    "data_base64",
];
pub const ERROR_CODES: &[&str] = &[
    "missing",
    "extra_forbidden",
    "string_type",
    "string_too_short",
    "string_too_long",
    "int_type",
    "int_parsing",
    "float_type",
    "float_parsing",
    "bool_type",
    "dict_type",
    "list_type",
    "too_short",
    "too_long",
    "greater_than",
    "greater_than_equal",
    "less_than",
    "less_than_equal",
    "literal_error",
    "union_tag_invalid",
    "union_tag_not_found",
    "model_type",
    "json_invalid",
    "json_type",
    "value_error",
    "finite_number",
    "enum",
];
pub const CHOICE_SLACK: f64 = 0.02;
pub const ROUNDING: f64 = 0.005;
pub const SUM_SLACK: f64 = 0.01;
pub const SCORE_SLACK: f64 = 0.25;
pub const MAX_ANSWER_BYTES: usize = 8 * 1024 * 1024;
pub const FIRST_BACKOFF: Duration = Duration::from_millis(250);
pub const MAX_BACKOFF: Duration = Duration::from_secs(2);
pub const MIN_ATTEMPT: Duration = Duration::from_millis(100);
pub const DETAIL_CHARS: usize = 500;
pub type Gate<'a> = &'a (dyn Fn() -> bool + Sync);
pub const KEY_RULE: &str =
    "must be exactly one ${file:...} or ${env:...} reference, never the key itself or text around a reference";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TypesafeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub sandbox: bool,
    #[serde(default)]
    pub review_duplicates: Vec<String>,
    #[serde(default, deserialize_with = "key_reference")]
    pub api_key: Option<String>,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

impl Default for TypesafeConfig {
    fn default() -> Self {
        TypesafeConfig {
            enabled: false,
            sandbox: false,
            review_duplicates: Vec::new(),
            api_key: None,
            model: default_model(),
            base_url: default_base_url(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

fn default_model() -> String {
    DEFAULT_MODEL.into()
}

fn default_base_url() -> String {
    DEFAULT_BASE_URL.into()
}

fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn key_reference<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match Value::deserialize(d)? {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        _ => Err(serde::de::Error::custom(KEY_RULE)),
    }
}

impl TypesafeConfig {
    pub fn in_sandbox(&self) -> bool {
        self.enabled && self.sandbox
    }

    pub fn validate(&self) -> Result<()> {
        if self.api_key.as_deref().is_some_and(|k| sole_reference(k).is_none()) {
            return Err(invalid("typesafe.apiKey", format!("typesafe.apiKey {KEY_RULE}")));
        }
        if !BASE_URLS.contains(&self.base_url.as_str()) {
            return Err(invalid(
                "typesafe.baseUrl",
                format!("typesafe.baseUrl must be {DEFAULT_BASE_URL} or {US_BASE_URL}"),
            ));
        }
        check_model(&self.model).map_err(|why| invalid("typesafe.model", format!("typesafe.model {why}")))?;
        if let Err(e) = crate::config::check_repo_list("typesafe.reviewDuplicates", &self.review_duplicates, false) {
            let field = crate::field::of(&e).to_string();
            return Err(invalid(field.clone(), format!("{field} must be an owner/name repository, listed once")));
        }
        if !(1..=MAX_TIMEOUT_SECS).contains(&self.timeout_secs) {
            return Err(invalid(
                "typesafe.timeoutSecs",
                format!("typesafe.timeoutSecs must be from 1 to {MAX_TIMEOUT_SECS}, got {}", self.timeout_secs),
            ));
        }
        Ok(())
    }
}

pub fn check_model(model: &str) -> Result<(), String> {
    let ok = model.split_once('-').is_some_and(|(family, rest)| {
        let family_ok = family.len() <= MAX_NAME_CHARS
            && family.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
            && family.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        let alias = !rest.is_empty() && rest.len() <= MAX_NAME_CHARS && rest.bytes().all(|b| b.is_ascii_lowercase());
        family_ok && (is_version(rest) || alias)
    });
    if ok {
        Ok(())
    } else {
        Err(format!(
            "must be a TypeSafe model ID, a versioned one such as {DEFAULT_MODEL} or an alias such as jev-latest"
        ))
    }
}

pub fn is_version(raw: &str) -> bool {
    let parts: Vec<&str> = raw.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

pub fn family(model: &str) -> &str {
    model.split_once('-').map_or(model, |(family, _)| family)
}

/// Serde's type errors quote the value, so the section's field types are checked first with messages that do not.
pub fn check_section(section: &Map<String, Value>) -> Result<()> {
    for (name, value) in section {
        let (fits, expected) = match name.as_str() {
            "enabled" | "sandbox" => (value.is_boolean(), "true or false"),
            "reviewDuplicates" => {
                (value.as_array().is_some_and(|a| a.iter().all(Value::is_string)), "a list of owner/name repositories")
            }
            "apiKey" => (value.is_null() || value.is_string(), KEY_RULE),
            "model" => (value.is_string(), "a TypeSafe model ID"),
            "baseUrl" => (value.is_string(), "a TypeSafe API URL"),
            "timeoutSecs" => (value.is_u64(), "a whole number of seconds"),
            _ => {
                let known = FIELDS.join(", ");
                return Err(invalid(
                    "typesafe",
                    format!("typesafe holds a field that is not a TypeSafe setting: use {known}"),
                ));
            }
        };
        if !fits {
            let rule = if name == "apiKey" { expected.to_string() } else { format!("must be {expected}") };
            return Err(invalid(format!("typesafe.{name}"), format!("typesafe.{name} {rule}")));
        }
    }
    Ok(())
}

/// A settings view shows the config file as written, so it masks every TypeSafe value that would fail validation.
pub fn mask_key(mut file: Value) -> Value {
    match file.get_mut("typesafe") {
        Some(Value::Object(section)) => {
            let unknown = section.keys().any(|name| !FIELDS.contains(&name.as_str()));
            section.retain(|name, _| FIELDS.contains(&name.as_str()));
            for (name, value) in section.iter_mut() {
                if !value.is_null() && !shown(name, value) {
                    *value = Value::String(REDACTED.into());
                }
            }
            if unknown {
                section.insert(REDACTED.into(), Value::String(REDACTED.into()));
            }
        }
        Some(Value::Null) | None => {}
        Some(other) => *other = Value::String(REDACTED.into()),
    }
    file
}

fn shown(name: &str, value: &Value) -> bool {
    match name {
        "enabled" | "sandbox" => value.is_boolean(),
        "reviewDuplicates" => value.as_array().is_some_and(|a| {
            let repos: Option<Vec<String>> = a.iter().map(|r| r.as_str().map(str::to_string)).collect();
            repos.is_some_and(|r| crate::config::check_repo_list("typesafe.reviewDuplicates", &r, false).is_ok())
        }),
        "apiKey" => value.as_str().is_some_and(|k| sole_reference(k).is_some()),
        "model" => value.as_str().is_some_and(|m| check_model(m).is_ok()),
        "baseUrl" => value.as_str().is_some_and(|u| BASE_URLS.contains(&u)),
        "timeoutSecs" => value.as_u64().is_some_and(|t| (1..=MAX_TIMEOUT_SECS).contains(&t)),
        _ => false,
    }
}

/// A JSON object keeps the last of two equal names, so a typed-in key could hide behind a later reference.
pub fn repeated_field(text: &str) -> Option<String> {
    let mut found = None;
    let _ = serde_json::Deserializer::from_str(text).deserialize_any(TopLevel(&mut found));
    found
}

/// A Settings save carries the config under `file`, where a repeated field would be dropped the same way.
pub fn repeated_in_settings(text: &str) -> Option<String> {
    let mut found = None;
    let _ = serde_json::Deserializer::from_str(text).deserialize_any(SettingsSave(&mut found));
    found
}

struct SettingsSave<'a>(&'a mut Option<String>);

impl<'de> Visitor<'de> for SettingsSave<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a settings save")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(name) = map.next_key::<String>()? {
            if name == "file" {
                map.next_value_seed(SavedFile(&mut *self.0))?;
                if self.0.is_some() {
                    return Ok(());
                }
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(())
    }
}

struct SavedFile<'a>(&'a mut Option<String>);

impl<'de> DeserializeSeed<'de> for SavedFile<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(TopLevel(self.0))
    }
}

struct TopLevel<'a>(&'a mut Option<String>);

impl<'de> Visitor<'de> for TopLevel<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a config object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = false;
        while let Some(name) = map.next_key::<String>()? {
            if name != "typesafe" {
                map.next_value::<IgnoredAny>()?;
            } else if std::mem::replace(&mut seen, true) {
                *self.0 = Some("typesafe".into());
                return Ok(());
            } else {
                map.next_value_seed(Section(&mut *self.0))?;
                if self.0.is_some() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

struct Section<'a>(&'a mut Option<String>);

impl<'de> DeserializeSeed<'de> for Section<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Section<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = BTreeSet::new();
        while let Some(name) = map.next_key::<String>()? {
            map.next_value::<IgnoredAny>()?;
            if !seen.insert(name.clone()) {
                let known = FIELDS.contains(&name.as_str());
                *self.0 = Some(if known { format!("typesafe.{name}") } else { "typesafe".into() });
                return Ok(());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Question {
    Noul {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        criteria: Option<NoulCriteria>,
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
    Box {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<Value>,
    },
}

impl Question {
    pub fn kind(&self) -> &'static str {
        match self {
            Question::Noul { .. } => "noul",
            Question::Choice { .. } => "choice",
            Question::Score { .. } => "score",
            Question::Box { .. } => "box",
        }
    }

    pub fn instructions(&self) -> Option<&Value> {
        match self {
            Question::Noul { instructions, .. }
            | Question::Choice { instructions, .. }
            | Question::Score { instructions, .. }
            | Question::Box { instructions } => instructions.as_ref(),
        }
    }

    pub fn texts(&self) -> Vec<&Value> {
        let mut texts: Vec<&Value> = self.instructions().into_iter().collect();
        match self {
            Question::Noul { criteria: Some(c), .. } => texts.extend([&c.yes, &c.no].into_iter().flatten()),
            Question::Choice { criteria, .. } => texts.extend(criteria.values()),
            Question::Score { criteria, .. } => texts.extend(criteria),
            Question::Noul { criteria: None, .. } | Question::Box { .. } => {}
        }
        texts
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NoulCriteria {
    #[serde(rename = "true", default, skip_serializing_if = "Option::is_none")]
    pub yes: Option<Value>,
    #[serde(rename = "false", default, skip_serializing_if = "Option::is_none")]
    pub no: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpg,
    Jpeg,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub format: ImageFormat,
    pub data_base64: String,
}

impl std::fmt::Debug for Asset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asset").field("format", &self.format).field("bytes", &self.data_base64.len()).finish()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SystemOneRequest {
    pub model: String,
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub assets: BTreeMap<String, Asset>,
}

/// One question set for TypeSafe. Without `images`, a request carrying assets or a box question is refused
/// before it is sent, and inspan sends neither danger-zone header unless its flag is set.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
    pub assets: BTreeMap<String, Asset>,
    pub model: Option<String>,
    pub deadline: Option<Duration>,
    pub images: bool,
    pub long_context: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SystemOneResponse {
    pub model: String,
    pub answers: BTreeMap<String, Answer>,
    pub usage: Usage,
    #[serde(skip)]
    pub attempt_seq: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Answer {
    Noul {
        noul: f64,
    },
    Choice {
        choice: String,
        confidence: f64,
        probabilities: BTreeMap<String, f64>,
    },
    Score {
        score: f64,
        confidence: f64,
        legend: BTreeMap<String, Value>,
        probabilities: BTreeMap<String, f64>,
    },
    Box {
        #[serde(rename = "box")]
        bounds: BoxCoordinates,
        confidence: Option<f64>,
    },
}

impl Answer {
    pub fn kind(&self) -> &'static str {
        match self {
            Answer::Noul { .. } => "noul",
            Answer::Choice { .. } => "choice",
            Answer::Score { .. } => "score",
            Answer::Box { .. } => "box",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoxCoordinates {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypesafeError {
    Disabled,
    NoKey { reason: String },
    Unauthorized,
    InsufficientCredits,
    RateLimited { retry_after: Option<Duration> },
    Overloaded,
    Invalid { detail: String },
    TooLarge,
    Timeout,
    Transport { detail: String },
    Status { status: u16 },
    BadResponse { detail: String },
}

impl TypesafeError {
    pub fn code(&self) -> &'static str {
        match self {
            TypesafeError::Disabled => "disabled",
            TypesafeError::NoKey { .. } => "no_key",
            TypesafeError::Unauthorized => "unauthorized",
            TypesafeError::InsufficientCredits => "insufficient_credits",
            TypesafeError::RateLimited { .. } => "rate_limited",
            TypesafeError::Overloaded => "overloaded",
            TypesafeError::Invalid { .. } => "invalid",
            TypesafeError::TooLarge => "too_large",
            TypesafeError::Timeout => "timeout",
            TypesafeError::Transport { .. } => "transport",
            TypesafeError::Status { .. } => "status",
            TypesafeError::BadResponse { .. } => "bad_response",
        }
    }
}

impl std::fmt::Display for TypesafeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TypesafeError::Disabled => f.write_str("TypeSafe is not enabled (typesafe.enabled is false)"),
            TypesafeError::NoKey { reason } => write!(f, "the TypeSafe API key is unavailable: {reason}"),
            TypesafeError::Unauthorized => f.write_str("TypeSafe refused the API key (HTTP 401)"),
            TypesafeError::InsufficientCredits => f.write_str("the TypeSafe account is out of credits (HTTP 402)"),
            TypesafeError::RateLimited { retry_after: Some(wait) } => {
                write!(f, "TypeSafe rate-limited the request (HTTP 429); retry after {}s", wait.as_secs_f64().ceil())
            }
            TypesafeError::RateLimited { retry_after: None } => {
                f.write_str("TypeSafe rate-limited the request (HTTP 429)")
            }
            TypesafeError::Overloaded => f.write_str("TypeSafe is overloaded (HTTP 529)"),
            TypesafeError::Invalid { detail } => write!(f, "TypeSafe request is invalid: {detail}"),
            TypesafeError::TooLarge => {
                write!(f, "the TypeSafe request is larger than {} MiB", MAX_BODY_BYTES / (1024 * 1024))
            }
            TypesafeError::Timeout => f.write_str("TypeSafe did not answer within the deadline"),
            TypesafeError::Transport { detail } => write!(f, "could not reach TypeSafe: {detail}"),
            TypesafeError::Status { status } => write!(f, "TypeSafe answered with unexpected HTTP {status}"),
            TypesafeError::BadResponse { detail } => write!(f, "TypeSafe's answer is not valid: {detail}"),
        }
    }
}

impl std::error::Error for TypesafeError {}
