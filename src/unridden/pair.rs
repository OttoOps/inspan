use super::*;
use crate::unridden_run::WorkerState;
use anyhow::{bail, ensure};

pub(super) mod skipped;

const PAIR: &str = "paired-update.json";
const HEALTH_MARGIN_SECS: u64 = 60;

#[derive(Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Prepared,
    Testing,
    Deferred,
    Healthy,
    Failed,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pair {
    id: String,
    #[serde(default)]
    armed: bool,
    /// Prepared by the service itself, because the update that brought it here staged no worker. No updater waits
    /// for the result, and there is no previous Inspan to go back to.
    #[serde(default)]
    skipped: bool,
    binary: String,
    target: String,
    previous: Option<String>,
    previous_hash: Option<String>,
    original: Record,
    replacement: RuntimeRecord,
    settings: String,
    health_timeout_secs: u64,
    active: bool,
    phase: Phase,
}

impl Pair {
    fn read(root: &Path) -> Result<Option<Self>> {
        let path = root.join(PAIR);
        let bytes = match std::fs::read(&path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let pair: Pair = serde_json::from_slice(&bytes).context("reading the pending Sidepull update")?;
        for rt in pair.original.runtime.iter().chain(std::iter::once(&pair.replacement)) {
            ensure!(plain(&rt.dir) && runtime_name(&rt.dir), "invalid Sidepull runtime directory");
        }
        Ok(Some(pair))
    }

    fn save(&self, root: &Path) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        std::io::Write::write_all(&mut file, &serde_json::to_vec(self)?)?;
        file.as_file().sync_all()?;
        file.persist(root.join(PAIR))?;
        #[cfg(unix)]
        std::fs::File::open(root)?.sync_all()?;
        Ok(())
    }

    fn next(&self) -> Record {
        Record { runtime: Some(self.replacement.clone()), ..self.original.clone() }
    }

    fn rollback(&mut self, manager: &Manager) -> Result<()> {
        let record = manager.load_record()?;
        if record == self.next() {
            manager.write_record(&self.original)?;
        }
        self.phase = Phase::Failed;
        self.save(&manager.root)
    }
}

fn settings(cfg: &UnriddenRunConfig) -> Result<String> {
    Ok(hex(&Sha256::digest(serde_json::to_vec(cfg)?)))
}

fn failed(stop: Stop) -> anyhow::Error {
    match stop {
        Stop::Failed(error) => error,
        Stop::Cancelled => anyhow!("Sidepull staging was cancelled"),
    }
}

async fn hash(path: &Path) -> Result<String> {
    ensure!(std::fs::symlink_metadata(path)?.is_file(), "expected a regular worker file");
    let (_, actual) = digest(&Job::quiet(), path).await.map_err(failed)?.context("could not read a worker file")?;
    Ok(actual)
}

enum WorkerCheck {
    Matched(serde_json::Value),
    Mismatch(String),
}

