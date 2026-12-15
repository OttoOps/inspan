use crate::common::*;
use inspan::config::Config;
use inspan::fake::{Failure, FakeUsage, Rule, provider};
use inspan::slots;
use inspan::store::Limit;
use serde_json::{Value, json};
use std::sync::Arc;

const CLAUDE: &str = "claude-opus-5-5";
const GEMINI: &str = "gemini-4-neon";
const SOL: &str = "gpt-6.2-sol";

fn harness(pools: Value) -> H {
    let h = H::build(Vec::new(), Config::from_value(json!({"pools": pools})).unwrap());
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("gemini-a", "gemini", &[GEMINI]),
        provider("codex-a", "codex", &[SOL]),
    ]);
    h
}

fn configure(h: &H, cfg: Value) -> String {
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let path = inspan::platform::config_dir_under(&h.dir.path().join("home"), None).join("workflow.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, cfg.to_string()).unwrap();
    repo.to_string_lossy().into_owned()
}

async fn slot_as(h: &H, instance: &str, model: &str, call: &str) -> Value {
    h.fake.update(WORKER, json!({"providerInstanceId": instance, "model": model}));
    result(&h.exec_as(WORKER, &format!("async () => {call}")).await)
}

fn reviewer_warnings(r: &Value) -> Vec<&str> {
    r["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|w| w.starts_with("model reviewer"))
        .collect()
}

fn slot(name: &str, repo: &str) -> String {
    format!("wf.slot({name:?}, {{ repo: {repo:?} }})")
}

fn neon_then_sol() -> Value {
    json!({"models": {"reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}})
}

fn selection(instance: &str, model: &str) -> Value {
    json!({"instanceId": instance, "model": model, "options": [{"id": "effort", "value": "high"}]})
}

#[tokio::test]
async fn the_review_slot_takes_the_first_reviewer_of_another_family() {
    let h = harness(json!({}));
    let repo = configure(&h, neon_then_sol());

    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["spec"], json!({"model": GEMINI, "effort": "high"}), "{r}");
    assert_eq!(m["modelSelection"], selection("gemini-a", GEMINI));
    assert_eq!(m["chosen"], 0);
    assert_eq!(m["skipped"], json!([]));
    assert_eq!(m["caller"], json!({"from": "the caller", "family": "claude", "driver": "claudeAgent"}));
    assert_eq!(m["reason"], "chose [0] gemini-4-neon effort high");

    let r = slot_as(&h, "gemini-a", GEMINI, &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["spec"], json!({"model": SOL, "effort": "high"}), "{r}");
    assert_eq!(m["modelSelection"], selection("codex-a", SOL));
    assert_eq!(m["chosen"], 1);
    assert_eq!(
        m["skipped"],
        json!([{"index": 0, "spec": {"model": GEMINI, "effort": "high"},
                "reason": "same model family as the caller (gemini)"}])
    );
    assert_eq!(
        m["reason"],
        "chose [1] gpt-6.2-sol effort high; skipped [0] gemini-4-neon effort high: same model family as the caller (gemini)"
    );
    assert!(m.get("warning").is_none(), "{m}");
    assert_eq!(m["chain"].as_array().unwrap().len(), 2);
    assert!(reviewer_warnings(&r).is_empty(), "{r}");

    let r = slot_as(&h, "gemini-a", GEMINI, &slot("models", &repo)).await;
    assert_eq!(r["reviewer"]["chosen"], 1, "{r}");
    assert_eq!(r["reviewer"]["modelSelection"], selection("codex-a", SOL));
}

#[tokio::test]
async fn a_caller_of_unknown_family_falls_back_to_its_driver() {
    let h = harness(json!({}));
    h.fake.set_providers(vec![
        provider("house-a", "codex", &["house-model", SOL]),
        provider("gemini-a", "gemini", &[GEMINI]),
    ]);
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"model": SOL, "provider": "house-a"}, {"model": GEMINI, "effort": "high"}]}}),
    );
    let r = slot_as(&h, "house-a", "house-model", &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 1, "{r}");
    assert_eq!(m["skipped"][0]["reason"], "same driver as the caller (codex), and no model family to tell them apart");
}

#[tokio::test]
async fn an_all_same_family_chain_takes_the_first_usable_entry_and_warns() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"model": "gemini-0-gone"}, {"model": GEMINI, "effort": "high"},
                                       {"model": GEMINI, "effort": "low"}]}}),
    );
    let r = slot_as(&h, "gemini-a", GEMINI, &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 1, "{r}");
    assert_eq!(m["modelSelection"], selection("gemini-a", GEMINI));
    assert!(m["problem"].is_null(), "{m}");
    let reasons: Vec<&str> = m["skipped"].as_array().unwrap().iter().map(|s| s["reason"].as_str().unwrap()).collect();
    assert_eq!(
        reasons,
        ["T3 offers no enabled provider with model gemini-0-gone", "same model family as the caller (gemini)"]
    );
    let warning = "every reviewer candidate that can run is like the caller, so the review is not independent; \
                   using [1] gemini-4-neon effort high";
    assert_eq!(m["warning"], warning);
    assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")]);
}

#[tokio::test]
async fn a_chain_that_cannot_run_reports_every_candidate() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"model": "gone-1"}, {"model": GEMINI, "effort": "max"}, {"pool": "nowhere"}]}}),
    );
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], json!(null), "{r}");
    let problem = m["problem"].as_str().unwrap();
    assert!(
        problem.starts_with("no reviewer candidate can run: [0] gone-1: T3 offers no enabled provider"),
        "{problem}"
    );
    assert!(problem.contains("[1] gemini-4-neon effort max: effort max is not offered"), "{problem}");
    assert!(problem.ends_with("[2] pool nowhere: pool nowhere is not in inspan's config"), "{problem}");
    assert_eq!(m["modelSelection"], json!(null), "a chain that cannot run offers nothing to launch");
}

