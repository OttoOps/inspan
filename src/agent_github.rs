use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};

use crate::config::{self, Config};
use crate::github_app::{self, GithubApp, Route, is_owner};

pub const HELPER_KEY: &str = "credential.https://github.com.helper";
pub const PATH_KEY: &str = "credential.https://github.com.useHttpPath";
pub const PATH_MARK: &str = "inspan.setUseHttpPath";
const HELPER_TAIL: &str = " github-app credential";
const GH: &str = "gh";

pub fn invoked_as_gh() -> bool {
    std::env::args_os().next().is_some_and(|a| Path::new(&a).file_stem().is_some_and(|s| s.eq_ignore_ascii_case(GH)))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Owner(String),
    Elsewhere,
    Unknown,
}

pub fn repo_spec_owner(spec: &str) -> Target {
    let spec = spec.trim();
    let rest = spec
        .strip_prefix("https://")
        .or_else(|| spec.strip_prefix("http://"))
        .or_else(|| spec.strip_prefix("ssh://"))
        .map(|r| r.rsplit_once('@').map_or(r, |(_, h)| h).to_string())
        .or_else(|| spec.strip_prefix("git@").map(|r| r.replacen(':', "/", 1)))
        .unwrap_or_else(|| spec.to_string());
    let parts: Vec<&str> = rest.trim_end_matches('/').split('/').filter(|p| !p.is_empty()).collect();
    let (host, owner) = match parts.as_slice() {
        [owner, _name] => (None, *owner),
        [host, owner, _name, ..] => (Some(*host), *owner),
        _ => return Target::Unknown,
    };
    if host.is_some_and(|h| !h.eq_ignore_ascii_case("github.com")) {
        return Target::Elsewhere;
    }
    if is_owner(owner) { Target::Owner(owner.to_string()) } else { Target::Unknown }
}

pub fn args_owner(args: &[String], gh_repo: Option<&str>) -> Target {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let spec = if a == "-R" || a == "--repo" {
            i += 1;
            args.get(i).map(String::as_str)
        } else if let Some(v) = a.strip_prefix("--repo=") {
            Some(v)
        } else {
            a.strip_prefix("-R").filter(|v| !v.is_empty() && !v.starts_with('-'))
        };
        if let Some(spec) = spec {
            match repo_spec_owner(spec) {
                Target::Unknown => {}
                t => return t,
            }
        }
        i += 1;
    }
    if let Some(spec) = gh_repo.filter(|s| !s.trim().is_empty()) {
        match repo_spec_owner(spec) {
            Target::Unknown => {}
            t => return t,
        }
    }
    let positional = args.iter().enumerate().filter(|(i, _)| *i == 0 || !args[i - 1].starts_with('-'));
    if let Some(owner) = positional.map(|(_, a)| a).find_map(|a| url_owner(a)) {
        return Target::Owner(owner);
    }
    if args.first().map(String::as_str) == Some("api")
        && let Some(path) = args[1..].iter().find_map(|a| a.trim_start_matches('/').strip_prefix("repos/"))
        && let Some(owner) = path.split('/').next()
        && is_owner(owner)
    {
        return Target::Owner(owner.to_string());
    }
    Target::Unknown
}

fn url_owner(arg: &str) -> Option<String> {
    let rest = arg.strip_prefix("https://github.com/")?;
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        [owner, _name, "pull" | "issues", number, ..] if is_owner(owner) && number.parse::<u64>().is_ok() => {
            Some(owner.to_string())
        }
        _ => None,
    }
}

