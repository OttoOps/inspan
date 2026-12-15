use crate::common::*;
use inspan::board::BOARD;
use inspan::config::Config;
use inspan::fake::{Gate, Rule, check_run, github_pr, project, pull_request, thread};
use inspan::store::WaitStatus;
use serde_json::{Value, json};

const REPO: &str = "acme/widgets";
const HEAD: &str = "1111111111111111111111111111111111111111";
const MOVED: &str = "2222222222222222222222222222222222222222";
const GOOD: &str = "## Summary\n\n```text\nwf.pr\n```\n\n## Evidence\n\n- **Before:** none\n  **After:** green\n\n\
## Merge Danger\n\n**Door:** two-way\n\n**Blast Radius:** board\n\nRefs #41\n";

pub(crate) fn setup(steps: Value) -> H {
    prepare(H::new(), steps)
}

fn prepare(h: H, steps: Value) -> H {
    let home = h.dir.path().join("home");
    let repo = h.dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for skill in ["deploy", "publish"] {
        let d = home.join(".claude/skills").join(skill);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("SKILL.md"), format!("---\nname: {skill}\ndescription: test\n---\n\nBody.\n")).unwrap();
    }
    let p = home.join(".config/t3-workflow/config.json");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, json!({"delivery": {"steps": steps}}).to_string()).unwrap();
    h.fake.set_projects(vec![project("proj:widgets", &repo.to_string_lossy())]);
    let mut th = thread(WORKER, "idle", T0);
    th["projectId"] = json!("proj:widgets");
    h.fake.put(th);
    h
}

pub(crate) fn merge_only() -> Value {
    json!([{"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"}])
}

fn merge_and_deploy() -> Value {
    json!([
        {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
        {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "pr"}
    ])
}

pub(crate) async fn ticket_and_worker(h: &H, part: &str, method: Option<&str>) {
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let mut pr = json!({"format": "pr"});
    if let Some(m) = method {
        pr["method"] = json!(m);
    }
    let label = format!("#41 PR {part}");
    h.wf(
        TICKET,
        "openChild",
        json!({"role": "worker", "label": label, "issue": "acme/widgets#41", "part": part, "pr": pr}),
    )
    .await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": label, "role": "worker"})).await;
}

pub(crate) fn open_pr(h: &H, queue: bool) {
    let mut pr = github_pr(HEAD, "CLEAN", queue);
    pr["body"] = json!(GOOD);
    pr["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "src/lib.rs"}]});
    h.github.set_pr(REPO, 7, pr);
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
}

pub(crate) async fn ready_card(h: &H) -> String {
    let r = h.wf(WORKER, "pr", json!({"event": "ready", "repo": REPO, "pr": 7, "head": HEAD})).await;
    assert_eq!(r["status"], "gated", "{r}");
    r["card"].as_str().unwrap().to_string()
}

fn to(h: &H, thread: &str) -> Vec<String> {
    h.sent().into_iter().filter(|s| s["threadId"] == thread).map(|s| s["message"].as_str().unwrap().into()).collect()
}

fn cards(h: &H) -> Vec<Value> {
    h.app.wf.cards().unwrap().into_iter().map(|c| serde_json::to_value(c).unwrap()).collect()
}

fn mutations(h: &H) -> Vec<String> {
    let reads = ["read", "reconcile", "issueStatus", "requestedChanges"];
    h.github.operations().into_iter().filter(|op| !reads.contains(&op.as_str())).collect()
}

fn merge_methods(h: &H) -> Vec<String> {
    let calls = h.github.calls();
    let merges = calls.iter().filter(|c| c["operation"] == "mergePullRequest");
    merges.map(|c| c["variables"]["method"].as_str().unwrap_or_default().to_string()).collect()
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

fn handoff(commit: &str) -> String {
    format!("Merged #7 at {commit}. Hand off.")
}

fn merge_commit(h: &H) -> String {
    h.github.pr(REPO, 7)["mergeCommit"]["oid"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_merge_answer_merges_in_code_and_sends_the_worker_its_handoff() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;

    let out = h.app.wf.answer(&card, "merge").await.unwrap();

    assert_eq!(out["merge"]["status"], "merged", "{out}");
    assert_eq!(mutations(&h), ["mergePullRequest", "deleteRef"]);
    assert_eq!(merge_methods(&h), ["REBASE"]);
    assert!(h.github.pr(REPO, 7)["headRef"].is_null(), "the remote branch is deleted");
    let commit = merge_commit(&h);
    let worker = to(&h, WORKER);
    assert_eq!(worker.len(), 1, "{worker:?}");
    assert!(worker[0].starts_with("[inspan reply from=inspan msg="), "{}", worker[0]);
    assert!(worker[0].contains(&handoff(&commit)), "{}", worker[0]);
    assert!(to(&h, TICKET).is_empty(), "a merge-only answer takes no ticket turn");
    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    assert_eq!(gate_of(&h, TICKET), None);
    assert_eq!(gate_of(&h, WORKER), None);

    h.app.wf.reconcile().await.unwrap();
    assert!(to(&h, TICKET).is_empty(), "the reconcile does not wake the ticket for the merge again");
    assert_eq!(to(&h, WORKER).len(), 1, "the worker hears of the merge once");

    let handled = digest(&h).await;
    assert!(
        handled.iter().any(|l| l.contains(&format!("the board's answer \"merge\" on card {card} went to inspan"))),
        "{handled:?}"
    );
    let merged = handled.iter().find(|l| l.contains("merged at")).expect("a merged line");
    assert!(merged.contains("deleted branch feat/7"), "{merged}");
    assert!(merged.contains("sent #41 PR 1/2"), "{merged}");
}

#[tokio::test]
async fn a_chained_answer_merges_in_code_and_wakes_the_ticket_once_to_run_the_stages() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;

    let out = h.app.wf.answer(&card, "merge and deploy").await.unwrap();

    assert_eq!(out["merge"]["status"], "merged", "{out}");
    let commit = merge_commit(&h);
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].starts_with("[inspan event from=inspan msg="), "{}", woke[0]);
    assert!(
        woke[0].contains(&format!(
            "https://github.com/acme/widgets/pull/7 merged at {} on the user's \"merge and deploy\"",
            &commit[..7]
        )),
        "{}",
        woke[0]
    );
    assert!(woke[0].contains("Remaining delivery stages for this PR, in order: deploy (pr)."), "{}", woke[0]);
    assert!(woke[0].contains("The user's answer approved deploy."), "{}", woke[0]);
    assert!(woke[0].contains("has not told #41 PR 1/2"), "{}", woke[0]);
    assert!(to(&h, WORKER).is_empty(), "the worker waits for the deploy");

    h.app.wf.reconcile().await.unwrap();
    assert_eq!(to(&h, TICKET).len(), 1, "one ticket wake per merge");
}

#[tokio::test]
async fn merge_alone_with_a_pr_stage_left_wakes_the_ticket_to_gate_it() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some("squash")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;

    h.app.wf.answer(&card, "merge").await.unwrap();

    assert_eq!(merge_methods(&h), ["SQUASH"]);
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("The user's answer approved none of them."), "{}", woke[0]);
    assert!(to(&h, WORKER).is_empty());
}

