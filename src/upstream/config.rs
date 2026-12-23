use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};

use super::{
    HttpConfig, MAX_ABOUT_CHARS, MAX_NAME_LEN, MAX_TIMEOUT_MS, MIN_SECRET_LEN, MIN_TIMEOUT_MS, OauthConfig,
    RESERVED_JS, RESERVED_NAMES, Reference, ResolvedTransport, ResolvedUpstream, SECRET_NAME_HINTS, Secret,
    StdioConfig, ToolFilter, Transport, UpstreamConfig, UpstreamError, is_loopback_host,
};
use crate::field::{invalid, segment};
use crate::platform::{executable_variants, has_separator, home_dir, is_executable};
use crate::types::sanitize_identifier;

const MAX_UPSTREAMS: usize = 32;
const SECRET_HEADERS: &[&str] = &["authorization", "proxy-authorization", "cookie"];

pub fn validate(upstreams: &[UpstreamConfig]) -> Result<()> {
    if upstreams.len() > MAX_UPSTREAMS {
        return Err(invalid(
            "upstreams",
            format!("at most {MAX_UPSTREAMS} upstreams are allowed, got {}", upstreams.len()),
        ));
    }
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, up) in upstreams.iter().enumerate() {
        let fail = |field: &str, msg: String| {
            invalid(format!("upstreams.{i}.{}", dotted(field)), format!("upstreams[{i}] {:?}: {field}: {msg}", up.name))
        };
        validate_name(&up.name).map_err(|e| fail("name", e.to_string()))?;
        if let Some(j) = seen.insert(&up.name, i) {
            return Err(fail("name", format!("duplicate of upstreams[{j}]")));
        }
        check_upstream(up).map_err(|(field, msg)| fail(&field, msg))?;
    }
    Ok(())
}

fn dotted(field: &str) -> String {
    for section in ["stdio.env.", "http.headers."] {
        if let Some(name) = field.strip_prefix(section) {
            return format!("{section}{}", segment(name));
        }
    }
    field.replace('[', ".").replace(']', "")
}

type FieldError = (String, String);

fn check_upstream(up: &UpstreamConfig) -> Result<(), FieldError> {
    let err = |field: &str, msg: &str| Err((field.to_string(), msg.to_string()));
    match (up.transport, &up.stdio, &up.http) {
        (_, Some(_), Some(_)) => return err("transport", "only one of stdio and http may be present"),
        (Transport::Stdio, Some(s), None) => check_stdio(s)?,
        (Transport::Http, None, Some(h)) => check_http(h)?,
        (Transport::Stdio, _, _) => return err("stdio", "transport \"stdio\" needs a stdio section"),
        (Transport::Http, _, _) => return err("http", "transport \"http\" needs an http section"),
    }
    if !(MIN_TIMEOUT_MS..=MAX_TIMEOUT_MS).contains(&up.timeout_ms) {
        return Err((
            "timeout_ms".into(),
            format!("must be between {MIN_TIMEOUT_MS} and {MAX_TIMEOUT_MS}, got {}", up.timeout_ms),
        ));
    }
    if let Some(about) = &up.about {
        check_about(about)?;
    }
    for (key, globs) in [("allow", &up.allow), ("deny", &up.deny)] {
        if let Some(i) = globs.iter().position(|g| g.is_empty()) {
            return err(&format!("{key}[{i}]"), "a glob must not be empty");
        }
    }
    Ok(())
}

fn check_about(about: &str) -> Result<(), FieldError> {
    let fail = |msg: String| Err(("about".to_string(), msg));
    if about.trim().is_empty() {
        return fail("must not be empty".into());
    }
    if about.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
        return fail("must be one line, with no control characters".into());
    }
    let len = about.chars().count();
    if len > MAX_ABOUT_CHARS {
        return fail(format!("must be at most {MAX_ABOUT_CHARS} characters, got {len}"));
    }
    Ok(())
}

fn no_reference(field: &str, value: &str) -> Result<(), FieldError> {
    if value.contains("${") { Err((field.into(), "references (${...}) are not allowed here".into())) } else { Ok(()) }
}

