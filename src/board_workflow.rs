use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::board::ModelSettingBody;
use crate::capabilities::Tagger;
use crate::slots::{
    self, Caller, Caps, Folders, ModelSlot, PoolLook, REPO_CONFIG_FILE, REVIEWER_ROLE, Resolved, Resolver, Skill,
};
use crate::wf::Wf;

pub const WORKFLOW_SLOTS: &[&str] = &["review", "passes", "credentials", "delivery"];
pub const REVIEWER_SLOT: &str = REVIEWER_ROLE;
pub const REVIEW_ARGS_SLOT: &str = "reviewArgs";
const PSEUDO_SLOTS: &[&str] = &[REVIEWER_SLOT, REVIEW_ARGS_SLOT];
const REVIEW_SKILL: &str = "review-loop";
const VIEW_ORDER: &[&str] = &["review", REVIEWER_SLOT, REVIEW_ARGS_SLOT, "passes", "credentials", "delivery"];
const REPO_SOURCES: &[&str] = &["AGENTS.md", REPO_CONFIG_FILE, slots::LEGACY_REPO_CONFIG_FILE];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowSlotBody {
    pub value: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoOverrideBody {
    pub repo: String,
    #[serde(deserialize_with = "present")]
    pub value: Value,
    pub rev: u64,
    #[serde(default)]
    pub session: Option<String>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Value, D::Error> {
    Value::deserialize(d)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoOverrideClearBody {
    pub repo: String,
    pub rev: u64,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowTierBody {
    pub tier: String,
    #[serde(deserialize_with = "present")]
    pub value: Value,
    pub rev: u64,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowTierClearBody {
    pub tier: String,
    pub rev: u64,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoRoleBody {
    pub repo: String,
    pub role: String,
    #[serde(deserialize_with = "present")]
    pub value: Value,
    pub rev: u64,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoRoleClearBody {
    pub repo: String,
    pub role: String,
    pub rev: u64,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Debug)]
pub struct StaleRev;

impl std::fmt::Display for StaleRev {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "the workflow config changed since Settings loaded it, so nothing was saved; check the reloaded settings and try again",
        )
    }
}

impl std::error::Error for StaleRev {}

enum RepoEdit {
    Slot(Value),
    Reviewer(Value),
    Args(ReviewArgsBody),
}

fn repo_key(key: &str) -> Result<String> {
    if !slots::repo_key_ok(key) {
        bail!(
            "{key:?} is not a repository; name it owner/name for GitHub, or host/path for another host, and fix a saved key like it in the file"
        );
    }
    Ok(key.to_string())
}

fn tier_name_ok(name: &str) -> bool {
    slots::step_id_ok(name) && name.len() <= slots::ROLE_WORD_CAP
}

fn tier_key(name: &str) -> Result<String> {
    if let Some(p) = slots::word_problem("tier", "tier name", name) {
        bail!("{p}");
    }
    Ok(name.to_string())
}

fn role_name_ok(name: &str) -> bool {
    slots::step_id_ok(name)
        && name.len() <= slots::ROLE_WORD_CAP
        && !slots::MODEL_ROLES.iter().any(|r| r.eq_ignore_ascii_case(name))
}

fn role_key(name: &str) -> Result<String> {
    if let Some(p) = slots::word_problem("role", "role name", name) {
        bail!("{p}");
    }
    if slots::MODEL_ROLES.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        bail!("role {name:?} is a built-in model role; set it under models");
    }
    Ok(name.to_string())
}

fn parse_tier_bodies(label: &str, value: Value, allow_tier: bool) -> Result<(bool, Vec<ModelSettingBody>)> {
    let hint = if allow_tier {
        "give {mode: \"model\", provider?, model, effort?}, {mode: \"pool\", pool}, {tier}, or a non-empty list of model/pool entries"
    } else {
        "give {mode: \"model\", provider?, model, effort?}, {mode: \"pool\", pool}, or a non-empty list of them"
    };
    match value {
        Value::Array(items) => {
            let bodies: Vec<ModelSettingBody> =
                serde_json::from_value(Value::Array(items)).map_err(|e| anyhow::anyhow!("{label}: {hint}: {e}"))?;
            if bodies.is_empty() {
                bail!("{label}: list at least one model or pool");
            }
            Ok((false, bodies))
        }
        Value::Object(_) => {
            let body: ModelSettingBody =
                serde_json::from_value(value).map_err(|e| anyhow::anyhow!("{label}: {hint}: {e}"))?;
            Ok((true, vec![body]))
        }
        _ => bail!("{label}: {hint}"),
    }
}

enum RoleBindingEdit {
    Tier(String),
    Models(Value),
}

enum ParsedRoleBinding {
    Tier(String),
    Models(bool, Vec<ModelSettingBody>),
}

fn parse_role_binding(label: &str, value: Value) -> Result<ParsedRoleBinding> {
    if let Value::Object(ref o) = value
        && (o.contains_key("tier") || o.get("mode").and_then(Value::as_str).map(str::trim) == Some("tier"))
    {
        let extra = o.keys().any(|k| k != "tier" && k != "mode");
        let bad_mode = o.get("mode").is_some_and(|m| m.as_str().map(str::trim) != Some("tier"));
        if extra || bad_mode {
            bail!("{label}: a tier binding names the tier alone");
        }
        let Some(t) = o.get("tier").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) else {
            bail!("{label}: tier must be a non-empty tier name");
        };
        if let Some(p) = slots::word_problem(label, "tier name", t) {
            bail!("{p}");
        }
        return Ok(ParsedRoleBinding::Tier(t.to_string()));
    }
    let (single, bodies) = parse_tier_bodies(label, value, true)?;
    Ok(ParsedRoleBinding::Models(single, bodies))
}

fn target_label(entry: &Value, side: Option<&str>) -> String {
    if entry["spec"].is_object() {
        return slots::spec_label(&entry["spec"]);
    }
    if let Some(chain) = entry["chain"].as_array()
        && !chain.is_empty()
    {
        return chain.iter().map(|c| slots::spec_label(&c["spec"])).collect::<Vec<_>>().join(", ");
    }
    if side == Some(REVIEWER_ROLE) { "unset".to_string() } else { "provider default".to_string() }
}

fn spec_objects(value: &Value) -> Vec<Option<Map<String, Value>>> {
    let items: Vec<&Value> = match value {
        Value::Array(chain) => chain.iter().collect(),
        other => vec![other],
    };
    items.into_iter().filter_map(Value::as_object).filter(|s| s.contains_key("model")).cloned().map(Some).collect()
}

fn spec_pools(value: &Value) -> Vec<String> {
    let items: Vec<&Value> = match value {
        Value::Array(chain) => chain.iter().collect(),
        other => vec![other],
    };
    items.into_iter().filter_map(|s| s["pool"].as_str()).map(String::from).collect()
}

fn repo_role_schema_problems(
    raw: &Map<String, Value>,
    saved_key: &str,
    raw_roles: Option<&Value>,
) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let Some(roles_val) = raw_roles else {
        return (Vec::new(), BTreeMap::new());
    };
    let label = slots::repo_entry_label(slots::USER_CONFIG_FILE, saved_key);
    let tiers = slots::tier_names(raw);
    slots::bindings_keyed_problems(&label, roles_val, &tiers)
}

fn find_key_case<'a>(map: &'a Map<String, Value>, want: &str) -> Option<&'a str> {
    map.keys()
        .find(|k| k.as_str() == want)
        .or_else(|| map.keys().find(|k| k.eq_ignore_ascii_case(want)))
        .map(String::as_str)
}

fn tier_references(merged: &Map<String, Value>, tier: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let Some(repos) = merged.get(slots::USER_REPOS_KEY).and_then(Value::as_object) else { return refs };
    for (repo, entry) in repos {
        let Some(roles) = entry.get(slots::ROLES_KEY).and_then(Value::as_object) else { continue };
        for (role, binding) in roles {
            if binding.get("tier").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case(tier)) {
                refs.push(format!("{repo} role {role}"));
            }
        }
    }
    refs
}

fn entry_map<'a>(path: &Path, label: &str, v: &'a mut Value) -> Result<&'a mut Map<String, Value>> {
    match v {
        Value::Object(o) => Ok(o),
        _ => bail!("{}: {label} must be a JSON object; fix it in the file first", path.display()),
    }
}

