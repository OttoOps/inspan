use std::path::{Path, PathBuf};

const APP: &str = "inspan";
const LEGACY_APP: &str = "t3-codemode";
pub const BIN: &str = "inspan";
pub const LEGACY_BIN: &str = "t3cm";
pub const STORE_FILE: &str = "store.db";
pub const ENV_PREFIX: &str = "INSPAN_";
pub const LEGACY_ENV_PREFIX: &str = "T3CM_";

pub fn random_id() -> String {
    let mut b = [0u8; 12];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn legacy_env_renames(
    vars: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Vec<(String, std::ffi::OsString)> {
    let vars: Vec<_> = vars.into_iter().collect();
    let set = |name: &str| vars.iter().any(|(k, _)| k.to_str() == Some(name));
    vars.iter()
        .filter_map(|(k, v)| Some((format!("{ENV_PREFIX}{}", k.to_str()?.strip_prefix(LEGACY_ENV_PREFIX)?), v.clone())))
        .filter(|(new, _)| !set(new))
        .collect()
}

pub fn adopt_legacy_env() {
    for (name, value) in legacy_env_renames(std::env::vars_os()) {
        // SAFETY: main calls this before it starts the runtime, while the process has one thread.
        unsafe { std::env::set_var(name, value) };
    }
}

#[cfg(target_os = "linux")]
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

#[cfg(target_os = "linux")]
pub fn home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/"))
}

#[cfg(target_os = "linux")]
fn config_base() -> PathBuf {
    std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".config"))
}

#[cfg(target_os = "linux")]
fn state_base() -> PathBuf {
    std::env::var("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".local").join("state"))
}

#[cfg(not(target_os = "linux"))]
fn base_dirs() -> Option<directories::BaseDirs> {
    directories::BaseDirs::new()
}

#[cfg(not(target_os = "linux"))]
pub fn home_dir() -> Option<PathBuf> {
    base_dirs().map(|b| b.home_dir().to_path_buf()).filter(|h| !h.as_os_str().is_empty())
}

#[cfg(not(target_os = "linux"))]
pub fn home() -> PathBuf {
    home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(not(target_os = "linux"))]
fn config_base() -> PathBuf {
    base_dirs().map(|b| b.config_local_dir().to_path_buf()).unwrap_or_else(|| home().join(".config"))
}

#[cfg(not(target_os = "linux"))]
fn state_base() -> PathBuf {
    base_dirs()
        .map(|b| b.state_dir().unwrap_or(b.data_local_dir()).to_path_buf())
        .unwrap_or_else(|| home().join(".local").join("state"))
}

pub fn config_dir() -> PathBuf {
    config_base().join(APP)
}

pub fn legacy_config_dir() -> PathBuf {
    config_base().join(LEGACY_APP)
}

pub fn config_dir_under(home: &Path, xdg_config: Option<&Path>) -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = {
        let _ = xdg_config;
        home.join("Library").join("Application Support")
    };
    #[cfg(windows)]
    let base = {
        let _ = xdg_config;
        home.join("AppData").join("Local")
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let base = xdg_config.map(Path::to_path_buf).unwrap_or_else(|| home.join(".config"));
    base.join(APP)
}

pub fn new_state_dir() -> PathBuf {
    state_base().join(APP)
}

pub fn legacy_state_dir() -> PathBuf {
    state_base().join(LEGACY_APP)
}

pub fn state_dir() -> PathBuf {
    pick_state_dir(new_state_dir(), legacy_state_dir())
}

pub fn pick_state_dir(new: PathBuf, legacy: PathBuf) -> PathBuf {
    let holds_store = |dir: &Path| dir.join(STORE_FILE).exists();
    if !holds_store(&new) && holds_store(&legacy) { legacy } else { new }
}

pub fn lies_in(path: &Path, dir: &Path) -> bool {
    let lexical = |p: &Path| {
        let mut out = PathBuf::new();
        for c in std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).components() {
            match c {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                c => out.push(c),
            }
        }
        out
    };
    if lexical(path).starts_with(lexical(dir)) {
        return true;
    }
    let Ok(dir) = std::fs::canonicalize(dir) else { return false };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let link = std::fs::canonicalize(parent).map(|p| p.join(path.file_name().unwrap_or_default()));
    [link, std::fs::canonicalize(path)].into_iter().flatten().any(|p| p.starts_with(&dir))
}

