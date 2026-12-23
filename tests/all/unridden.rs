use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use inspan::config::Config;
use inspan::decide::{Decide, DecisionProvider, DecisionsConfig, Query};
use inspan::server;
use inspan::t3::BoxFut;
use inspan::unridden::{Host, JobStage, Manager, Probe, Refused};
use inspan::unridden_pins::{
    Artifact, Flavor, GEMMA_API_MODEL, GIB, HardwareRequirement, LINUX_X64, MACOS_ARM64, MACOS_X64, Manifest, Model,
    NVFP4, PythonRuntime, Quant, Runtime, Shard, UD_Q4_K_XL, Worker,
};
use inspan::unridden_run::UnriddenServer;
use reqwest::Method;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use crate::common::H;

#[derive(Clone)]
pub(crate) enum Mode {
    Normal,
    CopyOnRequest(PathBuf),
    Corrupt,
    CutAt(usize),
    Hold,
    Slow(u64),
}

#[derive(Default)]
pub(crate) struct Release {
    files: Mutex<HashMap<String, (Vec<u8>, Mode)>>,
    seen: Mutex<Vec<(String, Option<String>)>>,
}

impl Release {
    fn put(&self, path: &str, bytes: Vec<u8>) {
        self.files.lock().unwrap().insert(path.into(), (bytes, Mode::Normal));
    }

    fn take(&self, path: &str) -> Vec<u8> {
        self.files.lock().unwrap().remove(path).unwrap().0
    }

    pub(crate) fn mode(&self, path: &str, mode: Mode) {
        self.files.lock().unwrap().get_mut(path).unwrap().1 = mode;
    }

    fn seen(&self) -> Vec<(String, Option<String>)> {
        self.seen.lock().unwrap().clone()
    }
}

async fn serve(State(release): State<Arc<Release>>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    let range = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).map(String::from);
    release.seen.lock().unwrap().push((path.clone(), range.clone()));
    let Some((bytes, mode)) = release.files.lock().unwrap().get(&path).cloned() else {
        return Response::builder().status(404).body(Body::empty()).unwrap();
    };
    let mut bytes = bytes;
    if let Mode::CopyOnRequest(path) = &mode {
        std::fs::write(path, &bytes).unwrap();
    }
    if matches!(mode, Mode::Corrupt) {
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
    }
    let from = range
        .as_deref()
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.strip_suffix('-'))
        .and_then(|n| n.parse::<usize>().ok());
    let len = bytes.len();
    let mut builder = Response::builder();
    let body = match from {
        Some(from) => {
            builder = builder
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {from}-{}/{len}", len - 1));
            bytes[from..].to_vec()
        }
        None => bytes,
    };
    let full = body.len();
    let body = match mode {
        Mode::CutAt(n) => {
            let head = futures_util::stream::iter(vec![Ok::<_, std::io::Error>(Bytes::from(body[..n].to_vec()))]);
            let cut = futures_util::stream::once(async {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                Err(std::io::Error::other("cut"))
            });
            Body::from_stream(futures_util::StreamExt::chain(head, cut))
        }
        Mode::Slow(ms) => {
            let (head, tail) = body.split_at(body.len() / 2);
            let first = futures_util::stream::iter(vec![Ok::<_, std::io::Error>(Bytes::from(head.to_vec()))]);
            let tail = Bytes::from(tail.to_vec());
            let rest = futures_util::stream::once(async move {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                Ok(tail)
            });
            Body::from_stream(futures_util::StreamExt::chain(first, rest))
        }
        Mode::Hold => {
            let head = Bytes::from(body[..body.len() / 2].to_vec());
            let first = futures_util::stream::iter(vec![Ok::<_, std::io::Error>(head)]);
            Body::from_stream(futures_util::StreamExt::chain(first, futures_util::stream::pending()))
        }
        _ => Body::from(body),
    };
    builder.header(header::CONTENT_LENGTH, full).body(body).unwrap()
}

async fn release_host() -> (Arc<Release>, String) {
    let release = Arc::new(Release::default());
    let app = Router::new().fallback(serve).with_state(release.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (release, format!("http://{addr}"))
}

pub(crate) struct FakeHost {
    probe: Mutex<Probe>,
    pub(crate) worker_limit: Mutex<Option<u64>>,
    pub(crate) gpus: Mutex<Option<Vec<inspan::unridden_run::Gpu>>>,
    hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl Host for FakeHost {
    fn worker_memory_limit(&self) -> Option<u64> {
        *self.worker_limit.lock().unwrap()
    }

    fn probe<'a>(&'a self, _: &'a Path) -> BoxFut<'a, Probe> {
        let probe = self.probe.lock().unwrap().clone();
        Box::pin(async move { probe })
    }

    fn gpus(&self) -> BoxFut<'_, Option<Vec<inspan::unridden_run::Gpu>>> {
        let gpus = self.gpus.lock().unwrap().clone();
        let hold = self.hold.lock().unwrap().take();
        Box::pin(async move {
            if let Some((listing, listed)) = hold {
                let _ = listing.send(());
                let _ = listed.await;
            }
            gpus
        })
    }
}

impl FakeHost {
    pub(crate) fn set(&self, f: impl FnOnce(&mut Probe)) {
        f(&mut self.probe.lock().unwrap());
    }

    /// Holds the next GPU listing: the first channel answers once it starts, and it finishes once the second is sent.
    pub(crate) fn hold_gpus(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (listing, started) = oneshot::channel();
        let (finish, listed) = oneshot::channel();
        *self.hold.lock().unwrap() = Some((listing, listed));
        (started, finish)
    }
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn tarball(files: &[(&str, &[u8], bool)], top: &[&str]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes, exec) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        #[cfg(unix)]
        if *exec {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let out = dir.path().join("out.tar.gz");
    let status =
        std::process::Command::new("tar").arg("-czf").arg(&out).arg("-C").arg(dir.path()).args(top).status().unwrap();
    assert!(status.success());
    std::fs::read(out).unwrap()
}

const UV: &[u8] = b"#!/bin/sh
mkdir -p \"$UV_PROJECT_ENVIRONMENT/bin\" || exit 1
[ -e \"$HOME/../../../no-python\" ] || : > \"$UV_PROJECT_ENVIRONMENT/bin/python\" || exit 1
printf '%s\\n' \"$@\" > \"$UV_PROJECT_ENVIRONMENT/args\"
env > \"$UV_PROJECT_ENVIRONMENT/env\"
";

const INTEL_MAC: &str = "Apple Silicon (macos-arm64) only";
pub(crate) const PAIR_API: &str = "local-pair-unridden-v1";
pub(crate) const ENGRAM: &str = "pair-engram.gguf_file";
pub(crate) const DUO_API: &str = "local-duo-unridden-v1";
pub(crate) const RUST_ONLY: &str = "0.10.3";

fn build_json(release: &str) -> String {
    json!({
        "schema_version": 2,
        "executable": "build/unridden-worker",
        "release": release,
        "executable_sha256": sha(b"elf"),
    })
    .to_string()
}

fn worker_bundle(build: &str, exe: Option<&[u8]>) -> Vec<u8> {
    let manifest: Value = serde_json::from_str(build).unwrap();
    let mut files: Vec<(&str, &[u8], bool)> =
        vec![("build.json", build.as_bytes(), false), ("runtime/libggml.so", b"so", false)];
    let mut top = vec!["build.json", "runtime"];
    if let Some(exe) = exe {
        files.push((manifest["executable"].as_str().unwrap(), exe, true));
        top.push("build");
    }
    tarball(&files, &top)
}

fn ud(file: &str, metal_memory: u64, artifact: Artifact, shards: Vec<Shard>) -> Quant {
    Quant {
        id: UD_Q4_K_XL.into(),
        name: "UD-Q4_K_XL".into(),
        file: file.into(),
        requires: HardwareRequirement::Any,
        metal_memory: Some(metal_memory),
        artifact,
        shards,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Extra {
    None,
    Sharded,
    Quanted,
}

pub(crate) struct Fixture {
    pub(crate) h: H,
    pub(crate) release: Arc<Release>,
    pub(crate) host: Arc<FakeHost>,
    pub(crate) manager: Arc<Manager>,
    pub(crate) manifest: Manifest,
    small: Vec<u8>,
    large: Vec<u8>,
    pub(crate) pair: Vec<u8>,
    pub(crate) engram: Vec<u8>,
    pub(crate) nvfp4: Vec<u8>,
    pub(crate) duo_ud: Vec<u8>,
}

impl Fixture {
    pub(crate) async fn new() -> Fixture {
        Fixture::with(Config::default()).await
    }

    pub(crate) async fn with(config: Config) -> Fixture {
        Fixture::build(config, Extra::None).await
    }

    /// The fixture with a third model, `pair`, whose primary GGUF needs a shard beside it and that answers as
    /// [`PAIR_API`].
    pub(crate) async fn sharded(config: Config) -> Fixture {
        Fixture::build(config, Extra::Sharded).await
    }

    /// The fixture with a third model, `duo`, in two quants: NVFP4 for compute capability 10.0 or newer under the
    /// CUDA worker, preferred, and UD-Q4_K_XL for any device. It answers as [`DUO_API`].
    pub(crate) async fn quanted(config: Config) -> Fixture {
        Fixture::build(config, Extra::Quanted).await
    }

    async fn build(config: Config, extra: Extra) -> Fixture {
        let sharded = extra == Extra::Sharded;
        let h = H::build(Vec::new(), config);
        let (release, base) = release_host().await;
        let source = tarball(&[("unridden-c/uv.lock", b"lock", false)], &["unridden-c"]);
        let uv = tarball(&[("uv-x/uv", UV, true)], &["uv-x"]);
        let mac_uv = tarball(&[("uv-aarch64-apple-darwin/uv", UV, true)], &["uv-aarch64-apple-darwin"]);
        let worker = |exe| worker_bundle(&build_json("0.4.0"), exe);
        let (elf, cuda) = (worker(Some(b"elf")), worker(None));
        let (cpu, cuda12, metal) = (elf.clone(), elf.clone(), elf);
        let small: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let large: Vec<u8> = (0..300_000u32).map(|i| (i % 241) as u8).collect();
        let pair: Vec<u8> = (0..150_000u32).map(|i| (i % 239) as u8).collect();
        let engram: Vec<u8> = (0..250_000u32).map(|i| (i % 233) as u8).collect();
        let nvfp4: Vec<u8> = (0..180_000u32).map(|i| (i % 229) as u8).collect();
        let duo_ud: Vec<u8> = (0..170_000u32).map(|i| (i % 227) as u8).collect();
        let art = |id: &str, path: &str, bytes: &[u8]| {
            release.put(path, bytes.to_vec());
            Artifact {
                id: id.into(),
                url: format!("{base}{path}"),
                size: bytes.len() as u64,
                sha256: sha(bytes),
                license: "Apache-2.0".into(),
            }
        };
        let worker = |platform: &str, flavor: Flavor, bytes: &[u8]| {
            let id = format!("worker-{}", flavor.as_str());
            let artifact = art(&id, &format!("/{id}.tar.gz"), bytes);
            Worker { platform: platform.into(), flavor, artifact, manifest_sha256: None }
        };
        let runtime = Runtime {
            version: "0.4.0".into(),
            commit: "c".into(),
            glibc: Some((2, 39)),
            macos: Some((14, 0)),
            cuda_archs: vec![(8, 9), (12, 0)],
            workers: vec![
                worker(LINUX_X64, Flavor::Cpu, &cpu),
                worker(LINUX_X64, Flavor::Cuda12, &cuda12),
                worker(LINUX_X64, Flavor::Cuda13, &cuda),
                worker(MACOS_ARM64, Flavor::Metal, &metal),
            ],
        };
        let manifest = Manifest {
            linked: runtime.clone(),
            python: PythonRuntime {
                runtime,
                python: "3.12".into(),
                source: art("source", "/source.tar.gz", &source),
                uv: vec![
                    (LINUX_X64.into(), art("uv", "/uv.tar.gz", &uv)),
                    (MACOS_ARM64.into(), art("uv", "/uv-macos.tar.gz", &mac_uv)),
                ],
            },
            models: vec![
                Model {
                    id: "small".into(),
                    name: "Small".into(),
                    api_model: GEMMA_API_MODEL.into(),
                    hardware: "any".into(),
                    metal_hardware: "metal small".into(),
                    quants: vec![ud("small.gguf", 6 * GIB, art("model-small", "/small.gguf", &small), Vec::new())],
                },
                Model {
                    id: "large".into(),
                    name: "Large".into(),
                    api_model: GEMMA_API_MODEL.into(),
                    hardware: "any".into(),
                    metal_hardware: "metal large".into(),
                    quants: vec![ud("large.gguf", 18 * GIB, art("model-large", "/large.gguf", &large), Vec::new())],
                },
            ],
            refused: vec![(MACOS_X64.into(), format!("Sidepull publishes its macOS worker for {INTEL_MAC}; Rosetta"))],
        };
        let mut manifest = manifest;
        if sharded {
            let engram =
                Shard { file: ENGRAM.into(), artifact: art("model-pair-engram", "/pair-engram.gguf_file", &engram) };
            manifest.models.push(Model {
                id: "pair".into(),
                name: "Pair".into(),
                api_model: PAIR_API.into(),
                hardware: "any".into(),
                metal_hardware: "metal pair".into(),
                quants: vec![ud("pair.gguf", 4 * GIB, art("model-pair", "/pair.gguf", &pair), vec![engram])],
            });
        }
        if extra == Extra::Quanted {
            manifest.models.push(Model {
                id: "duo".into(),
                name: "Duo".into(),
                api_model: DUO_API.into(),
                hardware: "any".into(),
                metal_hardware: "metal duo".into(),
                quants: vec![
                    Quant {
                        id: NVFP4.into(),
                        name: "NVFP4".into(),
                        file: "duo-nvfp4.gguf".into(),
                        requires: HardwareRequirement::CudaCompute { major: 10, minor: 0 },
                        metal_memory: None,
                        artifact: art("model-duo-nvfp4", "/duo-nvfp4.gguf", &nvfp4),
                        shards: Vec::new(),
                    },
                    ud("duo-ud.gguf", 8 * GIB, art("model-duo-ud", "/duo-ud.gguf", &duo_ud), Vec::new()),
                ],
            });
        }
        let host = Arc::new(FakeHost {
            worker_limit: Mutex::new(None),
            probe: Mutex::new(Probe {
                platform: LINUX_X64.into(),
                machine: "acme-desktop".into(),
                glibc: Some((2, 39)),
                libgomp: Some(true),
                driver: None,
                compute: None,
                free: Some(u64::MAX),
                macos: None,
                memory: sharded.then_some(64 * GIB),
            }),
            gpus: Mutex::new(None),
            hold: Mutex::new(None),
        });
        h.app.wf.set_unridden(Manager::with(h.dir.path().join("unridden"), manifest.clone(), host.clone()));
        let manager = h.app.wf.unridden().unwrap();
        Fixture { h, release, host, manager, manifest, small, large, pair, engram, nvfp4, duo_ud }
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.h.dir.path().join("unridden")
    }

    /// The manifest of a later Inspan: the linked server moved to a Sidepull release that ships no Python files, and
    /// the Python server stayed where it was. Every worker's `build.json` is checked, as in a compiled manifest.
    pub(crate) fn rust_only(&self) -> Manifest {
        self.rust_only_with(b"elf", &build_json(RUST_ONLY))
    }

    pub(crate) fn rust_only_with(&self, exe: &[u8], build: &str) -> Manifest {
        let mut manifest = self.manifest.clone();
        let host = manifest.python.source.url.strip_suffix("/source.tar.gz").unwrap().to_string();
        let bundle = worker_bundle(build, Some(exe));
        let digest = sha(&bundle);
        manifest.linked.version = RUST_ONLY.into();
        manifest.linked.commit = "rust".into();
        for w in &mut manifest.linked.workers {
            let path = format!("/rust-{}.tar.gz", w.artifact.id);
            w.artifact.url = format!("{host}{path}");
            w.artifact.size = bundle.len() as u64;
            w.artifact.sha256 = digest.clone();
            w.manifest_sha256 = Some(sha(build.as_bytes()));
            self.release.put(&path, bundle.clone());
        }
        for w in &mut manifest.python.runtime.workers {
            w.manifest_sha256 = Some(sha(build_json("0.4.0").as_bytes()));
        }
        manifest
    }

    pub(crate) fn adopt(&mut self, manifest: Manifest) {
        self.h.app.wf.set_unridden(Manager::with(self.root(), manifest.clone(), self.host.clone()));
        self.manager = self.h.app.wf.unridden().unwrap();
        self.manifest = manifest;
    }

    pub(crate) async fn install(&self, model: &str) -> inspan::unridden::UnriddenJob {
        self.install_quant(model, None).await
    }

    pub(crate) async fn install_quant(&self, model: &str, quant: Option<&str>) -> inspan::unridden::UnriddenJob {
        self.manager.install(model, quant).await.unwrap();
        self.manager.wait().await.unwrap()
    }

    pub(crate) fn runtimes(&self) -> Vec<String> {
        let Ok(dir) = std::fs::read_dir(self.root().join("runtime")) else { return Vec::new() };
        let mut names: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn model(&self, bytes: &[u8], name: &str) -> PathBuf {
        self.root().join("models").join(format!("{}-{name}.gguf", &sha(bytes)[..12]))
    }

    fn small_file(&self) -> PathBuf {
        self.model(&self.small, "small")
    }

    fn large_file(&self) -> PathBuf {
        self.model(&self.large, "large")
    }

    pub(crate) fn pair_file(&self) -> PathBuf {
        self.model(&self.pair, "pair")
    }

    pub(crate) fn engram_file(&self) -> PathBuf {
        self.root().join("models").join(format!("{}-{ENGRAM}", &sha(&self.engram)[..12]))
    }

    fn cached(&self, bytes: &[u8]) -> PathBuf {
        self.root().join("downloads").join(sha(bytes))
    }

    pub(crate) fn record(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.root().join("install.json")).unwrap()).unwrap()
    }

    pub(crate) fn twin(&self, manifest: Manifest) -> Arc<Manager> {
        Arc::new(Manager::with(self.root(), manifest, self.host.clone()))
    }

    pub(crate) fn downloads(&self) -> usize {
        self.release.seen().len()
    }

    pub(crate) fn fetched(&self) -> Vec<String> {
        self.release.seen().into_iter().map(|(path, _)| path).collect()
    }

    pub(crate) fn with_python_config(mut config: Config) -> Config {
        config.decisions.unridden.server = Some(UnriddenServer::Python);
        config
    }

    /// Publishes a CPU worker bundle whose installed files inspan checks against its `build.json`.
    #[cfg(feature = "unridden")]
    pub(crate) fn publish_checked_worker(&mut self, build: &str, executable: &[u8]) {
        let bundle = worker_bundle(build, Some(executable));
        for runtime in [&mut self.manifest.linked, &mut self.manifest.python.runtime] {
            let worker = runtime.workers.iter_mut().find(|w| w.flavor == Flavor::Cpu).unwrap();
            worker.artifact.url = worker.artifact.url.replace("/worker-cpu.tar.gz", "/worker-checked.tar.gz");
            worker.artifact.size = bundle.len() as u64;
            worker.artifact.sha256 = sha(&bundle);
            worker.manifest_sha256 = Some(sha(build.as_bytes()));
        }
        self.release.put("/worker-checked.tar.gz", bundle);
    }

    pub(crate) fn worker_bytes(&self, path: &str) -> Vec<u8> {
        self.release.files.lock().unwrap()[path].0.clone()
    }

    pub(crate) fn on_a_mac(&self, memory: u64) {
        self.host.set(|p| {
            p.platform = MACOS_ARM64.into();
            p.glibc = None;
            p.libgomp = None;
            p.macos = Some((15, 4));
            p.memory = Some(memory);
        });
    }
}

#[cfg(unix)]
#[tokio::test]
async fn an_install_verifies_and_activates_then_a_repeat_downloads_nothing() {
    let f = Fixture::new().await;
    let linked = UnriddenServer::linked_available();
    let before = f.manager.status().await;
    assert!(before.supported && before.runtime.is_none() && before.active.is_none() && !before.removable);
    assert!(before.builds_runtime);
    assert_eq!(before.server, if linked { UnriddenServer::Linked } else { UnriddenServer::Python });
    assert_eq!(before.machine, "acme-desktop");
    let small = before.models.iter().find(|m| m.id == "small").unwrap();
    assert!(small.required > small.size, "the first install needs room for the runtime too");
    let fetches: Vec<&str> = small.downloads.iter().map(|d| d.id.as_str()).collect();
    if linked {
        assert_eq!(fetches, ["worker-cpu", "model-small"], "{:?}", small.downloads);
    } else {
        assert_eq!(fetches, ["source", "uv", "worker-cpu", "model-small"], "{:?}", small.downloads);
    }
    assert!(small.downloads.iter().all(|d| d.url.starts_with("http") && d.size > 0 && !d.license.is_empty()));
    assert!(f.h.app.wf.unridden_installed().is_none());

    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Done, "{job:?}");
    assert_eq!(job.done, job.total);
    let status = f.manager.status().await;
    assert_eq!(status.runtime.as_ref().unwrap().flavor, Flavor::Cpu);
    assert_eq!(status.active.as_deref(), Some("small"));
    let installed = f.h.app.wf.unridden_installed().unwrap();
    assert_eq!(installed.weights, sha(&f.small));
    assert_eq!(std::fs::read(f.small_file()).unwrap(), f.small);
    let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
    assert!(runtime.join("worker/build/unridden-worker").is_file());
    assert!(runtime.join("worker/build.json").is_file());
    if linked {
        let seen = f.fetched();
        assert_eq!(seen, ["/worker-cpu.tar.gz", "/small.gguf"], "linked installs never fetch source or uv");
        assert!(!runtime.join("source").exists() && !runtime.join("uv").exists() && !runtime.join("venv").exists());
        let rec = f.record();
        assert_eq!(rec["runtime"]["server"], "linked");
        assert_eq!((&rec["runtime"]["source"], &rec["runtime"]["uv"]), (&json!(""), &json!("")));
    } else {
        let args = std::fs::read_to_string(runtime.join("venv/args")).unwrap();
        for flag in ["sync", "--frozen", "--no-dev", "--no-install-project", "--no-build", "3.12"] {
            assert!(args.lines().any(|l| l == flag), "uv got {args}");
        }
        let env = std::fs::read_to_string(runtime.join("venv/env")).unwrap();
        assert!(env.lines().any(|l| l == "UV_NO_CONFIG=1"), "{env}");
        assert!(env.lines().any(|l| l == "UV_PYTHON_PREFERENCE=only-managed"), "{env}");
        assert!(!env.contains("INSPAN") && !env.contains("TYPESAFE"), "uv sees only the variables it needs: {env}");
        let home = env.lines().find_map(|l| l.strip_prefix("HOME=")).unwrap();
        assert!(Path::new(home).starts_with(f.root().join("staging")), "uv gets a home of its own: {home}");
    }
    let left: Vec<_> = std::fs::read_dir(f.root().join("downloads")).unwrap().flatten().collect();
    assert!(left.is_empty(), "consumed downloads are removed: {left:?}");
    assert!(!f.root().join("staging").read_dir().is_ok_and(|mut d| d.next().is_some()));

    let fetched = f.downloads();
    let again = f.install("small").await;
    assert_eq!(again.stage, JobStage::Done);
    assert_eq!(again.note.as_deref(), Some("Small is already installed"));
    assert_eq!(f.downloads(), fetched, "a repeated install fetches nothing");
    assert_eq!(f.runtimes().len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn a_legacy_python_install_fetches_source_uv_and_provisions_venv() {
    let f = Fixture::with(Fixture::with_python_config(Config::default())).await;
    let before = f.manager.status().await;
    assert_eq!(before.server, UnriddenServer::Python);
    assert!(before.builds_runtime);
    let small = before.models.iter().find(|m| m.id == "small").unwrap();
    let fetches: Vec<&str> = small.downloads.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(fetches, ["source", "uv", "worker-cpu", "model-small"], "{:?}", small.downloads);
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Done, "{job:?}");
    let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
    assert!(runtime.join("worker/build/unridden-worker").is_file());
    assert!(runtime.join("venv/bin/python").is_file());
    let args = std::fs::read_to_string(runtime.join("venv/args")).unwrap();
    for flag in ["sync", "--frozen", "--no-dev", "--no-install-project", "--no-build", "3.12"] {
        assert!(args.lines().any(|l| l == flag), "uv got {args}");
    }
    let env = std::fs::read_to_string(runtime.join("venv/env")).unwrap();
    assert!(env.lines().any(|l| l == "UV_NO_CONFIG=1"), "{env}");
    assert!(env.lines().any(|l| l == "UV_PYTHON_PREFERENCE=only-managed"), "{env}");
    assert!(!env.contains("INSPAN") && !env.contains("TYPESAFE"), "uv sees only the variables it needs: {env}");
    let home = env.lines().find_map(|l| l.strip_prefix("HOME=")).unwrap();
    assert!(Path::new(home).starts_with(f.root().join("staging")), "uv gets a home of its own: {home}");
    let rec = f.record();
    assert_eq!(rec["runtime"]["server"], "python");
    assert!(rec["runtime"]["source"].is_string() && rec["runtime"]["uv"].is_string());
}

#[cfg(unix)]
#[tokio::test]
async fn a_second_model_installs_beside_the_first_without_changing_the_active_one() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let fetched = f.downloads();
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    let seen: Vec<String> = f.release.seen()[fetched..].iter().map(|(p, _)| p.clone()).collect();
    assert_eq!(seen, ["/large.gguf"], "the runtime is reused");
    let status = f.manager.status().await;
    assert!(status.models.iter().all(|m| m.installed));
    assert!(status.models.iter().all(|m| m.downloads.is_empty()), "an installed model fetches nothing");
    assert_eq!(status.active.as_deref(), Some("small"));
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().weights, sha(&f.small));

    let switched = f.manager.activate("large").await.unwrap();
    assert_eq!(switched.active.as_deref(), Some("large"));
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().weights, sha(&f.large));
    assert!(matches!(f.manager.activate("nope").await, Err(Refused::UnknownModel(_))));
}

#[cfg(unix)]
#[tokio::test]
async fn a_corrupt_download_is_discarded_and_the_working_install_stays() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.h.app.wf.unridden_installed().unwrap();
    f.release.mode("/large.gguf", Mode::Corrupt);
    let job = f.install("large").await;
    assert_eq!(job.stage, JobStage::Failed);
    assert!(job.error.as_deref().unwrap().contains("does not match its pinned sha256"), "{job:?}");
    assert_eq!(f.h.app.wf.unridden_installed().unwrap(), before);
    assert!(!f.large_file().exists());
    let left: Vec<_> = std::fs::read_dir(f.root().join("downloads")).unwrap().flatten().collect();
    assert!(left.is_empty(), "the bad file is not kept: {left:?}");

    f.release.mode("/large.gguf", Mode::Normal);
    assert_eq!(f.install("large").await.stage, JobStage::Done, "a retry succeeds");
    assert_eq!(f.manager.status().await.active.as_deref(), Some("small"));
}

