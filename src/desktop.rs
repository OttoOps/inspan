use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::time::Instant;

use crate::t3::BoxFut;

const HOSTED_THREADS: &str = "https://app.t3.codes/threads/";
const APP_SCHEME: &str = "t3code";
const APP_IMAGE: &str = "T3 Code";
const LINUX_APP_PROCESS: &str = "t3code";
const STEP_TIMEOUT: Duration = Duration::from_secs(2);
const OPEN_BUDGET: Duration = Duration::from_millis(2500);
const MAX_LOOKUPS: usize = 4;

pub trait Desktop: Send + Sync {
    fn open<'a>(&'a self, app_link: &'a str) -> BoxFut<'a, bool>;
}

pub fn app_link(link: &str) -> Option<String> {
    let rest = link.strip_prefix(HOSTED_THREADS)?;
    let (env, thread) = rest.split_once('/')?;
    let ok = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b));
    (ok(env) && ok(thread)).then(|| format!("{APP_SCHEME}://threads/{env}/{thread}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Linux,
    MacOs,
}

impl Platform {
    pub fn detect() -> Platform {
        Platform::from_os(std::env::consts::OS, is_wsl())
    }

    pub fn from_os(os: &str, wsl: bool) -> Platform {
        match os {
            "windows" => Platform::Windows,
            "macos" => Platform::MacOs,
            _ if wsl => Platform::Windows,
            _ => Platform::Linux,
        }
    }

    pub fn desktop(self) -> Arc<dyn Desktop> {
        match self {
            Platform::Windows => Arc::new(WindowsDesktop),
            Platform::Linux => Arc::new(LinuxDesktop::default()),
            Platform::MacOs => Arc::new(MacDesktop::default()),
        }
    }
}

pub fn platform_desktop() -> Arc<dyn Desktop> {
    Platform::detect().desktop()
}

/// Opens a web page in the user's own browser. The URL is one argument of the opener and never goes through a shell.
pub fn open_in_browser(url: &reqwest::Url) -> bool {
    if !matches!(url.scheme(), "https" | "http") {
        return false;
    }
    let path = std::env::var_os("PATH");
    let opener = match Platform::detect() {
        Platform::Windows => windows_exe("rundll32.exe").map(|exe| (exe, Some("url.dll,FileProtocolHandler"))),
        Platform::MacOs => on_path(path.as_deref(), "open").map(|exe| (exe, None)),
        Platform::Linux => on_path(path.as_deref(), "xdg-open").map(|exe| (exe, None)),
    };
    let Some((exe, first)) = opener else {
        return false;
    };
    let mut command = std::process::Command::new(exe);
    command.args(first).arg(url.as_str()).current_dir("/");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().is_ok()
}

fn is_wsl() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let osrelease = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let binfmt: Vec<String> = std::fs::read_dir("/proc/sys/fs/binfmt_misc")
        .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    wsl_signs(&osrelease, std::env::var_os("WSL_DISTRO_NAME").is_some(), &binfmt)
}

fn wsl_signs(osrelease: &str, distro_name: bool, binfmt: &[String]) -> bool {
    osrelease.to_ascii_lowercase().contains("microsoft")
        || distro_name
        || binfmt.iter().any(|n| n.starts_with("WSLInterop"))
}

pub struct WindowsDesktop;

impl Desktop for WindowsDesktop {
    fn open<'a>(&'a self, app_link: &'a str) -> BoxFut<'a, bool> {
        Box::pin(async move {
            let (Some(tasklist), Some(rundll32)) = (windows_exe("tasklist.exe"), windows_exe("rundll32.exe")) else {
                return false;
            };
            let filter = format!("IMAGENAME eq {APP_IMAGE}*");
            let Some(listed) = run(&tasklist, &["/FI", &filter, "/NH", "/FO", "CSV"]).await else {
                return false;
            };
            if !listed.contains(&format!("\"{APP_IMAGE}")) {
                return false;
            }
            let launch = tokio::process::Command::new(&rundll32)
                .args(["url.dll,FileProtocolHandler", app_link])
                .current_dir("/")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut child) = launch else {
                return false;
            };
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            true
        })
    }
}

