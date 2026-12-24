use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};

use crate::auto_update::{self, MayRestart};
use crate::board_update::{Reporter, UpdateJob, UpdateStage, refusal};
use crate::config_edit::Document;
use crate::github_app::Secret;
use crate::release::{self, Checked, REPO, Version};
use crate::unridden::pair::{self, Health};
use crate::{drift, platform, skills, steps};

const HEALTH_WAIT: Duration = Duration::from_secs(45);
const DOWNLOAD_DEADLINE: Duration = Duration::from_secs(300);
const LOCK_PATIENCE: Duration = Duration::from_secs(3);
const FROM_SOURCE: &str = "Run deploy/install.sh --from-source from an up-to-date checkout.";
const SKILLS_WAIT: Duration = Duration::from_secs(60);
const READY_PATIENCE: Duration = Duration::from_secs(60);
const GH_WAIT: Duration = Duration::from_secs(30);

pub struct Opts {
    pub check: bool,
    pub tag: Option<String>,
    pub port: u16,
    pub restart: bool,
    pub state_dir: PathBuf,
    pub progress: Option<Reporter>,
    pub strict_provenance: bool,
    pub token_withheld: bool,
}

pub const DEFAULT_PORT: u16 = 47731;

fn task_port() -> u16 {
    std::env::var("INSPAN_PORT").ok().and_then(|p| p.trim().parse().ok()).unwrap_or(DEFAULT_PORT)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "musl"))]
pub const TARGET: Option<&str> = Some("x86_64-unknown-linux-musl");
#[cfg(all(target_os = "linux", target_arch = "aarch64", target_env = "musl"))]
pub const TARGET: Option<&str> = Some("aarch64-unknown-linux-musl");
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub const TARGET: Option<&str> = Some("x86_64-unknown-linux-gnu");
#[cfg(all(target_os = "linux", target_arch = "aarch64", target_env = "gnu"))]
pub const TARGET: Option<&str> = Some("aarch64-unknown-linux-gnu");
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const TARGET: Option<&str> = Some("aarch64-apple-darwin");
#[cfg(all(windows, target_arch = "x86_64"))]
pub const TARGET: Option<&str> = Some("x86_64-pc-windows-msvc");
#[cfg(not(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64"),
        any(target_env = "musl", target_env = "gnu")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64"),
)))]
pub const TARGET: Option<&str> = None;

pub fn archive_stem(v: &Version, target: &str) -> String {
    format!("{}-{v}-{target}", platform::BIN)
}

pub fn legacy_archive_stem(v: &Version, target: &str) -> String {
    format!("{}-{v}-{target}", platform::LEGACY_BIN)
}

fn with_ext(stem: String, target: &str) -> String {
    let ext = if target.contains("-windows-") { "zip" } else { "tar.gz" };
    format!("{stem}.{ext}")
}

pub fn archive_name(v: &Version, target: &str) -> String {
    with_ext(archive_stem(v, target), target)
}

pub fn legacy_archive_name(v: &Version, target: &str) -> String {
    with_ext(legacy_archive_stem(v, target), target)
}

pub struct Archive {
    pub name: String,
    pub stem: String,
    pub bin: &'static str,
}

pub fn pick_archive(sums: &str, v: &Version, target: &str) -> Archive {
    let legacy = legacy_archive_name(v, target);
    if listed_sum(sums, &archive_name(v, target)).is_none() && listed_sum(sums, &legacy).is_some() {
        return Archive { name: legacy, stem: legacy_archive_stem(v, target), bin: platform::LEGACY_BIN };
    }
    Archive { name: archive_name(v, target), stem: archive_stem(v, target), bin: platform::BIN }
}

pub fn reports_version(says: &str, v: &Version) -> bool {
    [platform::BIN, platform::LEGACY_BIN].iter().any(|bin| says == format!("{bin} {v}"))
}

pub fn listed_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.trim_end().split_once(char::is_whitespace)?;
        let file = file.trim_start();
        let file = file.strip_prefix('*').unwrap_or(file);
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

pub fn verify_sum(bytes: &[u8], sums: &str, name: &str) -> Result<()> {
    let want = listed_sum(sums, name).ok_or_else(|| anyhow!("{name} is not listed in SHA256SUMS"))?;
    let got: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if got != want {
        bail!("checksum mismatch for {name}: SHA256SUMS says {want}, the download is {got}");
    }
    Ok(())
}

pub fn cargo_build(exe: &Path) -> bool {
    let mut up = exe.ancestors().skip(1);
    let profile = up.next().and_then(|p| p.file_name()).and_then(|n| n.to_str());
    let in_target = exe.ancestors().any(|a| a.file_name().is_some_and(|n| n == "target"));
    matches!(profile, Some("release" | "debug" | "dist")) && in_target
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch> {
        let mut b = [0u8; 8];
        let _ = getrandom::fill(&mut b);
        let tag: String = b.iter().map(|x| format!("{x:02x}")).collect();
        let dir = std::env::temp_dir().join(format!("inspan-update-{tag}"));
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        platform::private_dir(&dir)?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn fetch(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let run = async {
        let resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| e.without_url())
            .with_context(|| format!("download failed: {url}"))?;
        if !resp.status().is_success() {
            bail!("download failed: {url} answered {}", resp.status());
        }
        Ok(resp.bytes().await.map_err(|e| e.without_url()).with_context(|| format!("download failed: {url}"))?.to_vec())
    };
    tokio::time::timeout(DOWNLOAD_DEADLINE, run)
        .await
        .map_err(|_| anyhow!("download of {url} took longer than {}s", DOWNLOAD_DEADLINE.as_secs()))?
}

async fn quiet(cmd: &str, args: &[&str]) -> Option<std::process::Output> {
    gh_like(cmd, args, None).await
}

fn quiet_command(cmd: &str, args: &[&str]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(cmd);
    command.args(args).stdin(Stdio::null()).env("GH_PROMPT_DISABLED", "1").env_remove(crate::github_app::THREAD_ENV);
    command
}

async fn gh_like(cmd: &str, args: &[&str], token: Option<&Secret>) -> Option<std::process::Output> {
    let mut command = quiet_command(cmd, args);
    if let Some(token) = token {
        command.env("GH_TOKEN", token.expose());
    }
    command.output().await.ok()
}

async fn ok(cmd: &str, args: &[&str]) -> bool {
    quiet(cmd, args).await.is_some_and(|o| o.status.success())
}

async fn app_token() -> Option<Secret> {
    let (owner, name) = crate::github_app::split_repo(REPO)?;
    match crate::github_app::own_call_token(owner, &[name]).await {
        Ok(token) => token,
        Err(reason) => {
            println!("{}", crate::github_app::fallback_line(&reason, "gh uses your own GitHub login"));
            None
        }
    }
}

const OLD_GH: &str = "unknown command \"attestation\"";
const AUTH_TOKEN: [&str; 4] = ["auth", "token", "--hostname", "github.com"];

/// Whether this process has a GitHub token that the detached update won't get. On Windows the
/// update runs as a scheduled task, with the same user environment as the service's own task.
pub(crate) fn update_loses_token() -> bool {
    !cfg!(windows) && crate::github_app::token_in_env()
}

#[derive(Clone, Copy)]
enum NoCheck {
    Login,
    Command,
}

impl NoCheck {
    fn skipped(self) -> &'static str {
        match self {
            NoCheck::Login => "gh is missing or not signed in; skipped the provenance check (gh attestation verify).",
            NoCheck::Command => {
                "gh has no attestation command (it came in gh 2.49.0); skipped the provenance check. Upgrade gh to check it."
            }
        }
    }

    fn refused(self, terminal_has_login: bool, local: bool) -> anyhow::Error {
        let (missing, fix) = self.missing();
        let next_step = match self {
            NoCheck::Login if terminal_has_login => {
                return anyhow!(
                    "the service's GitHub login is a GH_TOKEN or GITHUB_TOKEN, which a board update does not receive, \
                     and gh has no login of its own, so the provenance check cannot run; run `{} update` in a terminal",
                    platform::BIN
                );
            }
            _ if !local => {
                return anyhow!(
                    "{missing}, so the provenance check cannot run; {fix}, or run `{} update` in a terminal",
                    platform::BIN
                );
            }
            NoCheck::Login => "Install gh and run gh auth login, then update again.",
            NoCheck::Command => "Upgrade gh, then update again.",
        };
        refusal(format!("{missing}, so this release's build provenance cannot be checked"), next_step)
    }

    fn missing(self) -> (&'static str, &'static str) {
        match self {
            NoCheck::Login => ("gh is missing or not signed in", "install gh and run gh auth login"),
            NoCheck::Command => ("gh has no attestation command (it came in gh 2.49.0)", "upgrade gh"),
        }
    }

    fn unattended(self) -> String {
        let (missing, fix) = match self {
            NoCheck::Login if update_loses_token() => (
                "an automatic update does not receive GH_TOKEN or GITHUB_TOKEN, and gh is missing or has no login of its own",
                "install gh and run gh auth login",
            ),
            _ => self.missing(),
        };
        format!("{missing}, so a release's build provenance cannot be checked; {fix}")
    }
}

async fn has_own_login() -> bool {
    let mut gh = quiet_command("gh", &AUTH_TOKEN);
    if !cfg!(windows) {
        crate::github_app::TOKENS.iter().for_each(|k| {
            gh.env_remove(k);
        });
    }
    gh.kill_on_drop(true).output().await.is_ok_and(|o| o.status.success())
}

async fn missing_for_provenance() -> Option<NoCheck> {
    let help = quiet_command("gh", &["attestation", "verify", "--help"]).kill_on_drop(true).output().await;
    match help {
        Err(_) => return Some(NoCheck::Login),
        Ok(o) if String::from_utf8_lossy(&o.stderr).contains(OLD_GH) => return Some(NoCheck::Command),
        Ok(_) => {}
    }
    if has_own_login().await {
        return None;
    }
    let (owner, name) = crate::github_app::split_repo(REPO)?;
    let app = crate::github_app::call_token_without_env(owner, &[name]).await;
    (!matches!(app, Ok(Some(_)))).then_some(NoCheck::Login)
}

/// Why an automatic update could not check a release's build provenance here, judged with the
/// GitHub logins that the update's own process will have.
pub(crate) async fn cannot_verify() -> Option<String> {
    match tokio::time::timeout(GH_WAIT, missing_for_provenance()).await {
        Ok(missing) => missing.map(NoCheck::unattended),
        Err(_) => Some(format!(
            "gh did not answer in {}s, so a release's build provenance cannot be checked",
            GH_WAIT.as_secs()
        )),
    }
}

async fn verify_provenance(file: &Path, release: Option<&Version>) -> Result<Option<NoCheck>> {
    let path = file.to_string_lossy();
    let mut verify = vec!["attestation", "verify", path.as_ref(), "-R", REPO];
    let source;
    let workflow;
    if let Some(version) = release {
        source = format!("refs/tags/{}", version.tag());
        workflow = format!("{REPO}/.github/workflows/release.yml");
        verify.extend(["--source-ref", &source, "--signer-workflow", &workflow]);
    }
    let mut out = None;
    if let Some(token) = app_token().await {
        out = gh_like("gh", &verify, Some(&token)).await;
    }
    if !out.as_ref().is_some_and(|o| o.status.success()) {
        if ok("gh", &AUTH_TOKEN).await {
            out = quiet("gh", &verify).await;
        } else if out.is_none() {
            return Ok(Some(NoCheck::Login));
        }
    }
    let out = out.ok_or_else(|| anyhow!("could not run gh attestation verify"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains(OLD_GH) {
            return Ok(Some(NoCheck::Command));
        }
        bail!(
            "gh attestation verify failed for {}: {}",
            file.file_name().unwrap_or_default().to_string_lossy(),
            err.trim()
        );
    }
    println!("Provenance OK: the archive has a build attestation from {REPO}");
    Ok(None)
}

fn tar_program() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        root.join("System32").join("tar.exe")
    } else {
        PathBuf::from("tar")
    }
}

