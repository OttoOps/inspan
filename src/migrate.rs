use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

use crate::config::{Config, LEGACY_BOARD_TICKET_KEYS};
use crate::doctor::Findings;
use crate::platform;
use crate::slots::{self, Folders};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Service,
    Workflow,
    Repo,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Service => "service config",
            Kind::Workflow => "workflow config",
            Kind::Repo => "repo config",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pair {
    pub kind: Kind,
    pub legacy: PathBuf,
    pub new: PathBuf,
}

pub struct Paths {
    pub pairs: Vec<Pair>,
    pub service: PathBuf,
    pub workflow: PathBuf,
    pub repo: Option<PathBuf>,
}

pub fn paths(folders: &Folders, repo: Option<&Path>) -> Paths {
    let mut pairs = Vec::new();
    let service = match std::env::var_os("INSPAN_CONFIG").filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let new = platform::config_dir().join("config.json");
            pairs.push(Pair {
                kind: Kind::Service,
                legacy: platform::legacy_config_dir().join("config.json"),
                new: new.clone(),
            });
            new
        }
    };
    if folders.legacy_config != folders.config {
        pairs.push(Pair { kind: Kind::Workflow, legacy: folders.legacy_config.clone(), new: folders.config.clone() });
    }
    if let Some(root) = repo {
        pairs.push(Pair {
            kind: Kind::Repo,
            legacy: root.join(slots::LEGACY_REPO_CONFIG_FILE),
            new: root.join(slots::REPO_CONFIG_FILE),
        });
    }
    Paths { pairs, service, workflow: folders.config.clone(), repo: repo.map(Path::to_path_buf) }
}

fn present(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

fn command(p: &Pair) -> String {
    match p.kind {
        Kind::Repo => {
            let root = p.new.parent().unwrap_or(Path::new("."));
            format!("inspan migrate --repo {}", shell_quote(&root.display().to_string()))
        }
        _ => "inspan migrate".into(),
    }
}

fn shell_quote(arg: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-:".contains(c) || (cfg!(windows) && c == '\\');
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_string();
    }
    if cfg!(windows) { format!("'{}'", arg.replace('\'', "''")) } else { format!("'{}'", arg.replace('\'', "'\\''")) }
}

pub fn doctor(pairs: &[Pair]) -> Findings {
    let mut f = Findings::default();
    for p in pairs.iter().filter(|p| p.legacy.exists()) {
        let (label, legacy, new) = (p.kind.label(), p.legacy.display(), p.new.display());
        if p.new.exists() {
            f.warnings.push(format!(
                "{label}: {legacy} sits beside {new}; inspan reads only {new}, so edits to {legacy} no longer apply"
            ));
        } else {
            f.warnings.push(format!("{label}: {legacy} has not moved to {new}; run `{}`", command(p)));
        }
    }
    f
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub lines: Vec<String>,
    pub failed: bool,
    pub service_changed: bool,
}

impl Outcome {
    fn say(&mut self, line: String) {
        self.lines.push(line);
    }

    fn fail(&mut self, line: String) {
        self.failed = true;
        self.lines.push(line);
    }
}

pub fn run(paths: &Paths) -> Outcome {
    let mut out = Outcome::default();
    let mut workflow_held = false;
    for p in &paths.pairs {
        match copy_pair(p, &mut out) {
            Copied::Held if p.kind == Kind::Workflow => workflow_held = true,
            Copied::Yes if p.kind == Kind::Service => out.service_changed = true,
            _ => {}
        }
    }
    if paths.repo.is_none() {
        out.say(format!(
            "{}: not in a repository; pass --repo <path> to move its {}",
            Kind::Repo.label(),
            slots::LEGACY_REPO_CONFIG_FILE
        ));
    }
    move_board_keys(paths, workflow_held, &mut out);
    out
}

#[derive(PartialEq)]
enum Copied {
    No,
    Yes,
    Held,
}