#[tokio::test]
async fn a_pool_with_no_member_that_can_run_falls_through_to_the_next_entry() {
    let h = harness(json!({"neon": {"driver": "gemini", "model": GEMINI, "effort": "high",
                                    "members": [{"instanceId": "gemini-off"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        inspan::fake::disabled_provider("gemini-off", "gemini"),
        provider("codex-a", "codex", &[SOL]),
    ]);
    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "neon"}, {"model": SOL, "effort": "high"}]}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 1, "{r}");
    assert_eq!(m["modelSelection"], selection("codex-a", SOL));
    let why = "pool neon has no member that can run: gemini-off disabled (Provider instance is disabled.)";
    assert_eq!(m["skipped"][0]["reason"], why);
    assert_eq!(m["chain"][0]["problem"], why);

    let v = result(&h.exec_as(WORKER, &format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let (problems, _) = slots::doctor_eff(Vec::new(), &v);
    assert_eq!(problems, [format!("model reviewer[0] pool neon: {why}")]);
}

#[tokio::test]
async fn a_reviewer_told_apart_by_driver_launches_off_the_callers_driver() {
    let h = harness(json!({}));
    h.fake.set_providers(vec![
        provider("house-a", "codex", &["house-model", "mystery-1"]),
        provider("other-a", "gemini", &["mystery-1"]),
    ]);
    let repo = configure(&h, json!({"models": {"reviewer": [{"model": "mystery-1", "effort": "high"}]}}));
    let r = slot_as(&h, "house-a", "house-model", &slot("review", &repo)).await;
    assert_eq!(r["model"]["chosen"], 0, "{r}");
    assert_eq!(r["model"]["modelSelection"], selection("other-a", "mystery-1"));

    configure(&h, json!({"models": {"reviewer": {"model": "mystery-1", "effort": "high"}}}));
    let r = slot_as(&h, "house-a", "house-model", &slot("review", &repo)).await;
    assert_eq!(r["model"]["modelSelection"], selection("other-a", "mystery-1"), "a lone reviewer too: {r}");
    assert!(r["model"]["warning"].is_null(), "{r}");
}

#[tokio::test]
async fn a_pool_hint_also_skips_unclassified_members_on_the_callers_driver() {
    let h = harness(json!({"frontier": {"mixed": true, "strategy": "priority", "members": [
        {"instanceId": "claude-b", "model": "house-model"},
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "codex-a", "model": SOL, "effort": "high"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("claude-b", "claudeAgent", &["house-model"]),
        provider("codex-a", "codex", &[SOL]),
    ]);
    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "frontier"}]}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    let sel = &r["model"]["modelSelection"];
    assert_eq!(sel["avoidFamily"], "claude", "{r}");
    assert_eq!(sel["avoidDriver"], "claudeAgent");
    let pick = "async () => wf.pick({ pool: 'frontier', avoidFamily: 'claude', avoidDriver: 'claudeAgent' })";
    let picked = result(&h.exec_as(WORKER, pick).await);
    assert_eq!(picked["instanceId"], "codex-a", "{picked}");
    assert_eq!(
        picked["skipped"],
        json!([{"instanceId": "claude-b", "reason": "same driver as caller"},
               {"instanceId": "claude-a", "reason": "same family as caller"}])
    );
}

#[tokio::test]
async fn without_a_caller_a_worker_pool_gives_the_family_to_avoid() {
    let h = harness(json!({"neon": {"driver": "gemini", "model": GEMINI, "effort": "high",
                                    "members": [{"instanceId": "gemini-a"}]}}));
    let repo = configure(
        &h,
        json!({"models": {"worker": {"pool": "neon"},
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let m = &v["models"]["reviewer"];
    assert_eq!(m["chosen"], 1, "{m}");
    assert_eq!(m["caller"], json!({"from": "models.worker", "family": "gemini", "driver": "gemini"}));
}

#[tokio::test]
async fn a_pool_in_the_chain_passes_avoid_family_or_is_skipped_when_every_member_matches() {
    let h = harness(json!({
        "frontier": {"mixed": true, "members": [
            {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
            {"instanceId": "codex-a", "model": SOL, "effort": "high"}]},
        "claudes": {"driver": "claudeAgent", "model": CLAUDE, "effort": "high",
                    "members": [{"instanceId": "claude-a"}]}
    }));
    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "claudes"}, {"pool": "frontier"}]}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 1, "{r}");
    assert_eq!(m["skipped"][0]["reason"], "every member that can run is like the caller");
    assert_eq!(
        m["modelSelection"],
        json!({"pool": "frontier", "avoidFamily": "claude", "avoidDriver": "claudeAgent",
               "pick": "wf.pick({ pool: \"frontier\", avoidFamily: \"claude\", avoidDriver: \"claudeAgent\" }) gives the modelSelection"})
    );
    let pick = "async () => wf.pick({ pool: 'frontier', avoidFamily: 'claude', avoidDriver: 'claudeAgent' })";
    let picked = result(&h.exec_as(WORKER, pick).await);
    assert_eq!(picked["instanceId"], "codex-a");

    let r = slot_as(&h, "codex-a", SOL, &slot("review", &repo)).await;
    assert_eq!(r["model"]["chosen"], 0, "{r}");
    assert_eq!(r["model"]["modelSelection"]["pool"], "claudes");
    assert_eq!(r["model"]["modelSelection"]["avoidFamily"], "gpt", "every pool it takes carries the caller's hints");
}

#[tokio::test]
async fn a_single_spec_a_single_pool_and_null_resolve_as_before() {
    let h = harness(json!({"frontier": {"mixed": true, "members": [
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "codex-a", "model": SOL, "effort": "high"}]}}));
    let repo = configure(&h, json!({"models": {"reviewer": {"model": GEMINI, "effort": "high"}}}));
    let r = slot_as(&h, "gemini-a", GEMINI, &slot("review", &repo)).await;
    let warning = "the only reviewer, gemini-4-neon effort high, has the same model family as the caller (gemini), \
                   so the review is not independent";
    assert_eq!(
        r["model"],
        json!({"slot": "model.reviewer", "source": "user", "spec": {"model": GEMINI, "effort": "high"},
               "warning": warning, "modelSelection": selection("gemini-a", GEMINI)}),
        "a lone spec is taken as configured, whatever the caller, and warns when it is like the caller"
    );
    assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")]);
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert!(r["model"].get("warning").is_none(), "{r}");
    assert!(reviewer_warnings(&r).is_empty(), "{r}");

    configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "frontier", "avoidFamily": "claude", "avoidDriver": "claudeAgent",
               "pick": "wf.pick({ pool: \"frontier\", avoidFamily: \"claude\", avoidDriver: \"claudeAgent\" }) gives the modelSelection"}),
        "a lone pool carries the caller's hints the way a pool in a list does"
    );
    assert!(r["model"].get("chain").is_none());
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("models", &repo)).await;
    assert_eq!(r["reviewer"]["modelSelection"]["avoidFamily"], "claude", "{r}");
    let pick = "async () => wf.pick({ pool: 'frontier', avoidFamily: 'claude', avoidDriver: 'claudeAgent' })";
    assert_eq!(result(&h.exec_as(WORKER, pick).await)["instanceId"], "codex-a");

    configure(&h, json!({"models": {"reviewer": null}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(r["model"], json!(null), "{r}");
    assert!(reviewer_warnings(&r).is_empty(), "{r}");
}

#[tokio::test]
async fn a_later_layer_or_profile_can_set_or_clear_the_chain() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]},
               "profiles": {"docs": {"models": {"reviewer": {"model": SOL}}},
                            "loose": {"models": {"reviewer": null}}}}),
    );
    std::fs::write(
        std::path::Path::new(&repo).join(".inspan.json"),
        json!({"version": 1, "profiles": {"strict": {"models": {"reviewer": [{"model": SOL, "effort": "high"}]}}}})
            .to_string(),
    )
    .unwrap();
    let as_profile =
        |p: &str| format!("wf.slot(\"review\", {{ repo: {repo:?}, profile: {p:?} }})", repo = repo.as_str());
    let r = slot_as(&h, "claude-a", CLAUDE, &as_profile("docs")).await;
    assert_eq!(r["model"]["spec"], json!({"model": SOL}), "{r}");
    assert!(r["model"].get("chain").is_none());
    let r = slot_as(&h, "claude-a", CLAUDE, &as_profile("loose")).await;
    assert_eq!(r["model"], json!(null), "{r}");
    let r = slot_as(&h, "gemini-a", GEMINI, &as_profile("strict")).await;
    assert_eq!(r["model"]["chosen"], 0, "{r}");
    assert_eq!(r["model"]["chain"].as_array().unwrap().len(), 1);
}

#[test]
fn validation_checks_each_list_entry() {
    let problems = |models: Value| slots::validate_slots(json!({"models": models}).as_object().unwrap(), "w.json");
    assert!(problems(json!({"reviewer": [{"model": SOL}, {"pool": "p"}]})).is_empty());
    assert!(problems(json!({"reviewer": null})).is_empty());
    assert_eq!(
        problems(json!({"reviewer": []})),
        ["w.json.models.reviewer: list at least one model or pool, or use null for none"]
    );
    assert_eq!(
        problems(json!({"reviewer": [{"model": SOL}, {"pool": "p", "effort": "high"}]})),
        ["w.json.models.reviewer[1]: a pool sets the model and effort, so pool stands alone"]
    );
    assert_eq!(
        problems(json!({"reviewer": [{"effort": "high"}]})),
        ["w.json.models.reviewer[0]: a list entry needs model or pool"]
    );
    assert_eq!(problems(json!({"worker": null})).len(), 1, "null stays an overlay-only value for the other roles");
}

