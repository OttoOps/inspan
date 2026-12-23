use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use anyhow::{Result, ensure};
use axum::Json;
use axum::extract::{DefaultBodyLimit, RawQuery, Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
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

const CURRENT_ACTIVITY: &str = "Classify the one thing the agent is doing now, using the note only as evidence. Count work that \
    is underway, starting, still running or being waited on, even if phrased as a terse status. A \
    new action supersedes a completed one. Ignore proposed next steps. If nothing fits or two \
    distinct activities are equally active, choose unclear. Use these distinctions:\n\
    - A review round starting, running, extended or waiting on a second local reviewer is review.\n\
    - Fixing requested changes takes precedence over the review that requested them.\n\
    - Local checks in progress are testing. Remote jobs or deployment checks pending, queued or \
    under watch mean waiting for CI.\n\
    - A finished review, a list of results, a handoff, a merge, a ticket launch or waiting on a \
    person does not by itself imply active work.";

static QUESTION: LazyLock<Value> = LazyLock::new(|| {
    let mut question = json!(activity::questions().remove(activity::QUESTION_NAME).unwrap());
    question["instructions"] = json!(CURRENT_ACTIVITY);
    question
});
static ROUTE: LazyLock<String> = LazyLock::new(|| format!("/inspan/activity/{}", fingerprint(&QUESTION)));

fn fingerprint(question: &Value) -> String {
    let ordered = json!([ADAPTER, CAPABILITY, COMPILER, activity::RUBRIC, activity::QUESTION_NAME, question]);
    crate::unridden::hex(&Sha256::digest(ordered.to_string()))
}

pub fn route() -> &'static str {
    &ROUTE
}

#[cfg(any(test, feature = "test-faults"))]
pub fn question_for_test() -> &'static Value {
    &QUESTION
}

pub(crate) fn native_identity(spec: &LaunchSpec) -> Option<Value> {
    use std::io::Read;

    if spec.installed.api_model != unridden::GLIMMER || !spec.shard_paths.is_empty() {
        return None;
    }
    let file = std::fs::File::open(spec.runtime.join("worker/build.json")).ok()?;
    let m: Value = serde_json::from_reader(file.take(1024 * 1024)).ok()?;
    if m["prepared_capability"] != CAPABILITY
        || m["execution_mode"] != "full"
        || m["generated_tokens"] != 0
        || m["callbacks_enabled"] != false
    {
        return None;
    }
    let defaults = NativeConfig::default();
    Some(json!([
        m["executable_sha256"].as_str()?,
        m["runtime_bundle_sha256"].as_str()?,
        m["llama_revision"].as_str()?,
        defaults.batch_size,
        defaults.ubatch_size
    ]))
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
    shard: Option<PathBuf>,
    #[arg(long)]
    gpu: bool,
    #[arg(long, default_value_t = 2048)]
    context: usize,
    #[arg(long, default_value_t = crate::unridden_run::DEFAULT_THREADS)]
    threads: usize,
    #[arg(long)]
    request_timeout: u64,
    #[arg(long)]
    startup_timeout: u64,
    #[arg(long)]
    prepared_activity: bool,
}

impl Worker {
    pub async fn serve(self) -> Result<()> {
        let config = NativeConfig {
            manifest: self.manifest,
            worker: Some(self.worker),
            model: self.model_path,
            model_sha256: Some(self.model_sha256),
            shard: self.shard,
            gpu: self.gpu,
            context_size: self.context,
            threads: self.threads,
            request_timeout: Duration::from_secs(self.request_timeout),
            startup_timeout: Duration::from_secs(self.startup_timeout),
            log: "/dev/stderr".into(),
            ..Default::default()
        };
        let limit = config.max_request_bytes;
        let folder = config.manifest.parent().map(std::path::Path::to_path_buf);
        let engine = Arc::new(Engine::start(config).await?);
        let serving = Arc::new(Mutex::new(()));
        let mut app = unridden::router(engine.clone());
        if self.prepared_activity {
            ensure!(
                engine.prepared_capability() == Some(CAPABILITY)
                    && unridden::PREPARED_VERSION == COMPILER
                    && engine.profile()["model_id"] == unridden::GLIMMER,
                "the worker did not confirm its advertised activity capability"
            );
            let state = Arc::new(Activity { engine, handle: Mutex::new(None), folder });
            let activity = post(classify).with_state(state).layer(DefaultBodyLimit::max(limit));
            app = app.route(route(), activity);
        }
        let app = app.route_layer(from_fn_with_state((serving, self.prepared_activity), finish_decision));
        axum::serve(tokio::net::UnixListener::bind(self.uds)?, app).await?;
        Ok(())
    }
}

