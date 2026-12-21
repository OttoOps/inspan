pub use inspan_core::pools::*;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, anyhow, bail};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::capabilities::Tagger;
use crate::clock::{iso, local_clock, local_datetime, parse_ts, plus_minutes};
use crate::config::Config;
use crate::family::model_family;
use crate::harness::{ListThreads, ReadThread, Thread, View, to_json};
use crate::slots::{Side, avoid_set, phrase};
use crate::store::Store;
use crate::usage::{Readings, Usage, UsageSource, next_read};
use crate::wf::{ACTIVE, Wf};

#[derive(Clone, Copy, Debug)]
struct Ask<'a> {
    avoid: Option<Avoid<'a>>,
    drivers: &'a [String],
    families: &'a [String],
    needs: &'a [String],
}

#[derive(Default)]
struct CapsMemo {
    next: u64,
    entries: BTreeMap<Option<String>, (u64, std::result::Result<Value, String>)>,
}

tokio::task_local! {
    static CAPS_MEMO: RefCell<CapsMemo>;
}

pub(crate) async fn with_caps_memo<F: Future>(read: F) -> F::Output {
    if CAPS_MEMO.try_with(|_| ()).is_ok() {
        return read.await;
    }
    CAPS_MEMO.scope(RefCell::new(CapsMemo::default()), read).await
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Avoid<'a> {
    pub instance: &'a str,
    pub why: &'a str,
    pub model: Option<&'a str>,
    pub tags: Option<&'a [String]>,
}

pub struct Planned<'a> {
    choice: Choice,
    pub candidates: Vec<Side>,
    credits: BTreeMap<String, i64>,
    pool: PoolConfig,
    tags: Vec<String>,
    _guard: Option<tokio::sync::MutexGuard<'a, ()>>,
}

pub(crate) struct HeldPick {
    picked: Picked,
    store: Arc<Store>,
    held: AtomicBool,
}

impl HeldPick {
    pub(crate) fn keep(&self) {
        self.held.store(false, Ordering::Release);
    }
}

impl Deref for HeldPick {
    type Target = Picked;

    fn deref(&self) -> &Picked {
        &self.picked
    }
}

impl Drop for HeldPick {
    fn drop(&mut self) {
        if !self.held.load(Ordering::Acquire) {
            return;
        }
        let p = &self.picked;
        match self.store.pick_rollback(p.seq, &p.pool, &p.debit) {
            Ok(true) => {
                tracing::info!(pool = %p.pool, "pick {} on {} launched nothing, rolled back", p.seq, p.instance_id)
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(pool = %p.pool, "rolling back pick {} on {} failed: {e:#}", p.seq, p.instance_id),
        }
    }
}

impl Wf {
    pub(crate) fn pool(&self, name: &str) -> Result<PoolConfig> {
        pool_in(&self.config(), name)
    }

    pub fn set_usage_source(&self, source: Option<Arc<dyn UsageSource>>) {
        *self.usage.lock().unwrap_or_else(|e| e.into_inner()) = source;
    }

    pub(crate) async fn current_usage_of(&self, instances: &[String]) -> BTreeMap<String, Usage> {
        current(self.usage_of(instances).await, self.clock.now())
    }

    pub(crate) async fn usage_of(&self, instances: &[String]) -> BTreeMap<String, Usage> {
        let readings = self.readings_of(instances).await;
        self.note_unread(instances, &readings, self.clock.now());
        readings.usage
    }

    pub(crate) async fn readings_of(&self, instances: &[String]) -> Readings {
        let source = self.usage.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let readings = match source {
            None => Readings::default(),
            Some(source) => source.usage(instances).await.unwrap_or_else(|e| {
                let why = format!("the usage source did not answer: {e:#}");
                let unread = instances.iter().map(|id| (id.clone(), why.clone())).collect();
                Readings { usage: BTreeMap::new(), unread, seen: BTreeMap::new() }
            }),
        };
        let done = next_read();
        Readings {
            seen: instances.iter().map(|id| (id.clone(), readings.seen.get(id).copied().unwrap_or(done))).collect(),
            ..readings
        }
    }