#[tokio::test]
async fn inspan_slots_shows_the_chain_and_doctor_checks_every_entry() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"worker": {"model": GEMINI, "effort": "high"},
                          "reviewer": [{"model": GEMINI, "effort": "max"}, {"model": GEMINI, "effort": "high"},
                                       {"pool": "nowhere"}, {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let lines = slots::report_lines(&v);
    let line = lines.iter().find(|l| l.starts_with("model reviewer:")).unwrap();
    assert_eq!(
        line,
        "model reviewer: gpt-6.2-sol effort high; chain [0] gemini-4-neon effort max, [1] gemini-4-neon effort high, \
         [2] pool nowhere, [3] gpt-6.2-sol effort high; chose [3] gpt-6.2-sol effort high; skipped \
         [0] gemini-4-neon effort max: effort max is not offered for gemini-4-neon (low, medium, high); \
         [1] gemini-4-neon effort high: same model family as models.worker (gemini); \
         [2] pool nowhere: pool nowhere is not in inspan's config [user]"
    );

    let (problems, _) = slots::doctor_eff(Vec::new(), &v);
    assert_eq!(
        problems,
        ["model reviewer[0] gemini-4-neon effort max: effort max is not offered for gemini-4-neon (low, medium, high)"]
    );
    let caps = json!({"providers": [provider("gemini-a", "gemini", &[GEMINI]), provider("codex-a", "codex", &[SOL])]});
    let cfg = Config::from_value(json!({})).unwrap();
    let pools = inspan::doctor::pools(&v, Some(&cfg));
    assert_eq!(pools.problems, ["model reviewer[2]: pool nowhere is not in inspan's config"]);
    assert!(inspan::doctor::drivers(&v, Some(&caps), Some(&cfg)).warnings.is_empty());
    assert!(inspan::doctor::models_named(&v).contains(&SOL.to_string()));

    configure(
        &h,
        json!({"models": {"worker": {"model": GEMINI, "effort": "high"},
                          "reviewer": [{"model": SOL, "effort": "max"}, {"model": GEMINI, "effort": "high"}]}}),
    );
    let same = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let warnings = inspan::doctor::drivers(&same, Some(&caps), Some(&cfg)).warnings;
    assert_eq!(
        warnings,
        ["models: models.reviewer: every reviewer candidate that can run is like models.worker, so the review is \
          not independent; using [1] gemini-4-neon effort high"]
    );
}

#[tokio::test]
async fn an_offer_without_the_effort_does_not_make_a_reviewer_independent() {
    let h = harness(json!({}));
    let mut bare = provider("other-a", "gemini", &["mystery-1"]);
    bare["models"][0]["options"] = json!([]);
    h.fake.set_providers(vec![provider("house-a", "codex", &["house-model", "mystery-1"]), bare]);
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"model": "mystery-1", "effort": "high"}, {"model": "mystery-1"}]}}),
    );
    let r = slot_as(&h, "house-a", "house-model", &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 1, "{r}");
    assert_eq!(m["skipped"][0]["reason"], "same driver as the caller (codex), and no model family to tell them apart");
    assert_eq!(m["modelSelection"]["instanceId"], "other-a");
}

#[tokio::test]
async fn an_instance_override_keeps_the_callers_own_family() {
    let h = harness(json!({}));
    let repo = configure(&h, neon_then_sol());
    let call = format!("wf.slot(\"review\", {{ repo: {repo:?}, instance: \"codex-a\" }})");
    let r = slot_as(&h, "gemini-a", GEMINI, &call).await;
    assert_eq!(r["model"]["chosen"], 1, "{r}");
    assert_eq!(r["model"]["caller"], json!({"from": "the caller", "family": "gemini", "driver": "gemini"}));
}

#[tokio::test]
async fn doctor_judges_independence_against_the_worker_not_the_caller() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"worker": {"model": GEMINI, "effort": "high"},
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "max"}]}}),
    );
    let v = slot_as(&h, "claude-a", CLAUDE, &format!("wf.slots({{ repo: {repo:?} }})")).await;
    assert_eq!(v["models"]["reviewer"]["chosen"], 0, "the Claude caller takes Gemini: {v}");
    let caps = json!({"providers": [provider("gemini-a", "gemini", &[GEMINI]), provider("codex-a", "codex", &[SOL])]});
    let warnings = inspan::doctor::drivers(&v, Some(&caps), Some(&Config::from_value(json!({})).unwrap())).warnings;
    assert_eq!(
        warnings,
        ["models: models.reviewer: every reviewer candidate that can run is like models.worker, so the review is \
          not independent; using [0] gemini-4-neon effort high"]
    );
}

#[tokio::test]
async fn a_pool_wf_pick_would_refuse_is_skipped_and_doctor_names_it_even_after_the_choice() {
    let h = harness(json!({
        "stale": {"driver": "gemini", "model": GEMINI, "effort": "high",
                  "members": [{"instanceId": "gone-a"}, {"instanceId": "gemini-a"}]},
        "held": {"driver": "codex", "model": SOL, "effort": "high",
                 "members": [{"instanceId": "codex-a", "reserve": 50.0}]}
    }));
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"pool": "stale"}, {"model": SOL, "effort": "high"}, {"pool": "held"}]}}),
    );
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 1, "{r}");
    assert!(m["chain"][0]["problem"].as_str().unwrap().contains("gone-a is not a T3 provider instance"), "{m}");

    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let (problems, _) = slots::doctor_eff(Vec::new(), &v);
    assert!(problems.iter().any(|p| p.starts_with("model reviewer[0] pool stale:")), "{problems:?}");
    let picked = h.exec("async () => wf.pick({ pool: 'held' })").await;
    let held = v["models"]["reviewer"]["chain"][2]["problem"].as_str().map(String::from);
    assert_eq!(held.is_some(), picked.is_error, "the slot judges the reserve as wf.pick does: {held:?}");
}

#[tokio::test]
async fn the_driver_comparison_reads_every_effort_option() {
    let h = harness(json!({}));
    let mut house = provider("house-a", "codex", &["house-model", "mystery-1"]);
    house["models"][1]["options"] = json!([{"id": "reasoningEffort", "values": ["low"]},
                                           {"id": "effort", "values": ["low", "high"]}]);
    h.fake.set_providers(vec![house, provider("other-a", "gemini", &["mystery-1"])]);
    let repo = configure(&h, json!({"models": {"reviewer": [{"model": "mystery-1", "effort": "high"}]}}));
    let r = slot_as(&h, "house-a", "house-model", &slot("review", &repo)).await;
    assert_eq!(r["model"]["modelSelection"], selection("other-a", "mystery-1"), "{r}");
}

#[tokio::test]
async fn doctor_counts_only_pool_members_that_can_run_as_independent() {
    let h = harness(json!({"frontier": {"mixed": true, "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"},
        {"instanceId": "codex-off", "model": SOL, "effort": "high"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("gemini-a", "gemini", &[GEMINI]),
        inspan::fake::disabled_provider("codex-off", "codex"),
    ]);
    let repo = configure(
        &h,
        json!({"models": {"worker": {"model": GEMINI, "effort": "high"}, "reviewer": [{"pool": "frontier"}]}}),
    );
    let v = slot_as(&h, "claude-a", CLAUDE, &format!("wf.slots({{ repo: {repo:?} }})")).await;
    let caps = json!({"providers": [provider("gemini-a", "gemini", &[GEMINI])]});
    let warnings = inspan::doctor::drivers(&v, Some(&caps), None).warnings;
    assert_eq!(warnings.len(), 1, "{v}");
    assert!(warnings[0].contains("every reviewer candidate that can run is like models.worker"), "{warnings:?}");
}

#[tokio::test]
async fn a_dry_pool_check_reads_no_thread_list() {
    let h = harness(json!({"neon": {"driver": "gemini", "model": GEMINI, "effort": "high", "strategy": "weighted",
                                    "members": [{"instanceId": "gemini-a"}]}}));
    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "neon"}, {"model": SOL, "effort": "high"}]}}));
    let before = h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count();
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(r["model"]["chosen"], 0, "{r}");
    let after = h.fake.calls().iter().filter(|c| *c == "t3_thread_list").count();
    assert_eq!(before, after, "judging a pool must not wait on T3's thread list");
}

#[tokio::test]
async fn a_disabled_member_does_not_hide_the_worker_pools_family() {
    let h = harness(json!({"mixed-worker": {"mixed": true, "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"},
        {"instanceId": "codex-off", "model": SOL, "effort": "high"}]}}));
    h.fake.set_providers(vec![
        provider("gemini-a", "gemini", &[GEMINI]),
        inspan::fake::disabled_provider("codex-off", "codex"),
        provider("codex-a", "codex", &[SOL]),
    ]);
    let repo = configure(
        &h,
        json!({"models": {"worker": {"pool": "mixed-worker"},
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let m = &v["models"]["reviewer"];
    assert_eq!(m["chosen"], 1, "{m}");
    assert_eq!(m["caller"]["family"], "gemini");
}

#[test]
fn offline_doctor_judges_a_reviewer_pool_from_the_inspan_config() {
    let eff = json!({"models": {
        "worker": {"spec": {"model": GEMINI, "effort": "high"}},
        "reviewer": {"spec": {"pool": "neon"}, "chain": [{"spec": {"pool": "neon"}}]}
    }, "profiles": []});
    let cfg = Config::from_value(json!({"pools": {"neon": {"driver": "gemini", "model": GEMINI, "effort": "high",
                                                           "members": [{"instanceId": "gemini-a"}]}}}))
    .unwrap();
    let warnings = inspan::doctor::drivers(&eff, None, Some(&cfg)).warnings;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("every reviewer candidate that can run is like models.worker"), "{warnings:?}");
}

#[tokio::test]
async fn wf_slots_repeats_the_reviewer_fallback_warning() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"model": GEMINI, "effort": "high"}]},
               "profiles": {"docs": {"models": {"reviewer": [{"model": GEMINI, "effort": "high"}]}}}}),
    );
    let v = slot_as(&h, "gemini-a", GEMINI, &format!("wf.slots({{ repo: {repo:?} }})")).await;
    assert!(v["models"]["reviewer"]["warning"].is_string(), "{v}");
    let warnings: Vec<&str> = v["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(warnings.iter().any(|w| w.starts_with("model reviewer: every reviewer candidate")), "{warnings:?}");
    assert!(
        warnings.iter().any(|w| w.starts_with("profile docs: model reviewer: every reviewer candidate")),
        "{warnings:?}"
    );
}