#[cfg(unix)]
#[tokio::test]
async fn an_interrupted_download_keeps_its_bytes_and_a_retry_resumes_it() {
    let f = Fixture::new().await;
    f.release.mode("/small.gguf", Mode::CutAt(120_000));
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.as_deref().unwrap().contains("retry resumes it"), "{job:?}");
    assert!(f.h.app.wf.unridden_installed().is_none(), "nothing half-installed is active");
    assert!(f.runtimes().is_empty(), "the runtime waits for every download");
    let part = f.root().join("downloads").join(format!("{}.part", sha(&f.small)));
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 120_000);
    let status = f.manager.status().await;
    assert!(status.removable, "Settings can delete what the failed install left");
    let small = status.models.iter().find(|m| m.id == "small").unwrap();
    let fetches: Vec<&str> = small.downloads.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(fetches, ["model-small"], "verified archives are not listed again");

    f.release.mode("/small.gguf", Mode::Normal);
    let fetched = f.downloads();
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let again: Vec<_> = f.release.seen()[fetched..].to_vec();
    assert_eq!(again, [("/small.gguf".to_string(), Some("bytes=120000-".to_string()))], "verified archives are reused");
    assert_eq!(std::fs::read(f.small_file()).unwrap(), f.small);
}

#[cfg(unix)]
#[tokio::test]
async fn pinned_weights_with_no_record_count_as_removable() {
    let f = Fixture::new().await;
    assert!(!f.manager.status().await.removable);
    std::fs::create_dir_all(f.root().join("models")).unwrap();
    std::fs::write(f.small_file(), &f.small).unwrap();
    assert!(f.manager.status().await.removable, "Settings offers to remove weights left with no record");
    let status = f.manager.remove_all().await.unwrap();
    assert!(!status.removable && !f.small_file().exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_runtime_upgrade_keeps_the_runtime_that_worked() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let working = f.runtimes();
    assert!(!f.manager.status().await.builds_runtime);
    f.host.set(|p| {
        p.driver = Some((590, 1));
        p.compute = Some((8, 9));
    });
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (8, 9))]);
    let status = f.manager.status().await;
    assert!(status.runtime.is_some() && status.builds_runtime, "a new worker flavor rebuilds the runtime: {status:?}");
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed);
    assert!(job.error.as_deref().unwrap().contains("no executable Sidepull worker"), "{job:?}");
    assert_eq!(f.runtimes(), working, "the failed runtime folder is removed and the old one kept");
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().flavor, Flavor::Cpu);
}

#[tokio::test]
async fn an_unsupported_platform_is_refused_before_any_download() {
    let f = Fixture::new().await;
    for (platform, says) in [(MACOS_X64, INTEL_MAC), ("windows-x64", "publishes no worker bundle for windows-x64")] {
        f.host.set(|p| p.platform = platform.into());
        let refused = f.manager.install("large", None).await.unwrap_err();
        assert!(matches!(&refused, Refused::Unsupported(why) if why.contains(says)), "{refused}");
        let status = f.manager.status().await;
        assert!(!status.supported && status.refused.unwrap().contains(says));
        assert!(status.models.iter().all(|m| m.downloads.is_empty() && m.required == 0));
        assert!(status.job.is_none());
    }
    f.host.set(|p| {
        p.platform = LINUX_X64.into();
        p.glibc = Some((2, 35));
    });
    assert!(
        matches!(f.manager.install("small", None).await, Err(Refused::Unsupported(why)) if why.contains("glibc 2.39"))
    );
    f.host.set(|p| {
        p.glibc = Some((2, 39));
        p.libgomp = Some(false);
    });
    assert!(
        matches!(f.manager.install("small", None).await, Err(Refused::Unsupported(why)) if why.contains("libgomp"))
    );
    f.host.set(|p| p.libgomp = None);
    assert!(
        matches!(f.manager.install("small", None).await, Err(Refused::Unsupported(why)) if why.contains("could not confirm"))
    );
    f.host.set(|p| {
        p.libgomp = Some(true);
        p.glibc = None;
    });
    assert!(matches!(f.manager.install("small", None).await, Err(Refused::Unsupported(why)) if why.contains("musl")));
    f.host.set(|p| {
        p.glibc = Some((2, 39));
        p.free = None;
    });
    assert!(
        matches!(f.manager.install("small", None).await, Err(Refused::NoSpace(why)) if why.contains("could not read"))
    );
    f.host.set(|p| p.free = Some(100_000));
    assert!(
        matches!(f.manager.install("small", None).await, Err(Refused::NoSpace(why)) if why.contains("free disk space"))
    );
    assert_eq!(f.downloads(), 0, "nothing was fetched");
    assert!(!f.root().join("install.json").exists() && !f.root().join("downloads").exists(), "nothing was written");
}

#[cfg(unix)]
#[tokio::test]
async fn a_cancelled_install_stops_and_a_second_install_waits_its_turn() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    f.release.mode("/large.gguf", Mode::Hold);
    let id = f.manager.install("large", None).await.unwrap().job.unwrap().id;
    for _ in 0..200 {
        let job = f.manager.status().await.job.unwrap();
        if job.done > 0 && job.artifact.as_deref() == Some("model-large") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(matches!(f.manager.install("small", None).await, Err(Refused::Busy)));
    assert!(matches!(f.manager.remove_all().await, Err(Refused::Busy)));
    assert!(matches!(f.manager.cancel(Some("an-older-job")).await, Err(Refused::NotRunning(_))));
    assert!(f.manager.status().await.job.unwrap().stage == JobStage::Downloading, "a stale cancel stops nothing");
    let status = f.manager.cancel(Some(&id)).await.unwrap();
    assert_eq!(status.job.unwrap().stage, JobStage::Cancelled);
    assert!(matches!(f.manager.cancel(Some(&id)).await, Err(Refused::NotRunning(_))));
    assert_eq!(status.active.as_deref(), Some("small"));
    assert!(!status.models.iter().find(|m| m.id == "large").unwrap().installed);
    assert!(f.root().join("downloads").join(format!("{}.part", sha(&f.large))).exists(), "a retry can resume");
}

