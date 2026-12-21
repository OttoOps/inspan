use crate::common::*;
use inspan::board::{BOARD, Card, CardRef};
use inspan::fake::{
    Failure, Gate, Rule, base_ref, check_run, github_pr, project as project_json, pull_request, review_threads,
    thread as thread_json,
};
use inspan::loose_action::LooseCause;
use serde_json::{Value, json};

const SOLO: &str = "mcp:solo";
const REPO: &str = "acme/widgets";
const URL: &str = "https://github.com/acme/widgets/pull/7";
const ISSUE: &str = "https://github.com/acme/widgets/issues/41";
const HEAD: &str = "1111111111111111111111111111111111111111";
const REBASED: &str = "2222222222222222222222222222222222222222";
const MERGED: &str = "3333333333333333333333333333333333333333";

async fn report_issue(h: &H, thread: &str) {
    report(h, thread, ISSUE).await;
}

async fn report(h: &H, thread: &str, issue: &str) {
    if h.fake.thread(thread).is_none() {
        h.fake.put(thread_json(thread, "idle", T0));
    }
    let code = format!("async () => wf.issue({{ url: '{issue}', title: 'Fix the grader' }})");
    assert_eq!(result(&h.exec_as(thread, &code).await)["added"], true);
}

async fn board_pass(h: &H, minutes: i64) {
    h.clock.set(&at(minutes));
    h.app.wf.board_tick().await.unwrap();
    h.app.wf.reconcile().await.unwrap();
}

fn pr_cards(h: &H) -> Vec<Card> {
    h.app.wf.cards().unwrap().into_iter().filter(|c| c.kind == "report" && c.text.contains("acme/widgets#7")).collect()
}

fn resolved_pr_cards(h: &H) -> Vec<Card> {
    let all = h.app.wf.cards_with(true).unwrap();
    all.into_iter().filter(|c| c.resolved.is_some() && c.text.contains("acme/widgets#7")).collect()
}

fn reads_of(h: &H, op: &str) -> usize {
    h.github.operations().iter().filter(|o| *o == op).count()
}

#[tokio::test]
async fn a_conflicting_loose_pr_raises_one_card_per_head_that_clears_on_a_clean_rebase() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let c = &cards[0];
    assert_eq!(c.ticket, None, "no ticket works the issue, so the card is the board's");
    assert!(c.text.starts_with("acme/widgets#7 conflicts with its base branch at 1111111"), "{}", c.text);
    assert!(c.text.contains(&format!("here: {URL}")), "{}", c.text);
    assert_eq!(c.pr_url.as_deref(), Some(URL));
    let body = h.app.store.msg_get(c.handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains(&format!("It was opened from https://t3/{SOLO}.")), "the card names its thread: {body}");
    assert!(!c.text.contains("reply \"merge\""), "a loose PR gets no merge card: {}", c.text);
    assert!(c.approval.is_none());

    board_pass(&h, 10).await;
    assert_eq!(pr_cards(&h).len(), 1, "the same head raises no second card");

    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNKNOWN"}));
    board_pass(&h, 12).await;
    assert_eq!(pr_cards(&h).len(), 1, "a read that cannot tell keeps the card");
    h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "DIRTY"}));
    board_pass(&h, 14).await;
    assert_eq!(pr_cards(&h).len(), 1);

    h.github.update_pr(REPO, 7, json!({"headRefOid": REBASED, "mergeStateStatus": "CLEAN"}));
    board_pass(&h, 20).await;
    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
    let done = resolved_pr_cards(&h);
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(done[0].resolution.as_deref().is_some_and(|r| r.contains("2222222")), "{:?}", done[0].resolution);
}

#[tokio::test]
async fn a_conflict_card_moves_to_the_new_head_and_leaves_when_the_pr_merges() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    board_pass(&h, 1).await;

    h.github.update_pr(REPO, 7, json!({"headRefOid": REBASED}));
    board_pass(&h, 10).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "the old head's card goes, the new head's comes: {cards:?}");
    assert!(cards[0].text.contains("at 2222222"), "{}", cards[0].text);

    h.github.update_pr(
        REPO,
        7,
        json!({"state": "MERGED", "mergeCommit": {"oid": MERGED}, "mergedAt": at(15), "closedAt": at(15)}),
    );
    board_pass(&h, 20).await;
    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_failing_required_check_raises_a_checks_card_and_an_advisory_one_does_not() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.require_checks(REPO, &["test"]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "UNSTABLE", false));
    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS"), check_run("lint", "FAILURE")]));

    board_pass(&h, 1).await;
    assert!(pr_cards(&h).is_empty(), "a check the base does not require holds nothing: {:?}", pr_cards(&h));

    h.github.set_checks(REPO, 7, json!([check_run("test", "FAILURE"), check_run("lint", "FAILURE")]));
    board_pass(&h, 10).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].text.starts_with("acme/widgets#7 fails a check that counts at 1111111: "), "{}", cards[0].text);
    let body = h.app.store.msg_get(cards[0].handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains("Failing: test (FAILURE)."), "{body}");
    assert!(!body.contains("lint"), "{body}");

    h.github.set_checks(REPO, 7, json!([check_run("test", "SUCCESS")]));
    board_pass(&h, 20).await;
    assert!(pr_cards(&h).is_empty(), "the card goes once the check passes: {:?}", pr_cards(&h));
}

fn threaded(head: &str, base: serde_json::Value, resolved: &[bool]) -> serde_json::Value {
    let mut pr = github_pr(head, "BLOCKED", false);
    pr["baseRef"] = base;
    pr["reviewThreads"] = review_threads(resolved);
    pr
}

#[tokio::test]
async fn unresolved_threads_the_base_requires_resolved_raise_one_card_per_head_that_clears_once_they_resolve() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, threaded(HEAD, base_ref(false, true), &[false, true, false]));

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let c = &cards[0];
    assert!(
        c.text.starts_with("acme/widgets#7 has unresolved review threads that block its merge at 1111111: "),
        "{}",
        c.text
    );
    assert!(c.text.contains(&format!("here: {URL}")), "{}", c.text);
    assert_eq!(c.pr.as_ref().and_then(|p| p.loose.as_deref()), Some("threads"));
    let body = h.app.store.msg_get(c.handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains("requires every review thread resolved"), "{body}");

    h.github.update_pr(REPO, 7, json!({"reviewThreads": review_threads(&[false, true, true])}));
    board_pass(&h, 10).await;
    assert_eq!(pr_cards(&h).len(), 1, "the same head raises no second card");

    let mut unknown = base_ref(false, false);
    unknown["rules"]["pageInfo"]["hasNextPage"] = json!(true);
    h.github.update_pr(REPO, 7, json!({"baseRef": unknown}));
    board_pass(&h, 12).await;
    assert_eq!(pr_cards(&h).len(), 1, "a read that cannot tell keeps the card");

    h.github.update_pr(
        REPO,
        7,
        json!({"baseRef": base_ref(false, true), "reviewThreads": review_threads(&[true, true, true])}),
    );
    board_pass(&h, 20).await;
    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
    let done = resolved_pr_cards(&h);
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(done[0].resolution.as_deref().is_some_and(|r| r.contains("cleared")), "{:?}", done[0].resolution);
    assert_eq!(reads_of(&h, "requestedChanges"), 0, "{:?}", h.github.operations());
}

#[tokio::test]
async fn advisory_review_threads_raise_no_card_and_a_classic_rule_makes_them_block() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, threaded(HEAD, base_ref(false, false), &[false]));

    board_pass(&h, 1).await;
    assert!(pr_cards(&h).is_empty(), "a thread the base does not require resolved holds nothing: {:?}", pr_cards(&h));

    h.github.update_pr(REPO, 7, json!({"baseRef": base_ref(true, false)}));
    board_pass(&h, 10).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].text.contains("has unresolved review threads that block its merge"), "{}", cards[0].text);
}

#[tokio::test]
async fn a_threads_card_moves_to_the_new_head_and_leaves_when_the_pr_closes() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, threaded(HEAD, base_ref(false, true), &[false]));
    board_pass(&h, 1).await;

    h.github.update_pr(REPO, 7, json!({"headRefOid": REBASED}));
    board_pass(&h, 10).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "the old head's card goes, the new head's comes: {cards:?}");
    assert!(cards[0].text.contains("at 2222222"), "{}", cards[0].text);
    let moved = resolved_pr_cards(&h);
    assert!(moved[0].resolution.as_deref().is_some_and(|r| r.contains("head moved")), "{moved:?}");

    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(15)}));
    board_pass(&h, 20).await;
    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_loose_card_resolves_once_a_worker_tracks_its_pr() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, threaded(HEAD, base_ref(false, true), &[false]));
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h).len(), 1);

    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.tick(5).await;
    board_pass(&h, 10).await;

    assert!(pr_cards(&h).iter().all(|c| c.pr.as_ref().is_none_or(|p| p.loose.is_none())), "{:?}", pr_cards(&h));
    let done = resolved_pr_cards(&h);
    assert!(done.iter().any(|c| c.resolution.as_deref().is_some_and(|r| r.contains("tracks it now"))), "{done:?}");
}

#[tokio::test]
async fn a_loose_card_resolves_once_another_ticket_links_its_pr() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h).len(), 1);

    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 7, "open")]);
    h.tick(5).await;
    board_pass(&h, 10).await;

    assert!(pr_cards(&h).iter().all(|c| c.pr.as_ref().is_none_or(|p| p.loose.is_none())), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_ticket_claim_clears_closing_cards_and_stops_loose_reads_after_issue_dismissal() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(pr_cards(&h).len(), 1);
    let reads = reads_of(&h, "reconcile");

    h.app.wf.dismiss_new_issue("n1").await.unwrap();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "side", "role": "ticket"})).await;
    h.fake.set_prs(TICKET, vec![pull_request(REPO, 7, "open")]);
    h.tick(2).await;
    h.app.wf.reconcile().await.unwrap();

    assert_eq!(reads_of(&h, "reconcile"), reads);
    assert!(pr_cards(&h).is_empty());
    assert_eq!(resolved_pr_cards(&h).len(), 1);
    assert_eq!(h.app.wf.snapshot().unwrap()["tree"][0]["pr"]["verdict"], "conflict");

    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.app.wf.reconcile().await.unwrap();
    assert_eq!(h.app.wf.snapshot().unwrap()["loosePrs"][0]["url"], URL);
}

#[tokio::test]
async fn a_reply_to_a_loose_card_another_ticket_took_over_before_reconcile_is_refused() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    let card = pr_cards(&h).remove(0);
    assert_eq!(card.ticket.as_deref(), Some(TICKET));

    const OTHER: &str = "mcp:other-ticket";
    h.fake.put(thread_json(OTHER, "idle", T0));
    let other = json!({"parent": BOARD, "label": "widgets#60", "role": "ticket", "issue": "acme/widgets#60"});
    h.wf(OTHER, "join", other).await;
    h.fake.set_prs(OTHER, vec![pull_request(REPO, 7, "open")]);
    h.tick(5).await;

    let err = h.app.wf.answer(&card.id, "rebased").await.unwrap_err();
    assert!(format!("{err:#}").contains("is stale"), "{err:#}");
    let err = h.app.wf.discuss_at(&card.id, "why is it stale", &Default::default()).await.unwrap_err();
    assert!(format!("{err:#}").contains("is stale"), "{err:#}");
    let sent = h.fake.sent();
    assert!(
        sent.iter().all(|m| !m.to_string().contains("rebased") && !m.to_string().contains("why is it")),
        "{sent:?}"
    );
}

#[tokio::test]
async fn a_loose_pr_for_a_tickets_issue_raises_its_card_on_the_ticket() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].ticket.as_deref(), Some(TICKET));
    assert!(cards[0].text.contains("rebase it on its base branch"), "{}", cards[0].text);

    board_pass(&h, 10).await;
    assert_eq!(pr_cards(&h).len(), 1, "the same head raises no second card on the ticket");
}

#[tokio::test]
async fn loose_prs_cost_no_review_detail_read_per_reconcile() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    let mut pr = github_pr(HEAD, "DIRTY", false);
    pr["reviewDecision"] = json!("CHANGES_REQUESTED");
    h.github.set_pr(REPO, 7, pr);

    board_pass(&h, 1).await;
    board_pass(&h, 10).await;
    board_pass(&h, 20).await;

    assert!(reads_of(&h, "reconcile") >= 3, "{:?}", h.github.operations());
    assert_eq!(reads_of(&h, "requestedChanges"), 0, "{:?}", h.github.operations());
    assert_eq!(pr_cards(&h).len(), 1);
}

#[tokio::test]
async fn with_reconcile_off_a_loose_pr_raises_no_card() {
    let config = inspan::config::Config::from_value(json!({"board": {"reconcileIdleMinutes": 0}})).unwrap();
    let h = H::build(Vec::new(), config);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));

    for m in [1, 10] {
        h.clock.set(&at(m));
        h.app.wf.board_tick().await.unwrap();
        h.app.wf.reconcile_if_due().await.unwrap();
    }
    assert_eq!(h.app.wf.snapshot().unwrap()["loosePrs"].as_array().unwrap().len(), 1);
    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn closing_pr_cards_name_the_issue_not_an_opener() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let body = h.app.store.msg_get(cards[0].handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains(&format!("It closes acme/widgets#41, reported from https://t3/{SOLO}.")), "{body}");
    assert!(!body.contains("opened from"), "{body}");
}

