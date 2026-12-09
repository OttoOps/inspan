use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use inspan::reviewer_env::{self, CodexHost, Policy};
use serde_json::{Value, json};

const PERSONAL: &str = "ghp_PersonalTokenThatMustNotShow";

fn git_bash() -> Option<PathBuf> {
    let found = reviewer_env::installed_shells()
        .into_iter()
        .find(|p| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case("bash.exe")));
    if found.is_none() {
        assert!(std::env::var_os("INSPAN_REQUIRE_GIT_BASH").is_none(), "no Git Bash installed");
        eprintln!("skipped: no Git Bash installed");
    }
    found
}

fn host_at(home: &Path, extra: &[(&str, &str)]) -> CodexHost {
    let mut env: std::collections::BTreeMap<String, String> =
        extra.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    env.insert("HOME".into(), home.to_string_lossy().into_owned());
    env.insert("USERPROFILE".into(), home.to_string_lossy().into_owned());
    CodexHost { system_dir: None, server_env: Ok(env), ..CodexHost::default() }
}

fn prepared(dir: &Path) -> PathBuf {
    let state = dir.join("state");
    reviewer_env::prepare(&state).unwrap();
    state
}

fn claude_config() -> Value {
    json!({"launchArgs": reviewer_env::claude_cli_args().join(" ")})
}

fn claude_refusal(state: &Path, host: &CodexHost, extra: &[(&str, &Path)]) -> Option<String> {
    let mut env = reviewer_env::t3_environment(state);
    for (name, value) in extra {
        env.as_array_mut().unwrap().push(json!({"name": name, "value": value}));
    }
    let instances = json!({"claude-review": {"driver": "claudeAgent", "environment": env, "config": claude_config()}});
    reviewer_env::screen(&instances, &Policy::None, host).1.remove("claude-review")
}