#[cfg(unix)]
#[tokio::test]
async fn removing_deletes_only_what_inspan_installed() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    let mine = f.root().join("models/my-own.gguf");
    std::fs::write(&mine, b"user weights").unwrap();
    let notes = f.root().join("notes.txt");
    std::fs::write(&notes, b"mine").unwrap();
    let outside = f.h.dir.path().join("elsewhere.gguf");
    std::fs::write(&outside, b"user weights").unwrap();
    let record = f.root().join("install.json");
    let mut rec: Value = serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
    rec["models"]["evil"] = json!({ "file": "../elsewhere.gguf", "sha256": "x", "size": 12, "stamp": null });
    std::fs::write(&record, rec.to_string()).unwrap();
    std::fs::write(f.root().join("runtime/backup.gguf"), b"user").unwrap();
    std::fs::create_dir_all(f.root().join("downloads")).unwrap();
    std::fs::write(f.root().join("downloads/notes.txt"), b"user").unwrap();
    let lookalike = f.root().join("models/000000000000-small.gguf");
    std::fs::write(&lookalike, b"user weights").unwrap();
    let shared = f.h.dir.path().join("shared/0123456789abcdef01234567");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("keep.txt"), b"user").unwrap();
    let _ = std::fs::remove_dir_all(f.root().join("staging"));
    std::os::unix::fs::symlink(shared.parent().unwrap(), f.root().join("staging")).unwrap();

    let removed = f.manager.remove_model("small").await.unwrap();
    assert!(!f.small_file().exists());
    assert_eq!(removed.active, None, "removing the active model leaves none active");
    assert!(f.h.app.wf.unridden_installed().is_none());
    assert!(matches!(f.manager.remove_model("small").await, Err(Refused::NotInstalled(_))));

    let gone = f.manager.remove_all().await.unwrap();
    assert!(gone.runtime.is_none() && gone.models.iter().all(|m| !m.installed));
    assert!(!f.large_file().exists());
    assert!(!f.root().join("install.json").exists());
    assert_eq!(std::fs::read(&mine).unwrap(), b"user weights");
    assert_eq!(std::fs::read(&lookalike).unwrap(), b"user weights", "a prefix no pin carries is not inspan's");
    assert_eq!(std::fs::read(shared.join("keep.txt")).unwrap(), b"user", "a linked folder is not walked");
    for kept in ["runtime/backup.gguf", "downloads/notes.txt"] {
        assert_eq!(std::fs::read(f.root().join(kept)).unwrap(), b"user", "{kept} stays");
    }
    let runtime: Vec<_> = std::fs::read_dir(f.root().join("runtime")).unwrap().flatten().collect();
    assert_eq!(runtime.len(), 1, "only inspan's runtime folders go: {runtime:?}");
    assert_eq!(std::fs::read(&notes).unwrap(), b"mine");
    assert_eq!(std::fs::read(&outside).unwrap(), b"user weights");
}

#[cfg(unix)]
#[tokio::test]
async fn the_local_provider_tells_installed_from_not_installed() {
    let config = Config {
        decisions: DecisionsConfig { provider: Some(DecisionProvider::Unridden), ..DecisionsConfig::default() },
        ..Config::default()
    };
    let f = Fixture::with(config).await;
    let ask = || Decide {
        state: json!("state"),
        questions: BTreeMap::from([(
            "q".to_string(),
            Query::Noul { instructions: Some(json!("i")), yes: None, no: None },
        )]),
        rubric: "activity-1".into(),
        deadline: None,
    };
    let before = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert_eq!(before.code(), "unavailable");
    assert!(before.to_string().contains("not installed"), "{before}");
    assert_eq!(f.manager.worker().state, inspan::unridden_run::WorkerState::Unavailable);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.manager.worker().state, inspan::unridden_run::WorkerState::Installed);
    let after = f.h.app.wf.decide(ask()).await.unwrap_err();
    assert_eq!(after.code(), "unavailable");
    assert!(after.to_string().contains("starting"), "{after}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let view = loop {
        let view = f.manager.worker();
        if view.state == inspan::unridden_run::WorkerState::Unavailable {
            break view;
        }
        assert!(std::time::Instant::now() < deadline, "{view:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    let reason = view.reason.unwrap();
    if UnriddenServer::linked_available() {
        assert!(reason.contains("exited") || reason.contains("could not run"), "{reason}");
    } else {
        assert!(reason.contains("could not run"), "{reason}");
    }
}

pub(crate) struct Board {
    pub(crate) f: Fixture,
    base: String,
    http: reqwest::Client,
}

impl Board {
    async fn start() -> Board {
        Board::on(Fixture::new().await).await
    }

    pub(crate) async fn on(f: Fixture) -> Board {
        let (listener, addr) = server::bind(0).await.unwrap();
        let app = f.h.app.clone();
        tokio::spawn(async move {
            let _ = server::serve(app, listener, std::future::pending()).await;
        });
        Board { f, base: format!("http://{addr}"), http: reqwest::Client::builder().no_proxy().build().unwrap() }
    }

    pub(crate) fn req(&self, method: &str, path: &str) -> reqwest::RequestBuilder {
        self.http.request(Method::from_bytes(method.as_bytes()).unwrap(), format!("{}{path}", self.base))
    }

    pub(crate) async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut req = self.req(method, path).header("X-Inspan-CSRF", &self.f.h.app.csrf);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let r = req.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_routes_install_switch_and_remove_through_the_settings_checks() {
    let b = Board::start().await;
    let (status, view) = b.send("GET", "/api/settings/unridden", None).await;
    assert_eq!(status, 200);
    assert_eq!(view["supported"], true);
    assert_eq!(view["models"][0]["id"], "small");

    for (method, path) in [
        ("POST", "/api/settings/unridden/install"),
        ("POST", "/api/settings/unridden/cancel"),
        ("PUT", "/api/settings/unridden/active"),
        ("DELETE", "/api/settings/unridden/models/small"),
        ("DELETE", "/api/settings/unridden"),
    ] {
        let body = json!({ "model": "small" });
        assert_eq!(
            b.req(method, path).json(&body).send().await.unwrap().status(),
            403,
            "{method} {path} with no token"
        );
        let foreign = b.req(method, path).json(&body).header("X-Inspan-CSRF", &b.f.h.app.csrf);
        let foreign = foreign.header("origin", "https://evil.example");
        assert_eq!(foreign.send().await.unwrap().status(), 403, "{method} {path} from another origin");
    }
    assert_eq!(b.f.downloads(), 0);

    let (status, _) = b.send("POST", "/api/settings/unridden/install", Some(json!({ "model": "nope" }))).await;
    assert_eq!(status, 404);
    let (status, _) = b.send("POST", "/api/settings/unridden/install", Some(json!({ "modle": "small" }))).await;
    assert_eq!(status, 400);
    let (status, started) = b.send("POST", "/api/settings/unridden/install", Some(json!({ "model": "small" }))).await;
    assert_eq!(status, 202, "{started}");
    assert_eq!(started["job"]["model"], "small");
    assert_eq!(b.f.manager.wait().await.unwrap().stage, JobStage::Done);
    let (_, view) = b.send("GET", "/api/settings/unridden", None).await;
    assert_eq!(view["active"], "small");
    assert_eq!(view["runtime"]["flavor"], "cpu");
    let (status, _) = b.send("PUT", "/api/settings/unridden/active", Some(json!({ "model": "large" }))).await;
    assert_eq!(status, 404, "only an installed model can be active");
    assert_eq!(view["removable"], true);
    let (status, _) = b.send("POST", "/api/settings/unridden/cancel", Some(json!({ "job": "an-older-job" }))).await;
    assert_eq!(status, 409, "a cancel names the job it means");
    let (status, _) = b.send("POST", "/api/settings/unridden/cancel", Some(json!({ "jbo": "x" }))).await;
    assert_eq!(status, 400);
    let (status, _) = b.send("POST", "/api/settings/unridden/cancel", Some(json!({}))).await;
    assert_eq!(status, 200);
    let (status, view) = b.send("DELETE", "/api/settings/unridden", None).await;
    assert_eq!(status, 200);
    assert_eq!(view["active"], Value::Null);
    assert_eq!(view["removable"], false);

    b.f.host.set(|p| p.platform = MACOS_X64.into());
    let (status, refused) = b.send("POST", "/api/settings/unridden/install", Some(json!({ "model": "small" }))).await;
    assert_eq!(status, 422);
    assert!(refused["error"].as_str().unwrap().contains("Rosetta"), "{refused}");
    b.f.on_a_mac(24 * GIB);
    let (status, refused) = b.send("POST", "/api/settings/unridden/install", Some(json!({ "model": "large" }))).await;
    assert_eq!(status, 422);
    assert!(refused["error"].as_str().unwrap().contains("Install Small instead"), "{refused}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_damaged_record_stops_installs_and_keeps_the_runtime() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let runtime = f.runtimes();
    let twice = br#"{"runtime":null,"models":{"small":{"file":"a","sha256":"b","size":1,"stamp":null},"small":{"file":"c","sha256":"d","size":1,"stamp":null}},"active":null}"#;
    for damaged in [&b"{}"[..], br#"{"models":{},"active":null}"#, &twice[..], br#"{"runtime":null,"models":{},"active":null,"runtime":null}"#, br#"{"runtime":{"version":"0.4.0","commit":"c","flavor":"cpu","dir":"../x","source":"s","uv":"u","worker":"w"},"models":{},"active":null}"#, br#"{"runtime":{"version":"0.4.0","commit":"c","flavor":"cpu","dir":"backup","source":"s","uv":"u","worker":"w"},"models":{},"active":null}"#, br#"{"runtime":{"version":"0.4.0","commit":"c","flavor":"cpu","dir":"0.4.0-cpu-0123456789abcdef01234567","worker":"w"},"models":{},"active":null}"#, br#"{"runtime":null,"models":{"small":{"file":"a","sha256":"b","size":1}},"active":null}"#, br#"{"runtime":{"version":"0.4.0","commit":"c","flavor":"cpu","dir":"0.4.0-cpu-0123456789abcdef01234567","server":"linked","uv":"","worker":"w"},"models":{},"active":null}"#, br#"{"runtime":{"version":"0.4.0","commit":"c","flavor":"cpu","dir":"0.4.0-cpu-0123456789abcdef01234567","server":"linked","source":null,"uv":"","worker":"w"},"models":{},"active":null}"#, br#"{"runtime":{"version":"0.4.0","commit":"c","flavor":"cpu","dir":"0.4.0-cpu-0123456789abcdef01234567","server":"linked","source":"","worker":"w"},"models":{},"active":null}"#, br#"{"runtime":{"version":"0.4.0","commit":"c","flavor":"cpu","dir":"0.4.0-cpu-0123456789abcdef01234567","server":"linked","source":"","uv":null,"worker":"w"},"models":{},"active":null}"#] {
        std::fs::write(f.root().join("install.json"), damaged).unwrap();
        let refused = f.manager.install("large", None).await.unwrap_err();
        assert!(refused.to_string().contains("is damaged"), "{refused}");
        assert_eq!(f.runtimes(), runtime);
    }
    std::fs::write(f.root().join("install.json"), b"{ not json").unwrap();
    let refused = f.manager.install("large", None).await.unwrap_err();
    assert!(refused.to_string().contains("is damaged"), "{refused}");
    assert!(matches!(f.manager.activate("small").await, Err(Refused::Failed(_))));
    assert!(matches!(f.manager.remove_model("small").await, Err(Refused::Failed(_))));
    assert_eq!(f.runtimes(), runtime);
    assert!(f.small_file().exists());
    f.manager.remove_all().await.unwrap();
    assert!(!f.small_file().exists() && f.runtimes().is_empty(), "removing everything is the way back");
    assert_eq!(f.install("small").await.stage, JobStage::Done);
}

#[cfg(unix)]
#[tokio::test]
async fn weights_left_by_an_interrupted_commit_are_verified_and_adopted() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    std::fs::write(f.large_file(), &f.large).unwrap();
    let fetched = f.downloads();
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    assert_eq!(f.downloads(), fetched, "the stranded file is reused");
    assert!(f.manager.status().await.models.iter().all(|m| m.installed));
}

#[cfg(unix)]
#[tokio::test]
async fn a_changed_weights_file_is_no_longer_installed_until_it_verifies_again() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let mtime = std::fs::metadata(f.small_file()).unwrap().modified().unwrap();
    let mut swapped = f.small.clone();
    swapped[0] ^= 0xff;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    std::fs::write(f.small_file(), &swapped).unwrap();
    std::fs::File::options().write(true).open(f.small_file()).unwrap().set_modified(mtime).unwrap();
    assert!(f.h.app.wf.unridden_installed().is_none(), "same size and mtime, different bytes");
    let fetched = f.downloads();
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.downloads(), fetched + 1, "the bad file failed its digest and was fetched again");
    assert_eq!(std::fs::read(f.small_file()).unwrap(), f.small);
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().weights, sha(&f.small));
}

#[cfg(unix)]
#[tokio::test]
async fn a_complete_partial_download_is_verified_and_kept() {
    let f = Fixture::new().await;
    let downloads = f.root().join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::write(downloads.join(format!("{}.part", sha(&f.small))), &f.small).unwrap();
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert!(f.release.seen().iter().all(|(p, _)| p != "/small.gguf"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_new_pin_installs_beside_the_old_weights_and_retires_them() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let newer: Vec<u8> = f.small.iter().map(|b| b.wrapping_add(1)).collect();
    f.release.put("/small-2.gguf", newer.clone());
    let mut manifest = f.manifest.clone();
    let pin = &mut manifest.models[0].quants[0].artifact;
    pin.url = pin.url.replace("/small.gguf", "/small-2.gguf");
    pin.sha256 = sha(&newer);
    let upgraded = f.twin(manifest);
    upgraded.install("small", None).await.unwrap();
    assert_eq!(upgraded.wait().await.unwrap().stage, JobStage::Done);
    assert_eq!(upgraded.installed().unwrap().weights, sha(&newer));
    assert!(!f.small_file().exists(), "the old pin's file is retired once the record names the new one");
    assert_eq!(std::fs::read(f.model(&newer, "small")).unwrap(), newer);
}

#[cfg(unix)]
#[tokio::test]
async fn a_second_service_on_the_same_folder_waits_for_the_install() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    f.release.mode("/large.gguf", Mode::Hold);
    f.manager.install("large", None).await.unwrap();
    let other = f.twin(f.manifest.clone());
    assert!(matches!(other.install("large", None).await, Err(Refused::Busy)));
    assert!(matches!(other.remove_all().await, Err(Refused::Busy)));
    assert!(matches!(other.activate("small").await, Err(Refused::Busy)));
    f.manager.cancel(None).await.unwrap();
    assert!(other.activate("small").await.is_ok(), "the folder is free once the install ends");
    other.remove_all().await.unwrap();
    assert!(f.root().join(".install.json.inspan-lock").exists(), "the lock file outlives a removal");
    other.install("large", None).await.unwrap();
    assert!(matches!(f.manager.install("small", None).await, Err(Refused::Busy)), "one lock, not two");
    assert_eq!(other.cancel(None).await.unwrap().job.unwrap().stage, JobStage::Cancelled);
}

#[cfg(unix)]
#[tokio::test]
async fn an_apple_silicon_mac_installs_the_metal_worker_with_the_arm64_uv() {
    let f = Fixture::with(Fixture::with_python_config(Config::default())).await;
    f.on_a_mac(48 * GIB);
    let status = f.manager.status().await;
    assert!(status.supported && status.refused.is_none(), "{:?}", status.refused);
    assert_eq!((status.flavor, status.memory), (Some(Flavor::Metal), Some(48 * GIB)));
    let small = &status.models[0];
    assert_eq!((small.hardware.as_str(), small.memory, small.refused.as_deref()), ("metal small", Some(6 * GIB), None));
    let ids: Vec<&str> = small.downloads.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["source", "uv", "worker-metal", "model-small"]);
    assert!(small.downloads[1].url.ends_with("/uv-macos.tar.gz"));
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().flavor, Flavor::Metal);
    let fetched = f.fetched();
    assert!(fetched.contains(&"/worker-metal.tar.gz".to_string()) && fetched.contains(&"/uv-macos.tar.gz".to_string()));
    assert!(!fetched.iter().any(|p| p == "/uv.tar.gz" || p.starts_with("/worker-c")), "{fetched:?}");
    let args = std::fs::read_to_string(f.root().join("runtime").join(&f.runtimes()[0]).join("venv/args")).unwrap();
    assert!(args.lines().any(|a| a == "--frozen") && args.lines().any(|a| a == "--no-build"), "{args}");
    let status = f.manager.status().await;
    assert_eq!(status.runtime.unwrap().flavor, Flavor::Metal);
    assert!(status.models[0].installed && status.models[0].active);

    if UnriddenServer::linked_available() {
        let f = Fixture::new().await;
        f.on_a_mac(48 * GIB);
        let status = f.manager.status().await;
        let ids: Vec<&str> = status.models[0].downloads.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["worker-metal", "model-small"]);
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.fetched(), ["/worker-metal.tar.gz", "/small.gguf"]);
        let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
        assert!(runtime.join("worker/build/unridden-worker").is_file() && !runtime.join("uv").exists());
    }
}

#[tokio::test]
async fn a_mac_short_on_memory_is_steered_to_the_model_that_fits() {
    let f = Fixture::new().await;
    f.on_a_mac(24 * GIB);
    let status = f.manager.status().await;
    assert!(status.supported);
    let (small, large) = (&status.models[0], &status.models[1]);
    assert_eq!(small.refused, None, "a 24 GiB Mac runs the smaller model");
    let why = large.refused.as_deref().unwrap();
    assert!(why.contains("18 GiB") && why.contains("at least 26 GiB") && why.contains("has 24 GiB"), "{why}");
    assert!(why.contains("Install Small instead"), "{why}");
    assert!(large.downloads.is_empty() && large.required == 0, "a model that can't run offers no install");
    assert!(!small.downloads.is_empty() && small.required > 0);
    let refused = f.manager.install("large", None).await.unwrap_err();
    assert!(matches!(&refused, Refused::Unsupported(w) if w == why), "{refused}");

    f.on_a_mac(8 * GIB);
    let status = f.manager.status().await;
    assert!(status.models.iter().all(|m| m.refused.as_deref().is_some_and(|w| w.contains("Neither local model"))));
    f.host.set(|p| p.memory = None);
    let refused = f.manager.install("small", None).await.unwrap_err();
    assert!(refused.to_string().contains("could not read this machine's memory size"), "{refused}");

    f.on_a_mac(32 * GIB);
    assert!(f.manager.status().await.models.iter().all(|m| m.refused.is_none()), "32 GiB fits both");
    f.host.set(|p| p.macos = Some((13, 6)));
    let refused = f.manager.install("small", None).await.unwrap_err();
    assert!(refused.to_string().contains("needs macOS 14.0 or newer, and this Mac runs 13.6"), "{refused}");
    f.host.set(|p| p.macos = None);
    assert!(
        f.manager.install("small", None).await.unwrap_err().to_string().contains("could not read this Mac's macOS")
    );
    assert_eq!(f.downloads(), 0, "nothing was fetched");

    f.host.set(|p| {
        p.platform = LINUX_X64.into();
        p.glibc = Some((2, 39));
        p.libgomp = Some(true);
        p.memory = Some(GIB);
    });
    let status = f.manager.status().await;
    assert!(status.models.iter().all(|m| m.refused.is_none() && m.memory.is_none() && m.hardware == "any"));
}

