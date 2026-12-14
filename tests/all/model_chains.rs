use crate::common::*;
use inspan::config::Config;
use inspan::fake::provider;
use inspan::slots;
use serde_json::{Value, json};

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

async fn call(h: &H, code: &str) -> Value {
    result(&h.exec(&format!("async () => {code}")).await)
}

#[tokio::test]
async fn a_worker_list_skips_an_entry_t3_does_not_offer() {
    let h = harness(json!({}));
    let repo = configure(&h, json!({"models": {"worker": [{"model": "gone-1"}, {"model": SOL, "effort": "high"}]}}));
    let r = call(&h, &format!("wf.slot(\"models\", {{ repo: {repo:?} }})")).await;
    let w = &r["worker"];
    assert_eq!(w["chosen"], 1, "{r}");
    assert_eq!(w["spec"], json!({"model": SOL, "effort": "high"}));
    assert_eq!(
        w["modelSelection"],
        json!({"instanceId": "codex-a", "model": SOL, "options": [{"id": "effort", "value": "high"}]})
    );
    let why = w["skipped"][0]["reason"].as_str().unwrap();
    assert_eq!(w["skipped"][0]["index"], 0);
    assert_eq!(w["skipped"][0]["spec"], json!({"model": "gone-1"}));
    assert!(why.starts_with("T3 offers no enabled provider with model gone-1"), "{why}");
    assert_eq!(w["reason"], format!("chose [1] gpt-6.2-sol effort high; skipped [0] gone-1: {why}"));
    assert_eq!(w["chain"].as_array().unwrap().len(), 2);
    assert!(w.get("warning").is_none(), "{w}");

    let (problems, _) = slots::doctor_eff(Vec::new(), &call(&h, &format!("wf.slots({{ repo: {repo:?} }})")).await);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("model worker[0] gone-1: T3 offers no enabled provider"), "{problems:?}");
}

#[tokio::test]
async fn a_ticket_list_falls_through_a_pool_that_cannot_run_and_a_chosen_pool_gives_the_pick() {
    let h = harness(json!({
        "dry": {"driver": "gemini", "model": GEMINI, "effort": "high", "members": [{"instanceId": "gone-a"}]},
        "sol": {"driver": "codex", "model": SOL, "effort": "high", "members": [{"instanceId": "codex-a"}]}
    }));
    let repo = configure(
        &h,
        json!({"models": {"ticket": [{"pool": "dry"}, {"pool": "missing"}, {"pool": "sol"}, {"model": CLAUDE}]}}),
    );
    let r = call(&h, &format!("wf.slot(\"models\", {{ repo: {repo:?} }})")).await;
    let t = &r["ticket"];
    assert_eq!(t["chosen"], 2, "{r}");
    assert_eq!(t["spec"], json!({"pool": "sol"}));
    assert_eq!(
        t["modelSelection"],
        json!({"pool": "sol", "pick": "wf.pick({ pool: \"sol\" }) gives the modelSelection"})
    );
    let skipped: Vec<i64> = t["skipped"].as_array().unwrap().iter().map(|s| s["index"].as_i64().unwrap()).collect();
    assert_eq!(skipped, [0, 1], "{t}");
    assert!(t["skipped"][0]["reason"].as_str().unwrap().contains("gone-a"), "{t}");
    assert_eq!(t["skipped"][1]["reason"], "pool missing is not in inspan's config");
}

#[tokio::test]
async fn a_list_with_no_runnable_entry_names_each_and_offers_nothing() {
    let h = harness(json!({}));
    let repo = configure(&h, json!({"models": {"worker": [{"model": "gone-1"}, {"pool": "nowhere"}]}}));
    let r = call(&h, &format!("wf.slot(\"models\", {{ repo: {repo:?} }})")).await;
    let w = &r["worker"];
    assert_eq!(w["chosen"], json!(null), "{r}");
    assert_eq!(w["spec"], json!(null), "a rejected entry is not the worker's model");
    assert_eq!(w["modelSelection"], json!(null));
    let problem = w["problem"].as_str().unwrap();
    assert!(problem.starts_with("no worker candidate can run: [0] gone-1: T3 offers no"), "{problem}");
    assert!(problem.ends_with("[1] pool nowhere: pool nowhere is not in inspan's config"), "{problem}");
}

