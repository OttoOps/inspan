use inspan::clock::local_clock;
use inspan::config::Config;
use serde_json::{Value, json};
use std::sync::Arc;

use inspan::fake::{Failure, FakeTokens, FakeUsage, Rule, disabled_provider, project, provider, thread};
use inspan::server;
use inspan::store::{Limit, PickRecord};

use crate::common::*;

const OPUS: &str = "claude-opus-5-5";
const RESET: &str = "2026-11-17T21:00:00Z";

fn pooled(members: Value) -> H {
    let c = json!({"pools": {"opus": {"driver": "claudeAgent", "model": OPUS, "effort": "high",
                                      "members": members}},
                   "board": {"pool": "opus"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS]),
        provider("claude-b", "claudeAgent", &[OPUS]),
        disabled_provider("claude-off", "claudeAgent"),
    ]);
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h
}

fn one_to_three() -> H {
    pooled(json!([{"instanceId": "claude-a", "weight": 1}, {"instanceId": "claude-b", "weight": 3}]))
}

async fn launch(h: &H, n: u64) {
    result(&h.exec(&format!("async () => wf.launchTicket({{ issue: 'acme/widgets#{n}' }})")).await);
}

fn limit(h: &H, id: &str) {
    let l = Limit { until: RESET.into(), reason: Some("usage limit".into()), at: T0.into(), thread: None };
    h.app.store.limit_set(id, &l).unwrap();
}

async fn stats(h: &H, input: &str) -> Value {
    result(&h.exec(&format!("async () => wf.usageStats({input})")).await)
}

fn member<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["members"].as_array().unwrap().iter().find(|m| m["instanceId"] == id).unwrap()
}