fn check_stdio(s: &StdioConfig) -> Result<(), FieldError> {
    if s.command.trim().is_empty() {
        return Err(("stdio.command".into(), "must not be empty".into()));
    }
    no_reference("stdio.command", &s.command)?;
    for (i, a) in s.args.iter().enumerate() {
        no_reference(&format!("stdio.args[{i}]"), a)?;
    }
    if let Some(cwd) = &s.cwd {
        no_reference("stdio.cwd", cwd)?;
    }
    check_values("stdio.env", &s.env, false)
}

fn masked(raw: &str) -> String {
    parse_references(raw)
        .map(|refs| {
            refs.iter()
                .map(|r| match r {
                    Reference::Literal(s) => s.clone(),
                    _ => "\u{1}".to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn url_host(url: &str) -> Option<(bool, String)> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://")?),
    };
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host_port.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host_port.split(':').next().unwrap_or_default(),
    };
    Some((secure, host.to_string()))
}

fn check_http(h: &HttpConfig) -> Result<(), FieldError> {
    let refs = parse_references(&h.url).map_err(|e| ("http.url".to_string(), e.to_string()))?;
    let Some((secure, host)) = url_host(&masked(&h.url)) else {
        return Err(("http.url".into(), "must be an http:// or https:// URL".into()));
    };
    if host.is_empty() {
        return Err(("http.url".into(), "must be an http:// or https:// URL".into()));
    }
    if host.contains('\u{1}') {
        return Err(("http.url".into(), "the host must be literal; references may appear in the path or query".into()));
    }
    check_values("http.headers", &h.headers, true)?;
    if let Some(oauth) = &h.oauth {
        return check_oauth(h, oauth);
    }
    let credentials = refs.iter().any(is_reference) || h.headers.values().any(|v| has_reference(v));
    if !secure && credentials && !is_loopback_host(&host) && !h.allow_insecure {
        return Err((
            "http.url".into(),
            "would send credentials in cleartext over http:// to a non-loopback host; use https:// or set http.allow_insecure: true".into(),
        ));
    }
    Ok(())
}

/// The server's URL names the resource a grant is for and is sent to the authorization server, so it holds no secret.
fn check_oauth(h: &HttpConfig, oauth: &OauthConfig) -> Result<(), FieldError> {
    let fail = |field: &str, msg: &str| Err((field.to_string(), msg.to_string()));
    no_reference("http.url", &h.url)?;
    let Ok(url) = reqwest::Url::parse(&h.url) else {
        return fail("http.url", "is not a valid URL");
    };
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return fail("http.url", "must have no user name, password or fragment with http.oauth");
    }
    if url.scheme() != "https" && !is_loopback_host(url.host_str().unwrap_or_default()) {
        return fail(
            "http.url",
            "http.oauth needs https://, or http:// to a loopback host; http.allow_insecure does not change that",
        );
    }
    if let Some(name) = h.headers.keys().find(|n| n.eq_ignore_ascii_case("authorization")) {
        return fail(&format!("http.headers.{name}"), "http.oauth sends this header itself; remove one of the two");
    }
    if let Some(id) = &oauth.client_id {
        no_reference("http.oauth.client_id", id)?;
        if id.is_empty() || id.chars().any(char::is_control) {
            return fail("http.oauth.client_id", "must not be empty or hold control characters");
        }
    }
    if let Some(secret) = &oauth.client_secret {
        if sole_reference(secret).is_none() {
            return fail("http.oauth.client_secret", "must be one reference (${env:NAME} or ${file:path})");
        }
        if oauth.client_id.is_none() {
            return fail("http.oauth.client_secret", "needs http.oauth.client_id");
        }
    }
    if let Some(i) = oauth.scopes.iter().position(|s| !is_scope(s)) {
        return fail(&format!("http.oauth.scopes[{i}]"), "must be one scope, with no spaces, quotes or backslashes");
    }
    if oauth.callback_port == Some(0) {
        return fail("http.oauth.callback_port", "must be between 1 and 65535; leave it out for a free port");
    }
    Ok(())
}

pub(super) fn is_scope(raw: &str) -> bool {
    !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\')
}

fn check_values(section: &str, values: &BTreeMap<String, String>, headers: bool) -> Result<(), FieldError> {
    for (name, value) in values {
        let field = format!("{section}.{name}");
        if name.is_empty() {
            return Err((section.into(), "names must not be empty".into()));
        }
        let refs = parse_references(value).map_err(|e| (field.clone(), e.to_string()))?;
        let switch = !headers && is_switch(value);
        if is_secret_name(name, headers) && !switch && !refs.iter().any(is_reference) {
            return Err((
                field,
                "looks like a secret, so its value must use a reference (${env:NAME} or ${file:path})".into(),
            ));
        }
    }
    Ok(())
}

fn is_secret_name(name: &str, header: bool) -> bool {
    let upper = name.to_ascii_uppercase();
    (header && SECRET_HEADERS.contains(&name.to_ascii_lowercase().as_str()))
        || SECRET_NAME_HINTS.iter().any(|h| upper.contains(h))
}

fn is_switch(value: &str) -> bool {
    value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false")
}

fn is_reference(r: &Reference) -> bool {
    !matches!(r, Reference::Literal(_))
}

pub fn validate_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !first_ok || !rest_ok || name.len() > MAX_NAME_LEN {
        bail!(
            "{name:?} must start with a lowercase letter, then up to {} lowercase letters, digits or underscores",
            MAX_NAME_LEN - 1
        );
    }
    if RESERVED_NAMES.contains(&name) {
        bail!("{name:?} is reserved; reserved names are {}", RESERVED_NAMES.join(", "));
    }
    if RESERVED_JS.contains(&name) || sanitize_identifier(name) != name {
        bail!("{name:?} is a JavaScript reserved word or global");
    }
    Ok(())
}

