use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::common::*;
use inspan::config::Config;
use inspan::fake::provider;
use inspan::reviewer_env::{self, Policy};
use serde_json::{Value, json};

const SOL: &str = "gpt-6.2-sol";
const CLAUDE: &str = "claude-opus-5-5";
const PERSONAL: &str = "ghp_PersonalTokenThatMustNotShow";

fn reviewer_vars(state: &Path) -> Vec<(String, String)> {
    let out = Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(["github-app", "reviewer-env"])
        .env("INSPAN_STATE_DIR", state)
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| {
            let (k, v) = l.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect()
}

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let helper = format!("!f() {{ echo username=me; echo password={PERSONAL}; }}; f");
        let gitconfig = format!("[credential \"https://github.com\"]\n\thelper = \"{helper}\"\n");
        std::fs::write(dir.path().join("gitconfig"), gitconfig).unwrap();
        let gh = dir.path().join("config").join("gh");
        std::fs::create_dir_all(&gh).unwrap();
        std::fs::write(gh.join("hosts.yml"), format!("github.com:\n    user: me\n    oauth_token: {PERSONAL}\n"))
            .unwrap();
        Home { dir }
    }

    fn command(&self, program: &str, args: &[&str], extra: &[(String, String)]) -> (bool, String) {
        let mut cmd = Command::new(program);
        for k in ["GH_TOKEN", "GITHUB_TOKEN", "GH_CONFIG_DIR", "GIT_ASKPASS", "SSH_ASKPASS", "GH_HOST"] {
            cmd.env_remove(k);
        }
        cmd.args(args)
            .env("HOME", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GH_PROMPT_DISABLED", "1")
            .env("T3CODE_THREAD_ID", "review-thread")
            .envs(extra.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(self.dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(b"protocol=https\nhost=github.com\npath=acme/widgets.git\n\n").unwrap();
        let out = child.wait_with_output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        (out.status.success(), text)
    }
}

fn has_gh() -> bool {
    Command::new("gh").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

#[test]
fn a_review_threads_git_credential_fill_for_github_com_returns_nothing() {
    let home = Home::new();
    let (ok, shown) = home.command("git", &["credential", "fill"], &[]);
    assert!(ok && shown.contains(PERSONAL), "the agent's own chain answers, so the check below can fail: {shown}");

    let vars = reviewer_vars(&home.dir.path().join("state"));
    let (ok, shown) = home.command("git", &["credential", "fill"], &vars);
    assert!(!ok, "{shown}");
    assert!(!shown.contains(PERSONAL) && !shown.contains("password="), "{shown}");

    if has_gh() {
        let (_, shown) = home.command("gh", &["auth", "token"], &[]);
        assert!(shown.contains(PERSONAL), "{shown}");
        let (ok, shown) = home.command("gh", &["auth", "token"], &vars);
        assert!(!ok && !shown.contains(PERSONAL), "{shown}");
    }
}

#[test]
fn a_repositorys_own_credential_helper_is_dropped_and_a_failed_setup_runs_nothing() {
    let home = Home::new();
    let repo = home.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| assert!(Command::new("git").args(args).current_dir(&repo).status().unwrap().success());
    git(&["init", "-q"]);
    let helper = format!("!f() {{ echo username=me; echo password={PERSONAL}; }}; f");
    git(&["config", "credential.https://github.com.helper", &helper]);
    let state = home.dir.path().join("state");
    let inspan = env!("CARGO_BIN_EXE_inspan");
    let state_arg = state.to_string_lossy().into_owned();
    let in_repo = |args: &[&str], params: &str| {
        let mut cmd = Command::new(inspan);
        cmd.args(["github-app", "reviewer-env", "--state-dir", &state_arg, "--"]).args(args);
        cmd.env("HOME", home.dir.path())
            .env("GIT_CONFIG_PARAMETERS", params)
            .env("GIT_CONFIG_GLOBAL", home.dir.path().join("gitconfig"))
            .env("INSPAN_NO_UPDATE_CHECK", "1")
            .current_dir(&repo)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(b"protocol=https\nhost=github.com\npath=acme/widgets.git\n\n").unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.success(),
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)),
        )
    };
    let (ok, shown) = in_repo(&["git", "credential", "fill"], "");
    assert!(!ok && !shown.contains(PERSONAL), "{shown}");
    let inherited = format!("'credential.helper'='{helper}'");
    let (ok, shown) = in_repo(&["git", "credential", "fill"], &inherited);
    assert!(!ok && !shown.contains(PERSONAL), "{shown}");

    std::fs::write(reviewer_env::gh_config_dir(&state).join("hosts.yml"), "github.com: {}\n").unwrap();
    let marker = home.dir.path().join("ran");
    let (ok, shown) = in_repo(&["touch", &marker.to_string_lossy()], "");
    assert!(!ok && shown.contains("gh login"), "{shown}");
    assert!(!marker.exists());
}

