use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock::{iso, local_clock, local_datetime, parse_ts};
use crate::config::{Config, Instances};
use crate::family::model_family;
use crate::field::{self, invalid, within};
use crate::harness::Thread;
use crate::slots::Side;
use crate::usage::Usage;

pub const STRATEGIES: &[&str] = &["weighted", "priority", "cheapest", "headroom"];
const EFFORT_IDS: &[&str] = &["effort", "reasoningEffort", "thinking_level", "thought_level"];
pub const THREAD_PAGE: u32 = 200;
pub const SUBAGENT: &str = "subagent";
pub const SAME_DRIVER: &str = "same driver as caller";
pub const SAME_FAMILY: &str = "same family as caller";
pub const UNCLASSIFIED_FAMILY: &str = "model family is unknown";
pub const UNCLASSIFIED_DRIVER: &str = "driver is unknown";

#[derive(Debug)]
pub struct NoMember(pub String);

impl std::fmt::Display for NoMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoMember {}

pub fn refused(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NoMember>().is_some() || !field::of(e).is_empty()
}
pub const LIMIT_TITLE: &str = "Usage limit reached";
pub const LOOKBACK_MINUTES: f64 = 24.0 * 60.0;
pub const STOP_ITEMS: u32 = 20;
pub const LAST_POSITION: u64 = 1 << 40;
pub const UNPOOLED_SCAN: usize = 200;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub until: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LimitStop {
    pub limit: bool,
    pub seen_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PickHold {
    pub seq: i64,
    pub pool: String,
    pub instance_id: String,
    pub debit: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PickRecord {
    pub pool: String,
    pub instance_id: String,
    pub model: String,
    pub strategy: String,
    pub reason: String,
    pub skipped: Value,
    pub at: String,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "recorded")]
    pub effort: Option<Option<String>>,
}

fn recorded<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

fn weighted() -> String {
    "weighted".into()
}

fn one() -> u32 {
    1
}

fn unit_cost() -> f64 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PoolConfig {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mixed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default = "weighted")]
    pub strategy: String,
    #[serde(default, skip_serializing_if = "MoveOnLimit::is_ask")]
    pub move_on_limit: MoveOnLimit,
    pub members: Vec<PoolMember>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MoveOnLimit {
    #[default]
    Ask,
    Auto,
    Never,
}