pub fn parse_references(raw: &str) -> Result<Vec<Reference>> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut rest = raw;
    while let Some(pos) = rest.find('$') {
        lit.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        if let Some(after) = tail.strip_prefix("$${") {
            lit.push_str("${");
            rest = after;
        } else if let Some(after) = tail.strip_prefix("${") {
            let end = after.find('}').ok_or_else(|| anyhow!("unterminated reference: ${{ without a closing }}"))?;
            let reference = parse_one(&after[..end])?;
            if !lit.is_empty() {
                out.push(Reference::Literal(std::mem::take(&mut lit)));
            }
            out.push(reference);
            rest = &after[end + 1..];
        } else {
            lit.push('$');
            rest = &tail[1..];
        }
    }
    lit.push_str(rest);
    if !lit.is_empty() {
        out.push(Reference::Literal(lit));
    }
    Ok(out)
}

fn parse_one(body: &str) -> Result<Reference> {
    if let Some(name) = body.strip_prefix("env:") {
        let mut chars = name.chars();
        let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok {
            bail!("invalid reference ${{env:{name}}}: the variable name must match [A-Za-z_][A-Za-z0-9_]*");
        }
        return Ok(Reference::Env(name.into()));
    }
    if let Some(path) = body.strip_prefix("file:") {
        let home_relative = path.starts_with("~/") || (cfg!(windows) && path.starts_with("~\\"));
        if !(path.starts_with('/') || home_relative || Path::new(path).is_absolute()) {
            bail!("invalid reference ${{file:{path}}}: the path must be absolute or start with ~/");
        }
        return Ok(Reference::File(PathBuf::from(path)));
    }
    let kind = body.split_once(':').map_or(body, |(k, _)| k);
    bail!("unknown reference kind {kind:?}: use ${{env:NAME}} or ${{file:path}}, or $${{ for a literal ${{")
}

pub fn has_reference(raw: &str) -> bool {
    parse_references(raw).is_ok_and(|refs| refs.iter().any(is_reference))
}

pub fn sole_reference(raw: &str) -> Option<Reference> {
    match parse_references(raw).ok()?.as_slice() {
        [only] if is_reference(only) => Some(only.clone()),
        _ => None,
    }
}

