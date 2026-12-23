use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

use super::{Component, ComponentAction, ComponentId, installed_drawbar, routed};
use crate::release::{self, Version};
use crate::unridden::{hex, machine};
use crate::wf::Wf;

const AUTHORITY: &str = "components.drawbar.authorization";
const LAST: &str = "components.drawbar.result";
const REPO: &str = "OttoOps/drawbar";
const EXPIRES: Duration = Duration::from_secs(600);
const PROBE: Duration = Duration::from_secs(4);
const FAILED: &str = "Drawbar could not verify or apply this release. Check your GitHub login and run drawbar doctor.";
const STALE: &str = "Drawbar changed or the review expired. Check again and review a new plan.";
const PENDING: &str = "Drawbar has an interrupted update. Run ~/.local/opt/drawbar/drawbar update to finish it.";
const UNHEALTHY: &str = "Drawbar is installed but needs attention. Run ~/.local/opt/drawbar/drawbar doctor.";
const REFUSED: &str = "Host approval was declined or the desktop prompt was unavailable. No change was authorized.";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DrawbarSettings {
    pub capable: bool,
    pub busy: bool,
    pub result: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Request {
    Preview { version: String },
    Apply { id: String },
    Cancel { id: String },
    Automatic { enabled: bool },
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DrawbarReview {
    pub id: String,
    pub version: String,
    pub changes: Vec<String>,
}

pub(crate) struct Plan {
    review: DrawbarReview,
    created: Instant,
    source: String,
    action: Action,
}

enum Action {
    Install { _work: TempDir, exe: PathBuf, sha: String, native: String },
    Update { before: Identity },
}

#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Identity {
    machine: String,
    binary: PathBuf,
    sha: String,
    routes: Vec<String>,
    version: String,
    source: String,
}

#[derive(Default)]
pub(super) struct Inventory {
    pub(super) version: Option<Version>,
    pub(super) routes: Vec<String>,
    pub(super) identity: Option<Identity>,
    external: bool,
    pending: bool,
}

fn program(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.kill_on_drop(true).stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).env_clear();
    for key in [
        "HOME",
        "PATH",
        "USER",
        "LANG",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "GH_CONFIG_DIR",
        "GIT_CONFIG_GLOBAL",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTPS_PROXY",
        "NO_PROXY",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("GH_PROMPT_DISABLED", "1").env("GH_HOST", "github.com");
    if let Some(home) = crate::platform::home_dir() {
        cmd.current_dir(home);
    }
    cmd
}

async fn output(command: &mut Command, deadline: Duration) -> Result<(bool, Vec<u8>)> {
    timeout(deadline, async {
        let mut child = command.spawn()?;
        let mut data = Vec::new();
        child.stdout.take().context("missing output")?.take(262145).read_to_end(&mut data).await?;
        ensure!(data.len() <= 262144, "oversized result");
        Ok((child.wait().await?.success(), data))
    })
    .await?
}

fn valid_sha(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

async fn digest(file: &Path) -> Result<String> {
    let meta = tokio::fs::symlink_metadata(file).await?;
    ensure!(meta.is_file() && meta.len() <= 128 * 1024 * 1024, "unexpected executable");
    let mut reader = tokio::fs::File::open(file).await?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 65536];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            return Ok(hex(&hash.finalize()));
        }
        hash.update(&buf[..n]);
    }
}

async fn capability(binary: &Path, expected: &Version) -> Result<()> {
    let (ok, bytes) = output(program(binary).args(["components", "--json"]), PROBE).await?;
    let value: Value = serde_json::from_slice(&bytes)?;
    let capabilities = value["capabilities"].as_array().context("no capabilities")?;
    ensure!(
        ok && value["schema"] == 1
            && value["version"] == expected.to_string()
            && ["install-plan", "strict-update", "bound-source", "doctor"]
                .iter()
                .all(|c| capabilities.contains(&json!(c))),
        "unsupported Drawbar"
    );
    Ok(())
}

