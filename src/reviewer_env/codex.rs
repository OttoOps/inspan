use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use toml::{Table, Value as Toml};

const CODEX_HOME: &str = "CODEX_HOME";
const LAUNCH_ARGS_ENV: &str = "T3CODE_CODEX_LAUNCH_ARGS";
const POLICY: &str = "shell_environment_policy";
const LOGIN_SHELL: &str = "allow_login_shell";
const DEFAULT_EXCLUDES: &[&str] = &["*KEY*", "*SECRET*", "*TOKEN*"];
#[cfg(not(windows))]
const CORE: &[&str] =
    &["PATH", "SHELL", "TMPDIR", "TEMP", "TMP", "HOME", "LANG", "LC_ALL", "LC_CTYPE", "LOGNAME", "USER"];
#[cfg(windows)]
const CORE: &[&str] = &[
    "PATH",
    "PATHEXT",
    "SHELL",
    "COMSPEC",
    "SYSTEMROOT",
    "WINDIR",
    "SYSTEMDRIVE",
    "USERNAME",
    "USERDOMAIN",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "PROGRAMDATA",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
    "TMPDIR",
    "POWERSHELL",
    "PWSH",
];

/// What inspan knows of the machine a reviewer starts on: Codex's system
/// folder, the environment of the process that starts the agent (the T3
/// server, or inspan itself for `reviewer-env -- <command>`), and the shells
/// whose startup files inspan checks. `Err` says why that environment cannot
/// be read; a variable it would supply then makes the instance unjudgeable.
/// `startup` lists files each shell check runs first, as a system startup
/// file would. `windows` says Codex runs on Windows, where inspan accepts no
/// Codex reviewer. `claude_managed_dir` is the folder Claude Code reads its
/// managed settings from.
#[derive(Clone, Debug)]
pub struct CodexHost {
    pub windows: bool,
    pub system_dir: Option<PathBuf>,
    pub server_env: Result<BTreeMap<String, String>, String>,
    pub shells: Vec<PathBuf>,
    pub startup: Vec<PathBuf>,
    pub cmd: Option<PathBuf>,
    pub claude_managed_dir: Option<PathBuf>,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Default for CodexHost {
    fn default() -> CodexHost {
        CodexHost {
            windows: cfg!(windows),
            system_dir: None,
            server_env: Ok(BTreeMap::from([("HOME".into(), "/nonexistent".into())])),
            shells: Vec::new(),
            startup: Vec::new(),
            cmd: None,
            claude_managed_dir: None,
            cancel: Default::default(),
        }
    }
}

const SERVER_VARIABLES: &[&str] = &[
    CODEX_HOME,
    LAUNCH_ARGS_ENV,
    "HOME",
    "SHELL",
    "CLAUDE_CODE_SHELL",
    GIT_BASH_PATH,
    "PATH",
    "USERPROFILE",
    super::claude::CONFIG_DIR,
    super::claude::PLUGIN_DIRS,
];
pub const GIT_BASH_PATH: &str = "CLAUDE_CODE_GIT_BASH_PATH";
#[cfg(windows)]
pub const SHELL_VARIABLES: &[&str] = &["SHELL", "CLAUDE_CODE_SHELL", GIT_BASH_PATH];
#[cfg(not(windows))]
pub const SHELL_VARIABLES: &[&str] = &["SHELL", "CLAUDE_CODE_SHELL"];
const GIT_BASH: &[&str] = &[r"C:\Program Files\Git\bin\bash.exe", r"C:\Program Files (x86)\Git\bin\bash.exe"];

impl CodexHost {
    pub fn production() -> CodexHost {
        let server_env = match crate::t3_http::t3_server_pid() {
            None => Err("inspan found no running T3 Code server".to_string()),
            Some(pid) => SERVER_VARIABLES
                .iter()
                .filter_map(|name| {
                    crate::platform::process_env(pid, name).map(|v| v.map(|v| (name.to_string(), v))).transpose()
                })
                .collect::<anyhow::Result<_>>()
                .map_err(|e| format!("{e:#}")),
        };
        CodexHost {
            system_dir: Some(system_dir()),
            server_env,
            shells: installed_shells(),
            cmd: installed_cmd(),
            claude_managed_dir: Some(super::claude::managed_dir()),
            ..CodexHost::default()
        }
    }

