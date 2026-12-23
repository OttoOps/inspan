use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use std::collections::HashSet;

use anyhow::Result;

use crate::agent_link::{self, Agent, LinkState};
use crate::board::{BOARD, parse_github_issue_only};
use crate::clock::{Clock, iso, minutes_since};
use crate::config::{Config, RemoteMode};
use crate::drift::{self, Home};
use crate::family::model_family;
use crate::field;
use crate::issues::issue_key;
use crate::platform;
use crate::skills::Bundle;
use crate::slots::{self, Caller, Caps, Enabled, Folders, Inputs, PoolLook, Resolved, Side};
use crate::store::{DroppedLaunch, InstanceFolder, LaunchStage, Pending, Store};
use crate::tailscale::{TailscaleRunner, check_serve_listener, proxy_matches_local_port};

#[derive(Debug, Default)]
pub struct Findings {
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    pub info: Vec<String>,
}

impl Findings {
    pub fn extend(&mut self, other: Findings) {
        self.problems.extend(other.problems);
        self.warnings.extend(other.warnings);
        self.info.extend(other.info);
    }
}

pub fn skills(home: &Home, bundle: &Bundle, served: Option<&str>) -> Findings {
    let mut f = Findings::default();
    let d = drift::check(home, bundle);
    let stale = served.zip(d.installed.as_deref()).filter(|(s, i)| drift::newer(i, s));
    if let Some((s, i)) = stale {
        f.problems.push(format!(
            "service: runs inspan {s}, but the workflow skills are at {i}; restart the service to load {i}: {}",
            platform::SERVICE.restart
        ));
        if d.service_stale {
            return f;
        }
    }
    if let Some(e) = &d.error {
        f.problems.push(format!("skills: {e}"));
    } else if !d.present {
        f.warnings.push("skills: inspan has not installed the workflow skills; run inspan skills install".into());
    } else if d.service_stale {
        let i = d.installed.as_deref().unwrap_or_default();
        f.warnings.push(format!("skills: at {i}, newer than this inspan {}; run doctor from inspan {i}", d.release));
    } else if !d.current {
        let fix = if d.fixes.is_empty() { "inspan skills update".to_string() } else { d.fixes.join(", then ") };
        f.problems.push(format!("skills: not current with release {}; fix: {fix}", d.release));
    } else if let Some(p) = &d.problem {
        f.problems.push(format!("setup: {p}"));
    } else if !d.fixes.is_empty() {
        f.warnings.push(format!("setup: {}", d.fixes.join(", then ")));
    }
    f
}

pub fn stale_copies(home: &Home, bundle: &Bundle, codex: &Path) -> Findings {
    let mut f = Findings::default();
    let names = bundle.skills();
    for agent in Agent::all(&home.env) {
        for l in agent_link::check(&agent, &home.paths.dir, &names) {
            if l.state == LinkState::Taken {
                f.problems.push(format!(
                    "skills: {} is a copy, not a link to {}, so {} loads it instead; remove it and run inspan skills update",
                    l.path.display(),
                    l.target.display(),
                    agent.name
                ));
            }
        }
    }
    for name in &names {
        let path = codex.join("skills").join(name);
        let target = home.paths.dir.join(name);
        if std::fs::symlink_metadata(&path).is_ok() && slots::realpath(&path) != slots::realpath(&target) {
            f.problems.push(format!(
                "skills: {} is a copy, not a link to {}, so Codex loads it instead; remove it",
                path.display(),
                target.display()
            ));
        }
    }
    f
}

fn t3wf_state(folders: &Folders) -> PathBuf {
    let var = |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(p) = var("T3WF_STATE_DIR") {
        return p;
    }
    var("XDG_STATE_HOME").unwrap_or_else(|| folders.home.join(".local").join("state")).join("t3-workflow")
}

pub fn t3wf_leftovers(folders: &Folders) -> Findings {
    let mut f = Findings::default();
    let units = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| folders.home.join(".config"))
        .join("systemd")
        .join("user");
    for unit in ["t3wf-tick.timer", "cbrip-t3wf-tick.timer"] {
        if units.join(unit).exists() {
            f.warnings.push(format!(
                "t3wf: {} is installed; the inspan service watches links itself",
                units.join(unit).display()
            ));
        }
    }
    let links = t3wf_state(folders).join("v2").join("links.json");
    if let Ok(raw) = std::fs::read(&links)
        && let Ok(v) = serde_json::from_slice::<Value>(&raw)
    {
        let open = v["links"].as_object().map_or(0, |m| m.values().filter(|l| l["closed"] != true).count());
        let queued = v["outbox"].as_array().map_or(0, Vec::len);
        if open > 0 || queued > 0 {
            f.warnings.push(format!(
                "t3wf: {} has {open} open link(s) and {queued} undelivered message(s); keep it until they close",
                links.display()
            ));
        } else {
            f.warnings
                .push(format!("t3wf: {} has no open links or undelivered messages; safe to delete", links.display()));
        }
    }
    f
}

const LEGACY_TOOLS: &str = "mcp__t3cm__";
const TOOLS: &str = "mcp__inspan__";
const RULE_KEYS: [&str; 15] = [
    "permissions",
    "allow",
    "ask",
    "deny",
    "allowedtools",
    "disallowedtools",
    "hooks",
    "autoapprove",
    "alwaysallow",
    "allowed",
    "exclude",
    "excludetools",
    "includetools",
    "coretools",
    "trust",
];

