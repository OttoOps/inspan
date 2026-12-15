use std::future::Future;
use std::pin::Pin;

use serde::Serialize;
use serde_json::Value;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq)]
pub enum T3Error {
    Tool(String),
    Unavailable(String),
}

impl T3Error {
    pub fn message(&self) -> &str {
        match self {
            T3Error::Tool(m) | T3Error::Unavailable(m) => m,
        }
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, T3Error::Tool(m) if m.to_lowercase().contains("not found"))
    }
}

impl std::fmt::Display for T3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for T3Error {}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct T3Status {
    pub connected: bool,
    pub origin: Option<String>,
    pub token_expires_at: Option<String>,
    pub last_error: Option<String>,
    #[serde(skip)]
    pub reconnects: u64,
}

#[derive(Clone, PartialEq)]
pub struct VoiceSession {
    pub origin: String,
    pub token: String,
}

impl std::fmt::Debug for VoiceSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceSession").field("origin", &self.origin).field("token", &"[redacted]").finish()
    }
}

pub type BeforePost<'a> = dyn FnMut(Option<String>, Option<String>) -> bool + Send + 'a;

pub trait T3Client: Send + Sync {
    fn call<'a>(&'a self, tool: &'a str, args: Value) -> BoxFut<'a, Result<Value, T3Error>>;

    fn call_checked<'a>(
        &'a self,
        tool: &'a str,
        args: Value,
        before: &'a mut BeforePost<'_>,
    ) -> BoxFut<'a, Result<Value, T3Error>> {
        Box::pin(async move {
            if !before(self.session_id(), None) {
                return Err(T3Error::Unavailable("request reservation changed".into()));
            }
            self.call(tool, args).await
        })
    }

    fn call_with_session<'a>(
        &'a self,
        tool: &'a str,
        args: Value,
    ) -> BoxFut<'a, Result<(Value, Option<String>), T3Error>> {
        Box::pin(async move {
            let v = self.call(tool, args).await?;
            Ok((v, None))
        })
    }

    fn list_tools(&self) -> BoxFut<'_, Result<Vec<Value>, T3Error>>;

    fn status(&self) -> T3Status {
        T3Status { connected: true, ..T3Status::default() }
    }

    fn redact(&self, text: String) -> String {
        text
    }

    fn expected_launch_id(&self, _request: &str) -> Option<String> {
        None
    }

    fn session_id(&self) -> Option<String> {
        None
    }

    #[doc(hidden)]
    fn secret_values(&self) -> Vec<String> {
        Vec::new()
    }

    fn voice_session(&self) -> BoxFut<'_, Result<VoiceSession, T3Error>> {
        Box::pin(async { Err(T3Error::Unavailable("this T3 client has no voice session".into())) })
    }

    fn voice_session_rejected<'a>(&'a self, _token: &'a str) -> BoxFut<'a, Result<VoiceSession, T3Error>> {
        self.voice_session()
    }
}

pub fn unwrap_tool_result(tool: &str, result: &Value) -> Result<Value, T3Error> {
    unwrap_tool_result_redacted(tool, result, |s| s)
}

pub fn unwrap_tool_result_redacted(
    tool: &str,
    result: &Value,
    redact: impl FnOnce(String) -> String,
) -> Result<Value, T3Error> {
    let text = || -> String {
        result["content"]
            .as_array()
            .map(|parts| {
                parts
                    .iter()
                    .filter(|p| p["type"] == "text")
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default()
    };
    if result["isError"] == true {
        let msg = text();
        let msg = if msg.is_empty() { "the tool reported an error".into() } else { redact(msg) };
        return Err(T3Error::Tool(format!("{tool}: {}", truncate_chars(&msg, 1000))));
    }
    if let Some(sc) = result.get("structuredContent")
        && !sc.is_null()
    {
        return Ok(sc.clone());
    }
    let t = text();
    Ok(serde_json::from_str(&t).unwrap_or(Value::String(t)))
}

pub fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}...", &s[..i]),
        None => s.to_string(),
    }
}
