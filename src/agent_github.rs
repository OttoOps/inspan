use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};

use crate::config::{self, Config};
use crate::github_app::{self, GithubApp, Level, Need, Route, is_owner, is_repo_name};

pub const HELPER_KEY: &str = "credential.https://github.com.helper";
pub const GIST_HELPER_KEY: &str = "credential.https://gist.github.com.helper";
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

const REPO_VALUED_FLAGS: &[&str] = &["template", "source"];

fn positional_indices(args: &[String]) -> Vec<usize> {
    let dash = args.iter().position(|a| a == "--").unwrap_or(args.len());
    (0..args.len()).filter(|&i| i > dash || i < dash && !args[i].starts_with('-')).collect()
}

pub fn positionals(args: &[String]) -> Vec<&str> {
    positional_indices(args).into_iter().map(|i| args[i].as_str()).collect()
}

fn flag_values<'a>(args: &'a [String], name: &'a str) -> impl Iterator<Item = &'a str> {
    args.iter()
        .take_while(|a| *a != "--")
        .filter_map(move |a| a.strip_prefix("--")?.strip_prefix(name)?.strip_prefix('='))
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
    let endpoint = positional_indices(args).get(1).copied();
    let dash = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let values = args.iter().enumerate().filter(|(i, _)| Some(*i) != endpoint && *i != dash).map(|(i, a)| {
        let value = a.strip_prefix("--").and_then(|f| f.split_once('=')).map(|(_, v)| v);
        value.filter(|_| i < dash).unwrap_or(a)
    });
    values.filter(|a| has_placeholder(a) || classify(a) != Some(None)).map(str::to_string).collect()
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhKind {
    Command,
    Alias,
    ShellAlias,
    Extension,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Takes {
    Value,
    Optional(String),
    Unsized,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhFlag {
    pub short: Option<char>,
    pub long: String,
    pub takes: Takes,
}

impl GhFlag {
    fn new(short: Option<char>, long: &str, takes: Takes) -> GhFlag {
        GhFlag { short, long: long.to_string(), takes }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhCommand {
    pub path: Vec<String>,
    pub kind: GhKind,
    pub aliases: Vec<String>,
    pub flags: Option<Vec<GhFlag>>,
}

fn flag_line(line: &str) -> Option<GhFlag> {
    let text = line.trim_start();
    let (short, rest) = match text.as_bytes() {
        [b'-', c, b',', b' ', b'-', b'-', ..] if c.is_ascii_graphic() && *c != b'-' => {
            (Some(char::from(*c)), &text[6..])
        }
        [b'-', b'-', ..] => (None, &text[2..]),
        _ => return None,
    };
    let (long, rest) = rest.split_at(rest.find([' ', '[']).unwrap_or(rest.len()));
    let default = |d: &str| match d {
        "true|false" => "true".to_string(),
        d => d.strip_prefix('"').and_then(|d| d.strip_suffix('"')).unwrap_or(d).to_string(),
    };
    let (takes, rest) = if let Some(r) = rest.strip_prefix("[=") {
        let close = r.find(']')?;
        (Takes::Optional(default(&r[..close])), &r[close + 1..])
    } else if let Some(r) = rest.strip_prefix(' ').filter(|r| !r.is_empty() && !r.starts_with(' ')) {
        let (varname, after) = r.split_at(r.find(' ').unwrap_or(r.len()));
        match varname.split_once("[=") {
            Some((_, d)) => (Takes::Optional(default(d.strip_suffix(']')?)), after),
            None => (Takes::Value, after),
        }
    } else {
        (Takes::Unsized, rest)
    };
    (!long.is_empty() && (rest.is_empty() || rest.starts_with("  "))).then(|| GhFlag::new(short, long, takes))
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let (hashes, rest) = line.split_once(' ')?;
    (hashes.len() >= 2 && hashes.bytes().all(|b| b == b'#')).then(|| (hashes.len() - 1, rest))
}

pub fn gh_reference(text: &str) -> Option<Vec<GhCommand>> {
    let mut commands: Vec<GhCommand> = Vec::new();
    let bare_bools = !text.contains("[=true|false]");
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim_start().starts_with('-')
            && let Some(command) = commands.last_mut()
        {
            match (flag_line(line), command.flags.as_mut()) {
                (Some(GhFlag { takes: Takes::Unsized, short, long }), Some(flags)) if bare_bools => {
                    flags.push(GhFlag { takes: Takes::Optional("true".into()), short, long })
                }
                (Some(flag), Some(flags)) => flags.push(flag),
                (None, _) => command.flags = None,
                _ => {}
            }
            continue;
        }
        if line == "Aliases" {
            let list = lines.by_ref().find(|l| !l.trim().is_empty())?;
            let command = commands.last_mut()?;
            for entry in list.trim().split(", ") {
                let alias = entry.rsplit(' ').next().filter(|a| !a.is_empty())?;
                if !command.aliases.iter().any(|a| a == alias) {
                    command.aliases.push(alias.to_string());
                }
            }
            continue;
        }
        let Some((depth, rest)) = heading(line) else { continue };
        let mut words = rest.split(' ');
        if words.next() != Some("gh") {
            return None;
        }
        let path: Vec<String> = words.take(depth).map(str::to_string).collect();
        if path.len() < depth || path.iter().any(String::is_empty) {
            return None;
        }
        if depth > 1 && !commands.iter().any(|c| c.path == path[..depth - 1]) {
            return None;
        }
        while lines.peek().is_some_and(|l| l.trim().is_empty()) {
            lines.next();
        }
        let short =
            lines.next_if(|l| heading(l).is_none() && *l != "Aliases" && flag_line(l).is_none()).unwrap_or_default();
        let kind = if short.starts_with("Alias for \"") {
            GhKind::Alias
        } else if short.starts_with("Shell alias for \"") {
            GhKind::ShellAlias
        } else if short.starts_with("Extension ") {
            GhKind::Extension
        } else {
            GhKind::Command
        };
        commands.push(GhCommand { path, kind, aliases: Vec::new(), flags: Some(Vec::new()) });
    }
    commands.iter().any(|c| c.path == ["pr", "view"] && c.kind == GhKind::Command).then_some(commands)
}

pub fn gh_alias_list(text: &str) -> Option<Vec<(String, String)>> {
    use saphyr_parser::{Event, Parser};
    let mut scalars = Vec::new();
    let mut depth = 0;
    for event in Parser::new_from_str(text) {
        match event.ok()?.0 {
            Event::Nothing | Event::StreamStart | Event::StreamEnd | Event::DocumentStart(_) | Event::DocumentEnd => {}
            Event::MappingStart(0, None) if depth == 0 => depth = 1,
            Event::MappingEnd if depth == 1 => depth = 2,
            Event::Scalar(value, _, 0, None) if depth == 1 => scalars.push(value.into_owned()),
            _ => return None,
        }
    }
    Some(scalars.chunks(2).filter_map(|p| Some((p.first()?.clone(), p.get(1)?.clone()))).collect())
}

fn shell_words(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => words.extend(word.take()),
            '#' if word.is_none() => {
                chars.by_ref().find(|c| *c == '\n');
            }
            '\\' => word.get_or_insert_default().push(chars.next()?),
            '\'' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => w.push(c),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => w.push(chars.next()?),
                        c => w.push(c),
                    }
                }
            }
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

fn alias_words(key: &str) -> Option<Vec<String>> {
    let mut words = shell_words(key)?;
    let last = words.last_mut()?;
    last.truncate(last.find(' ').unwrap_or(last.len()));
    Some(words)
}

fn child<'a>(commands: &'a [GhCommand], parent: &[String], word: &str) -> Result<Option<&'a GhCommand>, ()> {
    let mut found = commands.iter().filter(|c| {
        c.path.len() == parent.len() + 1
            && c.path.starts_with(parent)
            && (c.path.last().is_some_and(|n| n == word) || c.aliases.iter().any(|a| a == word))
    });
    let Some(first) = found.next() else { return Ok(None) };
    if found.all(|c| c.path == first.path && c.kind == first.kind) { Ok(Some(first)) } else { Err(()) }
}

fn canonical_words(commands: &[GhCommand], words: &[String]) -> Vec<String> {
    let mut path: Vec<String> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        match child(commands, &path, word) {
            Ok(Some(c)) if c.kind == GhKind::Command => path.clone_from(&c.path),
            _ => {
                path.extend(words[i..].iter().cloned());
                break;
            }
        }
    }
    path
}

fn alias_expansion(commands: &[GhCommand], aliases: &[(String, String)], path: &[String]) -> Option<String> {
    let mut values = aliases.iter().filter_map(|(key, value)| {
        let words = alias_words(key)?;
        let (name, parent) = words.split_last()?;
        let mut key_path = canonical_words(commands, parent);
        key_path.push(name.clone());
        (key_path == path).then_some(value)
    });
    let first = values.next()?;
    values.all(|v| v == first).then(|| first.clone()).filter(|v| !v.starts_with('!'))
}

fn suspected_alias(commands: &[GhCommand], aliases: &[(String, String)], args: &[String]) -> bool {
    let pos = positionals(args);
    aliases.iter().any(|(key, _)| {
        let Some(words) = alias_words(key) else { return false };
        let words = canonical_words(commands, &words);
        pos.len() >= words.len() && pos.iter().zip(&words).all(|(p, w)| p == w)
    })
}

fn expand_alias(expansion: &str, args: &[String]) -> Option<Vec<String>> {
    let mut expansion = expansion.to_string();
    let mut extra = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        if expansion.contains('$') {
            expansion = expansion.replace(&format!("${}", i + 1), arg);
        } else {
            extra.push(arg.clone());
        }
    }
    if expansion.as_bytes().windows(2).any(|w| w[0] == b'$' && w[1].is_ascii_digit()) {
        return None;
    }
    let mut words = shell_words(&expansion)?;
    words.extend(extra);
    Some(words)
}

const HIDDEN_FLAGS: &[(&[&str], &str)] = &[
    (&["issue", "delete"], "confirm"),
    (&["label", "delete"], "confirm"),
    (&["repo", "archive"], "confirm"),
    (&["repo", "delete"], "confirm"),
    (&["repo", "rename"], "confirm"),
    (&["repo", "unarchive"], "confirm"),
];

