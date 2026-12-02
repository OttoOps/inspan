use std::path::{Path, PathBuf};

use inspan::slots::{Enabled, Folders, Inputs, Resolved};
use serde_json::{Value, json};

struct Home {
    _dir: tempfile::TempDir,
    home: PathBuf,
    repo: PathBuf,
    folders: Folders,
}

impl Home {
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let folders = Folders::under(&home, None);
        Home { _dir: dir, home, repo, folders }
    }

    fn write(path: &Path, v: Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, v.to_string()).unwrap();
    }

    fn resolve(&self) -> Resolved {
        Resolved::build(&Inputs { folders: &self.folders, root: &self.repo, listed: &[], enabled: &Enabled::all() })
    }
}

fn model(r: &Resolved, role: &str) -> (Option<String>, String) {
    let m = r.models.iter().find(|m| m.role == role).unwrap();
    let name = m.spec.as_ref().and_then(|s| s.get("model")).and_then(Value::as_str).map(String::from);
    (name, m.source.clone())
}

#[test]
fn the_new_files_live_in_the_inspan_config_folder() {
    let h = Home::new();
    assert_eq!(h.folders.config, inspan::platform::config_dir_under(&h.home, None).join("workflow.json"));
    assert!(h.folders.config.parent().unwrap().ends_with("inspan"));
    assert_eq!(h.folders.legacy_config, h.home.join(".config").join("t3-workflow").join("config.json"));
    let (new, legacy) =
        (h.folders.config.with_file_name("installed.json"), h.folders.legacy_config.with_file_name("installed.json"));
    assert_eq!(legacy, h.home.join(".config").join("t3-workflow").join("installed.json"));
    assert_eq!(h.folders.manifest(), new);
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(&legacy, "{}").unwrap();
    assert_eq!(h.folders.manifest(), legacy, "an install not yet moved reads the legacy manifest");
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::write(&new, "{}").unwrap();
    assert_eq!(h.folders.manifest(), new);
}

#[test]
fn a_legacy_only_install_resolves_the_same_slots() {
    let h = Home::new();
    Home::write(&h.folders.legacy_config, json!({"models": {"worker": {"model": "claude-opus-5-5"}}}));
    Home::write(&h.repo.join(".t3-workflow.json"), json!({"models": {"ticket": {"model": "claude-sonnet-5-5"}}}));
    let r = h.resolve();
    assert_eq!(r.config.as_deref(), h.folders.legacy_config.to_str());
    assert_eq!(r.repo_config.as_deref(), h.repo.join(".t3-workflow.json").to_str());
    assert_eq!(model(&r, "worker"), (Some("claude-opus-5-5".into()), "user".into()));
    assert_eq!(model(&r, "ticket"), (Some("claude-sonnet-5-5".into()), ".t3-workflow.json".into()));
    assert!(r.config_problems.is_empty() && r.repo_problems.is_empty(), "{r:?}");
}

#[test]
fn a_new_file_wins_over_its_legacy_file_and_is_never_merged_with_it() {
    let h = Home::new();
    Home::write(
        &h.folders.legacy_config,
        json!({"models": {"worker": {"model": "claude-opus-5-5"}, "ticket": {"model": "claude-opus-5-5"}}}),
    );
    Home::write(&h.folders.config, json!({"models": {"worker": {"model": "claude-haiku-5-5"}}}));
    Home::write(&h.repo.join(".t3-workflow.json"), json!({"models": {"ticket": {"model": "claude-sonnet-5-5"}}}));
    Home::write(&h.repo.join(".inspan.json"), json!({}));
    let r = h.resolve();
    assert_eq!(r.config.as_deref(), h.folders.config.to_str());
    assert_eq!(r.repo_config.as_deref(), h.repo.join(".inspan.json").to_str());
    assert_eq!(model(&r, "worker"), (Some("claude-haiku-5-5".into()), "user".into()));
    assert_eq!(model(&r, "ticket").1, "default", "neither legacy file adds its keys");
}

#[test]
fn both_files_are_checked_by_the_same_validator() {
    let h = Home::new();
    Home::write(&h.folders.config, json!({"review": 5}));
    Home::write(&h.repo.join(".inspan.json"), json!({"passes": "pr"}));
    let r = h.resolve();
    assert!(r.config_problems.iter().any(|p| p.starts_with("workflow.json.review:")), "{:?}", r.config_problems);
    assert!(r.repo_problems.iter().any(|p| p.starts_with(".inspan.json.passes:")), "{:?}", r.repo_problems);
}

#[cfg(unix)]
#[test]
fn a_dangling_link_at_a_new_path_counts_as_absent() {
    let h = Home::new();
    Home::write(&h.folders.legacy_config, json!({"models": {"worker": {"model": "claude-opus-5-5"}}}));
    Home::write(&h.repo.join(".t3-workflow.json"), json!({"models": {"ticket": {"model": "claude-sonnet-5-5"}}}));
    std::fs::create_dir_all(h.folders.config.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(h.home.join("gone.json"), &h.folders.config).unwrap();
    std::os::unix::fs::symlink(h.repo.join("gone.json"), h.repo.join(".inspan.json")).unwrap();
    let r = h.resolve();
    assert_eq!(model(&r, "worker"), (Some("claude-opus-5-5".into()), "user".into()));
    assert_eq!(model(&r, "ticket"), (Some("claude-sonnet-5-5".into()), ".t3-workflow.json".into()));
}
