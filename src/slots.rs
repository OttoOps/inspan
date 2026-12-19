use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;

use anyhow::{Context, Result};
use fancy_regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::capabilities;
use crate::family::model_family;

pub const CONFIG_VERSION: u64 = 1;
pub const REPO_CONFIG_FILE: &str = ".inspan.json";
pub const LEGACY_REPO_CONFIG_FILE: &str = ".t3-workflow.json";
pub const REPO_CONFIG_FILES: [&str; 2] = [REPO_CONFIG_FILE, LEGACY_REPO_CONFIG_FILE];
pub const USER_CONFIG_FILE: &str = "workflow.json";

pub fn repo_config_path(root: &Path) -> PathBuf {
    crate::config::pick_path(root.join(REPO_CONFIG_FILE), root.join(LEGACY_REPO_CONFIG_FILE))
}

pub fn names_repo_config(text: &str) -> bool {
    REPO_CONFIG_FILES.iter().any(|f| text.contains(f))
}
pub const SLOTS: &[&str] = &["review", "passes", "credentials", "delivery", "models"];
const TOP_KEYS: &[&str] = &[
    "version",
    "review",
    "passes",
    "credentials",
    "delivery",
    "models",
    "profiles",
    "routes",
    "writtenBy",
    "steps",
    USER_REPOS_KEY,
    USER_PROJECTS_KEY,
    ROLES_KEY,
    TIERS_KEY,
];
pub const USER_REPOS_KEY: &str = "repos";
pub const USER_REPO_SOURCE: &str = "user repo override";
pub const USER_PROJECTS_KEY: &str = "projects";
pub const USER_PROJECT_SOURCE: &str = "user project override";
pub const USER_PROJECT_KEYS: &[&str] = &["models"];
pub const USER_PROJECT_ROLES: &[&str] = &["ticket", "worker"];
const PROJECT_KEY_MAX: usize = 256;
pub const USER_REPO_KEYS: &[&str] =
    &["review", "passes", "credentials", "delivery", "models", "profiles", "routes", ROLES_KEY];
pub const DELIVERY_MODES: &[&str] = &["merge", "tag-deploy"];
pub const DELIVERY_KINDS: &[&str] = &["builtin", "skill", "manual"];
pub const DELIVERY_GATES: &[&str] = &["always", "chain", "never"];
pub const DELIVERY_SCOPES: &[&str] = &["pr", "ticket", "post-handoff"];
pub const DELIVERY_CLOSE_AFTER: &[&str] = &["pr", "ticket", "all"];
pub const DEFAULT_CLOSE_AFTER: &str = "ticket";
const DELIVERY_STEP_KEYS: &[&str] = &["id", "kind", "skill", "prompt", "gate", "scope", "paths", "watch"];
pub const MODEL_ROLES: &[&str] = &["ticket", "worker", "reviewer"];
pub const REVIEWER_ROLE: &str = "reviewer";
pub const ROLES_KEY: &str = "roles";
pub const TIERS_KEY: &str = "tiers";
const TIER_KEY: &str = "tier";
pub const ROLE_BINDING_SOURCE: &str = "role binding";
pub const USER_TIER_SOURCE: &str = "user tier";
pub const BUILTIN_TIER_SOURCE: &str = "built-in tier";
pub const BUILTIN_TIERS: &[(&str, &str, Option<&str>)] = &[
    ("senior", DEFAULT_MODEL, Some(DEFAULT_EFFORT)),
    ("mid", "claude-sonnet-5-5", None),
    ("fast", "claude-haiku-5-5", None),
];
pub const ROLE_SIDES: &[&str] = &["worker", "reviewer"];
const ROLE_KEYS: &[&str] = &["description", "side", "tier", "needs", "seats", "minFamilies"];
pub const MAX_SEATS: u64 = 64;
pub const MAX_ROLES: usize = 64;
const MAX_NEEDS: usize = 16;
pub const ROLE_WORD_CAP: usize = 64;
const ROLE_LIST_KEYS: &[&str] = &["source", "spec", "problem", "note", "warning"];
const ROLE_META: &[&str] = &["role", "description", "side", "tier", "needs", "seats", "minFamilies", "catalog"];
pub const PROFILE_KEYS: &[&str] = &["models", "review", "passes"];
const REVIEW_KEYS: &[&str] = &["skill", "args"];
const REVIEWER_DEFAULT_NOTE: &str = "the review skill's own default";
pub(crate) const DEFAULT_REVIEW: &str = "review-loop";
pub(crate) const NO_REVIEWER_NOTE: &str = "no reviewer installed";
pub const DEFAULT_PROVIDER: &str = "claudeAgent";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const DEFAULT_EFFORT: &str = "high";
pub const REVIEW_SUGGESTION: &str = "review-loop, which ships with inspan: run `inspan skills install`";
const POOL_NOTE: &str = "inspan picks the instance at launch with wf.pick";

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("built-in pattern")
}

static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^(#{1,6})\s+(.*?)\s*#*\s*$"));
static BULLET: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*[-*]\s+([^:]+?):\s*(.*)$"));
static TICKED: LazyLock<Regex> = LazyLock::new(|| re(r"`([^`]+)`"));
static ARROW: LazyLock<Regex> = LazyLock::new(|| re(r"\s*(?:->|→)\s*"));
static POOL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^\s*(?:the\s+)?pool:?\s+(.*)$"));
static EFFORT_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(low|medium|high|xhigh|max|ultrathink)\b"));
static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)^---\s*\n(.*?)\n---\s*(?:\n|$)"));
static META_LINE: LazyLock<Regex> = LazyLock::new(|| re(r"^([A-Za-z0-9_-]+):\s*(.*)$"));

fn captures<'t>(r: &Regex, text: &'t str) -> Option<fancy_regex::Captures<'t, str>> {
    r.captures(text).ok().flatten()
}

fn group<'t>(c: &fancy_regex::Captures<'t, str>, i: usize) -> &'t str {
    c.get(i).map_or("", |m| m.as_str())
}

pub const EFFORT_OPTIONS: &[&str] = &["effort", "thinking_level", "thought_level", "reasoningEffort"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ReFlags {
    ascii: bool,
    icase: bool,
    verbose: bool,
}

impl ReFlags {
    fn engine_icase(self) -> bool {
        self.icase && !self.ascii
    }
}

struct ParsedFlags {
    consumed: usize,
    on: String,
    off: String,
    scoped: bool,
}

fn parse_inline_flags(chars: &[char]) -> Option<ParsedFlags> {
    let mut i = 0;
    let mut neg = false;
    let mut on = String::new();
    let mut off = String::new();
    let mut has_a = false;
    let mut has_u = false;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ')' | ':' => {
                let scoped = c == ':';
                if has_a && has_u {
                    return None;
                }
                if neg && off.is_empty() {
                    return None;
                }
                if !scoped && on.is_empty() && off.is_empty() {
                    return None;
                }
                return Some(ParsedFlags { consumed: i + 1, on, off, scoped });
            }
            '-' if !neg => neg = true,
            'a' if !neg => {
                has_a = true;
                on.push(c);
            }
            'u' if !neg => {
                has_u = true;
                on.push(c);
            }
            'i' | 'm' | 's' | 'x' => {
                if neg {
                    off.push(c);
                } else {
                    on.push(c);
                }
            }
            _ => return None,
        }
        i += 1;
    }
    None
}

