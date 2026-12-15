use std::future::Future;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use serde_json::Value;

use crate::flow_triage::{TriagePending, TriageRunning};
use crate::wf::Wf;

#[derive(Debug)]
pub(crate) struct Carded(pub String);

impl std::fmt::Display for Carded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Carded {}

fn undelivered(what: &str, r: &Result<Value>) -> Option<(String, String)> {
    match r {
        Err(e) if e.is::<Carded>() || e.is::<TriagePending>() || e.is::<TriageRunning>() => None,
        Err(e) => Some((what.to_string(), format!("{e:#}"))),
        Ok(v) => [v.get("launch").filter(|launch| launch["ok"] == false).unwrap_or(v), &v["launched"]]
            .into_iter()
            .find(|v| v["ok"] == false && v["card"].is_null())
            .map(|v| {
                (
                    v["label"].as_str().unwrap_or(what).to_string(),
                    v["error"].as_str().unwrap_or("it did not finish").to_string(),
                )
            })
            .or_else(|| failed_opt_ins(what, v)),
    }
}

fn failed_opt_ins(what: &str, v: &Value) -> Option<(String, String)> {
    let failed: Vec<&Value> = v["optIn"].as_array()?.iter().filter(|o| o["status"] != "added").collect();
    (!failed.is_empty()).then(|| {
        (
            what.to_string(),
            format!(
                "some issues could not be opted in: {}",
                Value::from(failed.into_iter().cloned().collect::<Vec<_>>())
            ),
        )
    })
}

impl Wf {
    pub(crate) async fn detached<F, Fut>(&self, what: &'static str, work: F) -> Result<Value>
    where
        F: FnOnce(Arc<Wf>) -> Fut,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        let me = self.me.upgrade().ok_or_else(|| anyhow!("{what}: the service is shutting down"))?;
        let (caller, waiting) = tokio::sync::oneshot::channel::<()>();
        let work = work(me.clone());
        let task = async move {
            let r = work.await;
            if let Err(e) = &r {
                tracing::warn!(what, "{what} failed: {}", me.redact(format!("{e:#}")));
            }
            if caller.is_closed()
                && let Some((label, why)) = undelivered(what, &r)
                && let Err(card) =
                    me.launch_failed(&label, &me.redact(format!("{what} failed after its caller left: {why}")))
            {
                tracing::warn!(what, "recording the failed {what} on the board failed: {card:#}");
            }
            r
        };
        let task = tokio::spawn(task);
        let _waiting = waiting;
        match task.await {
            Ok(r) => r,
            Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
            Err(e) => {
                tracing::warn!(what, "detached {what} task ended without a result: {e}");
                Err(anyhow!("{what} stopped before it finished: {e}"))
            }
        }
    }
}
