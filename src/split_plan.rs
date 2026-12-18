use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock::local_clock;
use crate::family::model_family;
use crate::slots::EFFORT_OPTIONS;
use crate::store::{LaunchModel, PickRecord};
use crate::wf::{NO_CALLER, Wf};
use crate::wf_slots::Reported;

const MAX_PRS: usize = 20;
const MAX_TEXT: usize = 2000;
const MAX_LINE: usize = 300;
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

    async fn running_model(&self, thread: &str) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
        let read = self.read_thread(thread).await.ok();
        let link = read.as_ref().and_then(|t| s(&t["link"]));
        let live = self.harness().thread_model(thread).await.ok().flatten();
        match live.and_then(|m| serde_json::to_value(m).ok()) {
            Some(sel) => (s(&sel["instanceId"]), s(&sel["model"]), effort_of(&sel["options"]), link),
            None => {
                let t = read.unwrap_or(Value::Null);
                (s(&t["providerInstanceId"]), s(&t["model"]), None, link)
            }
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
            m.instance = s(&spec["provider"]);
        } else {
            m.detail = Some("T3's provider default".into());
        }
        if entry["chain"].is_array() && !entry["skipped"].as_array().is_none_or(Vec::is_empty) {
            m.fallback = s(&entry["reason"]);
        }
        m.warning = s(&entry["warning"]);
        m
    }

    fn planned_worker(&self, entry: &Value, profile: &Value, n: u32, inherited: Option<&Value>) -> PlanModel {
        let when = format!("when PR {n}'s worker launches");
        let mut m = self.planned(entry, profile, &when);
        let launch = entry["source"] == "launch";
        if let Some(problem) = s(&entry["problem"]) {
            m.state = "unavailable".into();
            m.fallback = Some(if launch {
                format!(
                    "{problem}; a one-off choice has no fallback, so the ticket launches nothing for PR {n} until \
                     you pick another"
                )
            } else {
                format!("{problem}; the worker launches on the provider default")
            });
            if !launch {
                m.state = "planned".into();
                m.model = None;
                m.effort = None;
                m.pool = None;
            }
        } else if entry["chain"].is_array() && entry["chosen"].is_null() {
            m.state = "unavailable".into();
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

    fn planned_reviewer(&self, entry: &Value, profile: &Value, n: u32, review: &Value, known: bool) -> PlanModel {
        let skill = skill_name(&review["skill"]).unwrap_or_else(|| "the review skill".into());
        let missing = review["skill"]["status"] == "missing";
        if review["skill"].is_null() || missing {
            let detail = if missing {
                format!("{skill} is not installed, so PR {n} opens without an independent review")
            } else {
                format!("no independent review is configured, so PR {n} opens without one")
            };
            return PlanModel {
                state: "none".into(),
                source: source_label(review["source"].as_str().unwrap_or("default"), profile),
                detail: Some(detail),
                ..PlanModel::default()
            };
        }
        let when = format!("when PR {n}'s worker runs its review");
        if entry["spec"].is_null() && !entry["chain"].is_array() {
            return PlanModel {
                state: "deferred".into(),
                source: source_label(entry["source"].as_str().unwrap_or("default"), profile),
                detail: Some(format!("the review skill's own default: {skill} picks it {when}")),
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
                    "PR {n}'s worker takes the first of {} that is unlike its own model family, when its review \
                     starts",
                    chain.join(", ")
                )),
                ..PlanModel::default()
            };
        }
        let mut m = self.planned(entry, profile, &when);
        if let Some(problem) = s(&entry["problem"]) {
            m.state = "unavailable".into();
            m.fallback = Some(format!("{problem}; the worker asks you before it opens PR {n} without this reviewer"));
        }
        m
    }

    async fn split_lead(&self, me: &str, slot: &Value) -> PlanModel {
        let (instance, model, effort, _) = self.running_model(me).await;
        let overrides = self.ticket_models(me).await.unwrap_or_default();
        let pick = self.store.pick_by_thread(me).ok().flatten();
        let mut m = PlanModel {
            state: if model.is_some() { "running" } else { "unknown" }.into(),
            model: model.clone(),
            effort,
            instance: instance.clone(),
            pool: pick.as_ref().map(|p| p.pool.clone()),
            source: source_label(slot["source"].as_str().unwrap_or("default"), &Value::Null),
            ..PlanModel::default()
        };
        let running = model.as_deref().unwrap_or("an unreported model");
        match &overrides.ticket {
            LaunchModel::Inherit => {
                let spec = &slot["spec"];
                if let Some(pool) = spec["pool"].as_str() {
                    if pick.as_ref().is_none_or(|p| p.pool != pool) {
                        m.fallback = Some(format!(
                            "the ticket setting names pool `{pool}`, but no pick from it was recorded for this thread"
                        ));
                    }
                } else if let (Some(want), Some(have)) = (spec["model"].as_str(), model.as_deref())
                    && want != have
                {
                    m.fallback = Some(format!(
                        "the ticket setting names {want}, but this thread runs {have} (a launch argument, or the \
                         setting changed after launch)"
                    ));
                }
            }
            LaunchModel::Pool { pool } => {
                m.source = ONE_OFF.into();
                if pick.as_ref().is_none_or(|p| &p.pool != pool) {
                    m.fallback =
                        Some(format!("the one-off choice named pool `{pool}`, but this thread runs {running}"));
                }
            }
            LaunchModel::Model { provider, model: want, .. } => {
                m.source = ONE_OFF.into();
                if model.as_deref() != Some(want.as_str()) || instance.as_deref() != Some(provider.as_str()) {
                    m.fallback = Some(format!(
                        "the one-off choice named {want} on `{provider}`, but this thread runs {running} on `{}`",
                        instance.as_deref().unwrap_or("an unreported instance")
                    ));
                }
            }
        }
        if let Some(p) = &pick {
            m.detail = Some(format!("inspan picked it from pool `{}`: {}", p.pool, p.reason));
        }
        if model.is_none() {
            m.detail = Some("T3 did not report this thread's model".into());
        }
        m
    }

    pub(crate) async fn split_call(&self, caller: Option<&str>, rep: &Reported, args: Value) -> Result<Value> {
        let me = caller.filter(|c| !c.is_empty()).ok_or_else(|| anyhow!(NO_CALLER))?;
        let a: SplitArgs = parse("split", args)?;
        let plan = self.split_resolve(me, rep, &a).await?;
        let seq = self.store.split_plan_add(me, &plan.at, &serde_json::to_value(&plan)?)?;
        let plan = SplitPlan { id: plan_id(seq), ..plan };
        Ok(json!({"id": plan.id, "markdown": render(&plan), "plan": plan}))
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
        let lead = self.split_lead(me, &base["ticket"]).await;
        let mut warnings = Vec::new();
        let mut prs = Vec::new();
        let mut files: Vec<String> = Vec::new();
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
            files.extend(p.files.iter().flatten().cloned());
            let mut sel = match (&p.profile, &p.files) {
                (Some(name), _) => json!({"profile": name}),
                (None, Some(f)) => json!({"files": f}),
                (None, None) => json!({}),
            };
            let mut dropped = None;
            let models = match self.split_slot(me, rep, repo, "models", &sel).await {
                Ok(m) => m,
                Err(e) if p.profile.is_some() => {
                    let why = format!(
                        "profile {:?} is not configured, so PR {n} uses the base slots: {e:#}",
                        p.profile.as_deref().unwrap_or_default()
                    );
                    warnings.push(why.clone());
                    dropped = Some(why);
                    sel = p.files.as_ref().map_or_else(|| json!({}), |f| json!({"files": f}));
                    self.split_slot(me, rep, repo, "models", &sel).await?
                }
                Err(e) => return Err(e),
            };
            let profile = &models["profile"];
            let review = self.split_slot(me, rep, repo, "review", &sel).await?;
            let publishing = self.split_slot(me, rep, repo, "passes", &sel).await?;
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
            let mut worker = self.planned_worker(&models["worker"], profile, n, inherited.as_ref());
            if let Some(why) = &dropped {
                worker.fallback = Some(match worker.fallback.take() {
                    Some(f) => format!("{why}; {f}"),
                    None => why.clone(),
                });
            }
            let (family, driver) = self.family_of(&models["worker"]).await;
            let known = family.is_some() || driver.is_some();
            let reviewer_entry = if models["reviewer"]["chain"].is_array() && known {
                let mut again = sel.clone();
                again["avoidFamilies"] = json!(family.iter().collect::<Vec<_>>());
                again["avoidDrivers"] = json!(driver.iter().collect::<Vec<_>>());
                match self.split_slot(me, rep, repo, "models", &again).await {
                    Ok(m) => m["reviewer"].clone(),
                    Err(_) => models["reviewer"].clone(),
                }
            } else {
                models["reviewer"].clone()
            };
            let reviewer = self.planned_reviewer(&reviewer_entry, profile, n, &review, known);
            let review_text = skill_name(&review["skill"]).map(|name| {
                let missing = if review["skill"]["status"] == "missing" { " (not installed)" } else { "" };
                match review["args"].as_str().filter(|a| !a.is_empty()) {
                    Some(args) => format!("{name}{missing}, args `{args}`"),
                    None => format!("{name}{missing}"),
                }
            });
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
                publishing: skill_names(&publishing["skills"]),
                differs: Vec::new(),
            });
        }
        mark_differences(&mut prs);
        let shared = |pick: fn(&PlanPr) -> &PlanModel, field: &str| {
            prs.iter().all(|p| !p.differs.iter().any(|d| d == field)).then(|| pick(&prs[0]).clone())
        };
        let worker = shared(|p| &p.worker, "worker");
        let reviewer = shared(|p| &p.reviewer, "reviewer");
        let files_arg = if files.is_empty() { json!({}) } else { json!({"files": files}) };
        let delivery = self.split_slot(me, rep, repo, "delivery", &files_arg).await?;
        let base_passes = self.split_slot(me, rep, repo, "passes", &json!({})).await?;
        let base_review = self.split_slot(me, rep, repo, "review", &json!({})).await?;
        let settings = settings(&a.settings, &delivery, &base_passes, &base_review, &prs)?;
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
        let plan = load(seq, data)?;
        let Some(pr) = (a.pr as usize).checked_sub(1).and_then(|i| plan.prs.get(i)) else {
            bail!("wf.split.launched: plan {} has PRs 1 to {}, not {}", plan.id, plan.prs.len(), a.pr);
        };
        let thread = a.thread.trim();
        if thread.is_empty() {
            bail!("wf.split.launched: empty thread");
        }
        let pick = match a.pick {
            Some(n) => {
                let p = self.store.pick_get(n)?.ok_or_else(|| anyhow!("wf.split.launched: no pick {n}"))?;
                if let Some(t) = p.thread.as_deref().filter(|t| *t != thread) {
                    bail!("wf.split.launched: pick {n} launched thread {t}, not {thread}");
                }
                Some(p)
            }
            None => self.store.pick_by_thread(thread)?,
        };
        let (instance, model, effort, link) = self.running_model(thread).await;
        let at = self.now();
        let mut launch = PlanLaunch {
            pr: pr.n,
            thread: thread.to_string(),
            link,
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
        (launch.differences, launch.notes) = compare(&pr.worker, &launch);
        let kept = launch.clone();
        self.store.split_plan_update(seq, move |d| {
            let mut launches: Vec<PlanLaunch> = serde_json::from_value(d["launches"].clone()).unwrap_or_default();
            launches.retain(|l| !(l.pr == kept.pr && l.thread == kept.thread));
            launches.push(kept);
            d["launches"] = serde_json::to_value(launches)?;
            Ok(())
        })?;
        let line = render_launch(pr, &launch);
        let mut out = serde_json::to_value(&launch)?;
        out["plan"] = json!(plan.id);
        out["asPlanned"] = json!(launch.differences.is_empty());
        out["line"] = json!(line);
        Ok(out)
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

fn skipped_of(p: &PickRecord) -> Vec<String> {
    p.skipped
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| Some(format!("`{}`: {}", x["instanceId"].as_str()?, x["reason"].as_str().unwrap_or("skipped"))))
        .collect()
}