pub struct LinuxDesktop {
    proc: PathBuf,
    path: Option<OsString>,
    applications: Vec<PathBuf>,
    lookups: &'static Lookups,
}

impl Default for LinuxDesktop {
    fn default() -> Self {
        let env_dir = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty());
        let data_home = env_dir("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env_dir("HOME").map(|h| Path::new(&h).join(".local/share")));
        let data_dirs = env_dir("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let applications =
            data_home.into_iter().chain(std::env::split_paths(&data_dirs)).map(|d| d.join("applications")).collect();
        LinuxDesktop { proc: PathBuf::from("/proc"), path: std::env::var_os("PATH"), applications, lookups: &LOOKUPS }
    }
}

impl LinuxDesktop {
    pub fn new(proc: impl Into<PathBuf>, path: impl Into<OsString>, applications: Vec<PathBuf>) -> Self {
        LinuxDesktop { proc: proc.into(), path: Some(path.into()), applications, lookups: &LOOKUPS }
    }

    async fn dispatch(&self, app_link: &str, deadline: Instant) -> bool {
        let (proc, path) = (self.proc.clone(), self.path.clone());
        let found = self
            .lookups
            .run(move || {
                let tool = |name| on_path(path.as_deref(), name);
                linux_app_running(&proc).then(|| (tool("xdg-mime"), tool("gtk-launch"), tool("gio")))
            })
            .await
            .flatten();
        let Some((Some(mime), gtk_launch, gio)) = found else {
            return false;
        };
        let scheme = format!("x-scheme-handler/{APP_SCHEME}");
        let Some(handler) = run(&mime, &["query", "default", &scheme]).await else {
            return false;
        };
        let id = handler.trim();
        if !id.ends_with(".desktop") || id.contains(['/', '\n']) || id.starts_with('.') {
            return false;
        }
        let (applications, wanted) = (self.applications.clone(), id.to_string());
        let lookup = move || desktop_entry(&applications, &wanted).map(|e| (entry_hidden(&e), e));
        let Some(entry) = self.lookups.run(lookup).await else {
            return false;
        };
        match (gio, entry, gtk_launch) {
            (_, Some((true, _)), _) => false,
            (Some(gio), Some((false, entry)), _) => {
                launch(&gio, &[OsStr::new("launch"), entry.as_os_str(), OsStr::new(app_link)], deadline).await
            }
            (_, _, Some(gtk_launch)) => launch(&gtk_launch, &[OsStr::new(id), OsStr::new(app_link)], deadline).await,
            _ => false,
        }
    }
}

fn linux_app_running(proc: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(proc) else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())) && linux_app_process(&e.path())
    })
}

fn desktop_entry(applications: &[PathBuf], id: &str) -> Option<PathBuf> {
    applications.iter().find_map(|dir| find_desktop_id(dir, "", id))
}

fn entry_hidden(entry: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(entry) else {
        return false;
    };
    let mut in_main = false;
    text.lines().map(str::trim).any(|line| {
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            return false;
        }
        in_main
            && line
                .split_once('=')
                .is_some_and(|(key, value)| key.trim() == "Hidden" && matches!(value.trim(), "true" | "1"))
    })
}

fn find_desktop_id(dir: &Path, prefix: &str, id: &str) -> Option<PathBuf> {
    let rest = id.strip_prefix(prefix)?;
    let direct = dir.join(rest);
    if direct.is_file() {
        return Some(direct);
    }
    let mut subdirs: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok().map(|n| (n, e.path())))
        .filter(|(name, path)| !name.is_empty() && rest.starts_with(&format!("{name}-")) && path.is_dir())
        .collect();
    subdirs.sort();
    subdirs.into_iter().find_map(|(name, path)| find_desktop_id(&path, &format!("{prefix}{name}-"), id))
}

