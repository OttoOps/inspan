#![cfg(unix)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use inspan::config::Config;
use inspan::decide::{Decide, DecideError, DecisionProvider, DecisionsConfig, Query, Verdict};
use inspan::typesafe::Client;
use inspan::unridden::JobStage;
use inspan::unridden_pins::{GEMMA_API_MODEL, LINUX_X64, MACOS_X64, Manifest};
use inspan::unridden_run::{UnriddenRunConfig, UnriddenServer, UnriddenWorker, WorkerState};
use serde_json::{Value, json};

use crate::typesafe::{MARKER, Mock, enabled, noul_answer, ok, start};
use crate::unridden::{Board, Fixture, PAIR_API, RUST_ONLY, rust_only_files};

const SECRET: &str = "private state text";

fn local(keys: &std::path::Path, run: UnriddenRunConfig, activity: bool) -> Config {
    Config {
        typesafe: enabled(keys),
        decisions: DecisionsConfig {
            provider: Some(DecisionProvider::Unridden),
            activity,
            replies: false,
            ask: false,
            launch: false,
            glance: false,
            unridden: run,
        },
        ..Config::default()
    }
}

fn ask() -> Decide {
    let route = Query::Choice {
        instructions: Some(json!("Which team? private question text")),
        criteria: serde_json::from_value(json!({ "billing": "money", "technical": "bugs" })).unwrap(),
    };
    Decide {
        state: json!(SECRET),
        questions: BTreeMap::from([("route".to_string(), route)]),
        rubric: "activity-1".into(),
        deadline: None,
    }
}

struct Local {
    f: Fixture,
    mock: Arc<Mock>,
    client: Arc<Client>,
    _keys: tempfile::TempDir,
}

impl Local {
    async fn new(run: UnriddenRunConfig) -> Local {
        Local::build(run, false).await
    }

    async fn build(run: UnriddenRunConfig, activity: bool) -> Local {
        Local::on(run, activity, None).await
    }

    async fn mac(run: UnriddenRunConfig) -> Local {
        Local::on(run, false, Some(48 << 30)).await
    }

    async fn on(run: UnriddenRunConfig, activity: bool, mac_memory: Option<u64>) -> Local {
        Local::from(run, activity, mac_memory, false).await
    }

    async fn sharded() -> Local {
        Local::from(UnriddenRunConfig::default(), false, None, true).await
    }

    async fn from(mut run: UnriddenRunConfig, activity: bool, mac_memory: Option<u64>, sharded: bool) -> Local {
        if run.server.is_none() {
            run.server = Some(UnriddenServer::Python);
        }
        let keys = tempfile::tempdir().unwrap();
        let config = local(keys.path(), run, activity);
        let f = if sharded { Fixture::sharded(config).await } else { Fixture::with(config).await };
        if let Some(memory) = mac_memory {
            f.on_a_mac(memory);
        }
        let (mock, base) = start(vec![ok(noul_answer())]).await;
        let client = f.h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        link_fake(&f);
        Local { f, mock, client, _keys: keys }
    }

    fn no_hosted_request(&self) {
        assert_eq!(self.client.asked(), 0, "the hosted client was never asked");
        assert_eq!(self.mock.requests(), 0, "zero hosted requests");
        assert_eq!(self.f.h.app.wf.api_usage("typesafe", None).unwrap().calls, 0);
    }
}

fn bin(f: &Fixture) -> PathBuf {
    f.root().join("runtime").join(&f.runtimes()[0]).join("venv").join("bin")
}

fn link_fake(f: &Fixture) {
    let python = bin(f).join("python");
    let _ = std::fs::remove_file(&python);
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_inspan-fake-unridden"), python).unwrap();
}

fn control(f: &Fixture, v: Value) {
    let next = bin(f).join("fake.json.next");
    std::fs::write(&next, v.to_string()).unwrap();
    std::fs::rename(next, bin(f).join("fake.json")).unwrap();
}

fn lines(f: &Fixture, file: &str) -> Vec<Value> {
    std::fs::read_to_string(bin(f).join(file))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[cfg(target_os = "linux")]
fn running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| stat.rsplit_once(')').map(|(_, rest)| rest.split_whitespace().next() != Some("Z")))
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn running(pid: u32) -> bool {
    std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .is_some_and(|stat| !stat.is_empty() && !stat.starts_with('Z'))
}

async fn until(f: &Fixture, state: WorkerState) -> UnriddenWorker {
    until_view(&f.manager, state).await
}

async fn until_view(m: &inspan::unridden::Manager, state: WorkerState) -> UnriddenWorker {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let view = m.worker();
        if view.state == state {
            return view;
        }
        assert!(Instant::now() < deadline, "never {state:?}: {view:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn until_requests(f: &Fixture, n: usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while lines(f, "requests.jsonl").len() < n {
        assert!(Instant::now() < deadline, "the worker never saw request {n}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn ready(l: &Local) -> UnriddenWorker {
    l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    until(&l.f, WorkerState::Ready).await
}

#[tokio::test]
async fn a_local_decision_runs_on_the_worker_with_no_hosted_request_and_no_t3_turn() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    let weights = f.h.app.wf.unridden_installed().unwrap().weights;
    let (t3, downloads) = (f.h.fake.calls(), f.downloads());

    let first = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert_eq!(first.code(), "unavailable");
    assert!(first.to_string().contains("starting"), "{first}");
    let view = until(f, WorkerState::Ready).await;
    assert_eq!((view.model.as_deref(), view.weights.as_deref()), (Some("small"), Some(weights.as_str())));
    assert_eq!(view.device.as_deref(), Some("cpu"));
    assert_eq!(view.limits.unwrap().options, 200);
    assert!(view.pid.is_some_and(alive));

    let decided = f.h.app.wf.decide(ask()).await.unwrap();
    let Verdict::Choice { choice, .. } = &decided.answers["route"] else { panic!("{decided:?}") };
    assert_eq!(choice, "billing");
    assert_eq!(decided.key.provider, "unridden");
    assert_eq!(decided.key.model, GEMMA_API_MODEL);
    assert_eq!(decided.key.weights.as_deref(), Some(weights.as_str()), "the digest tells the two GGUFs apart");
    assert_eq!(decided.key.rubric, "activity-1");

    let usage = f.h.app.wf.api_usage("unridden", None).unwrap();
    assert_eq!((usage.calls, usage.input_tokens), (1, 42));
    assert_eq!(usage.rubrics, [("activity-1".to_string(), 1)].into());
    let calls = f.h.app.store.api_calls("unridden", None).unwrap();
    assert_eq!(calls[0].weights.as_deref(), Some(weights.as_str()));
    l.no_hosted_request();
    assert_eq!(f.h.fake.calls(), t3, "no T3 call");
    assert_eq!(f.downloads(), downloads, "a local decision needs no network");

    let launched = &lines(f, "launches.jsonl")[0];
    let argv: Vec<&str> = launched["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let at = |flag: &str| argv.iter().position(|a| *a == flag).map(|i| argv[i + 1]);
    assert_eq!(&argv[1..5], ["-m", "unridden.api.cli", "serve", "--uds"]);
    assert_eq!(at("--model-sha256"), Some(weights.as_str()));
    assert_eq!(at("--threads"), Some("2"));
    assert!(PathBuf::from(at("--worker").unwrap()).ends_with("sidepull-worker"));
    let manifest = PathBuf::from(at("--manifest").unwrap());
    let build: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    assert_eq!(
        manifest.parent().unwrap().join(build["executable"].as_str().unwrap()),
        PathBuf::from(at("--worker").unwrap())
    );
    assert!(!argv.contains(&"--gpu"), "the CPU worker runs without --gpu");
    let socket = PathBuf::from(at("--uds").unwrap());
    assert!(socket.as_os_str().len() <= 100, "{socket:?}");
    let env = launched["env"].as_object().unwrap();
    assert_eq!(env["CUDA_VISIBLE_DEVICES"], "");
    assert!(env.keys().all(|k| !k.contains("TYPESAFE") && !k.contains("INSPAN")), "{env:?}");
    assert!(!launched["env"].to_string().contains(MARKER));
    assert!(launched["cwd"].as_str().unwrap().ends_with("source"));
    assert_eq!(lines(f, "requests.jsonl").len(), 2, "the warm-up check and the one decision");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(socket.parent().unwrap()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "only this user can reach the socket");
}

#[tokio::test]
async fn the_metal_worker_runs_on_the_gpu_and_its_first_start_compile_stays_outside_requests() {
    let quick = UnriddenRunConfig { timeout_secs: 1, ..Default::default() };
    let l = Local::mac(quick).await;
    let f = &l.f;
    control(f, json!({ "startupMs": 2500 }));
    let first = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert_eq!(first.code(), "unavailable", "the start never runs inside a decision");
    let view = until(f, WorkerState::Ready).await;
    assert_eq!(view.device.as_deref(), Some("Apple GPU (Metal)"));
    let launched = &lines(f, "launches.jsonl")[0];
    let argv: Vec<&str> = launched["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert!(argv.contains(&"--gpu"), "the Metal bundle runs on the CPU without --gpu");
    let at = |flag: &str| argv.iter().position(|a| *a == flag).map(|i| argv[i + 1]);
    assert_eq!(at("--request-timeout"), Some("1"));
    assert_eq!(at("--startup-timeout"), Some("600"), "a start, Metal's kernel compile included, has its own budget");
    assert!(launched["env"].as_object().unwrap().keys().all(|k| !k.starts_with("CUDA_")));
    assert!(f.h.app.wf.decide(ask()).await.is_ok());
    f.manager.unload_worker().await;
    l.no_hosted_request();

    let nvidia = UnriddenRunConfig { device: "GPU-aaaa-1111".into(), ..Default::default() };
    let l = Local::mac(UnriddenRunConfig::default()).await;
    crate::unridden::set_device(&l.f, &nvidia.device).await;
    l.f.manager.start_worker(&nvidia).await;
    let view = until(&l.f, WorkerState::Unavailable).await;
    assert!(view.reason.unwrap().contains("only Linux"));
    assert!(lines(&l.f, "launches.jsonl").is_empty());

    let l = Local::mac(UnriddenRunConfig::default()).await;
    l.f.host.set(|p| p.platform = MACOS_X64.into());
    l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    assert!(until(&l.f, WorkerState::Unavailable).await.reason.unwrap().contains("Rosetta"));
    l.f.host.set(|p| p.platform = LINUX_X64.into());
    l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    assert!(until(&l.f, WorkerState::Unavailable).await.reason.unwrap().contains("not built for linux-x64"));
    l.f.host.set(|p| p.platform = "linux-arm64".into());
    l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    assert!(
        until(&l.f, WorkerState::Unavailable)
            .await
            .reason
            .unwrap()
            .contains("publishes no worker bundle for linux-arm64")
    );
    assert!(lines(&l.f, "launches.jsonl").is_empty(), "a runtime from another platform never starts");
}

#[tokio::test]
async fn busy_timeout_and_unsupported_answers_return_to_the_caller_with_no_hosted_request() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    ready(&l).await;

    control(f, json!({ "status": 429, "code": "busy" }));
    assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err(), DecideError::Busy);
    control(f, json!({ "status": 422, "code": "unsupported_content" }));
    let e = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert_eq!(e.code(), "unsupported");
    control(f, json!({}));
    let sent = lines(f, "requests.jsonl").len();
    let wide = Query::Choice {
        instructions: None,
        criteria: (0..201).map(|i| (format!("o{i}"), json!("private option"))).collect(),
    };
    let e = f.h.app.wf.decide(Decide { questions: BTreeMap::from([("q".into(), wide)]), ..ask() }).await.unwrap_err();
    assert!(e.to_string().contains("2 to 200 options"), "{e}");
    assert_eq!(lines(f, "requests.jsonl").len(), sent, "a request the model can't take is never sent");

    let first = f.h.app.wf.decide(ask());
    tokio::pin!(first);
    assert!(first.as_mut().now_or_never().is_none());
    let busy = f.h.app.wf.decide(ask()).now_or_never().expect("a busy worker answers at once");
    assert_eq!(busy.unwrap_err(), DecideError::Busy, "one decision at a time");
    first.await.unwrap();
    assert_eq!(lines(f, "requests.jsonl").len(), sent + 1, "the busy call never reached the worker");

    control(f, json!({ "delayMs": 3000 }));
    let began = Instant::now();
    let short = Decide { deadline: Some(Duration::from_millis(300)), ..ask() };
    assert_eq!(f.h.app.wf.decide(short).await.unwrap_err(), DecideError::Timeout);
    assert!(began.elapsed() < Duration::from_secs(2), "the call kept its budget: {:?}", began.elapsed());

    let deadline = Instant::now() + Duration::from_secs(5);
    let usage = loop {
        let usage = f.h.app.wf.api_usage("unridden", None).unwrap();
        if usage.outcomes.contains_key("timeout") || Instant::now() >= deadline {
            break usage;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    for (outcome, n) in [("busy", 1), ("unsupported", 1), ("timeout", 1), ("ok", 1)] {
        assert_eq!(usage.outcomes.get(outcome), Some(&n), "{outcome}: {:?}", usage.outcomes);
    }
    for e in [DecideError::Busy, DecideError::Timeout, DecideError::Stale] {
        assert!(!e.to_string().contains("private"));
    }
    l.no_hosted_request();
}

async fn switch_across_device_reload(path: &str, during_spawn: bool) -> Board {
    let f = crate::unridden::mixed_gpus("GPU-1").await;
    crate::unridden::set_server(&f, UnriddenServer::Python).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    link_fake(&f);
    f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
    assert!(until(&f, WorkerState::Ready).await.device.unwrap().starts_with("GPU 1"));
    let b = Board::on(f).await;
    let (started, finish) = b.f.host.hold_gpus();
    let reload = async {
        let (mut started, mut finish) = (started, finish);
        for _ in 0..if during_spawn { 2 } else { 1 } {
            started.await.unwrap();
            let next = b.f.host.hold_gpus();
            finish.send(()).unwrap();
            (started, finish) = next;
        }
        started.await.unwrap();
        crate::unridden::set_device(&b.f, "cpu").await;
        finish.send(()).unwrap();
    };
    let url = format!("/api/settings/unridden/{path}");
    let switch = b.send("PUT", &url, Some(json!({"model":"large"})));
    let ((code, _), ()) =
        tokio::time::timeout(Duration::from_secs(15), async { tokio::join!(switch, reload) }).await.unwrap();
    assert_eq!(code, 200);
    b
}

#[tokio::test]
async fn model_switch_uses_the_latest_device_after_activation() {
    let b = switch_across_device_reload("active", false).await;
    let worker = until(&b.f, WorkerState::Ready).await;
    b.f.manager.shutdown_worker().await;
    assert_eq!(worker.model.as_deref(), Some("large"));
    assert_eq!(worker.device.as_deref(), Some("cpu"));
}

#[tokio::test]
async fn model_switch_recovers_when_the_device_changes_during_discovery() {
    let b = switch_across_device_reload("worker/model", true).await;
    let worker = until(&b.f, WorkerState::Ready).await;
    b.f.manager.shutdown_worker().await;
    assert_eq!(worker.model.as_deref(), Some("large"));
    assert_eq!(worker.device.as_deref(), Some("cpu"));
    assert_eq!(lines(&b.f, "launches.jsonl").len(), 2);
}

#[tokio::test]
async fn a_launch_rechecks_the_weights_after_a_quant_swap_during_discovery() {
    launch_across_swap((12, 0)).await;
    launch_across_swap((8, 9)).await;
}

async fn launch_across_swap(compute: (u32, u32)) {
    let f = Fixture::quanted(Fixture::with_python_config(Config::default())).await;
    crate::unridden::on_blackwell(&f);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    f.host.gpus.lock().unwrap().as_mut().unwrap()[0].compute = Some(compute);
    link_fake(&f);
    control(&f, json!({ "apiModel": crate::unridden::DUO_API }));
    let old = f.manager.installed().unwrap().weights;
    let other = f.twin(f.manifest.clone());
    let (started, finish) = f.host.hold_gpus();
    let swap = async {
        started.await.unwrap();
        other.install("duo", Some(inspan::unridden_pins::UD_Q4_K_XL)).await.unwrap();
        assert_eq!(other.wait().await.unwrap().stage, JobStage::Done);
        finish.send(()).unwrap();
    };
    let cfg = f.h.app.wf.unridden_run_config();
    tokio::join!(f.manager.start_worker(&cfg), swap);
    let ready = until(&f, WorkerState::Ready).await;
    f.manager.shutdown_worker().await;
    let new = other.installed().unwrap().weights;
    assert_ne!(new, old);
    assert_eq!(ready.weights.as_deref(), Some(new.as_str()));
    assert_eq!(lines(&f, "launches.jsonl").len(), 1);
}

#[tokio::test]
async fn a_stale_device_refusal_cannot_latch_a_failure_before_discovery() {
    let f = crate::unridden::mixed_gpus("GPU-1").await;
    crate::unridden::set_server(&f, UnriddenServer::Python).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    link_fake(&f);
    crate::unridden::set_device(&f, "auto").await;
    let stale = f.h.app.wf.unridden_run_config();
    *f.host.gpus.lock().unwrap() = None;
    crate::unridden::set_device(&f, "cpu").await;
    let worker = f.manager.start_worker(&stale).await;
    assert_ne!(worker.state, WorkerState::Unavailable, "{worker:?}");
    let ready = until(&f, WorkerState::Ready).await;
    f.manager.shutdown_worker().await;
    assert_eq!(ready.device.as_deref(), Some("cpu"));
    assert_eq!(lines(&f, "launches.jsonl").len(), 1);
}

#[tokio::test]
async fn repair_clears_an_obsolete_launch_failure_but_preserves_an_explicit_stop() {
    for stop in [false, true] {
        let f = crate::unridden::mixed_gpus("GPU-1").await;
        crate::unridden::set_server(&f, UnriddenServer::Python).await;
        assert_eq!(f.install("duo").await.stage, JobStage::Done);
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        link_fake(&f);
        crate::unridden::set_device(&f, "auto").await;
        *f.host.gpus.lock().unwrap() = None;
        let worker = f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
        assert_eq!(worker.state, WorkerState::Unavailable);
        if stop {
            f.manager.stop_worker().await;
        }
        f.host.set(|p| p.compute = Some((8, 9)));
        *f.host.gpus.lock().unwrap() = Some(vec![inspan::unridden_run::Gpu {
            index: 0,
            uuid: "GPU-0".into(),
            compute: Some((8, 9)),
            name: "Ada".into(),
        }]);
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        let repaired = f.manager.worker();
        assert_eq!(repaired.model.as_deref(), Some("small"));
        assert_eq!(repaired.state, if stop { WorkerState::Stopped } else { WorkerState::Installed }, "{repaired:?}");
        assert!(lines(&f, "launches.jsonl").is_empty());
    }
}

#[tokio::test]
async fn a_second_device_conflict_leaves_the_worker_idle_for_the_next_request() {
    let f = crate::unridden::mixed_gpus("GPU-1").await;
    crate::unridden::set_server(&f, UnriddenServer::Python).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    link_fake(&f);
    let (started, finish) = f.host.hold_gpus();
    let reload = async {
        started.await.unwrap();
        let (again, release) = f.host.hold_gpus();
        crate::unridden::set_device(&f, "1").await;
        finish.send(()).unwrap();
        again.await.unwrap();
        crate::unridden::set_device(&f, "cpu").await;
        release.send(()).unwrap();
    };
    let cfg = f.h.app.wf.unridden_run_config();
    let (worker, ()) =
        tokio::time::timeout(Duration::from_secs(15), async { tokio::join!(f.manager.start_worker(&cfg), reload) })
            .await
            .unwrap();
    assert_eq!(worker.state, WorkerState::Installed, "{worker:?}");
    assert!(lines(&f, "launches.jsonl").is_empty());
    f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
    let ready = until(&f, WorkerState::Ready).await;
    f.manager.shutdown_worker().await;
    assert_eq!(ready.device.as_deref(), Some("cpu"));
    assert_eq!(lines(&f, "launches.jsonl").len(), 1);
}

#[tokio::test]
async fn an_answer_that_arrives_after_a_model_switch_is_dropped_as_stale() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    let first = ready(&l).await;
    assert_eq!(first.model.as_deref(), Some("small"));

    control(f, json!({ "delayMs": 800 }));
    let app = f.h.app.clone();
    let asked = tokio::spawn(async move { app.wf.decide(ask()).await });
    until_requests(f, 2).await;
    let cfg = f.h.app.wf.unridden_run_config();
    f.manager.switch_worker("large", &cfg).await.unwrap();
    assert_eq!(asked.await.unwrap().unwrap_err(), DecideError::Stale);

    control(f, json!({}));
    let second = until(f, WorkerState::Ready).await;
    assert_eq!(second.model.as_deref(), Some("large"));
    assert_ne!(second.weights, first.weights);
    let launches = lines(f, "launches.jsonl");
    assert_eq!(launches.len(), 2);
    assert!(launches[1]["argv"].to_string().contains(second.weights.as_deref().unwrap()));
    assert!(lines(f, "exits.jsonl").iter().any(|e| e["pid"] == first.pid.unwrap()), "the old worker exited");
    assert!(!alive(first.pid.unwrap()));
    let decided = f.h.app.wf.decide(ask()).await.unwrap();
    assert_eq!(decided.key.weights, second.weights);
    let usage = f.h.app.wf.api_usage("unridden", None).unwrap();
    assert_eq!(usage.outcomes.get("stale"), Some(&1));
    l.no_hosted_request();
}

#[tokio::test]
async fn weights_other_than_the_pin_stop_the_worker() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    control(f, json!({ "sha256": "0".repeat(64) }));
    f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
    let view = until(f, WorkerState::Unavailable).await;
    assert!(view.reason.as_deref().unwrap().contains("pinned digest"), "{view:?}");
    assert_eq!(view.pid, None);
    let pid = lines(f, "launches.jsonl")[0]["pid"].as_u64().unwrap() as u32;
    let deadline = Instant::now() + Duration::from_secs(20);
    while alive(pid) {
        assert!(Instant::now() < deadline, "inspan stopped the worker it started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let e = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert!(e.to_string().contains("pinned digest"), "{e}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(lines(f, "launches.jsonl").len(), 1, "a failed worker waits for Settings to start it again");
    l.no_hosted_request();
}

#[tokio::test]
async fn a_worker_that_exits_is_reported_and_a_lifecycle_runs_through_the_routes() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let b = Board::on(l.f).await;
    let f = &b.f;
    let routes = [
        ("GET", "/api/settings/unridden/worker"),
        ("POST", "/api/settings/unridden/worker/start"),
        ("POST", "/api/settings/unridden/worker/stop"),
        ("POST", "/api/settings/unridden/worker/unload"),
        ("PUT", "/api/settings/unridden/worker/model"),
        ("POST", "/api/settings/unridden/test"),
    ];
    for (method, path) in routes {
        let body = json!({ "model": "small" });
        let foreign = b.req(method, path).json(&body).header("X-Inspan-CSRF", &f.h.app.csrf);
        let foreign = foreign.header("origin", "https://evil.example");
        assert_eq!(foreign.send().await.unwrap().status(), 403, "{method} {path} from another origin");
        if method != "GET" {
            assert_eq!(b.req(method, path).json(&body).send().await.unwrap().status(), 403, "{method} {path}");
        }
    }
    assert!(lines(f, "launches.jsonl").is_empty(), "a refused request starts nothing");

    control(f, json!({ "exitAtStart": 3 }));
    let (status, view) = b.send("POST", "/api/settings/unridden/worker/start", None).await;
    assert_eq!((status, view["state"].as_str()), (202, Some("starting")), "{view}");
    let crashed = until(f, WorkerState::Unavailable).await;
    assert!(crashed.reason.unwrap().contains("exited"));
    assert!(f.h.app.wf.decide(ask()).await.unwrap_err().to_string().contains("exited"));

    control(f, json!({}));
    let (_, view) = b.send("POST", "/api/settings/unridden/worker/unload", None).await;
    assert_eq!(view["state"], "installed");
    let (_, view) = b.send("POST", "/api/settings/unridden/worker/start", None).await;
    assert_eq!(view["state"], "starting");
    let ready = until(f, WorkerState::Ready).await;
    let (status, tested) = b.send("POST", "/api/settings/unridden/test", None).await;
    assert_eq!(status, 200);
    assert_eq!(tested["ok"], true, "{tested}");
    assert_eq!(tested["answers"]["route"]["choice"], "billing");
    assert!(tested["latencyMs"].is_u64());
    assert_eq!(tested["worker"]["state"], "ready");

    let (_, view) = b.send("POST", "/api/settings/unridden/worker/unload", None).await;
    assert_eq!((view["state"].as_str(), &view["pid"]), (Some("installed"), &Value::Null));
    assert!(!alive(ready.pid.unwrap()));
    assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
    until(f, WorkerState::Ready).await;

    let (_, view) = b.send("POST", "/api/settings/unridden/worker/stop", None).await;
    assert_eq!(view["state"], "stopped");
    let launched = lines(f, "launches.jsonl").len();
    let e = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert!(e.to_string().contains("stopped"), "{e}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(lines(f, "launches.jsonl").len(), launched, "a stopped worker stays stopped");
    let (_, tested) = b.send("POST", "/api/settings/unridden/test", None).await;
    assert_eq!((tested["ok"].as_bool(), tested["code"].as_str()), (Some(false), Some("unavailable")));
    let (status, _) = b.send("PUT", "/api/settings/unridden/worker/model", Some(json!({ "model": "nope" }))).await;
    assert_eq!(status, 404);
    let (status, view) = b.send("PUT", "/api/settings/unridden/worker/model", Some(json!({ "model": "small" }))).await;
    assert_eq!((status, view["state"].as_str()), (200, Some("stopped")), "switching never starts a stopped worker");
}

#[tokio::test]
async fn the_launcher_prefix_runs_the_worker_and_a_gpu_the_cpu_build_cannot_use_is_refused() {
    let lane = UnriddenRunConfig { launcher: vec!["env".into(), "LANE=granted".into()], ..Default::default() };
    let l = Local::new(lane).await;
    ready(&l).await;
    assert_eq!(lines(&l.f, "launches.jsonl")[0]["env"]["LANE"], "granted");

    let gpu = UnriddenRunConfig { device: "1".into(), ..Default::default() };
    let l = Local::new(UnriddenRunConfig::default()).await;
    crate::unridden::set_device(&l.f, &gpu.device).await;
    l.f.manager.start_worker(&gpu).await;
    let view = until(&l.f, WorkerState::Unavailable).await;
    assert!(view.reason.unwrap().contains("CPU build"));
    assert!(lines(&l.f, "launches.jsonl").is_empty());
}

#[tokio::test]
async fn removal_stops_the_worker_and_a_process_inspan_did_not_start_is_left_alone() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    let mut outsider = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    std::fs::write(f.root().join("worker.log"), "not inspan's").unwrap();
    let view = ready(&l).await;
    let launched = &lines(f, "launches.jsonl")[0];
    let argv = launched["argv"].as_array().unwrap();
    let uds = argv.iter().position(|a| a == "--uds").unwrap();
    let dir = PathBuf::from(argv[uds + 1].as_str().unwrap()).parent().unwrap().to_path_buf();
    let log = std::fs::metadata(dir.join("worker.log")).unwrap();
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&log.permissions()) & 0o777, 0o600);
    f.manager.stop_worker().await;
    f.manager.unload_worker().await;
    assert!(!alive(view.pid.unwrap()));
    let again = ready(&l).await;
    let relaunched = &lines(f, "launches.jsonl")[1];
    let argv = relaunched["argv"].as_array().unwrap();
    let uds = argv.iter().position(|a| a == "--uds").unwrap();
    let last = PathBuf::from(argv[uds + 1].as_str().unwrap()).parent().unwrap().to_path_buf();
    assert!(last.exists());
    f.manager.remove_model("small").await.unwrap();
    assert!(!alive(again.pid.unwrap()), "the worker stopped before its weights went");
    let gone = f.manager.worker();
    assert_eq!(gone.state, WorkerState::Unavailable);
    assert!(gone.reason.unwrap().contains("not installed"));
    f.manager.remove_all().await.unwrap();
    assert!(
        !f.root().join("run").exists() && !dir.exists() && !last.exists(),
        "the socket folders went with the worker"
    );
    assert_eq!(std::fs::read_to_string(f.root().join("worker.log")).unwrap(), "not inspan's");
    assert!(alive(outsider.id()), "inspan never signals a process it did not start");
    outsider.kill().unwrap();
    outsider.wait().unwrap();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn a_stop_waits_for_every_process_in_the_workers_group() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    control(f, json!({ "helper": true }));
    ready(&l).await;
    let pid: u32 = std::fs::read_to_string(bin(f).join("helper.pid")).unwrap().trim().parse().unwrap();
    assert!(running(pid));
    f.manager.unload_worker().await;
    assert!(!running(pid), "the stop returned only after the worker's whole group exited");
}

