use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::typesafe::{Ask, Asset, SystemOneResponse, TypesafeError};
use crate::wf::Wf;

pub const NAMESPACE: &str = "typesafe";
pub const ASK_OP: &str = "typesafe.ask";
pub const RUN_MARGIN: Duration = Duration::from_millis(250);
pub const IN_FLIGHT: usize = 8;
const INPUTS: &[&str] = &["state", "questions", "model", "assets", "images", "longContext", "timeoutMs"];
const OFF: &str = "agent access to TypeSafe is off: typesafe.enabled and typesafe.sandbox must both be true";

fn refuse(detail: impl Into<String>) -> TypesafeError {
    TypesafeError::Invalid { detail: format!("typesafe.ask(input): {}", detail.into()) }
}

pub fn ask_from(input: Value) -> Result<Ask, TypesafeError> {
    let mut input = match input {
        Value::Object(map) => map,
        _ => return Err(refuse("input must be an object")),
    };
    if input.keys().any(|k| !INPUTS.contains(&k.as_str())) {
        return Err(refuse(format!("input takes only {}", INPUTS.join(", "))));
    }
    let state = input.remove("state").unwrap_or(Value::Null);
    let questions = match input.remove("questions") {
        Some(Value::Object(map)) => typed(map, "question", "a noul, choice, score or box question")?,
        None | Some(Value::Null) => BTreeMap::new(),
        Some(_) => return Err(refuse("questions must be an object of named questions")),
    };
    let assets: BTreeMap<String, Asset> = match input.remove("assets") {
        Some(Value::Object(map)) => {
            typed(map, "asset", "{ format: \"png\" | \"jpg\" | \"jpeg\", data_base64: string }")?
        }
        None | Some(Value::Null) => BTreeMap::new(),
        Some(_) => return Err(refuse("assets must be an object of named images")),
    };
    let model = match input.remove("model") {
        Some(Value::String(m)) => Some(m),
        None | Some(Value::Null) => None,
        Some(_) => return Err(refuse("model must be a string")),
    };
    let images = flag(&mut input, "images")?;
    let long_context = flag(&mut input, "longContext")?;
    let asked = match input.remove("timeoutMs") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64().filter(|ms| *ms > 0) {
            Some(ms) => Some(Duration::from_millis(ms)),
            None => return Err(refuse("timeoutMs must be a whole number of milliseconds above 0")),
        },
    };
    Ok(Ask { state, questions, assets, model, deadline: asked, images, long_context })
}

pub fn bound(asked: Option<Duration>, limit: Duration, run_left: Option<Duration>) -> Duration {
    let mut deadline = asked.map_or(limit, |asked| asked.min(limit));
    if let Some(left) = run_left {
        deadline = deadline.min(left.saturating_sub(RUN_MARGIN.min(left / 4)));
    }
    deadline
}

fn typed<T: serde::de::DeserializeOwned>(
    map: Map<String, Value>,
    what: &str,
    shape: &str,
) -> Result<BTreeMap<String, T>, TypesafeError> {
    map.into_iter()
        .enumerate()
        .map(|(i, (name, value))| match serde_json::from_value(value) {
            Ok(v) => Ok((name, v)),
            Err(_) => Err(refuse(format!("{what} #{} must be {shape}", i + 1))),
        })
        .collect()
}

fn flag(input: &mut Map<String, Value>, name: &str) -> Result<bool, TypesafeError> {
    match input.remove(name) {
        Some(Value::Bool(b)) => Ok(b),
        None | Some(Value::Null) => Ok(false),
        Some(_) => Err(refuse(format!("{name} must be true or false"))),
    }
}

pub fn envelope(result: Result<SystemOneResponse, TypesafeError>) -> Value {
    match result {
        Ok(answer) => json!({ "answer": answer }),
        Err(e) => {
            let mut error = json!({ "code": e.code(), "message": e.to_string() });
            if let TypesafeError::RateLimited { retry_after: Some(wait) } = &e {
                error["retryAfterMs"] = json!(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX));
            }
            json!({ "error": error })
        }
    }
}

pub fn room(on: bool) -> Value {
    if on { json!({ "calls": IN_FLIGHT, "bytes": crate::typesafe::MAX_BODY_BYTES }) } else { json!(false) }
}

pub fn waited(asked_at: Option<u64>) -> Duration {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    asked_at.and_then(|ms| now.checked_sub(Duration::from_millis(ms))).unwrap_or_default()
}

fn disabled() -> Value {
    json!({ "error": { "code": TypesafeError::Disabled.code(), "message": OFF } })
}