fn flag_table(command: Option<&GhCommand>) -> Option<Vec<GhFlag>> {
    let on = || Takes::Optional("true".into());
    let mut flags = match command {
        None => vec![GhFlag::new(None, "version", on())],
        Some(c) => c.flags.clone()?,
    };
    if !flags.iter().any(|f| f.long == "help") {
        flags.push(GhFlag::new(None, "help", on()));
    }
    if let Some(c) = command {
        if repo_override(&c.path) && !flags.iter().any(|f| f.long == "repo" || f.short == Some('R')) {
            flags.push(GhFlag::new(Some('R'), "repo", Takes::Value));
        }
        let hidden = HIDDEN_FLAGS.iter().filter(|(path, _)| c.path.iter().eq(path.iter()));
        flags.extend(hidden.map(|(_, long)| GhFlag::new(None, long, on())));
    }
    Some(flags)
}

fn first_word(args: &[String], flags: &[GhFlag]) -> Option<Option<usize>> {
    let valued = |flag: Option<&GhFlag>| match flag.map(|f| &f.takes) {
        None | Some(Takes::Value) => Some(true),
        Some(Takes::Optional(_)) => Some(false),
        Some(Takes::Unsized) => None,
    };
    let mut i = 0;
    while i < args.len() {
        let s = args[i].as_str();
        if s == "--" {
            return Some(None);
        }
        let skips = if let Some(name) = s.strip_prefix("--").filter(|_| !s.contains('=')) {
            valued(flags.iter().find(|f| f.long == name))?
        } else if s.len() == 2 && s.starts_with('-') && !s.contains('=') {
            valued(flags.iter().find(|f| f.short.is_some_and(|c| s.ends_with(c))))?
        } else if !s.is_empty() && !s.starts_with('-') {
            return Some(Some(i));
        } else {
            false
        };
        i += if skips { 2 } else { 1 };
    }
    Some(None)
}

struct Found<'a> {
    command: &'a GhCommand,
    rest: Vec<String>,
    run: Vec<String>,
}

fn find<'a>(commands: &'a [GhCommand], args: &[String]) -> Option<Found<'a>> {
    let mut run = args.to_vec();
    let mut rest: Vec<(usize, String)> = args.iter().cloned().enumerate().collect();
    let mut command: Option<&GhCommand> = None;
    while command.is_none_or(|c| c.kind == GhKind::Command) {
        let words: Vec<String> = rest.iter().map(|(_, a)| a.clone()).collect();
        let Some(at) = first_word(&words, &flag_table(command)?)? else { break };
        let parent = command.map_or(&[][..], |c| &c.path[..]);
        let Some(found) = child(commands, parent, &words[at]).ok()? else { break };
        let (index, _) = rest.remove(at);
        if found.kind == GhKind::Command {
            run[index].clone_from(found.path.last()?);
        }
        command = Some(found);
    }
    let command = command?;
    let group = commands.iter().any(|c| c.path.len() > command.path.len() && c.path.starts_with(&command.path));
    let rest = rest.into_iter().map(|(_, a)| a).collect();
    (!group || command.kind != GhKind::Command).then_some(Found { command, rest, run })
}

struct Leaf {
    positionals: Vec<String>,
    flags: Vec<(String, String)>,
    dash: Option<usize>,
}

fn parse_leaf(command: &GhCommand, rest: &[String]) -> Option<Leaf> {
    let table = flag_table(Some(command))?;
    let mut positionals = Vec::new();
    let mut flags = Vec::new();
    let mut dash = None;
    let mut args = rest.iter();
    while let Some(s) = args.next() {
        if s.len() < 2 || !s.starts_with('-') {
            positionals.push(s.clone());
        } else if s == "--" {
            dash = Some(positionals.len());
            positionals.extend(args.by_ref().cloned());
        } else if let Some(body) = s.strip_prefix("--") {
            if body.starts_with(['-', '=']) {
                return None;
            }
            let (name, inline) = body.split_once('=').map_or((body, None), |(n, v)| (n, Some(v)));
            let flag = table.iter().find(|f| f.long == name)?;
            let value = match (inline, &flag.takes) {
                (_, Takes::Unsized) => return None,
                (Some(v), _) => v.to_string(),
                (None, Takes::Optional(d)) => d.clone(),
                (None, Takes::Value) => args.next()?.clone(),
            };
            flags.push((flag.long.clone(), value));
        } else {
            let mut shorts = &s[1..];
            while let Some(c) = shorts.chars().next() {
                if shorts.starts_with("test.") {
                    break;
                }
                let flag = table.iter().find(|f| f.short == Some(c))?;
                let tail = &shorts[c.len_utf8()..];
                let value = match (&flag.takes, tail.strip_prefix('=')) {
                    (Takes::Unsized, _) => return None,
                    (_, Some(v)) if !v.is_empty() => {
                        shorts = "";
                        v.to_string()
                    }
                    (Takes::Optional(d), _) => {
                        shorts = tail;
                        d.clone()
                    }
                    (Takes::Value, _) if !tail.is_empty() => {
                        shorts = "";
                        tail.to_string()
                    }
                    (Takes::Value, _) => {
                        shorts = "";
                        args.next()?.clone()
                    }
                };
                flags.push((flag.long.clone(), value));
            }
        }
    }
    Some(Leaf { positionals, flags, dash })
}

fn view_of(path: &[String], leaf: Leaf) -> Vec<String> {
    let mut view = path.to_vec();
    view.extend(leaf.flags.into_iter().map(|(name, value)| format!("--{name}={value}")));
    let dashy = leaf.positionals.iter().position(|p| p.starts_with('-'));
    let dash = leaf.dash.into_iter().chain(dashy).min();
    for (i, p) in leaf.positionals.into_iter().enumerate() {
        if Some(i) == dash {
            view.push("--".into());
        }
        view.push(p);
    }
    view
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhArgs {
    pub run: Vec<String>,
    pub view: Vec<String>,
}

pub fn gh_args(args: &[String], commands: &[GhCommand], aliases: &[(String, String)]) -> Option<GhArgs> {
    let mut found = find(commands, args)?;
    if found.command.kind == GhKind::Alias {
        let expanded = expand_alias(&alias_expansion(commands, aliases, &found.command.path)?, &found.rest)?;
        found = find(commands, &expanded)?;
    }
    if found.command.kind != GhKind::Command {
        return None;
    }
    let view = view_of(&found.command.path, parse_leaf(found.command, &found.rest)?);
    (!suspected_alias(commands, aliases, &view)).then_some(GhArgs { run: found.run, view })
}

async fn ask_gh(real: &Path, args: &[&str], deadline: tokio::time::Instant) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(real);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .env_remove("GH_FORCE_TTY")
        .env_remove("CLICOLOR_FORCE")
        .env("GH_TELEMETRY", "disabled")
        .env("GH_PAGER", "cat")
        .env("NO_COLOR", "1")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1");
    let said = format!("gh {}", args.join(" "));
    let out = tokio::time::timeout_at(deadline, cmd.output())
        .await
        .map_err(|_| format!("{said} ran past the link's 10 seconds"))?
        .map_err(|e| format!("{said} could not run: {e}"))?;
    if !out.status.success() {
        return Err(format!("{said} failed ({})", out.status));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{said} printed text that is not UTF-8"))
}

const GH_TABLE_VERSION: &str = "2.106.1";

async fn gh_version(real: &Path) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let text = ask_gh(real, &["--version"], deadline).await?;
    text.lines()
        .next()
        .and_then(|line| line.strip_prefix("gh version "))
        .and_then(|rest| rest.split_whitespace().next())
        .map(str::to_string)
        .ok_or_else(|| "gh --version printed a form the link cannot read".to_string())
}

const PROBES: &[&str] = &["alias", "reference"];

pub fn takes_a_probe(key: &str) -> bool {
    alias_words(key).is_some_and(|words| matches!(words.as_slice(), [name] if PROBES.contains(&name.as_str())))
}

pub fn alias_target(args: &[String], commands: &[GhCommand], aliases: &[(String, String)]) -> Option<Vec<String>> {
    let found = find(commands, args)?;
    if found.command.kind != GhKind::Alias {
        return None;
    }
    expand_alias(&alias_expansion(commands, aliases, &found.command.path)?, &found.rest)
}

const ALIAS_HOPS: usize = 8;

fn listed_alias(args: &[String], commands: &[GhCommand], aliases: &[(String, String)]) -> Option<Vec<String>> {
    let lead = args.iter().take_while(|a| !a.starts_with('-')).count();
    let built_in = |words: &[String]| {
        let path = canonical_words(commands, words);
        commands.iter().any(|c| c.kind != GhKind::Alias && c.path == path)
    };
    let (taken, value) = aliases
        .iter()
        .filter(|(_, value)| !value.starts_with('!'))
        .filter_map(|(key, value)| {
            let words = alias_words(key)?;
            (words.len() <= lead && words[..] == args[..words.len()] && !built_in(&words))
                .then_some((words.len(), value))
        })
        .max_by_key(|(taken, _)| *taken)?;
    expand_alias(value, &args[taken..])
}

pub fn alias_chain(args: &[String], commands: &[GhCommand], aliases: &[(String, String)]) -> Vec<Vec<String>> {
    let mut chain: Vec<Vec<String>> = Vec::new();
    while chain.len() < ALIAS_HOPS {
        let current = chain.last().map_or(args, Vec::as_slice);
        let Some(next) = alias_target(current, commands, aliases).or_else(|| listed_alias(current, commands, aliases))
        else {
            break;
        };
        chain.push(next);
    }
    chain
}

fn takes_no_refresh(commands: &[GhCommand]) -> bool {
    commands.iter().any(|c| {
        c.path.iter().eq(["auth", "status"].iter())
            && c.flags.as_ref().is_some_and(|flags| flags.iter().any(|f| f.long == "no-refresh"))
    })
}

struct Expanded {
    no_refresh: bool,
    aliases: Vec<Vec<String>>,
    routed: Result<Option<GhArgs>, String>,
}