/// Reads one reference fresh on each call, so a changed or removed secret takes effect at once.
/// A file is read only when it is a regular file of at most 64 KiB.
pub fn resolve_reference(reference: &Reference) -> Result<Secret, String> {
    let (value, source) = match reference {
        Reference::Literal(_) => return Err("is not a ${env:...} or ${file:...} reference".into()),
        Reference::Env(name) => {
            (std::env::var(name).map_err(|_| format!("env var {name} is not set"))?, format!("env var {name}"))
        }
        Reference::File(path) => {
            let shown = path.display().to_string();
            let value = read_regular_secret_file(&expand_tilde(&shown), Some(PRELOAD_MAX_FILE_BYTES))
                .map_err(|e| format!("cannot read file {shown}: {}", e.kind()))?;
            (value, format!("file {shown}"))
        }
    };
    if value.trim().is_empty() {
        return Err(format!("{source} is empty"));
    }
    Ok(Secret::new(value))
}

struct Resolved {
    value: String,
    parts: Vec<String>,
}

const PRELOAD_MAX_FILE_BYTES: u64 = 64 * 1024;

fn open_regular_file(path: &Path, max_bytes: Option<u64>) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK);
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    if let Some(limit) = max_bytes
        && meta.len() > limit
    {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file too large"));
    }
    Ok(file)
}

pub(super) fn read_regular_secret_file(path: &Path, max_bytes: Option<u64>) -> std::io::Result<String> {
    use std::io::Read;
    let file = open_regular_file(path, max_bytes)?;
    let mut text = String::new();
    match max_bytes {
        Some(limit) => {
            file.take(limit).read_to_string(&mut text)?;
        }
        None => {
            let mut f = file;
            f.read_to_string(&mut text)?;
        }
    }
    Ok(text.trim_end_matches(['\r', '\n']).to_string())
}

fn resolve_parts(raw: &str) -> Result<Resolved, UpstreamError> {
    let refs = parse_references(raw).map_err(|e| UpstreamError::Config(e.to_string()))?;
    let mut value = String::new();
    let mut parts = Vec::new();
    for r in refs {
        let part = match r {
            Reference::Literal(s) => {
                value.push_str(&s);
                continue;
            }
            Reference::Env(name) => match std::env::var(&name) {
                Ok(v) if !v.is_empty() => v,
                _ => return Err(UpstreamError::Config(format!("env var {name} is not set"))),
            },
            Reference::File(path) => {
                let shown = path.display().to_string();
                let full = expand_tilde(&shown);
                read_regular_secret_file(&full, None)
                    .map_err(|e| UpstreamError::Config(format!("cannot read file {shown}: {}", e.kind())))?
            }
        };
        value.push_str(&part);
        parts.push(part);
    }
    Ok(Resolved { value, parts })
}

pub fn resolve_value(raw: &str) -> Result<Secret, UpstreamError> {
    resolve_parts(raw).map(|r| Secret::new(r.value))
}

fn collect_refs(raw: &str, secrets: &mut Vec<Secret>, include_composite: bool) -> Option<String> {
    let refs = parse_references(raw).ok()?;
    let mut composite = String::new();
    let mut all_resolved = true;
    let mut had_ref = false;
    for r in refs {
        match r {
            Reference::Literal(s) => composite.push_str(&s),
            Reference::Env(name) => {
                had_ref = true;
                match std::env::var(&name) {
                    Ok(v) if !v.is_empty() => {
                        composite.push_str(&v);
                        push_secret(secrets, v);
                    }
                    _ => all_resolved = false,
                }
            }
            Reference::File(path) => {
                had_ref = true;
                let shown = path.display().to_string();
                let full = expand_tilde(&shown);
                match read_regular_secret_file(&full, Some(PRELOAD_MAX_FILE_BYTES)) {
                    Ok(v) => {
                        composite.push_str(&v);
                        push_secret(secrets, v);
                    }
                    Err(_) => all_resolved = false,
                }
            }
        }
    }
    if all_resolved && had_ref && include_composite {
        push_secret(secrets, composite.clone());
    }
    all_resolved.then_some(composite)
}

#[derive(Clone)]
enum UrlPart {
    Lit(String),
    Ref(Option<String>),
}