#[tokio::test]
async fn a_gpu_the_cuda_workers_were_not_built_for_gets_the_cpu_worker() {
    let f = Fixture::new().await;
    f.host.set(|p| {
        p.driver = Some((590, 1));
        p.compute = Some((7, 5));
    });
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (7, 5))]);
    assert_eq!(f.manager.status().await.flavor, Some(Flavor::Cpu));
    f.host.set(|p| p.compute = Some((8, 9)));
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (8, 9))]);
    assert_eq!(f.manager.status().await.flavor, Some(Flavor::Cuda13));
}

#[cfg(unix)]
#[tokio::test]
async fn a_model_removal_that_fails_can_be_retried() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let models = f.root().join("models");
    for locked in [0o555, 0o000] {
        std::fs::set_permissions(&models, std::fs::Permissions::from_mode(locked)).unwrap();
        let failed = f.manager.remove_model("small").await;
        std::fs::set_permissions(&models, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(failed, Err(Refused::Failed(_))), "mode {locked:o}: the file could not be deleted");
        assert!(f.small_file().exists());
        assert!(f.manager.status().await.models.iter().any(|m| m.installed), "the record still names it");
    }
    f.manager.remove_model("small").await.unwrap();
    assert!(!f.small_file().exists(), "the retry deletes what the first try left");
    assert!(matches!(f.manager.remove_model("small").await, Err(Refused::NotInstalled(_))));
}

#[cfg(unix)]
#[tokio::test]
async fn a_weights_file_inspan_did_not_write_is_left_alone() {
    let f = Fixture::new().await;
    let shared = f.h.dir.path().join("shared-models");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::create_dir_all(f.root()).unwrap();
    std::os::unix::fs::symlink(&shared, f.root().join("models")).unwrap();
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert!(shared.join(f.small_file().file_name().unwrap()).exists(), "weights land in the linked folder");
    let theirs = shared.join("theirs.gguf");
    std::fs::write(&theirs, b"user weights").unwrap();
    std::fs::rename(&theirs, f.small_file()).unwrap();
    f.manager.remove_model("small").await.unwrap();
    assert_eq!(std::fs::read(f.small_file()).unwrap(), b"user weights", "a file inspan did not write stays");
    assert!(f.manager.status().await.models.iter().all(|m| !m.installed));
}

#[cfg(unix)]
#[tokio::test]
async fn a_user_file_at_the_weights_name_is_never_replaced_moved_or_removed() {
    let f = Fixture::new().await;
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    std::fs::create_dir_all(f.root().join("models")).unwrap();
    std::fs::write(f.small_file(), b"user weights").unwrap();
    let fetched = f.downloads();
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed);
    assert!(job.error.unwrap().contains("is in the way"));
    assert_eq!(f.downloads(), fetched, "it stops before it downloads the weights");
    assert_eq!(std::fs::read(f.small_file()).unwrap(), b"user weights", "an install does not overwrite it");

    let theirs = f.root().join("theirs.gguf");
    std::fs::write(&theirs, b"user weights").unwrap();
    std::fs::rename(&theirs, f.large_file()).unwrap();
    f.manager.remove_all().await.unwrap();
    assert_eq!(std::fs::read(f.small_file()).unwrap(), b"user weights", "removal leaves it");
    assert_eq!(std::fs::read(f.large_file()).unwrap(), b"user weights", "a replacement at a recorded name stays too");
}

#[cfg(unix)]
#[tokio::test]
async fn weights_whose_metadata_changed_are_still_removed() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    std::fs::set_permissions(f.small_file(), std::fs::Permissions::from_mode(0o600)).unwrap();
    f.manager.remove_model("small").await.unwrap();
    assert!(!f.small_file().exists(), "the bytes still match, so the disk space comes back");
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_at_the_weights_name_is_never_followed_moved_or_removed() {
    let f = Fixture::new().await;
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    let theirs = f.h.dir.path().join("theirs.gguf");
    std::fs::write(&theirs, &f.small).unwrap();
    std::os::unix::fs::symlink(&theirs, f.small_file()).unwrap();
    let fetched = f.downloads();
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.unwrap().contains("is in the way"));
    assert_eq!(f.downloads(), fetched);
    f.manager.remove_all().await.unwrap();
    assert_eq!(std::fs::read_link(f.small_file()).unwrap(), theirs, "the link stays");
    assert_eq!(std::fs::read(&theirs).unwrap(), f.small);
}

#[cfg(unix)]
#[tokio::test]
async fn an_install_becomes_active_when_the_active_weights_are_gone() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    assert_eq!(f.manager.status().await.active.as_deref(), Some("small"));
    std::fs::remove_file(f.small_file()).unwrap();
    assert!(f.h.app.wf.unridden_installed().is_none());
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().weights, sha(&f.large), "a repeat install recovers");

    std::fs::remove_file(f.large_file()).unwrap();
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().weights, sha(&f.small), "a fresh install recovers");
}

#[cfg(unix)]
#[tokio::test]
async fn recovering_weights_needs_no_space_unless_they_must_be_fetched_again() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    std::fs::write(f.large_file(), &f.large).unwrap();
    std::fs::write(f.root().join("downloads").join(sha(&f.large)), b"short").unwrap();
    f.host.set(|p| p.free = Some(1000));
    let fetched = f.downloads();
    let job = f.install("large").await;
    assert_eq!(job.stage, JobStage::Done, "{job:?}");

    let mut changed = f.large.clone();
    changed[0] ^= 0xff;
    std::fs::write(f.large_file(), &changed).unwrap();
    std::fs::File::options()
        .write(true)
        .open(f.large_file())
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
        .unwrap();
    let job = f.install("large").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.unwrap().contains("Nothing was downloaded"));
    assert_eq!(f.downloads(), fetched, "it stops before it downloads");
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_inspan_cannot_use_stops_the_install_before_any_download() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new().await;
    std::fs::create_dir_all(f.root()).unwrap();
    for name in ["models", "downloads", "runtime", "staging"] {
        let dir = f.root().join(name);
        std::fs::write(&dir, b"a file").unwrap();
        assert!(matches!(f.manager.install("small", None).await, Err(Refused::Unsupported(_))), "{name} is a file");
        std::fs::remove_file(&dir).unwrap();
        std::os::unix::fs::symlink(f.root().join("gone"), &dir).unwrap();
        assert!(matches!(f.manager.install("small", None).await, Err(Refused::Unsupported(_))), "{name} dangles");
        std::fs::remove_file(&dir).unwrap();
    }
    for name in ["models", "downloads", "runtime", "staging"] {
        let dir = f.root().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for locked in [0o000, 0o555] {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(locked)).unwrap();
            let refused = f.manager.install("small", None).await;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(matches!(refused, Err(Refused::Unsupported(_))), "{name} at mode {locked:o}");
        }
    }
    assert_eq!(f.downloads(), 0);
}

#[cfg(unix)]
#[tokio::test]
async fn a_full_removal_that_cannot_read_a_folder_fails_and_can_be_retried() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    for name in ["runtime", "downloads", "staging", "models"] {
        let dir = f.root().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let failed = f.manager.remove_all().await;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(failed, Err(Refused::Failed(_))), "{name}: {failed:?}");
        assert!(f.root().join("install.json").exists(), "{name}: the record stays for the retry");
    }
    f.manager.remove_all().await.unwrap();
    assert!(!f.root().join("install.json").exists() && f.runtimes().is_empty() && !f.small_file().exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_that_reuses_the_recorded_inode_is_still_not_inspans() {
    use std::os::unix::fs::MetadataExt;
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let old = std::fs::metadata(f.small_file()).unwrap().ino();
    std::fs::remove_file(f.small_file()).unwrap();
    let theirs = f.h.dir.path().join("theirs.gguf");
    std::fs::write(&theirs, b"user weights").unwrap();
    std::os::unix::fs::symlink(&theirs, f.small_file()).unwrap();
    let new = std::fs::symlink_metadata(f.small_file()).unwrap().ino();
    let path = f.root().join("install.json");
    let mut record: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let stamp = record["models"]["small"]["stamp"].as_str().unwrap();
    record["models"]["small"]["stamp"] = json!(format!("{}.{new}", stamp.strip_suffix(&format!(".{old}")).unwrap()));
    std::fs::write(&path, record.to_string()).unwrap();
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.unwrap().contains("is in the way"));
    assert_eq!(std::fs::read_link(f.small_file()).unwrap(), theirs);
}

