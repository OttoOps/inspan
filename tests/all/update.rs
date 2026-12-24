#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use inspan::release::Version;
use inspan::upgrade::{TARGET, archive_name, archive_stem};
use sha2::{Digest, Sha256};

use crate::skills_install::{copy_tree, npx_install, repo_skills, skills_dir};

const NEW: &str = "9.9.9";

#[derive(Clone)]
struct Release {
    archive: Vec<u8>,
    name: String,
    sums: String,
}

async fn latest() -> Response {
    (StatusCode::FOUND, [(header::LOCATION, format!("/releases/tag/v{NEW}"))]).into_response()
}

async fn download(State(r): State<Release>, UrlPath((tag, file)): UrlPath<(String, String)>) -> Response {
    if tag != format!("v{NEW}") {
        return StatusCode::NOT_FOUND.into_response();
    }
    if file == r.name {
        r.archive.into_response()
    } else if file == "SHA256SUMS" {
        r.sums.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

fn hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn which(tool: &str) -> PathBuf {
    let out = Command::new("sh").args(["-c", &format!("command -v {tool}")]).output().unwrap();
    PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
}

struct Env {
    dir: tempfile::TempDir,
    bin: PathBuf,
    url: String,
}

impl Env {
    fn path(&self) -> PathBuf {
        self.dir.path().join("path")
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn inspan(&self, args: &[&str]) -> Output {
        Command::new(&self.bin)
            .args(args)
            .env_clear()
            .env("HOME", self.dir.path())
            .env("PATH", self.path())
            .env("INSPAN_RELEASES_URL", &self.url)
            .env("INSPAN_STATE_DIR", self.state())
            .env("INSPAN_CONFIG", self.dir.path().join("none.json"))
            .output()
            .unwrap()
    }
}

fn fake_archive(dir: &Path, version: &str, script: &str, unit: Option<&str>) -> (String, Vec<u8>) {
    let target = TARGET.expect("a release target");
    let v = Version::parse(version).unwrap();
    let stem = archive_stem(&v, target);
    let inner = dir.join("pack").join(&stem);
    std::fs::create_dir_all(&inner).unwrap();
    let bin = inner.join("inspan");
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    if let Some(unit) = unit {
        std::fs::write(inner.join("inspan.service"), unit).unwrap();
    }
    let name = archive_name(&v, target);
    let out = dir.join(&name);
    let ok = Command::new("tar").arg("-czf").arg(&out).arg("-C").arg(dir.join("pack")).arg(&stem).status().unwrap();
    assert!(ok.success());
    (name, std::fs::read(out).unwrap())
}

fn reports(version: &str) -> String {
    format!("#!/bin/sh\necho 'inspan {version}'\n")
}

async fn setup(reported: &str, corrupt: bool) -> Env {
    serve_release(&reports(reported), None, corrupt, "bin").await
}

async fn serve_release(script: &str, unit: Option<&str>, corrupt: bool, bin_dir: &str) -> Env {
    serve_release_as(script, unit, corrupt, bin_dir, "inspan").await
}

async fn serve_release_as(script: &str, unit: Option<&str>, corrupt: bool, bin_dir: &str, bin_name: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let (name, archive) = fake_archive(dir.path(), NEW, script, unit);
    let sum = if corrupt { "0".repeat(64) } else { hex(&archive) };
    let sums = format!("{sum}  {name}\n{}  other.zip\n", "f".repeat(64));
    let app = Router::new()
        .route("/releases/latest", get(latest))
        .route("/releases/download/{tag}/{file}", get(download))
        .with_state(Release { archive, name, sums });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}/releases", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let path = dir.path().join("path");
    std::fs::create_dir_all(&path).unwrap();
    for tool in ["tar", "gzip"] {
        std::os::unix::fs::symlink(which(tool), path.join(tool)).unwrap();
    }
    let bin_dir = dir.path().join(bin_dir);
    std::fs::create_dir_all(&bin_dir).unwrap();
    let bin = bin_dir.join(bin_name);
    inspan::fake::copy_executable(Path::new(env!("CARGO_BIN_EXE_inspan")), &bin);
    Env { dir, bin, url }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn leftovers(bin: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(bin.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn check_reports_the_newer_release_and_caches_it() {
    let env = setup(NEW, false).await;
    let (out, cached) = tokio::task::spawn_blocking(move || {
        let o = env.inspan(&["update", "--check"]);
        (o, std::fs::read_to_string(env.state().join("update-check.json")).unwrap_or_default())
    })
    .await
    .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains(&format!("{} -> {NEW}", env!("CARGO_PKG_VERSION"))), "{t}");
    assert!(t.contains(&format!("/releases/tag/v{NEW}")), "{t}");
    assert!(cached.contains(NEW), "{cached}");
}

#[tokio::test(flavor = "multi_thread")]
async fn update_replaces_the_binary_in_place() {
    let env = setup(NEW, false).await;
    let (out, after, files) = tokio::task::spawn_blocking(move || {
        let out = env.inspan(&["update", "--no-restart", "--port", "9"]);
        let after = Command::new(&env.bin).arg("--version").output().unwrap();
        (out, String::from_utf8_lossy(&after.stdout).trim().to_string(), leftovers(&env.bin))
    })
    .await
    .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("Checksum OK") && t.contains("skipped the provenance check"), "{t}");
    assert!(t.contains(&format!("Installed inspan {NEW}")), "{t}");
    assert_eq!(after, format!("inspan {NEW}"));
    assert_eq!(files, ["inspan", "inspan.old"], "the old binary is kept until a service has run the new one");
}

fn fake_gh(env: &Env, attestation: &str) {
    write_gh(env, &format!("echo '{attestation}' >&2; exit 1"));
}

fn write_gh(env: &Env, attestation: &str) {
    write_gh_with(env, "exit 0", attestation);
}

fn write_gh_with(env: &Env, auth: &str, attestation: &str) {
    let script =
        format!("#!/bin/sh\ncase \"$1\" in\n  auth) {auth} ;;\n  attestation) {attestation} ;;\nesac\nexit 1\n");
    inspan::fake::write_executable(&env.path().join("gh"), &script);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gh_without_attestation_skips_the_provenance_check() {
    let env = setup(NEW, false).await;
    fake_gh(&env, r#"unknown command "attestation" for "gh""#);
    let (out, after) = tokio::task::spawn_blocking(move || {
        let out = env.inspan(&["update", "--no-restart", "--port", "9"]);
        let after = Command::new(&env.bin).arg("--version").output().unwrap();
        (out, String::from_utf8_lossy(&after.stdout).trim().to_string())
    })
    .await
    .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("gh has no attestation command (it came in gh 2.49.0)"), "{t}");
    assert_eq!(after, format!("inspan {NEW}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_attestation_leaves_the_binary_alone() {
    let env = setup(NEW, false).await;
    fake_gh(&env, "no attestations found");
    let before = std::fs::read(&env.bin).unwrap();
    let (out, after) = tokio::task::spawn_blocking(move || {
        let out = env.inspan(&["update", "--no-restart", "--port", "9"]);
        (out, std::fs::read(&env.bin).unwrap())
    })
    .await
    .unwrap();
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains("gh attestation verify failed") && t.contains("no attestations found"), "{t}");
    assert!(after == before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checksum_mismatch_leaves_the_binary_alone() {
    let env = setup(NEW, true).await;
    let before = std::fs::read(&env.bin).unwrap();
    let (out, after, files) = tokio::task::spawn_blocking(move || {
        let out = env.inspan(&["update", "--no-restart"]);
        (out, std::fs::read(&env.bin).unwrap(), leftovers(&env.bin))
    })
    .await
    .unwrap();
    assert!(!out.status.success());
    assert!(text(&out).contains("checksum mismatch"), "{}", text(&out));
    assert!(after == before);
    assert_eq!(files, ["inspan"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_binary_that_misreports_its_version_is_refused() {
    let env = setup("0.0.1", false).await;
    let before = std::fs::read(&env.bin).unwrap();
    let (out, after) = tokio::task::spawn_blocking(move || {
        let out = env.inspan(&["update", "--no-restart"]);
        (out, std::fs::read(&env.bin).unwrap())
    })
    .await
    .unwrap();
    assert!(!out.status.success());
    assert!(text(&out).contains("not inspan 9.9.9"), "{}", text(&out));
    assert!(after == before);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unpublished_version_fails_cleanly() {
    let env = setup(NEW, false).await;
    let out = tokio::task::spawn_blocking(move || env.inspan(&["update", "--no-restart", "--version", "v8.0.0"]))
        .await
        .unwrap();
    assert!(!out.status.success());
    assert!(text(&out).contains("404"), "{}", text(&out));
}

const SKILLS_STUB: &str = r#"#!/bin/sh
case "$1" in
  --version) echo 'inspan 9.9.9' ;;
  skills) echo "$*" > "$HOME/skills-call"; exit "${STUB_EXIT:-0}" ;;
esac
"#;

fn install_skills(env: &Env) {
    let out = env.inspan(&["skills", "install"]);
    assert!(out.status.success(), "{}", text(&out));
}

#[tokio::test(flavor = "multi_thread")]
async fn update_brings_managed_skills_to_the_new_release() {
    let env = serve_release(SKILLS_STUB, None, false, "bin").await;
    let (out, call) = tokio::task::spawn_blocking(move || {
        install_skills(&env);
        let out = env.inspan(&["update", "--no-restart", "--port", "9"]);
        (out, std::fs::read_to_string(env.dir.path().join("skills-call")).unwrap_or_default())
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(call.trim(), "skills update", "the new binary syncs the skills it carries");
}

#[tokio::test(flavor = "multi_thread")]
async fn update_leaves_skills_alone_when_inspan_did_not_install_them() {
    let env = serve_release(SKILLS_STUB, None, false, "bin").await;
    let (out, called) = tokio::task::spawn_blocking(move || {
        let out = env.inspan(&["update", "--no-restart", "--port", "9"]);
        (out, env.dir.path().join("skills-call").exists())
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(!called, "a user who declined the workflow gets no skills from an update");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_skills_sync_fails_the_update_but_keeps_the_new_binary() {
    let env = serve_release(&SKILLS_STUB.replace("${STUB_EXIT:-0}", "1"), None, false, "bin").await;
    let (out, after) = tokio::task::spawn_blocking(move || {
        install_skills(&env);
        let out = env.inspan(&["update", "--no-restart", "--port", "9"]);
        (out, Command::new(&env.bin).arg("--version").output().unwrap())
    })
    .await
    .unwrap();
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains("skills update failed") && t.contains("run: inspan skills update"), "{t}");
    assert_eq!(String::from_utf8_lossy(&after.stdout).trim(), format!("inspan {NEW}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_up_to_date_update_still_repairs_the_skills() {
    let env = setup(NEW, false).await;
    let current = format!("v{}", env!("CARGO_PKG_VERSION"));
    let (out, back) = tokio::task::spawn_blocking(move || {
        install_skills(&env);
        let file = env.dir.path().join(".agents/skills/inspan-worker/procedure.md");
        std::fs::remove_file(&file).unwrap();
        let out = env.inspan(&["update", "--no-restart", "--port", "9", "--version", &current]);
        (out, file.is_file())
    })
    .await
    .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("is up to date") && t.contains("synced the skills"), "{t}");
    assert!(back, "the missing skill file is written again");
}

#[tokio::test(flavor = "multi_thread")]
async fn update_migrates_codex_even_when_the_binary_is_current() {
    for managed in [false, true] {
        let env = serve_release(&reports(NEW), None, false, "custom install").await;
        tokio::task::spawn_blocking(move || {
            let cfg = env.dir.path().join(".codex/config.toml");
            std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
            if managed {
                install_skills(&env);
            }
            std::fs::write(&cfg, "[mcp_servers.inspan]\nurl = 'http://127.0.0.1:47731/mcp'\n").unwrap();
            let current = format!("v{}", env!("CARGO_PKG_VERSION"));
            let out = env.inspan(&["update", "--no-restart", "--port", "9", "--version", &current]);
            assert!(out.status.success(), "{}", text(&out));
            let doc = std::fs::read_to_string(cfg).unwrap().parse::<toml_edit::DocumentMut>().unwrap();
            let entry = &doc["mcp_servers"]["inspan"];
            assert_eq!(entry["command"].as_str(), env.bin.canonicalize().unwrap().to_str(), "{}", text(&out));
            assert_eq!(entry["args"][0].as_str(), Some("stdio"));
            assert!(entry.get("url").is_none());
        })
        .await
        .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_up_to_date_update_waits_for_a_running_update() {
    let env = setup(NEW, false).await;
    let current = format!("v{}", env!("CARGO_PKG_VERSION"));
    let (blocked, back_while_held, after, back) = tokio::task::spawn_blocking(move || {
        install_skills(&env);
        let file = env.dir.path().join(".agents/skills/inspan-worker/procedure.md");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(env.state()).unwrap();
        let lock = std::fs::File::create(env.state().join("update.lock")).unwrap();
        lock.lock().unwrap();
        let blocked = env.inspan(&["update", "--no-restart", "--port", "9", "--version", &current]);
        let back_while_held = file.is_file();
        lock.unlock().unwrap();
        drop(lock);
        let after = env.inspan(&["update", "--no-restart", "--port", "9", "--version", &current]);
        (blocked, back_while_held, after, file.is_file())
    })
    .await
    .unwrap();
    let t = text(&blocked);
    assert!(!blocked.status.success(), "{t}");
    assert!(t.contains("another inspan update is running"), "{t}");
    assert!(!back_while_held, "no skill file is written while another update holds the lock");
    assert!(after.status.success(), "{}", text(&after));
    assert!(back, "the sync runs once the lock is free");
}

fn recorded(env: &Env) -> inspan::board_update::UpdateProgress {
    inspan::board_update::read_progress(&env.state()).expect("the update recorded its progress")
}

fn board_started(env: &Env, id: &str) {
    inspan::board_update::write_progress(&env.state(), &board_progress(id)).unwrap();
}

fn board_progress(id: &str) -> inspan::board_update::UpdateProgress {
    inspan::board_update::UpdateProgress {
        id: id.into(),
        stage: inspan::board_update::UpdateStage::Started,
        from: env!("CARGO_PKG_VERSION").into(),
        to: None,
        error: None,
        note: None,
        at: jiff::Timestamp::now().to_string(),
        automatic: false,
        notes: None,
        window_start: None,
        next_step: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_update_for_a_board_that_is_not_the_service_changes_nothing() {
    let env = setup(NEW, false).await;
    let before = std::fs::read(&env.bin).unwrap();
    let (out, p, after) = tokio::task::spawn_blocking(move || {
        board_started(&env, "b1");
        let out = env.inspan(&["update", "--port", "9", "--progress", "b1"]);
        (out, recorded(&env), std::fs::read(&env.bin).unwrap())
    })
    .await
    .unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
    assert!(p.error.as_deref().unwrap_or_default().contains("not run by the inspan service"), "{p:?}");
    assert_eq!((p.id.as_str(), p.from.as_str()), ("b1", env!("CARGO_PKG_VERSION")));
    assert!(after == before, "nothing is installed for a board the service does not run");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_update_that_finds_another_update_records_it() {
    let env = setup(NEW, false).await;
    let before = std::fs::read(&env.bin).unwrap();
    let (out, p, after) = tokio::task::spawn_blocking(move || {
        board_started(&env, "b1");
        let lock = std::fs::File::create(env.state().join("update.lock")).unwrap();
        lock.lock().unwrap();
        let out = env.inspan(&["update", "--port", "9", "--progress", "b1"]);
        lock.unlock().unwrap();
        (out, recorded(&env), std::fs::read(&env.bin).unwrap())
    })
    .await
    .unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
    assert!(p.error.as_deref().unwrap_or_default().contains("another inspan update is running"), "{p:?}");
    assert_eq!(p.next_step.as_deref(), Some("Update again when that one finishes."));
    assert!(after == before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_superseded_board_update_leaves_the_newer_record_alone() {
    let env = setup(NEW, false).await;
    let before = std::fs::read(&env.bin).unwrap();
    let (out, p, after) = tokio::task::spawn_blocking(move || {
        board_started(&env, "newer");
        let out = env.inspan(&["update", "--port", "9", "--progress", "older"]);
        (out, recorded(&env), std::fs::read(&env.bin).unwrap())
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("no longer waits for this update"), "{}", text(&out));
    assert_eq!((p.id.as_str(), p.stage), ("newer", inspan::board_update::UpdateStage::Started), "{p:?}");
    assert!(after == before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_update_that_starts_after_the_board_gave_up_on_it_does_nothing() {
    let env = setup(NEW, false).await;
    let before = std::fs::read(&env.bin).unwrap();
    let (out, p, after) = tokio::task::spawn_blocking(move || {
        board_started(&env, "late");
        let mut p = recorded(&env);
        p.at = (jiff::Timestamp::now() - jiff::SignedDuration::from_mins(5)).to_string();
        inspan::board_update::write_progress(&env.state(), &p).unwrap();
        let out = env.inspan(&["update", "--port", "9", "--progress", "late"]);
        (out, recorded(&env), std::fs::read(&env.bin).unwrap())
    })
    .await
    .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("no longer waits for this update"), "{}", text(&out));
    assert_eq!((p.id.as_str(), p.stage), ("late", inspan::board_update::UpdateStage::Started), "{p:?}");
    assert!(after == before);
}

#[cfg(target_os = "linux")]
mod service {
    use super::*;
    use inspan::board_update::UpdateStage;
    use std::time::{Duration, Instant};

    const SHIPPED_UNIT: &str = include_str!("../../deploy/inspan.service");
    const LEGACY_UNIT: &str = "t3-codemode.service";

    const STUB: &str = r#"#!/bin/sh
case "$1" in
  --version) echo 'inspan 9.9.9' ;;
  serve) exec python3 -c '
import http.server, json, sys
port = int(sys.argv[sys.argv.index("--port") + 1])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        b = json.dumps({"version": "9.9.9"}).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)
    def log_message(self, *a):
        pass
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
' "$@" ;;
esac
"#;

    const CRASHES: &str = "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'inspan 9.9.9' ;;\n  serve) exit 1 ;;\nesac\n";

    struct Service {
        env: Env,
        port: u16,
        _reservation: tokio::net::TcpSocket,
    }

    fn reserve_service_port() -> (tokio::net::TcpSocket, u16) {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.set_reuseaddr(true).unwrap();
        socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let port = socket.local_addr().unwrap().port();
        (socket, port)
    }

    impl Service {
        fn fake(&self) -> PathBuf {
            self.env.dir.path().join("systemd")
        }

        fn pid_of(&self, key: &str) -> Option<i32> {
            std::fs::read_to_string(self.fake().join(format!("{key}.pid"))).ok()?.trim().parse().ok()
        }

        fn alive(&self, key: &str) -> bool {
            self.pid_of(key).is_some_and(|p| unsafe { libc::kill(p, 0) } == 0)
        }

        fn restart(&self) {
            self.restart_unit("inspan.service");
        }

        fn restart_unit(&self, unit: &str) {
            let out =
                Command::new(self.env.path().join("systemctl")).args(["--user", "restart", unit]).output().unwrap();
            assert!(out.status.success(), "{}", text(&out));
        }

        fn units(&self) -> PathBuf {
            self.env.dir.path().join(".config/systemd/user")
        }

        fn serves(&self, version: &str) -> bool {
            wait_for(self.port, version)
        }

        fn expect_started(&self) {
            assert!(
                self.serves(env!("CARGO_PKG_VERSION")),
                "the fake service never served the current inspan on port {}: {}",
                self.port,
                std::fs::read_to_string(self.fake().join("log")).unwrap_or_default()
            );
        }

        fn update(&self) -> Output {
            self.env.inspan(&["update", "--port", &self.port.to_string()])
        }
    }

    impl Drop for Service {
        fn drop(&mut self) {
            for key in ["inspan", "t3-codemode"] {
                if let Some(pid) = self.pid_of(key) {
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                }
            }
        }
    }

    fn wait_for(port: u16, version: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if healthz(port).as_deref() == Some(version) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    fn healthz(port: u16) -> Option<String> {
        health(port)?["version"].as_str().map(str::to_string)
    }

    fn assert_no_skills_prompt(port: u16) {
        let k = health(port).expect("the service answers")["skills"].clone();
        assert_eq!(
            (k["installed"].as_str(), k["current"].as_bool(), k["serviceStale"].as_bool(), k["fix"].is_null()),
            (Some(env!("CARGO_PKG_VERSION")), Some(true), Some(false), true),
            "{k}"
        );
    }

    fn health(port: u16) -> Option<serde_json::Value> {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        write!(s, "GET /healthz HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n").ok()?;
        let mut body = String::new();
        s.read_to_string(&mut body).ok()?;
        let json = body.split("\r\n\r\n").nth(1)?;
        serde_json::from_str(json).ok()
    }

    async fn installed(script: &str, unit: Option<&str>) -> Service {
        installed_from(script, unit, false).await
    }

    async fn installed_from(script: &str, unit: Option<&str>, corrupt: bool) -> Service {
        let env = serve_release(script, unit, corrupt, ".local/bin").await;
        let svc = fake_systemd(env, "inspan.service");
        svc.restart();
        svc.expect_started();
        svc
    }

    async fn legacy_installed() -> Service {
        let env = serve_release_as(STUB, None, false, ".local/bin", "t3cm").await;
        let svc = fake_systemd(env, LEGACY_UNIT);
        std::fs::write(svc.units().join(LEGACY_UNIT), legacy_unit()).unwrap();
        let drop_in = svc.units().join(format!("{LEGACY_UNIT}.d"));
        std::fs::create_dir_all(&drop_in).unwrap();
        std::fs::write(drop_in.join("port.conf"), "[Service]\nEnvironment=INSPAN_PORT=1\n").unwrap();
        svc.restart_unit(LEGACY_UNIT);
        svc.expect_started();
        svc
    }

    fn legacy_unit() -> String {
        SHIPPED_UNIT
            .replace("Description=inspan:", "Description=t3-codemode:")
            .replace("/.local/bin/inspan serve", "/.local/bin/t3cm serve")
            .replace("Nice=5", "Nice=7")
    }

    fn fake_systemd(env: Env, unit: &str) -> Service {
        let (reservation, port) = reserve_service_port();
        let fake = env.dir.path().join("systemd");
        std::fs::create_dir_all(&fake).unwrap();
        let units = env.dir.path().join(".config/systemd/user");
        std::fs::create_dir_all(&units).unwrap();
        std::fs::write(units.join(unit), SHIPPED_UNIT).unwrap();
        let home = env.dir.path().display().to_string();
        let f = fake.display().to_string();
        let u = units.display().to_string();
        inspan::fake::write_executable(
            &fake.join("service"),
            &format!(
                "#!/bin/sh\nexport T3CODE_HOME='{home}' INSPAN_T3_BIN='{home}/no-t3' INSPAN_CONFIG='{home}/none.json' INSPAN_NO_UPDATE_CHECK=1\n\
                 if [ \"$1\" = inspan ]; then bin=inspan; [ -e '{f}/inspan-crashes' ] && exit 1; else bin=t3cm; fi\n\
                 exec '{home}/.local/bin/'\"$bin\" serve --no-watcher --port {port} --state-dir '{f}/state'\n"
            ),
        );
        inspan::fake::write_executable(
            &env.path().join("systemctl"),
            &format!(
                r#"#!/bin/sh
PATH=/usr/bin:/bin
S='{f}'
unit=""
for a in "$@"; do case "$a" in *.service) unit="$a" ;; esac; done
key="${{unit%.service}}"
if [ "$key" = inspan ]; then bin=inspan; else bin=t3cm; fi
alive() {{ p=$(cat "$S/$key.pid" 2>/dev/null) && [ -d "/proc/$p" ] && [ "$(cut -d' ' -f3 "/proc/$p/stat")" != Z ]; }}
stop() {{ if alive; then kill "$(cat "$S/$key.pid")"; while alive; do sleep 0.05; done; fi; }}
echo "$*" >> "$S/calls"
case "$2" in
  cat) [ -e '{u}'/"$unit" ] ;;
  is-active) alive ;;
  show) if [ "$4" = ExecStart ]; then echo "{{ path=$(cat "$S/$key.exec" 2>/dev/null || cat "$S/exec" 2>/dev/null || echo '{home}/.local/bin/'"$bin") ; argv[]=$bin serve ; }}";
        elif [ "$4" = FragmentPath ]; then cat "$S/$key.fragment" 2>/dev/null || echo '{u}'/"$unit";
        elif alive && [ ! -e "$S/hide-pid" ]; then cat "$S/$key.pid"; else echo 0; fi ;;
  stop) stop ;;
  disable)
    l='{u}'/"$unit"
    while [ -L "$l" ]; do
      n=$(readlink "$l"); rm "$l"
      case "$n" in /*) l="$n" ;; *) l='{u}'/"$n" ;; esac
      case "$l" in '{u}'/*) ;; *) break ;; esac
    done ;;
  restart)
    stop
    setsid "$S/service" "$key" >> "$S/log" 2>&1 < /dev/null &
    echo $! > "$S/$key.pid" ;;
  *) exit 0 ;;
esac
"#
            ),
        );
        Service { env, port, _reservation: reservation }
    }

    fn legacy_update(svc: &Service) -> Output {
        let current = format!("v{}", env!("CARGO_PKG_VERSION"));
        svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--version", &current])
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn update_moves_the_legacy_service_to_inspan() {
        let svc = legacy_installed().await;
        let exec = "[Service]\nExecStart=\nExecStart=%h/.local/bin/t3cm serve --port 1\n";
        let exec_conf = svc.units().join(format!("{LEGACY_UNIT}.d/exec.conf"));
        std::fs::write(&exec_conf, exec).unwrap();
        std::fs::set_permissions(&exec_conf, std::fs::Permissions::from_mode(0o600)).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(out.status.success(), "{t}");
        assert!(t.contains("t3cm is now inspan"), "the old name prints its notice: {t}");
        assert!(t.contains("Moved the service to inspan"), "{t}");
        assert!(t.contains("is up to date"), "{t}");
        assert_eq!(healthz(svc.port).as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert!(svc.alive("inspan") && !svc.alive("t3-codemode"), "only the inspan service runs");
        assert!(!svc.units().join(LEGACY_UNIT).exists());
        let unit = std::fs::read_to_string(svc.units().join("inspan.service")).unwrap();
        assert_eq!(unit, SHIPPED_UNIT.replace("Nice=5", "Nice=7"), "the old unit's settings carry over");
        assert!(
            svc.units().join("inspan.service.d/port.conf").is_file()
                && !svc.units().join("t3-codemode.service.d").exists()
        );
        assert_eq!(
            std::fs::read_to_string(svc.units().join("inspan.service.d/exec.conf")).unwrap(),
            exec.replace("/t3cm serve", "/inspan serve"),
            "a drop-in that started t3cm starts inspan"
        );
        let mode = std::fs::metadata(svc.units().join("inspan.service.d/exec.conf")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the rewritten drop-in keeps its mode");
        let bin = svc.env.dir.path().join(".local/bin");
        assert!(std::fs::symlink_metadata(bin.join("inspan")).unwrap().is_file());
        assert_eq!(std::fs::read_link(bin.join("t3cm")).unwrap(), Path::new("inspan"));
        assert_eq!(leftovers(&bin.join("inspan")), ["inspan", "t3cm"]);
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        for call in [
            "--user disable t3-codemode.service",
            "--user stop t3-codemode.service",
            "--user enable inspan.service",
            "--user restart inspan.service",
        ] {
            assert!(calls.contains(call), "{call} missing: {calls}");
        }
        let again = svc.env.inspan(&[
            "update",
            "--port",
            &svc.port.to_string(),
            "--version",
            &format!("v{}", env!("CARGO_PKG_VERSION")),
        ]);
        assert!(again.status.success(), "{}", text(&again));
        assert!(
            !text(&again).contains("Moving the service"),
            "a second update finds nothing to move: {}",
            text(&again)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_legacy_service_that_cannot_move_is_put_back() {
        let svc = legacy_installed().await;
        std::fs::write(svc.fake().join("inspan-crashes"), "").unwrap();
        let legacy_bin = std::fs::read(&svc.env.bin).unwrap();
        let exec = "[Service]\nExecStart=\nExecStart=%h/.local/bin/t3cm serve\n";
        let exec_conf = svc.units().join(format!("{LEGACY_UNIT}.d/exec.conf"));
        std::fs::write(&exec_conf, exec).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("the inspan service did not come up"), "{t}");
        assert_eq!(std::fs::read_to_string(&exec_conf).unwrap(), exec, "the old drop-in comes back unchanged");
        assert!(t.contains("the t3-codemode service is back as it was"), "{t}");
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
        assert!(svc.alive("t3-codemode") && !svc.alive("inspan"));
        assert_eq!(std::fs::read_to_string(svc.units().join(LEGACY_UNIT)).unwrap(), legacy_unit());
        assert!(!svc.units().join("inspan.service").exists());
        assert!(svc.units().join("t3-codemode.service.d/port.conf").is_file());
        let bin = svc.env.dir.path().join(".local/bin");
        assert!(std::fs::read(bin.join("t3cm")).unwrap() == legacy_bin);
        assert_eq!(leftovers(&svc.env.bin), ["t3cm"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_move_keeps_the_inspan_files_already_there() {
        let svc = legacy_installed().await;
        std::fs::write(svc.fake().join("inspan-crashes"), "").unwrap();
        let bin = svc.env.dir.path().join(".local/bin");
        std::fs::write(bin.join("inspan"), "an earlier inspan").unwrap();
        std::fs::write(svc.units().join("inspan.service"), "an earlier unit").unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("the t3-codemode service is back as it was"), "{t}");
        assert!(svc.alive("t3-codemode") && !svc.alive("inspan"));
        assert_eq!(std::fs::read_to_string(bin.join("inspan")).unwrap(), "an earlier inspan");
        assert_eq!(std::fs::read_to_string(svc.units().join("inspan.service")).unwrap(), "an earlier unit");
        assert_eq!(leftovers(&svc.env.bin), ["inspan", "t3cm"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_move_keeps_a_dangling_inspan_unit_link() {
        let svc = legacy_installed().await;
        std::fs::write(svc.fake().join("inspan-crashes"), "").unwrap();
        let elsewhere = svc.env.dir.path().join("units-elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let hop = svc.units().join("hop.service");
        std::os::unix::fs::symlink(elsewhere.join("inspan.service"), &hop).unwrap();
        let link = svc.units().join("inspan.service");
        std::os::unix::fs::symlink(&hop, &link).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("the t3-codemode service is back as it was"), "{t}");
        assert!(svc.alive("t3-codemode") && !svc.alive("inspan"));
        assert_eq!(std::fs::read_link(&link).unwrap(), hop, "the link stays");
        assert_eq!(std::fs::read_link(&hop).unwrap(), elsewhere.join("inspan.service"), "so does the link it names");
        assert!(!elsewhere.join("inspan.service").exists(), "the unit the move wrote through the link goes");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_move_never_removes_a_file_it_did_not_create() {
        let svc = legacy_installed().await;
        let link = svc.units().join("inspan.service");
        std::os::unix::fs::symlink("inspan.service.d/port.conf", &link).unwrap();
        let port_conf = svc.units().join(format!("{LEGACY_UNIT}.d/port.conf"));
        let before = std::fs::read_to_string(&port_conf).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("the t3-codemode service is back as it was"), "{t}");
        assert!(svc.alive("t3-codemode") && !svc.alive("inspan"));
        assert_eq!(std::fs::read_to_string(&port_conf).unwrap(), before, "the legacy drop-in it moved comes back");
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("inspan.service.d/port.conf"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_move_leaves_the_legacy_unit_untouched() {
        let svc = legacy_installed().await;
        std::fs::write(svc.fake().join("inspan-crashes"), "").unwrap();
        let unit = svc.units().join(LEGACY_UNIT);
        let long_ago = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        std::fs::File::options().write(true).open(&unit).unwrap().set_modified(long_ago).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("the t3-codemode service is back as it was"), "{t}");
        assert!(svc.alive("t3-codemode"));
        assert_eq!(std::fs::read_to_string(&unit).unwrap(), legacy_unit());
        assert_eq!(std::fs::metadata(&unit).unwrap().modified().unwrap(), long_ago, "the rollback never rewrites it");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unreadable_inspan_unit_is_left_alone() {
        let svc = legacy_installed().await;
        let unit = svc.units().join("inspan.service");
        std::fs::write(&unit, "an earlier unit").unwrap();
        std::fs::set_permissions(&unit, std::fs::Permissions::from_mode(0o000)).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        std::fs::set_permissions(&unit, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("inspan.service, so the service was left as it is"), "{t}");
        assert!(svc.alive("t3-codemode") && !svc.alive("inspan"));
        assert_eq!(std::fs::read_to_string(&unit).unwrap(), "an earlier unit");
        assert!(svc.units().join(LEGACY_UNIT).exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_legacy_service_that_runs_another_t3cm_is_left_alone() {
        let svc = legacy_installed().await;
        let drop_in = svc.units().join(format!("{LEGACY_UNIT}.d/exec.conf"));
        std::fs::write(&drop_in, "[Service]\nExecStart=\nExecStart=/opt/local/.local/bin/t3cm serve\n").unwrap();
        std::fs::write(svc.fake().join("t3-codemode.exec"), "/opt/local/.local/bin/t3cm").unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("runs a t3cm other than") && t.contains("/opt/local/.local/bin/t3cm"), "{t}");
        assert!(svc.alive("t3-codemode") && !svc.alive("inspan"));
        assert_eq!(std::fs::read_to_string(svc.units().join(LEGACY_UNIT)).unwrap(), legacy_unit());
        assert!(drop_in.is_file());
        assert!(!svc.units().join("inspan.service").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_legacy_service_is_not_moved_while_inspan_already_runs() {
        let svc = legacy_installed().await;
        let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        std::fs::write(svc.fake().join("inspan.pid"), other.id().to_string()).unwrap();
        std::fs::create_dir_all(svc.units().join("inspan.service.d")).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let _ = other.kill();
        let _ = other.wait();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("inspan.service already runs next to t3-codemode.service"), "{t}");
        assert!(svc.alive("t3-codemode"));
        assert!(svc.units().join(LEGACY_UNIT).exists());
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert!(!calls.contains("stop t3-codemode.service"), "{calls}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_legacy_unit_outside_the_config_folder_is_left_alone() {
        let svc = legacy_installed().await;
        let elsewhere = svc.env.dir.path().join(".local/share/systemd/user").join(LEGACY_UNIT);
        std::fs::write(svc.fake().join("t3-codemode.fragment"), elsewhere.display().to_string()).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (legacy_update(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains(".local/share/systemd/user"), "{t}");
        assert!(svc.alive("t3-codemode") && !svc.alive("inspan"));
        assert!(svc.units().join(LEGACY_UNIT).exists());
        assert!(!svc.units().join("inspan.service").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_legacy_service_is_not_moved_without_a_restart() {
        let svc = legacy_installed().await;
        let (out, svc) = tokio::task::spawn_blocking(move || {
            let current = format!("v{}", env!("CARGO_PKG_VERSION"));
            (svc.env.inspan(&["update", "--no-restart", "--port", &svc.port.to_string(), "--version", &current]), svc)
        })
        .await
        .unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("without --no-restart"), "{t}");
        assert!(svc.alive("t3-codemode"));
        assert!(svc.units().join(LEGACY_UNIT).exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn update_restarts_the_service_onto_the_new_release() {
        let changed = SHIPPED_UNIT.replace("Nice=5", "Nice=6");
        let svc = installed(STUB, Some(&changed)).await;
        let (out, svc) = tokio::task::spawn_blocking(move || (svc.update(), svc)).await.unwrap();
        let t = text(&out);
        assert!(out.status.success(), "{t}");
        assert!(t.contains(&format!("inspan updated: {} -> {NEW}", env!("CARGO_PKG_VERSION"))), "{t}");
        assert_eq!(healthz(svc.port).as_deref(), Some(NEW));
        assert_eq!(leftovers(&svc.env.bin), ["inspan", "t3cm"], "the backup goes once the new release serves");
        let home = svc.env.dir.path();
        let local = std::fs::read_to_string(home.join(".config/systemd/user/inspan.service")).unwrap();
        assert_eq!(local, SHIPPED_UNIT, "the updater never writes the unit");
        let saved = std::fs::read_to_string(svc.env.state().join("inspan.service")).unwrap();
        assert_eq!(saved, changed);
        assert!(t.contains("This release changes inspan.service"), "{t}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_release_that_will_not_serve_is_rolled_back() {
        let svc = installed(CRASHES, None).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            let out = svc.update();
            assert!(started.elapsed() < Duration::from_secs(30), "the rollback waited out the health timeout");
            (out, svc)
        })
        .await
        .unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("the service stopped before it reported 9.9.9"), "{t}");
        assert!(t.contains(&format!("Rolled back to {}", env!("CARGO_PKG_VERSION"))), "{t}");
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert_eq!(leftovers(&svc.env.bin), ["inspan"], "a failed release leaves the shim alone");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_records_the_restart_onto_the_new_release() {
        let svc = installed(STUB, None).await;
        let (out, svc) = tokio::task::spawn_blocking(move || {
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Done, "{p:?}");
        assert_eq!((p.to.as_deref(), p.error), (Some(NEW), None));
        assert_eq!(healthz(svc.port).as_deref(), Some(NEW));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_records_a_checksum_failure() {
        let svc = installed_from(STUB, None, true).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || {
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
        assert!(p.error.as_deref().unwrap_or_default().contains("checksum mismatch"), "{p:?}");
        assert_eq!(p.to.as_deref(), Some(NEW), "{p:?}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn strict_provenance_authenticates_the_selected_release_and_workflow() {
        let svc = installed(STUB, None).await;
        write_gh(
            &svc.env,
            r#"test "$2" = verify && test -f "$3" && shift 3 &&
            test "$*" = "-R OttoOps/inspan --source-ref refs/tags/v9.9.9 --signer-workflow OttoOps/inspan/.github/workflows/release.yml" &&
            echo verified > "$HOME/verified" && exit 0
            exit 1"#,
        );
        let (out, svc) = tokio::task::spawn_blocking(move || {
            let state = svc.fake().join("state");
            let mut p = board_progress("selected");
            p.to = Some(NEW.to_owned());
            p.window_start = Some(p.at.clone());
            inspan::board_update::write_progress(&state, &p).unwrap();
            let args = [
                "update",
                "--state-dir",
                state.to_str().unwrap(),
                "--port",
                &svc.port.to_string(),
                "--version",
                NEW,
                "--progress",
                "selected",
                "--strict-provenance",
            ];
            (svc.env.inspan(&args), svc)
        })
        .await
        .unwrap();
        assert!(out.status.success(), "{}", text(&out));
        assert!(svc.env.dir.path().join("verified").is_file());
        let completed = inspan::board_update::read_progress(&svc.fake().join("state")).unwrap();
        assert_eq!(completed.stage, inspan::board_update::UpdateStage::Done);
        assert!(svc.serves(NEW));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_that_cannot_check_provenance_with_the_services_token_installs_nothing() {
        let svc = installed(STUB, None).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        inspan::fake::write_executable(&svc.env.path().join("gh"), "#!/bin/sh\nexit 1\n");
        let (out, svc) = tokio::task::spawn_blocking(move || {
            board_started(&svc.env, "b1");
            let port = svc.port.to_string();
            let args = ["update", "--port", &port, "--progress", "b1", "--strict-provenance", "--token-withheld"];
            (svc.env.inspan(&args), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
        let error = p.error.as_deref().unwrap_or_default();
        assert!(error.contains("the provenance check cannot run") && error.contains("GH_TOKEN"), "{p:?}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_stops_when_the_service_is_set_to_start_another_binary() {
        let svc = installed(STUB, None).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        let elsewhere = svc.env.dir.path().join("elsewhere/inspan");
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        inspan::fake::copy_executable(&svc.env.bin, &elsewhere);
        std::fs::write(svc.fake().join("inspan.exec"), elsewhere.display().to_string()).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || {
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
        assert!(p.error.as_deref().unwrap_or_default().contains("is now set to start"), "{p:?}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert_eq!(calls.matches("restart").count(), 1, "{calls}");
    }

    fn local_is_active(svc: &Service) -> PathBuf {
        let root = svc.fake().join("state/unridden");
        std::fs::create_dir_all(&root).unwrap();
        let record = serde_json::json!({ "runtime": null, "models": {}, "active": "small" });
        std::fs::write(root.join("install.json"), record.to_string()).unwrap();
        root
    }

    fn update_here(svc: &Service) -> Output {
        let state = svc.fake().join("state");
        svc.env.inspan(&["update", "--state-dir", state.to_str().unwrap(), "--port", &svc.port.to_string()])
    }

    fn stages_local(after_restart: &str) -> String {
        let staged = r#"case "$1" in
  component-worker)
    PATH=/usr/bin:/bin
    sed -e "s/@PREVIOUS@/${10}/" -e "s/@BINARY@/$(sha256sum "$0" | cut -d' ' -f1)/" \
      "$4/unridden/staged.json" > "$4/unridden/paired-update.json"
    mkdir -p "$4/unridden/runtime/0.0.1-cpu-@STAGED@"
    exit ;;
  serve) PATH=/usr/bin:/bin sed -i "@AFTER@" "$6/unridden/paired-update.json" ;;
esac
case "$1" in"#
            .replace("@AFTER@", after_restart)
            .replace("@STAGED@", STAGED_RUNTIME);
        STUB.replacen("case \"$1\" in", &staged, 1)
    }

    fn offer_handoff(root: &Path) {
        let settings = serde_json::to_vec(&inspan::unridden_run::UnriddenRunConfig::default()).unwrap();
        let original: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("install.json")).unwrap()).unwrap();
        let pair = serde_json::json!({
            "id": "handoff-1",
            "binary": "@BINARY@",
            "target": NEW,
            "previous": env!("CARGO_PKG_VERSION"),
            "previousHash": "@PREVIOUS@",
            "original": original,
            "replacement": fake_runtime(STAGED_RUNTIME),
            "settings": hex(&settings),
            "healthTimeoutSecs": 1,
            "active": false,
            "phase": "prepared",
        });
        std::fs::write(root.join("staged.json"), pair.to_string()).unwrap();
    }

    async fn updated_with_local(after_restart: &str) -> (Output, Service, Vec<u8>) {
        let svc = installed(&stages_local(after_restart), None).await;
        write_gh(&svc.env, "exit 0");
        offer_handoff(&local_is_active(&svc));
        let before = std::fs::read(&svc.env.bin).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (update_here(&svc), svc)).await.unwrap();
        (out, svc, before)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_local_check_that_outlasts_its_own_deadline_rolls_back() {
        let (out, svc, before) = updated_with_local("s/prepared/testing/").await;
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("timed out checking the new Local worker"), "{t}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    const BEFORE_PAIRS: &str =
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'inspan 0.0.1' ;;\n  skills) ;;\n  *) exit 2 ;;\nesac\n";

    const OLD_RUNTIME: &str = "0123456789abcdef01234567";
    const NEW_RUNTIME: &str = "76543210fedcba9876543210";
    const STAGED_RUNTIME: &str = "89abcdef0123456789abcdef";
    const HANDOFF: &str = "paired-update.json";
    const LOCAL_CHECK: &str = concat!("local-check-", env!("CARGO_PKG_VERSION"), ".json");
    /// What a release with its own file for the check does to the handoff when it finds Local stopped.
    const LOCAL_STOPPED: &str =
        r#"s/prepared/deferred/; s/\"hostStays\":false,//; s/\"active\":false/&,\"hostStays\":true/"#;

    fn fake_runtime(id: &str) -> serde_json::Value {
        serde_json::json!({
            "version": "0.0.1", "commit": "next", "flavor": "cpu", "dir": format!("0.0.1-cpu-{id}"),
            "server": "linked", "source": "", "uv": "", "worker": "f".repeat(64),
        })
    }

    fn read_json(path: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    /// What the update to this release left: its runtime in use, with `check` as the phase and file of its first
    /// decision check, and the runtime that answered before it.
    fn earlier_update(env: &Env, check: Option<(&str, &str)>) -> PathBuf {
        let root = env.state().join("unridden");
        for id in [OLD_RUNTIME, NEW_RUNTIME] {
            std::fs::create_dir_all(root.join("runtime").join(format!("0.0.1-cpu-{id}"))).unwrap();
        }
        let record = |id| serde_json::json!({ "runtime": fake_runtime(id), "models": {}, "active": "small" });
        std::fs::write(root.join("install.json"), record(NEW_RUNTIME).to_string()).unwrap();
        if let Some((phase, file)) = check {
            let pair = serde_json::json!({
                "id": "earlier", "binary": "b", "target": env!("CARGO_PKG_VERSION"), "previous": "0.0.0",
                "previousHash": "p", "original": record(OLD_RUNTIME), "settings": "s", "healthTimeoutSecs": 1,
                "active": false, "phase": phase, "replacement": fake_runtime(NEW_RUNTIME),
            });
            std::fs::write(root.join(file), pair.to_string()).unwrap();
        }
        root
    }

    fn runtime_in_use(root: &Path) -> serde_json::Value {
        read_json(&root.join("install.json"))["runtime"].clone()
    }

    fn runtime_ids(env: &Env) -> Vec<String> {
        let runtimes = std::fs::read_dir(env.state().join("unridden/runtime")).unwrap();
        let mut ids: Vec<String> = runtimes
            .map(|e| e.unwrap().file_name().to_string_lossy().rsplit_once('-').unwrap().1.to_string())
            .collect();
        ids.sort();
        ids
    }

    async fn go_back_with_local(check: Option<(&str, &str)>) -> (Output, Env) {
        let (env, _releases) = publishing("0.0.1", BEFORE_PAIRS).await;
        write_gh(&env, "exit 0");
        earlier_update(&env, check);
        let args = ["update", "--no-restart", "--port", "9", "--version", "v0.0.1"];
        let out = tokio::task::block_in_place(|| env.inspan(&args));
        (out, env)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn going_back_to_a_release_that_cannot_prepare_local_still_installs_it() {
        for check in [None, Some(("healthy", HANDOFF))] {
            let (out, env) = go_back_with_local(check).await;
            let t = text(&out);
            assert!(out.status.success(), "{t}");
            assert!(t.contains("choose Repair runtime in Settings"), "{t}");
            assert_eq!(std::fs::read_to_string(&env.bin).unwrap(), BEFORE_PAIRS);
            assert!(!env.state().join("unridden").join(HANDOFF).exists());
            assert_eq!(runtime_ids(&env), [NEW_RUNTIME]);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn going_back_while_a_local_check_waits_leaves_the_runtime_that_last_answered_in_use() {
        for file in [HANDOFF, LOCAL_CHECK] {
            let (out, env) = go_back_with_local(Some(("deferred", file))).await;
            assert!(out.status.success(), "{file}: {}", text(&out));
            assert_eq!(std::fs::read_to_string(&env.bin).unwrap(), BEFORE_PAIRS);
            let root = env.state().join("unridden");
            assert_eq!(runtime_in_use(&root), fake_runtime(OLD_RUNTIME), "{file}");
            assert!(root.join(LOCAL_CHECK).exists() && !root.join(HANDOFF).exists(), "{file}");
            assert_eq!(runtime_ids(&env), [OLD_RUNTIME, NEW_RUNTIME], "the service still runs the release before");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_waits_for_a_local_check_that_runs() {
        for file in [HANDOFF, LOCAL_CHECK] {
            let (out, env) = go_back_with_local(Some(("testing", file))).await;
            let t = text(&out);
            assert!(!out.status.success(), "{t}");
            assert!(t.contains("Update again when the check finishes"), "{t}");
            let root = env.state().join("unridden");
            assert_eq!(read_json(&root.join(file))["phase"], "testing");
            assert_eq!(runtime_in_use(&root), fake_runtime(NEW_RUNTIME));
            assert_eq!(runtime_ids(&env), [OLD_RUNTIME, NEW_RUNTIME]);
            assert_ne!(std::fs::read(&env.bin).unwrap(), BEFORE_PAIRS.as_bytes());
        }
    }

    async fn with_a_waiting_check(script: &str, auto_update: bool) -> (Service, Releases, PathBuf) {
        let (svc, releases) = self_updating_service(Some("exit 0"), NEW, script).await;
        let root = earlier_update(&svc.env, Some(("deferred", LOCAL_CHECK)));
        offer_handoff(&root);
        svc.start_with(auto_update);
        (svc, releases, root)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn another_update_installs_while_a_local_check_waits() {
        for route in ["terminal", "board", "automatic"] {
            let automatic = route == "automatic";
            let (svc, _releases, root) = with_a_waiting_check(&stages_local(LOCAL_STOPPED), automatic).await;
            if automatic {
                svc.until_stage(UpdateStage::Done).await;
            } else {
                let port = svc.port.to_string();
                let mut args = vec!["update", "--port", &port];
                if route == "board" {
                    board_started(&svc.env, "b1");
                    args.extend(["--progress", "b1"]);
                }
                let out = tokio::task::block_in_place(|| svc.env.inspan(&args));
                assert!(out.status.success(), "{route}: {}", text(&out));
                assert!(text(&out).contains("Its next start checks the new worker"), "{route}: {}", text(&out));
            }
            assert_eq!(healthz(svc.port).as_deref(), Some(NEW), "{route}");
            assert_eq!(runtime_in_use(&root), fake_runtime(OLD_RUNTIME), "{route}: the last one that answered");
            assert_eq!(read_json(&root.join(HANDOFF))["original"]["runtime"], fake_runtime(OLD_RUNTIME), "{route}");
            assert_eq!(runtime_ids(&svc.env), [OLD_RUNTIME, STAGED_RUNTIME], "{route}");
            assert!(!root.join(LOCAL_CHECK).exists(), "{route}: the next release has a check of its own");
            assert!(!svc.env.bin.with_file_name("inspan.old").exists(), "{route}: only Local can still go back");
        }
    }

    fn refused_on_the_board(svc: &Service, extra: &[&str]) -> inspan::board_update::UpdateProgress {
        let before = std::fs::read(&svc.env.bin).unwrap();
        board_started(&svc.env, "b1");
        let port = svc.port.to_string();
        let args = [&["update", "--port", &port, "--progress", "b1"][..], extra].concat();
        let out = tokio::task::block_in_place(|| svc.env.inspan(&args));
        assert!(!out.status.success(), "{}", text(&out));
        assert!(std::fs::read(&svc.env.bin).unwrap() == before, "nothing was installed");
        let p = recorded(&svc.env);
        assert_eq!(p.stage, UpdateStage::Failed, "{p:?}");
        let step = p.next_step.as_deref().unwrap_or_default();
        assert!(text(&out).contains(step), "the terminal prints the step too: {}", text(&out));
        p
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_that_local_holds_back_records_the_step_that_clears_it() {
        let svc = installed(&stages_local(LOCAL_STOPPED), None).await;
        write_gh(&svc.env, "exit 0");
        let root = earlier_update(&svc.env, Some(("testing", LOCAL_CHECK)));
        offer_handoff(&root);
        let checking = refused_on_the_board(&svc, &[]);
        assert_eq!(checking.error.as_deref(), Some("Local is checking its new worker"));
        assert_eq!(checking.next_step.as_deref(), Some("Update again when the check finishes."));

        std::fs::remove_file(root.join(LOCAL_CHECK)).unwrap();
        let install = std::fs::File::create(root.join(".install.json.inspan-lock")).unwrap();
        install.lock().unwrap();
        let installing = refused_on_the_board(&svc, &[]);
        assert_eq!(installing.error.as_deref(), Some("a Local install is running"));
        assert!(installing.next_step.unwrap().starts_with("Wait for the install to finish or cancel it"));
        assert!(!root.join(HANDOFF).exists(), "the new release was not asked to prepare Local");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_without_a_provenance_check_names_a_step_only_when_the_terminal_needs_one() {
        let svc = installed(STUB, None).await;
        let (strict, withheld) = (["--strict-provenance"], ["--strict-provenance", "--token-withheld"]);
        let no_step = |p: inspan::board_update::UpdateProgress, says: &str| {
            assert_eq!(p.next_step, None, "{p:?}");
            assert!(p.error.as_deref().unwrap_or_default().contains(says), "{p:?}");
            p.error.unwrap_or_default().contains("GH_TOKEN")
        };
        let no_login = || inspan::fake::write_executable(&svc.env.path().join("gh"), "#!/bin/sh\nexit 1\n");
        let old_gh = || fake_gh(&svc.env, r#"unknown command "attestation" for "gh""#);

        old_gh();
        assert!(!no_step(refused_on_the_board(&svc, &strict), "upgrade gh, or run `inspan update` in a terminal"));
        no_login();
        assert!(!no_step(refused_on_the_board(&svc, &strict), "gh auth login, or run `inspan update` in a terminal"));

        earlier_update(&svc.env, None);
        for flags in [&strict[..], &[]] {
            let login = refused_on_the_board(&svc, flags);
            assert_eq!(login.next_step.as_deref(), Some("Install gh and run gh auth login, then update again."));
        }
        assert!(no_step(refused_on_the_board(&svc, &withheld), "run `inspan update` in a terminal"));
        std::fs::remove_file(svc.env.path().join("gh")).unwrap();
        let absent = refused_on_the_board(&svc, &withheld);
        assert_eq!(absent.next_step.as_deref(), Some("Install gh and run gh auth login, then update again."));
        old_gh();
        let old = refused_on_the_board(&svc, &withheld);
        assert_eq!(old.next_step.as_deref(), Some("Upgrade gh, then update again."));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_that_stages_nothing_leaves_the_waiting_check_as_it_was() {
        let (svc, _releases, root) = with_a_waiting_check(STUB, false).await;
        let before = (std::fs::read(&svc.env.bin).unwrap(), read_json(&root.join(LOCAL_CHECK)));
        let args = ["update", "--port", &svc.port.to_string()];
        let out = tokio::task::block_in_place(|| svc.env.inspan(&args));
        assert!(!out.status.success(), "{}", text(&out));
        assert!(text(&out).contains("did not stage a worker"), "{}", text(&out));
        assert!((std::fs::read(&svc.env.bin).unwrap(), read_json(&root.join(LOCAL_CHECK))) == before);
        assert_eq!(runtime_in_use(&root), fake_runtime(NEW_RUNTIME));
        assert_eq!(runtime_ids(&svc.env), [OLD_RUNTIME, NEW_RUNTIME]);
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_that_rolls_back_leaves_the_runtime_that_last_answered() {
        let (svc, _releases, root) = with_a_waiting_check(&stages_local("s/prepared/testing/"), false).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        let args = ["update", "--port", &svc.port.to_string()];
        let out = tokio::task::block_in_place(|| svc.env.inspan(&args));
        assert!(!out.status.success(), "{}", text(&out));
        assert!(text(&out).contains("timed out checking the new Local worker"), "{}", text(&out));
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
        assert_eq!(runtime_in_use(&root), fake_runtime(OLD_RUNTIME));
        assert!(runtime_ids(&svc.env).contains(&OLD_RUNTIME.to_string()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_release_without_its_own_local_check_keeps_the_previous_inspan_until_its_first_decision() {
        let (out, svc, _) = updated_with_local("s/prepared/deferred/").await;
        let t = text(&out);
        assert!(out.status.success(), "{t}");
        assert!(t.contains("Keeping the previous pair"), "{t}");
        assert!(svc.serves(NEW));
        assert_eq!(leftovers(&svc.env.bin), ["inspan", "inspan.old", "t3cm"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inspan_rolls_back_even_when_local_cannot_be_restored() {
        let (out, svc, before) = updated_with_local("s/prepared/testing/; s/handoff-1/handoff-2/").await;
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("Local was not restored before the rollback: another update now owns Local"), "{t}");
        assert!(t.contains(&format!("Rolled back to {}", env!("CARGO_PKG_VERSION"))), "{t}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_terminal_update_with_local_active_says_how_to_sign_in_to_gh() {
        let svc = installed(STUB, None).await;
        local_is_active(&svc);
        let before = std::fs::read(&svc.env.bin).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (update_here(&svc), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("Install gh and run gh auth login, then update again"), "{t}");
        assert!(!t.contains("in a terminal") && !t.contains("GH_TOKEN"), "{t}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_strict_board_update_with_a_gh_too_old_to_attest_installs_nothing() {
        let svc = installed(STUB, None).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        fake_gh(&svc.env, r#"unknown command "attestation" for "gh""#);
        let (out, svc) = tokio::task::spawn_blocking(move || {
            board_started(&svc.env, "b1");
            let args = ["update", "--port", &svc.port.to_string(), "--progress", "b1", "--strict-provenance"];
            (svc.env.inspan(&args), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
        assert!(p.error.as_deref().unwrap_or_default().contains("the provenance check cannot run"), "{p:?}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_leaves_a_legacy_service_for_the_terminal() {
        let svc = legacy_installed().await;
        let (out, svc) = tokio::task::spawn_blocking(move || {
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
        assert!(p.error.as_deref().unwrap_or_default().contains("legacy t3-codemode.service"), "{p:?}");
        assert!(svc.units().join(LEGACY_UNIT).exists(), "the legacy unit stays in place");
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert!(!calls.contains("disable"), "{calls}");
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_whose_skills_sync_fails_still_reports_the_new_service() {
        let svc = installed(&STUB.replace("--version)", "skills) exit 1 ;;\n  --version)"), None).await;
        let (out, svc) = tokio::task::spawn_blocking(move || {
            install_skills(&svc.env);
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Done, "{p:?}");
        assert!(p.error.as_deref().unwrap_or_default().contains("skills update failed"), "{p:?}");
        assert_eq!(healthz(svc.port).as_deref(), Some(NEW));
    }

    fn bumps_skills(script: &str) -> String {
        let manifest = inspan::platform::config_dir_under(Path::new("/h"), None).join("installed.json");
        let manifest = manifest.strip_prefix("/h").unwrap().display().to_string();
        let py = format!(
            r#"import hashlib, json, os
h = os.environ["HOME"]
f = h + "/.agents/skills/inspan-worker/procedure.md"
with open(f, "ab") as o: o.write(b"9.9.9 text\n")
m = h + "/{manifest}"
d = json.load(open(m))
d["files"]["inspan-worker/procedure.md"] = hashlib.sha256(open(f, "rb").read()).hexdigest()
a = h + "/.agents/skills/inspan-worker/added.md"
if os.path.exists(a): d["files"]["inspan-worker/added.md"] = hashlib.sha256(open(a, "rb").read()).hexdigest()
s = h + "/.agents/skills/inspan-workflow/slots.md"
d["files"]["inspan-workflow/slots.md"] = hashlib.sha256(open(s, "rb").read()).hexdigest()
n = h + "/.agents/skills/inspan-new"
os.makedirs(n, exist_ok=True)
with open(n + "/SKILL.md", "wb") as o: o.write(b"new in 9.9.9\n")
d["files"]["inspan-new/SKILL.md"] = hashlib.sha256(b"new in 9.9.9\n").hexdigest()
d["skills"] = sorted(d["skills"] + ["inspan-new"])
l = h + "/.claude/skills/inspan-new"
if os.path.isdir(h + "/.claude/skills") and not os.path.lexists(l): os.symlink(n, l)
d["release"] = "9.9.9"
json.dump(d, open(m, "w"))"#
        );
        script.replace(
            "--version)",
            &format!(
                "skills) echo \"$*\" >> \"$HOME/systemd/calls\"\n    \
                 [ ! -e \"$HOME/state/update-progress.json\" ] || /bin/cp \"$HOME/state/update-progress.json\" \"$HOME/systemd/progress-at-sync\"\n    \
                 /usr/bin/python3 -c '{py}' ;;\n  --version)"
            ),
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_syncs_the_skills_before_it_restarts_the_service() {
        let keeps_what_it_finds =
            "serve) /bin/cp -r \"$HOME/.agents/skills/inspan-worker\" \"$HOME/systemd/skills-at-start\"; exec";
        let svc = installed(&bumps_skills(STUB).replace("serve) exec", keeps_what_it_finds), None).await;
        let (out, svc) = tokio::task::spawn_blocking(move || {
            install_skills(&svc.env);
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(out.status.success(), "{}", text(&out));
        assert_eq!(recorded(&svc.env).stage, inspan::board_update::UpdateStage::Done);
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        let synced = calls.find("skills update").unwrap_or_else(|| panic!("no skills update: {calls}"));
        let restarted = calls.rfind("--user restart inspan.service").unwrap();
        assert!(synced < restarted, "the new skills are in place before the new service starts: {calls}");
        let at_sync: inspan::board_update::UpdateProgress =
            serde_json::from_slice(&std::fs::read(svc.fake().join("progress-at-sync")).unwrap()).unwrap();
        assert_eq!(at_sync.stage, inspan::board_update::UpdateStage::Downloading, "{at_sync:?}");
        assert_eq!(calls.matches("skills update").count(), 1, "{calls}");
        let at_start = std::fs::read_to_string(svc.fake().join("skills-at-start/procedure.md")).unwrap();
        assert!(at_start.ends_with("9.9.9 text\n"), "the new service starts with the new release's skills");
        assert_eq!(healthz(svc.port).as_deref(), Some(NEW));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rolled_back_update_puts_the_old_releases_skills_back() {
        let svc = installed(&bumps_skills(CRASHES), None).await;
        let skills = svc.env.dir.path().join(".agents/skills");
        let added = skills.join("inspan-worker/added.md");
        let edited = skills.join("inspan-workflow/slots.md");
        let link = svc.env.dir.path().join(".claude/skills/inspan-new");
        let (mine, local) = (added.clone(), edited.clone());
        let (out, svc) = tokio::task::spawn_blocking(move || {
            install_skills(&svc.env);
            std::fs::write(&mine, "there before the new release shipped it\n").unwrap();
            std::fs::write(&local, "a local edit the new release ships as is\n").unwrap();
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            (svc.update(), svc)
        })
        .await
        .unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert!(calls.contains("skills update"), "the new binary synced first: {calls}");
        let release = env!("CARGO_PKG_VERSION");
        assert!(t.contains(&format!("updated the skills from 9.9.9 to {release}")), "{t}");
        let home = svc.env.dir.path();
        let procedure = std::fs::read_to_string(home.join(".agents/skills/inspan-worker/procedure.md")).unwrap();
        assert!(!procedure.contains("9.9.9 text"), "the old release's text is back");
        let manifest = inspan::platform::config_dir_under(home, None).join("installed.json");
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
        assert_eq!(manifest["release"], release);
        assert!(manifest["files"].get("inspan-worker/added.md").is_none(), "{manifest}");
        assert!(added.is_file(), "a file that was there before the update stays");
        let kept = std::fs::read_to_string(&edited).unwrap();
        assert_eq!(kept, "a local edit the new release ships as is\n", "a local edit stays the user's");
        assert!(!skills.join("inspan-new").exists(), "a skill the failed release added is gone");
        assert!(manifest["files"].get("inspan-new/SKILL.md").is_none(), "{manifest}");
        let link = home.join(".claude/skills/inspan-new");
        assert!(std::fs::symlink_metadata(&link).is_err(), "its agent link is gone");
        let k = health(svc.port).expect("the service answers")["skills"].clone();
        assert_eq!((k["installed"].as_str(), k["serviceStale"].as_bool()), (Some(release), Some(false)), "{k}");
        assert!(t.contains(&format!("Rolled back to {}", env!("CARGO_PKG_VERSION"))), "{t}");
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rolled_back_update_keeps_an_agent_link_that_was_there_before() {
        let svc = installed(&bumps_skills(CRASHES), None).await;
        let home = svc.env.dir.path().to_path_buf();
        let link = home.join(".claude/skills/inspan-new");
        let (mine, target) = (link.clone(), home.join(".agents/skills/inspan-new"));
        let (out, svc) = tokio::task::spawn_blocking(move || {
            install_skills(&svc.env);
            std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&target, &mine).unwrap();
            (svc.update(), svc)
        })
        .await
        .unwrap();
        let t = text(&out);
        assert!(t.contains("Rolled back to"), "{t}");
        assert!(!home.join(".agents/skills/inspan-new").exists(), "{t}");
        assert!(std::fs::symlink_metadata(&link).is_ok(), "the link was the user's: {t}");
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rolled_back_board_update_records_that_the_skills_sync_failed_too() {
        let svc = installed(&CRASHES.replace("--version)", "skills) exit 1 ;;\n  --version)"), None).await;
        let (out, svc) = tokio::task::spawn_blocking(move || {
            install_skills(&svc.env);
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let error = recorded(&svc.env).error.unwrap_or_default();
        assert!(error.contains("Rolled back to"), "{error}");
        assert!(error.contains("The skills sync to 9.9.9 failed too"), "{error}");
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_board_update_keeps_the_old_service_and_records_why() {
        let svc = installed(CRASHES, None).await;
        let (out, svc) = tokio::task::spawn_blocking(move || {
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &svc.port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
        let error = p.error.unwrap_or_default();
        assert!(error.contains("the service stopped before it reported 9.9.9"), "{error}");
        assert!(error.contains(&format!("Rolled back to {}", env!("CARGO_PKG_VERSION"))), "{error}");
        assert!(svc.serves(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_board_update_from_another_listener_leaves_the_service_alone() {
        let svc = installed(STUB, None).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        let (_reservation, other_port) = reserve_service_port();
        let (out, svc) = tokio::task::spawn_blocking(move || {
            let _rogue = ChildGuard(
                Command::new("python3")
                    .args([
                        "-c",
                        &OLD_SERVER.replace(r#"\"0.0.1\""#, &format!(r#"\"{}\""#, env!("CARGO_PKG_VERSION"))),
                        "--port",
                        &other_port.to_string(),
                    ])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .unwrap(),
            );
            assert!(wait_for(other_port, env!("CARGO_PKG_VERSION")), "the separate listener never served");
            board_started(&svc.env, "b1");
            (svc.env.inspan(&["update", "--port", &other_port.to_string(), "--progress", "b1"]), svc)
        })
        .await
        .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!(p.stage, inspan::board_update::UpdateStage::Failed, "{p:?}");
        assert!(p.error.as_deref().unwrap_or_default().contains("is not the inspan service"), "{p:?}");
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert_eq!(calls.matches("restart").count(), 1, "{calls}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert_eq!(healthz(svc.port).as_deref(), Some(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_is_refused_while_the_service_serves_another_version() {
        let svc = installed(STUB, None).await;
        let other = svc.fake().join("service");
        inspan::fake::write_executable(
            &other,
            &format!("#!/bin/sh\nexec python3 -c '{}' --port {}\n", OLD_SERVER, svc.port),
        );
        svc.restart();
        assert!(svc.serves("0.0.1"));
        let before = std::fs::read(&svc.env.bin).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (svc.update(), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("an inspan 0.0.1 answers"), "{t}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert_eq!(leftovers(&svc.env.bin), ["inspan"]);
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert_eq!(calls.matches("restart").count(), 2, "{calls}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_is_refused_when_the_service_binary_is_unknown() {
        let svc = installed(STUB, None).await;
        std::fs::write(svc.fake().join("hide-pid"), "").unwrap();
        let before = std::fs::read(&svc.env.bin).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || {
            (svc.env.inspan(&["update", "--no-restart", "--port", &svc.port.to_string()]), svc)
        })
        .await
        .unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("could not tell which binary the running service runs"), "{t}");
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
    }

    fn serve_old(svc: &Service) -> Vec<u8> {
        let script = svc.fake().join("service");
        let normal = std::fs::read(&script).unwrap();
        inspan::fake::write_executable(
            &script,
            &format!("#!/bin/sh\nexec python3 -c '{}' --port {}\n", OLD_SERVER, svc.port),
        );
        svc.restart();
        assert!(svc.serves("0.0.1"));
        normal
    }

    fn up_to_date(svc: &Service, extra: &[&str]) -> Output {
        let current = format!("v{}", env!("CARGO_PKG_VERSION"));
        let port = svc.port.to_string();
        let mut args = vec!["update", "--port", &port, "--version", &current];
        args.extend_from_slice(extra);
        svc.env.inspan(&args)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_up_to_date_update_restarts_a_stale_service() {
        let svc = installed(STUB, None).await;
        let normal = serve_old(&svc);
        std::fs::write(svc.fake().join("service"), normal).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (up_to_date(&svc, &[]), svc)).await.unwrap();
        let t = text(&out);
        assert!(out.status.success(), "{t}");
        assert!(t.contains("is up to date"), "{t}");
        assert!(
            t.contains(&format!("The service still runs inspan 0.0.1; restarting it on {}", env!("CARGO_PKG_VERSION"))),
            "{t}"
        );
        assert_eq!(healthz(svc.port).as_deref(), Some(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_up_to_date_update_clears_stale_skills_from_the_service_it_restarts() {
        let svc = installed(STUB, None).await;
        install_skills(&svc.env);
        let file = svc.env.dir.path().join(".agents/skills/inspan-worker/procedure.md");
        std::fs::remove_file(&file).unwrap();
        let normal = serve_old(&svc);
        std::fs::write(svc.fake().join("service"), normal).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (up_to_date(&svc, &[]), svc)).await.unwrap();
        let t = text(&out);
        assert!(out.status.success(), "{t}");
        assert!(t.contains("restarting it on") && t.contains("synced the skills"), "{t}");
        assert!(file.is_file());
        assert_no_skills_prompt(svc.port);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_up_to_date_update_takes_back_skills_a_newer_release_left_behind() {
        let svc = installed(STUB, None).await;
        crate::board::install_skills(svc.env.dir.path(), "9.9.9");
        let normal = serve_old(&svc);
        std::fs::write(svc.fake().join("service"), normal).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (up_to_date(&svc, &[]), svc)).await.unwrap();
        let t = text(&out);
        assert!(out.status.success(), "{t}");
        assert!(t.contains("restarting it on") && t.contains("updated the skills from 9.9.9"), "{t}");
        assert_no_skills_prompt(svc.port);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_up_to_date_update_names_the_restart_for_a_stale_service() {
        let svc = installed(STUB, None).await;
        serve_old(&svc);
        let (out, svc) = tokio::task::spawn_blocking(move || (up_to_date(&svc, &["--no-restart"]), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("still runs inspan 0.0.1"), "{t}");
        assert!(t.contains("systemctl --user restart inspan.service"), "{t}");
        assert!(!t.contains("is up to date"), "{t}");
        assert_eq!(healthz(svc.port).as_deref(), Some("0.0.1"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_up_to_date_update_leaves_a_service_on_another_binary_alone() {
        let svc = installed(STUB, None).await;
        serve_old(&svc);
        let other = svc.env.dir.path().join("other/inspan");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        inspan::fake::copy_executable(&svc.env.bin, &other);
        let (out, svc) = tokio::task::spawn_blocking(move || {
            let current = format!("v{}", env!("CARGO_PKG_VERSION"));
            let port = svc.port.to_string();
            let out = Command::new(&other)
                .args(["update", "--port", &port, "--version", &current])
                .env_clear()
                .env("HOME", svc.env.dir.path())
                .env("PATH", svc.env.path())
                .env("INSPAN_RELEASES_URL", &svc.env.url)
                .env("INSPAN_STATE_DIR", svc.env.state())
                .env("INSPAN_CONFIG", svc.env.dir.path().join("none.json"))
                .output()
                .unwrap();
            (out, svc)
        })
        .await
        .unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains("the service runs") && t.contains("but this is"), "{t}");
        assert!(t.contains("systemctl --user restart inspan.service"), "{t}");
        assert_eq!(healthz(svc.port).as_deref(), Some("0.0.1"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_up_to_date_update_leaves_a_service_that_starts_another_binary_alone() {
        let svc = installed(STUB, None).await;
        serve_old(&svc);
        let other = svc.env.dir.path().join("other/inspan");
        std::fs::write(svc.fake().join("exec"), other.display().to_string()).unwrap();
        let (out, svc) = tokio::task::spawn_blocking(move || (up_to_date(&svc, &[]), svc)).await.unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains(&format!("the service runs {}", other.display())), "{t}");
        assert!(t.contains("systemctl --user restart inspan.service"), "{t}");
        assert_eq!(healthz(svc.port).as_deref(), Some("0.0.1"));
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert_eq!(calls.matches("restart").count(), 2, "{calls}");
    }

    struct ChildGuard(std::process::Child);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_up_to_date_update_leaves_the_service_alone_when_another_process_answers_on_port() {
        let svc = installed(STUB, None).await;
        let (_reservation, other_port) = reserve_service_port();
        let (out, svc) = tokio::task::spawn_blocking(move || {
            let _rogue = ChildGuard(
                Command::new("python3")
                    .args(["-c", OLD_SERVER, "--port", &other_port.to_string()])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .unwrap(),
            );
            assert!(wait_for(other_port, "0.0.1"), "the separate listener never served 0.0.1");
            let current = format!("v{}", env!("CARGO_PKG_VERSION"));
            let port = other_port.to_string();
            let out = svc.env.inspan(&["update", "--port", &port, "--version", &current]);
            (out, svc)
        })
        .await
        .unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{t}");
        assert!(t.contains(&format!("127.0.0.1:{other_port}")) && t.contains("not the service"), "{t}");
        assert!(t.contains("systemctl --user restart inspan.service"), "{t}");
        let calls = std::fs::read_to_string(svc.fake().join("calls")).unwrap();
        assert_eq!(calls.matches("restart").count(), 1, "{calls}");
        assert_eq!(healthz(svc.port).as_deref(), Some(env!("CARGO_PKG_VERSION")));
    }

    const OLD_SERVER: &str = r#"
import http.server, sys
port = int(sys.argv[sys.argv.index("--port") + 1])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        b = b"{\"version\": \"0.0.1\"}"
        self.send_response(200)
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)
    def log_message(self, *a):
        pass
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
"#;

    const BAD: &str = "9.9.8";

    #[derive(Default)]
    struct Shelf {
        latest: String,
        files: std::collections::HashMap<(String, String), Vec<u8>>,
        paused: bool,
    }

    #[derive(Clone, Default)]
    struct Releases(std::sync::Arc<std::sync::Mutex<Shelf>>);

    impl Releases {
        fn shelf(&self) -> std::sync::MutexGuard<'_, Shelf> {
            self.0.lock().unwrap()
        }

        fn publish(&self, dir: &Path, version: &str, script: &str) {
            let (name, archive) = fake_archive(dir, version, script, None);
            let sums = format!("{}  {name}\n", hex(&archive));
            let mut shelf = self.shelf();
            shelf.latest = format!("v{version}");
            shelf.files.insert((format!("v{version}"), name), archive);
            shelf.files.insert((format!("v{version}"), "SHA256SUMS".into()), sums.into_bytes());
        }

        fn pause_downloads(&self, paused: bool) {
            self.shelf().paused = paused;
        }

        async fn serve(&self) -> String {
            let (latest, files) = (self.clone(), self.clone());
            let app = Router::new()
                .route(
                    "/releases/latest",
                    get(move || {
                        let to = format!("/releases/tag/{}", latest.shelf().latest);
                        async move { (StatusCode::FOUND, [(header::LOCATION, to)]) }
                    }),
                )
                .route(
                    "/releases/download/{tag}/{file}",
                    get(move |UrlPath(asked): UrlPath<(String, String)>| async move {
                        while files.shelf().paused {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                        files.shelf().files.get(&asked).cloned().ok_or(StatusCode::NOT_FOUND)
                    }),
                );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://127.0.0.1:{}/releases", listener.local_addr().unwrap().port());
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            url
        }
    }

    async fn publishing(version: &str, script: &str) -> (Env, Releases) {
        let dir = tempfile::tempdir().unwrap();
        let releases = Releases::default();
        releases.publish(dir.path(), version, script);
        let url = releases.serve().await;
        let path = dir.path().join("path");
        std::fs::create_dir_all(&path).unwrap();
        for tool in ["tar", "gzip"] {
            std::os::unix::fs::symlink(which(tool), path.join(tool)).unwrap();
        }
        let python = Command::new("python3")
            .args(["-c", "import os, sys; print(os.path.realpath(sys.executable))"])
            .output()
            .unwrap();
        std::os::unix::fs::symlink(text(&python).trim(), path.join("python3")).unwrap();
        let bin = dir.path().join(".local/bin/inspan");
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        inspan::fake::copy_executable(Path::new(env!("CARGO_BIN_EXE_inspan")), &bin);
        (Env { dir, bin, url }, releases)
    }

    const NOT_ATTESTED: &str =
        r#"case "$*" in *--help) exit 0 ;; esac; echo 'no attestations found for the subject' >&2; exit 1"#;
    const TOO_OLD: &str = r#"echo 'unknown command "attestation" for "gh"' >&2; exit 1"#;

    async fn self_updating(version: &str, script: &str) -> (Service, Releases) {
        self_updating_with(Some("exit 0"), version, script).await
    }

    async fn self_updating_with(gh: Option<&str>, version: &str, script: &str) -> (Service, Releases) {
        let (svc, releases) = self_updating_service(gh, version, script).await;
        svc.start_with(true);
        (svc, releases)
    }

    async fn self_updating_service(gh: Option<&str>, version: &str, script: &str) -> (Service, Releases) {
        let (env, releases) = publishing(version, script).await;
        if let Some(attestation) = gh {
            write_gh(&env, attestation);
        }
        let svc = fake_systemd(env, "inspan.service");
        let (home, fake, path) = (svc.env.dir.path().display(), svc.fake(), svc.env.path());
        let fake = fake.display();
        inspan::fake::write_executable(
            &svc.fake().join("service"),
            &format!(
                "#!/bin/sh\nexec /usr/bin/env -i HOME='{home}' PATH='{}' T3CODE_HOME='{home}' INSPAN_T3_BIN='{home}/no-t3' \
                 INSPAN_CONFIG='{home}/config.json' INSPAN_RELEASES_URL='{}' RUST_LOG=info \
                 '{home}/.local/bin/inspan' serve --no-watcher --port {} --state-dir '{home}/state'\n",
                path.display(),
                svc.env.url,
                svc.port
            ),
        );
        inspan::fake::write_executable(
            &path.join("systemd-run"),
            &format!(
                r#"#!/bin/sh
setsid=$(PATH=/usr/bin:/bin command -v setsid)
echo "$*" >> '{fake}/runs'
while [ $# -gt 0 ]; do
  case "$1" in
    --setenv=*) export "${{1#--setenv=}}" ;;
    --) shift; break ;;
  esac
  shift
done
"$setsid" "$@" >> '{fake}/update-log' 2>&1 < /dev/null &
"#
            ),
        );
        (svc, releases)
    }

    impl Service {
        fn start_with(&self, auto_update: bool) {
            self.configure(serde_json::json!({"autoUpdate": auto_update, "cpuBudgetMs": 60000}));
            self.restart();
            self.expect_started();
        }

        fn configure(&self, config: serde_json::Value) {
            std::fs::write(self.env.dir.path().join("config.json"), config.to_string()).unwrap();
        }

        fn runs(&self) -> usize {
            std::fs::read_to_string(self.fake().join("runs")).unwrap_or_default().lines().count()
        }

        fn progress(&self) -> Option<inspan::board_update::UpdateProgress> {
            inspan::board_update::read_progress(&self.env.state())
        }

        fn tried(&self, version: &str) -> bool {
            inspan::auto_update::was_tried(&self.env.state(), &Version::parse(version).unwrap()).unwrap()
        }

        async fn until(&self, what: &str, done: impl Fn(&Service) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !tokio::task::block_in_place(|| done(self)) {
                let log = |f: &str| std::fs::read_to_string(self.fake().join(f)).unwrap_or_default();
                assert!(
                    Instant::now() < deadline,
                    "{what}: {:?}\n{}\n{}",
                    self.progress(),
                    log("update-log"),
                    log("log")
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }

        async fn until_stage(&self, stage: UpdateStage) {
            self.until(&format!("{stage:?}"), |s| s.progress().is_some_and(|p| p.stage == stage)).await;
        }

        async fn until_shown(&self, state: &str) {
            self.until(state, |s| health(s.port).is_some_and(|h| h["update"]["automatic"]["state"] == state)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_release_installs_itself_and_lets_calls_that_started_during_the_download_finish() {
        let (svc, releases) = self_updating(NEW, STUB).await;
        releases.pause_downloads(true);
        svc.until_stage(UpdateStage::Downloading).await;
        let url = format!("http://127.0.0.1:{}/mcp", svc.port);
        let call = tokio::spawn(async move {
            let code = "async () => { const t = Date.now(); while (Date.now() - t < 6000); return 'finished' }";
            let body = serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "execute", "arguments": {"code": code}}
            });
            reqwest::Client::new().post(url).json(&body).send().await.unwrap().text().await.unwrap()
        });
        svc.until("the call runs", |s| health(s.port).is_some_and(|h| h["runs"]["calls"] == 1)).await;
        releases.pause_downloads(false);
        svc.until_stage(UpdateStage::Waiting).await;
        assert!(!call.is_finished(), "the update waits for the call");
        assert_eq!(healthz(svc.port).as_deref(), Some(env!("CARGO_PKG_VERSION")));
        let answer = call.await.unwrap();
        assert!(answer.contains("finished"), "the restart did not end the call: {answer}");
        svc.until_stage(UpdateStage::Done).await;
        assert_eq!(healthz(svc.port).as_deref(), Some(NEW));
        let p = svc.progress().unwrap();
        assert_eq!((p.to.as_deref(), p.automatic), (Some(NEW), true), "{p:?}");
        assert_eq!(svc.runs(), 1);
        let runs = std::fs::read_to_string(svc.fake().join("runs")).unwrap();
        assert!(runs.contains("started by the service (autoUpdate)"), "{runs}");
        let log = std::fs::read_to_string(svc.fake().join("log")).unwrap();
        assert!(log.contains("started an automatic update"), "{log}");
        assert!(svc.tried(NEW));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_release_that_rolls_back_gets_one_automatic_attempt_and_the_next_one_installs() {
        let (svc, releases) = self_updating(BAD, &CRASHES.replace(NEW, BAD)).await;
        svc.until_stage(UpdateStage::Failed).await;
        let p = svc.progress().unwrap();
        assert!(p.error.as_deref().unwrap_or_default().contains("Rolled back to"), "{p:?}");
        svc.until_shown("tried").await;
        svc.restart();
        svc.expect_started();
        svc.until_shown("tried").await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(svc.runs(), 1, "a release that rolled back is not tried again");
        let next = tempfile::tempdir().unwrap();
        releases.publish(next.path(), NEW, STUB);
        svc.restart();
        svc.until("the next release", |s| healthz(s.port).as_deref() == Some(NEW)).await;
        assert_eq!(svc.runs(), 2);
        svc.until_stage(UpdateStage::Done).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_machine_that_cannot_verify_a_release_keeps_the_offer_until_gh_is_signed_in() {
        for (gh, why) in [(None, "gh is missing or not signed in"), (Some(TOO_OLD), "gh has no attestation command")] {
            let (svc, _releases) = self_updating_with(gh, NEW, STUB).await;
            svc.until_shown("unavailable").await;
            let update = tokio::task::block_in_place(|| health(svc.port)).unwrap()["update"].clone();
            assert!(update["automatic"]["reason"].as_str().unwrap().contains(why), "{update}");
            assert_eq!((&update["available"], &update["latest"]), (&true.into(), &NEW.into()), "{update}");
            assert!(!svc.tried(NEW), "no attempt was made");
            assert_eq!(svc.runs(), 0);
            write_gh(&svc.env, "exit 0");
            svc.restart();
            svc.until("installed once gh can verify it", |s| healthz(s.port).as_deref() == Some(NEW)).await;
            assert_eq!(svc.runs(), 1);
        }
    }

    async fn github_app_api(token: &'static str) -> String {
        let minted = move || async move {
            let expires = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(60);
            let body = serde_json::json!({
                "token": token, "expires_at": expires.to_string(), "permissions": {"metadata": "read"},
                "repository_selection": "all"
            });
            (StatusCode::CREATED, axum::Json(body))
        };
        let app = Router::new().route("/app/installations/{id}/access_tokens", axum::routing::post(minted));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        url
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_token_in_the_services_environment_does_not_count_and_does_not_hide_the_github_app() {
        let (svc, _releases) = self_updating_with(None, NEW, STUB).await;
        svc.until_shown("unavailable").await;
        write_gh_with(
            &svc.env,
            r#"[ -n "$GH_TOKEN" ]; exit"#,
            r#"case "$*" in *--help) exit 0 ;; esac; [ "$GH_TOKEN" = ghs_app ]; exit"#,
        );
        let service = svc.fake().join("service");
        let script =
            std::fs::read_to_string(&service).unwrap().replace("RUST_LOG=info", "RUST_LOG=info GH_TOKEN=ghp_env");
        inspan::fake::write_executable(&service, &script);
        svc.restart();
        svc.until("the token does not count", |s| {
            let reason = health(s.port).map(|h| h["update"]["automatic"]["reason"].to_string()).unwrap_or_default();
            reason.contains("does not receive GH_TOKEN")
        })
        .await;
        assert_eq!(svc.runs(), 0);

        let key = svc.env.dir.path().join("app.pem");
        std::fs::write(&key, crate::pr_events::app_author::test_rsa_key()).unwrap();
        svc.configure(serde_json::json!({
            "autoUpdate": true, "cpuBudgetMs": 60000,
            "githubApp": {
                "appId": 12345, "privateKeyPath": key, "installations": {"ottoops": 11},
                "apiUrl": github_app_api("ghs_app").await
            }
        }));
        svc.restart();
        svc.until("installed with the App's token", |s| healthz(s.port).as_deref() == Some(NEW)).await;
        assert_eq!(svc.runs(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_release_without_a_valid_attestation_uses_its_one_automatic_attempt() {
        let (svc, releases) = self_updating_with(Some(NOT_ATTESTED), BAD, STUB).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        svc.until_stage(UpdateStage::Failed).await;
        let p = svc.progress().unwrap();
        assert!(p.error.as_deref().unwrap_or_default().contains("gh attestation verify failed"), "{p:?}");
        svc.until_shown("tried").await;
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert_eq!(healthz(svc.port).as_deref(), Some(env!("CARGO_PKG_VERSION")));
        write_gh(&svc.env, "exit 0");
        let next = tempfile::tempdir().unwrap();
        releases.publish(next.path(), NEW, STUB);
        svc.restart();
        svc.until("the next release", |s| healthz(s.port).as_deref() == Some(NEW)).await;
        assert_eq!(svc.runs(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_automatic_update_that_loses_the_provenance_check_installs_nothing_and_is_not_an_attempt() {
        let only_help = format!(r#"case "$*" in *--help) exit 0 ;; esac; {TOO_OLD}"#);
        for (gh, downloads) in [(None, false), (Some(only_help.as_str()), true)] {
            let (svc, _releases) = self_updating_with(None, NEW, STUB).await;
            let before = std::fs::read(&svc.env.bin).unwrap();
            svc.until_shown("unavailable").await;
            if let Some(attestation) = gh {
                write_gh(&svc.env, attestation);
            }
            board_started(&svc.env, "a1");
            let mut p = recorded(&svc.env);
            (p.to, p.automatic) = (Some(NEW.into()), true);
            inspan::board_update::write_progress(&svc.env.state(), &p).unwrap();
            std::fs::write(inspan::auto_update::tried_path(&svc.env.state()), format!("{{\"tried\":[\"{NEW}\"]}}"))
                .unwrap();
            let args = ["update", "--port", &svc.port.to_string(), "--progress", "a1"];
            let out = tokio::task::block_in_place(|| svc.env.inspan(&args));
            let t = text(&out);
            assert!(out.status.success(), "{t}");
            assert_eq!(t.contains("Checksum OK"), downloads, "{t}");
            let p = recorded(&svc.env);
            assert_eq!(p.stage, UpdateStage::Cancelled, "{p:?}");
            assert!(p.note.as_deref().unwrap_or_default().contains("provenance cannot be checked"), "{p:?}");
            assert!(!svc.tried(NEW), "{t}");
            assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_record_names_the_release_an_update_found_when_a_newer_one_came_out() {
        let (svc, releases) = self_updating(BAD, STUB).await;
        std::fs::write(svc.fake().join("hide-pid"), "").unwrap();
        let next = tempfile::tempdir().unwrap();
        releases.publish(next.path(), NEW, STUB);
        std::fs::write(inspan::auto_update::tried_path(&svc.env.state()), format!("{{\"tried\":[\"{BAD}\"]}}"))
            .unwrap();
        board_started(&svc.env, "a1");
        let mut p = recorded(&svc.env);
        (p.to, p.automatic) = (Some(BAD.into()), true);
        inspan::board_update::write_progress(&svc.env.state(), &p).unwrap();
        let args = ["update", "--port", &svc.port.to_string(), "--progress", "a1"];
        let out = tokio::task::block_in_place(|| svc.env.inspan(&args));
        assert!(!out.status.success(), "{}", text(&out));
        let p = recorded(&svc.env);
        assert_eq!((p.stage, p.to.as_deref()), (UpdateStage::Failed, Some(NEW)), "{p:?}");
        assert!(svc.tried(NEW) && !svc.tried(BAD), "the update tried {NEW}, not the {BAD} the service saw");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_automatic_update_asks_before_it_restarts_a_service_left_on_an_old_binary() {
        let current = env!("CARGO_PKG_VERSION");
        for (answers, stage, serves) in
            [(["wait", "go"], UpdateStage::Done, current), (["wait", "cancel"], UpdateStage::Cancelled, "0.0.1")]
        {
            let (env, _releases) = publishing(current, STUB).await;
            let svc = fake_systemd(env, "inspan.service");
            let normal = std::fs::read(svc.fake().join("service")).unwrap();
            let [first, then] = answers;
            let answering = format!(
                "    asked = 0\n    def do_POST(self):\n        H.asked += 1\n        \
                 b = (b\"{{\\\"answer\\\": \\\"{first}\\\"}}\" if H.asked == 1 else b\"{{\\\"answer\\\": \\\"{then}\\\"}}\")\n        \
                 self.send_response(200)\n        self.send_header(\"Content-Length\", str(len(b)))\n        \
                 self.end_headers()\n        self.wfile.write(b)\n    def log_message"
            );
            let script = OLD_SERVER.replace("    def log_message", &answering);
            inspan::fake::write_executable(
                &svc.fake().join("service"),
                &format!("#!/bin/sh\nexec python3 -c '{script}' --port {}\n", svc.port),
            );
            svc.restart();
            assert!(svc.serves("0.0.1"));
            std::fs::write(svc.fake().join("service"), normal).unwrap();
            board_started(&svc.env, "a1");
            let mut p = recorded(&svc.env);
            (p.from, p.to, p.automatic) = ("0.0.1".into(), Some(current.into()), true);
            inspan::board_update::write_progress(&svc.env.state(), &p).unwrap();
            let args = ["update", "--port", &svc.port.to_string(), "--progress", "a1"];
            let out = tokio::task::block_in_place(|| svc.env.inspan(&args));
            let t = text(&out);
            assert!(out.status.success(), "{t}");
            assert!(t.contains("waiting until none is running"), "{t}");
            assert_eq!(recorded(&svc.env).stage, stage, "{t}");
            assert_eq!(healthz(svc.port).as_deref(), Some(serves), "{t}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn going_back_by_hand_keeps_the_release_left_behind_from_installing_itself_again() {
        let (env, _releases) = publishing("0.0.1", &reports("0.0.1")).await;
        let args = ["update", "--no-restart", "--port", "9", "--version", "v0.0.1"];
        let out = tokio::task::block_in_place(|| env.inspan(&args));
        assert!(out.status.success(), "{}", text(&out));
        assert!(inspan::auto_update::was_tried(&env.state(), &Version::current()).unwrap());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn turning_the_setting_off_during_the_download_installs_nothing() {
        let (svc, releases) = self_updating(NEW, STUB).await;
        let before = std::fs::read(&svc.env.bin).unwrap();
        releases.pause_downloads(true);
        svc.until_stage(UpdateStage::Downloading).await;
        svc.configure(serde_json::json!({"autoUpdate": false}));
        let path = svc.env.dir.path().join("config.json");
        let reload = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{}/reload", svc.port))
            .json(&serde_json::json!({"path": path}))
            .send();
        assert!(reload.await.unwrap().status().is_success());
        releases.pause_downloads(false);
        svc.until_stage(UpdateStage::Cancelled).await;
        assert!(std::fs::read(&svc.env.bin).unwrap() == before);
        assert_eq!(healthz(svc.port).as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert!(!svc.tried(NEW), "a cancelled update is tried again once the setting is back on");
    }
}

async fn up_to_date_update(prepare: fn(&Path)) -> Output {
    let env = setup(NEW, false).await;
    let current = format!("v{}", env!("CARGO_PKG_VERSION"));
    tokio::task::spawn_blocking(move || {
        prepare(env.dir.path());
        env.inspan(&["update", "--no-restart", "--port", "9", "--version", &current])
    })
    .await
    .unwrap()
}

fn assert_take_over_hint_follows_up_to_date(out: &Output) {
    let t = text(out);
    assert!(out.status.success(), "{t}");
    let up = t.find("is up to date").unwrap_or_else(|| panic!("no up-to-date line: {t}"));
    let hint = t.find("inspan skills install --take-over").unwrap_or_else(|| panic!("no take-over hint: {t}"));
    assert!(up < hint, "the hint follows the up-to-date line: {t}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_up_to_date_update_offers_to_take_over_npx_skills() {
    let out = up_to_date_update(|home| {
        npx_install(home, false);
    })
    .await;
    assert_take_over_hint_follows_up_to_date(&out);
    assert!(text(&out).contains("came from npx skills"), "{}", text(&out));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_up_to_date_update_offers_to_take_over_hand_copied_skills() {
    let out = up_to_date_update(|home| copy_tree(&repo_skills(), &skills_dir(home))).await;
    assert_take_over_hint_follows_up_to_date(&out);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_up_to_date_update_without_skills_offers_no_take_over() {
    let out = up_to_date_update(|_| {}).await;
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("is up to date") && !t.contains("--take-over"), "{t}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_up_to_date_update_survives_an_unreadable_skill_lock() {
    let out = up_to_date_update(|home| {
        std::fs::create_dir_all(home.join(".agents")).unwrap();
        std::fs::write(home.join(".agents").join(".skill-lock.json"), "{").unwrap();
    })
    .await;
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("is up to date") && t.contains(".skill-lock.json is not valid JSON"), "{t}");
}

const OLDER: &str = "0.6.0";

async fn serve_older_latest() -> String {
    let app = Router::new().route(
        "/releases/latest",
        get(|| async { (StatusCode::FOUND, [(header::LOCATION, format!("/releases/tag/v{OLDER}"))]).into_response() }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}/releases", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

fn assert_installed_is_newer() {
    assert!(Version::parse(OLDER).unwrap() < Version::current(), "OLDER must stay below the crate version");
}

#[tokio::test(flavor = "multi_thread")]
async fn check_never_names_an_older_release_as_latest() {
    assert_installed_is_newer();
    let mut env = setup(NEW, false).await;
    env.url = serve_older_latest().await;
    let out = tokio::task::spawn_blocking(move || env.inspan(&["update", "--check"])).await.unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(!t.contains(&format!("latest release: {OLDER}")), "{t}");
    assert!(t.contains(&format!("{} is up to date", env!("CARGO_PKG_VERSION"))), "{t}");
}

#[tokio::test(flavor = "multi_thread")]
async fn status_never_reports_an_older_release_as_latest() {
    assert_installed_is_newer();
    let url = serve_older_latest().await;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let left_by_older_install = format!(r#"{{"latest":"{OLDER}","checkedAt":"{}"}}"#, jiff::Timestamp::now());
    std::fs::write(state.join("update-check.json"), left_by_older_install).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
    let home = dir.path().to_path_buf();
    let base = move |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_inspan"));
        c.args(args)
            .env_clear()
            .env("HOME", &home)
            .env("T3CODE_HOME", &home)
            .env("INSPAN_T3_BIN", home.join("no-t3"))
            .env("INSPAN_TAILSCALE_BIN", home.join("no-tailscale"))
            .env("INSPAN_CONFIG", home.join("none.json"))
            .env("INSPAN_RELEASES_URL", &url)
            .env("INSPAN_STATE_DIR", &state)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        c
    };
    let (shown, cached) = tokio::task::spawn_blocking(move || {
        let state = dir.path().join("state");
        let mut svc = base(&["serve", "--no-watcher", "--port", &port, "--state-dir"]).arg(&state).spawn().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut shown = Vec::new();
        loop {
            let out = base(&["status", "--port", &port]).output().unwrap();
            if out.status.success() {
                let s: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
                let update = s["update"].clone();
                shown.push(update.clone());
                if !update.is_null() {
                    break;
                }
            }
            if std::time::Instant::now() > deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let _ = svc.kill();
        let _ = svc.wait();
        (shown, std::fs::read_to_string(state.join("update-check.json")).unwrap_or_default())
    })
    .await
    .unwrap();
    let current = env!("CARGO_PKG_VERSION");
    assert!(shown.last().is_some_and(|u| !u.is_null()), "the service never ran its check: {shown:?}");
    for u in shown.iter().filter(|u| !u.is_null()) {
        assert_eq!(u["latest"], current, "{shown:?}");
        assert_eq!(u["available"], false, "{shown:?}");
    }
    assert!(cached.contains(&format!(r#""checkedBy":"{current}""#)), "{cached}");
}
