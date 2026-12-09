use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use super::codex::{CodexHost, lexical, same_name, tokenize};

pub const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";
pub const PLUGIN_DIRS: &str = "CLAUDE_CODE_PLUGIN_DIRS";
pub const SOURCES_ARG: &str = "--setting-sources";
pub const SOURCES: &str = "user";
const MANAGED_FILE: &str = "managed-settings.json";
const DROP_IN_DIR: &str = "managed-settings.d";
const REMOTE_FILE: &str = "remote-settings.json";
const USER_FILE: &str = "settings.json";
const HOOK_FOLDERS: &[&str] = &["skills", "agents", "commands"];
const POLICY_HELPERS: &[&str] = &["policyHelper", "policyHelpers"];
const READ_LIMIT: u64 = 1 << 20;
const FILE_LIMIT: usize = 10_000;
const QUERY_TIMEOUT: Duration = Duration::from_secs(5);
const T3_VALUE_FLAGS: &[&str] = &["append-system-prompt"];
const ALLOWED_FLAGS: &[&str] = &[
    "setting-sources",
    "add-dir",
    "permission-mode",
    "dangerously-skip-permissions",
    "append-system-prompt",
    "append-system-prompt-file",
    "thinking-display",
    "verbose",
    "debug",
    "model",
    "fallback-model",
    "effort",
    "max-turns",
];
const DENIED_FLAGS: &[&str] =
    &["settings", "plugin-dir", "plugin-dir-no-mcp", "plugin-url", "managed-settings", "agents", "mcp-config"];

#[cfg(target_os = "macos")]
pub fn managed_dir() -> PathBuf {
    PathBuf::from("/Library/Application Support/ClaudeCode")
}

#[cfg(windows)]
pub fn managed_dir() -> PathBuf {
    PathBuf::from(r"C:\Program Files\ClaudeCode")
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn managed_dir() -> PathBuf {
    PathBuf::from("/etc/claude-code")
}

#[cfg(windows)]
const HOME: &str = "USERPROFILE";
#[cfg(not(windows))]
const HOME: &str = "HOME";

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn registry_key(reg: &Path, key: &str, why: &str) -> Option<String> {
    let unchecked = || Some(format!("registry key {key}, which inspan cannot check"));
    let Ok(mut child) = std::process::Command::new(reg)
        .args(["query", key])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return unchecked();
    };
    let deadline = Instant::now() + QUERY_TIMEOUT;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    match code {
        Some(1) => None,
        Some(0) => Some(format!("registry key {key}{why}")),
        _ => unchecked(),
    }
}

pub fn managed_preferences() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let name = "com.anthropic.claudecode.plist";
        let root = Path::new("/Library/Managed Preferences");
        let user = std::env::var("USER").ok().map(|u| root.join(u).join(name));
        if let Some(found) = [Some(root.join(name)), user].into_iter().flatten().find(|p| p.exists()) {
            return Some(found.display().to_string());
        }
    }
    #[cfg(windows)]
    for key in [r"HKLM\SOFTWARE\Policies\ClaudeCode", r"HKCU\SOFTWARE\Policies\ClaudeCode"] {
        if let Some(found) = registry_key(Path::new("reg"), key, "") {
            return Some(found);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        if release.to_ascii_lowercase().contains("microsoft") {
            let inherited = ", which Claude Code on WSL can inherit";
            let windows = Path::new("/mnt/c/Program Files/ClaudeCode");
            if let Some(found) = [MANAGED_FILE, DROP_IN_DIR].map(|f| windows.join(f)).into_iter().find(|p| p.exists()) {
                return Some(format!("{}{inherited}", found.display()));
            }
            let reg = Path::new("/mnt/c/Windows/System32/reg.exe");
            if reg.exists()
                && let Some(found) = registry_key(reg, r"HKLM\SOFTWARE\Policies\ClaudeCode", inherited)
            {
                return Some(found);
            }
        }
    }
    None
}

struct Settings {
    path: PathBuf,
    doc: Map<String, Value>,
    managed: bool,
}

struct Launch<'a> {
    environment: &'a Value,
    host: &'a CodexHost,
}