pub fn harness_configs(env: &crate::steps::Env, root: &Path) -> Vec<PathBuf> {
    let mut files = vec![
        env.claude.join("settings.json"),
        env.claude.join("settings.local.json"),
        env.claude_json.clone(),
        root.join(".claude").join("settings.json"),
        root.join(".claude").join("settings.local.json"),
        env.codex.join("config.toml"),
        env.codex.join("hooks.json"),
        env.gemini.join("settings.json"),
    ];
    let profiles = env.t3_home.join("userdata").join("providers").join("antigravity");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&profiles)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|p| std::fs::read_dir(p.path().join("config")).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    found.sort();
    files.extend(found);
    files.dedup();
    files
}

fn rule_path(path: &[String]) -> bool {
    path.iter().any(|k| RULE_KEYS.contains(&k.to_ascii_lowercase().as_str()))
}

fn note(text: &str, path: &[String], hits: &mut Vec<(String, String, bool)>) {
    if text.contains(LEGACY_TOOLS) && rule_path(path) {
        hits.push((path.join("."), text.to_string(), path.iter().any(|k| k.eq_ignore_ascii_case("hooks"))));
    }
}

fn walk(v: &Value, path: &mut Vec<String>, hits: &mut Vec<(String, String, bool)>) {
    match v {
        Value::String(text) => note(text, path, hits),
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                path.push(i.to_string());
                walk(item, path, hits);
                path.pop();
            }
        }
        Value::Object(map) => {
            for (k, item) in map {
                path.push(k.clone());
                note(k, path, hits);
                walk(item, path, hits);
                path.pop();
            }
        }
        _ => {}
    }
}

pub fn legacy_tool_names(files: &[PathBuf]) -> Findings {
    let mut f = Findings::default();
    let fix = |text: &str| text.replace(LEGACY_TOOLS, TOOLS);
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        if !text.contains(LEGACY_TOOLS) {
            continue;
        }
        if file.extension().is_some_and(|x| x == "toml") {
            for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with('#')) {
                if line.contains(LEGACY_TOOLS) {
                    f.problems.push(format!(
                        "harness: {} line {} still names {LEGACY_TOOLS}: change `{}` to `{}`",
                        file.display(),
                        n + 1,
                        line.trim(),
                        fix(line.trim())
                    ));
                }
            }
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else { continue };
        let mut hits = Vec::new();
        walk(&v, &mut Vec::new(), &mut hits);
        for (at, value, hook) in hits {
            let what = if hook { "hook" } else { "permission entry" };
            f.problems.push(format!(
                "harness: {} {what} {at} still names {LEGACY_TOOLS}: change `{value}` to `{}`",
                file.display(),
                fix(&value)
            ));
        }
    }
    f
}

pub fn inspan_config(path: &Path) -> (Option<Config>, Findings) {
    let mut f = Findings::default();
    match Config::load(path) {
        Ok(c) => (Some(c), f),
        Err(e) => {
            f.problems.push(format!("inspan config {}: {e:#}", path.display()));
            (None, f)
        }
    }
}

pub fn pools(eff: &Value, cfg: Option<&Config>) -> Findings {
    let mut f = Findings::default();
    let Some(cfg) = cfg else { return f };
    let mut check = |at: String, m: &Value| {
        let specs: Vec<(String, &Value)> = match m["chain"].as_array() {
            Some(chain) => chain.iter().enumerate().map(|(i, c)| (format!("{at}[{i}]"), &c["spec"])).collect(),
            None => vec![(at, &m["spec"])],
        };
        for (at, spec) in specs {
            if let Some(pool) = spec["pool"].as_str()
                && !cfg.pools.contains_key(pool)
            {
                f.problems.push(format!("{at}: pool {pool} is not in inspan's config"));
            }
        }
    };
    for (role, m) in eff["models"].as_object().into_iter().flatten() {
        check(format!("model {role}"), m);
    }
    for p in eff["profiles"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or_default();
        for (role, m) in slots::profile_set_models(p) {
            check(format!("profile {name} model {role}"), m);
        }
    }
    for r in eff["roles"].as_array().into_iter().flatten().filter(|r| !slots::through_side(r)) {
        check(format!("role {}", r["role"].as_str().unwrap_or_default()), r);
    }
    f
}

fn driver_of(caps: Option<&Value>, instance: &str) -> Option<String> {
    caps?["providers"]
        .as_array()?
        .iter()
        .find(|p| p["providerInstanceId"].as_str() == Some(instance))
        .and_then(|p| p["driverKind"].as_str())
        .map(String::from)
}

