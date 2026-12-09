use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::github_app::REVIEWER_ENV;

mod codex;
pub use codex::{CodexHost, installed_shells};

pub const DIR: &str = "reviewer";
const GH_DIR: &str = "gh";
const GITCONFIG: &str = "gitconfig";
const GITCONFIG_TEXT: &str = "[credential]\n\thelper =\n";
const ZDOTDIR_DIR: &str = "zdotdir";
const ZSH_STARTUP: &[&str] = &[".zshenv", ".zprofile", ".zshrc", ".zlogin", ".zlogout"];
pub const BLANKED: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_VALUE_0",
    "GIT_CONFIG_VALUE_1",
    "BASH_ENV",
    "ENV",
    "CLAUDE_ENV_FILE",
];
const FIXED: &[(&str, &str)] = &[
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_CONFIG_COUNT", "2"),
    ("GIT_CONFIG_KEY_0", "credential.helper"),
    ("GIT_CONFIG_KEY_1", "core.askPass"),
    (REVIEWER_ENV, "1"),
    (SHLVL, "1"),
];
const SHLVL: &str = "SHLVL";
const GH_CONFIG_DIR: &str = "GH_CONFIG_DIR";
const GIT_CONFIG_GLOBAL: &str = "GIT_CONFIG_GLOBAL";
const ZDOTDIR: &str = "ZDOTDIR";

fn reviewer_dir(state_dir: &Path) -> PathBuf {
    std::path::absolute(state_dir).unwrap_or_else(|_| state_dir.to_path_buf()).join(DIR)
}

pub fn gh_config_dir(state_dir: &Path) -> PathBuf {
    reviewer_dir(state_dir).join(GH_DIR)
}

pub fn git_config_global(state_dir: &Path) -> PathBuf {
    reviewer_dir(state_dir).join(GITCONFIG)
}

pub fn zdotdir(state_dir: &Path) -> PathBuf {
    reviewer_dir(state_dir).join(ZDOTDIR_DIR)
}

pub fn variables(state_dir: &Path) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = BLANKED.iter().map(|n| (n.to_string(), String::new())).collect();
    vars.push((GH_CONFIG_DIR.into(), gh_config_dir(state_dir).to_string_lossy().into_owned()));
    vars.push((GIT_CONFIG_GLOBAL.into(), git_config_global(state_dir).to_string_lossy().into_owned()));
    vars.push((ZDOTDIR.into(), zdotdir(state_dir).to_string_lossy().into_owned()));
    vars.extend(FIXED.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    vars
}

pub fn t3_environment(state_dir: &Path) -> Value {
    json!(
        variables(state_dir).into_iter().map(|(name, value)| json!({"name": name, "value": value})).collect::<Vec<_>>()
    )
}

pub fn prepare(state_dir: &Path) -> Result<()> {
    let dir = reviewer_dir(state_dir);
    let gh = gh_config_dir(state_dir);
    let zdot = zdotdir(state_dir);
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    for d in [dir.as_path(), gh.as_path(), zdot.as_path()] {
        match std::fs::create_dir(d) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(e).with_context(|| format!("creating {}", d.display()));
            }
            _ => {}
        }
        let meta = std::fs::symlink_metadata(d).with_context(|| format!("reading {}", d.display()))?;
        if !meta.is_dir() {
            anyhow::bail!("{} is not a plain directory; remove it so inspan can create one", d.display());
        }
    }
    restrict(&[&dir, &gh, &zdot])?;
    if holds_gh_login(&gh) {
        anyhow::bail!("{} holds a gh login (hosts.yml); remove it so review threads have none", gh.display());
    }
    if let Some(file) = zsh_startup_in(&zdot) {
        anyhow::bail!("{} holds {file}; remove it so review threads' zsh runs no startup file", zdot.display());
    }
    let git = git_config_global(state_dir);
    let tmp = dir.join(format!(".{GITCONFIG}.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, GITCONFIG_TEXT.as_bytes()))
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &git).with_context(|| format!("writing {}", git.display()))?;
    Ok(())
}

