use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

use crate::config::Config;
use crate::t3::BoxFut;
use crate::unridden_pins::{
    Artifact, Flavor, GIB, HardwareCapabilities, LINUX_X64, MACOS_ARM64, Manifest, Model, Quant, host_platform,
};
use crate::unridden_run::{
    DEFAULT_CONTEXT, Gpu, LaunchSpec, Runtime, UnriddenRunConfig, UnriddenServer, clear_far_launch_dirs,
    clear_launch_dir, detach, launch_dir_pid, pick_device, worker_memory_refusal,
};

pub mod pair;

pub const LOCK_TRIES: u32 = 20;
const LOCK_PAUSE: std::time::Duration = std::time::Duration::from_millis(10);
const FOLDER: &str = "unridden";
const RECORD: &str = "install.json";
const RUNTIME: &str = "runtime";
const MODELS: &str = "models";
const DOWNLOADS: &str = "downloads";
const STAGING: &str = "staging";
const RUN: &str = "run";
const WORKER: &str = "worker";
const REJECTED: &str = "rejected";
const REPAIR: &str = "Choose Repair runtime in Settings to rebuild it and keep your models.";
const MIB: u64 = 1024 * 1024;
const ARCHIVE_ROOM: u64 = 3;
const PYTHON_ROOM: u64 = 512 * MIB;
const MEMORY_RESERVE: u64 = 8 * GIB;
const PROBE_DEADLINE: Duration = Duration::from_secs(10);
const CONNECT_DEADLINE: Duration = Duration::from_secs(30);
const READ_DEADLINE: Duration = Duration::from_secs(120);
const PROVISION_DEADLINE: Duration = Duration::from_secs(20 * 60);
const PASSED_ENV: &[&str] = &[
    "PATH",
    "TMPDIR",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
];

pub type Version = (u32, u32);

#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub platform: String,
    pub machine: String,
    pub glibc: Option<Version>,
    pub libgomp: Option<bool>,
    pub driver: Option<Version>,
    pub compute: Option<Version>,
    pub free: Option<u64>,
    pub macos: Option<Version>,
    pub memory: Option<u64>,
}

pub trait Host: Send + Sync {
    fn probe<'a>(&'a self, root: &'a Path) -> BoxFut<'a, Probe>;

    fn worker_memory_limit(&self) -> Option<u64> {
        crate::unridden_run::memory_limit()
    }

    /// The NVIDIA GPUs in the order nvidia-smi lists them, or `None` when nvidia-smi can't be run.
    fn gpus(&self) -> BoxFut<'_, Option<Vec<Gpu>>> {
        Box::pin(async { None })
    }
}

pub struct RealHost;

impl Host for RealHost {
    fn probe<'a>(&'a self, root: &'a Path) -> BoxFut<'a, Probe> {
        Box::pin(async move {
            let linux = cfg!(target_os = "linux");
            let glibc =
                if linux { output(&["getconf", "GNU_LIBC_VERSION"]).await.and_then(|o| glibc(&o)) } else { None };
            let libgomp = if linux { libgomp().await } else { None };
            let smi = if linux {
                output(&["nvidia-smi", "--query-gpu=driver_version,compute_cap", "--format=csv,noheader"]).await
            } else {
                None
            };
            let (driver, compute) = smi.as_deref().map(gpu).unwrap_or_default();
            Probe {
                platform: host_platform(),
                machine: machine(),
                glibc,
                libgomp,
                driver,
                compute,
                free: free_space(root),
                macos: macos_version(),
                memory: physical_memory(),
            }
        })
    }

    fn gpus(&self) -> BoxFut<'_, Option<Vec<Gpu>>> {
        Box::pin(async {
            if !cfg!(target_os = "linux") {
                return None;
            }
            let out = output(&["nvidia-smi", "--query-gpu=index,uuid,compute_cap,name", "--format=csv,noheader"]).await;
            out.map(|o| crate::unridden_run::parse_gpus(&o))
        })
    }
}

async fn output(argv: &[&str]) -> Option<String> {
    let run = tokio::process::Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(PROBE_DEADLINE, run).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn version_pair(text: &str) -> Option<Version> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts.next()?.trim().parse().ok()?;
    Some((major, minor))
}

fn glibc(out: &str) -> Option<Version> {
    version_pair(out.trim().strip_prefix("glibc")?)
}

fn gpu(out: &str) -> (Option<Version>, Option<Version>) {
    let mut fields = out.lines().next().unwrap_or("").split(',');
    let driver = fields.next().and_then(version_pair);
    (driver, fields.next().and_then(version_pair))
}

async fn libgomp() -> Option<bool> {
    for ldconfig in ["ldconfig", "/sbin/ldconfig", "/usr/sbin/ldconfig"] {
        if let Some(out) = output(&[ldconfig, "-p"]).await {
            return Some(x86_libgomp(&out));
        }
    }
    None
}

fn x86_libgomp(ldconfig: &str) -> bool {
    ldconfig.lines().any(|l| l.trim_start().starts_with("libgomp.so.1 ") && l.contains("x86-64"))
}

#[cfg(unix)]
pub(crate) fn machine() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most buf.len() bytes into a buffer we own.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    if rc == 0 { String::from_utf8_lossy(&buf[..end]).into_owned() } else { String::new() }
}

#[cfg(not(unix))]
pub(crate) fn machine() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// The space this user can still write on the disk that holds `root`. On macOS `statfs` reports it with 64-bit
/// counts, which `statvfs` truncates, and on APFS it is the container's free space without purgeable space.
#[cfg(target_os = "macos")]
fn free_space(root: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let at = root.ancestors().find(|p| p.exists())?;
    let path = std::ffi::CString::new(at.as_os_str().as_bytes()).ok()?;
    // SAFETY: an all-zero statfs is a valid value for statfs to fill in.
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: path is NUL-terminated and stat is a valid, owned statfs.
    let rc = unsafe { libc::statfs(path.as_ptr(), &mut stat) };
    (rc == 0).then(|| stat.f_bavail.saturating_mul(u64::from(stat.f_bsize)))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn free_space(root: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let at = root.ancestors().find(|p| p.exists())?;
    let path = std::ffi::CString::new(at.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: path is NUL-terminated and stat is a valid, owned statvfs.
    let rc = unsafe { libc::statvfs(path.as_ptr(), &mut stat) };
    #[allow(clippy::unnecessary_cast)]
    (rc == 0).then(|| stat.f_bavail as u64 * stat.f_frsize as u64)
}

#[cfg(not(unix))]
fn free_space(_: &Path) -> Option<u64> {
    None
}

#[cfg(target_os = "macos")]
fn sysctl(name: &std::ffi::CStr, buf: &mut [u8]) -> Option<usize> {
    let mut len = buf.len();
    // SAFETY: name is NUL-terminated, buf is writable for len bytes, and sysctlbyname writes at most len bytes.
    let rc = unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) };
    (rc == 0).then_some(len)
}

#[cfg(target_os = "macos")]
fn macos_version() -> Option<Version> {
    let mut buf = [0u8; 64];
    let len = sysctl(c"kern.osproductversion", &mut buf)?;
    let text = std::str::from_utf8(&buf[..len]).ok()?.trim_end_matches('\0');
    macos_release(text)
}

#[cfg(not(target_os = "macos"))]
fn macos_version() -> Option<Version> {
    None
}

/// A macOS release such as `14.6.1` or `26`, as its major and minor numbers.
#[cfg(any(target_os = "macos", test))]
fn macos_release(text: &str) -> Option<Version> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |m| m.parse().ok())?;
    Some((major, minor))
}

#[cfg(target_os = "macos")]
fn physical_memory() -> Option<u64> {
    let mut buf = [0u8; 8];
    (sysctl(c"hw.memsize", &mut buf)? == 8).then(|| u64::from_ne_bytes(buf))
}