impl Manager {
    /// How the worker's files compare with the ones Inspan pins for `server`. A file that can't be read is an error,
    /// since it may still be the right one.
    async fn check_worker(&self, server: UnriddenServer, runtime: &Path, archive: &str) -> Result<WorkerCheck> {
        let pins = self.manifest.runtime(server);
        let worker = pins.workers.iter().find(|w| w.artifact.sha256 == archive).context("unrecognized archive")?;
        let differs = |what: &str| {
            Ok(WorkerCheck::Mismatch(format!("the worker's {what} does not match Sidepull {}", pins.version)))
        };
        let manifest = runtime.join(WORKER_MANIFEST);
        let meta = tokio::fs::symlink_metadata(&manifest).await?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return differs("build metadata");
        }
        let bytes = tokio::fs::read(&manifest).await?;
        if let Some(expected) = &worker.manifest_sha256
            && hex(&Sha256::digest(&bytes)) != *expected
        {
            return differs("build metadata");
        }
        let build: serde_json::Value = serde_json::from_slice(&bytes)?;
        let executable = match build["executable"].as_str() {
            Some(name @ (NATIVE_WORKER | LEGACY_WORKER)) if build["schema_version"] == 2 => {
                runtime.join("worker").join(name)
            }
            _ => return Ok(WorkerCheck::Mismatch("unexpected Sidepull worker layout".into())),
        };
        match tokio::fs::symlink_metadata(&executable).await {
            Ok(file) if file.is_file() => {}
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => return differs("executable"),
        }
        if worker.manifest_sha256.is_some() && build["executable_sha256"] != hash(&executable).await? {
            return differs("executable");
        }
        Ok(WorkerCheck::Matched(build))
    }

    /// Checks the worker's files and, when they differ from the pinned ones, marks the runtime as rejected so the
    /// next install builds another.
    pub(crate) async fn verify_worker(
        &self,
        server: UnriddenServer,
        runtime: &Path,
        archive: &str,
    ) -> Result<serde_json::Value> {
        let checked = self.check_worker(server, runtime, archive).await;
        let why = match checked.context("could not check the Sidepull worker's files. Start Local again to retry")? {
            WorkerCheck::Matched(build) => return Ok(build),
            WorkerCheck::Mismatch(why) => why,
        };
        let marker = runtime.join(REJECTED);
        let repair = format!("{why}. {REPAIR}");
        if let Err(e) = std::fs::write(&marker, &repair)
            && !marker.exists()
        {
            bail!(
                "{why}, and inspan could not mark the runtime for repair: {e}. Check the free disk space and the \
                 permissions of {}, then start Local again",
                runtime.display()
            );
        }
        bail!(repair)
    }

    pub(super) fn retained_for_update(&self, dir: &str) -> bool {
        Pair::read(&self.root).map_or(true, |pending| {
            pending.is_some_and(|pair| {
                (pair.phase != Phase::Failed && pair.replacement.dir == dir)
                    || pair.original.runtime.as_ref().is_some_and(|old| old.dir == dir)
            })
        })
    }

    async fn stage_runtime(&self, job: &Job, plan: &Plan, original: &Record) -> Result<RuntimeRecord> {
        let Some((flavor, archives)) = &plan.runtime else {
            return self.runtime_ready_for(original, plan.server).context("no compatible Sidepull worker");
        };
        job.update(|view| view.total = plan.downloads().iter().map(|a| a.size).sum());
        let mut files = BTreeMap::new();
        let mut base = 0;
        for artifact in archives.artifacts() {
            let path = self.fetch(job, &artifact, base).await.map_err(failed)?;
            base += artifact.size;
            files.insert(artifact.sha256.clone(), path);
        }
        let built = self.build(job, *flavor, archives, &files).await;
        let _ = tokio::fs::remove_dir_all(self.root.join(STAGING).join(job.view().id)).await;
        Ok(built.map_err(failed)?.1)
    }

    pub async fn prepare_pair(
        &self,
        active: bool,
        previous: Option<String>,
        previous_hash: Option<String>,
    ) -> Result<()> {
        if !self.record_path().try_exists()? {
            return Ok(());
        }
        let _folder = self.try_lock().await?.context("a Local install is running. Retry when it finishes")?;
        let job = Job::quiet();
        job.update(|view| view.id = crate::board::random_id());
        self.stage_pair(&job, active, previous, previous_hash, false).await
    }

    /// The caller holds the folder lock.
    async fn stage_pair(
        &self,
        job: &Job,
        active: bool,
        previous: Option<String>,
        previous_hash: Option<String>,
        skipped: bool,
    ) -> Result<()> {
        let original = self.load_record()?;
        let Some(model) = original.active.as_deref() else { return Ok(()) };
        let pin = self.manifest.model(model).context("the new release does not support the active model")?;
        let quant = self.ready_quant(&original, pin).context("the selected weights differ from the new release")?;
        let cfg = self.worker_config();
        ensure!(cfg.server.is_none_or(|s| s == cfg.effective_server()), "the selected Sidepull server is unavailable");
        let (mut plan, mut checked) =
            self.checked_plan(pin, Some(quant.clone()), u64::MAX, true).await.map_err(|e| anyhow!("{e}"))?;
        if plan.runtime.is_none()
            && let Some(rt) = self.runtime_ready_for(&original, plan.server)
            && let WorkerCheck::Mismatch(why) =
                self.check_worker(plan.server, &self.runtime_dir(&rt.dir), &rt.worker).await?
        {
            tracing::warn!("staging another Sidepull runtime: {why}");
            (plan, checked) =
                self.checked_plan(pin, Some(quant.clone()), u64::MAX, false).await.map_err(|e| anyhow!("{e}"))?;
        }
        ensure!(original == checked && !plan.fetch_model, "the selected model changed during staging");
        let replacement = self.stage_runtime(job, &plan, &original).await?;
        let staged = async {
            if let WorkerCheck::Mismatch(why) =
                self.check_worker(plan.server, &self.runtime_dir(&replacement.dir), &replacement.worker).await?
            {
                bail!(why);
            }
            self.check_install(&plan, &original, &cfg.device, cfg.effective_server())
                .await
                .map_err(anyhow::Error::msg)?;
            ensure!(self.load_record()? == original, "Local changed while preparing the update");
            ensure!(!job.cancelled(), "Sidepull staging was cancelled");
            let pair = Pair {
                id: crate::board::random_id(),
                armed: false,
                skipped,
                binary: hash(&std::env::current_exe()?).await?,
                target: env!("CARGO_PKG_VERSION").into(),
                previous,
                previous_hash,
                original: original.clone(),
                replacement: replacement.clone(),
                settings: settings(&cfg)?,
                health_timeout_secs: cfg.startup_timeout_secs + cfg.timeout_secs + HEALTH_MARGIN_SECS,
                active,
                phase: Phase::Prepared,
            };
            pair.save(&self.root)
        }
        .await;
        if staged.is_err() && self.unused_runtimes(&original).contains(&replacement.dir) {
            let _ = tokio::fs::remove_dir_all(self.runtime_dir(&replacement.dir)).await;
        }
        staged
    }

    async fn activate_pair(&self, pair: &mut Pair) -> Result<()> {
        ensure!(hash(&std::env::current_exe()?).await? == pair.binary, "the staged host changed");
        let cfg = self.worker_config();
        ensure!(
            pair.phase != Phase::Prepared || pair.settings == settings(&cfg)?,
            "Local settings changed after staging"
        );
        let now = self.load_record()?;
        let next = pair.next();
        ensure!(now == pair.original || now == next, "Local changed after staging");
        let server = if pair.phase == Phase::Prepared { cfg.effective_server() } else { pair.replacement.server };
        let rt = self.runtime_ready_for(&next, server).context("the staged Sidepull runtime is incomplete")?;
        let platform = self.host.probe(&self.root).await.platform;
        ensure!(
            self.manifest.runtime(server).worker(&platform, rt.flavor).is_some_and(|a| a.sha256 == rt.worker),
            "the staged worker does not match this platform"
        );
        self.verify_worker(server, &self.runtime_dir(&rt.dir), &rt.worker).await?;
        let pin = next.active.as_deref().and_then(|id| self.manifest.model(id)).context("missing active model")?;
        ensure!(self.model_ready(&next, pin), "weights changed after staging");
        pair.phase = if pair.active { Phase::Testing } else { Phase::Deferred };
        pair.save(&self.root)?;
        if now != next {
            ensure!(self.write_record_on(&next, Some(&cfg))?.is_none(), "configuration changed during cutover");
        }
        Ok(())
    }

    /// After an error the caller exits, and the release it goes back to may have no cleanup of its own.
    pub async fn resume_pair(self: &Arc<Self>) -> Result<()> {
        let resumed = self.resume_or_roll_back().await;
        if resumed.is_err() {
            self.clear_unused_runtimes().await;
        }
        resumed
    }

    async fn resume_or_roll_back(self: &Arc<Self>) -> Result<()> {
        let Some(mut pair) = Pair::read(&self.root)? else { return Ok(()) };
        let here = env!("CARGO_PKG_VERSION");
        if pair.previous.as_deref() == Some(here) && pair.target != here {
            if pair.phase != Phase::Prepared {
                let held = self.try_lock().await?.context("Local is busy during rollback")?;
                pair.rollback(self)?;
                std::fs::remove_file(self.root.join(PAIR))?;
                drop(held);
                if pair.active {
                    self.start_worker(&self.worker_config()).await;
                }
            }
            return Ok(());
        }
        if pair.target != here {
            return self.discard_foreign_pair();
        }
        if pair.skipped || pair.phase == Phase::Healthy {
            return Ok(());
        }
        let held = self.try_lock().await?.context("Local is busy during cutover")?;
        if pair.phase == Phase::Failed {
            bail!("the new Sidepull pair failed its health check");
        }
        if let Err(e) = self.activate_pair(&mut pair).await {
            pair.rollback(self)?;
            return Err(e);
        }
        drop(held);
        if pair.active {
            let worker = self.start_worker(&self.worker_config()).await;
            if !matches!(worker.state, WorkerState::Ready | WorkerState::Starting) && !self.deferred_pair() {
                self.finish_pair(false).await?;
                bail!("the staged Sidepull worker did not start");
            }
        } else {
            self.stop_worker().await;
        }
        Ok(())
    }

    fn discard_foreign_pair(&self) -> Result<()> {
        let Some(state) = self.root.parent() else { return Ok(()) };
        if let Some(_no_updater) = crate::upgrade::try_lock_updates(state)? {
            std::fs::remove_file(self.root.join(PAIR)).context("dropping another release's Local update")?;
        }
        Ok(())
    }

    pub(super) fn changing_models(&self) -> Result<(), Refused> {
        let Some(pair) = Pair::read(&self.root)? else { return Ok(()) };
        match pair.phase {
            Phase::Deferred => Err(Refused::Unsupported(format!(
                "{} to finish checking the update before changing installed models.",
                self.deferred_step()
            ))),
            Phase::Failed if pair.skipped => Ok(()),
            Phase::Testing | Phase::Failed => Err(Refused::Unsupported(
                "Local is checking or restoring the previous installation. Try again when it finishes.".into(),
            )),
            Phase::Prepared if pair.armed => Err(Refused::Busy),
            _ => Ok(()),
        }
    }

    pub(super) fn finish_removal(&self) -> Result<(), Refused> {
        if self.deferred_pair() || self.skipped_pair()?.is_some() {
            std::fs::remove_file(self.root.join(PAIR)).context("retiring the pending Local update")?;
        }
        Ok(())
    }

    pub(crate) fn deferred_pair(&self) -> bool {
        Pair::read(&self.root)
            .is_ok_and(|pair| pair.is_some_and(|p| p.target == env!("CARGO_PKG_VERSION") && p.phase == Phase::Deferred))
    }

    /// The step that finishes a deferred check. Only the server its runtime was built for can start it.
    pub(crate) fn deferred_step(&self) -> String {
        self.deferred_server_step().unwrap_or_else(|| "Start Local".into())
    }

    /// That step when the selected server can't start the deferred runtime.
    pub(crate) fn deferred_server_step(&self) -> Option<String> {
        let pair = Pair::read(&self.root).ok()??;
        let waits = pair.target == env!("CARGO_PKG_VERSION")
            && pair.phase == Phase::Deferred
            && !self.pinned_for(&pair.replacement, self.effective_server());
        waits.then(|| {
            format!(
                "Set decisions.unridden.server to \"{}\" and start Local",
                pair.replacement.server.effective().as_str()
            )
        })
    }

    pub(crate) async fn begin_deferred_check(&self) -> Result<bool> {
        if !self.deferred_pair() {
            return Ok(false);
        }
        let _held = self.try_lock().await?.context("Local is busy. Retry when it finishes.")?;
        let Some(mut pair) = Pair::read(&self.root)? else { return Ok(false) };
        ensure!(
            pair.phase == Phase::Deferred
                && pair.target == env!("CARGO_PKG_VERSION")
                && self.load_record()? == pair.next(),
            "Local changed before the first start"
        );
        pair.active = true;
        pair.phase = Phase::Testing;
        pair.save(&self.root)?;
        Ok(true)
    }

    pub(crate) fn built_for(&self, server: UnriddenServer) -> bool {
        self.read_record().runtime.map_or(server == UnriddenServer::Linked, |rt| self.pinned_for(&rt, server))
    }

    pub(crate) async fn postpone_pair(&self) {
        let postponed = async {
            let _held = self.try_lock().await?.context("the Sidepull installation is busy")?;
            let Some(mut pair) = Pair::read(&self.root)? else { return Ok(()) };
            if pair.target == env!("CARGO_PKG_VERSION") && pair.phase == Phase::Testing {
                pair.active = false;
                pair.phase = Phase::Deferred;
                pair.save(&self.root)?;
            }
            Ok::<_, anyhow::Error>(())
        };
        if let Err(e) = postponed.await {
            tracing::error!("could not postpone the Sidepull health check: {e:#}");
        }
    }

    pub(crate) fn checking_pair(&self) -> bool {
        Pair::read(&self.root).is_ok_and(|pair| {
            pair.is_some_and(|p| {
                p.target == env!("CARGO_PKG_VERSION") && matches!(p.phase, Phase::Testing | Phase::Deferred)
            })
        })
    }

    pub(crate) async fn check_pair(self: &Arc<Self>, ok: bool) {
        if let Err(e) = self.finish_pair(ok).await {
            tracing::error!("could not complete the Sidepull update: {e:#}");
            return;
        }
        if let Err(e) = self.recover_pair().await {
            tracing::error!("could not reconcile the Sidepull update: {e:#}");
        }
        self.clear_unused_runtimes().await;
    }

    async fn finish_pair(self: &Arc<Self>, ok: bool) -> Result<()> {
        let _folder = self.try_lock().await?.context("the Sidepull installation is busy")?;
        let Some(mut pair) = Pair::read(&self.root)? else { return Ok(()) };
        if pair.target != env!("CARGO_PKG_VERSION") || !matches!(pair.phase, Phase::Testing | Phase::Deferred) {
            return Ok(());
        }
        let healthy = ok && self.load_record()? == pair.next();
        if healthy && pair.skipped {
            self.retire_skipped(&pair)?;
        } else if healthy {
            pair.phase = Phase::Healthy;
            pair.save(&self.root)?;
        } else {
            let why = self.runtime.failure();
            if pair.skipped {
                self.unload_worker().await;
                pair.rollback(self)?;
                self.skipped_failed(&pair, why);
            } else {
                self.stop_worker().await;
                pair.rollback(self)?;
            }
        }
        Ok(())
    }
}