#[tokio::test]
async fn the_reviewer_is_judged_against_the_chosen_worker_entry() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"worker": [{"model": "gone-1"}, {"model": GEMINI, "effort": "high"}],
                          "reviewer": [{"model": GEMINI, "effort": "high"}, {"model": SOL, "effort": "high"}]}}),
    );
    let r = call(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    let m = &r["model"];
    assert_eq!(m["chosen"], 1, "{r}");
    assert_eq!(m["skipped"][0]["reason"], "same model family as models.worker (gemini)");
}

#[tokio::test]
async fn a_profile_overlay_takes_a_list() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"worker": {"model": CLAUDE}},
               "profiles": {"cheap": {"models": {"worker": [{"model": "gone-1"}, {"model": GEMINI}]}}}}),
    );
    let r = call(&h, &format!("wf.slot(\"models\", {{ repo: {repo:?}, profile: \"cheap\" }})")).await;
    assert_eq!(r["worker"]["chosen"], 1, "{r}");
    assert_eq!(r["worker"]["modelSelection"], json!({"instanceId": "gemini-a", "model": GEMINI}));
    assert_eq!(r["worker"]["source"], "profile cheap");
}

#[tokio::test]
async fn an_effort_only_overlay_sets_the_effort_of_each_listed_model() {
    let h = harness(json!({}));
    let repo = configure(
        &h,
        json!({"models": {"worker": [{"model": "gone-1"}, {"model": GEMINI, "effort": "high"}, {"pool": "p"}]},
               "profiles": {"quick": {"models": {"worker": {"effort": "low"}}}}}),
    );
    let r = call(&h, &format!("wf.slot(\"models\", {{ repo: {repo:?}, profile: \"quick\" }})")).await;
    let w = &r["worker"];
    assert_eq!(w["chosen"], 1, "{r}");
    assert_eq!(w["spec"], json!({"model": GEMINI, "effort": "low"}));
    assert_eq!(w["chain"][2]["spec"], json!({"pool": "p"}), "a pool keeps its own effort");
}

#[test]
fn validation_takes_a_list_on_every_role_and_names_a_bad_entry_by_index() {
    let problems = |cfg: Value| slots::validate_config(cfg.as_object().unwrap(), "w.json");
    assert!(problems(json!({"models": {"worker": [{"model": SOL}, {"pool": "p"}]}})).is_empty());
    assert!(problems(json!({"models": {"ticket": [{"model": SOL, "effort": "high"}]}})).is_empty());
    assert!(problems(json!({"profiles": {"cheap": {"models": {"worker": [{"model": SOL}]}}}})).is_empty());
    assert_eq!(
        problems(json!({"models": {"worker": [{"model": SOL}, {"effort": "high"}]}})),
        ["w.json.models.worker[1]: a list entry needs model or pool"]
    );
    assert_eq!(
        problems(json!({"models": {"ticket": [{"pool": "p", "model": SOL}]}})),
        ["w.json.models.ticket[0]: a pool sets the model and effort, so pool stands alone"]
    );
    assert_eq!(
        problems(json!({"profiles": {"cheap": {"models": {"worker": [{"model": ""}]}}}})),
        ["w.json.profiles.cheap.models.worker[0].model: must be a non-empty string"]
    );
    assert_eq!(problems(json!({"models": {"worker": []}})), ["w.json.models.worker: list at least one model or pool"]);
}

#[tokio::test]
async fn a_launch_list_skips_a_model_it_could_not_verify() {
    use inspan::fake::{Failure, Rule};

    let h = harness(json!({
        "sol": {"driver": "codex", "model": SOL, "effort": "high", "members": [{"instanceId": "codex-a"}]}
    }));
    let repo = configure(&h, json!({"models": {"worker": [{"model": CLAUDE}, {"pool": "sol"}]}}));
    h.fake.fault(Rule::on("orchestrator_capabilities").call(1).fail(Failure::down("T3 is restarting")));
    let r = call(&h, &format!("wf.slot(\"models\", {{ repo: {repo:?} }})")).await;
    let w = &r["worker"];
    assert_eq!(w["chosen"], 1, "{r}");
    let why = w["skipped"][0]["reason"].as_str().unwrap();
    assert!(why.starts_with("unverified: T3 unreachable"), "{why}");
}