#[tokio::test]
async fn the_last_pr_tells_the_worker_and_wakes_the_ticket_for_its_ticket_stages() {
    let h = setup(json!([
        {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
        {"id": "publish", "skill": "publish", "gate": "chain", "scope": "ticket"}
    ]));
    ticket_and_worker(&h, "2/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;
    assert_eq!(cards(&h)[0]["options"], json!(["merge and publish", "merge"]));

    h.app.wf.answer(&card, "merge and publish").await.unwrap();

    let commit = merge_commit(&h);
    assert!(to(&h, WORKER).iter().any(|m| m.contains(&handoff(&commit))), "{:?}", to(&h, WORKER));
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("in order: publish (ticket). The user's answer approved publish."), "{}", woke[0]);
}

#[tokio::test]
async fn an_earlier_pr_does_not_wake_the_ticket_for_ticket_stages() {
    let h = setup(json!([
        {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
        {"id": "publish", "skill": "publish", "gate": "chain", "scope": "ticket"},
        {"id": "announce", "skill": "publish", "gate": "always", "scope": "post-handoff"}
    ]));
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;

    h.app.wf.answer(&card, "merge").await.unwrap();

    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    assert!(to(&h, WORKER).iter().any(|m| m.contains("Hand off.")));
}

#[tokio::test]
async fn a_pending_check_holds_the_approval_until_it_passes_then_merges_with_no_ticket_turn() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;
    let running = json!({"__typename": "CheckRun", "name": "CodeRabbit", "status": "IN_PROGRESS", "conclusion": null});
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), running]));
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNSTABLE"}));

    let out = h.app.wf.answer(&card, "merge").await.unwrap();

    assert_eq!(out["merge"]["status"], "waiting", "{out}");
    assert!(to(&h, TICKET).is_empty(), "the ticket starts no merge watch");
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("merge"), "the ticket is not nudged while inspan waits");
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty(), "nothing merges while a check runs: {:?}", mutations(&h));

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), check_run("CodeRabbit", "SUCCESS")]));
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "CLEAN"}));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(mutations(&h), ["mergePullRequest", "deleteRef"]);
    assert_eq!(merge_methods(&h), ["REBASE"]);
    let commit = merge_commit(&h);
    assert!(to(&h, WORKER).iter().any(|m| m.contains(&handoff(&commit))), "{:?}", to(&h, WORKER));
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    assert_eq!(gate_of(&h, TICKET), None);
}

#[tokio::test]
async fn a_queued_answer_hands_off_once_the_queue_merges_it() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("merge")).await;
    open_pr(&h, true);
    let card = ready_card(&h).await;

    let out = h.app.wf.answer(&card, "merge").await.unwrap();

    assert_eq!(out["merge"]["status"], "queued", "{out}");
    assert_eq!(mutations(&h), ["enqueuePullRequest"]);
    h.app.wf.reconcile().await.unwrap();
    assert!(to(&h, WORKER).is_empty());

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "isInMergeQueue": false, "mergeCommit": {"oid": MOVED}, "mergedAt": at(5)}),
    );
    h.app.wf.reconcile().await.unwrap();

    assert!(to(&h, WORKER).iter().any(|m| m.contains(&handoff(MOVED))), "{:?}", to(&h, WORKER));
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    assert_eq!(mutations(&h), ["enqueuePullRequest", "deleteRef"]);
}

#[tokio::test]
async fn a_requeue_answer_queues_the_pr_again_in_code() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("merge")).await;
    open_pr(&h, true);
    let card = ready_card(&h).await;
    h.app.wf.answer(&card, "merge").await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    h.clock.set(&at(3));
    h.github.drop_from_queue(REPO, 7, "failed_checks", &at(2));
    h.app.wf.reconcile().await.unwrap();
    let dropped = cards(&h);
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert_eq!(dropped[0]["options"], json!(["requeue", "hold"]));

    let out = h.app.wf.answer(dropped[0]["id"].as_str().unwrap(), "requeue").await.unwrap();

    assert_eq!(out["merge"]["status"], "queued", "{out}");
    assert_eq!(mutations(&h), ["enqueuePullRequest", "enqueuePullRequest"]);
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn an_ok_answer_accepts_the_queued_head_and_keeps_waiting() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("merge")).await;
    open_pr(&h, true);
    let card = ready_card(&h).await;
    h.app.wf.answer(&card, "merge").await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    let moved = cards(&h);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(moved[0]["options"], json!(["ok"]));

    let out = h.app.wf.answer(moved[0]["id"].as_str().unwrap(), "ok").await.unwrap();

    assert_eq!(out["accepted"], MOVED, "{out}");
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "isInMergeQueue": false, "mergeCommit": {"oid": HEAD}, "mergedAt": at(5)}),
    );
    h.app.wf.reconcile().await.unwrap();
    assert!(to(&h, WORKER).iter().any(|m| m.contains(&handoff(HEAD))), "{:?}", to(&h, WORKER));
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
}

#[tokio::test]
async fn a_card_blocked_by_a_change_request_waits_for_an_admin_merge_on_github() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    h.github.update_pr(
        REPO,
        7,
        json!({"mergeStateStatus": "BLOCKED", "reviewDecision": "CHANGES_REQUESTED",
               "latestOpinionatedReviews": {"nodes": [{"state": "CHANGES_REQUESTED",
                   "author": {"login": "coderabbitai"}, "commit": {"oid": HEAD}}]}}),
    );
    let card = ready_card(&h).await;
    let text = cards(&h)[0]["text"].as_str().unwrap().to_string();
    assert!(text.contains("an admin can merge it over the block on GitHub"), "{text}");

    let out = h.app.wf.answer(&card, "merge").await.unwrap();

    assert_eq!(out["merge"]["status"], "waiting", "{out}");
    assert_eq!(out["merge"]["mergeState"], "BLOCKED");
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty(), "inspan never merges over a review: {:?}", mutations(&h));
    assert!(to(&h, TICKET).is_empty());

    h.github.update_pr(REPO, 7, json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(5)}));
    h.app.wf.reconcile().await.unwrap();

    assert!(to(&h, WORKER).iter().any(|m| m.contains(&handoff(MOVED))), "{:?}", to(&h, WORKER));
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
    assert_eq!(mutations(&h), ["deleteRef"]);
}

#[tokio::test]
async fn a_merge_on_github_with_no_answer_counts_as_merge_alone() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    ready_card(&h).await;
    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(5), "headRef": null}),
    );

    h.app.wf.reconcile().await.unwrap();

    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    assert!(mutations(&h).is_empty(), "GitHub already deleted the branch: {:?}", mutations(&h));
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("merged on GitHub at 2222222, outside inspan"), "{}", woke[0]);
    assert!(woke[0].contains("found branch feat/7 already deleted on GitHub"), "{}", woke[0]);
    assert!(woke[0].contains("The user's answer approved none of them."), "{}", woke[0]);
    assert!(to(&h, WORKER).is_empty());
}

#[tokio::test]
async fn a_merge_that_github_refuses_goes_to_the_ticket() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));

    let out = h.app.wf.answer(&card, "merge").await.unwrap();

    assert_eq!(out["merge"]["status"], "refused", "{out}");
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("The user says \"merge\""), "{}", woke[0]);
    assert!(woke[0].contains("the outcome was refused: head moved"), "{}", woke[0]);
    assert!(woke[0].contains("act on that outcome as \"On the user's word\" item 2 says"), "{}", woke[0]);
    assert!(to(&h, WORKER).is_empty());
}

#[tokio::test]
async fn without_a_merge_method_the_answer_keeps_the_ticket_path() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", None).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;

    h.app.wf.answer(&card, "merge").await.unwrap();

    assert!(mutations(&h).is_empty());
    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1);
    assert!(woke[0].contains("The user says \"merge\""), "{}", woke[0]);
}

#[tokio::test]
async fn open_child_rejects_an_unknown_merge_method() {
    let h = setup(merge_only());
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    let err = h
        .wf_err(
            TICKET,
            "openChild",
            json!({"role": "worker", "label": "w", "pr": {"format": "pr", "method": "octopus"}}),
        )
        .await;
    assert!(err.contains("pr.method must be merge, squash or rebase"), "{err}");
}

