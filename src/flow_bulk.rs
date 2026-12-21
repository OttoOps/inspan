use std::collections::HashSet;

use anyhow::{Result, bail};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::board::{LaunchArgs, Own};
use crate::flow::{FlowView, OPT_IN_UNCOVERED};
use crate::issues::{FlowLabelEdit, OptInOutcome, flow_issue_target};
use crate::wf::Wf;

const LABEL_CONCURRENCY: usize = 4;
const CTX: &str = "bulk_flow";
const AT_CAP: &str = "Not launched: the board reached the maxTicketsTotal cap; close or finish a ticket first";

fn nullable<'de, D: Deserializer<'de>>(de: D) -> std::result::Result<Option<String>, D::Error> {
    Option::<String>::deserialize(de)
}

#[derive(Deserialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(untagged, deny_unknown_fields)]
pub enum BulkIssue {
    Reference(String),
    Pinned { issue: String, node: String },
}

#[derive(Deserialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "action", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum BulkFlowArgs {
    AddToFlow {
        issues: Vec<BulkIssue>,
    },
    RemoveFromFlow {
        issues: Vec<BulkIssue>,
    },
    SetTrack {
        issues: Vec<BulkIssue>,
        #[serde(deserialize_with = "nullable")]
        track: Option<String>,
    },
    SetPriority {
        issues: Vec<BulkIssue>,
        #[serde(deserialize_with = "nullable")]
        priority: Option<String>,
    },
    Launch {
        issues: Vec<BulkIssue>,
    },
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BulkFlowResult {
    pub issue: String,
    pub ok: bool,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub error: Option<String>,
    pub permission: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub launch: Option<Value>,
}

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BulkFlowResponse {
    pub ok: bool,
    pub action: String,
    pub results: Vec<BulkFlowResult>,
    pub flow: Option<FlowView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub refresh_error: Option<String>,
}

enum Action {
    OptIn { label: String, on: bool },
    Labels(FlowLabelEdit),
    Launch,
}

struct Target {
    issue: String,
    node: Option<String>,
    parsed: Result<(String, u64), String>,
}

impl BulkFlowResult {
    fn failed(issue: &str, status: &str, error: String) -> Self {
        Self {
            issue: issue.to_string(),
            ok: false,
            status: status.into(),
            error: Some(error),
            permission: false,
            launch: None,
        }
    }

    fn opt_in(issue: &str, o: &OptInOutcome) -> Self {
        Self {
            issue: issue.to_string(),
            ok: o.ok(),
            status: o.status.into(),
            error: o.error(),
            permission: o.permission(),
            launch: None,
        }
    }
}

enum Request {
    OptIn(bool),
    Track(Option<String>),
    Priority(Option<String>),
    Launch,
}

impl BulkFlowArgs {
    fn split(self) -> (&'static str, Vec<BulkIssue>, Request) {
        match self {
            BulkFlowArgs::AddToFlow { issues } => ("addToFlow", issues, Request::OptIn(true)),
            BulkFlowArgs::RemoveFromFlow { issues } => ("removeFromFlow", issues, Request::OptIn(false)),
            BulkFlowArgs::SetTrack { issues, track } => ("setTrack", issues, Request::Track(track)),
            BulkFlowArgs::SetPriority { issues, priority } => ("setPriority", issues, Request::Priority(priority)),
            BulkFlowArgs::Launch { issues } => ("launch", issues, Request::Launch),
        }
    }
}

