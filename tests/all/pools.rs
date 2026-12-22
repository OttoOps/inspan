use crate::common::*;
use inspan::board::{BOARD, DispatchArgs, LaunchArgs};
use inspan::clock::local_clock;
use inspan::config::Config;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

use inspan::app::App;
use inspan::fake::{
    Failure, FakeUsage, Gate, LimitedHarness, Rule, disabled_provider, project, provider, thread, usage_limit_item,
};
use inspan::harness::Features;
use inspan::pools::{Inputs, PoolConfig, PoolMember, Reserve, choose};
use inspan::store::{Limit, Store};
use inspan::usage::Usage;

const OPUS: &str = "claude-opus-5-5";

fn config(strategy: &str, members: Value, board_pool: bool) -> Config {
    let mut c = json!({"pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "effort": "high",
                                          "strategy": strategy, "members": members}}});
    if board_pool {
        c["board"] = json!({"pool": "opus", "askPool": "opus"});
    }
    Config::from_value(c).unwrap()
}

fn pooled(strategy: &str, members: Value) -> H {
    pooled_on(config(strategy, members, true))
}

fn pooled_on(c: Config) -> H {
    let h = H::build(Vec::new(), c);
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS, "claude-haiku-5-5"]),
        provider("claude-b", "claudeAgent", &[OPUS]),
        provider("claude-c", "claudeAgent", &["claude-haiku-5-5"]),
        disabled_provider("claude-off", "claudeAgent"),
        provider("codex", "codex", &["gpt-6-astra"]),
    ]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h
}

fn two(wa: u32, wb: u32) -> Value {
    json!([{"instanceId": "claude-a", "weight": wa}, {"instanceId": "claude-b", "weight": wb}])
}

async fn launch(h: &H, n: u64) -> Value {
    let out = h.exec(&format!("async () => wf.launchTicket({{ issue: 'acme/widgets#{n}' }})")).await;
    result(&out)
}

async fn launches(h: &H, from: u64, count: u64) -> Vec<String> {
    let mut out = Vec::new();
    for n in from..from + count {
        out.push(launch(h, n).await["instanceId"].as_str().unwrap().to_string());
    }
    out
}

fn tally(picks: &[String], id: &str) -> usize {
    picks.iter().filter(|p| *p == id).count()
}

fn limit(h: &H, id: &str, until: &str) {
    h.app
        .store
        .limit_set(id, &Limit { until: until.into(), reason: Some("usage limit".into()), at: T0.into(), thread: None })
        .unwrap();
}

async fn pick(h: &H) -> Value {
    result(&h.exec("async () => wf.pick({ pool: 'opus' })").await)
}

#[tokio::test]
async fn weighted_one_to_one_splits_evenly_and_repeats_from_the_same_state() {
    let first = pooled("weighted", two(1, 1));
    let a = launches(&first, 1, 8).await;
    assert_eq!((tally(&a, "claude-a"), tally(&a, "claude-b")), (4, 4), "{a:?}");
    let second = pooled("weighted", two(1, 1));
    assert_eq!(launches(&second, 1, 8).await, a);
    let l = &first.fake.launched()[0];
    assert_eq!(
        l["modelSelection"],
        json!({"instanceId": a[0], "model": OPUS, "options": [{"id": "effort", "value": "high"}]})
    );
}

#[tokio::test]
async fn weights_three_to_one_lean_toward_the_heavier_member() {
    let h = pooled("weighted", two(1, 3));
    let picks = launches(&h, 1, 8).await;
    assert_eq!((tally(&picks, "claude-a"), tally(&picks, "claude-b")), (2, 6), "{picks:?}");
}

#[tokio::test]
async fn priority_fills_the_first_member_until_it_is_out() {
    let h = pooled("priority", two(1, 1));
    assert_eq!(launches(&h, 1, 3).await, ["claude-a"; 3]);
    limit(&h, "claude-a", "2026-11-17T21:00:00Z");
    let r = launch(&h, 4).await;
    assert_eq!(r["instanceId"], "claude-b");
    let reason = r["reason"].as_str().unwrap();
    assert!(reason.starts_with(&format!("claudeAgent {OPUS}, effort high; priority")), "{reason}");
    assert!(reason.contains(&format!("claude-a limited until {}", local_clock("2026-11-17T21:00:00Z"))), "{reason}");
}

#[tokio::test]
async fn a_priority_pick_reads_no_thread_counts() {
    let h = pooled("priority", two(1, 1));
    assert_eq!(pick(&h).await["instanceId"], "claude-a");
    assert!(!h.fake.calls().iter().any(|c| c == "t3_thread_list"), "{:?}", h.fake.calls());
}

#[tokio::test]
async fn a_limited_member_is_skipped_and_named_with_its_reset_time() {
    let h = pooled("weighted", two(1, 1));
    limit(&h, "claude-a", "2026-11-17T21:00:00Z");
    let picks = launches(&h, 1, 4).await;
    assert_eq!(picks, ["claude-b"; 4]);
    let r = pick(&h).await;
    let reason = r["reason"].as_str().unwrap();
    let until = local_clock("2026-11-17T21:00:00Z");
    assert!(reason.contains(&format!("claude-a limited until {until}")), "{reason}");
    assert_eq!(r["skipped"], json!([{"instanceId": "claude-a", "reason": format!("limited until {until}")}]));
    h.clock.set("2026-11-17T21:00:01Z");
    assert_eq!(pick(&h).await["instanceId"], "claude-a");
}

#[tokio::test]
async fn every_member_out_fails_with_an_error_card_and_launches_nothing() {
    let h = pooled(
        "weighted",
        json!([{"instanceId": "claude-a"}, {"instanceId": "claude-off"}, {"instanceId": "claude-c"}]),
    );
    limit(&h, "claude-a", "2026-11-17T21:00:00Z");
    let out = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await;
    let e = err_text(&out);
    assert!(e.contains("pool opus has no member that can run"), "{e}");
    assert!(e.contains("claude-off disabled"), "{e}");
    assert!(e.contains(&format!("claude-c does not list model {OPUS}")), "{e}");
    let cards = h.app.wf.cards().unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].kind, "error");
    assert!(cards[0].text.contains("pool opus"), "{}", cards[0].text);
    assert!(h.fake.launched().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
    let ask = h.app.wf.ask("Anything waiting?").await.unwrap_err();
    assert!(format!("{ask:#}").contains("pool opus has no member that can run"), "{ask:#}");
    assert_eq!(h.app.wf.cards().unwrap().len(), 2);
    assert!(h.fake.launched().is_empty());
    let direct = h.exec("async () => wf.pick({ pool: 'opus' })").await;
    assert!(err_text(&direct).contains("pool opus has no member that can run"), "{}", direct.text);
}

#[tokio::test]
async fn a_member_missing_the_model_is_skipped_with_that_reason() {
    let h = pooled("weighted", json!([{"instanceId": "claude-c"}, {"instanceId": "claude-b"}]));
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-b");
    assert_eq!(r["skipped"], json!([{"instanceId": "claude-c", "reason": format!("does not list model {OPUS}")}]));
}

#[tokio::test]
async fn a_member_without_the_pools_effort_is_skipped() {
    let h = pooled("weighted", two(1, 1));
    let mut a = provider("claude-a", "claudeAgent", &[OPUS]);
    a["models"][0]["options"][0]["values"] = json!(["low", "medium"]);
    h.fake.set_providers(vec![a, provider("claude-b", "claudeAgent", &[OPUS])]);
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-b");
    assert_eq!(
        r["skipped"],
        json!([{"instanceId": "claude-a", "reason": format!("does not offer effort high for {OPUS}")}])
    );
    let mut a = provider("claude-a", "claudeAgent", &[OPUS]);
    a["models"][0]["options"] = json!([{"id": "effort"}]);
    h.fake.set_providers(vec![a, provider("claude-b", "claudeAgent", &[OPUS])]);
    assert_eq!(pick(&h).await["instanceId"], "claude-b");
}

#[tokio::test]
async fn a_reserved_member_is_a_last_resort_while_no_usage_source_exists() {
    let h =
        pooled("weighted", json!([{"instanceId": "claude-a", "weight": 5, "reserve": 30}, {"instanceId": "claude-b"}]));
    let picks = launches(&h, 1, 4).await;
    assert_eq!(picks, ["claude-b"; 4]);
    let r = pick(&h).await;
    assert!(r["reason"].as_str().unwrap().contains("claude-a held: no usage reading, reserve 30%"), "{r}");
    limit(&h, "claude-b", "2026-11-17T21:00:00Z");
    let r = launch(&h, 5).await;
    assert_eq!(r["instanceId"], "claude-a");
    let reason = r["reason"].as_str().unwrap();
    assert!(
        reason.starts_with(&format!("claudeAgent {OPUS}, effort high; last resort: claude-a holds a 30% reserve")),
        "{reason}"
    );
    assert!(reason.contains("claude-b limited until"), "{reason}");
}

#[tokio::test]
async fn a_launch_naming_a_reserved_instance_directly_still_goes_through() {
    let h = pooled("weighted", json!([{"instanceId": "claude-a", "reserve": 30}, {"instanceId": "claude-b"}]));
    let out = h
        .exec(
            "async () => t3.call('t3_thread_launch', { projectId: 'p-widgets', title: 'direct', message: 'go',
               modelSelection: { instanceId: 'claude-a', model: 'claude-opus-5-5' } })",
        )
        .await;
    assert_eq!(result(&out)["modelSelection"]["instanceId"], "claude-a");
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test]
async fn wf_pick_returns_a_model_selection_and_records_the_pick() {
    let h = pooled("weighted", two(1, 1));
    let r = pick(&h).await;
    assert_eq!(r["pool"], "opus");
    assert_eq!(r["model"], OPUS);
    assert_eq!(r["options"], json!([{"id": "effort", "value": "high"}]));
    assert_eq!(r["modelSelection"], json!({"instanceId": r["instanceId"], "model": OPUS, "options": r["options"]}));
    assert_eq!((&r["driver"], &r["effort"]), (&json!("claudeAgent"), &json!("high")));
    assert!(
        r["reason"].as_str().unwrap().starts_with(&format!("claudeAgent {OPUS}, effort high; weighted: weight 1 of 2")),
        "{r}"
    );
    let launched = h
        .exec(
            "async () => { const p = await wf.pick({ pool: 'opus' });
               return t3.call('t3_thread_launch', { projectId: 'p-widgets', title: 't', message: 'm', modelSelection: p.modelSelection }); }",
        )
        .await;
    assert_eq!(result(&launched)["modelSelection"]["model"], OPUS);
    let pools = result(&h.exec("async () => wf.pools()").await);
    let members = pools[0]["members"].as_array().unwrap();
    assert_eq!(members.iter().map(|m| m["picks"].as_u64().unwrap()).sum::<u64>(), 2);
    let unknown = h.exec("async () => wf.pick({ pool: 'nope' })").await;
    assert!(err_text(&unknown).contains("no pool \"nope\"; configured pools: opus"), "{}", unknown.text);
}

#[tokio::test]
async fn wf_pools_reports_state_reset_time_and_running_count() {
    let h = pooled(
        "weighted",
        json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b"}, {"instanceId": "claude-off"}, {"instanceId": "claude-c"}]),
    );
    launch(&h, 1).await;
    limit(&h, "claude-b", "2026-11-17T21:00:00Z");
    let pools = result(&h.exec("async () => wf.pools()").await);
    let p = &pools[0];
    assert_eq!(p["pool"], "opus");
    assert_eq!(p["strategy"], "weighted");
    assert_eq!(p["error"], Value::Null);
    let m: Vec<&Value> = p["members"].as_array().unwrap().iter().collect();
    assert_eq!(m[0]["state"], "ready");
    assert_eq!(m[0]["running"], 1);
    assert_eq!(m[0]["picks"], 1);
    assert_eq!(m[1]["state"], "limited");
    assert_eq!(m[1]["limitedUntil"], "2026-11-17T21:00:00Z");
    assert_eq!(m[1]["limitedUntilLocal"], local_clock("2026-11-17T21:00:00Z"));
    assert_eq!(m[1]["running"], 0);
    assert_eq!(m[2]["state"], "disabled");
    assert_eq!(m[3]["state"], "missing-model");
}

#[tokio::test]
async fn running_counts_read_every_page_of_threads() {
    let h = pooled("weighted", two(1, 1));
    for n in 0..2001 {
        let mut t = thread(&format!("busy:{n:04}"), "running", T0);
        t["providerInstanceId"] = json!("claude-b");
        h.fake.put(t);
    }
    let pools = result(&h.exec("async () => wf.pools()").await);
    assert_eq!(pools[0]["members"][1]["running"], 2001);
}

#[tokio::test]
async fn fewer_running_threads_break_a_weighted_tie() {
    let h = pooled("weighted", two(1, 1));
    let mut t = thread("busy:a", "running", T0);
    t["providerInstanceId"] = json!("claude-a");
    h.fake.put(t);
    assert_eq!(pick(&h).await["instanceId"], "claude-b");
}

#[tokio::test]
async fn the_feed_shows_which_instance_a_pool_launch_went_to() {
    let h = pooled("weighted", two(1, 1));
    let r = launch(&h, 41).await;
    let feed = h.app.wf.feed(10).unwrap();
    let entry = feed.iter().find(|f| f["instanceId"].is_string()).expect("a pool launch entry");
    assert_eq!(entry["instanceId"], r["instanceId"]);
    assert_eq!(entry["reason"], r["reason"]);
    assert_eq!(entry["label"], BOARD);
    assert!(
        entry["head"]
            .as_str()
            .unwrap()
            .starts_with(&format!("widgets#41 launched on {}", r["instanceId"].as_str().unwrap()))
    );
    let a = h.app.wf.ask("Which tickets wait on me?").await.unwrap();
    assert!(a["instanceId"].is_string(), "{a}");
    assert_eq!(h.fake.launched()[1]["modelSelection"]["model"], OPUS);
}

#[tokio::test]
async fn a_launch_arg_model_overrides_legacy_board_pool() {
    let h = pooled("weighted", two(1, 1));
    let out = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1', model: 'claude-haiku-5-5' })").await;
    let r = result(&out);
    assert_eq!(r["model"], "claude-haiku-5-5");
    assert_eq!(r["modelSource"], "argument");
    assert!(r.get("pool").is_none() && r.get("reason").is_none(), "{r}");
    assert_eq!(h.fake.launched()[0]["modelSelection"]["model"], "claude-haiku-5-5");
}

#[tokio::test]
async fn limits_credits_and_pick_history_survive_a_restart() {
    let mut steady = pooled("weighted", two(1, 3));
    let all = launches(&steady, 1, 6).await;
    let mut h = pooled("weighted", two(1, 3));
    let before = launches(&h, 1, 3).await;
    limit(&h, "claude-a", "2026-11-17T21:00:00Z");
    h.reopen();
    let limits = h.app.store.limits().unwrap();
    assert_eq!(limits["claude-a"].until, "2026-11-17T21:00:00Z");
    assert_eq!(h.app.store.picks("opus", 10).unwrap().len(), 3);
    h.app.store.limit_clear("claude-a").unwrap();
    let after = launches(&h, 4, 3).await;
    assert_eq!([before, after].concat(), all);
    steady.reopen();
    assert_eq!(steady.app.store.picks("opus", 100).unwrap().len(), 6);
}

#[tokio::test]
async fn no_pool_set_launches_with_default_slot_and_reports_model_and_source() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let r = launch(&h, 1).await;
    assert_eq!(r["instanceId"], "claudeAgent");
    assert_eq!(r["model"], OPUS);
    assert_eq!(r["effort"], "high");
    assert_eq!(r["modelSource"], "default");
    assert!(r.get("pool").is_none() && r.get("reason").is_none(), "{r}");
    let l = &h.fake.launched()[0];
    assert_eq!(
        l["modelSelection"],
        json!({"instanceId": "claudeAgent", "model": OPUS, "options": [{"id": "effort", "value": "high"}]})
    );
    assert!(h.app.wf.feed(10).unwrap().is_empty());
}

#[tokio::test]
async fn a_member_of_another_driver_or_unknown_instance_is_rejected() {
    let h = pooled("weighted", json!([{"instanceId": "claude-a"}, {"instanceId": "codex"}]));
    let out = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await;
    assert!(
        err_text(&out).contains("pool opus: member codex is a codex instance, not claudeAgent; set \"mixed\": true"),
        "{}",
        out.text
    );
    assert!(h.fake.launched().is_empty());
    assert!(h.app.wf.check_pools().await.is_err());
    let h = pooled("weighted", json!([{"instanceId": "claude-a"}, {"instanceId": "claude-z"}]));
    let e = format!("{:#}", h.app.wf.check_pools().await.unwrap_err());
    assert!(e.contains("pool opus: member claude-z is not a T3 provider instance"), "{e}");
    let pools = result(&h.exec("async () => wf.pools()").await);
    assert!(pools[0]["error"].as_str().unwrap().contains("claude-z"), "{pools}");
}

