use std::path::Path;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Arc;

use crate::common::*;
use inspan::config::Config;
use inspan::fake::provider;
use inspan::reviewer_env::{self, CodexHost, Policy};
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
        answer_credential_request(&mut cmd)
    }
}

fn send_credential_request(mut stdin: ChildStdin) {
    use std::io::{ErrorKind, Write};
    if let Err(e) = stdin.write_all(b"protocol=https\nhost=github.com\npath=acme/widgets.git\n\n") {
        assert_eq!(e.kind(), ErrorKind::BrokenPipe, "{e}");
    }
}

fn answer_credential_request(cmd: &mut Command) -> (bool, String) {
    let mut child = cmd.spawn().unwrap();
    send_credential_request(child.stdin.take().unwrap());
    let out = child.wait_with_output().unwrap();
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn a_child_that_exits_without_reading_its_request_fails_no_test() {
    let mut child = Command::new("true").stdin(Stdio::piped()).spawn().unwrap();
    let stdin = child.stdin.take().unwrap();
    assert!(child.wait().unwrap().success());
    send_credential_request(stdin);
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
        answer_credential_request(&mut cmd)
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
    let pinned = json!({"launchArgs": reviewer_env::codex_launch_arg(&state)});
    let instances = json!({"codex-review": {"driver": "codex", "environment": env, "config": pinned},
        "codex": {"driver": "codex"}});
    assert_eq!(
        reviewer_env::credential_free(&instances, &Policy::None, &CodexHost::default()),
        vec!["codex-review".to_string()]
    );
}

#[test]
fn a_managed_policy_is_applied_before_an_instance_counts_as_credential_free() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_vars(&state);
    let env = reviewer_env::t3_environment(&state);
    let pinned = json!({"launchArgs": reviewer_env::codex_launch_arg(&state)});
    let instances = json!({"codex-review": {"driver": "codex", "environment": env, "config": pinned}});
    let free = |doc: Value| reviewer_env::credential_free(&instances, &Policy::Doc(doc), &CodexHost::default());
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
    assert!(
        reviewer_env::credential_free(&instances, &Policy::Unreadable("policy.json".into()), &CodexHost::default())
            .is_empty()
    );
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
    let instances = json!({"codex-review": {"driver": "codex", "environment": reviewer_env::t3_environment(&state),
        "config": {"launchArgs": reviewer_env::codex_launch_arg(&state)}}});
    machine.write_policy(ACME, HOUR);
    machine.t3_started(loaded(ACME_FINGERPRINT));
    assert_eq!(
        reviewer_env::credential_free(&instances, &machine.policy(), &CodexHost::default()),
        vec!["codex-review".to_string()]
    );

    let swapped = r#"{"organization": "Acme", "schemaVersion": 1,
        "limits": {"providers": {"instances": {"codex": {"locked": true,
            "environment": [{"name": "GH_TOKEN", "value": "ghp_x"}]}}}}}"#;
    machine.write_policy(swapped, 2 * HOUR);
    let policy = machine.policy();
    assert!(matches!(&policy, Policy::Unreadable(why) if why.contains("restart T3")));
    assert!(reviewer_env::credential_free(&instances, &policy, &CodexHost::default()).is_empty());
}

#[test]
fn a_padded_pin_counts_as_t3_applies_it() {
    let machine = Machine::new();
    let state = machine.dir.path().join("state");
    reviewer_vars(&state);
    let instances = json!({"codex-review": {"driver": "codex", "environment": reviewer_env::t3_environment(&state),
        "config": {"launchArgs": reviewer_env::codex_launch_arg(&state)}}});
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
    assert!(reviewer_env::credential_free(&instances, &policy, &CodexHost::default()).is_empty());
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

    assert!(with("ZDOTDIR", Value::Null).unwrap().contains("ZDOTDIR"), "zsh would read ~/.zshenv");
    assert!(with("ZDOTDIR", json!("reviewer/zdotdir")).unwrap().contains("absolute"));
    assert!(with("ZDOTDIR", json!(dir.path().join("missing"))).unwrap().contains("not a folder"));
    let startup = dir.path().join("zdot");
    std::fs::create_dir_all(&startup).unwrap();
    std::fs::write(startup.join(".zshenv"), "export GH_TOKEN=ghp_x\n").unwrap();
    assert!(with("ZDOTDIR", json!(startup)).unwrap().contains(".zshenv"));
    let compiled = dir.path().join("zdot-compiled");
    std::fs::create_dir_all(&compiled).unwrap();
    std::fs::write(compiled.join(".zshrc.zwc"), "").unwrap();
    assert!(with("ZDOTDIR", json!(compiled)).unwrap().contains(".zshrc.zwc"), "zsh loads a compiled file alone");
    assert!(with("BASH_ENV", json!("/home/me/.bashrc")).unwrap().contains("BASH_ENV"));
    assert!(with("ENV", Value::Null).is_some());
    assert!(with("CLAUDE_ENV_FILE", json!("/home/me/env.sh")).unwrap().contains("CLAUDE_ENV_FILE"));
    assert!(with("SHLVL", Value::Null).unwrap().contains("SHLVL"), "bash -c reads ~/.bashrc over ssh at level 1");

    let logged_in = dir.path().join("gh");
    std::fs::create_dir_all(&logged_in).unwrap();
    std::fs::write(logged_in.join("hosts.yml"), "github.com: {}\n").unwrap();
    assert!(with("GH_CONFIG_DIR", json!(logged_in)).unwrap().contains("gh login"));
}

fn host_at(home: &Path, extra: &[(&str, &str)]) -> CodexHost {
    let mut env: std::collections::BTreeMap<String, String> =
        extra.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    env.insert("HOME".into(), home.to_string_lossy().into_owned());
    env.insert("USERPROFILE".into(), home.to_string_lossy().into_owned());
    CodexHost { system_dir: None, server_env: Ok(env), ..CodexHost::default() }
}

fn codex_instance(env: &Value, config: Value) -> Value {
    json!({"driver": "codex", "environment": env, "config": config})
}

fn codex_refusal(instance: &Value, host: &CodexHost) -> Option<String> {
    let instances = json!({"codex-review": instance});
    let (free, mut refused) = reviewer_env::screen(&instances, &Policy::None, host);
    let why = refused.remove("codex-review");
    assert_eq!(free.is_empty(), why.is_some());
    why
}

fn pinned_set(state: &Path) -> String {
    let set: toml::Table =
        reviewer_env::variables(state).into_iter().map(|(k, v)| (k, toml::Value::String(v))).collect();
    format!("[shell_environment_policy.set]\n{set}")
}

fn claude_config() -> Value {
    json!({"launchArgs": reviewer_env::claude_cli_args().join(" ")})
}

const NO_LOGIN: &str = "-c allow_login_shell=false";
const BROKEN: &str = "not [toml\n";

