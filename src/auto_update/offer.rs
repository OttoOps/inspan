use std::sync::Mutex;

use anyhow::Result;
use serde::Serialize;

use super::{RECHECK, locked};
use crate::board_update::public_text;
use crate::config::Config;
use crate::wf::Wf;

const ANSWER: &str = "auto_update_offer";
const ENABLED: &str = "enabled";
const DISMISSED: &str = "dismissed";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateOffer {
    pub gh_problem: Option<String>,
}

#[derive(Default)]
pub(crate) struct State {
    found: Mutex<Option<AutoUpdateOffer>>,
}

fn open_to_offer(c: &Config) -> bool {
    c.update_check && !c.auto_update
}

impl Wf {
    pub(crate) fn auto_update_offer(&self) -> Option<AutoUpdateOffer> {
        if !open_to_offer(&self.config()) {
            return None;
        }
        let AutoUpdateOffer { gh_problem } = locked(&self.auto.offer.found).clone()?;
        let unanswered = matches!(self.store.meta_get(ANSWER), Ok(None));
        unanswered.then(|| AutoUpdateOffer { gh_problem: gh_problem.map(|why| public_text(&self.t3.redact(why))) })
    }

    pub fn dismiss_auto_update_offer(&self) -> Result<()> {
        self.answer_auto_update_offer(DISMISSED)?;
        self.changed();
        Ok(())
    }

    pub(crate) fn auto_update_seen(&self, on: bool) {
        if on && let Err(e) = self.answer_auto_update_offer(ENABLED) {
            tracing::warn!("could not record that automatic updates were turned on: {e:#}");
        }
    }

    fn answer_auto_update_offer(&self, answer: &str) -> Result<()> {
        self.store.meta_update(ANSWER, |stored| stored.is_none().then(|| Some(answer.to_string())))?;
        Ok(())
    }

    pub async fn offer_auto_updates(&self) {
        let mut config = self.config_changes();
        while config.wait_for(|c| open_to_offer(c)).await.is_ok() {
            match self.store.meta_get(ANSWER) {
                Ok(Some(_)) => return,
                Ok(None) => self.show_offer(self.find_offer().await),
                Err(e) => tracing::warn!("could not read the answer to the automatic updates offer: {e:#}"),
            }
            tokio::select! {
                _ = config.wait_for(|c| !open_to_offer(c)) => {}
                () = tokio::time::sleep(RECHECK) => {}
            }
        }
    }

    async fn find_offer(&self) -> Option<AutoUpdateOffer> {
        let u = self.updater()?;
        match u.launcher.unavailable(&u.exe, u.port).await {
            Some(_) => None,
            None => Some(AutoUpdateOffer { gh_problem: u.launcher.cannot_verify().await }),
        }
    }

    fn show_offer(&self, next: Option<AutoUpdateOffer>) {
        let changed = std::mem::replace(&mut *locked(&self.auto.offer.found), next.clone()) != next;
        if changed {
            self.changed();
        }
    }
}
