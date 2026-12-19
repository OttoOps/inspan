use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock::local_clock;
use crate::family::model_family;
use crate::harness::ReadThread;
use crate::slots::EFFORT_OPTIONS;
use crate::store::{LaunchModel, PickRecord};
use crate::wf::{NO_CALLER, Wf};
use crate::wf_slots::Reported;

const MAX_PRS: usize = 20;
const MAX_TEXT: usize = 2000;
const MAX_LINE: usize = 300;
const MAX_RESULT_BYTES: usize = 16_000;
const MAX_RESERVED: usize = 100;
const RUN_LIMIT: u32 = 5;
const ONE_OFF: &str = "one-off request (this launch only)";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SplitArgs {
    prs: Vec<PrIn>,
    settings: SettingsIn,
    approval: Vec<String>,
    #[serde(default)]
    repo: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PrIn {
    title: String,
    branch: String,
    scope: String,
    acceptance: String,
    #[serde(default)]
    sub_issue: Option<String>,
    #[serde(default)]
    depends_on: Option<Vec<String>>,
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    files: Option<Vec<String>>,
    #[serde(default)]
    passes: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SettingsIn {
    tracker: SettingIn,
    merge_method: SettingIn,
    checks: SettingIn,
    commits: SettingIn,
    #[serde(default)]
    pr_format: Option<SettingIn>,
    #[serde(default)]
    identity: Option<SettingIn>,
    #[serde(default)]
    in_progress_label: Option<SettingIn>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SettingIn {
    Plain(String),
    Full(SettingObj),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingObj {
    value: String,
    #[serde(default)]
    inferred: bool,
}

impl SettingIn {
    fn parts(&self) -> (&str, bool) {
        match self {
            SettingIn::Plain(v) => (v, false),
            SettingIn::Full(o) => (&o.value, o.inferred),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchedArgs {
    plan: String,
    pr: u32,
    thread: String,
    #[serde(default)]
    pick: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SplitPlan {
    pub id: String,
    pub ticket: String,
    pub label: Option<String>,
    pub issue: Option<String>,
    pub at: String,
    pub at_local: String,
    pub prs: Vec<PlanPr>,
    pub lead: PlanModel,
    pub worker: Option<PlanModel>,
    pub reviewer: Option<PlanModel>,
    pub settings: Vec<PlanSetting>,
    pub approval: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub launches: Vec<PlanLaunch>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlanPr {
    pub n: u32,
    pub title: String,
    pub branch: String,
    pub scope: String,
    pub acceptance: String,
    pub sub_issue: Option<String>,
    pub depends_on: Vec<String>,
    pub profile: Option<PlanProfile>,
    pub worker: PlanModel,
    pub reviewer: PlanModel,
    pub review: Option<String>,
    pub passes: Vec<String>,
    pub publishing: Vec<String>,
    pub differs: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlanProfile {
    pub name: String,
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlanModel {
    pub state: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub instance: Option<String>,
    pub pool: Option<String>,
    pub source: String,
    pub detail: Option<String>,
    pub fallback: Option<String>,
    pub warning: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlanSetting {
    pub label: String,
    pub value: String,
    pub how: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlanLaunch {
    pub pr: u32,
    pub thread: String,
    pub link: Option<String>,
    pub at: String,
    pub at_local: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub instance: Option<String>,
    pub pool: Option<String>,
    pub pick: Option<String>,
    pub skipped: Vec<String>,
    pub differences: Vec<String>,
    pub notes: Vec<String>,
}

pub(crate) fn plan_id(seq: i64) -> String {
    format!("p{seq}")
}

pub(crate) fn plan_seq(id: &str) -> Option<i64> {
    id.trim().strip_prefix('p')?.parse().ok().filter(|n| *n > 0)
}

pub(crate) fn load(seq: i64, data: Value) -> Result<SplitPlan> {
    let mut plan: SplitPlan = serde_json::from_value(data)?;
    plan.id = plan_id(seq);
    Ok(plan)
}

pub(crate) fn redacted(plan: SplitPlan, redact: &dyn Fn(String) -> String) -> SplitPlan {
    let Ok(v) = serde_json::to_value(&plan) else { return plan };
    serde_json::from_value(crate::wf::redact_board_json(v, redact)).unwrap_or(plan)
}

fn parse<T: DeserializeOwned>(method: &str, args: Value) -> Result<T> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| anyhow!("wf.{method}: {e}"))
}

fn text(what: &str, v: &str, max: usize, one_line: bool) -> Result<String> {
    let v = v.trim();
    if v.is_empty() {
        bail!("wf.split: {what} is empty");
    }
    if v.chars().count() > max {
        bail!("wf.split: {what} is over {max} characters");
    }
    if one_line && v.contains('\n') {
        bail!("wf.split: {what} must be one line");
    }
    Ok(v.to_string())
}

fn effort_of(options: &Value) -> Option<String> {
    options.as_array()?.iter().find_map(|o| {
        o["id"].as_str().filter(|i| EFFORT_OPTIONS.contains(i))?;
        match &o["value"] {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Null => None,
            v => Some(v.to_string()),
        }
    })
}

fn s(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(String::from)
}

fn source_label(source: &str, profile: &Value) -> String {
    match source {
        "launch" => ONE_OFF.into(),
        "default" => "default".into(),
        "user" => "user setting".into(),
        "user repo override" => "repo override in the user config".into(),
        "user project override" => "project override in the user config".into(),
        "AGENTS.md" | ".inspan.json" | ".t3-workflow.json" => format!("repo setting ({source})"),
        s if s.starts_with("profile ") => format!("{s}{}", profile_why(profile)),
        s => s.into(),
    }
}

fn profile_why(p: &Value) -> String {
    match p["source"].as_str() {
        Some("argument") => " (named for this PR)".into(),
        Some("link") => " (on this ticket's link)".into(),
        Some("parent") => " (from the parent link)".into(),
        Some("route") => {
            let paths: Vec<&str> =
                p["matchedPaths"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if paths.is_empty() { " (route)".into() } else { format!(" (route: {})", paths.join(", ")) }
        }
        _ => String::new(),
    }
}

fn spec_text(spec: &Value) -> String {
    if let Some(pool) = spec["pool"].as_str() {
        return format!("pool `{pool}`");
    }
    match (spec["model"].as_str(), spec["effort"].as_str()) {
        (Some(m), Some(e)) => format!("{m}, effort {e}"),
        (Some(m), None) => m.to_string(),
        _ => "the provider default".into(),
    }
}

impl Wf {
    async fn split_slot(
        &self,
        me: &str,
        rep: &Reported,
        repo: Option<&str>,
        name: &str,
        extra: &Value,
    ) -> Result<Value> {
        let mut args = json!({"name": name});
        if let Some(r) = repo {
            args["repo"] = json!(r);
        }
        for (k, v) in extra.as_object().into_iter().flatten() {
            args[k] = v.clone();
        }
        self.slot_call("slot", Some(me), rep, args).await
    }

    async fn running_model(&self, thread: &str, launch_run: Option<&str>) -> Running {
        let ask = ReadThread { run_limit: Some(RUN_LIMIT), ..ReadThread::latest(thread) };
        let read = self.harness().read_thread(&ask).await.ok();
        let th = read.as_ref().map(|r| &r.thread);
        let live = self.harness().thread_model(thread).await.ok().flatten();
        let (instance, model, effort) = match live.and_then(|m| serde_json::to_value(m).ok()) {
            Some(sel) => (s(&sel["instanceId"]), s(&sel["model"]), effort_of(&sel["options"])),
            None => (th.and_then(|t| t.provider_instance_id.clone()), th.and_then(|t| t.model.clone()), None),
        };
        let run = read.as_ref().and_then(|r| {
            let current = launch_run.or(r.thread.active_run_id.as_deref()).or(r.thread.latest_run_id.as_deref());
            match current {
                Some(id) => r.recent_runs.iter().find(|x| x.run_id == id),
                None => r.recent_runs.iter().max_by(|a, b| a.requested_at.cmp(&b.requested_at)),
            }
        });
        Running {
            instance,
            model,
            effort,
            executed: run.and_then(|x| x.executed_model.clone()),
            run_instance: run.and_then(|x| x.provider_instance_id.clone()),
            link: th.and_then(|t| t.link.as_deref()).and_then(web_link),
            branch: th.and_then(|t| t.branch.clone()),
        }
    }

    async fn family_of(&self, entry: &Value) -> (Option<String>, Option<String>) {
        let spec = &entry["spec"];
        if let Some(pool) = spec["pool"].as_str() {
            return match self.config().pools.get(pool) {
                Some(c) if !c.mixed => (c.model.as_deref().and_then(model_family).map(String::from), c.driver.clone()),
                _ => (None, None),
            };
        }
        let model = spec["model"].as_str().or(entry["modelSelection"]["model"].as_str());
        let family = model.and_then(model_family).map(String::from);
        let driver = match entry["modelSelection"]["instanceId"].as_str() {
            Some(i) => self.driver_of(i).await,
            None => None,
        };
        (family, driver)
    }

    async fn one_account(&self, spec: &Value, provider: &str) -> bool {
        let crate::slots::Caps::Got(caps) = self.caps_for_spec(spec.as_object(), false).await else { return true };
        if crate::slots::provider_by_id(&caps, provider).is_some() {
            return true;
        }
        match spec["model"].as_str() {
            Some(model) => crate::slots::model_offers(&caps, model, Some(provider)).len() <= 1,
            None => {
                let open = crate::slots::matching_providers(&caps, Some(provider));
                open.into_iter().filter(|p| !crate::slots::provider_disabled(p)).count() <= 1
            }
        }
    }

    fn pooled(&self, m: &mut PlanModel, pool: &str) {
        m.pool = Some(pool.to_string());
        match self.config().pools.get(pool) {
            Some(c) if !c.mixed => {
                m.model = c.model.clone();
                m.effort = c.effort.clone();
            }
            Some(c) => {
                let members: Vec<String> = c
                    .members
                    .iter()
                    .map(|x| match (&x.model, &x.effort) {
                        (Some(m), Some(e)) => format!("{m} {e}"),
                        (Some(m), None) => m.clone(),
                        _ => "provider default".into(),
                    })
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect();
                m.detail = Some(format!("mixed pool: {}", members.join(", ")));
            }
            None => m.fallback = Some(format!("no pool `{pool}` is configured in inspan")),
        }
    }

    fn planned(&self, entry: &Value, profile: &Value, when: &str) -> PlanModel {
        let mut m = PlanModel {
            state: "planned".into(),
            source: source_label(entry["source"].as_str().unwrap_or("default"), profile),
            ..PlanModel::default()
        };
        let spec = &entry["spec"];
        if let Some(pool) = spec["pool"].as_str() {
            self.pooled(&mut m, pool);
            let pick = format!("inspan picks the account from pool `{pool}` {when}");
            m.detail = Some(match m.detail.take() {
                Some(d) => format!("{d}; {pick}"),
                None => pick,
            });
        } else if spec.is_object() {
            m.model = s(&spec["model"]).or_else(|| s(&entry["modelSelection"]["model"]));
            m.effort = s(&spec["effort"]).or_else(|| effort_of(&entry["modelSelection"]["options"]));
            m.instance = s(&entry["modelSelection"]["instanceId"]).or_else(|| s(&spec["provider"]));
        }
        if entry["chain"].is_array() && !entry["skipped"].as_array().is_none_or(Vec::is_empty) {
            m.fallback = s(&entry["reason"]);
        }
        m.warning = s(&entry["warning"]);
        m
    }

    fn planned_worker(&self, entry: &Value, profile: &Value, inherited: Option<&Value>, lead: &PlanModel) -> PlanModel {
        let when = "when the PR's worker launches";
        let mut m = self.planned(entry, profile, when);
        let launch = entry["source"] == "launch";
        let unset = inherits_lead(entry);
        if let Some(problem) = s(&entry["problem"]) {
            m.state = "unavailable".into();
            m.fallback = Some(if launch {
                format!(
                    "{problem}; a one-off choice has no fallback, so the ticket launches nothing for the PR until \
                     you pick another"
                )
            } else {
                format!("{problem}; the worker launches on this ticket's own model")
            });
            if !launch {
                m.state = "planned".into();
            }
        } else if entry["chain"].is_array() && entry["chosen"].is_null() {
            m.state = "unavailable".into();
        }
        if unset {
            m.model = lead.model.clone();
            m.effort = lead.effort.clone();
            m.instance = lead.instance.clone();
            m.pool = None;
            m.detail = Some("no worker model is set, so the ticket passes its own model at launch".into());
            if entry["spec"].is_object() && entry["problem"].is_null() {
                m.state = "planned".into();
                m.detail = None;
                m.fallback = Some(format!(
                    "inspan could not match {} to a model T3 offers, so the ticket passes its own model at launch",
                    spec_text(&entry["spec"])
                ));
            }
        }
        if launch && let Some(base) = inherited {
            let was = format!(
                "replaces {} from the {}",
                spec_text(&base["spec"]),
                source_label(base["source"].as_str().unwrap_or("default"), profile)
            );
            m.detail = Some(match m.detail.take() {
                Some(d) => format!("{d}; {was}"),
                None => was,
            });
        }
        m
    }

    fn planned_reviewer(&self, entry: &Value, profile: &Value, review: &Value, known: bool) -> PlanModel {
        let missing = review_absent(review);
        let skill = review_skill(review).unwrap_or_else(|| "the review skill".into());
        if review["skill"].is_null() || missing {
            let detail = if missing {
                format!("{skill} is not installed, so the PR opens without an independent review")
            } else {
                "no independent review is configured, so the PR opens without one".to_string()
            };
            return PlanModel {
                state: "none".into(),
                source: source_label(review["source"].as_str().unwrap_or("default"), profile),
                detail: Some(detail),
                ..PlanModel::default()
            };
        }
        let when = "when the PR's worker runs its review";
        if entry["spec"].is_null() && !entry["chain"].is_array() {
            let args = review["args"].as_str().unwrap_or_default();
            let given =
                format!("review arguments ({})", source_label(review["source"].as_str().unwrap_or("default"), profile));
            let arg = |key: &str| review_args_known(review).then(|| review_arg(args, key)).flatten();
            if let Some(model) = arg("model") {
                return PlanModel {
                    state: "planned".into(),
                    model: Some(model),
                    effort: arg("effort"),
                    instance: arg("provider"),
                    source: given,
                    detail: Some(format!("{skill} reads them {when}")),
                    ..PlanModel::default()
                };
            }
            if let Some(provider) = arg("provider") {
                return PlanModel {
                    state: "unavailable".into(),
                    source: given,
                    fallback: Some(format!(
                        "the review arguments name provider `{provider}` but no model, so {skill} stops with a \
                         config error {when}"
                    )),
                    ..PlanModel::default()
                };
            }
            let with = if args.trim().is_empty() { String::new() } else { format!(", given `{}`", args.trim()) };
            return PlanModel {
                state: "deferred".into(),
                source: if with.is_empty() {
                    source_label(entry["source"].as_str().unwrap_or("default"), profile)
                } else {
                    given
                },
                detail: Some(format!("the review skill's own default{with}: {skill} picks it {when}")),
                ..PlanModel::default()
            };
        }
        if entry["chain"].is_array() && !known {
            let chain: Vec<String> =
                entry["chain"].as_array().into_iter().flatten().map(|c| spec_text(&c["spec"])).collect();
            return PlanModel {
                state: "deferred".into(),
                source: source_label(entry["source"].as_str().unwrap_or("default"), profile),
                detail: Some(format!(
                    "the PR's worker takes the first of {} that is unlike its own model family, when its review \
                     starts",
                    chain.join(", ")
                )),
                ..PlanModel::default()
            };
        }
        let mut m = self.planned(entry, profile, when);
        let unmatched = entry["spec"].is_object()
            && !entry["spec"]["pool"].is_string()
            && entry.as_object().is_some_and(|o| o.get("modelSelection").is_some_and(Value::is_null));
        if let Some(problem) = s(&entry["problem"]) {
            m.state = "unavailable".into();
            m.fallback = Some(format!("{problem}; the worker asks you before it opens the PR without this reviewer"));
        } else if unmatched {
            m.state = "unavailable".into();
            let note = s(&entry["note"]).map(|x| format!(" ({x})")).unwrap_or_default();
            m.fallback = Some(format!(
                "inspan could not match {} to a model T3 offers{note}, so the reviewer cannot run; the worker asks \
                 you before it opens the PR without it",
                spec_text(&entry["spec"])
            ));
        }
        m
    }

    async fn split_lead(&self, me: &str, slot: &Value) -> (PlanModel, PlanModel) {
        let Running { instance, model, effort, executed, run_instance, .. } = self.running_model(me, None).await;
        let overrides = self.ticket_models(me).await.unwrap_or_default();
        let pick = self.store.pick_by_thread(me).ok().flatten();
        let launched = self
            .store
            .link_get(me)
            .ok()
            .flatten()
            .and_then(|l| l.launch_id)
            .and_then(|id| self.store.ticket_launch_get(&id).ok().flatten());
        let mut m = PlanModel {
            state: if model.is_some() { "running" } else { "unknown" }.into(),
            model: model.clone(),
            effort: effort.clone(),
            instance: instance.clone(),
            pool: pick.as_ref().map(|p| p.pool.clone()),
            ..PlanModel::default()
        };
        let running = model.as_deref().unwrap_or("an unreported model");
        let on = instance.as_deref().unwrap_or("an unreported instance");
        match &launched {
            Some(l) => {
                m.source = match l["source"].as_str().unwrap_or("default") {
                    "board" => "board setting".into(),
                    src => source_label(src, &Value::Null),
                };
                let (want, want_on) = (l["model"].as_str(), l["instanceId"].as_str());
                let want_effort = l["effort"].as_str();
                if let Some(c) = l["chain"].as_str() {
                    m.detail = Some(format!("its model list {c}"));
                }
                let differs = |want: Option<&str>, got: Option<&str>| want.is_some() && want != got;
                if model.is_some()
                    && (differs(want, model.as_deref())
                        || differs(want_on, instance.as_deref())
                        || differs(want_effort, effort.as_deref()))
                {
                    m.fallback = Some(format!(
                        "launched with {}{} on `{}`, but this thread now runs {running}{} on `{on}`",
                        want.unwrap_or("an unreported model"),
                        want_effort.map(|e| format!(", effort {e}")).unwrap_or_default(),
                        want_on.unwrap_or("an unreported instance"),
                        effort.as_deref().map(|e| format!(", effort {e}")).unwrap_or_default(),
                    ));
                }
            }
            None => {
                m.source = "unavailable: inspan has no launch record for this ticket".into();
                let spec = &slot["spec"];
                let matches = match spec["pool"].as_str() {
                    Some(pool) => pick.as_ref().is_some_and(|p| p.pool == pool),
                    None => spec["model"].as_str().is_some_and(|w| model.as_deref() == Some(w)),
                };
                if matches {
                    m.detail = Some(format!(
                        "it matches the current ticket setting ({})",
                        source_label(slot["source"].as_str().unwrap_or("default"), &Value::Null)
                    ));
                }
            }
        }
        match &overrides.ticket {
            LaunchModel::Inherit => {}
            LaunchModel::Pool { pool } => {
                m.source = ONE_OFF.into();
                if pick.as_ref().is_none_or(|p| &p.pool != pool) {
                    m.fallback =
                        Some(format!("the one-off choice named pool `{pool}`, but this thread runs {running}"));
                }
            }
            LaunchModel::Model { provider, model: want, effort: want_effort } => {
                m.source = ONE_OFF.into();
                if model.as_deref() != Some(want.as_str())
                    || instance.as_deref() != Some(provider.as_str())
                    || (want_effort.is_some() && want_effort.as_deref() != effort.as_deref())
                {
                    m.fallback = Some(format!(
                        "the one-off choice named {want}{} on `{provider}`, but this thread runs {running}{} on `{on}`",
                        want_effort.as_deref().map(|e| format!(", effort {e}")).unwrap_or_default(),
                        effort.as_deref().map(|e| format!(", effort {e}")).unwrap_or_default(),
                    ));
                }
            }
        }
        if let Some(p) = &pick {
            let picked = format!("inspan picked it from pool `{}`: {}", p.pool, p.reason);
            m.detail = Some(match m.detail.take() {
                Some(d) => format!("{picked}; {d}"),
                None => picked,
            });
        }
        if let Some(ran) = run_instance.as_deref().filter(|r| instance.as_deref() != Some(r)) {
            m.instance = Some(ran.to_string());
            if instance.is_some() {
                let other = format!("configured on `{on}`, but T3 reports its run ran on `{ran}`");
                m.fallback = Some(match m.fallback.take() {
                    Some(f) => format!("{f}; {other}"),
                    None => other,
                });
            }
        }
        if model.is_none() {
            m.detail = Some("T3 did not report this thread's model".into());
        } else {
            match executed.as_deref() {
                Some(e) if !same_model(model.as_deref().unwrap_or_default(), e) => {
                    let ran = format!("configured for {running}, but T3 reports its run executed {e}");
                    m.fallback = Some(match m.fallback.take() {
                        Some(f) => format!("{f}; {ran}"),
                        None => ran,
                    });
                }
                Some(_) => {}
                None => {
                    let ran = "as configured: T3 has not reported the model its run executed".to_string();
                    m.detail = Some(match m.detail.take() {
                        Some(d) => format!("{d}; {ran}"),
                        None => ran,
                    });
                }
            }
        }
        let heir = PlanModel { instance: instance.or_else(|| m.instance.clone()), ..m.clone() };
        (m, heir)
    }

    pub(crate) async fn split_call(&self, caller: Option<&str>, rep: &Reported, args: Value) -> Result<Value> {
        let me = caller.filter(|c| !c.is_empty()).ok_or_else(|| anyhow!(NO_CALLER))?;
        let a: SplitArgs = parse("split", args)?;
        let plan = self.split_resolve(me, rep, &a).await?;
        let out = |plan: &SplitPlan| {
            let profiles: Vec<Option<&str>> =
                plan.prs.iter().map(|p| p.profile.as_ref().map(|x| x.name.as_str())).collect();
            json!({"id": plan.id, "markdown": render(plan), "profiles": profiles})
        };
        let probe = SplitPlan { id: plan_id(i64::MAX), ..plan.clone() };
        let size = serde_json::to_string(&out(&probe))?.len();
        if size > MAX_RESULT_BYTES {
            bail!(
                "wf.split: the plan comes to {size} bytes, over {MAX_RESULT_BYTES}; shorten the scopes and \
                 acceptance checks"
            );
        }
        let mut data = serde_json::to_value(&plan)?;
        if let Some(r) = &a.repo {
            data["repo"] = json!(r);
        }
        let seq = self.store.split_plan_add(me, &plan.at, &data)?;
        Ok(out(&SplitPlan { id: plan_id(seq), ..plan }))
    }

    async fn split_resolve(&self, me: &str, rep: &Reported, a: &SplitArgs) -> Result<SplitPlan> {
        if a.prs.is_empty() {
            bail!("wf.split: prs is empty; list the PRs in merge order");
        }
        if a.prs.len() > MAX_PRS {
            bail!("wf.split: {} PRs is over {MAX_PRS}; keep the split small", a.prs.len());
        }
        let approval: Vec<String> =
            a.approval.iter().map(|x| text("an approval line", x, MAX_LINE, true)).collect::<Result<_>>()?;
        if approval.is_empty() {
            bail!("wf.split: approval is empty; say what approval writes or starts");
        }
        let repo = a.repo.as_deref();
        let base = self.split_slot(me, rep, repo, "models", &json!({})).await?;
        let (lead, heir) = self.split_lead(me, &base["ticket"]).await;
        let mut warnings = Vec::new();
        ignored_config(&base, &mut warnings);
        let mut prs = Vec::new();
        let mut pr_files: Vec<Option<Vec<String>>> = Vec::new();
        let mut reviews: Vec<(String, String)> = Vec::new();
        let mut publishes: Vec<(String, String)> = Vec::new();
        for (i, p) in a.prs.iter().enumerate() {
            let n = i as u32 + 1;
            let title = text(&format!("PR {n} title"), &p.title, MAX_LINE, true)?;
            let branch = text(&format!("PR {n} branch"), &p.branch, MAX_LINE, true)?;
            if branch.chars().any(char::is_whitespace) {
                bail!("wf.split: PR {n} branch {branch:?} has a space");
            }
            let scope = text(&format!("PR {n} scope"), &p.scope, MAX_TEXT, false)?;
            let acceptance = text(&format!("PR {n} acceptance"), &p.acceptance, MAX_TEXT, false)?;
            let sub_issue = match &p.sub_issue {
                Some(x) => Some(text(&format!("PR {n} subIssue"), x, MAX_LINE, true)?),
                None => None,
            };
            let depends_on = p
                .depends_on
                .iter()
                .flatten()
                .map(|x| text(&format!("PR {n} dependsOn"), x, MAX_LINE, true))
                .collect::<Result<Vec<_>>>()?;
            let passes = p
                .passes
                .iter()
                .flatten()
                .map(|x| text(&format!("PR {n} passes"), x, MAX_LINE, true))
                .collect::<Result<Vec<_>>>()?;
            pr_files.push(p.files.clone());
            let mut sel = match (&p.profile, &p.files) {
                (Some(name), _) => json!({"profile": name}),
                (None, Some(f)) => json!({"files": f}),
                (None, None) => json!({}),
            };
            let mut dropped = None;
            let models = match self.split_slot(me, rep, repo, "models", &sel).await {
                Ok(m) => m,
                Err(e) if p.profile.is_some() => {
                    sel = p.files.as_ref().map_or_else(|| json!({}), |f| json!({"files": f}));
                    let m = self.split_slot(me, rep, repo, "models", &sel).await?;
                    let instead = match (m["profile"]["name"].as_str(), m["profile"]["source"].as_str()) {
                        (Some(name), Some(source)) => format!("the {source} profile {name:?}"),
                        (Some(name), None) => format!("the profile {name:?}"),
                        (None, _) => "the base slots".to_string(),
                    };
                    let why = format!(
                        "profile {:?} is not configured, so PR {n} uses {instead}: {e:#}",
                        p.profile.as_deref().unwrap_or_default()
                    );
                    warnings.push(why.clone());
                    dropped = Some(why);
                    m
                }
                Err(e) => return Err(e),
            };
            ignored_config(&models, &mut warnings);
            if dropped.is_none()
                && let Some(w) = models["warnings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .find(|w| w.contains("profile") && w.contains("no longer configured"))
            {
                let why = format!("{w}; PR {n} uses the base slots");
                warnings.push(why.clone());
                dropped = Some(why);
            }
            let profile = &models["profile"];
            let inherits = inherits_lead(&models["worker"]);
            let (family, driver) = if inherits { (None, None) } else { self.family_of(&models["worker"]).await };
            let known = inherits || family.is_some() || driver.is_some();
            let mut against = sel.clone();
            if family.is_some() || driver.is_some() {
                against["avoidFamilies"] = json!(family.iter().collect::<Vec<_>>());
                against["avoidDrivers"] = json!(driver.iter().collect::<Vec<_>>());
            }
            let worker_instance = if inherits {
                heir.instance.clone()
            } else if models["worker"]["spec"]["pool"].is_string() {
                None
            } else {
                s(&models["worker"]["modelSelection"]["instanceId"])
                    .or_else(|| s(&models["worker"]["spec"]["provider"]))
            };
            if let Some(i) = &worker_instance {
                against["instance"] = json!(i);
            }
            let review = self.split_slot(me, rep, repo, "review", &against).await?;
            ignored_config(&review, &mut warnings);
            let mut on_worker = sel.clone();
            if let Some(i) = &worker_instance {
                on_worker["instance"] = json!(i);
            }
            let publishing = self.split_slot(me, rep, repo, "passes", &on_worker).await?;
            ignored_config(&publishing, &mut warnings);
            let inherited = if models["worker"]["source"] == "launch" {
                let mut all = json!({});
                if let Some(r) = repo {
                    all["repo"] = json!(r);
                }
                for (k, v) in sel.as_object().into_iter().flatten() {
                    all[k] = v.clone();
                }
                self.slot_call("slots", Some(me), rep, all).await.ok().map(|v| v["models"]["worker"].clone())
            } else {
                None
            };
            let mut worker = self.planned_worker(&models["worker"], profile, inherited.as_ref(), &heir);
            if let Some(why) = &dropped {
                worker.fallback = Some(match worker.fallback.take() {
                    Some(f) => format!("{why}; {f}"),
                    None => why.clone(),
                });
            }
            let mut reviewer_entry =
                if review["model"].is_object() { review["model"].clone() } else { models["reviewer"].clone() };
            if !known && let Some(o) = reviewer_entry.as_object_mut() {
                o.remove("warning");
            }
            let mut reviewer = self.planned_reviewer(&reviewer_entry, profile, &review, known);
            if !known && reviewer.state != "none" && !reviewer_entry["chain"].is_array() {
                let again = "the PR's worker resolves its review again on the account inspan picks, so it can differ \
                             from this plan";
                reviewer.detail = Some(match reviewer.detail.take() {
                    Some(d) => format!("{d}; {again}"),
                    None => again.to_string(),
                });
            }
            let absent = review_absent(&review);
            if worker_instance.is_none() && absent {
                reviewer.state = "deferred".into();
                reviewer.detail = Some(format!(
                    "{} is not installed for this ticket's account; the PR's worker checks again on the account \
                     inspan picks",
                    review_skill(&review).unwrap_or_else(|| "the review skill".into())
                ));
            }
            let by_args = reviewer_entry["spec"].is_null()
                && !reviewer_entry["chain"].is_array()
                && review_args_known(&review)
                && review_arg(review["args"].as_str().unwrap_or_default(), "provider").is_some();
            let one_account = match reviewer_entry["spec"]["provider"].as_str() {
                Some(provider) => self.one_account(&reviewer_entry["spec"], provider).await,
                None => false,
            };
            let fixed = one_account || reviewer_entry["spec"]["pool"].is_string() || by_args;
            if worker_instance.is_none() && !fixed && reviewer.instance.is_some() {
                reviewer.instance = None;
                let when = "its account is chosen from the PR's worker when its review starts";
                reviewer.detail = Some(match reviewer.detail.take() {
                    Some(d) => format!("{d}; {when}"),
                    None => when.to_string(),
                });
            }
            let review_text = review_skill(&review).map(|name| {
                let missing = match (absent, worker_instance.is_none()) {
                    (false, _) => "",
                    (true, true) => " (not installed for this ticket's account)",
                    (true, false) => " (not installed)",
                };
                match review["args"].as_str().filter(|a| !a.is_empty()) {
                    Some(args) => format!("{name}{missing}, args `{args}`"),
                    None => format!("{name}{missing}"),
                }
            });
            reviews.push((review_text.clone().unwrap_or_else(|| "none".into()), slot_how(&review, profile)));
            let mut published = skill_names(&publishing["skills"]);
            if worker_instance.is_none() {
                for p in &mut published {
                    if let Some(name) = p.strip_suffix(" (not installed)") {
                        *p = format!("{name} (not installed for this ticket's account)");
                    }
                }
            }
            publishes.push((
                if published.is_empty() { "none on what workers publish".into() } else { published.join(", ") },
                slot_how(&publishing, profile),
            ));
            prs.push(PlanPr {
                n,
                title,
                branch,
                scope,
                acceptance,
                sub_issue,
                depends_on,
                profile: profile["name"].as_str().map(|name| PlanProfile {
                    name: name.to_string(),
                    source: profile_why(profile).trim().trim_start_matches('(').trim_end_matches(')').to_string(),
                }),
                worker,
                reviewer,
                review: review_text,
                passes,
                publishing: published,
                differs: Vec::new(),
            });
        }
        mark_differences(&mut prs);
        let shared = |pick: fn(&PlanPr) -> &PlanModel, field: &str| {
            prs.iter().all(|p| !p.differs.iter().any(|d| d == field)).then(|| pick(&prs[0]).clone())
        };
        let worker = shared(|p| &p.worker, "worker");
        let reviewer = shared(|p| &p.reviewer, "reviewer");
        let delivery = self.split_slot(me, rep, repo, "delivery", &json!({})).await?;
        let settings = settings(&a.settings, &delivery, &pr_files, &reviews, &publishes, &prs)?;
        let link = self.store.link_get(me).ok().flatten();
        let at = self.now();
        let mut approval = approval;
        approval.push(format!("starts PR 1 of {}: {}", prs.len(), prs[0].title));
        Ok(SplitPlan {
            id: String::new(),
            ticket: me.to_string(),
            label: link.as_ref().map(|l| l.label.clone()),
            issue: link.and_then(|l| l.identity.issue),
            at_local: local_clock(&at),
            at,
            prs,
            lead,
            worker,
            reviewer,
            settings,
            approval,
            warnings,
            launches: Vec::new(),
        })
    }

    pub(crate) async fn split_launched(&self, caller: Option<&str>, args: Value) -> Result<Value> {
        let me = caller.filter(|c| !c.is_empty()).ok_or_else(|| anyhow!(NO_CALLER))?;
        let a: LaunchedArgs = parse("split.launched", args)?;
        let seq = plan_seq(&a.plan).ok_or_else(|| anyhow!("wf.split.launched: {:?} is not a plan id", a.plan))?;
        let (ticket, data) =
            self.store.split_plan_get(seq)?.ok_or_else(|| anyhow!("wf.split.launched: no plan {}", plan_id(seq)))?;
        if ticket != me {
            bail!("wf.split.launched: plan {} belongs to another ticket", plan_id(seq));
        }
        let reserved = data["reserved"].clone();
        let plan = load(seq, data)?;
        let Some(pr) = (a.pr as usize).checked_sub(1).and_then(|i| plan.prs.get(i)) else {
            bail!("wf.split.launched: plan {} has PRs 1 to {}, not {}", plan.id, plan.prs.len(), a.pr);
        };
        let thread = a.thread.trim();
        if thread.is_empty() {
            bail!("wf.split.launched: empty thread");
        }
        let (launch_id, known_link) = self.worker_launch(me, thread)?;
        let mine: Vec<&Value> = reserved
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| launch_id.as_deref().is_some_and(|id| r["launchId"] == id))
            .collect();
        let held: Vec<u64> = mine.iter().filter_map(|r| r["pr"].as_u64()).collect();
        let launch_run = mine.iter().find(|r| r["pr"] == pr.n).and_then(|r| s(&r["runId"]));
        let at_launch = mine.iter().find(|r| r["pr"] == pr.n).and_then(|r| s(&r["list"]));
        if !held.contains(&u64::from(pr.n)) {
            match held.first() {
                Some(other) => bail!(
                    "wf.split.launched: thread {thread} was launched for PR {other} of plan {}, not PR {}",
                    plan.id,
                    pr.n
                ),
                None => bail!(
                    "wf.split.launched: thread {thread} was not launched for plan {}; pass plan: \"{}\" and part: \
                     \"{}/{}\" to wf.openChild when you launch PR {}'s worker",
                    plan.id,
                    plan.id,
                    pr.n,
                    plan.prs.len(),
                    pr.n
                ),
            }
        }
        let pick = match a.pick {
            Some(n) => {
                let p = self.store.pick_get(n)?.ok_or_else(|| anyhow!("wf.split.launched: no pick {n}"))?;
                match p.thread.as_deref() {
                    Some(t) if t == thread => {}
                    Some(t) => bail!("wf.split.launched: pick {n} launched thread {t}, not {thread}"),
                    None => {
                        bail!("wf.split.launched: pick {n} is not bound to a thread; report it with wf.picked first")
                    }
                }
                Some(p)
            }
            None => self.store.pick_by_thread(thread)?,
        };
        let Running { instance, model, effort, executed, run_instance, link, branch } =
            self.running_model(thread, launch_run.as_deref()).await;
        if model.is_none() {
            bail!(
                "wf.split.launched: T3 does not report thread {thread}'s model yet, so the launch is not checked; \
                 try again once the thread has started"
            );
        }
        let at = self.now();
        let mut launch = PlanLaunch {
            pr: pr.n,
            thread: thread.to_string(),
            link: link.or_else(|| known_link.as_deref().and_then(web_link)),
            at_local: local_clock(&at),
            at,
            model,
            effort,
            instance,
            pool: pick.as_ref().map(|p| p.pool.clone()),
            pick: pick.as_ref().map(|p| p.reason.clone()),
            skipped: pick.as_ref().map(skipped_of).unwrap_or_default(),
            differences: Vec::new(),
            notes: Vec::new(),
        };
        launch.differences = compare(&pr.worker, &launch);
        match branch.as_deref() {
            Some(b) if b != pr.branch => launch.differences.push(format!("works on branch {b}, planned {}", pr.branch)),
            Some(_) => {}
            None => launch.notes.push("T3 did not report the launched thread's branch".into()),
        }
        if let Some(p) = &pick {
            launch.differences.extend(self.against_pick(p, &pr.worker, &launch));
        }
        let configured = launch.model.clone().unwrap_or_default();
        let verified = executed.is_some();
        match executed {
            Some(e) if !same_model(&configured, &e) => {
                launch.differences.push(format!("configured for {configured}, but T3 reports its run executed {e}"))
            }
            Some(_) => {
                if launch.effort.is_some() {
                    launch.notes.push("effort as configured: T3 reports no run's effort".into());
                }
            }
            None => launch.notes.push(match &launch_run {
                Some(r) => format!(
                    "unverified: T3 has not reported the model its launch run `{r}` executed, so this is its \
                     configured selection"
                ),
                None => "unverified: T3 has not reported the model the thread's current run executed, so this is \
                         its configured selection"
                    .into(),
            }),
        }
        if let (Some(ran), Some(on)) = (&run_instance, &launch.instance)
            && ran != on
        {
            launch.differences.push(format!("configured on `{on}`, but its run ran on `{ran}`"));
        }
        if let Some(f) = &pr.worker.fallback {
            launch.notes.push(format!("the plan noted: {f}"));
        }
        if let Some(why) = at_launch.filter(|r| pr.worker.fallback.as_deref() != Some(r.as_str())) {
            launch.notes.push(format!("at launch, the worker list {why}"));
        }
        let mut kept = launch;
        let updated = self.store.split_plan_update(seq, move |d| {
            let mut launches: Vec<PlanLaunch> = serde_json::from_value(d["launches"].clone()).unwrap_or_default();
            if let Some(i) = launches.iter().position(|l| l.pr == kept.pr && l.thread == kept.thread) {
                let was = launches.remove(i);
                if reading(&was) == reading(&kept) {
                    kept.at.clone_from(&was.at);
                    kept.at_local.clone_from(&was.at_local);
                }
                let first = was.notes.iter().find(|n| n.starts_with(FIRST_READING)).cloned().or_else(|| {
                    (reading(&was) != reading(&kept))
                        .then(|| format!("{FIRST_READING}{} as {}", was.at_local, reading_text(&was)))
                });
                kept.notes.extend(first);
            }
            launches.push(kept);
            d["launches"] = serde_json::to_value(launches)?;
            d["rev"] = json!(d["rev"].as_u64().unwrap_or(0) + 1);
            Ok(())
        })?;
        let stored: PlanLaunch = updated["launches"]
            .as_array()
            .and_then(|ls| ls.last())
            .map(|l| serde_json::from_value(l.clone()))
            .transpose()?
            .ok_or_else(|| anyhow!("wf.split.launched: the launch was not stored"))?;
        let line = render_launch(pr, &stored);
        Ok(json!({"differences": stored.differences, "asPlanned": stored.differences.is_empty(),
            "verified": verified, "line": line}))
    }

    fn against_pick(&self, p: &PickRecord, planned: &PlanModel, got: &PlanLaunch) -> Vec<String> {
        let mut diff = Vec::new();
        if got.instance.as_deref().is_some_and(|i| i != p.instance_id) {
            diff.push(format!(
                "inspan picked `{}` from pool `{}`, but the thread runs on `{}`",
                p.instance_id,
                p.pool,
                got.instance.as_deref().unwrap_or_default()
            ));
        }
        if got.instance.is_none() && planned.instance.is_none() {
            diff.push(format!("T3 did not report the thread's instance; inspan picked `{}`", p.instance_id));
        }
        let runs = got.model.as_deref();
        let plan_reported = planned
            .model
            .as_deref()
            .is_some_and(|m| same_model(&p.model, m) && runs.is_some_and(|r| !same_model(m, r)));
        if runs.is_none_or(|r| !same_model(&p.model, r)) && !plan_reported {
            diff.push(format!(
                "inspan picked {} from pool `{}`, but the thread runs {}",
                p.model,
                p.pool,
                got.model.as_deref().unwrap_or("an unreported model")
            ));
        }
        let config = self.config();
        let want = p.effort.clone().unwrap_or_else(|| {
            config.pools.get(&p.pool).and_then(|c| {
                c.members
                    .iter()
                    .find(|m| m.instance_id == p.instance_id)
                    .and_then(|m| m.effort.clone())
                    .or(c.effort.clone())
            })
        });
        if matches!(p.effort, Some(None))
            && let Some(e) = got.effort.as_deref()
        {
            diff.push(format!(
                "inspan picked the provider's default effort from pool `{}`, but the thread runs effort {e}",
                p.pool
            ));
        }
        if let Some(want) = want
            && planned.effort.as_deref() != Some(want.as_str())
            && got.effort.as_deref() != Some(want.as_str())
        {
            diff.push(format!(
                "inspan picked effort {want} from pool `{}`, but the thread runs {}",
                p.pool,
                got.effort.as_deref().map_or("an unreported effort".to_string(), |e| format!("effort {e}"))
            ));
        }
        diff
    }

    fn worker_launch(&self, me: &str, thread: &str) -> Result<(Option<String>, Option<String>)> {
        let not_mine = || anyhow!("wf.split.launched: thread {thread} is not a worker this ticket launched");
        if let Some(l) = self.store.link_get(thread)? {
            if l.parent != me {
                return Err(not_mine());
            }
            return Ok((l.launch_id, l.link));
        }
        match self.store.pending_all()?.into_iter().find(|p| p.thread.as_deref() == Some(thread)) {
            Some(p) if p.parent == me => Ok((p.launch_id, p.link)),
            Some(_) => Err(not_mine()),
            None => bail!(
                "wf.split.launched: thread {thread} has no link to this ticket yet: launch it through execute with \
                 the brief from wf.openChild, or call again once it has joined"
            ),
        }
    }

    pub(crate) fn split_reserve_check(
        &self,
        me: &str,
        role: &str,
        plan: &str,
        part: Option<&str>,
    ) -> Result<(i64, u32)> {
        let seq =
            plan_seq(plan).ok_or_else(|| anyhow!("wf.openChild: plan {plan:?} is not a plan id from wf.split"))?;
        let (ticket, data) =
            self.store.split_plan_get(seq)?.ok_or_else(|| anyhow!("wf.openChild: no plan {}", plan_id(seq)))?;
        if ticket != me {
            bail!("wf.openChild: plan {} belongs to another ticket", plan_id(seq));
        }
        if role != "worker" {
            bail!("wf.openChild: plan applies only to role worker");
        }
        let total = data["prs"].as_array().map_or(0, Vec::len);
        part.and_then(|p| {
            let (n, of) = p.split_once('/')?;
            let n = n.trim().parse::<u32>().ok()?;
            (of.trim().parse::<usize>().ok()? == total && n >= 1 && n as usize <= total).then_some((seq, n))
        })
        .ok_or_else(|| {
            anyhow!(
                "wf.openChild: plan {} has {total} PRs, so part must be n/{total}, n being the PR this worker builds",
                plan_id(seq)
            )
        })
    }

    pub(crate) fn note_models_lookup(&self, me: &str, models: &Value) {
        let seen = ModelsSeen { profile: s(&models["profile"]["name"]), list: list_reason(&models["worker"]) };
        self.models_seen.lock().unwrap_or_else(|e| e.into_inner()).insert(me.to_string(), seen);
    }

    pub(crate) async fn split_list_now(&self, me: &str, rep: &Reported, seq: i64, n: u32) -> Option<String> {
        let (_, data) = self.store.split_plan_get(seq).ok().flatten()?;
        let profile = s(&data["prs"][n.saturating_sub(1) as usize]["profile"]["name"]);
        let seen = self.models_seen.lock().unwrap_or_else(|e| e.into_inner()).remove(me);
        if let Some(seen) = seen.filter(|x| x.profile == profile) {
            return seen.list;
        }
        let sel = profile.map_or_else(|| json!({}), |p| json!({"profile": p}));
        let models = self.split_slot(me, rep, s(&data["repo"]).as_deref(), "models", &sel).await.ok()?;
        list_reason(&models["worker"])
    }

    pub(crate) fn split_reserve(&self, seq: i64, launch: &str, n: u32, list: Option<&str>) -> Result<()> {
        self.store.split_plan_update(seq, |d| {
            let mut reserved = d["reserved"].as_array().cloned().unwrap_or_default();
            let mut held = json!({"launchId": launch, "pr": n});
            if let Some(why) = list {
                held["list"] = json!(why);
            }
            reserved.push(held);
            let over = reserved.len().saturating_sub(MAX_RESERVED);
            reserved.drain(..over);
            d["reserved"] = Value::Array(reserved);
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn split_plan_text_in(&self, handle: &str, body: &str) -> Option<String> {
        let seq = self.store.split_plan_of_message(handle).ok().flatten()?;
        let text = format!("\n\n{}", render(&self.split_plan_view(&plan_id(seq))?));
        body.contains(&text).then_some(text)
    }

    pub(crate) fn split_plan_view(&self, id: &str) -> Option<SplitPlan> {
        let seq = plan_seq(id)?;
        let (_, data) = self.store.split_plan_get(seq).ok().flatten()?;
        load(seq, data).ok()
    }

    pub(crate) fn split_plan_brief(&self, ticket: &str) -> Value {
        match self.store.split_plan_latest(ticket).ok().flatten() {
            Some((seq, d)) => json!({
                "id": plan_id(seq),
                "at": d["at"],
                "prs": d["prs"].as_array().map_or(0, Vec::len),
                "launches": d["launches"].as_array().map_or(0, Vec::len),
                "rev": d["rev"].as_u64().unwrap_or(0),
            }),
            None => Value::Null,
        }
    }

    pub(crate) fn split_plan_checked(&self, me: &str, kind: &str, id: &str) -> Result<SplitPlan> {
        if kind != "gate" {
            bail!("wf.send: plan applies only to kind gate");
        }
        let seq = plan_seq(id).ok_or_else(|| anyhow!("wf.send: plan {id:?} is not a plan id from wf.split"))?;
        let (ticket, data) =
            self.store.split_plan_get(seq)?.ok_or_else(|| anyhow!("wf.send: no plan {}", plan_id(seq)))?;
        if ticket != me {
            bail!("wf.send: plan {} belongs to another ticket", plan_id(seq));
        }
        load(seq, data)
    }
}

fn skill_name(k: &Value) -> Option<String> {
    s(&k["name"]).or_else(|| s(&k["ref"]))
}

fn review_absent(review: &Value) -> bool {
    let unset = review["source"] == "default"
        || review["note"].as_str().is_some_and(|n| n.starts_with(crate::slots::NO_REVIEWER_NOTE));
    review["skill"]["status"] == "missing" || (review["skill"].is_null() && unset)
}

pub(crate) struct ModelsSeen {
    profile: Option<String>,
    list: Option<String>,
}

fn list_reason(worker: &Value) -> Option<String> {
    let skipped = !worker["skipped"].as_array().is_none_or(Vec::is_empty);
    if worker["chain"].is_array() && skipped { s(&worker["reason"]) } else { None }
}

fn ignored_config(slot: &Value, warnings: &mut Vec<String>) {
    for w in slot["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if w.starts_with("config problem (ignored)") && !warnings.iter().any(|x| x == w) {
            warnings.push(w.to_string());
        }
    }
}

fn review_args_known(review: &Value) -> bool {
    review_skill(review).as_deref() == Some(crate::slots::DEFAULT_REVIEW)
}

fn review_skill(review: &Value) -> Option<String> {
    skill_name(&review["skill"]).or_else(|| review_absent(review).then(|| crate::slots::DEFAULT_REVIEW.to_string()))
}

fn review_arg(args: &str, key: &str) -> Option<String> {
    args.lines()
        .flat_map(|l| l.split_whitespace().take_while(|w| !w.starts_with("focus=")))
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
        .map(String::from)
}

fn skill_names(skills: &Value) -> Vec<String> {
    skills
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|k| {
            let name = skill_name(k)?;
            Some(if k["status"] == "missing" { format!("{name} (not installed)") } else { name })
        })
        .collect()
}

const FIRST_READING: &str = "first reported at ";

fn reading(l: &PlanLaunch) -> (&Option<String>, &Option<String>, &Option<String>) {
    (&l.model, &l.effort, &l.instance)
}

fn reading_text(l: &PlanLaunch) -> String {
    let mut t = l.model.clone().unwrap_or_else(|| "an unreported model".into());
    if let Some(e) = &l.effort {
        t.push_str(&format!(", effort {e}"));
    }
    if let Some(i) = &l.instance {
        t.push_str(&format!(" on `{i}`"));
    }
    t
}

fn skipped_of(p: &PickRecord) -> Vec<String> {
    p.skipped
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| Some(format!("`{}`: {}", x["instanceId"].as_str()?, x["reason"].as_str().unwrap_or("skipped"))))
        .collect()
}

type PrKey = fn(&PlanPr) -> Value;

struct Running {
    instance: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    executed: Option<String>,
    run_instance: Option<String>,
    link: Option<String>,
    branch: Option<String>,
}

fn inherits_lead(worker: &Value) -> bool {
    let unresolved = worker["problem"].is_string() || worker["modelSelection"].is_null();
    !worker["spec"].is_object() || (unresolved && worker["source"] != "launch")
}

fn same_model(want: &str, have: &str) -> bool {
    want == have || snapshot_of(want, have) || snapshot_of(have, want)
}

fn snapshot_of(alias: &str, model: &str) -> bool {
    let Some(date) = model.strip_prefix(alias).and_then(|r| r.strip_prefix(['-', '@'])) else { return false };
    let digits: String = date.chars().filter(|c| *c != '-').collect();
    let shape = match date.len() {
        8 => !date.contains('-'),
        10 => date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-',
        _ => false,
    };
    let num = |r: std::ops::Range<usize>| digits.get(r).and_then(|d| d.parse::<u32>().ok());
    shape
        && digits.len() == 8
        && digits.chars().all(|c| c.is_ascii_digit())
        && num(0..4).is_some_and(|y| (2000..2100).contains(&y))
        && match (num(0..4), num(4..6), num(6..8)) {
            (Some(y), Some(m), Some(d)) => d >= 1 && d <= days_in(y, m),
            _ => false,
        }
}

fn days_in(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        _ => 0,
    }
}

pub(crate) fn web_link(link: &str) -> Option<String> {
    let target = match link.trim().strip_prefix('[').and_then(|r| r.split_once("](")) {
        Some((_, rest)) => rest.strip_suffix(')')?,
        None => link.trim(),
    };
    (target.starts_with("https://") || target.starts_with("http://")).then(|| target.to_string())
}

fn mark_differences(prs: &mut [PlanPr]) {
    if prs.len() < 2 {
        return;
    }
    let keys: [(&str, PrKey); 4] = [
        ("worker", |p| json!(p.worker)),
        ("reviewer", |p| json!(p.reviewer)),
        ("review", |p| json!(p.review)),
        ("publishing passes", |p| json!(p.publishing)),
    ];
    for (name, key) in keys {
        let first = key(&prs[0]);
        if prs.iter().any(|p| key(p) != first) {
            for p in prs.iter_mut() {
                p.differs.push(name.to_string());
            }
        }
    }
}

fn compare(planned: &PlanModel, got: &PlanLaunch) -> Vec<String> {
    let mut diff = Vec::new();
    if planned.state == "unavailable" {
        diff.push(format!(
            "the plan had no usable worker model ({})",
            planned.fallback.as_deref().unwrap_or("unavailable")
        ));
    }
    match (&planned.pool, &got.pool) {
        (Some(p), None) => diff.push(format!("planned pool `{p}`, but no pool pick was reported for this launch")),
        (Some(p), Some(q)) if p != q => diff.push(format!("picked from pool `{q}`, not the planned pool `{p}`")),
        (None, Some(q)) => diff.push(format!("picked from pool `{q}`, but the plan named no pool")),
        _ => {}
    }
    match (&planned.model, &got.model) {
        (Some(want), Some(have)) if !same_model(want, have) => diff.push(format!("runs {have}, planned {want}")),
        _ => {}
    }
    match (&planned.effort, &got.effort) {
        (Some(want), Some(have)) if want != have => diff.push(format!("effort {have}, planned {want}")),
        (Some(want), None) => diff.push(format!("T3 did not report the thread's effort; planned {want}")),
        _ => {}
    }
    match (&planned.instance, &got.instance) {
        (Some(want), Some(have)) if want != have => diff.push(format!("runs on `{have}`, planned `{want}`")),
        (Some(want), None) => diff.push(format!("T3 did not report the thread's instance; planned `{want}`")),
        _ => {}
    }
    diff
}

fn settings(
    s: &SettingsIn,
    delivery: &Value,
    pr_files: &[Option<Vec<String>>],
    reviews: &[(String, String)],
    publishes: &[(String, String)],
    prs: &[PlanPr],
) -> Result<Vec<PlanSetting>> {
    let given = |label: &str, v: &SettingIn| -> Result<PlanSetting> {
        let (value, inferred) = v.parts();
        Ok(PlanSetting {
            label: label.into(),
            value: text(&format!("settings {label}"), value, MAX_TEXT, false)?,
            how: if inferred { "inferred" } else { "explicit" }.into(),
        })
    };
    let mut out = vec![given("Tracker", &s.tracker)?, given("Merge method", &s.merge_method)?];
    out.push(PlanSetting {
        label: "Delivery and gates".into(),
        value: delivery_text(delivery, pr_files),
        how: slot_how(delivery, &Value::Null),
    });
    out.push(given("Checks", &s.checks)?);
    let mut passes = by_pr("Passes", publishes);
    for p in prs.iter().filter(|p| !p.passes.is_empty()) {
        passes.value.push_str(&format!("; PR {} also runs {}", p.n, p.passes.join(", ")));
    }
    out.push(passes);
    out.push(by_pr("Review", reviews));
    out.push(given("Commits", &s.commits)?);
    for (label, v) in
        [("PR format", &s.pr_format), ("Identity", &s.identity), ("In-progress label", &s.in_progress_label)]
    {
        if let Some(v) = v {
            out.push(given(label, v)?);
        }
    }
    Ok(out)
}

fn slot_how(v: &Value, profile: &Value) -> String {
    match v["source"].as_str() {
        Some("default") | None => "default".into(),
        Some(src) => format!("workflow config: {}", source_label(src, profile)),
    }
}

fn by_pr(label: &str, per: &[(String, String)]) -> PlanSetting {
    let Some(first) = per.first() else {
        return PlanSetting { label: label.into(), value: "none".into(), how: "default".into() };
    };
    if per.iter().all(|x| x == first) {
        return PlanSetting { label: label.into(), value: first.0.clone(), how: first.1.clone() };
    }
    let value =
        per.iter().enumerate().map(|(i, (v, how))| format!("PR {}: {v} ({how})", i + 1)).collect::<Vec<_>>().join("; ");
    PlanSetting { label: label.into(), value: format!("differs by PR: {value}"), how: "workflow config, by PR".into() }
}

fn delivery_text(d: &Value, pr_files: &[Option<Vec<String>>]) -> String {
    if let Some(p) = d["problem"].as_str() {
        return format!("not resolved: {p}");
    }
    let steps: Vec<String> = d["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|st| {
            let id = st["id"].as_str().unwrap_or("?");
            let mut t = match (st["kind"].as_str(), skill_name(&st["skill"])) {
                (Some("skill") | None, Some(name)) if name != id => format!("{id} via {name}"),
                _ => id.to_string(),
            };
            let mut meta = vec![
                format!("{} scope", st["scope"].as_str().unwrap_or("pr")),
                format!("gate {}", st["gate"].as_str().unwrap_or("always")),
            ];
            if st["watch"] == true {
                meta.push("watched".into());
            }
            if st["skill"]["status"] == "missing" {
                meta.push(format!(
                    "skill {} is not installed, so this step is skipped",
                    st["skill"]["ref"].as_str().or(st["skill"]["name"].as_str()).unwrap_or("?")
                ));
            }
            let paths: Vec<&str> = st["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if !paths.is_empty() {
                meta.push(format!("only for {}: {}", paths.join(", "), applies_to(&paths, pr_files)));
            }
            t.push_str(&format!(" ({})", meta.join(", ")));
            t
        })
        .collect();
    let mut out = if steps.is_empty() { "none".to_string() } else { steps.join(" -> ") };
    if let Some(c) = d["closeAfter"].as_str() {
        out.push_str(&format!("; the issue closes after the {c}"));
    }
    out
}

fn applies_to(paths: &[&str], pr_files: &[Option<Vec<String>>]) -> String {
    let mut hit = Vec::new();
    let mut unknown = Vec::new();
    for (i, files) in pr_files.iter().enumerate() {
        match files {
            Some(f) if f.iter().any(|f| paths.iter().any(|g| crate::slots::glob_matches(g, f).unwrap_or(false))) => {
                hit.push(format!("PR {}", i + 1));
            }
            Some(_) => {}
            None => unknown.push(format!("PR {}", i + 1)),
        }
    }
    let mut out = if hit.is_empty() { "no PR in this split".to_string() } else { hit.join(", ") };
    if !unknown.is_empty() {
        out.push_str(&format!(
            "; {} list{} no files, so it is decided when {} deliver{}",
            unknown.join(", "),
            if unknown.len() == 1 { "s" } else { "" },
            if unknown.len() == 1 { "it" } else { "they" },
            if unknown.len() == 1 { "s" } else { "" },
        ));
    }
    out
}

pub(crate) fn model_text(m: &PlanModel) -> String {
    let mut out = match m.state.as_str() {
        "deferred" | "none" => m.detail.clone().unwrap_or_else(|| m.state.clone()),
        _ => {
            let what = match (&m.model, &m.effort) {
                (Some(model), Some(e)) => format!("{model}, effort {e}"),
                (Some(model), None) => model.clone(),
                (None, _) if m.pool.is_some() => String::new(),
                (None, _) => "model not known".into(),
            };
            let mut t = match &m.pool {
                Some(p) if what.is_empty() => format!("pool `{p}`"),
                Some(p) => format!("pool `{p}`: {what}"),
                None => what,
            };
            if let Some(i) = &m.instance {
                t.push_str(&format!(" on `{i}`"));
            }
            if let Some(d) = &m.detail {
                t.push_str(&format!("; {d}"));
            }
            t
        }
    };
    if m.state == "unavailable" {
        out = format!("unavailable: {out}");
    }
    out.push_str(&format!(" · selected by {}", m.source));
    if let Some(f) = &m.fallback {
        out.push_str(&format!(" · **not applied:** {f}"));
    }
    if let Some(w) = &m.warning {
        out.push_str(&format!(" · **warning:** {w}"));
    }
    out
}

pub(crate) fn render(plan: &SplitPlan) -> String {
    let n = plan.prs.len();
    let mut out = format!(
        "**Split plan {}**{}: {n} PR{}, in merge order\n\n",
        plan.id,
        plan.label.as_deref().map(|l| format!(" for {l}")).unwrap_or_default(),
        if n == 1 { "" } else { "s" }
    );
    for p in &plan.prs {
        out.push_str(&format!("{}. **{}**\n", p.n, p.title));
        out.push_str(&format!("   - **Branch:** `{}`\n", p.branch));
        out.push_str(&format!("   - **Scope:** {}\n", one_line(&p.scope)));
        out.push_str(&format!("   - **Acceptance:** {}\n", one_line(&p.acceptance)));
        if let Some(sub) = &p.sub_issue {
            out.push_str(&format!("   - **Sub-issue:** {sub}\n"));
        }
        if !p.depends_on.is_empty() {
            out.push_str(&format!("   - **Depends on:** {}\n", p.depends_on.join(", ")));
        }
        if let Some(pr) = &p.profile {
            let why = if pr.source.is_empty() { String::new() } else { format!(" ({})", pr.source) };
            out.push_str(&format!("   - **Profile:** {}{why}\n", pr.name));
        }
        if p.differs.iter().any(|d| d == "worker") {
            out.push_str(&format!("   - **Worker (planned):** {}\n", model_text(&p.worker)));
        }
        if p.differs.iter().any(|d| d == "reviewer") {
            out.push_str(&format!("   - **Reviewer ({}):** {}\n", p.reviewer.state, model_text(&p.reviewer)));
        }
        if p.differs.iter().any(|d| d == "review") {
            out.push_str(&format!("   - **Review:** {}\n", p.review.as_deref().unwrap_or("none")));
        }
        if !p.passes.is_empty() {
            out.push_str(&format!("   - **Passes:** {}\n", p.passes.join(", ")));
        }
        if p.differs.iter().any(|d| d == "publishing passes") {
            let pub_passes = if p.publishing.is_empty() { "none".to_string() } else { p.publishing.join(", ") };
            out.push_str(&format!("   - **Publishing passes:** {pub_passes}\n"));
        }
    }
    out.push_str("\n### Models\n");
    out.push_str(&format!("- **Ticket lead ({}):** {}\n", plan.lead.state, model_text(&plan.lead)));
    let every = if n == 1 { String::new() } else { ", every PR".into() };
    match &plan.worker {
        Some(w) => out.push_str(&format!("- **Worker (planned{every}):** {}\n", model_text(w))),
        None => out.push_str("- **Worker:** differs by PR, listed under each PR\n"),
    }
    match &plan.reviewer {
        Some(r) => out.push_str(&format!("- **Reviewer ({}{every}):** {}\n", r.state, model_text(r))),
        None => out.push_str("- **Reviewer:** differs by PR, listed under each PR\n"),
    }
    out.push_str("\n### Settings\n");
    for st in &plan.settings {
        let how = match st.how.as_str() {
            "explicit" => String::new(),
            h => format!(" ({h})"),
        };
        out.push_str(&format!("- **{}:** {}{how}\n", st.label, one_line(&st.value)));
    }
    out.push_str("\n### Approval\n");
    for a in &plan.approval {
        out.push_str(&format!("- {a}\n"));
    }
    if !plan.warnings.is_empty() {
        out.push_str("\n### Warnings\n");
        for w in &plan.warnings {
            out.push_str(&format!("- {}\n", one_line(w)));
        }
    }
    out
}

fn one_line(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn render_launch(pr: &PlanPr, l: &PlanLaunch) -> String {
    let what = match (&l.model, &l.effort) {
        (Some(m), Some(e)) => format!("{m}, effort {e}"),
        (Some(m), None) => m.clone(),
        _ => "an unreported model".into(),
    };
    let mut out = format!("**PR {} worker launched:** {what}", pr.n);
    if let Some(i) = &l.instance {
        out.push_str(&format!(" on `{i}`"));
    }
    if let Some(p) = &l.pool {
        out.push_str(&format!(", picked from pool `{p}`"));
        if let Some(why) = &l.pick {
            out.push_str(&format!(" ({why})"));
        }
    }
    if !l.skipped.is_empty() {
        out.push_str(&format!("; skipped {}", l.skipped.join(", ")));
    }
    out.push('.');
    if l.differences.is_empty() {
        out.push_str(" As planned.");
    } else {
        out.push_str(&format!(" **Differs from the plan:** {}.", l.differences.join("; ")));
    }
    if !l.notes.is_empty() {
        out.push_str(&format!(" {}.", l.notes.join("; ")));
    }
    if let Some(link) = &l.link {
        out.push_str(&format!(" {link}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dated_snapshot_is_the_same_model_and_other_suffixes_are_not() {
        assert!(same_model("gpt-4.1", "gpt-4.1-2025-04-14"));
        assert!(same_model("claude-opus-5-5-20261101", "claude-opus-5-5"));
        assert!(same_model("special", "special@20261201"));
        assert!(!same_model("model", "model-123456"));
        assert!(!same_model("model", "model-20261341"));
        assert!(!same_model("claude-opus-5", "claude-opus-5-5"));
        assert!(!same_model("worker", "worker-2026-02-31"));
        assert_eq!(review_arg("rounds=2 focus=check whether model=x is set", "model"), None);
        assert_eq!(review_arg("focus=a\nprovider=codex model=m", "model").as_deref(), Some("m"));
        assert!(!same_model("worker", "worker-20250229"));
        assert!(same_model("worker", "worker-2028-02-29"));
    }

    fn test_wf() -> (std::sync::Arc<crate::store::Store>, std::sync::Arc<crate::wf::Wf>) {
        use std::sync::Arc;
        let store = Arc::new(crate::store::Store::open_memory().unwrap());
        let wf = crate::wf::Wf::new(
            store.clone(),
            Arc::new(crate::fake::FakeT3::default()),
            Arc::new(crate::clock::FakeClock::at("2026-04-12T10:00:00Z")),
            Arc::new(crate::config::Config::default()),
            Arc::new(crate::fake::FakeRemotes::default()),
            Arc::new(crate::fake::FakeGitHub::default()),
            Arc::new(crate::fake::FakeGitLab::default()),
            Arc::new(crate::upstream::UpstreamManager::empty()),
        );
        (store, wf)
    }

    #[test]
    fn a_provider_default_pick_differs_from_an_explicit_effort_even_when_the_plan_named_it() {
        let (_, wf) = test_wf();
        let pick: crate::store::PickRecord = serde_json::from_value(json!({
            "pool": "plain", "instanceId": "second", "model": "special", "strategy": "s", "reason": "r",
            "skipped": [], "at": "2026-04-12T10:00:00Z", "effort": null,
        }))
        .unwrap();
        assert_eq!(pick.effort, Some(None));
        let planned = PlanModel { effort: Some("high".into()), model: Some("special".into()), ..PlanModel::default() };
        let got = PlanLaunch {
            pr: 1,
            thread: "w".into(),
            link: None,
            at: String::new(),
            at_local: String::new(),
            model: Some("special".into()),
            effort: Some("high".into()),
            instance: Some("second".into()),
            pool: Some("plain".into()),
            pick: None,
            skipped: Vec::new(),
            differences: Vec::new(),
            notes: Vec::new(),
        };
        assert_eq!(
            wf.against_pick(&pick, &planned, &got),
            ["inspan picked the provider's default effort from pool `plain`, but the thread runs effort high"]
        );
    }

    #[test]
    fn a_mixed_pool_pick_matches_a_dated_snapshot_of_its_model() {
        let (_, wf) = test_wf();
        let pick: crate::store::PickRecord = serde_json::from_value(json!({
            "pool": "mixed", "instanceId": "second", "model": "special", "strategy": "s", "reason": "r",
            "skipped": [], "at": "2026-04-12T10:00:00Z",
        }))
        .unwrap();
        let planned = PlanModel { pool: Some("mixed".into()), ..PlanModel::default() };
        let launch = |model: &str| PlanLaunch {
            pr: 1,
            thread: "w".into(),
            link: None,
            at: String::new(),
            at_local: String::new(),
            model: Some(model.into()),
            effort: None,
            instance: Some("second".into()),
            pool: Some("mixed".into()),
            pick: None,
            skipped: Vec::new(),
            differences: Vec::new(),
            notes: Vec::new(),
        };
        assert_eq!(wf.against_pick(&pick, &planned, &launch("special-2026-12-01")), Vec::<String>::new());
        assert_eq!(
            wf.against_pick(&pick, &planned, &launch("special-mini")),
            ["inspan picked special from pool `mixed`, but the thread runs special-mini"]
        );
    }

    #[test]
    fn a_planned_alias_does_not_hide_a_snapshot_other_than_the_pick() {
        let (_, wf) = test_wf();
        let pick: crate::store::PickRecord = serde_json::from_value(json!({
            "pool": "uniform", "instanceId": "first", "model": "special-2026-11-01", "strategy": "s", "reason": "r",
            "skipped": [], "at": "2026-04-12T10:00:00Z",
        }))
        .unwrap();
        let planned = |model: &str| PlanModel {
            model: Some(model.into()),
            pool: Some("uniform".into()),
            instance: Some("first".into()),
            ..PlanModel::default()
        };
        let launch = |model: &str| PlanLaunch {
            pr: 1,
            thread: "w".into(),
            link: None,
            at: String::new(),
            at_local: String::new(),
            model: Some(model.into()),
            effort: None,
            instance: Some("first".into()),
            pool: Some("uniform".into()),
            pick: None,
            skipped: Vec::new(),
            differences: Vec::new(),
            notes: Vec::new(),
        };
        let both = |plan: &str, runs: &str| {
            let mut d = compare(&planned(plan), &launch(runs));
            d.extend(wf.against_pick(&pick, &planned(plan), &launch(runs)));
            d
        };
        assert_eq!(
            both("special", "special-2026-12-01"),
            ["inspan picked special-2026-11-01 from pool `uniform`, but the thread runs special-2026-12-01"]
        );
        assert_eq!(both("special", "special-2026-11-01"), Vec::<String>::new());
        assert_eq!(both("special", "special"), Vec::<String>::new());
        assert_eq!(both("special", "other"), ["runs other, planned special"]);
        assert_eq!(
            both("plain", "other"),
            [
                "runs other, planned plain",
                "inspan picked special-2026-11-01 from pool `uniform`, but the thread runs other"
            ]
        );
    }

    #[test]
    fn moving_a_ticket_or_worker_moves_its_split_plans() {
        let (store, _) = test_wf();
        let at = "2026-04-12T10:00:00Z";
        let plan = json!({"ticket": "t:old", "reserved": [{"launchId": "L1", "pr": 1}],
            "launches": [{"pr": 1, "thread": "w:old", "link": "https://app.t3.codes/threads/e/w-old"}]});
        let seq = store.split_plan_add("t:old", at, &plan).unwrap();
        let other = store.split_plan_add("t:other", at, &json!({"ticket": "t:other", "launches": []})).unwrap();
        let mv = |old, new, link| crate::store::Rebind {
            old,
            new,
            link,
            board: "board",
            card: None,
            pick: 0,
            summary: "moved",
            at,
        };
        store.rebind(&mv("t:old", "t:new", None)).unwrap();
        let (ticket, data) = store.split_plan_get(seq).unwrap().unwrap();
        assert_eq!((ticket.as_str(), &data["ticket"]), ("t:new", &json!("t:new")));
        assert_eq!(data["reserved"], plan["reserved"]);
        assert_eq!(store.split_plan_latest("t:new").unwrap().unwrap().0, seq);
        assert!(store.split_plan_latest("t:old").unwrap().is_none());
        store.rebind(&mv("w:old", "w:new", Some("[w](https://app.t3.codes/threads/e/w-new)"))).unwrap();
        let (_, data) = store.split_plan_get(seq).unwrap().unwrap();
        assert_eq!(data["launches"][0]["thread"], "w:new");
        assert_eq!(data["launches"][0]["link"], "https://app.t3.codes/threads/e/w-new");
        assert_eq!(store.split_plan_get(other).unwrap().unwrap().0, "t:other");
    }

    #[tokio::test]
    async fn a_launch_run_is_recorded_when_the_worker_joined_before_the_launch_returned() {
        let (store, wf) = test_wf();
        let plan = json!({"reserved": [{"launchId": "L1", "pr": 1}]});
        let seq = store.split_plan_add("t:x", "2026-04-12T10:00:00Z", &plan).unwrap();
        let launched = json!({"threadId": "w", "runId": "r1"});
        wf.note_child_launch("t:x", "x PR 1/1", Some("L1"), &launched).await.unwrap();
        assert_eq!(store.split_plan_get(seq).unwrap().unwrap().1["reserved"][0]["runId"], "r1");
    }

    #[test]
    fn a_launch_link_keeps_only_a_web_target() {
        assert_eq!(web_link("https://app.t3.codes/threads/e/t").as_deref(), Some("https://app.t3.codes/threads/e/t"));
        assert_eq!(
            web_link("[w](https://app.t3.codes/threads/e/t)").as_deref(),
            Some("https://app.t3.codes/threads/e/t")
        );
        assert_eq!(web_link("[w](t3-thread://v2/e/t)"), None);
    }

    #[test]
    fn a_pick_tells_a_default_effort_from_an_older_record() {
        let mut p: PickRecord = serde_json::from_value(json!({"pool": "p", "instanceId": "a", "model": "m",
            "strategy": "weighted", "reason": "weighted", "skipped": [], "at": "t"}))
        .unwrap();
        assert_eq!(p.effort, None);
        p.effort = Some(None);
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["effort"], Value::Null);
        assert!(v.as_object().unwrap().contains_key("effort"));
        assert_eq!(serde_json::from_value::<PickRecord>(v).unwrap().effort, Some(None));
    }
}