impl MoveOnLimit {
    fn is_ask(&self) -> bool {
        *self == Self::Ask
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PoolMember {
    pub instance_id: String,
    #[serde(default = "one")]
    pub weight: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<f64>,
    #[serde(default = "unit_cost")]
    pub cost: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reserve {
    pub percent: f64,
    pub inherited: bool,
}

impl PoolMember {
    pub fn reserve_in(&self, instances: &Instances) -> Reserve {
        match self.reserve {
            Some(percent) => Reserve { percent, inherited: false },
            None => Reserve { percent: instance_reserve(instances, &self.instance_id), inherited: true },
        }
    }
}

pub fn instance_reserve(instances: &Instances, id: &str) -> f64 {
    instances.get(id).map_or(0.0, |i| i.reserve)
}

pub(crate) fn inside_reserve(reserve: f64, usage: Option<&Usage>) -> Option<String> {
    let left = usage?.left;
    (reserve > 0.0 && left <= reserve).then(|| format!("inside its {reserve}% reserve with {} left", pct(left)))
}

pub fn report_direct_reserve(target: &mut Value, reserve: Option<f64>, usage: Option<&Usage>) -> Option<String> {
    target["reserve"] = json!(reserve);
    target["usageLeft"] = json!(usage.map(|u| u.left));
    target["usageResetsAt"] = json!(usage.and_then(|u| u.resets_at.clone()));
    target["usageResetsAtLocal"] =
        json!(usage.and_then(|u| u.resets_at.as_deref()).and_then(parse_ts).map(local_datetime));
    inside_reserve(reserve?, usage)
}

fn blank(v: &Option<String>) -> bool {
    v.as_deref().is_some_and(|s| s.trim().is_empty())
}

impl PoolConfig {
    pub fn validate(&self) -> Result<()> {
        let fail = |key: &str, message: String| Err(invalid(key, message));
        if self.mixed {
            for (key, set) in [("driver", &self.driver), ("model", &self.model), ("effort", &self.effort)] {
                if set.is_some() {
                    return fail(
                        key,
                        format!("a mixed pool has no pool-level {key}; set model and effort on each member"),
                    );
                }
            }
        } else {
            match self.driver.as_deref() {
                None => {
                    return fail(
                        "driver",
                        "driver is missing; set it, or set \"mixed\": true for members of several drivers".into(),
                    );
                }
                Some(d) if d.trim().is_empty() => return fail("driver", "driver is empty".into()),
                Some(_) => {}
            }
            match self.model.as_deref() {
                None => return fail("model", "model is missing".into()),
                Some(m) if m.trim().is_empty() => return fail("model", "model is empty".into()),
                Some(_) => {}
            }
            if blank(&self.effort) {
                return fail("effort", "effort is empty".into());
            }
        }
        match self.strategy.as_str() {
            s if STRATEGIES.contains(&s) => {}
            s => return fail("strategy", format!("unknown strategy {s:?}; use one of {}", STRATEGIES.join(", "))),
        }
        if self.members.is_empty() {
            return fail("members", "a pool needs at least one member".into());
        }
        for (i, m) in self.members.iter().enumerate() {
            let fail = |key: &str, message: String| Err(invalid(format!("members.{i}.{key}"), message));
            let id = &m.instance_id;
            if id.trim().is_empty() {
                return fail("instanceId", format!("member {} has an empty instanceId", i + 1));
            }
            if self.members[..i].iter().any(|o| o.instance_id == *id) {
                return fail("instanceId", format!("member {id} is listed twice"));
            }
            if m.weight == 0 {
                return fail("weight", format!("member {id}: weight must be at least 1"));
            }
            if let Some(r) = m.reserve
                && (!r.is_finite() || !(0.0..=100.0).contains(&r))
            {
                return fail("reserve", format!("member {id}: reserve must be between 0 and 100, got {r}"));
            }
            if !m.cost.is_finite() || m.cost < 0.0 {
                return fail("cost", format!("member {id}: cost must be a finite number of 0 or more, got {}", m.cost));
            }
            if let Some(why) = m.capabilities.as_deref().and_then(crate::capabilities::tags_problem) {
                return fail("capabilities", format!("member {id}: capabilities {why}"));
            }
            if !self.mixed {
                for (key, set) in [("model", &m.model), ("effort", &m.effort)] {
                    if set.is_some() {
                        return fail(
                            key,
                            format!(
                                "member {id}: only a mixed pool's members set their own {key}; set it on the pool, or set \"mixed\": true"
                            ),
                        );
                    }
                }
            } else {
                match m.model.as_deref() {
                    None => return fail("model", format!("member {id}: a mixed pool's member needs a model")),
                    Some(s) if s.trim().is_empty() => return fail("model", format!("member {id}: model is empty")),
                    Some(_) => {}
                }
                if blank(&m.effort) {
                    return fail("effort", format!("member {id}: effort is empty"));
                }
            }
        }
        Ok(())
    }

    pub fn model_of<'a>(&'a self, m: &'a PoolMember) -> &'a str {
        m.model.as_deref().or(self.model.as_deref()).unwrap_or_default()
    }

    pub fn effort_of<'a>(&'a self, m: &'a PoolMember) -> Option<&'a str> {
        m.effort.as_deref().or(self.effort.as_deref())
    }
}

pub fn check_value(name: &str, raw: &Value) -> Result<PoolConfig> {
    let at = field::display(&["pools", name]);
    let label = format!("pool {name}");
    let pool: PoolConfig =
        field::deserialize(raw.clone()).map_err(|(key, e)| invalid(field::join(&at, &key), format!("{label}: {e}")))?;
    pool.validate().map_err(|e| within(e, &at, &label))?;
    Ok(pool)
}

fn providers(caps: &Value) -> &[Value] {
    caps["providers"].as_array().map(Vec::as_slice).unwrap_or_default()
}

pub fn provider<'a>(caps: &'a Value, id: &str) -> Option<&'a Value> {
    providers(caps).iter().find(|p| p["providerInstanceId"] == id)
}

pub fn check_members(name: &str, pool: &PoolConfig, caps: &Value) -> Result<()> {
    for (i, m) in pool.members.iter().enumerate() {
        let index = i.to_string();
        let at = field::display(&["pools", name, "members", &index, "instanceId"]);
        let Some(p) = provider(caps, &m.instance_id) else {
            let known: Vec<&str> = providers(caps).iter().filter_map(|p| p["providerInstanceId"].as_str()).collect();
            return Err(invalid(
                at,
                format!(
                    "pool {name}: member {} is not a T3 provider instance; the instances are {}",
                    m.instance_id,
                    if known.is_empty() { "none".into() } else { known.join(", ") }
                ),
            ));
        };
        let driver = p["driverKind"].as_str().unwrap_or_default();
        if let Some(want) = pool.driver.as_deref().filter(|w| *w != driver) {
            return Err(invalid(
                at,
                format!(
                    "pool {name}: member {} is a {driver} instance, not {want}; set \"mixed\": true to mix drivers",
                    m.instance_id
                ),
            ));
        }
    }
    Ok(())
}

pub fn lists_model(p: &Value, model: &str) -> bool {
    p["models"].as_array().is_some_and(|ms| ms.iter().any(|m| m["id"] == model))
}

fn can_run(pool: &PoolConfig, m: &PoolMember, p: &Value) -> bool {
    let model = pool.model_of(m);
    lists_model(p, model) && effort_options(model, pool.effort_of(m), p).is_some()
}

fn reserve_hint(m: &PoolMember, instances: &Instances) -> String {
    if m.reserve_in(instances).percent > 0.0 {
        String::new()
    } else {
        format!(" Set a reserve on {} to keep room for the work only it can run.", m.instance_id)
    }
}

pub fn sole_warnings(pool: &PoolConfig, instances: &Instances, caps: &Value) -> Vec<String> {
    let mut groups: BTreeMap<&str, Vec<&PoolMember>> = BTreeMap::new();
    for m in &pool.members {
        let Some(p) = provider(caps, &m.instance_id).filter(|p| can_run(pool, m, p)) else { continue };
        let key = if pool.mixed { p["driverKind"].as_str().unwrap_or_default() } else { pool.model_of(m) };
        groups.entry(key).or_default().push(m);
    }
    groups
        .into_iter()
        .filter_map(|(key, ms)| match ms.as_slice() {
            [m] if pool.mixed => Some(format!(
                "{id} is the only {key} member that can run its model, {model}, so the pool runs no {key} launch while {id} is out.{hint}",
                id = m.instance_id,
                model = pool.model_of(m),
                hint = reserve_hint(m, instances)
            )),
            [m] => Some(format!(
                "only {id} can run {key}, so the pool launches nothing while {id} is out.{hint}",
                id = m.instance_id,
                hint = reserve_hint(m, instances)
            )),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Ready,
    Limited(String),
    NoUsage,
    Disabled(String),
    Constrained(String),
    MissingModel,
    MissingEffort,
}

impl State {
    pub fn name(&self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Limited(_) | State::NoUsage => "limited",
            State::Disabled(_) => "disabled",
            State::Constrained(_) => "constrained",
            State::MissingModel => "missing-model",
            State::MissingEffort => "missing-effort",
        }
    }

    pub fn why(&self, pool: &PoolConfig, m: &PoolMember) -> Option<String> {
        match self {
            State::Ready => None,
            State::Limited(until) => Some(format!("limited until {}", local_clock(until))),
            State::NoUsage => Some("has no usage left".into()),
            State::Disabled(_) => Some("disabled".into()),
            State::Constrained(c) => Some(format!("constrained: {c}")),
            State::MissingModel => Some(format!("does not list model {}", pool.model_of(m))),
            State::MissingEffort => Some(format!(
                "does not offer effort {} for {}",
                pool.effort_of(m).unwrap_or_default(),
                pool.model_of(m)
            )),
        }
    }

    fn pick_why(&self, pool: &PoolConfig, m: &PoolMember) -> Option<String> {
        match self {
            State::Disabled(c) if !c.is_empty() => Some(format!("disabled ({c})")),
            _ => self.why(pool, m),
        }
    }
}

pub fn current(usage: BTreeMap<String, Usage>, now: Timestamp) -> BTreeMap<String, Usage> {
    usage.into_iter().filter(|(_, u)| u.resets_at.as_deref().and_then(parse_ts).is_none_or(|r| r > now)).collect()
}

pub fn active_limit<'a>(limits: &'a BTreeMap<String, Limit>, id: &str, now: Timestamp) -> Option<&'a Limit> {
    limits.get(id).filter(|l| parse_ts(&l.until).is_some_and(|u| u > now))
}

pub fn provider_constraint(p: &Value) -> Option<String> {
    let constraints: Vec<&str> = p["constraints"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    (!constraints.is_empty()).then(|| constraints.join("; "))
}

pub fn member_state(
    pool: &PoolConfig,
    m: &PoolMember,
    p: &Value,
    limit: Option<&Limit>,
    usage: Option<&Usage>,
) -> State {
    let disabled = crate::slots::provider_disabled_constraints(p);
    if !disabled.is_empty() {
        return State::Disabled(disabled.join("; "));
    }
    if let Some(why) = provider_constraint(p) {
        return State::Constrained(why);
    }
    let model = pool.model_of(m);
    if !lists_model(p, model) {
        return State::MissingModel;
    }
    if effort_options(model, pool.effort_of(m), p).is_none() {
        return State::MissingEffort;
    }
    if let Some(l) = limit {
        return State::Limited(l.until.clone());
    }
    match usage {
        Some(u) if u.left <= 0.0 => u.resets_at.clone().map_or(State::NoUsage, State::Limited),
        _ => State::Ready,
    }
}

pub fn member_unready(pool: &PoolConfig, m: &PoolMember, p: &Value) -> Option<(String, bool)> {
    let state = member_state(pool, m, p, None, None);
    let missing_model = state == State::MissingModel;
    state.pick_why(pool, m).map(|why| (why, missing_model))
}

pub fn effort_options(model: &str, effort: Option<&str>, p: &Value) -> Option<Value> {
    let Some(effort) = effort else { return Some(json!([])) };
    let options = p["models"]
        .as_array()
        .and_then(|ms| ms.iter().find(|m| m["id"] == model))
        .and_then(|m| m["options"].as_array())?;
    let option = EFFORT_IDS.iter().find_map(|id| options.iter().find(|o| o["id"] == *id))?;
    let offered = option["values"].as_array().is_some_and(|vs| vs.iter().any(|v| v == effort));
    offered.then(|| json!([{"id": option["id"], "value": effort}]))
}

fn pct(v: f64) -> String {
    format!("{}%", (v * 10.0).round() / 10.0)
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub instance_id: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub instance_id: String,
    pub driver: String,
    pub model: String,
    pub effort: Option<String>,
    pub options: Value,
    pub reason: String,
    pub skipped: Vec<Skipped>,
    pub credits: BTreeMap<String, i64>,
    pub last_resort: bool,
    pub warning: Option<String>,
}

pub struct Inputs<'a> {
    pub name: &'a str,
    pub pool: &'a PoolConfig,
    pub caps: &'a Value,
    pub instances: &'a Instances,
    pub running: &'a BTreeMap<String, u64>,
    pub limits: &'a BTreeMap<String, Limit>,
    pub usage: &'a BTreeMap<String, Usage>,
    pub credits: &'a BTreeMap<String, i64>,
    pub now: Timestamp,
}

