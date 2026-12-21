pub use inspan_core::board_update::*;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::Result;
use serde_json::{Value, json};

use crate::board::RestartView;
use crate::release::Version;
use crate::wf::Wf;

impl Wf {
    pub fn set_updater(&self, u: Updater) {
        *self.updater.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(u));
        self.watch_update();
    }

    fn updater(&self) -> Option<Arc<Updater>> {
        self.updater.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn update_progress(&self) -> Option<UpdateProgress> {
        progress(&self.updater()?.state_dir)
    }

    pub fn restart_view(&self) -> RestartView {
        let drain = crate::server::Grace::default().drain;
        RestartView {
            calls: self.drain.in_flight(),
            drain_secs: crate::upgrade::restart_drains().then_some(drain.as_secs()),
        }
    }

    fn update_running(&self) -> bool {
        self.updater().is_some_and(|u| crate::upgrade::update_lock_held(&u.state_dir).unwrap_or(false))
    }

    pub fn public_update_progress(&self) -> Option<UpdateProgress> {
        self.update_progress().map(|p| self.public(p))
    }

    fn public(&self, mut p: UpdateProgress) -> UpdateProgress {
        let clean = |t: String| public_text(&self.t3.redact(t));
        p.error = p.error.map(clean);
        p.note = p.note.map(clean);
        p
    }

    pub(crate) fn with_update_progress(&self, mut view: Value) -> Value {
        let Some(p) = self.public_update_progress() else { return view };
        match &mut view {
            Value::Object(m) => {
                m.insert("progress".into(), json!(p));
                view
            }
            _ => json!({ "progress": p }),
        }
    }

    pub async fn start_update(&self) -> Result<UpdateProgress, Box<StartRefused>> {
        let u = self.updater().ok_or_else(|| Box::new(StartRefused::Unavailable))?;
        let shown = |p: Option<UpdateProgress>| p.map(|p| self.public(p));
        let Ok(_gate) = u.gate.try_lock() else {
            return Err(Box::new(StartRefused::Busy(shown(progress(&u.state_dir)))));
        };
        let dir = &u.state_dir;
        let failed = |e: anyhow::Error| {
            Box::new(StartRefused::Failed(public_text(&self.t3.redact(format!("{e:#}"))), shown(progress(dir))))
        };
        let lock = crate::upgrade::try_lock_updates(dir).map_err(failed)?;
        let Some(lock) = lock else {
            return Err(Box::new(StartRefused::Busy(shown(progress(dir)))));
        };
        if let Some(install) = &u.install_dir
            && crate::upgrade::update_lock_held(install).map_err(failed)?
        {
            return Err(Box::new(StartRefused::Busy(shown(progress(dir)))));
        }
        if let Some(p) = read_progress(dir).filter(UpdateProgress::launching) {
            return Err(Box::new(StartRefused::Busy(shown(Some(p)))));
        }
        let to = self.release.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let to = to.filter(|v| *v > Version::current()).map(|v| v.to_string());
        crate::release::releases_url().map_err(failed)?;
        let started = UpdateProgress::new(UpdateStage::Started, to);
        write_progress(dir, &started).map_err(failed)?;
        drop(lock);
        self.changed();
        self.watch_update();
        let job = UpdateJob::new(u.exe.clone(), dir.clone(), u.port, &started.id);
        let launched = match tokio::time::timeout(LAUNCH_DEADLINE, u.launcher.launch(&job)).await {
            Ok(r) => r,
            Err(_) => Err(anyhow::anyhow!("the service manager did not answer in {}s", LAUNCH_DEADLINE.as_secs())),
        };
        if let Err(e) = launched {
            let mut why = started.clone();
            why.stage = UpdateStage::Failed;
            why.error = Some(format!("could not start the update: {e:#}"));
            why.at = jiff::Timestamp::now().to_string();
            let still_started =
                |p: Option<&UpdateProgress>| p.is_some_and(|p| p.id == started.id && p.stage == UpdateStage::Started);
            if let Ok(false) = write_progress_if(dir, &why, still_started) {
                self.changed();
                return Ok(self.public(read_progress(dir).filter(|p| p.id == started.id).unwrap_or(started)));
            }
            self.changed();
            let why = self.public(why);
            return Err(Box::new(StartRefused::Failed(why.error.clone().unwrap_or_default(), Some(why))));
        }
        Ok(started)
    }

    fn watch_update(&self) {
        if tokio::runtime::Handle::try_current().is_err() || self.update_watch.swap(true, Ordering::AcqRel) {
            return;
        }
        let me = self.me.clone();
        tokio::spawn(async move {
            let mut last = None;
            loop {
                let Some(wf) = me.upgrade() else { return };
                let now = wf.update_progress();
                if now != last {
                    wf.changed();
                    last = now.clone();
                }
                let settled =
                    |p: &Option<UpdateProgress>| p.as_ref().is_none_or(|p| p.stage.finished()) && !wf.update_running();
                if settled(&now) {
                    wf.update_watch.store(false, Ordering::Release);
                    let again = wf.update_progress();
                    if again != last {
                        wf.changed();
                        last = again.clone();
                    }
                    if settled(&again) || wf.update_watch.swap(true, Ordering::AcqRel) {
                        return;
                    }
                }
                drop(wf);
                tokio::time::sleep(POLL).await;
            }
        });
    }
}
