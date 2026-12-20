use crate::board::{Srv, start};
use crate::common::*;
use inspan::{clock::Clock, pairing};
use serde_json::{Value, json};

fn example() -> Value {
    json!({
        "kind": "process",
        "action": "Run the release smoke test once before the usual window",
        "target": "acme/widgets staging at build 284",
        "reason": "The deployment window ends before the test normally starts."
    })
}

async fn request(h: &H) -> Value {
    let v = h.exec_as(WORKER, &format!("async () => wf.exception({})", example())).await;
    result(&v).clone()
}

fn decision(card: &Value, answer: &str) -> Value {
    json!({"token":card["token"],"at":card["at"],"request":card["exception"]["request"],"decision":answer})
}

async fn pair(s: &Srv) -> String {
    let key = pairing::mint_approval_token(&s.h.app.store, &s.base, None, s.h.clock.now()).unwrap();
    let payload = json!({"token":key.token});
    let res = s.post("/api/pair-approvals", payload.clone(), None, None).await;
    assert_eq!(res.status(), 200);
    let cookie = res.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly; Secure; SameSite=Strict; Path=/"));
    assert_eq!(s.post("/api/pair-approvals", payload, None, None).await.status(), 401);
    cookie.split(';').next().unwrap().to_string()
}

async fn send(s: &Srv, id: &str, answer: &Value, cookie: &str) -> reqwest::Response {
    s.http
        .post(format!("{}/api/cards/{id}/exception", s.base))
        .header("cookie", cookie)
        .header("X-Inspan-CSRF", s.csrf())
        .json(answer)
        .send()
        .await
        .unwrap()
}

async fn decide(s: &Srv, card: &Value, answer: &str) -> reqwest::Response {
    send(s, card["id"].as_str().unwrap(), &decision(card, answer), &pair(s).await).await
}

async fn take(h: &H, req: &Value) -> Value {
    let code = format!("async () => wf.exception.take({{request:{}}})", req["request"]);
    result(&h.exec_as(WORKER, &code).await).clone()
}

