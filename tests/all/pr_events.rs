use crate::common::*;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::{Failure, Rule, base_ref, check_run, github_pr, project, pull_request, review_threads, thread};
use serde_json::{Value, json};

const REPO: &str = "acme/widgets";
const HEAD: &str = "1111111111111111111111111111111111111111";
const MOVED: &str = "2222222222222222222222222222222222222222";
const PUBLISHING: &str = "Publishing: pr skill; passes: none configured";
const GOOD: &str = "## Summary\n\n```text\nwf.pr\n  opened\n```\n\n## Evidence\n\n- **Before:** none\n  **After:** green\n\n\
## Merge Danger\n\n**Door:** two-way\n\n**Blast Radius:** board\n\n## Compatibility\n\nNone\n\nRefs #41\n";

fn pending_check(name: &str) -> Value {
    json!({"__typename": "CheckRun", "name": name, "status": "IN_PROGRESS", "conclusion": null})
}

fn setup(config: Value) -> H {
    let h = H::new();
    let home = h.dir.path().join("home");
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for skill in ["deploy", "verify", "publish"] {
        let d = home.join(".claude/skills").join(skill);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("SKILL.md"), format!("---\nname: {skill}\ndescription: test\n---\n\nBody.\n")).unwrap();
    }
    let p = home.join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, config.to_string()).unwrap();
    h.fake.set_projects(vec![project("proj:widgets", &repo.to_string_lossy())]);
    let mut th = thread(WORKER, "idle", T0);
    th["projectId"] = json!("proj:widgets");
    h.fake.put(th);
    h
}

fn merge_and_deploy() -> Value {
    json!({"delivery": {"steps": [
        {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
        {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "pr"},
        {"id": "publish", "skill": "publish", "gate": "chain", "scope": "ticket"}
    ]}})
}

async fn ticket_and_worker(h: &H, part: &str, pr: Option<Value>) {
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let mut args =
        json!({"role": "worker", "label": format!("#41 PR {part}"), "issue": "acme/widgets#41", "part": part});
    if let Some(pr) = pr {
        args["pr"] = pr;
    }
    h.wf(TICKET, "openChild", args).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": format!("#41 PR {part}"), "role": "worker"})).await;
}

fn pr_format() -> Value {
    json!({"format": "pr", "sections": {"Compatibility": []}})
}

fn open_pr(h: &H, head: &str, body: &str, files: &[&str]) {
    let mut pr = github_pr(head, "CLEAN", false);
    pr["body"] = json!(body);
    let nodes: Vec<Value> = files.iter().map(|f| json!({"path": f})).collect();
    pr["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": nodes});
    h.github.set_pr(REPO, 7, pr);
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
}

async fn pr_event(h: &H, args: Value) -> Value {
    h.wf(WORKER, "pr", args).await
}

fn opened(head: &str) -> Value {
    json!({"event": "opened", "repo": REPO, "pr": 7, "head": head, "publishing": PUBLISHING, "checks": "pending"})
}

fn ready(head: &str) -> Value {
    json!({"event": "ready", "repo": REPO, "pr": 7, "head": head})
}

fn to(h: &H, thread: &str) -> Vec<String> {
    h.sent().into_iter().filter(|s| s["threadId"] == thread).map(|s| s["message"].as_str().unwrap().into()).collect()
}

fn cards(h: &H) -> Vec<Value> {
    h.app.wf.cards().unwrap().into_iter().map(|c| serde_json::to_value(c).unwrap()).collect()
}

async fn card_body(h: &H, card: &Value) -> String {
    let shown = h.wf(TICKET, "show", json!({"handle": card["handle"]})).await;
    shown["body"].as_str().unwrap().to_string()
}

fn gate_of(h: &H, child: &str) -> Option<String> {
    h.app.store.link_get(child).unwrap().unwrap().gate
}

async fn digest(h: &H) -> Vec<String> {
    h.wf(WORKER, "send", json!({"kind": "event", "body": "wake the ticket"})).await;
    let woke = to(h, TICKET);
    let last = woke.last().expect("a ticket wake");
    let notes = last.split_once("Notes since your last wake").map(|(_, d)| d).unwrap_or_default();
    notes.lines().filter(|l| l.starts_with("- handled for you")).map(String::from).collect()
}

#[tokio::test]
async fn a_well_formed_opened_pr_is_checked_without_a_ticket_turn() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, opened(HEAD)).await;

    assert_eq!(r["status"], "open", "{r}");
    assert!(to(&h, TICKET).is_empty(), "opened must not wake the ticket");
    let feed = h.app.wf.feed(20).unwrap();
    assert!(feed.iter().any(|m| m["head"].as_str().unwrap().starts_with("PR 1/2 opened: #7")), "{feed:?}");
    let handled = digest(&h).await;
    assert_eq!(handled.len(), 1, "{handled:?}");
    assert!(handled[0].contains("#41 PR 1/2 opened https://github.com/acme/widgets/pull/7 at head 1111111"));
    assert!(handled[0].contains("checked its description and Publishing line"), "{}", handled[0]);
}

#[tokio::test]
async fn an_opened_pr_is_the_quiet_tickets_latest_activity_before_any_ticket_turn() {
    let h = setup(merge_and_deploy());
    h.clock.set(&at(0));
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    h.wf(TICKET, "send", json!({"kind": "note", "body": "Splitting the work in two"})).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let row = |h: &H| {
        let tree = h.app.wf.tree().unwrap();
        let t = tree.iter().find(|t| t["label"] == "widgets#41").unwrap().clone();
        (t["latest"].clone(), t["last"]["head"].clone())
    };

    h.clock.set(&at(18));
    assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
    let (latest, last) = row(&h);
    assert_eq!(
        [&latest["role"], &latest["label"], &latest["thread"], &latest["kind"], &latest["iso"]],
        [&json!("worker"), &json!("#41 PR 1/2"), &json!(WORKER), &json!("event"), &json!(at(18))],
        "{latest}"
    );
    let head = latest["head"].as_str().unwrap();
    assert!(head.starts_with("PR 1/2 opened: #7 https://github.com/acme/widgets/pull/7"), "{head}");
    assert_eq!(last, "Splitting the work in two", "the ticket's own last message stays");
    assert!(to(&h, TICKET).is_empty(), "the row moved without waking the ticket");

    h.clock.set(&at(25));
    assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
    assert_eq!(row(&h), (latest, last), "a replay of the same report leaves the row as it was");
    assert_eq!(opened_events(&h), 1, "a replay records no second event");
    assert!(to(&h, TICKET).is_empty(), "a replay wakes the ticket no more than the first report");
}

fn opened_events(h: &H) -> usize {
    h.app.wf.feed(50).unwrap().iter().filter(|m| m["head"].as_str().unwrap().starts_with("PR 1/2 opened")).count()
}

#[tokio::test]
async fn an_opened_replay_github_cannot_read_keeps_the_earlier_check() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let first = pr_event(&h, opened(HEAD)).await;
    assert_eq!(first["status"], "open", "{first}");
    h.github.fault(Rule::on("read").fail(Failure::refused("something went wrong")));

    let replay = pr_event(&h, opened(HEAD)).await;

    assert_eq!((&replay["status"], &replay["handle"]), (&json!("open"), &first["handle"]), "{replay}");
    assert!(replay["detail"].as_str().unwrap().contains("could not read acme/widgets#7 on GitHub"), "{replay}");
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    assert_eq!(opened_events(&h), 1);
}

#[tokio::test]
async fn an_opened_replay_github_cannot_read_after_a_rewrite_request_goes_to_the_ticket() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, "## Summary\n\nno fence here\n", &["src/lib.rs"]);
    assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "rewrite");
    h.github.fault(Rule::on("read").fail(Failure::refused("something went wrong")));

    let replay = pr_event(&h, opened(HEAD)).await;

    assert_eq!(replay["status"], "ticket", "{replay}");
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("could not read acme/widgets#7 on GitHub"), "{}", woke[0]);
}

#[tokio::test]
async fn an_opened_replay_after_adoption_records_no_second_event() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let first = pr_event(&h, opened(HEAD)).await;
    assert_eq!(first["status"], "open", "{first}");
    let heir = "mcp:heir";
    h.fake.put(thread(heir, "idle", T0));
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 heir", "role": "ticket"})).await;
    h.wf(heir, "adopt", json!({"from": TICKET})).await;

    let replay = pr_event(&h, opened(HEAD)).await;

    assert_eq!((&replay["status"], &replay["handle"]), (&json!("open"), &first["handle"]), "{replay}");
    assert_eq!(opened_events(&h), 1);
    let tree = h.app.wf.tree().unwrap();
    let row = tree.iter().find(|t| t["label"] == "widgets#41 heir").unwrap();
    assert_eq!(row["latest"]["handle"], first["handle"], "{}", row["latest"]);
}

#[tokio::test]
async fn an_opened_replay_after_adoption_of_a_link_from_before_cutoffs_records_no_second_event() {
    let h = setup(merge_and_deploy());
    h.clock.set(&at(0));
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    let mut legacy = h.app.store.link_get(WORKER).unwrap().unwrap();
    legacy.opened_seq = None;
    h.app.store.link_save(&legacy).unwrap();
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let first = pr_event(&h, opened(HEAD)).await;
    assert_eq!(first["status"], "open", "{first}");
    let heir = "mcp:heir";
    h.fake.put(thread(heir, "idle", T0));
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 heir", "role": "ticket"})).await;
    h.wf(heir, "adopt", json!({"from": TICKET})).await;
    h.clock.set(&at(25));

    let replay = pr_event(&h, opened(HEAD)).await;

    assert_eq!((&replay["status"], &replay["handle"]), (&json!("open"), &first["handle"]), "{replay}");
    assert_eq!(opened_events(&h), 1);
    let tree = h.app.wf.tree().unwrap();
    let row = tree.iter().find(|t| t["label"] == "widgets#41 heir").unwrap();
    assert_eq!(row["latest"]["handle"], first["handle"], "{}", row["latest"]);
}

#[tokio::test]
async fn two_overlapping_opened_reports_for_one_head_both_answer_open() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_delay(std::time::Duration::from_millis(150));

    let (a, b) = tokio::join!(pr_event(&h, opened(HEAD)), pr_event(&h, opened(HEAD)));

    assert_eq!((&a["status"], &b["status"]), (&json!("open"), &json!("open")), "{a} {b}");
    assert_eq!(a["handle"], b["handle"]);
    assert_eq!(opened_events(&h), 1);
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
}

#[tokio::test]
async fn an_opened_pr_missing_sections_gets_the_rewrite_request() {
    let h = setup(json!({"passes": ["deploy"]}));
    ticket_and_worker(
        &h,
        "1/1",
        Some(json!({"format": "pr", "sections": {"Compatibility": []}, "passes": ["verify"]})),
    )
    .await;
    let body = "## Summary\n\nno fence here\n\n## Evidence\n\n**Before:** red\n";
    open_pr(&h, HEAD, body, &["src/lib.rs"]);

    let r = pr_event(&h, opened(HEAD)).await;

    assert_eq!(r["status"], "rewrite", "{r}");
    assert_eq!(
        r["missing"],
        json!([
            "the deploy pass on the Publishing line",
            "the verify pass on the Publishing line",
            "the Compatibility heading",
            "\"After:\" under Evidence",
            "the Merge Danger heading",
            "a fenced block under Summary",
            "a \"Refs #41\" line"
        ])
    );
    let message = r["message"].as_str().unwrap();
    assert!(
        message.starts_with(
            "Rewrite #7's description through the Publishing section of the inspan-worker procedure: the deploy pass on"
        ),
        "{message}"
    );
    assert!(to(&h, TICKET).is_empty());
    let handled = digest(&h).await;
    assert!(
        handled[0].contains("(m1); inspan sent the worker the rewrite request, as it is missing the deploy pass"),
        "{handled:?}"
    );

    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let publishing = "Publishing: pr skill; passes: deploy ok, verify ok";
    let again =
        pr_event(&h, json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "publishing": publishing})).await;
    assert_eq!(again["status"], "open", "{again}");
}

#[tokio::test]
async fn opened_without_a_pr_format_still_wakes_the_ticket() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/1", None).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, opened(HEAD)).await;

    assert_eq!(r["status"], "ticket");
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1);
    assert!(woke[0].contains("PR 1/1 opened: #7 https://github.com/acme/widgets/pull/7, head 1111111"), "{}", woke[0]);
    assert!(woke[0].contains("Publishing: pr skill"), "{}", woke[0]);
    assert!(woke[0].contains("Checks: pending"), "{}", woke[0]);
    assert!(woke[0].contains("inspan left this to the ticket: the ticket's wf.openChild gave no PR format"));
}

#[tokio::test]
async fn ready_opens_the_merge_card_with_the_delivery_chain() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(&HEAD[..7])).await;

    assert_eq!(r["status"], "gated", "{r}");
    assert_eq!(r["options"], json!(["merge and deploy", "merge"]));
    assert!(to(&h, TICKET).is_empty(), "ready must not wake the ticket");
    let open = cards(&h);
    assert_eq!(open.len(), 1);
    let card = &open[0];
    assert_eq!(card["kind"], "gate");
    assert_eq!(card["ticket"], TICKET);
    assert_eq!(card["label"], "widgets#41");
    assert!(card.get("worker").is_none(), "the merge card is the ticket's own gate");
    assert_eq!(card["options"], json!(["merge and deploy", "merge"]));
    let text = card["text"].as_str().unwrap();
    assert!(
        text.starts_with(
            "merge #7 at head 1111111: reply \"merge and deploy\" to merge and then run deploy, \
             or \"merge\" to merge only, or review it first, here: https://github.com/acme/widgets/pull/7"
        ),
        "{text}"
    );
    let body = card_body(&h, card).await;
    assert!(body.starts_with("**ACTION NEEDED:** merge #7 at head 1111111: reply"), "{body}");
    assert!(body.contains(&format!("Every check passed at head {HEAD}.")), "{body}");
    assert!(body.contains("Later stages open their own gate: publish."), "{body}");
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));
    assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));
    h.tick(200).await;
    assert!(h.sent().is_empty(), "neither thread is nudged while the merge card waits: {:?}", h.sent());

    let id = card["id"].as_str().unwrap();
    h.app.wf.answer(id, "merge and deploy").await.unwrap();
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "the user's answer reaches the ticket");
    assert!(woke[0].contains("The user says \"merge and deploy\""), "{}", woke[0]);
    assert!(woke[0].contains("- handled for you"), "{}", woke[0]);
    assert!(woke[0].contains(&format!("opened merge card {id} with \"merge and deploy\", \"merge\"")), "{}", woke[0]);
}

#[tokio::test]
async fn a_merge_card_keeps_its_sending_worker_after_a_pool_move() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    let id = &h.app.wf.cards().unwrap()[0].id;
    assert_eq!(h.app.wf.card_context(id).await.unwrap()["thread"], WORKER);

    crate::relay::rebind(&h, WORKER, "mcp:fork", None);
    assert_eq!(h.app.wf.card_context(id).await.unwrap()["thread"], WORKER);
}

#[tokio::test]
async fn the_last_pr_chains_into_ticket_stages_and_stops_at_a_manual_one() {
    let h = setup(json!({"delivery": {"steps": [
        {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
        {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "pr"},
        {"id": "publish", "skill": "publish", "gate": "chain", "scope": "ticket"},
        {"id": "signoff", "kind": "manual", "prompt": "sign it off", "gate": "chain", "scope": "ticket"},
        {"id": "verify", "skill": "verify", "gate": "chain", "scope": "ticket"}
    ]}}));
    ticket_and_worker(&h, "2/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["options"], json!(["merge, deploy and publish", "merge and deploy", "merge"]), "{r}");
    assert!(r.get("warning").is_none(), "inspan's own delivery answers never warn: {r}");
    let card = cards(&h).remove(0);
    let text = card["text"].as_str().unwrap().to_string();
    assert!(text.contains("\"merge, deploy and publish\" to merge and then run deploy and publish"), "{text}");
    let body = card_body(&h, &card).await;
    assert!(body.contains("Later stages open their own gate: signoff, verify."), "{body}");
}

#[tokio::test]
async fn ready_drops_stages_whose_paths_miss_and_keeps_to_the_option_limits() {
    let long = "a-stage-with-a-name-long-enough-to-pass-the-limit";
    let mut steps = vec![
        json!({"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"}),
        json!({"id": "docs", "skill": "publish", "gate": "chain", "scope": "pr", "paths": ["docs/**"]}),
    ];
    for i in 1..=8 {
        steps.push(json!({"id": format!("s{i}"), "skill": "deploy", "gate": "chain", "scope": "pr"}));
    }
    steps.push(json!({"id": long, "skill": "deploy", "gate": "chain", "scope": "pr"}));
    let h = setup(json!({"delivery": {"steps": steps}}));
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    let options: Vec<String> = serde_json::from_value(r["options"].clone()).unwrap();
    assert_eq!(options.len(), 8, "{options:?}");
    assert_eq!(options.last().map(String::as_str), Some("merge"));
    assert_eq!(options[0], "merge, s1, s2, s3, s4, s5, s6 and s7");
    assert!(options.iter().all(|o| o.chars().count() <= 60 && !o.contains("docs")), "{options:?}");
    let card = cards(&h).remove(0);
    let text = card["text"].as_str().unwrap().to_string();
    assert!(text.contains("to merge and then run the stages each answer names, or review it first"), "{text}");
    let body = card_body(&h, &card).await;
    assert!(body.contains("Skipped for this PR: docs (no changed file matches its paths)."), "{body}");
}

#[tokio::test]
async fn a_blocked_merge_state_names_the_blocker_on_the_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "BLOCKED", "reviewDecision": "CHANGES_REQUESTED"}));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    assert_eq!(r["options"], json!(["merge and deploy", "merge"]));
    let text = cards(&h)[0]["text"].as_str().unwrap().to_string();
    assert!(
        text.starts_with(
            "merge #7 at head 1111111 (GitHub blocks it: merge state BLOCKED, review decision \
             CHANGES_REQUESTED; an admin can merge it over the block on GitHub, and the board picks that up): reply"
        ),
        "{text}"
    );
    assert!(to(&h, TICKET).is_empty());
}