#[test]
fn setup_writes_through_no_link_it_finds() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let kept = elsewhere.join("kept");
    std::fs::write(&kept, "keep me\n").unwrap();

    let state = dir.path().join("state");
    std::fs::create_dir_all(reviewer_env::gh_config_dir(&state)).unwrap();
    std::fs::hard_link(&kept, reviewer_env::git_config_global(&state)).unwrap();
    reviewer_env::prepare(&state).unwrap();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "keep me\n");
    assert!(reviewer_env::leak(&reviewer_env::t3_environment(&state)).is_none());

    let linked = dir.path().join("linked");
    std::fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(&elsewhere, linked.join(reviewer_env::DIR)).unwrap();
    let err = reviewer_env::prepare(&linked).unwrap_err();
    assert!(format!("{err:#}").contains("not a plain directory"), "{err:#}");
    assert!(!elsewhere.join("gitconfig").exists());
    assert!(!elsewhere.join("gh").exists());
}

#[test]
fn the_printed_environment_is_one_t3_accepts_as_credential_free() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_vars(&state);
    let env = reviewer_env::t3_environment(&state);
    assert_eq!(reviewer_env::leak(&env), None);
    let instances = json!({"codex-review": {"driver": "codex", "environment": env}, "codex": {"driver": "codex"}});
    assert_eq!(reviewer_env::credential_free(&instances, &Policy::None), vec!["codex-review".to_string()]);
}

#[test]
fn a_managed_policy_is_applied_before_an_instance_counts_as_credential_free() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_vars(&state);
    let env = reviewer_env::t3_environment(&state);
    let instances = json!({"codex-review": {"driver": "codex", "environment": env}});
    let free = |doc: Value| reviewer_env::credential_free(&instances, &Policy::Doc(doc));
    let pinned = |locked: bool, name: &str, value: &str| {
        json!({"limits": {"providers": {"instances": {"codex": {"locked": locked,
            "environment": [{"name": name, "value": value}]}}}}})
    };

    assert_eq!(free(json!({"organization": "Acme"})), vec!["codex-review".to_string()]);
    assert_eq!(free(pinned(false, "GH_TOKEN", "ghp_x")), vec!["codex-review".to_string()], "a fill pin keeps ours");
    assert_eq!(free(pinned(false, "CODEX_HOME", "/opt/codex")), vec!["codex-review".to_string()]);
    assert!(free(pinned(true, "GH_TOKEN", "ghp_x")).is_empty(), "a locked pin replaces ours");
    assert_eq!(free(pinned(true, "CODEX_HOME", "/opt/codex")), vec!["codex-review".to_string()]);
    assert!(free(json!({"limits": {"maxRuntimeMode": "full-access"}})).is_empty(), "T3 then drops the instance's own");
    assert!(reviewer_env::credential_free(&instances, &Policy::Unreadable("policy.json".into())).is_empty());
}

