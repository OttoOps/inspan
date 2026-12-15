use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::capabilities::Tagger;
use crate::family::model_family;
use crate::harness::to_json;
use crate::pools::{
    Inputs, MoveOnLimit, NoMember, PoolConfig, PoolMember, Skipped, choose, current, debit_of, model_selection,
    pick_record,
};
use crate::slots;
use crate::wf::Wf;
use crate::wf_slots::Reported;

pub const MAX_SEATS: u64 = 16;
pub const UNPOOLED: &str = "";
const SPEC_KEYS: &[&str] = &["model", "effort", "provider"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PanelArgs {
    role: Option<String>,
    spec: Option<Value>,
    seats: u64,
    min_families: u64,
    #[serde(default)]
    avoid_families: Vec<String>,
    repo: Option<String>,
    profile: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Pool(String),
    Model { spec: Map<String, Value>, driver_only: bool },
}

impl Entry {
    fn source(&self) -> String {
        match self {
            Entry::Pool(name) => format!("pool {name}"),
            Entry::Model { spec, .. } => {
                let on = spec_str(spec, "provider").map(|p| format!(" on {p}")).unwrap_or_default();
                format!("model {}{on}", spec_str(spec, "model").unwrap_or_default())
            }
        }
    }
}

fn spec_str<'a>(spec: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    spec.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn entry_of(at: &str, v: &Value) -> Result<Entry> {
    match v {
        Value::String(name) if !name.trim().is_empty() => Ok(Entry::Pool(name.clone())),
        Value::Object(o) if o.contains_key("pool") => match (o.len(), o["pool"].as_str()) {
            (1, Some(name)) if !name.trim().is_empty() => Ok(Entry::Pool(name.to_string())),
            (1, _) => bail!("{at}.pool: must be a non-empty string"),
            _ => bail!("{at}: a pool sets the model and effort, so pool stands alone"),
        },
        Value::Object(o) => {
            if let Some(k) = o.keys().find(|k| !SPEC_KEYS.contains(&k.as_str())) {
                bail!("{at}: unknown key {k:?}; a model spec takes model, and optionally effort and provider");
            }
            if spec_str(o, "model").is_none() {
                bail!("{at}: a model spec needs model, a non-empty string");
            }
            let mut normalized = Map::with_capacity(o.len());
            for (k, _) in o {
                let Some(val) = spec_str(o, k) else {
                    bail!("{at}.{k}: must be a non-empty string");
                };
                normalized.insert(k.clone(), json!(val));
            }
            Ok(Entry::Model { spec: normalized, driver_only: false })
        }
        _ => bail!("{at}: must be a pool name, a model spec {{ model, effort?, provider? }} or {{ pool }}"),
    }
}

