use crate::common::*;
use inspan::board::{BOARD, Card};
use inspan::fake::{base_ref, check_run, github_pr, pull_request, review_threads, thread as thread_json};
use serde_json::json;

const SOLO: &str = "mcp:solo";
const REPO: &str = "acme/widgets";
const URL: &str = "https://github.com/acme/widgets/pull/7";
const ISSUE: &str = "https://github.com/acme/widgets/issues/41";
const HEAD: &str = "1111111111111111111111111111111111111111";
const REBASED: &str = "2222222222222222222222222222222222222222";
const MERGED: &str = "3333333333333333333333333333333333333333";

async fn report_issue(h: &H, thread: &str) {
    if h.fake.thread(thread).is_none() {
        h.fake.put(thread_json(thread, "idle", T0));
    }
    let code = format!("async () => wf.issue({{ url: '{ISSUE}', title: 'Fix the grader' }})");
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
    let sent = h.fake.sent();
    assert!(sent.iter().all(|m| !m.to_string().contains("rebased")), "{sent:?}");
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
    h.github.set_pr(&repo, 7, github_pr(HEAD, "DIRTY", false));

    board_pass(&h, 1).await;
    let cards: Vec<Card> = h.app.wf.cards().unwrap().into_iter().filter(|c| c.kind == "report").collect();
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(!cards[0].text.contains(&url), "the action line is cut: {}", cards[0].text);
    assert_eq!(cards[0].pr_url.as_deref(), Some(url.as_str()));
}