#[tokio::test]
async fn usage_stats_reports_each_members_share_state_and_pick_reasons() {
    let h = one_to_three();
    for n in 1..=4 {
        launch(&h, n).await;
    }
    limit(&h, "claude-a");
    launch(&h, 5).await;
    let v = stats(&h, "").await;
    assert_eq!(
        (v["mode"].clone(), v["pool"].clone(), v["source"].clone()),
        (json!("pool"), json!("opus"), json!("board"))
    );
    assert_eq!(
        (v["strategy"].clone(), v["window"].clone(), v["picks"].clone()),
        (json!("weighted"), json!("24h"), json!(5))
    );
    assert_eq!(v["shareBasis"], "picks");
    assert_eq!(v["since"], "2026-11-16T12:00:00Z");
    let a = member(&v, "claude-a");
    assert_eq!((a["status"].clone(), a["picks"].clone(), a["share"].clone()), (json!("limited"), json!(1), json!(0.2)));
    assert_eq!(a["limitedUntil"], RESET);
    assert_eq!(a["limitedUntilLocal"], local_clock(RESET));
    assert_eq!(a["skips"], json!({"limited": 1}));
    assert_eq!(a["reasons"], json!({"weighted": 1}));
    let b = member(&v, "claude-b");
    assert_eq!((b["status"].clone(), b["picks"].clone(), b["share"].clone()), (json!("ready"), json!(4), json!(0.8)));
    assert_eq!(b["weightShare"], json!(0.75));
    assert_eq!(b["running"], 4);
    assert_eq!(v["reasons"], json!({"weighted": 5}));
    assert_eq!(v["recent"].as_array().unwrap().len(), 5);
    assert_eq!(v["recent"][0]["instanceId"], "claude-b");
    let buckets = v["series"]["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 24);
    let total: u64 =
        buckets.iter().flat_map(|b| b["counts"].as_object().unwrap().values()).map(|n| n.as_u64().unwrap()).sum();
    assert_eq!(total, 5);
    assert_eq!(buckets[23]["counts"], json!({"claude-a": 1, "claude-b": 4}));
    assert_eq!(
        v["running"],
        json!([{"instanceId": "claude-a", "threads": 1}, {"instanceId": "claude-b", "threads": 4}])
    );
    assert_eq!(v["former"], json!([]));
}

#[tokio::test]
async fn usage_stats_counts_only_the_window_and_falls_back_to_weight() {
    let h = one_to_three();
    launch(&h, 1).await;
    launch(&h, 2).await;
    h.clock.set(&at(120));
    let recent = stats(&h, "{ window: '1h' }").await;
    assert_eq!((recent["picks"].clone(), recent["shareBasis"].clone()), (json!(0), json!("weight")));
    assert_eq!(member(&recent, "claude-a")["share"], json!(0.25));
    assert_eq!(member(&recent, "claude-b")["share"], json!(0.75));
    assert_eq!(recent["since"], at(60));
    let all = stats(&h, "{ window: 'all' }").await;
    assert_eq!((all["picks"].clone(), all["since"].clone()), (json!(2), Value::Null));
    assert_eq!(all["shareBasis"], "picks");
    for bad in ["5x", "0h", "h", "400d"] {
        let out = h.exec(&format!("async () => wf.usageStats({{ window: '{bad}' }})")).await;
        assert!(err_text(&out).contains("wf.usageStats: window"), "{bad}: {}", err_text(&out));
    }
}

#[tokio::test]
async fn picks_of_a_member_no_longer_in_the_pool_still_count_toward_shares() {
    let h = one_to_three();
    launch(&h, 1).await;
    for _ in 0..3 {
        let p = PickRecord {
            pool: "opus".into(),
            instance_id: "claude-gone".into(),
            model: OPUS.into(),
            strategy: "weighted".into(),
            reason: "weighted".into(),
            skipped: json!([]),
            at: T0.into(),
            handle: None,
            thread: None,
            moved_from: None,
            tags: None,
            effort: None,
        };
        h.app.store.pick_add(&p, &Default::default()).unwrap();
    }
    let v = stats(&h, "").await;
    assert_eq!((v["picks"].clone(), v["shareBasis"].clone()), (json!(4), json!("picks")));
    assert_eq!(member(&v, "claude-b")["share"], json!(0.25));
    assert_eq!(member(&v, "claude-a")["share"], json!(0));
    assert_eq!(v["former"], json!([{"instanceId": "claude-gone", "picks": 3}]));
}

#[tokio::test]
async fn usage_stats_marks_a_reserve_member_and_a_member_that_cannot_run() {
    let h = pooled(json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b", "reserve": 20},
                          {"instanceId": "claude-off"}]));
    let u = Arc::new(FakeUsage::default());
    u.set("claude-b", 12.0, Some(RESET));
    h.app.wf.set_usage_source(Some(u.clone()));
    let v = stats(&h, "").await;
    assert_eq!(member(&v, "claude-a")["status"], "ready");
    assert_eq!(member(&v, "claude-b")["status"], "reserve");
    assert_eq!(member(&v, "claude-b")["reason"], "held at its 20% reserve with 12% left");
    u.set("claude-b", 0.003, Some(RESET));
    let low = stats(&h, "").await;
    assert_eq!(member(&low, "claude-b")["reason"], "held at its 20% reserve with <0.01% left");
    assert_eq!(member(&v, "claude-off")["status"], "disabled");
    assert_eq!(member(&v, "claude-off")["reason"], "disabled");
    assert_eq!(member(&v, "claude-a")["share"], json!(0.333));
}

#[tokio::test]
async fn usage_stats_reports_a_reserved_member_without_a_reading_as_unread() {
    let h = pooled(json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b", "reserve": 20},
                          {"instanceId": "claude-c", "reserve": 0}]));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS]),
        provider("claude-b", "claudeAgent", &[OPUS]),
        provider("claude-c", "claudeAgent", &[OPUS]),
    ]);
    let u = Arc::new(FakeUsage::default());
    u.set("claude-a", 50.0, Some(RESET));
    u.set_unread("claude-b", "the OAuth token has expired");
    h.app.wf.set_usage_source(Some(u));
    launch(&h, 1).await;
    let v = stats(&h, "").await;
    let b = member(&v, "claude-b");
    assert_eq!(
        (b["status"].clone(), b["state"].clone(), b["usageLeft"].clone()),
        (json!("unread"), json!("ready"), Value::Null)
    );
    assert_eq!(b["reason"], "no usage reading, so its 20% reserve keeps it for last-resort picks");
    assert_eq!(b["skips"], json!({"unread": 1}));
    assert_eq!(
        (member(&v, "claude-c")["status"].clone(), member(&v, "claude-c")["reason"].clone()),
        (json!("ready"), Value::Null)
    );
}