impl Launch<'_> {
    fn instance(&self, name: &str) -> Result<Option<String>, String> {
        let entries = self.environment.as_array().map(Vec::as_slice).unwrap_or_default();
        match entries.iter().rev().find(|e| e["name"].as_str().is_some_and(|n| same_name(n, name))) {
            None => Ok(None),
            Some(e) => e["value"]
                .as_str()
                .filter(|_| !super::is_secret(e))
                .map(|v| Some(v.to_string()))
                .ok_or_else(|| format!("its {name} is a secret inspan cannot read")),
        }
    }

    fn server(&self, name: &str) -> Result<Option<String>, String> {
        match &self.host.server_env {
            Ok(env) => Ok(env.get(name).cloned()),
            Err(why) => Err(format!(
                "{why}, so inspan cannot tell whether the T3 server's {name} changes what this Claude Code instance loads; set {name} in the instance's environment"
            )),
        }
    }

    fn var(&self, name: &str) -> Result<Option<String>, String> {
        match self.instance(name)? {
            Some(v) => Ok(Some(v)),
            None => self.server(name),
        }
    }

    fn home(&self, config: &Value) -> Result<PathBuf, String> {
        let absolute = |what: &str, p: String| -> Result<PathBuf, String> {
            let path = PathBuf::from(&p);
            if path.is_absolute() {
                Ok(lexical(&path))
            } else {
                Err(format!("its {what} {p:?} is not an absolute path"))
            }
        };
        if let Some(home_path) = config["homePath"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            let rest = match home_path {
                "~" => Some(""),
                p => p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")),
            };
            let Some(rest) = rest else { return absolute("Claude home", home_path.to_string()) };
            let home = self
                .server(HOME)?
                .filter(|h| !h.is_empty())
                .ok_or_else(|| format!("inspan cannot find the home folder its Claude home {home_path} names"))?;
            return absolute("Claude home", Path::new(&home).join(rest).to_string_lossy().into_owned());
        }
        if let Some(dir) = self.var(CONFIG_DIR)?.filter(|d| !d.trim().is_empty()) {
            return absolute(CONFIG_DIR, dir);
        }
        match self.var(HOME)?.filter(|h| !h.is_empty()) {
            Some(home) => Ok(absolute(HOME, home)?.join(".claude")),
            None => Err(format!("neither {CONFIG_DIR} nor {HOME} names its Claude Code settings folder")),
        }
    }

    fn plugin_dirs(&self) -> Result<(), String> {
        match self.var(PLUGIN_DIRS)?.filter(|v| !v.trim().is_empty()) {
            Some(_) => Err(format!("its {PLUGIN_DIRS} loads plugins, and a plugin can carry hooks")),
            None => Ok(()),
        }
    }
}

pub fn refusal(config: &Value, environment: &Value, host: &CodexHost) -> Option<String> {
    let raw = config["launchArgs"].as_str().unwrap_or_default();
    let launch = Launch { environment, host };
    unambiguous(raw)
        .and_then(|()| instance_args_refusal(&tokenize(raw)))
        .err()
        .or_else(|| launch.plugin_dirs().err())
        .or_else(|| launch.home(config).and_then(|home| files_refusal(&home, host)).err())
}

pub fn command_refusal(args: &[String], environment: &Value, host: &CodexHost) -> Option<String> {
    let launch = Launch { environment, host };
    command_args_refusal(args)
        .err()
        .or_else(|| launch.plugin_dirs().err())
        .or_else(|| launch.home(&Value::Null).and_then(|home| files_refusal(&home, host)).err())
}

pub fn cli_args() -> [String; 2] {
    [SOURCES_ARG.to_string(), SOURCES.to_string()]
}

fn unambiguous(raw: &str) -> Result<(), String> {
    match raw.chars().any(|c| !c.is_ascii() && (c.is_whitespace() || c == '\u{feff}')) {
        true => Err("its launch arguments hold a non-ASCII space, which T3 and inspan would split differently".into()),
        false => Ok(()),
    }
}

fn user_only(value: Option<&str>) -> bool {
    value.is_some_and(|s| s.split(',').map(str::trim).all(|s| s.is_empty() || s == SOURCES))
}