#[tokio::test]
async fn with_the_reconcile_off_the_answer_keeps_the_ticket_path() {
    let config = Config::from_value(json!({"board": {"reconcileIdleMinutes": 0}})).unwrap();
    let h = prepare(H::build(Vec::new(), config), merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;

    h.app.wf.answer(&card, "merge").await.unwrap();

    assert!(mutations(&h).is_empty(), "nothing would follow a held approval: {:?}", mutations(&h));
    assert!(to(&h, TICKET)[0].contains("The user says \"merge\""));
}

#[tokio::test]
async fn a_fix_answer_on_a_held_approval_drops_it_so_nothing_merges() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;
    let running = json!({"__typename": "CheckRun", "name": "e2e", "status": "IN_PROGRESS", "conclusion": null});
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), running]));
    assert_eq!(h.app.wf.answer(&card, "merge").await.unwrap()["merge"]["status"], "waiting");
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), check_run("e2e", "FAILURE")]));
    h.app.wf.reconcile().await.unwrap();
    let held = cards(&h);
    assert_eq!(held[0]["options"], json!(["fix"]), "{held:?}");

    h.app.wf.answer(held[0]["id"].as_str().unwrap(), "fix").await.unwrap();
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), check_run("e2e", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();

    assert!(mutations(&h).is_empty(), "{:?}", mutations(&h));
    assert!(h.app.store.merge_waits().unwrap().is_empty());
    assert!(to(&h, TICKET).iter().any(|m| m.contains("The user says \"fix\"")));
}

#[tokio::test]
async fn a_merge_at_a_newer_heads_open_card_counts_even_with_an_older_approval() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "BLOCKED"}));
    h.app.wf.answer(&card, "merge").await.unwrap();
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED, "mergeStateStatus": "CLEAN"}));
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.wf(WORKER, "pr", json!({"event": "updated", "repo": REPO, "pr": 7, "head": MOVED})).await;
    let r = h.wf(WORKER, "pr", json!({"event": "ready", "repo": REPO, "pr": 7, "head": MOVED})).await;
    assert_eq!(r["status"], "gated", "{r}");
    h.github.update_pr(REPO, 7, json!({"state": "MERGED", "mergeCommit": {"oid": HEAD}, "mergedAt": at(5)}));

    h.app.wf.reconcile().await.unwrap();

    assert!(to(&h, WORKER).iter().any(|m| m.contains(&handoff(HEAD))), "{:?}", to(&h, WORKER));
    assert!(!to(&h, TICKET).iter().any(|m| m.contains("Run your post-merge steps")), "{:?}", to(&h, TICKET));
}

#[tokio::test]
async fn a_check_rerunning_on_a_clean_pr_holds_the_merge() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    let card = ready_card(&h).await;
    let running = json!({"__typename": "CheckRun", "name": "CodeRabbit", "status": "IN_PROGRESS", "conclusion": null});
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), running]));

    let out = h.app.wf.answer(&card, "merge").await.unwrap();

    assert_eq!(out["merge"]["status"], "waiting", "{out}");
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty(), "{:?}", mutations(&h));
}

#[tokio::test]
async fn an_ok_head_that_leaves_the_queue_can_be_requeued_in_code() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("merge")).await;
    open_pr(&h, true);
    let card = ready_card(&h).await;
    h.app.wf.answer(&card, "merge").await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.answer(cards(&h)[0]["id"].as_str().unwrap(), "ok").await.unwrap();
    h.clock.set(&at(3));
    h.github.drop_from_queue(REPO, 7, "manual", &at(2));
    h.app.wf.reconcile().await.unwrap();
    let dropped = cards(&h);
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert!(dropped[0]["approval"].is_string(), "{dropped:?}");

    let out = h.app.wf.answer(dropped[0]["id"].as_str().unwrap(), "requeue").await.unwrap();

    assert_eq!(out["merge"]["status"], "queued", "{out}");
    assert_eq!(out["merge"]["head"], MOVED);
    assert!(to(&h, TICKET).is_empty(), "{:?}", to(&h, TICKET));
}

#[tokio::test]
async fn a_branch_pushed_after_the_merge_is_left_alone() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    ready_card(&h).await;
    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(5),
               "headRef": {"id": "REF_acme/widgets_7", "target": {"oid": MOVED}}}),
    );

    h.app.wf.reconcile().await.unwrap();

    assert!(mutations(&h).is_empty(), "{:?}", mutations(&h));
    let handled = digest(&h).await;
    assert!(handled.iter().any(|l| l.contains("left branch feat/7, as its tip 2222222 is not the")), "{handled:?}");
}

#[tokio::test]
async fn a_method_alone_is_a_valid_pr_brief() {
    let h = setup(merge_only());
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "w", "pr": {"method": "rebase"}})).await;
}

#[tokio::test]
async fn stages_approved_for_one_head_do_not_carry_to_an_accepted_queued_head() {
    let h = setup(merge_and_deploy());
    ticket_and_worker(&h, "1/2", Some("merge")).await;
    open_pr(&h, true);
    let card = ready_card(&h).await;
    h.app.wf.answer(&card, "merge and deploy").await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.answer(cards(&h)[0]["id"].as_str().unwrap(), "ok").await.unwrap();
    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "isInMergeQueue": false, "mergeCommit": {"oid": HEAD}, "mergedAt": at(5)}),
    );

    h.app.wf.reconcile().await.unwrap();

    let woke = to(&h, TICKET);
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(woke[0].contains("The user's answer approved none of them."), "{}", woke[0]);
}

async fn answered_board(h: &H) -> String {
    ticket_and_worker(h, "1/2", Some("squash")).await;
    open_pr(h, false);
    ready_card(h).await
}

async fn interrupt_answer(h: &H, card: &str, text: &str) {
    let gate = Gate::new();
    h.github.fault(Rule::on("read").gate(&gate));
    tokio::select! {
        result = h.app.wf.answer(card, text) => panic!("answer finished before the forge read: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.github.clear_faults();
    assert!(cards(h).is_empty());
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate_pr, None);
    assert!(h.app.store.merge_waits().unwrap().is_empty());
}

#[tokio::test]
async fn reconcile_leaves_an_in_flight_answer_to_its_one_merge_attempt() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    let gate = Gate::new();
    h.github.fault(Rule::on("mergePullRequest").call(1).gate(&gate));
    let answer = h.app.wf.answer(&card, "merge");
    tokio::pin!(answer);
    tokio::select! {
        result = &mut answer => panic!("merge returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.app.wf.reconcile().await.unwrap();
    h.peer().wf.reconcile().await.unwrap();
    assert!(h.app.store.merge_waits().unwrap().is_empty());
    assert_eq!(h.github.pr(REPO, 7)["state"], "OPEN");
    gate.release();
    assert_eq!(answer.await.unwrap()["merge"]["status"], "merged");
    assert_eq!(merge_methods(&h), ["SQUASH"]);
    assert_eq!(to(&h, WORKER).len(), 1);
}

#[tokio::test]
async fn a_cancelled_answer_releases_its_lease_and_waits_for_checks_at_the_approved_head() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    h.github.set_status(REPO, 7, "BLOCKED", false);
    h.app.wf.reconcile().await.unwrap();
    let wait = h.app.store.merge_wait_get(REPO, 7).unwrap().unwrap();
    assert_eq!(wait.status, WaitStatus::Waiting);
    assert_eq!(wait.head, HEAD);
    assert_eq!(wait.thread.as_deref(), Some(TICKET));
    assert!(mutations(&h).is_empty());
    h.github.set_status(REPO, 7, "CLEAN", false);
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
    assert_eq!(to(&h, WORKER).len(), 1);
}

#[tokio::test]
async fn an_open_card_prevents_recovery_of_an_earlier_answer() {
    let mut h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    let newer = ready_card(&h).await;
    h.reopen();
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty());
    assert!(h.app.store.merge_waits().unwrap().is_empty());
    assert_eq!(cards(&h)[0]["id"], newer);
    h.app.wf.answer(&newer, "hold").await.unwrap();
    h.reopen();
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty());
    assert!(cards(&h).is_empty());
    assert!(to(&h, TICKET).iter().any(|m| m.contains("The user says \"hold\"")));
    assert_eq!(h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(), None);
}