fn change_request(login: &str, commit: &str) -> Value {
    json!({"state": "CHANGES_REQUESTED", "author": {"login": login}, "commit": {"oid": commit}})
}

fn blocked_by(h: &H, reviews: Value) {
    h.github.update_pr(
        REPO,
        7,
        json!({"mergeStateStatus": "BLOCKED", "reviewDecision": "CHANGES_REQUESTED",
               "latestOpinionatedReviews": {"nodes": reviews}}),
    );
}

#[tokio::test]
async fn a_change_request_on_the_head_is_named_on_the_card_as_the_current_head() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    blocked_by(
        &h,
        json!([change_request("coderabbitai", HEAD),
               {"state": "APPROVED", "author": {"login": "alice"}, "commit": {"oid": MOVED}}]),
    );

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    let text = cards(&h)[0]["text"].as_str().unwrap().to_string();
    assert!(
        text.contains(
            "(GitHub blocks it: merge state BLOCKED, review decision CHANGES_REQUESTED, \
             with changes requested by coderabbitai at the current head 1111111; an admin can merge"
        ),
        "{text}"
    );
    assert!(!text.contains("earlier head"), "{text}");
    assert!(!text.contains("alice"), "{text}");
}

#[tokio::test]
async fn a_change_request_on_an_earlier_commit_is_named_on_the_card_as_an_earlier_head() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    blocked_by(&h, json!([change_request("coderabbitai", MOVED), change_request("alice", HEAD)]));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    let text = cards(&h)[0]["text"].as_str().unwrap().to_string();
    assert!(
        text.contains(
            "review decision CHANGES_REQUESTED, with changes requested by coderabbitai at earlier head 2222222 \
             and by alice at the current head 1111111; an admin can merge"
        ),
        "{text}"
    );
}

#[tokio::test]
async fn with_no_required_checks_a_running_coderabbit_check_holds_the_merge_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(
        REPO,
        7,
        json!([check_run("DCO", "SUCCESS"), check_run("check", "SUCCESS"), pending_check("CodeRabbit")]),
    );

    let r = pr_event(&h, ready(HEAD)).await;
    assert_eq!(r["status"], "waiting", "{r}");
    assert_eq!(r["pending"], "checks still running: CodeRabbit");
    assert!(cards(&h).is_empty(), "no merge card while CodeRabbit reviews the head");
    assert_eq!(gate_of(&h, TICKET), None);

    h.app.wf.reconcile().await.unwrap();
    assert!(cards(&h).is_empty(), "still reviewing: no card yet");

    h.github.set_checks(
        REPO,
        7,
        json!([check_run("DCO", "SUCCESS"), check_run("check", "SUCCESS"), check_run("CodeRabbit", "SUCCESS")]),
    );
    h.app.wf.reconcile().await.unwrap();
    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0]["text"].as_str().unwrap().starts_with("merge #7 at head 1111111"), "{open:?}");
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));
}

fn required_passed_and(extra: Value) -> Value {
    json!([check_run("DCO", "SUCCESS"), check_run("check", "SUCCESS"), extra])
}

#[tokio::test]
async fn a_running_check_the_base_does_not_require_holds_no_merge_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.require_checks(REPO, &["check", "DCO"]);
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNSTABLE"}));
    h.github.set_checks(REPO, 7, required_passed_and(pending_check("mutants")));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    assert_eq!(r["advisory"], json!(["mutants (IN_PROGRESS)"]));
    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    let body = card_body(&h, &open[0]).await;
    assert!(
        body.contains(&format!(
            "Every required check passed at head {HEAD}. Not required, so not waited on: mutants (IN_PROGRESS)."
        )),
        "{body}"
    );
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));
}

#[tokio::test]
async fn a_failed_check_the_base_does_not_require_is_named_but_holds_nothing() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.require_checks(REPO, &["check", "DCO"]);
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNSTABLE"}));
    h.github.set_checks(REPO, 7, required_passed_and(check_run("mutants", "FAILURE")));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    assert_eq!(r["advisory"], json!(["mutants (FAILURE)"]));
    assert!(to(&h, WORKER).is_empty(), "an advisory failure is not sent back to the worker");
}

#[tokio::test]
async fn a_running_required_check_holds_the_merge_card_while_an_advisory_one_does_not() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.require_checks(REPO, &["check", "DCO"]);
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "BLOCKED"}));
    h.github.set_checks(
        REPO,
        7,
        json!([check_run("DCO", "SUCCESS"), pending_check("check"), pending_check("mutants")]),
    );

    let r = pr_event(&h, ready(HEAD)).await;
    assert_eq!(r["status"], "waiting", "{r}");
    assert_eq!(r["pending"], "checks still running: check");
    h.app.wf.reconcile().await.unwrap();
    assert!(cards(&h).is_empty(), "the required check still runs: no card yet");

    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNSTABLE"}));
    h.github.set_checks(REPO, 7, required_passed_and(pending_check("mutants")));
    h.app.wf.reconcile().await.unwrap();

    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0]["text"].as_str().unwrap().starts_with("merge #7 at head 1111111"), "{open:?}");
    assert!(card_body(&h, &open[0]).await.contains("Not required, so not waited on: mutants (IN_PROGRESS)."));
}

#[tokio::test]
async fn a_failing_check_goes_back_to_the_worker() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE")]));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "failing");
    assert_eq!(r["checks"], "test (FAILURE)");
    assert!(cards(&h).is_empty());
    assert!(to(&h, TICKET).is_empty());
    let handled = digest(&h).await;
    assert!(handled[0].contains("a check failed: test (FAILURE); inspan sent it back to the worker"), "{handled:?}");
}

#[tokio::test]
async fn a_pending_check_waits_and_reconcile_opens_the_card_when_it_passes() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));

    let r = pr_event(&h, ready(HEAD)).await;
    assert_eq!(r["status"], "waiting", "{r}");
    assert_eq!(r["pending"], "checks still running: test");
    assert!(cards(&h).is_empty());

    h.app.wf.reconcile().await.unwrap();
    assert!(cards(&h).is_empty(), "still pending: no card yet");

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0]["options"], json!(["merge and deploy", "merge"]));
    assert!(to(&h, TICKET).is_empty(), "the card opens with no ticket turn");
    assert!(to(&h, WORKER).is_empty());
}

#[tokio::test]
async fn a_pending_check_that_fails_later_comes_back_to_the_worker() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    pr_event(&h, ready(HEAD)).await;

    h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE")]));
    h.app.wf.reconcile().await.unwrap();

    assert!(cards(&h).is_empty());
    let back = to(&h, WORKER);
    assert_eq!(back.len(), 1, "{back:?}");
    assert!(back[0].starts_with("[inspan reply from=inspan msg="), "{}", back[0]);
    assert!(
        back[0].contains("A check failed on https://github.com/acme/widgets/pull/7 at head 1111111: test (FAILURE)")
    );
    assert!(to(&h, TICKET).is_empty());
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(to(&h, WORKER).len(), 1, "one reply per failure");
}

#[tokio::test]
async fn updated_drops_the_merge_card_for_the_old_head_without_a_ticket_turn() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let card = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));

    let r =
        pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED, "body": "fixed a review nit"}))
            .await;

    assert_eq!(r["status"], "recorded");
    assert_eq!(r["dropped"], json!([card]));
    assert!(cards(&h).is_empty());
    assert_eq!(gate_of(&h, TICKET), None);
    assert_eq!(gate_of(&h, WORKER), None);
    assert!(to(&h, TICKET).is_empty(), "updated must not wake the ticket");
    let handled = digest(&h).await;
    let moved = handled.iter().find(|l| l.contains("to head 2222222")).expect("an updated line");
    assert!(moved.contains(": fixed a review nit"), "{moved}");
    assert!(moved.contains(&format!("inspan dropped merge card {card} for the old head")), "{moved}");
}

#[tokio::test]
async fn ready_at_a_stale_head_is_refused() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, MOVED, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "refused");
    assert!(r["reason"].as_str().unwrap().contains("the head moved"), "{r}");
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn a_ticket_under_an_overseer_gets_ready_as_its_merge_gate() {
    let h = setup(merge_and_deploy());
    h.wf(BOSS, "init", json!({"role": "overseer"})).await;
    h.wf(TICKET, "join", json!({"parent": BOSS, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 1/1", "part": "1/1", "pr": pr_format()})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "ticket");
    assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1);
    assert!(woke[0].starts_with("[inspan gate from=\"#41 PR 1/1\" msg="), "{}", woke[0]);
    assert!(woke[0].contains("gate=merge]"), "{}", woke[0]);
    assert!(
        woke[0].contains("PR 1/1 ready to merge: #7, head 1111111111111111111111111111111111111111, checks passed")
    );
    assert!(woke[0].contains("the ticket reports to an overseer thread"), "{}", woke[0]);
}

#[tokio::test]
async fn relay_off_and_merge_only_keep_the_ticket_path() {
    let mut config = Config::default();
    config.roles.entry("ticket".into()).or_default().children.entry("worker".into()).or_default().relay = Some(false);
    let h = H::build(Vec::new(), config);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let r = pr_event(&h, ready(HEAD)).await;
    assert_eq!(r["status"], "ticket");
    assert!(r["why"].as_str().unwrap().contains("relay is off"), "{r}");

    let h = setup(merge_and_deploy());
    let fix = json!({"format": "pr", "mergeOnly": true});
    ticket_and_worker(&h, "1/1", Some(fix)).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let r = pr_event(&h, ready(HEAD)).await;
    assert_eq!(r["status"], "ticket");
    assert!(r["why"].as_str().unwrap().contains("targeted fix PR"), "{r}");
    assert!(cards(&h).is_empty());
    assert_eq!(to(&h, TICKET).len(), 1);
}

#[tokio::test]
async fn a_delivery_slot_with_no_builtin_merge_keeps_the_ticket_path() {
    let h = setup(json!({"delivery": {"steps": [{"id": "ship", "skill": "deploy", "gate": "always", "scope": "pr"}]}}));
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "ticket", "{r}");
    assert!(r["why"].as_str().unwrap().contains("no builtin merge stage"), "{r}");
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn a_second_pr_from_one_worker_goes_to_the_ticket() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    pr_event(&h, opened(HEAD)).await;

    let r =
        pr_event(&h, json!({"event": "opened", "repo": REPO, "pr": 9, "head": MOVED, "publishing": PUBLISHING})).await;

    assert_eq!(r["status"], "ticket");
    assert!(r["why"].as_str().unwrap().contains("follow-up PR"), "{r}");
}

#[tokio::test]
async fn bad_pr_events_are_refused() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    let err = h.wf_err(WORKER, "pr", json!({"event": "merged", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert!(err.contains("event must be opened, updated or ready"), "{err}");
    let err = h.wf_err(WORKER, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert!(err.contains("opened needs publishing"), "{err}");
    let err = h.wf_err(WORKER, "pr", json!({"event": "ready", "repo": REPO, "pr": 7, "head": "xyz"})).await;
    assert!(err.contains("head must be the head commit SHA"), "{err}");
    let err = h.wf_err(TICKET, "openChild", json!({"role": "worker", "label": "x", "pr": {"format": " "}})).await;
    assert!(err.contains("pr.format must name"), "{err}");
}

#[tokio::test]
async fn a_push_seen_by_reconcile_drops_the_unanswered_card_without_a_generic_one() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    pr_event(&h, ready(HEAD)).await;
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));

    h.app.wf.reconcile().await.unwrap();

    assert!(cards(&h).is_empty(), "no merge card for an unverified head: {:?}", cards(&h));
    assert_eq!(gate_of(&h, TICKET), None);
    assert!(to(&h, TICKET).is_empty());
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await;
    let r = pr_event(&h, ready(MOVED)).await;
    assert_eq!(r["status"], "gated", "{r}");
    assert_eq!(r["options"], json!(["merge and deploy", "merge"]));
}

#[tokio::test]
async fn a_waiting_pr_that_falls_back_to_the_ticket_tells_it_once() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    pr_event(&h, ready(HEAD)).await;
    h.github.set_checks(REPO, 7, json!([]));

    h.app.wf.reconcile().await.unwrap();
    h.app.wf.reconcile().await.unwrap();

    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("cannot verify the checks"), "{}", woke[0]);
}

#[tokio::test]
async fn refs_must_name_the_issue_outside_a_code_fence() {
    let h = setup(json!({}));
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    let wrong = GOOD.replace("Refs #41\n", "Refs other/repo#41\n\n```text\nRefs #41\n```\n");
    open_pr(&h, HEAD, &wrong, &["src/lib.rs"]);
    let r = pr_event(&h, opened(HEAD)).await;
    assert_eq!(r["missing"], json!(["a \"Refs #41\" line"]), "{r}");

    open_pr(&h, HEAD, &GOOD.replace("Refs #41", "Refs https://github.com/acme/widgets/issues/41."), &["src/lib.rs"]);
    assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
}

#[tokio::test]
async fn a_stale_ready_leaves_the_newer_waiting_head_alone() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, MOVED, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(MOVED)).await["status"], "waiting");

    let stale = pr_event(&h, ready(HEAD)).await;
    assert_eq!(stale["status"], "refused", "{stale}");

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    let open = cards(&h);
    assert_eq!(open.len(), 1, "the newer head still gets its card: {open:?}");
    assert!(open[0]["text"].as_str().unwrap().contains("at head 2222222"), "{}", open[0]["text"]);
}

#[tokio::test]
async fn a_refs_line_inside_a_longer_fence_does_not_count() {
    let h = setup(json!({}));
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    let body = GOOD.replace("Refs #41\n", "````markdown\n```\nRefs #41\n````\n");
    open_pr(&h, HEAD, &body, &["src/lib.rs"]);
    let r = pr_event(&h, opened(HEAD)).await;
    assert_eq!(r["missing"], json!(["a \"Refs #41\" line"]), "{r}");
}

#[tokio::test]
async fn an_update_during_a_ready_check_wins_over_the_older_head() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.fake.set_delay(std::time::Duration::from_millis(300));
    let update = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await
    };

    let (r, u) = tokio::join!(pr_event(&h, ready(HEAD)), update);

    assert_eq!(u["status"], "recorded", "{u}");
    assert_eq!(r["status"], "superseded", "{r}");
    assert!(cards(&h).is_empty(), "no card for the older head: {:?}", cards(&h));
    let pr = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
    assert_eq!(pr.head, MOVED);
}

#[tokio::test]
async fn a_targeted_fix_with_no_pr_format_still_keeps_merge_only_delivery() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/1", Some(json!({"mergeOnly": true}))).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let opened = pr_event(&h, opened(HEAD)).await;
    assert_eq!(opened["status"], "ticket", "{opened}");
    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "ticket", "{r}");
    assert!(r["why"].as_str().unwrap().contains("targeted fix PR"), "{r}");
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn an_update_in_a_repo_with_no_ci_goes_to_the_ticket() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let mut args = opened(HEAD);
    args["checks"] = json!("none");
    assert_eq!(pr_event(&h, args).await["status"], "ticket");

    let r = pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await;

    assert_eq!(r["status"], "ticket", "{r}");
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 2, "{woke:?}");
    assert!(woke[1].contains("PR 1/2 updated: #7, head 2222222"), "{}", woke[1]);
    assert!(woke[1].contains("runs the brief's checks on the new head"), "{}", woke[1]);
}

#[tokio::test]
async fn a_waiting_pr_that_github_no_longer_has_goes_to_the_ticket_once() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    pr_event(&h, ready(HEAD)).await;
    h.github.remove_pr(REPO, 7);

    let _ = h.app.wf.reconcile().await;
    let _ = h.app.wf.reconcile().await;

    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("could not read acme/widgets#7 on GitHub"), "{}", woke[0]);
    assert!(!h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().waiting);
}

#[tokio::test]
async fn a_failed_check_reaches_the_worker_while_the_merge_state_is_unknown() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    pr_event(&h, ready(HEAD)).await;
    h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE")]));
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNKNOWN"}));

    h.app.wf.reconcile().await.unwrap();

    let back = to(&h, WORKER);
    assert_eq!(back.len(), 1, "{back:?}");
    assert!(back[0].contains("A check failed on https://github.com/acme/widgets/pull/7"), "{}", back[0]);
}