fn spec_drivers(role: &str, m: &Value, caps: Option<&Value>, cfg: Option<&Config>) -> Option<BTreeSet<String>> {
    let spec = &m["spec"];
    if spec.is_null() {
        if role == slots::REVIEWER_ROLE {
            return None;
        }
        let d = driver_of(caps, slots::DEFAULT_PROVIDER).unwrap_or_else(|| slots::DEFAULT_PROVIDER.to_string());
        return Some(BTreeSet::from([d]));
    }
    if let Some(pool) = spec["pool"].as_str() {
        let pool = cfg?.pools.get(pool)?;
        if !pool.mixed
            && let Some(d) = &pool.driver
        {
            return Some(BTreeSet::from([d.clone()]));
        }
        let set: Option<BTreeSet<String>> = pool.members.iter().map(|m| driver_of(caps, &m.instance_id)).collect();
        return set.filter(|s| !s.is_empty());
    }
    if let Some(p) = spec["provider"].as_str() {
        if let Some(d) = driver_of(caps, p) {
            return Some(BTreeSet::from([d]));
        }
        let is_driver = caps?["providers"].as_array()?.iter().any(|x| x["driverKind"].as_str() == Some(p));
        return is_driver.then(|| BTreeSet::from([p.to_string()]));
    }
    let offers = slots::model_offers(caps?, spec["model"].as_str()?, None);
    let set: Option<BTreeSet<String>> = offers.iter().map(|(id, _)| driver_of(caps, id)).collect();
    set.filter(|s| !s.is_empty())
}

pub fn models_named(eff: &Value) -> Vec<String> {
    let mut entries: Vec<&Value> = eff["models"].as_object().into_iter().flatten().map(|(_, m)| m).collect();
    for p in eff["profiles"].as_array().into_iter().flatten() {
        entries.extend(p["models"].as_object().into_iter().flatten().map(|(_, m)| m));
    }
    entries.extend(eff["roles"].as_array().into_iter().flatten());
    let mut out: Vec<String> = Vec::new();
    for m in entries {
        let specs: Vec<&Value> = match m["chain"].as_array() {
            Some(chain) => chain.iter().map(|c| &c["spec"]).collect(),
            None => vec![&m["spec"]],
        };
        for spec in specs {
            if let Some(model) = spec["model"].as_str().filter(|m| !out.iter().any(|o| o == m)) {
                out.push(model.to_string());
            }
        }
    }
    out
}

fn shared_driver(models: &Value, caps: Option<&Value>, cfg: Option<&Config>) -> Option<String> {
    let worker = spec_drivers("worker", &models["worker"], caps, cfg)?;
    let reviewer = spec_drivers(slots::REVIEWER_ROLE, &models[slots::REVIEWER_ROLE], caps, cfg)?;
    (worker.len() == 1 && worker == reviewer).then(|| worker.into_iter().next()).flatten()
}

fn chain_against_worker(models: &Value, caps: Option<&Value>, cfg: Option<&Config>) -> Value {
    let sides = |name: &str| -> Option<Vec<Side>> {
        let pool = cfg?.pools.get(name)?;
        let side = |m: &crate::pools::PoolMember| Side {
            family: model_family(pool.model_of(m)).map(String::from),
            drivers: pool
                .driver
                .clone()
                .filter(|_| !pool.mixed)
                .or_else(|| driver_of(caps, &m.instance_id))
                .into_iter()
                .collect(),
            unready: None,
        };
        Some(pool.members.iter().map(side).collect())
    };
    let look = |name: &str, c: &Caller| match (cfg, sides(name)) {
        (None, _) => PoolLook::Unchecked,
        (Some(_), None) => PoolLook::Missing,
        (Some(_), Some(s)) => PoolLook::Ready {
            unlike: s.iter().any(|side| !slots::is_like(side, c)),
            verified: s.iter().any(|side| slots::is_unlike(side, c)),
        },
    };
    let caps = caps.map_or(Caps::Unchecked, |c| Caps::Got(c.clone()));
    let worker_pool = models["worker"]["spec"]["pool"].as_str().and_then(sides);
    let caller = Caller::worker(models, &caps, worker_pool.as_deref());
    let mut entry = models[slots::REVIEWER_ROLE].clone();
    slots::choose_reviewer(&mut entry, &caller, &caps, &look);
    entry
}

pub fn drivers(eff: &Value, caps: Option<&Value>, cfg: Option<&Config>) -> Findings {
    let mut f = Findings::default();
    let warn = |at: &str, d: &str| {
        format!(
            "{at}: models.worker and models.reviewer both run on the {d} driver, so the review is not independent; \
             give models.reviewer a model on another provider"
        )
    };
    let check = |at: &str, models: &Value, f: &mut Findings| {
        if models[slots::REVIEWER_ROLE]["chain"].is_array() {
            let reviewer = &models[slots::REVIEWER_ROLE];
            let local;
            let warning = match reviewer.get("workerWarning") {
                Some(w) => w.as_str(),
                None => {
                    local = chain_against_worker(models, caps, cfg);
                    local["warning"].as_str()
                }
            };
            if let Some(w) = warning {
                f.warnings.push(format!("{at}: models.reviewer: {w}"));
            }
        } else if let Some(d) = shared_driver(models, caps, cfg) {
            f.warnings.push(warn(at, &d));
        }
    };
    check("models", &eff["models"], &mut f);
    for p in eff["profiles"].as_array().into_iter().flatten() {
        let sets = slots::profile_set_models(p);
        if !sets.iter().any(|(role, _)| role == "worker" || role == slots::REVIEWER_ROLE) {
            continue;
        }
        check(&format!("profile {}", p["name"].as_str().unwrap_or_default()), &p["models"], &mut f);
    }
    f
}

