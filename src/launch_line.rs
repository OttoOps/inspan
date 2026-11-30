use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::Value;

use crate::board::{
    Origin, ProjectGithubRepo, Remote, identity_repo, parse_remote, pick_project, project_identity_github_repo,
};
use crate::wf::Wf;

#[derive(Debug, PartialEq, Eq)]
pub enum LaunchLine {
    Resolved { issue: String, project: String },
    Unresolved(String),
}

pub fn shorthand(line: &str) -> Option<(String, u64)> {
    let line = line.trim();
    let (head, number, hashed) = match line.rsplit_once('#') {
        Some((head, n)) => (head, n, true),
        None => line.rsplit_once(char::is_whitespace).map(|(head, n)| (head, n, false))?,
    };
    if number.is_empty() || number.starts_with('0') || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut words: Vec<&str> = head.split_whitespace().collect();
    let spaced = !hashed || head.ends_with(char::is_whitespace);
    let keyword = spaced && words.last().is_some_and(|w| w.eq_ignore_ascii_case("issue"));
    if keyword {
        words.pop();
    } else if !hashed {
        return None;
    }
    let name = words.join(" ");
    let name = name.trim_end_matches(['/', ':']);
    if name.is_empty() || name.contains("://") || name.contains('#') {
        return None;
    }
    Some((name.to_string(), number.parse().ok().filter(|n| *n > 0)?))
}

struct ProjectRemote {
    remote: Remote,
    web: Option<String>,
}

fn web_base(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{}{port}", parsed.scheme(), parsed.host_str()?))
}

fn issue_ref(origin: &ProjectRemote, n: u64) -> String {
    let ProjectRemote { remote, web } = origin;
    if remote.host.eq_ignore_ascii_case("github.com") {
        return format!("{}#{n}", remote.path);
    }
    match web {
        Some(web) => format!("{web}/{}/-/issues/{n}", remote.path),
        None => format!("{}/{}#{n}", remote.host, remote.path),
    }
}

fn names_match(name: &str, project: &Value, repo: Option<&str>) -> bool {
    let same = |s: &str| s.eq_ignore_ascii_case(name);
    project["id"].as_str().is_some_and(same)
        || project["title"].as_str().is_some_and(|t| same(t.trim()))
        || repo.is_some_and(|r| same(r) || r.rsplit('/').next().is_some_and(same))
}

fn project_name(project: &Value) -> String {
    project["title"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .or(project["id"].as_str())
        .unwrap_or_default()
        .trim()
        .to_string()
}

impl Wf {
    async fn project_remote(&self, project: &Value) -> Option<ProjectRemote> {
        if let Some(root) = project["workspaceRoot"].as_str()
            && let Origin::Url(url) = self.remotes.origin_lookup(root).await
        {
            return parse_remote(&url).map(|remote| ProjectRemote { remote, web: web_base(&url) });
        }
        match project_identity_github_repo(project) {
            ProjectGithubRepo::Github(path) => {
                Some(ProjectRemote { remote: Remote { host: "github.com".into(), path }, web: None })
            }
            _ => None,
        }
    }

    pub async fn resolve_launch_line(&self, line: &str) -> Result<LaunchLine> {
        let Some((name, n)) = shorthand(line) else {
            return Ok(LaunchLine::Unresolved("not an issue reference or a project shorthand".into()));
        };
        let projects = self.projects().await?;
        let mut matched: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
        for p in &projects {
            let remote = self.project_remote(p).await;
            let repo = remote.as_ref().map(|r| r.remote.path.clone()).or_else(|| identity_repo(p));
            if names_match(&name, p, repo.as_deref()) {
                let id = p["id"].as_str().unwrap_or_default().to_string();
                matched.insert(id, (project_name(p), remote.map(|r| issue_ref(&r, n))));
            }
        }
        if let Some((key, target)) = self.config().trackers.jira_project(&name)
            && let Some(p) = pick_project(projects, target)
        {
            let id = p["id"].as_str().unwrap_or_default().to_string();
            matched.insert(id, (project_name(&p), Some(format!("{}-{n}", key.to_ascii_uppercase()))));
        }
        let mut found = matched.into_iter();
        Ok(match (found.next(), found.next()) {
            (None, _) => LaunchLine::Unresolved(format!("no T3 project named {name:?}")),
            (Some((id, (_, Some(issue)))), None) => LaunchLine::Resolved { issue, project: id },
            (Some((_, (title, None))), None) => {
                LaunchLine::Unresolved(format!("T3 project {title:?} has no git remote to take issue numbers from"))
            }
            (Some((_, (a, _))), Some((_, (b, _)))) => {
                let more = found.count();
                let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
                LaunchLine::Unresolved(format!("{name:?} matches several T3 projects: {a}, {b}{rest}"))
            }
        })
    }
}