async fn routed_args(real: &Path, args: &[String]) -> Result<Expanded, String> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let aliases = gh_alias_list(&ask_gh(real, &["alias", "list"], deadline).await?)
        .ok_or("gh alias list printed a form the link cannot read")?;
    if let Some((key, _)) = aliases.iter().find(|(key, _)| takes_a_probe(key)) {
        return Err(format!("the gh alias {key:?} can take the place of gh alias or gh reference"));
    }
    let commands = match ask_gh(real, &["reference"], deadline).await {
        Ok(text) => gh_reference(&text).ok_or_else(|| "gh reference printed a form the link cannot read".to_string()),
        Err(why) => Err(why),
    };
    let Ok(commands) = commands else {
        return Ok(Expanded {
            no_refresh: false,
            aliases: alias_chain(args, &[], &aliases),
            routed: commands.map(|_| None),
        });
    };
    Ok(Expanded {
        no_refresh: takes_no_refresh(&commands),
        aliases: alias_chain(args, &commands, &aliases),
        routed: Ok(gh_args(args, &commands, &aliases)),
    })
}

fn opens_browser(args: &[String]) -> bool {
    flag_values(args, "web").next().is_some()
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

const ACCOUNT_AUTH_COMMANDS: &[&str] = &["login", "logout", "refresh", "setup-git", "switch", "token"];

fn shows_token(args: &[String]) -> bool {
    args.iter().take_while(|a| *a != "--").any(|a| match a.strip_prefix("--") {
        Some(long) => long == "show-token" || long.starts_with("show-token="),
        None => a.strip_prefix('-').is_some_and(|shorts| shorts.chars().take_while(|&c| c != 'h').any(|c| c == 't')),
    })
}

fn is_false(value: &str) -> bool {
    matches!(value, "0" | "f" | "F" | "false" | "FALSE" | "False")
}

fn user_secret(args: &[String]) -> bool {
    parse_flags(args, SECRET_FLAGS).map_or_else(
        || {
            args.iter()
                .take_while(|a| *a != "--")
                .any(|a| a == "--user" || a.strip_prefix("--user=").is_some_and(|v| !is_false(v)))
        },
        |parsed| parsed.has("user"),
    )
}

const STATUS_VALUE_FLAGS: &[&str] = &["-h", "--hostname", "--jq", "--json", "--template"];

pub fn no_refresh_at(args: &[String]) -> Option<usize> {
    let status = |words: Vec<&str>| matches!(words.as_slice(), ["auth", "status", ..]);
    if !status(positionals(args)) && !status(command_words(args)) {
        return None;
    }
    let mut set = false;
    let mut at = 0;
    while at < args.len() {
        let a = args[at].as_str();
        match a.strip_prefix("--no-refresh") {
            _ if a == "--" => break,
            Some("") => set = true,
            Some(v) if v.starts_with('=') => set = !is_false(&v[1..]),
            _ if STATUS_VALUE_FLAGS.contains(&a) => at += 1,
            _ => {}
        }
        at += 1;
    }
    (!set).then_some(at.min(args.len()))
}

const REPO_LIST_VALUE_FLAGS: &[&str] =
    &["-q", "--jq", "--json", "-l", "--language", "-L", "--limit", "-t", "--template", "--topic", "--visibility"];

fn ownerless_repo_list(args: &[String]) -> bool {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut found = args.clone();
    for bools in [&["help", "version"][..], &["help"]] {
        if let Some(at) = first_command_word(&found, bools) {
            found.remove(at);
        }
    }
    let skipped: Vec<&str> = repo_list_words(&args).into_iter().skip(2).collect();
    [skipped, repo_list_words(&found)].iter().any(|owners| owners.iter().all(|o| o.is_empty()))
}

fn repo_list_words<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut words = Vec::new();
    let mut rest = args.iter();
    while let Some(&a) = rest.next() {
        if a == "--" {
            words.extend(rest.by_ref());
        } else if REPO_LIST_VALUE_FLAGS.contains(&a) {
            rest.next();
        } else if !a.starts_with('-') || a == "-" {
            words.push(a);
        }
    }
    words
}

fn config_key(args: &[String]) -> Option<&str> {
    let mut words = Vec::new();
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        if a == "--" {
            words.extend(rest.by_ref().map(String::as_str));
        } else if a == "-h" || a == "--host" {
            rest.next();
        } else if !a.starts_with('-') {
            words.push(a.as_str());
        }
    }
    words.get(2).copied()
}

fn command_words(args: &[String]) -> Vec<&str> {
    let mut words = Vec::new();
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.strip_prefix("--") {
            Some("") => break,
            Some(long) if !long.contains('=') && !matches!(long, "help" | "version") => {
                rest.next();
            }
            None if a.len() == 2 && a.starts_with('-') => {
                rest.next();
            }
            None if !a.starts_with('-') => words.push(a.as_str()),
            _ => {}
        }
    }
    words
}

const GH_COMMANDS: &[&str] = &[
    "a11y",
    "accessibility",
    "actions",
    "agent",
    "agent-task",
    "agent-tasks",
    "agents",
    "alias",
    "api",
    "at",
    "attestation",
    "auth",
    "browse",
    "cache",
    "codespace",
    "completion",
    "config",
    "copilot",
    "credits",
    "cs",
    "discussion",
    "environment",
    "event",
    "exit-codes",
    "ext",
    "extension",
    "extensions",
    "formatting",
    "gist",
    "gpg-key",
    "help",
    "issue",
    "label",
    "licenses",
    "mintty",
    "org",
    "pr",
    "preview",
    "project",
    "reference",
    "release",
    "repo",
    "rs",
    "ruleset",
    "run",
    "search",
    "secret",
    "send-telemetry",
    "skill",
    "skills",
    "ssh-key",
    "status",
    "telemetry",
    "variable",
    "version",
    "workflow",
];

const GH_GROUP_ALIASES: &[(&str, &str)] = &[
    ("at", "attestation"),
    ("cs", "codespace"),
    ("ext", "extension"),
    ("extensions", "extension"),
    ("rs", "ruleset"),
    ("skills", "skill"),
];

const GH_GROUPS: &[(&str, &[&str])] = &[
    ("actions", &[]),
    ("alias", &["delete", "import", "list", "ls", "set"]),
    ("attestation", &["download", "inspect", "trusted-root", "verify"]),
    ("auth", &["git-credential", "login", "logout", "refresh", "setup-git", "status", "switch", "token"]),
    ("cache", &["delete", "list", "ls"]),
    (
        "codespace",
        &[
            "code", "cp", "create", "delete", "edit", "jupyter", "list", "logs", "ls", "ports", "rebuild", "select",
            "ssh", "stop", "view",
        ],
    ),
    ("config", &["clear-cache", "get", "list", "ls", "set"]),
    ("discussion", &["comment", "create", "edit", "list", "ls", "view"]),
    ("environment", &[]),
    ("event", &["listen", "subscription"]),
    ("event subscription", &["create", "delete", "list", "ls", "view"]),
    ("exit-codes", &[]),
    ("extension", &["browse", "create", "exec", "install", "list", "ls", "remove", "search", "uninstall", "upgrade"]),
    ("formatting", &[]),
    ("gist", &["clone", "create", "delete", "edit", "list", "ls", "new", "rename", "view"]),
    ("gpg-key", &["add", "delete", "list", "ls"]),
    (
        "issue",
        &[
            "artifact", "close", "comment", "create", "delete", "develop", "edit", "list", "lock", "ls", "new", "pin",
            "reopen", "status", "transfer", "unlock", "unpin", "view",
        ],
    ),
    ("issue artifact", &["create", "delete", "download", "edit", "list", "ls", "new", "view"]),
    ("label", &["clone", "create", "delete", "edit", "list", "ls"]),
    ("mintty", &[]),
    ("org", &["list", "ls"]),
    (
        "pr",
        &[
            "checkout",
            "checks",
            "close",
            "co",
            "comment",
            "create",
            "diff",
            "edit",
            "list",
            "lock",
            "ls",
            "merge",
            "new",
            "ready",
            "reopen",
            "revert",
            "review",
            "status",
            "unlock",
            "update-branch",
            "view",
        ],
    ),
    ("preview", &["prompter"]),
    (
        "project",
        &[
            "close",
            "copy",
            "create",
            "delete",
            "edit",
            "field-create",
            "field-delete",
            "field-list",
            "item-add",
            "item-archive",
            "item-create",
            "item-delete",
            "item-edit",
            "item-list",
            "link",
            "list",
            "ls",
            "mark-template",
            "unlink",
            "view",
        ],
    ),
    ("reference", &[]),
    (
        "release",
        &[
            "create",
            "delete",
            "delete-asset",
            "download",
            "edit",
            "list",
            "ls",
            "new",
            "upload",
            "verify",
            "verify-asset",
            "view",
        ],
    ),
    (
        "repo",
        &[
            "archive",
            "autolink",
            "clone",
            "create",
            "credits",
            "delete",
            "deploy-key",
            "edit",
            "fork",
            "gitignore",
            "license",
            "list",
            "ls",
            "new",
            "read-dir",
            "read-file",
            "rename",
            "set-default",
            "sync",
            "unarchive",
            "view",
        ],
    ),
    ("repo autolink", &["create", "delete", "list", "ls", "new", "view"]),
    ("repo deploy-key", &["add", "delete", "list", "ls"]),
    ("repo gitignore", &["list", "ls", "view"]),
    ("repo license", &["list", "ls", "view"]),
    ("ruleset", &["check", "list", "ls", "view"]),
    ("run", &["cancel", "delete", "download", "list", "ls", "rerun", "view", "watch"]),
    ("search", &["code", "commits", "issues", "prs", "repos"]),
    ("secret", &["delete", "list", "ls", "remove", "set"]),
    ("skill", &["add", "install", "list", "ls", "preview", "publish", "search", "show", "update"]),
    ("ssh-key", &["add", "delete", "list", "ls"]),
    ("telemetry", &[]),
    ("variable", &["delete", "get", "list", "ls", "remove", "set"]),
    ("workflow", &["disable", "enable", "list", "ls", "run", "view"]),
];

