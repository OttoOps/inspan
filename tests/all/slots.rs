use std::path::{Path, PathBuf};

use crate::common::{self, H, ok_json};
use inspan::app::{ExecuteRequest, ToolOutput};
use inspan::fake::{project, provider, thread};
use inspan::slots::Folders;
use inspan::wf_slots::Reported;
use serde_json::{Value, json};

const ME: &str = "mcp:slot-user";

struct S {
    h: H,
    home: PathBuf,
    repo: PathBuf,
}

fn own(dir: &Path) -> Reported {
    Reported { own: Some(dir.to_string_lossy().into_owned()), ..Reported::default() }
}

fn skill(base: &Path, name: &str, inline: bool) -> PathBuf {
    let d = base.join(name);
    std::fs::create_dir_all(&d).unwrap();
    let extra = if inline { "disable-model-invocation: true\n" } else { "" };
    let p = d.join("SKILL.md");
    std::fs::write(&p, format!("---\nname: {name}\ndescription: test\n{extra}---\n\nBody.\n")).unwrap();
    p
}

impl S {
    fn new(instance: &str) -> S {
        S::on(instance, inspan::config::Config::default())
    }

    fn on(instance: &str, config: inspan::config::Config) -> S {
        let h = H::build(Vec::new(), config);
        let home = h.dir.path().join("home");
        let repo = h.dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        h.app.wf.set_slot_folders(Folders::under(&home, None));
        h.fake.set_providers(vec![
            provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
            provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
            provider("codex", "codex", &["gpt-6.2-sol"]),
        ]);
        h.fake.set_projects(vec![project("proj:widgets", &repo.to_string_lossy())]);
        let s = S { h, home, repo };
        s.thread(ME, instance);
        s
    }

    fn thread(&self, id: &str, instance: &str) {
        let mut th = thread(id, "running", common::T0);
        th["providerInstanceId"] = json!(instance);
        th["projectId"] = json!("proj:widgets");
        self.h.fake.put(th);
    }

    fn config(&self, cfg: Value) {
        let p = self.home.join(".config/t3-workflow/config.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, cfg.to_string()).unwrap();
    }

    async fn run(&self, caller: Option<&str>, code: &str, reported: Reported) -> ToolOutput {
        self.h
            .app
            .execute(ExecuteRequest {
                code: code.into(),
                session: None,
                timeout_ms: None,
                caller: caller.map(String::from),
                caller_from_arg: false,
                reported,
            })
            .await
    }

    async fn call(&self, code: &str, reported: Reported) -> Value {
        ok_json(&self.run(Some(ME), code, reported).await)["result"].clone()
    }
}

#[tokio::test]
async fn a_reported_config_folder_resolves_that_agents_skills_and_is_recorded() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    let path = skill(&mine.join("skills"), "unslop", true);
    skill(&s.home.join(".claude").join("skills"), "other-only", false);
    s.config(json!({"passes": ["unslop"]}));
    let v = s.call("async () => wf.slot(\"passes\")", own(&mine)).await;
    let first = &v["skills"][0];
    assert_eq!((first["status"].as_str(), first["path"].as_str()), (Some("ok"), path.to_str()));
    assert_eq!(first["how"], format!("inline: read {} and apply it", path.display()));
    assert_eq!(v["warnings"], json!([]));
    let rec = s.h.app.store.instance_folder("claude-2").unwrap().unwrap();
    assert_eq!((rec.driver.as_str(), PathBuf::from(&rec.folder)), ("claudeAgent", mine.clone()));

    let other = s.call("async () => wf.slots({ instance: \"claudeAgent\" })", own(&mine)).await;
    assert_eq!(other["context"]["folderFrom"], "default", "a report belongs to the caller's own instance");
    assert!(s.h.app.store.instance_folder("claudeAgent").unwrap().is_none());

    let later = s.call("async () => wf.slots()", Reported::default()).await;
    assert_eq!(later["passes"]["skills"][0]["path"].as_str(), path.to_str(), "falls back to the recorded folder");
    assert_eq!(later["context"]["folderFrom"], "recorded");
    let warning = later["warnings"][0].as_str().unwrap();
    assert!(warning.contains("recorded for this instance") && warning.contains("inspan skills update"), "{warning}");
}

#[tokio::test]
async fn an_empty_header_means_the_default_folder_and_no_header_warns() {
    let s = S::new("claudeAgent");
    let path = skill(&s.home.join(".claude").join("skills"), "pr", false);
    s.config(json!({"passes": ["pr"]}));
    let reported = Reported { own: Some(String::new()), ..Reported::default() };
    let v = s.call("async () => wf.slots()", reported).await;
    assert_eq!(v["passes"]["skills"][0]["path"].as_str(), path.to_str());
    assert_eq!((v["context"]["folderFrom"].as_str(), v["warnings"].clone()), (Some("reported"), json!([])));

    s.thread("mcp:fresh", "claude-3");
    let out = s.run(Some("mcp:fresh"), "async () => wf.slots()", Reported::default()).await;
    let v = ok_json(&out)["result"].clone();
    assert_eq!(v["context"]["folderFrom"], "default");
    assert!(v["warnings"][0].as_str().unwrap().contains("the default folder"), "{}", v["warnings"]);
}

#[tokio::test]
async fn an_antigravity_thread_reads_every_skill_on_disk_inline() {
    let s = S::new("antigravity");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        provider("antigravity", "antigravity", &["gemini-4-neon"]),
    ]);
    let review = skill(&s.home.join(".gemini/config/skills"), "sol-loop", false);
    let pass = skill(&s.home.join(".agents/skills"), "pr", false);
    s.config(json!({"review": "sol-loop", "passes": ["pr"]}));
    let v = s.call("async () => wf.slots()", Reported::default()).await;
    assert_eq!(v["context"]["driver"], "antigravity");
    assert_eq!(
        (v["review"]["skill"]["invoke"].as_str(), v["review"]["skill"]["path"].as_str()),
        (Some("inline"), review.to_str())
    );
    assert_eq!(v["passes"]["skills"][0]["invoke"], "inline");
    let one = s.call(r#"async () => wf.slot("passes")"#, Reported::default()).await;
    assert_eq!(one["skills"][0]["how"], format!("inline: read {} and apply it", pass.display()));

    s.thread("mcp:claude-user", "claudeAgent");
    let out = s.run(Some("mcp:claude-user"), "async () => wf.slots()", own(&s.home.join(".claude"))).await;
    let v = &ok_json(&out)["result"];
    assert_eq!(v["passes"]["skills"][0]["invoke"], "skill");
    assert_eq!(v["review"]["skill"]["invoke"], "inline", "the Skill tool cannot load from Antigravity's folder");
}

#[tokio::test]
async fn a_reported_gemini_home_resolves_that_profiles_skills() {
    let s = S::new("antigravity");
    s.h.fake.set_providers(vec![provider("antigravity", "antigravity", &["gemini-4-neon"])]);
    let profile = s.home.join("profile");
    let mine = skill(&profile.join("config/skills"), "profile-only", false);
    s.config(json!({"review": "profile-only"}));
    let v = s.call("async () => wf.slots()", Reported::default()).await;
    assert_eq!(v["review"]["skill"]["status"], "missing");
    let reported = Reported { gemini: Some(profile.to_string_lossy().into_owned()), ..Reported::default() };
    let v = s.call("async () => wf.slots()", reported).await;
    assert_eq!(v["review"]["skill"]["path"].as_str(), mine.to_str());
    assert_eq!(v["context"]["geminiHome"], profile.to_string_lossy().as_ref());
    let empty = Reported { gemini: Some(String::new()), ..Reported::default() };
    let v = s.call("async () => wf.slots()", empty).await;
    assert_eq!(v["context"]["geminiHome"], s.home.join(".gemini").to_string_lossy().as_ref());
}

#[tokio::test]
async fn inspan_exec_reports_both_folders_and_a_codex_instance_uses_its_own() {
    let s = S::new("codex");
    let codex = s.home.join("custom-codex");
    let claude = s.home.join("custom-claude");
    let c = skill(&codex.join("skills"), "from-codex", false);
    let k = skill(&claude.join("skills"), "from-claude", false);
    s.config(json!({"passes": ["from-codex", "from-claude"]}));
    let reported = Reported {
        own: None,
        claude: Some(claude.to_string_lossy().into_owned()),
        codex: Some(codex.to_string_lossy().into_owned()),
        gemini: None,
    };
    let v = s.call("async () => wf.slots()", reported).await;
    let paths: Vec<&str> =
        v["passes"]["skills"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, vec![c.to_str().unwrap(), k.to_str().unwrap()]);
    assert_eq!(v["context"]["driver"], "codex");
    let rec = s.h.app.store.instance_folder("codex").unwrap().unwrap();
    assert_eq!((rec.driver.as_str(), PathBuf::from(rec.folder)), ("codex", codex));

    let v = s.call("async () => wf.slots()", own(&s.home.join("header-codex"))).await;
    assert_eq!(v["context"]["codexHome"], s.home.join("header-codex").to_string_lossy().as_ref());
}

fn install_plugin(claude: &Path, plugin: &str, skill_name: &str) {
    let root = claude.join("plugins/cache/acme").join(plugin).join("1.0.0");
    skill(&root.join("skills"), skill_name, false);
    let path = claude.join("plugins/installed_plugins.json");
    let mut data: Value = std::fs::read(&path)
        .ok()
        .and_then(|r| serde_json::from_slice(&r).ok())
        .unwrap_or(json!({"version": 2, "plugins": {}}));
    data["plugins"][format!("{plugin}@acme")] = json!([{"scope": "user", "installPath": root.to_string_lossy()}]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data.to_string()).unwrap();
}

#[tokio::test]
async fn disabled_plugins_do_not_resolve() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    install_plugin(&claude, "on", "voice");
    install_plugin(&claude, "off", "review-it");
    install_plugin(&claude, "unlisted", "extra");
    std::fs::write(
        claude.join("settings.json"),
        json!({"enabledPlugins": {"on@acme": true, "off@acme": false}}).to_string(),
    )
    .unwrap();
    s.config(json!({"passes": ["on:voice", "off:review-it", "unlisted:extra"]}));
    let v = s.call("async () => wf.slot(\"passes\")", own(&claude)).await;
    let status: Vec<&str> = v["skills"].as_array().unwrap().iter().map(|e| e["status"].as_str().unwrap()).collect();
    assert_eq!(status, vec!["ok", "missing", "missing"]);
    assert!(v["line"].as_str().unwrap().contains("SKIP off:review-it: no longer resolves"), "{}", v["line"]);

    std::fs::create_dir_all(s.repo.join(".claude")).unwrap();
    std::fs::write(
        s.repo.join(".claude/settings.local.json"),
        json!({"enabledPlugins": {"off@acme": true}}).to_string(),
    )
    .unwrap();
    let v = s.call("async () => wf.slot(\"passes\")", own(&claude)).await;
    assert_eq!(v["skills"][1]["status"], "ok", "the project's local settings turn it back on");
}

#[tokio::test]
async fn the_store_is_reused_until_an_input_changes() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    s.config(json!({"passes": ["pr"]}));
    let review = |v: &Value| v["passes"]["skills"][0]["status"].as_str().unwrap().to_string();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(review(&v), "missing");

    let key = "project:proj:widgets|claudeAgent";
    let (fp, mut data) = s.h.app.store.slot_resolution(key).unwrap().expect("stored");
    data["passes"]["skills"][0]["status"] = json!("from-the-store");
    s.h.app.store.slot_resolution_set(key, &fp, &data, common::T0).unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(review(&v), "from-the-store", "an unchanged fingerprint reuses the stored resolution");

    skill(&claude.join("skills"), "pr", false);
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(review(&v), "ok", "a skill installed mid-ticket shows up on the next lookup");

    let md = claude.join("skills/pr/SKILL.md");
    let padded = |head: &str| format!("{head}{}", "x".repeat(120 - head.len()));
    std::fs::write(&md, padded("---\nname: pr\ndescription: test\n---\n\n")).unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(v["passes"]["skills"][0]["invoke"], "skill");
    let mtime = std::fs::metadata(&md).unwrap().modified().unwrap();
    std::fs::write(&md, padded("---\nname: pr\ndisable-model-invocation: true\n---\n\n")).unwrap();
    std::fs::File::options().write(true).open(&md).unwrap().set_modified(mtime).unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(v["passes"]["skills"][0]["invoke"], "inline", "a same-size SKILL.md edit that keeps the mtime rebuilds");

    s.config(json!({"passes": ["pr", "unslop"]}));
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(v["passes"]["skills"].as_array().unwrap().len(), 2, "a config change rebuilds");

    let cfg = s.home.join(".config/t3-workflow/config.json");
    let mtime = std::fs::metadata(&cfg).unwrap().modified().unwrap();
    s.config(json!({"passes": ["pr", "unslap"]}));
    std::fs::File::options().write(true).open(&cfg).unwrap().set_modified(mtime).unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(v["passes"]["skills"][1]["ref"], "unslap", "a same-size rewrite that keeps the mtime rebuilds");

    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Passes: none\n").unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!((v["passes"]["source"].as_str(), v["passes"]["skills"].clone()), (Some("AGENTS.md"), json!([])));

    install_plugin(&claude, "cbrip", "sol-loop");
    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Review: cbrip:sol-loop\n").unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(v["review"]["skill"]["status"], "ok");
    std::fs::write(claude.join("settings.json"), json!({"enabledPlugins": {"cbrip@acme": false}}).to_string()).unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(v["review"]["skill"]["status"], "missing", "an enabledPlugins change rebuilds");
}

#[tokio::test]
async fn each_slot_comes_back_with_how_to_run_it() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    skill(&mine.join("skills"), "sol-loop", false);
    skill(&mine.join("skills"), "deploy", false);
    s.config(json!({"review": "sol-loop", "delivery": {"mode": "tag-deploy", "skill": "deploy"},
                    "models": {"ticket": {"model": "claude-opus-5-5", "effort": "high"}, "worker": {"pool": "opus"}}}));
    let mut codex = provider("codex", "codex", &["gpt-6.2-sol"]);
    codex["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["low", "high"]}]);
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        codex.clone(),
    ]);
    let r = s.call("async () => wf.slot(\"review\")", own(&mine)).await;
    assert_eq!((r["source"].as_str(), r["skill"]["how"].as_str()), (Some("user"), Some("Skill tool")));
    assert_eq!(r["line"], "review: sol-loop (Skill tool) [user]");
    let d = s.call("async () => wf.slot(\"delivery\")", own(&mine)).await;
    assert_eq!((d["mode"].as_str(), d["skill"]["name"].as_str()), (Some("tag-deploy"), Some("deploy")));
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(
        m["ticket"]["modelSelection"],
        json!({"instanceId": "claude-2", "model": "claude-opus-5-5", "options": [{"id": "effort", "value": "high"}]})
    );
    assert_eq!(m["worker"]["modelSelection"]["pool"], "opus");
    s.config(json!({"models": {"ticket": {"provider": "codex", "model": "gpt-6.2-sol", "effort": "high"},
                               "worker": {"provider": "claudeAgent", "model": "claude-opus-5-5"}}}));
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(
        m["ticket"]["modelSelection"],
        json!({"instanceId": "codex", "model": "gpt-6.2-sol", "options": [{"id": "reasoningEffort", "value": "high"}]})
    );
    assert_eq!(
        m["worker"]["modelSelection"]["instanceId"], "claudeAgent",
        "a provider matching an instance id selects that named instance, not a sibling"
    );
    s.h.fake.set_providers(vec![
        provider("claude-1", "claudeAgent", &["claude-opus-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        codex,
    ]);
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(
        m["worker"]["modelSelection"]["instanceId"], "claude-2",
        "a driver name picks the caller's instance when it offers the model"
    );
    let mut medium = provider("claude-2", "claudeAgent", &["claude-opus-5-5"]);
    medium["models"][0]["options"] = json!([{"id": "effort", "values": ["medium"]}]);
    s.h.fake.set_providers(vec![medium, provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"])]);
    s.config(json!({"models": {"ticket": {"model": "claude-opus-5-5", "effort": "high"}}}));
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(m["ticket"]["modelSelection"]["instanceId"], "claudeAgent", "an instance that offers the effort wins");
    assert!(m["ticket"].get("problem").is_none(), "{}", m["ticket"]);
    let out = s.run(Some(ME), "async () => wf.slot(\"reviewer\")", own(&mine)).await;
    assert!(out.is_error && out.text.contains("no slot \"reviewer\""), "{}", out.text);
}

#[tokio::test]
async fn renewal_matches_the_failure_text_in_code() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    skill(&claude.join("skills"), "aws-sso-login", false);
    s.config(json!({"credentials": [
        {"match": "(?<=token )expired", "skill": "gone-login"},
        {"match": "ExpiredToken|SSO session", "skill": "aws-sso-login"}]}));
    let hit = s
        .call("async () => wf.renewal({ output: \"An error occurred (ExpiredToken) when calling\" })", own(&claude))
        .await;
    assert_eq!(
        (hit["match"].as_str(), hit["skill"]["name"].as_str()),
        (Some("ExpiredToken|SSO session"), Some("aws-sso-login"))
    );
    assert_eq!((hit["skipped"].as_bool(), hit["how"].as_str()), (Some(false), Some("Skill tool")));

    let none = s.call("async () => wf.renewal({ output: \"connection refused\" })", own(&claude)).await;
    assert!(none.is_null(), "{none}");

    let skipped = s.call("async () => wf.renewal({ output: \"the token expired\" })", own(&claude)).await;
    assert_eq!((skipped["skipped"].as_bool(), skipped["skill"]["status"].as_str()), (Some(true), Some("missing")));
    assert!(skipped["reason"].as_str().unwrap().contains("gone-login"));
}

#[tokio::test]
async fn repo_overrides_the_project_and_finds_its_git_root() {
    let s = S::new("claudeAgent");
    let other = s.h.dir.path().join("worktree");
    std::fs::create_dir_all(other.join("sub")).unwrap();
    let git = inspan::platform::git().arg("init").arg("-q").arg(&other).status();
    if !git.is_ok_and(|g| g.success()) {
        return;
    }
    std::fs::write(other.join("AGENTS.md"), "## Agent workflow\n\n- Delivery: tag-deploy\n").unwrap();
    let code = format!("async () => wf.slot(\"delivery\", {{ repo: {} }})", json!(other.join("sub")));
    let d = s.call(&code, own(&s.home.join(".claude"))).await;
    assert_eq!((d["mode"].as_str(), d["source"].as_str()), (Some("tag-deploy"), Some("AGENTS.md")));
    assert_eq!(d["problem"], "tag-deploy names no deploy skill");
}

#[test]
fn an_inherited_git_dir_leaves_the_callers_repo_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let decoy = dir.path().join("decoy");
    if !inspan::platform::git().args(["init", "-q"]).arg(&decoy).status().is_ok_and(|g| g.success()) {
        return;
    }
    let config = decoy.join(".git").join("config");
    let before = std::fs::read(&config).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "slots::repo_overrides_the_project_and_finds_its_git_root", "--test-threads=1"])
        .env("GIT_DIR", decoy.join(".git"))
        .env("GIT_WORK_TREE", &decoy)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(&config).unwrap(), before);
}

#[tokio::test]
async fn without_a_caller_the_repo_is_required() {
    let s = S::new("claudeAgent");
    let out = s.run(None, "async () => wf.slots()", Reported::default()).await;
    assert!(out.is_error && out.text.contains("pass { repo }"), "{}", out.text);
    let code = format!("async () => (await wf.slots({{ repo: {} }})).repo", json!(s.repo));
    let v = ok_json(&s.run(None, &code, Reported::default()).await)["result"].clone();
    assert_eq!(v.as_str(), s.repo.to_str());
}

async fn serve(s: &S) -> (u16, tokio::sync::oneshot::Sender<()>) {
    let (listener, addr) = inspan::server::bind(0).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = s.h.app.clone();
    tokio::spawn(async move {
        inspan::server::serve(app, listener, async move {
            let _ = rx.await;
        })
        .await
        .unwrap();
    });
    (addr.port(), tx)
}

fn inspan(home: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_inspan"));
    cmd.env("HOME", home)
        .env("USERPROFILE", home)
        .env("INSPAN_CONFIG", home.join("none.json"))
        .env("INSPAN_TAILSCALE_BIN", home.join("no-tailscale"))
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("INSPAN_STATE_DIR", home.join("state"))
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_STATE_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME")
        .env_remove("GEMINI_HOME")
        .env_remove("ANTIGRAVITY_AGENT")
        .env_remove("T3WF_CONFIG")
        .env_remove("T3CODE_THREAD_ID");
    cmd
}

#[test]
fn the_cli_in_an_antigravity_shell_reads_skills_inline() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let path = skill(&home.path().join(".gemini/config/skills"), "sol-loop", false);
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(&cfg, json!({"review": "sol-loop"}).to_string()).unwrap();
    let out = inspan(home.path())
        .args(["slots", "--no-t3", "--repo"])
        .arg(&repo)
        .env("ANTIGRAVITY_AGENT", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains(&format!("review: sol-loop (inline: read {} and apply it) [user]", path.display())),
        "{text}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_http_header_and_inspan_exec_report_the_config_folder() {
    let s = S::new("claude-2");
    let (port, _stop) = serve(&s).await;
    let mine = s.home.join(".claude-2");
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                      "params": {"name": "execute", "arguments": {"code": "async () => (await wf.slots()).context"}}});
    let r: Value = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .header("X-T3-Thread", ME)
        .header("X-T3-Config-Dir", mine.to_string_lossy().as_ref())
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ctx: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(ctx["result"]["claudeDir"], mine.to_string_lossy().as_ref());
    assert_eq!(ctx["result"]["folderFrom"], "reported");

    let home = s.home.clone();
    let codex = s.home.join("cx");
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home)
            .args(["exec", "-", "--port", &port.to_string()])
            .env("T3CODE_THREAD_ID", ME)
            .env("CLAUDE_CONFIG_DIR", home.join("from-exé"))
            .env("CODEX_HOME", &codex)
            .env("GEMINI_HOME", home.join("profile"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(b"async () => (await wf.slots()).context")?;
                c.wait_with_output()
            })
            .unwrap()
    })
    .await
    .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["result"]["claudeDir"], s.home.join("from-exé").to_string_lossy().as_ref());
    assert_eq!(v["result"]["codexHome"], s.home.join("cx").to_string_lossy().as_ref());
    assert_eq!(v["result"]["geminiHome"], s.home.join("profile").to_string_lossy().as_ref());

    s.thread("mcp:other", "claude-3");
    let home = s.home.clone();
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home)
            .args(["exec", "-", "--port", &port.to_string(), "--thread", "mcp:other"])
            .env("T3CODE_THREAD_ID", ME)
            .env("CLAUDE_CONFIG_DIR", home.join("not-yours"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(b"async () => (await wf.slots()).context")?;
                c.wait_with_output()
            })
            .unwrap()
    })
    .await
    .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["result"]["folderFrom"], "default", "a shell reports its folder only for its own thread");
    assert!(s.h.app.store.instance_folder("claude-3").unwrap().is_none());
}

