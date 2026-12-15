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
    h.github.set_pr(&repo, 7, github_pr(HEAD, "DIRTY", false));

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