    pub fn local() -> CodexHost {
        let server_env =
            SERVER_VARIABLES.iter().filter_map(|n| std::env::var(n).ok().map(|v| (n.to_string(), v))).collect();
        CodexHost {
            system_dir: Some(system_dir()),
            server_env: Ok(server_env),
            shells: installed_shells(),
            cmd: installed_cmd(),
            claude_managed_dir: Some(super::claude::managed_dir()),
            ..CodexHost::default()
        }
    }
}

const SHELL_DIRS: &[&str] = &["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"];

fn candidates(name: &str) -> impl Iterator<Item = PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .collect::<Vec<_>>()
        .into_iter()
        .chain(SHELL_DIRS.iter().map(PathBuf::from))
        .map(move |d| d.join(exe(name)))
        .filter(|p| p.is_absolute() && is_executable(p))
}

pub fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

#[cfg(unix)]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

pub fn is_shell_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let name = if cfg!(windows) { lower.as_str() } else { name };
    let (name, shells): (&str, &[&str]) = match name.rsplit_once('.') {
        Some((stem, "exe")) if cfg!(windows) => (stem, &["zsh", "bash", "sh"]),
        _ if cfg!(windows) => (name, &["zsh", "bash", "sh"]),
        _ => (name, &["zsh", "bash"]),
    };
    shells.iter().any(|s| {
        name.strip_prefix(s).is_some_and(|rest| {
            let version = rest.strip_prefix('-').unwrap_or(rest);
            rest.is_empty()
                || (version.starts_with(|c: char| c.is_ascii_digit())
                    && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
        })
    })
}

pub fn shells_on(path: &std::ffi::OsStr) -> Vec<PathBuf> {
    let dirs = std::env::split_paths(path).filter(|d| d.is_absolute());
    if cfg!(windows) {
        return dirs.filter_map(|d| git_bash_beside(&d.join(exe("git")))).collect();
    }
    dirs.flat_map(|d| ["zsh", "bash"].map(|s| d.join(s))).filter(|p| is_executable(p)).collect()
}

fn git_bash_beside(git: &Path) -> Option<PathBuf> {
    let bash = lexical(&git.join("..").join("..").join("bin").join(exe("bash")));
    (is_executable(git) && is_executable(&bash)).then_some(bash)
}

pub fn installed_cmd() -> Option<PathBuf> {
    let root = std::env::var_os("SYSTEMROOT").filter(|_| cfg!(windows))?;
    Some(Path::new(&root).join("System32").join("cmd.exe")).filter(|p| is_executable(p))
}

pub fn claude_git_bash(value: &str) -> bool {
    let path = Path::new(value);
    let name = path.file_name().and_then(|f| f.to_str()).map(str::to_ascii_lowercase);
    name.is_some_and(|n| ["bash.exe", "sh.exe", "bash", "sh"].contains(&n.as_str()))
        && path.is_absolute()
        && path.is_file()
}

pub fn env_program(shell: &Path) -> Option<PathBuf> {
    let git_bash = shell.parent().filter(|_| cfg!(windows));
    let beside = git_bash.into_iter().flat_map(|d| [d.to_path_buf(), lexical(&d.join("..").join("usr").join("bin"))]);
    beside.map(|d| d.join(exe("env"))).filter(|p| is_executable(p)).chain(find_program("env")).next()
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    candidates(name).next()
}

pub fn installed_shells() -> Vec<PathBuf> {
    if cfg!(windows) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let fixed = GIT_BASH.iter().map(PathBuf::from).filter(|p| is_executable(p));
        return with_shells(fixed.chain(shells_on(&path)).collect(), Vec::new());
    }
    let found = ["zsh", "bash"].into_iter().flat_map(candidates).collect();
    with_shells(found, account_shell().as_ref().into_iter().collect())
}

