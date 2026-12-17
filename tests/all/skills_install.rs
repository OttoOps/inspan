use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use inspan::skills::{self, Bundle, FileState, Mode, Options, Paths, SkillState};
use serde_json::{Value, json};

fn inspan(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME")
        .env_remove("GEMINI_HOME")
        .env_remove("T3WF_CONFIG")
        .env_remove("T3CODE_HOME")
        .output()
        .unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

pub(crate) fn skills_dir(home: &Path) -> PathBuf {
    home.join(".agents").join("skills")
}

pub(crate) fn manifest_path(home: &Path) -> PathBuf {
    inspan::platform::config_dir_under(home, None).join("installed.json")
}

pub(crate) fn repo_skills() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("skills")
}

fn status_json(home: &Path) -> (bool, Value) {
    let out = inspan(home, &["skills", "status", "--json"]);
    (out.status.success(), serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}", text(&out))))
}

#[test]
fn install_then_status_reports_every_skill_current_from_an_empty_home() {
    let home = tempfile::tempdir().unwrap();
    let out = inspan(home.path(), &["skills", "install"]);
    assert!(out.status.success(), "{}", text(&out));
    let release = env!("CARGO_PKG_VERSION");
    let out = inspan(home.path(), &["skills", "status"]);
    assert!(out.status.success(), "{}", text(&out));
    let shown = text(&out);
    for name in [
        "inspan-merger",
        "inspan-overseer",
        "inspan-setup",
        "inspan-ticket",
        "inspan-worker",
        "inspan-workflow",
        "review-loop",
    ] {
        let current = format!("current ({release})");
        assert!(shown.lines().any(|l| l.trim_start().starts_with(name) && l.ends_with(&current)), "{shown}");
        let md = std::fs::read_to_string(skills_dir(home.path()).join(name).join("SKILL.md")).unwrap();
        assert!(md.contains(&format!("  inspan-release: \"{release}\"\n")), "{name}: {md}");
    }
    assert_eq!(shown.matches(&format!("current ({release})")).count(), 7, "{shown}");
    let (ok, st) = status_json(home.path());
    assert!(ok);
    assert_eq!(st["current"], true);
    assert_eq!(st["installed"], release);
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(manifest_path(home.path())).unwrap()).unwrap();
    assert_eq!(manifest["release"], release);
    let files = manifest["files"].as_object().unwrap();
    assert!(files.keys().all(|k| !k.ends_with(".py")), "manifest must carry no .py files: {files:?}");
    assert!(files.contains_key("inspan-workflow/codemode.md"));
    assert!(files.values().all(|h| h.as_str().is_some_and(|h| h.len() == 64)));
}

#[test]
fn update_keeps_a_locally_edited_file_unless_forced() {
    let home = tempfile::tempdir().unwrap();
    assert!(inspan(home.path(), &["skills", "install"]).status.success());
    let edited = skills_dir(home.path()).join("inspan-worker").join("procedure.md");
    let mut body = std::fs::read_to_string(&edited).unwrap();
    body.push_str("\nA local rule.\n");
    std::fs::write(&edited, &body).unwrap();
    let removed = skills_dir(home.path()).join("inspan-ticket").join("SKILL.md");
    std::fs::remove_file(&removed).unwrap();

    let out = inspan(home.path(), &["skills", "update"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("inspan-worker/procedure.md"), "{}", text(&out));
    assert!(text(&out).contains("--force"), "{}", text(&out));
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), body);
    assert!(removed.is_file(), "a missing file is restored");

    let (ok, st) = status_json(home.path());
    assert!(!ok);
    let worker = st["skills"].as_array().unwrap().iter().find(|s| s["name"] == "inspan-worker").unwrap();
    assert_eq!(worker["state"], "edited");
    assert_eq!(worker["files"], json!([{"path": "inspan-worker/procedure.md", "state": "edited"}]));
    assert_eq!(st["fix"], "inspan skills update --force");

    let out = inspan(home.path(), &["skills", "update", "--force"]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(
        std::fs::read(&edited).unwrap(),
        std::fs::read(repo_skills().join("inspan-worker").join("procedure.md")).unwrap()
    );
    assert!(status_json(home.path()).0);
}

pub(crate) fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') || name == "__pycache__" {
            continue;
        }
        if e.path().is_dir() {
            copy_tree(&e.path(), &to.join(&name));
        } else {
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}