#[cfg(target_os = "linux")]
fn physical_memory() -> Option<u64> {
    // SAFETY: sysconf only reads system configuration values.
    let (pages, size) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
    (pages > 0 && size > 0).then(|| (pages as u64).saturating_mul(size as u64))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn physical_memory() -> Option<u64> {
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum JobStage {
    Downloading,
    Verifying,
    Unpacking,
    Installing,
    Done,
    Failed,
    Cancelled,
}

impl JobStage {
    pub fn finished(self) -> bool {
        matches!(self, JobStage::Done | JobStage::Failed | JobStage::Cancelled)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenJob {
    pub id: String,
    pub model: String,
    pub quant: String,
    pub stage: JobStage,
    pub artifact: Option<String>,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenRuntime {
    pub version: String,
    pub flavor: Flavor,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenDownload {
    pub id: String,
    pub url: String,
    pub size: u64,
    pub license: String,
}

impl From<&Artifact> for UnriddenDownload {
    fn from(a: &Artifact) -> UnriddenDownload {
        UnriddenDownload { id: a.id.clone(), url: a.url.clone(), size: a.size, license: a.license.clone() }
    }
}

/// One quant of a model as Settings shows it. `refused` says why this machine can't install it: its device can't
/// run the quant, or the machine lacks the memory it needs. `runs` says whether the worker's device can run it, which
/// for the installed quant is the device of the installed worker, so a model whose quant doesn't run can't be made
/// active until a repair rebuilds the worker for this machine.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenQuant {
    pub id: String,
    pub name: String,
    pub file: String,
    pub shards: Vec<String>,
    pub size: u64,
    pub required: u64,
    pub license: String,
    pub source: String,
    pub sha256: String,
    pub memory: Option<u64>,
    pub refused: Option<String>,
    pub runs: bool,
    pub downloads: Vec<UnriddenDownload>,
    pub installed: bool,
}

/// A model as Settings shows it. The file fields describe `quant`: the installed quant, else the quant the record
/// names when this machine runs it, else the one inspan picks for this machine, `recommended`. An install without
/// `quant` takes the same quant, except that it replaces an installed quant this machine no longer runs. `quants`
/// lists every quant the model has.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenModel {
    pub id: String,
    pub name: String,
    pub quant: String,
    pub recommended: Option<String>,
    pub quants: Vec<UnriddenQuant>,
    pub file: String,
    pub shards: Vec<String>,
    pub size: u64,
    pub required: u64,
    pub license: String,
    pub source: String,
    pub sha256: String,
    pub hardware: String,
    pub memory: Option<u64>,
    pub refused: Option<String>,
    pub downloads: Vec<UnriddenDownload>,
    pub installed: bool,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnriddenStatus {
    pub machine: String,
    pub platform: String,
    pub supported: bool,
    pub refused: Option<String>,
    pub folder: String,
    pub version: String,
    pub flavor: Option<Flavor>,
    pub free: Option<u64>,
    pub memory: Option<u64>,
    pub runtime: Option<UnriddenRuntime>,
    pub active: Option<String>,
    pub models: Vec<UnriddenModel>,
    pub job: Option<UnriddenJob>,
    pub removable: bool,
    pub builds_runtime: bool,
    pub server: UnriddenServer,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct UnriddenModelBody {
    pub model: String,
}

/// An install request. Without `quant`, inspan keeps an installed quant this machine runs, or else picks one.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct UnriddenInstallBody {
    pub model: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub quant: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct UnriddenCancelBody {
    #[serde(default)]
    pub job: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub model: String,
    pub api_model: String,
    pub weights: String,
    pub version: String,
    pub flavor: Flavor,
}

#[derive(Debug)]
pub enum Refused {
    Busy,
    Unsupported(String),
    NoSpace(String),
    UnknownModel(String),
    UnknownQuant(String, String),
    NotInstalled(String),
    NotRunning(String),
    Failed(anyhow::Error),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Busy => write!(f, "a Sidepull install is already running; cancel it or wait for it to finish"),
            Refused::Unsupported(why) | Refused::NoSpace(why) => write!(f, "{why}"),
            Refused::UnknownModel(id) => write!(f, "{id:?} is not a model inspan can install"),
            Refused::UnknownQuant(model, quant) => write!(f, "{model} has no quant {quant:?}"),
            Refused::NotInstalled(id) => write!(f, "{id:?} is not installed"),
            Refused::NotRunning(id) => write!(f, "install {id} is no longer running, so nothing was cancelled"),
            Refused::Failed(e) => write!(f, "{e:#}"),
        }
    }
}

impl From<anyhow::Error> for Refused {
    fn from(e: anyhow::Error) -> Refused {
        Refused::Failed(e)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    runtime: Option<RuntimeRecord>,
    #[serde(deserialize_with = "unique_models")]
    models: BTreeMap<String, ModelRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retired: Vec<FileRecord>,
    active: Option<String>,
}

impl Record {
    fn prune_retired(&mut self) {
        self.retired.retain(|f| plain(&f.file) && !self.models.values().any(|m| m.names(&f.file)));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "StoredRuntime")]
struct RuntimeRecord {
    version: String,
    commit: String,
    flavor: Flavor,
    dir: String,
    server: UnriddenServer,
    #[serde(serialize_with = "empty_as_absent::serialize")]
    source: Option<String>,
    #[serde(serialize_with = "empty_as_absent::serialize")]
    uv: Option<String>,
    worker: String,
}

/// A runtime record as read. A record with no `server` comes from an older release: a Python runtime it installed,
/// or a linked one it rewrote, which keeps both digests empty.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRuntime {
    version: String,
    commit: String,
    flavor: Flavor,
    dir: String,
    server: Option<UnriddenServer>,
    #[serde(with = "empty_as_absent")]
    source: Option<String>,
    #[serde(with = "empty_as_absent")]
    uv: Option<String>,
    worker: String,
}

impl From<StoredRuntime> for RuntimeRecord {
    fn from(r: StoredRuntime) -> Self {
        let python_free = r.source.is_none() && r.uv.is_none();
        let server = r.server.unwrap_or(if python_free { UnriddenServer::Linked } else { UnriddenServer::Python });
        Self {
            version: r.version,
            commit: r.commit,
            flavor: r.flavor,
            dir: r.dir,
            server,
            source: r.source,
            uv: r.uv,
            worker: r.worker,
        }
    }
}

mod empty_as_absent {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(v.as_deref().unwrap_or(""))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        Ok(Some(String::deserialize(d)?).filter(|v| !v.is_empty()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileRecord {
    file: String,
    sha256: String,
    size: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    stamp: Option<String>,
}

/// A model's quant, its primary GGUF, then its shards. A record written before shards existed has none, and one
/// written before quants existed names none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quant: Option<String>,
    file: String,
    sha256: String,
    size: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    stamp: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shards: Vec<FileRecord>,
}

impl ModelRecord {
    fn files(&self) -> Vec<FileRecord> {
        let primary = FileRecord {
            file: self.file.clone(),
            sha256: self.sha256.clone(),
            size: self.size,
            stamp: self.stamp.clone(),
        };
        std::iter::once(primary).chain(self.shards.iter().cloned()).collect()
    }

    fn of(mut files: Vec<FileRecord>) -> ModelRecord {
        let FileRecord { file, sha256, size, stamp } = files.remove(0);
        ModelRecord { quant: None, file, sha256, size, stamp, shards: files }
    }

    /// The quant of `model` this record holds. A record written before quants holds the quant whose primary GGUF
    /// it names.
    fn quant<'a>(&self, model: &'a Model) -> Option<&'a Quant> {
        match &self.quant {
            Some(id) => model.quant(id),
            None => model.quants.iter().find(|q| q.artifact.sha256 == self.sha256),
        }
    }

    fn names(&self, file: &str) -> bool {
        self.file == file || self.shards.iter().any(|s| s.file == file)
    }

    /// Takes the stamp of a file inspan has just put in place, wherever this record names the same file and digest.
    fn restamp(&mut self, placed: &FileRecord) {
        if self.file == placed.file && self.sha256 == placed.sha256 {
            self.stamp = placed.stamp.clone();
        }
        for s in self.shards.iter_mut().filter(|s| s.file == placed.file && s.sha256 == placed.sha256) {
            s.stamp = placed.stamp.clone();
        }
    }
}

fn unique_models<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, ModelRecord>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, ModelRecord>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map of model ids")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((id, model)) = map.next_entry::<String, ModelRecord>()? {
                if out.insert(id.clone(), model).is_some() {
                    return Err(serde::de::Error::custom(format!("model {id} appears twice")));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Unique)
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && Path::new(name).components().count() == 1
}

/// One of a model's files an install still has to fetch, by the name it takes in the models folder. `leftover`
/// holds the stamp of a file of its pinned size already there, which the install may verify in place.
#[derive(Clone)]
struct Fetch {
    name: String,
    artifact: Artifact,
    leftover: Option<String>,
}

enum Destination {
    Vacant,
    ReplaceOwned,
    Verified(String),
}

#[derive(Clone)]
enum RuntimeArtifacts {
    Linked { worker: Artifact },
    Python(Box<(Artifact, Artifact, Artifact)>),
}

impl RuntimeArtifacts {
    fn artifacts(&self) -> Vec<Artifact> {
        match self {
            RuntimeArtifacts::Linked { worker } => vec![worker.clone()],
            RuntimeArtifacts::Python(all) => vec![all.0.clone(), all.1.clone(), all.2.clone()],
        }
    }

    fn server(&self) -> UnriddenServer {
        match self {
            RuntimeArtifacts::Linked { .. } => UnriddenServer::Linked,
            RuntimeArtifacts::Python(_) => UnriddenServer::Python,
        }
    }
}

#[derive(Clone)]
struct Plan {
    model: Model,
    quant: Quant,
    server: UnriddenServer,
    runtime: Option<(Flavor, RuntimeArtifacts)>,
    fetch_model: bool,
    fetch: Vec<Fetch>,
}

impl Plan {
    fn downloads(&self) -> Vec<Artifact> {
        let mut all: Vec<Artifact> = self.runtime.iter().flat_map(|(_, a)| a.artifacts()).collect();
        all.extend(self.fetch.iter().map(|f| f.artifact.clone()));
        all
    }

    fn leftover(&self) -> bool {
        self.fetch.iter().any(|f| f.leftover.is_some())
    }
}

struct Job {
    view: Mutex<UnriddenJob>,
    cancel: watch::Sender<bool>,
    finished: watch::Sender<bool>,
}

impl Job {
    fn quiet() -> Job {
        Job::with(String::new(), "", "", JobStage::Verifying, 0)
    }

    fn install(model: &str, quant: &str, total: u64) -> Job {
        Job::with(crate::board::random_id(), model, quant, JobStage::Downloading, total)
    }

    fn with(id: String, model: &str, quant: &str, stage: JobStage, total: u64) -> Job {
        Job {
            view: Mutex::new(UnriddenJob {
                id,
                model: model.into(),
                quant: quant.into(),
                stage,
                artifact: None,
                done: 0,
                total,
                error: None,
                note: None,
            }),
            cancel: watch::channel(false).0,
            finished: watch::channel(false).0,
        }
    }

    fn view(&self) -> UnriddenJob {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn update(&self, f: impl FnOnce(&mut UnriddenJob)) {
        f(&mut self.view.lock().unwrap_or_else(|e| e.into_inner()));
    }

    fn running(&self) -> bool {
        !self.view().stage.finished()
    }

    fn cancelled(&self) -> bool {
        *self.cancel.borrow()
    }

    async fn until_cancelled(&self) {
        let mut rx = self.cancel.subscribe();
        let _ = rx.wait_for(|c| *c).await;
    }
}

enum Stop {
    Cancelled,
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for Stop {
    fn from(e: anyhow::Error) -> Stop {
        Stop::Failed(e)
    }
}

pub struct Manager {
    root: PathBuf,
    manifest: Manifest,
    host: Arc<dyn Host>,
    client: reqwest::Client,
    job: Mutex<Option<Arc<Job>>>,
    record_lock: tokio::sync::Mutex<()>,
    runtime: Runtime,
    config: Option<watch::Receiver<Arc<Config>>>,
    catch_up: pair::skipped::CatchUp,
    pub(crate) drain: Option<Arc<crate::drain::Drain>>,
}

impl Manager {
    pub fn new(root: PathBuf) -> Manager {
        Manager::with(root, Manifest::pinned(), Arc::new(RealHost))
    }

    pub fn with(root: PathBuf, manifest: Manifest, host: Arc<dyn Host>) -> Manager {
        let root = std::path::absolute(&root).unwrap_or(root);
        Manager {
            root,
            manifest,
            host,
            client: client(),
            job: Mutex::new(None),
            record_lock: Default::default(),
            runtime: Runtime::default(),
            config: None,
            catch_up: Default::default(),
            drain: None,
        }
    }

    /// Reads `decisions.unridden.device` from `config` from now on, so the quants it offers follow the device the
    /// worker runs on. Unbound, it assumes `auto`.
    pub fn bound(mut self, config: watch::Receiver<Arc<Config>>) -> Manager {
        self.config = Some(config);
        self
    }

    pub(crate) fn live_config(&self) -> Option<watch::Ref<'_, Arc<Config>>> {
        self.config.as_ref().map(|c| c.borrow())
    }

    pub(crate) fn render_day(&self) -> jiff::civil::Date {
        crate::unridden_run::render_day(|| self.launch_spec().map(|spec| spec.runtime.join("worker")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    pub(crate) fn worker_memory_limit(&self) -> Option<u64> {
        self.host.worker_memory_limit()
    }

    pub(crate) fn worker_config(&self) -> UnriddenRunConfig {
        self.live_config().map(|c| c.decisions.unridden.clone()).unwrap_or_default()
    }

    pub(crate) fn effective_server(&self) -> UnriddenServer {
        self.worker_config().effective_server()
    }

    pub(crate) async fn gpus(&self) -> Option<Vec<Gpu>> {
        self.host.gpus().await
    }

    pub(crate) fn cuda_archs(&self, server: UnriddenServer) -> &[(u32, u32)] {
        &self.manifest.runtime(server).cuda_archs
    }

    pub(crate) fn required_version(&self, server: UnriddenServer) -> &str {
        &self.manifest.runtime(server).version
    }

    pub(crate) fn needs_repair(&self, server: UnriddenServer) -> bool {
        let record = self.read_record();
        record.runtime.is_some() && !record.models.is_empty() && self.runtime_ready_for(&record, server).is_none()
    }

    fn current(&self) -> Option<Arc<Job>> {
        self.job.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn busy(&self) -> bool {
        self.current().is_some_and(|j| j.running())
    }

    fn record_path(&self) -> PathBuf {
        self.root.join(RECORD)
    }

    fn load_record(&self) -> Result<Record> {
        let path = self.record_path();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Record::default()),
            Err(e) => return Err(anyhow::Error::from(e).context(format!("reading {}", path.display()))),
        };
        let damaged =
            || format!("{} is damaged, so inspan changes nothing until it is fixed or removed", path.display());
        let rec = serde_json::from_slice::<Record>(&bytes).with_context(damaged)?;
        let value = serde_json::from_slice::<serde_json::Value>(&bytes).with_context(damaged)?;
        if !["runtime", "models", "active"].iter().all(|k| value.get(k).is_some()) {
            return Err(anyhow!(damaged()));
        }
        if rec.runtime.as_ref().is_some_and(|r| {
            !plain(&r.dir)
                || !runtime_name(&r.dir)
                || (r.server == UnriddenServer::Python && (r.source.is_none() || r.uv.is_none()))
        }) {
            return Err(anyhow!(damaged()));
        }
        Ok(sanitized(rec))
    }

    pub(crate) fn recorded_version(&self) -> Option<crate::release::Version> {
        let record = self.read_record().runtime?;
        let version = crate::release::Version::parse(&record.version)?;
        (version.pre.is_none() && worker_runs(&self.runtime_dir(&record.dir))).then_some(version)
    }

    fn read_record(&self) -> Record {
        self.load_record().unwrap_or_default()
    }

    /// The lease a running worker holds on this folder, so a second inspan service on the same folder neither starts
    /// another worker nor removes files one is using. `None` when someone holds it.
    pub(crate) fn worker_lease(&self) -> Result<Option<std::fs::File>> {
        std::fs::create_dir_all(&self.root).with_context(|| format!("creating {}", self.root.display()))?;
        let file = crate::steps::open_lock_beside(&self.root.join(WORKER))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(anyhow::Error::from(e).context("locking the Sidepull worker")),
        }
    }

    /// [`Manager::worker_lease`], tried a few times over a moment, since a process that inspan is just starting
    /// holds a copy of every descriptor until it runs its program.
    pub(crate) async fn take_worker_lease(&self) -> Result<Option<std::fs::File>> {
        for _ in 1..LOCK_TRIES {
            if let Some(lease) = self.worker_lease()? {
                return Ok(Some(lease));
            }
            tokio::time::sleep(LOCK_PAUSE).await;
        }
        self.worker_lease()
    }

    async fn try_lock(&self) -> Result<Option<FolderLock>> {
        std::fs::create_dir_all(&self.root).with_context(|| format!("creating {}", self.root.display()))?;
        let file = crate::steps::open_lock_beside(&self.record_path())?;
        for _ in 0..LOCK_TRIES {
            match file.try_lock() {
                Ok(()) => return Ok(Some(FolderLock(file))),
                Err(std::fs::TryLockError::WouldBlock) => tokio::time::sleep(LOCK_PAUSE).await,
                Err(std::fs::TryLockError::Error(e)) => {
                    return Err(anyhow::Error::from(e).context("locking the Sidepull folder"));
                }
            }
        }
        Ok(None)
    }

    fn flavor(&self, probe: &Probe, server: UnriddenServer) -> Flavor {
        if probe.platform == MACOS_ARM64 {
            return Flavor::Metal;
        }
        match probe.compute {
            Some(cc) if self.cuda_archs(server).contains(&cc) => Flavor::for_driver(probe.driver),
            _ => Flavor::Cpu,
        }
    }

    fn pinned_worker(&self, probe: &Probe, server: UnriddenServer) -> Option<&Artifact> {
        self.manifest.runtime(server).worker(&probe.platform, self.flavor(probe, server))
    }

    async fn install_capabilities(
        &self,
        probe: &mut Probe,
        device: &str,
        installed: Option<Flavor>,
        server: UnriddenServer,
    ) -> Result<HardwareCapabilities, String> {
        if probe.platform == LINUX_X64 && device != "cpu" {
            let flavor = Flavor::for_driver(probe.driver);
            if flavor == Flavor::Cpu
                && device != "auto"
                && let Some(cuda @ (Flavor::Cuda12 | Flavor::Cuda13)) = installed
            {
                self.capabilities(cuda, device, server).await?;
                return Err(format!(
                    "decisions.unridden.device is {device:?}, but inspan could not confirm a compatible NVIDIA driver"
                ));
            }
            let caps = match self.capabilities(flavor, device, server).await {
                Ok(caps) => caps,
                Err(_) if device == "auto" => HardwareCapabilities::cpu(),
                Err(why) => return Err(why),
            };
            probe.compute = caps.cuda_compute;
            return Ok(caps);
        }
        if device == "cpu" && installed.is_none() && self.pinned_worker(probe, server).is_none() {
            probe.compute = None;
        }
        self.capabilities(self.flavor(probe, server), device, server).await
    }

    /// What the device a worker of `flavor` would run on can do, picked the way a launch picks it: under the CUDA
    /// worker, the GPU `device` names, or for `auto` the first one nvidia-smi lists, when the worker was built for
    /// it; under the Metal worker, the Apple GPU; otherwise the CPU.
    async fn capabilities(
        &self,
        flavor: Flavor,
        device: &str,
        server: UnriddenServer,
    ) -> Result<HardwareCapabilities, String> {
        let gpus = match flavor {
            Flavor::Cuda12 | Flavor::Cuda13 => self.host.gpus().await,
            _ => None,
        };
        pick_device(flavor, device, gpus.as_deref(), self.cuda_archs(server)).map(|d| d.capabilities())
    }

    pub(crate) fn check_worker_driver(
        caps: HardwareCapabilities,
        installed: Option<Flavor>,
        driver: Option<Version>,
    ) -> Result<HardwareCapabilities, String> {
        match (caps.cuda_compute, installed, Flavor::for_driver(driver)) {
            (Some(_), Some(Flavor::Cuda13), Flavor::Cuda12) => Err(
                "The installed CUDA 13 worker needs a newer NVIDIA driver. Use Repair runtime in Settings to install \
                 the CUDA 12 worker."
                    .into(),
            ),
            (Some(_), Some(Flavor::Cuda12 | Flavor::Cuda13), Flavor::Cpu) => {
                Err("Inspan could not confirm a compatible NVIDIA driver for the installed CUDA worker.".into())
            }
            _ => Ok(caps),
        }
    }

    async fn live_capabilities(
        &self,
        rec: &Record,
        device: &str,
        server: UnriddenServer,
    ) -> Result<HardwareCapabilities, String> {
        let installed = self.runtime_ready_for(rec, server).map(|rt| rt.flavor);
        if let Some(flavor) = installed
            && (device == "cpu" || !matches!(flavor, Flavor::Cuda12 | Flavor::Cuda13))
        {
            return self.capabilities(flavor, device, server).await;
        }
        let mut probe = self.host.probe(&self.root).await;
        let caps = match installed {
            Some(flavor) if device == "auto" => self.capabilities(flavor, device, server).await?,
            _ => self.install_capabilities(&mut probe, device, installed, server).await?,
        };
        Self::check_worker_driver(caps, installed, probe.driver)
    }

    fn write_record(&self, rec: &Record) -> Result<()> {
        self.write_record_on(rec, None).map(|_| ())
    }

    /// Hold the live configuration across the rename so a reload cannot invalidate the checks before publication.
    fn write_record_on(&self, rec: &Record, checked: Option<&UnriddenRunConfig>) -> Result<Option<&'static str>> {
        std::fs::create_dir_all(&self.root).with_context(|| format!("creating {}", self.root.display()))?;
        let staged = self.root.join(format!("{RECORD}.{}", std::process::id()));
        let bytes = serde_json::to_vec_pretty(rec)?;
        let written = std::fs::File::create(&staged)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes).and_then(|()| f.sync_all()))
            .and_then(|()| {
                let config = self.live_config();
                if let (Some(before), Some(current)) = (checked, &config) {
                    if before.device != current.decisions.unridden.device
                        || before.context_tokens != current.decisions.unridden.context_tokens
                    {
                        return Ok(Some("decisions.unridden.device changed or the context size changed"));
                    }
                    if before.effective_server() != current.decisions.unridden.effective_server() {
                        return Ok(Some("decisions.unridden.server changed"));
                    }
                }
                std::fs::rename(&staged, self.record_path()).map(|()| None)
            });
        if !matches!(written, Ok(None)) {
            let _ = std::fs::remove_file(&staged);
        }
        written.with_context(|| format!("writing {}", self.record_path().display()))
    }

    fn runtime_dir(&self, name: &str) -> PathBuf {
        self.root.join(RUNTIME).join(name)
    }

    fn model_path(&self, file: &str) -> PathBuf {
        self.root.join(MODELS).join(file)
    }

    /// Whether `rt` was built from the pins `server` runs on. Both servers share a runtime only while their pins name
    /// the same Sidepull release.
    fn pinned_for(&self, rt: &RuntimeRecord, server: UnriddenServer) -> bool {
        let pins = self.manifest.runtime(server);
        rt.version == pins.version
            && rt.commit == pins.commit
            && (server == UnriddenServer::Linked || rt.server == server)
    }

    fn runtime_ready_for(&self, rec: &Record, server: UnriddenServer) -> Option<RuntimeRecord> {
        let rt = rec.runtime.clone()?;
        let dir = self.runtime_dir(&rt.dir);
        let ready = match server {
            UnriddenServer::Linked => worker_runs(&dir),
            UnriddenServer::Python => {
                rt.source.as_deref() == Some(self.manifest.python.source.sha256.as_str())
                    && worker_files(&dir, Path::is_file)
                    && PYTHON_FILES.iter().all(|f| dir.join(f).is_file())
            }
        };
        (ready && self.pinned_for(&rt, server) && !dir.join(REJECTED).exists()).then_some(rt)
    }

    /// Why the runtime the installed models share failed its file check, until an install replaces it.
    pub(crate) fn rejection(&self) -> Option<String> {
        let rec = self.read_record();
        let marker = self.runtime_dir(&rec.runtime?.dir).join(REJECTED);
        (!rec.models.is_empty() && marker.exists()).then(|| {
            let why = std::fs::read_to_string(marker).ok().filter(|why| !why.is_empty());
            why.unwrap_or_else(|| format!("the worker failed its file check. {REPAIR}"))
        })
    }

    /// What `server` needs on `platform` that no pin names.
    fn missing(&self, platform: &str, server: UnriddenServer) -> Option<String> {
        let pins = self.manifest.runtime(server);
        if !pins.publishes(platform) {
            return Some(format!("Sidepull {} publishes no worker bundle for {platform}", pins.version));
        }
        (server == UnriddenServer::Python && self.manifest.python.uv(platform).is_none())
            .then(|| format!("inspan pins no uv for {platform}, which Sidepull {}'s Python server needs", pins.version))
    }

    fn file_ready(&self, f: &FileRecord) -> bool {
        let path = self.model_path(&f.file);
        std::fs::symlink_metadata(&path).is_ok_and(|md| md.is_file() && md.len() == f.size)
            && f.stamp.is_some()
            && stamp(&path) == f.stamp
    }

    /// The quant of `model` the record holds, while each of its files is still the pinned file inspan wrote.
    fn ready_quant<'a>(&self, rec: &Record, model: &'a Model) -> Option<&'a Quant> {
        let m = rec.models.get(&model.id)?;
        let quant = m.quant(model)?;
        let files = m.files();
        let ready = files.len() == quant.shards.len() + 1
            && files.iter().zip(quant.files()).all(|(f, (_, a))| f.sha256 == a.sha256 && self.file_ready(f));
        ready.then_some(quant)
    }

    fn model_ready(&self, rec: &Record, model: &Model) -> bool {
        self.ready_quant(rec, model).is_some()
    }

    /// A file some model's record names that holds `a` and is still the file inspan wrote, so another install can
    /// share it instead of fetching it again.
    fn kept(&self, rec: &Record, a: &Artifact) -> Option<FileRecord> {
        rec.models.values().flat_map(ModelRecord::files).find(|f| f.sha256 == a.sha256 && self.file_ready(f))
    }

    /// Whether any model's record names the file `file`.
    fn named(rec: &Record, file: &str) -> bool {
        rec.models.values().any(|m| m.names(file))
    }

    pub fn installed(&self) -> Option<Installed> {
        self.launch_spec().map(|s| s.installed)
    }

    pub(crate) fn launch_spec(&self) -> Option<LaunchSpec> {
        self.launch_spec_for(self.effective_server())
    }

    pub(crate) fn launch_spec_for(&self, server: UnriddenServer) -> Option<LaunchSpec> {
        let rec = self.read_record();
        let rt = self.runtime_ready_for(&rec, server)?;
        let active = rec.active.as_deref()?;
        let model = self.manifest.model(active)?;
        let quant = self.ready_quant(&rec, model)?;
        let recorded = rec.models.get(active)?;
        Some(LaunchSpec {
            installed: Installed {
                model: model.id.clone(),
                api_model: model.api_model.clone(),
                weights: quant.artifact.sha256.clone(),
                version: rt.version,
                flavor: rt.flavor,
            },
            quant: label(model, quant),
            requires: quant.requires,
            runtime: self.runtime_dir(&rt.dir),
            model_path: self.model_path(&recorded.file),
            shard_paths: recorded.shards.iter().map(|s| self.model_path(&s.file)).collect(),
            uv: rt.uv,
            worker: rt.worker,
            server,
        })
    }

    pub(crate) async fn launch_probe(&self, spec: &LaunchSpec, server: UnriddenServer) -> Result<Probe, String> {
        let probe = self.host.probe(&self.root).await;
        let platform = probe.platform.as_str();
        if let Some((_, why)) = self.manifest.refused.iter().find(|(p, _)| *p == platform) {
            return Err(why.clone());
        }
        if let Some(missing) = self.missing(platform, server) {
            return Err(format!(
                "{missing}, so the installed runtime can't run on this machine, and no hosted model is used in its place"
            ));
        }
        let worker_matches = self
            .manifest
            .runtime(server)
            .workers
            .iter()
            .any(|w| w.platform == platform && w.artifact.sha256 == spec.worker);
        let uv_matches = match server {
            UnriddenServer::Linked => true,
            UnriddenServer::Python => {
                self.manifest.python.uv(platform).is_some_and(|uv| spec.uv.as_deref() == Some(uv.sha256.as_str()))
            }
        };
        if !(uv_matches && worker_matches) {
            return Err(format!(
                "the installed Sidepull runtime was not built for {platform}; use Repair runtime in Settings to \
                 rebuild it for this machine"
            ));
        }
        Ok(probe)
    }

    async fn refusal(&self, probe: &Probe, device: &str, server: UnriddenServer) -> Option<String> {
        if let Some((_, why)) = self.manifest.refused.iter().find(|(p, _)| *p == probe.platform) {
            return Some(why.clone());
        }
        let why = self.unsupported(probe, server)?;
        Some(self.or_other_server(why, probe, device, server).await)
    }

    /// Why no install can build a runtime for `server`: none is `installed`, and its release has no worker of the
    /// flavor the selected device needs.
    async fn no_worker(
        &self,
        installed: Option<Flavor>,
        probe: &Probe,
        device: &str,
        server: UnriddenServer,
    ) -> Option<String> {
        if installed.is_some() || self.pinned_worker(probe, server).is_some() {
            return None;
        }
        let why = format!(
            "Sidepull {} publishes no {} worker for {}. Nothing was downloaded.",
            self.manifest.runtime(server).version,
            self.flavor(probe, server).as_str(),
            probe.platform
        );
        Some(self.or_other_server(why, probe, device, server).await)
    }

    /// Adds the next step to `why` when the other server of this build runs on this machine's selected device.
    async fn or_other_server(&self, why: String, probe: &Probe, device: &str, server: UnriddenServer) -> String {
        let other = server.other();
        let mut probe = probe.clone();
        let runs = other.effective() == other
            && self.unsupported(&probe, other).is_none()
            && self.install_capabilities(&mut probe, device, None, other).await.is_ok()
            && self.pinned_worker(&probe, other).is_some();
        if !runs {
            return why;
        }
        format!(
            "{}. The {} server runs here on Sidepull {}. Set decisions.unridden.server to \"{}\" to use it.",
            why.trim_end_matches('.'),
            other.name(),
            self.manifest.runtime(other).version,
            other.as_str()
        )
    }

    fn unsupported(&self, probe: &Probe, server: UnriddenServer) -> Option<String> {
        if let Some(missing) = self.missing(&probe.platform, server) {
            return Some(format!(
                "{missing}, so inspan cannot install local board decisions on this machine. Nothing was downloaded, \
                 and no hosted model is used in its place."
            ));
        }
        let pins = self.manifest.runtime(server);
        if probe.platform.starts_with("macos-") {
            return pins.macos.and_then(|need| match probe.macos {
                Some(have) if have >= need => None,
                Some(have) => Some(format!(
                    "the Sidepull Metal worker needs macOS {}.{} or newer, and this Mac runs {}.{}. Update macOS, \
                     then reopen Settings. Nothing was downloaded.",
                    need.0, need.1, have.0, have.1
                )),
                None => Some(format!(
                    "the Sidepull Metal worker needs macOS {}.{} or newer, and inspan could not read this Mac's \
                     macOS version. Nothing was downloaded.",
                    need.0, need.1
                )),
            });
        }
        if let Some(need) = pins.glibc {
            match probe.glibc {
                Some(have) if have >= need => {}
                Some(have) => {
                    return Some(format!(
                        "the Sidepull worker needs glibc {}.{} or newer, and this machine has {}.{}. Nothing was \
                         downloaded.",
                        need.0, need.1, have.0, have.1
                    ));
                }
                None => {
                    return Some(format!(
                        "the Sidepull worker needs glibc {}.{} or newer, and `getconf GNU_LIBC_VERSION` could not \
                         confirm this machine has it (a musl-based Linux can't run the worker). Nothing was downloaded.",
                        need.0, need.1
                    ));
                }
            }
        }
        match probe.libgomp {
            Some(true) => None,
            Some(false) => Some(
                "the Sidepull worker needs OpenMP's libgomp.so.1 (the libgomp1 package on Debian and Ubuntu, libgomp \
                 on Fedora), which this machine does not have. Nothing was downloaded."
                    .into(),
            ),
            None => Some(
                "the Sidepull worker needs OpenMP's libgomp.so.1, and `ldconfig -p` could not confirm this machine \
                 has it. Nothing was downloaded."
                    .into(),
            ),
        }
    }

    /// Why the device the worker would run on can't run `quant` of `model`, and which quant runs there instead.
    fn hardware_refusal(model: &Model, quant: &Quant, caps: HardwareCapabilities) -> Option<String> {
        (!caps.meets(quant.requires)).then(|| {
            let instead = model
                .pick(caps)
                .map_or_else(|| format!("No quant of {} runs here.", model.name), |q| format!("{} runs here.", q.name));
            format!(
                "{} needs {}, and the worker here runs on {}. {instead}",
                label(model, quant),
                quant.requires.describe(),
                caps.describe()
            )
        })
    }

    /// Why `quant` of `model` won't fit this machine's memory, where its need is known: the memory to leave free for
    /// it, plus [`MEMORY_RESERVE`] for the operating system and the user's own apps, must not pass the machine's
    /// physical memory. A quant with no known need on this platform fits.
    fn memory_refusal(
        &self,
        model: &Model,
        quant: &Quant,
        probe: &Probe,
        caps: HardwareCapabilities,
    ) -> Option<String> {
        let need = quant.memory(&probe.platform)?;
        let gib = |n: u64| n.div_ceil(GIB);
        let fits = |q: &Quant| {
            q.memory(&probe.platform)
                .is_none_or(|n| probe.memory.is_some_and(|have| n.saturating_add(MEMORY_RESERVE) <= have))
        };
        let Some(have) = probe.memory else {
            return Some(format!(
                "{} needs about {} GiB of memory left free, and inspan could not read this machine's memory size. \
                 Nothing was downloaded.",
                label(model, quant),
                gib(need)
            ));
        };
        if need.saturating_add(MEMORY_RESERVE) <= have {
            return None;
        }
        let instead = self
            .manifest
            .models
            .iter()
            .filter(|m| m.id != model.id)
            .flat_map(|m| m.quants.iter().map(move |q| (m, q)))
            .filter(|(_, q)| caps.meets(q.requires) && fits(q))
            .min_by_key(|(_, q)| q.memory(&probe.platform))
            .map_or_else(
                || "Neither local model fits this machine; pick Hosted or Off.".to_string(),
                |(m, _)| format!("Install {} instead.", m.name),
            );
        let while_ = if probe.platform == MACOS_ARM64 {
            "while it runs on the GPU"
        } else {
            "for the shard files the worker keeps in host memory"
        };
        Some(format!(
            "{} needs about {} GiB of memory left free {while_}, and inspan keeps {} GiB more for the system and \
             your apps, so it needs a machine with at least {} GiB of memory. This machine has {} GiB. {instead} \
             Nothing was downloaded.",
            label(model, quant),
            gib(need),
            gib(MEMORY_RESERVE),
            gib(need + MEMORY_RESERVE),
            have / GIB
        ))
    }

    /// The runtime an install must build first: none while the recorded one is current and pinned for this
    /// machine's worker flavor.
    fn runtime_plan(&self, rec: &Record, probe: &Probe, server: UnriddenServer) -> Option<(Flavor, RuntimeArtifacts)> {
        let flavor = self.flavor(probe, server);
        let worker = self.manifest.runtime(server).worker(&probe.platform, flavor)?;
        let ready = self.runtime_ready_for(rec, server).filter(|rt| rt.flavor == flavor && rt.worker == worker.sha256);
        match server {
            UnriddenServer::Linked => {
                ready.is_none().then(|| (flavor, RuntimeArtifacts::Linked { worker: worker.clone() }))
            }
            UnriddenServer::Python => {
                let python = &self.manifest.python;
                let uv = python.uv(&probe.platform)?;
                ready.is_none_or(|rt| rt.uv.as_deref() != Some(uv.sha256.as_str())).then(|| {
                    (flavor, RuntimeArtifacts::Python(Box::new((python.source.clone(), uv.clone(), worker.clone()))))
                })
            }
        }
    }

    fn plan(&self, rec: &Record, model: &Model, quant: &Quant, probe: &Probe, server: UnriddenServer) -> Plan {
        let runtime = self.runtime_plan(rec, probe, server);
        let fetch_model = self.ready_quant(rec, model).is_none_or(|q| q.id != quant.id);
        let fetch = if fetch_model {
            quant
                .files()
                .filter(|(_, a)| self.kept(rec, a).is_none())
                .map(|(file, a)| {
                    let name = disk_name(file, a);
                    let leftover = std::fs::symlink_metadata(self.model_path(&name))
                        .ok()
                        .filter(|m| m.is_file() && m.len() == a.size)
                        .and_then(|m| stamp_of(&m));
                    Fetch { name, artifact: a.clone(), leftover }
                })
                .collect()
        } else {
            Vec::new()
        };
        Plan { model: model.clone(), quant: quant.clone(), server, runtime, fetch_model, fetch }
    }

    fn cached(&self, a: &Artifact) -> bool {
        std::fs::metadata(self.root.join(DOWNLOADS).join(&a.sha256)).is_ok_and(|m| m.len() == a.size)
    }

    fn room(&self, plan: &Plan) -> u64 {
        let have = |a: &Artifact| {
            if self.cached(a) {
                return a.size;
            }
            let part = self.root.join(DOWNLOADS).join(format!("{}.part", a.sha256));
            std::fs::metadata(part).map(|m| m.len().min(a.size)).unwrap_or(0)
        };
        let runtime: u64 = plan
            .runtime
            .iter()
            .flat_map(|(_, all)| all.artifacts())
            .map(|a| a.size.saturating_mul(ARCHIVE_ROOM).saturating_sub(have(&a)))
            .sum();
        let python = match &plan.runtime {
            Some((_, RuntimeArtifacts::Python(_))) => PYTHON_ROOM,
            _ => 0,
        };
        let model: u64 = plan
            .fetch
            .iter()
            .filter(|f| f.leftover.is_none())
            .map(|f| f.artifact.size.saturating_sub(have(&f.artifact)))
            .sum();
        runtime + python + model
    }

    pub async fn status(&self) -> UnriddenStatus {
        let mut probe = self.host.probe(&self.root).await;
        let rec = self.read_record();
        let cfg = self.worker_config();
        let device = cfg.device.clone();
        let server = cfg.effective_server();
        let runtime = self.runtime_ready_for(&rec, server);
        let installed = runtime.as_ref().map(|rt| rt.flavor);
        let mut refused = self.refusal(&probe, &device, server).await;
        let selected = self.install_capabilities(&mut probe, &device, installed, server).await;
        let flavor = self.flavor(&probe, server);
        if refused.is_none()
            && let Err(why) = &selected
        {
            refused = Some(self.or_other_server(why.clone(), &probe, &device, server).await);
        }
        if refused.is_none() {
            refused = self.no_worker(installed, &probe, &device, server).await;
        }
        let caps = selected.ok();
        let live = match (caps, installed) {
            (Some(c), Some(Flavor::Cuda12 | Flavor::Cuda13)) if c.cuda_compute.is_some() => Some(c),
            (Some(_), Some(installed)) if installed != flavor => {
                self.capabilities(installed, &device, server).await.ok()
            }
            _ => caps,
        }
        .and_then(|c| Self::check_worker_driver(c, installed, probe.driver).ok());
        let quant_view = |m: &Model, q: &Quant, ready: Option<&Quant>| {
            let installed = ready.is_some_and(|r| r.id == q.id);
            let runs = if installed { live } else { caps }.is_some_and(|c| c.meets(q.requires));
            let too_big = caps
                .filter(|_| refused.is_none())
                .and_then(|c| Self::hardware_refusal(m, q, c).or_else(|| self.memory_refusal(m, q, &probe, c)));
            let plan = (refused.is_none() && too_big.is_none()).then(|| self.plan(&rec, m, q, &probe, server));
            UnriddenQuant {
                id: q.id.clone(),
                name: q.name.clone(),
                file: q.file.clone(),
                shards: q.shards.iter().map(|s| s.file.clone()).collect(),
                size: q.size(),
                required: plan.as_ref().map_or(0, |plan| self.room(plan)),
                downloads: plan
                    .iter()
                    .flat_map(|p| p.downloads())
                    .filter(|a| !self.cached(a))
                    .map(|a| UnriddenDownload::from(&a))
                    .collect(),
                license: q.artifact.license.clone(),
                source: q.artifact.url.clone(),
                sha256: q.artifact.sha256.clone(),
                memory: q.memory(&probe.platform),
                refused: too_big,
                runs,
                installed,
            }
        };
        let models = self
            .manifest
            .models
            .iter()
            .filter_map(|m| {
                let ready = self.ready_quant(&rec, m);
                let recorded = rec
                    .models
                    .get(&m.id)
                    .and_then(|r| r.quant(m))
                    .filter(|q| caps.is_some_and(|c| c.meets(q.requires)));
                let recommended = caps.and_then(|c| m.pick(c));
                let shown = ready.or(recorded).or(recommended).or(m.quants.first())?;
                let quants: Vec<UnriddenQuant> = m.quants.iter().map(|q| quant_view(m, q, ready)).collect();
                let view = quants.iter().find(|q| q.id == shown.id)?.clone();
                Some(UnriddenModel {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    quant: view.id,
                    recommended: recommended.map(|q| q.id.clone()),
                    file: view.file,
                    shards: view.shards,
                    size: view.size,
                    required: view.required,
                    downloads: view.downloads,
                    license: view.license,
                    source: view.source,
                    sha256: view.sha256,
                    hardware: m.hardware(&probe.platform).to_string(),
                    memory: view.memory,
                    refused: view.refused,
                    installed: ready.is_some(),
                    active: ready.is_some() && rec.active.as_deref() == Some(m.id.as_str()),
                    quants,
                })
            })
            .collect();
        let builds_runtime = refused.is_none() && self.runtime_plan(&rec, &probe, server).is_some();
        UnriddenStatus {
            machine: probe.machine.clone(),
            platform: probe.platform.clone(),
            supported: refused.is_none(),
            refused,
            folder: self.root.to_string_lossy().into_owned(),
            version: self.manifest.runtime(server).version.clone(),
            flavor: self.missing(&probe.platform, server).is_none().then_some(flavor),
            free: probe.free,
            memory: probe.memory,
            runtime: runtime.map(|rt| UnriddenRuntime { version: rt.version, flavor: rt.flavor }),
            active: rec.active.clone().filter(|a| self.manifest.model(a).is_some_and(|m| self.model_ready(&rec, m))),
            models,
            job: self.current().map(|j| j.view()),
            removable: self.removable(),
            builds_runtime,
            server,
        }
    }

    /// Whether removing Unridden may delete anything: a record, a file of a pinned model's size at its name, or a
    /// runtime, staging folder or download that inspan names, such as the partial downloads a failed install leaves.
    fn removable(&self) -> bool {
        let any = |dir: &str, ours: fn(&str) -> bool| managed(&self.root.join(dir), ours).is_ok_and(|n| !n.is_empty());
        let weights = !linked(&self.root.join(MODELS))
            && self.manifest.models.iter().flat_map(|m| &m.quants).flat_map(Quant::files).any(|(file, a)| {
                std::fs::symlink_metadata(self.model_path(&disk_name(file, a)))
                    .is_ok_and(|md| md.is_file() && md.len() == a.size)
            });
        self.record_path().exists()
            || weights
            || any(RUNTIME, runtime_name)
            || any(STAGING, job_id)
            || any(DOWNLOADS, download_name)
    }

    /// Installs `quant` of `model` and makes it active when no other installed model is. Without `quant`, it keeps
    /// the quant the record names when the worker's device runs it, repairing its files if need be, or else picks one
    /// for that device. It refuses a quant that device can't run before downloading anything.
    /// Without `reuse`, the plan builds a runtime even when the recorded one is ready.
    async fn checked_plan(
        &self,
        pin: &Model,
        asked: Option<Quant>,
        free: u64,
        reuse: bool,
    ) -> Result<(Plan, Record), Refused> {
        let cfg = self.worker_config();
        let server = cfg.effective_server();
        let mut probe = self.host.probe(&self.root).await;
        if let Some(why) = self.refusal(&probe, &cfg.device, server).await {
            return Err(Refused::Unsupported(why));
        }
        let Some(free) = probe.free.map(|now| now.min(free)) else {
            return Err(Refused::NoSpace(format!(
                "inspan could not read the free disk space in {}, so it downloaded nothing",
                self.root.display()
            )));
        };
        let rec = self.load_record()?;
        let usable = if reuse { rec.clone() } else { Record { runtime: None, ..rec.clone() } };
        let installed = self.runtime_ready_for(&usable, server).map(|rt| rt.flavor);
        let caps = match self.install_capabilities(&mut probe, &cfg.device, installed, server).await {
            Ok(caps) => caps,
            Err(why) => {
                let why = format!("{why}. Nothing was downloaded.");
                return Err(Refused::Unsupported(self.or_other_server(why, &probe, &cfg.device, server).await));
            }
        };
        if let Some(why) = self.no_worker(installed, &probe, &cfg.device, server).await {
            return Err(Refused::Unsupported(why));
        }
        let quant = match asked {
            Some(q) => q,
            None => {
                let kept = rec.models.get(&pin.id).and_then(|m| m.quant(pin)).filter(|q| caps.meets(q.requires));
                kept.or_else(|| pin.pick(caps)).cloned().ok_or_else(|| {
                    Refused::Unsupported(format!(
                        "no quant of {} runs on {} here. Nothing was downloaded.",
                        pin.name,
                        caps.describe()
                    ))
                })?
            }
        };
        if let Some(why) = Self::hardware_refusal(pin, &quant, caps) {
            return Err(Refused::Unsupported(format!("{why} Nothing was downloaded.")));
        }
        if let Some(why) = self.memory_refusal(pin, &quant, &probe, caps) {
            return Err(Refused::Unsupported(why));
        }
        for dir in [DOWNLOADS, RUNTIME, STAGING].map(|d| self.root.join(d)) {
            if linked(&dir) {
                return Err(Refused::Unsupported(format!(
                    "{} is a link. Only the models folder may be a link, so that removing Sidepull can find every \
                     file inspan wrote. Nothing was downloaded.",
                    dir.display()
                )));
            }
        }
        for dir in [MODELS, DOWNLOADS, RUNTIME, STAGING].map(|d| self.root.join(d)) {
            if !same_disk(&dir, &self.root) {
                return Err(Refused::Unsupported(format!(
                    "{} is not a folder inspan can read and write on the same disk as {}, so inspan can't install into it. Nothing was \
                     downloaded.",
                    dir.display(),
                    self.root.display()
                )));
            }
        }
        let plan = self.plan(&usable, pin, &quant, &probe, server);
        let need = self.room(&plan);
        if need > free {
            return Err(Refused::NoSpace(format!(
                "installing {} needs about {} of free disk space in {}, and it has {}. Nothing was downloaded.",
                label(pin, &quant),
                gigabytes(need),
                self.root.display(),
                gigabytes(free)
            )));
        }
        Ok((plan, rec))
    }

    pub async fn install(self: &Arc<Self>, model: &str, quant: Option<&str>) -> Result<UnriddenStatus, Refused> {
        let pin = self.manifest.model(model).cloned().ok_or_else(|| Refused::UnknownModel(model.into()))?;
        let asked = match quant {
            Some(q) => Some(pin.quant(q).cloned().ok_or_else(|| Refused::UnknownQuant(pin.id.clone(), q.into()))?),
            None => None,
        };
        if self.busy() {
            return Err(Refused::Busy);
        }
        let cfg = self.worker_config();
        let probe = self.host.probe(&self.root).await;
        if let Some(why) = self.refusal(&probe, &cfg.device, cfg.effective_server()).await {
            return Err(Refused::Unsupported(why));
        }
        let Some(free) = probe.free else {
            return Err(Refused::NoSpace(format!(
                "inspan could not read the free disk space in {}, so it downloaded nothing",
                self.root.display()
            )));
        };
        let held = self.record_lock.lock().await;
        let Some(folder) = self.try_lock().await? else {
            return Err(Refused::Busy);
        };
        self.changing_models()?;
        let (plan, rec) = self.checked_plan(&pin, asked, free, true).await?;
        let job = {
            let mut slot = self.job.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(|j| j.running()) {
                return Err(Refused::Busy);
            }
            let total = plan.downloads().iter().map(|a| a.size).sum();
            let job = Arc::new(Job::install(&pin.id, &plan.quant.id, total));
            *slot = Some(job.clone());
            job
        };
        self.sweep(&rec);
        drop(held);
        let me = self.clone();
        let running = job.clone();
        tokio::spawn(async move {
            let ended = me.run(&running, plan).await;
            let _ = std::fs::remove_dir_all(me.root.join(STAGING).join(running.view().id));
            let installed = ended.is_ok();
            drop(folder);
            me.end(&running, ended);
            if installed {
                me.catch_up.wake();
            }
        });
        Ok(UnriddenStatus { job: Some(job.view()), ..self.status().await })
    }

    fn end(&self, job: &Job, ended: Result<Option<String>, Stop>) {
        let staging = self.root.join(STAGING).join(job.view().id);
        let _ = std::fs::remove_dir_all(staging);
        job.update(|v| match ended {
            Ok(note) => {
                v.stage = JobStage::Done;
                v.artifact = None;
                v.note = note;
            }
            Err(Stop::Cancelled) => v.stage = JobStage::Cancelled,
            Err(Stop::Failed(e)) => {
                v.stage = JobStage::Failed;
                v.error = Some(format!("{e:#}"));
            }
        });
        job.finished.send_replace(true);
    }

    pub async fn wait(&self) -> Option<UnriddenJob> {
        let job = self.current()?;
        let mut rx = job.finished.subscribe();
        let _ = rx.wait_for(|f| *f).await;
        Some(job.view())
    }

    pub async fn cancel(&self, id: Option<&str>) -> Result<UnriddenStatus, Refused> {
        let job = self.current().filter(|j| j.running());
        if let Some(id) = id
            && job.as_ref().is_none_or(|j| j.view().id != id)
        {
            return Err(Refused::NotRunning(id.into()));
        }
        if let Some(job) = job {
            job.cancel.send_replace(true);
            let mut rx = job.finished.subscribe();
            let _ = rx.wait_for(|f| *f).await;
        }
        Ok(self.status().await)
    }

    /// Deletes runtimes no record names. A worker may still run on one, so this deletes only while it holds the
    /// worker lease, which no running worker anywhere then holds; a runtime an install replaces under a running
    /// worker is retired when that worker stops instead.
    fn sweep(&self, rec: &Record) {
        let current = self.current().map(|j| j.view().id);
        let free = self.worker_lease().ok().flatten();
        for name in self.unused_runtimes(rec) {
            if free.is_some() && current.as_ref().is_none_or(|id| !name.ends_with(id.as_str())) {
                let _ = std::fs::remove_dir_all(self.runtime_dir(&name));
            }
        }
        for name in managed(&self.root.join(STAGING), job_id).unwrap_or_default() {
            if current.as_deref() != Some(name.as_str()) {
                let _ = std::fs::remove_dir_all(self.root.join(STAGING).join(name));
            }
        }
    }

    fn unused_runtimes(&self, rec: &Record) -> Vec<String> {
        let mut names = managed(&self.root.join(RUNTIME), runtime_name).unwrap_or_default();
        names.retain(|name| {
            rec.runtime.as_ref().is_none_or(|rt| rt.dir != *name)
                && !self.retained_for_update(name)
                && !self.runtime.runs_in(&self.runtime_dir(name))
        });
        names
    }

    /// Deletes the runtimes an ended update or a killed install left behind. While another service's worker holds
    /// the lease or an install holds the folder it deletes nothing, and the next worker stop or service start tries
    /// again.
    pub(crate) async fn clear_unused_runtimes(&self) {
        let unused = match self.unused_now().await {
            Ok(names) => names,
            Err(e) => return tracing::warn!("could not look for unused Sidepull runtimes: {e:#}"),
        };
        for name in unused {
            match tokio::fs::remove_dir_all(self.runtime_dir(&name)).await {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    tracing::warn!("could not delete the unused Sidepull runtime {name}: {e}");
                }
                _ => {}
            }
        }
    }

    /// The runtimes nothing uses, checked under the folder lock and the worker lease. A record or an update only
    /// ever names a runtime it already named or one just built, so these stay unused once the locks are released.
    async fn unused_now(&self) -> Result<Vec<String>> {
        let _ops = self.runtime.hold().await;
        let unused = || -> Result<Vec<String>> {
            let rec = self.load_record()?;
            Ok(if rec.runtime.is_some() { self.unused_runtimes(&rec) } else { Vec::new() })
        };
        if unused()?.is_empty() {
            return Ok(Vec::new());
        }
        let Some(_folder) = self.try_lock().await? else { return Ok(Vec::new()) };
        let lease = match self.runtime.lease() {
            Some(lease) => Some(lease),
            None => self.take_worker_lease().await?,
        };
        if lease.is_some() { unused() } else { Ok(Vec::new()) }
    }

    async fn run(&self, job: &Job, mut plan: Plan) -> Result<Option<String>, Stop> {
        let downloads = plan.downloads();
        if downloads.is_empty() && plan.runtime.is_none() && !plan.fetch_model {
            self.commit(job, &plan, None, &BTreeMap::new()).await?;
            return Ok(Some(format!("{} is already installed", label(&plan.model, &plan.quant))));
        }
        if plan.fetch_model {
            let check_room = plan.leftover();
            let rec = self.load_record()?;
            for f in &mut plan.fetch {
                f.leftover = match self.destination(job, &rec, f).await? {
                    Destination::Verified(stamp) => Some(stamp),
                    _ => None,
                };
            }
            let need = self.room(&plan);
            if check_room && self.host.probe(&self.root).await.free.is_none_or(|free| need > free) {
                return Err(Stop::Failed(anyhow!(
                    "installing {} now needs about {} of free disk space in {}, and it has less. Nothing was downloaded.",
                    label(&plan.model, &plan.quant),
                    gigabytes(need),
                    self.root.display()
                )));
            }
        }
        let mut files = BTreeMap::new();
        let mut base = 0;
        for a in &downloads {
            if !plan.fetch.iter().any(|f| f.leftover.is_some() && f.artifact.sha256 == a.sha256) {
                files.insert(a.sha256.clone(), self.fetch(job, a, base).await?);
            }
            base += a.size;
        }
        let built = match &plan.runtime {
            Some((flavor, archives)) => Some(self.build(job, *flavor, archives, &files).await?),
            None => None,
        };
        let cache = self.root.join(DOWNLOADS);
        let completed: Vec<_> = downloads
            .iter()
            .filter_map(|a| {
                let path = cache.join(&a.sha256);
                let md = std::fs::symlink_metadata(&path).ok()?;
                if !md.is_file() || md.len() != a.size {
                    return None;
                }
                #[cfg(unix)]
                if std::os::unix::fs::MetadataExt::nlink(&md) != 1 {
                    return None;
                }
                Some((path, stamp_of(&md)?, a))
            })
            .collect();
        let committed = self.commit(job, &plan, built.as_ref(), &files).await;
        if committed.is_err()
            && let Some((name, _)) = &built
        {
            let _ = std::fs::remove_dir_all(self.runtime_dir(name));
        }
        if let Some(old) = committed? {
            self.retire_runtime(&old).await;
        }
        for (path, before, a) in completed {
            let same_file = || !linked(&cache) && stamp(&path).as_ref() == Some(&before);
            if same_file() && unchanged(&path, a.size, &a.sha256).await.unwrap_or(false) && same_file() {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(None)
    }

    async fn fetch(&self, job: &Job, a: &Artifact, base: u64) -> Result<PathBuf, Stop> {
        let dir = self.root.join(DOWNLOADS);
        tokio::fs::create_dir_all(&dir).await.with_context(|| format!("creating {}", dir.display()))?;
        let done = dir.join(&a.sha256);
        let part = dir.join(format!("{}.part", a.sha256));
        if tokio::fs::metadata(&done).await.is_ok() {
            job.update(|v| {
                v.stage = JobStage::Verifying;
                v.artifact = Some(a.id.clone());
            });
            match digest(job, &done).await? {
                Some((size, sum)) if size == a.size && sum == a.sha256 => {
                    job.update(|v| v.done = base + a.size);
                    return Ok(done);
                }
                _ => {
                    let _ = tokio::fs::remove_file(&done).await;
                }
            }
        }
        job.update(|v| {
            v.stage = JobStage::Downloading;
            v.artifact = Some(a.id.clone());
            v.done = base;
        });
        let mut hasher = Sha256::new();
        let mut have = match tokio::fs::metadata(&part).await {
            Ok(m) if m.len() == a.size => {
                job.update(|v| v.stage = JobStage::Verifying);
                if digest(job, &part).await?.is_some_and(|(_, sum)| sum == a.sha256) {
                    tokio::fs::rename(&part, &done).await.with_context(|| format!("moving {}", part.display()))?;
                    job.update(|v| v.done = base + a.size);
                    return Ok(done);
                }
                job.update(|v| v.stage = JobStage::Downloading);
                let _ = tokio::fs::remove_file(&part).await;
                0
            }
            Ok(m) if m.len() > 0 && m.len() < a.size => {
                hash_into(job, &part, &mut hasher).await?;
                m.len()
            }
            Ok(_) => {
                let _ = tokio::fs::remove_file(&part).await;
                0
            }
            Err(_) => 0,
        };
        let mut req = self.client.get(&a.url);
        if have > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let resp = tokio::select! {
            r = req.send() => r.map_err(|e| anyhow!("could not download {}: {}", a.id, without_query(&e.to_string())))?,
            _ = job.until_cancelled() => return Err(Stop::Cancelled),
        };
        let status = resp.status();
        let resumed = have > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
        if resumed && !resumes_at(&resp, have) {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(anyhow!("the server resumed {} at the wrong offset; retry to download it again", a.id).into());
        }
        if !resumed {
            if !status.is_success() {
                return Err(anyhow!("downloading {} failed: HTTP {}", a.id, status.as_u16()).into());
            }
            hasher = Sha256::new();
            have = 0;
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&part)
            .await
            .with_context(|| format!("opening {}", part.display()))?;
        let mut body = resp.bytes_stream();
        loop {
            let chunk = tokio::select! {
                c = body.next() => c,
                _ = job.until_cancelled() => {
                    let _ = file.flush().await;
                    return Err(Stop::Cancelled);
                }
            };
            let Some(chunk) = chunk else { break };
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    let _ = file.flush().await;
                    return Err(anyhow!(
                        "the download of {} stopped at {} of {} bytes ({}); retry resumes it",
                        a.id,
                        have,
                        a.size,
                        without_query(&e.to_string())
                    )
                    .into());
                }
            };
            have += chunk.len() as u64;
            if have > a.size {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(anyhow!("{} is larger than its pinned {} bytes, so it was discarded", a.id, a.size).into());
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await.with_context(|| format!("writing {}", part.display()))?;
            job.update(|v| v.done = base + have);
        }
        file.flush().await.with_context(|| format!("writing {}", part.display()))?;
        file.sync_all().await.with_context(|| format!("writing {}", part.display()))?;
        drop(file);
        if have < a.size {
            return Err(
                anyhow!("the download of {} ended at {} of {} bytes; retry resumes it", a.id, have, a.size).into()
            );
        }
        job.update(|v| v.stage = JobStage::Verifying);
        if hex(&hasher.finalize()) != a.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(anyhow!(
                "{} does not match its pinned sha256, so it was discarded and nothing was installed",
                a.id
            )
            .into());
        }
        tokio::fs::rename(&part, &done).await.with_context(|| format!("moving {}", part.display()))?;
        Ok(done)
    }

    async fn build(
        &self,
        job: &Job,
        flavor: Flavor,
        archives: &RuntimeArtifacts,
        files: &BTreeMap<String, PathBuf>,
    ) -> Result<(String, RuntimeRecord), Stop> {
        let server = archives.server();
        let pins = self.manifest.runtime(server);
        let id = job.view().id;
        let name = format!("{}-{}-{id}", pins.version, flavor.as_str());
        let dir = self.runtime_dir(&name);
        let built = self.unpack_and_provision(job, &dir, archives, files).await;
        if built.is_err() {
            let _ = tokio::fs::remove_dir_all(&dir).await;
        }
        built?;
        let (source, uv, worker) = match archives {
            RuntimeArtifacts::Linked { worker } => (None, None, worker.sha256.clone()),
            RuntimeArtifacts::Python(all) => {
                let (source, uv, worker) = all.as_ref();
                (Some(source.sha256.clone()), Some(uv.sha256.clone()), worker.sha256.clone())
            }
        };
        Ok((
            name.clone(),
            RuntimeRecord {
                version: pins.version.clone(),
                commit: pins.commit.clone(),
                flavor,
                dir: name,
                server,
                source,
                uv,
                worker,
            },
        ))
    }

    async fn unpack_and_provision(
        &self,
        job: &Job,
        dir: &Path,
        archives: &RuntimeArtifacts,
        files: &BTreeMap<String, PathBuf>,
    ) -> Result<(), Stop> {
        job.update(|v| {
            v.stage = JobStage::Unpacking;
            v.artifact = None;
        });
        match archives {
            RuntimeArtifacts::Linked { worker } => {
                if job.cancelled() {
                    return Err(Stop::Cancelled);
                }
                let file = files.get(&worker.sha256).ok_or_else(|| anyhow!("{} was not downloaded", worker.id))?;
                untar(job, file, &dir.join("worker"), 0).await?;
                if !dir.join(WORKER_MANIFEST).is_file() {
                    return Err(anyhow!("the worker bundle has no build.json, so nothing was installed").into());
                }
                if !worker_runs(dir) {
                    return Err(
                        anyhow!("the bundle has no executable Sidepull worker, so nothing was installed").into()
                    );
                }
                Ok(())
            }
            RuntimeArtifacts::Python(all) => {
                let (source, uv, worker) = all.as_ref();
                for (a, into, strip) in [(source, "source", 1), (uv, "uv", 1), (worker, "worker", 0)] {
                    if job.cancelled() {
                        return Err(Stop::Cancelled);
                    }
                    let file = files.get(&a.sha256).ok_or_else(|| anyhow!("{} was not downloaded", a.id))?;
                    untar(job, file, &dir.join(into), strip).await?;
                }
                for (want, what) in [
                    ("source/uv.lock", "the Sidepull source has no uv.lock"),
                    ("uv/uv", "the uv archive has no uv executable"),
                    (WORKER_MANIFEST, "the worker bundle has no build.json"),
                ] {
                    if !dir.join(want).is_file() {
                        return Err(anyhow!("{what}, so nothing was installed").into());
                    }
                }
                if !worker_files(dir, Path::is_file) {
                    return Err(
                        anyhow!("the bundle has no executable Sidepull worker, so nothing was installed").into()
                    );
                }
                job.update(|v| v.stage = JobStage::Installing);
                let staging = self.root.join(STAGING).join(job.view().id);
                self.provision(job, dir, &staging).await
            }
        }
    }

    /// Installs Python and the runtime's dependencies with the pinned uv, from the hashes in Sidepull's own
    /// uv.lock, into the runtime folder. It builds nothing from source and reads no uv config.
    async fn provision(&self, job: &Job, dir: &Path, staging: &Path) -> Result<(), Stop> {
        let home = staging.join("home");
        std::fs::create_dir_all(&home).with_context(|| format!("creating {}", home.display()))?;
        let mut cmd = tokio::process::Command::new(dir.join("uv").join("uv"));
        cmd.args(["sync", "--frozen", "--no-dev", "--no-install-project", "--no-build", "--python"])
            .arg(&self.manifest.python.python)
            .arg("--directory")
            .arg(dir.join("source"))
            .env_clear();
        for key in PASSED_ENV {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        cmd.env("HOME", &home)
            .env("UV_NO_CONFIG", "1")
            .env("UV_NO_PROGRESS", "1")
            .env("UV_PYTHON_PREFERENCE", "only-managed")
            .env("UV_PYTHON_DOWNLOADS", "automatic")
            .env("UV_CACHE_DIR", staging.join("uv-cache"))
            .env("UV_PYTHON_INSTALL_DIR", dir.join("python"))
            .env("UV_PROJECT_ENVIRONMENT", dir.join("venv"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let child = cmd.spawn().context("could not run the pinned uv to install the Sidepull runtime")?;
        let out = tokio::select! {
            o = tokio::time::timeout(PROVISION_DEADLINE, child.wait_with_output()) => o,
            _ = job.until_cancelled() => return Err(Stop::Cancelled),
        };
        let out = out
            .map_err(|_| anyhow!("installing the Sidepull runtime's dependencies took over {PROVISION_DEADLINE:?}"))?
            .context("waiting for uv")?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no output");
            return Err(anyhow!("uv could not install the Sidepull runtime's dependencies: {}", last.trim()).into());
        }
        if !dir.join("venv/bin/python").is_file() {
            return Err(anyhow!("uv finished without creating the runtime's Python environment").into());
        }
        Ok(())
    }

    async fn destination(&self, job: &Job, rec: &Record, f: &Fetch) -> Result<Destination, Stop> {
        let path = self.model_path(&f.name);
        let before = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Destination::Vacant),
            Err(e) => return Err(anyhow::Error::from(e).context(format!("reading {}", path.display())).into()),
            Ok(md) if md.is_file() => stamp_of(&md),
            Ok(_) => return Err(in_the_way(&path)),
        };
        let matches = holds(job, &path, f.artifact.size, &f.artifact.sha256).await?;
        if stamp(&path) != before {
            return Err(in_the_way(&path));
        }
        if matches {
            return Ok(Destination::Verified(before.ok_or_else(|| in_the_way(&path))?));
        }
        if identity(&before).is_some()
            && rec
                .models
                .values()
                .flat_map(ModelRecord::files)
                .any(|m| m.file == f.name && identity(&m.stamp) == identity(&before))
        {
            return Ok(Destination::ReplaceOwned);
        }
        Err(in_the_way(&path))
    }

    async fn commit(
        &self,
        job: &Job,
        plan: &Plan,
        built: Option<&(String, RuntimeRecord)>,
        files: &BTreeMap<String, PathBuf>,
    ) -> Result<Option<String>, Stop> {
        let _ops = self.runtime.hold().await;
        let _g = self.record_lock.lock().await;
        if job.cancelled() {
            return Err(Stop::Cancelled);
        }
        let mut rec = self.load_record()?;
        let old_active = rec.active.clone();
        let old_runtime = rec.runtime.clone();
        let mut replaced = Vec::new();
        let mut moved = Vec::new();
        if plan.fetch_model {
            match self.place(job, &rec, plan, files, &mut moved).await {
                Ok(record) => {
                    for placed in record.files() {
                        rec.models.values_mut().for_each(|m| m.restamp(&placed));
                    }
                    if let Some(old) = rec.models.insert(plan.model.id.clone(), record) {
                        replaced = old.files();
                        replaced.retain(|f| !Self::named(&rec, &f.file));
                    }
                    rec.prune_retired();
                }
                Err(e) => {
                    undo(&moved);
                    return Err(e);
                }
            }
        }
        let cfg = self.worker_config();
        if cfg.effective_server() != plan.server {
            undo(&moved);
            return Err(Stop::Failed(anyhow!(
                "decisions.unridden.server changed during the install. Nothing was replaced. Retry the install to \
                 reuse the downloaded files with the new settings."
            )));
        }
        let checked = self.check_install(plan, &rec, &cfg.device, cfg.effective_server()).await;
        if job.cancelled() {
            undo(&moved);
            return Err(Stop::Cancelled);
        }
        let caps = checked.map_err(|why| {
            undo(&moved);
            Stop::Failed(anyhow!("{why} Nothing was replaced, and the downloaded files are kept for the next install."))
        })?;
        if let Some((_, rt)) = built {
            rec.runtime = Some(rt.clone());
        }
        let active =
            rec.active.as_deref().and_then(|id| self.manifest.model(id)).and_then(|m| self.ready_quant(&rec, m));
        let cpu_limit = if caps == HardwareCapabilities::cpu() && old_runtime.is_some() {
            self.worker_memory_limit()
        } else {
            None
        };
        let refusal = |q: &Quant| {
            worker_memory_refusal(cpu_limit?, q.size(), true, cfg.context_tokens.unwrap_or(DEFAULT_CONTEXT))
        };
        if active.is_none_or(|q| !caps.meets(q.requires) || refusal(q).is_some()) {
            if let Some(why) = refusal(&plan.quant) {
                undo(&moved);
                return Err(Stop::Failed(anyhow!("{why}. Nothing was replaced. Retry with a smaller model.")));
            }
            rec.active = Some(plan.model.id.clone());
        } else if !plan.fetch_model && built.is_none() {
            return Ok(None);
        }
        if !self.model_ready(&rec, &plan.model) {
            undo(&moved);
            return Err(Stop::Failed(anyhow!("Model files changed during the install. Retry the install.")));
        }
        let deferred = rec.retired.len();
        rec.retired.extend(replaced);
        match self.write_record_on(&rec, Some(&cfg)) {
            Ok(None) => {}
            Ok(Some(why)) => {
                undo(&moved);
                return Err(Stop::Failed(anyhow!(
                    "{why} during the install. Nothing was replaced. Retry the install to reuse the downloaded files \
                     with the new settings."
                )));
            }
            Err(e) => {
                undo(&moved);
                return Err(e.into());
            }
        }
        if (built.is_some()
            || old_active != rec.active
            || plan.fetch_model && rec.active.as_ref() == Some(&plan.model.id))
            && let Some(spec) = self.launch_spec_for(cfg.effective_server())
        {
            self.runtime.reconcile_install(&spec).await;
        }
        if rec.retired.len() > deferred
            && !linked(&self.root.join(MODELS))
            && let Ok(Some(_lease)) = self.take_worker_lease().await
        {
            for old in rec.retired.split_off(deferred) {
                if self.remove_written(&old).await.is_err() {
                    rec.retired.push(old);
                }
            }
            let _ = self.write_record(&rec);
        }
        Ok(built.zip(old_runtime).filter(|((name, _), old)| *name != old.dir).map(|(_, old)| old.dir))
    }

    /// Moves each of the model's downloaded files into the models folder and records it beside the files it keeps,
    /// noting every move in `moved` so the caller can put the files back if any later step fails.
    async fn place(
        &self,
        job: &Job,
        rec: &Record,
        plan: &Plan,
        files: &BTreeMap<String, PathBuf>,
        moved: &mut Vec<Moved>,
    ) -> Result<ModelRecord, Stop> {
        std::fs::create_dir_all(self.root.join(MODELS)).context("creating the models folder")?;
        let mut placed = Vec::new();
        for (_, a) in plan.quant.files() {
            let Some(f) = plan.fetch.iter().find(|f| f.artifact.sha256 == a.sha256) else {
                placed.push(self.kept(rec, a).ok_or_else(|| anyhow!("{} is no longer on disk; install again", a.id))?);
                continue;
            };
            if job.cancelled() {
                return Err(Stop::Cancelled);
            }
            let destination = match &f.leftover {
                Some(stamp) => Destination::Verified(stamp.clone()),
                None => self.destination(job, rec, f).await?,
            };
            let placed_stamp = if let Destination::Verified(stamp) = destination {
                Some(stamp)
            } else {
                let from = files.get(&a.sha256).ok_or_else(|| anyhow!("{} was not downloaded", a.id))?;
                let to = self.model_path(&f.name);
                if matches!(destination, Destination::Vacant) {
                    rename_new(from, &to).map_err(|e| match e.kind() {
                        std::io::ErrorKind::AlreadyExists => in_the_way(&to),
                        _ => anyhow::Error::from(e).context(format!("moving {} to {}", a.id, to.display())).into(),
                    })?;
                } else {
                    let _lease = self.worker_lease()?.ok_or_else(|| {
                        anyhow!("The Sidepull worker is busy. Stop it and retry the repair to reuse the download.")
                    })?;
                    std::fs::rename(from, &to).with_context(|| format!("moving {} to {}", a.id, to.display()))?;
                }
                let now = stamp(&to);
                moved.push(Moved { to, from: from.clone(), stamp: now.clone() });
                now
            };
            placed.push(FileRecord {
                file: f.name.clone(),
                sha256: a.sha256.clone(),
                size: a.size,
                stamp: placed_stamp,
            });
        }
        Ok(ModelRecord { quant: Some(plan.quant.id.clone()), ..ModelRecord::of(placed) })
    }

    async fn check_install(
        &self,
        plan: &Plan,
        rec: &Record,
        device: &str,
        server: UnriddenServer,
    ) -> Result<HardwareCapabilities, String> {
        let caps = match &plan.runtime {
            Some((Flavor::Cpu, _))
                if device == "auto"
                    && matches!(rec.runtime.as_ref().map(|r| r.flavor), Some(Flavor::Cuda12 | Flavor::Cuda13)) =>
            {
                let mut probe = self.host.probe(&self.root).await;
                let installed = rec.runtime.as_ref().map(|rt| rt.flavor);
                let caps = self.install_capabilities(&mut probe, device, installed, server).await?;
                if caps.cuda_compute.is_some() {
                    return Err("CUDA is available again. Retry the install to use the GPU.".into());
                }
                caps
            }
            Some((flavor, _)) => self.capabilities(*flavor, device, server).await?,
            None => self.live_capabilities(rec, device, server).await?,
        };
        match Self::hardware_refusal(&plan.model, &plan.quant, caps) {
            Some(why) => Err(why),
            None => Ok(caps),
        }
    }

    /// Deletes a runtime an install replaced. A worker inspan runs on it stops first, and the next question starts
    /// one on the new runtime. While another service's worker holds the lease, the old runtime stays for
    /// [`Manager::clear_unused_runtimes`].
    async fn retire_runtime(&self, dir: &str) {
        let _ops = self.runtime.hold().await;
        let path = self.runtime_dir(dir);
        self.runtime.stop_runtime(&path).await;
        let lease = match self.runtime.lease() {
            Some(lease) => Some(lease),
            None => self.take_worker_lease().await.ok().flatten(),
        };
        let Some(_lease) = lease else { return };
        let _ = std::fs::remove_dir_all(path);
    }

    /// Makes `model` active, unless the device the installed worker would run on can't run the quant it is installed
    /// as.
    pub async fn activate(&self, model: &str) -> Result<UnriddenStatus, Refused> {
        let pin = self.manifest.model(model).ok_or_else(|| Refused::UnknownModel(model.into()))?;
        {
            let _g = self.record_lock.lock().await;
            let Some(_folder) = self.try_lock().await? else {
                return Err(Refused::Busy);
            };
            self.changing_models()?;
            let mut rec = self.load_record()?;
            let Some(quant) = self.ready_quant(&rec, pin) else {
                return Err(Refused::NotInstalled(model.into()));
            };
            let cfg = self.worker_config();
            let caps = self
                .live_capabilities(&rec, &cfg.device, cfg.effective_server())
                .await
                .map_err(Refused::Unsupported)?;
            if let Some(why) = Self::hardware_refusal(pin, quant, caps) {
                return Err(Refused::Unsupported(format!("{why} {} was not made active.", pin.name)));
            }
            rec.active = Some(pin.id.clone());
            if let Some(why) = self.write_record_on(&rec, Some(&cfg))? {
                return Err(Refused::Unsupported(format!(
                    "{why} during activation. {} was not made active.",
                    pin.name
                )));
            }
        }
        Ok(self.status().await)
    }

    async fn remove_written(&self, m: &FileRecord) -> Result<()> {
        let path = self.model_path(&m.file);
        if (m.stamp.is_some() && stamp(&path) == m.stamp) || unchanged(&path, m.size, &m.sha256).await? {
            remove_file(&path)?;
        }
        Ok(())
    }

    /// Removes one model. It stops the worker first when that worker runs the model, and no worker can start until
    /// the files are gone.
    pub async fn remove_model(self: &Arc<Self>, model: &str) -> Result<UnriddenStatus, Refused> {
        let (me, model) = (self.clone(), model.to_string());
        detach(async move { me.remove_model_held(&model).await }).await
    }

    async fn remove_model_held(&self, model: &str) -> Result<UnriddenStatus, Refused> {
        self.manifest.model(model).ok_or_else(|| Refused::UnknownModel(model.into()))?;
        if self.busy() {
            return Err(Refused::Busy);
        }
        {
            let _ops = self.runtime.hold().await;
            let _g = self.record_lock.lock().await;
            if self.busy() {
                return Err(Refused::Busy);
            }
            let Some(_folder) = self.try_lock().await? else {
                return Err(Refused::Busy);
            };
            self.changing_models()?;
            let mut rec = self.load_record()?;
            let Some(m) = rec.models.remove(model) else {
                return Err(Refused::NotInstalled(model.into()));
            };
            self.runtime.stop_model(Some(model)).await;
            let _lease = match self.runtime.lease() {
                Some(lease) => lease,
                None => self.take_worker_lease().await?.ok_or(Refused::Busy)?,
            };
            for f in m.files() {
                if !Self::named(&rec, &f.file) {
                    self.remove_written(&f).await?;
                }
            }
            if rec.active.as_deref() == Some(model) {
                rec.active = None;
            }
            self.write_record(&rec)?;
        }
        Ok(self.status().await)
    }

    /// Removes everything inspan installed, after stopping the worker. No worker can start until the files are gone.
    pub async fn remove_all(self: &Arc<Self>) -> Result<UnriddenStatus, Refused> {
        let me = self.clone();
        detach(async move { me.remove_all_held().await }).await
    }

    async fn remove_all_held(&self) -> Result<UnriddenStatus, Refused> {
        if self.busy() {
            return Err(Refused::Busy);
        }
        {
            let _ops = self.runtime.hold().await;
            let _g = self.record_lock.lock().await;
            if self.busy() {
                return Err(Refused::Busy);
            }
            let Some(_folder) = self.try_lock().await? else {
                return Err(Refused::Busy);
            };
            self.not_switching()?;
            if !self.deferred_pair() {
                self.changing_models()?;
            }
            self.runtime.stop_model(None).await;
            let Some(_lease) = self.take_worker_lease().await? else {
                return Err(Refused::Busy);
            };
            self.finish_removal()?;
            self.runtime.forget_last_dir();
            clear_far_launch_dirs(&self.root);
            let rec = self.read_record();
            for f in rec.models.values().flat_map(ModelRecord::files).chain(rec.retired) {
                self.remove_written(&f).await?;
            }
            if !linked(&self.root.join(MODELS)) {
                for (file, a) in self.manifest.models.iter().flat_map(|m| &m.quants).flat_map(Quant::files) {
                    let path = self.model_path(&disk_name(file, a));
                    if unchanged(&path, a.size, &a.sha256).await? {
                        remove_file(&path)?;
                    }
                }
            }
            for name in managed(&self.root.join(RUNTIME), runtime_name)? {
                remove_tree(&self.runtime_dir(&name))?;
            }
            for name in managed(&self.root.join(STAGING), job_id)? {
                remove_tree(&self.root.join(STAGING).join(name))?;
            }
            for name in managed(&self.root.join(DOWNLOADS), download_name)? {
                remove_file(&self.root.join(DOWNLOADS).join(name))?;
            }
            for name in managed(&self.root.join(RUN), |n| launch_dir_pid(n).is_some())? {
                clear_launch_dir(&self.root.join(RUN), &name);
            }
            remove_file(&self.record_path())?;
            for dir in [MODELS, RUNTIME, STAGING, DOWNLOADS, RUN] {
                let _ = std::fs::remove_dir(self.root.join(dir));
            }
        }
        Ok(self.status().await)
    }
}