static LOOKUPS: Lookups = Lookups::new(MAX_LOOKUPS);

struct Lookups {
    busy: AtomicUsize,
    max: usize,
}

struct LookupSlot(&'static Lookups);

impl Drop for LookupSlot {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Lookups {
    const fn new(max: usize) -> Lookups {
        Lookups { busy: AtomicUsize::new(0), max }
    }

    async fn run<T: Send + 'static>(&'static self, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let slot = LookupSlot(self);
        if self.busy.fetch_add(1, Ordering::AcqRel) >= self.max {
            return None;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        let spawned = std::thread::Builder::new().name("desktop-lookup".into()).spawn(move || {
            let value = f();
            drop(slot);
            let _ = tx.send(value);
        });
        spawned.ok()?;
        rx.await.ok()
    }
}

fn linux_app_process(pid: &Path) -> bool {
    let read = |name: &str| std::fs::read(pid.join(name)).ok();
    let comm_matches =
        read("comm").is_some_and(|c| c.strip_suffix(b"\n").unwrap_or(&c) == LINUX_APP_PROCESS.as_bytes());
    let live = read("stat").is_some_and(|s| {
        let state = s.iter().rposition(|&b| b == b')').and_then(|i| s.get(i + 2));
        state.is_some_and(|b| !b"ZXx".contains(b))
    });
    let main = read("cmdline").is_some_and(|c| !c.split(|&b| b == 0 || b == b' ').any(|a| a.starts_with(b"--type=")));
    let gui = read("environ").is_some_and(|e| !e.split(|&b| b == 0).any(|v| v.starts_with(b"ELECTRON_RUN_AS_NODE=")));
    comm_matches && live && main && gui
}

impl Desktop for LinuxDesktop {
    fn open<'a>(&'a self, app_link: &'a str) -> BoxFut<'a, bool> {
        Box::pin(async move {
            let deadline = Instant::now() + OPEN_BUDGET;
            tokio::time::timeout_at(deadline, self.dispatch(app_link, deadline)).await.unwrap_or(false)
        })
    }
}

pub struct MacDesktop {
    path: Option<OsString>,
    lookups: &'static Lookups,
}

impl Default for MacDesktop {
    fn default() -> Self {
        MacDesktop { path: std::env::var_os("PATH"), lookups: &LOOKUPS }
    }
}

impl MacDesktop {
    pub fn new(path: impl Into<OsString>) -> Self {
        MacDesktop { path: Some(path.into()), lookups: &LOOKUPS }
    }

    async fn dispatch(&self, app_link: &str, deadline: Instant) -> bool {
        let path = self.path.clone();
        let found = self
            .lookups
            .run(move || on_path(path.as_deref(), "ps").zip(on_path(path.as_deref(), "open")))
            .await
            .flatten();
        let Some((ps, open)) = found else {
            return false;
        };
        let Some(listed) = run(&ps, &["-axo", "comm="]).await else {
            return false;
        };
        if !listed.lines().any(mac_app_process) {
            return false;
        }
        launch(&open, &[OsStr::new(app_link)], deadline).await
    }
}

impl Desktop for MacDesktop {
    fn open<'a>(&'a self, app_link: &'a str) -> BoxFut<'a, bool> {
        Box::pin(async move {
            let deadline = Instant::now() + OPEN_BUDGET;
            tokio::time::timeout_at(deadline, self.dispatch(app_link, deadline)).await.unwrap_or(false)
        })
    }
}

fn mac_app_process(comm: &str) -> bool {
    let name = comm.trim().rsplit('/').next().unwrap_or_default();
    match name.strip_prefix(APP_IMAGE) {
        Some("") => true,
        Some(rest) => rest
            .strip_prefix(" (")
            .and_then(|r| r.strip_suffix(')'))
            .is_some_and(|channel| !channel.is_empty() && !channel.contains(['(', ')'])),
        None => false,
    }
}

async fn launch(exe: &Path, args: &[&OsStr], deadline: Instant) -> bool {
    if Instant::now() >= deadline {
        return false;
    }
    let spawned = tokio::process::Command::new(exe)
        .args(args)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let Ok(mut child) = spawned else {
        return false;
    };
    matches!(tokio::time::timeout_at(deadline, child.wait()).await, Ok(Ok(status)) if status.success())
}

fn on_path(path: Option<&OsStr>, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path?).map(|d| d.join(name)).find(|p| p.is_file())
}

async fn run(exe: &Path, args: &[&str]) -> Option<String> {
    let child = tokio::process::Command::new(exe)
        .args(args)
        .current_dir("/")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(STEP_TIMEOUT, child).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn windows_exe(name: &str) -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).map(|d| d.join(name)).collect::<Vec<_>>())
        .unwrap_or_default();
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let drives = mounts.lines().filter_map(|l| {
        let mut f = l.split_whitespace();
        let (_, dir, _, opts) = (f.next()?, f.next()?, f.next()?, f.next()?);
        opts.contains("drvfs").then(|| Path::new(dir).join("Windows").join("System32").join(name))
    });
    on_path.into_iter().chain(drives).find(|p| p.is_file())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::fake::write_executable;

    const LINK: &str = "t3code://threads/env-1/thread-1";
    const HANDLER: &str = "com.example.T3Code.desktop";

    struct Host {
        dir: tempfile::TempDir,
    }

    impl Host {
        fn new() -> Host {
            let host = Host { dir: tempfile::tempdir().unwrap() };
            for d in [host.bin(), host.proc(), host.apps()] {
                std::fs::create_dir_all(d).unwrap();
            }
            host
        }

        fn bin(&self) -> PathBuf {
            self.dir.path().join("bin")
        }

        fn proc(&self) -> PathBuf {
            self.dir.path().join("proc")
        }

        fn apps(&self) -> PathBuf {
            self.dir.path().join("applications")
        }

        fn log(&self) -> PathBuf {
            self.dir.path().join("launched")
        }

        fn process(&self, pid: &str, comm: &str, state: char, args: &[&str], env: &[&str]) {
            let dir = self.proc().join(pid);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(dir.join("stat"), format!("{pid} ({comm}) {state} 1 1 1")).unwrap();
            let nul = |v: &[&str]| v.iter().map(|a| format!("{a}\0")).collect::<String>();
            std::fs::write(dir.join("cmdline"), nul(args)).unwrap();
            std::fs::write(dir.join("environ"), nul(env)).unwrap();
        }

        fn gui(&self, pid: &str) {
            self.process(pid, LINUX_APP_PROCESS, 'S', &["/opt/T3 Code/t3code"], &["HOME=/home/user"]);
        }

        fn helpers(&self) {
            self.process("1", "systemd", 'S', &["/sbin/init"], &[]);
            self.process("500", LINUX_APP_PROCESS, 'S', &["/opt/T3 Code/t3code", "--type=renderer"], &[]);
            self.process("503", LINUX_APP_PROCESS, 'S', &["/opt/T3 Code/t3code --type=zygote "], &[]);
            self.process(
                "501",
                LINUX_APP_PROCESS,
                'S',
                &["/opt/T3 Code/t3code", "server.mjs"],
                &["ELECTRON_RUN_AS_NODE=1"],
            );
            self.process("502", "t3code-helper", 'S', &["/opt/t3code-helper"], &[]);
        }

        fn tool(&self, name: &str, body: &str) {
            write_executable(&self.bin().join(name), &format!("#!/bin/sh\n{body}\n"));
        }

        fn record(&self) -> String {
            format!("printf '%s\\n' \"$*\" >> '{}'", self.log().display())
        }

        fn recorder(&self, name: &str) {
            self.tool(name, &self.record());
        }

        fn launched(&self) -> String {
            std::fs::read_to_string(self.log()).unwrap_or_default()
        }

        fn linux(&self) -> LinuxDesktop {
            own_pool(LinuxDesktop::new(self.proc(), self.bin(), vec![self.dir.path().join("missing"), self.apps()]))
        }

        fn mac(&self) -> MacDesktop {
            MacDesktop { lookups: pool(), ..MacDesktop::new(self.bin()) }
        }
    }

    fn pool() -> &'static Lookups {
        Box::leak(Box::new(Lookups::new(MAX_LOOKUPS)))
    }

    fn own_pool(desktop: LinuxDesktop) -> LinuxDesktop {
        LinuxDesktop { lookups: pool(), ..desktop }
    }

    fn linux_host() -> Host {
        let host = Host::new();
        host.helpers();
        host.gui("4242");
        host.tool("xdg-mime", &format!("echo {HANDLER}"));
        std::fs::write(host.apps().join(HANDLER), "[Desktop Entry]\n").unwrap();
        host.recorder("gio");
        host
    }

    #[test]
    fn each_platform_picks_its_own_desktop() {
        assert_eq!(Platform::from_os("windows", false), Platform::Windows);
        assert_eq!(Platform::from_os("linux", true), Platform::Windows);
        assert_eq!(Platform::from_os("linux", false), Platform::Linux);
        assert_eq!(Platform::from_os("macos", false), Platform::MacOs);
        assert_eq!(Platform::from_os("freebsd", false), Platform::Linux);
        let host = if cfg!(target_os = "macos") { Platform::MacOs } else { Platform::Linux };
        if !is_wsl() {
            assert_eq!(Platform::detect(), host);
        }
    }

    #[test]
    fn wsl_is_recognised_without_microsoft_in_the_kernel_name() {
        let none: [String; 0] = [];
        assert!(wsl_signs("5.15.167.4-microsoft-standard-WSL2", false, &none));
        assert!(wsl_signs("6.6.0-custom", true, &none));
        assert!(wsl_signs("6.6.0-custom", false, &["register".into(), "WSLInterop-late".into()]));
        assert!(!wsl_signs("6.17.0-generic", false, &["register".into(), "status".into()]));
    }

    #[tokio::test]
    async fn linux_opens_the_link_through_the_registered_desktop_entry() {
        let host = linux_host();
        assert!(host.linux().open(LINK).await);
        let entry = host.apps().join(HANDLER);
        assert_eq!(host.launched(), format!("launch {} {LINK}\n", entry.display()));
    }

    #[tokio::test]
    async fn linux_resolves_the_desktop_id_as_xdg_does() {
        let host = linux_host();
        let id = "vendor-T3Code.desktop";
        let system = host.dir.path().join("system");
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join(id), "[Desktop Entry]\n").unwrap();
        std::fs::create_dir_all(host.apps().join("vendor")).unwrap();
        let user_entry = host.apps().join("vendor").join("T3Code.desktop");
        std::fs::write(&user_entry, "[Desktop Entry]\n").unwrap();
        host.tool("xdg-mime", &format!("echo {id}"));
        let desktop = own_pool(LinuxDesktop::new(host.proc(), host.bin(), vec![host.apps(), system.clone()]));
        assert!(desktop.open(LINK).await);
        assert_eq!(host.launched(), format!("launch {} {LINK}\n", user_entry.display()));
        assert_eq!(desktop_entry(&[system.clone(), host.apps()], id), Some(system.join(id)));
        assert_eq!(desktop_entry(&[host.apps()], "vendor-Other.desktop"), None);

        let deep_id = "a-b-c-d-e-f-g-h-i-j-k-l-m-n-o-p-q-r-T3Code.desktop";
        let deep = host.apps().join("a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("T3Code.desktop"), "").unwrap();
        std::fs::write(system.join(deep_id), "").unwrap();
        assert_eq!(desktop_entry(&[host.apps(), system.clone()], deep_id), Some(deep.join("T3Code.desktop")));

        let linked_id = "linked-T3Code.desktop";
        let target = host.dir.path().join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("T3Code.desktop"), "").unwrap();
        std::os::unix::fs::symlink(&target, host.apps().join("linked")).unwrap();
        std::fs::write(system.join(linked_id), "").unwrap();
        assert_eq!(
            desktop_entry(&[host.apps(), system.clone()], linked_id),
            Some(host.apps().join("linked").join("T3Code.desktop"))
        );
    }

    #[tokio::test]
    async fn nothing_launches_once_the_deadline_has_passed() {
        let host = linux_host();
        assert!(!launch(&host.bin().join("gio"), &[OsStr::new(LINK)], Instant::now()).await);
        assert_eq!(host.launched(), "");
    }

    #[tokio::test]
    async fn linux_falls_back_to_a_tab_when_only_helpers_or_a_zombie_remain() {
        let host = linux_host();
        std::fs::remove_dir_all(host.proc().join("4242")).unwrap();
        assert!(!host.linux().open(LINK).await);
        host.process("4242", LINUX_APP_PROCESS, 'Z', &[], &[]);
        assert!(!host.linux().open(LINK).await);
        assert_eq!(host.launched(), "");
    }

    #[tokio::test]
    async fn linux_falls_back_to_a_tab_when_no_handler_is_registered() {
        let host = linux_host();
        for body in ["exit 0", "exit 1", "echo ../evil.desktop", "echo firefox"] {
            host.tool("xdg-mime", body);
            assert!(!host.linux().open(LINK).await, "{body}");
        }
        std::fs::remove_file(host.bin().join("xdg-mime")).unwrap();
        assert!(!host.linux().open(LINK).await);
        assert_eq!(host.launched(), "");
    }

    #[tokio::test]
    async fn linux_reports_a_launcher_that_fails() {
        let host = linux_host();
        host.tool("gio", "exit 4");
        assert!(!host.linux().open(LINK).await);
    }

    #[tokio::test]
    async fn linux_uses_gtk_launch_without_gio_or_an_entry_file() {
        let host = linux_host();
        host.recorder("gtk-launch");
        std::fs::remove_file(host.apps().join(HANDLER)).unwrap();
        assert!(host.linux().open(LINK).await);
        std::fs::write(host.apps().join(HANDLER), "[Desktop Entry]\n").unwrap();
        std::fs::remove_file(host.bin().join("gio")).unwrap();
        assert!(host.linux().open(LINK).await);
        std::fs::remove_file(host.bin().join("gtk-launch")).unwrap();
        assert!(!host.linux().open(LINK).await);
        assert_eq!(host.launched(), format!("{HANDLER} {LINK}\n{HANDLER} {LINK}\n"));
    }

    #[tokio::test]
    async fn linux_prefers_gio_with_the_entry_over_gtk_launch() {
        let host = linux_host();
        host.tool("gtk-launch", "exit 1");
        assert!(host.linux().open(LINK).await);
        assert_eq!(host.launched(), format!("launch {} {LINK}\n", host.apps().join(HANDLER).display()));
    }

    #[tokio::test]
    async fn linux_falls_back_to_a_tab_when_the_handler_entry_is_hidden() {
        let host = linux_host();
        host.recorder("gtk-launch");
        let system = host.dir.path().join("system");
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join(HANDLER), "[Desktop Entry]\n").unwrap();
        std::fs::write(host.apps().join(HANDLER), "[Desktop Entry]\nName=T3 Code\nHidden = true\n").unwrap();
        let desktop = own_pool(LinuxDesktop::new(host.proc(), host.bin(), vec![host.apps(), system]));
        assert!(!desktop.open(LINK).await);
        std::fs::write(host.apps().join(HANDLER), "[Desktop Entry]\nHidden=false\n[Desktop Action x]\nHidden=true\n")
            .unwrap();
        assert!(desktop.open(LINK).await);
        assert_eq!(host.launched(), format!("launch {} {LINK}\n", host.apps().join(HANDLER).display()));
    }

    #[tokio::test]
    async fn a_full_lookup_pool_opens_a_tab_without_launching() {
        static FULL: Lookups = Lookups::new(0);
        let host = linux_host();
        host.recorder("gtk-launch");
        let desktop = LinuxDesktop { lookups: &FULL, ..host.linux() };
        assert!(!desktop.open(LINK).await);
        let mac = MacDesktop { lookups: &FULL, ..host.mac() };
        assert!(!mac.open(LINK).await);
        assert_eq!(host.launched(), "");
    }

    #[tokio::test]
    async fn stalled_lookups_are_capped() {
        static CAPPED: Lookups = Lookups::new(2);
        let gate = Arc::new(std::sync::Barrier::new(3));
        let mut stalled = Vec::new();
        for _ in 0..2 {
            let gate = gate.clone();
            stalled.push(tokio::spawn(CAPPED.run(move || {
                gate.wait();
                true
            })));
        }
        while CAPPED.busy.load(Ordering::Acquire) < 2 {
            tokio::task::yield_now().await;
        }
        assert_eq!(CAPPED.run(|| true).await, None);
        gate.wait();
        for task in stalled {
            assert_eq!(task.await.unwrap(), Some(true));
        }
        assert_eq!(CAPPED.run(|| true).await, Some(true));
        assert_eq!(CAPPED.busy.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn a_slow_open_gives_up_before_the_board_does_and_never_lands_late() {
        let host = linux_host();
        host.tool("xdg-mime", &format!("sleep 1.2; echo {HANDLER}"));
        host.tool("gio", &format!("sleep 1.8; {}", host.record()));
        let started = Instant::now();
        assert!(!host.linux().open(LINK).await);
        assert!(started.elapsed() < Duration::from_millis(2900), "{:?}", started.elapsed());
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(host.launched(), "");
    }

    #[tokio::test]
    async fn macos_opens_the_link_in_the_running_app() {
        let host = Host::new();
        host.tool("ps", "echo /sbin/launchd; echo '/Applications/T3 Code.app/Contents/MacOS/T3 Code'");
        host.recorder("open");
        assert!(host.mac().open(LINK).await);
        assert_eq!(host.launched(), format!("{LINK}\n"));
    }

    #[tokio::test]
    async fn macos_falls_back_to_a_tab_without_the_app_or_its_scheme() {
        let host = Host::new();
        host.tool("ps", "echo '/Applications/T3 Code (Beta).app/Contents/Frameworks/T3 Code (Beta) Helper (Renderer).app/Contents/MacOS/T3 Code (Beta) Helper (Renderer)'");
        host.recorder("open");
        assert!(!host.mac().open(LINK).await);
        assert_eq!(host.launched(), "");
        host.tool("ps", "echo '/Applications/T3 Code (Nightly).app/Contents/MacOS/T3 Code (Nightly)'");
        host.tool("open", "exit 1");
        assert!(!host.mac().open(LINK).await);
    }

    #[test]
    fn only_the_app_itself_counts_as_running_on_macos() {
        assert!(mac_app_process("/Applications/T3 Code.app/Contents/MacOS/T3 Code"));
        assert!(mac_app_process("T3 Code (Nightly)"));
        for helper in [
            "/Applications/T3 Code.app/Contents/Frameworks/T3 Code Helper.app/Contents/MacOS/T3 Code Helper",
            "T3 Code (Beta) Helper",
            "T3 Code (Nightly) Helper (Renderer)",
            "T3 Code ()",
            "/usr/bin/grep",
        ] {
            assert!(!mac_app_process(helper), "{helper}");
        }
    }
}