#[test]
fn config_load_rejects_bad_pools_by_name() {
    let bad = |pool: Value| {
        let e = Config::from_value(json!({"pools": {"opus": pool}})).unwrap_err();
        format!("{e:#}")
    };
    let base = || json!({"driver": "claudeAgent", "model": OPUS, "members": [{"instanceId": "claude-a"}]});
    let mut p = base();
    p["members"] = json!([]);
    assert!(bad(p).contains("pool opus: a pool needs at least one member"));
    let mut p = base();
    p["members"][0]["reserve"] = json!(101);
    assert!(bad(p).contains("pool opus: member claude-a: reserve must be between 0 and 100"));
    let mut p = base();
    p["members"][0]["reserve"] = json!(-1);
    assert!(bad(p).contains("reserve must be between 0 and 100"));
    let mut p = base();
    p["members"] = json!([{"instanceId": "claude-a"}, {"instanceId": "claude-a"}]);
    assert!(bad(p).contains("member claude-a is listed twice"));
    let mut p = base();
    p["members"][0]["wieght"] = json!(2);
    let e = bad(p);
    assert!(e.starts_with("pool opus: unknown field `wieght`"), "{e}");
    let e = Config::from_value(json!({"board": {"pool": "missing"}})).unwrap_err();
    assert!(format!("{e:#}").contains("board.pool names \"missing\""));
    let e = Config::from_value(json!({"board": {"askPool": "missing"}})).unwrap_err();
    assert!(format!("{e:#}").contains("board.askPool names \"missing\""));
    let ok =
        Config::from_value(json!({"pools": {"opus": base()}, "board": {"pool": "opus", "askPool": "opus"}})).unwrap();
    assert_eq!(ok.pools["opus"].strategy, "weighted");
    assert_eq!(ok.pools["opus"].members[0].weight, 1);
    assert!(
        Config::default().pools.is_empty()
            && Config::default().board.pool.is_none()
            && Config::default().board.ask_pool.is_none()
    );
}

const RESET: &str = "2026-11-17T15:00:00Z";

fn stopped(h: &H, id: &str, instance: &str, status: &str, updated: &str, limit_item: bool) {
    let mut t = thread(id, status, updated);
    t["providerInstanceId"] = json!(instance);
    t["itemCount"] = json!(10);
    h.fake.put(t);
    if limit_item {
        let text = "You've hit your usage limit. Try again later.";
        h.fake.set_items(id, vec![usage_limit_item(&format!("run:{id}:1"), text)]);
    }
}

fn snooze(h: &H, id: &str, until: &str) {
    h.fake.update(id, json!({"snoozed": true, "snoozedUntil": until}));
}

async fn mark(h: &H) -> Vec<String> {
    h.app.wf.mark_limits().await.unwrap()
}

fn reads(h: &H) -> usize {
    h.fake.calls().iter().filter(|c| *c == "t3_thread_read").count()
}

#[tokio::test]
async fn a_thread_stopped_on_a_usage_limit_benches_its_member_until_the_reset() {
    let h = pooled("weighted", two(1, 1));
    stopped(&h, "stop:a", "claude-a", "failed", T0, true);
    snooze(&h, "stop:a", RESET);
    let until = local_clock(RESET);
    assert_eq!(mark(&h).await, [format!("limited claude-a until {until}")]);
    assert_eq!(launches(&h, 1, 4).await, ["claude-b"; 4]);
    let r = pick(&h).await;
    let reason = r["reason"].as_str().unwrap();
    assert!(reason.contains(&format!("claude-a limited until {until}")), "{reason}");
    let pools = result(&h.exec("async () => wf.pools()").await);
    let a = &pools[0]["members"][0];
    assert_eq!(a["state"], "limited");
    assert_eq!(a["limitedUntil"], RESET);
    assert_eq!(a["limitReason"], "usage limit on thread stop:a; reset time from T3's limit snooze");
    assert!(mark(&h).await.is_empty());
    h.clock.set("2026-11-17T15:00:01Z");
    assert_eq!(mark(&h).await, [format!("limit cleared claude-a, reset {until} passed")]);
    assert!(h.app.store.limits().unwrap().is_empty());
    let back = launches(&h, 5, 2).await;
    assert!(back.contains(&"claude-a".to_string()), "{back:?}");
    assert!(mark(&h).await.is_empty());
}

#[tokio::test]
async fn a_snooze_without_a_limit_stop_marks_nothing() {
    let h = pooled("weighted", two(1, 1));
    stopped(&h, "done:a", "claude-a", "completed", T0, true);
    snooze(&h, "done:a", RESET);
    stopped(&h, "error:a", "claude-a", "failed", T0, false);
    snooze(&h, "error:a", RESET);
    h.fake.set_items("error:a", vec![json!({"type": "error", "title": "Provider error", "runId": "run:error:a:1"})]);
    stopped(&h, "rerun:b", "claude-b", "failed", T0, false);
    h.fake.set_items("rerun:b", vec![usage_limit_item("run:rerun:b:0", "an earlier run's limit")]);
    assert!(mark(&h).await.is_empty());
    assert!(h.app.store.limits().unwrap().is_empty());
}

#[tokio::test]
async fn a_limit_stop_without_a_reset_time_holds_the_member_for_limit_hold_minutes() {
    let mut h = pooled("weighted", two(1, 1));
    stopped(&h, "stop:b", "claude-b", "failed", T0, true);
    let held = at(60);
    assert_eq!(mark(&h).await, [format!("limited claude-b until {}", local_clock(&held))]);
    let limits = h.app.store.limits().unwrap();
    assert_eq!(limits["claude-b"].until, held);
    assert_eq!(
        limits["claude-b"].reason.as_deref(),
        Some("usage limit on thread stop:b; reset time unknown, held 60 min")
    );
    snooze(&h, "stop:b", "2026-11-18T09:00:00Z");
    h.reopen();
    assert!(mark(&h).await.is_empty());
    assert_eq!(h.app.store.limits().unwrap()["claude-b"].until, held);
    assert_eq!(reads(&h), 1);
    h.clock.set(&at(61));
    assert_eq!(mark(&h).await.len(), 1);
    assert!(h.app.store.limits().unwrap().is_empty());
    assert_eq!(reads(&h), 1);
    let mut longer = config("weighted", two(1, 1), true);
    longer.limit_hold_minutes = 120;
    h.app = App::with_host(
        longer,
        Arc::new(Store::open(h.dir.path()).unwrap()),
        h.fake.clone(),
        h.clock.clone(),
        h.remotes.clone(),
        h.github.clone(),
        h.desktop.clone(),
    );
    h.clock.set(&at(70));
    assert!(mark(&h).await.is_empty());
    assert!(h.app.store.limits().unwrap().is_empty());
}

#[tokio::test]
async fn limit_marking_skips_other_instances_and_old_stops() {
    let h = pooled("weighted", two(1, 1));
    stopped(&h, "stop:codex", "codex", "failed", T0, true);
    stopped(&h, "stop:old", "claude-b", "failed", "2026-11-15T12:00:00Z", true);
    assert!(mark(&h).await.is_empty());
    assert_eq!(reads(&h), 0);
    let none = H::new();
    stopped(&none, "stop:a", "claude-a", "failed", T0, true);
    assert!(mark(&none).await.is_empty());
    assert!(!none.fake.calls().iter().any(|c| c == "t3_thread_list"));
}

#[tokio::test]
async fn a_later_stop_extends_a_limit_and_an_earlier_one_does_not_shorten_it() {
    let h = pooled("weighted", two(1, 1));
    stopped(&h, "stop:1", "claude-a", "failed", T0, true);
    snooze(&h, "stop:1", RESET);
    mark(&h).await;
    stopped(&h, "stop:2", "claude-a", "failed", T0, true);
    snooze(&h, "stop:2", "2026-11-17T14:00:00Z");
    assert!(mark(&h).await.is_empty());
    assert_eq!(h.app.store.limits().unwrap()["claude-a"].until, RESET);
    stopped(&h, "stop:3", "claude-a", "failed", T0, true);
    snooze(&h, "stop:3", "2026-11-17T16:00:00Z");
    assert_eq!(mark(&h).await.len(), 1);
    assert_eq!(h.app.store.limits().unwrap()["claude-a"].thread.as_deref(), Some("stop:3"));
    h.fake.update("stop:3", json!({"latestRunId": "run:stop:3:2", "snoozed": false, "snoozedUntil": null}));
    h.fake.set_items("stop:3", vec![usage_limit_item("run:stop:3:2", "again")]);
    assert!(mark(&h).await.is_empty());
    assert_eq!(h.app.store.limits().unwrap()["claude-a"].until, "2026-11-17T16:00:00Z");
}

#[tokio::test]
async fn a_reset_that_already_passed_marks_nothing() {
    let h = pooled("weighted", two(1, 1));
    stopped(&h, "stop:a", "claude-a", "failed", T0, true);
    snooze(&h, "stop:a", &at(-1));
    assert!(mark(&h).await.is_empty());
    assert!(h.app.store.limits().unwrap().is_empty());
}

fn usage(h: &H) -> Arc<FakeUsage> {
    let u = Arc::new(FakeUsage::default());
    h.app.wf.set_usage_source(Some(u.clone()));
    u
}

#[tokio::test]
async fn a_usage_source_turns_a_reserve_into_a_floor() {
    let h = pooled("weighted", json!([{"instanceId": "claude-a", "reserve": 30}, {"instanceId": "claude-b"}]));
    let u = usage(&h);
    u.set("claude-a", 50.0, None);
    let picks = launches(&h, 1, 4).await;
    assert_eq!(tally(&picks, "claude-a"), 2, "{picks:?}");
    u.set("claude-a", 20.0, None);
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-b");
    assert_eq!(r["skipped"], json!([{"instanceId": "claude-a", "reason": "held at its 30% reserve with 20% left"}]));
    limit(&h, "claude-b", RESET);
    let out = h.exec("async () => wf.pick({ pool: 'opus' })").await;
    assert!(err_text(&out).contains("claude-a held at its 30% reserve with 20% left"), "{}", out.text);
    let pools = result(&h.exec("async () => wf.pools()").await);
    assert_eq!(pools[0]["members"][0]["usageLeft"], 20.0);
}

#[tokio::test]
async fn a_usage_source_with_nothing_left_limits_the_member() {
    let h = pooled("weighted", two(1, 1));
    let u = usage(&h);
    u.set("claude-a", 0.0, Some(RESET));
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-b");
    assert!(r["reason"].as_str().unwrap().contains(&format!("claude-a limited until {}", local_clock(RESET))));
    assert_eq!(mark(&h).await, [format!("limited claude-a until {}", local_clock(RESET))]);
    let limits = h.app.store.limits().unwrap();
    assert_eq!(limits["claude-a"].reason.as_deref(), Some("the usage source reports no usage left"));
    u.set("claude-b", 0.0, None);
    let out = h.exec("async () => wf.pick({ pool: 'opus' })").await;
    assert!(err_text(&out).contains("claude-b has no usage left"), "{}", out.text);
    u.set_fails(true);
    h.app.store.limit_clear("claude-a").unwrap();
    assert_eq!(pick(&h).await["instanceId"], "claude-a");
    u.set_fails(false);
    u.set("claude-a", 0.0, Some(&at(-60)));
    u.set("claude-b", 0.0, Some(&at(-60)));
    let r = pick(&h).await;
    assert!(r["skipped"].as_array().is_none_or(|s| s.is_empty()), "{r}");
    assert!(mark(&h).await.is_empty());
}

fn headroom_choice(usage: &[(&str, f64)], credits: &BTreeMap<String, i64>) -> (String, String, BTreeMap<String, i64>) {
    let pool = PoolConfig {
        mixed: false,
        driver: Some("claudeAgent".into()),
        model: Some(OPUS.into()),
        effort: None,
        strategy: "headroom".into(),
        move_on_limit: Default::default(),
        members: ["claude-a", "claude-b", "claude-c"]
            .iter()
            .map(|id| PoolMember {
                instance_id: id.to_string(),
                weight: 1,
                reserve: None,
                cost: 1.0,
                model: None,
                effort: None,
                capabilities: None,
            })
            .collect(),
    };
    let providers: Vec<Value> =
        ["claude-a", "claude-b", "claude-c"].map(|id| provider(id, "claudeAgent", &[OPUS])).into();
    let caps = json!({ "providers": providers });
    let usage: BTreeMap<String, Usage> =
        usage.iter().map(|(id, left)| (id.to_string(), Usage { left: *left, resets_at: None })).collect();
    let c = choose(&Inputs {
        name: "opus",
        pool: &pool,
        caps: &caps,
        instances: &BTreeMap::new(),
        running: &BTreeMap::new(),
        limits: &BTreeMap::new(),
        usage: &usage,
        credits,
        now: "2026-11-17T12:00:00Z".parse().unwrap(),
    })
    .unwrap();
    (c.instance_id, c.reason, c.credits)
}

#[test]
fn headroom_picks_the_most_room_and_breaks_ties_by_weight() {
    let none = BTreeMap::new();
    let (id, reason, _) = headroom_choice(&[("claude-a", 40.0), ("claude-b", 62.0), ("claude-c", 10.0)], &none);
    let ran = format!("claudeAgent {OPUS}, effort default; ");
    assert_eq!((id.as_str(), reason.as_str()), ("claude-b", format!("{ran}headroom: most left, 62%").as_str()));
    let tie = [("claude-a", 70.0), ("claude-b", 70.0), ("claude-c", 10.0)];
    let (first, _, credits) = headroom_choice(&tie, &none);
    let (second, _, _) = headroom_choice(&tie, &credits);
    assert_eq!([first.as_str(), second.as_str()], ["claude-a", "claude-b"]);
    let (_, reason, _) = headroom_choice(&[], &none);
    assert_eq!(reason, format!("{ran}headroom: no member reports usage, so weighted: weight 1 of 3"));
}

#[test]
fn limit_hold_minutes_must_be_positive() {
    for bad in [0, 10081, u64::MAX] {
        let e = Config::from_value(json!({"limitHoldMinutes": bad})).unwrap_err();
        assert!(format!("{e:#}").contains("limitHoldMinutes must be between 1 and 10080"), "{e:#}");
    }
    assert_eq!(Config::from_value(json!({"limitHoldMinutes": 10080})).unwrap().limit_hold_minutes, 10080);
    assert_eq!(Config::default().limit_hold_minutes, 60);
}

const HIGH: &str = "claudeAgent claude-opus-5-5, effort high; ";
const DEFAULT: &str = "claudeAgent claude-opus-5-5, effort default; ";

fn costed(costs: &[(&str, f64)]) -> Value {
    costs.iter().map(|(id, cost)| json!({"instanceId": id, "cost": cost})).collect()
}

#[tokio::test]
async fn cheapest_sends_every_launch_to_the_cheapest_ready_member() {
    let h = pooled("cheapest", costed(&[("claude-a", 2.0), ("claude-b", 0.0)]));
    assert_eq!(launches(&h, 1, 4).await, ["claude-b"; 4]);
    let r = pick(&h).await;
    assert_eq!(r["reason"], format!("{HIGH}cheapest: cost 0, weighted: weight 1 of 1"));
    limit(&h, "claude-b", "2026-11-17T21:00:00Z");
    let r = launch(&h, 5).await;
    assert_eq!(r["instanceId"], "claude-a");
    let reason = r["reason"].as_str().unwrap();
    let until = local_clock("2026-11-17T21:00:00Z");
    assert_eq!(
        reason,
        format!("{HIGH}cheapest: cost 2, weighted: weight 1 of 1; skipped claude-b limited until {until}")
    );
    h.clock.set("2026-11-17T21:00:01Z");
    assert_eq!(pick(&h).await["instanceId"], "claude-b");
}

#[tokio::test]
async fn cheapest_spreads_by_weight_among_members_of_the_same_cost() {
    let h = pooled(
        "cheapest",
        json!([{"instanceId": "claude-a", "cost": 0.5}, {"instanceId": "claude-b", "cost": 0.5, "weight": 3},
               {"instanceId": "claude-d", "cost": 0.25, "weight": 9}]),
    );
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS]),
        provider("claude-b", "claudeAgent", &[OPUS]),
        provider("claude-d", "claudeAgent", &["claude-haiku-5-5"]),
    ]);
    let picks = launches(&h, 1, 8).await;
    assert_eq!((tally(&picks, "claude-a"), tally(&picks, "claude-b")), (2, 6), "{picks:?}");
    let r = pick(&h).await;
    let reason = r["reason"].as_str().unwrap();
    assert!(reason.starts_with(&format!("{HIGH}cheapest: cost 0.5, weighted: weight ")), "{reason}");
    assert!(reason.ends_with(" of 4; skipped claude-d does not list model claude-opus-5-5"), "{reason}");
}