impl crate::wf::Wf {
    fn managed_local(&self, mut manager: Manager) -> Arc<Manager> {
        manager.drain = Some(self.drain.clone());
        Arc::new(manager.bound(self.config_changes()))
    }

    pub fn set_unridden(&self, manager: Manager) {
        *self.unridden.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.managed_local(manager));
    }

    pub fn unridden(&self) -> Option<Arc<Manager>> {
        let mut slot = self.unridden.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            let store = self.store.path();
            if store == Path::new(":memory:") {
                return None;
            }
            let dir = store.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            *slot = Some(self.managed_local(Manager::new(dir.join(FOLDER))));
        }
        slot.clone()
    }

    pub fn unridden_installed(&self) -> Option<Installed> {
        self.unridden()?.installed()
    }
}

/// A model's name, with the quant's when the model has more than one.
fn label(model: &Model, quant: &Quant) -> String {
    if model.quants.len() > 1 { format!("{} {}", model.name, quant.name) } else { model.name.clone() }
}

fn disk_name(file: &str, a: &Artifact) -> String {
    format!("{}-{file}", &a.sha256[..12])
}

/// A file an install moved into the models folder: where it went, where it came from, and its stamp once there.
struct Moved {
    to: PathBuf,
    from: PathBuf,
    stamp: Option<String>,
}