#[tokio::test]
async fn loose_cards_stop_at_eight_and_leave_the_rest_of_the_board_room() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    let prs: Vec<_> = (1..=9).map(|n| pull_request(REPO, n, "open")).collect();
    h.fake.set_prs(SOLO, prs);
    for n in 1..=9 {
        h.github.set_pr(REPO, n, github_pr(HEAD, "DIRTY", false));
    }

    board_pass(&h, 1).await;
    board_pass(&h, 10).await;

    let loose = h.app.wf.cards().unwrap().into_iter().filter(|c| c.text.contains("conflicts with its base")).count();
    assert_eq!(loose, 8);
}

#[tokio::test]
async fn a_ticket_report_worded_like_a_loose_card_stays_the_tickets() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    let body = format!("**ACTION NEEDED:** acme/widgets#7 conflicts with its base branch at 1111111, here: {URL}");
    h.wf(TICKET, "send", json!({"kind": "report", "body": body})).await;

    board_pass(&h, 1).await;
    board_pass(&h, 10).await;

    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "a ticket's own report is not a loose card: {cards:?}");
    assert_eq!(cards[0].ticket.as_deref(), Some(TICKET));
}

#[tokio::test]
async fn a_card_follows_its_pr_onto_the_ticket_its_issue_becomes() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 41, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h)[0].ticket, None);

    let ticket = json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"});
    h.wf(TICKET, "join", ticket).await;
    board_pass(&h, 10).await;
    board_pass(&h, 20).await;

    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].ticket.as_deref(), Some(TICKET));
    let done = resolved_pr_cards(&h);
    assert!(done.iter().any(|c| c.resolution.as_deref() == Some("moved to widgets#41")), "{done:?}");

    h.app.wf.close_ticket(TICKET, false).await.unwrap();
    board_pass(&h, 30).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "a card moved off the board comes back when its ticket closes: {cards:?}");
    assert_eq!(cards[0].ticket, None);
}

#[tokio::test]
async fn a_loose_card_whose_row_ended_outside_reconcile_goes_on_the_next_tick() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h).len(), 1);

    h.clock.set(&at(5));
    assert!(h.app.store.loose_pr_end(REPO, 7, &at(5), &at(5)).unwrap());
    h.app.wf.board_tick().await.unwrap();

    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_closed_tickets_loose_card_comes_back_on_the_board() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h)[0].ticket.as_deref(), Some(TICKET));

    h.app.wf.close_ticket(TICKET, false).await.unwrap();
    assert!(pr_cards(&h).is_empty());
    board_pass(&h, 10).await;

    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "the PR still conflicts, so its card comes back: {cards:?}");
    assert_eq!(cards[0].ticket, None);
}

#[tokio::test]
async fn a_card_keeps_its_pr_link_when_a_long_repository_name_cuts_its_text() {
    let h = H::new();
    let repo = format!("{}/{}", "o".repeat(39), "r".repeat(100));
    let url = format!("https://github.com/{repo}/pull/7");
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(&repo, 7, "open")]);
    let mut pr = github_pr(HEAD, "BLOCKED", false);
    pr["baseRef"] = base_ref(true, false);
    pr["reviewThreads"] = review_threads(&[false]);
    h.github.set_pr(&repo, 7, pr);

    board_pass(&h, 1).await;
    let cards: Vec<Card> = h.app.wf.cards().unwrap().into_iter().filter(|c| c.kind == "report").collect();
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(!cards[0].text.contains(&url), "the action line is cut: {}", cards[0].text);
    assert_eq!(cards[0].pr_url.as_deref(), Some(url.as_str()));
}

#[tokio::test]
async fn a_loose_pr_ending_leaves_the_cards_of_another_pr_in_its_repository() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open"), pull_request(REPO, 8, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_pr(REPO, 8, github_pr(HEAD, "DIRTY", false));
    let eights = |resolved: bool| {
        let all = h.app.wf.cards_with(true).unwrap();
        all.into_iter().filter(|c| c.text.contains("acme/widgets#8 ") && c.resolved.is_some() == resolved).count()
    };
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h).len(), 1, "{:?}", pr_cards(&h));
    assert_eq!(eights(false), 1);

    h.github.update_pr(
        REPO,
        8,
        json!({"state": "MERGED", "mergeCommit": {"oid": MERGED}, "mergedAt": at(5), "closedAt": at(5)}),
    );
    board_pass(&h, 10).await;

    assert_eq!((eights(false), eights(true)), (0, 1), "#8's own card goes when it merges");
    assert_eq!(pr_cards(&h).len(), 1, "#8 merging must not take #7's card: {:?}", pr_cards(&h));
    assert!(resolved_pr_cards(&h).is_empty(), "{:?}", resolved_pr_cards(&h));
}

#[tokio::test]
async fn a_loose_card_whose_row_is_gone_while_its_pr_stays_open_says_it_left_the_board() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_queue(REPO, 7, true, true);
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h).len(), 1, "{:?}", pr_cards(&h));

    h.clock.set(&at(5));
    assert!(h.app.store.loose_pr_end(REPO, 7, &at(5), &at(5)).unwrap());
    assert!(h.app.store.loose_pr_prune(REPO, 7, &at(5)).unwrap());
    h.app.wf.reconcile().await.unwrap();

    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
    let done = resolved_pr_cards(&h);
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].resolution.as_deref(), Some("no longer on the board"), "{done:?}");
}

#[tokio::test]
async fn a_head_the_thread_reported_holds_cards_for_the_older_head_the_forge_still_shows() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": REBASED})).await;

    board_pass(&h, 1).await;
    assert!(pr_cards(&h).is_empty(), "the forge has not caught up with the reported head: {:?}", pr_cards(&h));

    h.github.update_pr(REPO, 7, json!({"headRefOid": REBASED}));
    board_pass(&h, 5).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].text.contains("conflicts with its base branch at 2222222"), "{}", cards[0].text);
}

#[tokio::test]
async fn a_dismissed_loose_card_stays_gone_while_its_head_and_cause_stay() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    board_pass(&h, 1).await;
    let card = pr_cards(&h).remove(0);

    h.app.wf.dismiss(&card.id).await.unwrap();
    board_pass(&h, 10).await;
    board_pass(&h, 20).await;

    assert!(pr_cards(&h).is_empty(), "a dismissed card is not raised again for the same head: {:?}", pr_cards(&h));
}

#[tokio::test]
async fn a_reply_to_a_tickets_loose_card_reaches_the_ticket() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);
    board_pass(&h, 1).await;
    let card = pr_cards(&h).remove(0);
    assert_eq!(card.ticket.as_deref(), Some(TICKET));

    h.app.wf.answer(&card.id, "rebased").await.unwrap();

    let sent = h.fake.sent();
    assert!(sent.iter().any(|m| m["threadId"] == TICKET && m.to_string().contains("rebased")), "{sent:?}");
}

#[tokio::test]
async fn a_loose_card_goes_to_the_issueless_ticket_of_its_own_thread_and_no_other() {
    const OTHER: &str = "mcp:other-ticket";
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    h.fake.put(thread_json(OTHER, "idle", T0));
    h.wf(OTHER, "join", json!({"parent": BOARD, "label": "chores", "role": "ticket"})).await;

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].ticket, None, "a ticket with no issue that did not open the PR does not take its card");

    h.wf(SOLO, "join", json!({"parent": BOARD, "label": "solo", "role": "ticket"})).await;
    board_pass(&h, 10).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].ticket.as_deref(), Some(SOLO), "the thread that opened the PR is a ticket now");
}

#[tokio::test]
async fn a_closing_loose_card_on_a_ticket_names_no_reporter_when_no_thread_reported_the_issue() {
    let h = H::new();
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.github.set_closing(REPO, 50, &[(REPO, 7)]);

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let body = h.app.store.msg_get(cards[0].handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.ends_with("It closes acme/widgets#50."), "{body}");
}

#[tokio::test]
async fn a_loose_card_names_its_thread_from_the_issue_it_reported_once_t3_no_longer_has_it() {
    const OTHER: &str = "mcp:other";
    let h = H::new();
    report(&h, OTHER, "https://github.com/acme/widgets/issues/42").await;
    report_issue(&h, SOLO).await;
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    h.wf(SOLO, "pr", json!({"event": "opened", "repo": REPO, "pr": 7, "head": HEAD})).await;
    h.fake.remove(SOLO);

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let body = h.app.store.msg_get(cards[0].handle.as_deref().unwrap()).unwrap().unwrap().body;
    assert!(body.contains(&format!("It was opened from https://t3/{SOLO}.")), "{body}");
}

const TICKET_ASKS: &str = "**ACTION NEEDED:** decide whether acme/widgets#7 goes in this release, here: https://github.com/acme/widgets/pull/7";

async fn ticket_asks_about_the_pr(h: &H) {
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "release", "body": TICKET_ASKS})).await;
}

#[tokio::test]
async fn a_loose_card_resolves_once_a_tickets_own_card_names_its_pr() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "DIRTY", false));
    board_pass(&h, 1).await;
    assert_eq!(pr_cards(&h).len(), 1);

    ticket_asks_about_the_pr(&h).await;
    board_pass(&h, 10).await;

    assert!(pr_cards(&h).is_empty(), "{:?}", pr_cards(&h));
    let done = resolved_pr_cards(&h);
    assert!(done.iter().any(|c| c.resolution.as_deref().is_some_and(|r| r.contains("tracks it now"))), "{done:?}");
}

#[tokio::test]
async fn a_loose_pr_a_tickets_card_names_has_its_requested_changes_read() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    let mut pr = github_pr(HEAD, "BLOCKED", false);
    pr["reviewDecision"] = json!("CHANGES_REQUESTED");
    h.github.set_pr(REPO, 7, pr);
    board_pass(&h, 1).await;
    assert_eq!(reads_of(&h, "requestedChanges"), 0, "{:?}", h.github.operations());

    ticket_asks_about_the_pr(&h).await;
    board_pass(&h, 10).await;

    assert_eq!(reads_of(&h, "requestedChanges"), 1, "{:?}", h.github.operations());
}

#[tokio::test]
async fn a_closed_loose_pr_a_worker_tracks_reopens_its_row_when_the_pr_reopens() {
    let h = H::new();
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, github_pr(HEAD, "CLEAN", false));
    let ticket = json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"});
    h.wf(TICKET, "join", ticket).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#50 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.tick(0).await;
    board_pass(&h, 1).await;
    h.github.update_pr(REPO, 7, json!({"state": "CLOSED", "closedAt": at(2)}));
    board_pass(&h, 3).await;
    assert!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().ended_at.is_some());

    h.github.update_pr(REPO, 7, json!({"state": "OPEN", "closedAt": null}));
    board_pass(&h, 5).await;

    let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!(row.ended_at, None, "{row:?}");
}

fn authored_pr(head: &str, merge_state: &str, branch: &str, author: Value) -> Value {
    let mut pr = github_pr(head, merge_state, false);
    pr["headRefName"] = json!(branch);
    pr["baseRefName"] = json!("main");
    pr["isCrossRepository"] = json!(false);
    pr["author"] = author;
    pr
}

fn board_user_author() -> Value {
    json!({"__typename": "User", "login": "board-user"})
}

fn bind_project(h: &H, id: &str, root: &str, repo: &str) {
    h.fake.set_projects(vec![project_json(id, root)]);
    h.remotes.set(root, &format!("https://github.com/{repo}.git"));
}

#[tokio::test]
async fn unticketed_loose_pr_cards_show_cause_specific_actions_without_merge_boilerplate() {
    let h = H::new();
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);

    let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
    let mut failed_check = check_run("cargo-test", "FAILURE");
    failed_check["isRequired"] = json!(true);
    pr["commits"] = json!({"nodes": [{"commit": {"oid": HEAD, "statusCheckRollup": {"contexts": {
        "pageInfo": {"hasNextPage": false},
        "nodes": [failed_check]
    }}}}]});
    pr["baseRef"] = base_ref(true, false);
    pr["reviewThreads"] = review_threads(&[false]);
    h.github.set_pr(REPO, 7, pr);

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 3, "{cards:?}");

    for c in &cards {
        assert_eq!(c.ticket, None);
        assert!(!c.text.contains("no ticket tracks it"), "unexpected boilerplate: {}", c.text);
        assert!(!c.text.contains("wf.merge"), "loose card must not mention wf.merge: {}", c.text);
        let loose = c.loose_pr.as_ref().expect("loose_pr metadata present");
        assert_eq!(loose.repo, REPO);
        assert_eq!(loose.number, 7);
        assert_eq!(loose.branch.as_deref(), Some("feat/fix-7"));
        assert_eq!(loose.base_branch.as_deref(), Some("main"));
        assert_eq!(loose.reason, None);
        let want_action = match loose.cause {
            LooseCause::Conflict => "Rebase & resolve",
            LooseCause::Checks => "Fix checks",
            LooseCause::Threads => "Address review",
        };
        assert_eq!(loose.action.as_deref(), Some(want_action));
        assert_eq!(c.options, vec![want_action.to_string()]);
    }

    let snap = h.app.wf.snapshot().unwrap();
    let placed = snap["cards"].as_array().unwrap();
    assert_eq!(placed.len(), 3);
    for p in placed {
        assert_eq!(p["repo"], json!(REPO));
        assert!(p["loosePr"]["action"].is_string());
    }
}

