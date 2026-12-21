pub use inspan_core::steps::*;

use std::collections::BTreeSet;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::store::Store;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenLinksReport {
    pub warnings: Vec<String>,
    pub inspan_threads: Vec<String>,
    pub t3wf_threads: Vec<String>,
}

pub fn check_open_links(env: &Env, inspan_state_dir: &Path) -> OpenLinksReport {
    let mut out = OpenLinksReport::default();
    let mut t3wf_ids = BTreeSet::new();
    let links_path = env.t3wf_state.join("v2").join("links.json");
    if let Ok(raw) = std::fs::read(&links_path)
        && let Ok(v) = serde_json::from_slice::<Value>(&raw)
    {
        let mut labels = Vec::new();
        for l in v["links"].as_object().into_iter().flatten().map(|(_, l)| l).filter(|l| l["closed"] != true) {
            let child = l["child"].as_str().unwrap_or("");
            let parent = l["parent"].as_str().unwrap_or("");
            let label = l["label"].as_str().unwrap_or(child);
            if !child.is_empty() {
                t3wf_ids.insert(child.to_string());
            }
            if !parent.is_empty() && parent != "board" {
                t3wf_ids.insert(parent.to_string());
            }
            labels.push(format!("{label} ({child})"));
        }
        let queued = v["outbox"].as_array().map_or(0, Vec::len);
        if let Some(outbox) = v["outbox"].as_array() {
            for m in outbox {
                if let Some(to) = m["to"].as_str().filter(|s| !s.is_empty() && *s != "board") {
                    t3wf_ids.insert(to.to_string());
                }
            }
        }
        if !labels.is_empty() || queued > 0 {
            let list = if labels.is_empty() { String::new() } else { format!(": {}", labels.join(", ")) };
            out.warnings.push(format!(
                "t3wf registry {} has {} open link(s) and {queued} undelivered message(s){list}",
                links_path.display(),
                labels.len()
            ));
        }
    }
    out.t3wf_threads = t3wf_ids.into_iter().collect();

    let mut inspan_ids = BTreeSet::new();
    if inspan_state_dir.join("store.db").is_file()
        && let Ok(store) = Store::open(inspan_state_dir)
        && let Ok(open) = store.links_open()
    {
        let mut labels = Vec::new();
        for l in open.iter().filter(|l| l.role == "worker" || l.role == "ticket") {
            inspan_ids.insert(l.child.clone());
            if !l.parent.is_empty() && l.parent != "board" {
                inspan_ids.insert(l.parent.clone());
            }
            labels.push(format!("{} ({})", l.label, l.child));
        }
        if !labels.is_empty() {
            out.warnings.push(format!(
                "inspan store has {} open workflow link(s): {}",
                labels.len(),
                labels.join(", ")
            ));
        }
    }
    out.inspan_threads = inspan_ids.into_iter().collect();
    out
}