/// Puts back every file an install moved, newest first. A file someone replaced or changed since the move is no
/// longer the one inspan put there, so it stays where it is.
fn undo(moved: &[Moved]) {
    for m in moved.iter().rev() {
        if m.stamp.is_some() && stamp(&m.to) == m.stamp {
            let _ = rename_new(&m.to, &m.from);
        }
    }
}

fn in_the_way(to: &Path) -> Stop {
    Stop::Failed(anyhow!(
        "{} is in the way, and inspan did not put it there. Move it elsewhere and install again.",
        to.display()
    ))
}

/// Moves `from` to `to` in one step that fails with `AlreadyExists` when anything is at `to`, so a file that
/// appears there is never replaced. A filesystem without a no-replace rename gets a hard link and an unlink, which
/// fail the same way.
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let f = std::ffi::CString::new(from.as_os_str().as_bytes())?;
        let t = std::ffi::CString::new(to.as_os_str().as_bytes())?;
        #[cfg(target_os = "linux")]
        // SAFETY: both paths are NUL-terminated and outlive the call.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                libc::AT_FDCWD,
                f.as_ptr(),
                libc::AT_FDCWD,
                t.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        // SAFETY: both paths are NUL-terminated and outlive the call.
        let rc = unsafe { libc::renamex_np(f.as_ptr(), t.as_ptr(), libc::RENAME_EXCL) };
        if rc == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP)) {
            return Err(e);
        }
    }
    std::fs::hard_link(from, to)?;
    std::fs::remove_file(from)
}