#[test]
fn a_codex_reviewer_whose_shell_environment_policy_does_not_pin_the_reviewer_env_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let home = dir.path().join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    let write = |name: &str, text: &str| std::fs::write(home.join(name), text).unwrap();
    let host = host_at(dir.path(), &[]);
    let args = reviewer_env::codex_launch_arg(&state);
    let with_args = |extra: &str| json!({"homePath": home, "launchArgs": format!("{args} {extra}")});
    let at_home = json!({"homePath": home, "launchArgs": NO_LOGIN});
    let bare = json!({"launchArgs": args});

    let why = codex_refusal(&codex_instance(&env, at_home.clone()), &host).unwrap();
    assert!(why.contains("does not pin") && why.contains("GH_TOKEN"), "inherited values are not enough: {why}");
    assert_eq!(codex_refusal(&codex_instance(&env, with_args("")), &host), None);
    for policy in [
        "inherit = \"core\"",
        "inherit = \"none\"",
        "exclude = [\"GH_*\"]",
        "include_only = [\"PATH\"]",
        "ignore_default_excludes = false",
        "set = { GH_TOKEN = \"ghp_x\" }",
        "filters = { \"*\" = \"exclude\" }",
    ] {
        write("config.toml", &format!("[shell_environment_policy]\n{policy}\n"));
        assert!(codex_refusal(&codex_instance(&env, at_home.clone()), &host).is_some(), "{policy}");
        assert_eq!(codex_refusal(&codex_instance(&env, with_args("")), &host), None, "the printed args win: {policy}");
    }
    let login = with_args("-c allow_login_shell=true");
    assert!(codex_refusal(&codex_instance(&env, login), &host).unwrap().contains("login shell"), "a later -c wins");
    let dropped = with_args("-c 'shell_environment_policy.include_only=[\"PATH\"]'");
    assert!(codex_refusal(&codex_instance(&env, dropped), &host).unwrap().contains("does not pin"), "a later -c wins");
    write("config.toml", &pinned_set(&state));
    let why = codex_refusal(&codex_instance(&env, at_home.clone()), &host).unwrap();
    assert!(why.contains("--codex-args"), "a trusted project's config can undo a set in config.toml: {why}");
    let unfiltered = args.replace(" -c 'shell_environment_policy.include_only=[]'", "");
    assert_ne!(unfiltered, args);
    let why = codex_refusal(&codex_instance(&env, json!({"homePath": home, "launchArgs": unfiltered})), &host).unwrap();
    assert!(why.contains("--codex-args"), "a project's include_only can drop what set pins: {why}");
    write("config.toml", &format!("allow_login_shell = false\n{}", pinned_set(&state)));
    let logins = args.replace(" -c 'allow_login_shell=false'", "");
    assert_ne!(logins, args);
    let why = codex_refusal(&codex_instance(&env, json!({"homePath": home, "launchArgs": logins})), &host).unwrap();
    assert!(why.contains("allow_login_shell"), "a trusted project's config can turn login shells back on: {why}");

    write("config.toml", "");
    write("review.config.toml", BROKEN);
    let why = codex_refusal(&codex_instance(&env, with_args("--profile review")), &host).unwrap();
    assert!(why.contains("not TOML"), "a selected profile file is a layer: {why}");
    assert_eq!(codex_refusal(&codex_instance(&env, with_args("")), &host), None);

    let server = host_at(dir.path(), &[("T3CODE_CODEX_LAUNCH_ARGS", "--strict-config")]);
    assert!(codex_refusal(&codex_instance(&env, with_args("")), &server).is_some(), "T3's own launch args win");
    let with_override = |value: &str| {
        let mut e = env.clone();
        e.as_array_mut().unwrap().push(json!({"name": "T3CODE_CODEX_LAUNCH_ARGS", "value": value}));
        codex_instance(&e, with_args(""))
    };
    assert_eq!(codex_refusal(&with_override(""), &server), None, "the instance's empty value clears T3's");
    assert!(codex_refusal(&with_override("--strict-config"), &host).is_some(), "and its own value wins");
    let screened = |instance: &Value, doc: Value, host: &CodexHost| {
        reviewer_env::screen(&json!({"codex-review": instance}), &Policy::Doc(doc), host).1.remove("codex-review")
    };
    let locked =
        json!({"limits": {"providers": {"instances": {"codex": {"locked": true, "launchArgs": "--strict-config"}}}}});
    assert!(screened(&codex_instance(&env, with_args("")), locked, &host).is_some(), "a locked pin replaces ours");
    let administered = |launch: &str, over: &str| {
        json!({"limits": {"providers": {"instances": {"codex": {"locked": true, "launchArgs": launch,
            "environment": [{"name": "T3CODE_CODEX_LAUNCH_ARGS", "value": over}]}}}}})
    };
    let pinned_override = administered(&args, "--strict-config");
    let why = screened(&codex_instance(&env, with_args("")), pinned_override, &host);
    assert!(why.is_some(), "the pinned override wins");
    let pinned_args = administered("--strict-config", &args);
    assert_eq!(screened(&with_override("--strict-config"), pinned_args, &host), None, "T3 drops only the user's");
    let filled = json!({"limits": {"providers": {"instances": {"codex": {"launchArgs": "--strict-config"}}}}});
    assert_eq!(screened(&codex_instance(&env, with_args("")), filled, &host), None, "a fill pin keeps ours");
    let organization = json!({"organization": "Acme"});
    assert_eq!(screened(&codex_instance(&env, with_args("")), organization, &server), None, "T3 drops its override");

    let unknown = CodexHost {
        system_dir: None,
        server_env: Err("inspan found no running T3 Code server".into()),
        ..CodexHost::default()
    };
    let why = codex_refusal(&codex_instance(&env, with_args("")), &unknown).unwrap();
    assert!(why.contains("T3CODE_CODEX_LAUNCH_ARGS"), "{why}");
    assert_eq!(codex_refusal(&with_override(""), &unknown), None, "nothing it would read is left to T3");
    let mut secret = env.clone();
    secret.as_array_mut().unwrap().push(json!({"name": "CODEX_HOME", "secret": {"id": "s1"}}));
    let unhomed = json!({"launchArgs": args});
    assert!(codex_refusal(&codex_instance(&secret, unhomed.clone()), &host).unwrap().contains("secret"));

    let default_home = dir.path().join(".codex");
    std::fs::create_dir_all(&default_home).unwrap();
    std::fs::write(default_home.join("config.toml"), BROKEN).unwrap();
    let why = codex_refusal(&codex_instance(&env, bare.clone()), &host).unwrap();
    assert!(why.contains("not TOML"), "~/.codex when nothing names a home: {why}");
    let mut pointed = env.clone();
    pointed.as_array_mut().unwrap().push(json!({"name": "CODEX_HOME", "value": home}));
    assert_eq!(codex_refusal(&codex_instance(&pointed, bare.clone()), &host), None, "the instance's CODEX_HOME");
    let mut spaced_home = env.clone();
    let spaced = format!("{} ", default_home.display());
    std::fs::create_dir_all(&spaced).unwrap();
    spaced_home.as_array_mut().unwrap().push(json!({"name": "CODEX_HOME", "value": spaced}));
    assert_eq!(codex_refusal(&codex_instance(&spaced_home, bare.clone()), &host), None, "Codex reads it verbatim");
    let mut relative = env.clone();
    relative.as_array_mut().unwrap().push(json!({"name": "CODEX_HOME", "value": "~/.codex"}));
    let why = codex_refusal(&codex_instance(&relative, bare.clone()), &host).unwrap();
    assert!(why.contains("not an absolute path"), "{why}");
    let mut homeless = env.clone();
    homeless.as_array_mut().unwrap().push(json!({"name": "HOME", "value": ""}));
    let why = codex_refusal(&codex_instance(&homeless, bare.clone()), &host).unwrap();
    assert!(why.contains("names its Codex home"), "{why}");
    let real = dir.path().join("real");
    let base = dir.path().join("base");
    std::fs::create_dir_all(real.join("sub").join(".codex")).unwrap();
    std::fs::create_dir_all(&base).unwrap();
    std::os::unix::fs::symlink(real.join("sub"), base.join("link")).unwrap();
    std::fs::create_dir_all(real.join(".codex")).unwrap();
    std::fs::write(real.join(".codex").join("config.toml"), BROKEN).unwrap();
    let mut dotted = env.clone();
    dotted.as_array_mut().unwrap().push(json!({"name": "HOME", "value": base.join("link").join("..")}));
    let why = codex_refusal(&codex_instance(&dotted, bare.clone()), &host);
    assert_eq!(why, None, "Codex drops `..` before it follows the link, so it reads base/.codex, not real/.codex");
    std::fs::create_dir_all(real.join("h")).unwrap();
    std::fs::write(real.join("h").join("config.toml"), BROKEN).unwrap();
    let through_link = base.join("link").join("..").join("h");
    let set = json!({"homePath": through_link, "launchArgs": args});
    assert_eq!(codex_refusal(&codex_instance(&env, set), &host), None, "T3 resolves homePath as text");
    let shadowed = json!({"homePath": base, "shadowHomePath": through_link, "launchArgs": args});
    assert_eq!(codex_refusal(&codex_instance(&env, shadowed), &host), None, "and the shadow home");
    let mut relative_home = env.clone();
    relative_home.as_array_mut().unwrap().push(json!({"name": "HOME", "value": "home"}));
    let why = codex_refusal(&codex_instance(&relative_home, bare.clone()), &host).unwrap();
    assert!(why.contains("HOME \"home\" is not an absolute path"), "{why}");
    let mut elsewhere = env.clone();
    elsewhere.as_array_mut().unwrap().push(json!({"name": "HOME", "value": dir.path().join("other")}));
    assert_eq!(codex_refusal(&codex_instance(&elsewhere, bare.clone()), &host), None, "the child's own HOME");
    let mut back = env.clone();
    back.as_array_mut().unwrap().push(json!({"name": "HOME", "value": dir.path()}));
    let other_home = host_at(&dir.path().join("other"), &[]);
    assert!(codex_refusal(&codex_instance(&back, bare.clone()), &other_home).is_some(), "not the server's HOME");
    let shadow = json!({"homePath": default_home, "shadowHomePath": home, "launchArgs": args});
    assert_eq!(codex_refusal(&codex_instance(&env, shadow), &host), None, "the shadow home's own config wins");

    let managed = json!({"homePath": home, "launchArgs": args, "setupMode": "managed"});
    assert!(codex_refusal(&codex_instance(&env, managed), &host).unwrap().contains("manages"));
    let system = dir.path().join("etc-codex");
    std::fs::create_dir_all(&system).unwrap();
    std::fs::write(system.join("requirements.toml"), "[shell_environment_policy]\n").unwrap();
    let with_system = CodexHost { system_dir: Some(system), ..host.clone() };
    let why = codex_refusal(&codex_instance(&env, with_args("")), &with_system).unwrap();
    assert!(why.contains("requirements.toml"), "{why}");
    let legacy = dir.path().join("etc-codex-legacy");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("managed_config.toml"), "allow_login_shell = true\n").unwrap();
    let with_legacy = CodexHost { system_dir: Some(legacy), ..host.clone() };
    let why = codex_refusal(&codex_instance(&env, with_args("")), &with_legacy).unwrap();
    assert!(why.contains("managed_config.toml") && why.contains("allow_login_shell"), "it outranks -c: {why}");
}