pub(crate) fn npx_install(home: &Path, edit: bool) -> PathBuf {
    copy_tree(&repo_skills(), &skills_dir(home));
    if edit {
        let p = skills_dir(home).join("inspan-ticket").join("SKILL.md");
        let mut s = std::fs::read_to_string(&p).unwrap();
        s.push_str("\nAn older line.\n");
        std::fs::write(p, s).unwrap();
    }
    let mut entries = serde_json::Map::new();
    entries.insert(
        "other-skill".into(),
        json!({"source": "acme/widgets", "sourceType": "github", "commit": "1111111111111111111111111111111111111111"}),
    );
    for name in ["inspan-setup", "inspan-overseer", "inspan-ticket", "inspan-worker", "inspan-workflow"] {
        entries.insert(
            name.into(),
            json!({"source": "OttoOps/inspan", "sourceType": "github", "commit": "8e179c3aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "skillPath": format!("skills/{name}/SKILL.md")}),
        );
    }
    let lock = home.join(".agents").join(".skill-lock.json");
    std::fs::write(&lock, serde_json::to_string_pretty(&json!({"version": 3, "skills": entries})).unwrap()).unwrap();
    lock
}

#[test]
fn status_reports_an_npx_skills_install_and_its_skew() {
    let home = tempfile::tempdir().unwrap();
    npx_install(home.path(), true);
    let out = inspan(home.path(), &["skills", "status"]);
    assert!(!out.status.success());
    let shown = text(&out);
    assert!(shown.contains("npx skills (commit 8e179c3)"), "{shown}");
    assert!(shown.contains("1 of its files differ from this release"), "{shown}");
    assert!(shown.contains("fix: inspan skills install --take-over"), "{shown}");
    let (_, st) = status_json(home.path());
    assert_eq!(st["foreign"]["tool"], "npx skills");
    assert_eq!(st["foreign"]["commit"], "8e179c3aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    assert_eq!(st["installed"], Value::Null);
}

#[test]
fn install_takes_over_an_npx_skills_install_only_when_asked() {
    let home = tempfile::tempdir().unwrap();
    let lock = npx_install(home.path(), true);
    let before = std::fs::read(&lock).unwrap();

    for args in [&["skills", "install"][..], &["skills", "update"][..]] {
        let out = inspan(home.path(), args);
        assert!(!out.status.success(), "{args:?}");
        assert!(text(&out).contains("inspan skills install --take-over"), "{}", text(&out));
    }
    assert_eq!(std::fs::read(&lock).unwrap(), before, "nothing changes without --take-over");
    assert!(!manifest_path(home.path()).exists());

    let out = inspan(home.path(), &["skills", "install", "--take-over"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("npx skills no longer manages"), "{}", text(&out));
    let left: Value = serde_json::from_slice(&std::fs::read(&lock).unwrap()).unwrap();
    assert_eq!(left["version"], 3);
    assert_eq!(left["skills"].as_object().unwrap().keys().collect::<Vec<_>>(), ["other-skill"]);
    let (ok, st) = status_json(home.path());
    assert!(ok, "{st}");
    assert_eq!(st["foreign"], Value::Null);
}

fn bundle(release: &str, files: &[(&str, &str)]) -> Bundle {
    Bundle::new(release, files.iter().map(|(p, b)| (p.to_string(), b.as_bytes().to_vec())))
}

const MD: &str = "---\nname: a\ndescription: d\n---\nbody\n";

#[test]
fn an_update_to_a_new_release_writes_changed_files_and_drops_removed_ones() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let old =
        bundle("0.1.0", &[("a/SKILL.md", MD), ("a/one.md", "one\n"), ("a/gone.md", "gone\n"), ("a/kept.md", "kept\n")]);
    let opts = |mode| Options { mode, force: false, take_over: false };
    skills::sync(&paths, &old, opts(Mode::Install)).unwrap();
    std::fs::write(paths.dir.join("a").join("kept.md"), "mine\n").unwrap();

    let new = bundle("0.2.0", &[("a/SKILL.md", MD), ("a/one.md", "one, revised\n"), ("a/two.md", "two\n")]);
    let st = skills::status(&paths, &new).unwrap();
    assert!(!st.current);
    assert_eq!(st.installed.as_deref(), Some("0.1.0"));
    let a = &st.skills[0];
    assert_eq!(a.state, SkillState::Edited);
    let states: Vec<_> = a.files.iter().map(|f| (f.path.as_str(), f.state)).collect();
    assert_eq!(
        states,
        [
            ("a/one.md", FileState::Stale),
            ("a/two.md", FileState::Missing),
            ("a/gone.md", FileState::Obsolete),
            ("a/kept.md", FileState::ObsoleteEdited),
        ]
    );

    let r = skills::sync(&paths, &new, opts(Mode::Update)).unwrap();
    assert_eq!(r.previous.as_deref(), Some("0.1.0"));
    assert_eq!(r.written, ["a/SKILL.md", "a/one.md", "a/two.md"]);
    assert_eq!(r.removed, ["a/gone.md"]);
    assert_eq!(r.kept, ["a/kept.md"]);
    assert!(!paths.dir.join("a").join("gone.md").exists());
    assert_eq!(std::fs::read_to_string(paths.dir.join("a").join("kept.md")).unwrap(), "mine\n");
    let md = std::fs::read_to_string(paths.dir.join("a").join("SKILL.md")).unwrap();
    assert!(md.contains("inspan-release: \"0.2.0\""), "{md}");

    let st = skills::status(&paths, &new).unwrap();
    assert_eq!(st.skills[0].files.iter().map(|f| f.state).collect::<Vec<_>>(), [FileState::ObsoleteEdited]);
    skills::sync(&paths, &new, Options { mode: Mode::Update, force: true, take_over: false }).unwrap();
    assert!(!paths.dir.join("a").join("kept.md").exists());
    assert!(skills::status(&paths, &new).unwrap().current);
}

#[test]
fn a_new_release_with_the_same_skill_content_is_current_until_its_text_changes() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let opts = |mode| Options { mode, force: false, take_over: false };
    skills::sync(&paths, &bundle("0.1.0", &[("a/SKILL.md", MD), ("a/one.md", "one\n")]), opts(Mode::Install)).unwrap();

    let same = bundle("0.2.0", &[("a/SKILL.md", MD), ("a/one.md", "one\n")]);
    let st = skills::status(&paths, &same).unwrap();
    assert!(st.current, "{st:?}");
    assert_eq!((st.installed.as_deref(), st.fix.as_deref()), (Some("0.1.0"), None));
    assert_eq!(st.skills[0].state, SkillState::Current);

    let changed = bundle("0.2.0", &[("a/SKILL.md", "---\nname: a\ndescription: d\n---\nnew body\n")]);
    let st = skills::status(&paths, &changed).unwrap();
    let md: Vec<_> = st.skills[0].files.iter().filter(|f| f.path == "a/SKILL.md").map(|f| f.state).collect();
    assert_eq!(md, [FileState::Stale]);
    assert_eq!(st.fix.as_deref(), Some("inspan skills update"));

    let r = skills::sync(&paths, &same, opts(Mode::Update)).unwrap();
    assert_eq!(r.written, ["a/SKILL.md"], "the update refreshes the stamp");
    let md = std::fs::read_to_string(paths.dir.join("a").join("SKILL.md")).unwrap();
    assert!(md.contains("inspan-release: \"0.2.0\""), "{md}");
    assert!(skills::status(&paths, &same).unwrap().current);
    let st = skills::status(&paths, &changed).unwrap();
    let md: Vec<_> = st.skills[0].files.iter().filter(|f| f.path == "a/SKILL.md").map(|f| f.state).collect();
    assert_eq!(md, [FileState::Stale], "the refreshed stamp is recorded, so a later change is not an edit");
}

#[test]
fn an_edited_skill_md_from_an_older_release_still_counts_as_edited() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let opts = |mode| Options { mode, force: false, take_over: false };
    skills::sync(&paths, &bundle("0.1.0", &[("a/SKILL.md", MD)]), opts(Mode::Install)).unwrap();
    let file = paths.dir.join("a").join("SKILL.md");
    let edited = std::fs::read_to_string(&file).unwrap().replace("body", "my body");
    std::fs::write(&file, &edited).unwrap();
    let new = bundle("0.2.0", &[("a/SKILL.md", MD)]);
    let st = skills::status(&paths, &new).unwrap();
    assert_eq!(st.skills[0].state, SkillState::Edited, "{st:?}");
    assert_eq!(skills::sync(&paths, &new, opts(Mode::Update)).unwrap().kept, ["a/SKILL.md"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
}

#[test]
fn a_local_edit_a_release_adopts_stays_the_users_when_the_next_release_moves_on() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let opts = |mode| Options { mode, force: false, take_over: false };
    skills::sync(&paths, &bundle("0.1.0", &[("a/SKILL.md", MD)]), opts(Mode::Install)).unwrap();
    let file = paths.dir.join("a").join("SKILL.md");
    let edited = std::fs::read_to_string(&file).unwrap().replace("body", "my body");
    std::fs::write(&file, &edited).unwrap();
    let adopts = bundle("0.2.0", &[("a/SKILL.md", &MD.replace("body", "my body"))]);
    assert!(skills::status(&paths, &adopts).unwrap().current);
    assert!(skills::sync(&paths, &adopts, opts(Mode::Update)).unwrap().written.is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
    let moves_on = bundle("0.3.0", &[("a/SKILL.md", &MD.replace("body", "new body"))]);
    let st = skills::status(&paths, &moves_on).unwrap();
    assert_eq!(st.skills[0].state, SkillState::Edited, "{st:?}");
    assert_eq!(skills::sync(&paths, &moves_on, opts(Mode::Update)).unwrap().kept, ["a/SKILL.md"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
}

#[test]
fn status_after_a_release_with_unchanged_skills_reports_them_current() {
    let home = tempfile::tempdir().unwrap();
    crate::board::install_skills(home.path(), "0.0.1");
    inspan::steps::apply(&inspan::steps::Env::under(home.path(), None), &Bundle::embedded()).unwrap();
    let release = env!("CARGO_PKG_VERSION");
    let out = inspan(home.path(), &["skills", "status"]);
    let shown = text(&out);
    assert!(out.status.success(), "{shown}");
    assert!(shown.contains("installed by inspan at release 0.0.1"), "{shown}");
    assert_eq!(shown.matches(&format!("current ({release})")).count(), 7, "{shown}");
    assert!(!shown.contains("fix:"), "{shown}");
    let (ok, st) = status_json(home.path());
    assert!(ok && st["current"] == true && st["fix"].is_null(), "{st}");

    let out = inspan(home.path(), &["skills", "update"]);
    assert!(out.status.success(), "{}", text(&out));
    let md = std::fs::read_to_string(skills_dir(home.path()).join("inspan-worker").join("SKILL.md")).unwrap();
    assert!(md.contains(&format!("  inspan-release: \"{release}\"\n")), "{md}");
    let (ok, st) = status_json(home.path());
    assert!(ok && st["installed"] == release, "{st}");
}

#[test]
fn a_skill_dropped_from_the_release_is_removed_on_update() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let opts = Options { mode: Mode::Update, force: false, take_over: false };
    skills::sync(
        &paths,
        &bundle("0.1.0", &[("a/SKILL.md", MD), ("b/SKILL.md", MD), ("b/x/y.md", "y\n")]),
        Options { mode: Mode::Install, ..opts },
    )
    .unwrap();
    let new = bundle("0.2.0", &[("a/SKILL.md", MD)]);
    let st = skills::status(&paths, &new).unwrap();
    assert_eq!(
        st.skills.iter().map(|s| (s.name.as_str(), s.state)).collect::<Vec<_>>(),
        [("a", SkillState::Current), ("b", SkillState::Stale)]
    );
    skills::sync(&paths, &new, opts).unwrap();
    assert!(!paths.dir.join("b").exists());
    let st = skills::status(&paths, &new).unwrap();
    assert!(st.current, "{st:?}");
    assert_eq!(st.skills.len(), 1);
}

#[test]
fn install_honours_xdg_config_home_for_the_manifest() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("cfg");
    let paths = Paths::under(home.path(), Some(&config));
    assert_eq!(paths.manifest, inspan::platform::config_dir_under(home.path(), Some(&config)).join("installed.json"));
    assert_eq!(paths.legacy_manifest, config.join("t3-workflow").join("installed.json"));
    skills::sync(
        &paths,
        &bundle("0.1.0", &[("a/SKILL.md", MD)]),
        Options { mode: Mode::Install, force: false, take_over: false },
    )
    .unwrap();
    assert!(paths.manifest.is_file());
}

#[cfg(unix)]
#[test]
fn a_linked_skill_folder_is_never_written_through() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let target = home.path().join("clone");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(&paths.dir).unwrap();
    std::os::unix::fs::symlink(&target, paths.dir.join("a")).unwrap();
    let err = skills::sync(
        &paths,
        &bundle("0.1.0", &[("a/SKILL.md", MD)]),
        Options { mode: Mode::Install, force: true, take_over: true },
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("is a link to"), "{err:#}");
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
}

#[test]
fn a_kept_file_restored_to_its_installed_bytes_counts_as_stale_again() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let opts = |mode| Options { mode, force: false, take_over: false };
    skills::sync(&paths, &bundle("0.1.0", &[("a/SKILL.md", MD), ("a/one.md", "one\n")]), opts(Mode::Install)).unwrap();
    let one = paths.dir.join("a").join("one.md");
    std::fs::write(&one, "mine\n").unwrap();
    let new = bundle("0.2.0", &[("a/SKILL.md", MD), ("a/one.md", "one, revised\n")]);
    assert_eq!(skills::sync(&paths, &new, opts(Mode::Update)).unwrap().kept, ["a/one.md"]);
    std::fs::write(&one, "one\n").unwrap();
    let st = skills::status(&paths, &new).unwrap();
    assert_eq!(st.skills[0].files.iter().map(|f| f.state).collect::<Vec<_>>(), [FileState::Stale]);
    assert_eq!(skills::sync(&paths, &new, opts(Mode::Update)).unwrap().written, ["a/one.md"]);
}

#[test]
fn a_fresh_install_that_lost_its_manifest_resumes_without_a_take_over() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let b = bundle("0.1.0", &[("a/SKILL.md", MD), ("b/SKILL.md", MD)]);
    let opts = Options { mode: Mode::Install, force: false, take_over: false };
    skills::sync(&paths, &b, opts).unwrap();
    std::fs::remove_dir_all(paths.dir.join("b")).unwrap();
    std::fs::remove_file(&paths.manifest).unwrap();
    let st = skills::status(&paths, &b).unwrap();
    assert!(st.foreign.is_none(), "{st:?}");
    assert_eq!(st.fix.as_deref(), Some("inspan skills install"));
    assert_eq!(skills::sync(&paths, &b, opts).unwrap().written, ["b/SKILL.md"]);
    assert!(skills::status(&paths, &b).unwrap().current);
}

