use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::board::ModelSettingBody;
use crate::slots::{self, Caller, Folders, REPO_CONFIG_FILE, REVIEWER_ROLE, Resolved, Resolver, Skill};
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

fn user_repos(raw: &Map<String, Value>) -> Vec<Value> {
    let Some(repos) = raw.get(slots::USER_REPOS_KEY).and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut only = Map::new();
    only.insert(slots::USER_REPOS_KEY.into(), Value::Object(repos.clone()));
    if let Some(tiers) = raw.get(slots::TIERS_KEY) {
        only.insert(slots::TIERS_KEY.into(), tiers.clone());
    }
    let problems = slots::validate_config(&only, slots::USER_CONFIG_FILE);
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

fn ticket_repo(issue: &str) -> Option<String> {
    let i = crate::board::parse_issue_only(issue)?;
    let key = match (i.tracker, i.host.as_deref()) {
        (crate::board::Tracker::Github, _) => i.scope,
        (crate::board::Tracker::Gitlab, Some(host)) => format!("{host}/{}", i.scope),
        _ => return None,
    };
    slots::repo_key_ok(&key).then_some(key)
}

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
        let (projects, projects_err) = match self.projects().await {
            Ok(ps) => (ps, None),
            Err(e) => (Vec::new(), Some(self.t3.redact(e.to_string()))),
        };
        let (rev, folders, raw, config_error, resolved, skills) = {
            let _g = self.config_lock.lock().await;
            self.sync_workflow_rev_locked();
            let rev = self.models_rev.load(Ordering::Acquire);
            let folders = self.base_folders()?;
            let f = folders.clone();
            let (raw, config_error, resolved, skills) = tokio::task::spawn_blocking(move || {
                let skills = slots::user_skills(&f);
                let (raw, err) = match slots::load_user_config(&f.user_config()) {
                    Ok(m) => (m, None),
                    Err(e) => (Map::new(), Some(e)),
                };
                let resolved = Resolved::build_user_with(&f, skills.clone());
                (raw, err, resolved, skills)
            })
            .await?;
            (rev, folders, raw, config_error, resolved, skills)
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

        let mut overrides = Vec::new();
        for p in &projects {
            let Some(root) = p["workspaceRoot"].as_str().filter(|s| !s.is_empty()) else { continue };
            let pid = p["id"].as_str().unwrap_or_default().to_string();
            let title = p["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(&pid).to_string();
            let Ok(r) = self.resolve_project_slots(Some(root)).await else { continue };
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
            "skills": skill_list(&skills),
            "repoOverrides": overrides,
            "shadowedOverrides": shadowed,
            "userRepos": user_repos(&raw),
            "repoChoices": self.repo_choices(&projects).await,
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

    async fn repo_choices(&self, projects: &[Value]) -> Vec<Value> {
        let mut out: Vec<Value> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for p in self.project_repos(projects).await {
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
            self.sync_workflow_rev_locked();
            self.check_rev(rev)?;
            off_worker(|| {
                self.repair_workflow_config_locked(|path, merged| {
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

fn off_worker<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}

#[cfg(test)]
mod tests {
    use super::{problem_slot, review_skill_default};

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
}