fn git_out(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).stdin(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn cwd_owner() -> Target {
    let resolved = git_out(&["config", "--get-regexp", r"^remote\..*\.gh-resolved$"])
        .and_then(|l| l.lines().next().map(str::to_string))
        .and_then(|l| {
            l.split_whitespace().next()?.strip_prefix("remote.")?.strip_suffix(".gh-resolved").map(str::to_string)
        });
    let remote = resolved.unwrap_or_else(|| "origin".into());
    match git_out(&["remote", "get-url", &remote]) {
        Some(url) => repo_spec_owner(&url),
        None => Target::Unknown,
    }
}

pub fn checkout_owner() -> Target {
    let Some(names) = git_out(&["remote"]) else {
        return Target::Unknown;
    };
    let mut owners = Vec::new();
    for name in names.lines().map(str::trim).filter(|n| !n.is_empty()) {
        for args in [&["remote", "get-url", "--all", name][..], &["remote", "get-url", "--push", "--all", name][..]] {
            for url in git_out(args).unwrap_or_default().lines() {
                if let Target::Owner(o) = repo_spec_owner(url) {
                    owners.push(o.to_ascii_lowercase());
                }
            }
        }
    }
    owners.sort();
    owners.dedup();
    match owners.as_slice() {
        [one] => Target::Owner(one.clone()),
        _ => Target::Unknown,
    }
}

pub fn url_conflict(args: &[String], owner: &str) -> bool {
    args.iter().filter_map(|a| url_owner(a)).any(|o| !o.eq_ignore_ascii_case(owner))
}

#[derive(PartialEq, Eq)]
enum Scope {
    Certain,
    Maybe,
    Other,
}

fn helper_scope(key: &str) -> Scope {
    if key == "credential.helper" {
        return Scope::Certain;
    }
    let Some(sub) = key.strip_prefix("credential.").and_then(|k| k.strip_suffix(".helper")) else {
        return Scope::Other;
    };
    let (scheme, rest) = sub.split_once("://").map_or((None, sub), |(s, r)| (Some(s), r));
    if scheme.is_some_and(|s| !s.eq_ignore_ascii_case("https")) {
        return Scope::Other;
    }
    let mut parts = rest.split('/');
    let authority = parts.next().unwrap_or_default();
    let (user, host) = authority.rsplit_once('@').map_or((None, authority), |(u, h)| (Some(u), h));
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.parse::<u32>() == Ok(443) => h,
        Some((_, port)) if !port.is_empty() => return Scope::Other,
        _ => host,
    };
    let pathless = parts.all(str::is_empty);
    match (host.eq_ignore_ascii_case("github.com"), host.contains('*')) {
        (true, _) if pathless && scheme.is_some() && user.is_none() => Scope::Certain,
        (true, _) | (_, true) => Scope::Maybe,
        _ => Scope::Other,
    }
}

pub fn effective_helpers(entries: &[(String, String)]) -> Vec<String> {
    let mut chain = Vec::new();
    for (key, value) in entries {
        match (helper_scope(key), value.is_empty()) {
            (Scope::Other, _) | (Scope::Maybe, true) => {}
            (Scope::Certain, true) => chain.clear(),
            (_, false) => chain.push(value.clone()),
        }
    }
    chain
}

pub fn foreign_helper(chain: &[String]) -> Option<&str> {
    chain.iter().map(String::as_str).find(|h| !is_ours(h) && !is_gh_helper(h))
}

