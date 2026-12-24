use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, ensure};
use jiff::SignedDuration;
use serde::{Deserialize, Serialize};
use tokio::time::{sleep, timeout};

use crate::release::{self, Checked, Version};
use crate::unridden_run::UnriddenServer;
use crate::wf::Wf;

pub(crate) mod drawbar;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ComponentId {
    Inspan,
    Sidepull,
    Drawbar,
}

impl ComponentId {
    fn key(self) -> &'static str {
        match self {
            Self::Inspan => "component.inspan",
            Self::Sidepull => "component.sidepull",
            Self::Drawbar => "component.drawbar",
        }
    }

    fn source(self) -> Result<String> {
        let (key, url) = match self {
            Self::Inspan => return release::releases_url(),
            Self::Sidepull => ("INSPAN_SIDEPULL_RELEASES_URL", "https://github.com/OttoOps/sidepull/releases"),
            Self::Drawbar => ("INSPAN_DRAWBAR_RELEASES_URL", "https://github.com/OttoOps/drawbar/releases"),
        };
        let Some(mirror) = std::env::var(key).ok().filter(|v| !v.is_empty()) else {
            ensure!(release::releases_url()? == release::RELEASES, "no companion mirror configured");
            return Ok(url.into());
        };
        release::checked_releases(&mirror)
    }

    fn last(self, wf: &Wf) -> Discovery {
        wf.store.meta_get(self.key()).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn record(self, wf: &Wf, version: Option<&Version>) {
        if let Err(e) = wf.store.meta_update(self.key(), |value| {
            let mut state: Discovery = value.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
            state.record(version);
            Some(Some(serde_json::to_string(&state).expect("release metadata")))
        }) {
            tracing::warn!(?self, "could not save the last component check: {e}");
        }
    }

    async fn check(self, wf: &Wf) {
        let result = async {
            let v = release::latest(&self.source()?).await?;
            ensure!(v.pre.is_none(), "expected a stable release");
            Ok::<_, anyhow::Error>(v)
        }
        .await;
        if release::check_disabled(wf.config().update_check) {
            return;
        }
        self.record(wf, result.as_ref().ok());
        if self == Self::Inspan
            && let Ok(version) = result
        {
            wf.release_found(version);
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Discovery {
    success: Option<Checked>,
    failed: bool,
}

impl Discovery {
    fn record(&mut self, version: Option<&Version>) {
        if let Some(v) = version {
            self.success = Some(Checked::now(v));
        }
        self.failed = version.is_none();
    }

    fn fresh(&self) -> bool {
        !self.failed && self.success.as_ref().is_some_and(|c| c.fresh(SignedDuration::from_hours(1)))
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ComponentAction {
    Current,
    Paired,
    Install,
    Update,
    Blocked,
    Unavailable,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Component {
    id: ComponentId,
    installed: Option<String>,
    running: Option<String>,
    required: Option<String>,
    latest: Option<String>,
    checked_at: Option<String>,
    action: ComponentAction,
    automatic: bool,
    reason: Option<String>,
    error: Option<String>,
}

impl Component {
    fn from_check(id: ComponentId, check: Discovery, enabled: bool, installed: Option<Version>) -> Self {
        let fresh = check.fresh();
        let latest = check.success.as_ref().and_then(Checked::version).filter(|v| v.pre.is_none());
        let (action, reason, error) = if !enabled {
            (ComponentAction::Unavailable, Some("Release checks are off.".into()), None)
        } else if check.failed {
            (
                ComponentAction::Unavailable,
                None,
                Some("Release check failed. Check your connection and try again.".into()),
            )
        } else if latest.is_none() {
            (ComponentAction::Unavailable, Some("Check for releases to see what's available.".into()), None)
        } else if !fresh {
            (ComponentAction::Unavailable, None, Some("This check is over an hour old. Check again.".into()))
        } else if id == ComponentId::Sidepull {
            (ComponentAction::Paired, None, None)
        } else if latest > installed {
            (ComponentAction::Update, None, None)
        } else {
            (ComponentAction::Current, None, None)
        };
        Self {
            id,
            installed: installed.map(|v| v.to_string()),
            running: None,
            required: None,
            latest: latest.map(|v| v.to_string()),
            checked_at: check.success.map(|c| c.checked_at),
            action,
            automatic: false,
            reason,
            error,
        }
    }

    fn pair(&mut self, required: &str, server: UnriddenServer, needs_repair: bool) {
        let newer = self.latest.as_deref().and_then(Version::parse) > Version::parse(required);
        self.reason = Some(if needs_repair || self.installed.as_deref().is_some_and(|v| v != required) {
            "Local needs repair. Open Decisions & provider to restore the worker required by Inspan.".into()
        } else if self.action != ComponentAction::Paired {
            return;
        } else if newer && server == UnriddenServer::Python {
            format!("The Python server stays on Sidepull {required}. Newer releases are for the linked server.")
        } else if newer {
            "Waiting for a compatible Inspan release. The worker updates with Inspan.".into()
        } else {
            "The worker version is selected by Inspan. Manage local models in Decisions & provider.".into()
        });
    }

    fn block(&mut self, reason: &str) {
        self.action = ComponentAction::Blocked;
        self.reason = Some(reason.into());
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Components {
    machine: String,
    user: String,
    checks_enabled: bool,
    components: Vec<Component>,
    routes: Vec<String>,
    drawbar: drawbar::DrawbarSettings,
}

fn resolves_to(path: &Path, target: &Path) -> bool {
    path.canonicalize().is_ok_and(|resolved| resolved == target)
}

fn routed(command: &str, target: &Path) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(command))
            .find(|p| crate::platform::is_executable(p))
            .is_some_and(|path| resolves_to(&path, target))
    })
}

fn installed_drawbar(home: &Path) -> Option<PathBuf> {
    let path = home.canonicalize().ok()?.join(".local/opt/drawbar/drawbar");
    if !resolves_to(&path, &path) || !resolves_to(&home.join(".local/bin/drawbar"), &path) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = path.metadata().ok()?;
        if meta.uid() != home.metadata().ok()?.uid() || meta.mode() & 0o022 != 0 {
            return None;
        }
    }
    crate::platform::is_executable(&path).then_some(path)
}

fn owner() -> String {
    ["USER", "USERNAME"]
        .iter()
        .find_map(|key| {
            std::env::var(key).ok().filter(|v| !v.is_empty() && v.len() < 128 && !v.chars().any(char::is_control))
        })
        .unwrap_or_else(|| "service account".to_owned())
}

async fn installed_host(wf: &Wf) -> Option<Version> {
    let Some(u) = wf.updater() else { return Some(Version::current()) };
    if !std::fs::symlink_metadata(&u.exe).ok()?.is_file() {
        return None;
    }
    if cfg!(target_os = "linux") && std::env::current_exe().is_ok_and(|here| here == u.exe) {
        return Some(Version::current());
    }
    let report = timeout(Duration::from_secs(3), crate::upgrade::reported_version(&u.exe)).await.ok()?.ok()?;
    let (_, version) = report.split_once(' ')?;
    Version::parse(version).filter(|v| crate::upgrade::reports_version(&report, v))
}

impl Wf {
    pub(crate) fn component_offered(&self, version: &Version) -> bool {
        let discovery = ComponentId::Inspan.last(self);
        !release::check_disabled(self.config().update_check)
            && discovery.fresh()
            && !self.unridden().is_some_and(|m| m.testing_pair())
            && version > &Version::current()
            && version.pre.is_none()
            && discovery.success.and_then(|c| c.version()).as_ref() == Some(version)
    }

    pub(crate) fn host_checked(&self, version: Option<&Version>) {
        ComponentId::Inspan.record(self, version);
    }

    pub(crate) async fn check_components(&self, include_host: bool) {
        if release::check_disabled(self.config().update_check) {
            return;
        }
        let _guard = self.checking_components.lock().await;
        if release::check_disabled(self.config().update_check) {
            return;
        }
        tokio::join!(
            async {
                if include_host {
                    ComponentId::Inspan.check(self).await
                }
            },
            ComponentId::Sidepull.check(self),
            ComponentId::Drawbar.check(self),
        );
    }

    pub(crate) async fn follow_components(&self) {
        let mut config = self.config_changes();
        while config.wait_for(|c| c.update_check).await.is_ok() {
            tokio::select! {
                changed = config.wait_for(|c| !c.update_check) => if changed.is_err() { return; },
                () = async {
                    sleep(Duration::from_secs(5)).await;
                    loop {
                        self.check_components(false).await;
                        if let Some(wf) = self.me.upgrade() {
                            tokio::spawn(async move { wf.update_drawbar_if_enabled().await });
                        }
                        sleep(release::SERVICE_EVERY).await;
                    }
                } => return,
            }
        }
    }

    pub(crate) async fn components(&self) -> Components {
        let config = self.config();
        let enabled = !release::check_disabled(config.update_check);
        let make = |id: ComponentId, v| Component::from_check(id, id.last(self), enabled, v);
        let (installed, tool_info) = tokio::join!(installed_host(self), drawbar::inventory());
        let mut host = make(ComponentId::Inspan, installed);
        host.running = Some(Version::current().to_string());
        host.automatic = config.auto_update;
        if host.installed.is_none() {
            host.block(
                "The installed Inspan executable is missing or unreadable. Check the installation on this host.",
            );
        } else if host.installed != host.running {
            host.block("The running service differs from the installed copy. Finish the restart before updating.");
        } else if host.action == ComponentAction::Update {
            let available = async {
                let Some(u) = self.updater() else { return false };
                u.launcher.unavailable(&u.exe, u.port).await.is_none() && u.launcher.cannot_verify().await.is_none()
            };
            if !timeout(Duration::from_secs(5), available).await.unwrap_or(false) {
                host.block(
                    "This service cannot apply a verified release. Check service ownership and GitHub authentication.",
                );
            }
        }
        let local = self.unridden();
        let server = config.decisions.unridden.effective_server();
        let required = local.as_ref().map_or_else(
            || crate::unridden_pins::Manifest::pinned().runtime(server).version.clone(),
            |m| m.required_version(server).to_owned(),
        );
        let installed = local.as_ref().and_then(|m| m.recorded_version());
        let mut worker = make(ComponentId::Sidepull, installed);
        worker.required = Some(required.clone());
        worker.running = local.as_ref().and_then(|m| m.running_version());
        worker.pair(&required, server, local.as_ref().is_some_and(|m| m.needs_repair(server)));
        if let Some(why) = local.as_ref().and_then(|m| m.catching_up()) {
            worker.reason = Some(why);
        }
        if let Some(manager) = &local
            && manager.checking_pair()
        {
            worker.reason = Some(if manager.deferred_pair() {
                let kept = if manager.checking_local_only() { "runtime" } else { "pair" };
                format!(
                    "{} in Decisions & provider to check the new worker. The previous {kept} is kept until it answers.",
                    manager.deferred_step()
                )
            } else if manager.checking_local_only() {
                "Checking a local decision on the new runtime. The previous runtime is kept until it answers.".into()
            } else {
                "Checking a local decision on the new pair. The previous pair is still available for recovery.".into()
            });
            if host.action == ComponentAction::Update && manager.testing_pair() {
                host.block("Local is checking its new worker. Install another Inspan release when the check finishes.");
            }
        }
        let mut tool = make(ComponentId::Drawbar, tool_info.version.clone());
        let drawbar = tool_info.describe(self, &mut tool);
        Components {
            machine: crate::unridden::machine(),
            user: owner(),
            checks_enabled: enabled,
            components: vec![host, worker, tool],
            routes: tool_info.routes,
            drawbar,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_success_on_failure_and_do_not_offer_downgrades() {
        let mut check = Discovery::default();
        let installed = Version::parse("0.36.2");
        check.record(Version::parse("0.36.1").as_ref());
        let success = check.success.clone();
        check.record(None);
        assert_eq!(success, check.success);
        assert!(!check.fresh());
        let stale = Component::from_check(ComponentId::Drawbar, check, true, installed.clone());
        assert_eq!(stale.action, ComponentAction::Unavailable);
        assert_eq!(stale.latest.as_deref(), Some("0.36.1"));
        assert!(stale.error.is_some());
        let fresh = Discovery { success, failed: false };
        assert_eq!(
            Component::from_check(ComponentId::Drawbar, fresh, true, installed).action,
            ComponentAction::Current
        );
    }

    #[test]
    fn newer_workers_are_informational_even_when_no_worker_is_installed() {
        for installed in [None, Version::parse("0.6.1")] {
            let mut check = Discovery::default();
            check.record(Version::parse("0.10.2").as_ref());
            let worker = Component::from_check(ComponentId::Sidepull, check, true, installed);
            assert_eq!(worker.action, ComponentAction::Paired);
        }
    }

    #[test]
    fn a_worker_that_needs_repair_says_so_whatever_the_release_check_found() {
        let seen = |failed| {
            let mut check = Discovery::default();
            check.record(Version::parse("0.6.1").as_ref());
            check.failed = failed;
            check
        };
        let worker = |case| {
            let (check, enabled) = match case {
                0 => (seen(false), true),
                1 => (seen(false), false),
                2 => (seen(true), true),
                _ => (Discovery::default(), true),
            };
            Component::from_check(ComponentId::Sidepull, check, enabled, Version::parse("0.6.1"))
        };
        for case in 0..4 {
            for (required, needs_repair) in [("0.6.1", true), ("0.7.0", false)] {
                let mut broken = worker(case);
                broken.pair(required, UnriddenServer::Linked, needs_repair);
                assert!(broken.reason.is_some_and(|r| r.starts_with("Local needs repair.")));
                assert_eq!(broken.error, worker(case).error);
            }
            let mut sound = worker(case);
            sound.pair("0.6.1", UnriddenServer::Linked, false);
            if case == 0 {
                assert!(sound.reason.is_some_and(|r| r.starts_with("The worker version is selected")));
            } else {
                assert_eq!(sound.reason, worker(case).reason);
            }
        }
    }

    #[test]
    fn a_newer_worker_waits_for_inspan_only_on_the_linked_server() {
        let reason = |required: &str, server, needs_repair| {
            let mut check = Discovery::default();
            check.record(Version::parse("0.10.3").as_ref());
            let mut worker = Component::from_check(ComponentId::Sidepull, check, true, Version::parse(required));
            worker.pair(required, server, needs_repair);
            worker.reason.unwrap()
        };
        let (linked, python) = (UnriddenServer::Linked, UnriddenServer::Python);
        assert!(reason("0.6.1", linked, false).starts_with("Waiting for a compatible Inspan release."));
        assert!(reason("0.6.1", python, false).starts_with("The Python server stays on Sidepull 0.6.1."));
        assert!(reason("0.10.3", linked, false).starts_with("The worker version is selected by Inspan."));
        assert!(reason("0.6.1", python, true).starts_with("Local needs repair."));
    }
}
