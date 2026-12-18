use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::clock::iso;
use crate::field::invalid;
use crate::upstream::config::{resolve_reference, sole_reference};
use crate::upstream::{REDACTED, Secret};
use crate::usage::ApiCall;
use crate::wf::Wf;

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
pub const SERVICE: &str = "typesafe";
pub const IMAGES_HEADER: &str = "TypeSafe-Danger-Zone-Images";
pub const LONG_CONTEXT_HEADER: &str = "TypeSafe-Danger-Zone-Long-Context";

const PATH: &str = "/v1/systemone";
const MAX_NAME_CHARS: usize = 16;
const FIELDS: &[&str] = &["enabled", "sandbox", "reviewDuplicates", "apiKey", "model", "baseUrl", "timeoutSecs"];
const SCHEMA_WORDS: &[&str] = &[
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
const ERROR_CODES: &[&str] = &[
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
const CHOICE_SLACK: f64 = 0.02;
const ROUNDING: f64 = 0.005;
const SUM_SLACK: f64 = 0.01;
const SCORE_SLACK: f64 = 0.25;
const MAX_ANSWER_BYTES: usize = 8 * 1024 * 1024;
const FIRST_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_secs(2);
const MIN_ATTEMPT: Duration = Duration::from_millis(100);
const DETAIL_CHARS: usize = 500;
pub(crate) type Gate<'a> = &'a (dyn Fn() -> bool + Sync);
pub(crate) const KEY_RULE: &str =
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

fn check_model(model: &str) -> Result<(), String> {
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

fn is_version(raw: &str) -> bool {
    let parts: Vec<&str> = raw.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn family(model: &str) -> &str {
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

    fn instructions(&self) -> Option<&Value> {
        match self {
            Question::Noul { instructions, .. }
            | Question::Choice { instructions, .. }
            | Question::Score { instructions, .. }
            | Question::Box { instructions } => instructions.as_ref(),
        }
    }

    fn texts(&self) -> Vec<&Value> {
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
    pub(crate) attempt_seq: i64,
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

fn invalid_request(detail: impl Into<String>) -> TypesafeError {
    TypesafeError::Invalid { detail: detail.into() }
}

fn bad(detail: impl Into<String>) -> TypesafeError {
    TypesafeError::BadResponse { detail: detail.into() }
}

/// What one call did, for the privacy-safe log line and the usage record.
#[derive(Debug)]
pub struct Call {
    pub result: Result<SystemOneResponse, TypesafeError>,
    pub model: String,
    pub kinds: String,
    pub bytes: usize,
    pub status: Option<u16>,
    pub attempts: u32,
    pub latency: Duration,
    pub usage: Option<Usage>,
}

impl Call {
    pub fn sent(&self) -> bool {
        self.attempts > 0
    }

    pub fn outcome(&self) -> &'static str {
        match &self.result {
            Ok(_) => "ok",
            Err(e) => e.code(),
        }
    }
}

pub struct Client {
    http: reqwest::Client,
    #[cfg(any(test, feature = "test-faults"))]
    endpoint: Option<String>,
    #[cfg(any(test, feature = "test-faults"))]
    asked: std::sync::atomic::AtomicUsize,
}

impl Default for Client {
    fn default() -> Self {
        Client::new()
    }
}

impl Client {
    pub fn new() -> Client {
        let http = builder().https_only(true).build().expect("the TypeSafe HTTP client builds");
        Client {
            http,
            #[cfg(any(test, feature = "test-faults"))]
            endpoint: None,
            #[cfg(any(test, feature = "test-faults"))]
            asked: Default::default(),
        }
    }

    /// Sends every request to `base` in place of the configured host, so tests can answer with a local server.
    #[cfg(any(test, feature = "test-faults"))]
    pub fn with_endpoint(base: &str) -> Client {
        let http = builder().build().expect("the TypeSafe HTTP client builds");
        Client { http, endpoint: Some(base.trim_end_matches('/').to_string()), asked: Default::default() }
    }

    /// How many calls reached this client, sent or not. Only this client reads the key for a call.
    #[cfg(any(test, feature = "test-faults"))]
    pub fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn url(&self, config: &TypesafeConfig) -> Result<String, TypesafeError> {
        #[cfg(any(test, feature = "test-faults"))]
        if let Some(base) = &self.endpoint {
            return Ok(format!("{base}{PATH}"));
        }
        if BASE_URLS.contains(&config.base_url.as_str()) {
            Ok(format!("{}{PATH}", config.base_url))
        } else {
            Err(invalid_request(format!("typesafe.baseUrl must be {DEFAULT_BASE_URL} or {US_BASE_URL}")))
        }
    }

    pub async fn ask(&self, config: &TypesafeConfig, ask: &Ask) -> Call {
        self.ask_with(config, ask, None, None).await
    }

    async fn ask_with(
        &self,
        config: &TypesafeConfig,
        ask: &Ask,
        activity: Option<&Wf>,
        gate: Option<Gate<'_>>,
    ) -> Call {
        #[cfg(any(test, feature = "test-faults"))]
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let started = Instant::now();
        let model = ask.model.clone().unwrap_or_else(|| config.model.clone());
        let mut progress = Progress::default();
        let result = if config.enabled {
            self.send(config, ask, &model, started, &mut progress, activity, gate).await
        } else {
            Err(TypesafeError::Disabled)
        };
        let model = match &result {
            Ok(answer) => answer.model.clone(),
            Err(_) if check_model(&model).is_ok() => model,
            Err(_) => REDACTED.into(),
        };
        let call = Call {
            model,
            kinds: kinds(&ask.questions),
            bytes: progress.bytes,
            status: progress.status,
            attempts: progress.attempts,
            latency: started.elapsed(),
            usage: progress.usage,
            result,
        };
        if config.enabled {
            tracing::info!(
                model = %call.model,
                kinds = %call.kinds,
                bytes = call.bytes,
                status = call.status.unwrap_or(0),
                attempts = call.attempts,
                latency_ms = call.latency.as_millis() as u64,
                outcome = call.outcome(),
                "typesafe call"
            );
        }
        call
    }

    #[allow(clippy::too_many_arguments)]
    async fn send(
        &self,
        config: &TypesafeConfig,
        ask: &Ask,
        model: &str,
        started: Instant,
        progress: &mut Progress,
        activity: Option<&Wf>,
        gate: Option<Gate<'_>>,
    ) -> Result<SystemOneResponse, TypesafeError> {
        let deadline = started + budget(config, ask);
        let url = self.url(config)?;
        let mut prepared = {
            let (ask, config, model) = (ask.clone(), config.clone(), model.to_string());
            tokio::task::spawn_blocking(move || prepare(&ask, &config, &model, deadline))
        };
        let (bytes, prepared) =
            match tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), &mut prepared).await {
                Err(_) => {
                    prepared.abort();
                    return Err(TypesafeError::Timeout);
                }
                Ok(joined) => joined.map_err(|_| invalid_request("the request could not be prepared"))?,
            };
        progress.bytes = bytes;
        let (request, body, key) = prepared?;
        let mut failures = 0u32;
        loop {
            let (attempt_seq, mut permit) = match activity {
                Some(wf) => {
                    let (seq, guard) = tokio::time::timeout_at(deadline.into(), wf.activity_attempt(config))
                        .await
                        .map_err(|_| TypesafeError::Timeout)??;
                    (seq, Some(guard))
                }
                None => (0, None),
            };
            if gate.is_some_and(|still_allowed| !still_allowed()) {
                return Err(TypesafeError::Disabled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(TypesafeError::Timeout);
            }
            progress.attempts += 1;
            let mut attempt = std::pin::pin!(self.attempt(&url, &key, &body, ask));
            let dispatch = std::future::poll_fn(|cx| {
                let result = attempt.as_mut().poll(cx);
                drop(permit.take());
                result
            });
            let response = match tokio::time::timeout(remaining, dispatch).await {
                Err(_) => return Err(TypesafeError::Timeout),
                Ok(reply) => reply?,
            };
            let status = response.status().as_u16();
            progress.status = Some(status);
            let waited = retry_after(response.headers());
            let left = || deadline.saturating_duration_since(Instant::now());
            let retry = match status {
                200 => {
                    let key = key.clone();
                    let checked = async move {
                        let bytes = read(response).await?;
                        let check = move || {
                            let mut usage = None;
                            let result = validate(&bytes, &request, &mut usage).and_then(|mut answer| {
                                if repeats(&answer, key.expose()) {
                                    Err(bad("the answer repeats the API key"))
                                } else {
                                    answer.attempt_seq = attempt_seq;
                                    Ok(answer)
                                }
                            });
                            (result, usage)
                        };
                        tokio::task::spawn_blocking(check).await.map_err(|_| bad("the answer could not be checked"))
                    };
                    return match tokio::time::timeout(left(), checked).await {
                        Err(_) => Err(TypesafeError::Timeout),
                        Ok(Err(e)) => Err(e),
                        Ok(Ok((result, usage))) => {
                            progress.usage = usage;
                            result
                        }
                    };
                }
                422 => {
                    let read = tokio::time::timeout(left(), read(response)).await;
                    let bytes = read.ok().and_then(Result::ok).unwrap_or_default();
                    let names: Vec<&str> = request.questions.keys().map(String::as_str).collect();
                    return Err(invalid_request(error_detail(status, &bytes, &names)));
                }
                400 | 415 => return Err(invalid_request(error_detail(status, &[], &[]))),
                401 => return Err(TypesafeError::Unauthorized),
                402 => return Err(TypesafeError::InsufficientCredits),
                413 => return Err(TypesafeError::TooLarge),
                429 => TypesafeError::RateLimited { retry_after: waited },
                529 => TypesafeError::Overloaded,
                _ => return Err(TypesafeError::Status { status }),
            };
            drop(response);
            failures += 1;
            let wait = waited.unwrap_or_else(|| backoff(failures));
            if failures >= MAX_ATTEMPTS || wait.saturating_add(MIN_ATTEMPT) > left() {
                return Err(retry);
            }
            tokio::time::sleep(wait).await;
        }
    }

    async fn attempt(
        &self,
        url: &str,
        key: &Secret,
        body: &[u8],
        ask: &Ask,
    ) -> Result<reqwest::Response, TypesafeError> {
        let mut request = self
            .http
            .post(url)
            .bearer_auth(key.expose())
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .body(body.to_vec());
        if ask.images {
            request = request.header(IMAGES_HEADER, "true");
        }
        if ask.long_context {
            request = request.header(LONG_CONTEXT_HEADER, "true");
        }
        request.send().await.map_err(|e| transport(&e))
    }
}

async fn read(mut response: reqwest::Response) -> Result<Vec<u8>, TypesafeError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| transport(&e))? {
        if bytes.len() + chunk.len() > MAX_ANSWER_BYTES {
            return Err(bad(format!("the answer is larger than {} MiB", MAX_ANSWER_BYTES / (1024 * 1024))));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

type Prepared = Result<(SystemOneRequest, Vec<u8>, Secret), TypesafeError>;

fn prepare(ask: &Ask, config: &TypesafeConfig, model: &str, deadline: Instant) -> (usize, Prepared) {
    let request = match build(ask, model) {
        Ok(request) => request,
        Err(e) => return (0, Err(e)),
    };
    let Ok(body) = serde_json::to_vec(&request) else {
        return (0, Err(invalid_request("the request is not valid JSON")));
    };
    let bytes = body.len();
    if bytes > MAX_BODY_BYTES {
        return (bytes, Err(TypesafeError::TooLarge));
    }
    if Instant::now() >= deadline {
        return (bytes, Err(TypesafeError::Timeout));
    }
    (bytes, api_key(config).map(|key| (request, body, key)))
}

fn budget(config: &TypesafeConfig, ask: &Ask) -> Duration {
    Duration::from_secs(config.timeout_secs).min(ask.deadline.unwrap_or(Duration::MAX))
}

#[derive(Default)]
struct Progress {
    bytes: usize,
    status: Option<u16>,
    attempts: u32,
    usage: Option<Usage>,
}

fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(concat!("inspan/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
}

fn transport(e: &reqwest::Error) -> TypesafeError {
    if e.is_timeout() {
        return TypesafeError::Timeout;
    }
    let detail = if e.is_connect() {
        "the connection failed"
    } else if e.is_body() || e.is_decode() {
        "the answer broke off"
    } else {
        "the request failed"
    };
    TypesafeError::Transport { detail: detail.into() }
}

fn api_key(config: &TypesafeConfig) -> Result<Secret, TypesafeError> {
    read_key(config.api_key.as_deref())
}

/// Resolves a key reference fresh, the way every call does.
pub(crate) fn read_key(raw: Option<&str>) -> Result<Secret, TypesafeError> {
    let no_key = |reason: String| TypesafeError::NoKey { reason };
    let raw = raw.ok_or_else(|| no_key("typesafe.apiKey is not set".into()))?;
    let reference = sole_reference(raw).ok_or_else(|| no_key(format!("typesafe.apiKey {KEY_RULE}")))?;
    let secret = resolve_reference(&reference).map_err(|why| no_key(format!("typesafe.apiKey: {why}")))?;
    let key = secret.expose().trim();
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(no_key("typesafe.apiKey holds characters an HTTP header cannot carry".into()));
    }
    Ok(Secret::new(key.to_string()))
}

fn repeats(answer: &SystemOneResponse, key: &str) -> bool {
    let Ok(value) = serde_json::to_value(answer) else { return true };
    let mut stack = vec![&value];
    while let Some(value) = stack.pop() {
        match value {
            Value::String(s) if s.contains(key) => return true,
            Value::Array(items) => stack.extend(items),
            Value::Object(map) => {
                if map.keys().any(|k| k.contains(key)) {
                    return true;
                }
                stack.extend(map.values());
            }
            _ => {}
        }
    }
    false
}

fn kinds(questions: &BTreeMap<String, Question>) -> String {
    let kinds: BTreeSet<&str> = questions.values().map(Question::kind).collect();
    kinds.into_iter().collect::<Vec<_>>().join(",")
}

fn backoff(failures: u32) -> Duration {
    FIRST_BACKOFF.saturating_mul(1 << failures.saturating_sub(1).min(16)).min(MAX_BACKOFF)
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let raw = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = raw.parse::<f64>() {
        return (secs.is_finite() && secs >= 0.0).then(|| Duration::from_secs_f64(secs.min(1e9)));
    }
    static HTTP_DATE: jiff::fmt::rfc2822::DateTimeParser = jiff::fmt::rfc2822::DateTimeParser::new();
    let at = HTTP_DATE.parse_timestamp(raw).ok()?;
    Some(Duration::try_from(at.duration_since(jiff::Timestamp::now())).unwrap_or(Duration::ZERO))
}

pub(crate) fn build(ask: &Ask, model: &str) -> Result<SystemOneRequest, TypesafeError> {
    check_model(model).map_err(|why| invalid_request(format!("model {why}")))?;
    if ask.questions.is_empty() {
        return Err(invalid_request("a request needs at least one question"));
    }
    if !matches!(ask.state, Value::String(_) | Value::Object(_) | Value::Array(_)) {
        return Err(invalid_request("state must be a string, an object or an array"));
    }
    if too_deep([&ask.state], 0) {
        return Err(invalid_request(format!("state nests more than {MAX_DEPTH} levels of objects and arrays")));
    }
    for (i, question) in ask.questions.values().enumerate() {
        check_question(question, ask.images)
            .map_err(|why| invalid_request(format!("question #{} ({}): {why}", i + 1, question.kind())))?;
    }
    if !ask.assets.is_empty() && !ask.images {
        return Err(invalid_request("assets are images, which need the images flag"));
    }
    if ask.assets.is_empty() && ask.questions.values().any(|q| matches!(q, Question::Box { .. })) {
        return Err(invalid_request("a box question reads an image, so the request needs one in assets"));
    }
    if ask.assets.keys().any(|name| name.trim().is_empty()) {
        return Err(invalid_request("an asset name must not be blank"));
    }
    let texts: Vec<&Value> =
        std::iter::once(&ask.state).chain(ask.questions.values().flat_map(Question::texts)).collect();
    if let Some(i) = ask.assets.keys().position(|name| !mentions(&texts, name)) {
        return Err(invalid_request(format!("asset #{} is not named in the state, instructions or criteria", i + 1)));
    }
    Ok(SystemOneRequest {
        model: model.to_string(),
        state: ask.state.clone(),
        questions: ask.questions.clone(),
        assets: ask.assets.clone(),
    })
}

fn check_question(question: &Question, images: bool) -> Result<(), String> {
    if let Some(instructions) = question.instructions() {
        content("instructions", instructions, false)?;
        if too_deep([instructions], 0) {
            return Err(format!("instructions nest more than {MAX_DEPTH} levels"));
        }
    }
    let deep = |values: Vec<&Value>| {
        if too_deep(values, 1) { Err(format!("criteria nest more than {MAX_DEPTH} levels")) } else { Ok(()) }
    };
    match question {
        Question::Noul { criteria: Some(c), .. } => {
            let sides: Vec<&Value> = [&c.yes, &c.no].into_iter().flatten().collect();
            for side in &sides {
                content("criteria", side, true)?;
            }
            deep(sides)
        }
        Question::Noul { criteria: None, .. } => Ok(()),
        Question::Choice { criteria, .. } => {
            if !(1..=MAX_CHOICES).contains(&criteria.len()) {
                return Err(format!("criteria must name 1 to {MAX_CHOICES} choices, got {}", criteria.len()));
            }
            for value in criteria.values() {
                content("criteria", value, true)?;
            }
            deep(criteria.values().collect())
        }
        Question::Score { criteria, .. } => {
            if !(1..=MAX_LEVELS).contains(&criteria.len()) {
                return Err(format!("criteria must list 1 to {MAX_LEVELS} levels, got {}", criteria.len()));
            }
            for value in criteria {
                content("criteria", value, false)?;
            }
            deep(criteria.iter().collect())
        }
        Question::Box { .. } if !images => Err("a box question reads an image, which needs the images flag".into()),
        Question::Box { .. } => Ok(()),
    }
}

fn mentions(roots: &[&Value], name: &str) -> bool {
    let mut stack: Vec<&Value> = roots.to_vec();
    while let Some(value) = stack.pop() {
        match value {
            Value::String(s) if s.contains(name) => return true,
            Value::Array(items) => stack.extend(items),
            Value::Object(map) => stack.extend(map.values()),
            _ => {}
        }
    }
    false
}

fn content(what: &str, value: &Value, null_ok: bool) -> Result<(), String> {
    match value {
        Value::String(_) | Value::Object(_) | Value::Array(_) => Ok(()),
        Value::Null if null_ok => Ok(()),
        _ => Err(format!("{what} must be strings, objects or arrays")),
    }
}

fn too_deep<'a>(roots: impl IntoIterator<Item = &'a Value>, above: usize) -> bool {
    let mut stack: Vec<(&Value, usize)> = roots.into_iter().map(|v| (v, above)).collect();
    while let Some((value, above)) = stack.pop() {
        let level = above + 1;
        match value {
            Value::Array(_) | Value::Object(_) if level > MAX_DEPTH => return true,
            Value::Array(items) => stack.extend(items.iter().map(|v| (v, level))),
            Value::Object(map) => stack.extend(map.values().map(|v| (v, level))),
            _ => {}
        }
    }
    false
}

#[derive(Deserialize)]
struct Wire {
    model: String,
    answers: Map<String, Value>,
    usage: Usage,
}

#[derive(Deserialize)]
struct Billed {
    usage: Usage,
}

pub(crate) fn is_versioned(model: &str) -> bool {
    model.split_once('-').is_some_and(|(_, version)| is_version(version))
}

fn validate(
    bytes: &[u8],
    request: &SystemOneRequest,
    usage: &mut Option<Usage>,
) -> Result<SystemOneResponse, TypesafeError> {
    let wire: Wire = match serde_json::from_slice(bytes) {
        Ok(wire) => wire,
        Err(_) => {
            *usage = serde_json::from_slice::<Billed>(bytes).ok().map(|billed| billed.usage);
            return Err(bad("the answer is not a System One response"));
        }
    };
    *usage = Some(wire.usage);
    if is_versioned(&request.model) {
        if wire.model != request.model {
            return Err(bad(format!("{} was pinned, but another model answered", request.model)));
        }
    } else if !is_versioned(&wire.model) || family(&wire.model) != family(&request.model) {
        return Err(bad(format!("the answer names no versioned {} model", family(&request.model))));
    }
    let asked = request.questions.len();
    let extra = wire.answers.keys().filter(|name| !request.questions.contains_key(*name)).count();
    if extra > 0 {
        return Err(bad(format!("the answer holds {extra} answers to questions that were not asked")));
    }
    let mut answers = BTreeMap::new();
    for (i, (name, question)) in request.questions.iter().enumerate() {
        let at = format!("question #{} ({})", i + 1, question.kind());
        let raw = wire.answers.get(name).ok_or_else(|| bad(format!("{at} has no answer of the {asked} asked")))?;
        let answer: Answer =
            serde_json::from_value(raw.clone()).map_err(|_| bad(format!("{at} has an answer of the wrong shape")))?;
        check_answer(question, &answer).map_err(|why| bad(format!("{at}: {why}")))?;
        answers.insert(name.clone(), answer);
    }
    Ok(SystemOneResponse { model: wire.model, answers, usage: wire.usage, attempt_seq: 0 })
}

fn unit(what: &str, value: f64) -> Result<(), String> {
    if (0.0..=1.0).contains(&value) { Ok(()) } else { Err(format!("{what} {value} is outside 0 to 1")) }
}

fn probabilities(found: &BTreeMap<String, f64>, expected: &BTreeSet<String>) -> Result<(), String> {
    if found.keys().cloned().collect::<BTreeSet<_>>() != *expected {
        return Err("its probabilities do not name exactly the question's options".into());
    }
    found.values().try_for_each(|p| unit("a probability", *p))?;
    let lowest: f64 = found.values().map(|p| (p - ROUNDING).max(0.0)).sum();
    let highest: f64 = found.values().map(|p| (p + ROUNDING).min(1.0)).sum();
    if lowest > 1.0 + SUM_SLACK || highest < 1.0 - SUM_SLACK {
        return Err("its probabilities do not sum to 1".into());
    }
    Ok(())
}

fn check_answer(question: &Question, answer: &Answer) -> Result<(), String> {
    match (question, answer) {
        (Question::Noul { .. }, Answer::Noul { noul }) => unit("noul", *noul),
        (Question::Choice { criteria, .. }, Answer::Choice { choice, confidence, probabilities: p }) => {
            if !criteria.contains_key(choice) {
                return Err("it picks a choice the question did not offer".into());
            }
            unit("confidence", *confidence)?;
            probabilities(p, &criteria.keys().cloned().collect())?;
            let top = p.values().copied().fold(0.0, f64::max);
            if top == 0.0 || p[choice] + CHOICE_SLACK < top {
                return Err("its choice is not the option with the highest probability".into());
            }
            Ok(())
        }
        (Question::Score { criteria, .. }, Answer::Score { score, confidence, legend, probabilities: p }) => {
            let top = (criteria.len() - 1) as f64;
            if !(0.0..=top).contains(score) {
                return Err(format!("score {score} is outside 0 to {top}"));
            }
            unit("confidence", *confidence)?;
            let levels: BTreeSet<String> = (0..criteria.len()).map(|i| i.to_string()).collect();
            if legend.keys().cloned().collect::<BTreeSet<_>>() != levels {
                return Err("its legend does not name exactly the question's levels".into());
            }
            probabilities(p, &levels)?;
            let mean: f64 = p.iter().map(|(level, q)| level.parse::<f64>().unwrap_or(0.0) * q).sum();
            if (score - mean).abs() > SCORE_SLACK {
                return Err("its score is not the probability-weighted mean of its levels".into());
            }
            Ok(())
        }
        (Question::Box { .. }, Answer::Box { bounds, confidence }) => {
            let BoxCoordinates { top, bottom, left, right } = *bounds;
            for (edge, value) in [("top", top), ("bottom", bottom), ("left", left), ("right", right)] {
                unit(edge, value)?;
            }
            if left >= right || top >= bottom {
                return Err("its box has no area".into());
            }
            confidence.map_or(Ok(()), |c| unit("confidence", c))
        }
        (q, a) => Err(format!("a {} answer came back for a {} question", a.kind(), q.kind())),
    }
}

fn error_detail(status: u16, bytes: &[u8], names: &[&str]) -> String {
    let detail = match status {
        415 => "TypeSafe refused the request's encoding".to_string(),
        422 => serde_json::from_slice::<Value>(bytes)
            .ok()
            .and_then(|body| {
                body["detail"].as_array().map(|items| items.iter().map(|i| problem(i, names)).collect::<Vec<_>>())
            })
            .unwrap_or_default()
            .join("; "),
        _ => "TypeSafe refused the request".to_string(),
    };
    let detail = if detail.is_empty() { format!("HTTP {status}") } else { format!("{detail} (HTTP {status})") };
    match detail.char_indices().nth(DETAIL_CHARS) {
        Some((cut, _)) => format!("{}\u{2026}", &detail[..cut]),
        None => detail,
    }
}

fn problem(item: &Value, names: &[&str]) -> String {
    let mut after_questions = false;
    let mut free_form = false;
    let loc: Vec<String> = item["loc"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|segment| {
            let shown = match segment {
                Value::String(s) if after_questions => {
                    names.iter().position(|n| n == s).map_or("*".into(), |i| format!("#{}", i + 1))
                }
                Value::String(s) if !free_form && SCHEMA_WORDS.contains(&s.as_str()) => s.clone(),
                Value::Number(n) if n.is_u64() => n.to_string(),
                _ => "*".into(),
            };
            let named = after_questions;
            after_questions = segment.as_str() == Some("questions");
            free_form |= !named && matches!(segment.as_str(), Some("state" | "instructions" | "criteria" | "assets"));
            shown
        })
        .collect();
    let code = item["type"].as_str().filter(|t| ERROR_CODES.contains(t)).unwrap_or("invalid");
    if loc.is_empty() { code.to_string() } else { format!("{}: {code}", loc.join(".")) }
}

impl Wf {
    pub(crate) fn typesafe_client(&self) -> Arc<Client> {
        let mut client = self.typesafe.lock().unwrap_or_else(|e| e.into_inner());
        client.get_or_insert_with(|| Arc::new(Client::new())).clone()
    }

    #[cfg(any(test, feature = "test-faults"))]
    pub fn set_typesafe_client(&self, client: Client) -> Arc<Client> {
        let client = Arc::new(client);
        *self.typesafe.lock().unwrap_or_else(|e| e.into_inner()) = Some(client.clone());
        client
    }

    /// Asks TypeSafe in-process. It makes no T3 call, and the deadline bounds every attempt, wait and usage write.
    pub async fn typesafe_ask(&self, ask: Ask) -> Result<SystemOneResponse, TypesafeError> {
        self.typesafe_ask_with(self.config().typesafe.clone(), ask).await
    }

    pub(crate) async fn typesafe_ask_with(
        &self,
        config: TypesafeConfig,
        ask: Ask,
    ) -> Result<SystemOneResponse, TypesafeError> {
        self.typesafe_call(config, ask, None, false).await
    }

    pub(crate) async fn typesafe_call(
        &self,
        config: TypesafeConfig,
        ask: Ask,
        rubric: Option<&str>,
        activity: bool,
    ) -> Result<SystemOneResponse, TypesafeError> {
        self.typesafe_call_gated(config, ask, rubric, activity, None).await
    }

    /// `gate` runs before every attempt, retries included, so a caller can stop a send its opt-in no longer allows.
    pub(crate) async fn typesafe_call_gated(
        &self,
        config: TypesafeConfig,
        ask: Ask,
        rubric: Option<&str>,
        activity: bool,
        gate: Option<Gate<'_>>,
    ) -> Result<SystemOneResponse, TypesafeError> {
        let deadline = Instant::now() + budget(&config, &ask);
        let call = self.typesafe_client().ask_with(&config, &ask, activity.then_some(self), gate).await;
        if call.sent() {
            let usage = call.usage.unwrap_or_default();
            let record = ApiCall {
                service: SERVICE.into(),
                at: iso(self.clock.now()),
                model: call.model.clone(),
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                latency_ms: call.latency.as_millis() as u64,
                outcome: call.outcome().into(),
                weights: None,
                rubric: rubric.map(str::to_string),
            };
            let write = self.record_api_call(record);
            let _ = tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), write).await;
        }
        call.result
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::config::Config;

    const MARKER: &str = "tsk-SYNTHETIC-MARKER-1216";

    fn load(typesafe: Value) -> Result<Config> {
        Config::from_value(json!({ "typesafe": typesafe }))
    }

    fn rejected(typesafe: Value) -> (String, String) {
        let e = load(typesafe).expect_err("the config should be rejected");
        (crate::field::of(&e).to_string(), format!("{e:#} {e:?}"))
    }

    #[test]
    fn the_section_is_off_and_keyless_by_default() {
        let config = Config::default();
        assert_eq!(config.typesafe, TypesafeConfig::default());
        assert!(!config.typesafe.enabled);
        assert_eq!(config.typesafe.api_key, None);
        assert_eq!(config.typesafe.model, "jev-1.16.0");
        assert_eq!(config.typesafe.base_url, "https://api.typesafe.ai");
    }

    #[test]
    fn the_key_takes_exactly_one_reference() {
        for ok in ["${file:~/.config/inspan/secrets/typesafe-api-key}", "${env:TYPESAFE_API_KEY}", "${file:/run/k}"] {
            let config = load(json!({ "enabled": true, "apiKey": ok })).unwrap();
            assert_eq!(config.typesafe.api_key.as_deref(), Some(ok));
        }
        for bad in [
            json!(MARKER),
            json!(format!("Bearer ${{env:TS_{}}}", "KEY")),
            json!(format!("{MARKER}${{env:TS_KEY}}")),
            json!("${env:A}${env:B}"),
            json!(format!("${{{MARKER}}}")),
            json!(format!("${{env:{MARKER}}}")),
            json!(format!("${{file:{MARKER}}}")),
            json!(format!("$${{file:/{MARKER}}}")),
            json!(""),
            json!(12345),
            json!({ "key": MARKER }),
        ] {
            let (field, message) = rejected(json!({ "apiKey": bad }));
            assert_eq!(field, "typesafe.apiKey", "{message}");
            assert!(!message.contains(MARKER) && !message.contains("12345"), "the output shows the key");
            assert!(message.contains("reference"), "{message}");
        }
    }

    #[test]
    fn a_section_that_is_not_an_object_is_rejected_without_its_value() {
        let (field, message) = rejected(json!(MARKER));
        assert_eq!(field, "typesafe");
        assert!(!message.contains(MARKER), "the output shows the key");
        let (field, message) = rejected(json!({ "apikey": MARKER }));
        assert_eq!(field, "typesafe");
        assert!(!message.contains(MARKER), "the output shows the key");
    }

    #[test]
    fn only_the_two_typesafe_hosts_are_allowed() {
        assert_eq!(load(json!({ "baseUrl": US_BASE_URL })).unwrap().typesafe.base_url, US_BASE_URL);
        for host in [
            "http://api.typesafe.ai",
            "https://api.typesafe.ai/",
            "https://api.typesafe.ai.evil.example",
            "https://user@api.typesafe.ai",
            "https://evil.example",
            "https://api.typesafe.ai:8443",
            "http://127.0.0.1:9",
        ] {
            assert_eq!(rejected(json!({ "baseUrl": host })).0, "typesafe.baseUrl", "{host}");
        }
    }

    #[test]
    fn review_duplicates_takes_a_list_of_repositories() {
        assert_eq!(
            load(json!({ "reviewDuplicates": ["acme/widgets"] })).unwrap().typesafe.review_duplicates,
            ["acme/widgets"]
        );
        assert!(Config::default().typesafe.review_duplicates.is_empty());
        assert_eq!(rejected(json!({ "reviewDuplicates": "acme/widgets" })).0, "typesafe.reviewDuplicates");
        let (field, message) = rejected(json!({ "reviewDuplicates": [MARKER] }));
        assert_eq!(field, "typesafe.reviewDuplicates.0");
        assert!(!message.contains(MARKER), "the error quotes the entry: {message}");
        assert_eq!(rejected(json!({ "reviewDuplicates": ["a/b", "A/B"] })).0, "typesafe.reviewDuplicates.1");
        let masked = mask_key(json!({ "typesafe": { "reviewDuplicates": ["a/b"] } }));
        assert_eq!(masked["typesafe"]["reviewDuplicates"], json!(["a/b"]));
        let masked = mask_key(json!({ "typesafe": { "reviewDuplicates": [MARKER] } }));
        assert_eq!(masked["typesafe"]["reviewDuplicates"], json!(REDACTED));
    }

    #[test]
    fn model_and_timeout_are_bounded() {
        assert_eq!(rejected(json!({ "model": "" })).0, "typesafe.model");
        assert_eq!(rejected(json!({ "model": "jev 1" })).0, "typesafe.model");
        for (i, model) in
            [MARKER, "jev-1.16", "Jev-1.16.0", "jev-latest-2", "jev_1.16.0", "jev-1.16.0.1"].iter().enumerate()
        {
            assert_eq!(rejected(json!({ "model": model })).0, "typesafe.model", "case {i}");
        }
        for model in ["jev-1.16.0", "jev-latest", "jev-preview", "jev2-10.0.1"] {
            assert_eq!(load(json!({ "model": model })).unwrap().typesafe.model, model);
        }
        assert_eq!(rejected(json!({ "timeoutSecs": 0 })).0, "typesafe.timeoutSecs");
        assert_eq!(rejected(json!({ "timeoutSecs": MAX_TIMEOUT_SECS + 1 })).0, "typesafe.timeoutSecs");
        assert_eq!(load(json!({ "timeoutSecs": 1 })).unwrap().typesafe.timeout_secs, 1);
    }

    #[test]
    fn a_settings_view_masks_a_typed_in_key() {
        let file = json!({ "typesafe": { "apiKey": MARKER, "enabled": true } });
        assert_eq!(mask_key(file)["typesafe"]["apiKey"], json!(REDACTED));
        let file = json!({ "typesafe": MARKER });
        assert_eq!(mask_key(file)["typesafe"], json!(REDACTED));
        let file = json!({ "typesafe": { "apiKey": "x${env:K}" } });
        assert_eq!(mask_key(file)["typesafe"]["apiKey"], json!(REDACTED));
        let kept = json!({ "typesafe": { "apiKey": "${env:K}" }, "board": { "feed": 5 } });
        assert_eq!(mask_key(kept.clone()), kept);
        let none = json!({ "typesafe": { "apiKey": null } });
        assert_eq!(mask_key(none.clone()), none);
        let misplaced = json!({ "typesafe": { "apikey": MARKER, "enabled": MARKER, "timeoutSecs": MARKER,
                                              "baseUrl": MARKER, "model": MARKER, MARKER: true } });
        let masked = mask_key(misplaced);
        assert!(!masked.to_string().contains(MARKER), "the output shows the key");
        for field in ["enabled", "timeoutSecs", "baseUrl", "model", REDACTED] {
            assert_eq!(masked["typesafe"][field], json!(REDACTED), "{field}");
        }
        assert_eq!(masked["typesafe"].as_object().unwrap().len(), 5);
        let fine = json!({ "typesafe": { "model": "jev-latest", "enabled": false, "timeoutSecs": 9 } });
        assert_eq!(mask_key(fine.clone()), fine);
    }

    #[test]
    fn a_repeated_typesafe_field_is_found() {
        let text = format!(r#"{{"typesafe": {{"apiKey": "{MARKER}", "apiKey": "${{env:K}}"}}}}"#);
        assert_eq!(repeated_field(&text).as_deref(), Some("typesafe.apiKey"));
        let twice = r#"{"typesafe": {}, "board": {}, "typesafe": {"enabled": true}}"#;
        assert_eq!(repeated_field(twice).as_deref(), Some("typesafe"));
        let named = format!(r#"{{"typesafe": {{"{MARKER}": 1, "{MARKER}": 2}}}}"#);
        assert_eq!(repeated_field(&named).as_deref(), Some("typesafe"));
        let elsewhere = r#"{"board": {"feed": 1, "feed": 2}, "typesafe": {"enabled": true}}"#;
        assert_eq!(repeated_field(elsewhere), None);
        let scalar_first = format!(r#"{{"typesafe": "{MARKER}", "typesafe": {{"enabled": true}}}}"#);
        assert_eq!(repeated_field(&scalar_first).as_deref(), Some("typesafe"));
        let list_first = r#"{"typesafe": [1, {"a": 2}], "typesafe": {}}"#;
        assert_eq!(repeated_field(list_first).as_deref(), Some("typesafe"));
        for other in ["[1, 2]", r#"{"typesafe": "x"}"#, "not json", ""] {
            assert_eq!(repeated_field(other), None, "{other}");
        }
    }

    #[test]
    fn a_misplaced_key_is_refused_without_showing_it() {
        for (section, field) in [
            (json!({ "apikey": MARKER }), "typesafe"),
            (json!({ MARKER: true }), "typesafe"),
            (json!({ "model": MARKER }), "typesafe.model"),
            (json!({ "enabled": MARKER }), "typesafe.enabled"),
            (json!({ "timeoutSecs": MARKER }), "typesafe.timeoutSecs"),
            (json!({ "model": [MARKER] }), "typesafe.model"),
            (json!({ "baseUrl": { "k": MARKER } }), "typesafe.baseUrl"),
            (json!({ "apiKey": [MARKER] }), "typesafe.apiKey"),
        ] {
            let (at, shown) = rejected(section);
            assert_eq!(at, field);
            assert!(!shown.contains(MARKER), "the output shows the key");
        }
    }

    fn nested(levels: usize) -> Value {
        (1..levels).fold(json!([]), |inner, _| json!([inner]))
    }

    fn ask(questions: Value) -> Ask {
        Ask { state: json!("a message"), questions: serde_json::from_value(questions).unwrap(), ..Ask::default() }
    }

    fn refusal(a: &Ask) -> String {
        match build(a, DEFAULT_MODEL) {
            Err(TypesafeError::Invalid { detail }) => detail,
            other => panic!("expected an invalid request, got {other:?}"),
        }
    }

    #[test]
    fn requests_are_checked_before_sending() {
        let fine = ask(json!({ "q": { "type": "noul", "instructions": "Is it spam?" } }));
        assert_eq!(build(&fine, DEFAULT_MODEL).unwrap().questions.len(), 1);
        assert!(refusal(&ask(json!({}))).contains("at least one question"));
        let mut numeric = fine.clone();
        numeric.state = json!(5);
        assert!(refusal(&numeric).contains("state must be"));
        let mut deep = fine.clone();
        deep.state = nested(MAX_DEPTH + 1);
        assert!(refusal(&deep).contains("state nests"));
        let mut deepest_allowed = fine.clone();
        deepest_allowed.state = nested(MAX_DEPTH);
        assert!(build(&deepest_allowed, DEFAULT_MODEL).is_ok());
        let none: Map<String, Value> = Map::new();
        let many: Map<String, Value> = (0..=MAX_CHOICES).map(|i| (format!("c{i}"), Value::Null)).collect();
        for criteria in [none, many] {
            let detail = refusal(&ask(json!({ "q": { "type": "choice", "criteria": criteria } })));
            assert!(detail.contains("question #1 (choice)") && detail.contains("1 to 255"), "{detail}");
        }
        let levels: Vec<Value> = (0..=MAX_LEVELS).map(|i| json!(format!("level {i}"))).collect();
        assert!(refusal(&ask(json!({ "q": { "type": "score", "criteria": levels } }))).contains("1 to 10"));
        assert!(refusal(&ask(json!({ "q": { "type": "score", "criteria": [] } }))).contains("1 to 10"));
        assert!(refusal(&ask(json!({ "q": { "type": "score", "criteria": [null] } }))).contains("criteria must"));
        let deep_criteria = json!({ "q": { "type": "score", "criteria": [nested(MAX_DEPTH)] } });
        assert!(refusal(&ask(deep_criteria)).contains("criteria nest"));
        let deep_instructions = json!({ "q": { "type": "noul", "instructions": nested(MAX_DEPTH + 1) } });
        assert!(refusal(&ask(deep_instructions)).contains("instructions nest"));
        assert!(refusal(&ask(json!({ "q": { "type": "noul", "instructions": 3 } }))).contains("instructions must"));
        let mut bad_model = fine.clone();
        bad_model.model = Some("a b".into());
        assert!(matches!(build(&bad_model, "a b"), Err(TypesafeError::Invalid { .. })));
    }

    #[test]
    fn question_names_stay_out_of_refusals() {
        let detail = refusal(&ask(json!({ "private_name": { "type": "choice", "criteria": {} } })));
        assert!(!detail.contains("private_name"), "{detail}");
    }

    #[test]
    fn images_need_the_explicit_flag() {
        let boxed = ask(json!({ "where": { "type": "box", "instructions": "the logo" } }));
        assert!(refusal(&boxed).contains("images flag"));
        let mut with_asset = ask(json!({ "q": { "type": "noul" } }));
        with_asset.assets.insert("img-1".into(), Asset { format: ImageFormat::Png, data_base64: "AAAA".into() });
        assert!(refusal(&with_asset).contains("images flag"));
        let mut flagged = boxed.clone();
        flagged.images = true;
        assert!(refusal(&flagged).contains("needs one in assets"));
        flagged.assets.insert("img-1".into(), Asset { format: ImageFormat::Png, data_base64: "AAAA".into() });
        assert!(refusal(&flagged).contains("asset #1 is not named"));
        flagged.state = json!({ "photo": ["see img-1 here"] });
        assert!(build(&flagged, DEFAULT_MODEL).is_ok());
        let mut blank = flagged.clone();
        blank.assets.insert(" ".into(), Asset { format: ImageFormat::Png, data_base64: "AAAA".into() });
        assert!(refusal(&blank).contains("must not be blank"));
        flagged.state = json!("a photo");
        flagged
            .questions
            .insert("q".into(), Question::Noul { instructions: Some(json!("compare img-1")), criteria: None });
        assert!(build(&flagged, DEFAULT_MODEL).is_ok());
    }

    #[test]
    fn deep_values_are_measured_without_recursion() {
        let mut value = json!("leaf");
        for _ in 0..10_000 {
            value = Value::Array(vec![value]);
        }
        assert!(too_deep([&value], 0));
        assert!(!too_deep([&nested(MAX_DEPTH)], 0));
        assert!(too_deep([&nested(MAX_DEPTH)], 1));
        std::mem::forget(value);
    }

    fn request(questions: Value) -> SystemOneRequest {
        let assets = [("img-1".to_string(), Asset { format: ImageFormat::Png, data_base64: "AAAA".into() })].into();
        let state = json!("a message with img-1");
        build(&Ask { images: true, assets, state, ..ask(questions) }, DEFAULT_MODEL).unwrap()
    }

    fn reply(answers: Value) -> Vec<u8> {
        json!({ "model": DEFAULT_MODEL, "answers": answers, "usage": { "input_tokens": 7, "output_tokens": 1 } })
            .to_string()
            .into_bytes()
    }

    fn bad_detail(bytes: &[u8], request: &SystemOneRequest) -> String {
        match validate(bytes, request, &mut None) {
            Err(TypesafeError::BadResponse { detail }) => detail,
            other => panic!("expected a bad response, got {other:?}"),
        }
    }

    #[test]
    fn answers_must_match_their_questions() {
        let req = request(json!({
            "spam": { "type": "noul" },
            "tone": { "type": "choice", "criteria": { "calm": null, "angry": "upset" } },
            "urgency": { "type": "score", "criteria": ["later", "today", "now"] },
            "spot": { "type": "box" }
        }));
        let good = json!({
            "spam": { "type": "noul", "noul": 0.1 },
            "tone": { "type": "choice", "choice": "calm", "confidence": 0.8,
                      "probabilities": { "calm": 0.8, "angry": 0.2 } },
            "urgency": { "type": "score", "score": 1.7, "confidence": 0.5,
                         "legend": { "0": "later", "1": "today", "2": "now" },
                         "probabilities": { "0": 0.1, "1": 0.1, "2": 0.8 } },
            "spot": { "type": "box", "box": { "top": 0.2, "bottom": 0.66, "left": 0.19, "right": 0.68 },
                      "confidence": null }
        });
        let answered = validate(&reply(good.clone()), &req, &mut None).unwrap();
        assert_eq!(answered.usage, Usage { input_tokens: 7, output_tokens: 1 });
        assert_eq!(answered.answers["spam"], Answer::Noul { noul: 0.1 });
        assert!(matches!(answered.answers["spot"], Answer::Box { confidence: None, .. }));

        let broken = |path: &str, value: Value| {
            let mut answers = good.clone();
            *answers.pointer_mut(path).unwrap() = value;
            bad_detail(&reply(answers), &req)
        };
        assert!(broken("/spam/noul", json!(1.5)).contains("outside 0 to 1"));
        assert!(broken("/tone/choice", json!("excited")).contains("did not offer"));
        assert!(broken("/tone/probabilities", json!({ "calm": 1.0 })).contains("probabilities"));
        assert!(broken("/urgency/score", json!(2.5)).contains("outside 0 to 2"));
        assert!(broken("/tone/choice", json!("angry")).contains("highest probability"));
        assert!(broken("/tone/probabilities", json!({ "calm": 0, "angry": 0 })).contains("sum to 1"));
        assert!(broken("/urgency/score", json!(0.2)).contains("weighted mean"));
        assert!(broken("/urgency/probabilities", json!({ "0": 0.1, "1": 0.1, "2": 0.1 })).contains("sum to 1"));
        assert!(broken("/tone/probabilities", json!({ "calm": 0.9, "angry": 0.8 })).contains("sum to 1"));
        let wide: Map<String, Value> = (0..200).map(|i| (format!("c{i}"), Value::Null)).collect();
        let wide_req = request(json!({ "tone": { "type": "choice", "criteria": wide } }));
        let mut spread: Map<String, Value> = (0..200).map(|i| (format!("c{i}"), json!(0))).collect();
        spread.insert("c0".into(), json!(0.9));
        spread.insert("c1".into(), json!(0.85));
        let excess =
            json!({ "tone": { "type": "choice", "choice": "c0", "confidence": 0.9, "probabilities": spread } });
        assert!(bad_detail(&reply(excess), &wide_req).contains("sum to 1"));
        let wider: Map<String, Value> = (0..255).map(|i| (format!("c{i}"), Value::Null)).collect();
        let wider_req = request(json!({ "tone": { "type": "choice", "criteria": wider } }));
        let flat: Map<String, Value> = (0..255).map(|i| (format!("c{i}"), json!(0.05))).collect();
        let flat = json!({ "tone": { "type": "choice", "choice": "c0", "confidence": 0.1, "probabilities": flat } });
        assert!(bad_detail(&reply(flat), &wider_req).contains("sum to 1"));
        let mut tied = good.clone();
        tied["tone"]["probabilities"] = json!({ "calm": 0.5, "angry": 0.5 });
        tied["urgency"]["score"] = json!(1.8);
        validate(&reply(tied), &req, &mut None).expect("ties and rounding pass");
        assert!(broken("/urgency/legend", json!({ "0": "a" })).contains("legend"));
        assert!(broken("/spot/box/left", json!(0.9)).contains("no area"));
        assert!(broken("/spot/confidence", json!(2)).contains("outside 0 to 1"));
        assert!(broken("/spam", json!({ "type": "choice", "choice": "x" })).contains("wrong shape"));
        assert!(broken("/spam", json!({ "type": "box", "box": { "top": 0.1, "bottom": 0.2, "left": 0.1, "right": 0.2 }, "confidence": 0.5 })).contains("a box answer came back for a noul question"));

        let mut missing = good.clone();
        missing.as_object_mut().unwrap().shift_remove("tone");
        let detail = bad_detail(&reply(missing), &req);
        assert!(detail.contains("has no answer") && !detail.contains("tone"), "{detail}");
        let mut extra = good.clone();
        extra["surprise_name"] = json!({ "type": "noul", "noul": 0.5 });
        let detail = bad_detail(&reply(extra), &req);
        assert!(detail.contains("not asked") && !detail.contains("surprise_name"), "{detail}");

        let other_model =
            json!({ "model": "jev-1.14.0", "answers": good, "usage": { "input_tokens": 1, "output_tokens": 1 } });
        assert!(bad_detail(other_model.to_string().as_bytes(), &req).contains("was pinned"));
        assert!(bad_detail(b"not json", &req).contains("not a System One response"));
        let mut usage = None;
        validate(&reply(json!({})), &req, &mut usage).unwrap_err();
        assert_eq!(usage, Some(Usage { input_tokens: 7, output_tokens: 1 }), "a rejected answer still bills");
        let negative =
            json!({ "model": DEFAULT_MODEL, "answers": {}, "usage": { "input_tokens": -1, "output_tokens": 0 } });
        assert!(bad_detail(negative.to_string().as_bytes(), &req).contains("not a System One response"));
        let twice = format!(
            r#"{{"model": "{DEFAULT_MODEL}", "model": "jev-1.14.0", "answers": {good}, "usage": {{"input_tokens": 3, "output_tokens": 1}}}}"#
        );
        let mut usage = None;
        assert!(matches!(validate(twice.as_bytes(), &req, &mut usage), Err(TypesafeError::BadResponse { .. })));
        assert_eq!(usage, Some(Usage { input_tokens: 3, output_tokens: 1 }));
    }

    #[test]
    fn an_alias_may_answer_with_its_version() {
        let mut req = request(json!({ "spam": { "type": "noul" } }));
        req.model = "jev-latest".into();
        let answers = json!({ "spam": { "type": "noul", "noul": 0.4 } });
        let answered = validate(&reply(answers.clone()), &req, &mut None).unwrap();
        assert_eq!(answered.model, DEFAULT_MODEL);
        for model in ["jev-latest".to_string(), MARKER.into(), format!("{MARKER}-1.2.3"), "other-1.2.3".into()] {
            let echoed =
                json!({ "model": model, "answers": answers, "usage": { "input_tokens": 1, "output_tokens": 1 } });
            let detail = bad_detail(echoed.to_string().as_bytes(), &req);
            assert!(detail.contains("no versioned jev model") && !detail.contains(&model), "{detail}");
        }
        assert!(is_versioned("jev-1.16.0") && !is_versioned("jev-latest") && !is_versioned("jev-1.16"));
    }

    #[test]
    fn retry_after_reads_seconds_and_http_dates() {
        let headers = |raw: &str| {
            let mut h = HeaderMap::new();
            h.insert(RETRY_AFTER, raw.parse().unwrap());
            h
        };
        assert_eq!(retry_after(&headers("3")), Some(Duration::from_secs(3)));
        assert_eq!(retry_after(&headers("0.5")), Some(Duration::from_millis(500)));
        assert_eq!(retry_after(&headers("-1")), None);
        assert_eq!(retry_after(&headers("soon")), None);
        assert_eq!(retry_after(&headers("Wed, 21 Oct 2015 07:28:00 GMT")), Some(Duration::ZERO));
        let later = jiff::Timestamp::now() + jiff::SignedDuration::from_secs(120);
        let date = jiff::fmt::rfc2822::DateTimePrinter::new().timestamp_to_rfc9110_string(&later).unwrap();
        let wait = retry_after(&headers(&date)).unwrap();
        assert!(wait > Duration::from_secs(100) && wait <= Duration::from_secs(120), "{wait:?}");
        assert_eq!(retry_after(&HeaderMap::new()), None);
    }

    #[test]
    fn backoff_doubles_up_to_its_cap() {
        let waits: Vec<Duration> = (1..=5).map(backoff).collect();
        assert_eq!(waits[0], Duration::from_millis(250));
        assert_eq!(waits[1], Duration::from_millis(500));
        assert_eq!(waits[3], MAX_BACKOFF);
        assert_eq!(waits[4], MAX_BACKOFF);
    }

    #[test]
    fn error_details_keep_only_schema_paths_and_codes() {
        let body = json!({ "detail": [
            { "loc": ["body", "questions", "private_name", "criteria", "private_option"],
              "msg": format!("Field required {MARKER}"), "type": "missing", "input": "private state text" },
            { "loc": ["body", "state", "customer_email", 0], "msg": "bad", "type": "string_type" },
            { "loc": ["body", "state", "model"], "msg": "bad", "type": "missing" },
            { "loc": ["body", "questions", "state", "instructions"], "msg": "bad", "type": "string_type" },
            { "loc": [], "msg": "bad", "type": "Not A Code" },
            { "loc": ["body"], "msg": "bad", "type": "private_customer_name" }
        ] });
        let detail = error_detail(422, body.to_string().as_bytes(), &["private_name", "state"]);
        assert_eq!(
            detail,
            "body.questions.#1.criteria.*: missing; body.state.*.0: string_type; body.state.*: missing; body.questions.#2.instructions: string_type; invalid; body: invalid (HTTP 422)"
        );
        assert_eq!(error_detail(400, b"", &[]), "TypeSafe refused the request (HTTP 400)");
        assert_eq!(error_detail(415, b"", &[]), "TypeSafe refused the request's encoding (HTTP 415)");
        assert_eq!(error_detail(422, b"<html>", &[]), "HTTP 422");
        let many: Vec<Value> =
            (0..100).map(|_| json!({ "loc": ["body", "model"], "type": "string_too_long" })).collect();
        let long = error_detail(422, json!({ "detail": many }).to_string().as_bytes(), &[]);
        assert_eq!(long.chars().count(), DETAIL_CHARS + 1);
    }

    #[test]
    fn error_codes_and_messages_are_stable() {
        let all = [
            TypesafeError::Disabled,
            TypesafeError::NoKey { reason: "typesafe.apiKey is not set".into() },
            TypesafeError::Unauthorized,
            TypesafeError::InsufficientCredits,
            TypesafeError::RateLimited { retry_after: Some(Duration::from_millis(1500)) },
            TypesafeError::RateLimited { retry_after: None },
            TypesafeError::Overloaded,
            TypesafeError::Invalid { detail: "d".into() },
            TypesafeError::TooLarge,
            TypesafeError::Timeout,
            TypesafeError::Transport { detail: "the connection failed".into() },
            TypesafeError::Status { status: 302 },
            TypesafeError::BadResponse { detail: "d".into() },
        ];
        let codes: Vec<&str> = all.iter().map(TypesafeError::code).collect();
        assert_eq!(
            codes,
            [
                "disabled",
                "no_key",
                "unauthorized",
                "insufficient_credits",
                "rate_limited",
                "rate_limited",
                "overloaded",
                "invalid",
                "too_large",
                "timeout",
                "transport",
                "status",
                "bad_response"
            ]
        );
        assert_eq!(all[4].to_string(), "TypeSafe rate-limited the request (HTTP 429); retry after 2s");
        assert_eq!(all[8].to_string(), "the TypeSafe request is larger than 32 MiB");
    }

    #[test]
    fn an_asset_debug_shows_its_size_not_its_bytes() {
        let asset = Asset { format: ImageFormat::Jpeg, data_base64: MARKER.into() };
        let shown = format!("{asset:?}");
        assert!(!shown.contains(MARKER) && shown.contains("bytes: 25"), "the output shows the key");
    }
}