fn unknown_command(args: &[String]) -> Option<String> {
    let lists = [found_words(args, &["help", "version"]), found_words(args, &["help"]), positionals(args)];
    lists.iter().find_map(|words| unknown_in(words))
}

fn found_words<'a>(args: &'a [String], root_bools: &[&str]) -> Vec<&'a str> {
    let mut rest: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut words = Vec::new();
    while let Some(at) = first_command_word(&rest, if words.is_empty() { root_bools } else { &["help"] }) {
        words.push(rest.remove(at));
    }
    words
}

fn first_command_word(args: &[&str], bools: &[&str]) -> Option<usize> {
    let mut at = 0;
    while let Some(&a) = args.get(at) {
        let takes_value = !a.contains('=')
            && match a.strip_prefix("--") {
                Some(long) => !bools.contains(&long),
                None => a.len() == 2 && a.starts_with('-'),
            };
        match a {
            "--" => return None,
            _ if takes_value => at += 2,
            _ if !a.is_empty() && !a.starts_with('-') => return Some(at),
            _ => at += 1,
        }
    }
    None
}

fn unknown_in(words: &[&str]) -> Option<String> {
    let words: Vec<&str> = words.iter().copied().filter(|w| !w.is_empty()).collect();
    let first = *words.first()?;
    if !GH_COMMANDS.contains(&first) {
        return Some(first.to_string());
    }
    let mut group =
        GH_GROUP_ALIASES.iter().find(|(alias, _)| *alias == first).map_or(first, |(_, name)| name).to_string();
    for (at, word) in words.iter().enumerate().skip(1) {
        let (_, subcommands) = GH_GROUPS.iter().find(|(name, _)| *name == group)?;
        if !subcommands.contains(word) {
            return Some(words[..=at].join(" "));
        }
        group = format!("{group} {word}");
    }
    None
}

pub fn refused_command(args: &[String]) -> Option<String> {
    let flag = |a: &String| a.starts_with('-') && !a.contains('=');
    let dense: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|&(at, a)| !a.is_empty() || at.checked_sub(1).is_some_and(|before| flag(&args[before])))
        .map(|(_, a)| a.clone())
        .collect();
    [args, &dense]
        .into_iter()
        .find_map(|args| refused_in(&positionals(args), args).or_else(|| refused_in(&command_words(args), args)))
        .or_else(|| [&["help", "version"][..], &["help"]].iter().find_map(|b| refused_in(&found_words(args, b), args)))
}

fn refused_in(pos: &[&str], args: &[String]) -> Option<String> {
    let refused = match pos {
        ["auth", "status", ..] => shows_token(args),
        ["config", "get", ..] => config_key(args) == Some("oauth_token"),
        ["config", "set", ..] => matches!(config_key(args), Some("oauth_token" | "user")),
        ["repo", "list" | "ls", ..] => ownerless_repo_list(args),
        ["agent-task" | "agent-tasks" | "agent" | "agents", ..] => true,
        ["secret", ..] => user_secret(args),
        ["auth", "git-credential", op, ..] => !matches!(*op, "store" | "erase"),
        ["auth", "git-credential"] => true,
        ["auth", command, ..] => ACCOUNT_AUTH_COMMANDS.contains(command),
        ["ssh-key" | "gpg-key" | "gist" | "codespace" | "cs", ..] => true,
        _ => false,
    };
    refused.then(|| format!("gh {}", pos[..pos.len().min(2)].join(" ")))
}

type FlagSpec = (char, &'static str, bool);

const NO_SHORT: char = ' ';

const SECRET_FLAGS: &[FlagSpec] = &[
    ('R', "repo", true),
    ('a', "app", true),
    ('e', "env", true),
    ('o', "org", true),
    ('u', "user", false),
    ('q', "jq", true),
    (NO_SHORT, "json", true),
    ('t', "template", true),
    ('b', "body", true),
    ('f', "env-file", true),
    (NO_SHORT, "no-repos-selected", false),
    (NO_SHORT, "no-store", false),
    ('r', "repos", true),
    ('v', "visibility", true),
];

const VARIABLE_FLAGS: &[FlagSpec] = &[
    ('R', "repo", true),
    ('e', "env", true),
    ('o', "org", true),
    ('q', "jq", true),
    (NO_SHORT, "json", true),
    ('t', "template", true),
    ('b', "body", true),
    ('f', "env-file", true),
    ('r', "repos", true),
    ('v', "visibility", true),
];

const RULESET_FLAGS: &[FlagSpec] = &[
    ('R', "repo", true),
    (NO_SHORT, "default", false),
    ('L', "limit", true),
    ('o', "org", true),
    ('p', "parents", false),
];

const ATTESTATION_FLAGS: &[FlagSpec] = &[
    ('R', "repo", true),
    ('o', "owner", true),
    ('d', "digest-alg", true),
    (NO_SHORT, "hostname", true),
    ('L', "limit", true),
    (NO_SHORT, "predicate-type", true),
    ('b', "bundle", true),
    (NO_SHORT, "bundle-from-oci", false),
    (NO_SHORT, "cert-identity", true),
    ('i', "cert-identity-regex", true),
    (NO_SHORT, "cert-oidc-issuer", true),
    (NO_SHORT, "custom-trusted-root", true),
    (NO_SHORT, "deny-self-hosted-runners", false),
    (NO_SHORT, "format", true),
    ('q', "jq", true),
    (NO_SHORT, "no-public-good", false),
    (NO_SHORT, "signer-digest", true),
    (NO_SHORT, "signer-repo", true),
    (NO_SHORT, "signer-workflow", true),
    (NO_SHORT, "source-digest", true),
    (NO_SHORT, "source-ref", true),
    ('t', "template", true),
];

const REPO_CREATE_FLAGS: &[FlagSpec] = &[
    (NO_SHORT, "add-readme", false),
    ('c', "clone", false),
    ('d', "description", true),
    (NO_SHORT, "disable-issues", false),
    (NO_SHORT, "disable-wiki", false),
    ('g', "gitignore", true),
    ('h', "homepage", true),
    (NO_SHORT, "include-all-branches", false),
    (NO_SHORT, "internal", false),
    ('l', "license", true),
    (NO_SHORT, "private", false),
    (NO_SHORT, "public", false),
    (NO_SHORT, "push", false),
    ('r', "remote", true),
    ('s', "source", true),
    ('t', "team", true),
    ('p', "template", true),
];

const REPO_FORK_FLAGS: &[FlagSpec] = &[
    (NO_SHORT, "clone", false),
    (NO_SHORT, "default-branch-only", false),
    (NO_SHORT, "fork-name", true),
    (NO_SHORT, "org", true),
    (NO_SHORT, "remote", false),
    (NO_SHORT, "remote-name", true),
];

#[derive(Default)]
struct Parsed {
    words: Vec<String>,
    values: Vec<(&'static str, String)>,
    switches: Vec<&'static str>,
}

impl Parsed {
    fn last(&self, flag: &str) -> Option<&str> {
        self.values.iter().rev().find(|(f, _)| *f == flag).map(|(_, v)| v.as_str())
    }

    fn all(&self, flag: &str) -> impl Iterator<Item = &str> {
        self.values.iter().filter(move |(f, _)| *f == flag).map(|(_, v)| v.as_str())
    }

    fn has(&self, flag: &str) -> bool {
        self.switches.contains(&flag) || self.last(flag).is_some()
    }

    fn switch(&mut self, flag: &'static str, value: Option<&str>) {
        self.switches.retain(|f| *f != flag);
        if !value.is_some_and(is_false) {
            self.switches.push(flag);
        }
    }
}

fn parse_flags(args: &[String], table: &[FlagSpec]) -> Option<Parsed> {
    let mut parsed = Parsed::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--" {
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = long.split_once('=').map_or((long, None), |(n, v)| (n, Some(v)));
            let &(_, flag, takes_value) = table.iter().find(|f| f.1 == name)?;
            if !takes_value {
                parsed.switch(flag, inline);
                continue;
            }
            let value = match inline {
                Some(v) => v.to_string(),
                None => rest.next()?.clone(),
            };
            parsed.values.push((flag, value));
        } else if let Some(shorts) = arg.strip_prefix('-').filter(|s| !s.is_empty()) {
            for (at, c) in shorts.char_indices() {
                let &(_, flag, takes_value) = table.iter().find(|f| f.0 != NO_SHORT && f.0 == c)?;
                let tail = &shorts[at + c.len_utf8()..];
                if takes_value {
                    let value = match tail {
                        "" => rest.next()?.clone(),
                        t => t.strip_prefix('=').unwrap_or(t).to_string(),
                    };
                    parsed.values.push((flag, value));
                    break;
                }
                let inline = tail.strip_prefix('=');
                parsed.switch(flag, inline);
                if inline.is_some() {
                    break;
                }
            }
        } else {
            parsed.words.push(arg.clone());
        }
    }
    Some(parsed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scoped {
    pub target: Target,
    pub repo_level: bool,
    pub one_checkout_repo: bool,
    pub prompts: bool,
    pub names: Vec<String>,
    pub need: Need,
}

impl Scoped {
    fn repo(target: Target, need: Vec<(&'static str, Level)>) -> Scoped {
        let need = Need { permissions: need, ..Need::default() };
        Scoped { target, repo_level: true, one_checkout_repo: false, prompts: false, names: Vec::new(), need }
    }

    fn owner(owner: &str, names: Vec<String>, need: Need) -> Scoped {
        let need = Need { all_repos: true, ..need };
        let target = Target::Repo { owner: owner.to_string(), name: None };
        Scoped { target, repo_level: false, one_checkout_repo: false, prompts: false, names, need }
    }
}

fn repo_flag_target(parsed: &Parsed, gh_repo: Option<&str>) -> Target {
    parsed
        .last("repo")
        .filter(|s| !s.is_empty())
        .or(gh_repo.filter(|s| !s.is_empty()))
        .map_or(Target::Unknown, override_target)
}

fn override_target(spec: &str) -> Target {
    let lower = spec.to_ascii_lowercase();
    let (url, rest) = match lower.split_once("://") {
        Some(_) if !spec.starts_with("https://") && !spec.starts_with("http://") => return Target::Elsewhere,
        Some((_, rest)) => (true, rest),
        None => (false, lower.as_str()),
    };
    if !rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._/".contains(&b)) {
        return Target::Elsewhere;
    }
    let (host, path) = match url {
        true => rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p.trim_matches('/'))),
        false => ("", rest),
    };
    let parts: Vec<&str> = path.split('/').collect();
    let whole = parts.iter().all(|p| !p.is_empty()) && (parts.len() == 2 || !url && parts.len() == 3);
    let literal_git = !url && rest.ends_with(".git");
    let host = if url {
        host
    } else if parts.len() == 3 {
        parts[0]
    } else {
        ""
    };
    match full_repo(spec) {
        _ if !whole => Target::Elsewhere,
        Some(_) if literal_git || host == "ssh.github.com" => Target::Elsewhere,
        Some((owner, name)) => Target::Repo { owner, name: Some(name) },
        None => Target::Elsewhere,
    }
}