#[tokio::test]
async fn a_worker_pool_member_without_its_model_does_not_hide_the_pools_family() {
    let h = harness(json!({"mixed-worker": {"mixed": true, "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"},
        {"instanceId": "codex-a", "model": "gpt-5.9-gone", "effort": "high"}]}}));
    let repo = configure(
        &h,
        json!({"models": {"worker": {"pool": "mixed-worker"},
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let m = &v["models"]["reviewer"];
    assert_eq!(m["chosen"], 1, "{m}");
    assert_eq!(m["caller"]["family"], "gemini");
}

#[tokio::test]
async fn a_worker_pool_member_beyond_t3s_short_list_still_counts_as_ready() {
    let h = harness(json!({"mixed-worker": {"mixed": true, "members": [
        {"instanceId": "gemini-a", "model": "gemini-4-deep", "effort": "high"},
        {"instanceId": "codex-a", "model": "gpt-5.9-gone", "effort": "high"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("gemini-a", "gemini", &["gemini-3-flash", "gemini-4-deep", GEMINI]),
        provider("codex-a", "codex", &[SOL]),
    ]);
    h.fake.set_short_list(1);
    let repo = configure(
        &h,
        json!({"models": {"worker": {"pool": "mixed-worker"},
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let m = &v["models"]["reviewer"];
    assert_eq!(m["caller"]["family"], "gemini", "{m}");
    assert_eq!(m["chosen"], 1, "{m}");
}

#[tokio::test]
async fn a_failed_search_for_one_worker_member_keeps_the_others_found() {
    let h = harness(json!({"mixed-worker": {"mixed": true, "members": [
        {"instanceId": "gemini-a", "model": "gemini-4-deep", "effort": "high"},
        {"instanceId": "codex-a", "model": "gpt-5.9-other", "effort": "high"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("gemini-a", "gemini", &["gemini-3-flash", "gemini-4-deep", GEMINI]),
        provider("codex-a", "codex", &[SOL, "gpt-5.9-other"]),
    ]);
    h.fake.set_short_list(1);
    h.fake.fault(Rule::on("orchestrator_capabilities").target("gpt-5.9-other").fail(Failure::down("T3 is busy")));
    let repo = configure(
        &h,
        json!({"models": {"worker": {"pool": "mixed-worker"},
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let m = &v["models"]["reviewer"];
    assert_eq!(m["caller"]["family"], "gemini", "{m}");
    assert_eq!(m["chosen"], 1, "{m}");
}

#[tokio::test]
async fn a_worker_pool_with_no_member_that_can_run_gives_no_family() {
    let h = harness(json!({"neon-worker": {"mixed": true, "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "max"}]}}));
    let repo = configure(
        &h,
        json!({"models": {"worker": {"pool": "neon-worker"},
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
    let m = &v["models"]["reviewer"];
    assert!(m["caller"].is_null() || m["caller"]["family"].is_null(), "{m}");
    assert_eq!(m["chosen"], 0, "{m}");
}

#[tokio::test]
async fn a_worker_pool_found_in_the_first_catalog_needs_no_search() {
    let calls = |worker: Value| async move {
        let h = harness(json!({"neon-worker": {"mixed": true, "members": [
            {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"}]}}));
        let repo = configure(
            &h,
            json!({"models": {"worker": worker,
                              "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
        );
        let before = h.fake.calls().iter().filter(|c| *c == "orchestrator_capabilities").count();
        let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
        assert_eq!(v["models"]["reviewer"]["chosen"], 1, "{v}");
        h.fake.calls().iter().filter(|c| *c == "orchestrator_capabilities").count() - before
    };
    let by_model = calls(json!({"model": GEMINI, "effort": "high"})).await;
    let by_pool = calls(json!({"pool": "neon-worker"})).await;
    assert_eq!(by_pool, by_model);
}

#[tokio::test]
async fn a_worker_member_listed_without_its_effort_needs_no_search() {
    let calls = |worker: Value, chosen: u64| async move {
        let h = harness(json!({"neon-worker": {"mixed": true, "members": [
            {"instanceId": "gemini-a", "model": GEMINI, "effort": "max"}]}}));
        let repo = configure(
            &h,
            json!({"models": {"worker": worker,
                              "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
        );
        let before = h.fake.calls().iter().filter(|c| *c == "orchestrator_capabilities").count();
        let v = result(&h.exec(&format!("async () => wf.slots({{ repo: {repo:?} }})")).await);
        assert_eq!(v["models"]["reviewer"]["chosen"], chosen, "{v}");
        h.fake.calls().iter().filter(|c| *c == "orchestrator_capabilities").count() - before
    };
    let by_model = calls(json!({"model": GEMINI, "effort": "high"}), 1).await;
    let by_pool = calls(json!({"pool": "neon-worker"}), 0).await;
    assert_eq!(by_pool, by_model);
}

#[tokio::test]
async fn the_review_slot_resolves_onto_an_instance_that_holds_github_credentials() {
    let h = harness(json!({"frontier": {"mixed": true, "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"},
        {"instanceId": "codex-a", "model": SOL, "effort": "high"}]}}));
    let settings = h.dir.path().join("t3-settings.json");
    let env = json!([{"name": "GH_TOKEN", "value": "test-token"}]);
    let instances = json!({"providerInstances": {
        "gemini-a": {"driver": "gemini", "environment": env},
        "codex-a": {"driver": "codex", "environment": env}}});
    std::fs::write(&settings, instances.to_string()).unwrap();
    h.app.wf.set_usage_source(Some(std::sync::Arc::new(inspan::usage::T3Usage::new(settings))));

    let repo = configure(&h, json!({"models": {"reviewer": {"model": GEMINI, "effort": "high"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(r["model"]["modelSelection"], selection("gemini-a", GEMINI), "{r}");
    assert!(r["model"].get("problem").is_none(), "{r}");

    configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert!(r["model"]["modelSelection"].get("reviewer").is_none(), "{r}");
    let picked = h.exec_as(WORKER, "async () => wf.pick({ pool: 'frontier' })").await;
    assert_eq!(result(&picked)["instanceId"], "gemini-a");
    let refused = h.exec_as(WORKER, "async () => wf.pick({ pool: 'frontier', reviewer: true })").await;
    assert!(err_text(&refused).contains("reviewer"), "{}", refused.text);

    configure(&h, json!({"models": {"reviewer": {"pool": "nowhere"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(r["model"]["modelSelection"], json!(null), "{r}");
    assert!(r["model"]["problem"].as_str().is_some_and(|p| p.contains("nowhere")), "{r}");
}

fn slot_avoiding(name: &str, repo: &str, avoid: &str) -> String {
    format!("wf.slot({name:?}, {{ repo: {repo:?}, {avoid} }})")
}

fn three_families() -> Value {
    json!({"models": {"reviewer": [{"model": CLAUDE, "effort": "high"}, {"model": SOL, "effort": "high"},
                                   {"model": GEMINI, "effort": "high"}]}})
}

#[tokio::test]
async fn a_review_of_work_built_on_two_families_binds_a_third() {
    let h = harness(json!({}));
    let repo = configure(&h, three_families());

    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(r["model"]["chosen"], 1, "without a set the caller's family alone is avoided: {r}");

    let call = slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']");
    let r = slot_as(&h, "claude-a", CLAUDE, &call).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 2, "{r}");
    assert_eq!(m["modelSelection"], selection("gemini-a", GEMINI));
    assert_eq!(
        m["caller"],
        json!({"from": "the avoid set", "family": null, "families": ["claude", "gpt"], "driver": "claudeAgent"})
    );
    let reasons: Vec<&str> = m["skipped"].as_array().unwrap().iter().map(|s| s["reason"].as_str().unwrap()).collect();
    assert_eq!(reasons, ["same model family as the avoid set (claude)", "same model family as the avoid set (gpt)"]);
    assert!(m.get("warning").is_none(), "{m}");
    assert!(reviewer_warnings(&r).is_empty(), "{r}");

    let r =
        slot_as(&h, "gemini-a", GEMINI, &slot_avoiding("models", &repo, "avoidFamilies: ['opus', ' gpt-6.2-sol ']"))
            .await;
    assert_eq!(r["reviewer"]["chosen"], 2, "model ids and padding name their family: {r}");
}

#[tokio::test]
async fn a_review_with_every_family_avoided_warns_that_it_is_not_independent() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"reviewer": [{"model": CLAUDE, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let r = slot_as(&h, "gemini-a", GEMINI, &slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']")).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 0, "{r}");
    let warning = "every reviewer candidate that can run is like the avoid set, so the review is not independent; \
                   using [0] claude-opus-5-5 effort high";
    assert_eq!(m["warning"], warning);
    assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")]);

    configure(&h, json!({"models": {"reviewer": {"model": SOL, "effort": "high"}}}));
    let r = slot_as(&h, "gemini-a", GEMINI, &slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']")).await;
    let warning = "the only reviewer, gpt-6.2-sol effort high, has the same model family as the avoid set (gpt), \
                   so the review is not independent";
    assert_eq!(r["model"]["warning"], warning, "{r}");
    assert_eq!(r["model"]["modelSelection"], selection("codex-a", SOL), "a lone reviewer still runs");
}

#[tokio::test]
async fn a_pool_reviewer_carries_the_avoid_set_to_wf_pick() {
    let h = harness(json!({"frontier": {"mixed": true, "strategy": "priority", "members": [
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "codex-a", "model": SOL, "effort": "high"},
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"}]}}));
    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "frontier"}]}}));
    let avoid = "avoidFamilies: ['claude', 'gpt'], avoidDrivers: ['claudeAgent', 'codex']";
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, avoid)).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "frontier", "avoidFamilies": ["claude", "gpt"], "avoidDrivers": ["claudeAgent", "codex"],
               "pick": "wf.pick({ pool: \"frontier\", avoidFamilies: [\"claude\",\"gpt\"], avoidDrivers: [\"claudeAgent\",\"codex\"] }) gives the modelSelection"}),
        "{r}"
    );
    let pick = format!("async () => wf.pick({{ pool: 'frontier', {avoid} }})");
    let picked = result(&h.exec_as(WORKER, &pick).await);
    assert_eq!(picked["instanceId"], "gemini-a", "{picked}");
    assert_eq!(
        picked["skipped"],
        json!([{"instanceId": "claude-a", "reason": "same family as caller"},
               {"instanceId": "codex-a", "reason": "same family as caller"}])
    );

    configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']")).await;
    let sel = &r["model"]["modelSelection"];
    assert_eq!(sel["avoidFamilies"], json!(["claude", "gpt"]), "a lone pool carries the set too: {r}");
    assert_eq!(sel["avoidDriver"], "claudeAgent");
    let pick =
        "async () => wf.pick({ pool: 'frontier', avoidFamilies: ['claude', 'gpt'], avoidDriver: 'claudeAgent' })";
    assert_eq!(result(&h.exec_as(WORKER, pick).await)["instanceId"], "gemini-a");
}

#[tokio::test]
async fn a_pool_reviewer_with_every_member_avoided_warns_and_still_picks() {
    let h = harness(json!({"frontier": {"mixed": true, "members": [
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "codex-a", "model": SOL, "effort": "high"}]}}));
    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = slot_as(&h, "gemini-a", GEMINI, &slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']")).await;
    let m = &r["model"];
    assert_eq!(
        m["warning"],
        "every member of pool frontier that can run is like the avoid set, so the review is not independent",
        "{r}"
    );
    assert!(m["problem"].is_null(), "{m}");
    assert_eq!(m["modelSelection"]["pool"], "frontier");
    assert!(m["modelSelection"].get("avoidFamilies").is_none(), "{m}");

    let out = h.exec("async () => wf.pick({ pool: 'frontier', avoidFamily: 'claude', avoidFamilies: ['gpt'] })").await;
    assert!(
        err_text(&out).contains("pool frontier has no member outside the claude and gpt model families"),
        "the singular and the set add up: {}",
        out.text
    );
    let out = h.exec("async () => wf.pick({ pool: 'frontier', avoidDrivers: ['claudeAgent', 'codex'] })").await;
    assert!(
        err_text(&out).contains("pool frontier has no member that is not a claudeAgent or codex instance"),
        "{}",
        out.text
    );
}

#[tokio::test]
async fn the_avoid_set_is_only_for_the_review_and_models_slots() {
    let h = harness(json!({}));
    let repo = configure(&h, three_families());
    let out =
        h.exec_as(WORKER, &format!("async () => {}", slot_avoiding("passes", &repo, "avoidFamilies: ['gpt']"))).await;
    assert!(
        err_text(&out).contains("avoidFamilies and avoidDrivers are only supported for the review and models slots"),
        "{}",
        out.text
    );
}

#[tokio::test]
async fn an_explicit_set_is_reported_on_a_lone_reviewer_and_an_empty_set_avoids_nothing() {
    let h = harness(json!({}));
    let repo = configure(&h, json!({"models": {"reviewer": {"model": GEMINI, "effort": "high"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']")).await;
    assert_eq!(
        r["model"]["caller"],
        json!({"from": "the avoid set", "family": null, "families": ["claude", "gpt"], "driver": "claudeAgent"}),
        "{r}"
    );
    assert!(r["model"].get("warning").is_none(), "{r}");

    let repo = configure(
        &h,
        json!({"models": {"worker": {"model": CLAUDE}, "reviewer": [{"model": CLAUDE, "effort": "high"},
                                                                      {"model": SOL, "effort": "high"}]}}),
    );
    let v = result(&h.exec(&format!("async () => {}", slot("review", &repo))).await);
    assert_eq!(v["model"]["chosen"], 1, "with no caller the worker's family is avoided: {v}");
    let call = format!("async () => {}", slot_avoiding("review", &repo, "avoidFamilies: [], avoidDrivers: []"));
    let v = result(&h.exec(&call).await);
    assert_eq!(v["model"]["chosen"], 0, "an explicit empty set does not fall back to models.worker: {v}");
    assert_eq!(v["model"]["caller"]["from"], "the avoid set");
}

#[tokio::test]
async fn a_review_with_no_reviewer_model_warns_that_the_avoid_set_is_unchecked() {
    let h = harness(json!({}));
    let repo = configure(&h, json!({"models": {"reviewer": null}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']")).await;
    assert_eq!(r["model"], json!(null), "{r}");
    assert_eq!(
        reviewer_warnings(&r),
        ["model reviewer: no reviewer model is set, so the review skill runs its own default, which inspan cannot \
          check against the avoid set"]
    );
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert!(reviewer_warnings(&r).is_empty(), "without a set nothing changes: {r}");
}

#[tokio::test]
async fn an_avoid_set_prefers_a_known_third_family_to_an_unclassified_model() {
    let h = harness(json!({}));
    h.fake
        .set_providers(vec![provider("house-a", "codex", &["house-model"]), provider("gemini-a", "gemini", &[GEMINI])]);
    let repo =
        configure(&h, json!({"models": {"reviewer": [{"model": "house-model"}, {"model": GEMINI, "effort": "high"}]}}));
    let call = format!("async () => {}", slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']"));
    let v = result(&h.exec(&call).await);
    let m = &v["model"];
    assert_eq!(m["chosen"], 1, "{v}");
    assert_eq!(m["skipped"][0]["reason"], "model family and driver cannot be told apart from the avoid set");

    configure(&h, json!({"models": {"reviewer": [{"model": "house-model"}]}}));
    let v = result(&h.exec(&call).await);
    assert_eq!(v["model"]["chosen"], 0, "{v}");
    assert_eq!(
        v["model"]["warning"],
        "no reviewer candidate that can run is known to be unlike the avoid set, so the review may not be \
         independent; using [0] house-model, whose model family and driver cannot be told apart from it"
    );

    configure(&h, json!({"models": {"reviewer": {"model": "house-model"}}}));
    let v = result(&h.exec(&call).await);
    assert_eq!(
        v["model"]["warning"],
        "the only reviewer, house-model, has a model family and driver that cannot be told apart from the avoid set, \
         so the review may not be independent",
        "{v}"
    );
}

#[tokio::test]
async fn an_inconclusive_family_probe_leaves_a_lone_pool_runnable_without_hints() {
    let h = harness(json!({"claudes": {"driver": "claudeAgent", "model": CLAUDE, "effort": "high",
                                       "members": [{"instanceId": "claude-a"}]}}));
    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "claudes"}}}));
    h.fake.fault(Rule::on("orchestrator_capabilities").target(CLAUDE).call(2).fail(Failure::down("T3 is busy")));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "claudes", "pick": "wf.pick({ pool: \"claudes\" }) gives the modelSelection"}),
        "a failed probe is not evidence of an unlike member: {r}"
    );
    assert!(r["model"]["problem"].is_null(), "{r}");
}

#[tokio::test]
async fn an_avoid_set_passes_over_a_pool_of_unclassified_models() {
    let h = harness(json!({"house": {"driver": "codex", "model": "house-model",
                                     "members": [{"instanceId": "house-a"}]}}));
    h.fake
        .set_providers(vec![provider("house-a", "codex", &["house-model"]), provider("gemini-a", "gemini", &[GEMINI])]);
    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "house"}, {"model": GEMINI, "effort": "high"}]}}));
    let call = format!("async () => {}", slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']"));
    let v = result(&h.exec(&call).await);
    assert_eq!(v["model"]["chosen"], 1, "{v}");
    assert_eq!(v["model"]["skipped"][0]["reason"], "model family and driver cannot be told apart from the avoid set");

    configure(&h, json!({"models": {"reviewer": {"pool": "house"}}}));
    let v = result(&h.exec(&call).await);
    assert_eq!(
        v["model"]["warning"],
        "no member of pool house that can run is known to be unlike the avoid set, so the review may not be independent",
        "{v}"
    );
    assert_eq!(v["model"]["modelSelection"]["avoidFamilies"], json!(["claude", "gpt"]));
}

#[tokio::test]
async fn an_explicit_empty_set_takes_the_first_reviewer_without_a_warning() {
    let h = harness(json!({}));
    let repo = configure(&h, three_families());
    let call = slot_avoiding("review", &repo, "avoidFamilies: [], avoidDrivers: []");
    let r = slot_as(&h, "claude-a", CLAUDE, &call).await;
    assert_eq!(r["model"]["chosen"], 0, "{r}");
    assert!(r["model"].get("warning").is_none(), "{r}");
    assert_eq!(r["model"]["skipped"], json!([]));
}

#[tokio::test]
async fn a_named_instance_gets_no_lone_pool_hint_from_either_slot_unless_it_passes_a_set() {
    let h = harness(json!({"frontier": {"mixed": true, "members": [
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "codex-a", "model": SOL, "effort": "high"}]}}));
    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    for name in ["review", "models"] {
        let sel = |r: &Value| {
            if name == "review" {
                r["model"]["modelSelection"].clone()
            } else {
                r["reviewer"]["modelSelection"].clone()
            }
        };
        let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding(name, &repo, "instance: 'codex-a'")).await;
        assert_eq!(
            sel(&r),
            json!({"pool": "frontier", "pick": "wf.pick({ pool: \"frontier\" }) gives the modelSelection"}),
            "{name}: {r}"
        );
        let r = slot_as(
            &h,
            "claude-a",
            CLAUDE,
            &slot_avoiding(name, &repo, "instance: 'codex-a', avoidFamilies: ['claude']"),
        )
        .await;
        assert_eq!(sel(&r)["avoidFamily"], "claude", "{name}: an explicit set still applies: {r}");
    }
}

#[tokio::test]
async fn a_pool_whose_unlike_member_cannot_run_warns_instead_of_counting_as_unlike() {
    let h = harness(json!({"frontier": {"mixed": true, "strategy": "priority", "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"},
        {"instanceId": "house-a", "model": "house-model"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("gemini-a", "gemini", &[GEMINI]),
        provider("house-a", "codex", &["house-model"]),
        provider("deep-a", "deepseek", &["deepseek-r1"]),
    ]);
    h.app
        .store
        .limit_set(
            "gemini-a",
            &Limit {
                until: "2026-11-17T21:00:00Z".into(),
                reason: Some("usage limit".into()),
                at: T0.into(),
                thread: None,
            },
        )
        .unwrap();

    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "frontier"}, {"model": "deepseek-r1"}]}}));
    let call = slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']");
    let r = slot_as(&h, "claude-a", CLAUDE, &call).await;
    assert_eq!(r["model"]["chosen"], 1, "rate-limited unlike member cannot verify the pool: {r}");
    assert_eq!(r["model"]["skipped"][0]["reason"], "model family and driver cannot be told apart from the avoid set");

    configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &call).await;
    assert_eq!(
        r["model"]["warning"],
        "no member of pool frontier that can run is known to be unlike the avoid set, so the review may not be independent",
        "{r}"
    );
    assert_eq!(reviewer_warnings(&r).len(), 1, "{r}");
    let v = result(&h.exec(&format!("async () => {call}")).await);
    assert_eq!(
        v["model"]["warning"],
        "no member of pool frontier that can run is known to be unlike the avoid set, so the review may not be independent",
        "{v}"
    );
    let picked = result(&h.exec("async () => wf.pick({ pool: 'frontier', avoidFamilies: ['claude', 'gpt'] })").await);
    assert_eq!(picked["instanceId"], "house-a", "only the unclassified member can run: {picked}");

    // Clear the rate limit and exhaust live usage instead: live usage must count the same way.
    h.app.store.limit_clear("gemini-a").unwrap();
    let usage = Arc::new(FakeUsage::default());
    usage.set("gemini-a", 0.0, Some("2026-11-17T21:00:00Z"));
    h.app.wf.set_usage_source(Some(usage.clone()));
    let r = slot_as(&h, "claude-a", CLAUDE, &call).await;
    assert!(
        r["model"]["warning"].as_str().is_some_and(|w| w.contains("may not be independent")),
        "usage-exhausted unlike member must warn too: {r}"
    );

    // Once gemini-a has usage again, the pool verifies with no warning and wf.pick binds gemini-a.
    usage.set("gemini-a", 80.0, None);
    let r = slot_as(&h, "claude-a", CLAUDE, &call).await;
    assert!(r["model"].get("warning").is_none(), "{r}");
    let picked = result(&h.exec("async () => wf.pick({ pool: 'frontier', avoidFamilies: ['claude', 'gpt'] })").await);
    assert_eq!(picked["instanceId"], "gemini-a", "{picked}");
}

#[tokio::test]
async fn a_failed_probe_on_a_lone_mixed_pool_skips_the_driver_fallback_and_stays_runnable() {
    let h = harness(json!({"frontier": {"mixed": true, "members": [
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "codex-off", "model": SOL, "effort": "high"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        inspan::fake::disabled_provider("codex-off", "codex"),
    ]);
    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));

    // Inconclusive probe: T3 errors while checking the pool. Must not run the legacy driver-only fallback.
    h.fake.fault(Rule::on("orchestrator_capabilities").target(SOL).call(1).fail(Failure::down("T3 is busy")));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "frontier", "pick": "wf.pick({ pool: \"frontier\" }) gives the modelSelection"}),
        "inconclusive probe must leave the pool runnable without avoidDriver: {r}"
    );
    assert!(r["model"]["problem"].is_null(), "{r}");
    assert_eq!(
        r["model"]["warning"],
        "could not verify whether pool frontier has a member unlike the caller, so the review may not be independent",
        "{r}"
    );
    assert_eq!(reviewer_warnings(&r).len(), 1, "{r}");
    let picked = result(&h.exec_as(WORKER, "async () => wf.pick({ pool: 'frontier' })").await);
    assert_eq!(picked["instanceId"], "claude-a", "{picked}");

    // Without the T3 fault, codex-off is still disabled: driver-only fallback must not null out modelSelection.
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "frontier", "pick": "wf.pick({ pool: \"frontier\" }) gives the modelSelection"}),
        "disabled other-driver member must not trigger avoidDriver fallback: {r}"
    );
    assert!(r["model"]["problem"].is_null(), "{r}");
    assert_eq!(
        r["model"]["warning"],
        "every member of pool frontier that can run is like the caller, so the review is not independent",
        "{r}"
    );

    // When another driver IS runnable (same family on another driver), the driver-only fallback still applies.
    let h_other = harness(json!({"claudes": {"mixed": true, "members": [
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "router-a", "model": "claude-sonnet-5-5"}]}}));
    h_other.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("router-a", "openrouter", &["claude-sonnet-5-5"]),
    ]);
    let repo = configure(&h_other, json!({"models": {"reviewer": {"pool": "claudes"}}}));
    let r = slot_as(&h_other, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(r["model"]["modelSelection"]["avoidDriver"], "claudeAgent", "{r}");
    assert!(r["model"]["problem"].is_null(), "{r}");
    assert!(r["model"]["warning"].as_str().is_some_and(|w| w.contains("not independent")), "{r}");

    // A member with an omitted/empty driverKind must not trigger the driver-only fallback.
    let h_unknown_driver = harness(json!({"claudes": {"mixed": true, "members": [
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
        {"instanceId": "unknown-drv", "model": "claude-sonnet-5-5"}]}}));
    h_unknown_driver.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("unknown-drv", "", &["claude-sonnet-5-5"]),
    ]);
    let repo = configure(&h_unknown_driver, json!({"models": {"reviewer": {"pool": "claudes"}}}));
    let r = slot_as(&h_unknown_driver, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "claudes", "pick": "wf.pick({ pool: \"claudes\" }) gives the modelSelection"}),
        "empty driverKind is not proof of another driver: {r}"
    );
    assert!(r["model"]["problem"].is_null(), "{r}");
}

#[tokio::test]
async fn a_named_instance_warns_when_an_unhinted_lone_pool_can_pick_the_callers_family() {
    let h = harness(json!({
        "frontier": {"mixed": true, "strategy": "priority", "members": [
            {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"},
            {"instanceId": "codex-a", "model": SOL, "effort": "high"}]},
        "unlike-first": {"mixed": true, "strategy": "priority", "members": [
            {"instanceId": "codex-a", "model": SOL, "effort": "high"},
            {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"}]},
        "codex-only": {"driver": "codex", "model": SOL, "effort": "high",
                       "members": [{"instanceId": "codex-a"}]}
    }));
    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    for name in ["review", "models"] {
        let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding(name, &repo, "instance: 'codex-a'")).await;
        let m = if name == "review" { &r["model"] } else { &r["reviewer"] };
        assert_eq!(
            m["modelSelection"],
            json!({"pool": "frontier", "pick": "wf.pick({ pool: \"frontier\" }) gives the modelSelection"}),
            "{name}: {r}"
        );
        let warning = m["warning"].as_str().expect("unhinted pool that can pick caller's family must warn");
        assert!(warning.contains("may not be independent"), "{name}: {warning}");
        assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")], "{name}: {r}");
    }
    let picked = result(&h.exec_as(WORKER, "async () => wf.pick({ pool: 'frontier' })").await);
    assert_eq!(picked["instanceId"], "claude-a", "unhinted priority pool picks the caller's family: {picked}");

    // Reversed priority order: unhinted wf.pick selects codex-a, so no false warning.
    configure(&h, json!({"models": {"reviewer": {"pool": "unlike-first"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, "instance: 'codex-a'")).await;
    assert!(r["model"].get("warning").is_none(), "priority strategy selects codex-a first: {r}");
    assert!(reviewer_warnings(&r).is_empty(), "{r}");

    // A pool whose runnable members are all unlike the caller needs no warning even when unhinted.
    configure(&h, json!({"models": {"reviewer": {"pool": "codex-only"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, "instance: 'codex-a'")).await;
    assert!(r["model"].get("warning").is_none(), "{r}");
    assert!(reviewer_warnings(&r).is_empty(), "{r}");

    // An unclassified alias on another driver ahead of Gemini in a priority pool must still warn when unhinted.
    let h_alias = harness(json!({"alias-first": {"mixed": true, "strategy": "priority", "members": [
        {"instanceId": "router-a", "model": "house-model"},
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"}]}}));
    h_alias.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("router-a", "openrouter", &["house-model"]),
        provider("gemini-a", "gemini", &[GEMINI]),
        provider("codex-a", "codex", &[SOL]),
    ]);
    let repo = configure(&h_alias, json!({"models": {"reviewer": {"pool": "alias-first"}}}));
    for name in ["review", "models"] {
        let r = slot_as(&h_alias, "claude-a", CLAUDE, &slot_avoiding(name, &repo, "instance: 'codex-a'")).await;
        let m = if name == "review" { &r["model"] } else { &r["reviewer"] };
        assert_eq!(
            m["modelSelection"],
            json!({"pool": "alias-first", "pick": "wf.pick({ pool: \"alias-first\" }) gives the modelSelection"}),
            "{name}: {r}"
        );
        let warning = m["warning"].as_str().expect("unclassified first priority member must warn when unhinted");
        assert!(warning.contains("may not be independent"), "{name}: {warning}");
        assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")], "{name}: {r}");
    }
}

#[tokio::test]
async fn wf_pick_prefers_a_known_unlike_member_over_an_unclassified_member() {
    let h = harness(json!({"frontier": {"mixed": true, "strategy": "priority", "members": [
        {"instanceId": "house-a", "model": "house-model"},
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"}]}}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("house-a", "codex", &["house-model"]),
        provider("gemini-a", "gemini", &[GEMINI]),
    ]);
    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));

    // Avoid set without caller: wf.slot verifies gemini-a and wf.pick must bind gemini-a, not house-a.
    let call = slot_avoiding("review", &repo, "avoidFamilies: ['claude', 'gpt']");
    let v = result(&h.exec(&format!("async () => {call}")).await);
    assert!(v["model"].get("warning").is_none(), "{v}");
    let picked = result(&h.exec("async () => wf.pick({ pool: 'frontier', avoidFamilies: ['claude', 'gpt'] })").await);
    assert_eq!(picked["instanceId"], "gemini-a", "must prefer known-unlike over unclassified: {picked}");
    assert_eq!(picked["skipped"], json!([{"instanceId": "house-a", "reason": "model family is unknown"}]));

    // With a Claude caller too (both avoidFamilies and avoidDriver passed): still binds gemini-a.
    let r = slot_as(&h, "claude-a", CLAUDE, &call).await;
    assert!(r["model"].get("warning").is_none(), "{r}");
    let picked = result(
        &h.exec_as(
            WORKER,
            "async () => wf.pick({ pool: 'frontier', avoidFamilies: ['claude', 'gpt'], avoidDriver: 'claudeAgent' })",
        )
        .await,
    );
    assert_eq!(picked["instanceId"], "gemini-a", "{picked}");
    assert_eq!(picked["skipped"], json!([{"instanceId": "house-a", "reason": "model family is unknown"}]));

    // Regular caller (avoidFamily + avoidDriver): still prefers known-unlike gemini-a over unclassified house-a.
    let picked = result(
        &h.exec_as(
            WORKER,
            "async () => wf.pick({ pool: 'frontier', avoidFamily: 'claude', avoidDriver: 'claudeAgent' })",
        )
        .await,
    );
    assert_eq!(picked["instanceId"], "gemini-a", "{picked}");
    assert!(picked.get("warning").is_none(), "{picked}");

    // If gemini-a hits a rate limit between wf.slot and wf.pick, wf.pick falls back to house-a with a warning.
    h.app
        .store
        .limit_set(
            "gemini-a",
            &Limit {
                until: "2026-11-17T21:00:00Z".into(),
                reason: Some("usage limit".into()),
                at: T0.into(),
                thread: None,
            },
        )
        .unwrap();
    let picked = result(
        &h.exec_as(
            WORKER,
            "async () => wf.pick({ pool: 'frontier', avoidFamilies: ['claude', 'gpt'], avoidDriver: 'claudeAgent' })",
        )
        .await,
    );
    assert_eq!(picked["instanceId"], "house-a", "{picked}");
    assert!(
        picked["warning"].as_str().is_some_and(|w| w.contains("may not be independent")),
        "unclassified fallback pick must warn: {picked}"
    );
}

#[tokio::test]
async fn empty_avoid_families_keeps_driver_verification() {
    let h = harness(json!({}));
    h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("house-a", "codex", &["house-model"]),
    ]);
    let repo = configure(&h, json!({"models": {"reviewer": {"model": "house-model"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, "avoidFamilies: []")).await;
    assert!(
        r["model"].get("warning").is_none(),
        "empty avoidFamilies keeps only caller's driver, which differs from codex: {r}"
    );
    assert_eq!(r["model"]["modelSelection"]["instanceId"], "house-a");
}

#[tokio::test]
async fn failed_pool_probe_advances_chain_and_surfaces_callerless_lone_pool_error() {
    let h = harness(json!({"neon": {"driver": "gemini", "model": GEMINI, "effort": "high",
                                    "members": [{"instanceId": "gemini-a"}]}}));
    let repo = configure(&h, json!({"models": {"reviewer": [{"pool": "neon"}, {"model": SOL, "effort": "high"}]}}));
    h.fake.fault(Rule::on("orchestrator_capabilities").target(GEMINI).call(1).fail(Failure::down("T3 is busy")));
    let v = result(&h.exec(&format!("async () => {}", slot("review", &repo))).await);
    assert_eq!(v["model"]["chosen"], 1, "chain must skip a pool whose base probe failed: {v}");
    assert_eq!(v["model"]["modelSelection"], selection("codex-a", SOL));

    configure(&h, json!({"models": {"reviewer": {"pool": "neon"}}}));
    h.fake.fault(Rule::on("orchestrator_capabilities").target(GEMINI).call(1).fail(Failure::down("T3 is busy")));
    let v = result(&h.exec(&format!("async () => {}", slot("review", &repo))).await);
    assert_eq!(v["model"]["modelSelection"], json!(null), "callerless lone pool must surface T3 failure: {v}");
    assert!(v["model"]["problem"].as_str().is_some_and(|p| p.contains("T3 is busy")), "{v}");
}

#[tokio::test]
async fn named_instance_review_warns_when_same_family_member_recovers_before_final_probe() {
    struct RecoveringUsage(std::sync::atomic::AtomicUsize);
    impl inspan::usage::UsageSource for RecoveringUsage {
        fn usage<'a>(
            &'a self,
            _instances: &'a [String],
        ) -> inspan::t3::BoxFut<'a, anyhow::Result<inspan::usage::Readings>> {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                let mut usage = std::collections::BTreeMap::new();
                let left = if n == 0 { 0.0 } else { 80.0 };
                usage.insert("claude-a".into(), inspan::usage::Usage { left, resets_at: None });
                Ok(inspan::usage::Readings { usage, ..Default::default() })
            })
        }
    }

    let h = harness(json!({"claudes": {"driver": "claudeAgent", "model": CLAUDE, "effort": "high",
                                       "members": [{"instanceId": "claude-a"}]}}));
    h.app.wf.set_usage_source(Some(Arc::new(RecoveringUsage(std::sync::atomic::AtomicUsize::new(0)))));
    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "claudes"}}}));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("review", &repo, "instance: 'codex-a'")).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "claudes", "pick": "wf.pick({ pool: \"claudes\" }) gives the modelSelection"}),
        "{r}"
    );
    let warning = r["model"]["warning"].as_str().expect("final probe finding same-family member must warn");
    assert!(warning.contains("may not be independent"), "{warning}");
    assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")], "{r}");

    // S13: omitting instance when the lone pool recovers between base and final probe must also warn.
    h.app.wf.set_usage_source(Some(Arc::new(RecoveringUsage(std::sync::atomic::AtomicUsize::new(0)))));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot("review", &repo)).await;
    assert_eq!(
        r["model"]["modelSelection"],
        json!({"pool": "claudes", "pick": "wf.pick({ pool: \"claudes\" }) gives the modelSelection"}),
        "{r}"
    );
    let warning = r["model"]["warning"].as_str().expect("recovering same-family lone pool without instance must warn");
    assert!(warning.contains("not independent"), "{warning}");
    assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")], "{r}");
    let picked = result(&h.exec_as(WORKER, "async () => wf.pick({ pool: 'claudes' })").await);
    assert_eq!(picked["instanceId"], "claude-a", "{picked}");

    // S9: the same recovery scenario through wf.slot("models") must also warn when base probe could not verify.
    h.app.wf.set_usage_source(Some(Arc::new(RecoveringUsage(std::sync::atomic::AtomicUsize::new(0)))));
    let r = slot_as(&h, "claude-a", CLAUDE, &slot_avoiding("models", &repo, "instance: 'codex-a'")).await;
    let warning = r["reviewer"]["warning"].as_str().expect("models slot must warn when unhinted base probe failed");
    assert!(warning.contains("may not be independent"), "{warning}");
    assert_eq!(reviewer_warnings(&r), [format!("model reviewer: {warning}")], "{r}");

    // S12: when an unlike member recovers first in priority before the final unhinted probe, stale same-family warning clears.
    struct UnlikeRecoveringUsage(std::sync::atomic::AtomicUsize);
    impl inspan::usage::UsageSource for UnlikeRecoveringUsage {
        fn usage<'a>(
            &'a self,
            _instances: &'a [String],
        ) -> inspan::t3::BoxFut<'a, anyhow::Result<inspan::usage::Readings>> {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                let mut usage = std::collections::BTreeMap::new();
                usage.insert("claude-a".into(), inspan::usage::Usage { left: 80.0, resets_at: None });
                let gemini_left = if n < 2 { 0.0 } else { 80.0 };
                usage.insert("gemini-a".into(), inspan::usage::Usage { left: gemini_left, resets_at: None });
                Ok(inspan::usage::Readings { usage, ..Default::default() })
            })
        }
    }
    let h_rec = harness(json!({"frontier": {"mixed": true, "strategy": "priority", "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"},
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"}]}}));
    h_rec.app.wf.set_usage_source(Some(Arc::new(UnlikeRecoveringUsage(std::sync::atomic::AtomicUsize::new(0)))));
    let repo_rec = configure(&h_rec, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = slot_as(&h_rec, "claude-a", CLAUDE, &slot_avoiding("review", &repo_rec, "instance: 'codex-a'")).await;
    assert!(r["model"].get("warning").is_none(), "recovered unlike priority member clears stale warning: {r}");
    assert!(reviewer_warnings(&r).is_empty(), "{r}");

    // S14: when an unlike member recovers in a weighted pool alongside a same-family member, stale categorical warning is replaced.
    let h_weighted = harness(json!({"frontier": {"mixed": true, "strategy": "weighted", "members": [
        {"instanceId": "gemini-a", "model": GEMINI, "effort": "high"},
        {"instanceId": "claude-a", "model": CLAUDE, "effort": "high"}]}}));
    h_weighted.app.wf.set_usage_source(Some(Arc::new(UnlikeRecoveringUsage(std::sync::atomic::AtomicUsize::new(0)))));
    let repo_w = configure(&h_weighted, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = slot_as(&h_weighted, "claude-a", CLAUDE, &slot_avoiding("review", &repo_w, "instance: 'codex-a'")).await;
    let warning = r["model"]["warning"].as_str().expect("weighted pool with same-family member must warn");
    assert!(warning.contains("may not be independent"), "stale categorical warning must be replaced: {warning}");
    assert!(!warning.contains("every member"), "stale categorical warning must be replaced: {warning}");

    // S11: a worker role with capability needs resolved via named instance must not get a review-independence warning.
    let h_role = harness(json!({"claudes": {"driver": "claudeAgent", "model": CLAUDE, "effort": "high",
                                            "members": [{"instanceId": "claude-a", "capabilities": ["vision"]}]}}));
    let repo_role = configure(&h_role, json!({"models": {"worker": {"pool": "claudes"}}}));
    std::fs::write(
        std::path::Path::new(&repo_role).join(".inspan.json"),
        json!({"version": 1, "roles": {"designer": {"description": "UI worker", "side": "worker", "needs": ["vision"]}}})
            .to_string(),
    )
    .unwrap();
    let r = slot_as(
        &h_role,
        "claude-a",
        CLAUDE,
        &format!("wf.slot(\"role\", {{ role: \"designer\", repo: {repo_role:?}, instance: \"codex-a\" }})"),
    )
    .await;
    assert!(r.get("warning").is_none(), "worker role must not receive review-independence warning: {r}");
}
