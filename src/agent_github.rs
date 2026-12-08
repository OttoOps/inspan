use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};

use crate::config::{self, Config};
use crate::github_app::{self, GithubApp, Route, is_owner, is_repo_name};

pub const HELPER_KEY: &str = "credential.https://github.com.helper";
pub const PATH_KEY: &str = "credential.https://github.com.useHttpPath";
pub const PATH_MARK: &str = "inspan.setUseHttpPath";
const HELPER_TAIL: &str = " github-app credential";
const GH: &str = "gh";

pub fn invoked_as_gh() -> bool {
    std::env::args_os().next().is_some_and(|a| Path::new(&a).file_stem().is_some_and(|s| s.eq_ignore_ascii_case(GH)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Repo { owner: String, name: Option<String> },
    Elsewhere,
    Unknown,
}

impl Target {
    pub fn repo(owner: &str, name: Option<&str>) -> Target {
        let name = name.map(|n| n.strip_suffix(".git").unwrap_or(n)).filter(|n| is_repo_name(n));
        Target::Repo { owner: owner.to_string(), name: name.map(str::to_string) }
    }
}

#[derive(PartialEq)]
enum Host {
    GitHub,
    Lookalike,
    Other,
}

fn host_kind(authority: &str, ssh: bool) -> Host {
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h).to_ascii_lowercase();
    match host.as_str() {
        "github.com" | "www.github.com" => Host::GitHub,
        "ssh.github.com" if ssh => Host::GitHub,
        h if h == "ssh.github.com" || h.ends_with(".github.com") => Host::Lookalike,
        _ => Host::Other,
    }
}

struct SpecPath {
    path: String,
    ssh: bool,
    hosted: bool,
}

fn spec_path(spec: &str) -> SpecPath {
    if let Some((scheme, rest)) = spec.split_once("://") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        return SpecPath { path: format!("{host}/{path}"), ssh: scheme.eq_ignore_ascii_case("ssh"), hosted: true };
    }
    match spec.split_once(':') {
        Some((authority, path)) if !authority.contains('/') && !is_drive(authority) => {
            let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            SpecPath { path: format!("{host}/{path}"), ssh: true, hosted: true }
        }
        _ => SpecPath { path: spec.to_string(), ssh: false, hosted: false },
    }
}

fn is_drive(authority: &str) -> bool {
    authority.len() == 1 && authority.chars().all(|c| c.is_ascii_alphabetic())
}

fn spec_host(spec: &str) -> Option<Host> {
    let SpecPath { path, ssh, hosted } = spec_path(spec.trim());
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [host, _, ..] if hosted => Some(host_kind(host, ssh)),
        [_, _] => Some(Host::GitHub),
        [host, _, _, ..] => Some(host_kind(host, ssh)),
        _ => None,
    }
}

fn remote_owner(url: &str) -> Target {
    if spec_path(url.trim()).hosted { repo_spec_owner(url) } else { Target::Unknown }
}

pub fn repo_spec_owner(spec: &str) -> Target {
    let spec = spec.trim();
    let SpecPath { path, hosted, .. } = spec_path(spec);
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').filter(|p| !p.is_empty()).collect();
    let (owner, name) = match parts.as_slice() {
        [owner, name] if !hosted => (*owner, *name),
        [_, owner, name, ..] => (*owner, *name),
        [_, _] => return if spec_host(spec) == Some(Host::Other) { Target::Elsewhere } else { Target::Unknown },
        _ => return Target::Unknown,
    };
    match spec_host(spec) {
        Some(Host::GitHub) if is_owner(owner) => Target::repo(owner, Some(name)),
        Some(Host::GitHub) | None => Target::Unknown,
        Some(_) => Target::Elsewhere,
    }
}

const REPO_ARG_COMMANDS: &[&str] =
    &["archive", "clone", "create", "delete", "edit", "fork", "set-default", "sync", "unarchive", "view"];

const REPO_VALUED_FLAGS: &[&str] = &["--template", "-p", "--source", "-s"];