#[cfg(unix)]
fn restrict(dirs: &[&Path]) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for d in dirs {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("restricting {}", d.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_dirs: &[&Path]) -> Result<()> {
    Ok(())
}

fn holds_gh_login(dir: &Path) -> bool {
    dir.join("hosts.yml").exists()
}

fn zsh_startup_in(dir: &Path) -> Option<String> {
    ZSH_STARTUP
        .iter()
        .flat_map(|f| [f.to_string(), format!("{f}.zwc")])
        .find(|f| std::fs::symlink_metadata(dir.join(f)).is_ok())
}

fn git_helpers(config: &Path) -> Option<Vec<String>> {
    let out = Command::new("git")
        .args(["config", "--file"])
        .arg(config)
        .args(["--no-includes", "-z", "--get-regexp", r"^(credential\..*helper|include\..*|includeif\..*)$"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    match out.status.code() {
        Some(0) | Some(1) => {}
        _ => return None,
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(
        text.split('\0')
            .filter_map(|e| e.split_once('\n').map(|(_, v)| v.trim().to_string()))
            .filter(|v| !v.is_empty())
            .collect(),
    )
}

pub fn leak(environment: &Value) -> Option<String> {
    judge(environment)
}

fn judge(environment: &Value) -> Option<String> {
    let entries = environment.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut seen = std::collections::BTreeSet::new();
    for name in entries.iter().filter_map(|e| e["name"].as_str()) {
        if !seen.insert(name.to_ascii_uppercase()) {
            return Some(format!("{name} is set more than once"));
        }
    }
    let entry = |name: &str| entries.iter().find(|e| e["name"].as_str() == Some(name));
    let value = |name: &str| {
        entry(name).and_then(|e| {
            let secret = e["secret"].is_object() || e["sensitive"] == json!(true) || e["valueRedacted"] == json!(true);
            if secret { None } else { e["value"].as_str() }
        })
    };
    for name in BLANKED {
        if value(name) != Some("") {
            return Some(format!("{name} is not set to empty"));
        }
    }
    for (name, want) in FIXED {
        if value(name) != Some(*want) {
            return Some(format!("{name} is not {want}"));
        }
    }
    let gh = value(GH_CONFIG_DIR).filter(|v| !v.trim().is_empty());
    let Some(gh) = gh else { return Some(format!("{GH_CONFIG_DIR} is not set")) };
    if !Path::new(gh).is_absolute() {
        return Some(format!("{GH_CONFIG_DIR} {gh} is not an absolute path"));
    }
    if holds_gh_login(Path::new(gh)) {
        return Some(format!("{GH_CONFIG_DIR} {gh} holds a gh login"));
    }
    let zdot = value(ZDOTDIR).filter(|v| !v.trim().is_empty());
    let Some(zdot) = zdot else { return Some(format!("{ZDOTDIR} is not set")) };
    if !Path::new(zdot).is_absolute() {
        return Some(format!("{ZDOTDIR} {zdot} is not an absolute path"));
    }
    if !Path::new(zdot).is_dir() {
        return Some(format!("{ZDOTDIR} {zdot} is not a folder"));
    }
    if let Some(file) = zsh_startup_in(Path::new(zdot)) {
        return Some(format!("{ZDOTDIR} {zdot} holds {file}, which zsh runs at startup"));
    }
    let git = value(GIT_CONFIG_GLOBAL).filter(|v| !v.trim().is_empty());
    let Some(git) = git else { return Some(format!("{GIT_CONFIG_GLOBAL} is not set")) };
    if !Path::new(git).is_absolute() {
        return Some(format!("{GIT_CONFIG_GLOBAL} {git} is not an absolute path"));
    }
    if !Path::new(git).is_file() {
        return Some(format!("{GIT_CONFIG_GLOBAL} {git} is not a file"));
    }
    match git_helpers(Path::new(git)) {
        None => Some(format!("git cannot read {GIT_CONFIG_GLOBAL} {git}")),
        Some(helpers) if !helpers.is_empty() => {
            Some(format!("{GIT_CONFIG_GLOBAL} {git} names a credential helper or includes other config"))
        }
        Some(_) => None,
    }
}

pub enum Policy {
    None,
    Doc(Value),
    Unreadable(String),
}

#[cfg(target_os = "macos")]
const POLICY_FILE: &str = "/Library/Application Support/T3Code/policy.json";
#[cfg(windows)]
const POLICY_FILE: &str = r"C:\Program Files\T3Code\policy.json";
#[cfg(not(any(windows, target_os = "macos")))]
const POLICY_FILE: &str = "/etc/t3code/policy.json";
#[cfg(target_os = "macos")]
const POLICY_PROFILE: &str = "/Library/Managed Preferences/com.t3tools.t3code.plist";

pub fn managed_policy() -> Policy {
    #[cfg(windows)]
    {
        let key = r"HKLM\SOFTWARE\Policies\T3Tools\T3Code";
        let status = Command::new("reg").args(["query", key]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        match status.map(|s| s.code()) {
            Ok(Some(1)) => {}
            Ok(Some(0)) => return Policy::Unreadable(format!("registry key {key}")),
            _ => return Policy::Unreadable(format!("registry key {key}, which inspan cannot check")),
        }
    }
    #[cfg(target_os = "macos")]
    if Path::new(POLICY_PROFILE).exists() {
        return Policy::Unreadable(POLICY_PROFILE.into());
    }
    let runtime = crate::t3_http::t3_home().join("userdata").join("server-runtime.json");
    policy_at(Path::new(POLICY_FILE), &runtime)
}

pub fn policy_at(policy_file: &Path, runtime_file: &Path) -> Policy {
    let disk = policy_in(policy_file);
    let runtime = std::fs::read_to_string(runtime_file).ok().and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
    let Some(runtime) = runtime else { return disk };
    let loaded = &runtime["managedPolicy"];
    let stale = match &disk {
        Policy::None => !loaded.is_null(),
        Policy::Unreadable(_) => loaded.is_null(),
        Policy::Doc(doc) => loaded["fingerprint"]
            .as_str()
            .is_none_or(|f| crate::policy_fingerprint::fingerprint(doc).as_deref() != Some(f)),
    };
    if stale {
        return Policy::Unreadable(format!(
            "{}, which is not the policy T3 loaded when it started; restart T3",
            policy_file.display()
        ));
    }
    disk
}

fn policy_in(file: &Path) -> Policy {
    let at = file.display();
    match std::fs::read_to_string(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Policy::None,
        Err(e) => Policy::Unreadable(format!("{at} ({e})")),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(doc)
                if doc["settings"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .any(|(path, _)| path == "providerInstances" || path.starts_with("providerInstances.")) =>
            {
                Policy::Unreadable(format!("{at}, whose settings set providerInstances"))
            }
            Ok(doc) => match crate::policy_fingerprint::normalize(&doc) {
                Some(doc) => Policy::Doc(doc),
                None => Policy::Unreadable(format!("{at}, which does not match the policy schema inspan knows")),
            },
            Err(e) => Policy::Unreadable(format!("{at} ({e})")),
        },
    }
}

fn variable_key(name: &str) -> String {
    if cfg!(windows) { name.to_ascii_uppercase() } else { name.to_string() }
}

pub fn effective_environment(instance: &Value, policy: &Value) -> Value {
    let driver = instance["driver"].as_str().unwrap_or_default();
    let pin = &policy["limits"]["providers"]["instances"][driver];
    let pins: Vec<Value> = pin["environment"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| json!({"name": e["name"], "value": e["value"]}))
        .collect();
    if !policy["limits"]["maxRuntimeMode"].is_null() {
        return Value::Array(pins);
    }
    if !pin.is_object() {
        return instance["environment"].clone();
    }
    let locked = pin["locked"] == json!(true);
    let launch_locked = locked && pin.get("launchArgs").is_some();
    let name = |e: &Value| variable_key(e["name"].as_str().unwrap_or_default());
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for e in instance["environment"].as_array().into_iter().flatten() {
        let key = name(e);
        if launch_locked && key == variable_key(LAUNCH_ARGS_OVERRIDE) {
            continue;
        }
        match pins.iter().find(|p| locked && name(p) == key) {
            None => out.push(e.clone()),
            Some(p) if !seen.contains(&key) => out.push(p.clone()),
            Some(_) => {}
        }
        seen.insert(key);
    }
    out.extend(pins.iter().filter(|p| !seen.contains(&name(p))).cloned());
    Value::Array(out)
}

pub fn codex_shell_environment(instance: &Value, environment: &Value, host: &CodexHost) -> Result<Value, String> {
    codex::shell_environment(&instance["config"], environment, false, host).map(|s| s.inherited)
}

pub fn codex_launch_arg(state_dir: &Path) -> String {
    codex::launch_arg(&variables(state_dir))
}

pub fn codex_cli_args(state_dir: &Path) -> Vec<String> {
    codex::overrides(&variables(state_dir)).into_iter().flat_map(|o| ["-c".to_string(), o]).collect()
}

pub fn runs_codex(program: &str) -> bool {
    Path::new(program).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("codex"))
}

pub fn command_refusal(state_dir: &Path, program: &str, args: &[String], host: &CodexHost) -> Option<String> {
    let environment = t3_environment(state_dir);
    let started = Some(PathBuf::from(program))
        .filter(|p| p.components().count() > 1)
        .or_else(|| {
            let path = std::env::var_os("PATH").unwrap_or_default();
            std::env::split_paths(&path).map(|d| d.join(program)).find(|p| codex::is_executable(p))
        })
        .and_then(|p| std::path::absolute(p).ok())
        .map(|p| p.to_string_lossy().into_owned());
    let host = &CodexHost { shells: codex::with_shells(host.shells.clone(), started.iter().collect()), ..host.clone() };
    if !runs_codex(program) {
        return startup_change(&environment, host);
    }
    let mut full = codex_cli_args(state_dir);
    full.extend(args.iter().cloned());
    match codex::command_shell_environment(&full, &environment, host) {
        Err(why) => Some(why),
        Ok(shell) => pin_refusal(&shell, COMMAND_FILE_PINNED)
            .or_else(|| shell.login_refusal())
            .or_else(|| startup_change(&shell.inherited, host)),
    }
}

fn pin_refusal(shell: &codex::Shell, file_pinned: &str) -> Option<String> {
    match (judge(&shell.pinned), judge(&shell.file_pinned)) {
        (None, None) => None,
        (Some(_), None) => Some(file_pinned.to_string()),
        (Some(why), Some(_)) => Some(format!("{PINNED} {why}")),
        (None, Some(why)) => Some(format!("{OVERRIDDEN} {why}")),
    }
}

const PINNED: &str = "its Codex shell_environment_policy does not pin the reviewer environment with `set` and `include_only` in its launch arguments, so its shell commands can lose it or get a login shell's exports instead:";
const OVERRIDDEN: &str = "a Codex config file overrides a reviewer variable its launch arguments pin, such as with a `set` key that differs only in case:";
const FILE_PINNED: &str = "its Codex shell_environment_policy pins the reviewer environment, but not with both `set` and `include_only` in its launch arguments, and a trusted project's .codex/config.toml ranks above a config file, so it can undo a pin there; move the pins into the instance's launch arguments, as `inspan github-app reviewer-env --codex-args` prints them";
const COMMAND_FILE_PINNED: &str = "the command's own arguments override the shell_environment_policy `set` or `include_only` that inspan passes ahead of them, and the pin left in a config file does not hold, since a trusted project's .codex/config.toml ranks above it; remove those arguments from the command";
const LAUNCH_ARGS_OVERRIDE: &str = "T3CODE_CODEX_LAUNCH_ARGS";

fn effective_config(instance: &Value, policy: &Value) -> Value {
    let driver = instance["driver"].as_str().unwrap_or_default();
    let pin = &policy["limits"]["providers"]["instances"][driver];
    let mut config = instance["config"].as_object().cloned().unwrap_or_default();
    let pinned = |field: &str| pin.get(field).filter(|v| !v.is_null()).cloned();
    let empty = |v: Option<&Value>| v.is_none_or(|v| v.is_null() || v == "" || v.as_array().is_some_and(Vec::is_empty));
    let mut owned: Vec<&str> = Vec::new();
    if !policy["limits"]["maxRuntimeMode"].is_null() {
        owned.extend(["binaryPath", "launchArgs", "homePath", "shadowHomePath", "commandPath", "commandArgs"]);
        if pin.is_object() {
            owned.push("setupMode");
        }
    } else if pin.is_object() && pin["locked"] == json!(true) {
        owned.extend(["binaryPath", "launchArgs"].into_iter().filter(|f| pin.get(f).is_some()));
        owned.push("setupMode");
        let home_locked = pin["environment"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|e| e["name"].as_str().is_some_and(|n| variable_key(n) == variable_key("CODEX_HOME")));
        if home_locked {
            owned.extend(["homePath", "shadowHomePath"]);
        }
    } else if pin.is_object() {
        for field in ["binaryPath", "launchArgs"] {
            if let Some(value) = pinned(field)
                && empty(config.get(field))
            {
                config.insert(field.into(), value);
            }
        }
    }
    for field in &owned {
        match pinned(field) {
            Some(value) => config.insert(field.to_string(), value),
            None => config.remove(*field),
        };
    }
    Value::Object(config)
}

pub fn refusal(instance: &Value, policy: &Value, host: &CodexHost) -> Option<String> {
    let environment = effective_environment(instance, policy);
    if let Some(why) = leak(&environment) {
        return Some(why);
    }
    if instance["driver"].as_str() != Some("codex") {
        return startup_change(&environment, host);
    }
    let config = effective_config(instance, policy);
    match codex::shell_environment(&config, &environment, !policy.is_null(), host) {
        Err(why) => Some(why),
        Ok(shell) => pin_refusal(&shell, FILE_PINNED)
            .or_else(|| shell.login_refusal())
            .or_else(|| startup_change(&shell.inherited, host)),
    }
}

const PROBE_MARK: &[u8] = b"\0inspan-startup-probe\0";
const PROBE: &str =
    r#"e=$1; shift; for f in "$@"; do . "$f"; done; printf '\0%s\0' inspan-startup-probe; exec "$e" -0"#;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const PROBE_LIMIT: u64 = 1 << 20;

fn reviewer_names() -> impl Iterator<Item = &'static str> {
    BLANKED
        .iter()
        .copied()
        .chain([GH_CONFIG_DIR, GIT_CONFIG_GLOBAL, ZDOTDIR])
        .chain(FIXED.iter().map(|(name, _)| *name).filter(|name| *name != SHLVL))
}

pub fn startup_change(shell_env: &Value, host: &CodexHost) -> Option<String> {
    let entries: Vec<(&str, &str)> = shell_env
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| Some((e["name"].as_str()?, e["value"].as_str()?)))
        .filter(|(n, v)| !n.is_empty() && !n.contains(['=', '\0']) && !v.contains('\0'))
        .collect();
    let given = |name: &str| entries.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| *v);
    let server = host.server_env.as_ref().ok();
    let named: Vec<String> = codex::SHELL_VARIABLES
        .iter()
        .filter_map(|n| given(n).map(String::from).or_else(|| server.and_then(|e| e.get(*n).cloned())))
        .collect();
    let path = given("PATH").map(String::from).or_else(|| server.and_then(|e| e.get("PATH").cloned()));
    let on_path: Vec<String> = path
        .map(|p| codex::shells_on(std::ffi::OsStr::new(&p)))
        .unwrap_or_default()
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let shells = codex::with_shells(host.shells.clone(), named.iter().chain(&on_path).collect());
    if shells.is_empty() {
        return None;
    }
    let Some(env_program) = codex::find_program("env") else {
        return Some("inspan cannot find `env`, so it cannot check what the shell's startup files change".into());
    };
    let home = given("HOME")
        .map(String::from)
        .or_else(|| host.server_env.as_ref().ok().and_then(|e| e.get("HOME").cloned()))
        .or_else(|| std::env::var("HOME").ok());
    for shell in &shells {
        if host.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Some("inspan stopped checking the shell's startup files".into());
        }
        let mut cmd = Command::new(shell);
        cmd.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            cmd.env("PATH", path);
        }
        if let Some(home) = &home {
            cmd.env("HOME", home);
        }
        cmd.envs(entries.iter().copied())
            .arg("-c")
            .arg(PROBE)
            .arg("inspan-startup-probe")
            .arg(&env_program)
            .args(&host.startup);
        let got = match run_probe(cmd, &host.cancel) {
            Ok(got) => got,
            Err(why) => {
                return Some(format!("inspan cannot check what {}'s startup files change: {why}", shell.display()));
            }
        };
        if let Some(name) = reviewer_names().find(|n| given(n) != got.get(*n).map(String::as_str)) {
            return Some(format!(
                "{} changes {name} when it starts, in a startup file inspan cannot turn off, such as /etc/zshenv",
                shell.display()
            ));
        }
    }
    None
}