#[test]
fn npx_skew_counts_only_the_skills_it_installed() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    let b = bundle("0.1.0", &[("a/SKILL.md", MD), ("b/SKILL.md", MD)]);
    std::fs::create_dir_all(paths.dir.join("a")).unwrap();
    std::fs::write(paths.dir.join("a").join("SKILL.md"), MD).unwrap();
    std::fs::create_dir_all(paths.dir.join("b")).unwrap();
    std::fs::write(paths.dir.join("b").join("SKILL.md"), "a copy by hand\n").unwrap();
    std::fs::write(&paths.lock, r#"{"version":3,"skills":{"a":{"source":"acme/widgets","commit":"abc"}}}"#).unwrap();
    let f = skills::status(&paths, &b).unwrap().foreign.unwrap();
    assert_eq!((f.skills.as_slice(), f.differing_files, f.matches_release), (&["a".to_string()][..], 0, true));
    std::fs::write(paths.dir.join("a").join("SKILL.md"), skills::stamp(MD.as_bytes(), "0.0.9")).unwrap();
    let f = skills::status(&paths, &b).unwrap().foreign.unwrap();
    assert_eq!((f.differing_files, f.matches_release), (0, true), "an older release's stamp is not a difference");
}

const RENAMES: [(&str, &str); 5] = [
    ("inspan-setup", "setup-t3-workflow"),
    ("inspan-overseer", "t3-overseer"),
    ("inspan-ticket", "t3-ticket"),
    ("inspan-worker", "t3-worker"),
    ("inspan-workflow", "t3-workflow"),
];