#[test]
fn the_cli_resolves_offline_and_doctor_names_a_removed_skill() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let path = skill(&home.path().join(".agents/skills"), "sol-loop", false);
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(&cfg, json!({"review": "sol-loop", "passes": ["gone"]}).to_string()).unwrap();

    let out = inspan(home.path()).args(["slots", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("review: sol-loop (Skill tool) [user]"), "{text}");
    assert!(text.contains("passes: SKIP gone: no longer resolves [user]"), "{text}");

    let out =
        inspan(home.path()).args(["doctor", "--resolve", "sol-loop", "--json", "--repo"]).arg(&repo).output().unwrap();
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["resolved"]["path"].as_str(), path.to_str());
    assert_eq!(v["candidates"][0]["where"], "~/.agents/skills");
    let out = inspan(home.path()).args(["doctor", "--resolve", "nothing-here", "--repo"]).arg(&repo).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing-here: not installed"));

    let out = inspan(home.path()).args(["doctor", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("PROBLEM: passes[0]: skill gone no longer resolves"), "{text}");
    assert!(text.contains("doctor: "), "{text}");

    std::fs::write(&cfg, json!({"credentials": [{"match": "(", "skill": "x"}]}).to_string()).unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(problems.iter().any(|p| p.contains("credentials[0].match: not a regular expression")), "{problems:?}");
    assert!(!home.path().join("state").exists(), "offline doctor must not create a missing state directory");
}

#[tokio::test]
async fn model_checks_search_catalog_validate_codex_effort_and_default_effort() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    // Unfiltered capabilities omit catalog-only model (short_list = 1); search returns it.
    s.h.fake.set_providers(vec![provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-catalog-only"])]);
    s.h.fake.set_short_list(1);
    s.config(json!({"models": {"worker": {"model": "claude-catalog-only", "effort": "high"}}}));
    let m = s.call("async () => wf.slot(\"models\")", own(&claude)).await;
    assert!(m["worker"].get("problem").is_none(), "{}", m["worker"]);
    assert_eq!(m["worker"]["modelSelection"]["model"], "claude-catalog-only");

    // Codex reasoningEffort is validated consistently: high passes, turbo fails.
    let mut codex = provider("codex", "codex", &["gpt-6.2-sol"]);
    codex["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["low", "high"]}]);
    s.h.fake.set_providers(vec![provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]), codex]);
    s.h.fake.set_short_list(0);
    s.config(json!({"models": {
        "ticket": {"provider": "codex", "model": "gpt-6.2-sol", "effort": "high"},
        "worker": {"provider": "codex", "model": "gpt-6.2-sol", "effort": "turbo"}
    }}));
    let m = s.call("async () => wf.slot(\"models\")", own(&claude)).await;
    assert!(m["ticket"].get("problem").is_none(), "{}", m["ticket"]);
    assert!(
        m["worker"]["problem"].as_str().is_some_and(|p| p.contains("effort turbo is not offered")),
        "{}",
        m["worker"]
    );

    // Default model does not advertise high effort when Claude only offers low.
    let mut low_only = provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]);
    low_only["models"][0]["options"] = json!([{"id": "effort", "values": ["low"]}]);
    s.h.fake.set_providers(vec![low_only]);
    s.config(json!({}));
    let m = s.call("async () => wf.slot(\"models\")", own(&claude)).await;
    assert!(m["worker"]["spec"].is_null(), "{}", m["worker"]);
    assert!(
        m["worker"]["problem"].as_str().is_some_and(|p| p.contains("effort high is not offered")),
        "{}",
        m["worker"]
    );

    // Default model also requires high effort to be explicitly offered, not omitted from options metadata.
    let mut no_options = provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]);
    no_options["models"][0]["options"] = json!([]);
    s.h.fake.set_providers(vec![no_options]);
    let m = s.call("async () => wf.slot(\"models\")", own(&claude)).await;
    assert!(m["worker"]["spec"].is_null(), "{}", m["worker"]);
    assert!(
        m["worker"]["problem"].as_str().is_some_and(|p| p.contains("effort high is not offered")),
        "{}",
        m["worker"]
    );

    // Specific model with an effort also fails when the model exposes options: [].
    s.config(json!({"models": {"worker": {"provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"}}}));
    let m = s.call("async () => wf.slot(\"models\")", own(&claude)).await;
    assert!(
        m["worker"]["problem"]
            .as_str()
            .is_some_and(|p| p.contains("effort high is not offered") && p.contains("no effort options")),
        "{}",
        m["worker"]
    );
}

#[tokio::test]
async fn unreadable_agents_md_and_malformed_plugin_records_are_handled_safely() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    // A directory at AGENTS.md is unreadable as a file and must report a problem.
    std::fs::create_dir(s.repo.join("AGENTS.md")).unwrap();
    let v = s.call("async () => wf.slots()", own(&claude)).await;
    assert!(
        v["problems"].as_array().unwrap().iter().any(|p| p.as_str().is_some_and(|s| s.contains("AGENTS.md"))),
        "{}",
        v["problems"]
    );
    std::fs::remove_dir(s.repo.join("AGENTS.md")).unwrap();

    // A null record or malformed projectPath in installed_plugins.json must be skipped
    // without dropping projectPath scoping or turning malformed project records into global ones.
    let other_repo = s.h.dir.path().join("other-repo");
    std::fs::create_dir_all(&other_repo).unwrap();
    let scoped_root = claude.join("plugins/cache/acme/scoped/1.0.0");
    skill(&scoped_root.join("skills"), "secret-skill", false);
    let false_path_root = claude.join("plugins/cache/acme/badproj/1.0.0");
    skill(&false_path_root.join("skills"), "leaked-skill", false);
    let user_root = claude.join("plugins/cache/acme/userok/1.0.0");
    skill(&user_root.join("skills"), "allowed-skill", false);
    let path = claude.join("plugins/installed_plugins.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        json!({
            "version": 2,
            "plugins": {
                "broken@acme": [null],
                "scoped@acme": [{"scope": "project", "projectPath": other_repo.to_string_lossy(), "installPath": scoped_root.to_string_lossy()}],
                "badproj@acme": [{"scope": "project", "projectPath": false, "installPath": false_path_root.to_string_lossy()}],
                "userok@acme": [{"scope": "user", "installPath": user_root.to_string_lossy()}]
            }
        })
        .to_string(),
    )
    .unwrap();
    s.config(json!({"passes": ["scoped:secret-skill", "badproj:leaked-skill", "userok:allowed-skill"]}));
    let v = s.call("async () => wf.slot(\"passes\")", own(&claude)).await;
    assert_eq!(
        v["skills"][0]["status"], "missing",
        "project-scoped plugin for another repo must not leak via cache fallback"
    );
    assert_eq!(
        v["skills"][1]["status"], "missing",
        "project-scoped plugin with projectPath: false must not be treated as unscoped"
    );
    assert_eq!(v["skills"][2]["status"], "ok", "valid user-scoped plugin without projectPath still resolves");
}

#[tokio::test]
async fn real_shaped_config_with_deploying_repo_overrides_resolves_for_default_and_custom_instances() {
    const DEPLOYING_BLOCK: &str = "# Repo\n\n## Agent workflow\n\n\
        - Tracker: github-issues (see Backlog)\n\
        - Delivery: tag-deploy (see Deploying)\n\
        - Deploy skill: `deploy` (`content/v*` when only `training/` changed, else `deploy/v*`)\n\
        - Merge method: rebase\n\
        - PR format: the `pr` skill\n\
        - Checks: `npm test` (runs `tsc` first) and `npm run build`\n\
        - In-progress label: none\n\
        - Identity: the user's own; no bot\n";

    for (instance, custom_folder) in [("claudeAgent", false), ("claude-2", true)] {
        let s = S::new(instance);
        let claude = if custom_folder { s.home.join(".claude-2") } else { s.home.join(".claude") };
        let cbrip = claude.join("plugins/cache/acme/cbrip/1.40.0");
        let sol_path = skill(&cbrip.join("skills"), "sol-loop", false);
        let aws_path = skill(&cbrip.join("skills"), "aws-sso-login", false);
        let deploy_path = skill(&cbrip.join("skills"), "deploy", false);
        let voice = claude.join("plugins/cache/acme/paul-otto/1.2.0");
        let voice_path = skill(&voice.join("skills"), "paul-voice", false);
        let installed = claude.join("plugins/installed_plugins.json");
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        std::fs::write(
            &installed,
            json!({
                "version": 2,
                "plugins": {
                    "cbrip@acme": [{"scope": "user", "installPath": cbrip.to_string_lossy()}],
                    "paul-otto@acme": [{"scope": "user", "installPath": voice.to_string_lossy()}]
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            claude.join("settings.json"),
            json!({"enabledPlugins": {"cbrip@acme": true, "paul-otto@acme": true}}).to_string(),
        )
        .unwrap();
        let agents = s.home.join(".agents/skills");
        let pr_path = skill(&agents, "pr", false);
        let unslop_path = skill(&agents, "unslop", true);
        s.config(json!({
            "version": 1,
            "writtenBy": "0.6.0",
            "steps": ["slot:review", "slot:passes", "slot:credentials", "slot:delivery", "slot:models", "rule:filed-issues"],
            "review": "cbrip:sol-loop",
            "passes": ["pr", "paul-otto:paul-voice", "unslop"],
            "credentials": [{"match": "ExpiredToken|Token has expired|SSO session|aws sso login", "skill": "cbrip:aws-sso-login"}],
            "delivery": {"mode": "merge"},
            "models": {
                "ticket": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "high"},
                "worker": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "high"}
            }
        }));
        let reported =
            if custom_folder { own(&claude) } else { Reported { own: Some(String::new()), ..Reported::default() } };

        let plain = s.call("async () => wf.slots()", reported.clone()).await;
        assert_eq!(plain["problems"], json!([]));
        assert_eq!(plain["warnings"], json!([]));
        assert_eq!(plain["review"]["source"], "user");
        assert_eq!(plain["review"]["skill"]["path"].as_str(), sol_path.to_str());
        assert_eq!(plain["review"]["skill"]["invoke"], "skill");
        let passes = plain["passes"]["skills"].as_array().unwrap();
        assert_eq!(passes.len(), 3);
        assert_eq!((passes[0]["path"].as_str(), passes[0]["invoke"].as_str()), (pr_path.to_str(), Some("skill")));
        assert_eq!((passes[1]["path"].as_str(), passes[1]["invoke"].as_str()), (voice_path.to_str(), Some("skill")));
        assert_eq!((passes[2]["path"].as_str(), passes[2]["invoke"].as_str()), (unslop_path.to_str(), Some("inline")));
        assert_eq!(plain["credentials"]["renewals"][0]["skill"]["path"].as_str(), aws_path.to_str());
        assert_eq!(plain["delivery"]["mode"], "merge");
        assert_eq!(plain["delivery"]["source"], "user");
        assert_eq!(plain["models"]["ticket"]["spec"]["provider"], "claude-2");
        assert_eq!(plain["models"]["worker"]["spec"]["model"], "claude-opus-5-5");

        std::fs::write(s.repo.join("AGENTS.md"), DEPLOYING_BLOCK).unwrap();
        let deploying = s.call("async () => wf.slots()", reported).await;
        assert_eq!(deploying["problems"], json!([]));
        assert_eq!(deploying["warnings"], json!([]));
        assert_eq!(deploying["delivery"]["mode"], "tag-deploy");
        assert_eq!(deploying["delivery"]["source"], "AGENTS.md");
        assert_eq!(deploying["delivery"]["skill"]["path"].as_str(), deploy_path.to_str());
        assert_eq!(deploying["delivery"]["skill"]["invoke"], "skill");
        assert_eq!(deploying["review"]["skill"]["path"].as_str(), sol_path.to_str());
    }
}

#[tokio::test]
async fn legacy_delivery_configs_normalize_with_full_parity_to_steps() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    let deploy_path = skill(&claude.join("skills"), "deploy", false);
    let ship_path = skill(&claude.join("skills"), "ship", true);

    let canonical_merge = json!({
        "steps": [{"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"}],
        "closeAfter": "ticket",
    });
    let canonical_tag_deploy = |skill_name: &str, path: &Path, invoke: &str| {
        let how = if invoke == "inline" {
            format!("inline: read {} and apply it", path.display())
        } else {
            "Skill tool".into()
        };
        json!({
            "steps": [
                {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
                {
                    "id": "deploy",
                    "kind": "skill",
                    "skill": {
                        "ref": skill_name,
                        "name": skill_name,
                        "path": path.to_string_lossy(),
                        "where": "~/.claude/skills",
                        "invoke": invoke,
                        "status": "ok",
                        "how": how,
                    },
                    "gate": "chain",
                    "scope": "pr",
                    "watch": true,
                }
            ],
            "closeAfter": "ticket",
        })
    };

    let shape = |d: &Value| json!({"steps": d["steps"], "closeAfter": d["closeAfter"]});

    // 1. Default (no config)
    let d = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d["source"], "default");
    assert_eq!(shape(&d), canonical_merge);

    // 2. User config {"mode": "merge"}
    s.config(json!({"delivery": {"mode": "merge"}}));
    let d = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d["source"], "user");
    assert_eq!(shape(&d), canonical_merge);

    // 3. AGENTS.md `- Delivery: merge`
    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Delivery: merge\n").unwrap();
    let d = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d["source"], "AGENTS.md");
    assert_eq!(shape(&d), canonical_merge);

    // 4. Explicit equivalent steps in .t3-workflow.json
    std::fs::write(
        s.repo.join(".t3-workflow.json"),
        json!({"delivery": {"steps": [{"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"}]}})
            .to_string(),
    )
    .unwrap();
    let d_explicit = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d_explicit["source"], ".t3-workflow.json");
    assert_eq!(shape(&d_explicit), canonical_merge);
    std::fs::remove_file(s.repo.join(".t3-workflow.json")).unwrap();
    std::fs::remove_file(s.repo.join("AGENTS.md")).unwrap();

    // 5. User config {"mode": "tag-deploy", "skill": "deploy"}
    let want_deploy = canonical_tag_deploy("deploy", &deploy_path, "skill");
    s.config(json!({"delivery": {"mode": "tag-deploy", "skill": "deploy"}}));
    let d_user = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d_user["source"], "user");
    assert_eq!(shape(&d_user), want_deploy);

    // 6. AGENTS.md Delivery: tag-deploy + Deploy skill: deploy
    s.config(json!({}));
    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Delivery: tag-deploy\n- Deploy skill: `deploy`\n")
        .unwrap();
    let d_agents = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d_agents["source"], "AGENTS.md");
    assert_eq!(shape(&d_agents), want_deploy);

    // 7. Explicit equivalent steps in .t3-workflow.json matches legacy tag-deploy byte-for-byte
    std::fs::write(
        s.repo.join(".t3-workflow.json"),
        json!({
            "delivery": {
                "steps": [
                    {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
                    {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "pr", "watch": true}
                ]
            }
        })
        .to_string(),
    )
    .unwrap();
    let d_steps = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d_steps["source"], ".t3-workflow.json");
    assert_eq!(shape(&d_steps), want_deploy);
    assert_eq!(d_steps["mode"], "tag-deploy");
    std::fs::remove_file(s.repo.join(".t3-workflow.json")).unwrap();

    // 8. Partial AGENTS.md `- Deploy skill: ship` overrides user's tag-deploy skill
    s.config(json!({"delivery": {"mode": "tag-deploy", "skill": "deploy"}}));
    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Deploy skill: `ship`\n").unwrap();
    let d_override = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d_override["source"], "AGENTS.md");
    assert_eq!(shape(&d_override), canonical_tag_deploy("ship", &ship_path, "inline"));

    // 9. AGENTS.md `- Delivery: merge` overrides user's tag-deploy cleanly without leaking deploy skill
    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Delivery: merge\n").unwrap();
    let d_merge_override = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d_merge_override["source"], "AGENTS.md");
    assert_eq!(shape(&d_merge_override), canonical_merge);
    assert_eq!(d_merge_override["mode"], "merge");
    assert!(d_merge_override.get("skill").is_none());
}

#[tokio::test]
async fn an_invalid_agents_md_delivery_mode_keeps_the_user_pipeline() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    skill(&claude.join("skills"), "deploy", false);
    s.config(json!({
        "delivery": {
            "steps": [
                {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
                {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "pr", "watch": true}
            ]
        }
    }));
    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Delivery: tag-deply\n").unwrap();

    let d = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d["source"], "user");
    let ids: Vec<&str> = d["steps"].as_array().unwrap().iter().map(|st| st["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["merge", "deploy"]);

    let v = s.call("async () => wf.slots()", own(&claude)).await;
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(problems.iter().any(|p| p.contains("delivery.mode") && p.contains("tag-deply")), "{problems:?}");
}

#[tokio::test]
async fn lms_three_stage_config_resolves_filters_paths_and_respects_layer_precedence() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    let deploy_path = skill(&claude.join("skills"), "deploy", false);
    let publish_path = skill(&claude.join("skills"), "lms-publish", true);
    skill(&claude.join("skills"), "sol-loop", false);
    skill(&claude.join("skills"), "pr", false);

    // Layer 2 (user)
    s.config(json!({
        "review": "sol-loop",
        "passes": ["pr"],
        "delivery": {"mode": "merge"}
    }));
    // Layer 3 (AGENTS.md)
    std::fs::write(
        s.repo.join("AGENTS.md"),
        "## Agent workflow\n\n- Review: none\n- Delivery: tag-deploy\n- Deploy skill: `deploy`\n",
    )
    .unwrap();
    // Layer 4 (.t3-workflow.json): overrides delivery only; review stays from AGENTS.md, passes from user
    let lms_cfg = json!({
        "version": 1,
        "delivery": {
            "steps": [
                {"id": "merge",   "kind": "builtin", "gate": "always", "scope": "pr"},
                {"id": "deploy",  "skill": "deploy", "gate": "chain",  "scope": "ticket", "watch": true},
                {"id": "publish", "skill": "lms-publish", "gate": "always", "scope": "post-handoff", "paths": ["training/**"]}
            ],
            "closeAfter": "ticket"
        }
    });
    let repo_cfg_path = s.repo.join(".t3-workflow.json");
    std::fs::write(&repo_cfg_path, lms_cfg.to_string()).unwrap();

    // Slot-by-slot precedence across all 4 layers
    let all = s.call("async () => wf.slots()", own(&claude)).await;
    assert_eq!(all["problems"], json!([]));
    assert_eq!(all["warnings"], json!([]));
    assert_eq!(all["repoConfig"].as_str(), repo_cfg_path.to_str());
    assert_eq!(all["passes"]["source"], "user");
    assert_eq!(all["review"]["source"], "AGENTS.md");
    assert!(all["review"]["skill"].is_null());
    assert_eq!(all["delivery"]["source"], ".t3-workflow.json");
    assert_eq!(all["delivery"]["closeAfter"], "ticket");
    assert!(all["delivery"].get("mode").is_none());

    // Unfiltered wf.slot("delivery"): all 3 steps present with `how`
    let d_all = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    let steps = d_all["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert_eq!(
        (steps[0]["id"].as_str(), steps[0]["kind"].as_str(), steps[0]["gate"].as_str(), steps[0]["scope"].as_str()),
        (Some("merge"), Some("builtin"), Some("always"), Some("pr"))
    );
    assert_eq!(
        (
            steps[1]["id"].as_str(),
            steps[1]["kind"].as_str(),
            steps[1]["gate"].as_str(),
            steps[1]["scope"].as_str(),
            steps[1]["watch"].as_bool()
        ),
        (Some("deploy"), Some("skill"), Some("chain"), Some("ticket"), Some(true))
    );
    assert_eq!(steps[1]["skill"]["path"].as_str(), deploy_path.to_str());
    assert_eq!(steps[1]["skill"]["how"], "Skill tool");
    assert_eq!(
        (steps[2]["id"].as_str(), steps[2]["kind"].as_str(), steps[2]["gate"].as_str(), steps[2]["scope"].as_str()),
        (Some("publish"), Some("skill"), Some("always"), Some("post-handoff"))
    );
    assert_eq!(steps[2]["skill"]["path"].as_str(), publish_path.to_str());
    assert_eq!(steps[2]["skill"]["how"], format!("inline: read {} and apply it", publish_path.display()));
    assert_eq!(steps[2]["paths"], json!(["training/**"]));
    assert!(d_all.get("skipped").is_none());

    // Filtered with non-training files: publish is skipped deterministically
    let d_code =
        s.call("async () => wf.slot(\"delivery\", { files: [\"src/app.ts\", \"package.json\"] })", own(&claude)).await;
    let code_ids: Vec<&str> = d_code["steps"].as_array().unwrap().iter().map(|st| st["id"].as_str().unwrap()).collect();
    assert_eq!(code_ids, vec!["merge", "deploy"]);
    assert_eq!(
        d_code["skipped"],
        json!([{"id": "publish", "reason": "no files matched paths", "paths": ["training/**"]}])
    );
    assert!(d_code["line"].as_str().unwrap().contains("skipped: publish"), "{}", d_code["line"]);

    // Filtered with training files: all 3 steps match, skipped is empty
    let d_training =
        s.call("async () => wf.slot(\"delivery\", { files: [\"training/course-1/lesson.md\"] })", own(&claude)).await;
    let training_ids: Vec<&str> =
        d_training["steps"].as_array().unwrap().iter().map(|st| st["id"].as_str().unwrap()).collect();
    assert_eq!(training_ids, vec!["merge", "deploy", "publish"]);
    assert_eq!(d_training["skipped"], json!([]));

    // Filtered with empty files array: publish skipped
    let d_empty = s.call("async () => wf.slot(\"delivery\", { files: [] })", own(&claude)).await;
    assert_eq!(d_empty["steps"].as_array().unwrap().len(), 2);
    assert_eq!(d_empty["skipped"][0]["id"], "publish");

    // Passing `files` to a slot that neither filters nor routes errors cleanly
    let bad = s.run(Some(ME), "async () => wf.slot(\"credentials\", { files: [\"a.rs\"] })", own(&claude)).await;
    assert!(bad.is_error && bad.text.contains("files is only supported for the delivery"), "{}", bad.text);

    // Modifying .t3-workflow.json (same size & mtime) invalidates cache
    let mtime = std::fs::metadata(&repo_cfg_path).unwrap().modified().unwrap();
    let updated = json!({
        "version": 1,
        "delivery": {
            "steps": [
                {"id": "merge",   "kind": "builtin", "gate": "always", "scope": "pr"},
                {"id": "deploy",  "skill": "deploy", "gate": "chain",  "scope": "ticket", "watch": true},
                {"id": "publish", "skill": "lms-publish", "gate": "always", "scope": "post-handoff", "paths": ["courses/**"]}
            ],
            "closeAfter": "ticket"
        }
    });
    std::fs::write(&repo_cfg_path, updated.to_string()).unwrap();
    std::fs::File::options().write(true).open(&repo_cfg_path).unwrap().set_modified(mtime).unwrap();
    let d_updated = s.call("async () => wf.slot(\"delivery\", { files: [\"courses/intro.md\"] })", own(&claude)).await;
    assert_eq!(d_updated["steps"].as_array().unwrap().len(), 3);
    assert_eq!(d_updated["steps"][2]["paths"], json!(["courses/**"]));

    // Manual step resolves with prompt and closeAfter: "all"
    std::fs::write(
        &repo_cfg_path,
        json!({
            "delivery": {
                "steps": [
                    {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
                    {"id": "announce", "kind": "manual", "prompt": "Post notes in #releases", "gate": "always", "scope": "post-handoff"}
                ],
                "closeAfter": "all"
            }
        })
        .to_string(),
    )
    .unwrap();
    let d_manual = s.call("async () => wf.slot(\"delivery\")", own(&claude)).await;
    assert_eq!(d_manual["closeAfter"], "all");
    assert_eq!(d_manual["steps"][1]["kind"], "manual");
    assert_eq!(d_manual["steps"][1]["prompt"], "Post notes in #releases");
    assert!(d_manual["line"].as_str().unwrap().contains("announce (manual)"), "{}", d_manual["line"]);
    assert!(d_manual["line"].as_str().unwrap().contains("closeAfter all"), "{}", d_manual["line"]);
}

#[test]
fn doctor_validates_repo_workflow_json_and_surfaces_skipped_or_bad_delivery_steps() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    skill(&home.path().join(".claude/skills"), "deploy", false);
    skill(&home.path().join(".claude/skills"), "lms-publish", false);

    let lms_cfg = json!({
        "version": 1,
        "delivery": {
            "steps": [
                {"id": "merge",   "kind": "builtin", "gate": "always", "scope": "pr"},
                {"id": "deploy",  "skill": "deploy", "gate": "chain",  "scope": "ticket", "watch": true},
                {"id": "publish", "skill": "lms-publish", "gate": "always", "scope": "post-handoff", "paths": ["training/**"]}
            ],
            "closeAfter": "ticket"
        }
    });
    std::fs::write(repo.join(".t3-workflow.json"), lms_cfg.to_string()).unwrap();

    // Valid lms config: no delivery or config problems
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!problems.iter().any(|p| p.contains("delivery") || p.contains(".t3-workflow.json")), "{problems:?}");
    assert_eq!(v["settings"]["delivery"]["source"], ".t3-workflow.json");
    assert_eq!(v["settings"]["delivery"]["steps"].as_array().unwrap().len(), 3);

    // Missing skill in a delivery step: doctor reports PROBLEM and surfaces SKIP in summary line
    std::fs::remove_dir_all(home.path().join(".claude/skills/lms-publish")).unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("SKIP lms-publish: no longer resolves"), "{text}");
    assert!(text.contains("PROBLEM: delivery.publish: skill lms-publish no longer resolves"), "{text}");

    // Bad .t3-workflow.json (merge not first, invalid glob, chain without always, bad closeAfter)
    std::fs::write(
        repo.join(".t3-workflow.json"),
        json!({
            "delivery": {
                "steps": [
                    {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "ticket", "paths": ["training/[bad"]},
                    {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"}
                ],
                "closeAfter": "bogus"
            }
        })
        .to_string(),
    )
    .unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(problems.iter().any(|p| p.contains("closeAfter")), "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("requires a preceding step with gate 'always'")), "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("invalid glob")), "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("builtin merge step must be first")), "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("cannot follow a broader scope")), "{problems:?}");
    // Broken .t3-workflow.json is ignored so delivery falls back to default merge cleanly
    assert_eq!(v["settings"]["delivery"]["source"], "default");
    assert_eq!(v["settings"]["delivery"]["steps"].as_array().unwrap().len(), 1);
}