fn set_in_entry(path: &Path, label: &str, slot: &str, edit: RepoEdit, entry: &mut Map<String, Value>) -> Result<bool> {
    match edit {
        RepoEdit::Slot(Value::String(skill)) if slot == "review" => {
            let same = saved_review_skill(entry.get("review")) == Some(skill.as_str());
            let args = entry.get("review").filter(|_| same).and_then(|r| r.get("args")).and_then(Value::as_str);
            let next = match args {
                Some(a) => json!({"skill": skill, "args": a}),
                None => json!(skill),
            };
            entry.insert("review".into(), next);
        }
        RepoEdit::Slot(value) => {
            entry.insert(slot.to_string(), value);
        }
        RepoEdit::Reviewer(value) => {
            let models = entry.entry("models").or_insert_with(|| json!({}));
            if !models.is_object() {
                *models = json!({});
            }
            entry_map(path, &format!("{label}.models"), models)?.insert(REVIEWER_ROLE.into(), value);
        }
        RepoEdit::Args(body) => {
            let Some(saved) = saved_review_skill(entry.get("review")).map(str::to_string) else {
                bail!("{label} sets no review skill; choose one under Review for this repository first");
            };
            if saved != body.skill {
                bail!(
                    "this repository's review skill is now {saved}, not {}; reload Settings and save the arguments again",
                    body.skill
                );
            }
            let next = match body.args {
                Some(a) => json!({"skill": saved, "args": a}),
                None => json!(saved),
            };
            if entry.get("review") == Some(&next) {
                return Ok(false);
            }
            entry.insert("review".into(), next);
        }
    }
    Ok(true)
}

fn clear_in_entry(path: &Path, label: &str, slot: &str, entry: &mut Map<String, Value>) -> Result<bool> {
    match slot {
        REVIEWER_SLOT => {
            let Some(models) = entry.get_mut("models") else { return Ok(false) };
            if !models.is_object() {
                entry.shift_remove("models");
                return Ok(true);
            }
            let models = entry_map(path, &format!("{label}.models"), models)?;
            let gone = models.shift_remove(REVIEWER_ROLE).is_some();
            if models.is_empty() {
                entry.shift_remove("models");
            }
            Ok(gone)
        }
        REVIEW_ARGS_SLOT => {
            let Some(review) = entry.get("review").and_then(Value::as_object) else { return Ok(false) };
            if !review.contains_key("args") {
                return Ok(false);
            }
            match review.get("skill").cloned() {
                Some(skill) => entry.insert("review".into(), skill),
                None => entry.shift_remove("review"),
            };
            Ok(true)
        }
        _ => Ok(entry.shift_remove(slot).is_some()),
    }
}

fn entry_problem_slot(problem: &str, label: &str) -> Option<&'static str> {
    let rest = problem.strip_prefix(label)?.strip_prefix('.')?;
    let at = |pat: &str| {
        rest.strip_prefix(pat).is_some_and(|t| t.chars().next().is_none_or(|c| matches!(c, ':' | '[' | '.' | ' ')))
    };
    if at(&format!("models.{REVIEWER_ROLE}")) || rest.strip_prefix("models").is_some_and(|t| t.starts_with(':')) {
        return Some(REVIEWER_SLOT);
    }
    if at("review.args") {
        return Some(REVIEW_ARGS_SLOT);
    }
    WORKFLOW_SLOTS.iter().copied().find(|slot| at(slot))
}

fn check_slot(slot: &str) -> Result<()> {
    if !WORKFLOW_SLOTS.contains(&slot) && !PSEUDO_SLOTS.contains(&slot) {
        bail!(
            "{slot:?} is not a workflow slot the board edits; name one of {}, {}",
            WORKFLOW_SLOTS.join(", "),
            PSEUDO_SLOTS.join(", ")
        );
    }
    Ok(())
}