#[tokio::test]
async fn an_advancing_merge_blocks_new_answers_even_from_a_second_connection() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    let gate = Gate::new();
    h.github.fault(Rule::on("mergePullRequest").call(1).gate(&gate));
    let pass = h.app.wf.reconcile();
    tokio::pin!(pass);
    tokio::select! {
        result = &mut pass => panic!("merge returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    let newer = ready_card(&h).await;
    for app in [&h.app, &h.peer()] {
        let e = app.wf.answer(&newer, "merge").await.unwrap_err();
        assert!(e.to_string().contains("already running"), "{e}");
    }
    assert_eq!(cards(&h)[0]["id"], newer);
    gate.release();
    pass.await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn the_new_answer_supersedes_a_wait_with_a_different_merge_method() {
    let mut h = setup(merge_only());
    let card = answered_board(&h).await;
    h.github.set_status(REPO, 7, "BLOCKED", false);
    let old = h.wf(TICKET, "merge", json!({"repo": REPO, "pr": 7, "head": HEAD, "method": "merge"})).await;
    assert_eq!(old["status"], "waiting");
    interrupt_answer(&h, &card, "merge").await;
    h.reopen();
    h.github.set_status(REPO, 7, "CLEAN", false);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
}

#[tokio::test]
async fn a_reassigned_or_unverified_pr_cannot_inherit_a_merge_or_delivery() {
    for state in ["OPEN", "MERGED", "LEGACY"] {
        let mut h = setup(merge_and_deploy());
        let card = answered_board(&h).await;
        interrupt_answer(&h, &card, "merge and deploy").await;
        let key = "merge_answer:acme/widgets#7";
        if state == "LEGACY" {
            let mut rec: Value = serde_json::from_str(&h.app.store.meta_get(key).unwrap().unwrap()).unwrap();
            rec.as_object_mut().unwrap().remove("pullRequestId");
            h.app.store.meta_set(key, &rec.to_string()).unwrap();
        } else {
            h.github.reassign_id(REPO, 7);
            if state == "MERGED" {
                h.github.finish(REPO, 7, state, Some(&at(5)), Some(MOVED));
            }
        }
        h.reopen();
        h.app.wf.reconcile().await.unwrap();
        assert!(mutations(&h).is_empty(), "{state}");
        assert!(to(&h, WORKER).is_empty());
        assert!(to(&h, TICKET).iter().any(|m| m.contains("fresh approval")), "{state}");
        assert_eq!(h.app.store.meta_get(key).unwrap(), None);
    }
}

#[tokio::test]
async fn an_interrupted_answer_reports_a_missing_pr_after_three_reads() {
    let mut h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    h.github.remove_pr(REPO, 7);
    for _ in 0..2 {
        h.app.wf.reconcile().await.unwrap();
        h.reopen();
        assert!(to(&h, TICKET).is_empty());
    }
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(to(&h, TICKET).len(), 1);
    assert_eq!(h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(), None);
    open_pr(&h, false);
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty());
}

#[tokio::test]
async fn a_push_then_a_return_to_the_approved_head_does_not_restore_deploy_approval() {
    let mut h = setup(merge_and_deploy());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge and deploy").await;
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(cards(&h).len(), 1);
    h.reopen();
    h.github.update_pr(REPO, 7, json!({"headRefOid": HEAD}));
    h.github.finish(REPO, 7, "MERGED", Some(&at(5)), Some(MOVED));
    h.app.wf.reconcile().await.unwrap();
    let sent = to(&h, TICKET);
    assert!(sent.iter().any(|m| m.contains("The user's answer approved none of them.")), "{sent:?}");
}

#[tokio::test]
async fn a_failed_check_on_the_first_read_returns_the_answer_to_the_ticket() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE")]));
    h.app.wf.reconcile().await.unwrap();
    assert!(to(&h, TICKET).iter().any(|m| m.contains("a check failed")));
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty());
}

#[tokio::test]
async fn accepting_a_moved_queue_head_commits_the_card_and_wait_together() {
    use futures_util::FutureExt;
    for k in 1..=2 {
        let mut h = setup(merge_only());
        ticket_and_worker(&h, "1/2", Some("merge")).await;
        open_pr(&h, true);
        let card = ready_card(&h).await;
        h.app.wf.answer(&card, "merge").await.unwrap();
        h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
        h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
        h.app.wf.reconcile().await.unwrap();
        let moved = cards(&h);
        let id = moved[0]["id"].as_str().unwrap();
        h.app.store.set_fault(Some(h.app.store.writes() + k));
        let answer = h.app.wf.answer(id, "ok");
        assert!(std::panic::AssertUnwindSafe(answer).catch_unwind().await.is_err());
        h.reopen();
        let wait = h.app.store.merge_wait_get(REPO, 7).unwrap();
        let record = h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap().unwrap();
        let record: Value = serde_json::from_str(&record).unwrap();
        if k == 1 {
            assert_eq!(cards(&h)[0]["id"], id);
            assert!(wait.is_none());
            assert_eq!(record["head"], HEAD);
        } else {
            assert!(cards(&h).is_empty());
            let wait = wait.unwrap();
            assert_eq!(wait.status, WaitStatus::Sent);
            assert_eq!(wait.head, MOVED);
            assert_eq!(record["head"], MOVED);
            assert_eq!(record["approval"], wait.approval);
        }
    }
}

#[tokio::test]
async fn a_moved_head_needs_a_fresh_answer_even_after_a_restart() {
    let mut h = setup(merge_and_deploy());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge and deploy").await;
    h.reopen();
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty());
    assert!(h.app.store.merge_waits().unwrap().is_empty());
    let moved = cards(&h);
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0]["options"], json!(["merge", "hold"]));
    interrupt_answer(&h, moved[0]["id"].as_str().unwrap(), "merge").await;
    h.reopen();
    h.app.wf.reconcile().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
    assert!(to(&h, TICKET)[0].contains("The user's answer approved none of them."));
}

#[tokio::test]
async fn a_closed_pr_drops_the_interrupted_approval_even_if_it_reopens() {
    let mut h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    h.reopen();
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(5)}));
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(gate_of(&h, TICKET), None);
    assert_eq!(h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(), None);
    h.github.update_pr(REPO, 7, json!({"state": "OPEN"}));
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty());
    assert!(h.app.store.merge_waits().unwrap().is_empty());
}

async fn interrupted_enqueue() -> H {
    let mut h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, true);
    let card = ready_card(&h).await;
    let gate = Gate::new();
    h.github.fault(Rule::on("enqueuePullRequest").gate_after_effect(&gate));
    tokio::select! {
        result = h.app.wf.answer(&card, "merge") => panic!("enqueue returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.github.clear_faults();
    h.reopen();
    h
}

#[tokio::test]
async fn an_unconfirmed_enqueue_does_not_override_a_manual_removal() {
    let h = interrupted_enqueue().await;
    h.github.set_queue(REPO, 7, true, false);
    for _ in 0..4 {
        h.app.wf.reconcile().await.unwrap();
    }
    assert_eq!(mutations(&h), ["enqueuePullRequest"]);
    assert!(h.app.store.merge_waits().unwrap().is_empty());
    assert!(!cards(&h).is_empty());
}

#[tokio::test]
async fn a_restart_after_enqueue_observes_the_queue_without_sending_again() {
    let h = interrupted_enqueue().await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.app.store.merge_wait_get(REPO, 7).unwrap().unwrap().status, WaitStatus::Sent);
    assert_eq!(mutations(&h), ["enqueuePullRequest"]);
    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "isInMergeQueue": false, "mergeCommit": {"oid": MOVED}, "mergedAt": at(5)}),
    );
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(mutations(&h), ["enqueuePullRequest", "deleteRef"]);
    assert_eq!(to(&h, WORKER).len(), 1);
}