pub fn with_shells(shells: Vec<PathBuf>, extra: Vec<&String>) -> Vec<PathBuf> {
    let named = extra.into_iter().map(PathBuf::from).filter(|p| {
        p.is_absolute() && is_executable(p) && p.file_name().and_then(|f| f.to_str()).is_some_and(is_shell_name)
    });
    let mut seen = std::collections::BTreeSet::new();
    shells
        .into_iter()
        .chain(named)
        .filter(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())))
        .collect()
}

#[cfg(unix)]
fn account_shell() -> Option<String> {
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe { libc::getpwuid_r(libc::getuid(), &mut pwd, buf.as_mut_ptr(), buf.len(), &mut found) };
    if rc != 0 || found.is_null() || pwd.pw_shell.is_null() {
        return None;
    }
    let shell = unsafe { std::ffi::CStr::from_ptr(pwd.pw_shell) };
    shell.to_str().ok().map(String::from)
}

#[cfg(not(unix))]
fn account_shell() -> Option<String> {
    None
}

#[cfg(windows)]
fn system_dir() -> PathBuf {
    let data = std::env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
    data.join("OpenAI").join("Codex")
}

#[cfg(not(windows))]
fn system_dir() -> PathBuf {
    PathBuf::from("/etc/codex")
}

struct Launch<'a> {
    config: &'a Value,
    environment: &'a Value,
    host: &'a CodexHost,
    managed: bool,
}

impl Launch<'_> {
    fn instance_var(&self, name: &str) -> Result<Option<Option<String>>, String> {
        let entries = self.environment.as_array().map(Vec::as_slice).unwrap_or_default();
        match entries.iter().rev().find(|e| e["name"].as_str().is_some_and(|n| same_name(n, name))) {
            None => Ok(None),
            Some(e) => match e["value"].as_str() {
                Some(v) => Ok(Some(Some(v.to_string()))),
                None => Err(format!("its {name} is a secret inspan cannot read")),
            },
        }
    }

    fn server_var(&self, name: &str) -> Result<Option<String>, String> {
        if self.managed && name == LAUNCH_ARGS_ENV {
            return Ok(None);
        }
        match &self.host.server_env {
            Ok(env) => Ok(env.get(name).cloned()),
            Err(why) => Err(format!(
                "{why}, so inspan cannot tell whether the T3 server's {name} changes this instance; set {name} in the instance's environment"
            )),
        }
    }

    fn var(&self, name: &str) -> Result<Option<String>, String> {
        match self.instance_var(name)? {
            Some(value) => Ok(value),
            None => self.server_var(name),
        }
    }

    fn setting(&self, key: &str) -> Option<&str> {
        self.config[key].as_str().map(str::trim).filter(|s| !s.is_empty())
    }

    fn launch_args(&self) -> Result<String, String> {
        let over = self.var(LAUNCH_ARGS_ENV)?.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        Ok(over.unwrap_or_else(|| self.setting("launchArgs").unwrap_or_default().to_string()))
    }

    fn expand(&self, path: &str) -> Result<PathBuf, String> {
        let home = || {
            self.server_var("HOME")?
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| format!("inspan cannot find the home folder {path} names"))
        };
        let out = match path {
            "~" => home()?,
            p if p.starts_with("~/") || p.starts_with("~\\") => home()?.join(&p[2..]),
            p => PathBuf::from(p),
        };
        if out.is_absolute() {
            Ok(lexical(&out))
        } else {
            Err(format!("its Codex home {path} is not an absolute path"))
        }
    }

    fn homes(&self) -> Result<Vec<PathBuf>, String> {
        let shadow = self.setting("shadowHomePath");
        let shared = match (self.setting("homePath"), shadow) {
            (Some(p), _) => Some(self.expand(p)?),
            (None, Some(_)) => Some(self.expand("~/.codex")?),
            (None, None) => match self.var(CODEX_HOME)?.filter(|h| !h.is_empty()) {
                Some(p) if Path::new(&p).is_absolute() => Some(PathBuf::from(p)),
                Some(p) => return Err(format!("its {CODEX_HOME} {p:?} is not an absolute path")),
                None if cfg!(windows) => {
                    return Err(format!(
                        "it sets no {CODEX_HOME}, and inspan cannot read the Windows profile Codex falls back to"
                    ));
                }
                None => match self.var("HOME")?.filter(|h| !h.is_empty()) {
                    Some(h) if Path::new(&h).is_absolute() => Some(lexical(&Path::new(&h).join(".codex"))),
                    Some(h) => return Err(format!("its HOME {h:?} is not an absolute path")),
                    None => return Err(format!("neither {CODEX_HOME} nor HOME names its Codex home")),
                },
            },
        };
        let mut homes = Vec::new();
        if let Some(shadow) = shadow {
            homes.push(self.expand(shadow)?);
        }
        homes.extend(shared);
        Ok(homes)
    }
}