const REPO_OVERRIDE: &[&[&str]] = &[
    &["agent-task", "create"],
    &["agent-task", "view"],
    &["browse"],
    &["cache"],
    &["discussion"],
    &["issue"],
    &["label"],
    &["pr"],
    &["project", "link"],
    &["project", "unlink"],
    &["release"],
    &["repo", "autolink"],
    &["repo", "deploy-key"],
    &["repo", "read-dir"],
    &["repo", "read-file"],
    &["repo", "rename"],
    &["ruleset"],
    &["run"],
    &["secret"],
    &["variable"],
    &["workflow"],
];

fn repo_override<S: AsRef<str>>(path: &[S]) -> bool {
    REPO_OVERRIDE.iter().any(|p| path.len() >= p.len() && p.iter().zip(path).all(|(a, b)| *a == b.as_ref()))
}

fn full_repo(spec: &str) -> Option<(String, String)> {
    match repo_spec_owner(spec) {
        Target::Repo { owner, name: Some(name) } => Some((owner, name)),
        _ => None,
    }
}

struct Entity {
    repo: &'static str,
    env: &'static str,
    org: &'static str,
}

fn names_env(parsed: &Parsed) -> bool {
    parsed.last("env").is_some_and(|e| !e.is_empty())
}

fn org_or_repo(parsed: &Parsed, gh_repo: Option<&str>, entity: Entity, level: Level) -> Option<Scoped> {
    let env = names_env(parsed);
    let Some(org) = parsed.last("org") else {
        if parsed.has("repos") {
            return None;
        }
        let permission = if env { entity.env } else { entity.repo };
        let scoped = Scoped::repo(repo_flag_target(parsed, gh_repo), vec![(permission, level)]);
        return Some(Scoped { one_checkout_repo: true, ..scoped });
    };
    if env || !is_owner(org) {
        return None;
    }
    let mut names = Vec::new();
    for listed in parsed.all("repos") {
        if listed.contains('"') {
            return None;
        }
        for repo in listed.split(',').map(str::trim).filter(|r| !r.is_empty()) {
            let name = match repo.contains('/') {
                true => match full_repo(repo)? {
                    (owner, name) if owner.eq_ignore_ascii_case(org) => name,
                    _ => return None,
                },
                false if is_repo_name(repo) => repo.to_string(),
                false => return None,
            };
            names.push(name);
        }
    }
    Some(Scoped::owner(org, names, Need { permissions: vec![(entity.org, level)], ..Need::default() }))
}

fn secret(parsed: &Parsed, sub: &str, gh_repo: Option<&str>) -> Option<Scoped> {
    if parsed.has("user") {
        return None;
    }
    let entity = match parsed.last("app") {
        None | Some("actions") => Entity { repo: "secrets", env: "environments", org: "organization_secrets" },
        Some("dependabot") if !names_env(parsed) => {
            Entity { repo: "dependabot_secrets", env: "", org: "organization_dependabot_secrets" }
        }
        Some(_) => return None,
    };
    let level = if sub == "list" { Level::Read } else { Level::Write };
    org_or_repo(parsed, gh_repo, entity, level)
}

fn variable(parsed: &Parsed, sub: &str, gh_repo: Option<&str>) -> Option<Scoped> {
    let entity = Entity { repo: "actions_variables", env: "environments", org: "organization_actions_variables" };
    let level = if matches!(sub, "list" | "get") { Level::Read } else { Level::Write };
    org_or_repo(parsed, gh_repo, entity, level)
}

fn ruleset(parsed: &Parsed, sub: &str, gh_repo: Option<&str>) -> Option<Scoped> {
    match (sub, parsed.last("org")) {
        ("check", Some(_)) => None,
        ("view", _) if !parsed.words.get(2).is_some_and(|id| !id.is_empty()) => None,
        (_, Some(org)) => is_owner(org).then(|| {
            let need = Need { permissions: vec![("organization_administration", Level::Write)], ..Need::default() };
            Scoped::owner(org, Vec::new(), need)
        }),
        (_, None) => Some(Scoped::repo(repo_flag_target(parsed, gh_repo), vec![("metadata", Level::Read)])),
    }
}

fn attestation(parsed: &Parsed) -> Option<Scoped> {
    let need = vec![("attestations", Level::Read)];
    match (parsed.last("repo"), parsed.last("owner")) {
        (Some(spec), None) => {
            let (owner, name) = full_repo(spec)?;
            Some(Scoped::repo(Target::Repo { owner, name: Some(name) }, need))
        }
        (None, Some(owner)) if is_owner(owner) => {
            Some(Scoped::owner(owner, Vec::new(), Need { permissions: need, ..Need::default() }))
        }
        _ => None,
    }
}

fn repo_create(parsed: &Parsed, spec: &str) -> Option<Scoped> {
    if ["clone", "source", "push"].iter().any(|f| parsed.has(f)) {
        return None;
    }
    let (owner, _) = full_repo(spec)?;
    let mut need = Need { permissions: vec![("administration", Level::Write)], organization: true, ..Need::default() };
    let mut names = Vec::new();
    if let Some(template) = parsed.last("template") {
        let (template_owner, name) = full_repo(template)?;
        if !template_owner.eq_ignore_ascii_case(&owner) {
            return None;
        }
        need.permissions.push(("contents", Level::Read));
        names.push(name);
    }
    if parsed.has("team") {
        need.permissions.push(("members", Level::Read));
    }
    Some(Scoped::owner(&owner, names, need))
}

fn repo_fork(parsed: &Parsed, source: &str) -> Option<Scoped> {
    if parsed.has("clone") {
        return None;
    }
    let org = parsed.last("org").filter(|o| is_owner(o))?;
    let (source_owner, source_name) = full_repo(source)?;
    if !source_owner.eq_ignore_ascii_case(org) {
        return None;
    }
    let need = Need {
        permissions: vec![("administration", Level::Write), ("contents", Level::Read)],
        organization: true,
        ..Need::default()
    };
    Some(Scoped { prompts: true, ..Scoped::owner(org, vec![source_name], need) })
}