fn v026_install(home: &Path) {
    let bundle = Bundle::embedded();
    let mut files = serde_json::Map::new();
    for (new, old) in RENAMES {
        for rel in bundle.expected().keys().filter(|p| p.starts_with(&format!("{new}/"))) {
            let old_rel = format!("{old}{}", &rel[new.len()..]);
            let mut body = bundle.raw(rel).unwrap().to_vec();
            if old_rel.ends_with("/SKILL.md") && old_rel.matches('/').count() == 1 {
                let text = String::from_utf8(body).unwrap().replacen(
                    "\n---\n",
                    "\nmetadata:\n  t3-codemode-release: \"0.26.0\"\n---\n",
                    1,
                );
                body = text.into_bytes();
            }
            let path = old_rel.split('/').fold(skills_dir(home), |acc, part| acc.join(part));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &body).unwrap();
            files.insert(old_rel, json!(skills::hash(&body)));
        }
    }
    let manifest = json!({
        "schema": 1,
        "release": "0.26.0",
        "dir": skills_dir(home),
        "installedAt": "2026-10-01T00:00:00Z",
        "skills": RENAMES.iter().map(|(_, old)| *old).collect::<Vec<_>>(),
        "files": files,
    });
    let legacy = home.join(".config").join("t3-workflow").join("installed.json");
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(legacy, serde_json::to_string_pretty(&manifest).unwrap()).unwrap();
}

