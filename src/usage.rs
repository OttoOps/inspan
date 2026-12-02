use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::t3::BoxFut;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub left: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
}

/// An observation whose `resets_at` has passed describes a window that is over,
/// so inspan drops it and treats the instance as reporting no usage.
pub trait UsageSource: Send + Sync {
    fn usage<'a>(&'a self, instances: &'a [String]) -> BoxFut<'a, Result<BTreeMap<String, Usage>>>;

    fn instance_settings(&self) -> Value {
        Value::Null
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub id: String,
    pub driver: String,
    pub config: Value,
}

/// Reports `None` when it cannot read the instance's usage, after logging why.
pub trait DriverUsage: Send + Sync {
    fn usage<'a>(&'a self, instance: &'a Instance) -> BoxFut<'a, Option<Usage>>;
}

pub struct T3Usage {
    settings: PathBuf,
    drivers: BTreeMap<String, Arc<dyn DriverUsage>>,
}

impl T3Usage {
    pub fn new(settings: PathBuf) -> T3Usage {
        T3Usage { settings, drivers: BTreeMap::new() }
    }

    pub fn with(mut self, driver: &str, source: Arc<dyn DriverUsage>) -> T3Usage {
        self.drivers.insert(driver.into(), source);
        self
    }

    pub fn production() -> T3Usage {
        let settings = crate::t3_http::t3_home().join("userdata").join("settings.json");
        T3Usage::new(settings)
            .with(crate::claude_usage::DRIVER, Arc::new(crate::claude_usage::ClaudeUsage::production()))
    }

    fn instances(&self) -> Result<Value> {
        match std::fs::read_to_string(&self.settings) {
            Ok(raw) => serde_json::from_str::<Value>(&raw)
                .map(|v| v["providerInstances"].clone())
                .with_context(|| format!("{} is not JSON", self.settings.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
            Err(e) => Err(e).with_context(|| format!("could not read {}", self.settings.display())),
        }
    }
}

pub fn resolve(instances: &Value, id: &str) -> Instance {
    let entry = &instances[id];
    let driver = entry["driver"].as_str().unwrap_or(id).to_string();
    Instance { id: id.into(), driver, config: entry["config"].clone() }
}

impl UsageSource for T3Usage {
    fn usage<'a>(&'a self, instances: &'a [String]) -> BoxFut<'a, Result<BTreeMap<String, Usage>>> {
        Box::pin(async move {
            let known = self.instances()?;
            let mut out = BTreeMap::new();
            for id in instances {
                let instance = resolve(&known, id);
                let Some(source) = self.drivers.get(&instance.driver) else { continue };
                if let Some(u) = source.usage(&instance).await {
                    out.insert(id.clone(), u);
                }
            }
            Ok(out)
        })
    }

    fn instance_settings(&self) -> Value {
        self.instances().unwrap_or_else(|e| {
            tracing::warn!("could not read T3's instance settings: {e:#}");
            Value::Null
        })
    }
}