pub fn legacy_board(cfg: Option<&Config>, workflow: &Path) -> Findings {
    let mut f = Findings::default();
    let Some(cfg) = cfg else { return f };
    let keys = &cfg.board.legacy_ticket_keys;
    if !keys.is_empty() {
        let names: Vec<String> = keys.iter().map(|k| format!("board.{k}")).collect();
        let ask_replacements: Vec<&str> = keys
            .iter()
            .filter_map(|k| match k.as_str() {
                "instanceId" => Some("board.askInstanceId"),
                "pool" => Some("board.askPool"),
                _ => None,
            })
            .collect();
        let (verb, pron) = if names.len() == 1 {
            ("is a legacy ticket launch setting", "it")
        } else {
            ("are legacy ticket launch settings", "them")
        };
        let base = format!("move {pron} into the models.ticket slot in {} with `inspan migrate`", workflow.display());
        let tail = if ask_replacements.is_empty() {
            base
        } else {
            let ask_list = ask_replacements.join(" and ");
            format!("{base}; they no longer apply to the ask box (use {ask_list} for the ask box instead)")
        };
        f.warnings.push(format!("inspan config: {} {verb}; {tail}", names.join(", ")));
    }
    f
}

pub fn service(health: Option<&Value>, unreachable: Option<&str>) -> Findings {
    let mut f = Findings::default();
    match (health, unreachable) {
        (_, Some(e)) => f.problems.push(format!("service: {e}")),
        (Some(h), None) if h["t3"]["connected"] != true => {
            let why = h["t3"]["lastError"].as_str().unwrap_or("no T3 connection yet");
            f.problems.push(format!("service: up, but not connected to T3 ({why})"));
        }
        _ => {}
    }
    f
}

pub fn jira_sites(cfg: Option<&Config>, health: Option<&Value>) -> Findings {
    let mut f = Findings::default();
    let (Some(cfg), Some(health)) = (cfg, health) else { return f };
    let list = |name: &str| health[name].as_array().into_iter().flatten();
    for (site, access) in &cfg.trackers.sites {
        let Some((upstream, adapter)) = access.bound() else { continue };
        let at = format!("trackers.sites.{}", field::segment(site));
        let served = list("jiraSites")
            .find(|s| s["site"] == **site && s["upstream"] == upstream && s["adapter"] == adapter.name());
        let Some(served) = served else {
            f.problems.push(format!(
                "{at}: the running service does not read this site through upstream {upstream}; restart inspan to apply the config"
            ));
            continue;
        };
        let Some(problem) = served["problem"].as_str() else {
            f.info.push(format!("{at}: upstream {upstream} is connected and offers the tools that read this site"));
            continue;
        };
        let status = list("upstreams").find(|u| u["name"] == upstream);
        let last = status.and_then(|u| u["lastError"].as_str()).map(|e| format!(" ({e})")).unwrap_or_default();
        match status.and_then(|u| u["state"].as_str()).filter(|_| served["reason"] == "unreachable") {
            Some("connecting") => f.warnings.push(format!("{at}: upstream {upstream} is still connecting{last}")),
            Some("idle") => f.warnings.push(format!(
                "{at}: upstream {upstream} is not connected{last}; the next read of this site connects it"
            )),
            _ => f.problems.push(format!("{at}: {problem}{last}")),
        }
    }
    f
}

fn intercepts_board_route(mount: &str) -> bool {
    let trimmed = mount.trim_end_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    trimmed == "/api" || trimmed.starts_with("/api/") || trimmed == "/pair" || trimmed.starts_with("/pair/")
}