#[tokio::test]
async fn the_last_pr_counts_files_from_an_earlier_workers_follow_up_pr() {
    let h = setup(json!({"delivery": {"steps": [
        {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
        {"id": "publish", "skill": "publish", "gate": "chain", "scope": "ticket", "paths": ["docs/**"]}
    ]}}));
    let earlier = "mcp:earlier";
    let mut th = thread(earlier, "idle", T0);
    th["projectId"] = json!("proj:widgets");
    h.fake.put(th);
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(
        TICKET,
        "openChild",
        json!({"role": "worker", "label": "#41 PR 1/2", "issue": "acme/widgets#41", "part": "1/2", "pr": pr_format()}),
    )
    .await;
    h.wf(earlier, "join", json!({"parent": TICKET, "label": "#41 PR 1/2", "role": "worker"})).await;
    let mut first = github_pr(HEAD, "MERGED", false);
    first["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "src/a.rs"}]});
    h.github.set_pr(REPO, 5, first);
    let mut fix = github_pr(MOVED, "MERGED", false);
    fix["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "docs/runbook.md"}]});
    h.github.set_pr(REPO, 6, fix);
    h.wf(earlier, "pr", json!({"event": "updated", "repo": REPO, "pr": 5, "head": HEAD})).await;
    h.wf(earlier, "pr", json!({"event": "updated", "repo": REPO, "pr": 6, "head": MOVED})).await;
    h.wf(earlier, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.wf(
        TICKET,
        "openChild",
        json!({"role": "worker", "label": "#41 PR 2/2", "issue": "acme/widgets#41", "part": "2/2", "pr": pr_format()}),
    )
    .await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["options"], json!(["merge and publish", "merge"]), "{r}");
}

#[tokio::test]
async fn an_adopting_ticket_takes_over_the_merge_card_its_worker_got() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let card = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();
    let heir = "mcp:heir";
    h.fake.put(thread(heir, "idle", T0));
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 again", "role": "ticket"})).await;

    h.wf(heir, "adopt", json!({"from": TICKET})).await;

    assert_eq!(cards(&h)[0]["ticket"], heir);
    assert_eq!(gate_of(&h, heir).as_deref(), Some("merge"));
    h.app.wf.answer(&card, "merge").await.unwrap();
    assert_eq!(to(&h, heir).len(), 1, "the answer reaches the adopting ticket");
    assert!(to(&h, TICKET).is_empty());
}

#[tokio::test]
async fn a_moved_head_drops_the_ready_card_while_the_ticket_holds_another_gate() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    h.wf(TICKET, "gate", json!({"open": "delivery:verify"})).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));

    h.app.wf.reconcile().await.unwrap();

    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("delivery:verify"));
}

#[tokio::test]
async fn a_failed_batch_read_leaves_a_wait_alone_even_with_an_older_head_cached() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    pr_event(&h, ready(HEAD)).await;
    h.app.wf.reconcile().await.unwrap();
    open_pr(&h, MOVED, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await;
    assert_eq!(pr_event(&h, ready(MOVED)).await["status"], "waiting");
    h.github.fault(Rule::on("reconcile.pr").pr(REPO, 7).fail(Failure::refused("something went wrong")));
    h.github.fault(Rule::on("read").fail(Failure::refused("something went wrong")));

    let _ = h.app.wf.reconcile().await;

    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    let pr = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
    assert!(pr.waiting && pr.head == MOVED, "{pr:?}");
}

#[tokio::test]
async fn one_failed_github_read_sends_that_ready_to_the_ticket_and_the_next_ready_gates() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.fault(Rule::on("read").pr(REPO, 7).call(1).fail(Failure::refused("something went wrong")));

    let first = pr_event(&h, ready(HEAD)).await;

    assert_eq!(first["status"], "ticket", "{first}");
    assert!(first["why"].as_str().unwrap().contains("could not read acme/widgets#7 on GitHub"), "{first}");
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("could not read acme/widgets#7 on GitHub"), "{}", woke[0]);
    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    let second = pr_event(&h, ready(HEAD)).await;
    assert_eq!(second["status"], "gated", "{second}");
    assert_eq!(cards(&h).len(), 1);
    assert_eq!(h.github.operations().iter().filter(|op| *op == "read").count(), 2);
}

#[tokio::test]
async fn ready_in_a_repo_with_no_ci_goes_to_the_ticket_even_with_a_green_status() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let mut args = opened(HEAD);
    args["checks"] = json!("none");
    pr_event(&h, args).await;

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "ticket", "{r}");
    assert!(r["why"].as_str().unwrap().contains("runs no CI"), "{r}");
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn a_repeated_update_for_the_waiting_head_keeps_the_wait() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");

    let u = pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": &HEAD[..7]})).await;
    assert_eq!(u["status"], "recorded", "{u}");
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(cards(&h).len(), 1, "{:?}", cards(&h));
    assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().head, HEAD);
}

#[tokio::test]
async fn a_worker_link_closed_during_a_ready_check_gets_no_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.fake.set_delay(std::time::Duration::from_millis(300));
    let close = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        h.wf(TICKET, "close", json!({"child": WORKER})).await
    };

    let (r, _) = tokio::join!(pr_event(&h, ready(HEAD)), close);

    assert_eq!(r["status"], "superseded", "{r}");
    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    let wl = h.app.store.link_get(WORKER).unwrap().unwrap();
    assert!(wl.closed && wl.gate.is_none(), "{wl:?}");
}

#[tokio::test]
async fn a_push_from_outside_the_worker_releases_its_merge_gate() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));

    h.app.wf.reconcile().await.unwrap();

    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    assert_eq!(gate_of(&h, WORKER), None);
    let back = to(&h, WORKER);
    assert_eq!(back.len(), 1, "{back:?}");
    assert!(back[0].contains("moved to 2222222 outside this thread"), "{}", back[0]);
}

#[tokio::test]
async fn a_merge_seen_while_a_ticket_adopts_the_worker_reaches_the_adopting_ticket() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    let heir = "mcp:heir";
    h.fake.put(thread(heir, "idle", T0));
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 again", "role": "ticket"})).await;
    h.github.update_pr(REPO, 7, json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}}));
    h.github.set_delay(std::time::Duration::from_millis(300));
    let adopt = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        h.wf(heir, "adopt", json!({"from": TICKET})).await
    };

    let (r, _) = tokio::join!(h.app.wf.reconcile(), adopt);
    r.unwrap();

    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    let woke = to(&h, heir);
    assert!(woke.iter().any(|m| m.contains("merged on GitHub")), "{woke:?}");
    assert!(
        to(&h, TICKET).is_empty(),
        "the retiring ticket must not get post-merge instructions: {:?}",
        to(&h, TICKET)
    );
}

#[tokio::test]
async fn a_ready_card_preserves_an_unrelated_ticket_gate_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    let other = h
        .wf(TICKET, "send", json!({"kind": "gate", "gate": "delivery:verify", "body": "**ACTION NEEDED:** verify deploy: reply \"ok\"", "options": ["ok"]}))
        .await;
    let other_card = other["card"].as_str().unwrap().to_string();
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    let open = cards(&h);
    assert_eq!(open.len(), 2, "both the unrelated ticket gate card and the merge card stay open: {open:?}");
    assert!(open.iter().any(|c| c["id"] == other_card), "{open:?}");
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("delivery:verify"));
}

#[tokio::test]
async fn a_waiting_ready_suppresses_idle_nudges_and_records_one_digest_line() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));

    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    let handled = digest(&h).await;
    assert_eq!(handled.len(), 1, "one waiting digest line across polls: {handled:?}");
    assert!(handled[0].contains("waiting (checks still running: test)"), "{}", handled[0]);

    h.tick(200).await;
    assert!(to(&h, WORKER).is_empty(), "worker waiting on reconcile must not be nudged: {:?}", to(&h, WORKER));
    let wl = h.app.store.link_get(WORKER).unwrap().unwrap();
    assert_eq!(wl.nudges, 0);
    assert!(!wl.escalated);
    assert!(
        !to(&h, TICKET).iter().any(|m| m.contains("escalate")),
        "waiting worker must not escalate to ticket: {:?}",
        to(&h, TICKET)
    );
}

#[tokio::test]
async fn an_adopting_ticket_retargets_card_metadata_and_releases_old_gate_even_when_busy() {
    let h = setup(merge_and_deploy());
    let mut t1 = thread(TICKET, "idle", T0);
    t1["link"] = json!("https://t3.local/old-ticket");
    h.fake.put(t1);
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));

    let heir = "mcp:heir";
    let mut t2 = thread(heir, "idle", T0);
    t2["link"] = json!("https://t3.local/new-ticket");
    h.fake.put(t2);
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 heir", "role": "ticket"})).await;
    h.wf(heir, "gate", json!({"open": "delivery:verify"})).await;

    h.wf(heir, "adopt", json!({"from": TICKET})).await;

    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0]["ticket"], heir);
    assert_eq!(open[0]["label"], "widgets#41 heir");
    assert_eq!(open[0]["link"], "https://t3.local/new-ticket");
    assert_eq!(gate_of(&h, TICKET), None, "old ticket's merge gate must be released");
    assert_eq!(gate_of(&h, heir).as_deref(), Some("delivery:verify"));
}

#[tokio::test]
async fn summary_fence_check_requires_a_real_fenced_block_and_accepts_tildes() {
    let h = setup(json!({}));
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;

    let inline = GOOD.replace("```text\nwf.pr\n  opened\n```", "Use ```inline``` backticks here.");
    open_pr(&h, HEAD, &inline, &["src/lib.rs"]);
    let r = pr_event(&h, opened(HEAD)).await;
    assert_eq!(r["missing"], json!(["a fenced block under Summary"]), "{r}");

    let line_start_inline = GOOD.replace("```text\nwf.pr\n  opened\n```", "```inline```");
    open_pr(&h, HEAD, &line_start_inline, &["src/lib.rs"]);
    let r = pr_event(&h, opened(HEAD)).await;
    assert_eq!(r["missing"], json!(["a fenced block under Summary"]), "{r}");

    let tilde =
        GOOD.replace("```text\nwf.pr\n  opened\n```", "~~~text\nwf.pr\n  opened\n~~~").replace("Refs #41", "Refs: #41");
    open_pr(&h, HEAD, &tilde, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
}

#[tokio::test]
async fn short_sha_then_full_sha_keeps_wait_and_merge_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    pr_event(&h, opened(&HEAD[..7])).await;
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(&HEAD[..7])).await["status"], "waiting");

    let u = pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert_eq!(u["status"], "recorded", "{u}");
    let pr = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
    assert!(pr.waiting && pr.head == HEAD, "{pr:?}");

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(cards(&h).len(), 1);
    assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));

    let u2 = pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": &HEAD[..7]})).await;
    assert_eq!(u2["dropped"], json!([]));
    assert_eq!(cards(&h).len(), 1);
    assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));
}

#[tokio::test]
async fn plan_handles_ticket_paths_post_handoff_never_gate_and_omitted_chain_tail() {
    let h = setup(json!({"delivery": {"steps": [
        {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
        {"id": "lint", "skill": "verify", "gate": "never", "scope": "pr"},
        {"id": "publish", "skill": "publish", "gate": "chain", "scope": "ticket", "paths": ["docs/**"]},
        {"id": "announce", "skill": "deploy", "gate": "always", "scope": "post-handoff", "paths": ["docs/**"]}
    ]}}));
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;
    assert_eq!(r["options"], json!(["merge"]), "{r}");
    let card = cards(&h).remove(0);
    let body = card_body(&h, &card).await;
    assert!(body.contains("Later stages open their own gate: publish."), "{body}");
    assert!(!body.contains("lint"), "gate: never stage must not be listed as opening its own gate: {body}");
    assert!(!body.contains("Skipped for this PR"), "ticket/post-handoff stages must not be skipped on PR 1/2: {body}");

    let long = "a-stage-with-a-name-long-enough-to-pass-the-limit";
    let mut steps = vec![json!({"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"})];
    for i in 1..=8 {
        steps.push(json!({"id": format!("s{i}"), "skill": "deploy", "gate": "chain", "scope": "pr"}));
    }
    steps.push(json!({"id": long, "skill": "deploy", "gate": "chain", "scope": "pr"}));
    let h2 = setup(json!({"delivery": {"steps": steps}}));
    ticket_and_worker(&h2, "1/2", Some(pr_format())).await;
    open_pr(&h2, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h2, ready(HEAD)).await["status"], "gated");
    let body2 = card_body(&h2, &cards(&h2)[0]).await;
    assert!(body2.contains(&format!("Later stages open their own gate: s8, {long}.")), "{body2}");
}

#[tokio::test]
async fn a_waiting_pr_turned_draft_is_retried_immediately_and_superseded_refusal_is_not_sent() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");
    h.github.update_pr(REPO, 7, json!({"isDraft": true}));

    h.app.wf.reconcile().await.unwrap();
    let back = to(&h, WORKER);
    assert_eq!(back.len(), 1, "{back:?}");
    assert!(back[0].contains("is a draft"), "{}", back[0]);

    let h2 = setup(merge_and_deploy());
    ticket_and_worker(&h2, "1/2", Some(pr_format())).await;
    open_pr(&h2, HEAD, GOOD, &["src/lib.rs"]);
    h2.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h2, ready(HEAD)).await["status"], "waiting");
    h2.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h2.github.set_delay(std::time::Duration::from_millis(200));
    let update = async {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        pr_event(&h2, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await
    };
    let (rec, upd) = tokio::join!(h2.app.wf.reconcile(), update);
    rec.unwrap();
    assert_eq!(upd["status"], "recorded", "{upd}");
    assert!(to(&h2, WORKER).is_empty(), "superseded refusal must not be sent to worker: {:?}", to(&h2, WORKER));
}

#[tokio::test]
async fn settled_non_success_checks_and_unverified_fallbacks_report_accurately() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), check_run("lint", "CANCELLED")]));

    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    let body = card_body(&h, &cards(&h)[0]).await;
    assert!(body.contains("Every check met merge policy at head"), "{body}");
    assert!(body.contains("lint (CANCELLED)"), "{body}");
    assert!(!body.contains("Every check passed"), "{body}");

    let h2 = setup(merge_and_deploy());
    ticket_and_worker(&h2, "1/2", Some(pr_format())).await;
    open_pr(&h2, HEAD, GOOD, &["src/lib.rs"]);
    h2.github.set_checks(REPO, 7, json!([]));
    assert_eq!(pr_event(&h2, ready(HEAD)).await["status"], "ticket");
    let woke = to(&h2, TICKET);
    assert!(!woke[0].contains("checks passed"), "unverified fallback must not claim checks passed: {}", woke[0]);
}

#[tokio::test]
async fn opened_adopted_mid_read_records_on_the_adopting_ticket() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let heir = "mcp:heir";
    h.fake.put(thread(heir, "idle", T0));
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 heir", "role": "ticket"})).await;
    h.github.set_delay(std::time::Duration::from_millis(250));
    let adopt = async {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        h.wf(heir, "adopt", json!({"from": TICKET})).await
    };

    let (r, _) = tokio::join!(pr_event(&h, opened(HEAD)), adopt);
    assert_eq!(r["status"], "open", "{r}");

    h.wf(WORKER, "send", json!({"kind": "event", "body": "wake heir"})).await;
    let woke_heir = to(&h, heir);
    assert_eq!(woke_heir.len(), 1, "{woke_heir:?}");
    assert!(woke_heir[0].contains("checked its description and Publishing line"), "{}", woke_heir[0]);
    assert!(to(&h, TICKET).is_empty());
}

#[tokio::test]
async fn a_waiting_ready_preserves_reported_config_dir_for_reconcile() {
    let h = setup(json!({}));
    let custom = h.dir.path().join("custom-claude");
    let d = custom.join("skills/custom-deploy");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("SKILL.md"), "---\nname: custom-deploy\ndescription: test\n---\n\nBody.\n").unwrap();
    let repo_cfg = h.dir.path().join("repo/.t3-workflow.json");
    std::fs::write(
        &repo_cfg,
        json!({"version": 1, "delivery": {"steps": [
            {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
            {"id": "ship", "skill": "custom-deploy", "gate": "chain", "scope": "pr"}
        ]}})
        .to_string(),
    )
    .unwrap();
    let mut th = thread(WORKER, "idle", T0);
    th["projectId"] = json!("proj:widgets");
    th["providerInstanceId"] = json!("claude-custom");
    h.fake.put(th);
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));

    let rep = inspan::wf_slots::Reported { own: Some(custom.to_string_lossy().into_owned()), ..Default::default() };
    let r = h.app.wf.dispatch_from("pr", Some(WORKER), &rep, ready(HEAD)).await.unwrap();
    assert_eq!(r["status"], "waiting", "{r}");

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0]["options"], json!(["merge and ship", "merge"]), "{open:?}");
}

#[test]
fn open_child_pr_schema_rejects_unknown_fields() {
    let entry = inspan::catalog::builtins().into_iter().find(|e| e.name == "wf.openChild").unwrap();
    assert_eq!(entry.input_schema["properties"]["pr"]["additionalProperties"], json!(false));
}

#[tokio::test]
async fn an_unreadable_rollup_with_unknown_merge_state_reaches_the_ticket_fallback() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");

    h.github.set_checks(REPO, 7, json!([]));
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNKNOWN"}));
    h.app.wf.reconcile().await.unwrap();

    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("cannot verify the checks"), "{}", woke[0]);
    assert!(!h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().waiting);
}

#[tokio::test]
async fn an_older_merge_wait_does_not_block_dropping_a_stale_ready_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    let third = "3333333333333333333333333333333333333333";
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.update_pr(REPO, 7, json!({"isMergeQueueEnabled": true, "mergeStateStatus": "BLOCKED"}));
    let m = h.wf(TICKET, "merge", json!({"repo": REPO, "pr": 7, "head": HEAD})).await;
    assert_eq!(m["status"], "waiting", "{m}");

    open_pr(&h, MOVED, GOOD, &["src/lib.rs"]);
    pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await;
    assert_eq!(pr_event(&h, ready(MOVED)).await["status"], "gated");
    assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));

    h.github.update_pr(REPO, 7, json!({"headRefOid": third}));
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(gate_of(&h, WORKER), None, "worker merge hold for B must be released when PR moves to C");
    let back = to(&h, WORKER);
    assert_eq!(back.len(), 1, "{back:?}");
    assert!(back[0].contains("moved to 3333333 outside this thread"), "{}", back[0]);
}