pub fn scoped_command(args: &[String], gh_repo: Option<&str>) -> Option<Option<Scoped>> {
    let table = match (args.first()?.as_str(), args.get(1).map(String::as_str)) {
        ("secret", _) => SECRET_FLAGS,
        ("variable", _) => VARIABLE_FLAGS,
        ("ruleset", _) => RULESET_FLAGS,
        ("attestation", _) => ATTESTATION_FLAGS,
        ("repo", Some("create")) => REPO_CREATE_FLAGS,
        ("repo", Some("fork")) => REPO_FORK_FLAGS,
        _ => return None,
    };
    let Some(parsed) = parse_flags(args, table) else { return Some(None) };
    let words: Vec<&str> = parsed.words.iter().map(String::as_str).collect();
    Some(match words.as_slice() {
        ["secret", sub @ ("list" | "set" | "delete"), ..] => secret(&parsed, sub, gh_repo),
        ["variable", sub @ ("list" | "get" | "set" | "delete"), ..] => variable(&parsed, sub, gh_repo),
        ["ruleset", sub @ ("list" | "view" | "check"), ..] => ruleset(&parsed, sub, gh_repo),
        ["attestation", "download" | "verify", ..] => attestation(&parsed),
        ["repo", "create", spec] => repo_create(&parsed, spec),
        ["repo", "fork", source] => repo_fork(&parsed, source),
        _ => None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutePlan {
    pub owner: String,
    pub names: Vec<String>,
    pub need: Option<Need>,
    pub prompts: bool,
}

pub fn route_plan(
    args: &[String],
    gh_repo: Option<&str>,
    cwd: impl FnOnce() -> Target,
    checkout: impl FnOnce() -> Target,
) -> Option<RoutePlan> {
    if host_elsewhere(args) || opens_browser(args) {
        return None;
    }
    if let Some(scoped) = scoped_command(args, gh_repo) {
        let Scoped { target, repo_level, one_checkout_repo, prompts, mut names, need } = scoped?;
        let target = match target {
            Target::Unknown if one_checkout_repo => checkout(),
            Target::Unknown if repo_level => cwd(),
            t => t,
        };
        let Target::Repo { owner, name } = target else { return None };
        if repo_level {
            names.insert(0, name?);
        }
        let mut seen: Vec<String> = Vec::new();
        names.retain(|n| {
            let fresh = !seen.iter().any(|s| s.eq_ignore_ascii_case(n));
            seen.push(n.clone());
            fresh
        });
        return Some(RoutePlan { owner, names, need: Some(need), prompts });
    }
    if own_login_command(args) {
        return None;
    }
    let target = match args_owner(args, gh_repo) {
        Target::Unknown => cwd(),
        t => t,
    };
    let Target::Repo { owner, name } = with_api_name(target, args) else { return None };
    if url_conflict(args, &owner) {
        return None;
    }
    let names = named_repos(args, &owner, name.as_deref());
    Some(RoutePlan { owner, names, need: None, prompts: false })
}

pub fn args_owner(args: &[String], gh_repo: Option<&str>) -> Target {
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
    if let Some(target) = selector_url(args) {
        return target;
    }
    let pos = positionals(args);
    let gh_repo = gh_repo.filter(|_| pos.first() == Some(&"api") || repo_override(&pos));
    match flag_values(args, "repo").last().filter(|s| !s.is_empty()).or(gh_repo.filter(|s| !s.is_empty())) {
        Some(spec) => override_target(spec),
        None => Target::Unknown,
    }
}

pub fn with_api_name(target: Target, args: &[String]) -> Target {
    match api_endpoint(args) {
        Some(endpoint) => resolve_endpoint(&endpoint, target),
        None => target,
    }
}

const ISSUE_URLS: &[&str] = &["issues", "pull"];

const ISSUE_REF_FLAGS: &[&str] = &[
    "parent",
    "blocked-by",
    "blocking",
    "add-blocked-by",
    "add-blocking",
    "add-sub-issue",
    "remove-blocked-by",
    "remove-blocking",
    "remove-sub-issue",
];

fn selector_url(args: &[String]) -> Option<Target> {
    let pos = positionals(args);
    let (kinds, selectors): (&[&str], &[&str]) = match pos.as_slice() {
        ["pr", "lock" | "unlock", rest @ ..] => (ISSUE_URLS, rest.get(..1).unwrap_or_default()),
        ["pr", _, rest @ ..] => (&["pull"], rest.get(..1).unwrap_or_default()),
        ["issue", "edit", rest @ ..] => (ISSUE_URLS, rest),
        ["issue", "artifact", _, rest @ ..] | ["issue", _, rest @ ..] => {
            (ISSUE_URLS, rest.get(..1).unwrap_or_default())
        }
        _ => return None,
    };
    selectors.iter().find_map(|a| url_repo(a, kinds))
}

fn web_url(arg: &str) -> Option<(String, String)> {
    if arg.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let (scheme, rest) = arg.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let rest = rest.split(['#', '?']).next().unwrap_or_default();
    let (authority, path) = match rest.strip_prefix("//") {
        Some(r) => r.split_at(r.find('/').unwrap_or(r.len())),
        None if rest.starts_with('/') => ("", rest),
        None => return None,
    };
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host.rsplit_once(':') {
        _ if host.starts_with('[') => host,
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        Some(_) => return None,
        None => host,
    };
    if !host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:[]<>\"%".contains(&b)) {
        return None;
    }
    let host = host.strip_prefix("www.").unwrap_or(host).to_ascii_lowercase();
    Some((host, percent_decode(path)?))
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let hex = [bytes.next()?, bytes.next()?];
        out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

fn url_repo(arg: &str, kinds: &[&str]) -> Option<Target> {
    let (host, path) = web_url(arg)?;
    let mut parts = path.strip_prefix('/')?.splitn(4, '/');
    let (owner, name, kind, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if owner.is_empty()
        || name.is_empty()
        || !kinds.contains(&kind)
        || !number.starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let github = host == "github.com" && is_owner(owner) && is_repo_name(name) && !name.ends_with(".git");
    Some(if github { Target::repo(owner, Some(name)) } else { Target::Elsewhere })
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

struct GitUrl {
    ssh: bool,
    host: String,
    path: String,
}

fn git_url(raw: &str) -> Result<Option<GitUrl>, ()> {
    const POSSIBLE: &[&str] = &["ssh:", "git+ssh:", "git:", "http:", "git+https:", "https:", "ftp:", "ftps:", "file:"];
    let raw = match !POSSIBLE.iter().any(|p| raw.starts_with(p)) && raw.contains(':') && !raw.contains('\\') {
        true => format!("ssh://{}", raw.replacen(':', "/", 1)),
        false => raw.to_string(),
    };
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Ok(None);
    }
    let scheme_end = raw.find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c)));
    let (scheme, rest) = match scheme_end {
        Some(i) if i > 0 && raw[i..].starts_with(':') && raw.as_bytes()[0].is_ascii_alphabetic() => {
            (raw[..i].to_ascii_lowercase(), &raw[i + 1..])
        }
        _ => (String::new(), raw.as_str()),
    };
    let rest = rest.split(['#', '?']).next().unwrap_or_default();
    let Some(after) = rest.strip_prefix("//").filter(|_| !scheme.is_empty() || !rest.starts_with("///")) else {
        return Ok(None);
    };
    let (authority, path) = after.split_at(after.find('/').unwrap_or(after.len()));
    let (user, host) = authority.rsplit_once('@').map_or(("", authority), |(u, h)| (u, h));
    if host.starts_with('[') || host.contains('%') || user.contains('%') {
        return Err(());
    }
    let valid_user = user.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:~!$&'()*+,;=@".contains(&b));
    let valid_host =
        host.bytes().all(|b| b >= 0x80 || b.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:<>\"".contains(&b));
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        Some(_) => return Ok(None),
        None => host,
    };
    let Some(mut path) = percent_decode(path).filter(|_| valid_user && valid_host) else { return Ok(None) };
    let ssh = matches!(scheme.as_str(), "ssh" | "git+ssh");
    if ssh && path.starts_with("//") {
        path.remove(0);
    }
    Ok(Some(GitUrl { ssh, host: host.to_string(), path }))
}

fn ssh_hostname(host: &str) -> Option<String> {
    if host.starts_with('-') {
        return Some(host.to_string());
    }
    let out = Command::new("ssh")
        .args(["-G", host])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let named = text.lines().filter_map(|l| l.strip_prefix("hostname ")).next_back();
    Some(named.filter(|h| out.status.success() && !h.is_empty()).unwrap_or(host).to_string())
}

#[derive(Clone, PartialEq)]
enum Seen {
    Repo(Target),
    Skip,
    Unsure,
}

struct RemoteRepo {
    host: String,
    owner: String,
    name: String,
}

fn remote_identity(url: &GitUrl, resolve: &mut impl FnMut(&str) -> Option<String>) -> Option<RemoteRepo> {
    let mut host = url.host.clone();
    if url.ssh
        && let Some(resolved) = resolve(&host)
    {
        host = if resolved.eq_ignore_ascii_case("ssh.github.com") { "github.com".into() } else { resolved };
    }
    if host.is_empty() {
        return None;
    }
    let parts: Vec<&str> = url.path.trim_matches('/').splitn(3, '/').collect();
    let [owner, name] = parts.as_slice() else { return None };
    let name = name.strip_suffix(".git").unwrap_or(name);
    let host = host.strip_prefix("www.").unwrap_or(&host).to_ascii_lowercase();
    Some(RemoteRepo { host, owner: owner.to_string(), name: name.to_string() })
}

fn remote_repo(repo: RemoteRepo, hosts: &[String]) -> Option<Target> {
    match repo.host.as_str() {
        "github.com" if is_owner(&repo.owner) && is_repo_name(&repo.name) => {
            Some(Target::Repo { owner: repo.owner, name: Some(repo.name) })
        }
        "github.com" => Some(Target::Elsewhere),
        h if hosts.iter().any(|k| k.eq_ignore_ascii_case(h)) => Some(Target::Elsewhere),
        _ => None,
    }
}

static REMOTE_LINE: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
    fancy_regex::Regex::new(r"(.+)[\t\n\f\r ]+(.+)[\t\n\f\r ]+\((push|fetch)\)").expect("valid remote pattern")
});

pub fn choose_remote(
    listed: &str,
    marks: &str,
    hosts: &[String],
    can_prompt: bool,
    mut resolve: impl FnMut(&str) -> Option<String>,
) -> Target {
    type Urls = [Option<Result<GitUrl, ()>>; 2];
    let mut remotes: Vec<(String, Urls)> = Vec::new();
    let mut sorted_entries = 0;
    let mut last_name = String::new();
    for line in listed.lines() {
        let Ok(Some(found)) = REMOTE_LINE.captures(line) else { continue };
        let field = |i: usize| found.get(i).map_or("", |m| m.as_str()).trim();
        let (name, url, push) = (field(1), field(2), usize::from(field(3) == "push"));
        if sorted_entries == 0 || name != last_name {
            sorted_entries += 1;
            last_name = name.to_string();
        }
        let parsed = match git_url(url) {
            Ok(None) => continue,
            Ok(Some(u)) => Ok(u),
            Err(()) => Err(()),
        };
        if remotes.last().is_none_or(|(n, _)| n != name) {
            remotes.push((name.to_string(), [None, None]));
        }
        if let Some((_, urls)) = remotes.last_mut() {
            urls[push] = Some(parsed);
        }
    }
    if remotes.is_empty() {
        return Target::Unknown;
    }
    let mut marked: Vec<Option<String>> = vec![None; remotes.len()];
    for line in marks.lines() {
        let Some((key, value)) = line.split_once(' ') else { continue };
        let Some(name) = key.split('.').nth(1) else { continue };
        if let Some(i) = remotes.iter().position(|(n, _)| n == name) {
            marked[i] = Some(value.to_string());
        }
    }
    marked.iter_mut().for_each(|m| *m = m.take().filter(|v| !v.is_empty()));
    let mut seen: Vec<(u8, Seen, Option<String>)> = remotes
        .iter()
        .zip(marked)
        .map(|((name, urls), mark)| {
            let mut repo = |u: &Option<Result<GitUrl, ()>>| match u {
                None => Ok(None),
                Some(Err(())) => Err(()),
                Some(Ok(u)) => Ok(remote_identity(u, &mut resolve)),
            };
            let found = match repo(&urls[0]) {
                Ok(None) => repo(&urls[1]),
                other => other,
            };
            let seen = match found {
                Ok(Some(id)) => remote_repo(id, hosts).map_or(Seen::Skip, Seen::Repo),
                Ok(None) => Seen::Skip,
                Err(()) => Seen::Unsure,
            };
            (remote_rank(name), seen, mark)
        })
        .filter(|(_, seen, _)| *seen != Seen::Skip)
        .collect();
    seen.sort_by_key(|(rank, _, _)| *rank);
    let pick = |(_, seen, mark): &(u8, Seen, Option<String>)| match (seen, mark.as_deref()) {
        (Seen::Repo(t @ Target::Repo { .. }), None | Some("base")) => t.clone(),
        (Seen::Repo(Target::Repo { .. }), Some(value)) => match repo_spec_owner(value) {
            Target::Unknown => Target::Elsewhere,
            t => t,
        },
        _ => Target::Elsewhere,
    };
    let marked = seen.iter().any(|(_, _, mark)| mark.is_some());
    let candidates: Vec<_> = seen.iter().filter(|(_, _, mark)| !marked || mark.is_some()).collect();
    let Some(chosen) = candidates.first() else { return Target::Elsewhere };
    let unstable = sorted_entries > 12 && candidates.iter().filter(|(rank, _, _)| *rank == chosen.0).count() > 1;
    match () {
        _ if unstable => Target::Elsewhere,
        _ if !marked && can_prompt => Target::Elsewhere,
        _ => pick(chosen),
    }
}