#[tokio::test]
async fn usage_stats_counts_kept_skips_from_before_the_unread_reason_as_unread() {
    let h = pooled(json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b", "reserve": 20}]));
    let skipped = [
        "held at its 20% reserve until every other member is out",
        "held: no usage reading, reserve 20%",
        "held at its 20% reserve with 12% left",
        "constrained: the account must hold its 20% reserve until every other member is out",
    ];
    for why in skipped {
        let p = PickRecord {
            pool: "opus".into(),
            instance_id: "claude-a".into(),
            model: OPUS.into(),
            strategy: "weighted".into(),
            reason: "weighted".into(),
            skipped: json!([{"instanceId": "claude-b", "reason": why}]),
            at: T0.into(),
            handle: None,
            thread: None,
            moved_from: None,
            tags: None,
            effort: None,
        };
        h.app.store.pick_add(&p, &Default::default()).unwrap();
    }
    let v = stats(&h, "").await;
    assert_eq!(member(&v, "claude-b")["skips"], json!({"unread": 2, "reserve": 1, "constrained": 1}));
}

#[tokio::test]
async fn usage_stats_without_a_pool_reports_the_single_launch_selection() {
    let h = H::new();
    let mut t = thread("busy:1", "running", T0);
    t["providerInstanceId"] = json!("claudeAgent");
    h.fake.put(t);
    let v = stats(&h, "").await;
    assert_eq!(
        (v["mode"].clone(), v["pool"].clone(), v["source"].clone()),
        (json!("single"), Value::Null, json!("default"))
    );
    assert_eq!(v["error"], Value::Null);
    let m = &v["members"][0];
    assert_eq!(v["members"].as_array().unwrap().len(), 1);
    assert_eq!(
        (m["instanceId"].clone(), m["model"].clone(), m["effort"].clone()),
        (json!("claudeAgent"), json!(OPUS), json!("high"))
    );
    assert_eq!((m["status"].clone(), m["share"].clone(), m["running"].clone()), (json!("ready"), json!(1), json!(1)));
    assert_eq!(m["driver"], "claudeAgent");
    assert_eq!(v["running"], json!([{"instanceId": "claudeAgent", "threads": 1}]));
}

fn direct(reserve: Option<f64>, left: Option<f64>) -> H {
    let c = reserve.map_or_else(|| json!({}), |r| json!({"instances": {"claudeAgent": {"reserve": r}}}));
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    let u = Arc::new(FakeUsage::default());
    if let Some(left) = left {
        u.set("claudeAgent", left, Some(RESET));
    }
    h.app.wf.set_usage_source(Some(u));
    h
}

fn reserve_fields(m: &Value) -> Value {
    let num = |v: &Value| v.as_f64().map_or(Value::Null, |n| json!(n));
    json!([m["status"], m["reason"], num(&m["reserve"]), num(&m["usageLeft"]), m["usageResetsAt"]])
}

#[tokio::test]
async fn a_single_target_inside_its_reserve_reports_reserve_status() {
    for left in [10.0, 6.0] {
        let v = stats(&direct(Some(10.0), Some(left)), "").await;
        let m = &v["members"][0];
        let why = format!("inside its 10% reserve with {left}% left");
        assert_eq!(reserve_fields(m), json!(["reserve", why, 10.0, left, RESET]));
        assert_eq!(m["state"], "ready");
        assert_eq!(m["usageResetsAtLocal"], inspan::clock::local_datetime(RESET.parse().unwrap()));
    }
}

#[tokio::test]
async fn a_single_target_above_its_reserve_or_without_one_stays_ready() {
    let cases = [
        (Some(10.0), Some(40.0), json!(["ready", null, 10.0, 40.0, RESET])),
        (Some(0.0), Some(3.0), json!(["ready", null, 0.0, 3.0, RESET])),
        (Some(0.0), Some(0.0), json!(["ready", null, 0.0, 0.0, RESET])),
        (None, Some(3.0), json!(["ready", null, 0.0, 3.0, RESET])),
        (Some(10.0), None, json!(["ready", null, 10.0, null, null])),
    ];
    for (reserve, left, want) in cases {
        let v = stats(&direct(reserve, left), "").await;
        assert_eq!(reserve_fields(&v["members"][0]), want, "reserve {reserve:?}, left {left:?}");
    }
}

#[tokio::test]
async fn a_limited_single_target_keeps_its_limit_over_its_reserve() {
    let h = direct(Some(10.0), Some(2.0));
    limit(&h, "claudeAgent");
    let m = stats(&h, "").await["members"][0].clone();
    assert_eq!((m["status"].clone(), m["usageLeft"].as_f64()), (json!("limited"), Some(2.0)));
}

#[tokio::test]
async fn the_models_view_reports_reserve_status_on_direct_targets() {
    let b = Board::start(direct(Some(10.0), Some(6.0))).await;
    let (status, v) = b.get("/api/models").await;
    assert_eq!(status, 200, "{v}");
    for key in ["ticket", "ask"] {
        assert_eq!(
            reserve_fields(&v[key]),
            json!(["reserve", "inside its 10% reserve with 6% left", 10.0, 6.0, RESET]),
            "{key}: {}",
            v[key]
        );
    }
    let b = Board::start(direct(Some(10.0), Some(40.0))).await;
    let (_, v) = b.get("/api/models").await;
    assert_eq!(reserve_fields(&v["ticket"]), json!([null, null, 10.0, 40.0, RESET]));
}

#[tokio::test]
async fn the_models_view_reports_an_active_limit_on_direct_targets() {
    let h = direct(None, Some(40.0));
    limit(&h, "claudeAgent");
    let b = Board::start(h).await;
    let (_, v) = b.get("/api/models").await;
    for key in ["ticket", "ask"] {
        assert_eq!(v[key]["limitedUntil"], RESET, "{key}: {}", v[key]);
        assert_eq!(v[key]["limitedUntilLocal"], local_clock(RESET));
    }
}

#[tokio::test]
async fn the_models_view_judges_each_pool_by_its_own_members() {
    let sonnet = "claude-sonnet-5-6";
    let c = json!({
        "instances": {"claude-b": {"reserve": 20}},
        "pools": {
            "opus": {"driver": "claudeAgent", "model": OPUS, "members": [
                {"instanceId": "claude-a"}, {"instanceId": "claude-b", "reserve": 0}, {"instanceId": "claude-c"}]},
            "sonnet": {"driver": "claudeAgent", "model": sonnet, "members": [
                {"instanceId": "claude-a"}, {"instanceId": "claude-b"}, {"instanceId": "claude-c"}]}},
        "board": {"pool": "opus", "askPool": "sonnet"}
    });
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[OPUS]),
        provider("claude-b", "claudeAgent", &[OPUS, sonnet]),
        provider("claude-c", "claudeAgent", &[OPUS, sonnet]),
    ]);
    let u = Arc::new(FakeUsage::default());
    u.set("claude-b", 5.0, Some(RESET));
    h.app.wf.set_usage_source(Some(u));
    limit(&h, "claude-c");
    let b = Board::start(h).await;
    let (status, v) = b.get("/api/models").await;
    assert_eq!(status, 200, "{v}");
    let seen = |slot: &str| -> Vec<Value> {
        let members = v[slot]["members"].as_array().unwrap_or_else(|| panic!("{slot}: {}", v[slot]));
        members.iter().map(|m| json!([m["instanceId"], m["status"], m["reason"]])).collect()
    };
    let limited = format!("limited until {}", local_clock(RESET));
    assert_eq!(
        seen("ticket"),
        [
            json!(["claude-a", "ready", null]),
            json!(["claude-b", "ready", null]),
            json!(["claude-c", "limited", limited])
        ]
    );
    assert_eq!(
        seen("ask"),
        [
            json!(["claude-a", "disabled", format!("does not list model {sonnet}")]),
            json!(["claude-b", "reserve", "held at its 20% reserve with 5% left"]),
            json!(["claude-c", "limited", limited])
        ]
    );
    let held = &v["ask"]["members"][1];
    assert_eq!((held["reserve"].as_f64(), held["usageLeft"].as_f64()), (Some(20.0), Some(5.0)));
    assert_eq!(v["ask"]["members"][2]["limitedUntil"], RESET);
    assert_eq!(v["worker"].get("members"), None, "a direct model lists no members: {}", v["worker"]);

    b.h.fake.fault(Rule::on("orchestrator_capabilities").fail(Failure::down("T3 unreachable (fake)")));
    let (status, v) = b.get("/api/models").await;
    assert_eq!(status, 200, "{v}");
    assert!(v["capabilitiesError"].is_string(), "{v}");
    assert_eq!((&v["ticket"]["members"], &v["ask"]["members"]), (&Value::Null, &Value::Null));
}