fn split_once_parts(parts: &[UrlPart], sep: char) -> Option<(Vec<UrlPart>, Vec<UrlPart>)> {
    for (i, part) in parts.iter().enumerate() {
        if let UrlPart::Lit(s) = part
            && let Some((a, b)) = s.split_once(sep)
        {
            let mut left = parts[..i].to_vec();
            if !a.is_empty() {
                left.push(UrlPart::Lit(a.to_string()));
            }
            let mut right = Vec::with_capacity(parts.len() - i);
            if !b.is_empty() {
                right.push(UrlPart::Lit(b.to_string()));
            }
            right.extend_from_slice(&parts[i + 1..]);
            return Some((left, right));
        }
    }
    None
}

fn rsplit_once_parts(parts: &[UrlPart], sep: char) -> Option<(Vec<UrlPart>, Vec<UrlPart>)> {
    for (i, part) in parts.iter().enumerate().rev() {
        if let UrlPart::Lit(s) = part
            && let Some((a, b)) = s.rsplit_once(sep)
        {
            let mut left = parts[..i].to_vec();
            if !a.is_empty() {
                left.push(UrlPart::Lit(a.to_string()));
            }
            let mut right = Vec::with_capacity(parts.len() - i);
            if !b.is_empty() {
                right.push(UrlPart::Lit(b.to_string()));
            }
            right.extend_from_slice(&parts[i + 1..]);
            return Some((left, right));
        }
    }
    None
}

fn split_all_parts(parts: &[UrlPart], sep: char) -> Vec<Vec<UrlPart>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for part in parts {
        match part {
            UrlPart::Lit(s) => {
                let mut chunks = s.split(sep);
                if let Some(first) = chunks.next()
                    && !first.is_empty()
                {
                    cur.push(UrlPart::Lit(first.to_string()));
                }
                for chunk in chunks {
                    out.push(std::mem::take(&mut cur));
                    if !chunk.is_empty() {
                        cur.push(UrlPart::Lit(chunk.to_string()));
                    }
                }
            }
            UrlPart::Ref(v) => cur.push(UrlPart::Ref(v.clone())),
        }
    }
    out.push(cur);
    out
}

fn strip_scheme_parts(parts: &[UrlPart]) -> Option<Vec<UrlPart>> {
    for (i, part) in parts.iter().enumerate() {
        if let UrlPart::Lit(s) = part
            && let Some((_, rest)) = s.split_once("://")
        {
            let mut out = Vec::with_capacity(parts.len() - i);
            if !rest.is_empty() {
                out.push(UrlPart::Lit(rest.to_string()));
            }
            out.extend_from_slice(&parts[i + 1..]);
            return Some(out);
        }
    }
    None
}

fn join_resolved_parts(parts: &[UrlPart]) -> Option<String> {
    let mut out = String::new();
    for part in parts {
        match part {
            UrlPart::Lit(s) => out.push_str(s),
            UrlPart::Ref(Some(v)) => out.push_str(v),
            UrlPart::Ref(None) => return None,
        }
    }
    Some(out)
}