pub(super) fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The environment a Codex shell command gets (`inherited`), the part of it
/// the launch arguments' `set` pins after their `include_only` (`pinned`),
/// the part every layer's merged `set` pins (`file_pinned`), and whether a
/// command may run in a login shell (`login`). Codex replays a login shell's
/// exports over inherited values, and only `set` entries win after that. A
/// trusted project's `.codex/config.toml` ranks between the config files and
/// the launch arguments, and inspan does not read it, so only `pinned` holds.
pub struct Shell {
    pub inherited: Value,
    pub pinned: Value,
    pub file_pinned: Value,
    pub login: bool,
}

impl Shell {
    pub fn login_refusal(&self) -> Option<String> {
        self.login.then(|| format!(
            "its Codex launch arguments do not set `-c {LOGIN_SHELL}=false`, so a command can run in a login shell, whose startup files run after Codex sets the environment; a config file is not enough, since a trusted project's config overrides it"
        ))
    }
}

pub fn shell_environment(
    config: &Value,
    environment: &Value,
    managed: bool,
    host: &CodexHost,
) -> Result<Shell, String> {
    if config["setupMode"] == json!("managed") {
        return Err(format!("T3 manages its Codex home, so inspan cannot read the {POLICY} its shell commands get"));
    }
    refuse_windows(host)?;
    let launch = Launch { config, environment, host, managed };
    judge_layers(&launch.homes()?, &tokenize(&launch.launch_args()?), environment, host)
}

pub fn command_shell_environment(args: &[String], environment: &Value, host: &CodexHost) -> Result<Shell, String> {
    refuse_windows(host)?;
    let launch = Launch { config: &Value::Null, environment, host, managed: false };
    judge_layers(&launch.homes()?, args, environment, host)
}

fn refuse_windows(host: &CodexHost) -> Result<(), String> {
    if !host.windows {
        return Ok(());
    }
    Err(format!(
        "Codex runs on Windows, where it merges {POLICY} `set` keys case-sensitively and applies them in no fixed order, so a trusted project's .codex/config.toml can undo a reviewer pin by spelling it in another case, such as gh_token; inspan accepts no Codex reviewer on Windows"
    ))
}

fn judge_layers(homes: &[PathBuf], tokens: &[String], environment: &Value, host: &CodexHost) -> Result<Shell, String> {
    let Args { overrides, profile, ignore_user_config } = parse_args(tokens);
    let homes = if ignore_user_config { &[][..] } else { homes };
    if let Some(dir) = &host.system_dir {
        for name in ["requirements.toml", "managed_config.toml"] {
            let path = dir.join(name);
            if let Some(key) = read(&path)?.and_then(|t| [POLICY, LOGIN_SHELL].into_iter().find(|k| t.contains_key(*k)))
            {
                return Err(format!("{} sets {key}, which inspan does not judge", path.display()));
            }
        }
    }
    let mut merged = Toml::Table(Table::new());
    let mut layers: Vec<PathBuf> = host.system_dir.iter().map(|d| d.join("config.toml")).collect();
    layers.extend(find(homes, "config.toml"));
    if let Some(profile) = profile {
        layers.extend(find(homes, &format!("{profile}.config.toml")));
    }
    for path in layers {
        if let Some(table) = read(&path)? {
            merge(&mut merged, Toml::Table(table), &mut Vec::new());
        }
    }
    let login = overrides.get(LOGIN_SHELL).and_then(Toml::as_bool) != Some(false);
    let launch = overrides.get(POLICY).filter(|p| p.get("include_only").is_some());
    let pinned = match launch {
        Some(launch) => ShellPolicy::parse(Some(launch))?.apply(&json!([])),
        None => json!([]),
    };
    merge(&mut merged, overrides, &mut Vec::new());
    let policy = ShellPolicy::parse(merged.get(POLICY))?;
    Ok(Shell { inherited: policy.apply(environment), pinned, file_pinned: policy.apply(&json!([])), login })
}

