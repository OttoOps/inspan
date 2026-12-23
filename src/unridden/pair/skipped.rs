//! Brings Local up to this release when the update that installed it staged no worker, as the updaters before
//! v1.10.0 and a manual install do. The service prepares the pair itself and keeps the old runtime until the new
//! worker answers a decision.

use super::*;

const FIRST_RETRY: Duration = Duration::from_secs(60);
const LAST_RETRY: Duration = Duration::from_secs(60 * 60);
const BLOCKED_PAUSE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(in crate::unridden) struct CatchUp {
    progress: Mutex<Option<String>>,
    wake: tokio::sync::Notify,
}

impl CatchUp {
    fn say(&self, progress: Option<String>) {
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = progress;
    }

    pub(in crate::unridden) fn wake(&self) {
        self.wake.notify_one();
    }
}

enum Turn {
    /// Nothing is left to do, or the service is stopping, which leaves the rest for its next start.
    Done,
    /// The pair waits for its health check, or for someone to ask for another try.
    Settled,
    /// Another process has to finish first.
    Blocked(&'static str),
}

const UPDATING: Turn = Turn::Blocked("It waits for the running Inspan update to finish.");
const INSTALLING: Turn = Turn::Blocked("It waits for another Local install to finish.");
const WORKER_BUSY: Turn = Turn::Blocked("It waits for another inspan service to stop its Local worker.");

async fn update_starts(state: &Path) {
    while !crate::upgrade::update_lock_held(state).unwrap_or(false) {
        tokio::time::sleep(BLOCKED_PAUSE).await;
    }
}

fn swapped_at(exe: &Path) -> Option<std::time::SystemTime> {
    let meta = std::fs::metadata(exe).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let since = Duration::new(u64::try_from(meta.ctime()).ok()?, u32::try_from(meta.ctime_nsec()).ok()?);
        std::time::UNIX_EPOCH.checked_add(since)
    }
    #[cfg(not(unix))]
    meta.created().ok()
}

impl Manager {
    /// Catches Local up in the background when its runtime belongs to another release. `exe` is this service's
    /// binary, whose file dates tell whether Local ran when the update replaced the previous one.
    pub fn catch_up(self: &Arc<Self>, exe: &Path) {
        let start = match self.skipped_pair() {
            Ok(Some(pair)) => pair.active,
            Ok(None) if self.behind().is_some() => {
                swapped_at(exe).is_some_and(|at| crate::unridden_run::ran_when_swapped(&self.root, at))
            }
            _ => return,
        };
        if !start {
            self.runtime.stay_stopped();
        }
        self.catch_up.say(Some(self.preparing("")));
        let (m, exe) = (self.clone(), exe.to_path_buf());
        tokio::spawn(async move {
            if let Some(state) = m.root.parent()
                && let Err(e) = settle(state, &exe).await
            {
                tracing::warn!("could not clear an unfinished Inspan update: {e:#}");
            }
            m.keep_catching_up().await
        });
    }

    /// What Local waits for while the service prepares or retries this release's runtime.
    pub(crate) fn catching_up(&self) -> Option<String> {
        let progress = self.catch_up.progress.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        self.behind().map(|_| progress)
    }

    pub(super) fn catch_up_starts_worker(&self) -> bool {
        self.catching_up().is_some() && !self.runtime.stopped()
    }

    pub(crate) fn retry_catch_up(&self) {
        if self.catching_up().is_some() {
            self.catch_up.wake();
        }
    }

    fn preparing(&self, what: &str) -> String {
        let version = self.required_version(self.effective_server());
        format!("Inspan is preparing Sidepull {version} for Local. {what}").trim_end().to_owned()
    }

    /// The record, when only its runtime keeps the active model from running, because another release pinned it. A
    /// Python-free runtime under the `python` server is a settings change instead, which Repair runtime handles.
    fn behind(&self) -> Option<Record> {
        let rec = self.load_record().ok()?;
        let server = self.effective_server();
        let rt = rec.runtime.as_ref()?;
        let model = self.manifest.model(rec.active.as_deref()?)?;
        let moved = !self.pinned_for(rt, server) && (rt.server == server || server == UnriddenServer::Linked);
        (moved && self.model_ready(&rec, model)).then_some(rec)
    }