#[test]
fn inspan_fingerprints_a_policy_as_t3_does() {
    let reordered = json!({
        "limits": {"updates": {"allowNightly": false, "mode": "off"}, "maxRuntimeMode": "auto",
            "providers": {"instances": {" codex ": {"environment": [{"value": "/x/gh", "name": " GH_CONFIG_DIR"}],
                "locked": true}}, "allowedDrivers": ["codex", " claudeAgent"]}, "telemetry": false},
        "settings": {"storageCleanup.logsAfterDays": {"locked": true, "value": 30.0},
            "storageCleanup.browserArtifactsAfterDays": {"locked": true, "value": 3e1},
            "worktreesDirectory": {"value": "x\u{1}\u{7f}\u{2028}é/\"\\", "locked": false}},
        "supportUrl": "  https://help.acme.example  ",
        "organization": "\u{a0}Acme Corp\u{feff}",
        "schemaVersion": 1
    });
    let limits = json!({"limits": {"webhookTasks": false, "clients": ["remote", "desktop"], "connect": true,
        "browserCookieImport": false, "providers": {"allowedDrivers": ["codex"]}},
        "settings": {"worktreeCleanup": {"value": null, "locked": true},
            "defaultRuntimeMode": {"locked": false, "value": "auto"}},
        "organization": "Acme", "schemaVersion": 1});
    let fingerprint = inspan::policy_fingerprint::fingerprint;

    assert_eq!(fingerprint(&json!({"organization": "Acme", "schemaVersion": 1})).as_deref(), Some("3d30eb9c00c3"));
    assert_eq!(fingerprint(&reordered).as_deref(), Some("4af5e2832491"));
    assert_eq!(fingerprint(&limits).as_deref(), Some("b0957970bc70"));
    assert_eq!(fingerprint(&json!({"organization": "Acme", "schemaVersion": 1, "extra": true})), None);
    assert_eq!(fingerprint(&json!({"organization": "Acme", "limits": {"connect": "no"}})), None);
}

struct Machine {
    dir: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        Machine { dir: tempfile::tempdir().unwrap() }
    }

    fn policy_file(&self) -> std::path::PathBuf {
        self.dir.path().join("policy.json")
    }

    fn write_policy(&self, text: &str, age: std::time::Duration) {
        std::fs::write(self.policy_file(), text).unwrap();
        let file = std::fs::File::options().write(true).open(self.policy_file()).unwrap();
        file.set_modified(std::time::SystemTime::now() - age).unwrap();
    }

    fn t3_started(&self, managed_policy: Value) {
        let started = jiff::Timestamp::now().to_string();
        let runtime = json!({"startedAt": started, "managedPolicy": managed_policy});
        std::fs::write(self.dir.path().join("server-runtime.json"), runtime.to_string()).unwrap();
    }

    fn t3_stopped(&self) {
        std::fs::remove_file(self.dir.path().join("server-runtime.json")).unwrap();
    }

    fn policy(&self) -> Policy {
        reviewer_env::policy_at(&self.policy_file(), &self.dir.path().join("server-runtime.json"))
    }
}

fn loaded(fingerprint: &str) -> Value {
    json!({"source": "/etc/t3code/policy.json", "organization": "Acme", "fingerprint": fingerprint})
}

fn kind(p: Policy) -> String {
    match p {
        Policy::None => "none".to_string(),
        Policy::Doc(_) => "doc".to_string(),
        Policy::Unreadable(why) => why,
    }
}

const ACME: &str = r#"{"organization": "Acme", "schemaVersion": 1}"#;
const ACME_FINGERPRINT: &str = "3d30eb9c00c3";
const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