    /// `seen` orders observations, so a pick that waited on the pool lock cannot
    /// overwrite what a later read already logged.
    pub(crate) fn note_unread(&self, instances: &[String], readings: &Readings, now: Timestamp) {
        if self.usage.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return;
        }
        let config = self.config();
        let mut noted = self.unread_noted.lock().unwrap_or_else(|e| e.into_inner());
        for id in instances {
            let why = match readings.usage.get(id) {
                Some(u) => u
                    .resets_at
                    .as_deref()
                    .filter(|r| parse_ts(r).is_some_and(|r| r <= now))
                    .map(|r| format!("its reading's window reset at {}, and no newer reading came", local_clock(r))),
                None => Some(
                    readings.unread.get(id).cloned().unwrap_or_else(|| "the usage source returned no reading".into()),
                ),
            };
            let seq = readings.seen[id];
            let seen = noted.entry(id.clone()).or_insert((seq, None));
            if seen.0 > seq {
                continue;
            }
            seen.0 = seq;
            let Some(why) = why else {
                if seen.1.take().is_some() {
                    tracing::info!("usage of {id} read again");
                }
                continue;
            };
            let held: Vec<String> = config
                .pools
                .iter()
                .flat_map(|(name, p)| p.members.iter().map(move |m| (name, m)))
                .filter(|(_, m)| m.instance_id == *id)
                .map(|(name, m)| (name, m.reserve_in(&config.instances).percent))
                .filter(|(_, r)| *r > 0.0)
                .map(|(name, r)| format!("{r}% in pool {name}"))
                .collect();
            let line = if held.is_empty() {
                format!("usage of {id} not read, picking without it: {why}")
            } else {
                format!(
                    "usage of {id} not read, so its reserve ({}) holds it until every other member is out: {why}",
                    held.join(", ")
                )
            };
            if seen.1.as_ref() != Some(&line) {
                tracing::warn!("{line}");
                seen.1 = Some(line);
            }
        }
    }

    pub(crate) fn instance_settings(&self) -> Value {
        let source = self.usage.lock().unwrap_or_else(|e| e.into_inner()).clone();
        source.map_or(Value::Null, |s| s.instance_settings())
    }

    pub(crate) async fn capabilities(&self, model: Option<&str>) -> Result<Value> {
        self.capabilities_seq(model).await.map(|(_, v)| v)
    }

    async fn capabilities_seq(&self, model: Option<&str>) -> Result<(u64, Value)> {
        let key = model.map(String::from);
        if let Ok(Some((seq, hit))) = CAPS_MEMO.try_with(|m| m.borrow().entries.get(&key).cloned()) {
            return hit.map(|v| (seq, v)).map_err(anyhow::Error::msg);
        }
        self.capabilities_fresh_seq(model).await
    }

    pub(crate) async fn capabilities_fresh(&self, model: Option<&str>) -> Result<Value> {
        self.capabilities_fresh_seq(model).await.map(|(_, v)| v)
    }

    async fn capabilities_fresh_seq(&self, model: Option<&str>) -> Result<(u64, Value)> {
        let key = model.map(String::from);
        let res = self.harness().capabilities(model).await.map(|c| to_json(&c));
        let cached = res.as_ref().cloned().map_err(|e| format!("{e:#}"));
        let seq = CAPS_MEMO
            .try_with(|m| {
                let mut memo = m.borrow_mut();
                memo.next += 1;
                let seq = memo.next;
                memo.entries.insert(key, (seq, cached));
                seq
            })
            .unwrap_or(0);
        Ok((seq, res?))
    }

    fn newer_memo_caps(&self, after_seq: u64) -> Vec<Value> {
        CAPS_MEMO
            .try_with(|m| {
                let mut newer: Vec<(u64, Value)> = m
                    .borrow()
                    .entries
                    .values()
                    .filter(|(seq, _)| *seq > after_seq)
                    .filter_map(|(seq, res)| res.as_ref().ok().map(|v| (*seq, v.clone())))
                    .collect();
                newer.sort_by_key(|(seq, _)| *seq);
                newer.into_iter().map(|(_, v)| v).collect()
            })
            .unwrap_or_default()
    }