#[test]
fn doctor_warns_when_legacy_board_ticket_keys_are_set() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let cfg_path = home.path().join("inspan.json");

    // Non-legacy board keys and null pool produce no legacy ticket warning.
    std::fs::write(&cfg_path, json!({"board": {"settleAfterHours": 48, "pool": null}}).to_string()).unwrap();
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["doctor", "--no-t3", "--json", "--repo"])
        .arg(&repo)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let warnings: Vec<&str> = v["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!warnings.iter().any(|w| w.contains("legacy ticket launch")), "{warnings:?}");

    // Setting legacy board ticket keys emits a warning pointing to models.ticket without failing doctor.
    std::fs::write(
        &cfg_path,
        json!({
            "pools": {
                "opus": {
                    "driver": "claudeAgent",
                    "model": "claude-opus-5-5",
                    "members": [{"instanceId": "claude-a"}]
                }
            },
            "board": {
                "instanceId": "claude-2",
                "ticketModel": "claude-opus-5-5",
                "ticketEffort": "medium",
                "pool": "opus"
            }
        })
        .to_string(),
    )
    .unwrap();
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["doctor", "--no-t3", "--json", "--repo"])
        .arg(&repo)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let warnings: Vec<&str> = v["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let legacy = warnings.iter().find(|w| w.contains("legacy ticket launch")).expect("legacy board warning");
    for key in [
        "board.instanceId",
        "board.ticketModel",
        "board.ticketEffort",
        "board.pool",
        "models.ticket",
        "board.askInstanceId",
        "board.askPool",
    ] {
        assert!(legacy.contains(key), "missing {key} in {legacy}");
    }
    assert!(legacy.contains("no longer apply to the ask box"), "expected ask-box migration note: {legacy}");
    assert!(!legacy.contains("still configure"), "stale caveat in {legacy}");

    // When only ticketModel/ticketEffort are set, doctor advises moving them without mentioning ask box keys.
    std::fs::write(&cfg_path, json!({"board": {"ticketModel": "claude-opus-5-5"}}).to_string()).unwrap();
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["doctor", "--no-t3", "--json", "--repo"])
        .arg(&repo)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let warnings: Vec<&str> = v["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let legacy = warnings.iter().find(|w| w.contains("legacy ticket launch")).expect("legacy board warning");
    assert!(legacy.contains("board.ticketModel") && legacy.contains("move it into the models.ticket slot"), "{legacy}");
    assert!(!legacy.contains("ask box"), "{legacy}");
}

fn repo_config(repo: &Path, cfg: Value) {
    std::fs::write(repo.join(".inspan.json"), cfg.to_string()).unwrap();
}

#[tokio::test]
async fn a_bare_review_resolves_as_before_with_no_args_reviewer_or_profile() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    skill(&mine.join("skills"), "sol-loop", false);
    s.config(json!({"review": "sol-loop"}));
    let r = s.call("async () => wf.slot(\"review\")", own(&mine)).await;
    assert_eq!(r["skill"]["name"], "sol-loop");
    assert_eq!((r["args"].clone(), r["model"].clone(), r["profile"].clone()), (json!(null), json!(null), json!(null)));
    assert_eq!(r["line"], "review: sol-loop (Skill tool) [user]");
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(m["reviewer"]["spec"], json!(null));
    assert_eq!(m["reviewer"]["modelSelection"], json!(null));
    assert_eq!(m["reviewer"]["note"], "the review skill's own default");
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert_eq!((all["profiles"].clone(), all["routes"].clone()), (json!([]), json!([])));
    assert_eq!(all["profile"], json!(null));
}

#[tokio::test]
async fn profiles_merge_across_layers_and_resolve_by_argument_or_route() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    for name in ["review-loop", "sol-loop", "pr", "unslop", "paul-voice"] {
        skill(&mine.join("skills"), name, false);
    }
    s.config(json!({
        "review": {"skill": "review-loop", "args": "rounds=3"},
        "passes": ["pr", "unslop"],
        "models": {"worker": {"provider": "claude-2", "model": "claude-opus-5-5"}, "reviewer": {"pool": "codex-high"}},
        "profiles": {
            "security": {"models": {"reviewer": {"provider": "codex", "model": "gpt-6.2-sol"}}},
            "docs": {"models": {"reviewer": null}}
        },
        "routes": [{"paths": ["src/**"], "profile": "DOCS"}]
    }));
    repo_config(
        &s.repo,
        json!({
            "profiles": {
                "Security": {"review": {"args": "rounds=5"}},
                "docs": {"review": "sol-loop", "passes": ["pr", "paul-voice"]}
            },
            "routes": [
                {"paths": ["**/auth/**"], "profile": "security"},
                {"paths": ["docs/**", "*.md"], "profile": "docs"}
            ]
        }),
    );

    let base = s.call("async () => wf.slot(\"review\")", own(&mine)).await;
    assert_eq!((base["skill"]["name"].as_str(), base["args"].as_str()), (Some("review-loop"), Some("rounds=3")));
    assert_eq!(base["model"]["spec"], json!({"pool": "codex-high"}));
    assert_eq!(base["model"]["modelSelection"], json!(null), "{base}");
    assert!(base["model"]["problem"].as_str().is_some_and(|p| p.contains("codex-high")), "{base}");
    assert_eq!(base["line"], "review: review-loop (Skill tool), args: rounds=3 [user]");
    assert_eq!(base["profile"], json!(null));

    let sec = s.call("async () => wf.slot(\"review\", { profile: \"SECURITY\" })", own(&mine)).await;
    assert_eq!(sec["profile"], json!({"name": "security", "source": "argument"}));
    assert_eq!((sec["skill"]["name"].as_str(), sec["args"].as_str()), (Some("review-loop"), Some("rounds=5")));
    assert_eq!(sec["model"]["modelSelection"], json!({"instanceId": "codex", "model": "gpt-6.2-sol"}));
    assert_eq!(sec["source"], "profile security");

    let routed = s.call("async () => wf.slot(\"review\", { files: [\"src/auth/login.rs\"] })", own(&mine)).await;
    assert_eq!(
        routed["profile"],
        json!({"name": "security", "source": "route", "matchedPaths": ["src/auth/login.rs"]}),
        "the repo's routes run before the user's"
    );
    let user_routed = s.call("async () => wf.slot(\"review\", { files: [\"src/main.rs\"] })", own(&mine)).await;
    assert_eq!(user_routed["profile"]["name"], "docs");
    assert_eq!((user_routed["skill"]["name"].as_str(), user_routed["args"].clone()), (Some("sol-loop"), json!(null)));
    assert_eq!(user_routed["model"], json!(null), "a null reviewer leaves the review skill's default");
    let unrouted = s.call("async () => wf.slot(\"review\", { files: [\"Cargo.toml\"] })", own(&mine)).await;
    assert_eq!((unrouted["profile"].clone(), unrouted["args"].as_str()), (json!(null), Some("rounds=3")));

    let passes = s.call("async () => wf.slot(\"passes\", { profile: \"docs\" })", own(&mine)).await;
    let names: Vec<&str> = passes["skills"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str()).collect();
    assert_eq!(names, ["pr", "paul-voice"]);
    assert_eq!((passes["source"].as_str(), passes["profile"]["name"].as_str()), (Some("profile docs"), Some("docs")));

    let models = s.call("async () => wf.slot(\"models\", { profile: \"docs\" })", own(&mine)).await;
    assert_eq!(models["reviewer"]["spec"], json!(null));
    assert_eq!(models["worker"]["spec"], json!({"provider": "claude-2", "model": "claude-opus-5-5"}));
    assert_eq!(models["profile"], json!({"name": "docs", "source": "argument"}));

    let all = s.call("async () => wf.slots({ files: [\"docs/guide.md\"] })", own(&mine)).await;
    assert_eq!(all["profile"]["name"], "docs");
    assert_eq!(all["passes"]["source"], "profile docs");
    let routes: Vec<(&str, &str)> = all["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["profile"].as_str().unwrap(), r["source"].as_str().unwrap()))
        .collect();
    assert_eq!(routes, [("security", ".inspan.json"), ("docs", ".inspan.json"), ("docs", "user")]);
    let docs = all["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "docs").unwrap();
    assert_eq!(docs["source"], "user, .inspan.json");
    assert_eq!(docs["sets"], json!(["models.reviewer", "review.skill", "review.args", "passes"]));
    assert_eq!(docs["review"]["skill"]["name"], "sol-loop");
    assert_eq!(all["problems"], json!([]));

    let out = s.run(Some(ME), "async () => wf.slot(\"review\", { profile: \"nope\" })", own(&mine)).await;
    assert!(out.is_error && out.text.contains("no profile \"nope\"; profiles are security, docs"), "{}", out.text);
    let out = s.run(Some(ME), "async () => wf.slot(\"credentials\", { profile: \"docs\" })", own(&mine)).await;
    assert!(out.is_error && out.text.contains("profile is only supported"), "{}", out.text);
    let out = s.run(Some(ME), "async () => wf.slot(\"credentials\", { files: [\"a\"] })", own(&mine)).await;
    assert!(out.is_error && out.text.contains("files is only supported"), "{}", out.text);
}

#[tokio::test]
async fn a_profile_can_switch_review_off_and_back_on_across_layers() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    skill(&mine.join("skills"), "sol-loop", false);
    s.config(json!({"review": "sol-loop", "profiles": {"quick": {"review": null}, "deep": {"review": null}}}));
    repo_config(&s.repo, json!({"profiles": {"deep": {"review": {"args": "rounds=6"}}}}));
    let quick = s.call("async () => wf.slot(\"review\", { profile: \"quick\" })", own(&mine)).await;
    assert_eq!((quick["skill"].clone(), quick["note"].as_str()), (json!(null), Some("off for profile quick")));
    let deep = s.call("async () => wf.slot(\"review\", { profile: \"deep\" })", own(&mine)).await;
    assert_eq!((deep["skill"]["name"].as_str(), deep["args"].as_str()), (Some("sol-loop"), Some("rounds=6")));
}

#[test]
fn profile_selection_prefers_the_argument_then_the_link_then_routes() {
    use inspan::slots::{Resolved, select_profile};
    let home = tempfile::tempdir().unwrap();
    let folders = Folders::under(home.path(), None);
    std::fs::create_dir_all(folders.config.parent().unwrap()).unwrap();
    std::fs::write(
        &folders.config,
        json!({"profiles": {"docs": {"passes": []}, "security": {"passes": []}},
               "routes": [{"paths": ["docs/**"], "profile": "docs"}]})
        .to_string(),
    )
    .unwrap();
    let r = Resolved::build_user_only(&folders);
    let files = vec!["docs/a.md".to_string()];
    let mut warnings = Vec::new();
    let pick = |explicit, linked, warnings: &mut Vec<String>| {
        select_profile(&r, explicit, linked, Some(&files), warnings).unwrap().map(|a| (a.name, a.source))
    };
    assert_eq!(pick(Some("security"), Some(("docs", "link")), &mut warnings), Some(("security".into(), "argument")));
    assert_eq!(pick(None, Some(("Security", "parent")), &mut warnings), Some(("security".into(), "parent")));
    assert_eq!(pick(None, None, &mut warnings), Some(("docs".into(), "route")));
    assert!(warnings.is_empty());
    assert_eq!(pick(None, Some(("gone", "link")), &mut warnings), None, "a stale link profile falls back to base");
    assert!(warnings[0].contains("the link profile \"gone\" is no longer configured"), "{warnings:?}");
    assert!(select_profile(&r, Some("gone"), None, None, &mut warnings).unwrap_err().contains("profiles are"));
}

#[test]
fn doctor_validates_profiles_routes_and_their_targets() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    skill(&home.path().join(".claude/skills"), "pr", false);
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(
        &cfg,
        json!({
            "review": {"skill": "pr", "args": ""},
            "models": {"reviewer": {"pool": "p", "model": "x"}},
            "profiles": {
                "bad name": {"passes": []},
                "Docs": {"passes": ["pr"]},
                "docs": {"passes": ["pr"]},
                "empty": {},
                "odd": {"delivery": {}, "review": {}, "models": {"boss": null}}
            },
            "routes": [{"paths": [], "profile": "docs"}, {"paths": ["a/[x"], "profile": ""}, {"paths": ["a"]}]
        })
        .to_string(),
    )
    .unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for want in [
        "config.json.review.args: must be a non-empty string",
        "config.json.models.reviewer: a pool sets the model and effort, so pool stands alone",
        "config.json.profiles.bad name: 'bad name' is not a profile name",
        "config.json.profiles.docs: duplicate profile name 'docs' (names ignore case)",
        "config.json.profiles.empty: must set models, review or passes",
        "config.json.profiles.odd: unknown keys ['delivery']",
        "config.json.profiles.odd.review: must set skill or args",
        "config.json.profiles.odd.models.boss: unknown role",
        "config.json.routes[0].paths: must be a non-empty list of glob patterns",
        "config.json.routes[1].paths[0]: invalid glob 'a/[x'",
        "config.json.routes[1].profile: must be a non-empty string",
        "config.json.routes[2]: needs exactly the keys paths and profile",
    ] {
        assert!(problems.iter().any(|p| p.contains(want)), "missing {want:?} in {problems:?}");
    }

    std::fs::write(
        &cfg,
        json!({"profiles": {"docs": {"passes": ["gone"], "models": {"worker": {"pool": "nowhere"}}}}}).to_string(),
    )
    .unwrap();
    repo_config(
        &repo,
        json!({"passes": ["pr"], "routes": [{"paths": ["docs/**"], "profile": "Docs"}, {"paths": ["x/**"], "profile": "ghost"}]}),
    );
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(
        problems.iter().any(|p| p.contains(".inspan.json.routes[1].profile: 'ghost' names no profile")),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(|p| p.contains("profiles.docs.passes[0]: skill gone no longer resolves")),
        "{problems:?}"
    );
    assert!(!problems.iter().any(|p| p.contains("routes[0]")), "a repo route may name a user profile: {problems:?}");
    assert_eq!(v["settings"]["passes"]["source"], ".inspan.json", "a dangling route keeps the rest of its file");
    assert_eq!(v["settings"]["routes"], json!([{"paths": ["docs/**"], "profile": "docs", "source": ".inspan.json"}]));

    let out = inspan(home.path())
        .args(["slots", "--no-t3", "--files", "README.md,docs/a.md", "--repo"])
        .arg(&repo)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("passes: pr (Skill tool) [.inspan.json]\n"), "the base slots come first: {text}");
    assert!(text.contains("profile: docs (route: docs/a.md)\n"), "{text}");
    assert!(text.contains("  passes: SKIP gone: no longer resolves [profile docs]"), "{text}");
    assert!(text.contains("profile docs: sets models.worker, passes [user]"), "{text}");
    assert!(text.contains("route: docs/** -> docs [.inspan.json]"), "{text}");
    let out =
        inspan(home.path()).args(["slots", "--no-t3", "--profile", "nope", "--repo"]).arg(&repo).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no profile \"nope\""));
}

#[test]
fn doctor_warns_when_worker_and_reviewer_share_a_driver() {
    use inspan::doctor::drivers;
    let caps = json!({"providers": [
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex", "codex", &["gpt-6.2-sol"])
    ]});
    let model = |spec: Value| json!({"spec": spec});
    let eff = json!({
        "models": {"worker": model(json!(null)), "reviewer": model(json!({"provider": "claude-2", "model": "claude-opus-5-5"}))},
        "profiles": [
            {"name": "cross", "sets": ["models.reviewer"],
             "models": {"worker": model(json!(null)), "reviewer": model(json!({"model": "gpt-6.2-sol"}))}},
            {"name": "same", "sets": ["models.worker"],
             "models": {"worker": model(json!({"model": "gpt-6.2-sol"})), "reviewer": model(json!({"provider": "codex", "model": "gpt-6.2-sol"}))}},
            {"name": "untouched", "sets": ["passes"],
             "models": {"worker": model(json!(null)), "reviewer": model(json!({"provider": "claude-2", "model": "claude-opus-5-5"}))}}
        ]
    });
    let f = drivers(&eff, Some(&caps), None);
    assert_eq!(f.warnings.len(), 2, "{:?}", f.warnings);
    assert!(f.warnings[0].starts_with("models: models.worker and models.reviewer both run on the claudeAgent driver"));
    assert!(f.warnings[1].starts_with("profile same: models.worker and models.reviewer both run on the codex driver"));
    let unset = json!({"models": {"worker": model(json!(null)), "reviewer": model(json!(null))}, "profiles": []});
    assert!(drivers(&unset, Some(&caps), None).warnings.is_empty());
}

fn join_call(brief: &Value) -> String {
    brief["brief"].as_str().unwrap().lines().find(|l| l.starts_with("async () => wf.join")).unwrap().to_string()
}

#[tokio::test]
async fn a_tickets_link_profile_applies_to_its_workers_unless_overridden() {
    const OVERSEER: &str = "mcp:overseer";
    const TICKET: &str = "mcp:ticket";
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    for name in ["pr", "unslop"] {
        skill(&mine.join("skills"), name, false);
    }
    s.thread(OVERSEER, "claude-2");
    s.thread(TICKET, "claude-2");
    s.config(json!({
        "passes": ["pr"],
        "profiles": {"docs": {"passes": ["pr", "unslop"]}, "security": {"passes": ["unslop"]}}
    }));
    let at = |id: &'static str, code: String| {
        let mine = mine.clone();
        let s = &s;
        async move { ok_json(&s.run(Some(id), &code, own(&mine)).await)["result"].clone() }
    };
    let names = |v: &Value| -> Vec<String> {
        v["skills"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str().map(String::from)).collect()
    };
    at(OVERSEER, "async () => wf.init({ role: \"overseer\" })".into()).await;
    let ticket =
        at(OVERSEER, "async () => wf.openChild({ role: \"ticket\", label: \"T\", profile: \"Docs\" })".into()).await;
    let call = join_call(&ticket);
    assert!(call.contains(", profile: \"Docs\""), "{call}");
    at(TICKET, call).await;
    assert_eq!(s.h.app.store.link_get(TICKET).unwrap().unwrap().profile.as_deref(), Some("Docs"));
    let worker = at(TICKET, "async () => wf.openChild({ role: \"worker\", label: \"W\" })".into()).await;
    let call = join_call(&worker);
    assert!(!call.contains("profile"), "{call}");
    at(ME, call).await;
    assert_eq!(s.h.app.store.link_get(ME).unwrap().unwrap().profile, None);

    let own_slot = at(TICKET, "async () => wf.slot(\"passes\")".into()).await;
    assert_eq!(own_slot["profile"], json!({"name": "docs", "source": "link"}));
    let inherited = at(ME, "async () => wf.slot(\"passes\")".into()).await;
    assert_eq!(inherited["profile"], json!({"name": "docs", "source": "parent"}));
    assert_eq!(names(&inherited), ["pr", "unslop"]);
    let argued = at(ME, "async () => wf.slot(\"passes\", { profile: \"security\" })".into()).await;
    assert_eq!(argued["profile"], json!({"name": "security", "source": "argument"}));

    let rejoin = |profile: &str| {
        let extra = if profile.is_empty() { String::new() } else { format!(", profile: {profile:?}") };
        format!("async () => wf.join({{ parent: {TICKET:?}, label: \"W\", role: \"worker\"{extra} }})")
    };
    at(ME, rejoin("security")).await;
    let own_link = at(ME, "async () => wf.slot(\"passes\")".into()).await;
    assert_eq!(own_link["profile"], json!({"name": "security", "source": "link"}));
    at(ME, rejoin("")).await;
    assert_eq!(s.h.app.store.link_get(ME).unwrap().unwrap().profile.as_deref(), Some("security"), "a rejoin keeps it");

    at(ME, rejoin("gone")).await;
    let stale = at(ME, "async () => wf.slot(\"passes\")".into()).await;
    assert_eq!(stale["profile"], json!(null));
    assert_eq!(names(&stale), ["pr"]);
    let warned = stale["warnings"].as_array().unwrap().iter().any(|w| {
        w.as_str()
            .unwrap()
            .starts_with("the link profile \"gone\" is no longer configured, so slots resolved without a profile")
    });
    assert!(warned, "{}", stale["warnings"]);

    let board = at(OVERSEER, "async () => wf.board()".into()).await;
    assert_eq!(board["children"][0]["profile"], "Docs");
    let mine_board = at(ME, "async () => wf.board()".into()).await;
    assert_eq!(mine_board["parent"]["profile"], "gone");

    let bad = s
        .run(
            Some(ME),
            "async () => wf.join({ parent: \"x\", label: \"W\", role: \"worker\", profile: \"no good\" })",
            own(&mine),
        )
        .await;
    assert!(bad.is_error && bad.text.contains("is not a profile name"), "{}", bad.text);
}