async fn only_card(s: &Srv) -> Value {
    let b = s.get("/api/state").await;
    let cards = b["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 1);
    cards[0].clone()
}

#[tokio::test]
async fn a_loose_thread_gets_a_single_owner_decision_and_can_use_it_only_once() {
    let s = start(H::new()).await;
    let req = request(&s.h).await;
    assert_eq!(req, request(&s.h).await);
    assert_eq!(req["status"], "pending");
    assert_eq!(take(&s.h, &req).await["status"], "pending");
    let card = only_card(&s).await;
    assert_eq!(card["kind"], "exception");
    assert_eq!(card["exception"]["request"], req["request"]);
    assert_eq!(card["exception"]["scope"], example());
    assert_eq!(card["exception"]["thread"], WORKER);
    assert_eq!(card["options"], json!([]));
    assert!(s.h.app.store.link_get(WORKER).unwrap().is_none());
    assert!(s.h.sent().is_empty());
    let id = req["card"].as_str().unwrap();
    for actor in [WORKER, TICKET, BOSS] {
        let e = s.h.wf_err(actor, "answer", json!({"id":id,"text":"Approve once"})).await;
        assert!(e.contains("board"), "{e}");
    }
    let generic = s
        .post(&format!("/api/cards/{id}/answer"), json!({"text":"approve","decision":true}), Some(&s.csrf()), None)
        .await;
    assert!(!generic.status().is_success());
    let path = format!("/api/cards/{id}/exception");
    let yes = decision(&card, "approve");
    assert_eq!(s.post(&path, yes.clone(), None, None).await.status(), 403);
    assert_eq!(s.post(&path, yes.clone(), Some(&s.csrf()), None).await.status(), 403);
    let cookie = pair(&s).await;
    for key in ["at", "token", "request", "decision"] {
        let mut wrong = yes.clone();
        wrong[key] = json!("other");
        assert!(!send(&s, id, &wrong, &cookie).await.status().is_success(), "{key}");
    }
    assert_eq!(only_card(&s).await, card);
    s.h.fake.update(WORKER, json!({"status": "completed", "settled": true}));
    let (a, b) = tokio::join!(decide(&s, &card, "approve"), decide(&s, &card, "approve"));
    assert_ne!(a.status().is_success(), b.status().is_success(), "{a:?} {b:?}");
    assert_eq!(s.h.sent().len(), 1);
    assert_eq!(s.h.sent()[0]["threadId"], WORKER);
    assert!(s.h.last_message().contains(req["request"].as_str().unwrap()));
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    let other = s.h.wf_err(TICKET, "exception.take", json!({"request":req["request"]})).await;
    assert!(!other.contains("staging"));
    let granted = take(&s.h, &req).await;
    assert_eq!(granted["status"], "granted");
    assert_eq!(granted["scope"], example());
    assert_eq!(take(&s.h, &req).await["status"], "used");
}

#[tokio::test]
async fn denial_expiry_and_withdrawal_do_not_grant_an_exception() {
    let s = start(H::new()).await;
    let denied = request(&s.h).await;
    let first = only_card(&s).await;
    assert!(decide(&s, &first, "deny").await.status().is_success());
    assert_eq!(take(&s.h, &denied).await["status"], "denied");
    assert!(s.h.last_message().contains("denied"));
    let expired = request(&s.h).await;
    let second = only_card(&s).await;
    assert_ne!(first["exception"]["request"], second["exception"]["request"]);
    s.h.clock.advance_minutes(24 * 60);
    assert!(!decide(&s, &second, "approve").await.status().is_success());
    s.h.app.wf.tick().await.unwrap();
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    assert_eq!(take(&s.h, &expired).await["status"], "expired");
    let req = request(&s.h).await;
    let arg = json!({"request":req["request"]});
    s.h.wf_err(TICKET, "exception.cancel", arg.clone()).await;
    assert_eq!(s.h.wf(WORKER, "exception.cancel", arg).await["status"], "cancelled");
    assert_eq!(take(&s.h, &req).await["status"], "cancelled");
    assert!(s.h.app.wf.cards().unwrap().is_empty());
}

#[tokio::test]
async fn requesting_again_after_expiry_never_reuses_an_expired_card_even_without_a_watcher() {
    let s = start(H::new()).await;
    let old = request(&s.h).await;
    let old_card = only_card(&s).await;
    s.h.clock.advance_minutes(24 * 60);
    let new = request(&s.h).await;
    assert_ne!(old["request"], new["request"]);
    assert_eq!(take(&s.h, &old).await["status"], "expired");
    assert!(!decide(&s, &old_card, "approve").await.status().is_success());
    assert_eq!(only_card(&s).await["exception"]["request"], new["request"]);
    assert_eq!(take(&s.h, &new).await["status"], "pending");
}

#[tokio::test]
async fn approvals_expire_and_cannot_be_claimed_twice_across_processes() {
    let s = start(H::new()).await;
    let peer = s.h.peer();
    let req = request(&s.h).await;
    assert!(decide(&s, &only_card(&s).await, "approve").await.status().is_success());
    let arg = json!({"request":req["request"]});
    let (a, b) = tokio::join!(
        s.h.app.wf.dispatch("exception.take", Some(WORKER), arg.clone()),
        peer.wf.dispatch("exception.take", Some(WORKER), arg)
    );
    let statuses = [a.unwrap()["status"].clone(), b.unwrap()["status"].clone()];
    assert!(statuses.contains(&json!("granted")) && statuses.contains(&json!("used")), "{statuses:?}");
    let req = request(&s.h).await;
    assert!(decide(&s, &only_card(&s).await, "approve").await.status().is_success());
    s.h.clock.advance_minutes(-1);
    assert_eq!(take(&s.h, &req).await["status"], "expired");
    s.h.clock.advance_minutes(61);
    assert_eq!(take(&s.h, &req).await["status"], "expired");
}

#[tokio::test]
async fn a_request_made_before_joining_cannot_hold_the_new_ticket() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent":"board","label":"widgets#50","role":"ticket"})).await;
    request(&h).await;
    h.wf(WORKER, "join", json!({"parent":TICKET,"label":"#50 PR 1/1","role":"worker"})).await;
    let cards = h.app.wf.cards().unwrap();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].exception.as_ref().unwrap().ticket.is_none());
    h.app.wf.tick().await.unwrap();
    assert!(h.app.wf.cards().unwrap().is_empty());
}

