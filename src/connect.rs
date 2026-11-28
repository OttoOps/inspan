use std::sync::Arc;
use std::time::Duration;

use crate::app::App;

#[derive(Clone, Copy, Debug)]
pub struct Retry {
    pub first: Duration,
    pub max: Duration,
}

impl Default for Retry {
    fn default() -> Retry {
        Retry { first: Duration::from_secs(1), max: Duration::from_secs(15) }
    }
}

pub fn spawn(app: Arc<App>, retry: Retry) -> tokio::task::JoinHandle<()> {
    tokio::spawn(keep_connected(app, retry))
}

async fn keep_connected(app: Arc<App>, retry: Retry) {
    let mut handled: Option<u64> = None;
    let mut failures = 0u32;
    let mut wait = retry.first;
    loop {
        let st = app.t3.status();
        if st.connected && handled == Some(st.reconnects) {
            tokio::time::sleep(retry.max).await;
            continue;
        }
        let started = std::time::Instant::now();
        match app.refresh_t3_catalog().await {
            Ok(n) => {
                handled = Some(app.t3.status().reconnects);
                tracing::info!(tools = n, "T3 catalog loaded");
                if let Err(e) = app.wf.check_pools().await {
                    tracing::error!(
                        "pools: {}; every pick from the pool fails until the config is fixed",
                        app.t3.redact(format!("{e:#}"))
                    );
                }
                app.wf.kick_watcher();
                app.wf.changed();
                failures = 0;
                wait = retry.first;
            }
            Err(e) => {
                let e = app.t3.redact(e);
                if failures == 0 {
                    tracing::warn!("T3 not reachable, retrying every {:?} at most: {e}", retry.max);
                    app.wf.changed();
                } else {
                    tracing::debug!(failures, "T3 still not reachable: {e}");
                }
                handled = None;
                failures += 1;
                tokio::time::sleep(wait.saturating_sub(started.elapsed())).await;
                wait = (wait * 2).min(retry.max);
            }
        }
    }
}
