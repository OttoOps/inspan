use super::*;
use crate::unridden_run::WorkerState;
use anyhow::{bail, ensure};

const PAIR: &str = "paired-update.json";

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
    target: String,
    previous: Option<String>,
    previous_hash: Option<String>,
    original: Record,
    replacement: RuntimeRecord,
    settings: String,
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

impl Manager {
    pub(crate) async fn verify_worker(&self, runtime: &Path, archive: &str) -> Result<()> {
        let pins = Manifest::pinned().runtime;
        if self.manifest.runtime.commit != pins.commit {
            return Ok(());
        }
        let expected = crate::unridden_pins::worker_manifest(archive).context("unrecognized archive")?;
        let manifest = runtime.join(WORKER_FILES[0]);
        ensure!(hash(&manifest).await? == expected, "build metadata does not match Sidepull {}", pins.version);
        let build: serde_json::Value = serde_json::from_slice(&tokio::fs::read(&manifest).await?)?;
        ensure!(
            build["executable_sha256"] == hash(&runtime.join(WORKER_FILES[1])).await?,
            "the executable does not match Sidepull {}",
            pins.version
        );
        Ok(())
    }

    pub(super) fn retained_for_update(&self, dir: &str) -> bool {
        Pair::read(&self.root).map_or(true, |pending| {
            pending.is_some_and(|pair| {
                pair.replacement.dir == dir || pair.original.runtime.as_ref().is_some_and(|old| old.dir == dir)
            })
        })
    }

    async fn stage_runtime(&self, plan: &Plan, original: &Record) -> Result<RuntimeRecord> {
        let Some((flavor, archives)) = &plan.runtime else {
            return self.runtime_ready_for(original, plan.server).context("no compatible Sidepull worker");
        };
        let job = Job::quiet();
        job.update(|view| {
            view.id = crate::board::random_id();
            view.total = plan.downloads().iter().map(|a| a.size).sum();
        });
        let mut files = BTreeMap::new();
        let mut base = 0;
        for artifact in archives.artifacts() {
            let path = self.fetch(&job, &artifact, base).await.map_err(failed)?;
            base += artifact.size;
            files.insert(artifact.sha256.clone(), path);
        }
        let built = self.build(&job, *flavor, archives, &files).await;
        let _ = tokio::fs::remove_dir_all(self.root.join(STAGING).join(job.view().id)).await;
        Ok(built.map_err(failed)?.1)
    }

    async fn prepare_pair(&self, active: bool, previous: Option<String>, previous_hash: Option<String>) -> Result<()> {
        if !self.record_path().try_exists()? {
            return Ok(());
        }
        let _folder = self.try_lock().await?.context("a Local install is running. Retry when it finishes")?;
        let original = self.load_record()?;
        let Some(model) = original.active.as_deref() else { return Ok(()) };
        let pin = self.manifest.model(model).context("the new release does not support the active model")?;
        let quant = self.ready_quant(&original, pin).context("the selected weights differ from the new release")?;
        let cfg = self.worker_config();
        ensure!(cfg.server.is_none_or(|s| s == cfg.effective_server()), "the selected Sidepull server is unavailable");
        let (plan, checked) =
            self.checked_plan(pin, Some(quant.clone()), u64::MAX).await.map_err(|e| anyhow!("{e}"))?;
        ensure!(original == checked && !plan.fetch_model, "the selected model changed during staging");
        let replacement = self.stage_runtime(&plan, &original).await?;
        self.verify_worker(&self.runtime_dir(&replacement.dir), &replacement.worker).await?;
        self.check_install(&plan, &original, &cfg.device, cfg.effective_server()).await.map_err(anyhow::Error::msg)?;
        ensure!(self.load_record()? == original, "Local changed while preparing the update");
        let pair = Pair {
            target: env!("CARGO_PKG_VERSION").into(),
            previous,
            previous_hash,
            original,
            replacement,
            settings: settings(&cfg)?,
            active,
            phase: Phase::Prepared,
        };
        pair.save(&self.root)
    }

    async fn activate_pair(&self, pair: &mut Pair) -> Result<()> {
        let _idle = self.take_worker_lease().await?.context("the previous worker is still running")?;
        let cfg = self.worker_config();
        ensure!(pair.settings == settings(&cfg)?, "Local settings changed after staging");
        let now = self.load_record()?;
        let next = pair.next();
        ensure!(now == pair.original || now == next, "Local changed after staging");
        let rt = self
            .runtime_ready_for(&next, cfg.effective_server())
            .context("the staged Sidepull runtime is incomplete")?;
        ensure!(
            self.manifest.runtime.worker(&host_platform(), rt.flavor).is_some_and(|a| a.sha256 == rt.worker),
            "the staged worker does not match this platform"
        );
        self.verify_worker(&self.runtime_dir(&rt.dir), &rt.worker).await?;
        let pin = next.active.as_deref().and_then(|id| self.manifest.model(id)).context("missing active model")?;
        ensure!(self.model_ready(&next, pin), "weights changed after staging");
        pair.phase = if pair.active { Phase::Testing } else { Phase::Deferred };
        pair.save(&self.root)?;
        if now != next {
            ensure!(self.write_record_on(&next, Some(&cfg))?.is_none(), "configuration changed during cutover");
        }
        Ok(())
    }

    pub async fn resume_pair(self: &Arc<Self>) -> Result<()> {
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
        if pair.target != here || pair.phase == Phase::Healthy {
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
            if !matches!(worker.state, WorkerState::Ready | WorkerState::Starting) {
                self.finish_pair(false).await?;
                bail!("the staged Sidepull worker did not start");
            }
        } else {
            self.stop_worker().await;
        }
        Ok(())
    }

    pub(crate) async fn check_pair(self: &Arc<Self>, ready: bool) {
        let Ok(Some(pair)) = Pair::read(&self.root) else { return };
        if pair.target != env!("CARGO_PKG_VERSION") || !matches!(pair.phase, Phase::Testing | Phase::Deferred) {
            return;
        }
        let ok = ready && self.test_worker(&self.worker_config()).await.ok;
        if let Err(e) = self.finish_pair(ok).await {
            tracing::error!("could not complete the Sidepull update: {e:#}");
        }
    }

    async fn finish_pair(self: &Arc<Self>, ok: bool) -> Result<()> {
        let _folder = self.try_lock().await?.context("the Sidepull installation is busy")?;
        let Some(mut pair) = Pair::read(&self.root)? else { return Ok(()) };
        if pair.target != env!("CARGO_PKG_VERSION") || !matches!(pair.phase, Phase::Testing | Phase::Deferred) {
            return Ok(());
        }
        if ok && self.load_record()? == pair.next() {
            pair.phase = Phase::Healthy;
            pair.save(&self.root)?;
        } else {
            self.stop_worker().await;
            pair.rollback(self)?;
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