#[tokio::test]
async fn a_saved_ticket_hint_cannot_block_or_redirect_a_decision() {
    let s = start(H::new()).await;
    s.h.wf(TICKET, "join", json!({"parent":"board","label":"widgets#50","role":"ticket"})).await;
    s.h.wf(WORKER, "join", json!({"parent":TICKET,"label":"#50 PR 1/1","role":"worker"})).await;
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    for (answer, status) in [("approve", "granted"), ("deny", "denied"), ("cancel", "cancelled")] {
        let req = request(&s.h).await;
        let updated = db
            .execute(
                "UPDATE waiting SET data = json_set(data, '$.exception.ticket', ?1)
             WHERE json_extract(data, '$.exception.request') = ?2",
                [BOSS, req["request"].as_str().unwrap()],
            )
            .unwrap();
        assert_eq!(updated, 1);
        let card = only_card(&s).await;
        assert_eq!(card["exception"]["ticket"], TICKET);
        if answer == "cancel" {
            s.h.wf(WORKER, "exception.cancel", json!({"request":req["request"]})).await;
        } else {
            assert!(decide(&s, &card, answer).await.status().is_success(), "{answer}");
        }
        assert_eq!(take(&s.h, &req).await["status"], status);
        assert!(s.h.app.wf.cards().unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_adoption_outside_the_board_releases_the_previous_ticket() {
    let s = start(H::new()).await;
    s.h.wf(TICKET, "join", json!({"parent":"board","label":"widgets#50","role":"ticket"})).await;
    s.h.wf(WORKER, "join", json!({"parent":TICKET,"label":"#50 PR 1/1","role":"worker"})).await;
    let req = request(&s.h).await;
    assert_eq!(only_card(&s).await["exception"]["ticket"], TICKET);
    s.h.wf(BOSS, "adopt", json!({"from":TICKET})).await;
    let card = only_card(&s).await;
    assert!(card["exception"]["ticket"].is_null());
    assert_eq!(card["exception"]["thread"], WORKER);
    assert!(decide(&s, &card, "deny").await.status().is_success());
    assert_eq!(take(&s.h, &req).await["status"], "denied");
}

#[tokio::test]
async fn a_worker_holds_its_ticket_but_only_the_worker_can_claim_the_decision() {
    let s = start(H::new()).await;
    s.h.wf(TICKET, "join", json!({"parent":"board","label":"widgets#50","role":"ticket","issue":"acme/widgets#50"}))
        .await;
    s.h.wf(WORKER, "join", json!({"parent":TICKET,"label":"#50 PR 1/1","role":"worker"})).await;
    let req = request(&s.h).await;
    let card = only_card(&s).await;
    assert_eq!(card["exception"]["thread"], WORKER);
    assert_eq!(card["exception"]["ticket"], TICKET);
    assert!(card["ticket"].is_null());
    assert_eq!(request(&s.h).await, req);
    s.h.wf(BOSS, "join", json!({"parent":"board","label":"widgets#50 again","role":"ticket"})).await;
    s.h.wf(BOSS, "adopt", json!({"from":TICKET})).await;
    let adopted = only_card(&s).await;
    assert_eq!(adopted["exception"]["ticket"], BOSS);
    assert_eq!(adopted["exception"]["thread"], WORKER);
    assert!(adopted["ticket"].is_null());
    let replacement = "mcp:replacement";
    s.h.fake.put(inspan::fake::thread(replacement, "idle", T0));
    crate::relay::rebind(&s.h, BOSS, replacement, Some("https://t3/moved"));
    let moved = only_card(&s).await;
    assert_eq!(moved["exception"]["ticket"], replacement);
    assert_eq!(moved["exception"]["thread"], WORKER);
    assert_eq!(moved["link"], card["link"]);
    assert_eq!(request(&s.h).await, req);
    let out = decide(&s, &moved, "approve").await;
    assert!(out.status().is_success());
    assert_eq!(s.h.sent().last().unwrap()["threadId"], WORKER);
    s.h.wf_err(TICKET, "exception.take", json!({"request":req["request"]})).await;
    s.h.wf_err(BOSS, "exception.take", json!({"request":req["request"]})).await;
    s.h.wf_err(replacement, "exception.take", json!({"request":req["request"]})).await;
    assert_eq!(take(&s.h, &req).await["status"], "granted");
    let next = request(&s.h).await;
    s.h.wf(WORKER, "exception.cancel", json!({"request":next["request"]})).await;
    assert!(s.h.app.wf.cards().unwrap().is_empty());
}

#[tokio::test]
async fn a_queued_decision_stays_with_its_original_thread_and_workflow() {
    for change in ["join", "move", "same"] {
        let s = start(H::new()).await;
        if change == "move" {
            s.h.wf(WORKER, "init", json!({"role":"ticket"})).await;
        }
        let req = request(&s.h).await;
        let card = only_card(&s).await;
        s.h.fake.fail_tool("t3_thread_send");
        let answer = decide(&s, &card, "approve").await.json::<Value>().await.unwrap();
        assert_eq!(answer["wake"]["delivery"], "queued");
        let outbox = s.h.app.store.outbox_all().unwrap();
        assert_eq!(outbox.len(), 1);
        match change {
            "join" => {
                s.h.wf(WORKER, "init", json!({"role":"ticket"})).await;
            }
            "move" => crate::relay::rebind(&s.h, WORKER, TICKET, None),
            _ => {}
        }
        s.h.fake.clear_faults_on("t3_thread_send");
        s.h.tick(3).await;
        assert!(s.h.app.store.outbox_all().unwrap().is_empty());
        let sent: Vec<_> =
            s.h.sent()
                .into_iter()
                .filter(|m| m["message"].as_str().unwrap().contains(req["request"].as_str().unwrap()))
                .collect();
        if change == "same" {
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0]["threadId"], WORKER);
            assert_eq!(sent[0]["clientRequestId"], outbox[0].client_request_id.as_deref().unwrap());
            assert_eq!(take(&s.h, &req).await["status"], "granted");
        } else {
            assert!(sent.is_empty(), "{change}: {sent:?}");
            assert!(s.h.app.store.outbox_was_dropped(&outbox[0].handle).unwrap());
        }
    }
}

#[tokio::test]
async fn requests_are_bounded_and_cannot_name_a_different_requester() {
    let h = H::new();
    for (field, bad) in [
        ("target", "  "),
        ("action", "publish\nDo something else"),
        ("thread", TICKET),
        ("kind", "shell"),
        ("reason", ""),
    ] {
        let mut ask = example();
        ask[field] = json!(bad);
        h.wf_err(WORKER, "exception", ask).await;
    }
    assert!(h.app.wf.cards().unwrap().is_empty());
    request(&h).await;
    let mut changed = example();
    changed["target"] = json!("acme/widgets production");
    h.wf_err(WORKER, "exception", changed).await;
    assert_eq!(h.app.wf.cards().unwrap().len(), 1);
}

#[tokio::test]
async fn a_stale_browser_or_a_reassigned_thread_cannot_approve() {
    let s = start(H::new()).await;
    let req = request(&s.h).await;
    let card = only_card(&s).await;
    let cookie = pair(&s).await;
    let id = card["id"].as_str().unwrap();
    let yes = decision(&card, "approve");
    let sessions = s.h.app.store.board_sessions_active(T0).unwrap();
    assert_eq!(sessions.len(), 1);
    assert!(sessions[0].label.as_deref().unwrap().contains("[approvals]"));
    assert!(s.h.app.store.board_session_revoke(sessions[0].seq, T0).unwrap());
    assert_eq!(send(&s, id, &yes, &cookie).await.status(), 403);
    let current = pair(&s).await;
    s.h.fake.update(WORKER, json!({"projectId":"elsewhere"}));
    assert!(!send(&s, id, &yes, &current).await.status().is_success());
    s.h.fake.update(WORKER, json!({"projectId":null,"archived":true}));
    assert!(!send(&s, id, &yes, &current).await.status().is_success());
    s.h.fake.update(WORKER, json!({"archived":false}));
    s.h.wf(WORKER, "init", json!({"role":"ticket"})).await;
    assert!(!send(&s, id, &yes, &current).await.status().is_success());
    assert!(s.h.sent().is_empty());
    assert!(s.h.wf_err(WORKER, "exception.take", json!({"request": req["request"]})).await.contains("link changed"));
    s.h.app.wf.tick().await.unwrap();
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    assert!(s.h.sent().is_empty());
    let new = request(&s.h).await;
    assert_ne!(req["request"], new["request"]);
    assert!(decide(&s, &only_card(&s).await, "approve").await.status().is_success());
    assert_eq!(take(&s.h, &new).await["status"], "granted");
}

#[tokio::test]
async fn local_approval_links_and_sessions_require_the_address_printed_by_the_cli() {
    let s = start(H::new()).await;
    let req = request(&s.h).await;
    let card = only_card(&s).await;
    let key = pairing::mint_approval_token(&s.h.app.store, &s.base, None, s.h.clock.now()).unwrap();
    let payload = json!({"token":key.token});
    let url = format!("{}/api/pair-approvals", s.base);
    let alias = s.base.replace("127.0.0.1", "localhost");
    let host = alias.strip_prefix("http://").unwrap();
    for header in [("Host", host), ("Origin", alias.as_str())] {
        let response = s.http.post(&url).header(header.0, header.1).json(&payload).send().await.unwrap();
        assert_eq!(response.status(), 403);
    }
    let res = s.http.post(&url).header("Origin", &s.base).json(&payload).send().await.unwrap();
    assert_eq!(res.status(), 200);
    let cookie = res.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap();
    let id = card["id"].as_str().unwrap();
    let answer = decision(&card, "approve");
    for header in [("Host", host), ("Origin", alias.as_str())] {
        let response = s
            .http
            .post(format!("{}/api/cards/{id}/exception", s.base))
            .header(header.0, header.1)
            .header("cookie", cookie)
            .header("X-Inspan-CSRF", s.csrf())
            .json(&answer)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
    }
    assert_eq!(send(&s, id, &answer, cookie).await.status(), 200);
    assert_eq!(take(&s.h, &req).await["status"], "granted");
}

#[tokio::test]
async fn approval_pairing_is_distinct_from_remote_access_and_bound_to_the_origin() {
    let h = H::build(
        Vec::new(),
        crate::board::tailscale_config(Some(vec!["owner@acme.example", "other@acme.example"]), false),
    );
    h.tailscale.set_host_login("owner@acme.example");
    let (_, origin) = h.config.board.active_remote_config().unwrap();
    let key = pairing::mint_approval_token(&h.app.store, &origin.canonical(), None, h.clock.now()).unwrap();
    assert!(pairing::redeem_pairing_token(&h.app.store, &key.token, None, h.clock.now()).unwrap().is_none());
    let normal = pairing::mint_pairing_token(&h.app.store, &origin, None, h.clock.now()).unwrap();
    let s = start(h).await;
    let req = request(&s.h).await;
    let card = only_card(&s).await;
    let payload = json!({"token":key.token});
    assert_eq!(s.post("/api/pair-approvals", payload.clone(), None, None).await.status(), 401);
    let remote = |path: &str, login: &str| {
        s.http
            .post(format!("{}{path}", s.base))
            .header("Host", "box.acme.ts.net:47732")
            .header("X-Forwarded-Proto", "https")
            .header("Origin", origin.canonical())
            .header("Tailscale-User-Login", login)
    };
    let enroll = |login: &str| remote("/api/pair-approvals", login);
    assert_eq!(enroll("other@acme.example").json(&payload).send().await.unwrap().status(), 403);
    assert_eq!(enroll("owner@acme.example").json(&json!({"token":normal.token})).send().await.unwrap().status(), 401);
    let res = enroll("owner@acme.example").json(&payload).send().await.unwrap();
    assert_eq!(res.status(), 200);
    let cookie = res.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap();
    let id = card["id"].as_str().unwrap();
    let path = format!("/api/cards/{id}/exception");
    let yes = decision(&card, "approve");
    assert_eq!(send(&s, id, &yes, cookie).await.status(), 403);
    let approve =
        |login: &str| remote(&path, login).header("cookie", cookie).header("X-Inspan-CSRF", s.csrf()).json(&yes);
    assert_eq!(approve("other@acme.example").send().await.unwrap().status(), 403);
    assert_eq!(approve("owner@acme.example").send().await.unwrap().status(), 200);
    assert_eq!(take(&s.h, &req).await["status"], "granted");
}

#[tokio::test]
async fn an_outage_before_the_wake_delays_delivery_without_losing_the_decision() {
    let mut s = start(H::new()).await;
    let req = request(&s.h).await;
    s.h.fake.fail_tool("t3_thread_send");
    let res = decide(&s, &only_card(&s).await, "approve").await;
    assert_eq!(res.status(), 200);
    assert_eq!(res.json::<Value>().await.unwrap()["wake"]["delivery"], "queued");
    assert_eq!(s.h.app.store.outbox_all().unwrap().len(), 1);
    s.h.reopen();
    s.h.fake.clear_faults();
    s.h.tick(1).await;
    assert!(s.h.last_message().contains(req["request"].as_str().unwrap()));
    assert_eq!(take(&s.h, &req).await["status"], "granted");
    s.h.reopen();
    assert_eq!(take(&s.h, &req).await["status"], "used");
    assert!(s.h.app.store.outbox_all().unwrap().is_empty());
}

fn git(root: &std::path::Path, args: &[&str]) -> String {
    let out = inspan::platform::git()
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join("empty"))
        .env("GIT_ALLOW_PROTOCOL", "file")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn push_candidate(root: &std::path::Path) -> Value {
    git(root, &["init", "-q", "--template=", "-b", "ci/board"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "base"]);
    let before = git(root, &["rev-parse", "HEAD"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "candidate"]);
    let head = git(root, &["rev-parse", "HEAD"]);
    json!({"kind":"githubPush", "repo":"acme/widgets","branch":"ci/board",
        "head":head,"before":before,"login":"owner", "reason":"A human must push this workflow."})
}

fn project(s: &Srv, root: &str) {
    s.h.fake.update(WORKER, json!({"projectId":"widgets"}));
    s.h.fake.set_projects(vec![inspan::fake::project("widgets", root)]);
    s.h.remotes.set(root, "https://github.com/acme/widgets.git");
}

#[tokio::test]
async fn a_push_card_pins_the_project_and_requires_a_specific_owner_action() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let input = push_candidate(dir.path());
    let s = start(H::new()).await;
    s.h.wf_err(WORKER, "exception", input.clone()).await;
    project(&s, root);
    for (key, value) in [
        ("branch", "main"),
        ("repo", "other/target"),
        ("args", "--force"),
        ("head", "HEAD"),
        ("before", ""),
        ("login", ""),
    ] {
        let mut invalid = input.clone();
        invalid[key] = json!(value);
        s.h.wf_err(WORKER, "exception", invalid).await;
    }
    let code = format!("async () => wf.exception({input})");
    let req = result(&s.h.exec_as(WORKER, &code).await).clone();
    let c = only_card(&s).await;
    assert_eq!(c["project"]["id"], "widgets");
    assert_eq!(c["exception"]["scope"], input);
    assert_eq!(c["exception"]["review"], json!({"base":input["before"],"commits":1,"files":0,"workflows":false}));
    assert_eq!(take(&s.h, &req).await["status"], "pending");
    assert!(!decide(&s, &c, "approve").await.status().is_success());
    let post = format!("/api/cards/{}/exception", c["id"].as_str().unwrap());
    assert_eq!(s.post(&post, decision(&c, "push"), Some(&s.csrf()), None).await.status(), 403);
    s.h.remotes.set_push_unavailable(root);
    assert!(!decide(&s, &c, "push").await.status().is_success());
    assert_eq!(take(&s.h, &req).await["status"], "pending");
    s.h.remotes.set_push(root, "https://github.com/other/repo.git");
    let stopped = decide(&s, &c, "push").await.json::<Value>().await.unwrap();
    assert_eq!(stopped["status"], "stopped");
    assert_eq!(take(&s.h, &req).await["status"], "stopped");
    s.h.remotes.set_push(root, "https://github.com/acme/widgets.git");
    let req = s.h.wf(WORKER, "exception", input.clone()).await;
    let c = only_card(&s).await;
    git(dir.path(), &["commit", "-q", "--allow-empty", "-m", "new work"]);
    let stale = decide(&s, &c, "push").await.json::<Value>().await.unwrap();
    assert_eq!(stale["status"], "stopped");
    assert!(stale["detail"].as_str().unwrap().contains("branch"));
    assert_eq!(take(&s.h, &req).await["status"], "stopped");
    assert_eq!(s.h.sent().len(), 2);
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    let mut next = input;
    next["head"] = json!(git(dir.path(), &["rev-parse", "HEAD"]));
    assert_eq!(s.h.wf(WORKER, "exception", next).await["status"], "pending");
}

