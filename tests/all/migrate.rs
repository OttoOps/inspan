use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Home {
        let h = Home { dir: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(h.repo()).unwrap();
        h
    }

    fn base(&self) -> PathBuf {
        if cfg!(target_os = "linux") {
            self.dir.path().join("xdg")
        } else {
            self.dir.path().join("Library").join("Application Support")
        }
    }

    fn service_new(&self) -> PathBuf {
        self.base().join("inspan").join("config.json")
    }

    fn service_legacy(&self) -> PathBuf {
        self.base().join("t3-codemode").join("config.json")
    }

    fn workflow_new(&self) -> PathBuf {
        self.base().join("inspan").join("workflow.json")
    }

    fn workflow_legacy(&self) -> PathBuf {
        self.dir.path().join("xdg").join("t3-workflow").join("config.json")
    }

    fn repo(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn write(path: &Path, v: Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, v.to_string()).unwrap();
    }

    fn read(path: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    fn inspan(&self, args: &[&str]) -> Output {
        self.inspan_with(args, &[])
    }

    fn inspan_with(&self, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_inspan"));
        cmd.args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.dir.path())
            .env("USERPROFILE", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path().join("xdg"))
            .env("XDG_STATE_HOME", self.dir.path().join("state"))
            .env("INSPAN_STATE_DIR", self.dir.path().join("state"))
            .env("T3CODE_HOME", self.dir.path().join("t3"))
            .env("INSPAN_TAILSCALE_BIN", self.dir.path().join("no-tailscale"))
            .env("INSPAN_NO_UPDATE_CHECK", "1")
            .env("INSPAN_PORT", "0")
            .env_remove("INSPAN_CONFIG")
            .env_remove("T3WF_CONFIG")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .env_remove("GEMINI_HOME")
            .env_remove("T3CODE_THREAD_ID");
        cmd.envs(envs.iter().copied()).output().unwrap()
    }

    fn migrate(&self) -> String {
        let repo = self.repo();
        let out = self.inspan(&["migrate", "--repo", repo.to_str().unwrap()]);
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{text}{}", String::from_utf8_lossy(&out.stderr));
        text
    }

    fn doctor_warnings(&self) -> Vec<String> {
        let repo = self.repo();
        let out = self.inspan(&["doctor", "--no-t3", "--json", "--repo", repo.to_str().unwrap()]);
        let v: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
        v["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).map(String::from).collect()
    }

    fn snapshot(&self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        [
            self.service_new(),
            self.service_legacy(),
            self.workflow_new(),
            self.workflow_legacy(),
            self.repo().join(".inspan.json"),
            self.repo().join(".t3-workflow.json"),
        ]
        .into_iter()
        .map(|p| {
            let bytes = std::fs::read(&p).ok();
            (p, bytes)
        })
        .collect()
    }

    fn legacy_install(&self) -> (Value, Value, Value) {
        let service = json!({
            "defaultTimeoutMs": 90000,
            "board": {"settleAfterHours": 48, "instanceId": "claude-2", "ticketModel": "claude-sonnet-5-5", "ticketEffort": "medium"}
        });
        let workflow = json!({"version": 1, "models": {"worker": {"model": "claude-opus-5-5"}}});
        let repo = json!({"models": {"worker": {"model": "claude-haiku-5-5"}}});
        Home::write(&self.service_legacy(), service.clone());
        Home::write(&self.workflow_legacy(), workflow.clone());
        Home::write(&self.repo().join(".t3-workflow.json"), repo.clone());
        (service, workflow, repo)
    }
}

#[test]
fn doctor_names_each_legacy_file_with_the_migrate_command() {
    let h = Home::new();
    h.legacy_install();
    let warnings = h.doctor_warnings();
    let repo_cmd = format!("inspan migrate --repo {}", h.repo().display());
    for (legacy, cmd) in [
        (h.service_legacy(), "`inspan migrate`".to_string()),
        (h.workflow_legacy(), "`inspan migrate`".to_string()),
        (h.repo().join(".t3-workflow.json"), format!("`{repo_cmd}`")),
    ] {
        let w = warnings
            .iter()
            .find(|w| w.contains(&format!("{} has not moved", legacy.display())))
            .unwrap_or_else(|| panic!("no warning for {}: {warnings:?}", legacy.display()));
        assert!(w.ends_with(&cmd), "{w}");
    }
    let board = warnings.iter().find(|w| w.contains("legacy ticket launch")).expect("board key warning");
    assert!(board.contains("`inspan migrate`"), "{board}");
}

#[test]
fn migrate_copies_each_file_moves_the_board_keys_and_runs_once() {
    let h = Home::new();
    let (service, workflow, repo) = h.legacy_install();
    let text = h.migrate();
    assert!(text.contains(&format!("copied {}", h.service_legacy().display())), "{text}");
    assert!(text.contains(&format!("copied {}", h.workflow_legacy().display())), "{text}");
    assert!(
        text.contains("moved board.instanceId, board.ticketModel, board.ticketEffort into models.ticket"),
        "{text}"
    );
    assert!(text.contains("restart the service"), "{text}");

    assert_eq!(Home::read(&h.service_legacy()), service, "the legacy service config is unchanged");
    assert_eq!(Home::read(&h.workflow_legacy()), workflow, "the legacy workflow config is unchanged");
    assert_eq!(Home::read(&h.repo().join(".t3-workflow.json")), repo, "the legacy repo config is unchanged");
    assert_eq!(Home::read(&h.repo().join(".inspan.json")), repo);
    assert_eq!(
        Home::read(&h.service_new()),
        json!({"defaultTimeoutMs": 90000, "board": {"settleAfterHours": 48}}),
        "the board ticket keys leave config.json"
    );
    let wf = Home::read(&h.workflow_new());
    assert_eq!(wf["models"]["worker"], workflow["models"]["worker"]);
    assert_eq!(
        wf["models"]["ticket"],
        json!({"provider": "claude-2", "model": "claude-sonnet-5-5", "effort": "medium"})
    );

    let warnings = h.doctor_warnings();
    assert!(
        !warnings.iter().any(|w| w.contains("has not moved") || w.contains("legacy ticket launch")),
        "{warnings:?}"
    );

    let before = h.snapshot();
    let again = h.migrate();
    assert_eq!(h.snapshot(), before, "a second migrate changes nothing:\n{again}");
    assert!(!again.contains("copied") && !again.contains("restart"), "{again}");
}

#[test]
fn doctor_warns_when_a_legacy_file_sits_beside_its_new_file() {
    let h = Home::new();
    h.legacy_install();
    h.migrate();
    let warnings = h.doctor_warnings();
    for (legacy, new) in [
        (h.service_legacy(), h.service_new()),
        (h.workflow_legacy(), h.workflow_new()),
        (h.repo().join(".t3-workflow.json"), h.repo().join(".inspan.json")),
    ] {
        let expect = format!("{} sits beside {}", legacy.display(), new.display());
        let w = warnings.iter().find(|w| w.contains(&expect)).unwrap_or_else(|| panic!("{expect}: {warnings:?}"));
        assert!(w.contains("no longer apply"), "{w}");
    }
}

#[test]
fn an_existing_new_file_is_never_overwritten_and_an_existing_ticket_slot_wins() {
    let h = Home::new();
    h.legacy_install();
    Home::write(&h.workflow_new(), json!({"models": {"ticket": {"model": "claude-opus-5-5"}}}));
    Home::write(&h.service_new(), json!({"board": {"ticketModel": "claude-haiku-5-5", "pool": null}}));
    let text = h.migrate();
    assert!(text.contains("already sets models.ticket, which wins"), "{text}");
    assert_eq!(Home::read(&h.workflow_new()), json!({"models": {"ticket": {"model": "claude-opus-5-5"}}}));
    assert_eq!(Home::read(&h.service_new()), json!({}), "board.ticketModel and the null pool leave config.json");
}

#[test]
fn an_invalid_legacy_file_is_not_copied_and_keeps_the_board_keys() {
    let h = Home::new();
    h.legacy_install();
    Home::write(&h.workflow_legacy(), json!({"models": {"ticket": {"bogus": 1}}}));
    let repo = h.repo();
    let out = h.inspan(&["migrate", "--repo", repo.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("is invalid, so it was not copied"), "{text}");
    assert!(text.contains("stay in"), "{text}");
    assert!(!h.workflow_new().exists(), "a broken copy would win over the legacy file");
    assert_eq!(Home::read(&h.service_new())["board"]["ticketModel"], "claude-sonnet-5-5");
}

#[test]
fn a_pool_moves_alone() {
    let h = Home::new();
    Home::write(
        &h.service_legacy(),
        json!({"board": {"pool": "opus", "ticketModel": "claude-opus-5-5"}, "pools": {"opus": {"driver": "claudeAgent", "model": "claude-opus-5-5", "members": [{"instanceId": "claude-a"}]}}}),
    );
    h.migrate();
    assert_eq!(Home::read(&h.workflow_new()), json!({"version": 1, "models": {"ticket": {"pool": "opus"}}}));
    assert!(Home::read(&h.service_new()).get("board").is_none());
}

#[cfg(unix)]
#[test]
fn copies_keep_the_legacy_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let h = Home::new();
    h.legacy_install();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let set = |p: &Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    set(&h.service_legacy(), 0o600);
    set(h.service_legacy().parent().unwrap(), 0o700);
    set(&h.workflow_legacy(), 0o640);
    set(&h.repo().join(".t3-workflow.json"), 0o664);
    h.migrate();
    assert_eq!(mode(&h.service_new()), 0o600);
    assert_eq!(mode(h.service_new().parent().unwrap()), 0o700);
    assert_eq!(mode(&h.workflow_new()), 0o640);
    assert_eq!(mode(&h.repo().join(".inspan.json")), 0o664);
}

#[test]
fn outside_a_repository_migrate_leaves_repo_files_alone() {
    let h = Home::new();
    Home::write(&h.repo().join(".t3-workflow.json"), json!({}));
    let out = h.inspan(&["migrate"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("not in a repository"), "{text}");
    assert!(!h.repo().join(".inspan.json").exists());
}

#[test]
fn a_t3cm_config_in_the_legacy_folder_keeps_its_board_keys() {
    let h = Home::new();
    let service = json!({"board": {"ticketModel": "claude-sonnet-5-5"}});
    Home::write(&h.service_legacy(), service.clone());
    let out = h.inspan_with(&["migrate"], &[("INSPAN_CONFIG", h.service_legacy().to_str().unwrap())]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(Home::read(&h.service_legacy()), service);
    assert!(!h.workflow_new().exists());
}

#[test]
fn board_keys_move_out_of_a_inspan_config_on_a_fresh_install() {
    let h = Home::new();
    let custom = h.dir.path().join("custom.json");
    Home::write(&custom, json!({"board": {"ticketModel": "claude-sonnet-5-5"}}));
    let out = h.inspan_with(&["migrate"], &[("INSPAN_CONFIG", custom.to_str().unwrap())]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(Home::read(&custom), json!({}));
    assert_eq!(Home::read(&h.workflow_new())["models"]["ticket"], json!({"model": "claude-sonnet-5-5"}));
}

#[test]
fn the_repo_command_quotes_a_path_with_spaces() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("my repo");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".t3-workflow.json"), "{}").unwrap();
    let folders = inspan::slots::Folders::under(dir.path(), None);
    let pairs = inspan::migrate::paths(&folders, Some(&root)).pairs;
    let f = inspan::migrate::doctor(&pairs);
    let w = f.warnings.iter().find(|w| w.contains(".t3-workflow.json has not moved")).unwrap();
    assert!(w.ends_with(&format!("`inspan migrate --repo '{}'`", root.display())), "{w}");
}

#[test]
fn doctor_names_each_allowlist_entry_and_hook_that_still_says_inspan() {
    let h = Home::new();
    let home = h.dir.path();
    Home::write(
        &home.join(".claude").join("settings.json"),
        json!({
            "permissions": {"allow": ["mcp__t3cm__execute", "mcp__inspan__search"]},
            "hooks": {"PreToolUse": [{"matcher": "mcp__t3cm__execute", "hooks": []}]}
        }),
    );
    Home::write(
        &h.repo().join(".claude").join("settings.local.json"),
        json!({"permissions": {"ask": ["mcp__t3cm__search"]}}),
    );
    Home::write(
        &home.join(".codex").join("hooks.json"),
        json!({"hooks": {"PreToolUse": [{"matcher": "mcp__t3cm__.*"}]}}),
    );
    Home::write(
        &home.join("t3/userdata/providers/antigravity/abcd/config/settings.json"),
        json!({"tools": {"allowed": ["mcp__t3cm__execute"]}}),
    );
    let repo = h.repo();
    let out = h.inspan(&["doctor", "--no-t3", "--json", "--repo", repo.to_str().unwrap()]);
    let v: Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    let named: Vec<&str> = v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| p.starts_with("harness: "))
        .collect();
    assert_eq!(named.len(), 5, "{named:#?}");
    for want in [
        "permission entry permissions.allow.0 still names mcp__t3cm__: change `mcp__t3cm__execute` to `mcp__inspan__execute`",
        "hook hooks.PreToolUse.0.matcher",
        "permission entry permissions.ask.0",
        "hooks.json hook hooks.PreToolUse.0.matcher still names mcp__t3cm__: change `mcp__t3cm__.*` to `mcp__inspan__.*`",
        "permission entry tools.allowed.0",
    ] {
        assert!(named.iter().any(|p| p.contains(want)), "{want}: {named:#?}");
    }
    assert!(!out.status.success());
}