fn extract_partial_url_credentials(raw_url: &str, secrets: &mut Vec<Secret>) {
    let Ok(refs) = parse_references(raw_url) else {
        return;
    };
    let parts: Vec<UrlPart> = refs
        .into_iter()
        .map(|part| match part {
            Reference::Literal(s) => UrlPart::Lit(s),
            Reference::Env(name) => match std::env::var(&name) {
                Ok(v) if !v.is_empty() => {
                    push_secret(secrets, v.clone());
                    UrlPart::Ref(Some(v))
                }
                _ => UrlPart::Ref(None),
            },
            Reference::File(path) => {
                let shown = path.display().to_string();
                let full = expand_tilde(&shown);
                match read_regular_secret_file(&full, Some(PRELOAD_MAX_FILE_BYTES)) {
                    Ok(v) => {
                        push_secret(secrets, v.clone());
                        UrlPart::Ref(Some(v))
                    }
                    Err(_) => UrlPart::Ref(None),
                }
            }
        })
        .collect();
    let without_frag = split_once_parts(&parts, '#').map_or(parts, |(a, _)| a);
    let (before_query, query) = match split_once_parts(&without_frag, '?') {
        Some((a, q)) => (a, Some(q)),
        None => (without_frag, None),
    };
    if let Some(after_scheme) = strip_scheme_parts(&before_query) {
        let authority = split_once_parts(&after_scheme, '/').map_or(after_scheme, |(a, _)| a);
        if let Some((userinfo, _)) = rsplit_once_parts(&authority, '@')
            && let Some((_, raw_pass)) = split_once_parts(&userinfo, ':')
            && let Some(pass) = join_resolved_parts(&raw_pass)
            && !pass.is_empty()
        {
            let decoded = reqwest::Url::parse(&format!("http://u:{pass}@example.invalid/"))
                .ok()
                .and_then(|u| u.password().map(String::from))
                .unwrap_or(pass);
            push_secret(secrets, decoded);
        }
    }
    if let Some(q) = query {
        for pair in split_all_parts(&q, '&') {
            let Some((raw_k, raw_v)) = split_once_parts(&pair, '=') else { continue };
            let Some(k) = join_resolved_parts(&raw_k) else { continue };
            let Some(v) = join_resolved_parts(&raw_v) else { continue };
            if let Ok(parsed) = reqwest::Url::parse(&format!("http://example.invalid/?{k}={v}")) {
                for (dk, dv) in parsed.query_pairs() {
                    if is_secret_name(&dk, false) && dv.len() >= MIN_SECRET_LEN {
                        push_secret(secrets, dv.into_owned());
                    }
                }
            }
        }
    }
}

/// Best-effort resolution of configured credential values for redaction before any transport connects.
/// Resolves each `${env:...}` and `${file:...}` reference independently so one missing reference does
/// not hide another readable credential in the same value, extracts URL credentials per component even
/// when unrelated URL parts (such as a port reference) are missing, and opens files nonblocking as
/// regular files so startup never blocks on a named pipe.
pub fn configured_secrets(cfg: &UpstreamConfig) -> Vec<Secret> {
    let mut secrets = Vec::new();
    let mut collect_map = |map: &BTreeMap<String, String>| {
        for v in map.values() {
            let _ = collect_refs(v, &mut secrets, true);
        }
    };
    match (cfg.transport, &cfg.stdio, &cfg.http) {
        (Transport::Stdio, Some(s), _) => collect_map(&s.env),
        (Transport::Http, _, Some(h)) => {
            collect_map(&h.headers);
            if let Some(raw) = h.oauth.as_ref().and_then(|o| o.client_secret.as_ref()) {
                let _ = collect_refs(raw, &mut secrets, false);
            }
            match collect_refs(&h.url, &mut secrets, false) {
                Some(url) => {
                    if let Ok(parsed) = reqwest::Url::parse(&url) {
                        for s in url_credentials(&parsed) {
                            push_secret(&mut secrets, s);
                        }
                    } else {
                        extract_partial_url_credentials(&h.url, &mut secrets);
                    }
                }
                None => extract_partial_url_credentials(&h.url, &mut secrets),
            }
        }
        _ => {}
    }
    secrets
}

