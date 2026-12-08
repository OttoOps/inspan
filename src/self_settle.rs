use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::harness::Organize;
use crate::store::SelfSettle;
use crate::wf::{ACTIVE, ENDED_BADLY, Wf};

const GIVE_UP_MINUTES: f64 = 24.0 * 60.0;

fn mid_turn(th: &Value) -> bool {
    let status = th["status"].as_str().unwrap_or("");
    ACTIVE.contains(&status) || status == "waiting"
}

pub fn targets_caller(caller: &str, input: &Value) -> bool {
    let own = match &input["threadId"] {
        Value::Null => true,
        Value::String(t) => t.is_empty() || t == caller,
        _ => false,
    };
    own && input["environmentId"].as_str().is_none_or(str::is_empty)
}

impl Wf {
    pub async fn settle_self(&self, caller: &str) -> Result<Value> {
        let th = match self.read_thread(caller).await {
            Ok(th) => th,
            Err(e) if e.is_not_found() => bail!("thread {caller} not found in T3"),
            Err(e) => bail!("cannot read thread {caller} in T3 to settle it after this turn: {e}; try again"),
        };
        if !mid_turn(&th) {
            self.harness().organize(caller, Organize::Settle).await?;
            return Ok(json!({"threadId": caller, "action": "settle", "settled": true}));
        }
        let Some(run) = th["activeRunId"].as_str().or(th["latestRunId"].as_str()).map(String::from) else {
            bail!("T3 names no run for thread {caller}, so inspan cannot hold its settle until this turn ends");
        };
        self.store.self_settle_put(caller, &SelfSettle { run: Some(run), at: self.now() })?;
        Ok(json!({
            "threadId": caller, "action": "settle", "settled": false, "deferred": true,
            "message": "This thread is mid-turn, so inspan settles it once the turn ends."
        }))
    }

    pub async fn cancel_self_settle(&self, thread: &str) -> Result<()> {
        let _g = self.lock.lock().await;
        self.store.self_settle_drop(thread)?;
        Ok(())
    }

    pub(crate) async fn apply_self_settles(&self, actions: &mut Vec<String>) -> Result<()> {
        for (thread, pending) in self.store.self_settles()? {
            let th = match self.read_thread(&thread).await {
                Ok(th) => th,
                Err(e) if e.is_not_found() => {
                    self.store.self_settle_remove(&thread, &pending)?;
                    actions.push(format!("dropped the settle of {thread}: thread gone"));
                    continue;
                }
                Err(_) => continue,
            };
            let busy = mid_turn(&th);
            if busy && self.mins(Some(&pending.at)).is_none_or(|m| m < GIVE_UP_MINUTES) {
                continue;
            }
            let status = th["status"].as_str().unwrap_or("");
            let newer_run =
                pending.run.as_deref().zip(th["latestRunId"].as_str()).is_some_and(|(asked, latest)| asked != latest);
            let skip = if th["settled"] == true || th["archived"] == true {
                Some("already settled or archived")
            } else if ENDED_BADLY.contains(&status) || status == "rolled_back" {
                Some("its turn did not finish")
            } else if newer_run {
                Some("a newer turn started")
            } else if busy {
                Some("its turn has not ended in a day")
            } else {
                None
            };
            if let Some(why) = skip {
                self.store.self_settle_remove(&thread, &pending)?;
                actions.push(format!("dropped the settle of {thread}: {why}"));
                continue;
            }
            match self.harness().organize(&thread, Organize::Settle).await {
                Ok(()) => {
                    self.store.self_settle_remove(&thread, &pending)?;
                    actions.push(format!("settled {thread} after its turn ended"));
                }
                Err(e) => tracing::warn!("settling {thread} after its turn failed: {}", self.t3.redact(e.to_string())),
            }
        }
        Ok(())
    }
}