fn present(path: &Path) -> bool {
    !matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

pub(super) async fn inventory() -> Inventory {
    let Some(home) = crate::platform::home_dir() else {
        return Inventory { external: true, ..Inventory::default() };
    };
    let path = installed_drawbar(&home);
    let external = std::env::var_os("PATH").is_some_and(|dirs| {
        std::env::split_paths(&dirs)
            .map(|dir| dir.join("drawbar"))
            .find(|p| crate::platform::is_executable(p))
            .is_some_and(|found| path.as_ref().is_none_or(|target| !super::resolves_to(&found, target)))
    });
    let Some(path) = path else {
        return Inventory {
            external: external
                || present(&home.join(".local/opt/drawbar/drawbar"))
                || present(&home.join(".local/bin/drawbar")),
            ..Inventory::default()
        };
    };
    let routes: Vec<_> = ["git", "cargo", "browser-lane", "boat"]
        .into_iter()
        .filter(|name| routed(name, &path))
        .map(String::from)
        .collect();
    let version = output(program(&path).arg("--version").env_clear(), PROBE)
        .await
        .ok()
        .filter(|(ok, _)| *ok)
        .and_then(|(_, out)| Version::parse(std::str::from_utf8(&out).ok()?.strip_prefix("drawbar ")?))
        .filter(|v| v.pre.is_none());
    let pending = present(&home.join(".local/opt/drawbar/update.pending"));
    let identity = async {
        let v = version.as_ref()?;
        if external || pending || !super::resolves_to(&home.join(".local/bin/git"), &path) {
            return None;
        }
        capability(&path, v).await.ok()?;
        Some(Identity {
            machine: machine(),
            binary: path.clone(),
            sha: digest(&path).await.ok()?,
            routes: routes.clone(),
            version: v.to_string(),
            source: ComponentId::Drawbar.source().ok()?,
        })
    }
    .await;
    Inventory { external: external || version.is_none(), version, routes, identity, pending }
}

fn platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-musl"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-musl"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        _ => None,
    }
}

impl Inventory {
    fn absent(&self) -> bool {
        self.version.is_none() && !self.external && !self.pending
    }

    pub(super) fn describe(&self, wf: &Wf, tool: &mut Component) -> DrawbarSettings {
        let capable = self.identity.is_some();
        tool.automatic = self.identity.as_ref().is_some_and(|identity| wf.authorized(identity));
        if self.pending {
            tool.block(PENDING);
        } else if self.external {
            tool.block("Drawbar is externally managed or its installation is incomplete. Check it on the host.");
        } else if platform().is_none() {
            tool.block("Drawbar has no supported installer for this platform.");
        } else if tool.action == ComponentAction::Update {
            if self.absent() {
                tool.action = ComponentAction::Install;
                tool.reason = Some(
                    "Optional. Review changes to Git and build routing before approving them on this host.".into(),
                );
            } else if !capable {
                tool.block(
                    "Inspan can't update this Drawbar. Its updater lacks verified support, or ~/.local/bin/git doesn't \
                     use Drawbar. Run drawbar update on the host.",
                );
            }
        }
        DrawbarSettings {
            capable,
            busy: wf.drawbar_plan.try_lock().is_err(),
            result: wf.store.meta_get(LAST).ok().flatten(),
        }
    }
}

async fn download(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= limit - data.len(), "release too large");
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

async fn bootstrap(source: &str, version: &Version) -> Result<(Action, Vec<String>)> {
    let target = platform().context("unsupported platform")?;
    let tag = version.tag();
    let stem = format!("drawbar-{version}-{target}");
    let name = format!("{stem}.tar.gz");
    let base = format!("{source}/download/{tag}");
    let client = release::client(source, true)?;
    let sums = download(&client, &format!("{base}/SHA256SUMS"), 1024 * 1024).await?;
    let archive = download(&client, &format!("{base}/{name}"), 64 * 1024 * 1024).await?;
    crate::upgrade::verify_sum(&archive, std::str::from_utf8(&sums)?, &name)?;
    let work = tempfile::Builder::new().prefix("inspan-drawbar-").tempdir()?;
    crate::platform::private_dir(work.path())?;
    let file = work.path().join(name);
    tokio::fs::write(&file, archive).await?;
    let (signed, _) = output(
        program(Path::new("gh")).args(["attestation", "verify"]).arg(&file).args([
            "-R",
            REPO,
            "--source-ref",
            &format!("refs/tags/{tag}"),
            "--signer-workflow",
            &format!("{REPO}/.github/workflows/release.yml"),
        ]),
        Duration::from_secs(60),
    )
    .await?;
    ensure!(signed, "attestation required");
    let exe = work.path().join("drawbar");
    let dest = std::fs::OpenOptions::new().create_new(true).write(true).open(&exe)?;
    let unpacked = program(Path::new("/usr/bin/tar"))
        .arg("-xOzf")
        .arg(&file)
        .arg("--")
        .arg(format!("{stem}/drawbar"))
        .stdout(dest)
        .status()
        .await?;
    ensure!(unpacked.success(), "missing drawbar executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700))?;
    }
    let sha = digest(&exe).await?;
    capability(&exe, version).await?;
    let (ok, bytes) = output(program(&exe).args(["install", "--plan", "--json"]), Duration::from_secs(30)).await?;
    let response: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        ok && response["schema"] == 1
            && response["operation"] == "install"
            && response["status"] == "planned"
            && response["version"] == version.to_string()
            && response["targetSha256"] == sha,
        "no valid plan"
    );
    let native = response["id"].as_str().filter(|s| valid_sha(s)).context("plan identifier")?.to_owned();
    let changes: Vec<String> = serde_json::from_value(response["changes"].clone())?;
    ensure!(
        !changes.is_empty()
            && changes.len() <= 40
            && changes.iter().all(|s| { s.len() <= 256 && !s.chars().any(char::is_control) }),
        "invalid installation changes"
    );
    Ok((Action::Install { _work: work, exe, sha, native }, changes))
}

