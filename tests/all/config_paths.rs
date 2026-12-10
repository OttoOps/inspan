use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Home {
        Home { dir: tempfile::tempdir().unwrap() }
    }

    fn config_base(&self) -> PathBuf {
        if cfg!(target_os = "linux") {
            self.dir.path().join("xdg")
        } else {
            self.dir.path().join("Library").join("Application Support")
        }
    }

    fn new_file(&self) -> PathBuf {
        self.config_base().join("inspan").join("config.json")
    }

    fn legacy_file(&self) -> PathBuf {
        self.config_base().join("t3-codemode").join("config.json")
    }

    fn write(path: &Path, v: Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, v.to_string()).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_inspan"))
            .arg("config")
            .args(args)
            .env("HOME", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path().join("xdg"))
            .env("XDG_STATE_HOME", self.dir.path().join("state"))
            .env("T3CODE_HOME", self.dir.path().join("t3"))
            .env("INSPAN_NO_UPDATE_CHECK", "1")
            .env("INSPAN_PORT", "0")
            .env_remove("INSPAN_CONFIG")
            .env_remove("INSPAN_STATE_DIR")
            .env_remove("VISUAL")
            .env_remove("EDITOR")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        out
    }

    fn get(&self, key: &str) -> Value {
        serde_json::from_slice(&self.run(&["get", key]).stdout).unwrap()
    }
}

#[test]
fn a_fresh_install_writes_only_the_inspan_config() {
    let h = Home::new();
    h.run(&["set", "defaultTimeoutMs", "45000"]);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(h.new_file()).unwrap()).unwrap();
    assert_eq!(saved["defaultTimeoutMs"], json!(45000));
    assert!(!h.legacy_file().exists());
    assert!(!h.config_base().join("t3-codemode").exists());
}

#[test]
fn a_legacy_config_alone_is_read_and_edited_in_place() {
    let h = Home::new();
    Home::write(&h.legacy_file(), json!({"defaultTimeoutMs": 43210}));
    assert_eq!(h.get("defaultTimeoutMs"), json!(43210));
    h.run(&["set", "maxTimeoutMs", "600000"]);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(h.legacy_file()).unwrap()).unwrap();
    assert_eq!(saved, json!({"defaultTimeoutMs": 43210, "maxTimeoutMs": 600000}));
    assert!(!h.new_file().exists());
}

#[test]
fn the_inspan_config_wins_and_is_never_merged_with_the_legacy_one() {
    let h = Home::new();
    let default_timeout = Home::new().get("defaultTimeoutMs");
    Home::write(&h.new_file(), json!({"maxTimeoutMs": 500000}));
    Home::write(&h.legacy_file(), json!({"defaultTimeoutMs": 43210, "maxTimeoutMs": 400000}));
    assert_eq!(h.get("maxTimeoutMs"), json!(500000));
    assert_eq!(h.get("defaultTimeoutMs"), default_timeout);
    h.run(&["set", "defaultTimeoutMs", "44000"]);
    let legacy: Value = serde_json::from_str(&std::fs::read_to_string(h.legacy_file()).unwrap()).unwrap();
    assert_eq!(legacy, json!({"defaultTimeoutMs": 43210, "maxTimeoutMs": 400000}));
}

fn bound_port(log: &str) -> Option<u16> {
    log.lines().find(|l| l.contains("inspan serving MCP at /mcp")).and_then(|line| {
        let after = line.split("addr=127.0.0.1:").nth(1)?;
        after.split_whitespace().next()?.parse().ok()
    })
}

