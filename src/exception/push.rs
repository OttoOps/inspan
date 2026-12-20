use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use super::Outcome;
use crate::board::{PushOrigins, github_remote_path};
use crate::github_app;
use crate::wf::Wf;

#[derive(Debug)]
pub(super) struct Changed(pub &'static str);

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Changed {}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct GithubPush {
    pub repo: String,
    pub branch: String,
    pub head: String,
    pub before: String,
    pub login: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PushReview {
    pub base: String,
    pub commits: u32,
    pub files: u32,
    pub workflows: bool,
}

pub(super) struct Plan {
    pub review: PushReview,
    bare: Bare,
    root: PathBuf,
    push: GithubPush,
}

struct Bare {
    dir: TempDir,
    objects: PathBuf,
}

fn sha(value: &str) -> bool {
    value.len() == 40
        && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && value != "0".repeat(40)
}

fn branch(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    !value.is_empty()
        && value.len() <= 200
        && !matches!(lower.as_str(), "head" | "main" | "master" | "release" | "deploy")
        && !["-", "refs/", "release/", "deploy/"].iter().any(|p| lower.starts_with(p))
        && !value.contains("..")
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
        && lower
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with('.') && !part.ends_with(".lock"))
}

fn matches_origin(url: &str, repo: &str) -> bool {
    let transport = url.split_once("://").map(|(scheme, _)| scheme);
    transport.is_none_or(|s| s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("ssh"))
        && github_remote_path(url).is_some_and(|r| r.eq_ignore_ascii_case(repo))
}

impl GithubPush {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(github_app::split_repo(&self.repo).is_some(), "use a GitHub OWNER/REPO");
        ensure!(
            github_app::is_owner(&self.login) && !self.login.eq_ignore_ascii_case("x-access-token"),
            "name the owner's GitHub login"
        );
        ensure!(branch(&self.branch), "name one non-default working branch");
        ensure!(
            sha(&self.head) && (self.before == "new" || sha(&self.before)) && self.head != self.before,
            "supply a full lowercase commit id and the expected remote id, or new for an absent branch"
        );
        Ok(())
    }

    async fn project_root(&self, wf: &Wf, project: Option<&str>) -> Result<PathBuf> {
        let id = project.ok_or_else(|| anyhow!("GitHub pushes need a T3 project"))?;
        let root = wf
            .project_list()
            .await?
            .into_iter()
            .find(|p| p.id == id && p.active())
            .and_then(|p| p.workspace_root)
            .filter(|s| Path::new(s).is_absolute())
            .ok_or_else(|| anyhow!("this thread needs an active project with a local checkout"))?;
        match wf.remotes.origin_push_urls(&root).await {
            PushOrigins::Unavailable => bail!("could not verify the project's origin push URL"),
            PushOrigins::Urls(urls) if urls.len() == 1 && matches_origin(&urls[0], &self.repo) => {}
            _ => bail!(Changed("The project must push to exactly the reviewed GitHub repository on origin.")),
        };
        Ok(PathBuf::from(root))
    }

    pub(super) async fn prepare(&self, wf: &Wf, project: Option<&str>) -> Result<Plan> {
        self.validate()?;
        let root = self.project_root(wf, project).await?;
        self.prepare_from(&root).await
    }

    async fn prepare_from(&self, root: &Path) -> Result<Plan> {
        self.verify_head(root).await?;
        let bare = Bare::open(root).await?;
        let base = if self.before == "new" {
            let upstream = local_rev(root, "refs/remotes/origin/HEAD")
                .await
                .map_err(|_| anyhow!("Fetch the default branch and set origin/HEAD to review a new branch."))?;
            let (status, base) =
                command_output(bare.git().args(["merge-base", &upstream, &self.head]), Duration::from_secs(15)).await?;
            ensure!(
                status.code() != Some(1),
                Changed("The default branch and the reviewed commit no longer share history.")
            );
            ensure!(status.success() && sha(&base), "could not determine a review base");
            ensure!(base != self.head, Changed("The default branch already contains the reviewed commit."));
            base
        } else {
            self.before.clone()
        };
        ensure!(bare.ancestor(&base, &self.head).await, "only a fast-forward can be approved");
        let range = format!("{base}..{}", self.head);
        let commits = bare.read(&["rev-list", "--count", &range]).await?.parse()?;
        let workflows = !bare
            .read(&["rev-list", "--full-history", "--max-count=1", &range, "--", ".github/workflows/"])
            .await?
            .is_empty();
        let stat = bare
            .read(&["diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--shortstat", &base, &self.head, "--"])
            .await?;
        let files = stat.split_whitespace().next().unwrap_or("0").parse()?;
        let review = PushReview { base, commits, files, workflows };
        Ok(Plan { review, bare, root: root.to_owned(), push: self.clone() })
    }

    fn reference(&self) -> String {
        format!("refs/heads/{}", self.branch)
    }

    async fn verify_head(&self, root: &Path) -> Result<()> {
        let reference = self.reference();
        let tip = read(command("git", root).args([
            "for-each-ref",
            "--count=1",
            "--format=%(objectname) %(refname)",
            "--",
            &reference,
        ]))
        .await?;
        ensure!(
            tip == format!("{} {reference}", self.head),
            Changed("The local branch moved or disappeared. Request approval for the current commit.")
        );
        Ok(())
    }
}