fn hexish(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

const WORKER_MANIFEST: &str = "worker/build.json";
pub(crate) const NATIVE_WORKER: &str = "build/sidepull-worker";
pub(crate) const LEGACY_WORKER: &str = "build/unridden-worker";
const PYTHON_FILES: [&str; 3] = ["source/uv.lock", "uv/uv", "venv/bin/python"];

fn worker_files(dir: &Path, check: fn(&Path) -> bool) -> bool {
    dir.join(WORKER_MANIFEST).is_file()
        && [NATIVE_WORKER, LEGACY_WORKER].iter().any(|path| check(&dir.join("worker").join(path)))
}

fn worker_runs(dir: &Path) -> bool {
    worker_files(dir, crate::platform::is_executable)
}

fn job_id(name: &str) -> bool {
    name.len() == 24 && hexish(name)
}

fn runtime_name(name: &str) -> bool {
    name.rsplit_once('-').is_some_and(|(head, id)| job_id(id) && head.contains('-'))
}

fn download_name(name: &str) -> bool {
    let sha = name.strip_suffix(".part").unwrap_or(name);
    sha.len() == 64 && hexish(sha)
}

struct FolderLock(std::fs::File);

impl Drop for FolderLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn usable(dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
        unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK | libc::X_OK) == 0 }
    }
    #[cfg(not(unix))]
    std::fs::read_dir(dir).is_ok()
}