#[tokio::test]
async fn clicking_loose_pr_action_launches_worktree_thread_links_pr_and_resolves_card() {
    let h = H::new();
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));

    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1);
    let c = &cards[0];

    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["launched"], true);
    let thread_id = out["threadId"].as_str().unwrap().to_string();
    assert_eq!(out["branch"], json!("feat/fix-7"));

    let launched = h.fake.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(launched[0]["projectId"], json!("proj-widgets"));
    assert_eq!(
        launched[0]["workspaceStrategy"],
        json!({
            "type": "worktree",
            "branch": "feat/fix-7",
            "baseRef": "origin/feat/fix-7",
            "startFromOrigin": true,
        })
    );
    assert!(launched[0]["message"].as_str().unwrap().contains(URL));

    let linked = h.fake.linked_prs();
    assert_eq!(linked, vec![json!({"threadId": thread_id, "url": URL})]);

    let link = h.app.store.link_get(&thread_id).unwrap().expect("board link saved");
    assert_eq!(link.parent, BOARD);
    assert_eq!(link.project.as_deref(), Some("proj-widgets"));
    assert_eq!(link.pr.as_ref().map(|p| (p.repo.as_str(), p.number)), Some((REPO, 7)));

    assert!(pr_cards(&h).is_empty(), "loose card resolved after tracking");
    let done = resolved_pr_cards(&h);
    assert_eq!(done.len(), 1);
    assert!(done[0].resolution.as_deref().unwrap_or_default().contains("fix thread launched"));

    // Subsequent reconcile must not re-raise the loose card now that the PR is tracked.
    board_pass(&h, 10).await;
    assert!(pr_cards(&h).is_empty());
    assert_eq!(h.fake.launched().len(), 1);
}

async fn conflict_card(h: &H) -> Card {
    bind_project(h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
    board_pass(h, 1).await;
    pr_cards(h).pop().unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_fix_click_whose_worktree_is_ready_within_the_wait_links_the_pr_and_resolves_the_card() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(2).gate(&gate));

    let want = CardRef::default();
    let answer = h.app.wf.answer_at(&c.id, "Rebase & resolve", &want);
    tokio::pin!(answer);
    tokio::select! {
        result = &mut answer => panic!("answer returned before the worktree was ready: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.fake.update("launch:1", json!({"status": "running"}));
    gate.release();
    let out = answer.await.unwrap();

    assert_eq!(out["launched"], true);
    assert_eq!(out["preparing"], Value::Null, "{out}");
    assert_eq!(out["threadId"], json!("launch:1"));
    assert_eq!(h.fake.linked_prs(), vec![json!({"threadId": "launch:1", "url": URL})]);
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert!(pr_cards(&h).is_empty());
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_fix_click_still_preparing_after_the_wait_is_accepted_and_finished_before_the_next_board_pass() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));

    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["launched"], true);
    assert_eq!(out["preparing"], true, "{out}");
    assert_eq!(out["error"], Value::Null, "{out}");
    assert_eq!(pr_cards(&h).len(), 1, "the card stays open until the thread is tracked");
    assert!(h.fake.linked_prs().is_empty());

    h.fake.update("launch:1", json!({"status": "running"}));
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;

    assert_eq!(h.fake.linked_prs(), vec![json!({"threadId": "launch:1", "url": URL})]);
    assert!(h.app.store.link_get("launch:1").unwrap().is_some(), "tracked without waiting for a board pass");
    assert!(pr_cards(&h).is_empty());
    assert_eq!(h.fake.launched().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_starting_fix_thread_with_no_worktree_yet_is_never_relaunched() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("starting"));
    let gate = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(1).gate(&gate));

    let want = CardRef::default();
    let answer = h.app.wf.answer_at(&c.id, "Rebase & resolve", &want);
    tokio::pin!(answer);
    tokio::select! {
        result = &mut answer => panic!("answer returned before reading the thread: {result:?}"),
        _ = gate.arrived() => {}
    }
    h.fake.update("launch:1", json!({"worktreePath": null}));
    gate.release();
    let out = answer.await.unwrap();
    assert_eq!(out["preparing"], true, "{out}");
    assert_eq!(h.fake.launched().len(), 1, "a starting thread is not a failed one");

    board_pass(&h, 2).await;
    assert_eq!(h.fake.launched().len(), 1);
    assert!(h.app.store.link_get("launch:1").unwrap().is_none());

    h.fake.update("launch:1", json!({"status": "running", "worktreePath": "/fake/worktrees/launch:1"}));
    board_pass(&h, 3).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert_eq!(h.fake.launched().len(), 1);
    assert_eq!(h.fake.launched()[0]["workspaceStrategy"]["branch"], json!("feat/fix-7"));
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_failed_read_of_the_launched_fix_thread_shows_its_own_error() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").fail(Failure::down("T3 dropped the connection")));

    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("T3 dropped the connection"), "{msg}");
    assert!(!msg.contains("still preparing"), "{msg}");
    assert_eq!(pr_cards(&h).len(), 1);

    h.fake.clear_faults_on("t3_thread_read");
    board_pass(&h, 2).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert_eq!(h.fake.launched().len(), 1, "a retry never launches a duplicate");
    assert!(pr_cards(&h).is_empty());
}

fn pr_with_check(head: &str, merge_state: &str, mut check: Value) -> Value {
    let mut pr = authored_pr(head, merge_state, "feat/fix-7", board_user_author());
    check["isRequired"] = json!(true);
    pr["commits"] = json!({"nodes": [{"commit": {"oid": head, "statusCheckRollup": {"contexts": {
        "pageInfo": {"hasNextPage": false},
        "nodes": [check]
    }}}}]});
    pr
}

fn pr_with_failing_check(head: &str, merge_state: &str) -> Value {
    pr_with_check(head, merge_state, check_run("cargo-test", "FAILURE"))
}

async fn conflict_and_checks_cards(h: &H) -> (Card, Card) {
    bind_project(h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, pr_with_failing_check(HEAD, "DIRTY"));
    board_pass(h, 1).await;
    let cards = pr_cards(h);
    let of = |cause: LooseCause| cards.iter().find(|c| c.loose_pr.as_ref().unwrap().cause == cause).unwrap().clone();
    (of(LooseCause::Conflict), of(LooseCause::Checks))
}

fn error_cards(h: &H) -> Vec<Card> {
    h.app.wf.cards().unwrap().into_iter().filter(|c| c.kind == "error" && c.text.contains("acme/widgets#7")).collect()
}

fn sent_rebase_task(h: &H) -> bool {
    h.fake.sent().iter().any(|m| m["message"].as_str().unwrap_or("").contains("Rebase PR #7"))
}

fn sent_checks_task(h: &H, thread: &str) -> bool {
    h.fake
        .sent()
        .iter()
        .any(|m| m["threadId"] == thread && m["message"].as_str().unwrap_or("").contains("failing required checks"))
}

#[tokio::test(start_paused = true)]
async fn a_readiness_read_that_stalls_after_preparing_still_answers_within_the_wait() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    let stall = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(2).gate(&stall));

    let want = CardRef::default();
    let answer = h.app.wf.answer_at(&c.id, "Rebase & resolve", &want);
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), answer)
        .await
        .expect("the reply waits on a stalled read")
        .unwrap();
    assert_eq!(out["preparing"], true, "{out}");
    assert_eq!(stall.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_first_readiness_read_that_stalls_is_accepted_and_finished_in_the_background() {
    let h = H::new();
    let c = conflict_card(&h).await;
    let stall = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(1).gate(&stall));

    let want = CardRef::default();
    let answer = h.app.wf.answer_at(&c.id, "Rebase & resolve", &want);
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), answer)
        .await
        .expect("the reply waits on a stalled first read")
        .unwrap();
    assert_eq!(out["preparing"], true, "{out}");
    assert_eq!(stall.count(), 1);

    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert_eq!(h.fake.launched().len(), 1);
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn two_fix_clicks_on_one_preparing_pr_are_both_accepted_on_one_thread() {
    let h = H::new();
    let (conflict, checks) = conflict_and_checks_cards(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));

    let want = CardRef::default();
    let (a, b) = tokio::join!(
        h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &want),
        h.app.wf.answer_at(&checks.id, "Fix checks", &want),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a["preparing"], true, "{a}");
    assert_eq!(b["preparing"], true, "{b}");
    assert_eq!(b["threadId"], json!("launch:1"));
    assert_eq!(h.fake.launched().len(), 1);

    h.fake.update("launch:1", json!({"status": "running"}));
    board_pass(&h, 2).await;
    assert!(sent_checks_task(&h, "launch:1"), "{:?}", h.fake.sent());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_accepted_instruction_survives_a_fix_thread_whose_worktree_fails() {
    let h = H::new();
    let (conflict, checks) = conflict_and_checks_cards(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();

    h.fake.update("launch:1", json!({"status": "failed"}));
    board_pass(&h, 2).await;
    let stopped = error_cards(&h);
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert!(!stopped[0].text.contains("launch:1"), "{}", stopped[0].text);
    assert_eq!(pr_cards(&h).len(), 2, "both cards stay open after the failure");

    h.fake.set_launch_initial_status(None);
    let out = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["threadId"], json!("launch:2"));
    assert!(sent_checks_task(&h, "launch:2"), "{:?}", h.fake.sent());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_instruction_accepted_on_a_newer_head_survives_a_fix_thread_that_fails() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();

    h.github.set_pr(REPO, 7, pr_with_failing_check(REBASED, "DIRTY"));
    board_pass(&h, 2).await;
    let cards = pr_cards(&h);
    let of = |cause: LooseCause| {
        cards.iter().find(|c| c.loose_pr.as_ref().is_some_and(|l| l.cause == cause && l.head == REBASED)).cloned()
    };
    let checks = of(LooseCause::Checks).expect("a checks card on the new head");
    let out = h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();
    assert_eq!(out["preparing"], true, "{out}");
    assert_eq!(out["threadId"], json!("launch:1"));

    h.fake.update("launch:1", json!({"status": "failed"}));
    board_pass(&h, 3).await;
    assert_eq!(error_cards(&h).len(), 1);

    h.fake.set_launch_initial_status(None);
    let conflict = pr_cards(&h)
        .into_iter()
        .find(|c| c.loose_pr.as_ref().is_some_and(|l| l.cause == LooseCause::Conflict && l.head == REBASED))
        .expect("a conflict card on the new head");
    let out = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["threadId"], json!("launch:2"));
    assert!(sent_checks_task(&h, "launch:2"), "{:?}", h.fake.sent());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_retry_after_a_link_refusal_whose_read_fails_is_finished_in_the_background() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.fault(Rule::on("link_pull_request").fail(Failure::refused("cannot link PR")));
    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("cannot link PR"), "{err}");
    h.fake.clear_faults_on("link_pull_request");

    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").fail(Failure::down("T3 dropped the connection")));
    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("T3 dropped the connection"), "{err}");

    h.fake.clear_faults_on("t3_thread_read");
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some(), "tracked without waiting for a board pass");
    assert_eq!(h.fake.launched().len(), 1);
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_accepted_instruction_whose_cause_github_cannot_confirm_yet_still_reaches_the_new_thread() {
    let h = H::new();
    let (conflict, checks) = conflict_and_checks_cards(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    h.fake.update("launch:1", json!({"status": "failed"}));
    board_pass(&h, 2).await;
    assert_eq!(error_cards(&h).len(), 1);

    h.github.set_pr(REPO, 7, pr_with_failing_check(HEAD, "UNKNOWN"));
    h.fake.set_launch_initial_status(None);
    let out = h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();
    assert_eq!(out["threadId"], json!("launch:2"));
    assert!(
        h.fake
            .sent()
            .iter()
            .any(|m| m["threadId"] == "launch:2" && m["message"].as_str().unwrap_or("").contains("Rebase PR #7")),
        "{:?}",
        h.fake.sent()
    );
}

#[tokio::test(start_paused = true)]
async fn a_refused_launch_is_not_carried_into_the_next_fix_thread() {
    let h = H::new();
    let (conflict, checks) = conflict_and_checks_cards(&h).await;
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("launches are paused")));
    let err = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("launches are paused"), "{err}");

    h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();
    assert!(h.fake.launched().iter().all(|l| !l["message"].as_str().unwrap_or("").contains("Rebase PR #7")));
    assert!(!sent_rebase_task(&h), "{:?}", h.fake.sent());
}