#[test]
fn only_the_policy_t3_loaded_counts() {
    let machine = Machine::new();
    machine.t3_started(Value::Null);
    assert_eq!(kind(machine.policy()), "none");
    machine.t3_started(loaded(ACME_FINGERPRINT));
    assert!(kind(machine.policy()).contains("restart T3"), "removed");

    machine.write_policy(ACME, HOUR);
    assert_eq!(kind(machine.policy()), "doc");
    machine.t3_started(Value::Null);
    assert!(kind(machine.policy()).contains("restart T3"), "added");
    machine.t3_started(json!({"source": "/etc/t3code/policy.json", "organization": "Acme"}));
    assert!(kind(machine.policy()).contains("restart T3"), "no fingerprint");
    std::fs::write(machine.dir.path().join("server-runtime.json"), r#"{"startedAt": "2027-01-15T08:00:00Z"}"#).unwrap();
    assert!(kind(machine.policy()).contains("restart T3"), "a T3 that records no policy");
    machine.t3_stopped();
    assert_eq!(kind(machine.policy()), "doc", "T3 not running loads it at start");

    for unknown in [
        r#"{"organization": "Acme", "schemaVersion": 1, "extra": true}"#,
        r#"{"organization": " ", "schemaVersion": 1}"#,
        r#"{"organization": "Acme", "schemaVersion": 2}"#,
        r#"{}"#,
        r#"{"organization": "Acme", "schemaVersion": 1, "limits": {"providers": {"instances": {"codex": {}}}}}"#,
    ] {
        machine.write_policy(unknown, HOUR);
        assert!(kind(machine.policy()).contains("does not match the policy schema"), "{unknown}");
    }
    let instance_lock = r#"{"organization": "Acme", "schemaVersion": 1,
        "settings": {"providerInstances.codex-review": {"value": {"driver": "codex"}, "locked": true}}}"#;
    machine.write_policy(instance_lock, HOUR);
    assert!(kind(machine.policy()).contains("providerInstances"));
}

#[test]
fn a_policy_swapped_in_after_t3_started_gets_no_reviewer_instance() {
    let machine = Machine::new();
    let state = machine.dir.path().join("state");
    reviewer_vars(&state);
    let instances = json!({"codex-review": {"driver": "codex", "environment": reviewer_env::t3_environment(&state)}});
    machine.write_policy(ACME, HOUR);
    machine.t3_started(loaded(ACME_FINGERPRINT));
    assert_eq!(reviewer_env::credential_free(&instances, &machine.policy()), vec!["codex-review".to_string()]);

    let swapped = r#"{"organization": "Acme", "schemaVersion": 1,
        "limits": {"providers": {"instances": {"codex": {"locked": true,
            "environment": [{"name": "GH_TOKEN", "value": "ghp_x"}]}}}}}"#;
    machine.write_policy(swapped, 2 * HOUR);
    let policy = machine.policy();
    assert!(matches!(&policy, Policy::Unreadable(why) if why.contains("restart T3")));
    assert!(reviewer_env::credential_free(&instances, &policy).is_empty());
}

#[test]
fn a_padded_pin_counts_as_t3_applies_it() {
    let machine = Machine::new();
    let state = machine.dir.path().join("state");
    reviewer_vars(&state);
    let instances = json!({"codex-review": {"driver": "codex", "environment": reviewer_env::t3_environment(&state)}});
    let pinned = |driver: &str, name: &str| {
        json!({"organization": "Acme", "schemaVersion": 1, "limits": {"providers": {"instances": {driver: {
            "locked": true, "environment": [{"name": name, "value": "ghp_x"}]}}}}})
    };
    let fingerprint = inspan::policy_fingerprint::fingerprint(&pinned("codex", "GH_TOKEN")).unwrap();
    assert_eq!(inspan::policy_fingerprint::fingerprint(&pinned(" codex ", " GH_TOKEN ")), Some(fingerprint.clone()));

    machine.write_policy(&pinned(" codex ", " GH_TOKEN ").to_string(), HOUR);
    machine.t3_started(loaded(&fingerprint));
    let policy = machine.policy();
    assert!(matches!(policy, Policy::Doc(_)));
    assert!(reviewer_env::credential_free(&instances, &policy).is_empty());
}