const VALUE_FLAGS: &[&str] = &[
    "-R",
    "--repo",
    "-b",
    "--body",
    "-F",
    "--body-file",
    "-t",
    "--title",
    "-m",
    "--message",
    "-n",
    "--notes",
    "--subject",
    "-d",
    "--description",
    "-q",
    "--jq",
    "--json",
    "--template",
    "--branch",
    "-h",
    "--homepage",
    "-s",
    "--source",
    "--remote-name",
    "--org",
    "--team",
    "--gitignore",
    "-l",
    "--license",
    "--visibility",
    "--fork-name",
    "-u",
    "--upstream-remote-name",
    "-H",
    "--head",
    "-B",
    "--base",
    "-a",
    "--assignee",
    "--label",
    "--add-label",
    "--remove-label",
    "--milestone",
    "-r",
    "--reviewer",
    "-S",
    "--search",
    "-f",
    "--raw-field",
    "--field",
    "-X",
    "--method",
    "--input",
    "--hostname",
    "-p",
    "--preview",
    "--cache",
    "--header",
    "--default-branch",
    "--add-topic",
    "--remove-topic",
];

pub fn positionals(args: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            out.extend(args[i + 1..].iter().map(String::as_str));
            break;
        }
        if a.starts_with('-') && a.len() > 1 {
            if VALUE_FLAGS.contains(&a) {
                i += 1;
            }
        } else {
            out.push(a);
        }
        i += 1;
    }
    out
}

fn repo_argument(args: &[String]) -> Target {
    let pos = positionals(args);
    if pos.first() != Some(&"repo") || !pos.get(1).is_some_and(|c| REPO_ARG_COMMANDS.contains(c)) {
        return Target::Unknown;
    }
    for arg in pos[2..].iter().filter(|a| a.contains('/')) {
        match repo_spec_owner(arg) {
            Target::Unknown => {}
            t => return t,
        }
    }
    Target::Unknown
}

type Segments = (String, Option<String>);

fn repos_path(arg: &str) -> Option<Segments> {
    let path = arg.trim_start_matches('/').strip_prefix("repos/")?;
    let mut parts = path.split(['?', '#']).next().unwrap_or_default().split('/');
    let owner = parts.next().unwrap_or_default().to_string();
    Some((owner, parts.next().filter(|n| !n.is_empty()).map(str::to_string)))
}

fn is_api(args: &[String]) -> bool {
    positionals(args).first() == Some(&"api")
}

fn api_endpoint(args: &[String]) -> Option<String> {
    let pos = positionals(args);
    if pos.first() != Some(&"api") {
        return None;
    }
    pos.get(1).map(|e| e.to_string())
}

fn api_other_paths(args: &[String]) -> Vec<String> {
    if !is_api(args) {
        return Vec::new();
    }
    let endpoint = api_endpoint(args);
    let mut skipped = false;
    let rest = args.iter().filter(|a| {
        let first = !skipped && endpoint.as_deref() == Some(a.as_str());
        skipped |= first;
        !first
    });
    rest.filter(|a| has_placeholder(a) || classify(a) != Some(None)).cloned().collect()
}

fn has_placeholder(endpoint: &str) -> bool {
    endpoint.contains("{owner}") || endpoint.contains("{repo}")
}

fn expand(endpoint: &str, base: &Target) -> Option<String> {
    if !has_placeholder(endpoint) {
        return Some(endpoint.to_string());
    }
    let Target::Repo { owner, name } = base else { return None };
    let filled = endpoint.replace("{owner}", owner);
    if !filled.contains("{repo}") {
        return Some(filled);
    }
    Some(filled.replace("{repo}", name.as_deref()?))
}

fn literal_repo((owner, name): Segments) -> Target {
    if !is_owner(&owner) {
        return Target::Elsewhere;
    }
    match name {
        None => Target::Repo { owner, name: None },
        Some(n) if is_repo_name(&n) => Target::Repo { owner, name: Some(n) },
        Some(_) => Target::Elsewhere,
    }
}

fn classify(endpoint: &str) -> Option<Option<Segments>> {
    let lower = endpoint.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) else {
        return Some(repos_path(endpoint));
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host != "api.github.com" {
        return None;
    }
    let path = &endpoint[endpoint.len() - rest.len() + host.len()..];
    Some(repos_path(path))
}

fn resolve_endpoint(endpoint: &str, base: Target) -> Target {
    let Some(expanded) = expand(endpoint, &base) else {
        return Target::Elsewhere;
    };
    match classify(&expanded) {
        None => Target::Elsewhere,
        Some(Some(segments)) => literal_repo(segments),
        Some(None) => base,
    }
}

pub fn host_elsewhere(args: &[String]) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        let host = match a.strip_prefix("--hostname=") {
            Some(h) => Some(h),
            None if a == "--hostname" => Some(args.get(i + 1).map_or("", String::as_str)),
            None => None,
        };
        host.is_some_and(|h| !h.trim().eq_ignore_ascii_case("github.com"))
    })
}

