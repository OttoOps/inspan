use inspan::board::BOARD;
use inspan::config::Config;
use inspan::config_edit::Document;
use inspan::fake::{project, pull_request};
use inspan::store::Pending;
use serde_json::{Value, json};

use crate::board::{Srv, install_skills, join_board, pairing_config, setup_done, snapshot, start, tailscale_config};
use crate::common::*;
use crate::flow::{capped, issue, labels};

const REPO: &str = "acme/widgets";
const TOOLS: &str = "acme/tools";
const FLOW: &str = "flow";

async fn closed_ask(h: &H, question: &str) {
    let a = h.app.wf.ask(question).await.unwrap();
    let thread = a["thread"].as_str().unwrap().to_string();
    h.fake.update(&thread, json!({"status": "completed"}));
    h.fake.set_items(&thread, vec![json!({"type": "assistant_message", "position": 1, "text": "all quiet"})]);
    h.app.wf.check_asks(None).await.unwrap();
}

async fn state_and_health(s: &Srv) -> (Value, Value) {
    let st = s.get("/api/state").await;
    let health = s.get("/healthz").await;
    (st, health)
}

fn skills_home(h: &H) -> std::path::PathBuf {
    h.dir.path().join("home")
}

fn node<'a>(f: &'a Value, id: &str) -> &'a Value {
    f["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap_or_else(|| panic!("no {id}: {f}"))
}

async fn ticket(h: &H, thread: &str, label: &str) {
    h.fake.put(inspan::fake::thread(thread, "running", T0));
    join_board(h, thread, label).await;
}

fn pending(h: &H, label: &str, project: Option<&str>, issue: Option<&str>) -> Pending {
    Pending {
        parent: BOARD.into(),
        label: label.into(),
        role: "ticket".into(),
        params: h.app.wf.config().link_params("overseer", "ticket").unwrap(),
        at: T0.into(),
        reported: false,
        thread: None,
        link: None,
        project: project.map(Into::into),
        identity: inspan::store::Identity { issue: issue.map(Into::into), ..Default::default() },
        brief: None,
        nudged: None,
        unlinked: false,
        launch: Default::default(),
        launch_id: None,
        profile: None,
    }
}

fn settings_file(s: &Srv) -> std::path::PathBuf {
    s.h.dir.path().join("inspan-config.json")
}

async fn save_settings(s: &Srv, file: Value) -> (u16, Value) {
    let revision = s.get("/api/settings").await["revision"].clone();
    let r = s
        .http
        .put(format!("{}/api/settings", s.base))
        .header("X-Inspan-CSRF", s.csrf())
        .json(&json!({"revision": revision, "file": file}))
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn remote_get(s: &Srv, route: &str, host: &str, extra: &[(&str, &str)]) -> u16 {
    let mut req = s.http.get(format!("{}{route}", s.base)).header("Host", host).header("X-Forwarded-Proto", "https");
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    req.send().await.unwrap().status().as_u16()
}

#[tokio::test]
async fn settle_done_reaches_a_closed_ask_behind_eight_open_ones() {
    let s = start(H::new()).await;
    closed_ask(&s.h, "Old?").await;
    for n in 0..8 {
        s.h.app.wf.ask(&format!("Open {n}?")).await.unwrap();
    }
    let st = snapshot(&s.h);
    let asks = st["asks"].as_array().unwrap();
    assert_eq!(asks.len(), 8);
    assert!(asks.iter().all(|a| a["status"] == "running"), "{st}");
    assert_eq!(st["counts"]["closedAsks"], 1);
    let r = s.post("/api/settle-done", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"tickets": 0, "asks": 1}));
    let st = snapshot(&s.h);
    assert_eq!(st["counts"]["closedAsks"], 0);
    assert_eq!(st["settled"]["asks"][0]["question"], "Old?");
}

#[tokio::test]
async fn an_ask_thread_in_a_background_wait_is_running_not_waiting_for_input() {
    let h = H::new();
    let a = h.app.wf.ask("What is running?").await.unwrap();
    let thread = a["thread"].as_str().unwrap().to_string();
    h.fake.update(
        &thread,
        json!({"status": "waiting", "pendingRequestCount": 0, "pendingBackgroundTasks": [{"id": "b1"}]}),
    );
    h.app.wf.check_asks(None).await.unwrap();
    assert_eq!(h.app.store.ask_get(1).unwrap().unwrap().1["status"], "running");
    h.fake.update(&thread, json!({"pendingRequestCount": 1}));
    h.app.wf.check_asks(None).await.unwrap();
    assert_eq!(h.app.store.ask_get(1).unwrap().unwrap().1["status"], "waiting");
}

#[tokio::test]
async fn the_state_carries_the_undo_secs_setting() {
    let config = Config::from_value(json!({"board": {"undoSecs": 7}})).unwrap();
    let s = start(H::build(Vec::new(), config)).await;
    assert_eq!(s.get("/api/state").await["service"]["undoSecs"], 7);
}

#[tokio::test]
async fn a_running_workers_open_pr_stays_tracked_beside_its_merged_side_pr() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let join =
        json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker", "issue": "acme/widgets#41", "part": "1/1"});
    s.h.wf(WORKER, "join", join).await;
    let head = "1111111111111111111111111111111111111111";
    let mut pr = inspan::fake::github_pr(head, "BLOCKED", false);
    pr["body"] = json!("## Summary\n\nFix the board.\n\nRefs #41\n");
    s.h.github.set_pr("acme/widgets", 462, pr);
    let opened = json!({"event": "opened", "repo": "acme/widgets", "pr": 462, "head": head,
        "publishing": "Publishing: no format set by the repo; passes: none configured", "checks": "pending"});
    s.h.wf(WORKER, "pr", opened).await;
    s.h.fake.update(WORKER, json!({"status": "running"}));
    s.h.fake
        .set_prs(WORKER, vec![pull_request("acme/widgets", 462, "open"), pull_request("acme/widgets", 464, "merged")]);
    s.h.tick(1).await;

    let st = s.get("/api/state").await;
    let t = st["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#41").unwrap();
    let w = &t["workers"][0];
    assert_eq!(
        (&w["pr"]["number"], &w["pr"]["state"], &w["done"]),
        (&json!(462), &json!("open"), &json!(false)),
        "{w}"
    );
    assert_eq!(w["otherPrs"][0]["number"], 464, "{w}");
    assert_eq!(w["prTracked"], true, "{w}");
    assert_eq!(t["progress"], json!({"step": 1, "of": 1, "merged": 0}), "{t}");

    s.h.fake.set_prs(
        WORKER,
        vec![pull_request("acme/widgets", 462, "merged"), pull_request("acme/widgets", 464, "merged")],
    );
    s.h.tick(2).await;
    let st = s.get("/api/state").await;
    let t = st["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#41").unwrap();
    assert_eq!((&t["workers"][0]["pr"]["number"], &t["workers"][0]["prTracked"]), (&json!(462), &json!(true)), "{t}");
    assert_eq!(t["progress"]["merged"], 1, "{t}");
}

#[test]
fn the_board_layout_is_dispatch_or_workspace_and_defaults_to_dispatch() {
    assert!(Config::from_value(json!({"board": {"layout": "grid"}})).is_err());
    let workspace = Config::from_value(json!({"board": {"layout": "workspace"}})).unwrap();
    assert_eq!(workspace.board.layout, inspan::config::BoardLayout::Workspace);
    assert_eq!(Config::default().board.layout, inspan::config::BoardLayout::Dispatch);
}