#[test]
fn numbers_in_the_policy_file_fingerprint_as_t3_reads_them() {
    let machine = Machine::new();
    machine.write_policy(
        r#"{"schemaVersion":1,"organization":"Acme","settings":{
            "sidebarAutoSettleAfterDays":{"value":1.0000000000000002,"locked":false},
            "usagePriceOverrides":{"value":{"acme-model":{"inputCostPerMillionTokens":665948771516340.2,
                "outputCostPerMillionTokens":2}},"locked":true}}}"#,
        HOUR,
    );
    machine.t3_started(loaded("d56cad3aedbf"));
    assert_eq!(kind(machine.policy()), "doc");
}

#[test]
fn an_environment_that_leaves_a_way_to_a_credential_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let with = |name: &str, value: Value| {
        let mut env = reviewer_env::t3_environment(&state);
        let list = env.as_array_mut().unwrap();
        list.retain(|e| e["name"] != name);
        if !value.is_null() {
            list.push(json!({"name": name, "value": value}));
        }
        reviewer_env::leak(&env)
    };
    assert!(with("GH_TOKEN", json!("ghp_x")).unwrap().contains("GH_TOKEN"));
    assert!(with("GH_TOKEN", Value::Null).is_some(), "a token T3 leaves alone would come from T3's own environment");
    let mut twice = reviewer_env::t3_environment(&state);
    twice.as_array_mut().unwrap().push(json!({"name": "GH_TOKEN", "value": "ghp_x"}));
    assert!(reviewer_env::leak(&twice).unwrap().contains("more than once"));
    assert!(with("INSPAN_REVIEWER", Value::Null).is_some());
    assert!(with("GH_CONFIG_DIR", Value::Null).is_some());
    assert!(with("GH_CONFIG_DIR", json!("reviewer/gh")).unwrap().contains("absolute"));
    assert!(with("GIT_CONFIG_GLOBAL", json!("reviewer/gitconfig")).unwrap().contains("absolute"));

    let helpers = dir.path().join("helpers.gitconfig");
    std::fs::write(&helpers, "[credential]\n\thelper = store\n").unwrap();
    assert!(with("GIT_CONFIG_GLOBAL", json!(helpers)).unwrap().contains("credential helper"));
    let including = dir.path().join("including.gitconfig");
    std::fs::write(&including, format!("[include]\n\tpath = {}\n", helpers.display())).unwrap();
    assert!(with("GIT_CONFIG_GLOBAL", json!(including)).is_some());
    let conditional = dir.path().join("conditional.gitconfig");
    let rule =
        format!("[includeIf \"gitdir:{}/\"]\n\tpath = {}\n", dir.path().join("repo").display(), helpers.display());
    std::fs::write(&conditional, rule).unwrap();
    assert!(with("GIT_CONFIG_GLOBAL", json!(conditional)).unwrap().contains("includes other config"));

    let logged_in = dir.path().join("gh");
    std::fs::create_dir_all(&logged_in).unwrap();
    std::fs::write(logged_in.join("hosts.yml"), "github.com: {}\n").unwrap();
    assert!(with("GH_CONFIG_DIR", json!(logged_in)).unwrap().contains("gh login"));
}