#[tokio::test]
async fn a_cheap_member_held_at_its_reserve_never_wins_over_a_ready_one() {
    let h =
        pooled("cheapest", json!([{"instanceId": "claude-a", "cost": 0, "reserve": 30}, {"instanceId": "claude-b"}]));
    assert_eq!(launches(&h, 1, 3).await, ["claude-b"; 3]);
    let r = pick(&h).await;
    assert_eq!(
        r["reason"],
        format!(
            "{HIGH}cheapest: cost 1, weighted: weight 1 of 1; skipped claude-a held: no usage reading, reserve 30%"
        )
    );
    let u = usage(&h);
    u.set("claude-a", 20.0, None);
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-b");
    assert_eq!(r["skipped"], json!([{"instanceId": "claude-a", "reason": "held at its 30% reserve with 20% left"}]));
    u.set("claude-a", 50.0, None);
    assert_eq!(pick(&h).await["instanceId"], "claude-a");
    u.set("claude-a", 20.0, None);
    limit(&h, "claude-b", "2026-11-17T21:00:00Z");
    let out = h.exec("async () => wf.pick({ pool: 'opus' })").await;
    assert!(err_text(&out).contains("claude-a held at its 30% reserve with 20% left"), "{}", out.text);
}

#[tokio::test]
async fn a_cheap_member_with_a_reserve_is_still_the_last_resort() {
    let h =
        pooled("cheapest", json!([{"instanceId": "claude-a", "cost": 0, "reserve": 30}, {"instanceId": "claude-b"}]));
    limit(&h, "claude-b", "2026-11-17T21:00:00Z");
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-a");
    let reason = r["reason"].as_str().unwrap();
    assert!(
        reason.starts_with(&format!(
            "{HIGH}last resort: claude-a holds a 30% reserve and every other member is out; cheapest: cost 0"
        )),
        "{reason}"
    );
}

#[tokio::test]
async fn weighted_and_priority_ignore_cost() {
    let members = costed(&[("claude-a", 5.0), ("claude-b", 0.0)]);
    let h = pooled("weighted", members.clone());
    let picks = launches(&h, 1, 4).await;
    assert_eq!((tally(&picks, "claude-a"), tally(&picks, "claude-b")), (2, 2), "{picks:?}");
    let h = pooled("priority", members);
    assert_eq!(launches(&h, 1, 2).await, ["claude-a"; 2]);
}

#[tokio::test]
async fn wf_pools_shows_each_members_cost() {
    let h = pooled("cheapest", json!([{"instanceId": "claude-a", "cost": 0}, {"instanceId": "claude-b"}]));
    let pools = result(&h.exec("async () => wf.pools()").await);
    assert_eq!(pools[0]["strategy"], "cheapest");
    let costs: Vec<f64> = pools[0]["members"].as_array().unwrap().iter().map(|m| m["cost"].as_f64().unwrap()).collect();
    assert_eq!(costs, [0.0, 1.0]);
}

#[test]
fn config_load_rejects_a_bad_cost_by_member() {
    let pool =
        |members: Value| json!({"pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "members": members}}});
    let e = Config::from_value(pool(json!([{"instanceId": "claude-a", "cost": -0.5}]))).unwrap_err();
    assert!(
        format!("{e:#}").contains("pool opus: member claude-a: cost must be a finite number of 0 or more, got -0.5"),
        "{e:#}"
    );
    let e = Config::from_value(pool(json!([{"instanceId": "claude-a", "cost": "free"}]))).unwrap_err();
    assert!(format!("{e:#}").starts_with("pool opus: invalid type"), "{e:#}");
    let mut p = Config::from_value(pool(json!([{"instanceId": "claude-a"}]))).unwrap().pools["opus"].clone();
    assert_eq!(p.members[0].cost, 1.0);
    for bad in [f64::INFINITY, f64::NAN] {
        p.members[0].cost = bad;
        assert!(format!("{:#}", p.validate().unwrap_err()).contains("member claude-a: cost must be a finite number"));
    }
    let e = Config::from_value(json!({"pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "strategy": "cheap",
                                                          "members": [{"instanceId": "claude-a"}]}}}))
    .unwrap_err();
    assert!(format!("{e:#}").contains("unknown strategy \"cheap\"; use one of weighted, priority, cheapest"), "{e:#}");
}

fn cheapest_choice(
    costs: &[f64],
    limited: &[&str],
    credits: &BTreeMap<String, i64>,
) -> (String, String, BTreeMap<String, i64>) {
    let ids = ["claude-a", "claude-b", "claude-c"];
    let pool = PoolConfig {
        mixed: false,
        driver: Some("claudeAgent".into()),
        model: Some(OPUS.into()),
        effort: None,
        strategy: "cheapest".into(),
        move_on_limit: Default::default(),
        members: ids
            .iter()
            .zip(costs)
            .map(|(id, cost)| PoolMember {
                instance_id: id.to_string(),
                weight: 1,
                reserve: None,
                cost: *cost,
                model: None,
                effort: None,
                capabilities: None,
            })
            .collect(),
    };
    let providers: Vec<Value> = ids.map(|id| provider(id, "claudeAgent", &[OPUS])).into();
    let caps = json!({ "providers": providers });
    let limits: BTreeMap<String, Limit> = limited
        .iter()
        .map(|id| {
            (id.to_string(), Limit { until: "2026-11-17T21:00:00Z".into(), reason: None, at: T0.into(), thread: None })
        })
        .collect();
    let c = choose(&Inputs {
        name: "opus",
        pool: &pool,
        caps: &caps,
        instances: &BTreeMap::new(),
        running: &BTreeMap::new(),
        limits: &limits,
        usage: &BTreeMap::new(),
        credits,
        now: "2026-11-17T12:00:00Z".parse().unwrap(),
    })
    .unwrap();
    (c.instance_id, c.reason, c.credits)
}

#[test]
fn cheapest_takes_the_lowest_cost_group_and_moves_up_only_when_it_is_out() {
    let none = BTreeMap::new();
    let costs = [0.0, 0.0, 3.0];
    let (first, reason, credits) = cheapest_choice(&costs, &[], &none);
    assert_eq!((first.as_str(), reason), ("claude-a", format!("{DEFAULT}cheapest: cost 0, weighted: weight 1 of 2")));
    let (second, _, credits) = cheapest_choice(&costs, &[], &credits);
    assert_eq!(second, "claude-b");
    let (one_out, _, _) = cheapest_choice(&costs, &["claude-a"], &credits);
    assert_eq!(one_out, "claude-b");
    let (id, reason, _) = cheapest_choice(&costs, &["claude-a", "claude-b"], &credits);
    let until = local_clock("2026-11-17T21:00:00Z");
    assert_eq!(id, "claude-c");
    assert_eq!(
        reason,
        format!(
            "{DEFAULT}cheapest: cost 3, weighted: weight 1 of 1; skipped claude-a limited until {until}, claude-b limited until {until}"
        )
    );
    let (id, _, _) = cheapest_choice(&[2.0, 1.5, 1.0], &[], &none);
    assert_eq!(id, "claude-c");
}

const ASTRA: &str = "gpt-6-astra";

fn codex(id: &str) -> Value {
    let mut p = provider(id, "codex", &[ASTRA]);
    p["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["low", "medium", "xhigh"]}]);
    p
}

fn mixed(members: Value, board_pool: bool) -> H {
    let mut c = json!({"pools": {"frontier": {"mixed": true, "members": members}}});
    if board_pool {
        c["board"] = json!({"pool": "frontier"});
    }
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS, "claude-haiku-5-5"]),
        codex("codex-a"),
        codex("codex-b"),
    ]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h
}

fn claude_and_codex() -> Value {
    json!([{"instanceId": "claude-a", "model": OPUS, "effort": "high"},
           {"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"}])
}

async fn pick_frontier(h: &H) -> Value {
    result(&h.exec("async () => wf.pick({ pool: 'frontier' })").await)
}

#[tokio::test]
async fn a_mixed_pool_picks_each_member_with_its_own_model_and_effort() {
    let h = mixed(claude_and_codex(), false);
    let mut picks = BTreeMap::new();
    for _ in 0..2 {
        let r = pick_frontier(&h).await;
        picks.insert(r["instanceId"].as_str().unwrap().to_string(), r);
    }
    let claude = &picks["claude-a"];
    assert_eq!(
        (&claude["driver"], &claude["model"], &claude["effort"]),
        (&json!("claudeAgent"), &json!(OPUS), &json!("high"))
    );
    assert_eq!(
        claude["modelSelection"],
        json!({"instanceId": "claude-a", "model": OPUS, "options": [{"id": "effort", "value": "high"}]})
    );
    assert!(
        claude["reason"].as_str().unwrap().starts_with(&format!("claudeAgent {OPUS}, effort high; weighted")),
        "{claude}"
    );
    let codex = &picks["codex-a"];
    assert_eq!(
        (&codex["driver"], &codex["model"], &codex["effort"]),
        (&json!("codex"), &json!(ASTRA), &json!("xhigh"))
    );
    assert_eq!(
        codex["modelSelection"],
        json!({"instanceId": "codex-a", "model": ASTRA, "options": [{"id": "reasoningEffort", "value": "xhigh"}]})
    );
    assert!(
        codex["reason"].as_str().unwrap().starts_with(&format!("codex {ASTRA}, effort xhigh; weighted")),
        "{codex}"
    );
}

#[tokio::test]
async fn a_mixed_member_is_checked_against_its_own_model_and_effort() {
    let h = mixed(
        json!([{"instanceId": "claude-a", "model": ASTRA},
               {"instanceId": "codex-a", "model": ASTRA, "effort": "high"},
               {"instanceId": "codex-b", "model": ASTRA}]),
        false,
    );
    let r = pick_frontier(&h).await;
    assert_eq!(r["instanceId"], "codex-b");
    assert_eq!((&r["effort"], &r["options"]), (&Value::Null, &json!([])));
    assert_eq!(r["modelSelection"], json!({"instanceId": "codex-b", "model": ASTRA}));
    assert!(r["reason"].as_str().unwrap().starts_with(&format!("codex {ASTRA}, effort default; ")), "{r}");
    assert_eq!(
        r["skipped"],
        json!([{"instanceId": "claude-a", "reason": format!("does not list model {ASTRA}")},
               {"instanceId": "codex-a", "reason": format!("does not offer effort high for {ASTRA}")}])
    );
}

#[tokio::test]
async fn wf_pools_shows_each_members_driver_model_and_effort() {
    let h = mixed(claude_and_codex(), false);
    let pools = result(&h.exec("async () => wf.pools()").await);
    let p = &pools[0];
    assert_eq!((&p["pool"], &p["mixed"], &p["error"]), (&json!("frontier"), &json!(true), &Value::Null));
    assert_eq!((&p["driver"], &p["model"], &p["effort"]), (&Value::Null, &Value::Null, &Value::Null));
    let seen: Vec<(Value, Value, Value, Value)> = p["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["driver"].clone(), m["model"].clone(), m["effort"].clone(), m["state"].clone()))
        .collect();
    assert_eq!(
        seen,
        [
            (json!("claudeAgent"), json!(OPUS), json!("high"), json!("ready")),
            (json!("codex"), json!(ASTRA), json!("xhigh"), json!("ready")),
        ]
    );
    let same = pooled("weighted", two(1, 1));
    let pools = result(&same.exec("async () => wf.pools()").await);
    let m = &pools[0]["members"][1];
    assert_eq!(pools[0]["mixed"], false);
    assert_eq!((&m["driver"], &m["model"], &m["effort"]), (&json!("claudeAgent"), &json!(OPUS), &json!("high")));
}

#[tokio::test]
async fn a_mixed_board_pool_launches_on_the_members_model_and_overrides_or_rejects_args() {
    let h = mixed(claude_and_codex(), true);
    let r = launch(&h, 1).await;
    let id = r["instanceId"].as_str().unwrap();
    let model = if id == "claude-a" { OPUS } else { ASTRA };
    assert_eq!(h.fake.launched()[0]["modelSelection"]["model"], model);
    assert_eq!(r["model"], model);
    assert_eq!(r["pool"], "frontier");
    assert_eq!(r["modelSource"], "board");
    let out = h.exec(&format!("async () => wf.launchTicket({{ issue: 'acme/widgets#2', model: '{OPUS}' }})")).await;
    let r2 = result(&out);
    assert_eq!(r2["model"], OPUS);
    assert_eq!(r2["modelSource"], "argument");
    assert!(r2.get("pool").is_none(), "{r2}");
    let out = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3', effort: 'high' })").await;
    assert!(err_text(&out).contains("pool frontier is a mixed pool"), "{}", out.text);
    assert_eq!(h.fake.launched().len(), 2);
}

#[test]
fn config_load_keeps_mixed_and_single_driver_pools_apart() {
    let bad = |pool: Value| format!("{:#}", Config::from_value(json!({"pools": {"p": pool}})).unwrap_err());
    let single = json!({"driver": "claudeAgent", "model": OPUS,
                        "members": [{"instanceId": "claude-a", "model": "claude-haiku-5-5"}]});
    assert!(bad(single).contains("pool p: member claude-a: only a mixed pool's members set their own model"));
    let single =
        json!({"driver": "claudeAgent", "model": OPUS, "members": [{"instanceId": "claude-a", "effort": "low"}]});
    assert!(bad(single).contains("only a mixed pool's members set their own effort"));
    let e = bad(json!({"model": OPUS, "members": [{"instanceId": "claude-a"}]}));
    assert!(e.contains("pool p: driver is missing; set it, or set \"mixed\": true"), "{e}");
    for key in ["driver", "model", "effort"] {
        let mut p = json!({"mixed": true, "members": [{"instanceId": "claude-a", "model": OPUS}]});
        p[key] = json!("x");
        assert!(bad(p).contains(&format!("pool p: a mixed pool has no pool-level {key}")));
    }
    let e = bad(json!({"mixed": true, "members": [{"instanceId": "claude-a", "effort": "high"}]}));
    assert!(e.contains("pool p: member claude-a: a mixed pool's member needs a model"), "{e}");
    let ok = Config::from_value(json!({"pools": {"p": {"mixed": true, "members": claude_and_codex()}}})).unwrap();
    let p = &ok.pools["p"];
    assert_eq!((p.model_of(&p.members[1]), p.effort_of(&p.members[1])), (ASTRA, Some("xhigh")));
}

#[tokio::test]
async fn a_single_driver_pool_still_rejects_another_driver_beside_a_mixed_one() {
    let c = json!({"pools": {
        "frontier": {"mixed": true, "members": claude_and_codex()},
        "opus": {"driver": "claudeAgent", "model": OPUS, "members": [{"instanceId": "claude-a"}, {"instanceId": "codex-a"}]}
    }});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &[OPUS]), codex("codex-a")]);
    let out = h.exec("async () => wf.pick({ pool: 'opus' })").await;
    assert!(err_text(&out).contains("pool opus: member codex-a is a codex instance, not claudeAgent"), "{}", out.text);
    assert_eq!(pick_frontier(&h).await["pool"], "frontier");
    let e = format!("{:#}", h.app.wf.check_pools().await.unwrap_err());
    assert!(e.contains("pool opus: member codex-a"), "{e}");
}

#[tokio::test]
async fn a_mixed_pool_finds_a_member_model_beyond_t3s_short_list() {
    let h = mixed(json!([{"instanceId": "claude-a", "model": "claude-haiku-5-5"}]), false);
    h.fake.set_short_list(1);
    let r = pick_frontier(&h).await;
    assert_eq!((&r["instanceId"], &r["model"]), (&json!("claude-a"), &json!("claude-haiku-5-5")));
    let pools = result(&h.exec("async () => wf.pools()").await);
    assert_eq!(pools[0]["members"][0]["state"], "ready");
}

#[tokio::test]
async fn a_mixed_cheapest_pool_sends_launches_to_the_cheapest_member_on_its_own_model() {
    let c = json!({"pools": {"cheap": {"mixed": true, "strategy": "cheapest", "members": [
        {"instanceId": "claude-a", "model": "claude-haiku-5-5", "cost": 2},
        {"instanceId": "codex-a", "model": ASTRA, "effort": "low", "cost": 0.5}
    ]}}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &[OPUS, "claude-haiku-5-5"]), codex("codex-a")]);
    let pick = || async { result(&h.exec("async () => wf.pick({ pool: 'cheap' })").await) };
    let r = pick().await;
    assert_eq!(
        r["modelSelection"],
        json!({"instanceId": "codex-a", "model": ASTRA, "options": [{"id": "reasoningEffort", "value": "low"}]})
    );
    assert_eq!(r["reason"], format!("codex {ASTRA}, effort low; cheapest: cost 0.5, weighted: weight 1 of 1"));
    limit(&h, "codex-a", "2026-11-17T21:00:00Z");
    let r = pick().await;
    assert_eq!(r["modelSelection"], json!({"instanceId": "claude-a", "model": "claude-haiku-5-5"}));
    assert!(
        r["reason"].as_str().unwrap().starts_with("claudeAgent claude-haiku-5-5, effort default; cheapest: cost 2"),
        "{r}"
    );
}

