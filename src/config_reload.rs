use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::config::Config;
use crate::config_edit::Document;
use crate::wf::Wf;

#[derive(Debug, Serialize)]
pub struct Reloaded {
    pub restart: Vec<&'static str>,
}

impl Wf {
    pub async fn reload_config(&self) -> Result<Reloaded> {
        let _g = self.config_lock.lock().await;
        let pub_g = self.config_publish_lock.lock().await;
        self.reload_locked(&pub_g)
    }

    pub async fn reload_workflow(&self) -> Reloaded {
        let _g = self.config_lock.lock().await;
        self.models_rev.fetch_add(1, Ordering::AcqRel);
        self.refresh_skills();
        self.changed();
        tracing::info!("workflow config reloaded");
        Reloaded { restart: Vec::new() }
    }

    pub(crate) fn reload_locked(&self, pub_g: &tokio::sync::MutexGuard<'_, ()>) -> Result<Reloaded> {
        let path = self.config_path();
        let mut next: Config = Document::read(&path)
            .and_then(|file| Ok(file.config()?))
            .with_context(|| format!("config {}", path.display()))?;
        let prev = self.config();
        let restart = next.hold_restart_only(&prev);
        let flow_changed = flow_inputs(&prev) != flow_inputs(&next);
        let next = Arc::new(next);
        self.activity.apply_config_change(&prev, &next, || {
            self.publish_config_locked(pub_g, next.clone());
        });
        if flow_changed {
            self.store.flow_written_or_retry();
        }
        self.models_rev.fetch_add(1, Ordering::AcqRel);
        self.refresh_skills();
        self.changed();
        tracing::info!(?restart, "config reloaded");
        Ok(Reloaded { restart })
    }
}

fn flow_inputs(c: &Config) -> serde_json::Value {
    serde_json::json!([c.flow, c.max_tickets_total, c.active_work_cap()])
}