pub async fn prepare(
    state: &Path,
    config: &Path,
    active: bool,
    previous: Option<String>,
    previous_hash: Option<String>,
) -> Result<()> {
    let cfg = Config::load(config)?;
    let manager = Manager::new(state.join(FOLDER)).bound(watch::channel(Arc::new(cfg)).1);
    manager.prepare_pair(active, previous, previous_hash).await
}

pub(crate) fn installed(state: &Path) -> Result<bool> {
    let manager = Manager::new(state.join(FOLDER));
    Ok(manager.load_record()?.active.is_some())
}

pub(crate) async fn clear_for_downgrade(state: &Path) -> Result<()> {
    let dir = state.join(FOLDER);
    if no_pending_check(&dir)? {
        std::fs::remove_file(dir.join(PAIR)).context("dropping a finished Local update")?;
    }
    Manager::new(dir).clear_unused_runtimes().await;
    Ok(())
}

pub(crate) async fn can_stage(new: &Path) -> Result<bool> {
    let run = tokio::process::Command::new(new)
        .args(["component-worker", "prepare", "--help"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    let status =
        tokio::time::timeout(Duration::from_secs(30), run).await.context("the target Inspan did not answer")?;
    Ok(status?.success())
}

fn no_pending_check(dir: &Path) -> Result<bool> {
    let Some(pair) = Pair::read(dir)? else { return Ok(false) };
    ensure!(
        !matches!(pair.phase, Phase::Deferred | Phase::Testing),
        "start Local and complete its pending health check before installing another release"
    );
    Ok(true)
}

pub(crate) async fn stage(state: &Path, old: &Path, new: &Path, version: &str) -> Result<String> {
    let dir = state.join(FOLDER);
    no_pending_check(&dir)?;
    let previous_hash = hash(old).await?;
    let run = tokio::process::Command::new(new)
        .args(["component-worker", "prepare", "--state-dir"])
        .arg(state)
        .arg("--config")
        .arg(crate::config::default_path())
        .args(["--previous", env!("CARGO_PKG_VERSION"), "--previous-hash", &previous_hash])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .status();
    let status = tokio::time::timeout(Duration::from_secs(1800), run).await.context("Sidepull staging timed out")??;
    ensure!(status.success(), "the target Inspan could not prepare Local. The current pair is unchanged");
    let pair = Pair::read(&dir)?.context("target Inspan did not stage a worker")?;
    ensure!(
        pair.target == version
            && pair.previous_hash.as_ref() == Some(&previous_hash)
            && pair.phase == Phase::Prepared
            && pair.binary == hash(new).await?,
        "wrong Sidepull handoff"
    );
    Ok(pair.id)
}

impl crate::wf::Wf {
    pub(crate) async fn arm_pair(&self, id: &str) -> Result<crate::auto_update::MayRestart> {
        use crate::auto_update::MayRestart;
        let updater = self.updater().context("no updater")?;
        ensure!(crate::upgrade::update_lock_held(&updater.state_dir)?, "no running update");
        self.watch_update();
        if self.automatic_update_called_off() {
            self.drain.release();
            return Ok(MayRestart::Cancel);
        }
        let m = self.unridden().context("no Local provider")?;
        let Some(_held) = m.try_lock().await? else {
            self.drain.release();
            return Ok(MayRestart::Wait);
        };
        let mut pair = Pair::read(&m.root)?.context("no pending pair")?;
        ensure!(
            pair.id == id
                && pair.phase == Phase::Prepared
                && pair.previous.as_deref() == Some(env!("CARGO_PKG_VERSION")),
            "no matching handoff"
        );
        ensure!(
            pair.original == m.load_record()? && pair.settings == settings(&m.worker_config())?,
            "Local changed during staging"
        );
        if m.busy() || m.worker().state == WorkerState::Starting {
            self.drain.release();
            return Ok(MayRestart::Wait);
        }
        if !self.drain.hold_if_quiet() {
            return Ok(MayRestart::Wait);
        }
        pair.active = m.owns_ready_worker() || m.catch_up_starts_worker();
        pair.armed = true;
        pair.save(&m.root)?;
        Ok(MayRestart::Go)
    }
}

pub(crate) async fn wait_for_health(state: &Path, handoff: &str) -> Result<bool> {
    let root = state.join(FOLDER);
    let started = tokio::time::Instant::now();
    loop {
        let pair = Pair::read(&root)?.context("missing Sidepull health result")?;
        ensure!(pair.id == handoff, "the Sidepull handoff changed");
        match pair.phase {
            Phase::Healthy => return Ok(true),
            Phase::Deferred if !pair.active => return Ok(false),
            Phase::Failed => bail!("the new Local worker failed its decision check"),
            _ => {}
        }
        let budget = Duration::from_secs(pair.health_timeout_secs);
        ensure!(started.elapsed() < budget, "timed out checking the new Local worker");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

pub(crate) async fn restore(state: &Path, handoff: &str) -> Result<()> {
    let manager = Manager::new(state.join(FOLDER));
    let _held = manager.try_lock().await?.context("could not restore the previous worker while Local was busy")?;
    let Some(mut pair) = Pair::read(&manager.root)? else { return Ok(()) };
    ensure!(pair.id == handoff, "another update now owns Local");
    pair.rollback(&manager)
}

pub(crate) async fn settle(state: &Path, exe: &Path) -> Result<()> {
    let root = state.join(FOLDER);
    if !root.join(PAIR).try_exists()? {
        return Ok(());
    }
    let Some(_guard) = crate::upgrade::try_lock_updates(state)? else { return Ok(()) };
    let Some(pair) = Pair::read(&root)? else { return Ok(()) };
    let Some(previous) = &pair.previous_hash else { return Ok(()) };
    let backup = crate::upgrade::sibling(exe, ".old");
    if pair.previous.as_deref() == Some(env!("CARGO_PKG_VERSION")) && pair.phase == Phase::Prepared {
        let on_disk = hash(exe).await?;
        if !pair.armed && on_disk == pair.binary {
            return Ok(());
        }
        if on_disk == pair.binary {
            ensure!(&hash(&backup).await? == previous, "the previous Inspan binary changed");
            std::fs::rename(&backup, exe)?;
        } else {
            ensure!(&on_disk == previous, "a different Inspan binary was installed");
        }
        std::fs::remove_file(root.join(PAIR))?;
    } else if pair.target == env!("CARGO_PKG_VERSION") && pair.phase == Phase::Healthy {
        ensure!(hash(exe).await? == pair.binary, "a different host completed the update");
        if backup.try_exists()? && &hash(&backup).await? == previous {
            std::fs::remove_file(backup)?;
        }
        std::fs::remove_file(root.join(PAIR))?;
    }
    Ok(())
}

impl Manager {
    pub async fn recover_pair(self: &Arc<Self>) -> Result<()> {
        let Some(pair) = Pair::read(&self.root)? else { return Ok(()) };
        let Some(previous) = &pair.previous_hash else { return Ok(()) };
        let Some(state) = self.root.parent() else { return Ok(()) };
        let exe = std::env::current_exe()?;
        if pair.phase == Phase::Healthy {
            return settle(state, &exe).await;
        }
        if pair.phase != Phase::Failed || pair.target != env!("CARGO_PKG_VERSION") {
            return Ok(());
        }
        let Some(_guard) = crate::upgrade::try_lock_updates(state)? else { return Ok(()) };
        let Some(now) = Pair::read(&self.root)? else { return Ok(()) };
        ensure!(now.id == pair.id && now.phase == Phase::Failed, "Local changed during recovery");
        let backup = crate::upgrade::sibling(&exe, ".old");
        ensure!(
            hash(&exe).await? == pair.binary && &hash(&backup).await? == previous,
            "the previous or current Inspan binary changed. Refusing to replace it"
        );
        ensure!(std::env::args_os().nth(1).is_some_and(|a| a == "serve"), "only the service can recover its host");
        if let Some(drain) = &self.drain {
            drain.finish().await;
        }
        self.shutdown_worker().await;
        std::fs::rename(&backup, &exe)?;
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new(&exe).args(std::env::args_os().skip(1)).exec();
            Err(err).context("restarting the previous Inspan")
        }
        #[cfg(not(unix))]
        bail!("restart the service to load the previous Inspan")
    }
}