#[tokio::test]
async fn state_and_healthz_offer_a_newer_release() {
    let s = start(H::new()).await;
    let st = s.get("/api/state").await;
    assert!(st["service"]["update"].is_null(), "no release is known before a check: {st}");
    s.h.app.wf.set_release(inspan::release::Version::parse("9.9.9").unwrap());
    let st = s.get("/api/state").await;
    let u = &st["service"]["update"];
    assert_eq!((u["latest"].as_str(), u["available"].as_bool()), (Some("9.9.9"), Some(true)), "{st}");
    assert!(u["notes"].as_str().unwrap().ends_with("/releases/tag/v9.9.9"), "{u}");
    assert_eq!(s.get("/healthz").await["update"]["latest"], "9.9.9");
}

#[tokio::test]
async fn stale_skills_and_a_missing_rule_show_in_healthz_and_state() {
    let s = start(H::new()).await;
    let home = skills_home(&s.h);
    install_skills(&home, "0.0.1");
    let procedure = home.join(".agents/skills/inspan-worker/procedure.md");
    let mut old = std::fs::read(&procedure).unwrap();
    old.extend_from_slice(b"\nA line an older release had.\n");
    std::fs::write(&procedure, &old).unwrap();
    let manifest = inspan::skills::Paths::under(&home, None).manifest;
    let mut m: Value = serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    m["files"]["inspan-worker/procedure.md"] = json!(inspan::skills::hash(&old));
    std::fs::write(&manifest, m.to_string()).unwrap();
    setup_done(&home);
    s.h.app.wf.refresh_skills();
    let (st, health) = state_and_health(&s).await;
    let k = &health["skills"];
    assert_eq!(k, &st["service"]["skills"], "/healthz and /api/state report one view");
    assert_eq!(
        (k["release"].as_str(), k["installed"].as_str()),
        (Some(env!("CARGO_PKG_VERSION")), Some("0.0.1")),
        "{k}"
    );
    assert_eq!((k["present"].as_bool(), k["current"].as_bool()), (Some(true), Some(false)), "{k}");
    assert_eq!(k["fixes"], json!(["inspan skills update"]), "{k}");
    let missing: Vec<(&str, &str)> = k["missingSteps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["fix"].as_str().unwrap()))
        .collect();
    assert_eq!(missing, [("rule:filed-issues", "inspan skills update")], "{k}");
}

#[tokio::test]
async fn skills_from_an_older_release_with_the_same_content_raise_no_prompt() {
    let s = start(H::new()).await;
    let home = skills_home(&s.h);
    install_skills(&home, "0.0.1");
    setup_done(&home);
    inspan::steps::apply(&inspan::steps::Env::under(&home, None), &inspan::skills::Bundle::embedded()).unwrap();
    s.h.app.wf.refresh_skills();
    let (st, health) = state_and_health(&s).await;
    let k = &health["skills"];
    assert_eq!(k, &st["service"]["skills"]);
    assert_eq!(k["installed"], "0.0.1", "{k}");
    assert_eq!(
        (k["current"].as_bool(), k["serviceStale"].as_bool(), &k["fix"], &k["fixes"]),
        (Some(true), Some(false), &Value::Null, &json!([])),
        "{k}"
    );
}

#[tokio::test]
async fn skills_newer_than_the_service_report_the_restart_as_the_fix() {
    let restart = inspan::platform::SERVICE.restart;
    let s = start(H::new()).await;
    let home = skills_home(&s.h);
    install_skills(&home, "99.0.0");
    setup_done(&home);
    s.h.app.wf.refresh_skills();
    let (st, health) = state_and_health(&s).await;
    let k = &health["skills"];
    assert_eq!(k, &st["service"]["skills"]);
    assert_eq!((k["installed"].as_str(), k["serviceStale"].as_bool()), (Some("99.0.0"), Some(true)), "{k}");
    assert_eq!(
        (k["current"].as_bool(), &k["fix"], &k["fixes"]),
        (Some(false), &json!(restart), &json!([restart])),
        "{k}"
    );
}

#[tokio::test]
async fn the_rule_alone_missing_is_a_setup_step_and_clears_after_update() {
    let s = start(H::new()).await;
    let home = skills_home(&s.h);
    install_skills(&home, env!("CARGO_PKG_VERSION"));
    setup_done(&home);
    let k = result(&s.h.exec("async () => wf.status()").await)["skills"].clone();
    assert_eq!((k["fix"].is_null(), k["current"].as_bool()), (true, Some(false)), "{k}");
    assert_eq!(k["fixes"], json!(["inspan skills update"]), "{k}");
    let (st, health) = state_and_health(&s).await;
    assert_eq!(health["skills"], k);
    assert_eq!(st["service"]["skills"], k);
    inspan::steps::apply(&inspan::steps::Env::under(&home, None), &inspan::skills::Bundle::embedded()).unwrap();
    let (_, health) = state_and_health(&s).await;
    assert_eq!(health["skills"]["current"], false, "a read between watcher passes is served from the cache");
    let mut events = s.h.app.wf.subscribe();
    let fresh = result(&s.h.exec("async () => (await wf.status()).skills").await);
    assert_eq!((fresh["current"].as_bool(), &fresh["fixes"]), (Some(true), &json!([])), "{fresh}");
    assert!(events.try_recv().is_ok(), "a changed report pushes a board update");
    let (st, health) = state_and_health(&s).await;
    assert_eq!(health["skills"], fresh);
    assert_eq!(st["service"]["skills"], fresh);
}

#[tokio::test]
async fn an_npx_skills_install_reports_skew_with_the_take_over_fix() {
    let s = start(H::new()).await;
    let home = skills_home(&s.h);
    install_skills(&home, env!("CARGO_PKG_VERSION"));
    std::fs::remove_file(inspan::skills::Paths::under(&home, None).manifest).unwrap();
    let lock = json!({"version": 3, "skills": {"inspan-worker": {"source": "OttoOps/inspan", "commit": "8e179c3"}}});
    std::fs::write(home.join(".agents").join(".skill-lock.json"), lock.to_string()).unwrap();
    s.h.app.wf.refresh_skills();
    let (st, health) = state_and_health(&s).await;
    let k = &health["skills"];
    assert_eq!(k, &st["service"]["skills"]);
    assert_eq!(k["foreign"]["tool"], "npx skills", "{k}");
    assert_eq!(k["installed"], Value::Null, "{k}");
    assert_eq!(k["fixes"][0], "inspan skills install --take-over", "{k}");
}

#[tokio::test]
async fn a_machine_without_the_skills_reports_them_absent_with_the_install_fix() {
    let s = start(H::new()).await;
    let (st, health) = state_and_health(&s).await;
    let k = &health["skills"];
    assert_eq!(k, &st["service"]["skills"]);
    assert_eq!((k["present"].as_bool(), k["current"].as_bool()), (Some(false), Some(false)), "{k}");
    assert_eq!(k["fixes"][0], "inspan skills install", "{k}");
}

#[tokio::test]
async fn a_new_slot_or_a_broken_config_names_the_setup_skill() {
    let s = start(H::new()).await;
    let home = skills_home(&s.h);
    install_skills(&home, env!("CARGO_PKG_VERSION"));
    setup_done(&home);
    let env = inspan::steps::Env::under(&home, None);
    inspan::steps::apply(&env, &inspan::skills::Bundle::embedded()).unwrap();
    let mut cfg: Value = serde_json::from_str(&std::fs::read_to_string(&env.config).unwrap()).unwrap();
    cfg["steps"].as_array_mut().unwrap().retain(|id| id != "slot:models");
    std::fs::write(&env.config, cfg.to_string()).unwrap();
    let k = result(&s.h.exec("async () => (await wf.status()).skills").await);
    assert_eq!(
        (k["current"].as_bool(), &k["fixes"]),
        (Some(true), &json!(["run inspan-setup: new slot models"])),
        "{k}"
    );
    assert_eq!(s.get("/api/state").await["service"]["skills"], k);
    std::fs::write(&env.config, "{not json").unwrap();
    let k = result(&s.h.exec("async () => (await wf.status()).skills").await);
    assert_eq!(k["configState"], "problem", "{k}");
    let fix = k["fixes"][0].as_str().unwrap();
    assert!(fix.starts_with("fix ") && fix.ends_with("workflow.json, then run inspan-setup"), "{k}");
    assert_eq!(s.get("/api/state").await["service"]["skills"], k);
}

#[tokio::test]
async fn the_manifest_and_icons_are_self_contained_and_sit_behind_the_remote_guards() {
    use inspan::clock::Clock;
    use inspan::config::RemoteOrigin;
    use inspan::pairing;

    let assets = ["/manifest.webmanifest", "/icon.svg", "/icon-192.png", "/icon-512.png", "/pcm-worklet.js"];
    let off = start(H::new()).await;

    let mf = off.http.get(format!("{}/manifest.webmanifest", off.base)).send().await.unwrap();
    assert_eq!(mf.status(), 200);
    assert!(mf.headers()["content-type"].to_str().unwrap().starts_with("application/manifest+json"));
    assert_eq!(mf.headers()["cache-control"], "no-store");
    assert_eq!(mf.headers()["x-content-type-options"], "nosniff");
    assert_eq!(mf.headers()["content-security-policy"], "default-src 'none'; frame-ancestors 'none'");
    let mf_json: Value = mf.json().await.unwrap();
    assert_eq!(mf_json["name"], "Inspan");
    assert_eq!(mf_json["start_url"], "/");
    assert_eq!(mf_json["display"], "standalone");
    let icon_srcs: Vec<&str> =
        mf_json["icons"].as_array().unwrap().iter().map(|i| i["src"].as_str().unwrap()).collect();
    assert_eq!(icon_srcs, vec!["/icon.svg", "/icon-192.png", "/icon-512.png"]);

    let svg = off.http.get(format!("{}/icon.svg", off.base)).send().await.unwrap();
    assert_eq!(svg.status(), 200);
    assert!(svg.headers()["content-type"].to_str().unwrap().starts_with("image/svg+xml"));
    assert_eq!(svg.headers()["content-security-policy"], "default-src 'none'; frame-ancestors 'none'");
    let svg_body = svg.text().await.unwrap();
    let svg_no_ns = svg_body.replace(r#"xmlns="http://www.w3.org/2000/svg""#, "");
    assert!(
        svg_body.starts_with("<svg ")
            && !svg_no_ns.contains("http://")
            && !svg_no_ns.contains("https://")
            && !svg_body.to_lowercase().contains("<script")
    );

    for png_route in ["/icon-192.png", "/icon-512.png"] {
        let r = off.http.get(format!("{}{png_route}", off.base)).send().await.unwrap();
        assert_eq!(r.status(), 200, "{png_route}");
        assert_eq!(r.headers()["content-type"], "image/png");
        let bytes = r.bytes().await.unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{png_route} must be a valid PNG");
    }

    for route in assets {
        assert_eq!(remote_get(&off, route, "board.acme.example:47732", &[]).await, 403, "remote off GET {route}");
    }

    let sp = start(H::build(Vec::new(), pairing_config())).await;
    let origin = RemoteOrigin::parse("https://board.acme.example:47732").unwrap();
    let minted = pairing::mint_pairing_token(&sp.h.app.store, &origin, Some("Phone"), sp.h.clock.now()).unwrap();
    let (raw_session, _) =
        pairing::redeem_pairing_token(&sp.h.app.store, &minted.token, None, sp.h.clock.now()).unwrap().unwrap();
    let cookie = format!("{}={raw_session}", pairing::SESSION_COOKIE);
    for route in assets {
        let host = "board.acme.example:47732";
        assert_eq!(remote_get(&sp, route, host, &[]).await, 401, "pairing unauth GET {route}");
        assert_eq!(remote_get(&sp, route, host, &[("Cookie", &cookie)]).await, 200, "pairing auth GET {route}");
    }

    let ht = H::build(Vec::new(), tailscale_config(None, false));
    ht.tailscale.set_host_login("alice@acme.example");
    let st = start(ht).await;
    for route in assets {
        let host = "box.acme.ts.net:47732";
        assert_eq!(remote_get(&st, route, host, &[]).await, 401, "tailscale missing GET {route}");
        let bob = [("Tailscale-User-Login", "bob@acme.example")];
        assert_eq!(remote_get(&st, route, host, &bob).await, 403, "tailscale denied GET {route}");
        let alice = [("Tailscale-User-Login", "alice@acme.example")];
        assert_eq!(remote_get(&st, route, host, &alice).await, 200, "tailscale allowed GET {route}");
    }
}

#[tokio::test]
async fn the_pcm_worklet_is_served_same_origin_and_self_contained() {
    let s = start(H::new()).await;
    let r = s.http.get(format!("{}/pcm-worklet.js", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/javascript"));
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert_eq!(r.headers()["cache-control"], "no-store");
    let js = r.text().await.unwrap();
    assert!(js.contains(r#"registerProcessor("t3-pcm", PcmProcessor)"#), "{js}");
    assert!(
        js.contains("const OUT_RATE = 16000;") && js.contains("const CHUNK = 8000;") && js.contains("const TAPS = 63;")
    );
    assert!(
        !js.contains("import ") && !js.contains("fetch(") && !js.contains("http"),
        "the worklet must stay self-contained"
    );
}

#[tokio::test]
async fn the_state_counts_every_open_ticket_and_pending_launch_against_the_cap() {
    let h = capped(3, 2, "ask");
    ticket(&h, "mcp:t8", "gadgets#8").await;
    ticket(&h, "mcp:t9", "other#9").await;
    h.app.store.pending_put(&pending(&h, "tools#9", None, None)).unwrap();
    let s = start(h).await;
    let st = s.get("/api/state").await;
    assert_eq!(
        (&st["openTickets"], &st["flowMaxTickets"], &st["maxTicketsTotal"]),
        (&json!(3), &json!(2), &json!(3)),
        "{st}"
    );
}

#[tokio::test]
async fn zero_config_flow_stays_off_while_the_graph_discovers_github_projects() {
    let h = H::new();
    let mut tools_proj = project("p-tools", "/src/tools");
    tools_proj["repositoryIdentity"] = json!({
        "canonicalKey": "github.com/acme/tools", "owner": "acme", "name": "tools",
        "locator": {"source": "git-remote", "remoteName": "origin", "remoteUrl": "https://github.com/acme/tools.git"}
    });
    let mut archived = project("p-old", "/src/old");
    archived["archivedAt"] = json!("2026-10-01T00:00:00Z");
    let gitlab = project("p-gl", "/src/gl");
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), tools_proj, archived, gitlab]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/old", "git@github.com:acme/old.git");
    h.remotes.set("/src/gl", "https://gitlab.example.com/team/app.git");
    for n in 1..=4 {
        issue(&h, REPO, n, &[], n as u32);
    }
    issue(&h, TOOLS, 10, &[], 5);
    issue(&h, TOOLS, 11, &[], 6);
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    let lean = result(&h.exec("async () => wf.flow()").await);
    assert_eq!((&lean["enabled"], &lean["launch"], &lean["queue"]), (&json!(false), &Value::Null, &json!([])));
    let pick = result(&h.exec("async () => wf.flow.next()").await);
    assert_eq!((&pick["launch"], &pick["picked"]), (&Value::Null, &json!([])));
    assert!(h.github.calls().is_empty(), "off flow makes no GitHub reads: {:?}", h.github.calls());
    assert!(h.fake.launched().is_empty());

    let s = start(h).await;
    let st = s.get("/api/state").await;
    assert_eq!(st["flow"], false);
    assert_eq!(st["flowMaxTickets"], Value::Null);
    let view = s.get("/api/flow").await;
    assert_eq!((&view["enabled"], &view["launch"], &view["queue"]), (&json!(false), &Value::Null, &json!([])));
    assert_eq!(
        view["graph"]["edges"],
        json!([{"from": "acme/widgets#2", "to": "acme/widgets#1", "kind": "blockedBy", "source": "github"}])
    );
    assert_eq!(
        view["graph"]["nodes"].as_array().unwrap().len(),
        6,
        "archived and GitLab projects are left out: {view}"
    );
    for (id, lane) in [
        ("acme/widgets#3", "acme/widgets: Independent"),
        ("acme/widgets#4", "acme/widgets: Independent"),
        ("acme/tools#10", "acme/tools: Independent"),
        ("acme/tools#11", "acme/tools: Independent"),
    ] {
        assert_eq!(
            (node(&view, id)["track"].as_str(), node(&view, id)["trackBy"].as_str()),
            (Some(lane), Some("independent")),
            "{view}"
        );
    }
    assert!(s.h.fake.launched().is_empty());
}

#[tokio::test]
async fn the_flow_view_names_cycles_unresolved_refs_and_unlinked_blocked_labels() {
    let h = capped(8, 4, "ask");
    for n in 1..=8 {
        let extra: &[&str] = if n == 5 { &[FLOW, "blocked"] } else { &[FLOW] };
        issue(&h, REPO, n, extra, n as u32);
    }
    h.github.set_body(REPO, 1, "Depends on #2\n");
    h.github.set_body(REPO, 2, "Depends on #1\n");
    h.github.set_body(REPO, 3, "Depends on #3\n");
    h.github.set_body(REPO, 4, "Depends on Phase 9\n");
    h.github.set_blockers(REPO, 6, &[(REPO, 7)]);
    h.github.set_body(REPO, 8, "Depends on #7\n");
    let s = start(h).await;
    let view = s.get("/api/flow").await;
    assert_eq!(labels(&view["queue"]), ["widgets#7"], "{view}");
    assert_eq!(
        labels(&view["blocked"]),
        ["widgets#1", "widgets#2", "widgets#3", "widgets#4", "widgets#5", "widgets#6", "widgets#8"]
    );
    let warns = view["graph"]["warnings"].as_array().unwrap();
    assert_eq!(warns.len(), 4, "2 cycles + 1 unresolved + 1 blockedLabel: {warns:?}");
    assert!(warns.iter().any(
        |w| w["kind"] == "cycle" && w["message"].as_str().unwrap().contains("widgets#1 -> widgets#2 -> widgets#1")
    ));
    assert!(
        warns
            .iter()
            .any(|w| w["kind"] == "cycle" && w["message"].as_str().unwrap().contains("widgets#3 depends on itself"))
    );
    assert!(warns.iter().any(|w| w["kind"] == "unresolved" && w["raw"] == "Phase 9"));
    assert!(warns.iter().any(|w| w["kind"] == "blockedLabel" && w["nodes"] == json!(["acme/widgets#5"])));
    let sources: Vec<&Value> = view["graph"]["edges"].as_array().unwrap().iter().map(|e| &e["source"]).collect();
    assert!(sources.contains(&&json!("github")) && sources.contains(&&json!("body")), "{view}");
}

#[tokio::test]
async fn a_pending_launch_carries_its_repo_and_project_into_state_and_the_flow_graph() {
    let h = capped(8, 4, "ask");
    issue(&h, REPO, 1, &[FLOW, "track: board"], 1);
    issue(&h, REPO, 2, &[FLOW, "track: board"], 2);
    h.github.set_blockers(REPO, 2, &[(REPO, 1)]);
    h.app.store.pending_put(&pending(&h, "widgets#2", Some("p-widgets"), Some("acme/widgets#2"))).unwrap();
    h.app.wf.board_tick().await.unwrap();
    let s = start(h).await;
    let st = s.get("/api/state").await;
    let t = &st["tree"][0];
    assert_eq!(
        (&t["label"], &t["thread"], &t["status"]),
        (&json!("widgets#2"), &Value::Null, &json!("launching")),
        "{st}"
    );
    assert_eq!((&t["repo"], &t["project"]["id"]), (&json!("acme/widgets"), &json!("p-widgets")), "{st}");
    let view = s.get("/api/flow").await;
    assert_eq!(
        node(&view, "acme/widgets#2")["ticket"],
        json!({"thread": null, "link": null, "status": "launching"}),
        "{view}"
    );
}

#[tokio::test]
async fn a_flow_settings_save_reloads_live_and_prunes_cleared_keys() {
    let s = start(H::new()).await;
    let want = json!({
        "flow": {
            "maxTickets": 3,
            "launch": "auto",
            "serializeFileConflicts": true,
            "repos": ["acme/widgets", "acme/tools"],
            "includeRepos": ["acme/extra"],
            "excludeRepos": ["acme/archive"],
            "optIn": {"label": "flow", "milestone": "v1.0"},
        }
    });
    let (status, reply) = save_settings(&s, want.clone()).await;
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["restart"], json!([]), "flow settings reload with no restart");
    assert_eq!(Document::read(&settings_file(&s)).unwrap().value().unwrap(), want);
    let live = s.h.app.config().flow.clone().expect("flow config reloaded live");
    assert_eq!(live.max_tickets, Some(3));
    assert_eq!(live.launch.as_str(), "auto");
    assert!(live.serialize_file_conflicts);
    assert_eq!(live.repos, Some(vec!["acme/widgets".into(), "acme/tools".into()]));
    assert_eq!(live.include_repos, vec!["acme/extra"]);
    assert_eq!(live.exclude_repos, vec!["acme/archive"]);
    let opt = live.opt_in.expect("optIn loaded");
    assert_eq!((opt.label.as_deref(), opt.milestone.as_deref()), (Some("flow"), Some("v1.0")));

    assert_eq!(save_settings(&s, json!({"flow": {"maxTickets": 2}})).await.0, 200);
    let live = s.h.app.config().flow.clone().unwrap();
    assert_eq!(live.repos, None);
    assert!(live.opt_in.is_none());
    assert_eq!(save_settings(&s, json!({})).await.0, 200);
    assert!(s.h.app.config().flow.is_none());
}

#[tokio::test]
async fn a_flow_settings_save_names_the_field_it_refuses() {
    let s = start(H::new()).await;
    for (file, says) in [
        (json!({"flow": {"launch": "ask"}}), "maxTickets must be at least 1"),
        (json!({"flow": {"repos": ["not-a-repo"]}}), "owner/name"),
    ] {
        let (status, body) = save_settings(&s, file.clone()).await;
        assert_eq!(status, 422, "{file}: {body}");
        assert!(body["errors"][0]["field"].as_str().unwrap().starts_with("flow."), "{file}: {body}");
        assert!(body["errors"][0]["message"].as_str().unwrap().contains(says), "{file}: {body}");
        assert!(!settings_file(&s).exists(), "{file}");
    }
}

#[tokio::test]
async fn settings_open_an_unsafe_integer_and_lists_where_objects_belong() {
    let s = start(H::new()).await;
    let file = settings_file(&s);
    std::fs::write(&file, r#"{"maxTimeoutMs": 9007199254740993}"#).unwrap();
    assert_eq!(s.get("/api/settings").await["errors"], json!([]), "the file is valid");
    for before in
        [json!({"link": [45, 3, 200]}), json!({"board": {"remote": ["pairing", "https://board.acme.example"]}})]
    {
        std::fs::write(&file, before.to_string()).unwrap();
        assert_eq!(s.get("/api/settings").await["errors"], json!([]), "inspan accepts {before}");
    }
    let pool = json!({"mixed": true, "members": [{"instanceId": "codex", "model": "gpt-6.1"}]});
    let before = json!({"board": {"remote": []}, "pools": {"2": pool}}).to_string();
    std::fs::write(&file, &before).unwrap();
    assert_eq!(s.get("/api/settings").await["errors"], json!([]), "inspan accepts the empty list");
    let edit = json!({"board": {"remote": {"origin": "nonsense"}}, "pools": {"2": pool}});
    assert_eq!(save_settings(&s, edit).await.0, 422, "the check sees an edit under the empty list");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

async fn override_board() -> Srv {
    let cfg = Config::from_value(json!({"pools": {"team": {
        "driver": "claudeAgent", "model": "special", "effort": "high",
        "members": [{"instanceId": "second"}]
    }}}))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(vec![
        inspan::fake::provider("first", "claudeAgent", &["claude-haiku-5-5", "saved", "repo", "profile", "special"]),
        inspan::fake::provider("second", "claudeAgent", &["special"]),
    ]);
    let workflow = inspan::platform::config_dir_under(&skills_home(&s.h), None).join("workflow.json");
    std::fs::create_dir_all(workflow.parent().unwrap()).unwrap();
    let spec = |model: &str| json!({"provider": "first", "model": model});
    std::fs::write(
        workflow,
        json!({
            "models": {"ticket": spec("saved"), "worker": spec("saved"), "reviewer": spec("saved")},
            "profiles": {"docs": {"models": {"ticket": spec("profile"), "worker": spec("profile")}}}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        repo.join(".inspan.json"),
        json!({"models": {"ticket": spec("repo"), "worker": spec("repo")}, "roles": {
            "build": {"description": "Build changes", "side": "worker"},
            "art": {"description": "Draw art", "side": "worker", "needs": ["imagegen"]}
        }})
        .to_string(),
    )
    .unwrap();
    s
}

fn specific(id: &str) -> Value {
    json!({"mode": "model", "provider": id, "model": "special", "effort": "high"})
}

async fn submit_launch(s: &Srv, issues: Value, models: Value) -> Value {
    let r = s.post("/api/launch", json!({"issues": issues, "modelOverrides": models}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    r.json::<Value>().await.unwrap()["results"].take()
}

async fn launch_worker(s: &Srv, thread: &str) -> Value {
    let code = r#"async () => {
        const {worker} = await wf.slot("models", {profile:"docs"});
        if (worker.problem) throw Error(worker.problem);
        const selection = worker.modelSelection;
        const modelSelection = selection.pool ? (await wf.pick({pool:selection.pool})).modelSelection : selection;
        const {brief} = await wf.openChild({role:"worker", label:"worker"});
        return t3.call("t3_thread_launch", {projectId:"p", title:"worker", message:brief, modelSelection});
    }"#;
    result(&s.h.exec_as(thread, code).await)["modelSelection"].clone()
}

#[tokio::test]
async fn launch_overrides_isolate_concurrent_tickets_and_survive_resume() {
    let s = override_board().await;
    let saved = inspan::platform::config_dir_under(&skills_home(&s.h), None).join("workflow.json");
    let repo = s.h.dir.path().join("widgets/.inspan.json");
    let before = [std::fs::read(&saved).unwrap(), std::fs::read(&repo).unwrap()];
    let (a, b) = tokio::join!(
        submit_launch(&s, json!(["acme/widgets#1"]), json!({"ticket": specific("second")})),
        submit_launch(&s, json!(["acme/widgets#2"]), json!({"worker": specific("second")}))
    );
    for (r, expected) in [(&a[0], "special"), (&b[0], "repo")] {
        assert_eq!(r["ok"], true, "{r}");
        let thread = r["thread"].as_str().unwrap();
        join_board(&s.h, thread, r["label"].as_str().unwrap()).await;
        let actual =
            s.h.fake
                .launched()
                .into_iter()
                .find(|x| x["title"].as_str().unwrap().starts_with(r["label"].as_str().unwrap()))
                .unwrap();
        assert_eq!(actual["modelSelection"]["model"], expected);
        let slot = s.h.wf(thread, "slot", json!({"name": "models", "profile": "docs"})).await;
        assert_eq!(slot["reviewer"]["spec"]["model"], "saved", "{slot}");
        assert_eq!(
            slot["ticket"]["modelSelection"]["model"],
            if expected == "special" { "special" } else { "profile" }
        );
    }
    assert_eq!(a[0]["instanceId"], "second");
    assert_eq!(a[0]["modelSource"], "launch");
    assert_eq!(launch_worker(&s, a[0]["thread"].as_str().unwrap()).await["model"], "profile");
    let thread = b[0]["thread"].as_str().unwrap();
    let selected = json!({"instanceId": "second", "model": "special", "options": [{"id": "effort", "value": "high"}]});
    assert_eq!(launch_worker(&s, thread).await, selected);
    let build = s.h.wf(thread, "slot", json!({"name":"role", "role":"build", "profile":"docs"})).await;
    assert_eq!(build["modelSelection"], selected, "{build}");
    let art = s.h.wf(thread, "slot", json!({"name":"role", "role":"art"})).await;
    assert!(art["problem"].as_str().unwrap().contains("imagegen"), "{art}");
    assert_eq!(art["modelSelection"], Value::Null);
    s.h.app.wf.pause_link(thread, true).await.unwrap();
    s.h.app.wf.pause_link(thread, false).await.unwrap();
    join_board(&s.h, thread, "widgets#2").await;
    assert_eq!(launch_worker(&s, thread).await, selected);
    let fresh = submit_launch(&s, json!(["acme/widgets#3"]), json!({"ticket": {"mode": "inherit"}})).await;
    assert_eq!(fresh[0]["model"], "repo");
    let other = fresh[0]["thread"].as_str().unwrap();
    join_board(&s.h, other, "widgets#3").await;
    assert_eq!(s.h.wf(other, "slot", json!({"name": "models"})).await["worker"]["spec"]["model"], "repo");
    assert_eq!(before, [std::fs::read(saved).unwrap(), std::fs::read(repo).unwrap()]);
}

#[tokio::test]
async fn launch_overrides_refuse_missing_instances_efforts_and_pools() {
    let s = override_board().await;
    let mut effort = specific("second");
    effort["effort"] = json!("impossible");
    for (n, choice) in
        [specific("claudeAgent"), effort, json!({"mode": "pool", "pool": "absent"})].into_iter().enumerate()
    {
        let results = submit_launch(
            &s,
            json!(["acme/widgets#88", {
                "issue": format!("acme/widgets#{}", n + 1), "modelOverrides": {"worker": choice}
            }]),
            json!({"ticket": choice}),
        )
        .await;
        assert_eq!(results[0]["ok"], false, "{results}");
        assert!(results[0]["error"].is_string());
        assert_eq!(results[1]["model"], "repo", "{results}");
        let thread = results[1]["thread"].as_str().unwrap();
        join_board(&s.h, thread, results[1]["label"].as_str().unwrap()).await;
        let slot = s.h.wf(thread, "slot", json!({"name": "models", "profile": "docs"})).await;
        assert!(slot["worker"]["problem"].is_string(), "{slot}");
        assert_eq!(slot["worker"]["modelSelection"], Value::Null);
        assert_eq!(slot["worker"]["source"], "launch");
    }
    assert_eq!(s.h.fake.launched().len(), 3);
    assert!(s.h.app.store.pending_all().unwrap().is_empty());
}

#[tokio::test]
async fn launch_overrides_keep_both_pools_through_retry_and_defer_worker_pick() {
    let s = override_board().await;
    let pool = json!({"mode": "pool", "pool": "team"});
    let first = submit_launch(&s, json!(["acme/widgets#9"]), json!({"ticket": pool, "worker": pool})).await;
    assert_eq!(first[0]["instanceId"], "second", "{first}");
    s.h.tick(76).await;
    let pending = s.h.app.store.pending_all().unwrap().pop().unwrap();
    let retried = s.h.app.wf.retry_launch(&pending.label, pending.launch_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(retried["launch"]["instanceId"], "second", "{retried}");
    let thread = retried["launch"]["thread"].as_str().unwrap();
    s.h.wf(thread, "init", json!({"role": "ticket"})).await;
    let picks = || s.h.app.store.picks("team", 10).unwrap().len();
    let tickets = picks();
    let slot = s.h.wf(thread, "slot", json!({"name": "models", "profile": "docs"})).await;
    assert_eq!(slot["worker"]["modelSelection"]["pool"], "team", "{slot}");
    assert_eq!(picks(), tickets);
    assert_eq!(launch_worker(&s, thread).await["instanceId"], "second");
    assert_eq!(picks(), tickets + 1);
}

#[tokio::test]
async fn launch_overrides_separate_delayed_batches_and_follow_clarification_replies() {
    let s = override_board().await;
    let lines = json!(["the login bug"]);
    let a = json!({"ticket": specific("first"), "worker": specific("second")});
    let b = json!({"ticket": specific("second"), "worker": specific("first")});
    let (one, two) =
        tokio::join!(submit_launch(&s, lines.clone(), a.clone()), submit_launch(&s, lines.clone(), b.clone()));
    assert_eq!(one[0]["pending"], true, "{one}");
    assert_eq!(two[0]["pending"], true, "{two}");
    assert_ne!(one[0]["resolve"], two[0]["resolve"]);
    assert_eq!(submit_launch(&s, lines, a.clone()).await, one);
    let scratch = s.h.fake.launched();
    assert_eq!(scratch.len(), 2);
    for (i, launch) in scratch.iter().enumerate() {
        assert_eq!(launch["modelSelection"]["model"], "claude-haiku-5-5");
        let thread = format!("launch:{}", i + 1);
        let (seq, _, _) = s.h.app.store.ask_of_thread(&thread).unwrap().unwrap();
        let answer = if one[0]["resolve"] == format!("l{seq}") {
            json!({"line": 1, "issues": [{"issue": "acme/widgets#4", "project": "p"}]})
        } else {
            json!({"line": 1, "question": "Which issue?", "options": [{"issue": "acme/widgets#5", "project": "p"}]})
        };
        s.h.fake.update(&thread, json!({"status": "completed"}));
        s.h.fake.set_items(
            &thread,
            vec![json!({"type": "assistant_message", "position": 1, "text": json!({"lines": [answer]}).to_string()})],
        );
    }
    s.h.app.wf.check_asks(None).await.unwrap();
    let status = |v: &Value| format!("/api/launch/{}", v[0]["resolve"].as_str().unwrap());
    let done = s.get(&status(&one)).await;
    let clarified = s.get(&status(&two)).await;
    let option = &clarified["results"][0]["options"][0];
    let picked =
        submit_launch(&s, json!([{"issue": option["issue"], "project": option["project"], "modelOverrides": b}]), a)
            .await;
    for (r, ticket, worker) in
        [(&done["results"][0]["launches"][0], "first", "second"), (&picked[0], "second", "first")]
    {
        assert_eq!(r["instanceId"], ticket, "{r}");
        let thread = r["thread"].as_str().unwrap();
        join_board(&s.h, thread, r["label"].as_str().unwrap()).await;
        assert_eq!(launch_worker(&s, thread).await["instanceId"], worker);
    }
}

#[tokio::test]
async fn launch_overrides_reject_malformed_choices_before_the_batch_starts() {
    let s = override_board().await;
    for choice in [
        json!({"mode": "model", "model": "special"}),
        json!({"mode": "pool", "pool": "team", "effort": "high"}),
        json!({"mode": "model", "model": "special", "provider": " "}),
        json!({"mode": "unknown"}),
    ] {
        let body =
            json!({"issues": ["acme/widgets#1", {"issue": "acme/widgets#2", "modelOverrides": {"worker": choice}}]});
        assert_eq!(s.post("/api/launch", body, Some(&s.csrf()), None).await.status(), 400);
    }
    assert!(s.h.fake.launched().is_empty());
}

#[tokio::test]
async fn launch_overrides_follow_early_init_and_end_when_the_thread_switches_tickets() {
    use inspan::fake::{Gate, Rule};
    for fallback in [false, true] {
        let s = override_board().await;
        let gate = Gate::new();
        s.h.fake.fault(Rule::on("t3_thread_launch").gate_after_effect(&gate));
        let thread = "launch:1";
        let launch = submit_launch(&s, json!(["acme/widgets#6"]), json!({"worker": specific("second")}));
        let (results, ()) = tokio::join!(launch, async {
            gate.arrived().await;
            if fallback {
                s.h.fake.update(thread, json!({"title":null}));
            }
            s.h.wf(thread, "init", json!({"role": "ticket"})).await;
            let slot = s.h.wf(thread, "slot", json!({"name":"models"})).await;
            assert_eq!(slot["worker"]["modelSelection"]["instanceId"], "second", "{slot}");
            let label = if fallback { thread } else { "widgets#6" };
            assert!(!fallback || s.h.app.store.link_get(thread).unwrap().unwrap().label == thread);
            join_board(&s.h, thread, label).await;
            let rejoined = s.h.wf(thread, "slot", json!({"name":"models"})).await;
            assert_eq!(rejoined["worker"]["modelSelection"], slot["worker"]["modelSelection"]);
            gate.release();
        });
        assert_eq!(results[0]["thread"], thread, "{results}");
        assert!(s.h.app.store.pending_all().unwrap().is_empty());
        let slot = s.h.wf(thread, "slot", json!({"name":"models"})).await;
        assert_eq!(slot["worker"]["modelSelection"]["instanceId"], "second", "{slot}");
        s.h.fake.update(thread, json!({"status":"idle"}));
        s.h.app.wf.close_ticket(thread, false).await.unwrap();
        s.h.wf(thread, "init", json!({"role": "ticket", "issue": "acme/widgets#7", "label": "widgets#7"})).await;
        assert_eq!(launch_worker(&s, thread).await["model"], "profile");
    }
}

#[tokio::test]
async fn launch_overrides_reject_a_constrained_provider_still_listing_the_model() {
    let s = override_board().await;
    let mut unavailable = inspan::fake::provider("second", "claudeAgent", &["special"]);
    unavailable["constraints"] = json!(["Provider is not authenticated."]);
    s.h.fake.set_providers(vec![inspan::fake::provider("first", "claudeAgent", &["repo", "special"]), unavailable]);
    let choice = specific("second");
    let results = submit_launch(
        &s,
        json!(["acme/widgets#8", {
            "issue": "acme/widgets#9", "modelOverrides": {"worker": choice}
        }]),
        json!({"ticket": choice}),
    )
    .await;
    assert_eq!(results[0]["ok"], false, "{results}");
    assert!(results[0]["error"].as_str().unwrap().contains("not authenticated"));
    assert_eq!(s.h.fake.launched().len(), 1);
    let thread = results[1]["thread"].as_str().unwrap();
    join_board(&s.h, thread, "widgets#9").await;
    let slot = s.h.wf(thread, "slot", json!({"name": "models"})).await;
    assert!(slot["worker"]["problem"].as_str().unwrap().contains("not authenticated"));
    assert_eq!(slot["worker"]["modelSelection"], Value::Null);
}

#[tokio::test]
async fn models_mark_the_instances_a_launch_would_refuse_with_the_same_reason() {
    const TOKEN: &str = "vtok-constraint-13579";
    let s = override_board().await;
    s.h.fake.set_voice(&s.base, &[TOKEN]);
    let with = |id: &str, constraints: Value| {
        let mut p = inspan::fake::provider(id, "claudeAgent", &["repo", "special"]);
        p["constraints"] = constraints;
        p
    };
    s.h.fake.set_providers(vec![
        with("first", json!([])),
        with("second", json!(["Provider is not authenticated."])),
        with("third", json!(["Maintenance window", format!("Key {TOKEN} expired")])),
        with("blank", json!([""])),
        with("off", json!(["Provider instance is disabled."])),
    ]);

    let body = s.get("/api/models").await;

    let providers = body["providers"].as_array().unwrap();
    let marks: Vec<_> = providers.iter().map(|p| (p["id"].as_str().unwrap(), p["launchProblem"].clone())).collect();
    assert_eq!(
        marks,
        [
            ("first", Value::Null),
            ("second", json!("Provider is not authenticated.")),
            ("third", json!("Maintenance window; Key [redacted] expired")),
            ("blank", json!("")),
        ]
    );
    assert!(providers.iter().all(|p| p["models"].as_array().unwrap().len() == 2), "{body}");
    for (n, (id, problem)) in marks.iter().enumerate() {
        let issue = format!("acme/widgets#{}", n + 20);
        let results = submit_launch(&s, json!([issue]), json!({"ticket": specific(id)})).await;
        assert_eq!(results[0]["ok"], problem.is_null(), "{id}: {results}");
        if let Some(why) = problem.as_str() {
            assert!(results[0]["error"].as_str().unwrap().contains(why), "{id}: {results}");
        }
    }
}

#[tokio::test]
async fn launch_overrides_stop_linked_workers_that_try_the_default_or_a_different_selection() {
    let s = override_board().await;
    for (i, choice) in
        [specific("second"), json!({"mode":"pool", "pool":"team"}), specific("missing")].into_iter().enumerate()
    {
        let results = submit_launch(&s, json!([format!("acme/widgets#{}", i + 1)]), json!({"worker":choice})).await;
        let thread = results[0]["thread"].as_str().unwrap();
        join_board(&s.h, thread, results[0]["label"].as_str().unwrap()).await;
        for extra in ["", r#", modelSelection:{instanceId:"first", model:"special"}"#] {
            let attempt =
                s.h.exec_as(
                    thread,
                    &format!(
                        r#"async () => {{
                const {{brief}} = await wf.openChild({{role:"worker", label:"fallback"}});
                return t3.call("t3_thread_launch", {{projectId:"p", title:"worker", message:brief{extra}}});
            }}"#
                    ),
                )
                .await;
            assert!(err_text(&attempt).contains("worker model"), "{}", attempt.text);
        }
        s.h.wf(
            thread,
            "join",
            json!({"parent": BOARD, "label":"widgets#99", "role":"ticket", "issue":"acme/widgets#99"}),
        )
        .await;
        let slot = s.h.wf(thread, "slot", json!({"name":"models"})).await;
        assert_eq!(slot["worker"]["spec"]["model"], "repo", "{slot}");
    }
    assert_eq!(s.h.fake.launched().len(), 3);
}

#[tokio::test]
async fn launch_overrides_refuse_an_unrelated_first_join_without_retiring_the_launch() {
    let s = override_board().await;
    let results = submit_launch(&s, json!(["acme/widgets#6"]), json!({"worker": specific("second")})).await;
    let thread = results[0]["thread"].as_str().unwrap();
    let id = s.h.app.store.pending_all().unwrap().pop().unwrap().launch_id.unwrap();
    for (method, args) in [
        ("init", json!({"role":"ticket","issue":"acme/widgets#7"})),
        ("join", json!({"parent": BOARD, "role":"ticket","label":"other","issue":"acme/widgets#7","launchId":id})),
        ("join", json!({"parent": BOARD, "role":"worker","label":"other","launchId":id})),
        ("join", json!({"parent": BOARD, "role":"ticket","label":"other"})),
        ("join", json!({"parent": BOARD, "role":"ticket","label":"widgets#6","issue":"acme/widgets#7"})),
        ("join", json!({"parent": BOARD, "role":"worker","label":"widgets#6"})),
    ] {
        let err = s.h.wf_err(thread, method, args).await;
        assert!(err.contains("does not match the pending launch"), "{err}");
        assert!(s.h.app.store.link_get(thread).unwrap().is_none());
        assert_eq!(s.h.app.store.pending_all().unwrap().len(), 1);
    }
    join_board(&s.h, thread, "widgets#6").await;
    assert_eq!(launch_worker(&s, thread).await["instanceId"], "second");
}

#[tokio::test]
async fn launch_overrides_reconcile_before_resending_and_recheck_the_stored_pick() {
    use inspan::fake::{Failure, Rule};
    for choice in [specific("second"), json!({"mode":"pool","pool":"team"})] {
        for (accepted, available, status) in [
            (false, true, "normal"),
            (false, false, "normal"),
            (true, false, "normal"),
            (false, true, "unsupported"),
            (false, true, "new session"),
            (true, false, "unsupported"),
            (true, false, "new session"),
        ] {
            let s = override_board().await;
            let failure = Failure::down("reply unavailable");
            let rule = Rule::on("t3_thread_launch").call(1);
            s.h.fake.fault(if accepted { rule.fail_after_effect(failure) } else { rule.fail(failure) });
            let results = submit_launch(&s, json!(["acme/widgets#1"]), json!({"ticket":choice})).await;
            assert_eq!(results[0]["pending"], true, "{results}");
            match status {
                "unsupported" => s.h.fake.set_launch_status_unsupported(true),
                "new session" => {
                    s.h.fake.renew_session();
                }
                _ => {}
            }
            if !available {
                let mut provider = inspan::fake::provider("second", "claudeAgent", &["special"]);
                provider["constraints"] = json!(["Provider is not authenticated."]);
                s.h.fake.set_providers(vec![provider]);
            }
            s.h.app.wf.resume_launches().await.unwrap();
            let sends = s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count();
            let rows = s.h.app.store.pending_all().unwrap();
            if !accepted && status == "new session" {
                assert_eq!(sends, 1);
                assert!(rows[0].thread.is_none());
                let retried =
                    s.h.app.wf.retry_launch(&rows[0].label, rows[0].launch_id.as_deref().unwrap()).await.unwrap();
                assert_eq!(retried["launch"]["instanceId"], "second", "{retried}");
                continue;
            }
            assert_eq!(sends, if available { 2 } else { 1 });
            if accepted || available {
                assert_eq!(rows[0].thread.as_deref(), Some("launch:1"));
                assert_eq!(s.h.fake.launched()[0]["modelSelection"]["instanceId"], "second");
                assert_eq!(s.h.app.store.picks("team", 10).unwrap().len(), usize::from(choice["mode"] == "pool"));
            } else {
                assert!(rows.is_empty(), "{rows:?}");
                assert!(s.h.app.store.picks("team", 10).unwrap().is_empty());
                assert!(s.h.app.wf.cards().unwrap().iter().any(|c| c.kind == "error"));
            }
        }
    }
}

#[tokio::test]
async fn launch_overrides_allow_equivalent_t3_worker_selections() {
    let s = override_board().await;
    let mut no_effort = specific("second");
    no_effort.as_object_mut().unwrap().remove("effort");
    for (i, choice) in [no_effort, specific("second"), json!({"mode":"pool","pool":"team"})].into_iter().enumerate() {
        let results = submit_launch(&s, json!([format!("acme/widgets#{}", i + 1)]), json!({"worker":choice})).await;
        let thread = results[0]["thread"].as_str().unwrap();
        join_board(&s.h, thread, results[0]["label"].as_str().unwrap()).await;
        let options = match i {
            0 => json!([]),
            1 => json!([{"id":" effort ", "value":"high "}]),
            _ => json!({"effort":"high"}),
        };
        let attempt =
            s.h.exec_as(
                thread,
                &format!(
                    r#"async () => {{
            const {{brief}} = await wf.openChild({{role:"worker", label:"legacy"}});
            const modelSelection = {{provider:"second", model:"special", options:{options}}};
            return t3.call("t3_thread_launch", {{projectId:"p", title:"worker", message:brief, modelSelection}});
        }}"#
                ),
            )
            .await;
        assert!(!attempt.is_error, "{}", attempt.text);
    }
}

#[tokio::test]
async fn launch_overrides_do_not_follow_a_copied_join_before_confirmation() {
    use inspan::fake::{Gate, Rule};
    let s = override_board().await;
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch").gate_after_effect(&gate));
    let launch = submit_launch(&s, json!(["acme/widgets#6"]), json!({"worker":specific("second")}));
    let (results, ()) = tokio::join!(launch, async {
        gate.arrived().await;
        let message = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
        let join = message.lines().find(|l| l.starts_with("async () =>") && l.contains("wf.join(")).unwrap();
        s.h.fake.put(inspan::fake::thread("copy", "idle", T0));
        s.h.fake.set_items(
            "copy",
            vec![json!({"type":"user_message","position":0,"sourceThreadId":"copy",
            "visibility":"local","textTruncated":false,"text":message})],
        );
        let copied = s.h.exec_as("copy", join).await;
        assert!(err_text(&copied).contains("does not match the pending launch"), "{}", copied.text);
        assert!(s.h.app.store.link_get("copy").unwrap().is_none());
        let real = s.h.exec_as("launch:1", join).await;
        assert!(!real.is_error, "{}", real.text);
        let slot = s.h.wf("launch:1", "slot", json!({"name":"models"})).await;
        assert_eq!(slot["worker"]["modelSelection"]["instanceId"], "second");
        gate.release();
    });
    assert_eq!(results[0]["thread"], "launch:1", "{results}");
    assert!(s.h.app.store.pending_all().unwrap().is_empty());
    assert_eq!(launch_worker(&s, "launch:1").await["instanceId"], "second");
}

#[tokio::test]
async fn launch_overrides_never_replay_an_archived_ticket_in_a_new_namespace() {
    use inspan::fake::{Failure, Rule};
    for known in [true, false] {
        let s = override_board().await;
        s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
        let result =
            submit_launch(&s, json!(["acme/widgets#1"]), json!({"ticket":{"mode":"pool","pool":"team"}})).await;
        assert_eq!(result[0]["pending"], true);
        let mut row = s.h.app.store.pending_all().unwrap().pop().unwrap();
        if known {
            row.launch.expected_thread = Some("launch:1".into());
            s.h.app.store.pending_put(&row).unwrap();
        }
        s.h.fake.archive("launch:1");
        s.h.fake.renew_session();
        s.h.app.wf.resume_launches().await.unwrap();
        assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
        assert_eq!(s.h.fake.launched().len(), 1);
        assert_eq!(s.h.app.store.picks("team", 10).unwrap().len(), 1);
        let row = s.h.app.store.pending_all().unwrap().pop().unwrap();
        assert_eq!(row.thread.as_deref(), known.then_some("launch:1"));
    }
}

#[tokio::test]
async fn launch_overrides_count_only_nonblank_items_against_the_batch_limit() {
    let s = override_board().await;
    let mut issues = vec![json!("acme/widgets#1"); 20];
    issues.push(json!({"issue":"acme/widgets#2"}));
    let models = json!({"ticket":specific("missing")});
    let body = json!({"issues":issues,"modelOverrides":models});
    assert_eq!(s.post("/api/launch", body, Some(&s.csrf()), None).await.status(), 400);
    issues[20] = json!({"issue":" "});
    issues.push(json!(" "));
    let results = submit_launch(&s, json!(issues), models).await;
    assert_eq!(results.as_array().unwrap().len(), 20);
    assert!(s.h.fake.launched().is_empty());
}

#[tokio::test]
async fn launch_overrides_keep_the_reservation_when_capabilities_are_temporarily_unavailable() {
    use inspan::fake::{Failure, Rule};
    for choice in [specific("second"), json!({"mode":"pool","pool":"team"})] {
        let s = override_board().await;
        s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("lost reply")));
        let results = submit_launch(&s, json!(["acme/widgets#1"]), json!({"ticket":choice})).await;
        assert_eq!(results[0]["pending"], true);
        let pending = s.h.app.store.pending_all().unwrap();
        let picks = s.h.app.store.picks("team", 10).unwrap();
        assert!(!pending[0].launch.awaiting_post);
        s.h.fake.fault(Rule::on("orchestrator_capabilities").fail(Failure::down("try later")));
        s.h.app.wf.resume_launches().await.unwrap();
        assert_eq!(s.h.app.store.pending_all().unwrap(), pending);
        assert_eq!(s.h.app.store.picks("team", 10).unwrap(), picks);
        assert!(s.h.fake.launched().is_empty());
        s.h.fake.clear_faults_on("orchestrator_capabilities");
        s.h.app.wf.resume_launches().await.unwrap();
        assert_eq!(s.h.fake.launched()[0]["modelSelection"]["instanceId"], "second");
        assert_eq!(s.h.app.store.picks("team", 10).unwrap().len(), picks.len());
    }
}

#[tokio::test]
async fn launch_overrides_allow_a_new_session_only_until_the_first_post() {
    use inspan::fake::{Failure, Rule};
    for models in [json!({"ticket":specific("second")}), json!({"worker":specific("second")})] {
        let s = override_board().await;
        s.h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::down("lost reply")));
        let results = submit_launch(&s, json!(["acme/widgets#1"]), models.clone()).await;
        assert_eq!(results[0]["pending"], true);
        let mut row = s.h.app.store.pending_all().unwrap().pop().unwrap();
        row.launch.awaiting_post = true;
        s.h.app.store.pending_put(&row).unwrap();
        s.h.fake.renew_session();
        s.h.app.wf.resume_launches().await.unwrap();
        let sent = s.h.app.store.pending_all().unwrap().pop().unwrap();
        assert!(!sent.launch.awaiting_post);
        assert_ne!(row.launch.launch_namespace, sent.launch.launch_namespace);
        assert_eq!(row.launch.request, sent.launch.request);
        assert_eq!(row.launch.model_overrides, sent.launch.model_overrides);
        s.h.fake.clear_faults();
        s.h.fake.renew_session();
        s.h.app.wf.resume_launches().await.unwrap();
        assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 2);
        assert!(s.h.fake.launched().is_empty());
    }
}