fn t3_flags(tokens: &[String]) -> BTreeMap<String, Option<String>> {
    let mut flags = BTreeMap::new();
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].as_str();
        i += 1;
        if t == "--" {
            break;
        }
        let Some(flag) = t.strip_prefix("--") else { continue };
        if let Some((name, value)) = flag.split_once('=') {
            flags.insert(name.to_string(), Some(value.to_string()));
            continue;
        }
        let value = tokens.get(i).filter(|next| T3_VALUE_FLAGS.contains(&flag) || !next.starts_with("--"));
        if value.is_some() {
            i += 1;
        }
        flags.insert(flag.to_string(), value.cloned());
    }
    flags
}

fn instance_args_refusal(tokens: &[String]) -> Result<(), String> {
    let flags = t3_flags(tokens);
    if let Some(name) = flags.keys().find(|k| !ALLOWED_FLAGS.contains(&k.as_str())) {
        return Err(format!(
            "its launch arguments pass `--{name}`, which inspan does not judge; a Claude Code reviewer's launch arguments may hold only {}",
            ALLOWED_FLAGS.iter().map(|f| format!("`--{f}`")).collect::<Vec<_>>().join(", ")
        ));
    }
    if !user_only(flags.get("setting-sources").and_then(Option::as_deref)) {
        return Err(sources_missing());
    }
    Ok(())
}

fn command_args_refusal(tokens: &[String]) -> Result<(), String> {
    for (i, t) in tokens.iter().enumerate() {
        let Some(flag) = t.strip_prefix("--") else { continue };
        let (name, attached) = match flag.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (flag, None),
        };
        if DENIED_FLAGS.contains(&name) {
            return Err(format!(
                "its arguments pass `--{name}`, which can load settings or hooks inspan does not read"
            ));
        }
        if name == "setting-sources" && !user_only(attached.or_else(|| tokens.get(i + 1).map(String::as_str))) {
            return Err(sources_missing());
        }
    }
    Ok(())
}

fn sources_missing() -> String {
    format!(
        "its launch arguments do not set `{SOURCES_ARG} {SOURCES}`, so Claude Code reads the review checkout's .claude/settings.json and settings.local.json, whose `env` and hooks inspan cannot read before the review starts"
    )
}

fn stopped(host: &CodexHost) -> Result<(), String> {
    if host.cancel.load(Ordering::Relaxed) {
        return Err("inspan stopped checking the Claude Code settings".into());
    }
    Ok(())
}

fn read_text(path: &Path) -> Result<Option<String>, String> {
    let meta = match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("inspan cannot read {} ({e})", path.display())),
        Ok(meta) => meta,
    };
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(READ_LIMIT + 1).read_to_string(&mut text))
        .map_err(|e| format!("inspan cannot read {} ({e})", path.display()))?;
    if text.len() as u64 > READ_LIMIT {
        return Err(format!("{} is larger than inspan reads", path.display()));
    }
    Ok(Some(text))
}

fn read(path: &Path, managed: bool) -> Result<Option<Settings>, String> {
    let Some(text) = read_text(path)? else { return Ok(None) };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(doc)) => Ok(Some(Settings { path: path.to_path_buf(), doc, managed })),
        _ => Err(format!("the Claude Code settings {} are not a JSON object", path.display())),
    }
}

fn settings_files(home: &Path, host: &CodexHost) -> Result<Vec<Settings>, String> {
    let mut paths: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(managed) = &host.claude_managed_dir {
        paths.push((managed.join(MANAGED_FILE), true));
        let drop_in = managed.join(DROP_IN_DIR);
        match std::fs::read_dir(&drop_in) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("inspan cannot read {} ({e})", drop_in.display())),
            Ok(entries) => {
                let mut found = Vec::new();
                for (count, entry) in entries.enumerate() {
                    stopped(host)?;
                    if count >= FILE_LIMIT {
                        return Err(format!("{} holds more than {FILE_LIMIT} entries to check", drop_in.display()));
                    }
                    let path = entry.map_err(|e| format!("inspan cannot read {} ({e})", drop_in.display()))?.path();
                    if path.extension().is_some_and(|x| x == "json") {
                        found.push(path);
                    }
                }
                found.sort();
                paths.extend(found.into_iter().map(|p| (p, true)));
            }
        }
    }
    paths.push((home.join(REMOTE_FILE), true));
    paths.push((home.join(USER_FILE), false));
    let mut files = Vec::new();
    for (path, managed) in paths {
        stopped(host)?;
        files.extend(read(&path, managed)?);
    }
    Ok(files)
}