#[tokio::test(start_paused = true)]
async fn a_worktree_ready_late_in_the_wait_is_linked_in_the_same_reply() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));

    let want = CardRef::default();
    let answer = h.app.wf.answer_at(&c.id, "Rebase & resolve", &want);
    tokio::pin!(answer);
    tokio::select! {
        result = &mut answer => panic!("answer returned before the worktree was ready: {result:?}"),
        _ = tokio::time::sleep(std::time::Duration::from_millis(5500)) => {}
    }
    h.fake.update("launch:1", json!({"status": "running"}));
    let out = answer.await.unwrap();
    assert_eq!(out["preparing"], Value::Null, "{out}");
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stalled_background_link_is_abandoned_and_retried() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();

    let stall = Gate::new();
    h.fake.fault(Rule::on("link_pull_request").call(1).gate(&stall));
    h.fake.update("launch:1", json!({"status": "running"}));
    tokio::time::sleep(std::time::Duration::from_secs(80)).await;
    assert_eq!(stall.count(), 1);
    assert_eq!(h.fake.linked_prs(), vec![json!({"threadId": "launch:1", "url": URL})]);
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_accepted_checks_instruction_survives_a_rerun_of_its_check() {
    let h = H::new();
    let (conflict, checks) = conflict_and_checks_cards(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();
    h.fake.update("launch:1", json!({"status": "failed"}));
    board_pass(&h, 2).await;
    assert_eq!(error_cards(&h).len(), 1);

    let rerun = json!({"__typename": "CheckRun", "name": "cargo-test", "status": "IN_PROGRESS"});
    h.github.set_pr(REPO, 7, pr_with_check(HEAD, "DIRTY", rerun));
    h.fake.set_launch_initial_status(None);
    let out = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["threadId"], json!("launch:2"));
    assert!(sent_checks_task(&h, "launch:2"), "{:?}", h.fake.sent());
}

#[tokio::test(start_paused = true)]
async fn a_slow_read_that_started_before_the_last_probe_gets_one_more_read() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    let slow = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(7).gate_after_effect(&slow));

    let want = CardRef::default();
    let answer = h.app.wf.answer_at(&c.id, "Rebase & resolve", &want);
    tokio::pin!(answer);
    tokio::select! {
        result = &mut answer => panic!("answer returned before the seventh read: {result:?}"),
        _ = slow.arrived() => {}
    }
    tokio::select! {
        result = &mut answer => panic!("answer returned during the slow read: {result:?}"),
        _ = tokio::time::sleep(std::time::Duration::from_millis(550)) => {}
    }
    h.fake.update("launch:1", json!({"status": "running"}));
    slow.release();
    let out = answer.await.unwrap();
    assert_eq!(out["preparing"], Value::Null, "{out}");
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
}

#[tokio::test(start_paused = true)]
async fn a_background_read_slower_than_the_click_wait_still_links_the_thread() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["preparing"], true, "{out}");

    for n in 1..=20 {
        let slow = Gate::new();
        h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(n).gate_after_effect(&slow));
        tokio::spawn(async move {
            slow.arrived().await;
            tokio::time::sleep(std::time::Duration::from_secs(7)).await;
            slow.release();
        });
    }
    h.fake.update("launch:1", json!({"status": "running"}));
    tokio::time::sleep(std::time::Duration::from_secs(80)).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_worktree_ready_late_in_the_follow_up_is_still_linked_by_it() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["preparing"], true, "{out}");

    tokio::time::sleep(std::time::Duration::from_secs(64)).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_none());
    h.fake.update("launch:1", json!({"status": "running"}));
    tokio::time::sleep(std::time::Duration::from_secs(26)).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert!(pr_cards(&h).is_empty());
}

const PENDING_FIX: &str = "loose_fix:acme/widgets#7";

async fn queued_checks(h: &H) -> Card {
    let (conflict, checks) = conflict_and_checks_cards(h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();
    h.fake.update("launch:1", json!({"status": "running"}));
    conflict
}

fn pending_fix(h: &H) -> Value {
    serde_json::from_str(&h.app.store.meta_get(PENDING_FIX).unwrap().unwrap()).unwrap()
}

#[tokio::test(start_paused = true)]
async fn queued_checks_survive_a_late_ack_then_a_failed_thread() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    let slow = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").call(1).gate_after_effect(&slow));
    tokio::time::timeout(std::time::Duration::from_secs(10), slow.arrived()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    slow.release();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(pending_fix(&h)["pendingExtraSends"][0]["delivered"], true);
    assert!(sent_checks_task(&h, "launch:1"));
    h.fake.update("launch:1", json!({"status": "failed"}));
    board_pass(&h, 2).await;

    h.fake.set_launch_initial_status(None);
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert!(sent_checks_task(&h, "launch:2"), "{:?}", h.fake.sent());
}

#[tokio::test(start_paused = true)]
async fn queued_checks_are_rechecked_when_the_send_task_runs() {
    for removed in [false, true] {
        let h = H::new();
        queued_checks(&h).await;
        let link = Gate::new();
        h.fake.fault(Rule::on("link_pull_request").call(1).gate_after_effect(&link));
        let pass = board_pass(&h, 2);
        tokio::pin!(pass);
        tokio::select! {
            _ = &mut pass => panic!("expected the link to wait"),
            _ = link.arrived() => {}
        }
        link.release();
        tokio::select! {
            biased;
            _ = &mut pass => panic!("expected the spawned send to wait"),
            _ = std::future::ready(()) => {}
        }
        let mut rec = pending_fix(&h);
        if removed {
            rec["pendingExtraSends"] = json!([]);
        } else {
            rec["pendingExtraSends"][0]["delivered"] = json!(true);
        }
        h.app.store.meta_set(PENDING_FIX, &rec.to_string()).unwrap();
        pass.await;
        assert!(!sent_checks_task(&h, "launch:1"), "{:?}", h.fake.sent());
        assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn queued_checks_retry_only_the_delivery_write() {
    let h = H::new();
    queued_checks(&h).await;
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_delivery BEFORE UPDATE ON meta
         WHEN NEW.key = 'loose_fix:acme/widgets#7' AND
           (json_extract(NEW.value, '$.pendingExtraSends[0].delivered') = 1
            OR json_extract(NEW.value, '$.pendingExtraSends[0]') IS NULL)
         BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
    )
    .unwrap();
    h.fake.fault(
        Rule::on("t3_thread_send").nth(inspan::fake::Nth::From(2)).fail(Failure::down("unexpected second send")),
    );
    board_pass(&h, 2).await;
    h.peer().wf.board_tick().await.unwrap();
    board_pass(&h, 3).await;
    assert!(sent_checks_task(&h, "launch:1"));
    assert!(h.app.store.link_get("launch:1").unwrap().is_none());
    db.execute_batch("DROP TRIGGER no_delivery").unwrap();
    board_pass(&h, 4).await;
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_send").count(), 1);
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
}

#[tokio::test(start_paused = true)]
async fn queued_checks_pause_and_report_a_late_refusal_once() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    let slow = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").call(1).gate(&slow));
    h.fake.fault(Rule::on("t3_thread_send").call(1).fail(Failure::refused(
        r#"t3_thread_send: {"code":"orchestration_error","message":"Unable to send to thread launch:1: cannot queue checks"}"#,
    )));
    tokio::time::timeout(std::time::Duration::from_secs(10), slow.arrived()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    slow.release();
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    board_pass(&h, 2).await;
    let stopped = error_cards(&h);
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert!(stopped[0].text.contains("cannot queue checks"));
    assert_eq!(pending_fix(&h)["backgroundPaused"], true);
    assert_eq!(pending_fix(&h)["slotHeld"], false);
    assert!(!sent_checks_task(&h, "launch:1"));
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert!(sent_checks_task(&h, "launch:1"));
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
}

#[tokio::test(start_paused = true)]
async fn queued_checks_refused_after_replacement_leave_the_new_launch_alone() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    let slow = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").call(1).gate(&slow));
    h.fake.fault(Rule::on("t3_thread_send").call(1).fail(Failure::refused("old thread refused")));
    tokio::time::timeout(std::time::Duration::from_secs(10), slow.arrived()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    h.fake.update("launch:1", json!({"status": "failed"}));
    board_pass(&h, 2).await;
    let retry = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(retry["threadId"], "launch:2");
    slow.release();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(pending_fix(&h)["backgroundPaused"], false);
    assert!(error_cards(&h).iter().all(|c| !c.text.contains("old thread refused")));
    h.fake.update("launch:2", json!({"status": "running"}));
    board_pass(&h, 3).await;
    assert!(sent_checks_task(&h, "launch:2"));
}

fn block_error_cards(h: &H) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_card BEFORE INSERT ON waiting WHEN json_extract(NEW.data, '$.kind') = 'error'
         BEGIN SELECT RAISE(ABORT, 'board full'); END;",
    )
    .unwrap();
    db
}

#[tokio::test(start_paused = true)]
async fn queued_checks_refusal_survives_a_retry_that_cannot_read_the_thread() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    let db = block_error_cards(&h);
    h.fake.fault(Rule::on("t3_thread_send").call(1).fail(Failure::refused("cannot queue checks")));
    board_pass(&h, 2).await;
    assert!(error_cards(&h).is_empty());
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").fail(Failure::down("lost connection")));
    let err = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("lost connection"), "{err}");
    h.fake.clear_faults_on("t3_thread_read");
    board_pass(&h, 3).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    db.execute_batch("DROP TRIGGER no_card").unwrap();
    h.peer().wf.board_tick().await.unwrap();
    board_pass(&h, 4).await;
    let stopped = error_cards(&h);
    assert_eq!(stopped.len(), 1);
    assert!(stopped[0].text.contains("cannot queue checks"));
}

#[tokio::test(start_paused = true)]
async fn queued_checks_retry_an_uncertain_result_with_the_same_request_id() {
    for error in [
        r#"t3_thread_send: {"_tag":"OrchestratorMcpFailure","code":"orchestration_error","message":"Unable to load thread launch:1 in project widgets."}"#,
        "t3_thread_send: orchestration_error: Message m1 was accepted on thread launch:1 without a durable run projection.",
    ] {
        let h = H::new();
        queued_checks(&h).await;
        h.fake.fault(Rule::on("t3_thread_send").call(1).fail_after_effect(Failure::refused(error)));
        board_pass(&h, 2).await;
        assert_eq!(pending_fix(&h)["backgroundPaused"], false);
        assert!(error_cards(&h).is_empty());
        board_pass(&h, 3).await;
        let sent = h.fake.sent();
        assert_eq!(sent.len(), 2);
        assert!(sent[0]["clientRequestId"].is_string());
        assert_eq!(sent[0]["clientRequestId"], sent[1]["clientRequestId"]);
        assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn queued_checks_do_not_replay_an_uncertain_send_in_a_new_session() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    h.fake.fault(Rule::on("t3_thread_send").call(1).fail_after_effect(Failure::refused(
        "t3_thread_send: orchestration_error: Unable to load thread launch:1 in project widgets.",
    )));
    board_pass(&h, 2).await;
    assert!(sent_checks_task(&h, "launch:1"));
    h.fake.renew_session();
    h.peer().wf.board_tick().await.unwrap();
    board_pass(&h, 3).await;
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(pending_fix(&h)["backgroundPaused"], true);
    assert_eq!(pending_fix(&h)["slotHeld"], false);
    let stopped = error_cards(&h);
    assert_eq!(stopped.len(), 1);
    assert!(stopped[0].text.contains("T3 session changed"));
    let verify = &stopped[0];
    assert_eq!(verify.options, ["Already received", "Send again"]);
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").fail(Failure::down("lost connection")));
    assert!(h.app.wf.answer(&conflict.id, "Rebase & resolve").await.is_err());
    h.fake.clear_faults_on("t3_thread_read");
    board_pass(&h, 4).await;
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(error_cards(&h).len(), 1);
    assert!(h.app.wf.answer(&conflict.id, "Rebase & resolve").await.is_err());
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(error_cards(&h).len(), 1);
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_answer BEFORE UPDATE ON meta WHEN NEW.key = 'loose_fix:acme/widgets#7'
         BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
    )
    .unwrap();
    assert!(h.app.wf.answer(&verify.id, "Send again").await.is_err());
    assert_eq!(error_cards(&h).len(), 1);
    assert_eq!(pending_fix(&h)["backgroundPaused"], true);
    db.execute_batch("DROP TRIGGER no_answer").unwrap();
    h.peer().wf.answer(&verify.id, "Already received").await.unwrap();
    board_pass(&h, 5).await;
    assert_eq!(h.fake.sent().len(), 1);
    assert!(error_cards(&h).is_empty());
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
}