#[tokio::test]
async fn launch_overrides_refuse_a_worker_reserved_under_a_previous_ticket() {
    let s = override_board().await;
    let results = submit_launch(&s, json!(["acme/widgets#1"]), json!({"worker":specific("second")})).await;
    let parent = results[0]["thread"].as_str().unwrap();
    join_board(&s.h, parent, "widgets#1").await;
    let child = s.h.wf(parent, "openChild", json!({"role":"worker","label":"work"})).await;
    let id = s.h.app.store.pending_all().unwrap().pop().unwrap().launch_id.unwrap();
    s.h.wf(parent, "join", json!({"parent":BOARD,"label":"widgets#2","role":"ticket","issue":"acme/widgets#2"})).await;
    let code = format!(
        r#"async () => t3.call("t3_thread_launch", {{projectId:"p", title:"worker", message:{}}})"#,
        child["brief"]
    );
    let attempt = s.h.exec_as(parent, &code).await;
    assert!(err_text(&attempt).contains("fresh brief"), "{}", attempt.text);
    let err = s.h.wf_err("late", "join", json!({"parent":parent,"label":"work","role":"worker","launchId":id})).await;
    assert!(err.contains("fresh brief"), "{err}");
    assert!(s.h.app.store.link_get("late").unwrap().is_none());
    s.h.wf(parent, "openChild", json!({"role":"worker","label":"work"})).await;
    let attempt = s.h.exec_as(parent, &code).await;
    assert!(err_text(&attempt).contains("fresh brief"), "{}", attempt.text);
    assert_eq!(s.h.fake.launched().len(), 1);
}