fn same_disk(dir: &Path, root: &Path) -> bool {
    if std::fs::symlink_metadata(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return true;
    }
    let (Ok(a), Ok(b)) = (std::fs::metadata(dir), std::fs::metadata(root)) else { return false };
    #[cfg(unix)]
    let same = std::os::unix::fs::MetadataExt::dev(&a) == std::os::unix::fs::MetadataExt::dev(&b);
    #[cfg(not(unix))]
    let same = b.is_dir();
    a.is_dir() && same && usable(dir)
}

fn linked(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink())
}

fn absent(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
}

fn managed(dir: &Path, ours: impl Fn(&str) -> bool) -> Result<Vec<String>> {
    if linked(dir) {
        return Ok(Vec::new());
    }
    let names = std::fs::read_dir(dir)
        .and_then(|all| all.map(|e| Ok(e?.file_name().to_string_lossy().into_owned())).collect::<Result<Vec<_>, _>>());
    match names {
        Ok(names) => Ok(names.into_iter().filter(|n| plain(n) && ours(n)).collect()),
        Err(e) if absent(&e) => Ok(Vec::new()),
        Err(e) => Err(anyhow::Error::from(e).context(format!("reading {}", dir.display()))),
    }
}

fn stamp(path: &Path) -> Option<String> {
    std::fs::symlink_metadata(path).ok().filter(|md| md.is_file()).and_then(|md| stamp_of(&md))
}

