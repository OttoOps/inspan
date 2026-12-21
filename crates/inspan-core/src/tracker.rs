use serde::{Deserialize, Serialize};

use crate::config::parse_host_header;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tracker {
    Github,
    Gitlab,
    Jira,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub tracker: Tracker,
    pub host: Option<String>,
    pub scope: String,
    pub key: String,
    pub url: Option<String>,
}

impl Issue {
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    pub fn reference(&self) -> &str {
        self.url.as_deref().unwrap_or(&self.key)
    }

    pub fn label(&self) -> String {
        match self.tracker {
            Tracker::Github | Tracker::Gitlab => {
                let repo = self.scope.rsplit('/').next().unwrap_or(&self.scope);
                format!("{repo}#{}", self.key)
            }
            Tracker::Jira => self.key.clone(),
        }
    }

    pub fn slug(&self) -> String {
        match self.tracker {
            Tracker::Github => format!("{}#{}", self.scope, self.key),
            Tracker::Gitlab => match (&self.host, &self.url) {
                (Some(host), Some(url)) if url == &format!("https://{host}/{}/-/issues/{}", self.scope, self.key) => {
                    format!("{host}/{}#{}", self.scope, self.key)
                }
                (_, Some(url)) => url.clone(),
                (Some(host), None) => format!("{host}/{}#{}", self.scope, self.key),
                (None, None) => format!("{}#{}", self.scope, self.key),
            },
            Tracker::Jira => match (&self.host, &self.url) {
                (Some(host), Some(url)) if url == &format!("https://{host}/browse/{}", self.key) => {
                    format!("{host}/{}", self.key)
                }
                (_, Some(url)) => url.clone(),
                (Some(host), None) => format!("{host}/{}", self.key),
                (None, None) => self.key.clone(),
            },
        }
    }

    pub fn site(&self) -> Option<String> {
        if self.tracker != Tracker::Jira {
            return None;
        }
        site_of_url(self.url.as_deref()?, |p| (p.len() >= 2 && p[p.len() - 2] == "browse").then(|| p.len() - 2))
    }

    pub fn github_parts(&self) -> Option<(&str, &str, u64)> {
        if self.tracker != Tracker::Github {
            return None;
        }
        let (owner, repo) = self.scope.split_once('/')?;
        let number = self.key.parse().ok()?;
        Some((owner, repo, number))
    }
}

pub fn gh_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn path_segment(s: &str) -> bool {
    gh_name(s) && s != "." && s != ".."
}

pub(crate) fn is_jira_project_key(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

pub fn is_tracker_host(s: &str) -> bool {
    let Some((host, None)) = parse_host_header(s) else {
        return false;
    };
    if host.starts_with('[') {
        return true;
    }
    host.split('.').all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
}

pub fn jira_site(raw: &str) -> Option<String> {
    let (http, host, port, path) = jira_site_parts(raw)?;
    let (scheme, default) = if http { ("http://", 80) } else { ("", 443) };
    let authority = if port == default { host } else { format!("{host}:{port}") };
    Some(format!("{scheme}{authority}{path}"))
}

pub fn jira_origin(raw: &str) -> Option<String> {
    let site = jira_site(raw)?;
    Some(if site.starts_with("http://") { site } else { format!("https://{site}") })
}

fn jira_site_parts(raw: &str) -> Option<(bool, String, u16, String)> {
    let s = raw.trim().trim_end_matches('/');
    let (http, s) = match (strip_prefix_ci(s, "https://"), strip_prefix_ci(s, "http://")) {
        (Some(rest), _) => (false, rest),
        (_, Some(rest)) => (true, rest),
        _ => (false, s),
    };
    let (authority, path) = s.split_once('/').unwrap_or((s, ""));
    let (host, port) = parse_host_header(authority)?;
    if !is_tracker_host(&host) {
        return None;
    }
    let port = port.unwrap_or(if http { 80 } else { 443 });
    let mut tail = String::new();
    for segment in path.split('/').filter(|p| !p.is_empty()) {
        if !path_segment(segment) {
            return None;
        }
        tail.push('/');
        tail.push_str(segment);
    }
    Some((http, host, port, tail))
}

pub fn site_of_url(url: &str, end: fn(&[&str]) -> Option<usize>) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let parts: Vec<&str> = url.path_segments()?.filter(|p| !p.is_empty()).collect();
    let end = end(&parts)?;
    let host = url.host_str()?;
    let authority = format!("{}://{host}:{}", url.scheme(), url.port_or_known_default()?);
    jira_site(&std::iter::once(authority.as_str()).chain(parts[..end].iter().copied()).collect::<Vec<_>>().join("/"))
}