fn files_refusal(home: &Path, host: &CodexHost) -> Result<(), String> {
    if host.claude_managed_dir.is_some()
        && let Some(at) = managed_preferences()
    {
        return Err(format!("Claude Code runs under managed settings at {at}, which inspan cannot read"));
    }
    let files = settings_files(home, host)?;
    let refused: Vec<&str> = super::reviewer_names().chain([super::SHLVL, PLUGIN_DIRS]).collect();
    for file in &files {
        let at = file.path.display();
        let env = file.doc.get("env").and_then(Value::as_object).into_iter().flatten();
        if let Some((name, _)) = env.into_iter().find(|(k, _)| refused.iter().any(|r| same_name(k, r))) {
            return Err(format!(
                "the Claude Code settings {at} set {name} in their `env`, which the reviewer would get"
            ));
        }
        if file.managed
            && let Some(key) = POLICY_HELPERS.iter().find(|k| file.doc.get(**k).is_some_and(|v| !v.is_null()))
        {
            return Err(format!("the Claude Code settings {at} name a {key}, whose policy inspan cannot read"));
        }
        let hooks = file.doc.get("hooks").is_some_and(|h| {
            h.as_object().is_none_or(|h| h.values().any(|v| v.as_array().is_none_or(|a| !a.is_empty())))
        });
        if hooks {
            return Err(format!(
                "the Claude Code settings {at} define hooks, which run commands that can change the reviewer environment"
            ));
        }
        let plugins = file.doc.get("enabledPlugins").and_then(Value::as_object).into_iter().flatten();
        if let Some((name, _)) = plugins.into_iter().find(|(_, on)| !matches!(on, Value::Bool(false) | Value::Null)) {
            return Err(format!(
                "the Claude Code settings {at} enable the plugin {name}, and a plugin can carry hooks"
            ));
        }
    }
    let mut roots: Vec<PathBuf> = HOOK_FOLDERS.iter().map(|f| home.join(f)).collect();
    if let Some(managed) = &host.claude_managed_dir {
        roots.extend(HOOK_FOLDERS.iter().map(|f| managed.join(".claude").join(f)));
    }
    if let Some(file) = frontmatter_hooks(&roots, host)? {
        return Err(format!(
            "{} declares hooks in its frontmatter, or has frontmatter or a `<<` merge key inspan cannot read, and hooks run commands that can change the reviewer environment",
            file.display()
        ));
    }
    Ok(())
}

fn frontmatter_hooks(roots: &[PathBuf], host: &CodexHost) -> Result<Option<PathBuf>, String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut stack: Vec<PathBuf> = roots.iter().rev().cloned().collect();
    let mut visited = 0;
    while let Some(path) = stack.pop() {
        stopped(host)?;
        visited += 1;
        if visited > FILE_LIMIT {
            return Err(too_many());
        }
        let unreadable = |e: std::io::Error| format!("inspan cannot read {} ({e})", path.display());
        let meta = match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            other => other.map_err(unreadable)?,
        };
        if meta.is_dir() {
            if !seen.insert(std::fs::canonicalize(&path).map_err(unreadable)?) {
                continue;
            }
            let mut children = Vec::new();
            for entry in std::fs::read_dir(&path).map_err(unreadable)? {
                stopped(host)?;
                children.push(entry.map_err(unreadable)?.path());
                if visited + stack.len() + children.len() > FILE_LIMIT {
                    return Err(too_many());
                }
            }
            children.sort();
            stack.extend(children.into_iter().rev());
        } else if meta.is_file()
            && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("md"))
            && declares_hooks(&read_text(&path)?.unwrap_or_default())
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn too_many() -> String {
    format!("the Claude Code skills, agents and commands hold more than {FILE_LIMIT} files to check")
}

fn frontmatter(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return None;
    }
    Some(lines.take_while(|l| l.trim_end() != "---").collect::<Vec<_>>().join("\n"))
}