#[test]
fn update_over_a_v0_26_0_install_leaves_only_the_inspan_skills() {
    let home = tempfile::tempdir().unwrap();
    v026_install(home.path());
    let (ok, st) = status_json(home.path());
    assert!(!ok);
    assert_eq!(st["installed"], "0.26.0", "the legacy manifest is read: {st}");
    assert_eq!(st["fix"], "inspan skills update");

    let out = inspan(home.path(), &["skills", "update"]);
    assert!(out.status.success(), "{}", text(&out));
    let release = env!("CARGO_PKG_VERSION");
    for (new, old) in RENAMES {
        let md = std::fs::read_to_string(skills_dir(home.path()).join(new).join("SKILL.md")).unwrap();
        assert!(md.contains(&format!("  inspan-release: \"{release}\"\n")), "{new}: {md}");
        assert!(!md.contains("t3-codemode-release"), "{new}: {md}");
        assert!(!skills_dir(home.path()).join(old).exists(), "{old} is left behind");
    }
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(manifest_path(home.path())).unwrap()).unwrap();
    assert_eq!(manifest["release"], release);
    let mut names: Vec<&str> = RENAMES.iter().map(|(new, _)| *new).chain(["inspan-merger", "review-loop"]).collect();
    names.sort();
    assert_eq!(manifest["skills"], json!(names), "update adds the skills new to this release");
    let (ok, st) = status_json(home.path());
    assert!(ok, "{st}");
    assert_eq!(st["installed"], release);
}