#[tokio::test]
async fn a_crash_at_every_answer_write_keeps_the_card_or_completes_the_approved_merge() {
    use futures_util::FutureExt;
    let clean = setup(merge_and_deploy());
    let card = answered_board(&clean).await;
    let before = clean.app.store.writes();
    clean.app.wf.answer(&card, "merge and deploy").await.unwrap();
    let writes = clean.app.store.writes() - before;
    let mut resumed = 0;

    for k in 1..=writes {
        let mut h = setup(merge_and_deploy());
        let card = answered_board(&h).await;
        h.app.store.set_fault(Some(h.app.store.writes() + k));
        let answer = h.app.wf.answer(&card, "merge and deploy");
        assert!(std::panic::AssertUnwindSafe(answer).catch_unwind().await.is_err(), "write {k} did not crash");
        h.reopen();
        let ticket = h.app.store.link_get(TICKET).unwrap().unwrap();
        let record = h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap();
        if !cards(&h).is_empty() {
            assert_eq!(record, None, "write {k} saved a partial answer");
            assert_eq!(ticket.gate_pr, Some((REPO.into(), 7)));
            h.app.wf.answer(&card, "merge and deploy").await.unwrap();
        } else {
            assert_eq!(ticket.gate_pr, None, "write {k} left a dangling gate");
            if h.github.pr(REPO, 7)["state"] == "OPEN" {
                assert!(record.is_some(), "write {k} lost the answer");
                resumed += 1;
            }
        }
        h.app.wf.reconcile().await.unwrap();
        h.app.wf.reconcile().await.unwrap();
        h.app.wf.tick().await.unwrap();
        assert_eq!(merge_methods(&h), ["SQUASH"], "write {k}");
        assert_eq!(h.github.pr(REPO, 7)["state"], "MERGED", "write {k}");
        assert!(h.app.store.merge_waits().unwrap().is_empty());
        let woke = to(&h, TICKET);
        assert!(
            woke.iter().any(|m| m.contains("#41 PR 1/2 is merged") && m.contains("The user's answer approved deploy.")),
            "a crash at answer write {k} of {writes} never told the ticket: {woke:?}"
        );
        let told: std::collections::BTreeSet<&str> =
            woke.iter().filter(|m| m.contains("#41 PR 1/2 is merged")).filter_map(|m| m.lines().next()).collect();
        assert_eq!(told.len(), 1, "write {k} told the ticket in more than one message: {woke:?}");
        assert_eq!(h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(), None, "write {k} kept the record");
        assert!(cards(&h).is_empty(), "write {k}: {:?}", cards(&h));
    }
    assert!(resumed > 0, "no crash point exercised recovery before the merge");
}

#[tokio::test]
async fn every_crash_during_a_refusal_keeps_the_card_or_replies_to_the_ticket() {
    use futures_util::FutureExt;
    let clean = setup(merge_only());
    let card = answered_board(&clean).await;
    clean.github.set_status(REPO, 7, "CLEAN", true);
    let before = clean.app.store.writes();
    let out = clean.app.wf.answer(&card, "merge").await.unwrap();
    assert_eq!(out["merge"]["status"], "refused");
    let writes = clean.app.store.writes() - before;
    for k in 1..=writes {
        let mut h = setup(merge_only());
        let card = answered_board(&h).await;
        h.github.set_status(REPO, 7, "CLEAN", true);
        h.app.store.set_fault(Some(h.app.store.writes() + k));
        let answer = h.app.wf.answer(&card, "merge");
        assert!(std::panic::AssertUnwindSafe(answer).catch_unwind().await.is_err(), "write {k}");
        h.reopen();
        if !cards(&h).is_empty() {
            h.app.wf.answer(&card, "merge").await.unwrap();
        }
        assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate_pr, None);
        h.app.wf.reconcile().await.unwrap();
        h.app.wf.tick().await.unwrap();
        let woke = to(&h, TICKET);
        let replies: std::collections::BTreeSet<&str> =
            woke.iter().filter(|m| m.contains("is a draft")).filter_map(|m| m.lines().next()).collect();
        assert_eq!(replies.len(), 1, "write {k}: {woke:?}");
        assert_eq!(h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(), None);
        assert!(h.app.store.merge_waits().unwrap().is_empty());
        assert!(mutations(&h).is_empty());
    }
}

#[tokio::test]
async fn branch_cleanup_rechecks_the_pr_id_after_the_merge() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    let gate = Gate::new();
    h.github.fault(Rule::on("mergePullRequest").gate_after_effect(&gate));
    let answer = h.app.wf.answer(&card, "merge");
    tokio::pin!(answer);
    tokio::select! {
        result = &mut answer => panic!("merge returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.github.reassign_id(REPO, 7);
    gate.release();
    answer.await.unwrap();
    assert_eq!(mutations(&h), ["mergePullRequest"]);
}

#[tokio::test]
async fn a_hold_on_a_ticket_merge_gate_supersedes_an_interrupted_answer() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    let body = "**ACTION NEEDED:** reply merge or hold, here: https://github.com/acme/widgets/pull/7";
    h.wf(TICKET, "send", json!({"kind":"gate","gate":"merge","body":body})).await;
    h.app.wf.reconcile().await.unwrap();
    let pr = h.app.wf.cards().unwrap().remove(0).pr.unwrap();
    assert_eq!(pr.head.as_deref(), Some(HEAD));
    assert!(pr.merge_gate);
    h.wf(TICKET, "gate", json!({"open":"delivery:deploy"})).await;
    h.app.wf.reconcile().await.unwrap();
    let gate = cards(&h);
    h.app.wf.answer(gate[0]["id"].as_str().unwrap(), "hold").await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert!(mutations(&h).is_empty());
    assert_eq!(h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(), None);
    assert!(to(&h, TICKET).iter().any(|m| m.contains("The user says \"hold\"")));
}

#[tokio::test]
async fn a_delivery_gate_mentioning_the_pr_cannot_cancel_a_merge() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    let body = "**ACTION NEEDED:** reply fix, here: https://github.com/acme/widgets/pull/7";
    h.wf(TICKET, "send", json!({"kind":"gate","gate":"delivery:deploy","body":body})).await;
    h.wf(TICKET, "gate", json!({"open":"merge"})).await;
    let gate = h.app.wf.cards().unwrap();
    assert_eq!(gate[0].pr.as_ref().unwrap().number, 7);
    h.app.wf.answer(&gate[0].id, "fix").await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
}

#[tokio::test]
async fn adopting_a_wait_moves_the_fix_decision_with_the_worker() {
    for report_first in [false, true] {
        let h = setup(merge_only());
        let card = answered_board(&h).await;
        let pending = json!({"__typename":"CheckRun","name":"test","status":"IN_PROGRESS","conclusion":null});
        h.github.set_checks(REPO, 7, json!([pending]));
        assert_eq!(h.app.wf.answer(&card, "merge").await.unwrap()["merge"]["status"], "waiting");
        h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE")]));
        if report_first {
            h.app.wf.reconcile().await.unwrap();
            assert_eq!(cards(&h)[0]["ticket"], TICKET);
        }
        let heir = "mcp:ticket2";
        h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#42", "role": "ticket"})).await;
        h.wf(heir, "adopt", json!({"from": TICKET})).await;
        h.app.wf.reconcile().await.unwrap();
        let wait = h.app.store.merge_wait_get(REPO, 7).unwrap().unwrap();
        assert_eq!(wait.thread.as_deref(), Some(heir));
        let held = cards(&h);
        assert_eq!(held.len(), 1, "{held:?}");
        assert_eq!(held[0]["ticket"], heir);
        assert_eq!(held[0]["options"], json!(["fix"]));
        h.app.wf.answer(held[0]["id"].as_str().unwrap(), "fix").await.unwrap();
        h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
        h.app.wf.reconcile().await.unwrap();
        assert!(mutations(&h).is_empty());
        assert!(h.app.store.merge_waits().unwrap().is_empty());
        assert!(to(&h, heir).iter().any(|m| m.contains("The user says \"fix\"")));
    }
}

