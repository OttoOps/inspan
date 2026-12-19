use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use anyhow::{Result, ensure};
use axum::Json;
use axum::extract::{DefaultBodyLimit, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use unridden::{Engine, NativeConfig, Options, PreparedDecision};

use crate::activity;
use crate::unridden_run::LaunchSpec;

const CAPABILITY: &str = "rubric-prefix-v1";
const COMPILER: &str = "unridden-rubric-first-v1";
const ADAPTER: &str = "inspan-activity-v1";

static QUESTION: LazyLock<Value> =
    LazyLock::new(|| json!(activity::questions().remove(activity::QUESTION_NAME).unwrap()));
static ROUTE: LazyLock<String> = LazyLock::new(|| format!("/inspan/activity/{}", fingerprint(&QUESTION)));

fn fingerprint(question: &Value) -> String {
    let ordered = json!([ADAPTER, CAPABILITY, COMPILER, activity::RUBRIC, activity::QUESTION_NAME, question]);
    crate::unridden::hex(&Sha256::digest(ordered.to_string()))
}

pub(crate) fn route() -> &'static str {
    &ROUTE
}

pub(crate) fn supported(spec: &LaunchSpec) -> bool {
    use std::io::Read;

    if spec.installed.api_model != unridden::GLIMMER || !spec.shard_paths.is_empty() {
        return false;
    }
    let Ok(file) = std::fs::File::open(spec.runtime.join("worker/build.json")) else { return false };
    serde_json::from_reader::<_, Value>(file.take(1024 * 1024)).is_ok_and(|m| {
        m["prepared_capability"] == CAPABILITY
            && m["execution_mode"] == "full"
            && m["generated_tokens"] == 0
            && m["callbacks_enabled"] == false
    })
}

#[derive(clap::Args)]
pub struct Worker {
    #[arg(long)]
    uds: PathBuf,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    worker: PathBuf,
    #[arg(long)]
    model_path: PathBuf,
    #[arg(long)]
    model_sha256: String,
    #[arg(long)]
    gpu: bool,
    #[arg(long, default_value_t = 2048)]
    context: usize,
    #[arg(long, default_value_t = 8)]
    threads: usize,
    #[arg(long)]
    request_timeout: u64,
    #[arg(long)]
    startup_timeout: u64,
}

impl Worker {
    pub async fn serve(self) -> Result<()> {
        let config = NativeConfig {
            manifest: self.manifest,
            worker: Some(self.worker),
            model: self.model_path,
            model_sha256: Some(self.model_sha256),
            gpu: self.gpu,
            context_size: self.context,
            threads: self.threads,
            request_timeout: Duration::from_secs(self.request_timeout),
            startup_timeout: Duration::from_secs(self.startup_timeout),
            log: "/dev/stderr".into(),
            ..Default::default()
        };
        let limit = config.max_request_bytes;
        let engine = Arc::new(Engine::start(config).await?);
        ensure!(
            engine.prepared_capability() == Some(CAPABILITY)
                && unridden::PREPARED_VERSION == COMPILER
                && engine.profile()["model_id"] == unridden::GLIMMER,
            "the worker did not confirm its advertised activity capability"
        );
        let state = Arc::new(Activity { engine: engine.clone(), handle: Mutex::new(None) });
        let activity = post(classify).with_state(state).layer(DefaultBodyLimit::max(limit));
        let app = unridden::router(engine).route(route(), activity);
        axum::serve(tokio::net::UnixListener::bind(self.uds)?, app).await?;
        Ok(())
    }
}

struct Activity {
    engine: Arc<Engine>,
    handle: Mutex<Option<PreparedDecision>>,
}

async fn classify(
    State(activity): State<Arc<Activity>>,
    RawQuery(query): RawQuery,
    Json(note): Json<String>,
) -> Response {
    if query != Some(format!("day={}", jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system()).date())) {
        return StatusCode::CONFLICT.into_response();
    }
    match tokio::spawn(evaluate(activity, note)).await {
        Ok(response) => response,
        Err(_) => unavailable(),
    }
}

async fn evaluate(activity: Arc<Activity>, note: String) -> Response {
    let Ok(mut slot) = activity.handle.try_lock() else { return StatusCode::TOO_MANY_REQUESTS.into_response() };
    let engine = &activity.engine;
    if engine.prepared_capability() != Some(CAPABILITY) {
        return unavailable();
    }
    let handle = match slot.take() {
        Some(handle) => handle,
        None => match engine.prepare(route(), QUESTION.clone()) {
            Ok(handle) => handle,
            Err(e) => return e.into_response(),
        },
    };
    let options = Options { diagnostics: true, probe: false };
    let id = activity::QUESTION_NAME;
    match engine.decide_prepared(&handle, id, Value::String(note), options).await {
        Ok(body) if verified(&body, engine.profile()) => {
            *slot = Some(handle);
            Json(body).into_response()
        }
        Ok(_) => {
            engine.close().await;
            unavailable()
        }
        Err(e) if e.status == 429 => {
            *slot = Some(handle);
            e.into_response()
        }
        Err(e) => {
            if engine.health().is_err() {
                return if e.status == 408 { e.into_response() } else { unavailable() };
            }
            if engine.invalidate(&handle).await.is_err() {
                engine.close().await;
                return unavailable();
            }
            e.into_response()
        }
    }
}

fn unavailable() -> Response {
    StatusCode::from_u16(529).unwrap().into_response()
}

fn verified(body: &Value, profile: &Value) -> bool {
    let d = &body["diagnostics"][activity::QUESTION_NAME];
    body["usage"]["output_tokens"] == 0
        && body["model"] == profile["model_id"]
        && d["model_sha256"] == profile["model_sha256"]
        && d["runtime_sha256"] == profile["runtime_sha256"]
        && d["prompt_version"] == COMPILER
        && d["execution_mode"] == "full"
        && d["callbacks_enabled"] == false
        && d["generated_tokens"] == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ordered_choice_and_instruction_participates_in_the_route() {
        let mut q = QUESTION.clone();
        let original = fingerprint(&q);
        let criteria = q["criteria"].as_object_mut().unwrap();
        let implementation = criteria.shift_remove("implementation").unwrap();
        criteria.insert("implementation".into(), implementation);
        let reordered = fingerprint(&q);
        assert_ne!(reordered, original);
        q["instructions"] = json!("A new rule");
        assert_ne!(reordered, fingerprint(&q));
        assert_eq!(route(), format!("/inspan/activity/{original}"));
    }
}