fn desktop(text: &str) -> Option<Command> {
    if cfg!(target_os = "linux") {
        let mut cmd = program(Path::new("/usr/bin/zenity"));
        for key in ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.args([
            "--question",
            "--no-markup",
            "--default-cancel",
            "--title=Inspan · Drawbar",
            "--ok-label=Approve",
            "--cancel-label=Cancel",
            "--width=530",
            "--text",
            text,
        ]);
        Some(cmd)
    } else if cfg!(target_os = "macos") {
        let mut cmd = program(Path::new("/usr/bin/osascript"));
        cmd.args(["-e", "on run argv", "-e",
            r#"display dialog (item 1 of argv) with title "Inspan · Drawbar" buttons {"Cancel", "Approve"} default button "Cancel" cancel button "Cancel""#,
            "-e", "end run", "--", text]);
        Some(cmd)
    } else {
        None
    }
}

async fn confirm(title: &str, changes: &[String]) -> Result<(), &'static str> {
    let text = format!("{title}\n\n{}\n\nApprove only if you requested this from Inspan Settings.", changes.join("\n"));
    let mut cmd = desktop(&text).ok_or(REFUSED)?;
    match output(&mut cmd, Duration::from_secs(120)).await {
        Ok((true, _)) => Ok(()),
        _ => Err(REFUSED),
    }
}

fn updating(before: Identity, version: &Version) -> (Action, Vec<String>) {
    let changes = vec![
        format!("Update Drawbar {} to {version} using its verified release.", before.version),
        "Refresh existing lane files and user services. Restart drawbard if it is running.".into(),
        "Keep Git and build routing, upload permissions and pool settings. Run Drawbar doctor.".into(),
    ];
    (Action::Update { before }, changes)
}

impl Plan {
    fn new(source: String, target: &Version, (action, changes): (Action, Vec<String>)) -> Self {
        Self {
            review: DrawbarReview { id: crate::board::random_id(), version: target.to_string(), changes },
            source,
            action,
            created: Instant::now(),
        }
    }