#[tokio::test]
async fn an_obsolete_base_releases_the_new_branch_card() {
    let dir = tempfile::tempdir().unwrap();
    let mut input = push_candidate(dir.path());
    let s = start(H::new()).await;
    project(&s, dir.path().to_str().unwrap());
    let upstream = "refs/remotes/origin/HEAD";
    input["before"] = json!("new");
    let disjoint = git(dir.path(), &["commit-tree", "HEAD^{tree}", "-m", "unrelated"]);
    for target in ["HEAD", &disjoint] {
        git(dir.path(), &["update-ref", upstream, "HEAD^"]);
        let req = s.h.wf(WORKER, "exception", input.clone()).await;
        let c = only_card(&s).await;
        git(dir.path(), &["update-ref", "-d", upstream]);
        assert!(!decide(&s, &c, "push").await.status().is_success());
        assert_eq!(take(&s.h, &req).await["status"], "pending");
        git(dir.path(), &["update-ref", upstream, target]);
        let res = decide(&s, &c, "push").await;
        assert_eq!(res.status(), 200);
        assert_eq!(take(&s.h, &req).await["status"], "stopped");
        assert!(s.h.app.wf.cards().unwrap().is_empty());
    }
    assert_eq!(s.h.sent().len(), 2);
}

#[tokio::test]
async fn a_saved_push_with_a_process_decision_never_returns_a_grant() {
    use inspan::board::BOARD;
    use inspan::store::WaitingItem;

    let dir = tempfile::tempdir().unwrap();
    let mut s = start(H::new()).await;
    project(&s, dir.path().to_str().unwrap());
    pair(&s).await;
    let store = &s.h.app.store;
    let session = store.board_sessions_active(T0).unwrap()[0].seq;
    let data = json!({
        "kind":"exception", "decision":"approved", "approver":session, "binding":null,
        "exception":{"thread":WORKER, "project":"widgets", "request":"mixed", "expiresAt":at(60),
            "scope":push_candidate(dir.path())}
    });
    let item = WaitingItem { id: "a1".into(), text: "Push?".into(), at: T0.into(), from: None, link: None };
    store.waiting_insert(BOARD, &item, Some(&data)).unwrap();
    store.waiting_resolve(BOARD, &item.id, None, T0).unwrap().unwrap();
    s.h.reopen();
    assert_eq!(take(&s.h, &data["exception"]).await, json!({"request":"mixed","status":"cancelled"}));
}