const OLD_MD: &str =
    "---\nname: t3-worker\ndescription: d\nmetadata:\n  t3-codemode-release: \"0.26.0\"\n---\nold body\n";

fn legacy_copy(paths: &Paths, skill_md: &str) {
    let dir = paths.dir.join("t3-worker");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), skill_md).unwrap();
    std::fs::write(dir.join("procedure.md"), "old procedure\n").unwrap();
}

#[test]
fn a_legacy_skill_stamped_before_the_rename_is_ours_and_retired_on_install_or_update() {
    for mode in [Mode::Install, Mode::Update] {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), None);
        legacy_copy(&paths, OLD_MD);
        let b = bundle("0.30.0", &[("inspan-worker/SKILL.md", MD)]);
        let st = skills::status(&paths, &b).unwrap();
        assert!(st.foreign.is_none(), "{st:?}");
        assert_eq!(st.fix.as_deref(), Some("inspan skills install"));
        let r = skills::sync(&paths, &b, Options { mode, force: false, take_over: false }).unwrap();
        assert_eq!(r.removed, ["t3-worker/SKILL.md", "t3-worker/procedure.md"], "{mode:?}");
        assert!(!paths.dir.join("t3-worker").exists());
        assert!(skills::status(&paths, &b).unwrap().current);
    }
}

#[test]
fn an_unstamped_legacy_copy_needs_a_take_over() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    legacy_copy(&paths, "---\nname: t3-worker\ndescription: d\n---\ncopied by hand\n");
    let b = bundle("0.30.0", &[("inspan-worker/SKILL.md", MD)]);
    let f = skills::status(&paths, &b).unwrap().foreign.unwrap();
    assert_eq!(
        (f.tool.as_str(), f.skills.as_slice(), f.differing_files),
        ("unknown", &["t3-worker".to_string()][..], 2)
    );
    let install = Options { mode: Mode::Install, force: false, take_over: false };
    let err = skills::sync(&paths, &b, install).unwrap_err();
    assert!(format!("{err:#}").contains("--take-over"), "{err:#}");
    assert!(paths.dir.join("t3-worker").join("SKILL.md").is_file());
    let r = skills::sync(&paths, &b, Options { take_over: true, ..install }).unwrap();
    assert_eq!(r.removed, ["t3-worker/SKILL.md", "t3-worker/procedure.md"]);
    assert!(skills::status(&paths, &b).unwrap().current);
}

#[test]
fn a_take_over_releases_npx_lock_entries_for_the_old_names() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path(), None);
    legacy_copy(&paths, "---\nname: t3-worker\ndescription: d\n---\nfrom npx\n");
    std::fs::write(&paths.lock, r#"{"version":3,"skills":{"t3-worker":{"source":"acme/widgets","commit":"abc"}}}"#)
        .unwrap();
    let b = bundle("0.30.0", &[("inspan-worker/SKILL.md", MD)]);
    let f = skills::status(&paths, &b).unwrap().foreign.unwrap();
    assert_eq!((f.tool.as_str(), f.skills.as_slice()), ("npx skills", &["t3-worker".to_string()][..]));
    let r = skills::sync(&paths, &b, Options { mode: Mode::Install, force: false, take_over: true }).unwrap();
    assert_eq!(r.released_from_lock, ["t3-worker"]);
    assert!(!paths.dir.join("t3-worker").exists());
    assert!(skills::status(&paths, &b).unwrap().current);
}

#[cfg(unix)]
const SKILLS: [&str; 7] = [
    "inspan-merger",
    "inspan-overseer",
    "inspan-setup",
    "inspan-ticket",
    "inspan-worker",
    "inspan-workflow",
    "review-loop",
];

#[cfg(unix)]
fn claude_skill(home: &Path, name: &str) -> PathBuf {
    home.join(".claude").join("skills").join(name)
}