const ROUTED_COMMANDS: &[&str] = &["api", "cache", "issue", "label", "pr", "release", "repo", "run", "workflow"];

const ROUTED_REPO_COMMANDS: &[&str] = &[
    "archive",
    "autolink",
    "clone",
    "delete",
    "deploy-key",
    "edit",
    "rename",
    "set-default",
    "sync",
    "unarchive",
    "view",
];

const BOOL_FLAGS: &[&str] = &[
    "--admin",
    "--approve",
    "--auto",
    "--clobber",
    "--comments",
    "--confirm",
    "--delete-branch",
    "--disable-auto",
    "--draft",
    "--dry-run",
    "--exit-status",
    "--fill",
    "--fill-first",
    "--fill-verbose",
    "--force",
    "--generate-notes",
    "--include",
    "--latest",
    "--merge",
    "--no-maintainer-edit",
    "--paginate",
    "--prerelease",
    "--rebase",
    "--request-changes",
    "--silent",
    "--slurp",
    "--squash",
    "--verbose",
    "--watch",
    "--web",
    "--yes",
];

pub fn alias_keys(config: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut inside = false;
    let mut block: Option<(usize, Vec<&str>)> = None;
    for line in config.lines() {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if let Some((key_indent, lines)) = &mut block {
            if trimmed.is_empty() || indent > *key_indent {
                lines.push(line);
                continue;
            }
            keys.push(block_text(lines));
            block = None;
        }
        if trimmed.is_empty() {
            continue;
        }
        if indent == 0 {
            inside = trimmed == "aliases:";
            continue;
        }
        if !inside {
            continue;
        }
        match trimmed.strip_prefix("? ").map(str::trim_start) {
            Some(explicit) if explicit.starts_with(['|', '>']) => block = Some((indent, Vec::new())),
            Some(explicit) => keys.extend(yaml_key(explicit, true)),
            None if trimmed.starts_with(['#', ':']) => {}
            None => keys.extend(yaml_key(trimmed, false)),
        }
    }
    if let Some((_, lines)) = block {
        keys.push(block_text(&lines));
    }
    keys
}

fn block_text(lines: &[&str]) -> String {
    let content = lines.iter().filter(|l| !l.trim().is_empty());
    let cut = content.map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    let text: Vec<&str> = lines.iter().map(|l| l.get(cut..).unwrap_or_default()).collect();
    text.join("\n").trim_end_matches('\n').to_string()
}

fn yaml_key(line: &str, explicit: bool) -> Option<String> {
    let mut chars = line.chars();
    match chars.next()? {
        '\'' => {
            let mut key = String::new();
            loop {
                match chars.next()? {
                    '\'' if chars.clone().next() == Some('\'') => key.push(chars.next()?),
                    '\'' => return Some(key),
                    c => key.push(c),
                }
            }
        }
        '"' => {
            let mut key = String::new();
            loop {
                match chars.next()? {
                    '"' => return Some(key),
                    '\\' => key.push(yaml_escape(&mut chars)?),
                    c => key.push(c),
                }
            }
        }
        _ if explicit => Some(line.trim().to_string()),
        _ => {
            let end = line.find(": ").or_else(|| line.strip_suffix(':').map(str::len))?;
            Some(line[..end].trim().to_string())
        }
    }
}

fn yaml_escape(chars: &mut std::str::Chars) -> Option<char> {
    let hex = |chars: &mut std::str::Chars, n: usize| {
        let digits: String = chars.by_ref().take(n).collect();
        u32::from_str_radix(&digits, 16).ok().filter(|_| digits.len() == n).and_then(char::from_u32)
    };
    Some(match chars.next()? {
        '0' => '\0',
        'a' => '\x07',
        'b' => '\x08',
        't' | '\t' => '\t',
        'n' => '\n',
        'v' => '\x0b',
        'f' => '\x0c',
        'r' => '\r',
        'e' => '\x1b',
        'N' => '\u{85}',
        '_' => '\u{a0}',
        'L' => '\u{2028}',
        'P' => '\u{2029}',
        'x' => hex(chars, 2)?,
        'u' => hex(chars, 4)?,
        'U' => hex(chars, 8)?,
        c => c,
    })
}

