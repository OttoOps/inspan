use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use inspan::platform::SERVICE;

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn inspan(home: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_inspan"));
    cmd.env("T3CODE_HOME", home)
        .env("INSPAN_T3_BIN", home.join("no-t3"))
        .env("INSPAN_TAILSCALE_BIN", home.join("no-tailscale"))
        .env("INSPAN_CONFIG", home.join("none.json"))
        .env("INSPAN_NO_UPDATE_CHECK", "1")
        .env("RUST_LOG", "info");
    cmd
}

#[test]
fn the_legacy_t3cm_variables_still_configure_inspan_until_the_new_ones_are_set() {
    let home = tempfile::tempdir().unwrap();
    let write = |name: &str, mode: &str| {
        let path = home.path().join(name);
        std::fs::write(
            &path,
            format!(r#"{{"board": {{"remote": {{"mode": "{mode}", "origin": "https://board.acme.example"}}}}}}"#),
        )
        .unwrap();
        path
    };
    let (legacy, new) = (write("legacy.json", "pairing"), write("new.json", "off"));
    let get = |cmd: &mut Command| {
        let out = cmd.args(["config", "get", "board.remote.mode"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(get(inspan(home.path()).env_remove("INSPAN_CONFIG").env("T3CM_CONFIG", &legacy)), "\"pairing\"");
    assert_eq!(get(inspan(home.path()).env("INSPAN_CONFIG", &new).env("T3CM_CONFIG", &legacy)), "\"off\"");
}

#[test]
fn config_get_shows_the_board_decision_provider_in_effect() {
    let home = tempfile::tempdir().unwrap();
    let get = |file: serde_json::Value| {
        let path = home.path().join("decisions.json");
        std::fs::write(&path, file.to_string()).unwrap();
        let out = inspan(home.path())
            .env("INSPAN_CONFIG", &path)
            .args(["config", "get", "decisions.provider"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(get(serde_json::json!({})), "\"off\"");
    assert_eq!(get(serde_json::json!({ "typesafe": { "enabled": true } })), "\"typesafe\"");
    assert_eq!(get(serde_json::json!({ "decisions": { "provider": "unridden" } })), "\"unridden\"");
}

/// Runs a freshly copied binary. A process another test is starting at that moment can still hold the copy open
/// for writing until it runs its own program, which makes the exec fail with "text file busy" for a moment.
fn output_of_copy(cmd: &mut Command) -> std::process::Output {
    for _ in 0..50 {
        match cmd.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return r.unwrap(),
        }
    }
    cmd.output().unwrap()
}

#[test]
fn the_t3cm_name_prints_a_notice_and_runs_inspan() {
    let home = tempfile::tempdir().unwrap();
    let shim = home.path().join(format!("t3cm{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_inspan"), &shim).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    for (bin, name) in [(shim.as_path(), "t3cm"), (std::path::Path::new(env!("CARGO_BIN_EXE_inspan")), "inspan")] {
        let out = output_of_copy(Command::new(bin).arg("--version").env("HOME", home.path()));
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{stderr}");
        assert_eq!(stdout.trim(), format!("{name} {version}"));
        assert_eq!(stderr.contains("t3cm is now inspan"), name == "t3cm", "{name}: {stderr}");
    }
    let out = output_of_copy(Command::new(&shim).arg("nope").env("HOME", home.path()));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("Usage: t3cm"), "{stderr}");
}

#[test]
fn serve_appends_to_the_log_file_and_rolls_a_big_one() {
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join("logs").join("inspan.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, vec![b'x'; (10 << 20) + 1]).unwrap();
    let child = inspan(home.path())
        .args(["serve", "--port", "0", "--no-watcher", "--state-dir"])
        .arg(home.path().join("state"))
        .arg("--log-file")
        .arg(&log)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = Kill(child);
    let deadline = Instant::now() + Duration::from_secs(30);
    let text = loop {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if text.contains("serving MCP") || Instant::now() > deadline {
            break text;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(text.contains("serving MCP"), "log: {text}");
    assert!(!text.contains('\u{1b}'), "no ANSI colour in a log file: {text}");
    let rolled = home.path().join("logs").join("inspan.log.1");
    assert_eq!(std::fs::metadata(rolled).unwrap().len(), (10 << 20) + 1);
}

#[test]
fn status_names_the_start_command_and_the_logs_when_nothing_serves() {
    let home = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let out = inspan(home.path()).args(["status", "--port", &port.to_string()]).output().unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains(SERVICE.start), "{err}");
    assert!(err.contains(SERVICE.logs), "{err}");
}

#[test]
fn serve_writes_a_fatal_error_to_the_log_file() {
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join("inspan.log");
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let out = inspan(home.path())
        .args(["serve", "--no-watcher", "--port", &port, "--state-dir"])
        .arg(home.path().join("state"))
        .arg("--log-file")
        .arg(&log)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains(&format!("binding 127.0.0.1:{port}")), "log: {text}");
}

#[cfg(unix)]
#[test]
fn sigterm_stops_serve_promptly_while_a_board_streams_events() {
    use std::io::{BufRead, BufReader, Write};
    let home = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let log = home.path().join("inspan.log");
    let child = inspan(home.path())
        .args(["serve", "--no-watcher", "--port", &port.to_string(), "--state-dir"])
        .arg(home.path().join("state"))
        .arg("--log-file")
        .arg(&log)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut guard = Kill(child);
    let deadline = Instant::now() + Duration::from_secs(30);
    let stream = loop {
        match std::net::TcpStream::connect(("127.0.0.1", port)) {
            Ok(s) => break s,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => panic!("serve never listened: {e}"),
        }
    };
    let mut w = stream.try_clone().unwrap();
    write!(w, "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n\r\n").unwrap();
    let first_by = Instant::now() + Duration::from_secs(15);
    let mut lines = BufReader::new(stream);
    let mut line = String::new();
    while !line.starts_with("event: state") {
        let left = first_by.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no state event within 15s");
        lines.get_ref().set_read_timeout(Some(left)).unwrap();
        line.clear();
        assert!(lines.read_line(&mut line).expect("no state event within 15s") > 0, "the stream closed early");
    }
    unsafe { libc::kill(guard.0.id() as i32, libc::SIGTERM) };
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(s) = guard.0.try_wait().unwrap() {
            break Some(s);
        }
        if Instant::now() > deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let status = status.expect("serve still runs 5s after SIGTERM with a board stream open");
    assert!(status.success(), "serve exited with {status} after SIGTERM");
    let text = std::fs::read_to_string(&log).unwrap();
    let mut from = 0;
    for phase in [
        "shutdown: signal received",
        "signal=\"terminate\"",
        "shutting down",
        "shutdown: tool calls drained",
        "shutdown: closing HTTP connections",
        "shutdown: HTTP server closed",
        "shutdown: upstreams finished",
        "shutdown: done",
    ] {
        let Some(at) = text[from..].find(phase) else {
            panic!("missing {phase:?} after byte {from} in the log:\n{text}");
        };
        from += at;
    }
}

#[test]
fn approvals_pair_with_a_private_local_board_only_from_the_owners_terminal() {
    let home = tempfile::tempdir().unwrap();
    let pair = || {
        let mut cmd = inspan(home.path());
        cmd.env("INSPAN_CONFIG", home.path().join("config.json"))
            .args(["board", "pair", "--approvals", "--local", "--port", "21345", "--json", "--state-dir"])
            .arg(home.path().join("state"));
        cmd
    };
    let refused = pair().env("T3CODE_THREAD_ID", "agent").output().unwrap();
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("only the owner"));
    let minted = pair().env_remove("T3CODE_THREAD_ID").output().unwrap();
    assert!(minted.status.success(), "{}", String::from_utf8_lossy(&minted.stderr));
    let data: serde_json::Value = serde_json::from_slice(&minted.stdout).unwrap();
    assert!(data["url"].as_str().unwrap().starts_with("http://127.0.0.1:21345/pair-approvals#"));
}

#[test]
fn board_pair_sessions_and_revoke_cli_lifecycle() {
    use inspan::clock::{Clock, SystemClock};
    use inspan::pairing;
    use inspan::store::Store;
    use serde_json::{Value, json};

    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state");
    let cfg_path = home.path().join("config.json");

    // 1. With board.remote off, `inspan board pair` fails with an actionable message.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "pair", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("board.remote"), "{err}");

    // 2. Enable pairing mode in config and mint a pairing link with QR output.
    std::fs::write(
        &cfg_path,
        json!({
            "board": {
                "remote": {
                    "mode": "pairing",
                    "origin": "https://board.acme.example:47732"
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "pair", "--label", "Phone", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let url1 = stdout
        .lines()
        .find(|l| l.starts_with("https://board.acme.example:47732/pair#"))
        .unwrap_or_else(|| panic!("no pairing URL in output:\n{stdout}"));
    assert!(stdout.contains("Label: Phone"), "{stdout}");
    assert!(
        stdout.contains('\u{2588}') || stdout.contains('\u{2580}') || stdout.contains('\u{2584}'),
        "expected Unicode QR code in stdout:\n{stdout}"
    );
    let token1 = url1.split_once('#').unwrap().1.to_string();

    // 3. Mint a second pairing link in JSON mode.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "pair", "--label", "Laptop", "--json", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let minted2: Value = serde_json::from_slice(&out.stdout).unwrap();
    let url2 = minted2["url"].as_str().unwrap();
    assert!(url2.starts_with("https://board.acme.example:47732/pair#"), "{minted2}");
    assert_eq!(minted2["label"], "Laptop");
    assert_eq!(minted2["ttlSeconds"], 300);
    let token2 = url2.split_once('#').unwrap().1.to_string();

    // 4. Before redeeming, `board sessions` reports none.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "sessions", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("No active remote board sessions."));

    // 5. Redeem both tokens into the store, then list and revoke through the CLI.
    let store = Store::open(&state).unwrap();
    let now = SystemClock.now();
    assert!(pairing::redeem_pairing_token(&store, &token1, None, now).unwrap().is_some());
    assert!(pairing::redeem_pairing_token(&store, &token2, None, now).unwrap().is_some());
    drop(store);

    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "sessions", "--json", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success());
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed["sessions"].as_array().unwrap().len(), 2);
    assert_eq!(listed["sessions"][0]["id"], "s1");
    assert_eq!(listed["sessions"][0]["label"], "Phone");
    assert_eq!(listed["sessions"][1]["id"], "s2");
    assert_eq!(listed["sessions"][1]["label"], "Laptop");

    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "sessions", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success());
    let table = String::from_utf8_lossy(&out.stdout);
    assert!(
        table.contains("ID") && table.contains("s1") && table.contains("Phone") && table.contains("Laptop"),
        "{table}"
    );

    // 6. Revoke s1 by id, then verify revoking s1 again fails.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "revoke", "s1", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Revoked remote board session s1."));

    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "revoke", "s1", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(!out.status.success());

    // 7. Revoke remaining sessions with --all --json and confirm list is empty.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "revoke", "--all", "--json", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success());
    let rev: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rev, json!({"revoked": 1, "all": true}));

    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .args(["board", "sessions", "--json", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success());
    let empty: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(empty, json!({"sessions": []}));
}

#[cfg(unix)]
#[test]
fn board_expose_unexpose_status_and_doctor_cli_with_fake_tailscale() {
    use serde_json::{Value, json};

    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let state = home.path().join("state");
    let cfg_path = home.path().join("config.json");
    let ts_log = home.path().join("tailscale.log");
    let ts_serve_file = home.path().join("serve-status.json");
    let fake_ts = home.path().join("fake-tailscale");

    std::fs::write(&ts_serve_file, "{}\n").unwrap();
    let script = format!(
        r#"#!/bin/sh
echo "$@" >> "{log}"
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  cat <<'JSON'
{{"BackendState":"Running","Self":{{"DNSName":"box.acme.ts.net.","UserID":101}},"CertDomains":["box.acme.ts.net"],"User":{{"101":{{"ID":101,"LoginName":"alice@acme.example"}}}}}}
JSON
  exit 0
fi
if [ "$1" = "serve" ] && [ "$2" = "status" ] && [ "$3" = "--json" ]; then
  cat "{serve}"
  exit 0
fi
if [ "$1" = "serve" ] && [ "$2" = "--bg" ]; then
  https_port="${{3#--https=}}"
  target="$4"
  cat > "{serve}" <<JSON
{{"TCP":{{"$https_port":{{"HTTPS":true}}}},"Web":{{"box.acme.ts.net:$https_port":{{"Handlers":{{"/":{{"Proxy":"$target"}}}}}}}}}}
JSON
  exit 0
fi
if [ "$1" = "serve" ] && [ "$4" = "off" ]; then
  if [ "$(tr -d ' \n' < "{serve}")" = "{{}}" ]; then
    echo "error: serve handler does not exist" >&2
    exit 1
  fi
  echo '{{}}' > "{serve}"
  exit 0
fi
echo "unexpected args: $@" >&2
exit 1
"#,
        log = ts_log.display(),
        serve = ts_serve_file.display()
    );
    inspan::fake::write_executable(&fake_ts, &script);

    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let port_str = port.to_string();

    // 1. `inspan board expose --tailscale` runs `tailscale serve` and writes config.json.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["board", "expose", "--tailscale", "--port", &port_str, "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let exposed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(exposed["mode"], "tailscale");
    assert_eq!(exposed["origin"], "https://box.acme.ts.net:47732");
    assert_eq!(exposed["httpsPort"], 47732);
    assert_eq!(exposed["localPort"], port);
    assert_eq!(exposed["hostLogin"], "alice@acme.example");
    assert_eq!(exposed["requirePairing"], false);

    // 2. Without requirePairing, `inspan board pair` explains that Tailscale-User-Login suffices.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["board", "pair", "--no-qr", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("requirePairing"), "{err}");

    // 3. Re-exposing with `--require-pairing` updates config and enables `inspan board pair`.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["board", "expose", "--tailscale", "--require-pairing", "--port", &port_str])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["board", "pair", "--no-qr", "--json", "--state-dir"])
        .arg(&state)
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let minted: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(minted["url"].as_str().unwrap().starts_with("https://box.acme.ts.net:47732/pair#"));

    // 4. `inspan serve` reports remote state through `inspan status` and NEVER mutates Tailscale Serve.
    std::fs::write(&ts_log, "").unwrap();
    let child = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["serve", "--no-watcher", "--port", &port_str, "--state-dir"])
        .arg(&state)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = Kill(child);

    let deadline = Instant::now() + Duration::from_secs(30);
    let status_json = loop {
        let out = inspan(home.path())
            .env("INSPAN_CONFIG", &cfg_path)
            .env("INSPAN_TAILSCALE_BIN", &fake_ts)
            .args(["status", "--port", &port_str])
            .output()
            .unwrap();
        if out.status.success() {
            break serde_json::from_slice::<Value>(&out.stdout).unwrap();
        }
        assert!(Instant::now() < deadline, "inspan serve never answered /healthz");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(status_json["remote"]["mode"], "tailscale", "{status_json}");
    assert_eq!(status_json["remote"]["origin"], "https://box.acme.ts.net:47732");
    assert_eq!(status_json["remote"]["requirePairing"], true);
    assert_eq!(status_json["remote"]["allowUsers"], json!(["alice@acme.example"]));
    assert_eq!(status_json["remote"]["allowUsersSource"], "tailscale");

    let serve_calls = std::fs::read_to_string(&ts_log).unwrap();
    assert!(
        !serve_calls.lines().any(|l| l.starts_with("serve ")),
        "`inspan serve` must never mutate Tailscale Serve, saw:\n{serve_calls}"
    );
    drop(_guard);

    // 5. `inspan doctor` reports no remote problems when Serve matches config, and flags drift when Serve is cleared.
    let out = inspan(home.path())
        .env("HOME", home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .env("INSPAN_STATE_DIR", &state)
        .args(["doctor", "--no-t3", "--json", "--port", &port_str, "--repo"])
        .arg(&repo)
        .output()
        .unwrap();
    let doc_ok: Value = serde_json::from_slice(&out.stdout).unwrap();
    let remote_probs: Vec<&str> = doc_ok["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| p.starts_with("remote:"))
        .collect();
    assert!(remote_probs.is_empty(), "{remote_probs:?}");

    std::fs::write(&ts_serve_file, "{}\n").unwrap();
    let out = inspan(home.path())
        .env("HOME", home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .env("INSPAN_STATE_DIR", &state)
        .args(["doctor", "--no-t3", "--json", "--port", &port_str, "--repo"])
        .arg(&repo)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let doc_drift: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        doc_drift["problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .any(|p| p.contains("Tailscale Serve is not serving")),
        "{doc_drift}"
    );

    // 6. `inspan board unexpose` disables Tailscale Serve with exact --set-path and turns off board.remote in config.json.
    // First test when Serve handler is already absent: unexpose still turns off config without calling `off`.
    std::fs::write(&ts_log, "").unwrap();
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["board", "unexpose", "--port", &port_str, "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let un_absent: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(un_absent["previousMode"], "tailscale");
    assert_eq!(un_absent["disabledTailscalePorts"], json!([]));
    assert_eq!(un_absent["configUpdated"], true);
    let calls = std::fs::read_to_string(&ts_log).unwrap();
    assert!(!calls.lines().any(|l| l.ends_with(" off")), "{calls}");

    // Now re-expose and unexpose while active: removes exact --set-path=/ mount and sets config to off.
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["board", "expose", "--tailscale", "--port", &port_str])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    std::fs::write(&ts_log, "").unwrap();
    let out = inspan(home.path())
        .env("INSPAN_CONFIG", &cfg_path)
        .env("INSPAN_TAILSCALE_BIN", &fake_ts)
        .args(["board", "unexpose", "--port", &port_str, "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let un: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(un["previousMode"], "tailscale");
    assert_eq!(un["disabledTailscalePorts"], json!([47732]));
    assert_eq!(un["configUpdated"], true);
    let calls = std::fs::read_to_string(&ts_log).unwrap();
    assert!(calls.lines().any(|l| l == "serve --https=47732 --set-path=/ off"), "{calls}");
}