fn run_probe(mut cmd: Command, cancel: &std::sync::atomic::AtomicBool) -> Result<BTreeMap<String, String>, String> {
    use std::io::Read;
    crate::platform::ProcessTree::prepare_std(&mut cmd);
    let mut child =
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let tree = match crate::platform::ProcessTree::start_std(&child) {
        Ok(tree) => tree,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.to_string());
        }
    };
    let stdout = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::Builder::new().spawn(move || {
        let mut buf = Vec::new();
        if let Some(out) = stdout {
            let _ = out.take(PROBE_LIMIT).read_to_end(&mut buf);
        }
        let _ = tx.send(buf);
    });
    if let Err(e) = reader {
        tree.kill();
        let _ = child.kill();
        let _ = child.wait();
        return Err(e.to_string());
    }
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline && !cancel.load(std::sync::atomic::Ordering::Relaxed) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            outcome => {
                tree.kill();
                let _ = child.kill();
                let _ = child.wait();
                return Err(match outcome {
                    Err(e) => e.to_string(),
                    _ if Instant::now() < deadline => "inspan stopped the check".to_string(),
                    _ => format!("it did not finish within {} s", PROBE_TIMEOUT.as_secs()),
                });
            }
        }
    };
    let out = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(out) => break out,
            Err(_) if left.is_zero() || cancel.load(std::sync::atomic::Ordering::Relaxed) => {
                tree.kill();
                return Err("a startup file left its output open".into());
            }
            Err(_) => {}
        }
    };
    tree.kill();
    if !status.success() {
        return Err(format!("it exited with {status}"));
    }
    let Some(at) = out.windows(PROBE_MARK.len()).position(|w| w == PROBE_MARK) else {
        return Err("it printed no environment".into());
    };
    Ok(out[at + PROBE_MARK.len()..]
        .split(|b| *b == 0)
        .filter_map(|line| {
            let line = String::from_utf8_lossy(line);
            line.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect())
}

pub fn refusals(provider_instances: &Value, policy: &Policy, host: &CodexHost) -> BTreeMap<String, String> {
    let doc = match policy {
        Policy::Doc(doc) => doc,
        Policy::None | Policy::Unreadable(_) => &Value::Null,
    };
    provider_instances
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, i)| i["enabled"] != json!(false))
        .filter_map(|(id, i)| {
            let why = match policy {
                Policy::Unreadable(at) => {
                    Some(format!("T3 runs under a managed policy at {at}, which inspan cannot read"))
                }
                _ => refusal(i, doc, host),
            };
            why.map(|w| (id.clone(), w))
        })
        .collect()
}