#[cfg(unix)]
#[test]
fn update_over_a_v0_26_0_install_relinks_claude_code_to_the_new_names() {
    let home = tempfile::tempdir().unwrap();
    v026_install(home.path());
    std::fs::create_dir_all(home.path().join(".claude").join("skills")).unwrap();
    for (_, old) in RENAMES {
        std::os::unix::fs::symlink(skills_dir(home.path()).join(old), claude_skill(home.path(), old)).unwrap();
    }
    let mine = home.path().join("my-ticket");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::remove_file(claude_skill(home.path(), "t3-ticket")).unwrap();
    std::os::unix::fs::symlink(&mine, claude_skill(home.path(), "t3-ticket")).unwrap();

    let out = inspan(home.path(), &["skills", "update", "--json"]);
    assert!(out.status.success(), "{}", text(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["claudeLinks"]["unlinked"], json!(["setup-t3-workflow", "t3-overseer", "t3-worker", "t3-workflow"]));
    for (new, old) in RENAMES {
        assert!(std::fs::canonicalize(claude_skill(home.path(), new)).unwrap().ends_with(new), "{new}");
        if old != "t3-ticket" {
            assert!(std::fs::symlink_metadata(claude_skill(home.path(), old)).is_err(), "{old} is still linked");
        }
    }
    assert_eq!(std::fs::read_link(claude_skill(home.path(), "t3-ticket")).unwrap(), mine);
}

#[cfg(unix)]
#[test]
fn install_links_every_skill_into_claude_codes_folder() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".claude")).unwrap();
    let out = inspan(home.path(), &["skills", "install"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("for Claude Code"), "{}", text(&out));
    for name in SKILLS {
        let link = claude_skill(home.path(), name);
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "{name}");
        assert_eq!(
            std::fs::canonicalize(&link).unwrap(),
            std::fs::canonicalize(skills_dir(home.path()).join(name)).unwrap()
        );
    }
    let (ok, st) = status_json(home.path());
    assert!(ok);
    assert!(st["claudeLinks"].as_array().unwrap().iter().all(|l| l["state"] == "linked"), "{st}");
    let again = inspan(home.path(), &["skills", "update", "--json"]);
    let v: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(v["claudeLinks"]["made"], json!([]));
}