#[tokio::test(start_paused = true)]
async fn queued_checks_from_before_the_upgrade_require_a_delivery_decision() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    let mut old = pending_fix(&h);
    old["pendingExtraSends"][0]
        .as_object_mut()
        .unwrap()
        .retain(|k, _| matches!(k.as_str(), "cause" | "head" | "prompt" | "clientRequestId"));
    h.app.store.meta_set(PENDING_FIX, &old.to_string()).unwrap();
    h.fake.renew_session();
    board_pass(&h, 2).await;
    assert!(h.fake.sent().is_empty());
    let verify = error_cards(&h).pop().unwrap();
    assert!(verify.text.contains("Fix checks"));
    h.app.wf.dismiss(&verify.id).await.unwrap();
    assert!(h.app.wf.answer(&conflict.id, "Rebase & resolve").await.is_err());
    assert!(h.fake.sent().is_empty());
    let verify = error_cards(&h).pop().unwrap();
    assert!(h.app.wf.answer(&verify.id, "Fix checks").await.is_err());
    h.app.wf.answer(&verify.id, "Send again").await.unwrap();
    board_pass(&h, 3).await;
    assert_eq!(h.fake.sent().len(), 1);
    assert!(sent_checks_task(&h, "launch:1"));
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
}

#[tokio::test(start_paused = true)]
async fn queued_checks_retire_the_delivery_question_when_the_thread_stops() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    h.fake.fault(Rule::on("t3_thread_send").call(1).fail_after_effect(Failure::down("lost reply")));
    board_pass(&h, 2).await;
    h.fake.renew_session();
    board_pass(&h, 3).await;
    let verify = error_cards(&h).pop().unwrap();
    h.fake.update("launch:1", json!({"status": "failed"}));
    h.fake.set_launch_initial_status(None);
    h.app.wf.answer(&conflict.id, "Rebase & resolve").await.unwrap();
    assert!(sent_checks_task(&h, "launch:2"));
    assert!(h.app.wf.cards().unwrap().iter().all(|c| c.seq != verify.seq));
    assert!(h.app.wf.answer(&verify.id, "Send again").await.is_err());
}

#[tokio::test(start_paused = true)]
async fn queued_checks_manual_replacement_waits_for_the_stop_notice() {
    let h = H::new();
    let conflict = queued_checks(&h).await;
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_notice BEFORE INSERT ON meta WHEN NEW.key GLOB 'loose_fix_error:*'
         BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
    )
    .unwrap();
    let slow = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").call(1).gate_after_effect(&slow));
    let stop = async {
        tokio::time::timeout(std::time::Duration::from_secs(2), slow.arrived()).await.unwrap();
        h.fake.update("launch:1", json!({"status": "failed"}));
        slow.release();
    };
    tokio::join!(board_pass(&h, 2), stop);
    assert_eq!(pending_fix(&h)["pendingExtraSends"][0]["delivered"], true);
    h.fake.set_launch_initial_status(None);
    let retry = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await;
    assert!(retry.is_err(), "{retry:?}");
    assert_eq!(h.fake.launched().len(), 1);
    db.execute_batch("DROP TRIGGER no_notice").unwrap();
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert!(sent_checks_task(&h, "launch:2"));
    assert_eq!(error_cards(&h).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn queued_checks_survive_a_thread_stopping_before_the_send_returns() {
    for foreground in [false, true] {
        let h = H::new();
        let conflict = queued_checks(&h).await;
        let slow = Gate::new();
        h.fake.fault(Rule::on("t3_thread_send").call(1).gate_after_effect(&slow));
        let db = block_error_cards(&h);
        let attempt = async {
            if foreground {
                h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
            } else {
                board_pass(&h, 2).await;
            }
        };
        let stop = async {
            tokio::time::timeout(std::time::Duration::from_secs(2), slow.arrived()).await.unwrap();
            h.fake.update("launch:1", json!({"status": "failed"}));
            slow.release();
        };
        tokio::join!(attempt, stop);
        assert!(h.app.store.link_get("launch:1").unwrap().is_none());
        assert!(error_cards(&h).is_empty());
        h.fake.set_launch_initial_status(None);
        h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert!(sent_checks_task(&h, "launch:2"));
        db.execute_batch("DROP TRIGGER no_card").unwrap();
        h.peer().wf.board_tick().await.unwrap();
        board_pass(&h, 3).await;
        let stopped = error_cards(&h);
        assert_eq!(stopped.len(), 1);
        assert!(stopped[0].text.contains("stopped during delivery"));
    }
}

#[tokio::test(start_paused = true)]
async fn queued_checks_added_during_the_final_read_are_drained_before_tracking() {
    let h = H::new();
    queued_checks(&h).await;
    let peer = h.peer();
    let read = Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(2).gate_after_effect(&read));
    let enqueue = async {
        tokio::time::timeout(std::time::Duration::from_secs(2), read.arrived()).await.unwrap();
        let mut rec = pending_fix(&h);
        assert_eq!(rec["pendingExtraSends"][0]["delivered"], true);
        rec["pendingExtraSends"].as_array_mut().unwrap().push(json!({
            "cause": "threads", "head": HEAD, "prompt": "Resolve review threads", "clientRequestId": "new-cause", "attempt": "fresh"
        }));
        peer.store.meta_set(PENDING_FIX, &rec.to_string()).unwrap();
        read.release();
    };
    tokio::join!(board_pass(&h, 2), enqueue);
    assert!(h.app.store.link_get("launch:1").unwrap().is_none());
    assert_eq!(pending_fix(&h)["pendingExtraSends"][1]["clientRequestId"], "new-cause");
    assert_eq!(pending_fix(&h)["slotHeld"], true);
    board_pass(&h, 3).await;
    assert_eq!(h.fake.sent().iter().filter(|m| m["clientRequestId"] == "new-cause").count(), 1);
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
}

#[tokio::test(start_paused = true)]
async fn queued_checks_refusal_retries_pause_and_card_writes_without_resending() {
    let h = H::new();
    queued_checks(&h).await;
    let peer = h.peer();
    let db = block_error_cards(&h);
    db.execute_batch(
        "CREATE TRIGGER no_pause BEFORE UPDATE ON meta
         WHEN NEW.key = 'loose_fix:acme/widgets#7' AND json_extract(NEW.value, '$.backgroundPaused') = 1
         BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
    )
    .unwrap();
    h.fake.fault(Rule::on("t3_thread_send").call(1).fail(Failure::refused("cannot queue checks")));
    board_pass(&h, 2).await;
    peer.wf.board_tick().await.unwrap();
    assert_eq!(pending_fix(&h)["backgroundPaused"], false);
    db.execute_batch("DROP TRIGGER no_pause").unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(pending_fix(&h)["backgroundPaused"], true);
    assert_eq!(pending_fix(&h)["slotHeld"], false);
    assert!(error_cards(&h).is_empty());
    db.execute_batch("DROP TRIGGER no_card").unwrap();
    peer.wf.board_tick().await.unwrap();
    board_pass(&h, 3).await;
    let stopped = error_cards(&h);
    assert_eq!(stopped.len(), 1);
    assert!(stopped[0].text.contains("cannot queue checks"));
    assert_eq!(h.fake.calls().iter().filter(|c| *c == "t3_thread_send").count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_queued_instruction_whose_send_is_slow_to_answer_is_sent_once() {
    let h = H::new();
    let (conflict, checks) = conflict_and_checks_cards(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap();

    let slow = Gate::new();
    h.fake.fault(Rule::on("t3_thread_send").call(1).gate_after_effect(&slow));
    h.fake.update("launch:1", json!({"status": "running"}));
    tokio::time::sleep(std::time::Duration::from_secs(45)).await;
    assert_eq!(slow.count(), 1);
    slow.release();
    tokio::time::sleep(std::time::Duration::from_secs(45)).await;

    let checks_sends = h
        .fake
        .sent()
        .iter()
        .filter(|m| m["message"].as_str().unwrap_or("").contains("failing required checks"))
        .count();
    assert_eq!(checks_sends, 1, "{:?}", h.fake.sent());
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_link_refusal_after_an_accepted_click_shows_on_the_board() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.set_launch_initial_status(Some("preparing"));
    h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();

    h.fake.fault(Rule::on("link_pull_request").fail(Failure::refused("cannot link PR")));
    h.fake.update("launch:1", json!({"status": "running"}));
    tokio::time::sleep(std::time::Duration::from_secs(90)).await;
    let stopped = error_cards(&h);
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert!(stopped[0].text.contains("cannot link PR"), "{}", stopped[0].text);
    assert_eq!(pr_cards(&h).len(), 1);

    h.fake.clear_faults_on("link_pull_request");
    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["threadId"], json!("launch:1"));
    assert_eq!(h.fake.launched().len(), 1);
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_failed_read_of_a_recovered_fix_thread_is_retried_before_the_next_board_pass() {
    let h = H::new();
    let c = conflict_card(&h).await;
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("the reply was lost"), "{err}");
    assert_eq!(h.fake.launched().len(), 1);

    h.fake.fault(Rule::on("t3_thread_read").target("launch:1").fail(Failure::down("T3 dropped the connection")));
    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("T3 dropped the connection"), "{err}");

    h.fake.clear_faults_on("t3_thread_read");
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    assert!(h.app.store.link_get("launch:1").unwrap().is_some(), "tracked without waiting for a board pass");
    assert_eq!(h.fake.launched().len(), 1);
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test]
async fn loose_pr_action_routes_to_existing_open_ticket_without_spawning_duplicate() {
    let h = H::new();
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    // Standalone loose PR whose closingIssuesReferences matches an open board ticket.
    let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
    pr["title"] = json!("Fix 41");
    pr["closingIssuesReferences"] = json!({"nodes": [{"number": 41, "repository": {"nameWithOwner": REPO}}]});
    h.github.set_pr(REPO, 7, pr);

    // First pass discovers standalone loose PR and raises an unticketed loose card.
    board_pass(&h, 1).await;
    let cards = pr_cards(&h);
    assert_eq!(cards.len(), 1);
    let c = &cards[0];
    assert_eq!(c.ticket, None);

    // An open board ticket for issue #41 joins before the user clicks the fix button.
    let ticket = json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"});
    h.wf(TICKET, "join", ticket).await;

    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["routed"], true);
    assert_eq!(out["ticket"], json!(TICKET));
    assert!(h.fake.launched().is_empty(), "must not launch duplicate thread when open ticket exists");
    assert!(h.fake.sent().iter().any(|m| m["threadId"] == TICKET && m["message"].as_str().unwrap_or("").contains(URL)));
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test]
async fn a_loose_pr_follows_its_filing_when_it_learns_the_node_after_reporting() {
    for legacy in [false, true] {
        let h = H::new();
        let card = reported_pr_with_conflict(&h, legacy).await;

        let mut issue = inspan::fake::github_issue(41, "Fix the grader", &[], T0);
        issue["id"] = json!("I_original");
        h.github.set_issue(REPO, issue);
        let retry = h.wf(SOLO, "issue", json!({"url":ISSUE})).await;
        assert_eq!(retry["issue"]["id"], "n1");
        let mut report = h.app.store.new_issue_get(1).unwrap().unwrap();
        report.github.repo = Some("acme/new".into());
        report.github.number = Some(72);
        h.app.store.new_issue_update(1, &report).unwrap();
        for (thread, slug, node) in [(WORKER, "acme/widgets#41", "I_other"), (TICKET, "acme/new#72", "I_original")] {
            h.wf(thread, "join", json!({"parent": BOARD, "label": slug, "role":"ticket", "issue":slug})).await;
            let mut ticket = h.app.store.link_get(thread).unwrap().unwrap();
            ticket.identity.issue_node = Some(node.into());
            h.app.store.link_save(&ticket).unwrap();
        }
        assert_eq!(h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap().issue_seq, (!legacy).then_some(1));
        let view = &h.app.wf.snapshot().unwrap()["loosePrs"][0];
        assert_eq!(view["issueRef"], "acme/new#72");
        assert_eq!(view["ticketThread"], TICKET);
        assert!(h.app.store.new_issue_launch_seq(1).unwrap());
        let out = h.app.wf.answer_at(&card.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["ticket"], TICKET, "{out}");
        assert!(!h.fake.sent().iter().any(|m| m["threadId"] == WORKER));
    }
}