fn declares_hooks(text: &str) -> bool {
    use saphyr_parser::{Event, Parser};
    let Some(front) = frontmatter(text) else { return false };
    let mut depth = 0usize;
    let mut key = true;
    for event in Parser::new_from_str(&front) {
        let Ok((event, _)) = event else { return true };
        match event {
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if depth == 1 {
                    key = !key;
                }
                depth += 1;
            }
            Event::MappingEnd | Event::SequenceEnd => depth = depth.saturating_sub(1),
            Event::Scalar(value, ..) if depth == 1 => {
                if key && (value == "hooks" || value == "<<") {
                    return true;
                }
                key = !key;
            }
            Event::Alias(_) if depth == 1 => key = !key,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(s: &str) -> Result<(), String> {
        instance_args_refusal(&tokenize(s))
    }

    fn command(s: &str) -> Result<(), String> {
        command_args_refusal(&tokenize(s))
    }

    #[test]
    fn launch_args_are_read_as_t3_reads_them() {
        assert!(instance("--setting-sources user").is_ok());
        assert!(instance("--setting-sources=user --verbose").is_ok());
        assert!(instance("--setting-sources '' --append-system-prompt 'be brief'").is_ok());
        assert!(instance("").is_err());
        assert!(instance("--setting-sources user,project").is_err());
        assert!(instance("--setting-sources user --setting-sources local").is_err(), "the last one wins");
        assert!(instance("--append-system-prompt --setting-sources user").is_err(), "T3 takes it as the prompt");
        assert!(instance("--setting-sources user --settings /s.json").unwrap_err().contains("--settings"));
        assert!(instance("--setting-sources user --plugin-url https://x").unwrap_err().contains("--plugin-url"));
        assert!(instance("--setting-sources user --agents {}").unwrap_err().contains("--agents"));
        assert!(instance("-- --setting-sources user").is_err());
        assert!(unambiguous("--setting-sources user").is_ok());
        assert!(unambiguous("--setting-sources\u{a0}user --setting-sources project").is_err());
        assert!(unambiguous("--verbose\u{feff}--setting-sources project --setting-sources user").is_err());
        assert!(unambiguous("--append-system-prompt-file /prompts/caf\u{e9}.md").is_ok());
    }

    #[test]
    fn a_command_line_is_scanned_for_every_flag_that_loads_settings() {
        assert!(command("-p review --model opus").is_ok());
        assert!(command("--setting-sources user -p x").is_ok());
        assert!(command("--append-system-prompt --setting-sources project").is_err());
        assert!(command("--managed-settings={}").unwrap_err().contains("--managed-settings"));
        assert!(command("--plugin-dir-no-mcp /p").is_err());
        assert!(command("--setting-sources").is_err());
    }

    #[test]
    fn frontmatter_hooks_are_found_as_yaml_reads_them() {
        assert!(declares_hooks("---\nname: x\nhooks:\n  PreToolUse: []\n---\nbody"));
        assert!(declares_hooks("---\nhooks : {}\n---\n"));
        assert!(declares_hooks("---\n\"hooks\": {}\n---\n"));
        assert!(declares_hooks("---\n{name: x, 'hooks': {}}\n---\n"));
        assert!(declares_hooks("---\r\nname: x\r\nhooks: {}\r\n---\r\n"));
        assert!(!declares_hooks("---\nname: x\n---\nhooks: in the body\n"));
        assert!(!declares_hooks("name: x\nhooks: {}\n"));
        assert!(!declares_hooks("---\nhooksy: 1\nmeta:\n  hooks: nested\n---\n"));
        assert!(!declares_hooks("---\ndescription: hooks\n---\n"));
        assert!(declares_hooks("---\nbase: &b {hooks: {}}\n<<: *b\n---\n"));
        assert!(declares_hooks("---\ndescription: 'a << b'\n\"\\u0068ooks\": {}\n---\n"));
        assert!(!declares_hooks("---\ndescription: 'hooks << b'\n---\n"));
        assert!(declares_hooks("---\nbase: &b {name: x}\n<<: *b\n---\n"));
        assert!(declares_hooks("---\nname: [x\n---\n"));
    }
}
