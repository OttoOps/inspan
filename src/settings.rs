use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::config_edit::{self, Document, FieldError, MEMBER_CHECK_BUDGET, Rejected, Revision, effective};
use crate::field;
use crate::harness::to_json;
use crate::wf::Wf;

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct SettingsBody {
    pub revision: Revision,
    pub file: Map<String, Value>,
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<BTreeMap<String, String>>", optional))]
    pub renames: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Saved {
    pub revision: Revision,
    pub restart: Option<Vec<&'static str>>,
    pub warnings: Vec<String>,
    #[serde(skip)]
    pub changed: Vec<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SettingsView {
    pub path: String,
    pub revision: Revision,
    pub file: Option<Value>,
    pub values: Option<Value>,
    pub defaults: Value,
    pub running: Value,
    pub restart: Option<Vec<&'static str>>,
    pub errors: Vec<FieldError>,
}

impl Wf {
    pub async fn settings(&self) -> Result<SettingsView> {
        let _g = self.config_lock.lock().await;
        let path = self.config_path();
        let file = Document::read(&path)?;
        let running = self.config();
        let (values, restart, errors) = match file.config() {
            Ok(mut saved) => (Some(effective(&saved)), Some(saved.hold_restart_only(&running)), Vec::new()),
            Err(rejected) => (None, None, rejected.errors),
        };
        let mut defaults = effective(&Config::default());
        defaults["decisions"] =
            json!({ "activity": false, "replies": false, "ask": false, "launch": false, "glance": false });
        Ok(SettingsView {
            path: path.to_string_lossy().into_owned(),
            revision: file.revision().clone(),
            file: file.value().ok().map(crate::typesafe::mask_key),
            values,
            defaults,
            running: effective(&running),
            restart,
            errors,
        })
    }

    pub async fn save_settings(&self, body: SettingsBody) -> Result<Saved> {
        let path = self.config_path();
        let file = Document::read(&path)?;
        file.check_revision(&body.revision)?;
        let new = Value::Object(body.file);
        let changed = config_edit::changed_keys(&file.value().unwrap_or_else(|_| json!({})), &new);
        let before: Vec<String> = file
            .value()
            .ok()
            .and_then(|v| v.get("pools").and_then(Value::as_object).map(|p| p.keys().cloned().collect()))
            .unwrap_or_default();
        let draft = file.rewrite(new)?;
        check_renames(&before, draft.config(), &body.renames)?;
        let mut warnings = Vec::new();
        if let Some(why) = self.check_changed_pools(draft.config(), &draft.changed_pools()).await? {
            warnings.push(format!("pool members not checked against T3 ({why}); each pick checks them"));
        }

        let _g = self.config_lock.lock().await;
        let pub_g = self.config_publish_lock.lock().await;
        let revision = {
            let _dispatch = self.store.lock_activity_settings().await?;
            let auto_update = draft.config().auto_update;
            let revision = draft.save()?;
            self.auto_update_seen(auto_update);
            revision
        };
        // No await from the save to the reload, so a dropped request cannot leave a saved change unapplied.
        let restart = match self.reload_locked(&pub_g) {
            Ok(reloaded) => Some(reloaded.restart),
            Err(e) => {
                let why = self.t3.redact(format!("{e:#}"));
                warnings.push(format!("saved, but the service kept the config it was running: {why}"));
                None
            }
        };
        drop(pub_g);
        if !body.renames.is_empty() {
            match self.rename_slot_pools_locked(&body.renames) {
                Ok(moved) if !moved.is_empty() => {
                    drop(_g);
                    self.refresh_skills();
                    self.changed();
                }
                Ok(_) => {}
                Err(e) => {
                    let why = self.t3.redact(format!("{e:#}"));
                    warnings.push(format!("saved, but the workflow models still name the old pool: {why}"));
                }
            }
        }
        Ok(Saved { revision, restart, warnings, changed })
    }

    async fn check_changed_pools(&self, config: &Config, pools: &[&str]) -> Result<Option<String>, Rejected> {
        if pools.is_empty() {
            return Ok(None);
        }
        let harness = self.harness();
        let asked = harness.capabilities(None);
        let unchecked = match tokio::time::timeout(MEMBER_CHECK_BUDGET, asked).await {
            Ok(Ok(caps)) => {
                config_edit::check_members(config, pools, &to_json(&caps))?;
                return Ok(None);
            }
            Ok(Err(e)) => self.t3.redact(e.to_string()),
            Err(_) => "T3 did not answer in time".to_string(),
        };
        Ok(Some(unchecked))
    }
}

fn check_renames(before: &[String], config: &Config, renames: &BTreeMap<String, String>) -> Result<(), Rejected> {
    let errors: Vec<FieldError> = renames
        .iter()
        .filter_map(|(from, to)| {
            let reused = renames.values().any(|other| other == from);
            let why = if !before.contains(from) {
                format!("pool {from:?} is not in the saved pools, so it cannot be renamed to {to:?}")
            } else if config.pools.contains_key(from) && !reused {
                format!("pool {from:?} is still in pools, so it was not renamed to {to:?}")
            } else if !config.pools.contains_key(to) {
                format!("pool {from:?} was renamed to {to:?}, which is not in pools")
            } else {
                return None;
            };
            Some(FieldError { field: field::display(&["pools", to.as_str()]), message: why })
        })
        .collect();
    if errors.is_empty() { Ok(()) } else { Err(Rejected { errors }) }
}