type PrKey = fn(&PlanPr) -> Value;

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

fn compare(planned: &PlanModel, got: &PlanLaunch) -> (Vec<String>, Vec<String>) {
    let mut diff = Vec::new();
    let mut notes = Vec::new();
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
        (Some(want), Some(have)) if want != have => diff.push(format!("runs {have}, planned {want}")),
        (_, None) => notes.push("T3 did not report the launched thread's model".into()),
        _ => {}
    }
    match (&planned.effort, &got.effort) {
        (Some(want), Some(have)) if want != have => diff.push(format!("effort {have}, planned {want}")),
        (Some(_), None) => notes.push("T3 did not report the launched thread's effort".into()),
        _ => {}
    }
    if let (Some(want), Some(have)) = (&planned.instance, &got.instance)
        && want != have
    {
        diff.push(format!("runs on `{have}`, planned `{want}`"));
    }
    (diff, notes)
}

fn settings(
    s: &SettingsIn,
    delivery: &Value,
    passes: &Value,
    review: &Value,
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
    let from = |v: &Value| match v["source"].as_str() {
        Some("default") | None => "default".to_string(),
        Some(src) => format!("workflow config: {src}"),
    };
    let mut out = vec![given("Tracker", &s.tracker)?, given("Merge method", &s.merge_method)?];
    out.push(PlanSetting { label: "Delivery and gates".into(), value: delivery_text(delivery), how: from(delivery) });
    out.push(given("Checks", &s.checks)?);
    let base = skill_names(&passes["skills"]);
    let mut value = if base.is_empty() { "none on what workers publish".to_string() } else { base.join(", ") };
    for p in prs.iter().filter(|p| !p.passes.is_empty()) {
        value.push_str(&format!("; PR {}: {}", p.n, p.passes.join(", ")));
    }
    out.push(PlanSetting { label: "Passes".into(), value, how: from(passes) });
    let review_value = match skill_name(&review["skill"]) {
        Some(name) => match review["args"].as_str().filter(|a| !a.is_empty()) {
            Some(args) => format!("{name}, args `{args}`"),
            None => name.to_string(),
        },
        None => "none".into(),
    };
    out.push(PlanSetting { label: "Review".into(), value: review_value, how: from(review) });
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

fn delivery_text(d: &Value) -> String {
    let steps: Vec<String> = d["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|st| {
            let mut t = format!(
                "{} ({} scope, gate {}",
                st["id"].as_str().unwrap_or("?"),
                st["scope"].as_str().unwrap_or("pr"),
                st["gate"].as_str().unwrap_or("always")
            );
            if st["watch"] == true {
                t.push_str(", watched");
            }
            t.push(')');
            t
        })
        .collect();
    let mut out = if steps.is_empty() { "none".to_string() } else { steps.join(" -> ") };
    if let Some(c) = d["closeAfter"].as_str() {
        out.push_str(&format!("; the issue closes after the {c}"));
    }
    let skipped: Vec<String> = d["skipped"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| Some(format!("{} ({})", x["id"].as_str()?, x["reason"].as_str().unwrap_or("skipped"))))
        .collect();
    if !skipped.is_empty() {
        out.push_str(&format!("; skipped {}", skipped.join(", ")));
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