fn identity(stamp: &Option<String>) -> Option<(&str, &str)> {
    let mut parts = stamp.as_deref()?.rsplit('.');
    let ino = parts.next()?;
    let dev = parts.next()?;
    parts.next().map(|_| (dev, ino))
}

fn stamp_of(md: &std::fs::Metadata) -> Option<String> {
    let at = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(format!("{at}.{}.{}.{}.{}", md.ctime(), md.ctime_nsec(), md.dev(), md.ino()))
    }
    #[cfg(not(unix))]
    Some(at.to_string())
}

fn sanitized(mut rec: Record) -> Record {
    rec.models.retain(|_, m| m.files().iter().all(|f| plain(&f.file)));
    rec.prune_retired();
    rec
}

fn remove_file(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(anyhow::Error::from(e).context(format!("removing {}", path.display())))
        }
        _ => Ok(()),
    }
}

fn remove_tree(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(anyhow::Error::from(e).context(format!("removing {}", path.display())))
        }
        _ => Ok(()),
    }
}

fn client() -> reqwest::Client {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        let downgrade = attempt.previous().iter().any(|u| u.scheme() == "https") && attempt.url().scheme() != "https";
        if downgrade {
            attempt.error("refused a redirect from https to http")
        } else if attempt.previous().len() >= 10 {
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    });
    reqwest::Client::builder()
        .user_agent(concat!("inspan/", env!("CARGO_PKG_VERSION")))
        .redirect(policy)
        .connect_timeout(CONNECT_DEADLINE)
        .read_timeout(READ_DEADLINE)
        .build()
        .unwrap_or_default()
}

fn resumes_at(resp: &reqwest::Response, have: u64) -> bool {
    resp.headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes "))
        .and_then(|v| v.split('-').next())
        .and_then(|start| start.trim().parse::<u64>().ok())
        == Some(have)
}

