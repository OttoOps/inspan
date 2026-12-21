use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::platform::{ProcessIdentity, exe_name, home, process_exe};
use crate::t3::T3Error;
use crate::upstream::is_loopback_host;

pub fn t3_home() -> PathBuf {
    std::env::var("T3CODE_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".t3"))
}

pub struct Runtime {
    pub origin: String,
    record: Value,
}

impl Runtime {
    fn pid(&self) -> Option<u32> {
        self.record["pid"].as_u64().and_then(|p| u32::try_from(p).ok())
    }
}

pub fn runtime() -> Result<Runtime, T3Error> {
    runtime_in(&t3_home())
}

fn runtime_in(t3_home: &Path) -> Result<Runtime, T3Error> {
    let path = t3_home.join("userdata").join("server-runtime.json");
    let explicit = std::env::var("INSPAN_T3_ORIGIN").ok().filter(|s| !s.is_empty());
    let parsed = std::fs::read_to_string(&path)
        .map_err(|_| T3Error::Unavailable(format!("T3 Code is not running here: no readable {}", path.display())))
        .and_then(|raw| {
            serde_json::from_str::<Value>(&raw).map_err(|e| T3Error::Unavailable(format!("{}: {e}", path.display())))
        });
    if let Some(origin) = explicit {
        return checked(origin, parsed.unwrap_or_default(), "INSPAN_T3_ORIGIN");
    }
    let v = parsed?;
    let origin = v["origin"]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| format!("http://127.0.0.1:{}", v["port"].as_u64().unwrap_or(3773)));
    checked(origin, v, &path.display().to_string())
}

fn checked(origin: String, record: Value, source: &str) -> Result<Runtime, T3Error> {
    let origin = origin.trim_end_matches('/').to_string();
    if private_origin(&origin) {
        return Ok(Runtime { origin, record });
    }
    let shown = reqwest::Url::parse(&origin).ok().filter(|u| matches!(u.scheme(), "http" | "https")).and_then(|u| {
        Some(format!("{}://{}{}", u.scheme(), u.host_str()?, u.port().map(|p| format!(":{p}")).unwrap_or_default()))
    });
    let what = match shown {
        Some(o) => format!("the T3 Code origin {o}"),
        None => "a T3 Code origin that is not an http:// or https:// URL".into(),
    };
    Err(T3Error::Unavailable(format!(
        "inspan refuses {what} from {source}: it sends its T3 bearer tokens only to a loopback http:// or an https:// origin; point it at a loopback or https:// T3 Code"
    )))
}

pub fn private_origin(origin: &str) -> bool {
    reqwest::Url::parse(origin).is_ok_and(|u| match u.scheme() {
        "https" => u.host_str().is_some(),
        "http" => is_loopback_host(u.host_str().unwrap_or_default()),
        _ => false,
    })
}

pub fn t3_pid() -> Option<u32> {
    let pid = runtime().ok()?.pid()?;
    let name = exe_name("t3");
    process_exe(pid).filter(|real| real.file_name().is_some_and(|n| n.eq_ignore_ascii_case(&name))).map(|_| pid)
}

pub fn server_identity_in(t3_home: &Path) -> Result<ProcessIdentity, String> {
    let runtime = runtime_in(t3_home).map_err(|e| e.to_string())?;
    let file = t3_home.join("userdata").join("server-runtime.json");
    let pid = runtime.pid().ok_or_else(|| format!("{} names no server pid", file.display()))?;
    let names = [exe_name("t3"), exe_name("t3code")];
    let server = ProcessIdentity::capture(pid)
        .filter(|id| id.exe().file_name().is_some_and(|n| names.iter().any(|m| n.eq_ignore_ascii_case(m))))
        .ok_or_else(|| format!("{} names no live t3 or t3code process", file.display()))?;
    if !owns_runtime(&server, t3_home, &runtime.record) {
        return Err(format!("cannot verify that process {pid} owns {}", file.display()));
    }
    Ok(server)
}

#[cfg(target_os = "linux")]
fn owns_runtime(server: &ProcessIdentity, t3_home: &Path, record: &Value) -> bool {
    if !record["startedAt"].as_str().and_then(crate::clock::parse_ts).is_some_and(|at| server.started_by(at)) {
        return false;
    }
    let userdata = t3_home.join("userdata");
    if record.get("ownerId").is_some() {
        return server.holds_write_lock(&userdata.join("server-owner.sqlite"));
    }
    ["statev2.sqlite", "state.sqlite"].iter().any(|db| server.has_open_file(&userdata.join(db)))
}

#[cfg(not(target_os = "linux"))]
fn owns_runtime(_: &ProcessIdentity, _: &Path, _: &Value) -> bool {
    false
}

pub fn server_pid_in(t3_home: &Path) -> Result<u32, String> {
    server_identity_in(t3_home).map(|id| id.pid())
}

pub fn find_t3_binary() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("INSPAN_T3_BIN") {
        return Some(PathBuf::from(p));
    }
    let name = exe_name("t3");
    if let Some(real) = t3_pid().and_then(process_exe) {
        return Some(real);
    }
    let home = t3_home();
    newest_binary(&home.join("wsl-runtime"), Some("sha256-"), &name)
        .or_else(|| newest_binary(&home.join("runtime").join("versions"), None, &name))
}

fn newest_binary(dir: &Path, prefix: Option<&str>, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| prefix.is_none_or(|p| e.file_name().to_string_lossy().starts_with(p)))
        .map(|e| e.path().join(name))
        .filter(|p| p.is_file())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_runtime_requires_proof_of_ownership() {
        let server = ProcessIdentity::capture(std::process::id()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let now = jiff::Timestamp::now();
        assert!(!server.started_by(jiff::Timestamp::UNIX_EPOCH));
        for record in [
            json!({}),
            json!({"startedAt": "invalid"}),
            json!({"startedAt": "2100-01-01T00:00:00Z"}),
            json!({"ownerId": "owner", "startedAt": now.to_string()}),
        ] {
            assert!(!owns_runtime(&server, home, &record), "{record}");
        }
    }
}