#[tokio::test]
async fn adoption_cannot_leave_the_previous_ticket_as_a_merge_recipient_after_a_crash() {
    use futures_util::FutureExt;
    let mut h = setup(merge_only());
    let card = answered_board(&h).await;
    h.github.set_status(REPO, 7, "BLOCKED", false);
    h.app.wf.answer(&card, "merge").await.unwrap();
    h.app.wf.reconcile().await.unwrap();
    let tickets = |h: &H| h.app.store.pr_seen_get(REPO, 7).unwrap().unwrap().tickets;
    assert!(tickets(&h).iter().any(|(t, _)| t == TICKET));
    let heir = "mcp:ticket2";
    h.wf(heir, "join", json!({"parent": BOARD, "label":"widgets#42", "role":"ticket"})).await;
    h.fake.put(thread(heir, "idle", T0));
    let handle = h.app.store.msg_new("mcp:other", TICKET, "handoff", "done", T0).unwrap();
    let wake = format!("[inspan handoff from=other msg={handle}]\ndone");
    h.app.store.outbox_push(TICKET, &wake, &handle, T0).unwrap();
    h.app.store.set_fault(Some(h.app.store.writes() + 2));
    let adopt = h.app.wf.dispatch("adopt", Some(heir), json!({"from": TICKET}));
    assert!(std::panic::AssertUnwindSafe(adopt).catch_unwind().await.is_err());
    h.reopen();
    assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().parent, heir);
    assert_eq!(tickets(&h).iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), [heir]);
    assert_eq!(h.app.store.msg_get(&handle).unwrap().unwrap().to, heir);
    assert!(h.app.store.outbox_all().unwrap().iter().any(|i| i.handle == handle && i.to == heir));
    h.wf(heir, "adopt", json!({"from":TICKET})).await;
    assert_eq!(to(&h, heir).iter().filter(|msg| msg.starts_with(&wake)).count(), 1);
    assert!(!to(&h, TICKET).iter().any(|msg| msg.starts_with(&wake)));
    assert!(!h.app.store.outbox_all().unwrap().iter().any(|i| i.handle == handle));
    h.github.finish(REPO, 7, "MERGED", Some(&at(5)), Some(MOVED));
    h.app.wf.reconcile().await.unwrap();
    assert!(!to(&h, TICKET).iter().any(|m| m.contains("Run your post-merge steps")));
    assert_eq!(to(&h, WORKER).len(), 1);
}

#[tokio::test]
async fn a_standalone_merge_in_flight_excludes_a_second_board_decision() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    let gate = Gate::new();
    h.github.fault(Rule::on("mergePullRequest").call(1).gate(&gate));
    let peer = h.peer();
    let direct =
        peer.wf.dispatch("merge", Some(TICKET), json!({"repo": REPO, "pr": 7, "head": HEAD, "method": "merge"}));
    tokio::pin!(direct);
    tokio::select! {
        result = &mut direct => panic!("standalone merge returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    let err = h.app.wf.answer(&card, "merge").await.unwrap_err();
    assert!(err.to_string().contains("already running"));
    assert_eq!(cards(&h)[0]["id"], card);
    gate.release();
    assert_eq!(direct.await.unwrap()["status"], "merged");
    assert_eq!(merge_methods(&h), ["MERGE"]);
}

#[tokio::test]
async fn recovery_refuses_a_draft_even_if_it_is_queued() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    h.github.set_queue(REPO, 7, true, true);
    h.github.set_status(REPO, 7, "CLEAN", true);
    h.app.wf.reconcile().await.unwrap();
    assert!(to(&h, TICKET).iter().any(|m| m.contains("is a draft")));
    assert!(h.app.store.merge_waits().unwrap().is_empty());
    assert!(mutations(&h).is_empty());
}

#[tokio::test]
async fn a_recovered_refusal_quotes_the_new_answer_to_the_adopting_ticket() {
    let h = setup(merge_and_deploy());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge and deploy").await;
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.app.wf.reconcile().await.unwrap();
    let moved = cards(&h);
    interrupt_answer(&h, moved[0]["id"].as_str().unwrap(), "merge").await;
    let heir = "mcp:ticket2";
    h.wf(heir, "join", json!({"parent": BOARD, "label": "widgets#42", "role": "ticket"})).await;
    h.wf(heir, "adopt", json!({"from": TICKET})).await;
    h.github.set_status(REPO, 7, "CLEAN", true);
    h.app.wf.reconcile().await.unwrap();
    assert!(!to(&h, TICKET).iter().any(|m| m.contains("is a draft")));
    let replies = to(&h, heir);
    assert!(replies.iter().any(|m| m.contains("The user says \"merge\"") && m.contains("is a draft")), "{replies:?}");
    let reply = h.app.store.msg_last_from(BOARD).unwrap().unwrap();
    assert_eq!(reply.to, heir);
    assert!(reply.body.starts_with("The user says \"merge\""));
    assert!(!reply.body.contains("merge and deploy"));
}

#[tokio::test]
async fn a_legacy_wait_without_an_approval_binding_cannot_outlive_the_refusal() {
    for (head, ticket) in [(HEAD, TICKET), (MOVED, TICKET), (HEAD, "mcp:old")] {
        let mut h = setup(merge_only());
        let card = answered_board(&h).await;
        h.github.set_status(REPO, 7, "BLOCKED", false);
        h.app.wf.answer(&card, "merge").await.unwrap();
        let key = "merge_answer:acme/widgets#7";
        let mut rec: Value = serde_json::from_str(&h.app.store.meta_get(key).unwrap().unwrap()).unwrap();
        for field in ["approval", "pullRequestId"] {
            rec.as_object_mut().unwrap().remove(field);
        }
        rec["head"] = json!(head);
        rec["ticket"] = json!(ticket);
        h.app.store.meta_set(key, &rec.to_string()).unwrap();
        h.reopen();
        h.github.set_status(REPO, 7, "CLEAN", false);
        for _ in 0..2 {
            h.app.wf.reconcile().await.unwrap();
        }
        assert!(mutations(&h).is_empty());
        assert!(h.app.store.merge_waits().unwrap().is_empty());
        assert!(to(&h, TICKET).iter().any(|m| m.contains("fresh approval")));
    }
}