fn serve(h: &Home, envs: &[(&str, &Path)]) -> (Kill, u16) {
    let log = h.dir.path().join("serve.log");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_inspan"));
    cmd.args(["serve", "--no-watcher", "--port", "0", "--log-file"])
        .arg(&log)
        .env("HOME", h.dir.path())
        .env("XDG_CONFIG_HOME", h.dir.path().join("xdg"))
        .env("XDG_STATE_HOME", h.dir.path().join("state"))
        .env("T3CODE_HOME", h.dir.path().join("t3"))
        .env("INSPAN_T3_BIN", h.dir.path().join("no-t3"))
        .env("INSPAN_TAILSCALE_BIN", h.dir.path().join("no-tailscale"))
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("RUST_LOG", "info")
        .env_remove("INSPAN_CONFIG")
        .env_remove("INSPAN_STATE_DIR")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut guard = Kill(cmd.spawn().unwrap());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let port = loop {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if let Some(port) = bound_port(&text) {
            break port;
        }
        if let Some(status) = guard.0.try_wait().unwrap() {
            panic!("serve exited early ({status}): {text}");
        }
        assert!(std::time::Instant::now() < deadline, "serve never listened: {text}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    (guard, port)
}

fn reload(port: u16, path: &Path) -> String {
    use std::io::{Read, Write};
    let body = json!({"path": path}).to_string();
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        s,
        "POST /reload HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    answer.lines().next().unwrap_or_default().to_string()
}

fn state_dirs(h: &Home) -> (PathBuf, PathBuf) {
    let base = if cfg!(target_os = "linux") { h.dir.path().join("state") } else { h.config_base() };
    (base.join("t3-codemode"), base.join("inspan"))
}

#[test]
fn serve_takes_over_the_legacy_state_and_reloads_the_inspan_config() {
    let h = Home::new();
    let (legacy, new) = state_dirs(&h);
    inspan::store::Store::open(&legacy).unwrap();
    std::fs::write(legacy.join("update-check.json"), "{}").unwrap();
    let (_guard, port) = serve(&h, &[]);
    assert!(!legacy.exists());
    assert!(new.join("store.db").is_file());
    assert!(new.join("update-check.json").is_file());
    assert!(reload(port, &h.new_file()).contains(" 200 "));
    assert!(reload(port, &h.legacy_file()).contains(" 409 "));
}

#[test]
fn serve_keeps_the_legacy_state_that_holds_its_named_config() {
    for named in ["dotdot", "symlink", "symlinked parent", "dotdot out", "symlink in and out"] {
        let h = Home::new();
        let (legacy, new) = state_dirs(&h);
        inspan::store::Store::open(&legacy).unwrap();
        let config = legacy.join("config.json");
        Home::write(&config, json!({"defaultTimeoutMs": 43210}));
        let given = if named == "dotdot" {
            legacy.join("..").join("t3-codemode").join("config.json")
        } else if named == "dotdot out" {
            Home::write(
                &legacy.parent().unwrap().join("prefs").join("config.json"),
                json!({"defaultTimeoutMs": 43210}),
            );
            legacy.join("..").join("prefs").join("config.json")
        } else if named == "symlink in and out" {
            let prefs = h.dir.path().join("prefs");
            Home::write(&prefs.join("config.json"), json!({"defaultTimeoutMs": 43210}));
            std::os::unix::fs::symlink(&prefs, legacy.join("prefs")).unwrap();
            let entry = h.dir.path().join("entry");
            std::os::unix::fs::symlink(&legacy, &entry).unwrap();
            entry.join("prefs").join("config.json")
        } else if named == "symlinked parent" {
            let prefs = h.dir.path().join("prefs");
            Home::write(&prefs.join("config.json"), json!({"defaultTimeoutMs": 43210}));
            std::os::unix::fs::symlink(&prefs, legacy.join("prefs")).unwrap();
            legacy.join("prefs").join("config.json")
        } else {
            let link = h.dir.path().join("inspan.json");
            std::os::unix::fs::symlink(&config, &link).unwrap();
            link
        };
        let (_guard, port) = serve(&h, &[("INSPAN_CONFIG", &given)]);
        assert!(config.is_file(), "{named}");
        assert!(legacy.join("store.db").is_file(), "{named}");
        assert!(!new.exists(), "{named}");
        assert!(reload(port, &given).contains(" 200 "), "{named}");
    }
}

#[test]
fn serve_keeps_the_legacy_state_that_holds_the_legacy_config() {
    for kind in ["file", "outward symlink"] {
        let h = Home::new();
        let legacy = h.config_base().join("t3-codemode");
        inspan::store::Store::open(&legacy).unwrap();
        if kind == "file" {
            Home::write(&h.legacy_file(), json!({"defaultTimeoutMs": 43210}));
        } else {
            let target = h.dir.path().join("dotfiles").join("inspan.json");
            Home::write(&target, json!({"defaultTimeoutMs": 43210}));
            std::os::unix::fs::symlink(&target, h.legacy_file()).unwrap();
        }
        let (_guard, port) = serve(&h, &[("XDG_STATE_HOME", &h.config_base())]);
        assert!(h.legacy_file().is_file(), "{kind}");
        assert!(legacy.join("store.db").is_file(), "{kind}");
        assert!(!h.config_base().join("inspan").exists(), "{kind}");
        assert!(reload(port, &h.legacy_file()).contains(" 200 "), "{kind}");
    }
}

struct Kill(std::process::Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_dangling_inspan_config_link_falls_back_to_the_legacy_config() {
    let h = Home::new();
    Home::write(&h.legacy_file(), json!({"defaultTimeoutMs": 43210}));
    std::fs::create_dir_all(h.new_file().parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(h.dir.path().join("missing.json"), h.new_file()).unwrap();
    assert_eq!(h.get("defaultTimeoutMs"), json!(43210));
}

#[test]
fn serve_keeps_the_legacy_state_that_holds_a_referenced_file() {
    for kind in ["inside", "dotdot out"] {
        let h = Home::new();
        let (legacy, new) = state_dirs(&h);
        inspan::store::Store::open(&legacy).unwrap();
        let token = if kind == "inside" {
            let token = legacy.join("linear.token");
            std::fs::write(&token, "secret\n").unwrap();
            token
        } else {
            let prefs = legacy.parent().unwrap().join("prefs");
            std::fs::create_dir_all(&prefs).unwrap();
            std::fs::write(prefs.join("linear.token"), "secret\n").unwrap();
            legacy.join("..").join("prefs").join("linear.token")
        };
        let reference = format!("Bearer ${{file:{}}}", token.display());
        let config = h.dir.path().join("inspan.json");
        Home::write(
            &config,
            json!({"upstreams": [{
                "name": "linear",
                "transport": "http",
                "enabled": false,
                "http": {"url": "http://127.0.0.1:9/mcp", "headers": {"Authorization": reference}}
            }]}),
        );
        let (_guard, _port) = serve(&h, &[("INSPAN_CONFIG", &config)]);
        assert!(token.is_file(), "{kind}");
        assert!(legacy.join("store.db").is_file(), "{kind}");
        assert!(!new.exists(), "{kind}");
    }
}