#[tokio::test]
async fn init_stores_a_profile_on_the_link_and_refuses_one_without_a_link() {
    const ROOT: &str = "mcp:root";
    let s = S::new("claude-2");
    s.thread(ROOT, "claude-2");
    s.config(json!({"profiles": {"docs": {"passes": []}}}));
    let out =
        s.run(Some(ROOT), "async () => wf.init({ role: \"overseer\", profile: \"docs\" })", Reported::default()).await;
    assert!(out.is_error && out.text.contains("wf.init: profile needs a link"), "{}", out.text);

    let joined = s.call("async () => wf.init({ role: \"ticket\", profile: \"docs\" })", Reported::default()).await;
    assert_eq!(joined["parent"], "board");
    assert_eq!(s.h.app.store.link_get(ME).unwrap().unwrap().profile.as_deref(), Some("docs"));
    let again = s.call("async () => wf.init({ role: \"ticket\", profile: \"other\" })", Reported::default()).await;
    assert_eq!(again["profile"], "other");
    assert_eq!(s.h.app.store.link_get(ME).unwrap().unwrap().profile.as_deref(), Some("other"));
}

fn install_bundle(home: &Path) -> PathBuf {
    use inspan::skills::{Bundle, Mode, Options, Paths, sync};
    let paths = Paths::under(home, None);
    sync(&paths, &Bundle::embedded(), Options { mode: Mode::Install, force: false, take_over: false }).unwrap();
    paths.dir.join("review-loop").join("SKILL.md")
}

#[tokio::test]
async fn an_unset_review_resolves_to_the_bundled_review_loop() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    install_plugin(&claude, "cbrip", "review-loop");
    let bundled = install_bundle(&s.home);
    let r = s.call("async () => wf.slot(\"review\")", own(&claude)).await;
    assert_eq!(r["source"], "default");
    assert_eq!((r["skill"]["name"].as_str(), r["skill"]["status"].as_str()), (Some("review-loop"), Some("ok")));
    assert_eq!(r["skill"]["path"].as_str(), bundled.to_str());
    assert_eq!((r["args"].clone(), r["model"].clone()), (json!(null), json!(null)));
}

#[tokio::test]
async fn an_unset_review_without_the_bundle_suggests_it_even_beside_a_plugin_copy() {
    let s = S::new("claudeAgent");
    install_plugin(&s.home.join(".claude"), "cbrip", "review-loop");
    let r = s.call("async () => wf.slot(\"review\")", own(&s.home.join(".claude"))).await;
    assert_eq!((r["source"].as_str(), r["skill"].clone()), (Some("default"), json!(null)));
    let note = r["note"].as_str().unwrap();
    assert!(note.contains("review-loop") && note.contains("inspan skills install"), "{note}");
}

#[tokio::test]
async fn a_configured_review_resolves_unchanged_beside_the_bundled_one() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    install_plugin(&claude, "cbrip", "review-loop");
    let sol = skill(&claude.join("skills"), "sol-loop", false);
    let mine = skill(&claude.join("skills"), "my-review", false);
    install_bundle(&s.home);
    let plugin = claude.join("plugins/cache/acme/cbrip/1.0.0/skills/review-loop/SKILL.md");
    for (set, name, path) in [
        ("cbrip:review-loop", "cbrip:review-loop", &plugin),
        ("sol-loop", "sol-loop", &sol),
        ("my-review", "my-review", &mine),
    ] {
        s.config(json!({"review": set}));
        let r = s.call("async () => wf.slot(\"review\")", own(&claude)).await;
        assert_eq!(r["source"], "user", "{set}");
        assert_eq!((r["skill"]["name"].as_str(), r["skill"]["path"].as_str()), (Some(name), path.to_str()), "{set}");
    }
    s.config(json!({"review": null}));
    let r = s.call("async () => wf.slot(\"review\")", own(&claude)).await;
    assert_eq!((r["skill"].clone(), r["note"].as_str()), (json!(null), Some("none configured")));
}

fn set_origin(repo: &Path, url: &str) -> bool {
    let git = |args: &[&str]| {
        inspan::platform::git().arg("-C").arg(repo).args(args).output().is_ok_and(|o| o.status.success())
    };
    if !repo.join(".git").exists() && !git(&["init", "-q"]) {
        return false;
    }
    let _ = git(&["remote", "remove", "origin"]);
    git(&["remote", "add", "origin", url])
}

fn source_of(v: &Value, slot: &str) -> String {
    match slot {
        "worker" | "ticket" | "reviewer" => v["models"][slot]["source"].as_str(),
        _ => v[slot]["source"].as_str(),
    }
    .unwrap_or_default()
    .to_string()
}

#[tokio::test]
async fn each_layer_beats_the_one_below_and_a_user_repo_override_beats_them_all() {
    let s = S::new("claude-2");
    if !set_origin(&s.repo, "git@github.com:Acme/Widgets.git") {
        return;
    }
    let mine = s.home.join(".claude-2");
    for name in ["review-loop", "sol-loop", "pr", "unslop", "paul-voice", "deploy", "aws-renew"] {
        skill(&mine.join("skills"), name, false);
    }
    let slots_of = || s.call("async () => wf.slots()", own(&mine));
    let all = slots_of().await;
    assert_eq!(source_of(&all, "passes"), "default");
    assert!(all.get("userRepo").is_none(), "{all}");

    let mut user = json!({
        "review": "review-loop",
        "passes": ["pr"],
        "credentials": [{"match": "expired", "skill": "aws-renew"}],
        "models": {"worker": {"provider": "claude-2", "model": "claude-opus-5-5"}}
    });
    s.config(user.clone());
    let all = slots_of().await;
    for slot in ["review", "passes", "credentials", "worker"] {
        assert_eq!(source_of(&all, slot), "user", "{slot}: {all}");
    }

    std::fs::write(s.repo.join("AGENTS.md"), "## Agent workflow\n\n- Review: sol-loop\n- Worker passes: unslop\n")
        .unwrap();
    let all = slots_of().await;
    assert_eq!((source_of(&all, "review"), source_of(&all, "passes")), ("AGENTS.md".into(), "AGENTS.md".into()));

    repo_config(
        &s.repo,
        json!({"passes": ["paul-voice"], "models": {"worker": {"provider": "codex", "model": "gpt-6.2-sol"}}}),
    );
    let all = slots_of().await;
    assert_eq!((source_of(&all, "review"), source_of(&all, "passes")), ("AGENTS.md".into(), ".inspan.json".into()));
    assert_eq!(source_of(&all, "worker"), ".inspan.json");

    user["repos"] = json!({
        "acme/widgets": {
            "review": {"skill": "pr", "args": "rounds=2"},
            "passes": ["unslop", "pr"],
            "credentials": [{"match": "denied", "skill": "aws-renew"}],
            "delivery": {"mode": "tag-deploy", "skill": "deploy"},
            "models": {
                "worker": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "max"},
                "ticket": {"provider": "claude-2", "model": "claude-opus-5-5"},
                "reviewer": {"provider": "codex", "model": "gpt-6.2-sol"}
            }
        },
        "acme/other": {"passes": ["sol-loop"]}
    });
    s.config(user.clone());
    let all = slots_of().await;
    assert_eq!(all["problems"], json!([]), "{all}");
    assert_eq!(all["userRepo"], "acme/widgets", "the key matches the origin path ignoring case");
    for slot in ["review", "passes", "credentials", "delivery", "worker", "ticket", "reviewer"] {
        assert_eq!(source_of(&all, slot), "user repo override", "{slot}: {all}");
    }
    let names: Vec<&str> =
        all["passes"]["skills"].as_array().unwrap().iter().filter_map(|x| x["name"].as_str()).collect();
    assert_eq!(names, ["unslop", "pr"]);
    assert_eq!(all["credentials"]["renewals"][0]["match"], "denied");
    assert_eq!(all["delivery"]["steps"][1]["skill"]["name"], "deploy", "{}", all["delivery"]);

    let review = s.call("async () => wf.slot(\"review\")", own(&mine)).await;
    assert_eq!((review["skill"]["name"].as_str(), review["args"].as_str()), (Some("pr"), Some("rounds=2")));
    assert_eq!(review["line"], "review: pr (Skill tool), args: rounds=2 [user repo override]");
    assert_eq!(review["model"]["modelSelection"], json!({"instanceId": "codex", "model": "gpt-6.2-sol"}));
    let models = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(models["worker"]["spec"]["effort"], "max", "{models}");

    user["repos"] = json!({"acme/widgets": {"review": "pr"}});
    s.config(user.clone());
    let all = slots_of().await;
    assert_eq!(source_of(&all, "review"), "user repo override");
    assert_eq!(source_of(&all, "passes"), ".inspan.json", "a slot the override leaves out keeps its repo layer");
    assert_eq!(source_of(&all, "worker"), ".inspan.json");

    assert!(set_origin(&s.repo, "https://github.com/acme/gadgets.git"));
    let all = slots_of().await;
    assert!(all.get("userRepo").is_none(), "a new origin drops the cached override: {all}");
    assert_eq!(source_of(&all, "review"), "AGENTS.md");
}

#[tokio::test]
async fn a_repo_on_another_host_needs_its_host_in_the_key() {
    let s = S::new("claude-2");
    if !set_origin(&s.repo, "git@gitlab.example.com:acme/widgets.git") {
        return;
    }
    let mine = s.home.join(".claude-2");
    for name in ["pr", "unslop"] {
        skill(&mine.join("skills"), name, false);
    }
    s.config(json!({"repos": {"acme/widgets": {"review": "pr"}}}));
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert!(all.get("userRepo").is_none(), "a GitHub-style key does not reach a GitLab repo: {all}");
    s.config(json!({"repos": {"gitlab.example.com/acme/widgets": {"review": "pr"}}}));
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert_eq!(all["userRepo"], "gitlab.example.com/acme/widgets", "{all}");
    assert_eq!(source_of(&all, "review"), "user repo override");
}

#[tokio::test]
async fn a_user_repo_overrides_profiles_and_routes_come_first() {
    let s = S::new("claude-2");
    if !set_origin(&s.repo, "https://github.com/acme/widgets") {
        return;
    }
    let mine = s.home.join(".claude-2");
    for name in ["review-loop", "sol-loop", "pr", "unslop"] {
        skill(&mine.join("skills"), name, false);
    }
    repo_config(
        &s.repo,
        json!({
            "profiles": {"docs": {"passes": ["pr"]}},
            "routes": [{"paths": ["docs/**"], "profile": "docs"}]
        }),
    );
    s.config(json!({
        "repos": {
            "acme/widgets": {
                "profiles": {"docs": {"passes": ["unslop"]}, "quick": {"review": null}},
                "routes": [{"paths": ["docs/**"], "profile": "quick"}, {"paths": ["src/**"], "profile": "nope"}]
            }
        }
    }));
    let routed = s.call("async () => wf.slot(\"review\", { files: [\"docs/a.md\"] })", own(&mine)).await;
    assert_eq!(routed["profile"]["name"], "quick", "{routed}");
    assert!(routed["skill"].is_null());
    let docs = s.call("async () => wf.slot(\"passes\", { profile: \"docs\" })", own(&mine)).await;
    let names: Vec<&str> = docs["skills"].as_array().unwrap().iter().filter_map(|x| x["name"].as_str()).collect();
    assert_eq!(names, ["unslop"], "{docs}");
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert_eq!(all["routes"][0]["source"], "user repo override");
    let docs = all["profiles"].as_array().unwrap().iter().find(|p| p["name"] == "docs").unwrap();
    assert_eq!(docs["source"], ".inspan.json, user repo override");
    let problems: Vec<&str> = all["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("config.json.repos[\"acme/widgets\"].routes[1].profile: 'nope' names no profile")),
        "{problems:?}"
    );
}

#[tokio::test]
async fn a_project_override_sets_ticket_and_worker_per_role_above_the_repo_override() {
    let mut s = S::new("claude-2");
    let second = s.h.dir.path().join("second");
    std::fs::create_dir_all(&second).unwrap();
    if !set_origin(&s.repo, "git@github.com:acme/widgets.git")
        || !set_origin(&second, "https://github.com/acme/widgets")
    {
        return;
    }
    s.h.fake.set_projects(vec![
        project("proj:widgets", &s.repo.to_string_lossy()),
        project("proj:second", &second.to_string_lossy()),
    ]);
    let other = "mcp:slot-other";
    s.thread(other, "claude-2");
    let mut th = s.h.fake.thread(other).unwrap();
    th["projectId"] = json!("proj:second");
    s.h.fake.put(th);
    let mine = s.home.join(".claude-2");
    let opus = |provider: &str| json!({"provider": provider, "model": "claude-opus-5-5"});
    repo_config(&s.repo, json!({"models": {"worker": {"provider": "codex", "model": "gpt-6.2-sol"}}}));
    repo_config(&second, json!({"models": {"worker": {"provider": "codex", "model": "gpt-6.2-sol"}}}));
    let mut user = json!({
        "models": {"ticket": opus("claudeAgent")},
        "repos": {"acme/widgets": {"models": {"ticket": opus("claude-2"), "worker": opus("claude-2")}}},
        "projects": {
            "proj:widgets": {"models": {"worker": {"provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"}}},
            "proj:second": {"models": {"ticket": {"provider": "codex", "model": "gpt-6.2-sol"}}}
        },
        "profiles": {"fast": {"models": {"worker": {"provider": "codex", "model": "gpt-6.2-sol"}}}}
    });
    s.config(user.clone());

    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert_eq!(all["problems"], json!([]), "{all}");
    assert_eq!((all["userRepo"].as_str(), all["userProject"].as_str()), (Some("acme/widgets"), Some("proj:widgets")));
    assert_eq!(source_of(&all, "worker"), "user project override", "{all}");
    assert_eq!(source_of(&all, "ticket"), "user repo override", "the role the project leaves out inherits");
    let models = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(models["worker"]["modelSelection"]["instanceId"], "claudeAgent", "{models}");
    assert_eq!(models["worker"]["spec"]["effort"], "high", "{models}");
    assert_eq!(models["ticket"]["modelSelection"]["instanceId"], "claude-2", "{models}");

    let theirs = ok_json(&s.run(Some(other), "async () => wf.slots()", own(&mine)).await)["result"].clone();
    assert_eq!(theirs["userProject"], "proj:second", "{theirs}");
    assert_eq!(source_of(&theirs, "ticket"), "user project override");
    assert_eq!(source_of(&theirs, "worker"), "user repo override", "another project's entry never reaches this one");
    assert_eq!(theirs["models"]["worker"]["spec"]["provider"], "claude-2");
    let by_repo = format!("async () => wf.slots({{ repo: {} }})", json!(s.repo.to_string_lossy()));
    let own_checkout = s.call(&by_repo, own(&mine)).await;
    assert_eq!(own_checkout["userProject"], "proj:widgets", "repo naming the caller's own checkout: {own_checkout}");
    assert_eq!(source_of(&own_checkout, "worker"), "user project override");
    let elsewhere = ok_json(&s.run(Some(other), &by_repo, own(&mine)).await)["result"].clone();
    assert!(
        elsewhere.get("userProject").is_none(),
        "another project's repo never takes the caller's entry: {elsewhere}"
    );
    assert_eq!(source_of(&elsewhere, "worker"), "user repo override");
    assert_eq!(source_of(&elsewhere, "ticket"), "user repo override", "nor does the caller's own project entry");

    let profiled = s.call("async () => wf.slot(\"models\", { profile: \"fast\" })", own(&mine)).await;
    assert_eq!(profiled["worker"]["source"], "profile fast", "a profile still overlays the project override");
    assert_eq!(profiled["ticket"]["source"], "user repo override");

    user["projects"] = json!({"proj:widgets": {"models": {"ticket": opus("claudeAgent")}}});
    s.config(user.clone());
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert_eq!(source_of(&all, "ticket"), "user project override");
    assert_eq!(source_of(&all, "worker"), "user repo override", "clearing the worker role reveals the repo override");

    user["projects"] =
        json!({"proj:widgets": {"models": {"worker": {"provider": "claudeAgent", "model": "claude-missing"}}}});
    s.config(user.clone());
    let models = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert!(models["worker"]["modelSelection"].is_null(), "{models}");
    assert!(models["worker"]["problem"].as_str().is_some_and(|p| p.contains("claude-missing")), "{models}");
    assert_eq!(models["worker"]["source"], "user project override");
    assert_eq!(models["ticket"]["modelSelection"]["instanceId"], "claude-2", "the other role is unaffected");

    user["projects"] = json!({"proj:widgets": {"models": {"worker": opus("claudeAgent")}}});
    s.config(user.clone());
    s.h.reopen();
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert_eq!(source_of(&all, "worker"), "user project override", "the override survives a restart: {all}");
    assert_eq!(all["models"]["worker"]["spec"]["provider"], "claudeAgent");
}

#[tokio::test]
async fn a_project_with_no_origin_still_takes_its_override() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    s.config(json!({
        "repos": {"acme/widgets": {"models": {"worker": {"provider": "codex", "model": "gpt-6.2-sol"}}}},
        "projects": {"proj:widgets": {"models": {"ticket": {"provider": "claudeAgent", "model": "claude-opus-5-5"}}}}
    }));
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    assert_eq!(all["problems"], json!([]), "{all}");
    assert!(all.get("userRepo").is_none(), "{all}");
    assert_eq!(all["userProject"], "proj:widgets");
    assert_eq!(source_of(&all, "ticket"), "user project override");
    assert_eq!(source_of(&all, "worker"), "default");

    #[cfg(unix)]
    {
        let link = s.h.dir.path().join("repo-link");
        std::os::unix::fs::symlink(&s.repo, &link).unwrap();
        let code = format!("async () => wf.slots({{ repo: {} }})", json!(link.to_string_lossy()));
        let all = s.call(&code, own(&mine)).await;
        assert_eq!(
            all["userProject"], "proj:widgets",
            "a symlink to the caller's own checkout is the same checkout: {all}"
        );

        let twin = s.h.dir.path().join("repo\r");
        std::fs::create_dir_all(&twin).unwrap();
        let init = |dir: &Path| {
            inspan::platform::git().arg("-C").arg(dir).args(["init", "-q"]).output().is_ok_and(|o| o.status.success())
        };
        if init(&s.repo) && init(&twin) {
            let code = format!("async () => wf.slots({{ repo: {} }})", json!(twin.to_string_lossy()));
            let all = s.call(&code, own(&mine)).await;
            assert!(all.get("userProject").is_none(), "a checkout whose name ends in CR is another checkout: {all}");
        }
    }
}

#[test]
fn doctor_checks_project_overrides_and_refuses_them_in_the_repo_config() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(
        &cfg,
        json!({"projects": {
            "proj:widgets": {"models": {"worker": {"pool": "opus"}, "reviewer": {"model": "x"}}, "review": "pr"},
            "has space": {"models": {"ticket": {"model": "claude-opus-5-5"}}},
            "proj:list": {"models": {"ticket": []}},
            "proj:bad": "pr"
        }})
        .to_string(),
    )
    .unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for want in [
        "config.json.projects[\"proj:widgets\"]: unknown keys ['review']; keys are models",
        "config.json.projects[\"proj:widgets\"].models.reviewer: a project override sets only ticket and worker",
        "config.json.projects[\"has space\"]: 'has space' is not a T3 project id",
        "config.json.projects[\"proj:list\"].models.ticket: list at least one model or pool",
        "config.json.projects[\"proj:bad\"]: must be an object of slot settings (models)",
    ] {
        assert!(problems.iter().any(|p| p.starts_with(want)), "{want}: {problems:?}");
    }

    std::fs::write(&cfg, json!({"projects": []}).to_string()).unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(problems.iter().any(|p| p.starts_with("config.json.projects: must be an object keyed by T3 project id")));

    std::fs::write(&cfg, json!({}).to_string()).unwrap();
    repo_config(&repo, json!({"projects": {"proj:widgets": {"models": {"worker": {"pool": "opus"}}}}}));
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with(".inspan.json.projects: per-project overrides belong in the user config")),
        "{problems:?}"
    );
}

#[test]
fn the_cli_names_the_user_repo_override_and_doctor_checks_it_by_path() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    if !set_origin(&repo, "git@github.com:acme/widgets.git") {
        return;
    }
    skill(&home.path().join(".claude/skills"), "pr", false);
    skill(&home.path().join(".claude/skills"), "sol-loop", false);
    repo_config(&repo, json!({"review": "sol-loop"}));
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(&cfg, json!({"repos": {"acme/widgets": {"review": "pr"}}}).to_string()).unwrap();

    let out = inspan(home.path()).args(["slots", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("; user repo override: repos[\"acme/widgets\"]"), "{text}");
    assert!(text.contains("review: pr (Skill tool) [user repo override]"), "{text}");

    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["settings"]["review"]["source"], "user repo override", "{v}");

    std::fs::write(&cfg, json!({"repos": {"acme/widgets": {"passes": ["gone"]}}}).to_string()).unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(
        problems.iter().any(|p| p.starts_with("passes[0] in repos[\"acme/widgets\"]: skill gone no longer resolves")),
        "{problems:?}"
    );

    std::fs::write(
        &cfg,
        json!({"repos": {
            "acme/widgets": {"passes": "pr", "version": 1},
            "not a repo": {},
            "Acme/Widgets": {}
        }})
        .to_string(),
    )
    .unwrap();
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for want in [
        "config.json.repos[\"acme/widgets\"]: unknown keys ['version']",
        "config.json.repos[\"acme/widgets\"].passes: ",
        "config.json.repos[\"not a repo\"]: 'not a repo' is not a repository",
        "config.json.repos[\"Acme/Widgets\"]: duplicate repository 'Acme/Widgets'",
    ] {
        assert!(problems.iter().any(|p| p.starts_with(want)), "{want}: {problems:?}");
    }
    assert_eq!(v["settings"]["review"]["source"], ".inspan.json", "a broken user config is ignored whole");

    std::fs::write(&cfg, json!({}).to_string()).unwrap();
    repo_config(&repo, json!({"repos": {"acme/widgets": {"review": "pr"}}}));
    let out = inspan(home.path()).args(["doctor", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with(".inspan.json.repos: per-repository overrides belong in the user config")),
        "{problems:?}"
    );
}