#[tokio::test]
async fn an_older_standalone_read_cannot_replace_a_new_board_decision() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    h.github.set_status(REPO, 7, "BLOCKED", false);
    let gate = Gate::new();
    h.github.fault(Rule::on("read").call(1).gate_after_effect(&gate));
    let peer = h.peer();
    let old = peer.wf.dispatch("merge", Some(TICKET), json!({"repo": REPO, "pr": 7, "head": HEAD, "method": "merge"}));
    tokio::pin!(old);
    tokio::select! {
        result = &mut old => panic!("standalone merge returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    interrupt_answer(&h, &card, "merge").await;
    gate.release();
    assert_eq!(old.await.unwrap()["status"], "refused");
    h.github.set_status(REPO, 7, "CLEAN", false);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
}

#[tokio::test]
async fn a_forwarded_hold_keeps_the_merge_claim_until_the_card_is_closed() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").gate(&gate));
    let hold = h.app.wf.answer(&card, "hold");
    tokio::pin!(hold);
    tokio::select! {
        result = &mut hold => panic!("hold returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    assert!(h.peer().wf.answer(&card, "merge").await.is_err());
    h.github.set_status(REPO, 7, "BLOCKED", false);
    let args = json!({"repo": REPO, "pr":7, "head": HEAD});
    assert_eq!(h.peer().wf.dispatch("merge", Some(TICKET), args).await.unwrap()["status"], "refused");
    assert!(h.app.store.merge_waits().unwrap().is_empty());
    h.github.finish(REPO, 7, "MERGED", Some(&at(5)), Some(MOVED));
    h.peer().wf.reconcile().await.unwrap();
    assert_eq!(cards(&h)[0]["id"], card);
    assert!(to(&h, WORKER).is_empty());
    gate.release();
    hold.await.unwrap();
    assert!(mutations(&h).is_empty());
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn a_ready_card_opened_during_reconcile_defers_delivery_while_hold_is_forwarded() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("squash")).await;
    open_pr(&h, false);
    opened(&h).await;
    let mut worker = h.app.store.link_get(WORKER).unwrap().unwrap();
    worker.pr.as_mut().unwrap().waiting = true;
    h.app.store.link_save(&worker).unwrap();
    let read = Gate::new();
    h.github.fault(Rule::on("reconcile").gate(&read));
    let peer = h.peer();
    let pass = peer.wf.reconcile();
    tokio::pin!(pass);
    tokio::select! {
        result = &mut pass => panic!("reconcile returned early: {result:?}"),
        _ = read.arrived() => {}
    }
    let card = ready_card(&h).await;
    let send = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").gate(&send));
    let hold = h.app.wf.answer(&card, "hold");
    tokio::pin!(hold);
    tokio::select! {
        result = &mut hold => panic!("hold returned early: {result:?}"),
        _ = send.arrived() => {}
    }
    h.github.finish(REPO, 7, "MERGED", Some(&at(5)), Some(MOVED));
    read.release();
    pass.await.unwrap();
    assert_eq!(cards(&h)[0]["id"], card);
    assert!(!h.app.store.pr_seen_get(REPO, 7).unwrap().is_some_and(|seen| seen.state == "MERGED"));
    send.release();
    hold.await.unwrap();
}

#[tokio::test]
async fn an_enqueue_timeout_during_recovery_does_not_authorize_another_enqueue() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    h.github.set_queue(REPO, 7, true, false);
    h.github.fault(Rule::on("enqueuePullRequest").fail_after_effect(inspan::fake::Failure::down("lost response")));
    h.app.wf.reconcile().await.unwrap();
    h.github.clear_faults();
    h.github.set_queue(REPO, 7, true, false);
    for _ in 0..3 {
        h.app.wf.reconcile().await.unwrap();
    }
    assert_eq!(mutations(&h), ["enqueuePullRequest"]);
    assert!(!cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_unknown_read_at_another_head_stops_the_approved_attempt() {
    let h = setup(merge_and_deploy());
    let card = answered_board(&h).await;
    h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
    h.github.set_unknown_reads(1);
    let gate = Gate::new();
    h.github.fault(Rule::on("read").call(1).gate_after_effect(&gate));
    let answer = h.app.wf.answer(&card, "merge and deploy");
    tokio::pin!(answer);
    tokio::select! {
        result = &mut answer => panic!("answer returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.github.update_pr(REPO, 7, json!({"headRefOid": HEAD}));
    gate.release();
    assert_eq!(answer.await.unwrap()["merge"]["status"], "refused");
    assert!(mutations(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn recovery_lets_an_unknown_merge_state_settle_before_refusing() {
    let h = setup(merge_only());
    let card = answered_board(&h).await;
    interrupt_answer(&h, &card, "merge").await;
    h.github.set_status(REPO, 7, "UNKNOWN", false);
    h.github.set_checks(REPO, 7, json!([]));
    let gate = Gate::new();
    h.github.fault(Rule::on("reconcile").gate_after_effect(&gate));
    let pass = h.app.wf.reconcile();
    tokio::pin!(pass);
    tokio::select! {
        result = &mut pass => panic!("reconcile returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.github.set_status(REPO, 7, "CLEAN", false);
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    h.github.set_unknown_reads(1);
    gate.release();
    pass.await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
}

const STATUSES: &[&str] = &["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"];

async fn with_statuses(h: &H) {
    h.github.set_planning_statuses(REPO, STATUSES);
    h.github.set_issue(REPO, inspan::fake::github_issue(41, "Grader", &[], T0));
    result(&h.exec("async () => wf.issueStatus({ url: 'acme/widgets#41', status: 'In progress' })").await);
}

async fn opened(h: &H) -> Value {
    let publishing = "Publishing: pr skill; passes: none configured";
    h.wf(WORKER, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD, "publishing": publishing})).await
}

#[tokio::test]
async fn a_split_goes_to_in_review_on_open_and_back_to_in_progress_when_an_earlier_pr_merges() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);

    let r = opened(&h).await;
    assert_eq!(r["issueStatus"]["status"], "In review", "{r}");
    assert_eq!(r["issueStatus"]["previous"], "In progress", "{r}");
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In review"));

    let card = ready_card(&h).await;
    let out = h.app.wf.answer(&card, "merge").await.unwrap();
    assert_eq!(out["merge"]["status"], "merged", "{out}");
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In progress"));
    let handled = digest(&h).await;
    assert!(
        handled
            .iter()
            .any(|l| l.contains("#41 PR 1/2 merged PR 1/2, so inspan moved acme/widgets#41 back to In progress")),
        "{handled:?}"
    );
}

#[tokio::test]
async fn a_merge_seen_by_the_reconcile_moves_an_earlier_part_back_to_in_progress() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "1/3", Some("rebase")).await;
    open_pr(&h, false);
    opened(&h).await;
    ready_card(&h).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In review"));

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(5), "headRef": null}),
    );
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_part_merged_before_its_first_reconcile_moves_back_to_in_progress() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "1/3", Some("rebase")).await;
    open_pr(&h, false);
    opened(&h).await;
    ready_card(&h).await;
    assert!(h.app.store.pr_seen_get(REPO, 7).unwrap().is_none());
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In review"));

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(5), "headRef": null}),
    );
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_part_first_seen_merged_before_tracking_leaves_the_status_in_review() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    h.clock.set(&at(5));
    ticket_and_worker(&h, "1/3", Some("rebase")).await;
    open_pr(&h, false);
    opened(&h).await;
    ready_card(&h).await;
    assert!(h.app.store.pr_seen_get(REPO, 7).unwrap().is_none());

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(-10), "headRef": null}),
    );
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In review"));
}

#[tokio::test]
async fn the_last_part_merging_leaves_the_status_in_review() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "2/2", Some("rebase")).await;
    open_pr(&h, false);
    opened(&h).await;

    let card = ready_card(&h).await;
    h.app.wf.answer(&card, "merge").await.unwrap();
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In review"));
}

#[tokio::test]
async fn a_merge_seen_after_the_next_part_opened_leaves_it_in_review() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    opened(&h).await;
    ready_card(&h).await;
    h.app.wf.reconcile().await.unwrap();

    let next = "mcp:w2";
    let mut th = thread(next, "idle", T0);
    th["projectId"] = json!("proj:widgets");
    h.fake.put(th);
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 2/2", "issue": "acme/widgets#41", "part": "2/2", "pr": {"format": "pr"}}))
        .await;
    h.wf(next, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;
    let mut pr = github_pr(MOVED, "CLEAN", false);
    pr["body"] = json!(GOOD);
    h.github.set_pr(REPO, 8, pr);
    let publishing = "Publishing: pr skill; passes: none configured";
    let r = h
        .wf(next, "pr", json!({"event": "opened", "repo": REPO, "pr": 8, "head": MOVED, "publishing": publishing}))
        .await;
    assert_eq!(r["issueStatus"]["status"], "In review", "{r}");

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MOVED}, "mergedAt": at(5), "headRef": null}),
    );
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In review"));
}

#[tokio::test]
async fn a_merged_follow_up_pr_of_an_earlier_part_moves_back_to_in_progress() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    open_pr(&h, false);
    opened(&h).await;
    let mut pr = github_pr(MOVED, "CLEAN", false);
    pr["body"] = json!(GOOD);
    h.github.set_pr(REPO, 9, pr);
    let publishing = "Publishing: pr skill; passes: none configured";
    h.wf(WORKER, "pr", json!({"event": "opened", "repo": REPO, "pr": 9, "head": MOVED, "publishing": publishing}))
        .await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "merged"), pull_request(REPO, 9, "open")]);
    h.tick(1).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In review"));

    h.github.update_pr(
        REPO,
        9,
        json!({"state": "MERGED", "mergeCommit": {"oid": HEAD}, "mergedAt": at(5), "headRef": null}),
    );
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_closed_ticket_lands_on_done_and_a_late_in_review_does_not_move_it_back() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "1/1", Some("rebase")).await;
    open_pr(&h, false);
    h.github.close_issue(REPO, 41);

    let r = h.wf(TICKET, "send", json!({"kind": "handoff", "body": "widgets#41 delivered"})).await;
    assert_eq!(r["issueStatus"]["status"], "Done", "the ticket's issue comes from its worker's link: {r}");
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("Done"));

    let r = opened(&h).await;
    assert_eq!(r["issueStatus"]["set"], false, "{r}");
    assert_eq!(r["issueStatus"]["reason"], "closed", "{r}");
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("Done"));
}