#[cfg(unix)]
#[tokio::test]
async fn a_runtime_missing_a_part_is_rebuilt_and_the_old_one_retired() {
    let f = Fixture::with(Fixture::with_python_config(Config::default())).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    for part in ["worker/build/unridden-worker", "venv/bin/python", "source/uv.lock", "uv/uv"] {
        let old = f.runtimes();
        std::fs::remove_file(f.root().join("runtime").join(&old[0]).join(part)).unwrap();
        assert!(f.h.app.wf.unridden_installed().is_none(), "a runtime without {part} is not installed");
        let status = f.manager.status().await;
        assert!(status.runtime.is_none(), "{part}");
        let small = status.models.iter().find(|m| m.id == "small").unwrap();
        assert!(small.installed && small.required > 0, "Settings offers a repair: {small:?}");
        let fetched = f.downloads();
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert!(f.release.seen()[fetched..].iter().all(|(p, _)| p != "/small.gguf"), "the weights are reused");
        assert!(f.h.app.wf.unridden_installed().is_some());
        assert_eq!(f.runtimes().len(), 1);
        assert_ne!(f.runtimes(), old);
    }

    if UnriddenServer::linked_available() {
        let f = Fixture::new().await;
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        for part in ["worker/build/unridden-worker", "worker/build.json"] {
            let old = f.runtimes();
            std::fs::remove_file(f.root().join("runtime").join(&old[0]).join(part)).unwrap();
            assert!(f.h.app.wf.unridden_installed().is_none(), "linked runtime without {part} is not installed");
            let status = f.manager.status().await;
            assert!(status.runtime.is_none() && status.builds_runtime, "{part}");
            let fetched = f.downloads();
            assert_eq!(f.install("small").await.stage, JobStage::Done);
            assert_eq!(f.fetched()[fetched..], ["/worker-cpu.tar.gz"]);
            assert!(f.h.app.wf.unridden_installed().is_some());
            assert_eq!(f.runtimes().len(), 1);
            assert_ne!(f.runtimes(), old);
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_runtime_whose_python_never_appeared_fails_the_install() {
    let f = Fixture::with(Fixture::with_python_config(Config::default())).await;
    std::fs::create_dir_all(f.root()).unwrap();
    std::fs::write(f.root().join("no-python"), b"").unwrap();
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed);
    assert!(job.error.as_deref().unwrap().contains("without creating the runtime's Python environment"), "{job:?}");
    assert!(f.h.app.wf.unridden_installed().is_none());
    assert!(f.manager.status().await.runtime.is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_models_folder_may_be_a_link() {
    let f = Fixture::new().await;
    std::fs::create_dir_all(f.root()).unwrap();
    for name in ["downloads", "runtime", "staging"] {
        let elsewhere = f.root().join(format!("elsewhere-{name}"));
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, f.root().join(name)).unwrap();
        assert!(matches!(f.manager.install("small", None).await, Err(Refused::Unsupported(_))), "{name}");
        std::fs::remove_file(f.root().join(name)).unwrap();
    }
    assert_eq!(f.downloads(), 0);
}

async fn until_fetching(f: &Fixture, artifact: &str) {
    for _ in 0..500 {
        let job = f.manager.status().await.job.unwrap();
        if job.done > 0 && job.artifact.as_deref() == Some(artifact) && job.stage == JobStage::Downloading {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("never fetched {artifact}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_sharded_model_installs_every_file_and_settings_counts_them_all() {
    let f = Fixture::sharded(Config::default()).await;
    let status = f.manager.status().await;
    let pair = status.models.iter().find(|m| m.id == "pair").unwrap();
    assert_eq!(pair.size, (f.pair.len() + f.engram.len()) as u64, "the download is the primary and its shard");
    assert_eq!(pair.shards, [ENGRAM]);
    let ids: Vec<&str> = pair.downloads.iter().map(|d| d.id.as_str()).collect();
    if UnriddenServer::linked_available() {
        assert_eq!(ids, ["worker-cpu", "model-pair", "model-pair-engram"]);
    } else {
        assert_eq!(ids, ["source", "uv", "worker-cpu", "model-pair", "model-pair-engram"]);
    }
    assert!(pair.required > pair.size, "the disk check counts both files and the runtime");

    let job = f.install("pair").await;
    assert_eq!(job.stage, JobStage::Done, "{job:?}");
    assert_eq!(std::fs::read(f.pair_file()).unwrap(), f.pair);
    assert_eq!(std::fs::read(f.engram_file()).unwrap(), f.engram);
    let installed = f.h.app.wf.unridden_installed().unwrap();
    assert_eq!((installed.model.as_str(), installed.api_model.as_str()), ("pair", PAIR_API));
    assert_eq!(installed.weights, sha(&f.pair), "the primary GGUF's digest is the one the worker checks");
    let rec = f.record();
    assert_eq!(rec["models"]["pair"]["sha256"], sha(&f.pair));
    assert_eq!(rec["models"]["pair"]["shards"][0]["sha256"], sha(&f.engram));
    assert!(rec["models"]["pair"]["shards"][0]["stamp"].is_string());
    let status = f.manager.status().await;
    let pair = status.models.iter().find(|m| m.id == "pair").unwrap();
    assert!(pair.installed && pair.active && pair.downloads.is_empty() && pair.required == 0);

    let fetched = f.downloads();
    assert_eq!(f.install("pair").await.note.as_deref(), Some("Pair is already installed"));
    assert_eq!(f.downloads(), fetched);
    let mut stale = f.record();
    let shard = stale["models"]["pair"]["shards"][0].clone();
    stale["models"]["pair"]["shards"].as_array_mut().unwrap().push(shard);
    std::fs::write(f.root().join("install.json"), stale.to_string()).unwrap();
    assert!(f.h.app.wf.unridden_installed().is_none(), "a record that doesn't match the pin is not installed");
    let job = f.install("pair").await;
    assert_eq!((job.stage, job.note), (JobStage::Done, None), "the record is rewritten from the files on disk");
    assert_eq!(f.record()["models"]["pair"]["shards"].as_array().unwrap().len(), 1);
    assert_eq!(f.downloads(), fetched, "every file was kept");
    std::fs::remove_file(f.engram_file()).unwrap();
    assert!(f.h.app.wf.unridden_installed().is_none(), "a model missing its shard is not installed");
    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    assert_eq!(f.fetched()[fetched..], ["/pair-engram.gguf_file"], "only the missing shard is fetched again");
    assert_eq!(f.h.app.wf.unridden_installed().unwrap().api_model, PAIR_API);
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_shard_download_keeps_the_working_model_and_a_retry_resumes_only_the_shard() {
    let f = Fixture::sharded(Config::default()).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.h.app.wf.unridden_installed().unwrap();
    f.release.mode("/pair-engram.gguf_file", Mode::CutAt(100_000));
    let job = f.install("pair").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(
        job.error.as_deref().unwrap().contains("model-pair-engram") && job.error.unwrap().contains("retry resumes it")
    );
    assert_eq!(f.h.app.wf.unridden_installed().unwrap(), before, "the working model stays active");
    assert!(!f.pair_file().exists() && !f.engram_file().exists(), "nothing reaches the models folder half-done");
    assert_eq!(std::fs::read(f.cached(&f.pair)).unwrap(), f.pair, "the verified primary waits in downloads");
    let part = f.root().join("downloads").join(format!("{}.part", sha(&f.engram)));
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 100_000);
    let status = f.manager.status().await;
    let pair = status.models.iter().find(|m| m.id == "pair").unwrap();
    let ids: Vec<&str> = pair.downloads.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["model-pair-engram"], "Settings lists only the file still to fetch");
    assert_eq!(pair.required, (f.engram.len() - 100_000) as u64, "the disk check counts what is already here");

    f.release.mode("/pair-engram.gguf_file", Mode::Corrupt);
    let job = f.install("pair").await;
    assert!(job.error.as_deref().unwrap().contains("model-pair-engram does not match its pinned sha256"), "{job:?}");
    assert_eq!(f.h.app.wf.unridden_installed().unwrap(), before);
    assert!(!part.exists() && f.cached(&f.pair).exists(), "only the bad shard is discarded");

    f.release.mode("/pair-engram.gguf_file", Mode::Normal);
    let fetched = f.downloads();
    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    assert_eq!(f.fetched()[fetched..], ["/pair-engram.gguf_file"], "the verified primary is reused");
    assert_eq!(f.manager.status().await.active.as_deref(), Some("small"), "a second install keeps the active model");
    assert!(f.manager.status().await.models.iter().all(|m| m.id == "large" || m.installed));
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_record_write_puts_every_moved_file_back() {
    let f = Fixture::sharded(Config::default()).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.h.app.wf.unridden_installed().unwrap();
    let record = std::fs::read(f.root().join("install.json")).unwrap();
    let staged = f.root().join(format!("install.json.{}", std::process::id()));
    std::fs::create_dir(&staged).unwrap();
    let job = f.install("pair").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.as_deref().unwrap().contains("install.json"), "{job:?}");
    assert_eq!(std::fs::read(f.root().join("install.json")).unwrap(), record, "the record is unchanged");
    assert_eq!(f.h.app.wf.unridden_installed().unwrap(), before);
    assert!(!f.pair_file().exists() && !f.engram_file().exists(), "both moved files went back");
    assert_eq!(std::fs::read(f.cached(&f.pair)).unwrap(), f.pair);
    assert_eq!(std::fs::read(f.cached(&f.engram)).unwrap(), f.engram);

    std::fs::remove_dir(&staged).unwrap();
    let fetched = f.downloads();
    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    assert_eq!(f.downloads(), fetched, "the retry moves the verified files without fetching them again");
    assert!(f.pair_file().exists() && f.engram_file().exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_user_file_at_a_shard_name_stops_the_install_and_rolls_back_files_already_moved() {
    let f = Fixture::sharded(Config::default()).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    std::fs::write(f.engram_file(), b"user weights").unwrap();
    let fetched = f.downloads();
    let job = f.install("pair").await;
    assert!(job.error.as_deref().unwrap().contains("is in the way"), "{job:?}");
    assert_eq!(f.downloads(), fetched, "it stops before it downloads either file");
    std::fs::remove_file(f.engram_file()).unwrap();

    f.release.mode("/pair-engram.gguf_file", Mode::Slow(400));
    f.manager.install("pair", None).await.unwrap();
    until_fetching(&f, "model-pair-engram").await;
    std::fs::write(f.engram_file(), b"user weights").unwrap();
    let job = f.manager.wait().await.unwrap();
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.as_deref().unwrap().contains("is in the way"), "{job:?}");
    assert_eq!(std::fs::read(f.engram_file()).unwrap(), b"user weights", "the user's file is never replaced");
    assert!(!f.pair_file().exists(), "the primary moved before the shard failed, and went back");
    assert_eq!(std::fs::read(f.cached(&f.pair)).unwrap(), f.pair);
    assert_eq!(f.manager.status().await.active.as_deref(), Some("small"));
    assert!(f.record()["models"].get("pair").is_none());

    f.manager.remove_all().await.unwrap();
    assert_eq!(std::fs::read(f.engram_file()).unwrap(), b"user weights", "removal leaves it");
}

#[cfg(unix)]
#[tokio::test]
async fn removing_a_sharded_model_deletes_both_files_and_only_files_inspan_wrote() {
    let f = Fixture::sharded(Config::default()).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    assert!(f.record()["models"]["small"].get("shards").is_none(), "a single-file record is written as before");
    let mine = f.root().join("models/my-own.gguf_file");
    std::fs::write(&mine, b"user weights").unwrap();
    f.manager.activate("pair").await.unwrap();
    let removed = f.manager.remove_model("pair").await.unwrap();
    assert!(!f.pair_file().exists() && !f.engram_file().exists());
    assert_eq!(removed.active, None);
    assert_eq!(std::fs::read(f.small_file()).unwrap(), f.small);

    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    let theirs = f.root().join("theirs");
    std::fs::write(&theirs, b"user weights").unwrap();
    std::fs::rename(&theirs, f.engram_file()).unwrap();
    f.manager.remove_model("pair").await.unwrap();
    assert!(!f.pair_file().exists());
    assert_eq!(std::fs::read(f.engram_file()).unwrap(), b"user weights", "a replaced shard is not inspan's");
    std::fs::remove_file(f.engram_file()).unwrap();

    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    std::fs::remove_file(f.root().join("install.json")).unwrap();
    assert!(f.manager.status().await.removable, "pinned shards with no record count as removable");
    f.manager.remove_all().await.unwrap();
    assert!(!f.pair_file().exists() && !f.engram_file().exists() && !f.small_file().exists());
    assert_eq!(std::fs::read(&mine).unwrap(), b"user weights");
}

#[cfg(unix)]
#[tokio::test]
async fn models_that_share_a_shard_keep_it_until_the_last_one_goes() {
    let f = Fixture::sharded(Config::default()).await;
    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    let twin: Vec<u8> = f.pair.iter().map(|b| b.wrapping_add(7)).collect();
    f.release.put("/twin.gguf", twin.clone());
    let mut manifest = f.manifest.clone();
    let mut other = manifest.models[2].clone();
    other.id = "twin".into();
    let q = &mut other.quants[0];
    q.file = "twin.gguf".into();
    q.artifact.url = q.artifact.url.replace("/pair.gguf", "/twin.gguf");
    q.artifact.sha256 = sha(&twin);
    q.artifact.size = twin.len() as u64;
    manifest.models.push(other);
    let both = f.twin(manifest);
    let fetched = f.downloads();
    both.install("twin", None).await.unwrap();
    assert_eq!(both.wait().await.unwrap().stage, JobStage::Done);
    assert_eq!(f.fetched()[fetched..], ["/twin.gguf"], "the shard on disk is shared, not fetched again");
    let rec = f.record();
    assert_eq!(rec["models"]["twin"]["shards"][0]["file"], rec["models"]["pair"]["shards"][0]["file"]);
    assert!(f.manager.status().await.models.iter().any(|m| m.id == "pair" && m.installed), "pair still verifies");

    std::fs::remove_file(f.engram_file()).unwrap();
    let fetched = f.downloads();
    both.install("twin", None).await.unwrap();
    assert_eq!(both.wait().await.unwrap().stage, JobStage::Done);
    assert_eq!(f.fetched()[fetched..], ["/pair-engram.gguf_file"], "repairing twin fetches only the shard");
    let status = both.status().await;
    let installed: Vec<&str> = status.models.iter().filter(|m| m.installed).map(|m| m.id.as_str()).collect();
    assert_eq!(installed, ["pair", "twin"], "the repair restores pair too");
    assert_eq!(f.record()["active"], "pair", "pair stays the active model");

    both.remove_model("pair").await.unwrap();
    assert!(!f.pair_file().exists());
    assert_eq!(std::fs::read(f.engram_file()).unwrap(), f.engram, "twin still needs the shard");
    assert!(both.status().await.models.iter().any(|m| m.id == "twin" && m.installed));
    both.remove_model("twin").await.unwrap();
    assert!(!f.engram_file().exists(), "the last model takes its shard with it");
}

#[cfg(unix)]
#[tokio::test]
async fn the_disk_check_counts_every_file_of_a_sharded_model() {
    let f = Fixture::sharded(Config::default()).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let both = (f.pair.len() + f.engram.len()) as u64;
    f.host.set(|p| p.free = Some(both - 1));
    let refused = f.manager.install("pair", None).await.unwrap_err();
    assert!(matches!(&refused, Refused::NoSpace(why) if why.contains("Pair")), "{refused}");
    f.host.set(|p| p.free = Some(both));
    let fetched = f.downloads();
    assert_eq!(f.install("pair").await.stage, JobStage::Done);
    assert_eq!(f.downloads(), fetched + 2);
}

#[tokio::test]
async fn host_memory_counts_the_shards_on_linux_and_in_unified_memory_on_a_mac() {
    let f = Fixture::sharded(Config::default()).await;
    let engram = f.engram.len() as u64;
    let model = |s: &inspan::unridden::UnriddenStatus, id: &str| s.models.iter().find(|m| m.id == id).unwrap().clone();

    f.host.set(|p| p.memory = Some(8 * GIB));
    let status = f.manager.status().await;
    let pair = model(&status, "pair");
    assert_eq!(pair.memory, Some(engram), "on Linux only the shard needs host memory");
    let why = pair.refused.unwrap();
    assert!(why.contains("for the shard files the worker keeps in host memory") && why.contains("has 8 GiB"), "{why}");
    assert!(why.contains("Install Small instead"), "a model with no host-memory need fits: {why}");
    assert!(model(&status, "small").refused.is_none() && model(&status, "small").memory.is_none());
    assert!(matches!(f.manager.install("pair", None).await, Err(Refused::Unsupported(w)) if w == why));
    f.host.set(|p| p.memory = Some(9 * GIB));
    assert!(model(&f.manager.status().await, "pair").refused.is_none());
    f.host.set(|p| p.memory = None);
    let status = f.manager.status().await;
    assert!(model(&status, "pair").refused.unwrap().contains("could not read this machine's memory size"));
    assert!(model(&status, "small").refused.is_none());

    f.on_a_mac(12 * GIB);
    let status = f.manager.status().await;
    let pair = model(&status, "pair");
    assert_eq!(pair.memory, Some(4 * GIB + engram), "unified memory holds the GPU part and the shard");
    assert!(pair.refused.unwrap().contains("while it runs on the GPU"), "without the shard 12 GiB would fit");
    f.on_a_mac(13 * GIB);
    assert!(model(&f.manager.status().await, "pair").refused.is_none());
    assert_eq!(f.downloads(), 0);
}

fn blackwell(p: &mut Probe) {
    p.driver = Some((570, 1));
    p.compute = Some((12, 0));
}

pub(crate) fn on_blackwell(f: &Fixture) {
    f.host.set(blackwell);
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (12, 0))]);
}

fn on_device(device: &str) -> Config {
    let unridden = inspan::unridden_run::UnriddenRunConfig { device: device.into(), ..Default::default() };
    Config { decisions: DecisionsConfig { unridden, ..Default::default() }, ..Config::default() }
}

fn duo(s: &inspan::unridden::UnriddenStatus) -> inspan::unridden::UnriddenModel {
    s.models.iter().find(|m| m.id == "duo").unwrap().clone()
}

fn gpu(index: u32, compute: (u32, u32)) -> inspan::unridden_run::Gpu {
    inspan::unridden_run::Gpu {
        index,
        uuid: format!("GPU-{index}"),
        compute: Some(compute),
        name: format!("NVIDIA GPU {index}"),
    }
}

#[cfg(unix)]
pub(crate) async fn mixed_gpus(device: &str) -> Fixture {
    let f = Fixture::quanted(on_device(device)).await;
    f.host.set(|p| {
        p.driver = Some((570, 1));
        p.compute = Some((7, 5));
    });
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (7, 5)), gpu(1, (12, 0))]);
    f
}

#[cfg(unix)]
#[tokio::test]
async fn activation_without_a_current_runtime_uses_the_selected_gpu() {
    let f = mixed_gpus("GPU-1").await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    let mut rec = f.record();
    rec["runtime"]["version"] = json!("0.5.0");
    std::fs::write(f.root().join("install.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    let status = f.manager.status().await;
    assert!(status.runtime.is_none() && status.builds_runtime);
    assert!(duo(&status).quants.iter().any(|q| q.installed && q.runs && q.id == NVFP4));
    assert_eq!(f.manager.activate("duo").await.unwrap().active.as_deref(), Some("duo"));
}

#[cfg(unix)]
#[tokio::test]
async fn auto_cannot_activate_on_an_unusable_installed_cuda_worker() {
    let f = mixed_gpus("1").await;
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.record();
    set_device(&f, "auto").await;
    for gpus in [Some(vec![gpu(0, (7, 5)), gpu(1, (12, 0))]), None] {
        *f.host.gpus.lock().unwrap() = gpus;
        let status = f.manager.status().await;
        assert_eq!(status.runtime.unwrap().flavor, Flavor::Cuda12);
        assert!(status.builds_runtime && status.flavor == Some(Flavor::Cpu));
        let small = status.models.iter().find(|m| m.id == "small").unwrap();
        assert!(small.installed && !small.quants.iter().any(|q| q.runs));
        assert!(matches!(f.manager.activate("small").await, Err(Refused::Unsupported(_))));
        assert_eq!(f.record(), before);
    }
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.manager.status().await.active.as_deref(), Some("small"), "a CPU bundle cannot retain active NVFP4");
    assert_eq!(f.manager.activate("small").await.unwrap().runtime.unwrap().flavor, Flavor::Cpu);
}

#[cfg(unix)]
#[tokio::test]
async fn an_install_reusing_the_cuda_runtime_replaces_an_active_quant_the_cpu_cannot_run() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    let runtimes = f.runtimes();
    set_device(&f, "cpu").await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.runtimes(), runtimes, "the CUDA runtime is reused");
    assert_eq!(f.manager.status().await.active.as_deref(), Some("small"));
}

#[cfg(unix)]
#[tokio::test]
async fn reinstalling_replaces_an_active_quant_the_device_cannot_run() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    f.manager.activate("duo").await.unwrap();
    set_device(&f, "cpu").await;
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Done, "{job:?}");
    assert_eq!(f.manager.status().await.active.as_deref(), Some("small"));
}

#[cfg(unix)]
#[tokio::test]
async fn an_install_keeps_an_active_quant_the_device_still_runs() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.manager.status().await.active.as_deref(), Some("duo"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_recovered_gpu_prevents_an_automatic_downgrade_during_repair() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    let before = f.record();
    let runtimes = f.runtimes();
    *f.host.gpus.lock().unwrap() = None;
    let (started, finish) = f.host.hold_gpus();
    let recover = async {
        started.await.unwrap();
        on_blackwell(&f);
        finish.send(()).unwrap();
    };
    let (job, ()) = tokio::join!(f.install("small"), recover);
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.unwrap().contains("CUDA"));
    assert_eq!(f.runtimes(), runtimes);
    assert_eq!(f.record(), before);
    assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cuda12);
}