#[tokio::test]
async fn clearing_a_delivery_gate_preserves_an_open_ready_merge_card_and_transfers_hold() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    let other = h
        .wf(
            TICKET,
            "send",
            json!({"kind": "gate", "gate": "delivery:verify", "body": "**ACTION NEEDED:** verify deploy: reply \"ok\"", "options": ["ok"]}),
        )
        .await;
    let other_card = other["card"].as_str().unwrap().to_string();
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let ready_card = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("delivery:verify"));

    h.wf(TICKET, "gate", json!({"clear": true})).await;

    let open = cards(&h);
    assert_eq!(open.len(), 1, "only the delivery gate card should resolve: {open:?}");
    assert_eq!(open[0]["id"], ready_card);
    assert!(open.iter().all(|c| c["id"] != other_card));
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));
}

#[tokio::test]
async fn normalized_section_headings_merge_their_requirements() {
    let h = setup(json!({}));
    ticket_and_worker(
        &h,
        "1/1",
        Some(json!({"format": "custom", "sections": {"Notes": ["Alpha:"], " Notes ": ["Beta:"]}})),
    )
    .await;
    open_pr(&h, HEAD, "## Notes\n\nAlpha: yes\n\nRefs #41\n", &["src/lib.rs"]);

    let r = pr_event(
        &h,
        json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "publishing": "Publishing: custom"}),
    )
    .await;

    assert_eq!(r["status"], "rewrite", "{r}");
    assert_eq!(r["missing"], json!(["\"Beta:\" under Notes"]), "{r}");
}

#[tokio::test]
async fn a_second_ticket_tracking_only_through_pr_seen_still_gets_the_merge_notice() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");

    let tracker = "mcp:tracker";
    let tracker_worker = "mcp:tracker-worker";
    h.fake.put(thread(tracker, "idle", T0));
    h.fake.put(thread(tracker_worker, "idle", T0));
    h.wf(tracker, "join", json!({"parent": BOARD, "label": "widgets#99", "role": "ticket"})).await;
    h.wf(tracker, "openChild", json!({"role": "worker", "label": "#99 PR 1/1", "part": "1/1"})).await;
    h.wf(tracker_worker, "join", json!({"parent": tracker, "label": "#99 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(tracker_worker, vec![pull_request(REPO, 7, "open")]);
    h.tick(0).await;
    h.app.wf.reconcile().await.unwrap();
    let seen = h.app.store.pr_seen_get(REPO, 7).unwrap().unwrap();
    assert!(seen.tickets.iter().any(|(x, _)| x == tracker), "{seen:?}");
    h.wf(tracker, "close", json!({"child": tracker_worker})).await;

    let heir = "mcp:heir";
    h.fake.put(thread(heir, "idle", T0));
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 heir", "role": "ticket"})).await;
    h.github.update_pr(REPO, 7, json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}}));
    h.github.set_delay(std::time::Duration::from_millis(300));
    let adopt = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        h.wf(heir, "adopt", json!({"from": TICKET})).await
    };
    let (r, _) = tokio::join!(h.app.wf.reconcile(), adopt);
    r.unwrap();

    assert!(
        to(&h, tracker).iter().any(|m| m.contains("merged on GitHub")),
        "second ticket tracked only via pr_seen must receive the merge notice: {:?}",
        to(&h, tracker)
    );
    assert!(
        to(&h, heir).iter().any(|m| m.contains("merged on GitHub")),
        "adopting ticket must receive the merge notice: {:?}",
        to(&h, heir)
    );
    assert!(to(&h, TICKET).is_empty(), "retiring ticket must not receive the merge notice: {:?}", to(&h, TICKET));
}

#[tokio::test]
async fn clearing_a_merge_gate_keeps_ready_merge_cards_for_other_prs_open() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    let worker2 = "mcp:worker-2";
    let mut th2 = thread(worker2, "idle", T0);
    th2["projectId"] = json!("proj:widgets");
    h.fake.put(th2);
    h.wf(
        TICKET,
        "openChild",
        json!({"role": "worker", "label": "#41 PR 2/2", "issue": "acme/widgets#41", "part": "2/2", "pr": pr_format()}),
    )
    .await;
    h.wf(worker2, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;

    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let mut pr8 = github_pr(MOVED, "CLEAN", false);
    pr8["body"] = json!(GOOD);
    pr8["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "src/lib.rs"}]});
    h.github.set_pr(REPO, 8, pr8);
    h.github.set_checks(REPO, 8, json!([check_run("test", "SUCCESS")]));

    let c1 = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();
    let c2 = h.wf(worker2, "pr", json!({"event": "ready", "repo": REPO, "pr": 8, "head": MOVED})).await["card"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(cards(&h).len(), 2);
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));

    h.wf(TICKET, "gate", json!({"clear": true})).await;

    let open = cards(&h);
    assert_eq!(open.len(), 1, "only PR #7's merge card should resolve: {open:?}");
    assert_eq!(open[0]["id"], c2);
    assert!(open.iter().all(|c| c["id"] != c1));
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));

    h.wf(TICKET, "gate", json!({"clear": true})).await;
    assert!(cards(&h).is_empty());
    assert_eq!(gate_of(&h, TICKET), None);
}

#[tokio::test]
async fn answering_second_ready_merge_card_then_clearing_gate_keeps_first_open() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    let worker2 = "mcp:worker-2";
    let mut th2 = thread(worker2, "idle", T0);
    th2["projectId"] = json!("proj:widgets");
    h.fake.put(th2);
    h.wf(
        TICKET,
        "openChild",
        json!({"role": "worker", "label": "#41 PR 2/2", "issue": "acme/widgets#41", "part": "2/2", "pr": pr_format()}),
    )
    .await;
    h.wf(worker2, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;

    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let mut pr8 = github_pr(MOVED, "CLEAN", false);
    pr8["body"] = json!(GOOD);
    pr8["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "src/lib.rs"}]});
    h.github.set_pr(REPO, 8, pr8);
    h.github.set_checks(REPO, 8, json!([check_run("test", "SUCCESS")]));

    let c1 = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();
    let c2 = h.wf(worker2, "pr", json!({"event": "ready", "repo": REPO, "pr": 8, "head": MOVED})).await["card"]
        .as_str()
        .unwrap()
        .to_string();

    // User answers the SECOND PR's merge card first, then the ticket clears its gate after handling it.
    h.app.wf.answer(&c2, "merge").await.unwrap();
    h.wf(TICKET, "gate", json!({"clear": true})).await;

    let open = cards(&h);
    assert_eq!(open.len(), 1, "unanswered PR #7 merge card must stay open: {open:?}");
    assert_eq!(open[0]["id"], c1);
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));
}

#[tokio::test]
async fn four_space_indented_backticks_do_not_count_as_summary_fence() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    let bad = "## Summary\n\n    ```text\n    indented\n    ```\n\n## Evidence\n\n- **Before:** a\n  **After:** b\n\n\
## Merge Danger\n\n**Door:** two-way\n\n**Blast Radius:** small\n\nRefs #41\n";
    open_pr(&h, HEAD, bad, &["src/lib.rs"]);
    let out = pr_event(&h, opened(HEAD)).await;
    assert_eq!(out["status"], "rewrite", "{out}");
    assert!(out["message"].as_str().unwrap().contains("fenced block"), "{out}");
}

#[tokio::test]
async fn overseer_no_ci_fallback_does_not_claim_checks_passed() {
    let h = setup(merge_and_deploy());
    let boss = "mcp:boss";
    h.fake.put(thread(boss, "idle", T0));
    h.wf(boss, "join", json!({"parent": BOARD, "label": "overseer", "role": "overseer"})).await;
    h.wf(boss, "openChild", json!({"role": "ticket", "label": "widgets#41"})).await;
    h.wf(TICKET, "join", json!({"parent": boss, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 1/1", "part": "1/1", "pr": pr_format()})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;

    let mut op = opened(HEAD);
    op["checks"] = json!("none");
    pr_event(&h, op).await;
    let out = pr_event(&h, ready(HEAD)).await;
    assert_eq!(out["status"], "ticket", "{out}");
    let last = to(&h, TICKET).pop().unwrap();
    assert!(!last.contains("checks passed"), "no-CI fallback must not claim checks passed: {last}");
}

#[tokio::test]
async fn opening_a_delivery_gate_keeps_an_open_ready_merge_card_open() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let merge_card = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();
    assert_eq!(cards(&h).len(), 1);
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));

    let delivery_card = h
        .wf(
            TICKET,
            "send",
            json!({"kind": "gate", "gate": "delivery:deploy",
                   "body": "**ACTION NEEDED:** deploy PR #8: reply \"deploy\" or \"skip\"",
                   "options": ["deploy", "skip"]}),
        )
        .await["card"]
        .as_str()
        .unwrap()
        .to_string();

    let open = cards(&h);
    assert_eq!(open.len(), 2, "opening delivery:deploy must keep ready merge card open: {open:?}");
    assert!(open.iter().any(|c| c["id"] == merge_card), "{open:?}");
    assert!(open.iter().any(|c| c["id"] == delivery_card), "{open:?}");
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("delivery:deploy"));

    h.wf(TICKET, "gate", json!({"clear": true})).await;
    let remaining = cards(&h);
    assert_eq!(remaining.len(), 1, "clearing delivery gate must leave ready merge card open: {remaining:?}");
    assert_eq!(remaining[0]["id"], merge_card);
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"));
}

#[tokio::test]
async fn an_opened_pr_is_checked_against_the_tickets_profile_passes() {
    let h = setup(json!({"passes": ["deploy"], "profiles": {"docs": {"passes": ["verify"]}}}));
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "profile": "docs"})).await;
    let args = json!({"role": "worker", "label": "#41 PR 1/1", "issue": "acme/widgets#41", "part": "1/1",
                      "pr": pr_format()});
    h.wf(TICKET, "openChild", args).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, opened(HEAD)).await;

    assert_eq!(r["status"], "rewrite", "{r}");
    assert_eq!(
        r["missing"],
        json!(["the verify pass on the Publishing line"]),
        "the docs profile's passes, not the base"
    );
    let publishing = "Publishing: pr skill; passes: verify ok";
    let again =
        pr_event(&h, json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "publishing": publishing})).await;
    assert_eq!(again["status"], "open", "{again}");
}

#[tokio::test]
async fn a_pr_brief_with_a_blank_section_heading_or_element_is_refused() {
    let h = setup(merge_and_deploy());
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;

    for sections in [json!({" ": ["Alpha:"]}), json!({"Notes": [" "]})] {
        let err = h
            .wf_err(
                TICKET,
                "openChild",
                json!({"role": "worker", "label": "x", "pr": {"format": "pr", "sections": sections}}),
            )
            .await;
        assert!(err.contains("pr.sections maps each heading"), "{sections}: {err}");
    }
}

#[tokio::test]
async fn a_publishing_line_naming_the_format_only_inside_a_longer_name_gets_the_rewrite_request() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    for publishing in ["Publishing: pr-lint skill; passes: none configured", "Publishing: gh_pr skill; passes: none"] {
        let r = pr_event(
            &h,
            json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "publishing": publishing, "checks": "pending"}),
        )
        .await;

        assert_eq!(r["status"], "rewrite", "{publishing}: {r}");
        assert!(r.to_string().contains("the pr format on the Publishing line"), "{publishing}: {r}");
    }
}

#[tokio::test]
async fn dismissing_a_tickets_merge_card_never_points_its_gate_at_another_tickets_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let mine = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();

    let (ticket2, worker2) = ("mcp:ticket-2", "mcp:worker-2");
    for t in [ticket2, worker2] {
        let mut th = thread(t, "idle", T0);
        th["projectId"] = json!("proj:widgets");
        h.fake.put(th);
    }
    h.wf(ticket2, "join", json!({"parent": BOARD, "label": "widgets#42", "role": "ticket"})).await;
    h.wf(
        ticket2,
        "openChild",
        json!({"role": "worker", "label": "#42 PR 1/1", "issue": "acme/widgets#42", "part": "1/1", "pr": pr_format()}),
    )
    .await;
    h.wf(worker2, "join", json!({"parent": ticket2, "label": "#42 PR 1/1", "role": "worker"})).await;
    let mut pr8 = github_pr(MOVED, "CLEAN", false);
    pr8["body"] = json!(GOOD.replace("Refs #41", "Refs #42"));
    pr8["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "src/lib.rs"}]});
    h.github.set_pr(REPO, 8, pr8);
    h.github.set_checks(REPO, 8, json!([check_run("test", "SUCCESS")]));
    let theirs = h.wf(worker2, "pr", json!({"event": "ready", "repo": REPO, "pr": 8, "head": MOVED})).await;
    assert_eq!(theirs["status"], "gated", "{theirs}");
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate_pr, Some((REPO.to_string(), 7)));

    h.app.wf.dismiss(&mine).await.unwrap();

    let t = h.app.store.link_get(TICKET).unwrap().unwrap();
    assert_eq!((t.gate.as_deref(), t.gate_pr), (Some("merge"), None));
    assert_eq!(h.app.store.link_get(ticket2).unwrap().unwrap().gate_pr, Some((REPO.to_string(), 8)));
}

fn review_thread(resolved: bool, path: &str, line: u64, author: &str) -> Value {
    json!({"id": format!("PRRT_{path}"), "isResolved": resolved, "isOutdated": false, "path": path, "line": line,
           "opening": {"totalCount": 1, "nodes": [{"url": format!("https://github.com/acme/widgets/pull/7#{path}"),
                                                  "body": "Please fix this.", "author": {"login": author}}]},
           "latest": {"nodes": [{"body": "Please fix this.", "author": {"login": author}}]}})
}

fn threads_on_base(h: &H, base: Value, threads: Value) {
    h.github.update_pr(
        REPO,
        7,
        json!({"mergeStateStatus": "BLOCKED", "baseRef": base,
               "reviewThreads": {"pageInfo": {"hasNextPage": false}, "nodes": threads}}),
    );
}

#[tokio::test]
async fn ready_with_threads_the_base_requires_resolved_is_refused_and_names_them() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    threads_on_base(
        &h,
        base_ref(false, true),
        json!([
            review_thread(false, "src/lib.rs", 12, "coderabbitai[bot]"),
            review_thread(true, "src/old.rs", 3, "coderabbitai[bot]"),
            review_thread(false, "src/main.rs", 40, "alice"),
        ]),
    );

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "refused", "{r}");
    let reason = r["reason"].as_str().unwrap();
    assert!(
        reason.starts_with(
            "acme/widgets#7 has 2 unresolved review threads, and its base branch requires every review thread \
             resolved, so GitHub blocks the merge: "
        ),
        "{reason}"
    );
    assert!(
        reason.contains("src/lib.rs:12 by coderabbitai[bot] (https://github.com/acme/widgets/pull/7#src/lib.rs)"),
        "{reason}"
    );
    assert!(reason.contains("src/main.rs:40 by alice"), "{reason}");
    assert!(!reason.contains("src/old.rs"), "a resolved thread is not named: {reason}");
    assert!(reason.contains("a thread a person opened is theirs to resolve"), "{reason}");
    assert!(cards(&h).is_empty());
    assert!(to(&h, TICKET).is_empty());
    assert_eq!(gate_of(&h, WORKER), None);
}

#[tokio::test]
async fn classic_protection_requiring_resolution_holds_ready_too() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    threads_on_base(&h, base_ref(true, false), json!([review_thread(false, "src/lib.rs", 12, "alice")]));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "refused", "{r}");
    assert!(r["reason"].as_str().unwrap().contains("has 1 unresolved review thread, and"), "{r}");
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn open_threads_on_a_base_that_does_not_require_resolution_hold_nothing() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.update_pr(REPO, 7, json!({"baseRef": base_ref(false, false), "reviewThreads": review_threads(&[false])}));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    assert_eq!(cards(&h).len(), 1);
}

#[tokio::test]
async fn ready_once_every_required_thread_is_resolved_opens_the_merge_card() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    threads_on_base(&h, base_ref(false, true), json!([review_thread(false, "src/lib.rs", 12, "alice")]));
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "refused");

    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "CLEAN", "reviewThreads": review_threads(&[true, true])}));
    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    assert_eq!(cards(&h).len(), 1);
}

#[tokio::test]
async fn an_unknown_thread_count_keeps_the_merge_card_with_githubs_block_named() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    let mut more_rules = base_ref(false, false);
    more_rules["rules"]["pageInfo"]["hasNextPage"] = json!(true);
    threads_on_base(&h, more_rules, json!([review_thread(false, "src/lib.rs", 12, "alice")]));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "gated", "{r}");
    let text = cards(&h)[0]["text"].as_str().unwrap().to_string();
    assert!(text.contains("(GitHub blocks it: merge state BLOCKED; an admin can merge it over the block"), "{text}");
}

#[tokio::test]
async fn a_waiting_ready_whose_checks_pass_with_threads_open_goes_back_to_the_worker() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    threads_on_base(&h, base_ref(false, true), json!([review_thread(false, "src/lib.rs", 12, "coderabbitai[bot]")]));
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();

    assert!(cards(&h).is_empty());
    let back = to(&h, WORKER);
    assert_eq!(back.len(), 1, "{back:?}");
    assert!(
        back[0].contains(
            "inspan could not open the merge gate for https://github.com/acme/widgets/pull/7: acme/widgets#7 has 1 \
             unresolved review thread"
        ),
        "{}",
        back[0]
    );
    assert!(back[0].contains("src/lib.rs:12 by coderabbitai[bot]"), "{}", back[0]);
    assert!(to(&h, TICKET).is_empty());
}

