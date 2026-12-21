pub use inspan_core::usage::*;

use anyhow::Result;

use crate::clock::{iso, plus_minutes};
use crate::wf::Wf;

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
