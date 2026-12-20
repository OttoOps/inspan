use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::clock::{iso, plus_minutes};
use crate::t3::BoxFut;
use crate::wf::Wf;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub left: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    pub usage: BTreeMap<String, Usage>,
    pub unread: BTreeMap<String, String>,
    pub seen: BTreeMap<String, u64>,
}

static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Orders observations of an instance across concurrent reads; a source stamps
/// each instance in `seen` as its result arrives.
pub fn next_read() -> u64 {
    READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

/// An observation whose `resets_at` has passed describes a window that is over,
/// so inspan drops it and treats the instance as reporting no usage.
/// `unread` gives the reason for an instance the source could not read.
pub trait UsageSource: Send + Sync {
    fn usage<'a>(&'a self, instances: &'a [String]) -> BoxFut<'a, Result<Readings>>;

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

/// Reports why when it cannot read the instance's usage.
pub trait DriverUsage: Send + Sync {
    fn usage<'a>(&'a self, instance: &'a Instance) -> BoxFut<'a, Result<Usage, String>>;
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
    fn usage<'a>(&'a self, instances: &'a [String]) -> BoxFut<'a, Result<Readings>> {
        Box::pin(async move {
            let known = self.instances()?;
            let reads = instances.iter().map(|id| {
                let instance = resolve(&known, id);
                let source = self.drivers.get(&instance.driver).cloned();
                async move {
                    let read = match source {
                        Some(source) => source.usage(&instance).await,
                        None => Err(format!("inspan has no usage source for driver {}", instance.driver)),
                    };
                    (id.clone(), read, next_read())
                }
            });
            let mut out = Readings::default();
            for (id, read, seen) in futures_util::future::join_all(reads).await {
                out.seen.insert(id.clone(), seen);
                match read {
                    Ok(u) => {
                        out.usage.insert(id, u);
                    }
                    Err(why) => {
                        out.unread.insert(id, why);
                    }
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

const API_CALL_KEEP_MINUTES: f64 = 400.0 * 24.0 * 60.0;

/// One call to a model service that inspan makes itself, such as TypeSafe. It holds no request or answer content.
/// A board decision also records the weights and rubric version it was answered with.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiCall {
    pub service: String,
    pub at: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub latency_ms: u64,
    pub outcome: String,
    pub weights: Option<String>,
    pub rubric: Option<String>,
}

/// What a board decision was answered by. `model` is the API ID the model answered as, which Unridden GGUFs can
/// share, so `weights` tells them apart; `rubric` is the version of the feature's questions. Hosted weights are not published, so they are `None`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionKey {
    pub provider: String,
    pub model: String,
    pub weights: Option<String>,
    pub rubric: String,
}

impl DecisionKey {
    pub fn cache_key(&self) -> String {
        let identity = |rubric: &str| {
            serde_json::to_string(&(&self.provider, &self.model, &self.weights, rubric)).expect("strings serialize")
        };
        if self.provider == "unridden"
            && self.model == crate::unridden_pins::GLIMMER_API_MODEL
            && let Some((scope, day)) = self.rubric.rsplit_once('.')
            && scope.starts_with("activity-p1-")
            && day.parse::<jiff::civil::Date>().is_ok()
        {
            return format!("daily:{}:{day}", identity(scope));
        }
        identity(&self.rubric)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiTotals {
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub outcomes: BTreeMap<String, u64>,
    pub models: BTreeMap<String, u64>,
    pub rubrics: BTreeMap<String, u64>,
}

impl Wf {
    pub fn record_api_call(&self, call: ApiCall) -> tokio::task::JoinHandle<()> {
        let before = iso(plus_minutes(self.clock.now(), -API_CALL_KEEP_MINUTES));
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = store.api_call_put(&call, &before) {
                tracing::warn!("could not record the usage of a {} call: {e:#}", call.service);
            }
        })
    }

    pub fn api_usage(&self, service: &str, since: Option<&str>) -> Result<ApiTotals> {
        let mut totals = ApiTotals::default();
        for call in self.store.api_calls(service, since)? {
            totals.calls += 1;
            totals.input_tokens += call.input_tokens;
            totals.output_tokens += call.output_tokens;
            *totals.outcomes.entry(call.outcome).or_default() += 1;
            *totals.models.entry(call.model).or_default() += 1;
            if let Some(rubric) = call.rubric {
                *totals.rubrics.entry(rubric).or_default() += 1;
            }
        }
        Ok(totals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Meeting(tokio::sync::Barrier);

    impl DriverUsage for Meeting {
        fn usage<'a>(&'a self, _: &'a Instance) -> BoxFut<'a, Result<Usage, String>> {
            Box::pin(async move {
                self.0.wait().await;
                Ok(Usage { left: 50.0, resets_at: None })
            })
        }
    }

    #[derive(Default)]
    struct Slow {
        started: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }

    impl DriverUsage for Slow {
        fn usage<'a>(&'a self, i: &'a Instance) -> BoxFut<'a, Result<Usage, String>> {
            Box::pin(async move {
                if i.id == "slow" {
                    self.started.notify_one();
                    self.release.notified().await;
                }
                Ok(Usage { left: 50.0, resets_at: None })
            })
        }
    }

    #[test]
    fn a_decision_key_differs_by_provider_weights_and_rubric() {
        let base = DecisionKey {
            provider: "unridden".into(),
            model: "unridden-1".into(),
            weights: Some("sha256:e4b".into()),
            rubric: "activity-1".into(),
        };
        let others = [
            DecisionKey { provider: "typesafe".into(), ..base.clone() },
            DecisionKey { weights: Some("sha256:26b".into()), ..base.clone() },
            DecisionKey { weights: None, ..base.clone() },
            DecisionKey { rubric: "activity-2".into(), ..base.clone() },
            DecisionKey { model: "unridden-2".into(), ..base.clone() },
        ];
        for other in &others {
            assert_ne!(other.cache_key(), base.cache_key(), "{other:?}");
        }
        let joined = DecisionKey { provider: "a\",\"b".into(), model: "c".into(), weights: None, rubric: "d".into() };
        let split = DecisionKey { provider: "a".into(), model: "b\",\"c".into(), weights: None, rubric: "d".into() };
        assert_ne!(joined.cache_key(), split.cache_key());
    }

    #[tokio::test]
    async fn each_instance_is_stamped_when_its_own_read_finishes() {
        let dir = tempfile::tempdir().unwrap();
        let slow = Arc::new(Slow::default());
        let source = Arc::new(
            T3Usage::new(dir.path().join("settings.json")).with("slow", slow.clone()).with("fast", slow.clone()),
        );
        let batch = tokio::spawn({
            let source = source.clone();
            async move { source.usage(&["fast".to_string(), "slow".to_string()]).await.unwrap() }
        });
        slow.started.notified().await;
        let later = source.usage(&["fast".to_string()]).await.unwrap();
        slow.release.notify_one();
        let batch = batch.await.unwrap();
        assert!(batch.seen["fast"] < later.seen["fast"], "{batch:?} {later:?}");
        assert!(later.seen["fast"] < batch.seen["slow"], "{batch:?} {later:?}");
    }

    #[tokio::test]
    async fn instances_are_read_at_the_same_time() {
        let dir = tempfile::tempdir().unwrap();
        let both = Arc::new(Meeting(tokio::sync::Barrier::new(2)));
        let source = T3Usage::new(dir.path().join("settings.json")).with("a", both.clone()).with("b", both);
        let ids = ["a".to_string(), "b".to_string(), "unknown".to_string()];
        let read = tokio::time::timeout(std::time::Duration::from_secs(1), source.usage(&ids)).await;
        let read = read.expect("the second read waited for the first").unwrap();
        assert_eq!(read.usage.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(read.unread["unknown"], "inspan has no usage source for driver unknown");
        assert_eq!(read.seen.keys().collect::<Vec<_>>(), ["a", "b", "unknown"]);
    }
}