#[tokio::test]
async fn the_board_state_shows_a_ready_wait_from_its_first_ready_until_it_ends() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    let s = crate::board::start(h).await;
    let worker = |st: &Value| st["tree"][0]["workers"][0].clone();

    s.h.clock.set(&at(3));
    assert_eq!(pr_event(&s.h, ready(HEAD)).await["status"], "waiting");
    s.h.clock.set(&at(9));
    assert_eq!(pr_event(&s.h, ready(HEAD)).await["status"], "waiting");
    let w = worker(&s.get("/api/state").await);
    assert_eq!(w["readyWait"], json!({"pr": "acme/widgets#7", "head": HEAD, "since": at(3)}), "{w}");
    let stored = s.h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
    assert_eq!(stored.waiting_since.as_deref(), Some(at(3).as_str()));

    s.h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    s.h.app.wf.reconcile().await.unwrap();
    let w = worker(&s.get("/api/state").await);
    assert!(w.get("readyWait").is_none(), "{w}");
    assert_eq!(s.h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().waiting_since, None);
}

#[tokio::test]
async fn a_refused_ready_at_the_waiting_head_ends_the_ready_wait() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");
    let s = crate::board::start(h).await;
    assert!(s.get("/api/state").await["tree"][0]["workers"][0].get("readyWait").is_some());

    s.h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    s.h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "DIRTY"}));
    assert_eq!(pr_event(&s.h, ready(HEAD)).await["status"], "refused");

    let w = s.get("/api/state").await["tree"][0]["workers"][0].clone();
    assert!(w.get("readyWait").is_none(), "{w}");
    assert_eq!(s.h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().waiting_since, None);
}

#[tokio::test]
async fn ending_a_ready_wait_leaves_a_wait_at_a_newer_head_alone() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");

    let mut ln = h.app.store.link_get(WORKER).unwrap().unwrap();
    ln.pr.as_mut().unwrap().head = "e5e5e5e".into();
    h.app.store.link_save(&ln).unwrap();

    assert!(!h.app.store.link_stop_waiting(WORKER, |p| p.head == HEAD).unwrap());
    let pr = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
    assert!(pr.waiting && pr.waiting_since.is_some(), "{pr:?}");
    assert!(h.app.store.link_stop_waiting(WORKER, |p| p.head == "e5e5e5e").unwrap());
    let pr = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
    assert!(!pr.waiting && pr.waiting_since.is_none(), "{pr:?}");
}

#[tokio::test]
async fn ready_routes_to_ticket_when_merge_gate_is_never() {
    let h = setup(json!({"delivery": {"steps": [
        {"id": "merge", "kind": "builtin", "gate": "never", "scope": "pr"}
    ]}}));
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "ticket", "{r}");
    assert!(
        r["why"].as_str().unwrap().contains("the merge stage has gate \"never\""),
        "expected gate never reason, got {r}"
    );
    assert!(cards(&h).is_empty(), "gate never must not open a human merge card");
    assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("PR 1/1 ready to merge: #7"), "{}", woke[0]);
    assert!(woke[0].contains("inspan left this to the ticket: the merge stage has gate \"never\""), "{}", woke[0]);
}

#[tokio::test]
async fn ready_with_merge_gate_never_passes_forge_block_to_ticket() {
    let h = setup(json!({"delivery": {"steps": [
        {"id": "merge", "kind": "builtin", "gate": "never", "scope": "pr"}
    ]}}));
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &[".github/workflows/ci.yml"]);
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "BLOCKED", "reviewDecision": "REVIEW_REQUIRED"}));

    let r = pr_event(&h, ready(HEAD)).await;

    assert_eq!(r["status"], "ticket", "{r}");
    assert!(cards(&h).is_empty(), "gate never must not open a human merge card directly");
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(
        woke[0].contains("Forge blocks merge: merge state BLOCKED, review decision REVIEW_REQUIRED."),
        "{}",
        woke[0]
    );
}

#[tokio::test]
async fn reconcile_retry_routes_to_ticket_when_merge_gate_is_never() {
    let h = setup(json!({"delivery": {"steps": [
        {"id": "merge", "kind": "builtin", "gate": "never", "scope": "pr"}
    ]}}));
    ticket_and_worker(&h, "1/1", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    h.github.set_checks(REPO, 7, json!([pending_check("test")]));

    let waiting = pr_event(&h, ready(HEAD)).await;
    assert_eq!(waiting["status"], "waiting", "{waiting}");
    assert!(to(&h, TICKET).is_empty());

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();

    assert!(cards(&h).is_empty(), "reconcile must not open a human merge card for gate never");
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("inspan left this to the ticket: the merge stage has gate \"never\""), "{}", woke[0]);
    assert!(!h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().waiting);
}

