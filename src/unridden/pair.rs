use super::*;
use crate::board_update::refusal;
use crate::unridden_run::WorkerState;
use anyhow::{bail, ensure};

pub(super) mod skipped;
#[cfg(test)]
pub(crate) mod tests;

const PAIR: &str = "paired-update.json";
const HERE: &str = env!("CARGO_PKG_VERSION");
const CHECK_PREFIX: &str = "local-check-";
const CHECK_SUFFIX: &str = ".json";
const HEALTH_MARGIN_SECS: u64 = 60;
const SWITCHING: &str = "Inspan is switching to another release. Start Local once the service runs it.";
const CHECKING: &str = "Local is checking or restoring the previous installation. Try again when it finishes.";

#[derive(Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Prepared,
    Testing,
    Deferred,
    Healthy,
    Failed,
}

/// A staged Sidepull runtime and the record it replaces. [`PAIR`] holds the one the updater hands to the next release
/// and watches. A check that Local alone depends on lives in a file named after its release, out of reach of the next
/// handoff.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pair {
    id: String,
    #[serde(default)]
    armed: bool,
    /// Only Local goes back when the check fails, because the update found Local stopped or staged no worker. In
    /// [`PAIR`] it marks a receipt: the updater can still read it, and the check itself is in its own file.
    #[serde(default)]
    host_stays: bool,
    /// Whether this is the check in its own file.
    #[serde(skip)]
    apart: bool,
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
        Self::read_from(&root.join(PAIR))
    }

    /// The check of `version` that only Local depends on.
    fn check(root: &Path, version: &str) -> Result<Option<Self>> {
        let pair = Self::read_from(&check_path(root, version))?;
        Ok(pair.map(Pair::set_apart))
    }

    fn set_apart(self) -> Self {
        Pair { host_stays: true, apart: true, ..self }
    }

    /// The pair this release has to check, wherever it is.
    fn mine(root: &Path) -> Result<Option<Self>> {
        match Self::check(root, HERE)? {
            Some(check) => Ok(Some(check)),
            None => Ok(Self::read(root)?.filter(|pair| pair.target == HERE && !pair.host_stays)),
        }
    }

    fn read_from(path: &Path) -> Result<Option<Self>> {
        let bytes = match std::fs::read(path) {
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

    fn path(&self, root: &Path) -> PathBuf {
        if self.apart { check_path(root, &self.target) } else { root.join(PAIR) }
    }

    fn remove(&self, root: &Path) -> Result<()> {
        remove_if_there(&self.path(root))
    }

    fn save(&self, root: &Path) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        std::io::Write::write_all(&mut file, &serde_json::to_vec(self)?)?;
        file.as_file().sync_all()?;
        file.persist(self.path(root))?;
        #[cfg(unix)]
        std::fs::File::open(root)?.sync_all()?;
        Ok(())
    }

    /// Whether the check hasn't been decided yet.
    fn waits(&self) -> bool {
        matches!(self.phase, Phase::Testing | Phase::Deferred)
    }

    fn not_running(&self) -> Result<()> {
        match self.phase {
            Phase::Testing => Err(refusal("Local is checking its new worker", "Update again when the check finishes.")),
            _ => Ok(()),
        }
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

fn check_path(root: &Path, version: &str) -> PathBuf {
    root.join(format!("{CHECK_PREFIX}{version}{CHECK_SUFFIX}"))
}

/// Each release that has a check file, with that file.
fn check_files(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let version =
            name.to_str().and_then(|n| n.strip_prefix(CHECK_PREFIX)).and_then(|n| n.strip_suffix(CHECK_SUFFIX));
        if let Some(version) = version {
            files.push((version.to_owned(), entry.path()));
        }
    }
    Ok(files)
}

fn remove_if_there(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("deleting {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn installing() -> anyhow::Error {
    refusal(
        "a Local install is running",
        "Wait for the install to finish or cancel it in Settings under Decisions & provider. Then update again.",
    )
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
        let names = |pair: &Pair| {
            (pair.phase != Phase::Failed && pair.replacement.dir == dir)
                || pair.original.runtime.as_ref().is_some_and(|old| old.dir == dir)
        };
        let retained = || -> Result<bool> {
            if Pair::read(&self.root)?.as_ref().is_some_and(names) {
                return Ok(true);
            }
            for (_, file) in check_files(&self.root)? {
                if Pair::read_from(&file)?.as_ref().is_some_and(names) {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        retained().unwrap_or(true)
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
        let _folder = self.try_lock().await?.ok_or_else(installing)?;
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
        host_stays: bool,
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
                host_stays,
                apart: host_stays,
                binary: hash(&std::env::current_exe()?).await?,
                target: HERE.into(),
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

    /// Puts the staged runtime in use. When only Local waits for the check, the updater gets its receipt last, because
    /// it deletes the previous executable once it reads one.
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
        let local_was_stopped =
            matches!(pair.phase, Phase::Prepared | Phase::Testing) && !pair.active && !pair.host_stays;
        if local_was_stopped {
            Pair { phase: Phase::Deferred, ..pair.clone().set_apart() }.save(&self.root)?;
        }
        pair.phase = if pair.active || local_was_stopped { Phase::Testing } else { Phase::Deferred };
        pair.save(&self.root)?;
        if now != next {
            ensure!(self.write_record_on(&next, Some(&cfg))?.is_none(), "configuration changed during cutover");
        }
        if local_was_stopped {
            pair.phase = Phase::Deferred;
            Pair { host_stays: true, ..pair.clone() }.save(&self.root)?;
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
        if pair.previous.as_deref() == Some(HERE) && pair.target != HERE {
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
        if pair.target != HERE {
            return self.discard_foreign_pair();
        }
        if pair.host_stays || pair.phase == Phase::Healthy {
            return Ok(());
        }
        let held = self.try_lock().await?.context("Local is busy during cutover")?;
        if pair.phase == Phase::Failed {
            bail!("the new Sidepull pair failed its health check");
        }
        remove_if_there(&check_path(&self.root, HERE))?;
        if let Err(e) = self.activate_pair(&mut pair).await {
            pair.rollback(self)?;
            remove_if_there(&check_path(&self.root, HERE))?;
            return Err(e);
        }
        drop(held);
        if pair.active {
            let worker = self.start_worker(&self.worker_config()).await;
            if !matches!(worker.state, WorkerState::Ready | WorkerState::Starting) && !self.deferred_pair() {
                let held = self.try_lock().await?.context("the Sidepull installation is busy")?;
                self.finish_pair(false, held).await?;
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
        self.not_switching()?;
        let handoff = Pair::read(&self.root)?.filter(|pair| !pair.host_stays);
        for pair in [handoff, Pair::check(&self.root, HERE)?].into_iter().flatten() {
            match pair.phase {
                Phase::Deferred => {
                    return Err(Refused::Unsupported(format!(
                        "{} to finish checking the update before changing installed models.",
                        self.deferred_step()
                    )));
                }
                Phase::Testing => return Err(Refused::Unsupported(CHECKING.into())),
                Phase::Failed if !pair.host_stays => return Err(Refused::Unsupported(CHECKING.into())),
                _ => {}
            }
        }
        Ok(())
    }

    /// Refuses while an update is about to replace this release.
    pub(super) fn not_switching(&self) -> Result<(), Refused> {
        match Pair::read(&self.root)? {
            Some(pair) if pair.phase == Phase::Prepared && pair.armed => Err(Refused::Busy),
            _ => Ok(()),
        }
    }

    pub(super) fn finish_removal(&self) -> Result<(), Refused> {
        if let Some(pair) = Pair::mine(&self.root)?
            && (pair.host_stays || pair.phase == Phase::Deferred)
        {
            pair.remove(&self.root).context("retiring the pending Local update")?;
        }
        Ok(())
    }

    fn my_phase(&self) -> Option<Phase> {
        Pair::mine(&self.root).ok()?.map(|pair| pair.phase)
    }

    pub(crate) fn deferred_pair(&self) -> bool {
        self.my_phase() == Some(Phase::Deferred)
    }

    /// Whether a local decision is being checked now. A check that waits for Local to start holds nothing up.
    pub(crate) fn testing_pair(&self) -> bool {
        self.my_phase() == Some(Phase::Testing)
    }

    /// The step that finishes a deferred check. Only the server its runtime was built for can start it.
    pub(crate) fn deferred_step(&self) -> String {
        self.deferred_server_step().unwrap_or_else(|| "Start Local".into())
    }

    /// That step when the selected server can't start the deferred runtime.
    pub(crate) fn deferred_server_step(&self) -> Option<String> {
        let pair = Pair::mine(&self.root).ok()??;
        let waits = pair.phase == Phase::Deferred && !self.pinned_for(&pair.replacement, self.effective_server());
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
        match self.not_switching() {
            Ok(()) => {}
            Err(Refused::Busy) => bail!(SWITCHING),
            Err(e) => bail!("{e}"),
        }
        let Some(mut pair) = Pair::mine(&self.root)? else { return Ok(false) };
        let now = self.load_record()?;
        ensure!(now == pair.next() || now != pair.original, SWITCHING);
        ensure!(pair.phase == Phase::Deferred && now == pair.next(), "Local changed before the first start");
        pair.active = true;
        pair.phase = Phase::Testing;
        pair.save(&self.root)?;
        Ok(true)
    }

    pub(crate) fn built_for(&self, server: UnriddenServer) -> bool {
        self.read_record().runtime.map_or(server == UnriddenServer::Linked, |rt| self.pinned_for(&rt, server))
    }

    /// The folder lock, once whoever holds it is done. An update holds it while it stages the next runtime.
    async fn lock_when_free(&self) -> Result<FolderLock> {
        loop {
            if let Some(held) = self.try_lock().await? {
                return Ok(held);
            }
            ensure!(!self.runtime.closing(), "the service stopped first");
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub(crate) async fn postpone_pair(self: &Arc<Self>) {
        match self.try_lock().await {
            Ok(Some(held)) => self.postpone_held(held),
            Ok(None) => {
                let m = self.clone();
                tokio::spawn(async move {
                    match m.lock_when_free().await {
                        Ok(held) => m.postpone_held(held),
                        Err(e) => tracing::error!("could not postpone the Sidepull health check: {e:#}"),
                    }
                });
            }
            Err(e) => tracing::error!("could not postpone the Sidepull health check: {e:#}"),
        }
    }

    fn postpone_held(&self, _held: FolderLock) {
        let postponed = || -> Result<()> {
            let Some(mut pair) = Pair::mine(&self.root)? else { return Ok(()) };
            if pair.phase == Phase::Testing {
                pair.active = false;
                pair.phase = Phase::Deferred;
                pair.save(&self.root)?;
            }
            Ok(())
        };
        if let Err(e) = postponed() {
            tracing::error!("could not postpone the Sidepull health check: {e:#}");
        }
    }

    pub(crate) fn checking_pair(&self) -> bool {
        Pair::mine(&self.root).is_ok_and(|pair| pair.is_some_and(|p| p.waits()))
    }

    pub(crate) async fn check_pair(self: &Arc<Self>, ok: bool) {
        let finished = async { self.finish_pair(ok, self.lock_when_free().await?).await };
        if let Err(e) = finished.await {
            tracing::error!("could not complete the Sidepull update: {e:#}");
            return;
        }
        if let Err(e) = self.recover_pair().await {
            tracing::error!("could not reconcile the Sidepull update: {e:#}");
        }
        self.clear_unused_runtimes().await;
    }

    async fn finish_pair(self: &Arc<Self>, ok: bool, _folder: FolderLock) -> Result<()> {
        let Some(mut pair) = Pair::mine(&self.root)? else { return Ok(()) };
        if !pair.waits() {
            return Ok(());
        }
        let now = self.load_record()?;
        if pair.host_stays && now == pair.original && now != pair.next() {
            return Ok(());
        }
        let healthy = ok && now == pair.next();
        if healthy && pair.host_stays {
            self.retire_check(&pair)?;
        } else if healthy {
            pair.phase = Phase::Healthy;
            pair.save(&self.root)?;
        } else if pair.host_stays {
            let why = self.runtime.failure();
            self.unload_worker().await;
            pair.rollback(self)?;
            self.rebase_handoff(&pair)?;
            self.check_failed(&pair, why)?;
        } else {
            self.stop_worker().await;
            pair.rollback(self)?;
        }
        Ok(())
    }

    /// Makes an update that was staged on `check`'s runtime start from the one before it, the last that answered.
    fn rebase_handoff(&self, check: &Pair) -> Result<()> {
        if let Some(mut handoff) = Pair::read(&self.root)?
            && handoff.previous.as_deref() == Some(HERE)
            && handoff.phase == Phase::Prepared
            && handoff.original == check.next()
        {
            handoff.original = check.original.clone();
            handoff.save(&self.root)?;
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
    set_check_aside(&dir).await?;
    remove_if_there(&dir.join(PAIR)).context("dropping a finished Local update")?;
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

/// Refuses while a check runs. One that waits for Local moves out of the next handoff's way, and from then on only
/// Local depends on it, because the switch replaces the executable it could have restored.
async fn set_check_aside(dir: &Path) -> Result<()> {
    if Pair::mine(dir)?.is_none() {
        return Ok(());
    }
    let manager = Manager::new(dir.to_path_buf());
    let _folder = manager.try_lock().await?.ok_or_else(installing)?;
    let Some(pair) = Pair::mine(dir)? else { return Ok(()) };
    pair.not_running()?;
    if pair.phase == Phase::Deferred && !pair.host_stays {
        pair.set_apart().save(dir).context("setting the pending Local check aside")?;
        remove_if_there(&dir.join(PAIR))?;
    }
    Ok(())
}

/// Gives the next release the record whose runtime last answered a decision, right before the switch. The runtime of
/// a check that is still pending never did. The check stays on disk for a rollback, which puts its record back.
pub(crate) async fn hand_over(state: &Path, handoff: Option<&str>) -> Result<()> {
    let dir = state.join(FOLDER);
    if Pair::check(&dir, HERE)?.is_none() {
        return Ok(());
    }
    let manager = Manager::new(dir);
    let _folder = manager.try_lock().await?.ok_or_else(installing)?;
    let Some(check) = Pair::check(&manager.root, HERE)? else { return Ok(()) };
    check.not_running()?;
    let now = manager.load_record()?;
    if let Some(id) = handoff {
        let pair = Pair::read(&manager.root)?.context("missing Sidepull handoff")?;
        ensure!(
            pair.id == id && pair.original == now,
            "Local changed while staging the update. Check again before updating"
        );
    }
    if check.waits() && now == check.next() {
        manager.rebase_handoff(&check)?;
        manager.write_record(&check.original)?;
    }
    Ok(())
}

/// Undoes [`hand_over`] when the switch didn't happen.
pub(crate) async fn take_back(state: &Path) -> Result<()> {
    let manager = Manager::new(state.join(FOLDER));
    let Some(check) = Pair::check(&manager.root, HERE)? else { return Ok(()) };
    let _folder = manager.try_lock().await?.context("Local is busy. Retry when it finishes")?;
    if check.waits() && manager.load_record()? == check.original {
        manager.write_record(&check.next())?;
    }
    Ok(())
}

/// Drops this release's pending check once the next release serves in its place.
pub(crate) async fn retire_replaced_check(state: &Path) -> Result<()> {
    let manager = Manager::new(state.join(FOLDER));
    if Pair::check(&manager.root, HERE)?.is_some() {
        remove_if_there(&check_path(&manager.root, HERE))?;
        manager.clear_unused_runtimes().await;
    }
    Ok(())
}

pub(crate) async fn stage(state: &Path, old: &Path, new: &Path, version: &str) -> Result<String> {
    let dir = state.join(FOLDER);
    set_check_aside(&dir).await?;
    let previous_hash = hash(old).await?;
    drop(Manager::new(dir.clone()).try_lock().await?.ok_or_else(installing)?);
    let run = tokio::process::Command::new(new)
        .args(["component-worker", "prepare", "--state-dir"])
        .arg(state)
        .arg("--config")
        .arg(crate::config::default_path())
        .args(["--previous", HERE, "--previous-hash", &previous_hash])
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
            pair.id == id && pair.phase == Phase::Prepared && pair.previous.as_deref() == Some(HERE),
            "no matching handoff"
        );
        ensure!(
            pair.original == m.load_record()? && pair.settings == settings(&m.worker_config())?,
            "Local changed during staging"
        );
        if m.busy() || m.testing_pair() || m.worker().state == WorkerState::Starting {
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

/// What the updater learned about Local after the switch.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Health {
    Answered,
    /// Local's first start checks the worker, and a failure restores the previous executable too.
    Pending,
    /// Local's first start checks the worker, and a failure leaves the executable alone.
    PendingLocalOnly,
}

pub(crate) async fn wait_for_health(state: &Path, handoff: &str) -> Result<Health> {
    let root = state.join(FOLDER);
    let started = tokio::time::Instant::now();
    loop {
        let pair = Pair::read(&root)?.context("missing Sidepull health result")?;
        ensure!(pair.id == handoff, "the Sidepull handoff changed");
        match pair.phase {
            _ if pair.host_stays => return Ok(Health::PendingLocalOnly),
            Phase::Healthy => return Ok(Health::Answered),
            Phase::Deferred if !pair.active => return Ok(Health::Pending),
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
    let others: Vec<PathBuf> =
        check_files(&root)?.into_iter().filter(|(version, _)| version != HERE).map(|(_, file)| file).collect();
    if others.is_empty() && !root.join(PAIR).try_exists()? {
        return Ok(());
    }
    let Some(_guard) = crate::upgrade::try_lock_updates(state)? else { return Ok(()) };
    for file in others {
        remove_if_there(&file)?;
    }
    let Some(pair) = Pair::read(&root)? else { return Ok(()) };
    let backup = crate::upgrade::sibling(exe, ".old");
    if pair.host_stays && pair.target == HERE {
        if pair.armed
            && backup.try_exists()?
            && Some(hash(&backup).await?) == pair.previous_hash
            && hash(exe).await? == pair.binary
        {
            std::fs::remove_file(backup)?;
        }
        return remove_if_there(&root.join(PAIR));
    }
    let Some(previous) = &pair.previous_hash else { return Ok(()) };
    if pair.previous.as_deref() == Some(HERE) && pair.phase == Phase::Prepared {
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
    } else if pair.target == HERE && pair.phase == Phase::Healthy {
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
        let Some(state) = self.root.parent() else { return Ok(()) };
        let exe = std::env::current_exe()?;
        if pair.host_stays && pair.target == HERE {
            return settle(state, &exe).await;
        }
        let Some(previous) = &pair.previous_hash else { return Ok(()) };
        if pair.phase == Phase::Healthy {
            return settle(state, &exe).await;
        }
        if pair.phase != Phase::Failed || pair.target != HERE {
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