fn git_bash_command(bash: &Path, home: &Path, env: &Value, extra: &[(&str, &Path)]) -> String {
    let mut cmd = Command::new(bash);
    for k in ["GH_TOKEN", "GITHUB_TOKEN", "BASH_ENV", "ENV", "SSH_CLIENT", "SHLVL"] {
        cmd.env_remove(k);
    }
    cmd.env("HOME", home).envs(extra.iter().copied());
    for e in env.as_array().unwrap() {
        cmd.env(e["name"].as_str().unwrap(), e["value"].as_str().unwrap());
    }
    let out = cmd.args(["-c", "echo \"[$GH_TOKEN]\""]).current_dir(home).stdin(Stdio::null()).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
#[cfg_attr(not(windows), ignore = "Git Bash and cmd.exe are the shells reviewers reach on Windows")]
fn a_git_bash_startup_file_that_exports_a_token_cannot_reach_a_windows_reviewers_commands() {
    let Some(bash) = git_bash() else { return };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let bash_env = home.join("bash_env");
    std::fs::write(&bash_env, format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    std::fs::write(home.join(".bashrc"), format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let env = reviewer_env::t3_environment(&prepared(home));
    let shown = git_bash_command(&bash, home, &json!([]), &[("BASH_ENV", &bash_env)]);
    assert!(shown.contains(PERSONAL), "without the reviewer env, Git Bash runs BASH_ENV: {shown}");
    let shown = git_bash_command(&bash, home, &env, &[("BASH_ENV", &bash_env)]);
    assert_eq!(shown.trim(), "[]", "{shown}");
    let shown = git_bash_command(&bash, home, &env, &[("SSH_CLIENT", Path::new("192.0.2.1 50000 22"))]);
    assert_eq!(shown.trim(), "[]", "{shown}");
}

#[test]
#[cfg_attr(not(windows), ignore = "Git Bash and cmd.exe are the shells reviewers reach on Windows")]
fn a_windows_reviewer_whose_git_bash_runs_a_startup_file_that_exports_a_token_is_refused() {
    let Some(bash) = git_bash() else { return };
    let dir = tempfile::tempdir().unwrap();
    let state = prepared(dir.path());
    let system = dir.path().join("profile");
    let host = |startup: &str| {
        std::fs::write(&system, startup).unwrap();
        CodexHost { shells: vec![bash.clone()], startup: vec![system.clone()], ..host_at(dir.path(), &[]) }
    };
    for harmless in ["PATH=\"$PATH\"\n", "echo welcome\n", "printf 'welcome'\n"] {
        assert_eq!(claude_refusal(&state, &host(harmless), &[]), None, "{harmless}");
    }
    let mut lower = reviewer_env::t3_environment(&state);
    for e in lower.as_array_mut().unwrap() {
        e["name"] = json!(e["name"].as_str().unwrap().to_ascii_lowercase());
    }
    let instances =
        json!({"claude-review": {"driver": "claudeAgent", "environment": lower, "config": claude_config()}});
    let refused = reviewer_env::screen(&instances, &Policy::None, &host("echo welcome\n")).1;
    assert_eq!(refused.get("claude-review"), None, "T3 hands Windows names on in upper case");
    for startup in [
        format!("export GH_TOKEN={PERSONAL}"),
        "export GH_CONFIG_DIR=\"$HOME/.config/gh\"".to_string(),
        "unset GIT_CONFIG_GLOBAL".to_string(),
        "export INSPAN_REVIEWER=0".to_string(),
    ] {
        let why = claude_refusal(&state, &host(&startup), &[]).unwrap_or_default();
        assert!(why.contains("when it starts"), "{startup}: {why}");
    }
    let why = claude_refusal(&state, &host("exit 3\n"), &[]).unwrap_or_default();
    assert!(why.contains("cannot check"), "{why}");

    let clean = CodexHost { shells: vec![bash.clone()], ..host_at(dir.path(), &[]) };
    std::fs::write(dir.path().join(".bash_profile"), format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let why = claude_refusal(&state, &clean, &[]).unwrap_or_default();
    assert!(why.contains("login shell") && why.contains("GH_TOKEN"), "~/.bash_profile, for the -l fallback: {why}");
    std::fs::write(dir.path().join(".bash_profile"), "export SSH_ASKPASS=/usr/bin/true\n").unwrap();
    let why = claude_refusal(&state, &clean, &[]).unwrap_or_default();
    assert!(why.contains("SSH_ASKPASS"), "only Git's own git-askpass.exe passes: {why}");
    std::fs::remove_file(dir.path().join(".bash_profile")).unwrap();

    std::fs::write(&system, format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let no_shell = CodexHost { startup: vec![system.clone()], ..host_at(dir.path(), &[]) };
    let git = bash.parent().unwrap().parent().unwrap();
    let usr_bash = git.join("usr").join("bin").join("bash.exe");
    let why = claude_refusal(&state, &no_shell, &[("CLAUDE_CODE_GIT_BASH_PATH", &usr_bash)]).unwrap_or_default();
    assert!(why.contains("GH_TOKEN"), "the Git Bash an instance names is checked: {why}");
    let why = claude_refusal(&state, &no_shell, &[("claude_code_git_bash_path", &usr_bash)]).unwrap_or_default();
    assert!(why.contains("GH_TOKEN"), "whatever the case of its name: {why}");
    let why = claude_refusal(&state, &no_shell, &[("PATH", &git.join("cmd"))]).unwrap_or_default();
    assert!(why.contains("GH_TOKEN"), "the Git Bash beside the git on the instance's PATH is checked: {why}");
    let server = host_at(dir.path(), &[("CLAUDE_CODE_GIT_BASH_PATH", usr_bash.to_str().unwrap())]);
    let server = CodexHost { startup: vec![system.clone()], ..server };
    let why = claude_refusal(&state, &server, &[]).unwrap_or_default();
    assert!(why.contains("GH_TOKEN"), "the server's CLAUDE_CODE_GIT_BASH_PATH: {why}");

    let unreadable = CodexHost { server_env: Err("unreadable".into()), ..CodexHost::default() };
    let home = dir.path().to_path_buf();
    let set: [(&str, &Path); 3] =
        [("CLAUDE_CODE_GIT_BASH_PATH", &usr_bash), ("CLAUDE_CODE_SHELL", Path::new("")), ("HOME", &home)];
    assert_eq!(claude_refusal(&state, &unreadable, &set), None);
    for (left_out, _) in set {
        let rest: Vec<(&str, &Path)> = set.iter().copied().filter(|(n, _)| *n != left_out).collect();
        let why = claude_refusal(&state, &unreadable, &rest).unwrap_or_default();
        assert!(
            why.contains(&format!("set {left_out} in")),
            "the server may set {left_out}, which inspan cannot see: {why}"
        );
    }
    let why = claude_refusal(&state, &unreadable, &[set[0], ("CLAUDE_CODE_SHELL", Path::new("python.exe")), set[2]]);
    assert!(why.unwrap_or_default().contains("CLAUDE_CODE_SHELL"), "a shell inspan cannot probe");
    let why = claude_refusal(&state, &unreadable, &[set[0], set[1], ("HOME", Path::new("home"))]);
    assert!(why.unwrap_or_default().contains("HOME"), "a home folder that is not absolute");
    std::fs::write(home.join(".bash_profile"), format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let why = claude_refusal(&state, &unreadable, &[set[0], set[1], ("HOME", &home)]).unwrap_or_default();
    assert!(
        why.contains("login shell") && why.contains("GH_TOKEN"),
        "the login probe reads the instance's HOME: {why}"
    );
    std::fs::remove_file(home.join(".bash_profile")).unwrap();
}

#[test]
#[cfg_attr(not(windows), ignore = "Git Bash and cmd.exe are the shells reviewers reach on Windows")]
fn a_windows_reviewer_whose_cmd_autorun_sets_a_token_is_refused() {
    let Some(cmd) = reviewer_env::installed_cmd() else {
        assert!(std::env::var_os("INSPAN_REQUIRE_GIT_BASH").is_none(), "no cmd.exe");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let state = prepared(dir.path());
    let autorun = dir.path().join("autorun.cmd");
    let host = |startup: &str| {
        std::fs::write(&autorun, startup).unwrap();
        CodexHost { cmd: Some(cmd.clone()), startup: vec![autorun.clone()], ..host_at(dir.path(), &[]) }
    };
    for harmless in ["@echo welcome\r\n", "@set INSPAN_UNRELATED=1\r\n"] {
        assert_eq!(claude_refusal(&state, &host(harmless), &[]), None, "{harmless}");
    }
    for startup in [format!("@set GH_TOKEN={PERSONAL}\r\n"), "@set GIT_CONFIG_GLOBAL=\r\n".to_string()] {
        let why = claude_refusal(&state, &host(&startup), &[]).unwrap_or_default();
        assert!(why.contains("AutoRun"), "{startup}: {why}");
    }
}

#[test]
#[cfg_attr(not(windows), ignore = "Git Bash and cmd.exe are the shells reviewers reach on Windows")]
fn reviewer_env_starts_a_git_bash_that_skips_bash_env() {
    let Some(bash) = git_bash() else { return };
    let dir = tempfile::tempdir().unwrap();
    let bash_env = dir.path().join("bash_env");
    std::fs::write(&bash_env, format!("export GH_TOKEN={PERSONAL}\n")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(["github-app", "reviewer-env", "--state-dir"])
        .arg(dir.path().join("state"))
        .arg("--")
        .arg(&bash)
        .args(["-c", "echo \"[$GH_TOKEN]\""])
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("HOME", dir.path())
        .env("BASH_ENV", &bash_env)
        .env_remove("GH_TOKEN")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "[]");
}