fn targets(issues: Vec<BulkIssue>) -> Result<Vec<Target>> {
    if issues.is_empty() {
        bail!("{CTX}: no issues given");
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(issues.len());
    for item in issues {
        let (issue, node) = match item {
            BulkIssue::Reference(issue) => (issue, None),
            BulkIssue::Pinned { issue, node } => (issue, Some(node)),
        };
        let parsed = flow_issue_target(&issue, CTX).map_err(|e| format!("{e:#}"));
        if let Ok((repo, number)) = &parsed
            && !seen.insert((repo.to_ascii_lowercase(), *number))
        {
            bail!("{CTX}: issue {issue:?} is listed twice");
        }
        out.push(Target { issue, node, parsed });
    }
    Ok(out)
}

impl Wf {
    pub async fn bulk_flow(&self, args: BulkFlowArgs) -> Result<BulkFlowResponse> {
        let (name, issues, request) = args.split();
        let targets = targets(issues)?;
        let action = match request {
            Request::OptIn(on) => Action::OptIn { label: self.flow_opt_in_label(CTX)?, on },
            Request::Track(track) => Action::Labels(FlowLabelEdit::new(Some(track), None, CTX)?),
            Request::Priority(priority) => Action::Labels(FlowLabelEdit::new(None, Some(priority), CTX)?),
            Request::Launch => Action::Launch,
        };
        let results = match &action {
            Action::OptIn { label, on } => self.bulk_opt_in(targets, label, *on).await,
            Action::Labels(edit) => self.bulk_labels(targets, edit).await,
            Action::Launch => self.bulk_launch(targets).await,
        };
        let (flow, refresh_error) = match self.fresh_flow_view().await {
            Ok(view) => (Some(view), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        Ok(BulkFlowResponse { ok: results.iter().all(|r| r.ok), action: name.into(), results, flow, refresh_error })
    }

    async fn bulk_opt_in(&self, targets: Vec<Target>, label: &str, on: bool) -> Vec<BulkFlowResult> {
        let _pick = self.flow_lock.lock().await;
        let view = match self.flow_view(true).await {
            Ok(view) => view,
            Err(e) => {
                let why = format!("could not read the flow: {e:#}");
                return targets
                    .into_iter()
                    .map(|t| match t.parsed {
                        Ok(_) => BulkFlowResult::failed(&t.issue, "error", why.clone()),
                        Err(e) => BulkFlowResult::failed(&t.issue, "invalid", e),
                    })
                    .collect();
            }
        };
        let view = &view;
        stream::iter(targets)
            .map(|Target { issue, node, parsed }| async move {
                let (repo, number) = match parsed {
                    Ok(t) => t,
                    Err(e) => return BulkFlowResult::failed(&issue, "invalid", e),
                };
                let slug = format!("{repo}#{number}");
                let Some(expect) = view
                    .graph
                    .as_ref()
                    .and_then(|g| {
                        g.nodes.iter().find(|n| {
                            n.id.eq_ignore_ascii_case(&slug)
                                || (n.repo.eq_ignore_ascii_case(&repo) && n.number == number)
                        })
                    })
                    .and_then(|n| n.node.as_deref())
                else {
                    if let Err(why) = self.verify_picked_issue(&slug, node.as_deref()).await {
                        return BulkFlowResult::failed(&issue, "refused", why);
                    }
                    return BulkFlowResult::failed(&issue, "refused", OPT_IN_UNCOVERED.into());
                };
                if node.as_deref().is_some_and(|id| id != expect) {
                    return BulkFlowResult::failed(&issue, "refused", format!("{slug} now points at another issue"));
                }
                match self.opt_in_issue(&repo, number, label, on, Some(view), Some(expect)).await {
                    Ok(o) => BulkFlowResult::opt_in(&issue, &o),
                    Err(e) => BulkFlowResult::failed(&issue, "error", format!("{e:#}")),
                }
            })
            .buffered(LABEL_CONCURRENCY)
            .collect()
            .await
    }

    async fn bulk_labels(&self, targets: Vec<Target>, edit: &FlowLabelEdit) -> Vec<BulkFlowResult> {
        stream::iter(targets)
            .map(|Target { issue, node, parsed }| async move {
                let (repo, number) = match parsed {
                    Ok(t) => t,
                    Err(e) => return BulkFlowResult::failed(&issue, "invalid", e),
                };
                let (_, _, errors) = self.edit_flow_labels(&repo, number, edit, node.as_deref()).await;
                match errors.first() {
                    None => BulkFlowResult {
                        issue,
                        ok: true,
                        status: "updated".into(),
                        error: None,
                        permission: false,
                        launch: None,
                    },
                    Some(first) => BulkFlowResult {
                        permission: errors.iter().any(|e| e.permission),
                        ..BulkFlowResult::failed(&issue, "error", first.message.clone())
                    },
                }
            })
            .buffered(LABEL_CONCURRENCY)
            .collect()
            .await
    }

    async fn bulk_launch(&self, targets: Vec<Target>) -> Vec<BulkFlowResult> {
        let mut out = Vec::with_capacity(targets.len());
        let mut full = false;
        let mut rechecked = false;
        for Target { issue, node, parsed } in targets {
            let (repo, number) = match parsed {
                Ok(t) => t,
                Err(e) => {
                    out.push(BulkFlowResult::failed(&issue, "invalid", e));
                    continue;
                }
            };
            let slug = format!("{repo}#{number}");
            if let Err(why) = self.verify_picked_issue(&slug, node.as_deref()).await {
                out.push(BulkFlowResult::failed(&issue, "error", why));
                continue;
            }
            let still_full = full
                && if rechecked {
                    self.ticket_cap_full(Own::default()).ok().flatten().is_some()
                } else {
                    rechecked = true;
                    self.ticket_cap_full_rechecked(Own::default()).await.ok().flatten().is_some()
                };
            if still_full {
                out.push(BulkFlowResult::failed(&issue, "error", AT_CAP.into()));
                continue;
            }
            let args = LaunchArgs {
                node,
                issue: slug,
                parent_issue: None,
                part: None,
                project: None,
                title: None,
                model: None,
                effort: None,
                profile: None,
                note: None,
            };
            out.push(match self.launch_ticket(args).await {
                Ok(v) => {
                    let ok = v["ok"].as_bool() != Some(false);
                    full = v["atCap"] == true;
                    BulkFlowResult {
                        issue,
                        ok,
                        status: if ok { "launched" } else { "error" }.into(),
                        error: v["error"].as_str().filter(|_| !ok).map(String::from),
                        permission: false,
                        launch: Some(v),
                    }
                }
                Err(e) => BulkFlowResult::failed(&issue, "error", format!("{e:#}")),
            });
        }
        out
    }
}