async fn reported_pr_with_conflict(h: &H, legacy: bool) -> Card {
    bind_project(h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(h, SOLO).await;
    h.wf(SOLO, "pr", json!({"event":"opened", "repo":REPO, "pr":7, "head":HEAD})).await;
    let mut row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!(row.issue_seq, Some(1));
    assert!(row.issue_node.is_none());
    if legacy {
        row.issue_seq = None;
        h.app.store.loose_pr_admit(&row, true, 10, 200).unwrap();
    }
    h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
    board_pass(h, 1).await;
    pr_cards(h).remove(0)
}

#[tokio::test]
async fn a_retained_pr_follows_a_transfer_from_a_launch_without_a_filing_number() {
    let h = H::new();
    let card = reported_pr_with_conflict(&h, true).await;
    let mut report = h.app.store.new_issue_get(1).unwrap().unwrap();
    report.github.node_id = Some("I_original".into());
    h.app.store.new_issue_update(1, &report).unwrap();
    assert!(h.app.store.new_issue_launch_seq(1).unwrap());
    let db = rusqlite::Connection::open(h.dir.path().join(inspan::platform::STORE_FILE)).unwrap();
    assert_eq!(db.execute("UPDATE launched_reports SET seq = NULL", []).unwrap(), 1);
    h.wf(SOLO, "pr", json!({"event":"updated", "repo":REPO, "pr":7, "head":HEAD})).await;
    let row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    assert_eq!(row.issue_node.as_deref(), Some("I_original"));
    assert_eq!(row.issue_seq, None);
    let mut moved = inspan::fake::github_issue(72, "Moved", &[], T0);
    moved["id"] = json!("I_original");
    h.github.set_issue("acme/new", moved);
    h.github.set_issue(REPO, inspan::fake::github_issue(41, "Replacement", &[], &at(1)));
    for (thread, slug) in [(WORKER, "acme/widgets#41"), (TICKET, "acme/new#72")] {
        h.wf(thread, "join", json!({"parent":BOARD, "label":slug, "role":"ticket", "issue":slug})).await;
        assert!(h.app.store.link_get(thread).unwrap().unwrap().identity.issue_node.is_none());
    }
    h.github.fault(Rule::on("reportStates").call(1).fail(Failure::down("offline")));
    let err = h.app.wf.answer_at(&card.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("GitHub"), "{err}");
    assert!(!h.fake.sent().iter().any(|m| m["threadId"] == WORKER));
    assert!(h.fake.launched().is_empty());
    let out = h.app.wf.answer_at(&card.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["ticket"], TICKET, "{out}");
    assert!(!h.fake.sent().iter().any(|m| m["threadId"] == WORKER));
    h.clock.set(&at(370));
    h.app.wf.reconcile().await.unwrap();
    let view = &h.app.wf.snapshot().unwrap()["loosePrs"][0];
    assert_eq!(view["issueRef"], "acme/new#72");
    assert_eq!(view["ticketThread"], TICKET);
}

#[tokio::test]
async fn a_legacy_pr_can_route_through_two_filings_of_the_same_node() {
    let h = H::new();
    let card = reported_pr_with_conflict(&h, true).await;
    let mut row = h.app.store.loose_pr_get(REPO, 7).unwrap().unwrap();
    row.issue_node = Some("I_original".into());
    h.app.store.loose_pr_admit(&row, true, 10, 200).unwrap();
    let mut report = h.app.store.new_issue_get(1).unwrap().unwrap();
    report.github.node_id = row.issue_node.clone();
    report.github.repo = Some("acme/new".into());
    report.github.number = Some(72);
    h.app.store.new_issue_update(1, &report).unwrap();
    report.repo = "acme/alias".into();
    report.url = "https://github.com/acme/alias/issues/41".into();
    report.github.node_id = None;
    assert_eq!(h.app.store.new_issue_add("acme/alias#41", &report).unwrap(), Some(2));
    report.github.node_id = row.issue_node.clone();
    h.app.store.new_issue_update(2, &report).unwrap();
    h.wf(TICKET, "join", json!({"parent":BOARD,"label":"new#72","role":"ticket","issue":"acme/new#72"})).await;
    let mut ticket = h.app.store.link_get(TICKET).unwrap().unwrap();
    ticket.identity.issue_node = row.issue_node.clone();
    h.app.store.link_save(&ticket).unwrap();
    let view = &h.app.wf.snapshot().unwrap()["loosePrs"][0];
    assert_eq!(view["issueRef"], "acme/new#72");
    assert_eq!(view["ticketThread"], TICKET);
    let out = h.app.wf.answer_at(&card.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["ticket"], TICKET, "{out}");
}

#[tokio::test]
async fn ambiguous_legacy_filings_block_a_fix_instead_of_launching_another_worktree() {
    let h = H::new();
    let card = reported_pr_with_conflict(&h, true).await;
    let mut other = h.app.store.new_issue_get(1).unwrap().unwrap();
    other.github.node_id = Some("I_new".into());
    assert_eq!(h.app.store.new_issue_add("acme/widgets#41", &other).unwrap(), Some(2));
    h.wf(TICKET, "join", json!({"parent": BOARD, "label":"widgets#41", "role":"ticket", "issue":ISSUE})).await;
    let view = &h.app.wf.snapshot().unwrap()["loosePrs"][0];
    assert!(view["issueRef"].is_null());
    assert!(view["ticketThread"].is_null());
    let err = h.app.wf.answer_at(&card.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("multiple issue reports"), "{err}");
    assert!(!h.fake.sent().iter().any(|m| m["threadId"] == TICKET));
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn loose_pr_action_follows_a_closing_node_past_a_ticket_with_the_same_slug() {
    let h = H::new();
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
    pr["closingIssuesReferences"] =
        json!({"nodes": [{"id":"I_moved", "number": 41, "repository": {"nameWithOwner": REPO}}]});
    h.github.set_pr(REPO, 7, pr);
    board_pass(&h, 1).await;
    let card = pr_cards(&h).remove(0);

    for (thread, issue, node) in [(TICKET, "acme/old#9", "I_moved"), (WORKER, "acme/widgets#41", "I_other")] {
        h.wf(thread, "join", json!({"parent": BOARD, "label": issue, "role":"ticket", "issue":issue})).await;
        let mut ticket = h.app.store.link_get(thread).unwrap().unwrap();
        ticket.identity.issue_node = Some(node.into());
        h.app.store.link_save(&ticket).unwrap();
    }
    h.wf("mcp:unknown", "join", json!({"parent":BOARD, "label":"manual", "role":"ticket", "issue":"acme/widgets#41"}))
        .await;
    let out = h.app.wf.answer_at(&card.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["ticket"], TICKET, "{out}");
    assert!(h.fake.sent().iter().any(|m| m["threadId"] == TICKET));
    assert!(!h.fake.sent().iter().any(|m| m["threadId"] == WORKER));
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn loose_pr_action_avoids_worktree_branch_collisions() {
    let h = H::new();
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));

    // Another active T3 thread in the same project already uses a ref-prefix colliding branch (`feat`),
    // and a local git branch already uses fix/pr-7-conflict.
    let mut existing = thread_json("t-other", "idle", T0);
    existing["projectId"] = json!("proj-widgets");
    existing["branch"] = json!("feat");
    h.fake.put(existing);
    h.remotes.set_worktree_branches("/repos/widgets", vec!["fix/pr-7-conflict".into()]);

    board_pass(&h, 1).await;
    let c = pr_cards(&h).pop().unwrap();

    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["launched"], true);
    assert_eq!(out["branch"], json!("fix/pr-7-conflict-2"));

    let launched = h.fake.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(
        launched[0]["workspaceStrategy"],
        json!({
            "type": "worktree",
            "branch": "fix/pr-7-conflict-2",
            "baseRef": "origin/feat/fix-7",
            "startFromOrigin": true,
        })
    );
    let msg = launched[0]["message"].as_str().unwrap();
    assert!(msg.contains("HEAD:refs/heads/feat/fix-7"), "prompt must give push refspec: {msg}");
}

#[tokio::test]
async fn loose_pr_action_retries_once_on_post_scan_branch_collision_and_verifies_push_url() {
    // 1. Mismatched origin push URL is rejected at eligibility and dispatch.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        h.remotes.set_push("/repos/widgets", "https://github.com/other/wrong-repo.git");
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));

        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(
            c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("push URL"),
            "{:?}",
            c.loose_pr
        );
        assert!(h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.is_err());
        assert!(h.fake.launched().is_empty());
    }

    // 2. Post-scan branch collision error from T3 triggers one retry with a fallback branch.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        h.fake.fault(
            inspan::fake::Rule::on("t3_thread_launch")
                .call(1)
                .fail(inspan::fake::Failure::refused("branch 'feat/fix-7' already exists")),
        );
        let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["launched"], true);
        assert_eq!(out["branch"], json!("fix/pr-7-conflict"));
        assert_eq!(h.fake.launched().len(), 1);
    }

    // 3. Dropped response after T3 committed launch recovers via launch_status without launching a duplicate.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        h.fake.fault(
            inspan::fake::Rule::on("t3_thread_launch")
                .call(1)
                .fail_after_effect(inspan::fake::Failure::down("transport dropped")),
        );
        assert!(h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.is_err());
        assert_eq!(h.fake.launched().len(), 1, "T3 committed launch before response dropped");
        assert_eq!(pr_cards(&h).len(), 1, "card stays open");

        let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["launched"], true);
        assert_eq!(out["threadId"], json!("launch:1"));
        assert_eq!(h.fake.launched().len(), 1, "retry must recover launch:1 via launch_status without a duplicate");
        assert_eq!(h.fake.linked_prs().len(), 1);
        assert!(pr_cards(&h).is_empty());
    }
}

#[tokio::test]
async fn loose_pr_action_handles_ambiguous_closing_refs_and_pre_upgrade_cards() {
    // 1. Ambiguous closing issues (PR closes both #41 and #42, both tickets open) refuses routing.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
        pr["title"] = json!("Fix 41 and 42");
        pr["closingIssuesReferences"] = json!({"nodes": [
            {"number": 41, "repository": {"nameWithOwner": REPO}},
            {"number": 42, "repository": {"nameWithOwner": REPO}},
        ]});
        h.github.set_pr(REPO, 7, pr);
        h.wf(
            TICKET,
            "join",
            json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"}),
        )
        .await;
        let t2 = "mcp:ticket-42";
        h.fake.put(thread_json(t2, "idle", T0));
        h.wf(t2, "join", json!({"parent": BOARD, "label": "widgets#42", "role": "ticket", "issue": "acme/widgets#42"}))
            .await;

        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(
            c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("Multiple open tickets"),
            "{:?}",
            c.loose_pr
        );
        assert!(h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.is_err());
        assert!(h.fake.launched().is_empty());
    }

    // 2. Pre-upgrade loose card with old wf.merge boilerplate is upgraded cleanly on reconcile.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        let old_body = format!(
            "**ACTION NEEDED:** {REPO}#7 conflicts with its base branch at 1111111: no ticket tracks it to take a reply, so act on it on GitHub or with wf.merge and then dismiss this card, here: {URL}"
        );
        // Simulate a pre-upgrade row in SQLite: old text, old message body, empty options, no loosePr.
        h.app
            .store
            .waiting_update_loose_pr(
                BOARD,
                c.seq,
                &Value::Null,
                &[],
                None,
                Some(&old_body),
                c.handle.as_deref(),
                Some(&old_body),
            )
            .unwrap();
        let before = pr_cards(&h).pop().unwrap();
        assert!(before.text.contains("wf.merge"));

        board_pass(&h, 10).await;
        let after = pr_cards(&h).pop().unwrap();
        assert_eq!(after.id, c.id);
        assert!(!after.text.contains("no ticket tracks it"), "{}", after.text);
        assert!(!after.text.contains("wf.merge"), "{}", after.text);
        assert_eq!(after.options, vec!["Rebase & resolve"]);
        let msg_body = h.app.store.msg_get(after.handle.as_deref().unwrap()).unwrap().unwrap().body;
        assert!(!msg_body.contains("wf.merge"), "{msg_body}");
    }
}