pub(crate) mod app_author {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use axum::extract::{Path as UrlPath, State};
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Response};
    use axum::routing::get;
    use axum::{Json, Router};
    use inspan::config::{AppId, GithubAppConfig};
    use inspan::fake::{gitlab_mr, pull_request};

    use super::*;

    pub(crate) fn test_rsa_key() -> &'static str {
        static KEY: OnceLock<String> = OnceLock::new();
        KEY.get_or_init(|| {
            let out = std::process::Command::new("openssl")
                .args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"])
                .output()
                .expect("openssl genpkey");
            assert!(out.status.success(), "openssl genpkey failed");
            String::from_utf8(out.stdout).unwrap()
        })
    }

    struct FakeAppState {
        slug: String,
        routed_repos: Mutex<BTreeSet<String>>,
        app_calls: AtomicUsize,
        repo_calls: AtomicUsize,
        fail_repo: Mutex<Option<u16>>,
        fail_app: Mutex<Option<u16>>,
    }

    impl FakeAppState {
        fn new(slug: &str, routed: &[&str]) -> Arc<FakeAppState> {
            Arc::new(FakeAppState {
                slug: slug.into(),
                routed_repos: Mutex::new(routed.iter().map(|r| r.to_ascii_lowercase()).collect()),
                app_calls: AtomicUsize::new(0),
                repo_calls: AtomicUsize::new(0),
                fail_repo: Mutex::new(None),
                fail_app: Mutex::new(None),
            })
        }
    }

    async fn get_app(State(st): State<Arc<FakeAppState>>) -> Response {
        st.app_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = *st.fail_app.lock().unwrap() {
            return (StatusCode::from_u16(code).unwrap(), Json(json!({"message": "app unavailable"}))).into_response();
        }
        Json(json!({"id": 12345, "slug": st.slug, "name": "Test Agent App"})).into_response()
    }

    async fn get_repo_installation(
        State(st): State<Arc<FakeAppState>>,
        UrlPath((owner, name)): UrlPath<(String, String)>,
    ) -> Response {
        st.repo_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = *st.fail_repo.lock().unwrap() {
            return (StatusCode::from_u16(code).unwrap(), Json(json!({"message": "installation error"})))
                .into_response();
        }
        let key = format!("{owner}/{name}").to_ascii_lowercase();
        if st.routed_repos.lock().unwrap().contains(&key) {
            Json(json!({"id": 11, "account": {"login": owner}})).into_response()
        } else {
            (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))).into_response()
        }
    }

    async fn start_app(slug: &str, routed: &[&str]) -> (Arc<FakeAppState>, String) {
        let state = FakeAppState::new(slug, routed);
        let router = Router::new()
            .route("/app", get(get_app))
            .route("/repos/{owner}/{name}/installation", get(get_repo_installation))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (state, format!("http://{addr}"))
    }

    async fn setup_with_app(workflow_cfg: Value, api_url: &str, extra_inspan_cfg: Value) -> H {
        let h = H::build(Vec::new(), Config::default());
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let mut raw = extra_inspan_cfg;
        raw["githubApp"] = serde_json::to_value(GithubAppConfig {
            app_id: AppId::Number(12345),
            private_key_path: key_path,
            installations: BTreeMap::new(),
            api_url: Some(api_url.to_string()),
        })
        .unwrap();
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();
        let home = h.dir.path().join("home");
        let repo = h.dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for skill in ["deploy", "verify", "publish"] {
            let d = home.join(".claude/skills").join(skill);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("SKILL.md"), format!("---\nname: {skill}\ndescription: test\n---\n\nBody.\n"))
                .unwrap();
        }
        let p = home.join(".config/t3-workflow/config.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, workflow_cfg.to_string()).unwrap();
        h.fake.set_projects(vec![project("proj:widgets", &repo.to_string_lossy())]);
        let mut th = thread(WORKER, "idle", T0);
        th["projectId"] = json!("proj:widgets");
        h.fake.put(th);
        h
    }

    fn set_authored_pr(h: &H, repo: &str, number: u64, head: &str, author: Value) {
        let mut pr = github_pr(head, "CLEAN", false);
        pr["body"] = json!(GOOD);
        pr["author"] = author;
        pr["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "src/lib.rs"}]});
        h.github.set_pr(repo, number, pr);
        h.github.set_checks(repo, number, json!([check_run("test", "SUCCESS")]));
    }

    #[tokio::test]
    async fn opened_and_ready_accept_pr_authored_by_configured_app_bot() {
        let (app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "Acme-Agents"}));

        let open = pr_event(&h, opened(HEAD)).await;
        assert_eq!(open["status"], "open", "{open}");
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().number, 7);

        let rdy = pr_event(&h, ready(HEAD)).await;
        assert_eq!(rdy["status"], "gated", "{rdy}");
        assert_eq!(cards(&h).len(), 1);
        assert_eq!(app.app_calls.load(Ordering::SeqCst), 1, "App slug is cached across calls");
    }

    #[tokio::test]
    async fn opened_and_ready_refuse_human_author_on_routed_repo_and_allow_clean_reopen() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let open = pr_event(&h, opened(HEAD)).await;
        assert_eq!(open["status"], "refused", "{open}");
        assert_eq!(open["expectedAuthor"], "acme-agents[bot]", "{open}");
        assert_eq!(open["actualAuthor"], "alice", "{open}");
        let reason = open["reason"].as_str().unwrap();
        assert!(reason.contains("acme/widgets#7"), "{reason}");
        assert!(reason.contains("alice"), "{reason}");
        assert!(reason.contains("acme-agents[bot]"), "{reason}");
        assert!(reason.contains("gh pr create") && reason.contains("pull_request_create"), "{reason}");
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none(), "refused PR must not claim ln.pr");
        assert!(to(&h, TICKET).is_empty(), "refused opened must not wake ticket");

        let rdy = pr_event(&h, ready(HEAD)).await;
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert_eq!(rdy["expectedAuthor"], "acme-agents[bot]", "{rdy}");
        assert_eq!(rdy["actualAuthor"], "alice", "{rdy}");
        assert!(cards(&h).is_empty(), "mismatched author must never open a merge card");
        assert!(to(&h, TICKET).is_empty(), "mismatched author must never wake ticket");

        // Reopen as #8 under the configured App bot: tracked as the primary PR, not a follow-up.
        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        let reopened = pr_event(
            &h,
            json!({"event": "opened", "repo": REPO, "pr": 8, "head": HEAD, "publishing": PUBLISHING, "checks": "pending"}),
        )
        .await;
        assert_eq!(reopened["status"], "open", "{reopened}");
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().number, 8);

        let rdy8 = pr_event(&h, json!({"event": "ready", "repo": REPO, "pr": 8, "head": HEAD})).await;
        assert_eq!(rdy8["status"], "gated", "{rdy8}");
        assert_eq!(cards(&h).len(), 1);
    }

    #[tokio::test]
    async fn human_sharing_app_slug_and_missing_author_are_both_refused() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;

        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "acme-agents"}));
        let user_same_name = pr_event(&h, opened(HEAD)).await;
        assert_eq!(user_same_name["status"], "refused", "{user_same_name}");
        assert_eq!(user_same_name["expectedAuthor"], "acme-agents[bot]");
        assert_eq!(user_same_name["actualAuthor"], "acme-agents");

        set_authored_pr(&h, REPO, 8, HEAD, Value::Null);
        let null_author = pr_event(
            &h,
            json!({"event": "opened", "repo": REPO, "pr": 8, "head": HEAD, "publishing": PUBLISHING, "checks": "pending"}),
        )
        .await;
        assert_eq!(null_author["status"], "refused", "{null_author}");
        assert_eq!(null_author["expectedAuthor"], "acme-agents[bot]");
        assert_eq!(null_author["actualAuthor"], Value::Null);
    }

    #[tokio::test]
    async fn ready_with_merge_gate_never_refuses_author_mismatch_before_autonomous_merge() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let gate_never =
            json!({"delivery": {"steps": [{"id": "merge", "kind": "builtin", "gate": "never", "scope": "pr"}]}});
        let h = setup_with_app(gate_never, &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let r = pr_event(&h, ready(HEAD)).await;
        assert_eq!(r["status"], "refused", "{r}");
        assert_eq!(r["expectedAuthor"], "acme-agents[bot]");
        assert_eq!(r["actualAuthor"], "alice");
        assert!(cards(&h).is_empty());
        assert!(to(&h, TICKET).is_empty(), "gate never must not hand a mismatched PR to inspan-merger");

        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        let r8 = pr_event(&h, json!({"event": "ready", "repo": REPO, "pr": 8, "head": HEAD})).await;
        assert_eq!(r8["status"], "ticket", "{r8}");
        assert!(r8["why"].as_str().unwrap().contains("the merge stage has gate \"never\""), "{r8}");
    }

    #[tokio::test]
    async fn reconcile_retry_refuses_author_mismatch_and_notifies_worker() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        h.github.set_checks(REPO, 7, json!([pending_check("test")]));

        // Before githubApp is configured, ready enters waiting.
        assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "waiting");

        // Enable githubApp routing on live config reload, then checks pass and reconcile retries ready.
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let raw = json!({
            "githubApp": GithubAppConfig {
                app_id: AppId::Number(12345),
                private_key_path: key_path,
                installations: BTreeMap::new(),
                api_url: Some(api),
            }
        });
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();
        h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));

        h.app.wf.reconcile().await.unwrap();

        assert!(cards(&h).is_empty(), "reconcile must not open a merge card on mismatch");
        assert!(to(&h, TICKET).is_empty(), "reconcile must not wake ticket on mismatch");
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none(), "refused mismatch releases ln.pr");
        let worker_msgs = to(&h, WORKER);
        assert_eq!(worker_msgs.len(), 1, "{worker_msgs:?}");
        assert!(worker_msgs[0].contains("acme-agents[bot]"), "{}", worker_msgs[0]);
        assert!(worker_msgs[0].contains("alice"), "{}", worker_msgs[0]);
    }

    #[tokio::test]
    async fn fallback_ready_paths_refuse_author_mismatch_on_routed_repo() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(json!({"mergeOnly": true}))).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let r = pr_event(&h, ready(HEAD)).await;
        assert_eq!(r["status"], "refused", "{r}");
        assert_eq!(r["expectedAuthor"], "acme-agents[bot]");
        assert_eq!(r["actualAuthor"], "alice");
        assert!(to(&h, TICKET).is_empty(), "mergeOnly fallback must not wake ticket on author mismatch");
    }

    #[tokio::test]
    async fn unverified_github_app_falls_back_on_opened_and_fails_closed_on_ready() {
        let (app, api) = start_app("acme-agents", &[REPO]).await;
        *app.fail_repo.lock().unwrap() = Some(500);
        let gate_never =
            json!({"delivery": {"steps": [{"id": "merge", "kind": "builtin", "gate": "never", "scope": "pr"}]}});
        let h = setup_with_app(gate_never, &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let open = pr_event(&h, opened(HEAD)).await;
        assert_eq!(open["status"], "ticket", "{open}");
        assert!(
            open["why"].as_str().unwrap().contains("could not verify whether the configured GitHub App routes"),
            "{open}"
        );

        let rdy = pr_event(&h, ready(HEAD)).await;
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert!(
            rdy["reason"].as_str().unwrap().contains("could not verify whether the configured GitHub App routes"),
            "{rdy}"
        );
        assert!(cards(&h).is_empty());
        assert_eq!(to(&h, TICKET).len(), 1, "ready refusal must not send a second wake to trigger inspan-merger");
    }

    #[tokio::test]
    async fn non_routed_github_repo_gitlab_mr_and_loose_pr_are_unaffected() {
        let (app, api) = start_app("acme-agents", &[REPO]).await;
        let gl_host = "gitlab.acme.example";
        let gl_path = "acme/platform/widgets";
        let gl_key = format!("{gl_host}/{gl_path}");
        let h = setup_with_app(merge_and_deploy(), &api, json!({"forges": {gl_host: {"kind": "gitlab"}}})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;

        // 1. Non-routed GitHub repository (not in the App's installation).
        let other_repo = "acme/gadgets";
        set_authored_pr(&h, other_repo, 9, HEAD, json!({"__typename": "User", "login": "alice"}));
        h.github.update_pr(other_repo, 9, json!({"body": GOOD.replace("Refs #41", "Refs acme/widgets#41")}));
        let open_gh = pr_event(
            &h,
            json!({"event": "opened", "repo": other_repo, "pr": 9, "head": HEAD, "publishing": PUBLISHING, "checks": "pending"}),
        )
        .await;
        assert_eq!(open_gh["status"], "open", "{open_gh}");
        let rdy_gh = pr_event(&h, json!({"event": "ready", "repo": other_repo, "pr": 9, "head": HEAD})).await;
        assert_eq!(rdy_gh["status"], "gated", "{rdy_gh}");
        assert_eq!(app.app_calls.load(Ordering::SeqCst), 0, "non-routed repo should not query /app");

        // 2. Tracked GitLab merge request on a fresh worker: never touches the GitHub App server.
        let gl_worker = "mcp:gl-worker";
        let mut th = thread(gl_worker, "idle", T0);
        th["projectId"] = json!("proj:widgets");
        h.fake.put(th);
        h.wf(
            TICKET,
            "openChild",
            json!({"role": "worker", "label": "#41 GL 1/1", "issue": "acme/widgets#41", "part": "1/1", "pr": pr_format()}),
        )
        .await;
        h.wf(gl_worker, "join", json!({"parent": TICKET, "label": "#41 GL 1/1", "role": "worker"})).await;
        let mut mr = gitlab_mr(HEAD, "mergeable");
        mr["description"] = json!(GOOD.replace("Refs #41", "Refs acme/widgets#41"));
        h.gitlab.set_mr(gl_host, gl_path, 5, mr);
        h.gitlab.set_files(gl_host, gl_path, 5, &["src/lib.rs"]);
        h.gitlab.set_pipeline(gl_host, gl_path, 5, "success");
        let calls_before = app.repo_calls.load(Ordering::SeqCst);
        let open_gl = h
            .wf(
                gl_worker,
                "pr",
                json!({"event": "opened", "repo": gl_key, "pr": 5, "head": HEAD, "publishing": PUBLISHING, "checks": "pending"}),
            )
            .await;
        assert_eq!(open_gl["status"], "open", "{open_gl}");
        let rdy_gl = h.wf(gl_worker, "pr", json!({"event": "ready", "repo": gl_key, "pr": 5, "head": HEAD})).await;
        assert_eq!(rdy_gl["status"], "gated", "{rdy_gl}");
        assert_eq!(app.repo_calls.load(Ordering::SeqCst), calls_before, "GitLab must not query GitHub App");

        // 3. Unlinked loose PR report on a routed GitHub repository stays loose.
        let solo = "mcp:solo";
        h.fake.put(thread(solo, "idle", T0));
        let issue_url = "https://github.com/acme/widgets/issues/99";
        let code = format!("async () => wf.issue({{ url: '{issue_url}', title: 'Standalone fix' }})");
        assert_eq!(result(&h.exec_as(solo, &code).await)["added"], true);
        h.fake.set_prs(solo, vec![pull_request(REPO, 12, "open")]);
        let loose = h.wf(solo, "pr", json!({"event": "opened", "repo": REPO, "pr": 12, "head": HEAD})).await;
        assert_eq!(loose["status"], "loose", "{loose}");
    }

    #[tokio::test]
    async fn rebind_during_opened_author_read_returns_superseded_without_polluting_new_ticket() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        let ticket2 = "mcp:ticket-2";
        h.fake.put(thread(ticket2, "idle", T0));
        h.wf(ticket2, "join", json!({"parent": BOARD, "label": "widgets#99", "role": "ticket"})).await;
        h.wf(
            ticket2,
            "openChild",
            json!({"role": "worker", "label": "#99 PR 1/1", "issue": "acme/widgets#99", "part": "1/1", "pr": pr_format()}),
        )
        .await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        h.github.set_delay(std::time::Duration::from_millis(120));

        let open_fut = pr_event(&h, opened(HEAD));
        let rebind_fut = async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            h.wf(WORKER, "join", json!({"parent": ticket2, "label": "#99 PR 1/1", "role": "worker"})).await;
        };
        let (open, ()) = tokio::join!(open_fut, rebind_fut);

        assert_eq!(open["status"], "superseded", "{open}");
        let ln = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(ln.parent, ticket2);
        assert!(ln.pr.is_none(), "stale opened must not attach PR #7 to the new ticket: {:?}", ln.pr);
        assert!(to(&h, ticket2).is_empty());
    }

    #[tokio::test]
    async fn ready_refuses_when_forge_read_fails_on_app_routed_repo() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let gate_never =
            json!({"delivery": {"steps": [{"id": "merge", "kind": "builtin", "gate": "never", "scope": "pr"}]}});
        let h = setup_with_app(gate_never, &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        h.github.fault(Rule::on("read").fail(Failure::refused("transient graphql error")));

        let r = pr_event(&h, ready(HEAD)).await;

        assert_eq!(r["status"], "refused", "{r}");
        assert!(r["reason"].as_str().unwrap().contains("could not verify acme/widgets#7's author"), "{r}");
        assert!(cards(&h).is_empty());
        assert!(to(&h, TICKET).is_empty(), "unreadable author on routed repo must never send a merge gate to ticket");
    }

    #[tokio::test]
    async fn mismatch_refusal_retires_existing_merge_card_and_blocks_wf_merge_and_advance() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let gated = pr_event(&h, ready(HEAD)).await;
        assert_eq!(gated["status"], "gated", "{gated}");
        assert_eq!(cards(&h).len(), 1);

        // Enable githubApp routing on live config reload while card + worker tracking exist.
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let raw = json!({
            "githubApp": GithubAppConfig {
                app_id: AppId::Number(12345),
                private_key_path: key_path,
                installations: BTreeMap::new(),
                api_url: Some(api),
            }
        });
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();

        let merge_calls = || {
            h.github.operations().into_iter().filter(|o| o == "mergePullRequest" || o == "enqueuePullRequest").count()
        };

        // 1. wf.merge refuses the tracked human-authored worker PR.
        let merged = h.wf(TICKET, "merge", json!({"repo": REPO, "pr": 7, "head": HEAD, "method": "rebase"})).await;
        assert_eq!(merged["status"], "refused", "{merged}");
        assert!(merged["reason"].as_str().unwrap().contains("acme-agents[bot]"), "{merged}");
        assert_eq!(merge_calls(), 0);

        // 2. A pending MergeWait on that tracked worker PR is refused and retired by reconcile::advance.
        h.app
            .store
            .merge_wait_put(&inspan::store::MergeWait {
                repo: REPO.into(),
                pr: 7,
                head: HEAD.into(),
                pull_request_id: h.github.pr(REPO, 7)["id"].as_str().unwrap_or("PR_7").into(),
                method: Some("REBASE".into()),
                thread: Some(TICKET.into()),
                label: Some("widgets#41".into()),
                merge_state: "CLEAN".into(),
                at: T0.into(),
                status: inspan::store::WaitStatus::Waiting,
                approval: "ap1".into(),
                failures: 0,
                last_error: None,
                advancing: None,
            })
            .unwrap();
        h.app.wf.reconcile().await.unwrap();
        assert_eq!(merge_calls(), 0, "reconcile::advance must not merge a misattributed worker PR");
        assert!(h.app.store.merge_wait_get(REPO, 7).unwrap().is_none(), "stale MergeWait must be retired");

        // 3. wf.pr ready refuses #7, retires its existing open merge card, and releases ln.pr.
        let rdy = pr_event(&h, ready(HEAD)).await;
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert!(
            cards(&h).iter().all(|c| c["kind"] != "gate"),
            "existing merge gate card must be retired on mismatch refusal: {:?}",
            cards(&h)
        );
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none());
    }

    #[tokio::test]
    async fn unverified_opened_stays_provisional_and_allows_clean_primary_reopen() {
        let (app, api) = start_app("acme-agents", &[REPO]).await;
        *app.fail_repo.lock().unwrap() = Some(500);
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        // First opened hits 500: falls back to ticket without claiming ln.pr.
        let first = pr_event(&h, opened(HEAD)).await;
        assert_eq!(first["status"], "ticket", "{first}");
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none(), "unverified opened must not claim ln.pr");

        // App API recovers; checking #7 refuses it, and reopening #8 registers as primary PR.
        *app.fail_repo.lock().unwrap() = None;
        let refused = pr_event(&h, opened(HEAD)).await;
        assert_eq!(refused["status"], "refused", "{refused}");
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none());

        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        let reopened = pr_event(
            &h,
            json!({"event": "opened", "repo": REPO, "pr": 8, "head": HEAD, "publishing": PUBLISHING, "checks": "pending"}),
        )
        .await;
        assert_eq!(reopened["status"], "open", "{reopened}");
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().number, 8);
    }

    #[tokio::test]
    async fn same_parent_rejoin_during_opened_returns_superseded_without_attaching_pr() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        let before = h.app.store.link_get(WORKER).unwrap().unwrap();
        h.github.set_delay(std::time::Duration::from_millis(120));

        let open_fut = pr_event(&h, opened(HEAD));
        let rejoin_fut = async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            h.wf(
                WORKER,
                "join",
                json!({"parent": TICKET, "label": "#99 PR 1/1", "role": "worker", "issue": "acme/widgets#99"}),
            )
            .await;
        };
        let (open, ()) = tokio::join!(open_fut, rejoin_fut);

        assert_eq!(open["status"], "superseded", "{open}");
        let after = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(after.parent, TICKET);
        assert_eq!(after.opened_seq, before.opened_seq, "same-parent rejoin keeps opened_seq");
        assert!(after.binding > before.binding, "same-parent rejoin increments binding");
        assert!(after.pr.is_none(), "stale opened must not attach PR #7 to the new binding: {:?}", after.pr);
    }

    #[tokio::test]
    async fn refusal_retires_retry_report_card_and_blocks_standalone_wf_merge_after_primary_cleared() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");

        // Enable githubApp routing, then let reconcile raise a merge-retry report card for a pending wait.
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let raw = json!({
            "githubApp": GithubAppConfig {
                app_id: AppId::Number(12345),
                private_key_path: key_path,
                installations: BTreeMap::new(),
                api_url: Some(api),
            }
        });
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();

        h.app
            .store
            .merge_wait_put(&inspan::store::MergeWait {
                repo: REPO.into(),
                pr: 7,
                head: HEAD.into(),
                pull_request_id: h.github.pr(REPO, 7)["id"].as_str().unwrap_or("PR_7").into(),
                method: Some("REBASE".into()),
                thread: Some(TICKET.into()),
                label: Some("widgets#41".into()),
                merge_state: "CLEAN".into(),
                at: T0.into(),
                status: inspan::store::WaitStatus::Waiting,
                approval: "ap1".into(),
                failures: 0,
                last_error: None,
                advancing: None,
            })
            .unwrap();
        h.app.wf.reconcile().await.unwrap();
        assert!(
            cards(&h).iter().any(|c| c["kind"] == "report"),
            "reconcile failure creates a retry report card: {:?}",
            cards(&h)
        );

        // wf.pr ready refuses #7: retires the retry report card, clears ln.pr, and retains refused provenance.
        let rdy = pr_event(&h, ready(HEAD)).await;
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert!(cards(&h).is_empty(), "retry report card must be retired on mismatch refusal: {:?}", cards(&h));
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none());

        // Standalone wf.merge is STILL refused even after ln.pr was cleared.
        let merged = h.wf(TICKET, "merge", json!({"repo": REPO, "pr": 7, "head": HEAD, "method": "rebase"})).await;
        assert_eq!(merged["status"], "refused", "{merged}");
        assert!(merged["reason"].as_str().unwrap().contains("acme-agents[bot]"), "{merged}");
        let merge_calls =
            h.github.operations().into_iter().filter(|o| o == "mergePullRequest" || o == "enqueuePullRequest").count();
        assert_eq!(merge_calls, 0);
    }

    #[tokio::test]
    async fn refusing_followup_mismatch_preserves_primary_worker_merge_gate() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let gated = pr_event(&h, ready(HEAD)).await;
        assert_eq!(gated["status"], "gated", "{gated}");
        assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));
        assert_eq!(cards(&h).len(), 1);

        // Worker reports a human-authored follow-up PR #8 while #7 is waiting for merge approval.
        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "User", "login": "alice"}));
        let followup = pr_event(&h, json!({"event": "ready", "repo": REPO, "pr": 8, "head": HEAD})).await;
        assert_eq!(followup["status"], "refused", "{followup}");

        assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"), "primary PR's worker merge gate must stay intact");
        assert_eq!(cards(&h).len(), 1, "primary PR's merge card must stay open: {:?}", cards(&h));
        let ln = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(ln.pr.unwrap().number, 7);
    }

    #[tokio::test]
    async fn refused_primary_with_followups_frees_primary_slot_and_preserves_followups() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));

        // Before githubApp is enabled, worker tracks primary #7 and follow-up #8.
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let mut ln = h.app.store.link_get(WORKER).unwrap().unwrap();
        ln.pr.as_mut().unwrap().followups.push((REPO.into(), 8));
        h.app.store.link_save(&ln).unwrap();

        // Enable githubApp routing and refuse primary #7.
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let raw = json!({
            "githubApp": GithubAppConfig {
                app_id: AppId::Number(12345),
                private_key_path: key_path,
                installations: BTreeMap::new(),
                api_url: Some(api),
            }
        });
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();

        let refused = pr_event(&h, ready(HEAD)).await;
        assert_eq!(refused["status"], "refused", "{refused}");
        let mid = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
        assert!(mid.primary_refused, "primary slot must be released while keeping followups: {mid:?}");
        assert_eq!(mid.followups, vec![(REPO.to_string(), 8)]);

        // Reopen App-authored #9: claims the primary slot cleanly (not as a follow-up) and preserves #8.
        set_authored_pr(&h, REPO, 9, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        let reopened = pr_event(
            &h,
            json!({"event": "opened", "repo": REPO, "pr": 9, "head": HEAD, "publishing": PUBLISHING, "checks": "pending"}),
        )
        .await;
        assert_eq!(reopened["status"], "open", "{reopened}");
        let after = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
        assert_eq!(after.number, 9);
        assert!(!after.primary_refused);
        assert_eq!(after.followups, vec![(REPO.to_string(), 8)]);
    }

    #[tokio::test]
    async fn reconcile_advance_aborts_when_app_switches_and_ready_refuses_mid_read() {
        let (_app_a, api_a) = start_app("acme-app-a", &[REPO]).await;
        let (_app_b, api_b) = start_app("acme-app-b", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api_a, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-app-a"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");

        h.app
            .store
            .merge_wait_put(&inspan::store::MergeWait {
                repo: REPO.into(),
                pr: 7,
                head: HEAD.into(),
                pull_request_id: h.github.pr(REPO, 7)["id"].as_str().unwrap_or("PR_7").into(),
                method: Some("REBASE".into()),
                thread: Some(TICKET.into()),
                label: Some("widgets#41".into()),
                merge_state: "CLEAN".into(),
                at: T0.into(),
                status: inspan::store::WaitStatus::Waiting,
                approval: "ap1".into(),
                failures: 0,
                last_error: None,
                advancing: None,
            })
            .unwrap();

        // Delay GitHub reads so reconcile::advance is in flight on its author view while we switch to App B
        // and refuse PR #7 via wf.pr ready.
        h.github.set_delay(std::time::Duration::from_millis(120));
        let key_path = h.dir.path().join("agent-app.pem");
        let rec_fut = h.app.wf.reconcile();
        let switch_and_refuse = async {
            // Let reconcile finish its initial view (~120ms) and enter advance's author view.
            tokio::time::sleep(std::time::Duration::from_millis(160)).await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(67890),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api_b),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            h.github.set_delay(std::time::Duration::ZERO);
            pr_event(&h, ready(HEAD)).await
        };
        let (rec, rdy) = tokio::join!(rec_fut, switch_and_refuse);
        rec.unwrap();
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert_eq!(rdy["expectedAuthor"], "acme-app-b[bot]", "{rdy}");
        let merge_calls =
            h.github.operations().into_iter().filter(|o| o == "mergePullRequest" || o == "enqueuePullRequest").count();
        assert_eq!(merge_calls, 0, "reconcile::advance must abort merge after concurrent App switch and refusal");
    }

    #[tokio::test]
    async fn ticket_rejoin_during_ready_returns_superseded_without_opening_gate() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");

        h.github.set_delay(std::time::Duration::from_millis(120));
        let ready_fut = pr_event(&h, ready(HEAD));
        let rejoin_ticket = async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            h.wf(
                TICKET,
                "join",
                json!({"parent": BOARD, "label": "widgets#99", "role": "ticket", "issue": "acme/widgets#99"}),
            )
            .await;
        };
        let (rdy, ()) = tokio::join!(ready_fut, rejoin_ticket);

        assert_eq!(rdy["status"], "superseded", "{rdy}");
        assert!(
            cards(&h).is_empty(),
            "superseded ready must not open a merge card under the new ticket: {:?}",
            cards(&h)
        );
        assert_eq!(gate_of(&h, TICKET), None);
        assert_eq!(gate_of(&h, WORKER), None);
    }

    #[tokio::test]
    async fn updated_on_refused_primary_is_refused_and_does_not_reclaim_primary_slot() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let mut ln = h.app.store.link_get(WORKER).unwrap().unwrap();
        ln.pr.as_mut().unwrap().followups.push((REPO.into(), 8));
        h.app.store.link_save(&ln).unwrap();

        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let raw = json!({
            "githubApp": GithubAppConfig {
                app_id: AppId::Number(12345),
                private_key_path: key_path,
                installations: BTreeMap::new(),
                api_url: Some(api),
            }
        });
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();

        assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "refused");
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().primary_refused);

        // Sending wf.pr updated for the refused human PR #7 must be refused and keep primary_refused = true.
        set_authored_pr(&h, REPO, 7, MOVED, json!({"__typename": "User", "login": "alice"}));
        let upd = pr_event(&h, json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await;
        assert_eq!(upd["status"], "refused", "{upd}");
        let mid = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
        assert!(mid.primary_refused, "updated on refused primary must not reclaim primary slot: {mid:?}");
        assert_eq!(mid.followups, vec![(REPO.to_string(), 8)]);

        // Reopening App-authored #9 still claims the primary slot cleanly.
        set_authored_pr(&h, REPO, 9, MOVED, json!({"__typename": "Bot", "login": "acme-agents"}));
        let reopened = pr_event(
            &h,
            json!({"event": "opened", "repo": REPO, "pr": 9, "head": MOVED, "publishing": PUBLISHING, "checks": "pending"}),
        )
        .await;
        assert_eq!(reopened["status"], "open", "{reopened}");
        let after = h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap();
        assert_eq!(after.number, 9);
        assert!(!after.primary_refused);
    }

    #[tokio::test]
    async fn refusal_during_unconfirmed_queue_request_cannot_resurrect_dropped_answer() {
        let (_app_a, api_a) = start_app("acme-app-a", &[REPO]).await;
        let (_app_b, api_b) = start_app("acme-app-b", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api_a, json!({})).await;
        let mut fmt = pr_format();
        fmt["method"] = json!("rebase");
        ticket_and_worker(&h, "1/1", Some(fmt)).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-app-a"}));
        h.github.update_pr(REPO, 7, json!({"isMergeQueueEnabled": true, "mergeStateStatus": "CLEAN"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let card = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();

        // Pause enqueuePullRequest with a deterministic gate and fail with Failure::down so merge_read hits Landed::Unconfirmed -> hold.
        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("enqueuePullRequest").gate(&gate));
        h.github.fault(Rule::on("enqueuePullRequest").fail(Failure::down("connection reset")));
        let key_path = h.dir.path().join("agent-app.pem");
        let answer_fut = h.app.wf.answer(&card, "merge");
        let refuse_mid_enqueue = async {
            gate.arrived().await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(67890),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api_b),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            let rdy = pr_event(&h, ready(HEAD)).await;
            gate.release();
            rdy
        };
        let (ans, rdy) = tokio::join!(answer_fut, refuse_mid_enqueue);
        let ans = ans.unwrap();
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert_eq!(ans["merge"]["status"], "refused", "unconfirmed queue after refusal must refuse: {ans}");
        assert_eq!(
            h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(),
            None,
            "dropped answer must not be resurrected"
        );
        assert!(h.app.store.merge_wait_get(REPO, 7).unwrap().is_none(), "no MergeWait may be recorded after refusal");
    }

    #[tokio::test]
    async fn worker_gate_tracks_owning_pr_across_followup_fallback_and_primary_refusal() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "User", "login": "alice"}));

        // Open primary #7, then send ready for follow-up #8 on ticket fallback -> sets worker merge gate for #8.
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let fu_ready = pr_event(&h, json!({"event": "ready", "repo": REPO, "pr": 8, "head": HEAD})).await;
        assert_eq!(fu_ready["status"], "ticket", "{fu_ready}");
        let wl = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(wl.gate.as_deref(), Some("merge"));
        assert_eq!(wl.worker_gate_pr, Some((REPO.to_string(), 8)));

        // Enable githubApp routing. Refusing primary #7 must NOT clear #8's worker merge gate.
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let raw = json!({
            "githubApp": GithubAppConfig {
                app_id: AppId::Number(12345),
                private_key_path: key_path,
                installations: BTreeMap::new(),
                api_url: Some(api),
            }
        });
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();

        assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "refused");
        let after_primary = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(after_primary.gate.as_deref(), Some("merge"), "refusing #7 must keep #8's merge gate");
        assert_eq!(after_primary.worker_gate_pr, Some((REPO.to_string(), 8)));

        // Refusing follow-up #8 DOES clear #8's worker merge gate.
        assert_eq!(
            pr_event(&h, json!({"event": "ready", "repo": REPO, "pr": 8, "head": HEAD})).await["status"],
            "refused"
        );
        let after_followup = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(after_followup.gate, None, "refusing #8 must clear its merge gate");
        assert_eq!(after_followup.worker_gate_pr, None);
    }

    #[tokio::test]
    async fn provisional_opened_persists_worker_provenance_for_standalone_wf_merge() {
        let (app, api) = start_app("acme-agents", &[REPO]).await;
        *app.fail_repo.lock().unwrap() = Some(500);
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let open = pr_event(&h, opened(HEAD)).await;
        assert_eq!(open["status"], "ticket", "{open}");
        assert!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none(), "provisional opened leaves ln.pr unset");

        // App API recovers; standalone wf.merge from the ticket must STILL enforce authorship.
        *app.fail_repo.lock().unwrap() = None;
        let merged = h.wf(TICKET, "merge", json!({"repo": REPO, "pr": 7, "head": HEAD, "method": "rebase"})).await;
        assert_eq!(merged["status"], "refused", "{merged}");
        assert!(merged["reason"].as_str().unwrap().contains("acme-agents[bot]"), "{merged}");
        let merge_calls =
            h.github.operations().into_iter().filter(|o| o == "mergePullRequest" || o == "enqueuePullRequest").count();
        assert_eq!(merge_calls, 0);
    }

    #[tokio::test]
    async fn reconcile_advance_refuses_when_author_read_returns_different_pr_node_id() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let orig_id = h.github.pr(REPO, 7)["id"].as_str().unwrap().to_string();

        h.app
            .store
            .merge_wait_put(&inspan::store::MergeWait {
                repo: REPO.into(),
                pr: 7,
                head: HEAD.into(),
                pull_request_id: orig_id,
                method: Some("REBASE".into()),
                thread: Some(TICKET.into()),
                label: Some("widgets#41".into()),
                merge_state: "CLEAN".into(),
                at: T0.into(),
                status: inspan::store::WaitStatus::Waiting,
                approval: "ap1".into(),
                failures: 0,
                last_error: None,
                advancing: None,
            })
            .unwrap();

        // After reconcile's initial view succeeds with orig_id, swap the PR node ID before advance's author read.
        h.github.set_delay(std::time::Duration::from_millis(120));
        let rec_fut = h.app.wf.reconcile();
        let swap_node = async {
            tokio::time::sleep(std::time::Duration::from_millis(130)).await;
            h.github.update_pr(REPO, 7, json!({"id": "PR_DIFFERENT_REPO_NODE"}));
        };
        let (rec, ()) = tokio::join!(rec_fut, swap_node);
        rec.unwrap();

        let merge_calls =
            h.github.operations().into_iter().filter(|o| o == "mergePullRequest" || o == "enqueuePullRequest").count();
        assert_eq!(merge_calls, 0, "reconcile::advance must refuse when author read returns a different PR node ID");
        assert!(h.app.store.merge_wait_get(REPO, 7).unwrap().is_none(), "mismatched node ID wait must be retired");
    }

    #[tokio::test]
    async fn relay_false_ready_fallback_returns_superseded_when_ticket_rejoins_mid_read() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(
            merge_and_deploy(),
            &api,
            json!({"roles": {"ticket": {"children": {"worker": {"relay": false}}}}}),
        )
        .await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));

        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").call(1).gate(&gate));
        let ready_fut = pr_event(&h, ready(HEAD));
        let rejoin_ticket = async {
            gate.arrived().await;
            h.wf(
                TICKET,
                "join",
                json!({"parent": BOARD, "label": "widgets#99", "role": "ticket", "issue": "acme/widgets#99"}),
            )
            .await;
            gate.release();
        };
        let (rdy, ()) = tokio::join!(ready_fut, rejoin_ticket);

        assert_eq!(rdy["status"], "superseded", "{rdy}");
        assert!(to(&h, TICKET).is_empty(), "superseded relay:false fallback must not deliver to rejoined ticket");
        assert_eq!(gate_of(&h, WORKER), None);
    }

    #[tokio::test]
    async fn followup_ready_body_naming_primary_pr_still_tracks_followup_gate_ownership() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "User", "login": "alice"}));

        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        // Follow-up #8's body explicitly links primary #7 too, so card_pr() would see two PRs and return None.
        let fu_ready = pr_event(
            &h,
            json!({
                "event": "ready",
                "repo": REPO,
                "pr": 8,
                "head": HEAD,
                "body": "Follows up on https://github.com/acme/widgets/pull/7"
            }),
        )
        .await;
        assert_eq!(fu_ready["status"], "ticket", "{fu_ready}");
        let wl = h.app.store.link_get(WORKER).unwrap().unwrap();
        assert_eq!(wl.gate.as_deref(), Some("merge"));
        assert_eq!(wl.worker_gate_pr, Some((REPO.to_string(), 8)));

        // Enable githubApp: refusing primary #7 keeps #8's gate; refusing #8 clears it.
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let raw = json!({
            "githubApp": GithubAppConfig {
                app_id: AppId::Number(12345),
                private_key_path: key_path,
                installations: BTreeMap::new(),
                api_url: Some(api),
            }
        });
        std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
        h.app.wf.reload_config().await.unwrap();

        assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "refused");
        assert_eq!(gate_of(&h, WORKER).as_deref(), Some("merge"));
        assert_eq!(
            pr_event(&h, json!({"event": "ready", "repo": REPO, "pr": 8, "head": HEAD})).await["status"],
            "refused"
        );
        assert_eq!(gate_of(&h, WORKER), None);
    }

    #[tokio::test]
    async fn ready_returns_superseded_when_github_app_reloads_mid_read() {
        let (_app_a, api_a) = start_app("acme-app-a", &[REPO]).await;
        let (_app_b, api_b) = start_app("acme-app-b", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api_a, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-app-a"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");

        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").call(1).gate(&gate));
        let key_path = h.dir.path().join("agent-app.pem");
        let ready_fut = pr_event(&h, ready(HEAD));
        let reload_app = async {
            gate.arrived().await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(67890),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api_b),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            gate.release();
        };
        let (rdy, ()) = tokio::join!(ready_fut, reload_app);

        assert_eq!(rdy["status"], "superseded", "{rdy}");
        assert!(cards(&h).is_empty(), "stale App A read must not open a merge card after reload to App B");
        assert_eq!(gate_of(&h, TICKET), None);
    }

    #[tokio::test]
    async fn app_reload_during_in_flight_enqueue_preserves_unconfirmed_observation() {
        let (_app_a, api_a) = start_app("acme-app-a", &[REPO]).await;
        let (_app_b, api_b) = start_app("acme-app-b", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api_a, json!({})).await;
        let mut fmt = pr_format();
        fmt["method"] = json!("rebase");
        ticket_and_worker(&h, "1/1", Some(fmt)).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-app-a"}));
        h.github.update_pr(REPO, 7, json!({"isMergeQueueEnabled": true, "mergeStateStatus": "CLEAN"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let card = pr_event(&h, ready(HEAD)).await["card"].as_str().unwrap().to_string();

        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("enqueuePullRequest").gate(&gate));
        h.github.fault(Rule::on("enqueuePullRequest").fail(Failure::down("connection reset")));
        let key_path = h.dir.path().join("agent-app.pem");
        let answer_fut = h.app.wf.answer(&card, "merge");
        let reload_only = async {
            gate.arrived().await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(67890),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api_b),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            gate.release();
        };
        let (ans, ()) = tokio::join!(answer_fut, reload_only);
        let ans = ans.unwrap();
        assert_eq!(
            ans["merge"]["status"], "waiting",
            "unconfirmed submitted queue request must preserve observation: {ans}"
        );
        assert_eq!(ans["merge"]["unconfirmed"], true, "{ans}");
        let wait = h.app.store.merge_wait_get(REPO, 7).unwrap().expect("WaitStatus::Sent must stay recorded");
        assert_eq!(wait.status, inspan::store::WaitStatus::Sent);
    }

    #[tokio::test]
    async fn reconcile_advance_after_in_flight_refusal_does_not_recreate_retry_report() {
        let (_app_a, api_a) = start_app("acme-app-a", &[REPO]).await;
        let (_app_b, api_b) = start_app("acme-app-b", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api_a, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-app-a"}));
        assert_eq!(pr_event(&h, opened(HEAD)).await["status"], "open");
        let orig_id = h.github.pr(REPO, 7)["id"].as_str().unwrap().to_string();

        h.app
            .store
            .merge_wait_put(&inspan::store::MergeWait {
                repo: REPO.into(),
                pr: 7,
                head: HEAD.into(),
                pull_request_id: orig_id,
                method: Some("REBASE".into()),
                thread: Some(TICKET.into()),
                label: Some("widgets#41".into()),
                merge_state: "CLEAN".into(),
                at: T0.into(),
                status: inspan::store::WaitStatus::Waiting,
                approval: "ap1".into(),
                failures: 2,
                last_error: None,
                advancing: None,
            })
            .unwrap();

        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("mergePullRequest").gate(&gate));
        h.github.fault(Rule::on("mergePullRequest").fail(Failure::refused("branch protection failed")));
        let key_path = h.dir.path().join("agent-app.pem");
        let rec_fut = h.app.wf.reconcile();
        let refuse_in_flight = async {
            gate.arrived().await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(67890),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api_b),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            let rdy = pr_event(&h, ready(HEAD)).await;
            gate.release();
            rdy
        };
        let (rec, rdy) = tokio::join!(rec_fut, refuse_in_flight);
        rec.unwrap();
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert!(
            cards(&h).is_empty(),
            "in-flight merge failure after refusal must not recreate a retry report card: {:?}",
            cards(&h)
        );
        assert!(h.app.store.merge_wait_get(REPO, 7).unwrap().is_none());
    }

    #[tokio::test]
    async fn relay_false_ready_fallback_returns_superseded_on_mid_read_adoption() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(
            merge_and_deploy(),
            &api,
            json!({"roles": {"ticket": {"children": {"worker": {"relay": false}}}}}),
        )
        .await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        let heir = "mcp:heir";
        h.fake.put(thread(heir, "idle", T0));
        h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 heir", "role": "ticket"})).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));

        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").call(1).gate(&gate));
        let ready_fut = pr_event(&h, ready(HEAD));
        let adopt_fut = async {
            gate.arrived().await;
            h.wf(heir, "adopt", json!({"from": TICKET})).await;
            gate.release();
        };
        let (rdy, ()) = tokio::join!(ready_fut, adopt_fut);

        assert_eq!(rdy["status"], "superseded", "{rdy}");
        assert!(to(&h, heir).is_empty(), "superseded fallback ready must not wake adopting ticket");
        assert_eq!(gate_of(&h, WORKER), None);
    }

    #[tokio::test]
    async fn opened_superseded_by_app_enable_mid_read_leaves_primary_slot_unset() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").call(1).gate(&gate));
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let open_fut = pr_event(&h, opened(HEAD));
        let enable_app = async {
            gate.arrived().await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(12345),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            gate.release();
        };
        let (open, ()) = tokio::join!(open_fut, enable_app);

        assert_eq!(open["status"], "superseded", "{open}");
        assert!(
            h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none(),
            "superseded opened must not occupy ln.pr before policy check"
        );

        // Replacement App-authored #8 opens cleanly as primary PR.
        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "Bot", "login": "acme-agents"}));
        let open8 = pr_event(
            &h,
            json!({"event": "opened", "repo": REPO, "pr": 8, "head": HEAD, "publishing": PUBLISHING, "checks": "pending"}),
        )
        .await;
        assert_eq!(open8["status"], "open", "{open8}");
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.unwrap().number, 8);
    }

    #[tokio::test]
    async fn reconcile_advance_policy_switch_mid_read_resets_advancing_without_revoking_live_approval() {
        let (_app_a, api_a) = start_app("acme-app-a", &[REPO]).await;
        let (_app_b, api_b) = start_app("acme-app-b", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api_a, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        // Authored by App B, so App A's author read returns a mismatch, while operator switches to App B mid-read.
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "Bot", "login": "acme-app-b"}));
        let orig_id = h.github.pr(REPO, 7)["id"].as_str().unwrap().to_string();
        h.app.store.meta_set("worker_pr_provenance:acme/widgets#7", T0).unwrap();
        h.app
            .store
            .merge_wait_put(&inspan::store::MergeWait {
                repo: REPO.into(),
                pr: 7,
                head: HEAD.into(),
                pull_request_id: orig_id,
                method: Some("REBASE".into()),
                thread: Some(TICKET.into()),
                label: Some("widgets#41".into()),
                merge_state: "CLEAN".into(),
                at: T0.into(),
                status: inspan::store::WaitStatus::Waiting,
                approval: "ap1".into(),
                failures: 0,
                last_error: None,
                advancing: None,
            })
            .unwrap();

        // Gate the 1st `read` call (advance's author view; reconcile's initial batch read is op `reconcile`).
        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").call(1).gate(&gate));
        let key_path = h.dir.path().join("agent-app.pem");
        let rec_fut = h.app.wf.reconcile();
        let switch_to_b = async {
            gate.arrived().await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(67890),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api_b),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            gate.release();
        };
        let (rec, ()) = tokio::join!(rec_fut, switch_to_b);
        rec.unwrap();

        // Stale App A mismatch must NOT revoke or retire the live wait; advancing is reset for the next pass.
        let wait = h.app.store.merge_wait_get(REPO, 7).unwrap().expect("live wait must survive stale-policy error");
        assert_eq!(wait.advancing, None, "advancing must reset so next reconcile checks under App B");
        assert!(cards(&h).is_empty(), "stale App A mismatch must not raise a failure report card: {:?}", cards(&h));
    }

    #[tokio::test]
    async fn wf_merge_reports_merged_after_manual_maintainer_merge_at_requested_head() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(merge_and_deploy(), &api, json!({})).await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        h.app.store.meta_set("worker_pr_provenance:acme/widgets#7", T0).unwrap();
        h.github.update_pr(REPO, 7, json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}}));

        let merged = h.wf(TICKET, "merge", json!({"repo": REPO, "pr": 7, "head": HEAD, "method": "rebase"})).await;
        assert_eq!(merged["status"], "merged", "completed manual merge must report merged, not refused: {merged}");
        assert_eq!(merged["commit"], MOVED, "{merged}");
    }

    #[tokio::test]
    async fn fallback_ready_refuses_closed_pr_instead_of_opening_merge_gate() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup_with_app(
            merge_and_deploy(),
            &api,
            json!({"roles": {"ticket": {"children": {"worker": {"relay": false}}}}}),
        )
        .await;
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        h.github.update_pr(REPO, 7, json!({"state": "CLOSED"}));

        let rdy = pr_event(&h, ready(HEAD)).await;
        assert_eq!(rdy["status"], "refused", "{rdy}");
        assert!(rdy["reason"].as_str().unwrap().contains("closed"), "{rdy}");
        assert!(to(&h, TICKET).is_empty(), "closed PR on fallback ready must not open a merge gate on ticket");
        assert_eq!(gate_of(&h, WORKER), None);
    }

    #[tokio::test]
    async fn opened_fallback_superseded_by_app_enable_leaves_primary_slot_unset() {
        let (_app, api) = start_app("acme-agents", &[REPO]).await;
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        // no_ci opened hits opened_fallback -> Wf::send; enable githubApp mid-read so Wf::send supersedes atomically.
        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").call(1).gate(&gate));
        let key_path = h.dir.path().join("agent-app.pem");
        std::fs::write(&key_path, test_rsa_key()).unwrap();
        let mut op = opened(HEAD);
        op["checks"] = json!("none");
        let open_fut = pr_event(&h, op);
        let enable_app = async {
            gate.arrived().await;
            let raw = json!({
                "githubApp": GithubAppConfig {
                    app_id: AppId::Number(12345),
                    private_key_path: key_path,
                    installations: BTreeMap::new(),
                    api_url: Some(api),
                }
            });
            std::fs::write(h.dir.path().join("inspan-config.json"), raw.to_string()).unwrap();
            h.app.wf.reload_config().await.unwrap();
            gate.release();
        };
        let (open, ()) = tokio::join!(open_fut, enable_app);

        assert_eq!(open["status"], "superseded", "{open}");
        assert!(
            h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none(),
            "superseded opened_fallback must never leave PR #7 in ln.pr"
        );
        assert!(to(&h, TICKET).is_empty());
    }

    #[tokio::test]
    async fn opened_fallback_adopted_by_closed_ticket_supersedes_without_claiming_slot() {
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let heir = "mcp:heir-closed";
        h.fake.put(thread(heir, "idle", T0));
        let gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").call(1).gate(&gate));
        let mut op = opened(HEAD);
        op["checks"] = json!("none");
        let open_fut = pr_event(&h, op);
        let adopt_and_close = async {
            gate.arrived().await;
            h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#41 heir", "role": "ticket"})).await;
            h.wf(heir, "adopt", json!({"from": TICKET})).await;
            h.wf(heir, "send", json!({"kind": "handoff", "body": "ticket closed before fallback finished"})).await;
            gate.release();
        };
        let (open, ()) = tokio::join!(open_fut, adopt_and_close);

        assert_eq!(open["status"], "superseded", "{open}");
        assert!(
            h.app.store.link_get(WORKER).unwrap().unwrap().pr.is_none(),
            "adopted-by-closed-ticket opened_fallback must not claim the primary PR slot"
        );
        assert!(to(&h, heir).is_empty(), "closed adopting ticket must not be woken");
    }

    #[tokio::test]
    async fn opened_fallback_releases_config_lock_before_t3_wake() {
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        let worker2 = "mcp:worker-2";
        let mut th2 = thread(worker2, "idle", T0);
        th2["projectId"] = json!("proj:widgets");
        h.fake.put(th2);
        h.wf(
            worker2,
            "join",
            json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker", "issue": "acme/widgets#41", "part": "2/2"}),
        )
        .await;
        let brief = h.app.store.link_get(WORKER).unwrap().unwrap().brief;
        h.app
            .store
            .link_edit(worker2, |l| {
                l.brief = brief.clone();
                true
            })
            .unwrap();
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));
        set_authored_pr(&h, REPO, 8, HEAD, json!({"__typename": "User", "login": "alice"}));

        let read1_gate = inspan::fake::Gate::new();
        let read2_gate = inspan::fake::Gate::new();
        let send_gate = inspan::fake::Gate::new();
        h.github.fault(Rule::on("read").pr(REPO, 7).gate(&read1_gate));
        h.github.fault(Rule::on("read").pr(REPO, 8).gate(&read2_gate));
        h.fake.fault(Rule::on("t3_thread_send").call(1).gate(&send_gate));

        let mut op1 = opened(HEAD);
        op1["checks"] = json!("none");
        let mut op2 = opened(HEAD);
        op2["pr"] = json!(8);

        let open1_fut = pr_event(&h, op1);
        let open2_fut = h.wf(worker2, "pr", op2);
        let reload_during_wake = async {
            tokio::join!(read1_gate.arrived(), read2_gate.arrived());
            read1_gate.release();
            send_gate.arrived().await;
            read2_gate.release();
            for _ in 0..32 {
                tokio::task::yield_now().await;
            }
            tokio::time::timeout(std::time::Duration::from_secs(5), h.app.wf.reload_config())
                .await
                .expect("reload_config must not block behind a second PR report waiting on self.lock during a T3 wake")
                .unwrap();
            send_gate.release();
        };
        let (open1, open2, ()) = tokio::join!(open1_fut, open2_fut, reload_during_wake);

        assert_eq!(open1["status"], "ticket", "{open1}");
        assert_eq!(open2["status"], "open", "{open2}");
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().pr.as_ref().map(|p| p.number), Some(7));
        assert_eq!(h.app.store.link_get(worker2).unwrap().unwrap().pr.as_ref().map(|p| p.number), Some(8));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn contended_typesafe_key_save_does_not_block_pr_opened_or_workflow_calls() {
        let h = setup(merge_and_deploy());
        ticket_and_worker(&h, "1/1", Some(pr_format())).await;
        set_authored_pr(&h, REPO, 7, HEAD, json!({"__typename": "User", "login": "alice"}));

        let managed = h.app.wf.managed_key_path();
        std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
        let lock_path = managed.with_file_name(".typesafe-api-key.inspan-lock");
        let held = std::fs::File::create(&lock_path).unwrap();
        held.lock().unwrap();

        let wf = h.app.wf.clone();
        let save = tokio::spawn(async move {
            wf.set_typesafe_key(inspan::typesafe_key::TypesafeKeyBody { key: "tsk-TEST-SYNTHETIC-LOCK".into() }).await
        });

        // Wait until set_typesafe_key is holding config_lock on the blocking file lock.
        let mut config_lock_held = false;
        for _ in 0..40 {
            if tokio::time::timeout(std::time::Duration::from_millis(50), h.app.wf.reload_config()).await.is_err() {
                config_lock_held = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(config_lock_held, "set_typesafe_key should hold config_lock while waiting on the key lock");

        let open = tokio::time::timeout(std::time::Duration::from_secs(5), pr_event(&h, opened(HEAD)))
            .await
            .expect("wf.pr opened must not block while config_lock is held by a TypeSafe key save");
        assert_eq!(open["status"], "open", "{open}");

        let note = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            h.wf(WORKER, "send", json!({"kind": "note", "body": "still responsive"})),
        )
        .await
        .expect("workflow calls must not stall behind a contended TypeSafe key save");
        assert_eq!(note["delivery"], "noted", "{note}");

        held.unlock().unwrap();
        save.await.unwrap().unwrap();
    }
}