fn copy_pair(p: &Pair, out: &mut Outcome) -> Copied {
    let (label, legacy, new) = (p.kind.label(), p.legacy.display(), p.new.display());
    if !p.legacy.exists() {
        out.say(format!("{label}: no {legacy}; nothing to copy"));
        return Copied::No;
    }
    if p.new.exists() {
        out.say(format!("{label}: {new} already exists; left it and {legacy} as they are"));
        return Copied::No;
    }
    if present(&p.new) {
        out.fail(format!("{label}: {new} is a link to a missing file; remove it, then run migrate again"));
        return Copied::Held;
    }
    let raw = match std::fs::read(&p.legacy) {
        Ok(r) => r,
        Err(e) => {
            out.fail(format!("{label}: cannot read {legacy} ({e}); nothing copied"));
            return Copied::Held;
        }
    };
    if let Err(why) = check(p, &raw) {
        out.fail(format!("{label}: {legacy} is invalid, so it was not copied: {why}; fix it, then run migrate again"));
        return Copied::Held;
    }
    match write_new(&p.new, &raw, &p.legacy) {
        Ok(()) => {
            let commit = if p.kind == Kind::Repo { "; commit the new file with the repository" } else { "" };
            out.say(format!("{label}: copied {legacy} to {new}; {legacy} is unchanged{commit}"));
            Copied::Yes
        }
        Err(e) => {
            out.fail(format!("{label}: not copied to {new}: {e:#}"));
            Copied::Held
        }
    }
}

fn check(p: &Pair, raw: &[u8]) -> std::result::Result<(), String> {
    match p.kind {
        Kind::Service => {
            let v: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
            Config::from_value(v).map(|_| ()).map_err(|e| format!("{e:#}"))
        }
        Kind::Workflow | Kind::Repo => {
            let cfg = slots::parse_user_config(&p.legacy, raw)?;
            let name = p.legacy.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let problems = match p.kind {
                Kind::Repo => slots::validate_repo_config(&cfg, &name),
                _ => slots::validate_config(&cfg, &name),
            };
            if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
        }
    }
}

fn write_new(path: &Path, bytes: &[u8], like: &Path) -> Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).context("a file path has a parent")?;
    if !dir.exists() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        #[cfg(unix)]
        if let Some(meta) = like.parent().and_then(|d| std::fs::metadata(d).ok()) {
            std::fs::set_permissions(dir, meta.permissions())
                .with_context(|| format!("setting the permissions of {}", dir.display()))?;
        }
    }
    let perms = std::fs::metadata(like).with_context(|| format!("reading {}", like.display()))?.permissions();
    write_file(path, bytes, perms, false)
}

fn write_file(path: &Path, bytes: &[u8], perms: std::fs::Permissions, replace: bool) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".inspan-tmp");
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, std::os::unix::fs::PermissionsExt::mode(&perms) & 0o777);
    let written = opts
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::set_permissions(&tmp, perms));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("writing {}", tmp.display()));
    }
    if !replace && present(path) {
        let _ = std::fs::remove_file(&tmp);
        bail!("{} appeared while migrate ran; left it as it is", path.display());
    }
    std::fs::rename(&tmp, path)
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
        .with_context(|| format!("replacing {}", path.display()))
}

fn replace_json(path: &Path, v: &Value, like: &Path) -> Result<()> {
    let mut text = serde_json::to_string_pretty(v)?;
    text.push('\n');
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let source = if path.exists() { path } else { like };
    let perms = std::fs::metadata(source).with_context(|| format!("reading {}", source.display()))?.permissions();
    write_file(path, text.as_bytes(), perms, true)
}