#[test]
fn no_claude_folder_means_no_links_and_no_complaint() {
    let home = tempfile::tempdir().unwrap();
    let out = inspan(home.path(), &["skills", "install"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!home.path().join(".claude").exists());
    let out = inspan(home.path(), &["skills", "status"]);
    assert!(out.status.success());
    assert!(!text(&out).contains("Claude Code"), "{}", text(&out));
}

#[cfg(unix)]
#[test]
fn a_real_folder_in_claudes_place_is_kept_and_only_reported() {
    let home = tempfile::tempdir().unwrap();
    let mine = claude_skill(home.path(), "inspan-ticket");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join("SKILL.md"), "mine\n").unwrap();
    let out = inspan(home.path(), &["skills", "install"]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(std::fs::read_to_string(mine.join("SKILL.md")).unwrap(), "mine\n");
    assert!(!std::fs::symlink_metadata(&mine).unwrap().file_type().is_symlink());
    assert!(std::fs::symlink_metadata(claude_skill(home.path(), "inspan-worker")).unwrap().file_type().is_symlink());
    let out = inspan(home.path(), &["skills", "status"]);
    assert!(out.status.success(), "a Claude Code copy never fails the status: {}", text(&out));
    assert!(text(&out).contains("is not a link to"), "{}", text(&out));
}

#[cfg(unix)]
#[test]
fn a_link_elsewhere_is_left_alone_and_a_removed_link_is_reported() {
    let home = tempfile::tempdir().unwrap();
    let other = home.path().join("elsewhere");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::create_dir_all(home.path().join(".claude").join("skills")).unwrap();
    std::os::unix::fs::symlink(&other, claude_skill(home.path(), "inspan-overseer")).unwrap();
    assert!(inspan(home.path(), &["skills", "install"]).status.success());
    assert_eq!(std::fs::read_link(claude_skill(home.path(), "inspan-overseer")).unwrap(), other);
    std::fs::remove_file(claude_skill(home.path(), "inspan-worker")).unwrap();
    let out = inspan(home.path(), &["skills", "status"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("Claude Code does not see inspan-worker"), "{}", text(&out));
    let (_, st) = status_json(home.path());
    assert_eq!(st["current"], true);
}

#[cfg(unix)]
#[test]
fn claude_config_dir_picks_the_folder_to_link_into() {
    let home = tempfile::tempdir().unwrap();
    let cfg = home.path().join("claude-2");
    std::fs::create_dir(&cfg).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(["skills", "install"])
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("CLAUDE_CONFIG_DIR", &cfg)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("CODEX_HOME")
        .env_remove("T3WF_CONFIG")
        .env_remove("T3CODE_HOME")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(std::fs::symlink_metadata(cfg.join("skills").join("inspan-workflow")).is_ok());
    assert!(!home.path().join(".claude").exists());
}

#[cfg(unix)]
#[test]
fn npx_relative_links_count_as_linked_after_a_take_over() {
    let home = tempfile::tempdir().unwrap();
    npx_install(home.path(), false);
    std::fs::create_dir_all(home.path().join(".claude").join("skills")).unwrap();
    for name in SKILLS {
        std::os::unix::fs::symlink(format!("../../.agents/skills/{name}"), claude_skill(home.path(), name)).unwrap();
    }
    let out = inspan(home.path(), &["skills", "install", "--take-over", "--json"]);
    assert!(out.status.success(), "{}", text(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["claudeLinks"]["made"], json!([]));
    assert!(v["claudeLinks"]["links"].as_array().unwrap().iter().all(|l| l["state"] == "linked"), "{v}");
}

#[test]
fn takeover_over_a_pre_retirement_bundle_removes_retired_python_and_role_files() {
    let home = tempfile::tempdir().unwrap();
    npx_install(home.path(), false);
    let retired = [
        "setup-t3-workflow/scripts/setup_workflow.py",
        "t3-overseer/t3-role.json",
        "t3-ticket/t3-role.json",
        "t3-worker/t3-role.json",
        "t3-workflow/defaults.json",
        "t3-workflow/scripts/slots.py",
        "t3-workflow/scripts/t3api.py",
        "t3-workflow/scripts/t3wf.py",
    ];
    for rel in retired {
        let p = rel.split('/').fold(skills_dir(home.path()), |acc, part| acc.join(part));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "old\n").unwrap();
    }

    let out = inspan(home.path(), &["skills", "install", "--take-over", "--json"]);
    assert!(out.status.success(), "{}", text(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let removed: Vec<&str> = v["removed"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(removed, retired);
    for rel in retired {
        let p = rel.split('/').fold(skills_dir(home.path()), |acc, part| acc.join(part));
        assert!(!p.exists(), "{rel} should have been removed on takeover");
    }
    assert!(!skills_dir(home.path()).join("t3-workflow").join("scripts").exists());
    assert!(!skills_dir(home.path()).join("setup-t3-workflow").join("scripts").exists());
}

#[cfg(unix)]
#[test]
fn takeover_refuses_to_delete_retired_files_through_a_symlinked_parent() {
    let home = tempfile::tempdir().unwrap();
    npx_install(home.path(), false);
    let outside = home.path().join("other-checkout");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("t3wf.py"), "outside\n").unwrap();
    std::fs::create_dir_all(skills_dir(home.path()).join("t3-workflow")).unwrap();
    std::os::unix::fs::symlink(&outside, skills_dir(home.path()).join("t3-workflow").join("scripts")).unwrap();

    let out = inspan(home.path(), &["skills", "install", "--take-over", "--json"]);
    assert!(out.status.success(), "{}", text(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let removed: Vec<&str> = v["removed"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let kept: Vec<&str> = v["kept"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!removed.contains(&"t3-workflow/scripts/t3wf.py"), "{removed:?}");
    assert!(kept.contains(&"t3-workflow/scripts/t3wf.py"), "{kept:?}");
    assert_eq!(std::fs::read_to_string(outside.join("t3wf.py")).unwrap(), "outside\n");
}

#[cfg(unix)]
fn antigravity_skill(home: &Path, name: &str) -> PathBuf {
    home.join(".gemini").join("config").join("skills").join(name)
}

#[cfg(unix)]
#[test]
fn install_links_every_skill_into_antigravitys_folder() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".gemini").join("antigravity")).unwrap();
    let out = inspan(home.path(), &["skills", "install"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("for Antigravity"), "{}", text(&out));
    for name in SKILLS {
        assert_eq!(
            std::fs::canonicalize(antigravity_skill(home.path(), name)).unwrap(),
            std::fs::canonicalize(skills_dir(home.path()).join(name)).unwrap()
        );
    }
    let (ok, st) = status_json(home.path());
    assert!(ok);
    assert!(st["antigravityLinks"].as_array().unwrap().iter().all(|l| l["state"] == "linked"), "{st}");
    std::fs::remove_file(antigravity_skill(home.path(), "inspan-worker")).unwrap();
    let out = inspan(home.path(), &["skills", "status"]);
    assert!(text(&out).contains("Antigravity does not see inspan-worker"), "{}", text(&out));
    let again = inspan(home.path(), &["skills", "update", "--json"]);
    let v: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(v["antigravityLinks"]["made"], json!(["inspan-worker"]));
}

#[test]
fn a_gemini_folder_without_antigravity_gets_no_links() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".gemini")).unwrap();
    let out = inspan(home.path(), &["skills", "install"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!home.path().join(".gemini").join("config").exists());
    assert!(!text(&inspan(home.path(), &["skills", "status"])).contains("Antigravity"));
}

#[cfg(unix)]
#[test]
fn gemini_home_picks_the_antigravity_folder_to_link_into() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join("profile");
    std::fs::create_dir_all(profile.join("config")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_inspan"))
        .args(["skills", "install"])
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("GEMINI_HOME", &profile)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME")
        .env_remove("T3WF_CONFIG")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(std::fs::symlink_metadata(profile.join("config").join("skills").join("inspan-workflow")).is_ok());
    assert!(!home.path().join(".gemini").exists());
}