pub fn helper_chain_check() -> Result<(), String> {
    let out = Command::new("git")
        .args(["config", "-z", "--get-regexp", r"^credential\..*helper$"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("running git config: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let entries: Vec<(String, String)> = text
        .split('\0')
        .filter(|e| !e.is_empty())
        .map(|e| {
            let (k, v) = e.split_once('\n').unwrap_or((e, ""));
            (k.to_string(), v.to_string())
        })
        .collect();
    match foreign_helper(&effective_helpers(&entries)) {
        Some(other) => Err(format!("git would also hand the App's token to the credential helper {other:?}")),
        None => Ok(()),
    }
}

pub fn real_gh(own: &Path) -> Option<PathBuf> {
    let own = std::fs::canonicalize(own).ok();
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(crate::platform::exe_name(GH)))
        .find(|c| c.is_file() && std::fs::canonicalize(c).ok() != own)
}

fn host_is_github() -> bool {
    std::env::var("GH_HOST").map_or(true, |h| h.trim().is_empty() || h.trim().eq_ignore_ascii_case("github.com"))
}

pub async fn run_gh() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let own = std::env::current_exe().unwrap_or_default();
    let Some(real) = real_gh(&own) else {
        eprintln!("inspan: no gh on PATH besides this link to inspan ({})", own.display());
        return ExitCode::from(127);
    };
    let mut cmd = Command::new(&real);
    cmd.args(&args);
    if github_app::agent_session() && !github_app::token_in_env() && host_is_github() {
        let text: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let target = match args_owner(&text, std::env::var("GH_REPO").ok().as_deref()) {
            Target::Unknown => cwd_owner(),
            t => t,
        };
        let target = match target {
            Target::Owner(o) if url_conflict(&text, &o) => Target::Elsewhere,
            t => t,
        };
        if let Target::Owner(owner) = target {
            match Config::load(&config::default_path()) {
                Err(e) => {
                    eprintln!("{}", github_app::fallback_line(&format!("{e:#}"), "gh uses your own GitHub login"))
                }
                Ok(cfg) => {
                    let cache = GithubApp::default_cache_path();
                    match github_app::route(cfg.github_app.as_ref(), cache, &owner, jiff::Timestamp::now()).await {
                        Route::App(token) => {
                            if let Some(w) = &token.warning {
                                eprintln!("inspan github-app: warning: {}", github_app::redact(w));
                            }
                            cmd.env("GH_TOKEN", token.token.expose());
                        }
                        Route::User(Some(reason)) => {
                            eprintln!("{}", github_app::fallback_line(&reason, "gh uses your own GitHub login"))
                        }
                        Route::User(None) => {}
                    }
                }
            }
        }
    }
    exec(cmd, &real)
}

#[cfg(unix)]
fn exec(mut cmd: Command, real: &Path) -> ExitCode {
    use std::os::unix::process::CommandExt;
    let e = cmd.exec();
    eprintln!("inspan: cannot run {}: {e}", real.display());
    ExitCode::from(126)
}

#[cfg(not(unix))]
fn exec(mut cmd: Command, real: &Path) -> ExitCode {
    match cmd.status() {
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            eprintln!("inspan: cannot run {}: {e}", real.display());
            ExitCode::from(126)
        }
    }
}

pub fn helper_value(exe: &Path) -> String {
    let path = exe.to_string_lossy().replace('\\', "/");
    let plain = path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-~+:".contains(c));
    let quoted = if plain { path } else { format!("'{}'", path.replace('\'', r"'\''")) };
    format!("!{quoted}{HELPER_TAIL}")
}

pub fn is_ours(helper: &str) -> bool {
    helper.starts_with('!') && helper.ends_with(HELPER_TAIL)
}

pub fn is_gh_helper(helper: &str) -> bool {
    helper.starts_with('!') && helper.trim_end().ends_with(" auth git-credential")
}

pub fn wired_helpers(current: &[String], ours: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = current.iter().filter(|h| !is_ours(h)).cloned().collect();
    let Some(reset) = out.iter().rposition(|h| h.is_empty()) else {
        return Err(format!(
            "{HELPER_KEY} has no empty entry, so a credential.helper set earlier would answer before inspan; run `gh auth setup-git` first"
        ));
    };
    if let Some(other) = out[reset + 1..].iter().find(|h| !is_gh_helper(h)) {
        return Err(format!(
            "{HELPER_KEY} lists {other:?}, which would store the App's token after a push; leave only gh's helper there"
        ));
    }
    out.insert(reset + 1, ours.to_string());
    Ok(out)
}

fn git(args: &[&str]) -> Result<std::process::Output> {
    Command::new("git").args(args).stdin(std::process::Stdio::null()).output().context("running git")
}

fn global_all(key: &str) -> Result<Vec<String>> {
    let out = git(&["config", "--global", "--get-all", key])?;
    match out.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect()),
        Some(1) => Ok(Vec::new()),
        _ => bail!("git config --get-all {key} failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
    }
}

fn set_global(args: &[&str]) -> Result<()> {
    let mut all = vec!["config", "--global"];
    all.extend_from_slice(args);
    let out = git(&all)?;
    if out.status.success() || (args.first() == Some(&"--unset-all") && out.status.code() == Some(5)) {
        return Ok(());
    }
    bail!("git {} failed: {}", all.join(" "), String::from_utf8_lossy(&out.stderr).trim())
}