fn command(program: &str, root: &Path) -> Command {
    let mut cmd = if program == "git" { Command::from(crate::platform::git()) } else { Command::new(program) };
    cmd.current_dir(root).env_clear();
    for key in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "SystemRoot",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "GH_CONFIG_DIR",
        github_app::THREAD_ENV,
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "https")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}

const VERIFY_ERROR: &str = "could not verify the GitHub push. Check the local refs and the service's access";

async fn command_output(cmd: &mut Command, timeout: Duration) -> Result<(ExitStatus, String)> {
    let out = async {
        let mut child = cmd.spawn()?;
        let mut bytes = Vec::new();
        child.stdout.take().unwrap().take(8193).read_to_end(&mut bytes).await?;
        ensure!(bytes.len() <= 8192, "command output too long");
        Ok::<_, anyhow::Error>((
            child.wait().await?,
            String::from_utf8(bytes)?.trim_end_matches(['\n', '\r']).to_string(),
        ))
    };
    tokio::time::timeout(timeout, out).await.ok().and_then(Result::ok).ok_or_else(|| anyhow!(VERIFY_ERROR))
}

async fn read(cmd: &mut Command) -> Result<String> {
    let (status, text) = command_output(cmd, Duration::from_secs(15)).await?;
    ensure!(status.success(), VERIFY_ERROR);
    Ok(text)
}

async fn local_rev(root: &Path, reference: &str) -> Result<String> {
    let oid = read(command("git", root).args(["rev-parse", "--verify", "--end-of-options", reference])).await?;
    ensure!(sha(&oid), "expected a local Git commit");
    Ok(oid)
}

impl Bare {
    async fn open(root: &Path) -> Result<Self> {
        ensure!(
            read(command("git", root).args(["rev-parse", "--is-shallow-repository"])).await? == "false",
            "Review requires complete history. Run git fetch --unshallow in the checkout before requesting a push."
        );
        let objects =
            read(command("git", root).args(["rev-parse", "--path-format=absolute", "--git-path", "objects"])).await?;
        let mut paths = std::env::split_paths(&objects);
        let objects = paths
            .next()
            .filter(|p| p.is_absolute() && p.ends_with("objects") && paths.next().is_none())
            .ok_or_else(|| anyhow!("this project needs one local Git object directory"))?;
        let dir = tempfile::tempdir()?;
        read(command("git", dir.path()).args(["init", "--quiet", "--bare", "--template="])).await?;
        Ok(Self { dir, objects })
    }

    fn git(&self) -> Command {
        let mut git = command("git", self.dir.path());
        git.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.objects);
        git
    }

    async fn read(&self, args: &[&str]) -> Result<String> {
        read(self.git().args(args)).await
    }

    async fn ancestor(&self, before: &str, head: &str) -> bool {
        self.read(&["merge-base", "--is-ancestor", before, head]).await.is_ok()
    }
}

impl Plan {
    fn url(&self) -> String {
        format!("https://github.com/{}.git", self.push.repo)
    }

    fn transport(&self) -> Command {
        let mut git = self.bare.git();
        git.args([
            "-c",
            "http.followRedirects=false",
            "-c",
            "credential.helper=",
            "-c",
            "credential.helper=!gh auth git-credential",
            "-c",
            &format!("credential.username={}", self.push.login),
        ]);
        git
    }