pub fn credential_free(provider_instances: &Value, policy: &Policy, host: &CodexHost) -> Vec<String> {
    screen(provider_instances, policy, host).0
}

pub fn screen(
    provider_instances: &Value,
    policy: &Policy,
    host: &CodexHost,
) -> (Vec<String>, BTreeMap<String, String>) {
    let refused = refusals(provider_instances, policy, host);
    let free = provider_instances
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(id, i)| i["enabled"] != json!(false) && !refused.contains_key(*id))
        .map(|(id, _)| id.clone())
        .collect();
    (free, refused)
}

pub const SETUP_HINT: &str = "run `inspan github-app reviewer-env --json` and give a T3 provider instance the environment it prints, and a Codex instance also the launch arguments `inspan github-app reviewer-env --codex-args` prints; on Windows, inspan accepts no Codex reviewer, so use a Claude Code instance there";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_file_that_breaks_a_launch_pin_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        prepare(dir.path()).unwrap();
        let pins: Vec<Value> =
            variables(dir.path()).into_iter().map(|(name, value)| json!({"name": name, "value": value})).collect();
        let broken: Vec<Value> = pins.iter().filter(|e| e["name"] != "GH_TOKEN").cloned().collect();
        let shell = |pinned: &[Value], file_pinned: &[Value]| codex::Shell {
            inherited: json!([]),
            pinned: json!(pinned),
            file_pinned: json!(file_pinned),
            login: false,
        };
        assert_eq!(pin_refusal(&shell(&pins, &pins), FILE_PINNED), None);
        let why = pin_refusal(&shell(&pins, &broken), FILE_PINNED).unwrap();
        assert!(why.starts_with(OVERRIDDEN) && why.contains("GH_TOKEN"), "{why}");
        assert_eq!(pin_refusal(&shell(&broken, &pins), FILE_PINNED).as_deref(), Some(FILE_PINNED));
    }
}