#[tokio::test]
async fn wf_skill_resolves_an_installed_skill_by_name() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    let path = skill(&claude.join("skills"), "domain-notes", false);
    let reads = || s.h.fake.calls().iter().filter(|c| *c == "t3_thread_read").count();
    let before = reads();
    let v = s.call(r#"async () => wf.skill({ name: "domain-notes" })"#, own(&claude)).await;
    assert_eq!(reads() - before, 1, "one read of the caller's thread decides the driver, folders and project");
    assert_eq!((v["status"].as_str(), v["name"].as_str()), (Some("ok"), Some("domain-notes")));
    assert_eq!((v["path"].as_str(), v["where"].as_str()), (path.to_str(), Some("~/.claude/skills")));
    assert_eq!((v["invoke"].as_str(), v["how"].as_str()), (Some("skill"), Some("Skill tool")));
    assert_eq!(v["warnings"], json!([]));
    assert!(v.get("others").is_none(), "{v}");
}

#[tokio::test]
async fn wf_skill_finds_a_repo_local_skill_in_the_project_or_a_named_worktree() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    let local = skill(&s.repo.join(".claude/skills"), "widgets-schema", false);
    let v = s.call(r#"async () => wf.skill({ name: "widgets-schema" })"#, own(&claude)).await;
    assert_eq!((v["status"].as_str(), v["where"].as_str()), (Some("ok"), Some("project .claude/skills")));
    assert_eq!(v["path"].as_str(), local.to_str());

    let tree = s.h.dir.path().join("worktree");
    let wt = skill(&tree.join(".claude/skills"), "widgets-schema", false);
    let code = format!("async () => wf.skill({{ name: \"widgets-schema\", repo: {:?} }})", tree.to_string_lossy());
    let v = s.call(&code, own(&claude)).await;
    assert_eq!(
        (v["status"].as_str(), v["path"].as_str()),
        (Some("ok"), wt.to_str()),
        "repo overrides the project root"
    );
}