#[tokio::test(start_paused = true)]
async fn loose_pr_action_respects_preparing_status_cross_cause_recovery_and_ticket_cap() {
    // 1. Preparing status keeps card open until T3 finishes preparing; cross-cause recovery sends new task.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
        let mut failed_check = check_run("cargo-test", "FAILURE");
        failed_check["isRequired"] = json!(true);
        pr["commits"] = json!({"nodes": [{"commit": {"oid": HEAD, "statusCheckRollup": {"contexts": {
            "pageInfo": {"hasNextPage": false},
            "nodes": [failed_check]
        }}}}]});
        h.github.set_pr(REPO, 7, pr);
        board_pass(&h, 1).await;
        let cards = pr_cards(&h);
        assert_eq!(cards.len(), 2);
        let conflict_card = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().cause == LooseCause::Conflict).unwrap();
        let checks_card = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().cause == LooseCause::Checks).unwrap();

        h.fake.set_launch_initial_status(Some("preparing"));
        let out = h.app.wf.answer_at(&conflict_card.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["preparing"], true, "{out}");
        assert_eq!(pr_cards(&h).len(), 2, "cards stay open while worktree is preparing");
        assert!(h.app.store.link_get("launch:1").unwrap().is_none());

        // User clicks Fix checks while launch:1 still prepares -> reuses launch:1 and queues the Fix checks task.
        let out = h.app.wf.answer_at(&checks_card.id, "Fix checks", &CardRef::default()).await.unwrap();
        assert_eq!(out["preparing"], true, "{out}");
        assert_eq!(out["threadId"], json!("launch:1"));
        assert_eq!(h.fake.launched().len(), 1, "must not launch a second thread");

        // Worktree finishes preparing -> the board links launch:1 AND sends the Fix checks task.
        h.fake.update("launch:1", json!({"status": "running"}));
        board_pass(&h, 2).await;
        assert!(h.app.store.link_get("launch:1").unwrap().is_some());
        assert_eq!(h.fake.launched().len(), 1, "must not launch a second thread");
        assert!(
            h.fake.sent().iter().any(|m| m["threadId"] == "launch:1"
                && m["message"].as_str().unwrap_or("").contains("failing required checks")),
            "cross-cause recovery must deliver the newly requested Fix checks task: {:?}",
            h.fake.sent()
        );
        assert!(pr_cards(&h).is_empty());
    }

    // 2. maxTicketsTotal cap prevents launching a fresh fix thread.
    {
        let cfg = inspan::config::Config::from_value(json!({"maxTicketsTotal": 1})).unwrap();
        let h = H::build(Vec::new(), cfg);
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#99", "role": "ticket"})).await;
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        assert!(err.to_string().contains("maxTicketsTotal"), "{err}");
        assert!(h.fake.launched().is_empty());
        assert_eq!(pr_cards(&h).len(), 1);
    }

    // 3. Inconclusive live read (mergeStateStatus = UNKNOWN) keeps card open and refuses launch.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        h.github.update_pr(REPO, 7, json!({"mergeStateStatus": "UNKNOWN"}));
        let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        assert!(err.to_string().contains("could not confirm"), "{err}");
        assert!(h.fake.launched().is_empty());
        assert_eq!(pr_cards(&h).len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn loose_pr_action_handles_fix_prefix_multi_pushurl_shadow_ref_and_background_finalization() {
    // 1. Local branch named "fix" forces fallback out of fix/* namespace onto flat inspan-pr-* branch.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        h.remotes.set_worktree_branches("/repos/widgets", vec!["feat/fix-7".into(), "fix".into()]);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["launched"], true);
        assert_eq!(out["branch"], json!("inspan-pr-7-conflict"));
    }

    // 2. Multi-push-URL remote where a second URL points elsewhere is rejected.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        h.remotes.set_push_urls(
            "/repos/widgets",
            vec![format!("https://github.com/{REPO}.git"), "https://github.com/other/mirror.git".into()],
        );
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("push URL"));
    }

    // 3. Local branch literally named "origin/feat/fix-7" shadows remote baseRef and degrades gracefully.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        h.remotes.set_worktree_branches("/repos/widgets", vec!["origin/feat/fix-7".into()]);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("shadows remote branch"));
    }

    // 4. Truncated closingIssuesReferences (hasNextPage=true) refuses ambiguous routing.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
        pr["closingIssuesReferences"] = json!({
            "pageInfo": {"hasNextPage": true},
            "nodes": [{"number": 41, "repository": {"nameWithOwner": REPO}}],
        });
        h.github.set_pr(REPO, 7, pr);
        h.wf(
            TICKET,
            "join",
            json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"}),
        )
        .await;
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("Multiple open tickets"));
    }

    // 5. Background board_tick finalizes a preparing fix thread once ready even if the card already cleared.
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        h.fake.set_launch_initial_status(Some("preparing"));
        let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["preparing"], true, "{out}");
        assert!(h.app.store.link_get("launch:1").unwrap().is_none());

        // Thread becomes ready and already rebased the PR on GitHub before any second click.
        h.fake.update("launch:1", json!({"status": "running"}));
        h.github.update_pr(REPO, 7, json!({"headRefOid": REBASED, "mergeStateStatus": "CLEAN"}));
        board_pass(&h, 5).await;

        assert!(h.app.store.link_get("launch:1").unwrap().is_some(), "board_tick finalized board link");
        assert_eq!(h.fake.linked_prs().len(), 1, "board_tick linked PR to recovered thread");
        assert!(pr_cards(&h).is_empty());
    }
}

#[tokio::test]
async fn loose_pr_action_recovers_cleanly_after_failed_launch_and_failed_linking() {
    let h = H::new();
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));

    board_pass(&h, 1).await;
    let c = pr_cards(&h).pop().unwrap();

    // 1. Launch failure keeps card open and records no board link.
    h.fake.fail_tool("t3_thread_launch");
    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(!err.to_string().is_empty());
    assert_eq!(pr_cards(&h).len(), 1, "card stays open after failed launch");
    assert!(h.fake.launched().is_empty());

    // 2. Launch succeeds, then link_pull_request fails -> card stays open, pending thread saved.
    h.fake.clear_faults_on("t3_thread_launch");
    h.fake.fail_tool("link_pull_request");
    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("retry to link it without launching a duplicate"), "{err}");
    assert_eq!(h.fake.launched().len(), 1);
    assert_eq!(pr_cards(&h).len(), 1, "card must stay open until PR is linked");
    assert!(h.app.store.link_get("launch:1").unwrap().is_none(), "board link waits for PR link");

    // 3. Retry links the SAME thread without launching a second thread, then resolves the card.
    h.fake.clear_faults_on("link_pull_request");
    let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
    assert_eq!(out["launched"], true);
    assert_eq!(out["threadId"], json!("launch:1"));
    assert_eq!(h.fake.launched().len(), 1, "retry must not launch a duplicate thread");
    assert_eq!(h.fake.linked_prs().len(), 1);
    assert!(h.app.store.link_get("launch:1").unwrap().is_some());
    assert!(pr_cards(&h).is_empty());
}

#[tokio::test]
async fn loose_pr_action_rejects_stale_and_claimed_cards() {
    let h = H::new();
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));

    board_pass(&h, 1).await;
    let c = pr_cards(&h).pop().unwrap();

    // Head moved on GitHub before user clicked -> refused without launching.
    h.github.update_pr(REPO, 7, json!({"headRefOid": REBASED}));
    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("newer commit"), "{err}");
    assert!(h.fake.launched().is_empty());

    // Restore head, then have another worker claim the PR before click -> refused as stale.
    h.github.update_pr(REPO, 7, json!({"headRefOid": HEAD}));
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#99", "role": "ticket"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#99 PR 1/1", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request(REPO, 7, "open")]);
    h.tick(2).await;

    let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
    assert!(err.to_string().contains("tracks acme/widgets#7 now"), "{err}");
    assert!(h.fake.launched().is_empty());
}

#[tokio::test]
async fn ineligible_loose_pr_cards_omit_fix_button_keep_dismiss_and_refuse_launch() {
    // 1. Fork PR
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
        pr["isCrossRepository"] = json!(true);
        h.github.set_pr(REPO, 7, pr);

        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert_eq!(c.pr_url.as_deref(), Some(URL));
        let loose = c.loose_pr.as_ref().unwrap();
        assert_eq!(loose.action, None);
        assert!(loose.reason.as_deref().unwrap_or_default().contains("Fork PR"), "{loose:?}");
        assert!(h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.is_err());
        assert!(h.fake.launched().is_empty());
        h.app.wf.dismiss(&c.id).await.unwrap();
        assert!(pr_cards(&h).is_empty());
    }

    // 2. External human author & external bot author
    for author in [
        json!({"__typename": "User", "login": "outside-contributor"}),
        json!({"__typename": "Bot", "login": "dependabot[bot]"}),
    ] {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", author));

        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        let loose = c.loose_pr.as_ref().unwrap();
        assert_eq!(loose.action, None);
        assert!(loose.reason.as_deref().unwrap_or_default().contains("External author PR"), "{loose:?}");
        assert!(h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.is_err());
    }

    // 3. Missing matching T3 project
    {
        let h = H::new();
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));

        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        let loose = c.loose_pr.as_ref().unwrap();
        assert_eq!(loose.action, None);
        assert!(loose.reason.as_deref().unwrap_or_default().contains("No matching T3 project"), "{loose:?}");

        // Registering the matching project refreshes the existing card in place on next reconcile.
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        board_pass(&h, 10).await;
        let refreshed = pr_cards(&h).pop().unwrap();
        assert_eq!(refreshed.id, c.id);
        assert_eq!(refreshed.options, vec!["Rebase & resolve"]);
        assert_eq!(refreshed.loose_pr.as_ref().unwrap().action.as_deref(), Some("Rebase & resolve"));
        assert_eq!(refreshed.loose_pr.as_ref().unwrap().reason, None);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn loose_pr_without_github_app_coverage_degrades_gracefully() {
    use axum::extract::{Path as UrlPath, State};
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use inspan::config::{AppId, Config, GithubAppConfig};
    use std::sync::Arc;

    let key = {
        let out = std::process::Command::new("openssl")
            .args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"])
            .output()
            .expect("openssl genpkey");
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };

    #[derive(Clone)]
    struct AppMock {
        covered: Arc<std::sync::Mutex<bool>>,
        contents_level: Arc<std::sync::Mutex<String>>,
    }

    async fn get_app() -> Response {
        Json(json!({"id": 12345, "slug": "acme-agent", "name": "Acme Agent"})).into_response()
    }
    async fn get_owner_inst(State(st): State<AppMock>, UrlPath((_kind, owner)): UrlPath<(String, String)>) -> Response {
        if *st.covered.lock().unwrap() {
            let level = st.contents_level.lock().unwrap().clone();
            Json(json!({"id": 11, "account": {"login": owner}, "permissions": {"contents": level}})).into_response()
        } else {
            (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))).into_response()
        }
    }
    async fn get_repo_inst(State(st): State<AppMock>, UrlPath((owner, _name)): UrlPath<(String, String)>) -> Response {
        if *st.covered.lock().unwrap() {
            Json(json!({"id": 11, "account": {"login": owner}})).into_response()
        } else {
            (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))).into_response()
        }
    }
    async fn post_token(State(st): State<AppMock>, UrlPath(id): UrlPath<u64>) -> Response {
        let level = st.contents_level.lock().unwrap().clone();
        (
            StatusCode::CREATED,
            Json(json!({
                "token": "ghs_test_token",
                "expires_at": "2026-11-17T13:30:00Z",
                "repository_selection": "all",
                "installation": id,
                "permissions": {"contents": level, "pull_requests": "write"},
            })),
        )
            .into_response()
    }

    let covered = Arc::new(std::sync::Mutex::new(false));
    let contents_level = Arc::new(std::sync::Mutex::new("read".to_string()));
    let app = Router::new()
        .route("/app", get(get_app))
        .route("/{kind}/{owner}/installation", get(get_owner_inst))
        .route("/repos/{owner}/{name}/installation", get(get_repo_inst))
        .route("/app/installations/{id}/access_tokens", post(post_token))
        .with_state(AppMock { covered: covered.clone(), contents_level: contents_level.clone() });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = tempfile::tempdir().unwrap();
    let pem = dir.path().join("app.pem");
    std::fs::write(&pem, key).unwrap();

    let cfg = Config::from_value(json!({
        "githubApp": GithubAppConfig {
            app_id: AppId::Number(12345),
            private_key_path: pem,
            installations: Default::default(),
            api_url: Some(api_url),
        }
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
    report_issue(&h, SOLO).await;
    h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
    h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));

    // 1. Uncovered repo (no installation) -> ineligible.
    board_pass(&h, 1).await;
    let c = pr_cards(&h).pop().unwrap();
    assert!(c.options.is_empty());
    let loose = c.loose_pr.as_ref().unwrap();
    assert_eq!(loose.action, None);
    assert!(loose.reason.as_deref().unwrap_or_default().contains("GitHub App does not cover"), "{loose:?}");
    assert!(h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.is_err());

    // 2. Covered installation with only contents: read (cannot push) -> still ineligible.
    *covered.lock().unwrap() = true;
    let _ = std::fs::remove_file(inspan::github_app::GithubApp::cache_path(h.dir.path()));
    board_pass(&h, 5).await;
    let read_only = pr_cards(&h).pop().unwrap();
    assert!(read_only.options.is_empty());
    assert!(
        read_only.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("cannot push"),
        "{:?}",
        read_only.loose_pr
    );

    // 3. Once the App has contents: write, App bot PR becomes eligible.
    *contents_level.lock().unwrap() = "write".into();
    let _ = std::fs::remove_file(inspan::github_app::GithubApp::cache_path(h.dir.path()));
    h.github.update_pr(REPO, 7, json!({"author": {"__typename": "Bot", "login": "acme-agent[bot]"}}));
    board_pass(&h, 10).await;
    let refreshed = pr_cards(&h).pop().unwrap();
    assert_eq!(refreshed.options, vec!["Rebase & resolve"]);
    assert_eq!(refreshed.loose_pr.as_ref().unwrap().action.as_deref(), Some("Rebase & resolve"));
    server.abort();
}