pub fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyCase {
    Upper,
    Any,
}

pub fn parse_issue(raw: &str) -> Option<Issue> {
    parse_ref(raw, true, KeyCase::Upper)
}

pub fn parse_launch_issue(raw: &str) -> Option<Issue> {
    parse_ref(raw, true, KeyCase::Any)
}

pub fn parse_issue_only(raw: &str) -> Option<Issue> {
    parse_ref(raw, false, KeyCase::Upper)
}

pub fn parse_github_issue_only(raw: &str) -> Option<Issue> {
    parse_ref(raw, false, KeyCase::Upper).filter(|i| i.tracker == Tracker::Github)
}

fn make_github_issue(owner: &str, repo: &str, n: &str) -> Option<Issue> {
    let number: u64 = n.parse().ok().filter(|n| *n > 0)?;
    (gh_name(owner) && gh_name(repo)).then(|| Issue {
        tracker: Tracker::Github,
        host: Some("github.com".into()),
        scope: format!("{owner}/{repo}"),
        key: number.to_string(),
        url: Some(format!("https://github.com/{owner}/{repo}/issues/{number}")),
    })
}

fn parse_jira_key(raw: &str, case: KeyCase) -> Option<(String, String)> {
    let (proj, num_str) = raw.split_once('-')?;
    let b = proj.as_bytes();
    let proj_ok = b.len() >= 2
        && if case == KeyCase::Any {
            b[0].is_ascii_alphabetic() && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
        } else {
            b[0].is_ascii_uppercase() && b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
        };
    if !proj_ok || num_str.is_empty() || num_str.starts_with('0') || !num_str.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let number: u64 = num_str.parse().ok().filter(|n| *n > 0)?;
    let scope = proj.to_ascii_uppercase();
    let key = format!("{scope}-{number}");
    Some((scope, key))
}

fn parse_ref(raw: &str, allow_pull: bool, case: KeyCase) -> Option<Issue> {
    let s = raw.trim().trim_end_matches('/');
    if s.is_empty() || s.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    if !s.contains("://")
        && strip_prefix_ci(s, "github.com/").is_none()
        && let Some((path, n)) = s.split_once('#')
    {
        let parts: Vec<&str> = path.split('/').collect();
        return match parts.as_slice() {
            [owner, repo] => make_github_issue(owner, repo, n),
            [host, rest @ ..]
                if rest.len() >= 2
                    && is_tracker_host(host)
                    && !host.eq_ignore_ascii_case("github.com")
                    && rest.iter().all(|p| path_segment(p)) =>
            {
                let number: u64 = n.parse().ok().filter(|n| *n > 0)?;
                let host = host.to_ascii_lowercase();
                let scope = rest.join("/");
                Some(Issue {
                    tracker: Tracker::Gitlab,
                    url: Some(format!("https://{host}/{scope}/-/issues/{number}")),
                    host: Some(host),
                    scope,
                    key: number.to_string(),
                })
            }
            _ => None,
        };
    }
    let no_scheme = strip_prefix_ci(s, "https://").or_else(|| strip_prefix_ci(s, "http://")).unwrap_or(s);
    let no_www = strip_prefix_ci(no_scheme, "www.").unwrap_or(no_scheme);
    if let Some(rest) = strip_prefix_ci(no_www, "github.com/") {
        let rest = rest.split(['?', '#']).next()?;
        let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
        return match parts.as_slice() {
            [owner, repo, "issues", n, ..] => make_github_issue(owner, repo, n),
            [owner, repo, "pull", n, ..] if allow_pull => make_github_issue(owner, repo, n),
            _ => None,
        };
    }
    if strip_prefix_ci(s, "https://").is_some() || strip_prefix_ci(s, "http://").is_some() {
        let url = reqwest::Url::parse(s).ok()?;
        if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let host = url.host_str()?.to_ascii_lowercase();
        if host.is_empty() || host == "github.com" || host == "www.github.com" {
            return None;
        }
        let authority = match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.clone(),
        };
        let parts: Vec<&str> = url.path_segments()?.filter(|p| !p.is_empty()).collect();
        if parts.len() >= 2 && parts[parts.len() - 2] == "browse" {
            let (scope, key) = parse_jira_key(parts[parts.len() - 1], KeyCase::Any)?;
            let prefix = &parts[..parts.len() - 2];
            let canonical = if prefix.is_empty() {
                format!("{}://{authority}/browse/{key}", url.scheme())
            } else {
                format!("{}://{authority}/{}/browse/{key}", url.scheme(), prefix.join("/"))
            };
            return Some(Issue { tracker: Tracker::Jira, host: Some(host), scope, key, url: Some(canonical) });
        }
        if let Some(dash) = parts.iter().position(|p| *p == "-")
            && dash >= 2
            && parts.get(dash + 1) == Some(&"issues")
            && let Some(n) = parts.get(dash + 2)
            && parts[..dash].iter().all(|p| path_segment(p))
            && let Some(number) = n.parse::<u64>().ok().filter(|n| *n > 0)
        {
            let scope = parts[..dash].join("/");
            return Some(Issue {
                tracker: Tracker::Gitlab,
                url: Some(format!("{}://{authority}/{scope}/-/issues/{number}", url.scheme())),
                host: Some(host),
                scope,
                key: number.to_string(),
            });
        }
        return None;
    }
    if !s.contains("://")
        && !s.contains('#')
        && let Some((host, key)) = s.split_once('/')
        && !key.contains('/')
        && is_tracker_host(host)
        && !host.eq_ignore_ascii_case("github.com")
        && let Some((scope, key)) = parse_jira_key(key, case)
    {
        let host = host.to_ascii_lowercase();
        return Some(Issue {
            tracker: Tracker::Jira,
            url: Some(format!("https://{host}/browse/{key}")),
            host: Some(host),
            scope,
            key,
        });
    }
    if !s.contains('/')
        && !s.contains('#')
        && !s.contains("://")
        && let Some((scope, key)) = parse_jira_key(s, case)
    {
        return Some(Issue { tracker: Tracker::Jira, host: None, scope, key, url: None });
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub host: String,
    pub path: String,
}

