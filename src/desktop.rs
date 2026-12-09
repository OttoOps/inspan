use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use crate::t3::BoxFut;

const HOSTED_THREADS: &str = "https://app.t3.codes/threads/";
const APP_SCHEME: &str = "t3code";
const APP_IMAGE: &str = "T3 Code";
const LINUX_APP_PROCESS: &str = "t3code";
const STEP_TIMEOUT: Duration = Duration::from_secs(2);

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

fn is_wsl() -> bool {
    cfg!(target_os = "linux")
        && std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|s| s.to_ascii_lowercase().contains("microsoft"))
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
}

impl Default for LinuxDesktop {
    fn default() -> Self {
        LinuxDesktop { proc: PathBuf::from("/proc"), path: std::env::var_os("PATH") }
    }
}

impl LinuxDesktop {
    pub fn new(proc: impl Into<PathBuf>, path: impl Into<OsString>) -> Self {
        LinuxDesktop { proc: proc.into(), path: Some(path.into()) }
    }

    fn app_running(&self) -> bool {
        let Ok(entries) = std::fs::read_dir(&self.proc) else {
            return false;
        };
        entries.flatten().any(|e| {
            e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
                && std::fs::read_to_string(e.path().join("comm"))
                    .is_ok_and(|c| c.trim_end_matches('\n') == LINUX_APP_PROCESS)
        })
    }
}

impl Desktop for LinuxDesktop {
    fn open<'a>(&'a self, app_link: &'a str) -> BoxFut<'a, bool> {
        Box::pin(async move {
            if !self.app_running() {
                return false;
            }
            let path = self.path.as_deref();
            let Some(mime) = on_path(path, "xdg-mime") else {
                return false;
            };
            let scheme = format!("x-scheme-handler/{APP_SCHEME}");
            let Some(handler) = run(&mime, &["query", "default", &scheme]).await else {
                return false;
            };
            if handler.trim().is_empty() {
                return false;
            }
            if let Some(xdg_open) = on_path(path, "xdg-open") {
                launch(&xdg_open, &[app_link]).await
            } else if let Some(gio) = on_path(path, "gio") {
                launch(&gio, &["open", app_link]).await
            } else {
                false
            }
        })
    }
}

pub struct MacDesktop {
    path: Option<OsString>,
}

impl Default for MacDesktop {
    fn default() -> Self {
        MacDesktop { path: std::env::var_os("PATH") }
    }
}

impl MacDesktop {
    pub fn new(path: impl Into<OsString>) -> Self {
        MacDesktop { path: Some(path.into()) }
    }
}

impl Desktop for MacDesktop {
    fn open<'a>(&'a self, app_link: &'a str) -> BoxFut<'a, bool> {
        Box::pin(async move {
            let path = self.path.as_deref();
            let (Some(ps), Some(open)) = (on_path(path, "ps"), on_path(path, "open")) else {
                return false;
            };
            let Some(listed) = run(&ps, &["-axo", "comm="]).await else {
                return false;
            };
            if !listed.lines().any(mac_app_process) {
                return false;
            }
            launch(&open, &[app_link]).await
        })
    }
}

fn mac_app_process(comm: &str) -> bool {
    let name = comm.trim().rsplit('/').next().unwrap_or_default();
    name == APP_IMAGE || name.strip_prefix(APP_IMAGE).is_some_and(|rest| rest.starts_with(" ("))
}

async fn launch(exe: &Path, args: &[&str]) -> bool {
    let spawned = tokio::process::Command::new(exe)
        .args(args)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = spawned else {
        return false;
    };
    match tokio::time::timeout(STEP_TIMEOUT, child.wait()).await {
        Ok(status) => status.is_ok_and(|s| s.success()),
        Err(_) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            true
        }
    }
}

fn on_path(path: Option<&std::ffi::OsStr>, name: &str) -> Option<PathBuf> {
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

    struct Host {
        dir: tempfile::TempDir,
    }

    impl Host {
        fn new() -> Host {
            let host = Host { dir: tempfile::tempdir().unwrap() };
            std::fs::create_dir_all(host.bin()).unwrap();
            std::fs::create_dir_all(host.proc()).unwrap();
            host
        }

        fn bin(&self) -> PathBuf {
            self.dir.path().join("bin")
        }

        fn proc(&self) -> PathBuf {
            self.dir.path().join("proc")
        }

        fn log(&self) -> PathBuf {
            self.dir.path().join("launched")
        }

        fn process(&self, pid: &str, comm: &str) {
            let dir = self.proc().join(pid);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
        }

        fn tool(&self, name: &str, body: &str) {
            write_executable(&self.bin().join(name), &format!("#!/bin/sh\n{body}\n"));
        }

        fn recorder(&self, name: &str) {
            self.tool(name, &format!("printf '%s\\n' \"$*\" >> '{}'", self.log().display()));
        }

        fn launched(&self) -> String {
            std::fs::read_to_string(self.log()).unwrap_or_default()
        }

        fn linux(&self) -> LinuxDesktop {
            LinuxDesktop::new(self.proc(), self.bin())
        }

        fn mac(&self) -> MacDesktop {
            MacDesktop::new(self.bin())
        }
    }

    fn linux_host() -> Host {
        let host = Host::new();
        host.process("1", "systemd");
        host.process("4242", LINUX_APP_PROCESS);
        host.tool("xdg-mime", "echo com.example.T3Code.desktop");
        host.recorder("xdg-open");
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

    #[tokio::test]
    async fn linux_opens_the_link_in_the_running_app() {
        let host = linux_host();
        assert!(host.linux().open(LINK).await);
        assert_eq!(host.launched(), format!("{LINK}\n"));
    }

    #[tokio::test]
    async fn linux_falls_back_to_a_tab_when_the_app_is_not_running() {
        let host = linux_host();
        std::fs::remove_dir_all(host.proc().join("4242")).unwrap();
        host.process("5000", "t3code-helper");
        assert!(!host.linux().open(LINK).await);
        assert_eq!(host.launched(), "");
    }

    #[tokio::test]
    async fn linux_falls_back_to_a_tab_when_no_handler_is_registered() {
        let host = linux_host();
        host.tool("xdg-mime", "exit 0");
        assert!(!host.linux().open(LINK).await);
        host.tool("xdg-mime", "exit 1");
        assert!(!host.linux().open(LINK).await);
        std::fs::remove_file(host.bin().join("xdg-mime")).unwrap();
        assert!(!host.linux().open(LINK).await);
        assert_eq!(host.launched(), "");
    }

    #[tokio::test]
    async fn linux_reports_a_launcher_that_fails() {
        let host = linux_host();
        host.tool("xdg-open", "exit 4");
        assert!(!host.linux().open(LINK).await);
    }

    #[tokio::test]
    async fn linux_uses_gio_without_xdg_open() {
        let host = linux_host();
        std::fs::remove_file(host.bin().join("xdg-open")).unwrap();
        assert!(!host.linux().open(LINK).await);
        host.recorder("gio");
        assert!(host.linux().open(LINK).await);
        assert_eq!(host.launched(), format!("open {LINK}\n"));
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
        host.tool("ps", "echo /sbin/launchd; echo '/Applications/Other.app/Contents/MacOS/T3 Code Helper'");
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
        assert!(!mac_app_process("/Applications/T3 Code.app/Contents/Frameworks/T3 Code Helper"));
        assert!(!mac_app_process("/usr/bin/grep"));
    }
}