    async fn check_remote(&self, git: &mut Command, url: &str) -> Result<(), &'static str> {
        let reference = self.push.reference();
        let refs = read(git.args(["ls-remote", "--symref", url, "HEAD", &reference]))
            .await
            .map_err(|_| "Could not read the GitHub branch. Check network access and repository permissions.")?;
        let mut default = None;
        let mut upstream = None;
        let mut before = None;
        for line in refs.lines() {
            if let Some((value, name)) = line.split_once('\t') {
                if name == "HEAD" {
                    if let Some(branch) = value.strip_prefix("ref: refs/heads/") {
                        default = Some(branch);
                    } else if sha(value) {
                        upstream = Some(value);
                    }
                } else if name == reference {
                    before = Some(value);
                }
            }
        }
        let default = default.ok_or("Could not verify the remote default branch.")?;
        if default.eq_ignore_ascii_case(&self.push.branch) {
            return Err("The default branch cannot be pushed from the board.");
        }
        if before != self.expected() {
            return Err("The GitHub branch changed since the request.");
        }
        if before.is_none() {
            let tip = upstream.ok_or("The remote has no default branch tip.")?;
            if !self.bare.ancestor(&self.review.base, tip).await {
                return Err(
                    "Could not verify the review base. Fetch the remote default branch before requesting a new review.",
                );
            }
        }
        self.push.verify_head(&self.root).await.map_err(|_| "The local branch changed since the request.")
    }

    pub(super) async fn check_login(&self) -> Result<(), &'static str> {
        if github_app::agent_session() || github_app::token_in_env() || crate::agent_github::require_github_app() {
            return Err("Run the board service outside an agent session with the owner's normal GitHub CLI login.");
        }
        let login = read(command("gh", self.bare.dir.path()).args([
            "api",
            "--hostname",
            "github.com",
            "user",
            "--jq",
            ".login",
        ]))
        .await
        .map_err(|_| "The service could not verify the active GitHub CLI login.")?;
        if !login.eq_ignore_ascii_case(&self.push.login) {
            return Err("The active GitHub login does not match the reviewed account.");
        }
        Ok(())
    }

    pub(super) async fn recheck(&self, wf: &Wf, project: Option<&str>) -> Result<(), &'static str> {
        if self.push.project_root(wf, project).await.as_ref().ok() != Some(&self.root) {
            return Err("Could not confirm the reviewed checkout and push target.");
        }
        self.check_remote(&mut self.transport(), &self.url()).await
    }

    fn expected(&self) -> Option<&str> {
        (self.push.before != "new").then_some(&self.push.before)
    }

    fn update<'a>(&self, git: &'a mut Command, url: &str) -> &'a mut Command {
        let reference = self.push.reference();
        git.args([
            "push",
            "--porcelain",
            "--no-follow-tags",
            "--recurse-submodules=no",
            &format!("--force-with-lease={reference}:{}", self.expected().unwrap_or_default()),
            url,
            &format!("{}:{reference}", self.push.head),
        ])
    }

    fn result(&self, success: bool, report: &str) -> Outcome {
        let update = format!("{}:{}", self.push.head, self.push.reference());
        let mut rows = report.lines().filter(|line| line.contains('\t'));
        let Some((flag, row)) = rows.next().and_then(|line| line.split_once('\t')) else { return Outcome::Unconfirmed };
        let Some((target, summary)) = row.split_once('\t') else { return Outcome::Unconfirmed };
        if target != update || rows.next().is_some() {
            return Outcome::Unconfirmed;
        }
        match flag {
            "*" if success && self.expected().is_none() => Outcome::Pushed,
            " " if success && self.expected().is_some() => Outcome::Pushed,
            "=" if success => Outcome::Current,
            "!" if !success && summary.starts_with("[remote rejected]") => {
                Outcome::Rejected("GitHub refused the update. Check repository rules and workflow permissions.")
            }
            "!" if !success && summary.starts_with("[rejected]") => {
                Outcome::Rejected("Git refused the update. Check the remote branch and expected commit.")
            }
            _ => Outcome::Unconfirmed,
        }
    }

    async fn send(&self, git: &mut Command, url: &str) -> Outcome {
        match command_output(self.update(git, url), Duration::from_secs(60)).await {
            Ok((status, report)) => self.result(status.success(), &report),
            Err(_) => Outcome::Unconfirmed,
        }
    }

    pub(super) async fn publish(&self) -> Outcome {
        self.send(&mut self.transport(), &self.url()).await
    }
}

#[cfg(test)]
mod tests;