    async fn execute(&self, wf: &Wf, unattended: bool) -> Result<Identity, &'static str> {
        let _admission = wf.drain.admit().ok_or("Inspan is restarting. Try again after the restart.")?;
        let version = &self.review.version;
        let current = inventory().await;
        if self.created.elapsed() >= EXPIRES
            || !wf.drawbar_offered(version)
            || ComponentId::Drawbar.source().as_ref().ok() != Some(&self.source)
        {
            return Err(STALE);
        }
        let mut cmd = match &self.action {
            Action::Install { exe, sha, native, .. } => {
                if unattended || !current.absent() || digest(exe).await.as_ref().ok() != Some(sha) {
                    return Err(STALE);
                }
                let mut cmd = program(exe);
                cmd.args(["install", "--apply-plan", native, "--json"]);
                cmd
            }
            Action::Update { before } => {
                if current.identity.as_ref() != Some(before) || (unattended && !wf.authorized(before)) {
                    return Err(STALE);
                }
                let mut cmd = program(&before.binary);
                cmd.args([
                    "update",
                    "--require-attestation",
                    "--json",
                    "--from-sha256",
                    &before.sha,
                    "--version",
                    version,
                ])
                .env("DRAWBAR_RELEASES_URL", &self.source);
                cmd
            }
        };
        let (ok, bytes) = output(&mut cmd, Duration::from_secs(900)).await.map_err(|_| {
            "Drawbar did not return an outcome. Check the installed version and run Drawbar doctor before retrying."
        })?;
        let message: Value = serde_json::from_slice(&bytes).map_err(|_| FAILED)?;
        if message["schema"] != 1 {
            return Err(FAILED);
        }
        match message["status"].as_str() {
            Some("pending") => return Err(PENDING),
            Some("unhealthy" | "incomplete") => return Err(UNHEALTHY),
            Some("installed") if ok => {}
            _ => return Err(FAILED),
        }
        let after = inventory().await.identity.ok_or(UNHEALTHY)?;
        if &after.version != version {
            return Err(UNHEALTHY);
        }
        match &self.action {
            Action::Update { before } => {
                if message["operation"] != "update"
                    || message["target"] != *version
                    || message["installedVersion"] != *version
                    || message["attestationVerified"] != true
                    || after.routes != before.routes
                    || after.binary != before.binary
                    || after.machine != before.machine
                {
                    return Err(UNHEALTHY);
                }
            }
            Action::Install { sha, native, .. } => {
                if message["operation"] != "install" || message["id"] != *native || &after.sha != sha {
                    return Err(UNHEALTHY);
                }
                let (_, report) = output(program(&after.binary).args(["doctor", "--json"]), Duration::from_secs(90))
                    .await
                    .map_err(|_| UNHEALTHY)?;
                let health: Value = serde_json::from_slice(&report).map_err(|_| UNHEALTHY)?;
                if health["version"] != *version || health["counts"]["fail"] != 0 {
                    return Err(UNHEALTHY);
                }
            }
        }
        Ok(after)
    }
}

impl Wf {
    fn authorized(&self, current: &Identity) -> bool {
        self.store.meta_get(AUTHORITY).ok().flatten().and_then(|v| serde_json::from_str::<Identity>(&v).ok()).as_ref()
            == Some(current)
    }