fn write_helpers(helpers: &[String]) -> Result<()> {
    set_global(&["--unset-all", HELPER_KEY])?;
    for h in helpers {
        set_global(&["--add", HELPER_KEY, h])?;
    }
    Ok(())
}

pub fn wire_git(exe: &Path) -> Result<Vec<String>> {
    let current = global_all(HELPER_KEY)?;
    let wanted = match wired_helpers(&current, &helper_value(exe)) {
        Ok(w) => w,
        Err(why) => return Ok(vec![format!("Left git alone: {why}. Agents' git keeps your own login")]),
    };
    let mut said = Vec::new();
    if wanted == current {
        said.push(format!("git already asks inspan first for github.com credentials ({HELPER_KEY})"));
    } else {
        write_helpers(&wanted)?;
        said.push(format!("Added inspan as the first git credential helper for github.com ({HELPER_KEY})"));
    }
    if global_all(PATH_KEY)?.last().map(String::as_str) != Some("true") {
        set_global(&[PATH_KEY, "true"])?;
        set_global(&[PATH_MARK, "true"])?;
        said.push(format!("Set {PATH_KEY} so git names the repository it pushes to"));
    }
    Ok(said)
}

pub fn unwire_git() -> Result<Vec<String>> {
    let mut said = Vec::new();
    let current = global_all(HELPER_KEY)?;
    let kept: Vec<String> = current.iter().filter(|h| !is_ours(h)).cloned().collect();
    if kept.len() != current.len() {
        write_helpers(&kept)?;
        said.push(format!("Removed inspan from {HELPER_KEY}"));
    }
    if global_all(PATH_MARK)?.last().map(String::as_str) == Some("true") {
        set_global(&["--unset-all", PATH_KEY])?;
        set_global(&["--unset-all", PATH_MARK])?;
        said.push(format!("Unset {PATH_KEY}, which inspan had set"));
    }
    Ok(said)
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(unix)]
pub fn link_gh(bin_dir: &Path, exe: &Path) -> Result<Vec<String>> {
    let link = bin_dir.join(GH);
    let mut said = Vec::new();
    match std::fs::symlink_metadata(&link) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let target = match exe.parent() {
                Some(p) if same_file(p, bin_dir) => PathBuf::from(exe.file_name().unwrap_or_default()),
                _ => exe.to_path_buf(),
            };
            std::os::unix::fs::symlink(&target, &link).with_context(|| format!("linking {}", link.display()))?;
            said.push(format!("Linked {} to inspan", link.display()));
        }
        Err(e) => return Err(e).with_context(|| format!("checking {}", link.display())),
        Ok(m) if m.file_type().is_symlink() && same_file(&link, exe) => {
            said.push(format!("{} already links to inspan", link.display()));
        }
        Ok(_) => {
            said.push(format!(
                "{} is another program, so it was left alone; agents' gh keeps your own login",
                link.display()
            ));
            return Ok(said);
        }
    }
    let first =
        std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(GH)).find(|c| c.is_file()));
    match first {
        Some(f) if same_file(&f, exe) => {}
        Some(f) => said.push(format!(
            "gh on PATH is {} first; put {} ahead of it for agents' gh to use the App",
            f.display(),
            bin_dir.display()
        )),
        None => said.push(format!("{} is not on PATH; add it for agents' gh to use the App", bin_dir.display())),
    }
    Ok(said)
}

#[cfg(not(unix))]
pub fn link_gh(_bin_dir: &Path, _exe: &Path) -> Result<Vec<String>> {
    Ok(vec!["The gh link is not made on Windows; agents' gh keeps your own login".into()])
}

pub fn unlink_gh(bin_dir: &Path, exe: &Path) -> Result<Vec<String>> {
    let link = bin_dir.join(crate::platform::exe_name(GH));
    let ours = std::fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink())
        && (same_file(&link, exe)
            || std::fs::read_link(&link).is_ok_and(|t| {
                t.file_stem().is_some_and(|s| s == crate::platform::BIN || s == crate::platform::LEGACY_BIN)
            }));
    if !ours {
        return Ok(Vec::new());
    }
    std::fs::remove_file(&link).with_context(|| format!("removing {}", link.display()))?;
    Ok(vec![format!("Removed the gh link {}", link.display())])
}