pub fn resolve(cfg: &UpstreamConfig) -> Result<ResolvedUpstream, UpstreamError> {
    let ns = &cfg.name;
    let named = |e: UpstreamError| UpstreamError::Config(format!("{ns}: {}", e.message()));
    let mut secrets: Vec<Secret> = Vec::new();
    let mut resolve_map = |map: &BTreeMap<String, String>| -> Result<Vec<(String, Secret)>, UpstreamError> {
        let mut out = Vec::new();
        for (k, v) in map {
            let r = resolve_parts(v).map_err(named)?;
            if !r.parts.is_empty() {
                for p in r.parts {
                    push_secret(&mut secrets, p);
                }
                push_secret(&mut secrets, r.value.clone());
            }
            out.push((k.clone(), Secret::new(r.value)));
        }
        Ok(out)
    };
    let transport = match (cfg.transport, &cfg.stdio, &cfg.http) {
        (Transport::Stdio, Some(s), _) => {
            let cwd = match &s.cwd {
                Some(c) => {
                    let dir = expand_tilde(c);
                    if !dir.is_dir() {
                        return Err(UpstreamError::Config(format!("{ns}: cwd {c:?} does not exist")));
                    }
                    Some(dir)
                }
                None => None,
            };
            let command = find_command(&s.command, cwd.as_deref())
                .ok_or_else(|| UpstreamError::Config(format!("{ns}: command {:?} not found", s.command)))?;
            let env = resolve_map(&s.env)?;
            ResolvedTransport::Stdio { command, args: s.args.clone(), env, cwd }
        }
        (Transport::Http, _, Some(h)) => {
            let headers = resolve_map(&h.headers)?;
            let url = resolve_parts(&h.url).map_err(named)?;
            for p in url.parts {
                push_secret(&mut secrets, p);
            }
            let parsed = reqwest::Url::parse(&url.value)
                .map_err(|e| UpstreamError::Config(format!("{ns}: http.url is not a valid URL: {e}")))?;
            for s in url_credentials(&parsed) {
                push_secret(&mut secrets, s);
            }
            ResolvedTransport::Http { url: Secret::new(url.value), headers, access: None }
        }
        (t, _, _) => {
            let section = if t == Transport::Stdio { "stdio" } else { "http" };
            return Err(UpstreamError::Config(format!("{ns}: missing the {section} section")));
        }
    };
    Ok(ResolvedUpstream { name: ns.clone(), transport, timeout: Duration::from_millis(cfg.timeout_ms), secrets })
}

fn url_credentials(url: &reqwest::Url) -> Vec<String> {
    let mut out: Vec<String> = url.password().map(String::from).into_iter().collect();
    for (key, value) in url.query_pairs() {
        if is_secret_name(&key, false) && value.len() >= MIN_SECRET_LEN {
            out.push(value.into_owned());
        }
    }
    out
}

fn push_secret(secrets: &mut Vec<Secret>, value: String) {
    if !value.is_empty() && !is_switch(&value) && !secrets.iter().any(|s| s.expose() == value) {
        secrets.push(Secret::new(value));
    }
}

pub fn referenced_files(value: &serde_json::Value) -> Vec<PathBuf> {
    match value {
        serde_json::Value::String(s) => parse_references(s)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|r| match r {
                Reference::File(p) => Some(expand_tilde(&p.display().to_string())),
                _ => None,
            })
            .collect(),
        serde_json::Value::Array(a) => a.iter().flat_map(referenced_files).collect(),
        serde_json::Value::Object(o) => o.values().flat_map(referenced_files).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn expand_tilde(raw: &str) -> PathBuf {
    let rest =
        raw.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with('/') || (cfg!(windows) && r.starts_with('\\')));
    match (rest, home_dir()) {
        (Some(""), Some(h)) => h,
        (Some(r), Some(h)) => h.join(&r[1..]),
        _ => PathBuf::from(raw),
    }
}

fn first_executable(path: PathBuf) -> Option<PathBuf> {
    executable_variants(path).into_iter().find(|p| is_executable(p))
}

fn find_command(command: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    if command.starts_with('/') || command.starts_with('~') || Path::new(command).is_absolute() {
        return first_executable(expand_tilde(command));
    }
    if has_separator(command) {
        let base = match cwd {
            Some(dir) => dir.to_path_buf(),
            None => std::env::current_dir().ok()?,
        };
        return first_executable(base.join(command));
    }
    let path_dirs = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    path_dirs
        .into_iter()
        .filter(|d| !d.as_os_str().is_empty())
        .chain(home_dir().map(|h| h.join(".local").join("bin")))
        .find_map(|d| first_executable(d.join(command)))
}

pub fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

impl ToolFilter {
    pub fn new(allow: &[String], deny: &[String]) -> ToolFilter {
        ToolFilter { allow: allow.to_vec(), deny: deny.to_vec() }
    }

    pub fn allows(&self, tool: &str) -> bool {
        !self.deny.iter().any(|g| glob_match(g, tool)) && self.allow.iter().any(|g| glob_match(g, tool))
    }
}