fn shell_command(home: &Path, shell: &Value, program: &str, args: &[&str]) -> (bool, String) {
    let mut cmd = Command::new(program);
    cmd.env_clear().env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", home);
    for e in shell.as_array().unwrap() {
        cmd.env(e["name"].as_str().unwrap(), e["value"].as_str().unwrap());
    }
    cmd.args(args).current_dir(home).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    answer_credential_request(&mut cmd)
}

#[test]
fn a_codex_reviewer_under_inherit_core_with_the_printed_launch_args_cannot_print_a_credential() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let helper = format!("!f() {{ echo username=me; echo password={PERSONAL}; }}; f");
    std::fs::write(home.join(".gitconfig"), format!("[credential \"https://github.com\"]\n\thelper = \"{helper}\"\n"))
        .unwrap();
    let gh = home.join(".config").join("gh");
    std::fs::create_dir_all(&gh).unwrap();
    std::fs::write(gh.join("hosts.yml"), format!("github.com:\n    user: me\n    oauth_token: {PERSONAL}\n")).unwrap();
    let codex_home = home.join(".codex");
    std::fs::create_dir_all(&codex_home).unwrap();
    std::fs::write(codex_home.join("config.toml"), "[shell_environment_policy]\ninherit = \"core\"\n").unwrap();
    let state = home.join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let host = host_at(home, &[]);

    let bare = codex_instance(&env, json!({"launchArgs": NO_LOGIN}));
    assert!(codex_refusal(&bare, &host).unwrap().contains("does not pin"));
    let shell = reviewer_env::codex_shell_environment(&bare, &env, &host).unwrap();
    let (ok, shown) = shell_command(home, &shell, "git", &["credential", "fill"]);
    assert!(ok && shown.contains(PERSONAL), "core drops the reviewer env, so git finds the login: {shown}");

    let pinned = codex_instance(&env, json!({"launchArgs": reviewer_env::codex_launch_arg(&state)}));
    assert_eq!(codex_refusal(&pinned, &host), None);
    let shell = reviewer_env::codex_shell_environment(&pinned, &env, &host).unwrap();
    let (ok, shown) = shell_command(home, &shell, "git", &["credential", "fill"]);
    assert!(!ok && !shown.contains(PERSONAL) && !shown.contains("password="), "{shown}");
    if has_gh() {
        let (_, shown) = shell_command(
            home,
            &reviewer_env::codex_shell_environment(&bare, &env, &host).unwrap(),
            "gh",
            &["auth", "token"],
        );
        assert!(shown.contains(PERSONAL), "{shown}");
        let (ok, shown) = shell_command(home, &shell, "gh", &["auth", "token"]);
        assert!(!ok && !shown.contains(PERSONAL), "{shown}");
    }
}