fn reviewer_bodies(value: Value) -> Result<Vec<ModelSettingBody>> {
    serde_json::from_value(value).map_err(|e| {
        anyhow::anyhow!(
            "reviewer: give a list of {{mode: \"model\", provider, model, effort}} or {{mode: \"pool\", pool}} entries: {e}"
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewArgsBody {
    skill: String,
    args: Option<String>,
}

const REVIEW_ARGS_SHAPE: &str = "give {skill, args}: the review skill the arguments are for, and the arguments as a non-empty string, or null to clear them";

fn review_args_body(value: Value) -> Result<ReviewArgsBody> {
    if !value.as_object().is_some_and(|o| o.contains_key("args")) {
        bail!("{REVIEW_ARGS_SLOT}: {REVIEW_ARGS_SHAPE}");
    }
    let body: ReviewArgsBody =
        serde_json::from_value(value).map_err(|e| anyhow::anyhow!("{REVIEW_ARGS_SLOT}: {REVIEW_ARGS_SHAPE}: {e}"))?;
    if body.args.as_deref().is_some_and(|a| a.trim().is_empty()) {
        bail!("{REVIEW_ARGS_SLOT}: {REVIEW_ARGS_SHAPE}");
    }
    Ok(body)
}

fn saved_review_skill(review: Option<&Value>) -> Option<&str> {
    match review? {
        Value::String(s) => Some(s),
        Value::Object(o) => o.get("skill").and_then(Value::as_str),
        _ => None,
    }
}

fn review_with_args(path: &Path, review: Option<&Value>, args: Option<String>) -> Result<Value> {
    let Some(skill) = saved_review_skill(review) else {
        match review {
            None => bail!(
                "review uses the default skill; choose a review skill under Review and save it before you give it arguments"
            ),
            Some(Value::Null) => {
                bail!("review is off; choose a review skill under Review and save it before you give it arguments")
            }
            Some(_) => bail!("{}: review names no skill", path.display()),
        }
    };
    Ok(match args {
        Some(a) => json!({"skill": skill, "args": a}),
        None => json!(skill),
    })
}

fn args_line(review: &Value) -> String {
    let off = if review["skill"].is_null() { " (review off)" } else { "" };
    format!("args: {}{off}", review["args"].as_str().unwrap_or("none"))
}

fn quoted(line: &str) -> Vec<&str> {
    line.split('`').skip(1).step_by(2).collect()
}

pub fn review_skill_default() -> Option<String> {
    let bundle = crate::skills::Bundle::embedded();
    let text = std::str::from_utf8(bundle.raw(&format!("{REVIEW_SKILL}/SKILL.md"))?).ok()?;
    let line = text.lines().find(|l| l.contains("**built-in default** is"))?;
    let [provider, model, effort, ..] = quoted(line)[..] else { return None };
    let spec = json!({"provider": provider, "model": model, "effort": effort});
    Some(slots::spec_label(&spec))
}

fn slot_value_problems(folders: &Folders, slot: &str, value: &Value) -> Vec<String> {
    let resolver = Resolver::from_disk(slots::user_skills(folders), &[]);
    value_problems(&resolver, slots::USER_CONFIG_FILE, "", slot, value)
}

fn value_problems(resolver: &Resolver, label: &str, refs_at: &str, slot: &str, value: &Value) -> Vec<String> {
    let mut one = Map::new();
    one.insert(slot.to_string(), value.clone());
    let mut problems = slots::validate_slots(&one, label);
    if slot == "delivery"
        && value.get("mode").and_then(Value::as_str) == Some("tag-deploy")
        && value.get("skill").and_then(Value::as_str).is_none_or(str::is_empty)
    {
        problems.push(format!("{label}.delivery: tag-deploy needs a deploy skill"));
    }
    if !problems.is_empty() {
        return vec![format!("workflow config invalid: {}", problems.join("; "))];
    }
    crate::setup::skill_refs(&one)
        .into_iter()
        .filter_map(|(at, reference)| {
            let at = format!("{refs_at}{at}");
            let hit = resolver.resolve(&reference);
            match hit["status"].as_str() {
                Some("missing") => Some(format!("{at}: skill {reference} is not installed")),
                Some("ambiguous") => {
                    let others: Vec<&str> =
                        hit["others"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    Some(format!(
                        "{at}: {reference} matches {} and {}; choose one full name",
                        hit["name"].as_str().unwrap_or_default(),
                        others.join(", ")
                    ))
                }
                _ => None,
            }
        })
        .collect()
}

fn skill_list(skills: &[Skill]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<&Skill> = skills.iter().filter(|s| seen.insert(s.name.clone())).collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
    out.into_iter().map(|s| json!({"name": s.name, "where": s.at, "inline": s.inline})).collect()
}

fn effective(r: &Resolved) -> Value {
    json!({"review": r.review, "passes": r.passes, "credentials": r.credentials, "delivery": r.delivery})
}

fn slot_entry(raw: &Map<String, Value>, eff: &Value, slot: &str) -> Value {
    let mut entry = json!({
        "set": raw.contains_key(slot),
        "value": raw.get(slot).cloned().unwrap_or(Value::Null),
        "effective": eff[slot],
        "line": slots::slot_line(eff, slot).join("; "),
    });
    if slot == "delivery" {
        let steps = raw
            .get("delivery")
            .and_then(Value::as_object)
            .is_some_and(|d| d.contains_key("steps") || d.contains_key("closeAfter"));
        entry["form"] = json!(if steps { "steps" } else { "mode" });
    }
    entry
}

fn names_at(problem: &str, pat: &str) -> bool {
    problem
        .match_indices(pat)
        .any(|(i, _)| problem[i + pat.len()..].chars().next().is_none_or(|c| matches!(c, ':' | '[' | '.' | ' ')))
}

fn problem_slot(problem: &str) -> Option<&'static str> {
    if problem.contains("AGENTS.md Credential renewal") {
        return Some("credentials");
    }
    if names_at(problem, &format!(".models.{REVIEWER_SLOT}")) {
        return Some(REVIEWER_SLOT);
    }
    WORKFLOW_SLOTS
        .iter()
        .copied()
        .find(|slot| [format!(".{slot}"), format!("AGENTS.md {slot}")].iter().any(|pat| names_at(problem, pat)))
}

fn reviewer_source(r: &Resolved) -> &str {
    r.models.iter().find(|m| m.role == REVIEWER_ROLE).map_or("default", |m| m.source.as_str())
}

fn layer_of(source: &str) -> Option<&'static str> {
    if source == slots::USER_REPO_SOURCE {
        Some("user")
    } else if REPO_SOURCES.contains(&source) {
        Some("repo")
    } else {
        None
    }
}

fn user_repo_value(r: &Resolved, slot: &str) -> Value {
    let Some(entry) = &r.user_repo_entry else {
        return Value::Null;
    };
    match slot {
        REVIEWER_SLOT => entry.get("models").and_then(|m| m.get(REVIEWER_ROLE)),
        REVIEW_ARGS_SLOT => entry.get("review").and_then(|r| r.get("args")),
        _ => entry.get(slot),
    }
    .cloned()
    .unwrap_or(Value::Null)
}

fn override_entry(r: &Resolved, slot: &str, source: &str, line: String) -> Option<Value> {
    let layer = layer_of(source)?;
    let mut e = json!({"slot": slot, "source": source, "layer": layer, "line": line});
    if layer == "user" {
        e["key"] = json!(r.user_repo);
        e["value"] = user_repo_value(r, slot);
    }
    Some(e)
}

fn raw_repos_problems(raw: &Map<String, Value>) -> Vec<String> {
    let Some(repos) = raw.get(slots::USER_REPOS_KEY).and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut only = Map::new();
    only.insert(slots::USER_REPOS_KEY.into(), Value::Object(repos.clone()));
    if let Some(tiers) = raw.get(slots::TIERS_KEY) {
        only.insert(slots::TIERS_KEY.into(), tiers.clone());
    }
    slots::validate_config(&only, slots::USER_CONFIG_FILE)
}

fn user_repos(raw: &Map<String, Value>, problems: &[String]) -> Vec<Value> {
    let Some(repos) = raw.get(slots::USER_REPOS_KEY).and_then(Value::as_object) else {
        return Vec::new();
    };
    repos
        .iter()
        .map(|(key, value)| {
            let label = slots::repo_entry_label(slots::USER_CONFIG_FILE, key);
            let errors: Vec<Value> = problems
                .iter()
                .filter(|p| p.strip_prefix(&label).is_some_and(|t| t.is_empty() || t.starts_with([':', '.'])))
                .map(|p| json!({"slot": entry_problem_slot(p, &label), "error": p}))
                .collect();
            json!({"key": key, "value": value, "errors": errors, "editable": slots::repo_key_ok(key)})
        })
        .collect()
}

fn raw_tiers_problems(raw: &Map<String, Value>) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let Some(tiers) = raw.get(slots::TIERS_KEY) else {
        return (Vec::new(), BTreeMap::new());
    };
    slots::tiers_keyed_problems(slots::USER_CONFIG_FILE, tiers)
}

fn eval_tier_entry(
    name: &str,
    value: &Value,
    source: &str,
    caps: &Caps,
    pool_base: &crate::wf_slots::PoolBases,
    cfg: &crate::config::Config,
    report_problems: bool,
) -> (Value, Vec<String>) {
    let slot = ModelSlot::from_value(format!("tier.{name}"), value, source.to_string());
    let mut eff = slots::model_entry(&slot, caps);
    let mut probs = Vec::new();
    if eff["chain"].is_array() {
        slots::require_caps(&mut eff, caps);
        slots::choose_reviewer(&mut eff, &Caller::default(), caps, &|pool, _| {
            crate::wf_slots::launch_look(pool_base, pool)
        });
        if report_problems {
            if let Some(chain) = eff["chain"].as_array() {
                probs.extend(slots::chain_problems(&format!("tier {name}"), chain));
                for (i, c) in chain.iter().enumerate() {
                    if let Some(pool) = c["spec"]["pool"].as_str()
                        && !cfg.pools.contains_key(pool)
                    {
                        let msg = format!("tier {name}[{i}]: pool {pool} is not in inspan's config");
                        let tail = format!("pool {pool} is not in inspan's config");
                        if !probs.iter().any(|seen| seen.contains(&tail)) {
                            probs.push(msg);
                        }
                    }
                }
            }
            if eff["chosen"].is_null()
                && let Some(p) = eff["problem"].as_str()
            {
                probs.push(format!("tier {name}: {p}"));
            }
        }
    } else {
        if eff["problem"].is_null()
            && let Some(pool) = eff["spec"]["pool"].as_str()
        {
            match crate::wf_slots::launch_look(pool_base, pool) {
                PoolLook::Missing => eff["problem"] = json!(format!("pool {pool} is not in inspan's config")),
                PoolLook::Unrunnable(why) => eff["problem"] = json!(why),
                PoolLook::Ready { .. } | PoolLook::Unchecked | PoolLook::Inconclusive => {}
            }
        }
        if report_problems && let Some(p) = eff["problem"].as_str() {
            probs.push(format!("tier {name}: {p}"));
        }
    }
    (eff, probs)
}

fn repo_catalog_problems(r: &Resolved) -> Vec<String> {
    r.repo_problems
        .iter()
        .filter(|p| names_at(p, &format!(".{}", slots::ROLES_KEY)) || slots::names_repo_config(p))
        .cloned()
        .collect()
}

fn unused_binding_warning(r: &Resolved, saved_key: &str, role_key: &str) -> String {
    let needle = format!(".{}.{role_key}:", slots::ROLES_KEY);
    if let Some(existing) = r.role_warnings.iter().find(|w| w.contains(&needle)) {
        return existing.clone();
    }
    let user_repo_label = slots::repo_entry_label(slots::USER_CONFIG_FILE, saved_key);
    let repo_label = r
        .repo_config
        .as_deref()
        .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
        .unwrap_or(REPO_CONFIG_FILE);
    format!(
        "{user_repo_label}.{}.{role_key}: {repo_label} declares no role {}, so this binding is unused",
        slots::ROLES_KEY,
        slots::py_str(role_key)
    )
}

fn ticket_repo(issue: &str) -> Option<String> {
    let i = crate::board::parse_issue_only(issue)?;
    let key = match (i.tracker, i.host.as_deref()) {
        (crate::board::Tracker::Github, _) => i.scope,
        (crate::board::Tracker::Gitlab, Some(host)) => format!("{host}/{}", i.scope),
        _ => return None,
    };
    slots::repo_key_ok(&key).then_some(key)
}

#[derive(Clone)]
struct ProjectRepo {
    key: String,
    title: String,
    root: String,
}

fn slot_entries(r: &Resolved) -> Vec<Value> {
    let mut out = Vec::new();
    let eff = effective(r);
    for slot in WORKFLOW_SLOTS {
        let source = eff[*slot]["source"].as_str().unwrap_or_default();
        out.extend(override_entry(r, slot, source, slots::slot_line(&eff, slot).join("; ")));
        if *slot == "review" {
            out.extend(override_entry(r, REVIEW_ARGS_SLOT, source, args_line(&eff["review"])));
        }
    }
    out
}

fn repo_entries(r: &Resolved) -> Vec<Value> {
    let mut out = Vec::new();
    for p in &r.repo_problems {
        let slot = problem_slot(p);
        if let Some(file) = slots::REPO_CONFIG_FILES.iter().find(|f| p.contains(*f)) {
            out.push(json!({"slot": slot, "source": file, "layer": "repo", "error": p}));
        } else if let Some(slot) = slot {
            out.push(json!({"slot": slot, "source": "AGENTS.md", "layer": "repo", "error": p}));
        }
    }
    let top = slot_entries(r);
    let shadowed = r
        .beneath
        .as_deref()
        .map(slot_entries)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e["layer"] == "repo" && top.iter().any(|t| t["slot"] == e["slot"] && t["layer"] == "user"));
    out.extend(shadowed.map(|mut e| {
        e["shadowed"] = json!(true);
        e
    }));
    out.extend(top);
    out
}

impl Wf {
    async fn write_delivery(&self, value: Option<Value>) -> Result<()> {
        let projects = self.projects().await.map_err(|e| {
            anyhow::anyhow!(
                "not saved: T3 could not list projects to check which ones take their deploy skill from the user config: {}",
                self.t3.redact(e.to_string())
            )
        })?;
        let roots: Vec<(String, std::path::PathBuf)> = projects
            .iter()
            .filter_map(|p| {
                let root = p["workspaceRoot"].as_str().filter(|s| !s.is_empty())?;
                let title = p["title"].as_str().or(p["id"].as_str()).unwrap_or_default();
                Some((title.to_string(), std::path::PathBuf::from(root)))
            })
            .collect();
        {
            let _g = self.config_lock.lock().await;
            let wrote = off_worker(|| {
                self.edit_workflow_config_locked(|_, merged| {
                let before = merged.clone();
                match &value {
                    Some(v) => {
                        merged.insert("delivery".into(), v.clone());
                    }
                    None if merged.shift_remove("delivery").is_none() => return Ok(false),
                    None => {}
                }
                let broken: Vec<&str> = roots
                    .iter()
                    .filter(|(_, root)| {
                        !slots::repo_delivery_lacks_skill(root, before.get("delivery"), &before)
                            && slots::repo_delivery_lacks_skill(root, merged.get("delivery"), merged)
                    })
                    .map(|(title, _)| title.as_str())
                    .collect();
                if !broken.is_empty() {
                    bail!(
                        "workflow config invalid: {} set delivery to tag-deploy and take the deploy skill from the user config, so this change would leave them with no deploy skill; give them a Deploy skill of their own first",
                        broken.join(", ")
                    );
                }
                Ok(true)
            })
            })?;
            if !wrote {
                return Ok(());
            }
        }
        self.refresh_skills();
        self.changed();
        Ok(())
    }

    pub async fn workflow_view(&self) -> Result<Value> {
        crate::pools::with_caps_memo(self.workflow_view_inner()).await
    }

    async fn tiers_view(&self, raw: &Map<String, Value>, user_active: bool) -> (Vec<Value>, Vec<String>) {
        let (top_problems, by_tier) = raw_tiers_problems(raw);
        let saved_map = raw.get(slots::TIERS_KEY).and_then(Value::as_object);

        let mut ordered: Vec<(String, Option<Value>)> = Vec::new();
        for (bname, _, _) in slots::BUILTIN_TIERS {
            let matches: Vec<(String, Value)> = saved_map
                .into_iter()
                .flat_map(|m| m.iter())
                .filter(|(k, _)| k.eq_ignore_ascii_case(bname))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if matches.is_empty() {
                ordered.push(((*bname).to_string(), None));
            } else {
                for (k, v) in matches {
                    ordered.push((k, Some(v)));
                }
            }
        }
        let mut custom: Vec<(String, Value)> = saved_map
            .into_iter()
            .flat_map(|m| m.iter())
            .filter(|(k, _)| slots::builtin_tier(k).is_none())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        custom.sort_by(|(a, _), (b, _)| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()).then_with(|| a.cmp(b)));
        for (k, v) in custom {
            ordered.push((k, Some(v)));
        }

        let mut specs: Vec<(Option<Map<String, Value>>, bool)> = Vec::new();
        let mut pool_names: BTreeSet<String> = BTreeSet::new();
        for (name, val) in &ordered {
            let uses_saved = match val {
                Some(v) if !by_tier.contains_key(name) => {
                    specs.extend(spec_objects(v).into_iter().map(|s| (s, false)));
                    pool_names.extend(spec_pools(v));
                    user_active
                }
                _ => false,
            };
            if !uses_saved && let Some(def) = slots::builtin_tier(name) {
                specs.extend(spec_objects(&def).into_iter().map(|s| (s, true)));
            }
        }
        let caps = self.caps_for_specs_with(&specs).await;
        let pool_base = self.pool_bases(&pool_names).await;
        let cfg = self.config();

        let mut out = Vec::with_capacity(ordered.len());
        for (name, val) in ordered {
            let builtin = slots::builtin_tier(&name);
            let default_line = builtin.as_ref().map(slots::spec_label);
            let editable = tier_name_ok(&name);
            match val {
                Some(v) => {
                    let schema_probs = by_tier.get(&name).cloned().unwrap_or_default();
                    let (source, eff, target, line, probs) = if user_active && schema_probs.is_empty() {
                        let (eff, live_probs) =
                            eval_tier_entry(&name, &v, slots::USER_TIER_SOURCE, &caps, &pool_base, &cfg, true);
                        let target = target_label(&eff, None);
                        let line = slots::model_text(&eff);
                        (slots::USER_TIER_SOURCE, eff, target, line, live_probs)
                    } else {
                        let probs = if schema_probs.is_empty() {
                            eval_tier_entry(&name, &v, slots::USER_TIER_SOURCE, &caps, &pool_base, &cfg, true).1
                        } else {
                            schema_probs
                        };
                        match &builtin {
                            Some(def) => {
                                let (eff, _) = eval_tier_entry(
                                    &name,
                                    def,
                                    slots::BUILTIN_TIER_SOURCE,
                                    &caps,
                                    &pool_base,
                                    &cfg,
                                    false,
                                );
                                let target = target_label(&eff, None);
                                let line = slots::model_text(&eff);
                                (slots::BUILTIN_TIER_SOURCE, eff, target, line, probs)
                            }
                            None => ("inactive", Value::Null, String::new(), String::new(), probs),
                        }
                    };
                    out.push(json!({
                        "name": name,
                        "builtin": builtin.is_some(),
                        "set": true,
                        "editable": editable,
                        "value": v,
                        "default": builtin.unwrap_or(Value::Null),
                        "defaultLine": default_line,
                        "source": source,
                        "effective": eff,
                        "target": target,
                        "line": line,
                        "problems": probs,
                    }));
                }
                None => {
                    let def = builtin.unwrap_or(Value::Null);
                    let (eff, _) =
                        eval_tier_entry(&name, &def, slots::BUILTIN_TIER_SOURCE, &caps, &pool_base, &cfg, false);
                    let target = target_label(&eff, None);
                    let line = slots::model_text(&eff);
                    out.push(json!({
                        "name": name,
                        "builtin": true,
                        "set": false,
                        "editable": true,
                        "value": Value::Null,
                        "default": def,
                        "defaultLine": default_line,
                        "source": slots::BUILTIN_TIER_SOURCE,
                        "effective": eff,
                        "target": target,
                        "line": line,
                        "problems": [],
                    }));
                }
            }
        }
        (out, top_problems)
    }

    #[allow(clippy::too_many_arguments)]
    async fn project_roles_entry(
        &self,
        pid: &str,
        title: &str,
        origin_key: Option<&str>,
        saved_key: Option<&str>,
        saved_entry: Option<&Map<String, Value>>,
        r: &Resolved,
        raw: &Map<String, Value>,
    ) -> Option<Value> {
        let raw_roles_val = saved_entry.and_then(|e| e.get(slots::ROLES_KEY));
        let catalog_probs = repo_catalog_problems(r);
        if r.roles.is_empty() && catalog_probs.is_empty() && raw_roles_val.is_none() {
            return None;
        }
        let raw_roles_map = raw_roles_val.and_then(Value::as_object);
        let (mut repo_level_probs, schema_by_role) = match saved_key {
            Some(k) => repo_role_schema_problems(raw, k, raw_roles_val),
            None => (Vec::new(), BTreeMap::new()),
        };
        repo_level_probs.extend(catalog_probs);

        let caps = self.caps_for_specs_with(&r.role_checked_specs(None)).await;
        let cfg = self.config();
        let tagger = Tagger::new(&cfg);
        let look = self.role_looks(r, None).await;
        let mut eff = r.all_listing(&caps, None, Some(&look), &tagger);
        let unchosen = eff["models"].clone();
        self.choose_reviewers(&Caller::default(), &mut eff, &caps, crate::wf_slots::LAUNCH_ROLES).await;
        let entries = self.role_needs(&Caller::default(), &eff, &unchosen, &caps).await;
        slots::refresh_roles_with(&mut eff, &entries);
        slots::profile_needs(&mut eff, &tagger);
        let findings = crate::doctor::role_findings(&eff, Some(&cfg));

        let mut matched_saved: HashSet<String> = HashSet::new();
        let mut role_rows = Vec::new();
        for rv in eff["roles"].as_array().into_iter().flatten() {
            let name = rv["role"].as_str().unwrap_or_default();
            let saved_k = raw_roles_map.and_then(|m| find_key_case(m, name));
            let binding = match saved_k {
                Some(k) => {
                    matched_saved.insert(k.to_string());
                    raw_roles_map.and_then(|m| m.get(k)).cloned().unwrap_or(Value::Null)
                }
                None => rv["binding"].clone(),
            };
            let mut probs: Vec<String> = saved_k.and_then(|k| schema_by_role.get(k)).cloned().unwrap_or_default();
            let mut warns = Vec::new();
            let mut info: Vec<String> =
                rv["info"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
            if let Some(f) = findings.get(name) {
                for p in &f.problems {
                    if !probs.contains(p) {
                        probs.push(p.clone());
                    }
                }
                warns = f.warnings.clone();
                if !f.info.is_empty() {
                    info = f.info.clone();
                }
            }
            role_rows.push(json!({
                "role": name,
                "description": rv["description"],
                "side": rv["side"],
                "needs": rv["needs"],
                "tier": rv["tier"],
                "seats": rv["seats"],
                "minFamilies": rv["minFamilies"],
                "set": saved_k.is_some(),
                "binding": binding,
                "source": rv["source"],
                "via": rv["via"],
                "target": target_label(rv, rv["side"].as_str()),
                "line": slots::role_line(rv),
                "effective": rv,
                "info": info,
                "problems": probs,
                "warnings": warns,
            }));
        }

        let catalog_read = !r.repo_problems.iter().any(|p| slots::names_repo_config(p));
        let mut unused_bindings = Vec::new();
        if let Some(map) = raw_roles_map {
            let repo_key_for_warn = saved_key.or(origin_key).unwrap_or_default();
            for (k, v) in map {
                if matched_saved.contains(k) {
                    continue;
                }
                let warning = catalog_read.then(|| unused_binding_warning(r, repo_key_for_warn, k));
                let probs = schema_by_role.get(k).cloned().unwrap_or_default();
                unused_bindings.push(json!({
                    "role": k,
                    "binding": v,
                    "editable": role_name_ok(k),
                    "unused": catalog_read,
                    "warning": warning,
                    "problems": probs,
                }));
            }
        }

        let key = saved_key.or(origin_key).map(String::from);
        let editable = key.as_deref().is_some_and(slots::repo_key_ok);
        let catalog = r.roles.first().and_then(|x| x["catalog"].as_str()).map(String::from).or_else(|| {
            r.repo_config.as_deref().and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str())).map(String::from)
        });

        Some(json!({
            "projectId": pid,
            "title": title,
            "repo": origin_key,
            "key": key,
            "editable": editable,
            "catalog": catalog,
            "roles": role_rows,
            "unusedBindings": unused_bindings,
            "problems": repo_level_probs,
        }))
    }

    async fn workflow_view_inner(&self) -> Result<Value> {
        let (projects, projects_err) = match self.projects().await {
            Ok(ps) => (ps, None),
            Err(e) => (Vec::new(), Some(self.t3.redact(e.to_string()))),
        };

        let (rev, folders, config_path, config_raw, raw, config_error, resolved, skills) = {
            let _g = self.config_lock.lock().await;
            let folders = self.base_folders()?;
            let f = folders.clone();
            let (config_path, config_raw, raw, config_error, resolved, skills) =
                tokio::task::spawn_blocking(move || {
                    let skills = slots::user_skills(&f);
                    let config_path = f.user_config();
                    let config_raw = slots::read_optional_bytes(&config_path);
                    let (raw, err) = match &config_raw {
                        Ok(Some(bytes)) => match slots::parse_user_config(&config_path, bytes) {
                            Ok(m) => (m, None),
                            Err(e) => (Map::new(), Some(e)),
                        },
                        Ok(None) => (Map::new(), None),
                        Err(e) => (Map::new(), Some(e.clone())),
                    };
                    let resolved =
                        Resolved::build_user_from_raw(config_path.clone(), config_raw.clone(), skills.clone());
                    (config_path, config_raw, raw, err, resolved, skills)
                })
                .await?;
            let rev = self.sync_workflow_rev_bytes_locked(config_raw.as_ref().ok().and_then(|o| o.as_deref()));
            (rev, folders, config_path, config_raw, raw, config_error, resolved, skills)
        };
        let eff = effective(&resolved);
        let mut slots_out = Map::new();
        for slot in WORKFLOW_SLOTS {
            slots_out.insert((*slot).to_string(), slot_entry(&raw, &eff, slot));
        }
        let saved = raw.get("models").and_then(|m| m.get(REVIEWER_ROLE));
        let (reviewer, line) = self.reviewer_view(&resolved).await;
        slots_out.insert(
            REVIEWER_SLOT.to_string(),
            json!({
                "set": saved.is_some(),
                "value": saved.cloned().unwrap_or(Value::Null),
                "effective": reviewer,
                "line": line,
                "skillDefault": review_skill_default(),
            }),
        );
        let saved = raw.get("review");
        let saved_args = saved.and_then(|r| r.get("args")).filter(|a| !a.is_null());
        slots_out.insert(
            REVIEW_ARGS_SLOT.to_string(),
            json!({
                "set": saved_args.is_some(),
                "value": saved_args.cloned().unwrap_or(Value::Null),
                "effective": {"args": eff["review"]["args"], "source": eff["review"]["source"]},
                "line": format!("{} [{}]", args_line(&eff["review"]), eff["review"]["source"].as_str().unwrap_or_default()),
                "skill": saved_review_skill(saved),
            }),
        );

        let user_active = config_error.is_none() && resolved.config_problems.is_empty();
        let (tiers_out, tiers_problems) = self.tiers_view(&raw, user_active).await;
        let raw_repo_problems = raw_repos_problems(&raw);
        let raw_repos_map = raw.get(slots::USER_REPOS_KEY).and_then(Value::as_object);

        let mut overrides = Vec::new();
        let mut roles_out = Vec::new();
        let mut resolved_project_repos = Vec::new();
        let mut seen_saved_repos: HashSet<String> = HashSet::new();
        for p in &projects {
            let Some(root) = p["workspaceRoot"].as_str().filter(|s| !s.is_empty()) else { continue };
            let pid = p["id"].as_str().unwrap_or_default().to_string();
            let title = p["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(&pid).to_string();
            let Ok((r, origin_key)) = self
                .resolve_project_slots_with_user_config(root, Some(&pid), config_path.clone(), config_raw.clone())
                .await
            else {
                continue;
            };
            if let Some(key) = origin_key.as_ref() {
                resolved_project_repos.push(ProjectRepo {
                    key: key.clone(),
                    title: title.clone(),
                    root: root.to_string(),
                });
            }
            let origin_key = origin_key.as_deref();
            let saved_pair = origin_key.and_then(|ok| {
                let m = raw_repos_map?;
                let k = find_key_case(m, ok)?;
                Some((k, m.get(k).and_then(Value::as_object)))
            });
            if let Some((k, _)) = saved_pair {
                seen_saved_repos.insert(k.to_string());
            }
            if let Some(role_group) = self
                .project_roles_entry(
                    &pid,
                    &title,
                    origin_key,
                    saved_pair.map(|(k, _)| k),
                    saved_pair.and_then(|(_, e)| e),
                    &r,
                    &raw,
                )
                .await
            {
                roles_out.push(role_group);
            }

            let mut entries = repo_entries(&r);
            let source = reviewer_source(&r).to_string();
            if layer_of(&source) == Some("user")
                && let Some(below) = r.beneath.as_deref()
                && layer_of(reviewer_source(below)) == Some("repo")
            {
                let (_, line) = self.reviewer_view(below).await;
                entries.extend(override_entry(below, REVIEWER_SLOT, reviewer_source(below), line).map(|mut e| {
                    e["shadowed"] = json!(true);
                    e
                }));
            }
            if layer_of(&source).is_some() {
                let (_, line) = self.reviewer_view(&r).await;
                entries.extend(override_entry(&r, REVIEWER_SLOT, &source, line));
            }
            if entries.is_empty() {
                continue;
            }
            let origins = HashMap::from([(pid.clone(), self.remotes.origin(root).await)]);
            let repo = self.project_repo(p, &pid, &origins);
            for mut e in entries {
                e["projectId"] = json!(pid);
                e["title"] = json!(title);
                e["repo"] = json!(repo);
                overrides.push(e);
            }
        }
        let repo_choices = self.repo_choices_from(resolved_project_repos);
        if let Some(repos_map) = raw_repos_map {
            for (k, v) in repos_map {
                if seen_saved_repos.contains(k) {
                    continue;
                }
                let Some(entry) = v.as_object() else { continue };
                let Some(raw_roles_val) = entry.get(slots::ROLES_KEY) else { continue };
                let raw_roles_map = raw_roles_val.as_object();
                let (repo_level_probs, schema_by_role) = repo_role_schema_problems(&raw, k, Some(raw_roles_val));
                let unused_bindings: Vec<Value> = raw_roles_map
                    .into_iter()
                    .flat_map(|m| m.iter())
                    .map(|(rk, rv)| {
                        json!({
                            "role": rk,
                            "binding": rv,
                            "editable": role_name_ok(rk),
                            "unused": false,
                            "warning": Value::Null,
                            "problems": schema_by_role.get(rk).cloned().unwrap_or_default(),
                        })
                    })
                    .collect();
                roles_out.push(json!({
                    "projectId": Value::Null,
                    "title": Value::Null,
                    "repo": k,
                    "key": k,
                    "editable": slots::repo_key_ok(k),
                    "catalog": Value::Null,
                    "roles": [],
                    "unusedBindings": unused_bindings,
                    "problems": repo_level_probs,
                }));
            }
        }
        roles_out.sort_by_key(|g| {
            (
                g["title"].as_str().or(g["key"].as_str()).unwrap_or_default().to_lowercase(),
                g["key"].as_str().unwrap_or_default().to_lowercase(),
                g["key"].as_str().unwrap_or_default().to_string(),
                g["projectId"].as_str().unwrap_or_default().to_string(),
            )
        });

        overrides.sort_by_key(|e| {
            (
                e["title"].as_str().unwrap_or_default().to_lowercase(),
                e["projectId"].as_str().unwrap_or_default().to_string(),
                e["slot"].as_str().and_then(|s| VIEW_ORDER.iter().position(|x| *x == s)).unwrap_or(usize::MAX),
            )
        });
        let (shadowed, overrides): (Vec<Value>, Vec<Value>) =
            overrides.into_iter().partition(|e| e["shadowed"] == true);

        Ok(json!({
            "configPath": folders.config.to_string_lossy(),
            "configError": config_error,
            "configProblems": resolved.config_problems,
            "slots": slots_out,
            "tiers": tiers_out,
            "tiersProblems": tiers_problems,
            "roles": roles_out,
            "skills": skill_list(&skills),
            "repoOverrides": overrides,
            "shadowedOverrides": shadowed,
            "userRepos": user_repos(&raw, &raw_repo_problems),
            "repoChoices": repo_choices,
            "projectsError": projects_err,
            "modelsRev": rev,
            "modelsSession": self.models_session,
        }))
    }

    async fn project_repos(&self, projects: &[Value]) -> Vec<ProjectRepo> {
        let mut out = Vec::new();
        for p in projects {
            let Some(root) = p["workspaceRoot"].as_str().filter(|s| !s.is_empty()) else { continue };
            let r = root.to_string();
            let Ok(Some(key)) = tokio::task::spawn_blocking(move || slots::origin_repo(Path::new(&r))).await else {
                continue;
            };
            let id = p["id"].as_str().unwrap_or_default();
            let title = p["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id).to_string();
            out.push(ProjectRepo { key, title, root: root.to_string() });
        }
        out
    }

    fn ticket_repos(&self) -> Vec<String> {
        let links = self.store.links_all().unwrap_or_default();
        links
            .iter()
            .filter(|l| l.role == "ticket")
            .filter_map(|l| l.identity.issue.as_deref().and_then(ticket_repo))
            .collect()
    }

    fn repo_choices_from(&self, project_repos: Vec<ProjectRepo>) -> Vec<Value> {
        let mut out: Vec<Value> = Vec::new();
        let mut seen = HashSet::new();
        for p in project_repos {
            if seen.insert(p.key.to_lowercase()) {
                out.push(json!({"key": p.key, "title": p.title, "kind": "project"}));
            }
        }
        for key in self.ticket_repos() {
            if seen.insert(key.to_lowercase()) {
                out.push(json!({"key": key, "title": Value::Null, "kind": "ticket"}));
            }
        }
        out.sort_by_key(|c| c["key"].as_str().unwrap_or_default().to_lowercase());
        out
    }

    async fn repo_project_root(&self, key: &str) -> Option<String> {
        let projects = self.projects().await.unwrap_or_default();
        self.project_repos(&projects).await.into_iter().find(|p| p.key.eq_ignore_ascii_case(key)).map(|p| p.root)
    }

    async fn repo_resolver(&self, key: &str) -> Result<Resolver> {
        let folders = self.base_folders()?;
        let root = self.repo_project_root(key).await;
        Ok(tokio::task::spawn_blocking(move || match root {
            Some(root) => {
                let root = Path::new(&root);
                let enabled = slots::Enabled::load(&folders.claude, root);
                Resolver::new(&slots::search_roots(&folders, root, &enabled), &[])
            }
            None => Resolver::from_disk(slots::user_skills(&folders), &[]),
        })
        .await?)
    }

    async fn edit_repo_override(
        &self,
        slot: &str,
        repo: &str,
        rev: (u64, Option<&str>),
        edit: impl FnOnce(&Path, &str, &mut Map<String, Value>) -> Result<bool>,
    ) -> Result<()> {
        self.check_rev(rev)?;
        let roots: Vec<std::path::PathBuf> = match slot {
            "delivery" => {
                let projects = match self.projects().await {
                    Ok(ps) => ps,
                    Err(e) => {
                        self.check_rev(rev)?;
                        bail!(
                            "not saved: T3 could not list projects to check which ones take their deploy skill from this override: {}",
                            self.t3.redact(e.to_string())
                        );
                    }
                };
                self.project_repos(&projects)
                    .await
                    .into_iter()
                    .filter(|p| p.key.eq_ignore_ascii_case(repo))
                    .map(|p| std::path::PathBuf::from(p.root))
                    .collect()
            }
            _ => Vec::new(),
        };
        {
            let _g = self.config_lock.lock().await;
            off_worker(|| {
                self.repair_workflow_config_checked_locked(rev, |path, merged| {
                let before = (!roots.is_empty()).then(|| merged.clone());
                let repos = merged.entry(slots::USER_REPOS_KEY).or_insert_with(|| json!({}));
                let repos = entry_map(path, slots::USER_REPOS_KEY, repos)?;
                let key = repos
                    .keys()
                    .find(|k| *k == repo)
                    .or_else(|| repos.keys().find(|k| k.eq_ignore_ascii_case(repo)))
                    .cloned();
                let label = slots::repo_entry_label(slots::USER_CONFIG_FILE, key.as_deref().unwrap_or(repo));
                let mut entry = match key.as_ref().and_then(|k| repos.get_mut(k)) {
                    Some(v) => entry_map(path, &label, v)?.clone(),
                    None => Map::new(),
                };
                if !edit(path, &label, &mut entry)? {
                    return Ok(false);
                }
                let key = key.unwrap_or_else(|| repo.to_string());
                if entry.is_empty() {
                    repos.shift_remove(&key);
                } else {
                    repos.insert(key, Value::Object(entry));
                }
                if repos.is_empty() {
                    merged.shift_remove(slots::USER_REPOS_KEY);
                }
                if let Some(before) = &before
                    && roots.iter().any(|root| {
                        !slots::repo_delivery_lacks_skill(root, before.get("delivery"), before)
                            && slots::repo_delivery_lacks_skill(root, merged.get("delivery"), merged)
                    })
                {
                    bail!(
                        "workflow config invalid: {repo} delivers with tag-deploy and takes its deploy skill from this override, so this change would leave it with no deploy skill; give it a Deploy skill another way first"
                    );
                }
                Ok(true)
            })
            })?;
        }
        self.refresh_skills();
        self.changed();
        Ok(())
    }

    fn check_rev(&self, (rev, session): (u64, Option<&str>)) -> Result<()> {
        if self.models_rev.load(Ordering::Acquire) != rev || session.is_some_and(|s| s != self.models_session) {
            return Err(StaleRev.into());
        }
        Ok(())
    }

    pub async fn set_repo_override(&self, slot: &str, body: RepoOverrideBody) -> Result<Value> {
        check_slot(slot)?;
        let repo = repo_key(&body.repo)?;
        self.check_rev((body.rev, body.session.as_deref()))?;
        let checked: Result<RepoEdit> = async {
            Ok(match slot {
                REVIEWER_SLOT => RepoEdit::Reviewer(self.reviewer_value(reviewer_bodies(body.value)?).await?),
                REVIEW_ARGS_SLOT => RepoEdit::Args(review_args_body(body.value)?),
                _ => {
                    let resolver = self.repo_resolver(&repo).await?;
                    let label = slots::repo_entry_label(slots::USER_CONFIG_FILE, &repo);
                    let refs_at = format!("{}[{}].", slots::USER_REPOS_KEY, Value::String(repo.clone()));
                    let problems = value_problems(&resolver, &label, &refs_at, slot, &body.value);
                    if !problems.is_empty() {
                        bail!("{}", problems.join("; "));
                    }
                    RepoEdit::Slot(body.value)
                }
            })
        }
        .await;
        let edit = match checked {
            Ok(edit) => edit,
            Err(e) => {
                self.check_rev((body.rev, body.session.as_deref()))?;
                return Err(e);
            }
        };
        self.edit_repo_override(slot, &repo, (body.rev, body.session.as_deref()), |path, label, entry| {
            set_in_entry(path, label, slot, edit, entry)
        })
        .await?;
        self.workflow_view().await
    }

    pub async fn clear_repo_override(&self, slot: &str, body: RepoOverrideClearBody) -> Result<Value> {
        check_slot(slot)?;
        let repo = repo_key(&body.repo)?;
        self.edit_repo_override(slot, &repo, (body.rev, body.session.as_deref()), |path, label, entry| {
            clear_in_entry(path, label, slot, entry)
        })
        .await?;
        self.workflow_view().await
    }

    pub async fn set_workflow_tier(&self, body: WorkflowTierBody) -> Result<Value> {
        let tier = tier_key(&body.tier)?;
        let rev = (body.rev, body.session.as_deref());
        self.check_rev(rev)?;
        let label = format!("tier {tier}");
        let checked: Result<Value> = async {
            let (single, bodies) = parse_tier_bodies(&label, body.value, false)?;
            self.model_list_value(&label, single, false, bodies).await
        }
        .await;
        let value = match checked {
            Ok(v) => v,
            Err(e) => {
                self.check_rev(rev)?;
                return Err(e);
            }
        };
        {
            let _g = self.config_lock.lock().await;
            off_worker(|| {
                self.repair_workflow_config_checked_locked(rev, |path, merged| {
                    let tiers = merged.entry(slots::TIERS_KEY).or_insert_with(|| json!({}));
                    let tiers = entry_map(path, slots::TIERS_KEY, tiers)?;
                    let key = find_key_case(tiers, &tier).map(str::to_string).unwrap_or(tier);
                    tiers.insert(key, value);
                    Ok(true)
                })
            })?;
        }
        self.refresh_skills();
        self.changed();
        self.workflow_view().await
    }

    pub async fn clear_workflow_tier(&self, body: WorkflowTierClearBody) -> Result<Value> {
        let tier = tier_key(&body.tier)?;
        let rev = (body.rev, body.session.as_deref());
        self.check_rev(rev)?;
        let wrote = {
            let _g = self.config_lock.lock().await;
            off_worker(|| {
                self.repair_workflow_config_checked_locked(rev, |path, merged| {
                    let Some(tiers_val) = merged.get_mut(slots::TIERS_KEY) else { return Ok(false) };
                    let tiers = entry_map(path, slots::TIERS_KEY, tiers_val)?;
                    let Some(key) = find_key_case(tiers, &tier).map(str::to_string) else { return Ok(false) };
                    tiers.shift_remove(&key);
                    let still_exists =
                        tiers.keys().any(|k| k.eq_ignore_ascii_case(&key)) || slots::builtin_tier(&key).is_some();
                    if tiers.is_empty() {
                        merged.shift_remove(slots::TIERS_KEY);
                    }
                    if !still_exists {
                        let refs = tier_references(merged, &key);
                        if !refs.is_empty() {
                            let which = if refs.len() == 1 { "that role binding" } else { "those role bindings" };
                            bail!("tier {key:?} is still used by {}; change or clear {which} first", refs.join(", "));
                        }
                    }
                    Ok(true)
                })
            })?
        };
        if wrote {
            self.refresh_skills();
            self.changed();
        }
        self.workflow_view().await
    }

    pub async fn set_repo_role(&self, body: RepoRoleBody) -> Result<Value> {
        let repo = repo_key(&body.repo)?;
        let role = role_key(&body.role)?;
        let rev = (body.rev, body.session.as_deref());
        self.check_rev(rev)?;
        let label = format!("role {role}");
        let checked: Result<RoleBindingEdit> = async {
            match parse_role_binding(&label, body.value)? {
                ParsedRoleBinding::Tier(t) => Ok(RoleBindingEdit::Tier(t)),
                ParsedRoleBinding::Models(single, bodies) => {
                    Ok(RoleBindingEdit::Models(self.model_list_value(&label, single, false, bodies).await?))
                }
            }
        }
        .await;
        let edit = match checked {
            Ok(v) => v,
            Err(e) => {
                self.check_rev(rev)?;
                return Err(e);
            }
        };
        {
            let _g = self.config_lock.lock().await;
            off_worker(|| {
                self.repair_workflow_config_checked_locked(rev, |path, merged| {
                    let binding_val = match edit {
                        RoleBindingEdit::Models(v) => v,
                        RoleBindingEdit::Tier(want) => {
                            let known = slots::tier_names(merged);
                            let Some(matched) = known
                                .iter()
                                .find(|n| *n == &want)
                                .or_else(|| known.iter().find(|n| n.eq_ignore_ascii_case(&want)))
                            else {
                                bail!(
                                    "role {role}: {} names no tier; tiers are {}",
                                    slots::py_str(&want),
                                    known.join(", ")
                                );
                            };
                            json!({"tier": matched})
                        }
                    };
                    let repos = merged.entry(slots::USER_REPOS_KEY).or_insert_with(|| json!({}));
                    let repos = entry_map(path, slots::USER_REPOS_KEY, repos)?;
                    let rkey = find_key_case(repos, &repo).map(str::to_string);
                    let rlabel = slots::repo_entry_label(slots::USER_CONFIG_FILE, rkey.as_deref().unwrap_or(&repo));
                    let mut entry = match rkey.as_ref().and_then(|k| repos.get_mut(k)) {
                        Some(v) => entry_map(path, &rlabel, v)?.clone(),
                        None => Map::new(),
                    };
                    let roles_val = entry.entry(slots::ROLES_KEY).or_insert_with(|| json!({}));
                    let roles_map = entry_map(path, &format!("{rlabel}.{}", slots::ROLES_KEY), roles_val)?;
                    let role_k = find_key_case(roles_map, &role).map(str::to_string).unwrap_or(role);
                    roles_map.insert(role_k, binding_val);
                    let rkey = rkey.unwrap_or(repo);
                    repos.insert(rkey, Value::Object(entry));
                    Ok(true)
                })
            })?;
        }
        self.refresh_skills();
        self.changed();
        self.workflow_view().await
    }

    pub async fn clear_repo_role(&self, body: RepoRoleClearBody) -> Result<Value> {
        let repo = repo_key(&body.repo)?;
        let role = role_key(&body.role)?;
        let rev = (body.rev, body.session.as_deref());
        self.check_rev(rev)?;
        let wrote = {
            let _g = self.config_lock.lock().await;
            off_worker(|| {
                self.repair_workflow_config_checked_locked(rev, |path, merged| {
                    let Some(repos_val) = merged.get_mut(slots::USER_REPOS_KEY) else { return Ok(false) };
                    let repos = entry_map(path, slots::USER_REPOS_KEY, repos_val)?;
                    let Some(rkey) = find_key_case(repos, &repo).map(str::to_string) else { return Ok(false) };
                    let rlabel = slots::repo_entry_label(slots::USER_CONFIG_FILE, &rkey);
                    let mut entry = entry_map(path, &rlabel, repos.get_mut(&rkey).expect("matched key"))?.clone();
                    let Some(roles_val) = entry.get_mut(slots::ROLES_KEY) else { return Ok(false) };
                    let roles_map = entry_map(path, &format!("{rlabel}.{}", slots::ROLES_KEY), roles_val)?;
                    let Some(role_k) = find_key_case(roles_map, &role).map(str::to_string) else {
                        return Ok(false);
                    };
                    roles_map.shift_remove(&role_k);
                    if roles_map.is_empty() {
                        entry.shift_remove(slots::ROLES_KEY);
                    }
                    if entry.is_empty() {
                        repos.shift_remove(&rkey);
                    } else {
                        repos.insert(rkey, Value::Object(entry));
                    }
                    if repos.is_empty() {
                        merged.shift_remove(slots::USER_REPOS_KEY);
                    }
                    Ok(true)
                })
            })?
        };
        if wrote {
            self.refresh_skills();
            self.changed();
        }
        self.workflow_view().await
    }

    async fn reviewer_view(&self, r: &Resolved) -> (Value, String) {
        let caps = self.caps_for(r).await;
        let mut eff = json!({"models": r.models_json(&caps)});
        self.choose_reviewers(&Caller::default(), &mut eff, &caps, crate::wf_slots::REVIEW_LAUNCH_ROLES).await;
        let mut only = Map::new();
        only.insert(REVIEWER_ROLE.to_string(), eff["models"][REVIEWER_ROLE].take());
        let line = slots::slot_line(&json!({"models": only}), "models").join("; ");
        (only.shift_remove(REVIEWER_ROLE).unwrap_or(Value::Null), line)
    }

    async fn edit_review(&self, edit: impl FnOnce(&Path, Option<&Value>) -> Result<Option<Value>>) -> Result<()> {
        {
            let _g = self.config_lock.lock().await;
            self.edit_workflow_config_locked(|path, merged| {
                let Some(next) = edit(path, merged.get("review"))? else { return Ok(false) };
                merged.insert("review".into(), next);
                Ok(true)
            })?;
        }
        self.refresh_skills();
        self.changed();
        Ok(())
    }

    pub async fn set_workflow_slot(&self, slot: &str, value: Value) -> Result<Value> {
        check_slot(slot)?;
        if slot == REVIEWER_SLOT {
            self.set_reviewer_models(reviewer_bodies(value)?).await?;
            return self.workflow_view().await;
        }
        if slot == REVIEW_ARGS_SLOT {
            let body = review_args_body(value)?;
            self.edit_review(|path, review| {
                match saved_review_skill(review) {
                    Some(saved) if saved != body.skill => bail!(
                        "the review skill is now {saved}, not {}; reload Settings and save the arguments again",
                        body.skill
                    ),
                    Some(_) => {}
                    None => return review_with_args(path, review, None).map(Some),
                }
                match body.args {
                    Some(args) => review_with_args(path, review, Some(args)).map(Some),
                    None if review.and_then(|r| r.get("args")).is_some() => {
                        review_with_args(path, review, None).map(Some)
                    }
                    None => Ok(None),
                }
            })
            .await?;
            return self.workflow_view().await;
        }
        let folders = self.base_folders()?;
        let (s, v) = (slot.to_string(), value.clone());
        let problems = tokio::task::spawn_blocking(move || slot_value_problems(&folders, &s, &v)).await?;
        if !problems.is_empty() {
            bail!("{}", problems.join("; "));
        }
        if slot == "delivery" {
            self.write_delivery(Some(value)).await?;
            return self.workflow_view().await;
        }
        if slot == "review"
            && let Value::String(skill) = value
        {
            self.edit_review(|_, review| {
                let same = saved_review_skill(review) == Some(skill.as_str());
                let args = review.filter(|_| same).and_then(|r| r.get("args")).and_then(Value::as_str);
                Ok(Some(match args {
                    Some(a) => json!({"skill": skill, "args": a}),
                    None => json!(skill),
                }))
            })
            .await?;
            return self.workflow_view().await;
        }
        self.write_workflow_slot(slot, Some(value)).await?;
        self.workflow_view().await
    }

    pub async fn clear_workflow_slot(&self, slot: &str) -> Result<Value> {
        check_slot(slot)?;
        if slot == REVIEW_ARGS_SLOT {
            bail!(
                "{REVIEW_ARGS_SLOT}: clear the arguments with PUT {{skill, args: null}}, naming the review skill they are for"
            );
        }
        if slot == "delivery" {
            self.write_delivery(None).await?;
            return self.workflow_view().await;
        }
        let key = if slot == REVIEWER_SLOT { format!("models.{REVIEWER_ROLE}") } else { slot.to_string() };
        self.write_workflow_slot(&key, None).await?;
        self.workflow_view().await
    }
}

pub(crate) fn off_worker<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, json};

    use super::{
        ParsedRoleBinding, parse_role_binding, problem_slot, raw_tiers_problems, repo_role_schema_problems,
        review_skill_default, role_key, tier_key, tier_references,
    };

    #[test]
    fn problem_slot_names_the_slot_a_repo_problem_is_about() {
        assert_eq!(problem_slot(".t3-workflow.json.delivery: cannot mix"), Some("delivery"));
        assert_eq!(problem_slot("AGENTS.md passes[0]: 'x y' is not a skill name"), Some("passes"));
        assert_eq!(problem_slot("AGENTS.md review: bad"), Some("review"));
        assert_eq!(problem_slot("AGENTS.md Credential renewal: 'x' is not `match` -> `skill`"), Some("credentials"));
        assert_eq!(problem_slot(".t3-workflow.json.models.worker: bad"), None);
        assert_eq!(problem_slot(".t3-workflow.json.reviewers: bad"), None);
        assert_eq!(problem_slot(".inspan.json.models.reviewer[1]: a list entry needs model or pool"), Some("reviewer"));
        assert_eq!(problem_slot(".inspan.json.models.reviewers: bad"), None);
    }

    #[test]
    fn the_review_skill_default_comes_from_the_bundled_skill() {
        let line = review_skill_default().expect("review-loop states its built-in default");
        assert!(line.contains(" effort ") && line.contains(" on "), "{line}");
    }

    #[test]
    fn tier_and_role_keys_enforce_identifier_and_builtin_rules() {
        assert!(tier_key("senior").is_ok());
        assert!(tier_key("fast-2.0_beta").is_ok());
        assert!(tier_key("").is_err());
        assert!(tier_key("bad tier").is_err());
        assert!(tier_key("../x").is_err());
        assert!(role_key("security").is_ok());
        for builtin in ["ticket", "worker", "reviewer", "Worker"] {
            assert!(role_key(builtin).is_err(), "{builtin}");
        }
    }

    #[test]
    fn parse_role_binding_handles_tier_objects_and_rejects_mixed_keys() {
        assert!(
            matches!(parse_role_binding("role design", json!({"tier": "senior"})), Ok(ParsedRoleBinding::Tier(t)) if t == "senior")
        );
        assert!(matches!(
            parse_role_binding("role design", json!({"mode": "tier", "tier": "fast"})),
            Ok(ParsedRoleBinding::Tier(t)) if t == "fast"
        ));
        assert!(parse_role_binding("role design", json!({"tier": "senior", "pool": "opus"})).is_err());
        assert!(parse_role_binding("role design", json!({"mode": "model", "tier": "senior"})).is_err());
        assert!(parse_role_binding("role design", json!([{"tier": "senior"}])).is_err());
        assert!(parse_role_binding("role design", json!([])).is_err());
    }

    #[test]
    fn tier_and_role_problem_matchers_do_not_collide_on_dotted_prefixes() {
        let raw_tiers: Map<String, serde_json::Value> = serde_json::from_value(json!({
            "tiers": {
                "fast": {"model": "claude-haiku-5-5"},
                "fast.model": {"effort": "high"},
                "qa": {"model": ""},
                "qa.model": {"model": "claude-opus-5-5"}
            }
        }))
        .unwrap();
        let (top, by_tier) = raw_tiers_problems(&raw_tiers);
        assert!(top.is_empty(), "{top:?}");
        assert!(!by_tier.contains_key("fast"), "{by_tier:?}");
        assert_eq!(by_tier["fast.model"].len(), 1, "{by_tier:?}");
        assert_eq!(by_tier["qa"].len(), 1, "{by_tier:?}");
        assert!(!by_tier.contains_key("qa.model"), "{by_tier:?}");

        let raw_cfg: Map<String, serde_json::Value> = serde_json::from_value(json!({
            "repos": {
                "acme/widgets": {
                    "roles": {
                        "bad role": {"tier": "ghost"},
                        "design": {"model": ""},
                        "design.model": {"tier": "senior"}
                    }
                }
            }
        }))
        .unwrap();
        let roles_val = &raw_cfg["repos"]["acme/widgets"]["roles"];
        let (repo_level, by_role) = repo_role_schema_problems(&raw_cfg, "acme/widgets", Some(roles_val));
        assert!(repo_level.is_empty(), "{repo_level:?}");
        assert_eq!(by_role["bad role"].len(), 2, "{by_role:?}");
        assert_eq!(by_role["design"].len(), 1, "{by_role:?}");
        assert!(!by_role.contains_key("design.model"), "{by_role:?}");
    }

    #[test]
    fn tier_references_find_matching_role_bindings_ignoring_case() {
        let cfg: Map<String, serde_json::Value> = serde_json::from_value(json!({
            "repos": {
                "acme/widgets": {
                    "roles": {
                        "design": {"tier": "Custom"},
                        "triage": {"pool": "fast"}
                    }
                }
            }
        }))
        .unwrap();
        assert_eq!(tier_references(&cfg, "custom"), vec!["acme/widgets role design"]);
        assert!(tier_references(&cfg, "senior").is_empty());
    }
}