pub fn remote_board(
    cfg: Option<&Config>,
    local_port: u16,
    health: Option<&Value>,
    ts: &dyn TailscaleRunner,
) -> Findings {
    let mut f = Findings::default();
    let Some(cfg) = cfg else { return f };
    let active = cfg.board.active_remote_config();

    // 1. Check config vs running service `/healthz["remote"]` drift.
    if let Some(health) = health {
        match health.get("remote").and_then(Value::as_object) {
            Some(svc_remote) => {
                let cfg_mode = active.as_ref().map(|(r, _)| r.mode).unwrap_or(RemoteMode::Off);
                let cfg_origin = active.as_ref().map(|(_, o)| o.canonical());
                let cfg_req_pair = active.as_ref().is_some_and(|(r, _)| r.pairing_enabled());
                let svc_mode = svc_remote.get("mode").and_then(Value::as_str).unwrap_or("off");
                let svc_origin = svc_remote.get("origin").and_then(Value::as_str);
                let svc_req_pair = svc_remote.get("requirePairing").and_then(Value::as_bool).unwrap_or(false);
                let allow_drift = match &active {
                    Some((r, _)) if r.mode == RemoteMode::Tailscale && !r.allow_users.is_empty() => {
                        let svc_src = svc_remote.get("allowUsersSource").and_then(Value::as_str);
                        let svc_users: Vec<&str> = svc_remote
                            .get("allowUsers")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).collect())
                            .unwrap_or_default();
                        let cfg_users: Vec<&str> = r.allow_users.iter().map(String::as_str).collect();
                        svc_src != Some("config") || svc_users != cfg_users
                    }
                    Some((r, _)) if r.mode == RemoteMode::Tailscale => {
                        svc_remote.get("allowUsersSource").and_then(Value::as_str) == Some("config")
                    }
                    _ => false,
                };
                if svc_mode != cfg_mode.as_str()
                    || svc_origin != cfg_origin.as_deref()
                    || svc_req_pair != cfg_req_pair
                    || allow_drift
                {
                    f.problems.push(format!(
                        "remote: config sets mode {:?} (origin {:?}, requirePairing={cfg_req_pair}), \
                         but the running service reports mode {svc_mode:?} (origin {svc_origin:?}, requirePairing={svc_req_pair}); \
                         restart inspan to apply",
                        cfg_mode.as_str(),
                        cfg_origin.as_deref()
                    ));
                }
            }
            None => {
                if let Some((remote, origin)) = &active {
                    f.problems.push(format!(
                        "remote: config enables mode {:?} ({}), but the running service does not report remote status \
                         (older inspan binary?); restart inspan to apply",
                        remote.mode.as_str(),
                        origin.canonical()
                    ));
                }
            }
        }
    }

    match active {
        Some((remote, origin)) if remote.mode == RemoteMode::Tailscale => {
            if ts.binary().is_none() {
                f.problems
                    .push("remote: board.remote.mode is \"tailscale\", but the tailscale CLI was not found".into());
                return f;
            }
            let mut ipv4 = None;
            match ts.status() {
                Err(e) => f.problems.push(format!("remote: tailscale status failed ({e:#})")),
                Ok(st) => {
                    ipv4 = st.ipv4;
                    if !st.is_running() {
                        let state = st.backend_state.as_deref().unwrap_or("unknown");
                        f.problems.push(format!("remote: Tailscale is not running (BackendState: {state})"));
                    }
                    match &st.dns_name {
                        None => f.problems.push(
                            "remote: Tailscale MagicDNS name is empty; enable MagicDNS in the Tailscale admin console"
                                .into(),
                        ),
                        Some(dns) if dns != &origin.host => f.problems.push(format!(
                            "remote: board.remote.origin host ({}) does not match this machine's Tailscale DNS name ({dns}); \
                             run `inspan board expose --tailscale` to update",
                            origin.host
                        )),
                        Some(_) => {}
                    }
                    if !st.has_cert_for(&origin.host) {
                        f.problems.push(format!(
                            "remote: Tailscale HTTPS certificates are not enabled for {}; \
                             enable HTTPS Certificates in the Tailscale admin console",
                            origin.host
                        ));
                    }
                    if remote.allow_users.is_empty() && st.host_login.is_none() {
                        f.problems.push(
                            "remote: cannot determine this machine's Tailscale user login and board.remote.allowUsers is empty; \
                             every remote request will be refused"
                                .into(),
                        );
                    }
                }
            }
            match ts.serve_status() {
                Err(e) => f.problems.push(format!("remote: tailscale serve status failed ({e:#})")),
                Ok(serve) => {
                    if let Some(tcp) = serve.tcp.get(&origin.port)
                        && tcp.tcp_forward.is_some()
                    {
                        f.problems.push(format!(
                            "remote: Tailscale Serve port {} uses raw TCP forwarding, which bypasses remote auth; \
                             replace it with `inspan board expose --tailscale`",
                            origin.port
                        ));
                    }
                    match serve.web_routes_for(&origin.host, origin.port) {
                        None => f.problems.push(format!(
                            "remote: Tailscale Serve is not serving {}; run `inspan board expose --tailscale`",
                            origin.canonical()
                        )),
                        Some(routes) => {
                            if serve.tcp.get(&origin.port).is_none_or(|t| !t.https) {
                                f.problems.push(format!(
                                    "remote: Tailscale Serve port {} is not serving HTTPS for {}; \
                                     run `inspan board expose --tailscale`",
                                    origin.port,
                                    origin.canonical()
                                ));
                            }
                            match routes.iter().find(|r| r.mount == "/") {
                                Some(r)
                                    if r.proxy
                                        .as_deref()
                                        .is_some_and(|p| proxy_matches_local_port(p, local_port)) =>
                                {
                                    if let Some(ip) = ipv4
                                        && let Err(problem) = check_serve_listener(ts, ip, &origin.host, origin.port)
                                    {
                                        f.problems.push(format!("remote: {problem}"));
                                    }
                                }
                                Some(r) => {
                                    let got = r
                                        .proxy
                                        .as_deref()
                                        .or(r.path.as_deref())
                                        .or(r.text.as_deref())
                                        .unwrap_or("non-proxy handler");
                                    f.problems.push(format!(
                                        "remote: Tailscale Serve for {} targets {got:?}, expected http://127.0.0.1:{local_port}; \
                                         run `inspan board expose --tailscale`",
                                        origin.canonical()
                                    ));
                                }
                                None => f.problems.push(format!(
                                    "remote: Tailscale Serve for {} has no `/` proxy handler for http://127.0.0.1:{local_port}; \
                                     run `inspan board expose --tailscale`",
                                    origin.canonical()
                                )),
                            }
                            for r in routes {
                                if intercepts_board_route(&r.mount)
                                    && !r.proxy.as_deref().is_some_and(|p| proxy_matches_local_port(p, local_port))
                                {
                                    f.problems.push(format!(
                                        "remote: Tailscale Serve mount {:?} on {} intercepts board routes; \
                                         remove it or proxy it to http://127.0.0.1:{local_port}",
                                        r.mount,
                                        origin.canonical()
                                    ));
                                }
                            }
                        }
                    }
                    if serve.is_funnel_enabled(&origin.host, origin.port) {
                        f.problems.push(format!(
                            "remote: Tailscale Funnel is enabled for {}, exposing the board to the public internet; \
                             disable Funnel on port {}",
                            origin.canonical(),
                            origin.port
                        ));
                    }
                    let wanted_key = format!("{}:{}", origin.host, origin.port);
                    for r in serve.routes_targeting_local_port(local_port) {
                        if r.is_raw_tcp && r.port != origin.port {
                            f.problems.push(format!(
                                "remote: Tailscale Serve raw TCP port {} forwards to 127.0.0.1:{local_port}, \
                                 which bypasses remote auth",
                                r.port
                            ));
                        } else if !r.is_raw_tcp && r.host_port.as_deref() != Some(wanted_key.as_str()) {
                            let hp = r.host_port.as_deref().unwrap_or("unknown");
                            if serve.funnel.iter().any(|k| k == hp) {
                                f.problems.push(format!(
                                    "remote: Tailscale Funnel is enabled for {hp} (targeting 127.0.0.1:{local_port}), \
                                     exposing the board to the public internet; disable Funnel on port {}",
                                    r.port
                                ));
                            } else {
                                f.warnings.push(format!(
                                    "remote: Tailscale Serve also exposes 127.0.0.1:{local_port} at {hp}, \
                                     which does not match board.remote.origin ({})",
                                    origin.canonical()
                                ));
                            }
                        }
                    }
                }
            }
        }
        Some((remote, _)) if remote.mode == RemoteMode::Pairing => {
            if ts.binary().is_some()
                && let Ok(serve) = ts.serve_status()
            {
                for r in serve.routes_targeting_local_port(local_port) {
                    if r.is_raw_tcp {
                        f.problems.push(format!(
                            "remote: Tailscale Serve raw TCP port {} forwards to 127.0.0.1:{local_port}, \
                             which bypasses remote auth",
                            r.port
                        ));
                    } else if let Some(hp) = r.host_port.as_deref()
                        && serve.funnel.iter().any(|k| k == hp)
                    {
                        f.problems.push(format!(
                            "remote: Tailscale Funnel is enabled for {hp} (targeting 127.0.0.1:{local_port}), \
                             exposing the board to the public internet; disable Funnel on port {}",
                            r.port
                        ));
                    }
                }
            }
        }
        _ => {
            if ts.binary().is_some()
                && let Ok(serve) = ts.serve_status()
            {
                for r in serve.routes_targeting_local_port(local_port) {
                    if r.is_raw_tcp {
                        f.problems.push(format!(
                            "remote: Tailscale Serve raw TCP port {} forwards to 127.0.0.1:{local_port} \
                             while board.remote is off (bypasses loopback boundary)",
                            r.port
                        ));
                    } else {
                        f.problems.push(format!(
                            "remote: Tailscale Serve exposes 127.0.0.1:{local_port} at {}, \
                             but board.remote is off; run `inspan board unexpose` or `inspan board expose --tailscale`",
                            r.host_port.as_deref().unwrap_or("unknown")
                        ));
                    }
                }
            }
        }
    }
    f
}

