use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::github_app::REVIEWER_ENV;

pub const DIR: &str = "reviewer";
const GH_DIR: &str = "gh";
const GITCONFIG: &str = "gitconfig";
const GITCONFIG_TEXT: &str = "[credential]\n\thelper =\n";
pub const BLANKED: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_VALUE_0",
    "GIT_CONFIG_VALUE_1",
];
const FIXED: &[(&str, &str)] = &[
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_CONFIG_COUNT", "2"),
    ("GIT_CONFIG_KEY_0", "credential.helper"),
    ("GIT_CONFIG_KEY_1", "core.askPass"),
    (REVIEWER_ENV, "1"),
];
const GH_CONFIG_DIR: &str = "GH_CONFIG_DIR";
const GIT_CONFIG_GLOBAL: &str = "GIT_CONFIG_GLOBAL";

pub fn gh_config_dir(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR).join(GH_DIR)
}

pub fn git_config_global(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR).join(GITCONFIG)
}

pub fn variables(state_dir: &Path) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = BLANKED.iter().map(|n| (n.to_string(), String::new())).collect();
    vars.push((GH_CONFIG_DIR.into(), gh_config_dir(state_dir).to_string_lossy().into_owned()));
    vars.push((GIT_CONFIG_GLOBAL.into(), git_config_global(state_dir).to_string_lossy().into_owned()));
    vars.extend(FIXED.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    vars
}

pub fn t3_environment(state_dir: &Path) -> Value {
    json!(
        variables(state_dir).into_iter().map(|(name, value)| json!({"name": name, "value": value})).collect::<Vec<_>>()
    )
}

pub fn prepare(state_dir: &Path) -> Result<()> {
    let gh = gh_config_dir(state_dir);
    std::fs::create_dir_all(&gh).with_context(|| format!("creating {}", gh.display()))?;
    let dir = gh.parent().unwrap_or(&gh);
    for d in [dir, gh.as_path()] {
        let meta = std::fs::symlink_metadata(d).with_context(|| format!("reading {}", d.display()))?;
        if !meta.is_dir() {
            anyhow::bail!("{} is not a plain directory; remove it so inspan can create one", d.display());
        }
    }
    restrict(dir, &gh)?;
    if holds_gh_login(&gh) {
        anyhow::bail!("{} holds a gh login (hosts.yml); remove it so review threads have none", gh.display());
    }
    let git = git_config_global(state_dir);
    let tmp = dir.join(format!(".{GITCONFIG}.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, GITCONFIG_TEXT.as_bytes()))
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &git).with_context(|| format!("writing {}", git.display()))?;
    Ok(())
}

#[cfg(unix)]
fn restrict(dir: &Path, gh: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for d in [dir, gh] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("restricting {}", d.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_dir: &Path, _gh: &Path) -> Result<()> {
    Ok(())
}

fn holds_gh_login(dir: &Path) -> bool {
    dir.join("hosts.yml").exists()
}

fn git_helpers(config: &Path) -> Option<Vec<String>> {
    let out = Command::new("git")
        .args(["config", "--file"])
        .arg(config)
        .args(["--includes", "-z", "--get-regexp", r"^credential\..*helper$"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    match out.status.code() {
        Some(0) | Some(1) => {}
        _ => return None,
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(
        text.split('\0')
            .filter_map(|e| e.split_once('\n').map(|(_, v)| v.trim().to_string()))
            .filter(|v| !v.is_empty())
            .collect(),
    )
}

pub fn leak(environment: &Value) -> Option<String> {
    let entries = environment.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut seen = std::collections::BTreeSet::new();
    for name in entries.iter().filter_map(|e| e["name"].as_str()) {
        if !seen.insert(name.to_ascii_uppercase()) {
            return Some(format!("{name} is set more than once"));
        }
    }
    let entry = |name: &str| entries.iter().find(|e| e["name"].as_str() == Some(name));
    let value = |name: &str| {
        entry(name).and_then(|e| {
            let secret = e["secret"].is_object() || e["sensitive"] == json!(true) || e["valueRedacted"] == json!(true);
            if secret { None } else { e["value"].as_str() }
        })
    };
    for name in BLANKED {
        if value(name) != Some("") {
            return Some(format!("{name} is not set to empty"));
        }
    }
    for (name, want) in FIXED {
        if value(name) != Some(*want) {
            return Some(format!("{name} is not {want}"));
        }
    }
    let gh = value(GH_CONFIG_DIR).filter(|v| !v.trim().is_empty());
    let Some(gh) = gh else { return Some(format!("{GH_CONFIG_DIR} is not set")) };
    if holds_gh_login(Path::new(gh)) {
        return Some(format!("{GH_CONFIG_DIR} {gh} holds a gh login"));
    }
    let git = value(GIT_CONFIG_GLOBAL).filter(|v| !v.trim().is_empty());
    let Some(git) = git else { return Some(format!("{GIT_CONFIG_GLOBAL} is not set")) };
    if !Path::new(git).is_file() {
        return Some(format!("{GIT_CONFIG_GLOBAL} {git} is not a file"));
    }
    match git_helpers(Path::new(git)) {
        None => Some(format!("git cannot read {GIT_CONFIG_GLOBAL} {git}")),
        Some(helpers) if !helpers.is_empty() => Some(format!("{GIT_CONFIG_GLOBAL} {git} names a credential helper")),
        Some(_) => None,
    }
}

pub fn credential_free(provider_instances: &Value) -> Vec<String> {
    provider_instances
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, i)| i["enabled"] != json!(false) && leak(&i["environment"]).is_none())
        .map(|(id, _)| id.clone())
        .collect()
}

pub const SETUP_HINT: &str =
    "run `inspan github-app reviewer-env` and give a T3 provider instance the environment it prints";