#[cfg(unix)]
#[tokio::test]
async fn reusing_cuda_on_ada_or_cpu_cannot_keep_active_nvfp4() {
    for (device, installed) in [("auto", true), ("auto", false), ("cpu", true), ("cpu", false)] {
        let f = Fixture::quanted(Config::default()).await;
        on_blackwell(&f);
        assert_eq!(f.install("duo").await.stage, JobStage::Done);
        if installed {
            assert_eq!(f.install("small").await.stage, JobStage::Done);
        }
        let runtimes = f.runtimes();
        assert_eq!(f.record()["active"], "duo");
        if device == "cpu" {
            set_device(&f, device).await;
        } else {
            f.host.set(|p| p.compute = Some((8, 9)));
            *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (8, 9))]);
        }
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.runtimes(), runtimes);
        assert_eq!(f.record()["active"], "small", "device: {device}, already installed: {installed}");
        assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cuda12);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn cpu_repair_refuses_a_replacement_that_exceeds_the_worker_limit() {
    let mut cfg = Config::default();
    cfg.decisions.unridden.context_tokens = Some(4096);
    let f = Fixture::quanted(cfg).await;
    on_blackwell(&f);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.record();
    let runtimes = f.runtimes();
    *f.host.gpus.lock().unwrap() = None;
    *f.host.worker_limit.lock().unwrap() = Some(2 * GIB + 250_000);
    std::fs::write(f.large_file(), &f.large).unwrap();
    let job = f.install("large").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.unwrap().contains("MemoryMax"));
    assert_eq!(std::fs::read(f.large_file()).unwrap(), f.large);
    std::fs::remove_file(f.large_file()).unwrap();
    f.release.mode("/large.gguf", Mode::CopyOnRequest(f.large_file()));
    let late = f.install("large").await;
    assert_eq!(late.stage, JobStage::Failed, "{late:?}");
    assert!(late.error.unwrap().contains("MemoryMax"));
    assert_eq!(std::fs::read(f.large_file()).unwrap(), f.large);
    assert_eq!(std::fs::read(f.cached(&f.large)).unwrap(), f.large);
    assert_eq!(f.record(), before);
    assert_eq!(f.runtimes(), runtimes);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.record()["active"], "small");
    assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cpu);
    *f.host.worker_limit.lock().unwrap() = None;
    let fetched = f.downloads();
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    assert_eq!(f.downloads(), fetched);
    assert_eq!(std::fs::read(f.large_file()).unwrap(), f.large);
    assert!(!f.cached(&f.large).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn adopting_linked_weights_preserves_the_installed_file_stamp() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let cached = f.cached(&f.large);
    std::fs::write(&cached, &f.large).unwrap();
    std::fs::hard_link(&cached, f.large_file()).unwrap();
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    assert!(f.manager.status().await.models.iter().find(|m| m.id == "large").unwrap().installed);
    f.manager.activate("large").await.unwrap();
    assert_eq!(f.manager.installed().unwrap().weights, sha(&f.large));
    assert!(cached.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn adopting_weights_leaves_a_different_same_size_cache_entry_alone() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let cached = f.cached(&f.large);
    let mut other = f.large.clone();
    other[0] ^= 0xff;
    std::fs::write(&cached, &other).unwrap();
    std::fs::write(f.large_file(), &f.large).unwrap();
    let fetched = f.downloads();
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    assert_eq!(f.downloads(), fetched);
    assert_eq!(std::fs::read(cached).unwrap(), other);
}

#[cfg(unix)]
#[tokio::test]
async fn publishing_a_late_copy_retires_only_the_unchanged_download() {
    for replaced in [false, true] {
        let f = mixed_gpus("1").await;
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        f.release.mode("/large.gguf", Mode::CopyOnRequest(f.large_file()));
        f.manager.install("large", None).await.unwrap();
        let (started, finish) = f.host.hold_gpus();
        tokio::time::timeout(std::time::Duration::from_secs(5), started).await.unwrap().unwrap();
        let cached = f.cached(&f.large);
        assert_eq!(std::fs::read(&cached).unwrap(), f.large);
        let other = vec![42; f.large.len()];
        if replaced {
            std::fs::remove_file(&cached).unwrap();
            std::fs::write(&cached, &other).unwrap();
        }
        finish.send(()).unwrap();
        let job = f.manager.wait().await.unwrap();
        assert_eq!(job.stage, JobStage::Done, "{job:?}");
        assert_eq!(std::fs::read(f.large_file()).unwrap(), f.large);
        if replaced {
            assert_eq!(std::fs::read(cached).unwrap(), other);
        } else {
            assert!(!cached.exists());
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn reactivating_without_downloads_rechecks_the_device_before_writing() {
    let f = mixed_gpus("1").await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert!(f.manager.remove_model("small").await.unwrap().active.is_none());
    let before = f.record();
    f.manager.install("duo", None).await.unwrap();
    let (started, finish) = f.host.hold_gpus();
    tokio::time::timeout(std::time::Duration::from_secs(5), started).await.unwrap().unwrap();
    set_device(&f, "cpu").await;
    finish.send(()).unwrap();
    let job = f.manager.wait().await.unwrap();
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.unwrap().contains("device changed"));
    assert_eq!(f.record(), before);
}

#[cfg(unix)]
#[tokio::test]
async fn activation_does_not_publish_a_choice_checked_on_a_previous_device() {
    let f = mixed_gpus("GPU-1").await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    let before = f.record();
    let (started, finish) = f.host.hold_gpus();
    let switch = async {
        started.await.unwrap();
        set_device(&f, "cpu").await;
        finish.send(()).unwrap();
    };
    let (result, ()) = tokio::join!(f.manager.activate("duo"), switch);
    assert!(matches!(result, Err(Refused::Unsupported(why)) if why.contains("device changed")));
    assert_eq!(f.record(), before);
}

#[cfg(unix)]
#[tokio::test]
async fn auto_chooses_an_actual_cpu_bundle_if_cuda_discovery_fails() {
    let f = Fixture::quanted(Config::default()).await;
    f.host.set(blackwell);
    assert_eq!(f.manager.status().await.flavor, Some(Flavor::Cpu));
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cpu);
}

#[cfg(unix)]
#[tokio::test]
async fn selected_blackwell_drives_both_the_worker_and_the_quant() {
    for device in ["1", "GPU-1"] {
        let f = mixed_gpus(device).await;
        let status = f.manager.status().await;
        assert_eq!(status.flavor, Some(Flavor::Cuda12), "{device}");
        assert_eq!(duo(&status).quant, NVFP4);
        let job = f.install("duo").await;
        assert_eq!((job.stage, job.quant.as_str()), (JobStage::Done, NVFP4), "{job:?}");
        assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cuda12);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn an_unlisted_gpu_refuses_even_an_any_quant_before_activation() {
    let f = mixed_gpus("1").await;
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.record();
    assert_eq!(before["active"], "duo");
    let check = async |device: &str, listed: &str| {
        set_device(&f, device).await;
        let why =
            format!("decisions.unridden.device is {device:?}, and nvidia-smi lists no such GPU (it lists {listed})");
        let status = f.manager.status().await;
        assert!(!status.supported);
        assert_eq!(status.refused.as_deref(), Some(why.as_str()));
        let small = status.models.iter().find(|m| m.id == "small").unwrap();
        assert!(small.installed && !small.quants[0].runs);
        assert!(matches!(f.manager.activate("small").await, Err(Refused::Unsupported(reason)) if reason == why));
        assert_eq!(f.record(), before);
    };
    for device in ["2", "GPU-2"] {
        check(device, "0 (GPU-0), 1 (GPU-1)").await;
    }
    f.host.set(|p| {
        p.driver = None;
        p.compute = None;
    });
    *f.host.gpus.lock().unwrap() = None;
    check("1", "none").await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_gpu_returning_during_status_cannot_make_a_refused_device_runnable() {
    let f = mixed_gpus("1").await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (7, 5))]);
    let (started, finish) = f.host.hold_gpus();
    let restore = async {
        started.await.unwrap();
        f.host.gpus.lock().unwrap().as_mut().unwrap().push(gpu(1, (12, 0)));
        finish.send(()).unwrap();
    };
    let (status, ()) = tokio::join!(f.manager.status(), restore);
    assert!(status.refused.unwrap().contains("lists no such GPU"));
    let small = status.models.iter().find(|m| m.id == "small").unwrap();
    assert!(small.installed && !small.quants[0].runs);

    f.host.set(|p| {
        p.driver = None;
        p.compute = None;
    });
    let status = f.manager.status().await;
    assert!(!status.supported);
    let small = status.models.iter().find(|m| m.id == "small").unwrap();
    assert!(small.installed && !small.quants[0].runs);
    assert!(status.refused.unwrap().contains("compatible NVIDIA driver"));
    f.host.set(blackwell);
    let status = f.manager.status().await;
    assert!(status.supported);
    assert!(status.models.iter().find(|m| m.id == "small").unwrap().quants[0].runs);
}

#[cfg(unix)]
#[tokio::test]
async fn a_named_gpu_needs_a_compatible_driver_on_linux_and_is_refused_on_a_mac() {
    let f = mixed_gpus("GPU-1").await;
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.record();
    assert_eq!(before["active"], "duo");
    let check = async |message: &str| {
        let status = f.manager.status().await;
        assert!(!status.supported);
        let why = status.refused.unwrap();
        assert!(why.contains(message), "{why}");
        assert!(!status.models.iter().find(|m| m.id == "small").unwrap().quants[0].runs);
        assert!(matches!(f.manager.activate("small").await, Err(Refused::Unsupported(reason)) if reason == why));
        assert_eq!(f.record(), before);
    };
    f.host.set(|p| p.driver = Some((510, 0)));
    check("compatible NVIDIA driver").await;
    f.on_a_mac(64 * GIB);
    f.host.set(|p| {
        p.driver = None;
        p.compute = None;
    });
    *f.host.gpus.lock().unwrap() = None;
    check("on macOS set it to").await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_driver_downgrade_blocks_cuda13_activation_and_launch_until_repair() {
    let mut f = mixed_gpus("GPU-1").await;
    for runtime in [&mut f.manifest.linked, &mut f.manifest.python.runtime] {
        let working = runtime.worker(LINUX_X64, Flavor::Cuda12).unwrap().clone();
        runtime.workers.iter_mut().find(|w| w.flavor == Flavor::Cuda13).unwrap().artifact = working;
    }
    f.h.app.wf.set_unridden(Manager::with(f.root(), f.manifest.clone(), f.host.clone()));
    f.manager = f.h.app.wf.unridden().unwrap();
    f.host.set(|p| p.driver = Some((590, 1)));
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cuda13);
    let before = f.record();
    f.host.set(|p| p.driver = Some((570, 1)));
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(1, (12, 0))]);
    for device in ["auto", "GPU-1"] {
        set_device(&f, device).await;
        let status = f.manager.status().await;
        assert!(status.supported && status.builds_runtime && status.flavor == Some(Flavor::Cuda12));
        let small = status.models.iter().find(|m| m.id == "small").unwrap();
        assert!(small.installed && !small.quants[0].runs && small.refused.is_none());
        assert!(matches!(f.manager.activate("small").await, Err(Refused::Unsupported(why)) if why.contains("CUDA 13")));
        let cfg = inspan::unridden_run::UnriddenRunConfig { device: device.into(), ..Default::default() };
        let worker = f.manager.start_worker(&cfg).await;
        assert_eq!(worker.state, inspan::unridden_run::WorkerState::Unavailable);
        assert!(worker.reason.unwrap().contains("Repair runtime"));
        assert!(worker.pid.is_none());
        assert_eq!(f.record(), before);
    }
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.manager.activate("small").await.unwrap().runtime.unwrap().flavor, Flavor::Cuda12);
}

#[cfg(unix)]
#[tokio::test]
async fn repair_preserves_cuda_when_a_named_gpu_cannot_be_resolved() {
    let f = Fixture::quanted(on_device("GPU-0")).await;
    on_blackwell(&f);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let record = f.record();
    let downloads = f.downloads();
    for gpus in [Some(vec![gpu(1, (12, 0))]), None] {
        *f.host.gpus.lock().unwrap() = gpus;
        for (model, quant) in [("small", None), ("duo", Some(NVFP4))] {
            let refused = f.manager.install(model, quant).await.unwrap_err();
            assert!(matches!(refused, Refused::Unsupported(ref why) if why.contains("GPU-0")), "{refused}");
        }
        let status = f.manager.status().await;
        assert!(status.refused.as_deref().is_some_and(|why| why.contains("GPU-0")));
        assert!(!status.builds_runtime);
        assert_eq!(f.record(), record);
        assert_eq!(f.downloads(), downloads);
        assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cuda12);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn runtime_repair_cannot_overwrite_cuda_after_a_device_change() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let record = f.record();
    let runtimes = f.runtimes();
    f.host.set(|p| {
        p.driver = None;
        p.compute = None;
    });
    *f.host.gpus.lock().unwrap() = None;
    f.release.mode("/worker-cpu.tar.gz", Mode::Slow(900));
    f.manager.install("small", None).await.unwrap();
    on_blackwell(&f);
    set_device(&f, "GPU-0").await;
    let job = f.manager.wait().await.unwrap();
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert!(job.error.unwrap().contains("GPU-0"));
    assert_eq!(f.record(), record);
    assert_eq!(f.runtimes(), runtimes);
    assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cuda12);
}

#[cfg(unix)]
#[tokio::test]
async fn a_blackwell_gpu_installs_nvfp4_and_an_override_swaps_in_ud_q4_k_xl() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    let status = f.manager.status().await;
    assert_eq!(status.flavor, Some(Flavor::Cuda12));
    let before = duo(&status);
    assert_eq!((before.quant.as_str(), before.recommended.as_deref()), (NVFP4, Some(NVFP4)));
    assert_eq!(before.sha256, sha(&f.nvfp4), "the card describes the quant inspan would install");
    assert!(before.quants.iter().all(|q| q.refused.is_none() && !q.installed), "{:?}", before.quants);
    assert!(before.downloads.iter().any(|d| d.id == "model-duo-nvfp4"));

    let job = f.install("duo").await;
    assert_eq!((job.stage, job.quant.as_str()), (JobStage::Done, NVFP4), "{job:?}");
    assert_eq!(f.record()["models"]["duo"]["quant"], NVFP4);
    assert_eq!(f.manager.installed().unwrap().weights, sha(&f.nvfp4));
    let nvfp4_file = f.model(&f.nvfp4, "duo-nvfp4");
    assert_eq!(std::fs::read(&nvfp4_file).unwrap(), f.nvfp4);
    let fetched = f.downloads();
    assert_eq!(f.install("duo").await.note.as_deref(), Some("Duo NVFP4 is already installed"));
    assert_eq!(f.downloads(), fetched);

    let job = f.install_quant("duo", Some(UD_Q4_K_XL)).await;
    assert_eq!((job.stage, job.quant.as_str()), (JobStage::Done, UD_Q4_K_XL), "{job:?}");
    assert_eq!(f.record()["models"]["duo"]["quant"], UD_Q4_K_XL);
    assert_eq!(f.manager.installed().unwrap().weights, sha(&f.duo_ud));
    assert!(!nvfp4_file.exists(), "the quant it replaced is removed");
    let after = duo(&f.manager.status().await);
    assert_eq!((after.quant.as_str(), after.recommended.as_deref()), (UD_Q4_K_XL, Some(NVFP4)));
    let installed: Vec<&str> = after.quants.iter().filter(|q| q.installed).map(|q| q.id.as_str()).collect();
    assert_eq!(installed, [UD_Q4_K_XL]);

    let fetched = f.downloads();
    let kept = f.install("duo").await;
    assert_eq!(
        kept.note.as_deref(),
        Some("Duo UD-Q4_K_XL is already installed"),
        "an override outlives a plain install"
    );
    assert_eq!(f.downloads(), fetched);
}

#[cfg(unix)]
#[tokio::test]
async fn a_quant_swap_keeps_the_old_weights_while_a_launch_holds_the_worker_lease() {
    swap_and_remove_retired_weights(false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_quant_swap_leaves_linked_weights_for_explicit_removal_even_with_a_free_lease() {
    swap_and_remove_retired_weights(true).await;
}

#[cfg(unix)]
async fn swap_and_remove_retired_weights(linked: bool) {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    if linked {
        let shared = f.h.dir.path().join("shared-models");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(f.root()).unwrap();
        std::os::unix::fs::symlink(&shared, f.root().join("models")).unwrap();
    }
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    let old = f.model(&f.nvfp4, "duo-nvfp4");
    let lease = (!linked).then(|| {
        let lease = std::fs::File::open(f.root().join(".worker.inspan-lock")).unwrap();
        lease.lock().unwrap();
        lease
    });

    assert_eq!(f.install_quant("duo", Some(UD_Q4_K_XL)).await.stage, JobStage::Done);
    assert_eq!(f.manager.installed().unwrap().weights, sha(&f.duo_ud));
    assert_eq!(std::fs::read(&old).unwrap(), f.nvfp4);

    if let Some(lease) = lease {
        lease.unlock().unwrap();
    }
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert!(old.exists(), "an unrelated install must not delete previously deferred files");
    f.twin(f.manifest.clone()).remove_all().await.unwrap();
    assert!(!old.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_repair_keeps_damaged_weights_while_a_worker_holds_the_lease() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    std::fs::write(f.small_file(), b"damaged").unwrap();
    let lease = std::fs::File::open(f.root().join(".worker.inspan-lock")).unwrap();
    lease.lock().unwrap();

    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert_eq!(std::fs::read(f.small_file()).unwrap(), b"damaged");
    assert!(f.cached(&f.small).exists());

    lease.unlock().unwrap();
    let retry = f.install("small").await;
    assert_eq!(retry.stage, JobStage::Done, "{retry:?}");
    assert_eq!(std::fs::read(f.small_file()).unwrap(), f.small);
}

#[cfg(unix)]
#[tokio::test]
async fn every_other_host_picks_ud_q4_k_xl_and_nvfp4_is_refused_before_any_download() {
    struct Host {
        what: &'static str,
        config: Config,
        set: fn(&mut Probe),
        gpus: Option<Vec<inspan::unridden_run::Gpu>>,
        says: &'static str,
    }
    let hosts = [
        Host {
            what: "a pre-Blackwell GPU",
            config: Config::default(),
            set: |p| {
                p.driver = Some((590, 1));
                p.compute = Some((8, 9));
            },
            gpus: Some(vec![gpu(0, (8, 9))]),
            says: "compute capability 8.9",
        },
        Host {
            what: "a Blackwell GPU nvidia-smi lists no device for",
            config: Config::default(),
            set: blackwell,
            gpus: None,
            says: "runs on the CPU",
        },
        Host {
            what: "an unknown compute capability",
            config: Config::default(),
            set: |p| p.driver = Some((590, 1)),
            gpus: None,
            says: "runs on the CPU",
        },
        Host { what: "the CPU", config: Config::default(), set: |_| {}, gpus: None, says: "runs on the CPU" },
        Host { what: "device cpu", config: on_device("cpu"), set: blackwell, gpus: None, says: "runs on the CPU" },
        Host {
            what: "a named pre-Blackwell GPU",
            config: on_device("1"),
            set: blackwell,
            gpus: Some(vec![gpu(0, (12, 0)), gpu(1, (8, 9))]),
            says: "compute capability 8.9",
        },
        Host {
            what: "an Apple Silicon Mac",
            config: Config::default(),
            set: |p| {
                p.platform = MACOS_ARM64.into();
                p.glibc = None;
                p.libgomp = None;
                p.macos = Some((15, 4));
                p.memory = Some(64 * GIB);
            },
            gpus: None,
            says: "the Apple GPU",
        },
    ];
    for host in hosts {
        let f = Fixture::quanted(host.config).await;
        f.host.set(host.set);
        *f.host.gpus.lock().unwrap() = host.gpus;
        let d = duo(&f.manager.status().await);
        assert_eq!((d.quant.as_str(), d.recommended.as_deref()), (UD_Q4_K_XL, Some(UD_Q4_K_XL)), "{}", host.what);
        let nvfp4 = d.quants.iter().find(|q| q.id == NVFP4).unwrap();
        let why = nvfp4.refused.as_deref().unwrap_or_default();
        assert!(why.contains("compute capability 10.0") && why.contains(host.says), "{}: {why}", host.what);
        assert!(nvfp4.downloads.is_empty() && nvfp4.required == 0, "{}", host.what);
        let refused = f.manager.install("duo", Some(NVFP4)).await.unwrap_err();
        let Refused::Unsupported(why) = refused else { panic!("{}: {refused}", host.what) };
        assert!(why.contains("UD-Q4_K_XL runs here") && why.contains("Nothing was downloaded"), "{}: {why}", host.what);
        assert_eq!(f.downloads(), 0, "{}: nothing is fetched for a refused quant", host.what);
    }

    let f = Fixture::quanted(Config::default()).await;
    let job = f.install("duo").await;
    assert_eq!((job.stage, job.quant.as_str()), (JobStage::Done, UD_Q4_K_XL), "{job:?}");
    assert!(!f.fetched().iter().any(|p| p == "/duo-nvfp4.gguf"));
    assert!(
        matches!(f.manager.install("duo", Some("fp8")).await, Err(Refused::UnknownQuant(m, q)) if m == "duo" && q == "fp8")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_quant_the_host_no_longer_runs_is_not_made_active_or_started() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    f.manager.activate("small").await.unwrap();
    f.host.set(|p| p.compute = Some((8, 9)));
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (8, 9))]);
    let refused = f.manager.activate("duo").await.unwrap_err();
    let Refused::Unsupported(why) = refused else { panic!("{refused}") };
    assert!(why.contains("Duo NVFP4 needs") && why.contains("Duo was not made active"), "{why}");
    let status = f.manager.status().await;
    assert_eq!(status.active.as_deref(), Some("small"));
    let d = duo(&status);
    assert!(d.installed && d.quant == NVFP4 && d.refused.as_deref().is_some_and(|w| w.contains("8.9")), "{d:?}");
    assert!(!d.quants.iter().find(|q| q.id == NVFP4).unwrap().runs);

    on_blackwell(&f);
    f.manager.activate("duo").await.unwrap();
    let on_cpu = inspan::unridden_run::UnriddenRunConfig { device: "cpu".into(), ..Default::default() };
    set_device(&f, "cpu").await;
    let worker = f.manager.start_worker(&on_cpu).await;
    let why = worker.reason.unwrap_or_default();
    assert_eq!(worker.state, inspan::unridden_run::WorkerState::Unavailable, "{why}");
    assert!(why.contains("Duo NVFP4 needs") && why.contains("run on the CPU"), "{why}");
    set_device(&f, "auto").await;
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (8, 9))]);
    let worker = f.manager.start_worker(&inspan::unridden_run::UnriddenRunConfig::default()).await;
    let why = worker.reason.unwrap_or_default();
    assert!(why.contains("compute capability 8.9"), "the GPU the worker would take can't run NVFP4: {why}");
    assert!(f.manager.worker().pid.is_none(), "no worker process started");
}