fn consume_escape(chars: &[char], idx: &mut usize, in_class: bool) -> String {
    let mut out = String::new();
    out.push(chars[*idx]);
    *idx += 1;
    let Some(&next) = chars.get(*idx) else { return out };
    out.push(next);
    *idx += 1;
    match next {
        'x' => {
            if chars.get(*idx) == Some(&'{') {
                while let Some(&c) = chars.get(*idx) {
                    out.push(c);
                    *idx += 1;
                    if c == '}' {
                        break;
                    }
                }
            } else {
                for _ in 0..2 {
                    if let Some(&c) = chars.get(*idx).filter(|c| c.is_ascii_hexdigit()) {
                        out.push(c);
                        *idx += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        'u' => {
            if chars.get(*idx) == Some(&'{') {
                while let Some(&c) = chars.get(*idx) {
                    out.push(c);
                    *idx += 1;
                    if c == '}' {
                        break;
                    }
                }
            } else {
                for _ in 0..4 {
                    if let Some(&c) = chars.get(*idx).filter(|c| c.is_ascii_hexdigit()) {
                        out.push(c);
                        *idx += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        'U' => {
            for _ in 0..8 {
                if let Some(&c) = chars.get(*idx).filter(|c| c.is_ascii_hexdigit()) {
                    out.push(c);
                    *idx += 1;
                } else {
                    break;
                }
            }
        }
        'N' | 'p' | 'P' if chars.get(*idx) == Some(&'{') => {
            while let Some(&c) = chars.get(*idx) {
                out.push(c);
                *idx += 1;
                if c == '}' {
                    break;
                }
            }
        }
        'g' if !in_class && chars.get(*idx) == Some(&'<') => {
            while let Some(&c) = chars.get(*idx) {
                out.push(c);
                *idx += 1;
                if c == '>' {
                    break;
                }
            }
        }
        _ => {}
    }
    out
}

fn ascii_class_escape(next: char) -> Option<&'static str> {
    match next {
        'w' => Some("0-9A-Za-z_"),
        'W' => Some(r"\x00-\x2f\x3a-\x40\x5b-\x5e\x60\x7b-\u{10ffff}"),
        'd' => Some("0-9"),
        'D' => Some(r"\x00-\x2f\x3a-\u{10ffff}"),
        's' => Some(r"\x09-\x0d\x20"),
        'S' => Some(r"\x00-\x08\x0e-\x1f\x21-\u{10ffff}"),
        _ => None,
    }
}

fn parse_escaped_char(esc: &str, in_class: bool) -> Option<char> {
    let rest = esc.strip_prefix('\\')?;
    let mut chars = rest.chars();
    let first = chars.next()?;
    let tail = chars.as_str();
    match first {
        'x' | 'u' => {
            let hex = tail.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or(tail);
            if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        }
        'U' if tail.len() == 8 && tail.chars().all(|c| c.is_ascii_hexdigit()) => {
            u32::from_str_radix(tail, 16).ok().and_then(char::from_u32)
        }
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'f' => Some('\x0c'),
        'v' => Some('\x0b'),
        'a' => Some('\x07'),
        'b' if in_class => Some('\x08'),
        c if tail.is_empty() && !c.is_ascii_alphanumeric() => Some(c),
        _ => None,
    }
}

enum ClassAtom {
    Shorthand(&'static str),
    Literal { raw: String, ch: Option<char> },
}

fn next_class_atom(chars: &[char], idx: &mut usize, flags: ReFlags) -> ClassAtom {
    let c = chars[*idx];
    if c == '\\' {
        if flags.ascii
            && let Some(&next) = chars.get(*idx + 1)
            && let Some(expanded) = ascii_class_escape(next)
        {
            *idx += 2;
            return ClassAtom::Shorthand(expanded);
        }
        let raw = consume_escape(chars, idx, true);
        let ch = parse_escaped_char(&raw, true);
        ClassAtom::Literal { raw, ch }
    } else {
        *idx += 1;
        ClassAtom::Literal { raw: c.to_string(), ch: Some(c) }
    }
}

fn translate_class(chars: &[char], idx: &mut usize, flags: ReFlags, out: &mut String) {
    out.push('[');
    *idx += 1;
    if chars.get(*idx) == Some(&'^') {
        out.push('^');
        *idx += 1;
    }
    if chars.get(*idx) == Some(&']') {
        out.push(']');
        *idx += 1;
    }
    while *idx < chars.len() {
        if chars[*idx] == ']' {
            out.push(']');
            *idx += 1;
            break;
        }
        let first = next_class_atom(chars, idx, flags);
        match first {
            ClassAtom::Shorthand(expanded) => {
                out.push_str(expanded);
                if chars.get(*idx) == Some(&'-') && chars.get(*idx + 1).is_some_and(|&n| n != ']') {
                    out.push_str(r"\-");
                    *idx += 1;
                }
            }
            ClassAtom::Literal { raw: lo_raw, ch: lo_ch } => {
                if flags.ascii && flags.icase {
                    if let Some(lo) = lo_ch
                        && chars.get(*idx) == Some(&'-')
                        && chars.get(*idx + 1).is_some_and(|&n| n != ']')
                    {
                        let dash_idx = *idx;
                        *idx += 1;
                        if let ClassAtom::Literal { raw: hi_raw, ch: Some(hi) } = next_class_atom(chars, idx, flags) {
                            out.push_str(&lo_raw);
                            out.push('-');
                            out.push_str(&hi_raw);
                            if lo <= hi {
                                let (l0, l1) = (lo.max('a'), hi.min('z'));
                                if l0 <= l1 {
                                    out.push(l0.to_ascii_uppercase());
                                    out.push('-');
                                    out.push(l1.to_ascii_uppercase());
                                }
                                let (u0, u1) = (lo.max('A'), hi.min('Z'));
                                if u0 <= u1 {
                                    out.push(u0.to_ascii_lowercase());
                                    out.push('-');
                                    out.push(u1.to_ascii_lowercase());
                                }
                            }
                            continue;
                        }
                        *idx = dash_idx;
                    }
                    if let Some(ch) = lo_ch.filter(char::is_ascii_alphabetic) {
                        out.push(ch.to_ascii_lowercase());
                        out.push(ch.to_ascii_uppercase());
                        continue;
                    }
                }
                out.push_str(&lo_raw);
            }
        }
    }
}

fn translate_python_ascii(pattern: &str) -> std::borrow::Cow<'_, str> {
    if !pattern.contains("(?") {
        return std::borrow::Cow::Borrowed(pattern);
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len());
    let mut stack: Vec<ReFlags> = Vec::new();
    let mut flags = ReFlags::default();
    let mut idx = 0;
    while idx < chars.len() {
        let c = chars[idx];
        if flags.verbose && c == '#' {
            while idx < chars.len() {
                let ch = chars[idx];
                out.push(ch);
                idx += 1;
                if ch == '\n' {
                    break;
                }
            }
            continue;
        }
        if c == '\\' {
            if flags.ascii
                && let Some(&next) = chars.get(idx + 1)
            {
                let replacement = match next {
                    'w' => Some("[0-9A-Za-z_]"),
                    'W' => Some("[^0-9A-Za-z_]"),
                    'd' => Some("[0-9]"),
                    'D' => Some("[^0-9]"),
                    's' => Some(r"[\x09-\x0d\x20]"),
                    'S' => Some(r"[^\x09-\x0d\x20]"),
                    'b' => Some("(?:(?<=[0-9A-Za-z_])(?![0-9A-Za-z_])|(?<![0-9A-Za-z_])(?=[0-9A-Za-z_]))"),
                    'B' => Some("(?:(?<=[0-9A-Za-z_])(?=[0-9A-Za-z_])|(?<![0-9A-Za-z_])(?![0-9A-Za-z_]))"),
                    _ => None,
                };
                if let Some(r) = replacement {
                    out.push_str(r);
                    idx += 2;
                    continue;
                }
            }
            let esc = consume_escape(&chars, &mut idx, false);
            if flags.ascii
                && flags.icase
                && let Some(ch) = parse_escaped_char(&esc, false).filter(char::is_ascii_alphabetic)
            {
                out.push('[');
                out.push(ch.to_ascii_lowercase());
                out.push(ch.to_ascii_uppercase());
                out.push(']');
            } else {
                out.push_str(&esc);
            }
            continue;
        }
        if c == '[' {
            translate_class(&chars, &mut idx, flags, &mut out);
            continue;
        }
        if c == '(' {
            if chars.get(idx + 1) == Some(&'?') {
                if chars.get(idx + 2) == Some(&'#') {
                    while idx < chars.len() {
                        let ch = chars[idx];
                        out.push(ch);
                        idx += 1;
                        if ch == ')' {
                            break;
                        }
                    }
                    continue;
                }
                if let Some(parsed) = parse_inline_flags(&chars[idx + 2..]) {
                    let old = flags;
                    let mut new = flags;
                    for f in parsed.on.chars() {
                        match f {
                            'a' => new.ascii = true,
                            'u' => new.ascii = false,
                            'i' => new.icase = true,
                            'x' => new.verbose = true,
                            _ => {}
                        }
                    }
                    for f in parsed.off.chars() {
                        match f {
                            'i' => new.icase = false,
                            'x' => new.verbose = false,
                            _ => {}
                        }
                    }
                    if !old.ascii && !new.ascii {
                        for &ch in &chars[idx..idx + 2 + parsed.consumed] {
                            out.push(ch);
                        }
                    } else {
                        let mut em_on: String = parsed.on.chars().filter(|&f| !matches!(f, 'a' | 'i')).collect();
                        let mut em_off: String = parsed.off.chars().filter(|&f| f != 'i').collect();
                        if new.engine_icase() && !old.engine_icase() {
                            em_on.push('i');
                        } else if !new.engine_icase() && old.engine_icase() {
                            em_off.push('i');
                        }
                        if parsed.scoped {
                            out.push_str("(?");
                            out.push_str(&em_on);
                            if !em_off.is_empty() {
                                out.push('-');
                                out.push_str(&em_off);
                            }
                            out.push(':');
                        } else if !em_on.is_empty() || !em_off.is_empty() {
                            out.push_str("(?");
                            out.push_str(&em_on);
                            if !em_off.is_empty() {
                                out.push('-');
                                out.push_str(&em_off);
                            }
                            out.push(')');
                        }
                    }
                    if parsed.scoped {
                        stack.push(old);
                    }
                    flags = new;
                    idx += 2 + parsed.consumed;
                    continue;
                }
                if chars.get(idx + 2) == Some(&'P') && chars.get(idx + 3) == Some(&'=') {
                    while idx < chars.len() {
                        let ch = chars[idx];
                        out.push(ch);
                        idx += 1;
                        if ch == ')' {
                            break;
                        }
                    }
                    continue;
                }
                let is_named = (chars.get(idx + 2) == Some(&'P') && chars.get(idx + 3) == Some(&'<'))
                    || (chars.get(idx + 2) == Some(&'<') && !matches!(chars.get(idx + 3), Some('=' | '!')));
                stack.push(flags);
                if is_named {
                    while idx < chars.len() {
                        let ch = chars[idx];
                        out.push(ch);
                        idx += 1;
                        if ch == '>' {
                            break;
                        }
                    }
                } else {
                    out.push('(');
                    out.push('?');
                    idx += 2;
                    if matches!(chars.get(idx), Some('=' | '!' | '>')) {
                        out.push(chars[idx]);
                        idx += 1;
                    } else if chars.get(idx) == Some(&'<') && matches!(chars.get(idx + 1), Some('=' | '!')) {
                        out.push('<');
                        out.push(chars[idx + 1]);
                        idx += 2;
                    }
                }
                continue;
            }
            stack.push(flags);
            out.push('(');
            idx += 1;
            continue;
        }
        if c == ')' {
            if let Some(prev) = stack.pop() {
                flags = prev;
            }
            out.push(')');
            idx += 1;
            continue;
        }
        if flags.ascii && flags.icase && c.is_ascii_alphabetic() {
            out.push('[');
            out.push(c.to_ascii_lowercase());
            out.push(c.to_ascii_uppercase());
            out.push(']');
            idx += 1;
            continue;
        }
        out.push(c);
        idx += 1;
    }
    std::borrow::Cow::Owned(out)
}

pub fn compile(pattern: &str) -> std::result::Result<Regex, String> {
    Regex::new(&translate_python_ascii(pattern)).map_err(|e| e.to_string())
}

pub fn search(pattern: &str, text: &str) -> std::result::Result<bool, String> {
    compile(pattern)?.is_match(text).map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    pub home: PathBuf,
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub gemini: PathBuf,
    pub config: PathBuf,
    #[serde(default)]
    pub legacy_config: PathBuf,
}

impl Folders {
    pub fn from_env() -> Result<Folders> {
        let var = |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = crate::skills::user_home().context("no home folder: set HOME (USERPROFILE on Windows)")?;
        let mut f = Folders::under(&home, var("XDG_CONFIG_HOME").as_deref());
        #[cfg(not(target_os = "linux"))]
        if crate::platform::home_dir().as_deref() == Some(home.as_path()) {
            f.config = crate::platform::config_dir().join(USER_CONFIG_FILE);
        }
        if let Some(p) = var("T3WF_CONFIG") {
            f.config = p.clone();
            f.legacy_config = p;
        }
        if let Some(p) = var("CLAUDE_CONFIG_DIR") {
            f.claude = p;
        }
        if let Some(p) = var("CODEX_HOME") {
            f.codex = p;
        }
        if let Some(p) = var("GEMINI_HOME") {
            f.gemini = p;
        }
        Ok(f)
    }

    pub fn under(home: &Path, config_home: Option<&Path>) -> Folders {
        let config = config_home.map(Path::to_path_buf).unwrap_or_else(|| home.join(".config"));
        Folders {
            home: home.to_path_buf(),
            claude: home.join(".claude"),
            codex: home.join(".codex"),
            gemini: home.join(".gemini"),
            config: crate::platform::config_dir_under(home, config_home).join(USER_CONFIG_FILE),
            legacy_config: config.join("t3-workflow").join("config.json"),
        }
    }

    pub fn user_config(&self) -> PathBuf {
        crate::config::pick_path(self.config.clone(), self.legacy_config.clone())
    }

    pub fn default_claude(&self) -> PathBuf {
        self.home.join(".claude")
    }

    pub fn default_codex(&self) -> PathBuf {
        self.home.join(".codex")
    }

    pub fn manifest(&self) -> PathBuf {
        let beside = |p: &Path| p.with_file_name(crate::skills::MANIFEST_FILE);
        crate::config::pick_path(beside(&self.config), beside(&self.legacy_config))
    }
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

pub fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => py_str(s),
        Value::Array(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => {
            let items: Vec<String> = o.iter().map(|(k, v)| format!("{}: {}", py_str(k), py_repr(v))).collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

pub fn py_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_list(items: &[String]) -> String {
    py_repr(&json!(items))
}

fn skill_ref_ok(s: &str) -> bool {
    let s = s.strip_suffix('\n').unwrap_or(s);
    let word = |w: &str, extra: &[char]| {
        !w.is_empty()
            && w.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') || extra.contains(&c))
    };
    match s.rsplit_once(':') {
        Some((ns, name)) => word(ns, &['/']) && word(name, &[]),
        None => word(s, &[]),
    }
}

fn skill_ref_problem(at: &str, v: &Value) -> Option<String> {
    match v {
        Value::String(s) if skill_ref_ok(s) => None,
        _ => Some(format!("{at}: {} is not a skill name (bare `name` or `namespace:name`)", py_repr(v))),
    }
}

fn nonempty_str(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.is_empty())
}

pub fn step_id_ok(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false };
    first.is_ascii_alphanumeric() && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn scope_rank(scope: &str) -> Option<usize> {
    DELIVERY_SCOPES.iter().position(|s| *s == scope)
}

fn normalize_rel_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut s = replaced.as_str();
    loop {
        if let Some(rest) = s.strip_prefix("./") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix('/') {
            s = rest;
        } else {
            break;
        }
    }
    s.to_string()
}

const MAX_GLOB_BRACE_DEPTH: usize = 16;

fn push_glob_segment(
    chars: &[char],
    idx: &mut usize,
    depth: usize,
    out: &mut String,
) -> std::result::Result<(), String> {
    let in_brace = depth > 0;
    while *idx < chars.len() {
        let c = chars[*idx];
        if in_brace && (c == ',' || c == '}') {
            return Ok(());
        }
        match c {
            '\\' => {
                *idx += 1;
                let Some(&next) = chars.get(*idx) else {
                    return Err("trailing backslash".into());
                };
                out.push_str(&fancy_regex::escape(&next.to_string()));
                *idx += 1;
            }
            '*' => {
                if chars.get(*idx + 1) == Some(&'*') {
                    let start = *idx;
                    while chars.get(*idx) == Some(&'*') {
                        *idx += 1;
                    }
                    let at_start = start == 0
                        || chars.get(start.wrapping_sub(1)) == Some(&'/')
                        || (in_brace && matches!(chars.get(start.wrapping_sub(1)), Some('{' | ',')));
                    if chars.get(*idx) == Some(&'/') && at_start {
                        *idx += 1;
                        out.push_str("(?:[^/]+/)*");
                    } else {
                        out.push_str(".*");
                    }
                } else {
                    *idx += 1;
                    out.push_str("[^/]*");
                }
            }
            '?' => {
                *idx += 1;
                out.push_str("[^/]");
            }
            '[' => {
                *idx += 1;
                let mut negated = false;
                if matches!(chars.get(*idx), Some('!' | '^')) {
                    negated = true;
                    *idx += 1;
                }
                let mut content = String::new();
                if chars.get(*idx) == Some(&']') {
                    content.push_str(r"\]");
                    *idx += 1;
                }
                let mut closed = false;
                while *idx < chars.len() {
                    let ch = chars[*idx];
                    *idx += 1;
                    if ch == ']' {
                        closed = true;
                        break;
                    }
                    if ch == '\\' {
                        let Some(&esc) = chars.get(*idx) else {
                            return Err("unclosed character class '['".into());
                        };
                        *idx += 1;
                        content.push('\\');
                        content.push(esc);
                    } else {
                        content.push(ch);
                    }
                }
                if !closed {
                    return Err("unclosed character class '['".into());
                }
                if content.is_empty() {
                    return Err("empty character class '[]'".into());
                }
                if negated {
                    out.push_str("[^/");
                    out.push_str(&content);
                    out.push(']');
                } else {
                    out.push_str("(?:(?!/)[");
                    out.push_str(&content);
                    out.push_str("])");
                }
            }
            '{' => {
                if depth >= MAX_GLOB_BRACE_DEPTH {
                    return Err(format!("brace nesting exceeds maximum depth ({MAX_GLOB_BRACE_DEPTH})"));
                }
                *idx += 1;
                let mut alts = Vec::new();
                loop {
                    let mut branch = String::new();
                    push_glob_segment(chars, idx, depth + 1, &mut branch)?;
                    alts.push(branch);
                    match chars.get(*idx) {
                        Some(',') => *idx += 1,
                        Some('}') => {
                            *idx += 1;
                            break;
                        }
                        _ => return Err("unclosed brace group '{'".into()),
                    }
                }
                if alts.iter().all(String::is_empty) {
                    return Err("empty brace group '{}'".into());
                }
                out.push_str("(?:");
                out.push_str(&alts.join("|"));
                out.push(')');
            }
            '}' => return Err("unmatched '}'".into()),
            other => {
                *idx += 1;
                out.push_str(&fancy_regex::escape(&other.to_string()));
            }
        }
    }
    Ok(())
}

pub fn compile_glob(pattern: &str) -> std::result::Result<Regex, String> {
    let mut trimmed = pattern.trim();
    loop {
        if let Some(rest) = trimmed.strip_prefix("./") {
            trimmed = rest;
        } else if let Some(rest) = trimmed.strip_prefix('/') {
            trimmed = rest;
        } else {
            break;
        }
    }
    if trimmed.is_empty() {
        return Err("glob pattern must not be empty".into());
    }
    let effective = if trimmed.ends_with('/') { format!("{trimmed}**") } else { trimmed.to_string() };
    let chars: Vec<char> = effective.chars().collect();
    let mut idx = 0;
    let mut regex_src = String::from("^");
    push_glob_segment(&chars, &mut idx, 0, &mut regex_src)?;
    regex_src.push('$');
    Regex::new(&regex_src).map_err(|e| e.to_string())
}

pub fn validate_glob(pattern: &str) -> std::result::Result<(), String> {
    compile_glob(pattern).map(|_| ())
}

pub fn glob_matches(pattern: &str, file: &str) -> std::result::Result<bool, String> {
    let re = compile_glob(pattern)?;
    let normalized = normalize_rel_path(file);
    re.is_match(&normalized).map_err(|e| e.to_string())
}

fn validate_delivery_steps(steps_val: &Value, at: &str, problems: &mut Vec<Option<String>>) {
    let Some(steps) = steps_val.as_array() else {
        problems.push(Some(format!("{at}.delivery.steps: must be a list of step objects")));
        return;
    };
    if steps.is_empty() {
        problems.push(Some(format!("{at}.delivery.steps: must contain at least one step")));
        return;
    }
    let mut seen_ids = HashSet::new();
    let mut saw_builtin_merge = false;
    let mut saw_always_gate = false;
    let mut max_scope_rank = 0usize;
    for (i, step_val) in steps.iter().enumerate() {
        let w = format!("{at}.delivery.steps[{i}]");
        let Some(step) = step_val.as_object() else {
            problems.push(Some(format!("{w}: must be an object")));
            continue;
        };
        let mut extra: Vec<String> =
            step.keys().filter(|k| !DELIVERY_STEP_KEYS.contains(&k.as_str())).cloned().collect();
        if !extra.is_empty() {
            extra.sort();
            problems.push(Some(format!("{w}: unknown keys {}", py_list(&extra))));
        }
        let id = match step.get("id") {
            Some(Value::String(s)) if step_id_ok(s) => {
                if !seen_ids.insert(s.clone()) {
                    problems.push(Some(format!("{w}.id: duplicate step id {}", py_str(s))));
                }
                Some(s.as_str())
            }
            Some(v) => {
                problems.push(Some(format!(
                    "{w}.id: {} must be a non-empty identifier (letters, digits, `-`, `_`, `.`)",
                    py_repr(v)
                )));
                None
            }
            None => {
                problems.push(Some(format!("{w}.id: required")));
                None
            }
        };
        let kind = match step.get("kind") {
            None => None,
            Some(Value::String(k)) if DELIVERY_KINDS.contains(&k.as_str()) => Some(k.as_str()),
            Some(v) => {
                problems.push(Some(format!("{w}.kind: {} is not one of {}", py_repr(v), DELIVERY_KINDS.join(", "))));
                Some("<invalid>")
            }
        };
        match kind {
            Some("builtin") => {
                if id.is_some_and(|s| s != "merge") {
                    problems.push(Some(format!("{w}: kind 'builtin' is only supported for id 'merge'")));
                }
                if saw_builtin_merge {
                    if id != Some("merge") {
                        problems.push(Some(format!("{w}: builtin merge step may appear at most once")));
                    }
                } else if i != 0 {
                    problems.push(Some(format!("{w}: builtin merge step must be first")));
                }
                saw_builtin_merge = true;
                if step.contains_key("skill") {
                    problems.push(Some(format!("{w}: builtin merge step cannot set skill")));
                }
                if step.contains_key("prompt") {
                    problems.push(Some(format!("{w}: builtin merge step cannot set prompt")));
                }
            }
            Some("manual") => {
                if id == Some("merge") {
                    problems.push(Some(format!("{w}: id 'merge' is reserved for kind 'builtin'")));
                }
                if step.contains_key("skill") {
                    problems.push(Some(format!("{w}: manual step cannot set skill")));
                }
                if step.get("prompt").is_none_or(|v| v.as_str().is_none_or(|s| s.trim().is_empty())) {
                    problems.push(Some(format!("{w}.prompt: manual step requires a non-empty prompt string")));
                }
            }
            Some("skill") | None => {
                if id == Some("merge") {
                    problems.push(Some(format!("{w}: id 'merge' is reserved for kind 'builtin'")));
                }
                if step.contains_key("prompt") {
                    problems.push(Some(format!("{w}: skill step cannot set prompt")));
                }
                match step.get("skill") {
                    Some(s) => problems.push(skill_ref_problem(&format!("{w}.skill"), s)),
                    None if kind == Some("skill") => {
                        problems.push(Some(format!("{w}.skill: kind 'skill' requires a skill name")));
                    }
                    None => {
                        problems.push(Some(format!("{w}: must set kind ('builtin' or 'manual') or skill")));
                    }
                }
            }
            Some(_) => {}
        }
        match step.get("gate") {
            Some(Value::String(g)) if DELIVERY_GATES.contains(&g.as_str()) => {
                if g == "always" {
                    saw_always_gate = true;
                } else if g == "chain" && !saw_always_gate {
                    problems.push(Some(format!("{w}.gate: 'chain' requires a preceding step with gate 'always'")));
                }
            }
            Some(v) => {
                problems.push(Some(format!("{w}.gate: {} is not one of {}", py_repr(v), DELIVERY_GATES.join(", "))))
            }
            None => problems.push(Some(format!("{w}.gate: required (one of {})", DELIVERY_GATES.join(", ")))),
        }
        let scope = match step.get("scope") {
            None => Some("pr"),
            Some(Value::String(s)) if DELIVERY_SCOPES.contains(&s.as_str()) => Some(s.as_str()),
            Some(v) => {
                problems.push(Some(format!("{w}.scope: {} is not one of {}", py_repr(v), DELIVERY_SCOPES.join(", "))));
                None
            }
        };
        if let Some(scope) = scope {
            if kind == Some("builtin") && scope != "pr" {
                problems.push(Some(format!("{w}.scope: builtin merge step must have scope 'pr'")));
            }
            if let Some(rank) = scope_rank(scope) {
                if rank < max_scope_rank {
                    problems.push(Some(format!("{w}.scope: {scope:?} cannot follow a broader scope")));
                } else {
                    max_scope_rank = rank;
                }
            }
        }
        if let Some(paths_val) = step.get("paths") {
            match paths_val.as_array() {
                None => problems.push(Some(format!("{w}.paths: must be a list of glob patterns"))),
                Some(a) if a.is_empty() => {
                    problems.push(Some(format!("{w}.paths: must be a non-empty list of glob patterns")))
                }
                Some(a) => {
                    for (j, p) in a.iter().enumerate() {
                        match p.as_str() {
                            Some(s) => {
                                if let Err(e) = validate_glob(s) {
                                    problems.push(Some(format!("{w}.paths[{j}]: invalid glob {}: {e}", py_str(s))));
                                }
                            }
                            None => problems.push(Some(format!("{w}.paths[{j}]: {} must be a string", py_repr(p)))),
                        }
                    }
                }
            }
        }
        if let Some(watch_val) = step.get("watch")
            && !watch_val.is_boolean()
        {
            problems.push(Some(format!("{w}.watch: must be a boolean")));
        }
    }
}

fn review_problems(w: &str, v: &Value, overlay: bool, problems: &mut Vec<Option<String>>) {
    match v {
        Value::Null => {}
        Value::String(_) => problems.push(skill_ref_problem(w, v)),
        Value::Object(o) => {
            let mut extra: Vec<String> = o.keys().filter(|k| !REVIEW_KEYS.contains(&k.as_str())).cloned().collect();
            if !extra.is_empty() {
                extra.sort();
                problems.push(Some(format!("{w}: unknown keys {}; keys are skill, args", py_list(&extra))));
            }
            match o.get("skill") {
                Some(s) => problems.push(skill_ref_problem(&format!("{w}.skill"), s)),
                None if !overlay => problems.push(Some(format!("{w}.skill: required"))),
                None if !o.contains_key("args") => problems.push(Some(format!("{w}: must set skill or args"))),
                None => {}
            }
            match o.get("args") {
                None => {}
                Some(Value::Null) if overlay => {}
                Some(a) if a.as_str().is_some_and(|s| !s.trim().is_empty()) => {}
                Some(_) if overlay => problems.push(Some(format!("{w}.args: must be a non-empty string or null"))),
                Some(_) => problems.push(Some(format!("{w}.args: must be a non-empty string"))),
            }
        }
        _ => problems.push(Some(format!("{w}: {} is not a skill name or an object with skill and args", py_repr(v)))),
    }
}

fn passes_problems(w: &str, p: &Value, problems: &mut Vec<Option<String>>) {
    match p.as_array() {
        None => problems.push(Some(format!("{w}: must be a list of skill names"))),
        Some(a) => {
            for (i, v) in a.iter().enumerate() {
                problems.push(skill_ref_problem(&format!("{w}[{i}]"), v));
            }
        }
    }
}

fn model_spec_problems(w: &str, spec: &Value, problems: &mut Vec<Option<String>>) {
    let obj = spec.as_object();
    if let Some(o) = obj.filter(|o| o.contains_key("pool")) {
        if o.len() != 1 {
            problems.push(Some(format!("{w}: a pool sets the model and effort, so pool stands alone")));
        } else if !nonempty_str(&o["pool"]) {
            problems.push(Some(format!("{w}.pool: must be a non-empty string")));
        }
    } else if obj.is_none_or(|o| o.keys().any(|k| !["model", "effort", "provider"].contains(&k.as_str()))) {
        problems.push(Some(format!(
            "{w}: must be an object with model, and optionally effort and provider, or with pool alone"
        )));
    } else if let Some(o) = obj {
        for (k, v) in o {
            if !nonempty_str(v) {
                problems.push(Some(format!("{w}.{k}: must be a non-empty string")));
            }
        }
    }
}

fn models_problems(w: &str, m: &Value, overlay: bool, problems: &mut Vec<Option<String>>) {
    let Some(m) = m.as_object() else {
        problems.push(Some(format!("{w}: must be an object keyed by {}", MODEL_ROLES.join(", "))));
        return;
    };
    for (role, spec) in m {
        let w = format!("{w}.{role}");
        let reviewer = role == REVIEWER_ROLE;
        if !MODEL_ROLES.contains(&role.as_str()) {
            problems.push(Some(format!("{w}: unknown role; roles are {}", MODEL_ROLES.join(", "))));
            continue;
        }
        model_value_problems(&w, spec, overlay || reviewer, problems);
    }
}

fn model_value_problems(w: &str, spec: &Value, nullable: bool, problems: &mut Vec<Option<String>>) {
    match spec {
        Value::Null if nullable => {}
        Value::Array(chain) if chain.is_empty() => {
            let none = if nullable { ", or use null for none" } else { "" };
            problems.push(Some(format!("{w}: list at least one model or pool{none}")))
        }
        Value::Array(chain) => {
            for (i, entry) in chain.iter().enumerate() {
                let at = format!("{w}[{i}]");
                if entry.as_object().is_some_and(|o| !o.contains_key("model") && !o.contains_key("pool")) {
                    problems.push(Some(format!("{at}: a list entry needs model or pool")));
                } else {
                    model_spec_problems(&at, entry, problems);
                }
            }
        }
        _ => model_spec_problems(w, spec, problems),
    }
}

pub fn launch_value_ok(v: &Value) -> bool {
    let mut problems = Vec::new();
    model_value_problems("", v, false, &mut problems);
    problems.iter().all(Option::is_none)
}

fn standalone_problems(w: &str, v: &Value, problems: &mut Vec<Option<String>>) {
    if v.as_object().is_some_and(|o| !o.contains_key("model") && !o.contains_key("pool")) {
        problems.push(Some(format!("{w}: needs model or pool")));
    } else {
        model_value_problems(w, v, false, problems);
    }
}

pub fn builtin_tier(name: &str) -> Option<Value> {
    BUILTIN_TIERS.iter().find(|(t, _, _)| t.eq_ignore_ascii_case(name)).map(|(_, model, effort)| {
        let mut spec = json!({"provider": DEFAULT_PROVIDER, "model": model});
        if let Some(e) = effort {
            spec["effort"] = json!(e);
        }
        spec
    })
}

pub fn word_problem(w: &str, what: &str, name: &str) -> Option<String> {
    if !step_id_ok(name) {
        Some(format!("{w}: {} is not a {what} (letters, digits, `-`, `_`, `.`)", py_str(name)))
    } else if name.len() > ROLE_WORD_CAP {
        Some(format!("{w}: a {what} has at most {ROLE_WORD_CAP} characters"))
    } else {
        None
    }
}

pub fn tier_names(cfg: &Map<String, Value>) -> Vec<String> {
    let user = cfg.get(TIERS_KEY).and_then(Value::as_object).into_iter().flat_map(|t| t.keys().cloned());
    let builtin = BUILTIN_TIERS.iter().map(|(t, _, _)| t.to_string());
    let mut names: Vec<String> = Vec::new();
    for n in user.chain(builtin) {
        if !names.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
            names.push(n);
        }
    }
    names
}

pub fn tiers_keyed_problems(at: &str, v: &Value) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let mut top = Vec::new();
    let mut by_key: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(tiers) = v.as_object() else {
        top.push(format!("{at}.{TIERS_KEY}: must be an object keyed by tier name"));
        return (top, by_key);
    };
    let mut seen = HashSet::new();
    for (name, spec) in tiers {
        let w = format!("{at}.{TIERS_KEY}.{name}");
        let mut entry: Vec<Option<String>> = Vec::new();
        match word_problem(&w, "tier name", name) {
            Some(p) => entry.push(Some(p)),
            None if !seen.insert(name.to_ascii_lowercase()) => {
                entry.push(Some(format!("{w}: duplicate tier {} (names ignore case)", py_str(name))))
            }
            None => {}
        }
        standalone_problems(&w, spec, &mut entry);
        let found: Vec<String> = entry.into_iter().flatten().collect();
        if !found.is_empty() {
            by_key.entry(name.clone()).or_default().extend(found);
        }
    }
    (top, by_key)
}

fn tiers_problems(at: &str, v: &Value, problems: &mut Vec<Option<String>>) {
    let (top, by_key) = tiers_keyed_problems(at, v);
    problems.extend(top.into_iter().map(Some));
    if let Some(tiers) = v.as_object() {
        for name in tiers.keys() {
            if let Some(list) = by_key.get(name) {
                problems.extend(list.iter().cloned().map(Some));
            }
        }
    }
}

pub fn bindings_keyed_problems(at: &str, v: &Value, tiers: &[String]) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let mut top = Vec::new();
    let mut by_key: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(roles) = v.as_object() else {
        top.push(format!("{at}.{ROLES_KEY}: must be an object keyed by role name"));
        return (top, by_key);
    };
    let mut seen = HashSet::new();
    for (name, binding) in roles {
        let w = format!("{at}.{ROLES_KEY}.{name}");
        let mut entry: Vec<Option<String>> = Vec::new();
        match word_problem(&w, "role name", name) {
            Some(p) => entry.push(Some(p)),
            None if MODEL_ROLES.iter().any(|r| r.eq_ignore_ascii_case(name)) => {
                entry.push(Some(format!("{w}: {} is a built-in model role; set it under models", py_str(name))))
            }
            None if !seen.insert(name.to_ascii_lowercase()) => {
                entry.push(Some(format!("{w}: duplicate role name {} (names ignore case)", py_str(name))))
            }
            None => {}
        }
        if let Some(tier) = binding.as_object().and_then(|o| o.get(TIER_KEY)) {
            if binding.as_object().is_some_and(|o| o.len() != 1) {
                entry.push(Some(format!("{w}: a tier binding names the tier alone")));
            }
            match tier.as_str() {
                None => entry.push(Some(format!("{w}.{TIER_KEY}: must be a tier name"))),
                Some(t) if !tiers.iter().any(|n| n.eq_ignore_ascii_case(t)) => entry.push(Some(format!(
                    "{w}.{TIER_KEY}: {} names no tier; tiers are {}",
                    py_str(t),
                    tiers.join(", ")
                ))),
                Some(_) => {}
            }
        } else {
            standalone_problems(&w, binding, &mut entry);
        }
        let found: Vec<String> = entry.into_iter().flatten().collect();
        if !found.is_empty() {
            by_key.entry(name.clone()).or_default().extend(found);
        }
    }
    (top, by_key)
}

fn bindings_problems(at: &str, v: &Value, tiers: &[String], problems: &mut Vec<Option<String>>) {
    let (top, by_key) = bindings_keyed_problems(at, v, tiers);
    problems.extend(top.into_iter().map(Some));
    if let Some(roles) = v.as_object() {
        for name in roles.keys() {
            if let Some(list) = by_key.get(name) {
                problems.extend(list.iter().cloned().map(Some));
            }
        }
    }
}

fn profiles_problems(at: &str, v: &Value, problems: &mut Vec<Option<String>>) {
    let Some(profiles) = v.as_object() else {
        problems.push(Some(format!("{at}.profiles: must be an object keyed by profile name")));
        return;
    };
    let mut seen = HashSet::new();
    for (name, overlay) in profiles {
        let w = format!("{at}.profiles.{name}");
        if !step_id_ok(name) {
            problems
                .push(Some(format!("{w}: {} is not a profile name (letters, digits, `-`, `_`, `.`)", py_str(name))));
        } else if !seen.insert(name.to_ascii_lowercase()) {
            problems.push(Some(format!("{w}: duplicate profile name {} (names ignore case)", py_str(name))));
        }
        let Some(o) = overlay.as_object() else {
            problems.push(Some(format!("{w}: must be an object with models, review or passes")));
            continue;
        };
        if o.is_empty() {
            problems.push(Some(format!("{w}: must set models, review or passes")));
        }
        let mut extra: Vec<String> = o.keys().filter(|k| !PROFILE_KEYS.contains(&k.as_str())).cloned().collect();
        if !extra.is_empty() {
            extra.sort();
            problems.push(Some(format!("{w}: unknown keys {}; keys are {}", py_list(&extra), PROFILE_KEYS.join(", "))));
        }
        if let Some(m) = o.get("models") {
            models_problems(&format!("{w}.models"), m, true, problems);
        }
        if let Some(r) = o.get("review") {
            review_problems(&format!("{w}.review"), r, true, problems);
        }
        if let Some(p) = o.get("passes") {
            passes_problems(&format!("{w}.passes"), p, problems);
        }
    }
}

fn routes_problems(at: &str, v: &Value, problems: &mut Vec<Option<String>>) {
    let Some(routes) = v.as_array() else {
        problems.push(Some(format!("{at}.routes: must be a list of {{\"paths\", \"profile\"}} objects")));
        return;
    };
    for (i, route) in routes.iter().enumerate() {
        let w = format!("{at}.routes[{i}]");
        let keys: HashSet<&str> = route.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
        if !route.is_object() || keys != HashSet::from(["paths", "profile"]) {
            problems.push(Some(format!("{w}: needs exactly the keys paths and profile")));
            continue;
        }
        if !nonempty_str(&route["profile"]) {
            problems.push(Some(format!("{w}.profile: must be a non-empty string")));
        }
        match route["paths"].as_array() {
            Some(a) if !a.is_empty() => {
                for (j, p) in a.iter().enumerate() {
                    match p.as_str() {
                        Some(s) => {
                            if let Err(e) = validate_glob(s) {
                                problems.push(Some(format!("{w}.paths[{j}]: invalid glob {}: {e}", py_str(s))));
                            }
                        }
                        None => problems.push(Some(format!("{w}.paths[{j}]: {} must be a string", py_repr(p)))),
                    }
                }
            }
            _ => problems.push(Some(format!("{w}.paths: must be a non-empty list of glob patterns"))),
        }
    }
}

fn positive_int(v: &Value) -> Option<u64> {
    v.as_u64().filter(|n| (1..=MAX_SEATS).contains(n))
}

fn roles_problems(at: &str, v: &Value, problems: &mut Vec<Option<String>>) {
    let Some(roles) = v.as_object() else {
        problems.push(Some(format!("{at}.{ROLES_KEY}: must be an object keyed by role name")));
        return;
    };
    if roles.len() > MAX_ROLES {
        problems.push(Some(format!("{at}.{ROLES_KEY}: declares {} roles; at most {MAX_ROLES}", roles.len())));
    }
    let mut seen = HashSet::new();
    for (name, entry) in roles {
        let w = format!("{at}.{ROLES_KEY}.{name}");
        if !step_id_ok(name) {
            problems.push(Some(format!("{w}: {} is not a role name (letters, digits, `-`, `_`, `.`)", py_str(name))));
        } else if name.len() > ROLE_WORD_CAP {
            problems.push(Some(format!("{w}: a role name has at most {ROLE_WORD_CAP} characters")));
        } else if MODEL_ROLES.iter().any(|r| r.eq_ignore_ascii_case(name)) {
            problems.push(Some(format!(
                "{w}: {} is a built-in model role; set it under models, or pick another name",
                py_str(name)
            )));
        } else if !seen.insert(name.to_ascii_lowercase()) {
            problems.push(Some(format!("{w}: duplicate role name {} (names ignore case)", py_str(name))));
        }
        let Some(o) = entry.as_object() else {
            problems.push(Some(format!("{w}: must be an object with description and side")));
            continue;
        };
        let mut extra: Vec<String> = o.keys().filter(|k| !ROLE_KEYS.contains(&k.as_str())).cloned().collect();
        if !extra.is_empty() {
            extra.sort();
            problems.push(Some(format!("{w}: unknown keys {}; keys are {}", py_list(&extra), ROLE_KEYS.join(", "))));
        }
        match o.get("description").and_then(Value::as_str) {
            Some(d) if d.chars().count() > ROLE_TEXT_CAP => {
                problems.push(Some(format!("{w}.description: must be at most {ROLE_TEXT_CAP} characters")))
            }
            Some(d) if !d.is_empty() => {}
            _ => problems.push(Some(format!("{w}.description: must be a non-empty string"))),
        }
        match o.get("side") {
            Some(s) if s.as_str().is_some_and(|s| ROLE_SIDES.contains(&s)) => {}
            Some(s) => problems.push(Some(format!("{w}.side: {} is not one of {}", py_repr(s), ROLE_SIDES.join(", ")))),
            None => problems.push(Some(format!("{w}.side: must be one of {}", ROLE_SIDES.join(", ")))),
        }
        if let Some(t) = o.get("tier")
            && !t.as_str().is_some_and(step_id_ok)
        {
            problems.push(Some(format!("{w}.tier: must be a tier name (letters, digits, `-`, `_`, `.`)")));
        } else if o.get("tier").and_then(Value::as_str).is_some_and(|t| t.len() > ROLE_WORD_CAP) {
            problems.push(Some(format!("{w}.tier: a tier name has at most {ROLE_WORD_CAP} characters")));
        }
        if let Some(n) = o.get("needs") {
            match n.as_array() {
                None => problems.push(Some(format!("{w}.needs: must be a list of capability tags"))),
                Some(tags) => {
                    if tags.len() > MAX_NEEDS {
                        problems.push(Some(format!("{w}.needs: lists {} tags; at most {MAX_NEEDS}", tags.len())));
                    }
                    let mut seen_tags = HashSet::new();
                    for (i, t) in tags.iter().enumerate() {
                        match t.as_str().filter(|t| step_id_ok(t)) {
                            None => problems.push(Some(format!(
                                "{w}.needs[{i}]: {} is not a capability tag (letters, digits, `-`, `_`, `.`)",
                                py_repr(t)
                            ))),
                            Some(t) if t.len() > ROLE_WORD_CAP => problems.push(Some(format!(
                                "{w}.needs[{i}]: a capability tag has at most {ROLE_WORD_CAP} characters"
                            ))),
                            Some(t) if !seen_tags.insert(t.to_ascii_lowercase()) => {
                                problems.push(Some(format!("{w}.needs[{i}]: duplicate tag {}", py_str(t))))
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
        }
        let seats = match o.get("seats") {
            None => Some(1),
            Some(s) => {
                let n = positive_int(s);
                if n.is_none() {
                    problems
                        .push(Some(format!("{w}.seats: {} must be a whole number from 1 to {MAX_SEATS}", py_repr(s))));
                }
                n
            }
        };
        if let Some(f) = o.get("minFamilies") {
            match (positive_int(f), seats) {
                (None, _) => problems.push(Some(format!(
                    "{w}.minFamilies: {} must be a whole number from 1 to {MAX_SEATS}",
                    py_repr(f)
                ))),
                (Some(n), Some(seats)) if n > seats => {
                    problems.push(Some(format!("{w}.minFamilies: {n} is more than the role's {seats} seat(s)")))
                }
                _ => {}
            }
        }
    }
}

fn role_catalog(cfg: &Map<String, Value>, label: &str) -> Vec<Value> {
    let Some(roles) = cfg.get(ROLES_KEY).and_then(Value::as_object) else { return Vec::new() };
    roles
        .iter()
        .map(|(name, o)| {
            json!({
                "role": name,
                "description": o["description"],
                "side": o["side"],
                "tier": o.get("tier").cloned().unwrap_or(Value::Null),
                "needs": o.get("needs").cloned().unwrap_or_else(|| json!([])),
                "seats": o.get("seats").cloned().unwrap_or_else(|| json!(1)),
                "minFamilies": o.get("minFamilies").cloned().unwrap_or_else(|| json!(1)),
                "catalog": label,
            })
        })
        .collect()
}

pub fn role_info(role: &Value) -> Vec<String> {
    let name = role["role"].as_str().unwrap_or_default();
    let side = role["side"].as_str().unwrap_or_default();
    let line = match role["tier"].as_str() {
        Some(tier) => {
            format!("role {name}: no binding and no default for tier {tier}, so it resolves through models.{side}")
        }
        None => format!("role {name}: no binding, so it resolves through models.{side}"),
    };
    vec![line]
}

#[derive(Clone, Debug)]
pub struct RolePlan {
    pub binding: Value,
    pub value: Value,
    pub source: &'static str,
    pub via: String,
}

pub fn role_view(role: &Value, models: &Value) -> Value {
    let side = role["side"].as_str().unwrap_or("worker");
    let mut out = match &models[side] {
        Value::Object(m) => Value::Object(m.clone()),
        _ => json!({"source": "default", "spec": null}),
    };
    let needs = capabilities::needs_of(role);
    capabilities::settle_needs(&mut out, &needs);
    capabilities::needs_selection(&mut out, &needs);
    role_meta(&mut out, role, side, None);
    out
}

pub fn role_side(role: &Value) -> &str {
    role["side"].as_str().unwrap_or("worker")
}

pub fn role_needs_key(role: &Value) -> Option<(String, Vec<String>)> {
    let mut needs: Vec<String> = capabilities::needs_of(role).iter().map(|n| n.to_ascii_lowercase()).collect();
    if needs.is_empty() {
        return None;
    }
    needs.sort();
    Some((role_side(role).to_string(), needs))
}

pub fn role_needs_local(eff: &mut Value, tagger: &capabilities::Tagger) {
    let mut entries = BTreeMap::new();
    for role in eff["roles"].as_array().cloned().unwrap_or_default() {
        let (Some(name), Some((side, needs))) = (role["role"].as_str(), role_needs_key(&role)) else { continue };
        if !through_side(&role) {
            continue;
        }
        let mut entry = eff["models"][&side].clone();
        capabilities::mark_needs(&mut entry, &side, &needs, tagger);
        let caller = if side == REVIEWER_ROLE {
            Caller::worker(&eff["models"], &Caps::Unchecked, None)
        } else {
            Caller::default()
        };
        choose_reviewer(&mut entry, &caller, &Caps::Unchecked, &|_, _| PoolLook::Unchecked);
        capabilities::settle_needs(&mut entry, &needs);
        entries.insert(name.to_string(), entry);
    }
    refresh_roles_with(eff, &entries);
    profile_needs(eff, tagger);
}

pub fn profile_needs(eff: &mut Value, tagger: &capabilities::Tagger) {
    let profiles = eff["profiles"].as_array().cloned().unwrap_or_default();
    for r in eff["roles"].as_array_mut().into_iter().flatten() {
        let needs = capabilities::needs_of(r);
        if needs.is_empty() || !through_side(r) {
            continue;
        }
        let mut found = Vec::new();
        for p in &profiles {
            let name = p["name"].as_str().unwrap_or_default();
            for (side, m) in profile_set_models(p).into_iter().filter(|(side, _)| side == role_side(r)) {
                if let Some(why) = capabilities::unmet(m, &side, &needs, tagger) {
                    found.push(json!({"profile": name, "problem": profile_capped(&why, name)}));
                }
            }
        }
        if !found.is_empty() {
            r["profileProblems"] = json!(found);
        }
    }
}

pub struct RoleLooks {
    pub pools: BTreeMap<String, PoolLook>,
    pub failures: BTreeMap<(String, Vec<String>), RolePoolFailure>,
}

pub enum RolePoolFailure {
    Unmet(String),
    Unavailable(String),
}

fn bound_view(
    role: &Value,
    plan: &RolePlan,
    caps: &Caps,
    look: Option<&RoleLooks>,
    tagger: &capabilities::Tagger,
) -> Value {
    let name = role["role"].as_str().unwrap_or_default();
    let side = role_side(role);
    let slot = ModelSlot::from_value(format!("role.{name}"), &plan.value, plan.source.to_string());
    let mut out = model_entry(&slot, caps);
    let needs = capabilities::needs_of(role);
    capabilities::mark_needs(&mut out, side, &needs, tagger);
    let key = role_needs_key(role).map(|(_, needs)| needs).unwrap_or_default();
    let failure = |pool: &str| look?.failures.get(&(pool.to_string(), key.clone()));
    capabilities::mark_unready(&mut out, &key, &|pool| match failure(pool) {
        Some(RolePoolFailure::Unmet(why)) => Some(why.clone()),
        _ => None,
    });
    let pool_look = |pool: &str| match (look, failure(pool)) {
        (None, _) if tagger.missing_pool(pool) => PoolLook::Missing,
        (None, _) => PoolLook::Unchecked,
        (_, Some(RolePoolFailure::Unavailable(why))) => PoolLook::Unrunnable(why.clone()),
        (Some(look), _) => look.pools.get(pool).cloned().unwrap_or(PoolLook::Missing),
    };
    if out["chain"].is_array() {
        if look.is_some() {
            require_caps(&mut out, caps);
        }
        choose_reviewer(&mut out, &Caller::default(), caps, &|pool, _| pool_look(pool));
    } else if look.is_some()
        && out["problem"].is_null()
        && let Some(pool) = out["spec"]["pool"].as_str()
    {
        match pool_look(pool) {
            PoolLook::Missing => out["problem"] = json!(format!("pool {pool} is not in inspan's config")),
            PoolLook::Unrunnable(why) => out["problem"] = json!(why),
            PoolLook::Ready { .. } | PoolLook::Unchecked | PoolLook::Inconclusive => {}
        }
    }
    capabilities::settle_needs(&mut out, &needs);
    role_meta(&mut out, role, side, Some(plan));
    out
}

pub fn require_caps(entry: &mut Value, caps: &Caps) {
    if caps.get().is_some() {
        return;
    }
    for c in entry["chain"].as_array_mut().into_iter().flatten() {
        if c["problem"].is_null() && c["spec"]["model"].is_string() {
            c["problem"] = json!(format!("unverified: {}", caps.why()));
        }
    }
}

fn profile_capped(text: &str, profile: &str) -> String {
    match text.char_indices().nth(ROLE_TEXT_CAP) {
        None => text.to_string(),
        Some((end, _)) => format!("{}... (in full from wf.slot(\"role\", {{ profile: {profile:?} }}))", &text[..end]),
    }
}

fn role_list_entry(role: &Value, entry: &Value, plan: Option<&RolePlan>) -> Value {
    let side = role_side(role);
    let whole = match plan {
        Some(_) => "from wf.slot(\"role\")".to_string(),
        None => format!("under models.{side}"),
    };
    let mut out = json!({"source": "default", "spec": null});
    for k in ROLE_LIST_KEYS {
        if let Some(v) = entry.get(*k) {
            out[*k] = match (*k, v.as_str()) {
                ("problem", Some(_)) if plan.is_none() => {
                    json!(format!("models.{side} cannot run; its problem says why"))
                }
                ("problem" | "note" | "warning", Some(text)) => json!(capped(text, &whole)),
                _ => v.clone(),
            };
        }
    }
    if let Some(text) = entry["needsProblem"].as_str() {
        let text = needs_capped(text);
        out["problem"] = json!(text);
        out["needsProblem"] = json!(text);
    }
    if plan.is_some()
        && let Some(chain) = entry["chain"].as_array()
    {
        let short = |c: &Value| match c["problem"].as_str() {
            Some(p) => json!({"spec": c["spec"], "problem": capped(p, &whole)}),
            None => json!({"spec": c["spec"]}),
        };
        out["chain"] = json!(chain.iter().map(short).collect::<Vec<_>>());
        out["chosen"] = entry["chosen"].clone();
    }
    role_meta(&mut out, role, side, plan);
    out
}

fn needs_capped(text: &str) -> String {
    match text.char_indices().nth(ROLE_TEXT_CAP) {
        None => text.to_string(),
        Some((end, _)) => format!("{}... (in full from wf.slot(\"role\"))", &text[..end]),
    }
}

const ROLE_TEXT_CAP: usize = 200;

fn capped(text: &str, whole: &str) -> String {
    match text.char_indices().nth(ROLE_TEXT_CAP) {
        None => text.to_string(),
        Some((end, _)) => format!("{}... (in full {whole})", &text[..end]),
    }
}

fn role_meta(out: &mut Value, role: &Value, side: &str, plan: Option<&RolePlan>) {
    out["slot"] = json!(format!("role.{}", role["role"].as_str().unwrap_or_default()));
    for k in ROLE_META {
        out[*k] = role[*k].clone();
    }
    match plan {
        Some(p) => {
            out["source"] = json!(p.source);
            out["binding"] = p.binding.clone();
            out["via"] = json!(p.via);
            out["info"] = json!([]);
        }
        None => {
            out["binding"] = Value::Null;
            out["via"] = json!(format!("models.{side}"));
            out["info"] = json!(role_info(role));
        }
    }
}

fn default_cannot_run(role: &Value, plan: &RolePlan, bound: &Value, caps: &Caps) -> Option<String> {
    if plan.source != BUILTIN_TIER_SOURCE || !plan.binding.is_null() {
        return None;
    }
    let why = match (bound["problem"].as_str(), caps) {
        (Some(problem), _) => format!("cannot run ({problem})"),
        (None, Caps::Failed(_)) => format!("cannot be checked ({})", caps.why()),
        (None, _) => return None,
    };
    Some(format!(
        "role {}: the built-in default for tier {} {why}, so it resolves through models.{}",
        role["role"].as_str().unwrap_or_default(),
        role["tier"].as_str().unwrap_or_default(),
        role["side"].as_str().unwrap_or_default()
    ))
}

pub fn through_side(role: &Value) -> bool {
    role["via"].as_str().is_none_or(|v| v.starts_with("models."))
}

pub fn refresh_roles(eff: &mut Value) {
    refresh_roles_with(eff, &BTreeMap::new());
}

pub fn refresh_roles_with(eff: &mut Value, entries: &BTreeMap<String, Value>) {
    let Some(roles) = eff["roles"].as_array().cloned() else { return };
    let fresh: Vec<Value> = roles
        .iter()
        .map(|r| {
            if !through_side(r) {
                return r.clone();
            }
            let own = r["role"].as_str().and_then(|n| entries.get(n));
            let mut out = role_list_entry(r, own.unwrap_or(&eff["models"][role_side(r)]), None);
            if let Some(info) = r.get("info") {
                out["info"] = info.clone();
            }
            out
        })
        .collect();
    eff["roles"] = json!(fresh);
}

pub fn role_names(eff: &Value) -> Vec<String> {
    eff["roles"].as_array().into_iter().flatten().filter_map(|r| r["role"].as_str()).map(String::from).collect()
}

pub fn find_role<'a>(eff: &'a Value, name: &str) -> Option<&'a Value> {
    eff["roles"].as_array()?.iter().find(|r| r["role"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
}

pub fn role_line(r: &Value) -> String {
    let mut about = vec![format!("{} side", r["side"].as_str().unwrap_or_default())];
    if let Some(t) = r["tier"].as_str() {
        about.push(format!("tier {t}"));
    }
    let needs = strings(&r["needs"]);
    if !needs.is_empty() {
        about.push(format!("needs {}", needs.join(", ")));
    }
    let seats = r["seats"].as_u64().unwrap_or(1);
    if seats > 1 {
        about.push(format!("{seats} seats, {} families", r["minFamilies"].as_u64().unwrap_or(1)));
    }
    format!(
        "role {}: {}; {}: {} [{}]",
        r["role"].as_str().unwrap_or_default(),
        about.join(", "),
        r["via"].as_str().unwrap_or_default(),
        model_text(r),
        r["source"].as_str().unwrap_or_default()
    )
}

pub fn validate_slots(cfg: &Map<String, Value>, at: &str) -> Vec<String> {
    let mut problems: Vec<Option<String>> = Vec::new();
    if let Some(r) = cfg.get("review") {
        review_problems(&format!("{at}.review"), r, false, &mut problems);
    }
    if let Some(p) = cfg.get("passes") {
        passes_problems(&format!("{at}.passes"), p, &mut problems);
    }
    if let Some(c) = cfg.get("credentials") {
        match c.as_array() {
            None => {
                problems.push(Some(format!("{at}.credentials: must be a list of {{\"match\", \"skill\"}} objects")))
            }
            Some(a) => {
                for (i, c) in a.iter().enumerate() {
                    let w = format!("{at}.credentials[{i}]");
                    let keys: HashSet<&str> =
                        c.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
                    if !c.is_object() || keys != HashSet::from(["match", "skill"]) {
                        problems.push(Some(format!("{w}: needs exactly the keys match and skill")));
                        continue;
                    }
                    problems.push(skill_ref_problem(&format!("{w}.skill"), &c["skill"]));
                    let compiled = match c["match"].as_str() {
                        Some(p) => compile(p),
                        None => Err("first argument must be string or compiled pattern".into()),
                    };
                    if let Err(e) = compiled {
                        problems.push(Some(format!("{w}.match: not a regular expression: {e}")));
                    }
                }
            }
        }
    }
    if let Some(d) = cfg.get("delivery") {
        match d.as_object() {
            None => problems.push(Some(format!(
                "{at}.delivery: must be an object with steps (and optional closeAfter) or mode (and skill for tag-deploy)"
            ))),
            Some(d) => {
                let allowed = ["mode", "skill", "steps", "closeAfter"];
                let mut extra: Vec<String> = d.keys().filter(|k| !allowed.contains(&k.as_str())).cloned().collect();
                if !extra.is_empty() {
                    extra.sort();
                    problems.push(Some(format!("{at}.delivery: unknown keys {}", py_list(&extra))));
                }
                let has_legacy = d.contains_key("mode") || d.contains_key("skill");
                let has_new = d.contains_key("steps") || d.contains_key("closeAfter");
                if has_legacy && has_new {
                    problems.push(Some(format!(
                        "{at}.delivery: cannot mix steps/closeAfter with legacy mode/skill"
                    )));
                }
                if let Some(m) = d.get("mode")
                    && !m.as_str().is_some_and(|m| DELIVERY_MODES.contains(&m))
                {
                    problems.push(Some(format!(
                        "{at}.delivery.mode: {} is not one of {}",
                        py_repr(m),
                        DELIVERY_MODES.join(", ")
                    )));
                }
                if let Some(s) = d.get("skill") {
                    problems.push(skill_ref_problem(&format!("{at}.delivery.skill"), s));
                }
                if let Some(ca) = d.get("closeAfter")
                    && !ca.as_str().is_some_and(|c| DELIVERY_CLOSE_AFTER.contains(&c))
                {
                    problems.push(Some(format!(
                        "{at}.delivery.closeAfter: {} is not one of {}",
                        py_repr(ca),
                        DELIVERY_CLOSE_AFTER.join(", ")
                    )));
                }
                if let Some(steps) = d.get("steps") {
                    validate_delivery_steps(steps, at, &mut problems);
                }
            }
        }
    }
    if let Some(m) = cfg.get("models") {
        models_problems(&format!("{at}.models"), m, false, &mut problems);
    }
    problems.into_iter().flatten().collect()
}

fn version_ok(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() == Some(CONFIG_VERSION as f64),
        _ => false,
    }
}

pub fn validate_config(cfg: &Map<String, Value>, at: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut extra: Vec<String> = cfg.keys().filter(|k| !TOP_KEYS.contains(&k.as_str())).cloned().collect();
    if !extra.is_empty() {
        extra.sort();
        problems.push(format!("{at}: unknown keys {}; keys are {}", py_list(&extra), TOP_KEYS.join(", ")));
    }
    if let Some(v) = cfg.get("version").filter(|v| !version_ok(v)) {
        problems.push(format!("{at}.version: {}, expected {CONFIG_VERSION}", py_repr(v)));
    }
    if cfg.get("writtenBy").is_some_and(|v| !v.is_string()) {
        problems.push(format!("{at}.writtenBy: must be a release string"));
    }
    if cfg.get("steps").is_some_and(|v| !v.as_array().is_some_and(|a| a.iter().all(Value::is_string))) {
        problems.push(format!("{at}.steps: must be a list of step ids"));
    }
    problems.extend(layer_problems(cfg, at));
    if let Some(t) = cfg.get(TIERS_KEY) {
        let mut found = Vec::new();
        tiers_problems(at, t, &mut found);
        problems.extend(found.into_iter().flatten());
    }
    if let Some(r) = cfg.get(USER_REPOS_KEY) {
        problems.extend(repos_problems(at, r, &tier_names(cfg)));
    }
    if let Some(p) = cfg.get(USER_PROJECTS_KEY) {
        problems.extend(projects_problems(at, p));
    }
    if cfg.contains_key(ROLES_KEY) {
        problems.push(format!(
            "{at}.{ROLES_KEY}: a role catalog belongs in a repository's {REPO_CONFIG_FILE}; bind roles under {USER_REPOS_KEY}[\"owner/name\"].{ROLES_KEY}"
        ));
    }
    problems
}

pub fn validate_repo_config(cfg: &Map<String, Value>, at: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if cfg.contains_key(USER_REPOS_KEY) {
        problems.push(format!(
            "{at}.{USER_REPOS_KEY}: per-repository overrides belong in the user config ({USER_CONFIG_FILE}), not in a repository's own config"
        ));
    }
    if cfg.contains_key(USER_PROJECTS_KEY) {
        problems.push(format!(
            "{at}.{USER_PROJECTS_KEY}: per-project overrides belong in the user config ({USER_CONFIG_FILE}), not in a repository's own config"
        ));
    }
    if cfg.contains_key(TIERS_KEY) {
        problems.push(format!(
            "{at}.{TIERS_KEY}: tiers name models, so they belong in the user config ({USER_CONFIG_FILE}); a repository names a role's tier in its catalog"
        ));
    }
    let mut rest = cfg.clone();
    rest.shift_remove(USER_REPOS_KEY);
    rest.shift_remove(USER_PROJECTS_KEY);
    rest.shift_remove(TIERS_KEY);
    let roles = rest.shift_remove(ROLES_KEY);
    problems.extend(validate_config(&rest, at));
    if let Some(r) = roles {
        let mut found = Vec::new();
        roles_problems(at, &r, &mut found);
        problems.extend(found.into_iter().flatten());
    }
    problems
}

fn layer_problems(cfg: &Map<String, Value>, at: &str) -> Vec<String> {
    let mut problems = validate_slots(cfg, at);
    let mut more = Vec::new();
    if let Some(p) = cfg.get("profiles") {
        profiles_problems(at, p, &mut more);
    }
    if let Some(r) = cfg.get("routes") {
        routes_problems(at, r, &mut more);
    }
    problems.extend(more.into_iter().flatten());
    problems
}

pub fn repo_key_ok(key: &str) -> bool {
    let parts: Vec<&str> = key.split('/').collect();
    parts.len() >= 2
        && parts.iter().enumerate().all(|(i, p)| {
            !p.is_empty()
                && *p != "."
                && *p != ".."
                && p.chars().all(|c| {
                    c.is_ascii_alphanumeric()
                        || matches!(c, '-' | '_' | '.')
                        || (i == 0 && matches!(c, ':' | '[' | ']'))
                })
        })
}

pub fn repo_entry_label(at: &str, key: &str) -> String {
    format!("{at}.{USER_REPOS_KEY}[{}]", Value::String(key.to_string()))
}

fn repos_problems(at: &str, v: &Value, tiers: &[String]) -> Vec<String> {
    let Some(repos) = v.as_object() else {
        return vec![format!("{at}.{USER_REPOS_KEY}: must be an object keyed by repository, such as \"acme/widgets\"")];
    };
    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    for (key, entry) in repos {
        let w = repo_entry_label(at, key);
        if !repo_key_ok(key) {
            problems.push(format!(
                "{w}: {} is not a repository; name it owner/name for GitHub, or host/path for another host",
                py_str(key)
            ));
        } else if !seen.insert(key.to_ascii_lowercase()) {
            problems.push(format!("{w}: duplicate repository {} (names ignore case)", py_str(key)));
        }
        let Some(o) = entry.as_object() else {
            problems.push(format!("{w}: must be an object of slot settings ({})", USER_REPO_KEYS.join(", ")));
            continue;
        };
        let mut extra: Vec<String> = o.keys().filter(|k| !USER_REPO_KEYS.contains(&k.as_str())).cloned().collect();
        if !extra.is_empty() {
            extra.sort();
            problems.push(format!("{w}: unknown keys {}; keys are {}", py_list(&extra), USER_REPO_KEYS.join(", ")));
        }
        problems.extend(layer_problems(o, &w));
        if let Some(b) = o.get(ROLES_KEY) {
            let mut found = Vec::new();
            bindings_problems(&w, b, tiers, &mut found);
            problems.extend(found.into_iter().flatten());
        }
    }
    problems
}

pub fn project_key_ok(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= PROJECT_KEY_MAX
        && key.trim() == key
        && key.chars().all(|c| !c.is_control() && !c.is_whitespace())
}

pub fn project_entry_label(at: &str, key: &str) -> String {
    format!("{at}.{USER_PROJECTS_KEY}[{}]", Value::String(key.to_string()))
}

fn projects_problems(at: &str, v: &Value) -> Vec<String> {
    let Some(projects) = v.as_object() else {
        return vec![format!("{at}.{USER_PROJECTS_KEY}: must be an object keyed by T3 project id")];
    };
    let mut problems = Vec::new();
    for (key, entry) in projects {
        let w = project_entry_label(at, key);
        if !project_key_ok(key) {
            problems.push(format!(
                "{w}: {} is not a T3 project id; use the project's id, with no spaces, up to {PROJECT_KEY_MAX} characters",
                py_str(key)
            ));
        }
        let Some(o) = entry.as_object() else {
            problems.push(format!("{w}: must be an object of slot settings ({})", USER_PROJECT_KEYS.join(", ")));
            continue;
        };
        let mut extra: Vec<String> = o.keys().filter(|k| !USER_PROJECT_KEYS.contains(&k.as_str())).cloned().collect();
        if !extra.is_empty() {
            extra.sort();
            problems.push(format!("{w}: unknown keys {}; keys are {}", py_list(&extra), USER_PROJECT_KEYS.join(", ")));
        }
        let Some(models) = o.get("models") else { continue };
        let Some(models) = models.as_object() else {
            problems.push(format!("{w}.models: must be an object keyed by {}", USER_PROJECT_ROLES.join(", ")));
            continue;
        };
        let mut found = Vec::new();
        for (role, spec) in models {
            let at = format!("{w}.models.{role}");
            if !USER_PROJECT_ROLES.contains(&role.as_str()) {
                problems.push(format!("{at}: a project override sets only {}", USER_PROJECT_ROLES.join(" and ")));
                continue;
            }
            model_value_problems(&at, spec, false, &mut found);
        }
        problems.extend(found.into_iter().flatten());
    }
    problems
}

pub fn user_project_entry<'a>(
    user: &'a Map<String, Value>,
    project: &str,
) -> Option<(&'a str, &'a Map<String, Value>)> {
    user.get(USER_PROJECTS_KEY)?
        .as_object()?
        .get_key_value(project)
        .and_then(|(k, v)| v.as_object().map(|o| (k.as_str(), o)))
}

fn has_user_projects(user: &Map<String, Value>) -> bool {
    user.get(USER_PROJECTS_KEY).and_then(Value::as_object).is_some_and(|p| !p.is_empty())
}

pub fn user_repo_entry<'a>(user: &'a Map<String, Value>, repo: &str) -> Option<(&'a str, &'a Map<String, Value>)> {
    user.get(USER_REPOS_KEY)?
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(repo))
        .and_then(|(k, v)| v.as_object().map(|o| (k.as_str(), o)))
}

fn has_user_repos(user: &Map<String, Value>) -> bool {
    user.get(USER_REPOS_KEY).and_then(Value::as_object).is_some_and(|r| !r.is_empty())
}

pub fn origin_repo(root: &Path) -> Option<String> {
    let out = crate::platform::git()
        .arg("-C")
        .arg(root)
        .args(["remote", "get-url", "origin"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    crate::board::parse_remote(String::from_utf8_lossy(&out.stdout).trim()).map(|r| repo_key_of(&r))
}

pub fn repo_key_of(remote: &crate::board::Remote) -> String {
    if remote.host.eq_ignore_ascii_case("github.com") {
        remote.path.clone()
    } else {
        format!("{}/{}", remote.host, remote.path)
    }
}

pub fn parse_user_config(path: &Path, raw: &[u8]) -> std::result::Result<Map<String, Value>, String> {
    match serde_json::from_slice::<Value>(raw) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(format!("{}: the top level must be a JSON object", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub fn load_user_config(path: &Path) -> std::result::Result<Map<String, Value>, String> {
    let raw = match std::fs::read(path) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    parse_user_config(path, &raw)
}

fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let breaks =
            matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}');
        if !breaks {
            continue;
        }
        out.push(&text[start..i]);
        let mut next = i + c.len_utf8();
        if c == '\r' && chars.peek().is_some_and(|(_, n)| *n == '\n') {
            chars.next();
            next += 1;
        }
        start = next;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

const PY_STRIP: &[char] = &[
    ' ', '\t', '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\x1f', '\u{85}', '\u{a0}', '\u{2028}', '\u{2029}',
];

fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || PY_STRIP.contains(&c))
}

fn first_name(value: &str) -> String {
    if let Some(c) = captures(&TICKED, value) {
        return strip(group(&c, 1)).to_string();
    }
    value.split_whitespace().next().map_or(String::new(), |w| w.trim_matches(['.', ',', ';', '(', ')']).to_string())
}

fn names(value: &str) -> Vec<String> {
    let ticked: Vec<String> =
        TICKED.captures_iter(value).filter_map(|c| c.ok()).map(|c| strip(group(&c, 1)).to_string()).collect();
    if !ticked.is_empty() {
        return ticked;
    }
    value.split(',').map(|w| w.trim_matches([' ', '.'])).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn is_none(value: &str) -> bool {
    matches!(strip(value).trim_matches('`').to_lowercase().as_str(), "none" | "no" | "off" | "-")
}

pub fn agent_workflow_lines(text: &str) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let mut level: Option<usize> = None;
    for raw in split_lines(text) {
        if let Some(m) = captures(&HEADING, raw) {
            let depth = group(&m, 1).len();
            if level.is_some_and(|l| depth <= l) {
                break;
            }
            if level.is_none() && strip(group(&m, 2)).to_lowercase() == "agent workflow" {
                level = Some(depth);
            }
            continue;
        }
        if level.is_some()
            && let Some(b) = captures(&BULLET, raw)
        {
            lines.push((strip(group(&b, 1)).to_lowercase(), strip(group(&b, 2)).to_string()));
        }
    }
    lines
}

pub fn parse_agent_workflow(text: &str) -> (Map<String, Value>, Vec<String>) {
    let mut cfg = Map::new();
    let mut problems = Vec::new();
    let entry = |cfg: &mut Map<String, Value>, key: &str| -> Map<String, Value> {
        cfg.get(key).and_then(Value::as_object).cloned().unwrap_or_default()
    };
    for (key, value) in agent_workflow_lines(text) {
        match key.as_str() {
            "review" | "independent review" => {
                let v = if is_none(&value) { Value::Null } else { json!(first_name(&value)) };
                cfg.insert("review".into(), v);
            }
            "passes" | "worker passes" => {
                let v = if is_none(&value) { Vec::new() } else { names(&value) };
                cfg.insert("passes".into(), json!(v));
            }
            "credential renewal" | "credentials" => {
                let mut pairs = Vec::new();
                if !is_none(&value) {
                    for part in value.split(';') {
                        let part = strip(part);
                        let sides: Vec<&str> = match ARROW.find(part).ok().flatten() {
                            Some(m) => vec![&part[..m.start()], &part[m.end()..]],
                            None => vec![part],
                        };
                        if sides.len() != 2 {
                            problems.push(format!(
                                "AGENTS.md Credential renewal: {} is not `match` -> `skill`",
                                py_str(part)
                            ));
                            continue;
                        }
                        pairs.push(json!({"match": strip(sides[0]).trim_matches('`'), "skill": first_name(sides[1])}));
                    }
                }
                cfg.insert("credentials".into(), json!(pairs));
            }
            "delivery" => {
                let mut d = entry(&mut cfg, "delivery");
                d.insert("mode".into(), json!(first_name(&value)));
                cfg.insert("delivery".into(), Value::Object(d));
            }
            "deploy skill" => {
                let mut d = entry(&mut cfg, "delivery");
                d.insert("skill".into(), json!(first_name(&value)));
                cfg.insert("delivery".into(), Value::Object(d));
            }
            "ticket model" | "worker model" => {
                let role = key.split_whitespace().next().unwrap_or_default().to_string();
                let mut models = entry(&mut cfg, "models");
                if let Some(p) = captures(&POOL, &value) {
                    models.insert(role, json!({"pool": first_name(group(&p, 1))}));
                } else {
                    let model = first_name(&value);
                    let mut spec = Map::new();
                    spec.insert("model".into(), json!(model));
                    let rest = value.replacen(&model, "", 1);
                    if let Some(e) = captures(&EFFORT_WORD, &rest) {
                        spec.insert("effort".into(), json!(group(&e, 1).to_lowercase()));
                    }
                    models.insert(role, Value::Object(spec));
                }
                cfg.insert("models".into(), Value::Object(models));
            }
            _ => {}
        }
    }
    problems.extend(validate_slots(&cfg, "AGENTS.md").into_iter().map(|p| p.replace("AGENTS.md.", "AGENTS.md ")));
    (cfg, problems)
}

pub fn repo_delivery_lacks_skill(root: &Path, user_delivery: Option<&Value>, user: &Map<String, Value>) -> bool {
    let root = &git_root(root);
    let (block, _) = repo_override(root);
    let repo_path = repo_config_path(root);
    let repo_json = std::fs::read(&repo_path)
        .ok()
        .and_then(|raw| parse_user_config(&repo_path, &raw).ok())
        .filter(|c| validate_repo_config(c, &file_label(&repo_path)).is_empty())
        .unwrap_or_default();
    let own = has_user_repos(user)
        .then(|| origin_repo(root))
        .flatten()
        .and_then(|key| user_repo_entry(user, &key))
        .and_then(|(_, entry)| entry.get("delivery"));
    let mut d: Map<String, Value> = [("mode".to_string(), json!("merge"))].into_iter().collect();
    for layer in [user_delivery, block.get("delivery"), repo_json.get("delivery"), own] {
        if let Some(next) = layer.and_then(Value::as_object).and_then(|l| merge_delivery_layer(&d, l)) {
            d = next;
        }
    }
    !d.contains_key("steps")
        && d.get("mode").and_then(Value::as_str) == Some("tag-deploy")
        && !d.get("skill").is_some_and(truthy)
}

pub fn repo_override(root: &Path) -> (Map<String, Value>, Vec<String>) {
    let path = root.join("AGENTS.md");
    match std::fs::read(&path) {
        Ok(raw) => parse_agent_workflow(&String::from_utf8_lossy(&raw)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Map::new(), Vec::new()),
        Err(e) => (Map::new(), vec![format!("{}: {e}", path.display())]),
    }
}

const FRONTMATTER_MAX_CHARS: usize = 8192;
pub const SKILL_PREFIX_BYTES: usize = FRONTMATTER_MAX_CHARS * 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanTimedOut;

impl std::fmt::Display for ScanTimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("slot skill scan timed out after execute deadline")
    }
}

impl std::error::Error for ScanTimedOut {}

fn check_deadline(
    deadline: Option<Instant>,
    now: &mut impl FnMut() -> Instant,
) -> std::result::Result<(), ScanTimedOut> {
    if deadline.is_some_and(|d| now() >= d) {
        return Err(ScanTimedOut);
    }
    Ok(())
}

fn frontmatter_from_bytes(raw: &[u8]) -> HashMap<String, String> {
    let all = String::from_utf8_lossy(raw);
    let head: String = all.chars().take(FRONTMATTER_MAX_CHARS).collect();
    let Some(m) = captures(&FRONTMATTER, &head) else { return HashMap::new() };
    let mut meta = HashMap::new();
    for line in split_lines(group(&m, 1)) {
        if let Some(kv) = captures(&META_LINE, line) {
            meta.insert(group(&kv, 1).to_string(), strip(group(&kv, 2)).trim_matches(['"', '\'']).to_string());
        }
    }
    meta
}

fn frontmatter(path: &Path) -> HashMap<String, String> {
    read_skill_file(path).map(|(_, raw)| frontmatter_from_bytes(&raw)).unwrap_or_default()
}

fn is_inline(meta: &HashMap<String, String>) -> bool {
    meta.get("disable-model-invocation").is_some_and(|v| matches!(v.to_lowercase().as_str(), "true" | "yes" | "1"))
}

fn sorted_names(dir: &Path) -> Vec<String> {
    sorted_names_before(dir, None, &mut Instant::now).expect("scan without deadline cannot time out")
}

fn sorted_names_before(
    dir: &Path,
    deadline: Option<Instant>,
    now: &mut impl FnMut() -> Instant,
) -> std::result::Result<Vec<String>, ScanTimedOut> {
    check_deadline(deadline, now)?;
    let Ok(mut rd) = std::fs::read_dir(dir) else { return Ok(Vec::new()) };
    let mut names = Vec::new();
    loop {
        check_deadline(deadline, now)?;
        let Some(entry) = rd.next() else { break };
        if let Ok(e) = entry {
            names.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

fn skill_files(base: &Path) -> Vec<PathBuf> {
    sorted_names(base).into_iter().map(|n| base.join(n).join("SKILL.md")).filter(|p| p.is_file()).collect()
}

fn version_key(v: &str) -> Vec<i128> {
    v.split(['.', '+', '-'])
        .map(
            |x| {
                if !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()) { x.parse().unwrap_or(i128::MAX) } else { -1 }
            },
        )
        .collect()
}

type PluginRoot = (String, String, PathBuf);

fn newest_cached(cache: &Path) -> Vec<PluginRoot> {
    newest_cached_before(cache, None, &mut Instant::now).expect("scan without deadline cannot time out")
}

fn newest_cached_before(
    cache: &Path,
    deadline: Option<Instant>,
    now: &mut impl FnMut() -> Instant,
) -> std::result::Result<Vec<PluginRoot>, ScanTimedOut> {
    let mut roots = Vec::new();
    check_deadline(deadline, now)?;
    if !cache.is_dir() {
        return Ok(roots);
    }
    for market in sorted_names_before(cache, deadline, now)? {
        check_deadline(deadline, now)?;
        let mdir = cache.join(&market);
        if !mdir.is_dir() {
            continue;
        }
        for plugin in sorted_names_before(&mdir, deadline, now)? {
            check_deadline(deadline, now)?;
            let pdir = mdir.join(&plugin);
            let mut best: Option<String> = None;
            for v in sorted_names_before(&pdir, deadline, now)? {
                check_deadline(deadline, now)?;
                if !pdir.join(&v).is_dir() {
                    continue;
                }
                if best.as_deref().is_none_or(|b| version_key(&v) > version_key(b)) {
                    best = Some(v);
                }
            }
            if let Some(b) = best {
                roots.push((plugin.clone(), format!("{plugin}@{market}"), pdir.join(b).join("skills")));
            }
        }
    }
    Ok(roots)
}

pub fn realpath(p: &Path) -> PathBuf {
    if let Ok(r) = std::fs::canonicalize(p) {
        return r;
    }
    match (p.parent(), p.file_name()) {
        (Some(dir), Some(name)) if !dir.as_os_str().is_empty() => realpath(dir).join(name),
        _ => std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Enabled(Option<HashMap<String, bool>>);

impl Enabled {
    fn from_raw_files(raws: &[Option<&[u8]>]) -> Enabled {
        let mut merged: Option<HashMap<String, bool>> = None;
        for raw in raws.iter().flatten() {
            let Ok(v) = serde_json::from_slice::<Value>(raw) else { continue };
            if let Some(m) = v.get("enabledPlugins").and_then(Value::as_object) {
                let into = merged.get_or_insert_with(HashMap::new);
                for (k, v) in m {
                    into.insert(k.clone(), v == &Value::Bool(true));
                }
            }
        }
        Enabled(merged)
    }

    pub fn load(claude: &Path, root: &Path) -> Enabled {
        let paths = [
            claude.join("settings.json"),
            root.join(".claude").join("settings.json"),
            root.join(".claude").join("settings.local.json"),
        ];
        let bufs: Vec<Option<Vec<u8>>> = paths.iter().map(|p| std::fs::read(p).ok()).collect();
        let refs: Vec<Option<&[u8]>> = bufs.iter().map(|b| b.as_deref()).collect();
        Enabled::from_raw_files(&refs)
    }

    pub fn all() -> Enabled {
        Enabled(None)
    }

    fn allows(&self, key: &str) -> bool {
        self.0.as_ref().is_none_or(|m| m.get(key).copied().unwrap_or(false))
    }

    pub fn disabled(&self) -> Vec<String> {
        let mut out: Vec<String> = self.0.iter().flatten().filter(|(_, on)| !**on).map(|(k, _)| k.clone()).collect();
        out.sort();
        out
    }
}

fn installed_plugin_roots_from_bytes(raw: &[u8], root: &Path) -> Option<Vec<PluginRoot>> {
    installed_plugin_roots_from_bytes_before(raw, root, None, &mut Instant::now)
        .expect("scan without deadline cannot time out")
}

fn installed_plugin_roots_from_bytes_before(
    raw: &[u8],
    root: &Path,
    deadline: Option<Instant>,
    now: &mut impl FnMut() -> Instant,
) -> std::result::Result<Option<Vec<PluginRoot>>, ScanTimedOut> {
    check_deadline(deadline, now)?;
    let Ok(v) = serde_json::from_slice::<Value>(raw) else { return Ok(None) };
    let Some(top) = v.as_object() else { return Ok(None) };
    let Some(installed) = top.get("plugins") else { return Ok(Some(Vec::new())) };
    let Some(installed) = installed.as_object() else { return Ok(None) };
    check_deadline(deadline, now)?;
    let want = realpath(root);
    let mut roots = Vec::new();
    for (key, entries) in installed {
        check_deadline(deadline, now)?;
        let name = key.split('@').next().unwrap_or_default().to_string();
        let list: &[Value] = match entries {
            Value::Array(a) => a.as_slice(),
            other => std::slice::from_ref(other),
        };
        for e in list {
            check_deadline(deadline, now)?;
            let Some(e) = e.as_object() else {
                tracing::warn!("skipping malformed plugin record for {key} in installed_plugins.json");
                continue;
            };
            let project_scoped = matches!(e.get("scope").and_then(Value::as_str), Some("project" | "local"));
            match e.get("projectPath") {
                None | Some(Value::Null) => {
                    if project_scoped {
                        tracing::warn!("skipping project-scoped plugin record for {key} with missing projectPath");
                        continue;
                    }
                }
                Some(Value::String(s)) if s.is_empty() => {
                    if project_scoped {
                        tracing::warn!("skipping project-scoped plugin record for {key} with empty projectPath");
                        continue;
                    }
                }
                Some(Value::String(scoped)) => {
                    if realpath(Path::new(scoped)) != want {
                        continue;
                    }
                }
                Some(_) => {
                    tracing::warn!("skipping plugin record for {key} with non-string projectPath");
                    continue;
                }
            }
            match e.get("installPath") {
                None | Some(Value::Null) => {}
                Some(Value::String(s)) if s.is_empty() => {}
                Some(Value::String(ip)) => roots.push((name.clone(), key.clone(), Path::new(ip).join("skills"))),
                Some(_) => tracing::warn!("skipping plugin record for {key} with non-string installPath"),
            }
        }
    }
    Ok(Some(roots))
}

fn installed_plugin_roots(claude: &Path, root: &Path) -> Option<Vec<(String, String, PathBuf)>> {
    let raw = std::fs::read(claude.join("plugins").join("installed_plugins.json")).ok()?;
    installed_plugin_roots_from_bytes(&raw, root)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn claude_plugin_roots_with(
    claude: &Path,
    root: &Path,
    installed_raw: Option<&[u8]>,
    deadline: Option<Instant>,
    now: &mut impl FnMut() -> Instant,
) -> std::result::Result<Vec<PluginRoot>, ScanTimedOut> {
    if let Some(raw) = installed_raw
        && let Some(roots) = installed_plugin_roots_from_bytes_before(raw, root, deadline, now)?
    {
        return Ok(roots);
    }
    newest_cached_before(&claude.join("plugins").join("cache"), deadline, now)
}

fn claude_plugin_roots(claude: &Path, root: &Path) -> Vec<(String, String, PathBuf)> {
    installed_plugin_roots(claude, root).unwrap_or_else(|| newest_cached(&claude.join("plugins").join("cache")))
}

#[derive(Clone, Debug)]
pub struct SearchRoot {
    pub label: String,
    pub namespace: Option<String>,
    pub dir: PathBuf,
    pub inline: bool,
}

fn search_roots_with(
    f: &Folders,
    root: &Path,
    enabled: &Enabled,
    installed_raw: Option<&[u8]>,
    deadline: Option<Instant>,
    now: &mut impl FnMut() -> Instant,
) -> std::result::Result<Vec<SearchRoot>, ScanTimedOut> {
    check_deadline(deadline, now)?;
    let plain = |label: &str, dir: PathBuf| SearchRoot { label: label.into(), namespace: None, dir, inline: false };
    let mut roots = vec![
        plain("~/.claude/skills", f.claude.join("skills")),
        plain("~/.agents/skills", f.home.join(".agents").join("skills")),
        plain("project .claude/skills", root.join(".claude").join("skills")),
        plain("~/.codex/skills", f.codex.join("skills")),
        SearchRoot {
            label: "~/.gemini/config/skills".into(),
            namespace: None,
            dir: f.gemini.join("config").join("skills"),
            inline: true,
        },
    ];
    let claude = claude_plugin_roots_with(&f.claude, root, installed_raw, deadline, now)?
        .into_iter()
        .filter(|(_, key, _)| enabled.allows(key));
    let codex = newest_cached_before(&f.codex.join("plugins").join("cache"), deadline, now)?;
    for (plugin, _, dir) in claude.chain(codex) {
        roots.push(SearchRoot { label: "plugin cache".into(), namespace: Some(plugin), dir, inline: false });
    }
    Ok(roots)
}

pub fn search_roots(f: &Folders, root: &Path, enabled: &Enabled) -> Vec<SearchRoot> {
    let plain = |label: &str, dir: PathBuf| SearchRoot { label: label.into(), namespace: None, dir, inline: false };
    let mut roots = vec![
        plain("~/.claude/skills", f.claude.join("skills")),
        plain("~/.agents/skills", f.home.join(".agents").join("skills")),
        plain("project .claude/skills", root.join(".claude").join("skills")),
        plain("~/.codex/skills", f.codex.join("skills")),
        SearchRoot {
            label: "~/.gemini/config/skills".into(),
            namespace: None,
            dir: f.gemini.join("config").join("skills"),
            inline: true,
        },
    ];
    let claude = claude_plugin_roots(&f.claude, root).into_iter().filter(|(_, key, _)| enabled.allows(key));
    let codex = newest_cached(&f.codex.join("plugins").join("cache"));
    for (plugin, _, dir) in claude.chain(codex) {
        roots.push(SearchRoot { label: "plugin cache".into(), namespace: Some(plugin), dir, inline: false });
    }
    roots
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub bare: String,
    pub dir: Option<String>,
    pub path: Option<String>,
    pub inline: bool,
    pub at: String,
}

impl Skill {
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("name".into(), json!(self.name));
        m.insert("bare".into(), json!(self.bare));
        if let Some(d) = &self.dir {
            m.insert("dir".into(), json!(d));
        }
        m.insert("path".into(), json!(self.path));
        m.insert("inline".into(), json!(self.inline));
        m.insert("where".into(), json!(self.at));
        Value::Object(m)
    }
}

pub fn installed_skills(roots: &[SearchRoot]) -> Vec<Skill> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for r in roots {
        for path in skill_files(&r.dir) {
            let meta = frontmatter(&path);
            let dir =
                path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let bare = meta.get("name").filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| dir.clone());
            let name = match &r.namespace {
                Some(ns) => format!("{ns}:{bare}"),
                None => bare.clone(),
            };
            if !seen.insert((realpath(&path), name.clone())) {
                continue;
            }
            found.push(Skill {
                name,
                bare,
                dir: Some(dir),
                path: Some(text(&path)),
                inline: r.inline || is_inline(&meta),
                at: r.label.clone(),
            });
        }
    }
    found
}

pub fn user_skills(folders: &Folders) -> Vec<Skill> {
    let settings = std::fs::read(folders.claude.join("settings.json")).ok();
    let enabled = Enabled::from_raw_files(&[settings.as_deref()]);
    let no_project = Path::new("");
    let roots: Vec<SearchRoot> = search_roots(folders, no_project, &enabled)
        .into_iter()
        .filter(|r| r.label != "project .claude/skills")
        .collect();
    installed_skills(&roots)
}

pub fn bare(reference: &str) -> &str {
    reference.rsplit(':').next().unwrap_or(reference)
}

pub struct Resolver {
    listed: Vec<String>,
    disk: Vec<Skill>,
}

impl Resolver {
    pub fn new(roots: &[SearchRoot], listed: &[String]) -> Resolver {
        Resolver::from_disk(installed_skills(roots), listed)
    }

    pub fn from_disk(disk: Vec<Skill>, listed: &[String]) -> Resolver {
        let listed =
            listed.iter().map(|s| s.trim().trim_start_matches('/').to_string()).filter(|s| !s.is_empty()).collect();
        Resolver { listed, disk }
    }

    pub fn candidates(&self, reference: &str) -> Vec<Skill> {
        let want = bare(reference);
        let mut out = Vec::new();
        let mut used = HashSet::new();
        let mut once = HashSet::new();
        for name in self.listed.iter().filter(|n| bare(n) == want) {
            if !once.insert(name.clone()) {
                continue;
            }
            match self.disk.iter().find(|s| &s.name == name) {
                Some(d) => {
                    if let Some(p) = &d.path {
                        used.insert(p.clone());
                    }
                    out.push(Skill { at: "session".into(), ..d.clone() });
                }
                None => out.push(Skill {
                    name: name.clone(),
                    bare: want.to_string(),
                    dir: None,
                    path: None,
                    inline: false,
                    at: "session".into(),
                }),
            }
        }
        for s in &self.disk {
            let hit = s.bare == want || s.dir.as_deref() == Some(want);
            if hit && !s.path.as_ref().is_some_and(|p| used.contains(p)) {
                out.push(s.clone());
            }
        }
        out
    }

    pub fn resolve(&self, reference: &str) -> Value {
        let cands = self.candidates(reference);
        let mut names: Vec<String> = Vec::new();
        for c in &cands {
            if !names.contains(&c.name) {
                names.push(c.name.clone());
            }
        }
        let exact: Vec<&Skill> = cands.iter().filter(|c| c.name == reference).collect();
        let hit: Vec<&Skill> = if !exact.is_empty() {
            exact.clone()
        } else if reference.contains(':') {
            Vec::new()
        } else {
            cands.iter().collect()
        };
        let Some(first) = hit.first() else {
            return json!({"ref": reference, "status": "missing", "others": names});
        };
        let others: Vec<String> = names.iter().filter(|n| **n != first.name).cloned().collect();
        let mut e = json!({
            "ref": reference,
            "name": first.name,
            "path": first.path,
            "where": first.at,
            "invoke": if first.inline { "inline" } else { "skill" },
        });
        if !others.is_empty() && exact.is_empty() {
            e["status"] = json!("ambiguous");
            e["others"] = json!(others);
        } else {
            e["status"] = json!("ok");
        }
        e
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelSlot {
    pub role: String,
    pub spec: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain: Option<Vec<Map<String, Value>>>,
    pub source: String,
}

impl ModelSlot {
    pub fn from_value(role: String, v: &Value, source: String) -> ModelSlot {
        let chain = v.as_array().map(|a| a.iter().filter_map(Value::as_object).cloned().collect());
        ModelSlot { role, spec: v.as_object().cloned(), chain, source }
    }

    fn value(&self) -> Value {
        match (&self.spec, &self.chain) {
            (_, Some(chain)) => json!(chain),
            (Some(spec), None) => Value::Object(spec.clone()),
            (None, None) => Value::Null,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub repo: String,
    pub config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_repo_entry: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_project_entry: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beneath: Option<Box<Resolved>>,
    pub review: Value,
    pub passes: Value,
    pub credentials: Value,
    pub delivery: Value,
    pub models: Vec<ModelSlot>,
    pub config_problems: Vec<String>,
    pub repo_problems: Vec<String>,
    #[serde(default)]
    pub route_problems: Vec<String>,
    #[serde(default)]
    pub profiles: Vec<Value>,
    #[serde(default)]
    pub routes: Vec<Value>,
    #[serde(default)]
    pub roles: Vec<Value>,
    #[serde(default)]
    pub tiers: Map<String, Value>,
    #[serde(default)]
    pub role_bindings: Map<String, Value>,
    #[serde(default)]
    pub role_warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveProfile {
    pub name: String,
    pub source: &'static str,
    pub matched: Vec<String>,
}

impl ActiveProfile {
    pub fn to_json(&self) -> Value {
        let mut v = json!({"name": self.name, "source": self.source});
        if self.source == "route" {
            v["matchedPaths"] = json!(self.matched);
        }
        v
    }
}

pub struct Inputs<'a> {
    pub folders: &'a Folders,
    pub root: &'a Path,
    pub listed: &'a [String],
    pub enabled: &'a Enabled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ReviewCfg {
    skill: Option<String>,
    args: Option<String>,
}

impl ReviewCfg {
    fn from_value(v: &Value) -> ReviewCfg {
        match v {
            Value::String(s) => ReviewCfg { skill: Some(s.clone()), args: None },
            Value::Object(o) => ReviewCfg {
                skill: o.get("skill").and_then(Value::as_str).map(String::from),
                args: o.get("args").and_then(Value::as_str).map(String::from),
            },
            _ => ReviewCfg::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReviewOverlay {
    Off,
    Set { skill: Option<String>, args: Option<Option<String>> },
}

impl ReviewOverlay {
    fn from_value(v: &Value) -> ReviewOverlay {
        match v {
            Value::String(s) => ReviewOverlay::Set { skill: Some(s.clone()), args: Some(None) },
            Value::Object(o) => ReviewOverlay::Set {
                skill: o.get("skill").and_then(Value::as_str).map(String::from),
                args: o.get("args").map(|a| a.as_str().map(String::from)),
            },
            _ => ReviewOverlay::Off,
        }
    }

    fn then(self, next: ReviewOverlay) -> ReviewOverlay {
        match (self, next) {
            (ReviewOverlay::Set { skill, args }, ReviewOverlay::Set { skill: s2, args: a2 }) => {
                ReviewOverlay::Set { skill: s2.or(skill), args: a2.or(args) }
            }
            (_, next) => next,
        }
    }
}

#[derive(Clone, Debug)]
struct ProfileAcc {
    name: String,
    sources: Vec<String>,
    models: BTreeMap<String, Value>,
    review: Option<ReviewOverlay>,
    passes: Option<Vec<String>>,
}

#[derive(Clone, Debug)]
struct RouteAcc {
    paths: Vec<String>,
    profile: String,
    source: String,
    label: String,
    index: usize,
}

struct Eff {
    review: (ReviewCfg, String),
    passes: (Vec<String>, String),
    credentials: (Vec<(String, String)>, String),
    delivery: (Map<String, Value>, String),
    models: BTreeMap<String, (Value, String)>,
    review_set: bool,
    profiles: Vec<ProfileAcc>,
    routes: Vec<RouteAcc>,
}

fn merge_model_spec(prev: Option<&Map<String, Value>>, spec: &Map<String, Value>) -> Map<String, Value> {
    let prev = prev.cloned().unwrap_or_default();
    let same = spec.get("model").filter(|m| !m.is_null()).is_none_or(|m| prev.get("model") == Some(m));
    let mut base = if same && !spec.contains_key("pool") && !prev.contains_key("pool") { prev } else { Map::new() };
    base.extend(spec.clone());
    base
}

fn layer_spec(prev: &Value, next: &Value) -> Value {
    match (prev, next) {
        (Value::Array(chain), Value::Object(spec)) if !spec.contains_key("model") && !spec.contains_key("pool") => {
            let entry = |e: &Value| match e.as_object() {
                Some(o) if o.contains_key("model") => Value::Object(merge_model_spec(Some(o), spec)),
                _ => e.clone(),
            };
            Value::Array(chain.iter().map(entry).collect())
        }
        (_, Value::Object(spec)) => Value::Object(merge_model_spec(prev.as_object(), spec)),
        _ => next.clone(),
    }
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

fn merge_profiles(into: &mut Vec<ProfileAcc>, layer: &Map<String, Value>, src: &str) {
    for (name, overlay) in layer {
        let Some(o) = overlay.as_object() else { continue };
        let at = match into.iter().position(|p| p.name.eq_ignore_ascii_case(name)) {
            Some(i) => i,
            None => {
                into.push(ProfileAcc {
                    name: name.clone(),
                    sources: Vec::new(),
                    models: BTreeMap::new(),
                    review: None,
                    passes: None,
                });
                into.len() - 1
            }
        };
        let p = &mut into[at];
        if !p.sources.iter().any(|s| s == src) {
            p.sources.push(src.to_string());
        }
        for (role, spec) in o.get("models").and_then(Value::as_object).into_iter().flatten() {
            let next = layer_spec(p.models.get(role).unwrap_or(&Value::Null), spec);
            p.models.insert(role.clone(), next);
        }
        if let Some(r) = o.get("review") {
            let next = ReviewOverlay::from_value(r);
            p.review = Some(match p.review.take() {
                Some(prev) => prev.then(next),
                None => next,
            });
        }
        if let Some(passes) = o.get("passes") {
            p.passes = Some(strs(passes));
        }
    }
}

fn layer_routes(layer: &Map<String, Value>, src: &str, label: &str) -> Vec<RouteAcc> {
    let mut out = Vec::new();
    for (index, r) in layer.get("routes").and_then(Value::as_array).into_iter().flatten().enumerate() {
        out.push(RouteAcc {
            paths: strs(&r["paths"]),
            profile: r["profile"].as_str().unwrap_or_default().to_string(),
            source: src.to_string(),
            label: label.to_string(),
            index,
        });
    }
    out
}

fn merge_delivery_layer(prev: &Map<String, Value>, next_layer: &Map<String, Value>) -> Option<Map<String, Value>> {
    if next_layer.is_empty() {
        return None;
    }
    if next_layer.contains_key("steps") {
        return Some(next_layer.clone());
    }
    if let Some(mode_val) = next_layer.get("mode").filter(|m| m.as_str().is_some_and(|m| DELIVERY_MODES.contains(&m))) {
        let mut next = Map::new();
        let mode = mode_val.as_str().unwrap_or_default();
        next.insert("mode".into(), mode_val.clone());
        if let Some(skill) = next_layer.get("skill") {
            next.insert("skill".into(), skill.clone());
        } else if mode == "tag-deploy"
            && !prev.contains_key("steps")
            && let Some(prev_skill) = prev.get("skill")
        {
            next.insert("skill".into(), prev_skill.clone());
        }
        return Some(next);
    }
    if let Some(skill) = next_layer.get("skill") {
        if prev.contains_key("steps") {
            let mut next = prev.clone();
            if let Some(steps) = next.get_mut("steps").and_then(Value::as_array_mut) {
                for st in steps {
                    if st.get("id").and_then(Value::as_str) == Some("deploy") && st.get("skill").is_some() {
                        st["skill"] = skill.clone();
                    }
                }
            }
            return Some(next);
        }
        let mut next = prev.clone();
        next.insert("skill".into(), skill.clone());
        return Some(next);
    }
    if let Some(close_after) = next_layer.get("closeAfter") {
        let mut next = prev.clone();
        next.insert("closeAfter".into(), close_after.clone());
        return Some(next);
    }
    None
}

fn file_label(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

struct Layers<'a> {
    user: &'a Map<String, Value>,
    user_label: &'a str,
    block: &'a Map<String, Value>,
    repo_json: &'a Map<String, Value>,
    repo_label: &'a str,
    user_repo: &'a Map<String, Value>,
    user_repo_label: &'a str,
    user_project: &'a Map<String, Value>,
}

fn merged(l: &Layers) -> Eff {
    let mut eff = Eff {
        review: (ReviewCfg::default(), "default".into()),
        passes: (Vec::new(), "default".into()),
        credentials: (Vec::new(), "default".into()),
        delivery: ([("mode".to_string(), json!("merge"))].into_iter().collect(), "default".into()),
        models: MODEL_ROLES.iter().map(|r| (r.to_string(), (Value::Null, "default".to_string()))).collect(),
        review_set: false,
        profiles: Vec::new(),
        routes: layer_routes(l.user_repo, USER_REPO_SOURCE, l.user_repo_label)
            .into_iter()
            .chain(layer_routes(l.repo_json, l.repo_label, l.repo_label))
            .chain(layer_routes(l.user, "user", l.user_label))
            .collect(),
    };
    for (src, cfg) in [
        ("user", l.user),
        ("AGENTS.md", l.block),
        (l.repo_label, l.repo_json),
        (USER_REPO_SOURCE, l.user_repo),
        (USER_PROJECT_SOURCE, l.user_project),
    ] {
        if let Some(r) = cfg.get("review") {
            eff.review = (ReviewCfg::from_value(r), src.into());
            eff.review_set = true;
        }
        if let Some(p) = cfg.get("profiles").and_then(Value::as_object) {
            merge_profiles(&mut eff.profiles, p, src);
        }
        if let Some(p) = cfg.get("passes") {
            let refs = p.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
            eff.passes = (refs, src.into());
        }
        if let Some(c) = cfg.get("credentials") {
            let pairs = c
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    let s = |k: &str| p[k].as_str().unwrap_or_default().to_string();
                    (s("match"), s("skill"))
                })
                .collect();
            eff.credentials = (pairs, src.into());
        }
        if let Some(d) = cfg.get("delivery").and_then(Value::as_object)
            && let Some(next) = merge_delivery_layer(&eff.delivery.0, d)
        {
            eff.delivery = (next, src.into());
        }
        if let Some(m) = cfg.get("models").and_then(Value::as_object) {
            for (role, spec) in m {
                let Some(slot) = eff.models.get_mut(role) else { continue };
                let takes = spec.is_object() || spec.is_array() || (role == REVIEWER_ROLE && spec.is_null());
                if takes {
                    let full_choice = matches!(src, USER_REPO_SOURCE | USER_PROJECT_SOURCE)
                        && USER_PROJECT_ROLES.contains(&role.as_str())
                        && spec.get("provider").is_some()
                        && spec.get("model").is_some();
                    let value = if full_choice { spec.clone() } else { layer_spec(&slot.0, spec) };
                    *slot = (value, src.into());
                }
            }
        }
    }
    eff
}

pub const NO_SKILL_TOOL_DRIVERS: &[&str] = &["antigravity"];

pub fn has_skill_tool(driver: Option<&str>) -> bool {
    !driver.is_some_and(|d| NO_SKILL_TOOL_DRIVERS.contains(&d))
}

pub fn in_skill_tool_harness() -> bool {
    std::env::var_os("ANTIGRAVITY_AGENT").is_none_or(|v| v.is_empty())
}

pub fn lookup_skill(folders: &Folders, root: &Path, listed: &[String], reference: &str, skill_tool: bool) -> Value {
    lookup_skill_before(folders, root, listed, reference, skill_tool, None)
        .expect("scan without deadline cannot time out")
}

pub fn lookup_skill_before(
    folders: &Folders,
    root: &Path,
    listed: &[String],
    reference: &str,
    skill_tool: bool,
    deadline: Option<Instant>,
) -> std::result::Result<Value, ScanTimedOut> {
    let snap = Snapshot::capture_before(folders, root, listed, deadline)?;
    let mut e = Resolver::from_disk(snap.skills, &snap.listed).resolve(reference);
    if !skill_tool {
        inline_paths(&mut e);
    }
    Ok(e)
}

fn inline_paths(v: &mut Value) {
    match v {
        Value::Object(m) => {
            if m.get("invoke").and_then(Value::as_str) == Some("skill") && m.get("path").is_some_and(Value::is_string) {
                m.insert("invoke".into(), json!("inline"));
            }
            m.values_mut().for_each(inline_paths);
        }
        Value::Array(a) => a.iter_mut().for_each(inline_paths),
        _ => {}
    }
}

fn builtin_merge_step() -> Value {
    json!({"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"})
}

fn is_default_merge_step(step: &Value) -> bool {
    step.get("id").and_then(Value::as_str) == Some("merge")
        && step.get("kind").and_then(Value::as_str) == Some("builtin")
        && step.get("gate").and_then(Value::as_str) == Some("always")
        && step.get("scope").and_then(Value::as_str) == Some("pr")
        && step.get("paths").is_none()
        && step.get("watch").and_then(Value::as_bool) != Some(true)
}

fn apply_legacy_delivery_compat(delivery: &mut Value) {
    if delivery.get("problem").is_some() {
        return;
    }
    let close_after = delivery["closeAfter"].as_str().unwrap_or(DEFAULT_CLOSE_AFTER).to_string();
    let steps = delivery["steps"].as_array().cloned();
    let Some(o) = delivery.as_object_mut() else { return };
    o.remove("mode");
    o.remove("skill");
    if close_after != DEFAULT_CLOSE_AFTER {
        return;
    }
    let Some(steps) = steps else { return };
    if steps.len() == 1 && is_default_merge_step(&steps[0]) {
        o.insert("mode".into(), json!("merge"));
    } else if steps.len() == 2
        && is_default_merge_step(&steps[0])
        && steps[1].get("id").and_then(Value::as_str) == Some("deploy")
        && steps[1].get("kind").and_then(Value::as_str) == Some("skill")
        && steps[1].get("gate").and_then(Value::as_str) == Some("chain")
        && steps[1].get("scope").and_then(Value::as_str) == Some("pr")
        && steps[1].get("watch").and_then(Value::as_bool) == Some(true)
        && steps[1].get("paths").is_none()
    {
        o.insert("mode".into(), json!("tag-deploy"));
        o.insert("skill".into(), steps[1]["skill"].clone());
    }
}

fn resolve_step(raw: &Map<String, Value>, resolver: &Resolver) -> Value {
    let id = raw.get("id").and_then(Value::as_str).unwrap_or_default();
    let kind = raw
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_else(|| if raw.contains_key("skill") { "skill" } else { "builtin" });
    let gate = raw.get("gate").and_then(Value::as_str).unwrap_or("always");
    let scope = raw.get("scope").and_then(Value::as_str).unwrap_or("pr");
    let mut step = Map::new();
    step.insert("id".into(), json!(id));
    step.insert("kind".into(), json!(kind));
    if kind == "skill" {
        let skill_ref = raw.get("skill").and_then(Value::as_str).unwrap_or_default();
        step.insert("skill".into(), resolver.resolve(skill_ref));
    } else if kind == "manual"
        && let Some(prompt) = raw.get("prompt").and_then(Value::as_str)
    {
        step.insert("prompt".into(), json!(prompt));
    }
    step.insert("gate".into(), json!(gate));
    step.insert("scope".into(), json!(scope));
    if let Some(paths) = raw.get("paths").and_then(Value::as_array) {
        step.insert("paths".into(), Value::Array(paths.clone()));
    }
    if raw.get("watch").and_then(Value::as_bool) == Some(true) {
        step.insert("watch".into(), json!(true));
    }
    Value::Object(step)
}

fn resolve_delivery(d: &Map<String, Value>, source: &str, resolver: &Resolver) -> Value {
    let close_after = d
        .get("closeAfter")
        .and_then(Value::as_str)
        .filter(|c| DELIVERY_CLOSE_AFTER.contains(c))
        .unwrap_or(DEFAULT_CLOSE_AFTER);
    if let Some(raw_steps) = d.get("steps").and_then(Value::as_array) {
        let steps: Vec<Value> =
            raw_steps.iter().filter_map(Value::as_object).map(|st| resolve_step(st, resolver)).collect();
        let mut delivery = json!({
            "slot": "delivery",
            "source": source,
            "steps": steps,
            "closeAfter": close_after,
        });
        apply_legacy_delivery_compat(&mut delivery);
        return delivery;
    }
    let mode = d.get("mode").and_then(Value::as_str).unwrap_or("merge");
    if mode == "tag-deploy" {
        match d.get("skill").filter(|s| truthy(s)).and_then(Value::as_str) {
            Some(skill_ref) => {
                let resolved_skill = resolver.resolve(skill_ref);
                let steps = vec![
                    builtin_merge_step(),
                    json!({
                        "id": "deploy",
                        "kind": "skill",
                        "skill": resolved_skill,
                        "gate": "chain",
                        "scope": "pr",
                        "watch": true,
                    }),
                ];
                let mut delivery = json!({
                    "slot": "delivery",
                    "source": source,
                    "steps": steps,
                    "closeAfter": close_after,
                });
                apply_legacy_delivery_compat(&mut delivery);
                delivery
            }
            None => json!({
                "slot": "delivery",
                "source": source,
                "steps": [builtin_merge_step()],
                "closeAfter": close_after,
                "mode": "tag-deploy",
                "skill": Value::Null,
                "problem": "tag-deploy names no deploy skill",
            }),
        }
    } else {
        let mut delivery = json!({
            "slot": "delivery",
            "source": source,
            "steps": [builtin_merge_step()],
            "closeAfter": close_after,
        });
        apply_legacy_delivery_compat(&mut delivery);
        delivery
    }
}

pub fn filter_delivery_steps(delivery: &mut Value, files: &[String]) {
    let Some(steps) = delivery.get("steps").and_then(Value::as_array).cloned() else { return };
    let mut kept = Vec::new();
    let mut skipped = Vec::new();
    for step in steps {
        let Some(paths) = step.get("paths").and_then(Value::as_array) else {
            kept.push(step);
            continue;
        };
        let globs: Vec<&str> = paths.iter().filter_map(Value::as_str).collect();
        let matched = files.iter().any(|f| globs.iter().any(|g| glob_matches(g, f).unwrap_or(false)));
        if matched {
            kept.push(step);
        } else {
            skipped.push(json!({
                "id": step["id"],
                "reason": "no files matched paths",
                "paths": globs,
            }));
        }
    }
    delivery["steps"] = Value::Array(kept);
    delivery["skipped"] = Value::Array(skipped);
    apply_legacy_delivery_compat(delivery);
}

impl Resolved {
    pub fn build(i: &Inputs) -> Resolved {
        Snapshot::capture_with(i.folders, i.root, i.listed, Some(i.enabled)).build()
    }

    pub fn build_user_only(folders: &Folders) -> Resolved {
        Resolved::build_user_with(folders, Vec::new())
    }

    pub fn build_user_for_project(folders: &Folders, project: Option<&str>) -> Resolved {
        let config_path = folders.user_config();
        let config_raw = read_optional(&config_path);
        Resolved::build_from_snapshot(&Snapshot::user_only(config_path, config_raw, Vec::new()).for_project(project))
    }

    pub fn build_user_with(folders: &Folders, skills: Vec<Skill>) -> Resolved {
        let config_path = folders.user_config();
        let config_raw = read_optional(&config_path);
        Resolved::build_user_from_raw(config_path, config_raw, skills)
    }

    pub fn build_user_from_raw(
        config_path: PathBuf,
        config_raw: std::result::Result<Option<Vec<u8>>, String>,
        skills: Vec<Skill>,
    ) -> Resolved {
        Resolved::build_from_snapshot(&Snapshot::user_only(config_path, config_raw, skills))
    }

    pub fn build_user_scoped(
        config_path: PathBuf,
        config_raw: std::result::Result<Option<Vec<u8>>, String>,
        repo: Option<&str>,
        project: Option<&str>,
    ) -> Resolved {
        let mut snap = Snapshot::user_only(config_path, config_raw, Vec::new());
        snap.repo_key = repo.filter(|r| !r.is_empty()).map(String::from);
        Resolved::build_from_snapshot(&snap.for_project(project))
    }

    fn build_from_snapshot(s: &Snapshot) -> Resolved {
        let mut r = Self::build_layers(s, s.repo_key.as_deref(), s.project_key.as_deref());
        if r.user_repo.is_some() || r.user_project.is_some() {
            r.beneath = Some(Box::new(Self::build_layers(s, None, None)));
        }
        r
    }

    fn build_layers(s: &Snapshot, repo_key: Option<&str>, project_key: Option<&str>) -> Resolved {
        let config_file = &s.config_path;
        let mut config_problems = Vec::new();
        let mut user = match &s.config_raw {
            Ok(Some(raw)) => match parse_user_config(config_file, raw) {
                Ok(c) => c,
                Err(e) => {
                    config_problems.push(e);
                    Map::new()
                }
            },
            Ok(None) => Map::new(),
            Err(e) => {
                config_problems.push(e.clone());
                Map::new()
            }
        };
        if !user.is_empty() {
            config_problems.extend(validate_config(&user, &file_label(config_file)));
        }
        if !config_problems.is_empty() {
            user = Map::new();
        }
        let (block, mut repo_problems) = match &s.agents_md_raw {
            Ok(Some(raw)) => parse_agent_workflow(&String::from_utf8_lossy(raw)),
            Ok(None) => (Map::new(), Vec::new()),
            Err(e) => (Map::new(), vec![e.clone()]),
        };
        let repo_config_path = &s.repo_config_path;
        let repo_label = file_label(repo_config_path);
        let mut repo_json_problems = Vec::new();
        let mut repo_json = match &s.repo_config_raw {
            Ok(Some(raw)) => match parse_user_config(repo_config_path, raw) {
                Ok(c) => c,
                Err(e) => {
                    repo_json_problems.push(e);
                    Map::new()
                }
            },
            Ok(None) => Map::new(),
            Err(e) => {
                repo_json_problems.push(e.clone());
                Map::new()
            }
        };
        if !repo_json.is_empty() {
            repo_json_problems.extend(validate_repo_config(&repo_json, &repo_label));
        }
        if !repo_json_problems.is_empty() {
            repo_json = Map::new();
        }
        let catalog_read = repo_json_problems.is_empty();
        repo_problems.extend(repo_json_problems);
        let roles = role_catalog(&repo_json, &repo_label);
        let user_label = file_label(config_file);
        let own = repo_key.and_then(|key| user_repo_entry(&user, key));
        let user_repo = own.map(|(_, entry)| entry.clone()).unwrap_or_default();
        let user_repo_key = own.map(|(key, _)| key.to_string());
        let user_repo_label = repo_entry_label(&user_label, user_repo_key.as_deref().unwrap_or_default());
        let own_project = project_key.and_then(|key| user_project_entry(&user, key));
        let user_project = own_project.map(|(_, entry)| entry.clone()).unwrap_or_default();
        let tiers = user.get(TIERS_KEY).and_then(Value::as_object).cloned().unwrap_or_default();
        let role_bindings = user_repo.get(ROLES_KEY).and_then(Value::as_object).cloned().unwrap_or_default();
        let role_warnings = if catalog_read {
            role_bindings
                .keys()
                .filter(|k| !roles.iter().any(|r| r["role"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(k))))
                .map(|k| {
                    format!("{user_repo_label}.{ROLES_KEY}.{k}: {repo_label} declares no role {}, so this binding is unused", py_str(k))
                })
                .collect()
        } else {
            Vec::new()
        };
        let eff = merged(&Layers {
            user: &user,
            user_label: &user_label,
            block: &block,
            repo_json: &repo_json,
            repo_label: &repo_label,
            user_repo: &user_repo,
            user_repo_label: &user_repo_label,
            user_project: &user_project,
        });
        let resolver = Resolver::from_disk(s.skills.clone(), &s.listed);
        let review = if !eff.review_set {
            let hit = resolver.resolve(DEFAULT_REVIEW);
            if hit["status"] == "missing" || hit["name"] != DEFAULT_REVIEW {
                json!({"slot": "review", "source": "default", "skill": null, "args": null,
                       "note": format!("{NO_REVIEWER_NOTE}; suggest {REVIEW_SUGGESTION}")})
            } else {
                json!({"slot": "review", "source": "default", "skill": hit, "args": null})
            }
        } else {
            let (cfg, src) = &eff.review;
            match &cfg.skill {
                None => {
                    json!({"slot": "review", "source": src, "skill": null, "args": null, "note": "none configured"})
                }
                Some(r) => json!({"slot": "review", "source": src, "skill": resolver.resolve(r), "args": cfg.args}),
            }
        };
        let profiles: Vec<Value> = eff.profiles.iter().map(|p| resolve_profile(p, &resolver)).collect();
        let mut routes = Vec::new();
        let mut route_problems = Vec::new();
        for r in &eff.routes {
            match eff.profiles.iter().find(|p| p.name.eq_ignore_ascii_case(&r.profile)) {
                Some(p) => routes.push(json!({"paths": r.paths, "profile": p.name, "source": r.source})),
                None => {
                    route_problems.push(format!(
                        "{}.routes[{}].profile: {} names no profile, so the route is ignored; {}",
                        r.label,
                        r.index,
                        py_str(&r.profile),
                        known_profiles(&eff.profiles.iter().map(|p| p.name.clone()).collect::<Vec<_>>())
                    ));
                }
            }
        }
        let passes = json!({"slot": "passes", "source": eff.passes.1,
                            "skills": eff.passes.0.iter().map(|r| resolver.resolve(r)).collect::<Vec<_>>()});
        let renewals: Vec<Value> =
            eff.credentials.0.iter().map(|(m, s)| json!({"match": m, "skill": resolver.resolve(s)})).collect();
        let credentials = json!({"slot": "credentials", "source": eff.credentials.1, "renewals": renewals});
        let delivery = resolve_delivery(&eff.delivery.0, &eff.delivery.1, &resolver);
        let mut models: Vec<ModelSlot> =
            eff.models.into_iter().map(|(role, (spec, source))| ModelSlot::from_value(role, &spec, source)).collect();
        models.sort_by_key(|m| MODEL_ROLES.iter().position(|r| *r == m.role));
        Resolved {
            repo: text(&s.root),
            config: s.config_exists.then(|| text(config_file)),
            repo_config: s.repo_config_exists.then(|| text(repo_config_path)),
            user_repo: user_repo_key,
            user_repo_entry: own.is_some().then(|| user_repo.clone()),
            user_project: own_project.map(|(key, _)| key.to_string()),
            user_project_entry: own_project.is_some().then(|| user_project.clone()),
            beneath: None,
            review,
            passes,
            credentials,
            delivery,
            models,
            config_problems,
            repo_problems,
            route_problems,
            profiles,
            routes,
            roles,
            tiers,
            role_bindings,
            role_warnings,
        }
    }

    pub fn without_skill_tool(mut self) -> Resolved {
        for v in [&mut self.review, &mut self.passes, &mut self.credentials, &mut self.delivery] {
            inline_paths(v);
        }
        self.profiles.iter_mut().for_each(inline_paths);
        self
    }

    pub fn problems(&self) -> Vec<String> {
        self.config_problems.iter().chain(&self.repo_problems).chain(&self.route_problems).cloned().collect()
    }

    pub fn checked_specs(&self) -> Vec<Option<Map<String, Value>>> {
        let named = |chain: &[Map<String, Value>]| -> Vec<Option<Map<String, Value>>> {
            chain.iter().filter(|s| s.contains_key("model")).cloned().map(Some).collect()
        };
        let mut out = Vec::new();
        let views = self.profiles.iter().filter_map(|p| p["name"].as_str()).filter_map(|n| self.with_profile(n));
        for view in std::iter::once(self.clone()).chain(views) {
            for m in &view.models {
                if let Some(chain) = &m.chain {
                    out.extend(named(chain));
                } else if m.spec.is_some() || m.role != REVIEWER_ROLE {
                    out.push(m.spec.clone());
                }
            }
        }
        out
    }

    fn role_values(&self, only: Option<&Value>) -> Vec<Value> {
        let roles: Vec<&Value> = match only {
            Some(r) => vec![r],
            None => self.roles.iter().collect(),
        };
        roles.into_iter().filter_map(|r| self.role_plan(r)).map(|p| p.value).collect()
    }

    pub fn role_specs(&self, only: Option<&Value>) -> Vec<Option<Map<String, Value>>> {
        self.role_checked_specs(only).into_iter().map(|(s, _)| s).collect()
    }

    pub fn role_checked_specs(&self, only: Option<&Value>) -> Vec<(Option<Map<String, Value>>, bool)> {
        let mut out: Vec<(Option<Map<String, Value>>, bool)> =
            self.checked_specs().into_iter().map(|s| (s, false)).collect();
        let roles: Vec<&Value> = match only {
            Some(r) => vec![r],
            None => self.roles.iter().collect(),
        };
        for r in roles {
            let Some(plan) = self.role_plan(r) else { continue };
            let driver_only = plan.source == BUILTIN_TIER_SOURCE;
            let specs = match &plan.value {
                Value::Array(chain) => chain.iter().collect(),
                other => vec![other],
            };
            out.extend(
                specs
                    .into_iter()
                    .filter_map(Value::as_object)
                    .filter(|s| s.contains_key("model"))
                    .cloned()
                    .map(|s| (Some(s), driver_only)),
            );
        }
        out
    }

    pub fn role_pool_needs(&self, only: Option<&Value>) -> BTreeSet<(String, Vec<String>)> {
        let roles: Vec<&Value> = match only {
            Some(r) => vec![r],
            None => self.roles.iter().collect(),
        };
        let mut out = BTreeSet::new();
        for r in roles {
            let (Some(plan), Some((_, needs))) = (self.role_plan(r), role_needs_key(r)) else { continue };
            let specs = match &plan.value {
                Value::Array(chain) => chain.iter().collect(),
                other => vec![other],
            };
            out.extend(specs.into_iter().filter_map(|s| s["pool"].as_str()).map(|p| (p.to_string(), needs.clone())));
        }
        out
    }

    pub fn role_pools(&self, only: Option<&Value>) -> BTreeSet<String> {
        let values = self.role_values(only);
        let specs = values.iter().flat_map(|v| match v {
            Value::Array(chain) => chain.iter().collect(),
            other => vec![other],
        });
        specs.filter_map(|s| s["pool"].as_str()).map(String::from).collect()
    }

    fn tier_value(&self, tier: &str) -> Option<(Value, &'static str)> {
        match self.tiers.iter().find(|(k, _)| k.eq_ignore_ascii_case(tier)) {
            Some((_, v)) => Some((v.clone(), USER_TIER_SOURCE)),
            None => builtin_tier(tier).map(|v| (v, BUILTIN_TIER_SOURCE)),
        }
    }

    pub fn role_plan(&self, role: &Value) -> Option<RolePlan> {
        let name = role["role"].as_str()?;
        let bound = self.role_bindings.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v);
        let (binding, tier) = match bound {
            Some(b) => match b.get(TIER_KEY).and_then(Value::as_str) {
                Some(t) => (b.clone(), t),
                None => {
                    return Some(RolePlan {
                        binding: b.clone(),
                        value: b.clone(),
                        source: ROLE_BINDING_SOURCE,
                        via: format!("{ROLES_KEY}.{name}"),
                    });
                }
            },
            None => (Value::Null, role["tier"].as_str()?),
        };
        let (value, source) = self.tier_value(tier)?;
        Some(RolePlan { binding, value, source, via: format!("{TIERS_KEY}.{tier}") })
    }

    pub fn role_entry(
        &self,
        role: &Value,
        models: &Value,
        caps: &Caps,
        look: Option<&RoleLooks>,
        tagger: &capabilities::Tagger,
    ) -> Value {
        let Some(plan) = self.role_plan(role) else { return role_view(role, models) };
        let bound = bound_view(role, &plan, caps, look, tagger);
        match default_cannot_run(role, &plan, &bound, caps) {
            Some(info) => {
                let mut out = role_view(role, models);
                out["info"] = json!([info]);
                out
            }
            None => bound,
        }
    }

    pub fn role_list(&self, caps: &Caps, look: Option<&RoleLooks>, tagger: &capabilities::Tagger) -> Vec<Value> {
        self.roles
            .iter()
            .map(|r| {
                let Some(plan) = self.role_plan(r) else { return r.clone() };
                let bound = bound_view(r, &plan, caps, look, tagger);
                match default_cannot_run(r, &plan, &bound, caps) {
                    Some(info) => {
                        let mut out = r.clone();
                        out["info"] = json!([info]);
                        out
                    }
                    None => role_list_entry(r, &bound, Some(&plan)),
                }
            })
            .collect()
    }

    pub fn model_searches(&self) -> Vec<String> {
        model_searches(&self.checked_specs())
    }

    pub fn find_profile(&self, name: &str) -> Option<&Value> {
        self.profiles.iter().find(|p| p["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
    }

    pub fn profile_named(&self, name: &str) -> std::result::Result<String, String> {
        match self.find_profile(name) {
            Some(p) => Ok(p["name"].as_str().unwrap_or(name).to_string()),
            None => Err(format!("no profile {name:?}; {}", known_profiles(&self.profile_names()))),
        }
    }

    pub fn profile_names(&self) -> Vec<String> {
        self.profiles.iter().filter_map(|p| p["name"].as_str()).map(String::from).collect()
    }

    pub fn with_profile(&self, name: &str) -> Option<Resolved> {
        let p = self.find_profile(name)?;
        let pname = p["name"].as_str().unwrap_or(name);
        let source = format!("profile {pname}");
        let mut r = self.clone();
        for (role, spec) in p["models"].as_object().into_iter().flatten() {
            if let Some(slot) = r.models.iter_mut().find(|m| &m.role == role) {
                *slot = ModelSlot::from_value(role.clone(), &layer_spec(&slot.value(), spec), source.clone());
            }
        }
        match p.get("review") {
            None => {}
            Some(Value::Null) => {
                r.review = json!({"slot": "review", "source": source, "skill": null, "args": null,
                                  "note": format!("off for profile {pname}")});
            }
            Some(o) => {
                let skill = o.get("skill").cloned().unwrap_or_else(|| r.review["skill"].clone());
                let args = o.get("args").or_else(|| r.review.get("args")).cloned().unwrap_or(Value::Null);
                let mut review = json!({"slot": "review", "source": source, "skill": skill, "args": args});
                if review["skill"].is_null()
                    && let Some(n) = r.review.get("note")
                {
                    review["note"] = n.clone();
                }
                r.review = review;
            }
        }
        if let Some(passes) = p.get("passes") {
            r.passes = json!({"slot": "passes", "source": source, "skills": passes});
        }
        Some(r)
    }

    pub fn route_for(&self, files: &[String]) -> Option<ActiveProfile> {
        for route in &self.routes {
            let globs = strs(&route["paths"]);
            let matched: Vec<String> =
                files.iter().filter(|f| globs.iter().any(|g| glob_matches(g, f).unwrap_or(false))).cloned().collect();
            if !matched.is_empty() {
                let name = route["profile"].as_str().unwrap_or_default().to_string();
                return Some(ActiveProfile { name, source: "route", matched });
            }
        }
        None
    }

    pub fn profile_views(&self, caps: &Caps) -> Vec<Value> {
        let mut out = Vec::new();
        for p in &self.profiles {
            let name = p["name"].as_str().unwrap_or_default();
            let view = self.with_profile(name).unwrap_or_else(|| self.clone());
            let sets = profile_sets(p);
            out.push(json!({
                "name": name,
                "source": p["source"],
                "sets": sets,
                "summary": if sets.is_empty() { "nothing".to_string() } else { sets.join(", ") },
                "review": view.review,
                "passes": view.passes,
                "models": view.models_json(caps),
            }));
        }
        out
    }

    pub fn models_json(&self, caps: &Caps) -> Value {
        let mut out = Map::new();
        for m in &self.models {
            out.insert(m.role.clone(), model_entry(m, caps));
        }
        let mut out = Value::Object(out);
        let worker = Caller::worker(&out, caps, None);
        choose_reviewer(&mut out[REVIEWER_ROLE], &worker, caps, &|_, _| PoolLook::Unchecked);
        out
    }

    pub fn all(&self, caps: &Caps) -> Value {
        self.all_with(caps, None)
    }

    pub fn all_with(&self, caps: &Caps, active: Option<&ActiveProfile>) -> Value {
        self.all_listing(caps, active, None, &capabilities::Tagger::default())
    }

    pub fn all_listing(
        &self,
        caps: &Caps,
        active: Option<&ActiveProfile>,
        look: Option<&RoleLooks>,
        tagger: &capabilities::Tagger,
    ) -> Value {
        let view = active.and_then(|a| self.with_profile(&a.name));
        let mut out = view.as_ref().unwrap_or(self).base_json(caps);
        out["profiles"] = json!(self.profile_views(caps));
        out["routes"] = json!(self.routes);
        out["profile"] = active.map_or(Value::Null, ActiveProfile::to_json);
        out["roles"] = json!(self.role_list(caps, look, tagger));
        refresh_roles(&mut out);
        out
    }

    pub fn base_json(&self, caps: &Caps) -> Value {
        let mut out = json!({
            "repo": self.repo,
            "config": self.config,
            "review": self.review,
            "passes": self.passes,
            "credentials": self.credentials,
            "delivery": self.delivery,
            "models": self.models_json(caps),
        });
        if let Some(rc) = &self.repo_config {
            out["repoConfig"] = json!(rc);
        }
        if let Some(key) = &self.user_repo {
            out["userRepo"] = json!(key);
        }
        if let Some(key) = &self.user_project {
            out["userProject"] = json!(key);
        }
        out
    }
}

pub fn checked_profile(method: &str, raw: Option<&str>) -> anyhow::Result<Option<String>> {
    let Some(raw) = raw else { return Ok(None) };
    let name = raw.trim();
    if !step_id_ok(name) {
        anyhow::bail!(
            "wf.{method}: profile {raw:?} is not a profile name; names start with a letter or digit and hold only letters, digits, '-', '_' and '.'"
        );
    }
    Ok(Some(name.to_string()))
}

pub(crate) fn known_profiles(names: &[String]) -> String {
    if names.is_empty() { "no profiles are configured".into() } else { format!("profiles are {}", names.join(", ")) }
}

fn resolve_profile(p: &ProfileAcc, resolver: &Resolver) -> Value {
    let mut v = json!({"name": p.name, "source": p.sources.join(", ")});
    if !p.models.is_empty() {
        let models: Map<String, Value> = p.models.iter().map(|(role, spec)| (role.clone(), spec.clone())).collect();
        v["models"] = Value::Object(models);
    }
    match &p.review {
        None => {}
        Some(ReviewOverlay::Off) => v["review"] = Value::Null,
        Some(ReviewOverlay::Set { skill, args }) => {
            let mut o = Map::new();
            if let Some(s) = skill {
                o.insert("skill".into(), resolver.resolve(s));
            }
            if let Some(a) = args {
                o.insert("args".into(), json!(a));
            }
            v["review"] = Value::Object(o);
        }
    }
    if let Some(passes) = &p.passes {
        v["passes"] = json!(passes.iter().map(|r| resolver.resolve(r)).collect::<Vec<_>>());
    }
    v
}

fn profile_sets(p: &Value) -> Vec<String> {
    let mut sets: Vec<String> =
        p["models"].as_object().into_iter().flatten().map(|(role, _)| format!("models.{role}")).collect();
    match p.get("review") {
        None => {}
        Some(Value::Null) => sets.push("review off".into()),
        Some(o) => {
            for k in REVIEW_KEYS {
                if o.get(*k).is_some() {
                    sets.push(format!("review.{k}"));
                }
            }
        }
    }
    if p.get("passes").is_some() {
        sets.push("passes".into());
    }
    sets
}

pub fn select_profile(
    r: &Resolved,
    explicit: Option<&str>,
    linked: Option<(&str, &'static str)>,
    files: Option<&[String]>,
    warnings: &mut Vec<String>,
) -> std::result::Result<Option<ActiveProfile>, String> {
    let found = |want: &str, source: &'static str| {
        r.find_profile(want).map(|p| ActiveProfile {
            name: p["name"].as_str().unwrap_or(want).to_string(),
            source,
            matched: Vec::new(),
        })
    };
    if let Some(want) = explicit {
        return match found(want, "argument") {
            Some(a) => Ok(Some(a)),
            None => Err(format!("no profile {want:?}; {}", known_profiles(&r.profile_names()))),
        };
    }
    if let Some((want, source)) = linked {
        if let Some(a) = found(want, source) {
            return Ok(Some(a));
        }
        warnings.push(format!(
            "the {source} profile {want:?} is no longer configured, so slots resolved without a profile; {}",
            known_profiles(&r.profile_names())
        ));
        return Ok(None);
    }
    Ok(files.and_then(|f| r.route_for(f)))
}

#[derive(Clone, Debug)]
pub enum Caps {
    Unchecked,
    Failed(String),
    Got(Value),
}

impl Caps {
    pub(crate) fn get(&self) -> Option<&Value> {
        match self {
            Caps::Got(v) => Some(v),
            _ => None,
        }
    }

    pub(crate) fn why(&self) -> String {
        match self {
            Caps::Failed(e) => format!("T3 unreachable ({e})"),
            _ => "T3 not checked".into(),
        }
    }
}

pub fn provider_disabled_constraints(p: &Value) -> Vec<String> {
    p["constraints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            let s = match x {
                Value::String(s) => s.trim().to_string(),
                other => other.to_string(),
            };
            s.to_lowercase().contains("disabled").then_some(s)
        })
        .collect()
}

pub fn provider_disabled(p: &Value) -> bool {
    !provider_disabled_constraints(p).is_empty()
}

pub fn provider_by_id<'a>(caps: &'a Value, id: &str) -> Option<&'a Value> {
    caps["providers"].as_array()?.iter().find(|p| p["providerInstanceId"].as_str() == Some(id))
}

pub fn disabled_named_instance(caps: &Value, provider: Option<&str>) -> Option<String> {
    let id = provider.filter(|s| !s.is_empty())?;
    let p = provider_by_id(caps, id)?;
    let disabled = provider_disabled_constraints(p);
    (!disabled.is_empty()).then(|| format!("provider instance {id} is disabled ({})", disabled.join("; ")))
}

pub fn matching_providers<'a>(caps: &'a Value, provider: Option<&str>) -> Vec<&'a Value> {
    let all = caps["providers"].as_array().map(Vec::as_slice).unwrap_or_default();
    match provider.filter(|s| !s.is_empty()) {
        None => all.iter().collect(),
        Some(want) => match provider_by_id(caps, want) {
            Some(exact) => vec![exact],
            None => all.iter().filter(|p| p["driverKind"].as_str() == Some(want)).collect(),
        },
    }
}

pub fn driver_providers<'a>(caps: &'a Value, driver: Option<&str>) -> Vec<&'a Value> {
    let all = caps["providers"].as_array().map(Vec::as_slice).unwrap_or_default();
    match driver.filter(|s| !s.is_empty()) {
        None => all.iter().collect(),
        Some(want) => all.iter().filter(|p| p["driverKind"].as_str() == Some(want)).collect(),
    }
}

fn offers_in(providers: Vec<&Value>, model: &str) -> Vec<(String, Value)> {
    let mut offers: Vec<(String, Value)> = Vec::new();
    for p in providers {
        if provider_disabled(p) {
            continue;
        }
        let pid = p["providerInstanceId"].as_str().unwrap_or_default().to_string();
        for m in p["models"].as_array().into_iter().flatten() {
            if m["id"].as_str() == Some(model) {
                match offers.iter_mut().find(|(k, _)| *k == pid) {
                    Some(slot) => slot.1 = m.clone(),
                    None => offers.push((pid.clone(), m.clone())),
                }
            }
        }
    }
    offers
}

pub fn model_offers(caps: &Value, model: &str, provider: Option<&str>) -> Vec<(String, Value)> {
    offers_in(matching_providers(caps, provider), model)
}

pub fn model_offers_for_driver(caps: &Value, model: &str, driver: Option<&str>) -> Vec<(String, Value)> {
    offers_in(driver_providers(caps, driver), model)
}

pub fn merge_caps(base: &mut Value, extra: &Value) {
    let Some(extra_providers) = extra["providers"].as_array() else { return };
    if !base["providers"].is_array() {
        base["providers"] = json!([]);
    }
    let Some(base_providers) = base["providers"].as_array_mut() else { return };
    for ep in extra_providers {
        let Some(pid) = ep["providerInstanceId"].as_str() else { continue };
        match base_providers.iter_mut().find(|bp| bp["providerInstanceId"].as_str() == Some(pid)) {
            Some(bp) => {
                if let Some(ec) = ep.get("constraints").and_then(Value::as_array) {
                    bp["constraints"] = Value::Array(ec.clone());
                }
                let extra_models = ep["models"].as_array().into_iter().flatten();
                if !bp["models"].is_array() {
                    bp["models"] = json!([]);
                }
                if let Some(bm) = bp["models"].as_array_mut() {
                    for em in extra_models {
                        let id = em["id"].as_str();
                        if !bm.iter().any(|m| m["id"].as_str() == id) {
                            bm.push(em.clone());
                        }
                    }
                }
            }
            None => base_providers.push(ep.clone()),
        }
    }
}

pub fn effort_option(entry: &Value) -> Option<(Vec<String>, Option<String>)> {
    for o in entry["options"].as_array().into_iter().flatten() {
        if o["id"].as_str().is_some_and(|i| EFFORT_OPTIONS.contains(&i)) {
            let vals = o["values"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))
                .collect();
            let default = o.get("default").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
            return Some((vals, default));
        }
    }
    None
}

pub fn offers_effort(entry: &Value, effort: &str) -> bool {
    entry["options"].as_array().into_iter().flatten().any(|o| {
        o["id"].as_str().is_some_and(|i| EFFORT_OPTIONS.contains(&i))
            && o["values"].as_array().is_some_and(|v| v.iter().any(|x| x == effort))
    })
}

fn effort_values(entry: &Value) -> Option<Vec<String>> {
    effort_option(entry).map(|(vals, _)| vals)
}

fn check_model_with(spec: &Map<String, Value>, caps: &Value, driver_only: bool) -> Option<String> {
    let model = spec.get("model").and_then(Value::as_str).unwrap_or_default();
    let provider = spec.get("provider").and_then(Value::as_str);
    let offers =
        if driver_only { model_offers_for_driver(caps, model, provider) } else { model_offers(caps, model, provider) };
    let on = provider.map_or(String::new(), |p| format!(" on {p}"));
    if offers.is_empty() {
        if !driver_only && let Some(why) = disabled_named_instance(caps, provider) {
            return Some(why);
        }
        return Some(format!("T3 offers no enabled provider with model {model}{on}"));
    }
    if let Some(effort) = spec.get("effort").and_then(Value::as_str).filter(|e| !e.is_empty()) {
        if offers.iter().any(|(_, m)| offers_effort(m, effort)) {
            return None;
        }
        let allowed: Vec<Option<Vec<String>>> = offers.iter().map(|(_, m)| effort_values(m)).collect();
        return match allowed.iter().flatten().next() {
            Some(first) => Some(format!("effort {effort} is not offered for {model}{on} ({})", first.join(", "))),
            None => Some(format!("effort {effort} is not offered for {model}{on} (no effort options)")),
        };
    }
    None
}

pub fn check_model(spec: &Map<String, Value>, caps: &Value) -> Option<String> {
    check_model_with(spec, caps, false)
}

pub fn check_model_for_driver(spec: &Map<String, Value>, caps: &Value) -> Option<String> {
    check_model_with(spec, caps, true)
}

pub fn default_model_spec() -> Map<String, Value> {
    [
        ("provider".to_string(), json!(DEFAULT_PROVIDER)),
        ("model".to_string(), json!(DEFAULT_MODEL)),
        ("effort".to_string(), json!(DEFAULT_EFFORT)),
    ]
    .into_iter()
    .collect()
}

pub fn check_default_model(caps: &Value) -> Option<String> {
    let offers = model_offers_for_driver(caps, DEFAULT_MODEL, Some(DEFAULT_PROVIDER));
    if offers.is_empty() {
        return Some(format!("T3 offers no enabled provider with model {DEFAULT_MODEL} on {DEFAULT_PROVIDER}"));
    }
    let allowed: Vec<Option<Vec<String>>> = offers.iter().map(|(_, m)| effort_values(m)).collect();
    if allowed.iter().any(|a| a.as_ref().is_some_and(|v| v.iter().any(|x| x == DEFAULT_EFFORT))) {
        return None;
    }
    match allowed.iter().flatten().next() {
        Some(first) => Some(format!(
            "effort {DEFAULT_EFFORT} is not offered for {DEFAULT_MODEL} on {DEFAULT_PROVIDER} ({})",
            first.join(", ")
        )),
        None => Some(format!(
            "effort {DEFAULT_EFFORT} is not offered for {DEFAULT_MODEL} on {DEFAULT_PROVIDER} (no effort options)"
        )),
    }
}

pub fn model_searches(specs: &[Option<Map<String, Value>>]) -> Vec<String> {
    let mut out = Vec::new();
    for spec in specs {
        let search = match spec {
            None => Some(DEFAULT_MODEL.to_string()),
            Some(s) if s.contains_key("pool") => None,
            Some(s) => s.get("model").and_then(Value::as_str).map(String::from),
        };
        if let Some(s) = search.filter(|s| !out.contains(s)) {
            out.push(s);
        }
    }
    out
}

pub fn model_needs_search(spec: &Map<String, Value>, caps: &Value) -> bool {
    check_model(spec, caps).is_some()
}

pub fn model_needs_search_for_driver(spec: &Map<String, Value>, caps: &Value) -> bool {
    check_model_for_driver(spec, caps).is_some()
}

pub fn default_model_needs_search(caps: &Value) -> bool {
    check_default_model(caps).is_some()
}

fn chain_entry(m: &ModelSlot, chain: &[Map<String, Value>], caps: &Caps) -> Value {
    let candidates: Vec<Value> = chain
        .iter()
        .map(|spec| {
            let one =
                ModelSlot { role: m.role.clone(), spec: Some(spec.clone()), chain: None, source: m.source.clone() };
            let mut e = model_entry(&one, caps);
            if let Some(o) = e.as_object_mut() {
                o.remove("slot");
                o.remove("source");
            }
            e
        })
        .collect();
    let mut out =
        json!({"slot": format!("model.{}", m.role), "source": m.source, "spec": Value::Null, "chain": candidates});
    choose_reviewer(&mut out, &Caller::default(), caps, &|_, _| PoolLook::Unchecked);
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caller {
    pub families: Vec<String>,
    pub drivers: Vec<String>,
    pub from: String,
    pub explicit: bool,
    pub implicit_drivers: bool,
}

impl Caller {
    pub fn thread(model: Option<&str>, driver: Option<&str>) -> Caller {
        Caller {
            families: model.and_then(model_family).map(String::from).into_iter().collect(),
            drivers: driver.filter(|d| !d.is_empty()).map(String::from).into_iter().collect(),
            from: "the caller".into(),
            explicit: false,
            implicit_drivers: false,
        }
    }

    pub fn worker(models: &Value, caps: &Caps, pool: Option<&[Side]>) -> Caller {
        let spec = &models["worker"]["spec"];
        let (families, drivers): (Vec<Option<String>>, Vec<String>) = match pool {
            Some(sides) => {
                let ready: Vec<&Side> = sides.iter().filter(|s| s.unready.is_none()).collect();
                let mut drivers: Vec<String> = ready.iter().flat_map(|s| s.drivers.clone()).collect();
                drivers.sort();
                drivers.dedup();
                (ready.iter().map(|s| s.family.clone()).collect(), drivers)
            }
            None => {
                (vec![spec["model"].as_str().and_then(model_family).map(String::from)], spec_drivers(spec, caps.get()))
            }
        };
        let family = match families.first() {
            Some(Some(f)) if families.iter().all(|x| x.as_ref() == Some(f)) => Some(f.clone()),
            _ => None,
        };
        Caller {
            families: family.into_iter().collect(),
            drivers: if drivers.len() == 1 { drivers } else { Vec::new() },
            from: "models.worker".into(),
            explicit: false,
            implicit_drivers: false,
        }
    }

    pub fn avoiding(self, families: Option<Vec<String>>, drivers: Option<Vec<String>>) -> Caller {
        if families.is_none() && drivers.is_none() {
            return self;
        }
        let next_families = families.map_or(self.families, |f| avoid_set(f, true));
        let implicit_drivers = !next_families.is_empty() && drivers.is_none() && !self.drivers.is_empty();
        Caller {
            families: next_families,
            drivers: drivers.map_or(self.drivers, |d| avoid_set(d, false)),
            from: "the avoid set".into(),
            explicit: true,
            implicit_drivers,
        }
    }

    pub fn known(&self) -> bool {
        !self.families.is_empty() || !self.drivers.is_empty()
    }

    fn view(&self) -> Value {
        let mut v = json!({"from": self.from});
        put_avoid(&mut v, "family", "families", &self.families, true);
        put_avoid(&mut v, "driver", "drivers", &self.drivers, true);
        v
    }

    fn hints(&self) -> Value {
        let mut v = json!({});
        put_avoid(&mut v, "avoidFamily", "avoidFamilies", &self.families, false);
        put_avoid(&mut v, "avoidDriver", "avoidDrivers", &self.drivers, false);
        v
    }
}

pub fn avoid_set(values: impl IntoIterator<Item = String>, family: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for v in values {
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        let v = if family { crate::family::family_name(v) } else { v.to_string() };
        if seen.insert(v.clone()) {
            out.push(v);
        }
    }
    out
}

fn put_avoid(v: &mut Value, one: &str, many: &str, set: &[String], always_one: bool) {
    match set {
        [only] => v[one] = json!(only),
        [] if always_one => v[one] = Value::Null,
        [] => {}
        _ => {
            if always_one {
                v[one] = Value::Null;
            }
            v[many] = json!(set);
        }
    }
}

pub fn avoid_hints(sel: &Value) -> (Vec<String>, Vec<String>) {
    let read = |one: &str, many: &str| -> Vec<String> {
        let mut out: Vec<String> = sel[one].as_str().map(String::from).into_iter().collect();
        out.extend(sel[many].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from));
        out
    };
    (read("avoidFamily", "avoidFamilies"), read("avoidDriver", "avoidDrivers"))
}

pub fn phrase(set: &[String]) -> String {
    match set {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub family: Option<String>,
    pub drivers: Vec<String>,
    pub unready: Option<String>,
}

#[derive(Clone)]
pub enum PoolLook {
    Unchecked,
    Missing,
    Unrunnable(String),
    Inconclusive,
    Ready { unlike: bool, verified: bool },
}

pub fn instance_driver(caps: &Value, id: &str) -> Option<String> {
    caps["providers"]
        .as_array()?
        .iter()
        .find(|p| p["providerInstanceId"].as_str() == Some(id))
        .and_then(|p| p["driverKind"].as_str())
        .map(String::from)
}

pub fn spec_drivers(spec: &Value, caps: Option<&Value>) -> Vec<String> {
    let Some(caps) = caps else { return Vec::new() };
    let providers = caps["providers"].as_array().map(Vec::as_slice).unwrap_or_default();
    let driver_of = |id: &str| instance_driver(caps, id);
    let mut out: Vec<String> = match (spec["provider"].as_str(), spec["model"].as_str()) {
        (_, Some(model)) => {
            let offers = model_offers(caps, model, spec["provider"].as_str());
            let effort = spec["effort"].as_str().filter(|e| !e.is_empty());
            let fits = |e: &Value| effort.is_none_or(|want| offers_effort(e, want));
            let fitting: Vec<&(String, Value)> = offers.iter().filter(|(_, e)| fits(e)).collect();
            let usable = if fitting.is_empty() { offers.iter().collect() } else { fitting };
            usable.iter().filter_map(|(id, _)| driver_of(id)).collect()
        }
        (Some(p), None) => match driver_of(p) {
            Some(d) => vec![d],
            None if providers.iter().any(|x| x["driverKind"].as_str() == Some(p)) => vec![p.to_string()],
            None => Vec::new(),
        },
        (None, None) => Vec::new(),
    };
    out.sort();
    out.dedup();
    out
}

enum Likeness {
    Same(String),
    Other,
    Unknown,
}

fn likeness(side: &Side, caller: &Caller) -> Likeness {
    if let (false, Some(theirs)) = (caller.families.is_empty(), &side.family) {
        return if caller.families.contains(theirs) {
            Likeness::Same(format!("same model family as {} ({theirs})", caller.from))
        } else {
            Likeness::Other
        };
    }
    if caller.drivers.is_empty() || side.drivers.is_empty() {
        return Likeness::Unknown;
    }
    if side.drivers.iter().all(|x| caller.drivers.contains(x)) {
        let d = phrase(&side.drivers);
        Likeness::Same(format!("same driver as {} ({d}), and no model family to tell them apart", caller.from))
    } else if caller.implicit_drivers {
        Likeness::Unknown
    } else {
        Likeness::Other
    }
}

pub fn is_like(side: &Side, caller: &Caller) -> bool {
    matches!(likeness(side, caller), Likeness::Same(_))
}

pub fn is_unlike(side: &Side, caller: &Caller) -> bool {
    matches!(likeness(side, caller), Likeness::Other)
}

pub fn spec_label(spec: &Value) -> String {
    if let Some(p) = spec["pool"].as_str() {
        return format!("pool {p}");
    }
    let mut t = spec["model"].as_str().unwrap_or("?").to_string();
    if let Some(e) = spec["effort"].as_str().filter(|e| !e.is_empty()) {
        t.push_str(&format!(" effort {e}"));
    }
    if let Some(p) = spec["provider"].as_str().filter(|p| !p.is_empty()) {
        t.push_str(&format!(" on {p}"));
    }
    t
}

const CHOICE_KEYS: &[&str] = &[
    "spec",
    "note",
    "problem",
    "chosen",
    "skipped",
    "reason",
    "warning",
    "caller",
    "avoidFamily",
    "avoidFamilies",
    "avoidDriver",
    "avoidDrivers",
    "workerWarning",
];

pub fn choose_reviewer(entry: &mut Value, caller: &Caller, caps: &Caps, pools: &dyn Fn(&str, &Caller) -> PoolLook) {
    let Some(mut chain) = entry["chain"].as_array().cloned() else { return };
    let slot = entry["slot"].as_str();
    let role = slot
        .and_then(|s| s.strip_prefix("model.").or_else(|| s.starts_with("role.").then_some(s)))
        .unwrap_or(REVIEWER_ROLE)
        .to_string();
    if let Some(o) = entry.as_object_mut() {
        o.retain(|k, _| !CHOICE_KEYS.contains(&k.as_str()));
    }
    let mut looks: Vec<Option<PoolLook>> = Vec::new();
    for c in chain.iter_mut() {
        let look = c["spec"]["pool"].as_str().filter(|_| c["problem"].is_null()).map(|p| pools(p, caller));
        if let Some(PoolLook::Unrunnable(why)) = &look {
            c["problem"] = json!(why);
        }
        looks.push(look);
    }
    let label = |i: usize| format!("[{i}] {}", spec_label(&chain[i]["spec"]));
    let mut skipped: Vec<(usize, String)> = Vec::new();
    let mut first_usable: Option<(usize, Value)> = None;
    let mut first_unknown: Option<(usize, Value)> = None;
    let mut chosen: Option<(usize, Value)> = None;
    for (i, c) in chain.iter().enumerate() {
        if let Some(p) = c["problem"].as_str() {
            skipped.push((i, p.to_string()));
            continue;
        }
        let mut avoid = json!({});
        let like = match (&looks[i], c["spec"]["pool"].as_str()) {
            (Some(look), Some(pool)) => match look {
                PoolLook::Missing => {
                    skipped.push((i, format!("pool {pool} is not in inspan's config")));
                    continue;
                }
                PoolLook::Unchecked | PoolLook::Unrunnable(_) | PoolLook::Inconclusive => Likeness::Unknown,
                PoolLook::Ready { unlike: false, .. } => {
                    Likeness::Same(format!("every member that can run is like {}", caller.from))
                }
                PoolLook::Ready { unlike: true, verified } => {
                    avoid = caller.hints();
                    if caller.known() && !verified { Likeness::Unknown } else { Likeness::Other }
                }
            },
            _ => {
                let side = Side {
                    family: c["spec"]["model"].as_str().and_then(model_family).map(String::from),
                    drivers: spec_drivers(&c["spec"], caps.get()),
                    unready: None,
                };
                let like = likeness(&side, caller);
                let by_driver = caller.families.is_empty() || side.family.is_none();
                let shared: Vec<String> = caller.drivers.iter().filter(|d| side.drivers.contains(d)).cloned().collect();
                if let (true, Likeness::Other) = (by_driver, &like) {
                    put_avoid(&mut avoid, "avoidDriver", "avoidDrivers", &shared, false);
                }
                like
            }
        };
        if first_usable.is_none() {
            first_usable = Some((i, avoid.clone()));
        }
        let unverified_pool =
            matches!(&looks[i], Some(PoolLook::Ready { unlike: true, verified: false } | PoolLook::Inconclusive));
        match like {
            Likeness::Same(why) => skipped.push((i, why)),
            Likeness::Unknown if caller.known() && (caller.explicit || unverified_pool) => {
                skipped.push((i, format!("model family and driver cannot be told apart from {}", caller.from)));
                if first_unknown.is_none() {
                    first_unknown = Some((i, avoid));
                }
            }
            Likeness::Other | Likeness::Unknown => {
                chosen = Some((i, avoid));
                break;
            }
        }
    }
    let unverified = match (&chosen, first_unknown) {
        (None, Some(u)) => {
            skipped.retain(|(j, _)| *j != u.0);
            let w = format!(
                "no reviewer candidate that can run is known to be unlike {}, so the review may not be independent; \
                 using {}, whose model family and driver cannot be told apart from it",
                caller.from,
                label(u.0)
            );
            chosen = Some(u);
            Some(w)
        }
        _ => None,
    };
    let warning = match (&chosen, &first_usable) {
        _ if unverified.is_some() => unverified,
        (None, Some((i, _))) => {
            skipped.retain(|(j, _)| j != i);
            Some(format!(
                "every reviewer candidate that can run is like {}, so the review is not independent; using {}",
                caller.from,
                label(*i)
            ))
        }
        _ => None,
    };
    let pick = chosen.or(first_usable);
    let skipped_text: Vec<String> = skipped.iter().map(|(i, why)| format!("{}: {why}", label(*i))).collect();
    let o = entry.as_object_mut().expect("a model entry is an object");
    match &pick {
        Some((i, avoid)) => {
            for k in ["spec", "note", "problem"] {
                if let Some(v) = chain[*i].get(k) {
                    o.insert(k.into(), v.clone());
                }
            }
            for (k, v) in avoid.as_object().into_iter().flatten() {
                o.insert(k.clone(), v.clone());
            }
            o.insert("chosen".into(), json!(i));
            let mut reason = format!("chose {}", label(*i));
            if !skipped_text.is_empty() {
                reason.push_str(&format!("; skipped {}", skipped_text.join("; ")));
            }
            o.insert("reason".into(), json!(reason));
        }
        None => {
            let first = chain.first().filter(|_| role == REVIEWER_ROLE);
            o.insert("spec".into(), first.map_or(Value::Null, |c| c["spec"].clone()));
            o.insert("chosen".into(), Value::Null);
            o.insert("problem".into(), json!(format!("no {role} candidate can run: {}", skipped_text.join("; "))));
            o.insert("reason".into(), json!(format!("skipped {}", skipped_text.join("; "))));
        }
    }
    o.insert("chain".into(), json!(chain));
    o.insert(
        "skipped".into(),
        json!(
            skipped
                .iter()
                .map(|(i, why)| json!({"index": i, "spec": chain[*i]["spec"], "reason": why}))
                .collect::<Vec<_>>()
        ),
    );
    if let Some(w) = warning {
        o.insert("warning".into(), json!(w));
    }
    o.insert("caller".into(), if caller.known() || caller.explicit { caller.view() } else { Value::Null });
}

pub fn judge_reviewer(entry: &mut Value, caller: &Caller, caps: &Caps, pools: &dyn Fn(&str, &Caller) -> PoolLook) {
    if entry["chain"].is_array() || !entry.is_object() {
        return;
    }
    if caller.explicit {
        entry["caller"] = caller.view();
    }
    if entry["spec"].is_null() {
        if caller.explicit && caller.known() {
            entry["warning"] = json!(format!(
                "no reviewer model is set, so the review skill runs its own default, which inspan cannot check \
                 against {}",
                caller.from
            ));
        }
        return;
    }
    if !entry["problem"].is_null() || !caller.known() {
        return;
    }
    let spec = entry["spec"].clone();
    let mut avoid = json!({});
    let warning = match spec["pool"].as_str() {
        Some(pool) => match pools(pool, caller) {
            PoolLook::Ready { unlike: false, .. } => Some(format!(
                "every member of pool {pool} that can run is like {}, so the review is not independent",
                caller.from
            )),
            PoolLook::Ready { unlike: true, verified: true } => {
                avoid = caller.hints();
                None
            }
            PoolLook::Ready { unlike: true, verified: false } => {
                avoid = caller.hints();
                Some(format!(
                    "no member of pool {pool} that can run is known to be unlike {}, so the review may not be \
                     independent",
                    caller.from
                ))
            }
            PoolLook::Inconclusive => Some(format!(
                "could not verify whether pool {pool} has a member unlike {}, so the review may not be independent",
                caller.from
            )),
            PoolLook::Unchecked | PoolLook::Missing | PoolLook::Unrunnable(_) => None,
        },
        None => {
            let side = Side {
                family: spec["model"].as_str().and_then(model_family).map(String::from),
                drivers: spec_drivers(&spec, caps.get()),
                unready: None,
            };
            match likeness(&side, caller) {
                Likeness::Same(why) => Some(format!(
                    "the only reviewer, {}, has the {why}, so the review is not independent",
                    spec_label(&spec)
                )),
                Likeness::Other if caller.families.is_empty() || side.family.is_none() => {
                    let shared: Vec<String> =
                        caller.drivers.iter().filter(|d| side.drivers.contains(d)).cloned().collect();
                    put_avoid(&mut avoid, "avoidDriver", "avoidDrivers", &shared, false);
                    None
                }
                Likeness::Unknown if caller.explicit => Some(format!(
                    "the only reviewer, {}, has a model family and driver that cannot be told apart from {}, so the \
                     review may not be independent",
                    spec_label(&spec),
                    caller.from
                )),
                _ => None,
            }
        }
    };
    let o = entry.as_object_mut().expect("a model entry is an object");
    for (k, v) in avoid.as_object().into_iter().flatten() {
        o.insert(k.clone(), v.clone());
    }
    if let Some(w) = warning {
        o.insert("warning".into(), json!(w));
    }
}

pub fn model_entry(m: &ModelSlot, caps: &Caps) -> Value {
    if let Some(chain) = &m.chain {
        return chain_entry(m, chain, caps);
    }
    let slot = format!("model.{}", m.role);
    let Some(spec) = &m.spec else {
        if m.role == REVIEWER_ROLE {
            return json!({"slot": slot, "source": m.source, "spec": Value::Null, "note": REVIEWER_DEFAULT_NOTE});
        }
        let mut out = json!({"slot": slot, "source": m.source, "spec": Value::Null, "note": Value::Null});
        match caps.get() {
            None => out["note"] = Value::String(format!("{}, so Claude is unconfirmed", caps.why())),
            Some(c) => {
                if model_offers_for_driver(c, DEFAULT_MODEL, Some(DEFAULT_PROVIDER)).is_empty() {
                    out["note"] = json!("T3 offers no Claude");
                } else {
                    match check_default_model(c) {
                        None => out["spec"] = Value::Object(default_model_spec()),
                        Some(problem) => out["problem"] = json!(problem),
                    }
                }
            }
        }
        return out;
    };
    let mut out = json!({"slot": slot, "source": m.source, "spec": spec});
    if spec.contains_key("pool") {
        out["note"] = json!(POOL_NOTE);
        return out;
    }
    if !spec.contains_key("model") {
        out["problem"] = json!("names no model");
        return out;
    }
    match caps.get() {
        None => out["note"] = json!(format!("unverified: {}", caps.why())),
        Some(c) => {
            let problem =
                if m.source == BUILTIN_TIER_SOURCE { check_model_for_driver(spec, c) } else { check_model(spec, c) };
            if let Some(p) = problem {
                out["problem"] = json!(p);
            }
        }
    }
    out
}

pub fn skill_text(e: &Value) -> String {
    if e.is_null() {
        return "none".into();
    }
    let reference = e["ref"].as_str().unwrap_or_default();
    if e["status"] == "missing" {
        let others = strings(&e["others"]);
        let alt = if others.is_empty() { String::new() } else { format!(" (installed: {})", others.join(", ")) };
        return format!("SKIP {reference}: no longer resolves{alt}");
    }
    let how = if e["invoke"] == "inline" {
        format!("inline: read {} and apply it", e["path"].as_str().unwrap_or_default())
    } else {
        "Skill tool".into()
    };
    let mut t = format!("{} ({how})", e["name"].as_str().unwrap_or_default());
    if e["status"] == "ambiguous" {
        t.push_str(&format!(" [also: {}]", strings(&e["others"]).join(", ")));
    }
    t
}

pub fn skill_how(e: &Value) -> String {
    if e["status"] == "missing" {
        return skill_text(e).replacen("SKIP ", "skip: ", 1);
    }
    if e["invoke"] == "inline" {
        format!("inline: read {} and apply it", e["path"].as_str().unwrap_or_default())
    } else {
        "Skill tool".into()
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

pub fn model_text(m: &Value) -> String {
    let s = &m["spec"];
    let mut t = if s.is_null() && (m["slot"] == "model.reviewer" || m["side"] == REVIEWER_ROLE) {
        "unset".to_string()
    } else if s.is_null() {
        "provider default".to_string()
    } else {
        spec_label(s)
    };
    if let Some(p) = m["problem"].as_str().filter(|p| !p.is_empty()) {
        t.push_str(&format!(" - PROBLEM: {p}"));
    } else if let Some(n) = m["note"].as_str().filter(|n| !n.is_empty()) {
        t.push_str(&format!(" ({n})"));
    }
    if let Some(chain) = m["chain"].as_array() {
        let list: Vec<String> =
            chain.iter().enumerate().map(|(i, c)| format!("[{i}] {}", spec_label(&c["spec"]))).collect();
        t.push_str(&format!("; chain {}", list.join(", ")));
        if let Some(r) = m["reason"].as_str().filter(|_| m["problem"].is_null()) {
            t.push_str(&format!("; {r}"));
        }
        if let Some(w) = m["warning"].as_str() {
            t.push_str(&format!(" - WARNING: {w}"));
        }
    }
    t
}

fn step_text(step: &Value) -> String {
    let id = step["id"].as_str().unwrap_or("?");
    let kind = step["kind"].as_str().unwrap_or("skill");
    let gate = step["gate"].as_str().unwrap_or("always");
    let scope = step["scope"].as_str().unwrap_or("pr");
    let watch = step["watch"].as_bool().unwrap_or(false);
    let paths = strings(&step["paths"]);
    let mut head = match kind {
        "builtin" => id.to_string(),
        "manual" => format!("{id} (manual)"),
        _ => format!("{id} via {}", skill_text(&step["skill"])),
    };
    let mut meta = Vec::new();
    if !(kind == "builtin" && gate == "always" && scope == "pr" && !watch && paths.is_empty()) {
        meta.push(format!("{gate}/{scope}"));
        if watch {
            meta.push("watch".into());
        }
        if !paths.is_empty() {
            meta.push(format!("paths: {}", paths.join(", ")));
        }
    }
    if !meta.is_empty() {
        head.push_str(&format!(" ({})", meta.join(", ")));
    }
    head
}

pub fn delivery_line(d: &Value) -> String {
    let src = d["source"].as_str().unwrap_or_default();
    if let Some(p) = d["problem"].as_str() {
        let mode = d["mode"].as_str().unwrap_or("tag-deploy");
        return format!("delivery: {mode} via ? - PROBLEM: {p} [{src}]");
    }
    let steps = d["steps"].as_array();
    let mut text = match steps {
        Some(list) if !list.is_empty() => list.iter().map(step_text).collect::<Vec<_>>().join(" -> "),
        _ => "none".into(),
    };
    let close_after = d["closeAfter"].as_str().unwrap_or(DEFAULT_CLOSE_AFTER);
    if close_after != DEFAULT_CLOSE_AFTER {
        text.push_str(&format!("; closeAfter {close_after}"));
    }
    let skipped: Vec<&str> = d["skipped"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str()).collect();
    if !skipped.is_empty() {
        text.push_str(&format!("; skipped: {}", skipped.join(", ")));
    }
    format!("delivery: {text} [{src}]")
}

pub fn slot_line(eff: &Value, slot: &str) -> Vec<String> {
    let src = |v: &Value| v["source"].as_str().unwrap_or_default().to_string();
    match slot {
        "review" => {
            let r = &eff["review"];
            let note = r["note"].as_str().map_or(String::new(), |n| format!(" ({n})"));
            let args = r["args"].as_str().map_or(String::new(), |a| format!(", args: {a}"));
            vec![format!("review: {}{args}{note} [{}]", skill_text(&r["skill"]), src(r))]
        }
        "passes" => {
            let p = &eff["passes"];
            let list: Vec<String> = p["skills"].as_array().into_iter().flatten().map(skill_text).collect();
            let text = if list.is_empty() { "none".into() } else { list.join("; ") };
            vec![format!("passes: {text} [{}]", src(p))]
        }
        "credentials" => {
            let c = &eff["credentials"];
            let list: Vec<String> = c["renewals"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| format!("/{}/ -> {}", x["match"].as_str().unwrap_or_default(), skill_text(&x["skill"])))
                .collect();
            let text = if list.is_empty() { "none".into() } else { list.join("; ") };
            vec![format!("credentials: {text} [{}]", src(c))]
        }
        "delivery" => vec![delivery_line(&eff["delivery"])],
        "models" => eff["models"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(role, m)| format!("model {role}: {} [{}]", model_text(m), src(m)))
            .collect(),
        _ => Vec::new(),
    }
}

pub fn report_lines(eff: &Value) -> Vec<String> {
    let config = eff["config"].as_str().unwrap_or("none (defaults)");
    let mut header = format!("repo: {}; config: {config}", eff["repo"].as_str().unwrap_or_default());
    if let Some(rc) = eff["repoConfig"].as_str() {
        header.push_str(&format!("; repo config: {rc}"));
    }
    if let Some(key) = eff["userRepo"].as_str() {
        header.push_str(&format!("; {USER_REPO_SOURCE}: {USER_REPOS_KEY}[{}]", Value::String(key.to_string())));
    }
    if let Some(key) = eff["userProject"].as_str() {
        header.push_str(&format!("; {USER_PROJECT_SOURCE}: {USER_PROJECTS_KEY}[{}]", Value::String(key.to_string())));
    }
    let mut lines = vec![header];
    lines.extend(active_line(eff));
    for slot in SLOTS {
        lines.extend(slot_line(eff, slot));
    }
    for p in eff["profiles"].as_array().into_iter().flatten() {
        lines.push(format!(
            "profile {}: sets {} [{}]",
            p["name"].as_str().unwrap_or_default(),
            p["summary"].as_str().unwrap_or_default(),
            p["source"].as_str().unwrap_or_default()
        ));
    }
    for r in eff["routes"].as_array().into_iter().flatten() {
        lines.push(format!(
            "route: {} -> {} [{}]",
            strings(&r["paths"]).join(", "),
            r["profile"].as_str().unwrap_or_default(),
            r["source"].as_str().unwrap_or_default()
        ));
    }
    lines.extend(eff["roles"].as_array().into_iter().flatten().map(role_line));
    lines
}

fn active_line(eff: &Value) -> Option<String> {
    let name = eff["profile"]["name"].as_str()?;
    let source = eff["profile"]["source"].as_str().unwrap_or_default();
    let matched = strings(&eff["profile"]["matchedPaths"]);
    let on = if matched.is_empty() { String::new() } else { format!(": {}", matched.join(", ")) };
    Some(format!("profile: {name} ({source}{on})"))
}

pub fn profile_lines(eff: &Value) -> Vec<String> {
    let mut lines: Vec<String> = active_line(eff).into_iter().collect();
    for slot in ["review", "passes", "models"] {
        lines.extend(slot_line(eff, slot).into_iter().map(|l| format!("  {l}")));
    }
    lines.extend(eff["roles"].as_array().into_iter().flatten().map(|r| format!("  {}", role_line(r))));
    lines
}

fn where_set(eff: &Value, source: &Value, at: String) -> String {
    match eff["userRepo"].as_str().filter(|_| source == USER_REPO_SOURCE) {
        Some(key) => format!("{at} in {USER_REPOS_KEY}[{}]", Value::String(key.to_string())),
        None => at,
    }
}

pub fn configured_skills(eff: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    if !eff["review"]["skill"].is_null() && eff["review"]["source"] != "default" {
        out.push((where_set(eff, &eff["review"]["source"], "review".to_string()), eff["review"]["skill"].clone()));
    }
    for (i, s) in eff["passes"]["skills"].as_array().into_iter().flatten().enumerate() {
        out.push((where_set(eff, &eff["passes"]["source"], format!("passes[{i}]")), s.clone()));
    }
    for x in eff["credentials"]["renewals"].as_array().into_iter().flatten() {
        let at = format!("credentials /{}/", x["match"].as_str().unwrap_or_default());
        out.push((where_set(eff, &eff["credentials"]["source"], at), x["skill"].clone()));
    }
    if let Some(steps) = eff["delivery"]["steps"].as_array() {
        for (i, step) in steps.iter().enumerate() {
            if step["skill"].is_object() {
                let label = match step["id"].as_str().filter(|id| !id.is_empty()) {
                    Some(id) => format!("delivery.{id}"),
                    None => format!("delivery.steps[{i}]"),
                };
                out.push((label, step["skill"].clone()));
            }
        }
    } else if truthy(&eff["delivery"]["skill"]) {
        out.push(("delivery".to_string(), eff["delivery"]["skill"].clone()));
    }
    for p in eff["profiles"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or_default();
        let sets = strings(&p["sets"]);
        if sets.iter().any(|s| s == "review.skill") && p["review"]["skill"].is_object() {
            out.push((format!("profiles.{name}.review"), p["review"]["skill"].clone()));
        }
        if sets.iter().any(|s| s == "passes") {
            for (i, s) in p["passes"]["skills"].as_array().into_iter().flatten().enumerate() {
                out.push((format!("profiles.{name}.passes[{i}]"), s.clone()));
            }
        }
    }
    out
}

pub fn profile_set_models(p: &Value) -> Vec<(String, &Value)> {
    let sets = strings(&p["sets"]);
    p["models"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(role, _)| sets.contains(&format!("models.{role}")))
        .map(|(role, m)| (role.clone(), m))
        .collect()
}

pub fn skill_problems(eff: &Value) -> (Vec<String>, Vec<String>) {
    let (mut problems, mut warnings) = (Vec::new(), Vec::new());
    for (at, e) in configured_skills(eff) {
        let reference = e["ref"].as_str().unwrap_or_default();
        if e["status"] == "missing" {
            let others = strings(&e["others"]);
            let alt = if others.is_empty() { String::new() } else { format!("; installed: {}", others.join(", ")) };
            problems.push(format!("{at}: skill {reference} no longer resolves{alt}"));
        } else if e["status"] == "ambiguous" {
            warnings.push(format!(
                "{at}: {reference} matches {} and {}; record the full name",
                e["name"].as_str().unwrap_or_default(),
                strings(&e["others"]).join(", ")
            ));
        }
    }
    (problems, warnings)
}

pub fn doctor(r: &Resolved, caps: &Caps) -> (Vec<String>, Vec<String>, Value) {
    let eff = r.all(caps);
    let (problems, warnings) = doctor_eff(r.problems(), &eff);
    (problems, warnings, eff)
}

pub fn chain_problems(at: &str, chain: &[Value]) -> Vec<String> {
    chain
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c["problem"].as_str().map(|p| format!("{at}[{i}] {}: {p}", spec_label(&c["spec"]))))
        .collect()
}

pub fn doctor_eff(mut problems: Vec<String>, eff: &Value) -> (Vec<String>, Vec<String>) {
    let (skill_problems, mut warnings) = skill_problems(eff);
    problems.extend(skill_problems);
    if let Some(p) = eff["delivery"]["problem"].as_str() {
        problems.push(format!("delivery: {p}"));
    }
    for (role, m) in eff["models"].as_object().into_iter().flatten() {
        if let Some(chain) = m["chain"].as_array() {
            problems.extend(chain_problems(&format!("model {role}"), chain));
        } else if let Some(p) = m["problem"].as_str() {
            problems.push(format!("model {role}: {p}"));
        } else if m["source"] != "default"
            && let Some(n) = m["note"].as_str().filter(|n| !n.is_empty())
            && m["spec"].get("pool").is_none()
        {
            warnings.push(format!("model {role}: {n}"));
        }
    }
    for p in eff["profiles"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or_default();
        for (role, m) in profile_set_models(p) {
            if let Some(chain) = m["chain"].as_array() {
                problems.extend(chain_problems(&format!("profile {name} model {role}"), chain));
            } else if let Some(problem) = m["problem"].as_str() {
                problems.push(format!("profile {name} model {role}: {problem}"));
            }
        }
    }
    for r in eff["roles"].as_array().into_iter().flatten().filter(|r| !through_side(r)) {
        if let Some(chain) = r["chain"].as_array() {
            problems.extend(chain_problems(&format!("role {}", r["role"].as_str().unwrap_or_default()), chain));
        }
        if let Some(p) = r["problem"].as_str().filter(|_| r["chain"].is_null() || r["chosen"].is_null()) {
            let line = format!(
                "role {} ({}): {p}",
                r["role"].as_str().unwrap_or_default(),
                r["via"].as_str().unwrap_or_default()
            );
            problems.push(line);
        }
    }
    if eff["review"]["skill"].is_null() && eff["review"]["source"] == "default" {
        warnings.push(format!("review: {}", eff["review"]["note"].as_str().unwrap_or_default()));
    }
    (problems, warnings)
}

pub fn renewal(r: &Resolved, output: &str) -> (Value, Vec<String>) {
    let mut warnings = Vec::new();
    for x in r.credentials["renewals"].as_array().into_iter().flatten() {
        let pattern = x["match"].as_str().unwrap_or_default();
        match search(pattern, output) {
            Ok(false) => {}
            Ok(true) => {
                let skill = &x["skill"];
                let skipped = skill["status"] == "missing";
                let mut hit = json!({"match": pattern, "skill": skill, "how": skill_how(skill), "skipped": skipped});
                if skipped {
                    hit["reason"] = json!(format!(
                        "the renewal skill {} no longer resolves, so carry on as if no renewal were configured",
                        skill["ref"].as_str().unwrap_or_default()
                    ));
                }
                return (hit, warnings);
            }
            Err(e) => warnings.push(format!("credentials /{pattern}/: inspan cannot compile it ({e}); skipped")),
        }
    }
    (Value::Null, warnings)
}

fn stamp_bytes(h: &mut Sha256, p: &Path, read: &std::result::Result<Option<Vec<u8>>, String>) {
    h.update(text(p).as_bytes());
    match read {
        Ok(Some(raw)) => {
            h.update(b"|");
            h.update(Sha256::digest(raw));
            h.update(b"\n");
        }
        Ok(None) => h.update(b"|missing\n"),
        Err(e) => {
            h.update(b"|err:");
            h.update(e.as_bytes());
            h.update(b"\n");
        }
    }
}

pub fn read_optional_bytes(p: &Path) -> std::result::Result<Option<Vec<u8>>, String> {
    read_optional(p)
}

fn open_regular(p: &Path) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    {
        if !std::fs::metadata(p)?.is_file() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
        }
    }
    let file = opts.open(p)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    Ok((file, meta))
}

fn read_optional(p: &Path) -> std::result::Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let (mut file, _) = match open_regular(p) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", p.display())),
    };
    let mut raw = Vec::new();
    match file.read_to_end(&mut raw) {
        Ok(_) => Ok(Some(raw)),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

fn stamp_root(h: &mut Sha256, r: &SearchRoot) {
    h.update(r.label.as_bytes());
    h.update(b"|");
    h.update(r.namespace.as_deref().unwrap_or_default().as_bytes());
    h.update(if r.inline { "|inline|" } else { "|skill|" }.as_bytes());
    stamp(h, &r.dir);
}

fn stamp(h: &mut Sha256, p: &Path) {
    h.update(text(p).as_bytes());
    h.update(text(&realpath(p)).as_bytes());
    match std::fs::metadata(p) {
        Ok(m) => {
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            h.update(format!("|{}|{}|{:?}\n", m.is_dir(), m.len(), mtime).as_bytes());
        }
        Err(_) => h.update(b"|missing\n"),
    }
}

fn open_skill_file(p: &Path) -> Option<(std::fs::File, std::fs::Metadata)> {
    open_regular(p).ok()
}

fn read_skill_prefix(file: std::fs::File, meta: &std::fs::Metadata) -> Option<Vec<u8>> {
    use std::io::Read;
    let cap = meta.len().min(SKILL_PREFIX_BYTES as u64) as usize;
    let mut raw = Vec::with_capacity(cap);
    file.take(SKILL_PREFIX_BYTES as u64).read_to_end(&mut raw).ok()?;
    Some(raw)
}

fn read_skill_file(p: &Path) -> Option<(std::fs::Metadata, Vec<u8>)> {
    let (file, meta) = open_skill_file(p)?;
    let raw = read_skill_prefix(file, &meta)?;
    Some((meta, raw))
}

fn descriptor_matches_path(meta: &std::fs::Metadata, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).is_ok_and(|other| other.dev() == meta.dev() && other.ino() == meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = (meta, path);
        true
    }
}

const MAX_SKILL_OPEN_RETRIES: usize = 3;

pub struct Snapshot {
    pub fingerprint: String,
    root: PathBuf,
    listed: Vec<String>,
    config_path: PathBuf,
    config_exists: bool,
    config_raw: std::result::Result<Option<Vec<u8>>, String>,
    agents_md_raw: std::result::Result<Option<Vec<u8>>, String>,
    repo_config_path: PathBuf,
    repo_config_exists: bool,
    repo_config_raw: std::result::Result<Option<Vec<u8>>, String>,
    repo_key: Option<String>,
    project_key: Option<String>,
    skills: Vec<Skill>,
}

impl Snapshot {
    pub fn capture(folders: &Folders, root: &Path, listed: &[String]) -> Snapshot {
        Snapshot::capture_with(folders, root, listed, None)
    }

    pub fn capture_before(
        folders: &Folders,
        root: &Path,
        listed: &[String],
        deadline: Option<Instant>,
    ) -> std::result::Result<Snapshot, ScanTimedOut> {
        Snapshot::capture_with_before(folders, root, listed, None, deadline)
    }

    pub fn capture_with(
        folders: &Folders,
        root: &Path,
        listed: &[String],
        enabled_override: Option<&Enabled>,
    ) -> Snapshot {
        Snapshot::capture_with_before(folders, root, listed, enabled_override, None)
            .expect("scan without deadline cannot time out")
    }

    pub fn capture_with_before(
        folders: &Folders,
        root: &Path,
        listed: &[String],
        enabled_override: Option<&Enabled>,
        deadline: Option<Instant>,
    ) -> std::result::Result<Snapshot, ScanTimedOut> {
        check_deadline(deadline, &mut Instant::now)?;
        let config_path = folders.user_config();
        let config_raw = read_optional(&config_path);
        Snapshot::capture_inner(
            folders,
            root,
            listed,
            enabled_override,
            config_path,
            config_raw,
            None,
            deadline,
            Instant::now,
            open_skill_file,
            |_p, file, meta| read_skill_prefix(file, meta),
        )
    }

    #[cfg(test)]
    pub(crate) fn capture_before_with_hooks<C, R>(
        folders: &Folders,
        root: &Path,
        listed: &[String],
        deadline: Option<Instant>,
        now: C,
        read_prefix: R,
    ) -> std::result::Result<Snapshot, ScanTimedOut>
    where
        C: FnMut() -> Instant,
        R: FnMut(&Path, std::fs::File, &std::fs::Metadata) -> Option<Vec<u8>>,
    {
        let mut now = now;
        check_deadline(deadline, &mut now)?;
        let config_path = folders.user_config();
        let config_raw = read_optional(&config_path);
        Snapshot::capture_inner(
            folders,
            root,
            listed,
            None,
            config_path,
            config_raw,
            None,
            deadline,
            now,
            open_skill_file,
            read_prefix,
        )
    }

    pub fn capture_with_user_config(
        folders: &Folders,
        root: &Path,
        listed: &[String],
        config_path: PathBuf,
        config_raw: std::result::Result<Option<Vec<u8>>, String>,
        origin: Option<String>,
    ) -> Snapshot {
        Snapshot::capture_inner(
            folders,
            root,
            listed,
            None,
            config_path,
            config_raw,
            Some(origin),
            None,
            Instant::now,
            open_skill_file,
            |_p, file, meta| read_skill_prefix(file, meta),
        )
        .expect("scan without deadline cannot time out")
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_inner<C, O, R>(
        folders: &Folders,
        root: &Path,
        listed: &[String],
        enabled_override: Option<&Enabled>,
        config_path: PathBuf,
        config_raw: std::result::Result<Option<Vec<u8>>, String>,
        precomputed_origin: Option<Option<String>>,
        deadline: Option<Instant>,
        mut now: C,
        mut open_skill: O,
        mut read_prefix: R,
    ) -> std::result::Result<Snapshot, ScanTimedOut>
    where
        C: FnMut() -> Instant,
        O: FnMut(&Path) -> Option<(std::fs::File, std::fs::Metadata)>,
        R: FnMut(&Path, std::fs::File, &std::fs::Metadata) -> Option<Vec<u8>>,
    {
        check_deadline(deadline, &mut now)?;
        let mut h = Sha256::new();
        h.update(env!("CARGO_PKG_VERSION").as_bytes());
        h.update(b"|slots-schema:10\n");
        for s in listed {
            h.update(s.as_bytes());
            h.update(b",");
        }
        let config_exists = !matches!(config_raw, Ok(None));
        stamp_bytes(&mut h, &config_path, &config_raw);
        let repo_key = match &config_raw {
            Ok(Some(raw)) if parse_user_config(&config_path, raw).is_ok_and(|u| has_user_repos(&u)) => {
                match precomputed_origin {
                    Some(origin) => origin,
                    None => origin_repo(root),
                }
            }
            _ => None,
        };
        h.update(format!("user-repo:{}\n", repo_key.as_deref().unwrap_or("-")).as_bytes());

        check_deadline(deadline, &mut now)?;
        let agents_path = root.join("AGENTS.md");
        let agents_md_raw = read_optional(&agents_path);
        stamp_bytes(&mut h, &agents_path, &agents_md_raw);

        check_deadline(deadline, &mut now)?;
        let repo_config_path = repo_config_path(root);
        let repo_config_raw = read_optional(&repo_config_path);
        let repo_config_exists = !matches!(repo_config_raw, Ok(None));
        stamp_bytes(&mut h, &repo_config_path, &repo_config_raw);

        check_deadline(deadline, &mut now)?;
        let installed_path = folders.claude.join("plugins").join("installed_plugins.json");
        let installed_raw = read_optional(&installed_path);
        stamp_bytes(&mut h, &installed_path, &installed_raw);

        let settings_paths = [
            folders.claude.join("settings.json"),
            root.join(".claude").join("settings.json"),
            root.join(".claude").join("settings.local.json"),
        ];
        let mut settings_bufs = Vec::with_capacity(settings_paths.len());
        for p in &settings_paths {
            check_deadline(deadline, &mut now)?;
            let r = read_optional(p);
            stamp_bytes(&mut h, p, &r);
            settings_bufs.push(r.ok().flatten());
        }
        check_deadline(deadline, &mut now)?;
        let manifest_path = folders.manifest();
        let manifest_raw = read_optional(&manifest_path);
        stamp_bytes(&mut h, &manifest_path, &manifest_raw);

        let owned_enabled;
        let enabled = match enabled_override {
            Some(e) => e,
            None => {
                let refs: Vec<Option<&[u8]>> = settings_bufs.iter().map(|b| b.as_deref()).collect();
                owned_enabled = Enabled::from_raw_files(&refs);
                &owned_enabled
            }
        };
        let installed_bytes = installed_raw.as_ref().ok().and_then(|o| o.as_deref());
        let roots = search_roots_with(folders, root, enabled, installed_bytes, deadline, &mut now)?;

        let mut seen = HashSet::new();
        let mut skills = Vec::new();
        for r in &roots {
            check_deadline(deadline, &mut now)?;
            stamp_root(&mut h, r);
            for n in sorted_names_before(&r.dir, deadline, &mut now)? {
                check_deadline(deadline, &mut now)?;
                let path = r.dir.join(&n).join("SKILL.md");
                let mut opened = None;
                for _ in 0..MAX_SKILL_OPEN_RETRIES {
                    check_deadline(deadline, &mut now)?;
                    let Some((file, m)) = open_skill(&path) else {
                        opened = None;
                        break;
                    };
                    let real = realpath(&path);
                    if descriptor_matches_path(&m, &real) {
                        opened = Some((file, m, real));
                        break;
                    }
                }
                let Some((file, m, real)) = opened else {
                    let real = realpath(&path);
                    h.update(text(&path).as_bytes());
                    h.update(text(&real).as_bytes());
                    h.update(b"|missing\n");
                    continue;
                };
                h.update(text(&path).as_bytes());
                h.update(text(&real).as_bytes());
                let Some(raw) = read_prefix(&path, file, &m) else {
                    h.update(b"|missing\n");
                    continue;
                };
                let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                h.update(format!("|{}|{}|{:?}|", m.is_dir(), m.len(), mtime).as_bytes());
                h.update(Sha256::digest(&raw));
                h.update(b"\n");
                let meta = frontmatter_from_bytes(&raw);
                let bare = meta.get("name").filter(|x| !x.is_empty()).cloned().unwrap_or_else(|| n.clone());
                let name = match &r.namespace {
                    Some(ns) => format!("{ns}:{bare}"),
                    None => bare.clone(),
                };
                if seen.insert((real, name.clone())) {
                    skills.push(Skill {
                        name,
                        bare,
                        dir: Some(n),
                        path: Some(text(&path)),
                        inline: r.inline || is_inline(&meta),
                        at: r.label.clone(),
                    });
                }
            }
        }
        check_deadline(deadline, &mut now)?;
        let fingerprint = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Ok(Snapshot {
            fingerprint,
            root: root.to_path_buf(),
            listed: listed.to_vec(),
            config_path,
            config_exists,
            config_raw,
            agents_md_raw,
            repo_config_path,
            repo_config_exists,
            repo_config_raw,
            repo_key,
            project_key: None,
            skills,
        })
    }

    fn user_only(
        config_path: PathBuf,
        config_raw: std::result::Result<Option<Vec<u8>>, String>,
        skills: Vec<Skill>,
    ) -> Snapshot {
        let config_exists = !matches!(config_raw, Ok(None));
        Snapshot {
            fingerprint: String::new(),
            root: PathBuf::new(),
            listed: Vec::new(),
            config_path,
            config_exists,
            config_raw,
            agents_md_raw: Ok(None),
            repo_config_path: PathBuf::from(REPO_CONFIG_FILE),
            repo_config_exists: false,
            repo_config_raw: Ok(None),
            repo_key: None,
            project_key: None,
            skills,
        }
    }

    pub fn for_project(mut self, project: Option<&str>) -> Snapshot {
        let Some(project) = project.filter(|p| !p.is_empty()) else { return self };
        let named = match &self.config_raw {
            Ok(Some(raw)) => parse_user_config(&self.config_path, raw).is_ok_and(|u| has_user_projects(&u)),
            _ => false,
        };
        if !named {
            return self;
        }
        let mut h = Sha256::new();
        h.update(self.fingerprint.as_bytes());
        h.update(format!("|user-project:{project}\n").as_bytes());
        self.fingerprint = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        self.project_key = Some(project.to_string());
        self
    }

    pub fn build(&self) -> Resolved {
        Resolved::build_from_snapshot(self)
    }
}

pub fn fingerprint(i: &Inputs) -> String {
    Snapshot::capture_with(i.folders, i.root, i.listed, Some(i.enabled)).fingerprint
}

pub fn git_root(start: &Path) -> PathBuf {
    let start = std::path::absolute(start).unwrap_or_else(|_| start.to_path_buf());
    let out = crate::platform::git()
        .arg("-C")
        .arg(&start)
        .args(["rev-parse", "--show-toplevel"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let out = String::from_utf8_lossy(&o.stdout);
            let line = out.strip_suffix('\n').unwrap_or(&out);
            let s = if cfg!(windows) { line.strip_suffix('\r').unwrap_or(line) } else { line }.to_string();
            if s.is_empty() { start } else { PathBuf::from(s) }
        }
        _ => start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_repr_matches_for_the_shapes_messages_use() {
        assert_eq!(py_repr(&json!("ship")), "'ship'");
        assert_eq!(py_repr(&json!("it's")), "\"it's\"");
        assert_eq!(py_repr(&json!(["a", "b"])), "['a', 'b']");
        assert_eq!(py_repr(&json!(null)), "None");
        assert_eq!(py_repr(&json!(2)), "2");
    }

    #[test]
    fn skill_refs_follow_the_python_pattern() {
        for ok in ["pr", "cbrip:sol-loop", "a/b:c.d", "x_y-z"] {
            assert!(skill_ref_ok(ok), "{ok}");
        }
        for bad in ["", "a b", "a:b:c", ":x", "x:", "a/b"] {
            assert!(!skill_ref_ok(bad), "{bad}");
        }
    }

    #[test]
    fn the_block_reads_every_slot() {
        let (cfg, problems) = parse_agent_workflow(
            "# R\n\n## Agent workflow\n\n- Review: none\n- Passes: `a`, `b`\n\
             - Credential renewal: `X|Y` -> `renew`; 401 → gh-login\n- Delivery: tag-deploy (see below)\n\
             - Deploy skill: `deploy` (`content/v*`)\n- Ticket model: pool `opus`\n\
             - Worker model: claude-opus-5-5, max effort\n\n## Other\n\n- Review: ignored\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            Value::Object(cfg),
            json!({"review": null, "passes": ["a", "b"],
                   "credentials": [{"match": "X|Y", "skill": "renew"}, {"match": "401", "skill": "gh-login"}],
                   "delivery": {"mode": "tag-deploy", "skill": "deploy"},
                   "models": {"ticket": {"pool": "opus"}, "worker": {"model": "claude-opus-5-5", "effort": "max"}}})
        );
    }

    #[test]
    fn python_only_regex_syntax_compiles() {
        assert!(search(r"(?<=token )expired", "token expired").unwrap());
        assert!(search(r"(a)\1", "aa").unwrap());
        assert!(compile("(").is_err());
        assert!(search("(?a)^token expired$", "token expired").unwrap());
        assert!(search("(?ai)^TOKEN", "token").unwrap());
        assert!(search("(?a:x)y", "xy").unwrap());
        assert!(search("[(?a)X]", "a").unwrap());
        assert!(search("[(?a)X]", "(").unwrap());
        assert!(search("[(?a)X]", "X").unwrap());
        assert!(!search("(?a)^\\w+$", "café").unwrap());
        assert!(search("(?a)^\\w+$", "cafe_1").unwrap());
        assert!(search("(?a)\\W", "é").unwrap());
        assert!(!search("(?a)\\d", "\u{0662}").unwrap());
        assert!(search("(?a)\\D", "\u{0662}").unwrap());
        assert!(!search("(?a)\\s", "\u{00a0}").unwrap());
        assert!(search("(?a)\\S", "\u{00a0}").unwrap());
        assert!(search("(?a)\\ba", "éa").unwrap());
        assert!(!search("(?a)\\Ba", "éa").unwrap());
        assert!(!search("(?ai)k", "\u{212a}").unwrap());
        assert!(!search("(?ai)é", "É").unwrap());
        assert!(!search("(?a)[\\w]", "é").unwrap());
        assert!(search("(?a)[\\W]", "é").unwrap());
        assert!(search(r"\\(?a:\w)", r"\a").unwrap());
        assert!(!search(r"\\(?a:\w)", r"\é").unwrap());
        assert!(search("(?x) # (?a)\n\\w", "é").unwrap());
        assert!(search("(?a)\\w(?u:\\w)", "aé").unwrap());
        assert!(!search("(?a)\\w(?u:\\w)", "éa").unwrap());
        assert!(compile("(?au)x").is_err());
        assert!(compile("(?-a:x)").is_err());
    }

    #[test]
    fn a_roots_inline_rule_is_part_of_the_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let root = |inline| SearchRoot {
            label: "~/.gemini/config/skills".into(),
            namespace: None,
            dir: dir.path().to_path_buf(),
            inline,
        };
        let digest = |r: &SearchRoot| {
            let mut h = Sha256::new();
            stamp_root(&mut h, r);
            h.finalize()
        };
        assert_ne!(digest(&root(true)), digest(&root(false)));
    }

    #[test]
    fn a_project_key_joins_the_fingerprint_only_when_the_config_has_projects() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let folders = Folders::under(&dir.path().join("home"), None);
        let config = folders.user_config();
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let worker = json!({"worker": {"model": "claude-haiku-5-5"}});
        std::fs::write(&config, json!({"models": worker}).to_string()).unwrap();
        let plain = Snapshot::capture(&folders, &repo, &[]);
        let fp = plain.fingerprint.clone();
        let scoped = plain.for_project(Some("proj:a"));
        assert_eq!(scoped.fingerprint, fp, "no projects map, nothing to key on");
        assert!(scoped.build().user_project.is_none());

        std::fs::write(&config, json!({"projects": {"proj:a": {"models": worker}}}).to_string()).unwrap();
        let fp = Snapshot::capture(&folders, &repo, &[]).fingerprint;
        let a = Snapshot::capture(&folders, &repo, &[]).for_project(Some("proj:a"));
        let b = Snapshot::capture(&folders, &repo, &[]).for_project(Some("proj:b"));
        assert!(a.fingerprint != fp && b.fingerprint != fp && a.fingerprint != b.fingerprint);
        let (ra, rb) = (a.build(), b.build());
        assert_eq!(ra.user_project.as_deref(), Some("proj:a"));
        assert_eq!(ra.models[1].source, USER_PROJECT_SOURCE);
        assert_eq!(ra.beneath.as_ref().map(|r| r.models[1].source.as_str()), Some("default"));
        assert!(rb.user_project.is_none() && rb.beneath.is_none());
        assert_eq!(rb.models[1].source, "default");
    }

    #[test]
    fn snapshot_resolves_the_exact_bytes_it_fingerprinted() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let skill_dir = home.join(".claude/skills/pr");
        std::fs::create_dir_all(&skill_dir).unwrap();
        let md = skill_dir.join("SKILL.md");
        std::fs::write(&md, "---\nname: pr\ndescription: test\n---\n\nBody.\n").unwrap();
        let folders = Folders::under(&home, None);
        std::fs::create_dir_all(folders.config.parent().unwrap()).unwrap();
        std::fs::write(&folders.config, json!({"passes": ["pr"]}).to_string()).unwrap();

        let snap = Snapshot::capture(&folders, &repo, &[]);
        // Mutate on disk AFTER capture; building from the snapshot must still reflect captured bytes.
        std::fs::write(&md, "---\nname: pr\ndisable-model-invocation: true\n---\n\nBody.\n").unwrap();
        let resolved = snap.build();
        assert_eq!(resolved.passes["skills"][0]["invoke"], "skill");

        let next = Snapshot::capture(&folders, &repo, &[]);
        assert_ne!(snap.fingerprint, next.fingerprint);
        assert_eq!(next.build().passes["skills"][0]["invoke"], "inline");
    }

    #[test]
    fn read_skill_file_caps_reads_at_skill_prefix_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("SKILL.md");
        let header = "---\nname: giant\ndisable-model-invocation: true\n---\n\n";
        let mut content = header.as_bytes().to_vec();
        content.resize(SKILL_PREFIX_BYTES + 64 * 1024, b'x');
        std::fs::write(&md, &content).unwrap();

        let (meta, raw) = read_skill_file(&md).expect("readable regular file");
        assert_eq!(meta.len(), content.len() as u64);
        assert_eq!(raw.len(), SKILL_PREFIX_BYTES);
        assert_eq!(&raw[..header.len()], header.as_bytes());
        let parsed = frontmatter_from_bytes(&raw);
        assert_eq!(parsed.get("name").map(String::as_str), Some("giant"));
        assert!(is_inline(&parsed));
    }

    #[test]
    fn frontmatter_prefix_cap_handles_multibyte_utf8_up_to_char_limit() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("SKILL.md");
        // 3000 3-byte UTF-8 chars = 9000 bytes (> 8192 bytes) but well within FRONTMATTER_MAX_CHARS (8192 chars).
        let desc = "中".repeat(3000);
        let front = format!("---\nname: unicode-skill\ndescription: {desc}\ndisable-model-invocation: true\n---\n\n");
        assert!(front.len() > FRONTMATTER_MAX_CHARS);
        assert!(front.chars().count() < FRONTMATTER_MAX_CHARS);
        let mut content = front.into_bytes();
        content.resize(SKILL_PREFIX_BYTES + 32 * 1024, b'y');
        std::fs::write(&md, &content).unwrap();

        let (_, raw) = read_skill_file(&md).expect("readable skill");
        assert_eq!(raw.len(), SKILL_PREFIX_BYTES);
        let parsed = frontmatter_from_bytes(&raw);
        assert_eq!(parsed.get("name").map(String::as_str), Some("unicode-skill"));
        assert!(is_inline(&parsed));
    }

    #[test]
    fn snapshot_fingerprint_uses_metadata_and_capped_prefix_only() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let skill_dir = home.join(".claude/skills/big");
        std::fs::create_dir_all(&skill_dir).unwrap();
        let md = skill_dir.join("SKILL.md");
        let prefix = "---\nname: big\ndescription: test\n---\n\n";
        let mut body_a = prefix.as_bytes().to_vec();
        body_a.resize(SKILL_PREFIX_BYTES + 32 * 1024, b'a');
        std::fs::write(&md, &body_a).unwrap();
        let mtime = std::fs::metadata(&md).unwrap().modified().unwrap();
        let folders = Folders::under(&home, None);
        std::fs::create_dir_all(folders.config.parent().unwrap()).unwrap();
        std::fs::write(&folders.config, json!({"passes": ["big"]}).to_string()).unwrap();

        let snap1 = Snapshot::capture(&folders, &repo, &[]);

        // Change bytes strictly past SKILL_PREFIX_BYTES while preserving length and mtime.
        let mut body_b = body_a.clone();
        for b in &mut body_b[SKILL_PREFIX_BYTES..] {
            *b = b'b';
        }
        std::fs::write(&md, &body_b).unwrap();
        std::fs::File::options().write(true).open(&md).unwrap().set_modified(mtime).unwrap();
        let snap2 = Snapshot::capture(&folders, &repo, &[]);
        assert_eq!(snap1.fingerprint, snap2.fingerprint, "bytes past prefix with unchanged metadata are not read");

        // Change a byte inside SKILL_PREFIX_BYTES while preserving length and mtime.
        let mut body_c = body_a.clone();
        body_c[SKILL_PREFIX_BYTES - 1] = b'z';
        std::fs::write(&md, &body_c).unwrap();
        std::fs::File::options().write(true).open(&md).unwrap().set_modified(mtime).unwrap();
        let snap3 = Snapshot::capture(&folders, &repo, &[]);
        assert_ne!(snap1.fingerprint, snap3.fingerprint, "prefix byte change must invalidate fingerprint");

        // Growing the file past SKILL_PREFIX_BYTES changes metadata length and invalidates fingerprint.
        let mut body_d = body_a;
        body_d.extend_from_slice(b"more");
        std::fs::write(&md, &body_d).unwrap();
        let snap4 = Snapshot::capture(&folders, &repo, &[]);
        assert_ne!(snap1.fingerprint, snap4.fingerprint, "file size change must invalidate fingerprint");
    }

    #[test]
    fn snapshot_capture_stops_between_files_once_deadline_passes() {
        use std::cell::Cell;
        use std::rc::Rc;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for name in ["a", "b", "c", "d", "e"] {
            let d = home.join(".claude/skills").join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("SKILL.md"), format!("---\nname: {name}\n---\n\nBody.\n")).unwrap();
        }
        let folders = Folders::under(&home, None);
        let config_path = folders.user_config();
        let config_raw = read_optional(&config_path);
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_secs(10);

        // Already-expired deadline stops before reading any skill file.
        let clock = Rc::new(Cell::new(deadline));
        let mut visited = Vec::new();
        let err = Snapshot::capture_inner(
            &folders,
            &repo,
            &[],
            None,
            config_path.clone(),
            config_raw.clone(),
            None,
            Some(deadline),
            || clock.get(),
            open_skill_file,
            |p, file, meta| {
                visited.push(p.to_path_buf());
                read_skill_prefix(file, meta)
            },
        );
        assert_eq!(err.err(), Some(ScanTimedOut));
        assert!(visited.is_empty(), "expired deadline should read zero files, got {visited:?}");

        // Advancing the injected clock on the second visit stops deterministically before the third file.
        let clock = Rc::new(Cell::new(t0));
        let clock_for_read = clock.clone();
        let mut visited = Vec::new();
        let err = Snapshot::capture_inner(
            &folders,
            &repo,
            &[],
            None,
            config_path.clone(),
            config_raw.clone(),
            None,
            Some(deadline),
            || clock.get(),
            open_skill_file,
            |p, file, meta| {
                visited.push(p.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned());
                if visited.len() == 2 {
                    clock_for_read.set(deadline);
                }
                read_skill_prefix(file, meta)
            },
        );
        assert_eq!(err.err(), Some(ScanTimedOut));
        assert_eq!(visited, vec!["a", "b"], "scan should stop between files once deadline passes");

        // Unexpired deadline scans every skill in order.
        let clock = Rc::new(Cell::new(t0));
        let mut visited = Vec::new();
        let snap = Snapshot::capture_inner(
            &folders,
            &repo,
            &[],
            None,
            config_path,
            config_raw,
            None,
            Some(deadline),
            || clock.get(),
            open_skill_file,
            |p, file, meta| {
                visited.push(p.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned());
                read_skill_prefix(file, meta)
            },
        )
        .expect("unexpired deadline succeeds");
        assert_eq!(visited, vec!["a", "b", "c", "d", "e"]);
        assert_eq!(snap.skills.len(), 5);
    }

    #[test]
    fn discovery_checks_deadline_during_directory_and_plugin_walks() {
        use std::cell::Cell;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        for name in ["a", "b", "c", "d"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_secs(1);

        // Expires after 2 directory entries in sorted_names_before.
        let ticks = Cell::new(0usize);
        let mut now = || {
            let n = ticks.get();
            ticks.set(n + 1);
            if n >= 2 { deadline } else { t0 }
        };
        assert_eq!(sorted_names_before(&root, Some(deadline), &mut now), Err(ScanTimedOut));

        // Expires during installed_plugin_roots_from_bytes_before record iteration.
        let installed = json!({
            "version": 2,
            "plugins": {
                "p1@acme": [{"scope": "user", "installPath": dir.path().join("p1")}],
                "p2@acme": [{"scope": "user", "installPath": dir.path().join("p2")}]
            }
        })
        .to_string();
        let ticks = Cell::new(0usize);
        let mut now = || {
            let n = ticks.get();
            ticks.set(n + 1);
            if n >= 3 { deadline } else { t0 }
        };
        assert_eq!(
            installed_plugin_roots_from_bytes_before(installed.as_bytes(), dir.path(), Some(deadline), &mut now),
            Err(ScanTimedOut)
        );
    }

    #[cfg(unix)]
    #[test]
    fn post_open_symlink_swap_retries_and_preserves_matching_descriptor_and_unchanged_alias() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();

        let target_a = dir.path().join("target-a");
        let target_b = dir.path().join("target-b");
        std::fs::create_dir_all(&target_a).unwrap();
        std::fs::create_dir_all(&target_b).unwrap();
        std::fs::write(target_a.join("SKILL.md"), "---\nname: shared\n---\n\nA.\n").unwrap();
        std::fs::write(target_b.join("SKILL.md"), "---\nname: shared\ndisable-model-invocation: true\n---\n\nB.\n")
            .unwrap();

        let alpha_dir = home.join(".claude/skills/alpha");
        let beta_dir = home.join(".agents/skills/beta");
        std::fs::create_dir_all(&alpha_dir).unwrap();
        std::fs::create_dir_all(&beta_dir).unwrap();
        let alpha_link = alpha_dir.join("SKILL.md");
        let beta_link = beta_dir.join("SKILL.md");
        symlink(target_a.join("SKILL.md"), &alpha_link).unwrap();
        symlink(target_a.join("SKILL.md"), &beta_link).unwrap();

        let folders = Folders::under(&home, None);
        let config_path = folders.user_config();
        let config_raw = read_optional(&config_path);
        let mut swapped = false;
        let mut alpha_opens = 0usize;
        let snap = Snapshot::capture_inner(
            &folders,
            &repo,
            &[],
            None,
            config_path,
            config_raw,
            None,
            None,
            Instant::now,
            |p| {
                // Open target_a first, then swap alpha_link to target_b BEFORE realpath runs.
                let opened = open_skill_file(p);
                if p == alpha_link {
                    alpha_opens += 1;
                    if !swapped {
                        swapped = true;
                        let tmp = alpha_dir.join("SKILL.md.next");
                        symlink(target_b.join("SKILL.md"), &tmp).unwrap();
                        std::fs::rename(&tmp, &alpha_link).unwrap();
                    }
                }
                opened
            },
            |_p, file, meta| read_skill_prefix(file, meta),
        )
        .expect("capture succeeds");

        assert_eq!(alpha_opens, 2, "mismatched descriptor vs realpath must trigger a retry");
        assert_eq!(snap.skills.len(), 2, "both swapped alpha and unchanged beta must remain distinct");
        let resolver = Resolver::from_disk(snap.skills.clone(), &[]);
        assert_eq!(resolver.resolve("alpha")["status"], "ok");
        assert_eq!(resolver.resolve("beta")["status"], "ok");
        for s in &snap.skills {
            let meta = frontmatter(Path::new(s.path.as_deref().unwrap()));
            assert_eq!(meta.get("name").map(String::as_str), Some(s.name.as_str()));
            assert_eq!(is_inline(&meta), s.inline);
        }
    }

    #[cfg(unix)]
    #[test]
    fn hardlinked_skill_directories_stay_distinct_and_read_fresh_prefixes() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();

        let alpha = home.join(".claude/skills/alpha");
        let beta = home.join(".claude/skills/beta");
        std::fs::create_dir_all(&alpha).unwrap();
        std::fs::create_dir_all(&beta).unwrap();
        let alpha_md = alpha.join("SKILL.md");
        let beta_md = beta.join("SKILL.md");
        std::fs::write(&alpha_md, "---\nname: shared\n---\n\nBody.\n").unwrap();
        std::fs::hard_link(&alpha_md, &beta_md).unwrap();

        let folders = Folders::under(&home, None);
        let snap = Snapshot::capture(&folders, &repo, &[]);
        assert_eq!(snap.skills.len(), 2, "distinct canonical directory aliases must both remain resolvable");
        let resolver = Resolver::from_disk(snap.skills, &[]);
        assert_eq!(resolver.resolve("alpha")["status"], "ok");
        assert_eq!(resolver.resolve("beta")["status"], "ok");
    }

    #[cfg(unix)]
    #[test]
    fn open_skill_file_reads_symlink_aliases_directly() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real-skill.md");
        let link = dir.path().join("SKILL.md");
        std::fs::write(&target, "---\nname: linked\n---\n\nBody.\n").unwrap();
        symlink(&target, &link).unwrap();
        let (file, meta) = open_skill_file(&link).expect("symlink alias must open without ELOOP");
        let raw = read_skill_prefix(file, &meta).expect("prefix readable");
        assert_eq!(frontmatter_from_bytes(&raw).get("name").map(String::as_str), Some("linked"));
    }

    #[cfg(unix)]
    #[test]
    fn read_skill_file_skips_directories_and_fifos_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let as_dir = dir.path().join("dir-skill");
        std::fs::create_dir_all(&as_dir).unwrap();
        assert!(read_skill_file(&as_dir).is_none());

        let fifo = dir.path().join("SKILL.md");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success());
        if made {
            assert!(read_skill_file(&fifo).is_none(), "FIFO must be skipped without blocking on open");
        }
    }

    #[cfg(unix)]
    #[test]
    fn git_root_preserves_trailing_space_in_worktree_path() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo ");
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        let ok = crate::platform::git().arg("init").arg("-q").arg(&repo).status().is_ok_and(|s| s.success());
        if !ok {
            return;
        }
        assert_eq!(realpath(&git_root(&repo.join("sub"))), realpath(&repo));
    }

    #[cfg(unix)]
    #[test]
    fn git_root_ignores_an_inherited_git_dir() {
        let dir = tempfile::tempdir().unwrap();
        let decoy = dir.path().join("decoy");
        if !crate::platform::git().args(["init", "-q"]).arg(&decoy).status().is_ok_and(|s| s.success()) {
            return;
        }
        let config = decoy.join(".git").join("config");
        let before = std::fs::read(&config).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "slots::tests::git_root_preserves_trailing_space_in_worktree_path", "--test-threads=1"])
            .env("GIT_DIR", decoy.join(".git"))
            .env("GIT_WORK_TREE", &decoy)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(std::fs::read(&config).unwrap(), before);
    }

    #[test]
    fn glob_matching_and_validation_cover_repo_patterns() {
        assert!(glob_matches("training/**", "training/course-1/lesson.md").unwrap());
        assert!(glob_matches("training/**", "./training/README.md").unwrap());
        assert!(glob_matches("training/**", r"training\sub\file.md").unwrap());
        assert!(!glob_matches("training/**", "training-extra/file.md").unwrap());
        assert!(!glob_matches("training/**", "src/app.ts").unwrap());
        assert!(glob_matches("training/", "training/a/b.md").unwrap());

        assert!(glob_matches("**/Dockerfile", "Dockerfile").unwrap());
        assert!(glob_matches("**/Dockerfile", "deploy/docker/Dockerfile").unwrap());
        assert!(glob_matches("a/**/b.rs", "a/b.rs").unwrap());
        assert!(glob_matches("a/**/b.rs", "a/x/y/b.rs").unwrap());
        assert!(!glob_matches("a/**/b.rs", "a/x/c.rs").unwrap());

        assert!(glob_matches("docs/*.md", "docs/guide.md").unwrap());
        assert!(!glob_matches("docs/*.md", "docs/sub/guide.md").unwrap());
        assert!(glob_matches("src/**/*.{ts,tsx}", "src/index.ts").unwrap());
        assert!(glob_matches("src/**/*.{ts,tsx}", "src/ui/App.tsx").unwrap());
        assert!(!glob_matches("src/**/*.{ts,tsx}", "src/ui/App.js").unwrap());
        assert!(glob_matches("notes/v?.md", "notes/v2.md").unwrap());
        assert!(!glob_matches("notes/v?.md", "notes/v10.md").unwrap());
        assert!(glob_matches("data/[a-z].json", "data/k.json").unwrap());
        assert!(!glob_matches("data/[a-z].json", "data/1.json").unwrap());
        assert!(glob_matches("data/[!0-9].json", "data/k.json").unwrap());
        assert!(!glob_matches("data/[!0-9].json", "data/1.json").unwrap());
        assert!(!glob_matches("data/[!0-9].json", "data//.json").unwrap());

        for bad in ["", "   ", "/", "a/[unclosed", "a/[]", "a/{x,y", "a/x}", "a/{}", r"a\"] {
            assert!(validate_glob(bad).is_err(), "expected invalid glob: {bad:?}");
        }
        let deep = format!("{}a{}", "{".repeat(MAX_GLOB_BRACE_DEPTH + 1), "}".repeat(MAX_GLOB_BRACE_DEPTH + 1));
        assert!(validate_glob(&deep).unwrap_err().contains("maximum depth"));
    }

    #[test]
    fn validate_slots_checks_every_delivery_steps_invariant() {
        let check = |delivery: Value| -> Vec<String> {
            let mut cfg = Map::new();
            cfg.insert("delivery".into(), delivery);
            validate_slots(&cfg, ".t3-workflow.json")
        };

        // Valid lms-shaped 3-stage config
        assert!(
            check(json!({
                "steps": [
                    {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
                    {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "ticket", "watch": true},
                    {"id": "publish", "skill": "lms-publish", "gate": "always", "scope": "post-handoff", "paths": ["training/**"]}
                ],
                "closeAfter": "ticket"
            }))
            .is_empty()
        );

        // Valid manual + never gate + non-merge start
        assert!(
            check(json!({
                "steps": [
                    {"id": "verify", "skill": "verify", "gate": "never", "scope": "pr"},
                    {"id": "announce", "kind": "manual", "prompt": "Post release notes", "gate": "always", "scope": "post-handoff"}
                ],
                "closeAfter": "all"
            }))
            .is_empty()
        );

        // Empty steps
        assert!(check(json!({"steps": []})).iter().any(|p| p.contains("at least one step")));
        // Mixing legacy and steps
        assert!(
            check(json!({"mode": "merge", "steps": [{"id": "merge", "kind": "builtin", "gate": "always"}]}))
                .iter()
                .any(|p| p.contains("cannot mix"))
        );
        // Merge not first
        assert!(
            check(json!({"steps": [
                {"id": "deploy", "skill": "deploy", "gate": "always"},
                {"id": "merge", "kind": "builtin", "gate": "always"}
            ]}))
            .iter()
            .any(|p| p.contains("must be first"))
        );
        // Duplicate id (including duplicate merge)
        assert!(
            check(json!({"steps": [
                {"id": "merge", "kind": "builtin", "gate": "always"},
                {"id": "merge", "kind": "builtin", "gate": "always"}
            ]}))
            .iter()
            .any(|p| p.contains("duplicate step id"))
        );
        // Builtin with non-merge id
        assert!(
            check(json!({"steps": [{"id": "deploy", "kind": "builtin", "gate": "always"}]}))
                .iter()
                .any(|p| p.contains("only supported for id 'merge'"))
        );
        // Builtin merge with non-pr scope
        assert!(
            check(json!({"steps": [{"id": "merge", "kind": "builtin", "gate": "always", "scope": "ticket"}]}))
                .iter()
                .any(|p| p.contains("must have scope 'pr'"))
        );
        // Chain without preceding always
        assert!(
            check(json!({"steps": [{"id": "deploy", "skill": "deploy", "gate": "chain"}]}))
                .iter()
                .any(|p| p.contains("'chain' requires a preceding step with gate 'always'"))
        );
        // Decreasing scope order
        assert!(
            check(json!({"steps": [
                {"id": "deploy", "skill": "deploy", "gate": "always", "scope": "ticket"},
                {"id": "verify", "skill": "verify", "gate": "never", "scope": "pr"}
            ]}))
            .iter()
            .any(|p| p.contains("cannot follow a broader scope"))
        );
        // Manual missing prompt
        assert!(
            check(json!({"steps": [{"id": "announce", "kind": "manual", "gate": "always"}]}))
                .iter()
                .any(|p| p.contains("requires a non-empty prompt"))
        );
        // Bad glob in paths
        assert!(
            check(json!({"steps": [{"id": "publish", "skill": "pub", "gate": "always", "paths": ["training/[bad"]}]}))
                .iter()
                .any(|p| p.contains("invalid glob"))
        );
        // Bad closeAfter
        assert!(
            check(json!({
                "steps": [{"id": "merge", "kind": "builtin", "gate": "always"}],
                "closeAfter": "never"
            }))
            .iter()
            .any(|p| p.contains("closeAfter"))
        );
        // Non-boolean watch
        assert!(
            check(json!({"steps": [{"id": "deploy", "skill": "deploy", "gate": "always", "watch": "yes"}]}))
                .iter()
                .any(|p| p.contains("watch: must be a boolean"))
        );
    }
}