    pub(super) fn skipped_pair(&self) -> Result<Option<Pair>> {
        Ok(Pair::read(&self.root)?.filter(|pair| pair.skipped && pair.target == env!("CARGO_PKG_VERSION")))
    }

    pub(crate) fn checking_skipped(&self) -> bool {
        self.checking_pair() && matches!(self.skipped_pair(), Ok(Some(_)))
    }

    async fn keep_catching_up(self: Arc<Self>) {
        let mut pause = FIRST_RETRY;
        loop {
            match self.catch_up_once().await {
                Ok(Turn::Done) => return self.catch_up.say(None),
                Ok(Turn::Settled) => self.catch_up.wake.notified().await,
                Ok(Turn::Blocked(why)) => {
                    self.catch_up.say(Some(self.preparing(why)));
                    tokio::time::sleep(BLOCKED_PAUSE).await;
                }
                Err(e) => {
                    let version = self.required_version(self.effective_server());
                    tracing::warn!("could not prepare Sidepull {version} for Local: {e:#}");
                    self.catch_up.say(Some(format!(
                        "Inspan could not prepare Sidepull {version} for Local: {e:#}. The previous runtime is kept. \
                         Inspan tries again in {}, or when you start Local.",
                        if pause == FIRST_RETRY {
                            "a minute".into()
                        } else {
                            format!("{} minutes", pause.as_secs() / 60)
                        }
                    )));
                    let _ = tokio::time::timeout(pause, self.catch_up.wake.notified()).await;
                    pause = (pause * 2).min(LAST_RETRY);
                }
            }
        }
    }

    async fn catch_up_once(self: &Arc<Self>) -> Result<Turn> {
        let state = self.root.parent().context("the Sidepull folder has no parent")?;
        let mine = self.skipped_pair()?;
        if let Some(pair) = &mine
            && matches!(pair.phase, Phase::Testing | Phase::Deferred)
            && self.load_record()? == pair.next()
        {
            return if pair.phase == Phase::Testing { self.check_skipped().await } else { Ok(Turn::Settled) };
        }
        let Some(rec) = self.behind() else {
            if mine.is_some() {
                let Some(_folder) = self.try_lock().await? else { return Ok(INSTALLING) };
                if self.skipped_pair()?.is_some() {
                    std::fs::remove_file(self.root.join(PAIR)).context("dropping a finished Local update")?;
                }
            }
            self.clear_unused_runtimes().await;
            return Ok(Turn::Done);
        };
        if crate::upgrade::update_lock_held(state)? {
            return Ok(UPDATING);
        }
        if !mine.is_some_and(|pair| pair.phase != Phase::Failed && pair.original == rec) {
            if Pair::read(&self.root)?.is_some_and(|p| p.previous.as_deref() == Some(env!("CARGO_PKG_VERSION"))) {
                return Ok(UPDATING);
            }
            if let Some(turn) = self.stage_skipped(state, &rec).await? {
                return Ok(turn);
            }
        }
        self.activate_skipped(state).await
    }

    async fn check_skipped(self: &Arc<Self>) -> Result<Turn> {
        Ok(if self.launch_check().await? { Turn::Settled } else { WORKER_BUSY })
    }