fn shell_words(key: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = key.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => words.extend(word.take()),
            '#' if word.is_none() => {
                chars.by_ref().find(|c| *c == '\n');
            }
            '\\' => word.get_or_insert_default().extend(chars.next()),
            '\'' => word.get_or_insert_default().extend(chars.by_ref().take_while(|c| *c != '\'')),
            '"' => {
                let w = word.get_or_insert_default();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => w.extend(chars.next()),
                        c => w.push(c),
                    }
                }
            }
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

fn alias_words(key: &str) -> Vec<String> {
    let mut words = shell_words(key);
    if let Some(last) = words.last_mut() {
        last.truncate(last.find(' ').unwrap_or(last.len()));
    }
    words
}

pub fn alias_command(args: &[String], aliases: &[String]) -> bool {
    let pos = positionals(args);
    aliases.iter().any(|key| {
        let words = alias_words(key);
        !words.is_empty() && pos.len() >= words.len() && pos.iter().zip(&words).all(|(p, w)| p == w)
    })
}

fn gh_aliases() -> Vec<String> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = var("GH_CONFIG_DIR")
        .or_else(|| var("XDG_CONFIG_HOME").map(|d| d.join("gh")))
        .or_else(|| var("HOME").map(|d| d.join(".config").join("gh")));
    dir.and_then(|d| std::fs::read_to_string(d.join("config.yml")).ok()).map_or_else(Vec::new, |c| alias_keys(&c))
}

fn opens_browser(args: &[String]) -> bool {
    let mut positional = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        positional |= a == "--";
        let shorthands = a.strip_prefix('-').filter(|s| !s.starts_with('-')).unwrap_or_default();
        if a == "--web" || a.starts_with("--web=") || shorthands.split('R').next().is_some_and(|s| s.contains('w')) {
            return true;
        }
        if !positional && a.starts_with("--") && VALUE_FLAGS.contains(&a) {
            i += 1;
        }
        i += 1;
    }
    false
}

pub fn own_login_command(args: &[String]) -> bool {
    let pos = positionals(args);
    opens_browser(args)
        || match pos.as_slice() {
            ["repo", command, ..] => !ROUTED_REPO_COMMANDS.contains(command),
            ["repo"] => false,
            ["label", "clone", ..] => true,
            [command, ..] => !ROUTED_COMMANDS.contains(command),
            [] => false,
        }
}

fn unsized_flag(arg: &str) -> bool {
    arg.starts_with("--")
        && arg.len() > 2
        && !arg.contains('=')
        && !VALUE_FLAGS.contains(&arg)
        && !BOOL_FLAGS.contains(&arg)
        || arg.len() == 2 && arg.starts_with('-') && arg != "--" && !VALUE_FLAGS.contains(&arg)
}

fn selects_repo(arg: &str, repo_command: bool) -> bool {
    arg.starts_with("-R")
        || arg.starts_with("--repo")
        || url_repo(arg, &["pull", "issues"]).is_some()
        || repo_command && !matches!(repo_spec_owner(arg), Target::Unknown)
}

fn unsized_selector(args: &[String]) -> bool {
    let repo_command = positionals(args).first() == Some(&"repo");
    let before_dash: Vec<&str> = args.iter().map(String::as_str).take_while(|a| *a != "--").collect();
    before_dash.windows(2).any(|w| unsized_flag(w[0]) && selects_repo(w[1], repo_command))
}

pub fn args_owner(args: &[String], gh_repo: Option<&str>) -> Target {
    if unsized_selector(args) {
        return Target::Elsewhere;
    }
    match repo_argument(args) {
        Target::Unknown => {}
        t => return t,
    }
    if let Some(endpoint) = api_endpoint(args)
        && !has_placeholder(&endpoint)
    {
        match classify(&endpoint) {
            None => return Target::Elsewhere,
            Some(Some(segments)) => return literal_repo(segments),
            Some(None) => {}
        }
    }
    let mut last = None;
    let mut i = 0;
    while i < args.len() && args[i] != "--" {
        let a = &args[i];
        let spec = if a == "-R" || a == "--repo" {
            i += 1;
            args.get(i).map(String::as_str)
        } else if let Some(v) = a.strip_prefix("--repo=") {
            Some(v)
        } else if VALUE_FLAGS.contains(&a.as_str()) {
            i += 1;
            None
        } else {
            a.strip_prefix("-R").map(|v| v.strip_prefix('=').unwrap_or(v)).filter(|v| !v.is_empty())
        };
        last = spec.or(last);
        i += 1;
    }
    if let Some(spec) = last {
        return match repo_spec_owner(spec) {
            Target::Unknown => Target::Elsewhere,
            t => t,
        };
    }
    if let Some(spec) = gh_repo.filter(|s| !s.trim().is_empty()) {
        match repo_spec_owner(spec) {
            Target::Unknown => {}
            t => return t,
        }
    }
    let kinds = url_kinds(args);
    if let Some(target) = positionals(args).into_iter().find_map(|a| url_repo(a, kinds)) {
        return target;
    }
    Target::Unknown
}

