//! Checks that only Local depends on. When the update that installed this release staged no worker, as the updaters
//! before v1.10.0 and a manual install do, the service prepares the pair itself. When Local was stopped during the
//! update, its first start checks the staged worker. Either way the old runtime stays until the new worker answers a
//! decision, and a failure never touches the Inspan executable.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

const FIRST_RETRY: Duration = Duration::from_secs(60);
const LAST_RETRY: Duration = Duration::from_secs(60 * 60);
const BLOCKED_PAUSE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(in crate::unridden) struct CatchUp {
    progress: Mutex<Option<String>>,
    wake: tokio::sync::Notify,
    running: AtomicBool,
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
        let start = match self.local_check() {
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
            m.tend();
        });
    }

    /// Wakes the background work, or starts it if this service had none so far.
    fn tend(self: &Arc<Self>) {
        if self.catch_up.running.swap(true, Ordering::SeqCst) {
            return self.catch_up.wake();
        }
        tokio::spawn(self.clone().keep_catching_up());
    }

    /// Puts a pending check back in force after an update ended without replacing this release.
    pub(crate) fn resume_check(self: &Arc<Self>) {
        let handed_over = || -> Result<bool> {
            let Some(check) = self.local_check()? else { return Ok(false) };
            Ok(check.waits() && check.original != check.next() && self.load_record()? == check.original)
        };
        if self.runtime.closing() {
            return;
        }
        match handed_over() {
            Ok(true) => self.tend(),
            Ok(false) if self.not_switching().is_ok() => self.forget_switch(),
            _ => {}
        }
    }

    /// Drops the reason that a start refused during a switch left, once the switch has ended.
    fn forget_switch(&self) {
        if self.runtime.failure().as_deref() == Some(SWITCHING) {
            self.runtime.stay_stopped();
        }
    }

    /// What Local waits for while the service prepares or retries this release's runtime.
    pub(crate) fn catching_up(&self) -> Option<String> {
        let progress = self.catch_up.progress.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        self.behind().map(|_| progress)
    }

    pub(super) fn catch_up_starts_worker(&self) -> bool {
        let failed = matches!(self.local_check(), Ok(Some(check)) if check.phase == Phase::Failed);
        !failed && self.catching_up().is_some() && !self.runtime.stopped()
    }

    pub(crate) fn retry_catch_up(self: &Arc<Self>) {
        if self.catching_up().is_some() {
            self.tend();
        } else {
            self.resume_check();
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

    fn local_check(&self) -> Result<Option<Pair>> {
        Pair::check(&self.root, HERE)
    }

    pub(crate) fn checking_local_only(&self) -> bool {
        matches!(self.local_check(), Ok(Some(check)) if check.waits())
    }

    async fn keep_catching_up(self: Arc<Self>) {
        let mut pause = FIRST_RETRY;
        loop {
            match self.catch_up_once().await {
                Ok(Turn::Done) => {
                    self.catch_up.say(None);
                    self.catch_up.running.store(false, Ordering::SeqCst);
                    return self.resume_check();
                }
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
        let mine = self.local_check()?;
        let now = self.load_record()?;
        if let Some(check) = &mine
            && check.waits()
            && now == check.next()
        {
            return if check.phase == Phase::Testing { self.check_skipped().await } else { Ok(Turn::Settled) };
        }
        let staged = mine.as_ref().is_some_and(|check| check.phase != Phase::Failed && check.original == now);
        if !staged && self.behind().is_none() {
            if mine.is_some() {
                let Some(_folder) = self.try_lock().await? else { return Ok(INSTALLING) };
                remove_if_there(&check_path(&self.root, HERE)).context("dropping a finished Local update")?;
            }
            self.clear_unused_runtimes().await;
            return Ok(Turn::Done);
        }
        if crate::upgrade::update_lock_held(state)?
            || Pair::read(&self.root)?.is_some_and(|p| p.previous.as_deref() == Some(HERE))
        {
            return Ok(UPDATING);
        }
        if !staged && let Some(turn) = self.stage_skipped(state, &now).await? {
            return Ok(turn);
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
            let Some(mut pair) = self.local_check()? else { return Ok(INSTALLING) };
            let restored = pair.phase == Phase::Deferred;
            pair.active = !restored && !self.runtime.stopped();
            if self.runtime.closing() {
                return Ok(Turn::Done);
            }
            match self.activate_pair(&mut pair).await {
                Ok(()) => {
                    self.forget_switch();
                    Ok(pair.active)
                }
                Err(e) => {
                    if self.load_record()? == pair.next() {
                        self.write_record(&pair.original)?;
                    }
                    pair.remove(&self.root).context("dropping a staged Local update")?;
                    Err(e)
                }
            }
        };
        if activated? { self.check_skipped().await } else { Ok(Turn::Settled) }
    }

    pub(super) fn retire_check(&self, pair: &Pair) -> Result<()> {
        pair.remove(&self.root).context("finishing the Local update")?;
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

    /// Says why the check failed and what is left to try. A previous runtime that this release can still run needs no
    /// second check, so only one that it can't run keeps the pair for a retry.
    pub(super) fn check_failed(&self, pair: &Pair, why: Option<String>) -> Result<()> {
        let version = &pair.replacement.version;
        let failed = format!(
            "Sidepull {version} failed its first decision check{}.",
            why.map(|why| format!(": {why}")).unwrap_or_default()
        );
        if self.behind().is_none() {
            pair.remove(&self.root).context("dropping a failed Local update")?;
            let left = match &pair.original.runtime {
                Some(old) if old.dir != pair.replacement.dir => {
                    format!(" The previous {} runtime is back.", old.version)
                }
                _ => String::new(),
            };
            let step = if self.needs_repair(self.effective_server()) { REPAIR } else { "Start Local to try it again." };
            self.runtime.fail(format!("{failed}{left} {step}"));
            return Ok(());
        }
        let kept = pair.original.runtime.as_ref().map_or("previous", |rt| rt.version.as_str());
        self.catch_up.say(Some(format!(
            "{failed} The {kept} runtime is kept. Inspan checks the new one again when you start Local or when its \
             service restarts."
        )));
        Ok(())
    }
}