const HISTORY_FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/web/src/api/fixtures/dispatch-history.json");

fn history(h: &H) -> Value {
    h.app.wf.snapshot().unwrap()["history"].clone()
}

async fn board_ticket(h: &H, thread_id: &str, minute: i64, args: Value) {
    h.clock.set(&at(minute));
    h.fake.put(thread(thread_id, "idle", T0));
    let mut join = json!({"parent": BOARD, "role": "ticket"});
    join.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
    h.wf(thread_id, "join", join).await;
}

fn ids(history: &Value) -> Vec<String> {
    history["events"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_string()).collect()
}

async fn merged_then_two_started() -> H {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(70));
    h.github.update_pr(REPO, 7, json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(66)}));
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(72));
    h.app.wf.reconcile().await.unwrap();
    board_ticket(
        &h,
        "mcp:t2",
        75,
        json!({"label": "widgets#42", "issue": "acme/widgets#42", "parentIssue": "acme/widgets#40"}),
    )
    .await;
    board_ticket(&h, "mcp:t3", 80, json!({"label": "widgets#43", "issue": "acme/widgets#43"})).await;
    h.clock.set(&at(85));
    h.wf("mcp:t3", "send", json!({"kind": "handoff", "body": "done"})).await;
    h
}

#[tokio::test]
async fn history_counts_one_observed_merge_then_two_ticket_starts() {
    let h = merged_then_two_started().await;

    let got = history(&h);

    assert_eq!(got["status"], "complete", "{got:#}");
    assert_eq!(got["merges"], json!({"total": 1, "shown": 1}));
    assert_eq!(got["starts"], json!({"total": 2, "shown": 2}));
    assert_eq!(got["truncated"], false);
    assert_eq!(ids(&got), ["start:mcp:t3", "start:mcp:t2", "merge:github:acme/widgets#7"]);
    let merge = &got["events"][2];
    assert_eq!(merge["observedAt"], at(70), "the first observation, not the repeated delivery at :72");
    assert_eq!(merge["mergedAt"], at(66), "the forge's merge time stays separate");
    assert_eq!(merge["pr"]["reference"], "acme/widgets#7");
    assert_eq!(merge["tickets"][0]["thread"], TICKET);
    assert_eq!(merge["tickets"][0]["label"], "widgets#41");
    assert_eq!(merge["tickets"][0]["initiative"], Value::Null, "no parent was recorded, so none is guessed");
    let finished = &got["events"][0];
    assert_eq!(finished["tickets"][0]["done"], true, "a finished ticket still started in the hour");
    assert_eq!(got["events"][1]["tickets"][0]["initiative"], "acme/widgets#40");

    let mut text = serde_json::to_string_pretty(&got).unwrap();
    text.push('\n');
    if std::env::var_os("INSPAN_WRITE_BINDINGS").is_some() {
        std::fs::create_dir_all(std::path::Path::new(HISTORY_FIXTURE).parent().unwrap()).unwrap();
        std::fs::write(HISTORY_FIXTURE, &text).unwrap();
    } else {
        let want = std::fs::read_to_string(HISTORY_FIXTURE).unwrap_or_default();
        assert!(
            want == text,
            "web/src/api/fixtures/dispatch-history.json no longer matches the Rust history; regenerate it with \
             `INSPAN_WRITE_BINDINGS=1 cargo test --test all history_counts`"
        );
    }
}