pub fn cwd_owner(hosts: &[String], can_prompt: bool) -> Target {
    let utf8 = |args: &[&str]| {
        let out = Command::new("git").args(args).stdin(std::process::Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8(out.stdout).ok())
    };
    let Some(listed) = utf8(&["remote", "-v"]) else { return Target::Unknown };
    let marks = utf8(&["config", "--get-regexp", r"^remote\..*\.gh-resolved$"]);
    let (Some(listed), Some(marks)) = (listed, marks.unwrap_or(Some(String::new()))) else {
        return Target::Elsewhere;
    };
    let mut cache: Vec<(String, Option<String>)> = Vec::new();
    let resolve = |host: &str| {
        let key = host.to_ascii_lowercase();
        if let Some((_, found)) = cache.iter().find(|(k, _)| *k == key) {
            return found.clone();
        }
        let found = ssh_hostname(host);
        cache.push((key, found.clone()));
        found
    };
    choose_remote(&listed, &marks, hosts, can_prompt, resolve)
}

pub fn checkout_owner() -> Target {
    checkout(false)
}

pub fn checkout_repo() -> Target {
    checkout(true)
}

fn checkout(strict: bool) -> Target {
    let Some(names) = git_out(&["remote"]) else {
        return Target::Unknown;
    };
    let mut owners = Vec::new();
    let mut repos = Vec::new();
    for remote in names.lines().map(str::trim).filter(|n| !n.is_empty()) {
        for args in [
            &["remote", "get-url", "--all", "--", remote][..],
            &["remote", "get-url", "--push", "--all", "--", remote][..],
        ] {
            let urls = match git_lines(args) {
                Some(urls) => urls,
                None if strict => return Target::Unknown,
                None => String::new(),
            };
            for url in urls.lines() {
                if !spec_path(url.trim()).hosted {
                    return Target::Unknown;
                }
                match remote_owner(url) {
                    Target::Repo { owner, name } => {
                        owners.push(owner.to_ascii_lowercase());
                        repos.push(name.map(|n| n.to_ascii_lowercase()));
                    }
                    _ if strict => return Target::Unknown,
                    _ => {}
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
    let mut out: Vec<Target> = pos.iter().filter_map(|a| url_repo(a, ISSUE_URLS)).collect();
    if pos.starts_with(&["issue", "close"]) {
        out.extend(flag_values(args, "duplicate-of").filter_map(|v| url_repo(v, ISSUE_URLS)));
    }
    if pos.starts_with(&["issue", "create"]) || pos.starts_with(&["issue", "edit"]) {
        let refs = ISSUE_REF_FLAGS.iter().flat_map(|name| flag_values(args, name));
        for value in refs {
            if value.contains(['"', '\n', '\r']) {
                out.push(Target::Elsewhere);
            }
            let parts = std::iter::once(value).chain(value.split(','));
            out.extend(parts.filter_map(|v| url_repo(v, ISSUE_URLS)));
        }
    }
    if pos.starts_with(&["issue", "develop"]) {
        out.extend(flag_values(args, "branch-repo").last().filter(|v| !v.is_empty()).map(override_target));
    }
    if pos.starts_with(&["issue", "transfer"])
        && let Some(dest) = pos.get(3)
    {
        out.push(match repo_spec_owner(dest) {
            Target::Unknown => Target::Elsewhere,
            t => t,
        });
    }
    if pos.first() == Some(&"repo") {
        for arg in args.iter().take_while(|a| *a != "--") {
            let spec = match arg.strip_prefix("--").and_then(|f| f.split_once('=')) {
                Some((name, value)) if REPO_VALUED_FLAGS.contains(&name) => value,
                Some(_) => continue,
                None => arg.as_str(),
            };
            if !spec.contains('/') {
                continue;
            }
            match repo_spec_owner(spec) {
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

fn can_prompt(gh: &GhConfig) -> bool {
    use std::io::IsTerminal;
    let forced = std::env::var_os("GH_FORCE_TTY").is_some_and(|v| !v.is_empty());
    std::io::stdin().is_terminal()
        && (forced || std::io::stdout().is_terminal())
        && std::env::var_os("GH_PROMPT_DISABLED").is_none()
        && !gh.prompt_disabled
}

fn gh_config_dir() -> Option<PathBuf> {
    let nonempty = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    nonempty("GH_CONFIG_DIR")
        .or_else(|| nonempty("XDG_CONFIG_HOME").map(|d| d.join("gh")))
        .or_else(|| nonempty("AppData").filter(|_| cfg!(windows)).map(|d| d.join("GitHub CLI")))
        .or_else(|| nonempty(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|d| d.join(".config").join("gh")))
}

pub fn plaintext_token_hosts(hosts_yml: &str) -> Option<Vec<String>> {
    let holds = |m: &Yaml| ["oauth_token", "refreshable_oauth_token"].iter().any(|k| m.get(k).is_some_and(Yaml::set));
    let users = |host: &Yaml| host.get("users").is_some_and(|u| u.entries().iter().any(|(_, user)| holds(user)));
    Some(
        yaml_tree(hosts_yml)?
            .entries()
            .iter()
            .filter(|(_, host)| holds(host) || users(host))
            .map(|(name, _)| name.clone())
            .collect(),
    )
}

pub fn plaintext_token_warning() -> Option<String> {
    let path = gh_config_dir()?.join("hosts.yml");
    let text = String::from_utf8_lossy(&std::fs::read(&path).ok()?).into_owned();
    let hosts = match plaintext_token_hosts(&text) {
        Some(hosts) if hosts.is_empty() => return None,
        Some(hosts) => hosts.join(", "),
        None if text.contains("oauth_token") => "a host it lists".to_string(),
        None => return None,
    };
    Some(format!(
        "warning: {} holds your gh token in plain text for {hosts}, so anything that reads the file can print it; move the login to the system keyring by running `gh auth login` from your own shell (see \"Keep your gh login in the keyring\" in the GitHub App guide)",
        path.display()
    ))
}

fn read_gh_config() -> Option<GhConfig> {
    let dir = gh_config_dir()?;
    let read = |name: &str| match std::fs::read(dir.join(name)) {
        Ok(bytes) => String::from_utf8(bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(_) => None,
    };
    GhConfig::parse(&read("hosts.yml")?, &read("config.yml")?)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Yaml {
    Scalar(String),
    Map(Vec<(String, Yaml)>),
    Other,
}

impl Yaml {
    pub(crate) fn get(&self, key: &str) -> Option<&Yaml> {
        match self {
            Yaml::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub(crate) fn entries(&self) -> &[(String, Yaml)] {
        match self {
            Yaml::Map(entries) => entries,
            _ => &[],
        }
    }

    fn set(&self) -> bool {
        !matches!(self, Yaml::Scalar(v) if v.is_empty())
    }
}

pub fn yaml_tree(text: &str) -> Option<Yaml> {
    use saphyr_parser::{Event, Parser};
    let mut stack: Vec<(Option<String>, Yaml)> = Vec::new();
    let mut key: Option<String> = None;
    let mut root = None;
    let mut place = |stack: &mut Vec<(Option<String>, Yaml)>, key: &mut Option<String>, value: Yaml| -> Option<()> {
        match stack.last_mut() {
            Some((_, Yaml::Map(entries))) => match key.take() {
                Some(k) if entries.iter().any(|(seen, _)| *seen == k) => return None,
                Some(k) => entries.push((k, value)),
                None => match value {
                    Yaml::Scalar(k) => *key = Some(k),
                    _ => return None,
                },
            },
            Some(_) => {}
            None if root.is_none() => root = Some(value),
            None => return None,
        }
        Some(())
    };
    for event in Parser::new_from_str(text) {
        match event.ok()?.0 {
            Event::Nothing | Event::StreamStart | Event::StreamEnd | Event::DocumentStart(_) | Event::DocumentEnd => {}
            Event::MappingStart(..) => {
                if matches!(stack.last(), Some((_, Yaml::Map(_)))) && key.is_none() {
                    return None;
                }
                stack.push((key.take(), Yaml::Map(Vec::new())));
            }
            Event::SequenceStart(..) => {
                if matches!(stack.last(), Some((_, Yaml::Map(_)))) && key.is_none() {
                    return None;
                }
                stack.push((key.take(), Yaml::Other));
            }
            Event::MappingEnd | Event::SequenceEnd => {
                let (outer, value) = stack.pop()?;
                key = outer;
                place(&mut stack, &mut key, value)?;
            }
            Event::Scalar(value, ..) => place(&mut stack, &mut key, Yaml::Scalar(value.into_owned()))?,
            Event::Alias(_) => {
                if matches!(stack.last(), Some((_, Yaml::Map(_)))) && key.is_none() {
                    return None;
                }
                place(&mut stack, &mut key, Yaml::Other)?;
            }
        }
    }
    match root {
        None => Some(Yaml::Map(Vec::new())),
        Some(Yaml::Scalar(v)) if v.is_empty() => Some(Yaml::Map(Vec::new())),
        Some(map @ Yaml::Map(_)) => Some(map),
        Some(_) => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct GhConfig {
    pub hosts: [Vec<String>; 2],
    pub gateway: bool,
    pub prompt_disabled: bool,
}

impl GhConfig {
    pub fn parse(hosts_yml: &str, config_yml: &str) -> Option<GhConfig> {
        let hosts = yaml_tree(hosts_yml)?;
        let config = yaml_tree(config_yml)?;
        let configured = config.get("hosts").unwrap_or(&Yaml::Other);
        let gateway = config.get("http_unix_socket").is_some_and(Yaml::set)
            || hosts
                .entries()
                .iter()
                .chain(configured.entries())
                .any(|(_, host)| host.get("api_host").is_some_and(Yaml::set));
        let names = |m: &Yaml| m.entries().iter().map(|(k, _)| k.clone()).collect();
        Some(GhConfig {
            hosts: [names(&hosts), names(configured)],
            gateway,
            prompt_disabled: config.get("prompt") == Some(&Yaml::Scalar("disabled".into())),
        })
    }

    pub fn sends_to_github(&self, gh_host: Option<&str>) -> bool {
        let only_other = |hosts: &Vec<String>| hosts.len() == 1 && !hosts[0].eq_ignore_ascii_case("github.com");
        !self.gateway
            && match gh_host.map(str::trim).filter(|h| !h.is_empty()) {
                Some(host) => host.eq_ignore_ascii_case("github.com"),
                None => !self.hosts.iter().any(only_other),
            }
    }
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
    let text: Option<Vec<String>> = args.iter().map(|a| a.to_str().map(str::to_string)).collect();
    let gh_config = read_gh_config();
    let gh_host = std::env::var("GH_HOST").ok();
    let agent = github_app::agent_session();
    if let Some(note) = github_app::ignored_opt_out() {
        eprintln!("{note}");
    }
    if agent {
        let raw: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        if let Some(command) = refused_command(&raw) {
            return refuse(&command);
        }
    }
    let expanded = match &text {
        Some(text) if agent => Some(routed_args(&real, text).await),
        _ => None,
    };
    let unread = match &expanded {
        Some(Err(why)) => Some(why.clone()),
        None if agent => Some("its arguments are not UTF-8".to_string()),
        _ => None,
    };
    if let Some(why) = unread {
        let raw: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let refused = match gh_version(&real).await {
            Ok(version) if version == GH_TABLE_VERSION => unknown_command(&raw).map(|word| format!("`gh {word}`")),
            Ok(version) => Some(format!(
                "every gh command, since its list of gh built-ins is from gh {GH_TABLE_VERSION} and this gh is {version}, and each"
            )),
            Err(e) => Some(format!("every gh command ({e}), and each")),
        };
        if let Some(what) = refused {
            eprintln!(
                "inspan: in an agent session the gh link refuses {what}, which may be an alias it cannot read ({why}); run it from your own shell"
            );
            return ExitCode::FAILURE;
        }
    }
    if let Some(Ok(Expanded { aliases, routed, .. })) = &expanded
        && let Some(command) = aliases
            .iter()
            .find_map(|a| refused_command(a))
            .or_else(|| routed.as_ref().ok()?.as_ref().and_then(|g| refused_command(&g.view)))
    {
        return refuse(&command);
    }
    if let Some(Ok(Expanded { no_refresh: true, aliases, .. })) = &expanded {
        let raw: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        if let Some((status, at)) =
            std::iter::once(&raw).chain(aliases).find_map(|a| no_refresh_at(a).map(|at| (a, at)))
        {
            cmd = Command::new(&real);
            cmd.args(&status[..at]).arg("--no-refresh").args(&status[at..]);
        }
    }
    let routable = match (&text, &gh_config) {
        (Some(text), Some(gh)) => {
            !github_app::token_in_env() && gh.sends_to_github(gh_host.as_deref()) && !host_elsewhere(text)
        }
        _ => false,
    };
    let require_app = require_github_app();
    let routed = match expanded {
        Some(Ok(Expanded { routed: Ok(routed), .. })) if routable => routed,
        Some(Ok(Expanded { routed: Err(why), .. }) | Err(why)) if routable => {
            if require_app {
                return stop(&why);
            }
            eprintln!("{}", github_app::fallback_line(&why, "gh uses your own GitHub login"));
            None
        }
        _ => None,
    };
    let gh_repo = std::env::var("GH_REPO").ok();
    let hosts: Vec<String> = gh_config.iter().flat_map(|gh| gh.hosts.concat()).collect();
    let prompts = gh_config.as_ref().is_none_or(can_prompt);
    if let Some(GhArgs { run, view }) = routed
        && let Some(RoutePlan { owner, names, need, .. }) =
            route_plan(&view, gh_repo.as_deref(), || cwd_owner(&hosts, prompts), checkout_repo)
                .filter(|p| !p.prompts || !prompts)
    {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let cfg = match Config::load(&config::default_path()) {
            Ok(cfg) => cfg,
            Err(e) => return stop(&format!("{e:#}")),
        };
        let cache = GithubApp::default_cache_path();
        let now = jiff::Timestamp::now();
        let config = cfg.github_app.as_ref();
        let token = match github_app::route_needing(config, cache, &owner, &names, now, need.as_ref()).await {
            Route::App(token) => token,
            Route::User(reason) | Route::Known(reason) => return stop(&reason),
        };
        if let Some(w) = &token.warning {
            eprintln!("inspan github-app: warning: {}", github_app::redact(w));
        }
        let mut app = Command::new(&real);
        app.args(&run).env("GH_TOKEN", token.token.expose());
        return exec(app).unwrap_or_else(|e| stop(&format!("gh could not start with the expanded command: {e}")));
    }
    if require_app {
        return stop(
            "INSPAN_REQUIRE_GITHUB_APP is set, but gh could not route this command through the configured GitHub App",
        );
    }
    exec(cmd).unwrap_or_else(|e| {
        eprintln!("inspan: cannot run {}: {e}", real.display());
        ExitCode::from(126)
    })
}

pub(crate) fn require_github_app() -> bool {
    std::env::var("INSPAN_REQUIRE_GITHUB_APP")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

fn stop(reason: &str) -> ExitCode {
    eprintln!("{}", github_app::fallback_line(reason, "gh stops here instead of using your own GitHub login"));
    ExitCode::FAILURE
}

fn refuse(command: &str) -> ExitCode {
    eprintln!(
        "inspan: in an agent session the gh link refuses `{command}`, which would print or change your own GitHub login; run it from your own shell"
    );
    ExitCode::FAILURE
}

#[cfg(unix)]
fn exec(mut cmd: Command) -> std::io::Result<ExitCode> {
    use std::os::unix::process::CommandExt;
    Err(cmd.exec())
}

#[cfg(not(unix))]
fn exec(mut cmd: Command) -> std::io::Result<ExitCode> {
    cmd.status().map(|s| ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)))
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

fn global_raw(key: &str) -> Result<Vec<Vec<u8>>> {
    let out = git(&["config", "--global", "-z", "--get-all", key])?;
    match out.status.code() {
        Some(0) => {
            let bytes = out.stdout.strip_suffix(b"\0").unwrap_or(&out.stdout);
            Ok(bytes.split(|&b| b == 0).map(<[u8]>::to_vec).collect())
        }
        Some(1) => Ok(Vec::new()),
        _ => bail!("git config --get-all {key} failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
    }
}

fn global_all(key: &str) -> Result<Vec<String>> {
    global_raw(key)?
        .into_iter()
        .map(String::from_utf8)
        .collect::<Result<_, _>>()
        .map_err(|_| anyhow::anyhow!("{key} holds a value that is not UTF-8, so inspan leaves it alone"))
}

fn unset_ours(key: &str) -> Result<bool> {
    let ours: Vec<String> =
        global_raw(key)?.into_iter().filter_map(|v| String::from_utf8(v).ok()).filter(|h| is_ours(h)).collect();
    for helper in &ours {
        set_global(&["--unset-all", "--fixed-value", key, helper])?;
    }
    Ok(!ours.is_empty())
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

pub fn wired_gist_helpers(current: &[String], ours: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = current.iter().filter(|h| !is_ours(h)).cloned().collect();
    let reset = out.iter().rposition(|h| h.is_empty())?;
    out.insert(reset + 1, ours.to_string());
    Some(out)
}

fn write_helpers(key: &str, helpers: &[String]) -> Result<()> {
    set_global(&["--unset-all", key])?;
    for h in helpers {
        set_global(&["--add", key, h])?;
    }
    Ok(())
}

fn wire_gist(ours: &str) -> Result<Option<String>> {
    let current = match global_all(GIST_HELPER_KEY) {
        Ok(current) => current,
        Err(e) => return Ok(Some(format!("Left {GIST_HELPER_KEY} alone: {e:#}"))),
    };
    if current.is_empty() {
        return Ok(None);
    }
    Ok(Some(match wired_gist_helpers(&current, ours) {
        None => format!(
            "Left {GIST_HELPER_KEY} alone: it has no empty entry, so agents' git may use your own login for gists"
        ),
        Some(wanted) if wanted == current => {
            format!("git already asks inspan first for gist.github.com credentials ({GIST_HELPER_KEY})")
        }
        Some(wanted) => {
            write_helpers(GIST_HELPER_KEY, &wanted)?;
            format!("Added inspan as the first git credential helper for gist.github.com ({GIST_HELPER_KEY})")
        }
    }))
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
        write_helpers(HELPER_KEY, &wanted)?;
        said.push(format!("Added inspan as the first git credential helper for github.com ({HELPER_KEY})"));
    }
    said.extend(wire_gist(&helper_value(exe))?);
    if global_all(PATH_KEY)?.last().map(String::as_str) != Some("true") {
        set_global(&[PATH_KEY, "true"])?;
        set_global(&[PATH_MARK, "true"])?;
        said.push(format!("Set {PATH_KEY} so git names the repository it pushes to"));
    }
    Ok(said)
}

pub fn unwire_git() -> Result<Vec<String>> {
    let mut said = Vec::new();
    for key in [HELPER_KEY, GIST_HELPER_KEY] {
        let current = match global_all(key) {
            Ok(current) => current,
            Err(e) => {
                said.push(match unset_ours(key)? {
                    true => format!("Removed inspan from {key}, leaving its other values as they were"),
                    false => format!("Left {key} alone: {e:#}"),
                });
                continue;
            }
        };
        let kept: Vec<String> = current.iter().filter(|h| !is_ours(h)).cloned().collect();
        if kept.len() != current.len() {
            write_helpers(key, &kept)?;
            said.push(format!("Removed inspan from {key}"));
        }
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