#[cfg(unix)]
#[tokio::test]
async fn activation_judges_the_installed_worker_not_the_one_an_install_would_build() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install("duo").await.stage, JobStage::Done);
    f.host.set(|p| {
        p.driver = None;
        p.compute = None;
    });
    *f.host.gpus.lock().unwrap() = None;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    f.manager.activate("small").await.unwrap();
    assert_eq!(f.manager.status().await.runtime.map(|r| r.flavor), Some(Flavor::Cpu));

    on_blackwell(&f);
    let refused = f.manager.activate("duo").await.unwrap_err();
    let Refused::Unsupported(why) = refused else { panic!("{refused}") };
    assert!(why.contains("Duo NVFP4 needs") && why.contains("runs on the CPU"), "{why}");
    let status = f.manager.status().await;
    assert_eq!(status.active.as_deref(), Some("small"));
    let d = duo(&status);
    let nvfp4 = d.quants.iter().find(|q| q.id == NVFP4).unwrap();
    assert!(!nvfp4.runs && nvfp4.refused.is_none(), "a repair would build the CUDA worker again: {d:?}");
    assert_eq!(d.recommended.as_deref(), Some(NVFP4));
    assert!(status.builds_runtime);
}

#[cfg(unix)]
#[tokio::test]
async fn a_device_change_during_a_swap_keeps_the_working_quant() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install_quant("duo", Some(UD_Q4_K_XL)).await.stage, JobStage::Done);
    let ud_file = f.model(&f.duo_ud, "duo-ud");
    f.release.mode("/duo-nvfp4.gguf", Mode::Slow(1500));
    f.manager.install("duo", Some(NVFP4)).await.unwrap();
    set_device(&f, "cpu").await;

    let job = f.manager.wait().await.unwrap();
    let why = job.error.unwrap_or_default();
    assert_eq!(job.stage, JobStage::Failed, "{why}");
    assert!(why.contains("Duo NVFP4 needs") && why.contains("Nothing was replaced"), "{why}");
    assert_eq!(f.record()["models"]["duo"]["quant"], UD_Q4_K_XL);
    assert_eq!(std::fs::read(&ud_file).unwrap(), f.duo_ud, "the working quant stays on disk");
    assert_eq!(f.manager.installed().unwrap().weights, sha(&f.duo_ud));
    assert!(f.cached(&f.nvfp4).exists(), "the download is kept for the next install");
}

pub(crate) async fn set_device(f: &Fixture, device: &str) {
    let mut decisions = f.h.app.wf.config().decisions.clone();
    decisions.unridden.device = device.into();
    let file = f.h.dir.path().join("inspan-config.json");
    std::fs::write(&file, json!({ "decisions": decisions }).to_string()).unwrap();
    f.h.app.wf.set_config_path(file);
    f.h.app.wf.reload_config().await.unwrap();
}

pub(crate) async fn set_server(f: &Fixture, server: UnriddenServer) {
    let mut decisions = f.h.app.wf.config().decisions.clone();
    decisions.unridden.server = Some(server);
    let file = f.h.dir.path().join("inspan-config.json");
    std::fs::write(&file, json!({ "decisions": decisions }).to_string()).unwrap();
    f.h.app.wf.set_config_path(file);
    f.h.app.wf.reload_config().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_swap_checks_the_device_reading_its_record_is_guarded_on() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install_quant("duo", Some(UD_Q4_K_XL)).await.stage, JobStage::Done);
    let ud_file = f.model(&f.duo_ud, "duo-ud");
    f.release.mode("/duo-nvfp4.gguf", Mode::Slow(1500));
    f.manager.install("duo", Some(NVFP4)).await.unwrap();
    let (started, finish) = f.host.hold_gpus();
    set_device(&f, "cpu").await;
    started.await.unwrap();
    set_device(&f, "auto").await;
    finish.send(()).unwrap();

    let job = f.manager.wait().await.unwrap();
    let why = job.error.unwrap_or_default();
    assert_eq!(job.stage, JobStage::Failed, "{why}");
    assert!(why.contains("Duo NVFP4 needs") && why.contains("Nothing was replaced"), "{why}");
    assert_eq!(f.record()["models"]["duo"]["quant"], UD_Q4_K_XL);
    assert_eq!(std::fs::read(&ud_file).unwrap(), f.duo_ud, "the working quant stays on disk");
}