#[tokio::test]
async fn wf_skill_resolves_a_namespaced_plugin_skill() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    install_plugin(&claude, "acme-tools", "voice");
    let v = s.call(r#"async () => wf.skill({ name: "acme-tools:voice" })"#, own(&claude)).await;
    assert_eq!((v["status"].as_str(), v["name"].as_str()), (Some("ok"), Some("acme-tools:voice")));
    assert_eq!((v["where"].as_str(), v["invoke"].as_str()), (Some("plugin cache"), Some("skill")));
    let bare = s.call(r#"async () => wf.skill({ name: "voice" })"#, own(&claude)).await;
    assert_eq!((bare["status"].as_str(), bare["name"].as_str()), (Some("ok"), Some("acme-tools:voice")));
    let wrong = s.call(r#"async () => wf.skill({ name: "other:voice" })"#, own(&claude)).await;
    assert_eq!((wrong["status"].as_str(), wrong["others"].clone()), (Some("missing"), json!(["acme-tools:voice"])));
    assert_eq!(wrong["how"], "skip: other:voice: no installed skill has this name (installed: acme-tools:voice)");
}

#[tokio::test]
async fn wf_skill_reports_a_missing_or_ambiguous_name_as_slot_skills_do() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    let v = s.call(r#"async () => wf.skill({ name: "nowhere" })"#, own(&claude)).await;
    assert_eq!((v["ref"].as_str(), v["status"].as_str()), (Some("nowhere"), Some("missing")));
    assert_eq!(
        (v["others"].clone(), v["how"].as_str()),
        (json!([]), Some("skip: nowhere: no installed skill has this name"))
    );
    assert!(v.get("path").is_none(), "{v}");

    install_plugin(&claude, "acme-tools", "twin");
    install_plugin(&claude, "acme-extras", "twin");
    let v = s.call(r#"async () => wf.skill({ name: "twin" })"#, own(&claude)).await;
    assert_eq!(v["status"], "ambiguous");
    let mut names = vec![v["name"].as_str().unwrap(), v["others"][0].as_str().unwrap()];
    names.sort();
    assert_eq!((names, v["others"].as_array().unwrap().len()), (vec!["acme-extras:twin", "acme-tools:twin"], 1));
    assert!(v["path"].as_str().is_some_and(|p| Path::new(p).is_file()), "{v}");

    s.config(json!({"passes": ["twin"]}));
    let slot = s.call(r#"async () => wf.slot("passes")"#, own(&claude)).await;
    let entry = &slot["skills"][0];
    for k in ["ref", "status", "name", "path", "where", "invoke", "others", "how"] {
        assert_eq!(entry[k], v[k], "{k}");
    }
}

#[tokio::test]
async fn wf_skill_is_inline_with_a_readable_path_for_a_caller_with_no_skill_tool() {
    let s = S::new("antigravity");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        provider("antigravity", "antigravity", &["gemini-4-neon"]),
    ]);
    let path = skill(&s.repo.join(".claude/skills"), "widgets-schema", false);
    let v = s.call(r#"async () => wf.skill({ name: "widgets-schema" })"#, Reported::default()).await;
    assert_eq!((v["status"].as_str(), v["invoke"].as_str()), (Some("ok"), Some("inline")));
    assert_eq!(v["how"], format!("inline: read {} and apply it", path.display()));
    assert!(std::fs::read_to_string(v["path"].as_str().unwrap()).unwrap().contains("Body."));

    let listed = s
        .call(r#"async () => wf.skill({ name: "session-only", skills: ["session-only"] })"#, Reported::default())
        .await;
    assert_eq!((listed["where"].as_str(), listed["invoke"].as_str()), (Some("session"), Some("skill")));
    assert!(listed["how"].as_str().unwrap().starts_with("skip: session-only: listed for this session"), "{listed}");

    s.thread("mcp:claude-user", "claudeAgent");
    let out = s
        .run(
            Some("mcp:claude-user"),
            r#"async () => wf.skill({ name: "widgets-schema" })"#,
            own(&s.home.join(".claude")),
        )
        .await;
    assert_eq!(ok_json(&out)["result"]["invoke"], "skill");
}

#[tokio::test]
async fn wf_skill_needs_a_name() {
    let s = S::new("claudeAgent");
    let out = s.run(Some(ME), r#"async () => wf.skill({ name: " " })"#, own(&s.home.join(".claude"))).await;
    assert!(format!("{out:?}").contains("wf.skill: name is empty"), "{out:?}");
    let out = s.run(Some(ME), r#"async () => wf.skill({ name: "x", extra: 1 })"#, own(&s.home.join(".claude"))).await;
    assert!(format!("{out:?}").contains("unknown field"), "{out:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn wf_skill_leaves_out_an_unreadable_skill_file_as_wf_slot_does() {
    use std::os::unix::fs::PermissionsExt;
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    let path = skill(&s.repo.join(".claude/skills"), "locked", false);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&path).is_ok() {
        return;
    }
    let v = s.call(r#"async () => wf.skill({ name: "locked" })"#, own(&claude)).await;
    s.config(json!({"passes": ["locked"]}));
    let slot = s.call(r#"async () => wf.slot("passes")"#, own(&claude)).await;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!((v["status"].as_str(), slot["skills"][0]["status"].as_str()), (Some("missing"), Some("missing")));
}

#[tokio::test]
async fn wf_skill_throws_when_the_callers_driver_is_unknown() {
    let s = S::new("ghost");
    skill(&s.repo.join(".claude/skills"), "widgets-schema", false);
    let out = s.run(Some(ME), r#"async () => wf.skill({ name: "widgets-schema" })"#, Reported::default()).await;
    assert!(format!("{out:?}").contains("did not report the driver of instance ghost"), "{out:?}");
    assert!(s.h.app.store.instance_folder("ghost").unwrap().is_none(), "a refused lookup records no folder");
    let out =
        s.run(Some(ME), r#"async () => wf.skill({ name: "widgets-schema" })"#, own(&s.home.join(".claude"))).await;
    assert!(format!("{out:?}").contains("retry"), "{out:?}");
    assert!(s.h.app.store.instance_folder("ghost").unwrap().is_none(), "a reported folder is not recorded either");

    let mut th = thread("mcp:no-instance", "running", common::T0);
    th["projectId"] = json!("proj:widgets");
    s.h.fake.put(th);
    let code = format!("async () => wf.skill({{ name: \"widgets-schema\", repo: {:?} }})", s.repo.to_string_lossy());
    let out = s.run(Some("mcp:no-instance"), &code, Reported::default()).await;
    assert!(format!("{out:?}").contains("names no provider instance"), "{out:?}");

    let out = s.run(None, &code, Reported::default()).await;
    assert_eq!(ok_json(&out)["result"]["invoke"], "skill", "a call with no caller thread resolves as wf.slot does");
}

fn role_catalog() -> Value {
    json!({
        "design": {"description": "Senior authoring and design", "side": "worker", "tier": "senior", "needs": ["vision"]},
        "build-grade": {"description": "Per-scene grade", "side": "reviewer", "tier": "mid", "needs": ["vision"]},
        "image-gen": {"description": "Cover and thumbnail art", "side": "worker", "needs": ["imagegen"]},
        "blind-judge": {"description": "3-seat blind panel", "side": "reviewer", "seats": 3, "minFamilies": 2, "needs": ["vision"]}
    })
}

fn doctor_json(home: &Path, repo: &Path) -> (Option<i32>, Value) {
    let out = inspan(home).args(["doctor", "--no-t3", "--json", "--repo"]).arg(repo).output().unwrap();
    (out.status.code(), serde_json::from_slice(&out.stdout).unwrap())
}

#[test]
fn a_role_catalog_passes_doctor_on_a_bare_machine_and_lists_in_slots() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let (bare_code, bare) = doctor_json(home.path(), &repo);

    repo_config(&repo, json!({"version": 1, "roles": role_catalog()}));
    assert_eq!((bare_code, &bare["problems"]), (Some(0), &json!([])), "{bare}");
    let (code, v) = doctor_json(home.path(), &repo);
    assert_eq!((code, &v["problems"]), (Some(0), &json!([])), "{v}");
    assert_eq!(
        v["info"],
        json!([
            "role image-gen: no binding, so it resolves through models.worker",
            "role blind-judge: no binding, so it resolves through models.reviewer"
        ])
    );
    assert_eq!(bare["info"], json!([]));

    let out = inspan(home.path()).args(["doctor", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("info: role image-gen: no binding, so it resolves through models.worker"), "{text}");
    assert!(!text.contains("PROBLEM: .inspan.json"), "{text}");

    let out = inspan(home.path()).args(["slots", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let roles = v["roles"].as_array().unwrap();
    let names: Vec<&str> = roles.iter().filter_map(|r| r["role"].as_str()).collect();
    assert_eq!(names, ["design", "build-grade", "image-gen", "blind-judge"]);
    let judge = &roles[3];
    assert_eq!(
        (&judge["side"], &judge["seats"], &judge["minFamilies"], &judge["tier"], &judge["via"], &judge["binding"]),
        (&json!("reviewer"), &json!(3), &json!(2), &json!(null), &json!("models.reviewer"), &json!(null))
    );
    assert_eq!(
        (&judge["catalog"], &judge["slot"], &judge["spec"]),
        (&json!(".inspan.json"), &json!("role.blind-judge"), &json!(null))
    );
    let design = &roles[0];
    assert_eq!(
        (&design["source"], &design["via"], &design["binding"], &design["info"]),
        (&json!("built-in tier"), &json!("tiers.senior"), &json!(null), &json!([]))
    );
    assert_eq!(design["spec"], json!({"provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"}));
    assert_eq!(
        (&roles[1]["source"], &roles[1]["spec"]["model"]),
        (&json!("built-in tier"), &json!("claude-sonnet-5-5"))
    );
    let image = &roles[2];
    assert_eq!((&image["needs"], &image["seats"], &image["minFamilies"]), (&json!(["imagegen"]), &json!(1), &json!(1)));
    assert_eq!(image["source"], v["models"]["worker"]["source"]);

    let out = inspan(home.path()).args(["slots", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains(
            "role design: worker side, tier senior, needs vision; tiers.senior: claude-opus-5-5 effort high on claudeAgent"
        ),
        "{text}"
    );
    assert!(text.contains("[built-in tier]"), "{text}");
    assert!(
        text.contains("role blind-judge: reviewer side, needs vision, 3 seats, 2 families; models.reviewer: unset"),
        "{text}"
    );

    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    let art = json!({"profiles": {"art": {"models": {"worker": {"model": "claude-sonnet-5-5"}}}}});
    std::fs::write(&cfg, art.to_string()).unwrap();
    let out = inspan(home.path()).args(["slots", "--no-t3", "--profile", "art", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("  role image-gen: worker side, needs imagegen; models.worker: claude-sonnet-5-5"), "{text}");
}

#[test]
fn the_role_catalog_is_checked_and_belongs_only_in_the_repo_config() {
    use inspan::slots::{validate_config, validate_repo_config};
    let cfg = |v: Value| v.as_object().unwrap().clone();
    assert_eq!(validate_repo_config(&cfg(json!({"roles": role_catalog()})), ".inspan.json"), Vec::<String>::new());
    assert_eq!(validate_repo_config(&cfg(json!({"roles": {}})), ".inspan.json"), Vec::<String>::new());

    let problems = validate_repo_config(
        &cfg(json!({"roles": {
            "Worker": {"description": "x", "side": "worker"},
            "bad name": {"description": "x", "side": "worker"},
            "a": {"side": "builder", "extra": 1},
            "b": {"description": "", "tier": 3, "needs": ["ok", "OK", 7], "seats": 0, "minFamilies": 1},
            "c": {"description": "x", "side": "reviewer", "seats": 2, "minFamilies": 3},
            "C": {"description": "x", "side": "reviewer", "needs": "vision", "minFamilies": 1.5},
            "d": "worker"
        }})),
        ".inspan.json",
    );
    let want = [
        ".inspan.json.roles.Worker: 'Worker' is a built-in model role; set it under models, or pick another name",
        ".inspan.json.roles.bad name: 'bad name' is not a role name (letters, digits, `-`, `_`, `.`)",
        ".inspan.json.roles.a: unknown keys ['extra']; keys are description, side, tier, needs, seats, minFamilies",
        ".inspan.json.roles.a.description: must be a non-empty string",
        ".inspan.json.roles.a.side: 'builder' is not one of worker, reviewer",
        ".inspan.json.roles.b.description: must be a non-empty string",
        ".inspan.json.roles.b.side: must be one of worker, reviewer",
        ".inspan.json.roles.b.tier: must be a tier name (letters, digits, `-`, `_`, `.`)",
        ".inspan.json.roles.b.needs[1]: duplicate tag 'OK'",
        ".inspan.json.roles.b.needs[2]: 7 is not a capability tag (letters, digits, `-`, `_`, `.`)",
        ".inspan.json.roles.b.seats: 0 must be a whole number from 1 to 64",
        ".inspan.json.roles.c.minFamilies: 3 is more than the role's 2 seat(s)",
        ".inspan.json.roles.C: duplicate role name 'C' (names ignore case)",
        ".inspan.json.roles.C.needs: must be a list of capability tags",
        ".inspan.json.roles.C.minFamilies: 1.5 must be a whole number from 1 to 64",
        ".inspan.json.roles.d: must be an object with description and side",
    ];
    assert_eq!(problems, want);
    assert_eq!(
        validate_repo_config(
            &cfg(json!({"roles": {"e": {"description": "x", "side": "worker", "seats": 65}}})),
            ".inspan.json"
        ),
        [".inspan.json.roles.e.seats: 65 must be a whole number from 1 to 64"]
    );
    assert_eq!(
        validate_repo_config(&cfg(json!({"roles": []})), ".inspan.json"),
        [".inspan.json.roles: must be an object keyed by role name"]
    );
    assert_eq!(
        validate_config(&cfg(json!({"roles": role_catalog()})), "workflow.json"),
        [
            "workflow.json.roles: a role catalog belongs in a repository's .inspan.json; bind roles under repos[\"owner/name\"].roles"
        ]
    );
}

#[test]
fn a_bad_role_catalog_sets_the_repo_config_aside_in_doctor() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    repo_config(&repo, json!({"roles": {"design": {"description": "x", "side": "both"}}}));
    let (code, v) = doctor_json(home.path(), &repo);
    assert_eq!(code, Some(1), "{v}");
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(
        problems.contains(&".inspan.json.roles.design.side: 'both' is not one of worker, reviewer"),
        "{problems:?}"
    );
    assert_eq!(v["settings"]["roles"], json!([]));
}

#[tokio::test]
async fn wf_slot_role_resolves_each_declared_role_through_its_side() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    s.config(json!({
        "models": {
            "worker": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "high"},
            "reviewer": [{"provider": "codex", "model": "gpt-6.2-sol"}, {"provider": "claude-2", "model": "claude-opus-5-5"}]
        },
        "profiles": {"art": {"models": {"worker": {"provider": "claudeAgent", "model": "claude-opus-5-5"}}}}
    }));
    repo_config(&s.repo, json!({"roles": role_catalog()}));

    let models = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    for (name, side) in [("build-grade", "reviewer"), ("blind-judge", "reviewer")] {
        let code = format!("async () => wf.slot(\"role\", {{ role: {name:?} }})");
        let one = s.call(&code, own(&mine)).await;
        for k in ["source", "spec", "problem", "note", "chain", "chosen", "modelSelection"] {
            assert_eq!(one[k], models[side][k], "{name} {k}: {one}");
        }
        assert_eq!((&one["role"], &one["side"]), (&json!(name), &json!(side)));
    }
    let grade = s.call("async () => wf.slot(\"role\", { role: \"build-grade\" })", own(&mine)).await;
    assert_eq!((&grade["via"], &grade["binding"]), (&json!("models.reviewer"), &json!(null)), "{grade}");
    let why = grade["info"][0].as_str().unwrap();
    assert!(
        why.starts_with("role build-grade: the built-in default for tier mid cannot run (T3 offers no enabled provider with model claude-sonnet-5-5")
            && why.ends_with("), so it resolves through models.reviewer"),
        "{why}"
    );
    let design = s.call("async () => wf.slot(\"role\", { role: \"design\" })", own(&mine)).await;
    assert_eq!(design["modelSelection"]["model"], "claude-opus-5-5", "{design}");
    assert_eq!(
        (&design["role"], &design["description"], &design["side"], &design["tier"], &design["needs"]),
        (
            &json!("design"),
            &json!("Senior authoring and design"),
            &json!("worker"),
            &json!("senior"),
            &json!(["vision"])
        )
    );
    assert_eq!(
        (&design["source"], &design["via"], &design["binding"], &design["slot"], &design["info"]),
        (&json!("built-in tier"), &json!("tiers.senior"), &json!(null), &json!("role.design"), &json!([]))
    );
    assert!(
        design["line"]
            .as_str()
            .unwrap()
            .starts_with("role design: worker side, tier senior, needs vision; tiers.senior: ")
    );
    assert_eq!(design["profile"], json!(null));

    let judge = s.call("async () => wf.slot(\"role\", { role: \"Blind-Judge\" })", own(&mine)).await;
    assert_eq!(judge["role"], "blind-judge");
    assert_eq!(judge["modelSelection"], json!({"instanceId": "codex", "model": "gpt-6.2-sol"}), "{judge}");
    assert_eq!(judge["chain"].as_array().map(Vec::len), Some(2), "{judge}");
    assert_eq!((&judge["seats"], &judge["minFamilies"]), (&json!(3), &json!(2)));

    let image = s.call("async () => wf.slot(\"role\", { role: \"image-gen\" })", own(&mine)).await;
    assert_eq!((&image["spec"], &image["modelSelection"]), (&models["worker"]["spec"], &json!(null)), "{image}");
    assert!(image["problem"].as_str().unwrap().starts_with("needs imagegen: claude-opus-5-5 lacks imagegen"));

    let art = s.call("async () => wf.slot(\"role\", { role: \"image-gen\", profile: \"art\" })", own(&mine)).await;
    let art_models = s.call("async () => wf.slot(\"models\", { profile: \"art\" })", own(&mine)).await;
    assert_eq!(art["source"], "profile art");
    assert_eq!(art["spec"]["provider"], "claudeAgent", "{art}");
    assert_eq!((&art["spec"], &art["modelSelection"]), (&art_models["worker"]["spec"], &json!(null)));
    assert!(art["needsProblem"].as_str().unwrap().starts_with("needs imagegen: claude-opus-5-5 lacks imagegen"));
    assert_eq!(art["profile"], json!({"name": "art", "source": "argument"}));
    let tiered = s.call("async () => wf.slot(\"role\", { role: \"design\", profile: \"art\" })", own(&mine)).await;
    assert_eq!((&tiered["source"], &tiered["via"]), (&json!("built-in tier"), &json!("tiers.senior")), "{tiered}");

    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let names: Vec<&str> = all["roles"].as_array().unwrap().iter().filter_map(|r| r["role"].as_str()).collect();
    assert_eq!(names, ["design", "build-grade", "image-gen", "blind-judge"]);
    assert_eq!(all["roles"][1]["spec"], json!({"provider": "codex", "model": "gpt-6.2-sol"}));
    assert_eq!((&all["roles"][1]["chain"], &all["roles"][1]["modelSelection"]), (&json!(null), &json!(null)));

    let out = s.run(Some(ME), "async () => wf.slot(\"role\", { role: \"scout\" })", own(&mine)).await;
    assert!(
        out.is_error && out.text.contains("no role \"scout\"; roles are design, build-grade, image-gen, blind-judge"),
        "{}",
        out.text
    );
    let out = s.run(Some(ME), "async () => wf.slot(\"role\")", own(&mine)).await;
    assert!(out.is_error && out.text.contains("the role slot needs { role }"), "{}", out.text);
    let out = s.run(Some(ME), "async () => wf.slot(\"models\", { role: \"design\" })", own(&mine)).await;
    assert!(out.is_error && out.text.contains("role is only supported for the role slot"), "{}", out.text);

    repo_config(&s.repo, json!({}));
    let out = s.run(Some(ME), "async () => wf.slot(\"role\", { role: \"design\" })", own(&mine)).await;
    assert!(out.is_error && out.text.contains("no role \"design\"; .inspan.json declares no roles"), "{}", out.text);
}

#[test]
fn listed_roles_keep_a_long_problem_short() {
    let long = "x".repeat(5000);
    let source = format!("profile {}", "p".repeat(300));
    let mut eff = json!({
        "models": {"reviewer": {"source": source, "spec": null, "problem": long, "warning": long,
                                "chain": [{"spec": {"pool": "p"}}]}},
        "roles": [{"role": "judge", "description": "d", "side": "reviewer", "tier": null, "needs": [], "seats": 1,
                   "minFamilies": 1, "catalog": ".inspan.json"}]
    });
    inspan::slots::refresh_roles(&mut eff);
    let role = &eff["roles"][0];
    assert_eq!(role["problem"], "models.reviewer cannot run; its problem says why");
    assert_eq!(role["warning"], format!("{}... (in full under models.reviewer)", "x".repeat(200)));
    assert_eq!((&role["chain"], &role["source"]), (&json!(null), &json!(source)));
}

#[test]
fn a_role_catalog_is_kept_small_enough_to_list() {
    use inspan::slots::validate_repo_config;
    let cfg = |v: Value| v.as_object().unwrap().clone();
    let many: serde_json::Map<String, Value> =
        (0..65).map(|i| (format!("r{i}"), json!({"description": "x", "side": "worker"}))).collect();
    assert_eq!(
        validate_repo_config(&cfg(json!({ "roles": many })), ".inspan.json"),
        [".inspan.json.roles: declares 65 roles; at most 64"]
    );
    let long = "a".repeat(65);
    let tags: Vec<String> = (0..17).map(|i| format!("t{i}")).collect();
    let problems = validate_repo_config(
        &cfg(json!({"roles": {
            long.clone(): {"description": "x", "side": "worker"},
            "a": {"description": "é".repeat(201), "side": "worker", "tier": long, "needs": tags},
            "b": {"description": "é".repeat(200), "side": "worker", "needs": ["a".repeat(65)]}
        }})),
        ".inspan.json",
    );
    let want = [
        format!(".inspan.json.roles.{}: a role name has at most 64 characters", "a".repeat(65)),
        ".inspan.json.roles.a.description: must be at most 200 characters".to_string(),
        ".inspan.json.roles.a.tier: a tier name has at most 64 characters".to_string(),
        ".inspan.json.roles.a.needs: lists 17 tags; at most 16".to_string(),
        ".inspan.json.roles.b.needs[0]: a capability tag has at most 64 characters".to_string(),
    ];
    assert_eq!(problems, want);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cli_lists_a_full_role_catalog_through_the_service() {
    let s = S::new("claudeAgent");
    let (port, _stop) = serve(&s).await;
    let roles: serde_json::Map<String, Value> = (0..64)
        .map(|i| {
            let needs: Vec<String> = (0..16).map(|t| format!("tag-{t}")).collect();
            (
                format!("role-{i:02}"),
                json!({"description": "é".repeat(200), "side": "reviewer", "tier": "senior", "needs": needs}),
            )
        })
        .collect();
    repo_config(&s.repo, json!({ "roles": roles }));
    s.config(json!({"profiles": {"docs": {"models": {"reviewer": {"model": "claude-haiku-5-5"}}}}}));
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home).args(["slots", "--json", "--port", &port.to_string(), "--repo"]).arg(&repo).output().unwrap()
    })
    .await
    .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_str(&text).unwrap();
    let listed: Vec<&str> = v["roles"].as_array().unwrap().iter().map(|r| r["role"].as_str().unwrap()).collect();
    let want: Vec<String> = (0..64).map(|i| format!("role-{i:02}")).collect();
    assert_eq!(listed, want);
    assert!(serde_json::to_string(&v["roles"]).unwrap().len() > 24_000);
    assert_eq!(v["roles"][63]["description"], "é".repeat(200));
    let unmet = &v["roles"][63]["profileProblems"][0];
    assert_eq!(unmet["profile"], "docs", "{}", v["roles"][63]);
    let problem = unmet["problem"].as_str().unwrap();
    assert!(problem.starts_with("needs tag-0, tag-1"), "{problem}");
    assert!(problem.ends_with("... (in full from wf.slot(\"role\", { profile: \"docs\" }))"), "{problem}");
}

#[tokio::test]
async fn a_role_lookup_in_a_set_aside_catalog_names_the_problem() {
    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    repo_config(
        &s.repo,
        json!({"roles": {"design": {"description": "x", "side": "worker"}, "judge": {"description": "x", "side": "both"}}}),
    );
    let out = s.run(Some(ME), "async () => wf.slot(\"role\", { role: \"design\" })", own(&claude)).await;
    assert!(out.is_error, "{}", out.text);
    assert!(
        out.text.contains(
            "wf.slot: no role \"design\"; no catalog loaded; config problems: .inspan.json.roles.judge.side: 'both' is not one of worker, reviewer"
        ),
        "{}",
        out.text
    );
}

fn art_config() -> inspan::config::Config {
    inspan::config::Config::from_value(json!({"pools": {
        "art": {"mixed": true, "members": [
            {"instanceId": "claude-2", "model": "claude-opus-5-5"},
            {"instanceId": "codex", "model": "gpt-6.2-sol", "capabilities": ["imagegen", "vision"]}
        ]},
        "plain": {"driver": "claudeAgent", "model": "claude-opus-5-5", "members": [{"instanceId": "claude-2"}]}
    }}))
    .unwrap()
}

fn art_providers(s: &S) {
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex", "codex", &["gpt-6.2-sol"]),
        provider("art", "codex", &["gpt-image-2"]),
    ]);
}

#[tokio::test]
async fn a_role_that_needs_imagegen_binds_only_to_a_generator() {
    let s = S::on("claude-2", art_config());
    art_providers(&s);
    let mine = s.home.join(".claude-2");
    repo_config(&s.repo, json!({"roles": role_catalog()}));
    let role = |name: &str| format!("async () => wf.slot(\"role\", {{ role: {name:?} }})");

    s.config(json!({"models": {"worker": [
        {"provider": "claude-2", "model": "claude-opus-5-5"},
        {"provider": "art", "model": "gpt-image-2"}
    ]}}));
    let design = s.call(&role("design"), own(&mine)).await;
    assert_eq!(
        (&design["source"], &design["modelSelection"]["model"]),
        (&json!("built-in tier"), &json!("claude-opus-5-5"))
    );
    let image = s.call(&role("image-gen"), own(&mine)).await;
    assert_eq!(image["chosen"], 1, "{image}");
    assert_eq!(image["modelSelection"], json!({"instanceId": "art", "model": "gpt-image-2"}));
    assert_eq!(image["chain"][0]["lacks"], json!(["imagegen"]));
    assert!(
        image["reason"]
            .as_str()
            .unwrap()
            .contains("skipped [0] claude-opus-5-5 on claude-2: claude-opus-5-5 lacks imagegen"),
        "{image}"
    );
    assert_eq!((&image["problem"], &image["needsProblem"]), (&json!(null), &json!(null)));
    let models = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(models["worker"]["chosen"], 0, "the plain worker slot is not filtered");

    s.config(json!({"models": {"worker": {"provider": "claude-2", "model": "claude-opus-5-5"}}}));
    let image = s.call(&role("image-gen"), own(&mine)).await;
    let want = "needs imagegen: claude-opus-5-5 lacks imagegen (it has tags vision, local-files, built in for the claude family)";
    assert_eq!((&image["problem"], &image["needsProblem"]), (&json!(want), &json!(want)));
    assert_eq!((&image["modelSelection"], &image["lacks"]), (&json!(null), &json!(["imagegen"])));
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let listed = all["roles"].as_array().unwrap().iter().find(|r| r["role"] == "image-gen").unwrap();
    assert_eq!((&listed["problem"], &listed["needsProblem"]), (&json!(want), &json!(want)));
    let design = all["roles"].as_array().unwrap().iter().find(|r| r["role"] == "design").unwrap();
    assert_eq!((&design["problem"], &design["needsProblem"]), (&json!(null), &json!(null)), "{design}");

    s.config(json!({"models": {"worker": [{"provider": "claude-2", "model": "claude-opus-5-5"}]}}));
    let image = s.call(&role("image-gen"), own(&mine)).await;
    assert_eq!((&image["chosen"], &image["modelSelection"]), (&json!(null), &json!(null)), "{image}");
    assert!(
        image["needsProblem"].as_str().unwrap().starts_with("needs imagegen: no worker candidate can run"),
        "{image}"
    );

    s.config(json!({"models": {"worker": {"pool": "plain"}}}));
    let image = s.call(&role("image-gen"), own(&mine)).await;
    assert_eq!(image["problem"], "needs imagegen: no member of pool plain has imagegen", "{image}");
    assert_eq!(image["modelSelection"], json!(null));

    s.config(json!({"models": {"worker": {"pool": "art"}}}));
    let image = s.call(&role("image-gen"), own(&mine)).await;
    assert_eq!(image["problem"], json!(null), "{image}");
    assert_eq!(
        image["modelSelection"],
        json!({"pool": "art", "needs": ["imagegen"],
               "pick": "wf.pick({ pool: \"art\", needs: [\"imagegen\"] }) gives the modelSelection"})
    );
    let picked = s.call("async () => wf.pick({ pool: \"art\", needs: [\"imagegen\"] })", own(&mine)).await;
    assert_eq!(picked["instanceId"], "codex", "{picked}");
    assert_eq!(picked["skipped"], json!([{"instanceId": "claude-2", "reason": "lacks imagegen"}]));
    let out = s.run(Some(ME), "async () => wf.pick({ pool: \"art\", needs: [\"video\"] })", own(&mine)).await;
    assert!(out.is_error && out.text.contains("pool art has no member with video"), "{}", out.text);
    let out = s.run(Some(ME), "async () => wf.pick({ pool: \"art\", needs: [\"no way\"] })", own(&mine)).await;
    assert!(out.is_error && out.text.contains("is not a capability tag"), "{}", out.text);

    s.config(json!({"models": {"worker": [{"pool": "art"}, {"provider": "art", "model": "gpt-image-2"}]}}));
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        inspan::fake::disabled_provider("codex", "codex"),
        provider("art", "codex", &["gpt-image-2"]),
    ]);
    let image = s.call(&role("image-gen"), own(&mine)).await;
    assert_eq!(image["chosen"], 1, "a pool whose only generator cannot run falls through: {image}");
    assert_eq!(image["modelSelection"]["instanceId"], "art");
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let listed = all["roles"].as_array().unwrap().iter().find(|r| r["role"] == "image-gen").unwrap();
    assert_eq!(
        (&listed["spec"], &listed["problem"]),
        (&json!({"provider": "art", "model": "gpt-image-2"}), &json!(null))
    );
    art_providers(&s);

    s.config(json!({"models": {"worker": {"pool": "art"}, "reviewer": {"provider": "codex", "model": "gpt-6.2-sol"}}}));
    let grade = s.call(&role("build-grade"), own(&mine)).await;
    assert_eq!((&grade["problem"], &grade["modelSelection"]["instanceId"]), (&json!(null), &json!("codex")), "{grade}");
}

#[tokio::test]
async fn a_reviewer_role_skips_a_pool_whose_only_generator_is_the_callers_family() {
    let config = inspan::config::Config::from_value(json!({"pools": {
        "draw": {"mixed": true, "members": [
            {"instanceId": "claude-2", "model": "claude-opus-5-5", "capabilities": ["imagegen"]},
            {"instanceId": "codex", "model": "gpt-6.2-sol"}
        ]}
    }}))
    .unwrap();
    let s = S::on("claude-2", config);
    art_providers(&s);
    let mine = s.home.join(".claude-2");
    let catalog =
        json!({"art-check": {"description": "Redraws to compare", "side": "reviewer", "needs": ["imagegen"]}});
    repo_config(&s.repo, json!({"roles": catalog}));
    s.config(json!({
        "models": {"reviewer": [{"pool": "draw"}, {"provider": "art", "model": "gpt-image-2"}]},
        "profiles": {"docs": {"models": {"reviewer": {"model": "claude-haiku-5-5"}}}}
    }));
    let check = s.call("async () => wf.slot(\"role\", { role: \"art-check\" })", own(&mine)).await;
    assert_eq!((&check["chosen"], &check["problem"]), (&json!(1), &json!(null)), "{check}");
    assert_eq!(check["modelSelection"], json!({"instanceId": "art", "model": "gpt-image-2"}));
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let listed = all["roles"].as_array().unwrap().iter().find(|r| r["role"] == "art-check").unwrap();
    assert_eq!(
        (&listed["spec"], &listed["problem"]),
        (&json!({"provider": "art", "model": "gpt-image-2"}), &json!(null)),
        "{listed}"
    );
    assert_eq!(
        listed["profileProblems"],
        json!([{"profile": "docs", "problem": "needs imagegen: claude-haiku-5-5 lacks imagegen (it has tags vision, local-files, built in for the claude family)"}])
    );

    s.config(json!({"models": {"reviewer": {"pool": "draw"}}}));
    let check = s.call("async () => wf.slot(\"role\", { role: \"art-check\" })", own(&mine)).await;
    let warning = check["warning"].as_str().unwrap_or_default().to_string();
    assert!(!warning.is_empty(), "the only generator is the caller's family: {check}");
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let listed = all["roles"].as_array().unwrap().iter().find(|r| r["role"] == "art-check").unwrap();
    assert!(listed["warning"].as_str().is_some_and(|w| !w.is_empty()), "wf.slots agrees with wf.slot: {listed}");
}

#[test]
fn an_offline_reviewer_role_still_avoids_the_workers_family() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    repo_config(&repo, json!({"roles": role_catalog()}));
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    let models = json!({"models": {
        "worker": {"model": "gpt-6.2-sol"},
        "reviewer": [{"model": "gpt-6.2-sol"}, {"model": "claude-opus-5-5"}]
    }});
    std::fs::write(&cfg, models.to_string()).unwrap();
    let out = inspan(home.path()).args(["slots", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["models"]["reviewer"]["spec"]["model"], "claude-opus-5-5", "{v}");
    let judge = v["roles"].as_array().unwrap().iter().find(|r| r["role"] == "blind-judge").unwrap();
    assert_eq!(judge["spec"]["model"], "claude-opus-5-5", "{judge}");
}

#[tokio::test]
async fn an_unset_reviewer_cannot_promise_a_role_its_needs() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    repo_config(&s.repo, json!({"roles": role_catalog()}));
    let judge = s.call("async () => wf.slot(\"role\", { role: \"blind-judge\" })", own(&mine)).await;
    assert_eq!(judge["spec"], json!(null));
    assert!(judge["needsProblem"].as_str().unwrap().starts_with("needs vision: models.reviewer is unset"), "{judge}");
}

#[test]
fn doctor_flags_a_configured_side_that_cannot_meet_a_roles_needs() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    repo_config(&repo, json!({"roles": role_catalog()}));

    let (code, v) = doctor_json(home.path(), &repo);
    assert_eq!((code, &v["problems"]), (Some(0), &json!([])), "a bare machine still passes: {v}");
    let warnings: Vec<&str> = v["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(
        warnings.contains(
            &"role image-gen: needs imagegen: claude-opus-5-5 lacks imagegen (it has tags vision, local-files, built in for the claude family)"
        ),
        "{warnings:?}"
    );
    assert!(warnings.iter().any(|w| w.starts_with("role blind-judge: needs vision: models.reviewer is unset")));
    assert!(!warnings.iter().any(|w| w.starts_with("role design:")), "{warnings:?}");

    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(&cfg, json!({"models": {"worker": {"model": "claude-sonnet-5-5"}}}).to_string()).unwrap();
    let (code, v) = doctor_json(home.path(), &repo);
    assert_eq!(code, Some(1), "{v}");
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(
        problems,
        [
            "role image-gen: needs imagegen: claude-sonnet-5-5 lacks imagegen (it has tags vision, local-files, built in for the claude family)"
        ]
    );
    let out = inspan(home.path()).args(["slots", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains(
            "role image-gen: worker side, needs imagegen; models.worker: claude-sonnet-5-5 - PROBLEM: needs imagegen"
        ),
        "{text}"
    );

    let tags = json!({"capabilities": {"models": {"claude-sonnet-5-5": ["vision", "imagegen"]}}});
    std::fs::write(home.path().join("none.json"), tags.to_string()).unwrap();
    let (code, v) = doctor_json(home.path(), &repo);
    assert_eq!((code, &v["problems"]), (Some(0), &json!([])), "{v}");

    let docs = json!({"models": {"worker": {"model": "claude-sonnet-5-5"}},
                      "profiles": {"docs": {"models": {"worker": {"model": "claude-haiku-5-5"}}}}});
    std::fs::write(&cfg, docs.to_string()).unwrap();
    let (code, v) = doctor_json(home.path(), &repo);
    assert_eq!(code, Some(1), "{v}");
    let problems: Vec<&str> = v["problems"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(
        problems,
        [
            "role image-gen under profile docs: needs imagegen: claude-haiku-5-5 lacks imagegen (it has tags vision, local-files, built in for the claude family)"
        ]
    );
}

#[tokio::test]
async fn a_tiered_role_takes_the_built_in_default_until_a_one_line_edit_changes_it() {
    let s = S::new("claude-2");
    if !set_origin(&s.repo, "git@github.com:acme/widgets.git") {
        return;
    }
    art_providers(&s);
    let mine = s.home.join(".claude-2");
    repo_config(&s.repo, json!({"roles": role_catalog()}));
    let design = || s.call("async () => wf.slot(\"role\", { role: \"design\" })", own(&mine));

    let bare = design().await;
    assert_eq!(
        (&bare["source"], &bare["via"], &bare["binding"], &bare["info"]),
        (&json!("built-in tier"), &json!("tiers.senior"), &json!(null), &json!([])),
        "{bare}"
    );
    assert_eq!(bare["spec"], json!({"provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"}));
    assert_eq!(bare["modelSelection"]["model"], "claude-opus-5-5", "{bare}");

    s.config(json!({"tiers": {"Senior": {"provider": "codex", "model": "gpt-6.2-sol"}}}));
    let tiered = design().await;
    assert_eq!((&tiered["source"], &tiered["via"]), (&json!("user tier"), &json!("tiers.senior")), "{tiered}");
    assert_eq!(tiered["modelSelection"], json!({"instanceId": "codex", "model": "gpt-6.2-sol"}));

    s.config(json!({
        "tiers": {"senior": {"provider": "codex", "model": "gpt-6.2-sol"}},
        "repos": {"acme/widgets": {"roles": {"Design": {"provider": "claude-2", "model": "claude-opus-5-5"}}}}
    }));
    let bound = design().await;
    assert_eq!(
        (&bound["source"], &bound["via"], &bound["binding"]),
        (&json!("role binding"), &json!("roles.design"), &json!({"provider": "claude-2", "model": "claude-opus-5-5"})),
        "{bound}"
    );
    assert_eq!(bound["modelSelection"], json!({"instanceId": "claude-2", "model": "claude-opus-5-5"}));

    s.config(json!({
        "tiers": {"senior": {"provider": "codex", "model": "gpt-6.2-sol"}},
        "repos": {"acme/widgets": {"roles": {
            "design": {"tier": "fast"},
            "image-gen": [
                {"pool": "gone"},
                {"provider": "codex", "model": "gpt-0"},
                {"provider": "claude-2", "model": "claude-opus-5-5"},
                {"provider": "art", "model": "gpt-image-2"}
            ],
            "build-grade": {"pool": "team"},
            "blind-judge": {"tier": "senior"},
            "scout": {"model": "claude-opus-5-5"}
        }}}
    }));
    let fast = design().await;
    assert_eq!(
        (&fast["source"], &fast["via"], &fast["binding"]),
        (&json!("built-in tier"), &json!("tiers.fast"), &json!({"tier": "fast"})),
        "{fast}"
    );
    assert!(
        fast["problem"].as_str().is_some_and(|p| p.contains("claude-haiku-5-5")),
        "a model the user chose is never skipped: {fast}"
    );
    assert_eq!(fast["modelSelection"], json!(null));

    let image = s.call("async () => wf.slot(\"role\", { role: \"image-gen\" })", own(&mine)).await;
    assert_eq!((&image["source"], &image["chosen"]), (&json!("role binding"), &json!(3)), "{image}");
    assert_eq!(image["modelSelection"], json!({"instanceId": "art", "model": "gpt-image-2"}));
    assert_eq!(image["chain"][2]["lacks"], json!(["imagegen"]), "a binding meets the role's needs too: {image}");

    let grade = s.call("async () => wf.slot(\"role\", { role: \"build-grade\" })", own(&mine)).await;
    assert_eq!(
        (&grade["problem"], &grade["modelSelection"]),
        (&json!("pool team is not in inspan's config"), &json!(null)),
        "{grade}"
    );

    let judge = s.call("async () => wf.slot(\"role\", { role: \"blind-judge\" })", own(&mine)).await;
    assert_eq!(
        (&judge["source"], &judge["via"], &judge["spec"]["model"]),
        (&json!("user tier"), &json!("tiers.senior"), &json!("gpt-6.2-sol")),
        "{judge}"
    );
    let unused = "config.json.repos[\"acme/widgets\"].roles.scout: .inspan.json declares no role 'scout', so this binding is unused";
    assert!(judge["warnings"].as_array().unwrap().contains(&json!(unused)), "{judge}");

    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let listed: Vec<(&str, &str)> = all["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["role"].as_str().unwrap(), r["via"].as_str().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            ("design", "tiers.fast"),
            ("build-grade", "roles.build-grade"),
            ("image-gen", "roles.image-gen"),
            ("blind-judge", "tiers.senior")
        ]
    );
    assert_eq!(all["roles"][0]["binding"], json!({"tier": "fast"}));
    let listed_image = &all["roles"][2];
    assert_eq!(
        (&listed_image["spec"], &listed_image["chosen"]),
        (&json!({"provider": "art", "model": "gpt-image-2"}), &json!(3)),
        "the list settles pools and needs as the lookup does: {listed_image}"
    );
    assert_eq!(listed_image["chain"][0], json!({"spec": {"pool": "gone"}}));
    assert_eq!(all["roles"][1]["problem"], "pool team is not in inspan's config");

    s.config(json!({"repos": {"acme/widgets": {"roles": {"image-gen": [{"pool": "gone"}, {"provider": "codex", "model": "gpt-0"}]}}}}));
    let none = s.call("async () => wf.slot(\"role\", { role: \"image-gen\" })", own(&mine)).await;
    assert_eq!(
        (&none["spec"], &none["chosen"], &none["modelSelection"]),
        (&json!(null), &json!(null), &json!(null)),
        "{none}"
    );
    assert!(
        none["problem"].as_str().is_some_and(|p| p.starts_with("no role.image-gen candidate can run: [0] pool gone")),
        "{none}"
    );
    assert!(all["roles"][0]["problem"].as_str().is_some_and(|p| p.contains("claude-haiku-5-5")), "{all}");
    assert!(all["warnings"].as_array().unwrap().contains(&json!(unused)), "{}", all["warnings"]);

    s.config(json!({"models": {"worker": {"provider": "art", "model": "gpt-image-2"}}}));
    repo_config(
        &s.repo,
        json!({"roles": {"cover": {"description": "x", "side": "worker", "tier": "senior", "needs": ["imagegen"]}}}),
    );
    let cover = s.call("async () => wf.slot(\"role\", { role: \"cover\" })", own(&mine)).await;
    assert_eq!(
        (&cover["via"], &cover["modelSelection"]["model"]),
        (&json!("models.worker"), &json!("gpt-image-2")),
        "{cover}"
    );
    assert!(
        cover["info"][0]
            .as_str()
            .is_some_and(|i| i.contains("tier senior cannot run (needs imagegen: claude-opus-5-5 lacks imagegen")),
        "a built-in default that lacks a need falls through: {cover}"
    );
}

#[test]
fn tiers_and_role_bindings_are_checked() {
    use inspan::slots::{validate_config, validate_repo_config};
    let cfg = |v: Value| v.as_object().unwrap().clone();
    let good = json!({
        "tiers": {"senior": {"pool": "claude"}, "mid": {"model": "claude-sonnet-5-5"}, "edge": [{"model": "a"}, {"pool": "b"}]},
        "repos": {"acme/widgets": {"roles": {
            "design": {"tier": "edge"}, "grade": {"tier": "FAST"}, "art": {"provider": "codex", "model": "x"},
            "judge": [{"pool": "p"}, {"model": "m", "effort": "low"}]
        }}}
    });
    assert_eq!(validate_config(&cfg(good), "workflow.json"), Vec::<String>::new());

    let problems = validate_config(
        &cfg(json!({
            "tiers": {"bad name": {"model": "a"}, "x": [], "y": {"pool": "p", "model": "m"}, "Y": "claude", "z": null},
            "repos": {"acme/widgets": {"roles": {
                "worker": {"model": "a"},
                "a": {"tier": "nope"},
                "b": {"tier": "mid", "model": "m"},
                "c": {"tier": 3},
                "d": null,
                "e": {"effort": "high"}
            }}}
        })),
        "workflow.json",
    );
    let want = [
        "workflow.json.tiers.bad name: 'bad name' is not a tier name (letters, digits, `-`, `_`, `.`)",
        "workflow.json.tiers.x: list at least one model or pool",
        "workflow.json.tiers.y: a pool sets the model and effort, so pool stands alone",
        "workflow.json.tiers.Y: duplicate tier 'Y' (names ignore case)",
        "workflow.json.tiers.Y: must be an object with model, and optionally effort and provider, or with pool alone",
        "workflow.json.tiers.z: must be an object with model, and optionally effort and provider, or with pool alone",
        "workflow.json.repos[\"acme/widgets\"].roles.worker: 'worker' is a built-in model role; set it under models",
        "workflow.json.repos[\"acme/widgets\"].roles.a.tier: 'nope' names no tier; tiers are bad name, x, y, z, senior, mid, fast",
        "workflow.json.repos[\"acme/widgets\"].roles.b: a tier binding names the tier alone",
        "workflow.json.repos[\"acme/widgets\"].roles.c.tier: must be a tier name",
        "workflow.json.repos[\"acme/widgets\"].roles.d: must be an object with model, and optionally effort and provider, or with pool alone",
        "workflow.json.repos[\"acme/widgets\"].roles.e: needs model or pool",
    ];
    assert_eq!(problems, want);
    assert_eq!(
        validate_config(&cfg(json!({"tiers": []})), "workflow.json"),
        ["workflow.json.tiers: must be an object keyed by tier name"]
    );
    assert_eq!(
        validate_repo_config(&cfg(json!({"tiers": {"senior": {"model": "a"}}})), ".inspan.json"),
        [
            ".inspan.json.tiers: tiers name models, so they belong in the user config (workflow.json); a repository names a role's tier in its catalog"
        ]
    );
}

#[test]
fn doctor_reports_a_bound_role_that_cannot_run_and_an_unused_binding() {
    let eff = json!({
        "models": {},
        "roles": [
            {"role": "design", "via": "roles.design", "source": "role binding", "problem": "T3 offers no enabled provider with model x"},
            {"role": "grade", "via": "tiers.mid", "source": "built-in tier", "binding": {"tier": "mid"}, "problem": "nope"},
            {"role": "art", "via": "models.worker", "source": "user", "problem": "models.worker cannot run; its problem says why"}
        ]
    });
    let (problems, _) = inspan::slots::doctor_eff(Vec::new(), &eff);
    let pooled = json!({"roles": [
        {"role": "art", "via": "roles.art", "spec": {"pool": "gone"}},
        {"role": "list", "via": "tiers.mid", "spec": {"model": "m"}, "chain": [{"spec": {"model": "m"}}, {"spec": {"pool": "lost"}}]},
        {"role": "side", "via": "models.worker", "spec": {"pool": "gone"}}
    ]});
    let cfg = inspan::config::Config::from_value(json!({})).unwrap();
    assert_eq!(
        inspan::doctor::pools(&pooled, Some(&cfg)).problems,
        ["role art: pool gone is not in inspan's config", "role list[1]: pool lost is not in inspan's config"]
    );
    let chained = json!({"roles": [
        {"role": "list", "via": "tiers.mid", "chosen": 1, "chain": [{"spec": {"model": "m"}, "problem": "gone"}, {"spec": {"model": "n"}}]},
        {"role": "none", "via": "roles.none", "chosen": null, "problem": "no role.none candidate can run: [0] pool p: pool p is not in inspan's config",
         "chain": [{"spec": {"pool": "p"}}, {"spec": {"model": "x"}, "problem": "effort max is not offered"}]}
    ]});
    assert_eq!(
        inspan::slots::doctor_eff(Vec::new(), &chained).0,
        [
            "role list[0] m: gone",
            "role none[1] x: effort max is not offered",
            "role none (roles.none): no role.none candidate can run: [0] pool p: pool p is not in inspan's config"
        ]
    );
    assert_eq!(
        problems,
        ["role design (roles.design): T3 offers no enabled provider with model x", "role grade (tiers.mid): nope"]
    );

    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    if !set_origin(&repo, "git@github.com:acme/widgets.git") {
        return;
    }
    repo_config(&repo, json!({"roles": role_catalog()}));
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    let user = json!({"tiers": {"mid": {"model": "claude-opus-5-5"}},
                      "repos": {"acme/widgets": {"roles": {"image-gen": {"tier": "mid"}, "scout": {"tier": "senior"}}}}});
    std::fs::write(&cfg, user.to_string()).unwrap();
    let (code, v) = doctor_json(home.path(), &repo);
    let lacks = "role image-gen (tiers.mid): needs imagegen: claude-opus-5-5 lacks imagegen (it has tags vision, local-files, built in for the claude family)";
    assert_eq!((code, &v["problems"]), (Some(1), &json!([lacks])), "a bound role's needs are a problem, once: {v}");
    assert!(!v["warnings"].to_string().contains("role image-gen"), "{v}");
    let warned = "config.json.repos[\"acme/widgets\"].roles.scout: .inspan.json declares no role 'scout', so this binding is unused";
    assert!(v["warnings"].as_array().unwrap().contains(&json!(warned)), "{}", v["warnings"]);
    assert_eq!(v["info"], json!(["role blind-judge: no binding, so it resolves through models.reviewer"]));
    let roles = v["settings"]["roles"].as_array().unwrap();
    assert_eq!(
        (&roles[1]["source"], &roles[1]["spec"]["model"], &roles[2]["binding"], &roles[2]["via"]),
        (&json!("user tier"), &json!("claude-opus-5-5"), &json!({"tier": "mid"}), &json!("tiers.mid"))
    );

    let out = inspan(home.path()).args(["slots", "--no-t3", "--repo"]).arg(&repo).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("role image-gen: worker side, needs imagegen; tiers.mid: claude-opus-5-5"), "{text}");
    assert!(text.contains(&format!("warn: {warned}")), "{text}");
}

#[tokio::test]
async fn a_bound_list_moves_past_a_pool_whose_only_capable_member_cannot_run() {
    let s = S::on("claude-2", art_config());
    if !set_origin(&s.repo, "git@github.com:acme/widgets.git") {
        return;
    }
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        inspan::fake::disabled_provider("codex", "codex"),
        provider("art", "codex", &["gpt-image-2"]),
    ]);
    let mine = s.home.join(".claude-2");
    repo_config(&s.repo, json!({"roles": role_catalog()}));
    s.config(json!({"repos": {"acme/widgets": {"roles": {
        "image-gen": [{"pool": "art"}, {"provider": "art", "model": "gpt-image-2"}]
    }}}}));
    let image = s.call("async () => wf.slot(\"role\", { role: \"image-gen\" })", own(&mine)).await;
    assert_eq!((&image["source"], &image["chosen"]), (&json!("role binding"), &json!(1)), "{image}");
    assert_eq!(image["modelSelection"], json!({"instanceId": "art", "model": "gpt-image-2"}));
    assert_eq!(image["chain"][0]["lacks"], json!(["imagegen"]), "{image}");
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let listed = all["roles"].as_array().unwrap().iter().find(|r| r["role"] == "image-gen").unwrap();
    assert_eq!(
        (&listed["chosen"], &listed["spec"]),
        (&json!(1), &json!({"provider": "art", "model": "gpt-image-2"})),
        "{listed}"
    );
}

#[test]
fn an_offline_listing_rechooses_a_bound_list_by_its_needs() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    if !set_origin(&repo, "git@github.com:acme/widgets.git") {
        return;
    }
    repo_config(&repo, json!({"roles": role_catalog()}));
    let cfg = home.path().join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    let user = json!({"repos": {"acme/widgets": {"roles": {
        "image-gen": [{"model": "claude-opus-5-5"}, {"pool": "art"}, {"model": "gpt-image-2"}]
    }}}});
    std::fs::write(&cfg, user.to_string()).unwrap();
    let out = inspan(home.path()).args(["slots", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let image = v["roles"].as_array().unwrap().iter().find(|r| r["role"] == "image-gen").unwrap();
    assert_eq!((&image["chosen"], &image["spec"]["model"]), (&json!(2), &json!("gpt-image-2")), "{image}");

    let pools =
        json!({"pools": {"art": {"driver": "codex", "model": "gpt-image-2", "members": [{"instanceId": "art"}]}}});
    std::fs::write(home.path().join("none.json"), pools.to_string()).unwrap();
    let out = inspan(home.path()).args(["slots", "--no-t3", "--json", "--repo"]).arg(&repo).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let image = v["roles"].as_array().unwrap().iter().find(|r| r["role"] == "image-gen").unwrap();
    assert_eq!((&image["chosen"], &image["spec"]["pool"]), (&json!(1), &json!("art")), "{image}");
}

#[tokio::test]
async fn a_bound_list_returns_the_pool_it_chose_even_if_usage_changes_on_the_next_probe() {
    use inspan::usage::{Readings, Usage, UsageSource};
    use std::sync::atomic::{AtomicBool, Ordering};

    struct LastCredit(AtomicBool);

    impl UsageSource for LastCredit {
        fn usage<'a>(&'a self, ids: &'a [String]) -> inspan::t3::BoxFut<'a, anyhow::Result<Readings>> {
            Box::pin(async move {
                let mut readings = Readings::default();
                if ids == ["codex"] && self.0.swap(true, Ordering::SeqCst) {
                    readings.usage.insert("codex".into(), Usage { left: 0.0, resets_at: None });
                }
                Ok(readings)
            })
        }
    }

    let s = S::on("claude-2", art_config());
    if !set_origin(&s.repo, "git@github.com:acme/widgets.git") {
        return;
    }
    art_providers(&s);
    s.h.app.wf.set_usage_source(Some(std::sync::Arc::new(LastCredit(AtomicBool::new(false)))));
    repo_config(&s.repo, json!({"roles": role_catalog()}));
    s.config(json!({"repos": {"acme/widgets": {"roles": {
        "image-gen": [{"pool": "art"}, {"provider": "art", "model": "gpt-image-2"}]
    }}}}));
    let mine = s.home.join(".claude-2");
    let role = r#"async () => wf.slot("role", { role: "image-gen" })"#;
    let first = s.call(role, own(&mine)).await;
    assert_eq!(first["chosen"], 0, "{first}");
    assert_eq!(first["modelSelection"]["pool"], "art", "{first}");
    assert_eq!(first["modelSelection"]["needs"], json!(["imagegen"]));
    let next = s.call(role, own(&mine)).await;
    assert_eq!(next["chosen"], 1, "{next}");
    assert_eq!(next["modelSelection"]["model"], "gpt-image-2", "{next}");
}

#[tokio::test]
async fn a_bound_pool_out_of_quota_does_not_report_missing_tags() {
    let s = S::on("claude-2", art_config());
    if !set_origin(&s.repo, "git@github.com:acme/widgets.git") {
        return;
    }
    art_providers(&s);
    let usage = std::sync::Arc::new(inspan::fake::FakeUsage::default());
    usage.set("codex", 0.0, None);
    usage.set("claude-2", 0.0, None);
    s.h.app.wf.set_usage_source(Some(usage));
    repo_config(&s.repo, json!({"roles": role_catalog()}));
    s.config(json!({"repos": {"acme/widgets": {"roles": {"image-gen": {"pool": "art"}}}}}));
    let mine = s.home.join(".claude-2");
    let image = s.call(r#"async () => wf.slot("role", { role: "image-gen" })"#, own(&mine)).await;
    assert!(image["modelSelection"].is_null(), "{image}");
    assert!(image["lacks"].is_null() && image["needsProblem"].is_null(), "{image}");
    assert!(image["problem"].as_str().unwrap().contains("has no usage left"), "{image}");
    let all = s.call("async () => wf.slots()", own(&mine)).await;
    let listed = all["roles"].as_array().unwrap().iter().find(|r| r["role"] == "image-gen").unwrap();
    assert_eq!(listed["problem"], image["problem"], "{listed}");
    assert!(listed["needsProblem"].is_null(), "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cli_lists_an_oversized_role_and_large_models_chain_through_the_service() {
    let s = S::new("claudeAgent");
    assert!(set_origin(&s.repo, "git@github.com:acme/widgets.git"), "git fixture setup failed");
    let model_names: Vec<String> =
        (0..140).map(|i| format!("claude-fallback-candidate-model-identifier-{}-{i:03}", "x".repeat(120))).collect();
    let mut offered: Vec<&str> = vec!["claude-opus-5-5"];
    offered.extend(model_names.iter().map(String::as_str));
    s.h.fake.set_providers(vec![provider("claudeAgent", "claudeAgent", &offered)]);
    let (port, _stop) = serve(&s).await;
    repo_config(&s.repo, json!({"roles": {"designer": {"description": "Large fallback role", "side": "worker"}}}));
    let mut chain: Vec<Value> = model_names.iter().map(|m| json!({"provider": "claudeAgent", "model": m})).collect();
    chain.push(json!({"provider": "claudeAgent", "model": "claude-opus-5-5"}));
    s.config(json!({
        "review": null,
        "models": {"worker": chain},
        "repos": {"acme/widgets": {"roles": {"designer": chain}}}
    }));

    let (home, repo) = (s.home.clone(), s.repo.clone());
    let slots_out = tokio::task::spawn_blocking(move || {
        inspan(&home).args(["slots", "--json", "--port", &port.to_string(), "--repo"]).arg(&repo).output().unwrap()
    })
    .await
    .unwrap();
    let slots_text = String::from_utf8_lossy(&slots_out.stdout);
    assert!(slots_out.status.success(), "{slots_text}{}", String::from_utf8_lossy(&slots_out.stderr));
    let v: Value = serde_json::from_str(&slots_text).unwrap();
    let designer = v["roles"].as_array().unwrap().iter().find(|r| r["role"] == "designer").unwrap();
    assert!(
        serde_json::to_string(designer).unwrap().len() > 24_000,
        "single role entry must exceed the 24,000-byte execute cap"
    );
    assert!(
        serde_json::to_string(&v["models"]).unwrap().len() > 24_000,
        "models slot must exceed the 24,000-byte execute cap"
    );
    assert_eq!(designer["chosen"], 0, "{designer}");
    assert_eq!(designer["spec"]["model"], model_names[0], "{designer}");
    assert_eq!(designer["chain"].as_array().unwrap().len(), 141);
    assert_eq!(v["models"]["worker"]["chosen"], 0);
    assert_eq!(v["models"]["worker"]["spec"]["model"], model_names[0]);
    assert_eq!(v["models"]["worker"]["chain"].as_array().unwrap().len(), 141);

    let (home, repo) = (s.home.clone(), s.repo.clone());
    let doctor_json_out = tokio::task::spawn_blocking(move || {
        inspan(&home).args(["doctor", "--json", "--port", &port.to_string(), "--repo"]).arg(&repo).output().unwrap()
    })
    .await
    .unwrap();
    let doctor_json_text = String::from_utf8_lossy(&doctor_json_out.stdout);
    assert!(doctor_json_out.status.success(), "{doctor_json_text}{}", String::from_utf8_lossy(&doctor_json_out.stderr));
    let doc: Value = serde_json::from_str(&doctor_json_text).unwrap();
    assert_eq!(doc["problems"], json!([]), "{doc}");
    let doc_designer = doc["settings"]["roles"].as_array().unwrap().iter().find(|r| r["role"] == "designer").unwrap();
    assert!(serde_json::to_string(doc_designer).unwrap().len() > 24_000);
    assert_eq!(doc_designer["chosen"], 0);
    assert_eq!(doc_designer["chain"].as_array().unwrap().len(), 141);
    assert_eq!(doc["settings"]["models"]["worker"]["chosen"], 0);
    assert_eq!(doc["settings"]["models"]["worker"]["chain"].as_array().unwrap().len(), 141);

    let (home, repo) = (s.home.clone(), s.repo.clone());
    let doctor_out = tokio::task::spawn_blocking(move || {
        inspan(&home).args(["doctor", "--port", &port.to_string(), "--repo"]).arg(&repo).output().unwrap()
    })
    .await
    .unwrap();
    let doctor_text = String::from_utf8_lossy(&doctor_out.stdout);
    assert!(doctor_out.status.success(), "{doctor_text}{}", String::from_utf8_lossy(&doctor_out.stderr));
    assert!(doctor_text.contains("role designer:"), "{doctor_text}");
    assert!(doctor_text.contains(&model_names[0]), "{doctor_text}");
    assert!(!doctor_text.contains("cut its answer"), "{doctor_text}");
    assert!(doctor_text.contains("doctor: ok"), "{doctor_text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn inspan_slots_forwards_caller_headers_and_falls_back_on_an_older_service() {
    use axum::extract::State;
    use axum::response::IntoResponse;
    use axum::routing::post;
    use std::sync::{Arc, Mutex};

    let s = S::new("claude-2");
    s.thread("mcp:other", "claude-3");
    let (port, _stop) = serve(&s).await;

    // Own thread forwards CLAUDE_CONFIG_DIR through POST /slots.
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home)
            .args(["slots", "--json", "--port", &port.to_string(), "--repo"])
            .arg(&repo)
            .env("T3CODE_THREAD_ID", ME)
            .env("CLAUDE_CONFIG_DIR", home.join("from-slots"))
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["context"]["claudeDir"], s.home.join("from-slots").to_string_lossy().as_ref());
    assert_eq!(v["context"]["folderFrom"], "reported");

    // Passing another --thread must not leak this shell's config folder.
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home)
            .args(["slots", "--json", "--port", &port.to_string(), "--thread", "mcp:other", "--repo"])
            .arg(&repo)
            .env("T3CODE_THREAD_ID", ME)
            .env("CLAUDE_CONFIG_DIR", home.join("not-yours"))
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["context"]["folderFrom"], "default");
    assert!(s.h.app.store.instance_folder("claude-3").unwrap().is_none());

    // An explicitly empty --thread also withholds this shell's config folder.
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home)
            .args(["slots", "--json", "--port", &port.to_string(), "--thread", "", "--repo"])
            .arg(&repo)
            .env("CLAUDE_CONFIG_DIR", home.join("not-yours"))
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["context"]["folderFrom"], "default");

    // Unknown --profile surfaces the service error cleanly without falling back.
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home)
            .args(["slots", "--json", "--port", &port.to_string(), "--profile", "nope", "--repo"])
            .arg(&repo)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no profile"), "{stderr}");

    // Older service without POST /slots (returns 404): CLI falls back to /mcp execute.
    let mode = Arc::new(Mutex::new("legacy_ok"));
    let m = mode.clone();
    let app = axum::Router::new()
        .route(
            "/mcp",
            post(|State(mode): State<Arc<Mutex<&'static str>>>, body: axum::body::Bytes| async move {
                let req: Value = serde_json::from_slice(&body).unwrap();
                let code = req["params"]["arguments"]["code"].as_str().unwrap_or_default();
                let cur = *mode.lock().unwrap();
                let (is_error, text) = match cur {
                    "legacy_ok" if code.contains("v.roles =") => (
                        false,
                        json!({"result": {"repo": "/legacy", "roles": 1, "problems": [], "warnings": []}}).to_string(),
                    ),
                    "legacy_ok" => (false, json!({"result": [{"role": "legacy-role", "side": "worker"}]}).to_string()),
                    "no_wf_slots" => (true, "TypeError: wf.slots is not a function".to_string()),
                    "truncated" => {
                        (false, json!({"result": {}, "truncated": "--- TRUNCATED --- over the 24000 cap"}).to_string())
                    }
                    "profile_error" => (
                        true,
                        "wf.slots: no profile \"the service cut its answer\"; no profiles are configured".to_string(),
                    ),
                    _ => unreachable!(),
                };
                axum::Json(json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": {"isError": is_error, "content": [{"type": "text", "text": text}]}
                }))
                .into_response()
            }),
        )
        .with_state(m);
    let (listener, addr) = inspan::server::bind(0).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await
            .unwrap();
    });
    let old_port = addr.port();

    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home).args(["slots", "--json", "--port", &old_port.to_string(), "--repo"]).arg(&repo).output().unwrap()
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["roles"][0]["role"], "legacy-role", "{v}");

    *mode.lock().unwrap() = "no_wf_slots";
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home).args(["slots", "--json", "--port", &old_port.to_string(), "--repo"]).arg(&repo).output().unwrap()
    })
    .await
    .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("is older than this inspan and has no wf.slots"), "{stderr}");

    *mode.lock().unwrap() = "truncated";
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home).args(["slots", "--json", "--port", &old_port.to_string(), "--repo"]).arg(&repo).output().unwrap()
    })
    .await
    .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("is older than this inspan and cut its slots answer"), "{stderr}");

    *mode.lock().unwrap() = "profile_error";
    let (home, repo) = (s.home.clone(), s.repo.clone());
    let out = tokio::task::spawn_blocking(move || {
        inspan(&home)
            .args([
                "slots",
                "--json",
                "--port",
                &old_port.to_string(),
                "--profile",
                "the service cut its answer",
                "--repo",
            ])
            .arg(&repo)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no profile"), "{stderr}");
    assert!(!stderr.contains("cut its slots answer"), "{stderr}");

    let _ = tx.send(());
}

#[tokio::test]
async fn bounded_skill_scan_preserves_resolution_across_all_slot_methods() {
    let make = |body: &str| {
        let s = S::new("claudeAgent");
        let claude = s.home.join(".claude");
        let write_skill = |base: &Path, name: &str, inline: bool| {
            let d = base.join(name);
            std::fs::create_dir_all(&d).unwrap();
            let extra = if inline { "disable-model-invocation: true\n" } else { "" };
            std::fs::write(d.join("SKILL.md"), format!("---\nname: {name}\ndescription: test\n{extra}---\n\n{body}\n"))
                .unwrap();
        };
        write_skill(&claude.join("skills"), "review-loop", false);
        write_skill(&claude.join("skills"), "shadow", false);
        write_skill(&s.home.join(".agents/skills"), "shadow", true);
        write_skill(&s.repo.join(".claude/skills"), "unslop", true);
        write_skill(&s.home.join(".agents/skills"), "reauth", false);
        install_plugin(&claude, "acme-tools", "voice");
        let plugin_md = claude.join("plugins/cache/acme/acme-tools/1.0.0/skills/voice/SKILL.md");
        std::fs::write(&plugin_md, format!("---\nname: voice\ndescription: test\n---\n\n{body}\n")).unwrap();
        s.config(json!({
            "review": "review-loop",
            "passes": ["unslop", "shadow", "acme-tools:voice"],
            "credentials": [{"match": "token expired", "skill": "reauth"}],
        }));
        s
    };

    let small = make("Short body.");
    let big_body = "x".repeat(inspan::slots::SKILL_PREFIX_BYTES + 128 * 1024);
    let large = make(&big_body);

    let strip_roots = |mut v: Value, root: &Path| {
        let s = v.to_string().replace(&root.to_string_lossy().into_owned(), "<ROOT>");
        v = serde_json::from_str(&s).unwrap();
        v
    };

    for code in [
        r#"async () => wf.slots()"#,
        r#"async () => wf.slot("review")"#,
        r#"async () => wf.slot("passes")"#,
        r#"async () => wf.renewal({ output: "token expired" })"#,
        r#"async () => wf.skill({ name: "shadow" })"#,
        r#"async () => wf.skill({ name: "unslop" })"#,
        r#"async () => wf.skill({ name: "acme-tools:voice" })"#,
    ] {
        let a = strip_roots(small.call(code, own(&small.home.join(".claude"))).await, small.h.dir.path());
        let b = strip_roots(large.call(code, own(&large.home.join(".claude"))).await, large.h.dir.path());
        assert_eq!(a, b, "resolution differed for {code}");
    }
}

#[tokio::test]
async fn expired_execute_deadline_aborts_slot_and_skill_scans_without_caching() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    let s = S::new("claudeAgent");
    let claude = s.home.join(".claude");
    skill(&claude.join("skills"), "pr", false);
    skill(&claude.join("skills"), "reauth", false);
    s.config(json!({
        "passes": ["pr"],
        "credentials": [{"match": "401", "skill": "reauth"}],
    }));
    let rep = own(&claude);
    let past = Instant::now() - Duration::from_secs(1);

    for (method, args) in [
        ("slots", json!({})),
        ("slot", json!({"name": "passes"})),
        ("renewal", json!({"output": "401"})),
        ("skill", json!({"name": "pr"})),
    ] {
        let err = inspan::sandbox::with_deadline(past, s.h.app.wf.slot_call(method, Some(ME), &rep, args))
            .await
            .expect_err(&format!("wf.{method} should fail once deadline has passed"));
        assert!(err.to_string().contains("timed out"), "wf.{method}: {err:#}");
    }

    let key = "project:proj:widgets|claudeAgent";
    assert!(
        s.h.app.store.slot_resolution(key).unwrap().is_none(),
        "a timed-out scan must not write a partial resolution to the store"
    );

    // End-to-end through sandbox::run: verify the host is entered with the call deadline, and a
    // scan running with that deadline after it expires aborts cleanly and leaves the cache empty.
    struct WfSlotHost {
        wf: Arc<inspan::wf::Wf>,
        rep: Reported,
        entered: Arc<AtomicBool>,
        observed: Arc<Mutex<Option<Instant>>>,
    }
    impl inspan::sandbox::Host for WfSlotHost {
        fn call(&self, op: String, args: Value) -> inspan::t3::BoxFut<'static, Result<Value, String>> {
            let wf = self.wf.clone();
            let rep = self.rep.clone();
            let entered = self.entered.clone();
            let observed = self.observed.clone();
            Box::pin(async move {
                entered.store(true, Ordering::SeqCst);
                *observed.lock().unwrap() = inspan::sandbox::call_deadline();
                wf.slot_call(&op, Some(ME), &rep, args).await.map_err(|e| e.to_string())
            })
        }
    }

    let js = r#"globalThis.__main = async () => {
        const env = JSON.parse(await __host("slots", "{}"));
        if (!env.ok) throw new Error(env.error);
        return env.value;
    };"#;

    let entered = Arc::new(AtomicBool::new(false));
    let observed = Arc::new(Mutex::new(None));
    let wall = Duration::from_secs(5);
    let before = Instant::now();
    let out = inspan::sandbox::run(inspan::sandbox::Run {
        js: js.into(),
        prelude: "",
        globals: Vec::new(),
        host: Arc::new(WfSlotHost {
            wf: s.h.app.wf.clone(),
            rep: rep.clone(),
            entered: entered.clone(),
            observed: observed.clone(),
        }),
        limits: inspan::sandbox::Limits { memory: inspan::sandbox::MEMORY_LIMIT, cpu: Duration::from_secs(2), wall },
        keep_vars: false,
    })
    .await;
    let after = Instant::now();
    assert!(entered.load(Ordering::SeqCst), "sandbox::run must enter WfSlotHost");
    let deadline = observed.lock().unwrap().expect("WfSlotHost must observe sandbox call deadline");
    assert!(deadline >= before + wall && deadline <= after + wall, "unexpected deadline {deadline:?}");
    let v = out.result.expect("generous budget succeeds");
    assert_eq!(v["passes"]["skills"][0]["status"], "ok");
    assert!(s.h.app.store.slot_resolution(key).unwrap().is_some());
}