pub fn take_over_state_dir(new: &Path, legacy: &Path) -> std::io::Result<bool> {
    let empty = |dir: &Path| -> std::io::Result<Option<bool>> {
        match std::fs::read_dir(dir) {
            Ok(mut entries) => Ok(Some(entries.next().is_none())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    };
    if empty(legacy)? != Some(false) {
        return Ok(false);
    }
    match empty(new)? {
        Some(false) => return Ok(false),
        Some(true) => std::fs::remove_dir(new)?,
        None => {
            if let Some(parent) = new.parent() {
                std::fs::create_dir_all(parent)?;
            }
        }
    }
    std::fs::rename(legacy, new)?;
    Ok(true)
}

#[cfg(windows)]
fn programs() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join("AppData").join("Local"))
        .join("Programs")
}

#[cfg(windows)]
pub fn installed_exe() -> PathBuf {
    programs().join(APP).join(exe_name(BIN))
}

#[cfg(windows)]
pub fn legacy_exe() -> PathBuf {
    programs().join(LEGACY_APP).join(exe_name(LEGACY_BIN))
}

#[cfg(not(windows))]
pub fn installed_exe() -> PathBuf {
    home().join(".local").join("bin").join(BIN)
}

#[cfg(not(windows))]
pub fn legacy_exe() -> PathBuf {
    home().join(".local").join("bin").join(LEGACY_BIN)
}

pub fn is_legacy_name(arg0: &std::ffi::OsStr) -> bool {
    Path::new(arg0).file_stem().is_some_and(|s| s.eq_ignore_ascii_case(LEGACY_BIN))
}

pub fn invoked_name() -> &'static str {
    match std::env::args_os().next() {
        Some(arg0) if is_legacy_name(&arg0) => LEGACY_BIN,
        _ => BIN,
    }
}

#[cfg(target_os = "linux")]
pub fn legacy_service_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    Some(base.unwrap_or_else(|| home().join(".config")).join("systemd").join("user").join("t3-codemode.service"))
}

#[cfg(target_os = "macos")]
pub fn legacy_service_file() -> Option<PathBuf> {
    Some(home().join("Library").join("LaunchAgents").join("com.ottoops.t3-codemode.plist"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn legacy_service_file() -> Option<PathBuf> {
    None
}

pub fn deprecation_notice() -> String {
    let mut notice = format!(
        "{LEGACY_BIN} is now {BIN}, and the {LEGACY_BIN} name goes away in a later release; run {BIN} instead."
    );
    if legacy_service_file().is_some_and(|f| f.exists()) {
        notice.push_str(&format!(" The service still runs as t3-codemode; `{LEGACY_BIN} update` moves it to {BIN}."));
    }
    notice
}

pub struct Service {
    pub status: &'static str,
    pub start: &'static str,
    pub restart: &'static str,
    pub logs: &'static str,
}

#[cfg(target_os = "macos")]
pub const SERVICE: Service = Service {
    status: "launchctl print gui/$(id -u)/com.ottoops.inspan",
    start: "launchctl kickstart gui/$(id -u)/com.ottoops.inspan",
    restart: "launchctl kickstart -k gui/$(id -u)/com.ottoops.inspan",
    logs: "~/Library/Logs/inspan/inspan.log",
};

#[cfg(windows)]
pub const SERVICE: Service = Service {
    status: "Get-ScheduledTask inspan | Get-ScheduledTaskInfo",
    start: "Enable-ScheduledTask inspan; Start-ScheduledTask inspan",
    restart: "Stop-ScheduledTask inspan; Start-ScheduledTask inspan",
    logs: "Get-Content \"$env:LOCALAPPDATA\\inspan\\logs\\inspan.log\"",
};

#[cfg(not(any(target_os = "macos", windows)))]
pub const SERVICE: Service = Service {
    status: "systemctl --user status inspan",
    start: "systemctl --user start inspan",
    restart: "systemctl --user restart inspan",
    logs: "journalctl --user -u inspan",
};

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(unix)]
pub fn private_dir(path: &Path) -> std::io::Result<()> {
    set_mode(path, 0o700)
}

#[cfg(unix)]
pub fn private_file(path: &Path) -> std::io::Result<()> {
    set_mode(path, 0o600)
}

#[cfg(not(unix))]
pub fn private_dir(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(unix))]
pub fn private_file(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(windows)]
pub fn executable_variants(path: PathBuf) -> Vec<PathBuf> {
    const LAUNCHABLE: &[&str] = &[".COM", ".EXE", ".BAT", ".CMD"];
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| LAUNCHABLE.join(";"));
    let mut out = Vec::new();
    if path.extension().is_some() {
        out.push(path.clone());
    }
    for ext in exts.split(';').filter(|e| LAUNCHABLE.iter().any(|l| l.eq_ignore_ascii_case(e))) {
        let mut p = path.clone().into_os_string();
        p.push(ext.to_ascii_lowercase());
        out.push(p.into());
    }
    out
}