fn run(id: &str, n: u64, instance: &str, completed: &str) -> Value {
    json!({"runId": format!("run:{id}:{n}"), "ordinal": n, "status": "completed", "providerInstanceId": instance,
           "model": OPUS, "executedModel": OPUS, "requestedAt": completed, "startedAt": completed,
           "completedAt": completed})
}

fn ended(h: &H, id: &str, instance: &str, updated: &str) -> String {
    let mut t = thread(id, "completed", updated);
    t["providerInstanceId"] = json!(instance);
    h.fake.put(t);
    h.fake.set_runs(id, vec![run(id, 1, instance, updated)]);
    format!("run:{id}:1")
}

fn tokens(h: &H) -> Arc<FakeTokens> {
    let t = Arc::new(FakeTokens::default());
    h.app.wf.set_token_source(t.clone());
    t
}

#[tokio::test]
async fn usage_stats_totals_tokens_per_instance_and_provider() {
    let h = one_to_three();
    let t = tokens(&h);
    let a1 = ended(&h, "a:1", "claude-a", &at(-30));
    let a2 = ended(&h, "a:2", "claude-a", &at(-90));
    let b1 = ended(&h, "b:1", "claude-b", &at(-10));
    t.set(&a1, 1000, 200);
    t.set(&a2, 500, 50);
    t.set(&b1, 300, 30);
    let actions = h.app.wf.record_tokens().await.unwrap();
    assert_eq!(actions.len(), 3, "{actions:?}");
    let v = stats(&h, "").await;
    assert_eq!(member(&v, "claude-a")["tokens"], json!({"input": 1500, "output": 250, "runs": 2}));
    assert_eq!(member(&v, "claude-b")["tokens"], json!({"input": 300, "output": 30, "runs": 1}));
    assert_eq!((v["tokens"]["input"].clone(), v["tokens"]["output"].clone()), (json!(1800), json!(280)));
    assert_eq!(v["tokens"]["byProvider"], json!({"claudeAgent": {"input": 1800, "output": 280, "runs": 3}}));
    let buckets = v["tokenSeries"]["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 24);
    assert_eq!(v["tokenSeries"]["start"], v["series"]["start"]);
    assert_eq!(v["tokenSeries"]["bucketMinutes"], v["series"]["bucketMinutes"]);
    assert_eq!(buckets[23]["input"], json!({"claude-a": 1000, "claude-b": 300}));
    assert_eq!(buckets[22]["output"], json!({"claude-a": 50, "claude-b": 0}));
    let hour = stats(&h, "{ window: '1h' }").await;
    assert_eq!(member(&hour, "claude-a")["tokens"], json!({"input": 1000, "output": 200, "runs": 1}));
    assert!(h.app.wf.record_tokens().await.unwrap().is_empty());
    assert_eq!(t.reads().len(), 3);
}

#[tokio::test]
async fn token_counts_skip_running_old_and_failed_reads() {
    let h = one_to_three();
    let t = tokens(&h);
    let mut busy = thread("busy:1", "running", T0);
    busy["providerInstanceId"] = json!("claude-a");
    h.fake.put(busy);
    ended(&h, "old:1", "claude-a", "2026-11-15T12:00:00Z");
    let run = ended(&h, "a:1", "claude-a", &at(-5));
    t.set(&run, 40, 4);
    t.set_fails(true);
    assert!(h.app.wf.record_tokens().await.unwrap().is_empty());
    assert_eq!(member(&stats(&h, "").await, "claude-a")["tokens"]["runs"], json!(0));
    t.set_fails(false);
    assert_eq!(h.app.wf.record_tokens().await.unwrap().len(), 1);
    assert_eq!(member(&stats(&h, "").await, "claude-a")["tokens"], json!({"input": 40, "output": 4, "runs": 1}));
    assert!(!t.reads().iter().any(|r| r.contains("busy") || r.contains("old")), "{:?}", t.reads());
}

#[tokio::test]
async fn token_counts_follow_each_runs_own_instance_and_end() {
    let h = one_to_three();
    let t = tokens(&h);
    let mut moved = thread("m:1", "running", T0);
    moved["providerInstanceId"] = json!("claude-b");
    moved["latestRunId"] = json!("run:m:1:3");
    h.fake.put(moved);
    let mut running = run("m:1", 3, "claude-b", T0);
    running["status"] = json!("running");
    running["completedAt"] = Value::Null;
    h.fake.set_runs("m:1", vec![running, run("m:1", 2, "claude-b", &at(-20)), run("m:1", 1, "claude-a", &at(-90))]);
    t.set("run:m:1:1", 100, 10);
    t.set("run:m:1:2", 200, 20);
    assert_eq!(h.app.wf.record_tokens().await.unwrap().len(), 2);
    let hour = stats(&h, "{ window: '1h' }").await;
    assert_eq!(member(&hour, "claude-a")["tokens"]["runs"], json!(0));
    assert_eq!(member(&hour, "claude-b")["tokens"], json!({"input": 200, "output": 20, "runs": 1}));
    let day = stats(&h, "").await;
    assert_eq!(member(&day, "claude-a")["tokens"], json!({"input": 100, "output": 10, "runs": 1}));
    assert_eq!(t.reads(), vec!["run:m:1:2", "run:m:1:1"]);
}

#[tokio::test]
async fn a_failed_read_of_one_run_is_retried_and_does_not_hold_back_later_runs() {
    let h = one_to_three();
    let t = tokens(&h);
    let mut th = thread("r:1", "completed", &at(-5));
    th["providerInstanceId"] = json!("claude-a");
    th["latestRunId"] = json!("run:r:1:2");
    h.fake.put(th);
    h.fake.set_runs("r:1", vec![run("r:1", 2, "claude-a", &at(-5)), run("r:1", 1, "claude-a", &at(-30))]);
    t.set("run:r:1:1", 100, 10);
    t.set("run:r:1:2", 200, 20);
    t.set_run_fails("run:r:1:1", true);
    assert_eq!(h.app.wf.record_tokens().await.unwrap().len(), 1);
    assert_eq!(h.app.wf.record_tokens().await.unwrap().len(), 0);
    assert_eq!(member(&stats(&h, "").await, "claude-a")["tokens"]["runs"], json!(1));
    h.fake.fail_tool("t3_thread_list");
    assert!(h.app.wf.record_tokens().await.is_err());
    h.fake.clear_faults_on("t3_thread_list");
    t.set_run_fails("run:r:1:1", false);
    assert_eq!(h.app.wf.record_tokens().await.unwrap().len(), 1);
    assert_eq!(member(&stats(&h, "").await, "claude-a")["tokens"], json!({"input": 300, "output": 30, "runs": 2}));
    assert!(h.app.wf.record_tokens().await.unwrap().is_empty());
    assert_eq!(t.reads().iter().filter(|r| *r == "run:r:1:1").count(), 3);
}

#[tokio::test]
async fn token_series_for_all_starts_at_the_earliest_run_without_picks() {
    let h = one_to_three();
    let t = tokens(&h);
    t.set(&ended(&h, "a:1", "claude-a", &at(-600)), 10, 1);
    t.set(&ended(&h, "a:2", "claude-a", &at(-5)), 20, 2);
    h.app.wf.record_tokens().await.unwrap();
    let all = stats(&h, "{ window: 'all' }").await;
    assert_eq!(all["series"]["start"], at(-600));
    assert_eq!(all["tokenSeries"]["start"], at(-600));
    let buckets = all["tokenSeries"]["buckets"].as_array().unwrap();
    assert_eq!(
        (buckets[0]["input"]["claude-a"].clone(), buckets[23]["input"]["claude-a"].clone()),
        (json!(10), json!(20))
    );
}

#[tokio::test]
async fn usage_stats_reports_null_tokens_when_t3_sends_none() {
    let h = one_to_three();
    ended(&h, "a:1", "claude-a", &at(-5));
    let calls = h.fake.calls().len();
    assert!(h.app.wf.record_tokens().await.unwrap().is_empty());
    assert_eq!(h.fake.calls().len(), calls);
    let v = stats(&h, "").await;
    assert_eq!((v["tokens"].clone(), v["tokenSeries"].clone()), (Value::Null, Value::Null));
    assert_eq!(member(&v, "claude-a")["tokens"], Value::Null);
    let single = stats(&H::new(), "").await;
    assert_eq!((single["tokens"].clone(), single["members"][0]["tokens"].clone()), (Value::Null, Value::Null));
}

#[tokio::test]
async fn usage_stats_without_a_pool_totals_the_single_instance_tokens() {
    let h = H::new();
    let t = tokens(&h);
    let run = ended(&h, "c:1", "claudeAgent", &at(-5));
    t.set(&run, 70, 7);
    h.app.wf.record_tokens().await.unwrap();
    let v = stats(&h, "").await;
    assert_eq!(v["members"][0]["tokens"], json!({"input": 70, "output": 7, "runs": 1}));
    assert_eq!(v["tokens"]["byInstance"], json!({"claudeAgent": {"input": 70, "output": 7, "runs": 1}}));
    assert_eq!(v["tokenSeries"]["start"], v["since"]);
    assert_eq!(v["tokenSeries"]["buckets"][23]["input"], json!({"claudeAgent": 70}));
}

struct Board {
    h: H,
    base: String,
    http: reqwest::Client,
}

impl Board {
    async fn start(h: H) -> Board {
        let (listener, addr) = server::bind(0).await.unwrap();
        let app = h.app.clone();
        tokio::spawn(async move {
            let _ = server::serve(app, listener, std::future::pending()).await;
        });
        Board { h, base: format!("http://{addr}"), http: reqwest::Client::builder().no_proxy().build().unwrap() }
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let r = self.http.get(format!("{}{path}", self.base)).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
}

#[tokio::test]
async fn board_state_carries_routing_and_changes_only_when_it_moves() {
    let b = Board::start(one_to_three()).await;
    assert_eq!(b.get("/api/state").await.1["routing"], Value::Null);
    assert!(b.h.app.wf.refresh_routing().await.unwrap());
    let (_, st) = b.get("/api/state").await;
    assert_eq!(st["routing"]["mode"], "pool");
    assert_eq!(member(&st["routing"], "claude-b")["share"], json!(0.75));
    let rev = st["rev"].as_u64().unwrap();
    assert!(!b.h.app.wf.refresh_routing().await.unwrap());
    assert_eq!(b.get("/api/state").await.1["rev"].as_u64().unwrap(), rev);
    limit(&b.h, "claude-a");
    assert!(b.h.app.wf.refresh_routing().await.unwrap());
    let (_, st) = b.get("/api/state").await;
    assert!(st["rev"].as_u64().unwrap() > rev);
    assert_eq!(member(&st["routing"], "claude-a")["status"], "limited");
}

#[tokio::test]
async fn the_usage_stats_route_takes_a_window() {
    let b = Board::start(one_to_three()).await;
    launch(&b.h, 1).await;
    let (status, v) = b.get("/api/usage-stats?window=7d").await;
    assert_eq!((status, v["window"].clone(), v["picks"].clone()), (200, json!("7d"), json!(1)));
    assert_eq!(b.get("/api/usage-stats").await.1["window"], "24h");
    assert_eq!(b.get("/api/usage-stats?window=%32h").await.1["window"], "2h");
    for bad in ["?window=5x", "?pool=opus", "?window=1h&window=2h", "?window=%2Fh", "?window=%3"] {
        let (status, v) = b.get(&format!("/api/usage-stats{bad}")).await;
        assert_eq!(status, 400, "{bad}: {v}");
    }
}

#[tokio::test]
async fn a_failed_follow_up_capabilities_search_reports_the_instance_as_unknown() {
    let c = json!({"board": {"instanceId": "claude-a", "ticketModel": "claude-catalog", "ticketEffort": "high"}});
    let h = H::build(Vec::new(), Config::from_value(c).unwrap());
    h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &[OPUS, "claude-catalog"])]);
    h.fake.set_short_list(1);
    let found = &stats(&h, "").await["members"][0];
    assert_eq!((found["status"].clone(), found["instanceId"].clone()), (json!("ready"), json!("claude-a")));
    h.fake.fault(
        Rule::on("orchestrator_capabilities").target("claude-catalog").fail(Failure::down("T3 unreachable (fake)")),
    );
    let failed = &stats(&h, "").await["members"][0];
    assert_eq!(failed["status"], "unknown");
    assert!(failed["reason"].as_str().unwrap().starts_with("T3 capabilities unreachable"), "{failed}");
    h.fake.clear_faults_on("orchestrator_capabilities");
    h.fake.set_providers(vec![provider("claude-a", "claudeAgent", &[OPUS])]);
    assert_eq!(stats(&h, "").await["members"][0]["status"], "disabled");
}