pub fn entries_of(spec: &Value) -> Result<Vec<Entry>> {
    match spec {
        Value::Array(list) if list.is_empty() => bail!("spec: list at least one pool or model"),
        Value::Array(list) => list.iter().enumerate().map(|(i, v)| entry_of(&format!("spec[{i}]"), v)).collect(),
        one => Ok(vec![entry_of("spec", one)?]),
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PanelSkip {
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub reason: String,
}

impl PanelSkip {
    fn line(&self) -> String {
        let what = match (&self.model, &self.instance_id) {
            (Some(m), Some(i)) => format!(" {m} on {i}"),
            (Some(m), None) => format!(" {m}"),
            (None, Some(i)) => format!(" {i}"),
            (None, None) => String::new(),
        };
        format!("{}{what}: {}", self.source, self.reason)
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Seat {
    pub seat: usize,
    pub source: String,
    pub pool: Option<String>,
    #[serde(rename = "pick")]
    pub seq: i64,
    pub instance_id: String,
    pub driver: String,
    pub model: String,
    pub family: Option<String>,
    pub effort: Option<String>,
    pub options: Value,
    pub reason: String,
    pub skipped: Vec<Skipped>,
    pub model_selection: Value,
}

struct Source {
    name: String,
    label: String,
    configured: bool,
    pool: PoolConfig,
    caps: Value,
    avoided: Vec<Skipped>,
}

struct Candidate {
    source: usize,
    label: String,
    model: String,
    family: Option<String>,
}

fn model_pool(spec: &Map<String, Value>, caps: &Value, driver_only: bool) -> PoolConfig {
    let model = spec_str(spec, "model").unwrap_or_default();
    let effort = spec_str(spec, "effort").map(String::from);
    let provider = spec_str(spec, "provider");
    let matched =
        if driver_only { slots::driver_providers(caps, provider) } else { slots::matching_providers(caps, provider) };
    let mut ids: Vec<String> = matched
        .into_iter()
        .filter(|p| p["models"].as_array().into_iter().flatten().any(|m| m["id"].as_str() == Some(model)))
        .filter_map(|p| p["providerInstanceId"].as_str().map(String::from))
        .collect();
    ids.dedup();
    ids.sort_by_key(|id| Some(id.as_str()) != provider);
    let members = ids
        .into_iter()
        .map(|instance_id| PoolMember {
            instance_id,
            weight: 1,
            reserve: None,
            cost: 1.0,
            model: Some(model.to_string()),
            effort: effort.clone(),
            capabilities: None,
        })
        .collect();
    PoolConfig {
        mixed: true,
        driver: None,
        model: None,
        effort: None,
        strategy: "priority".into(),
        move_on_limit: MoveOnLimit::default(),
        members,
    }
}

pub fn seat_order(families: &[Option<&str>], seats: usize, min_families: usize) -> Vec<usize> {
    let mut chosen = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for (i, f) in families.iter().enumerate() {
        if seen.len() >= min_families || chosen.len() >= seats {
            break;
        }
        if let Some(f) = f
            && seen.insert(*f)
        {
            chosen.insert(i);
        }
    }
    for i in 0..families.len() {
        if chosen.len() >= seats {
            break;
        }
        chosen.insert(i);
    }
    chosen.into_iter().collect()
}

fn avoided_reason(family: Option<&str>, avoid: &BTreeSet<String>) -> Option<String> {
    family.filter(|f| avoid.contains(*f)).map(|f| format!("runs a {f} model, a family the panel avoids"))
}

impl Wf {
    pub async fn pick_panel(&self, caller: Option<&str>, rep: &Reported, args: Value) -> Result<Value> {
        let args = if args.is_null() { json!({}) } else { args };
        let a: PanelArgs = serde_json::from_value(args).map_err(|e| anyhow!("wf.pickPanel: {e}"))?;
        self.panel(caller, rep, a).await.map_err(|e| match e.downcast::<NoMember>() {
            Ok(refusal) => NoMember(format!("wf.pickPanel: {refusal}")).into(),
            Err(e) if e.to_string().starts_with("wf.pickPanel") => e,
            Err(e) => anyhow!("wf.pickPanel: {e:#}"),
        })
    }

    async fn panel(&self, caller: Option<&str>, rep: &Reported, a: PanelArgs) -> Result<Value> {
        if !(1..=MAX_SEATS).contains(&a.seats) {
            bail!("seats: must be 1 to {MAX_SEATS}");
        }
        if a.min_families < 1 || a.min_families > a.seats {
            bail!("minFamilies: must be 1 to seats ({})", a.seats);
        }
        let (seats, min_families) = (a.seats as usize, a.min_families as usize);
        let avoid: BTreeSet<String> = slots::avoid_set(a.avoid_families.iter().cloned(), true).into_iter().collect();
        let (entries, from, warnings) = match (&a.role, &a.spec) {
            (Some(role), None) => self.role_entries(role, caller, rep, a.repo.as_deref(), a.profile.as_deref()).await?,
            (None, Some(spec)) => {
                if a.repo.is_some() || a.profile.is_some() {
                    bail!("repo and profile pick a role's slot; pass them with role, not spec");
                }
                (entries_of(spec)?, "spec".to_string(), Vec::new())
            }
            (Some(_), Some(_)) => bail!("pass role or spec, not both"),
            (None, None) => bail!("pass role (ticket, worker or reviewer) or spec"),
        };

        let mut skips = Vec::new();
        let mut sources = Vec::new();
        for entry in &entries {
            let label = entry.source();
            let skip = |model: Option<&str>, reason: String| PanelSkip {
                source: label.clone(),
                instance_id: None,
                model: model.map(String::from),
                reason,
            };
            let (name, configured, mut pool, caps) = match entry {
                Entry::Pool(name) => match self.pool_with_caps(name).await {
                    Ok((pool, caps)) => (name.clone(), true, pool, caps),
                    Err(e) => {
                        skips.push(skip(None, format!("{e:#}")));
                        continue;
                    }
                },
                Entry::Model { spec, driver_only } => {
                    let model = spec_str(spec, "model").unwrap_or_default();
                    if let Some(why) = avoided_reason(model_family(model), &avoid) {
                        skips.push(skip(Some(model), why));
                        continue;
                    }
                    let mut caps = match self.harness().capabilities(None).await {
                        Ok(c) => to_json(&c),
                        Err(e) => {
                            skips.push(skip(Some(model), format!("T3 did not answer ({e})")));
                            continue;
                        }
                    };
                    let provider = spec_str(spec, "provider");
                    if !*driver_only && let Some(why) = slots::disabled_named_instance(&caps, provider) {
                        skips.push(skip(Some(model), why));
                        continue;
                    }
                    if let Ok(found) = self.harness().capabilities(Some(model)).await {
                        let found = to_json(&found);
                        if !*driver_only && let Some(why) = slots::disabled_named_instance(&found, provider) {
                            skips.push(skip(Some(model), why));
                            continue;
                        }
                        slots::merge_caps(&mut caps, &found);
                    }
                    let pool = model_pool(spec, &caps, *driver_only);
                    if pool.members.is_empty() {
                        let why = if *driver_only {
                            slots::check_model_for_driver(spec, &caps)
                        } else {
                            slots::check_model(spec, &caps)
                        }
                        .unwrap_or_else(|| format!("T3 lists no instance with model {model}"));
                        skips.push(skip(Some(model), why));
                        continue;
                    }
                    (label.clone(), false, pool, caps)
                }
            };
            let mut avoided = Vec::new();
            let config = pool.clone();
            pool.members.retain(|m| {
                let why = avoided_reason(model_family(config.model_of(m)), &avoid);
                if let Some(reason) = &why {
                    avoided.push(Skipped { instance_id: m.instance_id.clone(), reason: reason.clone() });
                    skips.push(PanelSkip {
                        source: label.clone(),
                        instance_id: Some(m.instance_id.clone()),
                        model: Some(config.model_of(m).to_string()),
                        reason: reason.clone(),
                    });
                }
                why.is_none()
            });
            sources.push(Source { name, label, configured, pool, caps, avoided });
        }

        let running = if sources.iter().any(|p| p.pool.strategy != "priority" && !p.pool.members.is_empty()) {
            self.running_by_instance().await?
        } else {
            BTreeMap::new()
        };
        let ids: Vec<String> = sources
            .iter()
            .flat_map(|p| p.pool.members.iter().map(|m| m.instance_id.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let readings = self.readings_of(&ids).await;

        let guard = self.pool_lock.lock().await;
        let limits = self.store.limits()?;
        let now = self.clock.now();
        self.note_unread(&ids, &readings, now);
        let usage = current(readings.usage, now);
        let config = self.config();
        let tagger = Tagger::new(&config);
        let mut credits: Vec<BTreeMap<String, i64>> = Vec::new();
        for p in &sources {
            credits.push(if p.configured { self.store.pool_credits(&p.name)? } else { BTreeMap::new() });
        }
        let pick_in = |p: &Source, pool: &PoolConfig, credits: &BTreeMap<String, i64>| {
            choose(&Inputs {
                name: &p.name,
                pool,
                caps: &p.caps,
                instances: &config.instances,
                running: &running,
                limits: &limits,
                usage: &usage,
                credits,
                now,
            })
        };

        let mut ready: Vec<(usize, String)> = Vec::new();
        let mut held: Vec<(usize, String)> = Vec::new();
        for (si, p) in sources.iter().enumerate() {
            let mut rest = p.pool.clone();
            let mut reasons: BTreeMap<String, String> = BTreeMap::new();
            let mut chosen: BTreeSet<String> = BTreeSet::new();
            while !rest.members.is_empty() {
                match pick_in(p, &rest, &credits[si]) {
                    Ok(c) => {
                        let config = rest.clone();
                        rest.members.retain(|m| config.model_of(m) != c.model);
                        reasons.extend(c.skipped.into_iter().map(|s| (s.instance_id, s.reason)));
                        chosen.insert(c.instance_id);
                        if c.last_resort { &mut held } else { &mut ready }.push((si, c.model));
                    }
                    Err(e) if e.is::<NoMember>() => {
                        if chosen.is_empty() {
                            let why = e.to_string();
                            let why = if p.configured { why } else { why.replacen("pool ", "", 1) };
                            skips.push(PanelSkip {
                                source: p.label.clone(),
                                instance_id: None,
                                model: None,
                                reason: why,
                            });
                        }
                        break;
                    }
                    Err(e) => return Err(e),
                }
            }
            for m in &p.pool.members {
                if let Some(reason) = reasons.get(&m.instance_id).filter(|_| !chosen.contains(&m.instance_id)) {
                    skips.push(PanelSkip {
                        source: p.label.clone(),
                        instance_id: Some(m.instance_id.clone()),
                        model: Some(p.pool.model_of(m).to_string()),
                        reason: reason.clone(),
                    });
                }
            }
        }

        let mut candidates: Vec<Candidate> = Vec::new();
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        for (si, model) in ready.into_iter().chain(held) {
            let label = &sources[si].label;
            let key = model.trim().to_ascii_lowercase();
            if let Some(first) = seen.get(&key) {
                skips.push(PanelSkip {
                    source: label.clone(),
                    instance_id: None,
                    model: Some(model),
                    reason: format!("same model as {first}, which already offers it"),
                });
                continue;
            }
            seen.insert(key, label.clone());
            candidates.push(Candidate {
                source: si,
                label: label.clone(),
                family: model_family(&model).map(String::from),
                model,
            });
        }

        let families: Vec<Option<&str>> = candidates.iter().map(|c| c.family.as_deref()).collect();
        let order = seat_order(&families, seats, min_families);
        let seated_families: BTreeSet<&str> = order.iter().filter_map(|&i| families[i]).collect();
        if order.len() < seats || seated_families.len() < min_families {
            drop(guard);
            return Err(NoMember(refusal(seats, min_families, &candidates, &skips)).into());
        }

        let at = self.now();
        let mut records = Vec::new();
        let mut seated = Vec::new();
        for (n, &i) in order.iter().enumerate() {
            let cand = &candidates[i];
            let p = &sources[cand.source];
            let mut one = p.pool.clone();
            one.members.retain(|m| p.pool.model_of(m) == cand.model);
            let before = credits[cand.source].clone();
            let mut c = pick_in(p, &one, &before)?;
            for s in &p.avoided {
                let join = if c.skipped.is_empty() { "; skipped" } else { "," };
                c.reason = format!("{}{join} {} {}", c.reason, s.instance_id, s.reason);
                c.skipped.push(s.clone());
            }
            if !p.configured {
                c.reason =
                    c.reason.replacen("priority: the first member that can run", &format!("named by the {from}"), 1);
            }
            c.reason = format!("{}; panel seat {} of {seats}", c.reason, n + 1);
            let debit = debit_of(&c, &before);
            credits[cand.source] = c.credits.clone();
            let stored = if p.configured { p.name.as_str() } else { UNPOOLED };
            let tags = one
                .members
                .iter()
                .find(|m| m.instance_id == c.instance_id)
                .map(|m| tagger.of_member(&one, m).tags)
                .unwrap_or_default();
            records.push((pick_record(stored, &p.pool, &c, tags, at.clone())?, debit));
            seated.push((n, cand, p.configured.then(|| p.name.clone()), c));
        }
        let seqs = self.store.pick_add_all(&records)?;
        drop(guard);

        let seats_out: Vec<Seat> = seated
            .into_iter()
            .zip(seqs)
            .map(|((n, cand, pool, c), seq)| Seat {
                seat: n + 1,
                source: cand.label.clone(),
                seq,
                pool,
                model_selection: model_selection(&c.instance_id, &c.model, &c.options),
                instance_id: c.instance_id,
                driver: c.driver,
                model: c.model,
                family: cand.family.clone(),
                effort: c.effort,
                options: c.options,
                reason: c.reason,
                skipped: c.skipped,
            })
            .collect();
        let families: Vec<&str> = seated_families.into_iter().collect();
        Ok(json!({
            "seats": seats_out,
            "families": families,
            "from": from,
            "skipped": skips,
            "warnings": warnings,
        }))
    }

    async fn role_entries(
        &self,
        role: &str,
        caller: Option<&str>,
        rep: &Reported,
        repo: Option<&str>,
        profile: Option<&str>,
    ) -> Result<(Vec<Entry>, String, Vec<String>)> {
        if !slots::MODEL_ROLES.contains(&role) {
            bail!("role: no model role {role:?}; roles are {}", slots::MODEL_ROLES.join(", "));
        }
        let ctx = self.slot_ctx(caller, rep, repo, None).await?;
        let r = self.resolve_slots(&ctx, &[]).await?;
        let mut warnings = ctx.warnings.clone();
        let caller = caller.filter(|c| !c.is_empty());
        let active = self.active_profile("pickPanel", caller, &r, profile, None, &mut warnings).await?;
        warnings.extend(r.problems().into_iter().map(|p| format!("config problem (ignored): {p}")));
        let view = active.as_ref().and_then(|p| r.with_profile(&p.name)).unwrap_or(r);
        let slot = view.models.iter().find(|m| m.role == role);
        let source = slot.map_or_else(|| "default".to_string(), |m| m.source.clone());
        let from = format!("models.{role} slot ({source})");
        let entries = match slot {
            Some(m) if m.chain.is_some() => {
                let chain = m.chain.as_deref().unwrap_or_default();
                chain
                    .iter()
                    .enumerate()
                    .map(|(i, spec)| entry_of(&format!("models.{role}[{i}]"), &Value::Object(spec.clone())))
                    .collect::<Result<Vec<_>>>()?
            }
            Some(m) if m.spec.is_some() => {
                vec![entry_of(&format!("models.{role}"), &Value::Object(m.spec.clone().unwrap_or_default()))?]
            }
            _ if role == slots::REVIEWER_ROLE => {
                bail!("models.{role} is not set ({source}), so role {role} names no model; pass spec")
            }
            _ => vec![Entry::Model { spec: slots::default_model_spec(), driver_only: true }],
        };
        Ok((entries, from, warnings))
    }
}

fn refusal(seats: usize, min_families: usize, candidates: &[Candidate], skips: &[PanelSkip]) -> String {
    let families: BTreeSet<&str> = candidates.iter().filter_map(|c| c.family.as_deref()).collect();
    let models: Vec<String> = candidates
        .iter()
        .map(|c| format!("{} ({}, {})", c.model, c.family.as_deref().unwrap_or("family unknown"), c.label))
        .collect();
    let mut short = Vec::new();
    if candidates.len() < seats {
        short.push(format!("found {} of {seats} seats", candidates.len()));
    }
    if families.len() < min_families {
        short.push(format!("found {} of {min_families} model families", families.len()));
    }
    let found = if models.is_empty() { "no model that can run".to_string() } else { models.join(", ") };
    let skipped = if skips.is_empty() {
        String::new()
    } else {
        format!("; skipped {}", skips.iter().map(PanelSkip::line).collect::<Vec<_>>().join("; "))
    };
    let kinds = if min_families == 1 { "family" } else { "families" };
    format!(
        "cannot seat {seats} distinct models across at least {min_families} model {kinds}, so no pick was recorded: {}; found {found}{skipped}",
        short.join(" and ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seats_fill_the_family_floor_first_then_take_the_chain_order() {
        let f = [Some("claude"), Some("claude"), Some("gpt"), None, Some("gemini")];
        assert_eq!(seat_order(&f, 3, 2), vec![0, 1, 2]);
        assert_eq!(seat_order(&f, 3, 3), vec![0, 2, 4]);
        assert_eq!(seat_order(&f, 2, 1), vec![0, 1]);
        assert_eq!(seat_order(&f, 5, 3), vec![0, 1, 2, 3, 4]);
        assert_eq!(seat_order(&[Some("claude"), Some("claude")], 3, 1), vec![0, 1]);
    }

    #[test]
    fn a_spec_takes_a_pool_name_a_model_or_a_list_of_them() {
        assert_eq!(entries_of(&json!("judges")).unwrap(), vec![Entry::Pool("judges".into())]);
        assert_eq!(entries_of(&json!({"pool": "judges"})).unwrap(), vec![Entry::Pool("judges".into())]);
        let list = entries_of(&json!(["judges", {"model": "gpt-6.2-sol", "effort": "high"}])).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].source(), "model gpt-6.2-sol");
        for bad in [json!([]), json!(""), json!({"pool": "a", "model": "b"}), json!({"effort": "high"}), json!(3)] {
            assert!(entries_of(&bad).is_err(), "{bad}");
        }
    }
}