    fn authorize(&self, who: &Identity) -> Result<(), &'static str> {
        let value = serde_json::to_string(who).map_err(|_| FAILED)?;
        self.store.meta_set(AUTHORITY, &value).map_err(|_| "Could not save permission for Drawbar updates.")?;
        Ok(())
    }

    fn drawbar_offered(&self, version: &str) -> bool {
        let last = ComponentId::Drawbar.last(self);
        !release::check_disabled(self.config().update_check)
            && last.fresh()
            && last.success.is_some_and(|c| c.latest == version)
            && Version::parse(version).is_some_and(|v| v.pre.is_none() && v.to_string() == version)
    }

    async fn apply_drawbar(&self, plan: Plan, unattended: bool) -> Result<(), &'static str> {
        let carry = matches!(&plan.action, Action::Update { before } if self.authorized(before));
        self.store
            .meta_set(
                LAST,
                "Drawbar is updating. If this message persists, check the installation with drawbar doctor.",
            )
            .map_err(|_| FAILED)?;
        let result = plan.execute(self, unattended).await;
        let receipt = match &result {
            Ok(identity) => format!("Drawbar {} passed its installation checks.", identity.version),
            Err(error) => error.to_string(),
        };
        self.store.meta_set(LAST, &receipt).map_err(|_| FAILED)?;
        let after = result?;
        if carry {
            self.authorize(&after)?;
        }
        Ok(())
    }

    pub(crate) async fn drawbar_action(&self, request: Request) -> Result<Option<DrawbarReview>, &'static str> {
        let mut pending = self.drawbar_plan.try_lock().map_err(|_| "Drawbar is busy. Check again when it finishes.")?;
        match request {
            Request::Preview { version } => {
                if !self.drawbar_offered(&version) {
                    return Err(STALE);
                }
                let version = Version::parse(&version).ok_or(STALE)?;
                let source = ComponentId::Drawbar.source().map_err(|_| FAILED)?;
                let current = inventory().await;
                let action = if current.absent() {
                    timeout(Duration::from_secs(150), bootstrap(&source, &version)).await.ok().and_then(Result::ok)
                        .ok_or("Drawbar could not supply a verified installation plan. Check GitHub access and release support. Existing tools were left alone.")?
                } else if current.version.as_ref().is_some_and(|v| v < &version) {
                    updating(current.identity.ok_or(STALE)?, &version)
                } else {
                    return Err(STALE);
                };
                let plan = Plan::new(source, &version, action);
                let view = plan.review.clone();
                let wake = self.me.clone();
                let id = view.id.clone();
                *pending = Some(plan);
                tokio::spawn(async move {
                    tokio::time::sleep(EXPIRES).await;
                    let Some(wf) = wake.upgrade() else { return };
                    let mut plan = wf.drawbar_plan.lock().await;
                    if plan.as_ref().is_some_and(|p| p.review.id == id) {
                        plan.take();
                    }
                });
                return Ok(Some(view));
            }
            Request::Cancel { id } => {
                if pending.as_ref().is_some_and(|p| p.review.id == id) {
                    pending.take();
                }
            }
            Request::Apply { id } => {
                if pending.as_ref().is_none_or(|p| p.review.id != id || p.created.elapsed() >= EXPIRES) {
                    return Err(STALE);
                }
                let plan = pending.take().ok_or(STALE)?;
                if !self.drawbar_offered(&plan.review.version) {
                    return Err(STALE);
                }
                confirm(&format!("Approve Drawbar {} on {}?", plan.review.version, machine()), &plan.review.changes)
                    .await?;
                self.apply_drawbar(plan, false).await?;
            }
            Request::Automatic { enabled: false } => {
                self.store.meta_del(AUTHORITY).map_err(|_| FAILED)?;
            }
            Request::Automatic { enabled: true } => {
                let current = inventory().await.identity.ok_or(STALE)?;
                confirm(&format!("Allow automatic Drawbar updates on {}?", machine()), &[
                    format!("Start from the current Drawbar {} installation.", current.version),
                    "Install future verified releases of Drawbar without another prompt when release checks are on.".into(),
                    "Keep existing routing and policy. Refresh user services and run doctor after each update.".into(),
                ]).await?;
                if inventory().await.identity.as_ref() != Some(&current) {
                    return Err(STALE);
                }
                self.authorize(&current)?;
            }
        }
        Ok(None)
    }

    pub(super) async fn update_drawbar_if_enabled(&self) {
        if self.store.meta_get(AUTHORITY).ok().flatten().is_none() || self.update_busy() {
            return;
        }
        let Ok(mut pending) = self.drawbar_plan.try_lock() else { return };
        if pending.as_ref().is_some_and(|p| p.created.elapsed() < EXPIRES) {
            return;
        }
        pending.take();
        let Some(release) = ComponentId::Drawbar.last(self).success.and_then(|c| c.version()) else { return };
        if !self.drawbar_offered(&release.to_string()) {
            return;
        }
        let Inventory { identity: Some(before), version: Some(installed), .. } = inventory().await else { return };
        if release <= installed || !self.authorized(&before) {
            return;
        }
        let plan = Plan::new(before.source.clone(), &release, updating(before, &release));
        if let Err(reason) = self.apply_drawbar(plan, true).await {
            tracing::warn!("Drawbar automatic update: {reason}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unattended_permission_binds_the_user_installation_release_host_and_routing() {
        let first = Identity {
            machine: "desktop".into(),
            binary: PathBuf::from("opt/drawbar"),
            sha: "a".repeat(64),
            version: "0.40.0".into(),
            routes: vec!["git".into()],
            source: "https://example.invalid/drawbar".into(),
        };
        let saved = serde_json::to_value(&first).unwrap();
        for (field, replacement) in [
            ("machine", json!("other")),
            ("binary", json!("other/drawbar")),
            ("version", json!("0.41.0")),
            ("routes", json!(["git", "cargo"])),
            ("sha", json!("b".repeat(64))),
            ("source", json!("https://example.invalid/mirror")),
        ] {
            let mut changed = saved.clone();
            changed[field] = replacement;
            assert!(first != serde_json::from_value(changed).unwrap(), "{field}");
        }
    }

    #[test]
    fn desktop_confirmation_never_interpolates_plan_text_into_a_program() {
        let text = "a \"quoted\" argument\nwith another line";
        if let Some(cmd) = desktop(text) {
            let args: Vec<_> = cmd.as_std().get_args().collect();
            assert_eq!(args.last().and_then(|arg| arg.to_str()), Some(text));
            assert!(args[..args.len() - 1].iter().all(|a| !a.to_string_lossy().contains(text)));
        }
    }
}