impl Wf {
    pub async fn typesafe_sandbox_ask(self: &Arc<Self>, args: Value) -> Value {
        let limit = {
            let config = self.config();
            if !config.typesafe.in_sandbox() {
                return disabled();
            }
            Duration::from_secs(config.typesafe.timeout_secs)
        };
        let mut parts = match args {
            Value::Array(parts) => parts.into_iter(),
            _ => Vec::new().into_iter(),
        };
        let queued = waited(parts.next().and_then(|at| at.as_u64()));
        let mut ask = match ask_from(parts.next().unwrap_or(Value::Null)) {
            Ok(ask) => ask,
            Err(e) => return envelope(Err(e)),
        };
        let run_left = crate::sandbox::call_deadline().map(|d| d.saturating_duration_since(Instant::now()));
        let asked = ask.deadline.map(|d| d.saturating_sub(queued));
        let until = Instant::now() + bound(asked, limit.saturating_sub(queued), run_left);
        let slot = self.typesafe_asks.clone().acquire_owned();
        let Ok(Ok(slot)) = tokio::time::timeout_at(until.into(), slot).await else {
            return envelope(Err(TypesafeError::Timeout));
        };
        let config = self.config().typesafe.clone();
        if !config.in_sandbox() {
            return disabled();
        }
        let wf = self.clone();
        let call = tokio::spawn(async move {
            let _slot = slot;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(TypesafeError::Timeout);
            }
            ask.deadline = Some(left);
            wf.typesafe_ask_with(config, ask).await
        });
        match call.await {
            Ok(result) => envelope(result),
            Err(_) => envelope(Err(TypesafeError::Transport { detail: "the call stopped".into() })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noul() -> Value {
        json!({ "state": "s", "questions": { "q": { "type": "noul" } } })
    }

    #[test]
    fn content_fields_become_an_ask() {
        let mut input = noul();
        input["model"] = json!("jev-latest");
        input["images"] = json!(true);
        input["longContext"] = json!(true);
        input["assets"] = json!({ "pic": { "format": "png", "data_base64": "AA==" } });
        let ask = ask_from(input).unwrap();
        assert_eq!(ask.state, json!("s"));
        assert_eq!(ask.questions["q"].kind(), "noul");
        assert_eq!(ask.model.as_deref(), Some("jev-latest"));
        assert!(ask.images && ask.long_context);
        assert_eq!(ask.assets.len(), 1);
        assert_eq!(ask.deadline, None);
    }

    #[test]
    fn flags_stay_off_unless_set() {
        let ask = ask_from(noul()).unwrap();
        assert!(!ask.images && !ask.long_context);
    }

    #[test]
    fn transport_fields_are_refused_without_their_values() {
        for (field, value) in [
            ("url", json!("https://elsewhere.example/v1/systemone")),
            ("baseUrl", json!("https://elsewhere.example")),
            ("headers", json!({ "Authorization": "Bearer SECRET-VALUE" })),
            ("apiKey", json!("${env:SECRET-VALUE}")),
            ("key", json!("SECRET-VALUE")),
        ] {
            let mut input = noul();
            input[field] = value;
            let e = ask_from(input).unwrap_err();
            assert_eq!(e.code(), "invalid");
            let shown = format!("{e} {e:?}");
            assert!(!shown.contains("SECRET-VALUE") && !shown.contains("elsewhere"), "{shown}");
        }
    }

    #[test]
    fn malformed_fields_name_the_field_not_the_content() {
        for input in [
            json!("not an object"),
            json!({ "state": "s", "questions": ["SECRET-VALUE"] }),
            json!({ "state": "s", "questions": { "SECRET-VALUE": { "type": "SECRET-VALUE" } } }),
            json!({ "state": "s", "questions": {}, "assets": { "a": { "format": "SECRET-VALUE" } } }),
            json!({ "state": "s", "questions": {}, "model": 7 }),
            json!({ "state": "s", "questions": {}, "images": "SECRET-VALUE" }),
            json!({ "state": "s", "questions": {}, "timeoutMs": 0 }),
            json!({ "state": "s", "questions": {}, "timeoutMs": "SECRET-VALUE" }),
        ] {
            let e = ask_from(input).unwrap_err();
            assert_eq!(e.code(), "invalid");
            assert!(!format!("{e} {e:?}").contains("SECRET-VALUE"), "{e}");
        }
    }

    #[test]
    fn the_deadline_is_the_shortest_of_the_caller_the_config_and_the_run_less_a_margin() {
        let mut input = noul();
        input["timeoutMs"] = json!(900);
        let asked = ask_from(input).unwrap().deadline;
        assert_eq!(asked, Some(Duration::from_millis(900)));
        let ms = Duration::from_millis;
        let limit = ms(30_000);
        assert_eq!(bound(asked, limit, Some(ms(10_000))), ms(900));
        assert_eq!(bound(asked, limit, None), ms(900));
        assert_eq!(bound(asked, ms(500), Some(ms(10_000))), ms(500));
        assert_eq!(bound(asked, limit, Some(ms(600))), ms(450));
        assert_eq!(bound(None, limit, Some(ms(2000))), ms(1750));
        assert_eq!(bound(None, limit, Some(ms(200))), ms(150));
        assert_eq!(bound(None, limit, Some(ms(100))), ms(75));
        assert_eq!(bound(None, limit, None), limit);
    }

    #[test]
    fn the_wait_in_the_run_counts_from_when_the_code_asked() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap();
        assert_eq!(waited(None), Duration::ZERO);
        assert_eq!(waited(Some(ms(now + Duration::from_secs(60)))), Duration::ZERO);
        let back = waited(Some(ms(now - Duration::from_millis(500))));
        assert!(back >= Duration::from_millis(500) && back < Duration::from_secs(5), "{back:?}");
    }

    #[test]
    fn the_envelope_carries_the_code_and_any_wait() {
        let limited = envelope(Err(TypesafeError::RateLimited { retry_after: Some(Duration::from_millis(1500)) }));
        assert_eq!(limited["error"]["code"], "rate_limited");
        assert_eq!(limited["error"]["retryAfterMs"], 1500);
        let refused = envelope(Err(TypesafeError::Unauthorized));
        assert_eq!(refused["error"]["code"], "unauthorized");
        assert!(refused["error"].get("retryAfterMs").is_none());
    }
}