fn with_skips(base: String, skipped: &[Skipped]) -> String {
    if skipped.is_empty() {
        return base;
    }
    let list: Vec<String> = skipped.iter().map(|s| format!("{} {}", s.instance_id, s.reason)).collect();
    format!("{base}; skipped {}", list.join(", "))
}

fn by_weight(
    pool: &PoolConfig,
    among: &[usize],
    credits: &mut BTreeMap<String, i64>,
    running: &BTreeMap<String, u64>,
) -> (usize, i64) {
    let total: i64 = among.iter().map(|&i| pool.members[i].weight as i64).sum();
    for &i in among {
        let m = &pool.members[i];
        *credits.entry(m.instance_id.clone()).or_default() += m.weight as i64;
    }
    let load = |i: usize| running.get(&pool.members[i].instance_id).copied().unwrap_or(0);
    let credit = |i: usize| credits[&pool.members[i].instance_id];
    let best =
        among
            .iter()
            .copied()
            .reduce(|a, b| {
                if (credit(b), std::cmp::Reverse(load(b))) > (credit(a), std::cmp::Reverse(load(a))) { b } else { a }
            })
            .expect("among is not empty");
    *credits.get_mut(&pool.members[best].instance_id).expect("credited") -= total;
    (best, total)
}

fn unlike_rank(
    pool: &PoolConfig,
    m: &PoolMember,
    caps: &Value,
    avoid_families: &[String],
    avoid_drivers: &[String],
) -> u8 {
    if !avoid_families.is_empty() && model_family(pool.model_of(m)).is_some() {
        return 2;
    }
    let driver = provider(caps, &m.instance_id).and_then(|p| p["driverKind"].as_str()).filter(|d| !d.is_empty());
    if !avoid_drivers.is_empty() && driver.is_some() {
        return 1;
    }
    0
}

pub fn choose(inp: &Inputs) -> Result<Choice> {
    choose_with(inp, &[], &[]).map(|(c, _)| c)
}