    async fn pool_capabilities(&self, pool: &PoolConfig) -> Result<Value> {
        self.read_pool_capabilities(pool, false).await
    }

    async fn read_pool_capabilities(&self, pool: &PoolConfig, require_base: bool) -> Result<Value> {
        let models: BTreeSet<&str> = pool.members.iter().map(|m| pool.model_of(m)).collect();
        let mut fetched: Vec<(u64, Value)> = Vec::with_capacity(models.len());
        for model in models {
            fetched.push(self.capabilities_seq(Some(model)).await?);
        }
        fetched.sort_by_key(|(seq, _)| *seq);
        let max_seq = fetched.last().map(|(seq, _)| *seq).unwrap_or(0);
        let mut merged: Option<Value> = None;
        for (_, caps) in fetched {
            match merged.as_mut() {
                None => merged = Some(caps),
                Some(all) => crate::slots::merge_caps(all, &caps),
            }
        }
        let mut merged = merged.ok_or_else(|| anyhow!("pool has no members"))?;
        for newer in self.newer_memo_caps(max_seq) {
            crate::slots::merge_caps(&mut merged, &newer);
        }
        let missing = pool.members.iter().any(|m| {
            let model = pool.model_of(m);
            provider(&merged, &m.instance_id)
                .is_none_or(|p| !crate::slots::provider_disabled(p) && !lists_model(p, model))
        });
        if missing {
            match self.capabilities_fresh(None).await {
                Ok(base) => crate::slots::merge_caps(&mut merged, &base),
                Err(e) if require_base => return Err(e),
                Err(_) => {}
            }
        }
        Ok(merged)
    }

    pub(crate) async fn threads_with(&self, statuses: &[&str]) -> Result<Vec<Thread>> {
        self.list_all_threads(statuses, false).await
    }