fn enabled_instances(caps: &Value) -> Option<Vec<String>> {
    let providers = caps["providers"].as_array()?;
    Some(
        providers
            .iter()
            .filter(|p| {
                !p["constraints"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|x| x.to_string().to_lowercase().contains("disabled")))
            })
            .filter_map(|p| p["providerInstanceId"].as_str().map(String::from))
            .collect(),
    )
}

pub fn instances(records: &[InstanceFolder], here: &Folders, root: &Path, caps: Option<&Value>) -> Findings {
    let mut f = Findings::default();
    let enabled = caps.and_then(enabled_instances);
    for r in records {
        if enabled.as_ref().is_some_and(|e| !e.contains(&r.instance)) {
            continue;
        }
        let mut folders = here.clone();
        let folder = PathBuf::from(&r.folder);
        if r.driver == "codex" {
            if slots::realpath(&folder) == slots::realpath(&here.codex) {
                continue;
            }
            folders.codex = folder;
        } else {
            if slots::realpath(&folder) == slots::realpath(&here.claude) {
                continue;
            }
            folders.claude = folder;
        }
        let en = Enabled::load(&folders.claude, root);
        let res = Resolved::build(&Inputs { folders: &folders, root, listed: &[], enabled: &en });
        let (problems, warnings) = slots::skill_problems(&res.all(&slots::Caps::Unchecked));
        f.problems.extend(problems.into_iter().map(|p| format!("instance {}: {p}", r.instance)));
        f.warnings.extend(warnings.into_iter().map(|w| format!("instance {}: {w}", r.instance)));
    }
    f
}

pub const PICK_GRACE_MINUTES: f64 = 15.0;
const REPAIR: &str = "fix: inspan doctor --repair";

pub fn pending(store: &Store, clock: &dyn Clock, repair: bool) -> Findings {
    let mut f = Findings::default();
    if let Err(e) = pending_checked(store, clock, repair, &mut f) {
        f.warnings.push(format!("pending launches: cannot check inspan's store ({e:#})"));
    }
    f
}

