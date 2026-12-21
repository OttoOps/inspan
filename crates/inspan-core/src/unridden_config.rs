use serde::{Deserialize, Deserializer, Serialize};

/// How inspan starts the Unridden worker. Every field applies at the worker's next start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnriddenRunConfig {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prepared_activity: bool,
    #[serde(default = "auto", deserialize_with = "device")]
    pub device: String,
    #[serde(default, deserialize_with = "launcher")]
    pub launcher: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "context_tokens")]
    pub context_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "threads")]
    pub threads: Option<u32>,
    #[serde(default = "default_timeout", deserialize_with = "timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_startup", deserialize_with = "startup_timeout_secs")]
    pub startup_timeout_secs: u64,
}

impl Default for UnriddenRunConfig {
    fn default() -> Self {
        UnriddenRunConfig {
            prepared_activity: false,
            device: auto(),
            launcher: Vec::new(),
            context_tokens: None,
            threads: None,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            startup_timeout_secs: DEFAULT_STARTUP_SECS,
        }
    }
}

impl UnriddenRunConfig {
    pub fn is_default(&self) -> bool {
        *self == UnriddenRunConfig::default()
    }
}

fn auto() -> String {
    "auto".into()
}

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn default_startup() -> u64 {
    DEFAULT_STARTUP_SECS
}

fn device<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    let uuid = s
        .strip_prefix("GPU-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let index = !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit());
    if s == "auto" || s == "cpu" || index || uuid {
        Ok(s)
    } else {
        Err(serde::de::Error::custom(
            "must be \"auto\", \"cpu\", a GPU index as nvidia-smi lists it (such as \"1\"), or a GPU UUID",
        ))
    }
}

fn launcher<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let argv = Vec::<String>::deserialize(d)?;
    if argv.iter().any(|a| a.is_empty() || a.contains('\0')) {
        return Err(serde::de::Error::custom("each launcher argument must be a non-empty string"));
    }
    Ok(argv)
}

fn bounded<'de, D: Deserializer<'de>>(d: D, lo: u64, hi: u64) -> Result<u64, D::Error> {
    let n = u64::deserialize(d)?;
    if (lo..=hi).contains(&n) { Ok(n) } else { Err(serde::de::Error::custom(format!("must be {lo} to {hi}"))) }
}

fn context_tokens<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    bounded(d, 256, 131_072).map(|n| Some(n as u32))
}

fn threads<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    bounded(d, 1, 256).map(|n| Some(n as u32))
}

fn timeout_secs<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    bounded(d, 1, 600)
}

fn startup_timeout_secs<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    bounded(d, 10, 3600)
}

const DEFAULT_TIMEOUT_SECS: u64 = 30;

const DEFAULT_STARTUP_SECS: u64 = 600;