#[cfg(unix)]
#[tokio::test]
async fn a_plain_repair_keeps_a_manual_quant_whose_files_need_repair() {
    let f = Fixture::quanted(Config::default()).await;
    on_blackwell(&f);
    assert_eq!(f.install_quant("duo", Some(UD_Q4_K_XL)).await.stage, JobStage::Done);
    let ud_file = f.model(&f.duo_ud, "duo-ud");
    std::fs::remove_file(&ud_file).unwrap();
    let d = duo(&f.manager.status().await);
    assert!(!d.installed, "{d:?}");
    assert_eq!(
        (d.quant.as_str(), d.recommended.as_deref()),
        (UD_Q4_K_XL, Some(NVFP4)),
        "Settings shows the quant a repair takes"
    );
    let job = f.install("duo").await;
    assert_eq!((job.stage, job.quant.as_str()), (JobStage::Done, UD_Q4_K_XL), "{job:?}");
    assert_eq!(std::fs::read(&ud_file).unwrap(), f.duo_ud);
    assert!(!f.fetched().iter().any(|p| p == "/duo-nvfp4.gguf"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_record_from_before_quants_still_loads_as_the_quant_it_holds() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let mut record = f.record();
    assert_eq!(record["models"]["small"]["quant"], UD_Q4_K_XL);
    record["models"]["small"].as_object_mut().unwrap().remove("quant");
    std::fs::write(f.root().join("install.json"), serde_json::to_vec_pretty(&record).unwrap()).unwrap();
    let status = f.manager.status().await;
    let small = status.models.iter().find(|m| m.id == "small").unwrap();
    assert!(small.installed && small.active && small.quant == UD_Q4_K_XL, "{small:?}");
    assert_eq!(f.manager.installed().unwrap().weights, sha(&f.small));
    let fetched = f.downloads();
    assert_eq!(f.install("small").await.note.as_deref(), Some("Small is already installed"));
    assert_eq!(f.downloads(), fetched);
    assert_eq!(f.install("large").await.stage, JobStage::Done);
    assert!(
        f.record()["models"]["small"].get("quant").is_none(),
        "an untouched record entry is written back as it was"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn the_install_route_takes_an_optional_quant() {
    let b = Board::on(Fixture::quanted(Config::default()).await).await;
    let (_, view) = b.send("GET", "/api/settings/unridden", None).await;
    let duo = view["models"].as_array().unwrap().iter().find(|m| m["id"] == "duo").unwrap().clone();
    assert_eq!((duo["quant"].clone(), duo["recommended"].clone()), (json!(UD_Q4_K_XL), json!(UD_Q4_K_XL)));
    assert_eq!(duo["quants"].as_array().unwrap().len(), 2);
    let install = |body| b.send("POST", "/api/settings/unridden/install", Some(body));
    let (status, why) = install(json!({ "model": "duo", "quant": NVFP4 })).await;
    assert_eq!(status, 422, "{why}");
    assert!(why["error"].as_str().unwrap().contains("compute capability 10.0"), "{why}");
    assert_eq!(install(json!({ "model": "duo", "quant": "fp8" })).await.0, 404);
    assert_eq!(install(json!({ "model": "duo", "quant": NVFP4, "device": "1" })).await.0, 400);
    assert_eq!(install(json!({ "model": "duo", "quant": 4 })).await.0, 400);
    assert_eq!(b.f.downloads(), 0);
    let (status, started) = install(json!({ "model": "duo", "quant": null })).await;
    assert_eq!(status, 202, "{started}");
    assert_eq!(started["job"]["quant"], UD_Q4_K_XL);
    assert_eq!(b.f.manager.wait().await.unwrap().stage, JobStage::Done);
}

#[cfg(unix)]
#[tokio::test]
async fn a_pre_change_venv_install_record_is_ready_on_both_paths_without_reinstall() {
    let f = Fixture::with(Fixture::with_python_config(Config::default())).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let mut rec = f.record();
    rec["runtime"].as_object_mut().unwrap().remove("server");
    std::fs::write(f.root().join("install.json"), serde_json::to_vec_pretty(&rec).unwrap()).unwrap();

    let fetched = f.downloads();
    let py = f.manager.status().await;
    assert_eq!(py.server, UnriddenServer::Python);
    assert!(py.runtime.is_some() && !py.builds_runtime);
    assert!(f.h.app.wf.unridden_installed().is_some());
    assert_eq!(f.install("small").await.note.as_deref(), Some("Small is already installed"));
    assert_eq!(f.downloads(), fetched);

    if UnriddenServer::linked_available() {
        set_server(&f, UnriddenServer::Linked).await;
        let linked = f.manager.status().await;
        assert_eq!(linked.server, UnriddenServer::Linked);
        assert!(linked.runtime.is_some() && !linked.builds_runtime);
        assert!(f.h.app.wf.unridden_installed().is_some());
        assert_eq!(f.install("small").await.note.as_deref(), Some("Small is already installed"));
        assert_eq!(f.downloads(), fetched);
    }
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn switching_to_python_on_a_python_free_runtime_needs_repair_then_provisions_it() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let old = f.runtimes();
    let old_dir = f.root().join("runtime").join(&old[0]);
    assert!(!old_dir.join("venv").exists() && !old_dir.join("source").exists() && !old_dir.join("uv").exists());
    assert!(f.h.app.wf.unridden_installed().is_some());

    set_server(&f, UnriddenServer::Python).await;
    let status = f.manager.status().await;
    assert_eq!(status.server, UnriddenServer::Python);
    assert!(status.runtime.is_none() && status.builds_runtime);
    assert!(f.h.app.wf.unridden_installed().is_none());
    let small = status.models.iter().find(|m| m.id == "small").unwrap();
    assert!(small.installed);
    let ids: Vec<&str> = small.downloads.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["source", "uv", "worker-cpu"]);

    let fetched = f.downloads();
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert_eq!(f.fetched()[fetched..], ["/source.tar.gz", "/uv.tar.gz", "/worker-cpu.tar.gz"]);
    let repaired = f.runtimes();
    assert_eq!(repaired.len(), 1);
    assert_ne!(repaired, old);
    assert!(f.root().join("runtime").join(&repaired[0]).join("venv/bin/python").is_file());
    assert!(f.manager.status().await.runtime.is_some() && !f.manager.status().await.builds_runtime);
    assert!(f.h.app.wf.unridden_installed().is_some());

    set_server(&f, UnriddenServer::Linked).await;
    let back = f.manager.status().await;
    assert!(back.runtime.is_some() && !back.builds_runtime);
    assert!(f.h.app.wf.unridden_installed().is_some());
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn a_linked_worker_that_lost_its_execute_bit_needs_repair() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let old = f.runtimes();
    let exe = |name: &str| f.root().join("runtime").join(name).join("worker/build/unridden-worker");
    std::fs::set_permissions(exe(&old[0]), std::fs::Permissions::from_mode(0o644)).unwrap();
    let status = f.manager.status().await;
    assert!(status.runtime.is_none() && status.builds_runtime, "{status:?}");
    assert!(f.h.app.wf.unridden_installed().is_none());

    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let repaired = f.runtimes();
    assert_eq!(repaired.len(), 1);
    assert_ne!(repaired, old);
    assert_ne!(std::fs::metadata(exe(&repaired[0])).unwrap().permissions().mode() & 0o111, 0);
    assert!(f.h.app.wf.unridden_installed().is_some());
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn a_linked_record_an_older_release_rewrote_stays_linked() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let mut rec = f.record();
    rec["runtime"].as_object_mut().unwrap().remove("server");
    std::fs::write(f.root().join("install.json"), serde_json::to_vec(&rec).unwrap()).unwrap();

    let status = f.manager.status().await;
    assert!(status.runtime.is_some() && status.active.as_deref() == Some("small"), "{status:?}");
    let fetched = f.downloads();
    let again = f.install("small").await;
    assert_eq!(again.stage, JobStage::Done, "{again:?}");
    assert_eq!(f.downloads(), fetched, "the rewritten linked runtime is reused");

    rec["runtime"]["uv"] = json!("u");
    std::fs::write(f.root().join("install.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    let refused = f.manager.install("large", None).await.unwrap_err();
    assert!(refused.to_string().contains("is damaged"), "a Python record with no source is still damaged: {refused}");
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn a_worker_bundle_without_an_executable_worker_installs_nothing() {
    let mut f = Fixture::new().await;
    let bundle = tarball(
        &[("build.json", b"{}", false), ("build/unridden-worker", b"elf", false), ("runtime/libggml.so", b"so", false)],
        &["build.json", "build", "runtime"],
    );
    f.release.put("/worker-noexec.tar.gz", bundle.clone());
    for w in f.manifest.linked.workers.iter_mut().filter(|w| w.flavor == Flavor::Cpu) {
        w.artifact.url = w.artifact.url.replace("/worker-cpu.tar.gz", "/worker-noexec.tar.gz");
        w.artifact.size = bundle.len() as u64;
        w.artifact.sha256 = sha(&bundle);
    }
    f.h.app.wf.set_unridden(Manager::with(f.root(), f.manifest.clone(), f.host.clone()));
    f.manager = f.h.app.wf.unridden().unwrap();

    let job = f.install("small").await;
    let why = job.error.unwrap_or_default();
    assert_eq!(job.stage, JobStage::Failed, "{why}");
    assert!(why.contains("has no executable Sidepull worker"), "{why}");
    assert!(f.runtimes().is_empty());
    assert!(f.h.app.wf.unridden_installed().is_none());
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn a_server_change_during_a_model_only_install_replaces_nothing() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let before = f.record();
    f.release.mode("/large.gguf", Mode::Slow(1500));
    f.manager.install("large", None).await.unwrap();
    set_server(&f, UnriddenServer::Python).await;

    let job = f.manager.wait().await.unwrap();
    let why = job.error.unwrap_or_default();
    assert_eq!(job.stage, JobStage::Failed, "{why}");
    assert!(why.contains("decisions.unridden.server changed during the install"), "{why}");
    assert_eq!(f.record(), before);
    assert!(!f.large_file().exists());
    assert!(f.cached(&f.large).exists(), "the download is kept for the next install");
}

#[cfg(unix)]
#[tokio::test]
async fn an_offline_repair_is_served_entirely_from_the_download_cache() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let old = f.runtimes();
    let worker_bytes = f.worker_bytes("/worker-cpu.tar.gz");
    std::fs::create_dir_all(f.root().join("downloads")).unwrap();
    std::fs::write(f.cached(&worker_bytes), &worker_bytes).unwrap();
    if !UnriddenServer::linked_available() {
        for path in ["/source.tar.gz", "/uv.tar.gz"] {
            let bytes = f.worker_bytes(path);
            std::fs::write(f.cached(&bytes), &bytes).unwrap();
        }
    }
    std::fs::remove_file(f.root().join("runtime").join(&old[0]).join("worker/build/unridden-worker")).unwrap();
    let status = f.manager.status().await;
    assert!(status.runtime.is_none() && status.builds_runtime);
    assert!(status.models.iter().find(|m| m.id == "small").unwrap().downloads.is_empty());
    let before = f.downloads();
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Done, "{job:?}");
    assert_eq!(f.downloads(), before, "offline repair made zero network requests");
    assert!(f.h.app.wf.unridden_installed().is_some());
    assert_ne!(f.runtimes(), old);

    let fp = Fixture::with(Fixture::with_python_config(Config::default())).await;
    assert_eq!(fp.install("small").await.stage, JobStage::Done);
    let old_py = fp.runtimes();
    std::fs::create_dir_all(fp.root().join("downloads")).unwrap();
    for path in ["/source.tar.gz", "/uv.tar.gz", "/worker-cpu.tar.gz"] {
        let bytes = fp.worker_bytes(path);
        std::fs::write(fp.cached(&bytes), &bytes).unwrap();
    }
    std::fs::remove_file(fp.root().join("runtime").join(&old_py[0]).join("venv/bin/python")).unwrap();
    let before = fp.downloads();
    let job = fp.install("small").await;
    assert_eq!(job.stage, JobStage::Done, "{job:?}");
    assert_eq!(fp.downloads(), before, "the offline python repair downloaded no pinned archive");
    assert!(fp.h.app.wf.unridden_installed().is_some());
    assert_ne!(fp.runtimes(), old_py);
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn a_failed_python_repair_keeps_the_previous_linked_runtime_ready() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let old = f.runtimes();
    let old_record = f.record();

    set_server(&f, UnriddenServer::Python).await;
    std::fs::write(f.root().join("no-python"), b"").unwrap();
    let job = f.install("small").await;
    assert_eq!(job.stage, JobStage::Failed, "{job:?}");
    assert_eq!(f.runtimes(), old, "failed repair removes only its own staged runtime");
    assert_eq!(f.record(), old_record);

    set_server(&f, UnriddenServer::Linked).await;
    assert!(f.h.app.wf.unridden_installed().is_some(), "previous verified linked runtime stayed ready");
    assert!(f.manager.status().await.runtime.is_some());
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn removing_a_python_free_runtime_clears_it_and_keeps_user_files() {
    let f = Fixture::new().await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    let rt = f.root().join("runtime").join(&f.runtimes()[0]);
    assert!(!rt.join("source").exists() && !rt.join("uv").exists() && !rt.join("venv").exists());
    let note = f.root().join("user-note.txt");
    std::fs::write(&note, b"keep").unwrap();
    let extra = f.root().join("runtime/keep.txt");
    std::fs::write(&extra, b"keep").unwrap();

    let status = f.manager.remove_all().await.unwrap();
    assert!(status.runtime.is_none() && !status.removable);
    assert!(!rt.exists() && !f.small_file().exists() && !f.root().join("install.json").exists());
    assert_eq!(std::fs::read(&note).unwrap(), b"keep");
    assert_eq!(std::fs::read(&extra).unwrap(), b"keep");
}

/// The configured servers a build can run: its default, and Python by choice. Without the linked provider both are
/// Python.
fn configured() -> [Option<UnriddenServer>; 2] {
    [None, Some(UnriddenServer::Python)]
}

fn served_by(server: Option<UnriddenServer>) -> Config {
    let unridden = inspan::unridden_run::UnriddenRunConfig { server, ..Default::default() };
    Config { decisions: DecisionsConfig { unridden, ..Default::default() }, ..Config::default() }
}

/// What an install fetches for `server` after the linked pin moved to a Rust-only release.
pub(crate) fn rust_only_files(server: UnriddenServer) -> &'static [&'static str] {
    match server {
        UnriddenServer::Linked => &["/rust-worker-cpu.tar.gz"],
        UnriddenServer::Python => &["/source.tar.gz", "/uv.tar.gz", "/worker-cpu.tar.gz"],
    }
}

fn pinned_version(server: UnriddenServer) -> &'static str {
    if server == UnriddenServer::Linked { RUST_ONLY } else { "0.4.0" }
}

#[cfg(unix)]
#[tokio::test]
async fn a_rust_only_linked_release_installs_and_repairs_each_server_from_its_own_files() {
    for choice in configured() {
        let mut f = Fixture::with(served_by(choice)).await;
        f.adopt(f.rust_only());
        let server = choice.unwrap_or_default().effective();
        let (files, version) = (rust_only_files(server), pinned_version(server));

        let fresh = f.manager.status().await;
        assert_eq!((fresh.server, fresh.version.as_str()), (server, version));
        assert!(fresh.supported && fresh.builds_runtime, "{fresh:?}");
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.fetched(), [files, &["/small.gguf"]].concat(), "{server:?}");
        assert_eq!(f.manager.installed().unwrap().version, version);
        let before = f.record();
        assert_eq!((&before["runtime"]["server"], &before["active"]), (&json!(server), &json!("small")));
        let runtime = f.root().join("runtime").join(&f.runtimes()[0]);
        assert_eq!(runtime.join("venv").exists(), server == UnriddenServer::Python);

        let lost = if server == UnriddenServer::Linked { "worker/build/unridden-worker" } else { "venv/bin/python" };
        std::fs::remove_file(runtime.join(lost)).unwrap();
        let broken = f.manager.status().await;
        assert!(broken.runtime.is_none() && broken.builds_runtime && broken.models[0].installed, "{broken:?}");
        let fetched = f.downloads();
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.fetched()[fetched..], *files, "{server:?}");
        let after = f.record();
        assert_eq!((&after["models"], &after["active"]), (&before["models"], &before["active"]));
        assert_eq!(f.manager.installed().unwrap().version, version);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_missing_file_fails_the_install_before_it_replaces_the_working_runtime() {
    for choice in configured() {
        let mut f = Fixture::with(served_by(choice)).await;
        f.adopt(f.rust_only());
        let server = choice.unwrap_or_default().effective();
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        let (record, runtimes, installed) = (f.record(), f.runtimes(), f.manager.installed());

        f.host.set(|p| {
            p.driver = Some((570, 1));
            p.compute = Some((8, 9));
        });
        *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (8, 9))]);
        for file in rust_only_files(server) {
            let path = file.replace("worker-cpu", "worker-cuda12");
            let bytes = f.release.take(&path);
            let job = f.install("small").await;
            assert_eq!(job.stage, JobStage::Failed, "{path}: {job:?}");
            assert!(job.error.unwrap().contains("HTTP 404"), "{path}");
            assert_eq!(
                (f.record(), f.runtimes(), f.manager.installed()),
                (record.clone(), runtimes.clone(), installed.clone())
            );
            f.release.put(&path, bytes);
        }
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cuda12);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn moving_the_linked_pin_and_back_changes_only_the_linked_runtime() {
    for choice in configured() {
        let mut f = Fixture::with(served_by(choice)).await;
        let server = choice.unwrap_or_default().effective();
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.install("large").await.stage, JobStage::Done);
        f.manager.activate("large").await.unwrap();
        let (before, old) = (f.record(), f.manifest.clone());

        for (manifest, version, worker) in
            [(f.rust_only(), RUST_ONLY, "/rust-worker-cpu.tar.gz"), (old, "0.4.0", "/worker-cpu.tar.gz")]
        {
            f.adopt(manifest);
            let moved = f.manager.status().await;
            let kept = server == UnriddenServer::Python;
            assert_eq!((moved.runtime.is_some(), moved.builds_runtime), (kept, !kept), "{moved:?}");
            assert_eq!(moved.active.as_deref(), Some("large"));
            assert!(moved.models.iter().all(|m| m.installed), "{moved:?}");
            let fetched = f.downloads();
            assert_eq!(f.install("large").await.stage, JobStage::Done);
            if kept {
                assert_eq!((f.downloads(), f.record()), (fetched, before.clone()), "Python never moves");
            } else {
                assert_eq!(f.fetched()[fetched..], [worker]);
                assert_eq!(f.manager.installed().unwrap().version, version);
            }
            let now = f.record();
            assert_eq!((&now["models"], &now["active"]), (&before["models"], &before["active"]));
            assert_eq!(f.runtimes().len(), 1);
        }
    }
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn a_python_install_serves_the_linked_server_only_while_both_pin_one_release() {
    let mut f = Fixture::with(served_by(Some(UnriddenServer::Python))).await;
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    f.adopt(f.rust_only());
    let python = f.runtimes();

    set_server(&f, UnriddenServer::Linked).await;
    let status = f.manager.status().await;
    assert!(status.runtime.is_none() && status.builds_runtime && status.models[0].installed, "{status:?}");
    assert_eq!(status.version, RUST_ONLY);
    let bundle = f.release.take("/rust-worker-cpu.tar.gz");
    assert_eq!(f.install("small").await.stage, JobStage::Failed);
    set_server(&f, UnriddenServer::Python).await;
    assert_eq!(f.runtimes(), python);
    assert!(f.manager.installed().is_some(), "a failed switch keeps the Python server working");
    f.release.put("/rust-worker-cpu.tar.gz", bundle);

    for server in [UnriddenServer::Linked, UnriddenServer::Python] {
        set_server(&f, server).await;
        assert!(f.manager.installed().is_none());
        let fetched = f.downloads();
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.fetched()[fetched..], *rust_only_files(server));
        assert_eq!(f.manager.installed().unwrap().version, pinned_version(server));
        assert_eq!(f.runtimes().len(), 1);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_server_its_release_cannot_serve_is_refused_and_settings_names_the_other_one() {
    let linked = UnriddenServer::linked_available();
    let advice = |other: &str| format!("Set decisions.unridden.server to \"{other}\" to use it.");
    type Break = fn(&mut Manifest);
    let cases: [(&str, UnriddenServer, Break, &str); 5] = [
        (
            "no linked worker",
            UnriddenServer::Linked,
            |m| m.linked.workers.retain(|w| w.platform != LINUX_X64),
            "Sidepull 0.10.3 publishes no worker bundle for linux-x64",
        ),
        ("a newer glibc", UnriddenServer::Linked, |m| m.linked.glibc = Some((2, 41)), "glibc 2.41"),
        (
            "no linked flavor",
            UnriddenServer::Linked,
            |m| m.linked.workers.retain(|w| w.flavor != Flavor::Cpu),
            "Sidepull 0.10.3 publishes no cpu worker for linux-x64",
        ),
        (
            "no Python worker",
            UnriddenServer::Python,
            |m| m.python.runtime.workers.clear(),
            "Sidepull 0.4.0 publishes no worker bundle for linux-x64",
        ),
        ("no uv", UnriddenServer::Python, |m| m.python.uv.clear(), "inspan pins no uv for linux-x64"),
    ];
    for (what, server, without, says) in cases {
        if server.effective() != server {
            continue;
        }
        let mut f = Fixture::with(served_by(Some(server))).await;
        let mut manifest = f.rust_only();
        without(&mut manifest);
        f.adopt(manifest);
        let status = f.manager.status().await;
        let why = status.refused.clone().unwrap();
        assert!(!status.supported && !status.builds_runtime && why.contains(says), "{what}: {why}");
        let other = if server == UnriddenServer::Linked { UnriddenServer::Python } else { UnriddenServer::Linked };
        assert_eq!(why.contains(&advice(other.as_str())), linked, "{what}: {why}");
        let refused = f.manager.install("small", None).await.unwrap_err();
        assert!(matches!(&refused, Refused::Unsupported(e) if *e == why), "{what}: {refused}");
        assert_eq!(f.downloads(), 0, "{what}");
        if linked {
            set_server(&f, other).await;
            assert!(f.manager.status().await.supported, "{what}");
            assert_eq!(f.install("small").await.stage, JobStage::Done, "{what}");
        }
    }

    let mut f = Fixture::with(served_by(None)).await;
    f.adopt(f.rust_only());
    f.host.set(|p| p.platform = "windows-x64".into());
    let why = f.manager.status().await.refused.unwrap();
    assert!(!why.contains("decisions.unridden.server"), "neither server runs here: {why}");
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn a_refusal_names_the_other_server_only_when_it_runs_on_the_selected_device() {
    type Change = fn(&mut Manifest);
    let only_python_has_a_gpu_worker: Change = |m| {
        m.linked.workers.retain(|w| w.flavor == Flavor::Cpu);
        m.python.runtime.workers.retain(|w| w.flavor == Flavor::Cuda12);
        m.python.runtime.cuda_archs.push((10, 0));
    };
    let cases: [(&str, Change, bool); 4] = [
        ("auto", |_| {}, true),
        ("0", |_| {}, false),
        ("1", |_| {}, true),
        ("cpu", only_python_has_a_gpu_worker, true),
    ];
    for (device, change, named) in cases {
        let mut f = Fixture::with(on_device(device)).await;
        let mut manifest = f.rust_only();
        manifest.linked.glibc = Some((2, 41));
        manifest.linked.cuda_archs.push((10, 0));
        change(&mut manifest);
        f.adopt(manifest);
        f.host.set(|p| {
            p.driver = Some((570, 1));
            p.compute = Some((10, 0));
        });
        *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (10, 0)), gpu(1, (8, 9))]);
        let why = f.manager.status().await.refused.unwrap();
        assert!(why.contains("glibc 2.41"), "device {device}: {why}");
        assert_eq!(why.contains("Set decisions.unridden.server to \"python\""), named, "device {device}: {why}");
        let refused = f.manager.install("small", None).await.unwrap_err();
        assert!(matches!(&refused, Refused::Unsupported(e) if *e == why), "device {device}: {refused}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_cpu_device_installs_a_cpu_worker_when_the_release_has_none_for_the_gpu() {
    for (device, supported) in [("cpu", true), ("auto", false)] {
        let mut f = Fixture::with(on_device(device)).await;
        let mut manifest = f.manifest.clone();
        for pins in [&mut manifest.linked, &mut manifest.python.runtime] {
            pins.workers.retain(|w| w.flavor == Flavor::Cpu);
        }
        f.adopt(manifest);
        on_blackwell(&f);
        assert_eq!(f.manager.status().await.supported, supported, "device {device}");
        if supported {
            assert_eq!(f.install("small").await.stage, JobStage::Done);
            assert_eq!(f.manager.installed().unwrap().flavor, Flavor::Cpu);
        }
    }
}

#[cfg(all(unix, feature = "unridden"))]
#[tokio::test]
async fn each_server_matches_a_gpu_against_its_own_workers() {
    let mut f = Fixture::with(served_by(Some(UnriddenServer::Python))).await;
    let mut manifest = f.rust_only();
    manifest.linked.cuda_archs.push((10, 0));
    f.adopt(manifest);
    f.host.set(|p| {
        p.driver = Some((570, 1));
        p.compute = Some((10, 0));
    });
    *f.host.gpus.lock().unwrap() = Some(vec![gpu(0, (10, 0))]);
    for (server, flavor) in [(UnriddenServer::Python, Flavor::Cpu), (UnriddenServer::Linked, Flavor::Cuda12)] {
        set_server(&f, server).await;
        assert_eq!(f.manager.status().await.flavor, Some(flavor), "{server:?}");
        assert_eq!(f.install("small").await.stage, JobStage::Done);
        assert_eq!(f.manager.installed().unwrap().flavor, flavor, "{server:?}");
    }

    set_device(&f, "0").await;
    assert!(f.manager.status().await.supported);
    set_server(&f, UnriddenServer::Python).await;
    let advice =
        "The linked server runs here on Sidepull 0.10.3. Set decisions.unridden.server to \"linked\" to use it.";
    let why = f.manager.status().await.refused.unwrap();
    assert!(why.contains("decisions.unridden.device") && why.ends_with(advice), "{why}");
    let refused = f.manager.install("small", None).await.unwrap_err().to_string();
    assert!(refused.ends_with(advice), "{refused}");
}

#[cfg(not(feature = "unridden"))]
#[tokio::test]
async fn a_non_linked_build_uses_python_even_when_linked_is_configured() {
    let config = Config {
        decisions: DecisionsConfig {
            unridden: inspan::unridden_run::UnriddenRunConfig {
                server: Some(UnriddenServer::Linked),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let f = Fixture::with(config).await;
    let status = f.manager.status().await;
    assert_eq!(status.server, UnriddenServer::Python);
    let fetches: Vec<&str> = status.models[0].downloads.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(fetches, ["source", "uv", "worker-cpu", "model-small"]);
    assert_eq!(f.install("small").await.stage, JobStage::Done);
    assert!(f.root().join("runtime").join(&f.runtimes()[0]).join("venv/bin/python").is_file());
}