async fn warnings(h: &H) -> Vec<String> {
    let pools = result(&h.exec("async () => wf.pools()").await);
    serde_json::from_value(pools[0]["warnings"].clone()).unwrap()
}

#[tokio::test]
async fn wf_pools_warns_when_only_one_member_can_run_the_model() {
    let h = pooled("weighted", json!([{"instanceId": "claude-b"}, {"instanceId": "claude-c"}]));
    assert_eq!(
        warnings(&h).await,
        [format!(
            "only claude-b can run {OPUS}, so the pool launches nothing while claude-b is out. \
             Set a reserve on claude-b to keep room for the work only it can run."
        )]
    );
}

#[tokio::test]
async fn wf_pools_stays_quiet_when_two_members_offer_the_model() {
    let h =
        pooled("weighted", json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b"}, {"instanceId": "claude-c"}]));
    assert!(warnings(&h).await.is_empty());
}

#[tokio::test]
async fn a_sole_member_with_a_reserve_is_flagged_without_the_suggestion() {
    let h = pooled("weighted", json!([{"instanceId": "claude-b", "reserve": 20}, {"instanceId": "claude-off"}]));
    assert_eq!(
        warnings(&h).await,
        [format!("only claude-b can run {OPUS}, so the pool launches nothing while claude-b is out.")]
    );
}

#[tokio::test]
async fn a_pool_with_a_bad_member_reports_the_error_and_no_warnings() {
    let h = pooled("weighted", json!([{"instanceId": "claude-b"}, {"instanceId": "codex"}]));
    let pools = result(&h.exec("async () => wf.pools()").await);
    assert!(pools[0]["error"].as_str().unwrap().contains("codex is a codex instance"), "{pools}");
    assert_eq!(pools[0]["warnings"], json!([]));
}

#[tokio::test]
async fn a_mixed_pool_warns_about_the_only_member_of_a_driver() {
    let h = mixed(
        json!([{"instanceId": "claude-a", "model": OPUS, "effort": "high"},
               {"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
               {"instanceId": "codex-b", "model": ASTRA, "effort": "low"}]),
        false,
    );
    assert_eq!(
        warnings(&h).await,
        [format!(
            "claude-a is the only claudeAgent member that can run its model, {OPUS}, so the pool runs no \
             claudeAgent launch while claude-a is out. Set a reserve on claude-a to keep room for the work only it can run."
        )]
    );
}

#[tokio::test]
async fn a_mixed_pool_counts_only_members_that_can_run_their_model() {
    let h = mixed(
        json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
               {"instanceId": "codex-b", "model": ASTRA, "effort": "high"}]),
        false,
    );
    let w = warnings(&h).await;
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].starts_with("codex-a is the only codex member"), "{w:?}");
}

fn limit_stop_on(h: &H, id: &str) {
    h.fake.update(id, json!({"status": "failed", "itemCount": 10, "updatedAt": T0}));
    let text = "You've hit your usage limit. Try again later.";
    h.fake.set_items(id, vec![usage_limit_item(&format!("run:{id}:1"), text)]);
}

fn move_cards(h: &H) -> Vec<inspan::board::Card> {
    h.app.wf.cards().unwrap().into_iter().filter(|c| c.offer.is_some()).collect()
}

#[tokio::test]
async fn a_limited_pool_ticket_moves_to_another_ready_member_on_one_card() {
    let h = pooled("weighted", two(1, 1));
    let ticket = launch(&h, 41).await;
    let (old, first) = (ticket["thread"].as_str().unwrap().to_string(), ticket["instanceId"].as_str().unwrap());
    let other = if first == "claude-a" { "claude-b" } else { "claude-a" };
    h.wf(&old, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let worker = h.wf(&old, "openChild", json!({"role": "worker", "label": "widgets#41 PR 1/1"})).await;
    assert!(worker["brief"].is_string(), "{worker}");
    h.wf("mcp:worker-41", "join", json!({"parent": old, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.wf(&old, "send", json!({"kind": "gate", "gate": "plan", "body": "**ACTION NEEDED:** reply \"go\" to start"}))
        .await;
    h.app
        .store
        .merge_wait_put(&inspan::store::MergeWait {
            repo: "acme/widgets".into(),
            pr: 7,
            head: "abc1234".into(),
            pull_request_id: "PR_7".into(),
            method: None,
            thread: Some(old.clone()),
            label: Some("widgets#41".into()),
            merge_state: "CLEAN".into(),
            at: T0.into(),
            status: Default::default(),
            approval: String::new(),
            failures: 0,
            last_error: None,
            advancing: None,
        })
        .unwrap();
    h.app
        .store
        .pr_seen_put(&inspan::store::PrSeen {
            repo: "acme/widgets".into(),
            pr: 7,
            state: "OPEN".into(),
            head: "abc1234".into(),
            queued: false,
            since: T0.into(),
            tickets: vec![(old.clone(), T0.into()), ("mcp:other".into(), T0.into())],
            at: T0.into(),
            left: None,
            queued_at: None,
            ..Default::default()
        })
        .unwrap();
    let running = launch(&h, 42).await["thread"].as_str().unwrap().to_string();
    let direct = h
        .exec(&format!(
            "async () => t3.call('t3_thread_launch', {{ projectId: 'p-widgets', title: 'direct', message: 'm',
               modelSelection: {{ instanceId: '{first}', model: '{OPUS}' }} }})"
        ))
        .await;
    let direct = result(&direct)["threadId"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    limit_stop_on(&h, &direct);
    limit_stop_on(&h, &running);
    h.fake.update(&running, json!({"status": "running"}));

    let actions = mark(&h).await;
    let cards = move_cards(&h);
    assert_eq!(cards.len(), 1, "{actions:?} {cards:?}");
    let card = &cards[0];
    assert_eq!(card.ticket.as_deref(), Some(old.as_str()));
    assert_eq!(card.label.as_deref(), Some("widgets#41"));
    assert_eq!(card.options, ["move", "wait"]);
    assert!(card.text.contains(&format!("widgets#41 stopped on a usage limit on {first}")), "{}", card.text);
    assert!(card.move_offer);
    assert_eq!(serde_json::to_value(card).unwrap()["moveOffer"], true);
    let err = h.app.wf.discuss_at(&card.id, "why move it?", &Default::default()).await.unwrap_err();
    assert!(err.to_string().contains("no ticket thread to discuss"), "{err}");
    assert!(
        actions.iter().any(|a| a == &format!("offered to move widgets#41 off {first} as {}", card.id)),
        "{actions:?}"
    );
    mark(&h).await;
    assert_eq!(move_cards(&h).len(), 1);

    let moved = h.app.wf.answer(&card.id, "move").await.unwrap();
    let fork = moved["thread"].as_str().unwrap().to_string();
    assert_eq!(moved["instanceId"], other, "{moved}");
    assert_eq!(moved["from"], old.as_str());
    let f = h.fake.thread(&fork).unwrap();
    assert_eq!(f["forkedFrom"], old.as_str());
    assert_eq!(f["forkedFromRun"], format!("run:{old}:1"));
    assert_eq!(f["providerInstanceId"], other);
    assert_eq!(f["model"], OPUS);
    assert_eq!(
        h.fake.configured().last().unwrap()["modelSelection"],
        json!({"instanceId": other, "model": OPUS, "options": [{"id": "effort", "value": "high"}]})
    );

    let ln = h.app.store.link_get(&fork).unwrap().expect("the ticket link moved to the fork");
    assert_eq!((ln.label.as_str(), ln.parent.as_str(), ln.closed), ("widgets#41", BOARD, false));
    assert!(h.app.store.link_get(&old).unwrap().is_none());
    assert_eq!(h.app.store.link_get("mcp:worker-41").unwrap().unwrap().parent, fork);
    let gate = h.app.wf.cards().unwrap().into_iter().find(|c| c.offer.is_none() && c.text.contains("\"go\"")).unwrap();
    assert_eq!(gate.ticket.as_deref(), Some(fork.as_str()), "{gate:?}");
    let wait = h.app.store.merge_wait_get("acme/widgets", 7).unwrap().unwrap();
    assert_eq!(wait.thread.as_deref(), Some(fork.as_str()));
    let seen = h.app.store.pr_seen_get("acme/widgets", 7).unwrap().unwrap();
    assert_eq!(seen.tickets, [(fork.clone(), T0.to_string()), ("mcp:other".to_string(), T0.to_string())]);
    assert_eq!(gate.link.as_deref(), Some(format!("https://t3/{fork}").as_str()), "{gate:?}");

    let pick = &h.app.store.picks("opus", 1).unwrap()[0];
    assert_eq!(pick.instance_id, other);
    assert_eq!(pick.thread.as_deref(), Some(fork.as_str()));
    assert_eq!(pick.moved_from.as_deref(), Some(old.as_str()));
    assert!(pick.reason.contains(&format!("skipped {first} is the member the thread stopped on")), "{}", pick.reason);
    let feed = h.app.wf.feed(20).unwrap();
    let entry = feed.iter().find(|f| f["head"].as_str().unwrap().starts_with("moved ")).expect("a move entry");
    assert_eq!(entry["instanceId"], other);
    assert!(entry["head"].as_str().unwrap().contains(&format!("from {first} to {fork}")), "{entry}");

    let resume = h.sent().into_iter().find(|s| s["threadId"] == fork.as_str()).expect("the fork was resumed");
    assert!(resume["message"].as_str().unwrap().contains(&format!("now runs on {other}")), "{resume}");
    assert!(h.fake.organized().iter().any(|o| o["threadId"] == old.as_str() && o["action"] == "settle"));
    assert!(move_cards(&h).is_empty());
    assert!(
        h.app
            .wf
            .cards_with(true)
            .unwrap()
            .iter()
            .any(|c| c.id == card.id && c.resolution.as_deref().is_some_and(|r| r.starts_with("answered: move")))
    );
    mark(&h).await;
    assert!(move_cards(&h).is_empty());
}

#[tokio::test]
async fn a_worker_reported_with_wf_picked_is_offered_and_wait_leaves_it() {
    let h = pooled("priority", two(1, 1));
    let launched = h
        .exec(
            "async () => { const p = await wf.pick({ pool: 'opus' });
               const r = await t3.call('t3_thread_launch', { projectId: 'p-widgets', title: 'worker', message: 'm',
                 modelSelection: p.modelSelection });
               return wf.picked({ pick: p.pick, thread: r.threadId }); }",
        )
        .await;
    let r = result(&launched);
    let thread = r["thread"].as_str().unwrap().to_string();
    assert_eq!((r["pool"].as_str(), r["instanceId"].as_str()), (Some("opus"), Some("claude-a")), "{r}");
    let again = h.wf_err(&thread, "picked", json!({"pick": r["pick"], "thread": "launch:99"})).await;
    assert!(again.contains(&format!("already launched thread {thread}")), "{again}");
    assert!(h.wf_err(&thread, "picked", json!({"pick": 999, "thread": thread})).await.contains("no pick 999"));

    limit_stop_on(&h, &thread);
    mark(&h).await;
    let cards = move_cards(&h);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].label.as_deref(), Some("worker"));
    let e = format!("{:#}", h.app.wf.answer(&cards[0].id, "later").await.unwrap_err());
    assert!(e.contains("takes \"move\" or \"wait\""), "{e}");
    let w = h.app.wf.answer(&cards[0].id, "wait").await.unwrap();
    assert_eq!(w["moved"], false);
    assert!(move_cards(&h).is_empty());
    assert!(h.fake.configured().is_empty());
    mark(&h).await;
    assert!(move_cards(&h).is_empty());
}

#[tokio::test]
async fn a_thread_that_ran_again_is_not_moved_and_its_card_goes() {
    let h = pooled("weighted", two(1, 1));
    let old = launch(&h, 43).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let id = move_cards(&h)[0].id.clone();
    h.fake.update(&old, json!({"status": "running", "activeRunId": format!("run:{old}:2")}));
    let e = format!("{:#}", h.app.wf.answer(&id, "move").await.unwrap_err());
    assert!(e.contains("ran again after its usage limit, so nothing was moved"), "{e}");
    assert!(h.fake.configured().is_empty());
    mark(&h).await;
    assert!(move_cards(&h).is_empty());
}

#[tokio::test]
async fn a_move_that_fails_to_record_moves_nothing_and_a_retry_reuses_its_fork() {
    let h = pooled("weighted", two(1, 1));
    let old = launch(&h, 45).await["thread"].as_str().unwrap().to_string();
    h.wf(&old, "join", json!({"parent": BOARD, "label": "widgets#45", "role": "ticket"})).await;
    limit_stop_on(&h, &old);
    mark(&h).await;
    let id = move_cards(&h)[0].id.clone();
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_pick BEFORE UPDATE ON pool_picks BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
    )
    .unwrap();
    let e = format!("{:#}", h.app.wf.answer(&id, "move").await.unwrap_err());
    assert!(e.contains("as fork:1, but moving its workflow links to the fork failed"), "{e}");
    assert!(e.contains("answering \"move\" again reuses that fork"), "{e}");
    assert!(e.contains("disk is full"), "{e}");
    assert_eq!(h.app.store.link_get(&old).unwrap().unwrap().label, "widgets#45");
    assert!(h.app.store.link_get("fork:1").unwrap().is_none());
    assert_eq!(move_cards(&h).len(), 1);
    assert!(!h.app.wf.feed(20).unwrap().iter().any(|f| f["head"].as_str().unwrap().starts_with("moved ")));
    assert!(h.app.store.pick_by_thread("fork:1").unwrap().is_none());
    assert!(h.sent().iter().all(|s| s["threadId"] != "fork:1"));
    assert!(h.fake.organized().is_empty());

    db.execute_batch("DROP TRIGGER no_pick;").unwrap();
    let out = h.app.wf.answer(&id, "move").await.unwrap();
    assert_eq!(out["thread"], "fork:1", "{out}");
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_transfer").count(), 1);
    assert_eq!(h.app.store.link_get("fork:1").unwrap().unwrap().label, "widgets#45");
    assert_eq!(h.app.store.pick_by_thread("fork:1").unwrap().unwrap().moved_from.as_deref(), Some(old.as_str()));
    assert!(move_cards(&h).is_empty());
    let again = format!("{:#}", h.app.wf.answer(&id, "move").await.unwrap_err());
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_transfer").count(), 1, "{again}");
}

#[tokio::test]
async fn a_move_that_cannot_record_its_fork_names_the_fork() {
    let h = pooled("weighted", two(1, 1));
    let old = launch(&h, 46).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let id = move_cards(&h)[0].id.clone();
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch("CREATE TRIGGER no_meta BEFORE INSERT ON meta BEGIN SELECT RAISE(ABORT, 'disk is full'); END;")
        .unwrap();
    let e = format!("{:#}", h.app.wf.answer(&id, "move").await.unwrap_err());
    assert!(e.contains("as fork:1, but recording the fork failed"), "{e}");
    assert!(e.contains("archive fork:1 before retrying"), "{e}");
    assert!(h.fake.configured().is_empty());
    assert_eq!(move_cards(&h).len(), 1);
}