#[tokio::test]
async fn a_backend_that_stops_retires_the_launch_so_settings_can_start_it_again() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    ready(&l).await;
    control(f, json!({ "delayMs": 3000 }));
    let short = Decide { deadline: Some(Duration::from_millis(300)), ..ask() };
    assert_eq!(f.h.app.wf.decide(short).await.unwrap_err(), DecideError::Timeout);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(f.manager.worker().state, WorkerState::Ready, "the backend still answers after the feature gave up");
    control(f, json!({ "delayMs": 3000, "healthStatus": 529 }));
    let view = until(f, WorkerState::Unavailable).await;
    assert!(view.reason.unwrap().contains("backend stopped"));

    control(f, json!({}));
    f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
    until(f, WorkerState::Ready).await;
    control(f, json!({ "status": 529, "code": "unavailable" }));
    assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
    let view = until(f, WorkerState::Unavailable).await;
    assert!(view.reason.unwrap().contains("backend stopped"));
    assert_eq!(lines(f, "launches.jsonl").len(), 2);
    l.no_hosted_request();
}

#[tokio::test]
async fn an_answer_that_skips_a_question_is_refused() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    ready(&l).await;
    control(f, json!({ "partial": true }));
    let two = Query::Noul { instructions: Some(json!("Is it urgent?")), yes: None, no: None };
    let mut questions = ask().questions;
    questions.insert("urgent".into(), two);
    let e = f.h.app.wf.decide(Decide { questions, ..ask() }).await.unwrap_err();
    assert!(e.to_string().contains("does not match"), "{e}");
    l.no_hosted_request();
}

#[tokio::test]
async fn a_decision_retries_startup_after_cleanup_releases_the_worker_lease() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    let lease = std::fs::File::open(f.root().join(".worker.inspan-lock")).unwrap();
    lease.lock().unwrap();
    let worker = f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
    assert_eq!(worker.state, WorkerState::Unavailable);
    let reason = worker.reason.unwrap();
    let test = f.manager.test_worker(&f.h.app.wf.unridden_run_config()).await;
    assert!(test.message.unwrap().contains(&reason));
    let decision = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert!(decision.to_string().contains(&reason), "{decision}");
    lease.unlock().unwrap();

    assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
    until(f, WorkerState::Ready).await;
    f.manager.shutdown_worker().await;
    assert_eq!(lines(f, "launches.jsonl").len(), 1);
}

#[tokio::test]
async fn a_second_service_on_the_folder_neither_starts_a_worker_nor_removes_files_one_uses() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    let view = ready(&l).await;
    #[cfg(target_os = "linux")]
    {
        let fds = std::fs::read_dir(format!("/proc/{}/fd", view.pid.unwrap())).unwrap();
        let held = fds.flatten().filter_map(|fd| std::fs::read_link(fd.path()).ok());
        let held: Vec<PathBuf> = held.collect();
        assert!(
            held.iter().any(|p| p.ends_with(".worker.inspan-lock")),
            "the worker holds the folder's lock itself, so it outlives inspan: {held:?}"
        );
    }
    let other = f.twin(f.manifest.clone());
    other.start_worker(&UnriddenRunConfig { server: Some(UnriddenServer::Python), ..Default::default() }).await;
    let refused = until_view(&other, WorkerState::Unavailable).await;
    assert!(refused.reason.unwrap().contains("another inspan service"), "one worker per folder");
    assert!(matches!(other.remove_all().await, Err(inspan::unridden::Refused::Busy)));
    assert!(matches!(other.remove_model("small").await, Err(inspan::unridden::Refused::Busy)));
    assert!(alive(view.pid.unwrap()), "the other service left the running worker alone");
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    f.manager.remove_model("large").await.unwrap();
    assert!(alive(view.pid.unwrap()), "removing a model the worker doesn't run leaves it running");
    assert_eq!(lines(f, "launches.jsonl").len(), 1);
    f.manager.unload_worker().await;
    other.remove_all().await.unwrap();
}

#[tokio::test]
async fn after_shutdown_nothing_starts_the_worker_and_test_never_restarts_it() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let f = &l.f;
    ready(&l).await;
    let cfg = f.h.app.wf.unridden_run_config();
    f.manager.shutdown_worker().await;
    assert_eq!(f.manager.worker().state, WorkerState::Stopped);
    f.manager.start_worker(&cfg).await;
    assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(f.manager.worker().state, WorkerState::Stopped);
    assert_eq!(lines(f, "launches.jsonl").len(), 1, "no launch after shutdown");
}

#[tokio::test]
async fn an_activity_label_from_the_local_model_shows_on_the_board() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    ready(&l).await;
    let (mock, client) = (l.mock, l.client);
    let b = Board::on(l.f).await;
    b.f.h
        .exec_as(
            "t1",
            r#"async () => {
                await wf.join({ parent: "board", label: "widgets#12", role: "ticket" });
                return wf.send({ kind: "note", body: "Implementing the new parser module" });
            }"#,
        )
        .await;
    b.f.h.app.wf.wait_activity_idle().await;
    let (status, state) = b.send("GET", "/api/state", None).await;
    assert_eq!(status, 200);
    assert!(state["feed"][0]["activity"].is_string(), "the label is read under the key it was stored with: {state}");
    assert_eq!(state["feed"][0]["activity"], state["tree"][0]["latest"]["activity"]);
    assert_eq!(lines(&b.f, "requests.jsonl").len(), 2, "one warmup and one label");
    assert_eq!(client.asked(), 0);
    assert_eq!(mock.requests(), 0);
}