pub fn parse_remote(url: &str) -> Option<Remote> {
    let url = url.trim();
    if url.is_empty() || url.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    let (host, path) = match url.split_once("://") {
        Some((scheme, rest)) => {
            if scheme.is_empty()
                || scheme.eq_ignore_ascii_case("file")
                || !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            {
                return None;
            }
            let (authority, path) = rest.split_once('/')?;
            let host_port = authority.rsplit('@').next()?;
            let (host, _) = parse_host_header(host_port)?;
            (host, path)
        }
        None => {
            let (left, path) = url.split_once(':')?;
            if left.is_empty() || left.contains('/') {
                return None;
            }
            let raw_host = left.rsplit('@').next()?;
            let (host, None) = parse_host_header(raw_host)? else {
                return None;
            };
            (host, path)
        }
    };
    if !is_tracker_host(&host) {
        return None;
    }
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).trim_end_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 2 || (host == "github.com" && parts.len() != 2) || !parts.iter().all(|p| path_segment(p)) {
        return None;
    }
    Some(Remote { host, path: parts.join("/") })
}

pub fn pr_refs(text: &str) -> Vec<(String, String, u64)> {
    let mut out: Vec<(String, String, u64)> = Vec::new();
    for (i, m) in text.match_indices("github.com/") {
        if !at_host_start(&text[..i]) {
            continue;
        }
        let rest = &text[i + m.len()..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.')))
            .unwrap_or(rest.len());
        let parts: Vec<&str> = rest[..end].split('/').collect();
        if let [owner, repo, "pull", n, ..] = parts.as_slice()
            && gh_name(owner)
            && gh_name(repo)
            && let Some(n) = n.trim_end_matches('.').parse::<u64>().ok().filter(|n| (1..=i32::MAX as u64).contains(n))
            && !out.iter().any(|(o, r, k)| o.eq_ignore_ascii_case(owner) && r.eq_ignore_ascii_case(repo) && *k == n)
        {
            out.push((owner.to_string(), repo.to_string(), n));
        }
    }
    out
}

pub fn at_host_start(before: &str) -> bool {
    let before = before.strip_suffix("www.").unwrap_or(before);
    before.ends_with("://")
        || before
            .chars()
            .last()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_' | '@')))
}