#[tokio::test]
async fn named_instance_in_slot_never_substitutes_sibling_and_reports_disabled_constraint() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    let sol = "gpt-6.2-sol";
    let crowded = [
        "gpt-6.2-sol-1",
        "gpt-6.2-sol-2",
        "gpt-6.2-sol-3",
        "gpt-6.2-sol-4",
        "gpt-6.2-sol-5",
        "gpt-6.2-sol-6",
        "gpt-6.2-sol-7",
        "gpt-6.2-sol-8",
        sol,
    ];
    s.config(json!({
        "models": {
            "worker": {"provider": "codex", "model": sol},
            "reviewer": {"provider": "codex", "model": sol}
        }
    }));

    // 1. Named instance missing model from both short list and capped search never falls back to sibling codex-b.
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex", "codex", &crowded),
        provider("codex-b", "codex", &[sol]),
    ]);
    s.h.fake.set_short_list(1);
    s.h.fake.set_search_limit(8);
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(m["worker"]["modelSelection"], Value::Null, "{m}");
    assert!(m["worker"]["problem"].as_str().is_some_and(|p| p.contains("on codex")), "{m}");
    let rev = s.call("async () => wf.slot(\"review\")", own(&mine)).await;
    assert_eq!(rev["model"]["modelSelection"], Value::Null, "{rev}");
    assert!(rev["model"]["problem"].as_str().is_some_and(|p| p.contains("on codex")), "{rev}");

    // 2. Named instance with model beyond short list triggers search and wins over sibling codex-b.
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex-b", "codex", &[sol]),
        provider("codex", "codex", &["house-model", sol]),
    ]);
    s.h.fake.set_short_list(1);
    s.h.fake.set_search_limit(0);
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(m["worker"]["modelSelection"]["instanceId"], "codex", "{m}");
    assert!(m["worker"].get("problem").is_none(), "{m}");

    // 3. Disabled named instance with an empty catalog reports its disabled constraint instead of substituting codex-b.
    let mut off = inspan::fake::disabled_provider("codex", "codex");
    off["constraints"] = json!(["Provider instance is disabled by workspace policy."]);
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        off,
        provider("codex-b", "codex", &[sol]),
    ]);
    s.h.fake.set_short_list(0);
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(m["worker"]["modelSelection"], Value::Null, "{m}");
    let why = m["worker"]["problem"].as_str().unwrap_or_default();
    assert!(why.contains("codex") && why.contains("Provider instance is disabled by workspace policy."), "{m}");
    assert!(!why.contains("T3 offers no enabled provider"), "{m}");
    let rev = s.call("async () => wf.slot(\"review\")", own(&mine)).await;
    assert_eq!(rev["model"]["modelSelection"], Value::Null, "{rev}");
    assert!(
        rev["model"]["problem"]
            .as_str()
            .is_some_and(|p| p.contains("Provider instance is disabled by workspace policy.")),
        "{rev}"
    );

    // 4. Implicit Claude defaults still resolve via another Claude instance when stock claudeAgent is disabled.
    let s_def = S::new("claude-work");
    let work_dir = s_def.home.join(".claude-work");
    s_def.h.fake.set_providers(vec![
        inspan::fake::disabled_provider("claudeAgent", "claudeAgent"),
        provider("claude-work", "claudeAgent", &["claude-opus-5-5"]),
    ]);
    let m = s_def.call("async () => wf.slot(\"models\")", own(&work_dir)).await;
    assert_eq!(m["worker"]["modelSelection"]["instanceId"], "claude-work", "{m}");
    assert_eq!(m["ticket"]["modelSelection"]["instanceId"], "claude-work", "{m}");
    assert!(m["worker"].get("problem").is_none(), "{m}");

    // 5. A padded model id is rejected consistently (never problem: null with modelSelection: null).
    s_def.config(json!({"models": {"worker": {"model": " claude-opus-5-5 "}}}));
    let m = s_def.call("async () => wf.slot(\"models\")", own(&work_dir)).await;
    assert_eq!(m["worker"]["modelSelection"], Value::Null, "{m}");
    assert!(m["worker"]["problem"].as_str().is_some(), "padded model id must report a problem: {m}");
}