    /// Fetches and builds the runtime as an install that Settings shows and can cancel. It leaves no ended job
    /// there, since Retry would install the runtime without a check. An update that starts meanwhile goes first,
    /// and the next try resumes the download.
    async fn stage_skipped(self: &Arc<Self>, state: &Path, rec: &Record) -> Result<Option<Turn>> {
        let Some(folder) = self.try_lock().await? else { return Ok(Some(INSTALLING)) };
        let start = !self.runtime.stopped();
        if self.runtime.closing() {
            return Ok(Some(Turn::Done));
        }
        self.catch_up.say(Some(self.preparing("The previous runtime is kept until the new one answers.")));
        let model = rec.active.as_deref().unwrap_or_default();
        let quant = rec.models.get(model).and_then(|m| m.quant(self.manifest.model(model)?)).map(|q| q.id.as_str());
        let job = Arc::new(Job::install(model, quant.unwrap_or_default(), 0));
        *self.job.lock().unwrap_or_else(|e| e.into_inner()) = Some(job.clone());
        self.sweep(rec);
        let (staged, yielded) = {
            let staging = self.stage_pair(&job, start, None, None, true);
            tokio::pin!(staging);
            tokio::select! {
                staged = &mut staging => (staged, false),
                () = update_starts(state) => {
                    job.cancel.send_replace(true);
                    (staging.await, true)
                }
            }
        };
        self.job.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(folder);
        job.finished.send_replace(true);
        match staged {
            _ if yielded => Ok(Some(UPDATING)),
            Err(_) if job.cancelled() => {
                self.catch_up.say(Some(format!(
                    "Preparing Sidepull {} was cancelled. Start Local to continue. The previous runtime is kept.",
                    self.required_version(self.effective_server())
                )));
                Ok(Some(Turn::Settled))
            }
            Err(e) => Err(e),
            Ok(()) => Ok(None),
        }
    }

    /// Switches the record to the staged runtime, then starts Local on it unless it is stopped.
    async fn activate_skipped(self: &Arc<Self>, state: &Path) -> Result<Turn> {
        let activated = {
            let _ops = self.runtime.hold().await;
            let Some(_folder) = self.try_lock().await? else { return Ok(INSTALLING) };
            let Some(_no_updater) = crate::upgrade::try_lock_updates(state)? else { return Ok(UPDATING) };
            let Some(_lease) = self.take_worker_lease().await? else { return Ok(WORKER_BUSY) };
            let Some(mut pair) = self.skipped_pair()? else { return Ok(INSTALLING) };
            pair.active = !self.runtime.stopped();
            if self.runtime.closing() {
                return Ok(Turn::Done);
            }
            match self.activate_pair(&mut pair).await {
                Ok(()) => Ok(pair.active),
                Err(e) => {
                    if self.load_record()? == pair.next() {
                        self.write_record(&pair.original)?;
                    }
                    std::fs::remove_file(self.root.join(PAIR)).context("dropping a staged Local update")?;
                    Err(e)
                }
            }
        };
        if activated? { self.check_skipped().await } else { Ok(Turn::Settled) }
    }

    pub(super) fn retire_skipped(&self, pair: &Pair) -> Result<()> {
        std::fs::remove_file(self.root.join(PAIR)).context("finishing the Local update")?;
        let rt = &pair.replacement;
        for sha in [Some(&rt.worker), rt.source.as_ref(), rt.uv.as_ref()].into_iter().flatten() {
            self.discard_download(sha);
        }
        self.catch_up.wake();
        Ok(())
    }

    /// Deletes a finished download unless another name shares its file, so one a person linked in stays.
    fn discard_download(&self, sha: &str) {
        let path = self.root.join(DOWNLOADS).join(sha);
        let Ok(meta) = std::fs::symlink_metadata(&path) else { return };
        #[cfg(unix)]
        let shared = std::os::unix::fs::MetadataExt::nlink(&meta) != 1;
        #[cfg(not(unix))]
        let shared = false;
        if download_name(sha) && meta.is_file() && !shared && !linked(&self.root.join(DOWNLOADS)) {
            let _ = std::fs::remove_file(path);
        }
    }

    pub(super) fn skipped_failed(&self, pair: &Pair, why: Option<String>) {
        let kept = pair.original.runtime.as_ref().map_or("previous", |rt| rt.version.as_str());
        self.catch_up.say(Some(format!(
            "Sidepull {} failed its first decision check{}. The {kept} runtime is kept. Inspan checks the new one \
             again when you start Local or when its service restarts.",
            pair.replacement.version,
            why.map(|why| format!(": {why}")).unwrap_or_default()
        )));
    }
}
