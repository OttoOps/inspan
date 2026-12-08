use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::common::*;
use inspan::config::Config;
use inspan::fake::provider;
use inspan::reviewer_env;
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
fn the_printed_environment_is_one_t3_accepts_as_credential_free() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_vars(&state);
    let env = reviewer_env::t3_environment(&state);
    assert_eq!(reviewer_env::leak(&env), None);
    let instances = json!({"codex-review": {"driver": "codex", "environment": env}, "codex": {"driver": "codex"}});
    assert_eq!(reviewer_env::credential_free(&instances), vec!["codex-review".to_string()]);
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
    assert_eq!(with("GH_TOKEN", Value::Null), None, "a token T3 does not set stays unset");
    assert!(with("INSPAN_REVIEWER", Value::Null).is_some());
    assert!(with("GH_CONFIG_DIR", Value::Null).is_some());

    let helpers = dir.path().join("helpers.gitconfig");
    std::fs::write(&helpers, "[credential]\n\thelper = store\n").unwrap();
    assert!(with("GIT_CONFIG_GLOBAL", json!(helpers)).unwrap().contains("credential helper"));
    let including = dir.path().join("including.gitconfig");
    std::fs::write(&including, format!("[include]\n\tpath = {}\n", helpers.display())).unwrap();
    assert!(with("GIT_CONFIG_GLOBAL", json!(including)).is_some());

    let logged_in = dir.path().join("gh");
    std::fs::create_dir_all(&logged_in).unwrap();
    std::fs::write(logged_in.join("hosts.yml"), "github.com: {}\n").unwrap();
    assert!(with("GH_CONFIG_DIR", json!(logged_in)).unwrap().contains("gh login"));
}

fn harness(state: &Path, review_env: Option<Value>) -> H {
    let pools = json!({"frontier": {"driver": "codex", "model": SOL, "effort": "high", "members": [
        {"instanceId": "codex"}, {"instanceId": "codex-review"}]}});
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

    let out = h.exec_as(WORKER, "async () => wf.pick({ pool: \"frontier\", reviewer: true })").await;
    let text = format!("{out:?}");
    assert!(text.contains("without GitHub credentials"), "{text}");
}