#[cfg(not(windows))]
pub fn executable_variants(path: PathBuf) -> Vec<PathBuf> {
    vec![path]
}

pub fn has_separator(s: &str) -> bool {
    s.contains('/') || (cfg!(windows) && s.contains('\\'))
}

pub fn exe_name(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}

pub const GIT_REPO_ENV: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Empty, not `false`: git before 2.36 runs a non-empty value as a hook. With fsmonitor on, each index read
/// starts a `git fsmonitor--daemon` that outlives the call inside the service, kept busy by the next scan.
const GIT_NO_FSMONITOR: [&str; 2] = ["-c", "core.fsmonitor="];

pub fn git() -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    for var in GIT_REPO_ENV {
        cmd.env_remove(var);
    }
    cmd.args(GIT_NO_FSMONITOR);
    cmd
}

#[cfg(target_os = "linux")]
pub fn process_exe(pid: u32) -> Option<PathBuf> {
    std::fs::canonicalize(format!("/proc/{pid}/exe")).ok()
}

#[cfg(target_os = "macos")]
pub fn process_exe(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let pid = i32::try_from(pid).ok()?;
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
    std::fs::canonicalize(std::ffi::OsStr::from_bytes(&buf[..n])).ok()
}

#[cfg(windows)]
pub fn process_exe(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        ok
    };
    (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn process_exe(_pid: u32) -> Option<PathBuf> {
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pid: u32,
    #[cfg(target_os = "linux")]
    start_time: u64,
    exe: PathBuf,
}

impl ProcessIdentity {
    pub fn capture(pid: u32) -> Option<Self> {
        #[cfg(target_os = "linux")]
        let start_time = {
            let stat = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
            parse_stat_start_time(&stat)?
        };
        let exe = process_exe(pid)?;
        Some(ProcessIdentity {
            pid,
            #[cfg(target_os = "linux")]
            start_time,
            exe,
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn exe(&self) -> &Path {
        &self.exe
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn holds_write_lock(&self, path: &Path) -> bool {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        let Ok(file) = std::fs::File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path) else {
            return false;
        };
        let mut lock: libc::flock = unsafe { std::mem::zeroed() };
        lock.l_type = libc::F_RDLCK as libc::c_short;
        let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) };
        rc == 0 && lock.l_type == libc::F_WRLCK as libc::c_short && u32::try_from(lock.l_pid) == Ok(self.pid)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn has_open_file(&self, path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let Ok(target) = path.metadata() else {
            return false;
        };
        let Ok(fds) = std::fs::read_dir(format!("/proc/{}/fd", self.pid)) else {
            return false;
        };
        target.is_file()
            && fds
                .flatten()
                .any(|fd| fd.path().metadata().is_ok_and(|m| m.dev() == target.dev() && m.ino() == target.ino()))
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn started_by(&self, recorded: jiff::Timestamp) -> bool {
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        let mut uptime: libc::timespec = unsafe { std::mem::zeroed() };
        if hz <= 0 || unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut uptime) } != 0 {
            return false;
        }
        let now = jiff::Timestamp::now();
        let boot_ns = now.as_nanosecond() - (i128::from(uptime.tv_sec) * 1_000_000_000 + i128::from(uptime.tv_nsec));
        recorded <= now && start_tick_elapsed(self.start_time, hz, recorded.as_nanosecond() - boot_ns)
    }
}

#[cfg(target_os = "linux")]
fn start_tick_elapsed(start: u64, hz: libc::c_long, recorded_ns: i128) -> bool {
    recorded_ns * i128::from(hz) >= (i128::from(start) + 1) * 1_000_000_000
}

#[cfg(target_os = "linux")]
fn parse_stat_start_time(stat: &[u8]) -> Option<u64> {
    let close = stat.iter().rposition(|&b| b == b')')?;
    let rest = std::str::from_utf8(stat.get(close + 1..)?).ok()?;
    let mut fields = rest.split_whitespace();
    if matches!(fields.next()?, "Z" | "X" | "x") {
        return None;
    }
    fields.nth(18)?.parse().ok()
}

#[cfg(target_os = "linux")]
pub fn process_env(pid: u32, name: &str) -> anyhow::Result<Option<String>> {
    let expected = ProcessIdentity::capture(pid).ok_or_else(|| anyhow::anyhow!("process {pid} is not running"))?;
    process_env_for(&expected, name)
}

#[cfg(target_os = "linux")]
pub fn process_env_for(expected: &ProcessIdentity, name: &str) -> anyhow::Result<Option<String>> {
    process_env_from(expected, name, |p| std::fs::read(p))
}

#[cfg(target_os = "linux")]
fn process_env_from<R: FnOnce(&Path) -> std::io::Result<Vec<u8>>>(
    expected: &ProcessIdentity,
    name: &str,
    read: R,
) -> anyhow::Result<Option<String>> {
    use anyhow::Context;
    let pid = expected.pid;
    let path = PathBuf::from(format!("/proc/{pid}/environ"));
    if ProcessIdentity::capture(pid).as_ref() != Some(expected) {
        anyhow::bail!("process {pid} is no longer the same running process");
    }
    let raw = read(&path).with_context(|| format!("could not read {}", path.display()))?;
    if ProcessIdentity::capture(pid).as_ref() != Some(expected) {
        anyhow::bail!("process {pid} exited while reading {}", path.display());
    }
    let prefix = format!("{name}=");
    Ok(raw
        .split(|b| *b == 0)
        .find_map(|kv| kv.strip_prefix(prefix.as_bytes()))
        .map(|v| String::from_utf8_lossy(v).into_owned()))
}

#[cfg(not(target_os = "linux"))]
pub fn process_env(_pid: u32, _name: &str) -> anyhow::Result<Option<String>> {
    anyhow::bail!("{BIN} cannot read another process's environment on this platform")
}

#[cfg(not(target_os = "linux"))]
pub fn process_env_for(_expected: &ProcessIdentity, _name: &str) -> anyhow::Result<Option<String>> {
    anyhow::bail!("{BIN} cannot read another process's environment on this platform")
}

#[cfg(unix)]
pub struct ProcessTree {
    pgid: i32,
}

#[cfg(unix)]
impl ProcessTree {
    pub fn prepare(cmd: &mut tokio::process::Command) {
        cmd.process_group(0);
    }

    pub fn prepare_std(cmd: &mut std::process::Command) {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    pub fn start(child: &tokio::process::Child) -> std::io::Result<ProcessTree> {
        Self::from_pid(child.id())
    }

    pub fn start_std(child: &std::process::Child) -> std::io::Result<ProcessTree> {
        Self::from_pid(Some(child.id()))
    }

    fn from_pid(pid: Option<u32>) -> std::io::Result<ProcessTree> {
        pid.and_then(|p| i32::try_from(p).ok())
            .filter(|p| *p > 1)
            .map(|pgid| ProcessTree { pgid })
            .ok_or_else(|| std::io::Error::other("the child has no process id"))
    }

    pub fn kill(&self) {
        unsafe {
            libc::killpg(self.pgid, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
pub struct ProcessTree {
    job: std::os::windows::io::OwnedHandle,
}

#[cfg(windows)]
impl ProcessTree {
    pub fn prepare(cmd: &mut tokio::process::Command) {
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
    }

    pub fn prepare_std(cmd: &mut std::process::Command) {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
    }

    pub fn start(child: &tokio::process::Child) -> std::io::Result<ProcessTree> {
        use std::io::Error;
        let process = child.raw_handle().ok_or_else(|| Error::other("the child has no process handle"))?;
        let pid = child.id().ok_or_else(|| Error::other("the child has no process id"))?;
        Self::from_raw(process, pid)
    }

    pub fn start_std(child: &std::process::Child) -> std::io::Result<ProcessTree> {
        use std::os::windows::io::AsRawHandle;
        Self::from_raw(child.as_raw_handle(), child.id())
    }

    fn from_raw(process: std::os::windows::io::RawHandle, pid: u32) -> std::io::Result<ProcessTree> {
        use std::io::Error;
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        unsafe {
            let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if raw.is_null() {
                return Err(Error::last_os_error());
            }
            let job = OwnedHandle::from_raw_handle(raw);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set == 0 || AssignProcessToJobObject(raw, process) == 0 {
                return Err(Error::last_os_error());
            }
            resume_threads(pid)?;
            Ok(ProcessTree { job })
        }
    }

    pub fn kill(&self) {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job.as_raw_handle(), 1);
        }
    }
}

#[cfg(windows)]
fn resume_threads(pid: u32) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut resumed = false;
        let mut more = Thread32First(snap, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    resumed |= ResumeThread(thread) != u32::MAX;
                    CloseHandle(thread);
                }
            }
            more = Thread32Next(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        if resumed { Ok(()) } else { Err(std::io::Error::other("could not resume the suspended child")) }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    fn dirs() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let (new, legacy) = (root.path().join("inspan"), root.path().join("t3-codemode"));
        (root, new, legacy)
    }

    fn put(dir: &Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), name).unwrap();
    }

    #[test]
    fn legacy_variables_map_to_inspan_names_the_user_has_not_set() {
        let vars =
            [("T3CM_PORT", "1"), ("T3CM_CONFIG", "old"), ("INSPAN_CONFIG", "new"), ("T3CMX", "2"), ("PATH", "p")]
                .map(|(k, v)| (k.into(), v.into()));
        assert_eq!(super::legacy_env_renames(vars), vec![("INSPAN_PORT".to_string(), "1".into())]);
    }

    #[test]
    fn an_absent_state_dir_takes_over_the_legacy_one() {
        let (_root, new, legacy) = dirs();
        put(&legacy, super::STORE_FILE);
        put(&legacy.join("logs"), "t3cm.log");
        assert!(super::take_over_state_dir(&new, &legacy).unwrap());
        assert!(!legacy.exists());
        assert_eq!(std::fs::read_to_string(new.join(super::STORE_FILE)).unwrap(), super::STORE_FILE);
        assert!(new.join("logs").join("t3cm.log").is_file());
        assert_eq!(super::pick_state_dir(new.clone(), legacy), new);
    }

    #[test]
    fn an_empty_state_dir_takes_over_the_legacy_one() {
        let (_root, new, legacy) = dirs();
        std::fs::create_dir_all(&new).unwrap();
        put(&legacy, super::STORE_FILE);
        assert!(super::take_over_state_dir(&new, &legacy).unwrap());
        assert!(new.join(super::STORE_FILE).is_file());
    }

    #[test]
    fn a_state_dir_in_use_keeps_both() {
        let (_root, new, legacy) = dirs();
        put(&new, super::STORE_FILE);
        put(&legacy, super::STORE_FILE);
        assert!(!super::take_over_state_dir(&new, &legacy).unwrap());
        assert!(legacy.join(super::STORE_FILE).is_file());
        assert_eq!(super::pick_state_dir(new.clone(), legacy), new);
    }

    #[test]
    fn no_legacy_state_moves_nothing() {
        let (_root, new, legacy) = dirs();
        assert!(!super::take_over_state_dir(&new, &legacy).unwrap());
        std::fs::create_dir_all(&legacy).unwrap();
        assert!(!super::take_over_state_dir(&new, &legacy).unwrap());
        assert!(!new.exists());
        assert_eq!(super::pick_state_dir(new.clone(), legacy), new);
    }

    #[test]
    fn a_legacy_store_is_used_until_it_moves() {
        let (_root, new, legacy) = dirs();
        put(&new, "update-check.json");
        put(&legacy, super::STORE_FILE);
        assert!(!super::take_over_state_dir(&new, &legacy).unwrap());
        assert_eq!(super::pick_state_dir(new, legacy.clone()), legacy);
    }

    #[test]
    fn git_repo_env_covers_every_local_env_var_git_names() {
        let Ok(out) = super::git().args(["rev-parse", "--local-env-vars"]).output() else {
            return;
        };
        let missing: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|v| !v.is_empty() && !super::GIT_REPO_ENV.contains(v))
            .map(str::to_string)
            .collect();
        assert!(missing.is_empty(), "add to GIT_REPO_ENV: {missing:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn process_env_reads_live_process_and_rejects_exited_process() {
        use std::io::{BufRead, Read};
        struct Guard(std::process::Child);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut child = Guard(
            std::process::Command::new("/bin/bash")
                .args(["-c", "printf 'ready\\n'; read -r _"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .env_clear()
                .env("INSPAN_TEST_ENV", "from-child")
                .spawn()
                .unwrap(),
        );
        let mut ready = String::new();
        std::io::BufReader::new(child.0.stdout.take().unwrap()).read_line(&mut ready).unwrap();
        assert_eq!(ready, "ready\n");
        let pid = child.0.id();
        let identity = super::ProcessIdentity::capture(pid).expect("live child identity");
        assert_eq!(super::process_env(pid, "INSPAN_TEST_ENV").unwrap().as_deref(), Some("from-child"));
        assert_eq!(super::process_env(pid, "INSPAN_TEST_UNSET").unwrap(), None);

        let mut reused = identity.clone();
        reused.start_time = reused.start_time.wrapping_add(1);
        let err = super::process_env_for(&reused, "INSPAN_TEST_ENV").unwrap_err();
        assert!(err.to_string().contains("no longer the same"), "{err:#}");

        // Open /proc/<pid>/environ while live, let the child exit before reading:
        // Linux yields an empty read on the open fd, which must error rather than
        // look like an unset variable.
        let mut stdin = child.0.stdin.take();
        let err = super::process_env_from(&identity, "INSPAN_TEST_ENV", |path| {
            let mut file = std::fs::File::open(path)?;
            drop(stdin.take());
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
                let ret =
                    unsafe { libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT | libc::WNOHANG) };
                if ret == 0 && unsafe { info.si_pid() } == pid as libc::pid_t {
                    break;
                }
                if ret != 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() != std::io::ErrorKind::Interrupted {
                        return Err(err);
                    }
                }
                assert!(std::time::Instant::now() < deadline, "child {pid} did not exit");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let mut buf = Vec::new();
            file.read_to_end(&mut buf)?;
            assert!(buf.is_empty());
            Ok(buf)
        })
        .unwrap_err();
        assert!(err.to_string().contains("exited while reading"), "{err:#}");

        let err = super::process_env(pid, "INSPAN_TEST_ENV").unwrap_err();
        assert!(err.to_string().contains("not running"), "{err:#}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn runtime_must_follow_the_entire_process_start_tick() {
        assert!(!super::start_tick_elapsed(123, 100, 1_229_999_999));
        assert!(!super::start_tick_elapsed(123, 100, 1_239_999_999));
        assert!(super::start_tick_elapsed(123, 100, 1_240_000_000));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parse_stat_start_time_handles_non_utf8_comm_and_rejects_exited_states() {
        let mut live = b"42 (t3) ".to_vec();
        live.extend_from_slice(&[0xff, 0xfe]);
        live.extend_from_slice(b") S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 987654 20\n");
        assert_eq!(super::parse_stat_start_time(&live), Some(987654));

        let zombie = b"42 (t3) Z 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 987654 20\n";
        assert_eq!(super::parse_stat_start_time(zombie), None);
    }
}