#[tokio::test(start_paused = true)]
async fn loose_pr_action_handles_port_mismatch_unavailable_refs_waiting_ready_and_slot_release() {
    // 1. Push URL on a different HTTPS port is rejected (S2).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        h.remotes.set_push_urls("/repos/widgets", vec![format!("https://github.com:8443/{REPO}.git")]);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("push URL"));
    }

    // 2. Failed local ref inspection fails closed (S16).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        h.remotes.set_worktree_branches_unavailable("/repos/widgets");
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(
            c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("Could not inspect local git"),
            "{:?}",
            c.loose_pr
        );
    }

    // 3. Thread in "waiting" status with an attached worktreePath is ready (S5).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        h.fake.set_launch_initial_status(Some("waiting"));
        let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["launched"], true);
        assert_eq!(h.fake.linked_prs().len(), 1);
        assert!(h.app.store.link_get("launch:1").unwrap().is_some());
        assert!(pr_cards(&h).is_empty());
    }

    // 4. Permanent link_pull_request refusal releases the ticket slot while keeping thread_id for safe retry (S18).
    {
        let cfg = inspan::config::Config::from_value(json!({"maxTicketsTotal": 1})).unwrap();
        let h = H::build(Vec::new(), cfg);
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open"), pull_request(REPO, 8, "open")]);
        let mut pr8 = authored_pr(HEAD, "DIRTY", "feat/fix-8", board_user_author());
        pr8["number"] = json!(8);
        pr8["url"] = json!("https://github.com/acme/widgets/pull/8");
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        h.github.set_pr(REPO, 8, pr8);
        board_pass(&h, 1).await;
        let cards: Vec<Card> = h.app.wf.cards().unwrap().into_iter().filter(|c| c.loose_pr.is_some()).collect();
        let c7 = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().number == 7).unwrap();
        let c8 = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().number == 8).unwrap();

        // Permanent Tool error on link_pull_request for PR #7.
        h.fake
            .fault(inspan::fake::Rule::on("link_pull_request").fail(inspan::fake::Failure::refused("cannot link PR")));
        let err = h.app.wf.answer_at(&c7.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        assert!(err.to_string().contains("retry to link it without launching a duplicate"), "{err}");
        assert_eq!(h.fake.launched().len(), 1);

        // Slot was released, so PR #8 is NOT blocked by maxTicketsTotal=1 once linking works again!
        h.fake.clear_faults_on("link_pull_request");
        let out8 = h.app.wf.answer_at(&c8.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out8["launched"], true);
        assert_eq!(h.fake.launched().len(), 2);

        // While PR #8 occupies the single ticket slot, retrying PR #7 (and background reconcile)
        // must NOT exceed maxTicketsTotal=1 and must NOT launch a duplicate thread.
        let cap_err = h.app.wf.answer_at(&c7.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        assert!(cap_err.to_string().contains("maxTicketsTotal"), "{cap_err}");
        assert_eq!(h.fake.launched().len(), 2);
        board_pass(&h, 3).await;
        assert!(h.app.store.link_get("launch:1").unwrap().is_none(), "background recovery must respect cap");

        // Once PR #8's ticket closes and frees the slot, retrying PR #7 links launch:1 with no duplicate.
        let tid8 = out8["threadId"].as_str().unwrap();
        h.fake.update(tid8, json!({"status": "idle"}));
        h.app.wf.close_ticket(tid8, false).await.unwrap();
        let out7 = h.app.wf.answer_at(&c7.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out7["threadId"], json!("launch:1"));
        assert_eq!(h.fake.launched().len(), 2, "must reuse launch:1 after slot opens");
    }

    // 5. Dismissing a loose card with a preparing reservation releases its ticket slot (S18).
    {
        let cfg = inspan::config::Config::from_value(json!({"maxTicketsTotal": 1})).unwrap();
        let h = H::build(Vec::new(), cfg);
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open"), pull_request(REPO, 8, "open")]);
        let mut pr8 = authored_pr(HEAD, "DIRTY", "feat/fix-8", board_user_author());
        pr8["number"] = json!(8);
        pr8["url"] = json!("https://github.com/acme/widgets/pull/8");
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        h.github.set_pr(REPO, 8, pr8);
        board_pass(&h, 1).await;
        let cards: Vec<Card> = h.app.wf.cards().unwrap().into_iter().filter(|c| c.loose_pr.is_some()).collect();
        let c7 = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().number == 7).unwrap();
        let c8 = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().number == 8).unwrap();

        h.fake.set_launch_initial_status(Some("preparing"));
        let out7 = h.app.wf.answer_at(&c7.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out7["preparing"], true, "{out7}");
        // While c7 holds the slot, c8 is blocked by maxTicketsTotal=1.
        let blocked = h.app.wf.answer_at(&c8.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        assert!(blocked.to_string().contains("maxTicketsTotal"), "{blocked}");

        // Dismissing c7 releases the slot so c8 can launch.
        h.app.wf.dismiss_at(&c7.id, &CardRef::default()).await.unwrap();
        h.fake.set_launch_initial_status(None);
        let out8 = h.app.wf.answer_at(&c8.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out8["launched"], true);
    }

    // 6. Background finalization delivers a persisted pending_extra_send before resolving cards (S6).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
        let mut failed_check = check_run("cargo-test", "FAILURE");
        failed_check["isRequired"] = json!(true);
        pr["commits"] = json!({"nodes": [{"commit": {"oid": HEAD, "statusCheckRollup": {"contexts": {
            "pageInfo": {"hasNextPage": false},
            "nodes": [failed_check]
        }}}}]});
        h.github.set_pr(REPO, 7, pr);
        board_pass(&h, 1).await;
        let cards = pr_cards(&h);
        let conflict = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().cause.as_str() == "conflict").unwrap();
        let checks = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().cause.as_str() == "checks").unwrap();

        // Launch conflict thread, fail linking so it stays pending.
        h.fake.fail_tool("link_pull_request");
        let _ = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        h.fake.clear_faults_on("link_pull_request");

        // User clicks Fix checks -> links thread, persists pending_extra_send, but t3_thread_send fails once.
        h.fake.fail_tool("t3_thread_send");
        let err = h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap_err();
        assert!(err.to_string().contains("could not deliver"), "{err}");
        assert_eq!(pr_cards(&h).len(), 2, "cards stay open while extra send is pending");

        // Once t3_thread_send recovers, background board_tick delivers the extra send and resolves both cards.
        h.fake.clear_faults_on("t3_thread_send");
        board_pass(&h, 5).await;
        assert!(
            h.fake.sent().iter().any(|m| {
                m["threadId"] == "launch:1" && m["message"].as_str().unwrap_or("").contains("failing required checks")
            }),
            "background finalization must deliver persisted extra send: {:?}",
            h.fake.sent()
        );
        assert!(h.app.store.link_get("launch:1").unwrap().is_some());
        assert!(pr_cards(&h).is_empty());
    }

    // 7. Immediate background preparation failure retries with fallback branch (S1).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        // First launch returns failed status (e.g. worktree branch collision during background prep),
        // second launch succeeds on fallback branch.
        h.fake.set_launch_initial_status(Some("failed"));
        let err = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        assert!(err.to_string().contains("failed"), "{err}");
        let launched = h.fake.launched();
        assert_eq!(launched.len(), 2, "should retry once with fallback branch after failed prep");
        assert_eq!(launched[0]["workspaceStrategy"]["branch"], json!("feat/fix-7"));
        assert_eq!(launched[1]["workspaceStrategy"]["branch"], json!("fix/pr-7-conflict"));
    }

    // 8. Deferred background failure cleaned up by board_tick remembers the failed branch for next click (S1).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();

        h.fake.set_launch_initial_status(Some("preparing"));
        let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["preparing"], true, "{out}");
        // Background prep fails and T3 drops the failed thread before board_tick runs.
        h.fake.remove("launch:1");
        board_pass(&h, 5).await;

        // Next click must avoid the previously failed branch even though T3 no longer lists it.
        h.fake.set_launch_initial_status(None);
        let out = h.app.wf.answer_at(&c.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["launched"], true);
        assert_eq!(out["branch"], json!("fix/pr-7-conflict"));
    }

    // 9. Clicking the original cause while another cause is pending in pending_extra_sends still delivers it (S6).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        let mut pr = authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author());
        let mut failed_check = check_run("cargo-test", "FAILURE");
        failed_check["isRequired"] = json!(true);
        pr["commits"] = json!({"nodes": [{"commit": {"oid": HEAD, "statusCheckRollup": {"contexts": {
            "pageInfo": {"hasNextPage": false},
            "nodes": [failed_check]
        }}}}]});
        h.github.set_pr(REPO, 7, pr);
        board_pass(&h, 1).await;
        let cards = pr_cards(&h);
        let conflict = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().cause.as_str() == "conflict").unwrap();
        let checks = cards.iter().find(|c| c.loose_pr.as_ref().unwrap().cause.as_str() == "checks").unwrap();

        h.fake.fail_tool("link_pull_request");
        let _ = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        h.fake.clear_faults_on("link_pull_request");

        h.fake.fail_tool("t3_thread_send");
        let _ = h.app.wf.answer_at(&checks.id, "Fix checks", &CardRef::default()).await.unwrap_err();
        h.fake.clear_faults_on("t3_thread_send");

        // Now user clicks the ORIGINAL cause (conflict) -> must still drain the pending checks send!
        let out = h.app.wf.answer_at(&conflict.id, "Rebase & resolve", &CardRef::default()).await.unwrap();
        assert_eq!(out["threadId"], json!("launch:1"));
        assert!(
            h.fake.sent().iter().any(|m| {
                m["threadId"] == "launch:1" && m["message"].as_str().unwrap_or("").contains("failing required checks")
            }),
            "original-cause click must drain pending extra send: {:?}",
            h.fake.sent()
        );
        assert!(pr_cards(&h).is_empty());
    }
}

#[tokio::test]
async fn loose_pr_action_handles_head_move_recovery_ambiguous_projects_rootless_project_and_overseer_params() {
    // 1. Head moves after launch before linking succeeds -> reuses existing thread and sends new-head prompt (H2).
    {
        let h = H::new();
        bind_project(&h, "proj-widgets", "/repos/widgets", REPO);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c1 = pr_cards(&h).pop().unwrap();

        // Launch succeeds, permanent link_pull_request refusal keeps thread_id and pauses background recovery.
        h.fake.fault(inspan::fake::Rule::on("link_pull_request").fail(inspan::fake::Failure::refused("cannot link")));
        let _ = h.app.wf.answer_at(&c1.id, "Rebase & resolve", &CardRef::default()).await.unwrap_err();
        assert_eq!(h.fake.launched().len(), 1);

        // The launched thread pushes a new head that now has a failing required check.
        h.fake.clear_faults_on("link_pull_request");
        let mut pr_new = authored_pr(REBASED, "CLEAN", "feat/fix-7", board_user_author());
        let mut failed_check = check_run("cargo-test", "FAILURE");
        failed_check["isRequired"] = json!(true);
        pr_new["commits"] = json!({"nodes": [{"commit": {"oid": REBASED, "statusCheckRollup": {"contexts": {
            "pageInfo": {"hasNextPage": false},
            "nodes": [failed_check]
        }}}}]});
        h.github.set_pr(REPO, 7, pr_new);
        board_pass(&h, 5).await;
        let c2 = pr_cards(&h).pop().unwrap();
        assert_eq!(c2.loose_pr.as_ref().unwrap().head, REBASED);

        // Clicking Fix checks on the new head reuses launch:1 instead of launching a second thread.
        let out = h.app.wf.answer_at(&c2.id, "Fix checks", &CardRef::default()).await.unwrap();
        assert_eq!(out["threadId"], json!("launch:1"));
        assert_eq!(h.fake.launched().len(), 1, "must reuse existing thread even after head moved");
        assert!(
            h.fake.sent().iter().any(|m| {
                m["threadId"] == "launch:1" && m["message"].as_str().unwrap_or("").contains(&REBASED[..7])
            }),
            "must send new-head instructions to recovered thread: {:?}",
            h.fake.sent()
        );

        // Verify finalized link uses overseer -> ticket parent_role and deadlines (M1).
        let ln = h.app.store.link_get("launch:1").unwrap().unwrap();
        assert_eq!(ln.parent_role.as_deref(), Some("overseer"));
        assert_eq!(ln.params.down, 75);
        assert_eq!(ln.params.stall, 480);
    }

    // 2. Two active T3 projects sharing the same origin URL are rejected as ambiguous (H3).
    {
        let h = H::new();
        h.fake.set_projects(vec![
            project_json("proj-widgets-a", "/repos/widgets-a"),
            project_json("proj-widgets-b", "/repos/widgets-b"),
        ]);
        h.remotes.set("/repos/widgets-a", &format!("https://github.com/{REPO}.git"));
        h.remotes.set("/repos/widgets-b", &format!("https://github.com/{REPO}.git"));
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(
            c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("Multiple T3 projects"),
            "{:?}",
            c.loose_pr
        );
    }

    // 3. Rootless project matched via repositoryIdentity fails closed (H4).
    {
        let h = H::new();
        h.fake.set_projects(vec![json!({
            "id": "proj-rootless",
            "title": "widgets",
            "repositoryIdentity": {
                "canonicalKey": format!("github.com/{REPO}"),
                "provider": "github",
                "owner": "acme",
                "name": "widgets"
            }
        })]);
        report_issue(&h, SOLO).await;
        h.fake.set_prs(SOLO, vec![pull_request(REPO, 7, "open")]);
        h.github.set_pr(REPO, 7, authored_pr(HEAD, "DIRTY", "feat/fix-7", board_user_author()));
        board_pass(&h, 1).await;
        let c = pr_cards(&h).pop().unwrap();
        assert!(c.options.is_empty());
        assert!(
            c.loose_pr.as_ref().unwrap().reason.as_deref().unwrap_or_default().contains("no workspace root"),
            "{:?}",
            c.loose_pr
        );
    }
}