pub fn with_api_name(target: Target, args: &[String]) -> Target {
    match api_endpoint(args) {
        Some(endpoint) => resolve_endpoint(&endpoint, target),
        None => target,
    }
}

fn url_kinds(args: &[String]) -> &'static [&'static str] {
    match positionals(args).first() {
        Some(&"pr") => &["pull"],
        Some(&"issue") => &["issues", "pull"],
        _ => &[],
    }
}

fn url_repo(arg: &str, kinds: &[&str]) -> Option<Target> {
    let lower = arg.to_ascii_lowercase();
    let after = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    let host_end = after.find('/')?;
    let authority = &after[..host_end];
    let host = host_kind(authority.rsplit_once('@').map_or(authority, |(_, h)| h), false);
    if host == Host::Other {
        return None;
    }
    let rest = &arg[arg.len() - after.len() + host_end + 1..];
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        [owner, name, kind, number, ..]
            if kinds.contains(kind) && is_owner(owner) && is_repo_name(name) && number.parse::<u64>().is_ok() =>
        {
            Some(if host == Host::GitHub { Target::repo(owner, Some(name)) } else { Target::Elsewhere })
        }
        _ => None,
    }
}

fn git_lines(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).stdin(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn git_out(args: &[&str]) -> Option<String> {
    git_lines(args).map(|s| s.trim().to_string())
}

fn remote_rank(name: &str) -> u8 {
    match name.to_ascii_lowercase().as_str() {
        "upstream" => 0,
        "github" => 1,
        "origin" => 2,
        _ => 3,
    }
}

pub fn cwd_owner() -> Target {
    let listed = git_out(&["remote", "-v"]).unwrap_or_default();
    let remotes: Vec<(String, String)> = listed
        .lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once('\t')?;
            let url = rest.strip_suffix(" (fetch)")?;
            Some((name.to_string(), url.to_string()))
        })
        .collect();
    if remotes.is_empty() {
        return Target::Unknown;
    }
    if remotes
        .iter()
        .any(|(_, url)| matches!(spec_host(url), Some(Host::Lookalike) | None) || remote_owner(url) == Target::Unknown)
    {
        return Target::Elsewhere;
    }
    let mut remotes: Vec<(String, Target)> =
        remotes.into_iter().map(|(name, url)| (name, remote_owner(&url))).collect();
    remotes.retain(|(_, t)| matches!(t, Target::Repo { .. }));
    remotes.sort_by(|(a, _), (b, _)| remote_rank(a).cmp(&remote_rank(b)).then_with(|| a.cmp(b)));
    let marks = git_out(&["config", "--get-regexp", r"^remote\..*\.gh-resolved$"]).unwrap_or_default();
    let mark = |remote: &str| {
        marks.lines().rev().find_map(|l| {
            let (key, value) = l.split_once(char::is_whitespace)?;
            (key.strip_prefix("remote.")?.strip_suffix(".gh-resolved")? == remote).then(|| value.trim().to_string())
        })
    };
    let chosen = remotes.iter().find_map(|(name, t)| mark(name).map(|value| (t, value)));
    match chosen {
        Some((_, value)) if value != "base" => match repo_spec_owner(&value) {
            Target::Unknown => Target::Elsewhere,
            t => t,
        },
        Some((t, _)) => t.clone(),
        None => remotes.into_iter().next().map_or(Target::Elsewhere, |(_, t)| t),
    }
}

pub fn checkout_owner() -> Target {
    let Some(names) = git_out(&["remote"]) else {
        return Target::Unknown;
    };
    let mut owners = Vec::new();
    let mut repos = Vec::new();
    for remote in names.lines().map(str::trim).filter(|n| !n.is_empty()) {
        for args in [&["remote", "get-url", "--all", remote][..], &["remote", "get-url", "--push", "--all", remote][..]]
        {
            for url in git_lines(args).unwrap_or_default().lines() {
                if !spec_path(url.trim()).hosted {
                    return Target::Unknown;
                }
                if let Target::Repo { owner, name } = remote_owner(url) {
                    owners.push(owner.to_ascii_lowercase());
                    repos.push(name.map(|n| n.to_ascii_lowercase()));
                }
            }
        }
    }
    owners.sort();
    owners.dedup();
    repos.sort();
    repos.dedup();
    match (owners.as_slice(), repos.as_slice()) {
        ([one], [Some(name)]) => Target::repo(one, Some(name)),
        ([one], _) => Target::repo(one, None),
        _ => Target::Unknown,
    }
}