fn pending_checked(store: &Store, clock: &dyn Clock, repair: bool, f: &mut Findings) -> Result<()> {
    for p in store.pending_all()? {
        let what = match p.parent == BOARD {
            true => format!("pending launch {}", p.label),
            false => format!("pending launch {} under {}", p.label, p.parent),
        };
        if let Some(age) = unconfirmed(clock, &p) {
            f.warnings.push(format!(
                "{what}: T3 has not confirmed its launch in {age:.0} min and inspan keeps resending it; \
                 drop it from the board to give up on it"
            ));
            continue;
        }
        let Some(why) = stuck(store, clock, &p)? else { continue };
        if !repair {
            f.problems.push(format!("{what}: {why}; {REPAIR}"));
        } else {
            match store.pending_drop(BOARD, &p, "dropped by inspan doctor", &iso(clock.now())) {
                Ok(Some(d)) => {
                    let back = match report_back(store, &d.pending) {
                        Ok(back) => back,
                        Err(e) => {
                            f.warnings.push(format!("{what}: dropped, but putting its report back failed ({e:#})"));
                            None
                        }
                    };
                    f.warnings.push(format!("repaired: dropped {what} ({why}){}", released(&d, back)))
                }
                Ok(None) => {}
                Err(e) => f.warnings.push(format!("{what}: not repaired ({e:#})")),
            }
        }
    }
    let held: HashSet<i64> = store
        .pending_all()?
        .into_iter()
        .filter_map(|p| p.launch.pick)
        .chain(store.ask_launches()?.into_iter().filter_map(|a| a.pick))
        .map(|h| h.seq)
        .collect();
    for pick in store.picks_unbound()? {
        let age = minutes_since(clock, Some(&pick.at)).unwrap_or(0.0);
        if age < PICK_GRACE_MINUTES || held.contains(&pick.seq) {
            continue;
        }
        let what = format!(
            "pool pick {} of {} on {} launched no thread {age:.0} min ago",
            pick.seq, pick.pool, pick.instance_id
        );
        if !repair {
            f.problems.push(format!("{what}; {REPAIR}"));
        } else if store.pick_release(pick.seq)? {
            let kept = match pick.credited {
                true => "",
                false => "; inspan did not record its credit change then, so the pool's credits stay as they are",
            };
            f.warnings.push(format!("repaired: released {what}{kept}"));
        }
    }
    Ok(())
}

fn stuck(store: &Store, clock: &dyn Clock, p: &Pending) -> Result<Option<String>> {
    if p.parent != BOARD {
        match store.link_get(&p.parent)? {
            Some(l) if l.closed && !p.unlinked => return Ok(Some("its parent's link is closed".into())),
            None if store.node_role(&p.parent)?.is_none() => {
                return Ok(Some("its parent is not on any inspan link".into()));
            }
            _ => {}
        }
    }
    if p.parent == BOARD && p.thread.is_none() && p.launch.stage.is_some() {
        return Ok(None);
    }
    let age = minutes_since(clock, Some(&p.at)).unwrap_or(0.0);
    Ok((age >= p.params.down as f64)
        .then(|| format!("opened {age:.0} min ago and never joined, past its {} min deadline", p.params.down)))
}

fn unconfirmed(clock: &dyn Clock, p: &Pending) -> Option<f64> {
    let age = minutes_since(clock, Some(&p.at)).unwrap_or(0.0);
    let resending = p.parent == BOARD && p.thread.is_none() && p.launch.stage == Some(LaunchStage::Dispatching);
    (resending && age >= p.params.down as f64).then_some(age)
}

/// Put a dropped board launch's report back on New issues, as the service does, unless another
/// ticket or launch names the same issue.
fn report_back(store: &Store, dropped: &Pending) -> Result<Option<i64>> {
    let Some(issue) = dropped.identity.issue.as_deref().and_then(parse_github_issue_only) else { return Ok(None) };
    let key = issue_key(&issue);
    let node = dropped.identity.issue_node.as_deref();
    let same = |raw: Option<&str>, other_node: Option<&str>| {
        node.zip(other_node).map_or_else(
            || raw.and_then(parse_github_issue_only).is_some_and(|i| issue_key(&i) == key),
            |(a, b)| a == b,
        )
    };
    let pending = store.pending_all()?;
    let links = store.children(BOARD, true)?;
    let held = pending
        .iter()
        .filter(|p| p.parent == BOARD)
        .any(|p| same(p.identity.issue.as_deref(), p.identity.issue_node.as_deref()))
        || links.iter().any(|l| same(l.identity.issue.as_deref(), l.identity.issue_node.as_deref()));
    if held {
        return Ok(None);
    }
    if let Some(seq) = dropped.launch.new_issue_seq {
        return Ok(store.new_issue_return_launched_seq(seq)?.map(|(restored, _)| restored));
    }
    Ok(store.new_issue_return_launched(&key, dropped.identity.issue_node.as_deref())?.map(|(seq, _)| seq))
}

fn released(d: &DroppedLaunch, report: Option<i64>) -> String {
    let mut out = Vec::new();
    if !d.picks.is_empty() {
        out.push(format!("released {} pool pick(s)", d.picks.len()));
    }
    if !d.cards.is_empty() {
        out.push(format!("resolved board card(s) {}", d.cards.join(", ")));
    }
    if let Some(seq) = report {
        out.push(format!("put report n{seq} back on New issues"));
    }
    if out.is_empty() { String::new() } else { format!("; {}", out.join(", ")) }
}