fn find(homes: &[PathBuf], name: &str) -> Option<PathBuf> {
    homes.iter().map(|h| h.join(name)).find(|p| p.exists())
}

fn read(path: &Path) -> Result<Option<Table>, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("inspan cannot read {} ({e})", path.display())),
        Ok(text) => {
            text.parse::<Table>().map(Some).map_err(|e| format!("{} is not TOML ({})", path.display(), e.message()))
        }
    }
}

pub(super) fn tokenize(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut quoted = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match quote {
            Some(q) if c == q => quote = None,
            Some('"') if c == '\\' && next.is_some_and(|n| matches!(n, '"' | '\\' | '$' | '`')) => {
                current.extend(next);
                i += 1;
            }
            Some(_) => current.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                quoted = true;
            }
            None if c.is_whitespace() => {
                if !current.is_empty() || quoted {
                    tokens.push(std::mem::take(&mut current));
                    quoted = false;
                }
            }
            None if c == '\\' && next.is_some_and(|n| n.is_whitespace() || n == '\'' || n == '"') => {
                current.extend(next);
                i += 1;
            }
            None => current.push(c),
        }
        i += 1;
    }
    if !current.is_empty() || quoted {
        tokens.push(current);
    }
    tokens
}

struct Args {
    overrides: Toml,
    profile: Option<String>,
    ignore_user_config: bool,
}

fn parse_args(tokens: &[String]) -> Args {
    let mut layer = Toml::Table(Table::new());
    let mut profile = None;
    let mut ignore_user_config = false;
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].as_str();
        if t == "--" {
            break;
        }
        let value = |long: &str, short: &str| -> Option<(Option<String>, usize)> {
            if t == long || t == short {
                return Some((tokens.get(i + 1).cloned(), 2));
            }
            let attached = t
                .strip_prefix(&format!("{long}="))
                .or_else(|| t.strip_prefix(short).map(|r| r.strip_prefix('=').unwrap_or(r)));
            attached.map(|v| (Some(v.to_string()), 1))
        };
        if let Some((v, step)) = value("--config", "-c") {
            if let Some((key, raw)) = v.as_deref().and_then(|v| v.split_once('=')) {
                let key = key.trim();
                if !key.is_empty() {
                    set_path(&mut layer, key, parse_value(raw.trim()));
                }
            }
            i += step;
        } else if let Some((v, step)) = value("--profile", "-p") {
            profile = v.filter(|p| !p.is_empty());
            i += step;
        } else if t == "--ignore-user-config" {
            ignore_user_config = true;
            i += 1;
        } else {
            i += 1;
        }
    }
    Args { overrides: layer, profile, ignore_user_config }
}

fn parse_value(raw: &str) -> Toml {
    format!("_x_ = {raw}")
        .parse::<Table>()
        .ok()
        .and_then(|mut t| t.remove("_x_"))
        .unwrap_or_else(|| Toml::String(raw.trim().trim_matches(|c| c == '"' || c == '\'').to_string()))
}

fn set_path(root: &mut Toml, path: &str, value: Toml) {
    let segments: Vec<&str> = path.split('.').collect();
    let mut current = root;
    for (n, segment) in segments.iter().enumerate() {
        if !current.is_table() {
            *current = Toml::Table(Table::new());
        }
        let Toml::Table(table) = current else { unreachable!() };
        if n + 1 == segments.len() {
            table.insert(segment.to_string(), value);
            return;
        }
        current = table.entry(segment.to_string()).or_insert_with(|| Toml::Table(Table::new()));
    }
}