fn without_query(text: &str) -> String {
    text.split_whitespace()
        .map(|w| if w.contains("://") { w.split(['?', '#']).next().unwrap_or(w) } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn hash_into(job: &Job, path: &Path, hasher: &mut Sha256) -> Result<u64, Stop> {
    let mut f = tokio::fs::File::open(path).await.with_context(|| format!("opening {}", path.display()))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0;
    loop {
        if job.cancelled() {
            return Err(Stop::Cancelled);
        }
        let n = f.read(&mut buf).await.with_context(|| format!("reading {}", path.display()))?;
        if n == 0 {
            return Ok(total);
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
}

async fn holds(job: &Job, path: &Path, size: u64, sha256: &str) -> Result<bool, Stop> {
    match std::fs::symlink_metadata(path) {
        Err(e) if absent(&e) => return Ok(false),
        Err(e) => return Err(anyhow::Error::from(e).context(format!("reading {}", path.display())).into()),
        Ok(md) if !md.is_file() || md.len() != size => return Ok(false),
        Ok(_) => {}
    }
    let mut hasher = Sha256::new();
    hash_into(job, path, &mut hasher).await?;
    Ok(hex(&hasher.finalize()) == sha256)
}

async fn unchanged(path: &Path, size: u64, sha256: &str) -> Result<bool> {
    let before = stamp(path);
    match holds(&Job::quiet(), path, size, sha256).await {
        Ok(same) => Ok(same && before.is_some() && stamp(path) == before),
        Err(Stop::Failed(e)) => Err(e),
        Err(Stop::Cancelled) => Ok(false),
    }
}

async fn digest(job: &Job, path: &Path) -> Result<Option<(u64, String)>, Stop> {
    let mut hasher = Sha256::new();
    match hash_into(job, path, &mut hasher).await {
        Ok(size) => Ok(Some((size, hex(&hasher.finalize())))),
        Err(Stop::Cancelled) => Err(Stop::Cancelled),
        Err(Stop::Failed(_)) => Ok(None),
    }
}

async fn untar(job: &Job, archive: &Path, into: &Path, strip: u32) -> Result<(), Stop> {
    tokio::fs::create_dir_all(into).await.with_context(|| format!("creating {}", into.display()))?;
    let mut cmd = tokio::process::Command::new("tar");
    cmd.arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(into)
        .arg(format!("--strip-components={strip}"))
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    let child = cmd.spawn().context("could not run tar to unpack the Sidepull runtime")?;
    let out = tokio::select! {
        o = child.wait_with_output() => o.context("waiting for tar")?,
        _ = job.until_cancelled() => return Err(Stop::Cancelled),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!("tar could not unpack {}: {}", archive.display(), err.trim()).into());
    }
    Ok(())
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_digest_cannot_authorize_removal_after_the_path_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model");
        let replacement = dir.path().join("replacement");
        std::fs::write(&path, b"pinned").unwrap();
        std::fs::write(&replacement, b"pinned").unwrap();
        let sha = hex(&Sha256::digest(b"pinned"));
        let runtime = tokio::runtime::Builder::new_current_thread().max_blocking_threads(1).build().unwrap();
        runtime.block_on(async {
            let (resume, wait) = std::sync::mpsc::channel();
            let _blocked = tokio::task::spawn_blocking(move || wait.recv());
            let mut check = std::pin::pin!(unchanged(&path, 6, &sha));
            assert!(futures_util::FutureExt::now_or_never(check.as_mut()).is_none());
            std::fs::rename(replacement, &path).unwrap();
            resume.send(()).unwrap();
            assert!(!check.await.unwrap());
        });
    }

    #[test]
    fn a_move_into_an_empty_name_never_replaces_a_file_that_appeared_there() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("cached"), dir.path().join("model"));
        std::fs::write(&from, b"pinned").unwrap();
        std::fs::write(&to, b"the user's own file").unwrap();
        assert_eq!(rename_new(&from, &to).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).unwrap(), b"the user's own file");
        assert_eq!(std::fs::read(&from).unwrap(), b"pinned");
        std::fs::remove_file(&to).unwrap();
        rename_new(&from, &to).unwrap();
        assert!(!from.exists() && std::fs::read(&to).unwrap() == b"pinned");
    }

    #[test]
    fn undo_leaves_a_moved_file_in_place_when_something_now_holds_its_cache_name() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("model");
        std::fs::write(&to, b"pinned").unwrap();
        let from = dir.path().join("cached");
        std::fs::write(&from, b"something else").unwrap();
        undo(&[Moved { stamp: stamp(&to), to: to.clone(), from: from.clone() }]);
        assert_eq!(std::fs::read(&to).unwrap(), b"pinned");
        assert_eq!(std::fs::read(&from).unwrap(), b"something else");
    }

    #[test]
    fn undo_puts_back_only_the_files_inspan_moved_and_leaves_a_replacement_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let moved: Vec<Moved> = ["primary", "shard", "edited"]
            .iter()
            .map(|name| {
                let to = dir.path().join(name);
                std::fs::write(&to, b"pinned").unwrap();
                Moved { stamp: stamp(&to), to, from: dir.path().join(format!("{name}.cached")) }
            })
            .collect();
        let replacement = dir.path().join("replacement");
        std::fs::write(&replacement, b"the user's own file").unwrap();
        std::fs::rename(&replacement, &moved[0].to).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        std::fs::write(&moved[2].to, b"edited in place").unwrap();
        undo(&moved);
        assert_eq!(std::fs::read(&moved[0].to).unwrap(), b"the user's own file");
        assert!(!moved[0].from.exists(), "a replaced file never goes to the cache, where a retry could delete it");
        assert!(!moved[1].to.exists() && std::fs::read(&moved[1].from).unwrap() == b"pinned");
        assert_eq!(std::fs::read(&moved[2].to).unwrap(), b"edited in place", "a file changed in place stays too");
        assert!(!moved[2].from.exists());
    }

    #[test]
    fn only_an_x86_64_libgomp_counts() {
        let both = "\tlibgomp.so.1 (libc6,x86-64) => /lib/x86_64-linux-gnu/libgomp.so.1\n";
        assert!(x86_libgomp(both));
        assert!(!x86_libgomp("\tlibgomp.so.1 (libc6) => /lib/i386-linux-gnu/libgomp.so.1\n"));
        assert!(!x86_libgomp("\tlibgomp.so.10 (libc6,x86-64) => /opt/libgomp.so.10\n"));
    }

    #[test]
    fn macos_releases_parse_with_or_without_a_minor_number() {
        assert_eq!(macos_release("14.6.1"), Some((14, 6)));
        assert_eq!(macos_release("26"), Some((26, 0)));
        assert_eq!(macos_release("27.3\n"), Some((27, 3)));
        assert_eq!(macos_release("beta"), None);
    }

    #[test]
    fn host_versions_parse_from_their_tools() {
        assert_eq!(glibc("glibc 2.39\n"), Some((2, 39)));
        assert_eq!(glibc("musl"), None);
        assert_eq!(gpu("580.95.05, 8.9\n580.95.05, 8.9\n"), (Some((580, 95)), Some((8, 9))));
        assert_eq!(gpu("525.60.13, 7.5"), (Some((525, 60)), Some((7, 5))));
        assert_eq!(gpu(""), (None, None));
    }

    #[test]
    fn a_record_cannot_name_a_path_outside_its_folder() {
        for bad in ["", ".", "..", "../x", "a/b", "/etc/passwd", "c:x"] {
            assert!(!plain(bad), "{bad}");
        }
        assert!(plain("gemma-4-E4B-it-UD-Q4_K_XL.gguf"));
        let rec = Record {
            runtime: Some(RuntimeRecord {
                version: "1".into(),
                commit: "c".into(),
                flavor: Flavor::Cpu,
                dir: "../../home".into(),
                server: UnriddenServer::Python,
                source: Some(String::new()),
                uv: Some(String::new()),
                worker: String::new(),
            }),
            models: BTreeMap::from([(
                "e4b".into(),
                ModelRecord {
                    quant: None,
                    file: "../../user.gguf".into(),
                    sha256: String::new(),
                    size: 1,
                    stamp: None,
                    shards: Vec::new(),
                },
            )]),
            active: Some("e4b".into()),
            retired: Vec::new(),
        };
        assert!(sanitized(rec.clone()).models.is_empty());
        let mut shard = rec;
        shard.models.get_mut("e4b").unwrap().file = "e4b.gguf".into();
        let engram = FileRecord { file: "../engram".into(), sha256: String::new(), size: 1, stamp: None };
        shard.retired.push(engram.clone());
        shard.retired.extend(shard.models["e4b"].files());
        assert!(sanitized(shard.clone()).retired.is_empty(), "never retire an outside path or a live file");
        shard.models.get_mut("e4b").unwrap().shards.push(engram);
        assert!(sanitized(shard).models.is_empty(), "a shard cannot name a path outside the folder either");
    }

    #[test]
    fn a_single_file_record_reads_back_unchanged_and_a_shard_needs_every_field() {
        let old = r#"{"file":"a.gguf","sha256":"s","size":1,"stamp":"1.2.3.4.5"}"#;
        let m: ModelRecord = serde_json::from_str(old).unwrap();
        assert!(m.shards.is_empty() && m.files().len() == 1);
        assert_eq!(serde_json::to_string(&m).unwrap(), old, "a single-file record is written as before");
        let pair = r#"{"file":"a.gguf","sha256":"s","size":1,"stamp":null,"shards":[{"file":"b","sha256":"t","size":2,"stamp":null}]}"#;
        let m: ModelRecord = serde_json::from_str(pair).unwrap();
        assert_eq!(m.files().iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["a.gguf", "b"]);
        assert_eq!(ModelRecord::of(m.files()), m);
        let no_stamp =
            r#"{"file":"a.gguf","sha256":"s","size":1,"stamp":null,"shards":[{"file":"b","sha256":"t","size":2}]}"#;
        assert!(serde_json::from_str::<ModelRecord>(no_stamp).is_err());
    }

    #[test]
    fn runtime_records_from_before_linked_installs_deserialize_as_python_complete() {
        let old = r#"{"version":"0.6.1","commit":"c","flavor":"cpu","dir":"0.6.1-cpu-0123456789abcdef01234567","source":"s","uv":"u","worker":"w"}"#;
        let rt: RuntimeRecord = serde_json::from_str(old).unwrap();
        assert_eq!(rt.server, UnriddenServer::Python);
        assert_eq!(rt.source.as_deref(), Some("s"));
        assert_eq!(rt.uv.as_deref(), Some("u"));
        assert_eq!(rt.worker, "w");

        let linked = RuntimeRecord {
            version: "0.6.1".into(),
            commit: "c".into(),
            flavor: Flavor::Cpu,
            dir: "0.6.1-cpu-0123456789abcdef01234567".into(),
            server: UnriddenServer::Linked,
            source: None,
            uv: None,
            worker: "w".into(),
        };
        let raw = serde_json::to_value(&linked).unwrap();
        assert_eq!(raw["server"], "linked");
        assert_eq!(
            (&raw["source"], &raw["uv"]),
            (&serde_json::json!(""), &serde_json::json!("")),
            "an older inspan still reads the record"
        );
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct Before {
            version: String,
            commit: String,
            flavor: Flavor,
            dir: String,
            source: String,
            uv: String,
            worker: String,
        }
        assert!(serde_json::from_value::<Before>(raw.clone()).is_ok(), "an older inspan reads a linked record");
        assert_eq!(serde_json::from_value::<RuntimeRecord>(raw).unwrap(), linked);
    }

    #[test]
    fn errors_drop_url_queries() {
        assert_eq!(
            without_query("error sending request for url (https://cdn.example/f?sig=abc&exp=1)"),
            "error sending request for url (https://cdn.example/f"
        );
    }

    async fn downloads_whole(pin: &Artifact) {
        let dir = tempfile::tempdir().unwrap();
        let done = match Manager::new(dir.path().to_path_buf()).fetch(&Job::quiet(), pin, 0).await {
            Ok(done) => done,
            Err(Stop::Failed(e)) => panic!("{e:#}"),
            Err(Stop::Cancelled) => panic!("cancelled"),
        };
        assert_eq!(std::fs::metadata(&done).unwrap().len(), pin.size);
        assert_eq!(hex(&Sha256::digest(std::fs::read(&done).unwrap())), pin.sha256);
    }

    async fn matches_release_checksums(server: UnriddenServer) {
        let workers = Manifest::pinned().runtime(server).workers.clone();
        let release = workers[0].artifact.url.rsplit_once('/').unwrap().0;
        assert!(workers.iter().all(|w| w.artifact.url.rsplit_once('/').unwrap().0 == release));
        let sums = client().get(format!("{release}/SHA256SUMS")).send().await.unwrap().error_for_status().unwrap();
        let sums = sums.bytes().await.unwrap();
        let expected = crate::unridden_pins::checksums_digest(server);
        assert_eq!(hex(&Sha256::digest(&sums)), expected, "the release's SHA256SUMS changed");
        let listed: BTreeMap<&str, &str> = std::str::from_utf8(&sums)
            .unwrap()
            .lines()
            .filter_map(|l| l.split_once("  "))
            .map(|(d, f)| (f, d))
            .collect();
        for w in &workers {
            let name = w.artifact.url.rsplit('/').next().unwrap();
            assert_eq!(listed.get(name).copied(), Some(w.artifact.sha256.as_str()), "{name}");
        }
    }

    #[tokio::test]
    #[ignore = "downloads the Python server's pinned source and uv from GitHub"]
    async fn the_python_servers_source_and_uv_download_and_match_their_digests() {
        let python = Manifest::pinned().python;
        for pin in std::iter::once(&python.source).chain(python.uv.iter().map(|(_, a)| a)) {
            downloads_whole(pin).await;
        }
    }

    #[tokio::test]
    #[ignore = "downloads the pinned release's SHA256SUMS from GitHub"]
    async fn every_pinned_worker_matches_the_release_checksums() {
        matches_release_checksums(UnriddenServer::Linked).await;
    }

    #[tokio::test]
    #[ignore = "downloads the Python server's release SHA256SUMS from GitHub"]
    async fn the_python_servers_workers_match_their_release_checksums() {
        matches_release_checksums(UnriddenServer::Python).await;
    }
}