#[tokio::test]
async fn ticket_effort_override_on_a_pool_matches_by_driver_when_stock_instance_lacks_effort() {
    let cfg = inspan::config::Config::from_value(json!({
        "pools": {
            "sol": {
                "driver": "codex",
                "model": "gpt-6.2-sol",
                "effort": "medium",
                "members": [{"instanceId": "codex-b"}]
            }
        }
    }))
    .unwrap();
    let s = S::on("claude-2", cfg);
    s.h.remotes.set(&s.repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    let mut stock = provider("codex", "codex", &["gpt-6.2-sol"]);
    stock["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["low", "medium"]}]);
    let mut member = provider("codex-b", "codex", &["gpt-6.2-sol"]);
    member["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["low", "medium", "high"]}]);
    s.h.fake.set_providers(vec![stock, member.clone()]);

    // Both a lone pool and a ticket list containing that pool must succeed when launching with effort "high".
    for (n, ticket_cfg) in [(99, json!({"pool": "sol"})), (100, json!([{"pool": "sol"}]))] {
        s.config(json!({"models": {"ticket": ticket_cfg}}));
        let out = s
            .run(
                Some(ME),
                &format!("async () => wf.launchTicket({{ issue: 'acme/widgets#{n}', effort: 'high' }})"),
                Reported::default(),
            )
            .await;
        assert!(!out.is_error, "ticket_cfg={ticket_cfg}: {}", out.text);
        let launched = s.h.fake.launched().pop().unwrap();
        assert_eq!(launched["modelSelection"]["instanceId"], "codex-b", "{launched}");
        assert_eq!(launched["modelSelection"]["options"], json!([{"id": "reasoningEffort", "value": "high"}]));
    }

    // An instance of another driver whose id collides with the pool's driver name ("codex") must never win.
    let mut foreign = provider("codex", "opencode", &["gpt-6.2-sol"]);
    foreign["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["low", "medium", "high"]}]);
    s.h.fake.set_providers(vec![foreign, member]);
    s.config(json!({"models": {"ticket": {"pool": "sol"}}}));
    let out = s
        .run(
            Some(ME),
            "async () => wf.launchTicket({ issue: 'acme/widgets#101', effort: 'high' })",
            Reported::default(),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let launched = s.h.fake.launched().pop().unwrap();
    assert_eq!(launched["modelSelection"]["instanceId"], "codex-b", "{launched}");
}

#[tokio::test]
async fn slot_resolution_preserves_disabled_constraints_returned_on_model_search() {
    use inspan::fake::{Gate, Rule};

    let sol = "gpt-6.2-sol";
    for (slot_name, model_path) in [("review", "model"), ("models", "worker")] {
        let s = S::new("claude-2");
        let mine = s.home.join(".claude-2");
        s.h.fake.set_providers(vec![
            provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
            provider("codex", "codex", &["house-model", sol]),
            provider("codex-b", "codex", &[sol]),
        ]);
        s.h.fake.set_short_list(1);
        s.config(json!({
            "models": {
                "worker": {"provider": "codex", "model": sol},
                "reviewer": {"provider": "codex", "model": sol}
            }
        }));
        let gate = Gate::new();
        s.h.fake.fault(Rule::on("orchestrator_capabilities").target(sol).call(1).gate(&gate));
        let code = format!("async () => wf.slot({slot_name:?})");
        let fut = s.call(&code, own(&mine));
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("{slot_name}: expected search call to pause at gate"),
            _ = gate.arrived() => {}
        }
        let mut off = inspan::fake::disabled_provider("codex", "codex");
        off["constraints"] = json!(["Provider instance is disabled mid-search."]);
        s.h.fake.set_providers(vec![
            provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
            off,
            provider("codex-b", "codex", &[sol]),
        ]);
        gate.release();
        let out = fut.await;
        assert_eq!(out[model_path]["modelSelection"], Value::Null, "{slot_name}: {out}");
        let why = out[model_path]["problem"].as_str().unwrap_or_default();
        assert!(
            why.contains("codex") && why.contains("Provider instance is disabled mid-search."),
            "{slot_name}: {out}"
        );
    }
}

#[tokio::test]
async fn direct_slot_returns_null_selection_when_named_instance_lacks_requested_effort() {
    let s = S::new("claude-2");
    let mine = s.home.join(".claude-2");
    let sol = "gpt-6.2-sol";
    let mut named = provider("codex", "codex", &[sol]);
    named["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["medium"]}]);
    let mut sibling = provider("codex-b", "codex", &[sol]);
    sibling["models"][0]["options"] = json!([{"id": "reasoningEffort", "values": ["medium", "high"]}]);
    s.h.fake.set_providers(vec![provider("claude-2", "claudeAgent", &["claude-opus-5-5"]), named, sibling]);
    s.config(json!({
        "models": {
            "worker": {"provider": "codex", "model": sol, "effort": "high"},
            "reviewer": {"provider": "codex", "model": sol, "effort": "high"}
        }
    }));
    let m = s.call("async () => wf.slot(\"models\")", own(&mine)).await;
    assert_eq!(m["worker"]["modelSelection"], Value::Null, "{m}");
    assert!(m["worker"]["problem"].as_str().is_some_and(|p| p.contains("effort high is not offered")), "{m}");
    let rev = s.call("async () => wf.slot(\"review\")", own(&mine)).await;
    assert_eq!(rev["model"]["modelSelection"], Value::Null, "{rev}");
    assert!(rev["model"]["problem"].as_str().is_some_and(|p| p.contains("effort high is not offered")), "{rev}");
}

#[tokio::test]
async fn slot_pool_fallback_reads_fresh_caps_so_newer_disabled_constraint_is_not_overwritten() {
    use inspan::fake::{Gate, Rule};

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
    let cfg = inspan::config::Config::from_value(json!({
        "pools": {
            "mixed": {
                "mixed": true,
                "strategy": "priority",
                "members": [
                    {"instanceId": "codex-a", "model": "gpt-6-a"},
                    {"instanceId": "codex-b", "model": "gpt-6-b"}
                ]
            }
        }
    }))
    .unwrap();
    let s = S::on("claude-2", cfg);
    let mine = s.home.join(".claude-2");
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex-a", "codex", &["gpt-6-a"]),
        provider("codex-b", "codex", &crowded_b),
    ]);
    s.h.fake.set_search_limit(8);
    s.h.fake.set_short_list(1);
    s.config(json!({"models": {"worker": [{"pool": "mixed"}, {"model": "claude-opus-5-5"}]}}));

    let gate = Gate::new();
    s.h.fake.fault(Rule::on("orchestrator_capabilities").target("gpt-6-a").call(1).gate(&gate));
    let fut = s.call("async () => wf.slot(\"models\")", own(&mine));
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("expected pool search call to pause at gate"),
        _ = gate.arrived() => {}
    }
    let mut a_off = inspan::fake::disabled_provider("codex-a", "codex");
    a_off["constraints"] = json!(["Provider instance is disabled before search."]);
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        a_off,
        provider("codex-b", "codex", &crowded_b),
    ]);
    gate.release();
    let out = fut.await;
    assert_eq!(out["worker"]["chosen"], 1, "disabled pool must not be kept runnable by stale memoized caps: {out}");
    assert!(
        out["worker"]["skipped"][0]["reason"]
            .as_str()
            .is_some_and(|w| w.contains("Provider instance is disabled before search.")),
        "{out}"
    );
}

#[tokio::test]
async fn slot_pool_merge_orders_constraints_by_fetch_sequence_over_model_sort_order() {
    use inspan::fake::{Gate, Rule};

    let cfg = inspan::config::Config::from_value(json!({
        "pools": {
            "mixed": {
                "mixed": true,
                "strategy": "priority",
                "members": [
                    {"instanceId": "codex-a", "model": "gpt-6-a"},
                    {"instanceId": "codex-z", "model": "gpt-6-z"}
                ]
            }
        }
    }))
    .unwrap();
    let s = S::on("claude-2", cfg);
    let mine = s.home.join(".claude-2");
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex-a", "codex", &["other-a", "gpt-6-a"]),
        provider("codex-z", "codex", &["other-z", "gpt-6-z"]),
    ]);
    s.h.fake.set_short_list(1);
    // ticket triggers and caches capabilities(Some("gpt-6-z")) first while codex-z is enabled.
    // worker's pool later fetches capabilities(Some("gpt-6-a")) where both codex-a and codex-z are disabled.
    s.config(json!({
        "models": {
            "ticket": {"model": "gpt-6-z"},
            "worker": [{"pool": "mixed"}, {"model": "claude-opus-5-5"}]
        }
    }));

    let gate = Gate::new();
    s.h.fake.fault(Rule::on("orchestrator_capabilities").target("gpt-6-a").call(1).gate(&gate));
    let fut = s.call("async () => wf.slot(\"models\")", own(&mine));
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("expected gpt-6-a search to pause at gate"),
        _ = gate.arrived() => {}
    }
    let mut a_off = inspan::fake::disabled_provider("codex-a", "codex");
    a_off["constraints"] = json!(["Provider instance is disabled later."]);
    let mut z_off = inspan::fake::disabled_provider("codex-z", "codex");
    z_off["constraints"] = json!(["Provider instance is disabled later."]);
    s.h.fake.set_providers(vec![provider("claude-2", "claudeAgent", &["claude-opus-5-5"]), a_off, z_off]);
    gate.release();
    let out = fut.await;
    assert_eq!(out["worker"]["chosen"], 1, "older cached gpt-6-z search must not revive codex-z: {out}");
    assert!(
        out["worker"]["skipped"][0]["reason"]
            .as_str()
            .is_some_and(|w| w.contains("codex-z disabled (Provider instance is disabled later.)")),
        "{out}"
    );
}

#[tokio::test]
async fn builtin_tier_searches_past_foreign_instance_colliding_with_default_driver_name() {
    let s = S::new("claude-work");
    let mine = s.home.join(".claude-work");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "opencode", &["claude-sonnet-5-5"]),
        provider("claude-work", "claudeAgent", &["claude-opus-5-5", "claude-sonnet-5-5"]),
    ]);
    s.h.fake.set_short_list(1);
    repo_config(&s.repo, json!({"roles": role_catalog()}));
    let grade = s.call("async () => wf.slot(\"role\", { role: \"build-grade\" })", own(&mine)).await;
    assert_eq!(grade["source"], "built-in tier", "{grade}");
    assert_eq!(grade["modelSelection"]["instanceId"], "claude-work", "{grade}");
    assert_eq!(grade["modelSelection"]["model"], "claude-sonnet-5-5", "{grade}");
}

#[tokio::test]
async fn profile_clearing_worker_model_keeps_claude_driver_matching_over_colliding_instance_id() {
    let s = S::new("codex");
    let mine = s.home.join(".codex");
    let mut foreign = provider("claudeAgent", "opencode", &["claude-opus-5-5"]);
    foreign["models"][0]["options"] = json!([{"id": "effort", "values": ["high"]}]);
    let mut claude = provider("claude-work", "claudeAgent", &["claude-opus-5-5"]);
    claude["models"][0]["options"] = json!([{"id": "effort", "values": ["high"]}]);
    s.h.fake.set_providers(vec![provider("codex", "codex", &["gpt-6.2-sol"]), foreign, claude]);
    s.config(json!({
        "models": {"worker": {"provider": "codex", "model": "gpt-6.2-sol"}},
        "profiles": {"clear": {"models": {"worker": null}}}
    }));
    let out = s.call("async () => wf.slot(\"models\", { profile: \"clear\" })", own(&mine)).await;
    assert_eq!(out["worker"]["source"], "profile clear", "{out}");
    assert_eq!(out["worker"]["modelSelection"]["instanceId"], "claude-work", "{out}");
    assert_eq!(out["worker"]["modelSelection"]["model"], "claude-opus-5-5", "{out}");
}

#[tokio::test]
async fn single_model_pool_applies_newer_disabled_constraint_from_unrelated_memo_search() {
    use inspan::fake::{Gate, Rule};

    let cfg = inspan::config::Config::from_value(json!({
        "pools": {
            "solo": {
                "driver": "codex",
                "model": "gpt-6-a",
                "strategy": "priority",
                "members": [{"instanceId": "codex-a"}]
            }
        }
    }))
    .unwrap();
    let s = S::on("claude-2", cfg);
    let mine = s.home.join(".claude-2");
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        provider("codex-a", "codex", &["other-a", "gpt-6-a"]),
        provider("codex-r", "codex", &["other-r", "gpt-6-r"]),
    ]);
    s.h.fake.set_short_list(1);
    s.config(json!({
        "models": {
            "ticket": {"model": "gpt-6-a"},
            "reviewer": {"model": "gpt-6-r"},
            "worker": [{"pool": "solo"}, {"model": "claude-opus-5-5"}]
        }
    }));

    let gate = Gate::new();
    s.h.fake.fault(Rule::on("orchestrator_capabilities").target("gpt-6-r").call(1).gate(&gate));
    let fut = s.call("async () => wf.slot(\"models\")", own(&mine));
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("expected gpt-6-r search to pause at gate"),
        _ = gate.arrived() => {}
    }
    let mut a_off = inspan::fake::disabled_provider("codex-a", "codex");
    a_off["constraints"] = json!(["Provider instance is disabled on reviewer search."]);
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        a_off,
        provider("codex-r", "codex", &["other-r", "gpt-6-r"]),
    ]);
    gate.release();
    let out = fut.await;
    assert_eq!(out["worker"]["chosen"], 1, "newer reviewer search disabled codex-a: {out}");
    assert!(
        out["worker"]["skipped"][0]["reason"]
            .as_str()
            .is_some_and(|w| w.contains("codex-a disabled (Provider instance is disabled on reviewer search.)")),
        "{out}"
    );
}
