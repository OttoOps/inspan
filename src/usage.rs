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

    fn settings_are_the_servers(&self) -> bool {
        true
    }

    fn codex_host(&self) -> crate::reviewer_env::CodexHost {
        crate::reviewer_env::CodexHost::default()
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
    local: bool,
    codex: crate::reviewer_env::CodexHost,
}

impl T3Usage {
    pub fn new(settings: PathBuf) -> T3Usage {
        T3Usage { settings, drivers: BTreeMap::new(), local: false, codex: Default::default() }
    }

    pub fn with_codex_host(mut self, host: crate::reviewer_env::CodexHost) -> T3Usage {
        self.codex = host;
        self
    }

    pub fn with(mut self, driver: &str, source: Arc<dyn DriverUsage>) -> T3Usage {
        self.drivers.insert(driver.into(), source);
        self
    }

    pub fn production() -> T3Usage {
        let settings = crate::t3_http::t3_home().join("userdata").join("settings.json");
        let usage = T3Usage::new(settings)
            .with(crate::claude_usage::DRIVER, Arc::new(crate::claude_usage::ClaudeUsage::production()));
        T3Usage { local: true, ..usage }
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
            let reads = instances.iter().filter_map(|id| {
                let instance = resolve(&known, id);
                let source = self.drivers.get(&instance.driver)?.clone();
                Some(async move { source.usage(&instance).await.map(|u| (id.clone(), u)) })
            });
            Ok(futures_util::future::join_all(reads).await.into_iter().flatten().collect())
        })
    }

    fn settings_are_the_servers(&self) -> bool {
        !self.local || crate::t3_http::settings_are_the_servers()
    }

    fn codex_host(&self) -> crate::reviewer_env::CodexHost {
        if self.local { crate::reviewer_env::CodexHost::production() } else { self.codex.clone() }
    }

    fn instance_settings(&self) -> Value {
        self.instances().unwrap_or_else(|e| {
            tracing::warn!("could not read T3's instance settings: {e:#}");
            Value::Null
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Meeting(tokio::sync::Barrier);

    impl DriverUsage for Meeting {
        fn usage<'a>(&'a self, _: &'a Instance) -> BoxFut<'a, Option<Usage>> {
            Box::pin(async move {
                self.0.wait().await;
                Some(Usage { left: 50.0, resets_at: None })
            })
        }
    }

    #[tokio::test]
    async fn instances_are_read_at_the_same_time() {
        let dir = tempfile::tempdir().unwrap();
        let both = Arc::new(Meeting(tokio::sync::Barrier::new(2)));
        let source = T3Usage::new(dir.path().join("settings.json")).with("a", both.clone()).with("b", both);
        let ids = ["a".to_string(), "b".to_string(), "unknown".to_string()];
        let read = tokio::time::timeout(std::time::Duration::from_secs(1), source.usage(&ids)).await;
        let read = read.expect("the second read waited for the first").unwrap();
        assert_eq!(read.keys().collect::<Vec<_>>(), ["a", "b"]);
    }
}