    async fn list_all_threads(&self, statuses: &[&str], include_subagents: bool) -> Result<Vec<Thread>> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut query = ListThreads {
            statuses: statuses.iter().map(|s| s.to_string()).collect(),
            limit: Some(THREAD_PAGE),
            include_subagents,
            ..ListThreads::default()
        };
        loop {
            let page = self.harness().list_threads(&query).await?;
            let empty = page.items.is_empty();
            out.extend(page.items);
            let forward = |c: &str| match (query.cursor.as_deref().map(str::parse::<u64>), c.parse::<u64>()) {
                (Some(Ok(prev)), Ok(next)) => next > prev,
                _ => true,
            };
            match page.next_cursor {
                Some(c) if !empty && forward(&c) && seen.insert(c.clone()) => query.cursor = Some(c),
                _ => break,
            }
        }
        Ok(out)
    }

    pub(crate) async fn running_by_instance(&self) -> Result<BTreeMap<String, u64>> {
        let mut out = BTreeMap::new();
        for t in self.threads_with(ACTIVE).await? {
            if let Some(id) = t.provider_instance_id {
                *out.entry(id).or_default() += 1;
            }
        }
        Ok(out)
    }

    pub async fn check_pools(&self) -> Result<()> {
        let config = self.config();
        if config.pools.is_empty() {
            return Ok(());
        }
        let caps = match self.capabilities(None).await {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(
                    "pools not checked at start, T3 did not answer ({}); each pick checks them",
                    self.t3.redact(format!("{e:#}"))
                );
                return Ok(());
            }
        };
        for (name, pool) in &config.pools {
            check_members(name, pool, &caps)?;
        }
        Ok(())
    }

    pub async fn pick(&self, name: &str) -> Result<Picked> {
        self.pick_avoiding(name, None).await
    }

    pub async fn pick_unlike(&self, name: &str, avoid_drivers: &[String], avoid_families: &[String]) -> Result<Picked> {
        self.pick_with(name, avoid_drivers, avoid_families, &[]).await
    }

    pub async fn pick_with(
        &self,
        name: &str,
        avoid_drivers: &[String],
        avoid_families: &[String],
        needs: &[String],
    ) -> Result<Picked> {
        let drivers = avoid_set(avoid_drivers.iter().cloned(), false);
        let families = avoid_set(avoid_families.iter().cloned(), true);
        let ask = Ask { avoid: None, drivers: &drivers, families: &families, needs };
        self.pick_from(name, ask).await
    }

    pub(crate) async fn pick_avoiding(&self, name: &str, avoid: Option<Avoid<'_>>) -> Result<Picked> {
        self.pick_from(name, Ask { avoid, drivers: &[], families: &[], needs: &[] }).await
    }

    pub(crate) async fn could_pick_with(
        &self,
        name: &str,
        avoid_drivers: &[String],
        avoid_families: &[String],
        needs: &[String],
    ) -> Result<()> {
        self.plan_sides(name, avoid_drivers, avoid_families, needs).await.map(|_| ())
    }

    pub(crate) async fn plan_sides(
        &self,
        name: &str,
        avoid_drivers: &[String],
        avoid_families: &[String],
        needs: &[String],
    ) -> Result<Vec<Side>> {
        let ask = Ask { avoid: None, drivers: avoid_drivers, families: avoid_families, needs };
        self.plan(name, ask, false).await.map(|p| p.candidates)
    }

    async fn pick_from(&self, name: &str, ask: Ask<'_>) -> Result<Picked> {
        let Planned { choice: c, credits, pool, tags, _guard, .. } = self.plan(name, ask, true).await?;
        let debit = debit_of(&c, &credits);
        let seq = self.store.pick_add(&pick_record(name, &pool, &c, tags, self.now())?, &debit)?;
        Ok(Picked::new(name, c, seq, debit))
    }

    pub(crate) async fn pool_accepts_selection(&self, name: &str, selection: &Value) -> Result<bool> {
        let Some(pool) = self.config().pools.get(name).cloned() else { return Ok(false) };
        let caps = self.read_pool_capabilities(&pool, true).await?;
        if check_members(name, &pool, &caps).is_err() {
            return Ok(false);
        }
        let Some(id) = selection["instanceId"].as_str() else { return Ok(false) };
        let Some(provider) = crate::slots::provider_by_id(&caps, id) else { return Ok(false) };
        Ok(pool.members.iter().any(|m| {
            let model = pool.model_of(m);
            m.instance_id == id
                && member_unready(&pool, m, provider).is_none()
                && effort_options(model, pool.effort_of(m), provider)
                    .is_some_and(|options| model_selection(id, model, &options) == *selection)
        }))
    }

    pub(crate) async fn pool_with_caps(&self, name: &str) -> Result<(PoolConfig, Value)> {
        self.pool_with_caps_in(&self.config(), name).await
    }

    async fn pool_with_caps_in(&self, config: &Config, name: &str) -> Result<(PoolConfig, Value)> {
        let pool = pool_in(config, name)?;
        let caps = self.pool_capabilities(&pool).await?;
        check_members(name, &pool, &caps)?;
        Ok((pool, caps))
    }

    async fn plan(&self, name: &str, ask: Ask<'_>, lock: bool) -> Result<Planned<'_>> {
        let Ask { avoid, drivers: avoid_drivers, families: avoid_families, needs } = ask;
        let snapshot = self.config();
        let tagger = Tagger::new(&snapshot);
        let (mut pool, caps) = self.pool_with_caps_in(&snapshot, name).await?;
        let mut avoided = Vec::new();
        if !needs.is_empty() {
            let config = pool.clone();
            pool.members.retain(|m| {
                let miss = tagger.of_member(&config, m).missing(needs);
                if !miss.is_empty() {
                    avoided.push(Skipped {
                        instance_id: m.instance_id.clone(),
                        reason: format!("lacks {}", miss.join(", ")),
                    });
                }
                miss.is_empty()
            });
            if pool.members.is_empty() {
                return Err(NoMember(format!("pool {name} has no member with {}", needs.join(", "))).into());
            }
        }
        if !avoid_families.is_empty() || !avoid_drivers.is_empty() {
            let config = pool.clone();
            pool.members.retain(|m| {
                let driver = provider(&caps, &m.instance_id).and_then(|p| p["driverKind"].as_str());
                let reason = match (avoid_families.is_empty(), model_family(config.model_of(m))) {
                    (false, Some(family)) => avoid_families.iter().any(|f| f == family).then_some(SAME_FAMILY),
                    _ => driver.is_some_and(|d| avoid_drivers.iter().any(|x| x == d)).then_some(SAME_DRIVER),
                };
                avoided.extend(reason.map(|r| Skipped { instance_id: m.instance_id.clone(), reason: r.into() }));
                reason.is_none()
            });
            if pool.members.is_empty() {
                let families = match avoid_families {
                    [one] => format!("the {one} model family"),
                    many => format!("the {} model families", phrase(many)),
                };
                let drivers = match avoid_drivers {
                    [one] => format!("the {one} driver"),
                    many => format!("the {} drivers", phrase(many)),
                };
                let why = match (avoid_families, avoid_drivers) {
                    ([one], []) => format!("pool {name} has no member outside the {one} model family, the caller's"),
                    (_, []) => format!("pool {name} has no member outside {families}"),
                    ([], [one]) => {
                        format!("pool {name} has no member that is not a {one} instance, the caller's driver")
                    }
                    ([], many) => format!("pool {name} has no member that is not a {} instance", many.join(" or ")),
                    _ => format!("pool {name} has no member unlike the caller ({families}, {drivers})"),
                };
                return Err(NoMember(why).into());
            }
        }
        if let Some(Avoid { instance: id, why, model, tags: kept }) = avoid {
            let driver_of = |i: &str| provider(&caps, i).and_then(|p| p["driverKind"].as_str()).map(String::from);
            let driver = driver_of(id);
            let family = model.and_then(model_family).or_else(|| {
                pool.members.iter().find(|m| m.instance_id == id).and_then(|m| model_family(pool.model_of(m)))
            });
            let config = pool.clone();
            let held = kept.map(<[String]>::to_vec).or_else(|| {
                config.members.iter().find(|m| m.instance_id == id).map(|m| tagger.of_member(&config, m).tags)
            });
            pool.members.retain(|m| {
                let lost = held.as_deref().map(|h| tagger.of_member(&config, m).missing(h)).unwrap_or_default();
                let reason = if m.instance_id == id {
                    Some(why.to_string())
                } else if !lost.is_empty() {
                    Some(format!("lacks {}, which {id} has", lost.join(", ")))
                } else {
                    let d = driver_of(&m.instance_id);
                    let f = model_family(config.model_of(m));
                    match (driver.as_ref().filter(|want| d.as_ref() != Some(want)), family.zip(f)) {
                        (Some(want), _) => Some(format!(
                            "is a {} instance, not {want} like the thread",
                            d.as_deref().unwrap_or("unknown")
                        )),
                        (None, Some((want, f))) if want != f => {
                            Some(format!("runs a {f} model, not {want} like the thread"))
                        }
                        _ => None,
                    }
                };
                let keep = reason.is_none();
                avoided.extend(reason.map(|reason| Skipped { instance_id: m.instance_id.clone(), reason }));
                keep
            });
            if pool.members.is_empty() {
                let like = driver.map(|d| format!(" that is a {d} instance")).unwrap_or_default();
                bail!("pool {name} has no member other than {id}{like}");
            }
        }
        let running = match pool.strategy.as_str() {
            _ if !lock => BTreeMap::new(),
            "priority" => BTreeMap::new(),
            _ => self.running_by_instance().await?,
        };
        let ids: Vec<String> = pool.members.iter().map(|m| m.instance_id.clone()).collect();
        let readings = self.readings_of(&ids).await;
        let guard = if lock { Some(self.pool_lock.lock().await) } else { None };
        let limits = self.store.limits()?;
        let credits = self.store.pool_credits(name)?;
        let now = self.clock.now();
        self.note_unread(&ids, &readings, now);
        let usage = current(readings.usage, now);
        let config = &snapshot;
        let (mut c, candidates) = choose_with(
            &Inputs {
                name,
                pool: &pool,
                caps: &caps,
                instances: &config.instances,
                running: &running,
                limits: &limits,
                usage: &usage,
                credits: &credits,
                now,
            },
            avoid_families,
            avoid_drivers,
        )?;
        for s in avoided {
            let join = if c.skipped.is_empty() { "; skipped" } else { "," };
            c.reason = format!("{}{join} {} {}", c.reason, s.instance_id, s.reason);
            c.skipped.push(s);
        }
        let tags = pool
            .members
            .iter()
            .find(|m| m.instance_id == c.instance_id)
            .map(|m| tagger.of_member(&pool, m).tags)
            .unwrap_or_default();
        Ok(Planned { choice: c, candidates, credits, pool, tags, _guard: guard })
    }

    pub(crate) fn hold(&self, picked: Picked) -> HeldPick {
        HeldPick { picked, store: self.store.clone(), held: AtomicBool::new(true) }
    }

    pub fn picked(&self, seq: i64, thread: &str) -> Result<Value> {
        let thread = thread.trim();
        if thread.is_empty() {
            bail!("wf.picked: empty thread");
        }
        let p =
            self.store.pick_get(seq)?.ok_or_else(|| anyhow!("wf.picked: no pick {seq}; pass the pick from wf.pick"))?;
        match p.thread.as_deref() {
            Some(t) if t != thread => {
                bail!("wf.picked: pick {seq} already launched thread {t}; pick again for another launch")
            }
            Some(_) => {}
            None => self.store.pick_bind(seq, p.handle.as_deref(), thread, None)?,
        }
        Ok(json!({"pick": seq, "pool": p.pool, "instanceId": p.instance_id, "thread": thread}))
    }

    pub(crate) fn members(config: &Config) -> BTreeSet<String> {
        config.pools.values().flat_map(|p| p.members.iter().map(|m| m.instance_id.clone())).collect()
    }

    async fn stopped_on_limit(&self, t: &Thread, thread: &str, run: &str) -> Result<bool> {
        let read = ReadThread {
            thread_id: thread.into(),
            view: Some(View::Activity),
            before_position: Some(t.item_count.unwrap_or(LAST_POSITION)),
            limit: Some(STOP_ITEMS),
            max_chars_per_item: Some(300),
            ..ReadThread::default()
        };
        let r = self.harness().read_thread(&read).await?;
        Ok(r.items
            .iter()
            .any(|i| i.kind == "error" && i.title.as_deref() == Some(LIMIT_TITLE) && i.run_id.as_deref() == Some(run)))
    }

    async fn run_stop(&self, t: &Thread, run: &str) -> Result<LimitStop> {
        if let Some(s) = self.store.limit_stop(&t.id, run)? {
            return Ok(s);
        }
        let now = self.clock.now();
        let limit = self.stopped_on_limit(t, &t.id, run).await?;
        let hold = self.config().limit_hold_minutes;
        let (until, how) = match snooze_until(t) {
            _ if !limit => (None, None),
            Some(u) => (Some(u), Some("reset time from T3's limit snooze".to_string())),
            None => (Some(iso(plus_minutes(now, hold as f64))), Some(format!("reset time unknown, held {hold} min"))),
        };
        let s = LimitStop { limit, seen_at: iso(now), until, how };
        self.store.limit_stop_put(&t.id, run, &s)?;
        Ok(s)
    }

    pub(crate) async fn limited_until(&self, t: &Thread) -> Result<Option<String>> {
        let now = self.clock.now();
        let limits = self.store.limits()?;
        if let Some(l) = t.provider_instance_id.as_deref().and_then(|i| active_limit(&limits, i, now)) {
            return Ok(Some(l.until.clone()));
        }
        let Some(run) = t.latest_run_id.as_deref().filter(|_| t.status == "failed") else { return Ok(None) };
        let stop = match self.store.limit_stop(&t.id, run)? {
            Some(s) => s,
            None if self.mins(t.updated_at.as_deref()).is_none_or(|m| m > LOOKBACK_MINUTES) => return Ok(None),
            None => self.run_stop(t, run).await?,
        };
        Ok(stop.until.filter(|u| stop.limit && parse_ts(u).is_some_and(|u| u > now)))
    }

    async fn limit_from_thread(&self, t: &Thread, members: &BTreeSet<String>) -> Result<Option<(String, Limit)>> {
        let Some(instance) = t.provider_instance_id.as_deref().filter(|i| members.contains(*i)) else {
            return Ok(None);
        };
        let (thread, Some(run)) = (t.id.as_str(), t.latest_run_id.as_deref()) else {
            return Ok(None);
        };
        if self.mins(t.updated_at.as_deref()).is_none_or(|m| m > LOOKBACK_MINUTES) {
            return Ok(None);
        }
        let now = self.clock.now();
        let stop = self.run_stop(t, run).await?;
        let (Some(until), Some(how)) = (stop.until, stop.how) else {
            return Ok(None);
        };
        if parse_ts(&until).is_none_or(|u| u <= now) {
            return Ok(None);
        }
        let title = t.title.as_deref().filter(|s| !s.is_empty()).unwrap_or(thread);
        let limit = Limit {
            until,
            reason: Some(format!("usage limit on thread {title}; {how}")),
            at: iso(now),
            thread: Some(thread.to_string()),
        };
        Ok(Some((instance.to_string(), limit)))
    }

    pub async fn mark_limits(&self) -> Result<Vec<String>> {
        let config = self.config();
        let mut members = Self::members(&config);
        members.extend(self.store.picks(crate::panel::UNPOOLED, UNPOOLED_SCAN)?.into_iter().map(|p| p.instance_id));
        if members.is_empty() {
            return Ok(Vec::new());
        }
        let mut want: BTreeMap<String, Limit> = BTreeMap::new();
        let mut keep = |id: String, l: Limit| match want.get(&id) {
            Some(w) if !later(&l.until, &w.until) => {}
            _ => {
                want.insert(id, l);
            }
        };
        let failed = self.list_all_threads(&["failed"], true).await?;
        for t in &failed {
            match self.limit_from_thread(t, &members).await {
                Ok(Some((id, l))) => keep(id, l),
                Ok(None) => {}
                Err(e) => tracing::warn!("limit check skipped thread {}: {}", t.id, self.t3.redact(format!("{e:#}"))),
            }
        }
        let ids: Vec<String> = members.iter().cloned().collect();
        let usage = self.usage_of(&ids).await;
        let now = self.clock.now();
        for (id, u) in current(usage, now) {
            if let Some(until) = u.resets_at.filter(|r| u.left <= 0.0 && parse_ts(r).is_some_and(|r| r > now)) {
                let reason = Some("the usage source reports no usage left".to_string());
                keep(id, Limit { until, reason, at: iso(now), thread: None });
            }
        }
        let mut actions = Vec::new();
        let _g = self.pool_lock.lock().await;
        let stored = self.store.limits()?;
        for (id, l) in &stored {
            if active_limit(&stored, id, now).is_none() {
                self.store.limit_clear(id)?;
                actions.push(format!("limit cleared {id}, reset {} passed", local_clock(&l.until)));
            }
        }
        for (id, l) in want {
            let replace = active_limit(&stored, &id, now).is_none_or(|s| later(&l.until, &s.until));
            if replace {
                actions.push(format!("limited {id} until {}", local_clock(&l.until)));
                self.store.limit_set(&id, &l)?;
            }
        }
        drop(_g);
        let top: Vec<Thread> =
            failed.into_iter().filter(|t| t.relationship_to_parent.as_deref() != Some(SUBAGENT)).collect();
        actions.extend(self.offer_moves(&top).await);
        if !actions.is_empty() {
            self.changed();
        }
        Ok(actions)
    }

    pub async fn pools(&self) -> Result<Value> {
        let running = self.running_by_instance().await;
        let limits = self.store.limits()?;
        let config = self.config();
        let reported = self.usage_of(&Self::members(&config).into_iter().collect::<Vec<_>>()).await;
        let mut out = Vec::new();
        for (name, pool) in &config.pools {
            out.push(self.pool_entry(name, pool, &running, &limits, &reported).await?);
        }
        Ok(Value::Array(out))
    }

    pub(crate) async fn pool_entry(
        &self,
        name: &str,
        pool: &PoolConfig,
        running: &Result<BTreeMap<String, u64>>,
        limits: &BTreeMap<String, Limit>,
        reported: &BTreeMap<String, Usage>,
    ) -> Result<Value> {
        let caps = match running {
            Ok(_) => self.pool_capabilities(pool).await,
            Err(e) => Err(anyhow!("{e:#}")),
        };
        let now = self.clock.now();
        let usage = current(reported.clone(), now);
        let error = match &caps {
            Ok(c) => check_members(name, pool, c).err().map(|e| format!("{e:#}")),
            Err(e) => Some(format!("T3 did not answer: {e:#}")),
        };
        let config = self.config();
        let warnings = match (&caps, &error) {
            (Ok(c), None) => sole_warnings(pool, &config.instances, c),
            _ => Vec::new(),
        };
        let stats = self.store.pick_stats(name)?;
        let members: Vec<Value> = pool
            .members
            .iter()
            .map(|m| {
                let limit = active_limit(limits, &m.instance_id, now);
                let left = usage.get(&m.instance_id);
                let p = caps.as_ref().ok().and_then(|c| provider(c, &m.instance_id));
                let state = match (p, limit) {
                    (Some(p), _) if error.is_none() => Some(member_state(pool, m, p, limit, left)),
                    (_, Some(l)) => Some(State::Limited(l.until.clone())),
                    _ => None,
                };
                let (picks, last) = stats.get(&m.instance_id).cloned().unwrap_or((0, None));
                let driver = p.and_then(|p| p["driverKind"].as_str()).or(pool.driver.as_deref());
                let reserve = m.reserve_in(&config.instances);
                json!({
                    "instanceId": m.instance_id,
                    "driver": driver,
                    "model": pool.model_of(m),
                    "effort": pool.effort_of(m),
                    "weight": m.weight,
                    "reserve": reserve.percent,
                    "reserveInherited": reserve.inherited,
                    "cost": m.cost,
                    "state": state.as_ref().map_or("unknown", State::name),
                    "reason": state.as_ref().and_then(|s| s.why(pool, m)),
                    "limitedUntil": limit.map(|l| l.until.clone()),
                    "limitedUntilLocal": limit.map(|l| local_clock(&l.until)),
                    "limitReason": limit.and_then(|l| l.reason.clone()),
                    "usageLeft": left.map(|u| u.left),
                    "usageResetsAt": left.and_then(|u| u.resets_at.clone()),
                    "usageResetsAtLocal": left.and_then(|u| u.resets_at.as_deref()).and_then(parse_ts).map(local_datetime),
                    "running": running.as_ref().ok().map(|r| r.get(&m.instance_id).copied().unwrap_or(0)),
                    "picks": picks,
                    "lastPick": last,
                    "lastPickLocal": last.as_deref().map(local_clock),
                })
            })
            .collect();
        Ok(json!({
            "pool": name,
            "mixed": pool.mixed,
            "driver": pool.driver,
            "model": pool.model,
            "effort": pool.effort,
            "strategy": pool.strategy,
            "moveOnLimit": pool.move_on_limit,
            "error": error,
            "warnings": warnings,
            "members": members,
        }))
    }
}