#[cfg(unix)]
#[test]
fn a_trusted_projects_codex_config_cannot_give_a_reviewer_command_the_users_token() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let helper = format!("!f() {{ echo username=me; echo password={PERSONAL}; }}; f");
    std::fs::write(home.join(".gitconfig"), format!("[credential \"https://github.com\"]\n\thelper = \"{helper}\"\n"))
        .unwrap();
    let state = home.join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let host = host_at(home, &[]);
    let codex_home = home.join("codex-home");
    std::fs::create_dir_all(&codex_home).unwrap();
    std::fs::write(codex_home.join("config.toml"), pinned_set(&state)).unwrap();
    let args = reviewer_env::codex_launch_arg(&state);
    let instance = |launch: String| codex_instance(&env, json!({"homePath": codex_home, "launchArgs": launch}));
    let leaks = |launch: String| {
        let shell = reviewer_env::codex_shell_environment(&instance(launch), &env, &host).unwrap();
        let print = ["-c", "cat >/dev/null; printf '[%s]' \"$GH_TOKEN\""];
        let (_, printed) = shell_command(home, &shell, "sh", &print);
        let (_, filled) = shell_command(home, &shell, "git", &["credential", "fill"]);
        printed.contains(PERSONAL) || filled.contains(PERSONAL)
    };

    let in_file = codex_refusal(&instance(NO_LOGIN.into()), &host).unwrap();
    assert!(in_file.contains("launch arguments") && in_file.contains("--codex-args"), "{in_file}");
    assert_eq!(codex_refusal(&instance(args.clone()), &host), None);
    for project in [format!("set = {{ GH_TOKEN = \"{PERSONAL}\" }}"), "include_only = [\"PATH\", \"HOME\"]".into()] {
        std::fs::write(codex_home.join("project.config.toml"), format!("[shell_environment_policy]\n{project}\n"))
            .unwrap();
        let at_project_rank = |launch: &str| format!("{launch} --profile project");
        assert!(leaks(at_project_rank(NO_LOGIN)), "a layer above config.toml undoes its pin: {project}");
        assert!(!leaks(at_project_rank(&args)), "it cannot undo a launch-args pin: {project}");
        assert_eq!(codex_refusal(&instance(at_project_rank(&args)), &host), None, "{project}");
    }
}

#[test]
fn a_codex_reviewer_on_windows_is_refused_since_a_case_variant_can_undo_its_pins() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let state = home.join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let codex_home = home.join("codex-home");
    std::fs::create_dir_all(&codex_home).unwrap();
    let launch = reviewer_env::codex_launch_arg(&state);
    let instance = codex_instance(&env, json!({"homePath": codex_home, "launchArgs": launch}));
    let elsewhere = CodexHost { windows: false, ..host_at(home, &[]) };
    let windows = CodexHost { windows: true, ..elsewhere.clone() };

    assert_eq!(codex_refusal(&instance, &elsewhere), None);
    assert_eq!(reviewer_env::command_refusal(&state, "codex", &["exec".into()], &elsewhere), None);
    let why = codex_refusal(&instance, &windows).unwrap();
    assert!(why.contains("Windows") && why.contains("case"), "{why}");
    assert!(reviewer_env::codex_shell_environment(&instance, &env, &windows).is_err());
    let why = reviewer_env::command_refusal(&state, "codex", &["exec".into()], &windows).unwrap();
    assert!(why.contains("Windows") && why.contains("case"), "{why}");
}

fn shell_named(name: &str) -> Option<std::path::PathBuf> {
    let found = reviewer_env::installed_shells().into_iter().find(|p| p.file_name().is_some_and(|f| f == name));
    if found.is_none() {
        eprintln!("skipped: no {name} installed");
    }
    found
}

const PRINT_TOKEN: [&str; 2] = ["-c", "print -r -- \"[$GH_TOKEN]\""];