fn named(id: &str, name: &str) -> Value {
    let mut p = provider(id, "claudeAgent", &[OPUS]);
    p["displayName"] = json!(name);
    p
}

async fn named_board() -> Board {
    let members = json!([{"instanceId": "claude-a"}, {"instanceId": "claude-b"}, {"instanceId": "claude-c"}]);
    let h = pooled(members);
    h.fake.set_providers(vec![
        named("claude-a", "Claude Prime"),
        named("claude-b", "Claude"),
        named("claude-c", "Claude"),
    ]);
    let settings = h.dir.path().join("t3-settings.json");
    let instances =
        json!({"providerInstances": {"claude-b": {"driver": "claudeAgent", "config": {"homePath": "~/.claude-2"}}}});
    std::fs::write(&settings, instances.to_string()).unwrap();
    h.app.wf.set_usage_source(Some(Arc::new(inspan::usage::T3Usage::new(settings))));
    for n in 1..=3 {
        launch(&h, n).await;
    }
    let b = Board::start(h).await;
    b.h.app.wf.refresh_routing().await.unwrap();
    b
}

#[tokio::test]
async fn the_models_view_names_each_instance_and_tells_shared_names_apart() {
    let b = named_board().await;
    let (status, v) = b.get("/api/models").await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        v["instanceLabels"],
        json!({
            "claude-a": "Claude Prime",
            "claude-b": "Claude · claudeAgent driver · ~/.claude-2",
            "claude-c": "Claude · claudeAgent driver · default home",
        })
    );
    assert_eq!(v["sharedInstanceNames"], json!(["Claude"]));
}