async fn extract(archive: &Path, into: &Path) -> Result<()> {
    let flags = if cfg!(windows) { "-xf" } else { "-xzf" };
    let out = tokio::process::Command::new(tar_program())
        .arg(flags)
        .arg(archive)
        .arg("-C")
        .arg(into)
        .stdin(Stdio::null())
        .output()
        .await
        .context("could not run tar to unpack the release")?;
    if !out.status.success() {
        bail!("tar could not unpack {}: {}", archive.display(), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

pub(crate) async fn reported_version(bin: &Path) -> Result<String> {
    let out = tokio::process::Command::new(bin)
        .arg("--version")
        .env(release::NO_CHECK_ENV, "1")
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .output()
        .await
        .with_context(|| format!("could not run {}", bin.display()))?;
    if !out.status.success() {
        bail!("{} --version failed; is it the right build for this machine?", bin.display());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub async fn served_version(port: u16) -> Option<String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()
        .ok()?;
    let v: serde_json::Value =
        client.get(format!("http://127.0.0.1:{port}/healthz")).send().await.ok()?.json().await.ok()?;
    v["version"].as_str().map(str::to_string)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Manager {
    Systemd,
    Launchd,
    Task,
}

const UNIT: &str = "inspan.service";
const LABEL: &str = "com.ottoops.inspan";
const TASK: &str = "inspan";
const LEGACY_UNIT: &str = "t3-codemode.service";
const LEGACY_LABEL: &str = "com.ottoops.t3-codemode";
const LEGACY_TASK: &str = "t3-codemode";
const TASK_END_WAIT: Duration = Duration::from_secs(10);

#[cfg(unix)]
fn uid() -> u32 {
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn uid() -> u32 {
    0
}

type Step = (&'static str, Vec<String>);

fn step(cmd: &'static str, args: &[&str]) -> Step {
    (cmd, args.iter().map(|a| a.to_string()).collect())
}

fn shown(s: &Step) -> String {
    std::iter::once(s.0.to_string()).chain(s.1.iter().cloned()).collect::<Vec<_>>().join(" ")
}

fn powershell(script: &str) -> Step {
    let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {script}");
    step("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script])
}

impl Manager {
    fn here() -> Option<Manager> {
        if cfg!(target_os = "linux") {
            Some(Manager::Systemd)
        } else if cfg!(target_os = "macos") {
            Some(Manager::Launchd)
        } else if cfg!(windows) {
            Some(Manager::Task)
        } else {
            None
        }
    }

    fn job(uid: u32) -> String {
        format!("gui/{uid}/{LABEL}")
    }

    fn legacy_job(uid: u32) -> String {
        format!("gui/{uid}/{LEGACY_LABEL}")
    }

    fn probe(self, uid: u32) -> Step {
        match self {
            Manager::Systemd => step("systemctl", &["--user", "is-active", "--quiet", UNIT]),
            Manager::Launchd => step("launchctl", &["print", &Manager::job(uid)]),
            Manager::Task => powershell(&format!("(Get-ScheduledTask -TaskName '{TASK}').State")),
        }
    }

    fn restart_steps(self, uid: u32) -> Vec<Step> {
        match self {
            Manager::Systemd => vec![step("systemctl", &["--user", "restart", UNIT])],
            Manager::Launchd => vec![step("launchctl", &["kickstart", "-k", &Manager::job(uid)])],
            Manager::Task => vec![step("schtasks", &["/End", "/TN", TASK]), step("schtasks", &["/Run", "/TN", TASK])],
        }
    }

    fn restart_hint(self, uid: u32) -> String {
        self.restart_steps(uid).iter().map(shown).collect::<Vec<_>>().join("; ")
    }

    fn stop_hint(self, uid: u32) -> String {
        match self {
            Manager::Systemd => format!("systemctl --user stop {UNIT}"),
            Manager::Launchd => format!("launchctl kill TERM {}", Manager::job(uid)),
            Manager::Task => format!("schtasks /End /TN {TASK}"),
        }
    }

    fn drains(self) -> bool {
        self == Manager::Systemd
    }
}

fn launchd_field<'a>(print: &'a str, key: &str) -> Option<&'a str> {
    print.lines().find_map(|l| {
        let top = l.strip_prefix('\t').filter(|r| !r.starts_with(char::is_whitespace))?;
        top.strip_prefix(key)?.strip_prefix(" = ").map(str::trim)
    })
}

fn launchd_program(print: &str) -> Option<PathBuf> {
    let first_arg = || {
        let mut lines = print.lines().skip_while(|l| l.trim_end() != "\targuments = {");
        lines.nth(1).map(str::trim).filter(|a| !a.is_empty() && *a != "}")
    };
    launchd_field(print, "program").or_else(first_arg).map(PathBuf::from)
}

fn systemd_exec_path(show: &str) -> Option<PathBuf> {
    let path = show.split_once("path=")?.1.split(" ;").next()?.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn launchd_running(print: &str) -> bool {
    launchd_field(print, "state") == Some("running")
}

fn launchd_pid(print: &str) -> Option<u32> {
    launchd_field(print, "pid")?.parse().ok().filter(|p| *p > 0)
}

async fn run_step(s: &Step) -> Option<std::process::Output> {
    let args: Vec<&str> = s.1.iter().map(String::as_str).collect();
    quiet(s.0, &args).await
}

async fn manager() -> Option<Manager> {
    let m = Manager::here()?;
    let installed = match m {
        Manager::Systemd => ok("systemctl", &["--user", "cat", UNIT]).await,
        Manager::Launchd => ok("launchctl", &["print", &Manager::job(uid())]).await,
        Manager::Task => ok("schtasks", &["/Query", "/TN", TASK]).await,
    };
    installed.then_some(m)
}

pub(crate) fn restart_drains() -> bool {
    Manager::here().is_some_and(Manager::drains)
}

async fn active(m: Manager) -> bool {
    let Some(out) = run_step(&m.probe(uid())).await.filter(|o| o.status.success()) else { return false };
    let text = String::from_utf8_lossy(&out.stdout);
    match m {
        Manager::Systemd => true,
        Manager::Launchd => launchd_running(&text),
        Manager::Task => text.trim() == "Running",
    }
}

async fn service_pid(m: Manager) -> Option<u32> {
    match m {
        Manager::Systemd => {
            let out = quiet("systemctl", &["--user", "show", "-p", "MainPID", "--value", UNIT]).await?;
            if !out.status.success() {
                return None;
            }
            String::from_utf8_lossy(&out.stdout).trim().parse().ok().filter(|p| *p > 0)
        }
        Manager::Launchd => {
            let out = run_step(&m.probe(uid())).await.filter(|o| o.status.success())?;
            launchd_pid(&String::from_utf8_lossy(&out.stdout))
        }
        Manager::Task => None,
    }
}

async fn service_exe(m: Manager) -> Option<PathBuf> {
    match m {
        Manager::Systemd | Manager::Launchd => platform::process_exe(service_pid(m).await?),
        Manager::Task => task_exe().await,
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_addr(hex: &str) -> Option<std::net::IpAddr> {
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        8 => u32::from_str_radix(hex, 16).ok().map(|v| std::net::Ipv4Addr::from(v.to_ne_bytes()).into()),
        32 => {
            let mut bytes = [0u8; 16];
            for (i, chunk) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let w = u32::from_str_radix(&hex[i * 8..(i + 1) * 8], 16).ok()?;
                *chunk = w.to_ne_bytes();
            }
            Some(std::net::Ipv6Addr::from(bytes).into())
        }
        _ => None,
    }
}

#[cfg(any(target_os = "linux", test))]
fn proc_listen_inode(table: &str, port: u16) -> Option<u64> {
    let mut exact = None;
    let mut wildcard = None;
    for line in table.lines().skip(1) {
        let mut cols = line.split_whitespace();
        let Some(local) = cols.nth(1) else { continue };
        let Some(state) = cols.nth(1) else { continue };
        if !state.eq_ignore_ascii_case("0A") {
            continue;
        }
        let Some((addr, hex_port)) = local.split_once(':') else { continue };
        if u16::from_str_radix(hex_port, 16).ok() != Some(port) {
            continue;
        }
        let Some(ip) = parse_proc_addr(addr) else { continue };
        let Some(inode) = cols.nth(5).and_then(|s| s.parse::<u64>().ok()).filter(|i| *i > 0) else {
            continue;
        };
        let is_exact = match ip {
            std::net::IpAddr::V4(v4) => v4 == std::net::Ipv4Addr::LOCALHOST,
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped() == Some(std::net::Ipv4Addr::LOCALHOST),
        };
        if is_exact {
            if exact.is_some_and(|prev| prev != inode) {
                return None;
            }
            exact = Some(inode);
        } else if ip.is_unspecified() {
            wildcard = Some(if wildcard.is_some_and(|prev| prev != inode) { 0 } else { inode });
        }
    }
    exact.or_else(|| wildcard.filter(|i| *i > 0))
}

#[cfg(target_os = "linux")]
fn proc_socket_pid(inode: u64) -> Option<u32> {
    let want = format!("socket:[{inode}]");
    let want = std::ffi::OsStr::new(&want);
    let mut found = None;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()).filter(|p| *p > 0) else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else { continue };
        for fd in fds.flatten() {
            if std::fs::read_link(fd.path()).is_ok_and(|p| p.as_os_str() == want) {
                if found.is_some_and(|prev| prev != pid) {
                    return None;
                }
                found = Some(pid);
                break;
            }
        }
    }
    found
}

#[cfg(any(target_os = "macos", windows, test))]
fn unique_pid(output: &str) -> Option<u32> {
    let mut found = None;
    for line in output.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let pid: u32 = line.parse().ok().filter(|p| *p > 0)?;
        if found.is_some_and(|prev| prev != pid) {
            return None;
        }
        found = Some(pid);
    }
    found
}

#[cfg(target_os = "linux")]
async fn listener_pid(port: u16) -> Option<u32> {
    let inode = std::fs::read_to_string("/proc/net/tcp")
        .ok()
        .and_then(|t| proc_listen_inode(&t, port))
        .or_else(|| std::fs::read_to_string("/proc/net/tcp6").ok().and_then(|t| proc_listen_inode(&t, port)))?;
    proc_socket_pid(inode)
}

#[cfg(target_os = "macos")]
async fn listener_pid(port: u16) -> Option<u32> {
    let out = quiet("lsof", &["-nP", &format!("-iTCP@127.0.0.1:{port}"), "-sTCP:LISTEN", "-t"]).await?;
    out.status.success().then(|| unique_pid(&String::from_utf8_lossy(&out.stdout)))?
}

#[cfg(windows)]
async fn listener_pid(port: u16) -> Option<u32> {
    let out = run_step(&powershell(&format!(
        "(Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort {port} -State Listen -ErrorAction SilentlyContinue).OwningProcess"
    )))
    .await?;
    out.status.success().then(|| unique_pid(&String::from_utf8_lossy(&out.stdout)))?
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
async fn listener_pid(_port: u16) -> Option<u32> {
    None
}

fn scheduler_parent_probe(pid: u32) -> Step {
    powershell(&format!(
        "$p = (Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').ParentProcessId; \
         $s = (Get-CimInstance Win32_Service -Filter 'Name=''Schedule''').ProcessId; \
         if ($p -and $s) {{ $p -eq $s }}"
    ))
}

async fn started_by_scheduler(pid: u32) -> Option<bool> {
    let out = run_step(&scheduler_parent_probe(pid)).await.filter(|o| o.status.success())?;
    match String::from_utf8_lossy(&out.stdout).trim() {
        "True" => Some(true),
        "False" => Some(false),
        _ => None,
    }
}

fn matches_task_exe(proc_exe: &Path, launch: &Path) -> bool {
    let proc_exe = canonical(proc_exe.to_path_buf());
    proc_exe == canonical(launch.to_path_buf()) || proc_exe == canonical(sibling(launch, ".old"))
}

enum ListenerOwner {
    Service,
    Other,
    Unknown,
}

async fn listener_owner(m: Manager, port: u16, launch: &Path) -> ListenerOwner {
    let Some(listener) = listener_pid(port).await else { return ListenerOwner::Unknown };
    match m {
        Manager::Systemd | Manager::Launchd => match service_pid(m).await {
            Some(svc) if svc == listener => ListenerOwner::Service,
            Some(_) => ListenerOwner::Other,
            None => ListenerOwner::Unknown,
        },
        Manager::Task => match platform::process_exe(listener) {
            Some(proc_exe) if matches_task_exe(&proc_exe, launch) => match started_by_scheduler(listener).await {
                Some(true) => ListenerOwner::Service,
                Some(false) => ListenerOwner::Other,
                None => ListenerOwner::Unknown,
            },
            Some(_) => ListenerOwner::Other,
            None => ListenerOwner::Unknown,
        },
    }
}

async fn task_exe() -> Option<PathBuf> {
    let out = run_step(&powershell(&format!("(Get-ScheduledTask -TaskName '{TASK}').Actions[0].Execute"))).await?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !path.is_empty()).then(|| PathBuf::from(path))
}

async fn launch_exe(m: Manager) -> Option<PathBuf> {
    match m {
        Manager::Systemd => {
            let out = quiet("systemctl", &["--user", "show", "-p", "ExecStart", "--value", UNIT]).await?;
            out.status.success().then(|| systemd_exec_path(&String::from_utf8_lossy(&out.stdout)))?
        }
        Manager::Launchd => {
            let out = run_step(&m.probe(uid())).await.filter(|o| o.status.success())?;
            launchd_program(&String::from_utf8_lossy(&out.stdout))
        }
        Manager::Task => task_exe().await,
    }
}

async fn restart(m: Manager) -> Result<()> {
    let steps = m.restart_steps(uid());
    let last = steps.len() - 1;
    for (i, s) in steps.iter().enumerate() {
        let out = run_step(s).await.ok_or_else(|| anyhow!("could not run {}", s.0))?;
        if i < last {
            let start = Instant::now();
            while active(m).await && start.elapsed() < TASK_END_WAIT {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            continue;
        }
        if !out.status.success() {
            bail!("{} failed: {}", shown(s), String::from_utf8_lossy(&out.stderr).trim());
        }
    }
    Ok(())
}

async fn await_version(m: Manager, port: u16, want: &str) -> Result<Duration> {
    let start = Instant::now();
    let mut down = 0;
    loop {
        if served_version(port).await.as_deref() == Some(want) {
            return Ok(start.elapsed());
        }
        down = if active(m).await { 0 } else { down + 1 };
        if down >= 3 {
            bail!("the service stopped before it reported {want} on 127.0.0.1:{port}");
        }
        if start.elapsed() > HEALTH_WAIT {
            bail!("the service did not report {want} on 127.0.0.1:{port} within {}s", HEALTH_WAIT.as_secs());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

pub(crate) fn plain(p: &Path) -> String {
    let s = p.display().to_string();
    match (s.strip_prefix(r"\\?\UNC\"), s.strip_prefix(r"\\?\")) {
        (Some(unc), _) => format!(r"\\{unc}"),
        (None, Some(local)) => local.to_string(),
        (None, None) => s,
    }
}

fn manual_steps(m: Manager, exe: &Path, old: &Path) -> Option<(String, String)> {
    let (exe, old) = (plain(exe), plain(old));
    let kick = m.restart_hint(uid());
    match m {
        Manager::Systemd => None,
        Manager::Launchd => Some((kick.clone(), format!("mv '{old}' '{exe}' && {kick}"))),
        Manager::Task => Some((
            kick,
            format!(
                "schtasks /End /TN {TASK}; Move-Item -Force -LiteralPath '{old}' -Destination '{exe}'; schtasks /Run /TN {TASK}"
            ),
        )),
    }
}

fn unit_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| platform::home().join(".config"))
        .join("systemd")
        .join("user")
}

fn unit_path() -> PathBuf {
    unit_dir().join(UNIT)
}

const SHIPPED_UNIT: &[u8] = include_bytes!("../deploy/inspan.service");
const SHIPPED_PLIST: &str = include_str!("../deploy/com.ottoops.inspan.plist");

fn unit_changed(local: &[u8], packaged: &[u8], shipped: &[u8]) -> bool {
    packaged != shipped && local != packaged
}

fn save_unit(packaged: &Path, state_dir: &Path) -> Result<Option<PathBuf>> {
    let Ok(new) = std::fs::read(packaged) else { return Ok(None) };
    let Ok(local) = std::fs::read(unit_path()) else { return Ok(None) };
    if !unit_changed(&local, &new, SHIPPED_UNIT) {
        return Ok(None);
    }
    std::fs::create_dir_all(state_dir).with_context(|| format!("creating {}", state_dir.display()))?;
    let copy = state_dir.join(UNIT);
    std::fs::write(&copy, &new).with_context(|| format!("writing {}", copy.display()))?;
    Ok(Some(copy))
}

#[derive(Debug)]
pub(crate) struct UpdateLock(std::fs::File);

impl Drop for UpdateLock {
    fn drop(&mut self) {
        // Unlock explicitly before closing so a sibling thread's forked child
        // that transiently inherited this fd cannot keep the flock held.
        let _ = self.0.unlock();
    }
}

pub(crate) fn try_lock_updates(state_dir: &Path) -> Result<Option<UpdateLock>> {
    std::fs::create_dir_all(state_dir).with_context(|| format!("creating {}", state_dir.display()))?;
    let path = update_lock_path(state_dir);
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(UpdateLock(f))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e).with_context(|| format!("locking {}", path.display())),
    }
}

pub(crate) fn update_lock_held(state_dir: &Path) -> Result<bool> {
    Ok(try_lock_updates(state_dir)?.is_none())
}

fn update_lock_path(state_dir: &Path) -> PathBuf {
    state_dir.join("update.lock")
}

fn lock_updates(state_dir: &Path) -> Result<UpdateLock> {
    try_lock_updates(state_dir)?.ok_or_else(|| {
        refusal(
            format!("another {} update is running (it holds {})", platform::BIN, update_lock_path(state_dir).display()),
            "Update again when that one finishes.",
        )
    })
}

async fn lock_updates_patiently(state_dir: &Path) -> Result<UpdateLock> {
    let started = Instant::now();
    loop {
        match lock_updates(state_dir) {
            Err(_) if started.elapsed() < LOCK_PATIENCE => tokio::time::sleep(Duration::from_millis(100)).await,
            r => return r,
        }
    }
}

pub(crate) fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

struct Swap {
    exe: PathBuf,
    old: PathBuf,
}

impl Swap {
    fn install(exe: &Path, new: &Path) -> Result<Swap> {
        let old = sibling(exe, ".old");
        let staged = sibling(exe, ".new");
        let _ = std::fs::remove_file(&old);
        std::fs::copy(new, &staged).with_context(|| format!("writing {}", staged.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
        }
        #[cfg(unix)]
        {
            if std::fs::hard_link(exe, &old).is_err() {
                std::fs::copy(exe, &old).with_context(|| format!("backing up {}", exe.display()))?;
            }
            if let Err(e) = std::fs::rename(&staged, exe) {
                let _ = std::fs::remove_file(&staged);
                let _ = std::fs::remove_file(&old);
                return Err(e).with_context(|| format!("putting the new binary at {}", exe.display()));
            }
        }
        #[cfg(not(unix))]
        {
            std::fs::rename(exe, &old).with_context(|| format!("moving {} aside", exe.display()))?;
            if let Err(e) = std::fs::rename(&staged, exe) {
                let _ = std::fs::rename(&old, exe);
                let _ = std::fs::remove_file(&staged);
                return Err(e).with_context(|| format!("putting the new binary at {}", exe.display()));
            }
        }
        Ok(Swap { exe: exe.to_path_buf(), old })
    }

    #[cfg(unix)]
    fn roll_back(&self) -> Result<()> {
        std::fs::rename(&self.old, &self.exe).with_context(|| format!("restoring {}", self.exe.display()))
    }

    #[cfg(not(unix))]
    fn roll_back(&self) -> Result<()> {
        let failed = sibling(&self.exe, ".failed");
        let _ = std::fs::remove_file(&failed);
        std::fs::rename(&self.exe, &failed).with_context(|| format!("moving {} aside", self.exe.display()))?;
        std::fs::rename(&self.old, &self.exe).with_context(|| format!("restoring {}", self.exe.display()))?;
        let _ = std::fs::remove_file(&failed);
        Ok(())
    }

    fn finish(&self) {
        let _ = std::fs::remove_file(&self.old);
    }
}

fn skills_managed() -> Result<Option<skills::Paths>> {
    let paths = skills::Paths::from_env()?;
    Ok(paths.load_manifest()?.is_some().then_some(paths))
}

fn skills_behind() -> Result<bool> {
    let Some(paths) = skills_managed()? else { return Ok(false) };
    let bundle = skills::Bundle::embedded();
    let st = skills::status(&paths, &bundle)?;
    let ahead = st.installed.as_deref().is_some_and(|i| drift::newer(i, &bundle.release));
    Ok(ahead || !drift::current(&st, &steps::check(&steps::Env::from_env()?, &bundle)?))
}

fn offer_take_over() -> Result<()> {
    let paths = skills::Paths::from_env()?;
    if let Some(f) = skills::status(&paths, &skills::Bundle::embedded())?.foreign {
        println!(
            "The workflow skills in {} came from {}, so inspan left them alone. To have inspan keep them current: inspan skills install --take-over",
            paths.dir.display(),
            f.tool
        );
    }
    Ok(())
}

async fn mcp_update(exe: &Path) {
    let done = tokio::process::Command::new(exe)
        .arg("mcp-update")
        .env(release::NO_CHECK_ENV, "1")
        .stdin(Stdio::null())
        .status()
        .await;
    if !done.as_ref().is_ok_and(|s| s.success()) {
        eprintln!("warn: could not bring the MCP entries up to date; run: inspan mcp-update");
    }
}

async fn sync_skills(exe: &Path, release: &Version) -> Result<()> {
    if skills_managed()?.is_none() {
        mcp_update(exe).await;
        return offer_take_over();
    }
    let done = tokio::process::Command::new(exe)
        .args(["skills", "update"])
        .env(release::NO_CHECK_ENV, "1")
        .stdin(Stdio::null())
        .status()
        .await
        .with_context(|| format!("could not run {} skills update", exe.display()))?;
    if !done.success() {
        bail!(
            "inspan {release} is installed, but its skills update failed; fix what it printed, then run: inspan skills update"
        );
    }
    Ok(())
}

async fn refresh_drift(port: u16, serving: &Version) {
    if served_version(port).await != Some(serving.to_string()) {
        return;
    }
    if !recheck_skills(port).await {
        eprintln!(
            "warn: the service on 127.0.0.1:{port} did not recheck its skills, so the board may show them out of date until it restarts"
        );
    }
}

async fn recheck_skills(port: u16) -> bool {
    let Ok(env) = steps::Env::from_env() else { return false };
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build();
    let Ok(client) = client else { return false };
    let url = format!("http://127.0.0.1:{port}/reload");
    let mut path = Document::location(&env.user_config()).to_string_lossy().into_owned();
    for _ in 0..2 {
        let Ok(r) = client.post(&url).json(&serde_json::json!({"path": path})).send().await else { return false };
        if r.status().is_success() {
            return true;
        }
        if r.status() != reqwest::StatusCode::CONFLICT {
            return false;
        }
        let Ok(v) = r.json::<serde_json::Value>().await else { return false };
        let Some(own) = v["workflowPath"].as_str() else { return false };
        path = own.to_string();
    }
    false
}

type AgentEntries = std::collections::BTreeMap<PathBuf, Option<std::collections::BTreeSet<String>>>;

fn agent_entries() -> AgentEntries {
    let Ok(env) = steps::Env::from_env() else { return Default::default() };
    let names = |folder: &Path| match std::fs::read_dir(folder) {
        Ok(list) => list.map(|e| e.ok().map(|e| e.file_name().to_string_lossy().to_lowercase())).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Default::default()),
        Err(_) => None,
    };
    crate::agent_link::Agent::all(&env)
        .into_iter()
        .map(|a| {
            let had = names(&a.folder);
            (a.folder, had)
        })
        .collect()
}

fn unlink_created(dir: &Path, created: &[String], before: &AgentEntries) {
    let Ok(env) = steps::Env::from_env() else { return };
    for agent in crate::agent_link::Agent::all(&env) {
        let Some(Some(had)) = before.get(&agent.folder) else { continue };
        let fresh = created.iter().filter(|n| !had.contains(&n.to_lowercase()));
        crate::agent_link::unlink_gone(&agent, dir, fresh.map(String::as_str));
    }
}

fn up_to_date(current: &Version, published: &Version) -> String {
    if published < current {
        format!("inspan {current} is up to date (newer than the latest published release, {published}).")
    } else {
        format!("inspan {current} is up to date (latest release: {published}).")
    }
}

fn restart_hint(found: Option<Manager>) -> String {
    found.map(|m| m.restart_hint(uid())).unwrap_or_else(|| platform::SERVICE.restart.to_string())
}

fn canonical(p: PathBuf) -> PathBuf {
    p.canonicalize().unwrap_or(p)
}

async fn restart_stale(o: &Opts, current: &Version, exe: &Path, automatic: Option<&Reporter>) -> Result<bool> {
    let Some(served) = served_version(o.port).await else { return Ok(false) };
    if served == current.to_string() {
        return Ok(false);
    }
    let port = o.port;
    let found = manager().await;
    let hint = restart_hint(found);
    if Version::parse(&served).is_none_or(|v| v > *current) {
        bail!(
            "an inspan {served} answers on 127.0.0.1:{port}, but this is inspan {current}; run the inspan the service runs, or restart the service on this one: {hint}"
        );
    }
    let Some(m) = found.filter(|_| o.restart) else {
        bail!(
            "the service on 127.0.0.1:{port} still runs inspan {served}, not {current}; restart it to run {current}: {hint}"
        );
    };
    if !active(m).await {
        bail!(
            "an inspan {served} answers on 127.0.0.1:{port}, but the service is not running; stop that inspan, then start the service: {hint}"
        );
    }
    let exe = canonical(exe.to_path_buf());
    let runs = launch_exe(m)
        .await
        .ok_or_else(|| anyhow!("could not tell which binary the service starts; restart it ({hint}), then update"))?;
    if canonical(runs.clone()) != exe {
        bail!(
            "the service runs {}, but this is {}; run `{} update` instead, or restart the service: {hint}",
            runs.display(),
            exe.display(),
            runs.display()
        );
    }
    match listener_owner(m, port, &runs).await {
        ListenerOwner::Service => {}
        ListenerOwner::Other => bail!(
            "an inspan {served} answers on 127.0.0.1:{port}, but that listener is not the service; stop it, or pass the service's port with --port (or restart the service: {hint})"
        ),
        ListenerOwner::Unknown => bail!(
            "an inspan {served} answers on 127.0.0.1:{port}, but could not tell whether that listener is the service; pass the service's port with --port, or restart the service: {hint}"
        ),
    }
    if !may_restart(o, automatic, current).await? {
        return Ok(false);
    }
    println!("The service still runs inspan {served}; restarting it on {current}.");
    let restarted = match restart(m).await {
        Ok(()) => await_version(m, port, &current.to_string()).await,
        Err(e) => Err(e),
    };
    let took = restarted.with_context(|| {
        format!(
            "restart the service with {hint}; check it with {} and its logs at {}",
            platform::SERVICE.status,
            platform::SERVICE.logs
        )
    })?;
    println!("The service answered on inspan {current} in {:.1}s.", took.as_secs_f64());
    Ok(true)
}

fn own_exe() -> Result<PathBuf> {
    let exe = canonical(std::env::current_exe()?);
    let installed = canonical(platform::installed_exe());
    if exe == canonical(platform::legacy_exe()) && exe != installed && installed.is_file() && !legacy_service_present()
    {
        return Ok(installed);
    }
    Ok(exe)
}

fn legacy_service_present() -> bool {
    platform::legacy_service_file().is_some_and(|f| f.exists())
}

async fn legacy_manager() -> Option<Manager> {
    if cfg!(target_os = "linux") {
        ok("systemctl", &["--user", "cat", LEGACY_UNIT]).await.then_some(Manager::Systemd)
    } else if cfg!(target_os = "macos") {
        (legacy_service_present() || ok("launchctl", &["print", &Manager::legacy_job(uid())]).await)
            .then_some(Manager::Launchd)
    } else if cfg!(windows) {
        ok("schtasks", &["/Query", "/TN", LEGACY_TASK]).await.then_some(Manager::Task)
    } else {
        None
    }
}

fn agent_dir() -> PathBuf {
    platform::home().join("Library").join("LaunchAgents")
}

fn mac_logs() -> PathBuf {
    platform::home().join("Library").join("Logs").join(platform::BIN)
}

fn task_log() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| platform::home().join("AppData").join("Local"))
        .join(platform::BIN)
        .join("logs")
        .join(format!("{}.log", platform::BIN))
}

pub fn render_plist(home: &Path, exe: &Path, logs: &Path) -> Result<String> {
    let [home, exe, logs] = [home, exe, logs].map(plain);
    for v in [&home, &exe, &logs] {
        if v.contains(['&', '<', '>', '|', '\\']) {
            bail!("the path {v} has a character the launchd plist cannot carry (& < > | \\)");
        }
    }
    Ok(SHIPPED_PLIST.replace("@BIN@", &exe).replace("@LOGS@", &logs).replace("@HOME@", &home))
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn register_task_script(exe: &Path, log: &Path) -> String {
    let exe = plain(exe);
    let dir = exe.rsplit_once(['\\', '/']).map(|(d, _)| d).unwrap_or_default();
    let args = format!("serve --log-file \"{}\"", plain(log));
    format!(
        "$ErrorActionPreference = 'Stop'; \
         $user = \"$env:USERDOMAIN\\$env:USERNAME\"; \
         $action = New-ScheduledTaskAction -Execute {} -Argument {} -WorkingDirectory {}; \
         $atLogon = New-ScheduledTaskTrigger -AtLogOn -User $user; \
         $every5Minutes = New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 5); \
         $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited; \
         $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable \
         -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1); \
         Register-ScheduledTask -TaskName '{TASK}' -Action $action -Trigger @($atLogon, $every5Minutes) -Principal $principal \
         -Settings $settings -Description 'inspan: Code Mode MCP server for T3 Code (inspan serve)' -Force | Out-Null; \
         Start-ScheduledTask -TaskName '{TASK}'",
        ps_quote(&exe),
        ps_quote(&args),
        ps_quote(dir),
    )
}

fn legacy_file(m: Manager) -> Option<PathBuf> {
    match m {
        Manager::Systemd => Some(unit_dir().join(LEGACY_UNIT)),
        Manager::Launchd => Some(agent_dir().join(format!("{LEGACY_LABEL}.plist"))),
        Manager::Task => None,
    }
}

pub fn carry_unit(legacy: &str) -> String {
    carry_drop_in(&legacy.replace("Description=t3-codemode:", "Description=inspan:"))
}

pub fn carry_plist(legacy: &str) -> String {
    legacy
        .replace(&format!("<string>{LEGACY_LABEL}</string>"), &format!("<string>{LABEL}</string>"))
        .replace("/.local/bin/t3cm</string>", "/.local/bin/inspan</string>")
        .replace("/Library/Logs/t3-codemode/t3cm.log<", "/Library/Logs/inspan/inspan.log<")
        .replace("/Library/Logs/t3-codemode/", "/Library/Logs/inspan/")
}

fn new_file(m: Manager, kept: Option<&[u8]>) -> Result<Option<(PathBuf, Vec<u8>)>> {
    let kept = kept.map(String::from_utf8_lossy);
    Ok(match m {
        Manager::Systemd => {
            let unit = kept.map(|k| carry_unit(&k).into_bytes()).unwrap_or_else(|| SHIPPED_UNIT.to_vec());
            Some((unit_path(), unit))
        }
        Manager::Launchd => {
            let plist = match kept {
                Some(k) => carry_plist(&k),
                None => render_plist(&platform::home(), &platform::installed_exe(), &mac_logs())?,
            };
            Some((agent_dir().join(format!("{LABEL}.plist")), plist.into_bytes()))
        }
        Manager::Task => None,
    })
}

pub fn agent_restorable(plist_readable: bool, loaded_from: Option<Option<&Path>>, plist: &Path) -> bool {
    plist_readable
        && match loaded_from {
            None => true,
            Some(Some(path)) => same_exe(path, plist),
            Some(None) => false,
        }
}

pub fn carry_drop_in(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            if !line.trim_start().starts_with("ExecStart=") {
                return line.to_string();
            }
            let (body, end) = line.find(['\r', '\n']).map_or((line, ""), |i| line.split_at(i));
            rename_exe(body) + end
        })
        .collect()
}

fn rename_exe(body: &str) -> String {
    const OLD: &str = "/.local/bin/t3cm";
    let Some(eq) = body.find('=') else { return body.to_string() };
    let value = &body[eq + 1..];
    let after_prefix = value.trim_start_matches(|c: char| c.is_whitespace() || "@-:+!".contains(c));
    let quote = after_prefix.chars().next().filter(|c| *c == '"' || *c == '\'');
    let start = eq + 1 + (value.len() - after_prefix.len()) + quote.map_or(0, char::len_utf8);
    let token = &body[start..];
    let end = token.find(|c: char| quote.map_or(c.is_whitespace(), |q| c == q)).unwrap_or(token.len());
    if !token[..end].ends_with(OLD) {
        return body.to_string();
    }
    let cut = start + end - OLD.len();
    format!("{}/.local/bin/inspan{}", &body[..cut], &body[start + end..])
}

fn write_like(path: &Path, text: &str, like: &Path) -> Result<()> {
    use std::io::Write;
    let staged = sibling(path, ".new");
    let _ = std::fs::remove_file(&staged);
    let written = (|| -> std::io::Result<()> {
        let perms = std::fs::metadata(like)?.permissions();
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&staged)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::set_permissions(&staged, perms)?;
        std::fs::rename(&staged, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    written.with_context(|| format!("writing {}", path.display()))
}

struct Carried {
    path: PathBuf,
    old: PathBuf,
}

fn carry_drop_ins(dir: &Path) -> Result<Vec<Carried>> {
    carry_drop_ins_with(dir, write_like)
}

fn carry_drop_ins_with(dir: &Path, mut write: impl FnMut(&Path, &str, &Path) -> Result<()>) -> Result<Vec<Carried>> {
    let mut carried = Vec::new();
    let mut carry = || -> Result<()> {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
            paths.push(entry?.path());
        }
        paths.sort();
        for path in paths {
            if path.extension().is_none_or(|e| e != "conf") {
                continue;
            }
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            let new = carry_drop_in(&text);
            if new == text {
                continue;
            }
            let old = sibling(&path, ".old");
            if std::fs::symlink_metadata(&old).is_ok() {
                bail!("{} already exists", old.display());
            }
            std::fs::rename(&path, &old).with_context(|| format!("moving {} aside", path.display()))?;
            carried.push(Carried { path: path.clone(), old: old.clone() });
            write(&path, &new, &old)?;
        }
        Ok(())
    };
    match carry() {
        Ok(()) => Ok(carried),
        Err(e) => Err(match restore_drop_ins(&carried) {
            Ok(()) => e,
            Err(r) => e.context(r),
        }),
    }
}

fn restore_drop_ins(carried: &[Carried]) -> std::result::Result<(), String> {
    let failed: Vec<String> = carried
        .iter()
        .filter_map(|c| {
            std::fs::rename(&c.old, &c.path)
                .err()
                .map(|e| format!("{} (its original is {}): {e}", c.path.display(), c.old.display()))
        })
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("putting back the original overrides failed for {}", failed.join("; ")))
    }
}

fn drop_in_dirs() -> (PathBuf, PathBuf) {
    (unit_dir().join(format!("{LEGACY_UNIT}.d")), unit_dir().join(format!("{UNIT}.d")))
}

async fn legacy_running(m: Manager, uid: u32) -> bool {
    let probe = match m {
        Manager::Systemd => step("systemctl", &["--user", "is-active", "--quiet", LEGACY_UNIT]),
        Manager::Launchd => step("launchctl", &["print", &Manager::legacy_job(uid)]),
        Manager::Task => powershell(&format!("(Get-ScheduledTask -TaskName '{LEGACY_TASK}').State")),
    };
    let Some(out) = run_step(&probe).await.filter(|o| o.status.success()) else { return false };
    m != Manager::Task || String::from_utf8_lossy(&out.stdout).trim() == "Running"
}

fn retire_legacy_steps(m: Manager, uid: u32) -> Vec<Step> {
    match m {
        Manager::Systemd => vec![
            step("systemctl", &["--user", "disable", LEGACY_UNIT]),
            step("systemctl", &["--user", "stop", LEGACY_UNIT]),
        ],
        Manager::Launchd => vec![step("launchctl", &["bootout", &Manager::legacy_job(uid)])],
        Manager::Task => vec![powershell(&format!(
            "Disable-ScheduledTask -TaskName '{LEGACY_TASK}' | Out-Null; Stop-ScheduledTask -TaskName '{LEGACY_TASK}'"
        ))],
    }
}

fn revive_legacy_steps(m: Manager, uid: u32, file: &Path) -> Vec<Step> {
    match m {
        Manager::Systemd => vec![
            step("systemctl", &["--user", "daemon-reload"]),
            step("systemctl", &["--user", "enable", LEGACY_UNIT]),
            step("systemctl", &["--user", "restart", LEGACY_UNIT]),
        ],
        Manager::Launchd => vec![
            step("launchctl", &["enable", &Manager::legacy_job(uid)]),
            step("launchctl", &["bootstrap", &format!("gui/{uid}"), &plain(file)]),
        ],
        Manager::Task => vec![powershell(&format!(
            "Enable-ScheduledTask -TaskName '{LEGACY_TASK}' | Out-Null; Start-ScheduledTask -TaskName '{LEGACY_TASK}'"
        ))],
    }
}

fn drop_legacy_steps(m: Manager) -> Vec<Step> {
    match m {
        Manager::Systemd => vec![step("systemctl", &["--user", "daemon-reload"])],
        Manager::Launchd => vec![],
        Manager::Task => {
            vec![powershell(&format!("Unregister-ScheduledTask -TaskName '{LEGACY_TASK}' -Confirm:$false"))]
        }
    }
}

fn start_steps(m: Manager, uid: u32, file: &Path) -> Vec<Step> {
    match m {
        Manager::Systemd => vec![
            step("systemctl", &["--user", "daemon-reload"]),
            step("systemctl", &["--user", "enable", UNIT]),
            step("systemctl", &["--user", "restart", UNIT]),
        ],
        Manager::Launchd => vec![
            step("launchctl", &["enable", &Manager::job(uid)]),
            step("launchctl", &["bootstrap", &format!("gui/{uid}"), &plain(file)]),
        ],
        Manager::Task => vec![powershell(&register_task_script(&platform::installed_exe(), &task_log()))],
    }
}

fn stop_steps(m: Manager, uid: u32) -> Vec<Step> {
    match m {
        Manager::Systemd => {
            vec![step("systemctl", &["--user", "disable", UNIT]), step("systemctl", &["--user", "stop", UNIT])]
        }
        Manager::Launchd => vec![step("launchctl", &["bootout", &Manager::job(uid)])],
        Manager::Task => vec![powershell(&format!(
            "Stop-ScheduledTask -TaskName '{TASK}'; Unregister-ScheduledTask -TaskName '{TASK}' -Confirm:$false"
        ))],
    }
}

async fn run_steps(steps: &[Step]) -> Result<()> {
    for s in steps {
        let out = run_step(s).await.ok_or_else(|| anyhow!("could not run {}", s.0))?;
        if !out.status.success() {
            bail!("{} failed: {}", shown(s), String::from_utf8_lossy(&out.stderr).trim());
        }
    }
    Ok(())
}

async fn run_quietly(steps: &[Step]) {
    for s in steps {
        let _ = run_step(s).await;
    }
}

async fn launchd_gone(job: &str) {
    let start = Instant::now();
    while ok("launchctl", &["print", job]).await && start.elapsed() < TASK_END_WAIT {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn task_gone(exe: &Path) {
    let start = Instant::now();
    let probe = powershell(&format!(
        "@(Get-Process -Name {}, {} -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq {} -and $_.Id -ne {} }}).Count",
        platform::BIN,
        platform::LEGACY_BIN,
        ps_quote(&plain(exe)),
        std::process::id()
    ));
    while start.elapsed() < TASK_END_WAIT {
        let n = run_step(&probe).await.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        if n.as_deref() == Some("0") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

pub struct Placed {
    path: PathBuf,
    old: Option<PathBuf>,
    made: bool,
}

impl Placed {
    fn untouched(path: PathBuf) -> Placed {
        Placed { path, old: None, made: false }
    }

    pub fn finish(&self) {
        if let Some(old) = &self.old {
            let _ = std::fs::remove_file(old);
        }
    }

    fn roll_back(&self) {
        if let Some(old) = &self.old {
            let _ = std::fs::rename(old, &self.path);
        } else if self.made {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn put_in_place(staged: &Path, path: &Path) -> Result<Placed> {
    let old = sibling(path, ".old");
    let _ = std::fs::remove_file(&old);
    let had = match std::fs::rename(path, &old) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            let _ = std::fs::remove_file(staged);
            return Err(e).with_context(|| format!("moving {} aside", path.display()));
        }
    };
    if let Err(e) = std::fs::rename(staged, path) {
        let _ = std::fs::remove_file(staged);
        if had {
            let _ = std::fs::rename(&old, path);
        }
        return Err(e).with_context(|| format!("putting {} in place", path.display()));
    }
    Ok(Placed { path: path.to_path_buf(), old: had.then_some(old), made: true })
}

#[cfg(unix)]
fn shim_current(shim: &Path) -> bool {
    std::fs::read_link(shim).is_ok_and(|t| t == Path::new(platform::BIN))
}

#[cfg(not(unix))]
fn shim_current(shim: &Path) -> bool {
    let installed = platform::installed_exe();
    match (std::fs::read(shim), std::fs::read(&installed)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(unix)]
fn put_shim(staged: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(platform::BIN, staged)
}

#[cfg(not(unix))]
fn put_shim(staged: &Path) -> std::io::Result<()> {
    std::fs::copy(platform::installed_exe(), staged).map(|_| ())
}

pub fn ensure_shim() -> Result<Placed> {
    let shim = platform::legacy_exe();
    if shim_current(&shim) {
        return Ok(Placed::untouched(shim));
    }
    if let Some(dir) = shim.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let staged = sibling(&shim, ".new");
    let _ = std::fs::remove_file(&staged);
    put_shim(&staged).with_context(|| format!("writing {}", staged.display()))?;
    put_in_place(&staged, &shim)
}

fn place_binary(exe: &Path) -> Result<Placed> {
    let installed = platform::installed_exe();
    if canonical(installed.clone()) == canonical(exe.to_path_buf()) {
        return Ok(Placed::untouched(installed));
    }
    if let Some(dir) = installed.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let staged = sibling(&installed, ".new");
    std::fs::copy(exe, &staged).with_context(|| format!("writing {}", staged.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    }
    put_in_place(&staged, &installed)
}

pub fn plist_program(plist: &str) -> Option<PathBuf> {
    let first_string_after = |key: &str| {
        let rest = plist.split_once(key)?.1;
        let value = rest.split_once("<string>")?.1.split_once("</string>")?.0.trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    };
    first_string_after("<key>Program</key>").or_else(|| first_string_after("<key>ProgramArguments</key>"))
}

fn same_exe(a: &Path, b: &Path) -> bool {
    a == b
        || canonical(a.to_path_buf()) == canonical(b.to_path_buf())
        || (cfg!(windows) && plain(a).eq_ignore_ascii_case(&plain(b)))
}

async fn systemd_value(property: &str, unit: &str) -> Option<String> {
    let out = quiet("systemctl", &["--user", "show", "-p", property, "--value", unit]).await?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

async fn legacy_launch_exe(m: Manager, uid: u32, kept: Option<&[u8]>) -> Option<PathBuf> {
    match m {
        Manager::Systemd => systemd_exec_path(&systemd_value("ExecStart", LEGACY_UNIT).await?),
        Manager::Launchd => {
            let printed = run_step(&step("launchctl", &["print", &Manager::legacy_job(uid)]))
                .await
                .filter(|o| o.status.success())
                .and_then(|o| launchd_program(&String::from_utf8_lossy(&o.stdout)));
            printed.or_else(|| plist_program(&String::from_utf8_lossy(kept?)))
        }
        Manager::Task => {
            let script = format!("(Get-ScheduledTask -TaskName '{LEGACY_TASK}').Actions[0].Execute");
            let out = run_step(&powershell(&script)).await?;
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (out.status.success() && !path.is_empty()).then(|| PathBuf::from(path))
        }
    }
}

async fn check_legacy(m: Manager, uid: u32, legacy: &Path, kept: Option<&[u8]>) -> Result<()> {
    match m {
        Manager::Systemd => {
            let expected = unit_dir().join(LEGACY_UNIT);
            let fragment = systemd_value("FragmentPath", LEGACY_UNIT).await.unwrap_or_default();
            if !same_exe(Path::new(&fragment), &expected) {
                bail!(
                    "the {LEGACY_UNIT} unit loads from {fragment:?}, not {}, so it was left as it is; move or remove it, then update again",
                    expected.display()
                );
            }
            if ok("systemctl", &["--user", "is-active", "--quiet", UNIT]).await {
                bail!(
                    "{UNIT} already runs next to {LEGACY_UNIT}, which an interrupted move leaves behind; run `systemctl --user disable --now {UNIT}`, then update again"
                );
            }
            let (old_drop_in, new_drop_in) = drop_in_dirs();
            if old_drop_in.is_dir() && new_drop_in.exists() {
                bail!(
                    "both {} and {} exist; merge them into {}, remove the old one, then update again",
                    old_drop_in.display(),
                    new_drop_in.display(),
                    new_drop_in.display()
                );
            }
        }
        Manager::Launchd => {
            let expected = agent_dir().join(format!("{LEGACY_LABEL}.plist"));
            let loaded_from = run_step(&step("launchctl", &["print", &Manager::legacy_job(uid)]))
                .await
                .filter(|o| o.status.success())
                .map(|o| launchd_field(&String::from_utf8_lossy(&o.stdout), "path").map(PathBuf::from));
            if !agent_restorable(kept.is_some(), loaded_from.as_ref().map(Option::as_deref), &expected) {
                bail!(
                    "the {LEGACY_LABEL} agent does not load from {}, so it could not be put back if the move failed and was left as it is; move its plist there, then update again",
                    expected.display()
                );
            }
            if ok("launchctl", &["print", &Manager::job(uid)]).await {
                bail!(
                    "the {LABEL} agent is already loaded next to {LEGACY_LABEL}, which an interrupted move leaves behind; run `launchctl bootout {}`, then update again",
                    Manager::job(uid)
                );
            }
        }
        Manager::Task => {
            if ok("schtasks", &["/Query", "/TN", TASK]).await {
                bail!(
                    "both the {LEGACY_TASK} and {TASK} tasks are registered, which an interrupted move leaves behind; run `Unregister-ScheduledTask {TASK}`, then update again"
                );
            }
        }
    }
    match legacy_launch_exe(m, uid, kept).await {
        Some(runs) if same_exe(&runs, legacy) => Ok(()),
        Some(runs) => bail!(
            "the {LEGACY_TASK} service runs a t3cm other than {}: {}, so it was left as it is; update that one instead",
            legacy.display(),
            runs.display()
        ),
        None => bail!("could not tell which t3cm the {LEGACY_TASK} service runs, so it was left as it is"),
    }
}

fn read_if_there(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}, so the service was left as it is", path.display())),
    }
}

enum Prior {
    Missing,
    Dangling { links: Vec<(PathBuf, PathBuf)>, target: PathBuf },
    Bytes(Vec<u8>),
}

fn dangling_chain(path: &Path) -> (Vec<(PathBuf, PathBuf)>, PathBuf) {
    let (mut links, mut leaf) = (Vec::new(), path.to_path_buf());
    for _ in 0..40 {
        let Ok(next) = std::fs::read_link(&leaf) else { break };
        let resolved = leaf.parent().map_or_else(|| next.clone(), |dir| dir.join(&next));
        links.push((leaf, next));
        leaf = resolved;
    }
    (links, leaf)
}

fn read_prior(path: &Path) -> Result<Prior> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Prior::Bytes(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(match dangling_chain(path) {
            (links, _) if links.is_empty() => Prior::Missing,
            (links, target) => Prior::Dangling { links, target },
        }),
        Err(e) => Err(e).with_context(|| format!("reading {}, so the service was left as it is", path.display())),
    }
}

fn put_back(path: &Path, prior: &Prior, made_target: bool) {
    match prior {
        Prior::Bytes(bytes) => {
            let _ = std::fs::write(path, bytes);
        }
        Prior::Missing => {
            let _ = std::fs::remove_file(path);
        }
        Prior::Dangling { links, target } => {
            if made_target {
                let _ = std::fs::remove_file(target);
            }
            for (link, points_to) in links {
                #[cfg(unix)]
                if std::fs::symlink_metadata(link).is_err() {
                    let _ = std::os::unix::fs::symlink(points_to, link);
                }
                #[cfg(not(unix))]
                let _ = (link, points_to);
            }
        }
    }
}

async fn revive_legacy(m: Manager, uid: u32, file: Option<PathBuf>, e: anyhow::Error) -> anyhow::Error {
    match run_steps(&revive_legacy_steps(m, uid, &file.unwrap_or_default())).await {
        Ok(()) => e.context(format!("the {LEGACY_TASK} service is back as it was")),
        Err(r) => e.context(format!("bringing back the {LEGACY_TASK} service failed too: {r:#}")),
    }
}

async fn move_service(m: Manager, o: &Opts, current: &Version, exe: &Path) -> Result<()> {
    let (installed, legacy) = (platform::installed_exe(), platform::legacy_exe());
    let ours = [&installed, &legacy].iter().any(|p| canonical(p.to_path_buf()) == *exe);
    if !ours {
        bail!(
            "the service still runs under its old name, {LEGACY_TASK}; run `{} update` to move it to {}",
            legacy.display(),
            platform::BIN
        );
    }
    if !o.restart {
        bail!(
            "the service still runs under its old name, {LEGACY_TASK}, and moving it to {} restarts it; run update without --no-restart",
            platform::BIN
        );
    }
    let uid = uid();
    let legacy_file = legacy_file(m);
    let kept = legacy_file.as_deref().map(read_if_there).transpose()?.flatten();
    check_legacy(m, uid, &legacy, kept.as_deref()).await?;
    let new_file = new_file(m, kept.as_deref())?;
    let prior_new_file = new_file.as_ref().map(|(path, _)| read_prior(path)).transpose()?;
    println!("Moving the service from {LEGACY_TASK} to {}; this restarts it.", platform::BIN);
    run_quietly(&retire_legacy_steps(m, uid)).await;
    match m {
        Manager::Launchd => launchd_gone(&Manager::legacy_job(uid)).await,
        Manager::Task => task_gone(&legacy).await,
        Manager::Systemd => {}
    }
    let revive = |e: anyhow::Error| revive_legacy(m, uid, legacy_file.clone(), e);
    if legacy_running(m, uid).await {
        let e = anyhow!("the {LEGACY_TASK} service did not stop, so it was left to run; stop it, then update again");
        return Err(revive(e).await);
    }
    let (old_drop_in, new_drop_in) = drop_in_dirs();
    let moved_drop_in = m == Manager::Systemd && old_drop_in.is_dir();
    let mut carried = Vec::new();
    if moved_drop_in {
        let moved = if new_drop_in.exists() {
            Err(anyhow!("{} already exists", new_drop_in.display()))
        } else {
            std::fs::rename(&old_drop_in, &new_drop_in).with_context(|| format!("moving {}", old_drop_in.display()))
        };
        let moved = moved.and_then(|()| {
            carry_drop_ins(&new_drop_in).map_err(|e| match std::fs::rename(&new_drop_in, &old_drop_in) {
                Ok(()) => e,
                Err(r) => e.context(format!("moving {} back failed: {r}", new_drop_in.display())),
            })
        });
        match moved {
            Ok(c) => carried = c,
            Err(e) => {
                return Err(revive(e.context(format!("the {LEGACY_UNIT} overrides could not move to {UNIT}"))).await);
            }
        }
    }
    let undo_drop_in = |e: anyhow::Error| -> anyhow::Error {
        if !moved_drop_in {
            return e;
        }
        let e = match restore_drop_ins(&carried) {
            Ok(()) => e,
            Err(r) => e.context(r),
        };
        match std::fs::rename(&new_drop_in, &old_drop_in) {
            Ok(()) => e,
            Err(r) => e.context(format!("moving {} back failed: {r}", new_drop_in.display())),
        }
    };
    let placed = match place_binary(exe) {
        Ok(p) => p,
        Err(e) => return Err(revive(undo_drop_in(e)).await),
    };
    let shim = match ensure_shim() {
        Ok(s) => s,
        Err(e) => {
            placed.roll_back();
            return Err(revive(undo_drop_in(e)).await);
        }
    };
    let made_target = std::cell::Cell::new(false);
    let started = async {
        let file = match &new_file {
            Some((path, bytes)) => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
                }
                match &prior_new_file {
                    Some(Prior::Dangling { target, .. }) => {
                        use std::io::Write;
                        let mut f =
                            std::fs::OpenOptions::new().write(true).create_new(true).open(target).with_context(
                                || format!("creating {}, which {} names", target.display(), path.display()),
                            )?;
                        made_target.set(true);
                        f.write_all(bytes).with_context(|| format!("writing {}", target.display()))?;
                    }
                    _ => std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))?,
                }
                path.clone()
            }
            None => PathBuf::new(),
        };
        match m {
            Manager::Launchd => std::fs::create_dir_all(mac_logs())?,
            Manager::Task => std::fs::create_dir_all(task_log().parent().unwrap_or(Path::new(".")))?,
            Manager::Systemd => {}
        }
        run_steps(&start_steps(m, uid, &file)).await?;
        await_version(m, o.port, &current.to_string()).await
    };
    match started.await {
        Ok(took) => {
            if let Some(f) = &legacy_file
                && let Err(e) = std::fs::remove_file(f)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                println!("Could not remove {}: {e}; remove it yourself.", f.display());
            }
            if let Err(e) = run_steps(&drop_legacy_steps(m)).await {
                println!("Could not finish removing the {LEGACY_TASK} service: {e:#}");
            }
            for c in &carried {
                let _ = std::fs::remove_file(&c.old);
            }
            shim.finish();
            placed.finish();
            println!(
                "Moved the service to {}: it answered on {current} in {:.1}s. {} now runs {}.",
                platform::BIN,
                took.as_secs_f64(),
                legacy.display(),
                installed.display()
            );
            Ok(())
        }
        Err(e) => {
            run_quietly(&stop_steps(m, uid)).await;
            if let (Some((path, _)), Some(prior)) = (&new_file, &prior_new_file) {
                put_back(path, prior, made_target.get());
            }
            let e = undo_drop_in(e.context(format!("the {} service did not come up", platform::BIN)));
            shim.roll_back();
            placed.roll_back();
            Err(revive(e).await)
        }
    }
}

async fn board_is_the_service(port: u16, exe: &Path) -> Result<()> {
    let elsewhere = || format!("run `{} update` in a terminal instead", platform::BIN);
    if legacy_manager().await.is_some() {
        bail!("this install still runs the legacy {LEGACY_UNIT} service; {}", elsewhere());
    }
    let m = match manager().await {
        Some(m) if active(m).await => m,
        _ => bail!("the board on 127.0.0.1:{port} is not run by the {} service; {}", platform::BIN, elsewhere()),
    };
    if m == Manager::Task && port != task_port() {
        bail!(
            "the board on 127.0.0.1:{port} is not on the port the {} task serves ({}); {}",
            platform::BIN,
            task_port(),
            elsewhere()
        );
    }
    match listener_owner(m, port, exe).await {
        ListenerOwner::Service => Ok(()),
        ListenerOwner::Other => {
            bail!("the board on 127.0.0.1:{port} is not the {} service; {}", platform::BIN, elsewhere())
        }
        ListenerOwner::Unknown => bail!(
            "could not tell whether the board on 127.0.0.1:{port} is the {} service; {}",
            platform::BIN,
            elsewhere()
        ),
    }
}

pub(crate) async fn cannot_update(exe: &Path, port: u16) -> Option<String> {
    if cargo_build(exe) {
        return Some(
            "this Inspan was built from a checkout; pull it and run deploy/install.sh --from-source instead"
                .to_string(),
        );
    }
    if TARGET.is_none() {
        return Some("there is no release build for this platform".to_string());
    }
    board_is_the_service(port, exe).await.err().map(|e| format!("{e:#}"))
}

async fn ask_to_restart(client: &reqwest::Client, port: u16, id: &str) -> Option<MayRestart> {
    let url = format!("http://127.0.0.1:{port}/update/ready");
    let r = client.post(&url).json(&serde_json::json!({"id": id})).send().await.ok()?;
    let v: serde_json::Value = r.error_for_status().ok()?.json().await.ok()?;
    serde_json::from_value(v["answer"].clone()).ok()
}

async fn wait_for_window(progress: &Reporter, want: &Version) -> Result<bool> {
    let Some(start) = progress.window()? else { return Ok(true) };
    if jiff::Timestamp::now() < start {
        progress.note(format!("Waiting for the one-hour restart window starting at {start}."));
        progress.stage(UpdateStage::Waiting, want);
        while jiff::Timestamp::now() < start {
            if !progress.still_selected()? {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
    progress.still_selected()
}

async fn pause_for_pair(o: &Opts, id: &str, progress: Option<&Reporter>, want: &Version) -> Result<bool> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()?;
    let url = format!("http://127.0.0.1:{}/update/pair", o.port);
    let mut waiting = false;
    loop {
        if let Some(p) = progress
            && !p.still_selected()?
        {
            return Ok(false);
        }
        let response = client.post(&url).json(&serde_json::json!({"id":id})).send().await?;
        if !response.status().is_success() {
            bail!("Local changed while staging the update. Check again before updating");
        }
        let result: serde_json::Value = response.json().await?;
        match serde_json::from_value(result["answer"].clone())? {
            MayRestart::Go => return Ok(true),
            MayRestart::Wait => {
                if !waiting && let Some(p) = progress {
                    waiting = true;
                    p.note("Waiting for tool calls and local decisions to finish.");
                    p.stage(UpdateStage::Waiting, want);
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            MayRestart::Cancel => {
                let p = progress.filter(|p| p.automatic()).context("Local update cancelled")?;
                turned_off(o, p, want)?;
                return Ok(false);
            }
        }
    }
}

async fn quiet_to_restart(port: u16, progress: &Reporter, want: &Version) -> Result<bool> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()?;
    let mut waits = false;
    let mut answered = Instant::now();
    loop {
        if !progress.still_selected()? {
            return Ok(false);
        }
        match ask_to_restart(&client, port, progress.id()).await {
            Some(MayRestart::Go) => {
                if progress.automatic() {
                    progress.stage(UpdateStage::Restarting, want);
                }
                return Ok(true);
            }
            Some(MayRestart::Cancel) => return Ok(false),
            Some(MayRestart::Wait) => {
                answered = Instant::now();
                if !waits {
                    println!("Tool calls started since the update did; waiting until none is running.");
                    progress.note("Waiting for tool calls to finish.");
                    progress.stage(UpdateStage::Waiting, want);
                    waits = true;
                }
            }
            None if answered.elapsed() > READY_PATIENCE => {
                bail!("the service on 127.0.0.1:{port} stopped answering; nothing was installed")
            }
            None => {}
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn may_restart(o: &Opts, automatic: Option<&Reporter>, want: &Version) -> Result<bool> {
    let Some(p) = automatic else { return Ok(true) };
    if quiet_to_restart(o.port, p, want).await? {
        return Ok(true);
    }
    turned_off(o, p, want)?;
    Ok(false)
}

fn turned_off(o: &Opts, automatic: &Reporter, want: &Version) -> Result<()> {
    auto_update::forget(&o.state_dir, want)?;
    println!("Automatic updates were turned off; nothing was installed.");
    automatic.cancel("automatic updates were turned off");
    Ok(())
}

fn leave_unverified(o: &Opts, automatic: &Reporter, want: &Version, why: &str) -> Result<()> {
    auto_update::forget(&o.state_dir, want)?;
    println!("Nothing was installed: {why}.");
    automatic.cancel(why);
    Ok(())
}

pub async fn run(o: Opts) -> Result<()> {
    let Some(progress) = &o.progress else { return update(&o, None).await };
    let _lock = match lock_updates_patiently(&o.state_dir).await {
        Ok(lock) => lock,
        Err(e) => {
            progress.fail_unclaimed(&e);
            return Err(e);
        }
    };
    if !progress.claim() {
        println!(
            "The board no longer waits for this update (a newer request replaced it, or it waited too long to start); nothing to do."
        );
        return Ok(());
    }
    if progress.automatic() {
        println!("The service started this update by itself (autoUpdate).");
    }
    let r = update(&o, Some(progress)).await;
    progress.finish(&r);
    r
}

async fn update(o: &Opts, progress: Option<&Reporter>) -> Result<()> {
    let releases = release::releases_url()?;
    let current = Version::current();
    let asked = match &o.tag {
        Some(t) => Some(Version::parse(t).ok_or_else(|| anyhow!("{t:?} is not a version like v0.5.0"))?),
        None => None,
    };
    let want = match &asked {
        Some(v) => v.clone(),
        None => {
            let v = release::latest(&releases).await?;
            let _ = release::write_cache(&o.state_dir, &Checked::now(&v));
            v
        }
    };
    if o.check {
        match release::notice(&current, &want, &releases) {
            Some(n) => println!("{n}"),
            None => println!("{}", up_to_date(&current, &want)),
        }
        return Ok(());
    }
    let _lock = match progress {
        Some(_) => None,
        None => Some(lock_updates(&o.state_dir)?),
    };
    let default_dir = platform::state_dir();
    let _install_lock = match canonical(default_dir.clone()) == canonical(o.state_dir.clone()) {
        true => None,
        false => Some(lock_updates(&default_dir)?),
    };
    let automatic = progress.filter(|p| p.automatic());
    if let Some(p) = automatic {
        let seen = p.target();
        p.stage(UpdateStage::Downloading, &want);
        if !auto_update::settle_attempt(&o.state_dir, seen.as_ref(), &want, &current)? {
            let why = format!("inspan {want} was already tried automatically");
            println!("Nothing to do: {why}.");
            p.cancel(&why);
            return Ok(());
        }
    }
    let mut exe = own_exe()?;
    if progress.is_some() {
        board_is_the_service(o.port, &exe).await?;
    }
    if let Some(m) = legacy_manager().await {
        move_service(m, o, &current, &exe).await?;
        exe = canonical(platform::installed_exe());
    } else if exe == canonical(platform::legacy_exe()) && exe != canonical(platform::installed_exe()) {
        place_binary(&exe)?.finish();
        ensure_shim()?.finish();
        exe = canonical(platform::installed_exe());
        println!("Installed {} and pointed {} at it.", exe.display(), platform::legacy_exe().display());
    }
    if want == current || (asked.is_none() && want < current) {
        let restarted = restart_stale(o, &current, &exe, automatic).await?;
        println!("{}", up_to_date(&current, &want));
        if let Some(p) = automatic
            && !restarted
        {
            p.cancel(&up_to_date(&current, &want));
            return Ok(());
        }
        if let Some(p) = progress {
            p.note(up_to_date(&current, &want));
        }
        if skills_managed()?.is_none() {
            mcp_update(&exe).await;
            if let Err(e) = offer_take_over() {
                eprintln!("warn: workflow skills not checked ({e:#})");
            }
        } else if skills_behind()? {
            let synced = sync_skills(&exe, &current).await;
            refresh_drift(o.port, &current).await;
            return synced;
        }
        return Ok(());
    }
    if want < current {
        println!("Going back from {current} to {want}, as asked.");
    }

    if cargo_build(&exe) {
        return Err(refusal(format!("this inspan runs from a cargo build ({})", exe.display()), FROM_SOURCE));
    }
    let target = TARGET.ok_or_else(|| refusal("there is no release build for this platform", FROM_SOURCE))?;
    let on_disk = reported_version(&exe).await?;
    if !reports_version(&on_disk, &current) {
        bail!(
            "{} is now {on_disk:?}, not the inspan {current} running this update; run `inspan update` again",
            exe.display()
        );
    }
    if let Some(p) = automatic
        && let Some(why) = cannot_verify().await
    {
        return leave_unverified(o, p, &want, &why);
    }
    if let Some(p) = progress {
        p.stage(UpdateStage::Downloading, &want);
    }
    let client = release::client(&releases, true)?;
    let tag = want.tag();
    let sums = String::from_utf8(fetch(&client, &format!("{releases}/download/{tag}/SHA256SUMS")).await?)
        .context("SHA256SUMS is not text")?;
    let Archive { name, stem, bin } = pick_archive(&sums, &want, target);
    println!("Downloading inspan {want} ({target})");
    let archive = fetch(&client, &format!("{releases}/download/{tag}/{name}")).await?;
    verify_sum(&archive, &sums, &name)?;
    println!("Checksum OK: {name}");
    let work = Scratch::new()?;
    let file = work.0.join(&name);
    std::fs::write(&file, &archive)?;
    let local = pair::installed(&o.state_dir)?;
    let require_release = o.strict_provenance || local || automatic.is_some();
    if let Some(missing) = verify_provenance(&file, require_release.then_some(&want)).await? {
        if let Some(p) = automatic {
            return leave_unverified(o, p, &want, &missing.unattended());
        }
        if require_release {
            let terminal_has_login = o.token_withheld && quiet("gh", &["--version"]).await.is_some();
            return Err(missing.refused(terminal_has_login, local));
        }
        println!("{}", missing.skipped());
    }
    let unpacked = work.0.join("x");
    std::fs::create_dir_all(&unpacked)?;
    extract(&file, &unpacked).await?;
    let dir = unpacked.join(&stem);
    let new = dir.join(platform::exe_name(bin));
    if !new.is_file() {
        bail!("{name} has no {}", Path::new(&stem).join(platform::exe_name(bin)).display());
    }
    let says = reported_version(&new).await?;
    if !reports_version(&says, &want) {
        bail!("the binary in {name} reports {says:?}, not inspan {want}");
    }
    let found = manager().await;
    let served = served_version(o.port).await;
    if let Some(v) = served.as_deref().filter(|v| *v != current.to_string()) {
        return Err(refusal(
            format!("an inspan {v} answers on 127.0.0.1:{}, but {} is inspan {current}", o.port, exe.display()),
            format!("Restart the service so it runs {current} ({}), then update again.", restart_hint(found)),
        ));
    }
    let running = match found {
        Some(m) => active(m).await,
        None => false,
    };
    if let Some(m) = found.filter(|_| running && served.is_none()) {
        bail!(
            "the service is running but nothing answers on 127.0.0.1:{}; pass its port with --port, or stop it ({}) and run `inspan update` again",
            o.port,
            m.stop_hint(uid())
        );
    }
    if let Some(m) = found {
        let runs = if running {
            service_exe(m).await.ok_or_else(|| {
                refusal(
                    "could not tell which binary the running service runs",
                    format!("Restart the service ({}), then update again.", m.restart_hint(uid())),
                )
            })?
        } else {
            platform::installed_exe()
        };
        if runs.canonicalize().unwrap_or_else(|_| runs.clone()) != exe {
            bail!(
                "the service runs {}, but this is {}; run `{} update` instead",
                runs.display(),
                exe.display(),
                runs.display()
            );
        }
    }

    if progress.is_some() {
        let elsewhere = format!("nothing was installed; run `{} update` in a terminal", platform::BIN);
        let m = found.filter(|_| running).ok_or_else(|| {
            anyhow!("the {} service stopped while the board update downloaded; {elsewhere}", platform::BIN)
        })?;
        let owned = (m != Manager::Task || o.port == task_port())
            && matches!(listener_owner(m, o.port, &exe).await, ListenerOwner::Service);
        if !owned {
            bail!("the board on 127.0.0.1:{} is no longer the {} service; {elsewhere}", o.port, platform::BIN);
        }
        let configured = launch_exe(m).await.map(canonical);
        if configured.as_ref() != Some(&canonical(exe.clone())) {
            bail!(
                "the {} service is now set to start {}, not {}; {elsewhere}",
                platform::BIN,
                configured.map_or_else(|| "a binary this update cannot tell".to_string(), |p| p.display().to_string()),
                exe.display()
            );
        }
    }

    if let Some(p) = progress
        && !p.still_selected()?
    {
        return Ok(());
    }
    let handoff = if local && want < current && !pair::can_stage(&new).await? {
        pair::clear_for_downgrade(&o.state_dir).await?;
        println!(
            "inspan {want} is too old to prepare Local before the switch. If Local does not start on it, \
             choose Repair runtime in Settings. Your models stay in place."
        );
        None
    } else if local {
        if let Some(p) = progress {
            p.note("Preparing the matching Sidepull worker. Your current model stays available.");
            p.stage(UpdateStage::Downloading, &want);
        }
        Some(pair::stage(&o.state_dir, &exe, &new, &want.to_string()).await?)
    } else {
        None
    };
    if let Some(p) = progress
        && !wait_for_window(p, &want).await?
    {
        return Ok(());
    }
    if !may_restart(o, automatic, &want).await? {
        return Ok(());
    }
    if let Some(id) = &handoff
        && running
        && o.restart
        && !pause_for_pair(o, id, progress, &want).await?
    {
        return Ok(());
    }
    if let Some(p) = progress
        && p.window()?.is_some()
    {
        if handoff.is_none() && !quiet_to_restart(o.port, p, &want).await? {
            p.cancel("The service declined the restart.");
            return Ok(());
        }
        board_is_the_service(o.port, &exe).await?;
        if !reports_version(&reported_version(&exe).await?, &current) || local != pair::installed(&o.state_dir)? {
            bail!("The installation changed after the update was selected. Check again before updating.");
        }
        if !p.begin_switch(&want)? {
            return Ok(());
        }
    }
    let unit = match found {
        Some(Manager::Systemd) => save_unit(&dir.join(UNIT), &o.state_dir).unwrap_or_else(|e| {
            println!("Could not save this release's {UNIT}: {e:#}");
            None
        }),
        _ => None,
    };
    if let Some(copy) = &unit {
        println!(
            "This release changes {UNIT}. {} was left as it is, and the new unit is saved at {}. \
             To use it, merge any edits of yours into the copy, then run: cp '{}' '{}' && systemctl --user daemon-reload",
            unit_path().display(),
            copy.display(),
            copy.display(),
            unit_path().display()
        );
    }

    if want < current
        && let Err(e) = auto_update::mark_tried(&o.state_dir, &current)
    {
        eprintln!("warn: automatic updates may install {current} again: {e:#}");
    }
    if local {
        pair::hand_over(&o.state_dir, handoff.as_deref()).await?;
    }
    let swap = match Swap::install(&exe, &new) {
        Ok(swap) => swap,
        Err(e) => {
            if let Err(kept) = pair::take_back(&o.state_dir).await {
                eprintln!("warn: could not put Local's pending check back: {kept:#}");
            }
            return Err(e);
        }
    };
    println!("Installed inspan {want} at {}", exe.display());
    let refresh_shim = || {
        if exe == canonical(platform::installed_exe())
            && let Err(e) = ensure_shim().map(|s| s.finish())
        {
            println!("Could not point {} at {}: {e:#}", platform::legacy_exe().display(), exe.display());
        }
    };
    let Some(m) = found.filter(|_| o.restart && running) else {
        refresh_shim();
        println!("inspan {current} is kept at {} to go back to.", swap.old.display());
        match found.and_then(|m| manual_steps(m, &exe, &swap.old)) {
            Some((restart, back)) => {
                println!("Restart the service to run {want} (this ends runs in flight): {restart}");
                println!("To go back to {current}: {back}");
            }
            None if running => {
                println!("The service still runs {current}; restart it to run {want}: systemctl --user restart {UNIT}")
            }
            None if found.is_some() => println!("The service is stopped; it runs {want} when it next starts."),
            None if served.is_some() => {
                println!("An inspan {current} still answers on 127.0.0.1:{}; restart it to run {want}.", o.port)
            }
            None => {}
        }
        return sync_skills(&exe, &want).await;
    };

    let managed = skills_managed().ok().flatten();
    let synced_at = |p: &skills::Paths| p.load_manifest().ok().flatten().map(|m| (m.release, m.installed_at));
    let at_start = managed.as_ref().and_then(synced_at).map(|(_, at)| at);
    let before = managed.as_ref().map(skills::Ownership::take);
    if let Some(Err(e)) = &before {
        eprintln!("warn: could not record the skills before the update ({e:#}), so a rollback leaves them as they are");
    }
    let links_before = agent_entries();
    let mut sync = Box::pin(sync_skills(&exe, &want));
    let started = Instant::now();
    let installed = |p: &skills::Paths| {
        synced_at(p).is_some_and(|(release, at)| release == want.to_string() && Some(at) != at_start)
    };
    let early = loop {
        if let Ok(synced) = tokio::time::timeout(Duration::from_secs(1), &mut sync).await {
            break Some(synced);
        }
        if started.elapsed() >= SKILLS_WAIT && managed.as_ref().is_none_or(installed) {
            println!(
                "The skill files are in place, but the rest of the skills sync is still running after {}s; restarting without waiting for it.",
                SKILLS_WAIT.as_secs()
            );
            break None;
        }
    };
    if let Some(p) = progress {
        p.stage(UpdateStage::Restarting, &want);
    }
    if m.drains() {
        println!("Restarting the service; runs in flight finish first, and the board stays up until they do.");
    } else {
        println!("Restarting the service; this ends runs in flight.");
    }
    let cutover: Result<_> = async {
        restart(m).await?;
        let took = await_version(m, o.port, &want.to_string()).await?;
        let health = match handoff.as_deref() {
            Some(id) => Some(pair::wait_for_health(&o.state_dir, id).await?),
            None => None,
        };
        Ok((took, health))
    }
    .await;
    match cutover {
        Ok((took, health)) => {
            if health == Some(Health::Pending) {
                println!("Local was stopped. Keeping the previous pair until its next successful decision.");
            } else {
                swap.finish();
            }
            if health == Some(Health::PendingLocalOnly) {
                println!("Local was stopped. Its next start checks the new worker.");
            }
            if let Some(p) = progress
                && let Some(health) = health
            {
                p.note(match health {
                    Health::Answered => "Local answered on the new pair.",
                    Health::Pending | Health::PendingLocalOnly => {
                        "Local is stopped. Health check pending until the next start."
                    }
                });
            }
            if let Err(e) = pair::retire_replaced_check(&o.state_dir).await {
                eprintln!("warn: could not clean up after Local's previous check: {e:#}");
            }
            if let Some(p) = progress {
                p.stage(UpdateStage::Done, &want);
            }
            refresh_shim();
            println!(
                "inspan updated: {current} -> {want}. The service answered on the new version in {:.1}s.",
                took.as_secs_f64()
            );
            match early {
                Some(synced) => synced,
                None => {
                    let synced = sync.await;
                    refresh_drift(o.port, &want).await;
                    synced
                }
            }
        }
        Err(e) => {
            if let Err(e) = auto_update::mark_tried(&o.state_dir, &want) {
                eprintln!("warn: could not record that {want} rolled back: {e:#}");
            }
            let mut e = e;
            if let Some(id) = handoff.as_deref()
                && let Err(kept) = pair::restore(&o.state_dir, id).await
            {
                e = anyhow!("{e:#}. Local was not restored before the rollback: {kept:#}");
            }
            let undone = swap.roll_back();
            let old_binary = undone.is_ok();
            let back = async {
                undone?;
                restart(m).await?;
                await_version(m, o.port, &current.to_string()).await.map(|_| ())
            };
            let hint = match &unit {
                Some(copy) => format!(
                    " If {want} needs its new unit, install {} as shown above and update again.",
                    copy.display()
                ),
                None => String::new(),
            };
            let svc = &platform::SERVICE;
            let failed = match back.await {
                Ok(()) => format!("{e:#}. Rolled back to {current}, which is serving again.{hint} Logs: {}", svc.logs),
                Err(r) => format!(
                    "{e:#}. Rolling back to {current} failed too: {r:#}. Check: {}; logs: {}",
                    svc.status, svc.logs
                ),
            };
            if let Some(p) = progress {
                p.finish(&Err(anyhow!("{failed}")));
            }
            let mut skills_left = String::new();
            let synced = match early {
                Some(synced) => synced,
                None => sync.await,
            };
            if let Err(s) = synced {
                eprintln!("warn: {s:#}");
                skills_left = format!(
                    ". The skills sync to {want} failed too, so some skill files may be {want}'s; check them with: inspan skills status"
                );
            }
            if let (Some(paths), Some(owned), true) = (&managed, &before, old_binary) {
                let restored = match owned {
                    Ok(Some(owned)) => match owned.hand_back(paths) {
                        Ok(created) => sync_skills(&exe, &current).await.map(|()| created),
                        Err(s) => Err(s),
                    },
                    Ok(None) => Ok(Vec::new()),
                    Err(s) => Err(anyhow!("the skills were not recorded before the update: {s:#}")),
                };
                match restored {
                    Ok(created) => unlink_created(&paths.dir, &created, &links_before),
                    Err(s) => {
                        eprintln!("warn: {s:#}");
                        skills_left.push_str(&format!(
                            ". The skills were not put back to {current}; run: inspan skills update"
                        ));
                    }
                }
                refresh_drift(o.port, &current).await;
            }
            bail!("{failed}{skills_left}")
        }
    }
}

const UPDATE_UNIT: &str = "inspan-update";
const UPDATE_LABEL: &str = "com.ottoops.inspan.update";
const UPDATE_TASK: &str = "inspan-update";

pub fn systemd_run_args(job: &UpdateJob, unit: &str) -> Vec<String> {
    let mut args = vec![
        "--user".to_string(),
        "--collect".to_string(),
        "--quiet".to_string(),
        "--property=Type=exec".to_string(),
        format!("--unit={unit}"),
        format!("--description=inspan update started {}", job.started_by()),
    ];
    if let Some(cwd) = &job.cwd {
        args.push(format!("--working-directory={}", plain(cwd)));
    }
    args.extend(job.env.iter().map(|(k, v)| format!("--setenv={k}={v}")));
    args.push("--".to_string());
    args.push(plain(&job.exe));
    args.extend(job.args.iter().map(|a| a.replace('$', "$$")));
    args
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn render_update_plist(job: &UpdateJob, log: &Path) -> String {
    let program = std::iter::once(plain(&job.exe))
        .chain(job.args.iter().cloned())
        .map(|a| format!("\t\t<string>{}</string>\n", xml_text(&a)))
        .collect::<String>();
    let env = job
        .env
        .iter()
        .map(|(k, v)| format!("\t\t<key>{}</key>\n\t\t<string>{}</string>\n", xml_text(k), xml_text(v)))
        .collect::<String>();
    let log = xml_text(&plain(log));
    let cwd = job
        .cwd
        .as_ref()
        .map(|d| format!("\t<key>WorkingDirectory</key>\n\t<string>{}</string>\n", xml_text(&plain(d))))
        .unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>Label</key>\n\t<string>{UPDATE_LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\t<array>\n{program}\t</array>\n\
         \t<key>EnvironmentVariables</key>\n\t<dict>\n{env}\t</dict>\n\
         \t<key>RunAtLoad</key>\n\t<true/>\n\
         \t<key>LaunchOnlyOnce</key>\n\t<true/>\n\
         \t<key>KeepAlive</key>\n\t<false/>\n\
         \t<key>AbandonProcessGroup</key>\n\t<true/>\n\
         \t<key>StandardOutPath</key>\n\t<string>{log}</string>\n\
         \t<key>StandardErrorPath</key>\n\t<string>{log}</string>\n\
         {cwd}</dict>\n</plist>\n"
    )
}

fn cmd_quote(s: &str) -> Result<String> {
    if s.contains('"') {
        bail!("the argument {s} has a double quote a scheduled task cannot carry");
    }
    Ok(format!("\"{s}\""))
}

pub fn update_task_script(job: &UpdateJob) -> Result<String> {
    let exe = plain(&job.exe);
    let args = job.args.iter().map(|a| cmd_quote(a)).collect::<Result<Vec<_>>>()?.join(" ");
    let cwd = job.cwd.as_ref().map(|d| format!(" -WorkingDirectory {}", ps_quote(&plain(d)))).unwrap_or_default();
    let limit = if job.automatic { "([TimeSpan]::Zero)" } else { "(New-TimeSpan -Hours 1)" };
    Ok(format!(
        "$ErrorActionPreference = 'Stop'; \
         $user = \"$env:USERDOMAIN\\$env:USERNAME\"; \
         $action = New-ScheduledTaskAction -Execute {} -Argument {}{cwd}; \
         $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited; \
         $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries \
         -ExecutionTimeLimit {limit} -MultipleInstances IgnoreNew; \
         Register-ScheduledTask -TaskName '{UPDATE_TASK}' -Action $action -Principal $principal -Settings $settings \
         -Description 'inspan: update started {} (inspan update)' -Force | Out-Null; \
         Start-ScheduledTask -TaskName '{UPDATE_TASK}'",
        ps_quote(&exe),
        ps_quote(&args),
        job.started_by(),
    ))
}

async fn launched(cmd: &str, args: &[String]) -> Result<()> {
    let out = tokio::process::Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .with_context(|| format!("running {cmd}"))?;
    if !out.status.success() {
        bail!("{cmd} failed ({}): {}", out.status, String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

pub async fn launch_detached(job: &UpdateJob) -> Result<()> {
    if cfg!(target_os = "linux") {
        let unit = format!("{UPDATE_UNIT}-{}", jiff::Timestamp::now().as_millisecond());
        launched("systemd-run", &systemd_run_args(job, &unit)).await
    } else if cfg!(target_os = "macos") {
        let domain = format!("gui/{}", uid());
        let job_id = format!("{domain}/{UPDATE_LABEL}");
        if let Some(out) = quiet("launchctl", &["print", &job_id]).await.filter(|o| o.status.success()) {
            if launchd_running(&String::from_utf8_lossy(&out.stdout)) {
                bail!("an earlier board update ({UPDATE_LABEL}) is still running");
            }
            let _ = quiet("launchctl", &["bootout", &job_id]).await;
        }
        let file = job.state_dir.join(format!("{UPDATE_LABEL}.plist"));
        let logs = mac_logs();
        std::fs::create_dir_all(&logs).with_context(|| format!("creating {}", logs.display()))?;
        std::fs::write(&file, render_update_plist(job, &logs.join("update.log")))
            .with_context(|| format!("writing {}", file.display()))?;
        platform::private_file(&file)?;
        let r = launched("launchctl", &["bootstrap".to_string(), domain, plain(&file)]).await;
        let _ = std::fs::remove_file(&file);
        r
    } else if cfg!(windows) {
        let (cmd, args) = powershell(&update_task_script(job)?);
        launched(cmd, &args).await
    } else {
        bail!("this platform has no service manager to run the update outside the service")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_automatic_update_called_off_while_local_starts_is_not_an_attempt() {
        let state = tempfile::tempdir().unwrap();
        let called_off = || async { axum::Json(serde_json::json!({ "answer": "cancel" })) };
        let app = axum::Router::new().route("/update/pair", axum::routing::post(called_off));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let o = Opts {
            check: false,
            tag: None,
            port,
            restart: true,
            state_dir: state.path().to_path_buf(),
            progress: None,
            strict_provenance: true,
            token_withheld: false,
        };
        let want = Version::parse("9.9.9").unwrap();
        let mut p = crate::board_update::UpdateProgress::new(UpdateStage::Restarting, None);
        p.automatic = true;
        crate::board_update::write_progress(state.path(), &p).unwrap();
        auto_update::mark_tried(state.path(), &want).unwrap();
        let reporter = Reporter::new(state.path().to_path_buf(), p.id.clone());
        assert!(!pause_for_pair(&o, "handoff", Some(&reporter), &want).await.unwrap());
        let ended = crate::board_update::read_progress(state.path()).unwrap();
        assert_eq!(ended.stage, UpdateStage::Cancelled);
        assert!(!auto_update::was_tried(state.path(), &want).unwrap());
    }

    #[test]
    fn archives_are_named_like_the_release_workflow_names_them() {
        let v = Version::parse("0.5.0").unwrap();
        assert_eq!(archive_name(&v, "x86_64-unknown-linux-musl"), "inspan-0.5.0-x86_64-unknown-linux-musl.tar.gz");
        assert_eq!(archive_name(&v, "x86_64-pc-windows-msvc"), "inspan-0.5.0-x86_64-pc-windows-msvc.zip");
        assert_eq!(legacy_archive_name(&v, "x86_64-unknown-linux-musl"), "t3cm-0.5.0-x86_64-unknown-linux-musl.tar.gz");
    }

    #[test]
    fn an_older_release_is_fetched_under_its_t3cm_name() {
        let (v, t) = (Version::parse("0.26.0").unwrap(), "x86_64-unknown-linux-musl");
        let h = "a".repeat(64);
        let old = pick_archive(&format!("{h}  t3cm-0.26.0-{t}.tar.gz\n"), &v, t);
        assert_eq!(
            (old.name.as_str(), old.stem.as_str(), old.bin),
            (&*format!("t3cm-0.26.0-{t}.tar.gz"), &*format!("t3cm-0.26.0-{t}"), "t3cm")
        );
        let both = format!("{h}  t3cm-0.26.0-{t}.tar.gz\n{h}  inspan-0.26.0-{t}.tar.gz\n");
        assert_eq!(pick_archive(&both, &v, t).bin, "inspan");
        assert_eq!(pick_archive("", &v, t).name, format!("inspan-0.26.0-{t}.tar.gz"));
    }

    #[test]
    fn either_name_reports_the_version() {
        let v = Version::parse("0.28.0").unwrap();
        assert!(reports_version("inspan 0.28.0", &v) && reports_version("t3cm 0.28.0", &v));
        assert!(!reports_version("inspan 0.27.0", &v) && !reports_version("other 0.28.0", &v));
    }

    #[test]
    fn a_drop_in_that_starts_t3cm_starts_inspan() {
        let conf = "[Service]\nExecStart=\nExecStart=%h/.local/bin/t3cm serve --port 48888\r\nEnvironment=X=/.local/bin/t3cm\nExecStart=/home/a/.local/bin/t3cm\n";
        assert_eq!(
            carry_drop_in(conf),
            "[Service]\nExecStart=\nExecStart=%h/.local/bin/inspan serve --port 48888\r\nEnvironment=X=/.local/bin/t3cm\nExecStart=/home/a/.local/bin/inspan\n"
        );
        assert_eq!(carry_drop_in("[Service]\nNice=3"), "[Service]\nNice=3");
        assert_eq!(
            carry_drop_in(
                "ExecStart=\"/home/a/.local/bin/t3cm\" serve --port 48888\nExecStart=-'%h/.local/bin/t3cm' serve\n"
            ),
            "ExecStart=\"/home/a/.local/bin/inspan\" serve --port 48888\nExecStart=-'%h/.local/bin/inspan' serve\n"
        );
        assert_eq!(
            carry_drop_in("ExecStart=%h/.local/bin/t3cm\tserve\nExecStart=/opt/.local/bin/t3cmx serve\n"),
            "ExecStart=%h/.local/bin/inspan\tserve\nExecStart=/opt/.local/bin/t3cmx serve\n"
        );
    }

    #[test]
    fn only_the_executable_of_an_exec_start_is_renamed() {
        assert_eq!(
            carry_drop_in("ExecStart=%h/.local/bin/t3cm serve --log-file /tmp/.local/bin/t3cm\n"),
            "ExecStart=%h/.local/bin/inspan serve --log-file /tmp/.local/bin/t3cm\n"
        );
        assert_eq!(
            carry_drop_in("ExecStart=/usr/bin/env %h/.local/bin/t3cm serve\n"),
            "ExecStart=/usr/bin/env %h/.local/bin/t3cm serve\n"
        );
        assert_eq!(
            carry_drop_in("ExecStart=\"/home/With Space/.local/bin/t3cm\" serve --x \"/a/.local/bin/t3cm\"\n"),
            "ExecStart=\"/home/With Space/.local/bin/inspan\" serve --x \"/a/.local/bin/t3cm\"\n"
        );
        assert_eq!(
            carry_drop_in("  ExecStart= @%h/.local/bin/t3cm t3cm serve\n"),
            "  ExecStart= @%h/.local/bin/inspan t3cm serve\n"
        );
    }

    fn drop_ins(texts: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in texts {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        dir
    }

    fn listing(dir: &Path) -> Vec<(String, String)> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                (p.file_name().unwrap().to_string_lossy().into_owned(), text)
            })
            .collect();
        files.sort();
        files
    }

    const A_CONF: &str = "[Service]\nExecStart=\nExecStart=%h/.local/bin/t3cm serve\n";
    const B_CONF: &str = "[Service]\nExecStartPre=\nExecStart=\nExecStart=%h/.local/bin/t3cm serve --port 1\n";

    #[test]
    fn a_drop_in_write_that_fails_puts_back_the_ones_before_it() {
        let dir = drop_ins(&[("a.conf", A_CONF), ("b.conf", B_CONF)]);
        let mut writes = 0;
        let failed = carry_drop_ins_with(dir.path(), |path, text, like| {
            writes += 1;
            if writes > 1 {
                bail!("no space left on device");
            }
            write_like(path, text, like)
        });
        let e = format!("{:#}", failed.err().expect("the second write fails"));
        assert!(e.contains("no space left on device"), "{e}");
        assert_eq!(
            listing(dir.path()),
            [("a.conf".to_string(), A_CONF.to_string()), ("b.conf".to_string(), B_CONF.to_string())],
            "both originals come back and nothing is left beside them"
        );
    }

    #[test]
    fn a_drop_in_that_cannot_be_put_back_is_reported_and_kept() {
        let dir = drop_ins(&[("a.conf", A_CONF), ("b.conf", B_CONF)]);
        let a = dir.path().join("a.conf");
        let mut writes = 0;
        let failed = carry_drop_ins_with(dir.path(), |path, text, like| {
            writes += 1;
            if writes > 1 {
                std::fs::remove_file(&a).unwrap();
                std::fs::create_dir(&a).unwrap();
                std::fs::write(a.join("x"), "").unwrap();
                bail!("no space left on device");
            }
            write_like(path, text, like)
        });
        let e = format!("{:#}", failed.err().expect("the second write fails"));
        assert!(e.contains("putting back the original overrides failed") && e.contains("a.conf.old"), "{e}");
        assert_eq!(std::fs::read_to_string(dir.path().join("a.conf.old")).unwrap(), A_CONF);
        assert_eq!(std::fs::read_to_string(dir.path().join("b.conf")).unwrap(), B_CONF);
    }

    #[test]
    fn carried_drop_ins_keep_their_originals_until_the_move_finishes() {
        let dir = drop_ins(&[("a.conf", A_CONF), ("same.conf", "[Service]\nNice=3\n")]);
        let carried = carry_drop_ins(dir.path()).unwrap();
        assert_eq!(carried.len(), 1);
        assert_eq!(std::fs::read_to_string(dir.path().join("a.conf.old")).unwrap(), A_CONF);
        assert_eq!(std::fs::read_to_string(dir.path().join("a.conf")).unwrap(), carry_drop_in(A_CONF));
        restore_drop_ins(&carried).unwrap();
        assert_eq!(
            listing(dir.path()),
            [("a.conf".to_string(), A_CONF.to_string()), ("same.conf".to_string(), "[Service]\nNice=3\n".to_string())]
        );
    }

    #[test]
    fn a_quoted_legacy_unit_starts_inspan() {
        let legacy = "[Unit]\nDescription=t3-codemode: x\n[Service]\nExecStart=\"%h/.local/bin/t3cm\" serve\n";
        assert_eq!(
            carry_unit(legacy),
            "[Unit]\nDescription=inspan: x\n[Service]\nExecStart=\"%h/.local/bin/inspan\" serve\n"
        );
    }

    #[test]
    fn a_legacy_agent_moves_only_when_its_plist_can_bring_it_back() {
        let plist = Path::new("/Users/a/Library/LaunchAgents/com.ottoops.t3-codemode.plist");
        assert!(agent_restorable(true, None, plist));
        assert!(agent_restorable(true, Some(Some(plist)), plist));
        assert!(!agent_restorable(false, None, plist), "an unreadable plist");
        assert!(!agent_restorable(true, Some(None), plist), "a loaded agent with no path");
        assert!(!agent_restorable(true, Some(Some(Path::new("/opt/agent.plist"))), plist), "loaded from elsewhere");
    }

    #[test]
    fn the_plist_program_is_its_first_argument() {
        let plist =
            render_plist(Path::new("/Users/a"), Path::new("/Users/a/.local/bin/t3cm"), Path::new("/l")).unwrap();
        assert_eq!(plist_program(&plist), Some(PathBuf::from("/Users/a/.local/bin/t3cm")));
        assert_eq!(plist_program("<plist></plist>"), None);
        let other = plist.replace(
            "<key>ProgramArguments</key>",
            "<key>Program</key>\n  <string>/opt/other</string>\n  <key>ProgramArguments</key>",
        );
        assert_eq!(plist_program(&other), Some(PathBuf::from("/opt/other")));
    }

    #[test]
    fn the_plist_names_the_inspan_binary_and_logs() {
        let p = render_plist(
            Path::new("/Users/a"),
            Path::new("/Users/a/.local/bin/inspan"),
            Path::new("/Users/a/Library/Logs/inspan"),
        )
        .unwrap();
        assert!(p.contains("<string>com.ottoops.inspan</string>"), "{p}");
        assert!(p.contains("<string>/Users/a/.local/bin/inspan</string>"), "{p}");
        assert!(p.contains("<string>/Users/a/Library/Logs/inspan/inspan.log</string>"), "{p}");
        assert!(p.contains("<string>/Users/a/.local/bin:/opt/homebrew/bin"), "{p}");
        assert!(!p.contains('@'), "{p}");
        assert!(render_plist(Path::new("/Users/a&b"), Path::new("/x"), Path::new("/y")).is_err());
    }

    #[test]
    fn a_legacy_unit_and_agent_carry_over_under_the_new_names() {
        let unit = String::from_utf8(SHIPPED_UNIT.to_vec()).unwrap();
        let legacy = unit
            .replace("Description=inspan:", "Description=t3-codemode:")
            .replace("/.local/bin/inspan serve", "/.local/bin/t3cm serve");
        assert_ne!(legacy, unit);
        assert_eq!(carry_unit(&legacy), unit);
        let legacy_plist = SHIPPED_PLIST
            .replace("<string>com.ottoops.inspan</string>", "<string>com.ottoops.t3-codemode</string>")
            .replace("@LOGS@/inspan.log", "@LOGS@/t3cm.log")
            .replace("@BIN@", "/Users/a/.local/bin/t3cm")
            .replace("@LOGS@", "/Users/a/Library/Logs/t3-codemode")
            .replace("@HOME@", "/Users/a");
        let want = render_plist(
            Path::new("/Users/a"),
            Path::new("/Users/a/.local/bin/inspan"),
            Path::new("/Users/a/Library/Logs/inspan"),
        )
        .unwrap();
        assert_eq!(carry_plist(&legacy_plist), want);
    }

    #[test]
    fn the_task_script_registers_inspan_like_install_ps1() {
        let s = register_task_script(
            Path::new(r"C:\Users\o'n\AppData\Local\Programs\inspan\inspan.exe"),
            Path::new(r"C:\Users\o'n\AppData\Local\inspan\logs\inspan.log"),
        );
        assert!(s.starts_with("$ErrorActionPreference = 'Stop'; "), "{s}");
        assert!(s.contains(r"-Execute 'C:\Users\o''n\AppData\Local\Programs\inspan\inspan.exe'"), "{s}");
        assert!(
            s.contains(r#"-Argument 'serve --log-file "C:\Users\o''n\AppData\Local\inspan\logs\inspan.log"'"#),
            "{s}"
        );
        assert!(s.contains(r"-WorkingDirectory 'C:\Users\o''n\AppData\Local\Programs\inspan'"), "{s}");
        assert!(
            s.contains("Register-ScheduledTask -TaskName 'inspan'")
                && s.ends_with("Start-ScheduledTask -TaskName 'inspan'"),
            "{s}"
        );
        assert!(s.contains("-RunLevel Limited") && s.contains("-MultipleInstances IgnoreNew"), "{s}");
    }

    #[test]
    fn moving_the_service_retires_the_legacy_one_and_starts_inspan() {
        assert_eq!(
            argv(&retire_legacy_steps(Manager::Systemd, 501)),
            ["systemctl --user disable t3-codemode.service", "systemctl --user stop t3-codemode.service"]
        );
        assert_eq!(
            argv(&retire_legacy_steps(Manager::Launchd, 501)),
            ["launchctl bootout gui/501/com.ottoops.t3-codemode"]
        );
        assert_eq!(
            argv(&start_steps(Manager::Systemd, 501, Path::new("/u/inspan.service"))),
            [
                "systemctl --user daemon-reload",
                "systemctl --user enable inspan.service",
                "systemctl --user restart inspan.service"
            ]
        );
        let plist = Path::new("/Users/a/Library/LaunchAgents/com.ottoops.inspan.plist");
        assert_eq!(
            argv(&start_steps(Manager::Launchd, 501, plist)),
            [
                "launchctl enable gui/501/com.ottoops.inspan",
                "launchctl bootstrap gui/501 /Users/a/Library/LaunchAgents/com.ottoops.inspan.plist"
            ]
        );
        let legacy = Path::new("/Users/a/Library/LaunchAgents/com.ottoops.t3-codemode.plist");
        assert_eq!(
            argv(&revive_legacy_steps(Manager::Launchd, 501, legacy)),
            [
                "launchctl enable gui/501/com.ottoops.t3-codemode",
                "launchctl bootstrap gui/501 /Users/a/Library/LaunchAgents/com.ottoops.t3-codemode.plist"
            ]
        );
        assert!(
            argv(&drop_legacy_steps(Manager::Task))[0]
                .ends_with("Unregister-ScheduledTask -TaskName 't3-codemode' -Confirm:$false")
        );
    }

    #[test]
    fn sums_lines_match_by_exact_name() {
        let h = "a".repeat(64);
        let sums = format!("{h}  t3cm-1.tar.gz\n{}  *t3cm-1.zip\n", "B".repeat(64));
        assert_eq!(listed_sum(&sums, "t3cm-1.tar.gz").as_deref(), Some(h.as_str()));
        assert_eq!(listed_sum(&sums, "t3cm-1.zip").unwrap(), "b".repeat(64));
        assert!(listed_sum(&sums, "t3cm-1.tar").is_none());
        let good: String = Sha256::digest(b"hi").iter().map(|b| format!("{b:02x}")).collect();
        assert!(verify_sum(b"hi", &format!("{good}  f\n"), "f").is_ok());
        assert!(verify_sum(b"ho", &format!("{good}  f\n"), "f").unwrap_err().to_string().contains("mismatch"));
    }

    #[test]
    fn printed_windows_steps_drop_the_verbatim_prefix() {
        assert_eq!(plain(Path::new(r"\\?\C:\Users\a\inspan.exe")), r"C:\Users\a\inspan.exe");
        assert_eq!(plain(Path::new(r"\\?\UNC\srv\share\inspan.exe")), r"\\srv\share\inspan.exe");
        assert_eq!(plain(Path::new("/home/a/inspan")), "/home/a/inspan");
        let (_, back) =
            manual_steps(Manager::Task, Path::new(r"\\?\C:\p\inspan.exe"), Path::new(r"\\?\C:\p\inspan.old")).unwrap();
        assert!(
            back.contains(r"Move-Item -Force -LiteralPath 'C:\p\inspan.old' -Destination 'C:\p\inspan.exe'"),
            "{back}"
        );
    }

    fn argv(steps: &[Step]) -> Vec<String> {
        steps.iter().map(shown).collect()
    }

    #[test]
    fn each_manager_restarts_its_own_service() {
        assert_eq!(argv(&Manager::Systemd.restart_steps(501)), ["systemctl --user restart inspan.service"]);
        assert_eq!(argv(&Manager::Launchd.restart_steps(501)), ["launchctl kickstart -k gui/501/com.ottoops.inspan"]);
        assert_eq!(argv(&Manager::Task.restart_steps(0)), ["schtasks /End /TN inspan", "schtasks /Run /TN inspan"]);
        assert_eq!(Manager::Task.restart_hint(0), "schtasks /End /TN inspan; schtasks /Run /TN inspan");
        assert!(Manager::Systemd.drains() && !Manager::Launchd.drains() && !Manager::Task.drains());
        assert_eq!(restart_drains(), cfg!(target_os = "linux"));
    }

    #[test]
    fn each_manager_probes_its_own_service() {
        assert_eq!(shown(&Manager::Systemd.probe(501)), "systemctl --user is-active --quiet inspan.service");
        assert_eq!(shown(&Manager::Launchd.probe(501)), "launchctl print gui/501/com.ottoops.inspan");
        let (cmd, args) = Manager::Task.probe(0);
        assert_eq!(cmd, "powershell");
        assert_eq!(
            args.last().unwrap(),
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; (Get-ScheduledTask -TaskName 'inspan').State"
        );
        assert_eq!(Manager::Launchd.stop_hint(501), "launchctl kill TERM gui/501/com.ottoops.inspan");
        assert_eq!(Manager::Task.stop_hint(0), "schtasks /End /TN inspan");
    }

    const LAUNCHD_RUNNING: &str = "gui/501/com.ottoops.inspan = {
\tactive count = 1
\tpath = /Users/a/Library/LaunchAgents/com.ottoops.inspan.plist
\ttype = LaunchAgent
\tstate = running

\tprogram = /Users/a/.local/bin/inspan
\targuments = {
\t\t/Users/a/.local/bin/inspan
\t\tserve
\t}

\tendpoints = {
\t\tstate = waiting
\t\tpid = 7
\t}
\tpid = 4242
\tlast exit code = (never exited)
}
";

    #[test]
    fn the_service_managers_name_the_binary_they_start() {
        assert_eq!(launchd_program(LAUNCHD_RUNNING), Some(PathBuf::from("/Users/a/.local/bin/inspan")));
        let no_program = LAUNCHD_RUNNING.replace("\tprogram = /Users/a/.local/bin/inspan\n", "");
        assert_eq!(launchd_program(&no_program), Some(PathBuf::from("/Users/a/.local/bin/inspan")));
        let show = "{ path=/home/a/.local/bin/inspan ; argv[]=/home/a/.local/bin/inspan serve ; ignore_errors=no ; start_time=[n/a] ; stop_time=[n/a] ; pid=0 ; code=(null) ; status=0/0 }\n";
        assert_eq!(systemd_exec_path(show), Some(PathBuf::from("/home/a/.local/bin/inspan")));
        assert_eq!(systemd_exec_path(""), None);
    }

    #[test]
    fn launchctl_print_tells_whether_the_agent_runs_and_its_pid() {
        assert!(launchd_running(LAUNCHD_RUNNING));
        assert_eq!(launchd_pid(LAUNCHD_RUNNING), Some(4242));
        let stopped = "gui/501/com.ottoops.inspan = {
\tstate = not running
\tlast exit code = 1
}
";
        assert!(!launchd_running(stopped));
        assert_eq!(launchd_pid(stopped), None);
        assert_eq!(launchd_pid("\tpid = 0\n"), None);
    }

    #[test]
    fn manual_steps_print_the_same_restart_the_update_runs() {
        let (kick, back) = manual_steps(Manager::Launchd, Path::new("/u/inspan"), Path::new("/u/inspan.old")).unwrap();
        assert_eq!(kick, Manager::Launchd.restart_hint(uid()));
        assert_eq!(back, format!("mv '/u/inspan.old' '/u/inspan' && {kick}"));
        assert!(manual_steps(Manager::Systemd, Path::new("/u/inspan"), Path::new("/u/inspan.old")).is_none());
    }

    #[test]
    fn a_unit_change_is_reported_only_when_the_release_makes_one() {
        assert!(!unit_changed(b"old", b"old", b"old"));
        assert!(!unit_changed(b"mine", b"old", b"old"));
        assert!(unit_changed(b"old", b"new", b"old"));
        assert!(unit_changed(b"mine", b"new", b"old"));
        assert!(!unit_changed(b"new", b"new", b"old"));
        assert!(SHIPPED_UNIT.starts_with(b"[Unit]"));
    }

    #[test]
    fn a_second_update_cannot_take_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let held = lock_updates(dir.path()).unwrap();
        let err = lock_updates(dir.path()).unwrap_err().to_string();
        assert!(err.contains("another inspan update is running"), "{err}");
        drop(held);
        assert!(lock_updates(dir.path()).is_ok());
    }

    #[test]
    fn a_swap_keeps_the_old_binary_and_can_put_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("inspan");
        let new = dir.path().join("download");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        let swap = Swap::install(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(sibling(&exe, ".old")).unwrap(), b"old");
        swap.roll_back().unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!sibling(&exe, ".new").exists());
    }

    #[test]
    fn proc_net_tcp_lines_find_the_listening_loopback_inode() {
        let lo4 = format!("{:08X}", u32::from_ne_bytes([127, 0, 0, 1]));
        let other4 = format!("{:08X}", u32::from_ne_bytes([10, 0, 0, 1]));
        let v4 = format!(
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
               0: {other4}:BA73 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 111 1\n\
               1: {lo4}:BA73 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 222 1\n\
               2: 00000000:BA73 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 333 1\n\
               3: {lo4}:BA73 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 444 1\n\
               4: 00000000:BA74 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 555 1\n\
               5: {lo4}:BA75 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 0 1\n"
        );
        assert_eq!(proc_listen_inode(&v4, 47731), Some(444));
        assert_eq!(proc_listen_inode(&v4, 47732), Some(555));
        assert_eq!(proc_listen_inode(&v4, 47733), None);
        assert_eq!(proc_listen_inode(&v4, 47734), None);

        let mapped_lo = format!(
            "0000000000000000{:08X}{:08X}",
            u32::from_ne_bytes([0, 0, 0xFF, 0xFF]),
            u32::from_ne_bytes([127, 0, 0, 1])
        );
        let lo6 = format!("000000000000000000000000{:08X}", u32::from_ne_bytes([0, 0, 0, 1]));
        let v6 = format!(
            "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
               0: {lo6}:BA73 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 666 1\n\
               1: {mapped_lo}:BA74 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 777 1\n\
               2: 00000000000000000000000000000000:BA75 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 888 1\n"
        );
        assert_eq!(proc_listen_inode(&v6, 47731), None);
        assert_eq!(proc_listen_inode(&v6, 47732), Some(777));
        assert_eq!(proc_listen_inode(&v6, 47733), Some(888));

        let dup = format!(
            "  sl local rem st q t r u to inode\n\
               0: {lo4}:BA73 00000000:0000 0A 0:0 0:0 0 1000 0 111 1\n\
               1: {lo4}:BA73 00000000:0000 0A 0:0 0:0 0 1000 0 222 1\n"
        );
        assert_eq!(proc_listen_inode(&dup, 47731), None);
    }

    #[test]
    fn unique_pid_accepts_one_positive_pid_and_refuses_ambiguity() {
        assert_eq!(unique_pid("4242\n"), Some(4242));
        assert_eq!(unique_pid(" 4242 \r\n4242\r\n"), Some(4242));
        assert_eq!(unique_pid("4242\n4243\n"), None);
        assert_eq!(unique_pid("0\n"), None);
        assert_eq!(unique_pid(""), None);
        assert_eq!(unique_pid("err\n"), None);
    }

    #[test]
    fn the_task_listener_must_be_a_child_of_the_task_scheduler_service() {
        let (cmd, args) = scheduler_parent_probe(4242);
        assert_eq!(cmd, "powershell");
        let script = args.last().unwrap();
        assert!(script.contains("Win32_Process -Filter 'ProcessId=4242'"), "{script}");
        assert!(script.contains("Win32_Service -Filter 'Name=''Schedule'''"), "{script}");
        assert!(script.contains("$p -eq $s"), "{script}");
    }

    #[test]
    fn task_exe_match_accepts_the_installed_binary_and_its_old_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("inspan.exe");
        let old = sibling(&exe, ".old");
        let other = dir.path().join("other.exe");
        std::fs::write(&exe, b"new").unwrap();
        std::fs::write(&old, b"old").unwrap();
        std::fs::write(&other, b"other").unwrap();
        assert!(matches_task_exe(&exe, &exe));
        assert!(matches_task_exe(&old, &exe));
        assert!(!matches_task_exe(&other, &exe));
    }

    #[test]
    fn cargo_builds_are_recognised() {
        assert!(cargo_build(Path::new("/src/inspan/target/release/inspan")));
        assert!(cargo_build(Path::new("/src/inspan/target/dist/inspan")));
        assert!(cargo_build(Path::new("/src/inspan/target/x86_64-unknown-linux-musl/debug/inspan")));
        assert!(cargo_build(Path::new("/src/inspan/target/x86_64-unknown-linux-musl/dist/inspan")));
        assert!(!cargo_build(Path::new("/home/u/.local/bin/inspan")));
        assert!(!cargo_build(Path::new("/opt/release/inspan")));
        assert!(!cargo_build(Path::new("/opt/dist/inspan")));
    }

    fn job() -> UpdateJob {
        UpdateJob {
            exe: PathBuf::from("/home/a/$bin/inspan"),
            args: ["update", "--port", "47731", "--state-dir", "/home/a/$HOME & co", "--progress", "u1"]
                .map(String::from)
                .to_vec(),
            env: vec![("PATH".into(), "/home/a/.local/bin:/usr/bin".into())],
            state_dir: PathBuf::from("/home/a/$HOME & co"),
            cwd: Some(PathBuf::from("/home/a/work")),
            automatic: false,
        }
    }

    #[test]
    fn the_board_update_runs_in_its_own_transient_unit() {
        let args = systemd_run_args(&job(), "inspan-update-1");
        assert_eq!(
            args,
            [
                "--user",
                "--collect",
                "--quiet",
                "--property=Type=exec",
                "--unit=inspan-update-1",
                "--description=inspan update started from the board",
                "--working-directory=/home/a/work",
                "--setenv=PATH=/home/a/.local/bin:/usr/bin",
                "--",
                "/home/a/$bin/inspan",
                "update",
                "--port",
                "47731",
                "--state-dir",
                "/home/a/$$HOME & co",
                "--progress",
                "u1",
            ]
        );
    }

    #[test]
    fn an_automatic_update_is_named_as_one_to_the_service_manager() {
        let automatic = UpdateJob { automatic: true, ..job() };
        let args = systemd_run_args(&automatic, "inspan-update-1");
        assert!(
            args.contains(&"--description=inspan update started by the service (autoUpdate)".to_string()),
            "{args:?}"
        );
        let script = update_task_script(&automatic).unwrap();
        assert!(script.contains("'inspan: update started by the service (autoUpdate) (inspan update)'"), "{script}");
        assert!(script.contains("-ExecutionTimeLimit ([TimeSpan]::Zero)"), "it may wait hours for calls: {script}");
        assert!(update_task_script(&job()).unwrap().contains("-ExecutionTimeLimit (New-TimeSpan -Hours 1)"));
    }

    #[test]
    fn the_board_update_job_plist_runs_once_outside_the_service() {
        let plist = render_update_plist(&job(), Path::new("/home/a/Library/Logs/inspan/update.log"));
        assert!(plist.contains("<string>com.ottoops.inspan.update</string>"), "{plist}");
        assert!(plist.contains("<string>/home/a/$HOME &amp; co</string>"), "{plist}");
        assert!(plist.contains("<key>WorkingDirectory</key>\n\t<string>/home/a/work</string>"), "{plist}");
        assert!(plist.contains("<key>PATH</key>\n\t\t<string>/home/a/.local/bin:/usr/bin</string>"), "{plist}");
        assert!(plist.contains("<key>KeepAlive</key>\n\t<false/>"), "{plist}");
        assert!(plist.contains("<key>AbandonProcessGroup</key>\n\t<true/>"), "{plist}");
    }

    #[test]
    fn the_board_update_task_is_separate_from_the_service_task() {
        let script = update_task_script(&job()).unwrap();
        assert!(script.contains("-TaskName 'inspan-update'"), "{script}");
        assert!(!script.contains("-TaskName 'inspan' "), "{script}");
        assert!(
            script.contains(r#"-Argument '"update" "--port" "47731" "--state-dir" "/home/a/$HOME & co" "--progress" "u1"' -WorkingDirectory '/home/a/work'"#),
            "{script}"
        );
        let mut quoted = job();
        quoted.args.push("a\"b".into());
        assert!(update_task_script(&quoted).is_err());
    }
}