fn harness(state: &Path, review_env: Option<Value>) -> H {
    let pools = json!({"frontier": {"driver": "codex", "model": SOL, "effort": "high", "members": [
        {"instanceId": "codex"}, {"instanceId": "codex-review"}]},
        "mix": {"mixed": true, "members": [{"instanceId": "claude-a", "model": CLAUDE},
            {"instanceId": "codex-review", "model": SOL, "effort": "high"}]}});
    let h = H::build(Vec::new(), Config::from_value(json!({"pools": pools})).unwrap());
    h.fake.set_providers(vec![
        provider("codex", "codex", &[SOL]),
        provider("codex-review", "codex", &[SOL]),
        provider("claude-a", "claudeAgent", &[CLAUDE]),
    ]);
    let mut instances = json!({"codex": {"driver": "codex"}, "codex-review": {"driver": "codex"}});
    if let Some(env) = review_env {
        instances["codex-review"]["environment"] = env;
    }
    let settings = state.join("t3-settings.json");
    std::fs::create_dir_all(state).unwrap();
    std::fs::write(&settings, json!({"providerInstances": instances}).to_string()).unwrap();
    h.app.wf.set_usage_source(Some(Arc::new(inspan::usage::T3Usage::new(settings))));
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

async fn run(h: &H, call: &str) -> Value {
    h.fake.update(WORKER, json!({"providerInstanceId": "claude-a", "model": CLAUDE}));
    result(&h.exec_as(WORKER, &format!("async () => {call}")).await)
}

#[tokio::test]
async fn the_review_slot_launches_only_on_a_credential_free_instance() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let h = harness(&state, Some(reviewer_env::t3_environment(&state)));
    let repo = configure(&h, json!({"models": {"reviewer": {"provider": "codex", "model": SOL, "effort": "high"}}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["reviewerInstances"], json!(["codex-review"]), "{r}");
    assert_eq!(r["model"]["modelSelection"]["instanceId"], "codex-review", "{r}");
    assert!(r["model"]["problem"].is_null(), "{r}");

    configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["model"]["modelSelection"]["reviewer"], json!(true), "{r}");
    assert!(r["model"]["modelSelection"]["pick"].as_str().unwrap().contains("reviewer: true"), "{r}");
    for _ in 0..3 {
        let p = run(&h, "wf.pick({ pool: \"frontier\", reviewer: true })").await;
        assert_eq!(p["instanceId"], "codex-review", "{p}");
    }
}

#[tokio::test]
async fn without_a_credential_free_instance_the_reviewer_cannot_run() {
    let dir = tempfile::tempdir().unwrap();
    let h = harness(&dir.path().join("state"), None);
    let repo = configure(&h, json!({"models": {"reviewer": {"model": SOL, "effort": "high"}}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["reviewerInstances"], json!([]), "{r}");
    assert!(r["model"]["modelSelection"].is_null(), "{r}");
    let problem = r["model"]["problem"].as_str().unwrap();
    assert!(problem.contains("GitHub credentials") && problem.contains("reviewer-env"), "{problem}");

    let repo = configure(&h, json!({"models": {"reviewer": {"pool": "frontier"}}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert!(r["model"]["modelSelection"].is_null(), "{r}");
    let problem = r["model"]["problem"].as_str().unwrap();
    assert!(problem.contains("without GitHub credentials"), "{problem}");

    let out = h.exec_as(WORKER, "async () => wf.pick({ pool: \"frontier\", reviewer: true })").await;
    let text = format!("{out:?}");
    assert!(text.contains("without GitHub credentials"), "{text}");
}

#[tokio::test]
async fn a_chain_that_runs_only_with_credentials_points_at_reviewer_env() {
    let dir = tempfile::tempdir().unwrap();
    let h = harness(&dir.path().join("state"), None);
    let chain = json!([{"model": SOL, "effort": "high"}, {"model": CLAUDE}]);
    let repo = configure(&h, json!({"models": {"reviewer": chain}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["reviewerInstances"], json!([]), "{r}");
    assert!(r["model"]["modelSelection"].is_null(), "{r}");
    assert!(r["model"]["chosen"].is_null(), "{r}");
    let problem = r["model"]["problem"].as_str().unwrap();
    assert!(problem.contains("GitHub credentials"), "{problem}");
    assert!(problem.contains("inspan github-app reviewer-env --json"), "{problem}");
    assert!(!problem.contains("offers no enabled provider"), "{problem}");
    for (i, model) in [(0, format!("{SOL} at effort high")), (1, CLAUDE.to_string())] {
        let why = format!("every T3 provider instance that runs {model} has GitHub credentials");
        assert_eq!(r["model"]["skipped"][i]["reason"], json!(why), "{r}");
    }
}

#[tokio::test]
async fn a_chain_names_the_credentialed_entry_it_skips() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let h = harness(&state, Some(reviewer_env::t3_environment(&state)));
    let chain = json!([{"model": CLAUDE}, {"model": SOL, "effort": "high"}]);
    let repo = configure(&h, json!({"models": {"reviewer": chain}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["model"]["chosen"], json!(1), "{r}");
    assert_eq!(r["model"]["modelSelection"]["instanceId"], "codex-review", "{r}");
    let why = format!("every T3 provider instance that runs {CLAUDE} has GitHub credentials");
    assert_eq!(r["model"]["skipped"][0]["reason"], json!(why), "{r}");
    assert!(r["model"]["reason"].as_str().unwrap().contains(&why), "{r}");
    assert!(r["model"]["problem"].is_null(), "{r}");

    let chain = json!([{"provider": "claude-a", "model": CLAUDE}, {"model": SOL, "effort": "high"}]);
    configure(&h, json!({"models": {"reviewer": chain}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["model"]["chosen"], json!(1), "{r}");
    let reason = r["model"]["skipped"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("matches provider claude-a") && !reason.contains("drop the provider"), "{reason}");

    h.fake.set_providers(vec![
        provider("codex", "codex", &[SOL]),
        provider("codex-review", "codex", &[SOL]),
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("sol-a", "other", &[SOL]),
    ]);
    let chain = json!([{"provider": "sol-a", "model": SOL, "effort": "high"}, {"model": CLAUDE}]);
    configure(&h, json!({"models": {"reviewer": chain}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    let reason = r["model"]["skipped"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("matches provider sol-a") && reason.contains("drop the provider"), "{reason}");
}

#[tokio::test]
async fn the_credential_filter_leaves_the_worker_pool_whole() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let h = harness(&state, Some(reviewer_env::t3_environment(&state)));
    let models = json!({"worker": {"pool": "mix"}, "reviewer": [{"model": SOL, "effort": "high"}]});
    let repo = configure(&h, json!({"models": models}));

    let all = run(&h, &format!("wf.slot(\"models\", {{ repo: {repo:?} }})")).await;
    assert!(all["reviewer"]["workerWarning"].is_null(), "{all}");
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["reviewerInstances"], json!(["codex-review"]), "{r}");
    assert_eq!(r["model"]["modelSelection"]["instanceId"], "codex-review", "{r}");
    assert!(r["model"]["workerWarning"].is_null(), "{r}");

    let mut took = std::collections::BTreeSet::new();
    for _ in 0..4 {
        took.insert(run(&h, "wf.pick({ pool: \"mix\" })").await["instanceId"].as_str().unwrap().to_string());
    }
    assert_eq!(took, ["claude-a", "codex-review"].map(String::from).into(), "{took:?}");
}

#[tokio::test]
async fn the_default_worker_is_judged_from_every_instance() {
    const SONNET: &str = "claude-sonnet-5-5";
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let h = harness(&state, Some(env.clone()));
    h.fake.set_providers(vec![
        provider("codex-review", "codex", &[SOL]),
        provider("claude-a", "claudeAgent", &[CLAUDE]),
        provider("claude-free", "claudeAgent", &[SONNET]),
    ]);
    let instances = json!({"codex-review": {"driver": "codex", "environment": env},
        "claude-a": {"driver": "claudeAgent"}, "claude-free": {"driver": "claudeAgent", "environment": env}});
    std::fs::write(state.join("t3-settings.json"), json!({"providerInstances": instances}).to_string()).unwrap();
    let chain = json!([{"model": SONNET}, {"model": SOL, "effort": "high"}]);
    let repo = configure(&h, json!({"models": {"reviewer": chain}}));

    let r = result(&h.exec(&format!("async () => wf.slot(\"review\", {{ repo: {repo:?} }})")).await);
    assert_eq!(r["model"]["caller"]["from"], "models.worker", "{r}");
    assert_eq!(r["model"]["chosen"], json!(1), "{r}");
    assert_eq!(r["model"]["modelSelection"]["instanceId"], "codex-review", "{r}");
}