fn other_repos(args: &[String]) -> Vec<Target> {
    let pos = positionals(args);
    let mut out: Vec<Target> = pos.iter().filter_map(|a| url_repo(a, &["pull", "issues"])).collect();
    if pos.starts_with(&["issue", "transfer"])
        && let Some(dest) = pos.get(3)
    {
        out.push(match repo_spec_owner(dest) {
            Target::Unknown => Target::Elsewhere,
            t => t,
        });
    }
    if pos.first() == Some(&"repo") {
        let before_dash: Vec<&String> = args.iter().take_while(|a| *a != "--").collect();
        for (i, arg) in before_dash.iter().enumerate() {
            let known_value = i > 0
                && VALUE_FLAGS.contains(&before_dash[i - 1].as_str())
                && !REPO_VALUED_FLAGS.contains(&before_dash[i - 1].as_str());
            let compact = ["-s", "-p"]
                .iter()
                .find_map(|f| arg.strip_prefix(f).filter(|v| !v.is_empty() && !arg.starts_with("--")))
                .map(|v| v.trim_start_matches('='));
            let attached =
                arg.split_once('=').filter(|(f, _)| REPO_VALUED_FLAGS.contains(f)).map(|(_, v)| v).or(compact);
            let arg = attached.unwrap_or(arg.as_str());
            if known_value || (attached.is_none() && arg.starts_with('-')) || !arg.contains('/') {
                continue;
            }
            match repo_spec_owner(arg) {
                Target::Unknown => {}
                t => out.push(t),
            }
        }
    }
    out.extend(api_other_paths(args).iter().map(|path| resolve_endpoint(path, Target::Elsewhere)));
    out
}

pub fn url_conflict(args: &[String], owner: &str) -> bool {
    other_repos(args).iter().any(|t| match t {
        Target::Repo { owner: o, .. } => !o.eq_ignore_ascii_case(owner),
        _ => true,
    })
}

pub fn named_repos(args: &[String], owner: &str, name: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = name.into_iter().map(str::to_string).collect();
    for t in other_repos(args) {
        if let Target::Repo { owner: o, name: Some(n) } = t
            && o.eq_ignore_ascii_case(owner)
            && !names.iter().any(|m| m.eq_ignore_ascii_case(&n))
        {
            names.push(n);
        }
    }
    names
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
    let text: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    if github_app::agent_session()
        && !github_app::token_in_env()
        && host_is_github()
        && !host_elsewhere(&text)
        && !own_login_command(&text)
        && !alias_command(&text, &gh_aliases())
    {
        let target = match args_owner(&text, std::env::var("GH_REPO").ok().as_deref()) {
            Target::Unknown => cwd_owner(),
            t => t,
        };
        let target = with_api_name(target, &text);
        let target = match target {
            Target::Repo { owner, .. } if url_conflict(&text, &owner) => Target::Elsewhere,
            t => t,
        };
        let (access, then) = if github_app::reviewer_session() {
            (github_app::Access::Read, "gh runs without GitHub credentials")
        } else {
            (github_app::Access::Full, "gh uses your own GitHub login")
        };
        if let Target::Repo { owner, name } = target {
            let names = named_repos(&text, &owner, name.as_deref());
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            match Config::load(&config::default_path()) {
                Err(e) => {
                    eprintln!("{}", github_app::fallback_line(&format!("{e:#}"), then))
                }
                Ok(cfg) => {
                    let cache = GithubApp::default_cache_path();
                    let now = jiff::Timestamp::now();
                    match github_app::route_with(cfg.github_app.as_ref(), cache, &owner, &names, now, access).await {
                        Route::App(token) => {
                            if let Some(w) = &token.warning {
                                eprintln!("inspan github-app: warning: {}", github_app::redact(w));
                            }
                            cmd.env("GH_TOKEN", token.token.expose());
                        }
                        Route::User(Some(reason)) => eprintln!("{}", github_app::fallback_line(&reason, then)),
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