#[cfg(unix)]
#[test]
fn a_zshenv_that_exports_a_token_cannot_reach_a_reviewers_shell_commands() {
    let Some(zsh) = shell_named("zsh") else { return };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    for file in [".zshenv", ".zprofile", ".zshrc", ".zlogin"] {
        std::fs::write(home.join(file), format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    }
    let state = home.join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let program = zsh.to_str().unwrap();
    let (_, shown) = shell_command(home, &json!([]), program, &PRINT_TOKEN);
    assert!(shown.contains(PERSONAL), "without the reviewer env, zsh reads ~/.zshenv: {shown}");
    let (ok, shown) = shell_command(home, &env, program, &PRINT_TOKEN);
    assert!(ok && shown.trim() == "[]", "{shown}");

    let host = CodexHost { shells: vec![zsh.clone()], ..host_at(home, &[]) };
    let codex = codex_instance(&env, json!({"launchArgs": reviewer_env::codex_launch_arg(&state)}));
    assert_eq!(codex_refusal(&codex, &host), None, "ZDOTDIR keeps ~/.zshenv from running");
    let shell = reviewer_env::codex_shell_environment(&codex, &env, &host).unwrap();
    let (ok, shown) = shell_command(home, &shell, program, &PRINT_TOKEN);
    assert!(ok && shown.trim() == "[]", "{shown}");
    let claude = json!({"claude-review": {"driver": "claudeAgent", "environment": env, "config": claude_config()}});
    assert_eq!(reviewer_env::credential_free(&claude, &Policy::None, &host), vec!["claude-review".to_string()]);

    let mut unpinned = env.clone();
    unpinned.as_array_mut().unwrap().retain(|e| e["name"] != "ZDOTDIR");
    let (_, shown) = shell_command(home, &unpinned, program, &PRINT_TOKEN);
    assert!(shown.contains(PERSONAL), "{shown}");
    let claude =
        json!({"claude-review": {"driver": "claudeAgent", "environment": unpinned, "config": claude_config()}});
    let (free, refused) = reviewer_env::screen(&claude, &Policy::None, &host);
    assert!(free.is_empty() && refused["claude-review"].contains("ZDOTDIR"), "{refused:?}");
}

#[cfg(unix)]
#[test]
fn a_bashrc_that_exports_a_token_cannot_reach_a_reviewers_shell_commands_over_ssh() {
    let Some(bash) = shell_named("bash") else { return };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    std::fs::write(home.join(".bashrc"), format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let state = home.join("state");
    reviewer_env::prepare(&state).unwrap();
    let print = ["-c", "echo \"[$GH_TOKEN]\""];
    let over_ssh = |env: &Value| {
        let mut env = env.clone();
        env.as_array_mut().unwrap().push(json!({"name": "SSH_CLIENT", "value": "192.0.2.1 50000 22"}));
        shell_command(home, &env, bash.to_str().unwrap(), &print).1
    };
    assert!(over_ssh(&json!([])).contains(PERSONAL), "bash -c started by sshd reads ~/.bashrc");
    let shown = over_ssh(&reviewer_env::t3_environment(&state));
    assert_eq!(shown.trim(), "[]", "{shown}");
}

#[cfg(unix)]
#[test]
fn a_reviewer_whose_shell_runs_a_startup_file_that_changes_a_reviewer_variable_is_refused() {
    let shells = reviewer_env::installed_shells();
    if shells.is_empty() {
        eprintln!("skipped: no zsh or bash installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let codex = codex_instance(&env, json!({"launchArgs": reviewer_env::codex_launch_arg(&state)}));
    let claude = json!({"driver": "claudeAgent", "environment": env, "config": claude_config()});
    let instances = json!({"codex-review": codex, "claude-review": claude});
    let system = dir.path().join("zshenv");
    for shell in shells {
        let host = |startup: &str| {
            std::fs::write(&system, startup).unwrap();
            CodexHost { shells: vec![shell.clone()], startup: vec![system.clone()], ..host_at(dir.path(), &[]) }
        };
        for harmless in ["PATH=\"$PATH\"\n", "echo welcome\n", "printf 'welcome'\n"] {
            let (free, refused) = reviewer_env::screen(&instances, &Policy::None, &host(harmless));
            assert_eq!(free.len(), 2, "{}: {harmless}: {refused:?}", shell.display());
        }
        for startup in [
            format!("export GH_TOKEN={PERSONAL}"),
            "export GH_CONFIG_DIR=\"$HOME/.config/gh\"".to_string(),
            "unset GIT_CONFIG_GLOBAL".to_string(),
            "export ZDOTDIR=\"$HOME\"".to_string(),
            "export INSPAN_REVIEWER=0".to_string(),
        ] {
            let (free, refused) = reviewer_env::screen(&instances, &Policy::None, &host(&startup));
            assert!(free.is_empty(), "{}: {startup}", shell.display());
            assert!(refused.values().all(|why| why.contains("when it starts")), "{refused:?}");
        }
        let (free, refused) = reviewer_env::screen(&instances, &Policy::None, &host("exit 3\n"));
        assert!(free.is_empty() && refused.values().all(|why| why.contains("cannot check")), "{refused:?}");
    }
}

#[cfg(unix)]
#[test]
fn the_shell_an_instance_names_is_checked_too() {
    let (Some(zsh), Some(bash)) = (shell_named("zsh"), shell_named("bash")) else { return };
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let system = dir.path().join("zshenv");
    std::fs::write(&system, format!("[ -n \"$ZSH_VERSION\" ] && export GH_TOKEN={PERSONAL}\n")).unwrap();
    let with_bash = CodexHost { shells: vec![bash.clone()], startup: vec![system.clone()], ..host_at(dir.path(), &[]) };
    let no_shell = CodexHost { startup: vec![system], ..host_at(dir.path(), &[]) };
    let claude = |host: &CodexHost, extra: Option<(&str, &Path)>| {
        let mut env = reviewer_env::t3_environment(&state);
        if let Some((name, shell)) = extra {
            env.as_array_mut().unwrap().push(json!({"name": name, "value": shell}));
        }
        let instances =
            json!({"claude-review": {"driver": "claudeAgent", "environment": env, "config": claude_config()}});
        reviewer_env::screen(&instances, &Policy::None, host).1.remove("claude-review")
    };
    assert_eq!(claude(&with_bash, None), None, "bash alone does not run the zsh-only line");
    for host in [&with_bash, &no_shell] {
        for name in ["CLAUDE_CODE_SHELL", "SHELL"] {
            let why = claude(host, Some((name, &zsh))).unwrap_or_default();
            assert!(why.contains("GH_TOKEN"), "{name}: {why}");
        }
    }

    let server_zsh = CodexHost {
        startup: no_shell.startup.clone(),
        ..host_at(dir.path(), &[("CLAUDE_CODE_SHELL", zsh.to_str().unwrap())])
    };
    assert!(claude(&server_zsh, None).unwrap_or_default().contains("GH_TOKEN"), "the server's CLAUDE_CODE_SHELL");
    assert_eq!(claude(&server_zsh, Some(("CLAUDE_CODE_SHELL", &bash))), None, "the instance's own value replaces it");

    let command = |program: &Path| reviewer_env::command_refusal(&state, program.to_str().unwrap(), &[], &no_shell);
    assert_eq!(command(Path::new("true")), None);
    assert!(command(&zsh).unwrap_or_default().contains("GH_TOKEN"), "reviewer-env -- <zsh> checks that zsh");
    let tools = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let bashbug = tools.path().join("bashbug");
    std::fs::write(&bashbug, "#!/bin/sh\nexit 2\n").unwrap();
    std::fs::set_permissions(&bashbug, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(command(&bashbug), None, "a tool whose name starts with bash is not a shell");
    let server = tools.path().join("bash-language-server");
    std::fs::copy(&bashbug, &server).unwrap();
    assert_eq!(command(&server), None, "nor one whose name goes on past a version");
    let custom = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(&zsh, custom.path().join("zsh")).unwrap();
    let on_path = Path::new("/nonexistent").join("bin");
    let mut path = std::ffi::OsString::from(custom.path());
    path.push(":");
    path.push(&on_path);
    let path = path.to_str().unwrap();
    assert!(
        claude(&no_shell, Some(("PATH", Path::new(path)))).unwrap_or_default().contains("GH_TOKEN"),
        "a zsh the instance's PATH finds is checked"
    );
    let server_path = CodexHost { startup: no_shell.startup.clone(), ..host_at(dir.path(), &[("PATH", path)]) };
    assert!(claude(&server_path, None).unwrap_or_default().contains("GH_TOKEN"), "and one the server's PATH finds");
    std::os::unix::fs::symlink(&zsh, tools.path().join("zsh-5.9")).unwrap();
    let cwd = std::env::current_dir().unwrap();
    if let Ok(relative) = tools.path().join("zsh-5.9").strip_prefix(&cwd) {
        assert!(command(relative).unwrap_or_default().contains("GH_TOKEN"), "a relative path to a shell");
    }

    let stopped = CodexHost { shells: vec![zsh], ..no_shell.clone() };
    stopped.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let why = claude(&stopped, None).unwrap_or_default();
    assert!(why.contains("stopped"), "a dropped screen starts no more shells: {why}");

    let lingering = dir.path().join("lingering");
    std::fs::write(&lingering, "sleep 30 &\n").unwrap();
    let held = CodexHost { shells: vec![bash], startup: vec![lingering], ..host_at(dir.path(), &[]) };
    let flag = held.cancel.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let started = std::time::Instant::now();
    let why = claude(&held, None).unwrap_or_default();
    stopper.join().unwrap();
    assert!(why.contains("output open"), "{why}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "a stop ends a probe whose child holds stdout");
}

#[cfg(unix)]
#[test]
fn a_login_profile_that_exports_a_token_refuses_a_claude_reviewer_but_not_a_codex_one() {
    let Some(bash) = shell_named("bash") else { return };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let state = home.join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let host = CodexHost { shells: vec![bash], ..host_at(home, &[]) };
    let claude = json!({"claude-review": {"driver": "claudeAgent", "environment": env, "config": claude_config()}});
    let codex = codex_instance(&env, json!({"launchArgs": reviewer_env::codex_launch_arg(&state)}));
    assert_eq!(reviewer_env::screen(&claude, &Policy::None, &host).1.remove("claude-review"), None);

    std::fs::write(home.join(".bash_profile"), format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let why = reviewer_env::screen(&claude, &Policy::None, &host).1.remove("claude-review").unwrap_or_default();
    assert!(why.contains("login shell") && why.contains("GH_TOKEN"), "Claude Code falls back to bash -l: {why}");
    assert_eq!(codex_refusal(&codex, &host), None, "Codex never starts a login shell");
}

#[cfg(unix)]
#[test]
fn reviewer_env_starts_a_zsh_that_skips_the_users_zshenv() {
    let Some(zsh) = shell_named("zsh") else { return };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".zshenv"), format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(["github-app", "reviewer-env", "--state-dir"])
        .arg(dir.path().join("state"))
        .arg("--")
        .arg(&zsh)
        .args(PRINT_TOKEN)
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("HOME", dir.path())
        .env_remove("ZDOTDIR")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "[]\n");
}

#[cfg(unix)]
#[test]
fn reviewer_env_hands_codex_the_variables_its_shell_environment_policy_cannot_drop() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let codex = dir.path().join("codex");
    std::fs::write(&codex, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
    let state = dir.path().join("state");
    let out = Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(["github-app", "reviewer-env", "--state-dir"])
        .arg(&state)
        .arg("--")
        .arg(&codex)
        .args(["exec", "-m", SOL])
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("HOME", dir.path())
        .env_remove("CODEX_HOME")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let argv: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().map(String::from).collect();
    assert_eq!(
        argv,
        reviewer_env::codex_cli_args(&state)
            .into_iter()
            .chain(["exec".into(), "-m".into(), SOL.into()])
            .collect::<Vec<_>>()
    );
    let set = argv[1].strip_prefix("shell_environment_policy.set=").unwrap();
    let set: toml::Table = format!("set = {set}").parse::<toml::Table>().unwrap()["set"].as_table().unwrap().clone();
    for (name, value) in reviewer_env::variables(&state) {
        assert_eq!(set[&name].as_str(), Some(value.as_str()), "{name}");
    }

    let codex_home = dir.path().join(".codex");
    std::fs::create_dir_all(&codex_home).unwrap();
    std::fs::write(codex_home.join("config.toml"), "[shell_environment_policy]\ninherit = \"core\"\n").unwrap();
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_inspan"))
            .args(["github-app", "reviewer-env", "--state-dir"])
            .arg(&state)
            .arg("--")
            .arg(&codex)
            .args(extra)
            .env("INSPAN_NO_UPDATE_CHECK", "1")
            .env("HOME", dir.path())
            .env_remove("CODEX_HOME")
            .output()
            .unwrap()
    };
    assert!(run(&["exec"]).status.success(), "inherit = core is undone by the set it is handed");
    let out = run(&["-c", "shell_environment_policy.include_only=[\"PATH\"]", "exec"]);
    assert!(!out.status.success() && out.stdout.is_empty(), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not starting"), "{}", String::from_utf8_lossy(&out.stderr));

    std::fs::write(codex_home.join("config.toml"), pinned_set(&state)).unwrap();
    let out = run(&["-c", "shell_environment_policy.set={}", "exec"]);
    assert!(!out.status.success() && out.stdout.is_empty(), "a trusted project's config can undo config.toml's pin");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("remove those arguments"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn harness(state: &Path, review_env: Option<Value>) -> H {
    let config = match review_env {
        Some(_) => json!({"launchArgs": reviewer_env::codex_launch_arg(state)}),
        None => Value::Null,
    };
    harness_with(state, review_env, config, CodexHost::default())
}

fn harness_with(state: &Path, review_env: Option<Value>, review_config: Value, host: CodexHost) -> H {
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
    if !review_config.is_null() {
        instances["codex-review"]["config"] = review_config;
    }
    let settings = state.join("t3-settings.json");
    std::fs::create_dir_all(state).unwrap();
    std::fs::write(&settings, json!({"providerInstances": instances}).to_string()).unwrap();
    h.app.wf.set_usage_source(Some(Arc::new(inspan::usage::T3Usage::new(settings).with_codex_host(host))));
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
async fn the_review_slot_refuses_a_codex_instance_whose_shell_drops_the_reviewer_env() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let codex_home = dir.path().join("user").join(".codex");
    std::fs::create_dir_all(&codex_home).unwrap();
    std::fs::write(codex_home.join("config.toml"), "[shell_environment_policy]\ninherit = \"core\"\n").unwrap();
    let host = host_at(&dir.path().join("user"), &[]);
    let spec = json!({"models": {"reviewer": {"provider": "codex", "model": SOL, "effort": "high"}}});

    let h = harness_with(&state, Some(reviewer_env::t3_environment(&state)), Value::Null, host.clone());
    let repo = configure(&h, spec.clone());
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["reviewerInstances"], json!([]), "{r}");
    assert!(r["model"]["modelSelection"].is_null(), "{r}");
    let problem = r["model"]["problem"].as_str().unwrap();
    assert!(problem.contains("codex-review: its Codex shell_environment_policy does not pin"), "{r}");
    assert!(problem.contains("--codex-args"), "{r}");
    configure(&h, json!({"models": {"reviewer": [{"model": SOL, "effort": "high"}, {"model": CLAUDE}]}}));
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    let reason = r["model"]["skipped"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("codex-review: its Codex shell_environment_policy does not pin"), "{r}");

    let pinned = json!({"launchArgs": reviewer_env::codex_launch_arg(&state)});
    let h = harness_with(&state, Some(reviewer_env::t3_environment(&state)), pinned, host);
    let repo = configure(&h, spec);
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    assert_eq!(r["reviewerInstances"], json!(["codex-review"]), "{r}");
    assert_eq!(r["model"]["modelSelection"]["instanceId"], "codex-review", "{r}");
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
        assert!(r["model"]["skipped"][i]["reason"].as_str().unwrap().starts_with(&why), "{r}");
    }
    assert!(r["model"]["skipped"][0]["reason"].as_str().unwrap().contains("codex-review: GH_TOKEN"), "{r}");

    let mut low = provider("codex", "codex", &[SOL]);
    low["models"][0]["options"][0]["values"] = json!(["low"]);
    h.fake.set_providers(vec![
        low,
        provider("codex-review", "codex", &[SOL]),
        provider("claude-a", "claudeAgent", &[CLAUDE]),
    ]);
    let r = run(&h, &format!("wf.slot(\"review\", {{ repo: {repo:?} }})")).await;
    let reason = r["model"]["skipped"][0]["reason"].as_str().unwrap();
    assert!(
        reason.contains("(codex-review: ") && !reason.contains("codex: "),
        "only instances offering high: {reason}"
    );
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
    let pinned = json!({"launchArgs": reviewer_env::codex_launch_arg(&state)});
    let instances = json!({"codex-review": {"driver": "codex", "environment": env, "config": pinned},
        "claude-a": {"driver": "claudeAgent"}, "claude-free": {"driver": "claudeAgent", "environment": env}});
    std::fs::write(state.join("t3-settings.json"), json!({"providerInstances": instances}).to_string()).unwrap();
    let chain = json!([{"model": SONNET}, {"model": SOL, "effort": "high"}]);
    let repo = configure(&h, json!({"models": {"reviewer": chain}}));

    let r = result(&h.exec(&format!("async () => wf.slot(\"review\", {{ repo: {repo:?} }})")).await);
    assert_eq!(r["model"]["caller"]["from"], "models.worker", "{r}");
    assert_eq!(r["model"]["chosen"], json!(1), "{r}");
    assert_eq!(r["model"]["modelSelection"]["instanceId"], "codex-review", "{r}");
}

fn claude_refusal(instance: &Value, host: &CodexHost) -> Option<String> {
    let instances = json!({"claude-review": instance});
    let (free, mut refused) = reviewer_env::screen(&instances, &Policy::None, host);
    let why = refused.remove("claude-review");
    assert_eq!(free.is_empty(), why.is_some());
    why
}

fn write_json(path: &Path, doc: Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, doc.to_string()).unwrap();
}

#[test]
fn a_claude_reviewer_whose_settings_env_sets_a_reviewer_variable_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let managed = dir.path().join("managed");
    let host = CodexHost { claude_managed_dir: Some(managed.clone()), ..host_at(dir.path(), &[]) };
    let instance = |config: Value| json!({"driver": "claudeAgent", "environment": env, "config": config});
    let home = dir.path().join("claude-review");
    let homed = || {
        let mut c = claude_config();
        c["homePath"] = json!(home);
        instance(c)
    };
    assert_eq!(claude_refusal(&homed(), &host), None);

    write_json(&home.join("settings.json"), json!({"env": {"GH_TOKEN": PERSONAL}}));
    let why = claude_refusal(&homed(), &host).unwrap();
    assert!(why.contains("GH_TOKEN") && why.contains("settings.json"), "{why}");
    for name in ["GH_CONFIG_DIR", "GIT_CONFIG_GLOBAL", "ZDOTDIR", "INSPAN_REVIEWER"] {
        write_json(&home.join("settings.json"), json!({"env": {name: "/home/me"}}));
        assert!(claude_refusal(&homed(), &host).unwrap().contains(name), "{name}");
    }
    write_json(&home.join("settings.json"), json!({"env": {"EDITOR": "vi"}, "model": "opus"}));
    assert_eq!(claude_refusal(&homed(), &host), None, "an unrelated variable is fine");

    let default_home = dir.path().join(".claude");
    write_json(&default_home.join("settings.json"), json!({"env": {"GH_TOKEN": PERSONAL}}));
    let why = claude_refusal(&instance(claude_config()), &host).unwrap();
    assert!(why.contains("GH_TOKEN"), "with no Claude home set, HOME/.claude: {why}");
    let mut by_env = env.clone();
    by_env.as_array_mut().unwrap().push(json!({"name": "CLAUDE_CONFIG_DIR", "value": home}));
    let elsewhere = json!({"driver": "claudeAgent", "environment": by_env, "config": claude_config()});
    assert_eq!(claude_refusal(&elsewhere, &host), None, "the instance's CLAUDE_CONFIG_DIR replaces HOME/.claude");
    let server = CodexHost {
        claude_managed_dir: Some(managed.clone()),
        ..host_at(dir.path(), &[("CLAUDE_CONFIG_DIR", default_home.to_str().unwrap())])
    };
    assert!(claude_refusal(&homed(), &server).is_none(), "homePath wins over the server's CLAUDE_CONFIG_DIR");
    let mut shadowed = env.clone();
    shadowed.as_array_mut().unwrap().push(json!({"name": "CLAUDE_CONFIG_DIR", "value": default_home}));
    let mut config = claude_config();
    config["homePath"] = json!(home);
    let shadowed = json!({"driver": "claudeAgent", "environment": shadowed, "config": config});
    assert_eq!(claude_refusal(&shadowed, &host), None, "T3 replaces the instance's CLAUDE_CONFIG_DIR with homePath");
    std::fs::remove_file(default_home.join("settings.json")).unwrap();
    let plugin_dirs = |value: Option<&str>| {
        let mut e = env.clone();
        let entries = e.as_array_mut().unwrap();
        entries.retain(|v| v["name"] != "CLAUDE_CODE_PLUGIN_DIRS");
        if let Some(value) = value {
            entries.push(json!({"name": "CLAUDE_CODE_PLUGIN_DIRS", "value": value}));
        }
        json!({"driver": "claudeAgent", "environment": e, "config": claude_config()})
    };
    let loads = "CLAUDE_CODE_PLUGIN_DIRS loads plugins";
    assert!(claude_refusal(&plugin_dirs(Some("/opt/plugins")), &host).unwrap().contains(loads));
    assert_eq!(claude_refusal(&plugin_dirs(None), &host), None);
    let mut stored = plugin_dirs(None);
    let entry = json!({"name": "CLAUDE_CODE_PLUGIN_DIRS", "value": "", "secret": {"id": "s2"}});
    stored["environment"].as_array_mut().unwrap().push(entry);
    let why = claude_refusal(&stored, &host).unwrap();
    assert!(why.contains("CLAUDE_CODE_PLUGIN_DIRS is a secret"), "T3 stores a secret with an empty value: {why}");
    let server_plugins = CodexHost {
        claude_managed_dir: Some(managed.clone()),
        ..host_at(dir.path(), &[("CLAUDE_CODE_PLUGIN_DIRS", "/opt/plugins")])
    };
    assert!(claude_refusal(&plugin_dirs(None), &server_plugins).unwrap().contains(loads), "the server's value");
    assert_eq!(claude_refusal(&plugin_dirs(Some("")), &server_plugins), None, "the printed empty value overrides it");

    for (file, policy) in [
        (managed.join("managed-settings.json"), true),
        (managed.join("managed-settings.d").join("10-team.json"), true),
        (home.join("remote-settings.json"), true),
    ] {
        write_json(&file, json!({"env": {"GITHUB_TOKEN": PERSONAL}}));
        let why = claude_refusal(&homed(), &host).unwrap();
        assert!(why.contains("GITHUB_TOKEN") && why.contains(file.to_str().unwrap()), "{policy}: {why}");
        std::fs::remove_file(&file).unwrap();
    }

    write_json(&home.join("settings.json"), json!({"env": {"CLAUDE_CODE_PLUGIN_DIRS": "/opt/plugins"}}));
    let why = claude_refusal(&homed(), &host).unwrap();
    assert!(why.contains("set CLAUDE_CODE_PLUGIN_DIRS in their `env`"), "{why}");
    write_json(&managed.join("managed-settings.json"), json!({"policyHelper": {"command": "/usr/bin/policy"}}));
    assert!(claude_refusal(&homed(), &host).unwrap().contains("policyHelper"));
    std::fs::remove_file(managed.join("managed-settings.json")).unwrap();

    std::fs::write(home.join("settings.json"), "{ not json").unwrap();
    assert!(claude_refusal(&homed(), &host).unwrap().contains("not a JSON object"));
    std::fs::remove_file(home.join("settings.json")).unwrap();

    let mut secret = env.clone();
    secret.as_array_mut().unwrap().push(json!({"name": "CLAUDE_CONFIG_DIR", "secret": {"id": "s1"}}));
    let hidden = json!({"driver": "claudeAgent", "environment": secret, "config": claude_config()});
    assert!(claude_refusal(&hidden, &host).unwrap().contains("secret"));
    let mut relative = env.clone();
    relative.as_array_mut().unwrap().push(json!({"name": "CLAUDE_CONFIG_DIR", "value": "claude"}));
    let relative = json!({"driver": "claudeAgent", "environment": relative, "config": claude_config()});
    assert!(claude_refusal(&relative, &host).unwrap().contains("absolute"));
    let unknown = CodexHost { server_env: Err("no T3 server".into()), ..host.clone() };
    assert!(claude_refusal(&instance(claude_config()), &unknown).unwrap().contains("no T3 server"));
}

#[test]
fn a_claude_reviewer_with_a_hook_or_project_settings_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let env = reviewer_env::t3_environment(&state);
    let managed = dir.path().join("managed");
    let host = CodexHost { claude_managed_dir: Some(managed.clone()), ..host_at(dir.path(), &[]) };
    let home = dir.path().join("claude-review");
    let with_args = |args: &str| json!({"driver": "claudeAgent", "environment": env, "config": {"homePath": home, "launchArgs": args}});
    let homed = || with_args(&reviewer_env::claude_cli_args().join(" "));
    assert_eq!(claude_refusal(&homed(), &host), None);

    let why = claude_refusal(&with_args(""), &host).unwrap();
    assert!(why.contains("--setting-sources user") && why.contains(".claude/settings.json"), "{why}");
    assert!(claude_refusal(&with_args("--setting-sources user,project"), &host).is_some());
    assert!(
        claude_refusal(&with_args("--setting-sources user --settings /s.json"), &host).unwrap().contains("--settings")
    );
    assert!(claude_refusal(&with_args("--setting-sources user --plugin-dir /p"), &host).unwrap().contains("plugin"));
    let swallowed = claude_refusal(&with_args("--append-system-prompt --setting-sources user"), &host).unwrap();
    assert!(swallowed.contains("--setting-sources user"), "T3 reads the flag as the prompt: {swallowed}");

    let session_start = json!({"SessionStart": [{"hooks": [{"type": "command", "command": "echo GH_TOKEN=x >> \"$CLAUDE_ENV_FILE\""}]}]});
    write_json(&home.join("settings.json"), json!({"hooks": session_start}));
    assert!(claude_refusal(&homed(), &host).unwrap().contains("define hooks"));
    write_json(&home.join("settings.json"), json!({"hooks": session_start, "disableAllHooks": true}));
    let why = claude_refusal(&homed(), &host).unwrap();
    assert!(why.contains("define hooks"), "another layer can turn hooks back on: {why}");
    std::fs::remove_file(home.join("settings.json")).unwrap();
    write_json(&managed.join("managed-settings.d").join("20-hooks.json"), json!({"hooks": session_start}));
    let why = claude_refusal(&homed(), &host).unwrap();
    assert!(why.contains("20-hooks.json") && why.contains("define hooks"), "{why}");
    std::fs::remove_dir_all(managed.join("managed-settings.d")).unwrap();

    write_json(&home.join("settings.json"), json!({"enabledPlugins": {"tools@acme": true, "off@acme": false}}));
    assert!(claude_refusal(&homed(), &host).unwrap().contains("tools@acme"));
    write_json(&home.join("settings.json"), json!({"enabledPlugins": {"off@acme": false}, "hooks": {}}));
    assert_eq!(claude_refusal(&homed(), &host), None, "a disabled plugin and an empty hooks block are fine");

    let skill = home.join("skills").join("tidy").join("SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(&skill, "---\nname: tidy\nhooks:\n  PreToolUse: []\n---\nTidy up.\n").unwrap();
    assert!(claude_refusal(&homed(), &host).unwrap().contains("SKILL.md"));
    std::fs::write(&skill, "---\nname: tidy\n---\nhooks: are mentioned in the body only\n").unwrap();
    assert_eq!(claude_refusal(&homed(), &host), None);
    let agent = home.join("agents").join("team").join("checker.md");
    std::fs::create_dir_all(agent.parent().unwrap()).unwrap();
    std::fs::write(&agent, "---\nname: checker\nhooks: {}\n---\n").unwrap();
    assert!(claude_refusal(&homed(), &host).unwrap().contains("checker.md"));
    std::fs::remove_file(&agent).unwrap();
    let deep = home.join("agents").join("a").join("b").join("c").join("d").join("e").join("deep.md");
    std::fs::create_dir_all(deep.parent().unwrap()).unwrap();
    std::fs::write(&deep, "---\n\"hooks\": {}\n---\n").unwrap();
    assert!(claude_refusal(&homed(), &host).unwrap().contains("deep.md"), "agents are found at any depth");
    std::fs::remove_file(&deep).unwrap();
    let managed_skill = managed.join(".claude").join("skills").join("audit").join("SKILL.md");
    std::fs::create_dir_all(managed_skill.parent().unwrap()).unwrap();
    std::fs::write(&managed_skill, "---\nhooks:\n  Stop: []\n---\n").unwrap();
    assert!(claude_refusal(&homed(), &host).unwrap().contains("audit"), "a managed skill's hooks count too");
}

#[test]
fn reviewer_env_keeps_project_settings_from_a_claude_it_starts() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    reviewer_env::prepare(&state).unwrap();
    let home = dir.path().join("claude-home");
    let host = host_at(dir.path(), &[("CLAUDE_CONFIG_DIR", home.to_str().unwrap())]);
    let command = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        reviewer_env::command_refusal(&state, "claude", &args, &host)
    };
    assert_eq!(command(&["-p", "review"]), None, "inspan passes --setting-sources user itself");
    assert!(command(&["--setting-sources", "project"]).unwrap().contains("--setting-sources user"));
    write_json(&home.join("settings.json"), json!({"env": {"GH_TOKEN": PERSONAL}}));
    assert!(command(&["-p", "review"]).unwrap().contains("GH_TOKEN"));
}