#[tokio::test]
async fn a_move_in_a_mixed_pool_keeps_the_thread_on_its_driver() {
    let members = json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "claude-a", "model": OPUS, "effort": "high"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh"}]);
    let c = json!({"pools": {"frontier": {"mixed": true, "strategy": "priority", "members": members}},
                   "board": {"pool": "frontier"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![
        codex("codex-a"),
        provider("claude-a", "claudeAgent", &[OPUS, "claude-haiku-5-5"]),
        codex("codex-b"),
    ]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let ticket = launch(&h, 44).await;
    assert_eq!(ticket["instanceId"], "codex-a", "{ticket}");
    let old = ticket["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let id = move_cards(&h)[0].id.clone();
    let out = h.app.wf.answer(&id, "move").await.unwrap();
    assert_eq!(out["instanceId"], "codex-b", "{out}");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains("claude-a is a claudeAgent instance, not codex like the thread"), "{reason}");
    assert!(reason.contains("codex-a is the member the thread stopped on"), "{reason}");
}

#[tokio::test]
async fn a_move_never_drops_a_capability_tag_the_thread_had() {
    let members = json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh", "capabilities": ["imagegen"]},
                         {"instanceId": "codex-d", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh", "capabilities": ["imagegen"]}]);
    let c = json!({"pools": {"art": {"mixed": true, "strategy": "priority", "members": members}},
                   "board": {"pool": "art"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![codex("codex-a"), codex("codex-d"), codex("codex-b")]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let old = launch(&h, 48).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let id = move_cards(&h)[0].id.clone();
    let out = h.app.wf.answer(&id, "move").await.unwrap();
    assert_eq!(out["instanceId"], "codex-b", "{out}");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains("codex-d lacks imagegen, which codex-a has"), "{reason}");
}

#[tokio::test]
async fn a_move_keeps_the_tags_the_thread_was_picked_with_after_a_reload() {
    let members = json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh", "capabilities": ["imagegen"]},
                         {"instanceId": "codex-d", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh", "capabilities": ["imagegen"]}]);
    let c = json!({"pools": {"art": {"mixed": true, "strategy": "priority", "members": members}},
                   "board": {"pool": "art"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![codex("codex-a"), codex("codex-d"), codex("codex-b")]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let old = launch(&h, 49).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let changed = json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "codex-d", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh", "capabilities": ["imagegen"]}]);
    let reload = json!({"pools": {"art": {"mixed": true, "strategy": "priority", "members": changed}},
                        "board": {"pool": "art"}});
    std::fs::write(h.dir.path().join("inspan-config.json"), reload.to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    let id = move_cards(&h)[0].id.clone();
    let out = h.app.wf.answer(&id, "move").await.unwrap();
    assert_eq!(out["instanceId"], "codex-b", "{out}");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains("codex-d lacks imagegen, which codex-a has"), "{reason}");
}

#[tokio::test]
async fn a_move_in_a_mixed_pool_keeps_the_thread_on_its_model_family() {
    let members = json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "codex-c", "model": "claude-sonnet-5-5", "effort": "high"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh"}]);
    let c = json!({"pools": {"frontier": {"mixed": true, "strategy": "priority", "members": members}},
                   "board": {"pool": "frontier"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![
        codex("codex-a"),
        provider("codex-c", "codex", &["claude-sonnet-5-5"]),
        codex("codex-b"),
    ]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let old = launch(&h, 46).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let id = move_cards(&h)[0].id.clone();
    let out = h.app.wf.answer(&id, "move").await.unwrap();
    assert_eq!(out["instanceId"], "codex-b", "{out}");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains("codex-c runs a claude model, not gpt like the thread"), "{reason}");
}

#[tokio::test]
async fn a_move_keeps_the_family_the_thread_ran_even_after_a_config_change() {
    let members = json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "codex-c", "model": "claude-sonnet-5-5", "effort": "high"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh"}]);
    let c = json!({"pools": {"frontier": {"mixed": true, "strategy": "priority", "members": members}},
                   "board": {"pool": "frontier"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    let mut sonnet = codex("codex-a");
    sonnet["models"].as_array_mut().unwrap().push(json!({"id": "claude-sonnet-5-5"}));
    h.fake.set_providers(vec![sonnet, provider("codex-c", "codex", &["claude-sonnet-5-5"]), codex("codex-b")]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let old = launch(&h, 47).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let changed = json!([{"instanceId": "codex-a", "model": "claude-sonnet-5-5"},
                         {"instanceId": "codex-c", "model": "claude-sonnet-5-5", "effort": "high"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh"}]);
    let reload = json!({"pools": {"frontier": {"mixed": true, "strategy": "priority", "members": changed}},
                        "board": {"pool": "frontier"}});
    std::fs::write(h.dir.path().join("inspan-config.json"), reload.to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    let id = move_cards(&h)[0].id.clone();
    let out = h.app.wf.answer(&id, "move").await.unwrap();
    assert_eq!(out["instanceId"], "codex-b", "{out}");
}

#[tokio::test]
async fn a_move_reads_the_family_of_the_run_that_stopped() {
    let members = json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
                         {"instanceId": "codex-c", "model": "claude-sonnet-5-5", "effort": "high"},
                         {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh"}]);
    let c = json!({"pools": {"frontier": {"mixed": true, "strategy": "priority", "members": members}},
                   "board": {"pool": "frontier"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![
        codex("codex-a"),
        provider("codex-c", "codex", &["claude-sonnet-5-5"]),
        codex("codex-b"),
    ]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let old = launch(&h, 48).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let card = move_cards(&h)[0].clone();
    let run = card.offer.as_ref().unwrap().run.clone();
    h.fake.set_runs(&old, vec![json!({"runId": run, "model": ASTRA, "providerInstanceId": "codex-a"})]);
    h.fake.update(&old, json!({"model": "claude-sonnet-5-5"}));
    let out = h.app.wf.answer(&card.id, "move").await.unwrap();
    assert_eq!(out["instanceId"], "codex-b", "{out}");
}

#[tokio::test]
async fn a_ticket_limited_before_it_joins_moves_its_launch_row_and_a_board_question_gets_no_card() {
    let h = pooled("priority", two(1, 1));
    let old = launch(&h, 45).await["thread"].as_str().unwrap().to_string();
    let ask = h.app.wf.ask("Which tickets wait on me?").await.unwrap();
    let ask = ask["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    limit_stop_on(&h, &ask);
    mark(&h).await;
    let cards = move_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].ticket.as_deref(), Some(old.as_str()));
    let moved = h.app.wf.answer(&cards[0].id, "move").await.unwrap();
    let fork = moved["thread"].as_str().unwrap();
    let rows = h.app.store.pending_all().unwrap();
    assert_eq!(rows.iter().filter_map(|p| p.thread.as_deref()).collect::<Vec<_>>(), [fork], "{rows:?}");
}

fn moving(policy: &str) -> H {
    pooled_on(moving_config(policy).unwrap())
}

fn moving_config(policy: &str) -> anyhow::Result<Config> {
    Config::from_value(json!({"pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "effort": "high",
                                                 "moveOnLimit": policy, "members": two(1, 1)}},
                              "board": {"pool": "opus", "askPool": "opus"}}))
}

fn transfers(h: &H) -> usize {
    h.fake.calls().iter().filter(|c| *c == "t3_thread_transfer").count()
}

#[tokio::test]
async fn move_on_limit_auto_moves_a_limited_pool_ticket_without_a_card() {
    let h = moving("auto");
    let ticket = launch(&h, 51).await;
    let (old, first) = (ticket["thread"].as_str().unwrap().to_string(), ticket["instanceId"].as_str().unwrap());
    let other = if first == "claude-a" { "claude-b" } else { "claude-a" };
    h.wf(&old, "join", json!({"parent": BOARD, "label": "widgets#51", "role": "ticket"})).await;
    limit_stop_on(&h, &old);

    let actions = mark(&h).await;
    assert!(move_cards(&h).is_empty(), "{actions:?}");
    assert!(actions.iter().any(|a| a == &format!("moved widgets#51 off {first} to fork:1 on {other}")), "{actions:?}");
    assert_eq!(h.fake.thread("fork:1").unwrap()["providerInstanceId"], other);
    let ln = h.app.store.link_get("fork:1").unwrap().expect("the ticket link moved to the fork");
    assert_eq!((ln.label.as_str(), ln.parent.as_str()), ("widgets#51", BOARD));
    assert!(h.app.store.link_get(&old).unwrap().is_none());
    let pick = h.app.store.pick_by_thread("fork:1").unwrap().unwrap();
    assert_eq!(pick.moved_from.as_deref(), Some(old.as_str()));
    assert!(h.app.wf.feed(20).unwrap().iter().any(|f| f["head"].as_str().unwrap().starts_with("moved ")));
    assert!(h.sent().iter().any(|s| s["threadId"] == "fork:1"));
    assert!(h.fake.organized().iter().any(|o| o["threadId"] == old.as_str() && o["action"] == "settle"));
    assert!(h.app.wf.cards_with(true).unwrap().iter().all(|c| c.offer.is_none()));
    let st = h.app.wf.snapshot().unwrap();
    let row = st["tree"].as_array().unwrap().iter().find(|t| t["ticket"] == "fork:1").cloned().unwrap();
    assert!(row["statusAt"].is_string(), "the move's read of the fork stamps its read time: {row}");

    mark(&h).await;
    assert_eq!(transfers(&h), 1);
    assert!(move_cards(&h).is_empty());
}

#[tokio::test]
async fn a_move_forks_from_the_run_that_hit_the_limit_not_the_last_completed_one() {
    for policy in ["auto", "ask"] {
        let h = moving(policy);
        let old = launch(&h, 54).await["thread"].as_str().unwrap().to_string();
        let (done, stopped) = (format!("run:{old}:1"), format!("run:{old}:2"));
        h.fake.update(&old, json!({"status": "failed", "itemCount": 10, "updatedAt": T0, "latestRunId": stopped}));
        h.fake.set_items(&old, vec![usage_limit_item(&stopped, "You've hit your usage limit. Try again later.")]);
        h.fake.set_runs(
            &old,
            vec![json!({"runId": stopped, "status": "failed"}), json!({"runId": done, "status": "completed"})],
        );

        let actions = mark(&h).await;
        if policy == "ask" {
            h.app.wf.answer(&move_cards(&h)[0].id, "move").await.unwrap();
        }

        assert!(move_cards(&h).is_empty(), "{policy}: {actions:?}");
        let fork = h.fake.thread("fork:1").unwrap_or_else(|| panic!("{policy}: {actions:?}"));
        assert_eq!(fork["forkedFromRun"], stopped, "{policy}");
    }
}

#[tokio::test]
async fn a_harness_without_pool_moves_neither_moves_nor_offers_a_limited_ticket() {
    for policy in ["auto", "ask"] {
        let h = moving(policy);
        let lacking = Features { interrupt: true, pool_moves: false };
        h.app.wf.set_harness(Arc::new(LimitedHarness::new(h.fake.clone(), lacking)));
        let ticket = launch(&h, 51).await;
        let old = ticket["thread"].as_str().unwrap().to_string();
        h.wf(&old, "join", json!({"parent": BOARD, "label": "widgets#51", "role": "ticket"})).await;
        limit_stop_on(&h, &old);

        let actions = mark(&h).await;

        assert!(move_cards(&h).is_empty(), "{policy}: {actions:?}");
        assert!(!actions.iter().any(|a| a.contains("moved ") || a.contains("offered")), "{policy}: {actions:?}");
        assert_eq!(transfers(&h), 0, "{policy}");
        assert!(!h.fake.calls().iter().any(|c| c == "t3_thread_configure"), "{policy}");
        assert!(h.app.store.link_get(&old).unwrap().is_some(), "{policy}");
    }
}

#[tokio::test]
async fn move_on_limit_auto_offers_the_card_when_the_move_fails() {
    let h = moving("auto");
    let ticket = launch(&h, 52).await;
    let (old, first) = (ticket["thread"].as_str().unwrap().to_string(), ticket["instanceId"].as_str().unwrap());
    let other = if first == "claude-a" { "claude-b" } else { "claude-a" };
    limit(&h, other, "2099-01-01T00:00:00Z");
    limit_stop_on(&h, &old);

    let actions = mark(&h).await;
    let cards = move_cards(&h);
    assert_eq!(cards.len(), 1, "{actions:?}");
    assert!(
        actions.iter().any(|a| a
            == &format!(
                "could not move {} off {first} automatically, so offered it as {}",
                cards[0].label.as_deref().unwrap(),
                cards[0].id
            )),
        "{actions:?}"
    );
    assert!(cards[0].text.contains(&format!("on {first} until")), "{}", cards[0].text);
    assert!(cards[0].text.contains("and moving it automatically failed: reply \"move\""), "{}", cards[0].text);
    let handle = cards[0].handle.clone().expect("the failure is kept with the card");
    let full = result(&h.exec(&format!("async () => (await wf.show('{handle}')).body")).await);
    let full = full.as_str().unwrap();
    assert!(full.contains("Pool opus has moveOnLimit \"auto\", but the move failed:"), "{full}");
    assert!(full.contains(other), "{full}");
    assert!(h.fake.configured().is_empty());

    mark(&h).await;
    assert_eq!(move_cards(&h).len(), 1);
    assert!(h.fake.configured().is_empty());
}

#[tokio::test]
async fn move_on_limit_never_opens_no_card_and_moves_nothing() {
    let h = moving("never");
    let ticket = launch(&h, 53).await;
    let (old, first) = (ticket["thread"].as_str().unwrap().to_string(), ticket["instanceId"].as_str().unwrap());
    limit_stop_on(&h, &old);
    let actions = mark(&h).await;
    assert!(actions.iter().any(|a| a.starts_with(&format!("limited {first} until"))), "{actions:?}");
    assert!(h.app.wf.cards_with(true).unwrap().iter().all(|c| c.offer.is_none()), "{actions:?}");
    assert_eq!(transfers(&h), 0);
    assert!(h.fake.configured().is_empty());
    assert_eq!(h.app.store.pick_by_thread(&old).unwrap().unwrap().instance_id, first);
}

#[tokio::test]
async fn move_on_limit_ask_keeps_the_card() {
    let h = moving("ask");
    let old = launch(&h, 54).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let cards = move_cards(&h);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].options, ["move", "wait"]);
    assert!(!cards[0].text.contains("automatically"), "{}", cards[0].text);
    assert_eq!(transfers(&h), 0);
    assert_eq!(moving_config("ask").unwrap().pools, config("weighted", two(1, 1), true).pools);
}

#[tokio::test]
async fn move_on_limit_is_shown_by_wf_pools() {
    let h = moving("auto");
    assert_eq!(result(&h.exec("async () => wf.pools()").await)[0]["moveOnLimit"], "auto");
    assert_eq!(result(&pooled("weighted", two(1, 1)).exec("async () => wf.pools()").await)[0]["moveOnLimit"], "ask");
}

#[test]
fn an_unknown_move_on_limit_fails_config_load() {
    let e = format!("{:#}", moving_config("sometimes").unwrap_err());
    assert!(e.contains("pool opus"), "{e}");
    assert!(e.contains("unknown variant `sometimes`, expected one of `ask`, `auto`, `never`"), "{e}");
}

#[tokio::test]
async fn move_on_limit_auto_reports_a_fork_it_could_not_resume() {
    let h = moving("auto");
    let old = launch(&h, 55).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    h.fake.fail_tool("t3_thread_send");
    let actions = mark(&h).await;
    assert!(move_cards(&h).is_empty(), "{actions:?}");
    let cards: Vec<_> =
        h.app.wf.cards().unwrap().into_iter().filter(|c| c.ticket.as_deref() == Some("fork:1")).collect();
    assert_eq!(cards.len(), 1, "{actions:?}");
    assert!(cards[0].text.contains("moved off claude-"), "{}", cards[0].text);
    assert!(cards[0].text.contains("to fork:1 on claude-"), "{}", cards[0].text);
    assert_eq!(cards[0].link.as_deref(), Some("https://t3/fork:1"));
    let handle = cards[0].handle.clone().unwrap();
    let full = result(&h.exec(&format!("async () => (await wf.show('{handle}')).body")).await);
    assert!(full.as_str().unwrap().contains("resuming the fork failed, so send it a message by hand"), "{full}");
    assert!(actions.iter().any(|a| a.ends_with(&format!("so reported it as {}", cards[0].id))), "{actions:?}");
}

const BACKGROUND_WORK: &str =
    "t3_thread_organize: orchestration_error: This thread is still running background agents or commands.";

fn refuse_settle(h: &H) {
    h.fake.fault(Rule::on("t3_thread_organize").fail(Failure::refused(BACKGROUND_WORK)));
}

fn limit_stop_again(h: &H, id: &str) {
    let (first, second) = (format!("run:{id}:1"), format!("run:{id}:2"));
    h.fake.update(id, json!({"status": "failed", "itemCount": 12, "updatedAt": T0, "latestRunId": second}));
    h.fake.set_items(id, vec![usage_limit_item(&second, "You've hit your usage limit. Try again later.")]);
    h.fake
        .set_runs(id, vec![json!({"runId": second, "status": "failed"}), json!({"runId": first, "status": "failed"})]);
}

fn report_cards(h: &H) -> Vec<inspan::board::Card> {
    h.app.wf.cards().unwrap().into_iter().filter(|c| c.offer.is_none() && c.kind == "report").collect()
}

fn settles(h: &H, id: &str) -> usize {
    h.fake.organized().iter().filter(|o| o["threadId"] == id && o["action"] == "settle").count()
}

async fn moved_once(h: &H, n: u64, policy: &str) -> String {
    let old = launch(h, n).await["thread"].as_str().unwrap().to_string();
    h.wf(&old, "join", json!({"parent": BOARD, "label": format!("widgets#{n}"), "role": "ticket"})).await;
    limit_stop_on(h, &old);
    mark(h).await;
    if policy == "ask" {
        h.app.wf.answer(&move_cards(h)[0].id, "move").await.unwrap();
    }
    assert_eq!(transfers(h), 1, "{policy}");
    old
}

#[tokio::test]
async fn a_moved_thread_that_hits_the_limit_again_is_neither_forked_nor_offered_again() {
    for policy in ["auto", "ask"] {
        for settle_fails in [true, false] {
            for restart in [true, false] {
                let case = format!("{policy}, settle_fails={settle_fails}, restart={restart}");
                let mut h = moving(policy);
                if settle_fails {
                    refuse_settle(&h);
                }
                let old = moved_once(&h, 61, policy).await;
                if restart {
                    h.reopen();
                }

                limit_stop_again(&h, &old);
                let actions = mark(&h).await;

                assert_eq!(transfers(&h), 1, "{case}: {actions:?}");
                assert!(move_cards(&h).is_empty(), "{case}: {actions:?}");
                assert_eq!(h.app.store.link_get("fork:1").unwrap().unwrap().label, "widgets#61", "{case}");
            }
        }
    }
}

#[tokio::test]
async fn an_automatic_move_that_moved_no_link_reuses_its_fork_from_the_card() {
    let h = moving("auto");
    let old = launch(&h, 71).await["thread"].as_str().unwrap().to_string();
    h.wf(&old, "join", json!({"parent": BOARD, "label": "widgets#71", "role": "ticket"})).await;
    limit_stop_on(&h, &old);
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_pick BEFORE UPDATE ON pool_picks BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
    )
    .unwrap();
    mark(&h).await;
    db.execute_batch("DROP TRIGGER no_pick;").unwrap();
    mark(&h).await;
    assert_eq!((transfers(&h), settles(&h, &old)), (1, 0));
    assert_eq!((move_cards(&h).len(), report_cards(&h).len()), (1, 0));

    let out = h.app.wf.answer(&move_cards(&h)[0].id, "move").await.unwrap();

    assert_eq!(out["thread"], "fork:1", "{out}");
    assert_eq!((transfers(&h), settles(&h, &old)), (1, 1));
}

#[tokio::test]
async fn a_moved_thread_stays_moved_after_its_picks_are_pruned() {
    let h = moving("auto");
    let old = moved_once(&h, 62, "auto").await;
    let filler = h.app.store.picks("opus", 1).unwrap().remove(0);
    let filler = inspan::store::PickRecord { thread: None, moved_from: None, handle: None, ..filler };
    h.app.store.pick_add_all(&vec![(filler, BTreeMap::new()); 2200]).unwrap();
    assert!(h.app.store.pick_by_thread("fork:1").unwrap().is_none(), "the move's pick is pruned");

    limit_stop_again(&h, &old);
    mark(&h).await;

    assert_eq!(transfers(&h), 1);
    assert!(move_cards(&h).is_empty());
}

#[tokio::test]
async fn a_move_card_left_open_on_a_moved_thread_is_refused_and_then_closed() {
    let h = moving("ask");
    let old = launch(&h, 63).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(&h, &old);
    mark(&h).await;
    let card = move_cards(&h).remove(0);
    let pick = h.app.store.pick_by_thread(&old).unwrap().unwrap();
    let pick = inspan::store::PickRecord { thread: None, ..pick };
    let seq = h.app.store.pick_add(&pick, &BTreeMap::new()).unwrap();
    h.app
        .store
        .rebind(&inspan::store::Rebind {
            old: &old,
            new: "mcp:elsewhere",
            link: None,
            board: BOARD,
            card: None,
            pick: seq,
            summary: "moved",
            at: T0,
        })
        .unwrap();

    let e = format!("{:#}", h.app.wf.answer(&card.id, "move").await.unwrap_err());
    assert!(e.contains("was already moved to mcp:elsewhere, so nothing was moved"), "{e}");
    assert_eq!(transfers(&h), 0);

    mark(&h).await;
    assert!(move_cards(&h).is_empty());
    let closed = h.app.wf.cards_with(true).unwrap().into_iter().find(|c| c.id == card.id).unwrap();
    assert_eq!(closed.resolution.as_deref(), Some("the thread was already moved"));
}

#[tokio::test]
async fn a_fork_that_hits_the_limit_itself_can_still_move() {
    for policy in ["auto", "ask"] {
        let h = moving(policy);
        let old = moved_once(&h, 64, policy).await;
        h.fake.update(&old, json!({"status": "completed"}));
        let first = h.fake.thread(&old).unwrap()["providerInstanceId"].as_str().unwrap().to_string();
        h.app.store.limit_clear(&first).unwrap();
        h.fake.update("fork:1", json!({"latestRunId": "run:fork:1:1"}));
        limit_stop_on(&h, "fork:1");

        let actions = mark(&h).await;
        if policy == "ask" {
            h.app.wf.answer(&move_cards(&h)[0].id, "move").await.unwrap();
        }

        assert_eq!(transfers(&h), 2, "{policy}: {actions:?}");
        assert_eq!(h.app.store.link_get("fork:2").unwrap().unwrap().label, "widgets#64", "{policy}");
    }
}

#[tokio::test]
async fn a_thread_t3_refused_to_settle_is_settled_later_and_its_report_card_closes() {
    let mut h = moving("auto");
    refuse_settle(&h);
    let old = moved_once(&h, 65, "auto").await;
    let card = report_cards(&h).remove(0);
    assert_eq!(card.ticket.as_deref(), Some("fork:1"));
    let full = result(&h.exec(&format!("async () => (await wf.show('{}')).body", card.handle.unwrap())).await);
    assert!(full.as_str().unwrap().contains("still running background agents or commands"), "{full}");

    h.reopen();
    assert!(mark(&h).await.is_empty());
    assert_eq!((settles(&h, &old), report_cards(&h).len()), (0, 1), "T3 still refuses");

    h.fake.clear_faults();
    h.fake.update(&old, json!({"status": "running"}));
    mark(&h).await;
    assert_eq!((settles(&h, &old), report_cards(&h).len()), (0, 1), "the old thread runs again");

    h.fake.update(&old, json!({"status": "completed"}));
    let actions = mark(&h).await;
    assert_eq!(actions, [format!("finished moving {old} to fork:1: the old thread settled")]);
    assert_eq!((settles(&h, &old), report_cards(&h).len()), (1, 0));

    mark(&h).await;
    assert_eq!(settles(&h, &old), 1);
}

#[tokio::test]
async fn a_settle_refused_after_answering_a_move_card_is_retried_too() {
    let h = moving("ask");
    refuse_settle(&h);
    let old = moved_once(&h, 66, "ask").await;
    assert_eq!(settles(&h, &old), 0);

    h.fake.clear_faults();
    mark(&h).await;

    assert_eq!(settles(&h, &old), 1);
}

#[tokio::test]
async fn a_later_settle_leaves_the_card_that_asks_to_resume_the_fork() {
    let h = moving("auto");
    refuse_settle(&h);
    h.fake.fail_tool("t3_thread_send");
    let old = moved_once(&h, 67, "auto").await;
    assert_eq!(report_cards(&h).len(), 1);

    h.fake.clear_faults();
    mark(&h).await;

    assert_eq!(settles(&h, &old), 1);
    assert_eq!(report_cards(&h).len(), 1, "the fork still needs a message");
}

#[tokio::test]
async fn an_old_thread_that_is_gone_or_put_away_ends_the_settle_retry() {
    for (put_away, why) in [
        (Some(json!({"settled": true})), "the old thread settled"),
        (Some(json!({"archived": true})), "the old thread was archived"),
        (None, "the old thread is gone"),
    ] {
        let h = moving("auto");
        refuse_settle(&h);
        let old = moved_once(&h, 68, "auto").await;
        match put_away {
            Some(patch) => h.fake.update(&old, patch),
            None => h.fake.remove(&old),
        }

        let actions = mark(&h).await;

        assert_eq!(actions, [format!("finished moving {old} to fork:1: {why}")]);
        assert!(report_cards(&h).is_empty(), "{why}");
        assert!(mark(&h).await.is_empty(), "{why}");
    }
}

async fn cut_off_at(h: &mut H, n: u64, tool: &str) -> String {
    let old = launch(h, n).await["thread"].as_str().unwrap().to_string();
    limit_stop_on(h, &old);
    let gate = Gate::new();
    h.fake.fault(Rule::on(tool).gate(&gate));
    let app = h.app.clone();
    let pass = tokio::spawn(async move { app.wf.mark_limits().await });
    gate.arrived().await;
    pass.abort();
    assert!(pass.await.unwrap_err().is_cancelled());
    h.fake.clear_faults();
    h.reopen();
    old
}

#[tokio::test]
async fn a_move_cut_off_while_settling_the_old_thread_settles_it_without_a_report() {
    let mut h = moving("auto");
    let old = cut_off_at(&mut h, 72, "t3_thread_organize").await;

    let actions = mark(&h).await;

    assert!(report_cards(&h).is_empty(), "{actions:?}");
    assert_eq!((transfers(&h), settles(&h, &old)), (1, 1));
}

#[tokio::test]
async fn a_full_board_delays_the_cut_off_report_but_not_the_settle() {
    let mut h = moving("auto");
    let old = cut_off_at(&mut h, 74, "t3_thread_send").await;
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    let messages = || db.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get::<_, i64>(0)).unwrap();
    for id in inspan::wf::waiting_ids() {
        let item = inspan::store::WaitingItem { id, text: "held".into(), from: None, link: None, at: T0.into() };
        h.app.store.waiting_insert(BOARD, &item, None).unwrap();
    }
    let before = messages();

    mark(&h).await;
    mark(&h).await;
    assert_eq!((settles(&h, &old), messages()), (1, before));

    h.app.store.waiting_resolve(BOARD, "a1", None, T0).unwrap();
    mark(&h).await;
    mark(&h).await;
    let cards: Vec<_> = report_cards(&h).into_iter().filter(|c| c.ticket.as_deref() == Some("fork:1")).collect();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].text.contains("may not have been resumed"), "{}", cards[0].text);
    assert_eq!(settles(&h, &old), 1);
}

#[tokio::test]
async fn a_failed_resume_is_still_reported_when_the_settle_is_cut_off() {
    let mut h = moving("auto");
    h.fake.fail_tool("t3_thread_send");
    let old = cut_off_at(&mut h, 73, "t3_thread_organize").await;

    let actions = mark(&h).await;

    let cards = report_cards(&h);
    assert_eq!(cards.len(), 1, "{actions:?}");
    assert!(cards[0].text.contains("may not have been resumed"), "{}", cards[0].text);
    assert_eq!((transfers(&h), settles(&h, &old)), (1, 1));
}

#[tokio::test]
async fn a_move_cut_off_before_it_resumed_the_fork_is_reported_once() {
    let mut h = moving("auto");
    let old = cut_off_at(&mut h, 69, "t3_thread_send").await;

    let actions = mark(&h).await;

    let cards = report_cards(&h);
    assert_eq!(cards.len(), 1, "{actions:?}");
    assert_eq!(cards[0].ticket.as_deref(), Some("fork:1"));
    assert_eq!(cards[0].link.as_deref(), Some("https://t3/fork:1"));
    assert!(cards[0].text.contains("may not have been resumed"), "{}", cards[0].text);
    assert_eq!((transfers(&h), settles(&h, &old)), (1, 1));
    mark(&h).await;
    assert_eq!(report_cards(&h).len(), 1);
}

#[tokio::test]
async fn a_move_that_keeps_its_thread_neither_settles_nor_retires_it() {
    let h = moving("auto");
    let old = launch(&h, 70).await["thread"].as_str().unwrap().to_string();
    h.app.store.meta_set(&format!("move_fork:{old}:run:{old}:1"), &old).unwrap();
    limit_stop_on(&h, &old);
    mark(&h).await;
    assert_eq!(h.app.store.pick_by_thread(&old).unwrap().unwrap().moved_from.as_deref(), Some(old.as_str()));
    assert_eq!(settles(&h, &old), 0);

    for id in ["claude-a", "claude-b"] {
        h.app.store.limit_clear(id).unwrap();
    }
    limit_stop_again(&h, &old);
    mark(&h).await;

    assert_eq!(transfers(&h), 1);
    assert!(h.app.store.pick_by_thread("fork:1").unwrap().is_some());
}

struct Claude {
    h: H,
    api: Arc<inspan::fake::FakeUsageApi>,
}

fn claude_pool() -> Claude {
    let members = json!([{"instanceId": "claudeAgent", "reserve": 40}, {"instanceId": "claude-b", "weight": 2}]);
    let h = pooled_on(config("weighted", members, true));
    h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &[OPUS]),
        provider("claude-b", "claudeAgent", &[OPUS]),
        provider("codex", "codex", &["gpt-6-astra"]),
    ]);
    let root = h.dir.path().join("usage");
    let second = root.join("claude-b-home");
    let settings = json!({"providerInstances": {
        "claude-b": {"driver": "claudeAgent", "config": {"homePath": second}},
        "codex": {"driver": "codex", "config": {}},
    }});
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("settings.json"), settings.to_string()).unwrap();
    claude_home(&root.join(".claude"), "tok-default");
    claude_home(&second, "tok-b");
    let api = Arc::new(inspan::fake::FakeUsageApi::default());
    let claude = inspan::claude_usage::ClaudeUsage::new(api.clone(), h.clock.clone(), root.clone());
    let source =
        inspan::usage::T3Usage::new(root.join("settings.json")).with(inspan::claude_usage::DRIVER, Arc::new(claude));
    h.app.wf.set_usage_source(Some(Arc::new(source)));
    Claude { h, api }
}

fn claude_home(home: &std::path::Path, token: &str) {
    std::fs::create_dir_all(home).unwrap();
    let creds = json!({"claudeAiOauth": {"accessToken": token, "expiresAt": 4_102_444_800_000_i64}});
    std::fs::write(home.join(".credentials.json"), creds.to_string()).unwrap();
}

#[cfg(target_os = "linux")]
fn origin_overridden() -> bool {
    std::env::var("INSPAN_T3_ORIGIN").is_ok_and(|v| !v.is_empty())
}

#[cfg(target_os = "linux")]
struct FakeServer(std::process::Child);

#[cfg(target_os = "linux")]
impl Drop for FakeServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "linux")]
fn t3_server(exe: &str, t3_home: &std::path::Path, claude_config_dir: &std::path::Path) -> FakeServer {
    use std::io::BufRead;
    use std::os::unix::process::CommandExt;
    let bin = t3_home.join("bin").join(exe);
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::copy(std::fs::canonicalize("/bin/bash").unwrap(), &bin).unwrap();
    let userdata = t3_home.join("userdata");
    std::fs::create_dir_all(&userdata).unwrap();
    let lock = std::ffi::CString::new(userdata.join("server-owner.sqlite").as_os_str().as_encoded_bytes()).unwrap();
    let spawn = || {
        let lock = lock.clone();
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg0("bash")
            .args(["-c", "exec {db}<>\"$1\" || exit 1; printf 'ready\\n'; read -r _", "bash"])
            .arg(userdata.join("statev2.sqlite"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .env_clear()
            .env("T3CODE_HOME", t3_home.with_file_name("other"))
            .env("CLAUDE_CONFIG_DIR", claude_config_dir);
        // Opening the lock only in the child avoids a duplicate fd whose close on exec releases the lock.
        unsafe {
            cmd.pre_exec(move || {
                let fd = libc::open(lock.as_ptr(), libc::O_CREAT | libc::O_RDWR, 0o600);
                if fd == -1 || libc::lockf(fd, libc::F_TLOCK, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        cmd.spawn()
    };
    let mut tries = 0;
    let child = loop {
        match spawn() {
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => break r.unwrap(),
        }
    };
    // Wait for the child to reach userspace before publishing its PID: on Linux, Command::spawn
    // can return before /proc/<pid>/environ is populated.
    let mut server = FakeServer(child);
    let mut ready = String::new();
    std::io::BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut ready)
        .expect("read fake t3 server readiness");
    assert_eq!(ready, "ready\n", "fake t3 server exited before readiness: {:?}", server.0.try_wait());
    std::thread::sleep(std::time::Duration::from_millis(20));
    let runtime = json!({
        "pid": server.0.id(), "port": 3773, "ownerId": "test-owner",
        "startedAt": jiff::Timestamp::now().to_string()
    });
    std::fs::write(userdata.join("server-runtime.json"), runtime.to_string()).unwrap();
    server
}

#[cfg(target_os = "linux")]
#[test]
fn the_fake_t3_server_keeps_its_owner_lock_on_any_fd() {
    use std::os::fd::IntoRawFd;
    let dir = tempfile::tempdir().unwrap();
    for k in 0..12 {
        let held: Vec<i32> = (0..k).map(|_| std::fs::File::open("/dev/null").unwrap().into_raw_fd()).collect();
        let home = dir.path().join(format!("t3-{k}"));
        let _server = t3_server("t3code", &home, &dir.path().join("account"));
        let found = inspan::claude_usage::t3_config_dir(&home);
        for fd in held {
            unsafe { libc::close(fd) };
        }
        assert_eq!(found.unwrap(), Some(dir.path().join("account")), "{k} extra fds");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_stale_runtime_cannot_select_another_t3_homes_claude_account() {
    let dir = tempfile::tempdir().unwrap();
    let stale = dir.path().join("stale");
    let live = dir.path().join("live");
    let other_account = dir.path().join("other-account");
    for exe in ["t3", "t3code"] {
        let server = t3_server(exe, &live, &other_account);
        let owner = t3_server(exe, &stale, &dir.path().join("original-account"));
        let file = stale.join("userdata/server-runtime.json");
        let runtime = json!({
            "pid": server.0.id(), "port": 3773, "ownerId": "previous-owner",
            "startedAt": jiff::Timestamp::now().to_string()
        });
        std::fs::write(&file, runtime.to_string()).unwrap();
        assert!(inspan::t3_http::server_identity_in(&stale).is_err(), "{exe}");
        drop(owner);
        assert!(inspan::claude_usage::t3_config_dir(&stale).is_err(), "{exe}");
        assert_eq!(inspan::claude_usage::t3_config_dir(&live).unwrap(), Some(other_account.clone()));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_replacement_holding_the_lock_cannot_use_its_predecessors_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let server = t3_server("t3code", home, &home.join("replacement-account"));
    let runtime = json!({
        "pid": server.0.id(), "port": 3773, "ownerId": "previous-owner",
        "startedAt": "2000-01-01T00:00:00Z"
    });
    std::fs::write(home.join("userdata/server-runtime.json"), runtime.to_string()).unwrap();
    assert!(inspan::claude_usage::t3_config_dir(home).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn a_legacy_runtime_must_match_the_server_home_and_lifetime() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("live");
    let account = dir.path().join("account");
    let server = t3_server("t3", &home, &account);
    let file = home.join("userdata/server-runtime.json");
    let mut runtime = json!({"pid": server.0.id(), "port": 3773, "startedAt": jiff::Timestamp::now().to_string()});
    std::fs::write(&file, runtime.to_string()).unwrap();
    assert_eq!(inspan::claude_usage::t3_config_dir(&home).unwrap(), Some(account));
    let other = dir.path().join("other");
    std::fs::create_dir_all(other.join("userdata")).unwrap();
    std::fs::File::create(other.join("userdata/statev2.sqlite")).unwrap();
    std::fs::copy(&file, other.join("userdata/server-runtime.json")).unwrap();
    assert!(inspan::claude_usage::t3_config_dir(&other).is_err());
    runtime["startedAt"] = json!("2000-01-01T00:00:00Z");
    std::fs::write(&file, runtime.to_string()).unwrap();
    assert!(inspan::claude_usage::t3_config_dir(&home).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn claude_config_dir_comes_from_a_t3_or_t3code_server_only() {
    if origin_overridden() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prime = dir.path().join("prime");
    for exe in ["t3", "t3code"] {
        let t3_home = dir.path().join(exe);
        let _server = t3_server(exe, &t3_home, &prime);
        assert_eq!(inspan::claude_usage::t3_config_dir(&t3_home).unwrap(), Some(prime.clone()), "{exe}");
    }
    let t3_home = dir.path().join("other");
    let _server = t3_server("node", &t3_home, &prime);
    let err = format!("{:#}", inspan::claude_usage::t3_config_dir(&t3_home).unwrap_err());
    assert!(err.contains("names no live t3 or t3code process"), "{err}");
    let t3_home = dir.path().join("refused");
    let server = t3_server("t3code", &t3_home, &prime);
    let runtime = json!({"pid": server.0.id(), "origin": "http://t3.acme.example:3773"});
    std::fs::write(t3_home.join("userdata").join("server-runtime.json"), runtime.to_string()).unwrap();
    let err = format!("{:#}", inspan::claude_usage::t3_config_dir(&t3_home).unwrap_err());
    assert!(err.contains("inspan refuses the T3 Code origin http://t3.acme.example:3773"), "{err}");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_default_claude_instance_reads_usage_through_a_t3code_server() {
    if origin_overridden() {
        return;
    }
    let members = json!([{"instanceId": "claudeAgent", "weight": 4, "reserve": 20}, {"instanceId": "claude-b"}]);
    let h = pooled_on(config("weighted", members, true));
    h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &[OPUS]),
        provider("claude-b", "claudeAgent", &[OPUS]),
    ]);
    let root = h.dir.path().join("usage");
    let (prime, second, t3_home) = (root.join("prime"), root.join("claude-b-home"), root.join("t3"));
    std::fs::create_dir_all(&root).unwrap();
    let settings =
        json!({"providerInstances": {"claude-b": {"driver": "claudeAgent", "config": {"homePath": second}}}});
    std::fs::write(root.join("settings.json"), settings.to_string()).unwrap();
    claude_home(&prime, "tok-prime");
    claude_home(&second, "tok-b");
    let _server = t3_server("t3code", &t3_home, &prime);
    let api = Arc::new(inspan::fake::FakeUsageApi::default());
    let week = "2026-11-20T12:00:00Z";
    api.windows("tok-prime", Some((30.0, RESET)), Some((10.0, week)));
    api.windows("tok-b", None, Some((23.0, week)));
    let claude = inspan::claude_usage::ClaudeUsage::new(api.clone(), h.clock.clone(), root.clone())
        .with_config_dir(move || inspan::claude_usage::t3_config_dir(&t3_home));
    let source =
        inspan::usage::T3Usage::new(root.join("settings.json")).with(inspan::claude_usage::DRIVER, Arc::new(claude));
    h.app.wf.set_usage_source(Some(Arc::new(source)));
    let stats = result(&h.exec("async () => wf.usageStats({ window: '24h' })").await);
    let member = |id: &str| stats["members"].as_array().unwrap().iter().find(|m| m["instanceId"] == id).cloned();
    let prime = member("claudeAgent").expect("claudeAgent is a member");
    assert_eq!((prime["usageLeft"].as_f64(), prime["status"].as_str()), (Some(70.0), Some("ready")), "{stats}");
    assert_eq!(member("claude-b").unwrap()["usageLeft"], 77.0);
    let picks = launches(&h, 1, 5).await;
    assert_eq!(tally(&picks, "claudeAgent"), 4, "{picks:?}");
    assert!(api.calls().contains(&"tok-prime".to_string()), "{:?}", api.calls());
}

#[derive(Clone, Default)]
struct Logs(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn capture(&self) -> tracing::subscriber::DefaultGuard {
        let logs = self.clone();
        let sub = tracing_subscriber::fmt().with_ansi(false).with_writer(move || logs.clone()).finish();
        tracing::subscriber::set_default(sub)
    }

    fn lines(&self, needle: &str) -> Vec<String> {
        let all = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        all.lines().filter(|l| l.contains(needle)).map(String::from).collect()
    }
}

#[tokio::test]
async fn a_reserved_member_without_a_reading_is_logged_once_with_the_reason() {
    let logs = Logs::default();
    let _g = logs.capture();
    let h = pooled("weighted", json!([{"instanceId": "claude-a", "reserve": 30}, {"instanceId": "claude-b"}]));
    let u = usage(&h);
    u.set("claude-b", 80.0, None);
    u.set_unread("claude-a", "the OAuth token has expired");
    for _ in 0..3 {
        assert_eq!(pick(&h).await["instanceId"], "claude-b");
    }
    let held = "usage of claude-a not read, so its reserve (30% in pool opus) holds it until every other member \
                is out: the OAuth token has expired";
    assert_eq!(logs.lines("usage of claude-a").len(), 1, "{:?}", logs.lines("usage of"));
    assert!(logs.lines("usage of claude-a")[0].contains(held), "{:?}", logs.lines("usage of"));
    u.set("claude-a", 50.0, None);
    pick(&h).await;
    pick(&h).await;
    assert_eq!(logs.lines("usage of claude-a read again").len(), 1);
    u.set_unread("claude-a", "the usage endpoint answered HTTP 500");
    pick(&h).await;
    pick(&h).await;
    assert_eq!(logs.lines("not read, so its reserve").len(), 2, "{:?}", logs.lines("usage of"));
    assert!(logs.lines("usage of claude-b").is_empty(), "{:?}", logs.lines("usage of"));
    u.set_fails(true);
    pick(&h).await;
    pick(&h).await;
    let down = logs.lines("the usage source did not answer");
    assert_eq!(down.len(), 2, "one line per member, not per pick: {down:?}");
}

#[tokio::test]
async fn claude_usage_feeds_the_pool_and_its_reserve() {
    let Claude { h, api } = claude_pool();
    let week = "2026-11-20T12:00:00Z";
    api.windows("tok-default", Some((20.0, RESET)), Some((35.0, week)));
    api.windows("tok-b", None, Some((10.0, week)));
    let pools = result(&h.exec("async () => wf.pools()").await);
    let members = &pools[0]["members"];
    assert_eq!(members[0]["usageLeft"], 65.0, "{members}");
    assert_eq!(members[0]["usageResetsAt"], week);
    assert_eq!(members[0]["usageResetsAtLocal"], "2026-11-20 05:00 MST");
    assert_eq!(members[1]["usageLeft"], 90.0);
    let picks = launches(&h, 1, 6).await;
    assert_eq!((tally(&picks, "claudeAgent"), tally(&picks, "claude-b")), (2, 4), "{picks:?}");
    api.windows("tok-default", Some((60.0, RESET)), None);
    h.clock.advance_minutes(5);
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-b");
    assert_eq!(r["skipped"], json!([{"instanceId": "claudeAgent", "reason": "held at its 40% reserve with 40% left"}]));
    assert_eq!(api.calls().len(), 4, "one read per home per five minutes: {:?}", api.calls());
}

#[tokio::test]
async fn an_unreadable_claude_home_reports_no_usage_and_keeps_picking() {
    let Claude { h, api } = claude_pool();
    api.windows("tok-b", None, Some((10.0, "2026-11-20T12:00:00Z")));
    let pools = result(&h.exec("async () => wf.pools()").await);
    assert_eq!(pools[0]["members"][0]["usageLeft"], Value::Null);
    assert_eq!(pools[0]["members"][1]["usageLeft"], 90.0);
    assert_eq!(pick(&h).await["instanceId"], "claude-b");
}

#[test]
fn headroom_loads_now_that_usage_has_a_source() {
    let c = config("headroom", two(1, 1), false);
    assert_eq!(c.pools["opus"].strategy, "headroom");
}

fn reserve_of(m: &Value) -> (f64, bool) {
    (m["reserve"].as_f64().unwrap(), m["reserveInherited"].as_bool().unwrap())
}

fn with_instances(members: Value, instances: Value) -> H {
    let mut c = json!({"pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "effort": "high",
                                          "members": members}},
                       "board": {"pool": "opus", "askPool": "opus"}});
    c["instances"] = instances;
    pooled_on(Config::from_value(c).unwrap())
}

#[test]
fn config_load_checks_instance_reserves_and_keeps_numeric_member_reserves() {
    let bad = |instances: Value| format!("{:#}", Config::from_value(json!({"instances": instances})).unwrap_err());
    assert!(
        bad(json!({"claude-a": {"reserve": 101}})).contains("instance claude-a: reserve must be between 0 and 100")
    );
    assert!(bad(json!({"claude-a": {"reserve": -1}})).contains("reserve must be between 0 and 100"));
    assert!(bad(json!({"claude-a": {"reserve": f64::INFINITY}})).contains("instances.claude-a.reserve"));
    assert!(bad(json!({" ": {"reserve": 5}})).contains("an instance needs an id"));
    assert!(bad(json!({"claude-a": {"reserv": 5}})).contains("unknown field `reserv`"));
    let c = Config::from_value(json!({
        "instances": {"claude-a": {"reserve": 40}, "claude-b": {}},
        "pools": {"opus": {"driver": "claudeAgent", "model": OPUS,
                           "members": [{"instanceId": "claude-a", "reserve": 30}, {"instanceId": "claude-b"},
                                       {"instanceId": "claude-c", "reserve": 0}]}}
    }))
    .unwrap();
    let m = &c.pools["opus"].members;
    assert_eq!((m[0].reserve, m[1].reserve, m[2].reserve), (Some(30.0), None, Some(0.0)));
    assert_eq!(m[0].reserve_in(&c.instances), Reserve { percent: 30.0, inherited: false });
    assert_eq!(m[1].reserve_in(&c.instances), Reserve { percent: 0.0, inherited: true });
    assert_eq!(c.instances["claude-b"].reserve, 0.0);
    assert!(Config::default().instances.is_empty());
}

#[tokio::test]
async fn a_member_without_a_reserve_inherits_its_instances_default() {
    let h = with_instances(
        json!([{"instanceId": "claude-a", "weight": 5}, {"instanceId": "claude-b"}]),
        json!({"claude-a": {"reserve": 30}}),
    );
    assert_eq!(launches(&h, 1, 3).await, ["claude-b"; 3]);
    let u = usage(&h);
    u.set("claude-a", 20.0, None);
    let r = pick(&h).await;
    assert_eq!(r["skipped"], json!([{"instanceId": "claude-a", "reason": "held at its 30% reserve with 20% left"}]));
    u.set("claude-a", 50.0, None);
    assert_eq!(pick(&h).await["instanceId"], "claude-a");
    let pools = result(&h.exec("async () => wf.pools()").await);
    let m = &pools[0]["members"];
    assert_eq!(reserve_of(&m[0]), (30.0, true));
    assert_eq!(reserve_of(&m[1]), (0.0, true));
}

#[tokio::test]
async fn a_reserve_inherited_without_usage_makes_a_last_resort() {
    let h = with_instances(
        json!([{"instanceId": "claude-a", "weight": 5}, {"instanceId": "claude-b"}]),
        json!({"claude-a": {"reserve": 30}}),
    );
    limit(&h, "claude-b", "2026-11-17T21:00:00Z");
    let r = pick(&h).await;
    assert_eq!(r["instanceId"], "claude-a");
    assert!(r["reason"].as_str().unwrap().contains("last resort: claude-a holds a 30% reserve"), "{r}");
}

#[tokio::test]
async fn an_explicit_member_reserve_overrides_the_instance_default() {
    let h = with_instances(
        json!([{"instanceId": "claude-a", "reserve": 0}, {"instanceId": "claude-b", "reserve": 10}]),
        json!({"claude-a": {"reserve": 30}, "claude-b": {"reserve": 50}}),
    );
    let u = usage(&h);
    u.set("claude-a", 20.0, None);
    u.set("claude-b", 20.0, None);
    let picks = launches(&h, 1, 4).await;
    assert_eq!((tally(&picks, "claude-a"), tally(&picks, "claude-b")), (2, 2), "{picks:?}");
    u.set("claude-b", 5.0, None);
    let r = pick(&h).await;
    assert_eq!(r["skipped"], json!([{"instanceId": "claude-b", "reason": "held at its 10% reserve with 5% left"}]));
    let pools = result(&h.exec("async () => wf.pools()").await);
    let m = &pools[0]["members"];
    assert_eq!(reserve_of(&m[0]), (0.0, false));
    assert_eq!(reserve_of(&m[1]), (10.0, false));
}

#[tokio::test]
async fn a_sole_member_with_an_inherited_reserve_drops_the_suggestion() {
    let h = with_instances(
        json!([{"instanceId": "claude-b"}, {"instanceId": "claude-off"}]),
        json!({"claude-b": {"reserve": 20}}),
    );
    assert_eq!(
        warnings(&h).await,
        [format!("only claude-b can run {OPUS}, so the pool launches nothing while claude-b is out.")]
    );
    let h = with_instances(
        json!([{"instanceId": "claude-b", "reserve": 0}, {"instanceId": "claude-off"}]),
        json!({"claude-b": {"reserve": 20}}),
    );
    assert!(warnings(&h).await[0].ends_with("Set a reserve on claude-b to keep room for the work only it can run."));
}

#[tokio::test]
async fn usage_stats_holds_a_member_at_its_inherited_reserve() {
    let h = with_instances(
        json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b"}]),
        json!({"claude-a": {"reserve": 30}}),
    );
    let u = usage(&h);
    u.set("claude-a", 20.0, None);
    let v = result(&h.exec("async () => wf.usageStats()").await);
    let m = &v["members"];
    assert_eq!(m[0]["status"], "reserve");
    assert_eq!(reserve_of(&m[0]), (30.0, true));
    assert_eq!(m[1]["status"], "ready");
}

fn credits(h: &H) -> BTreeMap<String, i64> {
    h.app.store.pool_credits("opus").unwrap().into_iter().filter(|(_, c)| *c != 0).collect()
}

fn unbound_picks(h: &H) -> usize {
    h.app.store.picks("opus", 100).unwrap().iter().filter(|p| p.thread.is_none()).count()
}

fn bound_threads(h: &H) -> Vec<String> {
    let mut picks = h.app.store.picks("opus", 100).unwrap();
    picks.reverse();
    picks.into_iter().filter_map(|p| p.thread).collect()
}

async fn hold_and_drop<F: std::future::Future>(fut: F, gate: &Gate) {
    tokio::select! {
        _ = fut => panic!("the caller finished while a fake still held its call"),
        _ = gate.arrived() => {}
    }
}

async fn settle(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..2_500 {
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    panic!("{what} never settled");
}

fn refuse_launch(h: &H) {
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("t3_thread_launch: launch refused")));
}

#[tokio::test]
async fn a_failed_board_launch_rolls_back_its_pick() {
    let steady = pooled("weighted", two(1, 3));
    let all = launches(&steady, 1, 2).await;
    let h = pooled("weighted", two(1, 3));
    let first = launch(&h, 1).await;
    assert_eq!(bound_threads(&h), vec![first["thread"].as_str().unwrap().to_string()]);
    let before = credits(&h);
    assert!(!before.is_empty());
    refuse_launch(&h);
    let failed = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2' })").await;
    assert!(err_text(&failed).contains("launch refused"), "{}", failed.text);
    assert_eq!(credits(&h), before);
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.app.store.picks("opus", 100).unwrap().len(), 1);
    let next = launch(&h, 3).await;
    assert_eq!([first["instanceId"].as_str().unwrap(), next["instanceId"].as_str().unwrap()], [&all[0], &all[1]]);
    assert_eq!(credits(&h), credits(&steady));
    assert_eq!(bound_threads(&h).len(), 2);
}

#[tokio::test]
async fn a_board_launch_t3_answers_without_a_thread_rolls_back_its_pick() {
    let h = pooled("weighted", two(1, 3));
    h.fake.set_launch_without_thread(true);
    let failed = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await;
    assert!(err_text(&failed).contains("returned no threadId"), "{}", failed.text);
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
    let ask = h.app.wf.ask("Anything waiting?").await.unwrap_err();
    assert!(format!("{ask:#}").contains("returned no threadId"), "{ask:#}");
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_board_ask_and_dispatch_roll_back_their_picks() {
    let h = pooled("weighted", two(1, 3));
    refuse_launch(&h);
    assert!(h.app.wf.ask("Anything waiting?").await.is_err());
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
    refuse_launch(&h);
    let args =
        DispatchArgs { project: "p-widgets".into(), request: "Cut a release.".into(), title: None, profile: None };
    let out = h.app.wf.dispatch_request(None, args).await.unwrap();
    assert_eq!(out["ok"], false, "{out}");
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.picks("opus", 100).unwrap().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_jira_launch_stopped_by_a_reload_before_dispatch_rolls_back_its_pick() {
    let trackers = json!({"pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "effort": "high",
                                             "strategy": "weighted", "members": two(1, 3)}},
                          "board": {"pool": "opus", "askPool": "opus"},
                          "trackers": {"jira": {"PROJ": "p-widgets"}}});
    let h = pooled_on(Config::from_value(trackers.clone()).unwrap());
    let seen = h.fake.calls().iter().filter(|op| *op == "orchestrator_capabilities").count();
    let gate = Gate::new();
    h.fake.fault(Rule::on("orchestrator_capabilities").call(seen + 1).gate(&gate));
    let args = LaunchArgs {
        node: None,
        issue: "PROJ-12".into(),
        parent_issue: None,
        part: None,
        project: None,
        title: None,
        model: None,
        effort: None,
        profile: None,
        note: None,
    };
    let wf = h.app.wf.clone();
    let launching = tokio::spawn(async move { wf.launch_ticket(args).await });
    gate.arrived().await;
    let file = h.dir.path().join("inspan-config.json");
    std::fs::write(&file, trackers.to_string()).unwrap();
    h.app.wf.set_config_path(file);
    h.app.wf.reload_config().await.unwrap();
    gate.release();
    let out = launching.await.unwrap().unwrap();
    assert!(out.to_string().contains("the config changed while it launched"), "{out}");
    assert!(h.fake.launched().is_empty(), "{:?}", h.fake.launched());
    settle("stopped launch rollback", || unbound_picks(&h) == 0).await;
    assert!(credits(&h).is_empty(), "{:?}", credits(&h));
    assert!(h.app.store.pending_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_launch_refused_at_its_reservation_rolls_back_its_pick() {
    let mut c = config("weighted", two(1, 3), true);
    c.max_tickets_total = 1;
    let h = pooled_on(c);
    let seen = h.fake.calls().iter().filter(|op| *op == "orchestrator_capabilities").count();
    let gate = Gate::new();
    h.fake.fault(Rule::on("orchestrator_capabilities").call(seen + 1).gate(&gate));
    let args = LaunchArgs {
        node: None,
        issue: "acme/widgets#1".into(),
        parent_issue: None,
        part: None,
        project: None,
        title: None,
        model: None,
        effort: None,
        profile: None,
        note: None,
    };
    hold_and_drop(h.app.wf.launch_ticket(args), &gate).await;
    let request =
        DispatchArgs { project: "p-widgets".into(), request: "Cut a release.".into(), title: None, profile: None };
    let other = h.app.wf.dispatch_request(None, request).await.unwrap();
    assert_eq!(other["ok"], true, "{other}");
    gate.release();
    settle("refused launch", || {
        h.app.wf.cards().unwrap().iter().any(|c| c.kind == "error" && c.text.contains("maxTicketsTotal"))
    })
    .await;
    settle("refused launch rollback", || h.app.store.picks("opus", 100).unwrap().len() == 1).await;
    let steady = pooled("weighted", two(1, 3));
    launch(&steady, 1).await;
    assert_eq!(credits(&h), credits(&steady));
    assert_eq!(unbound_picks(&h), 0);
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test]
async fn a_launch_that_fails_after_its_caller_left_rolls_back_only_its_own_debit() {
    let h = pooled("weighted", two(1, 1));
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    refuse_launch(&h);
    hold_and_drop(launch(&h, 1), &gate).await;
    let held = credits(&h);
    assert_eq!(held, BTreeMap::from([("claude-a".into(), -1), ("claude-b".into(), 1)]));
    let asked = h.app.wf.ask("Anything waiting?").await.unwrap();
    assert_eq!(asked["instanceId"], "claude-b", "{asked}");
    gate.release();
    settle("failed launch rollback", || unbound_picks(&h) == 0).await;
    assert_eq!(credits(&h), BTreeMap::from([("claude-a".into(), 1), ("claude-b".into(), -1)]));
    assert_eq!(h.app.store.picks("opus", 100).unwrap().len(), 1);
    assert_eq!(launch(&h, 2).await["instanceId"], "claude-a");
}

#[tokio::test]
async fn a_pick_can_avoid_the_callers_driver() {
    let h = mixed(claude_and_codex(), false);
    let r = result(&h.exec("async () => wf.pick({ pool: 'frontier', avoidDriver: 'claudeAgent' })").await);
    assert_eq!(r["instanceId"], "codex-a");
    assert_eq!(r["skipped"], json!([{"instanceId": "claude-a", "reason": "same driver as caller"}]));
    assert!(r["reason"].as_str().unwrap().ends_with("skipped claude-a same driver as caller"), "{r}");
    let r = result(&h.exec("async () => wf.pick({ pool: 'frontier', avoidDriver: 'codex' })").await);
    assert_eq!(r["instanceId"], "claude-a");

    let only_codex = mixed(
        json!([{"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"},
               {"instanceId": "codex-b", "model": ASTRA, "effort": "xhigh"}]),
        false,
    );
    let out = only_codex.exec("async () => wf.pick({ pool: 'frontier', avoidDriver: 'codex' })").await;
    assert!(err_text(&out).contains("pool frontier has no member that is not a codex instance"), "{}", out.text);
    assert!(only_codex.app.store.picks("frontier", 10).unwrap().is_empty(), "a refused pick records nothing");
}

#[tokio::test]
async fn a_pick_can_avoid_the_callers_model_family_whatever_the_driver() {
    let h = mixed(
        json!([{"instanceId": "claude-a", "model": OPUS, "effort": "high"},
               {"instanceId": "router-a", "model": "claude-sonnet-5-5"},
               {"instanceId": "codex-a", "model": ASTRA, "effort": "xhigh"}]),
        false,
    );
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS]),
        provider("router-a", "codex", &["claude-sonnet-5-5"]),
        codex("codex-a"),
    ]);
    let r = result(&h.exec("async () => wf.pick({ pool: 'frontier', avoidFamily: 'claude' })").await);
    assert_eq!(r["instanceId"], "codex-a", "{r}");
    assert_eq!(
        r["skipped"],
        json!([{"instanceId": "claude-a", "reason": "same family as caller"},
               {"instanceId": "router-a", "reason": "same family as caller"}])
    );
    let r = result(&h.exec("async () => wf.pick({ pool: 'frontier', avoidFamily: 'gpt-6.2-sol' })").await);
    assert_ne!(r["instanceId"], "codex-a", "a model id names its family: {r}");

    let only_claude = mixed(json!([{"instanceId": "claude-a", "model": OPUS, "effort": "high"}]), false);
    let out = only_claude.exec("async () => wf.pick({ pool: 'frontier', avoidFamily: 'claude' })").await;
    assert!(err_text(&out).contains("pool frontier has no member outside the claude model family"), "{}", out.text);
    assert!(only_claude.app.store.picks("frontier", 10).unwrap().is_empty(), "a refused pick records nothing");
}

#[tokio::test]
async fn the_review_slot_hints_avoid_driver_for_a_mixed_reviewer_pool() {
    let h = mixed(claude_and_codex(), false);
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let cfg = inspan::platform::config_dir_under(&h.dir.path().join("home"), None).join("workflow.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(&cfg, json!({"models": {"reviewer": {"pool": "frontier"}}}).to_string()).unwrap();
    let code = format!("async () => wf.slot(\"review\", {{ repo: {:?} }})", repo.to_string_lossy());

    h.fake.update(WORKER, json!({"providerInstanceId": "claude-a"}));
    let r = result(&h.exec_as(WORKER, &code).await);
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "frontier", "avoidDriver": "claudeAgent",
               "pick": "wf.pick({ pool: \"frontier\", avoidDriver: \"claudeAgent\" }) gives the modelSelection"})
    );
    h.fake.update(WORKER, json!({"providerInstanceId": "codex-b"}));
    let r = result(&h.exec_as(WORKER, &code).await);
    assert_eq!(r["model"]["modelSelection"]["avoidDriver"], "codex");
    let other =
        format!("async () => wf.slot(\"review\", {{ repo: {:?}, instance: \"claude-a\" }})", repo.to_string_lossy());
    let r = result(&h.exec_as(WORKER, &other).await);
    assert_eq!(r["model"]["modelSelection"]["avoidDriver"], json!(null), "another instance's view gets no hint");

    std::fs::write(&cfg, json!({"models": {"reviewer": {"pool": "nowhere"}}}).to_string()).unwrap();
    let r = result(&h.exec_as(WORKER, &code).await);
    assert_eq!(r["model"]["modelSelection"]["avoidDriver"], json!(null), "only a configured mixed pool gets the hint");
}

#[tokio::test]
async fn a_subagent_stopped_on_a_usage_limit_benches_its_member_but_is_never_offered_a_move() {
    let h = pooled("weighted", two(1, 1));
    stopped(&h, "review:a", "claude-a", "failed", T0, true);
    h.fake.update("review:a", json!({"relationshipToParent": "subagent", "parentThreadId": WORKER}));
    snooze(&h, "review:a", RESET);
    assert_eq!(mark(&h).await, [format!("limited claude-a until {}", local_clock(RESET))]);

    let ticket = launch(&h, 41).await;
    let thread = ticket["thread"].as_str().unwrap().to_string();
    h.wf(&thread, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.fake.update(&thread, json!({"relationshipToParent": "subagent", "parentThreadId": WORKER}));
    limit_stop_on(&h, &thread);
    mark(&h).await;
    assert!(move_cards(&h).is_empty(), "a subagent thread is never offered a move");
}

#[tokio::test]
async fn wf_pick_merges_unfiltered_caps_when_search_caps_out_and_never_substitutes_a_sibling() {
    let crowded = ["gpt-6-1", "gpt-6-2", "gpt-6-3", "gpt-6-4", "gpt-6-5", "gpt-6-6", "gpt-6-7", "gpt-6-8", "gpt-6"];
    let cfg = Config::from_value(json!({"pools": {
        "sol": {"driver": "codex", "model": "gpt-6", "members": [{"instanceId": "codex"}]}
    }}))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_providers(vec![provider("codex", "codex", &crowded), provider("codex-b", "codex", &["gpt-6"])]);

    // When search caps at 8 results and drops "gpt-6" while unfiltered capabilities list it, wf.pick still picks "codex".
    h.fake.set_search_limit(8);
    h.fake.set_short_list(0);
    let r = result(&h.exec("async () => wf.pick({ pool: 'sol' })").await);
    assert_eq!(r["instanceId"], "codex", "{r}");

    // When "gpt-6" is missing from both unfiltered and search caps on "codex", sibling "codex-b" is never substituted.
    h.fake.set_short_list(1);
    let out = h.exec("async () => wf.pick({ pool: 'sol' })").await;
    let e = err_text(&out);
    assert!(e.contains("codex does not list model gpt-6"), "{e}");
    assert!(!e.contains("codex-b"), "{e}");
}

#[tokio::test]
async fn wf_pick_reports_disabled_constraints_and_applies_newer_constraints_from_unfiltered_fallback() {
    let mut off = disabled_provider("codex-off", "codex");
    off["constraints"] = json!(["Provider instance is disabled by policy."]);
    let cfg = Config::from_value(json!({"pools": {
        "pair": {"driver": "codex", "model": "gpt-6", "strategy": "priority", "members": [
            {"instanceId": "codex-off"}, {"instanceId": "codex-a"}
        ]},
        "only-off": {"driver": "codex", "model": "gpt-6", "members": [{"instanceId": "codex-off"}]},
        "mixed": {"mixed": true, "strategy": "priority", "members": [
            {"instanceId": "codex-a", "model": "gpt-6-a"},
            {"instanceId": "codex-b", "model": "gpt-6-b"}
        ]}
    }}))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    h.fake.set_providers(vec![off, provider("codex-a", "codex", &["gpt-6"])]);

    // Skipped disabled member includes its T3 constraint and routing still classifies it as disabled.
    let picked = result(&h.exec("async () => wf.pick({ pool: 'pair' })").await);
    assert_eq!(picked["instanceId"], "codex-a", "{picked}");
    let skip_reason = picked["skipped"][0]["reason"].as_str().unwrap_or_default();
    assert!(skip_reason.contains("Provider instance is disabled by policy."), "{picked}");
    assert_eq!(inspan::routing::skip_kind(skip_reason), "disabled");

    // Refusal when only disabled member is present includes its T3 constraint.
    let refused = h.exec("async () => wf.pick({ pool: 'only-off' })").await;
    let e = err_text(&refused);
    assert!(e.contains("codex-off disabled") && e.contains("Provider instance is disabled by policy."), "{e}");

    // When unfiltered fallback observes a member transitioned to disabled, wf.pick applies the newer constraint.
    let crowded_b = [
        "gpt-6-b-1",
        "gpt-6-b-2",
        "gpt-6-b-3",
        "gpt-6-b-4",
        "gpt-6-b-5",
        "gpt-6-b-6",
        "gpt-6-b-7",
        "gpt-6-b-8",
        "gpt-6-b",
    ];
    h.fake.set_providers(vec![provider("codex-a", "codex", &["gpt-6-a"]), provider("codex-b", "codex", &crowded_b)]);
    h.fake.set_search_limit(8);
    h.fake.set_short_list(0);
    let gate = Gate::new();
    // Call 1 = search("gpt-6-a"), call 2 = search("gpt-6-b"), call 3 = unfiltered fallback capabilities(None).
    h.fake.fault(Rule::on("orchestrator_capabilities").call(3).gate(&gate));
    let fut = h.exec("async () => wf.pick({ pool: 'mixed' })");
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("expected unfiltered fallback call to pause at gate"),
        _ = gate.arrived() => {}
    }
    let mut a_off = disabled_provider("codex-a", "codex");
    a_off["constraints"] = json!(["Provider instance is disabled during fallback."]);
    h.fake.set_providers(vec![a_off, provider("codex-b", "codex", &crowded_b)]);
    gate.release();
    let r = result(&fut.await);
    assert_eq!(r["instanceId"], "codex-b", "{r}");
    assert!(
        r["skipped"][0]["reason"]
            .as_str()
            .is_some_and(|w| w.contains("Provider instance is disabled during fallback.")),
        "{r}"
    );
}
