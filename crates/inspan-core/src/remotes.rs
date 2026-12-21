use std::process::Stdio;
use std::time::Duration;

use crate::t3::BoxFut;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Url(String),
    Absent,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushOrigins {
    Urls(Vec<String>),
    Absent,
    Unavailable,
}

pub trait Remotes: Send + Sync {
    fn origin<'a>(&'a self, root: &'a str) -> BoxFut<'a, Option<String>>;

    fn origin_lookup<'a>(&'a self, root: &'a str) -> BoxFut<'a, Origin> {
        Box::pin(async move {
            match self.origin(root).await {
                Some(url) => Origin::Url(url),
                None => Origin::Absent,
            }
        })
    }

    fn origin_push_urls<'a>(&'a self, root: &'a str) -> BoxFut<'a, PushOrigins> {
        Box::pin(async move {
            match self.origin_lookup(root).await {
                Origin::Url(url) => PushOrigins::Urls(vec![url]),
                Origin::Absent => PushOrigins::Absent,
                Origin::Unavailable => PushOrigins::Unavailable,
            }
        })
    }

    fn worktree_branches<'a>(&'a self, _root: &'a str) -> BoxFut<'a, Option<Vec<String>>> {
        Box::pin(async { Some(Vec::new()) })
    }
}

pub struct GitRemotes;

impl GitRemotes {
    async fn git_remote_urls(root: &str, push_all: bool) -> PushOrigins {
        let mut args = vec!["-C", root, "remote", "get-url"];
        if push_all {
            args.push("--push");
            args.push("--all");
        }
        args.push("origin");
        let run = tokio::process::Command::from(crate::platform::git())
            .args(&args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(5), run).await else {
            return PushOrigins::Unavailable;
        };
        if out.status.success() {
            let urls: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            return if urls.is_empty() { PushOrigins::Absent } else { PushOrigins::Urls(urls) };
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        if (out.status.code() == Some(2) && stderr.contains("No such remote"))
            || stderr.contains("not a git repository")
        {
            PushOrigins::Absent
        } else {
            PushOrigins::Unavailable
        }
    }
}

impl Remotes for GitRemotes {
    fn origin<'a>(&'a self, root: &'a str) -> BoxFut<'a, Option<String>> {
        Box::pin(async move {
            match self.origin_lookup(root).await {
                Origin::Url(url) => Some(url),
                Origin::Absent | Origin::Unavailable => None,
            }
        })
    }

    fn origin_lookup<'a>(&'a self, root: &'a str) -> BoxFut<'a, Origin> {
        Box::pin(async move {
            match Self::git_remote_urls(root, false).await {
                PushOrigins::Urls(mut urls) => urls.drain(..).next().map_or(Origin::Absent, Origin::Url),
                PushOrigins::Absent => Origin::Absent,
                PushOrigins::Unavailable => Origin::Unavailable,
            }
        })
    }

    fn origin_push_urls<'a>(&'a self, root: &'a str) -> BoxFut<'a, PushOrigins> {
        Box::pin(async move { Self::git_remote_urls(root, true).await })
    }

    fn worktree_branches<'a>(&'a self, root: &'a str) -> BoxFut<'a, Option<Vec<String>>> {
        Box::pin(async move {
            let mut out_branches = Vec::new();
            let refs = tokio::process::Command::from(crate::platform::git())
                .args(["-C", root, "for-each-ref", "--format=%(refname)", "refs/heads"])
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output();
            let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(5), refs).await else {
                return None;
            };
            if !out.status.success() {
                return None;
            }
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some(b) = line.trim().strip_prefix("refs/heads/").filter(|s| !s.is_empty()) {
                    out_branches.push(b.to_string());
                }
            }
            let wt = tokio::process::Command::from(crate::platform::git())
                .args(["-C", root, "worktree", "list", "--porcelain"])
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output();
            let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(5), wt).await else {
                return None;
            };
            if !out.status.success() {
                return None;
            }
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some(b) = line.strip_prefix("branch refs/heads/").map(str::trim).filter(|s| !s.is_empty())
                    && !out_branches.iter().any(|existing| existing == b)
                {
                    out_branches.push(b.to_string());
                }
            }
            Some(out_branches)
        })
    }
}