fn merge(base: &mut Toml, overlay: Toml, path: &mut Vec<String>) {
    if path.len() == 1
        && path[0] == POLICY
        && let (Toml::Table(base), Toml::Table(overlay)) = (&mut *base, &overlay)
    {
        if overlay.contains_key("filters") {
            base.remove("exclude");
            base.remove("include_only");
        } else if overlay.contains_key("exclude") || overlay.contains_key("include_only") {
            base.remove("filters");
        }
    }
    let filters = path.len() == 2 && path[0] == POLICY && path[1] == "filters";
    match (base, overlay) {
        (Toml::Table(base), Toml::Table(overlay)) => {
            for (key, value) in overlay {
                let key = if filters { key.to_lowercase() } else { key };
                match base.get_mut(&key) {
                    Some(existing) if existing.is_table() && value.is_table() => {
                        path.push(key);
                        merge(existing, value, path);
                        path.pop();
                    }
                    _ => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, overlay) => *base = overlay,
    }
}

enum Inherit {
    All,
    Core,
    None,
}

struct ShellPolicy {
    inherit: Inherit,
    ignore_default_excludes: bool,
    exclude: Vec<String>,
    set: Vec<(String, String)>,
    include_only: Vec<String>,
}

impl ShellPolicy {
    fn parse(value: Option<&Toml>) -> Result<ShellPolicy, String> {
        let empty = Table::new();
        let table = match value {
            None => &empty,
            Some(Toml::Table(t)) => t,
            Some(_) => return Err(format!("its Codex config's {POLICY} is not a table")),
        };
        let bad = |field: &str| format!("its Codex config's {POLICY}.{field} is not one Codex reads");
        let inherit = match table.get("inherit").map(|v| v.as_str()) {
            None | Some(Some("all")) => Inherit::All,
            Some(Some("core")) => Inherit::Core,
            Some(Some("none")) => Inherit::None,
            Some(_) => return Err(bad("inherit")),
        };
        let ignore_default_excludes = match table.get("ignore_default_excludes") {
            None => true,
            Some(v) => v.as_bool().ok_or_else(|| bad("ignore_default_excludes"))?,
        };
        let patterns = |field: &str| -> Result<Vec<String>, String> {
            match table.get(field) {
                None => Ok(Vec::new()),
                Some(Toml::Array(items)) => {
                    items.iter().map(|v| v.as_str().map(String::from).ok_or_else(|| bad(field))).collect()
                }
                Some(_) => Err(bad(field)),
            }
        };
        let (mut exclude, mut include_only) = (patterns("exclude")?, patterns("include_only")?);
        if let Some(filters) = table.get("filters") {
            if table.contains_key("exclude") || table.contains_key("include_only") {
                return Err(format!("its Codex config mixes {POLICY}.filters with exclude or include_only"));
            }
            for (pattern, action) in filters.as_table().ok_or_else(|| bad("filters"))? {
                match action.as_str() {
                    Some("include") => include_only.push(pattern.clone()),
                    Some("exclude") => exclude.push(pattern.clone()),
                    _ => return Err(bad("filters")),
                }
            }
        }
        let set = match table.get("set") {
            None => Vec::new(),
            Some(Toml::Table(t)) => t
                .iter()
                .map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())).ok_or_else(|| bad("set")))
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(bad("set")),
        };
        Ok(ShellPolicy { inherit, ignore_default_excludes, exclude, set, include_only })
    }

    fn apply(&self, environment: &Value) -> Value {
        let name = |e: &Value| e["name"].as_str().unwrap_or_default().to_string();
        let any = |n: &str, patterns: &[&str]| patterns.iter().any(|p| wildmatch(p, n));
        let exclude: Vec<&str> = self.exclude.iter().map(String::as_str).collect();
        let include_only: Vec<&str> = self.include_only.iter().map(String::as_str).collect();
        let mut out: Vec<Value> = environment
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| match self.inherit {
                Inherit::All => true,
                Inherit::None => false,
                Inherit::Core => CORE.iter().any(|c| c.eq_ignore_ascii_case(&name(e))),
            })
            .cloned()
            .collect();
        if !self.ignore_default_excludes {
            out.retain(|e| !any(&name(e), DEFAULT_EXCLUDES));
        }
        out.retain(|e| !any(&name(e), &exclude));
        for (key, value) in &self.set {
            out.retain(|e| !same_name(&name(e), key));
            out.push(json!({"name": key, "value": value}));
        }
        if !include_only.is_empty() {
            out.retain(|e| any(&name(e), &include_only));
        }
        Value::Array(out)
    }
}

