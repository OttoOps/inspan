use crate::common::*;
use inspan::app::ToolOutput;
use inspan::config::Config;
use inspan::fake::{Failure, Gate, Rule, provider};
use inspan::store::Limit;
use serde_json::{Value, json};

const OPUS: &str = "claude-opus-5-5";
const HAIKU: &str = "claude-haiku-5-5";
const SOL: &str = "gpt-6.2-sol";
const GEMINI: &str = "gemini-4-neon";

fn harness() -> H {
    harness_with(json!({}), Vec::new())
}

fn harness_with(extra: Value, providers: Vec<Value>) -> H {
    let mut pools = json!({
        "judges": {"mixed": true, "members": [
            {"instanceId": "claude-a", "model": OPUS, "effort": "high"},
            {"instanceId": "claude-b", "model": OPUS, "effort": "high"},
            {"instanceId": "codex-a", "model": SOL, "effort": "high"},
            {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"}]},
        "claudes": {"mixed": true, "members": [
            {"instanceId": "claude-a", "model": OPUS},
            {"instanceId": "claude-b", "model": HAIKU}]},
        "opus": {"driver": "claudeAgent", "model": OPUS, "effort": "high", "members": [
            {"instanceId": "claude-a", "weight": 2}, {"instanceId": "claude-b"}]},
    });
    for (k, v) in extra.as_object().unwrap() {
        pools[k] = v.clone();
    }
    let h = H::build(Vec::new(), Config::from_value(json!({"pools": pools})).unwrap());
    let mut all = vec![
        provider("claude-a", "claudeAgent", &[OPUS, HAIKU]),
        provider("claude-b", "claudeAgent", &[OPUS, HAIKU]),
        provider("codex-a", "codex", &[SOL]),
        provider("gemini-a", "gemini", &[GEMINI]),
    ];
    all.extend(providers);
    h.fake.set_providers(all);
    h
}

fn limit(h: &H, id: &str) {
    let limit =
        Limit { until: "2026-11-17T21:00:00Z".into(), reason: Some("usage limit".into()), at: T0.into(), thread: None };
    h.app.store.limit_set(id, &limit).unwrap();
}

async fn panel(h: &H, args: &str) -> ToolOutput {
    h.exec(&format!("async () => wf.pickPanel({args})")).await
}

fn models(r: &Value) -> Vec<&str> {
    r["seats"].as_array().unwrap().iter().map(|s| s["model"].as_str().unwrap()).collect()
}

fn picks(h: &H, pool: &str) -> usize {
    h.app.store.picks(pool, 100).unwrap().len()
}

fn credits(h: &H, pool: &str) -> Vec<(String, i64)> {
    h.app.store.pool_credits(pool).unwrap().into_iter().filter(|(_, c)| *c != 0).collect()
}

fn untouched(h: &H) {
    for pool in ["judges", "claudes", "opus"] {
        assert_eq!(picks(h, pool), 0, "{pool} recorded a pick");
        assert_eq!(credits(h, pool), vec![], "{pool} was debited");
    }
}

#[tokio::test]
async fn a_panel_seats_distinct_models_across_families_with_a_pick_each() {
    let h = harness();
    let r = result(&panel(&h, "{ spec: 'judges', seats: 3, minFamilies: 3 }").await);
    assert_eq!(models(&r), [OPUS, SOL, GEMINI], "{r}");
    assert_eq!(r["families"], json!(["claude", "gemini", "gpt"]));
    let seats = r["seats"].as_array().unwrap();
    let mut seqs: Vec<i64> = seats.iter().map(|s| s["pick"].as_i64().unwrap()).collect();
    seqs.dedup();
    assert_eq!(seqs.len(), 3, "{r}");
    for (i, s) in seats.iter().enumerate() {
        assert_eq!(s["seat"], i + 1);
        assert_eq!(s["pool"], "judges");
        assert_eq!(s["source"], "pool judges");
        assert_eq!(
            s["modelSelection"],
            json!({"instanceId": s["instanceId"], "model": s["model"], "options": [{"id": "effort", "value": "high"}]})
        );
        assert!(s["reason"].as_str().unwrap().ends_with(&format!("panel seat {} of 3", i + 1)), "{s}");
    }
    assert_eq!(seats[1]["driver"], "codex");
    assert_eq!(picks(&h, "judges"), 3);
    for (i, s) in seats.iter().enumerate() {
        let out = h.exec(&format!("async () => wf.picked({{ pick: {}, thread: 'judge-{i}' }})", s["pick"])).await;
        assert_eq!(result(&out)["instanceId"], s["instanceId"]);
    }
    let bound = h.app.store.picks("judges", 100).unwrap();
    assert!(bound.iter().all(|p| p.thread.is_some()), "{bound:?}");
}

#[tokio::test]
async fn the_family_floor_fills_before_a_second_model_of_one_family() {
    let h = harness();
    let r = result(&panel(&h, "{ spec: ['claudes', 'judges'], seats: 3, minFamilies: 2 }").await);
    assert_eq!(models(&r), [OPUS, HAIKU, SOL], "{r}");
    let skipped = r["skipped"].as_array().unwrap();
    assert!(
        skipped.iter().any(|s| s["source"] == "pool judges"
            && s["model"] == OPUS
            && s["reason"] == "same model as pool claudes, which already offers it"),
        "{r}"
    );
    assert_eq!((picks(&h, "claudes"), picks(&h, "judges")), (2, 1));
}

#[tokio::test]
async fn a_pool_with_one_model_cannot_fill_two_seats_and_records_nothing() {
    let h = harness();
    let out = panel(&h, "{ spec: 'opus', seats: 2, minFamilies: 1 }").await;
    let e = err_text(&out);
    assert!(e.contains("wf.pickPanel: cannot seat 2 distinct models across at least 1 model family, so"), "{e}");
    assert!(e.contains("no pick was recorded: found 1 of 2 seats"), "{e}");
    assert!(e.contains(&format!("found {OPUS} (claude, pool opus)")), "{e}");
    untouched(&h);
    let one = result(&panel(&h, "{ spec: 'opus', seats: 1, minFamilies: 1 }").await);
    assert_eq!(one["seats"][0]["instanceId"], "claude-a", "{one}");
    assert_eq!(picks(&h, "opus"), 1);
}

#[tokio::test]
async fn a_single_family_pool_misses_the_family_floor_and_records_nothing() {
    let h = harness();
    let out = panel(&h, "{ spec: 'claudes', seats: 2, minFamilies: 2 }").await;
    let e = err_text(&out);
    assert!(e.contains("no pick was recorded: found 1 of 2 model families"), "{e}");
    assert!(!e.contains("of 2 seats"), "{e}");
    untouched(&h);
}

#[tokio::test]
async fn a_short_panel_across_pools_debits_no_pool() {
    let h = harness();
    let out = panel(&h, "{ spec: ['opus', 'claudes'], seats: 3, minFamilies: 1 }").await;
    let e = err_text(&out);
    assert!(e.contains("found 2 of 3 seats"), "{e}");
    assert!(e.contains("pool claudes claude-opus-5-5: same model as pool opus"), "{e}");
    untouched(&h);
}

#[tokio::test]
async fn a_model_spec_seat_records_a_pick_with_no_pool() {
    let h = harness();
    let r = result(
        &panel(&h, &format!("{{ spec: ['claudes', {{ model: '{SOL}', effort: 'high' }}], seats: 2, minFamilies: 2 }}"))
            .await,
    );
    assert_eq!(models(&r), [OPUS, SOL], "{r}");
    let sol = &r["seats"][1];
    assert_eq!((&sol["pool"], &sol["source"]), (&Value::Null, &json!(format!("model {SOL}"))));
    assert_eq!(
        sol["modelSelection"],
        json!({"instanceId": "codex-a", "model": SOL, "options": [{"id": "effort", "value": "high"}]})
    );
    assert_eq!(sol["reason"], format!("codex {SOL}, effort high; named by the spec; panel seat 2 of 2"));
    assert_eq!((picks(&h, "claudes"), picks(&h, "")), (1, 1));
    let out = h.exec(&format!("async () => wf.picked({{ pick: {}, thread: 'judge-sol' }})", sol["pick"])).await;
    assert_eq!(result(&out)["instanceId"], "codex-a", "{}", out.text);
}

#[tokio::test]
async fn a_model_spec_skips_a_limited_instance() {
    let h = harness();
    limit(&h, "claude-a");
    let r = result(
        &panel(&h, &format!("{{ spec: {{ model: '{OPUS}', effort: 'high' }}, seats: 1, minFamilies: 1 }}")).await,
    );
    assert_eq!(r["seats"][0]["instanceId"], "claude-b", "{r}");
    limit(&h, "claude-b");
    let out = panel(&h, &format!("{{ spec: {{ model: '{OPUS}' }}, seats: 1, minFamilies: 1 }}")).await;
    let e = err_text(&out);
    assert!(
        e.contains(&format!("skipped model {OPUS}: model {OPUS} has no member that can run: claude-a limited until")),
        "{e}"
    );
    assert_eq!(picks(&h, ""), 1);
}

#[tokio::test]
async fn a_model_spec_prefers_the_instance_it_names_and_reports_disabled_ones() {
    let mut off = provider("codex-off", "codex", &[SOL]);
    off["constraints"] = json!(["Provider instance is disabled."]);
    let h = harness_with(json!({}), vec![provider("codex", "codex", &[SOL]), off]);
    let r = result(
        &panel(&h, &format!("{{ spec: {{ model: '{SOL}', provider: 'codex' }}, seats: 1, minFamilies: 1 }}")).await,
    );
    assert_eq!(r["seats"][0]["instanceId"], "codex", "{r}");
    let out = panel(&h, &format!("{{ spec: {{ model: '{SOL}' }}, seats: 2, minFamilies: 1 }}")).await;
    assert!(err_text(&out).contains(&format!("model {SOL} {SOL} on codex-off: disabled")), "{}", out.text);
}

#[tokio::test]
async fn a_model_spec_pick_never_lands_in_a_pool_of_the_same_name() {
    let name = format!("model {SOL}");
    let h = harness_with(
        json!({ name.clone(): {"mixed": true, "members": [{"instanceId": "codex-a", "model": SOL}]}}),
        Vec::new(),
    );
    let r = result(&panel(&h, &format!("{{ spec: {{ model: '{SOL}' }}, seats: 1, minFamilies: 1 }}")).await);
    assert_eq!(r["seats"][0]["pool"], Value::Null, "{r}");
    assert_eq!((picks(&h, &name), picks(&h, "")), (0, 1));
}

#[tokio::test]
async fn a_model_spec_finds_its_named_instance_beyond_t3s_short_list() {
    let h = harness_with(json!({}), vec![provider("codex", "codex", &["house-model", SOL])]);
    h.fake.set_short_list(1);
    let r = result(
        &panel(&h, &format!("{{ spec: {{ model: '{SOL}', provider: 'codex' }}, seats: 1, minFamilies: 1 }}")).await,
    );
    assert_eq!(r["seats"][0]["instanceId"], "codex", "{r}");
}

#[tokio::test]
async fn a_model_spec_on_disabled_instances_only_names_each_one() {
    let mut off = Vec::new();
    for id in ["deep-a", "deep-b"] {
        let mut p = provider(id, "codex", &["deepseek-v4"]);
        p["constraints"] = json!(["Provider instance is disabled."]);
        off.push(p);
    }
    let h = harness_with(json!({}), off);
    let out = panel(&h, "{ spec: { model: 'deepseek-v4' }, seats: 1, minFamilies: 1 }").await;
    let e = err_text(&out);
    assert!(e.contains("deep-a disabled") && e.contains("deep-b disabled"), "{e}");
}

#[tokio::test]
async fn a_pool_name_keeps_its_spaces() {
    let h = harness_with(
        json!({" solo ": {"mixed": true, "members": [{"instanceId": "codex-a", "model": SOL}]}}),
        Vec::new(),
    );
    let r = result(&panel(&h, "{ spec: ' solo ', seats: 1, minFamilies: 1 }").await);
    assert_eq!(r["seats"][0]["pool"], " solo ", "{r}");
    assert_eq!(picks(&h, " solo "), 1);
}

#[tokio::test]
async fn a_pool_avoidfamilies_empties_reads_no_thread_counts() {
    let h = harness_with(
        json!({"weighted": {"driver": "claudeAgent", "model": OPUS, "members": [{"instanceId": "claude-a"}]}}),
        Vec::new(),
    );
    h.fake.fault(Rule::on("t3_thread_list").fail(Failure::refused("t3_thread_list: down")));
    let args =
        format!("{{ spec: ['weighted', {{ model: '{SOL}' }}], seats: 1, minFamilies: 1, avoidFamilies: ['claude'] }}");
    let r = result(&panel(&h, &args).await);
    assert_eq!(r["seats"][0]["model"], SOL, "{r}");
}

#[tokio::test]
async fn a_pool_t3_no_longer_runs_is_skipped_and_the_rest_fill_the_panel() {
    let h =
        harness_with(json!({"stale": {"mixed": true, "members": [{"instanceId": "gone", "model": SOL}]}}), Vec::new());
    let r = result(&panel(&h, "{ spec: ['stale', 'judges'], seats: 2, minFamilies: 2 }").await);
    assert_eq!(models(&r), [OPUS, SOL], "{r}");
    let stale = &r["skipped"][0];
    assert_eq!(stale["source"], "pool stale", "{r}");
    assert!(stale["reason"].as_str().unwrap().contains("gone"), "{r}");
}

#[tokio::test]
async fn a_limited_replica_is_named_when_its_model_still_runs() {
    let h = harness();
    limit(&h, "claude-a");
    let out = panel(&h, "{ spec: 'opus', seats: 2, minFamilies: 1 }").await;
    let e = err_text(&out);
    assert!(e.contains(&format!("pool opus {OPUS} on claude-a: limited until")), "{e}");
    untouched(&h);
}

#[tokio::test]
async fn a_ready_member_beats_a_reserve_held_member_of_the_same_model() {
    let h = harness_with(
        json!({"held": {"mixed": true, "members": [
                   {"instanceId": "claude-a", "model": OPUS},
                   {"instanceId": "codex-a", "model": SOL, "reserve": 10}]},
               "sols": {"mixed": true, "members": [{"instanceId": "codex-b", "model": SOL}]}}),
        vec![provider("codex-b", "codex", &[SOL])],
    );
    let r = result(&panel(&h, "{ spec: ['held', 'sols'], seats: 2, minFamilies: 2 }").await);
    assert_eq!(models(&r), [OPUS, SOL], "{r}");
    assert_eq!((&r["seats"][1]["instanceId"], &r["seats"][1]["pool"]), (&json!("codex-b"), &json!("sols")), "{r}");
    assert!(
        r["skipped"].as_array().unwrap().iter().any(|s| s["source"] == "pool held"
            && s["model"] == SOL
            && s["reason"] == "same model as pool sols, which already offers it"),
        "{r}"
    );
    assert_eq!((picks(&h, "held"), picks(&h, "sols")), (1, 1));
}

#[tokio::test]
async fn avoided_families_are_skipped_and_named() {
    let h = harness();
    let r = result(&panel(&h, "{ spec: 'judges', seats: 2, minFamilies: 2, avoidFamilies: ['Claude'] }").await);
    assert_eq!(models(&r), [SOL, GEMINI], "{r}");
    let why = "runs a claude model, a family the panel avoids";
    assert_eq!(
        r["seats"][0]["skipped"],
        json!([{"instanceId": "claude-a", "reason": why}, {"instanceId": "claude-b", "reason": why}])
    );
    assert_eq!(
        r["skipped"][0],
        json!({"source": "pool judges", "instanceId": "claude-a", "model": OPUS, "reason": why})
    );
    let out = panel(&h, "{ spec: 'judges', seats: 3, minFamilies: 2, avoidFamilies: ['claude-opus-5-5'] }").await;
    assert!(err_text(&out).contains(&format!("pool judges {OPUS} on claude-b: {why}")), "{}", out.text);
}

#[tokio::test]
async fn a_limited_member_is_named_in_the_refusal() {
    let h = harness();
    for id in ["codex-a", "gemini-a"] {
        let limit = Limit {
            until: "2026-11-17T21:00:00Z".into(),
            reason: Some("usage limit".into()),
            at: T0.into(),
            thread: None,
        };
        h.app.store.limit_set(id, &limit).unwrap();
    }
    let out = panel(&h, "{ spec: 'judges', seats: 2, minFamilies: 2 }").await;
    let e = err_text(&out);
    assert!(e.contains("found 1 of 2 model families"), "{e}");
    assert!(e.contains(&format!("pool judges {SOL} on codex-a: limited until")), "{e}");
    assert!(e.contains(&format!("pool judges {GEMINI} on gemini-a: limited until")), "{e}");
    untouched(&h);
}

#[tokio::test]
async fn a_role_takes_its_model_slot() {
    let h = harness();
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let path = inspan::platform::config_dir_under(&h.dir.path().join("home"), None).join("workflow.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let cfg = json!({"models": {"reviewer": [{"pool": "claudes"}, {"model": GEMINI, "effort": "high"}],
                                "worker": {"pool": "opus"}}});
    std::fs::write(&path, cfg.to_string()).unwrap();
    let repo = repo.to_string_lossy().into_owned();

    let r = result(&panel(&h, &format!("{{ role: 'reviewer', repo: {repo:?}, seats: 2, minFamilies: 2 }}")).await);
    assert_eq!(models(&r), [OPUS, GEMINI], "{r}");
    assert!(r["from"].as_str().unwrap().starts_with("models.reviewer slot"), "{r}");
    assert_eq!(r["seats"][1]["pool"], Value::Null);
    assert!(r["seats"][1]["pick"].is_i64(), "{r}");

    let out = panel(&h, &format!("{{ role: 'worker', repo: {repo:?}, seats: 2, minFamilies: 1 }}")).await;
    assert!(err_text(&out).contains("found 1 of 2 seats"), "{}", out.text);

    let out = panel(&h, &format!("{{ role: 'judge', repo: {repo:?}, seats: 2, minFamilies: 1 }}")).await;
    assert!(err_text(&out).contains("no model role \"judge\"; roles are ticket, worker, reviewer"), "{}", out.text);
}

#[tokio::test]
async fn bad_arguments_throw_before_any_pick() {
    let h = harness();
    for (args, want) in [
        ("{ spec: 'judges', seats: 0, minFamilies: 1 }", "seats: must be 1 to 16"),
        ("{ spec: 'judges', seats: 2, minFamilies: 3 }", "minFamilies: must be 1 to seats (2)"),
        ("{ role: 'reviewer', spec: 'judges', seats: 2, minFamilies: 1 }", "pass role or spec, not both"),
        ("{ seats: 2, minFamilies: 1 }", "pass role (ticket, worker or reviewer) or spec"),
        (
            "{ spec: 'judges', profile: 'x', seats: 2, minFamilies: 1 }",
            "repo and profile pick a role's slot; pass them with role, not spec",
        ),
        ("{ spec: [], seats: 2, minFamilies: 1 }", "spec: list at least one pool or model"),
        ("{ spec: 'nope', seats: 1, minFamilies: 1 }", "cannot seat 1 distinct models"),
    ] {
        let out = panel(&h, args).await;
        let e = err_text(&out);
        assert!(e.contains(&format!("wf.pickPanel: {want}")), "{args}: {e}");
    }
    let out = panel(&h, "{ spec: 'nope', seats: 1, minFamilies: 1 }").await;
    assert!(
        err_text(&out).contains("skipped pool nope: no pool \"nope\"; configured pools: claudes, judges, opus"),
        "{}",
        out.text
    );
    untouched(&h);
}

#[tokio::test]
async fn a_model_spec_instance_outside_every_pool_gets_its_usage_limit_recorded() {
    let solo = "gpt-6.2-solo";
    let h = harness_with(json!({}), vec![provider("solo-a", "codex", &[solo])]);
    let r = result(&panel(&h, &format!("{{ spec: {{ model: '{solo}' }}, seats: 1, minFamilies: 1 }}")).await);
    assert_eq!(r["seats"][0]["instanceId"], "solo-a", "{r}");
    h.exec(&format!("async () => wf.picked({{ pick: {}, thread: 'judge' }})", r["seats"][0]["pick"])).await;
    let mut t = inspan::fake::thread("judge", "failed", &at(-1));
    t["providerInstanceId"] = json!("solo-a");
    t["latestRunId"] = json!("run:judge:1");
    h.fake.put(t);
    h.fake.set_items("judge", vec![inspan::fake::usage_limit_item("run:judge:1", "You've hit your usage limit.")]);
    h.app.wf.mark_limits().await.unwrap();
    assert!(h.app.store.limits().unwrap().contains_key("solo-a"));
    let out = panel(&h, &format!("{{ spec: {{ model: '{solo}' }}, seats: 1, minFamilies: 1 }}")).await;
    assert!(err_text(&out).contains("solo-a"), "{}", out.text);
}

#[tokio::test]
async fn a_ready_model_whose_id_reads_like_a_last_resort_keeps_its_rank() {
    let odd = "odd; last resort: x";
    let h = harness_with(
        json!({"odd": {"mixed": true, "members": [{"instanceId": "odd-a", "model": odd}]}}),
        vec![provider("odd-a", "codex", &[odd])],
    );
    let r = result(&panel(&h, "{ spec: ['odd', 'claudes'], seats: 2, minFamilies: 1 }").await);
    assert!(models(&r).contains(&odd), "{r}");
}

#[tokio::test]
async fn a_named_instance_never_falls_back_to_a_same_driver_sibling() {
    let crowded = [
        "gpt-6.2-sol-1",
        "gpt-6.2-sol-2",
        "gpt-6.2-sol-3",
        "gpt-6.2-sol-4",
        "gpt-6.2-sol-5",
        "gpt-6.2-sol-6",
        "gpt-6.2-sol-7",
        "gpt-6.2-sol-8",
        SOL,
    ];
    let h = harness_with(json!({}), vec![provider("codex", "codex", &crowded)]);
    h.fake.set_short_list(1);
    h.fake.set_search_limit(8);

    // SOL is missing from both short list and capped search on "codex", while sibling "codex-a" lists it.
    let out =
        panel(&h, &format!("{{ spec: {{ model: '{SOL}', provider: 'codex' }}, seats: 1, minFamilies: 1 }}")).await;
    let e = err_text(&out);
    assert!(e.contains("on codex"), "{e}");
    assert_eq!(picks(&h, ""), 0);

    // When "codex" does list SOL but is usage-limited, sibling "codex-a" still cannot win the seat.
    h.fake.set_short_list(0);
    h.fake.set_search_limit(0);
    limit(&h, "codex");
    let out =
        panel(&h, &format!("{{ spec: {{ model: '{SOL}', provider: 'codex' }}, seats: 1, minFamilies: 1 }}")).await;
    let e = err_text(&out);
    assert!(e.contains("codex limited until"), "{e}");
    assert_eq!(picks(&h, ""), 0);

    // When no instance has id "codex", provider "codex" still selects by driverKind across siblings.
    let driver_only = harness_with(json!({}), vec![provider("codex-b", "codex", &[SOL])]);
    limit(&driver_only, "codex-a");
    let r = result(
        &panel(&driver_only, &format!("{{ spec: {{ model: '{SOL}', provider: 'codex' }}, seats: 1, minFamilies: 1 }}"))
            .await,
    );
    assert_eq!(r["seats"][0]["instanceId"], "codex-b", "{r}");
}

#[tokio::test]
async fn a_disabled_named_instance_with_an_empty_catalog_reports_its_constraint() {
    let mut codex = inspan::fake::disabled_provider("codex", "codex");
    codex["constraints"] = json!(["Provider instance is disabled by policy."]);
    let cursor = inspan::fake::disabled_provider("cursor", "cursor");
    let h = harness_with(json!({}), vec![codex, cursor]);

    // Refusal names the disabled constraint and never substitutes sibling "codex-a".
    let out =
        panel(&h, &format!("{{ spec: {{ model: '{SOL}', provider: 'codex' }}, seats: 1, minFamilies: 1 }}")).await;
    let e = err_text(&out);
    assert!(e.contains("codex") && e.contains("Provider instance is disabled by policy."), "{e}");
    assert!(!e.contains("T3 offers no enabled provider") && !e.contains("T3 lists no instance"), "{e}");
    assert_eq!(picks(&h, ""), 0);

    // When another entry fills the panel, the disabled named instance appears in skipped with its constraint.
    let r = result(
        &panel(
            &h,
            &format!("{{ spec: [{{ model: '{SOL}', provider: 'cursor' }}, {{ model: '{OPUS}' }}], seats: 1, minFamilies: 1 }}"),
        )
        .await,
    );
    assert_eq!(models(&r), [OPUS], "{r}");
    let skipped = r["skipped"].as_array().unwrap();
    assert!(
        skipped.iter().any(|s| s["source"] == format!("model {SOL} on cursor")
            && s["reason"].as_str().is_some_and(|why| why.contains("Provider instance is disabled."))),
        "{r}"
    );
}

#[tokio::test]
async fn a_named_instance_disabled_on_the_search_response_records_no_pick() {
    let h = harness_with(json!({}), vec![provider("codex", "codex", &[SOL])]);
    let gate = Gate::new();
    h.fake.fault(Rule::on("orchestrator_capabilities").target(SOL).call(1).gate(&gate));
    let call = format!("{{ spec: {{ model: '{SOL}', provider: 'codex' }}, seats: 1, minFamilies: 1 }}");
    let fut = panel(&h, &call);
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("expected search call to pause at gate"),
        _ = gate.arrived() => {}
    }
    let mut off = inspan::fake::disabled_provider("codex", "codex");
    off["constraints"] = json!(["Provider instance is disabled mid-check."]);
    h.fake.set_providers(vec![provider("codex-a", "codex", &[SOL]), off]);
    gate.release();
    let out = fut.await;
    let e = err_text(&out);
    assert!(e.contains("codex") && e.contains("Provider instance is disabled mid-check."), "{e}");
    assert_eq!(picks(&h, ""), 0);
}

#[tokio::test]
async fn an_implicit_default_role_uses_another_claude_instance_when_stock_claude_agent_is_disabled() {
    let h = harness_with(json!({}), vec![inspan::fake::disabled_provider("claudeAgent", "claudeAgent")]);
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let repo = repo.to_string_lossy().into_owned();
    let r = result(&panel(&h, &format!("{{ role: 'worker', repo: {repo:?}, seats: 1, minFamilies: 1 }}")).await);
    assert_eq!(r["seats"][0]["instanceId"], "claude-a", "{r}");
}