pub fn choose_with(inp: &Inputs, avoid_families: &[String], avoid_drivers: &[String]) -> Result<(Choice, Vec<Side>)> {
    let Inputs { name, pool, caps, instances, running, limits, usage, credits, now } = *inp;
    let reserve = |m: &PoolMember| m.reserve_in(instances).percent;
    check_members(name, pool, caps)?;
    let mut skipped = Vec::new();
    let mut open = Vec::new();
    let mut held = Vec::new();
    for (i, m) in pool.members.iter().enumerate() {
        let p = provider(caps, &m.instance_id).expect("checked members");
        let left = usage.get(&m.instance_id);
        let state = member_state(pool, m, p, active_limit(limits, &m.instance_id, now), left);
        if let Some(why) = state.pick_why(pool, m) {
            skipped.push(Skipped { instance_id: m.instance_id.clone(), reason: why });
            continue;
        }
        let floor = reserve(m);
        match left {
            _ if floor <= 0.0 => open.push(i),
            Some(u) if u.left > floor => open.push(i),
            Some(u) => skipped.push(Skipped {
                instance_id: m.instance_id.clone(),
                reason: format!("held at its {floor}% reserve with {} left", pct(u.left)),
            }),
            None => held.push(i),
        }
    }
    let last_resort = open.is_empty() && !held.is_empty();
    let mut candidates = if open.is_empty() { held.clone() } else { open };
    if candidates.is_empty() {
        let list: Vec<String> = skipped.iter().map(|s| format!("{} {}", s.instance_id, s.reason)).collect();
        return Err(NoMember(format!("pool {name} has no member that can run: {}", list.join("; "))).into());
    }
    if !last_resort {
        for &i in &held {
            let m = &pool.members[i];
            skipped.push(Skipped {
                instance_id: m.instance_id.clone(),
                reason: format!("held: no usage reading, reserve {}%", reserve(m)),
            });
        }
    }
    if !avoid_families.is_empty() || !avoid_drivers.is_empty() {
        let rank = |i: usize| unlike_rank(pool, &pool.members[i], caps, avoid_families, avoid_drivers);
        let best_rank = candidates.iter().map(|&i| rank(i)).max().unwrap_or(0);
        if best_rank > 0 {
            let mut kept = Vec::with_capacity(candidates.len());
            for i in candidates {
                if rank(i) == best_rank {
                    kept.push(i);
                } else {
                    let m = &pool.members[i];
                    let why = if !avoid_families.is_empty() && model_family(pool.model_of(m)).is_none() {
                        UNCLASSIFIED_FAMILY
                    } else {
                        UNCLASSIFIED_DRIVER
                    };
                    skipped.push(Skipped { instance_id: m.instance_id.clone(), reason: why.into() });
                }
            }
            candidates = kept;
        }
    }
    let mut credits = credits.clone();
    let (selectable, chosen, base) = match pool.strategy.as_str() {
        "priority" => (vec![candidates[0]], candidates[0], "priority: the first member that can run".to_string()),
        "cheapest" => {
            let cost = |i: usize| pool.members[i].cost;
            let low = candidates.iter().map(|&i| cost(i)).reduce(f64::min).expect("candidates is not empty");
            let group: Vec<usize> = candidates.iter().copied().filter(|&i| cost(i) == low).collect();
            let (best, total) = by_weight(pool, &group, &mut credits, running);
            (group, best, format!("cheapest: cost {low}, weighted: weight {} of {total}", pool.members[best].weight))
        }
        "headroom" => {
            let left = |i: usize| usage.get(&pool.members[i].instance_id).map(|u| u.left);
            match candidates.iter().filter_map(|&i| left(i)).reduce(f64::max) {
                Some(most) => {
                    let top: Vec<usize> = candidates.iter().copied().filter(|&i| left(i) == Some(most)).collect();
                    let (best, _) = by_weight(pool, &top, &mut credits, running);
                    (top, best, format!("headroom: most left, {}", pct(most)))
                }
                None => {
                    let (best, total) = by_weight(pool, &candidates, &mut credits, running);
                    let w = pool.members[best].weight;
                    (candidates, best, format!("headroom: no member reports usage, so weighted: weight {w} of {total}"))
                }
            }
        }
        _ => {
            let (best, total) = by_weight(pool, &candidates, &mut credits, running);
            (candidates, best, format!("weighted: weight {} of {total}", pool.members[best].weight))
        }
    };
    let sides: Vec<Side> = selectable
        .iter()
        .map(|&i| {
            let m = &pool.members[i];
            let driver = provider(caps, &m.instance_id)
                .and_then(|p| p["driverKind"].as_str())
                .filter(|d| !d.is_empty())
                .or(pool.driver.as_deref().filter(|_| !pool.mixed))
                .map(String::from);
            Side {
                family: model_family(pool.model_of(m)).map(String::from),
                drivers: driver.into_iter().collect(),
                unready: None,
            }
        })
        .collect();
    let m = &pool.members[chosen];
    let base = if last_resort {
        format!("last resort: {} holds a {}% reserve and every other member is out; {base}", m.instance_id, reserve(m))
    } else {
        base
    };
    let p = provider(caps, &m.instance_id).expect("checked members");
    let driver = p["driverKind"].as_str().unwrap_or_default().to_string();
    let (model, effort) = (pool.model_of(m), pool.effort_of(m));
    let warning = if !avoid_families.is_empty() && model_family(model).is_none() {
        Some(format!("picked {} whose model family is unknown, so the review may not be independent", m.instance_id))
    } else if avoid_families.is_empty() && !avoid_drivers.is_empty() && driver.is_empty() {
        Some(format!("picked {} whose driver is unknown, so the review may not be independent", m.instance_id))
    } else {
        None
    };
    let ran = format!("{driver} {model}, effort {}", effort.unwrap_or("default"));
    Ok((
        Choice {
            instance_id: m.instance_id.clone(),
            driver,
            model: model.to_string(),
            effort: effort.map(String::from),
            options: effort_options(model, effort, p).expect("a ready member offers the effort"),
            reason: with_skips(format!("{ran}; {base}"), &skipped),
            skipped,
            credits,
            last_resort,
            warning,
        },
        sides,
    ))
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Picked {
    pub pool: String,
    pub instance_id: String,
    pub driver: String,
    pub model: String,
    pub effort: Option<String>,
    pub options: Value,
    pub reason: String,
    pub skipped: Vec<Skipped>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    pub model_selection: Value,
    #[serde(rename = "pick")]
    pub seq: i64,
    #[serde(skip)]
    pub debit: BTreeMap<String, i64>,
}

pub fn debit_of(c: &Choice, before: &BTreeMap<String, i64>) -> BTreeMap<String, i64> {
    c.credits
        .iter()
        .map(|(id, after)| (id.clone(), after - before.get(id).copied().unwrap_or(0)))
        .filter(|(_, d)| *d != 0)
        .collect()
}

pub fn pick_record(name: &str, pool: &PoolConfig, c: &Choice, tags: Vec<String>, at: String) -> Result<PickRecord> {
    Ok(PickRecord {
        pool: name.into(),
        instance_id: c.instance_id.clone(),
        model: c.model.clone(),
        strategy: pool.strategy.clone(),
        reason: c.reason.clone(),
        skipped: serde_json::to_value(&c.skipped)?,
        at,
        handle: None,
        thread: None,
        moved_from: None,
        tags: Some(tags),
        effort: Some(c.effort.clone()),
    })
}

impl Picked {
    pub fn new(name: &str, c: Choice, seq: i64, debit: BTreeMap<String, i64>) -> Picked {
        Picked {
            pool: name.into(),
            model_selection: model_selection(&c.instance_id, &c.model, &c.options),
            instance_id: c.instance_id,
            driver: c.driver,
            model: c.model,
            effort: c.effort,
            options: c.options,
            reason: c.reason,
            skipped: c.skipped,
            warning: c.warning,
            seq,
            debit,
        }
    }

    pub fn summary(&self) -> String {
        format!("on {} ({})", self.instance_id, self.reason)
    }

    pub fn hold(&self) -> PickHold {
        PickHold {
            seq: self.seq,
            pool: self.pool.clone(),
            instance_id: self.instance_id.clone(),
            debit: self.debit.clone(),
        }
    }
}

pub fn model_selection(instance_id: &str, model: &str, options: &Value) -> Value {
    let mut m = json!({"instanceId": instance_id, "model": model});
    if options.as_array().is_some_and(|o| !o.is_empty()) {
        m["options"] = options.clone();
    }
    m
}

pub fn snooze_until(t: &Thread) -> Option<String> {
    if t.snoozed != Some(true) {
        return None;
    }
    parse_ts(t.snoozed_until.as_deref()?).map(iso)
}

pub fn later(a: &str, b: &str) -> bool {
    matches!((parse_ts(a), parse_ts(b)), (Some(a), Some(b)) if a > b)
}

pub fn pool_in(config: &Config, name: &str) -> Result<PoolConfig> {
    config.pools.get(name).cloned().ok_or_else(|| {
        let known: Vec<&str> = config.pools.keys().map(String::as_str).collect();
        anyhow!(
            "no pool {name:?}; configured pools: {}",
            if known.is_empty() { "none".into() } else { known.join(", ") }
        )
    })
}

#[cfg(test)]
mod prop_tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::config::InstanceConfig;
    use arbitrary::Unstructured;
    use arbtest::arbtest;

    const NOW_STR: &str = "2026-11-17T12:00:00Z";
    const PAST_STR: &str = "2026-11-17T11:00:00Z";
    const FUTURE_STR: &str = "2026-11-17T18:00:00Z";
    const DRIVERS: &[&str] = &["claudeAgent", "codex", "gemini"];
    const MODELS: &[&str] = &["model-a", "model-b"];
    const EFFORTS: &[Option<&str>] = &[None, Some("low"), Some("medium"), Some("high")];
    const COSTS: &[f64] = &[0.0, 0.25, 0.5, 1.0, 1.5, 2.0, 5.0];
    const RESERVES: &[f64] = &[0.0, 0.0, 0.0, 10.0, 25.0, 50.0, 80.0, 100.0];
    const ALL_STRATEGIES: &[&str] = &["weighted", "priority", "cheapest", "headroom"];

    fn now() -> Timestamp {
        NOW_STR.parse().expect("valid timestamp")
    }

    fn prop<P>(budget_ms: u64, property: P)
    where
        P: FnMut(&mut Unstructured<'_>) -> arbitrary::Result<()>,
    {
        let mut test = arbtest(property).size_min(32).size_max(4096);
        if std::env::var_os("ARBTEST_BUDGET_MS").is_none() {
            test = test.budget_ms(budget_ms);
        }
        test.run();
    }

    #[derive(Clone, Debug)]
    struct Scenario {
        pool: PoolConfig,
        caps: Value,
        instances: Instances,
        running: BTreeMap<String, u64>,
        limits: BTreeMap<String, Limit>,
        usage: BTreeMap<String, Usage>,
        credits: BTreeMap<String, i64>,
    }

    impl Scenario {
        fn inputs(&self) -> Inputs<'_> {
            Inputs {
                name: "test-pool",
                pool: &self.pool,
                caps: &self.caps,
                instances: &self.instances,
                running: &self.running,
                limits: &self.limits,
                usage: &self.usage,
                credits: &self.credits,
                now: now(),
            }
        }
    }

    fn provider_json(
        id: &str,
        driver: &str,
        constraints: &[&str],
        listed_model: Option<&str>,
        effort_opt_id: &str,
        offered_efforts: &[&str],
    ) -> Value {
        let models = match listed_model {
            Some(m) => json!([{
                "id": m,
                "options": [{"id": effort_opt_id, "values": offered_efforts}]
            }]),
            None => json!([]),
        };
        json!({
            "providerInstanceId": id,
            "driverKind": driver,
            "displayName": id,
            "models": models,
            "constraints": constraints,
        })
    }

    fn gen_scenario(u: &mut Unstructured<'_>, all_ready: bool) -> arbitrary::Result<Scenario> {
        let mixed = u.arbitrary::<bool>()?;
        let strategy = (*u.choose(ALL_STRATEGIES)?).to_string();
        let pool_driver = if mixed { None } else { Some((*u.choose(DRIVERS)?).to_string()) };
        let pool_model = if mixed { None } else { Some((*u.choose(MODELS)?).to_string()) };
        let pool_effort = if mixed { None } else { (*u.choose(EFFORTS)?).map(String::from) };
        let n = u.int_in_range(1..=8usize)?;

        let mut members = Vec::with_capacity(n);
        let mut providers_vec = Vec::with_capacity(n);
        let mut running = BTreeMap::new();
        let mut limits = BTreeMap::new();
        let mut usage = BTreeMap::new();
        let mut credits = BTreeMap::new();
        let mut instances = Instances::new();

        let seed_credits = u.arbitrary::<bool>()?;
        if seed_credits && u.arbitrary::<bool>()? {
            credits.insert("stale-member".to_string(), u.int_in_range(-100..=100)?);
        }

        for i in 0..n {
            let id = format!("m{i}");
            let driver = if mixed { *u.choose(DRIVERS)? } else { pool_driver.as_deref().unwrap() };
            let m_model = if mixed { Some((*u.choose(MODELS)?).to_string()) } else { None };
            let m_effort = if mixed { (*u.choose(EFFORTS)?).map(String::from) } else { None };
            let target_model = m_model.as_deref().or(pool_model.as_deref()).unwrap();
            let target_effort = m_effort.as_deref().or(pool_effort.as_deref());
            let weight = u.int_in_range(1..=16u32)?;
            let reserve = if all_ready { 0.0 } else { *u.choose(RESERVES)? };
            let cost = *u.choose(COSTS)?;

            let (constraints, listed_model, offered_efforts): (&[&str], Option<&str>, &[&str]) = if all_ready {
                (&[], Some(target_model), &["low", "medium", "high"])
            } else {
                let c: &[&str] = match u.int_in_range(0..=9u8)? {
                    0 => &["Provider instance is DISABLED."],
                    1 => &["Account paused"],
                    _ => &[],
                };
                let lm = if u.int_in_range(0..=7u8)? == 0 { None } else { Some(target_model) };
                let oe: &[&str] = match target_effort {
                    Some(e) if u.int_in_range(0..=7u8)? == 0 => {
                        if e == "high" {
                            &["low", "medium"]
                        } else {
                            &["high"]
                        }
                    }
                    _ => &["low", "medium", "high"],
                };
                (c, lm, oe)
            };
            let effort_opt_id = *u.choose(EFFORT_IDS)?;
            providers_vec.push(provider_json(&id, driver, constraints, listed_model, effort_opt_id, offered_efforts));

            let run_count = u.int_in_range(0..=4u64)?;
            if run_count > 0 || u.arbitrary::<bool>()? {
                running.insert(id.clone(), run_count);
            }

            if !all_ready {
                match u.int_in_range(0..=9u8)? {
                    0 | 1 => {
                        limits.insert(
                            id.clone(),
                            Limit { until: FUTURE_STR.into(), reason: None, at: PAST_STR.into(), thread: None },
                        );
                    }
                    2 => {
                        limits.insert(
                            id.clone(),
                            Limit { until: NOW_STR.into(), reason: None, at: PAST_STR.into(), thread: None },
                        );
                    }
                    3 => {
                        limits.insert(
                            id.clone(),
                            Limit { until: PAST_STR.into(), reason: None, at: PAST_STR.into(), thread: None },
                        );
                    }
                    4 => {
                        limits.insert(
                            id.clone(),
                            Limit { until: "not-a-ts".into(), reason: None, at: PAST_STR.into(), thread: None },
                        );
                    }
                    _ => {}
                }

                match u.int_in_range(0..=9u8)? {
                    0..=3 => {}
                    4 => {
                        let left = *u.choose(&[0.0, -5.0])?;
                        let resets_at = if u.arbitrary::<bool>()? { Some(FUTURE_STR.into()) } else { None };
                        usage.insert(id.clone(), Usage { left, resets_at });
                    }
                    5 => {
                        let left = if reserve > 0.0 {
                            *u.choose(&[reserve, (reserve * 0.5).max(1.0)])?
                        } else {
                            *u.choose(&[10.0, 40.0, 75.0])?
                        };
                        usage.insert(id.clone(), Usage { left, resets_at: None });
                    }
                    _ => {
                        let base = *u.choose(&[10.0, 25.0, 50.0, 70.0, 95.0, 100.0])?;
                        let left = if reserve > 0.0 && reserve < 100.0 && u.arbitrary::<bool>()? {
                            (reserve + 10.0).min(100.0)
                        } else {
                            base
                        };
                        usage.insert(id.clone(), Usage { left, resets_at: None });
                    }
                }
            }

            if seed_credits && u.arbitrary::<bool>()? {
                credits.insert(id.clone(), u.int_in_range(-200..=200)?);
            }

            let reserve = match u.int_in_range(0..=2u8)? {
                0 => Some(reserve),
                1 => {
                    instances.insert(id.clone(), InstanceConfig { reserve });
                    None
                }
                _ => {
                    instances.insert(id.clone(), InstanceConfig { reserve: *u.choose(RESERVES)? });
                    Some(reserve)
                }
            };
            members.push(PoolMember {
                instance_id: id,
                weight,
                reserve,
                cost,
                model: m_model,
                effort: m_effort,
                capabilities: None,
            });
        }

        let pool = PoolConfig {
            mixed,
            driver: pool_driver,
            model: pool_model,
            effort: pool_effort,
            strategy,
            move_on_limit: MoveOnLimit::Ask,
            members,
        };
        Ok(Scenario { pool, caps: json!({ "providers": providers_vec }), instances, running, limits, usage, credits })
    }

    fn floor(sc: &Scenario, m: &PoolMember) -> f64 {
        m.reserve.unwrap_or_else(|| sc.instances.get(&m.instance_id).map_or(0.0, |i| i.reserve))
    }

    fn classify_members(sc: &Scenario) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
        let mut open = Vec::new();
        let mut held = Vec::new();
        let mut hard_skipped = Vec::new();
        let t = now();
        for (i, m) in sc.pool.members.iter().enumerate() {
            let p = provider(&sc.caps, &m.instance_id).expect("generated provider");
            let constraints_non_empty = p["constraints"].as_array().is_some_and(|cs| !cs.is_empty());
            let model = sc.pool.model_of(m);
            let effort = sc.pool.effort_of(m);
            let has_model = lists_model(p, model);
            let has_effort = effort_options(model, effort, p).is_some();
            let limited = sc.limits.get(&m.instance_id).and_then(|l| parse_ts(&l.until)).is_some_and(|u| u > t);
            let u_obs = sc.usage.get(&m.instance_id);
            let exhausted = u_obs.is_some_and(|u| u.left <= 0.0);
            if constraints_non_empty || !has_model || !has_effort || limited || exhausted {
                hard_skipped.push(i);
                continue;
            }
            let reserve = floor(sc, m);
            match u_obs {
                _ if reserve <= 0.0 => open.push(i),
                Some(u) if u.left > reserve => open.push(i),
                Some(_) => hard_skipped.push(i),
                None => held.push(i),
            }
        }
        (open, held, hard_skipped)
    }

    fn competing_group(sc: &Scenario, candidates: &[usize]) -> Vec<usize> {
        match sc.pool.strategy.as_str() {
            "priority" => Vec::new(),
            "cheapest" => {
                let low = candidates.iter().map(|&i| sc.pool.members[i].cost).reduce(f64::min).unwrap();
                candidates.iter().copied().filter(|&i| sc.pool.members[i].cost == low).collect()
            }
            "headroom" => {
                let left = |i: usize| sc.usage.get(&sc.pool.members[i].instance_id).map(|u| u.left);
                match candidates.iter().filter_map(|&i| left(i)).reduce(f64::max) {
                    Some(most) => candidates.iter().copied().filter(|&i| left(i) == Some(most)).collect(),
                    None => candidates.to_vec(),
                }
            }
            _ => candidates.to_vec(),
        }
    }

    #[test]
    fn choose_respects_eligibility_limits_reserves_and_strategy_bounds() {
        prop(40, |u| {
            let sc = gen_scenario(u, false)?;
            if sc.pool.strategy != "headroom" {
                assert!(sc.pool.validate().is_ok(), "generated invalid pool: {:?}", sc.pool);
            }

            let (open, held, _hard_skipped) = classify_members(&sc);
            let res = choose(&sc.inputs());

            if open.is_empty() && held.is_empty() {
                let err = format!("{:#}", res.expect_err("no eligible members must fail"));
                assert!(err.contains("pool test-pool has no member that can run"), "{err}");
                for m in &sc.pool.members {
                    assert!(err.contains(&m.instance_id), "missing {} in {err}", m.instance_id);
                }
                return Ok(());
            }

            let c = res.expect("eligible members must yield a choice");
            let candidates = if !open.is_empty() { &open } else { &held };
            let chosen_idx = sc
                .pool
                .members
                .iter()
                .position(|m| m.instance_id == c.instance_id)
                .expect("chosen member must exist in pool");
            assert!(candidates.contains(&chosen_idx), "chosen {} not in candidates {:?}", c.instance_id, candidates);

            // Skipped set is exact complement of candidates with no duplicates and excludes chosen.
            let skipped_ids: Vec<&str> = c.skipped.iter().map(|s| s.instance_id.as_str()).collect();
            let skipped_set: BTreeSet<&str> = skipped_ids.iter().copied().collect();
            assert_eq!(skipped_ids.len(), skipped_set.len(), "duplicate skipped entries: {:?}", c.skipped);
            assert!(!skipped_set.contains(c.instance_id.as_str()));
            let cand_set: BTreeSet<&str> =
                candidates.iter().map(|&i| sc.pool.members[i].instance_id.as_str()).collect();
            assert_eq!(cand_set.len() + skipped_set.len(), sc.pool.members.len());
            assert!(cand_set.is_disjoint(&skipped_set));

            // Limit, usage, reserve, and model/driver/effort invariants on chosen member.
            let m = &sc.pool.members[chosen_idx];
            assert!(active_limit(&sc.limits, &m.instance_id, now()).is_none());
            if let Some(obs) = sc.usage.get(&m.instance_id) {
                assert!(obs.left > 0.0, "chose exhausted member: {obs:?}");
                let reserve = floor(&sc, m);
                if reserve > 0.0 {
                    assert!(obs.left > reserve, "chose member below reserve: {obs:?} <= {reserve}");
                }
            }
            let p = provider(&sc.caps, &m.instance_id).unwrap();
            assert_eq!(c.driver, p["driverKind"].as_str().unwrap());
            assert_eq!(c.model, sc.pool.model_of(m));
            assert_eq!(c.effort.as_deref(), sc.pool.effort_of(m));
            assert_eq!(c.options, effort_options(&c.model, c.effort.as_deref(), p).unwrap());

            // Strategy optimality bounds.
            match sc.pool.strategy.as_str() {
                "priority" => {
                    assert_eq!(chosen_idx, candidates[0]);
                    assert_eq!(c.credits, sc.credits);
                }
                "cheapest" => {
                    let min_cost = candidates.iter().map(|&i| sc.pool.members[i].cost).reduce(f64::min).unwrap();
                    assert_eq!(m.cost, min_cost);
                }
                "headroom" => {
                    let max_left = candidates
                        .iter()
                        .filter_map(|&i| sc.usage.get(&sc.pool.members[i].instance_id).map(|u| u.left))
                        .reduce(f64::max);
                    if let Some(best_left) = max_left {
                        assert_eq!(sc.usage.get(&m.instance_id).map(|u| u.left), Some(best_left));
                    }
                }
                _ => {}
            }
            Ok(())
        });
    }

    #[test]
    fn choose_conserves_credits_and_meets_exact_weighted_cycle_bounds() {
        prop(45, |u| {
            // Part A: Single-step conservation and exact deltas across arbitrary initial credits.
            let sc = gen_scenario(u, false)?;
            let (open, held, _) = classify_members(&sc);
            let candidates = if !open.is_empty() { open } else { held };
            if let Ok(c) = choose(&sc.inputs()) {
                let sum_before: i64 = sc.credits.values().sum();
                let sum_after: i64 = c.credits.values().sum();
                assert_eq!(sum_after, sum_before, "credit sum not conserved");

                let group = competing_group(&sc, &candidates);
                let group_ids: BTreeSet<&str> =
                    group.iter().map(|&i| sc.pool.members[i].instance_id.as_str()).collect();
                let total_w: i64 = group.iter().map(|&i| sc.pool.members[i].weight as i64).sum();

                for (k, &before) in &sc.credits {
                    if !group_ids.contains(k.as_str()) {
                        assert_eq!(c.credits.get(k), Some(&before), "non-competing credit mutated for {k}");
                    }
                }
                for &i in &group {
                    let m = &sc.pool.members[i];
                    let before = sc.credits.get(&m.instance_id).copied().unwrap_or(0);
                    let expected = before + m.weight as i64 - if m.instance_id == c.instance_id { total_w } else { 0 };
                    assert_eq!(c.credits.get(&m.instance_id), Some(&expected));
                }
            }

            // Part B: Full W-pick smooth weighted round-robin cycle from zero credits with varying loads.
            let mut cyc = gen_scenario(u, true)?;
            cyc.pool.members.truncate(cyc.pool.members.len().min(6));
            let strat = *u.choose(&["weighted", "cheapest", "headroom"])?;
            cyc.pool.strategy = strat.to_string();
            if strat == "cheapest" {
                let common_cost = *u.choose(COSTS)?;
                for m in &mut cyc.pool.members {
                    m.cost = common_cost;
                }
            }
            cyc.credits.clear();
            cyc.usage.clear();

            let total_w: i64 = cyc.pool.members.iter().map(|m| m.weight as i64).sum();
            let k = cyc.pool.members.len() as i64;
            let max_neg = total_w - (total_w + k - 1) / k;
            let max_pos = (k - 1) * max_neg;
            let mut picks: BTreeMap<String, u32> = BTreeMap::new();

            for _ in 0..total_w {
                for m in &cyc.pool.members {
                    cyc.running.insert(m.instance_id.clone(), u.int_in_range(0..=3u64)?);
                }
                let c = choose(&cyc.inputs()).expect("all members ready");
                let count = picks.entry(c.instance_id.clone()).or_default();
                *count += 1;
                let w = cyc.pool.members.iter().find(|m| m.instance_id == c.instance_id).unwrap().weight;
                assert!(*count <= w, "member {} exceeded cycle weight {w} with count {}", c.instance_id, *count);
                assert_eq!(c.credits.values().sum::<i64>(), 0);
                for m in &cyc.pool.members {
                    let cr = c.credits[&m.instance_id];
                    assert!(
                        (-max_neg..=max_pos).contains(&cr),
                        "credit {cr} for {} out of [{}, {}] (W={total_w}, k={k})",
                        m.instance_id,
                        -max_neg,
                        max_pos
                    );
                }
                cyc.credits = c.credits;
            }
            for m in &cyc.pool.members {
                assert_eq!(picks.get(&m.instance_id).copied().unwrap_or(0), m.weight);
                assert_eq!(cyc.credits[&m.instance_id], 0);
            }
            Ok(())
        });
    }

    fn apply_avoid(base: &Scenario, avoid: &BTreeSet<usize>, mode: u8) -> Scenario {
        let mut sc = base.clone();
        match mode {
            0 => {
                for &i in avoid {
                    let id = sc.pool.members[i].instance_id.clone();
                    sc.limits.insert(
                        id,
                        Limit { until: FUTURE_STR.into(), reason: None, at: PAST_STR.into(), thread: None },
                    );
                }
            }
            1 => {
                if let Some(ps) = sc.caps["providers"].as_array_mut() {
                    for &i in avoid {
                        let id = &sc.pool.members[i].instance_id;
                        if let Some(p) = ps.iter_mut().find(|p| p["providerInstanceId"] == *id) {
                            p["constraints"] = json!(["Provider instance is disabled."]);
                        }
                    }
                }
            }
            _ => {
                sc.pool.members = sc
                    .pool
                    .members
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| !avoid.contains(i))
                    .map(|(_, m)| m)
                    .collect();
            }
        }
        sc
    }

    #[test]
    fn choose_avoid_set_is_monotonic_and_satisfies_iia() {
        prop(45, |u| {
            let sc = gen_scenario(u, false)?;
            let n = sc.pool.members.len();
            let mode = u.int_in_range(0..=2u8)?;

            let mut a1 = BTreeSet::new();
            let mut a2 = BTreeSet::new();
            for i in 0..n {
                match u.int_in_range(0..=2u8)? {
                    0 => {}
                    1 => {
                        a2.insert(i);
                    }
                    _ => {
                        a1.insert(i);
                        a2.insert(i);
                    }
                }
            }

            let sc1 = apply_avoid(&sc, &a1, mode);
            let sc2 = apply_avoid(&sc, &a2, mode);
            let (open1, _, _) = classify_members(&sc1);
            let (open2, _, _) = classify_members(&sc2);
            let r1 = choose(&sc1.inputs());
            let r2 = choose(&sc2.inputs());

            // Feasibility monotonicity: adding exclusions can never make an unsolvable pool solvable.
            if r1.is_err() {
                assert!(r2.is_err(), "superset avoid set succeeded when subset failed");
            }
            if let Ok(ref c1) = r1 {
                assert!(a1.iter().all(|&i| sc.pool.members[i].instance_id != c1.instance_id));
                if mode != 2 {
                    let sk1: BTreeSet<&str> = c1.skipped.iter().map(|s| s.instance_id.as_str()).collect();
                    for &i in &a1 {
                        assert!(sk1.contains(sc.pool.members[i].instance_id.as_str()));
                    }
                }
                // Avoiding the winner forces a different choice or Err.
                let winner_idx = sc.pool.members.iter().position(|m| m.instance_id == c1.instance_id).unwrap();
                let mut a_win = a1.clone();
                a_win.insert(winner_idx);
                let sc_win = apply_avoid(&sc, &a_win, 0);
                if let Ok(cw) = choose(&sc_win.inputs()) {
                    assert_ne!(cw.instance_id, c1.instance_id);
                    assert!(a_win.iter().all(|&i| sc.pool.members[i].instance_id != cw.instance_id));
                }
            }
            if let Ok(ref c2) = r2 {
                assert!(a2.iter().all(|&i| sc.pool.members[i].instance_id != c2.instance_id));
                if mode != 2 {
                    let sk2: BTreeSet<&str> = c2.skipped.iter().map(|s| s.instance_id.as_str()).collect();
                    for &i in &a1 {
                        assert!(sk2.contains(sc.pool.members[i].instance_id.as_str()));
                    }
                }
            }

            // IIA & strategy objective monotonicity when the open/last-resort regime does not flip.
            if let (Ok(c1), Ok(c2)) = (r1, r2)
                && open1.is_empty() == open2.is_empty()
            {
                let idx1 = sc.pool.members.iter().position(|m| m.instance_id == c1.instance_id).unwrap();
                let idx2 = sc.pool.members.iter().position(|m| m.instance_id == c2.instance_id).unwrap();
                if !a2.contains(&idx1) {
                    assert_eq!(c2.instance_id, c1.instance_id, "IIA violated under strategy {}", sc.pool.strategy);
                }
                match sc.pool.strategy.as_str() {
                    "priority" => assert!(idx2 >= idx1),
                    "cheapest" => assert!(sc.pool.members[idx2].cost >= sc.pool.members[idx1].cost),
                    "headroom" => {
                        if let (Some(u1), Some(u2)) = (sc.usage.get(&c1.instance_id), sc.usage.get(&c2.instance_id)) {
                            assert!(u2.left <= u1.left);
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        });
    }

    #[test]
    fn choose_tie_breaking_is_deterministic_and_prefers_lower_load_then_order() {
        prop(40, |u| {
            // Part A: Pure determinism on arbitrary inputs.
            let sc = gen_scenario(u, false)?;
            let r1 = choose(&sc.inputs());
            let r2 = choose(&sc.inputs());
            match (r1, r2) {
                (Ok(a), Ok(b)) => assert_eq!(a, b),
                (Err(a), Err(b)) => assert_eq!(format!("{a:#}"), format!("{b:#}")),
                _ => panic!("choose was non-deterministic"),
            }

            // Part B: Exact tie-breaking on equal (credit + weight): lowest running, then earliest index.
            let mut tie = gen_scenario(u, true)?;
            if tie.pool.members.len() < 2 {
                return Ok(());
            }
            let strat = *u.choose(&["weighted", "cheapest", "headroom"])?;
            tie.pool.strategy = strat.to_string();
            let target_score = u.int_in_range(-50..=50i64)?;
            let shared_cost = *u.choose(COSTS)?;
            let shared_left = *u.choose(&[20.0, 50.0, 80.0])?;
            tie.credits.clear();
            tie.usage.clear();
            tie.running.clear();
            for m in &mut tie.pool.members {
                m.cost = shared_cost;
                tie.credits.insert(m.instance_id.clone(), target_score - m.weight as i64);
                if strat == "headroom" {
                    tie.usage.insert(m.instance_id.clone(), Usage { left: shared_left, resets_at: None });
                }
                tie.running.insert(m.instance_id.clone(), u.int_in_range(0..=5u64)?);
            }
            let min_load = tie.pool.members.iter().map(|m| tie.running[&m.instance_id]).min().unwrap();
            let expected = tie.pool.members.iter().find(|m| tie.running[&m.instance_id] == min_load).unwrap();
            let c = choose(&tie.inputs()).unwrap();
            assert_eq!(c.instance_id, expected.instance_id);

            // Setting a later member to load 0 while all others have load >= 1 forces it to win.
            let target_idx = u.int_in_range(1..=(tie.pool.members.len() - 1))?;
            for (i, m) in tie.pool.members.iter().enumerate() {
                tie.running.insert(m.instance_id.clone(), if i == target_idx { 0 } else { 1 + (i as u64) });
            }
            assert_eq!(choose(&tie.inputs()).unwrap().instance_id, tie.pool.members[target_idx].instance_id);

            // Equal loads across all tied members always fall back to pool.members[0].
            let uniform_load = u.int_in_range(0..=5u64)?;
            for m in &tie.pool.members {
                tie.running.insert(m.instance_id.clone(), uniform_load);
            }
            assert_eq!(choose(&tie.inputs()).unwrap().instance_id, tie.pool.members[0].instance_id);

            // Part C: Priority is invariant to running, credits, weight, and cost.
            let mut prio = sc.clone();
            prio.pool.strategy = "priority".to_string();
            let base = choose(&prio.inputs()).ok().map(|c| c.instance_id);
            for m in &mut prio.pool.members {
                m.weight = u.int_in_range(1..=50)?;
                m.cost = *u.choose(COSTS)?;
                prio.running.insert(m.instance_id.clone(), u.int_in_range(0..=20)?);
                prio.credits.insert(m.instance_id.clone(), u.int_in_range(-500..=500)?);
            }
            let perturbed = choose(&prio.inputs()).ok().map(|c| c.instance_id);
            assert_eq!(base, perturbed);
            Ok(())
        });
    }

    #[test]
    fn choose_falls_back_to_last_resort_and_errors_gracefully_when_exhausted() {
        prop(40, |u| {
            let mut sc = gen_scenario(u, true)?;
            let n = sc.pool.members.len();

            // Part A: Last-resort fallback to held (reserve > 0, usage = None) vs floor (usage <= reserve).
            let held_count = u.int_in_range(1..=n.min(4))?;
            let mut held_ids = BTreeSet::new();
            let mut floor_ids = BTreeSet::new();
            let mut open_candidate: Option<usize> = None;

            for (i, m) in sc.pool.members.iter_mut().enumerate() {
                if i < held_count {
                    m.reserve = Some(*u.choose(&[10.0, 25.0, 50.0, 100.0])?);
                    held_ids.insert(m.instance_id.clone());
                } else if u.arbitrary::<bool>()? {
                    // Usage at or below reserve floor: must never be picked, even as last resort.
                    let reserve = *u.choose(&[20.0, 40.0, 60.0])?;
                    m.reserve = Some(reserve);
                    let left = *u.choose(&[reserve, (reserve - 5.0).max(1.0)])?;
                    sc.usage.insert(m.instance_id.clone(), Usage { left, resets_at: None });
                    floor_ids.insert(m.instance_id.clone());
                } else {
                    // Open member that we saturate via limit/exhaustion/disabled.
                    m.reserve = Some(0.0);
                    open_candidate.get_or_insert(i);
                    match u.int_in_range(0..=2u8)? {
                        0 => {
                            sc.limits.insert(
                                m.instance_id.clone(),
                                Limit { until: FUTURE_STR.into(), reason: None, at: PAST_STR.into(), thread: None },
                            );
                        }
                        1 => {
                            sc.usage.insert(m.instance_id.clone(), Usage { left: 0.0, resets_at: None });
                        }
                        _ => {
                            if let Some(p) = sc.caps["providers"]
                                .as_array_mut()
                                .unwrap()
                                .iter_mut()
                                .find(|p| p["providerInstanceId"] == m.instance_id)
                            {
                                p["constraints"] = json!(["Provider instance is disabled."]);
                            }
                        }
                    }
                }
            }

            let lr = choose(&sc.inputs()).expect("held members must provide last-resort fallback");
            assert!(
                held_ids.contains(&lr.instance_id),
                "expected last resort from {held_ids:?}, got {}",
                lr.instance_id
            );
            assert!(!floor_ids.contains(&lr.instance_id));
            assert!(lr.reason.contains("last resort:"), "{}", lr.reason);
            for fid in &floor_ids {
                assert!(lr.skipped.iter().any(|s| s.instance_id == *fid));
            }

            // Un-saturating a single open member immediately supersedes all last-resort held members.
            if let Some(oi) = open_candidate {
                let oid = sc.pool.members[oi].instance_id.clone();
                sc.limits.remove(&oid);
                sc.usage.remove(&oid);
                if let Some(p) =
                    sc.caps["providers"].as_array_mut().unwrap().iter_mut().find(|p| p["providerInstanceId"] == oid)
                {
                    p["constraints"] = json!([]);
                }
                let recovered = choose(&sc.inputs()).expect("open member must win");
                assert_eq!(recovered.instance_id, oid);
                assert!(!recovered.reason.contains("last resort:"), "{}", recovered.reason);
                for hid in &held_ids {
                    assert!(recovered.skipped.iter().any(|s| s.instance_id == *hid && s.reason.contains("reserve")));
                }
            }

            // Part B: Every member saturated or excluded => graceful Err naming every member.
            let mut ex = gen_scenario(u, true)?;
            for m in &mut ex.pool.members {
                match u.int_in_range(0..=5u8)? {
                    0 => {
                        ex.limits.insert(
                            m.instance_id.clone(),
                            Limit { until: FUTURE_STR.into(), reason: None, at: PAST_STR.into(), thread: None },
                        );
                    }
                    1 => {
                        let resets_at = if u.arbitrary::<bool>()? { Some(FUTURE_STR.into()) } else { None };
                        ex.usage.insert(m.instance_id.clone(), Usage { left: 0.0, resets_at });
                    }
                    2 => {
                        m.reserve = Some(30.0);
                        ex.usage.insert(m.instance_id.clone(), Usage { left: 20.0, resets_at: None });
                    }
                    3 => {
                        let p = ex.caps["providers"]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .find(|p| p["providerInstanceId"] == m.instance_id)
                            .unwrap();
                        p["constraints"] = json!(["Provider instance is disabled."]);
                    }
                    4 => {
                        let p = ex.caps["providers"]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .find(|p| p["providerInstanceId"] == m.instance_id)
                            .unwrap();
                        p["constraints"] = json!(["Maintenance window"]);
                    }
                    _ => {
                        let p = ex.caps["providers"]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .find(|p| p["providerInstanceId"] == m.instance_id)
                            .unwrap();
                        p["models"] = json!([]);
                    }
                }
            }
            let err = format!("{:#}", choose(&ex.inputs()).expect_err("all excluded must error"));
            assert!(err.contains("pool test-pool has no member that can run"), "{err}");
            for m in &ex.pool.members {
                assert!(err.contains(&m.instance_id), "missing {} in {err}", m.instance_id);
            }
            Ok(())
        });
    }
}