async fn finish_decision(
    State((serving, prepared)): State<(Arc<Mutex<()>>, bool)>,
    req: Request,
    next: Next,
) -> Response {
    if req.method() != Method::POST {
        return next.run(req).await;
    }
    // A disconnected caller releases the host lock before the engine gets its session back.
    // Activity can wait until then, but only detach the decision once it has the turn.
    let turn = if prepared && req.uri().path() == route() {
        serving.lock_owned().await
    } else {
        let Ok(turn) = serving.try_lock_owned() else { return StatusCode::TOO_MANY_REQUESTS.into_response() };
        turn
    };
    tokio::spawn(async move {
        let _turn = turn;
        next.run(req).await
    })
    .await
    .unwrap_or_else(|_| unavailable())
}

struct Activity {
    engine: Arc<Engine>,
    handle: Mutex<Option<PreparedDecision>>,
    folder: Option<PathBuf>,
}

async fn classify(
    State(activity): State<Arc<Activity>>,
    RawQuery(query): RawQuery,
    Json(note): Json<String>,
) -> Response {
    if query != Some(format!("day={}", crate::unridden_run::render_day(|| activity.folder.clone()))) {
        return StatusCode::CONFLICT.into_response();
    }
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

    #[tokio::test]
    #[ignore = "requires an explicit local worker, model and device"]
    async fn prepared_activity_smoke() {
        use crate::decide::Verdict;

        let env = |name| std::env::var(name).unwrap();
        let weights = env("INSPAN_SMOKE_SHA256");
        let config = NativeConfig {
            manifest: env("INSPAN_SMOKE_MANIFEST").into(),
            model: env("INSPAN_SMOKE_MODEL").into(),
            model_sha256: Some(weights.clone()),
            gpu: match env("INSPAN_SMOKE_DEVICE").as_str() {
                "cpu" => false,
                "gpu" => true,
                _ => panic!("choose cpu or gpu"),
            },
            ..Default::default()
        };
        let engine = Arc::new(Engine::start(config).await.unwrap());
        assert_eq!(engine.prepared_capability(), Some(CAPABILITY));
        let state = Arc::new(Activity { engine: engine.clone(), handle: Mutex::new(None), folder: None });
        let notes = ["Running tests for the parser", "Implementing support for a new file format"];
        let day = crate::unridden_run::render_day(|| None);
        let mut seen = [None, None];
        for (i, n) in [0, 1, 1, 0, 1, 0].into_iter().enumerate() {
            if i == 4 {
                let handle = state.handle.lock().await.take().unwrap();
                engine.invalidate(&handle).await.unwrap();
            }
            let response =
                classify(State(state.clone()), RawQuery(Some(format!("day={day}"))), Json(notes[n].into())).await;
            assert_eq!(response.status(), StatusCode::OK);
            let raw = axum::body::to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            let body: Value = serde_json::from_slice(&raw).unwrap();
            let d = &body["diagnostics"][activity::QUESTION_NAME];
            let verdict = crate::unridden_run::smoke_verdict(&raw, &weights);
            let Verdict::Choice { choice, probabilities, .. } = &verdict else { panic!() };
            assert_eq!(probabilities.len(), 6);
            let reused = d["reused_tokens"].as_u64().unwrap();
            let processed = d["processed_tokens"].as_u64().unwrap();
            println!("sample={n} choice={choice} processed={processed} reused={reused}");
            assert_eq!(reused == 0, i == 0 || i == 4);
            let observation = (verdict, d["prompt_sha256"].clone(), d["raw_label_logits"].clone());
            assert_eq!(seen[n].get_or_insert_with(|| observation.clone()), &observation);
        }
        engine.close().await;
        assert_ne!(seen[0].as_ref().unwrap().1, seen[1].as_ref().unwrap().1);
        println!("INSPAN_PREPARED_OK cold=2 warm=4 invalidations=1");
    }

    #[test]
    fn every_ordered_choice_and_instruction_participates_in_the_route() {
        let mut q = QUESTION.clone();
        let original = fingerprint(&q);
        let ordinary = json!(activity::questions().remove(activity::QUESTION_NAME).unwrap());
        assert_eq!(q["criteria"].to_string(), ordinary["criteria"].to_string());
        assert_ne!(original, fingerprint(&ordinary));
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
