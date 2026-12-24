use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::decide::{DecideError, Decision, DecisionProvider, FixedRubric, Query, Verdict};
use crate::typesafe::Question;
use crate::unridden::{Installed, LEGACY_WORKER, Manager, NATIVE_WORKER};
use crate::unridden_pins::{Flavor, HardwareCapabilities, HardwareRequirement};
use crate::usage::{ApiCall, DecisionKey};
use crate::wf::Wf;

pub const SERVICE: &str = "unridden";
const RUN: &str = "run";
const SOCKET: &str = "api.sock";
const LOG: &str = "worker.log";
const MAX_SOCKET_PATH: usize = 100;
const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024 + 64 * 1024;
const STOP_GRACE: Duration = Duration::from_secs(10);
const HEALTH_EVERY: Duration = Duration::from_millis(200);
const PROBE_DEADLINE: Duration = Duration::from_secs(10);
const BACKEND_EVERY: Duration = Duration::from_millis(500);
const SERVE_LAST_EVERY: Duration = Duration::from_millis(50);
pub(crate) const DEFAULT_THREADS: usize = 2;
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const DEFAULT_STARTUP_SECS: u64 = 600;
const WORKER_ENV: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR", "XDG_RUNTIME_DIR"];
const PRIMITIVES: [&str; 3] = ["choice", "score", "noul"];

/// How inspan starts the Sidepull HTTP server over the native worker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum UnriddenServer {
    #[default]
    Linked,
    Python,
}

impl UnriddenServer {
    pub const fn as_str(self) -> &'static str {
        match self {
            UnriddenServer::Linked => "linked",
            UnriddenServer::Python => "python",
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            UnriddenServer::Linked => "linked",
            UnriddenServer::Python => "Python",
        }
    }

    pub(crate) const fn other(self) -> Self {
        match self {
            UnriddenServer::Linked => UnriddenServer::Python,
            UnriddenServer::Python => UnriddenServer::Linked,
        }
    }

    pub const fn linked_available() -> bool {
        cfg!(all(unix, feature = "unridden"))
    }

    pub const fn effective(self) -> Self {
        if Self::linked_available() { self } else { UnriddenServer::Python }
    }
}

/// How inspan starts the Sidepull worker. Every field applies at the worker's next start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnriddenRunConfig {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "server")]
    pub server: Option<UnriddenServer>,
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
            server: None,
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

    pub fn worker_threads(&self) -> usize {
        self.threads.map_or(DEFAULT_THREADS, |n| n as usize)
    }

    pub fn effective_server(&self) -> UnriddenServer {
        self.server.unwrap_or_default().effective()
    }

    pub(crate) fn warn_if_linked_unavailable(&self) {
        if !UnriddenServer::linked_available() && self.server == Some(UnriddenServer::Linked) {
            tracing::warn!(
                "decisions.unridden.server is \"linked\", but this inspan build omits the linked Sidepull provider; using \"python\""
            );
        }
    }
}