#[tokio::test]
async fn a_wait_label_from_the_local_model_shows_on_the_board_with_no_hosted_request() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    ready(&l).await;
    let (mock, client) = (l.mock, l.client);
    l.f.h.app.wf.set_wait_scan_every(Some(Duration::from_millis(50)));
    let b = Board::on(l.f).await;
    b.f.h.fake.put(inspan::fake::thread("t1", "idle", "2026-11-17T12:00:00Z"));
    b.f.h.wf("t1", "join", json!({ "parent": "board", "label": "widgets#12", "role": "ticket" })).await;
    b.f.h.wf("t1", "gate", json!({ "open": "waiting for the security team to sign off" })).await;
    let mut state = Value::Null;
    for _ in 0..300 {
        state = b.send("GET", "/api/state", None).await.1;
        if !state["tree"][0]["inferredWait"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        state["tree"][0]["inferredWait"],
        json!({ "reason": "external_approval", "provider": "unridden" }),
        "the server's own follower asks: {state}"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    tokio::time::timeout(Duration::from_secs(15), b.f.h.app.wf.wait_labels_idle()).await.unwrap();
    assert_eq!(lines(&b.f, "requests.jsonl").len(), 2, "one warmup and one wait label across scans");
    assert_eq!(client.asked(), 0);
    assert_eq!(mock.requests(), 0);
}

#[tokio::test]
async fn a_wait_that_changes_while_the_local_worker_is_busy_is_never_sent() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    ready(&l).await;
    let (mock, client) = (l.mock, l.client);
    l.f.h.app.wf.set_wait_scan_every(Some(Duration::from_secs(3600)));
    let b = Board::on(l.f).await;
    b.f.h.fake.put(inspan::fake::thread("t1", "idle", "2026-11-17T12:00:00Z"));
    b.f.h.wf("t1", "join", json!({ "parent": "board", "label": "widgets#12", "role": "ticket" })).await;
    b.f.h.wf("t1", "gate", json!({ "open": "waiting for the security team to sign off" })).await;
    control(&b.f, json!({ "delayMs": 1500 }));
    let m = b.f.manager.clone();
    let cfg = b.f.h.app.wf.unridden_run_config();
    let test = tokio::spawn(async move { m.test_worker(&cfg).await });
    until_requests(&b.f, 2).await;
    control(&b.f, json!({}));
    b.f.h.app.wf.scan_waits();
    let deadline = Instant::now() + Duration::from_secs(10);
    while b.f.h.app.wf.wait_metrics().calls == 0 {
        assert!(Instant::now() < deadline, "the wait was never asked about");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    b.f.h.wf("t1", "gate", json!({ "open": "waiting for the design review" })).await;
    assert!(test.await.unwrap().ok);
    tokio::time::timeout(Duration::from_secs(15), b.f.h.app.wf.wait_labels_idle()).await.unwrap();
    assert_eq!(lines(&b.f, "requests.jsonl").len(), 2, "one warmup and one worker test, and no wait label");
    assert_eq!(b.f.h.app.wf.wait_metrics().stale_discarded, 1);
    assert_eq!(client.asked(), 0);
    assert_eq!(mock.requests(), 0);
    b.f.manager.shutdown_worker().await;
}

async fn glancing(l: Local, activity: bool) -> (Board, Arc<Mock>, Arc<Client>, tempfile::TempDir) {
    let wf = &l.f.h.app.wf;
    let decisions =
        json!({ "provider": "unridden", "activity": activity, "glance": true, "unridden": wf.unridden_run_config() });
    std::fs::write(l.f.h.dir.path().join("inspan-config.json"), json!({ "decisions": decisions }).to_string()).unwrap();
    wf.reload_config().await.unwrap();
    wf.set_wait_scan_every(Some(Duration::from_secs(3600)));
    wf.set_sense_scan_every(Some(Duration::from_secs(3600)));
    let Local { f, mock, client, _keys } = l;
    let b = Board::on(f).await;
    b.send("GET", "/api/state", None).await;
    (b, mock, client, _keys)
}

async fn file_report(f: &Fixture, number: u64, title: &str) {
    let args = json!({ "url": format!("https://github.com/acme/widgets/issues/{number}"), "title": title });
    crate::common::result(&f.h.exec_as("filer", &format!("async () => wf.issue({args})")).await);
}

fn asked_for(f: &Fixture) -> Vec<String> {
    lines(f, "requests.jsonl").iter().map(|r| r["questions"][0].as_str().unwrap().to_string()).collect()
}

async fn glance_idle(f: &Fixture) {
    tokio::time::timeout(Duration::from_secs(20), f.h.app.wf.sense_idle()).await.unwrap();
}

#[tokio::test]
async fn glance_judgments_from_the_local_model_show_with_no_hosted_request() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    ready(&l).await;
    let (b, mock, client, _keys) = glancing(l, false).await;
    file_report(&b.f, 41, "Import crashes").await;
    file_report(&b.f, 42, "Show van positions on the parcel map").await;
    let warm = lines(&b.f, "requests.jsonl").len();
    b.f.h.app.wf.scan_sense();
    glance_idle(&b.f).await;
    let state = b.send("GET", "/api/state", None).await.1;
    assert_eq!(state["sense"]["provider"], "unridden", "{state}");
    assert_eq!(state["sense"]["reports"].as_object().unwrap().len(), 2, "{state}");
    assert_eq!(
        state["sense"]["names"],
        json!({ "Show van positions on the parcel map": "Show van positions" }),
        "{state}"
    );
    b.f.h.app.wf.scan_sense();
    glance_idle(&b.f).await;
    assert_eq!(asked_for(&b.f)[warm..], ["report", "report", "name"], "one request each");
    let metrics = b.f.h.app.wf.sense_metrics();
    assert_eq!((metrics.calls, metrics.answered, metrics.errors), (3, 3, 0), "the worker was never found busy");
    assert_eq!((client.asked(), mock.requests()), (0, 0));
    b.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn activity_and_waits_go_before_queued_glance_judgments_on_the_local_worker() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    ready(&l).await;
    let (b, mock, client, _keys) = glancing(l, true).await;
    let wf = &b.f.h.app.wf;
    for n in 1..=3 {
        file_report(&b.f, 40 + n, &format!("Import {n} crashes")).await;
    }
    crate::board::join_board(&b.f.h, "t1", "widgets#12").await;
    b.f.h.fake.put(inspan::fake::thread("t2", "idle", "2026-11-17T12:00:00Z"));
    b.f.h.wf("t2", "join", json!({ "parent": "board", "label": "widgets#13", "role": "ticket" })).await;
    b.f.h.wf("t2", "gate", json!({ "open": "waiting for the security team to sign off" })).await;
    wf.wait_activity_idle().await;
    let before = lines(&b.f, "requests.jsonl").len();
    control(&b.f, json!({ "delayMs": 400 }));
    wf.scan_sense();
    until_requests(&b.f, before + 1).await;
    let handle = b.f.h.app.store.msg_new("t1", "board", "note", "Running the tests", crate::common::T0).unwrap();
    wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
    wf.scan_waits();
    until_requests(&b.f, before + 2).await;
    control(&b.f, json!({}));
    wf.wait_activity_idle().await;
    glance_idle(&b.f).await;
    let asked = asked_for(&b.f)[before..].to_vec();
    assert_eq!(asked.len(), 5, "{asked:?}");
    assert_eq!(asked[0], "report");
    assert_eq!(asked[3..], ["report", "report"], "the note and the wait went ahead of the queued titles: {asked:?}");
    assert_eq!(wf.sense_metrics().answered, 3);
    assert_eq!(wf.activity_metrics().labeled, 1);
    assert_eq!(wf.wait_metrics().labeled, 1);
    assert_eq!((client.asked(), mock.requests()), (0, 0));
    b.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn a_direct_question_waits_for_a_glance_judgment_instead_of_failing_busy() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    ready(&l).await;
    let (b, _mock, client, _keys) = glancing(l, false).await;
    let wf = &b.f.h.app.wf;
    file_report(&b.f, 41, "Import crashes").await;
    let before = lines(&b.f, "requests.jsonl").len();
    control(&b.f, json!({ "delayMs": 600 }));
    wf.scan_sense();
    until_requests(&b.f, before + 1).await;
    control(&b.f, json!({}));
    wf.decide(ask()).await.unwrap();
    assert_eq!(asked_for(&b.f)[before..], ["report", "route"]);
    glance_idle(&b.f).await;
    assert_eq!(wf.sense_metrics().answered, 1);

    file_report(&b.f, 42, "Export crashes").await;
    control(&b.f, json!({ "delayMs": 900 }));
    wf.scan_sense();
    until_requests(&b.f, before + 3).await;
    let short = Decide { deadline: Some(Duration::from_millis(150)), ..ask() };
    assert_eq!(wf.decide(short).await.unwrap_err(), DecideError::Busy, "its own budget still bounds the wait");
    control(&b.f, json!({}));
    glance_idle(&b.f).await;
    assert_eq!(client.asked(), 0);
    b.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn activity_worker_owner_picks_up_a_note_from_another_server() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    ready(&l).await;
    let b = Board::on(l.f).await;
    assert_eq!(b.send("GET", "/api/state", None).await.0, 200);
    b.f.h.app.wf.wait_activity_idle().await;
    let peer = b.f.h.peer();
    peer.wf.set_unridden(inspan::unridden::Manager::with(b.f.root(), b.f.manifest.clone(), b.f.host.clone()));
    crate::board::join_board(&b.f.h, "t1", "widgets#12").await;
    let handle = peer.store.msg_new("t1", "board", "note", "Reviewing the new parser", crate::common::T0).unwrap();
    peer.wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
    peer.wf.wait_activity_idle().await;
    assert_eq!(peer.wf.activity_metrics().labeled, 0);
    until_requests(&b.f, 2).await;
    b.f.h.app.wf.wait_activity_idle().await;
    assert_eq!(b.f.h.app.wf.activity_metrics().labeled, 1);
    assert!(peer.wf.feed(10).unwrap().iter().any(|m| m["handle"] == handle && m["activity"].is_string()));
    assert_eq!(lines(&b.f, "launches.jsonl").len(), 1);
    assert_eq!(lines(&b.f, "requests.jsonl").len(), 2);
    assert_eq!(l.client.asked(), 0);
    b.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn activity_stdio_worker_owner_backfills_then_follows_new_notes_until_eof() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    ready(&l).await;
    let h = &l.f.h;
    crate::board::join_board(h, "t1", "widgets#12").await;
    let peer = h.peer();
    let initial = peer.store.msg_new("t1", "board", "note", "Reviewing tests", crate::common::T0).unwrap();
    let (writer, input) = tokio::io::duplex(64);
    let mut stdio = Box::pin(inspan::server::stdio_from(Some(h.app.clone()), None, input));
    assert!(stdio.as_mut().now_or_never().is_none());
    let task = tokio::spawn(stdio);
    h.app.wf.wait_activity_idle().await;
    assert!(h.app.wf.feed(10).unwrap().iter().any(|m| m["handle"] == initial && m["activity"].is_string()));
    let handle = peer.store.msg_new("t1", "board", "note", "Testing the parser", crate::common::T0).unwrap();
    until_requests(&l.f, 3).await;
    h.app.wf.wait_activity_idle().await;
    assert!(h.app.wf.feed(10).unwrap().iter().any(|m| m["handle"] == handle && m["activity"].is_string()));
    drop(writer);
    tokio::time::timeout(Duration::from_secs(2), task).await.unwrap().unwrap().unwrap();
    l.no_hosted_request();
    l.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn activity_backfill_waits_for_local_startup_and_reuses_each_weights_specific_label() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    assert_eq!(l.f.install("large").await.stage, JobStage::Done);
    let h = &l.f.h;
    crate::board::join_board(h, "t1", "widgets#12").await;
    let mut handles = Vec::new();
    for i in 0..6 {
        handles
            .push(h.app.store.msg_new("t1", "board", "note", &format!("Running test {i}"), crate::common::T0).unwrap());
    }
    let b = Board::on(l.f).await;
    let wf = &b.f.h.app.wf;
    assert_eq!(b.send("GET", "/api/state", None).await.0, 200);
    tokio::time::timeout(Duration::from_secs(15), wf.wait_activity_idle()).await.unwrap();
    assert_eq!(wf.activity_metrics().labeled, 6);
    for handle in &handles {
        wf.classify_activity_for_test(handle, inspan::activity::RUBRIC);
    }
    wf.wait_activity_idle().await;
    assert_eq!(lines(&b.f, "requests.jsonl").len(), 7, "one warmup and six labels");
    for (path, model) in [("active", "large"), ("worker/model", "small")] {
        let url = format!("/api/settings/unridden/{path}");
        assert_eq!(b.send("PUT", &url, Some(json!({"model":model}))).await.0, 200);
        until(&b.f, WorkerState::Ready).await;
        wf.wait_activity_idle().await;
        assert_eq!(wf.api_usage("unridden", None).unwrap().calls, 12);
        assert_eq!(wf.feed(50).unwrap().iter().filter(|r| r["activity"].is_string()).count(), 6);
    }
    assert_eq!(l.client.asked(), 0);
    b.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn activity_backfills_when_the_first_local_model_becomes_available() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    l.f.manager.remove_model("small").await.unwrap();
    let h = &l.f.h;
    crate::board::join_board(h, "t1", "widgets#12").await;
    h.app.store.msg_new("t1", "board", "note", "Running tests", crate::common::T0).unwrap();
    let b = Board::on(l.f).await;
    assert_eq!(b.send("GET", "/api/state", None).await.0, 200);
    b.f.h.app.wf.wait_activity_idle().await;
    assert_eq!(b.f.h.app.wf.activity_metrics().labeled, 0);
    let (status, _) = b.send("POST", "/api/settings/unridden/install", Some(json!({"model":"small"}))).await;
    assert_eq!(status, 202);
    assert_eq!(b.f.manager.wait().await.unwrap().stage, JobStage::Done);
    until_requests(&b.f, 2).await;
    b.f.h.app.wf.wait_activity_idle().await;
    assert_eq!(b.f.h.app.wf.activity_metrics().labeled, 1);
    b.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn activity_notes_wait_for_the_local_worker_test() {
    let l = Local::build(UnriddenRunConfig::default(), true).await;
    ready(&l).await;
    let h = &l.f.h;
    crate::board::join_board(h, "t1", "widgets#12").await;
    control(&l.f, json!({"delayMs": 350}));
    let m = l.f.manager.clone();
    let cfg = l.f.h.app.wf.unridden_run_config();
    let test = tokio::spawn(async move { m.test_worker(&cfg).await });
    until_requests(&l.f, 2).await;
    control(&l.f, json!({}));
    for i in 0..3 {
        let handle =
            h.app.store.msg_new("t1", "board", "note", &format!("Running test {i}"), crate::common::T0).unwrap();
        h.app.wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
    }
    assert!(test.await.unwrap().ok);
    h.app.wf.wait_activity_idle().await;
    assert_eq!(h.app.wf.activity_metrics().labeled, 3);
    l.no_hosted_request();
    l.f.manager.shutdown_worker().await;
}

fn argv(launch: &Value) -> Vec<String> {
    launch["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn each_model_answers_under_its_own_api_id_and_a_sharded_one_starts_with_its_shard() {
    let l = Local::sharded().await;
    let f = &l.f;
    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    let pair_sha = f.manifest.model("pair").unwrap().quants[0].artifact.sha256.clone();
    control(f, json!({ "apiModels": { pair_sha.clone(): PAIR_API } }));
    let small = ready(&l).await;
    let gemma = f.h.app.wf.decide(ask()).await.unwrap();
    assert_eq!((gemma.key.model.as_str(), gemma.key.weights.as_ref()), (GEMMA_API_MODEL, small.weights.as_ref()));
    assert!(!argv(&lines(f, "launches.jsonl")[0]).iter().any(|a| a == "--shard"));

    let cfg = f.h.app.wf.unridden_run_config();
    f.manager.switch_worker("pair", &cfg).await.unwrap();
    let pair = until(f, WorkerState::Ready).await;
    assert_eq!((pair.model.as_deref(), pair.weights.as_deref()), (Some("pair"), Some(pair_sha.as_str())));
    let launched = argv(&lines(f, "launches.jsonl")[1]);
    let shards: Vec<&str> = launched.windows(2).filter(|w| w[0] == "--shard").map(|w| w[1].as_str()).collect();
    assert_eq!(shards, [f.engram_file().to_str().unwrap()]);
    let at = |flag: &str| launched.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone());
    assert_eq!(at("--model-path").as_deref(), f.pair_file().to_str());
    assert_eq!(at("--model-sha256").as_deref(), Some(pair_sha.as_str()), "diagnostics stay tied to the primary");
    assert!(!launched.iter().any(|a| a.contains("batched")));

    let qwen = f.h.app.wf.decide(ask()).await.unwrap();
    assert_eq!((qwen.key.model.as_str(), qwen.key.weights.as_deref()), (PAIR_API, Some(pair_sha.as_str())));
    assert_ne!(qwen.key.cache_key(), gemma.key.cache_key(), "the two models never share a cached decision");
    let asked: Vec<Value> = lines(f, "requests.jsonl").iter().map(|r| r["model"].clone()).collect();
    assert_eq!(asked, [GEMMA_API_MODEL, GEMMA_API_MODEL, PAIR_API, PAIR_API], "warm-ups and decisions name the model");
    let calls = f.h.app.store.api_calls("unridden", None).unwrap();
    let models: std::collections::BTreeSet<&str> = calls.iter().map(|c| c.model.as_str()).collect();
    assert_eq!(models, [GEMMA_API_MODEL, PAIR_API].into(), "usage is recorded under each model's own ID");

    control(f, json!({ "apiModels": { pair_sha.clone(): PAIR_API }, "answerAs": GEMMA_API_MODEL }));
    let e = f.h.app.wf.decide(ask()).await.unwrap_err().to_string();
    assert!(e.contains(&format!("answered as \"{GEMMA_API_MODEL}\", not {PAIR_API}")), "{e}");
    f.manager.unload_worker().await;

    control(f, json!({}));
    f.manager.start_worker(&cfg).await;
    let view = until(f, WorkerState::Unavailable).await;
    assert_eq!(view.reason.as_deref(), Some(format!("the worker does not serve {PAIR_API}").as_str()), "{view:?}");

    control(f, json!({ "apiModels": { pair_sha: PAIR_API } }));
    std::fs::remove_file(f.engram_file()).unwrap();
    assert!(f.h.app.wf.unridden_installed().is_none(), "no shard, no install, no start");
    l.no_hosted_request();
    f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn requesting_prepared_activity_on_a_legacy_install_still_uses_v1() {
    let l = Local::build(UnriddenRunConfig { prepared_activity: true, ..Default::default() }, true).await;
    let f = &l.f;
    ready(&l).await;
    crate::board::join_board(&f.h, "t1", "widgets#12").await;
    let h = f.h.app.store.msg_new("t1", "board", "note", "Running tests", crate::common::T0).unwrap();
    let wf = &f.h.app.wf;
    wf.classify_activity_for_test(&h, inspan::activity::RUBRIC);
    wf.wait_activity_idle().await;
    assert_eq!(wf.activity_metrics().labeled, 1);
    assert_eq!(wf.api_usage("unridden", None).unwrap().rubrics.get(inspan::activity::RUBRIC), Some(&1));
    assert_eq!(lines(f, "requests.jsonl").len(), 2);
    l.no_hosted_request();
    f.manager.shutdown_worker().await;
}

mod stopped;

#[cfg(feature = "unridden")]
mod linked {
    use super::*;

    mod decisions;
    mod skipped;

    async fn linked_setup(
        script: &str,
        prepared_activity: bool,
        api_model: &str,
        advertise_prepared: bool,
        sharded: bool,
    ) -> (Local, PathBuf) {
        let keys = tempfile::tempdir().unwrap();
        let run = UnriddenRunConfig {
            prepared_activity,
            device: "cpu".into(),
            launcher: vec!["/bin/sh".into(), "-c".into(), script.into(), env!("CARGO_BIN_EXE_inspan").into()],
            ..Default::default()
        };
        let config = local(keys.path(), run, true);
        let mut f = if sharded { Fixture::sharded(config).await } else { Fixture::with(config).await };
        let (mock, base) = start(vec![ok(noul_answer())]).await;
        let client = f.h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
        for model in &mut f.manifest.models {
            model.api_model = api_model.into();
        }
        f.h.app.wf.set_unridden(inspan::unridden::Manager::with(f.root(), f.manifest.clone(), f.host.clone()));
        f.manager = f.h.app.wf.unridden().unwrap();
        let target = if sharded { "pair" } else { "small" };
        assert_eq!(f.install(target).await.stage, JobStage::Done);
        let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
        assert!(!runtime.join("venv").exists() && !runtime.join("source").exists() && !runtime.join("uv").exists());
        let dir = native_fake(&runtime, advertise_prepared);
        crate::board::join_board(&f.h, "t1", "widgets#12").await;
        (Local { f, mock, client, _keys: keys }, dir)
    }

    fn native_fake(runtime: &std::path::Path, advertise_prepared: bool) -> PathBuf {
        let dir = runtime.join("worker");
        let exe = dir.join("build/unridden-worker");
        std::fs::copy(env!("CARGO_BIN_EXE_inspan-fake-unridden"), &exe).unwrap();
        let build = native_build(&std::fs::read(&exe).unwrap(), advertise_prepared);
        std::fs::write(dir.join("build.json"), build.to_string()).unwrap();
        dir
    }

    fn native_build(executable: &[u8], advertise_prepared: bool) -> Value {
        use sha2::{Digest, Sha256};

        let sha = |data: &[u8]| Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect::<String>();
        let files = json!({"libggml.so":sha(b"so")});
        let mut manifest = json!({
            "schema_version":2,"executable":"build/unridden-worker","runtime_dir":"runtime",
            "llama_revision":"fixture", "executable_sha256":sha(executable),
            "runtime_sha256":files,"runtime_bundle_sha256":sha(files.to_string().as_bytes()),
            "execution_mode":"full","callbacks_enabled":false,"generated_tokens":0
        });
        if advertise_prepared {
            manifest["prepared_capability"] = json!("rubric-prefix-v1");
        }
        manifest
    }

    async fn checked_local() -> Local {
        checked_local_worker("build/unridden-worker").await
    }

    async fn checked_local_worker(path: &str) -> Local {
        let (mut l, _) =
            linked_setup(r#"shift; exec "$0" "$@""#, false, "local-muse-glimmer-unridden-v1", true, false).await;
        l.f.manager.remove_all().await.unwrap();
        let executable = std::fs::read(env!("CARGO_BIN_EXE_inspan-fake-unridden")).unwrap();
        let mut build = native_build(&executable, true);
        build["executable"] = json!(path);
        l.f.publish_checked_worker(&build.to_string(), &executable);
        l.f.h.app.wf.set_unridden(inspan::unridden::Manager::with(l.f.root(), l.f.manifest.clone(), l.f.host.clone()));
        l.f.manager = l.f.h.app.wf.unridden().unwrap();
        assert_eq!(l.f.install("small").await.stage, JobStage::Done);
        l
    }

    fn worker_file(f: &Fixture, runtime: &str, file: &str) -> PathBuf {
        f.root().join("runtime").join(runtime).join("worker").join(file)
    }

    fn tamper(file: &std::path::Path) {
        let changed = file.with_extension("changed");
        std::fs::copy(file, &changed).unwrap();
        std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&changed).unwrap(), b" ").unwrap();
        std::fs::rename(changed, file).unwrap();
    }

    fn link_elsewhere(file: &std::path::Path) {
        let moved = file.with_extension("moved");
        std::fs::rename(file, &moved).unwrap();
        std::os::unix::fs::symlink(moved, file).unwrap();
    }

    fn updated_host(f: &Fixture) -> Arc<inspan::unridden::Manager> {
        host_with(f, f.manifest.clone())
    }

    #[tokio::test]
    async fn a_worker_that_fails_its_file_check_is_repaired_without_fetching_the_model() {
        let l = checked_local().await;
        let f = &l.f;
        let files = [("build/unridden-worker", "executable"), ("build.json", "build metadata")];
        let changes = [tamper as fn(&std::path::Path), link_elsewhere];
        for (change, (file, what)) in changes.into_iter().flat_map(|c| files.map(|f| (c, f))) {
            ready(&l).await;
            f.manager.stop_worker().await;
            let old = f.runtimes();
            change(&worker_file(f, &old[0], file));
            assert!(!f.manager.status().await.builds_runtime, "nothing has checked the {what} yet");

            let failed = f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
            let why = failed.reason.clone().unwrap();
            assert_eq!(failed.state, WorkerState::Unavailable, "{failed:?}");
            assert!(why.contains(&format!("the worker's {what} does not match")), "{why}");
            assert!(why.contains("Repair runtime"), "{why}");
            let status = f.manager.status().await;
            assert!(status.builds_runtime && status.runtime.is_none(), "{status:?}");
            assert!(status.models.iter().any(|m| m.id == "small" && m.installed && m.active));

            let restarted = updated_host(f);
            assert_eq!(restarted.worker().reason.as_ref(), Some(&why), "the reason outlives the service");
            let retried = restarted.start_worker(&f.h.app.wf.unridden_run_config()).await;
            assert_eq!((retried.state, retried.reason), (WorkerState::Unavailable, Some(why.clone())));
            assert!(f.h.app.wf.decide(ask()).await.unwrap_err().to_string().contains(&why));

            let fetched = f.downloads();
            assert_eq!(f.install("small").await.stage, JobStage::Done);
            assert_eq!(f.fetched()[fetched..], ["/worker-checked.tar.gz"]);
            assert!(f.runtimes().len() == 1 && f.runtimes() != old);
            assert!(!f.manager.status().await.builds_runtime);
            ready(&l).await;
            assert!(f.manager.test_worker(&f.h.app.wf.unridden_run_config()).await.ok);
        }
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_worker_file_that_cannot_be_read_leaves_the_runtime_ready() {
        use std::os::unix::fs::PermissionsExt;
        let l = checked_local().await;
        let f = &l.f;
        let runtimes = f.runtimes();
        for (file, locked, open) in [("build/unridden-worker", 0o111, 0o755), ("build.json", 0o000, 0o644)] {
            let path = worker_file(f, &runtimes[0], file);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(locked)).unwrap();
            let failed = f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
            assert_eq!(failed.state, WorkerState::Unavailable, "{failed:?}");
            let why = failed.reason.unwrap();
            assert!(why.contains("could not check") && !why.contains("Repair runtime"), "{why}");
            let status = f.manager.status().await;
            assert!(status.runtime.is_some() && !status.builds_runtime, "{file}: {status:?}");
            assert!(updated_host(f).prepare_pair(false, None, None).await.is_err());
            assert_eq!(f.runtimes(), runtimes, "an update can't tell that {file} is wrong either");

            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(open)).unwrap();
            ready(&l).await;
            f.manager.stop_worker().await;
        }
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_rejection_is_reported_without_an_active_model_or_a_readable_reason() {
        let l = checked_local().await;
        let f = &l.f;
        assert_eq!(f.install("large").await.stage, JobStage::Done);
        let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
        tamper(&runtime.join("worker/build/unridden-worker"));
        let why = f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await.reason;
        f.manager.stop_worker().await;
        let status = f.manager.remove_model("small").await.unwrap();
        assert!(status.active.is_none() && status.builds_runtime, "{status:?}");
        assert_eq!(f.manager.worker().reason, why);
        std::fs::write(runtime.join("rejected"), b"").unwrap();
        let generic = f.manager.worker().reason.unwrap();
        assert!(generic.contains("failed its file check") && generic.contains("Repair runtime"), "{generic}");
    }

    #[tokio::test]
    async fn a_rejection_that_cannot_be_recorded_does_not_point_to_a_missing_repair() {
        use std::os::unix::fs::PermissionsExt;
        let l = checked_local().await;
        let f = &l.f;
        let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
        tamper(&runtime.join("worker/build/unridden-worker"));
        let cfg = f.h.app.wf.unridden_run_config();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o555)).unwrap();
        let why = f.manager.start_worker(&cfg).await.reason.unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(why.contains("could not mark") && !why.contains("Repair runtime"), "{why}");
        assert!(!f.manager.status().await.builds_runtime);
        assert!(f.manager.start_worker(&cfg).await.reason.unwrap().contains("Repair runtime"));
        assert!(f.manager.status().await.builds_runtime);
    }

    #[tokio::test]
    async fn an_update_replaces_a_rejected_worker() {
        let l = checked_local().await;
        let f = &l.f;
        let old = f.runtimes();
        tamper(&worker_file(f, &old[0], "build/unridden-worker"));
        let cfg = f.h.app.wf.unridden_run_config();
        assert_eq!(f.manager.start_worker(&cfg).await.state, WorkerState::Unavailable);

        let next = updated_host(f);
        let fetched = f.downloads();
        next.prepare_pair(false, None, None).await.unwrap();
        assert_eq!(f.fetched()[fetched..], ["/worker-checked.tar.gz"]);
        assert_ne!(pair(f)["replacement"]["dir"], json!(old[0]));
        next.resume_pair().await.unwrap();
        pair_phase(f, "deferred").await;
        assert!(!next.status().await.builds_runtime);
        next.start_worker(&cfg).await;
        until_answered(f).await;
        assert!(next.test_worker(&cfg).await.ok);
        l.no_hosted_request();
        next.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_failed_check_offers_a_repair_when_the_previous_worker_was_rejected() {
        let l = checked_local().await;
        let f = &l.f;
        let original = f.record();
        let old = f.runtimes();
        tamper(&worker_file(f, &old[0], "build/unridden-worker"));
        let cfg = f.h.app.wf.unridden_run_config();
        assert_eq!(f.manager.start_worker(&cfg).await.state, WorkerState::Unavailable);

        let next = updated_host(f);
        next.prepare_pair(false, None, None).await.unwrap();
        let staged = runtime_of(&pair(f)["replacement"]);
        std::fs::write(worker_file(f, &staged, "control.json"), json!({ "modelId": "other" }).to_string()).unwrap();
        next.resume_pair().await.unwrap();
        next.start_worker(&cfg).await;
        let why = until_reason(&next, "failed its first decision check").await;
        assert!(why.contains("The previous 0.4.0 runtime is back.") && why.contains("Repair runtime"), "{why}");
        assert_eq!(f.record(), original);
        assert!(!check_file(f).exists());
        assert!(next.status().await.builds_runtime);
        l.no_hosted_request();
        next.shutdown_worker().await;
    }

    #[tokio::test]
    async fn an_update_that_finds_a_changed_worker_replaces_it_and_leaves_the_running_one_alone() {
        let l = checked_local().await;
        let f = &l.f;
        let pid = ready(&l).await.pid;
        let old = f.runtimes();
        tamper(&worker_file(f, &old[0], "build/unridden-worker"));
        let cfg = f.h.app.wf.unridden_run_config();

        let next = updated_host(f);
        next.prepare_pair(true, None, None).await.unwrap();
        assert_ne!(pair(f)["replacement"]["dir"], json!(old[0]));
        assert!(f.manager.test_worker(&cfg).await.ok, "staging doesn't take Local away");
        assert_eq!(f.manager.worker().pid, pid);

        f.manager.stop_worker().await;
        next.resume_pair().await.unwrap();
        pair_phase(f, "healthy").await;
        assert!(next.test_worker(&cfg).await.ok);
        l.no_hosted_request();
        next.shutdown_worker().await;
    }

    async fn prepared_local() -> (Local, PathBuf) {
        prepared_with_launcher(r#"shift; exec "$0" "$@""#).await
    }

    async fn prepared_with_launcher(script: &str) -> (Local, PathBuf) {
        linked_setup(script, true, "local-muse-glimmer-unridden-v1", true, false).await
    }

    fn native_launches(dir: &std::path::Path) -> Vec<Value> {
        std::fs::read_to_string(dir.join("launches.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    async fn post_uds(socket: &std::path::Path, path: &str, body: &[u8]) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut stream = tokio::net::UnixStream::connect(socket).await.unwrap();
        let mut req = format!(
            "POST {path} HTTP/1.1\r\nHost: unridden\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        req.extend_from_slice(body);
        stream.write_all(&req).await.unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        let first = std::str::from_utf8(&raw).unwrap().lines().next().unwrap();
        first.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    fn today() -> jiff::civil::Date {
        let zone = jiff::tz::TimeZone::try_system_with_tz_env(None).unwrap_or(jiff::tz::TimeZone::UTC);
        jiff::Timestamp::now().to_zoned_datetime(zone).date()
    }

    fn native_events(dir: &std::path::Path) -> Vec<Value> {
        std::fs::read_to_string(dir.join("events.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn enqueue(f: &Fixture, text: &str) -> String {
        let handle = f.h.app.store.msg_new("t1", "board", "note", text, crate::common::T0).unwrap();
        f.h.app.wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
        handle
    }

    async fn classify(f: &Fixture, text: &str) -> Value {
        let handle = enqueue(f, text);
        let wf = &f.h.app.wf;
        wf.wait_activity_idle().await;
        wf.feed(50).unwrap().into_iter().find(|m| m["handle"] == handle).unwrap()["activity"].clone()
    }

    #[tokio::test]
    async fn linked_worker_starts_with_a_small_cpu_budget() {
        use std::os::unix::fs::MetadataExt;
        let (l, dir) = prepared_local().await;
        let original = std::fs::read(dir.join("build.json")).unwrap();
        ready(&l).await;
        let launches = native_launches(&dir);
        let args = argv(&launches[0]);
        assert!(args.windows(2).any(|pair| pair == ["--threads", "2"]));
        let path = PathBuf::from(&args[0]);
        assert!(path.ends_with("sidepull-worker"), "{path:?}");
        assert_eq!(std::fs::read(dir.join("build.json")).unwrap(), original);
        assert_eq!(
            std::fs::metadata(&path).unwrap().ino(),
            std::fs::metadata(dir.join("build/unridden-worker")).unwrap().ino()
        );
        #[cfg(target_os = "linux")]
        {
            let pid = launches[0]["pid"].as_u64().unwrap();
            assert_eq!(std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap().trim(), "sidepull-worker");
        }
        l.f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn an_unknown_worker_path_is_refused_before_launch() {
        let (l, dir) = prepared_local().await;
        let manifest = dir.join("build.json");
        let mut build: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        build["executable"] = json!("other/sidepull-worker");
        std::fs::write(&manifest, build.to_string()).unwrap();
        l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
        let view = until(&l.f, WorkerState::Unavailable).await;
        assert!(view.reason.unwrap().contains("unexpected Sidepull worker layout"));
        assert!(native_launches(&dir).is_empty());
        l.f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn current_sidepull_bundles_launch_in_place_and_require_the_pinned_path() {
        let l = checked_local_worker("build/sidepull-worker").await;
        let f = &l.f;
        let dir = worker_file(f, &f.runtimes()[0], "");
        let installed = dir.join("build/sidepull-worker");
        ready(&l).await;
        let args = argv(&native_launches(&dir)[0]);
        assert_eq!(PathBuf::from(&args[0]), installed.canonicalize().unwrap());
        f.manager.stop_worker().await;
        std::fs::rename(installed, dir.join("build/unridden-worker")).unwrap();
        let failed = f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
        assert_eq!(failed.state, WorkerState::Unavailable);
        assert!(failed.reason.unwrap().contains("Repair runtime"));
        assert!(f.manager.status().await.builds_runtime);
        assert_eq!(native_launches(&dir).len(), 1);
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_ignores_a_launchers_timezone_in_the_native_template() {
        let (l, dir) = prepared_with_launcher(r#"export TZ=Pacific/Kiritimati; shift; exec "$0" "$@""#).await;
        ready(&l).await;
        assert_eq!(classify(&l.f, "Running tests in a new time zone").await, "testing");
        assert_eq!(native_events(&dir).last().unwrap()["tzOverride"], false);
        l.f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_compiles_once_isolates_notes_and_recovers_after_eviction() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let first = "Running tests on 日本語 input with token=do-not-retain";
        let second = "Implementing the new parser";
        for (text, label) in
            [(first, "testing"), (second, "implementation"), (second, "implementation"), (first, "testing")]
        {
            assert_eq!(classify(f, text).await, label);
        }
        let events = native_events(&dir);
        assert_eq!(events.len(), 7);
        let calls = &events[3..];
        assert!(calls[0]["handle"].is_string());
        assert_eq!(calls[0]["warm"], false);
        assert!(calls[1..].iter().all(|c| c["warm"] == true));
        assert!(
            calls.iter().all(|c| c["prefix"] == calls[0]["prefix"]
                && c["handle"] == calls[0]["handle"]
                && c["leaked"] == false)
        );
        assert_eq!(calls[0]["prompt"], calls[3]["prompt"]);
        assert_eq!(calls[1]["prompt"], calls[2]["prompt"]);
        assert_ne!(calls[0]["prompt"], calls[1]["prompt"]);
        let usage = wf.api_usage("unridden", None).unwrap();
        assert_eq!((usage.calls, usage.input_tokens), (4, 20 + 3 * 8));
        assert!(usage.rubrics.keys().all(|r| r.starts_with("activity-p1-")));

        std::fs::write(dir.join("control.json"), r#"{"evict":true}"#).unwrap();
        assert_eq!(classify(f, second).await, "implementation");
        assert_eq!(native_events(&dir).last().unwrap()["warm"], false);
        std::fs::remove_file(dir.join("control.json")).unwrap();
        assert_eq!(classify(f, first).await, "testing");
        assert_eq!(native_events(&dir).last().unwrap()["warm"], true);

        let mut modified = inspan::activity::build_query(second, inspan::activity::RUBRIC, Duration::from_secs(3));
        let Query::Choice { criteria, .. } = modified.questions.get_mut("activity").unwrap() else { panic!() };
        let first_key = criteria.shift_remove("implementation").unwrap();
        criteria.insert("implementation".into(), first_key);
        let answer = wf.decide(modified).await.unwrap();
        let Verdict::Choice { choice, probabilities, .. } = &answer.answers["activity"] else { panic!() };
        assert_eq!(choice, "testing");
        assert_eq!(probabilities.len(), 6);
        assert_ne!(answer.key.rubric, usage.rubrics.keys().next().unwrap().as_str());
        assert!(native_events(&dir).last().unwrap()["handle"].is_null());
        assert_eq!(classify(f, second).await, "implementation");
        assert_eq!(native_events(&dir).last().unwrap()["warm"], false);

        assert!(classify(f, "Handling a forbidden <|turn> marker").await.is_null());
        assert_eq!(native_events(&dir).last().unwrap()["invalidated"], calls[0]["handle"]);
        assert_eq!(classify(f, first).await, "testing");
        assert_ne!(native_events(&dir).last().unwrap()["handle"], calls[0]["handle"]);
        assert_eq!(wf.api_usage("unridden", None).unwrap().outcomes.get("unsupported"), Some(&1));
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    fn label(f: &Fixture, handle: &str) -> Value {
        f.h.app.wf.feed(50).unwrap().into_iter().find(|m| m["handle"] == handle).unwrap()["activity"].clone()
    }

    async fn until_calls(f: &Fixture, n: u64) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while f.h.app.wf.api_usage("unridden", None).unwrap().calls < n {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        f.h.app.wf.wait_activity_idle().await;
    }

    #[tokio::test]
    async fn prepared_activity_relabels_quiet_notes_once_after_the_render_day_turns() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let handle =
            f.h.app.store.msg_new("t1", "board", "note", "Running tests before midnight", crate::common::T0).unwrap();
        let tailer = wf.follow_activity_for_test();
        until_calls(f, 1).await;
        assert_eq!(label(f, &handle), "testing");
        tokio::time::sleep(Duration::from_millis(2500)).await;
        wf.wait_activity_idle().await;
        assert_eq!(wf.api_usage("unridden", None).unwrap().calls, 1);

        std::fs::write(dir.join("day-shift"), "1").unwrap();
        until_calls(f, 2).await;
        assert_eq!(label(f, &handle), "testing");
        let usage = wf.api_usage("unridden", None).unwrap();
        assert_eq!(usage.rubrics.len(), 2);
        assert!(usage.rubrics.keys().all(|r| r.starts_with("activity-p1-")));
        tokio::time::sleep(Duration::from_millis(2500)).await;
        wf.wait_activity_idle().await;
        assert_eq!(wf.api_usage("unridden", None).unwrap().calls, 2);
        tailer.abort();
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_retries_the_first_scan_and_follows_the_next_day() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let handle = f.h.app.store.msg_new("t1", "board", "note", "Running tests", crate::common::T0).unwrap();
        let db = rusqlite::Connection::open(f.h.app.store.path()).unwrap();
        db.execute_batch("ALTER TABLE activity_labels RENAME TO activity_labels_hidden").unwrap();
        let errors = wf.activity_metrics().errors;
        let tailer = wf.follow_activity_for_test();
        wf.wait_activity_idle().await;
        assert!(wf.activity_metrics().errors > errors);
        db.execute_batch("ALTER TABLE activity_labels_hidden RENAME TO activity_labels").unwrap();
        until_calls(f, 1).await;
        assert_eq!(label(f, &handle), "testing");
        std::fs::write(dir.join("day-shift"), "1").unwrap();
        until_calls(f, 2).await;
        assert_eq!(label(f, &handle), "testing");
        tailer.abort();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_refreshes_the_board_when_todays_answer_abstains() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let handle = f.h.app.store.msg_new("t1", "board", "note", "Running tests", crate::common::T0).unwrap();
        let tailer = wf.follow_activity_for_test();
        until_calls(f, 1).await;
        assert_eq!(label(f, &handle), "testing");
        std::fs::write(dir.join("control.json"), r#"{"abstain":true}"#).unwrap();
        let mut changed = wf.subscribe();
        std::fs::write(dir.join("day-shift"), "1").unwrap();
        until_calls(f, 2).await;
        assert_eq!(wf.activity_metrics().abstained, 1);
        assert!(label(f, &handle).is_null());
        changed.try_recv().expect("invalidate yesterday's badge even without a replacement");
        tailer.abort();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_expires_badges_while_stopped_without_restarting() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let handle = f.h.app.store.msg_new("t1", "board", "note", "Running tests", crate::common::T0).unwrap();
        let tailer = wf.follow_activity_for_test();
        until_calls(f, 1).await;
        assert_eq!(label(f, &handle), "testing");
        f.manager.stop_worker().await;
        let mut changed = wf.subscribe();
        std::fs::write(dir.join("day-shift"), "1").unwrap();
        tokio::time::timeout(Duration::from_secs(4), changed.recv()).await.unwrap().unwrap();
        assert!(label(f, &handle).is_null());
        assert_eq!(f.manager.worker().state, WorkerState::Stopped);
        assert_eq!(wf.activity_metrics().calls, 1);
        ready(&l).await;
        until_calls(f, 2).await;
        assert_eq!(label(f, &handle), "testing");
        tailer.abort();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_replaces_only_the_expired_label_for_that_rubric() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let handle = f.h.app.store.msg_new("t1", "board", "note", "Running tests", crate::common::T0).unwrap();
        let tailer = wf.follow_activity_for_test();
        until_calls(f, 1).await;
        let db = rusqlite::Connection::open(f.h.app.store.path()).unwrap();
        db.execute(
            "INSERT INTO activity_labels (handle,cache_key,label,outcome,resolved_model,at)
             SELECT handle,'ordinary',label,outcome,resolved_model,at FROM activity_labels WHERE handle = ?1",
            [&handle],
        )
        .unwrap();
        for offset in 1..=2 {
            std::fs::write(dir.join("day-shift"), offset.to_string()).unwrap();
            until_calls(f, offset + 1).await;
            assert_eq!(label(f, &handle), "testing");
            let counts: (u32, u32) = db
                .query_row(
                    "SELECT count(*),sum(cache_key='ordinary') FROM activity_labels WHERE handle = ?1",
                    [&handle],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(counts, (2, 1));
        }
        tailer.abort();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_retries_a_rollover_scan_that_failed() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let handle =
            f.h.app.store.msg_new("t1", "board", "note", "Running tests before a bad read", crate::common::T0).unwrap();
        let tailer = wf.follow_activity_for_test();
        until_calls(f, 1).await;
        let db = rusqlite::Connection::open(f.h.app.store.path()).unwrap();
        db.execute_batch("ALTER TABLE activity_labels RENAME TO activity_labels_hidden").unwrap();
        let errors = wf.activity_metrics().errors;
        std::fs::write(dir.join("day-shift"), "1").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while wf.activity_metrics().errors == errors {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        db.execute_batch("ALTER TABLE activity_labels_hidden RENAME TO activity_labels").unwrap();
        until_calls(f, 2).await;
        assert_eq!(label(f, &handle), "testing");
        tailer.abort();
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_requeues_a_call_that_crosses_the_render_day() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let tailer = wf.follow_activity_for_test();
        wf.wait_activity_idle().await;
        let file = dir.join("control.json");
        std::fs::write(&file, r#"{"delay":1500}"#).unwrap();
        let count = native_events(&dir).len();
        let handle = enqueue(f, "Running tests across midnight");
        tokio::time::timeout(Duration::from_secs(5), async {
            while native_events(&dir).len() <= count {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        std::fs::write(dir.join("day-shift"), "1").unwrap();
        tokio::time::sleep(Duration::from_millis(1200)).await;
        std::fs::remove_file(&file).unwrap();
        until_calls(f, 2).await;
        let usage = wf.api_usage("unridden", None).unwrap();
        assert_eq!(usage.outcomes.get("stale"), Some(&1));
        assert_eq!(usage.outcomes.get("ok"), Some(&1));
        assert_eq!(label(f, &handle), "testing");
        tailer.abort();
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_v1_timeout_leaves_the_shared_worker_ready_for_both_routes() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        let file = dir.join("control.json");
        std::fs::write(&file, r#"{"delay":900}"#).unwrap();
        let short = Decide { deadline: Some(Duration::from_millis(300)), ..ask() };
        assert_eq!(wf.decide(short).await.unwrap_err(), DecideError::Timeout);
        assert!(native_events(&dir).len() > 3);
        std::fs::remove_file(file).unwrap();
        wf.set_activity_deadline(Some(Duration::from_millis(250)));
        assert_eq!(classify(f, "Running tests after a timeout").await, "testing");
        wf.decide(ask()).await.unwrap();
        assert_eq!(f.manager.worker().state, WorkerState::Ready);
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn dropping_an_activity_call_does_not_publish_the_note_or_wedge_the_worker() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        std::fs::write(dir.join("control.json"), r#"{"delay":500}"#).unwrap();
        let handle = enqueue(f, "Running tests before opting out");
        tokio::time::timeout(Duration::from_secs(5), async {
            while native_events(&dir).len() < 4 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        std::fs::write(
            f.h.dir.path().join("inspan-config.json"),
            json!({"decisions":{"provider":"unridden","activity":false,"unridden":wf.unridden_run_config()}})
                .to_string(),
        )
        .unwrap();
        wf.reload_config().await.unwrap();
        wf.wait_activity_idle().await;
        assert_eq!(wf.activity_metrics().stale_discarded, 1);
        assert_eq!(wf.activity_metrics().labeled, 0);
        assert_eq!(wf.api_usage("unridden", None).unwrap().calls, 0);
        assert!(wf.feed(50).unwrap().iter().find(|m| m["handle"] == handle).unwrap()["activity"].is_null());
        std::fs::remove_file(dir.join("control.json")).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match wf.decide(ask()).await {
                    Ok(_) => break,
                    Err(DecideError::Busy) => tokio::time::sleep(Duration::from_millis(20)).await,
                    other => panic!("{other:?}"),
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(f.manager.worker().state, WorkerState::Ready);
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn prepared_activity_rejects_incompatible_workers_and_stale_answers() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        let cfg = wf.unridden_run_config();
        let file = dir.join("control.json");
        std::fs::write(&file, r#"{"omitCapability":true}"#).unwrap();
        f.manager.start_worker(&cfg).await;
        until(f, WorkerState::Unavailable).await;
        assert!(native_events(&dir).is_empty());
        std::fs::remove_file(&file).unwrap();
        ready(&l).await;
        assert_eq!(classify(f, "Running tests before a restart").await, "testing");
        let old = native_events(&dir).last().unwrap()["handle"].clone();

        std::fs::write(&file, r#"{"delay":500}"#).unwrap();
        wf.set_activity_deadline(Some(Duration::from_millis(100)));
        assert!(classify(f, "Running tests that exceed the budget").await.is_null());
        assert_eq!(wf.activity_metrics().timeouts, 1);
        wf.set_activity_deadline(None);
        std::fs::remove_file(&file).unwrap();
        f.manager.unload_worker().await;
        ready(&l).await;
        assert_eq!(classify(f, "Running tests after restarting").await, "testing");
        let new = native_events(&dir).last().unwrap().clone();
        assert_ne!(old, new["handle"]);
        assert_eq!(new["warm"], false);

        std::fs::write(&file, r#"{"wrongHandle":true}"#).unwrap();
        assert!(classify(f, "Implementing a new feature").await.is_null());
        until(f, WorkerState::Unavailable).await;
        std::fs::remove_file(&file).unwrap();
        ready(&l).await;
        assert_eq!(f.install("large").await.stage, JobStage::Done);
        std::fs::write(&file, r#"{"delay":600}"#).unwrap();
        let count = native_events(&dir).len();
        enqueue(f, "Running tests during replacement");
        tokio::time::timeout(Duration::from_secs(5), async {
            while native_events(&dir).len() <= count {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        f.manager.switch_worker("large", &cfg).await.unwrap();
        wf.wait_activity_idle().await;
        assert_eq!(wf.api_usage("unridden", None).unwrap().outcomes.get("stale"), Some(&1));
        std::fs::remove_file(&file).unwrap();
        until(f, WorkerState::Ready).await;
        assert_eq!(classify(f, "Running tests with replacement").await, "testing");
        assert_eq!(native_events(&dir).last().unwrap()["warm"], false);
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn turning_prepared_activity_off_restarts_the_linked_worker_without_python() {
        let (l, dir) = prepared_local().await;
        let f = &l.f;
        let wf = &f.h.app.wf;
        ready(&l).await;
        assert_eq!(classify(f, "Running tests while prepared").await, "testing");
        let prepared_calls = |wf: &inspan::wf::Wf| -> u64 {
            wf.api_usage("unridden", None)
                .unwrap()
                .rubrics
                .iter()
                .filter(|(r, _)| r.starts_with("activity-p1-"))
                .map(|(_, n)| *n)
                .sum()
        };
        let before = prepared_calls(wf);
        assert!(before > 0);
        let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
        assert!(!runtime.join("venv").exists() && !runtime.join("source").exists());
        let cfg = UnriddenRunConfig { prepared_activity: false, ..wf.unridden_run_config() };
        std::fs::write(
            f.h.dir.path().join("inspan-config.json"),
            json!({"decisions":{"provider":"unridden","activity":true,"unridden":cfg}}).to_string(),
        )
        .unwrap();
        wf.reload_config().await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while native_launches(&dir).len() < 2 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        until(f, WorkerState::Ready).await;
        let launches = native_launches(&dir);
        assert_eq!(launches.len(), 2);
        assert_eq!(launches[1]["pythonEnv"], json!([]));
        assert!(launches[1]["cwd"].as_str().unwrap().ends_with("/worker"), "{launches:?}");
        assert_eq!(classify(f, "Running tests after opting out").await, "testing");
        assert!(wf.api_usage("unridden", None).unwrap().rubrics.get(inspan::activity::RUBRIC).is_some_and(|n| *n >= 1));
        assert_eq!(prepared_calls(wf), before);
        let socket = f.manager.worker_socket().unwrap();
        let path = format!("{}?day={}", inspan::unridden_prepared::route(), today());
        assert_eq!(post_uds(&socket, &path, br#""Running tests""#).await, 404);
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_python_switch_on_a_python_free_runtime_marks_the_linked_worker_unavailable() {
        let (l, dir) = linked_setup(r#"shift; exec "$0" "$@""#, false, GEMMA_API_MODEL, false, false).await;
        let f = &l.f;
        std::fs::write(dir.join("control.json"), json!({ "modelId": GEMMA_API_MODEL }).to_string()).unwrap();
        ready(&l).await;
        crate::unridden::set_server(f, UnriddenServer::Python).await;
        let view = f.manager.worker();
        assert_eq!(
            (view.state, view.reason.as_deref()),
            (WorkerState::Unavailable, Some("Sidepull is not installed")),
            "{view:?}"
        );
        let tested = f.manager.test_worker(&f.h.app.wf.unridden_run_config()).await;
        assert!(!tested.ok, "{tested:?}");
        assert!(f.manager.worker().pid.is_some(), "Test leaves the worker alone");
        assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
        tokio::time::timeout(Duration::from_secs(10), async {
            while f.manager.worker().pid.is_some() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("a question stops the worker the configured server cannot replace");
        let view = f.manager.worker();
        assert_eq!(view.state, WorkerState::Unavailable, "{view:?}");
        assert_eq!(native_launches(&dir).len(), 1);
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn glance_judgments_run_on_the_linked_worker_without_python() {
        let (l, dir) = linked_setup(r#"shift; exec "$0" "$@""#, false, GEMMA_API_MODEL, false, false).await;
        std::fs::write(dir.join("control.json"), json!({ "modelId": GEMMA_API_MODEL }).to_string()).unwrap();
        ready(&l).await;
        let (b, mock, client, _keys) = glancing(l, false).await;
        assert_eq!(b.f.h.app.wf.unridden_run_config().effective_server(), UnriddenServer::Linked);
        file_report(&b.f, 41, "Import crashes").await;
        b.f.h.app.wf.scan_sense();
        glance_idle(&b.f).await;
        let state = b.send("GET", "/api/state", None).await.1;
        assert_eq!(state["sense"]["provider"], "unridden", "{state}");
        assert_eq!(state["sense"]["reports"].as_object().unwrap().len(), 1, "{state}");
        let metrics = b.f.h.app.wf.sense_metrics();
        assert_eq!((metrics.calls, metrics.answered, metrics.errors), (1, 1, 0));
        assert_eq!((client.asked(), mock.requests()), (0, 0));
        let launches = native_launches(&dir);
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0]["pythonEnv"], json!([]));
        b.f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_queued_stop_keeps_a_worker_the_live_server_can_run() {
        let (l, dir) = linked_setup(r#"shift; exec "$0" "$@""#, false, GEMMA_API_MODEL, false, false).await;
        let f = &l.f;
        std::fs::write(dir.join("control.json"), json!({ "modelId": GEMMA_API_MODEL }).to_string()).unwrap();
        let original = ready(&l).await;
        crate::unridden::set_server(f, UnriddenServer::Python).await;
        let held = f.manager.hold_worker_ops().await;
        assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
        tokio::task::yield_now().await;
        crate::unridden::set_server(f, UnriddenServer::Linked).await;
        drop(held);
        tokio::task::yield_now().await;
        let after = {
            let _queued = f.manager.hold_worker_ops().await;
            f.manager.worker()
        };
        assert_eq!((after.state, after.pid), (WorkerState::Ready, original.pid), "{after:?}");
        assert_eq!(native_launches(&dir).len(), 1);
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn an_answer_that_arrives_after_a_server_switch_is_dropped_as_stale() {
        let l = Local::new(UnriddenRunConfig::default()).await;
        let f = &l.f;
        ready(&l).await;
        control(f, json!({ "delayMs": 800 }));
        let app = f.h.app.clone();
        let asked = tokio::spawn(async move { app.wf.decide(ask()).await });
        until_requests(f, 2).await;
        crate::unridden::set_server(f, UnriddenServer::Linked).await;
        assert_eq!(asked.await.unwrap().unwrap_err(), DecideError::Stale);
        assert_eq!(f.h.app.wf.api_usage("unridden", None).unwrap().outcomes.get("stale"), Some(&1));
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_queued_restart_keeps_a_worker_that_matches_the_live_server_again() {
        let l = Local::new(UnriddenRunConfig::default()).await;
        let f = &l.f;
        let original = ready(&l).await;
        crate::unridden::set_server(f, UnriddenServer::Linked).await;
        let held = f.manager.hold_worker_ops().await;
        assert_eq!(f.h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
        tokio::task::yield_now().await;
        crate::unridden::set_server(f, UnriddenServer::Python).await;
        let before = f.manager.worker();
        drop(held);
        tokio::task::yield_now().await;
        let after = {
            let _queued = f.manager.hold_worker_ops().await;
            f.manager.worker()
        };
        f.manager.shutdown_worker().await;
        l.no_hosted_request();
        assert_eq!(before.pid, original.pid);
        assert_eq!((after.state, after.pid), (WorkerState::Ready, original.pid), "{after:?}");
    }

    #[tokio::test]
    async fn the_first_glance_report_after_a_server_switch_waits_for_the_new_worker() {
        let script = r#"case "$1" in */venv/bin/python) exec "$@";; esac; shift; exec "$0" "$@""#;
        let run = UnriddenRunConfig {
            device: "cpu".into(),
            launcher: vec!["/bin/sh".into(), "-c".into(), script.into(), env!("CARGO_BIN_EXE_inspan").into()],
            ..Default::default()
        };
        let l = Local::new(run).await;
        let dir = native_fake(&l.f.root().join("runtime").join(&l.f.runtimes()[0]), false);
        std::fs::write(dir.join("control.json"), json!({ "modelId": GEMMA_API_MODEL }).to_string()).unwrap();
        ready(&l).await;
        assert!(native_launches(&dir).is_empty());
        let (b, mock, client, _keys) = glancing(l, false).await;
        crate::unridden::set_server(&b.f, UnriddenServer::Linked).await;
        file_report(&b.f, 41, "Import crashes").await;
        b.f.h.app.wf.scan_sense();
        glance_idle(&b.f).await;
        let metrics = b.f.h.app.wf.sense_metrics();
        assert_eq!((metrics.calls, metrics.answered, metrics.errors), (1, 1, 0));
        assert_eq!(native_launches(&dir).len(), 1);
        assert_eq!((client.asked(), mock.requests()), (0, 0));
        b.f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn a_server_switch_replaces_the_running_worker_on_the_next_start() {
        let keys = tempfile::tempdir().unwrap();
        let script = r#"case "$1" in */venv/bin/python) exec "$@";; esac; shift; exec "$0" "$@""#;
        let run = UnriddenRunConfig {
            server: Some(UnriddenServer::Python),
            device: "cpu".into(),
            launcher: vec!["/bin/sh".into(), "-c".into(), script.into(), env!("CARGO_BIN_EXE_inspan").into()],
            ..Default::default()
        };
        let f = Fixture::with(local(keys.path(), run, false)).await;
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        link_fake(&f);
        let dir = native_fake(&f.root().join("runtime").join(&f.runtimes()[0]), false);
        std::fs::write(dir.join("control.json"), json!({ "modelId": GEMMA_API_MODEL }).to_string()).unwrap();
        f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
        until(&f, WorkerState::Ready).await;
        assert_eq!(lines(&f, "launches.jsonl").len(), 1);
        assert!(native_launches(&dir).is_empty());

        crate::unridden::set_server(&f, UnriddenServer::Linked).await;
        let stale = f.manager.worker();
        assert_eq!(stale.state, WorkerState::Unavailable, "{stale:?}");
        f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
        until(&f, WorkerState::Ready).await;
        assert_eq!(lines(&f, "launches.jsonl").len(), 1);
        assert_eq!(native_launches(&dir).len(), 1);
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn linked_worker_starts_without_venv_or_python_on_path() {
        let (l, dir) =
            linked_setup(r#"PATH=""; export PATH; shift; exec "$0" "$@""#, false, GEMMA_API_MODEL, false, false).await;
        let f = &l.f;
        std::fs::write(dir.join("control.json"), json!({ "modelId": GEMMA_API_MODEL }).to_string()).unwrap();
        let view = ready(&l).await;
        assert_eq!(view.model.as_deref(), Some("small"));
        assert_eq!(view.device.as_deref(), Some("cpu"));
        let decided = f.h.app.wf.decide(ask()).await.unwrap();
        assert_eq!(decided.key.model, GEMMA_API_MODEL);
        let tested = f.manager.test_worker(&f.h.app.wf.unridden_run_config()).await;
        assert!(tested.ok, "{tested:?}");
        let launches = native_launches(&dir);
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0]["path"], "");
        assert_eq!(launches[0]["pythonEnv"], json!([]));
        assert!(launches[0]["cwd"].as_str().unwrap().ends_with("/worker"), "{launches:?}");
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn linked_unprepared_model_serves_v1_without_activity_route_or_capability() {
        for prepared_opt_in in [false, true] {
            let (l, dir) =
                linked_setup(r#"shift; exec "$0" "$@""#, prepared_opt_in, GEMMA_API_MODEL, false, false).await;
            let f = &l.f;
            std::fs::write(dir.join("control.json"), json!({ "modelId": GEMMA_API_MODEL }).to_string()).unwrap();
            ready(&l).await;
            let decided = f.h.app.wf.decide(ask()).await.unwrap();
            assert_eq!(decided.key.model, GEMMA_API_MODEL);
            assert_eq!(classify(f, "Running tests on Gemma").await, "testing");
            let usage = f.h.app.wf.api_usage("unridden", None).unwrap();
            assert_eq!(usage.rubrics.get(inspan::activity::RUBRIC), Some(&1));
            assert!(usage.rubrics.keys().all(|r| !r.starts_with("activity-p1-")));
            let socket = f.manager.worker_socket().unwrap();
            let path = format!("{}?day={}", inspan::unridden_prepared::route(), today());
            let status = post_uds(&socket, &path, br#""Running tests""#).await;
            assert_eq!(status, 404);
            let launches = native_launches(&dir);
            assert_eq!(launches[0]["preparedFlag"], false);
            l.no_hosted_request();
            f.manager.shutdown_worker().await;
        }
    }

    #[tokio::test]
    async fn switching_to_python_before_a_restart_keeps_a_pending_linked_pair() {
        let (l, _dir) =
            linked_setup(r#"shift; exec "$0" "$@""#, false, "local-muse-glimmer-unridden-v1", true, false).await;
        let next = paired_host(&l.f);
        next.prepare_pair(false, None, None).await.unwrap();
        next.resume_pair().await.unwrap();
        pair_phase(&l.f, "deferred").await;
        crate::unridden::set_server(&l.f, UnriddenServer::Python).await;
        for before in [json!({}), json!({ "phase": "testing", "active": true })] {
            edit_pair(&l.f, before);
            let restarted = paired_host(&l.f);
            restarted.resume_pair().await.unwrap();
            restarted.catch_up(&std::env::current_exe().unwrap());
            pair_phase(&l.f, "deferred").await;
            let kept = pair(&l.f);
            assert_eq!((&kept["phase"], &kept["active"]), (&json!("deferred"), &json!(false)));
            let record: Value =
                serde_json::from_slice(&std::fs::read(l.f.root().join("install.json")).unwrap()).unwrap();
            assert_eq!(record["runtime"]["version"], "0.5.0");
        }
    }

    #[tokio::test]
    async fn a_rust_only_release_replaces_the_linked_worker_only_after_it_answers() {
        let native = std::fs::read(env!("CARGO_BIN_EXE_inspan-fake-unridden")).unwrap();
        for (active, answers) in [(true, true), (false, true), (true, false), (false, false)] {
            let (l, dir) = linked_setup(r#"shift; exec "$0" "$@""#, false, GEMMA_API_MODEL, false, false).await;
            let f = &l.f;
            let serves = json!({ "modelId": GEMMA_API_MODEL }).to_string();
            std::fs::write(dir.join("control.json"), &serves).unwrap();
            if active {
                ready(&l).await;
            }
            let (original, first) = (f.record(), f.downloads());

            let next = host_with(f, f.rust_only_with(&native, &native_build(&native, false).to_string()));
            next.prepare_pair(active, None, None).await.unwrap();
            assert_eq!(f.fetched()[first..], ["/rust-worker-cpu.tar.gz"]);
            assert_eq!(f.record(), original);
            assert_eq!(f.manager.worker().pid.is_some(), active, "staging leaves the worker alone");
            let staged = f.root().join("runtime").join(pair(f)["replacement"]["dir"].as_str().unwrap());
            assert!(["venv", "source", "uv"].iter().all(|python| !staged.join(python).exists()));
            let control = if answers { serves } else { json!({ "modelId": "another-model" }).to_string() };
            std::fs::write(staged.join("worker/control.json"), control).unwrap();

            f.manager.stop_worker().await;
            next.resume_pair().await.unwrap();
            let cfg = f.h.app.wf.unridden_run_config();
            if !active {
                pair_phase(f, "deferred").await;
                assert_eq!(next.worker().state, WorkerState::Stopped);
                next.start_worker(&cfg).await;
            }
            if answers {
                until_answered(f).await;
            } else {
                pair_phase(f, "failed").await;
            }
            let now = f.record();
            if answers {
                assert_eq!(next.installed().unwrap().version, RUST_ONLY);
                assert_eq!((&now["models"], &now["active"]), (&original["models"], &original["active"]));
                assert!(next.test_worker(&cfg).await.ok);
            } else {
                assert_eq!(now, original);
                ready(&l).await;
                assert!(f.manager.test_worker(&cfg).await.ok);
            }
            next.shutdown_worker().await;
            f.manager.shutdown_worker().await;
            l.no_hosted_request();
        }
    }

    #[tokio::test]
    async fn an_update_gives_a_python_install_on_the_linked_server_a_worker_without_python() {
        let native = std::fs::read(env!("CARGO_BIN_EXE_inspan-fake-unridden")).unwrap();
        let script = r#"shift; exec "$0" "$@""#;
        let l = Local::new(UnriddenRunConfig {
            device: "cpu".into(),
            launcher: vec!["/bin/sh".into(), "-c".into(), script.into(), env!("CARGO_BIN_EXE_inspan").into()],
            ..Default::default()
        })
        .await;
        let f = &l.f;
        crate::unridden::set_server(f, UnriddenServer::Linked).await;
        let (original, first) = (f.record(), f.downloads());
        assert_eq!(original["runtime"]["server"], "python");

        let next = host_with(f, f.rust_only_with(&native, &native_build(&native, false).to_string()));
        next.prepare_pair(false, None, None).await.unwrap();
        assert_eq!(f.fetched()[first..], ["/rust-worker-cpu.tar.gz"]);
        assert_eq!(f.record(), original);
        let staged = f.root().join("runtime").join(pair(f)["replacement"]["dir"].as_str().unwrap());
        assert!(["venv", "source", "uv"].iter().all(|python| !staged.join(python).exists()));
        let serves = json!({ "modelId": GEMMA_API_MODEL }).to_string();
        std::fs::write(staged.join("worker/control.json"), serves).unwrap();

        next.resume_pair().await.unwrap();
        let cfg = f.h.app.wf.unridden_run_config();
        next.start_worker(&cfg).await;
        until_answered(f).await;
        let now = f.record();
        assert_eq!((&now["runtime"]["server"], &now["runtime"]["version"]), (&json!("linked"), &json!(RUST_ONLY)));
        assert_eq!((&now["models"], &now["active"]), (&original["models"], &original["active"]));
        assert!(next.test_worker(&cfg).await.ok);
        next.shutdown_worker().await;
        l.no_hosted_request();
    }

    #[tokio::test]
    async fn switching_to_a_moved_linked_server_keeps_a_pending_python_check() {
        let mut l = Local::new(UnriddenRunConfig::default()).await;
        l.f.adopt(l.f.rust_only());
        let b = Board::on(l.f).await;
        let (f, next) = (&b.f, &b.f.manager);
        let original = f.record();
        next.prepare_pair(false, None, None).await.unwrap();
        next.resume_pair().await.unwrap();
        pair_phase(f, "deferred").await;

        let restore = "Set decisions.unridden.server to \"python\" and start Local";
        for started in [false, true] {
            crate::unridden::set_server(f, UnriddenServer::Linked).await;
            if started {
                next.start_worker(&f.h.app.wf.unridden_run_config()).await;
            }
            assert_eq!(pair(f)["phase"], "deferred");
            assert_eq!(f.record(), original);
            let view = next.worker();
            assert_eq!(view.state, WorkerState::Unavailable);
            assert_eq!(view.reason.unwrap(), format!("{restore} to check the new worker"));
        }
        let tested = next.test_worker(&f.h.app.wf.unridden_run_config()).await;
        assert!(tested.message.as_deref().unwrap().contains(restore), "{tested:?}");
        let refused = next.install("small", None).await.unwrap_err().to_string();
        assert!(refused.starts_with(restore), "{refused}");
        let components = b.send("GET", "/api/settings/components", None).await.1;
        let reason = components["components"][1]["reason"].as_str().unwrap();
        assert!(reason.starts_with(restore), "{reason}");

        crate::unridden::set_server(f, UnriddenServer::Python).await;
        let refused = next.install("small", None).await.unwrap_err().to_string();
        assert!(refused.starts_with("Start Local"), "{refused}");
        next.start_worker(&f.h.app.wf.unridden_run_config()).await;
        until_answered(f).await;
        assert_eq!(f.record(), original);
        next.shutdown_worker().await;
    }

    #[tokio::test]
    async fn linked_glimmer_without_prepared_opt_in_serves_v1_only_without_capability() {
        let (l, dir) =
            linked_setup(r#"shift; exec "$0" "$@""#, false, "local-muse-glimmer-unridden-v1", true, false).await;
        let f = &l.f;
        std::fs::write(dir.join("control.json"), json!({ "omitCapability": true }).to_string()).unwrap();
        ready(&l).await;
        let decided = f.h.app.wf.decide(ask()).await.unwrap();
        assert_eq!(decided.key.model, "local-muse-glimmer-unridden-v1");
        assert_eq!(classify(f, "Running tests on unprepared Glimmer").await, "testing");
        let usage = f.h.app.wf.api_usage("unridden", None).unwrap();
        assert_eq!(usage.rubrics.get(inspan::activity::RUBRIC), Some(&1));
        assert!(usage.rubrics.keys().all(|r| !r.starts_with("activity-p1-")));
        let socket = f.manager.worker_socket().unwrap();
        let path = format!("{}?day={}", inspan::unridden_prepared::route(), today());
        assert_eq!(post_uds(&socket, &path, br#""Running tests""#).await, 404);
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }

    #[tokio::test]
    async fn linked_sharded_model_passes_shard_and_serves_v1() {
        let (l, dir) = linked_setup(r#"shift; exec "$0" "$@""#, false, "local-qwen4-unridden-v1", false, true).await;
        let f = &l.f;
        std::fs::write(dir.join("control.json"), json!({ "modelId": "local-qwen4-unridden-v1" }).to_string()).unwrap();
        ready(&l).await;
        let decided = f.h.app.wf.decide(ask()).await.unwrap();
        assert_eq!(decided.key.model, "local-qwen4-unridden-v1");
        let launches = native_launches(&dir);
        assert_eq!(launches[0]["shard"], json!(f.engram_file().to_str().unwrap()));
        l.no_hosted_request();
        f.manager.shutdown_worker().await;
    }
}

fn paired_manifest(f: &Fixture, version: &str) -> Manifest {
    let mut manifest = f.manifest.clone();
    for runtime in [&mut manifest.linked, &mut manifest.python.runtime] {
        runtime.version = version.into();
        runtime.commit = "next".into();
    }
    manifest
}

fn paired_host(f: &Fixture) -> Arc<inspan::unridden::Manager> {
    host_with(f, paired_manifest(f, "0.5.0"))
}

fn host_with(f: &Fixture, manifest: Manifest) -> Arc<inspan::unridden::Manager> {
    Arc::new(inspan::unridden::Manager::with(f.root(), manifest, f.host.clone()).bound(f.h.app.wf.config_changes()))
}

/// The file the updater and the next release share.
fn handoff_file(f: &Fixture) -> PathBuf {
    f.root().join("paired-update.json")
}

/// The file of a check that only Local depends on.
fn check_file(f: &Fixture) -> PathBuf {
    f.root().join(concat!("local-check-", env!("CARGO_PKG_VERSION"), ".json"))
}

fn pair_file(f: &Fixture) -> PathBuf {
    if check_file(f).exists() { check_file(f) } else { handoff_file(f) }
}

fn read_json(path: &std::path::Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn pair(f: &Fixture) -> Value {
    read_json(&pair_file(f))
}

fn recorded(f: &Fixture) -> Value {
    serde_json::from_slice(&std::fs::read(f.root().join("install.json")).unwrap()).unwrap()
}

fn edit_pair(f: &Fixture, fields: Value) -> Value {
    edit_json(&pair_file(f), fields)
}

fn edit_json(path: &std::path::Path, fields: Value) -> Value {
    let mut edited = read_json(path);
    edited.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    std::fs::write(path, edited.to_string()).unwrap();
    edited
}

fn staged_bin(f: &Fixture) -> PathBuf {
    f.root().join("runtime").join(pair(f)["replacement"]["dir"].as_str().unwrap()).join("venv/bin")
}

fn staged_control(f: &Fixture, v: Value) {
    let next = staged_bin(f).join("fake.json.next");
    std::fs::write(&next, v.to_string()).unwrap();
    std::fs::rename(next, staged_bin(f).join("fake.json")).unwrap();
}

async fn until_probed(f: &Fixture) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let sent = || std::fs::read_to_string(staged_bin(f).join("requests.jsonl")).unwrap_or_default().lines().count();
    while sent() < 2 {
        assert!(Instant::now() < deadline, "the staged worker never saw its health check");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn until_reason(m: &Arc<inspan::unridden::Manager>, part: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let reason = m.worker().reason.unwrap_or_default();
        if reason.contains(part) {
            return reason;
        }
        assert!(Instant::now() < deadline, "never {part:?}: {reason:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn starts_healthy(l: &Local, next: &Arc<inspan::unridden::Manager>) {
    let cfg = l.f.h.app.wf.unridden_run_config();
    next.start_worker(&cfg).await;
    until_answered(&l.f).await;
    assert_eq!(next.installed().unwrap().version, "0.5.0");
    assert!(next.test_worker(&cfg).await.ok);
    next.shutdown_worker().await;
}

async fn paired_target(l: &Local, active: bool, fail_decision: bool) -> Arc<inspan::unridden::Manager> {
    let next = paired_host(&l.f);
    stage_on(&l.f, &next, active, fail_decision).await;
    next
}

async fn stage_on(f: &Fixture, next: &Arc<inspan::unridden::Manager>, active: bool, fail_decision: bool) {
    let record = std::fs::read(f.root().join("install.json")).unwrap();
    let prior = f.runtimes();
    let first = f.downloads();
    next.prepare_pair(active, None, None).await.unwrap();
    assert_eq!(record, std::fs::read(f.root().join("install.json")).unwrap());
    assert!(f.fetched()[first..].iter().all(|path| path.ends_with(".tar.gz")));
    let replacement = f.runtimes().into_iter().find(|name| !prior.contains(name)).unwrap();
    let bin = f.root().join("runtime").join(replacement).join("venv/bin");
    std::fs::remove_file(bin.join("python")).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_inspan-fake-unridden"), bin.join("python")).unwrap();
    if fail_decision {
        std::fs::write(bin.join("fake.json"), r#"{"status":529,"code":"unavailable"}"#).unwrap();
    }
}

/// Waits until the new worker answered its check, which ends a check that only Local depends on.
async fn until_answered(f: &Fixture) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let answered =
        || !check_file(f).exists() && (!handoff_file(f).exists() || read_json(&handoff_file(f))["phase"] == "healthy");
    while !answered() {
        assert!(Instant::now() < deadline, "the new worker never answered: {}", pair(f)["phase"]);
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn pair_phase(f: &Fixture, expected: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let phase = pair(f)["phase"].clone();
        if phase == expected {
            return;
        }
        assert!(Instant::now() < deadline, "expected {expected}, got {phase}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test]
async fn paired_staging_keeps_the_live_worker_and_checks_the_replacement() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let old = ready(&l).await;
    let next = paired_target(&l, true, false).await;
    assert_eq!(l.f.manager.worker().pid, old.pid);
    let cfg = &l.f.h.app.wf.config().decisions.unridden;
    assert!(l.f.manager.test_worker(cfg).await.ok);
    l.f.manager.stop_worker().await;
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "healthy").await;
    assert_eq!(next.installed().unwrap().version, "0.5.0");
    assert!(next.test_worker(cfg).await.ok);
    next.shutdown_worker().await;
    l.no_hosted_request();
}

#[tokio::test]
async fn paired_update_defers_a_stopped_worker_until_the_next_requested_start() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    l.f.manager.stop_worker().await;
    let next = paired_target(&l, false, false).await;
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "deferred").await;
    assert_eq!(next.worker().state, WorkerState::Stopped);
    let before = next.installed().unwrap();
    assert!(next.install("large", None).await.is_err());
    assert!(next.activate("small").await.is_err());
    assert!(next.remove_model("small").await.is_err());
    assert_eq!(next.installed(), Some(before));
    let cfg = &l.f.h.app.wf.config().decisions.unridden;
    next.start_worker(cfg).await;
    until_answered(&l.f).await;
    assert!(next.test_worker(cfg).await.ok);
    next.shutdown_worker().await;
}

#[tokio::test]
async fn a_paired_worker_that_starts_but_fails_a_decision_restores_the_original_record() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let original = l.f.manager.installed().unwrap();
    let next = paired_target(&l, true, true).await;
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "failed").await;
    assert!(next.worker().pid.is_none());
    assert_eq!(l.f.manager.installed().unwrap(), original);
    ready(&l).await;
    assert!(l.f.manager.test_worker(&l.f.h.app.wf.config().decisions.unridden).await.ok);
    l.f.manager.shutdown_worker().await;
    l.no_hosted_request();
}

#[tokio::test]
async fn an_update_that_moves_only_the_linked_pin_keeps_the_python_runtime() {
    for (active, answers) in [(true, true), (false, true), (true, false), (false, false)] {
        let l = Local::new(UnriddenRunConfig::default()).await;
        let f = &l.f;
        if active {
            ready(&l).await;
        }
        let (original, runtimes, first) = (f.record(), f.runtimes(), f.downloads());
        let next = host_with(f, f.rust_only());
        next.prepare_pair(active, None, None).await.unwrap();
        assert_eq!((f.downloads(), f.runtimes()), (first, runtimes.clone()), "Python stages nothing");
        assert_eq!(pair(f)["replacement"], original["runtime"]);

        f.manager.stop_worker().await;
        control(f, if answers { json!({}) } else { json!({ "status": 529, "code": "unavailable" }) });
        next.resume_pair().await.unwrap();
        let cfg = f.h.app.wf.unridden_run_config();
        if !active {
            pair_phase(f, "deferred").await;
            assert_eq!(next.worker().state, WorkerState::Stopped);
            next.start_worker(&cfg).await;
        }
        if answers {
            until_answered(f).await;
        } else if active {
            pair_phase(f, "failed").await;
        } else {
            let why = until_reason(&next, "failed its first decision check").await;
            assert!(why.ends_with("Start Local to try it again."), "{why}");
            assert!(!check_file(f).exists(), "the runtime is the one that answered before");
        }
        assert_eq!((f.record(), f.runtimes()), (original, runtimes));
        if answers {
            assert!(next.test_worker(&cfg).await.ok);
        } else {
            control(f, json!({}));
            ready(&l).await;
            assert!(f.manager.test_worker(&cfg).await.ok);
        }
        next.shutdown_worker().await;
        f.manager.shutdown_worker().await;
        l.no_hosted_request();
    }
}

#[tokio::test]
async fn components_report_the_worker_the_selected_server_needs_and_the_one_that_runs() {
    let mut l = Local::new(UnriddenRunConfig::default()).await;
    let manifest = l.f.rust_only();
    l.f.adopt(manifest);
    ready(&l).await;
    let b = Board::on(l.f).await;
    let worker = || async { b.send("GET", "/api/settings/components", None).await.1["components"][1].clone() };
    let python = worker().await;
    assert_eq!([&python["installed"], &python["running"], &python["required"]], ["0.4.0", "0.4.0", "0.4.0"]);
    if UnriddenServer::linked_available() {
        crate::unridden::set_server(&b.f, UnriddenServer::Linked).await;
        let linked = worker().await;
        assert_eq!([&linked["installed"], &linked["required"]], ["0.4.0", RUST_ONLY]);
    }
    b.f.manager.shutdown_worker().await;
}

#[cfg(feature = "unridden")]
#[tokio::test]
async fn components_ask_for_a_repair_when_the_runtime_cannot_serve_the_selected_server() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let b = Board::on(f).await;
    for (server, repair) in [(UnriddenServer::Linked, false), (UnriddenServer::Python, true)] {
        crate::unridden::set_server(&b.f, server).await;
        let worker = b.send("GET", "/api/settings/components", None).await.1["components"][1].clone();
        assert_eq!([&worker["installed"], &worker["required"]], ["0.4.0", "0.4.0"]);
        assert_eq!(worker["action"], "unavailable", "no release check has run");
        let reason = worker["reason"].as_str().unwrap();
        assert_eq!(reason.starts_with("Local needs repair."), repair, "{server:?}: {worker}");
    }
}

/// Hosts whose linked pin moved to a Rust-only release, one for each server this build has, with a changed worker.
async fn changed_workers() -> Vec<(Fixture, UnriddenServer, &'static str, tempfile::TempDir)> {
    let mut servers = vec![(UnriddenServer::Python, "0.4.0")];
    if UnriddenServer::linked_available() {
        servers.push((UnriddenServer::Linked, RUST_ONLY));
    }
    let mut hosts = Vec::new();
    for (server, version) in servers {
        let keys = tempfile::tempdir().unwrap();
        let run = UnriddenRunConfig { server: Some(server), ..Default::default() };
        let mut f = Fixture::with(local(keys.path(), run, false)).await;
        f.adopt(f.rust_only());
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        let worker = f.root().join("runtime").join(&f.runtimes()[0]).join("worker");
        std::fs::write(worker.join("build/unridden-worker"), b"changed").unwrap();
        hosts.push((f, server, version, keys));
    }
    hosts
}

#[tokio::test]
async fn a_changed_worker_is_refused_and_repaired_from_its_own_servers_release() {
    for (f, server, version, _keys) in changed_workers().await {
        f.manager.start_worker(&f.h.app.wf.unridden_run_config()).await;
        let view = until(&f, WorkerState::Unavailable).await;
        let why = view.reason.unwrap();
        assert!(
            why.contains(&format!("the worker's executable does not match Sidepull {version}")),
            "{server:?}: {why}"
        );
        assert!(why.contains("Repair runtime"), "{server:?}: {why}");
        let rejected = f.manager.status().await;
        assert!(rejected.builds_runtime && rejected.runtime.is_none(), "{rejected:?}");
        let fetched = f.downloads();
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.fetched()[fetched..], *rust_only_files(server), "{server:?}");
        assert_eq!(f.manager.status().await.runtime.unwrap().version, version);
    }
}

#[tokio::test]
async fn an_update_replaces_a_changed_worker_from_its_own_servers_release() {
    for (f, server, version, _keys) in changed_workers().await {
        let (before, fetched) = (f.record(), f.downloads());
        host_with(&f, f.manifest.clone()).prepare_pair(false, None, None).await.unwrap();
        assert_eq!(f.fetched()[fetched..], *rust_only_files(server), "{server:?}");
        let staged = &pair(&f)["replacement"];
        assert_ne!(staged["dir"], before["runtime"]["dir"]);
        assert_eq!((&staged["version"], &staged["server"]), (&json!(version), &json!(server)));
        assert_eq!(f.record(), before);
        assert!(f.manager.status().await.runtime.is_some(), "staging leaves the installed runtime unmarked");
    }
}

#[tokio::test]
async fn a_model_change_during_staging_is_preserved() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, false, false).await;
    assert_eq!(l.f.install("large").await.stage, JobStage::Done);
    l.f.manager.activate("large").await.unwrap();
    let now = std::fs::read(l.f.root().join("install.json")).unwrap();
    assert!(next.resume_pair().await.is_err());
    assert_eq!(now, std::fs::read(l.f.root().join("install.json")).unwrap());
}

#[tokio::test]
async fn explicit_removal_of_a_deferred_pair_leaves_no_pending_health_check() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, false, false).await;
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "deferred").await;
    next.remove_all().await.unwrap();
    assert!(!check_file(&l.f).exists());
    assert!(next.installed().is_none());
    next.resume_pair().await.unwrap();
    assert!(next.worker().pid.is_none());
}

#[tokio::test]
async fn a_deferred_pair_that_cannot_launch_restores_the_old_installation() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let original = l.f.manager.installed().unwrap();
    let next = paired_target(&l, false, false).await;
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "deferred").await;
    let record: Value = serde_json::from_slice(&std::fs::read(l.f.root().join("install.json")).unwrap()).unwrap();
    let runtime = l.f.root().join("runtime").join(record["runtime"]["dir"].as_str().unwrap());
    std::fs::remove_file(runtime.join("venv/bin/python")).unwrap();
    next.start_worker(&l.f.h.app.wf.config().decisions.unridden).await;
    pair_phase(&l.f, "failed").await;
    assert_eq!(l.f.manager.installed().unwrap(), original);
    ready(&l).await;
    l.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn stopping_local_during_its_health_check_keeps_the_new_pair_for_the_next_start() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    l.f.manager.stop_worker().await;
    let next = paired_target(&l, true, false).await;
    staged_control(&l.f, json!({ "delayMs": 1500 }));
    next.resume_pair().await.unwrap();
    until_probed(&l.f).await;
    next.stop_worker().await;
    pair_phase(&l.f, "deferred").await;
    assert_eq!(pair(&l.f)["active"], false);
    assert_eq!(next.worker().state, WorkerState::Stopped);

    staged_control(&l.f, json!({ "startupMs": 1500 }));
    next.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    pair_phase(&l.f, "testing").await;
    next.unload_worker().await;
    pair_phase(&l.f, "deferred").await;

    staged_control(&l.f, json!({}));
    starts_healthy(&l, &next).await;
}

#[tokio::test]
async fn a_shutdown_during_the_health_check_leaves_it_for_the_next_service_start() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, true, false).await;
    staged_control(&l.f, json!({ "delayMs": 1500 }));
    next.resume_pair().await.unwrap();
    until_probed(&l.f).await;
    next.shutdown_worker().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(pair(&l.f)["phase"], "testing");
    staged_control(&l.f, json!({}));
    let restarted = paired_host(&l.f);
    restarted.resume_pair().await.unwrap();
    pair_phase(&l.f, "healthy").await;
    restarted.shutdown_worker().await;
}

#[tokio::test]
async fn a_staged_worker_that_exits_while_starting_restores_the_original_record() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let original = l.f.manager.installed().unwrap();
    let next = paired_target(&l, true, false).await;
    staged_control(&l.f, json!({ "exitAtStart": 3 }));
    let _ = next.resume_pair().await;
    pair_phase(&l.f, "failed").await;
    assert_eq!(l.f.manager.installed().unwrap(), original);
}

#[tokio::test]
async fn a_settings_change_while_the_check_is_pending_keeps_the_new_pair() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, false, false).await;
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "deferred").await;
    crate::unridden::set_device(&l.f, "cpu").await;
    let restarted = paired_host(&l.f);
    restarted.resume_pair().await.unwrap();
    assert_eq!(pair(&l.f)["phase"], "deferred");

    staged_control(&l.f, json!({ "startupMs": 1500 }));
    restarted.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    pair_phase(&l.f, "testing").await;
    if UnriddenServer::linked_available() {
        crate::unridden::set_server(&l.f, UnriddenServer::Linked).await;
        pair_phase(&l.f, "deferred").await;
        assert_eq!(restarted.installed().unwrap().version, "0.5.0");
        crate::unridden::set_server(&l.f, UnriddenServer::Python).await;
    }

    staged_control(&l.f, json!({}));
    starts_healthy(&l, &restarted).await;
}

#[tokio::test]
async fn a_deferred_start_blocked_by_another_worker_keeps_the_new_pair() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, false, false).await;
    next.resume_pair().await.unwrap();
    let lease = std::fs::OpenOptions::new().write(true).open(l.f.root().join(".worker.inspan-lock")).unwrap();
    lease.lock().unwrap();
    next.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    assert_eq!(pair(&l.f)["phase"], "deferred");
    assert_eq!(next.worker().state, WorkerState::Unavailable);
    lease.unlock().unwrap();
    starts_healthy(&l, &next).await;
}

#[tokio::test]
async fn a_restart_while_another_worker_runs_keeps_the_new_pair() {
    for active in [true, false] {
        let l = Local::new(UnriddenRunConfig::default()).await;
        let next = paired_target(&l, active, false).await;
        let lease = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(l.f.root().join(".worker.inspan-lock"))
            .unwrap();
        lease.lock().unwrap();
        next.resume_pair().await.unwrap();
        assert_eq!(pair(&l.f)["phase"], "deferred", "active: {active}");
        let restarted = paired_host(&l.f);
        restarted.resume_pair().await.unwrap();
        assert_eq!(pair(&l.f)["phase"], "deferred", "active: {active}");
        lease.unlock().unwrap();
        starts_healthy(&l, &restarted).await;
    }
}

#[tokio::test]
async fn the_health_check_waits_as_long_as_local_may_take_to_start() {
    let l = Local::new(UnriddenRunConfig { startup_timeout_secs: 900, ..Default::default() }).await;
    paired_target(&l, true, false).await;
    assert_eq!(pair(&l.f)["healthTimeoutSecs"], 900 + 30 + 60);
}

#[tokio::test]
async fn another_release_drops_an_update_it_cannot_finish() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, false, false).await;
    edit_pair(&l.f, json!({ "phase": "deferred", "target": "0.0.2", "previous": "0.0.1" }));
    let updating = std::fs::File::create(l.f.h.dir.path().join("update.lock")).unwrap();
    updating.lock().unwrap();
    next.resume_pair().await.unwrap();
    assert!(handoff_file(&l.f).exists(), "a running update keeps its record");
    updating.unlock().unwrap();
    next.resume_pair().await.unwrap();
    assert!(!handoff_file(&l.f).exists());
    assert_eq!(l.f.runtimes().len(), 2);
    serve_updates(&l.f);
    let old = l.f.manager.installed().unwrap();
    until_runtimes(&l.f, &[&runtime_of(&recorded(&l.f)["runtime"])]).await;
    assert_eq!(l.f.manager.installed().unwrap(), old);
    assert!(l.f.manager.remove_model("small").await.is_ok());
}

fn runtime_of(record: &Value) -> String {
    record["dir"].as_str().unwrap().to_string()
}

fn old_and_new(f: &Fixture) -> (String, String) {
    let pair = pair(f);
    (runtime_of(&pair["original"]["runtime"]), runtime_of(&pair["replacement"]))
}

async fn until_runtimes(f: &Fixture, left: &[&String]) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while f.runtimes().iter().collect::<Vec<_>>() != left {
        assert!(Instant::now() < deadline, "expected {left:?}, got {:?}", f.runtimes());
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn hold_worker_lock(f: &Fixture) -> std::fs::File {
    let path = f.root().join(".worker.inspan-lock");
    let lease = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path).unwrap();
    lease.lock().unwrap();
    lease
}

fn lock_updates(f: &Fixture) -> std::fs::File {
    let updating = std::fs::File::create(f.h.dir.path().join("update.lock")).unwrap();
    updating.lock().unwrap();
    updating
}

fn digest(exe: &std::path::Path) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(std::fs::read(exe).unwrap()).iter().map(|b| format!("{b:02x}")).collect()
}

fn serve_updates(f: &Fixture) -> PathBuf {
    let exe = f.h.dir.path().join("inspan");
    std::fs::write(&exe, "previous").unwrap();
    f.h.app.wf.set_updater(inspan::board_update::Updater::new(
        f.h.dir.path().to_path_buf(),
        9,
        exe.clone(),
        Arc::new(crate::board_update::FakeLauncher::default()),
    ));
    exe
}

#[tokio::test]
async fn a_healthy_update_deletes_the_old_runtime_and_a_pending_one_keeps_both() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    l.f.manager.stop_worker().await;
    let next = paired_target(&l, false, false).await;
    edit_pair(&l.f, json!({ "previous": "0.0.1", "previousHash": "gone" }));
    let (_, new) = old_and_new(&l.f);
    let both = l.f.runtimes();
    assert_eq!(both.len(), 2);
    l.f.manager.stop_worker().await;
    assert_eq!(l.f.runtimes(), both, "a prepared update keeps both");
    next.resume_pair().await.unwrap();
    next.stop_worker().await;
    assert_eq!(l.f.runtimes(), both, "a deferred check keeps both");

    staged_control(&l.f, json!({ "delayMs": 1500 }));
    let cfg = l.f.h.app.wf.unridden_run_config();
    next.start_worker(&cfg).await;
    until_probed(&l.f).await;
    pair_phase(&l.f, "testing").await;
    assert_eq!(l.f.runtimes(), both, "a running check keeps both");
    until_runtimes(&l.f, &[&new]).await;
    assert!(!handoff_file(&l.f).exists());
    assert!(next.worker().pid.is_some_and(alive));
    assert!(next.test_worker(&cfg).await.ok);
    next.shutdown_worker().await;
}

#[tokio::test]
async fn a_healthy_update_keeps_the_old_runtime_until_its_updater_ends() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, true, false).await;
    edit_pair(&l.f, json!({ "previous": "0.0.1", "previousHash": "gone" }));
    let both = l.f.runtimes();
    l.f.manager.stop_worker().await;
    let _updating = lock_updates(&l.f);
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "healthy").await;
    next.shutdown_worker().await;
    assert_eq!(l.f.runtimes(), both, "the updater can still roll back");
}

#[tokio::test]
async fn a_rolled_back_update_deletes_the_new_runtime() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let next = paired_target(&l, true, true).await;
    let (old, _) = old_and_new(&l.f);
    l.f.manager.stop_worker().await;
    next.resume_pair().await.unwrap();
    pair_phase(&l.f, "failed").await;
    until_runtimes(&l.f, &[&old]).await;
    ready(&l).await;
    assert!(l.f.manager.test_worker(&l.f.h.app.wf.unridden_run_config()).await.ok);
    l.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn a_rollback_at_service_start_deletes_the_new_runtime_before_the_service_exits() {
    for refuses_to_start in [false, true] {
        let l = Local::new(UnriddenRunConfig::default()).await;
        let next = paired_target(&l, true, false).await;
        let (old, _) = old_and_new(&l.f);
        if refuses_to_start {
            *l.f.host.worker_limit.lock().unwrap() = Some(1);
        } else {
            crate::unridden::set_device(&l.f, "cpu").await;
        }
        let _updating = lock_updates(&l.f);
        next.resume_pair().await.unwrap_err();
        assert_eq!(pair(&l.f)["phase"], "failed");
        assert_eq!(l.f.runtimes(), [old], "refuses to start: {refuses_to_start}");
    }
}

#[tokio::test]
async fn a_terminal_update_that_ends_while_it_waits_for_local_deletes_the_new_runtime() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let exe = serve_updates(&l.f);
    tokio::time::sleep(Duration::from_millis(300)).await;
    paired_target(&l, true, false).await;
    let (old, _) = old_and_new(&l.f);
    let staged = edit_pair(
        &l.f,
        json!({ "previous": env!("CARGO_PKG_VERSION"), "target": "999.0.0", "previousHash": digest(&exe) }),
    );
    control(&l.f, json!({ "startupMs": 60_000 }));
    l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    let updating = lock_updates(&l.f);
    let b = Board::on(l.f).await;
    let (_, answer) = b.send("POST", "/update/pair", Some(json!({ "id": staged["id"] }))).await;
    assert_eq!(answer["answer"], "wait");
    updating.unlock().unwrap();
    until_runtimes(&b.f, &[&old]).await;
    b.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn a_service_that_starts_after_a_rollback_deletes_the_new_runtime() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    paired_target(&l, false, false).await;
    let (old, _) = old_and_new(&l.f);
    let here = env!("CARGO_PKG_VERSION");
    edit_pair(&l.f, json!({ "previous": here, "target": "999.0.0", "phase": "testing" }));
    l.f.manager.resume_pair().await.unwrap();
    assert!(!handoff_file(&l.f).exists());
    serve_updates(&l.f);
    until_runtimes(&l.f, &[&old]).await;
}

#[tokio::test]
async fn a_cancelled_update_deletes_the_new_runtime_while_local_runs() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let worker = ready(&l).await;
    paired_target(&l, true, false).await;
    let (old, _) = old_and_new(&l.f);
    let both = l.f.runtimes();
    let updating = lock_updates(&l.f);
    let exe = serve_updates(&l.f);
    edit_pair(
        &l.f,
        json!({ "previous": env!("CARGO_PKG_VERSION"), "target": "999.0.0", "previousHash": digest(&exe) }),
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(l.f.runtimes(), both, "a running update keeps both");
    updating.unlock().unwrap();
    until_runtimes(&l.f, &[&old]).await;
    assert_eq!(l.f.manager.worker().pid, worker.pid);
    assert!(l.f.manager.test_worker(&l.f.h.app.wf.unridden_run_config()).await.ok);
    l.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn a_failed_preparation_deletes_the_runtime_it_built() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let worker = ready(&l).await;
    let before = l.f.runtimes();
    let fetched = l.f.downloads();
    l.f.release.mode("/worker-cpu.tar.gz", crate::unridden::Mode::Slow(1500));
    let next = paired_host(&l.f);
    let preparing = tokio::spawn(async move { next.prepare_pair(true, None, None).await });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !l.f.fetched()[fetched..].iter().any(|path| path == "/worker-cpu.tar.gz") {
        assert!(Instant::now() < deadline, "the update never fetched its worker");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let record = l.f.root().join("install.json");
    let mut changed = recorded(&l.f);
    changed["active"] = Value::Null;
    std::fs::write(&record, changed.to_string()).unwrap();
    let failed = preparing.await.unwrap().unwrap_err();
    assert!(failed.to_string().contains("Local changed while preparing"), "{failed:#}");
    assert!(!handoff_file(&l.f).exists());
    assert_eq!(l.f.runtimes(), before);
    assert!(worker.pid.is_some_and(alive));
    l.f.manager.shutdown_worker().await;
}

#[tokio::test]
async fn a_runtime_another_services_worker_may_use_stays_until_that_worker_stops() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    paired_target(&l, false, false).await;
    let (old, _) = old_and_new(&l.f);
    let both = l.f.runtimes();
    std::fs::remove_file(handoff_file(&l.f)).unwrap();
    let lease = hold_worker_lock(&l.f);
    l.f.manager.stop_worker().await;
    assert_eq!(l.f.runtimes(), both);
    lease.unlock().unwrap();
    l.f.manager.stop_worker().await;
    assert_eq!(l.f.runtimes(), [old]);
}

#[tokio::test]
async fn a_runtime_this_services_worker_runs_on_stays_until_it_stops() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    let worker = ready(&l).await;
    paired_target(&l, true, false).await;
    let (old, new) = old_and_new(&l.f);
    let record = l.f.root().join("install.json");
    let mut updated = recorded(&l.f);
    updated["runtime"] = pair(&l.f)["replacement"].clone();
    std::fs::write(&record, updated.to_string()).unwrap();
    std::fs::remove_file(handoff_file(&l.f)).unwrap();
    let killed = "0.1.0-cpu-0123456789abcdef01234567".to_string();
    std::fs::create_dir(l.f.root().join("runtime").join(&killed)).unwrap();

    serve_updates(&l.f);
    let mut kept = [&old, &new];
    kept.sort();
    until_runtimes(&l.f, &kept).await;
    assert_eq!(l.f.manager.worker().pid, worker.pid);
    assert!(worker.pid.is_some_and(alive));
    l.f.manager.stop_worker().await;
    assert_eq!(l.f.runtimes(), [new]);
}

#[tokio::test]
async fn an_update_waiting_for_local_to_start_keeps_the_service_answering() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    paired_target(&l, false, false).await;
    let id = edit_pair(&l.f, json!({ "previous": env!("CARGO_PKG_VERSION") }))["id"].clone();
    control(&l.f, json!({ "startupMs": 1500 }));
    l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    let state = l.f.h.dir.path().to_path_buf();
    crate::board_update::with_updater(&l.f.h, state.clone(), Default::default());
    let updating = std::fs::File::create(state.join("update.lock")).unwrap();
    updating.lock().unwrap();
    let b = Board::on(l.f).await;
    let drain = &b.f.h.app.drain;
    assert!(drain.hold_if_quiet(), "an automatic update holds calls before it asks about Local");
    let (_, answer) = b.send("POST", "/update/pair", Some(json!({ "id": id }))).await;
    assert_eq!(answer["answer"], "wait");
    assert!(drain.admit().is_some(), "calls run while Local starts");
    until(&b.f, WorkerState::Ready).await;
    let (_, answer) = b.send("POST", "/update/pair", Some(json!({ "id": id }))).await;
    assert_eq!(answer["answer"], "go");
    assert!(drain.admit().is_none());
    b.f.manager.shutdown_worker().await;
}

async fn set_auto_update(f: &Fixture, on: bool) {
    let wf = &f.h.app.wf;
    let file = f.h.dir.path().join("inspan-config.json");
    let config = json!({ "decisions": wf.config().decisions, "autoUpdate": on });
    std::fs::write(&file, config.to_string()).unwrap();
    wf.set_config_path(file);
    wf.reload_config().await.unwrap();
}

#[tokio::test]
async fn turning_automatic_updates_off_while_local_starts_calls_the_update_off() {
    let l = Local::new(UnriddenRunConfig::default()).await;
    set_auto_update(&l.f, true).await;
    paired_target(&l, false, false).await;
    let id = edit_pair(&l.f, json!({ "previous": env!("CARGO_PKG_VERSION") }))["id"].clone();
    control(&l.f, json!({ "startupMs": 60_000 }));
    l.f.manager.start_worker(&l.f.h.app.wf.unridden_run_config()).await;
    let state = l.f.h.dir.path().to_path_buf();
    crate::board_update::with_updater(&l.f.h, state.clone(), Default::default());
    let updating = std::fs::File::create(state.join("update.lock")).unwrap();
    updating.lock().unwrap();
    let waiting = inspan::board_update::UpdateStage::Waiting;
    let mut progress = crate::board_update::progress_at(waiting, jiff::Timestamp::now(), None);
    progress.automatic = true;
    inspan::board_update::write_progress(&state, &progress).unwrap();
    let b = Board::on(l.f).await;
    let (_, answer) = b.send("POST", "/update/pair", Some(json!({ "id": id }))).await;
    assert_eq!(answer["answer"], "wait");
    assert!(b.f.h.app.drain.hold_if_quiet());
    set_auto_update(&b.f, false).await;
    let (_, answer) = b.send("POST", "/update/pair", Some(json!({ "id": id }))).await;
    assert_eq!(answer["answer"], "cancel");
    assert!(b.f.h.app.drain.admit().is_some(), "calls run again once the update is called off");
    b.f.manager.shutdown_worker().await;
}
