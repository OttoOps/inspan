//! A stand-in for `python -m unridden.api.cli serve`, for inspan's tests. It loads no model and touches no GPU.
//! It serves the Unridden v1 routes on the `--uds` socket, reads `fake.json` beside its own path before each
//! answer, and appends what it saw to `launches.jsonl`, `requests.jsonl` and `exits.jsonl` there. With
//! `"helper": true` it starts a shell in its process group that outlives SIGTERM by a second, as Unridden's
//! native backend can, and writes that shell's pid to `helper.pid`. It serves the model ID that `fake.json`'s
//! `apiModels` names for the `--model-sha256` it was started with, else `apiModel`, else Gemma's, and like
//! Unridden it answers a request for any other model with 404 `unknown_model`. It exits at once with 2 when
//! given `--batched`, with 3 when a `--shard` file is missing, and with 4 when given more than one `--shard`, which
//! Unridden's serve would quietly drop to the last.

#[cfg(all(unix, feature = "unridden"))]
mod native_unridden;

#[cfg(unix)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    #[cfg(feature = "unridden")]
    if std::env::args().any(|a| a == "--runtime-dir") {
        return native_unridden::run(&std::env::args().collect::<Vec<_>>());
    }
    fake::main().await;
}

#[cfg(not(unix))]
fn main() {
    std::process::exit(2);
}

#[cfg(unix)]
mod fake {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use axum::Router;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use serde_json::{Value, json};

    const MODEL: &str = "local-gemma-unridden-v1";

    struct Fake {
        dir: PathBuf,
        sha: String,
        busy: AtomicBool,
    }

    impl Fake {
        fn control(&self) -> Value {
            std::fs::read(self.dir.join("fake.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_else(|| json!({}))
        }

        fn model(&self) -> String {
            let c = self.control();
            c["apiModels"][&self.sha].as_str().or(c["apiModel"].as_str()).unwrap_or(MODEL).to_string()
        }
    }

    struct Free<'a>(&'a AtomicBool);

    impl Drop for Free<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }

    fn append(dir: &Path, file: &str, line: Value) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(file)).unwrap();
        writeln!(f, "{line}").unwrap();
    }

    fn error(status: u16, code: &str) -> Response {
        let body = json!({ "error": { "code": code, "message": code, "retryable": status == 429 } });
        (StatusCode::from_u16(status).unwrap(), axum::Json(body)).into_response()
    }

    pub async fn main() {
        let args: Vec<String> = std::env::args().collect();
        let dir = Path::new(&args[0]).parent().unwrap().to_path_buf();
        let arg = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let cwd = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
        append(&dir, "launches.jsonl", json!({ "argv": args, "env": env, "cwd": cwd, "pid": std::process::id() }));
        let fake =
            Arc::new(Fake { dir: dir.clone(), sha: arg("--model-sha256").unwrap_or_default(), busy: false.into() });
        let control = fake.control();
        if let Some(code) = control["exitAtStart"].as_i64() {
            std::process::exit(code as i32);
        }
        if args.iter().any(|a| a == "--batched") {
            std::process::exit(2);
        }
        let shards: Vec<bool> =
            args.windows(2).filter(|w| w[0] == "--shard").map(|w| Path::new(&w[1]).is_file()).collect();
        if shards.len() > 1 {
            std::process::exit(4);
        }
        if shards.into_iter().any(|found| !found) {
            std::process::exit(3);
        }
        if control["helper"] == true {
            let pid = dir.join("helper.pid");
            let script =
                format!("trap 'sleep 1; exit 0' TERM; echo $$ > '{}'; while :; do sleep 0.1; done", pid.display());
            let mut helper = tokio::process::Command::new("sh").args(["-c", &script]).spawn().unwrap();
            tokio::spawn(async move { helper.wait().await });
        }
        tokio::time::sleep(Duration::from_millis(control["startupMs"].as_u64().unwrap_or(0))).await;
        let listener = tokio::net::UnixListener::bind(arg("--uds").expect("--uds")).unwrap();
        let app = Router::new()
            .route("/health", get(health))
            .route("/v1/models", get(models))
            .route("/v1/decisions", post(decisions))
            .with_state(fake);
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        let ignore = control["ignoreTerm"] == true;
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                term.recv().await;
                if ignore {
                    std::future::pending::<()>().await;
                }
            })
            .await
            .unwrap();
        append(&dir, "exits.jsonl", json!({ "pid": std::process::id() }));
    }

    async fn health(State(fake): State<Arc<Fake>>) -> Response {
        match fake.control()["healthStatus"].as_u64() {
            Some(status) => error(status as u16, "unavailable"),
            None => axum::Json(json!({ "status": "ok", "model": fake.model() })).into_response(),
        }
    }

    async fn models(State(fake): State<Arc<Fake>>) -> Response {
        let c = fake.control();
        let primitives = c.get("primitives").cloned().unwrap_or_else(|| json!(["choice", "score", "noul"]));
        axum::Json(json!({ "models": [{
            "id": fake.model(),
            "limits": {
                "protocol_choice_options": 255,
                "backend_options": c["options"].as_u64().unwrap_or(200),
                "score_levels": 10,
                "context_tokens": 2048,
                "questions": 32,
                "request_bytes": 1048576,
                "concurrency": 1
            },
            "capabilities": { "primitives": primitives, "execution": "full_only", "generation": false }
        }]}))
        .into_response()
    }

    async fn decisions(State(fake): State<Arc<Fake>>, body: axum::body::Bytes) -> Response {
        let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        append(
            &fake.dir,
            "requests.jsonl",
            json!({
                "pid": std::process::id(),
                "bytes": body.len(),
                "model": request["model"],
                "questions": request["questions"].as_object().map(|q| q.keys().collect::<Vec<_>>()),
            }),
        );
        let model = fake.model();
        if request["model"].as_str().is_some_and(|asked| asked != model) {
            return error(404, "unknown_model");
        }
        if fake.busy.swap(true, Ordering::SeqCst) {
            return error(429, "busy");
        }
        let _free = Free(&fake.busy);
        let c = fake.control();
        tokio::time::sleep(Duration::from_millis(c["delayMs"].as_u64().unwrap_or(0))).await;
        if let Some(status) = c["status"].as_u64() {
            return error(status as u16, c["code"].as_str().unwrap_or("internal_error"));
        }
        let sha = c["sha256"].as_str().map_or(fake.sha.clone(), str::to_string);
        let mut answers = serde_json::Map::new();
        let mut diagnostics = serde_json::Map::new();
        for (id, q) in request["questions"].as_object().into_iter().flatten() {
            let answer = match q["type"].as_str() {
                Some("choice") => {
                    let keys: Vec<&String> = q["criteria"].as_object().map(|m| m.keys().collect()).unwrap_or_default();
                    let mut probabilities = serde_json::Map::new();
                    for (i, k) in keys.iter().enumerate() {
                        probabilities
                            .insert((*k).clone(), json!(if i == 0 { 0.8 } else { 0.2 / (keys.len() - 1) as f64 }));
                    }
                    json!({ "type": "choice", "choice": keys[0], "probabilities": probabilities, "confidence": 0.8 })
                }
                Some("score") => {
                    let levels = q["criteria"].as_array().cloned().unwrap_or_default();
                    let legend: serde_json::Map<String, Value> =
                        levels.iter().enumerate().map(|(i, l)| (i.to_string(), l.clone())).collect();
                    let probabilities: serde_json::Map<String, Value> =
                        (0..levels.len()).map(|i| (i.to_string(), json!(1.0 / levels.len() as f64))).collect();
                    json!({ "type": "score", "score": 1.0, "legend": legend, "probabilities": probabilities, "confidence": 0.5 })
                }
                _ => json!({ "type": "noul", "noul": 0.9 }),
            };
            answers.insert(id.clone(), answer);
            diagnostics.insert(id.clone(), json!({ "model_sha256": sha }));
            if c["partial"] == true {
                break;
            }
        }
        axum::Json(json!({
            "model": c["answerAs"].as_str().unwrap_or(&model),
            "answers": answers,
            "usage": { "input_tokens": 42, "output_tokens": 0 },
            "diagnostics": diagnostics
        }))
        .into_response()
    }
}