#[tokio::test]
async fn revoking_a_browser_cancels_even_an_approved_but_unused_claim() {
    let s = start(H::new()).await;
    let req = request(&s.h).await;
    let c = only_card(&s).await;
    assert!(!decide(&s, &c, "push").await.status().is_success());
    assert!(decide(&s, &c, "approve").await.status().is_success());
    s.h.app.store.board_session_revoke_all(T0).unwrap();
    assert_eq!(take(&s.h, &req).await["status"], "cancelled");
}

#[cfg(unix)]
fn run_push_fixture(blocked_by: Option<&str>) {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let script = |name: &str, body: &str| {
        let path = bin.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    };
    script(
        "gh",
        r#"[ "$*" = 'api --hostname github.com user --jq .login' ]
echo queried >> "$HOME/checks"
echo owner"#,
    );
    script(
        "git",
        r#"
export GIT_ALLOW_PROTOCOL=file
command -p git -c "url.$HOME/remote.git.insteadOf=https://github.com/acme/widgets.git" "$@"
case " $* " in
  *" push "*" https://github.com/acme/widgets.git "*)
    echo push >> "$HOME/updates"
    if [ -e "$HOME/lost" ]; then exit 1; fi ;;
esac"#,
    );
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "exception::an_owner_push_checks_the_login_and_never_retries_a_lost_reply", "--nocapture"])
        .env_clear()
        .env("PATH", &bin)
        .env("HOME", dir.path())
        .env("INSPAN_TEST_PUSH_HOME", dir.path());
    if let Some(key) = blocked_by {
        cmd.env(key, "1").env("INSPAN_TEST_REFUSAL", "1");
    }
    let out = cmd.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
}