fn server<'de, D: Deserializer<'de>>(d: D) -> Result<Option<UnriddenServer>, D::Error> {
    match String::deserialize(d)?.as_str() {
        "linked" => Ok(Some(UnriddenServer::Linked)),
        "python" => Ok(Some(UnriddenServer::Python)),
        _ => Err(serde::de::Error::custom("must be \"linked\" or \"python\"")),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WorkerState {
    Installed,
    Starting,
    Ready,
    Unavailable,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WorkerLimits {
    pub questions: u32,
    pub options: u32,
    pub score_levels: u32,
    pub context_tokens: u32,
    pub request_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenWorker {
    pub state: WorkerState,
    pub reason: Option<String>,
    pub model: Option<String>,
    pub weights: Option<String>,
    pub device: Option<String>,
    pub pid: Option<u32>,
    pub limits: Option<WorkerLimits>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenTest {
    pub ok: bool,
    pub code: Option<String>,
    pub message: Option<String>,
    pub latency_ms: Option<u64>,
    #[cfg_attr(test, ts(type = "Record<string, unknown> | null"))]
    pub answers: Option<Value>,
    pub worker: UnriddenWorker,
}

/// What a launch needs from the install record: the active model's files and the runtime that runs them.
#[derive(PartialEq)]
pub(crate) struct LaunchSpec {
    pub installed: Installed,
    pub quant: String,
    pub requires: HardwareRequirement,
    pub runtime: PathBuf,
    pub model_path: PathBuf,
    pub shard_paths: Vec<PathBuf>,
    pub uv: Option<String>,
    pub worker: String,
    pub server: UnriddenServer,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PreparedActivity {
    route: &'static str,
    scope: [u8; 32],
}

pub(crate) fn render_day(worker: impl FnOnce() -> Option<PathBuf>) -> jiff::civil::Date {
    let zone = jiff::tz::TimeZone::try_system_with_tz_env(None).unwrap_or(jiff::tz::TimeZone::UTC);
    let today = jiff::Timestamp::now().to_zoned_datetime(zone).date();
    #[cfg(any(test, feature = "test-faults"))]
    if let Some(days) =
        worker().and_then(|dir| std::fs::read_to_string(dir.join("day-shift")).ok()?.trim().parse::<i32>().ok())
    {
        return today.checked_add(jiff::Span::new().days(days)).unwrap_or(today);
    }
    #[cfg(not(any(test, feature = "test-faults")))]
    let _ = worker;
    today
}

impl PreparedActivity {
    pub(crate) fn version(&self, rubric: &str, day: jiff::civil::Date) -> String {
        use sha2::{Digest, Sha256};
        let hash = Sha256::new().chain_update(self.scope).chain_update(rubric).finalize();
        format!("activity-p1-{}.{day}", crate::unridden::hex(&hash[..20]))
    }
}

impl LaunchSpec {
    pub(crate) fn prepared(&self, cfg: &UnriddenRunConfig) -> Option<PreparedActivity> {
        #[cfg(all(unix, feature = "unridden"))]
        if cfg.prepared_activity && cfg.effective_server() == UnriddenServer::Linked {
            use sha2::{Digest, Sha256};
            let native = crate::unridden_prepared::native_identity(self)?;
            let route = crate::unridden_prepared::route();
            let scope = json!([
                route,
                native,
                self.worker,
                self.installed.version,
                self.installed.api_model,
                self.installed.weights,
                cfg.device,
                cfg.context_tokens,
                cfg.worker_threads(),
                cfg.launcher
            ]);
            return Some(PreparedActivity { route, scope: Sha256::digest(scope.to_string()).into() });
        }
        #[cfg(not(all(unix, feature = "unridden")))]
        let _ = cfg;
        None
    }

    fn python(&self) -> PathBuf {
        self.runtime.join("venv").join("bin").join("python")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gpu {
    pub index: u32,
    pub uuid: String,
    pub compute: Option<(u32, u32)>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Device {
    Cpu,
    Gpu { visible: String, label: String, compute: (u32, u32) },
    Metal,
}

impl Device {
    pub(crate) fn capabilities(&self) -> HardwareCapabilities {
        match self {
            Device::Cpu => HardwareCapabilities::cpu(),
            Device::Gpu { compute, .. } => HardwareCapabilities::cuda(*compute),
            Device::Metal => HardwareCapabilities::metal(),
        }
    }

    fn label(&self) -> String {
        match self {
            Device::Cpu => "cpu".into(),
            Device::Gpu { label, .. } => label.clone(),
            Device::Metal => "Apple GPU (Metal)".into(),
        }
    }
}

/// Picks where the worker runs. `auto` takes the first GPU nvidia-smi lists, the one the install chose the
/// worker's flavor from. The launch names the GPU to CUDA by its UUID, because nvidia-smi's index and CUDA's
/// device number can differ. The Metal worker runs on the Mac's one GPU, so it takes only `auto` and `cpu`.
pub(crate) fn pick_device(
    flavor: Flavor,
    setting: &str,
    gpus: Option<&[Gpu]>,
    archs: &[(u32, u32)],
) -> Result<Device, String> {
    if setting == "cpu" {
        return Ok(Device::Cpu);
    }
    if flavor == Flavor::Metal {
        return if setting == "auto" {
            Ok(Device::Metal)
        } else {
            Err(format!(
                "decisions.unridden.device is {setting:?}, which names an NVIDIA GPU, and only Linux runs those; on \
                 macOS set it to \"auto\" for the Apple GPU or \"cpu\""
            ))
        };
    }
    if flavor == Flavor::Cpu {
        return if setting == "auto" {
            Ok(Device::Cpu)
        } else {
            Err(format!(
                "decisions.unridden.device is {setting:?}, but the installed Sidepull worker is the CPU build, which \
                 can't use a GPU; set it to \"auto\" or \"cpu\""
            ))
        };
    }
    let gpus = gpus.unwrap_or_default();
    let gpu = if setting == "auto" {
        gpus.first().ok_or_else(|| {
            "the installed Sidepull worker is a CUDA build, and nvidia-smi listed no GPU; set \
             decisions.unridden.device to \"cpu\" to run it on the CPU"
                .to_string()
        })?
    } else {
        gpus.iter().find(|g| g.index.to_string() == setting || g.uuid == setting).ok_or_else(|| {
            let listed: Vec<String> = gpus.iter().map(|g| format!("{} ({})", g.index, g.uuid)).collect();
            format!(
                "decisions.unridden.device is {setting:?}, and nvidia-smi lists no such GPU (it lists {})",
                if listed.is_empty() { "none".to_string() } else { listed.join(", ") }
            )
        })?
    };
    match gpu.compute {
        Some(cc) if archs.contains(&cc) => Ok(Device::Gpu {
            visible: gpu.uuid.clone(),
            label: format!("GPU {} ({})", gpu.index, gpu.name),
            compute: cc,
        }),
        _ => Err(format!(
            "GPU {} ({}) has compute capability {}, which the installed Sidepull worker was not built for; pick \
             another GPU or \"cpu\" in decisions.unridden.device",
            gpu.index,
            gpu.name,
            gpu.compute.map_or("unknown".to_string(), |(a, b)| format!("{a}.{b}"))
        )),
    }
}

pub(crate) fn parse_gpus(out: &str) -> Vec<Gpu> {
    out.lines()
        .filter_map(|line| {
            let mut f = line.splitn(4, ',').map(str::trim);
            let index = f.next()?.parse().ok()?;
            let uuid = f.next()?.to_string();
            let compute = f.next().and_then(|c| {
                let (a, b) = c.split_once('.')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            });
            Some(Gpu { index, uuid, compute, name: f.next().unwrap_or("").to_string() })
        })
        .collect()
}

/// Refuses a start on a device that can't run the installed quant, such as NVFP4 weights on a GPU older than
/// Blackwell, on the CPU, or on a Mac.
fn hardware_refusal(spec: &LaunchSpec, device: &Device) -> Option<String> {
    let caps = device.capabilities();
    (!caps.meets(spec.requires)).then(|| {
        format!(
            "{} needs {}, and the worker would run on {}; install a quant this device runs in Settings, or point \
             decisions.unridden.device at a GPU that runs it",
            spec.quant,
            spec.requires.describe(),
            caps.describe()
        )
    })
}

const MEMORY_MARGIN: u64 = 1 << 30;
const CONTEXT_BYTES: u64 = 256 * 1024;
pub(crate) const DEFAULT_CONTEXT: u32 = 2048;

/// The lowest memory limit, `memory.max` or `memory.high`, of inspan's cgroup and every cgroup above it, on Linux
/// with cgroup v2. The worker runs in inspan's cgroup, so that limit is its limit too.
#[cfg(target_os = "linux")]
pub(crate) fn memory_limit() -> Option<u64> {
    let own = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let path = own.lines().find_map(|l| l.strip_prefix("0::"))?.trim().to_string();
    let root = Path::new("/sys/fs/cgroup");
    let mut dir = root.join(path.trim_start_matches('/'));
    let mut lowest: Option<u64> = None;
    loop {
        for file in ["memory.max", "memory.high"] {
            if let Some(n) = std::fs::read_to_string(dir.join(file)).ok().and_then(|v| v.trim().parse::<u64>().ok()) {
                lowest = Some(lowest.map_or(n, |l| l.min(n)));
            }
        }
        if dir == root || !dir.pop() {
            return lowest;
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn memory_limit() -> Option<u64> {
    None
}

/// Refuses a start whose host-memory files can't fit under inspan's memory limit with room to run. A CPU start
/// holds every file and the context, counted at 256 KiB a token, a little over Sidepull's figure of about 0.21 MiB
/// for the 26B model. A GPU start holds only the shards, which the worker keeps in host memory.
fn memory_refusal(limit: Option<u64>, spec: &LaunchSpec, device: &Device, context_tokens: u32) -> Option<String> {
    let limit = limit?;
    let cpu = *device == Device::Cpu;
    let files = cpu.then_some(&spec.model_path).into_iter().chain(&spec.shard_paths);
    let held = files.map(|f| std::fs::metadata(f).map(|m| m.len()).ok()).sum::<Option<u64>>()?;
    worker_memory_refusal(limit, held, cpu, context_tokens)
}

pub(crate) fn worker_memory_refusal(limit: u64, held: u64, cpu: bool, context_tokens: u32) -> Option<String> {
    if held == 0 {
        return None;
    }
    let context = if cpu { u64::from(context_tokens).saturating_mul(CONTEXT_BYTES) } else { 0 };
    let need = held.saturating_add(context).saturating_add(MEMORY_MARGIN);
    let gib = |n: u64| n as f64 / f64::from(1u32 << 30);
    (limit < need).then(|| {
        let (what, instead) = if cpu {
            ("the CPU worker needs", ", or run the worker on a GPU")
        } else {
            ("the model's shards, which the worker keeps in host memory beside the GPU, need", "")
        };
        format!(
            "{what} about {} GiB of memory, and inspan runs under a {:.1} GiB limit, which the worker shares; raise \
             MemoryHigh and MemoryMax for the inspan service{instead}",
            need.div_ceil(1 << 30),
            gib(limit)
        )
    })
}

struct WorkerFiles {
    executable: PathBuf,
    manifest: PathBuf,
    _alias: Option<(tempfile::TempDir, tempfile::NamedTempFile)>,
}

impl WorkerFiles {
    fn for_launch(runtime: &Path, mut build: Value) -> anyhow::Result<Self> {
        let root = runtime.join("worker");
        if build["executable"] == NATIVE_WORKER {
            return Ok(Self { executable: root.join(NATIVE_WORKER), manifest: root.join("build.json"), _alias: None });
        }
        let mut temp = tempfile::Builder::new();
        #[cfg(unix)]
        temp.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let dir = temp.prefix(".sidepull-").tempdir_in(&root)?;
        let executable = dir.path().join("sidepull-worker");
        std::fs::hard_link(root.join(LEGACY_WORKER), &executable)?;
        anyhow::ensure!(std::fs::symlink_metadata(&executable)?.is_file(), "expected a regular Sidepull worker");
        build["executable"] = json!(executable.strip_prefix(&root)?);
        let mut manifest = tempfile::NamedTempFile::new_in(&root)?;
        serde_json::to_writer(&mut manifest, &build)?;
        Ok(Self { executable, manifest: manifest.path().into(), _alias: Some((dir, manifest)) })
    }
}

pub(crate) enum LaunchCommand<'a> {
    Linked { exe: &'a Path, prepared: bool },
    Python,
}

/// The worker's command line and environment. The environment is cleared, so the worker never sees the TypeSafe
/// key or any other secret inspan holds.
fn command_line(
    spec: &LaunchSpec,
    files: &WorkerFiles,
    device: &Device,
    cfg: &UnriddenRunConfig,
    socket: &Path,
    command: LaunchCommand<'_>,
) -> (Vec<String>, Vec<(String, String)>) {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut argv = cfg.launcher.clone();
    match command {
        LaunchCommand::Linked { exe, .. } => argv.extend([path(exe), "sidepull-worker".into()]),
        LaunchCommand::Python => {
            argv.extend([path(&spec.python()), "-m".into(), "unridden.api.cli".into(), "serve".into()]);
        }
    }
    argv.extend(["--uds".into(), path(socket)]);
    argv.extend(["--worker".into(), path(&files.executable)]);
    argv.extend(["--manifest".into(), path(&files.manifest)]);
    argv.extend(["--model-path".into(), path(&spec.model_path)]);
    argv.extend(["--model-sha256".into(), spec.installed.weights.clone()]);
    for shard in &spec.shard_paths {
        argv.extend(["--shard".into(), path(shard)]);
    }
    if matches!(device, Device::Gpu { .. } | Device::Metal) {
        argv.push("--gpu".into());
    }
    if let Some(n) = cfg.context_tokens {
        argv.extend(["--context".into(), n.to_string()]);
    }
    argv.extend(["--threads".into(), cfg.worker_threads().to_string()]);
    argv.extend(["--request-timeout".into(), cfg.timeout_secs.to_string()]);
    argv.extend(["--startup-timeout".into(), cfg.startup_timeout_secs.to_string()]);
    match command {
        LaunchCommand::Linked { prepared: true, .. } => argv.push("--prepared-activity".into()),
        LaunchCommand::Linked { prepared: false, .. } => {}
        LaunchCommand::Python => argv.extend(["--log-level".into(), "warning".into()]),
    }
    let mut env: Vec<(String, String)> =
        WORKER_ENV.iter().filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v))).collect();
    if matches!(command, LaunchCommand::Python) {
        env.extend([
            ("PYTHONPATH".into(), path(&spec.runtime.join("source"))),
            ("PYTHONNOUSERSITE".into(), "1".into()),
            ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
        ]);
    }
    let visible = match device {
        Device::Metal => None,
        Device::Cpu => Some(String::new()),
        Device::Gpu { visible, .. } => Some(visible.clone()),
    };
    if let Some(visible) = visible {
        env.extend([("CUDA_DEVICE_ORDER".into(), "PCI_BUS_ID".into()), ("CUDA_VISIBLE_DEVICES".into(), visible)]);
    }
    (argv, env)
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Contended,
    Starting,
    Validating,
    Ready,
    Failed(String),
    Stopped,
}

struct Process {
    launch_id: u64,
    pid: Option<u32>,
    socket: PathBuf,
    model: String,
    api_model: String,
    weights: String,
    shards: Vec<PathBuf>,
    runtime: PathBuf,
    device: String,
    limits: watch::Sender<Option<WorkerLimits>>,
    rubrics: Rubrics,
    serving: Arc<tokio::sync::Mutex<()>>,
    glancing: Arc<AtomicBool>,
    prepared: Option<PreparedActivity>,
    worker: String,
    version: String,
    server: UnriddenServer,
    stop: watch::Sender<bool>,
    exit: watch::Sender<Option<String>>,
    lease: Mutex<Option<std::fs::File>>,
    dir: Arc<LaunchDir>,
    _files: WorkerFiles,
    timeout_secs: u64,
}

impl Process {
    fn exited(&self) -> Option<String> {
        self.exit.borrow().clone()
    }

    async fn until_exit(&self) -> String {
        let mut rx = self.exit.subscribe();
        match rx.wait_for(Option::is_some).await {
            Ok(v) => v.clone().unwrap_or_default(),
            Err(_) => String::new(),
        }
    }

    fn limits(&self) -> Option<WorkerLimits> {
        self.limits.borrow().clone()
    }
}

#[derive(Default)]
struct State {
    phase: Phase,
    current: Option<Arc<Process>>,
}

/// The one Sidepull worker inspan started. Inspan stops only this process and the process group it was started
/// in, and never looks for any other process by name or port.
#[derive(Default)]
pub struct Runtime {
    state: Mutex<State>,
    ops: tokio::sync::Mutex<()>,
    launches: AtomicU64,
    last_dir: Mutex<Option<Arc<LaunchDir>>>,
    closing: AtomicBool,
}

impl Runtime {
    fn snapshot(&self) -> (Phase, Option<Arc<Process>>) {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (s.phase.clone(), s.current.clone())
    }

    /// Whether someone stopped Local, so only a requested start may launch it.
    pub(crate) fn stopped(&self) -> bool {
        self.snapshot().0 == Phase::Stopped
    }

    pub(crate) fn closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    pub(crate) fn stay_stopped(&self) {
        self.set(|s| s.phase = Phase::Stopped);
    }

    /// Shows why Local can't run, unless a worker started since.
    pub(crate) fn fail(&self, why: String) {
        self.set(|s| {
            if s.current.is_none() {
                s.phase = Phase::Failed(why);
            }
        });
    }

    pub(crate) fn failure(&self) -> Option<String> {
        match self.snapshot().0 {
            Phase::Failed(why) => Some(why),
            _ => None,
        }
    }

    fn current_launch(&self) -> Option<u64> {
        self.snapshot().1.map(|p| p.launch_id)
    }

    fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Moves to `after` and stops the current process, waiting until it has exited.
    async fn stop_current(&self, after: Phase) {
        let process = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.phase = after;
            s.current.take()
        };
        if let Some(p) = process {
            p.stop.send_replace(true);
            p.until_exit().await;
        }
    }

    /// Removes the folder of this runtime's last launch, wherever it was made. The caller holds [`Runtime::hold`]
    /// and no worker runs.
    pub(crate) fn forget_last_dir(&self) {
        if let Some(dir) = self.last_dir.lock().unwrap_or_else(|e| e.into_inner()).take() {
            dir.clear();
        }
    }

    /// Holds off every start, stop and switch until the guard drops.
    pub(crate) async fn hold(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.ops.lock().await
    }

    pub(crate) async fn reconcile_install(&self, spec: &LaunchSpec) {
        let (phase, current) = self.snapshot();
        if matches!(phase, Phase::Failed(_) | Phase::Contended) || current.is_some_and(|p| !runs(spec, &p)) {
            self.stop_current(Phase::Idle).await;
        }
    }

    /// A second descriptor for the running worker's lease, which keeps the folder locked for as long as the caller
    /// holds it, even if the worker exits meanwhile.
    pub(crate) fn lease(&self) -> Option<std::fs::File> {
        let (_, current) = self.snapshot();
        current
            .and_then(|p| p.lease.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|f| f.try_clone().ok()))
    }

    pub(crate) fn runs_in(&self, path: &Path) -> bool {
        self.snapshot().1.is_some_and(|p| p.runtime == path)
    }

    /// Stops the worker when it runs on the runtime at `path`. The caller holds [`Runtime::hold`].
    pub(crate) async fn stop_runtime(&self, path: &Path) {
        if self.runs_in(path) {
            self.stop_current(Phase::Idle).await;
        }
    }

    /// Stops the worker when it runs `model`, or any model for `None`. The caller holds [`Runtime::hold`].
    pub(crate) async fn stop_model(&self, model: Option<&str>) {
        let (_, current) = self.snapshot();
        if current.is_some_and(|p| model.is_none_or(|m| p.model == m)) {
            self.stop_current(Phase::Idle).await;
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.snapshot().1.and_then(|p| p.pid)
    }
}

pub(crate) enum WorkerUse {
    Probe(BTreeMap<String, Query>),
    Test(BTreeMap<String, Query>),
    Decision(BTreeMap<String, Query>),
    Fixed(FixedRubric),
    Glance(BTreeMap<String, Query>),
}

/// The worker's serving lock. A Glance judgment holds it with its flag up, so a caller that would refuse to wait
/// behind other work waits behind that one instead.
struct Serving {
    glancing: Option<Arc<AtomicBool>>,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl Serving {
    fn work(held: tokio::sync::OwnedMutexGuard<()>) -> Serving {
        Serving { glancing: None, _held: held }
    }

    fn glance(held: tokio::sync::OwnedMutexGuard<()>, flag: &Arc<AtomicBool>) -> Serving {
        flag.store(true, Ordering::SeqCst);
        Serving { glancing: Some(flag.clone()), _held: held }
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        if let Some(flag) = &self.glancing {
            flag.store(false, Ordering::SeqCst);
        }
    }
}

enum Spawned {
    Started(Arc<Process>),
    Contended,
    Missing,
    Changed,
    Refused(String),
}

/// Runs a lifecycle step to its end even when the request that asked for it goes away, so a stop always waits
/// for the old worker to exit before anything can start another.
pub(crate) async fn detach<T: Send + 'static>(step: impl Future<Output = T> + Send + 'static) -> T {
    match tokio::spawn(step).await {
        Ok(v) => v,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

impl Manager {
    fn not_ready(&self) -> String {
        let check = self.deferred_server_step().map(|step| format!("{step} to check the new worker"));
        check.or_else(|| self.catching_up()).or_else(|| self.rejection()).unwrap_or_else(not_installed)
    }

    pub fn worker(&self) -> UnriddenWorker {
        let (phase, current) = self.runtime().snapshot();
        let spec = self.launch_spec();
        let view = |state, reason: Option<String>| UnriddenWorker {
            state,
            reason,
            model: current
                .as_ref()
                .map(|p| p.model.clone())
                .or_else(|| spec.as_ref().map(|s| s.installed.model.clone())),
            weights: current
                .as_ref()
                .map(|p| p.weights.clone())
                .or_else(|| spec.as_ref().map(|s| s.installed.weights.clone())),
            device: current.as_ref().map(|p| p.device.clone()),
            pid: current.as_ref().and_then(|p| p.pid),
            limits: current.as_ref().and_then(|p| p.limits()),
        };
        let stale = match (&spec, &current) {
            (Some(spec), Some(p)) => !runs(spec, p),
            _ => false,
        };
        match phase {
            Phase::Starting | Phase::Validating => view(WorkerState::Starting, None),
            Phase::Ready if spec.is_none() => view(WorkerState::Unavailable, Some(self.not_ready())),
            Phase::Ready if stale => view(
                WorkerState::Unavailable,
                Some("the worker runs a model or server that is no longer active; the next start replaces it".into()),
            ),
            Phase::Ready => view(WorkerState::Ready, None),
            Phase::Contended => view(WorkerState::Unavailable, Some(LEASE_BUSY.into())),
            Phase::Failed(why) => view(WorkerState::Unavailable, Some(why)),
            _ if spec.is_none() => view(WorkerState::Unavailable, Some(self.not_ready())),
            Phase::Stopped => view(WorkerState::Stopped, None),
            Phase::Idle => view(WorkerState::Installed, None),
        }
    }

    /// Starts the worker in the background. Loading and checking it happen outside any decision's deadline. A
    /// worker already running on a model or runtime that is no longer active, or whose backend stopped, is
    /// replaced.
    pub async fn start_worker(self: &Arc<Self>, cfg: &UnriddenRunConfig) -> UnriddenWorker {
        let (m, cfg) = (self.clone(), cfg.clone());
        detach(async move {
            let _ops = m.runtime().ops.lock().await;
            match m.runtime().snapshot() {
                (_, None) => m.launch(&cfg).await,
                (_, Some(p)) if m.replaces(&p, &cfg) => {
                    m.runtime().stop_current(Phase::Idle).await;
                    m.launch(&cfg).await;
                }
                (Phase::Ready, Some(p)) if !healthy(&p).await => {
                    m.runtime().stop_current(Phase::Idle).await;
                    m.launch(&cfg).await;
                }
                _ => {}
            }
        })
        .await;
        self.retry_catch_up();
        self.worker()
    }

    /// Launches the worker for a skipped update's check, unless Local was stopped or already runs. False while
    /// another service's worker holds the lease.
    pub(crate) async fn launch_check(self: &Arc<Self>) -> anyhow::Result<bool> {
        let _ops = self.runtime().ops.lock().await;
        let (phase, current) = self.runtime().snapshot();
        if self.runtime().closing() || current.is_some() {
            return Ok(true);
        }
        if phase == Phase::Stopped {
            self.postpone_pair().await;
            return Ok(true);
        }
        if self.take_worker_lease().await?.is_none() {
            return Ok(false);
        }
        self.launch(&self.worker_config()).await;
        Ok(true)
    }

    pub(crate) fn owns_ready_worker(&self) -> bool {
        matches!(self.runtime().snapshot(), (Phase::Ready, Some(_)))
    }

    pub(crate) fn running_version(&self) -> Option<String> {
        match self.runtime().snapshot() {
            (Phase::Ready, Some(p)) => Some(p.version.clone()),
            _ => None,
        }
    }

    pub(crate) async fn prepare_activity(self: &Arc<Self>, cfg: &UnriddenRunConfig) -> bool {
        match self.runtime().snapshot() {
            (Phase::Idle | Phase::Contended, _) => detach(self.clone().start_if_idle(cfg.clone())).await,
            (Phase::Ready | Phase::Starting, Some(p)) if self.replaces(&p, cfg) => {
                detach(self.clone().restart_if(p.launch_id, cfg.clone())).await;
            }
            _ => {}
        }
        match self.runtime().snapshot() {
            (Phase::Ready, Some(_)) => true,
            (Phase::Starting, Some(p)) => {
                let mut limits = p.limits.subscribe();
                tokio::select! {
                    ready = limits.wait_for(Option::is_some) => ready.is_ok(),
                    _ = p.until_exit() => false,
                }
            }
            _ => false,
        }
    }

    async fn start_if_idle(self: Arc<Self>, cfg: UnriddenRunConfig) {
        let _ops = self.runtime().ops.lock().await;
        let (phase, current) = self.runtime().snapshot();
        let retry = phase == Phase::Contended && matches!(self.worker_lease(), Ok(Some(_)));
        if (phase == Phase::Idle || retry) && current.is_none() {
            self.launch(&cfg).await;
        }
    }

    async fn restart_if(self: Arc<Self>, launch_id: u64, cfg: UnriddenRunConfig) {
        let _ops = self.runtime().ops.lock().await;
        if let (_, Some(p)) = self.runtime().snapshot()
            && p.launch_id == launch_id
            && self.replaces(&p, &cfg)
        {
            self.runtime().stop_current(Phase::Idle).await;
            self.launch(&self.live_run_config(&cfg)).await;
        }
    }

    /// Whether the running worker no longer matches what the live settings would start.
    fn replaces(&self, p: &Process, cfg: &UnriddenRunConfig) -> bool {
        let cfg = self.live_run_config(cfg);
        self.launch_spec_for(cfg.effective_server())
            .is_none_or(|spec| !runs(&spec, p) || p.prepared != spec.prepared(&cfg))
    }

    async fn stop_as(self: &Arc<Self>, after: Phase) {
        let m = self.clone();
        detach(async move {
            let ops = m.runtime().ops.lock().await;
            m.runtime().stop_current(after).await;
            drop(ops);
            m.clear_unused_runtimes().await;
        })
        .await;
    }

    pub async fn stop_worker(self: &Arc<Self>) -> UnriddenWorker {
        self.stop_as(Phase::Stopped).await;
        self.worker()
    }

    pub async fn unload_worker(self: &Arc<Self>) -> UnriddenWorker {
        self.stop_as(Phase::Idle).await;
        self.worker()
    }

    /// Makes `model` the active model and, when a worker was running or starting, restarts it on that model.
    pub async fn switch_worker(
        self: &Arc<Self>,
        model: &str,
        cfg: &UnriddenRunConfig,
    ) -> Result<crate::unridden::UnriddenStatus, crate::unridden::Refused> {
        let (m, model, cfg) = (self.clone(), model.to_string(), cfg.clone());
        detach(async move {
            let _ops = m.runtime().ops.lock().await;
            let running = m.runtime().snapshot().1;
            let status = m.activate(&model).await?;
            if let Some(p) = running
                && m.launch_spec_for(m.configured_server(&cfg)).is_none_or(|s| !runs(&s, &p))
            {
                m.runtime().stop_current(Phase::Idle).await;
                let cfg = m.live_config().map_or(cfg, |c| c.decisions.unridden.clone());
                m.launch(&cfg).await;
            }
            Ok(status)
        })
        .await
    }

    /// Stops the worker for good: after this no request can start another.
    pub async fn shutdown_worker(self: &Arc<Self>) {
        self.runtime().closing.store(true, Ordering::SeqCst);
        self.stop_as(Phase::Stopped).await;
    }

    async fn launch(self: &Arc<Self>, cfg: &UnriddenRunConfig) {
        if self.runtime().closing.load(Ordering::SeqCst) {
            self.runtime().set(|s| s.phase = Phase::Stopped);
            return;
        }
        let deferred = match self.begin_deferred_check().await {
            Ok(deferred) => deferred,
            Err(e) => {
                self.runtime().set(|s| s.phase = Phase::Failed(e.to_string()));
                return;
            }
        };
        let mut cfg = cfg.clone();
        let mut retried = false;
        let spawned = loop {
            if self.runtime().closing.load(Ordering::SeqCst) {
                if deferred {
                    self.postpone_pair().await;
                }
                self.runtime().set(|s| s.phase = Phase::Stopped);
                return;
            }
            let server = cfg.effective_server();
            let Some(spec) = self.launch_spec_for(server) else {
                break self.rejection().map_or(Spawned::Missing, Spawned::Refused);
            };
            let result = self.spawn_worker(&cfg, &spec).await;
            let conflict = match &result {
                Spawned::Changed => true,
                Spawned::Refused(_) => {
                    self.live_config().is_some_and(|c| {
                        c.decisions.unridden.device != cfg.device || c.decisions.unridden.effective_server() != server
                    }) || self.launch_spec_for(server).as_ref() != Some(&spec)
                }
                _ => false,
            };
            if !conflict {
                break result;
            }
            if retried {
                break self.rejection().map_or(Spawned::Changed, Spawned::Refused);
            }
            cfg = self.worker_config();
            retried = true;
        };
        if !matches!(spawned, Spawned::Started(_)) && self.checking_pair() {
            let broken = match &spawned {
                Spawned::Refused(_) => true,
                Spawned::Missing => self.built_for(cfg.effective_server()),
                _ => false,
            };
            if broken {
                let m = self.clone();
                tokio::spawn(async move { m.check_pair(false).await });
            } else {
                self.postpone_pair().await;
            }
        }
        match spawned {
            Spawned::Started(p) => {
                self.runtime().set(|s| {
                    s.phase = Phase::Starting;
                    s.current = Some(p.clone());
                });
                let m = self.clone();
                let startup = Duration::from_secs(cfg.startup_timeout_secs);
                tokio::spawn(async move { m.boot(p, startup).await });
            }
            Spawned::Missing | Spawned::Changed => self.runtime().set(|s| s.phase = Phase::Idle),
            Spawned::Contended => self.runtime().set(|s| s.phase = Phase::Contended),
            Spawned::Refused(why) => {
                tracing::warn!("the Sidepull worker did not start: {why}");
                self.runtime().set(|s| s.phase = Phase::Failed(why));
            }
        }
    }

    async fn spawn_worker(self: &Arc<Self>, cfg: &UnriddenRunConfig, spec: &LaunchSpec) -> Spawned {
        cfg.warn_if_linked_unavailable();
        let server = cfg.effective_server();
        if server == UnriddenServer::Python && !spec.python().is_file() {
            return Spawned::Refused(
                "the Sidepull runtime has no Python environment; reinstall Sidepull from Settings".into(),
            );
        }
        let probe = match self.launch_probe(spec, server).await {
            Ok(probe) => probe,
            Err(why) => return Spawned::Refused(why),
        };
        let build = match self.verify_worker(server, &spec.runtime, &spec.worker).await {
            Ok(build) => build,
            Err(why) => return Spawned::Refused(format!("{why:#}")),
        };
        let cuda = matches!(spec.installed.flavor, Flavor::Cuda12 | Flavor::Cuda13);
        let gpus = if cuda && cfg.device != "cpu" { self.gpus().await } else { None };
        let device = match pick_device(spec.installed.flavor, &cfg.device, gpus.as_deref(), self.cuda_archs(server)) {
            Ok(d) => d,
            Err(why) => return Spawned::Refused(why),
        };
        if let Err(why) = Self::check_worker_driver(device.capabilities(), Some(spec.installed.flavor), probe.driver) {
            return Spawned::Refused(why);
        }
        if let Some(why) = hardware_refusal(spec, &device) {
            return Spawned::Refused(why);
        }
        if let Some(why) =
            memory_refusal(self.worker_memory_limit(), spec, &device, cfg.context_tokens.unwrap_or(DEFAULT_CONTEXT))
        {
            return Spawned::Refused(why);
        }
        let prepared = spec.prepared(cfg);
        let linked = match server {
            UnriddenServer::Linked => match std::env::current_exe() {
                Ok(path) => Some(path),
                Err(_) => return Spawned::Refused("could not locate inspan for the local decision worker".into()),
            },
            UnriddenServer::Python => None,
        };
        let lease = match self.take_worker_lease().await {
            Ok(Some(lease)) => lease,
            Ok(None) => return Spawned::Contended,
            Err(e) => return Spawned::Refused(format!("could not lock the Sidepull worker: {e:#}")),
        };
        if self.launch_spec_for(server).as_ref() != Some(spec) {
            return Spawned::Changed;
        }
        let files = match WorkerFiles::for_launch(&spec.runtime, build) {
            Ok(files) => files,
            Err(why) => return Spawned::Refused(format!("could not prepare the Sidepull worker: {why:#}")),
        };
        let launch_id = self.runtime().launches.fetch_add(1, Ordering::Relaxed) + 1;
        self.runtime().forget_last_dir();
        let dir = match launch_dir(self.root(), launch_id) {
            Ok(d) => Arc::new(d),
            Err(e) => return Spawned::Refused(format!("could not make the worker's socket folder: {e:#}")),
        };
        *self.runtime().last_dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.clone());
        let socket = dir.path.join(SOCKET);
        let command = match linked.as_deref() {
            Some(exe) => LaunchCommand::Linked { exe, prepared: prepared.is_some() },
            None => LaunchCommand::Python,
        };
        let (argv, env) = command_line(spec, &files, &device, cfg, &socket, command);
        let cwd = match server {
            UnriddenServer::Linked => spec.runtime.join("worker"),
            UnriddenServer::Python => spec.runtime.join("source"),
        };
        let log = dir.path.join(LOG);
        let spawned = {
            let live = self.live_config();
            if live.as_ref().is_some_and(|c| {
                c.decisions.unridden.device != cfg.device || c.decisions.unridden.effective_server() != server
            }) {
                dir.clear();
                return Spawned::Changed;
            }
            dir.open_log().and_then(|out| spawn(&argv, &env, &cwd, out, &lease, &spec.installed.api_model))
        };
        let child = match spawned {
            Ok(c) => c,
            Err(e) => {
                dir.clear();
                return Spawned::Refused(format!("could not run {}: {e}", argv[0]));
            }
        };
        let process = Arc::new(Process {
            launch_id,
            pid: child.id(),
            socket,
            model: spec.installed.model.clone(),
            api_model: spec.installed.api_model.clone(),
            weights: spec.installed.weights.clone(),
            shards: spec.shard_paths.clone(),
            runtime: spec.runtime.clone(),
            device: device.label(),
            limits: watch::channel(None).0,
            rubrics: Rubrics::default(),
            serving: Arc::default(),
            glancing: Arc::default(),
            worker: spec.worker.clone(),
            version: spec.installed.version.clone(),
            server: spec.server,
            prepared,
            stop: watch::channel(false).0,
            exit: watch::channel(None).0,
            lease: Mutex::new(Some(lease)),
            dir,
            _files: files,
            timeout_secs: cfg.timeout_secs,
        });
        tokio::spawn(supervise(self.clone(), process.clone(), child, log));
        Spawned::Started(process)
    }

    async fn boot(self: Arc<Self>, p: Arc<Process>, startup: Duration) {
        let checked = tokio::select! {
            c = ready(&p, startup) => c,
            why = p.until_exit() => Err(why),
        };
        let ops = self.runtime().ops.lock().await;
        let validating = self.checking_pair();
        let mut loaded = false;
        match checked {
            _ if self.runtime().current_launch() != Some(p.launch_id) => {}
            Ok(_) if self.launch_spec().is_none_or(|spec| !runs(&spec, &p)) => {
                self.runtime().stop_current(Phase::Idle).await;
            }
            Ok(limits) => {
                self.runtime().set(|s| {
                    if s.current.as_ref().is_some_and(|c| c.launch_id == p.launch_id) {
                        p.limits.send_replace(Some(limits));
                        s.phase = if validating { Phase::Validating } else { Phase::Ready };
                    }
                });
                loaded = true;
            }
            Err(why) => {
                tracing::warn!("the Sidepull worker failed its startup checks: {why}");
                self.runtime().stop_current(Phase::Failed(why)).await;
            }
        }
        drop(ops);
        if validating {
            self.schedule_launch_check(p, loaded);
        }
    }

    fn schedule_launch_check(self: &Arc<Self>, p: Arc<Process>, loaded: bool) {
        let m = self.clone();
        tokio::spawn(async move { m.check_launch(&p, loaded).await });
    }

    /// Decides a pending update from what this launch showed. Only the new worker's own failure rolls it back. A
    /// worker that was stopped or replaced first leaves the check for the next start.
    async fn check_launch(self: &Arc<Self>, p: &Process, loaded: bool) {
        let answered = loaded && {
            let (state, questions) = synthetic();
            let start = tokio::time::Instant::now();
            let cfg = self.worker_config();
            self.ask_worker(state, start, None, &cfg, WorkerUse::Probe(questions), None).await.result.is_ok()
        };
        let ops = self.runtime().ops.lock().await;
        let (phase, current) = self.runtime().snapshot();
        let current = current.map(|c| c.launch_id);
        if answered {
            if current == Some(p.launch_id) {
                self.runtime().set(|s| s.phase = Phase::Ready);
            }
        } else if self.runtime().closing.load(Ordering::SeqCst) || current.is_some_and(|id| id != p.launch_id) {
            return;
        } else if current.is_some() && self.launch_spec().is_none_or(|spec| !runs(&spec, p)) {
            self.runtime().stop_current(Phase::Idle).await;
            return self.postpone_pair().await;
        } else if current.is_none() && !matches!(phase, Phase::Failed(_)) {
            return self.postpone_pair().await;
        }
        drop(ops);
        self.check_pair(answered).await;
    }

    /// Answers one bounded question set on the running worker by `deadline`. It never starts the worker inside the
    /// call. An ordinary decision can start it in the background and immediately return `unavailable`.
    async fn ask_worker(
        self: &Arc<Self>,
        state: Value,
        start: tokio::time::Instant,
        budget: Option<Duration>,
        cfg: &UnriddenRunConfig,
        usage: WorkerUse,
        gate: Option<crate::typesafe::Gate<'_>>,
    ) -> Asked {
        let _accepted = match &self.drain {
            Some(drain) if !matches!(usage, WorkerUse::Probe(_)) => match drain.admit() {
                Some(call) => Some(call),
                None => return Asked::refused(DecideError::unavailable("Inspan is updating. Retry shortly.")),
            },
            _ => None,
        };
        let Some(spec) = self.launch_spec_for(self.configured_server(cfg)) else {
            if let (Phase::Ready, Some(p)) = self.runtime().snapshot()
                && !matches!(usage, WorkerUse::Test(_))
            {
                tokio::spawn(self.clone().stop_if_uninstalled(p.launch_id, cfg.clone()));
            }
            return Asked::refused(DecideError::unavailable(self.not_ready()));
        };
        let (phase, current) = self.runtime().snapshot();
        let p = match (phase, current) {
            (Phase::Ready, Some(p)) => p,
            (Phase::Validating, Some(p)) if matches!(usage, WorkerUse::Probe(_)) => p,
            (Phase::Starting | Phase::Validating, _) => {
                return Asked::refused(DecideError::unavailable("the local model is still starting"));
            }
            (Phase::Stopped, _) => {
                return Asked::refused(DecideError::unavailable("the local model is stopped; start it in Settings"));
            }
            (Phase::Failed(why), _) => return Asked::refused(DecideError::unavailable(why)),
            (phase, _) => {
                if !matches!(usage, WorkerUse::Test(_)) {
                    tokio::spawn(self.clone().start_if_idle(cfg.clone()));
                }
                if phase == Phase::Contended {
                    return Asked::refused(DecideError::unavailable(LEASE_BUSY));
                }
                return Asked::refused(DecideError::unavailable("the local model is not running yet; it is starting"));
            }
        };
        if !runs(&spec, &p) {
            if matches!(usage, WorkerUse::Test(_)) {
                return Asked::refused(DecideError::unavailable(format!(
                    "the running worker is not on the active model and server, {} on {}; start it again to switch",
                    spec.installed.model,
                    spec.server.as_str()
                )));
            }
            tokio::spawn(self.clone().restart_if(p.launch_id, cfg.clone()));
            return Asked::refused(DecideError::unavailable(format!(
                "the local model is restarting on {}",
                spec.installed.model
            )));
        }
        let Some(limits) = p.limits() else {
            return Asked::refused(DecideError::unavailable("the local model is still starting"));
        };
        let launched = Duration::from_secs(p.timeout_secs);
        let background = match &usage {
            WorkerUse::Fixed(FixedRubric::Activity | FixedRubric::Wait) => {
                Some(Serving::work(p.serving.clone().lock_owned().await))
            }
            WorkerUse::Glance(_) => match self.serve_last(&p).await {
                Some(serving) => Some(serving),
                None => return Asked::refused(DecideError::Stale),
            },
            _ => None,
        };
        let (serving, start) = if let Some(serving) = background {
            if self.runtime().current_launch() != Some(p.launch_id) || gate.is_some_and(|still| !still()) {
                return Asked::refused(DecideError::Stale);
            }
            (serving, tokio::time::Instant::now())
        } else {
            let held = match p.serving.clone().try_lock_owned() {
                Ok(held) => held,
                Err(_) if p.glancing.load(Ordering::SeqCst) => {
                    let until = start + budget.map_or(launched, |b| b.min(launched));
                    match tokio::time::timeout_at(until, p.serving.clone().lock_owned()).await {
                        Ok(held) => held,
                        Err(_) => return Asked::refused(DecideError::Busy),
                    }
                }
                Err(_) => return Asked::refused(DecideError::Busy),
            };
            (Serving::work(held), start)
        };
        let deadline = start + budget.map_or(launched, |b| b.min(launched));
        if tokio::time::Instant::now() >= deadline {
            return Asked::refused(DecideError::Timeout);
        }
        let prepared = if matches!(usage, WorkerUse::Fixed(FixedRubric::Activity)) {
            if p.prepared != spec.prepared(cfg) {
                return Asked::refused(DecideError::Stale);
            }
            p.prepared.as_ref().map(|a| (a.clone(), self.render_day()))
        } else {
            None
        };
        let dynamic;
        let compiled = match usage {
            WorkerUse::Fixed(fixed) => p.rubrics.get(fixed, &limits, &p.api_model),
            WorkerUse::Probe(questions)
            | WorkerUse::Test(questions)
            | WorkerUse::Decision(questions)
            | WorkerUse::Glance(questions) => {
                dynamic = CompiledRubric::new(questions, &limits, &p.api_model);
                dynamic.as_ref()
            }
        };
        let compiled = match compiled {
            Ok(c) => c,
            Err(e) => return Asked::refused(e.clone()),
        };
        let body = match compiled.encode(&state, prepared.is_some()) {
            Ok(b) => b,
            Err(e) => return Asked::refused(e),
        };
        drop(state);
        if tokio::time::Instant::now() >= deadline {
            return Asked::refused(DecideError::Timeout);
        }
        let began = Instant::now();
        let path = if let Some((a, day)) = &prepared {
            format!("{}?day={day}", a.route)
        } else {
            "/v1/decisions?diagnostics=true".to_owned()
        };
        let socket = p.socket.clone();
        let watch_until = began + launched + PROBE_DEADLINE;
        let exchange = tokio::spawn(async move {
            let _serving = serving;
            if tokio::time::Instant::now() >= deadline {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            tokio::time::timeout_at(watch_until.into(), http(&socket, "POST", &path, Some(&body))).await?
        });
        let call = async { exchange.await.map_err(std::io::Error::other)? };
        let answered = match tokio::time::timeout_at(deadline, call).await {
            Err(_) => Err(DecideError::Timeout),
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::TimedOut => Err(DecideError::Timeout),
            Ok(Err(e)) => Err(match p.exited() {
                Some(why) => DecideError::unavailable(why),
                None => DecideError::unavailable(format!("could not reach the worker: {e}")),
            }),
            Ok(Ok((409, _))) if prepared.is_some() => Err(DecideError::Stale),
            Ok(Ok((status, raw))) => answer(status, &raw, &p.weights, &p.api_model, &compiled.kinds),
        };
        let latency = began.elapsed();
        let moved = prepared.as_ref().is_some_and(|(_, day)| self.render_day() != *day)
            || self.runtime().current_launch() != Some(p.launch_id)
            || self.launch_spec_for(self.configured_server(cfg)).is_none_or(|spec| !runs(&spec, &p));
        let answered = match answered {
            _ if moved => Err(DecideError::Stale),
            Err(DecideError::Unavailable { reason }) if reason == WRONG_WEIGHTS || reason == BACKEND_DOWN => {
                tokio::spawn(self.clone().fail_if(p.launch_id, reason.clone()));
                Err(DecideError::Unavailable { reason })
            }
            Err(DecideError::Timeout) => {
                tokio::spawn(self.clone().check_backend(p.clone(), watch_until));
                Err(DecideError::Timeout)
            }
            Ok(_) if tokio::time::Instant::now() > deadline => Err(DecideError::Timeout),
            other => other,
        };
        let sent = Sent {
            prepared,
            latency,
            input_tokens: answered.as_ref().map_or(0, |a| a.input_tokens),
            weights: p.weights.clone(),
            api_model: p.api_model.clone(),
            outcome: answered.as_ref().map_or_else(|e| e.code(), |_| "ok"),
            deadline,
        };
        Asked { result: answered.map(|a| (a.model, a.answers)), sent: Some(sent) }
    }

    /// Takes the serving lock only while nothing else waits for it, or `None` once the worker was replaced.
    async fn serve_last(&self, p: &Process) -> Option<Serving> {
        while self.runtime().current_launch() == Some(p.launch_id) {
            if let Ok(held) = p.serving.clone().try_lock_owned() {
                return Some(Serving::glance(held, &p.glancing));
            }
            tokio::time::sleep(SERVE_LAST_EVERY).await;
        }
        None
    }

    async fn stop_if_uninstalled(self: Arc<Self>, launch_id: u64, cfg: UnriddenRunConfig) {
        let _ops = self.runtime().ops.lock().await;
        if self.runtime().current_launch() == Some(launch_id)
            && self.launch_spec_for(self.configured_server(&cfg)).is_none()
        {
            self.runtime().stop_current(Phase::Idle).await;
        }
    }

    fn configured_server(&self, cfg: &UnriddenRunConfig) -> UnriddenServer {
        self.live_run_config(cfg).effective_server()
    }

    fn live_run_config(&self, cfg: &UnriddenRunConfig) -> UnriddenRunConfig {
        self.live_config().map_or_else(|| cfg.clone(), |c| c.decisions.unridden.clone())
    }

    async fn fail_if(self: Arc<Self>, launch_id: u64, why: String) {
        let _ops = self.runtime().ops.lock().await;
        if self.runtime().current_launch() == Some(launch_id) {
            self.runtime().stop_current(Phase::Failed(why)).await;
        }
    }

    /// After a timeout, watches the worker's health until its own request timeout has passed. Unridden's worker
    /// ends its backend when a decision outlasts that timeout, which can be well after the feature gave up, and then
    /// answers every call with 529, so a launch whose health turns that way is stopped and Settings can start it
    /// again.
    async fn check_backend(self: Arc<Self>, p: Arc<Process>, until: Instant) {
        loop {
            if self.runtime().current_launch() != Some(p.launch_id) || p.exited().is_some() {
                return;
            }
            if !backend_up(&p).await {
                self.fail_if(p.launch_id, BACKEND_DOWN.into()).await;
                return;
            }
            if Instant::now() >= until {
                return;
            }
            tokio::time::sleep(BACKEND_EVERY).await;
        }
    }

    pub async fn test_worker(self: &Arc<Self>, cfg: &UnriddenRunConfig) -> UnriddenTest {
        let (state, questions) = synthetic();
        let asked =
            self.ask_worker(state, tokio::time::Instant::now(), None, cfg, WorkerUse::Test(questions), None).await;
        let latency_ms = asked.sent.as_ref().map(|s| s.latency.as_millis() as u64);
        let worker = self.worker();
        match asked.result {
            Ok((_, answers)) => {
                UnriddenTest { ok: true, code: None, message: None, latency_ms, answers: Some(json!(answers)), worker }
            }
            Err(e) => UnriddenTest {
                ok: false,
                code: Some(e.code().into()),
                message: Some(e.to_string()),
                latency_ms,
                answers: None,
                worker,
            },
        }
    }
}

const LEASE_BUSY: &str = "the Sidepull worker lock was busy at startup: another inspan service may be using the \
                          folder, files may be changing, or a process from the last worker may still be running";
const WRONG_WEIGHTS: &str = "the worker answered with weights other than the pinned digest, so inspan stopped it";
const BACKEND_DOWN: &str =
    "the worker's model backend stopped, so inspan stopped the worker; start it again in Settings";

/// Whether the worker's model backend answers. Only an HTTP answer other than 200 counts as down: a probe that
/// times out or can't connect says nothing new, and an exit is the supervisor's to report.
async fn backend_up(p: &Process) -> bool {
    let health = tokio::time::timeout(PROBE_DEADLINE, http(&p.socket, "GET", "/health", None)).await;
    !matches!(health, Ok(Ok((status, _))) if status != 200)
}

/// Whether the worker answers its health check with 200. A Start from Settings replaces a worker that doesn't,
/// whether its backend stopped or it can't be reached at all.
async fn healthy(p: &Process) -> bool {
    let health = tokio::time::timeout(PROBE_DEADLINE, http(&p.socket, "GET", "/health", None)).await;
    matches!(health, Ok(Ok((200, _))))
}

fn runs(spec: &LaunchSpec, p: &Process) -> bool {
    spec.installed.model == p.model
        && spec.worker == p.worker
        && spec.installed.weights == p.weights
        && spec.installed.api_model == p.api_model
        && spec.shard_paths == p.shards
        && spec.runtime == p.runtime
        && spec.server == p.server
}

fn query_kind(q: &Query) -> &'static str {
    match q {
        Query::Choice { .. } => "choice",
        Query::Score { .. } => "score",
        Query::Noul { .. } => "noul",
    }
}

fn verdict_kind(v: &Verdict) -> &'static str {
    match v {
        Verdict::Choice { .. } => "choice",
        Verdict::Score { .. } => "score",
        Verdict::Noul { .. } => "noul",
    }
}

pub(crate) struct Sent {
    prepared: Option<(PreparedActivity, jiff::civil::Date)>,
    latency: Duration,
    input_tokens: u64,
    weights: String,
    api_model: String,
    outcome: &'static str,
    deadline: tokio::time::Instant,
}

pub(crate) struct Asked {
    result: Result<(String, BTreeMap<String, Verdict>), DecideError>,
    sent: Option<Sent>,
}

#[cfg(feature = "test-faults")]
impl Manager {
    pub async fn hold_worker_ops(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.runtime().ops.lock().await
    }

    pub fn worker_socket(&self) -> Option<PathBuf> {
        self.runtime().snapshot().1.map(|p| p.socket.clone())
    }
}

impl Asked {
    fn refused(e: DecideError) -> Asked {
        Asked { result: Err(e), sent: None }
    }
}

fn not_installed() -> String {
    "Sidepull is not installed".into()
}

fn synthetic() -> (Value, BTreeMap<String, Query>) {
    let state = json!("A customer wrote: the card was charged twice for one order.");
    let questions = BTreeMap::from([
        (
            "route".to_string(),
            Query::Choice {
                instructions: Some(json!("Choose the team that should handle the message")),
                criteria: serde_json::from_value(json!({
                    "billing": "A payment or charge problem",
                    "technical": "A software defect",
                }))
                .expect("a literal map"),
            },
        ),
        (
            "severity".to_string(),
            Query::Score { instructions: None, criteria: vec![json!("low"), json!("medium"), json!("high")] },
        ),
        (
            "duplicate".to_string(),
            Query::Noul { instructions: Some(json!("The message describes a duplicate charge")), yes: None, no: None },
        ),
    ]);
    (state, questions)
}

fn unsupported(detail: impl Into<String>) -> DecideError {
    DecideError::Unsupported { detail: detail.into() }
}

#[derive(Default)]
struct Rubrics {
    activity: OnceLock<Result<CompiledRubric, DecideError>>,
    ask: OnceLock<Result<CompiledRubric, DecideError>>,
    wait: OnceLock<Result<CompiledRubric, DecideError>>,
}

impl Rubrics {
    fn get(&self, fixed: FixedRubric, limits: &WorkerLimits, model: &str) -> Result<&CompiledRubric, &DecideError> {
        let slot = match fixed {
            FixedRubric::Activity => &self.activity,
            FixedRubric::Ask => &self.ask,
            FixedRubric::Wait => &self.wait,
        };
        slot.get_or_init(|| CompiledRubric::new(fixed.questions(), limits, model)).as_ref()
    }
}

struct CompiledRubric {
    template: Vec<u8>,
    state_at: usize,
    kinds: BTreeMap<String, &'static str>,
    cap: usize,
}

impl CompiledRubric {
    fn new(questions: BTreeMap<String, Query>, limits: &WorkerLimits, api_model: &str) -> Result<Self, DecideError> {
        if questions.is_empty() || questions.len() > limits.questions as usize {
            return Err(unsupported(format!(
                "a request takes 1 to {} questions, and this one has {}",
                limits.questions,
                questions.len()
            )));
        }
        if questions.keys().any(String::is_empty) {
            return Err(unsupported("a question has an empty name"));
        }
        for query in questions.values() {
            match query {
                Query::Noul { instructions, yes, no } => {
                    if [instructions, yes, no].iter().all(|v| v.as_ref().is_none_or(Value::is_null)) {
                        return Err(unsupported("a yes-or-no question needs instructions or criteria"));
                    }
                }
                Query::Choice { criteria, .. } => {
                    if criteria.len() < 2 || criteria.len() > limits.options as usize {
                        return Err(unsupported(format!(
                            "a choice question takes 2 to {} options, and one has {}",
                            limits.options,
                            criteria.len()
                        )));
                    }
                    if criteria.keys().any(String::is_empty) {
                        return Err(unsupported("a choice question has an empty option name"));
                    }
                }
                Query::Score { criteria, .. } => {
                    if criteria.len() < 2 || criteria.len() > limits.score_levels as usize {
                        return Err(unsupported(format!(
                            "a score question takes 2 to {} levels, and one has {}",
                            limits.score_levels,
                            criteria.len()
                        )));
                    }
                    if criteria.iter().any(Value::is_null) {
                        return Err(unsupported("a score question has an empty level"));
                    }
                }
            }
        }
        let cap = usize::try_from(limits.request_bytes).unwrap_or(usize::MAX);
        let least = questions.iter().fold(0usize, |n, (name, q)| n.saturating_add(name.len() + query_bytes(q)));
        if least > cap {
            return Err(too_large(cap));
        }
        let kinds = questions.iter().map(|(n, q)| (n.clone(), query_kind(q))).collect();
        let questions: BTreeMap<String, Question> =
            questions.into_iter().map(|(n, q)| (n, Question::from(q))).collect();
        let mut body = Capped { bytes: Vec::new(), cap, over: false };
        body.literal(br#"{"model":"#)?;
        body.json(api_model)?;
        body.literal(br#","state":"#)?;
        let state_at = body.bytes.len();
        body.literal(br#","questions":"#)?;
        body.json(&questions)?;
        body.literal(b"}")?;
        Ok(Self { template: body.bytes, state_at, kinds, cap })
    }

    fn bind(&self, state: &Value) -> Result<Vec<u8>, DecideError> {
        self.encode(state, false)
    }

    fn encode(&self, state: &Value, state_only: bool) -> Result<Vec<u8>, DecideError> {
        if !matches!(state, Value::String(_) | Value::Object(_) | Value::Array(_)) {
            return Err(unsupported("the state must be text, an object or a list"));
        }
        let room = self.cap - self.template.len();
        let least = least_bytes(state);
        if least > room {
            return Err(too_large(self.cap));
        }
        let (before, after) = if state_only { (&[][..], &[][..]) } else { self.template.split_at(self.state_at) };
        let cap = if state_only { room } else { self.cap };
        let bytes = Vec::with_capacity(before.len() + least + after.len());
        let mut body = Capped { bytes, cap, over: false };
        body.literal(before)?;
        body.json(state).map_err(|_| too_large(self.cap))?;
        body.literal(after)?;
        Ok(body.bytes)
    }
}

fn too_large(cap: usize) -> DecideError {
    unsupported(format!("the request is over the worker's limit of {cap} bytes"))
}

/// The fewest bytes `value` can take as JSON, counted from string lengths alone so no string is scanned.
fn least_bytes(value: &Value) -> usize {
    match value {
        Value::String(t) => t.len().saturating_add(2),
        Value::Array(items) => items.iter().fold(2, |n, v| n.saturating_add(least_bytes(v))),
        Value::Object(map) => {
            map.iter().fold(2, |n, (k, v)| n.saturating_add(k.len() + 3).saturating_add(least_bytes(v)))
        }
        _ => 1,
    }
}

fn query_bytes(q: &Query) -> usize {
    let some = |v: &Option<Value>| v.as_ref().map_or(0, least_bytes);
    match q {
        Query::Noul { instructions, yes, no } => some(instructions) + some(yes) + some(no),
        Query::Choice { instructions, criteria } => criteria
            .iter()
            .fold(some(instructions), |n, (k, v)| n.saturating_add(k.len()).saturating_add(least_bytes(v))),
        Query::Score { instructions, criteria } => {
            criteria.iter().fold(some(instructions), |n, v| n.saturating_add(least_bytes(v)))
        }
    }
}

/// A buffer that refuses to grow past the worker's request limit, so an oversized state is never written out in
/// full.
struct Capped {
    bytes: Vec<u8>,
    cap: usize,
    over: bool,
}

impl Capped {
    fn literal(&mut self, bytes: &[u8]) -> Result<(), DecideError> {
        std::io::Write::write_all(self, bytes).map_err(|_| too_large(self.cap))
    }

    fn json(&mut self, value: &(impl Serialize + ?Sized)) -> Result<(), DecideError> {
        serde_json::to_writer(&mut *self, value).map_err(|_| {
            if self.over { too_large(self.cap) } else { unsupported("the request could not be written as JSON") }
        })
    }
}

impl std::io::Write for Capped {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.len() > self.cap - self.bytes.len() {
            self.over = true;
            return Err(std::io::Error::other("over the request limit"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct Answered {
    model: String,
    answers: BTreeMap<String, Verdict>,
    input_tokens: u64,
}

#[derive(Deserialize)]
struct Wire {
    model: String,
    answers: BTreeMap<String, Verdict>,
    #[serde(default)]
    usage: Option<WireUsage>,
    #[serde(default)]
    diagnostics: Option<BTreeMap<String, WireDiagnostics>>,
}

#[derive(Deserialize)]
struct WireUsage {
    #[serde(default)]
    input_tokens: u64,
}

#[derive(Deserialize)]
struct WireDiagnostics {
    model_sha256: Option<String>,
}

fn error_code(raw: &[u8]) -> String {
    serde_json::from_slice::<Value>(raw)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Reads the worker's answer. A good one comes from the active model's API ID, answers exactly the questions asked,
/// each with its own kind, and every answer names the pinned weights.
fn answer(
    status: u16,
    raw: &[u8],
    weights: &str,
    api_model: &str,
    kinds: &BTreeMap<String, &'static str>,
) -> Result<Answered, DecideError> {
    match status {
        200 => {}
        408 => return Err(DecideError::Timeout),
        429 => return Err(DecideError::Busy),
        413 => return Err(unsupported("the request is larger than the worker accepts")),
        422 => {
            return Err(unsupported(match error_code(raw).as_str() {
                "unsupported_content" => "the state or a question spells one of the model's control tokens",
                "budget_error" => "the request does not fit the model's context or limits",
                _ => "the worker refused the request's shape",
            }));
        }
        404 => return Err(DecideError::unavailable(format!("the worker does not serve {api_model}"))),
        529 => return Err(DecideError::unavailable(BACKEND_DOWN)),
        other => return Err(DecideError::unavailable(format!("the worker answered HTTP {other}"))),
    }
    let wire: Wire = serde_json::from_slice(raw)
        .map_err(|_| DecideError::unavailable("the worker sent an answer inspan could not read"))?;
    if wire.model != api_model {
        return Err(DecideError::unavailable(format!("the worker answered as {:?}, not {api_model}", wire.model)));
    }
    let diagnostics = wire.diagnostics.unwrap_or_default();
    let pinned =
        wire.answers.keys().all(|q| diagnostics.get(q).and_then(|d| d.model_sha256.as_deref()) == Some(weights));
    if !pinned || wire.answers.is_empty() {
        return Err(DecideError::unavailable(WRONG_WEIGHTS));
    }
    let matches = wire.answers.len() == kinds.len()
        && wire.answers.iter().all(|(q, v)| kinds.get(q).is_some_and(|k| *k == verdict_kind(v)));
    if !matches {
        return Err(DecideError::unavailable("the worker's answer does not match the questions asked"));
    }
    Ok(Answered { model: wire.model, answers: wire.answers, input_tokens: wire.usage.map_or(0, |u| u.input_tokens) })
}

#[cfg(all(test, unix, feature = "unridden"))]
pub(crate) fn smoke_verdict(raw: &[u8], weights: &str) -> Verdict {
    let id = crate::activity::QUESTION_NAME;
    let kinds = BTreeMap::from([(id.to_owned(), "choice")]);
    answer(200, raw, weights, unridden::GLIMMER, &kinds).unwrap().answers.remove(id).unwrap()
}

async fn ready(p: &Process, startup: Duration) -> Result<WorkerLimits, String> {
    let deadline = Instant::now() + startup;
    loop {
        if Instant::now() >= deadline {
            return Err(format!("the worker did not become ready within {}s", startup.as_secs()));
        }
        let left = deadline.saturating_duration_since(Instant::now()).min(PROBE_DEADLINE);
        if let Ok(Ok((200, _))) = tokio::time::timeout(left, http(&p.socket, "GET", "/health", None)).await {
            break;
        }
        tokio::time::sleep(HEALTH_EVERY).await;
    }
    let left = deadline.saturating_duration_since(Instant::now()).min(PROBE_DEADLINE);
    let models = tokio::time::timeout(left, http(&p.socket, "GET", "/v1/models", None)).await;
    let limits = match models {
        Ok(Ok((200, raw))) => capabilities(&raw, &p.api_model)?,
        _ => return Err("the worker did not describe its model".into()),
    };
    let (state, questions) = synthetic();
    let compiled = CompiledRubric::new(questions, &limits, &p.api_model).map_err(|e| e.to_string())?;
    let body = compiled.bind(&state).map_err(|e| e.to_string())?;
    let left = deadline.saturating_duration_since(Instant::now());
    let warm = tokio::time::timeout(left, http(&p.socket, "POST", "/v1/decisions?diagnostics=true", Some(&body))).await;
    match warm {
        Ok(Ok((status, raw))) => {
            answer(status, &raw, &p.weights, &p.api_model, &compiled.kinds).map(|_| limits).map_err(|e| match e {
                DecideError::Unavailable { reason } => reason,
                other => format!("the worker failed its first decision: {other}"),
            })
        }
        Ok(Err(e)) => Err(format!("could not reach the worker: {e}")),
        Err(_) => Err("the worker's first decision did not finish before the startup timeout".into()),
    }
}

fn capabilities(raw: &[u8], api_model: &str) -> Result<WorkerLimits, String> {
    let v: Value = serde_json::from_slice(raw).map_err(|_| "the worker's model list is not JSON".to_string())?;
    let model = v["models"]
        .as_array()
        .and_then(|all| all.iter().find(|m| m["id"] == api_model))
        .ok_or_else(|| format!("the worker does not serve {api_model}"))?;
    let caps = &model["capabilities"];
    let primitives: Vec<&str> = caps["primitives"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if let Some(missing) = PRIMITIVES.iter().find(|p| !primitives.contains(p)) {
        return Err(format!("the worker does not answer {missing} questions"));
    }
    if caps["generation"] != false {
        return Err("the worker generates text, and inspan runs only the non-generative decision worker".into());
    }
    let limits = &model["limits"];
    let n =
        |key: &str| limits[key].as_u64().filter(|n| *n > 0).ok_or_else(|| format!("the worker's limits lack {key}"));
    let small = |key: &str| n(key).map(|v| v.min(u32::MAX as u64) as u32);
    let labels = small("backend_options")?;
    Ok(WorkerLimits {
        questions: small("questions")?,
        options: labels.min(small("protocol_choice_options")?),
        score_levels: small("score_levels")?.min(labels),
        context_tokens: small("context_tokens")?,
        request_bytes: n("request_bytes")?,
    })
}

const FAR: &str = "inspan-unridden-";

/// The process id in a launch folder's name, `<inspan pid>-<launch>-<8 hex digits>`, when the name has that shape.
pub(crate) fn launch_dir_pid(name: &str) -> Option<u32> {
    let mut parts = name.splitn(3, '-');
    let pid = parts.next()?.parse().ok()?;
    let launch = parts.next()?;
    let salt = parts.next()?;
    let launch_ok = !launch.is_empty() && launch.bytes().all(|b| b.is_ascii_digit());
    let salt_ok = salt.len() == 8 && salt.bytes().all(|b| b.is_ascii_hexdigit());
    (launch_ok && salt_ok).then_some(pid)
}

/// One launch's private folder, held open. Every file inspan makes or removes in it goes through the open folder
/// and its open parent, so cleanup acts on the folder inspan made even when a path above it is later swapped for a
/// link.
pub(crate) struct LaunchDir {
    path: PathBuf,
    #[cfg(unix)]
    parent: std::os::fd::OwnedFd,
    #[cfg(unix)]
    name: std::ffi::CString,
    #[cfg(unix)]
    dir: std::os::fd::OwnedFd,
}

#[cfg(unix)]
fn last_error<T>(ok: bool, value: T) -> std::io::Result<T> {
    if ok { Ok(value) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(unix)]
fn c_name(name: &std::ffi::OsStr) -> std::io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(name.as_bytes()).map_err(std::io::Error::other)
}

/// Opens a folder, refusing a link in its last step. `at` is the folder `name` is relative to, or the working
/// folder.
#[cfg(unix)]
fn open_dir(at: Option<&std::os::fd::OwnedFd>, name: &std::ffi::CStr) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `name` is a valid C string and `at` an open descriptor or AT_FDCWD; the call returns a new descriptor.
    let fd = unsafe { libc::openat(at.map_or(libc::AT_FDCWD, |f| f.as_raw_fd()), name.as_ptr(), flags) };
    // SAFETY: a non-negative result is a descriptor the kernel just opened for this call alone.
    last_error(fd >= 0, fd).map(|fd| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

#[cfg(unix)]
impl LaunchDir {
    fn create(parent: &Path, name: &str) -> std::io::Result<LaunchDir> {
        use std::os::fd::AsRawFd;
        let up = open_dir(None, &c_name(parent.as_os_str())?)?;
        let cname = c_name(name.as_ref())?;
        // SAFETY: both arguments are valid for the call, and mkdirat creates the folder or fails.
        let made = unsafe { libc::mkdirat(up.as_raw_fd(), cname.as_ptr(), 0o700) } == 0;
        last_error(made, ())?;
        let dir = open_dir(Some(&up), &cname)?;
        let made = LaunchDir { path: parent.join(name), parent: up, name: cname, dir };
        drop_acl(&made.dir)?;
        Ok(made)
    }

    /// Opens an earlier launch's folder: a real folder, not a link, that this user owns and nobody else can open,
    /// as every launch makes.
    fn open(parent: &Path, name: &str) -> std::io::Result<LaunchDir> {
        use std::os::fd::AsRawFd;
        let up = open_dir(None, &c_name(parent.as_os_str())?)?;
        let cname = c_name(name.as_ref())?;
        let dir = open_dir(Some(&up), &cname)?;
        // SAFETY: an all-zero stat is a valid value for fstat to fill in.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: `dir` is open and `st` is writable.
        last_error(unsafe { libc::fstat(dir.as_raw_fd(), &mut st) } == 0, ())?;
        // SAFETY: geteuid takes nothing and can't fail.
        let mine = st.st_uid == unsafe { libc::geteuid() } && st.st_mode & 0o077 == 0;
        if !mine {
            return Err(std::io::Error::other(format!(
                "{} is not a launch folder inspan made",
                parent.join(name).display()
            )));
        }
        Ok(LaunchDir { path: parent.join(name), parent: up, name: cname, dir })
    }

    fn open_log(&self) -> std::io::Result<std::fs::File> {
        use std::os::fd::{AsRawFd, FromRawFd};
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let name = c_name(LOG.as_ref())?;
        // SAFETY: the folder is open and the name a valid C string; O_EXCL makes this a new file.
        let fd = unsafe { libc::openat(self.dir.as_raw_fd(), name.as_ptr(), flags, 0o600 as libc::c_uint) };
        // SAFETY: a non-negative result is a descriptor the kernel just opened for this call alone.
        last_error(fd >= 0, fd).map(|fd| unsafe { std::fs::File::from_raw_fd(fd) })
    }

    fn remove(&self, file: &str) {
        use std::os::fd::AsRawFd;
        if let Ok(name) = c_name(file.as_ref()) {
            // SAFETY: the folder is open and the name a valid C string; unlinkat never follows a link.
            unsafe { libc::unlinkat(self.dir.as_raw_fd(), name.as_ptr(), 0) };
        }
    }

    /// Removes the socket and the log, then the folder if that left it empty.
    pub(crate) fn clear(&self) {
        use std::os::fd::AsRawFd;
        self.remove(SOCKET);
        self.remove(LOG);
        // SAFETY: the parent is open and the name a valid C string; AT_REMOVEDIR removes only an empty folder.
        unsafe { libc::unlinkat(self.parent.as_raw_fd(), self.name.as_ptr(), libc::AT_REMOVEDIR) };
    }
}

#[cfg(not(unix))]
impl LaunchDir {
    fn create(parent: &Path, name: &str) -> std::io::Result<LaunchDir> {
        std::fs::create_dir(parent.join(name))?;
        Ok(LaunchDir { path: parent.join(name) })
    }

    fn open(parent: &Path, name: &str) -> std::io::Result<LaunchDir> {
        let path = parent.join(name);
        if std::fs::symlink_metadata(&path)?.file_type().is_dir() {
            Ok(LaunchDir { path })
        } else {
            Err(std::io::Error::other("not a folder"))
        }
    }

    fn open_log(&self) -> std::io::Result<std::fs::File> {
        std::fs::File::create_new(self.path.join(LOG))
    }

    fn remove(&self, file: &str) {
        let _ = std::fs::remove_file(self.path.join(file));
    }

    pub(crate) fn clear(&self) {
        self.remove(SOCKET);
        self.remove(LOG);
        let _ = std::fs::remove_dir(&self.path);
    }
}

/// Clears the launch folder `name` under `parent` when it is one inspan made.
pub(crate) fn clear_launch_dir(parent: &Path, name: &str) {
    if let Ok(dir) = LaunchDir::open(parent, name) {
        dir.clear();
    }
}

/// The name prefix of this folder's launch folders under the temporary folder, so services on different folders
/// never touch each other's.
fn far_prefix(root: &Path) -> String {
    use sha2::Digest;
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let digest = sha2::Sha256::digest(root.as_os_str().as_encoded_bytes());
    format!("{FAR}{}-", digest[..12].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// The folders a launch folder goes in when the Local install folder can't hold the socket, because its path is too long
/// or an ACL there grants other users access: the temporary folder, then `/tmp`. On macOS the temporary folder sits
/// deep under `/private/var/folders`, often too deep for the 104 bytes macOS allows a socket path, while `/tmp` is
/// short.
fn far_parents() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = Vec::new();
    for dir in [std::env::temp_dir(), PathBuf::from("/tmp")] {
        if let Ok(dir) = std::fs::canonicalize(dir)
            && !all.contains(&dir)
        {
            all.push(dir);
        }
    }
    all
}

/// Clears this folder's launch folders under the temporary folders. The caller holds the worker lease.
pub(crate) fn clear_far_launch_dirs(root: &Path) {
    let prefix = far_prefix(root);
    for parent in far_parents() {
        let Ok(all) = std::fs::read_dir(&parent) else { continue };
        for entry in all.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            if name.strip_prefix(&prefix).and_then(launch_dir_pid).is_some() {
                clear_launch_dir(&parent, &name);
            }
        }
    }
}

/// Whether a folder for launch folders, and every folder above it, keeps other users out: each is owned by root or
/// this user, and either only its owner can write it or it has the sticky bit, where only an entry's owner or the
/// folder's owner can rename or remove an entry. On macOS each must also carry no ACL, which can grant what the
/// mode bits don't show and pass access down to the launch folder.
#[cfg(unix)]
fn safe_parent(dir: &Path) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // SAFETY: geteuid takes nothing and can't fail.
    let me = unsafe { libc::geteuid() };
    dir.is_absolute()
        && dir.ancestors().all(|d| {
            std::fs::symlink_metadata(d).is_ok_and(|m| {
                let mode = m.permissions().mode();
                m.file_type().is_dir() && (m.uid() == 0 || m.uid() == me) && (mode & 0o022 == 0 || mode & 0o1000 != 0)
            }) && no_acl(d)
        })
}

/// Whether `dir` has no ACL entry that grants anything. A deny entry, like the one macOS puts on a home folder,
/// grants nothing, and an ACL with no entries is no ACL.
#[cfg(target_os = "macos")]
fn no_acl(dir: &Path) -> bool {
    const ACL_TYPE_EXTENDED: libc::c_int = 0x100;
    const ACL_FIRST_ENTRY: libc::c_int = 0;
    const ACL_NEXT_ENTRY: libc::c_int = -1;
    const ACL_EXTENDED_DENY: libc::c_uint = 2;
    unsafe extern "C" {
        fn acl_get_link_np(path: *const libc::c_char, kind: libc::c_int) -> *mut libc::c_void;
        fn acl_get_entry(acl: *mut libc::c_void, id: libc::c_int, entry: *mut *mut libc::c_void) -> libc::c_int;
        fn acl_get_tag_type(entry: *mut libc::c_void, tag: *mut libc::c_uint) -> libc::c_int;
        fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
    }
    let Ok(path) = c_name(dir.as_os_str()) else { return false };
    // SAFETY: path is a NUL-terminated string that outlives the call, which returns a new ACL or null.
    let acl = unsafe { acl_get_link_np(path.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        return std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT);
    }
    let mut grants = false;
    let mut entry = std::ptr::null_mut();
    let mut id = ACL_FIRST_ENTRY;
    // SAFETY: acl is a live ACL from acl_get_link_np, and each entry it hands back is read before the next call.
    while unsafe { acl_get_entry(acl, id, &mut entry) } == 0 {
        let mut tag = 0;
        // SAFETY: entry came from acl_get_entry on this ACL, and tag is writable.
        let read = unsafe { acl_get_tag_type(entry, &mut tag) } == 0;
        grants |= !read || tag != ACL_EXTENDED_DENY;
        id = ACL_NEXT_ENTRY;
    }
    // SAFETY: acl came from acl_get_link_np above and is freed once.
    unsafe { acl_free(acl) };
    !grants
}

#[cfg(not(target_os = "macos"))]
fn no_acl(_: &Path) -> bool {
    true
}

/// Clears any ACL a new launch folder inherited, which on macOS can grant other users what its mode 0700 doesn't.
#[cfg(target_os = "macos")]
fn drop_acl(dir: &std::os::fd::OwnedFd) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    const ACL_TYPE_EXTENDED: libc::c_int = 0x100;
    unsafe extern "C" {
        fn acl_init(count: libc::c_int) -> *mut libc::c_void;
        fn acl_set_fd_np(fd: libc::c_int, acl: *mut libc::c_void, kind: libc::c_int) -> libc::c_int;
        fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
    }
    // SAFETY: acl_init returns a new empty ACL or null.
    let empty = unsafe { acl_init(0) };
    last_error(!empty.is_null(), ())?;
    // SAFETY: the folder is open, and `empty` is a valid ACL that is freed once below.
    let set = unsafe { acl_set_fd_np(dir.as_raw_fd(), empty, ACL_TYPE_EXTENDED) } == 0;
    let result = last_error(set, ());
    // SAFETY: `empty` came from acl_init above.
    unsafe { acl_free(empty) };
    result
}

#[cfg(all(unix, not(target_os = "macos")))]
fn drop_acl(_: &std::os::fd::OwnedFd) -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(unix))]
fn safe_parent(_: &Path) -> bool {
    true
}

/// Clears the launch folders that inspan processes which are gone left behind. The caller holds the worker lease,
/// so no worker from this folder runs in them.
fn sweep_launch_dirs(root: &Path) {
    let far = far_parents().into_iter().map(|p| (p, far_prefix(root)));
    for (parent, prefix) in std::iter::once((root.join(RUN), String::new())).chain(far) {
        if std::fs::symlink_metadata(&parent).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        let Ok(all) = std::fs::read_dir(&parent) else { continue };
        for entry in all.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            let Some(pid) = name.strip_prefix(prefix.as_str()).and_then(launch_dir_pid) else { continue };
            if !process_alive(pid) {
                clear_launch_dir(&parent, &name);
            }
        }
    }
}

/// Whether the last worker launched before `swapped`, when this service's binary was put in place, still ran then.
/// The service that launched it removes the socket once the worker ends, which dates the folder. A socket still
/// there means that service was killed first.
pub(crate) fn ran_when_swapped(root: &Path, swapped: std::time::SystemTime) -> bool {
    let far = far_parents().into_iter().map(|p| (p, far_prefix(root)));
    let mut last: Option<(std::time::SystemTime, PathBuf, std::fs::Metadata)> = None;
    for (parent, prefix) in std::iter::once((root.join(RUN), String::new())).chain(far) {
        for entry in std::fs::read_dir(&parent).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let named = |n: &&str| n.strip_prefix(prefix.as_str()).and_then(launch_dir_pid).is_some();
            let Some(name) = name.to_str().filter(named) else { continue };
            let Some(meta) = LaunchDir::open(&parent, name).ok().and_then(|_| entry.metadata().ok()) else { continue };
            let Ok(ended) = meta.modified() else { continue };
            if last.as_ref().is_none_or(|(at, ..)| ended > *at) {
                last = Some((ended, entry.path(), meta));
            }
        }
    }
    last.is_some_and(|(ended, dir, meta)| {
        meta.created().map_or(true, |began| began < swapped)
            && (ended >= swapped || std::fs::symlink_metadata(dir.join(SOCKET)).is_ok())
    })
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else { return false };
    // SAFETY: signal 0 only asks whether the process exists; nothing is delivered.
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}

#[cfg(not(unix))]
fn process_alive(_: u32) -> bool {
    true
}

/// Makes a new private folder for one launch's socket and log. The folder is created here, so nothing in it can
/// belong to anyone else.
fn launch_dir(root: &Path, launch_id: u64) -> std::io::Result<LaunchDir> {
    launch_dir_in(root, launch_id, &far_parents())
}

fn launch_dir_in(root: &Path, launch_id: u64, far: &[PathBuf]) -> std::io::Result<LaunchDir> {
    sweep_launch_dirs(root);
    let mut salt = [0u8; 4];
    getrandom::fill(&mut salt).map_err(|e| std::io::Error::other(e.to_string()))?;
    let name = format!("{}-{launch_id}-{:08x}", std::process::id(), u32::from_le_bytes(salt));
    let fits = |run: &Path| run.join(&name).join(SOCKET).as_os_str().len() <= MAX_SOCKET_PATH;
    if let Ok(run) = std::fs::canonicalize(root).map(|r| r.join(RUN))
        && fits(&run)
    {
        std::fs::create_dir_all(&run)?;
        if let Ok(run) = std::fs::canonicalize(&run)
            && fits(&run)
            && run.ancestors().all(no_acl)
        {
            return LaunchDir::create(&run, &name);
        }
    }
    let name = format!("{}{name}", far_prefix(root));
    let shown = far.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" and ");
    let short: Vec<&PathBuf> =
        far.iter().filter(|p| p.join(&name).join(SOCKET).as_os_str().len() <= MAX_SOCKET_PATH).collect();
    if short.is_empty() {
        return Err(std::io::Error::other(format!(
            "the Sidepull folder can't hold the worker's socket, because its path is too long or an ACL there grants \
             other users access, and the temporary folders {shown} are too long for one; set TMPDIR to a shorter \
             private folder"
        )));
    }
    let Some(parent) = short.into_iter().find(|p| safe_parent(p)) else {
        return Err(std::io::Error::other(format!(
            "the Sidepull folder can't hold the worker's socket, because its path is too long or an ACL there grants \
             other users access, and another user can rename entries in the temporary folders {shown} or a folder \
             above them, or an ACL may let them; set TMPDIR to a private folder"
        )));
    };
    LaunchDir::create(parent, &name)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn glimmer_stack(api_model: &str) -> std::io::Result<Option<libc::rlimit>> {
    if api_model != crate::unridden_pins::GLIMMER_API_MODEL {
        return Ok(None);
    }
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit writes one initialized rlimit into this local variable.
    last_error(unsafe { libc::getrlimit(libc::RLIMIT_STACK, &mut limit) } == 0, ())?;
    let target = (64 * 1024 * 1024).min(limit.rlim_max);
    Ok((target > limit.rlim_cur).then_some(libc::rlimit { rlim_cur: target, ..limit }))
}

/// Starts the worker. The child inherits the worker lease's descriptor, so the folder stays locked for as long as
/// the worker, or anything it started that kept the descriptor, still runs, even after inspan itself is gone.
fn spawn(
    argv: &[String],
    env: &[(String, String)],
    cwd: &Path,
    out: std::fs::File,
    lease: &std::fs::File,
    api_model: &str,
) -> std::io::Result<tokio::process::Child> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    let stack = glimmer_stack(api_model)?;
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = api_model;
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let lease = lease.as_raw_fd();
        #[cfg(target_os = "linux")]
        let parent = libc::pid_t::try_from(std::process::id()).unwrap_or(0);
        cmd.process_group(0);
        // SAFETY: fcntl, prctl and getppid are async-signal-safe and touch no memory the parent shares. fcntl lets the
        // lease's descriptor survive exec; prctl asks the kernel to end the worker when inspan exits, and the getppid
        // check catches an inspan that exited before prctl ran. The Linux x86-64 prlimit64 syscall reads the
        // captured limit directly, without allocating after fork. Only the child needs room for the tokenizer.
        unsafe {
            cmd.pre_exec(move || {
                #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                if let Some(limit) = &stack {
                    let rc = libc::syscall(
                        libc::SYS_prlimit64,
                        0,
                        libc::RLIMIT_STACK,
                        std::ptr::from_ref(limit),
                        std::ptr::null_mut::<libc::rlimit>(),
                    );
                    last_error(rc == 0, ())?;
                }
                if libc::fcntl(lease, libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 || libc::getppid() != parent {
                    return Err(std::io::Error::other("inspan exited while starting the worker"));
                }
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = lease;
    cmd.spawn()
}

/// Waits on the child inspan started and on the process group it leads. The child stays unreaped until the
/// rest of its group has exited, so the group id can't be reused, and every signal inspan sends goes to that group
/// alone. A stop sends SIGTERM to the group, SIGKILL after a grace period, and reports the worker gone after a
/// second grace period even if the child never exits; this task then keeps waiting to reap it, holding the lease.
async fn supervise(m: Arc<Manager>, p: Arc<Process>, mut child: tokio::process::Child, log: PathBuf) {
    let mut stop = p.stop.subscribe();
    let stopped = async move {
        let _ = stop.wait_for(|s| *s).await.map(|_| ());
    };
    let leader = Leader::watch(&child);
    let asked = tokio::select! {
        () = leader.exited(&mut child) => false,
        () = stopped => true,
    };
    let mut stuck = false;
    if asked {
        signal_group(&child, Signal::Term);
        if tokio::time::timeout(STOP_GRACE, leader.exited(&mut child)).await.is_err() {
            signal_group(&child, Signal::Kill);
            stuck = tokio::time::timeout(STOP_GRACE, leader.exited(&mut child)).await.is_err();
        }
    }
    if stuck {
        let why = format!(
            "the worker did not exit after SIGKILL, and inspan starts no other worker until it does; its log is {}",
            log.display()
        );
        tracing::warn!("{why}");
        finish(&m, &p, why);
        leader.exited(&mut child).await;
    }
    let drained = leader.drain(&child).await;
    p.dir.remove(SOCKET);
    let lease = p.lease.lock().unwrap_or_else(|e| e.into_inner()).take();
    if !drained {
        hold_group(child, lease);
        if !stuck {
            finish(
                &m,
                &p,
                format!(
                    "the worker exited, but a process in its group did not exit after SIGKILL, and inspan starts no \
                     other worker until it does; its log is {}",
                    log.display()
                ),
            );
        }
        return;
    }
    let status = child.wait().await;
    drop(lease);
    if !stuck {
        finish(
            &m,
            &p,
            match status {
                Ok(s) => format!("the worker exited ({s}); its log is {}", log.display()),
                Err(e) => format!("could not wait for the worker: {e}"),
            },
        );
    }
}

/// Keeps the worker lease, and the exited leader unreaped so its group id can't be reused, while a process from the
/// worker's group still runs, so no other worker starts and no removal deletes files it may use.
fn hold_group(mut child: tokio::process::Child, lease: Option<std::fs::File>) {
    tokio::spawn(async move {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(group) = child.id() {
            while group_has_others(group) {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        let _ = child.wait().await;
        drop(lease);
    });
}

/// Reports a launch gone: an exit nobody asked for marks it failed, and anyone waiting on the stop is released.
fn finish(m: &Manager, p: &Process, why: String) {
    if !*p.stop.borrow() {
        tracing::warn!("{why}");
        let rt = m.runtime();
        let mut s = rt.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.current.as_ref().is_some_and(|c| c.launch_id == p.launch_id) {
            s.current = None;
            s.phase = Phase::Failed(why.clone());
        }
    }
    p.exit.send_replace(Some(why));
}

/// Tells when the child exits without reaping it. On Linux a pidfd does that, and on macOS a kqueue watching the
/// child for `NOTE_EXIT`; where neither can be opened, inspan polls the child's state (`/proc` on Linux,
/// `proc_pidinfo` on macOS). Elsewhere the child is reaped as it exits and the group is not drained.
struct Leader {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fd: Option<tokio::io::unix::AsyncFd<std::os::fd::OwnedFd>>,
}

impl Leader {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn watch(child: &tokio::process::Child) -> Leader {
        let fd = child.id().and_then(|pid| {
            let owned = exit_fd(pid).ok()?;
            // SAFETY: the OwnedFd keeps that one descriptor open for as long as the AsyncFd holds it.
            unsafe { tokio::io::unix::AsyncFd::register_with_interest(owned, tokio::io::Interest::READABLE) }.ok()
        });
        if fd.is_none() {
            tracing::warn!("inspan can't be told when the Sidepull worker exits, so it polls the worker's state");
        }
        Leader { fd }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn watch(_: &tokio::process::Child) -> Leader {
        Leader {}
    }

    /// Returns once the child has exited. The child's state is also read every second beside the descriptor, so a
    /// kernel that never signals one, as for a child that exited while the watch was set, can't stall a stop.
    async fn exited(&self, child: &mut tokio::process::Child) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(pid) = child.id() {
            let every = Duration::from_millis(if self.fd.is_some() { 1000 } else { 100 });
            let polled = async {
                while !leader_gone(pid) {
                    tokio::time::sleep(every).await;
                }
            };
            match &self.fd {
                Some(fd) => tokio::select! {
                    _ = fd.readable() => {}
                    () = polled => {}
                },
                None => polled.await,
            }
            return;
        }
        let _ = child.wait().await;
    }

    /// Once the leader has exited, waits for the rest of its group, sending SIGTERM and then SIGKILL after the
    /// grace period. Answers false when a process in the group outlived both.
    async fn drain(&self, child: &tokio::process::Child) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let Some(group) = child.id() else { return true };
            if !group_has_others(group) {
                return true;
            }
            signal_group(child, Signal::Term);
            let began = Instant::now();
            let mut killed = false;
            while group_has_others(group) {
                if began.elapsed() >= STOP_GRACE * 2 {
                    tracing::warn!("a process in the Sidepull worker's group {group} did not exit after SIGKILL");
                    return false;
                }
                if !killed && began.elapsed() >= STOP_GRACE {
                    signal_group(child, Signal::Kill);
                    killed = true;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let _ = child;
        true
    }
}

/// A descriptor that turns readable once `pid` exits, without reaping it.
#[cfg(target_os = "linux")]
fn exit_fd(pid: u32) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: pidfd_open takes a pid and flags and returns a new descriptor that nothing else owns.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    let fd = last_error(fd >= 0, fd)?;
    // SAFETY: the descriptor was just returned by the kernel and is owned here alone.
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd as i32) })
}

/// A kqueue that turns readable once `pid` exits, without reaping it. A child that exited before the watch began
/// is refused with ESRCH, and the caller then polls its state, which reads it gone.
#[cfg(target_os = "macos")]
fn exit_fd(pid: u32) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // SAFETY: kqueue takes nothing and returns a new descriptor that nothing else owns.
    let kq = unsafe { libc::kqueue() };
    // SAFETY: a non-negative result is a descriptor the kernel just opened for this call alone.
    let kq = last_error(kq >= 0, kq).map(|fd| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })?;
    // SAFETY: fcntl on a descriptor this function owns.
    last_error(unsafe { libc::fcntl(kq.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } == 0, ())?;
    let watch = libc::kevent {
        ident: pid as libc::uintptr_t,
        filter: libc::EVFILT_PROC,
        flags: libc::EV_ADD | libc::EV_CLEAR,
        fflags: libc::NOTE_EXIT,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    // SAFETY: the kqueue is open, one change is passed in, and no event list is asked for.
    let rc = unsafe { libc::kevent(kq.as_raw_fd(), &watch, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
    last_error(rc == 0, kq)
}

/// Whether the unreaped child `pid` has exited, read from /proc without reaping it. A state /proc would not give
/// counts as running unless the process is gone, so the exit watch keeps waiting.
#[cfg(target_os = "linux")]
fn leader_gone(pid: u32) -> bool {
    let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH),
    };
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .is_none_or(|state| state == "Z" || state == "X")
}

/// Whether a live process other than the group's leader is still in process group `group`. An unreadable /proc counts
/// as one still there.
#[cfg(target_os = "linux")]
fn group_has_others(group: u32) -> bool {
    let Ok(all) = std::fs::read_dir("/proc") else { return true };
    all.flatten().any(|entry| {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { return false };
        if pid == group {
            return false;
        }
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { return false };
        let Some((_, rest)) = stat.rsplit_once(')') else { return false };
        let mut fields = rest.split_whitespace();
        let state = fields.next();
        let pgrp = fields.nth(1).and_then(|g| g.parse::<u32>().ok());
        state != Some("Z") && pgrp == Some(group)
    })
}

/// A process's state and process group, from the kernel, `Ok(None)` once it is gone, or an error when the kernel
/// would not say.
#[cfg(target_os = "macos")]
fn proc_state(pid: u32) -> std::io::Result<Option<(u32, u32)>> {
    let Ok(pid) = libc::c_int::try_from(pid) else { return Ok(None) };
    // SAFETY: an all-zero proc_bsdshortinfo is a valid value for proc_pidinfo to fill in.
    let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
    // SAFETY: info is writable for size bytes, and proc_pidinfo writes at most that many.
    let got =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, std::ptr::from_mut(&mut info).cast(), size) };
    if got == size {
        return Ok(Some((info.pbsi_status, info.pbsi_pgid)));
    }
    let e = std::io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ESRCH) if got == 0 => Ok(None),
        _ => Err(e),
    }
}

/// Whether the unreaped child `pid` has exited, read from the kernel without reaping it. A state the kernel would not
/// give counts as running, so the exit watch keeps waiting.
#[cfg(target_os = "macos")]
fn leader_gone(pid: u32) -> bool {
    proc_state(pid).is_ok_and(|s| s.is_none_or(|(state, _)| state == libc::SZOMB))
}

/// Whether a live process other than the group's leader is still in process group `group`. The unreaped leader is
/// always listed, so an empty list, like a member whose state the kernel would not give, counts as one still there.
#[cfg(target_os = "macos")]
fn group_has_others(group: u32) -> bool {
    let Ok(pgrp) = libc::pid_t::try_from(group) else { return false };
    let mut pids: Vec<libc::pid_t> = vec![0; 64];
    loop {
        let bytes = libc::c_int::try_from(pids.len() * std::mem::size_of::<libc::pid_t>()).unwrap_or(libc::c_int::MAX);
        // SAFETY: pids is writable for `bytes` bytes, and proc_listpgrppids writes at most that many.
        let n = unsafe { libc::proc_listpgrppids(pgrp, pids.as_mut_ptr().cast(), bytes) };
        let Some(n) = usize::try_from(n).ok().filter(|n| *n > 0) else { return true };
        if n < pids.len() {
            pids.truncate(n);
            break;
        }
        pids.resize(pids.len() * 2, 0);
    }
    pids.into_iter().filter_map(|p| u32::try_from(p).ok()).any(|pid| {
        pid != group
            && proc_state(pid).map_or(true, |s| s.is_some_and(|(state, pg)| state != libc::SZOMB && pg == group))
    })
}

enum Signal {
    Term,
    Kill,
}

#[cfg(unix)]
fn signal_group(child: &tokio::process::Child, signal: Signal) {
    let Some(pid) = child.id().and_then(|p| i32::try_from(p).ok()) else { return };
    let sig = match signal {
        Signal::Term => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
    };
    // SAFETY: the group was created for this child by process_group(0) at spawn, and the child is not yet reaped,
    // so the id still names that group.
    unsafe {
        libc::kill(-pid, sig);
    }
}

#[cfg(not(unix))]
fn signal_group(child: &tokio::process::Child, _: Signal) {
    let _ = child;
}

#[cfg(unix)]
async fn http(socket: &Path, method: &str, path: &str, body: Option<&[u8]>) -> std::io::Result<(u16, Vec<u8>)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::UnixStream::connect(socket).await?;
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: unridden\r\nConnection: close\r\nAccept: application/json\r\n");
    if let Some(b) = body {
        head.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if let Some(b) = body {
        stream.write_all(b).await?;
    }
    let mut raw = Vec::new();
    (&mut stream).take(MAX_ANSWER_BYTES as u64 + 1).read_to_end(&mut raw).await?;
    if raw.len() > MAX_ANSWER_BYTES {
        return Err(std::io::Error::other("the worker's answer is too large"));
    }
    parse_response(&raw)
}

#[cfg(not(unix))]
async fn http(_: &Path, _: &str, _: &str, _: Option<&[u8]>) -> std::io::Result<(u16, Vec<u8>)> {
    Err(std::io::Error::other("the Sidepull worker needs a Unix socket"))
}

fn bad(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_string())
}

pub(crate) fn parse_response(raw: &[u8]) -> std::io::Result<(u16, Vec<u8>)> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| bad("no HTTP header"))?;
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| bad("a header that is not text"))?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| bad("no HTTP status"))?;
    let (mut chunked, mut length) = (false, None);
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "transfer-encoding" => chunked = v.to_ascii_lowercase().contains("chunked"),
                "content-length" => length = v.trim().parse::<usize>().ok(),
                _ => {}
            }
        }
    }
    let rest = &raw[end + 4..];
    let body = if chunked {
        dechunk(rest)?
    } else if let Some(n) = length {
        rest.get(..n).ok_or_else(|| bad("an answer cut short"))?.to_vec()
    } else {
        rest.to_vec()
    };
    Ok((status, body))
}

fn dechunk(mut rest: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = rest.windows(2).position(|w| w == b"\r\n").ok_or_else(|| bad("a chunk cut short"))?;
        let size = std::str::from_utf8(&rest[..eol]).ok().and_then(|s| s.split(';').next());
        let size = size.and_then(|s| usize::from_str_radix(s.trim(), 16).ok()).ok_or_else(|| bad("a bad chunk"))?;
        rest = &rest[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        out.extend_from_slice(rest.get(..size).ok_or_else(|| bad("a chunk cut short"))?);
        rest = rest.get(size + 2..).ok_or_else(|| bad("a chunk cut short"))?;
    }
}

impl Wf {
    /// Answers a board decision on the managed Sidepull worker. It holds no TypeSafe config, so nothing it does
    /// can reach the hosted service, and it records usage with the weights digest and rubric it answered with.
    pub(crate) async fn unridden_decide(
        &self,
        state: Value,
        usage: WorkerUse,
        rubric: String,
        deadline: Option<Duration>,
        gate: Option<crate::typesafe::Gate<'_>>,
    ) -> Result<Decision, DecideError> {
        let Some(m) = self.unridden() else { return Err(DecideError::unavailable(not_installed())) };
        let cfg = self.config().decisions.unridden.clone();
        let start = tokio::time::Instant::now();
        let asked = m.ask_worker(state, start, deadline, &cfg, usage, gate).await;
        let rubric = match asked.sent.as_ref().and_then(|s| s.prepared.as_ref()) {
            Some((prepared, day)) => prepared.version(&rubric, *day),
            None => rubric,
        };
        if let Some(sent) = &asked.sent {
            let model = asked.result.as_ref().map_or(sent.api_model.as_str(), |(model, _)| model.as_str());
            let record = ApiCall {
                service: SERVICE.into(),
                at: crate::clock::iso(self.clock.now()),
                model: model.into(),
                input_tokens: sent.input_tokens,
                output_tokens: 0,
                latency_ms: sent.latency.as_millis() as u64,
                outcome: sent.outcome.into(),
                weights: Some(sent.weights.clone()),
                rubric: Some(rubric.clone()),
            };
            let _ = tokio::time::timeout_at(sent.deadline, self.record_api_call(record)).await;
        }
        let weights = asked.sent.map(|s| s.weights);
        let (model, answers) = asked.result?;
        let key = DecisionKey { provider: DecisionProvider::Unridden.as_str().into(), model, weights, rubric };
        Ok(Decision { key, answers, attempt_seq: 0 })
    }

    pub fn unridden_run_config(&self) -> UnriddenRunConfig {
        self.config().decisions.unridden.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const API: &str = "local-gemma-unridden-v1";

    fn gpus() -> Vec<Gpu> {
        parse_gpus(
            "0, GPU-aaaa-1111, 7.5, NVIDIA Quadro RTX 4000\n1, GPU-bbbb-2222, 8.9, NVIDIA GeForce RTX 4090\nbad line\n",
        )
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[tokio::test]
    async fn only_the_glimmer_child_gets_more_tokenizer_stack() {
        let dir = tempfile::tempdir().unwrap();
        let limits = |path: &Path| {
            let text = std::fs::read_to_string(path).unwrap();
            let stack = text.lines().find_map(|line| line.strip_prefix("Max stack size")).unwrap();
            let mut fields = stack.split_whitespace().map(|s| s.parse::<u64>().unwrap_or(u64::MAX));
            (fields.next().unwrap(), fields.next().unwrap())
        };
        let original = limits(Path::new("/proc/self/limits"));
        for (model, want) in
            [(crate::unridden_pins::GLIMMER_API_MODEL, original.0.max(original.1.min(64 << 20))), (API, original.0)]
        {
            let path = dir.path().join("limits");
            let argv = ["/bin/cat".into(), "/proc/self/limits".into()];
            let out = std::fs::File::create(&path).unwrap();
            let lease = tempfile::tempfile().unwrap();
            let mut child = spawn(&argv, &[], dir.path(), out, &lease, model).unwrap();
            assert!(child.wait().await.unwrap().success());
            assert_eq!(limits(&path), (want, original.1));
            assert_eq!(limits(Path::new("/proc/self/limits")), original);
        }
    }

    #[test]
    fn nvidia_smi_lines_become_gpus() {
        let all = gpus();
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[1],
            Gpu {
                index: 1,
                uuid: "GPU-bbbb-2222".into(),
                compute: Some((8, 9)),
                name: "NVIDIA GeForce RTX 4090".into()
            }
        );
    }

    #[test]
    fn auto_takes_the_first_gpu_the_flavor_was_picked_for() {
        let archs = [(8, 9)];
        let first = vec![gpus()[1].clone()];
        let picked = pick_device(Flavor::Cuda13, "auto", Some(&first), &archs).unwrap();
        assert_eq!(
            picked,
            Device::Gpu {
                visible: "GPU-bbbb-2222".into(),
                label: "GPU 1 (NVIDIA GeForce RTX 4090)".into(),
                compute: (8, 9)
            }
        );
        let e = pick_device(Flavor::Cuda13, "auto", Some(&gpus()), &archs).unwrap_err();
        assert!(e.contains("compute capability 7.5"), "{e}");
        assert!(pick_device(Flavor::Cuda13, "auto", None, &archs).unwrap_err().contains("listed no GPU"));
    }

    #[test]
    fn a_named_gpu_is_checked_and_cpu_always_works() {
        let archs = [(8, 9)];
        let by_uuid = pick_device(Flavor::Cuda12, "GPU-bbbb-2222", Some(&gpus()), &archs).unwrap();
        assert!(matches!(by_uuid, Device::Gpu { ref visible, .. } if visible == "GPU-bbbb-2222"));
        let by_index = pick_device(Flavor::Cuda12, "1", Some(&gpus()), &archs).unwrap();
        assert!(matches!(by_index, Device::Gpu { ref visible, .. } if visible == "GPU-bbbb-2222"));
        assert!(pick_device(Flavor::Cuda12, "0", Some(&gpus()), &archs).unwrap_err().contains("7.5"));
        assert!(pick_device(Flavor::Cuda12, "7", Some(&gpus()), &archs).unwrap_err().contains("no such GPU"));
        assert_eq!(pick_device(Flavor::Cuda12, "cpu", None, &archs).unwrap(), Device::Cpu);
        assert_eq!(pick_device(Flavor::Cpu, "auto", Some(&gpus()), &archs).unwrap(), Device::Cpu);
        assert!(pick_device(Flavor::Cpu, "1", Some(&gpus()), &archs).unwrap_err().contains("CPU build"));
    }

    fn spec(model_path: PathBuf, shard_paths: Vec<PathBuf>) -> LaunchSpec {
        LaunchSpec {
            installed: Installed {
                model: "small".into(),
                api_model: API.into(),
                weights: "ab".repeat(32),
                version: "0.4.0".into(),
                flavor: Flavor::Cuda13,
            },
            quant: "Small".into(),
            requires: HardwareRequirement::Any,
            runtime: PathBuf::from("/srv/u/runtime/r1"),
            model_path,
            shard_paths,
            uv: Some("cd".repeat(32)),
            worker: "ef".repeat(32),
            server: UnriddenServer::Python,
        }
    }

    #[test]
    fn a_quant_the_device_cannot_run_never_starts() {
        let nvfp4 = LaunchSpec {
            quant: "Glimmer NVFP4".into(),
            requires: HardwareRequirement::CudaCompute { major: 10, minor: 0 },
            ..spec(PathBuf::from("/srv/u/models/ab-glimmer.gguf"), Vec::new())
        };
        let gpu = |compute| Device::Gpu { visible: "1".into(), label: "GPU 1".into(), compute };
        assert_eq!(hardware_refusal(&nvfp4, &gpu((12, 0))), None);
        assert_eq!(hardware_refusal(&nvfp4, &gpu((10, 0))), None);
        let old = hardware_refusal(&nvfp4, &gpu((8, 9))).unwrap();
        assert!(old.starts_with("Glimmer NVFP4 needs an NVIDIA GPU with compute capability 10.0"), "{old}");
        assert!(old.contains("compute capability 8.9"), "{old}");
        assert!(hardware_refusal(&nvfp4, &Device::Cpu).unwrap().contains("run on the CPU"));
        assert!(hardware_refusal(&nvfp4, &Device::Metal).unwrap().contains("the Apple GPU"));
        let any = spec(PathBuf::from("/srv/u/models/ab-small.gguf"), Vec::new());
        assert!([Device::Cpu, gpu((8, 9)), Device::Metal].iter().all(|d| hardware_refusal(&any, d).is_none()));
    }

    #[test]
    fn prepared_labels_are_scoped_to_rubric_runtime_and_render_day() {
        let a = PreparedActivity { route: "/test", scope: [1; 32] };
        let b = PreparedActivity { scope: [2; 32], ..a.clone() };
        let day = jiff::civil::date(2026, 1, 1);
        let key = a.version("activity-v1", day);
        assert_ne!(key, a.version("activity-v2", day));
        assert_ne!(key, b.version("activity-v1", day));
        assert_ne!(key, a.version("activity-v1", jiff::civil::date(2026, 1, 2)));
    }

    #[cfg(all(unix, feature = "unridden"))]
    #[test]
    fn prepared_activity_requires_the_exact_manifest_and_opt_in() {
        let root = tempfile::tempdir().unwrap();
        let mut launch = spec(PathBuf::from("model"), vec![]);
        launch.runtime = root.path().into();
        launch.installed.api_model = unridden::GLIMMER.into();
        let worker = root.path().join("worker");
        std::fs::create_dir(&worker).unwrap();
        let cfg = UnriddenRunConfig { prepared_activity: true, ..Default::default() };
        let write = |cap: &str, runtime: &str| {
            let manifest = json!({
                "generated_tokens": 0, "execution_mode": "full", "callbacks_enabled": false,
                "prepared_capability": cap, "executable_sha256": "cd".repeat(32),
                "llama_revision": "fixture", "runtime_bundle_sha256": runtime.repeat(32)
            });
            std::fs::write(worker.join("build.json"), manifest.to_string()).unwrap()
        };
        assert!(launch.prepared(&cfg).is_none());
        write("rubric-prefix-v2", "12");
        assert!(launch.prepared(&cfg).is_none());
        write("rubric-prefix-v1", "12");
        assert!(launch.prepared(&UnriddenRunConfig::default()).is_none());
        assert!(
            launch.prepared(&UnriddenRunConfig { server: Some(UnriddenServer::Python), ..cfg.clone() }).is_none(),
            "the legacy Python server never uses prepared activity"
        );
        let scope = launch.prepared(&cfg).unwrap().scope;
        assert_eq!(scope, launch.prepared(&UnriddenRunConfig { threads: Some(2), ..cfg.clone() }).unwrap().scope);
        write("rubric-prefix-v1", "34");
        assert_ne!(scope, launch.prepared(&cfg).unwrap().scope);
        write("rubric-prefix-v1", "12");
        assert_ne!(scope, launch.prepared(&UnriddenRunConfig { threads: Some(4), ..cfg.clone() }).unwrap().scope);
        launch.installed.weights = "ef".repeat(32);
        assert_ne!(scope, launch.prepared(&cfg).unwrap().scope);
        launch.installed.api_model = API.into();
        assert!(launch.prepared(&cfg).is_none());
    }

    #[test]
    fn legacy_launch_aliases_are_private_and_scoped_to_one_worker() {
        let runtime = tempfile::tempdir().unwrap();
        let root = runtime.path().join("worker");
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(root.join(LEGACY_WORKER), b"pinned").unwrap();
        let build = json!({"schema_version": 2, "executable": LEGACY_WORKER, "runtime_dir": "runtime"});
        let (path, manifest) = {
            let files = WorkerFiles::for_launch(runtime.path(), build.clone()).unwrap();
            let mut actual: Value = serde_json::from_slice(&std::fs::read(&files.manifest).unwrap()).unwrap();
            assert_eq!(root.join(actual["executable"].as_str().unwrap()), files.executable);
            actual["executable"] = json!(LEGACY_WORKER);
            assert_eq!(actual, build);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o077;
                assert_eq!(mode(&files.manifest), 0);
                assert_eq!(mode(files.executable.parent().unwrap()), 0);
            }
            (files.executable.clone(), files.manifest.clone())
        };
        assert!(!path.exists() && !manifest.exists());
        assert_eq!(std::fs::read(root.join(LEGACY_WORKER)).unwrap(), b"pinned");
    }

    fn launch_files() -> WorkerFiles {
        WorkerFiles {
            executable: "/srv/u/runtime/r1/worker/build/sidepull-worker".into(),
            manifest: "/srv/u/runtime/r1/worker/build.json".into(),
            _alias: None,
        }
    }

    #[test]
    fn the_command_line_pins_the_weights_and_clears_the_environment() {
        let spec = spec(PathBuf::from("/srv/u/models/ab-small.gguf"), Vec::new());
        let cfg = UnriddenRunConfig {
            launcher: vec!["lane".into(), "--".into()],
            context_tokens: Some(4096),
            ..UnriddenRunConfig::default()
        };
        let gpu = Device::Gpu { visible: "1".into(), label: "GPU 1".into(), compute: (8, 9) };
        let (argv, env) =
            command_line(&spec, &launch_files(), &gpu, &cfg, Path::new("/srv/u/run/x/api.sock"), LaunchCommand::Python);
        assert_eq!(&argv[..4], ["lane", "--", "/srv/u/runtime/r1/venv/bin/python", "-m"]);
        let at = |flag: &str| argv.iter().position(|a| a == flag).map(|i| argv[i + 1].as_str());
        assert_eq!(at("--model-sha256"), Some("ab".repeat(32).as_str()));
        assert_eq!(at("--uds"), Some("/srv/u/run/x/api.sock"));
        assert_eq!(at("--context"), Some("4096"));
        assert_eq!(at("--threads"), Some("2"));
        assert_eq!(at("--worker"), Some("/srv/u/runtime/r1/worker/build/sidepull-worker"));
        assert_eq!(at("--log-level"), Some("warning"));
        assert!(!argv.contains(&"--prepared-activity".to_string()));
        assert!(argv.contains(&"--gpu".to_string()));
        assert!(!argv.iter().any(|a| a.contains("snapshot")), "never the experimental snapshot gateway");
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("CUDA_VISIBLE_DEVICES"), Some("1"));
        assert_eq!(get("CUDA_DEVICE_ORDER"), Some("PCI_BUS_ID"));
        assert_eq!(get("PYTHONPATH"), Some("/srv/u/runtime/r1/source"));
        assert_eq!(get("PYTHONNOUSERSITE"), Some("1"));
        assert_eq!(get("PYTHONDONTWRITEBYTECODE"), Some("1"));
        assert!(env.iter().all(|(k, _)| !k.contains("TYPESAFE") && !k.contains("INSPAN")));
        let (cpu_argv, cpu_env) = command_line(
            &spec,
            &launch_files(),
            &Device::Cpu,
            &UnriddenRunConfig::default(),
            Path::new("/s"),
            LaunchCommand::Python,
        );
        assert!(!cpu_argv.contains(&"--gpu".to_string()));
        assert_eq!(cpu_env.iter().find(|(k, _)| k == "CUDA_VISIBLE_DEVICES").unwrap().1, "");
        let metal = LaunchSpec { installed: Installed { flavor: Flavor::Metal, ..spec.installed.clone() }, ..spec };
        let (metal_argv, metal_env) = command_line(
            &metal,
            &launch_files(),
            &Device::Metal,
            &UnriddenRunConfig::default(),
            Path::new("/s"),
            LaunchCommand::Python,
        );
        assert!(metal_argv.contains(&"--gpu".to_string()), "the Metal bundle runs on the CPU without --gpu");
        assert!(metal_env.iter().all(|(k, _)| !k.starts_with("CUDA_")));
        assert!(!metal_argv.iter().any(|a| a == "--shard"), "a single-file model passes no shard");
    }

    #[test]
    fn the_linked_command_line_uses_inspan_omits_python_env_and_gates_prepared_activity() {
        let shards = vec![PathBuf::from("/srv/u/models/cd-engram.gguf_file")];
        let spec = LaunchSpec { uv: None, ..spec(PathBuf::from("/srv/u/models/ab-small.gguf"), shards) };
        let cfg = UnriddenRunConfig {
            launcher: vec!["lane".into(), "--".into()],
            context_tokens: Some(4096),
            threads: Some(4),
            ..UnriddenRunConfig::default()
        };
        let gpu = Device::Gpu { visible: "GPU-1".into(), label: "GPU 1".into(), compute: (8, 9) };
        let exe = Path::new("/usr/local/bin/inspan");
        for prepared in [false, true] {
            let (argv, env) = command_line(
                &spec,
                &launch_files(),
                &gpu,
                &cfg,
                Path::new("/srv/u/run/x/api.sock"),
                LaunchCommand::Linked { exe, prepared },
            );
            assert_eq!(&argv[..4], ["lane", "--", "/usr/local/bin/inspan", "sidepull-worker"]);
            let at = |flag: &str| argv.iter().position(|a| a == flag).map(|i| argv[i + 1].as_str());
            assert_eq!(at("--uds"), Some("/srv/u/run/x/api.sock"));
            assert_eq!(at("--worker"), Some("/srv/u/runtime/r1/worker/build/sidepull-worker"));
            assert_eq!(at("--manifest"), Some("/srv/u/runtime/r1/worker/build.json"));
            assert_eq!(at("--model-path"), Some("/srv/u/models/ab-small.gguf"));
            assert_eq!(at("--model-sha256"), Some("ab".repeat(32).as_str()));
            assert_eq!(at("--shard"), Some("/srv/u/models/cd-engram.gguf_file"));
            assert_eq!(at("--context"), Some("4096"));
            assert_eq!(at("--threads"), Some("4"));
            assert!(argv.contains(&"--gpu".to_string()));
            assert!(!argv.contains(&"--log-level".to_string()));
            assert_eq!(argv.contains(&"--prepared-activity".to_string()), prepared);
            assert!(env.iter().all(|(k, _)| !k.starts_with("PYTHON")), "{env:?}");
            assert!(env.iter().all(|(k, _)| !k.contains("TYPESAFE") && !k.contains("INSPAN")));
            let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            assert_eq!(get("CUDA_VISIBLE_DEVICES"), Some("GPU-1"));
            assert_eq!(get("CUDA_DEVICE_ORDER"), Some("PCI_BUS_ID"));
        }
        let (cpu_argv, cpu_env) = command_line(
            &spec,
            &launch_files(),
            &Device::Cpu,
            &UnriddenRunConfig::default(),
            Path::new("/s"),
            LaunchCommand::Linked { exe, prepared: false },
        );
        assert!(!cpu_argv.contains(&"--gpu".to_string()));
        assert_eq!(cpu_env.iter().find(|(k, _)| k == "CUDA_VISIBLE_DEVICES").unwrap().1, "");
        assert!(cpu_env.iter().all(|(k, _)| !k.starts_with("PYTHON")));
    }

    #[tokio::test]
    async fn only_the_python_start_path_refuses_a_missing_python_environment() {
        struct StaticHost(crate::unridden::Probe);
        impl crate::unridden::Host for StaticHost {
            fn probe<'a>(&'a self, _: &'a Path) -> crate::t3::BoxFut<'a, crate::unridden::Probe> {
                let p = self.0.clone();
                Box::pin(async move { p })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let manager = Arc::new(Manager::with(
            dir.path().to_path_buf(),
            crate::unridden_pins::Manifest::pinned(),
            Arc::new(StaticHost(crate::unridden::Probe { platform: "windows-x64".into(), ..Default::default() })),
        ));
        let launch = LaunchSpec {
            installed: Installed { flavor: Flavor::Cpu, ..spec(dir.path().join("m.gguf"), Vec::new()).installed },
            runtime: dir.path().join("runtime/r1"),
            uv: None,
            ..spec(dir.path().join("m.gguf"), Vec::new())
        };
        let python_cfg = UnriddenRunConfig { server: Some(UnriddenServer::Python), ..Default::default() };
        match manager.spawn_worker(&python_cfg, &launch).await {
            Spawned::Refused(why) => {
                assert_eq!(why, "the Sidepull runtime has no Python environment; reinstall Sidepull from Settings");
            }
            _ => panic!("expected refusal for missing Python environment"),
        }
        #[cfg(all(unix, feature = "unridden"))]
        {
            let linked_cfg = UnriddenRunConfig { server: Some(UnriddenServer::Linked), ..Default::default() };
            match manager.spawn_worker(&linked_cfg, &launch).await {
                Spawned::Refused(why) => {
                    assert!(
                        !why.contains("Python environment"),
                        "linked path must skip the Python gate and proceed to launch_probe: {why}"
                    );
                    assert!(why.contains("publishes no worker bundle for windows-x64"), "{why}");
                }
                _ => panic!("expected platform refusal after passing start gate"),
            }
        }
    }

    #[test]
    fn each_shard_is_passed_after_the_pinned_weights_and_never_with_batched() {
        let shards = vec![PathBuf::from("/srv/u/models/cd-engram.gguf_file"), PathBuf::from("/srv/u/models/ef-x.gguf")];
        let spec = spec(PathBuf::from("/srv/u/models/ab-pair.gguf"), shards);
        for device in
            [Device::Cpu, Device::Gpu { visible: "1".into(), label: "GPU 1".into(), compute: (8, 9) }, Device::Metal]
        {
            let (argv, _) = command_line(
                &spec,
                &launch_files(),
                &device,
                &UnriddenRunConfig::default(),
                Path::new("/s"),
                LaunchCommand::Python,
            );
            let shards: Vec<&str> = argv.windows(2).filter(|w| w[0] == "--shard").map(|w| w[1].as_str()).collect();
            assert_eq!(shards, ["/srv/u/models/cd-engram.gguf_file", "/srv/u/models/ef-x.gguf"], "{device:?}");
            let at = |flag: &str| argv.iter().position(|a| a == flag);
            assert!(at("--model-path") < at("--shard") && at("--model-sha256") < at("--shard"));
            assert_eq!(argv.windows(2).find(|w| w[0] == "--model-path").unwrap()[1], "/srv/u/models/ab-pair.gguf");
            assert!(!argv.iter().any(|a| a.contains("batched")), "Sidepull refuses --batched for sharded models");
        }
    }

    #[test]
    fn the_metal_worker_takes_auto_or_cpu_and_refuses_an_nvidia_gpu() {
        let archs = [(8, 9)];
        assert_eq!(pick_device(Flavor::Metal, "auto", None, &archs).unwrap(), Device::Metal);
        assert_eq!(pick_device(Flavor::Metal, "cpu", None, &archs).unwrap(), Device::Cpu);
        for nvidia in ["0", "GPU-bbbb-2222"] {
            let e = pick_device(Flavor::Metal, nvidia, Some(&gpus()), &archs).unwrap_err();
            assert!(e.contains("only Linux") && e.contains("\"auto\""), "{e}");
        }
        assert_eq!(Device::Metal.label(), "Apple GPU (Metal)");
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn the_workers_exit_is_seen_without_reaping_it() {
        for watched in [true, false] {
            let mut child =
                tokio::process::Command::new("sh").args(["-c", "sleep 0.3; exit 3"]).process_group(0).spawn().unwrap();
            let pid = child.id().unwrap();
            let leader = if watched { Leader::watch(&child) } else { Leader { fd: None } };
            assert_eq!(leader.fd.is_some(), watched, "the kernel tells inspan when the child exits");
            assert!(!leader_gone(pid));
            tokio::time::timeout(Duration::from_secs(10), leader.exited(&mut child)).await.unwrap();
            assert!(leader_gone(pid));
            // SAFETY: signal 0 only asks whether the pid still names a process; the unreaped child keeps it.
            assert_eq!(unsafe { libc::kill(pid as i32, 0) }, 0, "the child is not reaped, so its pid is not reused");
            assert_eq!(child.wait().await.unwrap().code(), Some(3));
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn a_process_left_in_the_workers_group_keeps_it_from_draining() {
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", "sleep 30 & exit 0"])
            .process_group(0)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let group = child.id().unwrap();
        let leader = Leader::watch(&child);
        tokio::time::timeout(Duration::from_secs(10), leader.exited(&mut child)).await.unwrap();
        assert!(group_has_others(group), "the background sleep is still in the group");
        assert!(tokio::time::timeout(Duration::from_secs(25), leader.drain(&child)).await.unwrap());
        assert!(!group_has_others(group), "the drain signalled the group until it was empty");
        child.wait().await.unwrap();
        // SAFETY: getpgrp takes nothing and can't fail.
        let mine = unsafe { libc::getpgrp() } as u32;
        assert_ne!(mine, group, "inspan's own group was never the worker's");
    }

    #[test]
    fn a_response_parses_with_a_length_or_chunks() {
        let plain = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}extra";
        assert_eq!(parse_response(plain).unwrap(), (200, b"{}".to_vec()));
        let chunked = b"HTTP/1.1 429 Too Many\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert_eq!(parse_response(chunked).unwrap(), (429, b"abcde".to_vec()));
        assert!(parse_response(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\n{}").is_err());
        assert!(parse_response(b"garbage").is_err());
    }

    fn limits() -> WorkerLimits {
        WorkerLimits { questions: 2, options: 3, score_levels: 3, context_tokens: 2048, request_bytes: 400 }
    }

    fn request_body(
        state: &Value,
        questions: BTreeMap<String, Query>,
        limits: &WorkerLimits,
        model: &str,
    ) -> Result<Vec<u8>, DecideError> {
        CompiledRubric::new(questions, limits, model)?.bind(state)
    }

    #[test]
    fn fixed_questions_compile_once_per_launch_and_bind_only_the_current_state() {
        let limits = WorkerLimits { options: 6, request_bytes: 4096, ..limits() };
        let cache = Rubrics::default();
        let get = |fixed| cache.get(fixed, &limits, API).unwrap();
        let activity = get(FixedRubric::Activity);
        let ask = get(FixedRubric::Ask);
        assert_eq!(ask.kinds.len(), 2);
        assert_eq!(activity.kinds.len(), 1);
        let first = json!("quoted \"note\"\n試験🦀");
        let second = json!("different note");
        let cold = activity.bind(&first).unwrap();
        for state in [&second, &first] {
            let warm = get(FixedRubric::Activity);
            assert!(std::ptr::eq(activity, warm));
            let body = warm.bind(state).unwrap();
            let sent: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(&sent["state"], state);
            assert_eq!(sent["model"], API);
            assert_eq!(warm.encode(state, true).unwrap(), serde_json::to_vec(state).unwrap());
            assert_eq!(
                body,
                serde_json::to_vec(&json!({"model": API, "state":state, "questions":crate::activity::questions()}))
                    .unwrap()
            );
            assert_eq!(sent["questions"], json!(crate::activity::questions()));
            assert_eq!(body == cold, state == &first);
        }
        assert!(std::ptr::eq(ask, get(FixedRubric::Ask)));
        assert!(!String::from_utf8_lossy(&activity.template).contains("quoted"));
        let next = Rubrics::default();
        assert!(next.get(FixedRubric::Activity, &WorkerLimits { options: 5, ..limits }, API).is_err());
    }

    #[test]
    fn the_wire_template_preserves_option_order_and_bounds_escaped_state() {
        let state = json!("\n".repeat(50));
        let limits = WorkerLimits { options: 6, request_bytes: 4096, ..limits() };
        let compile = |qs| CompiledRubric::new(qs, &limits, API).unwrap();
        let original = compile(crate::activity::questions());
        let mut changed = crate::activity::questions();
        let Query::Choice { criteria, .. } = changed.get_mut("activity").unwrap() else { panic!() };
        let testing = criteria.shift_remove("testing").unwrap();
        criteria.insert("testing".into(), testing);
        let reordered = compile(changed.clone());
        assert_ne!(original.template, reordered.template);
        let Query::Choice { instructions, .. } = changed.get_mut("activity").unwrap() else { panic!() };
        *instructions = Some(json!("changed"));
        assert_ne!(compile(changed).template, reordered.template);
        let exact = original.bind(&state).unwrap().len() as u64;
        for cap in [exact - 1, exact] {
            let limits = WorkerLimits { request_bytes: cap, ..limits };
            let template = CompiledRubric::new(crate::activity::questions(), &limits, API).unwrap();
            for state_only in [false, true] {
                assert_eq!(template.encode(&state, state_only).is_ok(), cap == exact);
            }
        }
    }

    #[test]
    fn a_request_the_model_cannot_take_is_refused_without_its_text() {
        let secret = "private question text";
        let choice = |n: usize| Query::Choice {
            instructions: Some(json!(secret)),
            criteria: (0..n).map(|i| (format!("o{i}"), json!(secret))).collect(),
        };
        let one = |q: Query| BTreeMap::from([("q".to_string(), q)]);
        for (state, questions, says) in [
            (json!(1), one(choice(2)), "state"),
            (json!(secret), BTreeMap::new(), "1 to 2 questions"),
            (json!(secret), (0..3).map(|i| (format!("q{i}"), choice(2))).collect(), "has 3"),
            (json!(secret), one(choice(4)), "2 to 3 options"),
            (json!(secret), one(Query::Score { instructions: None, criteria: vec![json!("a")] }), "2 to 3 levels"),
            (json!(secret), one(Query::Noul { instructions: None, yes: None, no: None }), "instructions or criteria"),
            (json!(secret.repeat(40)), one(choice(2)), "over the worker's limit"),
        ] {
            let e = request_body(&state, questions, &limits(), API).unwrap_err();
            assert_eq!(e.code(), "unsupported");
            assert!(e.to_string().contains(says), "{e}");
            assert!(!e.to_string().contains(secret), "{e}");
        }
        let ok = request_body(&json!("s"), one(choice(2)), &limits(), API).unwrap();
        let sent: Value = serde_json::from_slice(&ok).unwrap();
        assert_eq!(sent["model"], API);
        let other = request_body(&json!("s"), one(choice(2)), &limits(), "local-qwen4-unridden-v1").unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&other).unwrap()["model"], "local-qwen4-unridden-v1");
        assert_eq!(sent["questions"]["q"]["type"], "choice");
    }

    #[test]
    fn worker_errors_map_to_the_callers_fallbacks() {
        let w = "ab".repeat(32);
        let kinds = BTreeMap::from([("q".to_string(), "noul")]);
        let err = |status, code: &str| {
            answer(status, json!({ "error": { "code": code } }).to_string().as_bytes(), &w, API, &kinds)
        };
        assert_eq!(err(429, "busy").unwrap_err(), DecideError::Busy);
        assert_eq!(err(408, "timeout").unwrap_err(), DecideError::Timeout);
        assert_eq!(err(422, "unsupported_content").unwrap_err().code(), "unsupported");
        assert_eq!(err(413, "request_too_large").unwrap_err().code(), "unsupported");
        assert_eq!(err(529, "unavailable").unwrap_err().code(), "unavailable");
        let ok = |sha: &str| {
            json!({
                "model": API,
                "answers": { "q": { "type": "noul", "noul": 0.75 } },
                "usage": { "input_tokens": 12, "output_tokens": 0 },
                "diagnostics": { "q": { "model_sha256": sha } }
            })
            .to_string()
        };
        let a = answer(200, ok(&w).as_bytes(), &w, API, &kinds).unwrap();
        assert_eq!((a.input_tokens, &a.answers["q"]), (12, &Verdict::Noul { noul: 0.75 }));
        assert_eq!(a.model, API);
        let wrong = answer(200, ok(&"cd".repeat(32)).as_bytes(), &w, API, &kinds).unwrap_err();
        assert_eq!(wrong, DecideError::unavailable(WRONG_WEIGHTS));
        let other_kind = BTreeMap::from([("q".to_string(), "choice")]);
        assert!(
            answer(200, ok(&w).as_bytes(), &w, API, &other_kind).unwrap_err().to_string().contains("does not match")
        );
        let more = BTreeMap::from([("q".to_string(), "noul"), ("r".to_string(), "noul")]);
        assert!(answer(200, ok(&w).as_bytes(), &w, API, &more).unwrap_err().to_string().contains("does not match"));
        let qwen = "local-qwen4-unridden-v1";
        let e = answer(200, ok(&w).as_bytes(), &w, qwen, &kinds).unwrap_err().to_string();
        assert!(e.contains(&format!("answered as \"{API}\", not {qwen}")), "{e}");
        let e = err(404, "unknown_model").unwrap_err().to_string();
        assert!(e.contains(&format!("does not serve {API}")), "{e}");
        assert_eq!(err(529, "unavailable").unwrap_err(), DecideError::unavailable(BACKEND_DOWN));
    }

    #[test]
    fn the_model_list_must_offer_the_decision_primitives() {
        let list = |caps: Value| {
            json!({ "models": [{
                "id": API,
                "limits": { "protocol_choice_options": 255, "backend_options": 200, "score_levels": 10,
                            "context_tokens": 2048, "questions": 32, "request_bytes": 1048576, "concurrency": 1 },
                "capabilities": caps
            }]})
            .to_string()
        };
        let good = json!({ "primitives": ["choice", "score", "noul"], "generation": false });
        let limits = capabilities(list(good.clone()).as_bytes(), API).unwrap();
        assert_eq!((limits.options, limits.questions, limits.context_tokens), (200, 32, 2048));
        let no_score = json!({ "primitives": ["choice", "noul"], "generation": false });
        assert!(capabilities(list(no_score).as_bytes(), API).unwrap_err().contains("score"));
        let generative = json!({ "primitives": ["choice", "score", "noul"], "generation": true });
        assert!(capabilities(list(generative).as_bytes(), API).unwrap_err().contains("generates"));
        assert!(capabilities(br#"{"models":[]}"#, API).unwrap_err().contains(API));
        let qwen = "local-qwen4-unridden-v1";
        let e = capabilities(list(good).as_bytes(), qwen).unwrap_err();
        assert_eq!(e, format!("the worker does not serve {qwen}"), "another model's ID does not count");
    }

    #[test]
    fn only_launch_folder_names_are_claimed() {
        assert_eq!(launch_dir_pid("4242-7-0a1b2c3d"), Some(4242));
        for not_ours in ["4242-7-0a1b2c3", "4242--0a1b2c3d", "x-7-0a1b2c3d", "4242-7-0a1b2c3g", "worker.log", "4242"] {
            assert_eq!(launch_dir_pid(not_ours), None, "{not_ours}");
        }
    }

    #[test]
    fn a_cpu_start_is_refused_when_the_weights_cannot_fit_under_the_memory_limit() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("m.gguf");
        std::fs::File::create(&model).unwrap().set_len(2 << 30).unwrap();
        let single = spec(model.clone(), Vec::new());
        let gpu = Device::Gpu { visible: "1".into(), label: "GPU 1".into(), compute: (8, 9) };
        let why = memory_refusal(Some(1536 << 20), &single, &Device::Cpu, 2048).unwrap();
        assert!(why.contains("4 GiB") && why.contains("1.5 GiB") && why.contains("MemoryMax"), "{why}");
        assert_eq!(memory_refusal(Some(8 << 30), &single, &Device::Cpu, 2048), None);
        assert!(
            memory_refusal(Some(8 << 30), &single, &Device::Cpu, 131_072).is_some(),
            "a long context needs its own memory"
        );
        assert_eq!(memory_refusal(None, &single, &Device::Cpu, 2048), None);
        assert_eq!(memory_refusal(Some(1 << 20), &single, &gpu, 2048), None, "a GPU holds a single-file model");
    }

    #[test]
    fn shards_count_against_the_memory_limit_on_every_device() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("m.gguf");
        let shard = dir.path().join("engram.gguf_file");
        std::fs::File::create(&model).unwrap().set_len(2 << 30).unwrap();
        std::fs::File::create(&shard).unwrap().set_len(3 << 30).unwrap();
        let pair = spec(model, vec![shard.clone()]);
        let gpu = Device::Gpu { visible: "1".into(), label: "GPU 1".into(), compute: (8, 9) };
        let why = memory_refusal(Some(6 << 30), &pair, &Device::Cpu, 2048).unwrap();
        assert!(why.contains("the CPU worker needs about 7 GiB") && why.contains("run the worker on a GPU"), "{why}");
        assert_eq!(memory_refusal(Some(8 << 30), &pair, &Device::Cpu, 2048), None);
        let why = memory_refusal(Some(3 << 30), &pair, &gpu, 2048).unwrap();
        assert!(why.contains("shards") && why.contains("about 4 GiB") && why.contains("3.0 GiB limit"), "{why}");
        assert!(!why.contains("on a GPU"), "{why}");
        assert_eq!(
            memory_refusal(Some(5 << 30), &pair, &gpu, 131_072),
            None,
            "a GPU start keeps the context on the GPU"
        );
        assert!(memory_refusal(Some(3 << 30), &pair, &Device::Metal, 2048).is_some());
        assert_eq!(memory_refusal(None, &pair, &gpu, 2048), None, "no cgroup limit, nothing to refuse");
        std::fs::remove_file(&shard).unwrap();
        assert_eq!(memory_refusal(Some(1 << 20), &pair, &gpu, 2048), None, "a missing file is the launch's to report");
    }

    #[cfg(unix)]
    #[test]
    fn a_temporary_parent_is_trusted_only_when_no_other_user_can_rename_in_it_or_above_it() {
        use std::os::unix::fs::PermissionsExt;
        let private =
            || tempfile::Builder::new().permissions(std::fs::Permissions::from_mode(0o700)).tempdir_in("/tmp").unwrap();
        let parent = private();
        let root = parent.path().canonicalize().unwrap();
        assert!(safe_parent(&root));
        let open = root.join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!safe_parent(&open));
        let below = open.join("below");
        std::fs::create_dir(&below).unwrap();
        std::fs::set_permissions(&below, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!safe_parent(&below));
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o1777)).unwrap();
        assert!(safe_parent(&below));
        assert!(!safe_parent(Path::new("relative")));
        #[cfg(target_os = "macos")]
        {
            let acl =
                std::process::Command::new("chmod").args(["+a", "everyone allow delete_child"]).arg(&below).status();
            assert!(acl.unwrap().success());
            assert!(!safe_parent(&below), "an ACL can grant what the mode bits don't show");
            let inherit = std::process::Command::new("chmod")
                .args(["+a", "everyone allow list,search,add_file,add_subdirectory,directory_inherit"])
                .arg(&root)
                .status();
            assert!(inherit.unwrap().success());
            let made = LaunchDir::create(&root, "launch").unwrap();
            assert!(no_acl(&made.path), "a launch folder keeps no ACL it inherited");
            let other = private();
            let far = other.path().canonicalize().unwrap();
            let moved = launch_dir_in(&root, 1, std::slice::from_ref(&far)).unwrap();
            assert!(moved.path.starts_with(&far), "an ACL on the Sidepull folder moves the socket to a private one");
            let link = far.join("state");
            std::os::unix::fs::symlink(&root, &link).unwrap();
            let moved = launch_dir_in(&link, 2, std::slice::from_ref(&far)).unwrap();
            assert!(!moved.path.starts_with(&link), "an ACL behind a link to the Sidepull folder counts too");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_path_fits_the_shortest_limit_any_platform_sets() {
        // SAFETY: an all-zero sockaddr_un is valid; only its sun_path size is read.
        let addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        assert!(MAX_SOCKET_PATH < addr.sun_path.len(), "room for the NUL in this platform's sun_path");
        const { assert!(MAX_SOCKET_PATH < 104, "macOS allows 104 bytes with the NUL, and Linux 108") };
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_too_deep_for_a_socket_launches_under_a_short_temporary_folder() {
        let base = std::fs::canonicalize(tempfile::tempdir().unwrap().keep()).unwrap();
        let root = base.join("u".repeat(90));
        std::fs::create_dir_all(&root).unwrap();
        let deep = base.join("d".repeat(90));
        std::fs::create_dir_all(&deep).unwrap();
        let tmp = std::fs::canonicalize("/tmp").unwrap();
        let dir = launch_dir_in(&root, 1, &[deep.clone(), tmp.clone()]).unwrap();
        assert!(dir.path.starts_with(&tmp), "{}", dir.path.display());
        assert!(dir.path.join(SOCKET).as_os_str().len() <= MAX_SOCKET_PATH);
        dir.clear();
        let e = launch_dir_in(&root, 2, std::slice::from_ref(&deep)).err().unwrap();
        assert!(e.to_string().contains("are too long for one"), "{e}");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_reached_through_a_link_has_the_same_temporary_prefix() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("unridden");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, root.path().join("alias")).unwrap();
        let prefix = far_prefix(&real);
        assert_eq!(prefix, far_prefix(&root.path().join("alias")));
        assert_eq!(prefix.len(), FAR.len() + 25);
        assert_ne!(prefix, far_prefix(&root.path().join("other")));
    }

    #[test]
    fn an_oversized_request_is_refused_before_it_is_written() {
        let choice =
            Query::Choice { instructions: None, criteria: (0..2).map(|i| (format!("o{i}"), json!("c"))).collect() };
        let e = request_body(&json!("x".repeat(1 << 20)), BTreeMap::from([("q".to_string(), choice)]), &limits(), API)
            .unwrap_err();
        assert!(e.to_string().contains("over the worker's limit of 400 bytes"), "{e}");
        assert!(least_bytes(&json!({"ab": ["c", 1]})) <= serde_json::to_vec(&json!({"ab": ["c", 1]})).unwrap().len());
    }

    #[cfg(unix)]
    #[test]
    fn only_a_private_launch_folder_is_cleared() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(elsewhere.join(LOG), "keep").unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.path().join("4242-1-0a1b2c3d")).unwrap();
        clear_launch_dir(root.path(), "4242-1-0a1b2c3d");
        assert!(elsewhere.join(LOG).exists(), "a link is never followed");
        let open = root.path().join("4242-2-0a1b2c3d");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(open.join(LOG), "keep").unwrap();
        clear_launch_dir(root.path(), "4242-2-0a1b2c3d");
        assert!(open.join(LOG).exists(), "a folder others can open is not one inspan made");

        let parent = root.path().join("run");
        std::fs::create_dir(&parent).unwrap();
        let made = LaunchDir::create(&parent, "4242-3-0a1b2c3d").unwrap();
        made.open_log().unwrap();
        let moved = root.path().join("moved");
        std::fs::rename(&parent, &moved).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &parent).unwrap();
        std::fs::create_dir(elsewhere.join("4242-3-0a1b2c3d")).unwrap();
        std::fs::write(elsewhere.join("4242-3-0a1b2c3d").join(LOG), "keep").unwrap();
        made.clear();
        assert!(elsewhere.join("4242-3-0a1b2c3d").join(LOG).exists(), "cleanup follows the folder, not the path");
        assert!(!moved.join("4242-3-0a1b2c3d").exists(), "the folder inspan made is gone");
    }

    #[test]
    fn score_levels_are_capped_by_the_backend_labels() {
        let list = json!({ "models": [{
            "id": API,
            "limits": { "protocol_choice_options": 255, "backend_options": 4, "score_levels": 10,
                        "context_tokens": 2048, "questions": 32, "request_bytes": 1048576 },
            "capabilities": { "primitives": ["choice", "score", "noul"], "generation": false }
        }]});
        let limits = capabilities(list.to_string().as_bytes(), API).unwrap();
        assert_eq!((limits.options, limits.score_levels), (4, 4));
    }

    #[test]
    fn the_run_config_checks_each_field() {
        let parse = |v: Value| serde_json::from_value::<UnriddenRunConfig>(v);
        assert!(parse(json!({})).unwrap().is_default());
        assert_eq!(
            parse(json!({})).unwrap().effective_server(),
            if UnriddenServer::linked_available() { UnriddenServer::Linked } else { UnriddenServer::Python }
        );
        assert_eq!(parse(json!({ "server": "python" })).unwrap().effective_server(), UnriddenServer::Python);
        assert_eq!(
            parse(json!({ "server": "linked" })).unwrap().effective_server(),
            if UnriddenServer::linked_available() { UnriddenServer::Linked } else { UnriddenServer::Python }
        );
        for ok in ["auto", "cpu", "0", "12", "GPU-1a2b-3c"] {
            assert_eq!(parse(json!({ "device": ok })).unwrap().device, ok);
        }
        for bad in [
            json!({ "server": "native" }),
            json!({ "server": "" }),
            json!({ "server": null }),
            json!({ "server": true }),
            json!({ "device": "cuda:0" }),
            json!({ "device": "" }),
            json!({ "device": "MIG-9f" }),
            json!({ "launcher": [""] }),
            json!({ "timeoutSecs": 0 }),
            json!({ "startupTimeoutSecs": 5 }),
            json!({ "contextTokens": 100 }),
            json!({ "threads": 0 }),
            json!({ "gpu": true }),
        ] {
            assert!(parse(bad.clone()).is_err(), "{bad}");
        }
    }
}