pub(super) fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b }
}

fn wildmatch(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let n: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

pub fn overrides(variables: &[(String, String)]) -> [String; 3] {
    let table: Table = variables.iter().map(|(k, v)| (k.clone(), Toml::String(v.clone()))).collect();
    [
        format!("{POLICY}.set={}", Toml::Table(table)),
        format!("{POLICY}.include_only=[]"),
        format!("{LOGIN_SHELL}=false"),
    ]
}

pub fn launch_arg(variables: &[(String, String)]) -> String {
    let quote = |o: &str| {
        if o.contains('\'') {
            let escaped: String = o
                .chars()
                .flat_map(|c| if matches!(c, '"' | '\\' | '$' | '`') { vec!['\\', c] } else { vec![c] })
                .collect();
            format!("\"{escaped}\"")
        } else {
            format!("'{o}'")
        }
    };
    overrides(variables).iter().map(|o| format!("-c {}", quote(o))).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_like_codex() {
        assert!(wildmatch("*TOKEN*", "gh_token"));
        assert!(wildmatch("GH_?ONFIG_DIR", "GH_CONFIG_DIR"));
        assert!(!wildmatch("GH_*", "GIT_CONFIG_GLOBAL"));
        assert!(wildmatch("*", ""));
    }

    #[test]
    fn launch_args_split_like_t3() {
        let args = r#"-c 'a.b="x y"' --profile=rev -c"k=v" "-p" two\ words"#;
        assert_eq!(tokenize(args), ["-c", r#"a.b="x y""#, "--profile=rev", "-ck=v", "-p", "two words"]);
        let Args { overrides, profile, ignore_user_config } = parse_args(&tokenize(args));
        assert_eq!(profile.as_deref(), Some("two words"));
        assert_eq!(overrides["a"]["b"].as_str(), Some("x y"));
        assert_eq!(overrides["k"].as_str(), Some("v"));
        assert!(!ignore_user_config);
        assert!(parse_args(&tokenize("exec --ignore-user-config")).ignore_user_config);
    }

    #[test]
    fn git_bash_is_the_bash_two_folders_up_from_git_as_claude_code_finds_it() {
        let root = tempfile::tempdir().unwrap();
        let git = root.path().join("Git");
        for (dir, name) in [("cmd", "git"), ("mingw64/bin", "git"), ("bin", "bash")] {
            let file = git.join(dir).join(exe(name));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "").unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        let bash = git.join("bin").join(exe("bash"));
        assert_eq!(git_bash_beside(&git.join("cmd").join(exe("git"))), Some(bash.clone()));
        assert_eq!(git_bash_beside(&git.join("mingw64").join("bin").join(exe("git"))), None);
        assert_eq!(git_bash_beside(&git.join("bin").join(exe("git"))), None, "no git there");
        std::fs::remove_file(&bash).unwrap();
        assert_eq!(git_bash_beside(&git.join("cmd").join(exe("git"))), None, "no bash beside it");
    }

    #[test]
    fn the_printed_launch_arg_reads_back_as_the_variables() {
        let vars = vec![("GH_TOKEN".to_string(), String::new()), ("GH_CONFIG_DIR".into(), "/s/it's \"gh\"".into())];
        let layer = parse_args(&tokenize(&launch_arg(&vars))).overrides;
        assert_eq!(layer[POLICY]["set"]["GH_TOKEN"].as_str(), Some(""));
        assert_eq!(layer[POLICY]["set"]["GH_CONFIG_DIR"].as_str(), Some("/s/it's \"gh\""));
    }
}