#[cfg(unix)]
#[tokio::test]
async fn an_owner_push_checks_the_login_and_never_retries_a_lost_reply() {
    use std::fs;
    let Some(home) = std::env::var_os("INSPAN_TEST_PUSH_HOME") else {
        for key in [None, Some("T3CODE_THREAD_ID"), Some("INSPAN_REQUIRE_GITHUB_APP"), Some("GH_TOKEN")] {
            run_push_fixture(key);
        }
        return;
    };
    let home = std::path::PathBuf::from(home);
    assert_eq!(std::env::var_os("PATH").unwrap(), home.join("bin"));
    assert_eq!(std::env::var_os("HOME").unwrap(), home);
    let root = home.join("source");
    fs::create_dir(&root).unwrap();
    let mut input = push_candidate(&root);
    let remote = home.join("remote.git");
    git(&home, &["init", "-q", "--bare", "--template=", "-b", "trunk", "remote.git"]);
    git(&root, &["push", "-q", remote.to_str().unwrap(), "HEAD^:refs/heads/trunk", "HEAD^:refs/heads/ci/board"]);
    let tip = || git(&remote, &["rev-parse", "refs/heads/ci/board"]);
    let s = start(H::new()).await;
    project(&s, root.to_str().unwrap());
    let mut other = input.clone();
    let blocked = std::env::var_os("INSPAN_TEST_REFUSAL").is_some();
    if !blocked {
        other["login"] = json!("someone-else");
    }
    let first = s.h.wf(WORKER, "exception", other).await;
    let stopped = decide(&s, &only_card(&s).await, "push").await.json::<Value>().await.unwrap();
    assert_eq!(stopped["status"], "stopped", "{stopped}");
    let reason = stopped["detail"].as_str().unwrap();
    assert!(reason.contains("login"));
    assert!(s.h.last_message().contains(reason));
    assert_eq!(take(&s.h, &first).await["detail"], reason);
    assert_eq!(tip(), input["before"]);
    assert!(!home.join("updates").exists());
    if blocked {
        assert!(!home.join("checks").exists());
        return;
    }

    let req = s.h.wf(WORKER, "exception", input.clone()).await;
    let card = only_card(&s).await;
    let gate = inspan::fake::Gate::new();
    s.h.fake.fault(inspan::fake::Rule::on("t3_thread_read").target(WORKER).call(2).gate(&gate));
    let (attempt, ()) = tokio::join!(decide(&s, &card, "push"), async {
        tokio::time::timeout(std::time::Duration::from_secs(10), gate.arrived()).await.unwrap();
        assert_eq!(take(&s.h, &req).await["status"], "pushing");
        assert!(!decide(&s, &card, "push").await.status().is_success());
        s.h.peer().store.board_session_revoke_all(T0).unwrap();
        gate.release();
    });
    let stopped = attempt.json::<Value>().await.unwrap();
    assert_eq!(stopped["status"], "stopped", "{stopped}");
    assert!(stopped["detail"].as_str().unwrap().contains("approval"));
    assert_eq!(tip(), input["before"]);
    assert!(!home.join("updates").exists());
    assert_eq!(take(&s.h, &req).await["status"], "stopped");

    let req = s.h.wf(WORKER, "exception", input.clone()).await;
    let card = only_card(&s).await;
    let gate = inspan::fake::Gate::new();
    s.h.fake.fault(inspan::fake::Rule::on("t3_thread_read").target(WORKER).call(2).gate(&gate));
    let (attempt, ()) = tokio::join!(decide(&s, &card, "push"), async {
        tokio::time::timeout(std::time::Duration::from_secs(10), gate.arrived()).await.unwrap();
        git(&remote, &["symbolic-ref", "HEAD", "refs/heads/ci/board"]);
        gate.release();
    });
    let result = attempt.json::<Value>().await.unwrap();
    assert_eq!(result["status"], "stopped", "{result}");
    assert!(result["detail"].as_str().unwrap().contains("default"));
    assert_eq!(tip(), input["before"]);
    assert!(!home.join("updates").exists());
    assert_eq!(take(&s.h, &req).await["status"], "stopped");
    git(&remote, &["symbolic-ref", "HEAD", "refs/heads/trunk"]);

    for status in ["pushed", "unconfirmed"] {
        if status == "unconfirmed" {
            fs::write(home.join("lost"), "").unwrap();
            input["before"] = input["head"].clone();
            git(&root, &["commit", "-q", "--allow-empty", "-m", "next"]);
            input["head"] = json!(git(&root, &["rev-parse", "HEAD"]));
        }
        let req = s.h.wf(WORKER, "exception", input.clone()).await;
        let card = only_card(&s).await;
        let out = decide(&s, &card, "push").await.json::<Value>().await.unwrap();
        assert_eq!(out["status"], status, "{out}");
        assert_eq!(out["request"], req["request"]);
        assert_eq!(tip(), input["head"]);
        assert!(!decide(&s, &card, "push").await.status().is_success());
        assert_eq!(take(&s.h, &req).await["status"], status);
        assert_eq!(take(&s.h, &req).await["status"], status);
    }
    s.h.app.wf.tick().await.unwrap();
    assert_eq!(fs::read_to_string(home.join("updates")).unwrap(), "push\npush\n");
    assert_eq!(s.h.sent().len(), 5);
    let feed = s.get("/api/state").await["feed"].clone();
    let latest = feed[0]["head"].as_str().unwrap();
    for event in [&feed[0], &feed[1]] {
        assert_eq!(event["project"]["id"], "widgets");
        assert_eq!(event["repo"], "acme/widgets");
    }
    for key in ["widgets", "acme/widgets"] {
        let filter = inspan::contexts::ProjectFilter::new(vec![key.into()], []);
        let selected = s.h.app.wf.feed_in(2, Some(&filter)).unwrap();
        assert_eq!(&selected, &feed.as_array().unwrap()[..2]);
    }
    assert!(
        latest.contains("unconfirmed") && latest.contains("acme/widgets") && latest.contains("ci/board"),
        "{latest}"
    );

    fs::remove_file(home.join("lost")).unwrap();
    input["before"] = input["head"].clone();
    git(&root, &["commit", "-q", "--allow-empty", "-m", "storage outage"]);
    input["head"] = json!(git(&root, &["rev-parse", "HEAD"]));
    let req = s.h.wf(WORKER, "exception", input.clone()).await;
    let card = only_card(&s).await;
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_push_result BEFORE UPDATE ON waiting
        WHEN json_extract(NEW.data, '$.decision') = 'pushed'
        BEGIN SELECT RAISE(FAIL, 'cannot store result'); END;",
    )
    .unwrap();
    let uncertain = decide(&s, &card, "push").await.json::<Value>().await.unwrap();
    assert_eq!(uncertain["status"], "unconfirmed", "{uncertain}");
    assert_eq!(tip(), input["head"]);
    assert!(!decide(&s, &card, "push").await.status().is_success());
    assert_eq!(take(&s.h, &req).await["status"], "pushing");
    assert!(s.get("/api/state").await["feed"][0]["head"].as_str().unwrap().contains("in progress"));
    db.execute_batch("DROP TRIGGER fail_push_result").unwrap();
    s.h.clock.advance_minutes(6);
    s.h.app.wf.tick().await.unwrap();
    assert_eq!(take(&s.h, &req).await["status"], "unconfirmed");
    assert!(s.get("/api/state").await["feed"][0]["head"].as_str().unwrap().contains("unconfirmed"));
    assert_eq!(fs::read_to_string(home.join("updates")).unwrap(), "push\npush\npush\n");
}