#[tokio::test]
async fn a_worker_handoff_leaves_a_closed_issue_to_its_ticket() {
    let h = setup(merge_only());
    with_statuses(&h).await;
    ticket_and_worker(&h, "1/1", Some("rebase")).await;
    h.github.close_issue(REPO, 41);

    let r = h.wf(WORKER, "send", json!({"kind": "handoff", "body": "PR 1/1 merged"})).await;
    assert!(r.get("issueStatus").is_none(), "{r}");
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("In progress"));
}

#[tokio::test]
async fn a_ready_pr_card_leaves_an_answered_ticket_card_revivable() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/1", Some("rebase")).await;
    let body = "**ACTION NEEDED:** decide the bootlog check: reply \"a\" or \"b\"";
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": body})).await;
    let id = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, "Tell me what the bootlog check guards first").await.unwrap();
    open_pr(&h, false);
    let merge = ready_card(&h).await;
    assert_eq!(gate_of(&h, TICKET).as_deref(), Some("bootlog"));
    let out = h.wf(TICKET, "reviveCard", json!({"card": id, "answer": "It catches kernel panics."})).await;
    assert_eq!(out["card"], id.as_str(), "{out}");
    let open: Vec<Value> = cards(&h).into_iter().map(|c| c["id"].clone()).collect();
    assert_eq!(open, vec![json!(merge), json!(id)], "the PR's merge card and the revived card are both open");
}

#[tokio::test]
async fn pr_driven_status_moves_skip_when_the_issue_slug_moved_to_another_node() {
    let h = setup(merge_only());
    h.github.set_planning_statuses(REPO, STATUSES);
    let mut orig = inspan::fake::github_issue(41, "Grader", &[], T0);
    orig["id"] = json!("I_orig_41");
    h.github.set_issue(REPO, orig);
    result(&h.exec("async () => wf.issueStatus({ url: 'acme/widgets#41', status: 'In progress' })").await);
    ticket_and_worker(&h, "1/2", Some("rebase")).await;
    assert!(h.app.store.link_set_issue_node(WORKER, TICKET, "acme/widgets#41", "I_orig_41").unwrap());
    open_pr(&h, false);

    // Replace the slug with another issue node before wf.pr opened runs.
    let mut replacement = inspan::fake::github_issue(41, "Other repo's #41", &[], T0);
    replacement["id"] = json!("I_other_41");
    h.github.set_issue(REPO, replacement);
    result(&h.exec("async () => wf.issueStatus({ url: 'acme/widgets#41', status: 'Backlog' })").await);

    let r = opened(&h).await;
    assert_eq!(r["issueStatus"]["set"], false, "{r}");
    assert_eq!(r["issueStatus"]["reason"], "otherIssue", "{r}");
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("Backlog"));

    // Merging part 1/2 must also skip moving the replacement issue to In progress.
    let card = ready_card(&h).await;
    let out = h.app.wf.answer(&card, "merge").await.unwrap();
    assert_eq!(out["merge"]["status"], "merged", "{out}");
    assert_eq!(h.github.issue_status(REPO, 41).as_deref(), Some("Backlog"));
}

#[tokio::test]
async fn github_rejecting_the_expected_head_revokes_the_whole_approval() {
    for queue in [false, true] {
        let h = setup(merge_and_deploy());
        let card = answered_board(&h).await;
        interrupt_answer(&h, &card, "merge and deploy").await;
        open_pr(&h, queue);
        let op = if queue { "enqueuePullRequest" } else { "mergePullRequest" };
        let gate = Gate::new();
        h.github.fault(Rule::on(op).gate(&gate));
        let pass = h.app.wf.reconcile();
        tokio::pin!(pass);
        tokio::select! {
            result = &mut pass => panic!("reconcile returned early: {result:?}"),
            _ = gate.arrived() => {}
        }
        h.github.update_pr(REPO, 7, json!({"headRefOid": MOVED}));
        gate.release();
        pass.await.unwrap();
        assert!(h.app.store.merge_waits().unwrap().is_empty());
        assert_eq!(h.app.store.meta_get("merge_answer:acme/widgets#7").unwrap(), None);
        assert!(to(&h, TICKET).iter().any(|m| m.contains("fresh approval")));
        h.github.update_pr(REPO, 7, json!({"headRefOid": HEAD}));
        h.app.wf.reconcile().await.unwrap();
        assert_eq!(mutations(&h), [op]);
    }
}

#[tokio::test]
async fn a_delayed_terminal_read_cannot_erase_a_replacement_pr_approval() {
    let h = setup(merge_only());
    ticket_and_worker(&h, "1/2", Some("squash")).await;
    open_pr(&h, false);
    h.github.finish(REPO, 7, "MERGED", Some(&at(5)), Some(MOVED));
    let gate = Gate::new();
    h.github.fault(Rule::on("read").call(1).gate_after_effect(&gate));
    let peer = h.peer();
    let old = peer.wf.dispatch("merge", Some(TICKET), json!({"repo":REPO,"pr":7,"head":HEAD}));
    tokio::pin!(old);
    tokio::select! {
        result = &mut old => panic!("standalone merge returned early: {result:?}"),
        _ = gate.arrived() => {}
    }
    open_pr(&h, false);
    h.github.reassign_id(REPO, 7);
    opened(&h).await;
    let card = ready_card(&h).await;
    h.github.set_status(REPO, 7, "BLOCKED", false);
    assert_eq!(h.app.wf.answer(&card, "merge").await.unwrap()["merge"]["status"], "waiting");
    let wait = h.app.store.merge_wait_get(REPO, 7).unwrap().unwrap();
    gate.release();
    assert_eq!(old.await.unwrap()["status"], "refused");
    assert_eq!(h.app.store.merge_wait_get(REPO, 7).unwrap(), Some(wait));
    h.github.set_status(REPO, 7, "CLEAN", false);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(merge_methods(&h), ["SQUASH"]);
}

#[tokio::test]
async fn adoption_claims_ready_prs_and_followups_even_without_a_merge_method() {
    for followup in [false, true] {
        let h = setup(merge_only());
        ticket_and_worker(&h, "1/2", None).await;
        open_pr(&h, false);
        if followup {
            opened(&h).await;
            let mut worker = h.app.store.link_get(WORKER).unwrap().unwrap();
            let pr = worker.pr.as_mut().unwrap();
            pr.number = 8;
            pr.followups.push((REPO.into(), 7));
            h.app.store.link_save(&worker).unwrap();
        } else {
            ready_card(&h).await;
        }
        let heir = "mcp:ticket2";
        h.wf(heir, "join", json!({"parent": BOARD, "label":"widgets#42", "role":"ticket"})).await;
        let gate = Gate::new();
        h.github.fault(Rule::on("mergePullRequest").gate(&gate));
        let peer = h.peer();
        let direct = peer.wf.dispatch("merge", Some(TICKET), json!({"repo":REPO,"pr":7,"head":HEAD}));
        tokio::pin!(direct);
        tokio::select! {
            result = &mut direct => panic!("standalone merge returned early: {result:?}"),
            _ = gate.arrived() => {}
        }
        let err = h.wf_err(heir, "adopt", json!({"from":TICKET})).await;
        assert!(err.contains("retry adoption"), "{err}");
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().parent, TICKET);
        gate.release();
        direct.await.unwrap();
        h.wf(heir, "adopt", json!({"from":TICKET})).await;
        assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().parent, heir);
    }
}