pub fn lines(eff: &Value, f: &Findings) -> Vec<String> {
    let mut out = slots::report_lines(eff);
    out.extend(f.info.iter().map(|i| format!("info: {i}")));
    out.extend(f.warnings.iter().map(|w| format!("warn: {w}")));
    out.extend(f.problems.iter().map(|p| format!("PROBLEM: {p}")));
    out.push(if f.problems.is_empty() {
        "doctor: ok".into()
    } else {
        format!("doctor: {} problem(s)", f.problems.len())
    });
    out
}

pub fn role_findings(eff: &Value, cfg: Option<&Config>) -> std::collections::BTreeMap<String, Findings> {
    let mut out = std::collections::BTreeMap::new();
    for r in eff["roles"].as_array().into_iter().flatten() {
        let Some(name) = r["role"].as_str() else { continue };
        let mut models = serde_json::Map::new();
        if slots::through_side(r) {
            let side = slots::role_side(r);
            if let Some(m) = eff["models"].get(side).filter(|m| m.is_object()) {
                models.insert(side.to_string(), m.clone());
            }
        }
        let one = serde_json::json!({
            "roles": [r],
            "models": models,
            "profiles": [],
            "review": {"skill": null, "source": "user"},
            "passes": {"skills": []},
            "credentials": {"renewals": []},
            "delivery": {},
        });
        let (problems, warnings) = slots::doctor_eff(Vec::new(), &one);
        let mut f = Findings { problems, warnings, info: Vec::new() };
        f.extend(roles(&one));
        for p in pools(&one, cfg).problems {
            let tail = p.split_once(": ").map_or(p.as_str(), |(_, tail)| tail);
            if !f.problems.iter().any(|seen| seen.contains(tail)) {
                f.problems.push(p);
            }
        }
        out.insert(name.to_string(), f);
    }
    out
}

pub fn roles(eff: &Value) -> Findings {
    let mut f = Findings::default();
    for r in eff["roles"].as_array().into_iter().flatten() {
        f.info.extend(strings_of(&r["info"]));
        let Some(unmet) = r["needsProblem"].as_str().filter(|_| slots::through_side(r)) else { continue };
        let line = format!("role {}: {unmet}", r["role"].as_str().unwrap_or_default());
        if r["source"] == "default" { f.warnings.push(line) } else { f.problems.push(line) }
    }
    for r in eff["roles"].as_array().into_iter().flatten() {
        let role = r["role"].as_str().unwrap_or_default();
        for n in r["profileProblems"].as_array().into_iter().flatten() {
            let profile = n["profile"].as_str().unwrap_or_default();
            let why = n["problem"].as_str().unwrap_or_default();
            f.problems.push(format!("role {role} under profile {profile}: {why}"));
        }
    }
    f
}

fn strings_of(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

pub fn resolve_lines(name: &str, resolved: &Value, cands: &[slots::Skill]) -> Vec<String> {
    let mut out = Vec::new();
    if resolved["status"] == "missing" {
        out.push(format!("{name}: not installed{}", if cands.is_empty() { "" } else { "; other matches:" }));
    }
    for c in cands {
        out.push(format!(
            "{}: {}{} ({})",
            c.name,
            c.path.as_deref().unwrap_or("(listed in this session)"),
            if c.inline { " [inline]" } else { "" },
            c.at
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_tool_names_flag_allowlists_and_hooks_but_not_history() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let doc = serde_json::json!({
            "permissions": {"allow": ["mcp__t3cm__execute", "Bash(ls)"], "deny": ["mcp__t3cm__search"]},
            "hooks": {"PreToolUse": [{"matcher": "mcp__t3cm__.*", "hooks": [{"type": "command", "command": "x"}]}]},
            "projects": {"/w": {"allowedTools": ["mcp__t3cm__execute"]}},
            "toolUsage": {"mcp__t3cm__execute": 4}
        });
        std::fs::write(&settings, format!("\u{feff}{doc}")).unwrap();
        let toml = dir.path().join("config.toml");
        std::fs::write(&toml, "# mcp__t3cm__execute in a comment\n[tools]\nallow = [\"mcp__t3cm__execute\"]\n")
            .unwrap();
        let f = legacy_tool_names(&[settings, toml, dir.path().join("absent.json")]);
        let p = f.problems.join("\n");
        assert_eq!(f.problems.len(), 5, "{p}");
        assert!(p.contains("permission entry permissions.allow.0 still names mcp__t3cm__: change `mcp__t3cm__execute` to `mcp__inspan__execute`"), "{p}");
        assert!(p.contains("permission entry permissions.deny.0"), "{p}");
        assert!(
            p.contains(
                "hook hooks.PreToolUse.0.matcher still names mcp__t3cm__: change `mcp__t3cm__.*` to `mcp__inspan__.*`"
            ),
            "{p}"
        );
        assert!(p.contains("permission entry projects./w.allowedTools.0"), "{p}");
        assert!(p.contains("line 3 still names mcp__t3cm__: change `allow = [\"mcp__t3cm__execute\"]`"), "{p}");
        assert!(!p.contains("toolUsage"), "{p}");
    }
}