#[tokio::test]
async fn a_merge_replayed_after_the_hour_stays_expired() {
    let h = merged_then_two_started().await;
    h.clock.set(&at(131));
    h.app.wf.reconcile().await.unwrap();
    h.app.store.merge_seen(REPO, 7, &at(131), Some(&at(66)), &[TICKET]).unwrap();
    h.app.store.merge_seen("Acme/Widgets", 7, &at(131), None, &["mcp:t2"]).unwrap();

    let got = history(&h);

    assert_eq!(got["merges"], json!({"total": 0, "shown": 0}), "{got:#}");
    assert_eq!(got["starts"], json!({"total": 2, "shown": 2}));
    h.clock.set(&at(141));
    assert_eq!(history(&h)["starts"]["total"], 0);
}

#[tokio::test]
async fn history_keys_merges_by_forge_repo_and_number() {
    let h = setup(merge_and_deploy());
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(61));
    h.app.wf.reconcile().await.unwrap();
    let store = &h.app.store;
    store.merge_seen("acme/widgets", 7, &at(50), None, &[]).unwrap();
    store.merge_seen("acme/gadgets", 7, &at(51), None, &[]).unwrap();
    store.merge_seen("gitlab.example/acme/widgets", 7, &at(52), None, &[]).unwrap();
    store.merge_seen("ACME/Widgets", 7, &at(53), None, &[]).unwrap();

    let got = history(&h);

    assert_eq!(got["merges"]["total"], 3, "{got:#}");
    assert_eq!(
        ids(&got),
        ["merge:gitlab:gitlab.example/acme/widgets#7", "merge:github:acme/gadgets#7", "merge:github:acme/widgets#7"]
    );
    assert_eq!(got["events"][0]["pr"]["forge"], "gitlab");
    assert_eq!(got["events"][2]["observedAt"], at(50));
}

#[tokio::test]
async fn history_preserves_a_readable_bounded_title_from_the_observed_merge() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(70));
    let title = format!(" Restore   exports\nwith Bearer SYNTHETIC_TITLE_EXAMPLE for {}", "試".repeat(400));
    h.github.update_pr(
        REPO,
        7,
        json!({"state":"MERGED", "mergeCommit":{"oid": MOVED}, "mergedAt":at(66), "title": title}),
    );
    h.app.wf.reconcile().await.unwrap();

    let got = history(&h);
    let pr = &got["events"][0]["pr"];
    assert_eq!(pr["reference"], "acme/widgets#7");
    let observed = pr["title"].as_str().unwrap();
    assert!(observed.starts_with("Restore exports with "));
    assert!(!observed.contains("SYNTHETIC_TITLE_EXAMPLE"));
    let saved = h.app.store.dispatch_history(&at(60), &at(70), 1).unwrap();
    assert_eq!(saved.merges[0].title.as_deref(), Some(observed));
    assert!(observed.ends_with('…'));
    assert_eq!(observed.chars().count(), 240);
}

#[tokio::test]
async fn history_keeps_standalone_merges_and_marks_missing_tickets() {
    let h = setup(merge_and_deploy());
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(61));
    h.app.wf.reconcile().await.unwrap();
    h.app.store.merge_seen(REPO, 8, &at(55), Some(&at(54)), &[]).unwrap();
    h.app.store.merge_seen(REPO, 9, &at(56), None, &["mcp:gone", BOARD]).unwrap();

    let got = history(&h);

    let events = got["events"].as_array().unwrap();
    assert_eq!(events.len(), 2, "{got:#}");
    assert_eq!(
        events[0]["tickets"],
        json!([{"thread": "mcp:gone", "missing": true, "label": null, "issue": null,
        "part": null, "initiative": null, "done": false}])
    );
    assert_eq!(events[1]["tickets"], json!([]), "a merge with no ticket stays as a standalone event");
}

#[tokio::test]
async fn history_bounds_details_but_keeps_totals_honest() {
    let h = setup(merge_and_deploy());
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(61));
    h.app.wf.reconcile().await.unwrap();
    for n in 0..55 {
        h.app.store.merge_seen(REPO, 100 + n, &at(5 + n as i64), None, &[]).unwrap();
    }

    let got = history(&h);

    assert_eq!(got["merges"], json!({"total": 55, "shown": 50}), "{}", got["merges"]);
    assert_eq!(got["truncated"], true);
    assert_eq!(got["events"].as_array().unwrap().len(), 50);
    assert_eq!(got["events"][0]["pr"]["number"], 154, "the newest are shown");
}

#[tokio::test]
async fn history_tells_empty_partial_and_unavailable_apart() {
    let h = setup(merge_and_deploy());
    let fresh = history(&h);
    assert_eq!(fresh["status"], "partial", "{fresh:#}");
    assert_eq!(fresh["gaps"], json!([{"kind": "recording", "since": null}, {"kind": "watcher", "since": null}]));

    h.app.wf.reconcile().await.unwrap();
    let young = history(&h);
    assert_eq!(young["status"], "partial");
    assert_eq!(young["gaps"], json!([{"kind": "recording", "since": T0}]));

    h.clock.set(&at(61));
    h.app.wf.reconcile().await.unwrap();
    let empty = history(&h);
    assert_eq!(empty["status"], "complete", "{empty:#}");
    assert_eq!((empty["merges"]["total"].clone(), empty["starts"]["total"].clone()), (json!(0), json!(0)));

    h.clock.set(&at(120));
    let stale = history(&h);
    assert_eq!(stale["status"], "partial", "no merge check for an hour");
    assert_eq!(stale["gaps"], json!([{"kind": "watcher", "since": at(61)}]));

    let conn = rusqlite::Connection::open(h.app.store.path()).unwrap();
    conn.execute_batch("DROP TABLE merges_seen").unwrap();
    let state = h.app.wf.snapshot().unwrap();
    assert_eq!(state["history"]["status"], "unavailable", "{:#}", state["history"]);
    assert!(state["history"]["error"].as_str().unwrap().contains("merges_seen"));
    assert_eq!(state["history"]["events"], json!([]));
    assert!(state["cards"].is_array(), "the rest of the board still loads");
}

#[tokio::test]
async fn a_merge_check_that_could_not_read_every_pr_does_not_extend_coverage() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    assert_eq!(pr_event(&h, ready(HEAD)).await["status"], "gated");
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(30));
    h.github.fault(Rule::on("reconcile.pr").pr(REPO, 7).fail(Failure::refused("something went wrong")));
    h.github.fault(Rule::on("read").fail(Failure::refused("something went wrong")));

    let _ = h.app.wf.reconcile().await;

    assert_eq!(history(&h)["observedThrough"], T0);
    h.github.clear_faults();
    h.clock.set(&at(31));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(history(&h)["observedThrough"], at(31));
}

#[tokio::test]
async fn a_merge_that_predates_tracking_is_not_recent_movement() {
    let h = setup(merge_and_deploy());
    h.clock.set(&at(30));
    ticket_and_worker(&h, "1/2", Some(pr_format())).await;
    open_pr(&h, HEAD, GOOD, &["src/lib.rs"]);
    pr_event(&h, opened(HEAD)).await;
    h.github.update_pr(REPO, 7, json!({"state": "MERGED", "mergeCommit": {"oid": HEAD}, "mergedAt": at(-600)}));

    h.app.wf.reconcile().await.unwrap();

    assert_eq!(history(&h)["merges"]["total"], 0, "{:#}", history(&h));
}