fn move_board_keys(paths: &Paths, workflow_held: bool, out: &mut Outcome) {
    let (service, workflow) = (&paths.service, &paths.workflow);
    let label = "board keys";
    if platform::lies_in(service, &platform::legacy_config_dir()) {
        out.say(format!("{label}: {} is a legacy file, so migrate leaves its board keys there", service.display()));
        return;
    }
    let Ok(text) = std::fs::read_to_string(service) else { return };
    let Ok(mut raw) = serde_json::from_str::<Value>(&text) else {
        out.fail(format!("{label}: {} is not valid JSON; nothing moved", service.display()));
        return;
    };
    let keys: Vec<&str> = match raw.get("board").and_then(Value::as_object) {
        Some(b) => LEGACY_BOARD_TICKET_KEYS.iter().copied().filter(|k| b.contains_key(*k)).collect(),
        None => Vec::new(),
    };
    if keys.is_empty() {
        return;
    }
    let names = keys.iter().map(|k| format!("board.{k}")).collect::<Vec<_>>().join(", ");
    if workflow_held {
        out.fail(format!(
            "{label}: {names} stay in {}, because the workflow config has not moved to {}",
            service.display(),
            workflow.display()
        ));
        return;
    }
    let spec = match Config::from_value(raw.clone()) {
        Ok(cfg) => cfg.board.legacy_ticket_spec(),
        Err(e) => {
            out.fail(format!("{label}: {} is invalid ({e:#}); nothing moved", service.display()));
            return;
        }
    };
    let mut wf = match slots::load_user_config(workflow) {
        Ok(m) => m,
        Err(e) => {
            out.fail(format!("{label}: {e}; nothing moved"));
            return;
        }
    };
    let existing = wf.get("models").and_then(|m| m.get("ticket")).is_some();
    let wrote_workflow = match (&spec, existing) {
        (Some(spec), false) => {
            if wf.is_empty() {
                wf.insert("version".into(), json!(slots::CONFIG_VERSION));
            }
            let models = wf.entry("models").or_insert_with(|| Value::Object(Map::new()));
            let Some(models) = models.as_object_mut() else {
                out.fail(format!("{label}: models in {} is not an object; nothing moved", workflow.display()));
                return;
            };
            models.insert("ticket".into(), Value::Object(spec.clone()));
            let problems = slots::validate_config(&wf, slots::USER_CONFIG_FILE);
            if !problems.is_empty() {
                out.fail(format!(
                    "{label}: nothing moved, since models.ticket would be invalid: {}",
                    problems.join("; ")
                ));
                return;
            }
            true
        }
        _ => false,
    };
    if let Some(board) = raw.get_mut("board").and_then(Value::as_object_mut) {
        for k in &keys {
            board.remove(*k);
        }
        if board.is_empty()
            && let Some(o) = raw.as_object_mut()
        {
            o.remove("board");
        }
    }
    if let Err(e) = Config::from_value(raw.clone()) {
        out.fail(format!("{label}: {} would be invalid without {names} ({e:#}); nothing moved", service.display()));
        return;
    }
    if wrote_workflow && let Err(e) = replace_json(workflow, &Value::Object(wf), service) {
        out.fail(format!("{label}: not moved: {e:#}"));
        return;
    }
    if let Err(e) = replace_json(service, &raw, service) {
        out.fail(format!("{label}: removing {names} from {}: {e:#}", service.display()));
        return;
    }
    out.service_changed = true;
    let (service, workflow) = (service.display(), workflow.display());
    out.say(match (&spec, existing) {
        (Some(spec), false) => format!(
            "{label}: moved {names} into models.ticket ({}) in {workflow}, and removed {} from {service}",
            Value::Object(spec.clone()),
            if keys.len() == 1 { "it" } else { "them" }
        ),
        (Some(_), true) => format!(
            "{label}: {workflow} already sets models.ticket, which wins; removed {names} from {service} without moving them"
        ),
        (None, _) => format!("{label}: removed {names} from {service}; they set nothing"),
    });
}

pub fn shared_state_note(config_dir: &Path, new_state: &Path, legacy_state: &Path) -> Option<String> {
    let holds = |d: &Path| d.join(platform::STORE_FILE).exists();
    (config_dir == new_state && holds(legacy_state) && !holds(new_state)).then(|| {
        format!(
            "state: inspan's store stays in {}; {} now holds config files, so the service keeps using the store where it is",
            legacy_state.display(),
            new_state.display()
        )
    })
}

pub fn restart_note(service: &Path) -> String {
    format!("restart the service so it reads {}: {}", service.display(), platform::SERVICE.restart)
}

pub fn is_repo(root: &Path) -> bool {
    root.join(".git").exists()
}

#[cfg(test)]
mod tests {
    use super::{shared_state_note, shell_quote};

    #[test]
    fn repo_paths_are_quoted_for_the_shell() {
        assert_eq!(shell_quote("/home/me/repo"), "/home/me/repo");
        if cfg!(windows) {
            assert_eq!(shell_quote("C:\\My Repo\\it's"), "'C:\\My Repo\\it''s'");
        } else {
            assert_eq!(shell_quote("/tmp/a b/$HOME&x"), "'/tmp/a b/$HOME&x'");
            assert_eq!(shell_quote("/tmp/it's"), "'/tmp/it'\\''s'");
            assert_eq!(shell_quote("/tmp/repo\\name"), "'/tmp/repo\\name'");
        }
    }

    #[test]
    fn the_state_note_shows_only_where_config_and_state_share_a_dir() {
        let dir = tempfile::tempdir().unwrap();
        let (new, legacy) = (dir.path().join("inspan"), dir.path().join("t3-codemode"));
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("store.db"), "").unwrap();
        assert!(shared_state_note(&new, &new, &legacy).is_some());
        assert!(shared_state_note(&dir.path().join("config"), &new, &legacy).is_none());
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("store.db"), "").unwrap();
        assert!(shared_state_note(&new, &new, &legacy).is_none());
    }
}
